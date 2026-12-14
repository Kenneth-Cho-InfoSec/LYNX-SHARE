//! Port of `src/core/PluginPicks.h` (round 190qi): the plugin lists' quality of life — Recent (the last plugins
//! the user picked, 8, newest first) and one row per plugin installed in several formats (VST3 › CLAP › VST2;
//! a right-click picks another). A project keeps the exact format it holds; only new picks are concerned.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const MAX_RECENT: usize = 8;

fn flag(name: &str) -> &'static Mutex<bool> {
    static RECENT: OnceLock<Mutex<bool>> = OnceLock::new();
    static ONE_ROW: OnceLock<Mutex<bool>> = OnceLock::new();
    match name {
        "recent" => RECENT.get_or_init(|| Mutex::new(true)),
        _ => ONE_ROW.get_or_init(|| Mutex::new(true)),
    }
}

/// Whether the Recent section of the pickers is shown (on by default).
pub fn recent_shown() -> bool {
    *flag("recent").lock().unwrap()
}
pub fn set_recent_shown(on: bool) {
    *flag("recent").lock().unwrap() = on;
}

/// Whether several formats of one plugin are one row (on by default).
pub fn one_row_per_plugin() -> bool {
    *flag("one_row").lock().unwrap()
}
pub fn set_one_row_per_plugin(on: bool) {
    *flag("one_row").lock().unwrap() = on;
}

/// `key` becomes the newest; an older copy of it goes, and the list keeps at most [`MAX_RECENT`] keys.
pub fn push_recent(mut list: Vec<String>, key: &str) -> Vec<String> {
    if key.is_empty() || key.contains('\n') {
        return list;
    }
    list.retain(|k| k != key);
    list.insert(0, key.to_string());
    list.truncate(MAX_RECENT);
    list
}

/// One key per line, newest first (empty lines and repeats skipped, at most [`MAX_RECENT`]).
pub fn parse_recent(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() || out.iter().any(|k| k == line) {
            continue;
        }
        out.push(line.to_string());
        if out.len() == MAX_RECENT {
            break;
        }
    }
    out
}

pub fn format_recent(keys: &[String]) -> String {
    let mut out = String::new();
    for k in keys {
        out.push_str(k);
        out.push('\n');
    }
    out
}

/// The preference among the formats of one plugin: VST3 (0) › CLAP (1) › VST2 ("VST", 2) › anything else (3).
pub fn format_rank(format: &str) -> i32 {
    let f = format.to_ascii_uppercase();
    match f.as_str() {
        "VST3" => 0,
        "CLAP" => 1,
        "VST" | "VST2" => 2,
        _ => 3,
    }
}

/// What makes two builds the same plugin: the name and vendor in lower-case letters and digits only
/// ("Pro-Q 3" = "ProQ3"; a VST2 build's "x64" suffix dropped), and the kind.
pub fn group_key(name: &str, vendor: &str, instrument: bool) -> String {
    let squash = |s: &str| -> String { s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect() };
    let mut n = squash(name);
    if n.len() > 3 && n.ends_with("x64") {
        n.truncate(n.len() - 3);
    }
    format!("{}|{}|{}", if instrument { "i" } else { "e" }, n, squash(vendor))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub instrument: bool,
}

/// The rows: each group lists its members (indices into the items) by format preference, then by index; the
/// groups in the order of their first member. Items whose format is not VST / VST3 / CLAP stay rows of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub members: Vec<usize>,
}

impl Group {
    pub fn preferred(&self) -> i32 {
        self.members.first().map(|m| *m as i32).unwrap_or(-1)
    }
}

/// (`merge` false: one row per build, as FL lists them; the one-row extra switched off)
pub fn group_by_format(items: &[Item]) -> Vec<Group> {
    group_by_format_with(items, one_row_per_plugin())
}

pub fn group_by_format_with(items: &[Item], merge: bool) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        if !merge || format_rank(&it.format) > 2 || it.name.is_empty() {
            groups.push(Group { members: vec![i] });
            continue;
        }
        let key = group_key(&it.name, &it.vendor, it.instrument);
        let Some(&gi) = by_key.get(&key) else {
            by_key.insert(key, groups.len());
            groups.push(Group { members: vec![i] });
            continue;
        };
        // one build per format (a second VST3 of the same name stays a row of its own)
        if groups[gi].members.iter().any(|&m| format_rank(&items[m].format) == format_rank(&it.format)) {
            groups.push(Group { members: vec![i] });
            continue;
        }
        groups[gi].members.push(i);
        groups[gi].members.sort_by_key(|&m| format_rank(&items[m].format));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, vendor: &str, format: &str, instrument: bool) -> Item {
        Item { name: name.into(), vendor: vendor.into(), format: format.into(), instrument }
    }

    // tests/Picker190qiTests.inc: picker190qi_recent_list
    #[test]
    fn recent_list() {
        let mut r: Vec<String> = Vec::new();
        r = push_recent(r, "a");
        r = push_recent(r, "b");
        r = push_recent(r, "a");
        assert_eq!(r, vec!["a".to_string(), "b".to_string()]);
        for i in 0..10 {
            r = push_recent(r, &format!("k{i}"));
        }
        assert_eq!(r.len(), MAX_RECENT);
        assert_eq!(r.first().unwrap(), "k9");
        assert_eq!(r.last().unwrap(), "k2");
        assert_eq!(push_recent(r.clone(), ""), r);
        assert_eq!(push_recent(r.clone(), "x\ny"), r);
        assert_eq!(parse_recent(&format_recent(&r)), r);
        assert_eq!(parse_recent("a\r\n\nb\na\n"), vec!["a".to_string(), "b".to_string()]);
        let many: String = (0..12).map(|i| format!("p{i}\n")).collect();
        assert_eq!(parse_recent(&many).len(), MAX_RECENT);
    }

    // tests/Picker190qiTests.inc: picker190qi_one_row_per_plugin_across_formats
    #[test]
    fn one_row_per_plugin_across_formats() {
        assert!(format_rank("VST3") < format_rank("CLAP"));
        assert!(format_rank("CLAP") < format_rank("VST"));
        assert_eq!(format_rank("vst"), format_rank("VST2"));
        assert!(format_rank("LV2") > format_rank("VST"));
        assert_eq!(group_key("Pro-Q 3", "FabFilter", false), group_key("Pro Q3", "fabfilter", false));
        assert_eq!(group_key("Serum x64", "Xfer Records", true), group_key("Serum", "Xfer Records", true));
        assert_ne!(group_key("Serum", "Xfer Records", true), group_key("Serum", "Xfer Records", false));
        assert_ne!(group_key("Pro-Q 3", "FabFilter", false), group_key("Pro-Q 3", "Other", false));

        let items = vec![
            item("Pro-Q 3", "FabFilter", "VST", false),
            item("Pro-Q 3", "FabFilter", "VST3", false),
            item("Vital", "Vital Audio", "VST3", true),
            item("Pro-Q 3", "FabFilter", "CLAP", false),
            item("Surge XT", "Surge Synth Team", "LV2", true),
            item("Surge XT", "Surge Synth Team", "CLAP", true),
            item("Pro-Q 3", "FabFilter", "VST3", false),
            item("", "", "VST3", false),
        ];
        let groups = group_by_format_with(&items, true);
        assert_eq!(groups.len(), 6);
        assert_eq!(groups[0].members, vec![1, 3, 0]);
        assert_eq!(groups[0].preferred(), 1);
        assert_eq!(groups[1].members, vec![2]);
        assert_eq!(groups[2].members, vec![4]);
        assert_eq!(groups[3].members, vec![5]);
        assert_eq!(groups[4].members, vec![6]);
        assert_eq!(groups[5].members, vec![7]);
        let mut seen: Vec<usize> = groups.iter().flat_map(|g| g.members.clone()).collect();
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(group_by_format_with(&[], true).is_empty());
        // unmerged: one row per build
        assert_eq!(group_by_format_with(&items, false).len(), items.len());
    }
}
