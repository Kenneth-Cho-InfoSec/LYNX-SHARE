//! Port of `src/core/ChannelPoly.h`: FL's channel polyphony layer (Channel settings > Misc >
//! Polyphony: Mono, Porta, Slide).
//!
//! - **Porta** (the channel's box, inverted by a note's porta flag): a new voice starts at the
//!   pitch of the last note triggered in its colour group and goes linearly (in cents) to its own
//!   over FL's glide time. Not with the arpeggiator on, not with the echo delay's feedback up, not
//!   before a first note, not with a Slide of 0 ticks.
//! - **Mono**: the notes of a colour group share one voice. A note played while others are held
//!   starts no voice: the sounding voice glides (FL's glide time, Porta box or not) to it;
//!   releasing it glides back to the newest note still held; the voice ends when the last held
//!   note ends. Not with the arpeggiator on.
//!
//! Fixed storage, no allocation.

pub const GROUPS: usize = 16;
pub const MAX_HELD: usize = 32;

/// FL's porta ticks for a Slide time (`porta_beats` = the knob's `n / 192` beat):
/// `ticks = n * (PPQ / 4) / 48` at FL's 96 PPQ, integer division.
pub fn porta_ticks(porta_beats: f32) -> i32 {
    let clamped = if porta_beats.is_nan() {
        0.0
    } else {
        porta_beats.clamp(0.0, 8.0)
    };
    let n = (clamped * 192.0).round() as i32;
    n * (96 / 4) / 48
}

/// FL's glide length: `ticks + 1` ticks, in beats.
pub fn glide_beats(porta_beats: f32) -> f64 {
    (porta_ticks(porta_beats) + 1) as f64 / 96.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub mono: bool,
    pub porta: bool,
    pub porta_beats: f32,
    pub arpeggiator: bool,
    pub echo: bool,
    pub slides: bool,
    pub glides_in: bool,
}

impl Default for Mode {
    fn default() -> Self {
        Self {
            mono: false,
            porta: false,
            porta_beats: 0.125,
            arpeggiator: false,
            echo: false,
            slides: true,
            glides_in: true,
        }
    }
}

/// What the rack does for a note on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct On {
    pub start: bool,
    pub glide_from: f32,
    pub glide: bool,
    pub release: i32,
    pub slide: bool,
}

impl Default for On {
    fn default() -> Self {
        Self {
            start: true,
            glide_from: 0.0,
            glide: false,
            release: -1,
            slide: false,
        }
    }
}

/// What the rack does for a note off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Off {
    pub release: i32,
    pub slide: bool,
    pub key: i32,
    pub cents: f32,
}

impl Default for Off {
    fn default() -> Self {
        Self {
            release: -1,
            slide: false,
            key: 0,
            cents: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Held {
    key: i16,
    group: i8,
    cents: f32,
}

#[derive(Clone, Debug)]
pub struct Layer {
    notes: [Held; MAX_HELD],
    count: usize,
    sounding: [i32; GROUPS],
    last: [f32; GROUPS],
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            notes: [Held::default(); MAX_HELD],
            count: 0,
            sounding: [-1; GROUPS],
            last: [f32::NAN; GROUPS],
        }
    }
}

impl Layer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `cents` = the note's own fine pitch (note cents + fine tune + main pitch),
    /// `colour` = its colour group.
    pub fn note_on(&mut self, m: &Mode, key: i32, cents: f32, note_porta: bool, colour: i32) -> On {
        let mut on = On::default();
        let g = colour.clamp(0, (GROUPS - 1) as i32) as usize;
        let pitch = 100.0 * key as f32 + cents;
        let glide_ok = !m.arpeggiator && !m.echo;

        if m.mono && !m.arpeggiator {
            let overlapping = self.held(g) > 0 && self.sounding[g] >= 0;
            self.push(key, cents, g as i8);
            if overlapping && m.slides {
                // Virtual voice: the sounding one glides to it.
                on.start = false;
                on.slide = glide_ok;
                self.last[g] = pitch;
                return on;
            }
            if overlapping {
                on.release = self.sounding[g];
            }
            self.sounding[g] = key;
        }

        let porta = (m.porta != note_porta) && glide_ok && m.glides_in;
        if porta && !self.last[g].is_nan() && porta_ticks(m.porta_beats) >= 1 && self.last[g] != pitch
        {
            on.glide = true;
            on.glide_from = self.last[g] - pitch;
        }
        self.last[g] = pitch;
        on
    }

    pub fn note_off(&mut self, m: &Mode, key: i32, colour: i32) -> Off {
        let mut off = Off::default();
        let g = colour.clamp(0, (GROUPS - 1) as i32) as usize;
        if !self.remove(key, g as i8) {
            off.release = key;
            return off;
        }
        if self.held(g) == 0 {
            off.release = if self.sounding[g] >= 0 {
                self.sounding[g]
            } else {
                key
            };
            self.sounding[g] = -1;
            return off;
        }
        if m.slides && !m.echo {
            let back = self.newest(g);
            off.slide = true;
            off.key = back.key as i32;
            off.cents = back.cents;
            self.last[g] = 100.0 * back.key as f32 + back.cents;
        }
        off
    }

    /// The notes stop (transport, jump, panic, cut group): no voice sounds; FL keeps the last
    /// note for the next porta.
    pub fn clear(&mut self) {
        self.count = 0;
        self.sounding.fill(-1);
    }

    /// The channel changed: resets the groups' last notes as well as held/sounding state.
    pub fn reset(&mut self) {
        self.clear();
        self.last.fill(f32::NAN);
    }

    pub fn active(&self) -> bool {
        self.count > 0
    }

    fn held(&self, g: usize) -> usize {
        self.notes[..self.count]
            .iter()
            .filter(|n| n.group as usize == g)
            .count()
    }

    fn newest(&self, g: usize) -> Held {
        for i in (1..self.count).rev() {
            if self.notes[i].group as usize == g {
                return self.notes[i];
            }
        }
        self.notes[0]
    }

    fn push(&mut self, key: i32, cents: f32, g: i8) {
        if self.count == MAX_HELD {
            self.notes.copy_within(1..MAX_HELD, 0);
            self.count -= 1;
        }
        self.notes[self.count] = Held {
            key: key as i16,
            group: g,
            cents,
        };
        self.count += 1;
    }

    fn remove(&mut self, key: i32, g: i8) -> bool {
        for i in 0..self.count {
            if self.notes[i].key as i32 == key && self.notes[i].group == g {
                self.notes.copy_within(i + 1..self.count, i);
                self.count -= 1;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Derived from tests/Mono168lTests.inc: mono168l_fl_glide_time
    #[test]
    fn fl_glide_time() {
        assert_eq!(porta_ticks(24.0 / 192.0), 12);
        assert!((glide_beats(24.0 / 192.0) - 13.0 / 96.0).abs() < 1e-12);
        assert_eq!(porta_ticks(384.0 / 192.0), 192);
        assert!((glide_beats(2.0) - 193.0 / 96.0).abs() < 1e-12);
        assert_eq!(porta_ticks(1.0 / 192.0), 0);
        assert!((glide_beats(1.0 / 192.0) - 1.0 / 96.0).abs() < 1e-12);
        assert_eq!(porta_ticks(7.0 / 192.0), 3);
    }

    // Derived from tests/Mono168lTests.inc: mono168l_channel_layer_mono_and_porta_like_fl
    #[test]
    fn channel_layer_mono_and_porta_like_fl() {
        let mut layer = Layer::new();
        let mono = Mode {
            mono: true,
            ..Mode::default()
        };

        // First note: a voice
        let on = layer.note_on(&mono, 60, 0.0, false, 0);
        assert!(on.start && !on.slide && !on.glide && on.release < 0);

        // Played over it: no voice, the sounding one glides there
        let on = layer.note_on(&mono, 67, 0.0, false, 0);
        assert!(!on.start && on.slide);
        let on = layer.note_on(&mono, 72, 0.0, false, 0);
        assert!(!on.start && on.slide);

        // The newest released: back to the newest still held (67); then 67 released: back to 60
        let off = layer.note_off(&mono, 72, 0);
        assert!(off.slide && off.key == 67 && off.release < 0);
        let off = layer.note_off(&mono, 67, 0);
        assert!(off.slide && off.key == 60 && off.release < 0);

        // The last held note ends the voice, whatever its key (the voice keeps its first key)
        layer.note_on(&mono, 64, 0.0, false, 0);
        let off = layer.note_off(&mono, 60, 0);
        assert!(!off.slide || off.key == 64);
        let off = layer.note_off(&mono, 64, 0);
        assert!(off.release == 60 && !off.slide);

        // Not overlapping: a new voice
        let on = layer.note_on(&mono, 62, 0.0, false, 0);
        assert!(on.start && !on.slide);

        // Another colour is another group (one mono voice per note colour / MIDI channel)
        let on = layer.note_on(&mono, 50, 0.0, false, 3);
        assert!(on.start && !on.slide);
        assert_eq!(layer.note_off(&mono, 50, 3).release, 50);
        assert_eq!(layer.note_off(&mono, 62, 0).release, 62);

        // An instrument that cannot slide: the new note takes the voice over
        let drums = Mode {
            slides: false,
            ..mono
        };
        layer.note_on(&drums, 36, 0.0, false, 0);
        let on = layer.note_on(&drums, 38, 0.0, false, 0);
        assert!(on.start && on.release == 36);
        assert!(layer.note_off(&drums, 36, 0).release < 0);
        assert_eq!(layer.note_off(&drums, 38, 0).release, 38);

        // With the arpeggiator on FL keeps no mono list
        let arp = Mode {
            arpeggiator: true,
            ..mono
        };
        layer.note_on(&arp, 60, 0.0, false, 0);
        assert!(layer.note_on(&arp, 64, 0.0, false, 0).start);
        layer.reset();

        // Porta: from the group's last note (even ended), linear in cents; a note's porta flag inverts the channel's
        let porta = Mode {
            porta: true,
            ..Mode::default()
        };
        assert!(!layer.note_on(&porta, 60, 0.0, false, 0).glide);
        layer.note_off(&porta, 60, 0);
        let on = layer.note_on(&porta, 67, 25.0, false, 0);
        assert!(on.start && on.glide && (on.glide_from - (6000.0 - 6725.0)).abs() < 1e-3);
        assert!(!layer.note_on(&porta, 72, 0.0, true, 0).glide);
        let plain = Mode::default();
        let on = layer.note_on(&plain, 60, 0.0, true, 0);
        assert!(on.glide && (on.glide_from - 1200.0).abs() < 1e-3);

        // No glide with a Slide under one tick, echo feedback, arpeggiator, or engine that can't
        let tiny = Mode {
            porta_beats: 1.0 / 192.0,
            ..porta
        };
        let echo = Mode {
            echo: true,
            ..porta
        };
        let arpeggio = Mode {
            arpeggiator: true,
            ..porta
        };
        let engine = Mode {
            glides_in: false,
            ..porta
        };
        let mut key = 50;
        for m in [tiny, echo, arpeggio, engine] {
            key += 1;
            assert!(!layer.note_on(&m, key, 0.0, false, 0).glide);
        }

        // Mono + Porta, not overlapping: the new voice glides in from the last note
        layer.reset();
        let both = Mode {
            porta: true,
            ..mono
        };
        layer.note_on(&both, 60, 0.0, false, 0);
        layer.note_off(&both, 60, 0);
        let on = layer.note_on(&both, 64, 0.0, false, 0);
        assert!(on.start && on.glide && (on.glide_from + 400.0).abs() < 1e-3);
    }

    #[test]
    fn clear_keeps_last_pitch_for_next_porta_while_reset_clears_it() {
        let mut layer = Layer::new();
        let porta = Mode {
            porta: true,
            ..Mode::default()
        };
        layer.note_on(&porta, 60, 0.0, false, 0);
        assert!(!layer.active()); // non-mono doesn't track held notes
        layer.clear();
        let on = layer.note_on(&porta, 64, 0.0, false, 0);
        assert!(on.glide && (on.glide_from + 400.0).abs() < 1e-3);
        layer.reset();
        assert!(!layer.note_on(&porta, 67, 0.0, false, 0).glide);
    }

    #[test]
    fn echo_suppresses_mono_slide_on_note_on_and_note_off() {
        let mut layer = Layer::new();
        let m = Mode {
            mono: true,
            echo: true,
            ..Mode::default()
        };
        layer.note_on(&m, 60, 0.0, false, 0);
        assert!(layer.active());
        let on = layer.note_on(&m, 64, 0.0, false, 0);
        assert!(!on.start && !on.slide);
        let off = layer.note_off(&m, 64, 0);
        assert!(!off.slide && off.release < 0);
        let off = layer.note_off(&m, 60, 0);
        assert_eq!(off.release, 60);
        assert!(!layer.active());
    }
}
