//! Translation of the first three cases of `tests/Browser190vhTests.inc`, against the public
//! Browser view (`lynx-ui-b`) and the single sample-extension list (`lynx-core`).
//! Skipped: `browser190vh_the_simple_folder_plan_keeps_m4a_and_aac_audio` —
//! `simpletracks::folderPlan` has no Rust port yet. The wildcard/extension-list equality in the
//! third case is also pinned by `lynx-core`'s `samplefiles` unit tests.

use std::collections::BTreeSet;

use lynx_core::samplefiles::{is_sample_extension, sample_file_extension_list, sample_file_wildcard, SAMPLE_FILE_EXTENSIONS};
use lynx_ui_b::browser::view::{listed, type_chosen, type_groups, ContentFilter};

#[test]
fn browser190vh_the_browser_lists_every_sample_extension_including_m4a_and_aac() {
    for e in SAMPLE_FILE_EXTENSIONS {
        let name = format!("x.{e}");
        assert!(listed(&name, ContentFilter::Audio), "{name}");
        assert!(listed(&name, ContentFilter::Samples), "{name}");
        assert!(listed(&name, ContentFilter::All), "{name}");
        assert!(!listed(&name, ContentFilter::Projects), "{name}");
        assert!(type_chosen(&name, &BTreeSet::from([e.to_string()])), "{name}");
    }
    assert!(listed("Song.M4A", ContentFilter::Audio));
    assert!(listed("clip.aac", ContentFilter::Audio));
    assert!(!listed("notes.txt", ContentFilter::All));
}

#[test]
fn browser190vh_the_file_types_menu_audio_group_equals_the_single_list() {
    let source: BTreeSet<&str> = SAMPLE_FILE_EXTENSIONS.iter().copied().collect();
    let mut found = false;
    for g in type_groups() {
        if g.name == "Audio" {
            found = true;
            let exts: BTreeSet<&str> = g.extensions.iter().map(|s| s.as_str()).collect();
            assert_eq!(exts, source);
            assert_eq!(g.extensions.len(), source.len());
        }
    }
    assert!(found);
}

#[test]
fn browser190vh_chooser_wildcard_and_extension_list_equal_the_single_list() {
    let split = |s: &str, strip: &str| -> BTreeSet<String> {
        s.split(';').map(|part| part.strip_prefix(strip).unwrap_or(part).to_string()).collect()
    };
    let source: BTreeSet<String> = SAMPLE_FILE_EXTENSIONS.iter().map(|e| e.to_string()).collect();
    assert_eq!(split(&sample_file_wildcard(), "*."), source);
    assert_eq!(split(&sample_file_extension_list(), ""), source);
    assert!(is_sample_extension("M4A") && is_sample_extension(".aac"));
}
