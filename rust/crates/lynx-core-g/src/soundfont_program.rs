//! SoundFont 2 / 3 presets (.sf2 / .sf3) as neutral sampler zones. Port of `core/SoundFontProgram.{h,cpp}`
//! on top of a merge of preset + instrument generators (global zones included) — the merge the C++ gets from
//! TinySoundFont, reimplemented here from the SF2 generator table (additive generators, range intersection,
//! envelope timecents→seconds). SF3 sample streams are decoded with `lynx-codecs`' Ogg Vorbis decoder.
//! Malformed input never panics.

use std::collections::BTreeMap;

use crate::samplerimport::{wav_file, Access, Program, Report, Zone};

const MAX_FILE: usize = 1 << 30;

pub fn seconds_of_timecents(tc: f64) -> f64 { 2f64.powf(tc / 1200.0) }
pub fn hertz_of_cents(cents: f64) -> f64 { 8.176 * 2f64.powf(cents / 1200.0) }
pub fn resonance_value(centibels: f64) -> f64 {
    let l = 10f64.powf(centibels.clamp(0.0, 960.0) / 10.0 / 40.0);
    let q = (((l * l) + ((l * l * l * l - l * l).max(0.0)).sqrt()) / 2.0).sqrt();
    (1.01 - 0.70710677 / q.max(0.70710677)).clamp(0.0, 1.0)
}

fn read_all(path: &str, a: &dyn Access) -> Vec<u8> {
    if a.size(path) > MAX_FILE as u64 { return Vec::new(); }
    a.read(path, MAX_FILE)
}
fn label(bank: i32, program: i32, name: &str) -> String { format!("{:03}:{:03} {}", bank.clamp(0, 999), program.clamp(0, 999), name) }

// ------------------------------------------------------------------------------------------------ RIFF location
#[derive(Default, Clone)]
struct Chunks {
    inam: Option<(usize, usize)>, smpl: Option<(usize, usize)>,
    phdr: Option<(usize, usize)>, pbag: Option<(usize, usize)>, pmod: Option<(usize, usize)>, pgen: Option<(usize, usize)>,
    inst: Option<(usize, usize)>, ibag: Option<(usize, usize)>, imod: Option<(usize, usize)>, igen: Option<(usize, usize)>, shdr: Option<(usize, usize)>,
    ok: bool, error: String,
}
fn find_chunks(d: &[u8]) -> Chunks {
    let mut c = Chunks::default();
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"sfbk" {
        c.error = "not a SoundFont (no RIFF sfbk header)".into();
        return c;
    }
    let riff_end = (8 + u32le(d, 4) as usize).min(d.len());
    let mut pos = 12usize;
    while pos + 8 <= riff_end {
        let id = &d[pos..pos + 4];
        let len = u32le(d, pos + 4) as usize;
        let body = pos + 8;
        if id == b"LIST" && len >= 4 && body + 4 <= d.len() {
            let list_end = (body + len).min(d.len());
            let typ = &d[body..body + 4];
            let mut p = body + 4;
            while p + 8 <= list_end {
                let sid = &d[p..p + 4];
                let slen = u32le(d, p + 4) as usize;
                let sbody = p + 8;
                let avail = if sbody <= list_end { slen.min(list_end - sbody) } else { 0 };
                let span = Some((sbody, avail));
                if typ == b"INFO" {
                    if sid == b"INAM" { c.inam = span; }
                } else if typ == b"sdta" {
                    if sid == b"smpl" { c.smpl = span; }
                } else if typ == b"pdta" {
                    let slot = match sid {
                        b"phdr" => Some(&mut c.phdr), b"pbag" => Some(&mut c.pbag), b"pmod" => Some(&mut c.pmod),
                        b"pgen" => Some(&mut c.pgen), b"inst" => Some(&mut c.inst), b"ibag" => Some(&mut c.ibag),
                        b"imod" => Some(&mut c.imod), b"igen" => Some(&mut c.igen), b"shdr" => Some(&mut c.shdr),
                        _ => None,
                    };
                    if let Some(s) = slot { *s = span; }
                }
                if slen > list_end.saturating_sub(sbody.min(list_end)) { break; }
                p = sbody + slen + (slen & 1);
            }
        }
        if len > riff_end.saturating_sub(body.min(riff_end)) { break; }
        pos = body + len + (len & 1);
    }
    let rec = |s: &Option<(usize, usize)>, r: usize| -> usize {
        match s { Some((_, n)) if n % r == 0 => n / r, _ => 0 }
    };
    if rec(&c.phdr, 38) < 2 || rec(&c.pbag, 4) < 1 || rec(&c.pgen, 4) < 1 || rec(&c.inst, 22) < 2
        || rec(&c.ibag, 4) < 1 || rec(&c.igen, 4) < 1 || rec(&c.shdr, 46) < 2 {
        c.error = "incomplete SoundFont (preset data missing)".into();
        return c;
    }
    match c.smpl { Some((_, n)) if n >= 2 => {}, _ => { c.error = "SoundFont without sample data".into(); return c; } }
    // hydra index validation (monotonic, in range), as the C++ locate()
    let check = |d: &[u8], span: &(usize, usize), rec_sz: usize, at: usize, children: usize| -> bool {
        let (off, size) = *span;
        let mut last = 0usize;
        for i in 0..size / rec_sz {
            let idx = u16le(d, off + i * rec_sz + at) as usize;
            if idx < last || idx > children { return false; }
            last = idx;
        }
        true
    };
    let (pong, ibag_n, pgen_n) = (rec(&c.pbag, 4), rec(&c.ibag, 4), rec(&c.pgen, 4));
    let (igen_n,) = (rec(&c.igen, 4),);
    let _ = pong;
    if !check(d, &c.phdr.unwrap(), 38, 24, pong.saturating_sub(1))
        || !check(d, &c.pbag.unwrap(), 4, 0, pgen_n)
        || !check(d, &c.inst.unwrap(), 22, 20, ibag_n.saturating_sub(1))
        || !check(d, &c.ibag.unwrap(), 4, 0, igen_n) {
        c.error = "damaged SoundFont (preset data out of range)".into();
        return c;
    }
    c.ok = true;
    c
}
fn u16le(d: &[u8], o: usize) -> u16 { if o + 2 <= d.len() { u16::from_le_bytes([d[o], d[o + 1]]) } else { 0 } }
fn u32le(d: &[u8], o: usize) -> u32 { if o + 4 <= d.len() { u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) } else { 0 } }
fn clean20(d: &[u8], o: usize) -> String {
    let mut s = String::new();
    for i in 0..20 {
        let c = if o + i < d.len() { d[o + i] } else { 0 };
        if c == 0 { break; }
        s.push(if (32..127).contains(&c) { c as char } else { '?' });
    }
    while s.ends_with(' ') { s.pop(); }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetInfo { pub name: String, pub bank: i32, pub program: i32 }

pub fn scan_font(bytes: &[u8]) -> (bool, Vec<PresetInfo>) {
    let c = find_chunks(bytes);
    if !c.ok { return (false, Vec::new()); }
    let (off, size) = c.phdr.unwrap();
    let n = size / 38;
    let mut out = Vec::new();
    for i in 0..n.saturating_sub(1) {
        let r = off + i * 38;
        out.push(PresetInfo { name: clean20(bytes, r), bank: u16le(bytes, r + 22) as i32, program: u16le(bytes, r + 20) as i32 });
    }
    (true, out)
}

/// One preset of a generated test font (`sf::TestPreset`, `core/SoundFont.h`).
#[derive(Clone, Debug)]
pub struct TestPreset {
    pub name: String,
    pub bank: i32,
    pub program: i32,
    pub exclusive_class: i32,
    pub loop_: bool,
}

impl Default for TestPreset {
    fn default() -> Self {
        Self { name: String::new(), bank: 0, program: 0, exclusive_class: 0, loop_: true }
    }
}

/// Writes a tiny valid SF2 into bytes: one preset per entry (name, bank, program), each with
/// `layers` velocity layers over two key zones, sampled from generated sines; `loop` adds loop
/// points. Port of `sf::makeTestFont` (`core/SoundFontLoad.cpp`), for tests and the editor's demo.
pub fn make_test_font(presets: &[TestPreset], layers: i32, sample_rate: i32) -> Vec<u8> {
    struct Writer { b: Vec<u8> }
    impl Writer {
        fn new() -> Self { Self { b: Vec::new() } }
        fn w16(&mut self, v: u32) { self.b.push(v as u8); self.b.push((v >> 8) as u8); }
        fn w32(&mut self, v: u32) { self.w16(v & 0xffff); self.w16(v >> 16); }
        fn id(&mut self, s: &[u8; 4]) { self.b.extend_from_slice(s); }
        fn name20(&mut self, s: &str) {
            let mut n = [0u8; 20];
            let src = s.as_bytes();
            n[..src.len().min(19)].copy_from_slice(&src[..src.len().min(19)]);
            self.b.extend_from_slice(&n);
        }
        fn chunk(&mut self, cid: &[u8; 4], body: &[u8]) {
            self.id(cid);
            self.w32(body.len() as u32);
            self.b.extend_from_slice(body);
            if body.len() & 1 == 1 { self.b.push(0); }
        }
    }
    // `std::lrint`: nearest integer, ties to even.
    let lrint = |x: f64| x.round_ties_even() as i64;

    let layers = layers.clamp(1, 4);
    // samples: per preset, per key zone (low / high), per layer: 0.25 s of a sine whose amplitude
    // encodes the layer, with a loop over whole periods
    struct S { start: u32, end: u32, loop_start: u32, loop_end: u32, root: i32 }
    let mut pcm: Vec<i16> = Vec::new();
    let mut shdrs: Vec<S> = Vec::new();
    let mut sample_names: Vec<String> = Vec::new();
    let len = sample_rate / 4;
    for (p, _preset) in presets.iter().enumerate() {
        for zone in 0..2 {
            for layer in 0..layers {
                let root = if zone == 0 { 48 } else { 72 };
                let hz = 440.0 * (2.0f64).powf((root - 69) as f64 / 12.0);
                let amp = (0.2 + 0.6 * (layer + 1) as f64 / layers as f64) / (1.0 + p as f64);
                let start = pcm.len() as u32;
                for i in 0..len {
                    let v = lrint(32767.0 * amp * (2.0 * 3.14159265358979 * hz * i as f64 / sample_rate as f64).sin());
                    pcm.push(v.clamp(i16::MIN as i64, i16::MAX as i64) as i16);
                }
                let end = pcm.len() as u32;
                let period = sample_rate as f64 / hz;
                let periods = ((len as f64 * 0.5) / period).floor();
                let loop_start = start as i64 + lrint(period * 4.0);
                let loop_end = loop_start + lrint(period * periods);
                for _ in 0..46 { pcm.push(0); } // SF2: 46 zero frames after each sample
                shdrs.push(S { start, end, loop_start: loop_start as u32, loop_end: loop_end as u32, root });
                sample_names.push(format!("s{}", shdrs.len()));
            }
        }
    }

    let mut pdta = Writer::new();
    pdta.id(b"pdta");
    // instruments: one per preset; zones = 2 keys x layers velocity
    let (mut phdr, mut pbag, mut pmod, mut pgen, mut inst, mut ibag, mut imod, mut igen, mut shdr) =
        (Writer::new(), Writer::new(), Writer::new(), Writer::new(), Writer::new(), Writer::new(), Writer::new(), Writer::new(), Writer::new());
    let (mut pgen_count, mut igen_count, mut ibag_count) = (0usize, 0usize, 0usize);
    fn gen_op(w: &mut Writer, op: u32, amount: i32) { w.w16(op); w.w16((amount & 0xffff) as u32); }
    fn range(w: &mut Writer, op: u32, lo: u8, hi: u8) { w.w16(op); w.b.push(lo); w.b.push(hi); }
    for (p, preset) in presets.iter().enumerate() {
        phdr.name20(&preset.name);
        phdr.w16(preset.program as u32);
        phdr.w16(preset.bank as u32);
        phdr.w16(p as u32);
        phdr.w32(0); phdr.w32(0); phdr.w32(0);
        pbag.w16(pgen_count as u32); pbag.w16(0);
        gen_op(&mut pgen, 41, p as i32); pgen_count += 1;
        inst.name20(&format!("i{p}")); inst.w16(ibag_count as u32);
        for zone in 0..2usize {
            for layer in 0..layers as usize {
                ibag.w16(igen_count as u32); ibag.w16(0); ibag_count += 1;
                range(&mut igen, 43, if zone == 0 { 0 } else { 60 }, if zone == 0 { 59 } else { 127 }); igen_count += 1;
                range(&mut igen, 44, (layer * 128 / layers as usize) as u8, ((layer + 1) * 128 / layers as usize - 1) as u8); igen_count += 1;
                gen_op(&mut igen, 34, -7973); igen_count += 1; // attack 10 ms
                gen_op(&mut igen, 38, -3986); igen_count += 1; // release 100 ms
                if preset.exclusive_class != 0 {
                    gen_op(&mut igen, 57, preset.exclusive_class); igen_count += 1;
                }
                gen_op(&mut igen, 54, if preset.loop_ { 1 } else { 0 }); igen_count += 1;
                gen_op(&mut igen, 53, (p * 2 * layers as usize + zone * layers as usize + layer) as i32); igen_count += 1;
            }
        }
    }
    phdr.name20("EOP"); phdr.w16(0); phdr.w16(0); phdr.w16(presets.len() as u32); phdr.w32(0); phdr.w32(0); phdr.w32(0);
    pbag.w16(pgen_count as u32); pbag.w16(0);
    pmod.b = vec![0; 10];
    gen_op(&mut pgen, 0, 0);
    inst.name20("EOI"); inst.w16(ibag_count as u32);
    ibag.w16(igen_count as u32); ibag.w16(0);
    imod.b = vec![0; 10];
    gen_op(&mut igen, 0, 0);
    for (i, s) in shdrs.iter().enumerate() {
        shdr.name20(&sample_names[i]);
        shdr.w32(s.start); shdr.w32(s.end); shdr.w32(s.loop_start); shdr.w32(s.loop_end);
        shdr.w32(sample_rate as u32); shdr.b.push(s.root as u8); shdr.b.push(0); shdr.w16(0); shdr.w16(1);
    }
    shdr.name20("EOS"); shdr.w32(0); shdr.w32(0); shdr.w32(0); shdr.w32(0); shdr.w32(0);
    shdr.b.push(0); shdr.b.push(0); shdr.w16(0); shdr.w16(0);
    pdta.chunk(b"phdr", &phdr.b); pdta.chunk(b"pbag", &pbag.b); pdta.chunk(b"pmod", &pmod.b); pdta.chunk(b"pgen", &pgen.b);
    pdta.chunk(b"inst", &inst.b); pdta.chunk(b"ibag", &ibag.b); pdta.chunk(b"imod", &imod.b); pdta.chunk(b"igen", &igen.b); pdta.chunk(b"shdr", &shdr.b);

    let mut info = Writer::new();
    info.id(b"INFO");
    {
        let mut v = Writer::new();
        v.w16(2); v.w16(1);
        info.chunk(b"ifil", &v.b);
        let mut z = b"LYNX test font".to_vec();
        z.push(0);
        info.chunk(b"INAM", &z);
    }
    let mut sdta = Writer::new();
    sdta.id(b"sdta");
    {
        let mut raw = Vec::with_capacity(pcm.len() * 2);
        for v in &pcm { raw.extend_from_slice(&v.to_le_bytes()); }
        sdta.chunk(b"smpl", &raw);
    }

    let mut out = Writer::new();
    out.id(b"RIFF");
    out.w32((4 + 8 + info.b.len() + 8 + sdta.b.len() + 8 + pdta.b.len()) as u32);
    out.id(b"sfbk");
    out.chunk(b"LIST", &info.b);
    out.chunk(b"LIST", &sdta.b);
    out.chunk(b"LIST", &pdta.b);
    out.b
}

pub fn preset_names(path: &str, a: &dyn Access) -> Vec<String> {
    let bytes = read_all(path, a);
    let (valid, presets) = scan_font(&bytes);
    if !valid { return Vec::new(); }
    presets.iter().map(|p| label(p.bank, p.program, &p.name)).collect()
}

// ------------------------------------------------------------------------------------------------ hydra + merge
#[derive(Clone, Copy, Default)]
struct Phdr { bank: i32, program: i32, bag_ndx: usize }
#[derive(Clone, Copy, Default)]
struct Bag { gen_ndx: usize }
#[derive(Clone, Copy, Default)]
struct Gen { oper: u16, amount: u16 }
#[derive(Clone, Copy, Default)]
struct Inst { bag_ndx: usize }
#[derive(Clone, Copy, Default)]
struct Shdr { start: u32, end: u32, loop_start: u32, loop_end: u32, rate: u32, orig_pitch: i32, pitch_corr: i32, typ: u16 }

#[derive(Clone, Copy, Default)]
struct Env { delay: f32, attack: f32, hold: f32, decay: f32, sustain: f32, release: f32, keynum_hold: f32, keynum_decay: f32 }

#[derive(Clone)]
struct RegionRaw {
    lokey: u8, hikey: u8, lovel: u8, hivel: u8, loop_mode: i32, group: u32,
    offset: u32, end: u32, loop_start: u32, loop_end: u32, sample_rate: u32,
    transpose: i32, tune: i32, keycenter: i32, keytrack: i32,
    attenuation: f32, pan: f32,
    amp: Env, modv: Env,
    filter_fc: i32, filter_q: i32,
    mod_env_to_pitch: i32, mod_env_to_filter_fc: i32, mod_lfo_to_filter_fc: i32, mod_lfo_to_volume: i32,
    delay_mod_lfo: f32, freq_mod_lfo: i32, delay_vib_lfo: f32, freq_vib_lfo: i32,
    mod_lfo_to_pitch: i32, vib_lfo_to_pitch: i32,
    chorus: f32, reverb: f32,
}
impl RegionRaw {
    fn clear(relative: bool) -> Self {
        let mut r = RegionRaw {
            lokey: 0, hikey: 127, lovel: 0, hivel: 127, loop_mode: 0, group: 0,
            offset: 0, end: 0, loop_start: 0, loop_end: 0, sample_rate: 0,
            transpose: 0, tune: 0, keycenter: 60, keytrack: 0,
            attenuation: 0.0, pan: 0.0,
            amp: Env::default(), modv: Env::default(),
            filter_fc: 0, filter_q: 0,
            mod_env_to_pitch: 0, mod_env_to_filter_fc: 0, mod_lfo_to_filter_fc: 0, mod_lfo_to_volume: 0,
            delay_mod_lfo: 0.0, freq_mod_lfo: 0, delay_vib_lfo: 0.0, freq_vib_lfo: 0,
            mod_lfo_to_pitch: 0, vib_lfo_to_pitch: 0, chorus: 0.0, reverb: 0.0,
        };
        if !relative {
            r.keytrack = 100;
            r.keycenter = -1;
            for e in [&mut r.amp, &mut r.modv] {
                e.delay = -12000.0; e.attack = -12000.0; e.hold = -12000.0;
                e.decay = -12000.0; e.release = -12000.0;
            }
            r.filter_fc = 13500;
            r.delay_mod_lfo = -12000.0; r.delay_vib_lfo = -12000.0;
        }
        r
    }
    fn apply(&mut self, oper: u16, amount: u16) {
        let s = amount as i16 as i32;
        let uadd = |v: &mut u32, x: i32| *v = v.wrapping_add(x as u32);
        match oper {
            0 => uadd(&mut self.offset, s),
            1 => uadd(&mut self.end, s),
            2 => uadd(&mut self.loop_start, s),
            3 => uadd(&mut self.loop_end, s),
            4 => uadd(&mut self.offset, s << 15),
            5 => self.mod_lfo_to_pitch = s,
            6 => self.vib_lfo_to_pitch = s,
            7 => self.mod_env_to_pitch = s,
            8 => self.filter_fc = s,
            9 => self.filter_q = s,
            10 => self.mod_lfo_to_filter_fc = s,
            11 => self.mod_env_to_filter_fc = s,
            12 => uadd(&mut self.end, s << 15),
            13 => self.mod_lfo_to_volume = s,
            15 => self.chorus = s as f32,
            16 => self.reverb = s as f32,
            17 => self.pan = s as f32,
            21 => self.delay_mod_lfo = s as f32,
            22 => self.freq_mod_lfo = s,
            23 => self.delay_vib_lfo = s as f32,
            24 => self.freq_vib_lfo = s,
            25 => self.modv.delay = s as f32,
            26 => self.modv.attack = s as f32,
            27 => self.modv.hold = s as f32,
            28 => self.modv.decay = s as f32,
            29 => self.modv.sustain = s as f32,
            30 => self.modv.release = s as f32,
            31 => self.modv.keynum_hold = s as f32,
            32 => self.modv.keynum_decay = s as f32,
            33 => self.amp.delay = s as f32,
            34 => self.amp.attack = s as f32,
            35 => self.amp.hold = s as f32,
            36 => self.amp.decay = s as f32,
            37 => self.amp.sustain = s as f32,
            38 => self.amp.release = s as f32,
            39 => self.amp.keynum_hold = s as f32,
            40 => self.amp.keynum_decay = s as f32,
            43 => { self.lokey = (amount & 0xFF) as u8; self.hikey = (amount >> 8) as u8; }
            44 => { self.lovel = (amount & 0xFF) as u8; self.hivel = (amount >> 8) as u8; }
            45 => uadd(&mut self.loop_start, s << 15),
            48 => self.attenuation = s as f32,
            50 => uadd(&mut self.loop_end, s << 15),
            51 => self.transpose = s,
            52 => self.tune = s,
            54 => self.loop_mode = match amount & 3 { 3 => 3, 1 => 1, _ => 0 },
            56 => self.keytrack = s,
            57 => self.group = amount as u32,
            58 => self.keycenter = s,
            _ => {}
        }
    }
    fn merge(&mut self, o: &RegionRaw) {
        // additive generators (SF2): preset values add onto instrument values, then clamp (TSF table)
        self.offset = self.offset.wrapping_add(o.offset);
        self.end = self.end.wrapping_add(o.end);
        self.loop_start = self.loop_start.wrapping_add(o.loop_start);
        self.loop_end = self.loop_end.wrapping_add(o.loop_end);
        self.mod_lfo_to_pitch = (self.mod_lfo_to_pitch + o.mod_lfo_to_pitch).clamp(-12000, 12000);
        self.vib_lfo_to_pitch = (self.vib_lfo_to_pitch + o.vib_lfo_to_pitch).clamp(-12000, 12000);
        self.mod_env_to_pitch = (self.mod_env_to_pitch + o.mod_env_to_pitch).clamp(-12000, 12000);
        self.filter_fc = (self.filter_fc + o.filter_fc).clamp(1500, 13500);
        self.filter_q = (self.filter_q + o.filter_q).clamp(0, 960);
        self.mod_lfo_to_filter_fc = (self.mod_lfo_to_filter_fc + o.mod_lfo_to_filter_fc).clamp(-12000, 12000);
        self.mod_env_to_filter_fc = (self.mod_env_to_filter_fc + o.mod_env_to_filter_fc).clamp(-12000, 12000);
        self.mod_lfo_to_volume = (self.mod_lfo_to_volume + o.mod_lfo_to_volume).clamp(-960, 960);
        self.chorus = (self.chorus + o.chorus).clamp(0.0, 1000.0);
        self.reverb = (self.reverb + o.reverb).clamp(0.0, 1000.0);
        self.pan = ((self.pan + o.pan) * 0.001).clamp(-0.5, 0.5);
        self.delay_mod_lfo = (self.delay_mod_lfo + o.delay_mod_lfo).clamp(-12000.0, 5000.0);
        self.freq_mod_lfo = (self.freq_mod_lfo + o.freq_mod_lfo).clamp(-16000, 4500);
        self.delay_vib_lfo = (self.delay_vib_lfo + o.delay_vib_lfo).clamp(-12000.0, 5000.0);
        self.freq_vib_lfo = (self.freq_vib_lfo + o.freq_vib_lfo).clamp(-16000, 4500);
        merge_env(&mut self.modv, &o.modv, true);
        merge_env(&mut self.amp, &o.amp, false);
        self.attenuation = ((self.attenuation + o.attenuation) * 0.01).clamp(0.0, 14.4);
        self.transpose += o.transpose;
        self.tune += o.tune;
        self.keytrack += o.keytrack;
    }
}
fn merge_env(dst: &mut Env, src: &Env, is_mod: bool) {
    let cl = |v: f32, lo: f32, hi: f32| v.clamp(lo, hi);
    dst.delay = cl(dst.delay + src.delay, -12000.0, 5000.0);
    dst.attack = cl(dst.attack + src.attack, -12000.0, 8000.0);
    dst.hold = cl(dst.hold + src.hold, -12000.0, 5000.0);
    dst.decay = cl(dst.decay + src.decay, -12000.0, 8000.0);
    dst.sustain = if is_mod { cl(dst.sustain + src.sustain, 0.0, 1000.0) } else { cl(dst.sustain + src.sustain, 0.0, 1440.0) };
    dst.release = cl(dst.release + src.release, -12000.0, 8000.0);
    dst.keynum_hold = cl(dst.keynum_hold + src.keynum_hold, -1200.0, 1200.0);
    dst.keynum_decay = cl(dst.keynum_decay + src.keynum_decay, -1200.0, 1200.0);
}
fn env_to_secs(e: &mut Env, sustain_is_gain: bool) {
    let tc = |v: f32, keep: bool| -> f32 {
        if keep { v } else if v < -11950.0 { 0.0 } else { seconds_of_timecents(v as f64) as f32 }
    };
    let keep_hold = e.keynum_hold != 0.0;
    let keep_decay = e.keynum_decay != 0.0;
    e.delay = tc(e.delay, false);
    e.attack = tc(e.attack, false);
    e.release = tc(e.release, false);
    e.hold = tc(e.hold, keep_hold);
    e.decay = tc(e.decay, keep_decay);
    if e.sustain < 0.0 { e.sustain = 0.0; }
    else if sustain_is_gain { e.sustain = 10f32.powf(-e.sustain / 10.0 * 0.05); }
    else { e.sustain = 1.0 - e.sustain / 1000.0; }
    // keynum-scaled hold/decay stay in timecents (SoundFont.h: keynumToHold/Decay != 0 marks that); the
    // importer only counts them, matching the C++ behaviour.
}

#[derive(Clone)]
struct Region {
    lo_key: i32, hi_key: i32, lo_vel: i32, hi_vel: i32, loop_mode: i32, // 0 none 1 continuous 3 untilRelease
    exclusive: u32, start: u32, end: u32, loop_start: u32, loop_end: u32, sample_rate: u32,
    root_key: i32, key_track: i32, transpose: i32, tune: i32, attenuation: f32, pan: f32,
    amp: Env, modv: Env, filter_fc: i32, filter_q: i32,
    mod_env_to_pitch: i32, mod_env_to_filter_fc: i32, mod_lfo_to_filter_fc: i32, mod_lfo_to_volume: i32,
    delay_mod_lfo: f32, freq_mod_lfo: i32, delay_vib_lfo: f32, freq_vib_lfo: i32,
    mod_lfo_to_pitch: i32, vib_lfo_to_pitch: i32, chorus: f32, reverb: f32,
}
#[derive(Clone)]
struct Preset { name: String, bank: i32, program: i32, regions: Vec<Region> }

struct Font { presets: Vec<Preset>, samples: Vec<i16> }

fn table<'x>(d: &'x [u8], span: Option<(usize, usize)>) -> &'x [u8] {
    match span { Some((o, n)) if o + n <= d.len() => &d[o..o + n], _ => &[] }
}
fn parse_font(bytes: &[u8]) -> Result<Font, String> {
    let c = find_chunks(bytes);
    if !c.ok { return Err(c.error.clone()); }
    let ph = table(bytes, c.phdr);
    let pb = table(bytes, c.pbag);
    let pg = table(bytes, c.pgen);
    let ins = table(bytes, c.inst);
    let ib = table(bytes, c.ibag);
    let ig = table(bytes, c.igen);
    let sh = table(bytes, c.shdr);
    let smpl = table(bytes, c.smpl);
    let phdrs: Vec<Phdr> = (0..ph.len() / 38).map(|i| Phdr { bank: u16le(ph, i * 38 + 22) as i32, program: u16le(ph, i * 38 + 20) as i32, bag_ndx: u16le(ph, i * 38 + 24) as usize }).collect();
    let pbags: Vec<Bag> = (0..pb.len() / 4).map(|i| Bag { gen_ndx: u16le(pb, i * 4) as usize }).collect();
    let pgens: Vec<Gen> = (0..pg.len() / 4).map(|i| Gen { oper: u16le(pg, i * 4), amount: u16le(pg, i * 4 + 2) }).collect();
    let insts: Vec<Inst> = (0..ins.len() / 22).map(|i| Inst { bag_ndx: u16le(ins, i * 22 + 20) as usize }).collect();
    let ibags: Vec<Bag> = (0..ib.len() / 4).map(|i| Bag { gen_ndx: u16le(ib, i * 4) as usize }).collect();
    let igens: Vec<Gen> = (0..ig.len() / 4).map(|i| Gen { oper: u16le(ig, i * 4), amount: u16le(ig, i * 4 + 2) }).collect();
    let shdrs: Vec<Shdr> = (0..sh.len() / 46).map(|i| {
        let o = i * 46;
        Shdr { start: u32le(sh, o + 20), end: u32le(sh, o + 24), loop_start: u32le(sh, o + 28), loop_end: u32le(sh, o + 32), rate: u32le(sh, o + 36), orig_pitch: if o + 40 < sh.len() { sh[o + 40] as i32 } else { 60 }, pitch_corr: if o + 41 < sh.len() { sh[o + 41] as i8 as i32 } else { 0 }, typ: u16le(sh, o + 44) }
    }).collect();
    if phdrs.len() < 2 || insts.len() < 2 || shdrs.len() < 2 { return Err("incomplete SoundFont (preset data missing)".into()); }

    // samples (SF2 raw, or SF3 Vorbis streams per shdr)
    let compressed = shdrs.iter().any(|s| s.typ & 0x30 != 0);
    let (samples, frames): (Vec<i16>, u32) = if !compressed {
        let n = (smpl.len() / 2) as u32;
        let v: Vec<i16> = smpl[..smpl.len() - smpl.len() % 2].chunks_exact(2).map(|q| i16::from_le_bytes([q[0], q[1]])).collect();
        (v, n)
    } else {
        let mut v: Vec<i16> = Vec::new();
        for s in &shdrs {
            if s.typ & 0x30 == 0 { continue; }
            let (st, en) = (s.start as usize, s.end as usize);
            if st > en || en > smpl.len() { continue; }
            match lynx_codecs_b::decode(&smpl[st..en]) {
                Some(dec) if !dec.data.is_empty() => {
                    for x in &dec.data[0] { v.push((x.clamp(-1.0, 1.0) * 32767.0).round() as i16); }
                }
                _ => return Err("could not decode the SF3 samples".into()),
            }
        }
        let n = v.len() as u32;
        (v, n)
    };

    // presets in TSF sorted order (bank, program, file order), terminal phdr excluded
    let mut order: Vec<usize> = (0..phdrs.len().saturating_sub(1)).collect();
    order.sort_by_key(|&i| (phdrs[i].bank, phdrs[i].program, i));
    let mut presets: Vec<Preset> = Vec::new();
    for &pi in &order {
        let phdr = &phdrs[pi];
        let mut preset = Preset { name: clean20(bytes, c.phdr.unwrap().0 + pi * 38), bank: phdr.bank, program: phdr.program, regions: Vec::new() };
        let bag_end = phdrs.get(pi + 1).map(|p| p.bag_ndx).unwrap_or(pbags.len().saturating_sub(1));
        let bag_end = bag_end.min(pbags.len().saturating_sub(1));
        let mut global = RegionRaw::clear(true);
        for bi in phdr.bag_ndx.min(pbags.len().saturating_sub(1))..bag_end {
            let mut pregion = global.clone();
            let mut had_inst = false;
            let g_end = pbags.get(bi + 1).map(|b| b.gen_ndx).unwrap_or(pgens.len().saturating_sub(1)).min(pgens.len().saturating_sub(1));
            for gi in pbags[bi].gen_ndx.min(pgens.len().saturating_sub(1))..g_end {
                let g = pgens[gi];
                if g.oper == 41 {
                    let wi = g.amount as usize;
                    if wi >= insts.len().saturating_sub(1) { continue; }
                    let inst = &insts[wi];
                    let ib_end = insts.get(wi + 1).map(|x| x.bag_ndx).unwrap_or(ibags.len().saturating_sub(1)).min(ibags.len().saturating_sub(1));
                    let mut iregion = RegionRaw::clear(false);
                    for ii in inst.bag_ndx.min(ibags.len().saturating_sub(1))..ib_end {
                        let mut zregion = iregion.clone();
                        let mut had_sample = false;
                        let ig_end = ibags.get(ii + 1).map(|b| b.gen_ndx).unwrap_or(igens.len().saturating_sub(1)).min(igens.len().saturating_sub(1));
                        for igi in ibags[ii].gen_ndx.min(igens.len().saturating_sub(1))..ig_end {
                            let g2 = igens[igi];
                            if g2.oper == 53 {
                                let si = g2.amount as usize;
                                if si >= shdrs.len().saturating_sub(1) { continue; }
                                if zregion.hikey < pregion.lokey || zregion.lokey > pregion.hikey { continue; }
                                if zregion.hivel < pregion.lovel || zregion.lovel > pregion.hivel { continue; }
                                zregion.lokey = zregion.lokey.max(pregion.lokey);
                                zregion.hikey = zregion.hikey.min(pregion.hikey);
                                zregion.lovel = zregion.lovel.max(pregion.lovel);
                                zregion.hivel = zregion.hivel.min(pregion.hivel);
                                zregion.merge(&pregion);
                                env_to_secs(&mut zregion.amp, true);
                                env_to_secs(&mut zregion.modv, false);
                                if zregion.delay_mod_lfo < -11950.0 { zregion.delay_mod_lfo = 0.0; } else { zregion.delay_mod_lfo = seconds_of_timecents(zregion.delay_mod_lfo as f64) as f32; }
                                if zregion.delay_vib_lfo < -11950.0 { zregion.delay_vib_lfo = 0.0; } else { zregion.delay_vib_lfo = seconds_of_timecents(zregion.delay_vib_lfo as f64) as f32; }
                                let shdr = shdrs[si];
                                zregion.offset = zregion.offset.wrapping_add(shdr.start);
                                zregion.end = zregion.end.wrapping_add(shdr.end);
                                zregion.loop_start = zregion.loop_start.wrapping_add(shdr.loop_start);
                                zregion.loop_end = zregion.loop_end.wrapping_add(shdr.loop_end);
                                if shdr.loop_end > 0 { zregion.loop_end = zregion.loop_end.wrapping_sub(1); }
                                if zregion.loop_end > frames { zregion.loop_end = frames; }
                                if zregion.keycenter == -1 { zregion.keycenter = shdr.orig_pitch; }
                                zregion.tune += shdr.pitch_corr;
                                zregion.sample_rate = shdr.rate;
                                if zregion.end == 0 || zregion.end > frames { zregion.end = frames; }
                                // SoundFontLoad adjustments
                                if zregion.lokey <= zregion.hikey && zregion.lovel <= zregion.hivel {
                                    let start = zregion.offset.min(frames);
                                    let end = zregion.end.max(start).min(frames);
                                    if end > start + 1 {
                                        let mut loop_mode = zregion.loop_mode;
                                        let mut loop_start = zregion.loop_start;
                                        let mut loop_end = zregion.loop_end.wrapping_add(1);
                                        if loop_start < start || loop_end > end || loop_end < loop_start.wrapping_add(2) {
                                            loop_mode = 0; loop_start = start; loop_end = end;
                                        }
                                        preset.regions.push(Region {
                                            lo_key: zregion.lokey as i32, hi_key: zregion.hikey as i32,
                                            lo_vel: zregion.lovel as i32, hi_vel: zregion.hivel as i32,
                                            loop_mode, exclusive: zregion.group,
                                            start, end, loop_start, loop_end,
                                            sample_rate: if (400..=400_000).contains(&zregion.sample_rate) { zregion.sample_rate } else { 44100 },
                                            root_key: zregion.keycenter.clamp(0, 127),
                                            key_track: zregion.keytrack.clamp(0, 1200),
                                            transpose: zregion.transpose.clamp(-120, 120),
                                            tune: zregion.tune.clamp(-9999, 9999),
                                            attenuation: (zregion.attenuation * 100.0).clamp(0.0, 1440.0),
                                            pan: zregion.pan.clamp(-0.5, 0.5),
                                            amp: zregion.amp, modv: zregion.modv,
                                            filter_fc: zregion.filter_fc, filter_q: zregion.filter_q,
                                            mod_env_to_pitch: zregion.mod_env_to_pitch,
                                            mod_env_to_filter_fc: zregion.mod_env_to_filter_fc,
                                            mod_lfo_to_filter_fc: zregion.mod_lfo_to_filter_fc,
                                            mod_lfo_to_volume: zregion.mod_lfo_to_volume,
                                            delay_mod_lfo: zregion.delay_mod_lfo, freq_mod_lfo: zregion.freq_mod_lfo,
                                            delay_vib_lfo: zregion.delay_vib_lfo, freq_vib_lfo: zregion.freq_vib_lfo,
                                            mod_lfo_to_pitch: zregion.mod_lfo_to_pitch,
                                            vib_lfo_to_pitch: zregion.vib_lfo_to_pitch,
                                            chorus: (zregion.chorus / 1000.0).clamp(0.0, 1.0),
                                            reverb: (zregion.reverb / 1000.0).clamp(0.0, 1.0),
                                        });
                                    }
                                }
                                had_sample = true;
                            } else {
                                zregion.apply(g2.oper, g2.amount);
                            }
                        }
                        if ii == inst.bag_ndx && !had_sample { iregion = zregion; }
                    }
                    had_inst = true;
                } else {
                    pregion.apply(g.oper, g.amount);
                }
            }
            if bi == phdr.bag_ndx && !had_inst { global = pregion; }
        }
        presets.push(preset);
    }
    if presets.is_empty() { return Err("SoundFont without presets".into()); }
    Ok(Font { presets, samples })
}

fn note(report: &mut Report, text: &str, count: i32) {
    if count > 0 {
        let suffix = if count == 1 { "zone" } else { "zones" };
        report.skipped.push(format!("{text} ({count} {suffix})"));
    }
}

/// The preset with that bank and program, else the nearest usable one: any kit for a drum bank,
/// the same program in the GM bank, then the first. -1 when the font has none (C++ `Font::findPreset`).
fn find_preset(presets: &[Preset], bank: i32, program: i32) -> i32 {
    if presets.is_empty() {
        return -1;
    }
    for (i, p) in presets.iter().enumerate() {
        if p.bank == bank && p.program == program {
            return i as i32;
        }
    }
    for (i, p) in presets.iter().enumerate() {
        if if bank == 128 { p.bank == 128 } else { p.bank == 0 && p.program == program } {
            return i as i32;
        }
    }
    0
}

pub fn read_preset(path: &str, a: &dyn Access, index: i32, report: &mut Report) -> Option<Program> {
    report.format = "SoundFont".into();
    let bytes = read_all(path, a);
    if bytes.is_empty() {
        report.error = "The file could not be read (or is larger than 1 GB).".into();
        return None;
    }
    let (valid, infos) = scan_font(&bytes);
    let font = if valid { parse_font(&bytes) } else { Err(String::new()) };
    let font = match font {
        Ok(f) if !infos.is_empty() => f,
        Ok(_) => { report.error = "This is not a SoundFont LYNX SHARE can read.".into(); return None; }
        Err(why) => {
            report.error = if why.is_empty() { "This is not a SoundFont LYNX SHARE can read.".into() } else { format!("This is not a SoundFont LYNX SHARE can read ({why}).") };
            return None;
        }
    };
    report.instruments = infos.len() as i32;
    report.instrument = index.clamp(0, (infos.len() - 1) as i32);
    let wanted = &infos[report.instrument as usize];
    let found = find_preset(&font.presets, wanted.bank, wanted.program);
    let preset = if found < 0 { None } else { font.presets.get(found as usize) };
    let Some(preset) = preset.filter(|p| !p.regions.is_empty()) else {
        report.error = "The preset has no zone with a sample.".into();
        return None;
    };
    let mut program = Program::default();
    program.name = if preset.name.is_empty() { wanted.name.clone() } else { preset.name.clone() };
    report.name = program.name.clone();
    let mut written: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let (mut delay_hold, mut key_scaled, mut mod_lfo, mut sends, mut n) = (0i32, 0i32, 0i32, 0i32, 0i32);
    for r in &preset.regions {
        if r.end <= r.start || r.end as usize > font.samples.len() + 8 { continue; }
        n += 1;
        let mut z = Zone::default();
        z.name = format!("{} {}", program.name, n);
        z.low_key = r.lo_key; z.high_key = r.hi_key; z.low_vel = r.lo_vel; z.high_vel = r.hi_vel;
        z.root = r.root_key.clamp(0, 127);
        z.coarse = r.transpose; z.fine = r.tune;
        z.key_track = r.key_track.clamp(0, 1200);
        z.gain_db = -0.04 * r.attenuation as f64;
        z.pan = (2.0 * r.pan as f64).clamp(-1.0, 1.0);
        z.exclusive_group = r.exclusive.min(255) as i32;
        let span = (r.end - r.start) as i64;
        let frames = span - if span > 1 { 1 } else { 0 };
        z.frames = frames; z.channels = 1; z.bits = 16; z.rate = r.sample_rate as f64;
        if r.loop_mode != 0 && r.loop_end > r.loop_start {
            z.loop_mode = if r.loop_mode == 1 { 2 } else { 3 };
            z.loop_start = r.loop_start as i64 - r.start as i64;
            z.loop_end = r.loop_end as i64 - r.start as i64;
        }
        z.attack = r.amp.attack as f64; z.decay = r.amp.decay as f64;
        z.sustain = (r.amp.sustain as f64).clamp(0.0, 1.0);
        z.release = r.amp.release as f64;
        if r.amp.delay > 0.002 || r.amp.hold > 0.002 || r.modv.delay > 0.002 || r.modv.hold > 0.002 { delay_hold += 1; }
        if r.amp.keynum_hold != 0.0 || r.amp.keynum_decay != 0.0 { key_scaled += 1; }
        let filter_moves = r.mod_env_to_filter_fc != 0;
        if r.filter_fc < 13500 || filter_moves {
            z.filter_type = 1;
            z.filter_hz = hertz_of_cents(r.filter_fc.clamp(1500, 13500) as f64);
            z.filter_res = resonance_value(r.filter_q as f64);
        }
        if r.mod_env_to_filter_fc != 0 || r.mod_env_to_pitch != 0 {
            z.mod_attack = r.modv.attack as f64; z.mod_decay = r.modv.decay as f64;
            z.mod_sustain = (r.modv.sustain as f64).clamp(0.0, 1.0);
            z.mod_release = r.modv.release as f64;
            z.mod_to_cutoff = r.mod_env_to_filter_fc.clamp(-12700, 12700);
            z.mod_to_pitch = r.mod_env_to_pitch.clamp(-1200, 1200);
        }
        if r.vib_lfo_to_pitch != 0 {
            z.lfo_hz = hertz_of_cents(r.freq_vib_lfo as f64);
            z.lfo_to_pitch = r.vib_lfo_to_pitch.clamp(-1200, 1200);
            z.lfo_fade = (r.delay_vib_lfo as f64).max(0.0);
        }
        if r.mod_lfo_to_pitch != 0 || r.mod_lfo_to_filter_fc != 0 || r.mod_lfo_to_volume != 0 { mod_lfo += 1; }
        if r.reverb > 0.0 || r.chorus > 0.0 { sends += 1; }
        let key = (r.start, r.end);
        if let Some(&first) = written.get(&key) {
            let f = &program.zones[first];
            z.path = f.path.clone();
            if z.path.is_empty() { z.wav = f.wav.clone(); }
        } else {
            let (la, lb) = if z.loop_mode != 0 { (z.loop_start, z.loop_end) } else { (-1, -1) };
            let start = r.start as usize;
            let byte_len = (frames.max(0) as usize) * 2;
            let mut pcm = Vec::with_capacity(byte_len);
            for i in 0..frames.max(0) as usize {
                let v = font.samples.get(start + i).copied().unwrap_or(0);
                pcm.extend_from_slice(&v.to_le_bytes());
            }
            z.wav = wav_file(&pcm, 1, 16, z.rate, la, lb, z.root);
            if z.wav.is_empty() { continue; }
            // save now (as the C++ does when saveWav is present): path stored, wav cleared
            let saved = a.save_wav(&z.wav.clone(), &format!("{} {}", program.name, r.start));
            if !saved.is_empty() { z.path = saved; z.wav.clear(); }
            written.insert(key, program.zones.len());
        }
        program.zones.push(z);
    }
    if program.zones.is_empty() {
        report.error = "The preset has no zone with a sample.".into();
        return None;
    }
    note(report, "Volume / modulation envelope delay and hold", delay_hold);
    note(report, "Key number to hold / decay", key_scaled);
    note(report, "Modulation LFO", mod_lfo);
    note(report, "Reverb and chorus sends", sends);
    report.skipped.push("SoundFont modulators (velocity to filter cutoff, custom modulators): DirectWave's own velocity and mod wheel routes play instead".into());
    Some(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct Mem { files: RefCell<HashMap<String, Vec<u8>>>, saved: RefCell<i32> }
    impl Access for Mem {
        fn exists(&self, p: &str) -> bool { self.files.borrow().contains_key(p) }
        fn read(&self, p: &str, limit: usize) -> Vec<u8> { self.files.borrow().get(p).map(|v| v[..v.len().min(limit)].to_vec()).unwrap_or_default() }
        fn read_at(&self, p: &str, at: u64, n: usize) -> Vec<u8> {
            let f = self.files.borrow();
            match f.get(p) { Some(v) if (at as usize) + n <= v.len() => v.get(at as usize..at as usize + n).map(|s| s.to_vec()).unwrap_or_default(), _ => Vec::new() }
        }
        fn size(&self, p: &str) -> u64 { self.files.borrow().get(p).map_or(0, |v| v.len() as u64) }
        fn save_wav(&self, wav: &[u8], name: &str) -> String {
            let mut s = self.saved.borrow_mut(); *s += 1;
            let p = format!("/cache/{name}-{}.wav", *s);
            self.files.borrow_mut().insert(p.clone(), wav.to_vec());
            p
        }
        fn separator(&self) -> char { '/' }
    }

    struct B { b: Vec<u8> }
    impl B {
        fn new() -> Self { Self { b: Vec::new() } }
        fn id(&mut self, s: &[u8; 4]) { self.b.extend_from_slice(s); }
        fn u16(&mut self, v: u16) { self.b.extend_from_slice(&v.to_le_bytes()); }
        fn u32(&mut self, v: u32) { self.b.extend_from_slice(&v.to_le_bytes()); }
        fn chunk(&mut self, id: &[u8; 4], body: &[u8]) {
            self.id(id); self.u32(body.len() as u32); self.b.extend_from_slice(body);
            if body.len() & 1 == 1 { self.b.push(0); }
        }
        fn name20(&mut self, s: &str) { let mut v = s.as_bytes().to_vec(); v.resize(20, 0); self.b.extend_from_slice(&v[..20]); }
    }
    fn genv(w: &mut B, op: u16, amount: i16) { w.u16(op); w.u16(amount as u16); }
    fn gen_range(w: &mut B, op: u16, lo: u8, hi: u8) { w.u16(op); w.b.push(lo); w.b.push(hi); }

    fn test_font() -> Vec<u8> {
        // 2 samples (22050 Hz, 100 frames each + 46 zeros), 1 preset bank0/program5, 2 zones (keys 0-59, 60-127)
        const RATE: u32 = 22050;
        const LEN: usize = 100;
        let mut pcm: Vec<i16> = Vec::new();
        let mut shdrs: Vec<(u32, u32, u32, u32, u8)> = Vec::new();
        for zone in 0..2 {
            let start = pcm.len() as u32;
            for _ in 0..LEN { pcm.push(1000); }
            let end = pcm.len() as u32;
            let (ls, le) = (start + 10, start + 90);
            for _ in 0..46 { pcm.push(0); }
            shdrs.push((start, end, ls, le, if zone == 0 { 48 } else { 72 }));
        }
        let mut phdr = B::new(); let mut pbag = B::new(); let mut pgen = B::new();
        let mut inst = B::new(); let mut ibag = B::new(); let mut igen = B::new(); let mut shdr = B::new();
        let (mut pgen_n, mut igen_n, mut ibag_n) = (0u16, 0u16, 0u16);
        phdr.name20("Piano"); phdr.u16(5); phdr.u16(0); phdr.u16(0); phdr.u32(0); phdr.u32(0); phdr.u32(0);
        pbag.u16(pgen_n); pbag.u16(0);
        genv(&mut pgen, 41, 0); pgen_n += 1;
        phdr.name20("EOP"); phdr.u16(0); phdr.u16(0); phdr.u16(1); phdr.u32(0); phdr.u32(0); phdr.u32(0);
        pbag.u16(pgen_n); pbag.u16(0);
        genv(&mut pgen, 0, 0);
        inst.name20("i0"); inst.u16(ibag_n);
        for zone in 0..2usize {
            ibag.u16(igen_n); ibag.u16(0); ibag_n += 1;
            gen_range(&mut igen, 43, if zone == 0 { 0 } else { 60 }, if zone == 0 { 59 } else { 127 }); igen_n += 1;
            genv(&mut igen, 34, -7973); igen_n += 1; // attack ~10ms
            genv(&mut igen, 38, -3986); igen_n += 1; // release ~100ms
            if zone == 1 { genv(&mut igen, 57, 7); igen_n += 1; } // exclusive class
            genv(&mut igen, 54, 1); igen_n += 1; // continuous loop
            genv(&mut igen, 53, zone as i16); igen_n += 1;
        }
        inst.name20("EOI"); inst.u16(ibag_n);
        ibag.u16(igen_n); ibag.u16(0);
        genv(&mut igen, 0, 0);
        for (i, s) in shdrs.iter().enumerate() {
            shdr.name20(&format!("s{}", i + 1));
            shdr.u32(s.0); shdr.u32(s.1); shdr.u32(s.2); shdr.u32(s.3);
            shdr.u32(RATE); shdr.b.push(s.4); shdr.b.push(0); shdr.u16(0); shdr.u16(1);
        }
        shdr.name20("EOS"); for _ in 0..5 { shdr.u32(0); } shdr.b.push(0); shdr.b.push(0); shdr.u16(0); shdr.u16(0);
        let mut pdta = B::new();
        pdta.chunk(b"phdr", &phdr.b); pdta.chunk(b"pbag", &pbag.b);
        pdta.chunk(b"pmod", &[0u8; 10]); pdta.chunk(b"pgen", &pgen.b);
        pdta.chunk(b"inst", &inst.b); pdta.chunk(b"ibag", &ibag.b);
        pdta.chunk(b"imod", &[0u8; 10]); pdta.chunk(b"igen", &igen.b); pdta.chunk(b"shdr", &shdr.b);
        let mut info = B::new();
        let mut ifil = B::new(); ifil.u16(2); ifil.u16(1);
        info.chunk(b"ifil", &ifil.b);
        let mut inam = b"LYNX test font".to_vec(); inam.push(0);
        info.chunk(b"INAM", &inam);
        let mut raw = Vec::new();
        for v in &pcm { raw.extend_from_slice(&v.to_le_bytes()); }
        let mut sdta = B::new(); sdta.chunk(b"smpl", &raw);
        let list = |typ: &[u8; 4], body: &[u8]| -> Vec<u8> {
            let mut b = B::new();
            let mut inner = typ.to_vec(); inner.extend_from_slice(body);
            b.chunk(b"LIST", &inner);
            b.b
        };
        let info_list = list(b"INFO", &info.b);
        let sdta_list = list(b"sdta", &sdta.b);
        let mut pdta_list_body = b"pdta".to_vec(); pdta_list_body.extend_from_slice(&pdta.b);
        let mut pdta_w = B::new(); pdta_w.chunk(b"LIST", &pdta_list_body);
        let pdta_list = pdta_w.b;
        let mut out = B::new();
        out.id(b"RIFF");
        out.u32((4 + info_list.len() + sdta_list.len() + pdta_list.len()) as u32);
        out.id(b"sfbk");
        out.b.extend_from_slice(&info_list); out.b.extend_from_slice(&sdta_list); out.b.extend_from_slice(&pdta_list);
        out.b
    }

    #[test]
    fn find_preset_matches_exactly_then_falls_back() {
        let p = |bank: i32, program: i32| Preset { name: String::new(), bank, program, regions: Vec::new() };
        assert_eq!(find_preset(&[], 0, 0), -1);
        let list = [p(0, 1), p(0, 5), p(128, 0), p(0, 40)];
        assert_eq!(find_preset(&list, 0, 5), 1);
        // the same program in the GM bank
        assert_eq!(find_preset(&list, 3, 40), 3);
        // a drum kit asked for: any kit
        assert_eq!(find_preset(&list, 128, 7), 2);
        // nothing usable: the first
        assert_eq!(find_preset(&list, 2, 99), 0);
    }

    #[test]
    fn laws() {
        assert_eq!(seconds_of_timecents(0.0), 1.0);
        assert!((seconds_of_timecents(-7973.0) - 0.01).abs() < 0.001);
        assert!((hertz_of_cents(13500.0) - 19900.0).abs() < 200.0);
        assert!((resonance_value(0.0) - 0.01).abs() < 1e-6);
        assert!(resonance_value(960.0) > 0.9);
    }

    #[test]
    fn laws_labels_and_scan_rejections() {
        assert_eq!(hertz_of_cents(0.0), 8.176);
        assert!((hertz_of_cents(6900.0) - 440.0).abs() < 0.1);
        assert_eq!(seconds_of_timecents(1200.0), 2.0);
        assert_eq!(seconds_of_timecents(-1200.0), 0.5);
        // the resonance clamps its input to 0..960 centibels and grows with it
        assert_eq!(resonance_value(-10.0), resonance_value(0.0));
        assert_eq!(resonance_value(1000.0), resonance_value(960.0));
        let mut prev = -1.0;
        for c in [0.0, 120.0, 240.0, 480.0, 720.0, 960.0] {
            let v = resonance_value(c);
            assert!((0.0..=1.0).contains(&v) && v >= prev, "{c} {v}");
            prev = v;
        }
        // bank / program are clamped for the display
        assert_eq!(label(-1, 1000, "X"), "000:999 X");
        assert_eq!(label(5, 20, "Y"), "005:020 Y");
        // a 20-byte name: NUL ends it, unprintable bytes become '?', trailing spaces go
        assert_eq!(clean20(b"abc\0def", 0), "abc");
        assert_eq!(clean20(b"a\x01b  ", 0), "a?b");
        assert_eq!(clean20(b"a", 0), "a");
        assert_eq!(clean20(&[], 0), "");
        // a drum kit asked for when no kit exists: the first preset
        let p = |bank: i32, program: i32| Preset { name: String::new(), bank, program, regions: Vec::new() };
        assert_eq!(find_preset(&[p(0, 1)], 128, 7), 0);

        // damaged fonts: bad magic, no sample chunk, an out-of-range hydra index, truncated
        let f = make_test_font(&[tp("A", 0, 0)], 1, 22050);
        assert!(scan_font(&f).0);
        assert!(!scan_font(b"RIFF\x00\x00\x00\x00WAVE").0);
        let mut no_smpl = f.clone();
        let at = no_smpl.windows(4).position(|w| w == b"smpl").expect("smpl");
        no_smpl[at..at + 4].copy_from_slice(b"xxxx");
        assert!(!scan_font(&no_smpl).0);
        let mut bad_index = f.clone();
        let at = bad_index.windows(4).position(|w| w == b"phdr").expect("phdr") + 8;
        bad_index[at + 24..at + 26].copy_from_slice(&999u16.to_le_bytes());
        assert!(!scan_font(&bad_index).0);
        assert!(!scan_font(&f[..100]).0);
    }

    #[test]
    fn reads_preset_zones() {
        let m = Mem { files: RefCell::new(HashMap::new()), saved: RefCell::new(0) };
        let f = test_font();
        m.files.borrow_mut().insert("/x.sf2".into(), f.clone());
        assert_eq!(preset_names("/x.sf2", &m), vec!["000:005 Piano".to_string()]);
        let mut rep = Report::default();
        let prog = read_preset("/x.sf2", &m, 0, &mut rep).expect("program");
        assert_eq!(prog.name, "Piano");
        assert_eq!(prog.zones.len(), 2);
        let z0 = &prog.zones[0];
        assert_eq!((z0.low_key, z0.high_key, z0.root, z0.frames), (0, 59, 48, 99));
        assert_eq!(z0.loop_mode, 2);
        assert!(z0.attack > 0.005 && z0.attack < 0.02, "attack {}", z0.attack);
        assert!(z0.release > 0.05 && z0.release < 0.2, "release {}", z0.release);
        assert!(z0.path.starts_with("/cache/"));
        let z1 = &prog.zones[1];
        assert_eq!((z1.low_key, z1.high_key, z1.root, z1.exclusive_group), (60, 127, 72, 7));
        // malformed never panics
        for n in [0usize, 5, 50, 200, 1000] {
            m.files.borrow_mut().insert("/y.sf2".into(), f[..n.min(f.len())].to_vec());
            let mut r = Report::default();
            let _ = read_preset("/y.sf2", &m, 0, &mut r);
            let _ = preset_names("/y.sf2", &m);
        }
        m.files.borrow_mut().insert("/z.sf2".into(), b"not a font".to_vec());
        let mut r = Report::default();
        assert!(read_preset("/z.sf2", &m, 0, &mut r).is_none());
        assert!(preset_names("/z.sf2", &m).is_empty());
    }

    fn tp(name: &str, bank: i32, program: i32) -> TestPreset {
        TestPreset { name: name.into(), bank, program, ..Default::default() }
    }

    /// `soundfont158_parse_generated_font` (`tests/SoundFont158Tests.inc`): the generated font
    /// parses back through the scan and the zone reader with the same presets and regions.
    #[test]
    fn generated_font_round_trips() {
        let presets = [tp("Grand Piano", 0, 0), tp("808 Kit", 128, 0), tp("Warm Pad", 0, 89)];
        let bytes = make_test_font(&presets, 3, 22050);
        assert_eq!(bytes, make_test_font(&presets, 3, 22050)); // deterministic
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"sfbk");

        let (valid, infos) = scan_font(&bytes);
        assert!(valid);
        assert_eq!(
            infos.iter().map(|p| (p.name.as_str(), p.bank, p.program)).collect::<Vec<_>>(),
            vec![("Grand Piano", 0, 0), ("808 Kit", 128, 0), ("Warm Pad", 0, 89)]
        );

        let m = Mem { files: RefCell::new(HashMap::new()), saved: RefCell::new(0) };
        m.files.borrow_mut().insert("/gen.sf2".into(), bytes.clone());
        assert_eq!(
            preset_names("/gen.sf2", &m),
            vec!["000:000 Grand Piano".to_string(), "128:000 808 Kit".to_string(), "000:089 Warm Pad".to_string()]
        );
        for index in 0..3 {
            let mut rep = Report::default();
            let prog = read_preset("/gen.sf2", &m, index, &mut rep).expect("preset");
            assert_eq!(prog.zones.len(), 6, "preset {index}"); // 2 key zones x 3 velocity layers
        }
        let mut rep = Report::default();
        let prog = read_preset("/gen.sf2", &m, 0, &mut rep).expect("preset");
        assert_eq!(prog.name, "Grand Piano");
        let r = &prog.zones[0];
        assert_eq!((r.low_key, r.high_key, r.low_vel, r.high_vel), (0, 59, 0, 41));
        assert_eq!(r.loop_mode, 2); // continuous
        assert!(r.loop_end > r.loop_start && r.loop_end <= r.frames, "{}..{} of {}", r.loop_start, r.loop_end, r.frames);
        assert_eq!((r.root, r.rate), (48, 22050.0));
        assert!((r.attack - 0.01).abs() < 0.001, "attack {}", r.attack);
        assert!((r.release - 0.1).abs() < 0.005, "release {}", r.release);
        let r1 = &prog.zones[3]; // second key zone, first layer
        assert_eq!((r1.low_key, r1.high_key, r1.root), (60, 127, 72));
        let r2 = &prog.zones[2]; // third velocity layer of the low zone: 85..127
        assert_eq!((r2.low_vel, r2.high_vel), (85, 127));
    }

    /// `makeTestFont` edges: layers clamp to 1..4, a loop-less preset has no loop, an exclusive
    /// class lands on the zones, and no presets make a font the scan rejects (the C++ writes the
    /// same single terminal phdr record).
    #[test]
    fn generated_font_edges() {
        let m = Mem { files: RefCell::new(HashMap::new()), saved: RefCell::new(0) };
        let read = |bytes: &[u8], index: i32| {
            m.files.borrow_mut().insert("/g.sf2".into(), bytes.to_vec());
            let mut rep = Report::default();
            read_preset("/g.sf2", &m, index, &mut rep)
        };

        let one = [tp("A", 0, 0)];
        assert_eq!(read(&make_test_font(&one, 0, 22050), 0).expect("p").zones.len(), 2); // clamped to 1 layer
        assert_eq!(read(&make_test_font(&one, 99, 22050), 0).expect("p").zones.len(), 8); // clamped to 4 layers
        assert_eq!(read(&make_test_font(&one, 2, 22050), 0).expect("p").zones.len(), 4);

        let mut silent = tp("Dry", 0, 3);
        silent.loop_ = false;
        silent.exclusive_class = 7;
        let prog = read(&make_test_font(&[silent], 1, 22050), 0).expect("p");
        assert!(prog.zones.iter().all(|z| z.loop_mode == 0 && z.exclusive_group == 7));

        let empty = make_test_font(&[], 2, 22050);
        assert!(!scan_font(&empty).0);
        assert!(read(&empty, 0).is_none());
    }
}
