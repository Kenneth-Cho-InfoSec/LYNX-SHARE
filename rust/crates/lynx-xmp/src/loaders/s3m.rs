//! S3M (Scream Tracker 3) loader, ported from `src/loaders/s3m_load.c`.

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
    b.len() > 96 && &b[44..48] == b"SCRM"
}

pub fn load(b: &[u8]) -> Option<Module> {
    if !test(b) {
        return None;
    }
    let mut m = Module::default();
    m.format = Format::S3m;
    m.name = cstr(&b[0..28]);
    let ordnum = (u16le(b, 32) as usize).min(256);
    let insnum = (u16le(b, 34) as usize).min(255);
    let patnum = (u16le(b, 36) as usize).min(256);
    let ffi = u16le(b, 42);
    let pan_flag = b[53] & 0x80 != 0;
    m.gvolbase = 64;
    m.gvol = b[48].min(64) as i32;
    m.spd = b[49].max(1) as i32;
    m.bpm = b[50].max(1) as i32;
    m.c4rate = 8363.0;
    m.period_mode = PeriodMode::Amiga;
    m.volbase = 64;

    let ch = &b[64..96.min(b.len())];
    let stereo = b[51] & 0x10 != 0;
    m.chn = 0;
    for (i, &v) in ch.iter().enumerate() {
        if v < 16 && i < MAX_CHANNELS {
            m.chn = i + 1;
            let x = (v & 15) as i32;
            let mut pan = if stereo && x < 16 { if x < 8 { 0x30 } else { 0xc0 } } else { 0x80 };
            if pan_flag {
                pan = (x << 4) & 0xff;
            }
            m.chan_pan[i] = pan;
        }
    }
    m.chn = m.chn.max(1);
    for i in 0..MAX_CHANNELS {
        m.chan_vol[i] = 64;
    }

    let mut pos = 96;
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
    let ins_ptr: Vec<usize> = (0..insnum).map(|i| u16le(b, pos + i * 2) as usize * 16).collect();
    pos += insnum * 2;
    let pat_ptr: Vec<usize> = (0..patnum).map(|i| u16le(b, pos + i * 2) as usize * 16).collect();

    // instruments / samples
    m.ins = 0;
    for (ii, &p) in ins_ptr.iter().enumerate() {
        if p + 80 > b.len() {
            m.instruments.push(Instrument::default());
            m.ins += 1;
            continue;
        }
        if b[p] != 1 {
            // OPL2 (type >= 2) or empty (0) slot: decode the header so the
            // slot/name/volume/tuning survive; there is no PCM sample and
            // the CORE_PLAYER build has no OPL synth, so it stays silent.
            let mut ins = Instrument::default();
            if b[p] >= 2 && &b[p + 76..p + 80] == b"SCRI" {
                ins.opl = true;
                ins.name = cstr(&b[p + 48..p + 76]);
                ins.vol = b[p + 28] as i32;
                ins.fin = u16le(b, p + 32) as i32; // c2spd, kept for tuning parity
                ins.opl_regs.copy_from_slice(&b[p + 16..p + 28]);
            }
            m.instruments.push(ins);
            m.ins += 1;
            continue;
        }
        let mut smp = Sample::default();
        let memseg = {
            let hi = b[p + 13] as usize;
            let lo = u16le(b, p + 14) as usize;
            (lo | (hi << 16)) * 16
        };
        let len = u32le(b, p + 16) as usize;
        let lps = u32le(b, p + 20) as usize;
        let lpe = u32le(b, p + 24) as usize;
        let vol = b[p + 28] as i32;
        let pack = b[p + 30];
        let flags = b[p + 31];
        let c2spd = u16le(b, p + 32).max(1) as u32;
        smp.name = cstr(&b[p + 48..(p + 76).min(b.len())]);
        smp.len = len;
        smp.lps = lps;
        smp.lpe = lpe.min(len);
        smp.vol = vol.min(64);
        smp.pan = 128;
        smp.c5spd = c2spd;
        if flags & 1 != 0 {
            smp.flg |= SMP_LOOP;
        }
        if flags & 2 != 0 {
            smp.flg |= SMP_STEREO;
        }
        if flags & 4 != 0 {
            smp.flg |= SMP_16BIT;
        }
        let bytes = len * if flags & 4 != 0 { 2 } else { 1 } * if flags & 2 != 0 { 2 } else { 1 };
        let avail = b.len().saturating_sub(memseg).min(bytes);
        if avail > 0 {
            if flags & 4 != 0 {
                let n = avail / 2;
                smp.data = (0..n)
                    .map(|i| i16::from_le_bytes([b[memseg + i * 2], b[memseg + i * 2 + 1]]))
                    .collect();
            } else if ffi == 1 {
                smp.data = b[memseg..memseg + avail].iter().map(|&v| (v as i8 as i16) << 8).collect();
            } else {
                smp.data = b[memseg..memseg + avail].iter().map(|&v| ((v as i16) - 128) << 8).collect();
            }
            if flags & 2 != 0 {
                // stereo: average pairs
                let d = std::mem::take(&mut smp.data);
                smp.data = d.chunks_exact(2).map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect();
            }
        }
        let _ = pack;
        smp.len = smp.data.len();
        if smp.lpe > smp.len {
            smp.lpe = smp.len;
        }
        if smp.lps >= smp.len {
            smp.lps = 0;
            smp.flg &= !SMP_LOOP;
        }
        let si = m.samples.len();
        let mut ins = Instrument::default();
        ins.name = smp.name.clone();
        ins.vol = 64;
        ins.nsm = 1;
        ins.samples = vec![si];
        for k in 0..MAX_KEYS {
            ins.map[k] = 0;
        }
        m.samples.push(smp);
        m.instruments.push(ins);
        m.ins += 1;
        let _ = ii;
    }
    // S3M instrument numbers are 1-based over all instruments; the sample
    // instruments above are contiguous, which is enough for the common case.

    // patterns
    m.pat = patnum;
    for &p in &pat_ptr {
        let mut pat = Pattern { rows: 64, tracks: vec![vec![Event::default(); 64]; m.chn] };
        if p + 2 <= b.len() {
            let len = u16le(b, p) as usize;
            let end = (p + len).min(b.len());
            let mut q = p + 2;
            let mut row = 0;
            while row < 64 && q < end {
                let c = b[q];
                q += 1;
                if c == 0 {
                    row += 1;
                    continue;
                }
                let chan = (c & 31) as usize;
                let mut e = Event::default();
                if c & 32 != 0 && q + 2 <= end {
                    let n = b[q];
                    let ins = b[q + 1];
                    q += 2;
                    if n == 254 {
                        e.note = 0x81;
                    } else if n != 255 {
                        let note = 13 + 12 * (n >> 4) as usize + (n & 15) as usize;
                        e.note = note.min(120) as u8;
                    }
                    e.ins = ins;
                }
                if c & 64 != 0 && q < end {
                    let v = b[q];
                    q += 1;
                    if v < 64 {
                        e.vol = v;
                    }
                }
                if c & 128 != 0 && q + 2 <= end {
                    e.fxt = b[q];
                    e.fxp = b[q + 1];
                    q += 2;
                }
                if chan < m.chn {
                    pat.tracks[chan][row] = e;
                }
            }
        }
        m.patterns.push(pat);
    }
    m.trk = m.pat * m.chn;
    Some(m)
}
