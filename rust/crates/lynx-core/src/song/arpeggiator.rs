//! Channel arpeggiator (like the one in FL's Channel settings): takes the notes being held on the channel and plays
//! one at a time, on the transport grid. No allocation: state and fixed-size buffers, created outside the audio
//! thread. Port of `core/Arpeggiator.{h,cpp}`;
//! the output buffer is a parameter (in C++ the caller passed the object's own `output` array).

use super::meter::PPQ;
use super::scheduler::{EventType, NoteEvent};
use super::values::ArpSettings;

pub const MAX_HELD: usize = 32;
pub const MAX_EVENTS: usize = 512;

#[derive(Clone, Copy, Debug)]
struct Expression {
    pan: f32,
    cents: f32,
    mod_x: f32,
    mod_y: f32,
    gain: f32,
    colour: i8,
}

impl Default for Expression {
    fn default() -> Self {
        Self { pan: 0.0, cents: 0.0, mod_x: 0.5, mod_y: 0.5, gain: 1.0, colour: 0 }
    }
}

impl Expression {
    // what an arpeggiated note takes from the held note it plays (issue #63: the note's pan, fine pitch, Mod X / Y,
    // colour and level, as FL's arpeggiator keeps them; the velocity was already kept)
    fn of(e: &NoteEvent) -> Self {
        Self { pan: e.pan, cents: e.cents, mod_x: e.mod_x, mod_y: e.mod_y, gain: e.gain, colour: e.colour }
    }

    fn apply(&self, e: &mut NoteEvent) {
        e.pan = self.pan;
        e.cents = self.cents;
        e.mod_x = self.mod_x;
        e.mod_y = self.mod_y;
        e.gain = self.gain;
        e.colour = self.colour;
    }
}

fn emit(out: &mut [NoteEvent], out_count: &mut i32, e: NoteEvent) {
    if *out_count < MAX_EVENTS as i32 && (*out_count as usize) < out.len() {
        out[*out_count as usize] = e;
        *out_count += 1;
    }
}

pub struct Arpeggiator {
    // FL's slide law (Song::slideNoteProps, round 190pi): a Slide arpeggio's voice takes the first held note's
    // velocity and expression (off: the note it starts on, as before)
    pub fl_slide_law: bool,

    pub input: [NoteEvent; MAX_EVENTS],
    pub output: [NoteEvent; MAX_EVENTS],

    held_keys: [i32; MAX_HELD],
    held_velocity: [f32; MAX_HELD],
    held_expression: [Expression; MAX_HELD],
    // (round 190pi) the order the held notes came in: FL's Slide arpeggio is one voice with the first held note's
    // velocity and expression [EXEC: FL 2026 renders of Sytrus with Overcome's Flute arpeggio, held notes at 100 / 25]
    held_order: [u32; MAX_HELD],
    arrivals: u32,
    held_count: i32,
    step: i32, // position in the sequence
    repeat_count: i32,
    sounding: i32, // key currently sounding (-1 = none)
    // FL's Repeat 0 (round 149): each step plays the whole chord; the keys sounding together (sounding = the first)
    sounding_keys: [i32; MAX_HELD],
    sounding_count: i32,
    off_tick: f64,  // when the sounding key is released (gate)
    next_step: f64, // FL: the steps count from the first held note (−1 = start at the next note)
    sliding: bool,  // a slide-mode note is sounding (the next steps glide it)
    random: u32,
}

impl Default for Arpeggiator {
    fn default() -> Self {
        Self {
            fl_slide_law: false,
            input: std::array::from_fn(|_| NoteEvent::default()),
            output: std::array::from_fn(|_| NoteEvent::default()),
            held_keys: [0; MAX_HELD],
            held_velocity: [0.0; MAX_HELD],
            held_expression: [Expression::default(); MAX_HELD],
            held_order: [0; MAX_HELD],
            arrivals: 0,
            held_count: 0,
            step: 0,
            repeat_count: 0,
            sounding: -1,
            sounding_keys: [0; MAX_HELD],
            sounding_count: 0,
            off_tick: -1.0,
            next_step: -1.0,
            sliding: false,
            random: 0x2545_F491,
        }
    }
}

impl Arpeggiator {
    pub fn reset(&mut self) {
        self.held_count = 0;
        self.step = 0;
        self.repeat_count = 0;
        self.sounding = -1;
        self.sounding_count = 0;
        self.off_tick = -1.0;
        self.next_step = -1.0;
        self.sliding = false;
    }

    fn hold(&mut self, on: NoteEvent) {
        let key = on.key;
        for i in 0..self.held_count {
            if self.held_keys[i as usize] == key {
                return;
            }
        }
        if self.held_count as usize == MAX_HELD {
            return;
        }
        // keep sorted by pitch
        let mut i = self.held_count;
        while i > 0 && self.held_keys[(i - 1) as usize] > key {
            self.held_keys[i as usize] = self.held_keys[(i - 1) as usize];
            self.held_velocity[i as usize] = self.held_velocity[(i - 1) as usize];
            self.held_expression[i as usize] = self.held_expression[(i - 1) as usize];
            self.held_order[i as usize] = self.held_order[(i - 1) as usize];
            i -= 1;
        }
        self.held_keys[i as usize] = key;
        self.held_velocity[i as usize] = on.velocity;
        self.held_expression[i as usize] = Expression::of(&on);
        self.held_order[i as usize] = self.arrivals;
        self.arrivals = self.arrivals.wrapping_add(1);
        self.held_count += 1;
    }

    fn first_held(&self) -> usize {
        // the held note that came first (an index)
        let mut first = 0usize;
        for i in 1..self.held_count.max(0) as usize {
            if self.held_order[i].wrapping_sub(self.held_order[first]) > 0x8000_0000 {
                first = i;
            }
        }
        first
    }

    fn release(&mut self, key: i32) {
        for i in 0..self.held_count {
            if self.held_keys[i as usize] == key {
                let mut j = i;
                while j + 1 < self.held_count {
                    self.held_keys[j as usize] = self.held_keys[(j + 1) as usize];
                    self.held_velocity[j as usize] = self.held_velocity[(j + 1) as usize];
                    self.held_expression[j as usize] = self.held_expression[(j + 1) as usize];
                    self.held_order[j as usize] = self.held_order[(j + 1) as usize];
                    j += 1;
                }
                self.held_count -= 1;
                return;
            }
        }
    }

    fn sequence_length(&self, s: &ArpSettings) -> i32 {
        // one pass over the notes (the held ones, or the chord on the lowest), FL's Repeat times per octave, over
        // `range`
        let notes = if s.chord.is_empty() {
            self.held_count
        } else if self.held_count > 0 {
            s.chord.len() as i32
        } else {
            0
        };
        if s.octave_repeat == 0 {
            // FL's Repeat 0: one step per octave, the whole chord at once
            return if notes > 0 { s.range.clamp(1, 4) } else { 0 };
        }
        notes * s.range.clamp(1, 4) * s.octave_repeat.max(1)
    }

    fn key_at(&self, s: &ArpSettings, index: i32) -> i32 {
        // a position of the sequence → its key
        let notes = if s.chord.is_empty() { self.held_count } else { s.chord.len() as i32 };
        if notes <= 0 {
            return 60;
        }
        let per_octave = notes * s.octave_repeat.max(1);
        let octave = index / per_octave;
        let note = index % notes;
        let key = if s.chord.is_empty() {
            self.held_keys[note as usize]
        } else {
            self.held_keys[0] + s.chord[note as usize]
        };
        (key + 12 * octave).clamp(0, 127)
    }

    fn next_index(&mut self, s: &ArpSettings) -> i32 {
        // within the sequence
        let length = self.sequence_length(s);
        if length == 0 {
            return -1;
        }
        let mut index = 0i32;
        match s.direction {
            2 => {
                // down
                index = length - 1 - self.step % length;
            }
            3 => {
                // up and down (without repeating the ends)
                let cycle = (2 * length - 2).max(1);
                let p = self.step % cycle;
                index = if p < length { p } else { cycle - p };
            }
            5 => {
                // up and down, the ends twice (FL's "sticky")
                let cycle = 2 * length;
                let p = self.step % cycle;
                index = if p < length { p } else { cycle - 1 - p };
            }
            4 => {
                // random
                self.random ^= self.random << 13;
                self.random ^= self.random >> 17;
                self.random ^= self.random << 5;
                index = (self.random % length as u32) as i32;
            }
            _ => {
                // up
                index = self.step % length;
            }
        }
        if self.repeat_count + 1 >= s.repeat.max(1) {
            self.repeat_count = 0;
            self.step += 1;
        } else {
            self.repeat_count += 1;
        }
        index
    }

    // the note-offs of what sounds (one key, or Repeat 0's chord)
    fn emit_offs(&mut self, mut off: NoteEvent, out: &mut [NoteEvent], out_count: &mut i32) {
        off.r#type = EventType::Off;
        if self.sounding_count > 0 {
            for k in 0..self.sounding_count {
                off.key = self.sounding_keys[k as usize];
                emit(out, out_count, off);
            }
        } else {
            off.key = self.sounding;
            emit(out, out_count, off);
        }
        self.sounding = -1;
        self.sounding_count = 0;
    }

    // Processes a span: `input` are the channel events (on/off) with offsets within the span; the output (arp
    // on/off, plus everything that isn't on/off) goes to `out`, in order. Returns the number of events written.
    pub fn process(
        &mut self,
        channel: i32,
        input: &[NoteEvent],
        start_tick: f64,
        tps: f64,
        num_samples: i32,
        s: &ArpSettings,
        out: &mut [NoteEvent],
    ) -> i32 {
        let mut out_count = 0i32;
        if num_samples <= 0 || !(tps > 0.0) || !tps.is_finite() {
            return 0;
        }
        let n = num_samples;
        // FL: a note lasts time · gate; past 100 % the next one waits for it (the step is time · max(1, gate)) [EXEC]
        let gate = (s.gate as f64).clamp(0.05, 128.0 / 48.0);
        let step_ticks = (s.step_beats as f64 * PPQ as f64 * gate.max(1.0)).max(1.0);
        let note_ticks = (s.step_beats as f64 * PPQ as f64 * gate).max(1.0);
        let end_tick = start_tick + n as f64 * tps;
        let mut next_input = 0usize;

        // decision points: releasing the gated note and the steps (FL counts them from the first held note [EXEC: a
        // chord off the grid arpeggiates from its own start]), interleaved with the input
        let mut boundary = if self.next_step >= 0.0 { self.next_step } else { end_tick + 1.0 };

        loop {
            let input_offset = if next_input < input.len() {
                input[next_input].sample_offset
            } else {
                n
            };
            let boundary_offset = if boundary < end_tick {
                ((boundary - start_tick) / tps).floor() as i32
            } else {
                n
            };
            let off_offset = if self.sounding >= 0 && self.off_tick >= 0.0 && self.off_tick < end_tick {
                ((self.off_tick.max(start_tick) - start_tick) / tps).floor() as i32
            } else {
                n
            };
            let next_offset = input_offset.min(boundary_offset).min(off_offset);

            if next_offset >= n {
                break;
            }

            if off_offset == next_offset && off_offset <= boundary_offset && self.sounding >= 0 {
                let mut off = NoteEvent::default();
                off.channel = channel;
                off.sample_offset = off_offset.clamp(0, n - 1);
                self.emit_offs(off, out, &mut out_count);
                self.off_tick = -1.0;
                continue;
            }

            if input_offset == next_offset && input_offset <= boundary_offset {
                let e = input[next_input].clone();
                next_input += 1;

                if e.r#type == EventType::On {
                    if self.held_count == 0 && self.next_step < 0.0 {
                        boundary = start_tick + e.sample_offset as f64 * tps; // the first step plays at once
                        self.next_step = boundary;
                    }
                    self.hold(e);
                } else if e.r#type == EventType::Off {
                    self.release(e.key);
                } else {
                    emit(out, &mut out_count, e); // slide, choke...
                }

                // everything released: cut the arp note and restart the sequence
                if self.held_count == 0 {
                    self.step = 0;
                    self.repeat_count = 0;
                    self.next_step = -1.0;
                    boundary = end_tick + 1.0;
                    self.sliding = false;

                    if self.sounding >= 0 {
                        self.emit_offs(e, out, &mut out_count);
                        self.off_tick = -1.0;
                    }
                }

                continue;
            }

            // step boundary: next arp note
            if self.held_count > 0 {
                let mut e = NoteEvent::default();
                e.channel = channel;
                e.sample_offset = boundary_offset.clamp(0, n - 1);

                let index = self.next_index(s);
                if s.octave_repeat == 0 {
                    // FL's Repeat 0: the chord at once, an octave per step
                    if self.sounding >= 0 {
                        self.emit_offs(e.clone(), out, &mut out_count);
                    }
                    let notes = if s.chord.is_empty() {
                        self.held_count
                    } else {
                        s.chord.len() as i32
                    };
                    e.r#type = EventType::On;
                    let mut k = 0;
                    while k < notes && self.sounding_count < MAX_HELD as i32 {
                        let base = if s.chord.is_empty() {
                            self.held_keys[k as usize]
                        } else {
                            self.held_keys[0] + s.chord[k as usize]
                        };
                        e.key = (base + 12 * index).clamp(0, 127);
                        let src = if s.chord.is_empty() { k as usize } else { 0 };
                        e.velocity = self.held_velocity[src];
                        self.held_expression[src].apply(&mut e);
                        emit(out, &mut out_count, e.clone());
                        self.sounding_keys[self.sounding_count as usize] = e.key;
                        self.sounding_count += 1;
                        k += 1;
                    }
                    self.sounding = if self.sounding_count > 0 {
                        self.sounding_keys[0]
                    } else {
                        -1
                    };
                    self.off_tick = boundary + note_ticks;
                    boundary += step_ticks;
                    self.next_step = boundary;
                    continue;
                }
                let key = self.key_at(s, index);
                let source = if s.chord.is_empty() {
                    (index % self.held_count) as usize
                } else {
                    0
                };

                if s.slide && self.sliding && self.sounding >= 0 {
                    // FL's Slide: the sounding note glides to the next one (no new attack); it keeps its own key
                    e.r#type = EventType::Slide;
                    e.key = key;
                    e.slide_samples = (note_ticks.min(step_ticks) * 0.25 / tps) as f32;
                    e.arp_glide = true; // (round 190pi: the pitch only — before, it moved the voice to velocity 0,
                    // issue #236's slide)
                    emit(out, &mut out_count, e);
                } else {
                    if self.sounding >= 0 {
                        self.emit_offs(e.clone(), out, &mut out_count);
                    }
                    e.r#type = EventType::On;
                    e.key = key;
                    // FL's Slide arpeggio (round 190pi [EXEC]): its one voice takes the first held note's velocity
                    // and expression, whichever key it starts on; without Slide each note takes its own held note's
                    let from = if s.slide && self.fl_slide_law {
                        self.first_held()
                    } else {
                        source
                    };
                    e.velocity = self.held_velocity[from];
                    self.held_expression[from].apply(&mut e);
                    emit(out, &mut out_count, e);
                    self.sounding = key;
                    self.sliding = s.slide;
                }
                // slide: the note holds until the chord is released
                self.off_tick = if s.slide { -1.0 } else { boundary + note_ticks };
            }

            boundary += step_ticks;
            self.next_step = boundary;
        }
        out_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::meter::PPQ;
    use crate::song::scheduler::ticks_per_sample;

    fn on(key: i32, velocity: f32, pan: f32) -> NoteEvent {
        NoteEvent { r#type: EventType::On, channel: 0, key, velocity, pan, ..Default::default() }
    }

    // issues178a_arpeggiator_keeps_the_note_pan (tests/Issues178aTests.inc)
    #[test]
    fn arpeggiator_keeps_the_note_pan() {
        let mut s = ArpSettings::default();
        s.direction = 1; // up
        s.step_beats = 0.25;
        let tps = ticks_per_sample(120.0, 48000.0);
        let mut input = [NoteEvent::default(), NoteEvent::default()];
        let pans = [-1.0f32, 0.75];
        let keys = [60, 67];
        for k in 0..2 {
            input[k] = on(keys[k], 0.8, pans[k]);
            input[k].cents = if k == 0 { -30.0 } else { 40.0 };
            input[k].mod_x = if k == 0 { 0.1 } else { 0.9 };
            input[k].mod_y = if k == 0 { 0.2 } else { 0.7 };
            input[k].colour = (k + 3) as i8;
        }

        let mut arp = Arpeggiator::default();
        let mut out_buf = [NoteEvent::default(); MAX_EVENTS];
        let mut played: Vec<NoteEvent> = Vec::new();
        let mut first = true;
        let mut tick = 0.0;
        while tick < PPQ as f64 * 2.0 {
            let count = arp.process(
                0,
                if first { &input } else { &[] },
                tick,
                tps,
                512,
                &s,
                &mut out_buf,
            );
            first = false;
            for e in out_buf[..count as usize].iter() {
                if e.r#type == EventType::On {
                    played.push(*e);
                }
            }
            tick += 512.0 * tps;
        }
        assert!(played.len() >= 6);
        for e in &played {
            let k = if e.key == 60 { 0 } else { 1 };
            assert_eq!(e.key, keys[k]);
            assert_eq!(e.pan, pans[k]);
            assert_eq!(e.cents, if k == 0 { -30.0 } else { 40.0 });
            assert_eq!(e.mod_x, if k == 0 { 0.1 } else { 0.9 });
            assert_eq!(e.mod_y, if k == 0 { 0.2 } else { 0.7 });
            assert_eq!(e.colour, (k + 3) as i8);
        }

        // FL's Repeat 0 (the whole chord on each step) keeps each note's own pan too
        s.octave_repeat = 0;
        arp.reset();
        played.clear();
        first = true;
        tick = 0.0;
        while tick < PPQ as f64 {
            let count = arp.process(
                0,
                if first { &input } else { &[] },
                tick,
                tps,
                512,
                &s,
                &mut out_buf,
            );
            first = false;
            for e in out_buf[..count as usize].iter() {
                if e.r#type == EventType::On {
                    played.push(*e);
                }
            }
            tick += 512.0 * tps;
        }
        assert!(played.len() >= 2);
        for e in &played {
            assert_eq!(e.pan, if e.key % 12 == 0 { -1.0 } else { 0.75 });
        }
    }

    // flparity190pi_arpeggiator_slide_glides_the_pitch_only (tests/FlParity190piTests.inc)
    #[test]
    fn arpeggiator_slide_glides_the_pitch_only() {
        let mut s = ArpSettings::default();
        s.direction = 1;
        s.step_beats = 0.25;
        s.gate = 1.0;
        s.slide = true;
        let tps = ticks_per_sample(120.0, 48000.0);
        for law in [false, true] {
            let mut arp = Arpeggiator::default();
            arp.fl_slide_law = law;
            let mut input = [NoteEvent::default(), NoteEvent::default()];
            input[0] = on(63, 0.2, 0.0); // (the first one held)
            input[1] = on(61, 0.9, 0.0);
            let mut out_buf = [NoteEvent::default(); MAX_EVENTS];
            let count = arp.process(0, &input, 0.0, tps, 48000, &s, &mut out_buf);
            let mut ons = 0;
            let mut glides = 0;
            let mut first_velocity = -1.0f32;
            for e in out_buf[..count as usize].iter() {
                if e.r#type == EventType::On {
                    ons += 1;
                    if first_velocity < 0.0 {
                        first_velocity = e.velocity;
                    }
                    assert_eq!(e.key, 61); // (it starts on the lowest key)
                }
                if e.r#type == EventType::Slide {
                    glides += 1;
                    assert!(e.arp_glide);
                }
            }
            assert_eq!(ons, 1);
            assert!(glides >= 3);
            // FL's law: the first held note's velocity; before (projects saved before 0.1.31): the note it starts on
            assert!((first_velocity - if law { 0.2 } else { 0.9 }).abs() < 1.0e-6);
        }
    }

    #[test]
    fn release_cuts_and_restarts() {
        let mut s = ArpSettings::default();
        s.direction = 1;
        s.step_beats = 0.25;
        let tps = ticks_per_sample(120.0, 48000.0);
        let mut arp = Arpeggiator::default();
        let mut input = [on(60, 0.8, 0.0), NoteEvent::default()];
        input[1].r#type = EventType::Off;
        input[1].key = 60;
        input[1].sample_offset = 100;
        let mut out_buf = [NoteEvent::default(); MAX_EVENTS];
        let count = arp.process(0, &input, 0.0, tps, 512, &s, &mut out_buf);
        let types: Vec<EventType> = out_buf[..count as usize].iter().map(|e| e.r#type).collect();
        assert_eq!(types, vec![EventType::On, EventType::Off]);
        assert_eq!(arp.held_count, 0);
        assert_eq!(arp.sounding, -1);
    }
}
