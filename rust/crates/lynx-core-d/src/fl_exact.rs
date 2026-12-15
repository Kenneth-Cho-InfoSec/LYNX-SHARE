//! Exact FL effect state parsers, ported from the parse/model part of FL's effect sources:
//! `ParametricEqFl.cpp`, `FruityDynamics.cpp`, `FruityShapers.cpp`, `FruityFilters.cpp`,
//! `FruityBasicFx.cpp`, `FruityDelay.cpp` and `FrequencySplitter.cpp`. The DSP engines stay in the
//! DSP crates; `StereoFx` is reused from `lynx-dsp`.

fn i32_at(d: &[u8], offset: usize) -> i32 {
    if offset + 4 <= d.len() {
        i32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
    } else {
        0
    }
}

fn f32_at(d: &[u8], offset: usize) -> f32 {
    f32::from_bits(i32_at(d, offset) as u32)
}

fn f64_at(d: &[u8], offset: usize) -> f64 {
    if offset + 8 <= d.len() {
        f64::from_le_bytes(d[offset..offset + 8].try_into().unwrap())
    } else {
        0.0
    }
}

fn normalised(raw: i32, min: i32, max: i32) -> f32 {
    if max > min {
        (raw.clamp(min, max) - min) as f32 / (max - min) as f32
    } else {
        0.0
    }
}

fn raw_from(v: f32, lo: i32, hi: i32) -> i32 {
    lo + (v.clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round() as i32
}

// ============================================================================================== Parametric EQ

pub mod peqfl {
    pub const LAW_PARAM: usize = 36;
    pub const PROCESSING_PARAM: usize = 37;
    pub const LINEAR_PARAM: usize = 38;
    pub const MASK_PARAM: usize = 39;
    pub const V1_FREQ_PARAM: usize = 40;
    pub const V1_MAIN_PARAM: usize = 47;
    pub const LINEAR_QUALITY_PARAM: usize = 40;
    pub const LINEAR_FADE_PARAM: usize = 41;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum Law {
        Lynx,
        #[default]
        Peq2,
        Peq1,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum Processing {
        #[default]
        Plain,
        Hq,
        HqExternal,
        HqAlternative,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Settings {
        pub law: Law,
        pub gain: [i32; 7],
        pub freq: [i32; 7],
        pub width: [i32; 7],
        pub kind: [i32; 7],
        pub order: [i32; 7],
        pub main: i32,
        pub processing: Processing,
        pub linear_phase: bool,
        pub linear_quality: i32,
        pub linear_fade: i32,
        pub mask: u32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                law: Law::Peq2,
                gain: [0; 7],
                freq: [0; 7],
                width: [0; 7],
                kind: [0; 7],
                order: [0; 7],
                main: 0,
                processing: Processing::Plain,
                linear_phase: false,
                linear_quality: 2,
                linear_fade: 0,
                mask: 0x7F,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct LinearOptions {
        pub quality: i32,
        pub smoothing: i32,
    }

    pub fn parse_linear_options(d: &[u8]) -> LinearOptions {
        let mut o = LinearOptions::default();
        if super::i32_at(d, 0) >= 4 && d.len() >= 0x13D {
            o.quality = super::i32_at(d, 0x135).clamp(0, 7);
            o.smoothing = super::i32_at(d, 0x139).clamp(0, 3);
        }
        o
    }

    pub fn parse_peq2(d: &[u8]) -> Option<Settings> {
        if d.len() < 0x12D {
            return None;
        }
        let mut s = Settings { law: Law::Peq2, ..Default::default() };
        let version = super::i32_at(d, 0);
        let p = |i: usize| super::i32_at(d, 4 + 4 * i);
        for b in 0..7 {
            s.gain[b] = p(b);
            s.freq[b] = p(7 + b);
            s.width[b] = p(14 + b);
            s.kind[b] = p(21 + b);
            s.order[b] = p(28 + b);
        }
        s.main = p(35);
        let ui = super::i32_at(d, 0x124) as u32;
        let hq = (ui & 1) != 0;
        let design = (ui >> 1) as u8;
        let mut options = 0u8;
        if version >= 4 && d.len() >= 0x142 {
            options = d[0x13D];
            s.mask = (super::i32_at(d, 0x13E) as u32) & 0x7F;
        }
        s.linear_phase = (options & 1) != 0;
        let lin = parse_linear_options(d);
        s.linear_quality = lin.quality;
        s.linear_fade = lin.smoothing;
        if hq && design == 0 {
            s.processing = if (options & 2) != 0 { Processing::HqExternal } else { Processing::Hq };
        } else if hq && design == 1 {
            s.processing = Processing::HqAlternative;
        }
        Some(s)
    }

    pub fn parse_peq1(d: &[u8]) -> Option<Settings> {
        if d.len() < 4 * 28 {
            return None;
        }
        let mut s = Settings { law: Law::Peq1, ..Default::default() };
        let p = |i: usize| super::i32_at(d, 4 * i);
        for b in 0..7 {
            s.gain[b] = p(b);
            s.freq[b] = p(7 + b);
            s.width[b] = p(14 + b);
            s.kind[b] = p(21 + b);
        }
        s.main = if d.len() >= 4 * 29 { p(28) } else { 128 };
        Some(s)
    }

    fn lynx_hz_value(hz: f64) -> f32 {
        ((hz.max(1.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }
    fn peq1_hz(raw: i32) -> f64 {
        let x = raw as f64 * 1.52587890625e-05;
        let e = (x * 101.0f64.ln()).exp() - 1.0;
        e as f32 as f64 * 159.9 + 10.0
    }
    fn peq1_main_gain(v: i32) -> f32 {
        let x = v as f32 * 0.0078125;
        if x == 1.0 {
            return 1.0;
        }
        (((x * 2.39789534f32) as f64).exp() - 1.0) as f32 * 0.1
    }
    fn peq1_main_db(raw: i32) -> f64 {
        20.0 * (peq1_main_gain(raw).max(1.0e-6) as f64).log10()
    }
    fn gain_param(db: f64) -> f32 {
        (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
    }

    const LYNX_OF_FL: [usize; 8] = [0, 5, 6, 4, 7, 2, 1, 3];
    const FL_OF_LYNX: [i32; 8] = [0, 6, 5, 7, 3, 1, 2, 4];

    fn from_raw01(p: f32, range: f64) -> i32 {
        (p as f64 * range).round() as i32
    }

    /// The law the parameters belong to: `law_param` 0.5 = PEQ 2, 1 = PEQ 1, else LYNX's.
    pub fn law_of(params: &[f32]) -> Law {
        match (params[LAW_PARAM] * 2.0).round() as i32 {
            1 => Law::Peq2,
            2 => Law::Peq1,
            _ => Law::Lynx,
        }
    }

    /// The inverse of [`to_params`] (the law must not be [`Law::Lynx`]).
    pub fn from_params(params: &[f32]) -> Settings {
        let mut s = Settings::default();
        s.law = if law_of(params) == Law::Peq1 { Law::Peq1 } else { Law::Peq2 };
        for b in 0..7 {
            let lt = ((params[4 * b] * 7.0).round() as i32).clamp(0, 7) as usize;
            s.kind[b] = FL_OF_LYNX[lt];
            s.gain[b] = (((params[4 * b + 2] as f64) - 0.5) * 3600.0).round() as i32;
            s.width[b] = from_raw01(params[4 * b + 3], 65536.0);
            s.order[b] = ((params[29 + b] * 6.0).round() as i32 - 3).clamp(-3, 3);
            let f = params[4 * b + 1];
            if s.law == Law::Peq2 {
                s.freq[b] = from_raw01(f, 65536.0);
            } else {
                // FL's own value while the band has not been moved in the editor; else the nearest v1 value
                let raw = from_raw01(params[V1_FREQ_PARAM + b], 65536.0);
                if lynx_hz_value(peq1_hz(raw)) == f {
                    s.freq[b] = raw;
                } else {
                    let hz = 20.0 * 1000.0f64.powf((f as f64).clamp(0.0, 1.0));
                    let x = (((hz.clamp(10.0, 16000.0) - 10.0) / 159.9 + 1.0).ln()) / 101.0f64.ln();
                    s.freq[b] = ((x * 65536.0).round() as i32).clamp(0, 65536);
                }
                s.order[b] = 0;
            }
        }
        if s.law == Law::Peq2 {
            s.main = (((params[28] as f64) - 0.5) * 3600.0).round() as i32;
            s.linear_quality = (params[LINEAR_QUALITY_PARAM] * 7.0).round() as i32;
            s.linear_fade = (params[LINEAR_FADE_PARAM] * 3.0).round() as i32;
        } else {
            let raw = from_raw01(params[V1_MAIN_PARAM], 256.0);
            if gain_param(peq1_main_db(raw)) == params[28] {
                s.main = raw;
            } else {
                // nearest raw level to the edited dB value: gain = (11^(raw/128) - 1)/10
                let g = 10.0f64.powf(((params[28] as f64) - 0.5) * 36.0 / 20.0);
                s.main = ((128.0 * (g * 10.0 + 1.0).ln() / 11.0f64.ln()).round() as i32).clamp(0, 256);
            }
        }
        s.processing = match ((params[PROCESSING_PARAM] * 3.0).round() as i32).clamp(0, 3) {
            0 => Processing::Plain,
            1 => Processing::Hq,
            2 => Processing::HqExternal,
            _ => Processing::HqAlternative,
        };
        s.linear_phase = params[LINEAR_PARAM] >= 0.5;
        s.mask = ((params[MASK_PARAM] * 127.0).round() as i32).clamp(0, 127) as u32;
        s
    }

    pub fn to_params(s: &Settings, params: &mut [f32]) {
        for b in 0..7 {
            let ui = if (0..8).contains(&s.kind[b]) { s.kind[b] as usize } else { 0 };
            params[4 * b] = LYNX_OF_FL[ui] as f32 / 7.0;
            params[4 * b + 2] = ((s.gain[b] as f64 / 3600.0 + 0.5) as f32).clamp(0.0, 1.0);
            params[4 * b + 3] = (s.width[b] as f64 / 65536.0).clamp(0.0, 1.0) as f32;
            params[29 + b] = (s.order[b].clamp(-3, 3) + 3) as f32 / 6.0;
            if s.law == Law::Peq2 {
                params[4 * b + 1] = (s.freq[b] as f64 / 65536.0).clamp(0.0, 1.0) as f32;
            } else {
                params[V1_FREQ_PARAM + b] = (s.freq[b] as f64 / 65536.0).clamp(0.0, 1.0) as f32;
                params[4 * b + 1] = lynx_hz_value(peq1_hz(s.freq[b]));
            }
        }
        if s.law == Law::Peq2 {
            params[28] = ((s.main as f64 / 3600.0 + 0.5) as f32).clamp(0.0, 1.0);
            params[LINEAR_QUALITY_PARAM] = s.linear_quality.clamp(0, 7) as f32 / 7.0;
            params[LINEAR_FADE_PARAM] = s.linear_fade.clamp(0, 3) as f32 / 3.0;
        } else {
            params[V1_MAIN_PARAM] = (s.main as f64 / 256.0).clamp(0.0, 1.0) as f32;
            params[28] = gain_param(peq1_main_db(s.main));
        }
        params[LAW_PARAM] = if s.law == Law::Peq1 { 1.0 } else { 0.5 };
        params[PROCESSING_PARAM] = match s.processing {
            Processing::Plain => 0.0,
            Processing::Hq => 1.0 / 3.0,
            Processing::HqExternal => 2.0 / 3.0,
            Processing::HqAlternative => 1.0,
        };
        params[LINEAR_PARAM] = if s.linear_phase { 1.0 } else { 0.0 };
        params[MASK_PARAM] = (s.mask & 0x7F) as f32 / 127.0;
    }
}

// ========================================================================================== Fruity Dynamics

pub mod fldyn {
    use super::*;

    pub const LIMITER_CONTROLS: usize = 18;
    pub const LIMITER_PARAMS: usize = LIMITER_CONTROLS + 1;
    pub const LIMITER_MIN: [i32; 18] = [0, 0, 0, 0, 1, 0, 1, 0, 0, -1000, -1000, 0, 0, 1, 0, 0, 0, 0];
    pub const LIMITER_MAX: [i32; 18] = [2000, 1000, 2000, 10000, 8, 10000, 8, 10000, 1000, 1000, 1000, 10000, 10000, 8, 10000, 1000, 1000, 10000];
    pub const LIMITER_DEFAULT: [i32; 18] = [1000, 1000, 1000, 1115, 3, 5000, 3, 2882, 1000, 0, 0, 0, 6666, 1, 650, 1000, 0, 4187];

    #[derive(Clone, Debug, PartialEq)]
    pub struct LimiterState {
        pub version: i32,
        pub p: [i32; LIMITER_CONTROLS],
        pub sidechain: i32,
        pub exact_ceiling: bool,
    }
    impl Default for LimiterState {
        fn default() -> Self {
            Self { version: 7, p: LIMITER_DEFAULT, sidechain: 0, exact_ceiling: false }
        }
    }

    pub const COMPRESSOR_CONTROLS: usize = 6;
    pub const COMPRESSOR_PARAMS: usize = COMPRESSOR_CONTROLS + 1;
    pub const COMPRESSOR_MIN: [i32; 6] = [-600, 4, -300, 0, 1, 0];
    pub const COMPRESSOR_MAX: [i32; 6] = [0, 300, 300, 4000, 4000, 7];
    pub const COMPRESSOR_DEFAULT: [i32; 6] = [0, 10, 0, 150, 200, 0];

    #[derive(Clone, Debug, PartialEq)]
    pub struct CompressorState {
        pub version: i32,
        pub p: [i32; COMPRESSOR_CONTROLS],
        pub lookahead: bool,
        pub sidechain: i32,
    }
    impl Default for CompressorState {
        fn default() -> Self {
            Self { version: 3, p: COMPRESSOR_DEFAULT, lookahead: true, sidechain: 0 }
        }
    }

    pub fn parse_limiter(d: &[u8]) -> Option<LimiterState> {
        if d.len() < 4 {
            return None;
        }
        let mut s = LimiterState { version: i32_at(d, 0), ..Default::default() };
        if s.version > 4 {
            if d.len() < 4 + LIMITER_CONTROLS * 4 {
                return None;
            }
            for i in 0..LIMITER_CONTROLS {
                s.p[i] = i32_at(d, 4 + 4 * i).clamp(LIMITER_MIN[i], LIMITER_MAX[i]);
            }
            if s.version >= 6 && d.len() >= 0xA8 {
                s.sidechain = i32_at(d, 0xA4);
            }
        }
        if s.version > 6 && d.len() > 0xA8 {
            s.exact_ceiling = (d[0xA8] & 1) != 0;
        }
        Some(s)
    }

    pub fn parse_compressor(d: &[u8]) -> Option<CompressorState> {
        if d.len() < 4 + COMPRESSOR_CONTROLS * 4 {
            return None;
        }
        let mut s = CompressorState { version: i32_at(d, 0), ..Default::default() };
        if s.version >= 4 {
            return None;
        }
        for i in 0..COMPRESSOR_CONTROLS {
            s.p[i] = i32_at(d, 4 + 4 * i).clamp(COMPRESSOR_MIN[i], COMPRESSOR_MAX[i]);
        }
        s.lookahead = d.len() >= 32 && (i32_at(d, 28) & 1) != 0;
        s.sidechain = if s.version > 2 && d.len() >= 36 { i32_at(d, 32) } else { 0 };
        Some(s)
    }

    pub fn limiter_to_params(s: &LimiterState, params: &mut [f32]) {
        for i in 0..LIMITER_CONTROLS {
            params[i] = normalised(s.p[i], LIMITER_MIN[i], LIMITER_MAX[i]);
        }
        params[LIMITER_CONTROLS] = if s.exact_ceiling { 1.0 } else { 0.0 };
    }

    pub fn compressor_to_params(s: &CompressorState, params: &mut [f32]) {
        for i in 0..COMPRESSOR_CONTROLS {
            params[i] = normalised(s.p[i], COMPRESSOR_MIN[i], COMPRESSOR_MAX[i]);
        }
        params[COMPRESSOR_CONTROLS] = if s.lookahead { 1.0 } else { 0.0 };
    }
}

// ============================================================================================ Fruity Shapers

pub mod flshape {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SoftClipperState {
        pub threshold: i32,
        pub post: i32,
    }
    impl Default for SoftClipperState {
        fn default() -> Self {
            Self { threshold: 100, post: 128 }
        }
    }

    pub fn parse_soft_clipper(state: &[u8]) -> Option<SoftClipperState> {
        if state.len() < 8 {
            return None;
        }
        Some(SoftClipperState { threshold: i32_at(state, 0), post: i32_at(state, 4) })
    }

    pub fn soft_clipper_to_params(s: &SoftClipperState, params: &mut [f32]) {
        params[0] = normalised(s.threshold, 1, 127);
        params[1] = normalised(s.post, 0, 160);
    }

    pub fn soft_clipper_from_params(params: &[f32]) -> SoftClipperState {
        SoftClipperState {
            threshold: raw_from(params.first().copied().unwrap_or(0.0), 1, 127),
            post: raw_from(params.get(1).copied().unwrap_or(0.0), 0, 160),
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct WsPoint {
        pub dt: f32,
        pub y: f32,
        pub tension: f32,
        pub mode: u8,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct WaveShaperState {
        pub version: i32,
        pub pre: i32,
        pub mix: i32,
        pub post: i32,
        pub oversampling: i32,
        pub unipolar: bool,
        pub center: bool,
        pub hq: bool,
        pub smooth: bool,
        pub points: Vec<WsPoint>,
    }
    impl Default for WaveShaperState {
        fn default() -> Self {
            Self {
                version: 4,
                pre: 128,
                mix: 128,
                post: 128,
                oversampling: 0,
                unipolar: false,
                center: false,
                hq: false,
                smooth: false,
                points: Vec::new(),
            }
        }
    }

    pub fn parse_wave_shaper(d: &[u8]) -> Option<WaveShaperState> {
        if d.len() < 34 {
            return None;
        }
        let mut v = i32_at(d, 0) as u32;
        if (v as i32) > 0x40003 {
            return None;
        }
        if v > 0xffff {
            v >>= 16;
        }
        let mut s = WaveShaperState {
            version: v as i32,
            pre: i32_at(d, 4),
            mix: i32_at(d, 8),
            post: i32_at(d, 12),
            unipolar: d[16] != 0,
            center: d[17] != 0,
            oversampling: i32_at(d, 18),
            ..Default::default()
        };
        let mut o = 22usize;
        let map_version = i32_at(d, o + 4);
        let n = i32_at(d, o + 8);
        o += 12;
        let size = if map_version >= 2 {
            24
        } else if map_version == 1 {
            16
        } else {
            12
        };
        if !(0..=3).contains(&map_version) || !(0..=100000).contains(&n) || d.len() < o + size * n as usize + 20 {
            return None;
        }
        let mut prev = 0.0f32;
        for _ in 0..n {
            let mut p = WsPoint {
                dt: if map_version >= 2 { f64_at(d, o) as f32 } else { f32_at(d, o) },
                y: if map_version >= 2 { f64_at(d, o + 8) as f32 } else { f32_at(d, o + 4) },
                tension: f32_at(d, o + if map_version >= 2 { 16 } else { 8 }),
                mode: if map_version >= 2 { d[o + 20] } else if map_version == 1 { d[o + 12] } else { 0 },
            };
            if p.y.is_nan() {
                p.y = prev;
            }
            prev = p.y;
            s.points.push(p);
            o += size;
        }
        o += 20;
        if v > 1 && d.len() >= o + 4 {
            o += 4; // step-editing flag (editor only)
        }
        if v > 2 && d.len() > o {
            s.hq = d[o] != 0;
            o += 1;
        }
        if v > 3 && d.len() > o {
            s.smooth = d[o] != 0;
        }

        let pts = &mut s.points;
        if let Some(first) = pts.first().copied() {
            if first.dt > 0.0 {
                pts.insert(0, WsPoint { dt: 0.0, y: first.y, tension: 0.0, mode: 0 });
            }
        }
        let total: f64 = pts.iter().map(|p| p.dt as f64).sum();
        if total > 0.0 {
            let f = 1.0 / total;
            if f != 1.0 {
                for p in pts.iter_mut() {
                    p.dt = (p.dt as f64 * f) as f32;
                }
            }
        } else {
            pts.push(WsPoint { dt: 1.0, y: pts.last().map_or(0.0, |p| p.y), tension: 0.0, mode: 0 });
        }
        Some(s)
    }

    pub fn wave_shaper_to_params(s: &WaveShaperState, params: &mut [f32]) {
        params[0] = normalised(s.pre, 64, 192);
        params[1] = normalised(s.mix, 0, 128);
        params[2] = normalised(s.post, 0, 128);
        params[3] = normalised(s.oversampling, 0, 4);
        params[4] = if s.hq { 1.0 } else { 0.0 };
        params[5] = if s.smooth { 1.0 } else { 0.0 };
        params[6] = if s.center { 1.0 } else { 0.0 };
        params[7] = if s.unipolar { 1.0 } else { 0.0 };
    }

    fn default_curve() -> Vec<WsPoint> {
        vec![WsPoint { dt: 0.0, y: 0.0, tension: 0.0, mode: 0 }, WsPoint { dt: 1.0, y: 1.0, tension: 0.0, mode: 0 }]
    }

    pub fn write_wave_shaper(s: &WaveShaperState, base: &[u8]) -> Vec<u8> {
        // what is kept from an FL state: the map's kind, its 20-byte header and the editor flag
        let mut map_kind: i32 = 3;
        let mut editor_flag: i32 = 1;
        let mut header = [0u8; 20];
        let defaults = [0i32, -1, -1, -1, -1];
        for (k, v) in defaults.iter().enumerate() {
            header[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        if let Some(old) = parse_wave_shaper(base) {
            let o = 22;
            let n = i32_at(base, o + 8) as usize;
            let map_version = i32_at(base, o + 4);
            let size = if map_version >= 2 { 24 } else if map_version == 1 { 16 } else { 12 };
            let end = o + 12 + size * n;
            map_kind = i32_at(base, o);
            if end + 20 <= base.len() {
                header.copy_from_slice(&base[end..end + 20]);
            }
            if old.version > 1 && base.len() >= end + 24 {
                editor_flag = i32_at(base, end + 20);
            }
        }

        let mut b = Vec::with_capacity(60 + 24 * s.points.len());
        let put_i32 = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        let put_f64 = |b: &mut Vec<u8>, v: f64| b.extend_from_slice(&v.to_le_bytes());
        let put_f32 = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        put_i32(&mut b, 0x40003);
        put_i32(&mut b, s.pre);
        put_i32(&mut b, s.mix);
        put_i32(&mut b, s.post);
        b.push(if s.unipolar { 1 } else { 0 });
        b.push(if s.center { 1 } else { 0 });
        put_i32(&mut b, s.oversampling);
        let points = if s.points.is_empty() { default_curve() } else { s.points.clone() };
        put_i32(&mut b, map_kind);
        put_i32(&mut b, 3);
        put_i32(&mut b, points.len() as i32);
        for p in &points {
            put_f64(&mut b, p.dt.max(0.0) as f64);
            put_f64(&mut b, p.y as f64);
            put_f32(&mut b, p.tension);
            b.push(p.mode);
            b.push(0);
            b.push(0);
            b.push(0);
        }
        b.extend_from_slice(&header);
        put_i32(&mut b, editor_flag);
        b.push(if s.hq { 1 } else { 0 });
        b.push(if s.smooth { 1 } else { 0 });
        b
    }
}

// ============================================================================================= Fruity Filters

pub mod flfilter {
    use super::*;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FastLPState {
        pub cutoff: i32,
        pub reso: i32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FreeFilterState {
        pub kind: i32,
        pub freq: i32,
        pub q: i32,
        pub gain: i32,
        pub center: bool,
    }
    impl Default for FreeFilterState {
        fn default() -> Self {
            Self { kind: 100, freq: 512, q: 169, gain: 676, center: false }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FilterState {
        pub raw: [i32; 6],
        pub center: bool,
    }
    impl Default for FilterState {
        fn default() -> Self {
            Self { raw: [1024, 205, 1024, 0, 512, 0], center: false }
        }
    }

    pub fn parse_fast_lp(d: &[u8]) -> Option<FastLPState> {
        if d.len() < 12 || i32_at(d, 0) >= 2 {
            return None;
        }
        Some(FastLPState { cutoff: i32_at(d, 4), reso: i32_at(d, 8) })
    }

    pub fn fast_lp_to_params(s: &FastLPState, p: &mut [f32]) {
        p[0] = normalised(s.cutoff, 0, 1024);
        p[1] = normalised(s.reso, 0, 1024);
    }

    pub fn parse_free_filter(d: &[u8]) -> Option<FreeFilterState> {
        if d.len() < 20 {
            return None;
        }
        let version = i32_at(d, 0);
        if version >= 3 {
            return None;
        }
        let mut s = FreeFilterState {
            kind: i32_at(d, 4),
            freq: i32_at(d, 8),
            q: i32_at(d, 12),
            gain: i32_at(d, 16),
            center: false,
        };
        if version > 1 {
            if d.len() < 21 {
                return None;
            }
            s.center = (d[20] & 1) != 0;
        }
        if s.kind < 100 {
            s.kind = 100 + (((s.kind / 10) as f64 - 0.5) / 7.0 * 600.0).round_ties_even() as i32;
        }
        Some(s)
    }

    pub fn free_filter_to_params(s: &FreeFilterState, p: &mut [f32]) {
        p[0] = normalised(s.kind, 100, 700);
        p[1] = normalised(s.freq, 0, 1024);
        p[2] = normalised(s.q, 0, 1024);
        p[3] = normalised(s.gain, 0, 1024);
        p[4] = if s.center { 1.0 } else { 0.0 };
    }

    pub fn parse_filter(d: &[u8]) -> Option<FilterState> {
        if d.len() < 28 {
            return None;
        }
        let version = i32_at(d, 0);
        if version >= 3 {
            return None;
        }
        let mut s = FilterState::default();
        for i in 0..6 {
            s.raw[i] = i32_at(d, 4 + 4 * i);
        }
        if version > 1 {
            if d.len() < 29 {
                return None;
            }
            s.center = (d[28] & 1) != 0;
        }
        Some(s)
    }

    pub fn filter_to_params(s: &FilterState, p: &mut [f32]) {
        for i in 0..5 {
            p[i] = normalised(s.raw[i], 0, 1024);
        }
        p[5] = if s.raw[5] == 1 { 1.0 } else { 0.0 };
        p[6] = if s.center { 1.0 } else { 0.0 };
    }
}

// ========================================================================================== Fruity Basic FX

pub mod flbasic {
    use super::*;
    use lynx_core::song::meter::MAX_MIXER_TRACKS;

    pub const PAN_O_MATIC_PARAMS: usize = 6;
    pub const BALANCE_PARAMS: usize = 2;
    pub const BLOOD_OVERDRIVE_PARAMS: usize = 6;
    pub const SEND_PARAMS: usize = 4;
    pub const LEGACY_SEND_SPAN: i32 = 127;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PanOMaticState {
        pub pan: i32,
        pub vol: i32,
        pub shape: i32,
        pub target: i32,
        pub amount: i32,
        pub speed: i32,
    }
    impl Default for PanOMaticState {
        fn default() -> Self {
            Self { pan: 128, vol: 256, shape: 0, target: 0, amount: 64, speed: 27500 }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct BalanceState {
        pub pan: i32,
        pub vol: i32,
    }
    impl Default for BalanceState {
        fn default() -> Self {
            Self { pan: 0, vol: 256 }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct BloodOverdriveState {
        pub raw: [i32; 6],
    }
    impl Default for BloodOverdriveState {
        fn default() -> Self {
            Self { raw: [0, 5000, 0, 0, 0, 10000] }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SendState {
        pub pan: i32,
        pub vol: i32,
        pub dry: i32,
        pub track: i32,
    }
    impl Default for SendState {
        fn default() -> Self {
            Self { pan: 0, vol: 256, dry: 256, track: 0 }
        }
    }

    pub fn parse_pan_o_matic(d: &[u8]) -> Option<PanOMaticState> {
        if d.len() < 24 {
            return None;
        }
        Some(PanOMaticState { pan: i32_at(d, 0), vol: i32_at(d, 4), shape: i32_at(d, 8), target: i32_at(d, 12), amount: i32_at(d, 16), speed: i32_at(d, 20) })
    }

    pub fn parse_balance(d: &[u8]) -> Option<BalanceState> {
        if d.len() < 8 {
            return None;
        }
        Some(BalanceState { pan: i32_at(d, 0), vol: i32_at(d, 4) })
    }

    pub fn parse_send(d: &[u8]) -> Option<SendState> {
        if d.len() < 16 {
            return None;
        }
        Some(SendState { pan: i32_at(d, 0), vol: i32_at(d, 4), dry: i32_at(d, 8), track: i32_at(d, 12) })
    }

    pub fn parse_blood_overdrive(d: &[u8]) -> Option<BloodOverdriveState> {
        if d.len() < 28 || i32_at(d, 0) >= 4 {
            return None;
        }
        let mut s = BloodOverdriveState::default();
        for i in 0..6 {
            s.raw[i] = i32_at(d, 4 + 4 * i);
        }
        Some(s)
    }

    const POM_LO: [i32; 6] = [0, 0, 0, 0, 0, 0];
    const POM_HI: [i32; 6] = [256, 320, 2, 2, 128, 55000];
    const OD_HI: [i32; 6] = [10000, 10000, 10000, 1, 10000, 10000];

    pub fn pan_o_matic_to_params(s: &PanOMaticState, p: &mut [f32]) {
        let v = [s.pan, s.vol, s.shape, s.target, s.amount, s.speed];
        for i in 0..6 {
            p[i] = normalised(v[i], POM_LO[i], POM_HI[i]);
        }
    }

    pub fn balance_to_params(s: &BalanceState, p: &mut [f32]) {
        p[0] = normalised(s.pan, -128, 128);
        p[1] = normalised(s.vol, 0, 320);
    }

    pub fn blood_overdrive_to_params(s: &BloodOverdriveState, p: &mut [f32]) {
        for i in 0..6 {
            p[i] = normalised(s.raw[i], 0, OD_HI[i]);
        }
    }

    pub fn send_track_value(track: i32) -> f32 {
        normalised(track.clamp(0, MAX_MIXER_TRACKS as i32 - 1), 0, MAX_MIXER_TRACKS as i32 - 1)
    }

    pub fn send_track(value: f32) -> i32 {
        raw_from(value, 0, MAX_MIXER_TRACKS as i32 - 1)
    }

    pub fn rescale_send_track_value(value: f32, saved_span: i32) -> f32 {
        if saved_span <= 0 || saved_span == MAX_MIXER_TRACKS as i32 - 1 {
            return value;
        }
        send_track_value(raw_from(value, 0, saved_span))
    }

    pub fn send_track_value_in_span(value: f32, span: i32) -> f32 {
        if span <= 0 || span == MAX_MIXER_TRACKS as i32 - 1 {
            return value;
        }
        normalised(send_track(value).clamp(0, span), 0, span)
    }

    pub fn save_send_span(values: &[f32]) -> i32 {
        for &v in values {
            if send_track(v) > LEGACY_SEND_SPAN {
                return MAX_MIXER_TRACKS as i32 - 1;
            }
        }
        LEGACY_SEND_SPAN
    }

    pub fn send_to_params(s: &SendState, p: &mut [f32]) {
        p[0] = normalised(s.pan, -128, 128);
        p[1] = normalised(s.vol, 0, 320);
        p[2] = normalised(s.dry, 0, 256);
        p[3] = send_track_value(s.track);
    }
}

// ============================================================================================== Fruity Delay

pub mod fldelay {
    use super::*;

    pub const DELAY2_CONTROLS: usize = 8;
    pub const DELAY2_MIN: [i32; 8] = [-128, 0, 0, 0, 1, -512, 0, 0];
    pub const DELAY2_MAX: [i32; 8] = [128, 160, 160, 127, 768, 512, 2, 128];
    pub const DELAY2_DEFAULT: [i32; 8] = [0, 128, 128, 64, 144, 0, 0, 128];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Delay2State {
        pub v: [i32; DELAY2_CONTROLS],
    }
    impl Default for Delay2State {
        fn default() -> Self {
            Self { v: DELAY2_DEFAULT }
        }
    }

    pub const DELAY3_CONTROLS: usize = 26;
    pub const DELAY3_MIN: [i32; 26] = [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -3000, 0];
    pub const DELAY3_MAX: [i32; 26] = [6000, 3, 1, 1, 768, 6000, 1000, 6000, 6000, 6000, 6000, 6000, 6000, 1, 6000, 3, 6000, 6000, 6000, 6000, 6000, 60000, 6000, 6000, 3000, 6000];
    pub const DELAY3_DEFAULT: [i32; 26] = [6000, 1, 1, 0, 192, 3000, 500, 6000, 3000, 0, 0, 0, 0, 1, 3000, 0, 6000, 0, 0, 0, 0, 60000, 6000, 6000, 0, 6000];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Delay3State {
        pub v: [i32; DELAY3_CONTROLS],
    }
    impl Default for Delay3State {
        fn default() -> Self {
            Self { v: DELAY3_DEFAULT }
        }
    }

    pub fn parse_delay2(state: &[u8]) -> Option<Delay2State> {
        if state.len() < 32 {
            return None;
        }
        let mut s = Delay2State::default();
        for i in 0..DELAY2_CONTROLS {
            s.v[i] = i32_at(state, 4 * i).clamp(DELAY2_MIN[i], DELAY2_MAX[i]);
        }
        Some(s)
    }

    pub fn parse_delay3(state: &[u8]) -> Option<Delay3State> {
        if state.len() < 4 + 4 * DELAY3_CONTROLS || i32_at(state, 0) != 1 {
            return None;
        }
        let mut s = Delay3State::default();
        for i in 0..DELAY3_CONTROLS {
            s.v[i] = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn delay2_to_params(s: &Delay2State, params: &mut [f32]) {
        for i in 0..DELAY2_CONTROLS {
            params[i] = (s.v[i] - DELAY2_MIN[i]) as f32 / (DELAY2_MAX[i] - DELAY2_MIN[i]) as f32;
        }
    }

    pub fn delay3_to_params(s: &Delay3State, params: &mut [f32]) {
        for i in 0..DELAY3_CONTROLS {
            let raw = s.v[i].clamp(DELAY3_MIN[i], DELAY3_MAX[i]);
            params[i] = (raw - DELAY3_MIN[i]) as f32 / (DELAY3_MAX[i] - DELAY3_MIN[i]) as f32;
        }
    }
}

// ========================================================================================= Frequency Splitter

pub mod fsplit {
    use super::*;

    pub const ENGINE_PARAMS: usize = 26;
    pub const OUTPUT_LOW: usize = 26;
    pub const OUTPUT_MID: usize = 27;
    pub const OUTPUT_HIGH: usize = 28;
    pub const SLOT_PARAMS: usize = 29;

    #[derive(Clone, Debug, PartialEq)]
    pub struct State {
        pub words: [i32; 17],
        pub mute_bits: i32,
        pub params: [f32; ENGINE_PARAMS],
    }
    impl Default for State {
        fn default() -> Self {
            Self { words: [0; 17], mute_bits: 0, params: [0.0; ENGINE_PARAMS] }
        }
    }

    impl State {
        pub fn destinations(&self) -> [i32; 3] {
            [self.words[14], self.words[15], self.words[16]]
        }
    }

    pub fn parse_state(d: &[u8]) -> Option<State> {
        if d.len() < 0x48 {
            return None;
        }
        let version = i32_at(d, 0);
        if !(0..5).contains(&version) {
            return None;
        }
        let mut s = State::default();
        for i in 0..17 {
            s.words[i] = i32_at(d, 4 + 4 * i);
        }
        s.mute_bits = if d.len() >= 0x58 { i32_at(d, 0x54) & 0x3f } else { 0 };
        let unit = |v: f64| v.clamp(0.0, 1.0) as f32;
        let w = s.words;
        let (lo, hi) = (w[0].min(w[1]), w[0].max(w[1]));
        let p = &mut s.params;
        p[0] = unit(lo as f64 / 65536.0);
        p[1] = unit(hi as f64 / 65536.0);
        p[2] = w[2] as f32 / 7.0;
        p[3] = w[3] as f32 / 7.0;
        p[4] = w[4] as f32;
        p[5] = w[5] as f32;
        p[6] = w[6] as f32 / 5.0;
        p[7] = unit(w[7] as f64 / 65536.0);
        for i in 0..6 {
            p[8 + i] = unit((w[8 + i] + 1800) as f64 / 3600.0);
        }
        for i in 0..6 {
            p[14 + i] = if (s.mute_bits >> i) & 1 != 0 { 1.0 } else { 0.0 };
        }
        Some(s)
    }

    pub fn bus_used(s: &State, bus: i32) -> bool {
        if bus == 0 {
            return true;
        }
        s.destinations().iter().any(|&d| d == bus)
    }

    pub fn to_params(s: &State, params: &mut [f32], bus: i32) {
        for i in 0..ENGINE_PARAMS {
            params[i] = s.params[i];
        }
        let dest = s.destinations();
        for b in 0..3 {
            params[OUTPUT_LOW + b] = if bus > 0 && dest[b] == bus { 1.0 } else { 0.0 };
        }
    }
}

// ============================================================================================== Maximus blob

pub mod maximusfx {
    use crate::hlfx::{self, CurvePoint, MaximusBuild as HlBuild, MaximusPreset};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum MaximusBuild {
        #[default]
        Shared,
        Soundgoodizer,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Blob {
        pub build: MaximusBuild,
        pub mix: i32,
        pub state: Vec<u8>,
    }

    const MAGIC: [u8; 4] = *b"LXMX";
    const HEADER_SIZE: usize = 4 + 1 + 1 + 4;

    pub fn pack(blob: &Blob) -> Vec<u8> {
        let mut out = b"LXMX".to_vec();
        out.push(1);
        out.push(if blob.build == MaximusBuild::Soundgoodizer { 1 } else { 0 });
        out.extend_from_slice(&blob.mix.to_le_bytes());
        out.extend_from_slice(&blob.state);
        out
    }

    pub fn unpack(bytes: &[u8]) -> Option<Blob> {
        if bytes.len() < HEADER_SIZE || &bytes[0..4] != &MAGIC || bytes[4] != 1 || bytes[5] > 1 {
            return None;
        }
        let mix = i32::from_le_bytes(bytes[6..10].try_into().unwrap());
        Some(Blob {
            build: if bytes[5] == 1 { MaximusBuild::Soundgoodizer } else { MaximusBuild::Shared },
            mix,
            state: bytes[HEADER_SIZE..].to_vec(),
        })
    }

    pub fn preset_of(blob: &Blob) -> Option<MaximusPreset> {
        hlfx::make_maximus_preset(
            &blob.state,
            if blob.build == MaximusBuild::Soundgoodizer { HlBuild::Soundgoodizer } else { HlBuild::Shared },
        )
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SoundgoodizerState {
        pub preset: i32,
        pub amount: i32,
    }

    pub fn parse_soundgoodizer(state: &[u8]) -> Option<SoundgoodizerState> {
        if state.len() < 12 {
            return None;
        }
        let v0 = super::i32_at(state, 0);
        let v1 = super::i32_at(state, 4);
        if v0 < 1 || !(0..=3).contains(&v1) {
            return None;
        }
        Some(SoundgoodizerState { preset: v1, amount: super::i32_at(state, 8) })
    }

    pub fn soundgoodizer_preset_file(preset: i32) -> &'static str {
        ["a.dat", "b.dat", "c.dat", "d.dat"][if (0..=3).contains(&preset) { preset } else { 0 } as usize]
    }

    // --- editing (MaximusFx.cpp): the 59 state parameters -------------------------------------
    #[derive(Clone, Debug, PartialEq)]
    pub struct StateParam {
        pub name: String,
        pub minimum: i32,
        pub maximum: i32,
        pub default_value: i32,
    }

    pub fn state_params() -> Vec<StateParam> {
        let mut t: Vec<StateParam> = [
            ("Low band frequency", 0, 65536, 19800),
            ("Low band slope", 0, 1, 1),
            ("High band frequency", 0, 65536, 48065),
            ("High band slope", 0, 1, 1),
            ("LMH lookahead delay", 0, 10000, 1115),
            ("LMH mix", 0, 1000, 1000),
            ("Low cut", -1, 65536, 32768),
        ]
        .iter()
        .map(|&(n, lo, hi, d)| StateParam { name: n.into(), minimum: lo, maximum: hi, default_value: d })
        .collect();
        let bands = ["Low", "Mid", "High", "Master"];
        let controls = [
            "mode", "pre gain", "post gain", "stereo separation", "saturation threshold", "saturation ceiling", "attack", "release 2",
            "attack curve", "release", "release curve", "sustain", "envelope mode",
        ];
        let ranges: [(i32, i32, i32); 13] = [
            (0, 3, 0), (0, 2000, 1000), (0, 2000, 1000), (-1000, 1000, 0), (-1000, 1000, 0), (0, 2000, 1000), (0, 10000, 1115),
            (0, 10000, 0), (1, 8, 2), (0, 10000, 5000), (1, 8, 3), (0, 10000, 2882), (0, 1, 0),
        ];
        for b in 0..4 {
            for j in 0..13 {
                let (lo, hi, d) = ranges[j];
                t.push(StateParam { name: format!("{} {}", bands[b], controls[j]), minimum: lo, maximum: hi, default_value: d });
            }
        }
        t
    }

    pub fn state_param_index(name: &str) -> i32 {
        state_params().iter().position(|p| p.name == name).map(|i| i as i32).unwrap_or(-1)
    }

    pub fn state_param(slot_state: &[u8], index: i32) -> Option<i32> {
        let blob = unpack(slot_state)?;
        if !(0..59).contains(&index) || blob.state.len() < 4 + 4 * (index as usize + 1) {
            return None;
        }
        if index == 5 && blob.mix >= 0 {
            return Some(blob.mix);
        }
        Some(super::i32_at(&blob.state, 4 + 4 * index as usize))
    }

    pub fn with_state_param(slot_state: &[u8], index: i32, raw: i32) -> Vec<u8> {
        let Some(mut blob) = unpack(slot_state) else { return slot_state.to_vec() };
        if !(0..59).contains(&index) {
            return slot_state.to_vec();
        }
        let p = &state_params()[index as usize];
        let raw = raw.clamp(p.minimum, p.maximum);
        blob.state = hlfx::with_maximus_params(std::mem::take(&mut blob.state), &[(index, raw)]);
        if index == 5 && blob.mix >= 0 {
            blob.mix = raw;
        }
        pack(&blob)
    }

    fn time_ms(v: i32) -> f64 {
        2.0 * (501.0f64.powf(v as f64 / 10000.0) - 1.0)
    }
    fn gain_text(v: i32) -> String {
        let g = (7.0f64.powf(v as f64 / 1000.0) - 1.0) / 6.0;
        if g <= 0.0 {
            "-inf dB".into()
        } else {
            format!("{:+.1} dB", 20.0 * g.log10())
        }
    }
    fn ms_text(ms: f64) -> String {
        if ms < 10.0 {
            format!("{ms:.2} ms")
        } else if ms < 100.0 {
            format!("{ms:.1} ms")
        } else {
            format!("{ms:.0} ms")
        }
    }

    pub fn state_param_text(index: i32, raw: i32) -> String {
        match index {
            0 | 2 => format!("{} Hz", (30.0 * 533.33f64.powf(raw as f64 / 65536.0)).round() as i32),
            1 | 3 => if raw != 0 { "24 dB/oct".into() } else { "12 dB/oct".into() },
            4 => ms_text(time_ms(raw)),
            5 => format!("{:.1}%", raw as f64 / 10.0),
            6 => {
                if raw < 0 {
                    "Off".into()
                } else {
                    format!("{:.1} Hz", 5.0 * 16.0f64.powf(raw as f64 / 65536.0))
                }
            }
            _ => {
                if !(7..59).contains(&index) {
                    return String::new();
                }
                let band = (index - 7) / 13;
                match (index - 7) % 13 {
                    0 => ["On", "Compression off", "Muted", "Off"][raw.clamp(0, 3) as usize].into(),
                    1 | 2 | 5 => gain_text(raw),
                    3 => format!("{:+.0}%", raw as f64 / 10.0),
                    4 => {
                        if raw == 0 {
                            "No saturation".into()
                        } else {
                            format!("{} {:.0}%", if raw < 0 { "Mode A" } else { "Mode B" }, (raw as f64).abs() / 10.0)
                        }
                    }
                    6 => if raw == 0 && band < 3 { "Default".into() } else { ms_text(time_ms(raw)) },
                    7 => if raw == 0 { "Default".into() } else { ms_text(2.0 * time_ms(raw)) },
                    9 => ms_text(2.0 * time_ms(raw)),
                    8 | 10 => format!("{raw}"),
                    11 => ms_text(time_ms(raw)),
                    12 => if raw != 0 { "RMS".into() } else { "Peak".into() },
                    _ => String::new(),
                }
            }
        }
    }

    pub fn curve_points(slot_state: &[u8], band: i32) -> Vec<(f32, f32)> {
        let Some(blob) = unpack(slot_state) else { return Vec::new() };
        if !(0..=3).contains(&band) {
            return Vec::new();
        }
        let envelopes = hlfx::maximus_envelopes(&blob.state);
        if envelopes.len() < 8 {
            return Vec::new();
        }
        let mut x = 0.0;
        envelopes[2 * band as usize]
            .iter()
            .map(|&(dx, y)| {
                x += dx;
                (x.min(1.0) as f32, y.clamp(0.0, 1.0))
            })
            .collect()
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct CurveEditPoint {
        pub x: f64,
        pub y: f32,
        pub tension: f32,
        pub ty: u8,
    }

    pub fn curve_for_editing(slot_state: &[u8], band: i32) -> Vec<CurveEditPoint> {
        let Some(blob) = unpack(slot_state) else { return Vec::new() };
        if !(0..=3).contains(&band) {
            return Vec::new();
        }
        let mut x = 0.0;
        hlfx::maximus_curve(&blob.state, 2 * band)
            .iter()
            .map(|p| {
                x += p.dx;
                CurveEditPoint { x, y: p.y, tension: p.tension, ty: p.ty }
            })
            .collect()
    }

    pub fn with_curve(slot_state: &[u8], band: i32, points: &[CurveEditPoint]) -> Vec<u8> {
        let Some(mut blob) = unpack(slot_state) else { return slot_state.to_vec() };
        if !(0..=3).contains(&band) || points.is_empty() {
            return slot_state.to_vec();
        }
        let old = hlfx::maximus_curve(&blob.state, 2 * band);
        let mut old_x = Vec::new();
        let mut x = 0.0;
        for p in &old {
            x += p.dx;
            old_x.push(x);
        }
        let mut pts: Vec<CurvePoint> = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            let prev = if i == 0 { 0.0 } else { points[i - 1].x };
            let mut dx = (p.x - prev).max(0.0);
            if i < old.len() && p.x == old_x[i] && (i == 0 || points[i - 1].x == old_x[i - 1]) {
                dx = old[i].dx;
            }
            pts.push(CurvePoint { dx, y: p.y.clamp(0.0, 1.0), tension: p.tension.clamp(-1.0, 1.0), ty: p.ty });
        }
        blob.state = hlfx::with_maximus_curve(&blob.state, 2 * band, &pts);
        pack(&blob)
    }

    pub fn add_curve_point(points: &mut Vec<CurveEditPoint>, x: f64, y: f32, tension: f32, ty: u8) -> i32 {
        if points.len() < 2 {
            return -1;
        }
        let mut x = x.clamp(0.0, 1.0);
        let mut at = 1usize;
        while at < points.len() - 1 && points[at].x <= x {
            at += 1;
        }
        x = x.max(points[at - 1].x).min(points[at].x);
        points.insert(at, CurveEditPoint { x, y: y.clamp(0.0, 1.0), tension, ty });
        at as i32
    }

    pub fn move_curve_point(points: &mut Vec<CurveEditPoint>, index: i32, x: f64, y: f32) -> i32 {
        if index < 0 || index as usize >= points.len() {
            return -1;
        }
        let i = index as usize;
        points[i].y = y.clamp(0.0, 1.0);
        if i == 0 {
            points[i].x = 0.0;
        } else if i == points.len() - 1 {
            points[i].x = points[i].x.max(points[i - 1].x);
        } else {
            points[i].x = x.max(points[i - 1].x).min(points[i + 1].x);
        }
        index
    }

    pub fn remove_curve_point(points: &mut Vec<CurveEditPoint>, index: i32) -> bool {
        if index <= 0 || index as usize >= points.len().saturating_sub(1) {
            return false;
        }
        points.remove(index as usize);
        true
    }

    pub fn curve_shape(points: &[CurveEditPoint], n: i32) -> Vec<f32> {
        let mut pts = Vec::with_capacity(points.len());
        let mut prev = 0.0;
        for p in points {
            pts.push(CurvePoint { dx: (p.x - prev).max(0.0), y: p.y, tension: p.tension, ty: p.ty });
            prev = p.x;
        }
        hlfx::maximus_curve_shape(&pts, n)
    }

    pub fn curve_level_text(v: f64) -> String {
        let level = (3.0f64.powf(2.0 * v.max(0.0)) - 1.0) * 0.5;
        if level <= 1e-6 {
            return "-inf dB".into();
        }
        let db = 20.0 * level.log10();
        format!("{:+.1} dB", if db.abs() < 0.05 { 0.0 } else { db })
    }

    pub fn selected_band(slot_state: &[u8]) -> i32 {
        let Some(blob) = unpack(slot_state) else { return 3 };
        if blob.state.len() < 0x1E4 {
            return 3;
        }
        let b = super::i32_at(&blob.state, 0x1E0);
        if (0..=3).contains(&b) { b } else { 3 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i32s(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn peq2_parse_and_params() {
        let mut d = vec![0u8; 0x12D];
        d[0..4].copy_from_slice(&3i32.to_le_bytes());
        d[4..8].copy_from_slice(&100i32.to_le_bytes()); // band 0 gain
        d[4 + 4 * 21..4 + 4 * 22].copy_from_slice(&4i32.to_le_bytes()); // band 0 type
        let s = peqfl::parse_peq2(&d).unwrap();
        assert_eq!(s.gain[0], 100);
        assert_eq!(s.kind[0], 4);
        assert_eq!(s.law, peqfl::Law::Peq2);
        let mut params = [0.0f32; 192];
        peqfl::to_params(&s, &mut params);
        assert_eq!(params[peqfl::LAW_PARAM], 0.5);
        assert!(params[peqfl::MASK_PARAM] > 0.99); // the default mask
    }

    #[test]
    fn peq1_parse_and_params() {
        let mut d = i32s(&[10, 20, 30, 0, 0, 0, 0, 100, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128]);
        assert_eq!(d.len(), 4 * 29);
        let s = peqfl::parse_peq1(&d).unwrap();
        assert_eq!(s.law, peqfl::Law::Peq1);
        assert_eq!(s.main, 128);
        let mut params = [0.0f32; 192];
        peqfl::to_params(&s, &mut params);
        assert_eq!(params[peqfl::LAW_PARAM], 1.0);
        assert_eq!(params[peqfl::V1_MAIN_PARAM], 0.5);
        d.truncate(4 * 28);
        assert!(peqfl::parse_peq1(&d).is_some());
        assert!(peqfl::parse_peq2(&d).is_none());
    }

    #[test]
    fn limiter_and_compressor_states() {
        let mut d = 6i32.to_le_bytes().to_vec();
        d.extend(i32s(&[1000; 18]));
        d.resize(0xA9, 0);
        d[0xA4..0xA8].copy_from_slice(&3i32.to_le_bytes());
        d[0xA8] = 1;
        let s = fldyn::parse_limiter(&d).unwrap();
        assert_eq!(s.version, 6);
        assert_eq!(s.sidechain, 3);
        assert!(!s.exact_ceiling); // version 6 does not read the option byte
        let mut params = [0.0f32; 192];
        fldyn::limiter_to_params(&s, &mut params);
        assert!(params[0] > 0.0);

        let mut c = 3i32.to_le_bytes().to_vec();
        c.extend(i32s(&[0, 10, 0, 150, 200, 0]));
        c.extend(1i32.to_le_bytes());
        c.extend(2i32.to_le_bytes());
        let s = fldyn::parse_compressor(&c).unwrap();
        assert!(s.lookahead);
        assert_eq!(s.sidechain, 2);
        fldyn::compressor_to_params(&s, &mut params);
        assert_eq!(params[0], 1.0); // raw 0 is the maximum of −600…0
    }

    #[test]
    fn wave_shaper_read_write_roundtrip() {
        let mut s = flshape::WaveShaperState { pre: 100, mix: 64, post: 96, oversampling: 2, hq: true, smooth: false, center: true, unipolar: true, ..Default::default() };
        s.points = vec![
            flshape::WsPoint { dt: 0.0, y: 0.0, tension: 0.0, mode: 0 },
            flshape::WsPoint { dt: 0.5, y: 0.7, tension: 0.2, mode: 1 },
            flshape::WsPoint { dt: 0.5, y: 1.0, tension: 0.0, mode: 0 },
        ];
        let bytes = flshape::write_wave_shaper(&s, &[]);
        let back = flshape::parse_wave_shaper(&bytes).unwrap();
        assert_eq!(back.pre, 100);
        assert_eq!(back.mix, 64);
        assert_eq!(back.post, 96);
        assert_eq!(back.oversampling, 2);
        assert!(back.hq && back.center && back.unipolar && !back.smooth);
        assert_eq!(back.points.len(), 3);
        assert!((back.points[1].y - 0.7).abs() < 1e-6);
        let mut params = [0.0f32; 8];
        flshape::wave_shaper_to_params(&back, &mut params);
        assert_eq!(params[7], 1.0);
    }

    #[test]
    fn soft_clipper_state() {
        let s = flshape::parse_soft_clipper(&i32s(&[64, 80])).unwrap();
        assert_eq!(s.threshold, 64);
        let mut p = [0.0f32; 2];
        flshape::soft_clipper_to_params(&s, &mut p);
        assert!((p[0] - 0.5).abs() < 0.01);
    }

    #[test]
    fn filter_states() {
        let fast = flfilter::parse_fast_lp(&i32s(&[1, 512, 256])).unwrap();
        assert_eq!(fast.cutoff, 512);
        assert!(flfilter::parse_fast_lp(&i32s(&[2, 0, 0])).is_none());

        let mut d = i32s(&[2, 700, 1024, 300, 500]);
        d.push(1);
        let free = flfilter::parse_free_filter(&d).unwrap();
        assert!(free.center);
        assert_eq!(free.kind, 700);

        // an old layout: type below 100 is converted
        let old = flfilter::parse_free_filter(&i32s(&[0, 20, 0, 0, 0])).unwrap();
        assert_eq!(old.kind, 100 + (((2.0 - 0.5) / 7.0 * 600.0) as f64).round_ties_even() as i32);

        let mut f = i32s(&[2, 1024, 205, 1024, 0, 512, 1]);
        f.push(1);
        let state = flfilter::parse_filter(&f).unwrap();
        assert!(state.center);
        let mut p = [0.0f32; 7];
        flfilter::filter_to_params(&state, &mut p);
        assert_eq!(p[5], 1.0);
        assert_eq!(p[6], 1.0);
    }

    #[test]
    fn basic_fx_states() {
        let pom = flbasic::parse_pan_o_matic(&i32s(&[128, 256, 1, 2, 64, 27500])).unwrap();
        assert_eq!(pom.pan, 128);
        let mut p = [0.0f32; 6];
        flbasic::pan_o_matic_to_params(&pom, &mut p);
        assert!((p[1] - 0.8).abs() < 1e-6);

        let send = flbasic::parse_send(&i32s(&[0, 256, 128, 3])).unwrap();
        assert_eq!(send.track, 3);
        flbasic::send_to_params(&send, &mut p);
        assert!(p[3] > 0.0);

        let od = flbasic::parse_blood_overdrive(&i32s(&[3, 5000, 0, 1, 0, 10000, 0])).unwrap();
        assert_eq!(od.raw[0], 5000);

        assert!(flbasic::parse_balance(&i32s(&[0, 256])).is_some());
    }

    #[test]
    fn send_span_helpers() {
        assert_eq!(flbasic::save_send_span(&[0.1]), flbasic::LEGACY_SEND_SPAN);
        assert_eq!(flbasic::save_send_span(&[1.0]), lynx_core::song::meter::MAX_MIXER_TRACKS as i32 - 1);
        assert_eq!(flbasic::rescale_send_track_value(0.5, 0), 0.5);
    }

    #[test]
    fn delay_states() {
        let mut d2 = i32s(&[0, 128, 128, 64, 144, 0, 0, 128]);
        d2.extend_from_slice(&[0; 4]);
        let s2 = fldelay::parse_delay2(&d2).unwrap();
        let mut p = [0.0f32; 26];
        fldelay::delay2_to_params(&s2, &mut p);
        assert!((p[4] - (144.0 - 1.0) / 767.0).abs() < 1e-6);

        let mut d3 = 1i32.to_le_bytes().to_vec();
        d3.extend(i32s(&fldelay::DELAY3_DEFAULT));
        let s3 = fldelay::parse_delay3(&d3).unwrap();
        fldelay::delay3_to_params(&s3, &mut p);
        assert_eq!(p[0], 1.0);
        let mut bad = d3.clone();
        bad[0] = 2;
        assert!(fldelay::parse_delay3(&bad).is_none());
    }

    #[test]
    fn frequency_splitter_state() {
        let mut d = vec![0u8; 0x48];
        d[0..4].copy_from_slice(&4i32.to_le_bytes());
        d[4..8].copy_from_slice(&10000i32.to_le_bytes());
        d[8..12].copy_from_slice(&20000i32.to_le_bytes());
        d[4 + 4 * 14..4 + 4 * 15].copy_from_slice(&3i32.to_le_bytes());
        let s = fsplit::parse_state(&d).unwrap();
        assert!(fsplit::bus_used(&s, 0));
        assert!(fsplit::bus_used(&s, 3));
        assert!(!fsplit::bus_used(&s, 4));
        let mut p = [0.0f32; fsplit::SLOT_PARAMS];
        fsplit::to_params(&s, &mut p, 3);
        assert_eq!(p[fsplit::OUTPUT_LOW], 1.0);
        assert_eq!(p[fsplit::OUTPUT_MID], 0.0);
        assert!((p[0] - 10000.0 / 65536.0).abs() < 1e-6);
        assert!(fsplit::parse_state(&[0u8; 0x48]).is_none() == false); // version 0 is read
        d[0] = 5;
        assert!(fsplit::parse_state(&d).is_none());
    }

    #[test]
    fn maximus_blob_roundtrip() {
        let blob = maximusfx::Blob { build: maximusfx::MaximusBuild::Soundgoodizer, mix: 512, state: vec![1, 2, 3] };
        let bytes = maximusfx::pack(&blob);
        assert_eq!(maximusfx::unpack(&bytes), Some(blob));
        assert!(maximusfx::unpack(b"nope").is_none());
        let mut bad = bytes.clone();
        bad[4] = 2;
        assert!(maximusfx::unpack(&bad).is_none());
    }
}

// ================================================================================================ Vocodex

pub mod vocodex {
    use super::*;

    pub const PARAM_COUNT: usize = 20;
    pub const LIVE_CONTROLS: usize = PARAM_COUNT;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Map {
        pub x: Vec<f64>,
        pub y: Vec<f64>,
        pub tension: Vec<f32>,
        pub mode: Vec<u8>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct State {
        pub version: i32,
        pub maps: [Map; 13],
        pub params: [i32; PARAM_COUNT],
        pub hold_mode: i32,
        pub order: i32,
        pub unison: i32,
        pub bands: i32,
        pub draft_field: i32,
        pub mod_in: i32,
        pub car_in: i32,
        pub lr_encoding: bool,
        pub min_times: bool,
        pub to_mod: bool,
        pub threaded: bool,
        pub subtractive_gate: bool,
        pub to_noise: bool,
        pub from_car: bool,
        pub from_consonants: bool,
        pub map_axis: [u8; 13],
        pub tone: String,
        pub notes: Vec<i32>,
        pub params_at: usize,
    }

    impl Default for State {
        fn default() -> Self {
            Self {
                version: 8,
                maps: std::array::from_fn(|_| Map::default()),
                params: [0; PARAM_COUNT],
                hold_mode: 0,
                order: 2,
                unison: 0,
                bands: 47,
                draft_field: 1,
                mod_in: 0,
                car_in: 0,
                lr_encoding: false,
                min_times: true,
                to_mod: false,
                threaded: true,
                subtractive_gate: true,
                to_noise: false,
                from_car: false,
                from_consonants: false,
                map_axis: [0; 13],
                tone: String::new(),
                notes: Vec::new(),
                params_at: 0,
            }
        }
    }

    impl State {
        pub fn draft(&self) -> bool {
            self.draft_field == 0
        }
        pub fn internal_carrier(&self) -> bool {
            self.car_in < 0 && !self.lr_encoding
        }
    }

    const MAX_ORDER: i32 = 4;

    pub fn parse_state(d: &[u8]) -> Option<State> {
        if d.len() < 4 {
            return None;
        }
        let mut s = State::default();
        let mut version = i32_at(d, 0) as u32;
        if version > 0xffff {
            version >>= 16;
        }
        if !(5..=8).contains(&version) {
            return None;
        }
        s.version = version as i32;
        let mut o = 4usize;
        for m in &mut s.maps {
            if o + 12 > d.len() {
                return None;
            }
            let n = i32_at(d, o + 8);
            if n < 0 || n > 4096 || o + 12 + 24 * n as usize + 20 > d.len() {
                return None;
            }
            o += 12;
            let mut x = 0.0;
            for _ in 0..n {
                x += f64_at(d, o);
                m.x.push(x);
                m.y.push(f64_at(d, o + 8));
                m.tension.push(f32_at(d, o + 16));
                m.mode.push(d[o + 20]);
                o += 24;
            }
            o += 20;
        }
        if o + 20 * 4 + 0x24 > d.len() {
            return None;
        }
        s.params_at = o;
        for p in &mut s.params {
            *p = i32_at(d, o);
            o += 4;
        }
        s.hold_mode = i32_at(d, o).clamp(0, 1);
        s.order = i32_at(d, o + 4).clamp(1, MAX_ORDER);
        s.unison = i32_at(d, o + 8).clamp(0, 4);
        s.bands = i32_at(d, o + 12).clamp(5, 100);
        s.draft_field = i32_at(d, o + 16);
        s.mod_in = i32_at(d, o + 20);
        s.car_in = i32_at(d, o + 24);
        s.lr_encoding = d[o + 28] != 0;
        s.min_times = d[o + 29] != 0;
        s.to_mod = d[o + 30] != 0;
        s.threaded = d[o + 31] != 0;
        s.subtractive_gate = d[o + 32] != 0;
        s.to_noise = d[o + 33] != 0;
        s.from_car = d[o + 34] != 0;
        s.from_consonants = d[o + 35] != 0;
        o += 0x24;
        if o + 13 <= d.len() {
            s.map_axis.copy_from_slice(&d[o..o + 13]);
            o += 13;
            if o < d.len() && o + 1 + d[o] as usize <= d.len() {
                let n = d[o] as usize;
                s.tone = String::from_utf8_lossy(&d[o + 1..o + 1 + n]).into_owned();
                o += 1 + n;
                if o + 4 <= d.len() {
                    let k = i32_at(d, o);
                    o += 4;
                    let mut i = 0;
                    while i < k && i < 128 && o + 4 <= d.len() {
                        s.notes.push(i32_at(d, o));
                        i += 1;
                        o += 4;
                    }
                }
            }
        }
        Some(s)
    }

    pub const RANGES: [(i32, i32); PARAM_COUNT] = [
        (0, 2000),
        (0, 1000),
        (0, 16000),
        (0, 65536),
        (0, 16000),
        (0, 65536),
        (0, 12800),
        (0, 65536),
        (0, 10000),
        (0, 10000),
        (0, 2000),
        (0, 10000),
        (0, 2000),
        (0, 1),
        (5, 1000),
        (0, 100),
        (0, 4000),
        (-1200, 1200),
        (0, 1000),
        (-256, 256),
    ];

    pub fn control_range(k: i32) -> (i32, i32) {
        if (0..PARAM_COUNT as i32).contains(&k) { RANGES[k as usize] } else { (0, 1) }
    }

    pub fn controls_to_params(state: &State, params: &mut [f32]) {
        for k in 0..PARAM_COUNT {
            let (lo, hi) = RANGES[k];
            params[k] = (((state.params[k] - lo) as f64) / ((hi - lo) as f64)).clamp(0.0, 1.0) as f32;
        }
        params[LIVE_CONTROLS] = 1.0;
    }
}

// ================================================================================================= Hardcore

pub mod hardcore {
    use super::*;

    pub const NUM_PARAMS: usize = 50;
    pub const NUM_BOXES: usize = 5;
    pub const PARAMS_PER_BOX: usize = 5;
    pub const NUM_CABINETS: i32 = 20;
    pub const NUM_PEDAL_TYPES: i32 = 11;
    pub const P_IN_LEVEL: usize = 0;
    pub const P_OUT_LEVEL: usize = 1;
    pub const P_EQ_ON: usize = 2;
    pub const P_EQ_BAND: usize = 3;
    pub const P_CABINET: usize = 11;
    pub const P_BOX_PARAM: usize = 13;
    pub const P_BOX_ON: usize = 39;
    pub const P_BOX_TYPE: usize = 45;

    #[derive(Clone, Debug, PartialEq)]
    pub struct State {
        pub values: [f32; NUM_PARAMS],
        pub preset_name: String,
    }
    impl Default for State {
        fn default() -> Self {
            Self { values: [0.0; NUM_PARAMS], preset_name: String::new() }
        }
    }

    pub fn parse(d: &[u8]) -> Option<State> {
        let mut o = 0usize;
        if d.len() >= 8 && &d[0..4] == b"SSLF" {
            o = 8;
        }
        if d.len() < o + 4 + 4 * NUM_PARAMS {
            return None;
        }
        if &d[o..o + 4] != b"1RCH" && &d[o..o + 4] != b"DRCH" {
            return None;
        }
        let mut s = State::default();
        for (k, v) in s.values.iter_mut().enumerate() {
            let f = f32_at(d, o + 4 + 4 * k);
            *v = if f.is_finite() { f } else { 0.0 };
        }
        let name_at = o + 4 + 4 * NUM_PARAMS;
        let mut i = name_at;
        while i < d.len() && i < name_at + 256 && d[i] != 0 {
            s.preset_name.push(d[i] as char);
            i += 1;
        }
        Some(s)
    }

    // the cabinet and the box types are read by truncation, as FL's plugin does
    pub fn to_slot(param: usize, raw: f32) -> f32 {
        if param == P_CABINET {
            return ((raw as i32) as f32 / NUM_CABINETS as f32).clamp(0.0, 1.0);
        }
        if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES).contains(&param) {
            return ((raw as i32) as f32 / NUM_PEDAL_TYPES as f32).clamp(0.0, 1.0);
        }
        raw.clamp(0.0, 1.0)
    }

    pub fn from_slot(param: usize, v01: f32) -> f32 {
        if param == P_CABINET {
            return (v01.clamp(0.0, 1.0) * NUM_CABINETS as f32).round() as i32 as f32;
        }
        if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES).contains(&param) {
            return (v01.clamp(0.0, 1.0) * NUM_PEDAL_TYPES as f32).round() as i32 as f32;
        }
        v01
    }

    pub fn to_params(s: &State, params: &mut [f32]) {
        for i in 0..NUM_PARAMS {
            params[i] = to_slot(i, s.values[i]);
        }
    }

    // The FL parameter's conversion as a plain fn pointer (the slot value for FL's normalized value).
    pub fn convert_for(param: usize) -> fn(f32) -> f32 {
        match param {
            P_CABINET => |v| to_slot(P_CABINET, v.clamp(0.0, 1.0)),
            p if p == P_BOX_TYPE => |v| to_slot(P_BOX_TYPE, v.clamp(0.0, 1.0)),
            p if p == P_BOX_TYPE + 1 => |v| to_slot(P_BOX_TYPE + 1, v.clamp(0.0, 1.0)),
            p if p == P_BOX_TYPE + 2 => |v| to_slot(P_BOX_TYPE + 2, v.clamp(0.0, 1.0)),
            p if p == P_BOX_TYPE + 3 => |v| to_slot(P_BOX_TYPE + 3, v.clamp(0.0, 1.0)),
            p if p == P_BOX_TYPE + 4 => |v| to_slot(P_BOX_TYPE + 4, v.clamp(0.0, 1.0)),
            _ => |v| v.clamp(0.0, 1.0),
        }
    }

    pub fn pedal_name(kind: i32) -> &'static str {
        const NAMES: [&str; 12] = [
            "Empty", "Distortion", "Chorus", "Flanger", "Phaser", "Reverb", "Delay", "Noise Gate", "Equalizer", "Compressor", "Modulator", "Tubedrive",
        ];
        if (0..=11).contains(&kind) { NAMES[kind as usize] } else { "Empty" }
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

    #[test]
    fn vocodex_state() {
        let mut d = 8i32.to_le_bytes().to_vec();
        for _ in 0..13 {
            let mut header = [0u8; 12];
            header[8..12].copy_from_slice(&1i32.to_le_bytes());
            d.extend_from_slice(&header);
            d.extend_from_slice(&0.25f64.to_le_bytes());
            d.extend_from_slice(&0.5f64.to_le_bytes());
            d.extend_from_slice(&0.0f32.to_le_bytes());
            d.push(0); // mode, then the record's 3 padding bytes
            d.extend_from_slice(&[0u8; 23]);
        }
        d.extend(std::iter::repeat(0i32).take(20).flat_map(|v| v.to_le_bytes()));
        d.extend(std::iter::repeat(0i32).take(9).flat_map(|v| v.to_le_bytes()));
        let s = vocodex::parse_state(&d).unwrap();
        assert_eq!(s.version, 8);
        assert_eq!(s.maps[0].x, vec![0.25]);
        assert_eq!(s.maps[0].y, vec![0.5]);
        let mut p = [0.0f32; 192];
        vocodex::controls_to_params(&s, &mut p);
        assert_eq!(p[vocodex::LIVE_CONTROLS], 1.0);
        let mut bad = d.clone();
        bad[0] = 4;
        assert!(vocodex::parse_state(&bad).is_none());
    }

    #[test]
    fn hardcore_state() {
        let mut d = b"SSLF".to_vec();
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(b"1RCH");
        let mut values = [0.5f32; hardcore::NUM_PARAMS];
        values[hardcore::P_CABINET] = 3.7;
        values[hardcore::P_BOX_TYPE] = 4.9;
        for v in values {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(b"Preset\0");
        let s = hardcore::parse(&d).unwrap();
        assert_eq!(s.preset_name, "Preset");
        assert_eq!(s.values[hardcore::P_CABINET], 3.7);
        let mut p = [0.0f32; 192];
        hardcore::to_params(&s, &mut p);
        assert!((p[hardcore::P_CABINET] - 3.0 / 20.0).abs() < 1e-6); // truncated
        assert!((p[hardcore::P_BOX_TYPE] - 4.0 / 11.0).abs() < 1e-6);
        assert_eq!(hardcore::from_slot(hardcore::P_CABINET, 0.5), 10.0);
        assert_eq!(hardcore::pedal_name(1), "Distortion");
        assert!(hardcore::parse(&[]).is_none());
        assert!(hardcore::parse(b"SSLF\0\0\0\0nope").is_none());
    }
}

// ============================================================================================ Stereo effects

pub mod stereofx {
    use super::*;

    fn to_unit(raw: i32, lo: i32, hi: i32) -> f32 {
        (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StereoShaperState {
        pub right_to_left: i32,
        pub left: i32,
        pub right: i32,
        pub left_to_right: i32,
        pub delay: i32,
        pub phase: i32,
        pub send: i32,
        pub post: i32,
    }
    impl Default for StereoShaperState {
        fn default() -> Self {
            Self { right_to_left: 0, left: 12800, right: 12800, left_to_right: 0, delay: 0, phase: 0, send: 0, post: 0 }
        }
    }

    pub fn parse_stereo_shaper(d: &[u8]) -> Option<StereoShaperState> {
        if d.len() < 36 {
            return None;
        }
        let v = |i: usize| i32_at(d, 4 + 4 * i);
        Some(StereoShaperState {
            right_to_left: v(0),
            left: v(1),
            right: v(2),
            left_to_right: v(3),
            delay: v(4),
            phase: v(5),
            send: v(6),
            post: v(7),
        })
    }

    pub fn stereo_shaper_to_params(s: &StereoShaperState, p: &mut [f32]) {
        p[0] = to_unit(s.right_to_left, -25600, 25600);
        p[1] = to_unit(s.left, -25600, 25600);
        p[2] = to_unit(s.right, -25600, 25600);
        p[3] = to_unit(s.left_to_right, -25600, 25600);
        p[4] = to_unit(s.delay, -4096, 4096);
        p[5] = to_unit(s.phase, -4096, 4096);
        p[6] = if s.post > 0 { 1.0 } else { 0.0 };
        p[7] = 0.0;
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StereoEnhancerState {
        pub pan: i32,
        pub volume: i32,
        pub separation: i32,
        pub delay: i32,
        pub post: i32,
        pub invert: i32,
    }
    impl Default for StereoEnhancerState {
        fn default() -> Self {
            Self { pan: 0, volume: 256, separation: 0, delay: 0, post: 1, invert: 0 }
        }
    }

    pub fn parse_stereo_enhancer(d: &[u8]) -> Option<StereoEnhancerState> {
        if d.len() < 24 {
            return None;
        }
        let v = |i: usize| i32_at(d, 4 * i);
        Some(StereoEnhancerState { pan: v(0), volume: v(1), separation: v(2), delay: v(3), post: v(4), invert: v(5) })
    }

    pub fn stereo_enhancer_to_params(s: &StereoEnhancerState, p: &mut [f32]) {
        p[0] = to_unit(s.pan, -128, 128);
        p[1] = to_unit(s.volume, 0, 320);
        p[2] = to_unit(s.separation, -96, 96);
        p[3] = to_unit(s.delay, -512, 512);
        p[4] = if s.post > 0 { 1.0 } else { 0.0 };
        p[5] = to_unit(s.invert, 0, 2);
    }

    pub fn stereo_enhancer_from_params(p: &[f32]) -> StereoEnhancerState {
        StereoEnhancerState {
            pan: raw_from(p.first().copied().unwrap_or(0.0), -128, 128),
            volume: raw_from(p.get(1).copied().unwrap_or(0.0), 0, 320),
            separation: raw_from(p.get(2).copied().unwrap_or(0.0), -96, 96),
            delay: raw_from(p.get(3).copied().unwrap_or(0.0), -512, 512),
            post: if p.get(4).copied().unwrap_or(0.0) >= 0.5 { 1 } else { 0 },
            invert: raw_from(p.get(5).copied().unwrap_or(0.0), 0, 2),
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TransientProcessorState {
        pub attack: i32,
        pub drive: i32,
        pub release: i32,
        pub gain: i32,
        pub attack_shape: i32,
        pub release_shape: i32,
        pub split: i32,
        pub balance: i32,
        pub on: i32,
    }
    impl Default for TransientProcessorState {
        fn default() -> Self {
            Self { attack: 80, drive: 0, release: 80, gain: 80, attack_shape: 1, release_shape: 1, split: 80, balance: 80, on: 1 }
        }
    }

    pub fn parse_transient_processor(d: &[u8]) -> Option<TransientProcessorState> {
        if d.len() < 40 || i32_at(d, 0) >= 2 {
            return None;
        }
        let v = |i: usize| i32_at(d, 4 + 4 * i);
        Some(TransientProcessorState {
            attack: v(0),
            drive: v(1),
            release: v(2),
            gain: v(3),
            attack_shape: v(4),
            release_shape: v(5),
            split: v(6),
            balance: v(7),
            on: v(8),
        })
    }

    pub const TP_MAX: [i32; 9] = [160, 160, 160, 160, 2, 2, 160, 160, 1];

    pub fn transient_processor_to_params(s: &TransientProcessorState, p: &mut [f32]) {
        let raw = [s.attack, s.drive, s.release, s.gain, s.attack_shape, s.release_shape, s.split, s.balance, s.on];
        for i in 0..9 {
            p[i] = to_unit(raw[i], 0, TP_MAX[i]);
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SpreaderState {
        pub width: i32,
        pub separation: i32,
        pub low_bypass: i32,
        pub mono_bass: i32,
        pub enable: i32,
    }
    impl Default for SpreaderState {
        fn default() -> Self {
            Self { width: 5000, separation: 0, low_bypass: 10990, mono_bass: 0, enable: 1 }
        }
    }

    pub fn parse_spreader(d: &[u8]) -> Option<SpreaderState> {
        if d.len() < 24 {
            return None;
        }
        let version = i32_at(d, 0) as u32;
        if version != 0x10002 && version != 0x10003 {
            return None;
        }
        let v = |i: usize| i32_at(d, 4 + 4 * i);
        Some(SpreaderState { width: v(0), separation: v(1), low_bypass: v(2), mono_bass: v(3), enable: v(4) })
    }

    pub const SP_LO: [i32; 5] = [0, -10000, 1000, 0, 0];
    pub const SP_HI: [i32; 5] = [10000, 10000, 1000000, 1, 1];

    pub fn spreader_to_params(s: &SpreaderState, p: &mut [f32]) {
        let raw = [s.width, s.separation, s.low_bypass, s.mono_bass, s.enable];
        for i in 0..5 {
            p[i] = to_unit(raw[i], SP_LO[i], SP_HI[i]);
        }
    }
}

pub mod flmb {
    use super::*;

    pub const CONTROLS: usize = 28;
    pub const PARAMS: usize = CONTROLS;
    pub const LINEAR_PHASE_LATENCY: usize = 52;

    pub const CONTROL_MIN: [i32; CONTROLS] = [
        0, 0, 0, 0, 20, 0, 0, 0, 1, 100, 0, 0, 20, 20,
        0, 0, 0, 1, 100, 0, 0, 20, 0, 0, 0, 1, 100, 0,
    ];
    pub const CONTROL_MAX: [i32; CONTROLS] = [
        65536, 1, 1, 2, 20000, 65536, 65536, 65536, 1000, 10000, 65536, 2, 20000, 20000,
        65536, 65536, 65536, 1000, 10000, 65536, 2, 20000, 65536, 65536, 65536, 1000, 10000, 65536,
    ];
    pub const CONTROL_DEFAULT: [i32; CONTROLS] = [
        32768, 0, 0, 0, 17000, 21845, 45875, 32768, 100, 1000, 52429,
        0, 17000, 6500, 21845, 48875, 32768, 100, 1000, 52429,
        0, 6500, 21845, 45875, 32768, 100, 1000, 52429,
    ];

    #[derive(Clone, Debug, PartialEq)]
    pub struct State {
        pub version: i32,
        pub c: [i32; CONTROLS],
    }
    impl Default for State {
        fn default() -> Self { Self { version: 0, c: CONTROL_DEFAULT } }
    }

    pub fn parse(d: &[u8]) -> Option<State> {
        if d.len() < 4 + CONTROLS * 4 {
            return None;
        }
        let mut s = State { version: i32_at(d, 0), ..Default::default() };
        if s.version > 0 {
            return None;
        }
        for i in 0..CONTROLS {
            s.c[i] = i32_at(d, 4 + 4 * i).clamp(CONTROL_MIN[i], CONTROL_MAX[i]);
        }
        Some(s)
    }

    pub fn normalised_value(r: i32, min: i32, max: i32) -> f32 {
        if max > min { (r.clamp(min, max) - min) as f32 / (max - min) as f32 } else { 0.0 }
    }

    pub fn raw_value(v: f32, min: i32, max: i32) -> i32 {
        min + (v.clamp(0.0, 1.0) as f64 * (max - min) as f64).round() as i32
    }

    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..CONTROLS {
            p[i] = normalised_value(s.c[i], CONTROL_MIN[i], CONTROL_MAX[i]);
        }
    }

    pub fn param_name(i: usize) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Output gain", "Limiter", "Linear phase",
            "High mode", "High crossover", "High gain", "High threshold", "High ratio",
            "High attack", "High release", "High knee",
            "Mid mode", "Mid upper crossover", "Mid lower crossover", "Mid gain",
            "Mid threshold", "Mid ratio", "Mid attack", "Mid release", "Mid knee",
            "Low mode", "Low crossover", "Low gain", "Low threshold", "Low ratio",
            "Low attack", "Low release", "Low knee",
        ];
        NAMES.get(i).copied().unwrap_or("")
    }

    pub fn param_text(i: usize, value: f32) -> String {
        if i >= PARAMS {
            return String::new();
        }
        let r = raw_value(value, CONTROL_MIN[i], CONTROL_MAX[i]);
        let v = (r - CONTROL_MIN[i]) as f64 / (CONTROL_MAX[i] - CONTROL_MIN[i]) as f64;
        let db = |g: f64| -> String {
            if g <= 0.0 { "-inf dB".to_string() } else { format!("{:+.1} dB", 20.0 * g.log10()) }
        };
        match i {
            0 => db(4.0f64.powf(v) - 1.0),
            1 | 2 => if r != 0 { "on".to_string() } else { "off".to_string() },
            3 | 11 | 20 => match r { 0 => "compress".to_string(), 1 => "off".to_string(), _ => "bypass".to_string() },
            4 | 12 | 13 | 21 => format!("{:.0} Hz", 19981.0f64.powf(v.sqrt()) + 19.0),
            5 | 14 | 22 => db(8.0f64.powf(v) - 1.0),
            6 | 15 | 23 => format!("{:.1} dB", 60.0 * v - 60.0),
            7 | 16 | 24 => format!("{:.0}%", 100.0 * v),
            8 | 17 | 25 => format!("{:.1} ms", 1000.0 * (v * 0.1 + 5.882352941176471e-05)),
            9 | 18 | 26 => format!("{:.0} ms", 1000.0 * (v * 0.99 + 0.01)),
            10 | 19 | 27 => format!("{:.0}%", 100.0 * v),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests3 {
    use super::*;

    #[test]
    fn stereo_fx_states() {
        let mut d = vec![0u8; 36];
        d[4..8].copy_from_slice(&6400i32.to_le_bytes());
        let sh = stereofx::parse_stereo_shaper(&d).unwrap();
        assert_eq!(sh.right_to_left, 6400);
        let mut p = [0.0f32; 9];
        stereofx::stereo_shaper_to_params(&sh, &mut p);
        assert!((p[0] - 0.625).abs() < 1e-6);

        let mut e = vec![0u8; 24];
        e[8..12].copy_from_slice(&64i32.to_le_bytes());
        let en = stereofx::parse_stereo_enhancer(&e).unwrap();
        assert_eq!(en.separation, 64);
        stereofx::stereo_enhancer_to_params(&en, &mut p);
        assert!((p[2] - (64.0 + 96.0) / 192.0).abs() < 1e-6);

        let mut t = 1i32.to_le_bytes().to_vec();
        t.extend(std::iter::repeat(10i32).take(9).flat_map(|v| v.to_le_bytes()));
        let tp = stereofx::parse_transient_processor(&t).unwrap();
        stereofx::transient_processor_to_params(&tp, &mut p);
        assert!((p[0] - 10.0 / 160.0).abs() < 1e-6);
        assert!(stereofx::parse_transient_processor(&[2, 0, 0, 0]).is_none());

        let mut s = 0x10002i32.to_le_bytes().to_vec();
        s.extend(std::iter::repeat(100i32).take(5).flat_map(|v| v.to_le_bytes()));
        let sp = stereofx::parse_spreader(&s).unwrap();
        assert_eq!(sp.width, 100);
        stereofx::spreader_to_params(&sp, &mut p);
        assert!((p[0] - 0.01).abs() < 1e-6);
        s[0] = 1;
        assert!(stereofx::parse_spreader(&s).is_none());
    }
}
