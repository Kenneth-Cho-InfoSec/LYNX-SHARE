//! Port of `src/engine/FileSort.h` (issue #12's crash): sorting files by a time read from the disk. The times are
//! read once per file and the sort runs on those copies (`lynx_core::sortonce::by_key`); ties keep the path order.

/// Which file time `by_time` sorts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    AccessTime,
    ModificationTime,
}

/// Oldest first (`newest_first`: the other way); ties keep the path order, so the result is deterministic.
/// `access_ms` / `mod_ms` / `path` read the item's times and full path name (called once per item per key).
pub fn by_time<Item: Clone>(
    files: &mut [Item],
    by: By,
    newest_first: bool,
    access_ms: impl Fn(&Item) -> i64,
    mod_ms: impl Fn(&Item) -> i64,
    path: impl Fn(&Item) -> String,
) {
    let key = match by {
        By::AccessTime => &access_ms as &dyn Fn(&Item) -> i64,
        By::ModificationTime => &mod_ms,
    };
    lynx_core::sortonce::by_key(files, key, |a, b| path(a) < path(b), newest_first);
}
