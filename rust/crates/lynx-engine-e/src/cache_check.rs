//! Port of `src/core/CacheCheck.{h,cpp}`: the integrity check of LYNX's disk caches.
//!
//! A cache file that LYNX reads back as DATA (what plays, or what a choice is made from) carries an XXH3-64 hash of
//! its content, checked on every read. A file that fails it (a changed byte, a file cut short, an older LYNX's file
//! without the hash) is deleted, made again from its source, and one line is logged.
//!
//! Which caches: the time-stretched copies (`*.str`) and the decoded long samples (`*.L.pcm` / `*.R.pcm`), both
//! memory-mapped by `SampleLibrary`; text caches that decide behaviour (`sealText` / `unsealText`); and a sidecar for
//! a file that must keep its own format, such as a video's sound track WAV (`sidecarText` / `sidecarMatches`).
//! Picture-only caches are not checked: a damaged one draws wrong, it never sounds wrong.
//!
//! What it cannot catch: a bit that flips in RAM while the data is being computed (before its hash exists).
//! The hash is [`crate::xxh3`], ported from the vendored xxHash.

use std::sync::{Mutex, OnceLock};

use crate::xxh3;

pub fn hash(data: &[u8]) -> u64 {
    xxh3::hash(data)
}

/// XXH3-64 over several blocks, the same value as [`hash`] of their concatenation (the reference streaming
/// state: stripes are accumulated as they arrive, at most 256 bytes stay pending).
#[derive(Default)]
pub struct Hasher(xxh3::Hasher);

impl Hasher {
    pub fn new() -> Self {
        Self(xxh3::Hasher::new())
    }
    pub fn add(&mut self, data: &[u8]) {
        self.0.add(data);
    }
    pub fn value(&self) -> u64 {
        self.0.value()
    }
}

/// Why a file failed (the log line's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    OldFormat, // an older LYNX's file (no hash): made again once
    Truncated, // shorter (or longer) than its header says
    Mismatch,  // the hash differs: a byte changed
    Unreadable, // not a cache file of this kind at all
}

pub fn describe(v: Verdict) -> &'static str {
    match v {
        Verdict::Ok => "ok",
        Verdict::OldFormat => "an older format without a check",
        Verdict::Truncated => "its size does not match: cut short",
        Verdict::Mismatch => "its content hash does not match: a changed byte",
        Verdict::Unreadable => "not a cache file",
    }
}

// --- the log --------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct LogState {
    file: String,
    last: String,
    rebuilt: i32,
}

fn log_state() -> &'static Mutex<LogState> {
    static STATE: OnceLock<Mutex<LogState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(LogState::default()))
}

pub fn set_log_file(path: &str) {
    log_state().lock().unwrap().file = path.to_string();
}

pub fn report_rebuilt(file: &str, why: Verdict) {
    log_line(&format!("cache file {file} failed its check ({}) and was rebuilt", describe(why)));
}

pub fn report_damaged(file: &str, why: Verdict, outcome: &str) {
    log_line(&format!("cache file {file} was damaged ({}); {outcome}", describe(why)));
}

fn log_line(line: &str) {
    eprintln!("LYNX: {line}");
    let mut state = log_state().lock().unwrap();
    state.rebuilt += 1;
    state.last = line.to_string();
    if state.file.is_empty() {
        return;
    }
    let path = std::path::Path::new(&state.file);
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > 64 * 1024 {
            // kept small: the newest half
            if let Ok(text) = std::fs::read_to_string(path) {
                let cut = text[text.len() / 2..].find('\n').map(|i| i + text.len() / 2);
                if let Some(cut) = cut {
                    let _ = std::fs::write(path, &text[cut + 1..]);
                }
            }
        }
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn rebuilt_count() -> i32 {
    log_state().lock().unwrap().rebuilt
}

pub fn last_report() -> String {
    log_state().lock().unwrap().last.clone()
}

// --- helpers --------------------------------------------------------------------------------------------------------

fn read_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn read_i64(b: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn read_i32(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn read_f64(b: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn hex16(mut v: u64) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = [b'0'; 16];
    for i in (0..16).rev() {
        s[i] = DIGITS[(v & 15) as usize];
        v >>= 4;
    }
    String::from_utf8(s.to_vec()).unwrap()
}

// --- *.str ----------------------------------------------------------------------------------------------------------

pub mod str {
    use super::*;

    pub const MAGIC: [u8; 8] = *b"LYNXSTR2";
    pub const MAGIC_V1: [u8; 8] = *b"LYNXSTR1";
    pub const HEADER_BYTES: usize = 64;
    pub const STEREO_SAME: i32 = -2;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Info {
        pub sample_rate: f64,
        pub frames: i64,
        pub channels: i32,
    }

    impl Info {
        pub fn stored_channels(&self) -> usize {
            if self.channels == STEREO_SAME { 1 } else { self.channels.max(0) as usize }
        }
        pub fn payload_bytes(&self) -> u64 {
            self.frames.max(0) as u64 * self.stored_channels() as u64 * 4
        }
    }

    fn hash_of(header: &[u8], payload: &[u8], second: Option<&[u8]>) -> u64 {
        let mut zeroed = header.to_vec();
        zeroed[32..40].fill(0);
        let mut h = Hasher::new();
        h.add(&zeroed);
        h.add(payload);
        if let Some(second) = second {
            h.add(second);
        }
        h.value()
    }

    /// The header for these samples (`left` and, for channels 2, `right`), its hash filled in.
    pub fn make_header(header: &mut [u8], info: &Info, left: &[f32], right: Option<&[f32]>) {
        header[..HEADER_BYTES].fill(0);
        header[..8].copy_from_slice(&MAGIC);
        header[8..16].copy_from_slice(&info.sample_rate.to_le_bytes());
        header[16..24].copy_from_slice(&info.frames.to_le_bytes());
        header[24..28].copy_from_slice(&info.channels.to_le_bytes());
        let left = f32_bytes(&left[..left.len().min(info.frames.max(0) as usize)]);
        let right = if info.channels == 2 { right.map(|r| f32_bytes(&r[..r.len().min(info.frames.max(0) as usize)])) } else { None };
        let h = hash_of(&header[..HEADER_BYTES], &left, right.as_deref());
        header[32..40].copy_from_slice(&h.to_le_bytes());
    }

    /// The header's fields alone (magic, a sane shape); `file_bytes` is the file's size.
    pub fn read_header(data: &[u8], available: usize, file_bytes: u64, info: &mut Info) -> Verdict {
        if available < 8 {
            return Verdict::Truncated;
        }
        let d = &data[..available.min(data.len())];
        if d.len() < 8 {
            return Verdict::Truncated;
        }
        if d[..8] == MAGIC_V1 {
            return Verdict::OldFormat;
        }
        if available < HEADER_BYTES || d[..8] != MAGIC {
            return if d[..8] == MAGIC { Verdict::Truncated } else { Verdict::Unreadable };
        }
        info.sample_rate = read_f64(d, 8);
        info.frames = read_i64(d, 16);
        info.channels = read_i32(d, 24);
        // (a changed bit in the header's shape is a mismatch: the hash would say so too, but the size must be sane first)
        if info.frames <= 0
            || info.frames > (1i64 << 40)
            || !(info.sample_rate > 0.0 && info.sample_rate < 1.0e7)
            || !(info.channels == 1 || info.channels == 2 || info.channels == STEREO_SAME)
            || read_i32(d, 28) != 0
        {
            return Verdict::Mismatch;
        }
        if d[40..HEADER_BYTES].iter().any(|&b| b != 0) {
            return Verdict::Mismatch;
        }
        if file_bytes != HEADER_BYTES as u64 + info.payload_bytes() {
            return Verdict::Truncated;
        }
        Verdict::Ok
    }

    /// The whole file in memory (mapped or read): header and hash.
    pub fn verify(file: &[u8], info: &mut Info) -> Verdict {
        let shape = read_header(file, file.len(), file.len() as u64, info);
        if shape != Verdict::Ok {
            return shape;
        }
        let stored = read_u64(file, 32);
        let payload = &file[HEADER_BYTES..HEADER_BYTES + info.payload_bytes() as usize];
        if hash_of(&file[..HEADER_BYTES], payload, None) == stored { Verdict::Ok } else { Verdict::Mismatch }
    }
}

// --- *.pcm ----------------------------------------------------------------------------------------------------------

pub mod pcm {
    use super::*;

    pub const MAGIC: [u8; 8] = *b"LYNXPCM2";
    pub const MAGIC_V1: [u8; 8] = *b"LYNXPCM1";
    pub const HEADER_BYTES: usize = 32;
    pub const HASH_OFFSET: usize = 24;

    /// The first 24 bytes (the hash is written at [`HASH_OFFSET`] when the samples are all written).
    pub fn make_header_start(header: &mut [u8], sample_rate: f64, frames: i64) {
        header[..HEADER_BYTES].fill(0);
        header[..8].copy_from_slice(&MAGIC);
        header[8..16].copy_from_slice(&sample_rate.to_le_bytes());
        header[16..24].copy_from_slice(&frames.to_le_bytes());
    }

    /// The whole file in memory: magic, rate and frames as expected, size, hash (`content` false: all but the hash,
    /// for a file this process has just written from the hashed samples).
    pub fn verify(file: &[u8], sample_rate: f64, frames: i64, content: bool) -> Verdict {
        let bytes = file.len();
        if bytes < 8 {
            return Verdict::Truncated;
        }
        if file[..8] == MAGIC_V1 {
            return Verdict::OldFormat;
        }
        if bytes < HEADER_BYTES || file[..8] != MAGIC {
            return if file[..8] == MAGIC { Verdict::Truncated } else { Verdict::Unreadable };
        }
        // (the rate and length are the source file's, from its reader: a header that says otherwise is not this sample's)
        if read_f64(file, 8) != sample_rate || read_i64(file, 16) != frames {
            return Verdict::Mismatch;
        }
        if frames < 0 || bytes as u64 != HEADER_BYTES as u64 + frames as u64 * 4 {
            return Verdict::Truncated;
        }
        if !content {
            return Verdict::Ok;
        }
        let mut h = Hasher::new();
        h.add(&file[..HASH_OFFSET]);
        h.add(&file[HEADER_BYTES..]);
        if h.value() == read_u64(file, HASH_OFFSET) { Verdict::Ok } else { Verdict::Mismatch }
    }
}

// --- text -----------------------------------------------------------------------------------------------------------

const SEAL_PREFIX: &str = "lynx-cache-check xxh3 ";

/// `body` plus a last line "lynx-cache-check xxh3 <16 hex digits>\n" (the hash of body).
pub fn seal_text(body: &str) -> String {
    let mut out = body.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    let h = hash(out.as_bytes());
    out.push_str(SEAL_PREFIX);
    out.push_str(&hex16(h));
    out.push('\n');
    out
}

/// The body when the last line is there and matches (ok); oldFormat when there is no such line (also a file cut short).
pub fn unseal_text(text: &str) -> (Verdict, &str) {
    if text.is_empty() || !text.ends_with('\n') {
        return (Verdict::OldFormat, "");
    }
    let start = text[..text.len() - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &text[start..text.len() - 1];
    if line.len() != SEAL_PREFIX.len() + 16 || !line.starts_with(SEAL_PREFIX) {
        return (Verdict::OldFormat, "");
    }
    let content = &text[..start];
    if hex16(hash(content.as_bytes())) != line[SEAL_PREFIX.len()..] {
        return (Verdict::Mismatch, "");
    }
    (Verdict::Ok, content)
}

// --- a sidecar for a file that must keep its own format --------------------------------------------------------------

/// "lynx-cache-check xxh3 <hex> <size>\n".
pub fn sidecar_text(data: &[u8]) -> String {
    format!("{SEAL_PREFIX}{} {}\n", hex16(hash(data)), data.len())
}

pub fn sidecar_matches(sidecar: &str, data: &[u8]) -> Verdict {
    if !sidecar.starts_with(SEAL_PREFIX) {
        return Verdict::OldFormat;
    }
    let expected = sidecar_text(data);
    if sidecar == expected {
        return Verdict::Ok;
    }
    // (the size first: a file cut short says so)
    if let Some(space) = sidecar[SEAL_PREFIX.len()..].find(' ').map(|i| i + SEAL_PREFIX.len()) {
        if sidecar[space + 1..] != expected[expected[SEAL_PREFIX.len()..].find(' ').map(|i| i + SEAL_PREFIX.len()).unwrap() + 1..] {
            return Verdict::Truncated;
        }
    }
    Verdict::Mismatch
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: usize, f: f32) -> Vec<f32> {
        (0..n).map(|i| 0.5 * (f * i as f32).sin()).collect()
    }

    fn str_file(left: &[f32], right: &[f32], channels: i32) -> Vec<u8> {
        let info = str::Info { sample_rate: 44100.0, frames: left.len() as i64, channels };
        let mut header = vec![0u8; str::HEADER_BYTES];
        str::make_header(&mut header, &info, left, Some(right));
        header.extend(f32_bytes(left));
        if channels == 2 {
            header.extend(f32_bytes(right));
        }
        header
    }

    fn pcm_file(samples: &[f32], rate: f64) -> Vec<u8> {
        let mut header = [0u8; pcm::HEADER_BYTES];
        pcm::make_header_start(&mut header, rate, samples.len() as i64);
        let mut h = Hasher::new();
        h.add(&header[..pcm::HASH_OFFSET]);
        h.add(&f32_bytes(samples));
        header[pcm::HASH_OFFSET..pcm::HASH_OFFSET + 8].copy_from_slice(&h.value().to_le_bytes());
        let mut file = header.to_vec();
        file.extend(f32_bytes(samples));
        file
    }

    #[test]
    fn cachecheck190tg_xxh3_is_the_reference_hash_and_the_streaming_one_matches() {
        assert_eq!(hash(b""), 0x2D06_8005_38D3_94C2); // (XXH3_64bits of nothing, xxHash's own test vector)
        let data = wave(5000, 0.01);
        let bytes = f32_bytes(&data);
        let whole = hash(&bytes);
        for cut in [0, 1, 63, 240, 4097, bytes.len()] {
            let mut h = Hasher::new();
            h.add(&bytes[..cut]);
            h.add(&bytes[cut..]);
            assert_eq!(h.value(), whole);
        }
    }

    #[test]
    fn cachecheck190tg_a_stretched_copy_finds_every_flipped_byte_a_cut_and_the_old_format() {
        let left = wave(300, 0.02);
        let right = wave(300, 0.037);
        for channels in [1, 2, str::STEREO_SAME] {
            let file = str_file(&left, &right, channels);
            let mut info = str::Info::default();
            assert_eq!(str::verify(&file, &mut info), Verdict::Ok);
            assert_eq!((info.frames, info.channels, info.sample_rate), (300, channels, 44100.0));
            assert_eq!(file.len() as u64, str::HEADER_BYTES as u64 + info.payload_bytes());
            // every byte, flipped one at a time (bit 6, and bit 0)
            let mut found = 0;
            let mut tried = 0;
            for i in 0..file.len() {
                for mask in [0x40u8, 0x01] {
                    let mut damaged = file.clone();
                    damaged[i] ^= mask;
                    tried += 1;
                    if str::verify(&damaged, &mut info) != Verdict::Ok {
                        found += 1;
                    }
                }
            }
            assert_eq!(found, tried);
            // cut short, one byte longer, nothing
            assert_eq!(str::verify(&file[..file.len() - 1], &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&file[..file.len() - 4 * 37], &mut info), Verdict::Truncated);
            let mut longer = file.clone();
            longer.push(0);
            assert_eq!(str::verify(&longer, &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&file[..40], &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&[], &mut info), Verdict::Truncated);
            // the header read alone (the reader's first step): the size it promises against the file's
            assert_eq!(str::read_header(&file, str::HEADER_BYTES, file.len() as u64, &mut info), Verdict::Ok);
            assert_eq!(str::read_header(&file, str::HEADER_BYTES, file.len() as u64 - 4, &mut info), Verdict::Truncated);
        }
        // version 1 (rounds 165i..190tf): 32 bytes, "LYNXSTR1", no hash
        let mut v1 = str::MAGIC_V1.to_vec();
        v1.extend_from_slice(&44100.0f64.to_le_bytes());
        v1.extend_from_slice(&(left.len() as i64).to_le_bytes());
        v1.extend_from_slice(&1i32.to_le_bytes());
        v1.extend_from_slice(&0i32.to_le_bytes());
        v1.extend(f32_bytes(&left));
        let mut info = str::Info::default();
        assert_eq!(str::verify(&v1, &mut info), Verdict::OldFormat);
        assert_eq!(str::read_header(&v1, 32, v1.len() as u64, &mut info), Verdict::OldFormat);
        let junk = vec![b'x'; 200];
        assert_eq!(str::verify(&junk, &mut info), Verdict::Unreadable);
    }

    #[test]
    fn cachecheck190tg_a_decoded_sample_file_finds_every_flipped_byte_a_cut_and_the_old_format() {
        let samples = wave(400, 0.013);
        let file = pcm_file(&samples, 48000.0);
        assert_eq!(file.len(), pcm::HEADER_BYTES + samples.len() * 4);
        assert_eq!(pcm::verify(&file, 48000.0, 400, true), Verdict::Ok);
        let mut found = 0;
        for i in 0..file.len() {
            let mut damaged = file.clone();
            damaged[i] ^= 0x40;
            if pcm::verify(&damaged, 48000.0, 400, true) != Verdict::Ok {
                found += 1;
            }
        }
        assert_eq!(found, file.len());
        // the source's rate or length changed: not this sample's file
        assert_eq!(pcm::verify(&file, 44100.0, 400, true), Verdict::Mismatch);
        assert_eq!(pcm::verify(&file, 48000.0, 399, true), Verdict::Mismatch);
        assert_eq!(pcm::verify(&file[..file.len() - 4], 48000.0, 400, true), Verdict::Truncated);
        assert_eq!(pcm::verify(&file[..3], 48000.0, 400, true), Verdict::Truncated);
        let mut v1 = file.clone();
        v1[..8].copy_from_slice(&pcm::MAGIC_V1);
        v1[24..32].fill(0);
        assert_eq!(pcm::verify(&v1, 48000.0, 400, true), Verdict::OldFormat);
    }

    #[test]
    fn cachecheck190tg_sealed_text_finds_every_flipped_byte_and_a_cut() {
        let body = "LYNX FL plugin database cache 1\nF\tC:\\path\\Alpha.nfo\t120\t99\t1\nE\tAlpha\tVendor\nend\n";
        let sealed = seal_text(body);
        let (v, back) = unseal_text(&sealed);
        assert_eq!(v, Verdict::Ok);
        assert_eq!(back, body);
        assert_eq!(sealed.len(), body.len() + 39); // ("lynx-cache-check xxh3 " + 16 hex digits + "\n")
        let mut found = 0;
        for i in 0..sealed.len() {
            let mut damaged = sealed.clone().into_bytes();
            damaged[i] ^= 0x40;
            if unseal_text(&String::from_utf8_lossy(&damaged)).0 != Verdict::Ok {
                found += 1;
            }
        }
        assert_eq!(found, sealed.len());
        // cut short (the last line gone or broken), the old format (no line), nothing
        assert_eq!(unseal_text(&sealed[..sealed.len() - 1]).0, Verdict::OldFormat);
        assert_eq!(unseal_text(&sealed[..sealed.len() - 20]).0, Verdict::OldFormat);
        assert_eq!(unseal_text(body).0, Verdict::OldFormat);
        assert_eq!(unseal_text("").0, Verdict::OldFormat);
        // an empty body and a body without its last newline
        let empty = seal_text("");
        let (v, back) = unseal_text(&empty);
        assert_eq!((v, back), (Verdict::Ok, ""));
        let two = seal_text("a\nb");
        let (v, back) = unseal_text(&two);
        assert_eq!((v, back), (Verdict::Ok, "a\nb\n"));
    }

    #[test]
    fn cachecheck190tg_a_sidecar_finds_a_changed_byte_and_a_changed_size() {
        let data = wave(1000, 0.05);
        let bytes = f32_bytes(&data);
        let side = sidecar_text(&bytes);
        assert_eq!(sidecar_matches(&side, &bytes), Verdict::Ok);
        let mut changed = data.clone();
        changed[500] = changed[500].next_up();
        assert_eq!(sidecar_matches(&side, &f32_bytes(&changed)), Verdict::Mismatch);
        assert_eq!(sidecar_matches(&side, &bytes[..bytes.len() - 4]), Verdict::Truncated);
        assert_eq!(sidecar_matches("", &bytes), Verdict::OldFormat);
    }

    #[test]
    fn cachecheck190tg_the_soundfont_index_drops_a_damaged_or_old_file() {
        use lynx_core_g::soundfont_index::{IndexedFont, PresetIndex};
        use lynx_core_g::soundfont_program::PresetInfo;

        let dir = std::env::temp_dir().join(format!("lynx-engine-e-cc190tg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index_path = dir.join("soundfont-index.txt");
        let path = index_path.to_str().unwrap();
        let fonts = vec![IndexedFont {
            path: "/fonts/Piano.sf2".into(),
            name: "Piano".into(),
            size: 1234,
            time: 5678,
            presets: vec![PresetInfo { name: "Grand".into(), bank: 0, program: 1 }],
        }];
        let text = PresetIndex::to_text(&fonts);
        let write = |s: &str| std::fs::write(&index_path, s).unwrap();

        // a sealed file is read
        write(&seal_text(&text));
        let read = |p: &str| {
            let index = PresetIndex::new();
            index.set_cache_file(p);
            index.fonts()
        };
        let back = read(path);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].presets.len(), 1);
        assert_eq!(back[0].presets[0].name, "Grand");

        // a flipped bit in a preset's program ("1" -> "q"): dropped
        let mut damaged = seal_text(&text).into_bytes();
        let at = damaged.windows(3).position(|w| w == b"\t0\t").unwrap() + 3;
        damaged[at] ^= 0x40;
        write(std::str::from_utf8(&damaged).unwrap());
        assert_eq!(unseal_text(std::str::from_utf8(&damaged).unwrap()).0, Verdict::Mismatch);
        assert!(read(path).is_empty());

        // an older file (no hash line): dropped
        write(&text);
        assert_eq!(unseal_text(&text).0, Verdict::OldFormat);
        assert!(read(path).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
