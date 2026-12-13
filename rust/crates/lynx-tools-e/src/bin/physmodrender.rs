// physmodrender: LYNX Model's renders and cost per voice, headless.
//
//   physmodrender note <out.wav> <model 0-5 | table.lpm> <key> <velocity 0-1> <seconds> [--rate R] [--set index=value ...]
//         [--release S]        one note (mono 32-bit float WAV), the model's own preset values unless --set
//   physmodrender notes <list.txt> [--rate R]
//         one note per line: <out.wav> <model | table.lpm> <key> <velocity> <seconds> [index=value ...] [cents=C]
//   physmodrender bench [--model M] [--voices N] [--seconds S] [--rate R] [--block B] [--reps K] [--cpu sse2|avx]
//   physmodrender info      the compiled-in tables
//
// Port of tools/physmodrender.cpp. The port has no runtime CPU dispatch (lynx-dsp's modes_use_avx is false), so
// --cpu is accepted and ignored.

use std::time::Instant;

use lynx_dsp::physmod::modal_bank::modes_use_avx;
use lynx_physmod::lynx_model as lm;
use lynx_tools_e::bench::{InstructionCounter, atof, atoi};

fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn write_wav(path: &str, mono: &[f32], rate: i32) -> bool {
    let bytes = (mono.len() * 4) as u32;
    let mut b = Vec::with_capacity(44 + mono.len() * 4);
    b.extend_from_slice(b"RIFF");
    put32(&mut b, 36 + bytes);
    b.extend_from_slice(b"WAVEfmt ");
    put32(&mut b, 16);
    put16(&mut b, 3); // IEEE float
    put16(&mut b, 1);
    put32(&mut b, rate as u32);
    put32(&mut b, rate as u32 * 4);
    put16(&mut b, 4);
    put16(&mut b, 32);
    b.extend_from_slice(b"data");
    put32(&mut b, bytes);
    for v in mono {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).is_ok()
}

fn source_of(s: &str) -> Option<(i32, Option<lm::Table>)> {
    if s.len() > 4 && s.ends_with(".lpm") {
        let bytes = std::fs::read(s).unwrap_or_default();
        let mut err = String::new();
        let table = lm::parse_table(&bytes, Some(&mut err))?;
        let model = table.model;
        return Some((model, Some(table)));
    }
    Some((atoi(s).clamp(0, lm::MODEL_COUNT as i32 - 1), None))
}

fn parse_sets(words: &[String]) -> Vec<(i32, f64)> {
    let mut sets = Vec::new();
    for w in words {
        if let Some(eq) = w.find('=') {
            if eq > 0 && w.as_bytes()[0].is_ascii_digit() {
                sets.push((atoi(&w[..eq]), atof(&w[eq + 1..])));
            }
        }
    }
    sets
}

#[allow(clippy::too_many_arguments)]
fn render_note(
    out: &str,
    source: &str,
    key: i32,
    velocity: f32,
    seconds: f64,
    rate: i32,
    sets: &[(i32, f64)],
    release_at: f64,
    cents: f32,
) -> bool {
    let Some((model, table)) = source_of(source) else { return false };
    let v = lm::preset_values(model);
    let mut state: Vec<f64> = v.to_vec();
    for &(i, x) in sets {
        if i >= 0 && (i as usize) < lm::STATE_SIZE {
            state[i as usize] = x;
        }
    }
    let length = (seconds * rate as f64).round() as i32;
    let mut n = lm::RefNote { start: 0, key, velocity, cents, ..lm::RefNote::default() };
    n.release = if release_at > 0.0 { (release_at * rate as f64).round() as i32 } else { -1 };
    let stereo = lm::render_reference(&state, &[n], rate as f64, length, 256, table.as_ref());
    let mut mono = vec![0.0f32; length.max(0) as usize];
    for (i, m) in mono.iter_mut().enumerate() {
        *m = stereo[i * 2];
    }
    if !write_wav(out, &mono, rate) {
        eprintln!("cannot write {out}");
        return false;
    }
    true
}

fn opt(a: &[String], name: &str, fallback: f64) -> f64 {
    for i in 0..a.len().saturating_sub(1) {
        if a[i] == name {
            return atof(&a[i + 1]);
        }
    }
    fallback
}

fn bench(model: i32, voices: i32, seconds: f64, rate: i32, block: i32, reps: i32) {
    let mut v = lm::preset_values(model);
    v[lm::p::DAMPING] = 0.0;
    v[lm::p::RELEASE] = 1.0;
    let counter = InstructionCounter::new();
    println!(
        "model {}, {} voices, {} Hz, block {}, {} path",
        lm::model_name(model),
        voices,
        rate,
        block,
        if modes_use_avx() { "AVX" } else { "SSE" }
    );
    let mut best_ns = 1e30f64;
    let mut best_ins: i64 = -1;
    let mut hash: u64 = 1469598103934665603;
    let mut modes_mean = 0.0f64;
    let mut active_at_end = 0;
    for r in 0..reps {
        let mut e = lm::Engine::new();
        e.prepare(rate as f64);
        e.set_values(&v);
        let t = lm::built_in_table(model);
        let lo = t.anchors.first().map(|a| a.key.ceil() as i32).unwrap_or(0);
        let hi = t.anchors.last().map(|a| a.key.floor() as i32).unwrap_or(0);
        for k in 0..voices {
            e.note(lo + (k * (hi - lo).max(1)) / (voices - 1).max(1) % 128, 0.9, 0.0);
        }
        let mut l = vec![0.0f32; block as usize];
        let mut rr = vec![0.0f32; block as usize];
        // the strikes' first 50 ms are not measured (the contact pulses), then `seconds` of ringing
        let warm = rate / 20 / block + 1;
        for _ in 0..warm {
            l.iter_mut().for_each(|x| *x = 0.0);
            rr.iter_mut().for_each(|x| *x = 0.0);
            e.render(&mut l, &mut rr, block as usize);
        }
        let mut modes = 0usize;
        for k in 0..lm::MAX_VOICES {
            modes += e.modes_of_voice(k);
        }
        modes_mean = modes as f64 / e.active_voices().max(1) as f64;
        let blocks = (seconds * rate as f64 / block as f64) as i32;
        let mut voice_samples: i64 = 0;
        let t0 = Instant::now();
        counter.start();
        for _ in 0..blocks {
            l.iter_mut().for_each(|x| *x = 0.0);
            rr.iter_mut().for_each(|x| *x = 0.0);
            voice_samples += e.active_voices() as i64 * block as i64;
            e.render(&mut l, &mut rr, block as usize);
            if r == 0 {
                for x in &l {
                    hash = (hash ^ x.to_bits() as u64).wrapping_mul(1099511628211);
                }
            }
        }
        let ins = counter.stop();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        active_at_end = e.active_voices();
        let ns = ms * 1e6 / voice_samples.max(1) as f64;
        if ns < best_ns {
            best_ns = ns;
        }
        if ins >= 0 {
            let per = (ins as f64 / voice_samples.max(1) as f64 * 1000.0).round() as i64;
            best_ins = if best_ins < 0 { per } else { best_ins.min(per) };
        }
    }
    let core_per_voice = best_ns * rate as f64 / 1e9 * 100.0;
    println!("modes per voice (mean) {modes_mean:.1}, voices still active at the end {active_at_end}");
    println!(
        "instructions per voice-sample {}",
        if best_ins >= 0 {
            format!("{}.{}", best_ins / 1000, best_ins % 1000 / 100)
        } else {
            "n/a".to_string()
        }
    );
    println!(
        "CPU per voice-sample {best_ns:.2} ns (best of {reps}), {core_per_voice:.3} % of one core per voice, {:.2} % for {voices} voices",
        core_per_voice * voices as f64
    );
    let mut disk = 0usize;
    let mut parsed = 0usize;
    for m in 0..lm::MODEL_COUNT {
        disk += lm::built_in_table_bytes(m as i32);
        parsed += lm::table_memory_bytes(lm::built_in_table(m as i32));
    }
    println!(
        "engine memory {} bytes; tables {} bytes on disk (all six), {} bytes parsed",
        lm::Engine::footprint_bytes(),
        disk,
        parsed
    );
    println!("output hash {hash:016x}");
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() > 1 && a[0] == "--cpu" {
        a.drain(0..2);
    }
    let rate = opt(&a, "--rate", 48000.0) as i32;
    if a.len() >= 6 && a[0] == "note" {
        let mut rest: Vec<String> = Vec::new();
        let mut i = 6;
        while i < a.len() {
            if a[i] == "--set" && i + 1 < a.len() {
                rest.push(a[i + 1].clone());
                i += 1;
            }
            i += 1;
        }
        let ok = render_note(
            &a[1],
            &a[2],
            atoi(&a[3]),
            atof(&a[4]) as f32,
            atof(&a[5]),
            rate,
            &parse_sets(&rest),
            opt(&a, "--release", -1.0),
            0.0,
        );
        std::process::exit(if ok { 0 } else { 1 });
    }
    if a.len() >= 2 && a[0] == "notes" {
        let text = std::fs::read_to_string(&a[1]).unwrap_or_default();
        let mut bad = 0;
        let mut n = 0;
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            if w.len() < 5 || w[0].starts_with('#') {
                continue;
            }
            n += 1;
            let mut cents = 0.0f32;
            for x in &w[5..] {
                if let Some(c) = x.strip_prefix("cents=") {
                    cents = atof(c) as f32;
                }
            }
            let sets: Vec<String> = w[5..].iter().map(|s| s.to_string()).collect();
            if !render_note(
                w[0],
                w[1],
                atoi(w[2]),
                atof(w[3]) as f32,
                atof(w[4]),
                rate,
                &parse_sets(&sets),
                -1.0,
                cents,
            ) {
                bad += 1;
            }
        }
        println!("rendered {} notes, {} failed", n - bad, bad);
        std::process::exit(if bad == 0 { 0 } else { 1 });
    }
    if !a.is_empty() && a[0] == "bench" {
        bench(
            opt(&a, "--model", 0.0) as i32,
            opt(&a, "--voices", 32.0) as i32,
            opt(&a, "--seconds", 2.0),
            rate,
            opt(&a, "--block", 256.0) as i32,
            opt(&a, "--reps", 5.0) as i32,
        );
        return;
    }
    if !a.is_empty() && a[0] == "info" {
        for m in 0..lm::MODEL_COUNT as i32 {
            let t = lm::built_in_table(m);
            let first = t.anchors.first().map(|a| a.key).unwrap_or(0.0);
            let last = t.anchors.last().map(|a| a.key).unwrap_or(0.0);
            let prov: String = t.provenance.iter().map(|b| format!("{b:02x}")).collect();
            println!(
                "{:<14} {:>3} anchors {:>4} modes {:>6} bytes  keys {:.0}-{:.0}  provenance {}",
                lm::model_name(m),
                t.anchors.len(),
                t.modes.len(),
                lm::built_in_table_bytes(m),
                first,
                last,
                prov
            );
        }
        return;
    }
    eprintln!("usage: physmodrender note|notes|bench|info ... (see tools/physmodrender.cpp)");
    std::process::exit(2);
}
