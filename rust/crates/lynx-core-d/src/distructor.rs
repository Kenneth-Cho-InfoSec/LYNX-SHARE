//! Distructor module parser (model part of `src/core/DistructorFx.cpp`): state/module
//! parse and serialize, slot blob, impulse table, slot parameters. DSP stays in DSP crates.

use std::collections::BTreeMap;

pub const MAX_MODULES: usize = 4;
pub const MODULE_PARAMS: usize = 49;
pub const EFFECT_PARAMS: usize = 13;

fn i32_at(d: &[u8], o: usize) -> i32 {
    if o + 4 <= d.len() { i32::from_le_bytes(d[o..o + 4].try_into().unwrap()) } else { 0 }
}
fn put_i32(v: &mut Vec<u8>, x: i32) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpulseInfo {
    pub name: &'static str,
    pub file: Option<&'static str>,
    pub level: f32,
}

pub const MODULE_DEFAULTS: [i32; MODULE_PARAMS] = [
    0, 5000, 0, 10000, 0, 0, 500, 5000, 5000, 10000, 500, 5000, 5000, 10000, 2000, 0, 128, 10, 128, 128, 0, 100, 128, 500, 0, 1000, 0, 950,
    2000, 5000, 2000, 5000, 8400, 0, 0, 0, 5000, 10000, 5000, 10000, 0, 0, 0, 108, 2880, 1500, 1995, 0, 0,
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

#[derive(Clone, Debug, PartialEq)]
pub struct ModuleState {
    pub version: i32,
    pub ty: i32,
    pub algorithm: i32,
    pub oversample: i32,
    pub remove_dc: bool,
    pub bypass: bool,
    pub filter_type: i32,
    pub smooth_filter: bool,
    pub impulse: i32,
    pub p: [i32; MODULE_PARAMS],
    pub chorus_mode: i32,
    pub impulse_file: Vec<u8>,
}

impl Default for ModuleState {
    fn default() -> Self {
        Self {
            version: 4,
            ty: 0,
            algorithm: 0,
            oversample: 0,
            remove_dc: true,
            bypass: false,
            filter_type: 0,
            smooth_filter: true,
            impulse: 1,
            p: MODULE_DEFAULTS,
            chorus_mode: 0,
            impulse_file: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    pub modules: Vec<ModuleState>,
    pub clip: bool,
    pub order: [i32; MAX_MODULES],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 5, modules: Vec::new(), clip: true, order: [0, 1, 2, 3] }
    }
}

pub fn default_module(ty: i32) -> ModuleState {
    ModuleState { ty, ..Default::default() }
}

pub fn parse_module(d: &[u8]) -> Option<(ModuleState, usize)> {
    if d.len() < 4 {
        return None;
    }
    let mut m = ModuleState::default();
    m.version = i32_at(d, 0);
    if !(1..=4).contains(&m.version) {
        return None;
    }
    let need = 4 + 12 + 2 + 4 + 1 + 4 + 196 + if m.version > 1 { 4 } else { 0 } + if m.version >= 4 { 4 } else { 0 };
    if d.len() < need {
        return None;
    }
    let mut o = 4usize;
    m.ty = i32_at(d, o).clamp(0, 3);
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
    Some((m, o))
}

pub fn parse(b: &[u8]) -> Option<State> {
    if b.len() < 8 {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(b, 0);
    let n = i32_at(b, 4);
    if !(1..=5).contains(&s.version) || !(0..=MAX_MODULES as i32).contains(&n) {
        return None;
    }
    let mut o = 8usize;
    for _ in 0..n {
        let (m, used) = parse_module(&b[o..])?;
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
        for k in 0..cnt {
            if o + 4 > b.len() {
                break;
            }
            if (0..MAX_MODULES as i32).contains(&k) {
                s.order[k as usize] = i32_at(b, o);
            }
            o += 4;
        }
    }
    Some(s)
}

pub fn serialize(s: &State) -> Vec<u8> {
    let mut v = Vec::new();
    put_i32(&mut v, 5);
    put_i32(&mut v, s.modules.len() as i32);
    for m in &s.modules {
        put_i32(&mut v, 4);
        put_i32(&mut v, m.ty);
        put_i32(&mut v, m.algorithm);
        put_i32(&mut v, m.oversample);
        v.push(if m.remove_dc { 1 } else { 0 });
        v.push(if m.bypass { 1 } else { 0 });
        put_i32(&mut v, m.filter_type);
        v.push(if m.smooth_filter { 1 } else { 0 });
        put_i32(&mut v, m.impulse);
        for x in m.p {
            put_i32(&mut v, x);
        }
        put_i32(&mut v, 0);
        put_i32(&mut v, m.chorus_mode);
    }
    v.push(if s.clip { 1 } else { 0 });
    put_i32(&mut v, 4);
    for x in s.order {
        put_i32(&mut v, x);
    }
    put_i32(&mut v, 0);
    v.push(1);
    v
}

pub fn module_name(m: &ModuleState) -> &'static str {
    ["Distortion", "Filter", "Chorus", "Amp/Cab"][m.ty.clamp(0, 3) as usize]
}

const BLOB_MAGIC: &[u8; 4] = b"LXDT";

pub fn pack_blob(fl_state: &[u8], impulses: &BTreeMap<i32, Vec<u8>>) -> Vec<u8> {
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

pub fn parse_blob(b: &[u8]) -> Option<State> {
    if b.len() < 12 || &b[0..4] != BLOB_MAGIC {
        return parse(b);
    }
    let mut o = 8usize;
    let fl_len = i32_at(b, o) as u32 as usize;
    o += 4;
    if o + fl_len > b.len() {
        return None;
    }
    let mut s = parse(&b[o..o + fl_len])?;
    o += fl_len;
    if o + 4 > b.len() {
        return Some(s);
    }
    let count = i32_at(b, o) as u32;
    o += 4;
    let mut files: BTreeMap<i32, Vec<u8>> = BTreeMap::new();
    for _ in 0..count {
        if o + 8 > b.len() {
            break;
        }
        let idx = i32_at(b, o);
        let len = i32_at(b, o + 4) as u32 as usize;
        o += 8;
        if o + len > b.len() {
            break;
        }
        files.insert(idx, b[o..o + len].to_vec());
        o += len;
    }
    for m in &mut s.modules {
        if m.ty == 3 {
            if let Some(f) = files.get(&m.impulse) {
                m.impulse_file = f.clone();
            }
        }
    }
    Some(s)
}

pub fn impulses_used(s: &State) -> Vec<i32> {
    let mut v: Vec<i32> = Vec::new();
    for m in &s.modules {
        if m.ty == 3 && IMPULSE_TABLE[m.impulse.clamp(0, 58) as usize].file.is_some() && !v.contains(&m.impulse) {
            v.push(m.impulse);
        }
    }
    v
}

pub fn impulse_path(impulse: i32) -> String {
    match IMPULSE_TABLE[impulse.clamp(0, 58) as usize].file {
        Some(f) => format!("Plugins\\Fruity\\Effects\\Distructor\\module\\impulses\\{f}"),
        None => String::new(),
    }
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..EFFECT_PARAMS.min(params.len()) {
        params[k] = 0.0;
    }
    for (m, module) in s.modules.iter().enumerate().take(MAX_MODULES) {
        for j in 0..3 {
            if 3 * m + j < params.len() {
                params[3 * m + j] = (module.p[36 + j] as f64 / 10000.0).clamp(0.0, 1.0) as f32;
            }
        }
    }
    if params.len() > 12 {
        params[12] = if s.clip { 1.0 } else { 0.0 };
    }
}

pub fn param_text(param: usize, v: f32) -> String {
    if param == 12 {
        return if v >= 0.5 { "On".into() } else { "Off".into() };
    }
    if param % 3 == 1 {
        format!("{}%", (v * 100.0).round() as i32)
    } else {
        let g = v * 2.0;
        if g <= 0.0 {
            "-inf dB".into()
        } else {
            format!("{:.1} dB", 20.0 * (g as f64).log10())
        }
    }
}

/// FL parameter k of a module -> slot parameter (FlEffects.cpp): 49m + 36..38 -> 3m + (k%49)-36.
pub fn slot_param_of_fl(k: i32) -> Option<i32> {
    if k < 0 || k >= 4 * MODULE_PARAMS as i32 {
        return None;
    }
    let local = k % MODULE_PARAMS as i32;
    if (36..=38).contains(&local) {
        Some(3 * (k / MODULE_PARAMS as i32) + local - 36)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distructor_roundtrip() {
        let mut s = State::default();
        let mut m1 = default_module(0);
        m1.p[36] = 5000;
        m1.p[37] = 2500;
        m1.algorithm = 3;
        let mut m2 = default_module(3);
        m2.impulse = 5;
        m2.chorus_mode = 2;
        s.modules = vec![m1, m2];
        s.clip = false;
        s.order = [1, 0, 2, 3];
        let bytes = serialize(&s);
        let back = parse(&bytes).unwrap();
        assert_eq!(back.modules.len(), 2);
        assert_eq!(back.modules[0].p[37], 2500);
        assert_eq!(back.modules[0].algorithm, 3);
        assert_eq!(back.modules[1].impulse, 5);
        assert_eq!(back.modules[1].chorus_mode, 2);
        assert!(!back.clip);
        assert_eq!(back.order, [1, 0, 2, 3]);
        assert_eq!(serialize(&back), bytes);
        assert_eq!(module_name(&back.modules[1]), "Amp/Cab");
        assert_eq!(impulses_used(&back), vec![5]);
        assert!(impulse_path(5).ends_with("IMP Cabinet Stereo Wide.wv"));
        assert_eq!(impulse_path(0), "");
        let mut p = [0.0f32; 13];
        to_params(&back, &mut p);
        assert_eq!(p[0], 0.5);
        assert_eq!(p[1], 0.25);
        assert_eq!(p[12], 0.0);
        // blob with impulse file roundtrip
        let mut files = BTreeMap::new();
        files.insert(5, vec![9u8, 8, 7]);
        let blob = pack_blob(&bytes, &files);
        let back2 = parse_blob(&blob).unwrap();
        assert_eq!(back2.modules[1].impulse_file, vec![9, 8, 7]);
        assert_eq!(parse_blob(&bytes), parse(&bytes));
        assert!(parse(&[0u8; 4]).is_none());
        assert_eq!(slot_param_of_fl(49 + 37), Some(4));
        assert_eq!(slot_param_of_fl(10), None);
    }

    #[test]
    fn distructor_module_versions() {
        // version 1 module: no trailing words; parseModule used-size must match
        let mut m = default_module(1);
        m.version = 1;
        let mut s = State { version: 1, modules: vec![m.clone()], clip: true, order: [0, 1, 2, 3] };
        // serialize always writes v4 modules; hand-build v1 bytes
        let mut bytes = Vec::new();
        put_i32(&mut bytes, 1);
        put_i32(&mut bytes, 1);
        put_i32(&mut bytes, 1);
        put_i32(&mut bytes, 1);
        put_i32(&mut bytes, 2);
        put_i32(&mut bytes, 0);
        bytes.push(1);
        bytes.push(0);
        put_i32(&mut bytes, 7);
        bytes.push(1);
        put_i32(&mut bytes, 9);
        for x in m.p {
            put_i32(&mut bytes, x);
        }
        bytes.push(1); // clip
        let back = parse(&bytes).unwrap();
        assert_eq!(back.version, 1);
        assert_eq!(back.modules[0].ty, 1);
        assert_eq!(back.modules[0].filter_type, 7);
        s.modules[0].version = 1;
        let _ = s;
    }

    // Derived from DistructorFx.cpp parse / parseModule: version and count ranges, truncation,
    // and the field clamps.
    #[test]
    fn distructor_edges_clamp_and_reject() {
        let s = State { version: 5, modules: vec![default_module(0)], clip: true, order: [0, 1, 2, 3] };
        let bytes = serialize(&s);
        assert_eq!(parse(&bytes).unwrap().modules.len(), 1);

        for version in [0i32, 6] {
            let mut v = bytes.clone();
            v[0..4].copy_from_slice(&version.to_le_bytes());
            assert!(parse(&v).is_none());
        }
        for n in [-1, MAX_MODULES as i32 + 1] {
            let mut v = bytes.clone();
            v[4..8].copy_from_slice(&n.to_le_bytes());
            assert!(parse(&v).is_none());
        }
        assert!(parse(&bytes[..8 + 20]).is_none()); // module cut before its parameters
        let mut mv = bytes.clone();
        mv[8..12].copy_from_slice(&0i32.to_le_bytes()); // module version
        assert!(parse(&mv).is_none());

        let mut v = bytes.clone();
        for (at, value) in [(12usize, 99i32), (16, 99), (20, 99), (26, 99), (31, 99)] {
            v[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let m = parse(&v).unwrap().modules[0].clone();
        assert_eq!((m.ty, m.algorithm, m.oversample), (3, 17, 4));
        assert_eq!((m.filter_type, m.impulse), (21, 58));

        let mut blob = b"LXDT".to_vec();
        blob.extend_from_slice(&1i32.to_le_bytes());
        blob.extend_from_slice(&999i32.to_le_bytes()); // more FL state than follows
        assert!(parse_blob(&blob).is_none());
    }
}
