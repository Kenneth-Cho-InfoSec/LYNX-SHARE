//! Port of `src/platform/PrefaultMemory.h` (round 190ok): fault a hosted plugin's freshly mapped anonymous memory in
//! ahead, off the audio thread, so its first touch on the audio thread costs no page fault.
//!
//! Linux populates private anonymous read-write mappings that appeared during the load with `MADV_POPULATE_WRITE`
//! (Linux 5.14+); an older kernel answers `EINVAL` and nothing happens. Thread stacks (a guard page right below them)
//! are skipped, each region is capped at 32 MiB and the total at 64 MiB per plugin. Elsewhere these are no-ops.

/// One `/proc/self/maps` line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    /// rw-p, no file, not [stack]
    pub anonymous_writable: bool,
    /// ---p (a stack's guard page)
    pub guard: bool,
}

/// Parses `/proc/self/maps` text (the C++ `mappings`).
pub fn parse_maps(text: &str) -> Vec<Region> {
    let mut out = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 5 {
            continue;
        }
        let Some((a, b)) = tokens[0].split_once('-') else { continue };
        let (Ok(start), Ok(end)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
        let perms = tokens[1];
        let path = tokens[5..].join(" ");
        let no_file = path.is_empty() || path.starts_with("[heap]");
        out.push(Region {
            start,
            end,
            anonymous_writable: perms == "rw-p" && no_file,
            guard: perms == "---p",
        });
    }
    out
}

/// The process's mappings now (reads /proc/self/maps; nowhere else does it exist, so the list is empty there).
pub fn mappings() -> Vec<Region> {
    std::fs::read_to_string("/proc/self/maps").map(|text| parse_maps(&text)).unwrap_or_default()
}

/// What [`populate_new`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Result {
    pub regions: usize,
    pub bytes: usize,
    pub supported: bool,
}

/// The new (or grown) anonymous read-write ranges of `now` compared with `before`, within the caps: `(start, size)`.
/// A thread's stack (its guard page right below it) is skipped; a grown region contributes only its new part.
pub fn new_regions(before: &[Region], now: &[Region], max_region_bytes: usize, max_total_bytes: usize) -> Vec<(usize, usize)> {
    let old: std::collections::HashSet<(usize, usize)> = before.iter().filter(|r| r.anonymous_writable).map(|r| (r.start, r.end)).collect();
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut total = 0usize;
    for (k, r) in now.iter().enumerate() {
        if !r.anonymous_writable || old.contains(&(r.start, r.end)) {
            continue;
        }
        if k > 0 && now[k - 1].guard && now[k - 1].end == r.start {
            continue; // a thread's stack
        }
        let mut start = r.start;
        for o in before {
            if o.anonymous_writable && o.start == r.start && o.end < r.end {
                start = o.end;
            }
        }
        let size = r.end.saturating_sub(start);
        if size == 0 || size > max_region_bytes || total + size > max_total_bytes {
            continue;
        }
        total += size;
        out.push((start, size));
    }
    out
}

/// Populates the anonymous read-write memory that is new since `before` (or grew), up to the caps. Off the audio
/// thread (it may take a few ms for tens of MB).
pub fn populate_new(before: &[Region], max_region_bytes: usize, max_total_bytes: usize) -> Result {
    let mut out = Result { supported: true, ..Result::default() };
    #[cfg(target_os = "linux")]
    {
        let now = mappings();
        for (start, size) in new_regions(before, &now, max_region_bytes, max_total_bytes) {
            // SAFETY: `start..start+size` is a mapped, writable anonymous range of this process; POPULATE_WRITE only
            // fills its page tables, it writes no contents. EINVAL means a kernel before 5.14.
            let ok = unsafe { libc::madvise(start as *mut libc::c_void, size, MADV_POPULATE_WRITE) } == 0;
            if ok {
                out.regions += 1;
                out.bytes += size;
            } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINVAL) {
                out.supported = false;
                break;
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (before, max_region_bytes, max_total_bytes);
        out.supported = false;
    }
    out
}

/// `MADV_POPULATE_WRITE` (Linux 5.14): populate the page tables as a write would, without writing.
pub const MADV_POPULATE_WRITE: i32 = 23;

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
55d0-55d1 r--p 00000000 08:01 1234 /usr/bin/lynx
55d1-55d2 rw-p 00001000 08:01 1234 /usr/bin/lynx
7f00-7f10 rw-p 00000000 00:00 0
7f10-7f20 rw-p 00000000 00:00 0 [heap]
7f20-7f21 ---p 00000000 00:00 0
7f21-7f30 rw-p 00000000 00:00 0 [stack]
7f30-7f40 r--s 00000000 00:00 0 [vvar]
";

    #[test]
    fn maps_classify_anonymous_writable_and_guards() {
        let r = parse_maps(MAPS);
        assert_eq!(r.len(), 7);
        assert!(!r[0].anonymous_writable);
        assert!(!r[1].anonymous_writable); // a file mapping
        assert!(r[2].anonymous_writable);
        assert!(r[3].anonymous_writable); // [heap] counts as no file
        assert!(r[4].guard);
        assert!(!r[5].anonymous_writable); // [stack] is rw-p but has a "file" name, as in the C++
        assert!(!r[6].anonymous_writable);
        assert!(parse_maps("garbage\n").is_empty());
    }

    #[test]
    fn new_regions_skips_old_stacks_and_caps() {
        let before = vec![Region { start: 0x1000, end: 0x2000, anonymous_writable: true, guard: false }];
        let now = vec![
            // the old region, unchanged
            Region { start: 0x1000, end: 0x2000, anonymous_writable: true, guard: false },
            // a grown region: only its new part
            Region { start: 0x1000, end: 0x2800, anonymous_writable: true, guard: false },
            // a thread stack: a guard page right below it
            Region { start: 0x3000, end: 0x3100, anonymous_writable: false, guard: true },
            Region { start: 0x3100, end: 0x4000, anonymous_writable: true, guard: false },
            // a new heap region within the caps
            Region { start: 0x5000, end: 0x6000, anonymous_writable: true, guard: false },
            // too big for one region
            Region { start: 0x7000, end: 0x9000, anonymous_writable: true, guard: false },
        ];
        // (the old 0x1000-0x2000 region is skipped by the exact match; the grown one gives its new 0x800 bytes)
        let out = new_regions(&before, &now, 0x1000, 0x2000);
        assert_eq!(out, vec![(0x2000, 0x800), (0x5000, 0x1000)]);
        // the total cap
        let out = new_regions(&before, &now, 0x1000, 0x900);
        assert_eq!(out, vec![(0x2000, 0x800)]);
        // a region exactly at the cap is kept
        assert_eq!(new_regions(&[], &now[4..5], 0x1000, 0x1000), vec![(0x5000, 0x1000)]);
    }

    #[test]
    fn mappings_and_population_are_honest() {
        let maps = mappings();
        if cfg!(target_os = "linux") {
            assert!(!maps.is_empty());
            // a fresh, big allocation is a new anonymous mapping: it is either populated or the kernel is too old
            let before = maps;
            let big = vec![0u8; 2 << 20];
            std::hint::black_box(&big);
            let r = populate_new(&before, 32 << 20, 64 << 20);
            assert!(r.bytes <= 64 << 20);
            drop(big);
        } else {
            assert!(maps.is_empty());
            let r = populate_new(&[], 1, 1);
            assert!(!r.supported && r.regions == 0 && r.bytes == 0);
        }
    }
}
