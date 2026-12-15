//! Port of FL's host waveshaper (`hostShaper` of `src/core/FlangusFastDist.cpp`) and the pure-logic
//! half of Fruity Fast Dist (`fastdistfx`: state, gains, parameter text and the in-place render).
//!
//! FL's host curve tables (set 0 / 1, curves 1…10, entries 0…8192) rebuilt from their formula, and the two
//! kernels a plugin gets: the live one (index rounded to nearest, no interpolation) and the file-render one
//! (truncated index, linear interpolation). The C++ runs these on the x87 with 80-bit intermediates; this
//! port uses `f64`, the documented approximation.

use std::sync::OnceLock;

const N: usize = 8191;
const ENTRIES: usize = N + 2; // 8193

fn curves() -> &'static [i16] {
    static T: OnceLock<Box<[i16]>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = vec![0i16; 2 * 10 * ENTRIES];
        let x10 = 10.0f64.ln() * 0.05;
        let c20 = 20.0 / 10.0f64.ln();
        for c in 1..=10i32 {
            let x8 = (11 - c) as f64 * 0.1;
            let x9 = (c - 1) as f64 * 1.6;
            let pw = (10 - c) as f64 * 0.02 + 0.8;
            for k in 0..8192usize {
                let x = k as f64 / 8191.0;
                let mut d = if x != 0.0 { x.ln() * c20 } else { -10000.0 };
                if d >= -25.0 {
                    d = (d + 25.0) * x8 - 25.0;
                }
                if !(-x9 < d) {
                    d += x9;
                }
                t[((c - 1) as usize) * ENTRIES + k] = ((d * x10).exp() * 32767.0).round_ties_even() as i16;
                let e = if x != 0.0 { x.ln() * c20 } else { -1000.0 };
                let p = if -e > 0.0 { (pw * (-e).ln()).exp() } else { 0.0 };
                t[(10 + (c - 1) as usize) * ENTRIES + k] = ((-p * x10).exp() * 32767.0).round_ties_even() as i16;
            }
            for set in 0..2 {
                let base = (set * 10 + (c - 1) as usize) * ENTRIES;
                t[base + 8192] = t[base + 8191];
            }
        }
        t.into_boxed_slice()
    })
}

/// FL's host curve: set 0 (type A) / 1 (type B), curve 1…10; entries 0…8192 (8192 repeats 8191).
pub fn curve(set: i32, curve_index: i32) -> &'static [i16] {
    let set = set.clamp(0, 1) as usize;
    let c = (curve_index.clamp(1, 10) - 1) as usize;
    let base = (set * 10 + c) * ENTRIES;
    &curves()[base..base + ENTRIES]
}

/// FL's host waveshaper (host slot 24) as any plugin calls it, in place: `set` 0/1, curve 1…10,
/// dry/wet/drive gains; `render` = FL's file-render routine (interpolated), else the live one.
pub fn host_shaper(x: &mut [f32], set: i32, curve_index: i32, dry: f32, wet: f32, drive: f32, render: bool) {
    let t = curve(set, curve_index);
    if render {
        kernel_render(x, t, dry, wet, drive);
    } else {
        kernel_live(x, t, dry, wet, drive);
    }
}

/// Fruity Fast Dist's control half (`fastdistfx` of `FlangusFastDist.{h,cpp}`): FL's saved state is
/// five i32 raw controls (pre amp 64…192, threshold 1…10, type A/B, mix and post 0…128), which become
/// the slot parameters `value = (raw − min) / (max − min)`.
pub mod fast_dist {
    use super::host_shaper;

    /// FL's raw controls (a new instance's defaults: pre 128, threshold 10, type A, mix/post 128).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub pre: i32,
        pub threshold: i32,
        pub type_: i32,
        pub mix: i32,
        pub post: i32,
    }

    impl Default for State {
        fn default() -> Self {
            Self { pre: 128, threshold: 10, type_: 0, mix: 128, post: 128 }
        }
    }

    /// The three gains `process` drives the shaper with.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Gains {
        pub dry: f32,
        pub wet: f32,
        pub drive: f32,
    }

    fn i32_at(d: &[u8], o: usize) -> i32 {
        i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
    }

    fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
        ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
    }

    fn raw_from(v01: f32, lo: i32, hi: i32) -> i32 {
        // std::lround: half away from zero (f64::round does the same)
        lo + ((v01 as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    /// FL's "L11" level law of a control (float steps, the exp in double; ln 11 as a float).
    fn level_law(n: f32) -> f32 {
        if n == 1.0 {
            return 1.0;
        }
        let e = ((n * 2.39789534f32) as f64).exp() - 1.0;
        (e * 0.1f32 as f64) as f32
    }

    fn db_text(g: f32) -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * (g as f64).log10())
        }
    }

    /// FL's saved state: five i32 in control order, no version; `None` below 20 bytes.
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 20 {
            return None;
        }
        Some(State {
            pre: i32_at(state, 0),
            threshold: i32_at(state, 4),
            type_: i32_at(state, 8),
            mix: i32_at(state, 12),
            post: i32_at(state, 16),
        })
    }

    /// The slot parameters (0…1) of the raw controls.
    pub fn to_params(s: &State) -> [f32; 5] {
        [
            norm(s.pre, 64, 192),
            norm(s.threshold, 1, 10),
            norm(s.type_, 0, 1),
            norm(s.mix, 0, 128),
            norm(s.post, 0, 128),
        ]
    }

    /// The raw controls of slot parameters (missing entries read as 0).
    pub fn from_params(p: &[f32]) -> State {
        let v = |i: usize| p.get(i).copied().unwrap_or(0.0);
        State {
            pre: raw_from(v(0), 64, 192),
            threshold: raw_from(v(1), 1, 10),
            type_: raw_from(v(2), 0, 1),
            mix: raw_from(v(3), 0, 128),
            post: raw_from(v(4), 0, 128),
        }
    }

    pub fn param_name(param: i32) -> &'static str {
        match param {
            0 => "Pre amp",
            1 => "Threshold",
            2 => "Type",
            3 => "Mix",
            4 => "Post gain",
            _ => "",
        }
    }

    /// The control's display text at slot value `v` (0…1).
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            0 => db_text(level_law(raw_from(v, 64, 192) as f32 * 0.0078125)),
            1 => raw_from(v, 1, 10).to_string(),
            2 => {
                if raw_from(v, 0, 1) != 0 { "B".into() } else { "A".into() }
            }
            3 => format!("{}%", (100.0 * raw_from(v, 0, 128) as f64 / 128.0).round() as i32),
            4 => db_text(level_law(raw_from(v, 0, 128) as f32 * 0.0078125)),
            _ => String::new(),
        }
    }

    /// Post gain enters the dry path twice, as in FL: `dry = ((post − wet) · pre) · post`.
    pub fn gains(s: &State) -> Gains {
        let pre = level_law(s.pre as f32 * 0.0078125);
        let post = level_law(s.post as f32 * 0.0078125);
        let mix = level_law(s.mix as f32 * 0.0078125);
        let wet = mix * post;
        Gains { dry: ((post - wet) * pre) * post, wet, drive: pre }
    }

    /// One channel, in place; `render` = FL's file-render kernel (interpolated).
    pub fn process(x: &mut [f32], s: &State, render: bool) {
        let g = gains(s);
        host_shaper(x, s.type_, s.threshold, g.dry, g.wet, g.drive, render);
    }

    /// The mixer effect (`FastDistEffect` of `FlangusFastDist.cpp`): the slot
    /// parameters carry FL's controls. The C++ reads the global
    /// `offlineRendering()` per block to pick the kernel; here the host sets
    /// `render_kernel` explicitly while exporting (live playback: `false`).
    pub struct FastDistEffect {
        pub render_kernel: bool,
    }

    impl Default for FastDistEffect {
        fn default() -> Self {
            Self { render_kernel: false }
        }
    }

    impl lynx_dsp::effects::Effect for FastDistEffect {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {}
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
            let render = self.render_kernel;
            process(&mut left[..n], &s, render);
            process(&mut right[..n], &s, render);
        }
    }

    /// `fastdistfx::make()`.
    pub fn make() -> FastDistEffect {
        FastDistEffect::default()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn state_bytes(s: &State) -> Vec<u8> {
            [s.pre, s.threshold, s.type_, s.mix, s.post]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect()
        }

        #[test]
        fn state_parse_and_params_round_trip() {
            let s = State { pre: 100, threshold: 4, type_: 1, mix: 64, post: 32 };
            assert_eq!(parse(&state_bytes(&s)), Some(s));
            assert_eq!(parse(&state_bytes(&s)[..19]), None);
            assert_eq!(parse(&[]), None);
            // trailing bytes are ignored, as in FL
            let mut long = state_bytes(&s);
            long.extend_from_slice(&[9, 9, 9]);
            assert_eq!(parse(&long), Some(s));
            for s in [
                State::default(),
                State { pre: 64, threshold: 1, type_: 0, mix: 0, post: 0 },
                State { pre: 192, threshold: 10, type_: 1, mix: 128, post: 128 },
                s,
            ] {
                assert_eq!(from_params(&to_params(&s)), s, "{s:?}");
            }
            // a new instance's defaults: pre midway, the rest at the top / A
            assert_eq!(to_params(&State::default()), [0.5, 1.0, 0.0, 1.0, 1.0]);
            // slot values outside 0…1 clamp through raw_from
            assert_eq!(from_params(&[-1.0, 2.0, 0.0, 0.0, 0.0]).pre, 64);
            assert_eq!(from_params(&[-1.0, 2.0, 0.0, 0.0, 0.0]).threshold, 10);
        }

        #[test]
        fn param_names_and_texts() {
            let names: Vec<&str> = (0..5).map(param_name).collect();
            assert_eq!(names, ["Pre amp", "Threshold", "Type", "Mix", "Post gain"]);
            assert_eq!(param_name(-1), "");
            assert_eq!(param_name(5), "");
            assert_eq!(param_text(2, 0.0), "A");
            assert_eq!(param_text(2, 1.0), "B");
            assert_eq!(param_text(1, 0.0), "1");
            assert_eq!(param_text(1, 1.0), "10");
            assert_eq!(param_text(3, 0.0), "0%");
            assert_eq!(param_text(3, 1.0), "100%");
            assert_eq!(param_text(3, 0.5), "50%");
            // raw 128 → level law 1 → +0.0 dB; raw 0 → level law 0 → −inf dB
            assert_eq!(param_text(0, 0.5), "+0.0 dB");
            assert_eq!(param_text(4, 1.0), "+0.0 dB");
            assert_eq!(param_text(4, 0.0), "-inf dB");
            // pre at raw 96: level_law(0.75) = 0.50401… → −5.95… dB
            assert_eq!(param_text(0, 0.25), "-6.0 dB");
            assert_eq!(param_text(9, 0.5), "");
        }

        #[test]
        fn level_law_pins() {
            assert_eq!(level_law(1.0), 1.0);
            assert_eq!(level_law(0.0), 0.0);
            assert!((level_law(0.5) - 0.2316625).abs() < 1e-7, "{}", level_law(0.5));
            assert!((level_law(0.25) - 0.08211603).abs() < 1e-7, "{}", level_law(0.25));
        }

        #[test]
        fn gains_law() {
            // defaults: pre = post = mix = 1 (level law at raw 128)
            let g = gains(&State::default());
            assert_eq!(g, Gains { dry: 0.0, wet: 1.0, drive: 1.0 });
            // mix 0: all dry, through pre and post twice
            let s = State { pre: 128, threshold: 10, type_: 0, mix: 0, post: 128 };
            assert_eq!(gains(&s), Gains { dry: 1.0, wet: 0.0, drive: 1.0 });
            // everything at raw 0: silent gains
            let s0 = State { pre: 0, threshold: 1, type_: 0, mix: 0, post: 0 };
            assert_eq!(gains(&s0), Gains { dry: 0.0, wet: 0.0, drive: 0.0 });
        }

        #[test]
        fn effect_wrapper_matches_the_cpp_goldens() {
            use lynx_dsp::effects::Effect as _;
            // `fruity_fast_dist_flangus_flanger` (tests/tests.cpp), live
            // kernel: state {192, 4, 1, 77, 97} through the slot parameters
            let s = State { pre: 192, threshold: 4, type_: 1, mix: 77, post: 97 };
            let mut params = [0.0f32; 192];
            params[..5].copy_from_slice(&to_params(&s));
            assert_eq!(from_params(&params), s);
            let inp: Vec<f32> = (0..4096).map(|n| (((n * 37) % 200 - 100) as f32) / 60.0).collect();
            let inr: Vec<f32> = (0..4096).map(|n| (((n * 53) % 170 - 85) as f32) / 50.0).collect();
            let mut fx = make();
            fx.prepare(44100.0);
            let (mut l, mut r) = (inp, inr);
            fx.process(&mut l, &mut r, 4096, &params, 120.0);
            let close = |a: f32, b: f32| (a - b).abs() <= 2.0e-4 * b.abs().max(1.0);
            assert!(close(l[1000], -1.23000622) && close(r[4095], 0.549388587), "{} {}", l[1000], r[4095]);
            assert!(close(l[100], 0.0) && close(r[100], -0.868428111));
            // the render kernel (offline export) interpolates instead
            let mut fx = make();
            fx.render_kernel = true;
            let inp: Vec<f32> = (0..4096).map(|n| (((n * 37) % 200 - 100) as f32) / 60.0).collect();
            let inr: Vec<f32> = (0..4096).map(|n| (((n * 53) % 170 - 85) as f32) / 50.0).collect();
            let (mut l, mut r) = (inp, inr);
            fx.process(&mut l, &mut r, 4096, &params, 120.0);
            assert!(close(l[2047], 0.58129245) && close(r[4095], 0.549388528), "{} {}", l[2047], r[4095]);
        }

        #[test]
        fn process_is_the_shaper_at_the_state_gains() {
            let input = [0.0f32, 0.25, -0.25, 0.5, -1.0, 2.0];
            // mix 0 with pre/post at unity gain: dry path is the identity
            let dry = State { mix: 0, ..State::default() };
            for render in [false, true] {
                let mut x = input;
                process(&mut x, &dry, render);
                assert_eq!(x, input, "render {render}");
            }
            // defaults (fully wet): silence stays silent, the curve is odd, all finite
            for render in [false, true] {
                let mut x = input;
                process(&mut x, &State::default(), render);
                assert_eq!(x[0], 0.0);
                assert!((x[1] + x[2]).abs() < 1e-6, "render {render}: {x:?}");
                assert!(x.iter().all(|v| v.is_finite()), "render {render}: {x:?}");
            }
            // an empty block is a no-op
            process(&mut [], &State::default(), false);
            // out-of-range raw controls clamp through the curve selection, as in FL
            let wild = State { pre: 128, threshold: 99, type_: -3, mix: 128, post: 128 };
            let mut a = input;
            process(&mut a, &wild, false);
            let clamped = State { pre: 128, threshold: 10, type_: 0, mix: 128, post: 128 };
            let mut b = input;
            process(&mut b, &clamped, false);
            assert_eq!(a, b);
        }
    }
}

// FL's live kernel: index = x·drive·8191 rounded to nearest, odd symmetry, no interpolation
fn kernel_live(x: &mut [f32], t: &[i16], dry: f32, wet: f32, drive: f32) {
    let k = drive as f64 * N as f64;
    let w = wet as f64 * 3.0517578125e-05;
    let a = dry as f64;
    for v in x.iter_mut() {
        let xx = *v as f64;
        let vv = xx * k;
        let j: i64 = if vv.abs() >= 2147483648.0 { -2147483648 } else { vv.round_ties_even() as i64 };
        let aj = (if j < 0 { -j } else { j }).min(N as i64) as usize;
        let tt = if j < 0 { -(t[aj] as f64) } else { t[aj] as f64 };
        *v = (xx * a + tt * w) as f32;
    }
}

// FL's render kernel: truncated index, linear interpolation
fn kernel_render(x: &mut [f32], t: &[i16], dry: f32, wet: f32, drive: f32) {
    let k = drive as f64 * N as f64;
    let w = wet as f64 * 3.0517578125e-05;
    let a = dry as f64;
    for v in x.iter_mut() {
        let xx = *v as f64;
        let vv = xx * k;
        let mut tt = 0.0f64; // an index out of the 32-bit range gives 0
        if vv.abs() < 2147483648.0 {
            let j = vv.trunc() as i64;
            let fr = vv - j as f64;
            let aj = (if j < 0 { -j } else { j }).min(N as i64) as usize;
            let t0 = t[aj] as f64;
            let t1 = t[aj + 1] as f64;
            tt = if j >= 0 { t0 + (t1 - t0) * fr } else { -(t0 - (t1 - t0) * fr) };
        }
        *v = (xx * a + tt * w) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_have_fl_shape() {
        let a = curve(0, 10);
        let b = curve(1, 1);
        assert_eq!(a.len(), ENTRIES);
        // entry 0 is the bottom of the range, 8191 the top
        assert!(a[0] < 100);
        assert!(a[8191] > 1000);
        assert!(a[0] < a[8191]);
        assert_eq!(a[8192], a[8191]);
        assert_ne!(a[500], b[500]);
        // out-of-range requests are clamped
        assert_eq!(curve(9, 99)[100], curve(1, 10)[100]);
    }

    #[test]
    fn the_shaper_is_odd_and_bounded() {
        let input: Vec<f32> = vec![0.25, -0.25, 0.75, -0.75, 0.0];
        let mut live = input.clone();
        host_shaper(&mut live, 0, 10, 0.0, 1.0, 0.1, false);
        let mut render = input.clone();
        host_shaper(&mut render, 0, 10, 0.0, 1.0, 0.1, true);
        assert!((live[0] + live[1]).abs() < 1e-6);
        assert!((render[0] + render[1]).abs() < 1e-6);
        assert_eq!(live[4], 0.0);
        assert!(live.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        // dry = 1 leaves the signal alone
        let mut dry = input.clone();
        host_shaper(&mut dry, 0, 10, 1.0, 0.0, 0.1, false);
        assert_eq!(dry, input);
    }
}
