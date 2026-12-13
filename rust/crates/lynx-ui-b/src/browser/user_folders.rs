//! Port of the user folder list rules of `src/core/UserFolders.h`: the folders dropped on the Browser.

/// A path as the list compares it: no trailing separator (a drive root keeps its own), case folded where the file
/// system ignores case.
pub fn key(path: &str, ignore_case: bool) -> String {
    let mut path = path.trim_matches([' ', '\t', '\r', '\n']).to_string();
    while path.len() > 1
        && (path.ends_with('/') || path.ends_with('\\'))
        && !(path.len() == 3 && path.as_bytes()[1] == b':')
    {
        path.pop();
    }
    if ignore_case {
        path.make_ascii_lowercase();
    }
    path
}

/// Adds the folders of `dropped` that the list does not have yet, in the order they were dropped; returns them.
/// Blank lines of the list are dropped.
pub fn add(list: &mut Vec<String>, dropped: &[String], ignore_case: bool) -> Vec<String> {
    list.retain(|l| !l.trim().is_empty());
    let mut added = Vec::new();
    for path in dropped {
        if path.is_empty() {
            continue;
        }
        let k = key(path, ignore_case);
        if list.iter().any(|l| key(l, ignore_case) == k) {
            continue;
        }
        let stored = key(path, false);
        list.push(stored.clone());
        added.push(stored);
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190llTests.inc
    #[test]
    fn issues190ll_user_folders() {
        let mut list = vec!["/home/u/Samples".to_string(), "/home/u/Loops/".to_string()];
        let added = add(
            &mut list,
            &["/home/u/Drums", "/home/u/Samples/", "/home/u/Loops", "/home/u/Drums"].map(String::from),
            false,
        );
        assert_eq!(added, vec!["/home/u/Drums"]);
        assert_eq!(list, vec!["/home/u/Samples", "/home/u/Loops/", "/home/u/Drums"]);
        let mut win = vec!["C:\\Samples".to_string()];
        assert!(add(&mut win, &["c:\\samples\\".to_string()], true).is_empty());
        assert_eq!(add(&mut win, &["D:\\".to_string()], true).first().unwrap(), "D:\\");
        assert_eq!(key("D:\\", true), "d:\\");
        assert_eq!(key("/", false), "/");
        assert!(add(&mut win, &["D:\\".to_string()], true).is_empty());
    }
}
