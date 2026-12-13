//! MOD (Protracker / FastTracker ?CHN) loader, ported from `src/loaders/mod_load.c`.

pub mod it;
pub mod s3m;
pub mod xm;

use crate::module::*;
use crate::period::period_to_note;

fn be16(b: &[u8], o: usize) -> u16 {
    if o + 2 > b.len() {
        return 0;
    }
    u16::from_be_bytes([b[o], b[o + 1]])
}


fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).trim_end().to_string()
}

pub fn test(b: &[u8]) -> bool {
    if b.len() < 1084 {
        return false;
    }
    let m = &b[1080..1084];
    m == b"M.K."
        || m == b"M!K!"
        || m == b"6CHN"
        || m == b"8CHN"
        || (m[0].is_ascii_digit() && m[1].is_ascii_digit() && &m[2..4] == b"CH")
        || (m[0].is_ascii_digit() && &m[1..4] == b"CHN")
}

pub fn load(b: &[u8]) -> Option<Module> {
    if !test(b) {
        return None;
    }
    let mut m = Module::default();
    m.format = Format::Mod;
    m.name = cstr(&b[0..20]);
    m.c4rate = 8287.0;
    m.period_mode = PeriodMode::Amiga;
    m.volbase = 64;
    m.gvolbase = 64;
    m.gvol = 64;

    let magic = &b[1080..1084];
    m.chn = if &magic[1..4] == b"CHN" {
        (magic[0] - b'0') as usize
    } else if &magic[2..4] == b"CH" {
        ((magic[0] - b'0') * 10 + (magic[1] - b'0')) as usize
    } else {
        4
    }
    .clamp(1, MAX_CHANNELS);

    m.len = b[950] as usize;
    m.rst = b[951] as usize;
    if m.len == 0 || m.len > 128 {
        m.len = 128;
    }
    m.ord = b[952..1080].iter().take(m.len).map(|&o| o as usize).collect();
    let pats = m.ord.iter().copied().max().unwrap_or(0) + 1;

    // 31 instruments
    m.ins = 31;
    m.smp = 31;
    for i in 0..31 {
        let o = 20 + i * 30;
        let s = &b[o..(o + 30).min(b.len())];
        let mut smp = Sample::default();
        if s.len() >= 30 {
            smp.name = cstr(&s[0..22]);
            let len = be16(s, 22) as usize * 2;
            let fin = (s[24] & 0x0f) as i32;
            let vol = s[25] as i32;
            let lps = be16(s, 26) as usize * 2;
            let llen = be16(s, 28) as usize * 2;
            smp.len = len;
            smp.lps = lps;
            smp.lpe = lps + llen;
            smp.vol = vol;
            smp.pan = 128;
            smp.c5spd = 8287;
            if llen > 1 && smp.lpe >= 4 {
                smp.flg |= SMP_LOOP;
            }
            let mut ins = Instrument::default();
            ins.name = smp.name.clone();
            ins.vol = 64;
            ins.nsm = 1;
            ins.samples = vec![i];
            for k in 0..MAX_KEYS {
                ins.map[k] = 0;
            }
            let fin = if fin >= 8 { fin - 16 } else { fin };
            ins.fin = fin * 16; // signed nibble in 1/128 semitone units
            m.instruments.push(ins);
        }
        m.samples.push(smp);
    }

    // patterns
    m.pat = pats;
    let mut pos = 1084;
    for _ in 0..pats {
        let mut p = Pattern { rows: 64, tracks: vec![vec![Event::default(); 64]; m.chn] };
        for r in 0..64 {
            for c in 0..m.chn {
                if pos + 4 > b.len() {
                    return Some(m);
                }
                let a = b[pos];
                let bb = b[pos + 1];
                let cc = b[pos + 2];
                let d = b[pos + 3];
                pos += 4;
                let period = (((a & 0x0f) as u16) << 8) | bb as u16;
                let ins = (a & 0xf0) | (cc >> 4);
                let fxt = cc & 0x0f;
                let fxp = d;
                let mut e = Event::default();
                if ins > 0 {
                    e.ins = ins;
                }
                if period > 0 {
                    let d = period_to_note(period as f64);
                    if (0..120).contains(&d) {
                        e.note = (d + 1) as u8;
                    }
                }
                if fxt != 0 || fxp != 0 {
                    e.fxt = fxt;
                    e.fxp = fxp;
                }
                p.tracks[c][r] = e;
            }
        }
        m.patterns.push(p);
    }
    m.trk = pats * m.chn;

    // sample data
    let mut pos = 1084 + pats * 64 * m.chn * 4;
    for i in 0..31 {
        let len = m.samples[i].len;
        let avail = b.len().saturating_sub(pos).min(len);
        let start = pos.min(b.len());
        let end = (pos + avail).min(b.len());
        m.samples[i].data = b[start..end].iter().map(|&v| (v as i8 as i16) << 8).collect();
        m.samples[i].len = avail;
        if m.samples[i].lpe > avail {
            m.samples[i].lpe = avail;
        }
        if m.samples[i].lps >= avail {
            m.samples[i].lps = 0;
            m.samples[i].flg &= !SMP_LOOP;
        }
        pos += len;
    }

    for c in 0..MAX_CHANNELS {
        m.chan_pan[c] = if c % 2 == 0 { 0 } else { 255 };
        m.chan_vol[c] = 64;
    }
    m.spd = 6;
    m.bpm = 125;
    Some(m)
}
