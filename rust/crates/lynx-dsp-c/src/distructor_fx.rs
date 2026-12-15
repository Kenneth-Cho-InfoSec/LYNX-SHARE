//! Port of `src/core/DistructorFx.{h,cpp}`, the pure state / parameter slice: the module and
//! whole-plugin state (`parse` / `parseModule` / `serialize`, FL's little-endian layout), the
//! EffectSlot blob that carries the FL state plus the cabinet impulse files
//! (`packBlob` / `parseBlob`), the impulse table and its used / path helpers, the slot parameters
//! (`toParams`) and their texts (`paramText`), the default module and `moduleName`.
//!
//! Documented boundary: the audio engine (`Module` / `Engine` / `make`, the distortion, filter,
//! chorus and amp/cabinet processors) is not in this crate yet. It needs the DSP cores of
//! `FlangusFastDist`, `FruityDelay` and `NativeCabinets`, plus WavPack for the impulse files.
//! Nothing here is a stub: this slice is complete on its own.

pub const MAX_MODULES: usize = 4;
pub const MODULE_PARAMS: usize = 49;
pub const EFFECT_PARAMS: usize = 13;

/// The module kinds (`ModuleType`): they pick which of the 49 controls are used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleType {
    Distortion = 0,
    Filter = 1,
    Chorus = 2,
    AmpCab = 3,
}

impl ModuleType {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Filter,
            2 => Self::Chorus,
            3 => Self::AmpCab,
            _ => Self::Distortion,
        }
    }
}

/// One module's saved state (`Module_x64.dll`'s own state, version 1..4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleState {
    pub version: i32,
    /// `ModuleType` (0..3).
    pub module_type: i32,
    /// Distortion algorithm 0..17.
    pub algorithm: i32,
    /// 0..4: x2^oversample around the distortion / filter modules.
    pub oversample: i32,
    /// Distortion: DC blocker after the module.
    pub remove_dc: bool,
    pub bypass: bool,
    /// Filter type 0..21.
    pub filter_type: i32,
    pub smooth_filter: bool,
    /// Amp/cabinet impulse 0..58.
    pub impulse: i32,
    pub p: [i32; MODULE_PARAMS],
    /// Chorus: 0 wide, 1 mono, 2 stereo.
    pub chorus_mode: i32,
    /// Amp/cabinet: the impulse's `.wv` file (from the user's installation, not part of FL's
    /// state). Empty: read it from the impulse folder.
    pub impulse_file: Vec<u8>,
}

impl Default for ModuleState {
    fn default() -> Self {
        Self {
            version: 4,
            module_type: 0,
            algorithm: 0,
            oversample: 0,
            remove_dc: true,
            bypass: false,
            filter_type: 0,
            smooth_filter: true,
            impulse: 1,
            p: [0; MODULE_PARAMS],
            chorus_mode: 0,
            impulse_file: Vec::new(),
        }
    }
}

/// The whole plugin's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    pub modules: Vec<ModuleState>,
    /// The final soft clipper.
    pub clip: bool,
    pub order: [i32; MAX_MODULES],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 5, modules: Vec::new(), clip: true, order: [0, 1, 2, 3] }
    }
}

/// The amp/cabinet impulse list (`Module_x64`'s table: display name, file in the installation's
/// `Plugins\Fruity\Effects\Distructor\module\impulses` folder, output level). Entries without a
/// file are headings.
#[derive(Clone, Copy, Debug)]
pub struct ImpulseInfo {
    pub name: &'static str,
    pub file: Option<&'static str>,
    pub level: f32,
}

/// `moduleDefaults`: a new module's initial controls.
pub const MODULE_DEFAULTS: [i32; MODULE_PARAMS] = [
    0, 5000, 0, 10000, 0, 0, 500, 5000, 5000, 10000, 500, 5000, 5000, 10000, 2000, 0, 128, 10, 128, 128, 0, 100, 128,
    500, 0, 1000, 0, 950, 2000, 5000, 2000, 5000, 8400, 0, 0, 0, 5000, 10000, 5000, 10000, 0, 0, 0, 108, 2880, 1500,
    1995, 0, 0,
];

pub const IMPULSE_TABLE: [ImpulseInfo; 59] = [
    ImpulseInfo { name: "-Cabinets Stereo", file: None, level: 0.0 },
    ImpulseInfo { name: "Blues", file: Some("IMP Cabinet Stereo Blues.wv"), level: 0.0260000005 },
    ImpulseInfo { name: "Guitaro", file: Some("IMP Cabinet Stereo Guitaro.wv"), level: 0.100000001 },
    ImpulseInfo { name: "Metal", file: Some("IMP Cabinet Stereo Metal.wv"), level: 0.0799999982 },
    ImpulseInfo { name: "Muffled", file: Some("IMP Cabinet Stereo Muffled.wv"), level: 0.0580000021 },
    ImpulseInfo { name: "Wide", file: Some("IMP Cabinet Stereo Wide.wv"), level: 0.0860000029 },
    ImpulseInfo { name: "Combo 01", file: Some("IMP Cabinet Stereo Combo 01.wv"), level: 0.150000006 },
    ImpulseInfo { name: "Combo 02", file: Some("IMP Cabinet Stereo Combo 02.wv"), level: 0.136000007 },
    ImpulseInfo { name: "Combo 03", file: Some("IMP Cabinet Stereo Combo 03.wv"), level: 0.128000006 },
    ImpulseInfo { name: "Combo 04", file: Some("IMP Cabinet Stereo Combo 04.wv"), level: 0.100000001 },
    ImpulseInfo { name: "Combo 05", file: Some("IMP Cabinet Stereo Combo 05.wv"), level: 0.159999996 },
    ImpulseInfo { name: "Combo 06", file: Some("IMP Cabinet Stereo Combo 06.wv"), level: 0.128000006 },
    ImpulseInfo { name: "Combo 07", file: Some("IMP Cabinet Stereo Combo 07.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Combo 08", file: Some("IMP Cabinet Stereo Combo 08.wv"), level: 0.100000001 },
    ImpulseInfo { name: "Combo 09", file: Some("IMP Cabinet Stereo Combo 09.wv"), level: 0.129999995 },
    ImpulseInfo { name: "Combo 10", file: Some("IMP Cabinet Stereo Combo 10.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Combo 11", file: Some("IMP Cabinet Stereo Combo 11.wv"), level: 0.100000001 },
    ImpulseInfo { name: "Combo 12", file: Some("IMP Cabinet Stereo Combo 12.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Combo 13", file: Some("IMP Cabinet Stereo Combo 13.wv"), level: 0.101999998 },
    ImpulseInfo { name: "Combo 14", file: Some("IMP Cabinet Stereo Combo 14.wv"), level: 0.100000001 },
    ImpulseInfo { name: "-Cabinets Mono", file: None, level: 0.0 },
    ImpulseInfo { name: "Closest", file: Some("IMP Cabinet Mono Closest.wv"), level: 0.158000007 },
    ImpulseInfo { name: "Closer", file: Some("IMP Cabinet Mono Closer.wv"), level: 0.129999995 },
    ImpulseInfo { name: "Close", file: Some("IMP Cabinet Mono Close.wv"), level: 0.129999995 },
    ImpulseInfo { name: "Medium", file: Some("IMP Cabinet Mono Medium.wv"), level: 0.109999999 },
    ImpulseInfo { name: "Far", file: Some("IMP Cabinet Mono Far.wv"), level: 0.0960000008 },
    ImpulseInfo { name: "Farther", file: Some("IMP Cabinet Mono Farther.wv"), level: 0.0879999995 },
    ImpulseInfo { name: "-Hardcore Stereo", file: None, level: 0.0 },
    ImpulseInfo { name: "Model AB", file: Some("IMP Cabinet Model AB.wv"), level: 0.0260000005 },
    ImpulseInfo { name: "Model CD", file: Some("IMP Cabinet Model CD.wv"), level: 0.129999995 },
    ImpulseInfo { name: "Model EF", file: Some("IMP Cabinet Model EF.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Model GH", file: Some("IMP Cabinet Model GH.wv"), level: 0.200000003 },
    ImpulseInfo { name: "Model IJ", file: Some("IMP Cabinet Model IJ.wv"), level: 0.0700000003 },
    ImpulseInfo { name: "Model KL", file: Some("IMP Cabinet Model KL.wv"), level: 0.172000006 },
    ImpulseInfo { name: "Model MN", file: Some("IMP Cabinet Model MN.wv"), level: 0.0680000037 },
    ImpulseInfo { name: "Model OP", file: Some("IMP Cabinet Model OP.wv"), level: 0.0250000004 },
    ImpulseInfo { name: "Model QR", file: Some("IMP Cabinet Model QR.wv"), level: 0.0560000017 },
    ImpulseInfo { name: "Model ST", file: Some("IMP Cabinet Model ST.wv"), level: 0.0240000002 },
    ImpulseInfo { name: "-Hardcore Mono", file: None, level: 0.0 },
    ImpulseInfo { name: "Model A", file: Some("IMP Cabinet Model A.wv"), level: 0.104000002 },
    ImpulseInfo { name: "Model B", file: Some("IMP Cabinet Model B.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Model C", file: Some("IMP Cabinet Model C.wv"), level: 0.101999998 },
    ImpulseInfo { name: "Model D", file: Some("IMP Cabinet Model D.wv"), level: 0.137999997 },
    ImpulseInfo { name: "Model E", file: Some("IMP Cabinet Model E.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Model F", file: Some("IMP Cabinet Model F.wv"), level: 0.0799999982 },
    ImpulseInfo { name: "Model G", file: Some("IMP Cabinet Model G.wv"), level: 0.120000005 },
    ImpulseInfo { name: "Model H", file: Some("IMP Cabinet Model H.wv"), level: 0.136000007 },
    ImpulseInfo { name: "Model I", file: Some("IMP Cabinet Model I.wv"), level: 0.108000003 },
    ImpulseInfo { name: "Model J", file: Some("IMP Cabinet Model J.wv"), level: 0.148000002 },
    ImpulseInfo { name: "Model K", file: Some("IMP Cabinet Model K.wv"), level: 0.124000005 },
    ImpulseInfo { name: "Model L", file: Some("IMP Cabinet Model L.wv"), level: 0.140000001 },
    ImpulseInfo { name: "Model M", file: Some("IMP Cabinet Model M.wv"), level: 0.0799999982 },
    ImpulseInfo { name: "Model N", file: Some("IMP Cabinet Model N.wv"), level: 0.109999999 },
    ImpulseInfo { name: "Model O", file: Some("IMP Cabinet Model O.wv"), level: 0.0560000017 },
    ImpulseInfo { name: "Model P", file: Some("IMP Cabinet Model P.wv"), level: 0.0520000011 },
    ImpulseInfo { name: "Model Q", file: Some("IMP Cabinet Model Q.wv"), level: 0.0759999976 },
    ImpulseInfo { name: "Model R", file: Some("IMP Cabinet Model R.wv"), level: 0.064000003 },
    ImpulseInfo { name: "Model S", file: Some("IMP Cabinet Model S.wv"), level: 0.0920000002 },
    ImpulseInfo { name: "Model T", file: Some("IMP Cabinet Model T.wv"), level: 0.064000003 },
];

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn put_i32(v: &mut Vec<u8>, x: i32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// The defaults of a new module (`Module_x64`'s own initial controls).
pub fn default_module(module_type: ModuleType) -> ModuleState {
    ModuleState { module_type: module_type as i32, p: MODULE_DEFAULTS, ..ModuleState::default() }
}

/// One module's own state block (231 bytes for version 4). `used` receives the bytes read.
/// `None` = not a module state.
pub fn parse_module(d: &[u8], used: Option<&mut usize>) -> Option<ModuleState> {
    if d.len() < 4 {
        return None;
    }
    let mut m = ModuleState::default();
    m.version = i32_at(d, 0);
    if !(1..=4).contains(&m.version) {
        return None;
    }
    let need =
        4 + 12 + 2 + 4 + 1 + 4 + 196 + if m.version > 1 { 4 } else { 0 } + if m.version >= 4 { 4 } else { 0 };
    if d.len() < need {
        return None;
    }
    let mut o = 4;
    m.module_type = i32_at(d, o).clamp(0, 3);
    o += 4;
    m.algorithm = i32_at(d, o).clamp(0, 17);
    o += 4;
    m.oversample = i32_at(d, o).clamp(0, 4);
    o += 4;
    m.remove_dc = d[o] != 0;
    m.bypass = d[o + 1] != 0;
    o += 2;
    m.filter_type = i32_at(d, o).clamp(0, 21);
    o += 4;
    m.smooth_filter = d[o] != 0;
    o += 1;
    m.impulse = i32_at(d, o).clamp(0, 58);
    o += 4;
    for k in 0..MODULE_PARAMS {
        m.p[k] = i32_at(d, o + 4 * k);
    }
    o += 196;
    if m.version > 1 {
        o += 4;
    }
    if m.version >= 4 {
        m.chorus_mode = i32_at(d, o);
        o += 4;
    }
    if let Some(used) = used {
        *used = o;
    }
    Some(m)
}

/// FL's saved state of the whole plugin. `None` = not a Distructor state.
pub fn parse(b: &[u8]) -> Option<State> {
    if b.len() < 8 {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(b, 0);
    let n = i32_at(b, 4);
    if !(1..=5).contains(&s.version) || n < 0 || n > MAX_MODULES as i32 {
        return None;
    }
    let mut o = 8;
    for _ in 0..n {
        let mut used = 0;
        let m = parse_module(&b[o..], Some(&mut used))?;
        s.modules.push(m);
        o += used;
    }
    if o < b.len() {
        s.clip = b[o] != 0;
        o += 1;
    }
    if s.version > 3 && o + 4 <= b.len() {
        let cnt = i32_at(b, o);
        o += 4;
        let mut k = 0;
        while k < cnt && o + 4 <= b.len() {
            if k < MAX_MODULES as i32 {
                s.order[k as usize] = i32_at(b, o);
            }
            k += 1;
            o += 4;
        }
    }
    Some(s)
}

/// Writes FL's layout back (version 5 / module version 4).
pub fn serialize(s: &State) -> Vec<u8> {
    let mut v = Vec::new();
    put_i32(&mut v, 5);
    put_i32(&mut v, s.modules.len() as i32);
    for m in &s.modules {
        put_i32(&mut v, 4);
        put_i32(&mut v, m.module_type);
        put_i32(&mut v, m.algorithm);
        put_i32(&mut v, m.oversample);
        v.push(u8::from(m.remove_dc));
        v.push(u8::from(m.bypass));
        put_i32(&mut v, m.filter_type);
        v.push(u8::from(m.smooth_filter));
        put_i32(&mut v, m.impulse);
        for &x in &m.p {
            put_i32(&mut v, x);
        }
        put_i32(&mut v, 0);
        put_i32(&mut v, m.chorus_mode);
    }
    v.push(u8::from(s.clip));
    put_i32(&mut v, 4);
    for x in s.order {
        put_i32(&mut v, x);
    }
    put_i32(&mut v, 0);
    v.push(1);
    v
}

/// A short description of a module for the UI ("Distortion", "Filter", ...).
pub fn module_name(m: &ModuleState) -> &'static str {
    const TYPES: [&str; 4] = ["Distortion", "Filter", "Chorus", "Amp/Cab"];
    TYPES[m.module_type.clamp(0, 3) as usize]
}

const BLOB_MAGIC: [u8; 4] = [b'L', b'X', b'D', b'T'];

/// `EffectSlot::state`: FL's state plus the cabinet impulse files it uses.
pub fn pack_blob(fl_state: &[u8], impulses: &std::collections::BTreeMap<i32, Vec<u8>>) -> Vec<u8> {
    let mut v = BLOB_MAGIC.to_vec();
    put_i32(&mut v, 1);
    put_i32(&mut v, fl_state.len() as i32);
    v.extend_from_slice(fl_state);
    put_i32(&mut v, impulses.len() as i32);
    for (idx, bytes) in impulses {
        put_i32(&mut v, *idx);
        put_i32(&mut v, bytes.len() as i32);
        v.extend_from_slice(bytes);
    }
    v
}

/// The state of a blob (or of a bare FL state), with the impulse files attached to the
/// amp/cabinet modules.
pub fn parse_blob(b: &[u8]) -> Option<State> {
    if b.len() < 12 || b[0..4] != BLOB_MAGIC {
        return parse(b);
    }
    let mut o = 8;
    let fl_len = u32_at(b, o) as usize;
    o += 4;
    if o + fl_len > b.len() {
        return None;
    }
    let mut s = parse(&b[o..o + fl_len])?;
    o += fl_len;
    if o + 4 > b.len() {
        return Some(s);
    }
    let count = u32_at(b, o);
    o += 4;
    let mut files: std::collections::BTreeMap<i32, Vec<u8>> = std::collections::BTreeMap::new();
    let mut k = 0;
    while k < count && o + 8 <= b.len() {
        let idx = u32_at(b, o) as i32;
        let len = u32_at(b, o + 4) as usize;
        o += 8;
        if o + len > b.len() {
            break;
        }
        files.insert(idx, b[o..o + len].to_vec());
        o += len;
        k += 1;
    }
    for m in &mut s.modules {
        if m.module_type == ModuleType::AmpCab as i32 {
            if let Some(file) = files.get(&m.impulse) {
                m.impulse_file = file.clone();
            }
        }
    }
    Some(s)
}

/// The impulse indices the state's amp/cabinet modules use.
pub fn impulses_used(s: &State) -> Vec<i32> {
    let mut v = Vec::new();
    for m in &s.modules {
        if m.module_type == ModuleType::AmpCab as i32
            && IMPULSE_TABLE[m.impulse.clamp(0, 58) as usize].file.is_some()
            && !v.contains(&m.impulse)
        {
            v.push(m.impulse);
        }
    }
    v
}

/// An impulse's path relative to `%FLStudioFactoryData%` (empty for a heading).
pub fn impulse_path(impulse: i32) -> String {
    match IMPULSE_TABLE[impulse.clamp(0, 58) as usize].file {
        None => String::new(),
        Some(f) => format!("Plugins\\Fruity\\Effects\\Distructor\\module\\impulses\\{f}"),
    }
}

/// The slot parameters (see `EFFECT_PARAMS`) of a state.
pub fn to_params(s: &State, params: &mut [f32; EFFECT_PARAMS]) {
    *params = [0.0; EFFECT_PARAMS];
    for (m, module) in s.modules.iter().take(MAX_MODULES).enumerate() {
        for j in 0..3 {
            params[3 * m + j] = ((module.p[36 + j] as f64) / 10000.0).clamp(0.0, 1.0) as f32;
        }
    }
    params[12] = if s.clip { 1.0 } else { 0.0 };
}

/// `pow2AtLeast`: the next power of two at or above `v`.
pub fn pow2_at_least(v: usize) -> i32 {
    let mut p = 1i32;
    while (p as usize) < v {
        p <<= 1;
    }
    p
}

/// FL's stereo gain matrix (`outL = m0·L + m2·R`, `outR = m1·R + m3·L`) for a gain and a
/// separation at centre pan: separation > 0 merges (`(5^s − 1)/4`), < 0 separates. The C++ uses
/// `long double`; this port keeps `f64` (the crate convention for x87 paths).
pub fn gain_matrix(gain: f32, sep: f32) -> [f32; 4] {
    if sep == 0.0 {
        return [gain, gain, 0.0, 0.0];
    }
    if gain == 0.0 {
        return [0.0; 4];
    }
    let mut m = [0.0f32; 4];
    let a = 0.7853981633974483f64;
    let g = (gain * 1.41421354f32) as f64;
    m[0] = (a.cos() * g) as f32;
    m[1] = (a.sin() * g) as f32;
    let mut k = sep;
    if sep > 0.0 {
        k = ((sep as f64 * 5.0f64.ln()).exp() - 1.0) as f32 * 0.25;
    }
    let fa = k.min(1.0);
    let fb = k.min(1.0);
    m[2] = m[0] * fa * 0.5;
    m[0] *= 1.0 - fa * 0.5;
    m[3] = m[1] * fb * 0.5;
    m[1] *= 1.0 - fb * 0.5;
    m
}

/// A per-sample linear ramp.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ramp {
    pub start: f32,
    pub inc: f32,
}

/// Starts a ramp from `current` to `target` over `n` samples, at most `max_step` per sample.
pub fn ramp(current: &mut f32, target: f32, n: i32, max_step: f32) -> Ramp {
    let mut r = Ramp::default();
    r.start = *current;
    r.inc = target - r.start;
    if r.inc != 0.0 {
        *current = target;
        r.inc /= n as f32;
        if r.inc.abs() > max_step {
            r.inc = max_step.copysign(r.inc);
            *current = r.start + r.inc * n as f32;
            if current.abs() < 5.96046448e-08 {
                *current = 0.0;
                r.inc = -r.start / n as f32;
            }
        }
    }
    r
}

fn put(d: &mut f32, v: f32, add: bool) {
    *d = if add { v + *d } else { v };
}

/// `dst (=, or += when add) src × matrix`, the matrix ramped per sample in pairs.
pub fn apply_matrix(src: &[f32], dst: &mut [f32], n: usize, m0: [f32; 4], rp: &[Ramp; 4], add: bool) {
    let ramping = rp.iter().any(|r| r.inc != 0.0);
    let mut m = m0;
    if !ramping {
        if m[2] == 0.0 && m[3] == 0.0 {
            if m[0] == 0.0 && m[1] == 0.0 {
                if !add {
                    for d in &mut dst[..2 * n] {
                        *d = 0.0;
                    }
                }
                return;
            }
            for i in 0..n {
                put(&mut dst[2 * i], src[2 * i] * m[0], add);
                put(&mut dst[2 * i + 1], src[2 * i + 1] * m[1], add);
            }
            return;
        }
        for i in 0..n {
            let a = src[2 * i];
            let b = src[2 * i + 1];
            put(&mut dst[2 * i], a * m[0] + b * m[2], add);
            put(&mut dst[2 * i + 1], b * m[1] + a * m[3], add);
        }
        return;
    }
    let mut i = 0;
    while i + 1 < n {
        let mut m1 = [0.0f32; 4];
        for k in 0..4 {
            m1[k] = m[k] + rp[k].inc;
        }
        let mut a = src[2 * i];
        let mut b = src[2 * i + 1];
        put(&mut dst[2 * i], a * m[0] + b * m[2], add);
        put(&mut dst[2 * i + 1], b * m[1] + a * m[3], add);
        a = src[2 * i + 2];
        b = src[2 * i + 3];
        put(&mut dst[2 * i + 2], a * m1[0] + b * m1[2], add);
        put(&mut dst[2 * i + 3], b * m1[1] + a * m1[3], add);
        for k in 0..4 {
            m[k] = m1[k] + rp[k].inc;
        }
        i += 2;
    }
    if i < n {
        let a = src[2 * i];
        let b = src[2 * i + 1];
        put(&mut dst[2 * i], a * m[0] + b * m[2], add);
        put(&mut dst[2 * i + 1], b * m[1] + a * m[3], add);
    }
}

/// The plugins' soft clipper: `|x|` above `thr` bends into
/// `thr + (1 − thr)·(1 − 2^((thr − |x|)·log2(e)/(1 − thr)))`, keeping the sign. The C++ runs it in
/// x87 `long double`; this port keeps `f64` (the crate convention for x87 paths).
pub fn soft_clip_block(y: &mut [f32], thr: f32) {
    let mut w = 1.0f32 - thr;
    if w <= 0.0 {
        w = 1.5258789e-05;
    }
    let c = 1.0f32 / w;
    let thr_bits = thr.to_bits() as i32;
    let t = thr as f64;
    let wd = w as f64;
    let cc = c as f64;
    for v in y {
        let xb = v.to_bits();
        let ab = xb & 0x7fff_ffff;
        if thr_bits < ab as i32 {
            let ax = f32::from_bits(ab) as f64;
            let mut e = (t - ax) * cc;
            e *= 1.44269504088896340736;
            let r = (-2.0f64.powf(e) + 1.0) * wd + t;
            let f = r as f32;
            *v = f32::from_bits(f.to_bits() | (xb & 0x8000_0000));
        }
    }
}

/// The slot control law of `Engine::setControls`: a 0..1 value as FL's raw 0…10000.
pub fn control_raw(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) as f64 * 10000.0).round() as i32
}

/// The display text of one slot parameter.
pub fn param_text(param: i32, v: f32) -> String {
    if param == 12 {
        return if v >= 0.5 { "On".into() } else { "Off".into() };
    }
    if param % 3 == 1 {
        format!("{}%", (v * 100.0).round() as i32)
    } else {
        let g = v * 2.0; // 5000 = unity
        if g <= 0.0 {
            return "-inf dB".into();
        }
        format!("{:.1} dB", 20.0 * (g as f64).log10())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // From tests/DistructorTests.inc: each case's module state survives the FL layout round trip.
    struct Case {
        module_type: i32,
        algo: i32,
        os: i32,
        dc: bool,
        ftype: i32,
        smooth: bool,
        mode: i32,
        set: &'static [(usize, i32)],
    }

    const CASES: [Case; 15] = [
        Case { module_type: 0, algo: 0, os: 0, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(0, 3000), (1, 7000), (2, 6000), (3, 5000), (4, 4000), (5, 1)] },
        Case { module_type: 0, algo: 1, os: 1, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(16, 150), (17, 6), (18, 100), (19, 90), (20, 1)] },
        Case { module_type: 0, algo: 2, os: 0, dc: false, ftype: 0, smooth: true, mode: 0, set: &[(21, 60), (22, 140), (36, 9000)] },
        Case { module_type: 0, algo: 14, os: 0, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(6, 4000), (7, 6000), (8, 3000), (9, 5000)] },
        Case { module_type: 0, algo: 15, os: 0, dc: false, ftype: 0, smooth: true, mode: 0, set: &[(10, 3000), (11, 4000), (12, 6000), (13, 3000), (14, 7000), (15, 1)] },
        Case { module_type: 0, algo: 16, os: 0, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(28, 3000), (29, 1000), (30, 7000), (31, 4000), (32, 6000), (33, 1)] },
        Case { module_type: 0, algo: 17, os: 2, dc: false, ftype: 0, smooth: true, mode: 0, set: &[(34, 4000), (35, 6000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(39, 3000), (40, 5000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 12, smooth: false, mode: 0, set: &[(39, 5500), (40, 8000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 11, smooth: true, mode: 0, set: &[(39, 6000), (40, 7000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 15, smooth: false, mode: 0, set: &[(39, 4000), (40, 6000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 17, smooth: true, mode: 0, set: &[(39, 5000), (40, 3000)] },
        Case { module_type: 1, algo: 0, os: 0, dc: true, ftype: 14, smooth: false, mode: 0, set: &[(39, 3000), (40, 8000)] },
        Case { module_type: 2, algo: 0, os: 0, dc: true, ftype: 0, smooth: true, mode: 2, set: &[(43, 60), (44, 1500), (45, 2500), (46, 2000), (47, 800), (48, 500)] },
        Case { module_type: 0, algo: 5, os: 0, dc: true, ftype: 0, smooth: true, mode: 0, set: &[(23, 400), (24, 100), (25, 900), (26, -300), (27, 900)] },
    ];

    #[test]
    fn state_round_trips_through_fl_layout() {
        for c in &CASES {
            let mut m = default_module(ModuleType::from_i32(c.module_type));
            m.algorithm = c.algo;
            m.oversample = c.os;
            m.remove_dc = c.dc;
            m.filter_type = c.ftype;
            m.smooth_filter = c.smooth;
            m.chorus_mode = c.mode;
            for &(k, v) in c.set {
                m.p[k] = v;
            }
            let st = State { modules: vec![m.clone()], clip: false, ..State::default() };
            let parsed = parse(&serialize(&st)).expect("round trip parses");
            assert_eq!(parsed.modules.len(), 1);
            assert_eq!(parsed.modules[0].p, m.p);
            assert_eq!(parsed.modules[0].filter_type, m.filter_type);
        }
    }

    #[test]
    fn blob_keeps_state_and_impulses() {
        let mut st = State::default();
        st.modules.push(default_module(ModuleType::AmpCab));
        st.modules.push(default_module(ModuleType::Distortion));
        st.modules[0].impulse = 21;
        let fl = serialize(&st);
        let mut files = BTreeMap::new();
        files.insert(21, vec![1u8, 2, 3]);
        let blob = pack_blob(&fl, &files);
        let back = parse_blob(&blob).expect("blob parses");
        assert_eq!(back.modules.len(), 2);
        assert_eq!(back.modules[0].impulse_file, vec![1, 2, 3]);
        assert!(back.modules[1].impulse_file.is_empty());
        assert_eq!(impulses_used(&st), vec![21]);
        assert!(impulse_path(21).contains("IMP Cabinet Mono Closest.wv"));
        let mut p = [0.0f32; EFFECT_PARAMS];
        to_params(&st, &mut p);
        assert_eq!(p[0], 0.5);
        assert_eq!(p[1], 1.0);
        assert_eq!(p[2], 0.5);
        assert_eq!(p[12], 1.0);
        assert_eq!(p[6], 0.0);
    }

    #[test]
    fn parse_rejects_bad_states() {
        assert!(parse(&[]).is_none());
        assert!(parse(&[1, 0, 0, 0]).is_none());
        // version 0 is not a state
        let mut v = Vec::new();
        put_i32(&mut v, 0);
        put_i32(&mut v, 0);
        assert!(parse(&v).is_none());
        // a module count over the limit
        let mut v = Vec::new();
        put_i32(&mut v, 5);
        put_i32(&mut v, 5);
        assert!(parse(&v).is_none());
        // a truncated module
        let mut v = Vec::new();
        put_i32(&mut v, 5);
        put_i32(&mut v, 1);
        put_i32(&mut v, 4);
        assert!(parse(&v).is_none());
        // a module version outside 1..4
        let mut v = Vec::new();
        put_i32(&mut v, 5);
        put_i32(&mut v, 1);
        put_i32(&mut v, 0);
        assert!(parse(&v).is_none());
    }

    #[test]
    fn module_parse_reports_the_bytes_used() {
        let m = default_module(ModuleType::Filter);
        let st = State { modules: vec![m], clip: false, ..State::default() };
        let bytes = serialize(&st);
        let mut used = 0;
        let parsed = parse_module(&bytes[8..], Some(&mut used)).expect("module parses");
        assert_eq!(used, 231);
        assert_eq!(parsed.module_type, ModuleType::Filter as i32);
        assert_eq!(module_name(&parsed), "Filter");
    }

    #[test]
    fn bare_fl_state_goes_through_parse_blob() {
        let st = State { modules: vec![default_module(ModuleType::Chorus)], ..State::default() };
        let fl = serialize(&st);
        let back = parse_blob(&fl).expect("bare state parses");
        assert_eq!(back.modules.len(), 1);
        assert_eq!(back.modules[0].module_type, ModuleType::Chorus as i32);
    }

    #[test]
    fn param_texts() {
        assert_eq!(param_text(12, 0.7), "On");
        assert_eq!(param_text(12, 0.2), "Off");
        assert_eq!(param_text(1, 0.37), "37%");
        assert_eq!(param_text(0, 0.5), "0.0 dB");
        assert_eq!(param_text(0, 0.0), "-inf dB");
        assert_eq!(param_text(2, 1.0), "6.0 dB");
    }

    fn near(got: f32, want: f32, tol: f32) {
        assert!((got - want).abs() <= tol, "{got} vs {want}");
    }

    #[test]
    fn engine_helpers_match_cpp() {
        assert_eq!(pow2_at_least(0), 1);
        assert_eq!(pow2_at_least(1), 1);
        assert_eq!(pow2_at_least(2), 2);
        assert_eq!(pow2_at_least(3), 4);
        assert_eq!(pow2_at_least(5), 8);
        assert_eq!(pow2_at_least(1000), 1024);
        assert_eq!(pow2_at_least(1001), 1024);

        for (gain, sep, want) in [
            (1.0, 0.0, [1.0, 1.0, 0.0, 0.0]),
            (0.5, 0.5, [0.422745764, 0.422745764, 0.0772542506, 0.0772542506]),
            (0.5, -0.5, [0.625, 0.625, -0.125, -0.125]),
            (0.0, 0.3, [0.0, 0.0, 0.0, 0.0]),
            (1.3, 0.25, [1.21950579, 1.21950579, 0.0804941729, 0.0804941729]),
        ] {
            let m = gain_matrix(gain, sep);
            for k in 0..4 {
                near(m[k], want[k], 1e-6);
            }
        }

        let mut cur = 0.1f32;
        for (after, start, inc) in [(0.449999988, 0.100000001, 0.0500000007), (0.799999952, 0.449999988, 0.0500000007), (1.0, 0.799999952, 0.0285714362)] {
            let r = ramp(&mut cur, 1.0, 7, 0.05);
            assert_eq!(cur, after);
            assert_eq!(r.start, start);
            assert_eq!(r.inc, inc);
        }
        let mut cur = -0.2f32;
        let r = ramp(&mut cur, 0.0, 5, 1.0);
        assert_eq!(cur, 0.0);
        assert_eq!(r.start, -0.200000003);
        assert_eq!(r.inc, 0.0399999991);

        assert_eq!(control_raw(0.3), 3000);
        assert_eq!(control_raw(0.5), 5000);
        assert_eq!(control_raw(1.0), 10000);
        assert_eq!(control_raw(-1.0), 0);
        assert_eq!(control_raw(0.12345), 1235);
    }

    #[test]
    fn apply_matrix_and_soft_clip_match_cpp() {
        let src = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8, 0.9, -1.0, 1.1, -1.2, 1.3, -1.4, 1.5, -1.6];
        let m0 = [0.7f32, 0.6, 0.3, 0.2];
        let rp = [Ramp::default(); 4];
        let mut dst = [0.25f32; 16];
        apply_matrix(&src, &mut dst, 7, m0, &rp, false);
        let want1 = [
            0.00999999791f32, -0.100000001, 0.0900000036, -0.180000007, 0.169999987, -0.26000002, 0.24999997, -0.340000033,
            0.329999983, -0.420000017, 0.409999967, -0.5, 0.48999995, -0.580000043, 0.25, 0.25,
        ];
        for k in 0..16 {
            near(dst[k], want1[k], 1e-6);
        }
        dst = [0.25f32; 16];
        apply_matrix(&src, &mut dst, 7, m0, &rp, true);
        let want2 = [
            0.25999999f32, 0.150000006, 0.340000004, 0.0699999928, 0.419999987, -0.0100000203, 0.49999997, -0.0900000334,
            0.579999983, -0.170000017, 0.659999967, -0.25, 0.73999995, -0.330000043, 0.25, 0.25,
        ];
        for k in 0..16 {
            near(dst[k], want2[k], 1e-6);
        }
        let mut rp = [Ramp::default(); 4];
        for (k, r) in rp.iter_mut().enumerate() {
            r.inc = 0.01 * (k + 1) as f32;
        }
        dst = [0.25f32; 16];
        apply_matrix(&src, &mut dst, 5, m0, &rp, false);
        let want3 = [
            0.00999999791f32, -0.100000001, 0.0809999853, -0.175999999, 0.143999964, -0.244000003, 0.198999971,
            -0.30400002, 0.245999932, -0.355999976, 0.25, 0.25, 0.25, 0.25, 0.25, 0.25,
        ];
        for k in 0..16 {
            near(dst[k], want3[k], 1e-6);
        }

        let mut y = [0.0f32, 0.5, -0.5, 0.78125, -0.9, 1.2, -1.5, 3.0, -0.1];
        soft_clip_block(&mut y, 0.78125);
        let want = [0.0f32, 0.5, -0.5, 0.78125, -0.872887492, 0.96774596, -0.991815746, 0.999991417, -0.100000001];
        for k in 0..9 {
            near(y[k], want[k], 1e-5);
        }
    }

    // A hand-built module block of an older version: i32 version, type, algorithm, oversample,
    // 2 option bytes, filter type, smooth byte, impulse, 49 i32 controls, then the version extras.
    fn module_bytes(version: i32, chorus_mode: i32) -> Vec<u8> {
        let mut v = Vec::new();
        put_i32(&mut v, version);
        put_i32(&mut v, 3); // amp/cab
        put_i32(&mut v, 17); // clamped? 17 is the maximum
        put_i32(&mut v, 9); // clamped to 4
        v.push(0);
        v.push(1);
        put_i32(&mut v, 99); // clamped to 21
        v.push(0);
        put_i32(&mut v, 99); // clamped to 58
        for k in 0..MODULE_PARAMS {
            put_i32(&mut v, k as i32);
        }
        if version > 1 {
            put_i32(&mut v, 1234); // unknown
        }
        if version >= 4 {
            put_i32(&mut v, chorus_mode);
        }
        v
    }

    #[test]
    fn module_versions_have_their_own_lengths() {
        for (version, need) in [(1, 223), (2, 227), (3, 227), (4, 231)] {
            let bytes = module_bytes(version, 2);
            let mut used = 0;
            let m = parse_module(&bytes, Some(&mut used)).expect("module parses");
            assert_eq!(used, need, "version {version}");
            assert_eq!(m.version, version);
            assert_eq!(m.module_type, 3);
            assert_eq!(m.oversample, 4); // clamped
            assert_eq!(m.filter_type, 21);
            assert_eq!(m.impulse, 58);
            assert!(!m.remove_dc);
            assert!(m.bypass);
            assert!(!m.smooth_filter);
            assert_eq!(m.p[48], 48);
            assert_eq!(m.chorus_mode, if version >= 4 { 2 } else { 0 });
            // one byte short is rejected
            assert!(parse_module(&bytes[..need - 1], None).is_none());
        }
    }

    #[test]
    fn order_and_clip_round_trip() {
        let mut st = State { modules: vec![default_module(ModuleType::Filter)], clip: false, ..State::default() };
        st.order = [2, 0, 3, 1];
        let back = parse(&serialize(&st)).expect("parses");
        assert_eq!(back.order, [2, 0, 3, 1]);
        assert!(!back.clip);
        assert_eq!(back.version, 5);
    }

    #[test]
    fn old_state_versions_do_not_read_the_order_block() {
        // version 3: modules, clip byte, then (ignored) trailing bytes
        let mut v = Vec::new();
        put_i32(&mut v, 3);
        put_i32(&mut v, 1);
        v.extend_from_slice(&module_bytes(4, 0));
        v.push(0); // clip off
        put_i32(&mut v, 4);
        put_i32(&mut v, 9);
        let s = parse(&v).expect("version 3 parses");
        assert!(!s.clip);
        assert_eq!(s.order, [0, 1, 2, 3]); // not read
    }

    #[test]
    fn truncated_blob_and_impulse_edges() {
        let st = State { modules: vec![default_module(ModuleType::AmpCab)], ..State::default() };
        let fl = serialize(&st);
        let mut files = BTreeMap::new();
        files.insert(1, vec![9u8]);
        let blob = pack_blob(&fl, &files);
        // a blob whose FL state length runs past the end
        let mut bad = blob.clone();
        bad[8..12].copy_from_slice(&(fl.len() as i32 + 100).to_le_bytes());
        assert!(parse_blob(&bad).is_none());
        // a short "magic" buffer is treated as a bare FL state and rejected
        assert!(parse_blob(b"LXDT").is_none());
        // an impulse entry with a length past the end stops the walk; the state survives
        let mut cut = blob.clone();
        let o = cut.len() - 5; // the impulse entry's length field
        cut[o..o + 4].copy_from_slice(&200i32.to_le_bytes());
        let s = parse_blob(&cut).expect("state survives");
        assert!(s.modules[0].impulse_file.is_empty());
        // heading impulses have no path, out-of-range indices clamp
        assert_eq!(impulse_path(0), "");
        assert_eq!(impulse_path(-1), "");
        assert_eq!(impulse_path(999), impulse_path(58));
        // duplicates are listed once
        let mut dup = State::default();
        dup.modules.push(default_module(ModuleType::AmpCab));
        dup.modules.push(default_module(ModuleType::AmpCab));
        assert_eq!(impulses_used(&dup), vec![1]);
        // toParams clamps and stops at four modules
        let mut many = State::default();
        for _ in 0..5 {
            let mut m = default_module(ModuleType::Distortion);
            m.p[36] = 20000;
            m.p[37] = 20000;
            m.p[38] = 20000;
            many.modules.push(m);
        }
        let mut p = [0.0f32; EFFECT_PARAMS];
        to_params(&many, &mut p);
        assert_eq!(p[0], 1.0);
        assert_eq!(p[1], 1.0);
        assert_eq!(p[2], 1.0);
    }
}
