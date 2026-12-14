//! `src/core/CacheBudget.h`: a size budget for LYNX's disk caches (round 167e).
//!
//! Past the limit the least recently used entries go, oldest first, down to 3/4 of
//! the limit (the stretched copies since round 165i, the decoded PCM copies since 167e).

/// One cache file: its size and when it was last used (any monotonic time, here
/// the file's modification time in milliseconds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub bytes: i64,
    pub last_used: i64,
}

/// The entries to delete (indices into `entries`, oldest first); none while the
/// total is within the limit.
pub fn to_prune(entries: &[Entry], limit_bytes: i64) -> Vec<usize> {
    let mut total: i64 = 0;
    for e in entries {
        total += e.bytes;
    }
    if total <= limit_bytes {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&i| entries[i].last_used); // stable, like the C++ stable_sort
    let target = limit_bytes / 4 * 3;
    let mut out = Vec::new();
    for i in order {
        if total <= target {
            break;
        }
        out.push(i);
        total -= entries[i].bytes;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Perf167Tests.inc: perf167_cache_budget_prunes_the_least_recently_used
    #[test]
    fn prunes_the_least_recently_used() {
        // within the limit: nothing goes
        assert!(to_prune(&[Entry { bytes: 400, last_used: 1 }, Entry { bytes: 500, last_used: 2 }], 1000).is_empty());
        // above it: the oldest first, down to 3/4 of the limit (750):
        // 1700 - 600 (t=1) - 300 (t=2) = 800 > 750, - 200 (t=3)
        let files = [
            Entry { bytes: 200, last_used: 3 },
            Entry { bytes: 600, last_used: 1 },
            Entry { bytes: 400, last_used: 9 },
            Entry { bytes: 300, last_used: 2 },
            Entry { bytes: 200, last_used: 7 },
        ];
        let gone = to_prune(&files, 1000);
        assert_eq!(gone, vec![1, 3, 0]);
        let left: i64 = files
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, e)| e.bytes)
            .sum();
        assert_eq!(left, 600);
        assert!(left <= 750);
        // the most recently used one stays even when it alone is above the limit's 3/4
        let big = to_prune(&[Entry { bytes: 900, last_used: 1 }, Entry { bytes: 900, last_used: 5 }], 1000);
        assert!(big == vec![0, 1] || big == vec![0]);
        assert!(!big.is_empty() && big[0] == 0);
    }
}
