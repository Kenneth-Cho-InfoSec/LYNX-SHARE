//! Dump planar f32 PCM of a decoded Ogg file (or Ogg-in-WAV).
//! Usage: dump <in.ogg> <out.f32> [--hash]

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bytes = std::fs::read(&args[0]).expect("read input");
    let d = lynx_codecs_b::decode(&bytes).expect("decode");
    let mut h: u64 = 1469598103934665603;
    let mut out = std::fs::File::create(&args[1]).expect("create output");
    for ch in &d.data {
        for &v in ch {
            for b in v.to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(1099511628211);
            }
            out.write_all(&v.to_le_bytes()).unwrap();
        }
    }
    println!(
        "H {h:016x} {} {} {}",
        d.data[0].len(),
        d.channels,
        d.sample_rate
    );
}
