//! Port of `src/core/ChannelMiscFx.{h,cpp}`: FL's Misc tab behaviours that act on a
//! channel's notes — the time knobs' scale, velocity/key tracking of pan and Mod X/Y,
//! the FL chord map reader, and the note echo delay.
//!
//! `ChannelMisc`, `EchoSettings` and `NoteEvent` live with the song model in C++
//! (`Song.h` / `Scheduler.h`); here they are the minimal views the DSP reads, in the
//! same spirit as `lynx_dsp::effects`' minimal `SlotConnections`. Field defaults and
//! ranges follow `Song.h`. The song-side Misc laws that are pure functions of the
//! view — the Levels adjustment gain, its value text, the adjusted pan/mod/
//! cutoff/resonance and the channel gain curve — are ported here too; the rack
//! sites that apply them to scheduled notes stay with the song model.

pub const PPQ: f64 = 960.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteTracking {
    pub mid: i32,
    pub pan: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}
impl NoteTracking {
    pub fn new(mid: i32) -> Self {
        Self { mid, ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EchoSettings {
    pub feedback: f32,
    pub pan: f32,
    pub pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub echoes: i32,
    pub time_beats: f64,
    pub ping_pong: bool,
    pub fat: bool,
}
impl Default for EchoSettings {
    fn default() -> Self {
        Self {
            feedback: 0.0,
            pan: 0.0,
            pitch: 0.0,
            mod_x: 0.0,
            mod_y: 0.0,
            echoes: 4,
            time_beats: 0.75,
            ping_pong: false,
            fat: false,
        }
    }
}
impl EchoSettings {
    pub fn enabled(&self) -> bool {
        self.feedback > 0.0 && self.echoes > 0
    }
}

/// FL's Misc › "Levels adjustment" offsets (Song.h `ChannelMisc::LevelAdjust`):
/// on top of the channel's own Pan / Volume / Mod X / Mod Y. Neutral = defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelAdjust {
    pub pan: f32,
    pub volume: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}
impl Default for LevelAdjust {
    fn default() -> Self {
        Self { pan: 0.0, volume: 1.0, mod_x: 0.0, mod_y: 0.0 }
    }
}
impl LevelAdjust {
    pub fn neutral(&self) -> bool {
        self.pan == 0.0 && self.volume == 1.0 && self.mod_x == 0.0 && self.mod_y == 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelMisc {
    pub shift_beats: f32,
    pub gate_beats: f32,
    pub full_porta: bool,
    pub mono: bool,
    pub porta: bool,
    pub porta_beats: f32,
    pub echo: EchoSettings,
    pub velocity: NoteTracking,
    pub key: NoteTracking,
    pub pitch_range: i32,
    pub main_pitch: bool,
    pub root_note: i32,
    pub add_to_key: bool,
    pub fine_tune: f32,
    pub levels: LevelAdjust,
}
impl Default for ChannelMisc {
    fn default() -> Self {
        Self {
            shift_beats: 0.0,
            gate_beats: 0.0,
            full_porta: true,
            mono: false,
            porta: false,
            porta_beats: 0.125,
            echo: EchoSettings::default(),
            velocity: NoteTracking::new(100),
            key: NoteTracking::new(60),
            pitch_range: 2,
            main_pitch: true,
            root_note: 60,
            add_to_key: false,
            fine_tune: 0.0,
            levels: LevelAdjust::default(),
        }
    }
}

/// The channel volume curve (Song.cpp `channelGain`): clamp 0…1, then
/// (11^v − 1)/10.
pub fn channel_gain(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 1.0);
    ((11.0f32).powf(v) - 1.0) / 10.0
}

/// The Levels adjustment Volume multiplier's gain (Song.cpp
/// `levelAdjustGain`): clamp 0…2 (FL's travel), 1 at x = 1, else (11^x − 1)/10.
pub fn level_adjust_gain(multiplier: f32) -> f32 {
    let x = multiplier.clamp(0.0, 2.0);
    if x == 1.0 { 1.0 } else { ((11.0f32).powf(x) - 1.0) / 10.0 }
}

/// The volume multiplier's value text as FL's hint writes it ("147%  10.3dB
/// 3.28"): percent, gain in dB and the gain, two spaces apart.
pub fn level_volume_text(multiplier: f32) -> String {
    let x = multiplier.clamp(0.0, 2.0);
    let gain = level_adjust_gain(x);
    let pct = (x * 100.0).round() as i32;
    if gain <= 1.0e-6 {
        format!("{pct}%  -INF dB  0.00")
    } else {
        format!("{pct}%  {:.1}dB  {:.2}", 20.0 * (gain as f64).log10(), gain as f64)
    }
}

/// The channel's pan with its Levels adjustment, kept in −1…1.
pub fn adjusted_pan(pan: f32, offset: f32) -> f32 {
    (pan + offset).clamp(-1.0, 1.0)
}

/// A Mod X / Mod Y knob position (0…1) with its offset, kept in 0…1.
pub fn adjusted_mod(position: f32, offset: f32) -> f32 {
    (position + offset).clamp(0.0, 1.0)
}

/// The Sampler/Synth filter cutoff (20 Hz · 1000^position on the Mod X knob's
/// travel) with the Mod X offset; no offset = the value bit for bit.
pub fn adjusted_cutoff(hz: f32, offset: f32) -> f32 {
    if offset == 0.0 {
        return hz;
    }
    let position = (hz.max(1.0e-3) / 20.0).ln() / (1000.0f32).ln();
    let position = position.clamp(0.0, 1.0);
    20.0 * (1000.0f32).powf(adjusted_mod(position, offset))
}

/// The resonance (Mod Y, 0…1) with the Mod Y offset.
pub fn adjusted_resonance(resonance: f32, offset: f32) -> f32 {
    if offset == 0.0 { resonance } else { adjusted_mod(resonance, offset) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteType {
    On,
    Off,
    Slide,
    Choke,
    Control,
    VoiceProp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEvent {
    pub sample_offset: i32,
    pub ty: NoteType,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
    pub cents: f32,
    pub echo: bool,
    pub mod_x: f32,
    pub mod_y: f32,
    pub note_id: u32,
}
impl Default for NoteEvent {
    fn default() -> Self {
        Self {
            sample_offset: 0,
            ty: NoteType::On,
            channel: 0,
            key: 60,
            velocity: 0.0,
            pan: 0.0,
            cents: 0.0,
            echo: false,
            mod_x: 0.5,
            mod_y: 0.5,
            note_id: 0,
        }
    }
}

/// ScheduledNotes' echo-note identity (Scheduler.h `noteEchoId`).
pub fn note_echo_id(id: u32, repeat: i32) -> u32 {
    if id == 0 {
        return 0;
    }
    (id & 0x00ff_ffff) | (((repeat as u32) & 0xff) << 24)
}

pub fn fl_time_knob_beats(v: i32) -> f64 {
    if v <= 0 {
        return 0.0;
    }
    (27.0f64.powf(v as f64 / 1024.0) - 1.0) * 48.0 / 26.0 / 192.0
}

pub fn fl_time_knob_value(beats: f64) -> i32 {
    if beats <= 0.0 {
        return 0;
    }
    (1024.0 * (beats * 192.0 * 26.0 / 48.0 + 1.0).ln() / 27.0f64.ln()).round() as i32
}

fn velocity_volume(velocity128: f64) -> f64 {
    let x = velocity128.round_ties_even() * 0.01;
    if x == 1.0 {
        1.0
    } else {
        ((x * 11.0f64.ln()).exp() - 1.0) * 0.1
    }
}

pub fn tracked_pan(misc: &ChannelMisc, key: i32, velocity: f32, note_pan: f32) -> f32 {
    let mut pan = note_pan as f64;
    if misc.key.pan != 0.0 {
        pan += (key - (120 - misc.key.mid)) as f64 / 48.0 * misc.key.pan as f64;
    }
    if misc.velocity.pan != 0.0 {
        pan += 0.275 * misc.velocity.pan as f64
            * (velocity_volume(velocity as f64 * 128.0) - velocity_volume(misc.velocity.mid as f64));
    }
    pan.clamp(-1.0, 1.0) as f32
}

pub fn tracked_modulation(misc: &ChannelMisc, key: i32, velocity: f32, mod_x: f32, mod_y: f32) -> (f32, f32) {
    let key_amount = (key - (120 - misc.key.mid)) as f64 / 48.0;
    let velocity_amount =
        0.275 * (velocity_volume(velocity as f64 * 128.0) - velocity_volume(misc.velocity.mid as f64));
    let x = mod_x as f64 + 0.5 * (key_amount * misc.key.mod_x as f64 + velocity_amount * misc.velocity.mod_x as f64);
    let y = mod_y as f64 + 0.5 * (key_amount * misc.key.mod_y as f64 + velocity_amount * misc.velocity.mod_y as f64);
    (x.clamp(0.0, 1.0) as f32, y.clamp(0.0, 1.0) as f32)
}

pub fn chord_from_fl_map(map_text: &str, index: i32) -> Vec<i32> {
    if index <= 0 {
        return vec![];
    }
    for (i, line) in map_text.lines().enumerate() {
        if i as i32 != index {
            continue;
        }
        let mut chord = vec![0i32];
        for (f, field) in line.split(',').enumerate() {
            if f < 2 {
                continue;
            }
            match field.trim().parse::<i32>() {
                Ok(v) => chord.push(chord.last().unwrap() + v),
                Err(_) => return vec![],
            }
        }
        return if chord.len() > 1 { chord } else { vec![] };
    }
    vec![]
}

#[derive(Clone, Copy)]
struct Pending {
    tick: f64,
    event: NoteEvent,
    gain: f32,
}
#[derive(Clone, Copy)]
struct Held {
    key: i32,
    on_tick: f64,
    note_id: u32,
    echo_keys: [i32; 32],
    count: i32,
}
impl Default for Held {
    fn default() -> Self {
        Self { key: 0, on_tick: 0.0, note_id: 0, echo_keys: [0; 32], count: 0 }
    }
}

pub const MAX_PENDING: usize = 512;
pub const MAX_EVENTS: usize = 1024;

#[derive(Clone)]
pub struct NoteEcho {
    pending: Vec<Pending>,
    held: Vec<Held>,
}

impl Default for NoteEcho {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteEcho {
    pub fn new() -> Self {
        Self { pending: Vec::new(), held: Vec::new() }
    }
    pub fn reset(&mut self) {
        self.pending.clear();
        self.held.clear();
    }
    fn schedule(&mut self, p: Pending) {
        if self.pending.len() < MAX_PENDING {
            self.pending.push(p);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        channel: i32,
        input: &[NoteEvent],
        start_tick: f64,
        tps: f64,
        num_samples: i32,
        s: &EchoSettings,
        out: &mut [NoteEvent],
        gains: &mut [f32],
    ) -> i32 {
        let mut out_count = 0i32;
        let end_tick = start_tick + num_samples as f64 * tps;
        let delay = (s.time_beats * PPQ).max(1.0);
        let echoes = s.echoes.clamp(0, 16);

        for e in input {
            let tick = start_tick + e.sample_offset as f64 * tps;
            self.flush(tick + 1e-9, start_tick, tps, num_samples, out, gains, &mut out_count);
            if (out_count as usize) < MAX_EVENTS {
                out[out_count as usize] = *e;
                gains[out_count as usize] = 1.0;
                out_count += 1;
            }
            if e.channel != channel || !s.enabled() {
                continue;
            }
            if e.ty == NoteType::On {
                let mut h = Held { key: e.key, on_tick: tick, note_id: e.note_id, ..Default::default() };
                let series = if s.fat { 2 } else { 1 };
                let feedback = s.feedback.clamp(0.0, 2.0);
                let mut count = 0i32;
                for pass in 0..series {
                    let sign = if pass == 0 { 1.0 } else { -1.0 };
                    let mut gain = 1.0f32;
                    for k in 1..=echoes {
                        gain = if s.fat { feedback } else { gain * feedback };
                        let mut echo_ev = *e;
                        echo_ev.echo = true;
                        let cents = sign * s.pitch as f64 * k as f64;
                        let semis = (cents / 100.0).trunc() as i32;
                        echo_ev.key = (e.key + semis).clamp(0, 127);
                        echo_ev.cents = e.cents + (cents - semis as f64 * 100.0) as f32;
                        let mut pan = e.pan as f64 + sign * s.pan as f64 * k as f64;
                        if s.ping_pong {
                            pan = (pan + 1.0).rem_euclid(4.0);
                            pan = if pan <= 2.0 { pan - 1.0 } else { 3.0 - pan };
                        }
                        echo_ev.pan = pan.clamp(-1.0, 1.0) as f32;
                        echo_ev.mod_x = (e.mod_x as f64 + 0.5 * s.mod_x as f64 * k as f64).clamp(0.0, 1.0) as f32;
                        echo_ev.mod_y = (e.mod_y as f64 + 0.5 * s.mod_y as f64 * k as f64).clamp(0.0, 1.0) as f32;
                        echo_ev.note_id = note_echo_id(e.note_id, count + 1);
                        if (count as usize) < h.echo_keys.len() {
                            h.echo_keys[count as usize] = echo_ev.key;
                            count += 1;
                        }
                        self.schedule(Pending { tick: tick + k as f64 * delay, event: echo_ev, gain });
                    }
                }
                h.count = count;
                if self.held.len() < 64 {
                    self.held.push(h);
                }
            } else if e.ty == NoteType::Off {
                let mut found: i32 = -1;
                if e.note_id != 0 {
                    for (j, held) in self.held.iter().enumerate() {
                        if held.note_id == e.note_id && held.key == e.key {
                            found = j as i32;
                        }
                    }
                }
                let by_id = found >= 0;
                if !by_id {
                    for (j, held) in self.held.iter().enumerate() {
                        if held.key == e.key
                            && (found < 0 || held.on_tick < self.held[found as usize].on_tick)
                        {
                            found = j as i32;
                        }
                    }
                }
                if found < 0 {
                    continue;
                }
                let h = self.held.swap_remove(found as usize);
                for i in 0..h.count {
                    let mut off = *e;
                    off.echo = true;
                    off.key = h.echo_keys[i as usize];
                    off.note_id = note_echo_id(h.note_id, i + 1);
                    let k = if echoes > 0 { i % echoes + 1 } else { 1 };
                    self.schedule(Pending { tick: tick + k as f64 * delay, event: off, gain: 1.0 });
                }
            }
        }
        self.flush(end_tick, start_tick, tps, num_samples, out, gains, &mut out_count);
        out_count
    }

    fn flush(
        &mut self,
        tick: f64,
        start_tick: f64,
        tps: f64,
        num_samples: i32,
        out: &mut [NoteEvent],
        gains: &mut [f32],
        out_count: &mut i32,
    ) {
        loop {
            let mut best: i32 = -1;
            for i in 0..self.pending.len() {
                if self.pending[i].tick < tick
                    && (best < 0 || self.pending[i].tick < self.pending[best as usize].tick)
                {
                    best = i as i32;
                }
            }
            if best < 0 {
                return;
            }
            let mut p = self.pending[best as usize];
            let last = self.pending.len() - 1;
            self.pending[best as usize] = self.pending[last];
            self.pending.pop();
            p.event.sample_offset =
                (((p.tick.max(start_tick) - start_tick) / tps).floor() as i32).clamp(0, num_samples - 1);
            if (*out_count as usize) < MAX_EVENTS && (*out_count as usize) < out.len() {
                out[*out_count as usize] = p.event;
                gains[*out_count as usize] = p.gain;
                *out_count += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_knob_round_trip() {
        assert_eq!(fl_time_knob_beats(0), 0.0);
        assert_eq!(fl_time_knob_beats(-5), 0.0);
        for v in [48, 256, 820, 1024, 1440] {
            let b = fl_time_knob_beats(v);
            assert_eq!(fl_time_knob_value(b), v, "v={v}");
        }
        assert!((fl_time_knob_beats(1024) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn tracked_pan_and_mod() {
        let mut misc = ChannelMisc::default();
        misc.key.pan = 0.5;
        misc.key.mid = 60;
        // key 108: (108-(120-60))/48 * 0.5 = 0.5
        assert_eq!(tracked_pan(&misc, 108, 0.0, 0.0), 0.5);
        misc.key.pan = 0.0;
        misc.velocity.pan = 1.0;
        misc.velocity.mid = 100;
        // velocity 1.0 (128) vs mid 100: positive, clamped sum
        let p = tracked_pan(&misc, 60, 1.0, 0.0);
        assert!(p > 0.0 && p <= 1.0);
        let (mx, my) = tracked_modulation(&misc, 60, 1.0, 0.5, 0.5);
        assert_eq!((mx, my), (0.5, 0.5));
    }

    #[test]
    fn chord_map() {
        let text = "name,short,intervals\nMajor,Maj,4,3\nMinor,Min,3,4\nBad,B,x\n";
        assert_eq!(chord_from_fl_map(text, 1), vec![0, 4, 7]);
        assert_eq!(chord_from_fl_map(text, 2), vec![0, 3, 7]);
        assert!(chord_from_fl_map(text, 0).is_empty());
        assert!(chord_from_fl_map(text, 3).is_empty());
        assert!(chord_from_fl_map(text, 9).is_empty());
    }

    #[test]
    fn echo_repeats_and_offs() {
        let mut ne = NoteEcho::new();
        let s = EchoSettings { feedback: 0.5, echoes: 2, time_beats: 0.25, ..Default::default() };
        let tps = 1.0 / 960.0; // 1 tick per sample at ppq 960? sampleOffset*tps: use tps=1 tick/sample for simplicity below
        let _ = tps;
        let input = [
            NoteEvent { sample_offset: 0, ty: NoteType::On, key: 60, note_id: 7, pan: 0.0, ..Default::default() },
            NoteEvent { sample_offset: 10, ty: NoteType::Off, key: 60, note_id: 7, ..Default::default() },
        ];
        let mut out = [NoteEvent::default(); 16];
        let mut gains = [0.0f32; 16];
        // tps: 1 tick per sample; delay = 0.25 beats * 960 = 240 ticks -> echoes not due in 100-sample block
        let n = ne.process(0, &input, 0.0, 1.0, 100, &s, &mut out, &mut gains);
        assert_eq!(n, 2);
        // next block starting at tick 100: echoes of the on (240, 480) and off (250, 490) flush
        let mut out2 = [NoteEvent::default(); 16];
        let mut gains2 = [0.0f32; 16];
        let n2 = ne.process(0, &[], 100.0, 1.0, 512, &s, &mut out2, &mut gains2);
        assert!(n2 >= 2);
        assert!(out2[..n2 as usize].iter().any(|e| e.echo && e.ty == NoteType::On));
        assert!(out2[..n2 as usize].iter().any(|e| e.echo && e.ty == NoteType::Off));
        assert_eq!(gains2[..n2 as usize].iter().filter(|&&g| g == 0.5).count() >= 1, true);
    }

    #[test]
    fn echo_disabled_passthrough() {
        let mut ne = NoteEcho::new();
        let s = EchoSettings::default();
        let input = [NoteEvent::default()];
        let mut out = [NoteEvent::default(); 4];
        let mut gains = [0.0f32; 4];
        let n = ne.process(0, &input, 0.0, 1.0, 128, &s, &mut out, &mut gains);
        assert_eq!(n, 1);
        assert_eq!(gains[0], 1.0);
    }

    // FlClip190dzTests.inc `flclip190dz_level_adjustment_math` and
    // FlFix190eyTests.inc's level-volume texts (Song.h/Song.cpp laws).
    #[test]
    fn level_adjustment_math() {
        assert_eq!(level_adjust_gain(1.0), 1.0);
        assert_eq!(level_adjust_gain(0.0), 0.0);
        assert!((level_adjust_gain(0.5) - ((11.0f32).sqrt() - 1.0) / 10.0).abs() < 1e-6);
        assert!((level_adjust_gain(2.0) - 12.0).abs() < 1e-4); // 200 %: +21.6 dB
        assert!((level_adjust_gain(5.0) - 12.0).abs() < 1e-4); // clamped to FL's travel
        assert!((level_adjust_gain(0.5) - channel_gain(0.5)).abs() < 1e-7);
        assert!((20.0 * level_adjust_gain(7286.0 / 12800.0).log10() + 10.7).abs() < 0.05);

        assert_eq!(adjusted_pan(0.25, -0.5), -0.25);
        assert_eq!(adjusted_pan(0.75, 0.5), 1.0);
        assert_eq!(adjusted_pan(-0.75, -0.5), -1.0);
        assert_eq!(adjusted_mod(0.25, -0.5), 0.0);

        assert_eq!(adjusted_cutoff(1234.5, 0.0), 1234.5); // no offset: bit for bit
        assert_eq!(adjusted_resonance(0.3, 0.0), 0.3);
        let at_quarter = 20.0 * (1000.0f32).powf(0.25);
        assert!((adjusted_cutoff(at_quarter, 0.25) - 20.0 * (1000.0f32).powf(0.5)).abs() < 0.05);
        assert!((adjusted_cutoff(632.0, 1.0) - 20000.0).abs() < 1.0);
        assert!(adjusted_resonance(0.3, -0.5).abs() < 1e-7);

        assert!(ChannelMisc::default().levels.neutral());
        assert_eq!(LevelAdjust::default().volume, 1.0);
        // the rest of the view's Song.h defaults
        let m = ChannelMisc::default();
        assert!(m.full_porta && !m.mono && !m.porta && m.main_pitch && !m.add_to_key);
        assert_eq!((m.porta_beats, m.pitch_range, m.root_note), (0.125, 2, 60));
    }

    #[test]
    fn level_volume_texts() {
        assert_eq!(level_volume_text(1.468), "147%  10.3dB  3.28");
        assert_eq!(level_volume_text(1.0), "100%  0.0dB  1.00");
        assert_eq!(level_volume_text(1.063), "106%  1.4dB  1.18");
        assert_eq!(level_volume_text(0.0), "0%  -INF dB  0.00");
        assert!(level_volume_text(2.0).starts_with("200%  "));
        assert!(level_volume_text(9.0).starts_with("200%  ")); // clamped
    }
}
