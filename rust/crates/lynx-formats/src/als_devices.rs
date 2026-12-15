//! Port of the pure conversion laws of src/core/AlsDevices.{h,cpp} and AlsDevicesLot2.cpp (rounds
//! 190bq/190cf): the Live-device -> LYNX parameter laws that need no DSP engine and no Song model.
//!
//! Boundary: the device translators themselves (`eqEightToFacet`, `compressorToCrest`,
//! `utilityToUtility`, `reverbToAtrium`, the lot-2 `*To*` functions, ...) write into `EffectSlot`
//! (lynx-core's model, which depends on this crate, so it cannot be depended on back). What is ported
//! here is every scalar law they are built from -- including the XML readers `readUtility` /
//! `sideInputOf` and the slot-free Utility plan -- with the C++ tests' measured values as the oracle.
//! Lot 3 (Drum Buss, Peak/Auto Filter modulation, Drift pitch) and the lot-4 pure laws (Hybrid
//! pre-delay/EQ slope/Halo size, Roar shapers/drives, Auto Filter type plan) are ported below;
//! the rack translators that write them into Song slots stay with the Song-facing port.

const ROOT2: f64 = 1.4142135623730951;
const PI: f64 = std::f64::consts::PI;

pub fn unit(v: f64) -> f32 {
    v.clamp(0.0, 1.0) as f32
}
pub fn lin_value(v: f64, lo: f64, hi: f64) -> f32 {
    unit((v - lo) / (hi - lo))
}
pub fn log_value(v: f64, lo: f64, hi: f64) -> f32 {
    unit((v.clamp(lo, hi) / lo).ln() / (hi / lo).ln())
}
pub fn choice_value(index: i32, count: i32) -> f32 {
    if count > 1 {
        index.clamp(0, count - 1) as f32 / (count - 1) as f32
    } else {
        0.0
    }
}

/// 20*log10; -200 dB at or below 0.
pub fn db_of_gain(linear: f64) -> f64 {
    if linear > 0.0 {
        (20.0 * linear.log10()).max(-200.0)
    } else {
        -200.0
    }
}
pub fn gain_of_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

// ---- EQ Eight -> Facet EQ -----------------------------------------------------------------------------------------
/// The band's filter type, in the order Live stores it [DATA: Mode 0..7].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eq8Mode {
    LowCut48,
    LowCut12,
    LowShelf,
    Bell,
    Notch,
    HighShelf,
    HighCut12,
    HighCut48,
}
impl Eq8Mode {
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => Self::LowCut48,
            1 => Self::LowCut12,
            2 => Self::LowShelf,
            3 => Self::Bell,
            4 => Self::Notch,
            5 => Self::HighShelf,
            6 => Self::HighCut12,
            _ => Self::HighCut48,
        }
    }
}

/// 1 + 0.2632*ln(Q / 0.7071), at least 0.05.
pub fn eq8_cut_section_scale(live_q: f64) -> f64 {
    (1.0 + 0.2632 * (live_q.max(1.0e-3) / 0.7071).ln()).max(0.05)
}

/// ln Qs = -0.000248 L^5 + 0.002322 L^4 - 0.004732 L^3 - 0.036516 L^2 + 0.410151 L - 0.200340, L = ln Q
/// (Q held to Live's 0.1..18): 0.1 -> 0.301, 0.71 -> 0.708, 2 -> 1.068, 10 -> 1.720, 18 -> 1.969.
pub fn eq8_shelf_cookbook_q(live_q: f64) -> f64 {
    let l = live_q.clamp(0.1, 18.0).ln();
    (((((-0.000248 * l + 0.002322) * l - 0.004732) * l - 0.036516) * l + 0.410151) * l - 0.200340).exp()
}

/// Adaptive Q: Q x factor^(|gain| - 6), the factor clamped to 1..4, |gain| to 60.
pub fn eq8_adaptive_q(q: f64, gain_db: f64, factor: f64) -> f64 {
    q * factor.clamp(1.0, 4.0).powf(gain_db.abs().min(60.0) - 6.0)
}

fn facet_q_unclamped(mode: Eq8Mode, live_q: f64, adaptive: f64) -> f64 {
    let q = live_q.max(1.0e-3);
    match mode {
        Eq8Mode::Bell => ROOT2 * q * adaptive,
        Eq8Mode::Notch | Eq8Mode::LowCut12 | Eq8Mode::HighCut12 => ROOT2 * q,
        // Facet's shelf is the cookbook shelf with Qs = 0.7071*Qfacet^0.4697
        Eq8Mode::LowShelf | Eq8Mode::HighShelf => (eq8_shelf_cookbook_q(q) * adaptive / 0.5f64.sqrt()).powf(1.0 / 0.4697),
        // with Facet's cut law "all sections" its Q is the scale of the Butterworth section Qs
        Eq8Mode::LowCut48 | Eq8Mode::HighCut48 => eq8_cut_section_scale(q),
    }
}

/// Facet EQ's Q for a Live Q, per filter family, clamped to Facet's 0.025..40.
pub fn facet_q(mode: Eq8Mode, live_q: f64, adaptive: f64) -> f64 {
    facet_q_unclamped(mode, live_q, adaptive).clamp(0.025, 40.0)
}

// ---- Compressor / Glue --------------------------------------------------------------------------------------------
/// Glue's stepped controls [DOC]: attack 0.01 / 0.1 / 0.3 / 1 / 3 / 10 / 30 ms.
pub fn glue_attack_ms(index: i32) -> f64 {
    [0.01, 0.1, 0.3, 1.0, 3.0, 10.0, 30.0][index.clamp(0, 6) as usize]
}
/// Release 0.1 / 0.2 / 0.4 / 0.6 / 0.8 / 1.2 s and Auto (0 at index 6).
pub fn glue_release_ms(index: i32) -> f64 {
    [100.0, 200.0, 400.0, 600.0, 800.0, 1200.0, 0.0][index.clamp(0, 6) as usize]
}
pub fn glue_ratio(index: i32) -> f64 {
    [2.0, 4.0, 10.0][index.clamp(0, 2) as usize]
}
/// Compressor's look-ahead choices [DOC]: 0, 1, 10 ms.
pub fn compressor_lookahead_ms(index: i32) -> f64 {
    [0.0, 1.0, 10.0][index.clamp(0, 2) as usize]
}
/// Glue's Range [DATA: 0..70 dB] as Crest's range (0..60 dB): up to 40 the gain reduction stops hard at
/// 1.1727*Range - 2.197 dB; from 50 up, Crest's 60 dB [MEASURED 190cz].
pub fn glue_range_db(live_range: f64) -> f64 {
    if live_range >= 50.0 {
        return 60.0;
    }
    (1.1727 * live_range - 2.197).clamp(0.0, 60.0)
}

// ---- Utility --------------------------------------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveUtility {
    pub gain: f64, // linear; 0 = -inf dB [DATA: 0..56.23 = +35 dB]
    pub mute: bool,
    pub phase_l: bool,
    pub phase_r: bool,
    pub mono: bool,
    pub bass_mono: bool,
    pub dc_filter: bool,
    pub channel_mode: i32, // 0 Left, 1 Stereo, 2 Right, 3 Swap
    pub width: f64,        // 0..4 (0..400 %)
    pub mid_side_on: bool, // the Width control shows Mid/Side balance instead
    pub mid_side: f64,     // 0 mid only .. 1 neutral .. 2 side only
    pub balance: f64,      // -1..1
}
impl Default for LiveUtility {
    fn default() -> Self {
        Self {
            gain: 1.0,
            mute: false,
            phase_l: false,
            phase_r: false,
            mono: false,
            bass_mono: false,
            dc_filter: false,
            channel_mode: 1,
            width: 1.0,
            mid_side_on: false,
            mid_side: 1.0,
            balance: 0.0,
        }
    }
}

/// out L = ll*L + rl*R, out R = lr*L + rr*R (before gain; the balance included).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StereoMatrix {
    pub ll: f64,
    pub rl: f64,
    pub lr: f64,
    pub rr: f64,
}

/// Live's balance (-1..1) as left / right gains: sqrt(2)*cos((b+1)*pi/4), sqrt(2)*sin((b+1)*pi/4) —
/// constant power with a boost (+0.5 -> L x 0.541, R x 1.307; measured in Live 12.4).
pub fn utility_balance_gains(balance: f64) -> (f64, f64) {
    let t = (balance.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    (ROOT2 * t.cos(), ROOT2 * t.sin())
}

/// Phase switches, then channel mode, then Mono, Width or the mid/side balance (M = (L + R) / 2,
/// S = (L - R) / 2; out = M +/- width*S; mid/side balance m: M*min(1, 2-m) +/- S*min(1, m)), then the
/// balance gains on the outputs. All measured (rounds 190cw/190cz).
pub fn utility_matrix(u: &LiveUtility) -> StereoMatrix {
    let sl = if u.phase_l { -1.0 } else { 1.0 };
    let sr = if u.phase_r { -1.0 } else { 1.0 };
    // the input stage: (l1, r1) in terms of (L, R)
    let mut a = [[sl, 0.0], [0.0, sr]];
    if u.channel_mode == 0 {
        a[1] = [sl, 0.0];
    } else if u.channel_mode == 2 {
        a[0] = [0.0, sr];
    } else if u.channel_mode == 3 {
        a = [[0.0, sr], [sl, 0.0]];
    }
    let (mut gm, mut gs) = (1.0, if u.mid_side_on { 1.0 } else { u.width.clamp(0.0, 4.0) });
    if u.mid_side_on {
        let b = u.mid_side.clamp(0.0, 2.0);
        gm = (2.0 - b).min(1.0);
        gs = b.min(1.0);
    }
    if u.mono {
        gs = 0.0;
    }
    let w = [[0.5 * (gm + gs), 0.5 * (gm - gs)], [0.5 * (gm - gs), 0.5 * (gm + gs)]];
    let mut m = StereoMatrix {
        ll: w[0][0] * a[0][0] + w[0][1] * a[1][0],
        rl: w[0][0] * a[0][1] + w[0][1] * a[1][1],
        lr: w[1][0] * a[0][0] + w[1][1] * a[1][0],
        rr: w[1][0] * a[0][1] + w[1][1] * a[1][1],
    };
    // the balance, last: constant power with a boost
    let (gl, gr) = utility_balance_gains(u.balance);
    m.ll *= gl;
    m.rl *= gl;
    m.lr *= gr;
    m.rr *= gr;
    m
}

/// True when LYNX's Utility does exactly what these settings say: plain gain within +/-24 dB or mute,
/// matrix fits +/-2 coefficients, no Bass Mono / DC filter.
pub fn utility_is_exact(u: &LiveUtility) -> bool {
    let db = db_of_gain(u.gain);
    let gain_ok = u.mute || u.gain <= 0.0 || (db > -24.0 && db <= 24.0);
    let m = utility_matrix(u);
    let fits = m.ll.abs() <= 2.0 && m.rl.abs() <= 2.0 && m.lr.abs() <= 2.0 && m.rr.abs() <= 2.0;
    gain_ok && fits && !u.bass_mono && !u.dc_filter
}

// ---- Reverb -> Atrium ---------------------------------------------------------------------------------------------
/// Live's room size (0.22..500, 100 by default) on Atrium's Late size (0..1, 0.5 by default): log on each side.
pub fn atrium_size_of(live_room_size: f64) -> f32 {
    let s = live_room_size.clamp(0.222, 500.0);
    unit(if s <= 100.0 {
        0.5 * (s / 0.222).ln() / (100.0f64 / 0.222).ln()
    } else {
        0.5 + 0.5 * (s / 100.0).ln() / 5.0f64.ln()
    })
}
/// Reflect and Diffuse levels (linear gains) as Atrium's Early/late (equal power: 0 early only .. 1 late only).
pub fn atrium_early_late_of(reflect: f64, diffuse: f64) -> f32 {
    if reflect <= 0.0 && diffuse <= 0.0 {
        return 0.5;
    }
    unit(diffuse.max(0.0).atan2(reflect.max(0.0)) / (0.5 * PI))
}
/// The input filter as edges: centre * 2^(-/+ 0.5 * width).
pub fn reverb_input_low_hz(centre_hz: f64, width_oct: f64) -> f64 {
    centre_hz * 2f64.powf(-0.5 * width_oct)
}
pub fn reverb_input_high_hz(centre_hz: f64, width_oct: f64) -> f64 {
    centre_hz * 2f64.powf(0.5 * width_oct)
}
/// Live's Decay (s) as Atrium's: 0.94 x.
pub fn reverb_atrium_decay_sec(live_decay_sec: f64) -> f64 {
    0.94 * live_decay_sec
}
/// Live's high shelf in the loop (gain g, on) as Atrium's High mult: 1 / (1 + 0.08 * L * Decay),
/// L = -20*log10 g dB lost per pass [MEASURED at g 0.7; the law in g assumed].
pub fn reverb_atrium_high_mult(shelf_hi_gain: f64, live_decay_sec: f64) -> f64 {
    let loss_db = -20.0 * shelf_hi_gain.clamp(0.01, 1.0).log10();
    (1.0 / (1.0 + 0.08 * loss_db * live_decay_sec.max(0.0))).clamp(0.1, 1.0)
}
/// Simpler's voice-count choices.
pub fn simpler_voices(index: i32) -> i32 {
    [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 32][index.clamp(0, 14) as usize]
}

// ---- lot 2 shared laws --------------------------------------------------------------------------------------------
/// A cutoff stored as a pitch [DATA: the older Auto Filter, 20..135] in Hz: 440 * 2^((n-69)/12).
pub fn hz_of_live_note(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}
/// The synced LFO rates of Auto Filter / Auto Pan (`BeatRate` 0..21) in quarter notes [DOC list]:
/// 1/64, 1/48, ..., 8 bars.
pub fn live_beat_rate_beats(index: i32) -> f64 {
    const BARS: [f64; 22] = [
        1.0 / 64.0, 1.0 / 48.0, 1.0 / 32.0, 1.0 / 24.0, 1.0 / 16.0, 1.0 / 12.0, 1.0 / 8.0, 1.0 / 6.0, 3.0 / 16.0, 1.0 / 4.0, 5.0 / 16.0, 1.0 / 3.0,
        3.0 / 8.0, 1.0 / 2.0, 3.0 / 4.0, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0,
    ];
    4.0 * BARS[index.clamp(0, 21) as usize]
}
/// Delay's synced time buttons (`SyncedSixteenth` 0..7) in sixteenths [DOC]: 1, 2, 3, 4, 5, 6, 8, 16.
pub fn delay_sixteenths(index: i32) -> i32 {
    [1, 2, 3, 4, 5, 6, 8, 16][index.clamp(0, 7) as usize]
}
/// Echoform's note length in quarter notes (EchoSuite.cpp `noteBeats`): 2^(index-4), dotted x1.5, triplet x2/3.
pub fn echoform_note_beats(index: i32, kind: i32) -> f64 {
    let beats = 2f64.powf(index.clamp(0, 9) as f64 - 4.0);
    if kind == 2 {
        beats * 1.5
    } else if kind == 3 {
        beats * 2.0 / 3.0
    } else {
        beats
    }
}
/// Echoform's note sync for a length in quarter notes: {kind (1 straight, 2 dotted, 3 triplet), note
/// index 0..9}; None when no note value has that length.
pub fn echoform_note_of(beats: f64) -> Option<(i32, i32)> {
    for kind in 1..=3 {
        for index in 0..10 {
            if (echoform_note_beats(index, kind) - beats).abs() < 1.0e-6 * beats.max(1.0) {
                return Some((kind, index));
            }
        }
    }
    None
}
/// 0 ms, 1 note, 2 dotted, 3 triplet.
pub fn echoform_sync_value(kind: i32) -> f32 {
    (kind.clamp(0, 3) + 1) as f32 / 4.0
}
/// 0..9.
pub fn echoform_note_value(index: i32) -> f32 {
    (index.clamp(0, 9) as f32 + 0.5) / 10.0
}
/// Dry/Wet -> Echoform's equal-power Mix. Equal-loudness: the same number. Linear: the mix with the same
/// wet:dry ratio, (2/pi)*atan(x/(1-x)).
pub fn echoform_mix_of(dry_wet: f64, equal_loudness: bool) -> f32 {
    let x = dry_wet.clamp(0.0, 1.0);
    if equal_loudness || x <= 0.0 || x >= 1.0 {
        return x as f32;
    }
    unit(2.0 / PI * (x / (1.0 - x)).atan())
}
/// Echoform's modulation rate law (lot 2): 0.01 + 9.99 v^2.3277 Hz, inverted.
pub fn mod_rate_value(hz: f64) -> f32 {
    unit(((hz - 0.01) / 9.99).clamp(0.0, 1.0).powf(1.0 / 2.3277))
}

/// Auto Filter's resonance r as the cookbook Q's inner x: the older device x = min(r, 0.9); the new one's
/// x from its measured table (r over 1 acts as 1).
pub fn auto_filter_x(resonance: f64, legacy: bool) -> f64 {
    if legacy {
        return resonance.clamp(0.0, 0.9);
    }
    const R: [f64; 27] = [
        0.0, 0.05, 0.1, 0.125, 0.2, 0.25, 0.3, 0.375, 0.4, 0.5, 0.6, 0.625, 0.7, 0.75, 0.8, 0.85, 0.875, 0.9, 0.91, 0.92, 0.93, 0.95, 0.96, 0.97, 0.98,
        0.99, 1.0,
    ];
    const X: [f64; 27] = [
        0.0, 0.04993, 0.09987, 0.12484, 0.19968, 0.24956, 0.29943, 0.37420, 0.39913, 0.49875, 0.59833, 0.62321, 0.69784, 0.74757, 0.79729, 0.84699,
        0.87184, 0.89668, 0.90165, 0.90662, 0.91158, 0.92152, 0.92649, 0.93145, 0.93642, 0.94139, 0.94635,
    ];
    let v = resonance.clamp(0.0, 1.0);
    let mut k = 1usize;
    while k + 1 < R.len() && R[k] < v {
        k += 1;
    }
    X[k - 1] + (X[k] - X[k - 1]) * (v - R[k - 1]) / (R[k] - R[k - 1])
}
/// Q = 0.5 + 2x / (1 - x) of the 12 dB stage [MEASURED 190cz].
pub fn filter_q_of_resonance(resonance: f64, legacy: bool) -> f64 {
    let x = auto_filter_x(resonance, legacy);
    0.5 + 2.0 * x / (1.0 - x)
}
/// The Filter's second stage Q (Effects.cpp `filterSecondStageQ`, used by the 24 dB/oct law):
/// x = clamp((q - 0.5) / (q + 1.5), 0, 0.999); 0.5 + x / (1 + x).
pub fn filter_second_stage_q(q: f64) -> f64 {
    let x = ((q - 0.5) / (q + 1.5)).clamp(0.0, 0.999);
    0.5 + x / (1.0 + x)
}
// LYNX's basic effects' inverse laws, each pinned by a test against the shown text in C++.
pub fn filter_type_value(ty: i32) -> f32 {
    (ty.clamp(0, 2) as f32 + 0.5) / 3.0
}
pub fn filter_cutoff_value(hz: f64) -> f32 {
    log_value(hz, 20.0, 20000.0)
}
pub fn filter_q_value(q: f64) -> f32 {
    log_value(q, 0.5, 12.0)
}
pub fn lofi_rate_value(hz: f64) -> f32 {
    // rate = 44100 / (floor(128 v^3) + 1) Hz, inverted
    let hold = 44100.0 / hz.clamp(1.0, 44100.0);
    unit(((hold - 1.0).max(0.0) / 128.0).cbrt())
}
pub fn lofi_bits_value(bits: f64) -> f32 {
    let levels = 2f64.powf(bits.clamp(1.0, 16.0));
    unit(((65536.0 / levels - 1.0).max(0.0) / 2048.0).sqrt())
}
pub fn eq_gain_value(db: f64) -> f32 {
    lin_value(db, -18.0, 18.0)
}
pub fn eq_mid_value(hz: f64) -> f32 {
    log_value(hz, 200.0, 5000.0)
}
pub fn chorus_rate_value(hz: f64) -> f32 {
    log_value(hz, 0.05, 5.0)
}

/// One Multiband Dynamics band action as Prism holds it: expand off/on, the sign of its range, and the
/// ratio that gives the same slope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrismAction {
    pub active: bool,
    pub expand: bool,
    pub upward: bool,
    pub limit: bool,
    pub ratio: f64,
}
impl Default for PrismAction {
    fn default() -> Self {
        Self { active: false, expand: false, upward: false, limit: false, ratio: 1.0 }
    }
}
pub fn prism_above(slope: f64) -> PrismAction {
    let mut a = PrismAction::default();
    if slope.abs() < 1.0e-4 {
        return a;
    }
    a.active = true;
    if slope < 0.0 {
        // downward compression: the output rises 1 + slope = 1 / ratio dB per dB
        a.limit = slope <= -0.9999;
        a.ratio = if a.limit { 100.0 } else { 1.0 / (1.0 + slope) };
    } else {
        // upward expansion
        a.expand = true;
        a.upward = true;
        a.limit = slope >= 0.9999;
        a.ratio = if a.limit { 100.0 } else { 1.0 / (1.0 - slope) };
    }
    a
}
pub fn prism_below(slope: f64) -> PrismAction {
    let mut a = PrismAction::default();
    if slope.abs() < 1.0e-4 {
        return a;
    }
    a.active = true;
    if slope > 0.0 {
        // upward compression
        a.upward = true;
        a.limit = slope >= 0.9999;
        a.ratio = if a.limit { 100.0 } else { 1.0 / (1.0 - slope) };
    } else {
        // downward expansion
        a.expand = true;
        a.ratio = 1.0 - slope;
    }
    a
}
pub fn prism_attack_value(ms: f64) -> f32 {
    unit(((ms - 0.11) / 89.0).clamp(0.0, 1.0).powf(1.0 / 3.9))
}
pub fn prism_release_value(ms: f64) -> f32 {
    unit(((ms - 130.0) / 3500.0).clamp(0.0, 1.0).cbrt())
}
pub fn sentry_attack_value(ms: f64) -> f32 {
    unit((ms / 1000.0).clamp(0.0, 1.0).powf(0.25))
}
pub fn sentry_hold_value(ms: f64) -> f32 {
    unit((ms / 250.0).clamp(0.0, 1.0).sqrt())
}
pub fn sentry_release_value(ms: f64) -> f32 {
    unit((ms / 5000.0).clamp(0.0, 1.0).cbrt())
}
/// Limiter's look-ahead choices [DOC]: 1.5, 3, 6 ms; Gate's: 0, 1.5, 10 ms.
pub fn limiter_lookahead_ms(index: i32) -> f64 {
    [1.5, 3.0, 6.0][index.clamp(0, 2) as usize]
}
pub fn gate_lookahead_ms(index: i32) -> f64 {
    [0.0, 1.5, 10.0][index.clamp(0, 2) as usize]
}
/// Arpeggiator's synced rates (`SyncedRate` 0..13) in quarter notes [DOC list].
pub fn arp_rate_beats(index: i32) -> f64 {
    const DENOMINATORS: [f64; 14] = [128.0, 96.0, 64.0, 48.0, 32.0, 24.0, 16.0, 12.0, 8.0, 6.0, 4.0, 3.0, 2.0, 1.0];
    4.0 / DENOMINATORS[index.clamp(0, 13) as usize]
}
/// Arpeggiator's Style [DOC order, DATA 0..17] as the channel arpeggiator's direction (1 up, 2 down,
/// 3 up-down, 4 random, 5 up-down with the ends twice); `exact` false = the nearest one.
pub fn arp_direction_of(style: i32) -> (i32, bool) {
    let exact = matches!(style, 0 | 1 | 2 | 4 | 15);
    let dir = match style {
        0 => 1,
        1 => 2,
        2 | 3 => 3,
        4 | 5 => 5,
        15 | 16 | 17 => 4,
        _ => 1,
    };
    (dir, exact)
}

// ---- lot 3: EQ Three scalar laws ----------------------------------------------------------------------------------
/// Live's floor of a linear gain control (-70 dB): at or below 0.000317 a band is killed [DATA].
pub fn is_floor_gain(gain: f64) -> bool {
    gain <= 0.000317
}
/// EQ Three's Slope switch (manual > 0.5) as dB/oct: 48 else 24 [DOC; ASSUMED 0 = 24].
pub fn eq_three_slope_db(slope_manual: f64) -> i32 {
    if slope_manual > 0.5 { 48 } else { 24 }
}
/// A band's linear gain [DATA: 0.000316..1.995 = -70..+6 dB] as Prism's band level (-30..+30 dB).
pub fn eq_three_band_level_value(gain: f64) -> f32 {
    lin_value(db_of_gain(gain), -30.0, 30.0)
}

// ---- lot 3: Drum Buss -----------------------------------------------------------------------------------------------
/// Drum Buss colour [FITTED 190ek]: the output gain (dB) at every setting.
pub const DRUMBUSS_COLOUR_GAIN_DB: f64 = -2.63;
pub const DRUMBUSS_LOW_BELL_HZ: f64 = 96.1;
pub const DRUMBUSS_LOW_BELL_DB: f64 = 11.03;
pub const DRUMBUSS_LOW_BELL_Q: f64 = 0.288;
pub const DRUMBUSS_HIGH_BELL_HZ: f64 = 4578.3;
pub const DRUMBUSS_HIGH_BELL_DB: f64 = 8.14;
pub const DRUMBUSS_HIGH_BELL_Q: f64 = 0.262;
pub const DRUMBUSS_DIP_BELL_HZ: f64 = 89.0;
pub const DRUMBUSS_DIP_BELL_DB: f64 = -6.37;
pub const DRUMBUSS_DIP_BELL_Q: f64 = 0.711;
/// What the colour bands give at 1 kHz (the drive stage's levels are set around it).
pub const DRUMBUSS_COLOUR_AT_1KHZ_DB: f64 = 2.17;
/// Crunch's band edges (cookbook shelves) [FITTED on Crunch 0.5].
pub const DRUMBUSS_CRUNCH_LOW_HZ: f64 = 95.2;
pub const DRUMBUSS_CRUNCH_LOW_Q: f64 = 0.743;
pub const DRUMBUSS_CRUNCH_HIGH_HZ: f64 = 9041.0;
pub const DRUMBUSS_CRUNCH_HIGH_Q: f64 = 0.826;
/// The fitted compressor [FITTED on the staircase and the drum loop with Comp on].
pub const DRUMBUSS_COMP_THRESHOLD_DB: f64 = -19.0;
pub const DRUMBUSS_COMP_RATIO: f64 = 4.0;
pub const DRUMBUSS_COMP_KNEE_DB: f64 = 0.0;
pub const DRUMBUSS_COMP_ATTACK_MS: f64 = 1.0;
pub const DRUMBUSS_COMP_RELEASE_MS: f64 = 200.0;
pub const DRUMBUSS_COMP_MAKEUP_DB: f64 = 11.0;
/// Ember's Pentode voicing for every drive type [FITTED]: voice index.
pub const DRUMBUSS_VOICE: i32 = 5;
/// The type's own EQ under drive at 100% [FITTED]: Soft none, Medium a bell, Hard a low shelf.
pub const DRUMBUSS_TYPE_EQ_DB: [f64; 3] = [0.0, -16.0, 15.69];
pub const DRUMBUSS_TYPE_EQ_HZ: [f64; 3] = [1000.0, 181.0, 98.0];
pub const DRUMBUSS_TYPE_EQ_Q: [f64; 3] = [1.0, 0.75, 0.875];
/// Ember drive (dB) per type at drive 0 / 0.25 / 0.5 / 1 [FITTED].
pub const DRUMBUSS_EMBER_DRIVE_DB: [[f64; 4]; 3] = [
    [1.97, 3.92, 8.91, 11.52],
    [1.97, 5.73, 9.48, 16.98],
    [1.97, 5.94, 7.75, 14.23],
];
pub const DRUMBUSS_EMBER_OUTPUT_DB: f64 = -0.04 - DRUMBUSS_COLOUR_AT_1KHZ_DB;

fn interpolate4(xs: &[f64; 4], ys: &[f64; 4], x: f64) -> f64 {
    if x <= xs[0] {
        return ys[0];
    }
    for i in 1..4 {
        if x <= xs[i] {
            return ys[i - 1] + (ys[i] - ys[i - 1]) * (x - xs[i - 1]) / (xs[i] - xs[i - 1]);
        }
    }
    ys[3]
}
const DRUMBUSS_DRIVE_AMOUNTS: [f64; 4] = [0.0, 0.25, 0.5, 1.0];

/// The drive's small-signal gain over the all-zero device, dB [MEASURED, 1 kHz at -60 dBFS],
/// piecewise linear in the amount. +1.97 dB is included in the stage law, not here.
pub fn drum_buss_drive_gain_db(ty: i32, drive: f64) -> f64 {
    const GAINS: [[f64; 4]; 3] = [
        [0.0, 1.95, 6.94, 9.55],
        [0.0, 3.76, 7.51, 15.01],
        [0.0, 3.97, 5.78, 12.26],
    ];
    interpolate4(&DRUMBUSS_DRIVE_AMOUNTS, &GAINS[ty.clamp(0, 2) as usize], drive.clamp(0.0, 1.0))
}

/// One Drum Buss drive stage: Ember voice/drive/output plus the type-EQ band (Facet band 7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrumBussDriveStage {
    pub voice: i32,
    pub drive_db: f64,
    pub output_db: f64,
    pub eq_db: f64,
}
impl Default for DrumBussDriveStage {
    fn default() -> Self {
        Self { voice: DRUMBUSS_VOICE, drive_db: 0.0, output_db: 0.0, eq_db: 0.0 }
    }
}
fn cmul(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn cdiv(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}
fn cmag(a: (f64, f64)) -> f64 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}
/// Ember's voicing, drive and output per type and amount. The output is lowered by the type
/// EQ's analog-prototype gain at 1 kHz (a bell for Medium, a cookbook low shelf for Hard),
/// so the measured 1 kHz levels hold.
pub fn drum_buss_drive_stage(ty: i32, drive: f64) -> DrumBussDriveStage {
    let t = ty.clamp(0, 2) as usize;
    let d = drive.clamp(0.0, 1.0);
    let eq_db = DRUMBUSS_TYPE_EQ_DB[t] * d;
    let drive_db = interpolate4(&DRUMBUSS_DRIVE_AMOUNTS, &DRUMBUSS_EMBER_DRIVE_DB[t], d);
    // s = i * 1000 / typeEqHz; A = 10^(eqDb/40)
    let w = 1000.0 / DRUMBUSS_TYPE_EQ_HZ[t];
    let s = (0.0, w);
    let s2 = cmul(s, s);
    let q = DRUMBUSS_TYPE_EQ_Q[t];
    let a = 10f64.powf(eq_db / 40.0);
    let sq = a.sqrt();
    let h = if t == 2 {
        // low shelf: A*(s^2 + sqrt(A)/q*s + A) / (A*s^2 + sqrt(A)/q*s + 1)
        let num = (s2.0 + a, s2.1 + sq / q * w);
        let den = (a * s2.0 + 1.0, a * s2.1 + sq / q * w);
        let r = cdiv(num, den);
        (a * r.0, a * r.1)
    } else {
        // bell: (s^2 + s*A/q + 1) / (s^2 + s/(A*q) + 1)
        let num = (s2.0 + 1.0, s2.1 + a / q * w);
        let den = (s2.0 + 1.0, s2.1 + w / (a * q));
        cdiv(num, den)
    };
    let output_db = DRUMBUSS_EMBER_OUTPUT_DB - if t == 0 { 0.0 } else { 20.0 * cmag(h).log10() };
    DrumBussDriveStage { voice: DRUMBUSS_VOICE, drive_db, output_db, eq_db }
}

/// Boom (amount 0..1, 30..90 Hz, decay 0..1) as Facet's bell and resonant 12 dB/oct high pass [FITTED].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoomBands {
    pub hz: f64,
    pub bell_db: f64,
    pub bell_q: f64,
    pub cut_hz: f64,
    pub cut_q: f64,
}
impl Default for BoomBands {
    fn default() -> Self {
        Self { hz: 50.0, bell_db: 0.0, bell_q: 2.0, cut_hz: 10.0, cut_q: 0.5 }
    }
}
pub fn drum_buss_boom(amount: f64, hz: f64, decay: f64) -> BoomBands {
    let a = amount.clamp(0.0, 1.0);
    let x = (decay.clamp(0.0, 1.0) - 0.2) / 0.8;
    let hz = hz.clamp(30.0, 90.0);
    let at_half = 10f64.powf((13.75 + (18.65 - 13.75) * x) / 20.0) - 1.0;
    BoomBands {
        hz,
        bell_db: (20.0 * (1.0 + at_half * a / 0.5).log10()).clamp(0.0, 30.0),
        bell_q: (3.32 + (2.18 - 3.32) * x).clamp(1.0, 6.0),
        cut_q: (0.581 + (0.476 - 0.581) * x).clamp(0.3, 1.5),
        cut_hz: (hz * (1.470 + (0.816 - 1.470) * x).clamp(0.5, 2.0) * (a / 0.5).min(1.0)).max(10.0),
    }
}
/// Crunch's lift of its band in dB (the shelves cut the same outside it) [FITTED].
pub fn drum_buss_crunch_db(crunch: f64) -> f64 {
    20.0 * (1.0 + 2.14 * crunch.clamp(0.0, 1.0)).log10()
}

// ---- lot 3: Auto Filter modulation -> Peak Controller -------------------------------------------------------------
/// The Peak Controller's peak-amount control for an output-per-unit-peak k (-2..2).
pub fn peak_amount_value(k: f64) -> f32 {
    let raw = k.signum() * 256.0 * (1.0 + k.abs().min(2.0) / 0.4).ln() / 6f64.ln();
    unit((raw / 256.0 + 1.0) * 0.5)
}
/// The Peak Controller's LFO-amount control for an output-per-unit-wave k (-1..1).
pub fn peak_lfo_amount_value(k: f64) -> f32 {
    let raw = k.signum() * 256.0 * (1.0 + k.abs().min(1.0) / 0.2).ln() / 6f64.ln();
    unit((raw / 256.0 + 1.0) * 0.5)
}
/// The LFO's period in quarter notes -> its Speed control.
pub fn peak_lfo_speed_value(beats: f64) -> f32 {
    let raw = 65536.0 * (beats.max(3.0 / 96.0) / 0.128 + 1.0).ln() / 1001f64.ln();
    unit((raw - 200.0) / 65336.0)
}
/// A linear decay of the peak from 1 to 0 over `ms` at `bpm` -> its Decay control.
pub fn peak_decay_value(ms: f64, bpm: f64) -> f32 {
    let per_beat = 60000.0 / (ms.max(0.1) * bpm.max(1.0));
    let d = 128.0 * (per_beat / 0.0192 + 1.0).ln() / 10001f64.ln();
    unit((d - 5.0) / 123.0)
}

/// The cutoff's modulation c(t) = c0 + L*w(t) + E*e(t) as the controller's settings and the
/// link's 33-point curve; `invert` = the LFO runs half a cycle later (a negative E, or
/// `turn_over` with no envelope, flips the curve).
#[derive(Clone, Debug, PartialEq)]
pub struct CutoffModulation {
    pub lfo_amount: f32,
    pub peak_amount: f32,
    pub invert: bool,
    pub curve: Vec<f32>,
}
pub fn cutoff_modulation(c0: f64, lfo_depth: f64, env_depth: f64, turn_over: bool) -> CutoffModulation {
    let l = lfo_depth.abs();
    let e = env_depth;
    let sign = if e < 0.0 || (turn_over && e.abs() < 1.0e-12) { -1.0 } else { 1.0 };
    let span = (2.0 * l + e.abs()).max(1.0e-6);
    let s = sign * span;
    let y0 = c0 - sign * l;
    const POINTS: usize = 33;
    CutoffModulation {
        lfo_amount: peak_lfo_amount_value(2.0 * l / span),
        peak_amount: peak_amount_value(e.abs() / span),
        invert: sign < 0.0,
        curve: (0..POINTS).map(|i| unit(y0 + s * i as f64 / (POINTS - 1) as f64)).collect(),
    }
}

/// The older Auto Filter's ModHub: semitones per unit at a full-scale peak [MEASURED].
pub const LEGACY_ENVELOPE_SEMITONES_PER_UNIT: f64 = 0.94;
/// AutoFilter2's Lfo_Amount: semitones per 1.0 [MEASURED].
pub const AF2_LFO_SEMITONES_PER_UNIT: f64 = 94.0;
/// AutoFilter2's Envelope_Amount: semitones per 1.0 at a full-scale peak [MEASURED].
pub const AF2_ENVELOPE_SEMITONES_PER_UNIT: f64 = 96.0;
/// Octaves per Filter cutoff unit (20 Hz..20 kHz, log: one unit = log2(1000) octaves).
pub const CUTOFF_OCTAVES_PER_UNIT: f64 = 9.965784284662087;
/// The modulation depths in Filter cutoff units for either device generation: the older
/// device's LfoAmount is semitones as it stands, its ModHub 0.94 st/unit; the new one's
/// amounts are clamped fractions times 94 / 96 st. Returns (lfo_depth, env_depth).
pub fn auto_filter_depths(newer: bool, lfo_raw: f64, env_raw: f64) -> (f64, f64) {
    let lfo_semitones = if newer { lfo_raw.clamp(0.0, 1.0) * AF2_LFO_SEMITONES_PER_UNIT } else { lfo_raw };
    let env_semitones = if newer {
        env_raw.clamp(-1.0, 1.0) * AF2_ENVELOPE_SEMITONES_PER_UNIT
    } else {
        env_raw * LEGACY_ENVELOPE_SEMITONES_PER_UNIT
    };
    (lfo_semitones / 12.0 / CUTOFF_OCTAVES_PER_UNIT, env_semitones / 12.0 / CUTOFF_OCTAVES_PER_UNIT)
}
/// The controller's LFO shape value (0 sine, 1 triangle, 2 square, 3 saw, 4 random) for a
/// Live LFO type; random steps = type 5, or older type 6 (the newer device assumes sine there).
pub fn auto_filter_lfo_shape_value(ty: i32, newer: bool) -> f32 {
    let random = ty == 5 || (ty == 6 && !newer);
    const SHAPES: [i32; 6] = [0, 2, 1, 3, 3, 4];
    (if random { 4 } else { SHAPES[ty.clamp(0, 5) as usize] }) as f32 / 4.0
}
/// The controller's LFO phase value (0..1): the device's degree offset (plus half a cycle for
/// a triangle, which starts at its bottom, and half for a turned-over curve not alone).
pub fn auto_filter_lfo_phase(offset_degrees: f64, ty: i32, invert: bool, falling_saw_alone: bool) -> f32 {
    let mut phase = offset_degrees / 360.0;
    if ty == 2 {
        phase += 0.5;
    }
    if invert && !falling_saw_alone {
        phase += 0.5;
    }
    (phase - phase.floor()) as f32
}
/// The new device's synced rates (Lfo_SyncedRate 0..21) in quarter notes: the older table
/// turned round, 8 bars .. 1/64 [MEASURED: 9 = 1.5 beats].
pub fn auto_filter2_synced_beats(index: i32) -> f64 {
    live_beat_rate_beats(21 - index.clamp(0, 21))
}
/// AutoFilter2's LFO period in quarter notes for Lfo_TimeMode 0 Hz, 1 time (s), 2 synced,
/// 3 triplet, 4 dotted, 5 sixteenths [MEASURED]. Returns (beats, synced).
pub fn auto_filter2_lfo_beats(time_mode: i32, hz: f64, seconds: f64, synced_rate: i32, sixteenths: f64, bpm: f64) -> (f64, bool) {
    let beats_per_second = bpm.max(1.0) / 60.0;
    let mode = time_mode.clamp(0, 5);
    let beats = match mode {
        1 => seconds.max(0.001) * beats_per_second,
        2 => auto_filter2_synced_beats(synced_rate),
        3 => auto_filter2_synced_beats(synced_rate) * 2.0 / 3.0,
        4 => auto_filter2_synced_beats(synced_rate) * 1.5,
        5 => sixteenths.max(1.0) * 0.25,
        _ => beats_per_second / hz.max(0.01),
    };
    (beats, mode >= 2)
}
/// The ratio's semitones as the synth's (octave -3..3, semitones -11..11, detune cents +-100):
/// rounded to whole semitones (ties away from zero, as std::round), octave toward zero.
pub fn oscillator_pitch(semitones: f64) -> (i32, i32, f32) {
    let whole = semitones.round();
    let st = whole as i32;
    let detune = ((semitones - whole) * 100.0).clamp(-100.0, 100.0) as f32;
    let octave = (st / 12).clamp(-3, 3);
    let semis = (st - 12 * octave).clamp(-11, 11);
    (octave, semis, detune)
}

// ---- lot 4: Hybrid Reverb pure laws -----------------------------------------------------------------------------------
/// HybridAlgorithm [DATA order: 0 default Dark Hall, 1 Quartz, 2 Shimmer, 3 Tides, 4 Prism].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HybridAlgorithm {
    DarkHall,
    Quartz,
    Shimmer,
    Tides,
    Prism,
}
impl HybridAlgorithm {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Quartz,
            2 => Self::Shimmer,
            3 => Self::Tides,
            4 => Self::Prism,
            _ => Self::DarkHall,
        }
    }
}
/// HybridRouting [ASSUMED order Serial, Parallel, Algorithm, Convolution].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HybridRouting {
    Serial,
    Parallel,
    Algorithm,
    Convolution,
}
impl HybridRouting {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Parallel,
            2 => Self::Algorithm,
            3 => Self::Convolution,
            _ => Self::Serial,
        }
    }
}
/// The pre-delay in ms: synced = sixteenths at the set's tempo, else the time (s).
pub fn hybrid_predelay_ms(synced: bool, seconds: f64, sixteenths: f64, bpm: f64) -> f64 {
    if synced {
        sixteenths.max(0.0) * 15000.0 / bpm.max(1.0)
    } else {
        seconds.max(0.0) * 1000.0
    }
}
/// The EQ section's cut slope (Eq_*BandSlope 0..9) in dB/oct [ASSUMED 6 per step from 6].
pub fn hybrid_eq_slope_db(index: i32) -> i32 {
    6 * (index.clamp(0, 9) + 1)
}
/// Halo's Size for a decay (s): Halo's RT is (1.5 + 12.5*size) * feedback factor * diffusion
/// factor [(core/LynxVerbs.cpp HaloFx, Wide mode)].
pub fn halo_size_for_decay(decay_sec: f64, feedback: f64, shift_semis: f64, diffusion: f64) -> f32 {
    let fb = feedback.clamp(0.0, 1.0);
    let f = (shift_semis.abs() / 2.0).min(1.0);
    let plain = 1.0 + 3.3 * fb * fb * fb;
    let mult = plain + ((1.0 + 1.2 * fb.powf(2.5)) - plain) * f;
    let dn = (diffusion / 0.92).clamp(0.0, 1.0);
    let scale = mult * (0.55 + 0.45 * dn * dn * dn);
    unit((decay_sec / scale.max(1.0e-3) - 1.5) / 12.5)
}

// ---- lot 4: Roar pure laws ----------------------------------------------------------------------------------------------
/// Stage*_Shaper_Type 0..11 [ASSUMED order; STR names].
pub fn roar_shaper_name(ty: i32) -> &'static str {
    const NAMES: [&str; 12] = [
        "Soft Sine", "Digital Clip", "Bit Crusher", "Diode Clipper", "Tube Preamp", "Half Wave Rectifier", "Full Wave Rectifier",
        "Polynomial", "Fractal", "Tri Fold", "Noise Injection", "Shards",
    ];
    NAMES[ty.clamp(0, 11) as usize]
}
/// The LYNX stage for a Roar shaper: Ember style/character, Lo-fi bit reduction, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoarShaperKind {
    Ember,
    Lofi,
    None,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoarShaperFit {
    pub kind: RoarShaperKind,
    pub style: i32,
    pub character: i32,
}
pub fn roar_shaper_fit(ty: i32) -> RoarShaperFit {
    use RoarShaperKind::*;
    // Soft Sine / Digital Clip take Saturator's fits for types 1 and 6, both style 2 (transistor).
    match ty {
        0 | 1 => RoarShaperFit { kind: Ember, style: 2, character: 0 },
        2 => RoarShaperFit { kind: Lofi, style: 0, character: 0 },
        3 => RoarShaperFit { kind: Ember, style: 2, character: 18 },
        4 => RoarShaperFit { kind: Ember, style: 0, character: 0 },
        6 => RoarShaperFit { kind: Ember, style: 2, character: 27 },
        7 => RoarShaperFit { kind: Ember, style: 1, character: 0 },
        8 | 9 => RoarShaperFit { kind: Ember, style: 2, character: 26 },
        _ => RoarShaperFit { kind: None, style: 0, character: 0 },
    }
}
/// Input_RoutingMode 0..5 [DATA menus; 0/1 = Single/Serial by the STR order].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoarRouting {
    Single,
    Serial,
    Parallel,
    MultiBand,
    MidSide,
    Feedback,
}
impl RoarRouting {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Serial,
            2 => Self::Parallel,
            3 => Self::MultiBand,
            4 => Self::MidSide,
            5 => Self::Feedback,
            _ => Self::Single,
        }
    }
}
/// Stage*_Filter_Type 0..8 [ASSUMED order].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoarFilter {
    LowPass,
    BandPass,
    HighPass,
    Notch,
    Peak,
    Morph,
    Comb,
    Resampling,
    Other,
}
impl RoarFilter {
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => Self::LowPass,
            1 => Self::BandPass,
            2 => Self::HighPass,
            3 => Self::Notch,
            4 => Self::Peak,
            5 => Self::Morph,
            6 => Self::Comb,
            7 => Self::Resampling,
            _ => Self::Other,
        }
    }
}
/// A Roar stage's Amount (0..1) as Ember's drive in dB (linear) [MEASURED].
pub const ROAR_DRIVE_PER_UNIT_DB: f64 = 23.0;
/// The gain of Roar with every stage at 0 and no compression, on the rack's output Utility.
pub const ROAR_NEUTRAL_DB: f64 = 1.2;
pub const ROAR_COMP_THRESHOLD_AT_0: f64 = -2.5;
pub const ROAR_COMP_THRESHOLD_PER_UNIT: f64 = -13.0;
pub const ROAR_COMP_RATIO_PER_UNIT: f64 = 7.5;
pub const ROAR_COMP_ATTACK_MS: f64 = 30.0;
pub const ROAR_COMP_RELEASE_MS: f64 = 150.0;
pub fn roar_drive_db(amount: f64) -> f64 {
    ROAR_DRIVE_PER_UNIT_DB * amount.clamp(0.0, 1.0)
}
/// Compression Amount (0..1) -> Crest Clean's threshold (dB) [MEASURED].
pub fn roar_comp_threshold_db(amount: f64) -> f64 {
    ROAR_COMP_THRESHOLD_AT_0 + ROAR_COMP_THRESHOLD_PER_UNIT * amount.clamp(0.0, 1.0)
}
/// Compression Amount (0..1) -> Crest Clean's ratio [MEASURED].
pub fn roar_comp_ratio(amount: f64) -> f64 {
    1.0 + ROAR_COMP_RATIO_PER_UNIT * amount.clamp(0.0, 1.0)
}

// ---- lot 4: Auto Filter types ---------------------------------------------------------------------------------------
/// DJ: |c| on a log sweep, 20 kHz -> 20 Hz for the low pass, 20 Hz -> 20 kHz for the high pass [ASSUMED].
pub fn auto_filter_dj_hz(dj_control: f64) -> f64 {
    let a = dj_control.abs().clamp(0.0, 1.0);
    if dj_control < 0.0 {
        20000.0 * 0.001f64.powf(a)
    } else {
        20.0 * 1000f64.powf(a)
    }
}
/// What LYNX plays for an Auto Filter type: 0 low pass, 1 high pass, 2 band pass, 3 notch;
/// -1 = no counterpart (comb, resampling, notch+LP, vowel, out of range). `name` is Live's
/// type name for the report ("" when out of range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoFilterPlan {
    pub ty: i32,
    pub exact: bool,
    pub dj_hz: f64,
    pub name: &'static str,
}
impl Default for AutoFilterPlan {
    fn default() -> Self {
        Self { ty: -1, exact: true, dj_hz: 0.0, name: "" }
    }
}
pub fn auto_filter_plan(live_type: i32, newer: bool, morph: f64, dj_control: f64) -> AutoFilterPlan {
    const NEW_NAMES: [&str; 10] = [
        "Low-pass", "High-pass", "Band-pass", "Notch", "Morph", "DJ", "Comb", "Resampling", "Notch + LP", "Vowel",
    ];
    const OLD_NAMES: [&str; 5] = ["Low-pass", "High-pass", "Band-pass", "Notch", "Morph"];
    if live_type < 0 || live_type > if newer { 9 } else { 4 } {
        return AutoFilterPlan::default();
    }
    let mut p = AutoFilterPlan { name: if newer { NEW_NAMES[live_type as usize] } else { OLD_NAMES[live_type as usize] }, ..Default::default() };
    if live_type <= 3 {
        p.ty = live_type;
    } else if live_type == 4 {
        // the corners [DATA LegacyFilterType]: 0 low, 0.25 band, 0.5 high, 0.75 notch, 1 low again
        const CORNER: [i32; 5] = [0, 2, 1, 3, 0];
        let x = morph.clamp(0.0, 1.0) * 4.0;
        let k = x.round() as i32;
        p.ty = CORNER[k.clamp(0, 4) as usize];
        p.exact = (x - k as f64).abs() < 0.04;
    } else if live_type == 5 {
        p.ty = if dj_control < 0.0 { 0 } else { 1 };
        p.dj_hz = auto_filter_dj_hz(dj_control);
        p.exact = false;
    }
    p
}
/// Moves a Filter-cutoff modulation curve (Filter units, 20 Hz..20 kHz) onto Facet's
/// frequency units (10 Hz..30 kHz, log): Facet's hzValue(20 * 1000^v).
pub fn facet_hz_of_filter_cutoff(filter_value: f32) -> f32 {
    log_value(20.0 * 1000f64.powf(filter_value.clamp(0.0, 1.0) as f64), 10.0, 30000.0)
}

// ---- pure translator plans (lots 3/4): the param-mapping half of drumBussToRack / eqThreeToPrism /
// hybridToRack, as data. The rack/slot writing stays with the Song-facing port. -------------------

/// A Facet EQ band as the translators write it (`facetBand`): shape, prototype hz/dB/Q and the
/// control values (hz 10..30 kHz log, gain -30..+30 dB, Q 0.025..40 log; shelves use the cookbook
/// Q, others sqrt(2)*Q; cuts/notches carry no gain).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FacetPlanShape {
    Bell,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    Notch,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacetBandPlan {
    pub band: i32,
    pub shape: FacetPlanShape,
    pub hz: f64,
    pub db: f64,
    pub q: f64,
    pub slope_db: i32,
    pub hz_value: f32,
    pub gain_value: f32,
    pub q_value: f32,
}
pub fn facet_band_plan(band: i32, shape: FacetPlanShape, hz: f64, db: f64, q: f64, slope_db: i32) -> FacetBandPlan {
    use FacetPlanShape::*;
    let shelf = matches!(shape, LowShelf | HighShelf);
    let gain_db = if matches!(shape, Bell | LowShelf | HighShelf) { db } else { 0.0 };
    let facet_q = if shelf { (q / 0.7071).powf(1.0 / 0.4697) } else { ROOT2 * q };
    FacetBandPlan {
        band,
        shape,
        hz,
        db: gain_db,
        q,
        slope_db,
        hz_value: log_value(hz, 10.0, 30000.0),
        gain_value: lin_value(gain_db, -30.0, 30.0),
        q_value: log_value(facet_q, 0.025, 40.0),
    }
}
/// Facet's gain control for 0 dB (the translators' `gainValue(0.0)`).
pub const FACET_GAIN_0DB_VALUE: f32 = 0.5;

/// Lot 3's macro line (`drumBussToRack`'s `line`): the (min, max) through the control's value `now`
/// at the macro's place `t`, from `at_zero` when that line stays in 0..1, else back from `at_one`.
pub fn drum_buss_macro_line(now: f64, at_zero: f32, at_one: f32, t: f64) -> (f32, f32) {
    let mut out = (at_zero, at_one);
    if t < 0.01 {
        return out;
    }
    let top = at_zero as f64 + (now - at_zero as f64) / t;
    if (0.0..=1.0).contains(&top) {
        out.1 = top as f32;
    } else if t < 0.99 {
        out.0 = (now - (at_one as f64 - now) * t / (1.0 - t)).clamp(0.0, 1.0) as f32;
    }
    out
}
/// Lot 4's RackBuilder line: same idea, but anchored at the ends near t=0/1.
pub fn rack_macro_line(at_zero: f32, now: f32, t: f64, at_one: f32) -> (f32, f32) {
    if t <= 0.01 {
        return (now, at_one);
    }
    if t >= 0.99 {
        return (at_zero, now);
    }
    let top = at_zero as f64 + (now as f64 - at_zero as f64) / t;
    if (0.0..=1.0).contains(&top) {
        (at_zero, top as f32)
    } else {
        ((now as f64 - (at_one as f64 - now as f64) * t / (1.0 - t)).clamp(0.0, 1.0) as f32, at_one)
    }
}
/// A macro mapping's value at a macro place (the rack's straight line).
pub fn macro_line_value(line: (f32, f32), t: f64) -> f32 {
    (line.0 as f64 + (line.1 as f64 - line.0 as f64) * t) as f32
}

/// Drum Buss's Ember high-cut control for a damping frequency: 1 at/above 19999 Hz (off),
/// else log 1..20 kHz (the link law and the stage value are the same function).
pub fn drum_buss_damping_value(hz: f64) -> f32 {
    if hz >= 19999.0 { 1.0 } else { log_value(hz, 1000.0, 20000.0) }
}
/// The Boom Freq macro place for a Boom frequency (30..90 Hz).
pub fn drum_buss_boom_freq_macro(hz: f64) -> f64 {
    ((hz.clamp(30.0, 90.0) - 30.0) / 60.0).clamp(0.0, 1.0)
}

/// Drum Buss's saved controls (the translator's `manual` defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrumBussInput {
    pub drive_amount: f64,
    pub drive_type: i32,
    pub damping_hz: f64,
    pub input_trim_gain: f64,
    pub crunch: f64,
    pub boom_amount: f64,
    pub boom_hz: f64,
    pub boom_decay: f64,
    pub transient_shaping: f64,
    pub output_gain: f64,
    pub dry_wet: f64,
    pub enable_compression: bool,
    pub dry_wet_moves: bool, // a macro/envelope on DryWet (KeyMidi channel 16)
}
impl Default for DrumBussInput {
    fn default() -> Self {
        Self {
            drive_amount: 0.2,
            drive_type: 0,
            damping_hz: 20000.0,
            input_trim_gain: 1.0,
            crunch: 0.0,
            boom_amount: 0.0,
            boom_hz: 50.0,
            boom_decay: 0.5,
            transient_shaping: 0.0,
            output_gain: 1.0,
            dry_wet: 1.0,
            enable_compression: false,
            dry_wet_moves: false,
        }
    }
}
/// The Drum Buss rack's stages as data: Ember (drive), Facet colour bands, optional Crest comp
/// numbers, Shell transients/output, the dry chain and the macros (values 0..127, lines per target).
#[derive(Clone, Debug, PartialEq)]
pub struct DrumBussPlan {
    pub stage: DrumBussDriveStage,
    pub ember_drive_value: f32,
    pub ember_output_value: f32,
    pub ember_input_value: f32,
    pub ember_high_cut_value: f32,
    pub crunch_db: f64,
    pub colour_output_value: f32,
    pub colour_bands: Vec<FacetBandPlan>, // bands 0,1,2,3,4,5,6,7 in Facet order of writing
    pub comp_on: bool,
    pub transient_amount: f32,
    pub transient_on: bool,
    pub transient_invert: bool,
    pub shell_output_value: f32,
    pub has_dry_chain: bool,
    pub wet_volume: f64,
    pub dry_volume: f64,
    pub shown_macros: i32,
    /// macro places 0..1 in order Drive, Crunch, Damping, Transients, Boom, BoomFreq, Trim, Output
    pub macro_places: [f64; 8],
    pub macro_values: [f32; 8], // the same, x127
    // macro lines (min,max): Drive->{drive,output,typeEqGain}, Crunch->{lowShelf,highShelf,output},
    // Boom->{bellGain,cutHz}, BoomFreq->{bellHz}
    pub line_drive_drive: (f32, f32),
    pub line_drive_output: (f32, f32),
    pub line_drive_eq_gain: (f32, f32),
    pub line_crunch_low_gain: (f32, f32),
    pub line_crunch_high_gain: (f32, f32),
    pub line_crunch_output: (f32, f32),
    pub line_boom_bell_gain: (f32, f32),
    pub line_boom_cut_hz: (f32, f32),
    pub line_boom_freq_hz: (f32, f32),
}
pub fn drum_buss_plan(input: &DrumBussInput) -> DrumBussPlan {
    use FacetPlanShape::*;
    let ty = input.drive_type.clamp(0, 2);
    let drive_amount = input.drive_amount.clamp(0.0, 1.0);
    let stage = drum_buss_drive_stage(ty, drive_amount);
    let ember_drive_value = lin_value(stage.drive_db, 0.0, 36.0);
    let ember_output_value = lin_value(stage.output_db, -18.0, 18.0);
    let ember_input_value = lin_value(db_of_gain(input.input_trim_gain), -24.0, 24.0);
    let damping = input.damping_hz.clamp(500.0, 20000.0);
    let ember_high_cut_value = drum_buss_damping_value(damping);
    let crunch = input.crunch.clamp(0.0, 1.0);
    let crunch_db = drum_buss_crunch_db(crunch);
    let boom_amount = input.boom_amount.clamp(0.0, 1.0);
    let boom = drum_buss_boom(boom_amount, input.boom_hz, input.boom_decay);
    let colour_output_value = ((DRUMBUSS_COLOUR_GAIN_DB + crunch_db).clamp(-24.0, 24.0) + 24.0) as f32 / 48.0;
    let colour_bands = vec![
        facet_band_plan(0, Bell, DRUMBUSS_LOW_BELL_HZ, DRUMBUSS_LOW_BELL_DB, DRUMBUSS_LOW_BELL_Q, 12),
        facet_band_plan(1, Bell, DRUMBUSS_HIGH_BELL_HZ, DRUMBUSS_HIGH_BELL_DB, DRUMBUSS_HIGH_BELL_Q, 12),
        facet_band_plan(2, Bell, boom.hz, boom.bell_db, boom.bell_q, 12),
        facet_band_plan(3, LowCut, boom.cut_hz, 0.0, boom.cut_q, 12),
        facet_band_plan(4, LowShelf, DRUMBUSS_CRUNCH_LOW_HZ, -crunch_db, DRUMBUSS_CRUNCH_LOW_Q, 12),
        facet_band_plan(5, HighShelf, DRUMBUSS_CRUNCH_HIGH_HZ, -crunch_db, DRUMBUSS_CRUNCH_HIGH_Q, 12),
        facet_band_plan(6, Bell, DRUMBUSS_DIP_BELL_HZ, DRUMBUSS_DIP_BELL_DB, DRUMBUSS_DIP_BELL_Q, 12),
        facet_band_plan(
            7,
            if ty == 2 { LowShelf } else { Bell },
            DRUMBUSS_TYPE_EQ_HZ[ty as usize],
            stage.eq_db,
            DRUMBUSS_TYPE_EQ_Q[ty as usize],
            12,
        ),
    ];
    let transients = input.transient_shaping.clamp(-1.0, 1.0);
    let dry_wet = input.dry_wet.clamp(0.0, 1.0);
    let has_dry_chain = dry_wet < 0.9999 || input.dry_wet_moves;
    let lo = drum_buss_drive_stage(ty, 0.0);
    let hi = drum_buss_drive_stage(ty, 1.0);
    let g0 = FACET_GAIN_0DB_VALUE;
    let top = drum_buss_crunch_db(1.0);
    let boom_top = drum_buss_boom(1.0, input.boom_hz, input.boom_decay);
    let macro_places = [
        drive_amount,
        crunch,
        ember_high_cut_value as f64,
        transients.abs(),
        boom_amount,
        drum_buss_boom_freq_macro(boom.hz),
        ember_input_value as f64,
        lin_value(db_of_gain(input.output_gain), -20.0, 20.0) as f64,
    ];
    let mut macro_values = [0.0f32; 8];
    for (i, p) in macro_places.iter().enumerate() {
        macro_values[i] = (127.0 * p.clamp(0.0, 1.0)) as f32;
    }
    DrumBussPlan {
        stage,
        ember_drive_value,
        ember_output_value,
        ember_input_value,
        ember_high_cut_value,
        crunch_db,
        colour_output_value,
        colour_bands,
        comp_on: input.enable_compression,
        transient_amount: transients.abs() as f32,
        transient_on: transients.abs() > 1.0e-4,
        transient_invert: transients < 0.0,
        shell_output_value: lin_value(db_of_gain(input.output_gain), -20.0, 20.0),
        has_dry_chain,
        wet_volume: dry_wet,
        dry_volume: 1.0 - dry_wet,
        shown_macros: if has_dry_chain { 10 } else { 8 },
        macro_places,
        macro_values,
        line_drive_drive: drum_buss_macro_line(ember_drive_value as f64, lin_value(lo.drive_db, 0.0, 36.0), lin_value(hi.drive_db, 0.0, 36.0), drive_amount),
        line_drive_output: drum_buss_macro_line(ember_output_value as f64, lin_value(lo.output_db, -18.0, 18.0), lin_value(hi.output_db, -18.0, 18.0), drive_amount),
        line_drive_eq_gain: drum_buss_macro_line(lin_value(stage.eq_db, -30.0, 30.0) as f64, g0, lin_value(hi.eq_db, -30.0, 30.0), drive_amount),
        line_crunch_low_gain: drum_buss_macro_line(lin_value(-crunch_db, -30.0, 30.0) as f64, g0, lin_value(-top, -30.0, 30.0), crunch),
        line_crunch_high_gain: drum_buss_macro_line(lin_value(-crunch_db, -30.0, 30.0) as f64, g0, lin_value(-top, -30.0, 30.0), crunch),
        line_crunch_output: drum_buss_macro_line(
            colour_output_value as f64,
            (DRUMBUSS_COLOUR_GAIN_DB + 24.0) as f32 / 48.0,
            ((DRUMBUSS_COLOUR_GAIN_DB + top).clamp(-24.0, 24.0) + 24.0) as f32 / 48.0,
            crunch,
        ),
        line_boom_bell_gain: drum_buss_macro_line(lin_value(boom.bell_db, -30.0, 30.0) as f64, g0, lin_value(boom_top.bell_db, -30.0, 30.0), boom_amount),
        line_boom_cut_hz: drum_buss_macro_line(log_value(boom.cut_hz, 10.0, 30000.0) as f64, log_value(10.0, 10.0, 30000.0), log_value(boom_top.cut_hz, 10.0, 30000.0), boom_amount),
        line_boom_freq_hz: drum_buss_macro_line(log_value(boom.hz, 10.0, 30000.0) as f64, log_value(30.0, 10.0, 30000.0), log_value(90.0, 10.0, 30000.0), drum_buss_boom_freq_macro(boom.hz)),
    }
}

/// EQ Three -> Prism as data (crossover hz are Live's, clamped/swapped; Prism's own crossover
/// control law lives with the Prism port). `solo` is set only when a band is dead, `output_value`
/// only when every band is off (Prism's lowest output, 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqThreePlan {
    pub lo_hz: f64,
    pub hi_hz: f64,
    pub slope_db: i32,
    pub band_level_db: [f64; 3],
    pub band_level_value: [f32; 3],
    pub sounds: [bool; 3],
    pub alive: i32,
    pub solo: Option<[f32; 3]>,
    pub clamped: bool,
    pub output_value: Option<f32>,
    pub mix_value: f32,
}
pub fn eq_three_plan(gains: [f64; 3], on: [bool; 3], freq_lo: f64, freq_hi: f64, slope_manual: f64) -> EqThreePlan {
    let mut lo = freq_lo.clamp(30.0, 18000.0);
    let mut hi = freq_hi.clamp(30.0, 18000.0);
    if hi < lo {
        std::mem::swap(&mut lo, &mut hi);
    }
    let mut sounds = [false; 3];
    let mut band_level_db = [0.0; 3];
    let mut band_level_value = [0.0f32; 3];
    let mut clamped = false;
    for b in 0..3 {
        sounds[b] = on[b] && !is_floor_gain(gains[b]);
        band_level_db[b] = db_of_gain(gains[b]);
        band_level_value[b] = eq_three_band_level_value(gains[b]);
        clamped = clamped || (band_level_db[b] < -30.0 && !is_floor_gain(gains[b]));
    }
    let alive = sounds.iter().filter(|s| **s).count() as i32;
    EqThreePlan {
        lo_hz: lo,
        hi_hz: hi,
        slope_db: eq_three_slope_db(slope_manual),
        band_level_db,
        band_level_value,
        sounds,
        alive,
        solo: if alive < 3 { Some(sounds.map(|s| if s { 1.0 } else { 0.0 })) } else { None },
        clamped,
        output_value: if alive == 0 { Some(0.0) } else { None },
        mix_value: 1.0,
    }
}

/// Hybrid Reverb's impulse response and its shaping (`shapeImpulse`): stretch by resampling
/// (linear), a linear attack fade-in, an exponential fall to -60 dB at the decay time
/// (>=19.99 s = whole file), cut off below -90 dB.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpulseAudio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f64,
}
pub fn shape_impulse(ir: &mut ImpulseAudio, attack_sec: f64, decay_sec: f64, size: f64) {
    if ir.l.is_empty() || ir.rate <= 0.0 {
        return;
    }
    if size > 0.0 && (size - 1.0).abs() > 1.0e-3 {
        let n = ((ir.l.len() as f64 * size).round()).max(1.0) as usize;
        for ch in [&mut ir.l, &mut ir.r] {
            let mut s = vec![0.0f32; n];
            for (i, out) in s.iter_mut().enumerate() {
                let x = i as f64 / size;
                let k = x as usize;
                let f = (x - k as f64) as f32;
                let a = if k < ch.len() { ch[k] } else { 0.0 };
                let c = if k + 1 < ch.len() { ch[k + 1] } else { 0.0 };
                *out = a + (c - a) * f;
            }
            *ch = s;
        }
    }
    let attack = attack_sec.max(0.0) * ir.rate;
    let fall = if decay_sec < 19.99 { decay_sec.max(0.001) * ir.rate } else { 0.0 };
    for i in 0..ir.l.len() {
        let mut g = 1.0;
        if attack > 1.0 && (i as f64) < attack {
            g *= i as f64 / attack;
        }
        if fall > 0.0 {
            g *= 10f64.powf(-3.0 * i as f64 / fall);
        }
        ir.l[i] = (ir.l[i] as f64 * g) as f32;
        if i < ir.r.len() {
            ir.r[i] = (ir.r[i] as f64 * g) as f32;
        }
    }
    if fall > 0.0 {
        let keep = (1.5 * fall).ceil() as usize;
        if keep < ir.l.len() {
            ir.l.truncate(keep);
            ir.r.truncate(keep);
        }
    }
}
/// decodeImpulse: a RIFF/WAVE impulse through the Convolver's reader (its WAVE branch), or an
/// AIFF/AIFC file read big-endian here. Mono duplicates to both channels; nothing else plays.
/// (A RIFF that is not WAVE would fall to the Convolver's WavPack reader in the C++; WavPack
/// impulses are read by lynx-formats-d's reader, so they return None here.)
pub fn decode_impulse(bytes: &[u8]) -> Option<ImpulseAudio> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" {
        let a = decode_wave_impulse(bytes)?;
        if a.l.is_empty() {
            return None;
        }
        let r = if a.r.is_empty() { a.l.clone() } else { a.r };
        return Some(ImpulseAudio { l: a.l, r, rate: a.rate });
    }
    decode_aiff_impulse(bytes)
}
fn decode_wave_impulse(b: &[u8]) -> Option<ImpulseAudio> {
    if !(b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE") {
        return None;
    }
    let u16le = |o: usize| b[o] as u16 | (b[o + 1] as u16) << 8;
    let u32le = |o: usize| (b[o] as u32) | (b[o + 1] as u32) << 8 | (b[o + 2] as u32) << 16 | (b[o + 3] as u32) << 24;
    let (mut tag, mut channels, mut bits) = (0i32, 0i32, 0i32);
    let mut rate = 0.0f64;
    let mut data: Option<(usize, usize)> = None;
    let mut o = 12usize;
    while o + 8 <= b.len() {
        let n = u32le(o + 4) as usize;
        if &b[o..o + 4] == b"fmt " && o + 8 + 16 <= b.len() {
            tag = u16le(o + 8) as i32;
            channels = u16le(o + 10) as i32;
            rate = u32le(o + 12) as f64;
            bits = u16le(o + 22) as i32;
            if tag == 0xfffe && n >= 40 && o + 8 + 26 <= b.len() {
                tag = u16le(o + 8 + 24) as i32;
            }
        } else if &b[o..o + 4] == b"data" {
            data = Some((o + 8, n.min(b.len() - (o + 8))));
        }
        o += 8 + n + (n & 1);
    }
    let (data_at, data_size) = data?;
    if channels <= 0 || rate <= 0.0 || bits <= 0 {
        return None;
    }
    let bytes_per = (bits / 8) as usize;
    if bytes_per == 0 || !((tag == 1 && bytes_per <= 4) || (tag == 3 && (bytes_per == 4 || bytes_per == 8))) {
        return None;
    }
    let frames = data_size / (bytes_per * channels as usize);
    let sample = |p: usize| -> f32 {
        if tag == 3 {
            if bytes_per == 4 {
                f32::from_le_bytes(b[p..p + 4].try_into().unwrap())
            } else {
                f64::from_le_bytes(b[p..p + 8].try_into().unwrap()) as f32
            }
        } else {
            match bytes_per {
                1 => (b[p] as i32 - 128) as f32 * (1.0 / 128.0),
                2 => (u16le(p) as i16) as f32 * (1.0 / 32768.0),
                3 => {
                    let mut v = b[p] as i32 | (b[p + 1] as i32) << 8 | (b[p + 2] as i32) << 16;
                    if v & 0x800000 != 0 {
                        v -= 0x1000000;
                    }
                    v as f32 * (1.0 / 8388608.0)
                }
                _ => {
                    let v = i32::from_le_bytes(b[p..p + 4].try_into().unwrap());
                    (v as f64 * (1.0 / 2147483648.0)) as f32
                }
            }
        }
    };
    let mut out = ImpulseAudio { l: Vec::with_capacity(frames), r: Vec::with_capacity(frames), rate };
    for i in 0..frames {
        let p = data_at + i * bytes_per * channels as usize;
        let l = sample(p);
        out.l.push(l);
        out.r.push(if channels > 1 { sample(p + bytes_per) } else { l });
    }
    Some(out)
}
fn decode_aiff_impulse(b: &[u8]) -> Option<ImpulseAudio> {
    if b.len() < 12 || &b[0..4] != b"FORM" || !(&b[8..12] == b"AIFF" || &b[8..12] == b"AIFC") {
        return None;
    }
    let be16 = |o: usize| ((b[o] as u16) << 8 | b[o + 1] as u16) as i16 as i32;
    let be32 = |o: usize| ((b[o] as u32) << 24) | ((b[o + 1] as u32) << 16) | ((b[o + 2] as u32) << 8) | b[o + 3] as u32;
    let (mut channels, mut bits) = (0i32, 0i32);
    let mut frames = 0u32;
    let mut rate = 0.0f64;
    let mut compression: &[u8; 4] = b"NONE";
    let (mut data, mut data_end) = (0usize, 0usize);
    let mut o = 12usize;
    while o + 8 <= b.len() {
        let size = be32(o + 4) as usize;
        let body = o + 8;
        if body + size > b.len() {
            break;
        }
        if &b[o..o + 4] == b"COMM" && size >= 18 {
            channels = be16(body);
            frames = be32(body + 2);
            bits = be16(body + 6);
            let exponent = (((b[body + 8] & 0x7f) as i32) << 8) | b[body + 9] as i32;
            let mut mantissa = 0u64;
            for k in 0..8 {
                mantissa = (mantissa << 8) | b[body + 10 + k] as u64;
            }
            rate = (mantissa as f64) * 2f64.powi(exponent - 16383 - 63);
            if size >= 22 {
                compression = b[body + 18..body + 22].try_into().unwrap();
            }
        } else if &b[o..o + 4] == b"SSND" && size >= 8 {
            data = body + 8 + be32(body) as usize;
            data_end = body + size;
        }
        o = body + size + (size & 1);
    }
    let little = compression == b"sowt";
    let as_float = compression == b"fl32" || compression == b"FL32";
    if as_float {
        bits = 32;
    }
    if channels < 1
        || frames == 0
        || rate <= 0.0
        || data == 0
        || data > data_end
        || (!little && !as_float && compression != b"NONE")
        || !matches!(bits, 8 | 16 | 24 | 32)
    {
        return None;
    }
    let bytes_per = (bits / 8) as usize;
    let count = (frames as usize).min((data_end - data) / (bytes_per * channels as usize));
    let mut out = ImpulseAudio { l: vec![0.0; count], r: vec![0.0; count], rate };
    for i in 0..count {
        for c in 0..(channels.min(2) as usize) {
            let at = data + (i * channels as usize + c) * bytes_per;
            let mut u = 0u32;
            for k in 0..bytes_per {
                u = (u << 8) | b[at + if little { bytes_per - 1 - k } else { k }] as u32;
            }
            let v = if as_float {
                f32::from_bits(u)
            } else {
                let shift = 32 - bits;
                (((u << shift) as i32) as f64 / 2147483648.0) as f32
            };
            if c == 0 {
                out.l[i] = v;
            } else {
                out.r[i] = v;
            }
        }
    }
    if channels == 1 {
        out.r = out.l.clone();
    }
    Some(out)
}
/// A float WAV (tag 3, 32-bit) from planar channels, as FlSamplers' makeWavFloat writes it:
/// empty channel list -> empty; frame count from the first channel, shorter channels zero-padded.
pub fn make_wav_float(channels: &[Vec<f32>], sample_rate: i32) -> Vec<u8> {
    if channels.is_empty() {
        return Vec::new();
    }
    let count = channels[0].len();
    let n = channels.len() as u16;
    let bytes = (count * channels.len() * 4) as u32;
    let mut wav = Vec::with_capacity(44 + bytes as usize);
    let u32le = |wav: &mut Vec<u8>, v: u32| wav.extend(v.to_le_bytes());
    let u16le = |wav: &mut Vec<u8>, v: u16| wav.extend(v.to_le_bytes());
    wav.extend(b"RIFF");
    u32le(&mut wav, 36 + bytes);
    wav.extend(b"WAVE");
    wav.extend(b"fmt ");
    u32le(&mut wav, 16);
    u16le(&mut wav, 3);
    u16le(&mut wav, n);
    u32le(&mut wav, sample_rate as u32);
    u32le(&mut wav, (sample_rate as u32).wrapping_mul(n as u32).wrapping_mul(4));
    u16le(&mut wav, n.wrapping_mul(4));
    u16le(&mut wav, 32);
    wav.extend(b"data");
    u32le(&mut wav, bytes);
    for i in 0..count {
        for ch in channels {
            let v = if i < ch.len() { ch[i] } else { 0.0 };
            wav.extend(v.to_le_bytes());
        }
    }
    wav
}
fn put_i(b: &mut Vec<u8>, v: i32) {
    b.extend(v.to_le_bytes());
}
fn put_d(b: &mut Vec<u8>, v: f64) {
    b.extend(v.to_le_bytes());
}
fn put_f(b: &mut Vec<u8>, v: f32) {
    b.extend(v.to_le_bytes());
}
/// A flat FL envelope map (two points at `level`, version/span as the Convolver decodes them).
pub fn convolver_flat_map(b: &mut Vec<u8>, version: i32, span: f64, level: f64) {
    put_i(b, version);
    put_i(b, 3);
    put_i(b, 2);
    put_d(b, 0.0);
    put_d(b, level);
    put_f(b, 0.0);
    put_i(b, 0);
    put_d(b, span);
    put_d(b, level);
    put_f(b, 0.0);
    put_i(b, 0x0200_0000);
    put_i(b, 0);
    for _ in 0..4 {
        put_i(b, -1);
    }
}
/// The Convolver's four slot parameters (dry, wet, input separation, wet separation) as normalised
/// values from their raw ints over ranges 0..1000, 0..1000, -1000..1000, -1000..1000.
pub const CONVOLVER_PARAM_RANGES: [(i32, i32); 4] = [(0, 1000), (0, 1000), (-1000, 1000), (-1000, 1000)];
pub fn convolver_to_params(raw: [i32; 4]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for k in 0..4 {
        let (lo, hi) = CONVOLVER_PARAM_RANGES[k];
        out[k] = (raw[k].clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
    }
    out
}
pub fn convolver_from_params(params: [f32; 4]) -> [i32; 4] {
    let mut out = [0i32; 4];
    for k in 0..4 {
        let (lo, hi) = CONVOLVER_PARAM_RANGES[k];
        out[k] = lo + (params[k].clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round() as i32;
    }
    out
}
/// The slot blob: "LXCV" + version 1 + FL state + impulse-response file bytes (empty when embedded).
pub fn convolver_pack_blob(fl_state: &[u8], ir_file: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(16 + fl_state.len() + ir_file.len());
    b.extend(b"LXCV");
    b.extend(1u32.to_le_bytes());
    b.extend((fl_state.len() as u32).to_le_bytes());
    b.extend(fl_state);
    b.extend((ir_file.len() as u32).to_le_bytes());
    b.extend(ir_file);
    b
}
pub fn convolver_unpack_blob(blob: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if blob.len() < 16 || &blob[0..4] != b"LXCV" || u32::from_le_bytes(blob[4..8].try_into().unwrap()) != 1 {
        return None;
    }
    let u32le = |o: usize| u32::from_le_bytes(blob[o..o + 4].try_into().unwrap()) as usize;
    let n1 = u32le(8);
    if blob.len() < 12 + n1 + 4 {
        return None;
    }
    let n2 = u32le(12 + n1);
    if blob.len() < 16 + n1 + n2 {
        return None;
    }
    Some((blob[12..12 + n1].to_vec(), blob[16 + n1..16 + n1 + n2].to_vec()))
}
/// convolverSlotOf's state (before packBlob): a version-15 Fruity Convolver state - dry 0, wet
/// 1000 (unity), no separation; the embedded WAV; a neutral editor header; four flat time
/// envelopes and a flat EQ curve; the normalise flag; the knobs page (pre-delay, blend 0,
/// speed 0, EQ amount 1000).
pub fn convolver_fl_state(ir: &ImpulseAudio, predelay_ms: f64, normalise: bool) -> Vec<u8> {
    let wav = make_wav_float(&[ir.l.clone(), ir.r.clone()], ir.rate.round() as i32);
    let mut s = Vec::new();
    put_i(&mut s, 0xf0003);
    for v in [0, 1000, 0, 0] {
        put_i(&mut s, v);
    }
    s.push(0);
    s.push(0);
    put_i(&mut s, wav.len() as i32);
    s.extend(&wav);
    let secs = ir.l.len() as f64 / ir.rate;
    put_d(&mut s, -1.0);
    put_d(&mut s, -1.0);
    put_d(&mut s, 0.0);
    put_d(&mut s, secs);
    put_f(&mut s, 0.02);
    for _ in 0..4 {
        convolver_flat_map(&mut s, 6, secs, 0.5);
    }
    convolver_flat_map(&mut s, 3, 1.0, 0.5);
    s.push(0);
    s.push(0);
    s.push(1);
    s.push(if normalise { 1 } else { 0 });
    put_i(&mut s, 0);
    let pre = convolver_predelay_value(predelay_ms);
    for v in [0, pre, 0, 0, 1000] {
        put_i(&mut s, v);
    }
    s
}
/// convolverSlotOf as (normalised params, packed blob): dry off, wet unity, separations centred.
pub fn convolver_slot_state(ir: &ImpulseAudio, predelay_ms: f64, normalise: bool) -> ([f32; 4], Vec<u8>) {
    (convolver_to_params([0, 1000, 0, 0]), convolver_pack_blob(&convolver_fl_state(ir, predelay_ms, normalise), &[]))
}
/// The convolver pre-delay control for a pre-delay in ms: ((7^x - 1) * 83.33 ms), x in 0..1000.
pub fn convolver_predelay_value(predelay_ms: f64) -> i32 {
    (1000.0 * (1.0 + predelay_ms.clamp(0.0, 500.0) / 83.333333333333329).ln() / 7f64.ln()).round().clamp(0.0, 1000.0) as i32
}
/// Atrium's decay control for a decay in seconds: skewInverse(sec, 0.1, 100, 5.717).
pub fn atrium_decay_value(sec: f64) -> f32 {
    unit(((sec - 0.1) / 99.9).clamp(0.0, 1.0).powf(1.0 / 5.717))
}
/// Hybrid's stereo width matrix entries (live utility width only): (ll, rl, lr, rr).
pub fn hybrid_width_matrix(width: f64) -> (f64, f64, f64, f64) {
    let mut u = LiveUtility::default();
    u.width = width;
    let m = utility_matrix(&u);
    (m.ll, m.rl, m.lr, m.rr)
}

/// Hybrid Reverb's saved controls (the translator's `manual` defaults; Eq peaks 700/1500 Hz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HybridInput {
    pub routing: i32,
    pub algorithm: i32,
    pub dry_wet: f64,
    pub blend: f64,
    pub predelay_synced: bool,
    pub predelay_seconds: f64,
    pub predelay_sixteenths: f64,
    pub has_impulse: bool,
    pub decay: f64,
    pub size: f64,
    pub damping: f64,
    pub diffusion: f64,
    pub modulation: f64,
    pub pitch_shift: f64,
    pub shimmer: f64,
    pub bass_multiplier: f64,
    pub bass_crossover: f64,
    pub prism_low_multiplier: f64,
    pub prism_high_multiplier: f64,
    pub prism_crossover: f64,
    pub eq_on: bool,
    pub eq_pre_algo: bool,
    pub eq_low_type: i32,
    pub eq_low_hz: f64,
    pub eq_low_gain: f64,
    pub eq_low_slope: i32,
    pub eq_high_type: i32,
    pub eq_high_hz: f64,
    pub eq_high_gain: f64,
    pub eq_high_slope: i32,
    pub eq_peak1_gain: f64,
    pub eq_peak1_hz: f64,
    pub eq_peak1_q: f64,
    pub eq_peak2_gain: f64,
    pub eq_peak2_hz: f64,
    pub eq_peak2_q: f64,
    pub stereo_width: f64,
    pub width_macro_on: bool,
    pub send: f64,
}
impl Default for HybridInput {
    fn default() -> Self {
        Self {
            routing: 0,
            algorithm: 0,
            dry_wet: 1.0,
            blend: 0.5,
            predelay_synced: false,
            predelay_seconds: 0.01,
            predelay_sixteenths: 2.0,
            has_impulse: false,
            decay: 3.5,
            size: 0.5,
            damping: 0.5,
            diffusion: 1.0,
            modulation: 0.5,
            pitch_shift: 12.0,
            shimmer: 0.5,
            bass_multiplier: 1.0,
            bass_crossover: 440.0,
            prism_low_multiplier: 1.0,
            prism_high_multiplier: 1.0,
            prism_crossover: 800.0,
            eq_on: true,
            eq_pre_algo: false,
            eq_low_type: 0,
            eq_low_hz: 80.0,
            eq_low_gain: 1.0,
            eq_low_slope: 4,
            eq_high_type: 0,
            eq_high_hz: 12000.0,
            eq_high_gain: 1.0,
            eq_high_slope: 4,
            eq_peak1_gain: 1.0,
            eq_peak1_hz: 700.0,
            eq_peak1_q: 0.7071,
            eq_peak2_gain: 1.0,
            eq_peak2_hz: 1500.0,
            eq_peak2_q: 0.7071,
            stereo_width: 1.0,
            width_macro_on: false,
            send: 1.0,
        }
    }
}
/// The algorithm half as data: Halo for Shimmer, Atrium otherwise (Prism's multipliers ride
/// Atrium's bass/high controls; unused fields are 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HybridAlgoPlan {
    pub halo: bool,
    pub decay_value: f32,     // Atrium decay control, or Halo size control when halo
    pub predelay_value: f32,  // Atrium only: 0 in serial with convolution
    pub size_value: f64,      // Atrium size
    pub shift_value: f64,     // Halo only: (shift+12)/24
    pub feedback: f64,        // Halo only: the shimmer amount
    pub diffusion_value: f64, // Halo p3 / Atrium p18
    pub modulation_value: f64,
    pub high_mult_value: f64, // Atrium p11 (1-damping, or Prism's high multiplier); Halo p6 = 1-0.8*damping
    pub bass_value: f32,      // Dark Hall bass multiplier / Prism low multiplier, else 0
    pub bass_crossover_value: f32,
    pub prism_crossover_value: f32, // Prism only: crossover on the 100..15000 law
}
/// Hybrid Reverb as data. None = convolution-only routing with no impulse file on this machine
/// (the C++ translator returns false there and the importer lists the device).
#[derive(Clone, Debug, PartialEq)]
pub struct HybridPlan {
    pub routing: HybridRouting,
    pub algorithm_name: &'static str,
    pub use_algo: bool,
    pub use_convo: bool,
    pub predelay_ms: f64,
    pub predelay_clamped: bool,
    pub dry_wet: f64,
    pub blend: f64,
    pub send: f64,
    pub algo: HybridAlgoPlan,
    pub eq_bands: Vec<FacetBandPlan>,
    pub eq_used: bool,
    pub eq_pre_algo: bool,
    pub width: f64,
    pub width_on: bool,
    pub width_matrix: (f64, f64, f64, f64),
    pub decay_macro_place: f64, // (decay-0.1)/59.9
}
pub fn hybrid_plan(input: &HybridInput, bpm: f64) -> Option<HybridPlan> {
    let routing = HybridRouting::from_index(input.routing.clamp(0, 3));
    let algorithm = HybridAlgorithm::from_index(input.algorithm.clamp(0, 4));
    let use_algo = routing != HybridRouting::Convolution;
    let mut use_convo = routing != HybridRouting::Algorithm;
    if use_convo && !input.has_impulse {
        if routing == HybridRouting::Convolution {
            return None;
        }
        use_convo = false;
    }
    let raw_predelay = hybrid_predelay_ms(input.predelay_synced, input.predelay_seconds, input.predelay_sixteenths, bpm);
    let predelay_ms = raw_predelay.min(500.0);
    let decay = input.decay.clamp(0.1, 60.0);
    let size = input.size.clamp(0.0, 1.0);
    let damping = input.damping.clamp(0.0, 1.0);
    let diffusion = input.diffusion.clamp(0.0, 1.0);
    let modulation = input.modulation.clamp(0.0, 1.0);
    let halo = algorithm == HybridAlgorithm::Shimmer;
    let algo = if halo {
        let shift = input.pitch_shift.clamp(-12.0, 12.0);
        let fb = input.shimmer.clamp(0.0, 1.0);
        HybridAlgoPlan {
            halo: true,
            decay_value: halo_size_for_decay(decay, fb, shift, diffusion),
            predelay_value: 0.0,
            size_value: 0.0,
            shift_value: (shift + 12.0) / 24.0,
            feedback: fb,
            diffusion_value: diffusion,
            modulation_value: modulation,
            high_mult_value: 1.0 - 0.8 * damping,
            bass_value: 0.0,
            bass_crossover_value: 0.0,
            prism_crossover_value: 0.0,
        }
    } else {
        let (bass_value, bass_crossover_value, high_mult_value, prism_crossover_value) = match algorithm {
            HybridAlgorithm::DarkHall => (lin_value(input.bass_multiplier, 0.5, 2.0), lin_value(input.bass_crossover, 100.0, 10000.0), 1.0 - damping, 0.0),
            HybridAlgorithm::Prism => (
                lin_value(input.prism_low_multiplier, 0.5, 2.0),
                lin_value(input.prism_crossover, 100.0, 10000.0),
                lin_value(input.prism_high_multiplier, 0.1, 1.0) as f64,
                lin_value(input.prism_crossover, 100.0, 15000.0),
            ),
            _ => (0.0, 0.0, 1.0 - damping, 0.0),
        };
        HybridAlgoPlan {
            halo: false,
            decay_value: atrium_decay_value(decay),
            predelay_value: if routing == HybridRouting::Serial && use_convo { 0.0 } else { lin_value(predelay_ms, 0.0, 500.0) },
            size_value: size,
            shift_value: 0.0,
            feedback: 0.0,
            diffusion_value: diffusion,
            modulation_value: modulation,
            high_mult_value,
            bass_value,
            bass_crossover_value,
            prism_crossover_value,
        }
    };
    let mut eq_bands = Vec::new();
    if input.eq_on {
        use FacetPlanShape::*;
        let edge = |bands: &mut Vec<FacetBandPlan>, band: i32, ty: i32, hz: f64, gain: f64, slope: i32, low: bool| {
            let shelf = ty == 1;
            let db = db_of_gain(gain);
            if shelf && db.abs() < 0.01 {
                return;
            }
            bands.push(if shelf {
                facet_band_plan(band, if low { LowShelf } else { HighShelf }, hz, db, 0.7071, 12)
            } else {
                facet_band_plan(band, if low { LowCut } else { HighCut }, hz, 0.0, 0.7071, hybrid_eq_slope_db(slope))
            });
        };
        edge(&mut eq_bands, 0, input.eq_low_type, input.eq_low_hz, input.eq_low_gain, input.eq_low_slope, true);
        edge(&mut eq_bands, 3, input.eq_high_type, input.eq_high_hz, input.eq_high_gain, input.eq_high_slope, false);
        for (band, gain, hz, q) in [
            (1, input.eq_peak1_gain, input.eq_peak1_hz, input.eq_peak1_q),
            (2, input.eq_peak2_gain, input.eq_peak2_hz, input.eq_peak2_q),
        ] {
            let db = db_of_gain(gain);
            if db.abs() >= 0.01 {
                eq_bands.push(facet_band_plan(band, Bell, hz, db, q, 12));
            }
        }
    }
    let width = input.stereo_width.clamp(0.0, 2.0);
    Some(HybridPlan {
        routing,
        algorithm_name: ["Dark Hall", "Quartz", "Shimmer", "Tides", "Prism"][input.algorithm.clamp(0, 4) as usize],
        use_algo,
        use_convo,
        predelay_ms,
        predelay_clamped: raw_predelay > 500.0,
        dry_wet: input.dry_wet.clamp(0.0, 1.0),
        blend: input.blend.clamp(0.0, 1.0),
        send: input.send.clamp(0.0, 1.0),
        algo,
        eq_used: !eq_bands.is_empty(),
        eq_bands,
        eq_pre_algo: input.eq_pre_algo,
        width,
        width_on: (width - 1.0).abs() > 1.0e-3 || input.width_macro_on,
        width_matrix: hybrid_width_matrix(width),
        decay_macro_place: (decay - 0.1) / 59.9,
    })
}

// ---- lot 5: Erosion -> Corrode laws -----------------------------------------------------------------------------------
/// Corrode's frequency control for a Hz value (20 Hz..18 kHz log).
pub fn corrode_frequency_value(hz: f64) -> f32 {
    unit((hz.max(1.0) / 20.0).ln() / 900f64.ln())
}
/// Corrode's width control for a width in octaves (0.1..2.5).
pub fn corrode_width_value(oct: f64) -> f32 {
    unit((oct - 0.1) / 2.4)
}
/// Corrode's sine peak depth in µs at Amount 1.
pub const CORRODE_SINE_PEAK_US: f64 = 158.0;
/// Corrode's noise rms depth in µs at Amount 1, Width 0.5.
pub const CORRODE_NOISE_RMS_US: f64 = 81.0;
pub fn corrode_sine_depth_us(amount: f64) -> f64 {
    CORRODE_SINE_PEAK_US * amount.clamp(0.0, 1.0)
}
/// The noise depth's growth exponent with Width, flattening towards high frequencies [FITTED].
pub fn corrode_width_exponent(hz: f64) -> f64 {
    (0.771 - 0.103 * hz.max(20.0).log10()).clamp(0.2, 0.65)
}
pub fn corrode_noise_depth_us(amount: f64, width_octaves: f64, hz: f64) -> f64 {
    CORRODE_NOISE_RMS_US * amount.clamp(0.0, 1.0) * (width_octaves.max(0.05) / 0.5).powf(corrode_width_exponent(hz))
}
/// Legacy Erosion's Amplitude (0..200) as Corrode Amount for its sine (0.81 µs per unit) [MEASURED].
pub fn legacy_sine_amount(amplitude: f64) -> f64 {
    (amplitude * 0.81 / CORRODE_SINE_PEAK_US).clamp(0.0, 1.0)
}
/// Legacy Erosion's Amplitude as Corrode Amount for its noise (0.34 µs rms per unit at Width 0.3) [MEASURED].
pub fn legacy_noise_amount(amplitude: f64, hz: f64) -> f64 {
    let rms = 0.34 * amplitude.clamp(0.0, 200.0);
    (rms / corrode_noise_depth_us(1.0, 0.3, hz)).clamp(0.0, 1.0)
}
/// The band pass's output variance for unit white noise (Lyapunov closed form, Cramer's rule):
/// the noise is scaled by 1/sqrt of this so it has unit rms at any Frequency/Width.
pub fn biquad_noise_gain(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> f64 {
    fn det3(q: [[f64; 3]; 3]) -> f64 {
        q[0][0] * (q[1][1] * q[2][2] - q[1][2] * q[2][1]) - q[0][1] * (q[1][0] * q[2][2] - q[1][2] * q[2][0])
            + q[0][2] * (q[1][0] * q[2][1] - q[1][1] * q[2][0])
    }
    let (av, bv) = (-a1, -a2); // A = [[-a1, 1], [-a2, 0]]
    let (b_0, b_1) = (b1 - a1 * b0, b2 - a2 * b0);
    let m = [
        [1.0 - av * av, -2.0 * av, -1.0],
        [-av * bv, 1.0 - bv, 0.0],
        [-bv * bv, 0.0, 1.0],
    ];
    let r = [b_0 * b_0, b_0 * b_1, b_1 * b_1];
    let d = det3(m);
    if d.abs() < 1.0e-300 {
        return 1.0;
    }
    let mut mx = m;
    for i in 0..3 {
        mx[i][0] = r[i];
    }
    (det3(mx) / d + b0 * b0).max(1.0e-12)
}
/// Erosion (either generation) on Corrode as data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErosionPlan {
    pub legacy: bool,
    pub mode: i32, // legacy only: 0 noise, 1 wide noise, 2 sine
    pub amount_value: f32,
    pub frequency_value: f32,
    pub width_value: f32,
    pub noise_value: f32,
    pub stereo_value: f32,
    pub stereo_partial: bool, // new gen, stereo strictly between the ends (note in the report)
}
pub fn erosion_legacy_plan(mode: i32, hz: f64, amplitude: f64, band_q: f64) -> ErosionPlan {
    let mode = mode.clamp(0, 2);
    let clamped_hz = hz.clamp(20.0, 18000.0);
    ErosionPlan {
        legacy: true,
        mode,
        amount_value: if mode == 2 { legacy_sine_amount(amplitude) as f32 } else { legacy_noise_amount(amplitude, clamped_hz) as f32 },
        frequency_value: corrode_frequency_value(hz),
        width_value: corrode_width_value(band_q),
        noise_value: if mode == 2 { 0.0 } else { 1.0 },
        stereo_value: if mode == 1 { 1.0 } else { 0.0 },
        stereo_partial: false,
    }
}
pub fn erosion2_plan(amount: f64, hz: f64, filter_width: f64, noise_blend: f64, stereo_width: f64) -> ErosionPlan {
    let stereo = stereo_width.clamp(0.0, 1.0);
    ErosionPlan {
        legacy: false,
        mode: 0,
        amount_value: amount.clamp(0.0, 1.0) as f32,
        frequency_value: corrode_frequency_value(hz),
        width_value: corrode_width_value(filter_width),
        noise_value: noise_blend.clamp(0.0, 1.0) as f32,
        stereo_value: stereo as f32,
        stereo_partial: stereo > 0.001 && stereo < 0.999,
    }
}

// ---- lot 5: Vinyl Distortion -> Platter -----------------------------------------------------------------------------------
/// Platter's band-frequency control (50 Hz..18 kHz log).
pub fn platter_band_hz_value(hz: f64) -> f32 {
    unit((hz.max(1.0) / 50.0).ln() / 360f64.ln())
}
/// Platter's band-width control (Q 0.1..3 linear).
pub fn platter_band_q_value(q: f64) -> f32 {
    unit((q - 0.1) / 2.9)
}
/// Vinyl Distortion's saved controls (the translator's fallbacks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VinylInput {
    pub gain1: f64,
    pub band_freq1: f64,
    pub band_q1: f64,
    pub gain2: f64,
    pub band_freq2: f64,
    pub band_q2: f64,
    pub drive: f64,
    pub soft_hard: f64,
    pub normal_mono: f64,
    pub crackle_density: f64,
    pub crackle_volume: f64,
    pub band1_on: bool,
    pub band2_on: bool,
}
impl Default for VinylInput {
    fn default() -> Self {
        Self {
            gain1: 0.5,
            band_freq1: 1000.0,
            band_q1: 3.0,
            gain2: 0.5,
            band_freq2: 684.0,
            band_q2: 0.32,
            drive: 0.0,
            soft_hard: 0.0,
            normal_mono: 0.0,
            crackle_density: 10.0,
            crackle_volume: 0.0,
            band1_on: true,
            band2_on: true,
        }
    }
}
/// Vinyl Distortion on Platter as data (named controls, no slot indices).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VinylPlan {
    pub tracing_drive: f32,
    pub tracing_freq_value: f32,
    pub tracing_width_value: f32,
    pub pinch_drive: f32,
    pub pinch_freq_value: f32,
    pub pinch_width_value: f32,
    pub drive: f32,
    pub hard: f32,
    pub mono: f32,
    pub crackle_density_value: f32,
    pub crackle_volume: f32,
    pub tracing_on: bool,
    pub pinch_on: bool,
    pub crackle_note: bool, // CracleVolume > 0: the report lists the texture approximation
}
pub fn vinyl_plan(input: &VinylInput) -> VinylPlan {
    let on_off = |x: f64| if x >= 0.5 { 1.0 } else { 0.0 };
    VinylPlan {
        tracing_drive: unit(input.gain1),
        tracing_freq_value: platter_band_hz_value(input.band_freq1),
        tracing_width_value: platter_band_q_value(input.band_q1),
        pinch_drive: unit(input.gain2),
        pinch_freq_value: platter_band_hz_value(input.band_freq2),
        pinch_width_value: platter_band_q_value(input.band_q2),
        drive: unit(input.drive),
        hard: on_off(input.soft_hard),
        mono: on_off(input.normal_mono),
        crackle_density_value: unit(input.crackle_density / 50.0),
        crackle_volume: unit(input.crackle_volume),
        tracing_on: input.band1_on,
        pinch_on: input.band2_on,
        crackle_note: input.crackle_volume > 0.0,
    }
}

// ---- lot 5: Looper ---------------------------------------------------------------------------------------------------------
/// Looper's slot: Monitor 1/2 (record/muted while holding no loop) -> muted Utility;
/// Monitor 0/3 pass the input -> empty Edison slot recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooperKind {
    UtilityMuted,
    Edison,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooperPlan {
    pub monitor: i32,
    pub kind: LooperKind,
    pub loop_only_dropped: bool, // Reverse on, |Pitch| > 0.01 or Feedback < 0.999 (act on the loop only)
}
pub fn looper_plan(monitor: i32, reverse: bool, pitch: f64, feedback: f64) -> LooperPlan {
    let monitor = monitor.clamp(0, 3);
    LooperPlan {
        monitor,
        kind: if monitor == 1 || monitor == 2 { LooperKind::UtilityMuted } else { LooperKind::Edison },
        loop_only_dropped: reverse || pitch.abs() > 0.01 || feedback < 0.999,
    }
}

// ---- lot 5: Corpus -> Soundboard -------------------------------------------------------------------------------------------
/// Soundboard's object kinds, in kindValue order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundboardKind {
    Beam,
    Marimba,
    String,
    Membrane,
    Plate,
    Pipe,
    Tube,
}
impl SoundboardKind {
    pub fn from_index(i: i32) -> Self {
        match i.clamp(0, 6) {
            0 => Self::Beam,
            1 => Self::Marimba,
            2 => Self::String,
            3 => Self::Membrane,
            4 => Self::Plate,
            5 => Self::Pipe,
            _ => Self::Tube,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Beam => "Beam",
            Self::Marimba => "Marimba",
            Self::String => "String",
            Self::Membrane => "Membrane",
            Self::Plate => "Plate",
            Self::Pipe => "Pipe",
            Self::Tube => "Tube",
        }
    }
}
pub fn soundboard_kind_value(kind: SoundboardKind) -> f32 {
    kind as i32 as f32 / 6.0
}
pub fn soundboard_kind_of(value: f32) -> SoundboardKind {
    SoundboardKind::from_index((value.clamp(0.0, 1.0) as f64 * 6.0).round() as i32)
}
pub fn soundboard_quality_value(q: i32) -> f32 {
    (q.clamp(0, 3) as f32) / 3.0
}
pub fn soundboard_bipolar_value(x: f64) -> f32 {
    unit((x + 1.0) * 0.5)
}
pub fn soundboard_filter_hz_value(hz: f64) -> f32 {
    unit((hz.max(1.0) / 50.0).ln() / 360f64.ln())
}
pub fn soundboard_filter_octaves_value(oct: f64) -> f32 {
    unit((oct - 0.5) / 8.5)
}
/// Soundboard's Tune: the first mode's Hz, log-linear between the measured knots.
pub fn soundboard_tune_hz(value: f32) -> f64 {
    const AT: [f64; 7] = [0.0, 0.125, 0.25, 0.375, 0.5, 0.75, 1.0];
    const HZ: [f64; 7] = [16.07, 32.6, 66.1, 132.9, 261.7, 1058.0, 4186.0];
    let x = (value as f64).clamp(0.0, 1.0);
    let mut k = 0;
    while k < 5 && x > AT[k + 1] {
        k += 1;
    }
    let f = (x - AT[k]) / (AT[k + 1] - AT[k]);
    (HZ[k].ln() + f * (HZ[k + 1].ln() - HZ[k].ln())).exp()
}
/// Corpus's saved controls (the translator's fallbacks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CorpusInput {
    pub resonance_type: f64,
    pub quality: f64,
    pub frequency: f64,
    pub decay: f64,
    pub freq_damping: f64,
    pub amp_freq: f64,
    pub inharmonics: f64,
    pub radius: f64,
    pub tube_opening: f64,
    pub ratio: f64,
    pub excitation_x: f64,
    pub listening_xl: f64,
    pub listening_xr: f64,
    pub detune: f64,
    pub drive: f64,
    pub bleed: f64,
    pub dry_wet: f64,
    pub stereo_width: f64,
    pub filter_mid_freq: f64,
    pub filter_band_width: f64,
    pub filter_on: bool,
}
impl Default for CorpusInput {
    fn default() -> Self {
        Self {
            resonance_type: 3.0,
            quality: 3.0,
            frequency: 0.25,
            decay: 0.5,
            freq_damping: 0.0,
            amp_freq: 0.0,
            inharmonics: 0.0,
            radius: 0.5,
            tube_opening: 1.0,
            ratio: 0.5,
            excitation_x: 0.5,
            listening_xl: 0.3,
            listening_xr: 0.7,
            detune: 0.0,
            drive: 0.0,
            bleed: 0.0,
            dry_wet: 1.0,
            stereo_width: 1.0,
            filter_mid_freq: 1000.0,
            filter_band_width: 4.0,
            filter_on: false,
        }
    }
}
/// Corpus on Soundboard as data. None = the quality gate: a pipe/tube with Opening < 95%
/// scored worse than leaving the device out, so it stays dropped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CorpusPlan {
    pub kind: SoundboardKind,
    pub kind_value: f32,
    pub quality_value: f32,
    pub tune: f32,
    pub decay: f32,
    pub material: f32,
    pub brightness: f32,
    pub inharmonics: f32,
    pub radius: f32,
    pub opening: f32,
    pub ratio: f32,
    pub hit: f32,
    pub listen_l: f32,
    pub listen_r: f32,
    pub spread: f32,
    pub gain: f32,
    pub bleed: f32,
    pub dry_wet: f32,
    pub width: f32,
    pub filter_hz_value: f32,
    pub filter_width_value: f32,
    pub filter_on: bool,
    pub opening_note: bool,     // pipe/tube with Opening < 99.9% (held as closed)
    pub damping_note: bool,     // |FreqDamping| > 0.01 (Material fitted at -100/0/+100%)
    pub string_shapes_note: bool, // any kind but pipe/tube (mode shapes fitted/approximated)
}
pub fn corpus_plan(input: &CorpusInput) -> Option<CorpusPlan> {
    let t = input.resonance_type.round() as i32;
    if (t == 5 || t == 6) && input.tube_opening < 0.95 {
        return None;
    }
    let kind = SoundboardKind::from_index(t.clamp(0, 6));
    Some(CorpusPlan {
        kind,
        kind_value: soundboard_kind_value(kind),
        quality_value: soundboard_quality_value(input.quality.round() as i32),
        tune: unit(input.frequency),
        decay: unit(input.decay),
        material: soundboard_bipolar_value(input.freq_damping),
        brightness: soundboard_bipolar_value(input.amp_freq),
        inharmonics: soundboard_bipolar_value(input.inharmonics),
        radius: unit(input.radius),
        opening: unit(input.tube_opening),
        ratio: unit(input.ratio),
        hit: unit(input.excitation_x),
        listen_l: unit(input.listening_xl),
        listen_r: unit(input.listening_xr),
        spread: soundboard_bipolar_value(input.detune),
        gain: unit(input.drive),
        bleed: unit(input.bleed),
        dry_wet: unit(input.dry_wet),
        width: unit(input.stereo_width),
        filter_hz_value: soundboard_filter_hz_value(input.filter_mid_freq),
        filter_width_value: soundboard_filter_octaves_value(input.filter_band_width),
        filter_on: input.filter_on,
        opening_note: matches!(kind, SoundboardKind::Pipe | SoundboardKind::Tube) && input.tube_opening < 0.999,
        damping_note: input.freq_damping.abs() > 0.01,
        string_shapes_note: !matches!(kind, SoundboardKind::Pipe | SoundboardKind::Tube),
    })
}

// ---- lot 5: MIDI Effect Rack helpers (zone/macro laws) -----------------------------------------------------------------------
/// A rack branch zone with crossfades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RackZone {
    pub lo: i32,
    pub hi: i32,
    pub fade_lo: i32,
    pub fade_hi: i32,
}
impl Default for RackZone {
    // Song.h's RackZone{}: the full zone (a bare BranchSelectorRange fallback passes {0,0,0,0} explicitly)
    fn default() -> Self {
        Self { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 }
    }
}
/// A zone from its saved Min/Max/CrossfadeMin/CrossfadeMax, each falling back (crossfades to the
/// ends just read), all clamped 0..127.
pub fn rack_zone_of(min: Option<f64>, max: Option<f64>, crossfade_min: Option<f64>, crossfade_max: Option<f64>, fallback: RackZone) -> RackZone {
    let lo = (min.unwrap_or(fallback.lo as f64) as i32).clamp(0, 127);
    let hi = (max.unwrap_or(fallback.hi as f64) as i32).clamp(0, 127);
    RackZone {
        lo,
        hi,
        fade_lo: (crossfade_min.unwrap_or(lo as f64) as i32).clamp(0, 127),
        fade_hi: (crossfade_max.unwrap_or(hi as f64) as i32).clamp(0, 127),
    }
}
/// Full zone from `lo` up: covers every value >= lo with no crossfade eating the ends.
pub fn rack_zone_is_full(zone: &RackZone, lo: i32) -> bool {
    zone.lo <= lo && zone.hi >= 127 && zone.fade_lo <= zone.lo && zone.fade_hi >= zone.hi
}
/// The rack's 16 macro values, clamped 0..127 (absent = 0).
pub fn rack_macro_values(values: &[Option<f64>; 16]) -> [f64; 16] {
    let mut m = [0.0; 16];
    for (i, v) in values.iter().enumerate() {
        m[i] = v.unwrap_or(0.0).clamp(0.0, 127.0);
    }
    m
}
/// A device value with a rack macro mapped on it (KeyMidi channel 16): the macro's 0..1 over the
/// mapped Min..Max; anything else (no macros, other channel, macro out of range) is the manual value.
pub fn live_value_with_macro(manual: f64, key_channel: i32, key_macro: i32, lo: f64, hi: f64, macros: Option<&[f64; 16]>) -> f64 {
    match macros {
        None => manual,
        Some(m) => {
            if key_channel != 16 || !(0..16).contains(&key_macro) {
                return manual;
            }
            lo + (hi - lo) * m[key_macro as usize] / 127.0
        }
    }
}
/// A plain single-branch rack: speaker on, full key and velocity zones, and the chain selector
/// inside the branch's select zone (crossfades included).
pub fn midi_rack_is_plain(speaker_on: bool, key: &RackZone, velocity: &RackZone, select: &RackZone, selector: i32, branch_count: usize) -> bool {
    branch_count == 1
        && speaker_on
        && rack_zone_is_full(key, 0)
        && rack_zone_is_full(velocity, 1)
        && select.lo <= selector
        && select.hi >= selector
        && select.fade_lo <= selector
        && select.fade_hi >= selector
}
/// A MIDI device's label for the report (its tag otherwise).
pub fn midi_device_label(tag: &str) -> &str {
    match tag {
        "MidiArpeggiator" => "Arpeggiator",
        "MidiScale" => "Scale",
        "MidiRandom" => "Random",
        "MidiNoteEcho" => "Note Echo",
        "MidiPitcher" => "Pitch",
        "MidiVelocity" => "Velocity",
        "MidiChord" => "Chord",
        "MidiNoteLength" => "Note Length",
        "MxDeviceMidiEffect" => "Max MIDI effect",
        "MidiEffectGroupDevice" => "MIDI Effect Rack",
        other => other,
    }
}

// ---- lot 6: stepped control law (Timeprism/Harmonia) ---------------------------------------------------------------------
/// A stepped (menu) control's value for step i of `steps`.
pub fn step_value(i: i32, steps: i32) -> f32 {
    if steps > 1 { (i.clamp(0, steps - 1) as f32) / (steps - 1) as f32 } else { 0.0 }
}
fn step_of(v: f32, steps: i32) -> i32 {
    ((v.clamp(0.0, 1.0) * (steps - 1) as f32).round() as i32).clamp(0, steps - 1)
}

// ---- lot 6: Spectral Time -> Timeprism ---------------------------------------------------------------------------------------
/// Spectral Time's saved controls (the translator's fallbacks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectralTimeInput {
    pub freezer_on: f64,
    pub freeze: f64,
    pub freeze_mode: f64,
    pub retrigger: f64,
    pub sync_units: f64,
    pub sync_interval_seconds: f64,
    pub sync_interval_beats: f64,
    pub fade_type: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub crossfade: f64,
    pub sensitivity: f64,
    pub delay_on: f64,
    pub time_unit: f64,
    pub time_seconds: f64,
    pub time_divisions: f64,
    pub time_sixteenths: f64,
    pub feedback: f64,
    pub tilt: f64,
    pub spray: f64,
    pub mask: f64,
    pub stereo_spread: f64,
    pub frequency_shift: f64,
    pub delay_dry_wet: f64,
    pub input_send_gain: f64,
    pub resolution: f64,
    pub dry_wet: f64,
    pub processing_order: f64,
}
impl Default for SpectralTimeInput {
    fn default() -> Self {
        Self {
            freezer_on: 0.0,
            freeze: 0.0,
            freeze_mode: 0.0,
            retrigger: 1.0,
            sync_units: 0.0,
            sync_interval_seconds: 0.5,
            sync_interval_beats: 6.0,
            fade_type: 0.0,
            fade_in: 0.0056,
            fade_out: 0.04,
            crossfade: 0.0,
            sensitivity: 0.5,
            delay_on: 1.0,
            time_unit: 0.0,
            time_seconds: 0.25,
            time_divisions: 15.0,
            time_sixteenths: 3.0,
            feedback: 0.5,
            tilt: 0.0,
            spray: 0.0,
            mask: 0.0,
            stereo_spread: 0.0,
            frequency_shift: 0.0,
            delay_dry_wet: 0.5,
            input_send_gain: 1.0,
            resolution: 3.0,
            dry_wet: 1.0,
            processing_order: 0.0,
        }
    }
}
/// Spectral Time on Timeprism as data (named controls). The note flags are the translator's
/// report lines: a saved manual freeze, onset mode, and spray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectralTimePlan {
    pub freezer_on: f32,
    pub freeze: f32,
    pub freeze_mode: f32,
    pub retrigger: f32,
    pub sync_units: f32,
    pub interval_value: f32,
    pub interval_beats_value: f32,
    pub fade_type: f32,
    pub fade_in_value: f32,
    pub fade_out_value: f32,
    pub crossfade: f32,
    pub sensitivity: f32,
    pub delay_on: f32,
    pub time_unit_value: f32,
    pub time_value: f32,
    pub divisions_value: f32,
    pub sixteenths_value: f32,
    pub feedback: f32,
    pub tilt_value: f32,
    pub spray_value: f32,
    pub mask_value: f32,
    pub stereo: f32,
    pub shift_value: f32,
    pub delay_mix: f32,
    pub input: f32,
    pub resolution_value: f32,
    pub mix: f32,
    pub order: f32,
    pub manual_freeze_note: bool,
    pub onsets_note: bool,
    pub spray_note: bool,
}
pub fn spectral_time_plan(input: &SpectralTimeInput) -> SpectralTimePlan {
    let on_off = |x: f64| if x >= 0.5 { 1.0f32 } else { 0.0f32 };
    let freezer_on = on_off(input.freezer_on);
    let freeze_mode = on_off(input.freeze_mode);
    let freeze = on_off(input.freeze);
    let retrigger = on_off(input.retrigger);
    let delay_on = on_off(input.delay_on);
    SpectralTimePlan {
        freezer_on,
        freeze,
        freeze_mode,
        retrigger,
        sync_units: on_off(input.sync_units),
        interval_value: log_value(input.sync_interval_seconds, 0.02, 10.0),
        interval_beats_value: step_value(input.sync_interval_beats.round() as i32, 22),
        fade_type: on_off(input.fade_type),
        fade_in_value: log_value(input.fade_in, 0.002, 10.0),
        fade_out_value: log_value(input.fade_out, 0.02, 10.0),
        crossfade: unit(input.crossfade),
        sensitivity: unit(input.sensitivity),
        delay_on,
        time_unit_value: step_value(input.time_unit.round() as i32, 5),
        time_value: log_value(input.time_seconds, 0.01, 3.0),
        divisions_value: step_value(input.time_divisions.round() as i32, 22),
        sixteenths_value: step_value(input.time_sixteenths.round() as i32 - 1, 16),
        feedback: unit(input.feedback),
        tilt_value: lin_value(input.tilt, -2.0, 2.0),
        spray_value: lin_value(input.spray, 0.0, 0.4),
        mask_value: lin_value(input.mask, -1.0, 1.0),
        stereo: unit(input.stereo_spread),
        shift_value: lin_value(input.frequency_shift, -400.0, 400.0),
        delay_mix: unit(input.delay_dry_wet),
        input: unit(input.input_send_gain),
        resolution_value: step_value(input.resolution.round() as i32, 4),
        mix: unit(input.dry_wet),
        order: on_off(input.processing_order),
        manual_freeze_note: freezer_on >= 0.5 && freeze_mode < 0.5 && freeze >= 0.5,
        onsets_note: freezer_on >= 0.5 && freeze_mode >= 0.5 && retrigger < 0.5,
        spray_note: delay_on >= 0.5 && input.spray.abs() > 1.0e-4,
    }
}
/// Live's beat menus (Notes divisions / Sync intervals 0..21, short to long) in quarter notes:
/// 0 = 1/64, 15 = 1 bar.
pub fn division_beats(index: i32) -> f64 {
    const BARS: [f64; 22] = [
        8.0, 6.0, 4.0, 3.0, 2.0, 1.5, 1.0, 0.75, 0.5, 0.375, 1.0 / 3.0, 0.3125, 0.25, 0.1875, 1.0 / 6.0, 0.125, 1.0 / 12.0, 0.0625, 1.0 / 24.0,
        0.03125, 1.0 / 48.0, 0.015625,
    ];
    4.0 * BARS[(21 - index.clamp(0, 21)) as usize]
}
/// Timeprism's delay time in seconds for a plan at a tempo, by its time unit:
/// 0 seconds (log law), 1 Notes divisions, 2 sixteenths, 3 sixteenth triplets, 4 dotted sixteenths.
pub fn spectral_time_delay_seconds(plan: &SpectralTimePlan, bpm: f64) -> f64 {
    let beat = 60.0 / bpm.max(1.0);
    let sixteenths = (1 + step_of(plan.sixteenths_value, 16)) as f64 * 0.25 * beat;
    match step_of(plan.time_unit_value, 5) {
        1 => division_beats(step_of(plan.divisions_value, 22)) * beat,
        2 => sixteenths,
        3 => sixteenths * 2.0 / 3.0,
        4 => sixteenths * 1.5,
        _ => 0.01 * (300.0f64).powf(plan.time_value as f64),
    }
}

// ---- lot 6: Spectral Resonator -> Harmonia -----------------------------------------------------------------------------------
/// Harmonia's harmonic-count control for a count (1..256 linear).
pub fn harmonia_harmonic_value(n: i32) -> f32 {
    lin_value(n as f64, 1.0, 256.0)
}
/// Unison step 0..3 -> copies of the partials (1, 3, 5, 9).
pub fn harmonia_unison_voices(value: f32) -> i32 {
    [1, 3, 5, 9][step_of(value, 4) as usize]
}
/// Spectral Resonator's saved controls (the translator's fallbacks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectralResonatorInput {
    pub frequency_hz: f64,
    pub frequency_note: f64,
    pub frequency_dial_mode: f64,
    pub shift: f64,
    pub partial_stretch: f64,
    pub decay_time: f64,
    pub high_freq_damp: f64,
    pub low_freq_damp: f64,
    pub mod_mode: f64,
    pub mod_rate: f64,
    pub pitch_mod_amount: f64,
    pub num_harmonics: f64,
    pub unison: f64,
    pub unison_amount: f64,
    pub input_send_db: f64,
    pub dry_wet: f64,
}
impl Default for SpectralResonatorInput {
    fn default() -> Self {
        Self {
            frequency_hz: 110.0,
            frequency_note: 45.0,
            frequency_dial_mode: 0.0,
            shift: 0.0,
            partial_stretch: 0.0,
            decay_time: 1.0,
            high_freq_damp: 0.0,
            low_freq_damp: 0.0,
            mod_mode: 0.0,
            mod_rate: 0.1,
            pitch_mod_amount: 0.0,
            num_harmonics: 256.0,
            unison: 0.0,
            unison_amount: 0.0,
            input_send_db: 0.0,
            dry_wet: 0.5,
        }
    }
}
/// Spectral Resonator on Harmonia as data. None = the quality gate: decay >= 15 s, or
/// >=3 unison copies spread >= 10%, or granular modulation on a decay >= 5 s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectralResonatorPlan {
    pub frequency_value: f32,
    pub frequency_hz: f64,
    pub dial_note: bool,
    pub shift_value: f32,
    pub stretch_value: f32,
    pub decay_value: f32,
    pub hf_damp: f32,
    pub lf_damp: f32,
    pub mod_mode_value: f32,
    pub mod_rate: f32,
    pub pitch_mod_value: f32,
    pub harmonics_value: f32,
    pub unison_value: f32,
    pub unison_amount: f32,
    pub input_value: f32,
    pub mix: f32,
}
pub fn spectral_resonator_plan(input: &SpectralResonatorInput) -> Option<SpectralResonatorPlan> {
    let decay = input.decay_time;
    if decay >= 15.0
        || (input.unison.round() as i32 >= 3 && input.unison_amount >= 0.1)
        || (input.mod_mode.round() as i32 == 3 && decay >= 5.0)
    {
        return None;
    }
    let dial_note = input.frequency_dial_mode >= 0.5;
    let hz = if dial_note { hz_of_live_note(input.frequency_note) } else { input.frequency_hz };
    Some(SpectralResonatorPlan {
        frequency_value: log_value(hz, 8.2, 2000.0),
        frequency_hz: hz,
        dial_note,
        shift_value: lin_value(input.shift, -48.0, 48.0),
        stretch_value: lin_value(input.partial_stretch, -1.0, 1.0),
        decay_value: log_value(input.decay_time, 0.001, 20.0),
        hf_damp: unit(input.high_freq_damp),
        lf_damp: unit(input.low_freq_damp),
        mod_mode_value: step_value(input.mod_mode.round() as i32, 4),
        mod_rate: unit(input.mod_rate),
        pitch_mod_value: lin_value(input.pitch_mod_amount, 0.0, 4.0),
        harmonics_value: harmonia_harmonic_value(input.num_harmonics.round() as i32),
        unison_value: step_value(input.unison.round() as i32, 4),
        unison_amount: unit(input.unison_amount),
        input_value: lin_value(input.input_send_db, -24.0, 24.0),
        mix: unit(input.dry_wet),
    })
}

// ---- lot 6: Meld -> Braid (indices, names, defaults, matrix) -------------------------------------------------------------------
/// Braid's per-engine parameter stride.
pub const BRAID_ENGINE_STRIDE: usize = 57;
/// Braid's automatable parameter count (2 engines + the stacked controls).
pub const BRAID_PARAM_COUNT: usize = 124;
pub const BRAID_SOURCE_COUNT: usize = 19;
pub const BRAID_TARGET_COUNT: usize = 50;
pub const BRAID_STATE_SIZE: usize = BRAID_PARAM_COUNT + BRAID_TARGET_COUNT * BRAID_SOURCE_COUNT;
pub const fn braid_engine_base(k: usize) -> usize {
    k * BRAID_ENGINE_STRIDE
}
pub const fn braid_matrix_index(target: usize, source: usize) -> usize {
    BRAID_PARAM_COUNT + target * BRAID_SOURCE_COUNT + source
}
/// Braid engine parameter offsets (eng enum).
pub mod braid_eng {
    pub const ON: usize = 0;
    pub const OSC_TYPE: usize = 1;
    pub const OSC_MACRO1: usize = 2;
    pub const FILTER_TYPE: usize = 11;
    pub const FILTER_FREQ: usize = 12;
    pub const VOLUME: usize = 54;
}
pub const BRAID_DRIVE: usize = 115;
pub const BRAID_VOLUME: usize = 119;
/// Modulation targets (tgt enum): pitch = 1, volume = 24, perEngine = 25.
pub const BRAID_TGT_PITCH: usize = 1;
pub const BRAID_TGT_VOLUME: usize = 24;
pub const BRAID_TGT_PER_ENGINE: usize = 25;
/// Modulation sources (src enum): pitchBend = 12, notePitchBend = 13, velocity = 10, spread = 18.
pub const BRAID_SRC_VELOCITY: usize = 10;
pub const BRAID_SRC_PITCH_BEND: usize = 12;
pub const BRAID_SRC_NOTE_PITCH_BEND: usize = 13;
pub const BRAID_SRC_SPREAD: usize = 18;

const BRAID_ENGINE_LIVE_SUFFIXES: [&str; 57] = [
    "On", "Oscillator_OscillatorType", "Oscillator_Macro1", "Oscillator_Macro2", "Oscillator_Pitch_Transpose", "Oscillator_Pitch_TransposeOctaves",
    "Oscillator_Pitch_TransposeScaleDegrees", "Oscillator_Pitch_Detune", "Oscillator_Pitch_Keytracking", "Oscillator_Reset", "Filter_On",
    "Filter_FilterType", "Filter_Frequency", "Filter_Macro1", "Filter_Macro2", "Lfo1_GeneratorType", "Lfo1_Sync", "Lfo1_Retrigger", "Lfo1_Rate",
    "Lfo1_SyncedRate", "Lfo1_PhaseOffset", "Lfo1_GeneratorMacro1", "Lfo1_GeneratorMacro2", "Lfo1_Transformer1Type", "Lfo1_Transformer1Macro",
    "Lfo1_Transformer2Type", "Lfo1_Transformer2Macro", "Lfo2_Waveform", "Lfo2_Sync", "Lfo2_Rate", "Lfo2_SyncedRate", "Lfo2_Retrigger",
    "Lfo2_PhaseOffset", "AmpEnvelope_Times_Attack", "AmpEnvelope_Times_Decay", "AmpEnvelope_Times_Release", "AmpEnvelope_Slopes_Attack",
    "AmpEnvelope_Slopes_Decay", "AmpEnvelope_Slopes_Release", "AmpEnvelope_Sustain", "AmpEnvelope_LoopMode", "FilterEnvelope_Times_Attack",
    "FilterEnvelope_Times_Decay", "FilterEnvelope_Times_Release", "FilterEnvelope_Values_Initial", "FilterEnvelope_Values_Peak",
    "FilterEnvelope_Values_Sustain", "FilterEnvelope_Values_Final", "FilterEnvelope_Slopes_Attack", "FilterEnvelope_Slopes_Decay",
    "FilterEnvelope_Slopes_Release", "FilterEnvelope_LoopMode", "ToneFilter", "Pan", "Volume", "GlideMode", "GlideTime",
];
const BRAID_ENGINE_DEFAULTS: [f64; 57] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 20480.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 15.0, 0.0, 0.0, 0.0, 2.0, 0.0, 11.0, 0.0, 0.0,
    0.0, 6.0, 12.0, 0.0, 0.0, 0.001, 0.6, 0.05, 0.0, 0.5, 0.5, 1.0, 0.0, 0.001, 0.6, 0.05, 0.0, 1.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.0, -3.0,
    0.0, 0.0,
];
const BRAID_STACKED_LIVE: [&str; 10] = [
    "MeldVoice_EngineBDelay", "MeldVoice_Drive", "MeldVoice_LimiterOn", "MeldVoice_LinkAmpEnvelopes", "MeldVoice_VoiceSpreadAmount", "Volume",
    "MonoPoly", "MonoLegato", "PolyVoices", "UnisonVoices",
];
const BRAID_STACKED_DEFAULTS: [f64; 10] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.5011858344, 1.0, 1.0, 5.0, 0.0];
const BRAID_TARGET_NAMES: [&str; 25] = [
    "Detune", "Pitch Mod", "Pitch Quant", "Osc Macro 1", "Osc Macro 2", "Filter Freq", "Filter Macro 1", "Filter Macro 2", "LFO 1 Rate",
    "LFO 1 Macro 1", "LFO 1 Macro 2", "LFO 1 FX 1 Macro", "LFO 1 FX 2 Macro", "LFO 2 Rate", "Amp Attack", "Amp Decay", "Amp Release",
    "Amp Sustain", "Mod Attack", "Mod Decay", "Mod Release", "Mod Sustain", "Tone Filter", "Pan", "Volume",
];
/// Live's element name of an automatable Braid value ("" out of range).
pub fn braid_live_name(index: usize) -> String {
    if index < BRAID_ENGINE_STRIDE {
        format!("MeldVoice_EngineA_{}", BRAID_ENGINE_LIVE_SUFFIXES[index])
    } else if index < 2 * BRAID_ENGINE_STRIDE {
        format!("MeldVoice_EngineB_{}", BRAID_ENGINE_LIVE_SUFFIXES[index - BRAID_ENGINE_STRIDE])
    } else if index < BRAID_PARAM_COUNT {
        BRAID_STACKED_LIVE[index - 2 * BRAID_ENGINE_STRIDE].to_string()
    } else {
        String::new()
    }
}
/// A modulation target's row name ("A Pitch Mod", "B Volume").
pub fn braid_target_name(target: usize) -> String {
    if target >= BRAID_TARGET_COUNT {
        return String::new();
    }
    format!("{} {}", if target < BRAID_TGT_PER_ENGINE { "A" } else { "B" }, BRAID_TARGET_NAMES[target % BRAID_TGT_PER_ENGINE])
}
/// Live's default Meld state (a new device's values plus its default matrix).
pub fn braid_defaults() -> Vec<f64> {
    let mut v = vec![0.0; BRAID_STATE_SIZE];
    for k in 0..2 {
        v[braid_engine_base(k)..braid_engine_base(k) + BRAID_ENGINE_STRIDE].copy_from_slice(&BRAID_ENGINE_DEFAULTS);
    }
    v[2 * BRAID_ENGINE_STRIDE..BRAID_PARAM_COUNT].copy_from_slice(&BRAID_STACKED_DEFAULTS);
    for k in 0..2 {
        let t = k * BRAID_TGT_PER_ENGINE;
        v[braid_matrix_index(t + BRAID_TGT_PITCH, BRAID_SRC_PITCH_BEND)] = 0.1458333284;
        v[braid_matrix_index(t + BRAID_TGT_PITCH, BRAID_SRC_NOTE_PITCH_BEND)] = 1.0;
        v[braid_matrix_index(t + BRAID_TGT_VOLUME, BRAID_SRC_VELOCITY)] = 0.5;
        let spread = if k == 0 { 0.5 } else { -0.5 };
        v[braid_matrix_index(t, BRAID_SRC_SPREAD)] = spread; // detune target 0
        v[braid_matrix_index(t + BRAID_TGT_VOLUME - 1, BRAID_SRC_SPREAD)] = spread; // pan target 23
    }
    v
}
/// Meld on Braid as data: the state (Meld's own units copied as stored), the pitch-bend range
/// (whole semitones, 1..48, only when the matrix carries it), matrix row-name mismatches, engines on.
#[derive(Clone, Debug, PartialEq)]
pub struct MeldPlan {
    pub state: Vec<f32>,
    pub pitch_range: Option<i32>,
    pub row_mismatches: Vec<String>,
    pub engines_on: [bool; 2],
}
pub fn meld_plan(values: &[Option<f64>; BRAID_PARAM_COUNT], matrix_rows: &[(Option<String>, [f64; BRAID_SOURCE_COUNT])]) -> MeldPlan {
    let mut state: Vec<f32> = braid_defaults().iter().map(|v| *v as f32).collect();
    for (i, v) in values.iter().enumerate() {
        if let Some(v) = v {
            state[i] = *v as f32;
        }
    }
    let mut row_mismatches = Vec::new();
    for (row, (name, amounts)) in matrix_rows.iter().take(BRAID_TARGET_COUNT).enumerate() {
        if let Some(name) = name {
            if !name.is_empty() && name != &braid_target_name(row) {
                row_mismatches.push(name.clone());
            }
        }
        for s in 0..BRAID_SOURCE_COUNT {
            state[braid_matrix_index(row, s)] = amounts[s] as f32;
        }
    }
    let bend = state[braid_matrix_index(BRAID_TGT_PITCH, BRAID_SRC_PITCH_BEND)];
    let pitch_range = if bend.abs() > 1.0e-6 {
        Some(((bend.abs() as f64) * 48.0).round().clamp(1.0, 48.0) as i32)
    } else {
        None
    };
    MeldPlan {
        engines_on: [state[braid_engine_base(0) + braid_eng::ON] >= 0.5, state[braid_engine_base(1) + braid_eng::ON] >= 0.5],
        state,
        pitch_range,
        row_mismatches,
    }
}
/// Braid's automatable members carrying an automation target id, in parameter order.
pub fn braid_automatable(present: &[bool; BRAID_PARAM_COUNT], ids: &[Option<String>; BRAID_PARAM_COUNT]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for i in 0..BRAID_PARAM_COUNT {
        if present[i] {
            if let Some(id) = &ids[i] {
                if !id.is_empty() {
                    out.push((id.clone(), i));
                }
            }
        }
    }
    out
}

// ---- MIDI effects -> notes (noteEffectFromLiveDevice / applyNoteEffect / arpeggiatorToArp) ---------------------------
/// One note as the MIDI-effect laws see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEdit {
    pub key: i32,
    pub velocity: f32,
    pub length_beats: f64,
}
/// A Live MIDI device written into the notes, as data.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteEffectPlan {
    /// MidiPitcher: transpose by semitones.
    Transpose { semitones: i32, scale_dropped: bool },
    /// MidiVelocity: 0 clip, 1 gate, 2 fixed.
    Velocity { mode: i32, lowest: i32, range: i32, out_low: i32, out_high: i32, curve_dropped: bool, random_dropped: bool },
    /// MidiChord: (semitones, velocity factor) per added note.
    Chord { chord: Vec<(i32, f32)>, chance_dropped: bool, strum_dropped: bool, scale_dropped: bool },
    /// MidiNoteLength (free time on Note On only).
    Length { length_beats: f64 },
    /// MidiEffectGroupDevice: chains summed, same key once at the louder velocity.
    Rack { chains: Vec<NoteRackChainPlan>, selector: f32 },
}
impl NoteEffectPlan {
    /// The report name ("Pitch", "Velocity", ...).
    pub fn name(&self) -> &'static str {
        match self {
            Self::Transpose { .. } => "Pitch",
            Self::Velocity { .. } => "Velocity",
            Self::Chord { .. } => "Chord",
            Self::Length { .. } => "Note Length",
            Self::Rack { .. } => "MIDI Effect Rack",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRackChainPlan {
    pub key: RackZone,
    pub velocity: RackZone,
    pub select: RackZone,
    pub active: bool,
    pub effects: Vec<NoteEffectPlan>,
}
impl Default for NoteRackChainPlan {
    fn default() -> Self {
        Self { key: RackZone::default(), velocity: RackZone { lo: 1, hi: 127, fade_lo: 1, fade_hi: 127 }, select: RackZone::default(), active: true, effects: Vec::new() }
    }
}
/// MidiPitcher -> transpose. None without a Pitch value. Scale/key-range settings are dropped.
pub fn pitch_effect_plan(has_pitch: bool, pitch: f64, use_current_scale: bool, lowest: f64, range: f64) -> Option<NoteEffectPlan> {
    if !has_pitch {
        return None;
    }
    Some(NoteEffectPlan::Transpose {
        semitones: pitch.round() as i32,
        scale_dropped: use_current_scale || lowest.round() as i32 != 0 || range.round() as i32 != 127,
    })
}
/// MidiVelocity -> velocity law. None without MinOut/MaxOut, or for release-velocity operation (1).
pub fn velocity_effect_plan(
    has_out: bool,
    operation: f64,
    mode: f64,
    lowest: f64,
    range: f64,
    min_out: f64,
    max_out: f64,
    drive: f64,
    compand: f64,
    random: f64,
) -> Option<NoteEffectPlan> {
    if !has_out || operation.round() as i32 == 1 {
        return None;
    }
    Some(NoteEffectPlan::Velocity {
        mode: (mode.round() as i32).clamp(0, 2),
        lowest: (lowest.round() as i32).clamp(0, 127),
        range: (range.round() as i32).clamp(0, 127),
        out_low: (min_out.round() as i32).clamp(0, 127),
        out_high: (max_out.round() as i32).clamp(0, 127),
        curve_dropped: drive.abs() > 0.005 || compand.abs() > 0.005,
        random_dropped: random > 0.5,
    })
}
/// MidiChord -> chord. None without Shift1. Zero shifts are skipped; Chance < 0.999 is dropped.
pub fn chord_effect_plan(
    has_shift1: bool,
    shifts: [f64; 6],
    velocities: [f64; 6],
    chances: [f64; 6],
    strum: f64,
    use_current_scale: bool,
) -> Option<NoteEffectPlan> {
    if !has_shift1 {
        return None;
    }
    let mut chord = Vec::new();
    let mut chance = false;
    for k in 0..6 {
        let shift = shifts[k].round() as i32;
        if shift == 0 {
            continue;
        }
        chord.push((shift, velocities[k].clamp(0.01, 2.0) as f32));
        chance = chance || chances[k] < 0.999;
    }
    Some(NoteEffectPlan::Chord { chord, chance_dropped: chance, strum_dropped: strum.abs() > 0.5, scale_dropped: use_current_scale })
}
/// MidiNoteLength -> fixed length. None unless a free TimeLength on Note On (not Note Off, not synced).
pub fn length_effect_plan(has_time_length: bool, mode_note_off: bool, sync_state: bool, time_length_ms: f64, gate_pct: f64, bpm: f64) -> Option<NoteEffectPlan> {
    if !has_time_length || mode_note_off || sync_state {
        return None;
    }
    let ms = time_length_ms * gate_pct / 100.0;
    Some(NoteEffectPlan::Length { length_beats: ms * bpm.max(1.0) / 60000.0 })
}
/// The Arpeggiator as channel settings. None without a Mode, or for Chord Trigger (style 14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArpPlan {
    pub direction: i32,
    pub direction_exact: bool,
    pub step_beats: f32,
    pub gate: f32,
    pub range: i32,
    pub repeats_dropped: bool,
    pub retrigger_dropped: bool,
    pub velocity_decay_dropped: bool,
    pub hold_dropped: bool,
    pub offset_dropped: bool,
    pub groove_dropped: bool,
    pub transpose_scale_dropped: bool,
    pub steps_note: bool, // transpose steps/distance the range cannot carry exactly
}
pub fn arpeggiator_plan(
    has_mode: bool,
    style: f64,
    sync_state: bool,
    synced_rate: f64,
    free_rate_ms: f64,
    gate_pct: f64,
    transpose_steps: f64,
    transpose_distance: f64,
    repeat_count: f64,
    retrigger: f64,
    velocity_switch: bool,
    hold: bool,
    pattern_offset: f64,
    groove: f64,
    transpose_mode: f64,
    bpm: f64,
) -> Option<ArpPlan> {
    if !has_mode {
        return None;
    }
    let style = style.round() as i32;
    if style == 14 {
        return None;
    }
    let (direction, exact) = arp_direction_of(style);
    let steps = transpose_steps.round() as i32;
    let distance = transpose_distance.round() as i32;
    Some(ArpPlan {
        direction,
        direction_exact: exact,
        step_beats: if sync_state {
            arp_rate_beats(synced_rate.round() as i32) as f32
        } else {
            (free_rate_ms * bpm.max(1.0) / 60000.0) as f32
        },
        gate: (gate_pct / 100.0).clamp(0.01, 128.0 / 48.0) as f32,
        range: if steps > 0 { (steps + 1).clamp(1, 4) } else { 1 },
        repeats_dropped: repeat_count.round() as i32 != 0,
        retrigger_dropped: retrigger.round() as i32 != 0,
        velocity_decay_dropped: velocity_switch,
        hold_dropped: hold,
        offset_dropped: pattern_offset.round() as i32 != 0,
        groove_dropped: groove.round() as i32 != 0,
        transpose_scale_dropped: transpose_mode.round() as i32 != 0,
        steps_note: steps > 0 && (distance != 12 || steps > 3),
    })
}
impl ArpPlan {
    pub fn enabled(&self) -> bool {
        self.direction != 0
    }
}

/// Rack zone membership (a value inside lo..hi, ends included).
pub fn rack_zone_in(zone: &RackZone, x: f32) -> bool {
    x >= zone.lo as f32 && x <= zone.hi as f32
}
/// The linear crossfade gain of a zone at x (both ends counted: lo gives 1/(fadeLo-lo+1)).
pub fn rack_zone_fade_gain(zone: &RackZone, x: f32) -> f32 {
    if !rack_zone_in(zone, x) {
        return 0.0;
    }
    if x < zone.fade_lo as f32 && zone.fade_lo > zone.lo {
        return ((x - zone.lo as f32 + 1.0) / (zone.fade_lo - zone.lo + 1) as f32).clamp(0.0, 1.0);
    }
    if x > zone.fade_hi as f32 && zone.hi > zone.fade_hi {
        return ((zone.hi as f32 - x + 1.0) / (zone.hi - zone.fade_hi + 1) as f32).clamp(0.0, 1.0);
    }
    1.0
}
/// A note's velocity through a rack chain's zones (key/velocity fades, chain-select zone scaling
/// the velocity); 0 = the chain does not play it.
pub fn rack_chain_velocity(key_zone: &RackZone, velocity_zone: &RackZone, select_zone: &RackZone, selector: f32, key: i32, velocity: f32) -> f32 {
    let v127 = (velocity * 127.0).clamp(1.0, 127.0);
    let mut gain = rack_zone_fade_gain(key_zone, key as f32) * rack_zone_fade_gain(velocity_zone, v127.round());
    if !rack_zone_in(select_zone, selector) {
        return 0.0;
    }
    gain *= rack_zone_fade_gain(select_zone, selector);
    if gain <= 0.0 {
        return 0.0;
    }
    (velocity * gain).max(1.0 / 127.0)
}
/// applyNoteEffect: write one effect into a note (0 or more notes out).
pub fn apply_note_effect(effect: &NoteEffectPlan, note: &NoteEdit) -> Vec<NoteEdit> {
    match effect {
        NoteEffectPlan::Transpose { semitones, .. } => {
            let mut n = *note;
            n.key += *semitones;
            if (0..=127).contains(&n.key) { vec![n] } else { Vec::new() }
        }
        NoteEffectPlan::Velocity { mode, lowest, range, out_low, out_high, .. } => {
            let mut n = *note;
            let v_in = (note.velocity as f64 * 127.0).clamp(1.0, 127.0);
            let lo = *lowest as f64;
            let hi = (*lowest + *range).min(127) as f64;
            if *mode == 1 && (v_in < lo - 0.5 || v_in > hi + 0.5) {
                return Vec::new();
            }
            if *mode == 2 {
                n.velocity = *out_high as f32 / 127.0;
            } else {
                let x = if hi > lo { ((v_in.clamp(lo, hi) - lo) / (hi - lo)) } else { 1.0 };
                n.velocity = ((*out_low as f64 + x * (*out_high as f64 - *out_low as f64)) / 127.0).clamp(1.0 / 127.0, 1.0) as f32;
            }
            vec![n]
        }
        NoteEffectPlan::Chord { chord, .. } => {
            let mut out = vec![*note];
            for &(semis, factor) in chord {
                let mut n = *note;
                n.key += semis;
                n.velocity = (note.velocity * factor).clamp(1.0 / 127.0, 1.0);
                if (0..=127).contains(&n.key) && !out.iter().any(|o| o.key == n.key) {
                    out.push(n);
                }
            }
            out
        }
        NoteEffectPlan::Length { length_beats } => {
            let mut n = *note;
            n.length_beats = *length_beats;
            vec![n]
        }
        NoteEffectPlan::Rack { chains, selector } => {
            let mut out: Vec<NoteEdit> = Vec::new();
            for chain in chains {
                if !chain.active {
                    continue;
                }
                let v = rack_chain_velocity(&chain.key, &chain.velocity, &chain.select, *selector, note.key, note.velocity);
                if v <= 0.0 {
                    continue;
                }
                let mut edits = vec![NoteEdit { velocity: v, ..*note }];
                for e in &chain.effects {
                    let mut next = Vec::new();
                    for x in &edits {
                        next.extend(apply_note_effect(e, x));
                    }
                    edits = next;
                }
                for x in edits {
                    match out.iter_mut().find(|o| o.key == x.key) {
                        None => out.push(x),
                        Some(same) => {
                            if x.velocity > same.velocity {
                                *same = x;
                            }
                        }
                    }
                }
            }
            out
        }
    }
}
/// One device inside a rack chain: a converted note effect, or an unsupported label (stops the rack).
#[derive(Clone, Debug, PartialEq)]
pub enum MidiRackDevice {
    Effect(NoteEffectPlan),
    Unsupported(String),
}
/// midiRackNotes as data: a switched-off rack is one pass-through chain; a device that cannot be
/// written into notes stops the rack and names itself.
pub fn midi_rack_plan(rack_on: bool, selector: f64, chains: Vec<NoteRackChainPlan>) -> Result<NoteEffectPlan, String> {
    if !rack_on {
        return Ok(NoteEffectPlan::Rack {
            chains: vec![NoteRackChainPlan { active: true, ..Default::default() }],
            selector: 0.0,
        });
    }
    Ok(NoteEffectPlan::Rack { chains, selector: selector.clamp(0.0, 127.0) as f32 })
}
/// Builds a rack from chain inputs whose devices are already classified; Err(label) on the first
/// unsupported device (in chain/device order), as the C++ stops there.
pub fn midi_rack_from_chains(
    rack_on: bool,
    selector: f64,
    chains: Vec<(RackZone, RackZone, RackZone, bool, Vec<MidiRackDevice>)>,
) -> Result<NoteEffectPlan, String> {
    let mut out = Vec::new();
    for (key, velocity, select, active, devices) in chains {
        let mut effects = Vec::new();
        for d in devices {
            match d {
                MidiRackDevice::Effect(e) => effects.push(e),
                MidiRackDevice::Unsupported(label) => return Err(label),
            }
        }
        out.push(NoteRackChainPlan { key, velocity, select, active, effects });
    }
    midi_rack_plan(rack_on, selector, out)
}
/// Behind an arpeggiator only effects that give the same notes either way round may be written in:
/// a Chord or Note Length there stays unsupported.
pub fn note_effect_after_arp(effect: &NoteEffectPlan, arp_enabled: bool) -> bool {
    !(arp_enabled && matches!(effect, NoteEffectPlan::Chord { .. } | NoteEffectPlan::Length { .. }))
}

// ---- BraidParams: specs (names/ranges/stepped), menu names, param texts -------------------------------------------
/// One Braid automatable parameter's spec (EngineParam shape).
#[derive(Clone, Debug, PartialEq)]
pub struct BraidParamSpec {
    pub index: usize,
    pub name: String,
    pub low: f64,
    pub high: f64,
    pub stepped: bool,
}
const BRAID_ENGINE_NAMES: [&str; 57] = [
    "On", "Osc Type", "Osc Macro 1", "Osc Macro 2", "Transpose", "Octave", "Scale Degrees", "Detune", "Key Track", "Osc Reset", "Filter On",
    "Filter Type", "Filter Freq", "Filter Macro 1", "Filter Macro 2", "LFO 1 Type", "LFO 1 Sync", "LFO 1 Retrigger", "LFO 1 Rate", "LFO 1 Sync Rate",
    "LFO 1 Phase", "LFO 1 Macro 1", "LFO 1 Macro 2", "LFO 1 FX 1", "LFO 1 FX 1 Macro", "LFO 1 FX 2", "LFO 1 FX 2 Macro", "LFO 2 Wave", "LFO 2 Sync",
    "LFO 2 Rate", "LFO 2 Sync Rate", "LFO 2 Retrigger", "LFO 2 Phase", "Amp Attack", "Amp Decay", "Amp Release", "Amp Attack Slope", "Amp Decay Slope",
    "Amp Release Slope", "Amp Sustain", "Amp Loop", "Mod Attack", "Mod Decay", "Mod Release", "Mod Initial", "Mod Peak", "Mod Sustain", "Mod Final",
    "Mod Attack Slope", "Mod Decay Slope", "Mod Release Slope", "Mod Loop", "Tone", "Pan", "Volume", "Glide Mode", "Glide Time",
];
/// (low, high, stepped) per engine parameter, in eng order.
const BRAID_ENGINE_RANGES: [(f64, f64, bool); 57] = [
    (0.0, 1.0, true), (0.0, 24.0, true), (0.0, 1.0, false), (0.0, 1.0, false), (-12.0, 12.0, true), (-3.0, 3.0, true), (-48.0, 48.0, true),
    (-0.5, 0.5, false), (0.0, 1.0, true), (0.0, 1.0, true), (0.0, 1.0, true), (0.0, 16.0, true), (20.0, 20480.0, false), (0.0, 1.0, false),
    (0.0, 1.0, false), (0.0, 5.0, true), (0.0, 1.0, true), (0.0, 1.0, true), (0.01, 200.0, false), (0.0, 21.0, true), (0.0, 360.0, false),
    (0.0, 1.0, false), (0.0, 1.0, false), (0.0, 18.0, true), (0.0, 1.0, false), (0.0, 18.0, true), (0.0, 1.0, false), (0.0, 5.0, true),
    (0.0, 1.0, true), (0.01, 200.0, false), (0.0, 21.0, true), (0.0, 1.0, true), (0.0, 360.0, false), (0.0, 40.0, false), (0.0015, 40.0, false),
    (0.0015, 40.0, false), (-1.0, 1.0, false), (-1.0, 1.0, false), (-1.0, 1.0, false), (0.0, 1.0, false), (0.0, 3.0, true), (0.0, 40.0, false),
    (0.0015, 40.0, false), (0.0015, 40.0, false), (0.0, 1.0, false), (0.0, 1.0, false), (0.0, 1.0, false), (0.0, 1.0, false), (-1.0, 1.0, false),
    (-1.0, 1.0, false), (-1.0, 1.0, false), (0.0, 3.0, true), (-1.0, 1.0, false), (-1.0, 1.0, false), (-50.0, 24.0, false), (0.0, 1.0, true),
    (0.0, 20.0, false),
];
const BRAID_STACKED_NAMES: [&str; 10] = [
    "B Delay", "Drive", "Limiter", "Link Envelopes", "Spread", "Volume", "Poly", "Legato", "Voices", "Stacked Voices",
];
const BRAID_STACKED_RANGES: [(f64, f64, bool); 10] = [
    (0.0, 1.0, false), (0.0, 1.0, false), (0.0, 1.0, true), (0.0, 1.0, true), (0.0, 1.0, false), (0.0, 1.99526238, false), (0.0, 1.0, true),
    (0.0, 1.0, true), (0.0, 6.0, true), (0.0, 2.0, true),
];
/// A parameter's English name ("A Osc Macro 1", "B Filter Freq", "Drive"...).
pub fn braid_param_name(index: usize) -> String {
    if index < BRAID_ENGINE_STRIDE {
        format!("A {}", BRAID_ENGINE_NAMES[index])
    } else if index < 2 * BRAID_ENGINE_STRIDE {
        format!("B {}", BRAID_ENGINE_NAMES[index - BRAID_ENGINE_STRIDE])
    } else if index < BRAID_PARAM_COUNT {
        BRAID_STACKED_NAMES[index - 2 * BRAID_ENGINE_STRIDE].to_string()
    } else {
        String::new()
    }
}
/// The full spec table (the EngineParam list the model-parameter table serves).
pub fn braid_engine_params() -> Vec<BraidParamSpec> {
    let mut v = Vec::with_capacity(BRAID_PARAM_COUNT);
    for i in 0..BRAID_PARAM_COUNT {
        let (low, high, stepped) = if i < BRAID_ENGINE_STRIDE {
            BRAID_ENGINE_RANGES[i]
        } else if i < 2 * BRAID_ENGINE_STRIDE {
            BRAID_ENGINE_RANGES[i - BRAID_ENGINE_STRIDE]
        } else {
            BRAID_STACKED_RANGES[i - 2 * BRAID_ENGINE_STRIDE]
        };
        v.push(BraidParamSpec { index: i, name: braid_param_name(i), low, high, stepped });
    }
    v
}
/// The poly voice chooser's index -> voices (the menu).
pub fn braid_poly_voice_count(index: i32) -> i32 {
    [2, 3, 4, 6, 8, 12, 16][index.clamp(0, 6) as usize]
}
/// Braid's synced LFO rates (index 0..21) in quarter notes: 8 bars .. 1/64.
pub fn braid_lfo_sync_beats(index: i32) -> f64 {
    const BARS: [f64; 22] = [
        8.0, 6.0, 4.0, 3.0, 2.0, 1.5, 1.0, 0.75, 0.5, 0.375, 1.0 / 3.0, 0.3125, 0.25, 0.1875, 1.0 / 6.0, 0.125, 1.0 / 12.0, 0.0625, 1.0 / 24.0,
        0.03125, 1.0 / 48.0, 0.015625,
    ];
    4.0 * BARS[index.clamp(0, 21) as usize]
}
/// A channel's Braid state: its saved values over the defaults (non-finite entries keep the default).
pub fn braid_state(model_params: &[f32]) -> Vec<f64> {
    let mut s = braid_defaults();
    for (i, v) in model_params.iter().take(s.len()).enumerate() {
        if v.is_finite() {
            s[i] = *v as f64;
        }
    }
    s
}

pub const BRAID_OSC_TYPE_NAMES: [&str; 25] = [
    "Basic Shapes", "Dual Basic Shapes", "Noisy Shapes", "Square Sync", "Square 5th", "Sub", "Swarm Sine", "Swarm Triangle", "Swarm Saw",
    "Swarm Square", "Harmonic Fm", "Fold Fm", "Squelch", "Simple Fm", "Chip", "Shepard's Pi", "Tarp", "Extratone", "Noise Loop", "Filtered Noise",
    "Bitgrunge", "Crackle", "Rain", "Bubble", "Chord",
];
pub const BRAID_OSC_MACRO_NAMES: [[&str; 2]; 25] = [
    ["Shape", "Tone"], ["Shape", "Detune"], ["Shape", "Rough"], ["Freq 1", "Freq 2"], ["5th Amt", "P Width"], ["Tone", "Aux"],
    ["Motion", "Spacing"], ["Motion", "Spacing"], ["Motion", "Spacing"], ["Motion", "Spacing"], ["Amount", "Ratio"], ["Amount", "Shape"],
    ["Amount", "Feedback"], ["Amount", "Ratio"], ["Tone", "Rate"], ["Rate", "Width"], ["Decay", "Tone"], ["Pitch", "Env Amt"], ["Rate", "Fade"],
    ["Freq", "Width"], ["Freq", "Mult"], ["Density", "Intensity"], ["Tone", "Rate"], ["Density", "Spread"], ["Shape", "Inversion"],
];
pub const BRAID_FILTER_TYPE_NAMES: [&str; 17] = [
    "SVF 12dB", "SVF 24dB", "LP 12dB MS2", "HP 12dB MS2", "BP 12dB OSR", "LP Crunch 12dB", "LP Switched Res", "Filther", "Eq Peak", "Eq Notch",
    "Phaser", "Redux", "Vowel", "Comb +", "Comb -", "Plate Resonator", "Membrane Resonator",
];
pub const BRAID_FILTER_MACRO_NAMES: [[&str; 2]; 17] = [
    ["Q", "L-B-H-N"], ["Q", "L-B-H-N"], ["Q", "Drive"], ["Q", "Drive"], ["Q", "Drive"], ["Q", "Drive"], ["Q", "Lofi"], ["Q", "Drive"],
    ["Boost", "Q"], ["Cut", "Q"], ["Feedb", "Spread"], ["Crush", "Lofi"], ["Q", "Morph"], ["Feedb", "Damp"], ["Feedb", "Damp"], ["Q", "Ratio"],
    ["Q", "Damp"],
];
pub const BRAID_LFO_GEN_NAMES: [&str; 6] = ["Basic Shapes", "Ramp", "Wander", "Alternate", "Euclid", "Pulsate"];
pub const BRAID_LFO_FX_NAMES: [&str; 19] = [
    "None", "Offset", "Attenuverter", "Gate", "Skew Unipolar", "Skew Bipolar", "Unipolarizer", "Quantizer", "S&H", "Independent S&H", "Clipper",
    "Fade In", "Fade Out", "Slew Down", "Slew Up", "Slew Up & Down", "Trig Env", "Comparator", "Scrambler",
];
pub const BRAID_LFO2_WAVE_NAMES: [&str; 6] = ["Sine", "Tri", "Saw Up", "Saw Down", "Rectangle", "Random S&H"];
pub const BRAID_SOURCE_NAMES: [&str; 19] = [
    "A Env", "A M Env", "A LFO 1", "A LFO 1 FX", "A LFO 2", "B Env", "B M Env", "B LFO 1", "B LFO 1 FX", "B LFO 2", "Vel", "Pitch", "PB",
    "Note PB", "Press", "Mod W", "Rand", "Slide", "Spread",
];
pub fn braid_osc_type_name(t: i32) -> &'static str {
    BRAID_OSC_TYPE_NAMES[t.clamp(0, 24) as usize]
}
pub fn braid_osc_macro_name(t: i32, macro_: i32) -> &'static str {
    BRAID_OSC_MACRO_NAMES[t.clamp(0, 24) as usize][(macro_ & 1) as usize]
}
pub fn braid_filter_type_name(t: i32) -> &'static str {
    BRAID_FILTER_TYPE_NAMES[t.clamp(0, 16) as usize]
}
pub fn braid_filter_macro_name(t: i32, macro_: i32) -> &'static str {
    BRAID_FILTER_MACRO_NAMES[t.clamp(0, 16) as usize][(macro_ & 1) as usize]
}
pub fn braid_lfo_gen_name(t: i32) -> &'static str {
    BRAID_LFO_GEN_NAMES[t.clamp(0, 5) as usize]
}
pub fn braid_lfo_fx_name(t: i32) -> &'static str {
    BRAID_LFO_FX_NAMES[t.clamp(0, 18) as usize]
}
pub fn braid_lfo2_wave_name(t: i32) -> &'static str {
    BRAID_LFO2_WAVE_NAMES[t.clamp(0, 5) as usize]
}
pub fn braid_source_name(source: usize) -> &'static str {
    if source < BRAID_SOURCE_COUNT { BRAID_SOURCE_NAMES[source] } else { "" }
}
fn on_off_text(v: f64) -> String {
    if v >= 0.5 { "On".into() } else { "Off".into() }
}
/// Braid's shown text for a parameter value (paramText; "" out of range in the C++).
pub fn braid_param_text(index: usize, v: f64) -> String {
    let round = |x: f64| x.round() as i32;
    if index < 2 * BRAID_ENGINE_STRIDE {
        return match index % BRAID_ENGINE_STRIDE {
            0 | 8 | 9 | 10 | 16 | 17 | 28 | 31 => on_off_text(v),
            1 => braid_osc_type_name(round(v)).into(),
            11 => braid_filter_type_name(round(v)).into(),
            15 => braid_lfo_gen_name(round(v)).into(),
            23 | 25 => braid_lfo_fx_name(round(v)).into(),
            27 => braid_lfo2_wave_name(round(v)).into(),
            12 => {
                if v >= 1000.0 {
                    format!("{:.2} kHz", v / 1000.0)
                } else {
                    format!("{:.0} Hz", v)
                }
            }
            18 | 29 => format!("{:.2} Hz", v),
            20 | 32 => format!("{:.0} deg", v),
            4 => format!("{:+.0} st", v),
            5 => format!("{:+.0} oct", v),
            6 => format!("{:+.0}", v),
            7 => format!("{:+.0} ct", v * 100.0),
            33 | 34 | 35 | 41 | 42 | 43 | 56 => {
                if v < 1.0 {
                    format!("{:.0} ms", v * 1000.0)
                } else {
                    format!("{:.2} s", v)
                }
            }
            54 => format!("{:.1} dB", v),
            53 => {
                if v.abs() < 0.005 {
                    "C".into()
                } else if v < 0.0 {
                    format!("{:.0}L", v.abs() * 50.0)
                } else {
                    format!("{:.0}R", v.abs() * 50.0)
                }
            }
            40 | 51 => ["None", "Trigger", "Loop", "AD Loop"][round(v).clamp(0, 3) as usize].into(),
            55 => {
                if v >= 0.5 { "Glissando".into() } else { "Portamento".into() }
            }
            _ => format!("{:.0}%", v * 100.0),
        };
    }
    match index {
        116 | 117 | 121 => on_off_text(v), // limiter, linkAmp, legato
        120 => {
            if v >= 0.5 { "Poly".into() } else { "Mono".into() }
        }
        122 => format!("{:.0}", braid_poly_voice_count(round(v)) as f64),
        123 => format!("{:.0}", 2f64.powi(round(v))),
        119 => format!("{:.1} dB", 20.0 * v.max(1.0e-6).log10()),
        _ => format!("{:.0}%", v * 100.0),
    }
}

// ---- XML readers: readUtility / sideInputOf / liveUtilityOf, Simpler region, Saturator fit -------------------------
use crate::xml::Element;

fn manual_of(device: &Element, path: &str, fallback: f64) -> f64 {
    device.number(&format!("{path}/Manual"), fallback)
}
fn manual_bool_of(device: &Element, path: &str, fallback: bool) -> bool {
    device.boolean(&format!("{path}/Manual"), fallback)
}
fn has_path(device: &Element, path: &str) -> bool {
    device.path(path).is_some()
}

/// A side-chain input the device names: the set's track id (-1 = none or not a track), and whether
/// Live taps it somewhere LYNX cannot (LYNX's side chain is the insert's post-fader output).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideInput {
    pub on: bool,
    pub track_id: i32,
    pub other_tap: bool,
}
impl Default for SideInput {
    fn default() -> Self {
        Self { on: false, track_id: -1, other_tap: false }
    }
}

/// The side-chain input of Compressor / Glue [DATA: SideChain/OnOff,
/// RoutedInput/Routable/Target "AudioIn/Track.<id>/<tap>", "AudioIn/None"]: the tap is
/// PreFxOut, PostFxOut, PostMixerOut or a device inside the track.
pub fn side_input_of(device: &Element) -> SideInput {
    let mut s = SideInput::default();
    s.on = manual_bool_of(device, "SideChain/OnOff", false);
    if !s.on {
        return s;
    }
    let target = device.value("SideChain/RoutedInput/Routable/Target", "");
    if let Some(rest) = target.strip_prefix("AudioIn/Track.") {
        // strtol: an optional sign, then digits; no digits at all leaves the id untouched
        let bytes = rest.as_bytes();
        let mut i = 0;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
            i += 1;
        }
        let digits_start = i + usize::from(i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-'));
        let mut j = digits_start;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > digits_start {
            if let Ok(id) = rest[..j].trim().parse::<i32>() {
                s.track_id = id;
                s.other_tap = &rest[j..] != "/PostMixerOut";
            }
        }
    }
    s
}

/// A StereoGain (Utility) device as saved [DATA]. LegacyMode [DATA: false in every saved device]:
/// the pre-Live-10 gain, in dB.
pub fn read_utility(device: &Element) -> LiveUtility {
    let mut u = LiveUtility::default();
    u.gain = if device.boolean("LegacyMode", false) {
        gain_of_db(manual_of(device, "LegacyGain", 0.0))
    } else {
        manual_of(device, "Gain", 1.0)
    };
    u.mute = manual_bool_of(device, "Mute", false);
    u.phase_l = manual_bool_of(device, "PhaseInvertL", false);
    u.phase_r = manual_bool_of(device, "PhaseInvertR", false);
    u.mono = manual_bool_of(device, "Mono", false);
    u.bass_mono = manual_bool_of(device, "BassMono", false);
    u.dc_filter = manual_bool_of(device, "DcFilter", false);
    u.channel_mode = (manual_of(device, "ChannelMode", 1.0) as i32).clamp(0, 3);
    u.width = manual_of(device, "StereoWidth", 1.0);
    u.mid_side_on = device.boolean("MidSideBalanceOn", false);
    u.mid_side = manual_of(device, "MidSideBalance", 1.0);
    u.balance = manual_of(device, "Balance", 0.0).clamp(-1.0, 1.0);
    u
}

/// A Utility device on LYNX's Utility as data (`utilityToUtility`): the gain value (LYNX's
/// +-24 dB, the bottom of the knob = mute), the centred balance, and the matrix coefficients
/// mapped -2..2.
#[derive(Clone, Debug, PartialEq)]
pub struct UtilityPlan {
    pub utility: LiveUtility,
    pub gain_value: f32,
    pub balance_value: f32,
    pub matrix_values: [f32; 4], // ll, rl, lr, rr
    pub approximated: Vec<String>,
    pub dropped: Vec<String>,
}
pub fn utility_plan(device: &Element) -> Option<UtilityPlan> {
    if !has_path(device, "Gain") && !has_path(device, "LegacyGain") {
        return None;
    }
    let u = read_utility(device);
    let mut approximated = Vec::new();
    let mut dropped = Vec::new();
    // Gain: LYNX's +-24 dB, the bottom of the knob = mute
    let db = db_of_gain(u.gain);
    let gain_value = if u.mute || u.gain <= 0.0 {
        0.0
    } else {
        let v = lin_value(db, -24.0, 24.0).max(1.0e-4);
        if db > 24.0 || db <= -24.0 {
            approximated.push(format!("gain {db:.1} dB (Utility: -24 \u{2026} +24 dB)"));
        }
        v
    };
    // the balance is in the matrix (Live's constant-power law); LYNX's own balance stays centred
    let m = utility_matrix(&u);
    let fits = m.ll.abs() <= 2.0 && m.rl.abs() <= 2.0 && m.lr.abs() <= 2.0 && m.rr.abs() <= 2.0;
    if !fits {
        approximated.push(if u.balance.abs() > 1.0e-6 {
            format!("width {:.0} % with a balance (Utility's matrix coefficients reach 2)", u.width * 100.0)
        } else {
            format!("width {:.0} % (Utility's matrix reaches 300 %)", u.width * 100.0)
        });
    }
    if u.bass_mono {
        dropped.push(format!("Bass Mono (below {:.0} Hz)", manual_of(device, "BassMonoFrequency", 120.0)));
    }
    if u.dc_filter {
        dropped.push("DC filter".to_string());
    }
    Some(UtilityPlan {
        utility: u,
        gain_value,
        balance_value: 0.5,
        matrix_values: [lin_value(m.ll, -2.0, 2.0), lin_value(m.rl, -2.0, 2.0), lin_value(m.lr, -2.0, 2.0), lin_value(m.rr, -2.0, 2.0)],
        approximated,
        dropped,
    })
}

/// The other way, for the export (decision D: only what is exact): a LYNX Utility slot's
/// parameters [gain, balance, ll, rl, lr, rr] as Live's settings, None when it holds anything
/// Live's device cannot say exactly (a balance, a free matrix).
pub fn live_utility_of(params: &[f32]) -> Option<LiveUtility> {
    let p = params;
    if p.len() < 6 {
        return None;
    }
    if (p[1] - 0.5).abs() > 1.0e-6 {
        return None;
    }
    let mut u = LiveUtility::default();
    if p[0] <= 0.0 {
        u.mute = true;
        u.gain = 1.0;
    } else {
        u.gain = gain_of_db(((p[0] as f64) - 0.5) * 48.0);
    }
    let near = |a: f64, b: f64| (a - b).abs() < 1.0e-6;
    let (ll, rl, lr, rr) = ((p[2] * 4.0 - 2.0) as f64, (p[3] * 4.0 - 2.0) as f64, (p[4] * 4.0 - 2.0) as f64, (p[5] * 4.0 - 2.0) as f64);
    for mode in 0..4 {
        for mono in 0..2 {
            for phase in 0..4 {
                let mut c = u.clone();
                c.channel_mode = mode;
                c.mono = mono != 0;
                c.phase_l = (phase & 1) != 0;
                c.phase_r = (phase & 2) != 0;
                if !utility_is_exact(&c) {
                    continue;
                }
                let m = utility_matrix(&c);
                if near(m.ll, ll) && near(m.rl, rl) && near(m.lr, lr) && near(m.rr, rr) {
                    return Some(c);
                }
            }
        }
    }
    None
}

/// The loop of Classic mode in frames: the part's region [sampleStart, sampleEnd), played from
/// `start` for `length` of what is left, the last `loopLength` of that looping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimplerRegion {
    pub start: f64,
    pub end: f64,
    pub loop_start: f64,
}
pub fn simpler_region(sample_start: f64, sample_end: f64, start: f64, length: f64, loop_length: f64) -> SimplerRegion {
    let span = (sample_end - sample_start).max(0.0);
    let start = sample_start + start.clamp(0.0, 1.0) * span;
    let end = start + length.clamp(0.0, 1.0) * (sample_end - start);
    let loop_start = end - loop_length.clamp(0.0, 1.0) * (end - start);
    SimplerRegion { start, end, loop_start }
}

/// Saturator's curve type (Live's menu order) as Ember: its style (0 tube, 1 tape, 2 transistor)
/// or character (1 .. 28, 0 = none), Ember's drive = Live's drive + driveDb, Ember's output =
/// Live's output + outputDb. [MEASURED 190cz/190da: the fit with the least curve error that is
/// no worse than the old mapping in any of its numbers at any drive 0 .. 12 dB.]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaturatorFit {
    pub name: &'static str,
    pub style: i32,
    pub character: i32,
    pub drive_db: f64,
    pub output_db: f64,
}
pub fn saturator_fit(kind: i32) -> SaturatorFit {
    const FITS: [SaturatorFit; 8] = [
        SaturatorFit { name: "Analog Clip", style: 2, character: 0, drive_db: 0.5, output_db: 0.2 },
        SaturatorFit { name: "Soft Sine", style: 2, character: 0, drive_db: 4.0, output_db: 0.2 },
        SaturatorFit { name: "Bass Shaper", style: 1, character: 0, drive_db: -1.5, output_db: 0.1 },
        SaturatorFit { name: "Medium Curve", style: 2, character: 0, drive_db: 7.5, output_db: 0.1 },
        SaturatorFit { name: "Hard Curve", style: 1, character: 0, drive_db: 17.0, output_db: 0.2 },
        SaturatorFit { name: "Sinoid Fold", style: 0, character: 26, drive_db: -6.5, output_db: 9.9 },
        SaturatorFit { name: "Digital Clip", style: 2, character: 0, drive_db: 0.0, output_db: 0.0 },
        SaturatorFit { name: "Waveshaper", style: 1, character: 0, drive_db: 2.0, output_db: -2.0 },
    ];
    FITS[kind.clamp(0, 7) as usize]
}

/// A Saturator on Ember as data (`saturatorToEmber`, in dB terms before Ember's own parameter
/// mapping): the fit's curve, Live's drive plus the fit offset onto Ember's 0..36 dB drive (what
/// is under 0 dB is its input gain), the output offset onto -18..18 dB.
#[derive(Clone, Debug, PartialEq)]
pub struct SaturatorPlan {
    pub fit: SaturatorFit,
    pub style_value: f32,
    pub character: i32,
    pub pre_drive_db: f64,
    pub drive_db: f64,
    pub drive_value: f32,
    pub input_gain_value: Option<f32>,
    pub output_value: f32,
    pub mix: f32,
    pub approximated: Vec<String>,
    pub dropped: Vec<String>,
}
pub fn saturator_plan(device: &Element) -> Option<SaturatorPlan> {
    if !has_path(device, "PreDrive") || !has_path(device, "PostDrive") {
        return None;
    }
    let fit = saturator_fit(manual_of(device, "Type", 0.0) as i32);
    let mut approximated = Vec::new();
    let mut dropped = Vec::new();
    // [DATA 0 .. 7; the order seen in Live 12.4's menu, round 190cw]: the Ember curve and the
    // drive / output offsets that fit Live's curve best (saturator_fit)
    approximated.push(if fit.character > 0 {
        format!("curve {} as Ember's {} character", fit.name, if fit.character == 26 { "Wavefold" } else { "unknown" })
    } else {
        format!("curve {} as Ember's {}", fit.name, ["tube", "tape", "transistor", "fuzz"][fit.style.clamp(0, 3) as usize])
    });
    // Drive [DATA -36 .. 36 dB; MEASURED 190cz: a gain in dB before the curve] + the type's offset
    let pre_drive_db = manual_of(device, "PreDrive", 0.0);
    let drive_db = pre_drive_db + fit.drive_db;
    let input_gain_value = if drive_db < 0.0 { Some(lin_value(drive_db, -24.0, 24.0)) } else { None };
    if manual_bool_of(device, "ColorOn", false) && (manual_of(device, "BaseDrive", 0.0).abs() > 0.05 || manual_of(device, "ColorDepth", 0.0).abs() > 0.05) {
        dropped.push("Color (the two shaping filters)".to_string());
    }
    if manual_of(device, "PostClip", 0.0) as i32 != 0 {
        dropped.push("output clip".to_string());
    }
    if manual_bool_of(device, "PreDcFilter", false) {
        dropped.push("DC filter".to_string());
    }
    if drive_db < -24.0 {
        approximated.push(format!("drive {:.1} dB (Ember's input: down to -24 dB)", pre_drive_db));
    }
    if drive_db > 36.0 {
        approximated.push(format!("drive {:.1} dB (Ember's drive: up to {:.1} dB for this curve)", pre_drive_db, 36.0 - fit.drive_db));
    }
    Some(SaturatorPlan {
        fit,
        style_value: fit.style as f32 / 3.0,
        character: fit.character,
        pre_drive_db,
        drive_db,
        drive_value: lin_value(drive_db, 0.0, 36.0),
        input_gain_value,
        output_value: lin_value(manual_of(device, "PostDrive", 0.0) + fit.output_db, -18.0, 18.0),
        mix: unit(manual_of(device, "DryWet", 1.0)),
        approximated,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(v: f64, want: f64, tol: f64) -> bool {
        (v - want).abs() <= tol
    }

    // AlsDevices190bqTests.inc als190bq_eq_eight_q_laws_match_the_analog_prototypes
    #[test]
    fn eq8_q_laws() {
        use Eq8Mode::*;
        assert!(near(facet_q(Bell, 0.7071, 1.0), 1.0, 1e-3));
        assert!(near(facet_q(Notch, 2.0, 1.0), 2.8284, 1e-3));
        assert!(near(facet_q(LowCut12, 0.7071, 1.0), 1.0, 1e-3) && near(facet_q(HighCut12, 2.0, 1.0), 2.8284, 1e-3));
        assert!(near(facet_q(LowShelf, 0.71, 1.0), (0.7084 / 0.70710678f64).powf(1.0 / 0.4697), 2e-3));
        assert!(near(facet_q(HighShelf, 1.0, 1.0), (0.8187 / 0.70710678f64).powf(1.0 / 0.4697), 2e-3));
        for (q, qs) in [
            (0.1, 0.3014), (0.2, 0.3999), (0.3, 0.4801), (0.5, 0.6063), (0.71, 0.7084), (1.0, 0.8187), (1.41, 0.9383), (2.0, 1.0675), (3.0, 1.2247),
            (4.0, 1.3399), (6.0, 1.5060), (10.0, 1.7196), (18.0, 1.9694),
        ] {
            assert!(near(eq8_shelf_cookbook_q(q) / qs, 1.0, 6e-4), "q={q}");
        }
        assert!(near(facet_q(LowCut48, 0.1, 1.0), 0.4852, 0.001) && near(facet_q(HighCut48, 0.71, 1.0), 1.0011, 0.001));
        assert!(near(facet_q(LowCut48, 3.0, 1.0), 1.3804, 0.001) && near(facet_q(HighCut48, 10.0, 1.0), 1.6973, 0.001));
        assert!(near(facet_q(LowCut48, 0.5, 1.0), 0.909, 0.002) && near(facet_q(LowCut48, 1.0, 1.0), 1.091, 0.002));
        for (g, q) in [(3.0, 1.4236), (6.0, 2.0), (7.0, 2.24), (9.0, 2.8099), (12.0, 3.9476), (15.0, 5.5462), (-9.0, 2.8099)] {
            assert!(near(eq8_adaptive_q(2.0, g, 1.12), q, 5e-4), "g={g}");
        }
        assert!(near(eq8_adaptive_q(eq8_shelf_cookbook_q(0.71), 3.0, 1.12), 0.5042, 1e-3));
        assert!(near(eq8_adaptive_q(eq8_shelf_cookbook_q(0.71), -12.0, 1.12), 1.3982, 1e-3));
        assert!(near(eq8_adaptive_q(eq8_shelf_cookbook_q(0.71), 15.0, 1.12), 1.9643, 1e-3));
        assert!(near(facet_q(LowShelf, 0.71, eq8_adaptive_q(1.0, 15.0, 1.12)), (1.9643 / 0.70710678f64).powf(1.0 / 0.4697), 5e-3));
        assert!(facet_q(Bell, 18.0, 1.0) < 40.0 && facet_q(LowCut48, 18.0, 1.0) < 2.0 && facet_q(LowCut48, 0.1, 1.0) > 0.4);
        assert!(facet_q(Bell, 0.0, 1.0) >= 0.025);
    }

    // AlsDevices190bqTests.inc: Glue's stepped controls and Range law
    #[test]
    fn glue_laws() {
        assert_eq!(glue_attack_ms(0), 0.01);
        assert_eq!(glue_attack_ms(3), 1.0);
        assert_eq!(glue_attack_ms(6), 30.0);
        assert_eq!(glue_release_ms(0), 100.0);
        assert_eq!(glue_release_ms(3), 600.0);
        assert_eq!(glue_release_ms(5), 1200.0);
        assert_eq!(glue_release_ms(6), 0.0);
        assert_eq!(glue_ratio(0), 2.0);
        assert_eq!(glue_ratio(1), 4.0);
        assert_eq!(glue_ratio(2), 10.0);
        assert_eq!(compressor_lookahead_ms(1), 1.0);
        for (r, stop) in [(10.0, 9.53), (20.0, 21.20), (30.0, 33.0), (40.0, 44.71)] {
            assert!(near(glue_range_db(r), stop, 0.08), "r={r}");
        }
        assert_eq!(glue_range_db(50.0), 60.0);
        assert_eq!(glue_range_db(57.16), 60.0);
        assert_eq!(glue_range_db(70.0), 60.0);
        assert_eq!(glue_range_db(0.0), 0.0);
        assert!(near(db_of_gain(0.0), -200.0, 0.0) && near(db_of_gain(1.0), 0.0, 1e-12) && near(gain_of_db(db_of_gain(2.0)), 2.0, 1e-12));
    }

    fn mat(u: &LiveUtility, ll: f64, rl: f64, lr: f64, rr: f64) {
        let m = utility_matrix(u);
        assert!(near(m.ll, ll, 1e-12) && near(m.rl, rl, 1e-12) && near(m.lr, lr, 1e-12) && near(m.rr, rr, 1e-12), "{m:?}");
    }
    fn mat4(u: &LiveUtility, ll: f64, rl: f64, lr: f64, rr: f64) {
        let m = utility_matrix(u);
        assert!(near(m.ll, ll, 1e-4) && near(m.rl, rl, 1e-4) && near(m.lr, lr, 1e-4) && near(m.rr, rr, 1e-4), "{m:?}");
    }

    // AlsDevices190bqTests.inc als190bq_utility_is_the_same_maths
    #[test]
    fn utility_matrix_law() {
        let mut u = LiveUtility::default();
        mat(&u, 1.0, 0.0, 0.0, 1.0);
        assert!(utility_is_exact(&u));
        u.mono = true;
        mat(&u, 0.5, 0.5, 0.5, 0.5);
        assert!(utility_is_exact(&u));
        u = LiveUtility::default();
        u.width = 0.0;
        mat(&u, 0.5, 0.5, 0.5, 0.5);
        assert!(utility_is_exact(&u));
        u.width = 2.0;
        mat(&u, 1.5, -0.5, -0.5, 1.5);
        assert!(utility_is_exact(&u));
        u.width = 4.0;
        assert!(!utility_is_exact(&u));
        u = LiveUtility::default();
        u.phase_l = true;
        mat(&u, -1.0, 0.0, 0.0, 1.0);
        assert!(utility_is_exact(&u));
        u.phase_r = true;
        mat(&u, -1.0, 0.0, 0.0, -1.0);
        u = LiveUtility::default();
        u.channel_mode = 0;
        mat(&u, 1.0, 0.0, 1.0, 0.0);
        assert!(utility_is_exact(&u));
        u.channel_mode = 2;
        mat(&u, 0.0, 1.0, 0.0, 1.0);
        u.channel_mode = 3;
        mat(&u, 0.0, 1.0, 1.0, 0.0);
        u.phase_l = true;
        mat(&u, 0.0, 1.0, -1.0, 0.0);
        assert!(utility_is_exact(&u));
        u.channel_mode = 0;
        mat(&u, -1.0, 0.0, -1.0, 0.0);
        u = LiveUtility::default();
        u.mid_side_on = true;
        u.mid_side = 0.0;
        mat(&u, 0.5, 0.5, 0.5, 0.5);
        u.mid_side = 2.0;
        mat(&u, 0.5, -0.5, -0.5, 0.5);
        for (m, a, b) in [
            (0.25, 0.625, 0.375), (0.5, 0.75, 0.25), (0.75, 0.875, 0.125), (1.25, 0.875, -0.125), (1.5, 0.75, -0.25),
            (1.75, 0.625, -0.375),
        ] {
            u.mid_side = m;
            mat4(&u, a, b, b, a);
            assert!(utility_is_exact(&u));
        }
        u.mid_side = 1.5;
        u.balance = 0.5;
        mat4(&u, 0.4059, -0.1353, -0.3266, 0.9799);
        assert!(utility_is_exact(&u));
        u = LiveUtility::default();
        u.width = 2.0;
        u.balance = 0.5;
        mat4(&u, 0.8118, -0.2706, -0.6533, 1.9598);
        u = LiveUtility::default();
        u.mono = true;
        u.balance = 0.5;
        mat4(&u, 0.2706, 0.2706, 0.6533, 0.6533);
        u = LiveUtility::default();
        u.balance = 0.5;
        let (bl, br) = utility_balance_gains(0.5);
        assert!(near(bl, 0.5412, 1e-4) && near(br, 1.3066, 1e-4));
        assert!(utility_is_exact(&u));
        assert!(near(utility_balance_gains(0.0).0, 1.0, 1e-12));
        assert!(near(utility_balance_gains(-1.0).1, 0.0, 1e-12));
        assert!(near(utility_balance_gains(-1.0).0, 1.41421356, 1e-6));
        u.bass_mono = true;
        assert!(!utility_is_exact(&u));
    }

    #[test]
    fn reverb_and_simpler_laws() {
        assert!(near(reverb_atrium_decay_sec(2.5), 2.35, 1e-12));
        assert!(near(reverb_atrium_high_mult(1.0, 5.0), 1.0, 1e-12));
        assert!(near(reverb_atrium_high_mult(0.7, 2.5), 1.0 / (1.0 + 0.08 * (-20.0 * 0.7f64.log10()) * 2.5), 1e-12));
        assert!(near(atrium_size_of(100.0) as f64, 0.5, 1e-6));
        assert!(near(atrium_size_of(0.222) as f64, 0.0, 1e-6) && near(atrium_size_of(500.0) as f64, 1.0, 1e-6));
        assert!(near(atrium_early_late_of(1.0, 0.0) as f64, 0.0, 1e-6));
        assert!(near(atrium_early_late_of(0.0, 1.0) as f64, 1.0, 1e-6));
        assert!(near(atrium_early_late_of(0.0, 0.0) as f64, 0.5, 1e-12));
        assert!(near(reverb_input_low_hz(400.0, 2.0), 200.0, 1e-9) && near(reverb_input_high_hz(400.0, 2.0), 800.0, 1e-9));
        assert_eq!(simpler_voices(0), 1);
        assert_eq!(simpler_voices(8), 10);
        assert_eq!(simpler_voices(99), 32);
    }

    // AlsDevices190cfTests.inc als190cf_shared_laws (the shown-text round trips become value checks here:
    // the inverse laws are pinned at the same displayed values the C++ test reads back)
    #[test]
    fn lot2_shared_laws() {
        assert!(near(hz_of_live_note(69.0), 440.0, 1e-9) && near(hz_of_live_note(20.0), 25.96, 0.01) && near(hz_of_live_note(135.0), 19912.1, 0.5));
        assert!(near(live_beat_rate_beats(0), 0.0625, 1e-12) && near(live_beat_rate_beats(4), 0.25, 1e-12));
        assert!(near(live_beat_rate_beats(9), 1.0, 1e-12) && near(live_beat_rate_beats(21), 32.0, 1e-12));
        assert_eq!(delay_sixteenths(0), 1);
        assert_eq!(delay_sixteenths(4), 5);
        assert_eq!(delay_sixteenths(6), 8);
        assert_eq!(delay_sixteenths(7), 16);
        for kind in 0..=3 {
            let v = echoform_sync_value(kind);
            let back = ((v * 4.0).floor() as i32 - 1).clamp(0, 3);
            assert_eq!(back, kind);
        }
        for index in 0..10 {
            let v = echoform_note_value(index);
            let back = ((v * 10.0).floor() as i32).clamp(0, 9);
            assert_eq!(back, index);
        }
        assert_eq!(echoform_note_of(0.25), Some((1, 2)));
        assert_eq!(echoform_note_of(0.75), Some((2, 3)));
        assert_eq!(echoform_note_of(4.0).map(|x| x.0), Some(1));
        assert_eq!(echoform_note_of(1.25), None);
        assert_eq!(echoform_note_of(0.2601), None);
        assert_eq!(echoform_mix_of(0.3, true), 0.3);
        assert_eq!(echoform_mix_of(0.0, false), 0.0);
        assert_eq!(echoform_mix_of(1.0, false), 1.0);
        assert!(near(echoform_mix_of(0.5, false) as f64, 0.5, 1e-6));
        // the linear-law mix keeps the wet:dry ratio the equal-power law would need: atan2 law pinned at 0.25
        assert!(near(echoform_mix_of(0.25, false) as f64, (2.0 / PI * (0.25f64 / 0.75).atan()), 1e-6));
        assert!(near(mod_rate_value(2.0) as f64, (((2.0f64 - 0.01) / 9.99).powf(1.0 / 2.3277)), 1e-6));
    }

    #[test]
    fn lot2_filter_and_dynamics_laws() {
        assert!(near(filter_cutoff_value(1000.0) as f64, (1000.0 / 20.0f64).ln() / (1000.0f64).ln(), 1e-6));
        assert!(near(filter_q_value(2.0) as f64, (2.0 / 0.5f64).ln() / (12.0f64 / 0.5).ln(), 1e-6));
        // the C++ test reads these back as displayed Q values: Q 0.50 / 2.50 / 2.49 / 6.50 / 6.42 / 12.00 (capped)
        assert!(near(filter_q_of_resonance(0.0, true), 0.5, 1e-9));
        assert!(near(filter_q_of_resonance(0.5, true), 2.5, 1e-9));
        assert!(near(filter_q_of_resonance(0.5, false), 2.49, 0.01));
        assert!(near(filter_q_of_resonance(0.75, true), 6.5, 1e-9));
        assert!(near(filter_q_of_resonance(0.75, false), 6.42, 0.01));
        assert!(near(filter_q_of_resonance(1.25, true), 18.5, 1e-9));
        for (r, q) in [(0.05, 0.6053), (0.25, 1.1667), (0.375, 1.7), (0.625, 3.8333), (0.875, 14.5), (0.95, 18.5)] {
            assert!(near(filter_q_of_resonance(r, true) / q, 1.0, 1e-4), "legacy r={r}");
        }
        for (r, q) in [
            (0.05, 0.6051), (0.2, 0.9990), (0.3, 1.3548), (0.6, 3.4792), (0.8, 8.3662), (0.9, 17.8572), (0.95, 23.9835), (0.99, 32.6222),
            (1.0, 35.7807),
        ] {
            assert!(near(filter_q_of_resonance(r, false) / q, 1.0, 2e-3), "new r={r}");
        }
        assert!(near(filter_second_stage_q(0.5), 0.5, 1e-9));
        assert!(near(filter_second_stage_q(2.5), 0.5 + 0.5 / 1.5, 1e-9));
        // lofi round trips at the C++ test's displayed values
        assert!(near(lofi_rate_value(22050.0) as f64, ((44100.0f64 / 22050.0 - 1.0) / 128.0).cbrt(), 1e-6));
        assert!(near(lofi_rate_value(44100.0) as f64, 0.0, 1e-9));
        assert!(near(lofi_bits_value(8.0) as f64, ((65536.0f64 / 256.0 - 1.0) / 2048.0).sqrt(), 1e-6));
        assert!(near(lofi_bits_value(16.0) as f64, 0.0, 1e-9));
        assert!(near(eq_gain_value(6.0) as f64, 24.0 / 36.0, 1e-6) && near(eq_gain_value(-15.0) as f64, 3.0 / 36.0, 1e-6));
        assert!(near(eq_mid_value(1500.0) as f64, (1500.0 / 200.0f64).ln() / (5000.0f64 / 200.0).ln(), 1e-6));
        assert!(near(chorus_rate_value(0.9) as f64, (0.9 / 0.05f64).ln() / (5.0f64 / 0.05).ln(), 1e-6));
        assert!(near(filter_type_value(1) as f64, 1.5 / 3.0, 1e-7));
        // prism / sentry times round-trip in ms (forward laws from the C++ headers restated as inverses here
        // would duplicate them; the values at the C++ test's points are pinned directly)
        assert!(near(prism_attack_value(20.0) as f64, ((20.0f64 - 0.11) / 89.0).powf(1.0 / 3.9), 1e-6));
        assert!(near(prism_release_value(300.0) as f64, ((300.0f64 - 130.0) / 3500.0).cbrt(), 1e-6));
        assert!(near(sentry_attack_value(5.0) as f64, (5.0f64 / 1000.0).powf(0.25), 1e-6));
        assert!(near(sentry_hold_value(20.0) as f64, (20.0f64 / 250.0).powf(0.5), 1e-6));
        assert!(near(sentry_release_value(100.0) as f64, (100.0f64 / 5000.0).cbrt(), 1e-6));
        let compress = prism_above(-0.75);
        let limit = prism_above(-1.0);
        let none = prism_above(0.0);
        assert!(compress.active && !compress.expand && !compress.upward && near(compress.ratio, 4.0, 1e-12));
        assert!(limit.limit && !limit.active == false);
        assert!(!none.active);
        let expand_up = prism_above(0.5);
        assert!(expand_up.active && expand_up.expand && expand_up.upward && near(expand_up.ratio, 2.0, 1e-12));
        let lift = prism_below(0.5);
        let flat = prism_below(1.0);
        let expand_down = prism_below(-3.0);
        assert!(lift.active && !lift.expand && lift.upward && near(lift.ratio, 2.0, 1e-12));
        assert!(flat.limit);
        assert!(expand_down.expand && !expand_down.upward && near(expand_down.ratio, 4.0, 1e-12));
        assert!(near(limiter_lookahead_ms(0), 1.5, 0.0) && near(limiter_lookahead_ms(2), 6.0, 0.0));
        assert!(near(gate_lookahead_ms(0), 0.0, 0.0) && near(gate_lookahead_ms(2), 10.0, 0.0));
        assert!(near(arp_rate_beats(8), 0.5, 1e-12) && near(arp_rate_beats(6), 0.25, 1e-12));
        assert!(near(arp_rate_beats(13), 4.0, 1e-12) && near(arp_rate_beats(0), 0.03125, 1e-12));
        assert_eq!(arp_direction_of(0), (1, true));
        assert_eq!(arp_direction_of(1), (2, true));
        assert_eq!(arp_direction_of(2), (3, true));
        assert_eq!(arp_direction_of(4), (5, true));
        assert_eq!(arp_direction_of(15), (4, true));
        assert_eq!(arp_direction_of(5), (5, false));
        assert_eq!(arp_direction_of(7), (1, false));
    }

    // AlsDevices190ekTests.inc als190ek_drum_buss_rack_is_fitted_to_live (the law parts; the rack
    // renders through Ember/Facet/Crest/Shell stay with the Song-facing port)
    #[test]
    fn lot3_drum_buss_laws() {
        assert!(near(drum_buss_drive_gain_db(0, 1.0), 9.55, 1e-9));
        assert!(near(drum_buss_drive_gain_db(1, 1.0), 15.01, 1e-9));
        assert!(near(drum_buss_drive_gain_db(2, 0.5), 5.78, 1e-9));
        assert!(near(drum_buss_drive_gain_db(1, 0.75), (7.51 + 15.01) / 2.0, 1e-9));
        assert!(near(drum_buss_drive_gain_db(2, 0.0), 0.0, 1e-12));
        assert!(near(drum_buss_drive_gain_db(0, 0.25), 1.95, 1e-12));
        // Boom at amount 0.5 [FITTED]: decay 1 -> +18.65 dB, Q 2.18, HP Q 0.476 at 0.816f; decay 0.2 -> +13.75 dB
        let b1 = drum_buss_boom(0.5, 50.0, 1.0);
        let b02 = drum_buss_boom(0.5, 80.0, 0.2);
        let none = drum_buss_boom(0.0, 50.0, 1.0);
        assert!(near(b1.bell_db, 18.65, 1e-9) && near(b1.bell_q, 2.18, 1e-9) && near(b1.cut_hz, 40.8, 1e-6) && near(b1.cut_q, 0.476, 1e-9));
        assert!(near(b02.bell_db, 13.75, 1e-9) && near(b02.cut_hz, 80.0 * 1.470, 1e-6) && none.bell_db == 0.0 && none.cut_hz == 10.0);
        assert!(near(b02.bell_q, 3.32, 1e-9) && near(b02.cut_q, 0.581, 1e-9));
        // Crunch 0.5 -> +6.32 dB [MEASURED 6.28..6.36]
        assert!(near(drum_buss_crunch_db(0.5), 6.32, 0.01) && drum_buss_crunch_db(0.0) == 0.0);
        // the drive stage: Pentode voice, fitted drive per type, type-EQ proportional to drive,
        // output lowered by the type EQ's 1 kHz prototype gain (computed values pinned)
        let s0 = drum_buss_drive_stage(0, 0.0);
        assert_eq!(s0.voice, DRUMBUSS_VOICE);
        assert!(near(s0.drive_db, 1.97, 1e-12) && near(s0.output_db, -2.21, 1e-12) && near(s0.eq_db, 0.0, 1e-12));
        let s1 = drum_buss_drive_stage(1, 1.0);
        assert!(near(s1.drive_db, 16.98, 1e-12) && near(s1.eq_db, -16.0, 1e-12) && near(s1.output_db, -0.813765, 1e-6), "{s1:?}");
        let s2 = drum_buss_drive_stage(2, 1.0);
        assert!(near(s2.drive_db, 14.23, 1e-12) && near(s2.eq_db, 15.69, 1e-12) && near(s2.output_db, -2.152153, 1e-6), "{s2:?}");
        assert!(near(drum_buss_drive_stage(1, 0.5).drive_db, 9.48, 1e-12));
        assert!(near(drum_buss_drive_stage(2, 0.5).drive_db, 7.75, 1e-12));
        // EQ Three scalar laws (AlsDevicesLot3.cpp eqThreeToPrism)
        assert!(is_floor_gain(0.0003162277571) && !is_floor_gain(0.001));
        assert_eq!(eq_three_slope_db(1.0), 48);
        assert_eq!(eq_three_slope_db(0.0), 24);
        assert!(near(eq_three_band_level_value(1.0) as f64, 0.5, 1e-12));
        assert!(near(eq_three_band_level_value(0.251189) as f64, 0.5 - 12.0 / 60.0, 1e-4));
    }

    // AlsDevices190edTests.inc als190ed_peak_controller_laws (curve part) and
    // AlsDevices190ekTests.inc als190ek_auto_filter_rates_and_depths_are_live_s (law parts)
    #[test]
    fn lot3_peak_and_auto_filter_laws() {
        assert!(near(peak_amount_value(0.0) as f64, 0.5, 1e-12));
        assert!(near(peak_amount_value(1.0) as f64, 0.849590, 1e-6));
        assert!(near(peak_amount_value(-1.0) as f64, 0.150410, 1e-6));
        assert_eq!(peak_amount_value(2.0), 1.0);
        assert!(near(peak_lfo_amount_value(0.5) as f64, 0.849590, 1e-6));
        assert_eq!(peak_lfo_amount_value(1.0), 1.0);
        assert_eq!(peak_lfo_amount_value(-1.0), 0.0);
        assert!(near(peak_lfo_speed_value(1.0) as f64, 0.312891, 1e-6));
        assert!(near(peak_lfo_speed_value(1.6) as f64, 0.374816, 1e-6));
        assert!(near(peak_decay_value(200.0, 120.0) as f64, 0.510358, 1e-6));
        // the curve: c0 = 0.5, LFO +-0.1 and envelope +0.2 -> 0.4 over a span of 0.4; negative turns over
        let up = cutoff_modulation(0.5, 0.1, 0.2, false);
        assert_eq!(up.curve.len(), 33);
        assert!(near(up.curve.first().copied().unwrap_or(-1.0) as f64, 0.4, 1e-6) && near(up.curve.last().copied().unwrap_or(-1.0) as f64, 0.8, 1e-6) && !up.invert);
        assert!(near(up.peak_amount as f64, peak_amount_value(0.2 / 0.4) as f64, 1e-9) && near(up.lfo_amount as f64, peak_lfo_amount_value(0.2 / 0.4) as f64, 1e-9));
        let down = cutoff_modulation(0.5, 0.1, -0.2, false);
        assert!(near(down.curve.first().copied().unwrap_or(-1.0) as f64, 0.6, 1e-6) && down.invert);
        let clipped = cutoff_modulation(0.95, 0.1, 0.0, false);
        assert!(near(clipped.curve.first().copied().unwrap_or(-1.0) as f64, 0.85, 1e-6) && clipped.curve.last().copied() == Some(1.0));
        let falling = cutoff_modulation(0.5, 0.1, 0.0, true);
        assert!(falling.invert && near(falling.curve.first().copied().unwrap_or(-1.0) as f64, 0.6, 1e-6));
        // the new device's synced table is the older one turned round [MEASURED: index 9 = 1.5 beats]
        assert!(near(auto_filter2_synced_beats(9), 1.5, 1e-12) && near(auto_filter2_synced_beats(0), 32.0, 1e-12) && near(auto_filter2_synced_beats(21), 0.0625, 1e-12));
        assert!(near(auto_filter2_synced_beats(12), live_beat_rate_beats(9), 1e-12) && near(auto_filter2_synced_beats(15), 0.5, 1e-12));
        // Lfo_TimeMode at 120 BPM [MEASURED periods 1.000 / 0.799 / 0.750 / 0.500 / 1.126 / 0.375 s]
        assert_eq!(auto_filter2_lfo_beats(0, 1.0, 0.8, 9, 3.0, 120.0), (2.0, false));
        assert_eq!(auto_filter2_lfo_beats(1, 1.0, 0.8, 9, 3.0, 120.0), (1.6, false));
        assert_eq!(auto_filter2_lfo_beats(2, 1.0, 0.8, 9, 3.0, 120.0), (1.5, true));
        assert!(near(auto_filter2_lfo_beats(3, 1.0, 0.8, 9, 3.0, 120.0).0, 1.0, 1e-12));
        assert!(near(auto_filter2_lfo_beats(4, 1.0, 0.8, 9, 3.0, 120.0).0, 2.25, 1e-12));
        assert_eq!(auto_filter2_lfo_beats(5, 1.0, 0.8, 9, 3.0, 120.0), (0.75, true));
        // depths: AF2 Lfo_Amount 0.5 -> 47 st, Envelope_Amount 0.5 -> 48 st; legacy ModHub 30 -> 28.2 st
        let units_per_semitone = 1.0 / 12.0 / CUTOFF_OCTAVES_PER_UNIT;
        let (lfo, _env) = auto_filter_depths(true, 0.5, 0.0);
        assert!(near(lfo, 47.0 * units_per_semitone, 1e-12));
        let (_lfo2, env2) = auto_filter_depths(true, 0.0, 0.5);
        assert!(near(env2, 48.0 * units_per_semitone, 1e-12));
        let (_l, env3) = auto_filter_depths(false, 0.0, 30.0);
        assert!(near(env3, 28.2 * units_per_semitone, 1e-12));
        // shapes [MEASURED 190ei]: 6 = random steps, four a cycle (as 5); triangle starts at its bottom
        assert!(near(auto_filter_lfo_shape_value(6, false) as f64, 1.0, 1e-12));
        assert!(near(auto_filter_lfo_shape_value(5, false) as f64, 1.0, 1e-12));
        assert!(near(auto_filter_lfo_shape_value(2, false) as f64, 0.25, 1e-12));
        assert!(near(auto_filter_lfo_phase(0.0, 2, false, false) as f64, 0.5, 1e-12));
        assert!(near(auto_filter_lfo_phase(0.0, 4, true, true) as f64, 0.0, 1e-12));
        assert!(near(auto_filter_lfo_phase(90.0, 0, true, false) as f64, 0.75, 1e-12));
        // AlsDevices190edTests.inc als190ed_operator_and_drift_become_the_synth: setOscillatorPitch
        let (oct, semi, det) = oscillator_pitch(19.0196);
        assert_eq!((oct, semi), (1, 7));
        assert!(near(det as f64, 1.96, 0.01));
        let (oct, semi, det) = oscillator_pitch(-12.0);
        assert_eq!((oct, semi), (-1, 0));
        assert!(near(det as f64, 0.0, 1e-6));
        let (oct, semi, det) = oscillator_pitch(-19.0196);
        assert_eq!((oct, semi), (-1, -7));
        assert!(near(det as f64, -1.96, 0.01));
    }

    // AlsDevices190fmTests.inc (Hybrid / Roar / Auto Filter type plans, law parts)
    #[test]
    fn lot4_hybrid_roar_and_auto_filter_laws() {
        assert_eq!(HybridAlgorithm::from_index(0), HybridAlgorithm::DarkHall);
        assert_eq!(HybridAlgorithm::from_index(2), HybridAlgorithm::Shimmer);
        assert_eq!(HybridAlgorithm::from_index(99), HybridAlgorithm::DarkHall);
        assert_eq!(HybridRouting::from_index(3), HybridRouting::Convolution);
        // pre-delay: synced sixteenths at 120 BPM = 125 ms each; free time in ms
        assert!(near(hybrid_predelay_ms(true, 0.0, 4.0, 120.0), 500.0, 1e-12));
        assert!(near(hybrid_predelay_ms(false, 0.25, 4.0, 120.0), 250.0, 1e-12));
        // EQ slope: index 4 (the 190fm test's Eq_LowBandSlope) -> 30 dB/oct
        assert_eq!(hybrid_eq_slope_db(4), 30);
        assert_eq!(hybrid_eq_slope_db(0), 6);
        assert_eq!(hybrid_eq_slope_db(99), 60);
        // Halo size: the 190fm shimmer case measures RT 8.0 s; feed its decay back through the law's
        // own RT identity (1.5 + 12.5*size) * mult * diffusion-factor = decay, at fb/diffusion that
        // give mult 1 and factor 0.55 (fb 0, diffusion 0): size = (8/0.55 - 1.5)/12.5, clamped by unit
        assert!(near(halo_size_for_decay(8.0, 0.0, 0.0, 0.0) as f64, 1.0, 1e-9));
        let size = halo_size_for_decay(10.0, 0.5, 0.0, 0.92) as f64;
        let mult = 1.0 + 3.3 * 0.125;
        assert!(near((1.5 + 12.5 * size) * mult * 1.0, 10.0, 1e-4), "size={size}");
        assert!(near(halo_size_for_decay(10.0, 0.5, 12.0, 0.92) as f64, {
            let m2 = 1.0 + 1.2 * 0.5f64.powf(2.5);
            ((10.0f64 / m2 - 1.5) / 12.5).clamp(0.0, 1.0)
        }, 1e-6));
        // Roar shapers [190fm roar test: type 3 stage, type 0 and 4 stages]
        assert_eq!(roar_shaper_name(0), "Soft Sine");
        assert_eq!(roar_shaper_name(3), "Diode Clipper");
        assert_eq!(roar_shaper_name(99), "Shards");
        assert_eq!(roar_shaper_fit(3), RoarShaperFit { kind: RoarShaperKind::Ember, style: 2, character: 18 });
        assert_eq!(roar_shaper_fit(0).style, 2);
        assert_eq!(roar_shaper_fit(1).style, 2);
        assert_eq!(roar_shaper_fit(2).kind, RoarShaperKind::Lofi);
        assert_eq!(roar_shaper_fit(4).style, 0);
        assert_eq!(roar_shaper_fit(5).kind, RoarShaperKind::None);
        assert_eq!(roar_shaper_fit(10).kind, RoarShaperKind::None);
        assert_eq!(RoarRouting::from_index(3), RoarRouting::MultiBand);
        assert_eq!(RoarFilter::from_index(7), RoarFilter::Resampling);
        assert_eq!(RoarFilter::from_index(99), RoarFilter::Other);
        // Roar laws [measured 190kq]: drive 0.5 -> 11.5 dB (the 190fm test reads it back at 0.5)
        assert!(near(roar_drive_db(0.5), 11.5, 1e-12) && near(roar_drive_db(0.0), 0.0, 1e-12) && near(roar_drive_db(2.0), 23.0, 1e-12));
        assert!(near(roar_comp_threshold_db(0.25), -2.5 - 13.0 * 0.25, 1e-12));
        assert!(near(roar_comp_ratio(0.25), 1.0 + 7.5 * 0.25, 1e-12));
        assert!(near(roar_comp_ratio(1.0), 8.5, 1e-12));
        // AlsDevices190fmTests.inc autoFilterPlan checks
        assert_eq!(auto_filter_plan(3, true, 0.0, 0.0).ty, 3);
        assert_eq!(auto_filter_plan(0, false, 0.5, 0.0).ty, 0);
        assert_eq!(auto_filter_plan(4, false, 0.25, 0.0).ty, 2);
        assert!(auto_filter_plan(4, false, 0.25, 0.0).exact);
        assert_eq!(auto_filter_plan(4, false, 0.5, 0.0).ty, 1);
        assert_eq!(auto_filter_plan(4, true, 0.75, 0.0).ty, 3);
        assert_eq!(auto_filter_plan(4, true, 1.0, 0.0).ty, 0);
        assert_eq!(auto_filter_plan(4, false, 0.6, 0.0).ty, 1);
        assert!(!auto_filter_plan(4, false, 0.6, 0.0).exact);
        let dj = auto_filter_plan(5, true, 0.0, -0.5);
        assert_eq!(dj.ty, 0);
        assert!(near(dj.dj_hz, 20000.0 * 0.001f64.sqrt(), 0.01));
        assert!(near(auto_filter_dj_hz(0.5), 20.0 * 1000f64.sqrt(), 0.01));
        assert!(near(auto_filter_dj_hz(-1.0), 20.0, 1e-9) && near(auto_filter_dj_hz(1.0), 20000.0, 1e-6) && near(auto_filter_dj_hz(0.0), 20.0, 1e-12));
        assert_eq!(auto_filter_plan(-1, true, 0.0, 0.0).ty, -1);
        assert_eq!(auto_filter_plan(5, false, 0.0, 0.0).ty, -1);
        assert_eq!(auto_filter_plan(6, true, 0.0, 0.0).name, "Comb");
        assert_eq!(auto_filter_plan(4, false, 0.0, 0.0).name, "Morph");
        // Facet Hz of a Filter cutoff value: 0 -> 20 Hz, 1 -> 20 kHz in Facet's 10..30 kHz log units
        assert!(near(facet_hz_of_filter_cutoff(0.0) as f64, (20.0f64 / 10.0).ln() / 3000f64.ln(), 1e-6));
        assert!(near(facet_hz_of_filter_cutoff(1.0) as f64, (20000.0f64 / 10.0).ln() / 3000f64.ln(), 1e-6));
    }

    // AlsDevices190edTests.inc als190ed_drum_buss_becomes_a_rack (param-mapping parts; the rack
    // itself and its renders stay with the Song-facing port) + 190ek fitted numbers
    #[test]
    fn lot3_drum_buss_plan() {
        let input = DrumBussInput {
            drive_amount: 0.5,
            drive_type: 1,
            damping_hz: 6000.0,
            input_trim_gain: 0.501187, // -6 dB
            boom_amount: 0.3,
            boom_hz: 60.0,
            boom_decay: 1.0,
            transient_shaping: 0.4,
            output_gain: 0.707946, // -3 dB
            enable_compression: true,
            ..Default::default()
        };
        let p = drum_buss_plan(&input);
        assert!(p.comp_on && !p.has_dry_chain && p.shown_macros == 8);
        assert!(near(p.ember_input_value as f64, (-6.0 + 24.0) / 48.0, 1e-4));
        assert!(near(p.stage.drive_db, 9.48, 1e-12) && near(p.ember_drive_value as f64, 9.48 / 36.0, 1e-6));
        assert!(near(p.ember_high_cut_value as f64, 0.598104, 1e-6));
        assert!(near(p.shell_output_value as f64, (-3.0 + 20.0) / 40.0, 1e-4));
        assert!(p.transient_on && !p.transient_invert && near(p.transient_amount as f64, 0.4, 1e-7));
        // the macro sits where Live's control is; Drive at 127 gives 63.5 at 50 %
        assert!(near(p.macro_values[0] as f64, 63.5, 1e-3) && near(p.macro_places[4], 0.3, 1e-12));
        // Boom at 0.3/60 Hz/decay 1 (fitted law pinned in lot3_drum_buss_laws via the same fn)
        let band2 = p.colour_bands.iter().find(|b| b.band == 2).expect("boom bell");
        assert!(near(band2.db, 14.864408, 1e-6) && near(band2.hz, 60.0, 1e-12));
        // colour bells at every setting (190ek drumbuss constants)
        let b0 = p.colour_bands.iter().find(|b| b.band == 0).unwrap();
        assert!(near(b0.hz, DRUMBUSS_LOW_BELL_HZ, 1e-12) && near(b0.db, DRUMBUSS_LOW_BELL_DB, 1e-12));
        assert_eq!(p.colour_bands.len(), 8);
        // each macro line passes through the imported value (nothing moves at import)
        for (line, now, t) in [
            (p.line_drive_drive, p.ember_drive_value as f64, 0.5),
            (p.line_drive_output, p.ember_output_value as f64, 0.5),
            (p.line_drive_eq_gain, lin_value(p.stage.eq_db, -30.0, 30.0) as f64, 0.5),
            (p.line_boom_bell_gain, lin_value(14.864408424177075, -30.0, 30.0) as f64, 0.3),
        ] {
            assert!(near(macro_line_value(line, t) as f64, now, 2e-4), "line={line:?} now={now} t={t}");
        }
        // 41 % wet, negative transient (190ed wet case): dry chain beside, volumes 0.41 / 0.59
        let wet = drum_buss_plan(&DrumBussInput {
            drive_amount: 0.0,
            drive_type: 2,
            damping_hz: 1200.0,
            transient_shaping: -0.45,
            dry_wet: 0.41,
            ..Default::default()
        });
        assert!(wet.has_dry_chain && wet.shown_macros == 10);
        assert!(near(wet.wet_volume, 0.41, 1e-12) && near(wet.dry_volume, 0.59, 1e-12));
        assert!(wet.transient_invert && wet.transient_on && near(wet.transient_amount as f64, 0.45, 1e-7));
        assert!(near(wet.ember_high_cut_value as f64, (1200.0f64 / 1000.0).ln() / 20f64.ln(), 1e-6));
        // line laws at the ends
        assert_eq!(drum_buss_macro_line(0.2, 0.1, 0.9, 0.0), (0.1, 0.9));
        assert_eq!(rack_macro_line(0.1, 0.2, 0.0, 0.9), (0.2, 0.9));
        assert_eq!(rack_macro_line(0.1, 0.2, 1.0, 0.9), (0.1, 0.2));
        let (mn, mx) = rack_macro_line(0.0, 0.5, 0.5, 1.0);
        assert!(near(mn as f64, 0.0, 1e-9) && near(mx as f64, 1.0, 1e-9));
    }

    // AlsDevices190edTests.inc als190ed_eq_three_becomes_prism (data parts)
    #[test]
    fn lot3_eq_three_plan() {
        let p = eq_three_plan([0.501187, 1.412538, 1.0], [true, true, true], 300.0, 3000.0, 1.0);
        assert_eq!(p.slope_db, 48);
        assert!(near(p.lo_hz, 300.0, 1e-12) && near(p.hi_hz, 3000.0, 1e-12));
        assert!(near(p.band_level_db[0], -6.0, 0.01) && near(p.band_level_db[1], 3.0, 0.01) && near(p.band_level_db[2], 0.0, 1e-12));
        assert_eq!(p.alive, 3);
        assert_eq!(p.solo, None);
        assert_eq!(p.output_value, None);
        assert!(!p.clamped);
        // killed band: Low off, High at the -inf floor -> only Mid sounds, soloed; slope 24
        let k = eq_three_plan([1.0, 1.0, 0.000316227757], [false, true, true], 250.0, 2500.0, 0.0);
        assert_eq!(k.slope_db, 24);
        assert_eq!(k.sounds, [false, true, false]);
        assert_eq!(k.solo, Some([0.0, 1.0, 0.0]));
        // all off: Prism's lowest output
        let s = eq_three_plan([1.0, 1.0, 1.0], [false, false, false], 250.0, 2500.0, 1.0);
        assert_eq!(s.alive, 0);
        assert_eq!(s.output_value, Some(0.0));
        assert_eq!(s.solo, Some([0.0, 0.0, 0.0]));
        // swapped crossovers come back in order; a gain under -30 dB (not the floor) flags clamped
        let sw = eq_three_plan([0.01, 1.0, 1.0], [true, true, true], 3000.0, 300.0, 0.0);
        assert!(near(sw.lo_hz, 300.0, 1e-12) && near(sw.hi_hz, 3000.0, 1e-12) && sw.clamped);
    }

    // AlsDevices190fmTests.inc als190fm_hybrid_reverb_algorithm_rack (data parts)
    #[test]
    fn lot4_hybrid_plan() {
        let input = HybridInput {
            routing: 2, // Algorithm only
            algorithm: 0, // Dark Hall
            decay: 3.5,
            size: 0.4,
            damping: 0.3,
            diffusion: 0.8,
            modulation: 0.25,
            bass_multiplier: 1.5,
            bass_crossover: 440.0,
            dry_wet: 0.5,
            eq_low_type: 0,
            eq_low_hz: 80.0,
            eq_low_slope: 4,
            eq_high_type: 1,
            eq_high_gain: 1.0,
            eq_peak1_gain: 2.0, // +6.02 dB
            eq_peak1_hz: 700.0,
            eq_peak1_q: 0.7071,
            eq_peak2_gain: 1.0,
            stereo_width: 1.5,
            predelay_seconds: 0.02,
            ..Default::default()
        };
        let p = hybrid_plan(&input, 120.0).expect("dark hall plan");
        assert!(p.use_algo && !p.use_convo && p.predelay_ms == 20.0 && !p.predelay_clamped);
        assert!(!p.algo.halo);
        // Atrium decay reads back as 3.5 s through the skew law's forward form
        let back = 0.1 + 99.9 * (p.algo.decay_value as f64).powf(5.717);
        assert!(near(back, 3.5, 0.02), "back={back}");
        assert!(near(p.algo.size_value, 0.4, 1e-12) && near(p.algo.high_mult_value, 0.7, 1e-12));
        assert!(near(p.algo.diffusion_value, 0.8, 1e-12) && near(p.algo.modulation_value, 0.25, 1e-12));
        assert!(near(p.algo.predelay_value as f64, 20.0 / 500.0, 1e-9));
        assert!(near(0.5 + 1.5 * p.algo.bass_value as f64, 1.5, 1e-5));
        assert!(near(100.0 + 9900.0 * p.algo.bass_crossover_value as f64, 440.0, 0.01));
        // EQ: low cut band 0 at 80 Hz slope 30, peak1 bell +6.02 dB at 700 Hz; flat high shelf left out
        assert!(p.eq_used && p.eq_bands.len() == 2);
        let low = p.eq_bands.iter().find(|b| b.band == 0).unwrap();
        assert_eq!(low.shape, FacetPlanShape::LowCut);
        assert!(near(low.hz, 80.0, 1e-12) && low.slope_db == 30 && near(low.db, 0.0, 1e-12));
        let peak = p.eq_bands.iter().find(|b| b.band == 1).unwrap();
        assert_eq!(peak.shape, FacetPlanShape::Bell);
        assert!(near(peak.db, 6.02, 0.02) && near(peak.hz, 700.0, 1e-12));
        assert!(p.width_on && near(p.width_matrix.0, 1.25, 1e-12) && near(p.width_matrix.1, -0.25, 1e-12));
        assert!(near(p.decay_macro_place, 3.4 / 59.9, 1e-12));
        // Shimmer -> Halo (190fm): shift -12 -> value 0, feedback 0.4, RT law reaches 8.0 s
        let sh = hybrid_plan(
            &HybridInput { routing: 2, algorithm: 2, decay: 8.0, shimmer: 0.4, pitch_shift: -12.0, diffusion: 0.92, eq_on: false, ..Default::default() },
            120.0,
        )
        .expect("shimmer plan");
        assert!(sh.algo.halo && near(sh.algo.shift_value, 0.0, 1e-12) && near(sh.algo.feedback, 0.4, 1e-12));
        let mult = 1.0 + 1.2 * 0.4f64.powf(2.5);
        assert!(near((1.5 + 12.5 * sh.algo.decay_value as f64) * mult, 8.0, 1e-3));
        assert!(!sh.eq_used && sh.eq_bands.is_empty());
        // Prism algorithm (190fm): its multipliers/crossover on Atrium's controls
        let pr = hybrid_plan(
            &HybridInput {
                routing: 2,
                algorithm: 4,
                decay: 2.0,
                prism_low_multiplier: 1.2,
                prism_high_multiplier: 0.5,
                prism_crossover: 2000.0,
                eq_on: false,
                ..Default::default()
            },
            120.0,
        )
        .expect("prism plan");
        assert!(near(0.5 + 1.5 * pr.algo.bass_value as f64, 1.2, 1e-5));
        assert!(near(0.1 + 0.9 * pr.algo.high_mult_value, 0.5, 1e-5));
        assert!(near(100.0 + 14900.0 * pr.algo.prism_crossover_value as f64, 2000.0, 0.01));
        // convolution-only with no file: not translated; parallel with no file: algo alone
        assert!(hybrid_plan(&HybridInput { routing: 3, algorithm: 0, ..Default::default() }, 120.0).is_none());
        let half = hybrid_plan(&HybridInput { routing: 1, algorithm: 1, ..Default::default() }, 120.0).expect("half plan");
        assert!(half.use_algo && !half.use_convo);
        // predelay held at 500 ms when over
        let pd = hybrid_plan(&HybridInput { routing: 2, predelay_seconds: 0.9, ..Default::default() }, 120.0).unwrap();
        assert!(pd.predelay_clamped && near(pd.predelay_ms, 500.0, 1e-12));
        assert_eq!(convolver_predelay_value(0.0), 0);
        assert!(convolver_predelay_value(500.0) > 900 && convolver_predelay_value(500.0) <= 1000);
    }

    #[test]
    fn lot4_shape_impulse() {
        // stretch x2 by linear resample, no fades (decay >= 19.99 = whole file)
        let mut ir = ImpulseAudio { l: vec![0.0, 1.0], r: vec![1.0, 1.0], rate: 48000.0 };
        shape_impulse(&mut ir, 0.0, 20.0, 2.0);
        assert_eq!(ir.l, vec![0.0, 0.5, 1.0, 0.5]); // past the end the C++ reads 0 (x=1.5 -> halfway to silence)
        // attack fade-in over 2 samples at rate 10 (0.2 s): gains 0, 0.5
        let mut ir = ImpulseAudio { l: vec![1.0, 1.0, 1.0], r: vec![1.0, 1.0, 1.0], rate: 10.0 };
        shape_impulse(&mut ir, 0.2, 20.0, 1.0);
        assert!(near(ir.l[0] as f64, 0.0, 1e-7) && near(ir.l[1] as f64, 0.5, 1e-7) && near(ir.l[2] as f64, 1.0, 1e-7));
        // decay 0.1 s at rate 10: fall = 1 sample, -60 dB at i=1, tail cut below -90 dB keeps ceil(1.5)=2
        let mut ir = ImpulseAudio { l: vec![1.0; 10], r: vec![1.0; 10], rate: 10.0 };
        shape_impulse(&mut ir, 0.0, 0.1, 1.0);
        assert_eq!(ir.l.len(), 2);
        assert!(near(ir.l[1] as f64, 0.001, 1e-7) && near(ir.r[1] as f64, 0.001, 1e-7));
        // empty / dead rate: untouched
        let mut ir = ImpulseAudio { l: vec![], r: vec![], rate: 0.0 };
        shape_impulse(&mut ir, 1.0, 1.0, 2.0);
        assert!(ir.l.is_empty());
    }

    // LiveDev190kkTests.inc livedev190kk_erosion_imports_onto_corrode_with_the_measured_depths (law parts)
    #[test]
    fn lot5_erosion_laws() {
        let p = erosion2_plan(0.5, 1000.0, 0.5, 0.0, 1.0);
        assert!(!p.legacy && near(p.amount_value as f64, 0.5, 1e-12) && p.noise_value == 0.0 && p.stereo_value == 1.0);
        // frequency/width read back through Corrode's forward laws
        assert!(near(20.0 * 900f64.powf(p.frequency_value as f64), 1000.0, 0.5));
        assert!(near(0.1 + 2.4 * p.width_value as f64, 0.5, 1e-4));
        assert!(!p.stereo_partial);
        assert!(erosion2_plan(0.5, 1000.0, 0.5, 0.0, 0.5).stereo_partial);
        // legacy sine: 50 amplitude -> 40.5 µs peak depth; noise wide: 150 -> 51 µs rms at width 0.3, 5 kHz
        let sine = erosion_legacy_plan(2, 5000.0, 50.0, 0.3);
        assert!(sine.legacy && sine.mode == 2 && sine.noise_value == 0.0 && sine.stereo_value == 0.0);
        assert!(near(corrode_sine_depth_us(sine.amount_value as f64), 40.5, 0.1));
        let noise = erosion_legacy_plan(1, 5000.0, 150.0, 0.3);
        assert!(noise.noise_value == 1.0 && noise.stereo_value == 1.0);
        assert!(near(corrode_noise_depth_us(noise.amount_value as f64, 0.3, 5000.0), 51.0, 0.5));
        // the closed-form biquad noise gain matches a long DF2T impulse response's energy (190kk)
        let (b0, b2, a1, a2) = (0.0119, -0.0119, -1.9686, 0.9762);
        let (mut s1, mut s2, mut e) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..200_000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let y = b0 * x + s1;
            s1 = -a1 * y + s2;
            s2 = b2 * x - a2 * y;
            e += y * y;
        }
        assert!(near(biquad_noise_gain(b0, 0.0, b2, a1, a2) / e, 1.0, 1e-6));
    }

    // LiveDev190kkTests.inc livedev190kk_vinyl_distortion_imports_onto_platter / looper / corpus (data parts)
    #[test]
    fn lot5_vinyl_looper_corpus_plans() {
        let v = vinyl_plan(&VinylInput { gain1: 0.5, drive: 0.0, ..Default::default() });
        assert!(near(v.tracing_drive as f64, 0.5, 1e-12) && v.drive == 0.0 && v.hard == 0.0 && v.mono == 0.0);
        assert!(near(50.0 * 360f64.powf(v.tracing_freq_value as f64), 1000.0, 0.5));
        assert!(near(0.1 + 2.9 * v.tracing_width_value as f64, 3.0, 1e-4));
        assert!(near(50.0 * 360f64.powf(v.pinch_freq_value as f64), 684.0, 0.5));
        assert!(near(0.1 + 2.9 * v.pinch_width_value as f64, 0.32, 1e-4));
        assert!(near(v.crackle_density_value as f64, 0.2, 1e-6) && v.tracing_on && v.pinch_on && !v.crackle_note);
        let v2 = vinyl_plan(&VinylInput { soft_hard: 1.0, crackle_volume: 0.3, band2_on: false, ..Default::default() });
        assert!(v2.hard == 1.0 && v2.crackle_note && !v2.pinch_on);
        // Looper follows Monitor (190kk): 1/2 muted Utility, 0/3 Edison
        for m in 0..=3 {
            let p = looper_plan(m, false, 0.0, 1.0);
            assert_eq!(p.kind, if m == 1 || m == 2 { LooperKind::UtilityMuted } else { LooperKind::Edison });
            assert!(!p.loop_only_dropped);
        }
        assert!(looper_plan(0, true, 0.0, 1.0).loop_only_dropped);
        assert!(looper_plan(0, false, 0.5, 1.0).loop_only_dropped);
        assert!(looper_plan(0, false, 0.0, 0.5).loop_only_dropped);
        // Corpus string at tune 0.5 (190kk): kind String, tune reads back 261.7 Hz
        let c = corpus_plan(&CorpusInput { resonance_type: 2.0, frequency: 0.5, ..Default::default() }).expect("string corpus");
        assert_eq!(c.kind, SoundboardKind::String);
        assert!(near(soundboard_tune_hz(0.25), 66.1, 0.1) && near(soundboard_tune_hz(0.5), 261.7, 0.1));
        assert!(near(c.kind_value as f64, 2.0 / 6.0, 1e-7) && soundboard_kind_of(c.kind_value) == SoundboardKind::String);
        assert!(near(c.quality_value as f64, 1.0, 1e-12) && c.string_shapes_note && !c.opening_note && !c.damping_note);
        // the quality gate: pipe/tube with Opening < 95% stays dropped
        assert!(corpus_plan(&CorpusInput { resonance_type: 5.0, tube_opening: 0.5, ..Default::default() }).is_none());
        assert!(corpus_plan(&CorpusInput { resonance_type: 6.0, tube_opening: 0.9, ..Default::default() }).is_none());
        let pipe = corpus_plan(&CorpusInput { resonance_type: 5.0, tube_opening: 0.97, ..Default::default() }).expect("pipe");
        assert_eq!(pipe.kind, SoundboardKind::Pipe);
        assert!(pipe.opening_note && !pipe.string_shapes_note);
        assert!(corpus_plan(&CorpusInput { resonance_type: 5.0, tube_opening: 1.0, ..Default::default() }).map(|p| !p.opening_note).unwrap_or(false));
    }

    #[test]
    fn lot5_midi_rack_zones_and_macros() {
        let full = rack_zone_of(None, None, None, None, RackZone { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 });
        assert!(rack_zone_is_full(&full, 0));
        let vel = rack_zone_of(Some(1.0), Some(127.0), None, None, RackZone { lo: 1, hi: 127, fade_lo: 1, fade_hi: 127 });
        assert!(rack_zone_is_full(&vel, 1));
        let partial = rack_zone_of(Some(10.0), Some(100.0), None, None, RackZone::default());
        assert!(!rack_zone_is_full(&partial, 0) && partial.fade_lo == 10 && partial.fade_hi == 100);
        // macros clamp, absent is 0
        let mut vals = [None; 16];
        vals[3] = Some(200.0);
        vals[5] = Some(-4.0);
        let m = rack_macro_values(&vals);
        assert!(m[3] == 127.0 && m[5] == 0.0 && m[0] == 0.0);
        // a macro-mapped value follows the macro over its range; other channels/macros pass through
        let mut macros = [0.0; 16];
        macros[2] = 127.0;
        assert!(near(live_value_with_macro(0.3, 16, 2, 0.0, 10.0, Some(&macros)), 10.0, 1e-12));
        assert!(near(live_value_with_macro(0.3, 15, 2, 0.0, 10.0, Some(&macros)), 0.3, 1e-12));
        assert!(near(live_value_with_macro(0.3, 16, 99, 0.0, 10.0, Some(&macros)), 0.3, 1e-12));
        assert!(near(live_value_with_macro(0.3, 16, 2, 0.0, 10.0, None), 0.3, 1e-12));
        // plain rack: selector inside the select zone (crossfades included)
        let select = rack_zone_of(Some(0.0), Some(10.0), Some(0.0), Some(10.0), RackZone::default());
        assert!(midi_rack_is_plain(true, &full, &vel, &select, 5, 1));
        assert!(!midi_rack_is_plain(true, &full, &vel, &select, 50, 1));
        assert!(!midi_rack_is_plain(false, &full, &vel, &select, 5, 1));
        assert!(!midi_rack_is_plain(true, &full, &vel, &select, 5, 2));
        assert_eq!(midi_device_label("MidiArpeggiator"), "Arpeggiator");
        assert_eq!(midi_device_label("MidiEffectGroupDevice"), "MIDI Effect Rack");
        assert_eq!(midi_device_label("SomethingElse"), "SomethingElse");
    }

    // Meld190koTests.inc meld190ko_spectral_time_and_resonator_import_onto_timeprism_and_harmonia (data parts)
    #[test]
    fn lot6_spectral_plans() {
        let input = SpectralTimeInput {
            freeze_mode: 1.0,
            retrigger: 1.0,
            sync_interval_beats: 6.0,
            sync_interval_seconds: 0.5,
            fade_in: 0.0056,
            fade_out: 0.04,
            delay_on: 1.0,
            time_seconds: 0.25,
            time_sixteenths: 3.0,
            time_divisions: 15.0,
            feedback: 0.6,
            tilt: 1.0,
            spray: 0.1,
            mask: -0.5,
            stereo_spread: 0.25,
            frequency_shift: 100.0,
            delay_dry_wet: 1.0,
            resolution: 3.0,
            ..Default::default()
        };
        let p = spectral_time_plan(&input);
        let log_law = |v: f32, lo: f64, hi: f64| lo * (hi / lo).powf(v as f64);
        let lin_law = |v: f32, lo: f64, hi: f64| lo + (hi - lo) * v as f64;
        assert!(near(log_law(p.time_value, 0.01, 3.0), 0.25, 1e-4));
        assert!(near(lin_law(p.tilt_value, -2.0, 2.0), 1.0, 1e-5));
        assert!(near(lin_law(p.spray_value, 0.0, 0.4), 0.1, 1e-6) && near(lin_law(p.mask_value, -1.0, 1.0), -0.5, 1e-6));
        assert!(near(lin_law(p.shift_value, -400.0, 400.0), 100.0, 1e-3));
        assert_eq!(step_of(p.resolution_value, 4), 3);
        assert!(near(p.feedback as f64, 0.6, 1e-7));
        assert!(near(spectral_time_delay_seconds(&p, 120.0), 0.25, 1e-4));
        assert!(p.spray_note && !p.manual_freeze_note && !p.onsets_note);
        // synced modes: divisions 15 = 1 bar (2 s at 120 BPM), sixteenths 3 -> 4 * 0.125 s
        let synced = spectral_time_plan(&SpectralTimeInput { time_unit: 1.0, ..input });
        assert!(near(spectral_time_delay_seconds(&synced, 120.0), 2.0, 1e-9), "{}", spectral_time_delay_seconds(&synced, 120.0));
        let six = spectral_time_plan(&SpectralTimeInput { time_unit: 2.0, ..input });
        assert!(near(spectral_time_delay_seconds(&six, 120.0), 0.375, 1e-9)); // TimeSixteenths 3 = 3 sixteenths at 120 BPM
        assert!(near(division_beats(0), 0.0625, 1e-12) && near(division_beats(15), 4.0, 1e-12) && near(division_beats(21), 32.0, 1e-12));
        // note flags
        let manual = spectral_time_plan(&SpectralTimeInput { freezer_on: 1.0, freeze: 1.0, freeze_mode: 0.0, ..Default::default() });
        assert!(manual.manual_freeze_note && !manual.onsets_note);
        let onsets = spectral_time_plan(&SpectralTimeInput { freezer_on: 1.0, freeze_mode: 1.0, retrigger: 0.0, ..Default::default() });
        assert!(onsets.onsets_note);

        // Spectral Resonator (190ko): dial note 57 = 220 Hz regardless of the stored Hz
        let sr = SpectralResonatorInput {
            frequency_dial_mode: 1.0,
            frequency_hz: 300.0,
            frequency_note: 57.0,
            shift: 7.0,
            partial_stretch: 0.5,
            decay_time: 2.0,
            mod_mode: 2.0,
            num_harmonics: 64.0,
            unison: 2.0,
            unison_amount: 0.2,
            input_send_db: -6.0,
            ..Default::default()
        };
        let plan = spectral_resonator_plan(&sr).expect("resonator plan");
        assert!(plan.dial_note && near(plan.frequency_hz, 220.0, 0.05));
        assert!(near(8.2 * (2000.0f64 / 8.2).powf(plan.frequency_value as f64), 220.0, 0.05));
        assert!(near(lin_law(plan.shift_value, -48.0, 48.0), 7.0, 1e-4));
        assert_eq!((1.0 + 255.0 * plan.harmonics_value as f64).round() as i32, 64);
        assert_eq!(harmonia_unison_voices(plan.unison_value), 5);
        assert!(near(0.001 * 20000f64.powf(plan.decay_value as f64), 2.0, 1e-3));
        assert!(near(lin_law(plan.input_value, -24.0, 24.0), -6.0, 1e-4));
        assert_eq!(step_of(plan.mod_mode_value, 4), 2);
        // Hz mode passes the stored frequency through
        let hzplan = spectral_resonator_plan(&SpectralResonatorInput { frequency_hz: 300.0, ..Default::default() }).unwrap();
        assert!(!hzplan.dial_note && near(hzplan.frequency_hz, 300.0, 1e-12));
        // quality gate
        assert!(spectral_resonator_plan(&SpectralResonatorInput { decay_time: 15.0, ..Default::default() }).is_none());
        assert!(spectral_resonator_plan(&SpectralResonatorInput { unison: 3.0, unison_amount: 0.1, ..Default::default() }).is_none());
        assert!(spectral_resonator_plan(&SpectralResonatorInput { mod_mode: 3.0, decay_time: 5.0, ..Default::default() }).is_none());
        assert!(spectral_resonator_plan(&SpectralResonatorInput { mod_mode: 3.0, decay_time: 4.0, ..Default::default() }).is_some());
    }

    // Meld190koTests.inc meld190ko_meld_imports_onto_braid_with_its_values_matrix_and_automation (data parts)
    #[test]
    fn lot6_meld_plan() {
        let mut values = [None; BRAID_PARAM_COUNT];
        values[braid_engine_base(0) + 1] = Some(8.0); // A Osc Type
        values[braid_engine_base(0) + braid_eng::OSC_MACRO1] = Some(0.25);
        values[braid_engine_base(1) + braid_eng::FILTER_FREQ] = Some(1234.5);
        values[BRAID_DRIVE] = Some(0.4);
        values[BRAID_VOLUME] = Some(0.7);
        values[braid_engine_base(0)] = Some(1.0);
        values[braid_engine_base(1)] = Some(0.0);
        let mut row = [0.0; BRAID_SOURCE_COUNT];
        row[BRAID_SRC_VELOCITY] = 0.5;
        let plan = meld_plan(&values, &[(None, row)]);
        // the one given row is row 0; check the copied values and defaults (190ko checks)
        assert_eq!(plan.state.len(), BRAID_STATE_SIZE);
        assert!(plan.state[braid_engine_base(0) + 1] == 8.0);
        assert!(near(plan.state[braid_engine_base(0) + braid_eng::OSC_MACRO1] as f64, 0.25, 1e-7));
        assert!(near(plan.state[braid_engine_base(1) + braid_eng::FILTER_FREQ] as f64, 1234.5, 1e-3));
        assert!(near(plan.state[BRAID_DRIVE] as f64, 0.4, 1e-7) && near(plan.state[BRAID_VOLUME] as f64, 0.7, 1e-7));
        assert!(near(plan.state[braid_engine_base(0) + braid_eng::VOLUME] as f64, -3.0, 1e-7)); // default kept
        assert!(near(plan.state[braid_matrix_index(0, BRAID_SRC_VELOCITY)] as f64, 0.5, 1e-7));
        assert_eq!(plan.engines_on, [true, false]);
        // default matrix pitch bend (0.1458333284) survived -> range round(0.1458*48) = 7 semitones
        assert_eq!(plan.pitch_range, Some(7));
        // names (190ko)
        assert_eq!(braid_live_name(braid_engine_base(1) + 47), "MeldVoice_EngineB_FilterEnvelope_Values_Final");
        assert_eq!(braid_live_name(BRAID_DRIVE), "MeldVoice_Drive");
        assert_eq!(braid_target_name(BRAID_TGT_PER_ENGINE + BRAID_TGT_VOLUME), "B Volume");
        assert_eq!(braid_target_name(BRAID_TGT_PITCH), "A Pitch Mod");
        for i in 0..BRAID_PARAM_COUNT {
            assert!(!braid_live_name(i).is_empty(), "index {i}");
        }
        // defaults: engine B spread detune -0.5, filter freq default 20480
        let d = braid_defaults();
        assert!(near(d[braid_matrix_index(BRAID_TGT_PER_ENGINE, BRAID_SRC_SPREAD)], -0.5, 1e-12));
        assert!(near(d[braid_engine_base(0) + braid_eng::FILTER_FREQ], 20480.0, 1e-9));
        // row-name mismatch is reported; a matching name is not
        let bad = meld_plan(&values, &[(Some("Wrong".into()), row), (Some("A Pitch Mod".into()), [0.0; BRAID_SOURCE_COUNT])]);
        assert_eq!(bad.row_mismatches, vec!["Wrong".to_string()]);
        // automatable: present members with an id, in order (190ko: 7 of them)
        let mut present = [false; BRAID_PARAM_COUNT];
        let mut ids: [Option<String>; BRAID_PARAM_COUNT] = [const { None }; BRAID_PARAM_COUNT];
        let seven = [braid_engine_base(0) + 1, 2usize, 3, BRAID_DRIVE, BRAID_VOLUME, braid_engine_base(1) + 12, 47];
        for (k, idx) in seven.iter().enumerate() {
            present[*idx] = true;
            ids[*idx] = Some(format!("{}", 7000 + k));
        }
        let autos = braid_automatable(&present, &ids);
        assert_eq!(autos.len(), 7);
        assert_eq!(autos[0], ("7000".to_string(), seven[0]));
    }

    // AlsDevices190cfTests.inc als190cf_midi_effects (apply laws + device plans)
    #[test]
    fn midi_note_effect_laws() {
        let note = |key: i32, vel: f32| NoteEdit { key, velocity: vel, length_beats: 1.0 };
        // Pitch -12: down an octave, and out of range plays nothing
        let pitch = pitch_effect_plan(true, -12.0, false, 0.0, 127.0).unwrap();
        assert_eq!(pitch.name(), "Pitch");
        let down = apply_note_effect(&pitch, &note(60, 0.5));
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].key, 48);
        assert!(down[0].velocity == 0.5);
        assert!(apply_note_effect(&pitch, &note(5, 0.5)).is_empty());
        assert!(pitch_effect_plan(false, -12.0, false, 0.0, 127.0).is_none());
        assert!(matches!(pitch_effect_plan(true, 0.0, true, 0.0, 127.0), Some(NoteEffectPlan::Transpose { scale_dropped: true, .. })));
        assert!(matches!(pitch_effect_plan(true, 0.0, false, 10.0, 127.0), Some(NoteEffectPlan::Transpose { scale_dropped: true, .. })));
        // Velocity clip 40..100: ends clamp, middle interpolates (190cf: 1->40, 127->100, 64->70)
        let mut velocity = velocity_effect_plan(true, 0.0, 0.0, 1.0, 127.0, 40.0, 100.0, 0.0, 0.0, 0.0).unwrap();
        let at = |e: &NoteEffectPlan, v: f32| apply_note_effect(e, &note(60, v));
        assert!(near(at(&velocity, 1.0 / 127.0)[0].velocity as f64 * 127.0, 40.0, 1e-3));
        assert!(near(at(&velocity, 1.0)[0].velocity as f64 * 127.0, 100.0, 1e-3));
        assert!(near(at(&velocity, 64.0 / 127.0)[0].velocity as f64 * 127.0, 70.0, 1e-3));
        // Gate 50..100: below the range silent, inside plays; Fixed: always outHigh
        velocity = velocity_effect_plan(true, 0.0, 1.0, 50.0, 50.0, 40.0, 100.0, 0.25, 0.0, 0.8).unwrap();
        assert!(matches!(velocity, NoteEffectPlan::Velocity { curve_dropped: true, random_dropped: true, .. }));
        assert!(at(&velocity, 30.0 / 127.0).is_empty() && at(&velocity, 75.0 / 127.0).len() == 1);
        velocity = velocity_effect_plan(true, 0.0, 2.0, 1.0, 127.0, 40.0, 100.0, 0.0, 0.0, 0.0).unwrap();
        assert!(near(at(&velocity, 0.2)[0].velocity as f64 * 127.0, 100.0, 1e-3));
        // release-velocity operation and missing outs are not converted
        assert!(velocity_effect_plan(true, 1.0, 0.0, 1.0, 127.0, 40.0, 100.0, 0.0, 0.0, 0.0).is_none());
        assert!(velocity_effect_plan(false, 0.0, 0.0, 1.0, 127.0, 40.0, 100.0, 0.0, 0.0, 0.0).is_none());
        // Chord: duplicate keys collapse, velocity factors scale, length rides along (190cf triad)
        let chord = NoteEffectPlan::Chord { chord: vec![(4, 1.0), (7, 0.5), (4, 1.0)], chance_dropped: false, strum_dropped: false, scale_dropped: false };
        let triad = apply_note_effect(&chord, &NoteEdit { key: 60, velocity: 0.8, length_beats: 2.0 });
        assert_eq!(triad.len(), 3);
        assert_eq!((triad[0].key, triad[1].key, triad[2].key), (60, 64, 67));
        assert!(near(triad[2].velocity as f64, 0.4, 1e-6) && triad[2].length_beats == 2.0);
        // Chord device plan: zero shifts skipped, chance/strum flagged, no Shift1 -> None
        let cp = chord_effect_plan(true, [7.0, 0.0, 0.0, 0.0, 0.0, 0.0], [0.5, 1.0, 1.0, 1.0, 1.0, 1.0], [0.5, 1.0, 1.0, 1.0, 1.0, 1.0], 1.0, false).unwrap();
        assert!(matches!(cp, NoteEffectPlan::Chord{ ref chord, chance_dropped: true, strum_dropped: true, .. } if chord == &vec![(7, 0.5f32)]));
        assert!(chord_effect_plan(false, [7.0; 6], [1.0; 6], [1.0; 6], 0.0, false).is_none());
        // Length: 250 ms x 50% at 120 BPM = 0.25 beats; Note Off mode / synced -> None (190cf)
        let len = length_effect_plan(true, false, false, 250.0, 50.0, 120.0).unwrap();
        assert!(matches!(len, NoteEffectPlan::Length { length_beats } if near(length_beats, 0.25, 1e-9)));
        assert!(length_effect_plan(true, true, false, 250.0, 100.0, 120.0).is_none());
        assert!(length_effect_plan(true, false, true, 250.0, 100.0, 120.0).is_none());
        let fixed = apply_note_effect(&len, &note(60, 0.5));
        assert!(fixed[0].length_beats == 0.25);
        // behind an arpeggiator, Chord and Length cannot be written in (AlsImport midiEffectFrom)
        assert!(!note_effect_after_arp(&chord, true) && !note_effect_after_arp(&len, true));
        assert!(note_effect_after_arp(&pitch, true) && note_effect_after_arp(&chord, false));
    }

    // AlsDevices190cfTests.inc als190cf_midi_effects (Arpeggiator) + LiveDev190kkTests.inc rack case
    #[test]
    fn midi_arpeggiator_and_rack_plans() {
        // style 5, synced rate 6 (1/16 = 0.25 beats), gate 61%, steps 1 x +12, retrigger dropped (190cf)
        let arp = arpeggiator_plan(true, 5.0, true, 6.0, 20.0, 61.0, 1.0, 12.0, 0.0, 2.0, false, false, 0.0, 0.0, 0.0, 120.0).unwrap();
        assert_eq!(arp.direction, 5);
        assert!(!arp.direction_exact);
        assert!(near(arp.step_beats as f64, 0.25, 1e-9) && near(arp.gate as f64, 0.61, 1e-6) && arp.range == 2 && arp.enabled());
        assert!(arp.retrigger_dropped && !arp.repeats_dropped && !arp.hold_dropped);
        // free rate: 20 ms at 120 BPM = 0.04 beats; style 14 (Chord Trigger) and missing Mode -> None
        let free = arpeggiator_plan(true, 0.0, false, 8.0, 20.0, 50.0, 0.0, 12.0, 0.0, 0.0, false, false, 0.0, 0.0, 0.0, 120.0).unwrap();
        assert!(near(free.step_beats as f64, 0.04, 1e-6) && free.direction == 1 && free.direction_exact && free.range == 1);
        assert!(arpeggiator_plan(true, 14.0, true, 8.0, 100.0, 50.0, 0.0, 12.0, 0.0, 0.0, false, false, 0.0, 0.0, 0.0, 120.0).is_none());
        assert!(arpeggiator_plan(false, 0.0, true, 8.0, 100.0, 50.0, 0.0, 12.0, 0.0, 0.0, false, false, 0.0, 0.0, 0.0, 120.0).is_none());
        // steps beyond the octave range are flagged
        let many = arpeggiator_plan(true, 0.0, true, 8.0, 100.0, 50.0, 5.0, 7.0, 0.0, 0.0, false, false, 0.0, 0.0, 0.0, 120.0).unwrap();
        assert!(many.range == 4 && many.steps_note);

        // LiveDev190kkTests.inc: two chains, keys 0..59 up 12, 60..127 down 12 (split zone)
        let full = |lo: i32, hi: i32| rack_zone_of(Some(lo as f64), Some(hi as f64), Some(lo as f64), Some(hi as f64), RackZone::default());
        let pc = |st: f64| pitch_effect_plan(true, st, false, 0.0, 127.0).unwrap();
        let split = midi_rack_from_chains(
            true,
            0.0,
            vec![
                (full(0, 59), full(1, 127), full(0, 0), true, vec![MidiRackDevice::Effect(pc(12.0))]),
                (full(60, 127), full(1, 127), full(0, 0), true, vec![MidiRackDevice::Effect(pc(-12.0))]),
            ],
        )
        .unwrap();
        let note = |key: i32, vel: f32| NoteEdit { key, velocity: vel, length_beats: 1.0 };
        let out = apply_note_effect(&split, &note(48, 0.5));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].key, 60);
        let out = apply_note_effect(&split, &note(72, 0.5));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].key, 60);
        assert!(near(out[0].velocity as f64, 0.5, 1e-6));
        // velocity fade chain (190kk): 82 with fade-in 64..100 -> scaled by 19/37; below the fade silent;
        // an inactive chain plays nothing; an empty chain passes the note
        let faded = midi_rack_from_chains(
            true,
            0.0,
            vec![
                (full(0, 127), full(1, 127), full(0, 0), true, vec![]),
                (
                    full(0, 127),
                    rack_zone_of(Some(64.0), Some(127.0), Some(100.0), Some(127.0), RackZone::default()),
                    full(0, 0),
                    true,
                    vec![MidiRackDevice::Effect(pc(12.0))],
                ),
                (full(0, 127), full(1, 127), full(0, 0), false, vec![MidiRackDevice::Effect(pc(5.0))]),
            ],
        )
        .unwrap();
        let out = apply_note_effect(&faded, &note(60, 82.0 / 127.0));
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].key, out[1].key), (60, 72));
        assert!(near(out[1].velocity as f64 * 127.0, 82.0 * 19.0 / 37.0, 0.01));
        assert_eq!(apply_note_effect(&faded, &note(60, 30.0 / 127.0)).len(), 1);
        // an unsupported device stops the rack, by label (190kk: Scale)
        let bad = midi_rack_from_chains(
            true,
            0.0,
            vec![(full(0, 59), full(1, 127), full(0, 0), true, vec![MidiRackDevice::Unsupported("Scale".into())])],
        );
        assert_eq!(bad, Err("Scale".to_string()));
        // a switched-off rack passes its notes unchanged (190kk m10)
        let off = midi_rack_plan(false, 40.0, vec![]).unwrap();
        assert_eq!(apply_note_effect(&off, &note(60, 0.5)), vec![note(60, 0.5)]);
    }

    // BraidParams.cpp: specs, names and paramText (values read off the C++ tables/formats)
    #[test]
    fn braid_specs_and_param_texts() {
        let specs = braid_engine_params();
        assert_eq!(specs.len(), BRAID_PARAM_COUNT);
        assert_eq!(braid_param_name(braid_engine_base(0) + braid_eng::OSC_MACRO1), "A Osc Macro 1");
        assert_eq!(braid_param_name(braid_engine_base(1) + braid_eng::FILTER_FREQ), "B Filter Freq");
        assert_eq!(braid_param_name(BRAID_DRIVE), "Drive");
        assert_eq!(braid_param_name(999), "");
        let ff = &specs[braid_engine_base(1) + braid_eng::FILTER_FREQ];
        assert!(ff.low == 20.0 && ff.high == 20480.0 && !ff.stepped);
        let osc = &specs[braid_engine_base(0) + braid_eng::OSC_TYPE];
        assert!(osc.low == 0.0 && osc.high == 24.0 && osc.stepped);
        let vol = &specs[BRAID_VOLUME];
        assert!(vol.low == 0.0 && near(vol.high, 1.99526238, 1e-12) && !vol.stepped);
        assert!(specs[0].stepped && specs[0].high == 1.0);
        assert!(specs[122].stepped && specs[122].high == 6.0);
        assert!(near(specs[braid_engine_base(0) + braid_eng::VOLUME].low, -50.0, 0.0));
        assert!(near(specs[braid_engine_base(0) + braid_eng::VOLUME].high, 24.0, 0.0));
        assert_eq!(braid_osc_type_name(8), "Swarm Saw");
        assert_eq!(braid_osc_type_name(99), "Chord");
        assert_eq!(braid_osc_macro_name(3, 1), "Freq 2");
        assert_eq!(braid_filter_type_name(16), "Membrane Resonator");
        assert_eq!(braid_filter_macro_name(8, 0), "Boost");
        assert_eq!(braid_lfo_gen_name(5), "Pulsate");
        assert_eq!(braid_lfo_fx_name(2), "Attenuverter");
        assert_eq!(braid_lfo2_wave_name(5), "Random S&H");
        assert_eq!(braid_source_name(10), "Vel");
        assert_eq!(braid_source_name(99), "");
        assert_eq!(braid_poly_voice_count(0), 2);
        assert_eq!(braid_poly_voice_count(5), 12);
        assert_eq!(braid_poly_voice_count(99), 16);
        assert!(near(braid_lfo_sync_beats(0), 32.0, 1e-12) && near(braid_lfo_sync_beats(6), 4.0, 1e-12) && near(braid_lfo_sync_beats(15), 0.5, 1e-12) && near(braid_lfo_sync_beats(21), 0.0625, 1e-12));
        let a = braid_engine_base(0);
        assert_eq!(braid_param_text(a + 0, 1.0), "On");
        assert_eq!(braid_param_text(a + 0, 0.0), "Off");
        assert_eq!(braid_param_text(a + 1, 8.0), "Swarm Saw");
        assert_eq!(braid_param_text(a + 11, 1.0), "SVF 24dB");
        assert_eq!(braid_param_text(a + 15, 3.0), "Alternate");
        assert_eq!(braid_param_text(a + 23, 2.0), "Attenuverter");
        assert_eq!(braid_param_text(a + 27, 5.0), "Random S&H");
        assert_eq!(braid_param_text(a + 40, 2.0), "Loop");
        assert_eq!(braid_param_text(a + 55, 0.0), "Portamento");
        assert_eq!(braid_param_text(a + 55, 1.0), "Glissando");
        assert_eq!(braid_param_text(a + 12, 1500.0), "1.50 kHz");
        assert_eq!(braid_param_text(a + 12, 440.0), "440 Hz");
        assert_eq!(braid_param_text(a + 18, 2.0), "2.00 Hz");
        assert_eq!(braid_param_text(a + 20, 90.0), "90 deg");
        assert_eq!(braid_param_text(a + 4, -12.0), "-12 st");
        assert_eq!(braid_param_text(a + 5, 1.0), "+1 oct");
        assert_eq!(braid_param_text(a + 7, 0.25), "+25 ct");
        assert_eq!(braid_param_text(a + 33, 0.25), "250 ms");
        assert_eq!(braid_param_text(a + 56, 2.5), "2.50 s");
        assert_eq!(braid_param_text(a + 54, -3.0), "-3.0 dB");
        assert_eq!(braid_param_text(a + 53, 0.0), "C");
        assert_eq!(braid_param_text(a + 53, -0.5), "25L");
        assert_eq!(braid_param_text(a + 53, 0.5), "25R");
        assert_eq!(braid_param_text(a + 2, 0.25), "25%");
        assert_eq!(braid_param_text(braid_engine_base(1) + 12, 2000.0), "2.00 kHz");
        assert_eq!(braid_param_text(116, 1.0), "On");
        assert_eq!(braid_param_text(120, 1.0), "Poly");
        assert_eq!(braid_param_text(120, 0.0), "Mono");
        assert_eq!(braid_param_text(122, 5.0), "12");
        assert_eq!(braid_param_text(123, 2.0), "4");
        assert_eq!(braid_param_text(BRAID_VOLUME, 1.0), "0.0 dB");
        assert_eq!(braid_param_text(BRAID_VOLUME, 0.5011858344), "-6.0 dB");
        assert_eq!(braid_param_text(BRAID_DRIVE, 0.4), "40%");
        let mut mp = vec![0.0f32; BRAID_STATE_SIZE];
        mp[BRAID_DRIVE] = f32::NAN;
        mp[braid_engine_base(1) + braid_eng::VOLUME] = f32::NAN;
        mp[braid_engine_base(0) + 1] = 8.0;
        let st = braid_state(&mp);
        assert_eq!(st.len(), BRAID_STATE_SIZE);
        assert!(near(st[BRAID_DRIVE], 0.0, 1e-12) && near(st[braid_engine_base(0) + 1], 8.0, 1e-12));
        assert!(near(st[braid_engine_base(1) + braid_eng::VOLUME], -3.0, 1e-12));
    }

    #[test]
    fn decode_impulse_wave_and_aiff() {
        // -- WAVE builders -----------------------------------------------------
        fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = id.to_vec();
            v.extend((body.len() as u32).to_le_bytes());
            v.extend(body);
            if body.len() % 2 == 1 {
                v.push(0);
            }
            v
        }
        fn fmt(tag: u16, ch: u16, rate: u32, bits: u16) -> Vec<u8> {
            let mut b = Vec::new();
            b.extend(tag.to_le_bytes());
            b.extend(ch.to_le_bytes());
            b.extend(rate.to_le_bytes());
            b.extend((rate * ch as u32 * bits as u32 / 8).to_le_bytes());
            b.extend((ch * bits / 8).to_le_bytes());
            b.extend(bits.to_le_bytes());
            b
        }
        fn wave(chunks: &[Vec<u8>]) -> Vec<u8> {
            let mut v = b"RIFF".to_vec();
            let body: Vec<u8> = chunks.concat();
            v.extend((4 + body.len() as u32).to_le_bytes());
            v.extend(b"WAVE");
            v.extend(body);
            v
        }
        // mono 16-bit PCM: 0, 16384, -32768, 32767
        let mut data = Vec::new();
        for s in [0i16, 16384, -32768, 32767] {
            data.extend(s.to_le_bytes());
        }
        let ir = decode_impulse(&wave(&[chunk(b"fmt ", &fmt(1, 1, 44100, 16)), chunk(b"data", &data)])).unwrap();
        assert!(near(ir.rate, 44100.0, 1e-9) && ir.l.len() == 4);
        assert!(near(ir.l[0] as f64, 0.0, 1e-9) && near(ir.l[1] as f64, 0.5, 1e-9) && near(ir.l[2] as f64, -1.0, 1e-9));
        assert!(near(ir.l[3] as f64, 32767.0 / 32768.0, 1e-7) && ir.r == ir.l);
        // stereo float32
        let mut data = Vec::new();
        for s in [0.25f32, -0.5, 1.0, -1.0] {
            data.extend(s.to_le_bytes());
        }
        let ir = decode_impulse(&wave(&[chunk(b"fmt ", &fmt(3, 2, 48000, 32)), chunk(b"data", &data)])).unwrap();
        assert!(ir.l == vec![0.25, 1.0] && ir.r == vec![-0.5, -1.0]);
        // 8-bit and 24-bit PCM
        let ir = decode_impulse(&wave(&[chunk(b"fmt ", &fmt(1, 1, 22050, 8)), chunk(b"data", &[128, 255, 0])])).unwrap();
        assert!(near(ir.l[0] as f64, 0.0, 1e-9) && near(ir.l[1] as f64, 127.0 / 128.0, 1e-7) && near(ir.l[2] as f64, -1.0, 1e-9));
        let ir = decode_impulse(&wave(&[chunk(b"fmt ", &fmt(1, 1, 22050, 24)), chunk(b"data", &[0, 0, 0x40, 0, 0, 0x80])])).unwrap();
        assert!(near(ir.l[0] as f64, 0.5, 1e-9) && near(ir.l[1] as f64, -1.0, 1e-9));
        // WAVE_FORMAT_EXTENSIBLE carrying PCM16 in its subformat tag
        let mut fmtx = fmt(0xfffe, 1, 44100, 16);
        fmtx.extend([22u8, 0, 16, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // subformat GUID starts at byte 24 of the fmt body: tag word first
        fmtx[24] = 1;
        fmtx[25] = 0;
        let mut data = Vec::new();
        data.extend(16384i16.to_le_bytes());
        let ir = decode_impulse(&wave(&[chunk(b"fmt ", &fmtx), chunk(b"data", &data)])).unwrap();
        assert!(near(ir.l[0] as f64, 0.5, 1e-9));
        // rejections: not WAVE, no data, bad tag/bits, empty data
        let mut riff = b"RIFF".to_vec();
        riff.extend(4u32.to_le_bytes());
        riff.extend(b"XXXX");
        assert!(decode_impulse(&riff).is_none());
        assert!(decode_impulse(&wave(&[chunk(b"fmt ", &fmt(1, 1, 44100, 16))])).is_none());
        assert!(decode_impulse(&wave(&[chunk(b"fmt ", &fmt(6, 1, 44100, 16)), chunk(b"data", &[0, 0])])).is_none());
        assert!(decode_impulse(&wave(&[chunk(b"fmt ", &fmt(1, 1, 44100, 16)), chunk(b"data", &[])])).is_none());
        assert!(decode_impulse(&[]).is_none() && decode_impulse(b"RI") .is_none());

        // -- AIFF builders -----------------------------------------------------
        fn be_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = id.to_vec();
            v.extend((body.len() as u32).to_be_bytes());
            v.extend(body);
            if body.len() % 2 == 1 {
                v.push(0);
            }
            v
        }
        fn rate80(rate: f64) -> [u8; 10] {
            // 80-bit extended: value = mantissa * 2^(exp-16383-63)
            let exp = rate.log2().floor() as i32;
            let mantissa = (rate * 2f64.powi(63 - exp)).round() as u64;
            let e = (exp + 16383) as u16;
            let mut out = [0u8; 10];
            out[0..2].copy_from_slice(&e.to_be_bytes());
            out[2..10].copy_from_slice(&mantissa.to_be_bytes());
            out
        }
        fn comm(ch: i16, frames: u32, bits: i16, rate: f64, comp: Option<&[u8; 4]>) -> Vec<u8> {
            let mut b = Vec::new();
            b.extend(ch.to_be_bytes());
            b.extend(frames.to_be_bytes());
            b.extend(bits.to_be_bytes());
            b.extend(rate80(rate));
            if let Some(c) = comp {
                b.extend(c);
            }
            b
        }
        fn ssnd(samples: &[u8]) -> Vec<u8> {
            let mut b = Vec::new();
            b.extend(0u32.to_be_bytes()); // offset
            b.extend(0u32.to_be_bytes()); // block size
            b.extend(samples);
            b
        }
        fn aiff(form: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
            let mut v = b"FORM".to_vec();
            let body: Vec<u8> = chunks.concat();
            v.extend((4 + body.len() as u32).to_be_bytes());
            v.extend(form);
            v.extend(body);
            v
        }
        // stereo 16-bit big-endian at 44100: (16384, -16384), (-32768, 0)
        let mut samples = Vec::new();
        for s in [16384i16, -16384, -32768, 0] {
            samples.extend(s.to_be_bytes());
        }
        let ir = decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(2, 2, 16, 44100.0, None)), be_chunk(b"SSND", &ssnd(&samples))])).unwrap();
        assert!(near(ir.rate, 44100.0, 0.01) && ir.l.len() == 2);
        assert!(near(ir.l[0] as f64, 0.5, 1e-9) && near(ir.r[0] as f64, -0.5, 1e-9) && near(ir.l[1] as f64, -1.0, 1e-9) && near(ir.r[1] as f64, 0.0, 1e-9));
        // mono 8-bit: sign-extended by the (u << 24) law: 0x40 -> 0.5, 0xC0 -> -0.5
        let ir = decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(1, 2, 8, 22050.0, None)), be_chunk(b"SSND", &ssnd(&[0x40, 0xC0]))])).unwrap();
        assert!(near(ir.l[0] as f64, 0.5, 1e-9) && near(ir.l[1] as f64, -0.5, 1e-9) && ir.r == ir.l);
        // AIFC sowt 16-bit little-endian
        let mut samples = Vec::new();
        for s in [8192i16, -8192] {
            samples.extend(s.to_le_bytes());
        }
        let ir = decode_impulse(&aiff(b"AIFC", &[be_chunk(b"COMM", &comm(1, 2, 16, 48000.0, Some(b"sowt"))), be_chunk(b"SSND", &ssnd(&samples))])).unwrap();
        assert!(near(ir.l[0] as f64, 0.25, 1e-9) && near(ir.l[1] as f64, -0.25, 1e-9) && near(ir.rate, 48000.0, 0.01));
        // AIFC fl32: bits in COMM are ignored (forced 32), samples are float bits
        let mut samples = Vec::new();
        for s in [0.125f32, -0.25] {
            samples.extend(s.to_bits().to_be_bytes());
        }
        let ir = decode_impulse(&aiff(b"AIFC", &[be_chunk(b"COMM", &comm(1, 2, 16, 48000.0, Some(b"fl32"))), be_chunk(b"SSND", &ssnd(&samples))])).unwrap();
        assert!(near(ir.l[0] as f64, 0.125, 1e-9) && near(ir.l[1] as f64, -0.25, 1e-9));
        // an unknown compression is refused, as are zero channels / zero frames / bad bits
        assert!(decode_impulse(&aiff(b"AIFC", &[be_chunk(b"COMM", &comm(1, 2, 16, 48000.0, Some(b"ulaw"))), be_chunk(b"SSND", &ssnd(&[0, 0, 0, 0]))])).is_none());
        assert!(decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(0, 2, 16, 48000.0, None)), be_chunk(b"SSND", &ssnd(&[0, 0]))])).is_none());
        assert!(decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(1, 0, 16, 48000.0, None)), be_chunk(b"SSND", &ssnd(&[0, 0]))])).is_none());
        assert!(decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(1, 2, 12, 48000.0, None)), be_chunk(b"SSND", &ssnd(&[0, 0, 0]))])).is_none());
        // truncated SSND: only whole frames that fit are read
        let ir = decode_impulse(&aiff(b"AIFF", &[be_chunk(b"COMM", &comm(1, 10, 16, 48000.0, None)), be_chunk(b"SSND", &ssnd(&[0x40, 0x00]))])).unwrap();
        assert_eq!(ir.l.len(), 1);
    }

    // AlsDevices190fmTests.inc als190fm_hybrid_reverb_convolution (Convolver slot part)
    #[test]
    fn convolver_slot_packing() {
        let i32le = |b: &[u8], o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        // makeWavFloat: header + interleaved samples, read back by decode_impulse's WAVE branch
        let wav = make_wav_float(&[vec![0.25, -0.5], vec![1.0, -1.0]], 48000);
        assert_eq!(wav.len(), 44 + 16);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(i32le(&wav, 4), 36 + 16);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 3); // float tag
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 2); // channels
        assert_eq!(i32le(&wav, 24), 48000);
        assert!(make_wav_float(&[], 48000).is_empty());
        let back = decode_impulse(&wav).unwrap();
        assert!(back.l == vec![0.25, -0.5] && back.r == vec![1.0, -1.0] && back.rate == 48000.0);
        // shorter channel zero-pads (FlSamplers law)
        let wav2 = make_wav_float(&[vec![1.0, 2.0], vec![3.0]], 44100);
        let back2 = decode_impulse(&wav2).unwrap();
        assert!(back2.l == vec![1.0, 2.0] && back2.r == vec![3.0, 0.0]);
        // flatMap: 80 bytes, version/points header
        let mut m = Vec::new();
        convolver_flat_map(&mut m, 6, 2.5, 0.5);
        assert_eq!(m.len(), 80);
        assert_eq!(i32le(&m, 0), 6);
        assert_eq!(i32le(&m, 4), 3);
        assert_eq!(i32le(&m, 8), 2);
        assert_eq!(f64::from_le_bytes(m[12..20].try_into().unwrap()), 0.0);
        assert_eq!(f64::from_le_bytes(m[20..28].try_into().unwrap()), 0.5);
        // the slot (190fm): params dry 0 / wet 1 / separations centred; blob unpacks, file empty
        let ir = ImpulseAudio { l: vec![0.25, -0.5, 0.75], r: vec![1.0, -1.0, 0.125], rate: 48000.0 };
        let (params, blob) = convolver_slot_state(&ir, 100.0, true);
        assert!(params[0] == 0.0 && params[1] == 1.0 && near(params[2] as f64, 0.5, 1e-6) && near(params[3] as f64, 0.5, 1e-6));
        assert_eq!(&blob[0..4], b"LXCV");
        let (fl, file) = convolver_unpack_blob(&blob).unwrap();
        assert!(file.is_empty());
        // version-15 header: marker, raw params, two zero bytes, embedded WAV length + WAV
        assert_eq!(i32le(&fl, 0), 0xf0003);
        assert_eq!([i32le(&fl, 4), i32le(&fl, 8), i32le(&fl, 12), i32le(&fl, 16)], [0, 1000, 0, 0]);
        assert!(fl[20] == 0 && fl[21] == 0);
        let wav_len = i32le(&fl, 22) as usize;
        let embedded = &fl[26..26 + wav_len];
        let audio = decode_impulse(embedded).unwrap();
        assert_eq!(audio.l.len(), 3);
        assert!(near(audio.r[2] as f64, 0.125, 1e-9) && near(audio.rate, 48000.0, 1e-9));
        // editor header: -1, -1, 0, secs, 0.02f
        let h = 26 + wav_len;
        assert_eq!(f64::from_le_bytes(fl[h..h + 8].try_into().unwrap()), -1.0);
        assert_eq!(f64::from_le_bytes(fl[h + 16..h + 24].try_into().unwrap()), 0.0);
        assert!(near(f64::from_le_bytes(fl[h + 24..h + 32].try_into().unwrap()), 3.0 / 48000.0, 1e-15));
        assert_eq!(f32::from_le_bytes(fl[h + 32..h + 36].try_into().unwrap()), 0.02);
        // flags + knobs page at the tail: [0,0,1,normalise], 0, [0, pre, 0, 0, 1000]
        let tail = &fl[fl.len() - 28..];
        assert_eq!(&tail[0..4], &[0, 0, 1, 1]);
        assert_eq!(i32le(tail, 4), 0);
        assert_eq!(i32le(tail, 8), 0);
        let pre = i32le(tail, 12);
        assert!(near((7f64.powf(pre as f64 / 1000.0) - 1.0) * 83.333333, 100.0, 0.3), "pre={pre}");
        assert_eq!([i32le(tail, 16), i32le(tail, 20), i32le(tail, 24)], [0, 0, 1000]);
        // normalise off flips only the flag byte
        let (_, blob2) = convolver_slot_state(&ir, 100.0, false);
        let (fl2, _) = convolver_unpack_blob(&blob2).unwrap();
        assert_eq!(fl2[fl2.len() - 28 + 3], 0);
        // params round trip over the ranges (toParams/fromParams)
        assert_eq!(convolver_from_params([0.0, 1.0, 0.5, 0.25]), [0, 1000, 0, -500]);
        assert_eq!(convolver_to_params([2000, -5, 0, 0]), [1.0, 0.0, 0.5, 0.5]);
        // pack/unpack rejects truncation and bad magic/version
        let mut bad = blob.clone();
        bad.truncate(10);
        assert!(convolver_unpack_blob(&bad).is_none());
        let mut bad2 = blob.clone();
        bad2[0] = b'X';
        assert!(convolver_unpack_blob(&bad2).is_none());
        let mut bad3 = blob.clone();
        bad3[4] = 2;
        assert!(convolver_unpack_blob(&bad3).is_none());
        // a file part rides along after the state
        let packed = convolver_pack_blob(b"state", b"file-bytes");
        assert_eq!(convolver_unpack_blob(&packed), Some((b"state".to_vec(), b"file-bytes".to_vec())));
    }

    fn parsed(xml: &str) -> crate::xml::Document {
        let mut doc = crate::xml::Document::default();
        doc.parse(xml.to_string()).expect("test XML parses");
        doc
    }
    fn utility_xml(gain: f64, mute: bool, phase_l: bool, channel_mode: i32, width: f64, mono: bool, balance: f64, bass_mono: bool) -> String {
        // AlsDevices190bqTests.inc's device(): parameters as Manual, flags as Manual booleans.
        let b = |v: bool| if v { "true" } else { "false" };
        format!(
            "<StereoGain><Gain><Manual Value=\"{gain}\" /></Gain><Mute><Manual Value=\"{}\" /></Mute>\
             <PhaseInvertL><Manual Value=\"{}\" /></PhaseInvertL><PhaseInvertR><Manual Value=\"false\" /></PhaseInvertR>\
             <Mono><Manual Value=\"{}\" /></Mono><BassMono><Manual Value=\"{}\" /></BassMono>\
             <ChannelMode><Manual Value=\"{channel_mode}\" /></ChannelMode><StereoWidth><Manual Value=\"{width}\" /></StereoWidth>\
             <Balance><Manual Value=\"{balance}\" /></Balance></StereoGain>",
            b(mute),
            b(phase_l),
            b(mono),
            b(bass_mono)
        )
    }

    // AlsDevices190bqTests.inc (round 190bq): readUtility / utilityToUtility / liveUtilityOf.
    #[test]
    fn utility_read_plan_and_back() {
        // an exact case round-trips: the plan's parameters give the same settings back
        let doc = parsed(&utility_xml(2.0, false, false, 0, 1.0, false, 0.0, false));
        let live = read_utility(&doc.root().unwrap());
        assert!(near(live.gain, 2.0, 1e-12) && live.channel_mode == 0 && !live.mono);
        assert!(utility_is_exact(&live));
        let plan = utility_plan(&doc.root().unwrap()).unwrap();
        assert!(plan.approximated.is_empty() && plan.dropped.is_empty());
        assert_eq!(plan.balance_value, 0.5);
        let back = live_utility_of(&[plan.gain_value, plan.balance_value, plan.matrix_values[0], plan.matrix_values[1], plan.matrix_values[2], plan.matrix_values[3]]);
        let back = back.expect("the exact case is exportable");
        let (m, bm) = (utility_matrix(&live), utility_matrix(&back));
        assert!(near(bm.ll, m.ll, 1e-6) && near(bm.rl, m.rl, 1e-6) && near(bm.lr, m.lr, 1e-6) && near(bm.rr, m.rr, 1e-6));
        assert!((back.gain / live.gain - 1.0).abs() < 1e-5);

        // outside the exact part: kept, and listed (190bq's cases)
        let doc = parsed(&utility_xml(56.2341309, false, false, 1, 1.0, false, 0.0, false));
        let plan = utility_plan(&doc.root().unwrap()).unwrap();
        assert!(near(plan.gain_value as f64, 1.0, 1e-6)); // +35 dB clamped to the knob's top
        assert!(plan.approximated.iter().any(|n| n.contains("gain 35.0 dB")), "{:?}", plan.approximated);
        let doc = parsed(&utility_xml(0.01, false, false, 1, 1.0, false, 0.0, false));
        let plan = utility_plan(&doc.root().unwrap()).unwrap();
        assert!(plan.gain_value > 0.0); // never the knob's "mute"
        assert!(plan.approximated.iter().any(|n| n.contains("gain -40.0 dB")), "{:?}", plan.approximated);
        let doc = parsed(&utility_xml(1.0, false, false, 1, 4.0, false, -0.5, true));
        let plan = utility_plan(&doc.root().unwrap()).unwrap();
        assert!(plan.approximated.iter().any(|n| n.contains("width 400 % with a balance")), "{:?}", plan.approximated);
        assert!(plan.dropped.iter().any(|n| n == "Bass Mono (below 120 Hz)"), "{:?}", plan.dropped);
        // width 0.5: ll coefficient 0.75, rl 0.25 (190bq)
        let doc = parsed(&utility_xml(1.0, false, false, 1, 0.5, false, 0.0, false));
        let plan = utility_plan(&doc.root().unwrap()).unwrap();
        assert!(plan.approximated.is_empty());
        assert!(near(plan.matrix_values[0] as f64 * 4.0 - 2.0, 0.75, 1e-6));
        assert!(near(plan.matrix_values[1] as f64 * 4.0 - 2.0, 0.25, 1e-6));

        // a LYNX Utility with a balance or a free matrix has no exact Live form: not exported
        assert!(live_utility_of(&[0.5, 0.5, 0.75, 0.5, 0.5, 0.75]).is_some());
        assert!(live_utility_of(&[0.5, 0.7, 0.75, 0.5, 0.5, 0.75]).is_none());
        assert!(live_utility_of(&[0.5, 0.5, 0.75, 0.6, 0.5, 0.75]).is_none());
        assert!(live_utility_of(&[0.5, 0.5]).is_none());
        // mute at the bottom of the knob comes back as mute
        let muted = live_utility_of(&[0.0, 0.5, 0.75, 0.5, 0.5, 0.75]).unwrap();
        assert!(muted.mute && near(muted.gain, 1.0, 1e-12));
    }

    #[test]
    fn utility_legacy_gain_and_gate() {
        // LegacyMode: the pre-Live-10 gain, in dB
        let doc = parsed("<StereoGain><LegacyMode Value=\"true\" /><LegacyGain><Manual Value=\"6.0\" /></LegacyGain></StereoGain>");
        let live = read_utility(&doc.root().unwrap());
        assert!(near(live.gain, gain_of_db(6.0), 1e-15));
        assert!(utility_plan(&doc.root().unwrap()).is_some());
        // neither Gain nor LegacyGain: not a Utility device
        let doc = parsed("<StereoGain><Mute><Manual Value=\"true\" /></Mute></StereoGain>");
        assert!(utility_plan(&doc.root().unwrap()).is_none());
        let defaults = read_utility(&parsed("<StereoGain />").root().unwrap());
        assert_eq!(defaults, LiveUtility::default());
    }

    // AlsDevices190bqTests.inc als190bq_simpler_settings (the region law).
    #[test]
    fn simpler_region_and_voices() {
        // start 25% of the part, length 50% of the rest, the last half of that looping
        let r = simpler_region(1000.0, 9000.0, 0.25, 0.5, 0.5);
        assert!(near(r.start, 3000.0, 1e-9) && near(r.end, 6000.0, 1e-9) && near(r.loop_start, 4500.0, 1e-9));
        // every fraction clamps to 0..1; an empty span stays empty
        let r = simpler_region(1000.0, 9000.0, 2.0, 2.0, 2.0);
        assert!(near(r.start, 9000.0, 1e-9) && near(r.end, 9000.0, 1e-9) && near(r.loop_start, 9000.0, 1e-9));
        let r = simpler_region(500.0, 400.0, 0.5, 0.5, 0.5);
        assert!(near(r.start, 500.0, 1e-9));
        assert_eq!(simpler_voices(0), 1);
        assert_eq!(simpler_voices(5), 6);
        assert_eq!(simpler_voices(8), 10);
        assert_eq!(simpler_voices(11), 16);
        assert_eq!(simpler_voices(14), 32);
        assert_eq!(simpler_voices(99), 32);
        assert_eq!(simpler_voices(-3), 1);
    }

    #[test]
    fn saturator_fit_table() {
        // AlsDevices190cfTests.inc (190da fits): name, style, character, drive offset, output offset
        let want = [
            ("Analog Clip", 2, 0, 0.5, 0.2),
            ("Soft Sine", 2, 0, 4.0, 0.2),
            ("Bass Shaper", 1, 0, -1.5, 0.1),
            ("Medium Curve", 2, 0, 7.5, 0.1),
            ("Hard Curve", 1, 0, 17.0, 0.2),
            ("Sinoid Fold", 0, 26, -6.5, 9.9),
            ("Digital Clip", 2, 0, 0.0, 0.0),
            ("Waveshaper", 1, 0, 2.0, -2.0),
        ];
        for (i, (name, style, character, drive, output)) in want.iter().enumerate() {
            let f = saturator_fit(i as i32);
            assert_eq!((f.name, f.style, f.character), (*name, *style, *character), "type {i}");
            assert!(near(f.drive_db, *drive, 1e-12) && near(f.output_db, *output, 1e-12), "type {i}");
        }
        assert_eq!(saturator_fit(-1).name, "Analog Clip");
        assert_eq!(saturator_fit(99).name, "Waveshaper");
    }

    #[test]
    fn side_input_laws() {
        let side = |xml: &str| {
            let doc = parsed(xml);
            side_input_of(&doc.root().unwrap())
        };
        let on = |target: &str| format!("<Compressor2><SideChain><OnOff><Manual Value=\"true\" /></OnOff><RoutedInput><Routable><Target Value=\"{target}\" /></Routable></RoutedInput></SideChain></Compressor2>");
        // PostMixerOut is the tap LYNX's side chain is (the insert's post-fader output)
        assert_eq!(side(&on("AudioIn/Track.3/PostMixerOut")), SideInput { on: true, track_id: 3, other_tap: false });
        assert_eq!(side(&on("AudioIn/Track.12/PreFxOut")), SideInput { on: true, track_id: 12, other_tap: true });
        assert_eq!(side(&on("AudioIn/Track.1/SomeDevice")), SideInput { on: true, track_id: 1, other_tap: true });
        // no track: the id stays -1, the tap flag stays false
        assert_eq!(side(&on("AudioIn/None")), SideInput { on: true, track_id: -1, other_tap: false });
        assert_eq!(side(&on("AudioIn/Track./PostMixerOut")), SideInput { on: true, track_id: -1, other_tap: false });
        // switched off: nothing is read, even with a target present
        let off = on("AudioIn/Track.3/PostMixerOut").replace("Value=\"true\"", "Value=\"false\"");
        assert_eq!(side(&off), SideInput::default());
        assert_eq!(side("<Compressor2 />"), SideInput::default());
    }

    // AlsDevices190cfTests.inc (190da): the Saturator curve table and the drive offsets.
    #[test]
    fn saturator_plan_laws() {
        let curve_notes = [
            "curve Analog Clip as Ember's transistor",
            "curve Soft Sine as Ember's transistor",
            "curve Bass Shaper as Ember's tape",
            "curve Medium Curve as Ember's transistor",
            "curve Hard Curve as Ember's tape",
            "curve Sinoid Fold as Ember's Wavefold character",
            "curve Digital Clip as Ember's transistor",
            "curve Waveshaper as Ember's tape",
        ];
        let offsets = [0.5, 4.0, -1.5, 7.5, 17.0, -6.5, 0.0, 2.0];
        for kind in 0..8 {
            let xml = format!("<Saturator><PreDrive><Manual Value=\"12.0\" /></PreDrive><Type><Manual Value=\"{kind}\" /></Type><PostDrive><Manual Value=\"0.0\" /></PostDrive><DryWet><Manual Value=\"1.0\" /></DryWet></Saturator>");
            let doc = parsed(&xml);
            let plan = saturator_plan(&doc.root().unwrap()).expect("a Saturator");
            assert!(plan.approximated.iter().any(|n| n == curve_notes[kind]), "type {kind}: {:?}", plan.approximated);
            assert!(near(plan.drive_db, 12.0 + offsets[kind], 1e-12), "type {kind}");
            assert_eq!(plan.character == 26, kind == 5, "type {kind}");
        }
        // a quiet drive goes under 0 dB onto Ember's input gain (190cf: -6 dB at type 0 -> -5.5 dB in)
        let doc = parsed("<Saturator><PreDrive><Manual Value=\"-6.0\" /></PreDrive><Type><Manual Value=\"0\" /></Type><PostDrive><Manual Value=\"0.0\" /></PostDrive></Saturator>");
        let plan = saturator_plan(&doc.root().unwrap()).unwrap();
        assert!(near(plan.drive_db, -5.5, 1e-12));
        assert_eq!(plan.drive_value, 0.0);
        assert!(near(plan.input_gain_value.unwrap() as f64, (-5.5 + 24.0) / 48.0, 1e-6));
        assert!(near(plan.mix as f64, 1.0, 1e-12)); // DryWet absent: the fallback is 1
        // the gate: both drives must be carried
        let doc = parsed("<Saturator><PreDrive><Manual Value=\"0\" /></PreDrive></Saturator>");
        assert!(saturator_plan(&doc.root().unwrap()).is_none());
        // out-of-range drive and output offsets, and the dropped settings (190cf's Hard Curve case)
        let doc = parsed("<Saturator><PreDrive><Manual Value=\"30.0\" /></PreDrive><Type><Manual Value=\"4\" /></Type><PostDrive><Manual Value=\"-30.0\" /></PostDrive><PostClip><Manual Value=\"1\" /></PostClip><ColorOn><Manual Value=\"true\" /></ColorOn><BaseDrive><Manual Value=\"0.5\" /></BaseDrive></Saturator>");
        let plan = saturator_plan(&doc.root().unwrap()).unwrap();
        assert!(plan.approximated.iter().any(|n| n == "drive 30.0 dB (Ember's drive: up to 19.0 dB for this curve)"), "{:?}", plan.approximated);
        assert!(plan.dropped.iter().any(|n| n == "output clip"));
        assert!(plan.dropped.iter().any(|n| n == "Color (the two shaping filters)"));
        assert!(near(plan.output_value as f64, 0.0, 1e-12)); // -30 dB + the fit's +0.2, clamped onto -18..18
        assert!(near(plan.style_value as f64, 1.0 / 3.0, 1e-6)); // Hard Curve is tape (style 1 of 0..3)
    }
}
