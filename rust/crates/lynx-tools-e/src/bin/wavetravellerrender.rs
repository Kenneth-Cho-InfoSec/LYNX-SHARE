// wavetravellerrender: renders FL's Wave Traveller engine from an FL state and a sample, for the comparisons
// against the plugin DLL in our harness.
// Usage: wavetravellerrender state.bin sample.f32 channels length rate tempo taps frames out.f32 [events...]
//   sample.f32: planar float32 (the decoder's output); taps 0 = live mode, 64/128/256 = render mode
//   events: on=<frame>,<key>,<finalVol>,<finalPan>,<pitch offset cents>[,<initPan>]   off=<frame>,<note index>
//
// Port of tools/wavetravellerrender.cpp.

use std::io::Write;

use lynx_engine::time_stretch::SampleData;
use lynx_tools_e::bench::{atof, atoi};
use lynx_ui_k::wave_traveller::{NoteParams, RefNote, State, parse_state, render_reference, sample_from};

/// C's `printf("%.9g")`.
fn fmt_g9(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf".into() } else { "inf".into() };
    }
    let s = format!("{:.*e}", 8, v);
    let (mant, exp_s) = s.split_once('e').unwrap();
    let exp: i32 = exp_s.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.trim_start_matches('-').chars().filter(|c| *c != '.').collect();
    if exp < -4 || exp >= 9 {
        let mut m = mant.to_string();
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        format!("{}e{}{:02}", m, if exp < 0 { "-" } else { "+" }, exp.abs())
    } else {
        let mut out = String::new();
        if neg {
            out.push('-');
        }
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                for _ in digits.len()..int_len {
                    out.push('0');
                }
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
        if out.contains('.') {
            while out.ends_with('0') {
                out.pop();
            }
            if out.ends_with('.') {
                out.pop();
            }
        }
        out
    }
}

/// C's sscanf with the tool's event formats: returns the fields it assigned, in order.
fn scan_event(s: &str) -> Option<RefNote> {
    let mut n = RefNote { start: 0, release: -1, note: NoteParams::default() };
    if let Some(rest) = s.strip_prefix("on=") {
        let f: Vec<&str> = rest.split(',').collect();
        let at: i32 = f.first()?.trim().parse().ok()?;
        let key: i32 = f.get(1)?.trim().parse().ok()?;
        let mut vals = [0.0f32; 4];
        let mut got = 0usize;
        for (k, field) in f.iter().enumerate().skip(2).take(4) {
            match field.trim().parse::<f32>() {
                Ok(v) => {
                    vals[k - 2] = v;
                    got += 1;
                }
                Err(_) => break,
            }
        }
        if got < 3 {
            return None;
        }
        n.start = at;
        n.note.key = key;
        n.note.final_vol = vals[0];
        n.note.final_pan = vals[1];
        n.note.final_pitch = 100.0 * key as f32 - 6000.0 + vals[2];
        n.note.init_pan = if got >= 4 { vals[3] } else { 0.0 };
        Some(n)
    } else {
        None
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 9 {
        eprintln!(
            "usage: wavetravellerrender state.bin sample.f32 channels length rate tempo taps frames out.f32 [events]"
        );
        std::process::exit(2);
    }
    let bytes = std::fs::read(&a[0]).unwrap_or_default();
    let mut state = State::default();
    if parse_state(&bytes, &mut state).is_none() {
        eprintln!("state not parsed");
        std::process::exit(1);
    }
    if let Ok(dump) = std::env::var("WT_DUMP") {
        // key: its wave table, as text (comparisons with the DLL's)
        let key = if state.patches.is_empty() {
            0
        } else {
            atoi(&dump).clamp(0, state.patches.len() as i32 - 1) as usize
        };
        let pt = &state.patches[key];
        let mut out = String::new();
        out.push_str(&format!("N {}\n", pt.wave_n));
        for i in 0..=pt.wave_n as usize {
            out.push_str(&format!("{}\n", fmt_g9(pt.wave_table[i] as f64)));
        }
        out.push_str(&format!("V {}\n", pt.vol_n));
        for i in 0..=pt.vol_n as usize {
            out.push_str(&format!("{}\n", fmt_g9(pt.vol_table[i] as f64)));
        }
        print!("{out}");
        return;
    }
    let chans = atoi(&a[2]);
    let length = atoi(&a[3]);
    let rate = atoi(&a[4]);
    let tempo = atof(&a[5]) as f32;
    let taps = atoi(&a[6]);
    let frames = atoi(&a[7]);
    let need = (chans.max(0) as usize) * (length.max(0) as usize);
    let mut planar = vec![0.0f32; need];
    if let Ok(d) = std::fs::read(&a[1]) {
        let have = d.len() / 4;
        if have < need {
            std::process::exit(1);
        }
        for (i, v) in planar.iter_mut().enumerate() {
            let at = i * 4;
            *v = f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        }
    }
    let n = length.max(0) as usize;
    let mut data = SampleData {
        sample_rate: 44100.0,
        left: planar[..n.min(planar.len())].to_vec(),
        right: Vec::new(),
        cropped: false,
        crop_from: 0,
        crop_to: 0,
        acid_beats: 0.0,
        loop_start: 0,
        loop_end: 0,
    };
    if chans > 1 {
        let end = (2 * n).min(planar.len());
        data.right = planar[n.min(end)..end].to_vec();
    }
    let Some(smp) = sample_from(&data) else {
        eprintln!("state not usable");
        std::process::exit(1);
    };
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[9..] {
        if let Some(n) = scan_event(arg) {
            notes.push(n);
        } else if let Some(rest) = arg.strip_prefix("off=") {
            let f: Vec<&str> = rest.split(',').collect();
            if f.len() >= 2 {
                let at: i32 = f[0].trim().parse().unwrap_or(0);
                let id: i32 = f[1].trim().parse().unwrap_or(0);
                if id >= 0 && id < notes.len() as i32 {
                    notes[id as usize].release = at;
                }
            }
        }
    }
    let out = render_reference(&state, &smp, &notes, rate, tempo, taps, frames);
    if let Ok(mut f) = std::fs::File::create(&a[8]) {
        let mut bytes = Vec::with_capacity(out.len() * 4);
        for v in out {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let _ = f.write_all(&bytes);
    }
}
