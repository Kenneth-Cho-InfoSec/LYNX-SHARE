// oggdecode: decodes Ogg-in-WAV / Ogg Vorbis files as FL Studio does (src/core/OggVorbis.h) and prints, per file,
// the FNV-1a 64 hash of the planar float32 samples, the frame count, the channels and the sample rate.
// Usage: oggdecode [-o out.f32] file...   (-o writes the first file's planar float32 samples)
//
// Port of tools/oggdecode.cpp.

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out_path: Option<&str> = None;
    let mut first = 0usize;
    if args.len() > 1 && args[0] == "-o" {
        out_path = Some(args[1].as_str());
        first = 2;
    }

    for (i, path) in args.iter().enumerate().skip(first) {
        let bytes = std::fs::read(path).unwrap_or_default();
        let Some(d) = lynx_codecs::oggvorbis::decode(&bytes) else {
            println!("FAIL | {path}");
            continue;
        };
        // NOTE: the C++ tool's literal is 1469598103934665603 (19 digits), not the standard FNV offset basis.
        let mut h: u64 = 1469598103934665603;
        for ch in &d.data {
            for &v in ch {
                for b in v.to_le_bytes() {
                    h = (h ^ b as u64).wrapping_mul(1099511628211);
                }
            }
        }
        let frames = d.data.first().map_or(0, Vec::len);
        println!("H {h:016x} {frames} {} {} | {path}", d.channels, d.sample_rate);
        if out_path.is_some() && i == first {
            if let Ok(mut out) = std::fs::File::create(out_path.unwrap()) {
                for ch in &d.data {
                    let mut buf = Vec::with_capacity(ch.len() * 4);
                    for &v in ch {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                    let _ = out.write_all(&buf);
                }
            }
        }
    }
}
