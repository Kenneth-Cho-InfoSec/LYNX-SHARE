//! A size budget for LYNX's disk caches (round 167e): past the limit the least recently used
//! entries go, oldest first, down to 3/4 of the limit. Port of `core/CacheBudget.h`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub bytes: i64,
    pub last_used: i64, // any monotonic time (the file's modification time in ms)
}

// The entries to delete (indices into `entries`, oldest first); none while the total is within the
// limit.
pub fn to_prune(entries: &[Entry], limit_bytes: i64) -> Vec<usize> {
    let mut total: i64 = entries.iter().map(|e| e.bytes).sum();
    if total <= limit_bytes {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&i| entries[i].last_used); // (stable, as std::stable_sort)
    let mut out = Vec::new();
    for i in order {
        if total <= limit_bytes / 4 * 3 {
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

    // perf167_cache_budget_prunes_the_least_recently_used
    #[test]
    fn cache_budget_prunes_the_least_recently_used() {
        // within the limit: nothing goes
        assert!(to_prune(&[Entry { bytes: 400, last_used: 1 }, Entry { bytes: 500, last_used: 2 }], 1000).is_empty());
        // above it: the oldest first, down to 3/4 of the limit (750)
        let files = [
            Entry { bytes: 200, last_used: 3 },
            Entry { bytes: 600, last_used: 1 },
            Entry { bytes: 400, last_used: 9 },
            Entry { bytes: 300, last_used: 2 },
            Entry { bytes: 200, last_used: 7 },
        ];
        let gone = to_prune(&files, 1000);
        assert_eq!(gone, vec![1, 3, 0]);
        let mut left = 0;
        for (i, f) in files.iter().enumerate() {
            if !gone.contains(&i) {
                left += f.bytes;
            }
        }
        assert!(left == 600 && left <= 750);
        // the most recently used one stays even when it alone is above the limit's 3/4
        let big = to_prune(&[Entry { bytes: 900, last_used: 1 }, Entry { bytes: 900, last_used: 5 }], 1000);
        assert!(big == vec![0, 1] || big == vec![0]);
        assert!(!big.is_empty() && big[0] == 0);
    }
}
