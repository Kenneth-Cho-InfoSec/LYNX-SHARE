//! Portable pure-logic parts of `CrashGuard.cpp`'s symbolization, message-thread sampling profiler, and
//! wall-clock stall sampler (`symbolizeOwnFrames`, `writeProfileWindow`, `profileLoop`, `startStallSampler`,
//! `stopStallSampler`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// `CrashGuard.cpp` (`symbolizeOwnFrames`): rewrites lines containing `"LYNX.exe+0x<hex>"` (without an existing
/// `"  ("` annotation) by appending `"  (<symbol>)"` when `resolve(offset)` returns `Some(symbol)` with non-empty
/// text. Always terminates each line with `'\n'`, matching the C++ loop.
pub fn symbolize_own_frames_with(text: &str, mut resolve: impl FnMut(u64) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() {
        let end = text[start..].find('\n').map_or(bytes.len(), |i| start + i);
        let line = &text[start..end];
        out.push_str(line);
        if let Some(at) = line.find("LYNX.exe+0x") {
            if !line.contains("  (") {
                let offset = parse_hex_prefix(&line[at + 11..]);
                if let Some(sym) = resolve(offset) {
                    if !sym.is_empty() {
                        out.push_str("  (");
                        out.push_str(&sym);
                        out.push(')');
                    }
                }
            }
        }
        out.push('\n');
        start = end + 1;
    }
    out
}

/// Parses leading hexadecimal digits like `std::strtoull(..., nullptr, 16)` (returns `0` if none).
fn parse_hex_prefix(s: &str) -> u64 {
    let hex_len = s.bytes().take_while(|b| b.is_ascii_hexdigit()).count();
    if hex_len == 0 {
        0
    } else {
        u64::from_str_radix(&s[..hex_len], 16).unwrap_or(u64::MAX)
    }
}

/// `CrashGuard.cpp` (`startMainProfiler`): clamps `interval_us` to `>= 200` and `window_s` to `>= 1`.
pub fn clamp_profiler_params(interval_us: i32, window_s: i32) -> (i32, i32) {
    (interval_us.max(200), window_s.max(1))
}

/// `CrashGuard.cpp` (`startMainProfiler`): header line written when the profile file is opened.
pub fn profile_header_line(interval_us: i32, window_s: i32) -> String {
    let (interval_us, window_s) = clamp_profiler_params(interval_us, window_s);
    format!("LYNX message-thread profile: a sample every {interval_us} us while the thread runs, windows of {window_s} s\n")
}

/// Strips `"+0x..."` from a `describeAddress` string to leave the module name.
pub fn module_of_described(described: &str) -> &str {
    described.split_once("+0x").map_or(described, |(module, _)| module)
}

/// `CrashGuard.cpp` (`functionOf`): `"function"` of a frame — its symbol without `" + 0x..."`, else the module.
pub fn function_of(symbolize_own: bool, in_own_module: bool, symbol: &str, described_address: &str) -> String {
    if !symbolize_own && in_own_module {
        return described_address.to_string();
    }
    let name = symbol.rsplit_once(" + 0x").map_or(symbol, |(head, _)| head);
    let module = module_of_described(described_address);
    if name.is_empty() {
        format!("{module} (?)")
    } else {
        format!("{module}!{name}")
    }
}

/// Address resolution result supplied by the OS layer to [`ProfileWindow::format_window`] and [`format_stall_report`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameInfo {
    pub in_own_module: bool,
    pub symbol: String,
    pub described: String,
}

/// Accumulated sample weights for one profiler window (`profileLoop` / `writeProfileWindow`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileWindow {
    pub samples: i64,
    pub ticks: i64,
    pub self_counts: BTreeMap<usize, i64>,
    pub total_counts: BTreeMap<usize, i64>,
}

impl ProfileWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one profiler tick. `ticks` always increments; `samples`, `self_counts`, and `total_counts` (deduplicated
    /// per sample, matching `seen` in `profileLoop`) only update when `weight > 0` and `frames` is non-empty.
    pub fn record_tick(&mut self, weight: i64, frames: &[usize]) {
        self.ticks += 1;
        if weight > 0 && !frames.is_empty() {
            self.samples += weight;
            *self.self_counts.entry(frames[0]).or_insert(0) += weight;
            let mut seen = BTreeSet::new();
            for &f in frames {
                if seen.insert(f) {
                    *self.total_counts.entry(f).or_insert(0) += weight;
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.samples = 0;
        self.ticks = 0;
        self.self_counts.clear();
        self.total_counts.clear();
    }

    /// Formats one window section (`writeProfileWindow` in `CrashGuard.cpp`).
    pub fn format_window(
        &self,
        from_s: f64,
        to_s: f64,
        cpu_percent: f64,
        symbolize_own: bool,
        own_base: usize,
        mut resolve: impl FnMut(usize) -> FrameInfo,
    ) -> String {
        let mut info_cache: BTreeMap<usize, FrameInfo> = BTreeMap::new();
        let mut name_cache: BTreeMap<usize, String> = BTreeMap::new();

        let mut get_info = |addr: usize| -> FrameInfo {
            info_cache.entry(addr).or_insert_with(|| resolve(addr)).clone()
        };

        let mut self_by_name: BTreeMap<String, i64> = BTreeMap::new();
        let mut total_by_name: BTreeMap<String, i64> = BTreeMap::new();
        let mut by_module: BTreeMap<String, i64> = BTreeMap::new();

        for (&addr, &n) in &self.self_counts {
            let info = get_info(addr);
            let name = name_cache
                .entry(addr)
                .or_insert_with(|| function_of(symbolize_own, info.in_own_module, &info.symbol, &info.described))
                .clone();
            *self_by_name.entry(name).or_insert(0) += n;
            let module = module_of_described(&info.described).to_string();
            *by_module.entry(module).or_insert(0) += n;
        }
        for (&addr, &n) in &self.total_counts {
            let info = get_info(addr);
            let name = name_cache
                .entry(addr)
                .or_insert_with(|| function_of(symbolize_own, info.in_own_module, &info.symbol, &info.described))
                .clone();
            *total_by_name.entry(name).or_insert(0) += n;
        }

        let top = |map: &BTreeMap<String, i64>, count: usize| -> Vec<(i64, String)> {
            let mut v: Vec<(i64, String)> = map.iter().map(|(k, &n)| (n, k.clone())).collect();
            v.sort_by(|a, b| b.0.cmp(&a.0));
            v.truncate(count);
            v
        };

        let denom = self.samples.max(1) as f64;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "=== window {from_s:.1}-{to_s:.1} s: {} ticks, message thread CPU {cpu_percent:.1} % (shares below: by CPU cycles)",
            self.ticks
        );
        out.push_str("-- by module (self)\n");
        for (n, k) in top(&by_module, 12) {
            let _ = writeln!(out, "{:6.1} %  {k}", 100.0 * (n as f64) / denom);
        }
        out.push_str("-- self\n");
        for (n, k) in top(&self_by_name, 40) {
            let _ = writeln!(out, "{:6.1} %  {k}", 100.0 * (n as f64) / denom);
        }
        out.push_str("-- total (self + callees)\n");
        for (n, k) in top(&total_by_name, 70) {
            let _ = writeln!(out, "{:6.1} %  {k}", 100.0 * (n as f64) / denom);
        }
        if !symbolize_own {
            let _ = writeln!(
                out,
                "-- raw (LYNX.exe rva, weight; S = self, T = total; of {})",
                self.samples
            );
            for (kind, map) in [('S', &self.self_counts), ('T', &self.total_counts)] {
                for (&addr, &n) in map {
                    let info = get_info(addr);
                    if info.in_own_module {
                        let rva = addr.wrapping_sub(own_base);
                        let _ = writeln!(out, "{kind} {rva:x} {n}");
                    }
                }
            }
        }
        out.push_str("-- end\n");
        out
    }
}

/// `CrashGuard.cpp` (`startStallSampler`): clamps `interval_us` to `>= 500`.
pub fn clamp_stall_interval_us(interval_us: i32) -> i32 {
    interval_us.max(500)
}

/// `CrashGuard.cpp` (`startStallSampler`): audio threads are never suspended by the stall sampler.
pub fn is_audio_thread(name: &str, priority: i32, time_critical_priority: i32) -> bool {
    name.contains("LYNX worker")
        || name.contains("LYNX audio")
        || name.contains("render-ahead")
        || priority >= time_critical_priority
}

/// `CrashGuard.cpp` (`startStallSampler`): whether a thread's stack is always sampled.
pub fn should_sample_stacks(is_self: bool, name: &str, stack_names: &[&str]) -> bool {
    is_self || stack_names.iter().any(|n| !n.is_empty() && name.contains(n))
}

/// `CrashGuard.cpp` (`startStallSampler`): prefixes the message thread's name with `"(message thread) "`.
pub fn watched_thread_display_name(is_self: bool, name: &str) -> String {
    if is_self {
        format!("(message thread) {name}")
    } else {
        name.to_string()
    }
}

/// Metadata for one watched thread in [`format_stall_report`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchedThreadMeta {
    pub id: u32,
    pub stacks: bool,
    pub start_described: Option<String>,
    pub priority: i32,
    pub name: String,
}

/// One sample in [`format_stall_report`].
#[derive(Clone, Debug, PartialEq)]
pub struct StallSample {
    pub ms: f64,
    pub tag: i32,
    pub process_cycles: u64,
    pub cycles: Vec<(usize, u64)>,
    pub stacks: Vec<(usize, Vec<usize>)>,
}

/// Formats the stall sampler's output (`stopStallSampler` in `CrashGuard.cpp`):
/// `R <cycles/ms>`, `H <idx> <id> <stacks 0|1> <start> p<prio> <name>`,
/// `S <ms> <tag> <proc_cycles> <idx:cycles>...`, `K <idx> <hex_frames>...`, `A <addr> <symbol>`.
pub fn format_stall_report(
    cycles_per_ms: f64,
    threads: &[WatchedThreadMeta],
    samples: &[StallSample],
    symbolize_own: bool,
    own_base: usize,
    mut resolve: impl FnMut(usize) -> FrameInfo,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "R {cycles_per_ms:.3}");
    for (i, t) in threads.iter().enumerate() {
        let stacks_flag = i32::from(t.stacks);
        let start = t.start_described.as_deref().unwrap_or("?");
        let _ = writeln!(out, "H {i} {} {stacks_flag} {start} p{} {}", t.id, t.priority, t.name);
    }
    let mut addresses = BTreeSet::new();
    for sample in samples {
        let _ = write!(out, "S {:.3} {} {}", sample.ms, sample.tag, sample.process_cycles);
        for &(i, c) in &sample.cycles {
            let _ = write!(out, " {i}:{c}");
        }
        out.push('\n');
        for (i, frames) in &sample.stacks {
            let _ = write!(out, "K {i}");
            for &f in frames {
                let _ = write!(out, " {f:x}");
                addresses.insert(f);
            }
            out.push('\n');
        }
    }
    for addr in addresses {
        let info = resolve(addr);
        if info.in_own_module {
            let rva = addr.wrapping_sub(own_base);
            let _ = writeln!(out, "A {addr:x} LYNX.exe+0x{rva:x}");
        } else {
            let fn_name = function_of(symbolize_own, false, &info.symbol, &info.described);
            let _ = writeln!(out, "A {addr:x} {fn_name}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbolize_own_frames_rewrites_unannotated_rvas_only() {
        let input = "0: LYNX.exe+0x1234\n1: LYNX.exe+0x5678  (already)\n2: ntdll.dll+0x10";
        let out = symbolize_own_frames_with(input, |off| match off {
            0x1234 => Some("mainLoop".to_string()),
            0x5678 => Some("ignored".to_string()),
            _ => None,
        });
        assert_eq!(
            out,
            "0: LYNX.exe+0x1234  (mainLoop)\n1: LYNX.exe+0x5678  (already)\n2: ntdll.dll+0x10\n"
        );
        assert_eq!(symbolize_own_frames_with("", |_| Some("x".to_string())), "");
    }

    #[test]
    fn function_of_formats_own_module_and_exports() {
        assert_eq!(
            function_of(false, true, "foo + 0x10", "LYNX.exe+0x1234"),
            "LYNX.exe+0x1234"
        );
        assert_eq!(
            function_of(true, true, "foo + 0x10", "LYNX.exe+0x1234"),
            "LYNX.exe!foo"
        );
        assert_eq!(
            function_of(false, false, "", "ntdll.dll+0x40"),
            "ntdll.dll (?)"
        );
        assert_eq!(
            function_of(false, false, "RtlEnterCriticalSection + 0x8", "ntdll.dll+0x40"),
            "ntdll.dll!RtlEnterCriticalSection"
        );
    }

    #[test]
    fn profile_window_dedups_total_and_emits_raw_section() {
        let mut w = ProfileWindow::new();
        w.record_tick(0, &[0x1010]);
        w.record_tick(10, &[0x1020, 0x1010, 0x1020]);
        assert_eq!(w.ticks, 2);
        assert_eq!(w.samples, 10);

        let text = w.format_window(0.0, 5.0, 12.5, false, 0x1000, |addr| match addr {
            0x1010 => FrameInfo {
                in_own_module: true,
                symbol: String::new(),
                described: "LYNX.exe+0x10".to_string(),
            },
            0x1020 => FrameInfo {
                in_own_module: false,
                symbol: "Dispatch + 0x4".to_string(),
                described: "user32.dll+0x20".to_string(),
            },
            _ => FrameInfo::default(),
        });
        assert!(text.contains("=== window 0.0-5.0 s: 2 ticks, message thread CPU 12.5 %"));
        assert!(text.contains(" 100.0 %  user32.dll\n"));
        assert!(text.contains(" 100.0 %  user32.dll!Dispatch\n"));
        assert!(text.contains(" 100.0 %  LYNX.exe+0x10\n"));
        assert!(text.contains("-- raw (LYNX.exe rva, weight; S = self, T = total; of 10)\n"));
        assert!(text.contains("T 10 10\n"));
        assert!(!text.contains("S 10 "));
        assert!(text.ends_with("-- end\n"));
    }

    #[test]
    fn stall_sampler_classification_and_report_format() {
        assert_eq!(clamp_stall_interval_us(100), 500);
        assert!(is_audio_thread("LYNX worker 1", 0, 15));
        assert!(is_audio_thread("render-ahead", 0, 15));
        assert!(is_audio_thread("other", 15, 15));
        assert!(!is_audio_thread("ui", 0, 15));

        assert!(should_sample_stacks(true, "ui", &[]));
        assert!(should_sample_stacks(false, "JUCE Message Thread", &["Message"]));
        assert!(!should_sample_stacks(false, "worker", &[""]));
        assert_eq!(watched_thread_display_name(true, "Main"), "(message thread) Main");

        let report = format_stall_report(
            3500.0,
            &[WatchedThreadMeta {
                id: 42,
                stacks: true,
                start_described: Some("LYNX.exe+0x100".to_string()),
                priority: 0,
                name: "(message thread) Main".to_string(),
            }],
            &[StallSample {
                ms: 12.5,
                tag: 3,
                process_cycles: 9000,
                cycles: vec![(0, 4500)],
                stacks: vec![(0, vec![0x1010, 0x2020])],
            }],
            false,
            0x1000,
            |addr| match addr {
                0x1010 => FrameInfo {
                    in_own_module: true,
                    symbol: String::new(),
                    described: "LYNX.exe+0x10".to_string(),
                },
                _ => FrameInfo {
                    in_own_module: false,
                    symbol: "Wait + 0x2".to_string(),
                    described: "kernel32.dll+0x20".to_string(),
                },
            },
        );
        assert!(report.contains("R 3500.000\n"));
        assert!(report.contains("H 0 42 1 LYNX.exe+0x100 p0 (message thread) Main\n"));
        assert!(report.contains("S 12.500 3 9000 0:4500\n"));
        assert!(report.contains("K 0 1010 2020\n"));
        assert!(report.contains("A 1010 LYNX.exe+0x10\n"));
        assert!(report.contains("A 2020 kernel32.dll!Wait\n"));
    }
}
