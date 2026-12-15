//! GigaStudio / LinuxSampler instruments (.gig) as neutral sampler zones. Port of `core/GigFile.{h,cpp}`:
//! DLS Level-2 RIFF (`ptbl`/`lins`/`wvpl`) with GigaStudio chunks (`3lnk`, `3prg`/`3ewl`, `3ewa`, `xfil`),
//! including release triggers, key switches, and GigaStudio's lossless sample compression. File access goes
//! through `samplerimport::Access`; malformed input never panics (all reads bounds-checked, chunk walks budgeted).

use std::collections::{BTreeMap, HashMap};

use crate::samplerimport::{wav_file, Access, Group, Program, Report, Zone};

const fn fourcc(s: &[u8; 4]) -> u32 { s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | (s[3] as u32) << 24 }
const K_RIFF: u32 = fourcc(b"RIFF");
const K_LIST: u32 = fourcc(b"LIST");
const K_DLS: u32 = fourcc(b"DLS ");
const K_VERS: u32 = fourcc(b"vers");
const K_PTBL: u32 = fourcc(b"ptbl");
const K_LINS: u32 = fourcc(b"lins");
const K_INS: u32 = fourcc(b"ins ");
const K_LRGN: u32 = fourcc(b"lrgn");
const K_RGN: u32 = fourcc(b"rgn ");
const K_RGN2: u32 = fourcc(b"rgn2");
const K_RGNH: u32 = fourcc(b"rgnh");
const K_WSMP: u32 = fourcc(b"wsmp");
const K_WLNK: u32 = fourcc(b"wlnk");
const K_3LNK: u32 = fourcc(b"3lnk");
const K_3PRG: u32 = fourcc(b"3prg");
const K_3EWL: u32 = fourcc(b"3ewl");
const K_3EWA: u32 = fourcc(b"3ewa");
const K_WVPL: u32 = fourcc(b"wvpl");
const K_DWPL: u32 = fourcc(b"dwpl");
const K_WAVE: u32 = fourcc(b"wave");
const K_FMT: u32 = fourcc(b"fmt ");
const K_DATA: u32 = fourcc(b"data");
const K_EWAV: u32 = fourcc(b"ewav");
const K_INFO: u32 = fourcc(b"INFO");
const K_INAM: u32 = fourcc(b"INAM");
const K_XFIL: u32 = fourcc(b"xfil");
const K_LART: u32 = fourcc(b"lart");
const K_3EWG: u32 = fourcc(b"3ewg");

const MAX_CHUNKS: i32 = 400_000;
const MAX_SAMPLE_BYTES: usize = 512 << 20;
const MAX_SMALL: usize = 1 << 20;

fn u16(b: &[u8], o: usize) -> u16 { if o + 2 <= b.len() { u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) } else { 0 } }
fn u32(b: &[u8], o: usize) -> u32 { if o + 4 <= b.len() { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) } else { 0 } }
fn i32(b: &[u8], o: usize) -> i32 { u32(b, o) as i32 }
fn u8(b: &[u8], o: usize) -> u8 { if o < b.len() { b[o] } else { 0 } }

#[derive(Clone, Copy, Debug)]
struct Ck { id: u32, typ: u32, data: u64, size: u64 }

struct File<'a> {
    a: &'a dyn Access,
    path: String,
    length: u64,
    budget: i32,
}
impl<'a> File<'a> {
    fn new(a: &'a dyn Access, path: &str) -> Self {
        Self { a, path: path.to_string(), length: a.size(path), budget: MAX_CHUNKS }
    }
    fn read(&self, at: u64, n: usize) -> Vec<u8> {
        if n == 0 || at >= self.length { return Vec::new(); }
        let n = (n as u64).min(self.length - at) as usize;
        let v = self.a.read_at(&self.path, at, n);
        if v.len() == n { v } else { Vec::new() }
    }
    fn chunk_at(&mut self, at: u64, end: u64) -> Option<Ck> {
        if at + 8 > end { return None; }
        self.budget -= 1;
        if self.budget < 0 { return None; }
        let h = self.read(at, 12);
        if h.len() < 8 { return None; }
        let id = u32(&h, 0);
        let size = u32(&h, 4) as u64;
        if at + 8 + size > end { return None; }
        let (mut data, mut sz, mut typ) = (at + 8, size, 0u32);
        if id == K_RIFF || id == K_LIST {
            if size < 4 || h.len() < 12 { return None; }
            typ = u32(&h, 8);
            data += 4; sz -= 4;
        }
        Some(Ck { id, typ, data, size: sz })
    }
    fn children(&mut self, parent: &Ck) -> Vec<Ck> {
        let mut out = Vec::new();
        let end = parent.data + parent.size;
        let mut at = parent.data;
        while at + 8 <= end {
            let Some(c) = self.chunk_at(at, end) else { break };
            let next = c.data + c.size;
            out.push(c);
            at = next + (next & 1);
        }
        out
    }
    fn body(&self, c: &Ck, limit: usize) -> Vec<u8> {
        self.read(c.data, (c.size as usize).min(limit))
    }
}

fn find<'a>(list: &'a [Ck], id: u32, typ: u32) -> Option<&'a Ck> {
    list.iter().find(|c| c.id == id && (typ == 0 || c.typ == typ))
}
fn text(mut b: Vec<u8>) -> String {
    if let Some(z) = b.iter().position(|&c| c == 0) { b.truncate(z); }
    while matches!(b.last(), Some(b' ' | b'\r' | b'\n')) { b.pop(); }
    String::from_utf8_lossy(&b).into_owned()
}
fn info_name(f: &mut File, kids: &[Ck]) -> String {
    if let Some(info) = find(kids, K_LIST, K_INFO).copied() {
        let ik = f.children(&info);
        if let Some(inam) = find(&ik, K_INAM, 0) { let c = *inam; return text(f.body(&c, 1024)); }
    }
    String::new()
}

struct Gig<'a> {
    f: File<'a>,
    major: i32,
    pool: Vec<(u32, u32)>,
    instruments: Vec<Ck>,
    wvpl: Option<Ck>,
    extension_files: Vec<String>,
    ok: bool,
}
impl<'a> Gig<'a> {
    fn new(a: &'a dyn Access, path: &str) -> Self {
        let mut f = File::new(a, path);
        let mut g = Self { f, major: 2, pool: Vec::new(), instruments: Vec::new(), wvpl: None, extension_files: Vec::new(), ok: false };
        let Some(top) = g.f.chunk_at(0, g.f.length) else { return g };
        if top.id != K_RIFF || top.typ != K_DLS { return g; }
        let kids = g.f.children(&top);
        for c in &kids {
            if c.id == K_VERS && c.size >= 8 {
                let b = g.f.body(c, 8);
                g.major = u16(&b, 2) as i32;
            } else if c.id == K_PTBL {
                let b = g.f.body(c, 64 << 20);
                let header = u32(&b, 0) as usize;
                let count = u32(&b, 4) as usize;
                if header < 8 || header > b.len() || count > (b.len() - header) / 4 { continue; }
                let wide = (c.size as usize).saturating_sub(header) == count * 8;
                for i in 0..count {
                    g.pool.push(if wide { (u32(&b, header + 8 * i), u32(&b, header + 8 * i + 4)) } else { (0, u32(&b, header + 4 * i)) });
                }
            } else if c.id == K_LIST && c.typ == K_LINS {
                let ik = g.f.children(c);
                for i in ik { if i.id == K_LIST && i.typ == K_INS { g.instruments.push(i); } }
            } else if c.id == K_LIST && (c.typ == K_WVPL || c.typ == K_DWPL) {
                g.wvpl = Some(*c);
            } else if c.id == K_XFIL {
                let b = g.f.body(c, 1 << 20);
                let n = u32(&b, 0).min(98) as usize;
                for i in 0..n {
                    if 4 + (i + 1) * 144 <= b.len() {
                        g.extension_files.push(text(b[4 + i * 144..4 + i * 144 + 128].to_vec()));
                    }
                }
            }
        }
        g.ok = true;
        g
    }
}

#[derive(Clone)]
struct Dim { typ: u8, bits: u8, zones: u8, bitpos: i32, definition: i32 }

#[derive(Clone)]
struct DimRegion {
    unity: i32, fine: i32, gain: i32, loop_: bool, loop_start: i64, loop_length: i64,
    attack: f64, decay1: f64, release: f64, sustain: i32, infinite_sustain: bool,
    pan: i32, pitch_track: bool, start_offset: i64, velocity_upper: i32,
    upper: [u8; 8], release_trigger_decay: i32, filter: bool, wave: u32,
}
impl Default for DimRegion {
    fn default() -> Self {
        Self {
            unity: 60, fine: 0, gain: 0, loop_: false, loop_start: 0, loop_length: 0,
            attack: 0.0, decay1: 0.005, release: 0.3, sustain: 1000, infinite_sustain: true,
            pan: 0, pitch_track: true, start_offset: 0, velocity_upper: 0,
            upper: [0; 8], release_trigger_decay: 0, filter: false, wave: 0xFFFF_FFFF,
        }
    }
}

fn read_wsmp(b: &[u8], d: &mut DimRegion) {
    if b.len() < 20 { return; }
    let header = u32(b, 0) as usize;
    d.unity = u16(b, 4) as i32;
    d.fine = u16(b, 6) as i16 as i32;
    d.gain = i32(b, 8);
    if u32(b, 16) > 0 && header >= 20 && header + 16 <= b.len() {
        d.loop_ = true;
        d.loop_start = u32(b, header + 8) as i64;
        d.loop_length = u32(b, header + 12) as i64;
    }
}
fn read_3ewa(b: &[u8], d: &mut DimRegion) {
    if b.len() < 140 { return; }
    d.attack = time_of(i32(b, 28));
    d.decay1 = time_of(i32(b, 32));
    d.sustain = u16(b, 38) as i32;
    d.release = time_of(i32(b, 40));
    d.infinite_sustain = i32(b, 80) == 0x7FFF_FFFF;
    d.start_offset = u16(b, 104) as i16 as i32 as i64;
    d.pitch_track = (b[108] & 1) == 0;
    let pan = b[109] as i32;
    d.pan = if pan < 64 { pan } else { -(pan - 63) };
    d.velocity_upper = b[124] as i8 as i32;
    d.release_trigger_decay = (b[128] as i32).min(8);
    d.filter = (b[132] & 0x80) != 0;
    if b.len() >= 148 { d.upper.copy_from_slice(&b[140..148]); }
}

fn mode_info(mode: u8, bits: i32) -> Option<(usize, usize, usize)> {
    // (header bytes, width bits, full payload bytes)
    if bits == 16 {
        match mode { 0 => Some((0, 16, 4096)), 1 => Some((4, 8, 2048)), _ => None }
    } else {
        match mode { 2 => Some((0, 24, 768)), 3 => Some((12, 16, 512)), 4 => Some((12, 12, 384)), 5 => Some((12, 8, 256)), _ => None }
    }
}
fn s24(p: &[u8]) -> i32 {
    if p.len() < 3 { return 0; }
    let v = p[0] as i32 | (p[1] as i32) << 8 | (p[2] as i32) << 16;
    if v & 0x80_0000 != 0 { v - 0x100_0000 } else { v }
}
fn stored_value(p: &[u8], width: usize, i: usize, stride: usize) -> i32 {
    let at = |idx: usize| -> u8 { if idx < p.len() { p[idx] } else { 0 } };
    match width {
        8 => { let idx = if stride != 0 { i * stride } else { i }; at(idx) as i8 as i32 }
        16 => { let o = if stride != 0 { i * stride } else { 2 * i }; let v = at(o) as u16 | (at(o + 1) as u16) << 8; v as i16 as i32 }
        24 => {
            let o = 3 * i;
            s24(&[at(o), at(o + 1), at(o + 2)])
        }
        12 => {
            let q = 3 * (i / 2);
            let v = if i & 1 == 0 { at(q) as i32 | ((at(q + 1) as i32 & 0x0F) << 8) } else { ((at(q + 1) as i32) >> 4) | (at(q + 2) as i32) << 4 };
            if v >= 2048 { v - 4096 } else { v }
        }
        _ => 0,
    }
}
fn block_bytes(width: usize, count: usize) -> usize {
    if width == 12 { (count + (count & 1)) * 12 / 8 } else { count * width / 8 }
}

/// GigaStudio's lossless compression decoded to interleaved LE PCM. Empty on damage / over `max_bytes`.
pub fn decompress(data: &[u8], channels: i32, bits: i32, truncated_bits: i32, max_bytes: usize) -> (Vec<u8>, i64) {
    if !(channels == 1 || channels == 2) || !(bits == 16 || bits == 24) || !(0..=23).contains(&truncated_bits) {
        return (Vec::new(), 0);
    }
    let frame_len = if bits == 16 { 2048usize } else { 256usize };
    let out_bytes = (bits / 8) as usize;
    let mut out: Vec<u8> = Vec::new();
    let mut frames: i64 = 0;
    let mut at = 0usize;
    while at + channels as usize <= data.len() {
        let mut modes = [(0usize, 0usize, 0usize); 2];
        for c in 0..channels as usize {
            let Some(m) = mode_info(data[at + c], bits) else { return (Vec::new(), 0) };
            modes[c] = m;
        }
        at += channels as usize;
        let (mut body, mut headers, mut widths) = (0usize, 0usize, 0usize);
        for c in 0..channels as usize { body += modes[c].0 + modes[c].2; headers += modes[c].0; widths += modes[c].1; }
        let remaining = data.len() - at;
        let last = remaining <= body;
        let mut count = frame_len;
        if last {
            if remaining < headers { break; }
            count = frame_len.min((remaining - headers) * 8 / widths.max(1));
        }
        if out.len() + count * channels as usize * out_bytes > max_bytes { return (Vec::new(), 0); }
        let header_at = at;
        let values = header_at + headers;
        let first = out.len();
        out.resize(first + count * channels as usize * out_bytes, 0);
        for c in 0..channels as usize {
            let h_at = header_at + if c == 1 { modes[0].0 } else { 0 };
            let h = if h_at < data.len() { &data[h_at..] } else { &[] };
            let (v_at, stride) = if bits == 16 {
                if channels == 2 {
                    ((modes[0].1 + modes[1].1) / 8, values + if c == 1 { modes[0].1 / 8 } else { 0 })
                } else { (0, values) }
            } else if c == 1 {
                (0, values + if last { block_bytes(modes[0].1, count) } else { modes[0].2 })
            } else { (0, values) };
            let vstart = if bits == 16 && channels == 2 { stride } else { stride };
            let v = if vstart < data.len() { &data[vstart..] } else { &[] };
            let _ = v_at;
            let step = channels as usize * out_bytes;
            let mut o = first + c * out_bytes;
            if bits == 16 {
                let (mut y, mut dd) = (0i32, 0i32);
                let coded = modes[c].1 == 8;
                if coded && h.len() >= 4 {
                    y = (h[0] as u16 | (h[1] as u16) << 8) as i16 as i32;
                    dd = (h[2] as u16 | (h[3] as u16) << 8) as i16 as i32;
                }
                for i in 0..count {
                    let mut sample = stored_value(v, modes[c].1, i, if channels == 2 { (modes[0].1 + modes[1].1) / 8 } else { 0 });
                    if coded { dd -= sample; y -= dd; sample = y; }
                    let u = sample as u16;
                    if o + 1 < out.len() { out[o] = u as u8; out[o + 1] = (u >> 8) as u8; }
                    o += step;
                }
            } else {
                let coded = modes[c].1 != 24;
                let (mut y, mut sl, mut aa, mut bb) = (0i32, 0i32, 0i32, 0i32);
                if coded && h.len() >= 12 {
                    y = s24(&h[0..]); sl = s24(&h[0..]) - s24(&h[3..]); aa = s24(&h[6..]); bb = s24(&h[9..]);
                }
                for i in 0..count {
                    let mut sample = stored_value(v, modes[c].1, i, 0);
                    if coded { bb -= sample; aa -= bb; sl = -sl - aa; y += sl; sample = y; }
                    let u = ((sample as u32) << truncated_bits) as u32;
                    if o + 2 < out.len() { out[o] = u as u8; out[o + 1] = (u >> 8) as u8; out[o + 2] = (u >> 16) as u8; }
                    o += step;
                }
            }
        }
        frames += count as i64;
        if last { break; }
        at += body;
    }
    (out, frames)
}

#[derive(Default, Clone)]
struct Wave { path: String, frames: i64, channels: i32, bits: i32, rate: f64 }

pub fn time_of(code: i32) -> f64 { 1.000000008813822f64.powi(code) }
pub fn release_decay_rate(decay: i32) -> f64 { 0.01053 * (256 >> decay.clamp(0, 8)) as f64 }

fn dimension_name(t: u8) -> &'static str {
    match t {
        0x83 => "aftertouch", 0x84 => "release trigger", 0x85 => "keyswitch", 0x88 => "smart MIDI",
        0x01 => "mod wheel", 0x02 => "breath", 0x04 => "foot pedal", 0x40 => "sustain pedal",
        0x41 => "portamento", 0x42 => "sostenuto", 0x43 => "soft pedal", _ => "MIDI controller",
    }
}

pub fn instrument_names(path: &str, a: &dyn Access) -> Vec<String> {
    let mut g = Gig::new(a, path);
    if !g.ok { return Vec::new(); }
    g.instruments.iter().enumerate().map(|(i, ins)| {
        let kids = g.f.children(ins);
        let n = info_name(&mut g.f, &kids);
        if n.is_empty() { format!("Instrument {}", i + 1) } else { n }
    }).collect()
}

struct Reader<'a> {
    waves: HashMap<u32, Wave>,
    ext_files: HashMap<u32, File<'a>>,
    compressed: i32, too_large: i32, unreadable: i32, decompressed: i32,
}
pub fn read_instrument(path: &str, a: &dyn Access, index: i32, report: &mut Report) -> Option<Program> {
    let mut g = Gig::new(a, path);
    if !g.ok {
        report.error = "This is not a GigaStudio / DLS file LYNX SHARE can read.".into();
        return None;
    }
    report.instruments = g.instruments.len() as i32;
    if index < 0 || index as usize >= g.instruments.len() {
        report.error = if g.instruments.is_empty() { "The file holds no instrument.".into() } else { "There is no such instrument in the file.".into() };
        return None;
    }
    report.instrument = index;
    let ins = g.instruments[index as usize];
    let ins_kids = g.f.children(&ins);
    let mut program = Program::default();
    program.name = info_name(&mut g.f, &ins_kids);
    if program.name.is_empty() { program.name = format!("Instrument {}", index + 1); }
    report.name = program.name.clone();

    // key switch range from '3ewg'
    let (mut switch_low, mut switch_high) = (-1i32, -1i32);
    if let Some(lart) = find(&ins_kids, K_LIST, K_LART).copied() {
        let lk = g.f.children(&lart);
        if let Some(ewg) = find(&lk, K_3EWG, 0).copied() {
            let b = g.f.body(&ewg, 64);
            let lo = (u8(&b, 10) >> 1) as i32; let hi = u8(&b, 11) as i32;
            if b.len() >= 12 && (lo != 0 || hi != 0) && lo <= hi && hi <= 127 { switch_low = lo; switch_high = hi; }
        }
    }

    let mut reader = Reader { waves: HashMap::new(), ext_files: HashMap::new(), compressed: 0, too_large: 0, unreadable: 0, decompressed: 0 };
    let mut unreachable_switch = 0i32;
    let mut skipped_dims: BTreeMap<String, i32> = BTreeMap::new();
    let (mut filters, mut decay2, mut next_group, mut groups_shared) = (0i32, 0i32, 1i32, 0i32);
    let dim_bits = if g.major > 2 { 8 } else { 5 };

    let regions: Vec<Ck> = match find(&ins_kids, K_LIST, K_LRGN) {
        Some(l) => { let c = *l; g.f.children(&c) }
        None => Vec::new(),
    };
    for rgn in &regions {
        if rgn.id != K_LIST || (rgn.typ != K_RGN && rgn.typ != K_RGN2) { continue; }
        let rk = g.f.children(rgn);
        let (mut low_key, mut high_key, mut low_vel, mut high_vel, mut key_group) = (0i32, 127i32, 0i32, 127i32, 0i32);
        if let Some(h) = find(&rk, K_RGNH, 0).copied() {
            let b = g.f.body(&h, 64);
            low_key = u16(&b, 0) as i32; high_key = u16(&b, 2) as i32;
            low_vel = u16(&b, 4) as i32; high_vel = u16(&b, 6) as i32; key_group = u16(&b, 10) as i32;
        }
        if low_key > 127 || low_key > high_key { continue; }
        high_key = high_key.min(127);
        if low_vel > high_vel || low_vel > 127 { low_vel = 0; high_vel = 127; }
        high_vel = high_vel.min(127);

        let mut drs: Vec<DimRegion> = Vec::new();
        if let Some(prg) = find(&rk, K_LIST, K_3PRG).copied() {
            for ewl in g.f.children(&prg) {
                if ewl.id == K_LIST && ewl.typ == K_3EWL && drs.len() < 256 {
                    let mut d = DimRegion::default();
                    let ek = g.f.children(&ewl);
                    if let Some(w) = find(&ek, K_WSMP, 0).copied() { let b = g.f.body(&w, 4096); read_wsmp(&b, &mut d); }
                    if let Some(e) = find(&ek, K_3EWA, 0).copied() { let b = g.f.body(&e, 4096); read_3ewa(&b, &mut d); }
                    drs.push(d);
                }
            }
        }
        let mut dims: Vec<Dim> = Vec::new();
        let mut skip_region = false;
        if let Some(lnk) = find(&rk, K_3LNK, 0).copied() {
            let b = g.f.body(&lnk, 8192);
            let count = (u32(&b, 0)).min(256) as usize;
            let mut bitpos = 0i32;
            for i in 0..dim_bits {
                let typ = u8(&b, 4 + 8 * i as usize);
                let bits = u8(&b, 5 + 8 * i as usize);
                let mut zones = u8(&b, 8 + 8 * i as usize);
                if typ == 0 || bits == 0 { continue; }
                let bits = bits.min(8);
                if zones == 0 || zones as i32 > (1 << bits) { zones = (1i32 << bits).min(255) as u8; }
                dims.push(Dim { typ, bits, zones, bitpos, definition: i });
                bitpos += bits as i32;
                if bitpos > 8 { break; }
            }
            let table = if g.major > 2 { 68usize } else { 44usize };
            for i in 0..count.min(drs.len()) { drs[i].wave = u32(&b, table + 4 * i); }
            if bitpos > 8 { skip_region = true; }
        } else {
            let mut d = DimRegion::default();
            if let Some(w) = find(&rk, K_WSMP, 0).copied() { let b = g.f.body(&w, 4096); read_wsmp(&b, &mut d); }
            if let Some(l) = find(&rk, K_WLNK, 0).copied() { let b = g.f.body(&l, 64); d.wave = u32(&b, 8); }
            drs = vec![d];
        }
        if drs.is_empty() || skip_region { continue; }

        let vel_dim = dims.iter().rposition(|d| d.typ == 0x82).map(|i| i as i32).unwrap_or(-1);
        let mut group_of: HashMap<i32, i32> = HashMap::new();
        let mut zone_idx = vec![0i32; dims.len()];
        loop {
            let mut idx = 0i32;
            for (i, d) in dims.iter().enumerate() { idx |= zone_idx[i] << d.bitpos; }
            let (mut plays, mut release, mut layer, mut sw_low, mut sw_high) = (true, false, 0i32, -1i32, -1i32);
            for (i, d) in dims.iter().enumerate() {
                let t = d.typ;
                if t == 0x85 && switch_low >= 0 {
                    let keys = switch_high - switch_low + 1;
                    let zones = (d.zones as i32).max(1);
                    let (mut lo, mut hi) = (-1i32, -1i32);
                    for k in 0..keys {
                        if k * zones / keys == zone_idx[i] {
                            if lo < 0 { lo = switch_low + k; }
                            hi = switch_low + k;
                        }
                    }
                    if lo < 0 { plays = false; unreachable_switch += 1; }
                    sw_low = lo; sw_high = hi;
                    continue;
                }
                if t == 0x82 || zone_idx[i] == 0 { continue; }
                if t == 0x81 { layer = zone_idx[i]; }
                else if t == 0x84 && zone_idx[i] == 1 { release = true; }
                else if t != 0x86 && t != 0x87 && t != 0x89 {
                    plays = false;
                    if t != 0x80 { *skipped_dims.entry(dimension_name(t).to_string()).or_insert(0) += 1; }
                }
            }
            let mut alternation = 0i32;
            for d in &dims {
                if d.typ == 0x86 || d.typ == 0x89 { alternation = 1; }
                else if d.typ == 0x87 { alternation = 2; }
            }
            if plays && (idx as usize) < drs.len() {
                let d = drs[idx as usize].clone();
                let mut z = Zone::default();
                z.low_key = low_key; z.high_key = high_key; z.low_vel = low_vel; z.high_vel = high_vel;
                if vel_dim >= 0 {
                    let vd = &dims[vel_dim as usize];
                    let k = zone_idx[vel_dim as usize];
                    let base_idx = idx & !(((1 << vd.bits) - 1) << vd.bitpos);
                    let limit = |kk: i32| -> i32 {
                        let r = &drs[(((base_idx | (kk << vd.bitpos)) as usize)).min(drs.len() - 1)];
                        if g.major > 2 { r.upper[vd.definition as usize] as i32 } else { r.velocity_upper }
                    };
                    let first = &drs[(base_idx as usize).min(drs.len() - 1)];
                    let first_limit = if g.major > 2 { first.upper[vd.definition as usize] as i32 } else { first.velocity_upper };
                    if first_limit != 0 {
                        z.low_vel = if k == 0 { 0 } else { (limit(k - 1) + 1).min(127) };
                        z.high_vel = if k + 1 == vd.zones as i32 { 127 } else { limit(k).clamp(z.low_vel, 127) };
                    } else {
                        let size = (128 / vd.zones as i32).max(1);
                        z.low_vel = k * size;
                        z.high_vel = if k + 1 == vd.zones as i32 { 127 } else { (k + 1) * size - 1 };
                    }
                    z.low_vel = z.low_vel.max(low_vel);
                    z.high_vel = z.high_vel.min(high_vel);
                    if z.low_vel > z.high_vel { plays = false; }
                }
                if plays && d.wave != 0xFFFF_FFFF {
                    let w = load_wave(&mut g, &mut reader, a, d.wave, &d, &program.name);
                    if let Some(w) = w {
                        z.path = w.path.clone();
                        z.name = crate::samplerimport::file_name_of(&w.path);
                        z.root = d.unity.clamp(0, 127);
                        z.fine = d.fine;
                        z.key_track = if d.pitch_track { 100 } else { 0 };
                        z.gain_db = -(d.gain as f64) / 655360.0;
                        z.pan = (d.pan as f64 / 63.0).clamp(-1.0, 1.0);
                        z.frames = w.frames; z.channels = w.channels;
                        z.bits = if w.bits == 16 { 16 } else { 32 };
                        z.rate = w.rate;
                        z.offset = d.start_offset.min((w.frames - 1).max(0));
                        if d.loop_ && d.loop_length > 0 && d.loop_start < w.frames {
                            z.loop_mode = 2; z.loop_start = d.loop_start;
                            z.loop_end = w.frames.min(d.loop_start + d.loop_length);
                        }
                        z.attack = d.attack; z.decay = d.decay1;
                        z.sustain = (d.sustain as f64 / 1000.0).clamp(0.0, 1.0);
                        z.release = d.release;
                        z.exclusive_group = key_group.clamp(0, 255);
                        if release {
                            z.trigger = 1;
                            z.release_decay = release_decay_rate(d.release_trigger_decay);
                            z.loop_mode = 0; z.loop_start = 0; z.loop_end = 0; z.exclusive_group = 0;
                        }
                        if sw_low >= 0 { z.switch_low = sw_low; z.switch_high = sw_high; z.switch_default = switch_low; }
                        if alternation != 0 {
                            let gi = *group_of.entry(layer).or_insert_with(|| {
                                let v = next_group;
                                next_group += 1;
                                if next_group > 99 { next_group = 1; groups_shared += 1; }
                                program.groups.push(Group { index: v, mode: alternation });
                                v
                            });
                            z.alt_group = gi;
                        }
                        if d.filter { filters += 1; }
                        if !d.infinite_sustain { decay2 += 1; }
                        program.zones.push(z);
                    }
                }
            }
            // next combination
            let mut more = false;
            for i in 0..dims.len() {
                zone_idx[i] += 1;
                if zone_idx[i] < dims[i].zones as i32 { more = true; break; }
                zone_idx[i] = 0;
            }
            if !more { break; }
        }
    }

    let s = &mut report.skipped;
    if unreachable_switch > 0 { s.push(format!("{unreachable_switch} keyswitch zone(s) that no switch key reaches (the instrument's switch range is shorter)")); }
    for (name, count) in &skipped_dims { s.push(format!("{count} {name} dimension zone(s): only the zone a plain note plays was imported")); }
    if reader.compressed > 0 { s.push(format!("{} compressed sample(s) whose data could not be decoded (a damaged stream or an unknown mode)", reader.compressed)); }
    if reader.too_large > 0 { s.push(format!("{} sample(s) larger than 512 MB", reader.too_large)); }
    if reader.unreadable > 0 { s.push(format!("{} sample(s) that could not be read (missing extension file, unknown format)", reader.unreadable)); }
    if filters > 0 { s.push(format!("filters of {filters} zone(s) (DirectWave's filters are left off)")); }
    if decay2 > 0 { s.push(format!("the second decay stage of {decay2} zone(s) (DirectWave holds the sustain level)")); }
    if groups_shared > 0 { s.push("more than 99 round-robin groups: some regions share an alternation counter".into()); }
    s.push("not converted: LFOs, pitch and filter envelopes, velocity curves, crossfades, the instrument's scripts".into());
    if program.zones.is_empty() && report.error.is_empty() { report.error = "No zone of this instrument could be imported.".into(); }
    Some(program)
}

fn find_wave_chunk(f: &mut File, wvpl: Ck, offset: u64) -> Option<Ck> {
    let start = wvpl.data;
    let end = wvpl.data + wvpl.size;
    for at in [start.wrapping_add(offset), start.wrapping_add(offset).wrapping_sub(12)] {
        if at >= start && at < end {
            if let Some(c) = f.chunk_at(at, end) {
                if c.id == K_LIST && c.typ == K_WAVE { return Some(c); }
            }
        }
    }
    None
}

fn load_wave<'a>(g: &mut Gig<'a>, reader: &mut Reader<'a>, a: &'a dyn Access, index: u32, d: &DimRegion, base: &str) -> Option<Wave> {
    if let Some(w) = reader.waves.get(&index) {
        return if w.path.is_empty() { None } else { Some(w.clone()) };
    }
    let fail = |reader: &mut Reader| -> Option<Wave> { reader.unreadable += 1; reader.waves.insert(index, Wave::default()); None };
    if index as usize >= g.pool.len() { return fail(reader); }
    let (hi, lo) = g.pool[index as usize];
    // resolve the owning file + its wave pool list
    let big_file = g.f.length >> 31 != 0;
    // We read through a fresh File handle on the same path when the pool is local; extension files get their own.
    // To keep lifetimes simple, work on cloned (path, wvpl) coordinates and use standalone reads.
    let (file_path, wvpl, offset): (String, Option<Ck>, u64) = if big_file {
        (g.f.path.clone(), g.wvpl, (lo as u64) | ((hi as u64) << 32))
    } else if hi == 0 {
        (g.f.path.clone(), g.wvpl, lo as u64)
    } else {
        if hi as usize > g.extension_files.len() { return fail(reader); }
        if !reader.ext_files.contains_key(&hi) {
            let sep = g.f.path.rfind(['\\', '/']);
            let folder = match sep { Some(i) => &g.f.path[..=i], None => "" };
            let p = format!("{folder}{}", g.extension_files[(hi - 1) as usize]);
            reader.ext_files.insert(hi, File::new(a, &p));
        }
        // find the wvpl in the extension file
        let mut found: Option<Ck> = None;
        if let Some(ef) = reader.ext_files.get_mut(&hi) {
            if let Some(top) = ef.chunk_at(0, ef.length) {
                if top.id == K_RIFF {
                    for c in ef.children(&top) {
                        if c.id == K_LIST && (c.typ == K_WVPL || c.typ == K_DWPL) { found = Some(c); }
                    }
                }
            }
        }
        let p = reader.ext_files.get(&hi).map(|f| f.path.clone()).unwrap_or_default();
        (p, found, lo as u64)
    };
    let wvpl = wvpl?;
    // open a File on file_path for reading (main file reuses g.f when same path)
    let wave_ck = if file_path == g.f.path {
        find_wave_chunk(&mut g.f, wvpl, offset)
    } else {
        let mut probe_main = File::new(a, &file_path);
        find_wave_chunk(&mut probe_main, wvpl, offset)
    };
    let wl = wave_ck?;
    // read the wave's children from the owning file
    let mut f2;
    let fref: &mut File = if file_path == g.f.path { &mut g.f } else { f2 = File::new(a, &file_path); &mut f2 };
    let kids = fref.children(&wl);
    let fmtc = find(&kids, K_FMT, 0).copied();
    let datac = find(&kids, K_DATA, 0).copied();
    let ewavc = find(&kids, K_EWAV, 0).copied();
    let (fmtc, datac) = match (fmtc, datac) { (Some(x), Some(y)) => (x, y), _ => return fail(reader) };
    let fb = fref.body(&fmtc, 64);
    let tag = u16(&fb, 0);
    let channels = u16(&fb, 2) as i32;
    let rate = u32(&fb, 4) as f64;
    let bits = u16(&fb, 14) as i32;
    let block = (channels * bits / 8).max(0);
    if tag != 1 || !(1..=2).contains(&channels) || !(bits == 8 || bits == 16 || bits == 24) || !(1000.0..=384000.0).contains(&rate) || block == 0 {
        return fail(reader);
    }
    if datac.size as usize > MAX_SAMPLE_BYTES { reader.too_large += 1; reader.waves.insert(index, Wave::default()); return None; }
    let mut frames = (datac.size / block as u64) as i64;
    let mut pcm = fref.read(datac.data, datac.size as usize);
    if pcm.len() as u64 != datac.size { return fail(reader); }
    if let Some(ew) = ewavc {
        let eb = fref.body(&ew, 128);
        let mut truncated = 0;
        if u32(&eb, 0) > 2 && bits == 24 { truncated = u32(&eb, if channels == 2 { 84 } else { 64 }).min(23) as i32; }
        if bits == 8 { reader.compressed += 1; reader.waves.insert(index, Wave::default()); return None; }
        let (decoded, dframes) = decompress(&pcm, channels, bits, truncated, MAX_SAMPLE_BYTES);
        if decoded.is_empty() { reader.compressed += 1; reader.waves.insert(index, Wave::default()); return None; }
        reader.decompressed += 1;
        pcm = decoded; frames = dframes;
    }
    if bits == 8 { for s in &mut pcm { *s ^= 0x80; } }
    let mut name = String::new();
    if let Some(info) = find(&kids, K_LIST, K_INFO).copied() {
        let ik = fref.children(&info);
        if let Some(inam) = find(&ik, K_INAM, 0).copied() { name = text(fref.body(&inam, 256)); }
    }
    if name.is_empty() { name = format!("{base} {}", index + 1); }
    let wav = wav_file(&pcm, channels, bits, rate, if d.loop_ { d.loop_start } else { -1 },
                       if d.loop_ { d.loop_start + d.loop_length } else { -1 }, d.unity);
    let mut w = Wave { path: String::new(), frames, channels, bits, rate };
    if !wav.is_empty() { w.path = a.save_wav(&wav, &name); }
    if w.path.is_empty() { reader.unreadable += 1; }
    let out = if w.path.is_empty() { None } else { Some(w.clone()) };
    reader.waves.insert(index, w);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samplerimport::Zone as MZone;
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

    // byte builders mirroring tests/Formats190iiTests.inc
    struct B { b: Vec<u8> }
    impl B {
        fn new() -> Self { Self { b: Vec::new() } }
        fn u8(&mut self, v: u8) { self.b.push(v); }
        fn u16(&mut self, v: u16) { self.b.extend_from_slice(&v.to_le_bytes()); }
        fn u32(&mut self, v: u32) { self.b.extend_from_slice(&v.to_le_bytes()); }
        fn str(&mut self, s: &str) { self.b.extend_from_slice(s.as_bytes()); }
        fn add(&mut self, v: &[u8]) { self.b.extend_from_slice(v); }
    }
    fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut o = B::new(); o.add(id); o.u32(body.len() as u32); o.add(body);
        if body.len() & 1 == 1 { o.u8(0); }
        o.b
    }
    fn riff_list(id: &[u8; 4], typ: &[u8; 4], kids: &[Vec<u8>]) -> Vec<u8> {
        let mut body = B::new(); body.add(typ);
        for k in kids { body.add(k); }
        riff_chunk(id, &body.b)
    }
    fn wsmp(unity: u16, fine: i16, gain: i32, loop_start: i32, loop_len: u32) -> Vec<u8> {
        let mut o = B::new();
        let header = if loop_start >= 0 { 36 } else { 20 };
        o.u32(header); o.u16(unity); o.u16(fine as u16); o.u32(gain as u32); o.u32(0);
        o.u32(if loop_start >= 0 { 1 } else { 0 });
        if loop_start >= 0 {
            o.u32(16); o.u32(0);
            while o.b.len() < header as usize + 8 { o.u8(0); } // readWsmp reads the loop at header + 8
            o.u32(loop_start as u32); o.u32(loop_len);
        }
        riff_chunk(b"wsmp", &o.b)
    }
    fn ewa(attack: i32, decay: i32, sustain: u16, release: i32, pan: u8) -> Vec<u8> {
        let mut b = vec![0u8; 148];
        let put32 = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put32(&mut b, 0, 148); put32(&mut b, 28, attack); put32(&mut b, 32, decay);
        b[38] = sustain as u8; b[39] = (sustain >> 8) as u8;
        put32(&mut b, 40, release);
        put32(&mut b, 80, 0x7FFF_FFFF);
        b[109] = pan;
        riff_chunk(b"3ewa", &b)
    }
    fn ewl(sampler: &[u8], params: &[u8]) -> Vec<u8> { riff_list(b"LIST", b"3ewl", &[sampler.to_vec(), params.to_vec()]) }
    fn info(name: &str) -> Vec<u8> {
        let mut s = name.as_bytes().to_vec(); s.push(0);
        riff_list(b"LIST", b"INFO", &[riff_chunk(b"INAM", &s)])
    }
    fn rgnh(lk: u16, hk: u16, lv: u16, hv: u16, kg: u16) -> Vec<u8> {
        let mut o = B::new();
        o.u16(lk); o.u16(hk); o.u16(lv); o.u16(hv); o.u16(0); o.u16(kg);
        riff_chunk(b"rgnh", &o.b)
    }
    fn lnk(dims: &[(u8, u8, u8)], waves: &[u32]) -> Vec<u8> {
        let mut o = B::new();
        o.u32(waves.len() as u32);
        let mut pos = 0u8;
        for i in 0..8 {
            if i < dims.len() {
                o.u8(dims[i].0); o.u8(dims[i].1); o.u8(pos); o.u8(0); o.u8(dims[i].2); o.u8(0); o.u8(0); o.u8(0);
                pos = pos.wrapping_add(dims[i].1);
            } else { for _ in 0..8 { o.u8(0); } }
        }
        // pad to '3lnk' gig2 table offset 44
        while o.b.len() < 44 { o.u8(0); }
        for w in waves { o.u32(*w); }
        riff_chunk(b"3lnk", &o.b)
    }
    fn fmt_chunk(ch: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut o = B::new();
        o.u16(1); o.u16(ch); o.u32(rate); o.u32(rate * ch as u32 * bits as u32 / 8);
        o.u16(ch * bits / 8); o.u16(bits);
        riff_chunk(b"fmt ", &o.b)
    }
    fn gig_file() -> Vec<u8> {
        // one wave: 100 frames mono16 in wvpl; ptbl offset patched after assembly
        let mut pcm = B::new();
        for i in 0..100i16 { pcm.add(&(i * 37 % 2000 - 1000i16).to_le_bytes()); }
        let wave = riff_list(b"LIST", b"wave", &[fmt_chunk(1, 44100, 16), riff_chunk(b"data", &pcm.b)]);
        let wvpl = riff_list(b"LIST", b"wvpl", &[wave]);
        // instrument: one region, one dim region, wave 0
        let dr = ewl(&wsmp(60, 5, 0, 10, 50), &ewa(0, 0, 800, 0, 63));
        let prg = riff_list(b"LIST", b"3prg", &[dr]);
        let lnk = lnk(&[], &[0]);
        let rgn = riff_list(b"LIST", b"rgn2", &[rgnh(0, 127, 0, 127, 0), lnk, prg]);
        let lrgn = riff_list(b"LIST", b"lrgn", &[rgn]);
        let ins = riff_list(b"LIST", b"ins ", &[info("Grand"), lrgn]);
        let lins = riff_list(b"LIST", b"lins", &[ins]);
        let mut vers = B::new(); vers.u32(0x00020000); vers.u32(0); // bytes 2..3 major -> fix below
        let vers_chunk = riff_chunk(b"vers", &vers.b);
        // ptbl: header 8 (count at 4), entry = offset of wave list data (start+offset must land on LIST header)
        // wvpl body starts after "LIST"+size+type header (12 bytes) then wave LIST header.
        let mut ptbl_body = B::new();
        ptbl_body.u32(8); ptbl_body.u32(1); ptbl_body.u32(0); // offset patched in second pass
        let ptbl_chunk = riff_chunk(b"ptbl", &ptbl_body.b);
        let mut top = B::new();
        top.str("RIFF"); top.u32(0); top.str("DLS ");
        top.add(&vers_chunk); top.add(&ptbl_chunk); top.add(&lins);
        let wvpl_start = top.b.len();
        top.add(&wvpl);
        // offset in ptbl: our waveAt tries start+offset and start+offset-12 where start = wvpl data (after type).
        // data begins at header+12; set offset 0 -> points at wave LIST. ptbl entry sits at: 12(RIFF hdr) + vers + 8(ptbl hdr) + 8
        let total = top.b.len() as u32 - 8;
        top.b[4..8].copy_from_slice(&total.to_le_bytes());
        // vers major: bytes 2..3 of body = u16 2
        let vers_at = 12 + 8; // RIFF header (12) + chunk header (8)
        top.b[vers_at + 2] = 2; top.b[vers_at + 3] = 0;
        let _ = wvpl_start;
        // ptbl body (offset entry) position: 12 + vers_chunk.len() + 8 + 8
        let entry_at = 12 + vers_chunk.len() + 8 + 8;
        top.b[entry_at..entry_at + 4].copy_from_slice(&0u32.to_le_bytes());
        top.b
    }

    #[test]
    fn reads_one_instrument_zone() {
        let m = Mem { files: RefCell::new(HashMap::new()), saved: RefCell::new(0) };
        m.files.borrow_mut().insert("/x.gig".into(), gig_file());
        assert_eq!(instrument_names("/x.gig", &m), vec!["Grand".to_string()]);
        let mut rep = Report::default();
        let prog = read_instrument("/x.gig", &m, 0, &mut rep).expect("program");
        assert_eq!(prog.name, "Grand");
        assert_eq!(prog.zones.len(), 1);
        let z = &prog.zones[0];
        assert_eq!((z.root, z.fine, z.frames, z.loop_mode, z.loop_start, z.loop_end), (60, 5, 100, 2, 10, 60));
        assert!((z.sustain - 0.8).abs() < 1e-9);
        assert_eq!(rep.instruments, 1);
        // truncated / junk never panics
        for n in [0usize, 5, 40, 100] {
            m.files.borrow_mut().insert("/y.gig".into(), gig_file()[..n.min(gig_file().len())].to_vec());
            let mut r = Report::default();
            let _ = read_instrument("/y.gig", &m, 0, &mut r);
            let _ = instrument_names("/y.gig", &m);
        }
        m.files.borrow_mut().insert("/z.gig".into(), b"not a gig at all".to_vec());
        let mut r = Report::default();
        assert!(read_instrument("/z.gig", &m, 0, &mut r).is_none());
        assert!(!r.error.is_empty());
    }

    #[test]
    fn decompress_plain_and_codec_modes() {
        // mode 0 (16-bit): raw values, one full frame is 2048 frames; use a short final frame
        let vals: Vec<i16> = (0..10).map(|i| (i * 11 - 50) as i16).collect();
        let mut data = vec![0u8];
        for v in &vals { data.extend_from_slice(&v.to_le_bytes()); }
        let (out, frames) = decompress(&data, 1, 16, 0, 1 << 20);
        assert_eq!(frames, 10);
        assert_eq!(out.len(), 20);
        assert_eq!(out[0..2], vals[0].to_le_bytes());
        // mode 1 (8-bit coded): header y,d then residuals; coded sample = y - d cumulative reconstruction in C++
        let mut data = vec![1u8];
        data.extend_from_slice(&1000i16.to_le_bytes()); data.extend_from_slice(&0i16.to_le_bytes());
        data.extend_from_slice(&[255u8]); // residual -1 -> d=1, y=999
        let (out, frames) = decompress(&data, 1, 16, 0, 1 << 20);
        assert_eq!(frames, 1);
        assert_eq!(out[0..2], 999i16.to_le_bytes());
        // unknown mode -> empty, no panic
        assert!(decompress(&[9, 1, 2, 3], 1, 16, 0, 1024).0.is_empty());
        assert_eq!(time_of(0), 1.0);
        assert!((release_decay_rate(0) - 0.01053 * 256.0).abs() < 1e-12);
        let _ = MZone::default();
    }

    #[test]
    fn mode_tables_match_the_cpp() {
        // core/GigFile.cpp modeInfo: 16-bit has modes 0 / 1 only; 24-bit has 2..5.
        assert_eq!(mode_info(0, 16), Some((0, 16, 4096)));
        assert_eq!(mode_info(1, 16), Some((4, 8, 2048)));
        assert_eq!(mode_info(2, 16), None);
        assert_eq!(mode_info(0, 24), None);
        assert_eq!(mode_info(2, 24), Some((0, 24, 768)));
        assert_eq!(mode_info(3, 24), Some((12, 16, 512)));
        assert_eq!(mode_info(4, 24), Some((12, 12, 384)));
        assert_eq!(mode_info(5, 24), Some((12, 8, 256)));
        assert_eq!(mode_info(6, 24), None);
        assert_eq!(mode_info(1, 8), None);
    }

    #[test]
    fn stored_values_match_the_cpp_readers() {
        // 8-bit signed
        assert_eq!(stored_value(&[0xFF], 8, 0, 0), -1);
        assert_eq!(stored_value(&[1, 2, 3], 8, 2, 1), 3);
        // 16-bit little-endian signed, packed and strided
        assert_eq!(stored_value(&[0x34, 0x12], 16, 0, 0), 0x1234);
        assert_eq!(stored_value(&[0x00, 0x80], 16, 0, 0), -32768);
        assert_eq!(stored_value(&[0, 0, 1, 0], 16, 1, 2), 1);
        // 24-bit signed
        assert_eq!(stored_value(&[0xFF, 0xFF, 0xFF], 24, 0, 0), -1);
        assert_eq!(stored_value(&[0x00, 0x00, 0x80], 24, 0, 0), -8388608);
        // 12-bit packed pairs: low nibble first, sign-extended
        let p = [0xAB, 0xCD, 0xEF];
        assert_eq!(stored_value(&p, 12, 0, 0), 0xDAB - 0x1000);
        assert_eq!(stored_value(&p, 12, 1, 0), 0xEFC - 0x1000);
        // unknown width reads 0
        assert_eq!(stored_value(&[1, 2, 3], 7, 0, 0), 0);
        // a planar block pads an odd 12-bit count to a whole 3-byte pair
        assert_eq!(block_bytes(12, 3), 6);
        assert_eq!(block_bytes(12, 4), 6);
        assert_eq!(block_bytes(16, 3), 6);
        assert_eq!(block_bytes(24, 2), 6);
        assert_eq!(block_bytes(8, 3), 3);
    }

    #[test]
    fn decompress_rejects_damaged_streams_and_bounds_output() {
        // only 1 / 2 channels and 16 / 24 bits, truncated bits 0..23
        assert!(decompress(&[0, 0, 0], 0, 16, 0, 1024).0.is_empty());
        assert!(decompress(&[0, 0, 0], 3, 16, 0, 1024).0.is_empty());
        assert!(decompress(&[0], 1, 8, 0, 1024).0.is_empty());
        assert!(decompress(&[0], 1, 16, -1, 1024).0.is_empty());
        assert!(decompress(&[0], 1, 16, 24, 1024).0.is_empty());
        // a 16-bit stream cannot use a 24-bit mode
        assert!(decompress(&[2, 1, 2, 3], 1, 16, 0, 1024).0.is_empty());
        // a coded mode with a cut header produces nothing
        let (out, frames) = decompress(&[1, 0, 0], 1, 16, 0, 1024);
        assert!(out.is_empty() && frames == 0);
        // a short last frame: count = (remaining - headers) * 8 / width
        let (out, frames) = decompress(&[0, 1, 0, 2, 0], 1, 16, 0, 1024);
        assert_eq!(frames, 2);
        assert_eq!(out.len(), 4);
        // the max_bytes cap is exact: one byte less drops the whole stream
        let (out, frames) = decompress(&[0, 1, 0, 2, 0], 1, 16, 0, 4);
        assert_eq!((out.len(), frames), (4, 2));
        assert!(decompress(&[0, 1, 0, 2, 0], 1, 16, 0, 3).0.is_empty());
    }

    #[test]
    fn time_and_release_helpers_match_the_cpp() {
        assert_eq!(time_of(0), 1.0);
        assert_eq!(time_of(1), 1.000000008813822);
        // releaseDecayRate halves with every decay step, clamped to 0..8
        for d in 0..=8 {
            assert!((release_decay_rate(d) - 0.01053 * (256 >> d) as f64).abs() < 1e-15, "{d}");
        }
        assert_eq!(release_decay_rate(-5), release_decay_rate(0));
        assert_eq!(release_decay_rate(99), release_decay_rate(8));
    }
}
