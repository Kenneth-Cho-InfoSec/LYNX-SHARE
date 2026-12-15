//! Port of the pure-logic surface of `src/core/Kepler.{h,cpp}` (Kepler and
//! Kepler Exo): the "Kepler-1" / "Kepler-2" state readers (`parseState` /
//! `parseExoState`, REA_rodada46 §1.1 and REA_rodada167d §1), the FL 2026
//! 16-byte Exo wrapper, the engine parameter defaults, the panel→internal
//! map, the 11-point parameter-law tables, the automatable parameter lists
//! (`keplerParams` / `keplerExoParams`) and the state value read/write laws
//! (`keplerValue` / `keplerSetValue`, incl. growing a 34-float Kepler-1 state
//! to 36 and an Exo state below 0x9b floats).
//!
//! Not ported: the engine render itself. It needs the LFO shape and noise
//! tables read at run time from the user's own analysed `engine_x64.dll`
//! (`loadTables`), so `renderReference` and the DLL-usability checks stay
//! with the C++. See `PORTING.md`.

/// Internal parameter count of the engine patch (C++ `paramCount`).
pub const PARAM_COUNT: usize = 258;

// ------------------------------------------------------------------------------------------------- parameter laws (§4)
// 11-point tables interpolated at 10·x (§4.1)
pub const T_DCO_LFO: [f32; 11] = [0.0, 0.0011639329604804516, 0.008127881214022636, 0.015058374963700771, 0.021955734118819237, 0.028820276260375977, 0.05259217321872711, 0.07818635553121567, 0.12057366222143173, 0.17728076875209808, 0.2138838768005371];
pub const T_CUTOFF_LOG2: [f32; 11] = [2.0, 2.4594316482543945, 3.321928024291992, 4.321928024291992, 5.683696269989014, 6.954196453094482, 8.543031692504883, 10.471674919128418, 12.388017654418945, 15.163492202758789, 15.609640121459961];
pub const T_DECAY: [f32; 11] = [0.001500000013038516, 0.0027000000700354576, 0.0430000014603138, 0.14100000262260437, 0.328000009059906, 0.6510000228881836, 1.1440000534057617, 2.052999973297119, 3.9560000896453857, 8.465999603271484, 10.12399959564209];
pub const T_RELEASE: [f32; 11] = [0.0010000000474974513, 0.0020000000949949026, 0.019999999552965164, 0.1120000034570694, 0.32100000977516174, 0.5720000267028809, 1.062999963760376, 1.9639999866485596, 3.380000114440918, 6.909999847412109, 10.967000007629395];
pub const T_LFO_CUTOFF: [f32; 11] = [0.0, 0.09139633178710938, 0.3803834319114685, 0.6620035171508789, 0.968460202217102, 1.2373158931732178, 1.4824888706207275, 1.8573511838912964, 2.2755351066589355, 2.6644060611724854, 2.819999933242798];
pub const T_ATTACK: [f32; 11] = [0.003000000026077032, 0.004000000189989805, 0.013000000268220901, 0.05000000074505806, 0.12800000607967377, 0.24300000071525574, 0.4009999930858612, 0.699999988079071, 1.2999999523162842, 2.4030001163482666, 3.0490000247955322];
pub const T_SUB_VOL: [f32; 11] = [0.0, 0.009999999776482582, 0.019999999552965164, 0.05000000074505806, 0.09000000357627869, 0.14000000059604645, 0.23000000417232513, 0.46000000834465027, 0.6800000071525574, 0.9200000166893005, 1.0];
pub const T_ENV_CUTOFF: [f32; 11] = [0.0, 0.38939768075942993, 1.6811637878417969, 2.8879127502441406, 4.016843318939209, 5.039211273193359, 6.068634986877441, 7.287972927093506, 8.475396156311035, 8.956632614135742, 8.972286224365234];
pub const T_LFO_DELAY: [f32; 11] = [0.0, 0.2290000021457672, 0.44699999690055847, 0.546999990940094, 0.8330000042915344, 1.0, 2.0739998817443848, 4.775000095367432, 5.611999988555908, 6.77400016784668, 6.705999851226807];
pub const T_LFO_RATE: [f32; 11] = [7.4422221183776855, 5.807354927062988, 4.349882125854492, 3.6563470363616943, 3.113062620162964, 2.6711947917938232, 2.0462937355041504, 1.3093280792236328, 0.8514775037765503, 0.28379297256469727, 0.0];
pub const T_ARP_RATE: [f32; 11] = [0.8109999895095825, 0.7540000081062317, 0.574999988079071, 0.4099999964237213, 0.210999995470047, 0.14399999380111694, 0.10199999809265137, 0.07699999958276749, 0.05299999937415123, 0.029999999329447746, 0.020999999716877937];
pub const T_ARP_SYNC: [i32; 13] = [96, 72, 64, 48, 36, 32, 24, 18, 16, 12, 9, 8, 6];

/// Table lookup as the engine: i = trunc(10x); i ≥ 10 → last point; (1 − f)·T[i] + f·T[i+1].
pub fn table(t: &[f32; 11], x: f32) -> f32 {
    let p = x * 10.0;
    let i = p as i32;
    if i >= 10 {
        return t[10];
    }
    let i = i.max(0) as usize;
    let f = p - i as f32;
    let hi = f * t[i + 1];
    (1.0 - f) * t[i] + hi
}

/// Panel position → internal parameter ("Kepler-1" layout, §1.1).
pub fn panel_to_internal(k: i32) -> i32 {
    const MAP: [i32; 36] = [
        0x55, 0x59, 0x58, 0x56, 0x57, 0x30, 0x31, 0x32, 0x33, 0x51, 0x00, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x22, 0x24, 0x25, 0x26, 0x2b,
        0x2c, 0x2d, 0x27, 0x2f, 0x3d, 0x3e, 0x3f, 0x40, 0x45, 0x52, 0x53, 0x48, 0x34, 0x35,
    ];
    if (0..36).contains(&k) { MAP[k as usize] } else { 0 }
}

/// The Kepler-1 engine's constructor default of internal parameter `i` (C++ `defaultParam`).
pub fn default_param(i: i32) -> f32 {
    match i {
        3 | 8 | 10 | 0xf | 0x11 | 0x17 | 0x20 | 0x21 | 0x25 | 0x28 | 0x49 | 0x5a | 0x9a => 1.0,
        0xb | 0xd | 0x12 | 0x2f | 0x30 | 0x3e | 0x42 | 0x43 | 0x48 | 0x4a | 0x53 | 0x5c | 0x5d | 0x5e | 0x5f | 0x60 | 0x61 | 0x62 | 0x63 | 0x65
        | 0x66 | 0x67 | 0x68 | 0x69 | 0x6a | 0x6b | 0x6c | 0x6d | 0x95 | 0x96 | 0x100 | 0x101 => 0.5,
        0xe | 0x36 | 0x3f => 0.33,
        _ => 0.0,
    }
}

/// Kepler Exo's defaults (REA_rodada167d §2.1: the engine's default table, doubles rounded to float).
pub fn exo_default_param(i: i32) -> f32 {
    match i {
        3 | 8 | 10 | 0xf | 0x11 | 0x17 | 0x20 | 0x21 | 0x25 | 0x28 | 0x49 | 0x5a | 0x6e | 0x76 | 0x9a => 1.0,
        0xb | 0xd | 0x12 | 0x2f | 0x30 | 0x3e | 0x42 | 0x43 | 0x48 | 0x4a | 0x53 | 0x5c | 0x5d | 0x5e | 0x5f | 0x60 | 0x61 | 0x62 | 0x63 | 0x65
        | 0x66 | 0x67 | 0x68 | 0x69 | 0x6a | 0x6b | 0x6c | 0x6d | 0x70 | 0x72 | 0x95 | 0x96 | 0x98 | 0x99 | 0x100 | 0x101 => 0.5,
        0xe | 0x36 | 0x3f => 0.33,
        0x46 => 0.09f64 as f32,
        0x71 => 0.607166666537523f64 as f32,
        0x74 => 0.749833333306015f64 as f32,
        0x78 => 0.75f64 as f32,
        0x7a => 0.201308285817504f64 as f32,
        0x7b => 0.786500000394881f64 as f32,
        0x7d | 0x7e | 0x82 => 0.52309999987483f64 as f32,
        0x7f => 0.776200000196695f64 as f32,
        0x80 => 0.382000000216067f64 as f32,
        0x81 => 0.225599999539554f64 as f32,
        0x83 => 0.800300000235438f64 as f32,
        0x84 => 0.800333333201706f64 as f32,
        0x85 => 0.486899999901652f64 as f32,
        _ => 0.0,
    }
}

/// The parsed patch (C++ `Patch`): every value pre-filled with the engine defaults,
/// then overwritten from the state in application order.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub values: [f32; PARAM_COUNT],
    /// the values in the order the state applies them
    pub order: Vec<(i32, f32)>,
    /// byte of version > 1 (§1.1)
    pub arp_restart_aligned: bool,
    pub usable: bool,
    /// "Kepler-2" (Kepler Exo) state
    pub exo: bool,
    pub version: i32,
    /// modulation-matrix slots were present
    pub slots_set: bool,
    /// (source, destination) per slot
    pub slots: [(i32, i32); 8],
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            values: [0.0; PARAM_COUNT],
            order: Vec::new(),
            arp_restart_aligned: false,
            usable: false,
            exo: false,
            version: 0,
            slots_set: false,
            slots: [(-1, -1); 8],
        }
    }
}

fn u32_at(s: &[u8], at: usize) -> u32 {
    if at + 4 <= s.len() {
        u32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]])
    } else {
        0
    }
}

fn f32_at(s: &[u8], at: usize) -> f32 {
    if at + 4 <= s.len() {
        f32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]])
    } else {
        0.0
    }
}

/// "Kepler-2" layout (REA_rodada167d §1): u32 version, u32 n, n floats (internal index
/// order, < 0x9b used), u32 matrix flag (1: u32 count, count × (i32 source, i32
/// destination)), version > 2: arpeggiator-alignment byte, ×4-oversampling byte;
/// version > 3: the alternative-oscillator byte. Unmodelled bytes refuse the state.
pub fn parse_exo_state(s: &[u8]) -> Patch {
    let mut p = Patch { exo: true, ..Patch::default() };
    for (i, v) in p.values.iter_mut().enumerate() {
        *v = exo_default_param(i as i32);
    }
    p.slots = [(-1, -1); 8];
    let version = u32_at(s, 0x19) as i32;
    p.version = version;
    let mut at = 0x1Dusize;
    if version > 0 {
        let n = u32_at(s, at) as i32;
        at += 4;
        if n < 0 || n > 4096 || at + (n as usize) * 4 > s.len() {
            return p;
        }
        for k in 0..n {
            let v = f32_at(s, at);
            if k < 0x9b {
                if !v.is_finite() {
                    return p;
                }
                p.values[k as usize] = v;
                p.order.push((k, v));
            }
            at += 4;
        }
        if at + 4 > s.len() {
            return p;
        }
        let flag = u32_at(s, at);
        at += 4;
        if flag == 1 {
            if at + 4 > s.len() {
                return p;
            }
            let count = u32_at(s, at) as i32;
            at += 4;
            if count < 0 || count > 4096 || at + (count as usize) * 8 > s.len() {
                return p;
            }
            for k in 0..count {
                if k < 8 {
                    p.slots[k as usize] = (u32_at(s, at) as i32, u32_at(s, at + 4) as i32);
                }
                at += 8;
            }
            p.slots_set = true;
        }
        if version > 2 {
            if at + 2 > s.len() {
                return p;
            }
            p.arp_restart_aligned = (s[at] as i8) > 0;
            if (s[at + 1] as i8) > 0 {
                // ×4 oversampling: not modelled (no factory preset uses it)
                return p;
            }
            at += 2;
        }
        if version > 3 && (at + 1 > s.len() || (s[at] as i8) > 0) {
            // the alternative oscillator path: not modelled
            return p;
        }
    }
    p.usable = true;
    p
}

/// FL 2026 saves Kepler Exo's engine state inside a 16-byte wrapper (u32 1, u32 1,
/// u32 engine-state size, u32 0), then the engine state, then the wrapper's own
/// trailer: the engine state's offset, or 0 when not wrapped.
pub fn exo_wrapper_size(s: &[u8]) -> usize {
    if s.len() >= 16 + 0x1D
        && u32_at(s, 0) == 1
        && u32_at(s, 4) == 1
        && u32_at(s, 12) == 0
        && 16 + (u32_at(s, 8) as usize) <= s.len()
        && u32_at(s, 16 + 12) == 9
        && &s[32..41] == b"Kepler-2\0"
    {
        16
    } else {
        0
    }
}

/// Parse a Kepler-1, Kepler-2 or FL-wrapped Kepler-2 state (C++ `parseState`).
pub fn parse_state(s: &[u8]) -> Patch {
    let w = exo_wrapper_size(s);
    if w > 0 {
        let end = w + (u32_at(s, 8) as usize);
        return parse_exo_state(&s[w..end.min(s.len())]);
    }
    if s.len() >= 0x1D && u32_at(s, 12) == 9 && &s[16..25] == b"Kepler-2\0" {
        return parse_exo_state(s);
    }
    let mut p = Patch::default();
    for (i, v) in p.values.iter_mut().enumerate() {
        *v = default_param(i as i32);
    }
    // u32 0, u32 size, u32 0, then the stream: u32 9 + "Kepler-1\0", u32 version, u32 n, n floats, …
    if s.len() < 0x21 || u32_at(s, 12) != 9 || &s[16..25] != b"Kepler-1\0" {
        return p;
    }
    let version = u32_at(s, 0x19) as i32;
    p.version = version;
    if !(2..=4).contains(&version) {
        return p;
    }
    let n = u32_at(s, 0x1D) as i32;
    if n < 1 || n > 64 || 0x21 + (n as usize) * 4 > s.len() {
        return p;
    }
    let mut at = 0x21usize;
    for k in 0..n {
        let v = f32_at(s, at);
        if !v.is_finite() {
            return p;
        }
        if k < 36 {
            let idx = panel_to_internal(k);
            p.values[idx as usize] = v;
            p.order.push((idx, v));
        }
        at += 4;
    }
    if at + 9 > s.len() {
        return p;
    }
    p.arp_restart_aligned = (s[at] as i8) > 0;
    p.values[0x49] = f32_at(s, at + 1);
    p.values[0x0b] = f32_at(s, at + 5);
    if !p.values[0x49].is_finite() || !p.values[0x0b].is_finite() {
        return p;
    }
    p.order.push((0x49, p.values[0x49]));
    p.order.push((0x0b, p.values[0x0b]));
    at += 9;
    if version > 2 {
        if at + 3 > s.len() {
            return p;
        }
        // gate, chorus noise and ×4 oversampling bytes: only the "off" values are modelled (all FL data)
        if (s[at] as i8) > 0 || (s[at + 1] as i8) > 0 || (s[at + 2] as i8) > 0 {
            return p;
        }
    }
    if version < 4 && p.values[0x31] >= 0.5 {
        // old states with LFO1 BPM sync: the loader rewrites the stored rate (REA_rodada33 §3.4).
        // `powF`/`lnF` before any DLL tables load: exp2/log in double, rounded to float.
        let x = p.values[0x30];
        let e = ((x * 7.0) as f64).exp2() as f32;
        let n_old = ((e - 1.0) * 48.370079 + 1.1) as i32;
        let m = (9216.0f32 / (n_old as f32) + 0.1) as i32;
        let l = (((m - 1) as f32 * 0.020673936 + 1.0) as f64).ln() as f32;
        p.values[0x30] = 1.0 - l * 0.2060993;
        p.order.push((-1, p.values[0x30])); // stored without running the setter
    }
    p.usable = true;
    p
}

/// True for a state the engine can play, either layout (C++ `keplerStateUsable`).
pub fn kepler_state_usable(state: &[u8]) -> bool {
    parse_state(state).usable
}

/// True for a "Kepler-2" (Kepler Exo) state the engine can play (C++ `keplerExoState`).
pub fn kepler_exo_state(state: &[u8]) -> bool {
    let p = parse_state(state);
    p.usable && p.exo
}

/// True when `state` carries FL 2026's 16-byte wrapper (C++ `keplerExoInFlWrapper`).
pub fn kepler_exo_in_fl_wrapper(state: &[u8]) -> bool {
    exo_wrapper_size(state) > 0
}

/// The engine's own start value of Kepler Exo's internal parameter `index`.
pub fn kepler_exo_default(index: i32) -> f32 {
    exo_default_param(index)
}

/// Byte offset of the panel float `k` inside a usable state (wrapper-inclusive), or −1.
pub fn kepler_panel_offset(state: &[u8], k: i32) -> i32 {
    let w = exo_wrapper_size(state);
    if !parse_state(state).usable || k < 0 || k >= u32_at(state, w + 0x1D) as i32 {
        return -1;
    }
    w as i32 + 0x21 + 4 * k
}

/// The automatable parameters of one table (C++ `named`: sorted by index).
pub fn kepler_params() -> Vec<(i32, &'static str)> {
    let mut out: Vec<(i32, &'static str)> = KEPLER_PARAMS.to_vec();
    out.sort_by_key(|p| p.0);
    out
}

/// Kepler's 36 panel floats by panel position ("Kepler-1" order).
pub const KEPLER_PARAMS: [(i32, &str); 36] = [
    (0, "Arp on"), (1, "Arp mode"), (2, "Arp range"), (3, "Arp rate"), (4, "Arp sync"), (5, "LFO rate"), (6, "LFO sync"),
    (7, "LFO delay"), (8, "LFO trig mode"), (9, "LFO trigger"), (10, "DCO LFO"), (11, "PW"), (12, "PW source"),
    (13, "Pulse"), (14, "Saw"), (15, "Sub"), (16, "Sub level"), (17, "Noise"), (18, "High-pass"), (19, "Cutoff"),
    (20, "Resonance"), (21, "Env polarity"), (22, "Env amount"), (23, "VCF LFO"), (24, "Key follow"), (25, "VCA source"),
    (26, "Attack"), (27, "Decay"), (28, "Sustain"), (29, "Release"), (30, "Chorus"), (31, "Hold"), (32, "Octave"),
    (33, "Volume"), (34, "LFO retrig"), (35, "LFO phase"),
];

/// Kepler Exo's automatable parameters by internal index (the "Kepler-2" list;
/// pitch-bend range 0x54 and the hidden Juno-index option 0x5b are not on it).
pub fn kepler_exo_params() -> Vec<(i32, &'static str)> {
    let mut out: Vec<(i32, &'static str)> = KEPLER_EXO_PARAMS.to_vec();
    out.sort_by_key(|p| p.0);
    out
}

pub const KEPLER_EXO_PARAMS: [(i32, &str); 153] = [
    (0x00, "DCO1 LFO1"),
    (0x01, "DCO1 LFO1 wide"),
    (0x02, "DCO1 LFO2"),
    (0x03, "DCO1 LFO2 wide"),
    (0x04, "DCO1 env2"),
    (0x05, "DCO1 PW"),
    (0x06, "DCO1 PW source"),
    (0x07, "DCO1 pulse"),
    (0x08, "DCO1 saw"),
    (0x09, "DCO1 sub"),
    (0x0a, "DCO1 sub level"),
    (0x0b, "DCO1 sub phase"),
    (0x0c, "DCO2 on"),
    (0x0d, "DCO2 semitones"),
    (0x0e, "DCO2 detune"),
    (0x0f, "DCO2 saw"),
    (0x10, "DCO2 sub"),
    (0x11, "DCO2 sub level"),
    (0x12, "DCO2 sub phase"),
    (0x13, "DCO2 PW"),
    (0x14, "DCO2 LFO1"),
    (0x15, "DCO2 LFO1 wide"),
    (0x16, "DCO2 LFO2"),
    (0x17, "DCO2 LFO2 wide"),
    (0x18, "DCO2 env2"),
    (0x19, "DCO2 PW source"),
    (0x1a, "DCO2 pulse"),
    (0x1b, "DCO2 sync"),
    (0x1c, "Cross mod 1>2"),
    (0x1d, "Cross mod 2>1"),
    (0x1e, "Cross mod 1>2 shape"),
    (0x1f, "Cross mod 2>1 shape"),
    (0x20, "DCO1 level"),
    (0x21, "DCO2 level"),
    (0x22, "Noise"),
    (0x23, "AM"),
    (0x24, "High-pass"),
    (0x25, "Cutoff"),
    (0x26, "Resonance"),
    (0x27, "Key follow"),
    (0x28, "Filter slope"),
    (0x29, "Filter FM"),
    (0x2a, "Filter FM shape"),
    (0x2b, "Env polarity"),
    (0x2c, "Env amount"),
    (0x2d, "VCF LFO1"),
    (0x2e, "VCF LFO2"),
    (0x2f, "VCA source"),
    (0x30, "LFO1 rate"),
    (0x31, "LFO1 sync"),
    (0x32, "LFO1 delay"),
    (0x33, "LFO1 trig mode"),
    (0x34, "LFO1 retrig"),
    (0x35, "LFO1 phase"),
    (0x36, "LFO2 rate"),
    (0x37, "LFO2 sync"),
    (0x38, "LFO2 delay"),
    (0x39, "LFO2 trig mode"),
    (0x3a, "LFO2 shape"),
    (0x3b, "LFO2 retrig"),
    (0x3c, "LFO2 phase"),
    (0x3d, "Env1 attack"),
    (0x3e, "Env1 decay"),
    (0x3f, "Env1 sustain"),
    (0x40, "Env1 release"),
    (0x41, "Env2 attack"),
    (0x42, "Env2 decay"),
    (0x43, "Env2 sustain"),
    (0x44, "Env2 release"),
    (0x45, "Chorus"),
    (0x46, "Chorus noise"),
    (0x47, "Chorus gate"),
    (0x48, "Volume"),
    (0x49, "Velocity to volume"),
    (0x4a, "Pan"),
    (0x4b, "Mono"),
    (0x4c, "Legato"),
    (0x4d, "Retrigger"),
    (0x4e, "Release mode"),
    (0x4f, "Portamento mode"),
    (0x50, "Portamento"),
    (0x51, "LFO trigger"),
    (0x52, "Hold"),
    (0x53, "Octave"),
    (0x55, "Arp on"),
    (0x56, "Arp rate"),
    (0x57, "Arp sync"),
    (0x58, "Arp range"),
    (0x59, "Arp mode"),
    (0x5a, "Arp gate"),
    (0x5c, "Mod 1 amount"),
    (0x5d, "Mod 2 amount"),
    (0x5e, "Mod 3 amount"),
    (0x5f, "Mod 4 amount"),
    (0x60, "Mod 5 amount"),
    (0x61, "Mod 6 amount"),
    (0x62, "Mod 7 amount"),
    (0x63, "Mod 8 amount"),
    (0x64, "EQ on"),
    (0x65, "EQ low Q"),
    (0x66, "EQ mid Q"),
    (0x67, "EQ high Q"),
    (0x68, "EQ low gain"),
    (0x69, "EQ mid gain"),
    (0x6a, "EQ high gain"),
    (0x6b, "EQ low freq"),
    (0x6c, "EQ mid freq"),
    (0x6d, "EQ high freq"),
    (0x6e, "Delay on"),
    (0x6f, "Delay sync"),
    (0x70, "Delay amount"),
    (0x71, "Delay time"),
    (0x72, "Delay right tap"),
    (0x73, "Delay feedback"),
    (0x74, "Delay feedback cutoff"),
    (0x75, "Delay feedback filter"),
    (0x76, "Delay stereo"),
    (0x77, "Delay blur"),
    (0x78, "Delay tone"),
    (0x79, "Reverb on"),
    (0x7a, "Reverb low cut"),
    (0x7b, "Reverb high cut"),
    (0x7c, "Reverb predelay"),
    (0x7d, "Reverb predelay feedback"),
    (0x7e, "Reverb size"),
    (0x7f, "Reverb diffusion"),
    (0x80, "Reverb decay"),
    (0x81, "Reverb damping"),
    (0x82, "Reverb width"),
    (0x83, "Reverb dry"),
    (0x84, "Reverb early"),
    (0x85, "Reverb wet"),
    (0x86, "Saturation on"),
    (0x87, "Saturation"),
    (0x88, "Saturation post"),
    (0x89, "Hyper chorus on"),
    (0x8a, "Hyper chorus delay"),
    (0x8b, "Hyper chorus feedback"),
    (0x8c, "Hyper chorus rate"),
    (0x8d, "Hyper chorus depth"),
    (0x8e, "Hyper chorus movement"),
    (0x8f, "Hyper chorus movement rate"),
    (0x90, "Hyper chorus lines"),
    (0x91, "Hyper chorus high cut"),
    (0x92, "Hyper chorus low cut"),
    (0x93, "Hyper chorus mix"),
    (0x94, "Hyper chorus spread"),
    (0x95, "X offset"),
    (0x96, "Y offset"),
    (0x97, "VCA smooth"),
    (0x98, "Saturation HQ"),
    (0x99, "Master detune"),
    (0x9a, "HPF on"),
];

/// Read a panel value for the automatable table (C++ `keplerValue`): `None` when the
/// state is the other layout or the panel is absent and has no default fill.
pub fn kepler_value(state: &[u8], index: i32, exo_table: bool) -> Option<f32> {
    if kepler_exo_state(state) != exo_table {
        return None;
    }
    let at = kepler_panel_offset(state, index);
    if at < 0 && !exo_table && (index == 34 || index == 35) && kepler_panel_offset(state, 0) >= 0 {
        return Some(default_param(panel_to_internal(index))); // a 34-float state: the LFO retrig panels not saved yet
    }
    if at < 0 && exo_table && (0..0x9b).contains(&index) && kepler_panel_offset(state, 0) >= 0 {
        return Some(exo_default_param(index)); // a state saved before the last parameters existed
    }
    if at < 0 {
        return None;
    }
    let v = f32_at(state, at as usize);
    Some(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
}

/// Write a panel value (C++ `keplerSetValue`): grows a 34-float Kepler-1 state to
/// 36 when a retrig panel is edited, and an Exo state below 0x9b floats to 0x9b
/// with the defaults (stream and wrapper sizes grow with it).
pub fn kepler_set_value(state: &mut Vec<u8>, index: i32, exo_table: bool, raw: f32) -> bool {
    if kepler_exo_state(state) != exo_table {
        return false;
    }
    // every installation preset is a version-2 state of 34 floats, without the LFO retrig panels
    if !exo_table
        && (index == 34 || index == 35)
        && kepler_panel_offset(state, index) < 0
        && exo_wrapper_size(state) == 0
        && kepler_panel_offset(state, 0) >= 0
        && u32_at(state, 0x1D) == 34
    {
        let at = 0x21 + 4 * 34;
        let retrig = default_param(0x34);
        let phase = default_param(0x35);
        let extra = [retrig.to_le_bytes(), phase.to_le_bytes()].concat();
        state.splice(at..at, extra);
        let n = 36u32;
        let size = u32_at(state, 4) + 8;
        state[0x1D..0x1D + 4].copy_from_slice(&n.to_le_bytes());
        state[4..8].copy_from_slice(&size.to_le_bytes());
    }
    // FL's "Kepler Exo" Default preset is a version-2 "Kepler-2" state of 151 floats
    // (0…0x96), without VCA smooth, Saturation HQ, Master detune and HPF on (0x97…0x9a)
    if exo_table
        && (0..0x9b).contains(&index)
        && kepler_panel_offset(state, index) < 0
        && kepler_panel_offset(state, 0) >= 0
    {
        let w = exo_wrapper_size(state);
        let n = u32_at(state, w + 0x1D) as i32;
        if n > 0 && n < 0x9b {
            let mut extra = Vec::new();
            for i in n..0x9b {
                extra.extend_from_slice(&exo_default_param(i).to_le_bytes());
            }
            let add = extra.len() as u32;
            let at = w + 0x21 + 4 * (n as usize);
            state.splice(at..at, extra);
            let count = 0x9bu32;
            let size = u32_at(state, w + 4) + add;
            state[w + 0x1D..w + 0x1D + 4].copy_from_slice(&count.to_le_bytes());
            state[w + 4..w + 8].copy_from_slice(&size.to_le_bytes());
            if w > 0 {
                let outer = u32_at(state, 8) + add;
                state[8..12].copy_from_slice(&outer.to_le_bytes());
            }
        }
    }
    let at = kepler_panel_offset(state, index);
    if at < 0 || !raw.is_finite() {
        return false;
    }
    state[at as usize..at as usize + 4].copy_from_slice(&raw.to_le_bytes());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // A "Kepler-1" state written from scratch (tests.cpp `keplerTestState`, version 2, 34 floats)
    fn kepler1_state(panel: &[f32], version: u32) -> Vec<u8> {
        let mut st = Vec::new();
        let u32p = |st: &mut Vec<u8>, v: u32| st.extend_from_slice(&v.to_le_bytes());
        u32p(&mut st, 0);
        u32p(&mut st, 0);
        u32p(&mut st, 0);
        u32p(&mut st, 9);
        st.extend_from_slice(b"Kepler-1\0");
        u32p(&mut st, version);
        u32p(&mut st, panel.len() as u32);
        for f in panel {
            st.extend_from_slice(&f.to_le_bytes());
        }
        st.push(0);
        st.extend_from_slice(&1.0f32.to_le_bytes());
        st.extend_from_slice(&0.5f32.to_le_bytes());
        let size = (st.len() - 12) as u32;
        st[4..8].copy_from_slice(&size.to_le_bytes());
        st
    }

    fn default_panel() -> [f32; 34] {
        let mut p = [0.0f32; 34];
        p[14] = 1.0;
        p[19] = 1.0;
        p[27] = 0.5;
        p[28] = 0.5;
        p[32] = 0.5;
        p[33] = 0.5;
        p
    }

    // A "Kepler-2" state (KeplerExo167dTests.inc `keplerExoTestState`)
    fn exo_state(panel: &[f32], version: u32, slots: &[(i32, i32)], oversample4: bool) -> Vec<u8> {
        let mut st = Vec::new();
        let u32p = |st: &mut Vec<u8>, v: u32| st.extend_from_slice(&v.to_le_bytes());
        for _ in 0..3 {
            u32p(&mut st, 0);
        }
        u32p(&mut st, 9);
        st.extend_from_slice(b"Kepler-2\0");
        u32p(&mut st, version);
        u32p(&mut st, panel.len() as u32);
        for f in panel {
            st.extend_from_slice(&f.to_le_bytes());
        }
        u32p(&mut st, 1);
        u32p(&mut st, 8);
        for k in 0..8 {
            let sl = if k < slots.len() { slots[k] } else { (-1, -1) };
            u32p(&mut st, sl.0 as u32);
            u32p(&mut st, sl.1 as u32);
        }
        if version > 2 {
            st.push(0);
            st.push(if oversample4 { 1 } else { 0 });
            st.push(0);
        }
        let size = (st.len() - 12) as u32;
        st[4..8].copy_from_slice(&size.to_le_bytes());
        st
    }

    // FL's wrapped plugin state (KeplerExo167dTests.inc `keplerExoWrapped`): 16-byte
    // wrapper, the engine state, a 68-byte trailer
    fn exo_wrapped(engine: &[u8]) -> Vec<u8> {
        let mut st = Vec::new();
        for v in [1u32, 1, engine.len() as u32, 0] {
            st.extend_from_slice(&v.to_le_bytes());
        }
        st.extend_from_slice(engine);
        st.extend_from_slice(&[0x5a; 68]);
        st
    }

    #[test]
    fn kepler1_state_layout_matches_cpp_tests() {
        // tests.cpp kepler_engine: size, usable, offsets, broken magic, v3 without bytes
        let st = kepler1_state(&default_panel(), 2);
        assert_eq!(st.len(), 178);
        assert!(kepler_state_usable(&st));
        assert!(!kepler_exo_state(&st));
        assert_eq!(kepler_panel_offset(&st, 19), 0x21 + 4 * 19);
        assert_eq!(kepler_panel_offset(&st, 34), -1);
        let mut broken = st.clone();
        broken[17] = b'X';
        assert!(!kepler_state_usable(&broken));
        assert_eq!(kepler_panel_offset(&broken, 0), -1);
        let mut v3 = st.clone();
        v3[0x19] = 3;
        assert!(!kepler_state_usable(&v3));
        // parsed values: panel 19 (Cutoff) -> internal 0x25, trailing floats -> 0x49 / 0x0b
        let p = parse_state(&st);
        assert!(p.usable && !p.exo && p.version == 2);
        assert_eq!(p.values[0x25], 1.0);
        assert_eq!(p.values[0x49], 1.0);
        assert_eq!(p.values[0x0b], 0.5);
        assert_eq!(p.order.len(), 36);
        assert_eq!(p.order[34], (0x49, 1.0));
        assert_eq!(p.order[35], (0x0b, 0.5));
    }

    #[test]
    fn exo_state_layout_matches_cpp_tests() {
        // KeplerExo167dTests.inc kepler_exo_state_layout, verbatim cases
        let panel = vec![0.25f32; 0x97];
        let st = exo_state(&panel, 2, &[], false);
        assert!(kepler_exo_state(&st) && kepler_state_usable(&st));
        assert_eq!(kepler_panel_offset(&st, 0x48), 0x21 + 4 * 0x48);
        assert_eq!(kepler_panel_offset(&st, 0x97), -1);
        assert!(!kepler_exo_state(&kepler1_state(&default_panel(), 2)));
        assert!(kepler_exo_state(&exo_state(&panel, 3, &[], false)));
        assert!(!kepler_exo_state(&exo_state(&panel, 3, &[], true)));
        let mut bad = panel.clone();
        bad[5] = f32::NAN;
        assert!(!kepler_exo_state(&exo_state(&bad, 2, &[], false)));
        let mut cut = st.clone();
        cut.resize(0x21 + 4 * 10, 0);
        assert!(!kepler_exo_state(&cut));
        let wrapped = exo_wrapped(&st);
        assert!(kepler_exo_state(&wrapped));
        assert!(kepler_exo_in_fl_wrapper(&wrapped) && !kepler_exo_in_fl_wrapper(&st));
        assert_eq!(kepler_panel_offset(&wrapped, 0x48), 16 + 0x21 + 4 * 0x48);
        let mut bad_size = wrapped.clone();
        bad_size[8] = 0xff;
        bad_size[9] = 0xff;
        assert!(!kepler_exo_state(&bad_size));
        // matrix slots and defaults beyond the stored floats
        let p = parse_state(&exo_state(&panel, 2, &[(2, 0x25)], false));
        assert!(p.usable && p.exo && p.slots_set);
        assert_eq!(p.slots[0], (2, 0x25));
        assert_eq!(p.slots[1], (-1, -1));
        assert_eq!(p.values[0x9a], 1.0); // HPF on, from exo defaults
        assert_eq!(p.values[0x97], 0.0); // VCA smooth default
        assert_eq!(p.values[0x98], 0.5); // Saturation HQ default
    }

    #[test]
    fn defaults_panel_map_and_law_tables() {
        assert_eq!(default_param(3), 1.0);
        assert_eq!(default_param(0x9a), 1.0);
        assert_eq!(default_param(0xb), 0.5);
        assert_eq!(default_param(0xe), 0.33);
        assert_eq!(default_param(0x34), 0.0);
        assert_eq!(kepler_exo_default(0x6e), 1.0); // Delay on (Exo-only vs Kepler-1)
        assert_eq!(default_param(0x6e), 0.0);
        assert_eq!(kepler_exo_default(0x71), 0.607166666537523f64 as f32);
        assert_eq!(kepler_exo_default(0x74), 0.749833333306015f64 as f32);
        assert_eq!(kepler_exo_default(0x82), 0.52309999987483f64 as f32);
        assert_eq!(panel_to_internal(0), 0x55);
        assert_eq!(panel_to_internal(10), 0x00);
        assert_eq!(panel_to_internal(34), 0x34);
        assert_eq!(panel_to_internal(35), 0x35);
        assert_eq!(panel_to_internal(36), 0);
        assert_eq!(panel_to_internal(-1), 0);
        // table(): endpoints and a mid-segment interpolation (f32 arithmetic as the engine)
        assert_eq!(table(&T_DECAY, 0.0), T_DECAY[0]);
        assert_eq!(table(&T_DECAY, 1.0), T_DECAY[10]);
        let mid = table(&T_DECAY, 0.25); // i=2, f=0.5
        assert_eq!(mid, 0.5 * T_DECAY[2] + 0.5 * T_DECAY[3]);
    }

    #[test]
    fn old_kepler1_states_rewrite_the_lfo_rate() {
        // version < 4 with LFO sync on (panel 6 -> internal 0x31): stored rate rewritten
        let mut panel = default_panel();
        panel[6] = 1.0;
        panel[5] = 0.5;
        let p = parse_state(&kepler1_state(&panel, 2));
        assert!(p.usable);
        let expect = {
            let e = ((0.5f32 * 7.0) as f64).exp2() as f32;
            let n_old = ((e - 1.0) * 48.370079 + 1.1) as i32;
            let m = (9216.0f32 / n_old as f32 + 0.1) as i32;
            let l = (((m - 1) as f32 * 0.020673936 + 1.0) as f64).ln() as f32;
            1.0f32 - l * 0.2060993
        };
        assert!((p.values[0x30] - expect).abs() < 1e-7, "{} vs {expect}", p.values[0x30]);
        assert!(p.order.iter().any(|o| o.0 == -1 && (o.1 - expect).abs() < 1e-7));
        // a version-4 state keeps the stored rate (need the v>2 bytes: rebuild with them)
        let mut st4 = kepler1_state(&panel, 4);
        st4.extend_from_slice(&[0, 0, 0]); // gate/noise/oversampling bytes, off
        let p4 = parse_state(&st4);
        assert!(p4.usable);
        assert_eq!(p4.values[0x30], 0.5);
    }

    #[test]
    fn value_reads_defaults_for_absent_panels_and_set_grows_states() {
        // Kepler-1 34-float state: retrig panels read from defaults, edit grows to 36
        let mut st = kepler1_state(&default_panel(), 2);
        assert_eq!(kepler_value(&st, 30, false), Some(0.0));
        assert_eq!(kepler_value(&st, 34, false), Some(0.0));
        assert_eq!(kepler_value(&st, 34, true), None);
        let size_before = u32_at(&st, 4);
        assert!(kepler_set_value(&mut st, 34, false, 0.75));
        assert_eq!(u32_at(&st, 0x1D), 36);
        assert_eq!(u32_at(&st, 4), size_before + 8);
        assert_eq!(kepler_value(&st, 34, false), Some(0.75));
        assert!(kepler_state_usable(&st));
        assert!(!kepler_set_value(&mut st, 34, false, f32::NAN));
        // Exo 151-float state: panels 0x97.. read defaults, edit grows to 0x9b
        let mut st = exo_state(&vec![0.25f32; 0x97], 2, &[], false);
        assert_eq!(kepler_value(&st, 0x98, true), Some(0.5));
        assert_eq!(kepler_value(&st, 0x98, false), None);
        assert!(kepler_set_value(&mut st, 0x98, true, 0.25));
        assert_eq!(u32_at(&st, 0x1D), 0x9b);
        assert_eq!(kepler_value(&st, 0x98, true), Some(0.25));
        assert!(kepler_exo_state(&st));
        // wrapped Exo: the outer size grows with the stream
        let mut st = exo_wrapped(&exo_state(&vec![0.25f32; 0x97], 2, &[], false));
        let outer_before = u32_at(&st, 8);
        assert!(kepler_set_value(&mut st, 0x99, true, 0.5));
        assert_eq!(u32_at(&st, 8), outer_before + 16);
        assert_eq!(u32_at(&st, 16 + 0x1D), 0x9b);
        assert!(kepler_exo_state(&st));
    }

    #[test]
    fn param_tables_are_sorted_with_the_cpp_names() {
        let k = kepler_params();
        assert_eq!(k.len(), 36);
        assert!(k.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(k[19], (19, "Cutoff"));
        assert_eq!(k[34], (34, "LFO retrig"));
        let x = kepler_exo_params();
        assert!(x.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(x.first().unwrap(), &(0x00, "DCO1 LFO1"));
        assert_eq!(x.last().unwrap(), &(0x9a, "HPF on"));
        assert!(!x.iter().any(|p| p.0 == 0x54 || p.0 == 0x5b));
        assert!(x.contains(&(0x71, "Delay time")));
        assert!(x.contains(&(0x48, "Volume")));
    }
}
