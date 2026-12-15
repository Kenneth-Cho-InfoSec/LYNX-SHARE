//! Port of the Flangus and Flanger engines of `src/core/FlangusFastDist.{h,cpp}`
//! (`flangusfx` and `flangerfx`): FL's saved state (raw i32 controls, no version
//! except Flanger's leading version word), the slot-parameter mapping and
//! display text, and the exact interleaved-stereo render engines.
//!
//! The Fast Dist / host-shaper half of the same translation unit already lives
//! in [`crate::host_shaper`]; the mixer `Effect` wrappers of the C++ (which the
//! effect registry owns) are not part of this pure-logic port. Arithmetic keeps
//! the C++ float/double steps and order; Flangus's voices run on the x87 in
//! 80-bit `long double` in the C++, here on `f64` — the documented
//! approximation also used by `host_shaper`, absorbed by the test tolerance
//! (the C++ test's non-x86 tolerance, 2e-4).

use std::sync::OnceLock;

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
}

fn raw_from(v01: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v01 as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

/// FL's "L11" level law of a control (float steps, the exp in double; ln 11
/// as a float) — the same helper as `fastdistfx`'s.
fn level_law(n: f32) -> f32 {
    if n == 1.0 {
        return 1.0;
    }
    (((n * 2.39789534f32) as f64).exp() - 1.0) as f32 * 0.1
}

fn db_text(g: f64) -> String {
    if g <= 0.0 {
        "-inf dB".to_string()
    } else {
        format!("{:+.1} dB", 20.0 * g.log10())
    }
}

/// `std::llrint`: round to nearest, ties to even.
fn llrint(x: f64) -> i64 {
    x.round_ties_even() as i64
}

// =========================================================================== Flangus

/// Fruity Flangus (`flangusfx` of `FlangusFastDist.{h,cpp}`): eight raw
/// controls (order 1…9, depth/speed 0…1024, delay/spread 0…128,
/// cross/dry/wet −128…128) and the multi-voice swept-delay engine.
pub mod flangus {
    use super::{db_text, i32_at, level_law, llrint, norm, raw_from};

    pub const PARAMS: usize = 8;
    pub const MAX_ORDER: i32 = 9;
    /// Order, depth, speed, delay, spread, cross, dry, wet (raw).
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [4, 512, 768, 8, 128, -32, 96, 96];
    pub const RAW_MIN: [i32; PARAMS] = [1, 0, 0, 0, 0, -128, -128, -128];
    pub const RAW_MAX: [i32; PARAMS] = [9, 1024, 1024, 128, 128, 128, 128, 128];

    const MAX_VOICES: usize = 2 * MAX_ORDER as usize;
    const ENGINE_BLOCK: usize = 512; // the effect's FL-sized engine calls
    const MAX_BLOCK: usize = 4096;
    // the plugin's 20 per-voice spread factors
    const SPREAD_FACTOR: [f32; 20] = [
        0.967, 1.039, 1.021, 0.1013, 0.977, 1.033, 0.997, 0.971, 1.061, 0.947, 1.031, 0.1009, 1.063,
        0.953, 0.991, 1.049, 0.983, 1.051, 1.019, 1.069,
    ];

    /// FL's saved state: eight i32 in control order, no version; `None` below
    /// 32 bytes.
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 32 {
            return None;
        }
        let mut s = [0; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = i32_at(state, 4 * i);
        }
        Some(s)
    }

    /// The slot parameters (0…1) of the raw controls.
    pub fn to_params(s: &State) -> [f32; PARAMS] {
        let mut p = [0.0; PARAMS];
        for (i, v) in p.iter_mut().enumerate() {
            *v = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
        p
    }

    /// The raw controls of slot parameters (missing entries read as 0).
    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = raw_from(p.get(i).copied().unwrap_or(0.0), RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: i32) -> &'static str {
        match param {
            0 => "Order",
            1 => "Depth",
            2 => "Speed",
            3 => "Delay",
            4 => "Spread",
            5 => "Cross",
            6 => "Dry",
            7 => "Wet",
            _ => "",
        }
    }

    /// The signed level-law gain of a dry/wet/cross raw control: the L11 law
    /// of |x| (x = raw/128) with FL's sign rule — both zeroes (including
    /// −0.0) read as sign 0.
    pub fn control_gain(raw: i32) -> f32 {
        let x = raw as f32 * 0.0078125;
        let g = level_law((x as f64).abs() as f32);
        let b = x.to_bits();
        let sign: i32 = if b << 1 == 0 {
            0
        } else if b >> 31 != 0 {
            -1
        } else {
            1
        };
        g * sign as f32
    }

    /// The control's display text at slot value `v` (0…1). The raw value is
    /// read through the clamped parameter index; out-of-range parameters fall
    /// into the default percent case, as in the C++ switch.
    pub fn param_text(param: i32, v: f32) -> String {
        let p = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(v, RAW_MIN[p], RAW_MAX[p]);
        match param {
            0 => raw.to_string(),
            1 => format!("{:.1} ms", (11.0f64.powf(raw as f64 / 1024.0) - 1.0) * 109.25 / 44.1),
            3 => format!("{:.1} ms", (11.0f64.powf(raw as f64 / 128.0) - 1.0) * 441.0 / 44.1),
            6 | 7 => {
                let g = control_gain(raw);
                format!("{}{}", if g < 0.0 { "-" } else { "" }, db_text(g.abs() as f64))
            }
            2 => format!("{}%", (100.0 * raw as f64 / 1024.0).round() as i32),
            _ => format!("{}%", (100.0 * raw as f64 / 128.0).round() as i32),
        }
    }

    #[derive(Clone, Copy, Default)]
    struct Voice {
        d0: f32,
        gl: f32,
        gr: f32,
        center: f32,
        phase: u32,
        start: u32,
        rate: u32,
        ch: usize,
        s8: f32,
        s9: f32,
        s10: f32,
    }

    // framework gain ramp: start gain and per-frame step; the state jumps to
    // the (possibly limited) target
    fn ramp(state: &mut f32, target: f32, max_step: f32, n: usize, start: &mut f32, step: &mut f32) {
        *start = *state;
        *step = target - *start;
        if step.to_bits() == 0 {
            return;
        }
        *state = target;
        *step /= n as f32;
        if step.abs() > max_step {
            *step = max_step.copysign(*step);
            *state = *start + *step * n as f32;
            if (*state).to_bits() & 0x7fff_ffff < 0x3380_0000 {
                *state = 0.0;
                *step = -*start / n as f32;
            }
        }
    }

    // per-frame gains of the framework's SSE ramp: frame pairs step by 2s
    // (lane 0 from g, lane 2 from g + s); frames past the last multiple of 8
    // continue lane 0 by s
    fn ramp_gains(g: f32, s: f32, n: usize, out: &mut [f32]) {
        let s2 = s + s;
        let (mut a, mut b) = (g, g + s);
        let m = n / 8 * 8;
        let mut f = 0;
        while f < m {
            out[f] = a;
            out[f + 1] = b;
            a += s2;
            b += s2;
            f += 2;
        }
        while f < n {
            out[f] = a;
            a += s;
            f += 1;
        }
    }

    /// The plugin object: FL's control changes, sample rate, block size,
    /// flush, and the render (interleaved stereo).
    pub struct Engine {
        p: State,
        fs: i32,
        block: i32,
        max_step: f32,
        spread: f32,
        last_spread: f32,
        size: i64,
        maxd: i32,
        v: [Voice; MAX_VOICES],
        count: usize,
        dry: f32,
        wet: f32,
        dry_state: f32,
        wet_l: f32,
        wet_r: f32,
        line: Vec<f32>,
        cap: usize,
        w: usize,
        acc: Vec<f32>,
        g1: Vec<f32>,
        g2: Vec<f32>,
    }

    impl Default for Engine {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Engine {
        pub fn new() -> Self {
            let mut e = Self {
                p: [0; PARAMS],
                fs: 44100,
                block: 0,
                max_step: 0.001,
                spread: 0.0,
                last_spread: 0.0,
                size: 0,
                maxd: 0,
                v: [Voice::default(); MAX_VOICES],
                count: 0,
                dry: 0.0,
                wet: 0.0,
                dry_state: 0.0,
                wet_l: 0.0,
                wet_r: 0.0,
                line: Vec::new(),
                cap: 0,
                w: 0,
                acc: vec![0.0; 2 * MAX_BLOCK],
                g1: vec![0.0; MAX_BLOCK],
                g2: vec![0.0; MAX_BLOCK],
            };
            e.allocate(44100);
            e.p = DEFAULTS;
            // the constructor stores every control's default, then sends each
            // through ProcessParam
            for i in 0..PARAMS {
                e.set_param_raw(i as i32, DEFAULTS[i]);
            }
            e
        }

        fn allocate(&mut self, sample_rate: i32) {
            // the longest delay a voice can reach at this rate plus the
            // longest engine call
            let c = (7300.0 * sample_rate as f64 / 44100.0).ceil() as usize + MAX_BLOCK + 64;
            if c > self.cap {
                self.cap = c;
                self.line = vec![0.0; 2 * c];
                self.w = 0;
            }
        }

        fn clear_line(&mut self) {
            self.line.fill(0.0);
            for i in 0..self.count {
                self.v[i].phase = self.v[i].start;
            }
        }

        fn setup(&mut self) {
            let order = self.p[0].max(1);
            let depth = (self.p[1] as f64 * (1.0 / 1024.0)) as f32;
            let speed = (self.p[2] as f64 * (1.0 / 1024.0)) as f32;
            let delay = self.p[3] as f32 * 0.0078125;
            let cross = self.p[5] as f32 * 0.0078125;
            self.spread = self.p[4] as f32 * 0.0078125;
            let ln11 = 11.0f64.ln();
            let ln101 = 101.0f64.ln();
            let ln1001 = 1001.0f64.ln();
            let d_big = (((depth as f64 * ln11).exp() - 1.0) as f32) * (1092.5f32 / 10.0f32);
            let a = 1.0f32 - speed;
            let p_big = ((a as f64 * ln101).exp() - 1.0) as f32;
            let r_big = (2147483648.0 / (p_big as f64 * 75000.0 + 50000.0)) * 500.0;
            let b_big = (((delay as f64 * ln11).exp() - 1.0) as f32) * (4410.0f32 / 10.0f32);
            let wsp = (((self.spread as f64 * ln1001).exp() - 1.0) as f32) / 1000.0f32;
            let (bw, bw1) = (wsp as f64, (1.0f32 - wsp) as f64);
            let blend = |x: f64, y: f64| x * bw + y * bw1;

            let cnt = (2 * order).min(MAX_VOICES as i32) as usize;
            for slot in self.v.iter_mut().take(cnt).skip(self.count) {
                *slot = Voice::default();
            }
            self.count = cnt;
            let (mut mx, mut sum) = (0.0f32, 0.0f32);
            let fsr = (44100.0 / self.fs as f64) as f32;
            for i in 0..cnt {
                let u = &mut self.v[i];
                let fi = if (i as i32) < order {
                    u.ch = 0;
                    u.start = 0;
                    i as f32
                } else {
                    u.ch = 1;
                    u.start = 0x8000_0000;
                    (cnt - i - 1) as f32
                };
                let k = 1.0f32 - fi / order as f32;
                let r = SPREAD_FACTOR[i % 20];
                let rr = blend(r as f64 * r as f64, 1.0) as f32;
                u.gl = 1.0;
                u.gr = cross * k;
                if u.ch != 0 {
                    std::mem::swap(&mut u.gl, &mut u.gr);
                }
                sum = ((sum as f64) + (u.gl as f64).abs() + (u.gr as f64).abs()) as f32;
                u.d0 = d_big * k + 10.0;
                let c0 = r_big / (d_big as f64 + 10.0);
                let rate = blend(r_big * rr as f64 / u.d0 as f64, c0);
                u.center = blend((b_big * k) as f64 * rr as f64, b_big as f64) as f32;
                let q = (k * wsp) * 2147483648.0f32 / 256.0f32;
                u.start = u
                    .start
                    .wrapping_add(((llrint(q as f64) as u32) << 8) as u32);
                u.rate = llrint(rate * fsr as f64) as u32;
                u.d0 /= fsr;
                let mut d3 = u.center / fsr;
                if !(d3 > 8.0) {
                    d3 = 8.0;
                }
                u.center = u.d0 + d3;
                let m = u.center + u.d0;
                if !(mx > m) {
                    mx = m;
                }
                let dd = ((u.d0 * 4.0f32) as f64).sqrt();
                u.s8 = (dd / 2147483648.0) as f32;
                u.s9 = dd as f32;
                u.s10 = (dd / 2.0) as f32;
            }
            let gsum = (((1.0f32 - 1.0f32 / sum) as f64 * ln1001).exp() - 1.0) as f32 / 1000.0f32;
            let nm = (1.0f32 - gsum) * 1.0f32;
            for u in self.v.iter_mut().take(cnt) {
                u.gl *= nm;
                u.gr *= nm;
            }
            self.maxd = llrint(mx as f64) as i32 + 8;
            let sz = (self.block as i64 + self.maxd.max(1) as i64) * 8;
            let resized = sz != self.size;
            self.size = sz;
            if resized || !(self.spread == self.last_spread) {
                self.clear_line();
                self.last_spread = self.spread;
            }
        }

        fn set_param_raw(&mut self, i: i32, raw: i32) {
            self.p[i as usize] = raw;
            if i < 6 {
                self.setup();
            } else if i == 6 {
                self.dry = control_gain(raw);
            } else {
                self.wet = control_gain(raw);
            }
        }

        fn voices(&mut self, n: usize) {
            // f64 here for the C++'s 80-bit long double (truncated index)
            let reach = self.cap as i64 - n as i64 - 2;
            let w = self.w as i64;
            let cap = self.cap as i64;
            for vi in 0..self.count {
                let (s8, s9, s10, ctr, gl, gr, ch) = {
                    let u = &self.v[vi];
                    (
                        u.s8 as f64, u.s9 as f64, u.s10 as f64, u.center as f64, u.gl as f64,
                        u.gr as f64, u.ch,
                    )
                };
                for i in 0..n {
                    let ph = self.v[vi].phase as i32 as f64;
                    self.v[vi].phase = self.v[vi].phase.wrapping_add(self.v[vi].rate);
                    let t = (ph * s8).abs() - s10;
                    let d = t * (s9 - t.abs()) + ctr;
                    let j = (d.trunc() as i64).clamp(0, reach);
                    let fr = d - j as f64;
                    let mut f0 = w + i as i64 - j;
                    if f0 >= cap {
                        f0 -= cap;
                    } else if f0 < 0 {
                        f0 += cap;
                    }
                    let f1 = if f0 > 0 { f0 - 1 } else { cap - 1 };
                    let s0 = self.line[2 * f0 as usize + ch] as f64;
                    let s1 = self.line[2 * f1 as usize + ch] as f64;
                    let o = s0 + (s1 - s0) * fr;
                    if vi == 0 {
                        self.acc[2 * i] = (o * gl) as f32;
                        self.acc[2 * i + 1] = (o * gr) as f32;
                    } else {
                        let (old_l, old_r) = (self.acc[2 * i], self.acc[2 * i + 1]);
                        self.acc[2 * i] = (o * gl + old_l as f64) as f32;
                        self.acc[2 * i + 1] = (o * gr + old_r as f64) as f32;
                    }
                }
            }
        }

        /// Prepares the delay line for this rate (allocates; call off the
        /// audio thread) and applies it.
        pub fn prepare(&mut self, sample_rate: i32) {
            self.allocate(sample_rate.max(1));
            self.set_rate(sample_rate);
        }

        /// FL's ProcessParam: a change of controls 0…5 re-runs the voice
        /// set-up (which may clear the delay line).
        pub fn set_param(&mut self, index: i32, raw: i32) {
            if (0..PARAMS as i32).contains(&index) {
                self.set_param_raw(index, raw);
            }
        }

        /// Every control in order, like FL's state load.
        pub fn load(&mut self, s: &State) {
            for i in 0..PARAMS {
                self.set_param_raw(i as i32, s[i]);
            }
        }

        pub fn set_rate(&mut self, sample_rate: i32) {
            self.fs = sample_rate.max(1);
            self.max_step = ((44100.0 / self.fs as f64) * 0.001) as f32;
            self.setup();
        }

        pub fn set_block_size(&mut self, frames: i32) {
            self.block = frames;
            self.setup();
        }

        /// FL's flush: gains at their targets, LFO phases restarted, delay
        /// line cleared.
        pub fn flush(&mut self) {
            self.dry_state = self.dry;
            self.wet_l = self.wet;
            self.wet_r = self.wet;
            self.clear_line();
        }

        pub fn param(&self, index: i32) -> i32 {
            self.p[index as usize]
        }

        /// Renders `n` interleaved frames (n ≤ 4096, clamped to the buffer
        /// lengths) from `input` into `output`.
        pub fn render(&mut self, input: &[f32], output: &mut [f32], n: usize) {
            let n = n
                .min(MAX_BLOCK)
                .min(input.len() / 2)
                .min(output.len() / 2);
            if n == 0 || self.cap == 0 {
                output[..2 * n].fill(0.0);
                return;
            }
            for i in 0..n {
                let f = (self.w + i) % self.cap;
                self.line[2 * f] = input[2 * i];
                self.line[2 * f + 1] = input[2 * i + 1];
            }
            if self.count > 0 {
                self.voices(n);
            } else {
                self.acc[..2 * n].fill(0.0);
            }
            self.w = (self.w + n) % self.cap;

            // dry: input × ramped gain
            let (mut g0, mut st) = (0.0f32, 0.0f32);
            ramp(&mut self.dry_state, self.dry, self.max_step, n, &mut g0, &mut st);
            if st.to_bits() == 0 {
                if g0.to_bits() == 0 {
                    output[..2 * n].fill(0.0);
                } else if g0 == 1.0 && g0.to_bits() == 0x3f80_0000 {
                    output[..2 * n].copy_from_slice(&input[..2 * n]);
                } else {
                    for i in 0..2 * n {
                        output[i] = input[i] * g0;
                    }
                }
            } else {
                ramp_gains(g0, st, n, &mut self.g1);
                for i in 0..n {
                    let g = self.g1[i];
                    output[2 * i] = input[2 * i] * g;
                    output[2 * i + 1] = input[2 * i + 1] * g;
                }
            }

            // wet: voice sum × ramped gains, added
            let (mut l0, mut ls, mut r0, mut rs) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            ramp(&mut self.wet_l, self.wet, self.max_step, n, &mut l0, &mut ls);
            ramp(&mut self.wet_r, self.wet, self.max_step, n, &mut r0, &mut rs);
            if ls.to_bits() == 0 && rs.to_bits() == 0 {
                if l0.to_bits() != 0 || r0.to_bits() != 0 {
                    if l0.to_bits() == 0x3f80_0000 && r0.to_bits() == 0x3f80_0000 {
                        for i in 0..2 * n {
                            output[i] = self.acc[i] + output[i];
                        }
                    } else {
                        for i in 0..n {
                            output[2 * i] = self.acc[2 * i] * l0 + output[2 * i];
                            output[2 * i + 1] = self.acc[2 * i + 1] * r0 + output[2 * i + 1];
                        }
                    }
                }
            } else {
                ramp_gains(l0, ls, n, &mut self.g1);
                ramp_gains(r0, rs, n, &mut self.g2);
                for i in 0..n {
                    let (gl, gr) = (self.g1[i], self.g2[i]);
                    output[2 * i] = self.acc[2 * i] * gl + output[2 * i];
                    output[2 * i + 1] = self.acc[2 * i + 1] * gr + output[2 * i + 1];
                }
            }
        }

        /// In-place render: the C++'s `render(buf, buf, n)` (the input block
        /// is snapshotted first, as the delay line copies it anyway).
        pub fn render_in_place(&mut self, io: &mut [f32], n: usize) {
            let n = n.min(io.len() / 2);
            let input: Vec<f32> = io[..2 * n].to_vec();
            self.render(&input, io, n);
        }
    }

    /// The mixer effect (`FlangusEffect` of `FlangusFastDist.cpp`): the slot
    /// parameters carry FL's controls, fed through `set_param` in control
    /// order when changed; a fresh or reset effect flushes once before its
    /// first block. Renders in 512-frame engine calls, as FL does.
    pub struct FlangusEffect {
        engine: Engine,
        fresh: bool,
        buf: [f32; 2 * ENGINE_BLOCK],
    }

    impl Default for FlangusEffect {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FlangusEffect {
        pub fn new() -> Self {
            let mut engine = Engine::new();
            engine.set_block_size(ENGINE_BLOCK as i32);
            Self { engine, fresh: true, buf: [0.0; 2 * ENGINE_BLOCK] }
        }
    }

    impl lynx_dsp::effects::Effect for FlangusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.prepare(sample_rate.round() as i32);
            self.fresh = true;
        }
        fn reset(&mut self) {
            self.fresh = true;
        }
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        fn process(
            &mut self,
            left: &mut [f32],
            right: &mut [f32],
            n: usize,
            params: &lynx_dsp::effects::EffectParams,
            _bpm: f64,
        ) {
            let s = from_params(params);
            for (i, v) in s.iter().enumerate() {
                let i = i as i32;
                if *v != self.engine.param(i) {
                    self.engine.set_param(i, *v);
                }
            }
            if self.fresh {
                self.engine.flush();
                self.fresh = false;
            }
            let n = n.min(left.len()).min(right.len());
            for o in (0..n).step_by(ENGINE_BLOCK) {
                let m = ENGINE_BLOCK.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                self.engine.render_in_place(&mut self.buf, m);
                for i in 0..m {
                    left[o + i] = self.buf[2 * i];
                    right[o + i] = self.buf[2 * i + 1];
                }
            }
        }
    }

    /// `flangusfx::make()`.
    pub fn make() -> FlangusEffect {
        FlangusEffect::new()
    }
}

// =========================================================================== Flanger

/// Fruity Flanger (`flangerfx` of `FlangusFastDist.{h,cpp}`): twelve raw
/// controls (delay/depth/rate/damp/dry/wet/cross scaled laws, phase,
/// shape/feed/invert switches) and the stereo modulated-delay engine.
pub mod flanger {
    use super::{i32_at, llrint, norm, raw_from, OnceLock};

    pub const PARAMS: usize = 12;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [0, 2000, 2000, 118, 0, 0, 23, 0, 1024, 3500, 3000, 2500];
    pub const RAW_MAX: State = [1024, 5000, 5000, 360, 5000, 1024, 100, 1024, 1024, 5000, 5000, 5000];

    /// The plugin's curve of a normalised control: `((k + 1)·v) / (k·v + 1)`.
    pub fn law(v: f32, k: f32) -> f32 {
        ((((k as f64) + 1.0) * v as f64) / ((k * v) as f64 + 1.0)) as f32
    }

    /// FL's saved state: i32 version (1), then twelve i32 in control order
    /// (later versions are not read by FL either); `None` below 52 bytes or
    /// at version ≥ 2.
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 2 {
            return None;
        }
        let mut s = [0; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State) -> [f32; PARAMS] {
        let mut p = [0.0; PARAMS];
        for (i, v) in p.iter_mut().enumerate() {
            *v = norm(s[i], 0, RAW_MAX[i]);
        }
        p
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = raw_from(p.get(i).copied().unwrap_or(0.0), 0, RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: i32) -> &'static str {
        match param {
            0 => "Delay",
            1 => "Depth",
            2 => "Rate",
            3 => "Phase",
            4 => "Damp",
            5 => "Shape",
            6 => "Feed",
            7 => "Invert feed",
            8 => "Invert wet",
            9 => "Dry",
            10 => "Wet",
            11 => "Cross",
            _ => "",
        }
    }

    pub fn param_text(param: i32, v: f32) -> String {
        let p = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(v, 0, RAW_MAX[p]);
        let x = (raw as f64 / RAW_MAX[p] as f64) as f32;
        match param {
            0 | 1 => format!("{:.2} ms", (law(x, -0.8) * 20.0) as f64),
            2 => format!("{:.3} Hz", (law(x, -0.9) * 5.0) as f64),
            3 => format!("{raw}°"),
            7 | 8 => {
                if x > 0.5 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            _ => format!("{}%", (100.0 * x as f64).round() as i32),
        }
    }

    fn wrap32(v: i64) -> i32 {
        v as u32 as i32
    }

    struct Tables {
        tri: [i32; 4096],
        sine: [i32; 4096],
        dtri: [i32; 4096],
        dsine: [i32; 4096],
        frac: [f32; 4096],
    }

    fn tables() -> &'static Tables {
        static T: OnceLock<Box<Tables>> = OnceLock::new();
        T.get_or_init(|| {
            let mut t = Box::new(Tables {
                tri: [0; 4096],
                sine: [0; 4096],
                dtri: [0; 4096],
                dsine: [0; 4096],
                frac: [0.0; 4096],
            });
            // triangle: 0 → 1 over a quarter, 1 → −1 over half, −1 → 0 over
            // the last quarter; steps of 1/1024 in double
            let mut d = 0.0f64;
            let st = 0.0009765625;
            let mut i = 0;
            while i < 1024 {
                t.tri[i] = (d * 32767.0) as i32;
                d += st;
                i += 1;
            }
            if d > 1.0 {
                d = 2.0 - d;
            }
            while i < 3072 {
                t.tri[i] = (d * 32767.0) as i32;
                d -= st;
                i += 1;
            }
            if d < -1.0 {
                d = -2.0 - d;
            }
            while i < 4096 {
                t.tri[i] = (d * 32767.0) as i32;
                d += st;
                i += 1;
            }
            for (i, v) in t.sine.iter_mut().enumerate() {
                *v = (((i as f64 * 6.283185307) / 4096.0).sin() * 32767.0) as i32;
            }
            for i in 0..4095 {
                t.dtri[i] = t.tri[i + 1].wrapping_sub(t.tri[i]);
                t.dsine[i] = t.sine[i + 1].wrapping_sub(t.sine[i]);
            }
            t.dtri[4095] = t.tri[0].wrapping_sub(t.tri[4095]);
            t.dsine[4095] = t.sine[0].wrapping_sub(t.sine[4095]);
            for (i, v) in t.frac.iter_mut().enumerate() {
                *v = (i as f64 / 4096.0) as f32;
            }
            t
        })
    }

    /// The plugin object: control changes, sample rate, the "enabled"
    /// notification, and the render (interleaved stereo).
    pub struct Engine {
        raw: State,
        v: [f32; PARAMS],
        fs: i32,
        lfo_fs: f32,
        pl: u32,
        pr: u32,
        rate: i32,
        tab: Vec<i32>,
        dtab: Vec<i32>,
        bl: Vec<f32>,
        br: Vec<f32>,
        mask: u32,
        w: u32,
        size: i32,
        d0: f32,
        d1: f32,
        fb: f32,
        lfo_rate: f32,
        fbl: f32,
        fbr: f32,
        damp: f32,
        dry: f32,
        wet: f32,
        cross: f32,
        c140: i32,
        c144: i32,
    }

    impl Default for Engine {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Engine {
        pub fn new() -> Self {
            let mut e = Self {
                raw: DEFAULTS,
                v: [0.0; PARAMS],
                fs: 44100,
                lfo_fs: 44100.0,
                pl: 0,
                pr: 0,
                rate: 0,
                tab: vec![0; 4096],
                dtab: vec![0; 4096],
                bl: Vec::new(),
                br: Vec::new(),
                mask: 0,
                w: 0,
                size: 0,
                d0: 0.0,
                d1: 0.0,
                fb: 0.0,
                lfo_rate: 0.0,
                fbl: 0.0,
                fbr: 0.0,
                damp: 0.0,
                dry: 0.0,
                wet: 0.0,
                cross: 0.0,
                c140: 0,
                c144: 0,
            };
            // the plugin's constructor: LFO at 44.1 kHz, sine shape, delay
            // lines for 44.1 kHz, then every default control
            e.lfo_shape(0.0);
            e.resize(4410);
            e.rate_set(true);
            for i in 0..PARAMS {
                e.set_param_raw(i as i32, DEFAULTS[i]);
            }
            e
        }

        fn lfo_set(&mut self, r: f32, phase: f32, reset: bool) {
            if reset {
                self.pl = 0;
            }
            self.rate = llrint((((r * 4096.0) / self.lfo_fs) * 4096.0) as f64) as i32;
            self.pr = self
                .pl
                .wrapping_add(llrint((phase * 16777216.0) as f64) as u32);
        }

        fn lfo_shape(&mut self, s: f32) {
            let t = tables();
            let a = llrint((s * 4096.0) as f64);
            let b = llrint(((1.0f32 - s) * 4096.0) as f64);
            for i in 0..4096 {
                self.tab[i] = wrap32(a * t.tri[i] as i64 + b * t.sine[i] as i64);
                self.dtab[i] = wrap32(a * t.dtri[i] as i64 + b * t.dsine[i] as i64) >> 12;
            }
        }

        fn lfo_value(&self, p: u32) -> i32 {
            let i = ((p >> 12) & 0xfff) as usize;
            wrap32(self.tab[i] as i64 + (p & 0xfff) as i64 * self.dtab[i] as i64) >> 12
        }

        fn resize(&mut self, frames: i32) {
            let mut b = 0;
            while b < 30 && frames > (1 << b) {
                b += 1;
            }
            if (1 << b) != self.size {
                self.size = 1 << b;
                self.mask = self.size as u32 - 1;
                self.bl = vec![0.0; self.size as usize];
                self.br = vec![0.0; self.size as usize];
                self.w = 0;
            }
        }

        fn delays(&mut self) {
            self.d0 = law(self.v[0], -0.8) * 20.0;
            self.d1 = law(self.v[1], -0.8) * 20.0;
            self.c140 = ((((self.d0 as f64 + self.d1 as f64 * 0.5) * self.fs as f64 * 4096.0)
                / 1000.0) as i64) as i32;
            self.c144 = (((self.d1 as f64 * 0.5 * self.fs as f64) / 1000.0) as i64) as i32;
        }

        fn rate_set(&mut self, reset: bool) {
            self.lfo_rate = law(self.v[2], -0.9) * 5.0;
            let (r, ph) = (self.lfo_rate, self.v[3]);
            self.lfo_set(r, ph, reset);
        }

        fn set_param_raw(&mut self, i: i32, r: i32) {
            let iu = i as usize;
            self.raw[iu] = r;
            let mut x = r as f64 * (1.0 / RAW_MAX[iu] as f64);
            x = if !(0.0 <= x) { 0.0 } else if x > 1.0 { 1.0 } else { x };
            self.v[iu] = x as f32;
            if i < 2 {
                self.delays();
            } else if i < 4 {
                self.rate_set(false);
            } else if i == 4 {
                self.damp = (1.0 - self.v[4] as f64) as f32;
            } else if i == 5 {
                let s = self.v[5];
                self.lfo_shape(s);
            } else if i < 8 {
                let feed = if self.v[7] > 0.5 { -self.v[6] } else { self.v[6] };
                self.fb = ((feed as f64) * 0.98) as f32;
            } else {
                let inv = self.v[8] as f64 > 0.5;
                self.wet = if inv { -self.v[10] } else { self.v[10] };
                self.cross = if inv { -self.v[11] } else { self.v[11] };
                self.dry = self.v[9];
            }
        }

        fn set_rate(&mut self, sample_rate: i32) {
            self.fs = sample_rate.max(1);
            self.resize(llrint(self.fs as f64 / 10.0) as i32);
            self.lfo_fs = self.fs as f32;
            self.rate_set(false);
            self.delays();
        }

        /// Allocates the delay lines and applies the rate.
        pub fn prepare(&mut self, sample_rate: i32) {
            self.set_rate(sample_rate);
        }

        pub fn set_param(&mut self, index: i32, raw: i32) {
            if (0..PARAMS as i32).contains(&index) {
                self.set_param_raw(index, raw);
            }
        }

        pub fn load(&mut self, s: &State) {
            for i in 0..PARAMS {
                self.set_param_raw(i as i32, s[i]);
            }
        }

        /// FL's "enabled" notification: delay lines cleared, LFO restarted,
        /// feedback at 0.
        pub fn enable(&mut self) {
            self.bl.fill(0.0);
            self.br.fill(0.0);
            self.w = 0;
            self.rate_set(true);
            self.fbl = 0.0;
            self.fbr = 0.0;
        }

        pub fn param(&self, index: i32) -> i32 {
            self.raw[index as usize]
        }

        /// Renders `n` interleaved frames (clamped to the buffer lengths)
        /// from `input` into `output`.
        pub fn render(&mut self, input: &[f32], output: &mut [f32], n: usize) {
            let n = n.min(input.len() / 2).min(output.len() / 2);
            if self.size == 0 {
                output[..2 * n].fill(0.0);
                return;
            }
            let frac = &tables().frac;
            for k in 0..n {
                let (il, ir) = (input[2 * k], input[2 * k + 1]);
                let vl = self.lfo_value(self.pl);
                let rate_u = self.rate as u32;
                self.pl = self.pl.wrapping_add(rate_u);
                let vr = self.lfo_value(self.pr);
                self.pr = self.pr.wrapping_add(rate_u);
                let ul = ((wrap32(self.c144 as i64 * vl as i64) >> 3) as i64 + self.c140 as i64)
                    as u32;
                let ur = ((wrap32(self.c144 as i64 * vr as i64) >> 3) as i64 + self.c140 as i64)
                    as u32;
                let w = self.w as usize;
                self.bl[w] = il + self.fbl * self.fb;
                self.br[w] = ir + self.fbr * self.fb;
                let dl = self.w.wrapping_sub(ul >> 12);
                let dr = self.w.wrapping_sub(ur >> 12);
                let mask = self.mask as usize;
                let s0 = self.bl[(dl as usize) & mask];
                let s1 = self.bl[(dl.wrapping_sub(1) as usize) & mask];
                let xl = s0 + (s1 - s0) * frac[(ul & 0xfff) as usize];
                let s0 = self.br[(dr as usize) & mask];
                let s1 = self.br[(dr.wrapping_sub(1) as usize) & mask];
                let xr = s0 + (s1 - s0) * frac[(ur & 0xfff) as usize];
                self.w = self.w.wrapping_add(1) & self.mask;
                self.fbl += self.damp * (xl - self.fbl);
                self.fbr += self.damp * (xr - self.fbr);
                output[2 * k] = (self.fbl * self.wet + il * self.dry) + self.cross * self.fbr;
                output[2 * k + 1] = (self.fbr * self.wet + ir * self.dry) + self.cross * self.fbl;
            }
        }

        /// In-place render: the C++'s `render(buf, buf, n)`.
        pub fn render_in_place(&mut self, io: &mut [f32], n: usize) {
            let n = n.min(io.len() / 2);
            let input: Vec<f32> = io[..2 * n].to_vec();
            self.render(&input, io, n);
        }
    }

    /// The mixer effect (`FlangerEffect` of `FlangusFastDist.cpp`): the slot
    /// parameters carry FL's controls, fed through `set_param` in control
    /// order when changed; reset is FL's "enabled" notification. Renders in
    /// 512-frame engine calls, as FL does.
    pub struct FlangerEffect {
        engine: Engine,
        buf: [f32; 1024],
    }

    impl Default for FlangerEffect {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FlangerEffect {
        pub fn new() -> Self {
            Self { engine: Engine::new(), buf: [0.0; 1024] }
        }
    }

    impl lynx_dsp::effects::Effect for FlangerEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.prepare(sample_rate.round() as i32);
        }
        fn reset(&mut self) {
            self.engine.enable();
        }
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        fn process(
            &mut self,
            left: &mut [f32],
            right: &mut [f32],
            n: usize,
            params: &lynx_dsp::effects::EffectParams,
            _bpm: f64,
        ) {
            let s = from_params(params);
            for (i, v) in s.iter().enumerate() {
                let i = i as i32;
                if *v != self.engine.param(i) {
                    self.engine.set_param(i, *v);
                }
            }
            let n = n.min(left.len()).min(right.len());
            for o in (0..n).step_by(512) {
                let m = 512usize.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                self.engine.render_in_place(&mut self.buf, m);
                for i in 0..m {
                    left[o + i] = self.buf[2 * i];
                    right[o + i] = self.buf[2 * i + 1];
                }
            }
        }
    }

    /// `flangerfx::make()`.
    pub fn make() -> FlangerEffect {
        FlangerEffect::new()
    }
}

#[cfg(test)]
mod tests {
    use super::flanger;
    use super::flangus;

    // the C++ test's golden tolerance (x87Tolerance): 2e-7 on x86, 2e-4
    // elsewhere; the f64-for-long-double substitution takes the latter
    const TOL: f32 = 2.0e-4;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= TOL * b.abs().max(1.0)
    }

    fn gold_buffers() -> (Vec<f32>, Vec<f32>) {
        let l: Vec<f32> = (0..4096)
            .map(|n| (((n * 37) % 200 - 100) as f32) / 60.0)
            .collect();
        let r: Vec<f32> = (0..4096)
            .map(|n| (((n * 53) % 170 - 85) as f32) / 50.0)
            .collect();
        (l, r)
    }

    fn interleaved(l: &[f32], r: &[f32]) -> Vec<f32> {
        let mut io = vec![0.0; 2 * l.len()];
        for i in 0..l.len() {
            io[2 * i] = l[i];
            io[2 * i + 1] = r[i];
        }
        io
    }

    #[test]
    fn flangus_state_parse_and_params() {
        let s = flangus::DEFAULTS;
        let bytes: Vec<u8> = s.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(flangus::parse(&bytes), Some(s));
        assert_eq!(flangus::parse(&bytes[..31]), None);
        assert_eq!(flangus::parse(&[]), None);
        // round trip at the corners and a middle state
        for s in [
            s,
            [1, 0, 0, 0, 0, -128, -128, -128],
            [9, 1024, 1024, 128, 128, 128, 128, 128],
            [5, 333, 700, 40, 80, -20, 50, 90],
        ] {
            assert_eq!(flangus::from_params(&flangus::to_params(&s)), s, "{s:?}");
        }
        assert_eq!(flangus::from_params(&[2.0; 8])[0], 9);
        assert_eq!(flangus::param_name(0), "Order");
        assert_eq!(flangus::param_name(7), "Wet");
        assert_eq!(flangus::param_name(-1), "");
        assert_eq!(flangus::param_name(8), "");
        assert_eq!(flangus::control_gain(0), 0.0);
        assert_eq!(flangus::control_gain(-128), -1.0);
        assert_eq!(flangus::control_gain(128), 1.0);
        // the dry/wet text pins (oracle dump of flangusfx::paramText)
        assert_eq!(flangus::param_text(6, 0.0), "-+0.0 dB");
        assert_eq!(flangus::param_text(6, 0.5), "-inf dB");
        assert_eq!(flangus::param_text(6, 1.0), "+0.0 dB");
        assert_eq!(flangus::param_text(0, 1.0), "9");
        assert_eq!(flangus::param_text(2, 0.25), "25%");
        assert_eq!(flangus::param_text(1, 1.0), "24.8 ms");
        assert_eq!(flangus::param_text(3, 0.5), "23.2 ms");
    }

    #[test]
    fn flanger_state_parse_and_params() {
        let s = flanger::DEFAULTS;
        let mut bytes = vec![1u8, 0, 0, 0];
        bytes.extend(s.iter().flat_map(|v| v.to_le_bytes()));
        assert_eq!(flanger::parse(&bytes), Some(s));
        // version 2 and short states are rejected; a negative version is not
        let mut v2 = bytes.clone();
        v2[0] = 2;
        assert_eq!(flanger::parse(&v2), None);
        let mut vneg = bytes.clone();
        vneg[..4].copy_from_slice(&[0xff; 4]); // version -1
        assert_eq!(flanger::parse(&vneg), Some(s));
        assert_eq!(flanger::parse(&bytes[..51]), None);
        for s in [s, [0; 12], flanger::RAW_MAX, [123, 4321, 777, 200, 1234, 321, 45, 512, 256, 4567, 2345, 4321]] {
            assert_eq!(flanger::from_params(&flanger::to_params(&s)), s, "{s:?}");
        }
        assert_eq!(flanger::param_name(11), "Cross");
        assert_eq!(flanger::param_name(12), "");
        assert_eq!(flanger::law(0.0, -0.8), 0.0);
        assert_eq!(flanger::law(1.0, -0.8), 1.0);
        assert_eq!(flanger::param_text(2, 1.0), "5.000 Hz");
        assert_eq!(flanger::param_text(3, 0.5), "180°");
        assert_eq!(flanger::param_text(7, 0.7), "on");
        assert_eq!(flanger::param_text(7, 0.1), "off");
        assert_eq!(flanger::param_text(0, 1.0), "20.00 ms");
    }

    #[test]
    fn flangus_engine_from_the_cpp_reference() {
        // `fruity_fast_dist_flangus_flanger` (tests/tests.cpp): FL's call
        // order (state, sample rate, block size of 512), no flush
        let (l, r) = gold_buffers();
        let run = |s: flangus::State, fs: i32, gold: &[(usize, f32, f32)]| {
            let mut e = flangus::Engine::new();
            e.prepare(fs);
            e.load(&s);
            e.set_rate(fs);
            e.set_block_size(512);
            let mut io = interleaved(&l, &r);
            for o in (0..4096).step_by(512) {
                let (buf, _) = io.split_at_mut(2 * o + 2 * 512);
                e.render_in_place(&mut buf[2 * o..], 512);
            }
            for &(i, gl, gr) in gold {
                assert!(
                    close(io[2 * i], gl) && close(io[2 * i + 1], gr),
                    "sample {i}: ({}, {}) != ({gl}, {gr})",
                    io[2 * i],
                    io[2 * i + 1]
                );
            }
        };
        run(
            [4, 512, 768, 8, 128, -32, 96, 96],
            44100,
            &[
                (100, 0.0249633491, -0.119510099),
                (1000, -1.26988697, 0.687134743),
                (2047, 1.03176403, -0.278752804),
                (3000, -0.940228283, -0.853936791),
                (4095, 0.201686561, 0.607052445),
            ],
        );
        run(
            [7, 300, 900, 40, 30, 100, -60, 128],
            44100,
            &[
                (100, 0.0, 0.0446268953),
                (1000, 1.68992829, 2.06982398),
                (2047, 0.400214791, 0.838502884),
                (3000, 1.20018816, 1.18875635),
                (4095, -0.354708612, 0.503573656),
            ],
        );
        run(
            [2, 1024, 200, 0, 0, -128, 128, -90],
            48000,
            &[
                (100, 0.172592998, -0.230506495),
                (1000, -1.56807125, 0.854493499),
                (2047, 1.02325416, -1.17055321),
                (3000, -1.74136555, -0.535462856),
                (4095, 1.49345946, -0.537866116),
            ],
        );
    }

    #[test]
    fn flanger_engine_from_the_cpp_reference() {
        // same C++ test: state, then the sample rate (FL's call order)
        let (l, r) = gold_buffers();
        let run = |s: flanger::State, fs: i32, gold: &[(usize, f32, f32)]| {
            let mut e = flanger::Engine::new();
            e.load(&s);
            e.prepare(fs);
            let mut io = interleaved(&l, &r);
            for o in (0..4096).step_by(512) {
                let (buf, _) = io.split_at_mut(2 * o + 2 * 512);
                e.render_in_place(&mut buf[2 * o..], 512);
            }
            for &(i, gl, gr) in gold {
                assert!(
                    close(io[2 * i], gl) && close(io[2 * i + 1], gr),
                    "sample {i}: ({}, {}) != ({gl}, {gr})",
                    io[2 * i],
                    io[2 * i + 1]
                );
            }
        };
        run(
            [0, 2000, 2000, 118, 0, 0, 23, 0, 1024, 3500, 3000, 2500],
            44100,
            &[
                (100, -1.22955823, -1.98144293),
                (1000, -0.975861192, 0.646231353),
                (2047, 0.518505156, -0.857361794),
                (3000, -0.546559215, -0.0157452822),
                (4095, 0.104127884, 0.206255436),
            ],
        );
        run(
            [300, 4000, 4500, 90, 1000, 300, 99, 1024, 1024, 2000, 4000, 1000],
            48000,
            &[
                (100, 0.0, -0.440000027),
                (1000, 0.24619779, 0.775473535),
                (2047, 1.11609459, -0.0639692694),
                (3000, -1.22629714, -1.41118503),
                (4095, -0.263562649, 0.80683732),
            ],
        );
    }

    #[test]
    fn engines_silence_and_block_edges() {
        // silence in stays silent; zero-length and oversized blocks do not
        // panic and oversized blocks clamp to the buffer
        let silence = vec![0.0f32; 1024];
        let mut out = vec![0.0f32; 1024];
        let mut fe = flangus::Engine::new();
        fe.render(&silence, &mut out, 512);
        assert!(out.iter().all(|v| *v == 0.0), "flangus silence");
        fe.render(&silence, &mut out, 0);
        fe.render(&silence, &mut out, 999_999);
        let mut gle = flanger::Engine::new();
        gle.render(&silence, &mut out, 512);
        assert!(out.iter().all(|v| *v == 0.0), "flanger silence");
        gle.render(&silence, &mut out, 0);
        gle.render(&silence, &mut out, 999_999);
        // a nonzero signal renders finite output through both engines
        let (l, r) = gold_buffers();
        let io = interleaved(&l[..512], &r[..512]);
        let mut out = vec![0.0f32; 1024];
        let mut fe = flangus::Engine::new();
        fe.render(&io, &mut out, 512);
        assert!(out.iter().all(|v| v.is_finite()));
        let mut gle = flanger::Engine::new();
        gle.render(&io, &mut out, 512);
        assert!(out.iter().all(|v| v.is_finite()));
        // flush / enable reset a warmed-up engine to its fresh render
        let mk = |e: &mut flangus::Engine| {
            let mut io = io.clone();
            e.render_in_place(&mut io, 512);
            io
        };
        let mut warmed = flangus::Engine::new();
        let _ = mk(&mut warmed);
        warmed.flush();
        let mut fresh = flangus::Engine::new();
        fresh.flush();
        let mut io2 = io.clone();
        fresh.render_in_place(&mut io2, 512);
        assert_eq!(mk(&mut warmed), io2, "flangus flush");
        let mut warmed = flanger::Engine::new();
        let mut io3 = io.clone();
        warmed.render_in_place(&mut io3, 512);
        warmed.enable();
        let mut fresh = flanger::Engine::new();
        let mut io4 = io.clone();
        fresh.render_in_place(&mut io4, 512);
        let mut io5 = io.clone();
        warmed.render_in_place(&mut io5, 512);
        assert_eq!(io5, io4, "flanger enable");
    }


    #[test]
    fn effect_wrappers_from_the_cpp_reference() {
        use lynx_dsp::effects::Effect as _;
        // the C++ test's import checks: FL's states become slot parameters,
        // the slot renders on the exact engine at the golden samples
        let (l, r) = gold_buffers();
        let mut params = [0.0f32; 192];
        // Flanger: version-1 state {1, 300, 4000, 4500, 90, 1000, 300, 99,
        // 1024, 1024, 2000, 4000, 1000} at 48 kHz
        let w: [i32; 12] = [300, 4000, 4500, 90, 1000, 300, 99, 1024, 1024, 2000, 4000, 1000];
        params[..12].copy_from_slice(&flanger::to_params(&w));
        assert_eq!(flanger::from_params(&params), w);
        let mut fx = flanger::make();
        fx.prepare(48000.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        fx.process(&mut ol, &mut or, 4096, &params, 120.0);
        assert!(close(ol[1000], 0.24619779) && close(or[4095], 0.80683732), "{} {}", ol[1000], or[4095]);
        // Flangus: state at 48 kHz through its wrapper (fresh flush included)
        let v: [i32; 8] = [7, 300, 900, 40, 30, 100, -60, 128];
        params[..8].copy_from_slice(&flangus::to_params(&v));
        assert_eq!(flangus::from_params(&params), v);
        let mut fx = flangus::make();
        fx.prepare(48000.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        fx.process(&mut ol, &mut or, 4096, &params, 120.0);
        assert!(ol.iter().chain(&or).all(|x| x.is_finite()) && ol[2000].abs() > 0.0);
        let (mut ol2, mut or2) = (l.clone(), r.clone());
        let mut fx2 = flangus::make();
        fx2.prepare(48000.0);
        fx2.process(&mut ol2, &mut or2, 4096, &params, 120.0);
        assert_eq!((ol2, or2), (ol, or), "flangus wrapper is deterministic across instances");
    }

    #[test]
    fn engine_param_accessors() {
        let mut e = flangus::Engine::new();
        assert_eq!(e.param(0), 4);
        e.set_param(0, 7);
        assert_eq!(e.param(0), 7);
        e.set_param(99, 1); // out of range: ignored, as in FL's wrapper
        e.set_param(-1, 1);
        let mut g = flanger::Engine::new();
        assert_eq!(g.param(2), 2000);
        g.set_param(2, 4500);
        assert_eq!(g.param(2), 4500);
        g.set_param(99, 1);
        g.load(&flanger::DEFAULTS);
        assert_eq!(g.param(2), 2000);
    }
}
