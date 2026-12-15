//! The sample library's cache and streaming. Port of the cache / disk-streaming / time-stretch parts
//! of `src/engine/SampleLibrary.cpp`.
//!
//! - Decoded samples are shared by every library of the process (weak references by path, and by
//!   content so a copy in another folder shares the first one's data), with one decode per path even
//!   when several threads ask at once.
//! - A sample longer than [`STREAM_ABOVE_SECONDS`] is kept in the disk cache (`*.L.pcm` / `*.R.pcm`,
//!   memory-mapped and page-locked: `mlock` on Unix, `VirtualLock` + working-set raise on Windows)
//!   instead of in RAM; the least recently written files are pruned. A stereo file whose channels
//!   are the same keeps one channel (`.R.same`); different ones say so (`.R.diff`).
//! - Cache files carry the XXH3 hashes of [`crate::cachecheck`], checked when they are read (inline or
//!   in the background, with a damaged-cache handler), and the time-stretched copies are cached in
//!   memory and on disk (`*.str`) with the real stretcher fingerprint in their key — and, for
//!   Complex Pro, its own separate fingerprint (`proFingerprintKey`, [`pro_fingerprint_key`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

use lynx_core::song::StretchMethod;
use lynx_engine::time_stretch::{self, SampleData, StretchMap, StretchOptions};

use crate::audio::DecodedAudio;
use crate::cachebudget;
use crate::cachecheck::{self, Verdict};
use crate::contentshare;
use crate::sample_io;

/// Above this, decoded audio goes to the disk cache instead of staying in RAM.
pub const STREAM_ABOVE_SECONDS: f64 = 30.0;

/// The decoded-copy caches are pruned to 3/4 of this past the limit, least recently used first
/// (`pcmCacheLimit` / `stretchCacheLimit` in the C++).
pub const PCM_CACHE_LIMIT: u64 = 2048 * 1024 * 1024;
/// See [`PCM_CACHE_LIMIT`].
pub const STRETCH_CACHE_LIMIT: u64 = 1024 * 1024 * 1024;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

fn fnv_samples(mut h: u64, samples: &[f32]) -> u64 {
    for v in samples {
        h = fnv(h, &v.to_bits().to_le_bytes());
    }
    h
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// --------------------------------------------------------------------------------------------- mmap

#[cfg(windows)]
#[path = "mmap_windows.rs"]
mod mmap_windows;

// Type-checked on every host with --features os-typecheck (cannot link or run elsewhere).
#[cfg(all(test, feature = "os-typecheck", not(windows)))]
#[path = "mmap_windows.rs"]
mod mmap_windows_typecheck;

#[cfg(unix)]
struct MmapFile {
    ptr: *mut u8,
    len: usize,
}

#[cfg(unix)]
impl MmapFile {
    fn open(path: &Path) -> Option<Arc<Self>> {
        use std::os::unix::io::AsRawFd;
        let file = std::fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len() as usize;
        if len == 0 {
            return None;
        }
        // SAFETY: a read-only shared mapping of a file kept open for the call; the pointer and
        // length are what mmap returned and are only read until Drop unmaps them.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_SHARED, file.as_raw_fd(), 0) };
        if ptr as isize == -1 {
            return None;
        }
        Some(Arc::new(Self { ptr: ptr as *mut u8, len }))
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: the mapping is readable for `len` bytes and lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

#[cfg(unix)]
impl Drop for MmapFile {
    fn drop(&mut self) {
        // SAFETY: the same pointer and length mmap returned.
        unsafe {
            munmap(self.ptr as *mut std::ffi::c_void, self.len);
        }
    }
}

#[cfg(unix)]
unsafe impl Send for MmapFile {}
#[cfg(unix)]
unsafe impl Sync for MmapFile {}

#[cfg(unix)]
unsafe extern "C" {
    fn mmap(addr: *mut std::ffi::c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut std::ffi::c_void;
    fn munmap(addr: *mut std::ffi::c_void, len: usize) -> i32;
    fn mlock(addr: *const std::ffi::c_void, len: usize) -> i32;
    fn munlock(addr: *const std::ffi::c_void, len: usize) -> i32;
    fn mincore(addr: *mut std::ffi::c_void, len: usize, vec: *mut u8) -> i32;
    fn sysconf(name: i32) -> i64;
}

#[cfg(unix)]
const PROT_READ: i32 = 1;
#[cfg(unix)]
const MAP_SHARED: i32 = 1;

/// The bytes of the mapped (and locked) cache files.
static LOCKED_BYTES: AtomicI64 = AtomicI64::new(0);

/// The bytes of cache pages locked in RAM right now (0 when the system's limit refused the lock).
pub fn locked_bytes() -> i64 {
    LOCKED_BYTES.load(Ordering::Relaxed)
}

/// `lockedpages::lockedBytes()`: the bytes of `[ptr, ptr+len)` that are
/// resident (and locked) now — page-rounded, then capped at `len`; -1 when
/// the system will not say. Never queries a range the caller did not lock.
#[cfg(unix)]
fn locked_bytes_at(ptr: *const u8, len: usize) -> i64 {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    // `_SC_PAGESIZE` per OS; unknown hosts report -1 instead of guessing.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const SC_PAGE_SIZE: i32 = 30;
    #[cfg(target_os = "macos")]
    const SC_PAGE_SIZE: i32 = 8;
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos"
    )))]
    const SC_PAGE_SIZE: i32 = -1;
    if SC_PAGE_SIZE < 0 {
        return -1;
    }
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { sysconf(SC_PAGE_SIZE) };
    if page <= 0 || !(page as u64).is_power_of_two() {
        return -1;
    }
    let page = page as usize;
    let addr = ptr as usize;
    let first = addr / page * page;
    let pages = (addr + len - first + page - 1) / page;
    let mut resident = vec![0u8; pages];
    // SAFETY: [first, first+pages*page) covers the caller's locked mapping.
    let rc = unsafe {
        mincore(
            first as *mut std::ffi::c_void,
            pages * page,
            resident.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return -1;
    }
    let mut total: i64 = 0;
    for r in resident {
        if r & 1 != 0 {
            total += page as i64;
        }
    }
    total.min(len as i64)
}

#[cfg(windows)]
fn locked_bytes_at(ptr: *const u8, len: usize) -> i64 {
    mmap_windows::locked_bytes_at(ptr, len)
}

#[cfg(not(any(unix, windows)))]
fn locked_bytes_at(_ptr: *const u8, _len: usize) -> i64 {
    -1
}

/// Live stretched mapped copies, as the C++ `lockedCopies()` weak list:
/// registered when a stretched copy is mapped and locked, pruned when dead.
fn locked_copies() -> &'static Mutex<Vec<Weak<Mapped>>> {
    static COPIES: OnceLock<Mutex<Vec<Weak<Mapped>>>> = OnceLock::new();
    COPIES.get_or_init(|| Mutex::new(Vec::new()))
}

fn register_locked_copy(copy: &Arc<Mapped>) {
    if copy.locked == 0 {
        return;
    }
    let mut list = lock(locked_copies());
    list.retain(|w| w.upgrade().is_some());
    list.push(Arc::downgrade(copy));
}

/// `SampleLibrary::lockedStretchedBytes()`: the bytes of the mapped
/// stretched copies that are resident and locked right now (-1 when the
/// system will not say for some live copy).
pub fn locked_stretched_bytes() -> i64 {
    let live: Vec<Arc<Mapped>> = {
        let mut list = lock(locked_copies());
        locked_copies_list_prune(&mut list)
    };
    let mut total: i64 = 0;
    for copy in &live {
        let (ptr, len) = copy.locked_range();
        let n = locked_bytes_at(ptr, len);
        if n < 0 {
            return -1;
        }
        total += n;
    }
    total
}

fn locked_copies_list_prune(list: &mut Vec<Weak<Mapped>>) -> Vec<Arc<Mapped>> {
    let mut live = Vec::new();
    list.retain(|w| match w.upgrade() {
        Some(copy) => {
            live.push(copy);
            true
        }
        None => false,
    });
    live
}

#[cfg(unix)]
fn lock_pages(ptr: *const u8, len: usize) -> usize {
    // (the C++ reads LYNX_STRETCH_MAP once; as in the Windows port, honouring it per call is the same
    // in a process whose environment is fixed at launch)
    if len == 0 || std::env::var("LYNX_STRETCH_MAP").is_ok_and(|v| v.starts_with('0')) {
        return 0;
    }
    // SAFETY: the range is a live read-only mapping of at least `len` bytes.
    if unsafe { mlock(ptr as *const std::ffi::c_void, len) } == 0 {
        LOCKED_BYTES.fetch_add(len as i64, Ordering::Relaxed);
        len
    } else {
        0 // the system's locked-memory limit: read it as before
    }
}

#[cfg(unix)]
fn unlock_pages(ptr: *const u8, len: usize) {
    if len > 0 {
        // SAFETY: the same range that mlock accepted.
        unsafe {
            munlock(ptr as *const std::ffi::c_void, len);
        }
        LOCKED_BYTES.fetch_sub(len as i64, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn lock_pages(ptr: *const u8, len: usize) -> usize {
    mmap_windows::lock_pages(ptr, len)
}

#[cfg(windows)]
fn unlock_pages(ptr: *const u8, len: usize) {
    mmap_windows::unlock_pages(ptr, len);
}

#[cfg(not(any(unix, windows)))]
fn lock_pages(_ptr: *const u8, _len: usize) -> usize {
    0
}

#[cfg(not(any(unix, windows)))]
fn unlock_pages(_ptr: *const u8, _len: usize) {}

#[cfg(unix)]
type MappedFile = MmapFile;
#[cfg(windows)]
type MappedFile = mmap_windows::MmapFile;

/// A whole cache file for verification.
enum WholeFile {
    #[cfg(any(unix, windows))]
    Mapped(Arc<MappedFile>),
    #[cfg(not(any(unix, windows)))]
    Memory(Vec<u8>),
}

impl WholeFile {
    fn open(path: &Path) -> Option<Self> {
        #[cfg(any(unix, windows))]
        {
            MappedFile::open(path).map(WholeFile::Mapped)
        }
        #[cfg(not(any(unix, windows)))]
        {
            std::fs::read(path).ok().map(WholeFile::Memory)
        }
    }

    fn as_slice(&self) -> &[u8] {
        match self {
            #[cfg(any(unix, windows))]
            WholeFile::Mapped(m) => m.as_slice(),
            #[cfg(not(any(unix, windows)))]
            WholeFile::Memory(v) => v,
        }
    }
}

/// A channel of a memory-mapped cache file (read into memory only where neither Unix nor Windows).
pub struct Mapped {
    #[cfg(any(unix, windows))]
    file: Arc<MappedFile>,
    #[cfg(any(unix, windows))]
    offset: usize,
    #[cfg(not(any(unix, windows)))]
    data: Vec<f32>,
    len: usize,
    locked: usize,
}

impl Mapped {
    fn from_file(path: &Path, offset: usize, len: usize) -> Option<Arc<Self>> {
        #[cfg(any(unix, windows))]
        {
            let file = MappedFile::open(path)?;
            if offset.checked_add(len.checked_mul(4)?)? > file.len {
                return None;
            }
            // SAFETY: the range was bounds-checked against the mapping.
            let locked = lock_pages(unsafe { file.ptr.add(offset) }, len * 4);
            Some(Arc::new(Self { file, offset, len, locked }))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let bytes = std::fs::read(path).ok()?;
            let slice = bytes.get(offset..offset.checked_add(len.checked_mul(4)?)?)?;
            let data: Vec<f32> = slice.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            Some(Arc::new(Self { data, len, locked: 0 }))
        }
    }

    pub fn as_slice(&self) -> &[f32] {
        #[cfg(any(unix, windows))]
        {
            // SAFETY: the mapping is read-only and lives at least as long as `self`; the offset and
            // length were bounds-checked when it was mapped.
            unsafe { std::slice::from_raw_parts(self.file.ptr.add(self.offset) as *const f32, self.len) }
        }
        #[cfg(not(any(unix, windows)))]
        {
            &self.data
        }
    }

    /// The locked part of this channel: its mapping pointer and the byte
    /// count the lock accepted (0 where locking is unavailable/refused).
    fn locked_range(&self) -> (*const u8, usize) {
        #[cfg(any(unix, windows))]
        {
            // SAFETY: same bounds-checked offset/length as as_slice.
            (unsafe { self.file.ptr.add(self.offset) }, self.locked)
        }
        #[cfg(not(any(unix, windows)))]
        {
            (std::ptr::null(), self.locked)
        }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        #[cfg(any(unix, windows))]
        if self.locked > 0 {
            // SAFETY: the range that the platform lock (mlock / VirtualLock) accepted.
            unlock_pages(unsafe { self.file.ptr.add(self.offset) }, self.locked);
        }
    }
}

/// One channel of a sample: in RAM or mapped from the disk cache.
pub enum Channel {
    Memory(Vec<f32>),
    Mapped(Arc<Mapped>),
}

impl Channel {
    pub fn as_slice(&self) -> &[f32] {
        match self {
            Channel::Memory(v) => v,
            Channel::Mapped(m) => m.as_slice(),
        }
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self, Channel::Mapped(_))
    }

    pub fn bytes(&self) -> i64 {
        (self.as_slice().len() * std::mem::size_of::<f32>()) as i64
    }

    /// The RAM a decoded channel holds (its capacity), as the C++ `heldBytes`: a mapped one holds none.
    fn held_bytes(&self) -> i64 {
        match self {
            Channel::Memory(v) => (v.capacity() * std::mem::size_of::<f32>()) as i64,
            Channel::Mapped(_) => 0,
        }
    }

    /// The mapped cache bytes of a channel, as the C++ `mappedBytesOf`: a RAM one maps none.
    fn mapped_bytes(&self) -> i64 {
        match self {
            Channel::Memory(_) => 0,
            Channel::Mapped(m) => (m.len * std::mem::size_of::<f32>()) as i64,
        }
    }
}

/// One decoded sample held by the library.
pub struct Sample {
    pub sample_rate: f64,
    pub bits_per_sample: u16,
    pub uses_floating_point_data: bool,
    pub left: Channel,
    pub right: Option<Channel>,
    pub loop_start: i64,
    pub loop_end: i64,
    pub acid_beats: f32,
    pub marker_starts: Vec<i64>,
    pub file_markers: Vec<lynx_engine::audio_edit::Cue>,
    pub slice_markers: i32,
}

impl Sample {
    pub fn frames(&self) -> usize {
        self.left.as_slice().len()
    }

    pub fn is_stereo(&self) -> bool {
        self.right.is_some()
    }

    fn is_mapped(&self) -> bool {
        self.left.is_mapped() || self.right.as_ref().is_some_and(Channel::is_mapped)
    }

    fn held_bytes(&self) -> i64 {
        self.left.held_bytes() + self.right.as_ref().map_or(0, Channel::held_bytes)
    }

    fn mapped_bytes(&self) -> i64 {
        self.left.mapped_bytes() + self.right.as_ref().map_or(0, Channel::mapped_bytes)
    }

    pub fn left_data(&self) -> &[f32] {
        self.left.as_slice()
    }

    pub fn right_data(&self) -> &[f32] {
        self.right.as_ref().map_or(&[], Channel::as_slice)
    }

    pub fn from_decoded(audio: DecodedAudio) -> Self {
        let mut channels = audio.channels.into_iter();
        let left = channels.next().unwrap_or_default();
        let right = channels.next();
        Self {
            sample_rate: audio.sample_rate,
            bits_per_sample: audio.bits_per_sample,
            uses_floating_point_data: audio.uses_floating_point_data,
            left: Channel::Memory(left),
            right: right.map(Channel::Memory),
            loop_start: -1,
            loop_end: -1,
            acid_beats: 0.0,
            marker_starts: Vec::new(),
            file_markers: Vec::new(),
            slice_markers: 0,
        }
    }

    pub fn to_decoded(&self) -> DecodedAudio {
        DecodedAudio {
            sample_rate: self.sample_rate,
            bits_per_sample: self.bits_per_sample,
            uses_floating_point_data: self.uses_floating_point_data,
            channels: std::iter::once(self.left_data().to_vec())
                .chain(self.right.as_ref().map(|r| r.as_slice().to_vec()))
                .collect(),
        }
    }
}

/// What makes two decoded samples interchangeable (the C++ `contentPrint`): the audio and everything a channel
/// reads beside it, hashed with [`crate::contentshare::hash_bytes`] in the C++ order.
fn content_print(s: &Sample) -> u64 {
    let mut h = contentshare::hash_bytes(samples_as_bytes(s.left_data()).as_slice(), contentshare::DEFAULT_SEED);
    h = contentshare::hash_bytes(samples_as_bytes(s.right_data()).as_slice(), h);
    // shortcut: this crate's Sample has no crop fields (its loads are whole files), so cropped/from/to are the
    // C++ SampleData defaults; add the fields when a crop carrier lands here.
    let fields: [f64; 10] = [
        s.sample_rate,
        s.loop_start as f64,
        s.loop_end as f64,
        s.acid_beats as f64,
        s.slice_markers as f64,
        s.bits_per_sample as f64,
        if s.uses_floating_point_data { 1.0 } else { 0.0 },
        0.0,
        0.0,
        1.0,
    ];
    let mut field_bytes = Vec::with_capacity(fields.len() * 8 + s.marker_starts.len() * 8);
    for f in fields {
        field_bytes.extend_from_slice(&f.to_le_bytes());
    }
    h = contentshare::hash_bytes(&field_bytes[..fields.len() * 8], h);
    for m in &s.marker_starts {
        field_bytes.extend_from_slice(&m.to_le_bytes());
    }
    contentshare::hash_bytes(&field_bytes[fields.len() * 8..], h)
}

/// The C++ `sameContent`: every field `contentPrint` hashes, compared itself (so a hash collision never shares
/// the wrong data); mapped samples never share (the OS page cache already shares those).
fn same_content(a: &Sample, b: &Sample) -> bool {
    let samples_equal = |x: &[f32], y: &[f32]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits());
    a.sample_rate == b.sample_rate
        && a.loop_start == b.loop_start
        && a.loop_end == b.loop_end
        && a.marker_starts == b.marker_starts
        && a.file_markers.len() == b.file_markers.len()
        && a.file_markers.iter().zip(&b.file_markers).all(|(x, y)| x.start == y.start && x.end == y.end && x.name == y.name)
        && a.acid_beats == b.acid_beats
        && a.slice_markers == b.slice_markers
        && a.bits_per_sample == b.bits_per_sample
        && a.uses_floating_point_data == b.uses_floating_point_data
        && !a.is_mapped()
        && !b.is_mapped()
        && samples_equal(a.left_data(), b.left_data())
        && samples_equal(a.right_data(), b.right_data())
}

/// The C++ `shareContent`: the held copy with the same content, else `data` itself (then remembered).
/// Dead candidates are dropped as they are passed.
fn share_content(candidates: &mut Vec<Weak<Sample>>, data: Arc<Sample>) -> Arc<Sample> {
    let mut i = 0;
    while i < candidates.len() {
        match candidates[i].upgrade() {
            None => {
                candidates.remove(i);
            }
            Some(other) if Arc::ptr_eq(&other, &data) || same_content(&other, &data) => return other,
            Some(_) => i += 1,
        }
    }
    candidates.push(Arc::downgrade(&data));
    data
}

// ----------------------------------------------------------------------------------------- disk cache

fn samples_as_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for v in samples {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes
}

fn write_pcm_channel(path: &Path, rate: f64, data: &[f32]) -> std::io::Result<()> {
    use std::io::Write;
    let mut header = [0u8; cachecheck::pcm::HEADER_BYTES];
    cachecheck::pcm::make_header_start(&mut header, rate, data.len() as i64);
    let bytes = samples_as_bytes(data);
    let mut h = cachecheck::Hasher::new();
    h.add(&header[..cachecheck::pcm::HASH_OFFSET]);
    h.add(&bytes);
    header[cachecheck::pcm::HASH_OFFSET..].copy_from_slice(&h.value().to_le_bytes());
    let mut file = std::fs::File::create(path)?;
    file.write_all(&header)?;
    file.write_all(&bytes)?;
    file.flush()
}

/// The rate and frames a PCM cache file's header promises.
fn read_pcm_shape(path: &Path) -> Option<(f64, i64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; cachecheck::pcm::HEADER_BYTES];
    file.read_exact(&mut header).ok()?;
    if &header[0..8] != cachecheck::pcm::MAGIC {
        return None;
    }
    Some((
        f64::from_le_bytes(header[8..16].try_into().ok()?),
        i64::from_le_bytes(header[16..24].try_into().ok()?),
    ))
}

/// Checks a disk-cache channel's full hash (the C++'s background check, done on demand).
pub fn verify_pcm_channel(path: &Path) -> bool {
    let (rate, frames) = match read_pcm_shape(path) {
        Some(shape) => shape,
        None => return false,
    };
    let file = match WholeFile::open(path) {
        Some(f) => f,
        None => return false,
    };
    cachecheck::pcm::verify(file.as_slice(), rate, frames, true) == Verdict::Ok
}

/// Checks a stretched-copy file's full hash.
pub fn verify_stretch_cache(path: &Path) -> bool {
    let file = match WholeFile::open(path) {
        Some(f) => f,
        None => return false,
    };
    let mut info = cachecheck::str::Info::default();
    cachecheck::str::verify(file.as_slice(), &mut info) == Verdict::Ok
}

fn file_key(path: &Path, tag: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Some(format!("{}|{}|{}|{}", canon.to_string_lossy(), meta.len(), modified, tag))
}

/// `markUsed`: a cache file read again counts as used now (its mtime is the LRU clock for
/// pruning) — but not a write on every load: only when it is over an hour old.
fn mark_used(path: &Path) {
    let now = std::time::SystemTime::now();
    let stale = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|modified| modified < now - std::time::Duration::from_secs(3600));
    if stale {
        let _ = std::fs::File::open(path).and_then(|f| f.set_modified(now));
    }
}

/// `prunePcmCacheLater`: once per process, the decoded copies are pruned in the background.
fn prune_pcm_cache_later(folder: &Path) {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_ok() {
        let folder = folder.to_path_buf();
        let _ = std::thread::Builder::new().name("lynx-prune-pcm-cache".into()).spawn(move || {
            prune(&folder, "pcm", PCM_CACHE_LIMIT);
        });
    }
}

fn key_hash(key: &str) -> u64 {
    fnv(FNV_OFFSET, key.as_bytes())
}

fn default_cache_folder() -> PathBuf {
    if let Ok(profile) = std::env::var("LYNX_PROFILE_DIR") {
        return PathBuf::from(profile).join("cache").join("LYNX-cache");
    }
    std::env::temp_dir().join("LYNX-cache")
}

/// Whether stretched copies use the disk cache: on unless `LYNX_STRETCH_DISK=0` (the C++ reads it once,
/// `loadStretched` / `loadStretchedSpan`).
pub fn stretch_disk_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| stretch_disk_enabled_from(std::env::var("LYNX_STRETCH_DISK").ok()))
}

fn stretch_disk_enabled_from(value: Option<String>) -> bool {
    !value.is_some_and(|v| v.starts_with('0'))
}

/// `copySpanInfo` (`core/TimeStretch.cpp`): a stretched span keeps the span's ACID beats and its loop,
/// the loop scaled into the stretched length (rounded, at least one frame long).
fn copy_span_info(span: &Sample, out: &mut Sample) {
    out.acid_beats = span.acid_beats;
    if span.loop_start >= 0 && span.loop_end > span.loop_start {
        let scale = out.frames() as f64 / (span.frames().max(1) as f64);
        out.loop_start = (span.loop_start as f64 * scale).round() as i64;
        out.loop_end = (span.loop_end as f64 * scale).round() as i64;
        out.loop_end = out.loop_end.max(out.loop_start + 1);
    }
}

fn prune(folder: &Path, extension: &str, limit: u64) -> u64 {
    // `pruneStretchCache` (round 190tg): writes cut short by quitting (an hour old: not one another
    // LYNX is writing now) go first.
    if extension == "str" {
        let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        if let Ok(entries) = std::fs::read_dir(folder) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let stale_tmp = name.contains(".str.") && name.ends_with(".tmp");
                if stale_tmp
                    && entry.metadata().and_then(|m| m.modified()).is_ok_and(|modified| modified < cutoff)
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
    let mut files: Vec<(PathBuf, cachebudget::Entry)> = Vec::new();
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some(extension) {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total = total.saturating_add(meta.len());
                    let last_used = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    files.push((path, cachebudget::Entry { bytes: meta.len() as i64, last_used }));
                }
            }
        }
    }
    let budget: Vec<cachebudget::Entry> = files.iter().map(|(_, e)| *e).collect();
    for i in cachebudget::to_prune(&budget, limit as i64) {
        // (mapped now, on Windows: kept)
        if std::fs::remove_file(&files[i].0).is_ok() {
            total = total.saturating_sub(files[i].1.bytes as u64);
        }
    }
    total
}

// -------------------------------------------------------------------------------------------- stretches

fn write_stretch_cache(path: &Path, sample: &Sample) -> std::io::Result<()> {
    // (`writeStretched` prunes the stretch cache once per process, before its first write)
    static PRUNED: OnceLock<()> = OnceLock::new();
    if PRUNED.set(()).is_ok() {
        if let Some(folder) = path.parent() {
            prune(folder, "str", STRETCH_CACHE_LIMIT);
        }
    }
    // (`writeStretched`: a sibling temp file, moved over the copy only when whole, so a write cut short
    // by quitting never leaves a torn copy at the cache name)
    static TEMP_SEQ: AtomicU32 = AtomicU32::new(0);
    let temp = PathBuf::from(format!("{}.{}.tmp", path.to_string_lossy(), TEMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let written = write_stretch_cache_inner(&temp, sample);
    match written {
        Ok(()) => std::fs::rename(&temp, path),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

fn write_stretch_cache_inner(path: &Path, sample: &Sample) -> std::io::Result<()> {
    use std::io::Write;
    let stereo = sample.is_stereo();
    let same = stereo && sample.left_data() == sample.right_data();
    let info = cachecheck::str::Info {
        sample_rate: sample.sample_rate,
        frames: sample.frames() as i64,
        channels: if !stereo {
            1
        } else if same {
            cachecheck::str::STEREO_SAME
        } else {
            2
        },
    };
    let mut header = [0u8; cachecheck::str::HEADER_BYTES];
    cachecheck::str::make_header(&mut header, &info, sample.left_data(), if same { None } else { sample.right.as_ref().map(|r| r.as_slice()) });
    let mut file = std::fs::File::create(path)?;
    file.write_all(&header)?;
    file.write_all(&samples_as_bytes(sample.left_data()))?;
    if info.channels == 2 {
        file.write_all(&samples_as_bytes(sample.right_data()))?;
    }
    file.flush()
}

fn read_stretch_cache(path: &Path) -> Option<Sample> {
    let file = WholeFile::open(path)?;
    let mut info = cachecheck::str::Info::default();
    if cachecheck::str::verify(file.as_slice(), &mut info) != Verdict::Ok {
        return None;
    }
    let frames = info.frames as usize;
    let left = Mapped::from_file(path, cachecheck::str::HEADER_BYTES, frames)?;
    register_locked_copy(&left);
    let right = match info.channels {
        cachecheck::str::STEREO_SAME => Some(Channel::Mapped(left.clone())),
        2 => {
            let right = Mapped::from_file(path, cachecheck::str::HEADER_BYTES + frames * 4, frames)?;
            register_locked_copy(&right);
            Some(Channel::Mapped(right))
        }
        _ => None,
    };
    Some(Sample {
        sample_rate: info.sample_rate,
        // the cache keeps the audio, not the source's depth: every cached sample is float data
        bits_per_sample: 32,
        uses_floating_point_data: true,
        left: Channel::Mapped(left),
        right,
        loop_start: -1,
        loop_end: -1,
        acid_beats: 0.0,
        marker_starts: Vec::new(),
        file_markers: Vec::new(),
        slice_markers: 0,
    })
}

// ---------------------------------------------------------------------------------------- fingerprints

fn method_index(method: StretchMethod) -> usize {
    match method {
        StretchMethod::General => 0,
        StretchMethod::Transients => 1,
        StretchMethod::Mono => 2,
        StretchMethod::Beats => 3,
        StretchMethod::Tones => 4,
        StretchMethod::Texture => 5,
        StretchMethod::Complex => 6,
    }
}

/// The stretcher's own fingerprint for this method: a fixed test signal stretched by this build, so a
/// changed algorithm never reuses an old copy (the C++'s `stretchFingerprint`).
pub fn stretch_fingerprint(method: StretchMethod) -> u64 {
    static PRINTS: OnceLock<Mutex<[Option<u64>; 7]>> = OnceLock::new();
    let prints = PRINTS.get_or_init(|| Mutex::new([None; 7]));
    let index = method_index(method);
    let mut guard = lock(prints);
    if let Some(value) = guard[index] {
        return value;
    }
    let value = compute_fingerprint(method);
    guard[index] = Some(value);
    value
}

fn compute_fingerprint(method: StretchMethod) -> u64 {
    let rate = 44100.0;
    let mut test = SampleData { sample_rate: rate, ..SampleData::default() };
    let mut noise = 12345u32;
    for i in 0..6000 {
        noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = (noise >> 8) as f32 / 16777216.0 - 0.5;
        let t = i as f64 / rate;
        test.left.push((0.5 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32 + 0.1 * n + if i % 1500 == 0 { 0.8 } else { 0.0 });
        test.right.push((0.4 * (2.0 * std::f64::consts::PI * 331.0 * t).sin()) as f32 - 0.1 * n);
    }
    let options = StretchOptions::default();
    let mut h = 0u64;
    if let Some(out) = time_stretch::time_stretch(&test, 2.6, method, 0.0, &options) {
        h = fnv_samples(fnv_samples(FNV_OFFSET, &out.left), &out.right);
    }
    if method == StretchMethod::Beats {
        if let Some(up) = time_stretch::time_stretch(&test, 2.6, StretchMethod::Beats, 5.0, &options) {
            h = fnv_samples(h, &up.left);
        }
    }
    h
}

/// Complex Pro's own fingerprint (the C++ `proFingerprintKey`): a mono test signal transposed by
/// Complex Pro (formants kept), hashed once per process. Keyed separately — only into Complex Pro
/// copies, so plain Complex copies stay valid when only the Pro engine changes.
pub fn pro_fingerprint() -> u64 {
    static PRINT: OnceLock<u64> = OnceLock::new();
    *PRINT.get_or_init(|| {
        let rate = 44100.0;
        let mut test = SampleData { sample_rate: rate, ..SampleData::default() };
        for i in 0..6000 {
            let t = i as f64 / rate;
            test.left.push((0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                + 0.2 * (2.0 * std::f64::consts::PI * 660.0 * t).sin()) as f32);
        }
        let mut pro = StretchOptions::default();
        pro.modes.complex_pro = true;
        time_stretch::time_stretch(&test, 2.6, StretchMethod::Complex, 5.0, &pro)
            .map_or(0, |out| fnv_samples(FNV_OFFSET, &out.left))
    })
}

/// The `|pf…` part of a stretch cache key for Complex Pro (`""` otherwise: the C++ returns `{}` unless
/// the method is Complex and the settings bake pitch, i.e. Complex Pro is actually running).
pub fn pro_fingerprint_key(method: StretchMethod, options: &StretchOptions) -> String {
    if method != StretchMethod::Complex || !time_stretch::stretch_bakes_pitch(method, &options.modes) {
        return String::new();
    }
    format!("|pf{:016x}", pro_fingerprint())
}

// --------------------------------------------------------------------------------------------- shared

#[derive(Default)]
struct State {
    samples: HashMap<PathBuf, Weak<Sample>>,
    loading: HashSet<PathBuf>,
    by_content: HashMap<u64, Vec<Weak<Sample>>>,
    stretched: HashMap<String, Arc<Sample>>,
}

struct Shared {
    state: Mutex<State>,
    done: Condvar,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared { state: Mutex::new(State::default()), done: Condvar::new() })
}

/// Drops the stretched copies whose key is under `prefix` (the C++ `forgetShared` loop).
fn forget_stretched_under(state: &mut State, prefix: &str) {
    state.stretched.retain(|key, _| !key.starts_with(prefix));
}

/// What the process's caches hold now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryUse {
    pub samples: usize,
    pub mapped_samples: usize,
    pub stretched: usize,
    pub sample_bytes: i64,
    pub mapped_bytes: i64,
    pub stretched_bytes: i64,
    /// The stretched copies mapped from the disk cache (locked in RAM: not the process's memory).
    pub stretched_mapped: usize,
    pub stretched_mapped_bytes: i64,
}

/// The C++ `SampleLibrary::memoryUse`: two paths sharing one decoded copy count once.
fn memory_use_of(samples: &[Arc<Sample>], stretched: &[Arc<Sample>]) -> MemoryUse {
    let mut use_ = MemoryUse::default();
    let mut counted: HashSet<*const Sample> = HashSet::new();
    for data in samples {
        if !counted.insert(Arc::as_ptr(data)) {
            continue;
        }
        if data.is_mapped() {
            use_.mapped_samples += 1;
            use_.mapped_bytes += data.mapped_bytes();
        } else {
            use_.samples += 1;
            use_.sample_bytes += data.held_bytes();
        }
    }
    for data in stretched {
        use_.stretched += 1;
        use_.stretched_bytes += data.held_bytes() + data.mapped_bytes();
        if data.is_mapped() {
            use_.stretched_mapped += 1;
            use_.stretched_mapped_bytes += data.mapped_bytes();
        }
    }
    use_
}

// ------------------------------------------------------------------------------------ background checks

/// What the app does with a sample whose decoded copy failed its check, once it is decoded again.
/// Called on the checker thread.
pub type DamagedHandler = dyn Fn(&Path, &Path, Verdict, Option<Arc<Sample>>) + Send + Sync;

static DAMAGED: Mutex<Option<Box<DamagedHandler>>> = Mutex::new(None);
static INLINE_CHECKS: AtomicBool = AtomicBool::new(false);

/// Sets the damaged-cache handler (`None` clears it).
pub fn set_damaged_handler(handler: Option<Box<DamagedHandler>>) {
    *lock(&DAMAGED) = handler;
}

/// Checks inline (before `load` returns: `--export`, tests) instead of in the background.
pub fn set_inline_cache_checks(check_inline: bool) {
    INLINE_CHECKS.store(check_inline, Ordering::Relaxed);
}

// ------------------------------------------------------------------ system-decoded sources
//
// The engine cannot decode video (or, off macOS, M4A / AAC) itself; the app hands it the system's
// decoder by path, which writes the sound to a WAV in the cache and returns it (`SampleLibrary::
// setVideoSoundDecoder` / `setSoundFileDecoder`, `createReader` / `decode` in the C++).

/// Writes a video file's sound to a WAV and returns its path (a non-existent file: no sound).
pub type VideoSoundDecoder = dyn Fn(&Path) -> Option<PathBuf> + Send + Sync;
/// The same for an M4A / AAC file (`None`: not decoded).
pub type SoundFileDecoder = dyn Fn(&Path) -> Option<PathBuf> + Send + Sync;

static VIDEO_SOUND_DECODER: Mutex<Option<Arc<VideoSoundDecoder>>> = Mutex::new(None);
static SOUND_FILE_DECODER: Mutex<Option<Arc<SoundFileDecoder>>> = Mutex::new(None);

/// Sets the app's video-sound decoder (`None` clears it); called once at start-up.
pub fn set_video_sound_decoder(decoder: Option<Arc<VideoSoundDecoder>>) {
    *lock(&VIDEO_SOUND_DECODER) = decoder;
}

/// Sets the app's M4A / AAC decoder (`None` clears it); called once at start-up.
pub fn set_sound_file_decoder(decoder: Option<Arc<SoundFileDecoder>>) {
    *lock(&SOUND_FILE_DECODER) = decoder;
}

/// Whether `path` names a video file, by its extension (the list `ui/VideoTracks` offers;
/// `videotrack::isVideoPath` in `core/VideoTrack.cpp`).
pub fn is_video_path(path: &str) -> bool {
    let slash = path.rfind(['/', '\\']);
    let Some(dot) = path.rfind('.') else { return false };
    if slash.is_some_and(|slash| dot < slash) {
        return false;
    }
    let ext: String = path[dot + 1..].chars().take(8).map(|c| c.to_ascii_lowercase()).collect();
    matches!(
        ext.as_str(),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "mxf" | "mpg" | "mpeg" | "m2v" | "ts" | "m2ts" | "mts"
            | "3gp" | "flv" | "dv" | "ogv"
    )
}

/// The file a load actually reads, and the file its disk-cache key is taken from (`decode` /
/// `createReader` in the C++: a video's sound is keyed on the decoded WAV, an M4A's on the M4A
/// itself). `None` when the source cannot be read here at all (no decoder handed in).
fn resolve_sample_source(path: &Path) -> Option<(PathBuf, PathBuf, String)> {
    let text = path.to_string_lossy();
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_string();
    if is_video_path(&text) {
        let decoder = lock(&VIDEO_SOUND_DECODER).clone()?;
        let wav = decoder(path)?;
        if !wav.is_file() {
            return None;
        }
        let tag = wav.extension().and_then(|e| e.to_str()).unwrap_or("").to_string();
        return Some((wav.clone(), wav, tag));
    }
    if lynx_core::samplefiles::is_system_decoded_extension(&extension) {
        // (macOS reads these itself through Core Audio; no reader here does, so only the app's
        // decoder-written WAV is ever read, as on Linux / Windows in the C++)
        let decoder = lock(&SOUND_FILE_DECODER).clone()?;
        let wav = decoder(path)?;
        if !wav.is_file() {
            return None;
        }
        return Some((path.to_path_buf(), wav, extension));
    }
    Some((path.to_path_buf(), path.to_path_buf(), extension))
}

struct CheckJob {
    source: PathBuf,
    files: Vec<PathBuf>,
    rate: f64,
    frames: i64,
    library: SampleLibrary,
}

struct Checker {
    jobs: Mutex<Vec<CheckJob>>,
    pending: AtomicUsize,
    ready: Condvar,
}

fn checker() -> &'static Arc<Checker> {
    static CHECKER: OnceLock<Arc<Checker>> = OnceLock::new();
    CHECKER.get_or_init(|| {
        let checker = Arc::new(Checker {
            jobs: Mutex::new(Vec::new()),
            pending: AtomicUsize::new(0),
            ready: Condvar::new(),
        });
        let worker = checker.clone();
        std::thread::Builder::new()
            .name("lynx-cache-check".into())
            .spawn(move || loop {
                let job = {
                    let mut jobs = lock(&worker.jobs);
                    while jobs.is_empty() {
                        jobs = worker.ready.wait(jobs).unwrap_or_else(|e| e.into_inner());
                    }
                    jobs.pop()
                };
                match job {
                    Some(job) => {
                        if !job.library.check_files(&job.source, &job.files, job.rate, job.frames) {
                            job.library
                                .handle_damage(&job.source, &job.files, Verdict::Mismatch);
                        }
                        {
                            let _guard = lock(&worker.jobs);
                            worker.pending.fetch_sub(1, Ordering::Relaxed);
                            worker.ready.notify_all();
                        }
                    }
                    None => break,
                }
            })
            .ok();
        checker
    })
}

fn check_pcm_later(job: CheckJob) {
    let checker = checker();
    lock(&checker.jobs).push(job);
    checker.pending.fetch_add(1, Ordering::Relaxed);
    checker.ready.notify_one();
}

/// Waits (at most `timeout_ms`) for the background checks; true when none is left.
pub fn wait_for_cache_checks(timeout_ms: u64) -> bool {
    let checker = checker();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    let mut guard = lock(&checker.jobs);
    while checker.pending.load(Ordering::Relaxed) > 0 {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return false;
        }
        let (g, _) = checker.ready.wait_timeout(guard, left).unwrap_or_else(|e| e.into_inner());
        guard = g;
    }
    true
}

// -------------------------------------------------------------------------------------------- library

/// Decodes sample files into [`Sample`]s, cached by path (one cache for the whole process).
#[derive(Clone)]
pub struct SampleLibrary {
    cache_folder: PathBuf,
    stream_above_seconds: f64,
    share_content: bool,
}

impl Default for SampleLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl SampleLibrary {
    pub fn new() -> Self {
        Self {
            cache_folder: default_cache_folder(),
            stream_above_seconds: STREAM_ABOVE_SECONDS,
            share_content: true,
        }
    }

    pub fn with_cache_folder(folder: PathBuf) -> Self {
        Self { cache_folder: folder, stream_above_seconds: STREAM_ABOVE_SECONDS, share_content: true }
    }

    /// Whether a decoded sample with the same audio as one already held reuses it.
    pub fn with_content_sharing(mut self, share: bool) -> Self {
        self.share_content = share;
        self
    }

    pub fn with_stream_above_seconds(mut self, seconds: f64) -> Self {
        self.stream_above_seconds = seconds;
        self
    }

    pub fn cache_folder(&self) -> &Path {
        &self.cache_folder
    }

    fn left_file(&self, disk: u64) -> PathBuf {
        self.cache_folder.join(format!("{disk:016x}.L.pcm"))
    }

    fn right_file(&self, disk: u64) -> PathBuf {
        self.cache_folder.join(format!("{disk:016x}.R.pcm"))
    }

    fn same_marker(&self, disk: u64) -> PathBuf {
        self.cache_folder.join(format!("{disk:016x}.R.same"))
    }

    fn diff_marker(&self, disk: u64) -> PathBuf {
        self.cache_folder.join(format!("{disk:016x}.R.diff"))
    }

    /// Loads a sample, decoding it once (the whole process shares the result).
    pub fn load(&self, path: &Path) -> Option<Arc<Sample>> {
        let canon = std::fs::canonicalize(path).ok()?;
        let shared = shared();
        {
            let mut state = lock(&shared.state);
            loop {
                if let Some(sample) = state.samples.get(&canon).and_then(Weak::upgrade) {
                    return Some(sample);
                }
                if !state.loading.contains(&canon) {
                    state.loading.insert(canon.clone());
                    break;
                }
                state = shared.done.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
        let loaded = self.load_uncached(&canon);
        // round 190ks: a sample decoded into RAM whose audio another file already holds shares that one's
        // (mapped ones are the OS's page cache already). The print is made outside the lock.
        let print = loaded.as_ref().and_then(|sample| {
            (self.share_content && !sample.is_mapped() && sample.frames() > 0 && contentshare::enabled())
                .then(|| content_print(sample))
                .filter(|p| *p != 0)
        });
        let mut state = lock(&shared.state);
        state.loading.remove(&canon);
        let result = loaded.map(|sample| {
            let sample = match print {
                Some(print) => share_content(state.by_content.entry(print).or_default(), sample),
                None => sample,
            };
            state.samples.insert(canon.clone(), Arc::downgrade(&sample));
            sample
        });
        shared.done.notify_all();
        result
    }

    fn load_uncached(&self, path: &Path) -> Option<Arc<Sample>> {
        // a video's sound track / an M4A is read from the WAV the app's decoder wrote
        let (key_path, read_path, tag) = resolve_sample_source(path)?;
        let extension = read_path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let key = file_key(&key_path, &tag)?;
        let disk = key_hash(&key);
        if let Some((sample, files, rate, frames)) = self.load_streamed(disk) {
            let ok = if INLINE_CHECKS.load(Ordering::Relaxed) {
                self.check_files(path, &files, rate, frames)
            } else {
                check_pcm_later(CheckJob {
                    source: path.to_path_buf(),
                    files: files.clone(),
                    rate,
                    frames,
                    library: self.clone(),
                });
                true
            };
            if ok {
                return Some(Arc::new(sample));
            }
            for file in &files {
                let _ = std::fs::remove_file(file);
            }
        }
        let bytes = std::fs::read(&read_path).ok()?;
        let audio = sample_io::decode(&bytes, extension)?;
        let mut sample = Sample::from_decoded(audio);
        let is_wav = extension.eq_ignore_ascii_case("wav");
        // (the C++ streams from the reader's full length; only the in-RAM copy below is capped)
        if sample.sample_rate > 0.0 && sample.frames() as f64 / sample.sample_rate > self.stream_above_seconds {
            if let Some(mut streamed) = self.store_streamed(disk, &sample) {
                if is_wav {
                    apply_wav_extras(&mut sample, &bytes);
                }
                streamed.loop_start = sample.loop_start;
                streamed.loop_end = sample.loop_end;
                streamed.marker_starts = sample.marker_starts.clone();
                streamed.file_markers = sample.file_markers.clone();
                streamed.slice_markers = sample.slice_markers;
                streamed.acid_beats = sample.acid_beats;
                return Some(Arc::new(streamed));
            }
        }
        // In memory: the 10-minute safety limit (`SampleLibrary::decode` in the C++); longer ones go
        // through the disk cache above. The loop and WAV extras are read against the capped length.
        if sample.sample_rate > 0.0 {
            let cap = (sample.sample_rate * 600.0) as usize;
            truncate_frames(&mut sample, cap);
        }
        if is_wav {
            apply_wav_extras(&mut sample, &bytes);
        }
        Some(Arc::new(sample))
    }

    fn load_streamed(&self, disk: u64) -> Option<(Sample, Vec<PathBuf>, f64, i64)> {
        prune_pcm_cache_later(&self.cache_folder);
        let left_path = self.left_file(disk);
        let (rate, frames) = read_pcm_shape(&left_path)?;
        mark_used(&left_path);
        let left = Mapped::from_file(&left_path, cachecheck::pcm::HEADER_BYTES, frames as usize)?;
        let same = self.same_marker(disk).exists();
        let right_path = self.right_file(disk);
        let right = if same {
            Some(Channel::Mapped(left.clone()))
        } else if right_path.exists() {
            mark_used(&right_path);
            Some(Channel::Mapped(Mapped::from_file(&right_path, cachecheck::pcm::HEADER_BYTES, frames as usize)?))
        } else {
            None
        };
        let mut files = vec![left_path];
        if !same && right.is_some() {
            files.push(right_path);
        }
        Some((
            Sample {
                sample_rate: rate,
                // the cache keeps the audio: every cached sample is float data
                bits_per_sample: 32,
                uses_floating_point_data: true,
                left: Channel::Mapped(left),
                right,
                loop_start: -1,
                loop_end: -1,
                acid_beats: 0.0,
                marker_starts: Vec::new(),
                file_markers: Vec::new(),
                slice_markers: 0,
            },
            files,
            rate,
            frames,
        ))
    }

    fn store_streamed(&self, disk: u64, sample: &Sample) -> Option<Sample> {
        std::fs::create_dir_all(&self.cache_folder).ok()?;
        let left = self.left_file(disk);
        write_pcm_channel(&left, sample.sample_rate, sample.left_data()).ok()?;
        let right_path = self.right_file(disk);
        let same = self.same_marker(disk);
        let diff = self.diff_marker(disk);
        match sample.right.as_ref() {
            Some(right) if right.as_slice() == sample.left_data() => {
                let _ = std::fs::remove_file(&right_path);
                let _ = std::fs::File::create(&same);
                let _ = std::fs::remove_file(&diff);
            }
            Some(right) => {
                write_pcm_channel(&right_path, sample.sample_rate, right.as_slice()).ok()?;
                let _ = std::fs::remove_file(&same);
                let _ = std::fs::File::create(&diff);
            }
            None => {
                let _ = std::fs::remove_file(&right_path);
                let _ = std::fs::remove_file(&same);
                let _ = std::fs::remove_file(&diff);
            }
        }
        self.load_streamed(disk).map(|(sample, _, _, _)| sample)
    }

    /// Checks cache files in full; false when one failed.
    fn check_files(&self, _source: &Path, files: &[PathBuf], rate: f64, frames: i64) -> bool {
        for file in files {
            let ok = if file.extension().and_then(|e| e.to_str()) == Some("str") {
                verify_stretch_cache(file)
            } else {
                let file = match WholeFile::open(file) {
                    Some(f) => f,
                    None => return false,
                };
                cachecheck::pcm::verify(file.as_slice(), rate, frames, true) == Verdict::Ok
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// A damaged cache: delete it, log it, decode again and hand the fresh sample to the handler.
    fn handle_damage(&self, source: &Path, files: &[PathBuf], why: Verdict) -> Option<Arc<Sample>> {
        for file in files {
            let _ = std::fs::remove_file(file);
        }
        cachecheck::report_damaged(&source.to_string_lossy(), why, "decoded again");
        Self::forget_shared(source);
        let fresh = self.load(source);
        if let Some(handler) = lock(&DAMAGED).as_ref() {
            handler(source, files.first().map_or(Path::new(""), |f| f.as_path()), why, fresh.clone());
        }
        fresh
    }

    /// The sample when something already holds it loaded: never reads or decodes the file.
    pub fn find_loaded(&self, path: &Path) -> Option<Arc<Sample>> {
        let canon = std::fs::canonicalize(path).ok()?;
        lock(&shared().state).samples.get(&canon).and_then(Weak::upgrade)
    }

    /// The file changed on disk: the next `load` reads it again.
    pub fn forget(&self, path: &Path) {
        Self::forget_shared(path);
    }

    pub fn forget_shared(path: &Path) {
        if let Ok(canon) = std::fs::canonicalize(path) {
            let mut state = lock(&shared().state);
            state.samples.remove(&canon);
            // the C++ forgetShared also drops every stretched copy keyed on this file
            // (the key starts with the source's full path and a '|').
            forget_stretched_under(&mut state, &format!("{}|", canon.to_string_lossy()));
        }
    }

    /// The first `seconds` mixed to mono, straight from the file (nothing cached).
    pub fn read_mono(&self, path: &Path, seconds: f64) -> Option<(Vec<f32>, f64)> {
        let (_, read_path, _) = resolve_sample_source(path)?;
        let bytes = std::fs::read(&read_path).ok()?;
        sample_io::read_mono(&bytes, sample_io::extension_of(&read_path.to_string_lossy()), seconds)
    }

    /// Filter for a file chooser (`*.wav;*.flac;...`: `SampleLibrary::wildcard` in the C++).
    pub fn wildcard(&self) -> String {
        crate::sample_io::sample_file_wildcard()
    }

    /// A time-stretched copy of `path`, cached by (file, ratio, method, semitones, options).
    pub fn load_stretched(
        &self,
        path: &Path,
        ratio: f64,
        method: StretchMethod,
        semitones: f64,
        options: &StretchOptions,
    ) -> Option<Arc<Sample>> {
        let key = self.stretch_key(path, ratio, method, semitones, options, &[])?;
        let source = self.load(path);
        self.stretched(key, source, None, |s| {
            time_stretch::time_stretch(&to_sample_data(s), ratio, method, semitones, options).map(|d| from_sample_data(d, s))
        })
    }

    /// A time-stretched copy along a warp map.
    pub fn load_stretched_mapped(
        &self,
        path: &Path,
        map: &StretchMap,
        method: StretchMethod,
        semitones: f64,
        options: &StretchOptions,
    ) -> Option<Arc<Sample>> {
        let key = self.stretch_key(path, 1.0, method, semitones, options, map)?;
        let source = self.load(path);
        self.stretched(key, source, None, |s| {
            time_stretch::time_stretch_mapped(&to_sample_data(s), map, method, semitones, options).map(|d| from_sample_data(d, s))
        })
    }

    /// A channel's precomputed span stretched by `ratio`, cached by the span's audio and `variant_key`.
    pub fn load_stretched_span(
        &self,
        variant_key: &str,
        span: &Sample,
        ratio: f64,
        method: StretchMethod,
        semitones: f64,
        options: &StretchOptions,
    ) -> Option<Arc<Sample>> {
        let mut h = fnv_samples(FNV_OFFSET, span.left_data());
        if let Some(r) = span.right.as_ref() {
            h = fnv_samples(h, r.as_slice());
        }
        let key = format!(
            "span|{h:016x}|{}|{}|{}|{:016x}|{}|{:016x}|{:016x}|{}{}",
            span.sample_rate.to_bits(),
            span.frames(),
            variant_key,
            ratio.to_bits(),
            method as i32,
            semitones.to_bits(),
            stretch_fingerprint(method),
            time_stretch::stretch_options_key(options, method),
            pro_fingerprint_key(method, options)
        );
        let source = Some(Arc::new(Sample {
            sample_rate: span.sample_rate,
            bits_per_sample: span.bits_per_sample,
            uses_floating_point_data: span.uses_floating_point_data,
            left: Channel::Memory(span.left_data().to_vec()),
            right: span.right.as_ref().map(|r| Channel::Memory(r.as_slice().to_vec())),
            loop_start: span.loop_start,
            loop_end: span.loop_end,
            acid_beats: span.acid_beats,
            marker_starts: span.marker_starts.clone(),
            file_markers: span.file_markers.clone(),
            slice_markers: span.slice_markers,
        }));
        let span_like = source.clone();
        self.stretched(key, source, span_like, |s| {
            time_stretch::time_stretch_span(&to_sample_data(s), ratio, method, semitones, options).map(|d| from_sample_data(d, s))
        })
    }

    fn stretch_key(
        &self,
        path: &Path,
        ratio: f64,
        method: StretchMethod,
        semitones: f64,
        options: &StretchOptions,
        map: &[(f64, f64)],
    ) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut map_hash = FNV_OFFSET;
        for (x, y) in map {
            map_hash = fnv(map_hash, &x.to_bits().to_le_bytes());
            map_hash = fnv(map_hash, &y.to_bits().to_le_bytes());
        }
        Some(format!(
            "{}|{}|{}|{:016x}|{}|{:016x}|{:016x}|{}|{:016x}{}",
            canon.to_string_lossy(),
            meta.len(),
            modified,
            ratio.to_bits(),
            method as i32,
            semitones.to_bits(),
            stretch_fingerprint(method),
            time_stretch::stretch_options_key(options, method),
            map_hash,
            pro_fingerprint_key(method, options)
        ))
    }

    fn stretched(
        &self,
        key: String,
        source: Option<Arc<Sample>>,
        // for a span (`loadStretchedSpan`): the span a disk copy's loop / beats are scaled from
        // (`copySpanInfo` on the disk read); `None` for a whole-file stretch.
        span_like: Option<Arc<Sample>>,
        compute: impl FnOnce(&Sample) -> Option<Sample>,
    ) -> Option<Arc<Sample>> {
        if let Some(s) = lock(&shared().state).stretched.get(&key) {
            return Some(s.clone());
        }
        let use_disk = stretch_disk_enabled();
        let file = self.cache_folder.join(format!("{:016x}.str", key_hash(&key)));
        if use_disk {
            if let Some(mut sample) = read_stretch_cache(&file) {
                if let Some(span) = span_like.as_ref() {
                    copy_span_info(span, &mut sample);
                }
                let sample = Arc::new(sample);
                lock(&shared().state).stretched.insert(key, sample.clone());
                return Some(sample);
            }
            // a damaged copy is deleted and made again
            if file.exists() && !verify_stretch_cache(&file) {
                let _ = std::fs::remove_file(&file);
            }
        }
        let source = source?;
        let out = compute(&source)?;
        if use_disk {
            let _ = std::fs::create_dir_all(&self.cache_folder);
            let _ = write_stretch_cache(&file, &out);
        }
        let out = Arc::new(out);
        lock(&shared().state).stretched.insert(key, out.clone());
        Some(out)
    }

    /// `SampleLibrary::lockedStretchedBytes()`: resident+locked bytes of
    /// the stretched copies mapped right now (-1: can't tell).
    pub fn locked_stretched_bytes() -> i64 {
        locked_stretched_bytes()
    }

    /// What the process's caches hold now.
    pub fn memory_use() -> MemoryUse {
        let state = lock(&shared().state);
        let samples: Vec<Arc<Sample>> = state.samples.values().filter_map(Weak::upgrade).collect();
        let stretched: Vec<Arc<Sample>> = state.stretched.values().cloned().collect();
        memory_use_of(&samples, &stretched)
    }

    /// Deletes the least recently written `*.pcm` cache files down to 3/4 of `limit`; returns the bytes left.
    pub fn prune_pcm_cache(folder: &Path, limit: u64) -> u64 {
        prune(folder, "pcm", limit)
    }

    /// The same for the stretched copies (`*.str`).
    pub fn prune_stretch_cache(folder: &Path, limit: u64) -> u64 {
        prune(folder, "str", limit)
    }
}

/// The WAV `smpl` loop and cue / LIST / acid / strc extras of `bytes`, validated against the
/// sample's (possibly capped) length (`SampleLibrary::decode` + `readWavExtras` in the C++).
fn apply_wav_extras(sample: &mut Sample, bytes: &[u8]) {
    let frames = sample.frames() as i64;
    if let Some((start, end)) = crate::wav::decode_smpl_loop(bytes, frames) {
        sample.loop_start = start;
        sample.loop_end = end;
    }
    let x = sample_io::read_wav_extras(bytes, frames);
    sample.marker_starts = x.marker_starts;
    sample.file_markers = x.cues;
    sample.slice_markers = x.slice_markers;
    sample.acid_beats = x.acid_beats;
}

fn truncate_frames(sample: &mut Sample, cap: usize) {
    if let Channel::Memory(left) = &mut sample.left {
        left.truncate(cap);
    }
    if let Some(Channel::Memory(right)) = &mut sample.right {
        right.truncate(cap);
    }
}

fn to_sample_data(s: &Sample) -> SampleData {
    SampleData {
        sample_rate: s.sample_rate,
        left: s.left_data().to_vec(),
        right: s.right_data().to_vec(),
        acid_beats: s.acid_beats,
        loop_start: s.loop_start,
        loop_end: s.loop_end,
        ..SampleData::default()
    }
}

fn from_sample_data(d: SampleData, like: &Sample) -> Sample {
    Sample {
        sample_rate: d.sample_rate,
        bits_per_sample: like.bits_per_sample,
        uses_floating_point_data: like.uses_floating_point_data,
        left: Channel::Memory(d.left),
        right: if d.right.is_empty() { None } else { Some(Channel::Memory(d.right)) },
        loop_start: d.loop_start,
        loop_end: d.loop_end,
        acid_beats: d.acid_beats,
        marker_starts: like.marker_starts.clone(),
        file_markers: like.file_markers.clone(),
        slice_markers: like.slice_markers,
    }
}

fn touch_pages(data: &[f32], from: usize, to: usize) -> f32 {
    if from >= to || to > data.len() {
        return 0.0;
    }
    let step = 4096 / std::mem::size_of::<f32>();
    let mut sum = 0.0f32;
    let mut i = from;
    while i < to {
        // SAFETY: `i < to <= data.len()` is checked above.
        sum += unsafe { std::ptr::read_volatile(&data[i]) };
        i += step;
    }
    sum
}

/// Brings in from disk the range `[from_seconds, to_seconds)` of a mapped sample.
/// Port of `lynx::prefetchSample` from `SampleLibrary.cpp`.
pub fn prefetch_sample(sample: &Sample, from_seconds: f64, to_seconds: f64) {
    let is_mapped = sample.left.is_mapped() || sample.right.as_ref().is_some_and(Channel::is_mapped);
    if !is_mapped || sample.sample_rate <= 0.0 || sample.frames() == 0 {
        return;
    }
    let frames = sample.frames() as f64;
    let from = (from_seconds * sample.sample_rate).clamp(0.0, frames) as usize;
    let to = (to_seconds * sample.sample_rate).clamp(0.0, frames) as usize;
    let _ = touch_pages(sample.left_data(), from, to);
    if sample.is_stereo() {
        let _ = touch_pages(sample.right_data(), from, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    struct Temp {
        dir: PathBuf,
    }

    impl Temp {
        fn new() -> Self {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("lynx-formats-d-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self { dir }
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
        fn cache(&self) -> PathBuf {
            self.dir.join("cache")
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const MP3: &[u8] = include_bytes!("../../lynx-codecs/tests/fixtures/cbr128_header.mp3");

    #[test]
    fn loads_once_and_streams_to_the_disk_cache() {
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let first = library.load(&path).expect("loads");
        assert!(first.frames() > 0 && first.is_stereo());
        assert!(first.left.is_mapped());
        assert!(first.right.as_ref().is_some_and(Channel::is_mapped));
        assert!(library.find_loaded(&path).is_some());
        let again = library.load(&path).expect("cached");
        assert!(Arc::ptr_eq(&first, &again));

        let disk = key_hash(&file_key(&path, "mp3").unwrap());
        let left = temp.cache().join(format!("{disk:016x}.L.pcm"));
        assert!(left.exists());
        assert!(verify_pcm_channel(&left));
        let other = SampleLibrary::with_cache_folder(temp.cache());
        let read_back = other.load(&path).expect("from cache");
        assert_eq!(read_back.frames(), first.frames());
        assert_eq!(read_back.left_data(), first.left_data());
        assert!(read_back.left.is_mapped());

        library.forget(&path);
        assert!(library.find_loaded(&path).is_none());
        assert!(library.load(&path).is_some());
    }

    // SampleLibrary::forgetShared: the decoded entry and every stretched copy keyed on the
    // file's path (its key starts with the full path and a '|') go; another file's stays.
    #[test]
    fn forgetting_a_path_drops_its_stretched_copies() {
        let sample = Arc::new(bare_sample(vec![0.25; 32], None));
        let mut state = State::default();
        state.stretched.insert("/music/a.wav|1|2".into(), sample.clone());
        state.stretched.insert("/music/a.wav|9".into(), sample.clone());
        state.stretched.insert("/music/ab.wav|1".into(), sample.clone());
        state.stretched.insert("span|1234".into(), sample);
        forget_stretched_under(&mut state, "/music/a.wav|");
        let mut keys: Vec<&str> = state.stretched.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["/music/ab.wav|1", "span|1234"]);
    }

    #[test]
    fn a_stereo_file_with_equal_channels_keeps_one() {
        let temp = Temp::new();
        let path = temp.file("same.flac", include_bytes!("../tests/fixtures/same.flac"));
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let sample = library.load(&path).expect("loads");
        assert!(sample.is_stereo());
        assert_eq!(sample.left_data(), sample.right_data());
        let disk = key_hash(&file_key(&path, "flac").unwrap());
        assert!(temp.cache().join(format!("{disk:016x}.R.same")).exists());
        assert!(!temp.cache().join(format!("{disk:016x}.R.pcm")).exists());
        // read back: the right channel is the left one
        library.forget(&path);
        let again = library.load(&path).expect("from cache");
        assert!(again.is_stereo());
        assert_eq!(again.left_data(), again.right_data());
    }

    #[test]
    fn a_stereo_file_with_different_channels_keeps_both() {
        let temp = Temp::new();
        let path = temp.file("tone.wv", include_bytes!("../tests/fixtures/tone.wv"));
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let sample = library.load(&path).expect("loads");
        assert!(sample.is_stereo());
        assert_ne!(sample.left_data(), sample.right_data());
        let disk = key_hash(&file_key(&path, "wv").unwrap());
        assert!(temp.cache().join(format!("{disk:016x}.R.diff")).exists());
        assert!(temp.cache().join(format!("{disk:016x}.R.pcm")).exists());
    }

    #[test]
    fn a_damaged_cache_is_decoded_again() {
        set_inline_cache_checks(true);
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let first = library.load(&path).expect("loads");
        let disk = key_hash(&file_key(&path, "mp3").unwrap());
        let left = temp.cache().join(format!("{disk:016x}.L.pcm"));
        let bytes = std::fs::read(&left).unwrap();
        std::fs::write(&left, &bytes[..bytes.len() - 8]).unwrap();
        assert!(!verify_pcm_channel(&left));
        library.forget(&path);
        let again = library.load(&path).expect("decodes again");
        assert_eq!(again.frames(), first.frames());
        assert!(verify_pcm_channel(&left));
    }

    #[test]
    fn content_is_shared_between_copies() {
        let temp = Temp::new();
        let a = temp.file("a.mp3", MP3);
        let b = temp.file("b.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let sa = library.load(&a).expect("a");
        let sb = library.load(&b).expect("b");
        assert!(Arc::ptr_eq(&sa, &sb));
    }

    fn bare_sample(left: Vec<f32>, right: Option<Vec<f32>>) -> Sample {
        Sample::from_decoded(DecodedAudio {
            sample_rate: 44100.0,
            bits_per_sample: 16,
            uses_floating_point_data: false,
            channels: std::iter::once(left).chain(right).collect(),
        })
    }

    // The C++ `sameContent` / `contentPrint` (round 190ks): everything beside the audio counts, so byte copies
    // whose loop / markers / beats differ are not interchangeable.
    #[test]
    fn same_audio_with_different_loop_markers_or_beats_is_not_the_same_content() {
        let base = bare_sample(vec![0.0, 0.5, -0.5], Some(vec![0.25, 0.0, 0.0]));
        let copy = bare_sample(vec![0.0, 0.5, -0.5], Some(vec![0.25, 0.0, 0.0]));
        assert!(same_content(&base, &copy));
        assert_eq!(content_print(&base), content_print(&copy));

        let mut looped = clone_sample(&copy);
        looped.loop_start = 1;
        looped.loop_end = 3;
        assert!(!same_content(&base, &looped));
        assert_ne!(content_print(&base), content_print(&looped));

        let mut marked = clone_sample(&copy);
        marked.marker_starts = vec![2];
        assert!(!same_content(&base, &marked));
        assert_ne!(content_print(&base), content_print(&marked));

        let mut named = clone_sample(&copy);
        named.file_markers = vec![lynx_engine::audio_edit::Cue { start: 1, end: 1, name: "one".into() }];
        assert!(!same_content(&base, &named));

        let mut beaten = clone_sample(&copy);
        beaten.acid_beats = 4.0;
        beaten.slice_markers = 3;
        assert!(!same_content(&base, &beaten));

        // the C++ contentPrint vector for this shape (left [0, 1, -1] mono is covered in contentshare's tests;
        // here the print must at least be stable and field-sensitive, which the != checks above pin)
        assert_ne!(content_print(&base), 0);
    }

    fn clone_sample(s: &Sample) -> Sample {
        Sample {
            sample_rate: s.sample_rate,
            bits_per_sample: s.bits_per_sample,
            uses_floating_point_data: s.uses_floating_point_data,
            left: Channel::Memory(s.left_data().to_vec()),
            right: s.right.as_ref().map(|r| Channel::Memory(r.as_slice().to_vec())),
            loop_start: s.loop_start,
            loop_end: s.loop_end,
            acid_beats: s.acid_beats,
            marker_starts: s.marker_starts.clone(),
            file_markers: s.file_markers.clone(),
            slice_markers: s.slice_markers,
        }
    }

    #[test]
    fn share_content_prunes_dead_candidates_and_picks_the_same_copy() {
        let same = Arc::new(bare_sample(vec![1.0], None));
        let other = {
            let mut s = bare_sample(vec![1.0], None);
            s.acid_beats = 8.0;
            Arc::new(s)
        };
        let dead = Arc::new(bare_sample(vec![9.0], None));
        let mut candidates = vec![Arc::downgrade(&dead), Arc::downgrade(&other), Arc::downgrade(&same)];
        drop(dead);
        let data = Arc::new(bare_sample(vec![1.0], None));
        let shared = share_content(&mut candidates, data.clone());
        assert!(Arc::ptr_eq(&shared, &same));
        assert_eq!(candidates.len(), 2, "the dead candidate went");
        // no match: data itself, remembered at the end
        let fresh = Arc::new(bare_sample(vec![2.0], None));
        let shared = share_content(&mut candidates, fresh.clone());
        assert!(Arc::ptr_eq(&shared, &fresh));
        assert_eq!(candidates.len(), 3);
    }

    #[test]
    fn copies_with_different_loops_are_not_shared() {
        fn wav(looped: bool) -> Vec<u8> {
            let mut body = b"WAVE".to_vec();
            let chunk = |body: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]| {
                body.extend_from_slice(id);
                body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
                body.extend_from_slice(payload);
                if payload.len() & 1 != 0 {
                    body.push(0);
                }
            };
            let mut fmt = Vec::new();
            fmt.extend_from_slice(&1u16.to_le_bytes());
            fmt.extend_from_slice(&1u16.to_le_bytes());
            fmt.extend_from_slice(&44100u32.to_le_bytes());
            fmt.extend_from_slice(&88200u32.to_le_bytes());
            fmt.extend_from_slice(&2u16.to_le_bytes());
            fmt.extend_from_slice(&16u16.to_le_bytes());
            chunk(&mut body, b"fmt ", &fmt);
            chunk(&mut body, b"data", &[0u8; 200]);
            if looped {
                let mut smpl = vec![0u8; 60];
                smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
                smpl[44..48].copy_from_slice(&12u32.to_le_bytes());
                smpl[48..52].copy_from_slice(&79u32.to_le_bytes());
                chunk(&mut body, b"smpl", &smpl);
            }
            let mut out = b"RIFF".to_vec();
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&body);
            out
        }
        let temp = Temp::new();
        let plain = temp.file("plain.wav", &wav(false));
        let looped_a = temp.file("looped-a.wav", &wav(true));
        let looped_b = temp.file("looped-b.wav", &wav(true));
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let a = library.load(&plain).expect("plain");
        let b = library.load(&looped_a).expect("looped");
        let c = library.load(&looped_b).expect("looped copy");
        assert_eq!(a.loop_end, -1);
        assert_eq!(b.loop_end, 80);
        assert!(!Arc::ptr_eq(&a, &b), "same audio, different loop: not shared");
        assert!(Arc::ptr_eq(&b, &c), "identical copies still share");
    }

    // src/engine/ShareMemoryTest.cpp: two paths playing one decoded copy count once in memoryUse.
    #[test]
    fn memory_use_counts_a_shared_copy_once() {
        let decoded = |frames: usize| {
            Arc::new(Sample::from_decoded(DecodedAudio {
                sample_rate: 44100.0,
                bits_per_sample: 32,
                uses_floating_point_data: true,
                channels: vec![vec![0.5f32; frames]],
            }))
        };
        let one = decoded(100);
        let two = decoded(50);
        let use_ = memory_use_of(&[one.clone(), one.clone(), two.clone()], &[]);
        assert_eq!(use_.samples, 2);
        assert_eq!(use_.sample_bytes, one.held_bytes() + two.held_bytes());
        // the stretched cache counts every key, even when two keys hold one copy
        let stretched = memory_use_of(&[], &[one.clone(), one.clone()]);
        assert_eq!(stretched.stretched, 2);
        assert_eq!(stretched.stretched_bytes, 2 * one.held_bytes());
        assert_eq!(stretched.stretched_mapped, 0);
    }

    #[test]
    fn stretches_and_caches_the_result() {
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let source = library.load(&path).expect("loads");
        let options = StretchOptions::default();
        let stretched = library
            .load_stretched(&path, 2.0, StretchMethod::General, 0.0, &options)
            .expect("stretches");
        let expected = (source.frames() as f64 * 2.0).round() as usize;
        assert!((stretched.frames() as i64 - expected as i64).abs() <= 2);
        let again = library.load_stretched(&path, 2.0, StretchMethod::General, 0.0, &options).expect("cached");
        assert!(Arc::ptr_eq(&stretched, &again));
        let str_file = std::fs::read_dir(temp.cache())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|x| x.to_str()) == Some("str"))
            .expect("str file");
        assert!(verify_stretch_cache(&str_file));
        // a damaged copy is made again
        let bytes = std::fs::read(&str_file).unwrap();
        std::fs::write(&str_file, &bytes[..bytes.len() - 8]).unwrap();
        assert!(!verify_stretch_cache(&str_file));
        lock(&shared().state).stretched.clear();
        let rebuilt = library
            .load_stretched(&path, 2.0, StretchMethod::General, 0.0, &options)
            .expect("rebuilt");
        assert_eq!(rebuilt.frames(), stretched.frames());
        assert!(verify_stretch_cache(&str_file));
    }

    #[test]
    fn stretches_a_span() {
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let source = library.load(&path).expect("loads");
        let options = StretchOptions::default();
        let span = library
            .load_stretched_span("v1", &source, 1.5, StretchMethod::General, 0.0, &options)
            .expect("stretches");
        assert!(span.frames() > source.frames());
        let again = library
            .load_stretched_span("v1", &source, 1.5, StretchMethod::General, 0.0, &options)
            .expect("cached");
        assert!(Arc::ptr_eq(&span, &again));
    }

    #[test]
    fn the_stretch_fingerprint_is_per_method() {
        let general = stretch_fingerprint(StretchMethod::General);
        assert_eq!(general, stretch_fingerprint(StretchMethod::General)); // cached
        assert_ne!(general, stretch_fingerprint(StretchMethod::Mono));
    }

    #[test]
    fn complex_pro_has_its_own_separate_fingerprint() {
        let plain = StretchOptions::default();
        let mut pro = StretchOptions::default();
        pro.modes.complex_pro = true;
        // only Complex Pro gets the separate print; plain Complex and other methods get none
        assert_eq!(pro_fingerprint_key(StretchMethod::Complex, &plain), "");
        assert_eq!(pro_fingerprint_key(StretchMethod::General, &pro), "");
        let key = pro_fingerprint_key(StretchMethod::Complex, &pro);
        assert!(key.starts_with("|pf"), "{key}");
        assert_eq!(key.len(), 3 + 16);
        assert_eq!(key, pro_fingerprint_key(StretchMethod::Complex, &pro)); // printed once, cached
        assert_ne!(pro_fingerprint(), 0);
        assert_ne!(pro_fingerprint(), stretch_fingerprint(StretchMethod::Complex));
        // and it is in the stretch cache key itself, separately from the options key
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let plain_key = library.stretch_key(&path, 1.5, StretchMethod::Complex, 0.0, &plain, &[]).unwrap();
        let pro_key = library.stretch_key(&path, 1.5, StretchMethod::Complex, 0.0, &pro, &[]).unwrap();
        assert!(!plain_key.contains("|pf"), "{plain_key}");
        assert!(pro_key.contains(&key), "{pro_key}");
        assert_ne!(plain_key, pro_key);
    }

    #[test]
    fn a_large_file_streams_through_the_disk_cache() {
        const FRAMES: usize = 1_500_000; // ~34 s at 44.1 kHz: above the default streaming threshold
        fn sample(i: usize, c: usize) -> i16 {
            ((((i * 31 + c * 997) % 4001) as i32 - 2000) * 12) as i16
        }
        fn u16be(v: &mut Vec<u8>, x: u16) {
            v.extend_from_slice(&x.to_be_bytes());
        }
        fn u32be(v: &mut Vec<u8>, x: u32) {
            v.extend_from_slice(&x.to_be_bytes());
        }
        fn chunk(v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
            v.extend_from_slice(id);
            u32be(v, body.len() as u32);
            v.extend_from_slice(body);
            if body.len() & 1 != 0 {
                v.push(0);
            }
        }
        // a 44 100 Hz stereo 16-bit AIFF (the format sample_io decodes by content)
        let mut comm = Vec::new();
        u16be(&mut comm, 2);
        u32be(&mut comm, FRAMES as u32);
        u16be(&mut comm, 16);
        comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]); // 44100 in extended80
        let mut pcm = Vec::with_capacity(FRAMES * 4);
        for i in 0..FRAMES {
            for c in 0..2 {
                u16be(&mut pcm, sample(i, c) as u16);
            }
        }
        let mut ssnd = Vec::with_capacity(pcm.len() + 8);
        u32be(&mut ssnd, 0);
        u32be(&mut ssnd, 0);
        ssnd.extend_from_slice(&pcm);
        let mut body = Vec::new();
        body.extend_from_slice(b"AIFF");
        chunk(&mut body, b"COMM", &comm);
        chunk(&mut body, b"SSND", &ssnd);
        let mut bytes = Vec::with_capacity(body.len() + 8);
        bytes.extend_from_slice(b"FORM");
        u32be(&mut bytes, body.len() as u32);
        bytes.extend_from_slice(&body);

        let check = |s: &Sample| {
            assert_eq!(s.frames(), FRAMES);
            assert_eq!(s.sample_rate, 44100.0);
            for i in [0, 1, FRAMES / 2, FRAMES - 1] {
                assert_eq!(s.left_data()[i], sample(i, 0) as f32 / 32768.0, "left {i}");
                assert_eq!(s.right_data()[i], sample(i, 1) as f32 / 32768.0, "right {i}");
            }
        };

        let temp = Temp::new();
        let path = temp.file("big.aiff", &bytes);
        let library = SampleLibrary::with_cache_folder(temp.cache()).with_content_sharing(false);
        let first = library.load(&path).expect("large file loads");
        check(&first);
        assert!(first.left.is_mapped() && first.right.as_ref().is_some_and(Channel::is_mapped));
        let disk = key_hash(&file_key(&path, "aiff").unwrap());
        let left = temp.cache().join(format!("{disk:016x}.L.pcm"));
        assert_eq!(std::fs::metadata(&left).unwrap().len() as usize, cachecheck::pcm::HEADER_BYTES + FRAMES * 4);
        assert!(verify_pcm_channel(&left));
        // read back from the disk cache alone: still mapped, still exact at both ends
        library.forget(&path);
        let again = library.load(&path).expect("large file from cache");
        check(&again);
        assert!(again.left.is_mapped());
        assert_eq!(again.left_data(), first.left_data());
    }

    #[test]
    fn prunes_the_caches_to_the_limit() {
        let temp = Temp::new();
        std::fs::create_dir_all(temp.cache()).unwrap();
        for i in 0..4 {
            std::fs::write(temp.cache().join(format!("{i}.pcm")), vec![0u8; 1000]).unwrap();
        }
        let left = SampleLibrary::prune_pcm_cache(&temp.cache(), 2000);
        assert!(left <= 1500);
        assert_eq!(std::fs::read_dir(temp.cache()).unwrap().count(), 1);
        std::fs::write(temp.cache().join("x.str"), vec![0u8; 1000]).unwrap();
        assert!(SampleLibrary::prune_stretch_cache(&temp.cache(), 500) <= 500);
        assert!(!temp.cache().join("x.str").exists());
    }

    #[test]
    fn memory_use_counts_mapped_and_memory_samples() {
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let sample = library.load(&path).expect("loads");
        // a short file under the default threshold stays in RAM (held here, so the count is not another test's)
        let ram_temp = Temp::new();
        let ram_path = ram_temp.file("ram.mp3", MP3);
        let ram_sample = SampleLibrary::with_cache_folder(ram_temp.cache()).load(&ram_path).expect("loads in RAM");
        let use_ = SampleLibrary::memory_use();
        assert!(use_.samples >= 1);
        assert!(ram_sample.frames() > 0);
        assert!(use_.mapped_bytes >= sample.left.bytes() as i64);
        prefetch_sample(&sample, 0.0, 0.5);
    }

    #[test]
    fn wav_load_reads_smpl_loop_and_extras() {
        let temp = Temp::new();
        // Build a 100-frame mono 16-bit WAV with smpl + acid + cue chunks.
        let mut body = b"WAVE".to_vec();
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
        fmt.extend_from_slice(&1u16.to_le_bytes()); // mono
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&88200u32.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        body.extend_from_slice(b"fmt ");
        body.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        body.extend_from_slice(&fmt);

        let data = vec![0u8; 200];
        body.extend_from_slice(b"data");
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(&data);

        let mut smpl = vec![0u8; 36 + 24];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
        smpl[36 + 8..36 + 12].copy_from_slice(&12u32.to_le_bytes());
        smpl[36 + 12..36 + 16].copy_from_slice(&79u32.to_le_bytes());
        body.extend_from_slice(b"smpl");
        body.extend_from_slice(&(smpl.len() as u32).to_le_bytes());
        body.extend_from_slice(&smpl);

        let mut acid = vec![0u8; 24];
        acid[12..16].copy_from_slice(&4u32.to_le_bytes());
        acid[20..24].copy_from_slice(&120.0f32.to_le_bytes());
        body.extend_from_slice(b"acid");
        body.extend_from_slice(&(acid.len() as u32).to_le_bytes());
        body.extend_from_slice(&acid);

        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(body.len() as u32).to_le_bytes());
        wav.extend_from_slice(&body);

        let path = temp.file("looped.wav", &wav);
        let library = SampleLibrary::with_cache_folder(temp.cache());
        let sample = library.load(&path).expect("loads wav");
        assert_eq!(sample.loop_start, 12);
        assert_eq!(sample.loop_end, 80);
        assert_eq!(sample.acid_beats, 4.0);
    }

    // `lockedpages::lockedBytes` / `SampleLibrary::lockedStretchedBytes`.
    #[test]
    fn locked_bytes_at_null_and_empty_are_zero() {
        assert_eq!(locked_bytes_at(std::ptr::null(), 0), 0);
        assert_eq!(locked_bytes_at(std::ptr::null(), 4096), 0);
        let byte = 1u8;
        assert_eq!(locked_bytes_at(&raw const byte, 0), 0);
    }

    #[cfg(unix)]
    #[test]
    fn locked_bytes_at_counts_resident_pages() {
        // Two fully touched anonymous pages: mincore reports both resident,
        // capped at the requested length (the C++ formula).
        let mut data = vec![0u8; 8192];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        assert_eq!(locked_bytes_at(data.as_ptr(), data.len()), 8192);
        assert_eq!(locked_bytes_at(data.as_ptr(), 4096), 4096);
    }

    #[test]
    fn locked_stretched_registry_lifecycle() {
        let temp = Temp::new();
        let file = temp.cache().join("reg.str");
        std::fs::create_dir_all(temp.cache()).unwrap();
        let source = bare_sample(vec![0.25f32; 2048], Some(vec![-0.25f32; 2048]));
        write_stretch_cache(&file, &source).unwrap();

        // A mapped stretched copy read back from disk registers its locked
        // channels; dropping it prunes the weak entries on the next query.
        let mapped = read_stretch_cache(&file).expect("reads stretch cache");
        let (ptr, len) = match &mapped.left {
            Channel::Mapped(m) => m.locked_range(),
            Channel::Memory(_) => panic!("stretch cache maps its channels"),
        };
        if len > 0 {
            let registered = lock(locked_copies())
                .iter()
                .filter_map(Weak::upgrade)
                .any(|copy| copy.locked_range().0 == ptr);
            assert!(registered, "locked stretched copy is registered");
            let total = locked_stretched_bytes();
            assert!(total == -1 || (total > 0 && total <= 2 * len as i64), "total {total}");
        }
        drop(mapped);
        let _ = locked_stretched_bytes(); // prunes expired weaks
        let still = lock(locked_copies())
            .iter()
            .filter_map(Weak::upgrade)
            .any(|copy| copy.locked_range().0 == ptr && copy.locked > 0);
        // The pointer may be reused by another test's mapping only after
        // this one's unmap; a live entry at the same address is possible in
        // principle, so only assert when the range was never locked.
        if len == 0 {
            assert!(!still);
        }
    }

    // `SampleLibrary::decode`: an in-RAM copy is capped at ten minutes (the streamed copy is not),
    // and the WAV loop is validated against the capped length.
    #[test]
    fn in_memory_loads_are_capped_at_ten_minutes() {
        fn wav(frames: usize, loop_end_inclusive: Option<u32>) -> Vec<u8> {
            let mut smpl = Vec::new();
            if let Some(end) = loop_end_inclusive {
                smpl = vec![0u8; 60];
                smpl[28..32].copy_from_slice(&1u32.to_le_bytes()); // one loop
                smpl[44..48].copy_from_slice(&100u32.to_le_bytes()); // Loop0Start
                smpl[48..52].copy_from_slice(&end.to_le_bytes()); // Loop0End (inclusive)
            }
            let data_len = frames * 2;
            let mut out = Vec::new();
            out.extend_from_slice(b"RIFF");
            out.extend_from_slice(&((36 + data_len + if smpl.is_empty() { 0 } else { 8 + smpl.len() }) as u32).to_le_bytes());
            out.extend_from_slice(b"WAVEfmt ");
            out.extend_from_slice(&16u32.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes()); // mono
            out.extend_from_slice(&1000u32.to_le_bytes()); // 1 kHz: 600 s is 600_000 frames
            out.extend_from_slice(&2000u32.to_le_bytes());
            out.extend_from_slice(&2u16.to_le_bytes());
            out.extend_from_slice(&16u16.to_le_bytes());
            if !smpl.is_empty() {
                out.extend_from_slice(b"smpl");
                out.extend_from_slice(&(smpl.len() as u32).to_le_bytes());
                out.extend_from_slice(&smpl);
            }
            out.extend_from_slice(b"data");
            out.extend_from_slice(&(data_len as u32).to_le_bytes());
            out.extend(std::iter::repeat_n(1000i16.to_le_bytes(), frames).flatten());
            out
        }
        let temp = Temp::new();
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(1.0e18)
            .with_content_sharing(false);
        // 700 s at 1 kHz, never streamed: capped to the 10-minute safety limit
        let path = temp.file("long.wav", &wav(700_000, None));
        let sample = library.load(&path).expect("loads");
        assert_eq!(sample.frames(), 600_000);
        assert!(!sample.left.is_mapped());
        // a loop past the cap is refused; one inside it is kept
        let past = temp.file("past.wav", &wav(700_000, Some(649_999)));
        let sample = library.load(&past).expect("loads past");
        assert_eq!((sample.loop_start, sample.loop_end), (-1, -1));
        let inside = temp.file("inside.wav", &wav(700_000, Some(199)));
        let sample = library.load(&inside).expect("loads inside");
        assert_eq!((sample.loop_start, sample.loop_end), (100, 200));
    }

    #[test]
    fn stretch_disk_gate_and_stale_temp_pruning() {
        assert!(!stretch_disk_enabled_from(Some("0".into())));
        assert!(!stretch_disk_enabled_from(Some("0off".into())));
        assert!(stretch_disk_enabled_from(Some("1".into())));
        assert!(stretch_disk_enabled_from(None));

        let temp = Temp::new();
        std::fs::create_dir_all(temp.cache()).unwrap();
        let stale = temp.cache().join("0123abcd.str.456.tmp");
        let fresh = temp.cache().join("89abcdef.str.789.tmp");
        std::fs::write(&stale, b"cut short").unwrap();
        std::fs::write(&fresh, b"being written").unwrap();
        std::fs::File::open(&stale)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200))
            .unwrap();
        std::fs::write(temp.cache().join("x.str"), vec![0u8; 10]).unwrap();
        SampleLibrary::prune_stretch_cache(&temp.cache(), 100_000);
        assert!(!stale.exists(), "a .str temp older than an hour is pruned");
        assert!(fresh.exists(), "a fresh .str temp is kept");
    }

    #[test]
    fn copy_span_info_scales_the_loop_and_keeps_the_beats() {
        let mut span = bare_sample(vec![0.0f32; 100], None);
        span.loop_start = 10;
        span.loop_end = 50;
        span.acid_beats = 4.0;
        let mut out = bare_sample(vec![0.0f32; 300], None);
        copy_span_info(&span, &mut out);
        assert_eq!((out.loop_start, out.loop_end), (30, 150));
        assert_eq!(out.acid_beats, 4.0);
        // shrunk hard: the rounded end never passes the rounded start
        let mut tiny = bare_sample(vec![0.0f32; 5], None);
        copy_span_info(&span, &mut tiny);
        assert_eq!((tiny.loop_start, tiny.loop_end), (1, 3));
        // a span without a loop leaves the copy's loop alone (and still carries the beats)
        let mut plain = bare_sample(vec![0.0f32; 100], None);
        plain.acid_beats = 2.5;
        let mut out = bare_sample(vec![0.0f32; 100], None);
        out.loop_start = 7;
        out.loop_end = 9;
        copy_span_info(&plain, &mut out);
        assert_eq!((out.loop_start, out.loop_end), (7, 9));
        assert_eq!(out.acid_beats, 2.5);
    }

    // `loadStretchedSpan` from the disk cache: `copySpanInfo` scales the span's loop into the copy
    // read back (the computed path gets it from the stretcher; the disk path must do it itself).
    #[test]
    fn a_span_read_from_the_disk_cache_keeps_its_scaled_loop() {
        let temp = Temp::new();
        std::fs::create_dir_all(temp.cache()).unwrap();
        let mut span = bare_sample((0..100).map(|i| 0.01 * i as f32).collect(), None);
        span.sample_rate = 44100.0;
        span.loop_start = 10;
        span.loop_end = 50;
        span.acid_beats = 2.5;
        let method = StretchMethod::General;
        let options = StretchOptions::default();
        let ratio: f64 = 3.0;
        // the span cache key, as `load_stretched_span` builds it
        let mut h = fnv_samples(FNV_OFFSET, span.left_data());
        if let Some(r) = span.right.as_ref() {
            h = fnv_samples(h, r.as_slice());
        }
        let key = format!(
            "span|{h:016x}|{}|{}|{}|{:016x}|{}|{:016x}|{:016x}|{}{}",
            span.sample_rate.to_bits(),
            span.frames(),
            "diskspan",
            ratio.to_bits(),
            method as i32,
            0f64.to_bits(),
            stretch_fingerprint(method),
            time_stretch::stretch_options_key(&options, method),
            pro_fingerprint_key(method, &options)
        );
        let file = temp.cache().join(format!("{:016x}.str", key_hash(&key)));
        let mut disk = bare_sample(vec![0.25f32; 300], None);
        disk.sample_rate = 44100.0;
        write_stretch_cache(&file, &disk).unwrap();

        let library = SampleLibrary::with_cache_folder(temp.cache());
        let out = library.load_stretched_span("diskspan", &span, ratio, method, 0.0, &options).expect("span from disk");
        assert_eq!(out.frames(), 300);
        assert!(out.left_data().iter().all(|v| *v == 0.25), "the disk copy, not a fresh stretch");
        assert_eq!((out.loop_start, out.loop_end), (30, 150));
        assert_eq!(out.acid_beats, 2.5);
    }

    // `markUsed`: reading a streamed copy back stamps it used again (only when over an hour old),
    // so the LRU prune does not throw away the samples a project actually plays.
    #[test]
    fn a_streamed_hit_marks_its_cache_file_used() {
        let temp = Temp::new();
        let path = temp.file("sample.mp3", MP3);
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        assert!(library.load(&path).is_some());
        let disk = key_hash(&file_key(&path, "mp3").unwrap());
        let left = temp.cache().join(format!("{disk:016x}.L.pcm"));
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        std::fs::File::open(&left).unwrap().set_modified(old).unwrap();
        library.forget(&path);
        assert!(library.load(&path).is_some());
        let marked = std::fs::metadata(&left).unwrap().modified().unwrap();
        assert!(marked > old + std::time::Duration::from_secs(3600), "the hit stamped the file used");
        // a missing file is left missing, not created
        let missing = temp.cache().join("nope.pcm");
        mark_used(&missing);
        assert!(!missing.exists());
    }

    #[test]
    fn video_paths_are_recognised_by_extension() {
        for yes in ["a.mp4", "a.MP4", "dir/a.m4v", "a.mov", "a.webm", "a.mkv", "a.ogv", "a.m2ts"] {
            assert!(is_video_path(yes), "{yes}");
        }
        for no in ["a.wav", "a.mp44", "a.mp4x", "noext", "dir.x/a", "a.", "a.mp3"] {
            assert!(!is_video_path(no), "{no}");
        }
    }

    // `decode` / `createReader`: a video's sound track (and an M4A) is the WAV the app's decoder
    // wrote; without a decoder handed in, neither loads at all. A video's disk cache is keyed on
    // the WAV, an M4A's on the M4A itself.
    #[test]
    fn video_and_system_decoded_sources_load_through_the_app_decoder() {
        let temp = Temp::new();
        let library = SampleLibrary::with_cache_folder(temp.cache())
            .with_stream_above_seconds(0.0)
            .with_content_sharing(false);
        let video = temp.file("clip.mp4", b"not a wav");
        let m4a = temp.file("take.m4a", b"not a wav");
        // no decoder handed in: neither source loads (and readMono agrees)
        set_video_sound_decoder(None);
        set_sound_file_decoder(None);
        assert!(library.load(&video).is_none());
        assert!(library.load(&m4a).is_none());
        assert!(library.read_mono(&video, 1.0).is_none());

        // a tiny WAV stands in for the decoder-written sound track
        let wav_path = temp.file("sound.wav", include_bytes!("../tests/fixtures/tone.wav"));
        let wav_for_video = wav_path.clone();
        set_video_sound_decoder(Some(Arc::new(move |_p: &Path| Some(wav_for_video.clone()))));
        let wav_for_m4a = wav_path.clone();
        set_sound_file_decoder(Some(Arc::new(move |_p: &Path| Some(wav_for_m4a.clone()))));
        let from_video = library.load(&video);
        let from_m4a = library.load(&m4a);
        set_video_sound_decoder(None);
        set_sound_file_decoder(None);
        let from_video = from_video.expect("video loads through its sound track");
        let from_m4a = from_m4a.expect("m4a loads through the app decoder");
        assert_eq!(from_video.frames(), from_m4a.frames());
        assert!(from_video.frames() > 0);
        assert!(library.wildcard().contains("*.wav"));
        assert!(library.wildcard().contains("*.m4a"));

        // streamed (threshold 0): the video's cache files carry the WAV's key, the M4A's its own
        let video_disk = key_hash(&file_key(&wav_path, "wav").unwrap());
        assert!(temp.cache().join(format!("{video_disk:016x}.L.pcm")).exists(), "video keyed on its WAV");
        let m4a_disk = key_hash(&file_key(&m4a, "m4a").unwrap());
        assert!(temp.cache().join(format!("{m4a_disk:016x}.L.pcm")).exists(), "m4a keyed on itself");
    }
}
