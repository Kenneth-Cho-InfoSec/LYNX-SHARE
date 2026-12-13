//! Port of the pure rules of `src/ui/QuickPick.cpp`: the database key of a built-in plugin, the Plugin database folder,
//! the entries written to it, and FL's first-character picking. The menus and the `AudioEngine` / `PluginHost` lookups
//! are the host.

use crate::export_catalog::Entry;
use lynx_core::song::EffectKind;
use std::path::{Path, PathBuf};

/// The formats of the built-in entries, by folder number.
pub const FORMATS: [&str; 3] = ["LYNX", "FL engines", "VFX"];

/// "lynx:fx:Facet EQ" -> "Facet EQ"; any other key is its own name.
pub fn builtin_name(key: &str) -> &str {
    key.strip_prefix("lynx:gen:").or_else(|| key.strip_prefix("lynx:fx:")).unwrap_or(key)
}

/// Documents/LYNX/Plugin database.
pub fn plugin_database_folder(documents: &Path) -> PathBuf {
    documents.join("LYNX").join("Plugin database")
}

/// One plugin as the database folder knows it (`plugindb::Plugin`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatabasePlugin {
    pub key: String,
    pub instrument: bool,
    pub builtin: bool,
    /// the own name (English for the built-ins, so the files do not change with the language)
    pub name: String,
    pub format: String,
    /// the folder the plugin categories put it in
    pub default_folder: Option<String>,
}

/// The database entry of a generator / effect entry: built-ins take their stripped name and format, installed
/// plugins their label and the format part of the detail. `default_folder` is the plugin catalog's placement.
pub fn database_plugin(
    key: &str,
    label: &str,
    detail: &str,
    folder: i32,
    instrument: bool,
    default_folder: impl FnOnce(&str, bool) -> Option<String>,
) -> DatabasePlugin {
    let builtin = folder != 3;
    let mut p = DatabasePlugin { key: key.to_owned(), instrument, builtin, ..DatabasePlugin::default() };
    if builtin {
        p.name = builtin_name(key).to_owned();
        p.format = FORMATS[folder.clamp(0, 2) as usize].to_owned();
        p.default_folder = default_folder(key, instrument);
    } else {
        p.name = label.to_owned();
        // the detail ends with " · <format>"
        p.format = detail.rsplit(" \u{b7} ").next().unwrap_or("").to_owned();
    }
    p
}

/// The database key of a mixer slot's effect.
pub fn effect_key(kind: EffectKind, plugin_id: Option<&str>, patcher_is_rack: bool, is_substitute: bool, effect_name: impl Fn(EffectKind) -> String) -> String {
    if kind == EffectKind::Plugin {
        return plugin_id.unwrap_or("").to_owned();
    }
    if kind == EffectKind::Patcher && patcher_is_rack {
        return "lynx:fx:Audio Effect Rack".to_owned();
    }
    if is_substitute {
        return String::new();
    }
    format!("lynx:fx:{}", effect_name(kind))
}

/// What a mixer slot shows: the Plugin database's name when the user renamed the plugin, else the slot's own name.
pub fn slot_name(host_name: Option<&str>, slot_name: &str) -> String {
    match host_name {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => slot_name.to_owned(),
    }
}

/// FL's menus: typing a character that starts exactly one of the picks runs it. Some(index) only then.
pub fn first_character_pick(labels: &[String], typed: char) -> Option<usize> {
    let upper = typed.to_ascii_uppercase();
    let found: Vec<usize> = labels
        .iter()
        .enumerate()
        .filter(|(_, l)| l.chars().next().is_some_and(|c| c.to_ascii_uppercase() == upper))
        .map(|(i, _)| i)
        .collect();
    (found.len() == 1).then(|| found[0])
}

/// The entries of the export catalog as database plugins (effects first, then generators, as the C++ adds them).
pub fn export_database_plugins(entries: &[Entry], default_folder: impl Fn(&str, bool) -> Option<String>) -> Vec<DatabasePlugin> {
    let mut out = Vec::new();
    for e in entries.iter().filter(|e| !e.instrument) {
        let key = format!("lynx:fx:{}", e.name.trim_start_matches("LYNX "));
        out.push(DatabasePlugin {
            key,
            instrument: false,
            builtin: true,
            name: e.name.clone(),
            format: FORMATS[0].to_owned(),
            default_folder: default_folder(&e.name, false),
        });
    }
    for e in entries.iter().filter(|e| e.instrument) {
        let key = format!("lynx:gen:{}", e.name.trim_start_matches("LYNX "));
        out.push(DatabasePlugin {
            key,
            instrument: true,
            builtin: true,
            name: e.name.clone(),
            format: FORMATS[0].to_owned(),
            default_folder: default_folder(&e.name, true),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_catalog::catalog;

    #[test]
    fn names_and_folders() {
        assert_eq!(builtin_name("lynx:fx:Facet EQ"), "Facet EQ");
        assert_eq!(builtin_name("lynx:gen:DX10"), "DX10");
        assert_eq!(builtin_name("VST3|x"), "VST3|x");
        assert_eq!(plugin_database_folder(Path::new("/home/u/Documents")), PathBuf::from("/home/u/Documents/LYNX/Plugin database"));
    }

    #[test]
    fn database_entries() {
        let p = database_plugin("lynx:fx:Facet EQ", "Facet EQ", "built-in", 0, false, |k, _| Some(format!("Stock|{k}")));
        assert!(p.builtin && !p.instrument);
        assert_eq!(p.name, "Facet EQ");
        assert_eq!(p.format, "LYNX");
        assert_eq!(p.default_folder.as_deref(), Some("Stock|lynx:fx:Facet EQ"));
        let p = database_plugin("id", "My Synth", "Vendor \u{b7} VST3", 3, true, |_, _| None);
        assert!(!p.builtin && p.instrument);
        assert_eq!(p.name, "My Synth");
        assert_eq!(p.format, "VST3");
        assert_eq!(p.default_folder, None);
        // the format is clamped to the three names
        assert_eq!(database_plugin("k", "", "", 9, false, |_, _| None).format, "VFX");
        assert_eq!(database_plugin("k", "", "", -1, false, |_, _| None).format, "LYNX");
    }

    #[test]
    fn effect_keys_and_slot_names() {
        let name = |k: EffectKind| format!("{k:?}");
        assert_eq!(effect_key(EffectKind::Plugin, Some("VST3|x"), false, false, name), "VST3|x");
        assert_eq!(effect_key(EffectKind::Plugin, None, false, false, name), "");
        assert_eq!(effect_key(EffectKind::Patcher, None, true, false, name), "lynx:fx:Audio Effect Rack");
        assert_eq!(effect_key(EffectKind::Patcher, None, false, false, name), "lynx:fx:Patcher");
        assert_eq!(effect_key(EffectKind::Eq, None, false, true, name), "");
        assert_eq!(effect_key(EffectKind::Eq, None, false, false, name), "lynx:fx:Eq");
        assert_eq!(slot_name(Some("1_EQ"), "Fruity Parametric EQ 2"), "1_EQ");
        assert_eq!(slot_name(Some(""), "Fruity Parametric EQ 2"), "Fruity Parametric EQ 2");
        assert_eq!(slot_name(None, "Fruity Parametric EQ 2"), "Fruity Parametric EQ 2");
    }

    #[test]
    fn first_character_picking() {
        let labels = vec!["EQ".to_owned(), "Effector".to_owned(), "Reverb".to_owned()];
        assert_eq!(first_character_pick(&labels, 'r'), Some(2));
        assert_eq!(first_character_pick(&labels, 'R'), Some(2));
        assert_eq!(first_character_pick(&labels, 'e'), None); // two
        assert_eq!(first_character_pick(&labels, 'z'), None);
    }

    #[test]
    fn the_export_catalog_becomes_database_entries() {
        let entries = catalog().unwrap();
        let plugins = export_database_plugins(entries, |_, instrument| Some(if instrument { "Generators" } else { "Effects" }.to_owned()));
        assert_eq!(plugins.len(), entries.len());
        assert!(plugins.iter().all(|p| p.builtin && !p.key.is_empty()));
        assert_eq!(plugins.iter().filter(|p| p.instrument).count(), entries.iter().filter(|e| e.instrument).count());
        let fm = plugins.iter().find(|p| p.name == "LYNX FM10").unwrap();
        assert_eq!((fm.key.as_str(), fm.instrument), ("lynx:gen:FM10", true));
        let mut keys: Vec<&str> = plugins.iter().map(|p| p.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), plugins.len());
    }
}
