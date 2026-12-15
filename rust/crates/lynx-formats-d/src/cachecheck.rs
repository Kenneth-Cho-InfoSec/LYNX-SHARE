//! The disk caches' integrity check. Port of `src/core/CacheCheck.{h,cpp}`.
//!
//! A cache file that LYNX reads back as data (what plays, or what a choice is made from) carries an
//! XXH3-64 hash of its content, checked on every read. A file that fails it (a changed byte, a file cut
//! short, an older LYNX's file without the hash) is deleted, made again from its source, and one line is
//! logged. Picture-only caches are not checked.
//!
//! XXH3 is the vendored xxHash (`third_party/xxhash`) through a small C shim: the hashes must stay
//! bit-exact with files other LYNX versions wrote. Everything else here is Rust.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

mod ffi {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct State {
        _private: [u8; 0],
    }

    unsafe extern "C" {
        pub fn lynx_xxh3_64(data: *const c_void, len: usize) -> u64;
        pub fn lynx_xxh3_new() -> *mut State;
        pub fn lynx_xxh3_add(state: *mut State, data: *const c_void, len: usize);
        pub fn lynx_xxh3_value(state: *const State) -> u64;
        pub fn lynx_xxh3_free(state: *mut State);
    }
}

/// XXH3-64 of a block (seed 0).
pub fn hash(data: &[u8]) -> u64 {
    // SAFETY: the pointer and length describe `data`; xxHash only reads them.
    unsafe { ffi::lynx_xxh3_64(data.as_ptr() as *const std::ffi::c_void, data.len()) }
}

/// XXH3-64 over several blocks, the same value as `hash` of their concatenation.
pub struct Hasher {
    state: *mut ffi::State,
}

impl Hasher {
    pub fn new() -> Self {
        // SAFETY: a fresh state owned by this Hasher, freed in Drop.
        Self { state: unsafe { ffi::lynx_xxh3_new() } }
    }

    pub fn add(&mut self, data: &[u8]) {
        // SAFETY: the state is live and the block is readable for its length.
        unsafe { ffi::lynx_xxh3_add(self.state, data.as_ptr() as *const std::ffi::c_void, data.len()) }
    }

    pub fn value(&self) -> u64 {
        // SAFETY: the state is live; digest does not consume it.
        unsafe { ffi::lynx_xxh3_value(self.state) }
    }
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Hasher {
    fn drop(&mut self) {
        // SAFETY: allocated by lynx_xxh3_new and freed once.
        unsafe { ffi::lynx_xxh3_free(self.state) }
    }
}

/// Why a file failed (the log line's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    /// An older LYNX's file (no hash): made again once.
    OldFormat,
    /// Shorter (or longer) than its header says.
    Truncated,
    /// The hash differs: a byte changed.
    Mismatch,
    /// Not a cache file of this kind at all.
    Unreadable,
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

// ------------------------------------------------------------------------------------- the log

static REBUILT: AtomicI32 = AtomicI32::new(0);
static LOG: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

fn log_line(line: &str) {
    REBUILT.fetch_add(1, Ordering::Relaxed);
    eprintln!("LYNX: {line}");
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    log.1 = line.to_string();
    if log.0.is_empty() {
        return;
    }
    let path = std::path::PathBuf::from(&log.0);
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 64 * 1024 {
            if let Ok(text) = std::fs::read(&path) {
                let _ = std::fs::write(&path, trim_log(&text));
            }
        }
    }
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

/// A log kept under 64 KB (`logLine` in the C++): past the middle, everything up to the next newline
/// is cut away (the newest half); no newline there at all leaves an empty log (the C++ truncates the
/// file either way). Bytes, not text: log lines carry file paths, which need not be UTF-8.
fn trim_log(text: &[u8]) -> &[u8] {
    match text[text.len() / 2..].iter().position(|b| *b == b'\n') {
        Some(at) => &text[text.len() / 2 + at + 1..],
        None => &[],
    }
}

pub fn set_log_file(path: &str) {
    LOG.lock().unwrap_or_else(|e| e.into_inner()).0 = path.to_string();
}

pub fn report_rebuilt(file: &str, why: Verdict) {
    log_line(&format!("cache file {file} failed its check ({}) and was rebuilt", describe(why)));
}

pub fn report_damaged(file: &str, why: Verdict, outcome: &str) {
    log_line(&format!("cache file {file} was damaged ({}); {outcome}", describe(why)));
}

pub fn rebuilt_count() -> i32 {
    REBUILT.load(Ordering::Relaxed)
}

pub fn last_report() -> String {
    LOG.lock().unwrap_or_else(|e| e.into_inner()).1.clone()
}

// ------------------------------------------------------------------------------------- helpers

fn put_u64(at: &mut [u8], v: u64) {
    at[..8].copy_from_slice(&v.to_le_bytes());
}

fn get_u64(at: &[u8]) -> u64 {
    u64::from_le_bytes(at[..8].try_into().unwrap())
}

fn get_i64(at: &[u8]) -> i64 {
    i64::from_le_bytes(at[..8].try_into().unwrap())
}

fn get_f64(at: &[u8]) -> f64 {
    f64::from_le_bytes(at[..8].try_into().unwrap())
}

fn get_i32(at: &[u8]) -> i32 {
    i32::from_le_bytes(at[..4].try_into().unwrap())
}

fn hex16(mut v: u64) -> String {
    let digits = b"0123456789abcdef";
    let mut s = [b'0'; 16];
    for i in (0..16).rev() {
        s[i] = digits[(v & 15) as usize];
        v >>= 4;
    }
    String::from_utf8(s.to_vec()).unwrap()
}

// ------------------------------------------------------------------------------------- *.str

pub mod str {
    use super::*;

    pub const MAGIC: &[u8; 8] = b"LYNXSTR2";
    pub const MAGIC_V1: &[u8; 8] = b"LYNXSTR1";
    pub const HEADER_BYTES: usize = 64;
    /// A stereo file whose two channels are the same samples (one channel stored).
    pub const STEREO_SAME: i32 = -2;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Info {
        pub sample_rate: f64,
        pub frames: i64,
        pub channels: i32,
    }

    impl Info {
        pub fn stored_channels(&self) -> usize {
            if self.channels == STEREO_SAME {
                1
            } else {
                self.channels.max(0) as usize
            }
        }

        pub fn payload_bytes(&self) -> u64 {
            self.frames.max(0) as u64 * self.stored_channels() as u64 * 4
        }
    }

    fn hash_of(header: &[u8; HEADER_BYTES], payload: &[u8], second: Option<&[u8]>) -> u64 {
        let mut zeroed = *header;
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
    pub fn make_header(header: &mut [u8; HEADER_BYTES], info: &Info, left: &[f32], right: Option<&[f32]>) {
        header.fill(0);
        header[0..8].copy_from_slice(MAGIC);
        header[8..16].copy_from_slice(&info.sample_rate.to_le_bytes());
        header[16..24].copy_from_slice(&info.frames.to_le_bytes());
        header[24..28].copy_from_slice(&info.channels.to_le_bytes());
        let left_bytes: Vec<u8> = left.iter().flat_map(|v| v.to_le_bytes()).collect();
        let right_bytes: Vec<u8> = right.map(|r| r.iter().flat_map(|v| v.to_le_bytes()).collect()).unwrap_or_default();
        let h = hash_of(
            header,
            &left_bytes,
            if info.channels == 2 {
                Some(&right_bytes)
            } else {
                None
            },
        );
        put_u64(&mut header[32..], h);
    }

    /// The header's fields alone (magic, a sane shape); `file_bytes` the file's size:
    /// [`Verdict::Truncated`] when it doesn't fit.
    pub fn read_header(data: &[u8], available: usize, file_bytes: u64, info: &mut Info) -> Verdict {
        let available = available.min(data.len());
        let d = &data[..available];
        if available < 8 {
            return Verdict::Truncated;
        }
        if &d[0..8] == MAGIC_V1 {
            return Verdict::OldFormat;
        }
        if available < HEADER_BYTES || &d[0..8] != MAGIC {
            return if &d[0..8] == MAGIC { Verdict::Truncated } else { Verdict::Unreadable };
        }
        info.sample_rate = get_f64(&d[8..]);
        info.frames = get_i64(&d[16..]);
        info.channels = get_i32(&d[24..]);
        // (a changed bit in the header's shape is a mismatch: the hash would say so too, but the size below must be sane first)
        if info.frames <= 0
            || info.frames > (1i64 << 40)
            || !(info.sample_rate > 0.0 && info.sample_rate < 1.0e7)
            || !(info.channels == 1 || info.channels == 2 || info.channels == STEREO_SAME)
            || get_i32(&d[28..]) != 0
        {
            return Verdict::Mismatch;
        }
        if d[40..HEADER_BYTES].iter().any(|b| *b != 0) {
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
        let mut header = [0u8; HEADER_BYTES];
        header.copy_from_slice(&file[..HEADER_BYTES]);
        let stored = get_u64(&header[32..]);
        let payload = &file[HEADER_BYTES..HEADER_BYTES + info.payload_bytes() as usize];
        if hash_of(&header, payload, None) == stored {
            Verdict::Ok
        } else {
            Verdict::Mismatch
        }
    }
}

// ------------------------------------------------------------------------------------- *.pcm

pub mod pcm {
    use super::*;

    pub const MAGIC: &[u8; 8] = b"LYNXPCM2";
    pub const MAGIC_V1: &[u8; 8] = b"LYNXPCM1";
    pub const HEADER_BYTES: usize = 32;
    pub const HASH_OFFSET: usize = 24;

    /// The first 24 bytes (the hash is written at [`HASH_OFFSET`] when the samples are all written).
    pub fn make_header_start(header: &mut [u8; HEADER_BYTES], sample_rate: f64, frames: i64) {
        header.fill(0);
        header[0..8].copy_from_slice(MAGIC);
        header[8..16].copy_from_slice(&sample_rate.to_le_bytes());
        header[16..24].copy_from_slice(&frames.to_le_bytes());
    }

    /// The whole file in memory: magic, rate and frames as expected, size, hash (`content` false: all
    /// but the hash, for a file this process has just written from the hashed samples).
    pub fn verify(file: &[u8], sample_rate: f64, frames: i64, content: bool) -> Verdict {
        if file.len() < 8 {
            return Verdict::Truncated;
        }
        if &file[0..8] == MAGIC_V1 {
            return Verdict::OldFormat;
        }
        if file.len() < HEADER_BYTES || &file[0..8] != MAGIC {
            return if &file[0..8] == MAGIC { Verdict::Truncated } else { Verdict::Unreadable };
        }
        // (the rate and length are the source file's, from its reader: a header that says otherwise is not this sample's)
        if get_f64(&file[8..]) != sample_rate || get_i64(&file[16..]) != frames {
            return Verdict::Mismatch;
        }
        if frames < 0 || file.len() as u64 != HEADER_BYTES as u64 + frames as u64 * 4 {
            return Verdict::Truncated;
        }
        if !content {
            return Verdict::Ok;
        }
        let mut h = Hasher::new();
        h.add(&file[..HASH_OFFSET]);
        h.add(&file[HEADER_BYTES..]);
        if h.value() == get_u64(&file[HASH_OFFSET..]) {
            Verdict::Ok
        } else {
            Verdict::Mismatch
        }
    }
}

// ------------------------------------------------------------------------------------- text / sidecar

const SEAL_PREFIX: &str = "lynx-cache-check xxh3 ";

/// `body` plus a last line `lynx-cache-check xxh3 <16 hex digits>\n` (the hash of `body`).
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

/// The body when the last line is there and matches ([`Verdict::Ok`]); [`Verdict::OldFormat`] when
/// there is no such line (also a file cut short).
pub fn unseal_text(text: &str) -> (Verdict, &str) {
    if text.is_empty() || !text.ends_with('\n') {
        return (Verdict::OldFormat, "");
    }
    let line_start = text[..text.len() - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &text[line_start..text.len() - 1];
    if line.len() != SEAL_PREFIX.len() + 16 || !line.starts_with(SEAL_PREFIX) {
        return (Verdict::OldFormat, "");
    }
    let content = &text[..line_start];
    if hex16(hash(content.as_bytes())) != line[SEAL_PREFIX.len()..] {
        return (Verdict::Mismatch, "");
    }
    (Verdict::Ok, content)
}

/// `"lynx-cache-check xxh3 <hex> <size>\n"` for a file that must keep its own format.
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
    let size_at = |s: &str| s[SEAL_PREFIX.len()..].find(' ').map(|i| SEAL_PREFIX.len() + i + 1);
    match (size_at(sidecar), size_at(&expected)) {
        (Some(a), Some(b)) if sidecar[a..] != expected[b..] => Verdict::Truncated,
        _ => Verdict::Mismatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: usize, f: f32) -> Vec<f32> {
        (0..n).map(|i| 0.5 * (f * i as f32).sin()).collect()
    }

    fn str_file(left: &[f32], right: Option<&[f32]>, channels: i32) -> Vec<u8> {
        let info = str::Info { sample_rate: 44100.0, frames: left.len() as i64, channels };
        let mut header = [0u8; str::HEADER_BYTES];
        str::make_header(&mut header, &info, left, right);
        let mut file = header.to_vec();
        for v in left {
            file.extend_from_slice(&v.to_le_bytes());
        }
        if channels == 2 {
            for v in right.unwrap() {
                file.extend_from_slice(&v.to_le_bytes());
            }
        }
        file
    }

    fn pcm_file(samples: &[f32], rate: f64) -> Vec<u8> {
        let mut header = [0u8; pcm::HEADER_BYTES];
        pcm::make_header_start(&mut header, rate, samples.len() as i64);
        let mut h = Hasher::new();
        h.add(&header[..pcm::HASH_OFFSET]);
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        h.add(&bytes);
        put_u64(&mut header[pcm::HASH_OFFSET..], h.value());
        let mut file = header.to_vec();
        file.extend_from_slice(&bytes);
        file
    }

    #[test]
    fn xxh3_is_the_reference_hash_and_the_streaming_one_matches() {
        assert_eq!(hash(&[]), 0x2D06_8005_38D3_94C2); // (xxHash's own test vector)
        let data = wave(5000, 0.01);
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let whole = hash(&bytes);
        for cut in [0, 1, 63, 240, 4097, bytes.len()] {
            let mut h = Hasher::new();
            h.add(&bytes[..cut]);
            h.add(&bytes[cut..]);
            assert_eq!(h.value(), whole, "cut {cut}");
        }
    }

    #[test]
    fn a_stretched_copy_finds_every_flipped_byte_a_cut_and_the_old_format() {
        let left = wave(300, 0.02);
        let right = wave(300, 0.037);
        for channels in [1, 2, str::STEREO_SAME] {
            let file = str_file(&left, Some(&right), channels);
            let mut info = str::Info::default();
            assert_eq!(str::verify(&file, &mut info), Verdict::Ok);
            assert_eq!((info.frames, info.channels, info.sample_rate), (300, channels, 44100.0));
            assert_eq!(file.len() as u64, str::HEADER_BYTES as u64 + info.payload_bytes());
            for i in 0..file.len() {
                for mask in [0x40u8, 0x01] {
                    let mut damaged = file.clone();
                    damaged[i] ^= mask;
                    assert_ne!(str::verify(&damaged, &mut info), Verdict::Ok, "byte {i} mask {mask}");
                }
            }
            assert_eq!(str::verify(&file[..file.len() - 1], &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&file[..file.len() - 4 * 37], &mut info), Verdict::Truncated);
            let mut longer = file.clone();
            longer.push(0);
            assert_eq!(str::verify(&longer, &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&file[..40], &mut info), Verdict::Truncated);
            assert_eq!(str::verify(&[], &mut info), Verdict::Truncated);
            assert_eq!(str::read_header(&file, str::HEADER_BYTES, file.len() as u64, &mut info), Verdict::Ok);
            assert_eq!(str::read_header(&file, str::HEADER_BYTES, file.len() as u64 - 4, &mut info), Verdict::Truncated);
        }
        // version 1: 32 bytes, no hash
        let mut v1 = str::MAGIC_V1.to_vec();
        v1.extend_from_slice(&44100.0f64.to_le_bytes());
        v1.extend_from_slice(&(left.len() as i64).to_le_bytes());
        v1.extend_from_slice(&1i32.to_le_bytes());
        v1.extend_from_slice(&0i32.to_le_bytes());
        for v in &left {
            v1.extend_from_slice(&v.to_le_bytes());
        }
        let mut info = str::Info::default();
        assert_eq!(str::verify(&v1, &mut info), Verdict::OldFormat);
        assert_eq!(str::read_header(&v1, 32, v1.len() as u64, &mut info), Verdict::OldFormat);
        assert_eq!(str::verify(&[b'x'; 200], &mut info), Verdict::Unreadable);
    }

    #[test]
    fn a_decoded_sample_file_finds_every_flipped_byte_a_cut_and_the_old_format() {
        let samples = wave(400, 0.013);
        let file = pcm_file(&samples, 48000.0);
        assert_eq!(file.len(), pcm::HEADER_BYTES + samples.len() * 4);
        assert_eq!(pcm::verify(&file, 48000.0, 400, true), Verdict::Ok);
        for i in 0..file.len() {
            let mut damaged = file.clone();
            damaged[i] ^= 0x40;
            assert_ne!(pcm::verify(&damaged, 48000.0, 400, true), Verdict::Ok, "byte {i}");
        }
        assert_eq!(pcm::verify(&file, 44100.0, 400, true), Verdict::Mismatch);
        assert_eq!(pcm::verify(&file, 48000.0, 399, true), Verdict::Mismatch);
        assert_eq!(pcm::verify(&file[..file.len() - 4], 48000.0, 400, true), Verdict::Truncated);
        assert_eq!(pcm::verify(&file[..3], 48000.0, 400, true), Verdict::Truncated);
        let mut v1 = file.clone();
        v1[0..8].copy_from_slice(pcm::MAGIC_V1);
        v1[24..32].fill(0);
        assert_eq!(pcm::verify(&v1, 48000.0, 400, true), Verdict::OldFormat);
    }

    #[test]
    fn sealed_text_finds_every_flipped_byte_and_a_cut() {
        let body = "LYNX FL plugin database cache 1\nF\tC:\\path\\Alpha.nfo\t120\t99\t1\nE\tAlpha\tVendor\nend\n";
        let sealed = seal_text(body);
        let (verdict, back) = unseal_text(&sealed);
        assert_eq!(verdict, Verdict::Ok);
        assert_eq!(back, body);
        assert_eq!(sealed.len(), body.len() + 39);
        for i in 0..sealed.len() {
            let mut damaged = sealed.clone().into_bytes();
            damaged[i] ^= 0x40;
            let damaged = String::from_utf8_lossy(&damaged).to_string();
            assert_ne!(unseal_text(&damaged).0, Verdict::Ok, "byte {i}");
        }
        assert_eq!(unseal_text(&sealed[..sealed.len() - 1]).0, Verdict::OldFormat);
        assert_eq!(unseal_text(&sealed[..sealed.len() - 20]).0, Verdict::OldFormat);
        assert_eq!(unseal_text(body).0, Verdict::OldFormat);
        assert_eq!(unseal_text("").0, Verdict::OldFormat);
        let empty = seal_text("");
        let (v, back) = unseal_text(&empty);
        assert_eq!((v, back), (Verdict::Ok, ""));
        let two = seal_text("a\nb");
        let (v, back) = unseal_text(&two);
        assert_eq!((v, back), (Verdict::Ok, "a\nb\n"));
    }

    #[test]
    fn a_sidecar_finds_a_changed_byte_and_a_changed_size() {
        let data = wave(1000, 0.05);
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let side = sidecar_text(&bytes);
        assert_eq!(sidecar_matches(&side, &bytes), Verdict::Ok);
        let mut changed = data.clone();
        changed[500] = f32::from_bits(changed[500].to_bits() + 1);
        let changed: Vec<u8> = changed.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(sidecar_matches(&side, &changed), Verdict::Mismatch);
        assert_eq!(sidecar_matches(&side, &bytes[..bytes.len() - 4]), Verdict::Truncated);
        assert_eq!(sidecar_matches("", &bytes), Verdict::OldFormat);
    }

    #[test]
    fn header_shape_fields_and_the_unhashed_pcm_path() {
        let left = wave(64, 0.03);
        let file = str_file(&left, None, 1);
        let mut info = str::Info::default();
        assert_eq!(str::verify(&file, &mut info), Verdict::Ok);
        // each malformed shape field is a mismatch, as readHeader's checks say (the C++ comment: the
        // hash would say so too, but the size must be sane first)
        let shape_cases: [(usize, [u8; 8]); 5] = [
            (16, 0i64.to_le_bytes()),               // no frames
            (16, ((1i64 << 40) + 1).to_le_bytes()), // past the frame limit
            (8, 0f64.to_le_bytes()),                // no rate
            (24, [3, 0, 0, 0, 0, 0, 0, 0]),         // not 1, 2 or -2 channels
            (28, [1, 0, 0, 0, 0, 0, 0, 0]),         // the reserved field
        ];
        for (at, bytes) in shape_cases {
            let mut bad = file.clone();
            bad[at..at + 8].copy_from_slice(&bytes);
            assert_eq!(str::verify(&bad, &mut info), Verdict::Mismatch, "at {at}");
        }
        let mut tail = file.clone();
        tail[40] = 1; // padding past the header's fields
        assert_eq!(str::verify(&tail, &mut info), Verdict::Mismatch);

        // pcm: content=false trusts a file this process has just written (the hash is not read)
        let samples = wave(32, 0.07);
        let mut pcm = pcm_file(&samples, 44100.0);
        pcm[pcm::HASH_OFFSET..pcm::HASH_OFFSET + 8].fill(0);
        assert_eq!(pcm::verify(&pcm, 44100.0, 32, false), Verdict::Ok);
        assert_eq!(pcm::verify(&pcm, 44100.0, 32, true), Verdict::Mismatch);
        // a negative frame count is refused before the size multiply
        let mut negative = pcm.clone();
        negative[16..24].copy_from_slice(&(-1i64).to_le_bytes());
        assert_eq!(pcm::verify(&negative, 44100.0, -1, true), Verdict::Truncated);
        // too short; magic but short; and not a cache file
        assert_eq!(pcm::verify(&[], 44100.0, 0, true), Verdict::Truncated);
        assert_eq!(pcm::verify(&pcm[..8], 44100.0, 0, true), Verdict::Truncated);
        assert_eq!(pcm::verify(&[b'x'; pcm::HEADER_BYTES], 44100.0, 0, true), Verdict::Unreadable);

        // a sidecar with the prefix but no size field cannot be called cut short: a mismatch
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(sidecar_matches("lynx-cache-check xxh3 deadbeef", &bytes), Verdict::Mismatch);
    }

    // the log line (CacheCheck190tgTests.inc's soundfont case uses the same three calls): a trimmed
    // log keeps the newest lines, in bytes
    #[test]
    fn the_log_is_trimmed_to_its_newest_half_in_bytes() {
        // past the middle, up to and including the next newline, goes
        let mut text = vec![b'a'; 100];
        text.push(b'\n');
        text.extend_from_slice(b"newer\n");
        assert_eq!(trim_log(&text), b"newer\n");
        // no newline in the second half: the C++ truncates to empty
        assert_eq!(trim_log(&[b'a'; 100]), b"");
        assert_eq!(trim_log(b""), b"");
        // a multi-byte character straddling the middle is not a panic (paths in log lines)
        let mut text = vec![b'a'; 51];
        text.extend_from_slice("é".as_bytes()); // bytes 51..53; the middle of 103 is inside it
        text.extend_from_slice(b"\nnew\n");
        assert_eq!(trim_log(&text), b"new\n");
    }

    #[test]
    fn the_log_file_gets_one_line_per_report() {
        let dir = std::env::temp_dir().join(format!("lynx-formats-d-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cache-check.log");
        set_log_file(path.to_str().unwrap());
        let before = rebuilt_count();
        report_rebuilt("soundfont-index.txt", Verdict::Mismatch);
        report_damaged("x.pcm", Verdict::Truncated, "decoded again");
        assert!(rebuilt_count() >= before + 2);
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.contains("cache file soundfont-index.txt failed its check (its content hash does not match: a changed byte) and was rebuilt"), "{log}");
        assert!(log.contains("cache file x.pcm was damaged (its size does not match: cut short); decoded again"), "{log}");
        set_log_file("");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
