//! `src/core/EngineLayouts.{h,cpp}`, adapted from the C++ oracle
//! `tests/Design168qTests.inc` (`design168q_layouts_name_real_parameters`),
//! plus the Harmor case of `synthGroupLayout` in `PluginLayoutSynths.cpp`
//! (served by the switch but not listed in `synthGroupLayoutKinds`).
//!
//! The C++ test also checks every param name against the engine parameter
//! tables (`modelparams::findByName`); those tables live with the engine
//! ports outside this crate, so here the layouts are checked against their
//! exact FL names/dimensions, the C++ control-count floors, the page bounds
//! and `instrumentLayout` parity.

use lynx_core::song::channel::InstrumentKind;
use lynx_pluginmodel::enginelayouts as el;
use lynx_pluginmodel::pluginlayout as pl;

fn controls(layout: &pl::Layout) -> usize {
    layout
        .items
        .iter()
        .filter(|item| item.param.is_some() && pl::is_value_control(item.type_))
        .count()
}

#[test]
fn engine_layouts_name_real_parameters_and_fit_the_page() {
    // (layout, kind, FL name, width, height, C++ control floor)
    let pages: [(pl::Layout, InstrumentKind, &str, i32, i32, usize); 6] = [
        (el::kepler_layout(), InstrumentKind::Kepler, "Kepler", 1080, 217, 34),
        (el::kepler_exo_layout(), InstrumentKind::KeplerExo, "Kepler Exo", 1080, 574, 120),
        (
            el::transistor_bass_layout(),
            InstrumentKind::Transistorbass,
            "Transistor Bass",
            700,
            600,
            40 + 2 + 5 * 16,
        ),
        (el::sawer_layout(), InstrumentKind::Sawer, "Sawer", 897, 612, 90),
        (el::beep_map_layout(), InstrumentKind::Beepmap, "BeepMap", 380, 176, 8),
        (el::granulizer_layout(), InstrumentKind::Granulizer, "Fruity Granulizer", 392, 429, 15),
    ];
    for (layout, kind, fl, width, height, floor) in &pages {
        assert_eq!(layout.fl, *fl, "{kind:?}");
        assert_eq!((layout.width, layout.height), (*width, *height), "{kind:?}");
        assert!(layout.width > 0 && layout.height > 0 && !layout.fl.is_empty(), "{kind:?}");
        // the channel settings show this page for the engine
        let shown = pl::instrument_layout(*kind).expect("instrumentLayout page");
        assert_eq!(shown.fl, layout.fl, "{kind:?}");
        assert_eq!(&shown, layout, "{kind:?}: named layout is the instrumentLayout page");
        let found = controls(layout);
        assert!(found >= *floor, "{fl}: {found} controls < {floor}");
        for item in &layout.items {
            assert!(item.x >= 0.0 && item.y >= 0.0, "{fl}");
            assert!(
                item.x + item.w <= layout.width as f32 + 0.5 && item.y + item.h <= layout.height as f32 + 0.5,
                "{fl}: {:?} at ({}, {}) {}x{} escapes {}x{}",
                item.type_,
                item.x,
                item.y,
                item.w,
                item.h,
                layout.width,
                layout.height
            );
            if item.page >= 0 {
                assert!(
                    item.page < (layout.pages.len().max(5)) as i32,
                    "{fl}: page {} of {}",
                    item.page,
                    layout.pages.len()
                );
            }
        }
    }
}

#[test]
fn wasp_is_the_placeholder_page_without_controls() {
    let wasp = el::wasp_layout();
    assert_eq!(wasp.fl, "Wasp");
    assert_eq!((wasp.width, wasp.height), (356, 201));
    assert!(!wasp.items.is_empty());
    for item in &wasp.items {
        assert!(item.param.is_none(), "Wasp placeholder names no parameter");
    }
    assert_eq!(wasp.items[0].label, Some("Wasp"));
    assert_eq!(&wasp, &pl::instrument_layout(InstrumentKind::Wasp).unwrap());
}

#[test]
fn transistor_bass_mobile_erases_the_desktop_only_parts() {
    let mobile = el::transistor_bass_mobile_layout();
    assert_eq!(mobile.fl, "Transistor Bass");
    assert_eq!(mobile.height, 266);
    assert_eq!(mobile.width, el::transistor_bass_layout().width);
    // the erased parts are exactly the C++ erase_if predicate
    for item in &mobile.items {
        assert!(item.y < 262.0, "mobile page keeps no item at y={}", item.y);
        if let Some(display) = item.display {
            assert!(display != "tbprogram" && !display.starts_with("tbrow"), "display {display}");
        }
        if let Some(param) = item.param {
            assert!(
                param != "303 pulse" && param != "Program" && param != "Auto follow" && !param.starts_with("Sequence ")
                    && param != "Patch number",
                "mobile page keeps no {param:?}"
            );
        }
        assert!(
            !(item.label.is_some() && item.param.is_none() && (39.0..=41.0).contains(&item.y)),
            "mobile page keeps no program-row caption at y={}",
            item.y
        );
    }
    // and the derivation reproduces the captured FLM layout that
    // `transistorBassFlmLayout()` serves in PluginLayout.cpp
    assert_eq!(mobile, pl::transistor_bass_flm_layout());
    // the voice dials and tweaks survive
    let params: Vec<&str> = mobile.items.iter().filter_map(|i| i.param).collect();
    for kept in ["Tuning", "Cutoff", "Volume"] {
        assert!(params.contains(&kept), "mobile page keeps {kept:?}");
    }
    // the delay / reverb sections sit at y >= 262 and go with the sequencer
    for gone in ["Delay on", "Reverb on"] {
        assert!(!params.contains(&gone), "mobile page drops {gone:?}");
    }
    assert!(controls(&el::transistor_bass_layout()) > controls(&mobile));
}

#[test]
fn synth_group_serves_harmor_without_listing_it() {
    // PluginLayoutSynths.cpp: synthGroupLayout's switch has a harmor case
    // ("listed with the first designed pages in instrumentLayoutKinds") while
    // synthGroupLayoutKinds() omits it.
    let harmor = pl::synth_group_layout(InstrumentKind::Harmor).expect("synthGroupLayout(Harmor)");
    assert_eq!(harmor, pl::instrument_layout(InstrumentKind::Harmor).unwrap());
    assert!(!pl::synth_group_layout_kinds().contains(&InstrumentKind::Harmor));
    assert_eq!(pl::synth_group_layout_kinds().len(), 8);
    assert!(pl::instrument_layout_kinds().contains(&InstrumentKind::Harmor));
    for kind in pl::synth_group_layout_kinds() {
        assert!(pl::synth_group_layout(*kind).is_some(), "{kind:?}");
    }
    assert!(pl::synth_group_layout(InstrumentKind::Synth).is_none());
}
