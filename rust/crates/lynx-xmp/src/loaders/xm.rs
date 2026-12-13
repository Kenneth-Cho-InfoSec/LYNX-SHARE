//! XM (FastTracker 2) loader, ported from `src/loaders/xm_load.c`.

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
    b.len() > 60 && &b[0..17] == b"Extended Module: " && b[37] == 0x1a
}

pub fn load(b: &[u8]) -> Option<Module> {
    if !test(b) {
        return None;
    }
    let mut m = Module::default();
    m.format = Format::Xm;
    m.name = cstr(&b[17..37]);
    let hdr = u32le(b, 60) as usize;
    m.len = u16le(b, 64) as usize;
    m.rst = u16le(b, 66) as usize;
    m.chn = (u16le(b, 68) as usize).clamp(1, MAX_CHANNELS);
    m.pat = (u16le(b, 70) as usize).min(256);
    m.ins = (u16le(b, 72) as usize).min(255);
    let flags = u16le(b, 74);
    m.linear = flags & 1 != 0;
    m.period_mode = if m.linear { PeriodMode::Linear } else { PeriodMode::Amiga };
    m.spd = u16le(b, 76).max(1) as i32;
    m.bpm = u16le(b, 78).max(1) as i32;
    m.c4rate = 8363.0;
    m.volbase = 64;
    m.gvolbase = 64;
    m.gvol = 64;
    m.ord = (0..m.len.min(256)).map(|i| b.get(80 + i).copied().unwrap_or(0) as usize).collect();
    if m.ord.is_empty() {
        m.ord.push(0);
        m.len = 1;
    }

    let mut pos = 60 + hdr;

    // patterns come before instruments in the file
    for _ in 0..m.pat {
        if pos + 9 > b.len() {
            break;
        }
        let phdr = u32le(b, pos) as usize;
        let rows = (u16le(b, pos + 5) as usize).min(1024);
        let dsize = u16le(b, pos + 7) as usize;
        pos += phdr.max(9);
        let end = (pos.saturating_add(dsize)).min(b.len());
        let mut p = Pattern { rows, tracks: vec![vec![Event::default(); rows]; m.chn] };
        for r in 0..rows {
            for c in 0..m.chn {
                if pos >= end {
                    break;
                }
                let first = b[pos];
                pos += 1;
                let mut e = Event::default();
                if first & 0x80 != 0 {
                    if first & 1 != 0 && pos < end { e.note = b[pos]; pos += 1; }
                    if first & 2 != 0 && pos < end { e.ins = b[pos]; pos += 1; }
                    if first & 4 != 0 && pos < end { e.vol = b[pos]; pos += 1; }
                    if first & 8 != 0 && pos < end { e.fxt = b[pos]; pos += 1; }
                    if first & 16 != 0 && pos < end { e.fxp = b[pos]; pos += 1; }
                } else {
                    e.note = first;
                    if pos < end { e.ins = b[pos]; pos += 1; }
                    if pos < end { e.vol = b[pos]; pos += 1; }
                    if pos < end { e.fxt = b[pos]; pos += 1; }
                    if pos < end { e.fxp = b[pos]; pos += 1; }
                }
                if e.note == 97 {
                    e.note = 0x81;
                } else if e.note > 0 {
                    e.note = e.note.saturating_add(12);
                }
                p.tracks[c][r] = e;
            }
        }
        pos = end.max(pos);
        m.patterns.push(p);
    }

    // instruments and their sample headers
    let mut sample_meta: Vec<(usize, u8, bool)> = Vec::new();
    for _ in 0..m.ins {
        if pos + 33 > b.len() {
            break;
        }
        let start = pos;
        let isize = u32le(b, pos) as usize;
        let mut ins = Instrument::default();
        ins.name = cstr(&b[pos + 4..pos + 26]);
        let nsm = u16le(b, pos + 27) as usize;
        let sh_size = u32le(b, pos + 29) as usize;
        if nsm == 0 {
            pos = start + isize.max(33);
            m.instruments.push(ins);
            continue;
        }
        pos += 33;
        let keymap = if pos + 96 <= b.len() { b[pos..pos + 96].to_vec() } else { Vec::new() };
        pos += 96;
        // 12 volume points + 12 pan points (4 bytes each), then the 16-byte control block
        for i in 0..12 {
            let o = pos + i * 4;
            if o + 4 <= b.len() {
                ins.aei.data[i] = (u16le(b, o) as i16, u16le(b, o + 2) as i16);
            }
            let o = pos + 48 + i * 4;
            if o + 4 <= b.len() {
                ins.pei.data[i] = (u16le(b, o) as i16, u16le(b, o + 2) as i16);
            }
        }
        let c = pos + 96;
        let nvp = b.get(c).copied().unwrap_or(0) as usize;
        let npp = b.get(c + 1).copied().unwrap_or(0) as usize;
        ins.aei.npt = nvp.min(12).min(MAX_ENV_POINTS);
        ins.pei.npt = npp.min(12).min(MAX_ENV_POINTS);
        ins.aei.sus = b.get(c + 2).copied().unwrap_or(0) as usize;
        ins.aei.lps = b.get(c + 3).copied().unwrap_or(0) as usize;
        ins.aei.lpe = b.get(c + 4).copied().unwrap_or(0) as usize;
        ins.pei.sus = b.get(c + 5).copied().unwrap_or(0) as usize;
        ins.pei.lps = b.get(c + 6).copied().unwrap_or(0) as usize;
        ins.pei.lpe = b.get(c + 7).copied().unwrap_or(0) as usize;
        ins.aei.flg = b.get(c + 8).copied().unwrap_or(0) as u32;
        ins.pei.flg = b.get(c + 9).copied().unwrap_or(0) as u32;
        ins.rls = (u16le(b, c + 14) as i32) << 1;
        pos = start + isize.max(241);

        ins.vol = 64;
        ins.nsm = nsm;
        for k in 0..96 {
            let v = keymap.get(k).copied().unwrap_or(0) as i16;
            ins.map[k] = if (v as usize) < nsm { v } else { -1 };
        }
        for _ in 0..nsm {
            if pos + 40 > b.len() {
                break;
            }
            let len = u32le(b, pos) as usize;
            let lps = u32le(b, pos + 4) as usize;
            let llen = u32le(b, pos + 8) as usize;
            let vol = b[pos + 12] as i32;
            let fin = b[pos + 13] as i8 as i32;
            let typ = b[pos + 14];
            let pan = b[pos + 15] as i32;
            let rel = b[pos + 16] as i8 as i32;
            let name = cstr(&b[pos + 18..pos + 40]);
            let mut smp = Sample::default();
            smp.name = name;
            smp.len = len;
            smp.lps = lps.min(len);
            smp.lpe = (lps + llen).min(len);
            smp.vol = vol;
            smp.pan = if pan < 128 { pan } else { 128 };
            smp.c5spd = (8363.0 * 2f64.powf((rel as f64 + fin as f64 / 128.0) / 12.0)).round() as u32;
            smp.flg = if typ & 3 != 0 { SMP_LOOP } else { 0 };
            if typ & 2 != 0 {
                smp.flg |= SMP_BIDIR;
            }
            if typ & 0x10 != 0 {
                smp.flg |= SMP_16BIT;
            }
            ins.samples.push(m.samples.len());
            m.samples.push(smp);
            sample_meta.push((len, typ, typ & 0x20 != 0));
            pos += sh_size.max(40);
        }
        m.instruments.push(ins);
    }

    // sample data, in instrument / sample order
    for (idx, &(len, typ, stereo)) in sample_meta.iter().enumerate() {
        let bits16 = typ & 0x10 != 0;
        let bytes = if bits16 { 2 } else { 1 };
        let need = len * bytes;
        let avail = b.len().saturating_sub(pos).min(need);
        let raw: Vec<i16> = if bits16 {
            let mut acc: i32 = 0;
            let mut vals = Vec::with_capacity(avail / 2);
            for i in 0..avail / 2 {
                let d = i16::from_le_bytes([b[pos + i * 2], b[pos + i * 2 + 1]]);
                acc = acc.wrapping_add(d as i32);
                vals.push(acc as i16);
            }
            if stereo {
                vals.chunks_exact(2).map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect()
            } else {
                vals
            }
        } else {
            let mut acc: i32 = 0;
            let mut vals = Vec::with_capacity(avail);
            for i in 0..avail {
                acc = (acc + b[pos + i] as i8 as i32) & 0xff;
                vals.push((acc as u8 as i8 as i16) << 8);
            }
            if stereo {
                vals.chunks_exact(2).map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect()
            } else {
                vals
            }
        };
        pos += need;
        if let Some(s) = m.samples.get_mut(idx) {
            s.data = raw;
            s.len = s.data.len();
            if s.lpe > s.len {
                s.lpe = s.len;
            }
            if s.lps >= s.len {
                s.lps = 0;
                s.flg &= !SMP_LOOP;
            }
        }
    }

    m.trk = m.pat * m.chn;
    for c in 0..MAX_CHANNELS {
        m.chan_pan[c] = 128;
        m.chan_vol[c] = 64;
    }
    Some(m)
}
