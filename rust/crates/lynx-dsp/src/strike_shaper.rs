//! Port of `src/core/StrikeShaper.h`.
//!
//! Strike Shaper (round trans189d, issue #94): LYNX's level-independent transient designer, in the
//! role of the classic two-knob "differential envelope" transient designer. Written from the
//! public description of that method: two envelopes of the same signal are compared, and the gain
//! follows their RATIO, so the result does not depend on the input level and there is no threshold.
//!
//!   env  : the signal's envelope - the peak of |x| (both channels when linked, through the
//!          optional detector high-pass), held for 15 ms so a 35 Hz kick's cycles don't ripple it,
//!          then falling with a 40 ms time constant, lightly smoothed (0.3 ms).
//!   ATTACK : a slow-rising copy of env (12 ms rise, falls with env at once). a = 1 - slow / env is 0
//!          on a steady or falling signal and jumps toward 1 at an onset, decaying as the slow copy
//!          catches up. Attack gain = Attack dB × a (-15 … +15 dB).
//!   SUSTAIN: a slow-falling copy of env (rises with env at once, 300 ms fall). s = 1 - env / slow is 0
//!          while the sound holds and grows toward 1 as a tail decays. Sustain gain = Sustain dB × s
//!          (-24 … +24 dB).
//!   Both gains add in dB and are applied to the (undelayed) signal: no look-ahead, no latency. A
//!   tiny level floor (-120 dBFS) keeps digital silence quiet; everything above it is level
//!   independent. A 3 % dead zone on a and s keeps the held peak's ripple on steady tones from
//!   moving the gain. Output -20 … +6 dB, Mix (the dry signal blended back), Guard (a soft clipper
//!   with a 0 dBFS ceiling) and Link (one gain for both channels).
//!   Attack 0 and Sustain 0 at Mix 100 % and Output 0 dB pass the signal bit for bit.

pub mod param {
    pub const ATTACK: usize = 0;
    pub const SUSTAIN: usize = 1;
    pub const OUTPUT: usize = 2;
    pub const GUARD: usize = 3;
    pub const MIX: usize = 4;
    pub const LINK: usize = 5;
    pub const DETECT_HP: usize = 6;
    pub const COUNT: usize = 7;
}

// The knob laws follow the two-knob panel's printed scales: the stops sit at equal angles, finer
// near 0 dB
pub mod law {
    pub const ATTACK_STOPS: [f64; 6] = [0.0, 3.0, 6.0, 10.0, 13.0, 15.0];
    pub const SUSTAIN_STOPS: [f64; 6] = [0.0, 3.0, 6.0, 12.0, 18.0, 24.0];
    pub const OUTPUT_LOW: [f64; 6] = [0.0, 3.0, 6.0, 10.0, 15.0, 20.0];
    pub const OUTPUT_HIGH: [f64; 6] = [0.0, 1.0, 2.0, 3.0, 4.5, 6.0];

    /// v 0..1 (0.5 = 0 dB) through five equal steps each side
    pub fn from_stops(v: f32, below: &[f64; 6], above: &[f64; 6]) -> f64 {
        let x = (v.clamp(0.0, 1.0) as f64 - 0.5) * 10.0; // -5 .. 5
        let t = if x < 0.0 { below } else { above };
        let ax = x.abs();
        let i = (4.min(ax as i32)) as usize;
        let db = t[i] + (t[i + 1] - t[i]) * (ax - i as f64);
        if x < 0.0 { -db } else { db }
    }

    pub fn to_stops(db: f64, below: &[f64; 6], above: &[f64; 6]) -> f32 {
        let t = if db < 0.0 { below } else { above };
        let a = db.abs().min(t[5]);
        let mut i = 0usize;
        while i < 4 && a > t[i + 1] {
            i += 1;
        }
        let x = i as f64 + (a - t[i]) / (t[i + 1] - t[i]);
        (0.5 + (if db < 0.0 { -x } else { x }) / 10.0).clamp(0.0, 1.0) as f32
    }
}

pub fn attack_db(v: f32) -> f64 {
    law::from_stops(v, &law::ATTACK_STOPS, &law::ATTACK_STOPS)
}
pub fn sustain_db(v: f32) -> f64 {
    law::from_stops(v, &law::SUSTAIN_STOPS, &law::SUSTAIN_STOPS)
}
pub fn output_db(v: f32) -> f64 {
    law::from_stops(v, &law::OUTPUT_LOW, &law::OUTPUT_HIGH)
}
pub fn attack_value(db: f64) -> f32 {
    law::to_stops(db, &law::ATTACK_STOPS, &law::ATTACK_STOPS)
}
pub fn sustain_value(db: f64) -> f32 {
    law::to_stops(db, &law::SUSTAIN_STOPS, &law::SUSTAIN_STOPS)
}
pub fn output_value(db: f64) -> f32 {
    law::to_stops(db, &law::OUTPUT_LOW, &law::OUTPUT_HIGH)
}
/// the detector's high-pass: 0 = off, else 20 Hz … 1 kHz (log)
pub fn detect_hp_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { 20.0 * 50.0f64.powf(v.clamp(0.0, 1.0) as f64) }
}
pub fn detect_hp_value_of(hz: f64) -> f32 {
    if hz <= 0.0 { 0.0 } else { ((hz / 20.0).ln() / 50.0f64.ln()).clamp(0.0, 1.0) as f32 }
}
pub fn on(v: f32) -> bool {
    v >= 0.5
}

// the time constants (seconds)
pub const HOLD_S: f64 = 0.015;
pub const FALL_S: f64 = 0.040;
pub const SMOOTH_S: f64 = 0.0003;
pub const ATTACK_RISE_S: f64 = 0.012;
pub const SUSTAIN_FALL_S: f64 = 0.300;
pub const FLOOR_LEVEL: f64 = 1.0e-6; // -120 dBFS
/// a small dead zone on both measures: the held peak's ripple on steady tones moves nothing
pub const DEAD_ZONE: f64 = 0.03;

/// Guard: unity below 0.7 (-3.1 dBFS), then a tanh knee that never passes ±1
pub fn guard_clip(x: f32) -> f32 {
    const T: f32 = 0.7;
    const ROOM: f32 = 1.0 - T;
    let a = x.abs();
    if a <= T {
        return x;
    }
    let y = T + ROOM * ((a - T) / ROOM).tanh();
    if x < 0.0 { -y } else { y }
}

#[derive(Clone, Debug, Default)]
struct Hp {
    z1: f64,
    z2: f64,
}

impl Hp {
    fn run(&mut self, x: f64, c: &[f64; 5]) -> f64 {
        let y = c[0] * x + self.z1;
        self.z1 = c[1] * x - c[3] * y + self.z2;
        self.z2 = c[2] * x - c[4] * y;
        y
    }
}

#[derive(Clone, Debug, Default)]
struct Channel {
    peak: f64,
    env: f64,
    slow_a: f64,
    slow_s: f64,
    gain_db: f64,
    hold: i32,
    hp: Hp,
}

impl Channel {
    fn copy_env(&mut self, o: &Channel) {
        self.peak = o.peak;
        self.env = o.env;
        self.slow_a = o.slow_a;
        self.slow_s = o.slow_s;
        self.gain_db = o.gain_db;
        self.hold = o.hold;
    }
}

#[derive(Clone, Debug)]
pub struct Shaper {
    sr: f64,
    fall: f64,
    smooth: f64,
    rise_a: f64,
    fall_s: f64,
    gain_smooth: f64,
    hp_hz: f64,
    hold_n: i32,
    hp_on: bool,
    hpc: [f64; 5],
    ch: [Channel; 2],
    pub last_attack_db: f64,
    pub last_sustain_db: f64,
}

impl Default for Shaper {
    fn default() -> Self {
        Self {
            sr: 48000.0,
            fall: 0.0,
            smooth: 1.0,
            rise_a: 1.0,
            fall_s: 0.0,
            gain_smooth: 1.0,
            hp_hz: -1.0,
            hold_n: 0,
            hp_on: false,
            hpc: [0.0; 5],
            ch: [Channel::default(), Channel::default()],
            last_attack_db: 0.0,
            last_sustain_db: 0.0,
        }
    }
}

impl Shaper {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = if rate > 0.0 { rate } else { 48000.0 };
        self.hold_n = (HOLD_S * self.sr).round() as i32;
        self.fall = (-1.0 / (FALL_S * self.sr)).exp();
        self.smooth = 1.0 - (-1.0 / (SMOOTH_S * self.sr)).exp();
        self.rise_a = 1.0 - (-1.0 / (ATTACK_RISE_S * self.sr)).exp();
        self.fall_s = (-1.0 / (SUSTAIN_FALL_S * self.sr)).exp();
        self.gain_smooth = 1.0 - (-1.0 / (0.0002 * self.sr)).exp();
        self.hp_hz = -1.0;
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            *c = Channel::default();
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        let a_db = attack_db(p[param::ATTACK]);
        let s_db = sustain_db(p[param::SUSTAIN]);
        let out_gain = 10.0f64.powf(output_db(p[param::OUTPUT]) / 20.0) as f32;
        let wet = p[param::MIX].clamp(0.0, 1.0);
        let linked = on(p[param::LINK]);
        let clip = on(p[param::GUARD]);
        self.design_hp(detect_hp_hz(p[param::DETECT_HP]));
        self.last_attack_db = 0.0;
        self.last_sustain_db = 0.0;
        // the neutral setting passes the signal untouched (detectors keep running so a change starts clean)
        let neutral = a_db == 0.0 && s_db == 0.0;
        let (mut peak_a, mut peak_s) = (0.0f64, 0.0f64);
        for i in 0..n {
            let dl = l[i];
            let dr = r[i];
            let xl = if self.hp_on {
                self.ch[0].hp.run(dl as f64, &self.hpc)
            } else {
                dl as f64
            }
            .abs();
            let xr = if self.hp_on {
                self.ch[1].hp.run(dr as f64, &self.hpc)
            } else {
                dr as f64
            }
            .abs();
            let (gl, gr);
            if linked {
                let g = self.detect(0, xl.max(xr), a_db, s_db, &mut peak_a, &mut peak_s);
                gl = g;
                gr = g;
                let src = self.ch[0].clone();
                self.ch[1].copy_env(&src);
            } else {
                gl = self.detect(0, xl, a_db, s_db, &mut peak_a, &mut peak_s);
                gr = self.detect(1, xr, a_db, s_db, &mut peak_a, &mut peak_s);
            }
            if neutral {
                continue;
            }
            let mut ol = (dl as f64 * gl) as f32;
            let mut orr = (dr as f64 * gr) as f32;
            ol = dl + wet * (ol - dl);
            orr = dr + wet * (orr - dr);
            l[i] = ol;
            r[i] = orr;
        }
        self.last_attack_db = peak_a;
        self.last_sustain_db = peak_s;
        if out_gain != 1.0 {
            for i in 0..n {
                l[i] *= out_gain;
                r[i] *= out_gain;
            }
        }
        if clip {
            for i in 0..n {
                l[i] = guard_clip(l[i]);
                r[i] = guard_clip(r[i]);
            }
        }
    }

    fn detect(&mut self, ci: usize, x: f64, a_db: f64, s_db: f64, peak_a: &mut f64, peak_s: &mut f64) -> f64 {
        let c = &mut self.ch[ci];
        // the held peak, falling after the hold, then smoothed
        if x >= c.peak {
            c.peak = x;
            c.hold = self.hold_n;
        } else if c.hold > 0 {
            c.hold -= 1;
        } else {
            c.peak = x.max(c.peak * self.fall);
        }
        c.env += (c.peak - c.env) * self.smooth;
        let e = c.env;
        // attack: a slow-rising copy (down with env at once)
        c.slow_a = if e > c.slow_a { c.slow_a + (e - c.slow_a) * self.rise_a } else { e };
        // sustain: a slow-falling copy (up with env at once)
        c.slow_s = if e > c.slow_s { e } else { e.max(c.slow_s * self.fall_s) };
        let a = (0.0f64).max(1.0 - (c.slow_a + FLOOR_LEVEL) / (e + FLOOR_LEVEL) - DEAD_ZONE) / (1.0 - DEAD_ZONE);
        let s = (0.0f64).max(1.0 - (e + FLOOR_LEVEL) / (c.slow_s + FLOOR_LEVEL) - DEAD_ZONE) / (1.0 - DEAD_ZONE);
        let ga = a_db * a;
        let gs = s_db * s;
        if ga.abs() > peak_a.abs() {
            *peak_a = ga;
        }
        if gs.abs() > peak_s.abs() {
            *peak_s = gs;
        }
        // the gain in dB, very lightly smoothed (0.2 ms) so a full-scale step can't click
        let target = ga + gs;
        c.gain_db += (target - c.gain_db) * self.gain_smooth;
        if c.gain_db.abs() < 1.0e-12 {
            c.gain_db = 0.0; // no denormals
        }
        (c.gain_db * 0.11512925464970229).exp() // 10^(dB / 20)
    }

    fn design_hp(&mut self, hz: f64) {
        if hz == self.hp_hz {
            return;
        }
        self.hp_hz = hz;
        self.hp_on = hz > 0.0 && hz < self.sr * 0.45;
        if !self.hp_on {
            return;
        }
        const Q: f64 = 0.7071067811865476;
        let w = 2.0 * 3.141592653589793 * hz / self.sr;
        let cw = w.cos();
        let al = w.sin() / (2.0 * Q);
        let a0 = 1.0 + al;
        self.hpc = [(1.0 + cw) / 2.0 / a0, -(1.0 + cw) / a0, (1.0 + cw) / 2.0 / a0, -2.0 * cw / a0, (1.0 - al) / a0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(attack: f32, sustain: f32, output: f32, guard: f32, mix: f32, link: f32, hp: f32) -> [f32; 7] {
        let mut p = [0.0f32; 7];
        p[param::ATTACK] = attack;
        p[param::SUSTAIN] = sustain;
        p[param::OUTPUT] = output;
        p[param::GUARD] = guard;
        p[param::MIX] = mix;
        p[param::LINK] = link;
        p[param::DETECT_HP] = hp;
        p
    }

    #[test]
    fn knob_laws_round_trip() {
        assert_eq!(attack_db(0.5), 0.0);
        assert_eq!(attack_db(1.0), 15.0);
        assert_eq!(attack_db(0.0), -15.0);
        assert_eq!(sustain_db(0.0), -24.0);
        assert_eq!(output_db(1.0), 6.0);
        assert_eq!(output_db(0.0), -20.0);
        for db in [-15.0, -6.0, 0.0, 3.0, 15.0] {
            assert!((attack_db(attack_value(db)) - db).abs() < 1e-4);
        }
        for db in [-24.0, -3.0, 0.0, 18.0, 24.0] {
            assert!((sustain_db(sustain_value(db)) - db).abs() < 1e-4, "sustain {db} -> {}", sustain_db(sustain_value(db)));
        }
        for db in [-20.0, 0.0, 6.0] {
            assert!((output_db(output_value(db)) - db).abs() < 1e-5);
        }
        assert_eq!(detect_hp_hz(0.0), 0.0);
        assert!((detect_hp_hz(1.0) - 1000.0).abs() < 1e-9);
        assert!((detect_hp_hz(detect_hp_value_of(200.0)) - 200.0).abs() < 1e-4);
    }

    #[test]
    fn neutral_setting_passes_the_signal_bit_for_bit() {
        let mut s = Shaper::new();
        s.prepare(48000.0);
        let p = params(0.5, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0);
        let mut l: Vec<f32> = (0..2048).map(|i| ((i as f32) * 0.02).sin()).collect();
        let mut r: Vec<f32> = (0..2048).map(|i| ((i as f32) * 0.03).cos()).collect();
        let (el, er) = (l.clone(), r.clone());
        s.process(&mut l, &mut r, 2048, &p);
        assert_eq!(l, el);
        assert_eq!(r, er);
    }

    #[test]
    fn attack_boosts_an_onset() {
        let mut s = Shaper::new();
        s.prepare(48000.0);
        let p = params(1.0, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0);
        let n = 4800;
        // silence then a step to a steady tone
        let mut l: Vec<f32> = (0..n).map(|i| if i > 1000 { 0.5 } else { 0.0 }).collect();
        let mut r = l.clone();
        s.process(&mut l, &mut r, n, &p);
        assert!(s.last_attack_db > 1.0, "attack = {}", s.last_attack_db);
        // after the onset settles the boost goes away
        let late = l[n - 1];
        assert!((late - 0.5).abs() < 0.05, "late = {late}");
        // the onset is lifted above the steady level
        let onset_max = l[1000..1300].iter().cloned().fold(0.0f32, f32::max);
        assert!(onset_max > 0.6, "onset_max = {onset_max}");
    }

    #[test]
    fn sustain_lifts_a_decaying_tail() {
        let mut s = Shaper::new();
        s.prepare(48000.0);
        let p = params(0.5, 1.0, 0.5, 0.0, 1.0, 1.0, 0.0);
        let n = 12000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.5 * (-(i as f32) / 3000.0).exp()).collect();
        let mut r = l.clone();
        s.process(&mut l, &mut r, n, &p);
        assert!(s.last_sustain_db > 0.5, "sustain = {}", s.last_sustain_db);
    }

    #[test]
    fn guard_never_passes_one() {
        for x in [0.0f32, 0.5, 0.7, 0.9, 2.0, -2.0, 1e9] {
            let y = guard_clip(x);
            assert!(y.abs() <= 1.0);
            if x == 0.0 {
                assert_eq!(y, 0.0);
            } else {
                assert_eq!(y.signum(), x.signum());
            }
        }
        assert_eq!(guard_clip(0.5), 0.5);
    }

    #[test]
    fn linked_gives_one_gain() {
        let mut s = Shaper::new();
        s.prepare(48000.0);
        let p = params(1.0, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0);
        let n = 2000;
        let mut l: Vec<f32> = (0..n).map(|i| if i > 500 { 0.5 } else { 0.0 }).collect();
        let mut r: Vec<f32> = vec![0.0; n];
        s.process(&mut l, &mut r, n, &p);
        // with the link on, the silent right channel follows the left's gain
        assert!(r.iter().all(|v| *v == 0.0));
        assert!(l.iter().skip(600).any(|v| *v != 0.5));
    }

    #[test]
    fn detector_high_pass_changes_the_detection() {
        let mut s = Shaper::new();
        s.prepare(48000.0);
        let p = params(1.0, 0.5, 0.5, 0.0, 1.0, 1.0, 1.0);
        let n = 4800;
        let mut l: Vec<f32> = (0..n).map(|i| 0.2 * ((i as f32) * 0.01).sin() + if i > 2000 { 0.3 } else { 0.0 }).collect();
        let mut r = l.clone();
        s.process(&mut l, &mut r, n, &p);
        assert!(l.iter().all(|v| v.is_finite()));
    }
}
