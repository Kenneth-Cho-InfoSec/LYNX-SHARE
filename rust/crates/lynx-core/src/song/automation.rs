//! Automation targets, points and pattern events. Port of the automation types of `Song.h`.

use crate::cowvector::CowVector;
use crate::flcurve;

use super::meter::PPQ;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AutomationTargetKind {
    #[default]
    None,
    ChannelVolume,
    ChannelPan,
    ChannelParam,
    MixerVolume,
    MixerPan,
    EffectParam,
    Tempo,
    EffectMix,
    MixerSend,
    VcaLevel,
    ChannelAdjust,
    Crossfader,
    ModulatorMacro,
}

impl AutomationTargetKind {
    /// The C++ `(AutomationTargetKind) int` cast: a stored enum value back to the variant.
    pub fn from_int(v: i32) -> Self {
        use AutomationTargetKind::*;
        match v {
            1 => ChannelVolume,
            2 => ChannelPan,
            3 => ChannelParam,
            4 => MixerVolume,
            5 => MixerPan,
            6 => EffectParam,
            7 => Tempo,
            8 => EffectMix,
            9 => MixerSend,
            10 => VcaLevel,
            11 => ChannelAdjust,
            12 => Crossfader,
            13 => ModulatorMacro,
            _ => None,
        }
    }
    pub fn to_int(self) -> i32 {
        self as i32
    }
}

pub mod leveladjust {
    pub const PAN: i32 = 0;
    pub const VOLUME: i32 = 1;
    pub const MOD_X: i32 = 3;
    pub const MOD_Y: i32 = 4;
    pub fn valid(param: i32) -> bool {
        param == PAN || param == VOLUME || param == MOD_X || param == MOD_Y
    }
}

pub const MIN_TEMPO: f64 = 10.0;
pub const MAX_TEMPO: f64 = 522.0;

pub fn tempo_from_value(v: f32) -> f64 {
    MIN_TEMPO + (MAX_TEMPO - MIN_TEMPO) * v as f64
}

pub fn value_from_tempo(bpm: f64) -> f32 {
    ((bpm - MIN_TEMPO) / (MAX_TEMPO - MIN_TEMPO)) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct AutomationTarget {
    pub kind: AutomationTargetKind,
    pub index: i32,
    pub slot: i32,
    pub param: i32,
}

// A pattern's own parameter event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternEvent {
    pub tick: i64,
    pub value: f32,
}

impl Default for PatternEvent {
    fn default() -> Self {
        Self { tick: 0, value: 0.5 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatternEvents {
    pub target: AutomationTarget,
    pub events: Vec<PatternEvent>,
}

impl PatternEvents {
    // The last event at or before `tick` (0.5 without events).
    pub fn value_at(&self, tick: f64) -> f32 {
        if self.events.is_empty() {
            return 0.5;
        }
        let n = self.events.partition_point(|e| (e.tick as f64) <= tick);
        if n == 0 {
            self.events.first().unwrap().value
        } else {
            self.events[n - 1].value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomationPoint {
    pub tick: i64,
    pub value: f32,
    pub tension: f32,
    pub mode: u8,
}

impl AutomationPoint {
    // LYNX's bend law before round 190bw; never offered in a menu.
    pub const LEGACY_CURVE: u8 = 255;
}

impl Default for AutomationPoint {
    fn default() -> Self {
        Self { tick: 0, value: 0.5, tension: 0.0, mode: 0 }
    }
}

// FL's clip LFO.
#[derive(Clone, Debug, PartialEq)]
pub struct AutomationLfo {
    pub on: bool,
    pub level: i32,
    pub add: bool,
    pub flags: i32,
    pub speed: i32,
    pub tension: i32,
    pub skew: i32,
    pub pulse_width: i32,
    pub phase: u32,
    pub range: f32,
    pub amp: Vec<AutomationPoint>,
    pub fl: AutomationLfoFl,
}

// FL's articulator fields LYNX does not use, kept so an imported .flp clip writes back byte for byte.
#[derive(Clone, Debug, PartialEq)]
pub struct AutomationLfoFl {
    pub present: bool,
    pub main_flags: i32,
    pub main_enabled: i32,
    pub main_loop: [i32; 3],
    pub adsr: [i32; 4],
    pub lfo_loop: [i32; 3],
    pub raw_points: Vec<u8>,
    pub raw_amp: Vec<AutomationPoint>,
}

impl Default for AutomationLfoFl {
    fn default() -> Self {
        Self {
            present: false,
            main_flags: 1,
            main_enabled: -1,
            main_loop: [-1, -1, -1],
            adsr: [128, 128, 0, 128],
            lfo_loop: [-1, -1, -1],
            raw_points: Vec::new(),
            raw_amp: Vec::new(),
        }
    }
}

impl Default for AutomationLfo {
    fn default() -> Self {
        Self {
            on: false,
            level: 64,
            add: false,
            flags: 1,
            speed: 45819,
            tension: 0,
            skew: 0,
            pulse_width: 0,
            phase: 0,
            range: 1.0,
            amp: vec![AutomationPoint { tick: 0, value: 1.0, tension: 0.0, mode: 0 }],
            fl: AutomationLfoFl::default(),
        }
    }
}

// An automation clip (or a controller link) driving one target.
#[derive(Clone, Debug, PartialEq)]
pub struct Automation {
    pub name: String,
    pub target: AutomationTarget,
    pub points: CowVector<AutomationPoint>,
    pub lfo: AutomationLfo,
    pub source: AutomationLiveSource,
    pub curve: Vec<f32>,
    pub record_live: bool,
    pub links: Vec<AutomationLink>,
    pub colour: u32,
    pub tempo_markers: bool,
    pub uid: u64,
    pub rack_slot: i32,
    pub range_min: f32,
    pub range_max: f32,
    pub points_min: f32,
    pub points_max: f32,
    pub muted: bool,
}

// A live source: output `output` of the controller effect in slot (track, slot), or a channel's controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomationLiveSource {
    pub track: i32,
    pub slot: i32,
    pub output: i32,
    pub channel: i32,
}

impl Default for AutomationLiveSource {
    fn default() -> Self {
        Self { track: -1, slot: 0, output: 0, channel: -1 }
    }
}

// One of an automation clip's target links.
#[derive(Clone, Debug, PartialEq)]
pub struct AutomationLink {
    pub target: AutomationTarget,
    pub formula: String,
    pub scale: Vec<f32>,
}

impl Default for AutomationLink {
    fn default() -> Self {
        Self { target: AutomationTarget::default(), formula: String::new(), scale: Vec::new() }
    }
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            name: String::new(),
            target: AutomationTarget::default(),
            points: CowVector::new(),
            lfo: AutomationLfo::default(),
            source: AutomationLiveSource::default(),
            curve: Vec::new(),
            record_live: false,
            links: Vec::new(),
            colour: 0,
            tempo_markers: false,
            uid: 0,
            rack_slot: -1,
            range_min: 0.0,
            range_max: 1.0,
            points_min: 0.0,
            points_max: 1.0,
            muted: false,
        }
    }
}

impl Automation {
    pub fn is_live(&self) -> bool {
        self.source.track >= 0 || self.source.channel >= 0
    }
    pub fn reranged(&self) -> bool {
        self.range_min != self.points_min || self.range_max != self.points_max
    }

    // The tick of the last point (minimum 1).
    pub fn length(&self) -> i64 {
        match self.points.back() {
            None => 1,
            Some(p) => p.tick.max(1),
        }
    }

    pub fn map_live(&self, v: f32) -> f32 {
        sample_curve(&self.curve, v)
    }

    // A played value from pointsMin..pointsMax into rangeMin..rangeMax.
    pub fn rerange(&self, v: f32) -> f32 {
        let span = self.points_max - self.points_min;
        let x = if span.abs() > 1.0e-9 { (v - self.points_min) / span } else { 0.0 };
        (self.range_min + (self.range_max - self.range_min) * x).clamp(0.0, 1.0)
    }

    pub fn value_at(&self, tick: f64) -> f32 {
        automation_curve_at(self.points.vec(), tick)
    }

    // What plays at `tick` of the clip at song position `songTick`.
    pub fn play_at(&self, tick: f64, song_tick: f64) -> f32 {
        let v = if self.lfo.on { self.lfo.apply(self.value_at(tick), tick, song_tick) } else { self.value_at(tick) };
        if self.reranged() {
            self.rerange(v)
        } else {
            v
        }
    }
}

impl AutomationLink {
    // `v` through `scale` (clamped to 0..1; v itself when there is none).
    pub fn scaled(&self, v: f32) -> f32 {
        sample_curve(&self.scale, v)
    }
}

fn sample_curve(curve: &[f32], v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if curve.len() < 2 {
        return v;
    }
    let x = v * (curve.len() - 1) as f32;
    let i = (x as usize).min(curve.len() - 2);
    let f = x - i as f32;
    (curve[i] + (curve[i + 1] - curve[i]) * f).clamp(0.0, 1.0)
}

// The automation curve's value at `tick` (before the first point = first value; after the last = last).
pub fn automation_curve_at(points: &[AutomationPoint], tick: f64) -> f32 {
    if points.is_empty() {
        return 0.5;
    }
    if tick <= points[0].tick as f64 {
        return points[0].value;
    }
    for i in 1..points.len() {
        let a = points[i - 1];
        let b = points[i];
        if tick < b.tick as f64 {
            let span = (b.tick - a.tick).max(1) as f64;
            let x = (tick - a.tick as f64) / span;
            if a.mode == AutomationPoint::LEGACY_CURVE || (a.mode == 0 && a.tension == 0.0) {
                // a straight segment, or an older project's bend: the same float arithmetic as before
                let mut t = x as f32;
                if a.tension != 0.0 {
                    t = t.powf(2.0f32.powf(a.tension * 3.0));
                }
                return a.value + (b.value - a.value) * t;
            }
            return (a.value as f64 + (b.value as f64 - a.value as f64) * automation_segment_shape(points, i - 1, x)) as f32;
        }
    }
    points[points.len() - 1].value
}

// The curve of segment `k` at `x` (0..1), from its mode and tension.
pub fn automation_segment_shape(points: &[AutomationPoint], k: usize, x: f64) -> f64 {
    if k + 1 >= points.len() {
        return x;
    }
    let a = points[k];
    let b = points[k + 1];
    if a.mode == AutomationPoint::LEGACY_CURVE {
        // LYNX's law before: a power curve
        return if a.tension != 0.0 { x.powf(2.0f64.powf(a.tension as f64 * 3.0)) } else { x };
    }
    if a.mode as i32 != flcurve::SMOOTH {
        return flcurve::shape(a.mode as i32, -a.tension, x);
    }

    // Smooth: the slopes come from the neighbouring segments that are Smooth too
    let mut before = flcurve::SmoothSide::default();
    let mut after = flcurve::SmoothSide::default();
    if k > 0 && points[k - 1].mode as i32 == flcurve::SMOOTH {
        before.smooth = true;
        before.dx = (a.tick - points[k - 1].tick) as f64;
        before.y = points[k - 1].value as f64;
    }
    if k + 2 < points.len() && b.mode as i32 == flcurve::SMOOTH {
        after.smooth = true;
        after.dx = (points[k + 2].tick - b.tick) as f64;
        after.y = points[k + 2].value as f64;
    }
    flcurve::evaluate(
        &flcurve::prepare_smooth(-a.tension, (b.tick - a.tick) as f64, a.value as f64, b.value as f64, &before, &after),
        x,
    )
}

impl AutomationLfo {
    pub fn is_default(&self) -> bool {
        *self == AutomationLfo::default()
    }

    // FL's speed → cycles per beat.
    pub fn cycles_per_beat(speed: i32) -> f64 {
        (10001.0f64.powf(speed as f64 / 65536.0) - 1.0) / 625.0
    }

    pub fn speed_for_beats(beats_per_cycle: f64) -> i32 {
        if beats_per_cycle <= 0.0 {
            return 65536;
        }
        let speed = 65536.0 * (625.0 / beats_per_cycle + 1.0).ln() / 10001.0f64.ln();
        (speed.round() as i64).clamp(512, 65536) as i32
    }

    pub fn shape(phase: u32, tension_knob: i32, skew_knob: i32, pulse_width_knob: i32, unipolar: bool) -> f32 {
        const FULL: f64 = 4294967296.0; // 2^32: one cycle
        let p = pulse_width_knob as f64 / 128.0;
        let s = skew_knob as f64 / 256.0;
        let s7 = if p > 0.0 { ((1.0 - p) * FULL - 1.0).round() } else { 4294967295.0 };
        let d = (((1.0 - p) * 0.5 - s * (1.0 - p.abs())) * FULL).clamp(1.0, s7 - 1.0);
        let s5 = d.round();
        let s6 = if p < 0.0 { (d + p * FULL).round().max(1.0) } else { s5 };
        let phi = phase as f64;

        let x: f64;
        if phi > s7 {
            return 1.0; // the pulse's top (p > 0)
        }
        if phi < s6 {
            x = 1.0 - phi * (2.0 / s6); // falling +1 → −1
        } else if phi < s5 {
            return -1.0; // the pulse's bottom (p < 0)
        } else {
            x = (phi - s5) * (2.0 / (s7 - s5)) - 1.0; // rising −1 → +1
        }

        // tension: T = sign(t)·((1e18)^((21^(|t|/128) − 1)·0.05) − 1)
        let t = tension_knob as f64;
        let big_t = if t == 0.0 {
            0.0
        } else {
            (if t > 0.0 { 1.0 } else { -1.0 })
                * (9.99999984e17f64.powf((21.0f64.powf(t.abs() / 128.0) - 1.0) * 0.05) - 1.0)
        };
        let curve = |a: f64| -> f64 {
            if big_t == 0.0 {
                return a;
            }
            if big_t > 0.0 {
                return 1.0 - ((big_t + 1.0).powf(1.0 - a) - 1.0) / big_t;
            }
            ((1.0 - big_t).powf(a) - 1.0) / -big_t
        };
        let y = if unipolar { 2.0 * curve((x + 1.0) * 0.5) - 1.0 } else if x < 0.0 { -curve(-x) } else { curve(x) };
        y.clamp(-1.0, 1.0) as f32
    }

    // The LFO alone: amplitude × waveform, −1..1.
    pub fn output(&self, clip_tick: f64, song_tick: f64) -> f32 {
        const FULL: f64 = 4294967296.0;
        // the amplitude points are bipolar: 0.5 = no swing, 1 = full, 0 = full and inverted
        let amplitude = 2.0 * automation_curve_at(&self.amp, clip_tick) - 1.0;
        // the start: the middle of the rising ramp plus the phase knob
        let p = self.pulse_width as f64 / 128.0;
        let sk = self.skew as f64 / 256.0;
        let s7 = if p > 0.0 { ((1.0 - p) * FULL - 1.0).round() } else { 4294967295.0 };
        let s5 = ((((1.0 - p) * 0.5 - sk * (1.0 - p.abs())) * FULL).clamp(1.0, s7 - 1.0)).round();
        let start = (s5 + (s7 - s5) * 0.5 + 1.0 + self.phase as f64) % FULL;
        // frozen: no movement inside the clip; global: the phase runs with the song
        let frozen = self.flags & 8 != 0;
        let global = self.flags & 2 != 0;
        let beats = if frozen { 0.0 } else { (if global { song_tick } else { clip_tick }).max(0.0) / PPQ as f64 };
        let mut cycles = beats * Self::cycles_per_beat(self.speed);
        cycles -= cycles.floor();
        let at = ((start + cycles * FULL) % FULL) as u32;
        amplitude * Self::shape(at, self.tension, self.skew, self.pulse_width, self.flags & 4 != 0)
    }

    // The clip's value with the LFO at `clipTick` and `songTick`.
    pub fn apply(&self, value: f32, clip_tick: f64, song_tick: f64) -> f32 {
        // add mode out += L·amount; multiply mode out *= 1 + 2·L·amount, at half the waveform
        let amount = self.level as f32 / 128.0 * self.range;
        let l = 0.5 * self.output(clip_tick, song_tick);
        let out = if self.add { value + l * amount } else { value * (1.0 + 2.0 * l * amount) };
        out.clamp(0.0, 1.0)
    }
}

// The mode of segment `point` (the point before it shapes it), or -1.
pub fn automation_point_mode(points: &[AutomationPoint], point: i32) -> i32 {
    if point < 1 || point >= points.len() as i32 {
        return -1;
    }
    let m = points[(point - 1) as usize].mode;
    if (m as i32) < flcurve::MODE_COUNT { m as i32 } else { -1 }
}

pub fn set_automation_point_mode(points: &mut [AutomationPoint], point: i32, mode: i32) {
    if point < 1 || point >= points.len() as i32 || mode < 0 || mode >= flcurve::MODE_COUNT {
        return;
    }
    points[(point - 1) as usize].mode = mode as u8;
}

// Inserts `p` at its tick; splitting a segment keeps its curve on the part after the new point.
pub fn insert_automation_point(points: &mut Vec<AutomationPoint>, mut p: AutomationPoint, mode: i32, tension: f32) -> i32 {
    let index = points.partition_point(|q| q.tick <= p.tick) as i32;
    let m = mode.clamp(0, flcurve::MODE_COUNT - 1) as u8;
    p.mode = 0;
    p.tension = 0.0;
    if index > 0 {
        let len = points.len();
        let before = &mut points[(index - 1) as usize];
        if (index as usize) < len {
            p.mode = before.mode;
            p.tension = before.tension;
        }
        before.mode = m;
        before.tension = tension.clamp(-1.0, 1.0);
    }
    points.insert(index as usize, p);
    index
}

pub fn erase_automation_point(points: &mut Vec<AutomationPoint>, point: i32) {
    if point < 0 || point >= points.len() as i32 {
        return;
    }
    if point > 0 {
        let last = point + 1 == points.len() as i32;
        let (mode, tension) = if last {
            (0, 0.0)
        } else {
            (points[point as usize].mode, points[point as usize].tension)
        };
        let before = &mut points[(point - 1) as usize];
        before.mode = mode;
        before.tension = tension;
    }
    points.remove(point as usize);
}

pub fn set_automation_segment_tension(points: &mut [AutomationPoint], segment: i32, tension: f32) {
    if segment < 0 || segment >= points.len() as i32 {
        return;
    }
    let p = &mut points[segment as usize];
    p.tension = tension.clamp(-1.0, 1.0);
    if p.mode == AutomationPoint::LEGACY_CURVE {
        p.mode = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_maps_between_fls_range() {
        assert_eq!(tempo_from_value(0.0), MIN_TEMPO);
        assert_eq!(tempo_from_value(1.0), MAX_TEMPO);
        assert!((tempo_from_value(value_from_tempo(120.0)) - 120.0).abs() < 1e-9);
        assert!((value_from_tempo(120.0) - (120.0 - 10.0) / (522.0 - 10.0)).abs() < 1e-9);
    }

    #[test]
    fn targets_and_levels() {
        let a = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, slot: 0, param: 0 };
        assert_eq!(a, AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() });
        assert_ne!(a, AutomationTarget { param: 1, ..a });
        assert!(leveladjust::valid(leveladjust::PAN));
        assert!(leveladjust::valid(leveladjust::VOLUME));
        assert!(leveladjust::valid(leveladjust::MOD_X));
        assert!(leveladjust::valid(leveladjust::MOD_Y));
        assert!(!leveladjust::valid(2));
        assert_eq!(AutomationPoint::default(), AutomationPoint { tick: 0, value: 0.5, tension: 0.0, mode: 0 });
        assert_eq!(AutomationPoint::LEGACY_CURVE, 255);
        assert_eq!(PatternEvent::default().value, 0.5);
    }

    #[test]
    fn pattern_events_hold_the_last_value() {
        let e = PatternEvents::default();
        assert_eq!(e.value_at(100.0), 0.5);
        let e = PatternEvents {
            events: vec![
                PatternEvent { tick: 10, value: 0.2 },
                PatternEvent { tick: 20, value: 0.8 },
            ],
            ..Default::default()
        };
        assert_eq!(e.value_at(0.0), 0.2);
        assert_eq!(e.value_at(10.0), 0.2);
        assert_eq!(e.value_at(19.0), 0.2);
        assert_eq!(e.value_at(20.0), 0.8);
        assert_eq!(e.value_at(1000.0), 0.8);
    }

    #[test]
    fn the_curve_interpolates_and_clamps() {
        let p = vec![
            AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
            AutomationPoint { tick: 960, value: 1.0, ..Default::default() },
        ];
        assert_eq!(automation_curve_at(&p, -10.0), 0.0);
        assert!((automation_curve_at(&p, 480.0) - 0.5).abs() < 1e-6);
        assert_eq!(automation_curve_at(&p, 960.0), 1.0);
        assert_eq!(automation_curve_at(&p, 5000.0), 1.0);
        assert_eq!(automation_curve_at(&[], 0.0), 0.5);
        let mut a = Automation { points: CowVector::from_vec(p), ..Default::default() };
        assert_eq!(a.length(), 960);
        assert_eq!(Automation::default().length(), 1);
        a.points_min = 0.0;
        a.points_max = 1.0;
        a.range_min = 0.0;
        a.range_max = 0.5;
        assert!(a.reranged());
        assert_eq!(a.rerange(1.0), 0.5);
        assert_eq!(a.rerange(0.0), 0.0);
        a.range_max = 1.0;
        assert!(!a.reranged());
    }

    #[test]
    fn link_scale_and_live_curve() {
        let l = AutomationLink { scale: vec![0.0, 0.5, 1.0], ..Default::default() };
        assert_eq!(l.scaled(0.0), 0.0);
        assert_eq!(l.scaled(0.5), 0.5);
        assert_eq!(l.scaled(1.0), 1.0);
        assert_eq!(AutomationLink::default().scaled(0.3), 0.3);
        let a = Automation { curve: vec![1.0, 0.0], ..Default::default() };
        assert_eq!(a.map_live(0.0), 1.0);
        assert_eq!(a.map_live(1.0), 0.0);
        assert_eq!(Automation::default().map_live(0.7), 0.7);
    }

    #[test]
    fn lfo_speed_round_trips() {
        let l = AutomationLfo::default();
        assert!(l.is_default());
        assert!(!AutomationLfo { on: true, ..Default::default() }.is_default());
        assert!((AutomationLfo::cycles_per_beat(45819) - 1.0).abs() < 1e-3);
        for beats in [0.25, 1.0, 4.0] {
            let speed = AutomationLfo::speed_for_beats(beats);
            assert!((AutomationLfo::cycles_per_beat(speed) * beats - 1.0).abs() < 1e-2);
        }
        assert_eq!(AutomationLfo::speed_for_beats(0.0), 65536);
        assert_eq!(AutomationLfo::speed_for_beats(1e9), 512);
    }

    #[test]
    fn lfo_shape_is_bounded_and_the_output_moves() {
        for phase in [0u32, 1 << 20, 1 << 30, u32::MAX] {
            let v = AutomationLfo::shape(phase, 0, 0, 0, false);
            assert!((-1.0..=1.0).contains(&v));
            let u = AutomationLfo::shape(phase, 0, 0, 0, true);
            assert!((-1.0..=1.0).contains(&u));
        }
        let l = AutomationLfo::default();
        let at0 = l.output(0.0, 0.0);
        let at1 = l.output(240.0, 240.0);
        assert_ne!(at0, at1);
        // a frozen LFO does not move
        let frozen = AutomationLfo { flags: 8, ..Default::default() };
        assert_eq!(frozen.output(0.0, 0.0), frozen.output(960.0, 960.0));
        // apply stays in 0..1
        for v in [0.0f32, 0.5, 1.0] {
            assert!((0.0..=1.0).contains(&l.apply(v, 100.0, 100.0)));
        }
    }
}
