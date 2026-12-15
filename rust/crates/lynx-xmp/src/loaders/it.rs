//! IT (Impulse Tracker) loader, ported from `src/loaders/it_load.c` and
//! `src/loaders/itsex.c` (the compressed sample unpacker).

use crate::module::*;

fn u16le(b: &[u8], o: usize) -> u16 {
    if o + 2 > b.len() { return 0; }
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    if o + 4 > b.len() { return 0; }
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).trim_end().to_string()
}

pub fn test(b: &[u8]) -> bool {
    b.len() > 4 && &b[0..4] == b"IMPM"
}

// --- itsex: the IT 2.14/2.15 sample decompressor ------------------------------------------------

struct BitStream<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u32,
    num_bits: u32,
    block_left: usize,
    block: Vec<u8>,
    block_pos: usize,
    err: bool,
}

impl<'a> BitStream<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bits: 0, num_bits: 0, block_left: 0, block: Vec::new(), block_pos: 0, err: false }
    }
    fn init_block(&mut self) -> bool {
        if self.pos + 2 > self.data.len() {
            self.err = true;
            return false;
        }
        let len = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]) as usize;
        self.pos += 2;
        let avail = self.data.len().saturating_sub(self.pos).min(len);
        self.block = self.data[self.pos..self.pos + avail].to_vec();
        self.block.resize((len + 3) & !3, 0);
        self.pos += len;
        self.block_pos = 0;
        self.block_left = len;
        self.bits = 0;
        self.num_bits = 0;
        self.err = avail < len;
        !self.err
    }
    fn read_bits(&mut self, n: u32) -> u32 {
        let mut ret = 0u32;
        let mut offset = 0u32;
        let mut n = n;
        while n > 0 && offset < 32 {
            if self.num_bits == 0 {
                if self.block_left == 0 {
                    self.err = true;
                    return 0;
                }
                let mut v = 0u32;
                for i in 0..4 {
                    if i < self.block_left.min(4) {
                        v |= (self.block[self.block_pos + i] as u32) << (8 * i);
                    }
                }
                let used = self.block_left.min(4);
                self.block_pos += 4;
                self.block_left -= used;
                self.bits = v;
                self.num_bits = (used * 8) as u32;
            }
            let take = n.min(self.num_bits).min(32 - offset);
            let mask = if take >= 32 { u32::MAX } else { (1u32 << take) - 1 };
            ret |= (self.bits & mask) << offset;
            self.bits >>= take;
            self.num_bits -= take;
            offset += take;
            n -= take;
        }
        ret
    }
}

fn itsex8(data: &[u8], len: usize, it215: bool) -> Option<Vec<i16>> {
    let mut out = vec![0i16; len];
    let mut bs = BitStream::new(data);
    let mut block_count = 0usize;
    let mut left: u8 = 0;
    let mut temp: u8 = 0;
    let mut temp2: u8 = 0;
    let mut done = 0usize;
    while done < len {
        if block_count == 0 {
            block_count = 0x8000;
            left = 9;
            temp = 0;
            temp2 = 0;
            if !bs.init_block() {
                return None;
            }
        }
        let d = block_count.min(len - done);
        let mut pos = 0usize;
        while pos < d {
            if left == 0 || left > 32 { return None; }
            let mut bits = bs.read_bits(left as u32);
            if bs.err {
                return None;
            }
            let mut next = false;
            if left < 7 {
                let i = 1u32 << (left - 1);
                if i != bits {
                    // unpack byte
                } else {
                    bits = (bs.read_bits(3) + 1) & 0xff;
                    if bs.err {
                        return None;
                    }
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    next = true;
                }
            } else if left < 9 {
                let i = (0xffu32 >> (9 - left)) + 4;
                let j = i - 8;
                if bits > j && bits <= i {
                    bits -= j;
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    next = true;
                }
            } else if left < 10 {
                if bits >= 256 {
                    left = ((bits + 1) & 0xff) as u8;
                    next = true;
                }
            } else {
                next = true; // skip_byte
            }
            if !next {
                let v = if left < 8 {
                    let shift = 8 - left;
                    let mut v = bits as u8;
                    v = ((v as i8) << shift >> shift) as u8;
                    v
                } else {
                    bits as u8
                };
                let v = v.wrapping_add(temp);
                temp = v;
                temp2 = temp2.wrapping_add(temp);
                out[done + pos] = ((if it215 { temp2 } else { temp }) as i8 as i16) << 8;
            }
            pos += 1;
        }
        block_count -= d;
        done += d;
    }
    Some(out)
}

fn itsex16(data: &[u8], len: usize, it215: bool) -> Option<Vec<i16>> {
    let mut out = vec![0i16; len];
    let mut bs = BitStream::new(data);
    let mut block_count = 0usize;
    let mut left: u8 = 0;
    let mut temp: i16 = 0;
    let mut temp2: i16 = 0;
    let mut done = 0usize;
    while done < len {
        if block_count == 0 {
            block_count = 0x4000;
            left = 17;
            temp = 0;
            temp2 = 0;
            if !bs.init_block() {
                return None;
            }
        }
        let d = block_count.min(len - done);
        let mut pos = 0usize;
        while pos < d {
            if left == 0 || left > 32 { return None; }
            let mut bits = bs.read_bits(left as u32);
            if bs.err {
                return None;
            }
            let mut next = false;
            if left < 7 {
                let i = 1u32 << (left - 1);
                if i == bits {
                    bits = bs.read_bits(4) + 1;
                    if bs.err {
                        return None;
                    }
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    next = true;
                }
            } else if left < 17 {
                let i = (0xffffu32 >> (17 - left)) + 8;
                let j = (i - 16) & 0xffff;
                if bits > j && bits <= (i & 0xffff) {
                    bits -= j;
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    next = true;
                }
            } else if left < 18 {
                if bits >= 0x10000 {
                    left = ((bits + 1) & 0xff) as u8;
                    next = true;
                }
            } else {
                next = true;
            }
            if !next {
                let v = if left < 16 {
                    let shift = 16 - left;
                    ((bits as u16) << shift >> shift) as i16
                } else {
                    bits as i16
                };
                let v = v.wrapping_add(temp);
                temp = v;
                temp2 = temp2.wrapping_add(temp);
                out[done + pos] = if it215 { temp2 } else { temp };
            }
            pos += 1;
        }
        block_count -= d;
        done += d;
    }
    Some(out)
}

/// One IT MIDI macro string: bytes up to the first NUL (the C loader also
/// forces index 31 to NUL, so at most 31 chars survive).
fn macro_str(b: &[u8], o: usize) -> Vec<u8> {
    let slice = b.get(o..o + 31).unwrap_or(&[]);
    let n = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    slice[..n].to_vec()
}

fn parse_midi_config(b: &[u8], mut pos: usize) -> Option<MidiConfig> {
    let mut cfg = MidiConfig::default();
    for m in cfg.param.iter_mut() {
        *m = macro_str(b, pos);
        pos += 32;
    }
    for m in cfg.fixed.iter_mut() {
        *m = macro_str(b, pos);
        pos += 32;
    }
    Some(cfg)
}

// --- loader ------------------------------------------------------------------------------------

pub fn load(b: &[u8]) -> Option<Module> {
    if !test(b) {
        return None;
    }
    if b.len() < 192 {
        return None;
    }
    let mut m = Module::default();
    m.format = Format::It;
    m.name = cstr(&b[4..30]);
    let ordnum = (u16le(b, 32) as usize).min(256);
    let insnum = (u16le(b, 34) as usize).min(255);
    let smpnum = (u16le(b, 36) as usize).min(4096);
    let patnum = (u16le(b, 38) as usize).min(256);
    let flags = u16le(b, 44);
    let special = u16le(b, 46);
    m.gvolbase = 128;
    m.gvol = b[48].min(128) as i32;
    let mv = b[49] as i32;
    m.spd = b[50].max(1) as i32;
    m.bpm = b[51].max(1) as i32;
    m.c4rate = 8363.0;
    m.period_mode = if flags & 8 != 0 { PeriodMode::Linear } else { PeriodMode::Amiga };
    m.linear = flags & 8 != 0;
    m.volbase = 64;
    m.chn = 64;
    let stereo = flags & 1 != 0;
    for i in 0..64 {
        let raw = if b.len() > 64 + i { b[64 + i] as i32 } else { 32 };
        let pan = raw & 0x7f;
        m.chan_surround[i] = pan == 100;
        m.chan_mute[i] = raw & 0x80 != 0;
        m.chan_pan[i] = if stereo { (pan * 128 / 32).min(255) } else { 128 };
        m.chan_vol[i] = if b.len() > 128 + i { (b[128 + i] as i32).min(64) } else { 64 };
    }

    let mut pos = 192;
    m.ord = Vec::new();
    for _ in 0..ordnum {
        let o = b.get(pos).copied().unwrap_or(0xff);
        pos += 1;
        if o == 0xff {
            break;
        }
        if o == 0xfe {
            continue;
        }
        m.ord.push(o as usize);
    }
    m.len = m.ord.len();
    let ins_ptr: Vec<usize> = (0..insnum).map(|i| u32le(b, pos + i * 4) as usize).collect();
    pos += insnum * 4;
    let smp_ptr: Vec<usize> = (0..smpnum).map(|i| u32le(b, pos + i * 4) as usize).collect();
    pos += smpnum * 4;
    let pat_ptr: Vec<usize> = (0..patnum).map(|i| u32le(b, pos + i * 4) as usize).collect();
    pos += patnum * 4;
    // Edit history (special & IT_EDIT_HISTORY): a u16 count of 8-byte
    // records follows the pointer arrays (it_load.c).
    if special & 0x02 != 0 {
        let skip = u16le(b, pos) as usize * 8;
        pos += 2 + skip;
    }
    // MIDI macro configuration (flags & IT_MIDI_CONFIG or special &
    // IT_SPEC_MIDICFG): 9 skipped global macros, 16 SFx (parameterized)
    // macros, then 128 Zxx (fixed) macros, 32 bytes each.
    if flags & 0x80 != 0 || special & 0x08 != 0 {
        if let Some(cfg) = parse_midi_config(b, pos + 9 * 32) {
            m.midi = Some(cfg);
        }
    }

    // samples
    for (si, &sp) in smp_ptr.iter().enumerate() {
        let mut smp = Sample::default();
        let mut flags = 0u8;
        let mut convert = 0u8;
        let mut data_len = 0usize;
        let mut data_ptr = 0usize;
        let mut c5spd = 8363u32;
        if sp + 80 <= b.len() && &b[sp..sp + 4] == b"IMPS" {
            // C ish.gvl = buf[17], sub->gvl = MIN(ish.gvl, 64).
            smp.gvl = (b[sp + 17] as i32).min(64);
            flags = b[sp + 18];
            smp.vol = (b[sp + 19] as i32 * 64 / 64).min(64);
            smp.name = cstr(&b[sp + 20..sp + 46]);
            convert = b[sp + 46];
            let dfp = b[sp + 47];
            smp.pan = if dfp & 0x80 != 0 { (dfp as i32 & 0x7f) * 4 } else { 128 };
            data_len = u32le(b, sp + 48) as usize;
            smp.lps = u32le(b, sp + 52) as usize;
            smp.lpe = u32le(b, sp + 56) as usize;
            c5spd = u32le(b, sp + 60).max(1);
            data_ptr = u32le(b, sp + 72) as usize;
            if flags & 0x10 != 0 {
                smp.flg |= SMP_LOOP;
            }
            if flags & 0x40 != 0 {
                smp.flg |= SMP_BIDIR;
            }
            if flags & 0x02 != 0 {
                smp.flg |= SMP_16BIT;
            }
        }
        smp.c5spd = c5spd;
        smp.len = data_len;
        let bits16 = flags & 0x02 != 0;
        let stereo = flags & 0x04 != 0;
        let compressed = flags & 0x08 != 0;
        let data_len = data_len.min(16 * 1024 * 1024).min(b.len().saturating_sub(data_ptr).saturating_mul(16) + 1024);
        let frames = if stereo { data_len / 2 } else { data_len };
        let mut raw: Vec<i16> = Vec::new();
        if flags & 0x01 != 0 && data_len > 0 && data_ptr < b.len() {
            let src = &b[data_ptr..];
            if compressed {
                let it215 = u16le(b, 42) == 0x0215;
                let dec = if bits16 { itsex16(src, frames, it215) } else { itsex8(src, frames, it215) };
                if let Some(d) = dec {
                    raw = d;
                }
            } else if bits16 {
                let n = src.len().min(data_len * 2) / 2;
                for i in 0..n {
                    let v = i16::from_le_bytes([src[i * 2], src[i * 2 + 1]]);
                    raw.push(if convert & 1 != 0 { v } else { (v as u16 ^ 0x8000) as i16 });
                }
            } else {
                let n = src.len().min(data_len);
                for i in 0..n {
                    let v = src[i];
                    raw.push(((if convert & 1 != 0 { v } else { v ^ 0x80 }) as i8 as i16) << 8);
                }
            }
        }
        if stereo {
            let d = std::mem::take(&mut raw);
            raw = d.chunks_exact(2).map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect();
        }
        smp.data = raw;
        smp.len = smp.data.len();
        if smp.lpe > smp.len {
            smp.lpe = smp.len;
        }
        if smp.lps >= smp.len {
            smp.lps = 0;
            smp.flg &= !SMP_LOOP;
        }
        let _ = si;
        m.samples.push(smp);
    }

    // instruments: v2 headers (cmwt >= 0x200) or v1 headers, per it_load.c
    let use_inst = flags & 4 != 0;
    if use_inst && insnum > 0 {
        let cmwt = u16le(b, 42);
        for &ip in &ins_ptr {
            let mut ins = Instrument::default();
            ins.map = [-1; MAX_KEYS];
            ins.vol = 64;
            if ip + 58 > b.len() || &b[ip..ip + 4] != b"IMPI" {
                m.instruments.push(ins);
                continue;
            }
            ins.name = cstr(&b[ip + 32..ip + 58]);
            let keys_at = ip + 64;
            if cmwt >= 0x200 {
                // v2: nna/dct/dca at 17..19, fadeout u16 at 20, gbv 24, dfp 25, ifc/ifr 58/59
                ins.nna = b[ip + 17] as i32;
                ins.dct = b[ip + 18] as i32;
                ins.dca = [0, 2, 3, 3][(b[ip + 19] as usize).min(3)];
                ins.rls = (u16le(b, ip + 20) as i32) << 6;
                ins.vol = (b[ip + 24] as i32).min(128) >> 1;
                ins.dfp = if b[ip + 25] & 0x80 != 0 { -1 } else { (b[ip + 25] as i32) * 4 };
                ins.ifc = b[ip + 58] as i32;
                ins.ifr = b[ip + 59] as i32;
                // rv/rp at 26/27 (C i2h.rv/rp): sub->rvv = (rp<<8)|rv for every zone.
                ins.rvv = ((b[ip + 27] as i32) << 8) | b[ip + 26] as i32;
                // envelopes at ip+304: volume, pan, pitch/filter, 82 bytes each
                let mut fei_is_filter = false;
                for (k, env) in [0usize, 1, 2].into_iter().enumerate() {
                    let o = ip + 304 + env * 82;
                    if o + 82 > b.len() {
                        break;
                    }
                    let raw_flg = b[o];
                    let mut flg = 0u32;
                    if raw_flg & 1 != 0 { flg |= ENV_ON; }
                    if raw_flg & 2 != 0 { flg |= ENV_LOOP; }
                    if raw_flg & 4 != 0 { flg |= ENV_SUS | ENV_SLOOP; }
                    if raw_flg & 8 != 0 { flg |= ENV_CARRY; }
                    if k == 2 && raw_flg & 0x80 != 0 { flg |= ENV_FLT; fei_is_filter = true; }
                    let num = (b[o + 1] as usize).min(25);
                    let mut e = Envelope { flg, npt: if flg & ENV_ON != 0 && num == 0 { 1 } else { num.min(MAX_ENV_POINTS) }, scl: 1, lps: b[o + 2] as usize, lpe: b[o + 3] as usize, sus: b[o + 4] as usize, sue: b[o + 5] as usize, ..Default::default() };
                    for n in 0..e.npt.min(25) {
                        let p = o + 6 + n * 3;
                        let mut y = b[p] as i8 as i32;
                        if k == 1 && flg & ENV_ON != 0 { y += 32; } // pei: -32..32 -> 0..64
                        if k == 2 && fei_is_filter { y = (y + 32) * 4; } // filter env, C scaling
                        e.data[n] = (u16le(b, p + 1) as i16, y as i16);
                    }
                    match k {
                        0 => ins.aei = e,
                        1 => ins.pei = e,
                        _ => ins.fei = e,
                    }
                }
            } else {
                // v1: flags 17, vls/vle/sls/sle 18..21, fadeout u16 at 24 (<<7),
                // nna 26, dnc 27; keys at 64, epoints 304..503 (ignored by C),
                // enodes at 504..553: 25 (tick,value) byte pairs, 0xff tick ends.
                // C load_old_it_instrument has no rv/rp fields (bytes 22/23 are
                // unused, 26/27 are nna/dnc), so sub->rvv stays 0: ins.rvv = 0.
                ins.rls = (u16le(b, ip + 24) as i32) << 7;
                ins.nna = b[ip + 26] as i32;
                ins.dct = if b[ip + 27] != 0 { 1 } else { 0 };
                ins.dca = 0;
                let flg0 = b[ip + 17];
                let mut flg = 0u32;
                if flg0 & 1 != 0 { flg |= ENV_ON; }
                if flg0 & 2 != 0 { flg |= ENV_LOOP; }
                if flg0 & 4 != 0 { flg |= ENV_SUS | ENV_SLOOP; }
                if flg0 & 8 != 0 { flg |= ENV_SUS | ENV_CARRY; }
                let mut npt = 0usize;
                let eo = ip + 504;
                while npt < 25 && eo + npt * 2 < b.len() && b[eo + npt * 2] != 0xff {
                    ins.aei.data[npt] = (b[eo + npt * 2] as i16, b[eo + npt * 2 + 1] as i8 as i16);
                    npt += 1;
                }
                ins.aei.flg = flg;
                ins.aei.npt = npt;
                ins.aei.lps = b[ip + 18] as usize;
                ins.aei.lpe = b[ip + 19] as usize;
                ins.aei.sus = b[ip + 20] as usize;
                ins.aei.sue = b[ip + 21] as usize;
            }
            // keymap at ip+64: (transpose, sample+1) pairs for 120 keys
            for k in 0..120 {
                let o = keys_at + k * 2;
                if o + 1 >= b.len() { break; }
                let v = b[o + 1];
                ins.xpo[k] = (b[o] as i32 - k as i32).clamp(-128, 127) as i8;
                if v > 0 && (v as usize) <= m.samples.len() {
                    ins.map[k] = (v - 1) as i16;
                }
            }
            ins.samples = (0..m.samples.len()).collect();
            m.instruments.push(ins);
        }
    } else {
        // sample mode: one instrument per sample
        for i in 0..m.samples.len() {
            let mut ins = Instrument::default();
            ins.name = m.samples[i].name.clone();
            ins.vol = 64;
            ins.nsm = 1;
            ins.samples = vec![i];
            for k in 0..MAX_KEYS {
                ins.map[k] = 0;
            }
            m.instruments.push(ins);
        }
    }
    m.ins = m.instruments.len();
    m.smp = m.samples.len();

    // patterns
    m.pat = patnum;
    for &pp in &pat_ptr {
        let mut rows = 64usize;
        let mut tracks = vec![vec![Event::default(); rows]; m.chn];
        if pp + 8 <= b.len() {
            let len = u16le(b, pp) as usize;
            rows = (u16le(b, pp + 2) as usize).min(1024);
            tracks = vec![vec![Event::default(); rows]; m.chn];
            let start = pp + 8;
            let end = (start + len).min(b.len());
            let mut q = start;
            let mut r = 0usize;
            let mut mask = [0u8; 64];
            let mut last = [Event::default(); 64];
            while r < rows && q < end {
                let c = b[q];
                q += 1;
                if c == 0 {
                    r += 1;
                    continue;
                }
                let ch = ((c - 1) & 63) as usize;
                if c & 0x80 != 0 {
                    if q >= end { break; }
                    mask[ch] = b[q];
                    q += 1;
                }
                let mut e = Event::default();
                if mask[ch] & 1 != 0 && q < end {
                    let n = b[q]; q += 1;
                    e.note = match n {
                        0xff => 0x81,
                        0xfe => 0x82,
                        v if v > 119 => 0x83,
                        v => v + 1,
                    };
                    last[ch].note = e.note;
                }
                if mask[ch] & 2 != 0 && q < end {
                    e.ins = b[q]; q += 1;
                    last[ch].ins = e.ins;
                }
                if mask[ch] & 4 != 0 && q < end {
                    e.vol = b[q]; q += 1;
                    last[ch].vol = e.vol;
                }
                if mask[ch] & 8 != 0 && q + 1 < end {
                    e.fxt = b[q]; e.fxp = b[q + 1]; q += 2;
                    last[ch].fxt = e.fxt;
                    last[ch].fxp = e.fxp;
                }
                if mask[ch] & 16 != 0 { e.note = last[ch].note; }
                if mask[ch] & 32 != 0 { e.ins = last[ch].ins; }
                if mask[ch] & 64 != 0 { e.vol = last[ch].vol; }
                if mask[ch] & 128 != 0 { e.fxt = last[ch].fxt; e.fxp = last[ch].fxp; }
                if ch < m.chn {
                    tracks[ch][r] = e;
                }
            }
        }
        m.patterns.push(Pattern { rows, tracks });
    }
    m.trk = m.pat * m.chn;
    let _ = mv;
    Some(m)
}
