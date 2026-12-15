// Runs LYNX's Vocodex engine on raw signals, for comparison with the REA round-35 reference model.
// vocodexrender <state.bin> <mod.f32> <car.f32|-> <own.f32|-> <out.f32> <fs> <block> [modk=1] [cark=2] [draft=0|1]
// mod/car/own: interleaved stereo float32. `mod` arrives on side input `modk`, `car` on `cark`, `own` is the track's
// own input; the state's ModIn/CarIn select among them (0 = own input, CarIn < 0 = internal synth -> silence).
// The Soundgoodizer stage is not applied (the engine only).
//
// Port of tools/vocodexrender.cpp.

use lynx_dsp_e::vocodex::{Engine, parse_state};

/// C `atoi`: the numeric prefix of the string (0 when there is none).
fn atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let start = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let mut end = start;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        0
    } else {
        t[..end].parse::<i64>().map(|v| v as i32).unwrap_or(if t.starts_with('-') { 0 } else { -1 }) // (int)strtol cast wraps; LONG_MIN/LONG_MAX cast to 0/-1
    }
}

/// The file as float32 samples (a trailing partial float is ignored, as the C++ cast is).
fn read_f32(path: &str) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_default();
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The input a Vocodex input slot selects: 0 = own, k = that side input, anything else = own.
fn pick<'a>(index: i32, own: &'a [f32], modul: &'a [f32], carrier: &'a [f32], modk: i32, cark: i32) -> &'a [f32] {
    if index == 0 {
        own
    } else if index == modk {
        modul
    } else if index == cark {
        carrier
    } else {
        own
    }
}

fn main() {
    let a: Vec<String> = std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()).collect();
    if a.len() < 7 {
        eprintln!("usage: vocodexrender state.bin mod.f32 car.f32|- own.f32|- out.f32 fs block [modk=1 cark=2 draft=0|1]");
        std::process::exit(1);
    }
    let raw = std::fs::read(&a[0]).unwrap_or_default();
    let Some(state) = parse_state(&raw) else {
        eprintln!("not a Vocodex state");
        std::process::exit(1);
    };
    let md = read_f32(&a[1]);
    let mut car = if a[2] != "-" { read_f32(&a[2]) } else { Vec::new() };
    let mut own = if a[3] != "-" { read_f32(&a[3]) } else { Vec::new() };
    let fs = atoi(&a[5]);
    let block = atoi(&a[6]);
    let mut modk = 1;
    let mut cark = 2;
    let mut draft = -1;
    for arg in &a[7..] {
        // The C++ tool's sscanf("%63[^=]=%d"): a 1..=63-char key, '=', then a
        // %d (leading whitespace/sign/digits, trailing junk ignored).
        if let Some((key, value)) = arg.split_once('=') {
            if key.is_empty() || key.len() > 63 {
                continue;
            }
            let vb = value.as_bytes();
            let mut p = 0;
            while p < vb.len() && vb[p].is_ascii_whitespace() {
                p += 1;
            }
            let vstart = p;
            if p < vb.len() && (vb[p] == b'-' || vb[p] == b'+') {
                p += 1;
            }
            let digits = p;
            while p < vb.len() && vb[p].is_ascii_digit() {
                p += 1;
            }
            if p == digits {
                continue;
            }
            let value: i32 = value[vstart..p]
                .parse::<i64>()
                .map(|v| v as i32)
                .unwrap_or(if value[vstart..].starts_with('-') { 0 } else { -1 });
            match key {
                "modk" => modk = value,
                "cark" => cark = value,
                "draft" => draft = value,
                _ => {}
            }
        }
    }

    let mut engine = Engine::new();
    engine.prepare(&state, fs as f64, block.max(1) as usize, if draft >= 0 { draft != 0 } else { state.draft() });
    let frames = md.len() / 2;
    // The C++ tool reads car/own past their end when they are shorter than mod; pad with silence instead.
    car.resize(car.len().max(md.len()), 0.0);
    own.resize(own.len().max(md.len()), 0.0);
    let mut out = vec![0.0f32; frames * 2];
    let zero = vec![0.0f32; block.max(1) as usize * 2];
    let mut lm = vec![0.0f32; zero.len()];
    let mut lc = vec![0.0f32; zero.len()];
    let block = block.max(1) as usize;
    for n0 in (0..frames).step_by(block) {
        let len = block.min(frames - n0);
        let m = &md[2 * n0..2 * n0 + 2 * len];
        let c = if car.is_empty() { &zero[..2 * len] } else { &car[2 * n0..2 * n0 + 2 * len] };
        let o = if own.is_empty() { &zero[..2 * len] } else { &own[2 * n0..2 * n0 + 2 * len] };
        let (mm, cc): (&[f32], &[f32]);
        if state.lr_encoding {
            for k in 0..len {
                lm[2 * k] = o[2 * k];
                lm[2 * k + 1] = o[2 * k];
                lc[2 * k] = o[2 * k + 1];
                lc[2 * k + 1] = o[2 * k + 1];
            }
            mm = &lm[..2 * len];
            cc = &lc[..2 * len];
        } else {
            mm = pick(state.mod_in, o, m, c, modk, cark);
            cc = if state.car_in < 0 { &zero[..2 * len] } else { pick(state.car_in, o, m, c, modk, cark) };
        }
        engine.process(o, mm, cc, &mut out[2 * n0..2 * n0 + 2 * len], len);
    }
    let mut bytes = Vec::with_capacity(out.len() * 4);
    for s in &out {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    if std::fs::write(&a[4], bytes).is_err() {
        std::process::exit(1);
    }
}
