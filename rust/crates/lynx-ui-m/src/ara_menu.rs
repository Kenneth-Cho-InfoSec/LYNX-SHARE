//! Port of the menu rules of `src/ui/AraMenu.cpp`: when ARA editing is offered, which items the clip menu has, and
//! which VST3 files are worth rescanning for ARA.
//!
//! The ARA host, the plugin instances and the JUCE menu are the host's. The song-side ARA rules (`effectiveLink`,
//! `araInsertSlot`, `routedAudioClipChannels`, ...) are ported in `lynx-plugin-c`.

/// The ARA class category's text in a VST3 module.
pub const ARA_FACTORY_CLASS: &str = "ARA Main Factory Class";

/// Whether a plugin binary names VST3's ARA class category (`declaresAra`).
pub fn declares_ara(binary: &[u8]) -> bool {
    binary.windows(ARA_FACTORY_CLASS.len()).any(|w| w == ARA_FACTORY_CLASS.as_bytes())
}

/// The per-architecture folder inside a VST3 bundle.
pub fn bundle_arch(windows: bool, mac: bool, aarch64: bool) -> &'static str {
    if windows {
        "x86_64-win"
    } else if mac {
        "MacOS"
    } else if aarch64 {
        "aarch64-linux"
    } else {
        "x86_64-linux"
    }
}

/// `openEditor`: a valid clip index (and then the channel's link and host decide).
pub fn editor_clip_valid(clip_index: i32, playlist_len: usize) -> bool {
    clip_index >= 0 && (clip_index as usize) < playlist_len
}

/// `isAraSlot`: ARA is available and this is the insert's ARA slot.
pub fn is_ara_slot(available: bool, slot: i32, ara_slot: i32) -> bool {
    available && slot >= 0 && ara_slot == slot
}

/// `araByDefault`: a new ARA-capable plugin on a mixer insert with routed audio clips, when the insert has no ARA
/// slot yet.
pub fn ara_by_default(available: bool, track: i32, plugin_id_empty: bool, is_ara: bool, routed_channels: i32, ara_insert_slot: i32) -> bool {
    available && track > 0 && !plugin_id_empty && is_ara && routed_channels > 0 && ara_insert_slot < 0
}

/// One item of the clip's ARA menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AraItem {
    pub text: String,
    pub enabled: bool,
    pub ticked: bool,
}

impl AraItem {
    fn item(text: impl Into<String>) -> Self {
        Self { text: text.into(), enabled: true, ticked: false }
    }
    fn disabled(text: impl Into<String>) -> Self {
        Self { text: text.into(), enabled: false, ticked: false }
    }
}

/// The clip's ARA menu (`forClip`): empty for no clip or a non-audio channel; otherwise the plugins, the insert or
/// channel editing in use, and "Find ARA plugins".
pub fn clip_menu(
    valid_clip: bool,
    audio_clip_channel: bool,
    available: bool,
    plugins: &[(String, bool)],
    via_insert: Option<&str>,
    mixer_track: i32,
    channel_ara: Option<&str>,
) -> Vec<AraItem> {
    if !valid_clip || !audio_clip_channel {
        return Vec::new();
    }
    if !available {
        return vec![AraItem::disabled("This build has no ARA hosting")];
    }
    let mut menu: Vec<AraItem> = plugins
        .iter()
        .map(|(name, on)| AraItem { text: name.clone(), enabled: true, ticked: *on })
        .collect();
    if plugins.is_empty() {
        menu.push(AraItem::disabled("No ARA plugin found"));
    }
    menu.push(AraItem { text: String::new(), enabled: false, ticked: false }); // separator
    if let Some(name) = via_insert {
        menu.push(AraItem { text: format!("Edited in {name} on mixer track {mixer_track} (ARA insert)"), enabled: false, ticked: true });
        menu.push(AraItem::item(format!("Open {name} editor")));
    }
    if let Some(name) = channel_ara {
        menu.push(AraItem::item(format!("Open {name} editor")));
        menu.push(AraItem::item(format!("Stop editing in {name}")));
    }
    menu.push(AraItem::item("Find ARA plugins"));
    menu
}

/// A scanned plugin type, for the ARA rescan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginType {
    pub format: String,
    pub file: String,
    pub is_ara: bool,
}

/// The VST3 files to rescan: not ARA yet, unique, and naming the ARA class (`findAraPlugins`'s loop).
pub fn ara_rescan_files(types: &[PluginType], declares: impl Fn(&PluginType) -> bool) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for t in types {
        if t.format == "VST3" && !t.is_ara && !files.contains(&t.file) && declares(t) {
            files.push(t.file.clone());
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binary_declares_ara_by_its_class_text() {
        assert!(declares_ara(b"...ARA Main Factory Class..."));
        assert!(!declares_ara(b"plain vst3"));
        assert!(!declares_ara(b"ARA Main Factory"));
        assert_eq!(bundle_arch(true, false, false), "x86_64-win");
        assert_eq!(bundle_arch(false, true, false), "MacOS");
        assert_eq!(bundle_arch(false, false, true), "aarch64-linux");
        assert_eq!(bundle_arch(false, false, false), "x86_64-linux");
    }

    #[test]
    fn slots_and_defaults() {
        assert!(editor_clip_valid(0, 1) && !editor_clip_valid(1, 1) && !editor_clip_valid(-1, 1));
        assert!(is_ara_slot(true, 2, 2) && !is_ara_slot(false, 2, 2) && !is_ara_slot(true, -1, -1));
        assert!(ara_by_default(true, 1, false, true, 2, -1));
        assert!(!ara_by_default(false, 1, false, true, 2, -1));
        assert!(!ara_by_default(true, 0, false, true, 2, -1)); // the Master
        assert!(!ara_by_default(true, 1, true, true, 2, -1));
        assert!(!ara_by_default(true, 1, false, false, 2, -1));
        assert!(!ara_by_default(true, 1, false, true, 0, -1));
        assert!(!ara_by_default(true, 1, false, true, 2, 0));
    }

    #[test]
    fn the_clip_menu() {
        assert!(clip_menu(false, true, true, &[], None, 0, None).is_empty());
        assert!(clip_menu(true, false, true, &[], None, 0, None).is_empty());
        assert_eq!(
            clip_menu(true, true, false, &[], None, 0, None),
            vec![AraItem::disabled("This build has no ARA hosting")]
        );
        let plugins = [("Melodyne".to_string(), true), ("Vocal".to_string(), false)];
        let menu = clip_menu(true, true, true, &plugins, Some("Melodyne"), 1, Some("Vocal"));
        assert_eq!(menu[0], AraItem { text: "Melodyne".into(), enabled: true, ticked: true });
        assert!(menu.iter().any(|i| i.text == "Edited in Melodyne on mixer track 1 (ARA insert)"));
        assert!(menu.iter().any(|i| i.text == "Open Vocal editor"));
        assert!(menu.iter().any(|i| i.text == "Stop editing in Vocal"));
        assert_eq!(menu.last().unwrap().text, "Find ARA plugins");
        assert!(clip_menu(true, true, true, &[], None, 0, None).iter().any(|i| i.text == "No ARA plugin found"));
    }

    #[test]
    fn rescan_lists_unique_vst3_files_that_name_ara() {
        let t = |file: &str, is_ara: bool, format: &str| PluginType { file: file.into(), is_ara, format: format.into() };
        let types = [
            t("a.vst3", false, "VST3"),
            t("a.vst3", false, "VST3"),
            t("b.vst3", true, "VST3"),
            t("c.vst3", false, "VST3"),
            t("d.dll", false, "VST2"),
            t("e.vst3", false, "VST3"),
        ];
        let files = ara_rescan_files(&types, |p| p.file != "e.vst3");
        assert_eq!(files, vec!["a.vst3", "c.vst3"]);
    }

    /// `declaresAra` (std::search): the exact class text, anywhere, case-sensitively; a truncated one is no
    /// match. The bundle folder picks the first architecture that applies.
    #[test]
    fn the_class_text_is_exact_and_at_any_offset() {
        let needle = ARA_FACTORY_CLASS.as_bytes();
        assert!(declares_ara(needle));
        assert!(declares_ara(&[needle, b"tail"].concat()));
        assert!(declares_ara(&[b"head", needle].concat()));
        assert!(!declares_ara(b""));
        assert!(!declares_ara(&needle[..needle.len() - 1]));
        assert!(!declares_ara(b"ara main factory class"));
        assert_eq!(bundle_arch(true, true, true), "x86_64-win");
        assert_eq!(bundle_arch(false, true, true), "MacOS");
    }

    /// The insert / default checks at their edges: a clip index exactly at the end is out, slot 0 is an ARA
    /// slot, and any negative ARA insert slot counts as "none".
    #[test]
    fn slot_and_default_edges() {
        assert!(!editor_clip_valid(0, 0));
        assert!(editor_clip_valid(0, 1) && editor_clip_valid(1, 2));
        assert!(!editor_clip_valid(2, 2) && !editor_clip_valid(i32::MAX, 2));
        assert!(is_ara_slot(true, 0, 0));
        assert!(!is_ara_slot(true, 0, 1));
        assert!(!is_ara_slot(true, -1, -1)); // no slot is no ARA slot
        assert!(ara_by_default(true, 1, false, true, 1, -2)); // any negative slot: no ARA insert yet
        assert!(!ara_by_default(true, 0, false, true, 1, -2)); // the Master
        assert!(!ara_by_default(true, -1, false, true, 1, -2));
    }

    /// `forClip`'s order and shapes: plugins, separator, insert lines, channel lines, then Find.
    #[test]
    fn clip_menu_order_and_shapes() {
        let empty = clip_menu(true, true, true, &[], None, 0, None);
        assert_eq!(empty.len(), 3);
        assert_eq!(empty[0], AraItem::disabled("No ARA plugin found"));
        assert_eq!(empty[1], AraItem { text: String::new(), enabled: false, ticked: false });
        assert_eq!(empty[2], AraItem::item("Find ARA plugins"));

        // no hosting: only the notice, even when plugins were passed
        let plugins = [("Melodyne".to_string(), true)];
        assert_eq!(clip_menu(true, true, false, &plugins, None, 0, None), vec![AraItem::disabled("This build has no ARA hosting")]);

        let menu = clip_menu(true, true, true, &plugins, Some("Melodyne"), 3, Some("Melodyne"));
        let texts: Vec<&str> = menu.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Melodyne",
                "",
                "Edited in Melodyne on mixer track 3 (ARA insert)",
                "Open Melodyne editor",
                "Open Melodyne editor",
                "Stop editing in Melodyne",
                "Find ARA plugins",
            ]
        );
        assert_eq!(menu[0], AraItem { text: "Melodyne".into(), enabled: true, ticked: true });
        assert_eq!(menu[2], AraItem { text: "Edited in Melodyne on mixer track 3 (ARA insert)".into(), enabled: false, ticked: true });
    }

    /// `findAraPlugins`: an already-ARA type is skipped but does not hide a later non-ARA type of the same file;
    /// the format name is exact, and a declaration is needed.
    #[test]
    fn rescan_rules_are_exact() {
        let t = |file: &str, is_ara: bool, format: &str| PluginType { file: file.into(), is_ara, format: format.into() };
        let types = [
            t("a.vst3", true, "VST3"),
            t("a.vst3", false, "VST3"),
            t("b.vst3", false, "vst3"),
            t("c.vst3", false, "VST3"),
            t("c.vst3", false, "VST3"),
        ];
        assert_eq!(ara_rescan_files(&types, |_| true), vec!["a.vst3", "c.vst3"]);
        assert_eq!(ara_rescan_files(&[t("d.vst3", false, "VST3")], |_| false), Vec::<String>::new());
        assert!(ara_rescan_files(&[], |_| true).is_empty());
    }
}
