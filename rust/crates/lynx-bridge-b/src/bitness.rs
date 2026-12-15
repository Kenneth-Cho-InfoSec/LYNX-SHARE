//! Port of `src/engine/PluginSandbox.cpp`'s 32-bit module detection and `plugin-bits.txt` cache
//! (`fileArch`, `moduleArch`, `BitsCache`, `isModule32Bit`, `knownPlugin32Bit`, `isPlugin32Bit`,
//! `refreshPluginBitness`).

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use lynx_platform::pearch::{self, Arch, HEADER_BYTES};

use crate::lifecycle::is_absolute_path;

/// `fileArch`: reads up to [`HEADER_BYTES`] from `path` and inspects its PE machine header.
pub fn file_arch(path: &Path) -> Arch {
    let Ok(mut file) = File::open(path) else {
        return Arch::Unknown;
    };
    let mut buf = [0u8; HEADER_BYTES];
    let mut total = 0;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Arch::Unknown,
        }
    }
    pearch::from_header(&buf[..total])
}

/// `moduleArch`: a DLL / single-file `.vst3` by its header; a VST3 bundle by the module it has.
///
/// A bundle carrying a 64-bit module (`x64` or `arm64`) is reported as 64-bit even when it also
/// carries a 32-bit (`x86`) one, because LYNX loads the 64-bit module itself.
pub fn module_arch(path: &str) -> Arch {
    if !is_absolute_path(path) {
        return Arch::Unknown;
    }
    let p = Path::new(path);
    if p.is_dir() {
        let Some(name) = p.file_name() else {
            return Arch::Unknown;
        };
        let contents = p.join("Contents");
        for arch in [Arch::X64, Arch::Arm64, Arch::X86] {
            let folder = pearch::vst3_folder(arch);
            if folder.is_empty() {
                continue;
            }
            let module = contents.join(folder).join(name);
            if module.is_file() {
                return file_arch(&module);
            }
        }
        return Arch::Unknown;
    }
    if p.is_file() {
        file_arch(p)
    } else {
        Arch::Unknown
    }
}

/// `hasModuleFile`: only VST and VST3 plugins have an external PE module to inspect.
pub fn has_module_file(format_name: &str) -> bool {
    format_name == "VST" || format_name == "VST3"
}

/// `moduleStamp`: the file's modification time in milliseconds since the Unix epoch, or `0`.
pub fn module_stamp(path: &str) -> i64 {
    if !is_absolute_path(path) {
        return 0;
    }
    let Ok(meta) = fs::metadata(path) else {
        return 0;
    };
    let Ok(modified) = meta.modified() else {
        return 0;
    };
    let Ok(dur) = modified.duration_since(UNIX_EPOCH) else {
        return 0;
    };
    i64::try_from(dur.as_millis()).unwrap_or(i64::MAX)
}

/// `juce::String::getLargeIntValue` (`BitsCache::loadLocked`'s stamp): skip leading whitespace, an
/// optional sign, then digits until the first non-digit; `0` when there is no digit. JUCE overflows
/// (undefined) past the i64 range; this saturates instead, symmetric for both signs.
pub fn parse_large_int(text: &str) -> i64 {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    let negative = matches!(bytes.get(at), Some(b'-'));
    if matches!(bytes.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let limit = if negative { i64::MAX as u64 + 1 } else { i64::MAX as u64 };
    let mut magnitude: u64 = 0;
    while let Some(&digit) = bytes.get(at) {
        if !digit.is_ascii_digit() {
            break;
        }
        magnitude = magnitude.saturating_mul(10).saturating_add(u64::from(digit - b'0'));
        if magnitude >= limit {
            magnitude = limit;
            break;
        }
        at += 1;
    }
    if negative {
        if magnitude == i64::MAX as u64 + 1 { i64::MIN } else { -(magnitude as i64) }
    } else {
        magnitude as i64
    }
}

/// Parses `plugin-bits.txt` (`"<0|1>\t<date ms>\t<path>"` lines).
pub fn parse_bits_cache(text: &str) -> BTreeMap<String, (i64, bool)> {
    let mut entries = BTreeMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        let Some((bits, rest)) = line.split_once('\t') else {
            continue;
        };
        let Some((stamp_str, path)) = rest.split_once('\t') else {
            continue;
        };
        if (bits == "0" || bits == "1") && !path.is_empty() {
            entries.insert(path.to_owned(), (parse_large_int(stamp_str), bits == "1"));
        }
    }
    entries
}

/// Formats `plugin-bits.txt` (`"<0|1>\t<date ms>\t<path>\n"` lines).
pub fn format_bits_cache(entries: &BTreeMap<String, (i64, bool)>) -> String {
    let mut out = String::new();
    for (path, &(stamp, is32)) in entries {
        out.push(if is32 { '1' } else { '0' });
        out.push('\t');
        out.push_str(&stamp.to_string());
        out.push('\t');
        out.push_str(path);
        out.push('\n');
    }
    out
}

/// Cache of module 32-bitness keyed by path and modification timestamp (`BitsCache`).
#[derive(Debug, Default)]
pub struct BitsCache {
    entries: BTreeMap<String, (i64, bool)>,
    loaded: bool,
    dirty: bool,
    file_path: Option<PathBuf>,
    // the C++'s `std::atomic<bool> refreshing`: one background refresh at a time, waited on by tests
    refreshing: Arc<AtomicBool>,
}

impl BitsCache {
    /// Creates an in-memory `BitsCache` with no backing file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a `BitsCache` backed by `path` (e.g. `plugin-bits.txt`).
    pub fn with_file(path: impl Into<PathBuf>) -> Self {
        Self {
            file_path: Some(path.into()),
            ..Self::default()
        }
    }

    /// Populates the cache from `text` and marks it loaded.
    pub fn load_from_str(&mut self, text: &str) {
        self.entries = parse_bits_cache(text);
        self.loaded = true;
        self.dirty = false;
    }

    /// Loads from the backing file once if not already loaded.
    pub fn load_from_file(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(path) = &self.file_path {
            if let Ok(text) = fs::read_to_string(path) {
                self.entries = parse_bits_cache(&text);
            }
        }
    }

    /// Writes the cache to the backing file if dirty.
    pub fn save_to_file(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let Some(path) = &self.file_path else {
            self.dirty = false;
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let text = format_bits_cache(&self.entries);
        fs::write(path, text)?;
        self.dirty = false;
        Ok(())
    }

    /// Returns the cached `(stamp_ms, is_32bit)` entries.
    pub fn entries(&self) -> &BTreeMap<String, (i64, bool)> {
        &self.entries
    }

    /// Returns whether the cache has unsaved changes.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Whether a refresh is running (`BitsCache::refreshing`).
    pub fn is_refreshing(&self) -> bool {
        self.refreshing.load(Ordering::Acquire)
    }

    /// Takes the one refresh slot (`refreshing.exchange(true)` in `refreshPluginBitness`): false
    /// when a refresh already runs, so the caller drops its refresh (the running one answers the
    /// same plugins).
    pub fn try_begin_refresh(&self) -> bool {
        !self.refreshing.swap(true, Ordering::AcqRel)
    }

    /// Releases the refresh slot (the background thread's last store, also on a failed launch).
    pub fn end_refresh(&self) {
        self.refreshing.store(false, Ordering::Release);
    }

    /// `waitForPluginBitness`: poll every 5 ms until `ms` (clamped at 0) runs out; true when no
    /// refresh is running. The C++ compares a wrapping millisecond counter; an `Instant` deadline
    /// is the same wait without the wrap.
    pub fn wait_for_bitness(&self, ms: i32) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms.max(0) as u64);
        while self.is_refreshing() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        !self.is_refreshing()
    }

    /// Pure-logic core of `isModule32Bit`: checks `bridge32_supported`, consults the cache by
    /// `(path, stamp)`, and invokes `probe` only on a miss or stale timestamp.
    pub fn is_module_32bit_with<F>(
        &mut self,
        file_or_identifier: &str,
        stamp: i64,
        bridge32_supported: bool,
        probe: F,
    ) -> bool
    where
        F: FnOnce(&str) -> Arch,
    {
        if !bridge32_supported {
            return false;
        }
        self.load_from_file();
        if let Some(&(cached_stamp, is32)) = self.entries.get(file_or_identifier) {
            if cached_stamp == stamp {
                return is32;
            }
        }
        let is32 = probe(file_or_identifier) == Arch::X86;
        self.entries.insert(file_or_identifier.to_owned(), (stamp, is32));
        self.dirty = true;
        is32
    }

    /// `isModule32Bit`: checks the filesystem stamp and PE header when not cached.
    pub fn is_module_32bit(&mut self, file_or_identifier: &str, bridge32_supported: bool) -> bool {
        let stamp = module_stamp(file_or_identifier);
        self.is_module_32bit_with(file_or_identifier, stamp, bridge32_supported, module_arch)
    }

    /// `knownPlugin32Bit`: returns `Some(false)` when bridging is unsupported or the format has no
    /// external module, `Some(bitness)` when cached, or `None` when not yet probed.
    pub fn known_plugin_32bit(
        &mut self,
        format_name: &str,
        file_or_identifier: &str,
        bridge32_supported: bool,
    ) -> Option<bool> {
        if !bridge32_supported || !has_module_file(format_name) {
            return Some(false);
        }
        self.load_from_file();
        self.entries.get(file_or_identifier).map(|&(_, is32)| is32)
    }

    /// `isPlugin32Bit`: `true` only for VST/VST3 plugins whose module is 32-bit x86.
    pub fn is_plugin_32bit(
        &mut self,
        format_name: &str,
        file_or_identifier: &str,
        bridge32_supported: bool,
    ) -> bool {
        has_module_file(format_name) && self.is_module_32bit(file_or_identifier, bridge32_supported)
    }

    /// `refreshPluginBitness` core: deduplicates `(format_name, file_or_identifier)` pairs, probes
    /// missing or stale entries, saves if backed by a file, and returns whether any entry changed.
    pub fn refresh_with<S, A>(
        &mut self,
        plugins: &[(&str, &str)],
        bridge32_supported: bool,
        stamp_fn: S,
        arch_fn: A,
    ) -> bool
    where
        S: FnMut(&str) -> i64,
        A: FnMut(&str) -> Arch,
    {
        if !bridge32_supported {
            return false;
        }
        // one refresh at a time, as the C++'s exchange on `refreshing` (here the refresh is
        // synchronous, so this only refuses a re-entrant call)
        if !self.try_begin_refresh() {
            return false;
        }
        let changed = self.refresh_inner(plugins, stamp_fn, arch_fn);
        self.end_refresh();
        changed
    }

    fn refresh_inner<S, A>(&mut self, plugins: &[(&str, &str)], mut stamp_fn: S, mut arch_fn: A) -> bool
    where
        S: FnMut(&str) -> i64,
        A: FnMut(&str) -> Arch,
    {
        self.load_from_file();
        let mut seen = HashSet::new();
        let mut paths = Vec::new();
        for &(format_name, path) in plugins {
            if has_module_file(format_name) && seen.insert(path) {
                paths.push(path);
            }
        }

        let mut any_changed = false;
        for path in paths {
            let stamp = stamp_fn(path);
            if let Some(&(cached_stamp, _)) = self.entries.get(path) {
                if cached_stamp == stamp {
                    continue;
                }
            }
            let is32 = arch_fn(path) == Arch::X86;
            let prev = self.entries.get(path).map(|&(_, b)| b);
            if prev != Some(is32) {
                any_changed = true;
            }
            self.entries.insert(path.to_owned(), (stamp, is32));
            self.dirty = true;
        }

        let _ = self.save_to_file();
        any_changed
    }

    /// `refreshPluginBitness` using the real filesystem stamp and PE header probe.
    pub fn refresh(&mut self, plugins: &[(&str, &str)], bridge32_supported: bool) -> bool {
        self.refresh_with(plugins, bridge32_supported, module_stamp, module_arch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "lynx-bridge-b-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // tests/Bridge176aTests.inc: "MZ", e_lfanew at 0x3c, "PE\0\0" and machine at e_lfanew + 4.
    fn pe_header(machine: u16, at: u32) -> Vec<u8> {
        let mut h = vec![0u8; at as usize + 64];
        h[0] = b'M';
        h[1] = b'Z';
        h[0x3c..0x40].copy_from_slice(&at.to_le_bytes());
        h[at as usize..at as usize + 4].copy_from_slice(b"PE\0\0");
        h[at as usize + 4] = (machine & 0xff) as u8;
        h[at as usize + 5] = (machine >> 8) as u8;
        h
    }

    #[test]
    fn file_arch_reads_pe_headers_from_disk() {
        let dir = unique_temp_dir("file-arch");
        let x86_path = dir.join("old.dll");
        let x64_path = dir.join("new.dll");
        let bad_path = dir.join("not-pe.dll");

        fs::write(&x86_path, pe_header(0x014c, 0x80)).unwrap();
        fs::write(&x64_path, pe_header(0x8664, 0x80)).unwrap();
        fs::write(&bad_path, b"\x7fELF\0\0\0\0").unwrap();

        assert_eq!(file_arch(&x86_path), Arch::X86);
        assert_eq!(file_arch(&x64_path), Arch::X64);
        assert_eq!(file_arch(&bad_path), Arch::Unknown);
        assert_eq!(file_arch(&dir.join("missing.dll")), Arch::Unknown);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn module_arch_prefers_64bit_in_vst3_bundles_and_handles_single_files() {
        let dir = unique_temp_dir("module-arch");

        // Relative path is rejected just like juce::File::isAbsolutePath.
        assert_eq!(module_arch("relative/plugin.vst3"), Arch::Unknown);

        // Single-file .vst3 / .dll.
        let single_x86 = dir.join("Mono32.dll");
        fs::write(&single_x86, pe_header(0x014c, 0x80)).unwrap();
        assert_eq!(module_arch(single_x86.to_str().unwrap()), Arch::X86);

        // Bundle with both 64-bit and 32-bit modules reports 64-bit (LYNX loads the 64-bit one).
        let dual_bundle = dir.join("Dual.vst3");
        let dual_x64 = dual_bundle.join("Contents/x86_64-win");
        let dual_x86 = dual_bundle.join("Contents/x86-win");
        fs::create_dir_all(&dual_x64).unwrap();
        fs::create_dir_all(&dual_x86).unwrap();
        fs::write(dual_x64.join("Dual.vst3"), pe_header(0x8664, 0x80)).unwrap();
        fs::write(dual_x86.join("Dual.vst3"), pe_header(0x014c, 0x80)).unwrap();
        assert_eq!(module_arch(dual_bundle.to_str().unwrap()), Arch::X64);

        // Bundle with only 32-bit module reports X86.
        let x86_bundle = dir.join("Legacy.vst3");
        let x86_dir = x86_bundle.join("Contents/x86-win");
        fs::create_dir_all(&x86_dir).unwrap();
        fs::write(x86_dir.join("Legacy.vst3"), pe_header(0x014c, 0x80)).unwrap();
        assert_eq!(module_arch(x86_bundle.to_str().unwrap()), Arch::X86);

        // Empty bundle reports Unknown.
        let empty_bundle = dir.join("Empty.vst3");
        fs::create_dir_all(&empty_bundle).unwrap();
        assert_eq!(module_arch(empty_bundle.to_str().unwrap()), Arch::Unknown);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_and_format_bits_cache_roundtrip() {
        let text = "1\t1700000000123\tC:\\Plugins\\Old.dll\r\n\
                    0\t1700000000456\t/opt/vst3/New.vst3\n\
                    badline\n\
                    2\t123\tbadbits\n\
                    1\t456\t\n";
        let parsed = parse_bits_cache(text);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get("C:\\Plugins\\Old.dll"), Some(&(1700000000123, true)));
        assert_eq!(parsed.get("/opt/vst3/New.vst3"), Some(&(1700000000456, false)));

        let formatted = format_bits_cache(&parsed);
        assert_eq!(parse_bits_cache(&formatted), parsed);
    }

    #[test]
    fn bits_cache_hits_and_misses_and_known_plugin_32bit() {
        let mut cache = BitsCache::new();
        let mut probes = 0;

        // Unsupported bridge never probes and always returns false / Some(false).
        assert!(!cache.is_module_32bit_with("/p/a.dll", 100, false, |_| {
            probes += 1;
            Arch::X86
        }));
        assert_eq!(probes, 0);
        assert_eq!(cache.known_plugin_32bit("VST", "/p/a.dll", false), Some(false));

        // Non-module format returns Some(false) even when bridging is supported.
        assert_eq!(cache.known_plugin_32bit("Built-in", "/p/a.dll", true), Some(false));
        assert_eq!(cache.known_plugin_32bit("VST", "/p/a.dll", true), None);

        // First probe caches result.
        assert!(cache.is_module_32bit_with("/p/a.dll", 100, true, |_| {
            probes += 1;
            Arch::X86
        }));
        assert_eq!(probes, 1);
        assert!(cache.is_dirty());
        assert_eq!(cache.known_plugin_32bit("VST", "/p/a.dll", true), Some(true));

        // Matching stamp uses cache without probing.
        assert!(cache.is_module_32bit_with("/p/a.dll", 100, true, |_| {
            probes += 1;
            Arch::X64
        }));
        assert_eq!(probes, 1);

        // Changed stamp re-probes and updates cache.
        assert!(!cache.is_module_32bit_with("/p/a.dll", 200, true, |_| {
            probes += 1;
            Arch::X64
        }));
        assert_eq!(probes, 2);
        assert_eq!(cache.known_plugin_32bit("VST3", "/p/a.dll", true), Some(false));
    }

    #[test]
    fn bits_cache_refresh_deduplicates_and_persists() {
        let dir = unique_temp_dir("bits-cache-file");
        let file = dir.join("plugin-bits.txt");

        let mut cache = BitsCache::with_file(&file);
        let plugins = [
            ("VST", "/p/old.dll"),
            ("VST", "/p/old.dll"), // duplicate path
            ("AudioUnit", "/p/au.component"), // ignored: no PE module
            ("VST3", "/p/new.vst3"),
        ];
        let mut probed = Vec::new();
        let changed = cache.refresh_with(
            &plugins,
            true,
            |_| 42,
            |path| {
                probed.push(path.to_owned());
                if path.ends_with("old.dll") {
                    Arch::X86
                } else {
                    Arch::X64
                }
            },
        );
        assert!(changed);
        assert_eq!(probed, vec!["/p/old.dll", "/p/new.vst3"]);
        assert!(!cache.is_dirty());
        assert!(file.is_file());

        // Reloading from disk hits the cache with no probes and no changes.
        let mut reloaded = BitsCache::with_file(&file);
        let mut reloaded_probes = 0;
        let changed_again = reloaded.refresh_with(
            &plugins,
            true,
            |_| 42,
            |_| {
                reloaded_probes += 1;
                Arch::Unknown
            },
        );
        assert!(!changed_again);
        assert_eq!(reloaded_probes, 0);
        assert_eq!(reloaded.known_plugin_32bit("VST", "/p/old.dll", true), Some(true));
        assert_eq!(reloaded.known_plugin_32bit("VST3", "/p/new.vst3", true), Some(false));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_stamp_is_read_the_juce_way() {
        // BitsCache::loadLocked: getLargeIntValue stops at the first non-digit, saturates, 0 if none
        assert_eq!(parse_large_int("1700000000123"), 1700000000123);
        assert_eq!(parse_large_int("  42x"), 42);
        assert_eq!(parse_large_int("+42"), 42);
        assert_eq!(parse_large_int("-7"), -7);
        assert_eq!(parse_large_int("abc"), 0);
        assert_eq!(parse_large_int(""), 0);
        assert_eq!(parse_large_int("-"), 0);
        assert_eq!(parse_large_int("99999999999999999999999"), i64::MAX);
        assert_eq!(parse_large_int("-99999999999999999999999"), i64::MIN);
        // a stamp the old whole-string parse missed still keys the cache by its leading digits
        let parsed = parse_bits_cache("1\t1700x\tC:\\a.dll\n0\t+5\t/b.dll\n");
        assert_eq!(parsed.get("C:\\a.dll"), Some(&(1700, true)));
        assert_eq!(parsed.get("/b.dll"), Some(&(5, false)));
    }

    #[test]
    fn one_refresh_at_a_time_and_the_wait_times_out() {
        // waitForPluginBitness / refreshPluginBitness's exchange, PluginSandbox.cpp
        let cache = std::sync::Arc::new(BitsCache::new());
        assert!(cache.wait_for_bitness(0));
        assert!(cache.try_begin_refresh());
        assert!(cache.is_refreshing());
        assert!(!cache.try_begin_refresh()); // a second refresh is dropped
        assert!(!cache.wait_for_bitness(0));
        assert!(!cache.wait_for_bitness(-5)); // a negative timeout clamps to none
        assert!(!cache.wait_for_bitness(20));
        // the running refresh ends: the wait now succeeds
        let ending = std::sync::Arc::clone(&cache);
        let waiter = std::sync::Arc::clone(&cache);
        let handle = std::thread::spawn(move || waiter.wait_for_bitness(5000));
        std::thread::sleep(Duration::from_millis(20));
        ending.end_refresh();
        assert!(handle.join().unwrap());
        assert!(!cache.is_refreshing());

        // a held slot also refuses the synchronous refresh, without probing
        let mut cache = BitsCache::new();
        assert!(cache.try_begin_refresh());
        let mut probes = 0;
        assert!(!cache.refresh_with(&[("VST", "/p/a.dll")], true, |_| 1, |_| {
            probes += 1;
            Arch::X86
        }));
        assert_eq!(probes, 0);
        cache.end_refresh();
        assert!(cache.refresh_with(&[("VST", "/p/a.dll")], true, |_| 1, |_| Arch::X86));
        assert!(!cache.is_refreshing()); // the slot is released when the refresh ends
    }

    #[test]
    fn is_plugin_32bit_needs_a_module_format_and_the_bridge() {
        // isPlugin32Bit: (VST || VST3) && isModule32Bit; the cached answer avoids reading the file
        let mut cache = BitsCache::new();
        cache.load_from_str("1\t0\t/p/a.dll\n");
        assert!(cache.is_plugin_32bit("VST", "/p/a.dll", true));
        assert!(cache.is_plugin_32bit("VST3", "/p/a.dll", true));
        assert!(!cache.is_plugin_32bit("AudioUnit", "/p/a.dll", true)); // no PE module
        assert!(!cache.is_plugin_32bit("VST", "/p/a.dll", false)); // no 32-bit bridge here
    }

    #[test]
    fn the_cache_loads_once_and_the_stamp_is_the_files_mtime() {
        // moduleStamp: only an absolute path has a date; a missing file is 0
        assert_eq!(module_stamp("relative.dll"), 0);
        let dir = unique_temp_dir("stamp");
        assert_eq!(module_stamp(dir.join("missing.dll").to_str().unwrap()), 0);
        let module = dir.join("m.dll");
        fs::write(&module, b"MZ").unwrap();
        assert!(module_stamp(module.to_str().unwrap()) > 0);

        // BitsCache::loadLocked has a `loaded` flag: the file is read once per cache
        let file = dir.join("plugin-bits.txt");
        fs::write(&file, "1\t5\t/p/one.dll\n").unwrap();
        let mut first = BitsCache::with_file(&file);
        first.load_from_file();
        assert_eq!(first.known_plugin_32bit("VST", "/p/one.dll", true), Some(true));
        fs::write(&file, "0\t5\t/p/two.dll\n").unwrap();
        assert_eq!(first.known_plugin_32bit("VST", "/p/two.dll", true), None); // still the first read
        let mut second = BitsCache::with_file(&file);
        assert_eq!(second.known_plugin_32bit("VST", "/p/two.dll", true), Some(false));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refresh_reports_a_changed_answer_and_the_cache_then_answers() {
        // refreshPluginBitness: `any` is set only for a new entry or a changed bitness
        let mut cache = BitsCache::new();
        cache.load_from_str("0\t42\t/p/a.vst3\n");
        let mut probes = 0;
        assert!(cache.refresh_with(&[("VST3", "/p/a.vst3")], true, |_| 43, |_| {
            probes += 1;
            Arch::X86
        }));
        assert_eq!(probes, 1);
        assert_eq!(cache.known_plugin_32bit("VST3", "/p/a.vst3", true), Some(true));
        // the same stamp is a cache hit: no probe, no change, even if the arch would differ
        assert!(!cache.refresh_with(&[("VST3", "/p/a.vst3")], true, |_| 43, |_| {
            probes += 1;
            Arch::X64
        }));
        assert_eq!(probes, 1);
    }

    #[test]
    fn the_bits_text_is_sorted_and_saved_only_when_dirty() {
        // BitsCache::saveLocked returns before writing when `dirty` is false, and the C++'s
        // std::map writes its entries in path order
        let dir = unique_temp_dir("bits-save");
        let file = dir.join("nested/plugin-bits.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "old").unwrap();
        let mut cache = BitsCache::with_file(&file);
        cache.save_to_file().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "old"); // not dirty: untouched

        assert!(cache.is_module_32bit_with("/p/z.dll", 1, true, |_| Arch::X86));
        assert!(!cache.is_module_32bit_with("/p/a.dll", 2, true, |_| Arch::X64));
        assert!(cache.is_dirty());
        cache.save_to_file().unwrap();
        assert!(!cache.is_dirty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "0\t2\t/p/a.dll\n1\t1\t/p/z.dll\n");

        // an in-memory cache has nowhere to write: the save still clears the flag
        let mut memory = BitsCache::new();
        assert!(memory.is_module_32bit_with("/p/a.dll", 1, true, |_| Arch::X86));
        assert!(memory.is_dirty());
        memory.save_to_file().unwrap();
        assert!(!memory.is_dirty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repeated_path_keeps_the_last_line_and_the_path_keeps_later_tabs() {
        // BitsCache::loadLocked assigns into a std::map: a later line for the same path wins
        let parsed = parse_bits_cache("1\t10\t/p/a.dll\n0\t20\t/p/a.dll\n");
        assert_eq!(parsed.get("/p/a.dll"), Some(&(20, false)));
        // the path is everything after the second tab, tabs included
        let parsed = parse_bits_cache("1\t5\t/p/\tweird\n");
        assert_eq!(parsed.get("/p/\tweird"), Some(&(5, true)));
        // a line with no path is skipped (the C++'s `path.isNotEmpty()`), and no entries is no text
        assert!(parse_bits_cache("1\t10\n").is_empty());
        assert_eq!(format_bits_cache(&BTreeMap::new()), "");
    }

    #[test]
    fn a_refresh_probes_each_path_once_whatever_the_format() {
        // refreshPluginBitness collects paths with addIfNotAlreadyThere over every VST / VST3 type
        let mut cache = BitsCache::new();
        let mut probes = 0;
        assert!(cache.refresh_with(
            &[("VST", "/p/a.dll"), ("VST3", "/p/a.dll"), ("AudioUnit", "/p/a.au")],
            true,
            |_| 7,
            |_| {
                probes += 1;
                Arch::X86
            },
        ));
        assert_eq!(probes, 1);
        assert_eq!(cache.entries().len(), 1);
    }

    #[test]
    fn a_short_module_header_is_read_as_far_as_it_goes() {
        // fileArch reads what it can and passes the short header on, as the C++ passes `got`
        let dir = unique_temp_dir("short-header");
        let short = dir.join("short.dll");
        fs::write(&short, b"MZ").unwrap();
        assert_eq!(file_arch(&short), Arch::Unknown);
        // moduleStamp is a juce::File's date: a directory has one too
        assert!(module_stamp(dir.to_str().unwrap()) > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
