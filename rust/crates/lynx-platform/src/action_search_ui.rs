//! Port of the JUCE-free logic of `src/ui/ActionSearch.cpp`: the command palette's rows from a menu, English
//! menu paths, the recent list and the footer's key parts. The overlay widget itself is JUCE.

use crate::action_search::{Entry, Kind};
use crate::i18n;

/// The English path of a shown menu path ("Datei > Exportieren" -> "File > Export"): each part through the
/// translation table backwards, mnemonic markers removed.
pub fn english_menu_path(shown_path: &str) -> String {
    let mut parts: Vec<String> = shown_path.split(" > ").map(|p| p.to_owned()).collect();
    for part in &mut parts {
        *part = part.trim().to_owned();
        let mut key = i18n::english(part);
        if key == *part && part.contains('&') {
            // (a menu mnemonic's marker: the key has none)
            key = i18n::english(&part.replace('&', ""));
        }
        *part = key;
    }
    parts.join(" > ")
}

/// A `juce::PopupMenu` item as data.
#[derive(Clone, Debug, Default)]
pub struct MenuItem {
    pub text: String,
    pub shortcut_key_description: String,
    pub is_section_header: bool,
    pub is_separator: bool,
    pub is_enabled: bool,
    pub is_ticked: bool,
    /// `item.action` is set
    pub has_action: bool,
    pub has_custom_component: bool,
    pub sub_menu: Option<Vec<MenuItem>>,
    /// an opaque id the caller runs the action by
    pub action: usize,
}

/// One palette row: what it shows and what Enter does.
#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub entry: Entry,
    pub action: Option<usize>,
}

/// The items of `menu` (its submenus too) as palette items: "File > Export > MP3 file...", their shortcut text,
/// ticked = "on", greyed when disabled. Items without an action, headers and separators are left out; so are the items
/// under a section heading named `skip_section`.
pub fn add_menu_items(out: &mut Vec<PaletteItem>, menu: &[MenuItem], path: &str, skip_section: &str) {
    let mut skipping = false;
    for item in menu {
        if item.is_section_header {
            skipping = !skip_section.is_empty() && item.text == skip_section;
            continue;
        }
        if item.is_separator {
            skipping = false;
            continue;
        }
        if skipping {
            continue;
        }
        let mut text = item.text.clone();
        let mut keys_text = item.shortcut_key_description.clone();
        if let Some(tab) = text.find('\t') {
            keys_text = text[tab + 1..].trim().to_owned();
            text.truncate(tab);
        }
        let text = text.trim().to_owned();
        if text.is_empty() {
            continue;
        }
        if let Some(sub) = &item.sub_menu {
            add_menu_items(out, sub, &format!("{path} > {text}"), skip_section);
            continue;
        }
        if !item.has_action || item.has_custom_component {
            continue;
        }
        let mut entry = Entry {
            kind: Kind::Menu,
            // the id is the item's English path, so a pin or a recent entry outlives a change of language
            id: format!("menu:{}", english_menu_path(&format!("{path} > {text}"))),
            text: text.clone(),
            english: i18n::english(&text),
            where_: path.to_owned(),
            keys: keys_text,
            enabled: item.is_enabled,
            ..Entry::default()
        };
        if item.is_ticked {
            entry.state = i18n::tr("on");
        }
        out.push(PaletteItem { entry, action: Some(item.action) });
    }
}

/// The recent ids kept in a file's text: one per line, trimmed, blank lines skipped, at most 20.
pub fn load_recent_ids(text: &str) -> Vec<String> {
    let mut v = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.is_empty() && v.len() < 20 {
            v.push(line.to_owned());
        }
    }
    v
}

/// The recent list's file text: one id per line.
pub fn recent_ids_text(ids: &[String]) -> String {
    let mut out = String::new();
    for id in ids {
        out += id;
        out.push('\n');
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPart {
    pub text: String,
    pub key: bool,
}

/// The footer's keys line: words and key caps in the translation's order ({0} {1} {2} are the caps).
pub fn split_key_parts(template: &str, keys_text: &[String; 3]) -> Vec<KeyPart> {
    let mut parts = Vec::new();
    let mut rest = template.to_owned();
    while !rest.is_empty() {
        let open = rest.find('{');
        let close = open.and_then(|open| rest[open..].find('}').map(|c| open + c));
        let n: i64 = match (open, close) {
            (Some(open), Some(close)) if close > open + 1 => rest[open + 1..close].trim().parse().unwrap_or(-1),
            _ => -1,
        };
        let (Some(open), Some(close)) = (open, close) else {
            parts.push(KeyPart { text: rest, key: false });
            break;
        };
        if !(0..=2).contains(&n) {
            parts.push(KeyPart { text: rest, key: false });
            break;
        }
        if open > 0 {
            parts.push(KeyPart { text: rest[..open].to_owned(), key: false });
        }
        parts.push(KeyPart { text: keys_text[n as usize].clone(), key: true });
        rest = rest[close + 1..].to_owned();
    }
    parts
}

/// "1 item" / "{0} items".
pub fn count_text(count: usize) -> String {
    if count == 1 {
        i18n::tr("1 item")
    } else {
        i18n::tr_args("{0} items", &[&count.to_string()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_paths() {
        assert_eq!(english_menu_path("File > Export > MP3 file..."), "File > Export > MP3 file...");
        assert_eq!(english_menu_path("  File  >  Export  "), "File > Export");
    }

    #[test]
    fn menu_rows() {
        let menu = vec![
            MenuItem { text: "File".into(), is_section_header: true, ..MenuItem::default() },
            MenuItem { text: "New\tCtrl+N".into(), has_action: true, action: 1, is_enabled: true, ..MenuItem::default() },
            MenuItem { text: "Open".into(), has_action: true, action: 2, is_enabled: false, ..MenuItem::default() },
            MenuItem { is_separator: true, ..MenuItem::default() },
            MenuItem {
                text: "Export".into(),
                sub_menu: Some(vec![MenuItem { text: "MP3 file...".into(), has_action: true, action: 3, is_ticked: true, ..MenuItem::default() }]),
                ..MenuItem::default()
            },
            MenuItem { text: "Header only".into(), ..MenuItem::default() },
            MenuItem { text: "Custom".into(), has_action: true, has_custom_component: true, ..MenuItem::default() },
        ];
        let mut out = Vec::new();
        add_menu_items(&mut out, &menu, "File", "");
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].entry.text, "New");
        assert_eq!(out[0].entry.keys, "Ctrl+N");
        assert!(out[0].entry.enabled);
        assert!(!out[1].entry.enabled);
        assert_eq!(out[2].entry.id, "menu:File > Export > MP3 file...");
        assert_eq!(out[2].entry.where_, "File > Export");
        assert_eq!(out[2].entry.state, i18n::tr("on"));
        // skip a section's items
        let sectioned = vec![
            MenuItem { text: "Recent".into(), is_section_header: true, ..MenuItem::default() },
            MenuItem { text: "a".into(), has_action: true, ..MenuItem::default() },
            MenuItem { is_separator: true, ..MenuItem::default() },
            MenuItem { text: "b".into(), has_action: true, ..MenuItem::default() },
        ];
        let mut out = Vec::new();
        add_menu_items(&mut out, &sectioned, "", "Recent");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].entry.text, "b");
    }

    #[test]
    fn recent_ids() {
        let ids = load_recent_ids(" a \n\n b\r\n c \n");
        assert_eq!(ids, vec!["a", "b", "c"]);
        assert_eq!(recent_ids_text(&ids), "a\nb\nc\n");
        let many: String = (0..30).map(|i| format!("id{i}\n")).collect();
        assert_eq!(load_recent_ids(&many).len(), 20);
    }

    #[test]
    fn footer_parts() {
        let keys = ["↑ / ↓".to_owned(), "↩".to_owned(), "⎋".to_owned()];
        let parts = split_key_parts("Pick: {0}   Run: {1}   Close: {2}", &keys);
        assert_eq!(
            parts,
            vec![
                KeyPart { text: "Pick: ".into(), key: false },
                KeyPart { text: "↑ / ↓".into(), key: true },
                KeyPart { text: "   Run: ".into(), key: false },
                KeyPart { text: "↩".into(), key: true },
                KeyPart { text: "   Close: ".into(), key: false },
                KeyPart { text: "⎋".into(), key: true },
            ]
        );
        // a placeholder out of range: the rest as text
        let parts = split_key_parts("x {3} y", &keys);
        assert_eq!(parts, vec![KeyPart { text: "x {3} y".into(), key: false }]);
        assert_eq!(split_key_parts("", &keys), Vec::new());
        assert_eq!(count_text(1), i18n::tr("1 item"));
        assert_eq!(count_text(2), i18n::tr_args("{0} items", &["2"]));
    }
}
