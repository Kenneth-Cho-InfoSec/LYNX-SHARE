//! Issue #200 (round 190ll): folders dropped from the system's file manager onto the Browser
//! join its folder list. Port of `core/UserFolders.h`.

// A path as the list compares it: no trailing separator (a drive root keeps its own), case folded
// where the file system ignores case.
pub fn key(path: &str, ignore_case: bool) -> String {
    let mut path = path.trim_matches([' ', '\t', '\r', '\n']).to_string();
    while path.len() > 1
        && (path.ends_with('/') || path.ends_with('\\'))
        && !(path.len() == 3 && path.as_bytes()[1] == b':')
    {
        path.pop();
    }
    if ignore_case {
        path = path.chars().map(|c| c.to_ascii_lowercase()).collect();
    }
    path
}

// Adds the folders of `dropped` (directories only: the caller filters) that the list does not have
// yet, in the order they were dropped; returns them. Blank lines of the list are dropped.
pub fn add(list: &mut Vec<String>, dropped: &[String], ignore_case: bool) -> Vec<String> {
    list.retain(|l| !l.trim_matches([' ', '\t', '\r', '\n']).is_empty());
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

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // issues190ll_200_dropped_folders_join_the_browser_list
    #[test]
    fn dropped_folders_join_the_browser_list() {
        let mut list = strings(&["/home/u/Samples", "", "  ", "/home/u/Loops/"]);
        let added = add(&mut list, &strings(&["/home/u/Drums", "/home/u/Samples/", "/home/u/Loops", "/home/u/Drums"]), false);
        assert_eq!(added, strings(&["/home/u/Drums"]));
        assert_eq!(list, strings(&["/home/u/Samples", "/home/u/Loops/", "/home/u/Drums"]));
        // Windows: the case and the separator do not make another folder; a drive root keeps its backslash
        let mut win = strings(&["C:\\Samples"]);
        assert!(add(&mut win, &strings(&["c:\\samples\\"]), true).is_empty());
        assert_eq!(add(&mut win, &strings(&["D:\\"]), true).first().unwrap(), "D:\\");
        assert!(key("D:\\", true) == "d:\\" && key("/", false) == "/");
        assert!(add(&mut win, &strings(&["D:\\"]), true).is_empty());
    }
}
