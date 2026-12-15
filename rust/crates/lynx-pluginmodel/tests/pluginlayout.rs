use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::pluginlayout as pl;

fn params() -> pl::EffectParams {
    [0.5; 192]
}

#[test]
fn layouts_place_every_parameter_inside_the_body() {
    // flLayoutKinds: FL arrangements place every parameter. ownLayoutKinds are
    // LYNX's designs: a hidden control may sit past paramCount (Ridge's h32), so
    // only validity is required there, as in the C++ tests.
    for (kinds, require_all) in [(pl::fl_layout_kinds(), true), (pl::own_layout_kinds(), false)] {
    for kind in kinds {
        let layout = pl::layout_for(*kind);
        let count = pl::param_count(*kind);
        assert!(layout.width > 100 && layout.height > 40, "{kind:?} {}x{}", layout.width, layout.height);
        assert!(!layout.items.is_empty(), "{kind:?}");
        let mut placed = vec![false; count as usize];
        for item in &layout.items {
            assert!(item.x >= 0.0 && item.y >= 0.0, "{kind:?}");
            assert!(item.x + item.w <= layout.width as f32 + 0.5, "{kind:?} {:?}", item.type_);
            assert!(item.y + item.h <= layout.height as f32 + 0.5, "{kind:?} {:?}", item.type_);
            for name in [item.param, item.param2].into_iter().flatten() {
                let index = pl::param_index(*kind, name);
                assert!(index >= 0, "{kind:?}: unknown parameter {name:?}");
                if (index as usize) < placed.len() {
                    placed[index as usize] = true;
                }
            }
            if matches!(item.type_, pl::Item::Radio | pl::Item::Tabs | pl::Item::Menu) {
                let labels = pl::option_labels(item);
                assert!(labels.len() >= 2, "{kind:?}");
                assert!(item.values.is_empty() || item.values.len() == labels.len(), "{kind:?}");
            }
            for when in [item.when_param, item.when2_param, item.when3_param].into_iter().flatten() {
                assert!(pl::param_index(*kind, when) >= 0, "{kind:?}: {when:?}");
            }
        }
        for name in layout
            .menu_switches
            .iter()
            .chain(layout.edited_elsewhere.iter())
        {
            let index = pl::param_index(*kind, name);
            assert!(index >= 0, "{kind:?}: unknown menu parameter {name:?}");
            placed[index as usize] = true;
        }
        if require_all {
            for (index, placed) in placed.iter().enumerate() {
                assert!(*placed, "{kind:?}: parameter {index} ({}) has no control", pl::param_name(*kind, index as i32));
            }
        }
    }
    }
}

#[test]
fn every_instrument_page_exists() {
    for kind in pl::instrument_layout_kinds() {
        let layout = pl::instrument_layout(*kind).unwrap_or_else(|| panic!("{kind:?}"));
        assert!(!layout.items.is_empty(), "{kind:?}");
        assert!(layout.width > 100 && layout.height > 40, "{kind:?}");
    }
    for kind in pl::synth_group_layout_kinds() {
        assert!(pl::synth_group_layout(*kind).is_some(), "{kind:?}");
    }
    assert!(pl::instrument_layout(InstrumentKind::Harmor).is_some());
    assert!(pl::instrument_layout(InstrumentKind::Toxic).is_some());
    assert!(!pl::transistor_bass_flm_layout().items.is_empty());
    assert!(!pl::soundgoodizer_layout().items.is_empty());
}

#[test]
fn parameter_indices_match_the_reference() {
    assert_eq!(pl::param_index(EffectKind::Maximus, "Master release"), 7 + 13 * 3 + 9);
    assert_eq!(pl::param_index(EffectKind::FruityDelayBank, "Feedback"), 3);
    assert_eq!(pl::param_index(EffectKind::FruityDelayBank, "B1 Time"), 4 + 8);
    assert_eq!(pl::param_index(EffectKind::FruitySend, "Send to"), 3);
    assert_eq!(pl::param_index(EffectKind::RidgeStrip, "32C voicing"), 92);
    assert_eq!(pl::param_name(EffectKind::RidgeStrip, 92), "32C voicing");
    // The 32C voicing is a hidden parameter (Effects.h kHiddenWithControl): the
    // C++ info lists 85 parameters and stores it at mixsuite::ridge::h32 = 92,
    // in the fixed EffectParams array past them.
    assert_eq!(pl::param_count(EffectKind::RidgeStrip), 85);
    assert_eq!(pl::hidden_param_index(EffectKind::RidgeStrip, "32C voicing"), 92);
    assert_eq!(pl::hidden_param_name(EffectKind::RidgeStrip, 92), Some("32C voicing"));
    assert_eq!(pl::hidden_param_name(EffectKind::RidgeStrip, 85), None);
    assert_eq!(pl::hidden_param_index(EffectKind::Maximus, "32C voicing"), -1);
    for kind in [EffectKind::FruityLimiter, EffectKind::Maximus, EffectKind::FruityDelayBank, EffectKind::Diptych] {
        for index in 0..pl::param_count(kind) {
            let name = pl::param_name(kind, index);
            assert!(!name.is_empty(), "{kind:?} {index}");
            assert_eq!(pl::param_index(kind, name), index, "{kind:?} {name:?}");
        }
    }
    assert_eq!(pl::param_index(EffectKind::FruityLimiter, "nope"), -1);
    assert_eq!(pl::state_index(EffectKind::FruityDelayBank, 3), -1);
    assert_eq!(pl::state_index(EffectKind::FruityDelayBank, 12), 8);
}

#[test]
fn delay_bank_state_values() {
    let table_len = pl::param_count(EffectKind::FruityDelayBank) as usize;
    assert_eq!(table_len, 8 * 27 + 2 + 4);
    // FL's version-16 state: version, 133 controls, 32 option bytes per bank.
    let mut state = vec![0u8; 4 + 133 * 4 + 32 * 8];
    state[..4].copy_from_slice(&16i32.to_le_bytes());
    state[4 + 12 * 4..4 + 13 * 4].copy_from_slice(&960i32.to_le_bytes());
    assert_eq!(pl::state_value01(EffectKind::FruityDelayBank, 12, &state), 960.0 / 7680.0);
    assert_eq!(pl::state_raw(EffectKind::FruityDelayBank, 12, 0.25), 1920);
}

#[test]
fn delay_bank_state_table_round_trip_from_cpp() {
    // PanelsTests105: state_params_delay_bank_round_trip.
    let kind = EffectKind::FruityDelayBank;
    assert_eq!(pl::bank_control(0, "Time"), "B1 Time");
    assert_eq!(pl::bank_control(7, "Unused"), "B8 Unused");

    let time = pl::param_index(kind, "B1 Time");
    assert_eq!(pl::state_index(kind, time), 8);
    assert_eq!(pl::state_read(kind, time, &[]), Some(1440)); // a new instance's default
    let edited = pl::state_with(kind, time, &[], 960).unwrap();
    assert_eq!(pl::state_read(kind, time, &edited), Some(960));
    assert_eq!(pl::state_read(kind, time, &pl::state_with(kind, time, &[], 99999).unwrap()), Some(7680));
    assert_eq!(pl::state_text_in_state(kind, time, &edited, 1920), Some("4.00 steps".to_string()));

    let mode = pl::param_index(kind, "B2 Mode");
    assert_eq!(pl::state_index(kind, mode), 27 + 16 + 5);
    let mode_state = pl::state_with(kind, mode, &[], 3).unwrap();
    assert_eq!(pl::state_read(kind, mode, &mode_state), Some(3));
    assert_eq!(pl::state_text_in_state(kind, mode, &[], 3), Some("Ping-pong".to_string()));

    assert_eq!(pl::state_text_in_state(kind, pl::param_index(kind, "Solo"), &[], -1), Some("None".to_string()));
    assert_eq!(pl::state_text_in_state(kind, pl::param_index(kind, "B1 Input pan"), &[], -64), Some("50% left".to_string()));
    assert_eq!(pl::state_text_in_state(kind, pl::param_index(kind, "B1 Filter 1 gain"), &[], 128), Some("+0.0 dB".to_string()));
}

#[test]
fn options_and_ranges() {
    let item = pl::LayoutItem {
        type_: pl::Item::Radio,
        options: Some("Off|Half|On"),
        values: vec![0.0, 0.5, 1.0],
        ..Default::default()
    };
    assert_eq!(pl::option_labels(&item), vec!["Off".to_string(), "Half".to_string(), "On".to_string()]);
    assert_eq!(pl::option_value(&item, 1), 0.5);
    assert_eq!(pl::option_at(&item, 0.9), 2);
    let plain = pl::LayoutItem { options: Some("A|B|C"), ..Default::default() };
    assert_eq!(pl::option_value(&plain, 1), 0.5);
    assert_eq!(pl::option_at(&plain, 0.1), 0);
    assert!(pl::option_labels(&pl::LayoutItem::default()).is_empty());
}

#[test]
fn shown_and_idle_conditions() {
    let kind = EffectKind::FruityLimiter;
    let gain = pl::param_index(kind, "Gain") as usize;
    let mut values = params();
    values[gain] = 0.2;
    let item = pl::LayoutItem {
        when_param: Some("Gain"),
        when_min: 0.1,
        when_max: 0.3,
        ..Default::default()
    };
    assert!(pl::is_shown(kind, &item, 0, &values, None));
    values[gain] = 0.3;
    assert!(!pl::is_shown(kind, &item, 0, &values, None));
    // The top end is included at 1.
    values[gain] = 1.0;
    let top = pl::LayoutItem { when_param: Some("Gain"), when_min: 0.5, when_max: 1.0, ..Default::default() };
    assert!(pl::is_shown(kind, &top, 0, &values, None));
    // Page selection.
    let page = pl::LayoutItem { page: 1, ..Default::default() };
    assert!(!pl::is_shown(kind, &page, 0, &values, None));
    assert!(pl::is_shown(kind, &page, 1, &values, None));
    let modulo = pl::LayoutItem { page: 1, page_modulo: 2, page_stride: 1, ..Default::default() };
    assert!(pl::is_shown(kind, &modulo, 3, &values, None));

    let idle = pl::LayoutItem { idle_param: Some("Gain"), idle_min: 0.9, idle_max: 1.0, ..Default::default() };
    values[gain] = 0.95;
    assert!(pl::is_idle(kind, &idle, &values));
    values[gain] = 0.5;
    assert!(!pl::is_idle(kind, &idle, &values));
}

#[test]
fn displays_and_value_controls() {
    assert!(pl::display_takes_mouse("eq"));
    assert!(pl::display_takes_mouse("maxcurve"));
    assert!(!pl::display_takes_mouse("limiter"));
    assert!(pl::is_value_control(pl::Item::Knob));
    assert!(pl::is_value_control(pl::Item::Value));
    assert!(!pl::is_value_control(pl::Item::Section));
    assert!(!pl::is_value_control(pl::Item::Label));
    assert!(!pl::is_value_control(pl::Item::Display));
}


#[test]
fn every_effect_layout_is_bounded_and_names_real_parameters() {
    assert_eq!(pl::all_effect_kinds().len(), 156);
    for kind in pl::all_effect_kinds() {
        let layout = pl::layout_for(*kind);
        assert!(!layout.items.is_empty(), "{kind:?}");
        assert!(layout.width > 0 && layout.height > 0, "{kind:?}");
        for item in &layout.items {
            assert!(item.x >= 0.0 && item.y >= 0.0, "{kind:?}");
            assert!(item.x + item.w <= layout.width as f32 + 0.5, "{kind:?}");
            assert!(item.y + item.h <= layout.height as f32 + 0.5, "{kind:?}");
            for name in [item.param, item.param2].into_iter().flatten() {
                assert!(pl::param_index(*kind, name) >= 0, "{kind:?}: {name:?}");
            }
            for when in [item.when_param, item.when2_param, item.when3_param].into_iter().flatten() {
                assert!(pl::param_index(*kind, when) >= 0, "{kind:?}: {when:?}");
            }
        }
    }
}

#[test]
fn every_state_control_has_metadata_and_a_value() {
    let mut seen = 0;
    for kind in pl::all_effect_kinds() {
        if !pl::uses_state_params(*kind) {
            continue;
        }
        for param in 0..pl::param_count(*kind) {
            if pl::state_index(*kind, param) < 0 {
                continue;
            }
            seen += 1;
            let name = pl::param_name(*kind, param);
            assert!(!name.is_empty(), "{kind:?} {param}");
            assert_eq!(pl::param_index(*kind, name), param, "{kind:?} {name}");
            let value = pl::state_value01(*kind, param, &[]);
            assert!((0.0..=1.0).contains(&value), "{kind:?} {name}");
            let low = pl::state_raw(*kind, param, 0.0);
            let high = pl::state_raw(*kind, param, 1.0);
            assert!(low <= high, "{kind:?} {name}");
            let around = pl::state_raw(*kind, param, value);
            assert!((low..=high).contains(&around), "{kind:?} {name}");
        }
    }
    assert!(seen >= 1500, "only {seen} state controls seen");
}

#[test]
fn hosted_elsewhere_is_a_mutable_global() {
    let old = pl::hosted_elsewhere();
    pl::set_hosted_elsewhere(true);
    assert!(pl::hosted_elsewhere());
    pl::set_hosted_elsewhere(false);
    assert!(!pl::hosted_elsewhere());
    pl::set_hosted_elsewhere(old);
}

#[test]
fn layout172a_engine_pages_have_no_empty_panels_or_notes() {
    let inside = |outer: &pl::LayoutItem, inner: &pl::LayoutItem| {
        let cx = inner.x + inner.w * 0.5;
        let cy = inner.y + inner.h * 0.5;
        cx >= outer.x && cx <= outer.x + outer.w && cy >= outer.y && cy <= outer.y + outer.h
    };
    let same_page = |a: &pl::LayoutItem, b: &pl::LayoutItem| a.page < 0 || b.page < 0 || a.page == b.page;

    let mut pages = 0;
    for kind in pl::instrument_layout_kinds() {
        let Some(layout) = pl::instrument_layout(*kind) else {
            continue;
        };
        pages += 1;
        for s in &layout.items {
            if let Some(label) = s.label {
                let text = label.to_ascii_lowercase();
                for bad in [
                    "saved patch",
                    "not played",
                    "no lynx presets",
                    "not decoded",
                    "not edited",
                    "not editable",
                ] {
                    assert!(
                        !text.contains(bad),
                        "{kind:?} ({}): note on the page: {label:?}",
                        layout.fl
                    );
                }
            }
            if s.type_ != pl::Item::Section {
                continue;
            }
            let Some(label) = s.label else {
                continue;
            };
            if label.is_empty() {
                continue;
            }
            let filled = layout.items.iter().any(|i| {
                !std::ptr::eq(i, s)
                    && i.type_ != pl::Item::Section
                    && i.type_ != pl::Item::Label
                    && same_page(s, i)
                    && inside(s, i)
            });
            assert!(filled, "{kind:?} ({}): empty panel {label:?}", layout.fl);
        }
    }
    assert!(pages >= 30, "only {pages} engine pages");
}

#[test]
fn design168r_knobs_with_values_are_not_squeezed_or_past_section() {
    let kinds = [
        EffectKind::PitchCorrect,
        EffectKind::PeakController,
        EffectKind::Spreader,
        EffectKind::FruityFastLP,
        EffectKind::FlFrequencyShifter,
        EffectKind::FlLowLifter,
        EffectKind::FlBassBoost,
        EffectKind::FlDelay1,
        EffectKind::Fl7BandEq,
        EffectKind::FlCenter,
        EffectKind::FlPhaseInverter,
        EffectKind::Eq,
        EffectKind::Delay,
        EffectKind::Reverb,
        EffectKind::Limiter,
        EffectKind::Filter,
        EffectKind::Distortion,
        EffectKind::Chorus,
        EffectKind::Utility,
        EffectKind::Lofi,
        EffectKind::Crossover,
        EffectKind::PitchShift,
        EffectKind::FreqShift,
        EffectKind::RhythmGain,
        EffectKind::VolumeGate,
    ];
    for kind in kinds {
        let layout = pl::layout_for(kind);
        for item in &layout.items {
            if item.type_ != pl::Item::Knob
                || (item.style & pl::SHOW_VALUE) == 0
                || (item.style & (pl::NO_CAPTION | pl::CAPTION_ABOVE | pl::VALUE_ABOVE)) != 0
            {
                continue;
            }
            let circle = item.w.min(item.h - 26.0);
            assert!(
                circle >= item.w * 0.7,
                "{kind:?}: knob {:?} squeezed to {circle:.0} of {:.0} px",
                item.param,
                item.w
            );
            for s in &layout.items {
                if s.type_ == pl::Item::Section
                    && item.x >= s.x
                    && item.x + item.w <= s.x + s.w
                    && item.y >= s.y
                    && item.y < s.y + s.h
                {
                    assert!(
                        item.y + item.h <= s.y + s.h + 0.5,
                        "{kind:?}: knob {:?} text past its section",
                        item.param
                    );
                }
            }
        }
    }
}

#[test]
fn echoform_round170c_controls_bypassed_by_hybrid_or_tape_are_idle() {
    let layout = pl::layout_for(EffectKind::Echoform);
    let schema = lynx_pluginmodel::effect_schema(EffectKind::Echoform);
    let mut p: pl::EffectParams = [0.0; 192];
    for (i, param) in schema.parameters.iter().enumerate() {
        p[i] = param.default;
    }
    let find = |name: &str| {
        layout
            .items
            .iter()
            .find(|item| item.param == Some(name) && pl::is_value_control(item.type_))
    };
    let drive = find("Drive").expect("Drive");
    let mix = find("Mix").expect("Mix");
    let feedback = find("Feedback").expect("Feedback");

    assert!(!pl::is_idle(EffectKind::Echoform, drive, &p));

    let hybrid = pl::param_index(EffectKind::Echoform, "Hybrid") as usize;
    let tape = pl::param_index(EffectKind::Echoform, "Tape voicing") as usize;

    p[hybrid] = 0.5;
    assert!(pl::is_idle(EffectKind::Echoform, drive, &p));
    assert!(!pl::is_idle(EffectKind::Echoform, mix, &p));
    assert!(!pl::is_idle(EffectKind::Echoform, feedback, &p));

    p[hybrid] = 0.0;
    p[tape] = 1.0 / 3.0;
    assert!(pl::is_idle(EffectKind::Echoform, drive, &p));

    let idle_count = layout
        .items
        .iter()
        .filter(|item| item.idle_param.is_some())
        .count();
    assert!(idle_count >= 15, "only {idle_count} idle items");
}
