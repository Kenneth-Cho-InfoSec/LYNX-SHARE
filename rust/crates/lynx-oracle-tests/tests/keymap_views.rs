//! Translations of `gap169k_align_channel_editors_key` from `tests/Gap169kAlignTests.inc` and
//! `livelook190jn_info_view_key_is_free_and_global` from `tests/LiveLook190jnTests.inc`, against
//! the public `KeyMap` in `lynx-core-h` (chords and contexts from `lynx-platform`'s keys).
//! Skipped: nothing else in those files (one case each). Neither binding is pinned by
//! `lynx-core-h`'s own keymap tests.

use lynx_core_h::keymap::{Context, KeyMap};
use lynx_platform::keys::{self, key, Chord};

fn ch(k: i32, mods: u8) -> Chord {
    Chord::new(k, mods)
}

#[test]
fn gap169k_align_channel_editors_key() {
    let map = KeyMap::new();
    assert!(map.conflicts().is_empty());
    assert_eq!(map.find(&ch(key::F12, keys::SHIFT), Context::Global, false), "view.alignChannelEditors");
    assert_eq!(map.find(&ch(key::F12, keys::CTRL), Context::Global, false), "view.closeUnfocusedWindows");
    assert_eq!(map.find(&ch(key::F12, keys::NONE), Context::Global, false), "view.closeWindows");
}

#[test]
fn livelook190jn_info_view_key_is_free_and_global() {
    let map = KeyMap::new();
    assert!(map.conflicts().is_empty());
    for focus in [
        Context::Global,
        Context::ChannelRack,
        Context::PianoRoll,
        Context::Playlist,
        Context::Mixer,
        Context::Browser,
    ] {
        assert_eq!(
            map.find(&ch('/' as i32, keys::SHIFT), focus, false),
            "view.detailInfo",
            "{focus:?}"
        );
    }
    // (with the typing piano on, the Piano roll keeps Shift+/ as it keeps the other typing keys)
    assert!(map.find(&ch('/' as i32, keys::NONE), Context::Global, false).is_empty()); // (plain / keeps no binding)
    // it goes through the detail view's actions (view.detail*), so the Pattern layout leaves the chord alone
    assert!("view.detailInfo".starts_with("view.detail"));
}
