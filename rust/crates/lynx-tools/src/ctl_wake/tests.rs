use super::*;

// Expected values from a C++ probe compiled against tools/CtlWake.h and
// build-cpp/liblynx_core.a.

#[test]
fn hint_id_matches_cpp() {
    assert_eq!(hint_id("part B switched on"), "f60017a0");
    assert_eq!(hint_id(""), "811c9dc5");
    assert_eq!(hint_id("abc"), "1a47e90b");
    assert_eq!(hint_id("first note"), "90a845b3");
}

#[test]
fn find_hint_matches_cpp() {
    let hints = vec![
        Hint {
            note: "first note".into(),
            ..Default::default()
        },
        Hint {
            note: "second note".into(),
            ..Default::default()
        },
    ];
    assert_eq!(find_hint(&hints, "90a845b3"), 0); // the first note's id
    assert_eq!(find_hint(&hints, "1"), 1); // an old index
    assert_eq!(find_hint(&hints, "0"), 0);
    assert_eq!(find_hint(&hints, "9"), -1);
    assert_eq!(find_hint(&hints, "123456"), -1); // too long to be an index
    assert_eq!(find_hint(&hints, "abc"), -1);
    assert_eq!(find_hint(&hints, ""), -1);
}

#[test]
fn split_matches_cpp() {
    let cases = [
        ("a,b,,c", vec!["a", "b", "", "c"]),
        ("a,b,,c,", vec!["a", "b", "", "c"]), // a trailing separator adds no field
        ("", vec![]),
        (",", vec![""]),
        ("one", vec!["one"]),
    ];
    for (s, want) in cases {
        assert_eq!(split(s, ','), want, "{s:?}");
    }
}

#[test]
fn values_from_matches_cpp() {
    let case = |name: &str, low: f32, high: f32, v: f32| {
        values_from(
            &Control {
                name: name.into(),
                low,
                high,
                ..Default::default()
            },
            v,
        )
    };
    assert_eq!(case("Cutoff", -100.0, 100.0, 0.0), vec![100.0, -100.0]);
    assert_eq!(case("Cutoff", -100.0, 100.0, 0.0001), vec![-100.0, 100.0]);
    assert_eq!(case("Cutoff", 0.0, 1.0, 0.0), vec![1.0]);
    assert_eq!(case("Cutoff", 0.0, 1.0, 0.5), vec![1.0, 0.0]);
    assert_eq!(case("Osc phase", 0.0, 1.0, 0.2), vec![1.0, 0.0, 0.5]);
    assert_eq!(case("Osc phase", 0.0, 1.0, 0.8), vec![0.0, 1.0, 0.25]);
    assert_eq!(case("Osc Phase", 0.0, 1.0, 0.2), vec![1.0, 0.0, 0.5]);
    assert_eq!(case("Filter Morph", 0.0, 1.0, 0.2), vec![1.0, 0.0, 0.5]);
    assert_eq!(case("Filter 1 Morph", 0.0, 1.0, 0.8), vec![0.0, 1.0, 0.25]);
    assert_eq!(case("Phase", 0.0, 1.0, 0.1), vec![1.0, 0.0, 0.5]);
    // not a suffix: no half-cycle value
    assert_eq!(case("XphaseY", 0.0, 1.0, 0.1), vec![1.0, 0.0]);
    assert_eq!(case("Morph", 0.0, 1.0, 0.1), vec![1.0, 0.0]);
}

#[test]
fn verdict_defaults_match_cpp() {
    let v = Verdict::default();
    assert_eq!(v.control, 0);
    assert_eq!(v.plain, -300.0);
    assert_eq!(v.best, -300.0);
    assert!(v.key.is_empty());
    assert!(v.note.is_empty());
}

#[test]
fn apply_pat_matches_cpp() {
    let run = |key: &str| {
        let mut p = Pattern::default();
        let text = apply_pat(key, &mut p);
        (p, text)
    };

    let (p, t) = run("pat:mono");
    assert_eq!(t.as_deref(), Some("a legato second note"));
    assert_eq!((p.keys, p.keys2), (vec![60], vec![64]));

    let (p, t) = run("pat:bend");
    assert_eq!(t.as_deref(), Some("the pitch wheel / PITCH knob up 2 semitones"));
    assert_eq!((p.bend, p.channel_pitch), (2.0, 200.0));

    let (p, t) = run("pat:mod");
    assert_eq!(t.as_deref(), Some("the mod wheel at full"));
    assert_eq!(p.mod_wheel, 1.0);

    let (p, t) = run("pat:vel:0.2x");
    assert_eq!(t.as_deref(), Some("velocity 0.2x"));
    assert_eq!(p.velocity, 0.2);
    let (p, t) = run("pat:vel:abc");
    assert_eq!(t.as_deref(), Some("velocity abc"));
    assert_eq!(p.velocity, 0.0);

    let (p, t) = run("pat:rel");
    assert_eq!(t.as_deref(), Some("a note-off velocity of 0.1"));
    assert_eq!(p.release_velocity, 0.1);

    let (p, t) = run("pat:long");
    assert_eq!(t.as_deref(), Some("the notes held 3.5 s"));
    assert_eq!((p.held_blocks, p.release_blocks), (300, 60));

    let (p, t) = run("pat:gap");
    assert_eq!(t.as_deref(), Some("a note, a gap, then another note"));
    assert_eq!((p.keys, p.keys2, p.first_off_block, p.second_block), (vec![60], vec![64], 6, 24));

    let (p, t) = run("pat:offline");
    assert_eq!(t.as_deref(), Some("rendered as an export (offline)"));
    assert!(p.offline);

    let (p, t) = run("pat:bpm");
    assert_eq!(t.as_deref(), Some("a tempo of 97 BPM (tempo-synced times differ from free ones at 120)"));
    assert_eq!(p.bpm, 97.0);

    let (p, t) = run("pat:retrig");
    assert_eq!(t.as_deref(), Some("the chord hit again while it sounds"));
    assert_eq!(p.keys2, p.keys);
    assert_eq!(p.second_block, 4);

    let (p, t) = run("pat:pads");
    assert_eq!(t.as_deref(), Some("every pad (keys 36…51)"));
    assert_eq!(p.keys, (36..=51).collect::<Vec<_>>());
    assert_eq!(p.keys2, p.keys);

    let (p, t) = run("pat:allkeys");
    assert_eq!(t.as_deref(), Some("every key (0…127: a drum engine's pads wherever they sit)"));
    assert_eq!(p.keys, (0..128).collect::<Vec<_>>());
    assert_eq!(p.keys2, p.keys);

    let (p, t) = run("pat:overlap");
    assert_eq!(t.as_deref(), Some("a second note over the first, the first let go"));
    assert_eq!((p.keys, p.keys2, p.second_block, p.first_off_block), (vec![60], vec![64], 6, 24));

    let (p, t) = run("pat:one");
    assert_eq!(t.as_deref(), Some("one key (60) alone"));
    assert_eq!((p.keys, p.keys2), (vec![60], vec![]));

    let (p, t) = run("pat:vlong");
    assert_eq!(t.as_deref(), Some("the notes held 13 s"));
    assert_eq!((p.held_blocks, p.release_blocks), (1100, 60));

    let (p, t) = run("pat:low");
    assert_eq!(t.as_deref(), Some("the chord two octaves down"));
    assert_eq!((p.keys, p.keys2), (vec![24, 36, 40, 43], vec![26, 38, 41, 45]));

    let (p, t) = run("pat:high");
    assert_eq!(t.as_deref(), Some("the chord two octaves up"));
    assert_eq!((p.keys, p.keys2), (vec![72, 84, 88, 91], vec![74, 86, 89, 93]));

    // combined keys apply in order
    let (p, t) = run("pat:low+pat:one");
    assert_eq!(t.as_deref(), Some("the chord two octaves down, one key (60) alone"));
    assert_eq!((p.keys, p.keys2), (vec![60], vec![]));

    // unknown or incomplete tokens
    for key in ["pat:nope", "pat:", "pat", "pat:vel"] {
        let (p, t) = run(key);
        assert_eq!(t, None, "{key}");
        assert_eq!(p.keys, vec![48, 60, 64, 67], "{key}");
    }
}

fn context_controls() -> Vec<ContextValue> {
    let meta = [
        ("Cutoff", 0, 0.0, 1.0),
        ("Resonance", 1, 0.0, 1.0),
        ("Master", 2, 0.0, 1.0),
        ("Volume", 3, 0.0, 1.0),
        ("Output", 4, 0.0, 1.0),
        ("Mute A", 5, 0.0, 1.0),
        ("Pan", 6, -1.0, 1.0),
        ("Drive", 7, 0.0, 1.0),
    ];
    meta.iter()
        .map(|&(name, index, low, high)| ContextValue {
            index,
            name: name.into(),
            low,
            high,
            value: 0.1,
        })
        .collect()
}

#[test]
fn context_set_hint_rand_match_cpp() {
    let hints = vec![
        Hint {
            note: "hint one".into(),
            sets: vec![(1, 0.25), (3, 0.75), (9, 0.5)],
            ..Default::default()
        },
        Hint {
            note: "hint two".into(),
            sets: vec![(0, 0.9)],
            ..Default::default()
        },
    ];
    let run = |key: &str, hints: &[Hint]| {
        let mut c = context_controls();
        let text = context_part(key, &mut c, 0, hints, InstrumentKind::Synth);
        (c, text)
    };

    let (c, t) = run("set:2:0.5", &hints);
    assert_eq!(t.as_deref(), Some("Master = 0.5"));
    assert_eq!(c[2].value, 0.5);

    // the target, out of range and a short key do nothing
    for key in ["set:0:0.5", "set:9:0.5", "set:2"] {
        let (c, t) = run(key, &hints);
        assert_eq!(t, None, "{key}");
        assert_eq!(c[2].value, 0.1, "{key}");
    }

    let (c, t) = run("set:2:abc", &hints);
    assert_eq!(t.as_deref(), Some("Master = 0"));
    assert_eq!(c[2].value, 0.0);

    // the C++ stream's 6 significant digits
    let (c, t) = run("set:2:0.196080625", &hints);
    assert_eq!(t.as_deref(), Some("Master = 0.196081"));
    assert_eq!(c[2].value, 0.196080625);

    let (c, t) = run("hint:0", &hints);
    assert_eq!(t.as_deref(), Some("hint one"));
    assert_eq!((c[1].value, c[3].value), (0.25, 0.75));
    // index 9 is no control here
    assert!(c.iter().all(|k| k.index != 9));

    // hint two sets control 0, the target: kept
    let (c, t) = run("hint:1", &hints);
    assert_eq!(t.as_deref(), Some("hint two"));
    assert_eq!(c[0].value, 0.1);

    let (_, t) = run("hint:9", &hints);
    assert_eq!(t, None);

    let (c, t) = run("rand:0", &hints);
    assert_eq!(t.as_deref(), Some("random setting 0"));
    assert_eq!(c[0].value, 0.1); // target: skipped, still drew
    assert_eq!(c[1].value, 0.196080625);
    assert_eq!(c[2].value, 0.1); // master: skipped
    assert_eq!(c[3].value, 0.1); // volume: skipped
    assert_eq!(c[4].value, 0.1); // output: skipped
    assert_eq!(c[5].value, 0.1); // mute: skipped
    assert_eq!(c[6].value, -0.924416542);
    assert_eq!(c[7].value, 0.584659457);

    let (c, _) = run("rand:1", &hints);
    assert_eq!(c[1].value, 0.479196966);
    assert_eq!(c[6].value, -0.159899235);
    assert_eq!(c[7].value, 0.599963844);
}

#[test]
fn context_rand_skips_the_transistor_bass_program_row() {
    let controls = || {
        [
            ("Cutoff", 0, 0.0, 1.0),
            ("Seq program", TB_PROGRAM, 0.0, 1.0),
            ("Pan", 6, 0.0, 1.0),
            ("Drive", 7, 0.0, 1.0),
        ]
        .iter()
        .map(|&(name, index, low, high)| ContextValue {
            index,
            name: name.into(),
            low,
            high,
            value: 0.0,
        })
        .collect::<Vec<_>>()
    };
    let run = |instrument| {
        let mut c = controls();
        let text = context_part("rand:0", &mut c, 0, &[], instrument);
        assert_eq!(text.as_deref(), Some("random setting 0"));
        c
    };
    let synth = run(InstrumentKind::Synth);
    assert_eq!(synth[3].value, 0.706179917);
    assert_eq!(synth[2].value, 0.364844859);
    assert_eq!(synth[1].value, 0.196080625);

    let tb = run(InstrumentKind::Transistorbass);
    assert_eq!(tb[1].value, 0.0); // the program row draws nothing and keeps its value
    assert_eq!(tb[2].value, 0.196080625);
    assert_eq!(tb[3].value, 0.364844859);
}

#[test]
fn context_matches_cpp() {
    use std::sync::Arc;

    use lynx_core::song::channel::ChannelDef;

    let names = [
        "Cutoff", "Resonance", "Master", "Volume", "Output", "Mute A", "Pan", "Drive",
    ];
    let lows = [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0];
    let highs = [1.0f32; 8];
    let controls: Vec<Control> = (0..8)
        .map(|i| Control {
            index: i as i32,
            name: names[i as usize].into(),
            low: lows[i as usize],
            high: highs[i as usize],
            get: Some(Arc::new(move |d: &ChannelDef| {
                d.model_params.get(i as usize).copied()
            })),
            set: Some(Arc::new(move |d: &mut ChannelDef, v| {
                d.model_params[i as usize] = v;
                true
            })),
            automatable: true,
        })
        .collect();
    let hints = vec![
        Hint {
            note: "hint one".into(),
            sets: vec![(1, 0.25), (3, 0.75), (9, 0.5)],
            ..Default::default()
        },
        Hint {
            note: "hint two".into(),
            sets: vec![(0, 0.9)],
            ..Default::default()
        },
    ];
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Synth;
    c.model_params = vec![0.1; 8];

    let run = |key: &str| {
        let mut ctx = ChannelDef::default();
        let mut p = Pattern::default();
        let text = context(key, &c, &controls, &hints, 0, &mut ctx, &mut p);
        (text, ctx.model_params, p)
    };

    let (t, params, p) = run("set:2:0.5");
    assert_eq!(t.as_deref(), Some("Master = 0.5"));
    close(params[2] as f64, 0.5, 0.0);
    assert_eq!((p.keys, p.keys2), (vec![48, 60, 64, 67], vec![50, 62, 65, 69]));

    let (t, params, _) = run("hint:0");
    assert_eq!(t.as_deref(), Some("hint one"));
    close(params[1] as f64, 0.25, 0.0);
    close(params[3] as f64, 0.75, 0.0);
    // index 9 is no control here
    close(params[0] as f64, 0.1f32 as f64, 0.0);

    // hint two sets control 0, the target: kept
    let (t, params, _) = run("hint:1");
    assert_eq!(t.as_deref(), Some("hint two"));
    close(params[0] as f64, 0.1f32 as f64, 0.0);

    let (t, params, _) = run("rand:0");
    assert_eq!(t.as_deref(), Some("random setting 0"));
    close(params[0] as f64, 0.1f32 as f64, 0.0); // target: skipped, still drew
    close(params[1] as f64, 0.196080625, 1e-6);
    close(params[6] as f64, -0.924416542, 1e-6);
    close(params[7] as f64, 0.584659457, 1e-6);

    let (_, params, _) = run("rand:1");
    close(params[1] as f64, 0.479196966, 1e-6);
    close(params[6] as f64, -0.159899235, 1e-6);
    close(params[7] as f64, 0.599963844, 1e-6);

    let (t, _, p) = run("pat:mono");
    assert_eq!(t.as_deref(), Some("a legato second note"));
    assert_eq!((p.keys, p.keys2), (vec![60], vec![64]));

    // combined: the channel edits in order, then the pattern
    let (t, params, p) = run("set:2:0.5+hint:0+rand:1+pat:mono");
    assert_eq!(
        t.as_deref(),
        Some("Master = 0.5, hint one, random setting 1, a legato second note")
    );
    close(params[1] as f64, 0.479196966, 1e-6);
    close(params[2] as f64, 0.5, 0.0);
    close(params[3] as f64, 0.75, 0.0);
    close(params[6] as f64, -0.159899235, 1e-6);
    close(params[7] as f64, 0.599963844, 1e-6);
    assert_eq!((p.keys, p.keys2), (vec![60], vec![64]));

    // keys that do not apply leave nothing edited
    for key in ["pat:nope", "set:0:0.5", "set:9:0.5", "set:2"] {
        let (t, params, p) = run(key);
        assert_eq!(t, None, "{key}");
        assert!(params.iter().all(|&v| v == 0.1), "{key}");
        assert_eq!(p.keys, vec![48, 60, 64, 67], "{key}");
    }
}

fn close(got: f64, want: f64, tol: f64) {
    assert!(
        (got - want).abs() <= tol,
        "got {got:.17}, want {want:.17} (tol {tol})"
    );
}

#[test]
fn hint_apply_matches_cpp() {
    use std::sync::Arc;

    use lynx_core::song::channel::ChannelDef;

    let mut d = ChannelDef::default();
    d.model_params = vec![0.1, 0.1];
    let h = Hint {
        note: "h".into(),
        apply: Some(Arc::new(|c: &mut ChannelDef| c.model_params[1] = 0.9)),
        ..Default::default()
    };
    h.apply(&mut d);
    assert_eq!(d.model_params[1], 0.9);

    // no apply function: nothing happens
    Hint::default().apply(&mut d);
    assert_eq!(d.model_params[1], 0.9);
}

#[test]
fn move_in_stops_at_the_first_wake() {
    let mut seen = Vec::new();
    let best = move_in(&[0.1, 0.2, 0.3, 0.4], |v| {
        seen.push(v);
        Some(match v {
            0.1 => -100.0,
            0.2 => -50.0,
            0.3 => -40.0,
            _ => -30.0,
        })
    });
    assert_eq!(best, -50.0);
    assert_eq!(seen, vec![0.1, 0.2]); // 0.2 passed -60

    // a failed set (None) is skipped, the search goes on
    let mut seen = Vec::new();
    let best = move_in(&[0.1, 0.2, 0.3, 0.4], |v| {
        seen.push(v);
        match v {
            0.1 => Some(-100.0),
            0.2 => None,
            0.3 => Some(-70.0),
            _ => Some(-59.0),
        }
    });
    assert_eq!(best, -59.0);
    assert_eq!(seen, vec![0.1, 0.2, 0.3, 0.4]);

    // nothing passes: every value is kept in the best
    let best = move_in(&[0.1, 0.2], |v| Some(if v == 0.1 { -100.0 } else { -200.0 }));
    assert_eq!(best, -100.0);
}

#[test]
fn move_in_control_reads_sets_and_renders() {
    use std::sync::Arc;

    use lynx_core::song::channel::ChannelDef;

    let control = |fail_at: Option<f32>| Control {
        index: 0,
        name: "X".into(),
        low: 0.0,
        high: 1.0,
        get: Some(Arc::new(|d: &ChannelDef| d.model_params.first().copied())),
        set: Some(Arc::new(move |d: &mut ChannelDef, v| {
            if fail_at == Some(v) {
                return false;
            }
            d.model_params[0] = v;
            true
        })),
        automatable: true,
    };
    let mut d = ChannelDef::default();
    d.model_params = vec![0.5];

    // valuesFrom(0.5) = [1, 0]; the first passes -60, so the second is not rendered
    let mut rendered = Vec::new();
    let best = move_in_control(&control(None), &mut d, |c: &ChannelDef| {
        rendered.push(c.model_params[0]);
        if c.model_params[0] == 1.0 {
            -10.0
        } else {
            -200.0
        }
    });
    assert_eq!(best, -10.0);
    assert_eq!(rendered, vec![1.0]);

    // setting 1 fails: it is skipped, 0 is rendered
    d.model_params = vec![0.5];
    let mut rendered = Vec::new();
    let best = move_in_control(&control(Some(1.0)), &mut d, |c: &ChannelDef| {
        rendered.push(c.model_params[0]);
        -70.0
    });
    assert_eq!(best, -70.0);
    assert_eq!(rendered, vec![0.0]);

    // no getter value: no move
    d.model_params.clear();
    assert_eq!(move_in_control(&control(None), &mut d, |_| 0.0), -300.0);
}

// --- hintsFor: expected values from a C++ probe compiled against tools/CtlWake.h (the probe's
// controls were ctlaudit::editorControls of a fresh channel per engine; here the controls are
// the synthetic name/index list those editor lists resolve the hints' sets through, in
// hints_names.tsv, plus the apply-only names).

const HINT_KINDS: &[(InstrumentKind, &str)] = &[
    (InstrumentKind::Harmor, "harmor"),
    (InstrumentKind::Ogun, "ogun"),
    (InstrumentKind::Kepler, "kepler"),
    (InstrumentKind::Slayer, "slayer"),
    (InstrumentKind::Sawer, "sawer"),
    (InstrumentKind::Toxic, "toxic"),
    (InstrumentKind::Transistorbass, "transistorbass"),
    (InstrumentKind::Drumaxx, "drumaxx"),
    (InstrumentKind::KeplerExo, "keplerExo"),
    (InstrumentKind::Sytrus, "sytrus"),
    (InstrumentKind::Poizone, "poizone"),
    (InstrumentKind::Granulizer, "granulizer"),
    (InstrumentKind::Morphine, "morphine"),
    (InstrumentKind::PocketSuperSaw, "pocketSuperSaw"),
    (InstrumentKind::Tetra, "tetra"),
    (InstrumentKind::Helix, "helix"),
    (InstrumentKind::Braid, "braid"),
    (InstrumentKind::Synth, "synth"),
];

fn hint_controls(probe_name: &str) -> Vec<Control> {
    let mut out: Vec<Control> = Vec::new();
    let push = |name: &str, index: i32, out: &mut Vec<Control>| {
        if !out.iter().any(|c: &Control| c.name == name) {
            out.push(Control {
                index,
                name: name.to_string(),
                ..Default::default()
            });
        }
    };
    for line in include_str!("hints_names.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() == 3 && f[0] == probe_name {
            push(f[2], f[1].parse().unwrap(), &mut out);
        }
    }
    // the apply-only names (the probe's editor lists carry them; no set names them)
    let mut next = 20_000i32;
    let mut extra = |name: String, out: &mut Vec<Control>| {
        if !out.iter().any(|c| c.name == name) {
            out.push(Control {
                index: next,
                name,
                ..Default::default()
            });
            next += 1;
        }
    };
    match probe_name {
        "sawer" => {
            for k in 1..=6 {
                for part in ["source", "amount", "destination"] {
                    extra(format!("Mod {k} {part}"), &mut out);
                }
            }
        }
        "transistorbass" => {
            for i in 1..=16 {
                for part in ["gate", "note", "accent"] {
                    extra(format!("Step {i} {part}"), &mut out);
                }
            }
        }
        "toxic" => {
            for i in 3..=64 {
                extra(format!("Seq step {i}"), &mut out);
            }
            for k in 1..=8 {
                for part in ["source", "destination", "amount"] {
                    extra(format!("Mod {k} {part}"), &mut out);
                }
            }
        }
        _ => {}
    }
    out
}

#[test]
fn hints_for_matches_cpp_probe() {
    let mut dump = String::new();
    for &(kind, name) in HINT_KINDS {
        let controls = hint_controls(name);
        let hints = hints_for(kind, &controls, Some("/factory"));
        dump += &format!("KIND {name} hints={}\n", hints.len());
        for (i, h) in hints.iter().enumerate() {
            dump += &format!(
                "H {name} {i} note=\"{}\" pat=\"{}\" scope=\"{}\" apply={} sets=",
                h.note,
                h.pattern,
                h.scope,
                if h.apply.is_some() { 1 } else { 0 }
            );
            for &(idx, v) in &h.sets {
                dump += &format!("[{idx}]={:08x}", v.to_bits());
            }
            dump += "\n";
        }
    }
    assert_eq!(dump, include_str!("hints_expected.txt"));
}

#[test]
fn hints_for_without_controls_keeps_pattern_hints() {
    // named() keeps a hint with a pattern even when no set resolves
    let ogun = hints_for(InstrumentKind::Ogun, &[], None);
    assert_eq!(ogun.len(), 1);
    assert_eq!(ogun[0].pattern, "pat:bpm");
    assert!(ogun[0].sets.is_empty());
    // no pattern and no sets: dropped
    assert!(hints_for(InstrumentKind::Slayer, &[], None).is_empty());
    assert!(hints_for(InstrumentKind::Synth, &[], None).is_empty());
    assert_eq!(hints_for(InstrumentKind::Harmor, &[], None).len(), 1);
}

fn rec_control(name: &str, index: usize, low: f32, high: f32) -> Control {
    use std::sync::Arc;
    use lynx_core::song::channel::ChannelDef;
    Control {
        index: index as i32,
        name: name.to_string(),
        low,
        high,
        get: Some(Arc::new(move |d: &ChannelDef| {
            d.model_params.get(index).copied()
        })),
        set: Some(Arc::new(move |d: &mut ChannelDef, v| {
            if index >= d.model_params.len() {
                d.model_params.resize(index + 1, 0.0);
            }
            d.model_params[index] = v;
            true
        })),
        automatable: true,
    }
}

fn hint_by_note<'a>(hints: &'a [Hint], note: &str) -> &'a Hint {
    hints.iter().find(|h| h.note == note).unwrap_or_else(|| panic!("no hint {note:?}"))
}

#[test]
fn hints_for_apply_toxic_sequencer_and_mod_slot() {
    use lynx_core::song::channel::ChannelDef;
    let mut controls = vec![rec_control("Seq play", 0, 0.0, 1.0)];
    for i in 1..=64 {
        controls.push(rec_control(&format!("Seq step {i}"), i, 0.0, 1.0));
    }
    let hints = hints_for(InstrumentKind::Toxic, &controls, None);
    let mut d = ChannelDef::default();
    d.model_params = vec![0.0; 65];
    hint_by_note(&hints, "the sequencer playing 64 rising steps").apply(&mut d);
    assert_eq!(d.model_params[0], 1.0);
    assert_eq!(d.model_params[1], 31.0 / 50.0);
    assert_eq!(d.model_params[64], 34.0 / 50.0);

    let controls = vec![
        rec_control("Mod 1 source", 0, 0.0, 127.0),
        rec_control("Mod 1 destination", 1, 0.0, 127.0),
        rec_control("Mod 1 amount", 2, 0.0, 1.0),
        rec_control("Cutoff", 3, 0.0, 1.0),
        rec_control("LFO 1 speed", 4, 0.0, 1.0),
        rec_control("Resonance", 5, 0.0, 1.0),
    ];
    let hints = hints_for(InstrumentKind::Toxic, &controls, None);
    let mut d = ChannelDef::default();
    d.model_params = vec![0.0; 6];
    hint_by_note(&hints, "Mod 1: LFO 1 on the cutoff").apply(&mut d);
    assert_eq!(d.model_params, vec![2.0, 16.0, 1.0, 0.3, 0.5, 0.0]);
}

#[test]
fn hints_for_apply_sawer_mod_slot() {
    use lynx_core::song::channel::ChannelDef;
    let controls = vec![
        rec_control("Mod 3 amount", 0, 0.0, 1.0),
        rec_control("Mod 3 destination", 1, 0.0, 127.0),
        rec_control("Mod 3 source", 2, 0.0, 127.0),
    ];
    let hints = hints_for(InstrumentKind::Sawer, &controls, None);
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].note, "Mod 3: velocity to the cutoff at full amount");
    let mut d = ChannelDef::default();
    d.model_params = vec![0.0; 3];
    hints[0].apply(&mut d);
    assert_eq!(d.model_params, vec![1.0, 27.0, 1.0]); // amount, destination, source
}

#[test]
fn hints_for_apply_tetra_user_wave_matches_cpp() {
    use lynx_core::song::channel::ChannelDef;
    let controls = hint_controls("tetra");
    let hints = hints_for(InstrumentKind::Tetra, &controls, None);
    let mut d = ChannelDef::default();
    hint_by_note(&hints, "every operator on, its user wave a saw").apply(&mut d);
    // C++ probe: size=452 harm0=1 harm1=0x1p-1 harm63=0x1p-6 (harmonicsBase 196), alg=0, vol=0x1.013798p-2
    assert_eq!(d.model_params.len(), 452);
    assert_eq!(d.model_params[196], 1.0);
    assert_eq!(d.model_params[197], 0.5);
    assert_eq!(d.model_params[196 + 63], 1.0 / 64.0);
    assert_eq!(d.model_params[3 * 64 + 196 + 63], 1.0 / 64.0);
    assert_eq!(d.model_params[116], 0.0); // algorithm
    assert_eq!(d.model_params[117], 0.251188643f32); // volume
    assert_eq!(d.model_params[30], 0.00031622799f32); // operator B level: the -70 dB floor
}

#[test]
fn hints_for_apply_helix_routed_and_samples_match_cpp() {
    use lynx_core::song::channel::ChannelDef;
    use lynx_core_g::wavetable as wt;
    let controls = hint_controls("helix");
    let hints = hints_for(InstrumentKind::Helix, &controls, None);

    let mut d = ChannelDef::default();
    hint_by_note(&hints, "Env 2 slow and shaped, on oscillator 1's pitch and filter 1").apply(&mut d);
    // C++ probe: size=2157, both cells routed (0.3 / 0.5)
    assert_eq!(d.model_params.len(), wt::STATE_SIZE as usize);
    assert_eq!(d.model_params[wt::matrix_index(wt::tgt::OSC_PITCH, wt::src::ENV2) as usize], 0.3f32);
    assert_eq!(d.model_params[wt::matrix_index(wt::tgt::FILTER_FREQ, wt::src::ENV2) as usize], 0.5f32);

    // C++ probe: sample ps=26489, first bytes 484c58320100534d504c6b6700000000
    let mut d = ChannelDef::default();
    hint_by_note(&hints, "Helix+ 2: the sample on (a falling tone)").apply(&mut d);
    let st = d.plugin_state.as_slice();
    assert_eq!(st.len(), 26489);
    assert_eq!(&st[..16], b"HLX2\x01\x00SMPLk\x67\x00\x00\x00\x00");

    // C++ probe: rich ps=35309, first bytes 484c58320100534d504cdf8900000000
    let mut d = ChannelDef::default();
    hint_by_note(&hints, "Helix 3: the spectral oscillator on (a rich falling tone), a band of four partials")
        .apply(&mut d);
    let st = d.plugin_state.as_slice();
    assert_eq!(st.len(), 35309);
    assert_eq!(&st[..16], b"HLX2\x01\x00SMPL\xdf\x89\x00\x00\x00\x00");
}

#[test]
fn hints_for_apply_braid_mod_cells_match_cpp() {
    use lynx_core::song::channel::ChannelDef;
    let controls = hint_controls("braid");
    let hints = hints_for(InstrumentKind::Braid, &controls, None);
    let mut d = ChannelDef::default();
    hint_by_note(&hints, "A mod envelope slow and shaped, on its filter and pitch").apply(&mut d);
    // C++ probe: size=1074, filter cell 0x1.333334p-1 (0.6), pitch cell 0x1.333334p-2 (0.3)
    assert_eq!(d.model_params.len(), 1074);
    let m = lynx_formats::als_devices::braid_matrix_index;
    assert_eq!(d.model_params[m(5, 1)], 0.6f32);
    assert_eq!(d.model_params[m(1, 1)], 0.3f32);
    // the defaults the grow filled from (C++ braidDefaults spot values)
    let def: Vec<f32> = lynx_formats::als_devices::braid_defaults().iter().map(|v| *v as f32).collect();
    assert_eq!(def[m(1, 12)], 0.14583333f32); // pitch <- pitch bend
    assert_eq!(def[m(24, 10)], 0.5f32); // volume <- velocity
}

#[test]
fn hints_for_apply_granulizer_and_noop_states() {
    use lynx_core::song::channel::ChannelDef;
    let hints = hints_for(InstrumentKind::Granulizer, &[], None);
    let mut d = ChannelDef::default();
    hints[0].apply(&mut d);
    assert_eq!(d.sampler.stretch_beats, 4.0);

    // harmor part B / morphine noise on states that do not parse: no-ops, no panic
    let mut d = ChannelDef::default();
    hints_for(InstrumentKind::Harmor, &[], None)[0].apply(&mut d);
    assert!(d.plugin_state.is_empty());
    hints_for(InstrumentKind::Morphine, &[], Some("/factory"))[0].apply(&mut d);
    assert!(d.plugin_state.is_empty());
    assert!(d.sample_path.is_empty());
    // no factory root (the null flAccess): also a no-op
    hints_for(InstrumentKind::Morphine, &[], None)[0].apply(&mut d);
    assert!(d.sample_path.is_empty());
}

fn tb_state() -> Vec<u8> {
    // the C++ probe's synthetic state (wrapper 1, engine chunk, version 1) — program at byte 30
    fn p32(b: &mut Vec<u8>, v: i32) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pu32(b: &mut Vec<u8>, v: u32) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pu64(b: &mut Vec<u8>, v: u64) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pi16(b: &mut Vec<u8>, v: i16) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pf32(b: &mut Vec<u8>, v: f32) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pf64(b: &mut Vec<u8>, v: f64) { b.extend_from_slice(&v.to_le_bytes()); }
    fn pstr(b: &mut Vec<u8>, s: &str) {
        p32(b, s.len() as i32 + 1);
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    }
    let mut body: Vec<u8> = Vec::new();
    pi16(&mut body, 1);
    p32(&mut body, 3);
    p32(&mut body, 4);
    body.push(0);
    for k in 0..128 {
        pi16(&mut body, 0);
        pstr(&mut body, "p");
        p32(&mut body, k % 128);
        p32(&mut body, k % 128);
        p32(&mut body, 0);
    }
    for _ in 0..128 {
        for _ in 0..2 {
            pstr(&mut body, "n");
            for _ in 0..100 {
                pf32(&mut body, 0.5);
            }
        }
    }
    for _ in 0..128 {
        pi16(&mut body, 0);
        pstr(&mut body, "s");
        pi16(&mut body, 0);
        p32(&mut body, 16);
        for _ in 0..32 {
            pi16(&mut body, 0);
            body.push(0);
            p32(&mut body, 60);
            body.push(1);
            pf64(&mut body, 0.25);
            pf32(&mut body, 0.8);
        }
        pf64(&mut body, 125.0);
        body.push(1);
        pf64(&mut body, 0.0);
    }
    p32(&mut body, 0);
    let mut payload: Vec<u8> = Vec::new();
    pu32(&mut payload, 7);
    pu64(&mut payload, body.len() as u64);
    payload.extend_from_slice(&body);
    let mut st: Vec<u8> = Vec::new();
    pu32(&mut st, 1);
    pu32(&mut st, 2);
    pu64(&mut st, payload.len() as u64);
    st.extend_from_slice(&payload);
    st
}

#[test]
fn hints_for_apply_transistor_bass_program_matches_cpp() {
    use lynx_core::song::channel::ChannelDef;
    // C++ probe on this state: programAt = 30, select(60) writes 60 at 30 and 34; truncated: refused
    let mut controls = vec![rec_control("Sequencer", 0, 0.0, 1.0)];
    for i in 1..=16 {
        controls.push(rec_control(&format!("Step {i} gate"), i as usize, 0.0, 1.0));
        controls.push(rec_control(&format!("Step {i} note"), 100 + i as usize, 0.0, 1.0));
        controls.push(rec_control(&format!("Step {i} accent"), 200 + i as usize, 0.0, 1.0));
    }
    let hints = hints_for(InstrumentKind::Transistorbass, &controls, None);
    let mut d = ChannelDef::default();
    d.model_params = vec![0.0; 300];
    d.plugin_state = tb_state().into();
    hint_by_note(&hints, "the sequencer on, the edited program's 16 steps gated on rising notes")
        .apply(&mut d);
    let st = d.plugin_state.as_slice();
    assert_eq!(i32::from_le_bytes(st[30..34].try_into().unwrap()), 60);
    assert_eq!(i32::from_le_bytes(st[34..38].try_into().unwrap()), 60);
    assert_eq!(d.model_params[0], 1.0); // Sequencer
    assert_eq!(d.model_params[1], 1.0); // Step 1 gate
    assert_eq!(d.model_params[101], (1.0f32 / 11.0) * 0.09f32); // Step 1 note, ranged

    // truncated state: the selection is refused, the bytes stay
    let mut d = ChannelDef::default();
    d.model_params = vec![0.0; 300];
    let mut truncated = tb_state();
    truncated.truncate(truncated.len() - 10);
    let before = truncated.clone();
    d.plugin_state = truncated.into();
    hint_by_note(&hints, "the sequencer on, the note playing the edited program").apply(&mut d);
    assert_eq!(d.plugin_state.as_slice(), before.as_slice());
}
