//! Port of `src/platform/PrefaultMemory.h`: faults in ahead, off the audio thread, the anonymous memory a
//! hosted plugin mapped while it loaded, so its first write on the audio thread costs nothing.
//!
//! The mappings of the process are parsed here (Linux `/proc/self/maps`); the populate call itself
//! (`madvise (MADV_POPULATE_WRITE)`, Linux 5.14+) is behind [`Populate`], since this crate binds no libc.

/// One mapping of the process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    /// rw-p, no file, not [heap]
    pub anonymous_writable: bool,
    /// ---p (a stack's guard page)
    pub guard: bool,
}

/// The process's mappings now (Linux: `/proc/self/maps`; elsewhere: none).
pub fn mappings() -> Vec<Region> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/self/maps") {
            return parse_mappings(&text);
        }
    }
    Vec::new()
}

/// Parses `/proc/self/maps` (one `start-end perms ... path` line each).
pub fn parse_mappings(text: &str) -> Vec<Region> {
    let mut list = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(range) = parts.next() else { continue };
        let Some(perms) = parts.next() else { continue };
        let Some((a, b)) = range.split_once('-') else { continue };
        let (Ok(start), Ok(end)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
        // the rest: offset, device, inode, then the path (which may be missing)
        let path = parts.nth(3).unwrap_or("");
        let no_file = path.is_empty() || path.starts_with("[heap]");
        list.push(Region {
            start,
            end,
            anonymous_writable: perms == "rw-p" && no_file,
            guard: perms == "---p",
        });
    }
    list
}

/// The answer of one populate call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopulateResult {
    /// the page tables were populated
    Done,
    /// the kernel does not know this advice (before Linux 5.14)
    Unsupported,
    /// anything else (the region was left alone)
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Result {
    pub regions: usize,
    pub bytes: usize,
    pub supported: bool,
}

/// Populates the anonymous read-write memory that is new since `before` (or grew: the new part of a
/// region), up to the caps. Off the audio thread.
pub fn populate_new(
    before: &[Region],
    now: &[Region],
    populate: &mut dyn FnMut(usize, usize) -> PopulateResult,
    max_region_bytes: usize,
    max_total_bytes: usize,
) -> Result {
    let mut out = Result { supported: true, ..Default::default() };
    let old: std::collections::HashSet<(usize, usize)> = before
        .iter()
        .filter(|r| r.anonymous_writable)
        .map(|r| (r.start, r.end))
        .collect();
    for (k, r) in now.iter().enumerate() {
        if !r.anonymous_writable || old.contains(&(r.start, r.end)) {
            continue;
        }
        if k > 0 && now[k - 1].guard && now[k - 1].end == r.start {
            continue; // a thread's stack (its guard page right below it)
        }
        // a region that only grew (the heap, an arena): its new part
        let mut start = r.start;
        for o in before {
            if o.anonymous_writable && o.start == r.start && o.end < r.end {
                start = o.end;
            }
        }
        let size = r.end.saturating_sub(start);
        if size == 0 || size > max_region_bytes || out.bytes + size > max_total_bytes {
            continue;
        }
        match populate(start, size) {
            PopulateResult::Done => {
                out.regions += 1;
                out.bytes += size;
            }
            PopulateResult::Unsupported => {
                out.supported = false; // a kernel before 5.14
                break;
            }
            PopulateResult::Failed => {}
        }
    }
    out
}

/// The C++ defaults: 32 MiB per region, 64 MiB in all.
pub const MAX_REGION_BYTES: usize = 32 << 20;
pub const MAX_TOTAL_BYTES: usize = 64 << 20;

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
55d0-55d1 r-xp 00000000 08:01 1 /usr/bin/lynx
7f00-7f10 rw-p 00000000 00:00 0 
7f10-7f20 rw-p 00000000 00:00 0 [heap]
7f20-7f30 ---p 00000000 00:00 0 
7f30-7f40 rw-p 00000000 00:00 0 
7f40-7f50 rw-s 00000000 00:00 0 /dev/shm/x
7f50-7f60 r--p 00000000 08:01 2 /lib/x.so
";

    #[test]
    fn mappings_are_classified() {
        let m = parse_mappings(MAPS);
        assert_eq!(m.len(), 7);
        assert!(!m[0].anonymous_writable);
        assert!(m[1].anonymous_writable);
        assert!(m[2].anonymous_writable); // [heap]
        assert!(m[3].guard);
        assert!(m[4].anonymous_writable);
        assert!(!m[5].anonymous_writable); // shared, a file
        assert!(!m[6].anonymous_writable);
    }

    #[test]
    fn only_new_anonymous_memory_is_populated() {
        let before = parse_mappings(MAPS);
        let mut now = before.clone();
        now.push(Region { start: 0x8000, end: 0x9000, anonymous_writable: true, guard: false });
        // a stack: guard page then its rw region
        now.push(Region { start: 0x9000, end: 0x9100, guard: true, ..Default::default() });
        now.push(Region { start: 0x9100, end: 0x9200, anonymous_writable: true, guard: false });
        // a grown heap
        now[2].end = 0x7f28;
        let mut calls = Vec::new();
        let r = populate_new(&before, &now, &mut |start, size| {
            calls.push((start, size));
            PopulateResult::Done
        }, MAX_REGION_BYTES, MAX_TOTAL_BYTES);
        assert_eq!(calls, vec![(0x7f20, 8), (0x8000, 0x1000)]);
        assert_eq!(r.regions, 2);
        assert_eq!(r.bytes, 8 + 0x1000);
        assert!(r.supported);
    }

    #[test]
    fn caps_and_an_old_kernel() {
        let before = Vec::new();
        let now = parse_mappings(MAPS);
        let mut answered = 0;
        let r = populate_new(&before, &now, &mut |_, _| {
            answered += 1;
            PopulateResult::Unsupported
        }, MAX_REGION_BYTES, MAX_TOTAL_BYTES);
        assert!(!r.supported);
        assert_eq!(answered, 1);
        assert_eq!(r.regions, 0);
        // a region over the per-region cap is skipped
        let now = vec![Region { start: 0, end: MAX_REGION_BYTES + 1, anonymous_writable: true, guard: false }];
        let mut calls = 0;
        let r = populate_new(&[], &now, &mut |_, _| {
            calls += 1;
            PopulateResult::Done
        }, MAX_REGION_BYTES, MAX_TOTAL_BYTES);
        assert_eq!(calls, 0);
        assert_eq!(r.regions, 0);
    }
}
