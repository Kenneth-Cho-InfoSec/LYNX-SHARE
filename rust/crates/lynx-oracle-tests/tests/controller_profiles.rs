//! Translation of the profile checks of `tests/ControllerProfiles190awTests.inc`
//! (`controller190aw_builtin_profiles_parse_and_match_their_files`), against the public `Library` API.
//! Skipped: the check that the embedded text matches the files on disk (the Rust build embeds them with
//! `include_str!`) and the whole Mackie/hub interaction case, which needs the hardware surface and hub that
//! are not part of the Rust API.

use lynx_core::controllerprofile::{Library, BUILT_IN_PROFILES, GENERIC_CHOICE};

#[test]
fn controller190aw_builtin_profiles_parse_and_match_their_files() {
    let lib = Library::built_in();
    assert!(lib.errors.is_empty(), "{:?}", lib.errors);
    assert_eq!(lib.profiles.len(), BUILT_IN_PROFILES.len());
    assert_eq!(BUILT_IN_PROFILES.len(), 6);

    // every profile names its maker and where its map comes from, and no profile is a user profile
    for p in &lib.profiles {
        assert!(!p.name.is_empty() && !p.maker.is_empty() && !p.sources.is_empty() && !p.user, "{}", p.id);
        assert!(!p.bindings.is_empty(), "{}", p.id);
    }

    // detection by port name
    let id = |port: &str| lib.detect(port).map(|p| p.id.clone()).unwrap_or_else(|| "-".to_string());
    assert_eq!(id("Mackie Control"), "mackie-control");
    assert_eq!(id("MCU Pro USB v3.1"), "mackie-control");
    assert_eq!(id("Mackie Control Universal Port 1"), "mackie-control");
    assert_eq!(id("Mackie Control XT"), "mackie-control-xt");
    assert_eq!(id("MCU XT Pro"), "mackie-control-xt");
    assert_eq!(id("Mackie Control Extender"), "mackie-control-xt");
    assert_eq!(id("MIDIIN2 (Launchkey MK3 49)"), "novation-launchkey-mk3");
    assert_eq!(id("Launchkey MK3 61 LKMK3 DAW Out"), "novation-launchkey-mk3");
    assert_eq!(id("MIDIIN2 (APC Key 25 mk2)"), "akai-apc-key-25-mk2");
    assert_eq!(id("APC Key 25 mk2 Control"), "akai-apc-key-25-mk2");
    assert_eq!(id("KL Essential 49 mk3 MCU/HUI"), "arturia-keylab-essential-mk3");
    assert_eq!(id("KeyLab Essential 61 mk3 MCU/HUI"), "arturia-keylab-essential-mk3");
    // the ports that carry the keys stay generic (on them the keys' notes must play), and so does anything unknown
    for port in [
        "Launchkey MK3 49",
        "Launchkey MK3 49 LKMK3 MIDI Out",
        "APC Key 25 mk2",
        "KL Essential 49 mk3 MIDI",
        "Arturia KeyLab 49",
        "Akai MPD218",
        "MPK mini 3",
        "USB MIDI Interface",
        "",
    ] {
        assert_eq!(id(port), "-", "{port}");
    }
    // the nanoKONTROL2 is never detected (its port name is the same in its CC mode); it is chosen by hand
    assert_eq!(id("nanoKONTROL2"), "-");
    assert_eq!(id("nanoKONTROL2 1 SLIDER/KNOB"), "-");
    assert_eq!(lib.resolve("korg-nanokontrol2", "nanoKONTROL2"), lib.find("korg-nanokontrol2"));
    assert!(lib.find("korg-nanokontrol2").is_some());

    // the Mackie Control relatives carry the whole map, in groups of their own
    let mcu = lib.find("mackie-control").expect("mackie-control");
    assert_eq!(mcu.group, "mackie");
    assert_eq!(mcu.layers.len(), 3);
    assert_eq!((mcu.display.cells, mcu.display.width), (8, 7));
    for relative in ["mackie-control-xt", "arturia-keylab-essential-mk3", "korg-nanokontrol2"] {
        let p = lib.find(relative).unwrap_or_else(|| panic!("{relative}"));
        assert_eq!(p.bindings.len(), mcu.bindings.len(), "{relative}");
        assert_eq!(p.feedback.len(), mcu.feedback.len(), "{relative}");
        assert_eq!(p.display.rows.len(), mcu.display.rows.len(), "{relative}");
        assert_ne!(p.name, mcu.name);
    }
    assert_eq!(lib.find("mackie-control-xt").unwrap().group, "mackie");
    assert_eq!(lib.find("arturia-keylab-essential-mk3").unwrap().group, "keylab-essential");
    assert_eq!(lib.find("korg-nanokontrol2").unwrap().group, "nanokontrol2");
    assert!(lib.find("korg-nanokontrol2").unwrap().match_.is_empty());
    assert_eq!(lib.resolve(GENERIC_CHOICE, "Mackie Control"), None);
}
