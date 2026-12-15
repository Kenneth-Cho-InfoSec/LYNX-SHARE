//! Translation of the three cases of `tests/LayoutStyle184aTests.inc`, against the public
//! `layoutstyle` API. The owning crate's unit test covers ids/combo round trips and one reader
//! order; the exact id/workspace strings, the empty/unknown defaults, combo 0/9 and the reader
//! in both key orders are not pinned there.

use lynx_core::layoutstyle::{
    combo_id, from_combo_id, from_id, id, legacy_clip_launch_flag, workspace_file, SettingsReader, Style,
};

#[test]
fn simple184a_layout_style_ids_round_trip() {
    for s in [Style::Pattern, Style::ClipLaunch, Style::Simple] {
        assert_eq!(from_id(id(s)), s);
        assert_eq!(from_combo_id(combo_id(s)), s);
    }
    assert_eq!(id(Style::Pattern), "pattern");
    assert_eq!(id(Style::ClipLaunch), "clipLaunch");
    assert_eq!(id(Style::Simple), "simple");
    // unknown or empty: the default, so a settings file from a newer version opens in Pattern workflow
    assert_eq!(from_id(""), Style::Pattern);
    assert_eq!(from_id("somethingNew"), Style::Pattern);
    assert_eq!(from_combo_id(0), Style::Pattern);
    assert_eq!(from_combo_id(9), Style::Pattern);
    assert_eq!(combo_id(Style::Pattern), 1);
    assert_eq!(combo_id(Style::ClipLaunch), 2);
    assert_eq!(combo_id(Style::Simple), 3); // 181a's ids kept
}

#[test]
fn simple184a_layout_style_workspace_files() {
    // round 181a's two file names are kept, so the users' saved layouts still load
    assert_eq!(workspace_file(Style::Pattern), "workspace-pattern.txt");
    assert_eq!(workspace_file(Style::ClipLaunch), "workspace-cliplaunch.txt");
    assert_eq!(workspace_file(Style::Simple), "workspace-simple.txt");
}

#[test]
fn simple184a_layout_style_settings_keys() {
    // a 181a settings file: only the old key
    {
        let mut r = SettingsReader::default();
        r.legacy_flag(true);
        assert_eq!(r.style, Style::ClipLaunch);
    }
    {
        let mut r = SettingsReader::default();
        assert_eq!(r.style, Style::Pattern); // nothing saved: the default
        r.legacy_flag(false);
        assert_eq!(r.style, Style::Pattern);
    }
    // both keys, in either order: "layoutStyle" wins
    {
        let mut r = SettingsReader::default();
        r.legacy_flag(false);
        r.style_id("simple");
        assert_eq!(r.style, Style::Simple);
    }
    {
        let mut r = SettingsReader::default();
        r.style_id("simple");
        r.legacy_flag(false); // written as 0 for Simple, so an older version opens Pattern workflow
        assert_eq!(r.style, Style::Simple);
    }
    {
        let mut r = SettingsReader::default();
        r.style_id("clipLaunch");
        r.legacy_flag(true);
        assert_eq!(r.style, Style::ClipLaunch);
    }
    // what is written for the old key
    assert!(legacy_clip_launch_flag(Style::ClipLaunch));
    assert!(!legacy_clip_launch_flag(Style::Simple));
    assert!(!legacy_clip_launch_flag(Style::Pattern));
}
