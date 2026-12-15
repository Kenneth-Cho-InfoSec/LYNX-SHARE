use super::*;

// Expected values from a C++ probe compiled against tools/CtlAudit.h and
// build-cpp/liblynx_core.a.

fn close(got: f64, want: f64, tol: f64) {
    assert!(
        (got - want).abs() <= tol,
        "got {got:.17}, want {want:.17} (tol {tol})"
    );
}

#[test]
fn diff_db_and_peak_match_cpp() {
    let a = [0.1f32, -0.2, 0.3, 0.0];
    let b = [0.1f32, -0.1, 0.25, 0.0];
    close(diff_db(&a, &b), -8.1954388690762325, 1e-12);
    close(diff_db(&a, &a), -300.0, 0.0);
    // different lengths: 0, even though only the shared part differs
    close(diff_db(&a, &[1.0]), 0.0, 0.0);
    close(diff_db(&a, &[]), 0.0, 0.0);
    close(peak(&a), 0.30000001192092896, 1e-15);
    close(peak(&[]), 0.0, 0.0);
}

#[test]
fn flipped_matches_cpp() {
    let k = Control {
        low: -100.0,
        high: 100.0,
        ..Default::default()
    };
    assert_eq!(flipped(&k, -100.0), 100.0);
    assert_eq!(flipped(&k, -50.0), 100.0);
    // exactly the middle goes to the high end (the C++ uses a strict >)
    assert_eq!(flipped(&k, 0.0), 100.0);
    assert_eq!(flipped(&k, 0.0001), -100.0);
    assert_eq!(flipped(&k, 50.0), -100.0);
    assert_eq!(flipped(&k, 100.0), -100.0);
}

#[test]
fn model_controls_matches_cpp() {
    let channel = |kind| {
        let mut c = ChannelDef::default();
        c.instrument = kind;
        c
    };
    let counts = [
        (InstrumentKind::Toxic, 339),
        (InstrumentKind::Poizone, 82),
        (InstrumentKind::Harmless, 107),
        (InstrumentKind::Dx10, 22),
        (InstrumentKind::Simsynth, 58),
        (InstrumentKind::Ogun, 54),
        (InstrumentKind::Autogun, 55),
        (InstrumentKind::Minisynth, 43),
        (InstrumentKind::Gms, 136),
        (InstrumentKind::Morphine, 40),
        (InstrumentKind::Synth, 0), // no listed parameters
    ];
    for (kind, want) in counts {
        assert_eq!(model_controls(&channel(kind), None).len(), want, "{kind:?}");
    }

    // the first controls, in table order
    let toxic = model_controls(&channel(InstrumentKind::Toxic), None);
    assert_eq!((toxic[0].index, toxic[0].name.as_str()), (0, "Gain"));
    assert_eq!((toxic[0].low, toxic[0].high), (0.0, 1.0));
    assert_eq!((toxic[1].index, toxic[1].name.as_str()), (1, "Distortion"));
    assert_eq!(
        (toxic.last().unwrap().index, toxic.last().unwrap().name.as_str()),
        (339, "Mod 8 amount")
    );
    let morphine = model_controls(&channel(InstrumentKind::Morphine), None);
    assert_eq!(
        (morphine[0].index, morphine[0].name.as_str(), morphine[0].low, morphine[0].high),
        (0, "Master level", 0.0, 1.0)
    );
    assert_eq!(morphine[2].name, "Glide mode");
    assert_eq!(morphine[2].high, 3.0);
    let ogun = model_controls(&channel(InstrumentKind::Ogun), None);
    assert_eq!(
        (ogun[0].name.as_str(), ogun[0].high, ogun[1].low, ogun[1].high),
        ("Master volume", 256.0, -24.0, 24.0) // then Coarse pitch
    );
    let dx10 = model_controls(&channel(InstrumentKind::Dx10), None);
    assert_eq!((dx10[0].name.as_str(), dx10[0].high), ("Attack", 65536.0));

    // a default channel has no saved state: Toxic's get reads nothing
    let c = channel(InstrumentKind::Toxic);
    assert_eq!(toxic[0].get(&c), None);

    // Harmless reads its defaults, and a set reads back (the C++ probe: -500 for a quarter of
    // the first control's range)
    let c = channel(InstrumentKind::Harmless);
    let hs = model_controls(&c, None);
    assert_eq!((hs[0].name.as_str(), hs[0].low, hs[0].high), ("Phase randomness", -1000.0, 1000.0));
    assert_eq!(hs[0].get(&c), Some(0.0));
    let mut d = c.clone();
    assert!(hs[0].set(&mut d, -500.0));
    assert_eq!(hs[0].get(&d), Some(-500.0));

    let c = channel(InstrumentKind::Simsynth);
    let ss = model_controls(&c, None);
    assert_eq!((ss[0].name.as_str(), ss[0].high), ("Osc 1 level", 65535.0));
    let mut d = c.clone();
    assert!(ss[0].set(&mut d, 16383.75));
    assert_eq!(ss[0].get(&d), Some(16384.0));
}

#[test]
fn model_controls_follows_only_a_successful_set() {
    use std::sync::Mutex;

    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Harmless;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let follow: FollowControl = Arc::new(move |_d: &mut ChannelDef, index: i32| {
        log.lock().unwrap().push(index);
    });
    let ks = model_controls(&c, Some(&follow));
    let mut d = c.clone();
    assert!(ks[0].set(&mut d, 100.0));
    assert!(ks[2].set(&mut d, 100.0));
    assert_eq!(*seen.lock().unwrap(), vec![0, 2]);

    // a set that fails runs no follow (a default Toxic channel has no state to write)
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Toxic;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let follow: FollowControl = Arc::new(move |_d: &mut ChannelDef, index: i32| {
        log.lock().unwrap().push(index);
    });
    let ks = model_controls(&c, Some(&follow));
    let mut d = c.clone();
    assert!(!ks[0].set(&mut d, 0.5));
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn moved_matches_cpp() {
    let cases = [
        (-99.0, -300.0, true),
        (-100.0, -300.0, false),
        (-101.0, -300.0, false),
        (-80.0, -100.0, false),
        (-79.0, -100.0, true),
        (-99.0, -90.0, false),
        (-98.0, -90.0, false),
    ];
    for (db, noise, want) in cases {
        assert_eq!(moved(db, noise), want, "db {db} noise {noise}");
    }
}

#[test]
fn pattern_defaults_match_cpp() {
    let p = Pattern::default();
    assert_eq!(p.keys, vec![48, 60, 64, 67]);
    assert_eq!(p.keys2, vec![50, 62, 65, 69]);
    assert_eq!(p.second_block, 16);
    assert_eq!(p.velocity, 0.8);
    assert_eq!(p.rate, 44100.0);
    assert_eq!(p.held_blocks, 40);
    assert_eq!(p.release_blocks, 30);
    assert_eq!(p.edit_block, 8);
    assert_eq!(p.bpm, 120.0);
    assert_eq!(p.bend, 0.0);
    assert_eq!(p.channel_pitch, 0.0);
    assert_eq!(p.bend_block, 12);
    assert_eq!(p.mod_wheel, -1.0);
    assert_eq!(p.release_velocity, -1.0);
    assert!(!p.offline);
    assert_eq!(p.first_off_block, -1);
}

#[test]
fn records_default_like_cpp() {
    let r = Result::default();
    assert_eq!((r.state, r.live, r.automation), (-300.0, -300.0, -300.0));
    assert!(r.automatable);
    assert!(!r.rebuilt);
    let rep = Report::default();
    assert_eq!(rep.noise, -300.0);
    assert_eq!(rep.base_peak, 0.0);
    assert!(rep.results.is_empty());
}

#[test]
fn pattern_for_matches_cpp() {
    use lynx_core::song::channel::InstrumentKind;

    let p = pattern_for(InstrumentKind::Drumaxx);
    assert_eq!(p.keys, vec![36, 37, 38, 42, 43, 44, 45, 49]);
    assert_eq!(p.keys2, p.keys);
    for k in [
        InstrumentKind::Drumpad,
        InstrumentKind::Bassdrum,
        InstrumentKind::Fruitkick,
    ] {
        let p = pattern_for(k);
        assert_eq!(p.keys, vec![60], "{k:?}");
        assert_eq!(p.keys2, vec![60], "{k:?}");
    }
    let p = pattern_for(InstrumentKind::Sytrus);
    assert_eq!(p.keys, vec![48, 60, 64, 67]);
    assert_eq!(p.keys2, vec![50, 62, 65, 69]);
}

#[test]
fn control_set_success_matches_cpp() {
    use std::sync::Arc;

    use lynx_core::song::channel::ChannelDef;

    let mut d = ChannelDef::default();
    d.model_params = vec![0.1, 0.1];
    let k = Control {
        index: 0,
        name: "X".into(),
        low: 0.0,
        high: 1.0,
        get: Some(Arc::new(|c: &ChannelDef| c.model_params.first().copied())),
        set: Some(Arc::new(|c: &mut ChannelDef, v| {
            c.model_params[0] = v;
            true
        })),
        automatable: true,
    };
    assert_eq!(k.get(&d), Some(0.1));
    assert!(k.set(&mut d, 0.5));
    assert_eq!(d.model_params[0], 0.5);

    // a setter that refuses: false, and the value stays
    let k2 = Control {
        set: Some(Arc::new(|_: &mut ChannelDef, _| false)),
        ..k
    };
    assert!(!k2.set(&mut d, 0.75));
    assert_eq!(d.model_params[0], 0.5);
}
