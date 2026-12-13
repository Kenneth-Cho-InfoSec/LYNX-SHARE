//! Sorting files by a time read from disk. Port of `src/engine/FileSort.h` (the sort-once rule is
//! `core/SortOnce.h`): each file's time is read once, then the sort runs on those copies.

use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    AccessTime,
    ModificationTime,
}

fn millis(time: Option<SystemTime>) -> i64 {
    time.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(i64::MIN)
}

/// Oldest first (`newest_first`: the other way). Ties keep the path order, so the result is
/// deterministic.
pub fn by_time(files: &mut [PathBuf], by: By, newest_first: bool) {
    let mut keyed: Vec<(i64, PathBuf)> = files
        .iter()
        .map(|f| {
            let meta = std::fs::metadata(f).ok();
            let time = meta.as_ref().map(|m| match by {
                By::AccessTime => m.accessed().ok(),
                By::ModificationTime => m.modified().ok(),
            });
            (millis(time.flatten()), f.clone())
        })
        .collect();
    keyed.sort_by(|a, b| {
        let order = a.0.cmp(&b.0);
        let order = if newest_first { order.reverse() } else { order };
        order.then_with(|| a.1.cmp(&b.1))
    });
    for (slot, (_, path)) in files.iter_mut().zip(keyed) {
        *slot = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_by_a_time_read_once() {
        let dir = std::env::temp_dir().join(format!("lynx-filesort-{}", crate::remote_files::random_token().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let b = dir.join("b.wav");
        let a = dir.join("a.wav");
        std::fs::write(&b, b"b").unwrap();
        std::fs::write(&a, b"a").unwrap();
        // same timestamp: the tie keeps the path order
        let same = std::fs::metadata(&a).unwrap().modified().unwrap();
        let file = std::fs::File::options().write(true).open(&b).unwrap();
        file.set_modified(same + std::time::Duration::from_secs(10)).unwrap();

        let mut files = vec![b.clone(), a.clone()];
        by_time(&mut files, By::ModificationTime, false);
        assert_eq!(files, vec![a.clone(), b.clone()]);
        let mut files = vec![a.clone(), b.clone()];
        by_time(&mut files, By::ModificationTime, true);
        assert_eq!(files, vec![b, a]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
