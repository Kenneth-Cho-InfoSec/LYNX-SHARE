//! Port of the pure conversion laws of src/core/AlsDevices.{h,cpp} and AlsDevicesLot2.cpp (rounds
//! 190bq/190cf): the Live-device -> LYNX parameter laws that need no DSP engine and no Song model.
//!
//! Boundary: the device translators themselves (`eqEightToFacet`, `compressorToCrest`,
//! `utilityToUtility`, `reverbToAtrium`, the lot-2 `*To*` functions, ...) write into `EffectSlot`
//! (lynx-core's model, which depends on this crate, so it cannot be depended on back) and read Live XML
//! through `readUtility`-style helpers. Those stay with the C++ / the Song-facing port; what is ported
//! here is every scalar law they are built from, with the C++ tests' measured values as the oracle.
//! The lot-3/4 law families (Drum Buss, Peak, Hybrid, Roar) are not ported yet.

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
}
