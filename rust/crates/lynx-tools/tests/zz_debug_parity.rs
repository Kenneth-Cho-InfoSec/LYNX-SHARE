// temporary debug harness, removed after diagnosis
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}
fn inc(r: &Path, sub: &str) -> String {
    format!("-I{}", r.join(sub).display())
}
fn compile(name: &str, args: Vec<String>, lib: &str) -> Option<PathBuf> {
    let out = std::env::temp_dir().join(format!("dbg-{}-{}", std::process::id(), name));
    if !root().join(lib).exists() {
        return None;
    }
    let mut cmd = Command::new("g++");
    cmd.args(["-O2"]).args(&args).args(["-o"]).arg(&out);
    let st = cmd.status().ok()?;
    st.success().then_some(out)
}
fn run(bin: &Path, args: &[&str]) -> (Vec<u8>, Vec<u8>, Option<i32>) {
    let out = Command::new(bin).args(args).output().unwrap();
    (out.stdout, out.stderr, out.status.code())
}
fn make_mod() -> Vec<u8> {
    let mut b = vec![0u8; 1084];
    b[..9].copy_from_slice(b"test.mod ");
    let h = 20;
    b[h..h + 6].copy_from_slice(b"square");
    b[h + 22..h + 24].copy_from_slice(&64u16.to_be_bytes());
    b[h + 25] = 64;
    b[h + 28..h + 30].copy_from_slice(&64u16.to_be_bytes());
    b[950] = 1;
    b[1080..1084].copy_from_slice(b"M.K.");
    let mut pat = vec![0u8; 64 * 4 * 4];
    pat[0] = 0x01;
    pat[1] = 0xac;
    pat[2] = 0x10;
    pat[(32 * 4) * 4 + 2] = 0x0c;
    b.extend_from_slice(&pat);
    for i in 0..128 {
        b.push(if (i / 16) % 2 == 0 { 80u8 } else { 0u8.wrapping_sub(80) });
    }
    b
}
fn wav_data(b: &[u8]) -> Vec<i16> {
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let len = u32::from_le_bytes([b[pos + 4], b[pos + 5], b[pos + 6], b[pos + 7]]) as usize;
        if &b[pos..pos + 4] == b"data" {
            return b[pos + 8..(pos + 8 + len).min(b.len())]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
        }
        pos += 8 + len + (len & 1);
    }
    Vec::new()
}
fn correlation(a: &[i16], b: &[i16]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let (ma, mb) = (
        a[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64,
        b[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64,
    );
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        cov += (a[i] as f64 - ma) * (b[i] as f64 - mb);
        va += (a[i] as f64 - ma).powi(2);
        vb += (b[i] as f64 - mb).powi(2);
    }
    cov / (va * vb).sqrt().max(1e-12)
}

#[test]
fn debug_modrender() {
    let r = root();
    let cpp = compile(
        "modrender",
        vec![
            "-std=c++17".into(),
            inc(&r, "third_party/libxmp-lite/include/libxmp-lite"),
            r.join("tools/modrender.cpp").display().to_string(),
            r.join("build-cpp/liblibxmp_lite.a").display().to_string(),
            "-lpthread".into(),
        ],
        "build-cpp/liblibxmp_lite.a",
    )
    .expect("cpp build");
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_modrender"));
    let module = std::env::temp_dir().join(format!("dbg-{}.mod", std::process::id()));
    std::fs::write(&module, make_mod()).unwrap();
    let (cw, rw) = (
        std::env::temp_dir().join(format!("dbg-{}-cpp.wav", std::process::id())),
        std::env::temp_dir().join(format!("dbg-{}-rust.wav", std::process::id())),
    );
    let extra = ["--rate", "44100", "--interp", "linear"];
    let mut ca = vec![module.to_str().unwrap(), cw.to_str().unwrap()];
    ca.extend_from_slice(&extra);
    let mut ra = vec![module.to_str().unwrap(), rw.to_str().unwrap()];
    ra.extend_from_slice(&extra);
    let (cs, ce, cc) = run(&cpp, &ca);
    let (rs, re, rc) = run(&rust, &ra);
    println!("cpp status {cc:?} stderr {:?} stdout {:?}", String::from_utf8_lossy(&ce), String::from_utf8_lossy(&cs));
    println!("rust status {rc:?} stderr {:?} stdout {:?}", String::from_utf8_lossy(&re), String::from_utf8_lossy(&rs));
    let cb = std::fs::read(&cw).unwrap();
    let rb = std::fs::read(&rw).unwrap();
    let cp = wav_data(&cb);
    let rp = wav_data(&rb);
    println!("raw wav bytes cpp {} rust {}", cb.len(), rb.len());
    println!("samples cpp {} rust {} (stereo frames {} vs {})", cp.len(), rp.len(), cp.len() / 2, rp.len() / 2);
    let n = cp.len().min(rp.len());
    let mut diffs = 0usize;
    let mut maxd = 0i32;
    let mut first = Vec::new();
    for i in 0..n {
        let d = (cp[i] as i32 - rp[i] as i32).abs();
        if d != 0 {
            diffs += 1;
            maxd = maxd.max(d);
            if first.len() < 24 {
                first.push((i, cp[i], rp[i], d));
            }
        }
    }
    println!("differing samples {diffs}/{n}, max abs diff {maxd}");
    println!("first diffs (idx, cpp, rust, abs): {:?}", &first[..first.len().min(16)]);
    println!("correlation aligned {:.6}", correlation(&cp, &rp));
    let cl: Vec<i16> = cp.iter().step_by(2).copied().collect();
    let cr: Vec<i16> = cp.iter().skip(1).step_by(2).copied().collect();
    let rl: Vec<i16> = rp.iter().step_by(2).copied().collect();
    let rr: Vec<i16> = rp.iter().skip(1).step_by(2).copied().collect();
    println!("corr L {:.6} R {:.6} cross L/R {:.6}",
        correlation(&cl, &rl), correlation(&cr, &rr), correlation(&cl, &rr));
    println!("first frames (cppL,cppR) (rustL,rustR):");
    for i in 0..8 {
        if 2 * i + 1 < cp.len() && 2 * i + 1 < rp.len() {
            println!("  {}: ({}, {}) ({}, {})", i, cp[2 * i], cp[2 * i + 1], rp[2 * i], rp[2 * i + 1]);
        }
    }
    // best lag search on a window to see time offset
    let mut best = (0i64, f64::MIN);
    let win = (44100 * 2).min(n);
    for lag in (-2205i64..=2205).step_by(1) {
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..win {
            let j = i as i64 + lag;
            if j < 0 || j >= n as i64 { continue; }
            a.push(cp[i]);
            b.push(rp[j as usize]);
        }
        let c = correlation(&a, &b);
        if c > best.1 {
            best = (lag, c);
        }
    }
    println!("best lag over first {} samples: lag {} corr {:.6}", win, best.0, best.1);
    // per-second correlation
    for s in 0..((n / 88200) + 1).min(12) {
        let lo = s * 88200;
        let hi = ((s + 1) * 88200).min(n);
        if hi > lo {
            println!("  second {}: corr {:.4}", s, correlation(&cp[lo..hi], &rp[lo..hi]));
        }
    }
    for interp in ["nearest", "linear", "spline"] {
        let (cw2, rw2) = (
            std::env::temp_dir().join(format!("dbg-{}-cpp-{}.wav", std::process::id(), interp)),
            std::env::temp_dir().join(format!("dbg-{}-rust-{}.wav", std::process::id(), interp)),
        );
        let ex = ["--rate", "44100", "--interp", interp];
        let mut ca = vec![module.to_str().unwrap(), cw2.to_str().unwrap()];
        ca.extend_from_slice(&ex);
        let mut ra = vec![module.to_str().unwrap(), rw2.to_str().unwrap()];
        ra.extend_from_slice(&ex);
        run(&cpp, &ca);
        run(&rust, &ra);
        let c2 = wav_data(&std::fs::read(&cw2).unwrap());
        let r2 = wav_data(&std::fs::read(&rw2).unwrap());
        println!("interp {interp}: len {} vs {}, corr {:.6}", c2.len(), r2.len(), correlation(&c2, &r2));
        let _ = std::fs::remove_file(&cw2);
        let _ = std::fs::remove_file(&rw2);
    }
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&module);
    let _ = std::fs::remove_file(&cw);
    let _ = std::fs::remove_file(&rw);
}
