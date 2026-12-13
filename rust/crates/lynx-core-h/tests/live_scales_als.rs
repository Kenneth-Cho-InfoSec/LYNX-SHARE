//! The .als XML half of `mt190o_live_scales_and_the_project_key_in_als`, at snippet level:
//! model (project key) -> XML snippet -> model, for the set pair (`InKey`, Live 12), the clip
//! pair (`IsInKey`, Live 12) and the Live 11 clip form (RootNote + name as text). The full .als
//! document round trip belongs to `lynx-formats` once it splices these snippets in.

use lynx_core_h::als_scale::{live_scale_of, scale_mode_on, write_live_scale};
use lynx_core_h::live_scales::{key_for, Key};

fn flat(xml: &str) -> String {
    xml.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect()
}

#[test]
fn scale_information_round_trips() {
    // D Bhairav: Root 2, Name 22 — the exact flat text the C++ test checks in the exported set
    let bhairav = key_for(2, 22).unwrap();
    let set_xml = write_live_scale(Some(bhairav), "InKey", false);
    assert_eq!(
        flat(&set_xml),
        "<ScaleInformation><Root Value=\"2\" /><Name Value=\"22\" /></ScaleInformation><InKey Value=\"true\" />"
    );
    assert!(scale_mode_on(&set_xml, "InKey"));
    assert_eq!(live_scale_of(&set_xml), Some(bhairav));

    // the same key per clip (IsInKey), and embedded in a larger owner element
    let clip_xml = write_live_scale(Some(bhairav), "IsInKey", false);
    let embedded = format!("<MidiClip>{clip_xml}<Loop /></MidiClip>");
    assert!(scale_mode_on(&embedded, "IsInKey"));
    assert_eq!(live_scale_of(&embedded), Some(bhairav));

    // Live 11: a clip's scale by name (RootNote + text)
    let eleven = write_live_scale(Some(bhairav), "IsInKey", true);
    assert_eq!(
        flat(&eleven),
        "<ScaleInformation><RootNote Value=\"2\" /><Name Value=\"Bhairav\" /></ScaleInformation><IsInKey Value=\"true\" />"
    );
    assert_eq!(live_scale_of(&eleven), Some(bhairav));

    // every mappable Live scale round-trips at a non-C root, both forms
    for index in 0..35 {
        if let Some(key) = key_for(9, index) {
            for live11 in [false, true] {
                let xml = write_live_scale(Some(key), "InKey", live11);
                assert_eq!(live_scale_of(&xml), Some(key), "index {index} live11={live11}");
                assert!(scale_mode_on(&xml, "InKey"));
            }
        }
    }
}

#[test]
fn no_key_and_unmappable_scales_write_scale_mode_off() {
    // no key: Live's defaults stay (Scale Mode off) — the flag alone, reading back as no key
    for member in ["InKey", "IsInKey"] {
        let xml = write_live_scale(None, member, false);
        assert_eq!(xml, format!("<{member} Value=\"false\" />"));
        assert!(!xml.contains("true") && !scale_mode_on(&xml, member));
        assert_eq!(live_scale_of(&xml), None);
    }
    // a scale Live has none like (FL 1, Major Bebop): also off, nothing carried
    let unmappable = Key { root: 0, fl_scale: 1 };
    let xml = write_live_scale(Some(unmappable), "InKey", false);
    assert!(!scale_mode_on(&xml, "InKey") && live_scale_of(&xml) == None);
}

#[test]
fn live_11_and_garbage_snippets_parse_as_live_does() {
    // Live 11 by hand: RootNote + name text; root wraps like keyFor (12 -> C)
    let xml = "<ScaleInformation><RootNote Value=\"12\" /><Name Value=\"Minor\" /></ScaleInformation><IsInKey Value=\"true\" />";
    assert_eq!(live_scale_of(xml), key_for(0, 1));

    // Root wins over RootNote when both are there (liveScaleOf's fallback order)
    let xml = "<ScaleInformation><Root Value=\"4\" /><RootNote Value=\"9\" /><Name Value=\"22\" /></ScaleInformation>";
    assert_eq!(live_scale_of(xml), key_for(4, 22));

    // numeric but unknown index, unknown name, missing pieces, no block at all: no key
    assert_eq!(live_scale_of("<ScaleInformation><Root Value=\"0\" /><Name Value=\"99\" /></ScaleInformation>"), None);
    assert_eq!(live_scale_of("<ScaleInformation><Root Value=\"0\" /><Name Value=\"Nope\" /></ScaleInformation>"), None);
    assert_eq!(live_scale_of("<ScaleInformation><Root Value=\"0\" /></ScaleInformation>"), None);
    assert_eq!(live_scale_of("<LiveSet />"), None);
    assert_eq!(live_scale_of(""), None);
    assert!(!scale_mode_on("<LiveSet />", "InKey"));
    assert!(!scale_mode_on("<InKey Value=\"false\" />", "InKey"));
    // IsInKey is not InKey
    assert!(!scale_mode_on("<IsInKey Value=\"true\" />", "InKey"));
}
