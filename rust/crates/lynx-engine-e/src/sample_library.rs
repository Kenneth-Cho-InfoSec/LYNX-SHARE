//! Port of the cache half of `src/engine/SampleLibrary.{h,cpp}`: decoded samples shared by path (and by content),
//! the pitch-preserving stretch cache, the disk cache's pruning and the memory report.
//!
//! `SampleLibrary` in the C++ also decodes the file formats through JUCE. That is the [`SampleDecoder`] boundary
//! here (a real basic WAV reader, [`WavDecoder`], is included); the stretch itself comes from `lynx-engine`'s
//! `time_stretch`, on its `SampleData`. The process-wide cache is the C++'s `sharedCache`, with the same
//! single-flight rule (a path being decoded is waited for, not decoded twice) and content sharing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::SystemTime;

use lynx_core::samplefiles;

use crate::cache_check::{self, Verdict};
use lynx_engine::time_stretch::{
    self, SampleData, StretchMap, StretchMethod, StretchOptions,
};

/// Above this many seconds a sample goes to the disk cache instead of staying entirely in RAM ("disk streaming").
pub const STREAM_ABOVE_SECONDS: f64 = 30.0;

/// Where the cache files go under `base` (the C++ asks the platform for the cache folder).
pub fn cache_folder(base: &Path) -> PathBuf {
    base.join("LYNX").join("Sample cache")
}

/// The process cache: decoded samples by path, the ones loading now, the same content by fingerprint, the stretched
/// copies.
#[derive(Default)]
struct SharedCache {
    entries: HashMap<String, Weak<SampleData>>,
    loading: HashSet<String>,
    by_content: HashMap<u64, Vec<Weak<SampleData>>>,
    stretched: HashMap<String, Arc<SampleData>>,
}

fn cache() -> &'static Mutex<SharedCache> {
    static CACHE: OnceLock<Mutex<SharedCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SharedCache::default()))
}
fn decoded() -> &'static Condvar {
    static DONE: OnceLock<Condvar> = OnceLock::new();
    DONE.get_or_init(Condvar::new)
}

/// Decodes one sample file (the C++'s `juce::AudioFormatManager`). `None` when it cannot be read.
pub trait SampleDecoder: Send + Sync {
    fn decode(&self, path: &Path) -> Option<SampleData>;
}

/// A fingerprint of the content: the audio and what a channel reads beside it.
fn content_print(d: &SampleData) -> u64 {
    let left: Vec<u8> = d.left.iter().flat_map(|v| v.to_le_bytes()).collect();
    let right: Vec<u8> = d.right.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut h = crate::xxh3::Hasher::new();
    h.add(&left);
    h.add(&right);
    for field in [d.sample_rate, d.loop_start as f64, d.loop_end as f64, d.acid_beats as f64, d.crop_from as f64, d.crop_to as f64] {
        h.add(&field.to_le_bytes());
    }
    h.add(&[d.cropped as u8, if d.right.is_empty() { 0 } else { 1 }]);
    h.value()
}

fn same_content(a: &SampleData, b: &SampleData) -> bool {
    a.sample_rate == b.sample_rate
        && a.loop_start == b.loop_start
        && a.loop_end == b.loop_end
        && a.acid_beats == b.acid_beats
        && a.cropped == b.cropped
        && a.crop_from == b.crop_from
        && a.crop_to == b.crop_to
        && a.left.len() == b.left.len()
        && a.right.len() == b.right.len()
        && a.left == b.left
        && a.right == b.right
}

/// The data already in RAM with the same content, else `data` itself (then remembered); under the cache's lock.
fn share_content(shared: &mut SharedCache, data: Arc<SampleData>, print: u64) -> Arc<SampleData> {
    let list = shared.by_content.entry(print).or_default();
    let mut i = 0;
    while i < list.len() {
        match list[i].upgrade() {
            Some(other) => {
                if same_content(&other, &data) {
                    return other;
                }
                i += 1;
            }
            None => {
                list.swap_remove(i); // (its last user let it go)
            }
        }
    }
    list.push(Arc::downgrade(&data));
    data
}

/// What the decoded and stretched samples hold now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryUse {
    pub samples: i32,
    pub mapped_samples: i32,
    pub stretched: i32,
    pub sample_bytes: i64,
    pub mapped_bytes: i64,
    pub stretched_bytes: i64,
    pub stretched_mapped: i32,
    pub stretched_mapped_bytes: i64,
}

/// The sample library of one engine (its decoder); the caches are the process's.
pub struct SampleLibrary {
    decoder: Box<dyn SampleDecoder>,
    decoder_id: String,
    disk: Option<DiskCache>,
}

impl SampleLibrary {
    pub fn new(decoder: Box<dyn SampleDecoder>) -> Self {
        Self { decoder, decoder_id: "default".to_string(), disk: None }
    }

    /// The decoder's id is part of the disk cache key (a file read by another decoder is decoded again).
    pub fn with_decoder_id(mut self, id: &str) -> Self {
        self.decoder_id = id.to_string();
        self
    }

    /// Keeps the decoded copies of long samples in `folder` (`*.L.pcm` / `*.R.pcm`).
    pub fn with_disk_cache(mut self, folder: PathBuf) -> Self {
        self.disk = Some(DiskCache::new(folder));
        self
    }

    /// The same, with the length above which a sample is kept on disk.
    pub fn with_disk_cache_config(mut self, folder: PathBuf, stream_above_seconds: f64) -> Self {
        self.disk = Some(DiskCache { folder, stream_above_seconds });
        self
    }

    fn finish_load(&self, key: String, data: Option<Arc<SampleData>>) -> Option<Arc<SampleData>> {
        let mut guard = cache().lock().unwrap();
        guard.loading.remove(&key);
        let out = match data {
            Some(data) => {
                let print = content_print(&data);
                let shared = share_content(&mut guard, data, print);
                guard.entries.insert(key, Arc::downgrade(&shared));
                Some(shared)
            }
            None => None,
        };
        decoded().notify_all();
        out
    }

    pub fn wildcard() -> String {
        samplefiles::sample_file_wildcard()
    }

    /// The audio files LYNX loads as samples (by extension).
    pub fn is_sample_file(path: &Path) -> bool {
        path.extension().map(|e| samplefiles::is_sample_extension(&e.to_string_lossy())).unwrap_or(false)
    }

    /// The decoded sample, decoded once and shared (the same path is never decoded twice).
    pub fn load(&self, path: &Path) -> Option<Arc<SampleData>> {
        let key = path.to_string_lossy().to_string();
        let mut guard = cache().lock().unwrap();
        loop {
            if let Some(data) = guard.entries.get(&key).and_then(Weak::upgrade) {
                return Some(data);
            }
            if guard.loading.contains(&key) {
                guard = decoded().wait(guard).unwrap();
                continue;
            }
            guard.loading.insert(key.clone());
            break;
        }
        drop(guard);

        // the disk cache first: a long sample decoded before is not decoded again
        let disk_key = self.disk.as_ref().and_then(|d| d.key(path, &self.decoder_id));
        let mut damaged = None;
        if let (Some(disk), Some(dk)) = (&self.disk, &disk_key) {
            match disk.read(dk) {
                CacheRead::Ok(data) => return self.finish_load(key, Some(Arc::new(data))),
                CacheRead::Damaged(why) => {
                    let (left, right) = disk.files(dk);
                    let _ = std::fs::remove_file(left);
                    let _ = std::fs::remove_file(right);
                    damaged = Some(why);
                }
                CacheRead::Missing => {}
            }
        }

        let data = self.decoder.decode(path).map(Arc::new);

        if let (Some(disk), Some(dk)) = (&self.disk, &disk_key) {
            if let Some(d) = &data {
                disk.write(dk, d);
            }
            if let Some(why) = damaged {
                let (left, _) = disk.files(dk);
                queue_damaged_check(&path.to_string_lossy(), &left.to_string_lossy(), why, data.clone());
            }
        }
        self.finish_load(key, data)
    }

    /// The sample when something already holds it loaded: never reads the file.
    pub fn find_loaded(&self, path: &Path) -> Option<Arc<SampleData>> {
        let key = path.to_string_lossy();
        cache().lock().unwrap().entries.get(key.as_ref()).and_then(Weak::upgrade)
    }

    /// The file changed on disk: the next `load` reads it again.
    pub fn forget(&self, path: &Path) {
        Self::forget_shared(path);
    }

    pub fn forget_shared(path: &Path) {
        cache().lock().unwrap().entries.remove(&path.to_string_lossy().to_string());
    }

    /// The sample time-stretched without changing pitch, cached by (path, ratio, method, ...).
    pub fn load_stretched(
        &self,
        path: &Path,
        ratio: f64,
        method: StretchMethod,
        semitones: f64,
        map: &StretchMap,
        options: &StretchOptions,
    ) -> Option<Arc<SampleData>> {
        let base = self.load(path)?;
        let key = format!(
            "{}|{ratio}|{}|{semitones}|{}|{:?}",
            path.display(),
            method as i32,
            time_stretch::stretch_options_key(options, method),
            map
        );
        if let Some(v) = cache().lock().unwrap().stretched.get(&key) {
            return Some(v.clone());
        }
        let out = if map.is_empty() {
            time_stretch::time_stretch(&base, ratio, method, semitones, options)
        } else {
            time_stretch::time_stretch_mapped(&base, map, method, semitones, options)
        }?;
        let arc = Arc::new(out);
        cache().lock().unwrap().stretched.insert(key, arc.clone());
        Some(arc)
    }

    /// A channel's precomputed span stretched by `ratio`, cached by (path, variant, ratio, ...).
    pub fn load_stretched_span(
        &self,
        path: &Path,
        variant_key: &str,
        span: &SampleData,
        ratio: f64,
        method: StretchMethod,
        semitones: f64,
        options: &StretchOptions,
    ) -> Option<Arc<SampleData>> {
        let key = format!(
            "{}|{variant_key}|{ratio}|{}|{semitones}|{}",
            path.display(),
            method as i32,
            time_stretch::stretch_options_key(options, method)
        );
        if let Some(v) = cache().lock().unwrap().stretched.get(&key) {
            return Some(v.clone());
        }
        let out = time_stretch::time_stretch_span(span, ratio, method, semitones, options)?;
        let arc = Arc::new(out);
        cache().lock().unwrap().stretched.insert(key, arc.clone());
        Some(arc)
    }

    /// The decoded copies (`*.pcm`) above `limit_bytes`: the least recently modified are deleted down to 3/4 of it.
    /// Returns the bytes left.
    pub fn prune_pcm_cache(folder: &Path, limit_bytes: i64) -> i64 {
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total: u64 = 0;
        if let Ok(dir) = std::fs::read_dir(folder) {
            for entry in dir.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "pcm").unwrap_or(false) {
                    if let Ok(meta) = entry.metadata() {
                        total += meta.len();
                        files.push((path, meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
                    }
                }
            }
        }
        let limit = limit_bytes.max(0) as u64;
        if total <= limit {
            return total as i64;
        }
        let target = limit / 4 * 3;
        files.sort_by_key(|(_, _, time)| *time); // oldest first
        for (path, size, _) in files {
            if total <= target {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
        total as i64
    }

    /// Samples in RAM and stretched copies kept now (the C++ also reports memory-mapped ones; the Rust cache keeps
    /// them in RAM, so the mapped counts are 0).
    pub fn memory_use() -> MemoryUse {
        let guard = cache().lock().unwrap();
        let mut m = MemoryUse::default();
        let mut seen: HashSet<*const SampleData> = HashSet::new();
        for weak in guard.entries.values() {
            if let Some(d) = weak.upgrade() {
                if seen.insert(Arc::as_ptr(&d)) {
                    m.samples += 1;
                    m.sample_bytes += ((d.left.len() + d.right.len()) * 4) as i64;
                }
            }
        }
        for d in guard.stretched.values() {
            m.stretched += 1;
            m.stretched_bytes += ((d.left.len() + d.right.len()) * 4) as i64;
        }
        m
    }

    /// The bytes of the mapped stretched copies resident and locked right now: the Rust cache does not map them.
    pub fn locked_stretched_bytes() -> i64 {
        -1
    }

    /// The file's first `seconds` mixed to mono, read straight from the file: nothing is cached or kept.
    pub fn read_mono(&self, path: &Path, seconds: f64) -> Option<(Vec<f32>, f64)> {
        let d = self.decoder.decode(path)?;
        let n = frames_for(&d, seconds);
        let mono = if d.right.is_empty() {
            d.left[..n].to_vec()
        } else {
            (0..n).map(|i| 0.5 * (d.left[i] + d.right[i])).collect()
        };
        Some((mono, d.sample_rate))
    }

    /// `read_mono` into a `SampleData` (mono, its rate, the WAV's ACID beats) and the whole file's length in seconds.
    pub fn read_for_analysis(&self, path: &Path, seconds: f64) -> Option<(SampleData, f64)> {
        let d = self.decoder.decode(path)?;
        let n = frames_for(&d, seconds);
        let total_seconds = if d.sample_rate > 0.0 { d.left.len() as f64 / d.sample_rate } else { 0.0 };
        let mono = if d.right.is_empty() {
            d.left[..n].to_vec()
        } else {
            (0..n).map(|i| 0.5 * (d.left[i] + d.right[i])).collect()
        };
        let out = SampleData { sample_rate: d.sample_rate, left: mono, acid_beats: d.acid_beats, ..SampleData::default() };
        Some((out, total_seconds))
    }
}

fn frames_for(d: &SampleData, seconds: f64) -> usize {
    if seconds <= 0.0 {
        return d.left.len();
    }
    ((seconds * d.sample_rate) as usize).min(d.left.len())
}

fn samples_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn bytes_samples(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

// --- the disk cache of long samples ----------------------------------------------------------------------------------

/// What reading a cache entry found.
#[derive(Clone)]
pub enum CacheRead {
    Missing,
    Damaged(Verdict),
    Ok(SampleData),
}

/// The decoded copies of samples longer than `stream_above_seconds` (`*.L.pcm` / `*.R.pcm`, checked with
/// `CacheCheck`). The entry is keyed by path, file size, modification time and decoder, so a changed source
/// is decoded again.
#[derive(Clone, Debug)]
pub struct DiskCache {
    pub folder: PathBuf,
    pub stream_above_seconds: f64,
}

impl DiskCache {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, stream_above_seconds: STREAM_ABOVE_SECONDS }
    }

    pub fn key(&self, path: &Path, decoder_id: &str) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis() as i64;
        let text = format!("{}|{}|{}|{}", path.display(), meta.len(), modified, decoder_id);
        Some(format!("{:016x}", crate::xxh3::hash(text.as_bytes())))
    }

    pub fn files(&self, key: &str) -> (PathBuf, PathBuf) {
        (self.folder.join(format!("{key}.L.pcm")), self.folder.join(format!("{key}.R.pcm")))
    }

    /// Reads and checks the entry: the header's rate and length, the size and the hash of both channels.
    pub fn read(&self, key: &str) -> CacheRead {
        let (left_file, right_file) = self.files(key);
        let left = match std::fs::read(&left_file) {
            Ok(b) => b,
            Err(_) => return CacheRead::Missing,
        };
        if left.len() < cache_check::pcm::HEADER_BYTES {
            return CacheRead::Damaged(Verdict::Truncated);
        }
        let rate = f64::from_le_bytes(left[8..16].try_into().unwrap());
        let frames = i64::from_le_bytes(left[16..24].try_into().unwrap());
        let v = cache_check::pcm::verify(&left, rate, frames, true);
        if v != Verdict::Ok {
            return CacheRead::Damaged(v);
        }
        let mut data = SampleData {
            sample_rate: rate,
            left: bytes_samples(&left[cache_check::pcm::HEADER_BYTES..]),
            ..SampleData::default()
        };
        if let Ok(right) = std::fs::read(&right_file) {
            let v = cache_check::pcm::verify(&right, rate, frames, true);
            if v != Verdict::Ok {
                return CacheRead::Damaged(v);
            }
            data.right = bytes_samples(&right[cache_check::pcm::HEADER_BYTES..]);
        }
        CacheRead::Ok(data)
    }

    /// Writes the entry when the sample is long enough (the C++ streams above `streamAboveSeconds`).
    pub fn write(&self, key: &str, data: &SampleData) -> bool {
        if data.sample_rate <= 0.0 || data.left.len() as f64 <= self.stream_above_seconds * data.sample_rate {
            return false;
        }
        if std::fs::create_dir_all(&self.folder).is_err() {
            return false;
        }
        let (left_file, right_file) = self.files(key);
        write_channel(&left_file, data.sample_rate, &data.left)
            && (data.right.is_empty() || write_channel(&right_file, data.sample_rate, &data.right))
    }
}

fn write_channel(path: &Path, rate: f64, samples: &[f32]) -> bool {
    let mut header = [0u8; cache_check::pcm::HEADER_BYTES];
    cache_check::pcm::make_header_start(&mut header, rate, samples.len() as i64);
    let mut h = cache_check::Hasher::new();
    h.add(&header[..cache_check::pcm::HASH_OFFSET]);
    h.add(&samples_bytes(samples));
    header[cache_check::pcm::HASH_OFFSET..].copy_from_slice(&h.value().to_le_bytes());
    let mut bytes = header.to_vec();
    bytes.extend(samples_bytes(samples));
    // written beside it and renamed: a failed write never replaces the good file
    let tmp = path.with_extension("pcm.tmp");
    if std::fs::write(&tmp, &bytes).is_err() {
        return false;
    }
    std::fs::rename(&tmp, path).is_ok()
}

// --- mapped playback (the C++'s memory-mapped sample variant) -------------------------------------------------------

enum MappedStorage {
    Mapped(Arc<crate::mapped_file::MappedFile>),
    Memory(Vec<f32>),
}

/// One channel of a disk-cache `*.pcm` file played straight from its mapping: the samples are read
/// from the OS page cache, never copied into a `Vec` at load (the C++ `SampleData::Mapped` variant).
/// The file is verified (its `CacheCheck` hash) before it is exposed; a mapping whose payload is
/// not float-aligned falls back to an owned copy.
pub struct MappedSample {
    storage: MappedStorage,
    sample_rate: f64,
    frames: usize,
}

/// Reads one sample per 1024 frames of `[from, to)`, so the OS brings the range in from disk now
/// (off the audio thread). Returns the sum read (the C++ keeps it from being optimised away).
pub fn touch(data: &[f32], from: usize, to: usize) -> f32 {
    let to = to.min(data.len());
    let mut sum = 0.0;
    let mut i = from.min(to);
    while i < to {
        sum += data[i];
        i += 1024;
    }
    sum
}

/// Seconds clamped to `[0, frames]` the way the C++ does before touching: `jlimit` then truncate.
fn seconds_to_frames(seconds: f64, frames: usize) -> usize {
    seconds.clamp(0.0, frames as f64) as usize
}

impl MappedSample {
    pub fn open(path: &Path) -> Option<Arc<Self>> {
        let file = Arc::new(crate::mapped_file::MappedFile::open(path).ok()?);
        let bytes = file.as_slice();
        if bytes.len() < cache_check::pcm::HEADER_BYTES {
            return None;
        }
        let rate = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let frames = i64::from_le_bytes(bytes[16..24].try_into().ok()?);
        if frames < 0 || cache_check::pcm::verify(bytes, rate, frames, true) != Verdict::Ok {
            return None;
        }
        let frames = frames as usize;
        let heap = bytes.len() < cache_check::pcm::HEADER_BYTES + frames * 4;
        let payload_at = bytes.as_ptr().wrapping_add(cache_check::pcm::HEADER_BYTES);
        let storage = if !heap && (payload_at as usize) % std::mem::align_of::<f32>() == 0 {
            MappedStorage::Mapped(file)
        } else {
            MappedStorage::Memory(bytes_samples(&bytes[cache_check::pcm::HEADER_BYTES..]))
        };
        let sample = Arc::new(Self { storage, sample_rate: rate, frames });
        // the first seconds already in memory: the clip start doesn't wait for the disk
        sample.prefetch(0.0, 3.0);
        Some(sample)
    }

    /// Reads ahead the part between two positions (seconds in the sample): the C++
    /// `prefetchSample`. Does nothing when the samples are not mapped.
    pub fn prefetch(&self, from_seconds: f64, to_seconds: f64) {
        if !self.is_mapped() {
            return;
        }
        let from = seconds_to_frames(from_seconds, self.frames);
        let to = seconds_to_frames(to_seconds, self.frames);
        let _ = touch(self.data(), from, to);
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
    pub fn is_mapped(&self) -> bool {
        matches!(self.storage, MappedStorage::Mapped(_))
    }
    /// The channel's samples in place (in the mapping, or the owned fallback).
    pub fn data(&self) -> &[f32] {
        match &self.storage {
            MappedStorage::Memory(v) => v,
            MappedStorage::Mapped(f) => {
                // SAFETY: `open` checked the payload range and its 4-byte alignment before choosing
                // this variant; the mapping outlives `self` and is read-only.
                unsafe { std::slice::from_raw_parts(f.as_slice().as_ptr().add(cache_check::pcm::HEADER_BYTES) as *const f32, self.frames) }
            }
        }
    }
    /// `out` (and `out_r` when given) filled from `start`, zero past the end; mono repeats to the right.
    pub fn read_range(&self, start: usize, out: &mut [f32], out_r: Option<&mut [f32]>) {
        let data = self.data();
        for (i, o) in out.iter_mut().enumerate() {
            *o = data.get(start + i).copied().unwrap_or(0.0);
        }
        if let Some(r) = out_r {
            for i in 0..r.len() {
                r[i] = out[i];
            }
        }
    }
}

/// Where playback reads a sample from: decoded in RAM, or mapped from the disk cache.
pub enum PlaybackSource {
    Ram(Arc<SampleData>),
    Mapped { left: Arc<MappedSample>, right: Option<Arc<MappedSample>> },
}

impl PlaybackSource {
    pub fn frames(&self) -> usize {
        match self {
            PlaybackSource::Ram(d) => d.left.len(),
            PlaybackSource::Mapped { left, .. } => left.frames(),
        }
    }
    pub fn sample_rate(&self) -> f64 {
        match self {
            PlaybackSource::Ram(d) => d.sample_rate,
            PlaybackSource::Mapped { left, .. } => left.sample_rate(),
        }
    }
    pub fn is_mapped(&self) -> bool {
        matches!(self, PlaybackSource::Mapped { .. })
    }
    /// Reads ahead the part between two positions (seconds), for a mapped source; a RAM copy is
    /// already in memory and does nothing.
    pub fn prefetch(&self, from_seconds: f64, to_seconds: f64) {
        match self {
            PlaybackSource::Ram(_) => {}
            PlaybackSource::Mapped { left, right } => {
                left.prefetch(from_seconds, to_seconds);
                if let Some(right) = right {
                    right.prefetch(from_seconds, to_seconds);
                }
            }
        }
    }
    /// Frames from `start` into the outputs (zero past the end; mono repeats to the right when the
    /// source has one channel, silence when it has a right channel shorter than the left).
    pub fn read_range(&self, start: usize, left: &mut [f32], right: &mut [f32]) {
        match self {
            PlaybackSource::Ram(d) => {
                for (i, o) in left.iter_mut().enumerate() {
                    *o = d.left.get(start + i).copied().unwrap_or(0.0);
                }
                if d.right.is_empty() {
                    right.copy_from_slice(&left[..right.len().min(left.len())]);
                    for o in right.iter_mut().skip(left.len()) {
                        *o = 0.0;
                    }
                } else {
                    for (i, o) in right.iter_mut().enumerate() {
                        *o = d.right.get(start + i).copied().unwrap_or(0.0);
                    }
                }
            }
            PlaybackSource::Mapped { left: l, right: r } => {
                l.read_range(start, left, None);
                match r {
                    Some(r) => r.read_range(start, right, None),
                    None => right.copy_from_slice(&left[..right.len().min(left.len())]),
                }
            }
        }
    }
}

impl DiskCache {
    /// The mapped playback source for a cache entry (verified; `None` when no entry is there).
    pub fn load_mapped(&self, key: &str) -> Option<PlaybackSource> {
        let (left_file, right_file) = self.files(key);
        let left = MappedSample::open(&left_file)?;
        let right = if right_file.exists() { Some(MappedSample::open(&right_file)?) } else { None };
        Some(PlaybackSource::Mapped { left, right })
    }
}

impl SampleLibrary {
    /// The playback source for `path`: mapped from the disk cache when the sample is streamed there,
    /// else the decoded RAM copy (`load` writes the cache entry first, so a long sample maps on the
    /// same call that decodes it).
    pub fn load_playback(&self, path: &Path) -> Option<PlaybackSource> {
        if let Some(disk) = &self.disk {
            if let Some(key) = disk.key(path, &self.decoder_id) {
                if let Some(mapped) = disk.load_mapped(&key) {
                    return Some(mapped);
                }
            }
        }
        let ram = self.load(path)?;
        if let Some(disk) = &self.disk {
            if let Some(key) = disk.key(path, &self.decoder_id) {
                if let Some(mapped) = disk.load_mapped(&key) {
                    return Some(mapped);
                }
            }
        }
        Some(PlaybackSource::Ram(ram))
    }
}

// --- the damaged-file handler (cross-engine) -------------------------------------------------------------------------

/// What an engine does when a cached copy was damaged: reload the sample where it plays. Returns the channels that
/// were rebuilt and whether an ARA plugin keeps the audio it read itself.
pub trait SampleReloader: Send + Sync {
    fn reload_sample_everywhere(&self, path: &str) -> (i32, bool);
}

/// The app's handler (`SampleLibrary::setDamagedHandler`): the C++ swaps the fresh sample in every live engine.
pub type DamagedHandler = Box<dyn Fn(&str, &str, Verdict, Option<Arc<SampleData>>) + Send + Sync>;

fn reloaders() -> &'static Mutex<Vec<Weak<dyn SampleReloader>>> {
    static RELOADERS: OnceLock<Mutex<Vec<Weak<dyn SampleReloader>>>> = OnceLock::new();
    RELOADERS.get_or_init(|| Mutex::new(Vec::new()))
}

fn handler() -> &'static Mutex<Option<Arc<DamagedHandler>>> {
    static HANDLER: OnceLock<Mutex<Option<Arc<DamagedHandler>>>> = OnceLock::new();
    HANDLER.get_or_init(|| Mutex::new(None))
}

static INLINE_CACHE_CHECKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PENDING_CACHE_CHECKS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Keeps an engine in the cross-engine set (drop the returned guard to leave it).
pub fn register_reloader(reloader: Arc<dyn SampleReloader>) -> ReloaderGuard {
    let mut list = reloaders().lock().unwrap();
    list.retain(|w| w.strong_count() > 0 || w.ptr_eq(&Arc::downgrade(&reloader)));
    list.push(Arc::downgrade(&reloader));
    ReloaderGuard { _keep: reloader }
}

pub struct ReloaderGuard {
    _keep: Arc<dyn SampleReloader>,
}

pub fn set_damaged_handler(h: Option<DamagedHandler>) {
    *handler().lock().unwrap() = h.map(Arc::new);
}

/// The app's own handler, installed: every live engine is asked to reload the sample, and the outcome is logged.
pub fn install_cross_engine_handler() {
    set_damaged_handler(Some(Box::new(|path, file, why, fresh| {
        let mut channels = 0;
        let mut ara_kept = false;
        let list: Vec<Arc<dyn SampleReloader>> = {
            let mut reloaders = reloaders().lock().unwrap();
            reloaders.retain(|w| w.strong_count() > 0);
            reloaders.iter().filter_map(Weak::upgrade).collect()
        };
        for reloader in list {
            let (n, ara) = reloader.reload_sample_everywhere(path);
            channels += n;
            ara_kept |= ara;
        }
        let outcome = if channels > 0 {
            format!("rebuilt and reloaded ({channels} channel{})", if channels == 1 { "" } else { "s" })
        } else {
            "rebuilt (no channel plays it now)".to_string()
        };
        let outcome = if ara_kept {
            format!("{outcome}; an ARA plugin keeps the audio it read itself and can't be swapped")
        } else {
            outcome
        };
        let _ = fresh;
        cache_check::report_damaged(file, why, &outcome);
    })));
}

pub fn set_inline_cache_checks(check_inline: bool) {
    INLINE_CACHE_CHECKS.store(check_inline, std::sync::atomic::Ordering::Relaxed);
}

pub fn inline_cache_checks() -> bool {
    INLINE_CACHE_CHECKS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Queues the check of a cache file found damaged after an open (the background checker's job in the C++).
pub fn queue_damaged_check(path: &str, file: &str, why: Verdict, fresh: Option<Arc<SampleData>>) {
    PENDING_CACHE_CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let handler = handler().lock().unwrap().clone();
    if let Some(handler) = handler {
        handler(path, file, why, fresh);
    }
    PENDING_CACHE_CHECKS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
}

/// Waits (at most `timeout_ms`) for the background checks; true when none is left.
pub fn wait_for_cache_checks(timeout_ms: u64) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while PENDING_CACHE_CHECKS.load(std::sync::atomic::Ordering::Relaxed) > 0 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    PENDING_CACHE_CHECKS.load(std::sync::atomic::Ordering::Relaxed) == 0
}


// --- a basic WAV reader (the tests' decoder) ------------------------------------------------------------------------

/// Reads PCM (16 / 24 / 32-bit) and float (32 / 64-bit) WAV, the first two channels.
#[derive(Default)]
pub struct WavDecoder;

impl SampleDecoder for WavDecoder {
    fn decode(&self, path: &Path) -> Option<SampleData> {
        let bytes = std::fs::read(path).ok()?;
        decode_wav(&bytes)
    }
}

pub fn decode_wav(bytes: &[u8]) -> Option<SampleData> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut format = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        // a streamed WAV (ffmpeg to a pipe) declares an unknown data size: clamp to what arrived
        let size = if id == b"data" { size.min(bytes.len().saturating_sub(body)) } else { size };
        if body + size > bytes.len() {
            return None;
        }
        if id == b"fmt " && size >= 16 {
            let mut tag = u16::from_le_bytes(bytes[body..body + 2].try_into().ok()?);
            let channels = u16::from_le_bytes(bytes[body + 2..body + 4].try_into().ok()?) as usize;
            let rate = u32::from_le_bytes(bytes[body + 4..body + 8].try_into().ok()?) as f64;
            let bits = u16::from_le_bytes(bytes[body + 14..body + 16].try_into().ok()?) as usize;
            if tag == 0xFFFE && size >= 40 {
                tag = u16::from_le_bytes(bytes[body + 24..body + 26].try_into().ok()?);
            }
            format = Some((tag, channels, rate, bits));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = format?;
            let sample_bytes = bits / 8;
            if channels == 0 || sample_bytes == 0 {
                return None;
            }
            let frames = size / (channels * sample_bytes);
            let mut left = Vec::with_capacity(frames);
            let mut right = Vec::with_capacity(if channels > 1 { frames } else { 0 });
            for f in 0..frames {
                for c in 0..channels.min(2) {
                    let p = body + (f * channels + c) * sample_bytes;
                    let v = match (tag, bits) {
                        (1, 16) => i16::from_le_bytes(bytes[p..p + 2].try_into().ok()?) as f32 / 32768.0,
                        (1, 24) => {
                            // little-endian 24-bit, sign-extended
                            let raw = i32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], 0]);
                            ((raw << 8) >> 8) as f32 / 8388608.0
                        }
                        (1, 32) => i32::from_le_bytes(bytes[p..p + 4].try_into().ok()?) as f32 / 2147483648.0,
                        (3, 32) => f32::from_le_bytes(bytes[p..p + 4].try_into().ok()?),
                        (3, 64) => f64::from_le_bytes(bytes[p..p + 8].try_into().ok()?) as f32,
                        _ => return None,
                    };
                    if c == 0 {
                        left.push(v);
                    } else {
                        right.push(v);
                    }
                }
            }
            let mut data = SampleData { sample_rate: rate, left, right, ..SampleData::default() };
            apply_wav_extras(&mut data, bytes);
            return Some(data);
        }
        at = body + size + (size & 1);
    }
    None
}

// --- the other formats, from the codec crates --------------------------------------------------------

/// The system's AAC decoder (`SampleLibrary::createReader`'s M4A/AAC reader in the C++: macOS Core
/// Audio, Windows Media Foundation, Linux ffmpeg). Injected so the engine does not hard-code one.
pub trait SystemAudioDecoder: Send + Sync {
    fn name(&self) -> &str;
    fn decode_system(&self, bytes: &[u8], extension: &str) -> Option<SampleData>;
}

/// M4A/AAC through the system ffmpeg (already the documented Linux decoder for these): the bytes go
/// to ffmpeg's stdin and its WAV on stdout is decoded here. `None` when ffmpeg is absent or refuses
/// the bytes (a junk file is `None`, never a guess). Binary: `$LYNX_FFMPEG`, else `ffmpeg` on PATH.
#[derive(Clone, Debug, Default)]
pub struct FfmpegSystemDecoder {
    pub program: Option<std::path::PathBuf>,
}

impl FfmpegSystemDecoder {
    pub fn new() -> Self {
        Self::default()
    }
    fn program(&self) -> std::path::PathBuf {
        self.program
            .clone()
            .or_else(|| std::env::var_os("LYNX_FFMPEG").map(std::path::PathBuf::from))
            .unwrap_or_else(|| std::path::PathBuf::from("ffmpeg"))
    }
}

impl SystemAudioDecoder for FfmpegSystemDecoder {
    fn name(&self) -> &str {
        "ffmpeg (system)"
    }
    fn decode_system(&self, bytes: &[u8], _extension: &str) -> Option<SampleData> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new(self.program())
            .args(["-v", "error", "-i", "pipe:0", "-f", "wav", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let input = bytes.to_vec();
        let mut stdin = child.stdin.take().expect("stdin was piped");
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
        let out = child.wait_with_output().ok()?;
        let _ = writer.join();
        if !out.status.success() || out.stdout.is_empty() {
            return None;
        }
        decode_wav(&out.stdout)
    }
}

/// Dispatches by extension to the decoders that exist in the workspace: WAV (and FL's Ogg-in-WAV),
/// AIFF / AIFC, MP3, Ogg Vorbis, WavPack, FLAC, NCW (via `lynx-formats-d`) and M4A/AAC (via the
/// system decoder, [`FfmpegSystemDecoder`] by default). `.speech` has no decoder in the tree.
#[derive(Default)]
pub struct MultiDecoder;

impl SampleDecoder for MultiDecoder {
    fn decode(&self, path: &Path) -> Option<SampleData> {
        let bytes = std::fs::read(path).ok()?;
        decode_by_extension(path, &bytes)
    }
}

impl MultiDecoder {
    /// Decodes from a read-only memory mapping (the C++ `Mapped` path) instead of reading the file into RAM.
    pub fn decode_mapped(&self, path: &Path) -> Option<SampleData> {
        let mapped = crate::mapped_file::MappedFile::open(path).ok()?;
        decode_by_extension(path, mapped.as_slice())
    }
}

pub fn decode_by_extension(path: &Path, bytes: &[u8]) -> Option<SampleData> {
    decode_by_extension_with_system(path, bytes, None)
}

/// [`decode_by_extension`] with the system M4A/AAC decoder to use (`None` = the default ffmpeg one,
/// so a junk `.m4a` still decodes to `None` when no system decoder can read it).
pub fn decode_by_extension_with_system(path: &Path, bytes: &[u8], system: Option<&dyn SystemAudioDecoder>) -> Option<SampleData> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // NCW by content, whatever the name (the C++ asks each registered format in turn)
    if lynx_formats_d::ncw::is_ncw(bytes) {
        let d = lynx_formats_d::ncw_format::decode(bytes)?;
        return from_channels(d.channels, d.sample_rate);
    }
    match ext.as_str() {
        "wav" => {
            // FL stores many factory samples as WAV whose data is an Ogg Vorbis stream
            if lynx_codecs_b::is_ogg_wav(bytes) {
                let d = lynx_codecs_b::decode(bytes)?;
                return from_channels(d.data, d.sample_rate as f64);
            }
            decode_wav(bytes)
        }
        "aif" | "aiff" => decode_aiff(bytes),
        "mp3" => {
            let d = lynx_codecs::mp3decoder::decode(bytes, lynx_codecs::mp3decoder::Timing::FlStudio)?;
            let right = if d.info.channels > 1 { d.right } else { Vec::new() };
            Some(SampleData { sample_rate: d.info.sample_rate as f64, left: d.left, right, ..SampleData::default() })
        }
        "ogg" => {
            let d = lynx_codecs_b::decode(bytes)?;
            from_channels(d.data, d.sample_rate as f64)
        }
        "wv" => {
            let d = lynx_codecs_c::decode_wavpack(bytes)?;
            from_channels(d.channels, d.sample_rate)
        }
        "flac" => {
            let d = lynx_codecs::flac::decode_f32(bytes)?;
            from_channels(d.data, d.sample_rate as f64)
        }
        "ncw" => {
            let d = lynx_formats_d::ncw_format::decode(bytes)?;
            from_channels(d.channels, d.sample_rate)
        }
        "m4a" | "aac" => match system {
            Some(decoder) => decoder.decode_system(bytes, &ext),
            None => FfmpegSystemDecoder::new().decode_system(bytes, &ext),
        },
        _ => None,
    }
}

fn from_channels(channels: Vec<Vec<f32>>, sample_rate: f64) -> Option<SampleData> {
    let mut it = channels.into_iter();
    let left = it.next()?;
    let right = it.next().unwrap_or_default();
    if left.is_empty() {
        return None;
    }
    Some(SampleData { sample_rate, left, right, ..SampleData::default() })
}

/// The WAV extras the C++ `readWavExtras` puts on a decoded sample, as far as this `SampleData`
/// carries them: the `smpl` loop (the C++ takes it from the reader's metadata, first loop, end
/// inclusive; validated against the frames) and the ACID beat count. The cue / slice markers have
/// no field on this `SampleData` view. The beats are stored as read, as `lynx-formats-d`'s port
/// does: the "Read sample tempo information" gate (`flsettings::sampleTempoBeats`, in
/// `lynx-ui-g`, not a dependency here) is not applied.
fn apply_wav_extras(data: &mut SampleData, bytes: &[u8]) {
    let frames = data.frames();
    if frames <= 0 {
        return;
    }
    if let Some((start, end)) = lynx_formats_d::wav::decode_smpl_loop(bytes, frames) {
        data.loop_start = start;
        data.loop_end = end;
    }
    data.acid_beats = lynx_formats_d::sample_io::read_wav_extras(bytes, frames).acid_beats;
}

/// Reads AIFF / AIFC (big-endian PCM 8/16/24/32, or AIFC float 32/64), the first two channels.
pub fn decode_aiff(bytes: &[u8]) -> Option<SampleData> {
    if bytes.len() < 12 || &bytes[0..4] != b"FORM" || (&bytes[8..12] != b"AIFF" && &bytes[8..12] != b"AIFC") {
        return None;
    }
    let be32 = |b: &[u8]| u32::from_be_bytes(b[..4].try_into().unwrap());
    let mut at = 12;
    let mut comm: Option<(usize, u32, usize, f64, [u8; 4])> = None;
    let mut ssnd: Option<(usize, usize)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = be32(&bytes[at + 4..]) as usize;
        let body = at + 8;
        if body + size > bytes.len() {
            return None;
        }
        if id == b"COMM" && size >= 18 {
            let channels = u16::from_be_bytes(bytes[body..body + 2].try_into().unwrap()) as usize;
            let frames = be32(&bytes[body + 2..]);
            let bits = u16::from_be_bytes(bytes[body + 6..body + 8].try_into().unwrap()) as usize;
            let rate = read_extended(&bytes[body + 8..body + 18]);
            let mut compression = *b"NONE";
            if size >= 22 {
                compression.copy_from_slice(&bytes[body + 18..body + 22]);
            }
            comm = Some((channels, frames, bits, rate, compression));
        } else if id == b"SSND" && size >= 8 {
            let offset = be32(&bytes[body..]) as usize;
            ssnd = Some((body + 8 + offset, size - 8 - offset.min(size - 8)));
        }
        at = body + size + (size & 1);
    }
    let (channels, frames, bits, rate, compression) = comm?;
    let (data_at, data_len) = ssnd?;
    if channels == 0 {
        return None;
    }
    let float = compression == *b"fl32" || compression == *b"FL32" || compression == *b"fl64" || compression == *b"FL64";
    let sample_bytes = bits / 8;
    if sample_bytes == 0 {
        return None;
    }
    let frames = (frames as usize).min(data_len / (channels * sample_bytes));
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(if channels > 1 { frames } else { 0 });
    for f in 0..frames {
        for c in 0..channels.min(2) {
            let p = data_at + (f * channels + c) * sample_bytes;
            let raw = &bytes[p..p + sample_bytes];
            let v = if float && bits == 32 {
                f32::from_be_bytes(raw.try_into().ok()?)
            } else if float && bits == 64 {
                f64::from_be_bytes(raw.try_into().ok()?) as f32
            } else {
                match bits {
                    8 => (raw[0] as i8) as f32 / 128.0,
                    16 => i16::from_be_bytes(raw.try_into().ok()?) as f32 / 32768.0,
                    24 => {
                        let sign = if raw[0] & 0x80 != 0 { 0xff } else { 0 };
                        i32::from_be_bytes([sign, raw[0], raw[1], raw[2]]) as f32 / 8388608.0
                    }
                    32 => i32::from_be_bytes(raw.try_into().ok()?) as f32 / 2147483648.0,
                    _ => return None,
                }
            };
            if c == 0 {
                left.push(v);
            } else {
                right.push(v);
            }
        }
    }
    Some(SampleData { sample_rate: rate, left, right, ..SampleData::default() })
}

/// An 80-bit extended float (the AIFF rate).
fn read_extended(b: &[u8]) -> f64 {
    let sign = b[0] & 0x80 != 0;
    let exp = (((b[0] & 0x7f) as i32) << 8) | b[1] as i32;
    if exp == 0 {
        return 0.0;
    }
    let mant = b[2..10].iter().fold(0u64, |m, &x| (m << 8) | x as u64);
    let v = mant as f64 * 2f64.powi(exp - 16383 - 63);
    if sign { -v } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_logger::{LogSink, WavFileWriter};

    fn unique_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lynx-engine-e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_wav(path: &Path, left: &[f32], right: &[f32]) {
        let mut w = WavFileWriter::create(path, 48000.0).unwrap();
        assert!(w.write(left, right));
        w.finish();
    }

    fn library() -> SampleLibrary {
        SampleLibrary::new(Box::new(WavDecoder))
    }

    #[test]
    fn sample_library_loads_once_shares_content_and_forgets() {
        let dir = unique_dir("samplelib");
        let a = dir.join("a.wav");
        let b = dir.join("b.wav");
        let c = dir.join("c.wav");
        let wave: Vec<f32> = (0..300).map(|i| (i as f32 * 0.03).sin() * 0.5).collect();
        let other: Vec<f32> = (0..300).map(|i| (i as f32 * 0.11).sin() * 0.5).collect();
        write_wav(&a, &wave, &wave);
        write_wav(&b, &wave, &wave); // a copy in another file
        write_wav(&c, &other, &other);

        let lib = library();
        assert!(lib.find_loaded(&a).is_none());
        let first = lib.load(&a).unwrap();
        assert!(Arc::ptr_eq(&first, &lib.load(&a).unwrap())); // decoded once
        assert!(Arc::ptr_eq(&first, &lib.find_loaded(&a).unwrap()));
        // the same audio in another file shares the first one's data
        assert!(Arc::ptr_eq(&first, &lib.load(&b).unwrap()));
        // another waveform does not
        assert!(!Arc::ptr_eq(&first, &lib.load(&c).unwrap()));

        lib.forget(&a);
        assert!(lib.find_loaded(&a).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sample_library_stretches_and_caches_by_key() {
        let dir = unique_dir("samplelib-stretch");
        let p = dir.join("loop.wav");
        let wave: Vec<f32> = (0..2400).map(|i| (i as f32 * 0.02).sin() * 0.5).collect();
        write_wav(&p, &wave, &wave);
        let lib = library();
        let opts = StretchOptions::default();
        let a = lib.load_stretched(&p, 2.0, StretchMethod::General, 0.0, &StretchMap::new(), &opts).unwrap();
        assert!(Arc::ptr_eq(&a, &lib.load_stretched(&p, 2.0, StretchMethod::General, 0.0, &StretchMap::new(), &opts).unwrap()));
        let b = lib.load_stretched(&p, 0.5, StretchMethod::General, 0.0, &StretchMap::new(), &opts).unwrap();
        assert!(!Arc::ptr_eq(&a, &b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sample_library_prunes_the_pcm_cache_down_to_three_quarters() {
        let dir = unique_dir("samplelib-prune");
        // six files of 10 bytes, with increasing times
        for i in 0..6 {
            let p = dir.join(format!("{i}.pcm"));
            std::fs::write(&p, vec![0u8; 10]).unwrap();
            let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i);
            set_modified(&p, t);
        }
        std::fs::write(dir.join("keep.txt"), vec![0u8; 100]).unwrap();
        // limit 40: prune to 30 -> the three oldest go
        let left = SampleLibrary::prune_pcm_cache(&dir, 40);
        assert_eq!(left, 30);
        assert!(!dir.join("0.pcm").exists() && !dir.join("1.pcm").exists() && !dir.join("2.pcm").exists());
        assert!(dir.join("3.pcm").exists() && dir.join("5.pcm").exists());
        assert!(dir.join("keep.txt").exists());
        // under the limit: nothing goes
        assert_eq!(SampleLibrary::prune_pcm_cache(&dir, 1000), 30);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn wav_with_extras(loop_start: u32, loop_end_inclusive: u32, beats: u32) -> Vec<u8> {
        // 1000 frames of 16-bit mono silence, then smpl (first loop) and acid chunks
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&0u32.to_le_bytes()); // size patched below
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&48000u32.to_le_bytes());
        w.extend_from_slice(&96000u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&2000u32.to_le_bytes());
        w.extend_from_slice(&vec![0u8; 2000]);
        let mut smpl = vec![0u8; 60];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes()); // one loop
        smpl[44..48].copy_from_slice(&loop_start.to_le_bytes());
        smpl[48..52].copy_from_slice(&loop_end_inclusive.to_le_bytes());
        w.extend_from_slice(b"smpl");
        w.extend_from_slice(&60u32.to_le_bytes());
        w.extend_from_slice(&smpl);
        let mut acid = vec![0u8; 24];
        acid[12..16].copy_from_slice(&beats.to_le_bytes());
        w.extend_from_slice(b"acid");
        w.extend_from_slice(&24u32.to_le_bytes());
        w.extend_from_slice(&acid);
        let riff_size = (w.len() - 8) as u32;
        w[4..8].copy_from_slice(&riff_size.to_le_bytes());
        w
    }

    #[test]
    fn decode_wav_carries_the_smpl_loop_and_acid_beats() {
        // readWavExtras + the decode loop metadata (SampleLibrary.cpp): the first smpl loop with
        // its end frame inclusive, and the ACID beat count
        let d = decode_wav(&wav_with_extras(100, 499, 8)).expect("wav");
        assert_eq!(d.left.len(), 1000);
        assert_eq!((d.loop_start, d.loop_end), (100, 500));
        assert_eq!(d.acid_beats, 8.0);
        // a loop running past the frames is no loop (end+1 > frames), as the C++ validation
        let d = decode_wav(&wav_with_extras(100, 1000, 8)).expect("wav");
        assert_eq!((d.loop_start, d.loop_end), (0, 0));
        assert_eq!(d.acid_beats, 8.0);
        // no extras chunks: the defaults stand
        let plain = decode_wav(&wav_with_extras(0, 0, 0)).expect("wav");
        assert_eq!(plain.acid_beats, 0.0);
    }

    fn set_modified(path: &Path, time: SystemTime) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(time).unwrap();
    }

    #[test]
    fn sample_library_reads_mono_and_the_file_types() {
        let dir = unique_dir("samplelib-read");
        let p = dir.join("read.wav");
        let left = vec![1.0f32; 100];
        let right = vec![-1.0f32; 100];
        write_wav(&p, &left, &right);
        let lib = library();
        let (mono, rate) = lib.read_mono(&p, 0.0).unwrap();
        assert_eq!(rate, 48000.0);
        assert_eq!(mono.len(), 100);
        assert!(mono.iter().all(|v| v.abs() < 1e-6)); // (1 + -1) / 2
        let (part, total) = lib.read_for_analysis(&p, 50.0 / 48000.0).unwrap();
        assert_eq!(part.left.len(), 50);
        assert!((total - 100.0 / 48000.0).abs() < 1e-9);
        assert!(SampleLibrary::is_sample_file(Path::new("x.WAV")));
        assert!(!SampleLibrary::is_sample_file(Path::new("x.mid")));
        assert!(SampleLibrary::wildcard().contains("*.wav"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        if body.len() & 1 == 1 {
            out.push(0);
        }
    }

    #[test]
    fn sample_library_decodes_aiff_and_dispatches_by_extension() {
        // a 44.1 kHz mono AIFF, 4 frames of 16-bit PCM
        let mut form = Vec::new();
        let mut comm = Vec::new();
        comm.extend_from_slice(&1u16.to_be_bytes()); // channels
        comm.extend_from_slice(&4u32.to_be_bytes()); // frames
        comm.extend_from_slice(&16u16.to_be_bytes()); // bits
        comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]); // 44100
        chunk(&mut form, b"COMM", &comm);
        let mut ssnd = Vec::new();
        ssnd.extend_from_slice(&0u32.to_be_bytes()); // offset
        ssnd.extend_from_slice(&0u32.to_be_bytes()); // block size
        for v in [0i16, 16384, -16384, 32767] {
            ssnd.extend_from_slice(&v.to_be_bytes());
        }
        chunk(&mut form, b"SSND", &ssnd);
        let mut file = b"FORM".to_vec();
        file.extend_from_slice(&(form.len() as u32).to_be_bytes());
        file.extend_from_slice(b"AIFF");
        file.extend_from_slice(&form);

        let d = decode_by_extension(Path::new("x.aiff"), &file).unwrap();
        assert_eq!(d.sample_rate, 44100.0);
        assert!(d.right.is_empty());
        assert_eq!(d.left, vec![0.0, 0.5, -0.5, 32767.0 / 32768.0]);

        // the mapped path decodes the same file
        let dir = unique_dir("samplelib-mapped");
        let p = dir.join("m.wav");
        let left = vec![0.25f32; 64];
        write_wav(&p, &left, &left);
        let mapped = MultiDecoder.decode_mapped(&p).unwrap();
        assert_eq!(mapped.left, left);
        let _ = std::fs::remove_dir_all(&dir);

        // junk in a decoder's extension is nothing, not a wrong guess (speech has no decoder at all)
        for ext in ["ncw", "m4a", "aac", "speech"] {
            assert!(decode_by_extension(Path::new(&format!("x.{ext}")), b"junk").is_none(), "{ext}");
        }
    }

    /// A minimal NCW file: one raw 16-bit mono block (512 frames), as `lynx-formats-d`'s writer makes.
    fn ncw_raw16(samples: &[i16; 512]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&0x3E9A0C16u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes()); // base (unused: raw)
        data.extend_from_slice(&(-16i16).to_le_bytes()); // width: raw 16-bit
        data.extend_from_slice(&0u16.to_le_bytes()); // flags
        data.extend_from_slice(&0u32.to_le_bytes());
        for v in samples {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut f = Vec::new();
        f.extend_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
        f.extend_from_slice(&1u16.to_le_bytes()); // channels
        f.extend_from_slice(&16u16.to_le_bytes()); // bits
        f.extend_from_slice(&48000u32.to_le_bytes());
        f.extend_from_slice(&512u32.to_le_bytes()); // frames
        f.extend_from_slice(&120u32.to_le_bytes()); // block table
        f.extend_from_slice(&((120 + 8) as u32).to_le_bytes()); // data
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        f.resize(120, 0);
        f.extend_from_slice(&0u32.to_le_bytes()); // block 0 offset
        f.extend_from_slice(&(data.len() as u32).to_le_bytes()); // sentinel
        f.extend_from_slice(&data);
        f
    }

    #[test]
    fn sample_library_decodes_ncw_via_formats_d() {
        let mut samples = [0i16; 512];
        for (i, v) in samples.iter_mut().enumerate() {
            *v = ((i as f64 * 0.05).sin() * 20000.0) as i16;
        }
        let file = ncw_raw16(&samples);
        let d = decode_by_extension(Path::new("x.ncw"), &file).unwrap();
        assert_eq!(d.sample_rate, 48000.0);
        assert_eq!(d.left.len(), 512);
        assert_eq!(d.left[10], samples[10] as f32 / 32768.0);
        // an injected system decoder takes M4A before the default one
        struct Identity;
        impl SystemAudioDecoder for Identity {
            fn name(&self) -> &str { "test" }
            fn decode_system(&self, bytes: &[u8], _ext: &str) -> Option<SampleData> {
                let _ = bytes;
                Some(SampleData { sample_rate: 8000.0, left: vec![0.5; 4], ..SampleData::default() })
            }
        }
        let via = decode_by_extension_with_system(Path::new("x.m4a"), b"junk", Some(&Identity)).unwrap();
        assert_eq!(via.left, vec![0.5; 4]);
    }

    #[test]
    fn sample_library_decodes_m4a_through_the_system_ffmpeg_when_present() {
        // Real M4A decode needs the system decoder: make one with ffmpeg (skipped without it).
        if std::process::Command::new("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| !s.success()).unwrap_or(true) {
            return;
        }
        let dir = unique_dir("samplelib-m4a");
        let wav = dir.join("tone.wav");
        let tone: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        write_wav(&wav, &tone, &tone);
        let m4a = dir.join("tone.m4a");
        let ok = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(&wav).args(["-c:a", "aac"]).arg(&m4a).status().map(|s| s.success()).unwrap_or(false);
        assert!(ok, "ffmpeg could not make the test m4a");
        let d = MultiDecoder.decode(&m4a).expect("m4a decodes through the system decoder");
        assert!(d.sample_rate > 0.0 && !d.left.is_empty());
        assert!(d.left.iter().any(|v| v.abs() > 0.01));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mapped_playback_reads_the_disk_cache_in_place() {
        let dir = unique_dir("samplelib-playback");
        let cache_dir = dir.join("cache");
        let wav = dir.join("long.wav");
        let left: Vec<f32> = (0..200).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
        let right: Vec<f32> = (0..200).map(|i| 0.2 * (i as f32 * 0.07).cos()).collect();
        write_wav(&wav, &left, &right);
        let lib = SampleLibrary::new(Box::new(WavDecoder))
            .with_disk_cache_config(cache_dir.clone(), 0.0)
            .with_decoder_id("wav-mapped");
        let source = lib.load_playback(&wav).unwrap();
        assert!(source.is_mapped(), "a streamed sample plays from its mapping");
        assert_eq!(source.frames(), 200);
        let mut l = [0.0f32; 4];
        let mut r = [0.0f32; 4];
        source.read_range(10, &mut l, &mut r);
        // (24-bit WAV quantization: within one LSB of the written floats)
        for i in 0..4 {
            assert!((l[i] - left[10 + i]).abs() < 1e-6, "{i}");
            assert!((r[i] - right[10 + i]).abs() < 1e-6, "{i}");
        }
        // past the end: zero, not a repeat
        source.read_range(199, &mut l, &mut r);
        assert!((l[0] - left[199]).abs() < 1e-6);
        assert!(l[1..].iter().all(|v| *v == 0.0));
        // a damaged cache entry is not exposed as mapped playback
        let disk = DiskCache::new(cache_dir.clone());
        let key = disk.key(&wav, "wav-mapped").unwrap();
        let (left_file, _) = disk.files(&key);
        let mut bytes = std::fs::read(&left_file).unwrap();
        bytes[40] ^= 0x40;
        std::fs::write(&left_file, &bytes).unwrap();
        assert!(disk.load_mapped(&key).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sample_library_decodes_the_codec_crates_formats() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let decode = |p: &Path| MultiDecoder.decode(p).expect(p.to_str().unwrap());

        let mp3 = decode(&root.join("../lynx-codecs/tests/fixtures/mono96_header.mp3"));
        assert!(mp3.sample_rate > 0.0 && !mp3.left.is_empty());

        let ogg = decode(&root.join("../lynx-codecs-b/tests/data/mono.ogg"));
        assert!(ogg.sample_rate > 0.0 && !ogg.left.is_empty());

        let wv = decode(&root.join("../lynx-codecs-c/tests/fixtures/stereo16.wv"));
        assert!(wv.sample_rate > 0.0 && !wv.left.is_empty() && !wv.right.is_empty());

        let flac = decode(&root.join("../lynx-codecs/tests/fixtures/flac_mono.flac"));
        assert!(flac.sample_rate > 0.0 && !flac.left.is_empty());
    }

    struct CountingDecoder {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }
    impl SampleDecoder for CountingDecoder {
        fn decode(&self, path: &Path) -> Option<SampleData> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            WavDecoder.decode(path)
        }
    }

    struct FakeReloader {
        hits: std::sync::Arc<Mutex<Vec<String>>>,
        channels: i32,
    }
    impl SampleReloader for FakeReloader {
        fn reload_sample_everywhere(&self, path: &str) -> (i32, bool) {
            self.hits.lock().unwrap().push(path.to_string());
            (self.channels, false)
        }
    }

    #[test]
    fn sample_library_disk_cache_streams_long_samples_and_reports_damage() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = unique_dir("samplelib-disk");
        let cache_dir = dir.join("cache");
        let wav = dir.join("long.wav");
        let left: Vec<f32> = (0..200).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
        let right: Vec<f32> = (0..200).map(|i| 0.2 * (i as f32 * 0.07).cos()).collect();
        write_wav(&wav, &left, &right);

        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let lib = SampleLibrary::new(Box::new(CountingDecoder { calls: calls.clone() }))
            .with_disk_cache_config(cache_dir.clone(), 0.0)
            .with_decoder_id("wav");
        let first = lib.load(&wav).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let disk = DiskCache::new(cache_dir.clone());
        let key = disk.key(&wav, "wav").unwrap();
        let (left_file, right_file) = disk.files(&key);
        assert!(left_file.exists() && right_file.exists());

        // the in-memory entry gone: read from disk, not decoded again
        SampleLibrary::forget_shared(&wav);
        let second = lib.load(&wav).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(second.left, first.left);
        assert_eq!(second.right, first.right);

        // a flipped byte: the entry fails its check, the sample is decoded again, the engines are told
        let hits = std::sync::Arc::new(Mutex::new(Vec::new()));
        let _guard = register_reloader(std::sync::Arc::new(FakeReloader { hits: hits.clone(), channels: 2 }));
        install_cross_engine_handler();
        let mut bytes = std::fs::read(&left_file).unwrap();
        bytes[40] ^= 0x40;
        std::fs::write(&left_file, &bytes).unwrap();
        SampleLibrary::forget_shared(&wav);
        let third = lib.load(&wav).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(third.left, first.left);
        assert_eq!(*hits.lock().unwrap(), vec![wav.to_string_lossy().to_string()]);
        assert!(matches!(DiskCache::new(cache_dir.clone()).read(&key), CacheRead::Ok(d) if d.left == third.left && d.right == third.right));
        set_damaged_handler(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefetch_touches_one_sample_per_page_of_a_mapped_file() {
        let dir = unique_dir("prefetch");
        let file = dir.join("a.pcm");
        let samples: Vec<f32> = (0..5000).map(|i| i as f32).collect();
        assert!(write_channel(&file, 44100.0, &samples));
        let mapped = MappedSample::open(&file).unwrap();
        assert!(mapped.is_mapped());
        assert_eq!(mapped.frames(), 5000);
        // one sample per 1024 frames, clamped to the file
        assert_eq!(touch(&samples, 0, 5000), samples[0] + samples[1024] + samples[2048] + samples[3072] + samples[4096]);
        assert_eq!(touch(&samples, 500, 3000), samples[500] + samples[1524] + samples[2548]);
        assert_eq!(touch(&samples, 0, 999_999), touch(&samples, 0, 5000));
        assert_eq!(touch(&samples, 4000, 100), 0.0);
        // through the playback source (open already read the head in); a RAM copy has nothing to read
        let source = PlaybackSource::Mapped { left: mapped, right: None };
        source.prefetch(0.0, 0.02);
        let ram = PlaybackSource::Ram(Arc::new(SampleData { sample_rate: 44100.0, left: samples, right: Vec::new(), ..Default::default() }));
        ram.prefetch(0.0, 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
