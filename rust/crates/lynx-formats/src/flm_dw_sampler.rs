//! Port of the pure-logic part of src/core/FlmDwSampler.{h,cpp}: FL Studio Mobile's "DW Sampler" module state.
//!
//! Clean-room: written from the behaviour described in docs/analise/FLM_FORMAT.md §7.5. Ported here: the module's
//! parameter names and defaults, its saved state (`parseCustom`: the "10WD" CSTM container with ZONE / PATh / PATH /
//! MIDI chunks) and DirectWave program zones (`parseProgram`), plus the value laws the engine uses.
//!
//! Boundary: `isChannel` / `value` / `channelParams` / `sampleZone` / `makeInstrument` need `ChannelDef`,
//! `SampleZone`, `SampleData` and `Instrument` from `core/Song.h` and `core/Instruments.h`, which live outside this
//! crate; they are not part of this port.

pub const PARAM_COUNT: usize = 34;

pub const DEFAULTS: [f32; PARAM_COUNT] = [
    1.0, 0.0, 0.1, 0.5, 0.5, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.5, 0.0, 1.0,
    1.0, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0,
];

/// FLM's own names ("Attack", "Filter Env. Amount"...).
pub fn param_name(k: i32) -> &'static str {
    const NAMES: [&str; PARAM_COUNT] = [
        "Enable", "Attack", "Release", "Pitch", "Fine Tune", "Decay", "Sustain", "Slide", "Reverse", "Loop", "Legato",
        "Mono", "Cutoff", "Resonance", "Kbd. Track", "Vel. Track", "Filter type", "Filter Attack", "Filter Decay",
        "Filter Sustain", "Filter Release", "Filter Env. Amount", "Pitch Attack", "Pitch Decay", "Pitch Sustain",
        "Pitch Release", "Pitch Env. Amount", "LFO Shape", "LFO Rate", "LFO Mode", "LFO Sync Rate", "LFO Amount",
        "LFO Destination", "LFO Attack",
    ];
    if k >= 0 && k < PARAM_COUNT as i32 {
        NAMES[k as usize]
    } else {
        ""
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ZoneRecord {
    /// "@R@" (the app's resources), "@L@" (the user's library) or empty
    pub root: String,
    /// relative, '/' separated (or a full path as a program saved it)
    pub path: String,
    pub root_key: i32,
    pub key_low: i32,
    pub key_high: i32,
    pub vel_low: i32,
    pub vel_high: i32,
    pub gain: f32,
    pub pan: f32,
    /// FLM loops only from mode 2 (DirectWave's forward loop)
    pub loop_mode: i32,
    /// frames, end exclusive
    pub loop_start: i64,
    pub loop_end: i64,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for ZoneRecord {
    fn default() -> Self {
        ZoneRecord {
            root: String::new(),
            path: String::new(),
            root_key: 48,
            key_low: 0,
            key_high: 128,
            vel_low: 0,
            vel_high: 127,
            gain: 1.0,
            pan: 0.0,
            loop_mode: 0,
            loop_start: 0,
            loop_end: 0,
            attack: 0.0,
            decay: 1.0,
            sustain: 1.0,
            release: 0.1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    pub zones: Vec<ZoneRecord>,
    /// a PATh / PATH chunk: the zones come from that preset file
    pub has_path: bool,
    pub path_root: String,
    pub path: String,
    /// PATh (not PATH): Attack and Release follow the path and replace parameters 1 and 2
    pub path_floats: bool,
    pub path_attack: f32,
    pub path_release: f32,
    /// MIDI chunk byte 0 (semitones of a full bend)
    pub pb_range: i32,
    /// MIDI chunk byte 1: an Attack of 0 still takes 1 ms
    pub smooth_attack: bool,
}

impl Default for Custom {
    fn default() -> Self {
        Custom {
            zones: Vec::new(),
            has_path: false,
            path_root: String::new(),
            path: String::new(),
            path_floats: false,
            path_attack: 0.0,
            path_release: 0.1,
            pb_range: 4,
            smooth_attack: true,
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u32(&self, p: usize) -> u32 {
        let mut v = 0u32;
        for k in 0..4 {
            v |= (self.b[p + k] as u32) << (8 * k);
        }
        v
    }
    fn u64(&self, p: usize) -> u64 {
        self.u32(p) as u64 | ((self.u32(p + 4) as u64) << 32)
    }
    fn f32(&self, p: usize) -> f32 {
        f32::from_bits(self.u32(p))
    }
}

/// A saved path: the root marker, a NUL, the relative path up to the next NUL (later bytes are stale text, ignored).
fn split_path(p: &[u8], root: &mut String, path: &mut String) {
    let mut text = p.to_vec();
    root.clear();
    path.clear();
    if text.len() >= 4 && text[0] == b'@' && text[2] == b'@' && text[3] == 0 {
        *root = String::from_utf8_lossy(&text[..3]).into_owned();
        text.drain(..4);
    }
    if let Some(zero) = text.iter().position(|&b| b == 0) {
        text.truncate(zero);
    }
    for b in text.iter_mut() {
        if *b == b'\\' {
            *b = b'/';
        }
    }
    *path = String::from_utf8_lossy(&text).into_owned();
}

/// The module's saved state (CSTM "10WD"); `None` when it is not a "10WD" container.
pub fn parse_custom(bytes: &[u8]) -> Option<Custom> {
    if bytes.len() < 4 || &bytes[..4] != b"10WD" {
        return None;
    }
    let mut out = Custom::default();
    let r = Reader { b: bytes };
    let mut at = 4usize;
    while at + 8 <= bytes.len() {
        let tag = &bytes[at..at + 4];
        let size = r.u32(at + 4) as usize;
        let body = at + 8;
        if body + size > bytes.len() {
            break;
        }
        if tag == b"ZONE" && size >= 1065 && !out.has_path {
            let mut z = ZoneRecord::default();
            split_path(&bytes[body..body + 1024], &mut z.root, &mut z.path);
            let t = body + 1024;
            z.root_key = bytes[t] as i32;
            z.key_low = bytes[t + 1] as i32;
            z.key_high = bytes[t + 2] as i32;
            z.vel_low = bytes[t + 3] as i32;
            z.vel_high = bytes[t + 4] as i32;
            z.gain = r.f32(t + 5);
            z.pan = r.f32(t + 9);
            z.loop_mode = r.u32(t + 13) as i32;
            z.loop_start = r.u32(t + 17) as i32 as i64;
            z.loop_end = r.u32(t + 21) as i32 as i64;
            z.attack = r.f32(t + 25);
            z.decay = r.f32(t + 29);
            z.sustain = r.f32(t + 33);
            z.release = r.f32(t + 37);
            out.zones.push(z);
        } else if (tag == b"PATh" || tag == b"PATH") && size >= 4 && out.zones.is_empty() && !out.has_path {
            let n = r.u32(body) as usize;
            if 4 + n <= size {
                out.has_path = true;
                split_path(&bytes[body + 4..body + 4 + n], &mut out.path_root, &mut out.path);
                if tag[3] == b'h' && 4 + n + 8 <= size {
                    out.path_floats = true;
                    out.path_attack = r.f32(body + 4 + n);
                    out.path_release = r.f32(body + 8 + n);
                }
            }
        } else if tag == b"MIDI" && size >= 2 {
            out.pb_range = bytes[body] as i32;
            out.smooth_attack = bytes[body + 1] != 0;
        }
        at = body + size;
    }
    Some(out)
}

/// The zones of a DirectWave program file ("DwPr", version > 35): empty when it is not one FLM reads.
pub fn parse_program(bytes: &[u8]) -> Vec<ZoneRecord> {
    let mut out = Vec::new();
    if bytes.len() < 8 || &bytes[..4] != b"DwPr" {
        return out;
    }
    let r = Reader { b: bytes };
    if r.u32(4) <= 35 {
        return out;
    }
    // entries: u32 id, u64 size, body
    let mut p = 8usize;
    while p + 12 <= bytes.len() {
        let id = r.u32(p);
        let size = r.u64(p + 4) as usize;
        if size > bytes.len() - p - 12 {
            break;
        }
        if id == 1 {
            let end = p + 12 + size;
            let mut q = p + 12;
            while q + 12 <= end {
                let sub = r.u32(q);
                let m = r.u64(q + 4) as usize;
                if m > end - q - 12 {
                    break;
                }
                if sub == 2 {
                    break; // the program's end
                }
                if sub == 3 {
                    let mut z = ZoneRecord { key_high: 127, ..Default::default() };
                    let mut ok = true;
                    let s_end = q + 12 + m;
                    let mut s = q + 12;
                    while s + 12 <= s_end {
                        let k = r.u32(s);
                        let len = r.u64(s + 4) as usize;
                        if len > s_end - s - 12 {
                            break;
                        }
                        let body = s + 12;
                        if k == 500 && len >= 17 {
                            z.root_key = bytes[body] as i32;
                            z.key_low = bytes[body + 1] as i32;
                            z.key_high = bytes[body + 2] as i32;
                            z.vel_low = bytes[body + 3] as i32;
                            z.vel_high = bytes[body + 4] as i32;
                            z.gain = r.f32(body + 9);
                            z.pan = r.f32(body + 13);
                        } else if k == 502 {
                            split_path(&bytes[body..body + len], &mut z.root, &mut z.path);
                        } else if k == 503 && len >= 32 {
                            let channels = r.u32(body + 8);
                            ok = channels == 1 || channels == 2;
                            z.loop_mode = r.u32(body + 20) as i32;
                            z.loop_start = r.u32(body + 24) as i64;
                            z.loop_end = r.u32(body + 28) as i64;
                        } else if k == 509 && len >= 16 {
                            z.attack = r.f32(body);
                            z.decay = r.f32(body + 4);
                            z.sustain = r.f32(body + 8);
                            z.release = r.f32(body + 12);
                        }
                        s += 12 + len;
                    }
                    if ok && !z.path.is_empty() {
                        out.push(z);
                    }
                }
                q += 12 + m;
            }
            break;
        }
        p += 12 + size;
    }
    out
}

// ------------------------------------------------------------------------------------------------- laws

/// Attack / Decay / Release: 10·v⁴ + 0.001
pub fn envelope_seconds(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    10.0 * x * x * x * x + 0.001
}

/// Filter / pitch envelopes, LFO fade: per sample, 1 below 0.001.
pub fn one_pole_rate(v: f32, k: f64) -> f64 {
    if v < 0.001 {
        return 1.0;
    }
    let a = 0.95f32 * v + 0.05;
    0.0002 / ((a * a * a * a) as f64 * k)
}

/// `int(48v − 24)`, in float32.
pub fn pitch_semitones(v: f32) -> i32 {
    (v * 48.0 - 24.0) as i32
}

/// `int(3v)`, in float32: 0 off, 1 ladder low-pass, 2 band-pass, 3 high-pass.
pub fn filter_kind(v: f32) -> i32 {
    ((v * 3.0) as i32).clamp(0, 3)
}

/// `2^(10.4·c + 4 + ...)` capped at 22 kHz.
pub fn cutoff_hz(cutoff: f32, key_term: f64, env_term: f64) -> f64 {
    (key_term + 10.4 * cutoff.clamp(0.0, 1.0) as f64 + 4.0 + env_term).exp2().min(22000.0)
}

/// Free rate.
pub fn lfo_hz(v: f32) -> f64 {
    let x = 1.0 - v.clamp(0.0, 1.0) as f64;
    1.0 / (x * x * x * 30.0 + 1.0 / 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- the byte writers of tests/FlmImport190deTests.inc
    #[derive(Clone, Default)]
    struct Bytes(Vec<u8>);

    impl Bytes {
        fn u8(&mut self, v: u8) {
            self.0.push(v);
        }
        fn u32(&mut self, v: u32) {
            for k in 0..4 {
                self.u8((v >> (8 * k)) as u8);
            }
        }
        fn f32(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
        fn put(&mut self, b: &[u8]) {
            self.0.extend_from_slice(b);
        }
        fn tag(&mut self, t: &[u8; 4]) {
            self.put(t);
        }
    }

    fn chunk(tag: &[u8; 4], body: Bytes) -> Bytes {
        let mut b = Bytes::default();
        b.tag(tag);
        b.u32(body.0.len() as u32);
        b.put(&body.0);
        b
    }

    fn zone_of(
        path: &str,
        root: u8,
        lo: u8,
        hi: u8,
        vlo: u8,
        vhi: u8,
        gain: f32,
        loop_mode: u32,
        ls: u32,
        le: u32,
        decay: f32,
        stale: &str,
    ) -> Bytes {
        let mut text = vec![0u8; 1024];
        let p = [b"@R@\0".as_slice(), path.as_bytes()].concat();
        text[..p.len()].copy_from_slice(&p);
        if !stale.is_empty() {
            text[p.len() + 1..p.len() + 1 + stale.len()].copy_from_slice(stale.as_bytes());
        }
        let mut b = Bytes(text);
        b.u8(root);
        b.u8(lo);
        b.u8(hi);
        b.u8(vlo);
        b.u8(vhi);
        b.f32(gain);
        b.f32(0.5);
        b.u32(loop_mode);
        b.u32(ls);
        b.u32(le);
        b.f32(0.0);
        b.f32(decay);
        b.f32(1.0);
        b.f32(0.25);
        chunk(b"ZONE", b)
    }

    fn dw_custom(parts: &[Bytes]) -> Bytes {
        let mut b = Bytes::default();
        b.tag(b"10WD");
        for p in parts {
            b.put(&p.0);
        }
        b
    }

    fn midi_chunk(range: u8, smooth: u8) -> Bytes {
        let mut b = Bytes::default();
        b.u8(range);
        b.u8(smooth);
        chunk(b"MIDI", b)
    }

    /// Two zones: one with stale text after its path, one with FLM's old integer 63 as its gain; MIDI (range 2, no smoothing).
    fn two_zones() -> Bytes {
        let mut old = zone_of("DirectWave Samples/Bass/b.wav", 60, 0, 127, 64, 127, 1.0, 0, 0, 0, 1.0, "");
        old.0[8 + 1024 + 5..8 + 1024 + 9].copy_from_slice(&63u32.to_le_bytes());
        dw_custom(&[
            zone_of("DirectWave Samples/Bass/a.wav", 48, 0, 127, 0, 63, 0.5, 2, 100, 900, 0.0, "ss a.wav"),
            old,
            midi_chunk(2, 0),
        ])
    }

    /// A PATh: the preset file and the two values that replace Attack / Release.
    fn path_custom() -> Bytes {
        let mut path = Bytes::default();
        let where_ = [b"@R@\0".as_slice(), b"DirectWave Samples\\Guitar\\Picked Bass.dwp"].concat();
        path.u32(where_.len() as u32);
        path.put(&where_);
        path.f32(0.2);
        path.f32(0.3);
        dw_custom(&[chunk(b"PATh", path)])
    }

    /// A DirectWave program as FLM reads it (entries id, u64 size, body; a zone = 500 / 502 / 503 / 509), twice the same zone.
    fn program(version: u32) -> Bytes {
        fn entry(id: u32, body: &Bytes) -> Bytes {
            let mut b = Bytes::default();
            b.u32(id);
            b.u32(body.0.len() as u32);
            b.u32(0);
            b.put(&body.0);
            b
        }
        let mut k500 = Bytes(vec![57, 0, 59, 0, 127, 0, 0, 0, 0]);
        k500.f32(0.675);
        k500.f32(0.5);
        k500.u32(0);
        k500.u32(512);
        let k502 = Bytes(b"%ILSharedData%\\DirectWave\\Nylon Guitar\\Nylon Guitar a3.wav".to_vec());
        let mut k503 = Bytes::default();
        k503.u32(130802);
        k503.u32(0);
        k503.u32(1);
        k503.u32(16);
        k503.f32(44100.0);
        k503.u32(2);
        k503.u32(129189);
        k503.u32(130802);
        k503.u32(0);
        let mut k509 = Bytes::default();
        for v in [0.0f32, 0.5, 1.0, 0.25] {
            k509.f32(v);
        }
        let mut zone = Bytes::default();
        for e in [entry(500, &k500), entry(502, &k502), entry(503, &k503), entry(509, &k509)] {
            zone.put(&e.0);
        }
        let mut inner = Bytes::default();
        inner.put(&entry(3, &zone).0);
        inner.put(&entry(3, &zone).0);
        inner.put(&entry(2, &Bytes::default()).0);
        let prog = entry(1, &inner);
        let mut dwp = Bytes::default();
        dwp.tag(b"DwPr");
        dwp.u32(version);
        dwp.put(&prog.0);
        dwp
    }

    // flm190de_dw_sampler_state_and_laws
    #[test]
    fn dw_sampler_state_and_laws() {
        let cstm = two_zones();
        let c = parse_custom(&cstm.0).expect("10WD parses");
        assert_eq!(c.zones.len(), 2);
        assert_eq!(c.pb_range, 2);
        assert!(!c.smooth_attack);
        assert!(!c.has_path);
        let a = &c.zones[0];
        assert_eq!(a.root, "@R@");
        assert_eq!(a.path, "DirectWave Samples/Bass/a.wav");
        assert_eq!(a.root_key, 48);
        assert_eq!(a.vel_high, 63);
        assert_eq!(a.gain, 0.5);
        assert_eq!(a.loop_mode, 2);
        assert_eq!(a.loop_start, 100);
        assert_eq!(a.loop_end, 900);
        assert_eq!(a.decay, 0.0);
        assert_eq!(a.release, 0.25);
        assert!(c.zones[1].gain < 0.0001); // (63 as an integer: FLM plays it at gain 1)
        assert_eq!(c.zones[1].vel_low, 64);
        assert!(parse_custom(&cstm.0[4..]).is_none());

        let pc = path_custom();
        let p = parse_custom(&pc.0).expect("PATh parses");
        assert!(p.has_path);
        assert_eq!(p.path_root, "@R@");
        assert_eq!(p.path, "DirectWave Samples/Guitar/Picked Bass.dwp");
        assert!(p.path_floats);
        assert_eq!(p.path_attack, 0.2);
        assert_eq!(p.path_release, 0.3);
        assert_eq!(p.pb_range, 4);
        assert!(p.smooth_attack);

        let dwp = program(37);
        let zones = parse_program(&dwp.0);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].root_key, 57);
        assert_eq!(zones[0].key_high, 59);
        assert_eq!(zones[0].gain, 0.675);
        assert_eq!(zones[0].loop_mode, 2);
        assert_eq!(zones[0].loop_start, 129189);
        assert_eq!(zones[0].loop_end, 130802);
        assert_eq!(zones[0].path, "%ILSharedData%/DirectWave/Nylon Guitar/Nylon Guitar a3.wav");
        assert_eq!(zones[0].release, 0.25);
        assert!(parse_program(&program(35).0).is_empty()); // (not read)

        // the laws (FLM_FORMAT §7.5's test vectors)
        assert!((envelope_seconds(0.25) - 0.0400625).abs() < 1e-9);
        assert!((envelope_seconds(0.0) - 0.001).abs() < 1e-12);
        assert!((envelope_seconds(1.0) - 10.001).abs() < 1e-9);
        assert!((one_pole_rate(0.25, 50.0) - 5.85475e-4).abs() < 1e-8);
        assert!((one_pole_rate(1.0, 50.0) - 4.0e-6).abs() < 1e-10);
        assert_eq!(one_pole_rate(0.0005, 50.0), 1.0);
        assert_eq!(pitch_semitones(0.5), 0);
        assert_eq!(pitch_semitones(0.759039), 12);
        assert_eq!(pitch_semitones(0.09699), -19);
        let third = f32::from_bits(0x3EAA_AAAB);
        assert_eq!(filter_kind(third), 1);
        assert_eq!(filter_kind(0.333), 0);
        assert_eq!(filter_kind(1.0), 3);
        assert!((cutoff_hz(0.0, 0.0, 0.0) - 16.0).abs() < 1e-6);
        assert!((cutoff_hz(0.375, 0.0, 0.0) - 238.86).abs() < 0.01);
        assert!((cutoff_hz(1.0, 0.0, 0.0) - 21618.8).abs() < 0.1);
        assert_eq!(cutoff_hz(1.0, 1.0, 0.0), 22000.0);
        assert!((lfo_hz(0.0) - 0.033296).abs() < 1e-5);
        assert!((lfo_hz(0.47) - 0.22224).abs() < 1e-4);
        assert!((lfo_hz(1.0) - 30.0).abs() < 1e-9);
    }

    // --------------------------------------------------------------------------------------------- hardening

    #[test]
    fn every_truncation_is_read_without_panicking() {
        let custom = two_zones();
        for n in 0..=custom.0.len() {
            let _ = parse_custom(&custom.0[..n]);
        }
        let path = path_custom();
        for n in 0..=path.0.len() {
            let _ = parse_custom(&path.0[..n]);
        }
        let dwp = program(37);
        for n in 0..=dwp.0.len() {
            let _ = parse_program(&dwp.0[..n]);
        }
    }

    #[test]
    fn custom_skips_unknown_and_bad_chunks_and_keeps_reading() {
        // an unknown chunk is skipped; the MIDI chunk after it is still read
        let mut unknown = Bytes::default();
        unknown.tag(b"NOPE");
        unknown.u32(3);
        unknown.put(b"xyz");
        let c = parse_custom(&dw_custom(&[unknown, midi_chunk(7, 1)]).0).expect("10WD parses");
        assert_eq!(c.pb_range, 7);
        assert!(c.smooth_attack);
        assert!(c.zones.is_empty());

        // a size past the end stops the walk
        let mut huge = Bytes::default();
        huge.tag(b"ZONE");
        huge.u32(u32::MAX);
        let c = parse_custom(&dw_custom(&[huge, midi_chunk(7, 0)]).0).expect("10WD parses");
        assert_eq!(c.pb_range, 4); // the MIDI chunk after it is not reached
        assert!(c.smooth_attack);

        // a ZONE below the minimum size is ignored, not read
        let mut small = Bytes::default();
        small.tag(b"ZONE");
        small.u32(1064);
        small.put(&vec![0u8; 1064]);
        let c = parse_custom(&dw_custom(&[small]).0).expect("10WD parses");
        assert!(c.zones.is_empty());

        // a MIDI chunk too short for its two bytes is ignored
        let mut short_midi = Bytes::default();
        short_midi.tag(b"MIDI");
        short_midi.u32(1);
        short_midi.u8(9);
        let c = parse_custom(&dw_custom(&[short_midi]).0).expect("10WD parses");
        assert_eq!(c.pb_range, 4);
        assert!(c.smooth_attack);

        // a PATh whose string length does not fit its chunk is ignored
        let mut bad_path = Bytes::default();
        bad_path.u32(100);
        bad_path.put(b"only four");
        let c = parse_custom(&dw_custom(&[chunk(b"PATh", bad_path)]).0).expect("10WD parses");
        assert!(!c.has_path);
        assert!(c.path.is_empty());

        // header only: all defaults
        let c = parse_custom(b"10WD").expect("10WD parses");
        assert!(c.zones.is_empty());
        assert_eq!(c.pb_range, 4);
    }

    #[test]
    fn custom_decodes_non_ascii_and_invalid_utf8_paths() {
        let z = zone_of("Samples/é/曲.wav", 48, 0, 127, 0, 127, 1.0, 0, 0, 0, 1.0, "");
        let c = parse_custom(&dw_custom(&[z]).0).expect("10WD parses");
        assert_eq!(c.zones[0].path, "Samples/é/曲.wav");

        // an invalid byte becomes the replacement character instead of failing
        let mut bad = zone_of("ab.wav", 48, 0, 127, 0, 127, 1.0, 0, 0, 0, 1.0, "");
        bad.0[8 + 4] = 0xFF; // first path byte, after "@R@\0"
        let c = parse_custom(&dw_custom(&[bad]).0).expect("10WD parses");
        assert_eq!(c.zones[0].path, "\u{FFFD}b.wav");
    }

    #[test]
    fn program_handles_empty_truncated_and_non_ascii_content() {
        fn entry(id: u32, body: &Bytes) -> Bytes {
            let mut b = Bytes::default();
            b.u32(id);
            b.u32(body.0.len() as u32);
            b.u32(0);
            b.put(&body.0);
            b
        }
        fn dwp(version: u32, content: &Bytes) -> Bytes {
            let mut b = Bytes::default();
            b.tag(b"DwPr");
            b.u32(version);
            b.put(&content.0);
            b
        }

        // an empty program has no zones
        let empty = entry(1, &Bytes::default());
        assert!(parse_program(&dwp(36, &empty).0).is_empty());

        // an entry whose size runs past the end is dropped
        let mut bad = Bytes::default();
        bad.u32(1);
        bad.u32(u32::MAX);
        bad.u32(0);
        assert!(parse_program(&dwp(36, &bad).0).is_empty());

        // duplicate zones are kept (the C++ pushes every zone entry)
        let zones = parse_program(&program(37).0);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0], zones[1]);

        // invalid UTF-8 in a program path is replaced, and the zone is still kept
        let mut dwp = program(37);
        let at = dwp.0.windows(14).position(|w| w == b"%ILSharedData%").expect("path in the fixture");
        dwp.0[at] = 0xFF;
        let zones = parse_program(&dwp.0);
        assert_eq!(zones.len(), 2);
        assert!(zones[0].path.starts_with('\u{FFFD}'));
    }
}
