use super::*;

use lynx_core::song::mixer::EffectKind;

// Expected values from a C++ probe compiled against tools/FxAudit.h and
// build-cpp/liblynx_core.a.

fn close(got: f64, want: f64, tol: f64) {
    assert!(
        (got - want).abs() <= tol,
        "got {got:.17}, want {want:.17} (tol {tol})"
    );
}

fn out(l: &[f32], r: &[f32]) -> Output {
    Output {
        l: l.to_vec(),
        r: r.to_vec(),
        ..Default::default()
    }
}

#[test]
fn programme_small_matches_cpp() {
    let p = programme(0.05, 0.02);
    assert_eq!(p.frames(), 7497);
    assert_eq!(p.segment, 2205);
    assert_eq!(p.pad_middle(), 3307);

    let mut e = 0.0f64;
    let mut peak = 0.0f32;
    for &x in &p.l {
        e += x as f64 * x as f64;
        peak = peak.max(x.abs());
    }
    close((e / p.l.len() as f64).sqrt(), 0.1113466808790613, 1e-9);
    close(peak as f64, 0.29774880409240723, 1e-6);

    // (frame, left, right, side-chain left, right key, second side input)
    let cases: [(usize, f32, f32, f32, f32, f32); 10] = [
        (0, -0.017038673, -0.0073022889, 0.0, 0.0, -0.18883881),
        (1, 0.051865198, 0.024743224, 0.042724971, 0.0, -0.18647851),
        (7, -0.023752481, 0.0073274905, 0.29737884, 0.0, -0.17231672),
        (100, 0.17620412, 0.17577365, 1.7029916, 0.0, 0.047191147),
        (2204, 0.11697196, 0.11770389, 1.1478068, 0.0, 0.10345238),
        (2205, 0.014177691, 0.026069794, 1.137943, 0.0, -0.020079861),
        (4000, 0.037878893, 0.25138083, 0.75232744, 0.0, 0.062204044),
        (6614, 0.15639326, 0.13834134, 0.41460687, 0.72904605, 0.06329266),
        (6615, 0.0, 0.0, 0.40999872, 0.74264365, 0.0),
        (7496, 0.0, 0.0, 0.23037736, -0.32932886, 0.0),
    ];
    for (i, l, r, scl, scr, sc2) in cases {
        assert!((p.l[i] - l).abs() < 2e-6, "l[{i}] {} vs {l}", p.l[i]);
        assert!((p.r[i] - r).abs() < 2e-6, "r[{i}] {} vs {r}", p.r[i]);
        assert!((p.sc_l[i] - scl).abs() < 2e-6, "scL[{i}] {} vs {scl}", p.sc_l[i]);
        assert!((p.sc_r[i] - scr).abs() < 2e-6, "scR[{i}] {} vs {scr}", p.sc_r[i]);
        assert!((p.sc2_l[i] - sc2).abs() < 2e-6, "sc2L[{i}] {} vs {sc2}", p.sc2_l[i]);
    }
}

#[test]
fn programme_default_matches_cpp() {
    let p = programme(0.6, 0.25);
    assert_eq!(p.frames(), 90405);
    assert_eq!(p.segment, 26460);
    let mut e = 0.0f64;
    for &x in &p.l {
        e += x as f64 * x as f64;
    }
    close((e / p.l.len() as f64).sqrt(), 0.11370038378443215, 1e-9);
}

#[test]
fn rel_diff_db_matches_cpp() {
    let a = [0.1f32, -0.2, 0.3, 0.0];
    let b = [0.1f32, -0.1, 0.25, 0.0];
    close(rel_diff_db_default(&a, &b), -8.1954388690762325, 1e-12);
    close(rel_diff_db(&a, &b, 1e-3), -8.1954388690762325, 1e-12);
    close(rel_diff_db_default(&a, &a), -300.0, 0.0);
    // the floor: a zero reference
    close(rel_diff_db(&[1.0], &[0.0], 1e-12), 120.0, 1e-12);
    close(rel_diff_db(&[1.0], &[0.0], 1e-3), 30.0, 1e-12);
}

#[test]
fn output_measures_match_cpp() {
    let o = out(
        &[0.1, -0.2, 0.3, 0.0, -0.5, 0.25, 0.0, 0.0],
        &[0.05, 0.1, -0.3, 0.2, 0.0, -0.25, 0.0, 0.0],
    );
    let q = out(
        &[0.1, -0.1, 0.25, 0.0, -0.4, 0.25, 0.0, 0.0],
        &[0.05, 0.1, -0.2, 0.1, 0.0, -0.2, 0.0, 0.0],
    );
    close(audio_diff_db(&o, &q), -9.5691508813986221, 1e-12);
    close(peak_of(&o), 0.5, 0.0);
    close(dc_of(&o), 0.025000000838190317, 1e-15);
    close(stereo_diff_db(&o, &q), -11.707948858596174, 1e-12);
    close(stereo_diff_db(&o, &o), -300.0, 0.0);
    close(audio_diff_db(&o, &o), -300.0, 0.0);
    close(max_step(&o, 0, 8), 0.75, 1e-15);
    close(max_step(&o, 3, 7), 0.75, 1e-15);
}

#[test]
fn octave_bands_match_cpp() {
    let mut o = Output::default();
    o.l.resize(5000, 0.0);
    o.r.resize(5000, 0.0);
    for i in 0..5000 {
        let t = i as f64;
        o.l[i] = (0.3 * (2.0 * PI * 440.0 * t / 44100.0).sin()
            + 0.1 * (2.0 * PI * 3000.0 * t / 44100.0).sin()) as f32;
        o.r[i] = (0.2 * (2.0 * PI * 880.0 * t / 44100.0).sin()) as f32;
    }
    let bands = octave_bands(&o);
    let want = [
        5.5436823995693972e-05,
        0.00014788244139594321,
        0.00082394736085928885,
        0.24552888565740694,
        17685.8338390588,
        7860.477930644277,
        0.001265912871724546,
        1965.1187166726866,
        1.382546547864646e-09,
        1.7022460086068141e-11,
    ];
    for (got, want) in bands.iter().zip(want) {
        assert!(
            (got - want).abs() <= want.abs().max(1.0) * 1e-9,
            "band {got} vs {want}"
        );
    }
    let mut q = o.clone();
    for x in &mut q.l {
        *x *= 0.5;
    }
    close(band_diff_db(&bands, &octave_bands(&q)), 6.0245497063375177, 1e-9);
}

#[test]
fn values_to_test_matches_cpp() {
    let c = Control {
        name: "Cutoff".into(),
        values: vec![0.0, 0.5, 1.0],
        ..Default::default()
    };
    assert_eq!(values_to_test(&c, 0.0, false), vec![0.5, 1.0]);
    assert_eq!(values_to_test(&c, 0.0, true), vec![1.0]);
    assert_eq!(values_to_test(&c, 0.3, false), vec![0.0, 0.5, 1.0]);
    assert_eq!(values_to_test(&c, 0.3, true), vec![1.0, 0.0]);
    assert_eq!(values_to_test(&c, 0.7, true), vec![0.0, 1.0]);
    assert_eq!(values_to_test(&c, 1.0, true), vec![0.0]);

    let ph = Control {
        name: "Osc 1 phase".into(),
        ..c.clone()
    };
    let phase_quick = values_to_test(&ph, 0.7, true);
    assert_eq!(phase_quick.len(), 1);
    assert!((phase_quick[0] - 0.2).abs() < 1e-6);

    let mut ch = Control {
        name: "Mode".into(),
        r#type: Type::Choice,
        values: vec![0.0, 0.25, 0.5, 0.75, 1.0],
        texts: ["a", "b", "b", "c", "d"].iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    assert_eq!(values_to_test(&ch, 0.0, false), vec![0.25, 0.5, 0.75, 1.0]);
    // 0.5 reads as "b", like 0.25: the 0.25 option is the current one
    assert_eq!(values_to_test(&ch, 0.26, false), vec![0.0, 0.75, 1.0]);
    assert_eq!(values_to_test(&ch, 0.5, false), vec![0.0, 0.75, 1.0]);
    ch.momentary = true;
    assert_eq!(
        values_to_test(&ch, 0.26, false),
        vec![0.0, 0.25, 0.5, 0.75, 1.0]
    );
}

#[test]
fn condition_holds_matches_cpp() {
    let k = Condition {
        lo: 0.2,
        hi: 0.5,
        ..Default::default()
    };
    assert!(k.holds(0.2));
    assert!(!k.holds(0.5));
    assert!(!k.holds(0.51));
    assert!(!k.holds(0.1));
    let k1 = Condition {
        lo: 0.2,
        hi: 1.0,
        ..Default::default()
    };
    assert!(k1.holds(0.2));
    assert!(k1.holds(1.0)); // (the top is included when hi is 1)
    assert!(!k1.holds(0.1));
}

#[test]
fn name_filters_match_cpp() {
    let cases = [
        ("Cutoff", false, false),
        ("Meter", true, false),
        ("VU", true, false),
        ("Display level", true, true),
        ("Vu", true, false),
        ("Output gain", false, true),
        ("Dry/Wet", false, true),
        ("Frequency", false, false),
        ("Analyzer", true, false),
    ];
    for (name, na, keep) in cases {
        assert_eq!(non_audio(name), na, "{name}");
        assert_eq!(keep_in_context(name), keep, "{name}");
    }
}

#[test]
fn status_and_text_helpers_match_cpp() {
    assert_eq!(status_text(Status::Ok), "ok");
    assert_eq!(status_text(Status::Dependent), "dependent-ok");
    assert_eq!(status_text(Status::NonAudio), "non-audio");
    assert_eq!(status_text(Status::Dead), "DEAD");
    assert_eq!(clean("a\tb\nc|d"), "a b c d");
    assert_eq!(split("a,b,,c,"), vec!["a", "b", "", "c", ""]);
    assert_eq!(split(""), vec![""]);
    assert_eq!(split("one"), vec!["one"]);
}

#[test]
fn change_measures_match_cpp() {
    close(threshold(-300.0), -60.0, 0.0);
    close(threshold(-55.0), -45.0, 0.0);
    close(threshold(-20.0), -10.0, 0.0);

    let mut c = Change {
        audio: -40.0,
        send: -50.0,
        ctl: -70.0,
        ..Default::default()
    };
    close(move_of(&c), -40.0, 0.0);
    c.latency = true;
    close(move_of(&c), 0.0, 0.0);

    let o = out(
        &[0.1, -0.2, 0.3, 0.0, -0.5, 0.25, 0.0, 0.0],
        &[0.05, 0.1, -0.3, 0.2, 0.0, -0.25, 0.0, 0.0],
    );
    let q = out(
        &[0.1, -0.1, 0.25, 0.0, -0.4, 0.25, 0.0, 0.0],
        &[0.05, 0.1, -0.2, 0.1, 0.0, -0.2, 0.0, 0.0],
    );
    let m = measure(&o, &q, 0.5, "half".into());
    close(m.audio, -9.5691508813986221, 1e-12);
    close(m.send, -300.0, 0.0);
    close(m.ctl, -300.0, 0.0);
    close(m.band, 0.0, 0.0);
    close(m.stereo, -11.707948858596174, 1e-12);
    close(m.peak, 0.5, 0.0);
    close(m.dc, 0.025000000838190317, 1e-15);
    assert!(m.finite);
    assert!(!m.latency);
    assert_eq!(m.text, "half");
}

#[test]
fn effect_kind_helpers_match_cpp() {
    for k in [
        EffectKind::PeakController,
        EffectKind::FormulaController,
        EffectKind::WaveCandy,
        EffectKind::Visualizer,
        EffectKind::XyController,
        EffectKind::XyzController,
        EffectKind::ControlSurface,
        EffectKind::BigClock,
        EffectKind::Tuner,
        EffectKind::HtmlNotebook,
    ] {
        assert!(is_no_sound(k), "{k:?}");
    }
    assert!(!is_no_sound(EffectKind::Eq));
    assert!(!is_no_sound(EffectKind::Plugin));

    let cases = [
        (EffectKind::Plugin, Some("a hosted plugin")),
        (EffectKind::Parallel, Some("a container (its children are audited on their own)")),
        (EffectKind::Patcher, Some("a container (its nodes are audited on their own)")),
        (EffectKind::HardwareInsert, Some("needs an audio device (round trip through hardware)")),
        (EffectKind::WaveCandy, Some("visual only: no sound, no control output")),
        (EffectKind::Visualizer, Some("visual only: no sound, no control output")),
        (EffectKind::BigClock, Some("visual only: no sound, no control output")),
        (EffectKind::HtmlNotebook, Some("visual only: no sound, no control output")),
        (EffectKind::Tuner, Some("visual only: no sound, no control output")),
        (EffectKind::Edison, Some("a recorder / editor: its controls act on its own recording and playback, the input passes through")),
        (EffectKind::Eq, None),
    ];
    for (k, want) in cases {
        assert_eq!(skip_reason(k), want, "{k:?}");
    }

    assert_eq!(surveyed_param_count(EffectKind::LynxTune), 95);
    assert_eq!(surveyed_param_count(EffectKind::Eq), 1 << 30);
}

#[test]
fn rand_prerequisite_matches_cpp() {
    let controls: Vec<Control> = (0..4)
        .map(|i| Control {
            param: i,
            name: format!("C{i}"),
            ..Default::default()
        })
        .collect();
    let got = rand_prerequisite(&controls, 3, 3, 1 << 30);
    assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), vec![0, 1, 2]);
    close(got[0].1 as f64, 0.274131954, 1e-9);
    close(got[1].1 as f64, 0.763532579, 1e-9);
    close(got[2].1 as f64, 0.326452434, 1e-9);

    // a master control keeps its value and draws no number
    let controls: Vec<Control> = [("C0", 0), ("Master", 1), ("C2", 2)]
        .iter()
        .map(|&(name, param)| Control {
            param,
            name: name.into(),
            ..Default::default()
        })
        .collect();
    let got = rand_prerequisite(&controls, 3, 3, 1 << 30);
    assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), vec![0, 2]);
    close(got[0].1 as f64, 0.274131954, 1e-9);
    close(got[1].1 as f64, 0.763532579, 1e-9);
}

#[test]
fn prerequisite_keys_match_cpp() {
    let run = |key: &str, target: i32| {
        let mut ro = RunOptions::default();
        let action = prerequisite(key, target, 0, &mut ro);
        (action, ro)
    };

    let (a, ro) = run("move:5:0.75", 3);
    assert_eq!(a, Some(Prerequisite::Move { param: 5, value: 0.75 }));
    assert_eq!((ro.move_param, ro.move_value), (5, 0.75));

    // the target is refused, but the C++ wrote the options first
    let (a, ro) = run("move:3:0.5", 3);
    assert_eq!(a, None);
    assert_eq!((ro.move_param, ro.move_value), (3, 0.5));

    // no colon: nothing written
    let (a, ro) = run("move:bad", 3);
    assert_eq!(a, None);
    assert_eq!((ro.move_param, ro.move_value), (-1, 0.0));

    let (a, ro) = run("bpm:90", 3);
    assert_eq!(a, Some(Prerequisite::Bpm(90.0)));
    assert_eq!(ro.bpm, 90.0);

    let (a, ro) = run("hot", 3);
    assert_eq!(a, Some(Prerequisite::Hot));
    assert_eq!(ro.input_gain, 8.0);

    let (a, ro) = run("hotx", 3);
    assert_eq!(a, None);
    assert_eq!(ro.input_gain, 1.0);

    let (a, ro) = run("sc", 3);
    assert_eq!(a, Some(Prerequisite::Sidechain));
    assert!(ro.sidechain);

    let (a, ro) = run("beat:4.5", 3);
    assert_eq!(a, Some(Prerequisite::Beat(4.5)));
    assert_eq!(ro.start_beat, 4.5);

    // no hints for the kind: the index is out of range
    assert_eq!(run("hint:0", 3).0, None);
    let mut ro = RunOptions::default();
    assert_eq!(prerequisite("hint:2", 3, 3, &mut ro), Some(Prerequisite::Hint(2)));
    assert_eq!(prerequisite("hint:9", 3, 3, &mut ro), None);

    assert_eq!(run("set:2:0.5", 3).0, Some(Prerequisite::Set { param: 2, value: 0.5 }));
    assert_eq!(run("set:3:0.5", 3).0, None);
    assert_eq!(run("rand:3", 3).0, Some(Prerequisite::Rand(3)));
    assert_eq!(run("nope", 3).0, None);
}

struct TestSlot {
    params: Vec<f32>,
    names: Vec<(i32, String)>,
    texts: Vec<(i32, f32, String)>,
    sets: Vec<(i32, f32)>,
}

impl Clone for TestSlot {
    fn clone(&self) -> Self {
        Self {
            params: self.params.clone(),
            names: self.names.clone(),
            texts: self.texts.clone(),
            sets: self.sets.clone(),
        }
    }
}

impl TestSlot {
    fn new() -> Self {
        Self {
            params: vec![0.0; 6],
            names: vec![(2, "Mid freq.".into()), (5, String::new())],
            texts: vec![(2, 0.5, "1000 Hz".into())],
            sets: Vec::new(),
        }
    }
}

impl SlotView for TestSlot {
    fn param_name(&self, param: i32) -> String {
        self.names
            .iter()
            .find(|(p, _)| *p == param)
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    }

    fn text_of(&self, param: i32, value: f32) -> String {
        self.texts
            .iter()
            .find(|(p, v, _)| *p == param && *v == value)
            .map(|(_, _, t)| t.clone())
            .unwrap_or_else(|| format!("{value}"))
    }

    fn set_value(&mut self, param: i32, value: f32) -> bool {
        self.sets.push((param, value));
        if param < 0 || param as usize >= self.params.len() {
            return false;
        }
        self.params[param as usize] = value;
        true
    }
}

#[test]
fn apply_prerequisite_matches_cpp() {
    let controls: Vec<Control> = (0..4)
        .map(|i| Control {
            param: i,
            name: format!("C{i}"),
            ..Default::default()
        })
        .collect();

    let mut slot = TestSlot::new();
    let mut ro = RunOptions::default();
    let why = apply_prerequisite("set:2:0.5", 3, &[], &mut ro, &mut slot, &controls, 1 << 30);
    assert_eq!(why.as_deref(), Some("Mid freq. = 1000 Hz"));
    assert_eq!(slot.sets, vec![(2, 0.5)]);
    assert_eq!(slot.params[2], 0.5);

    let mut slot = TestSlot::new();
    let mut ro = RunOptions::default();
    let why = apply_prerequisite("rand:3", 3, &[], &mut ro, &mut slot, &controls, 1 << 30);
    assert_eq!(
        why.as_deref(),
        Some("a combination of other settings (random context 3)")
    );
    close(slot.params[0] as f64, 0.274131954, 1e-9);
    close(slot.params[1] as f64, 0.763532579, 1e-9);
    close(slot.params[2] as f64, 0.326452434, 1e-9);

    let mut slot = TestSlot::new();
    let mut ro = RunOptions::default();
    let why = apply_prerequisite("move:5:0.75", 3, &[], &mut ro, &mut slot, &controls, 1 << 30);
    assert_eq!(why.as_deref(), Some("acts while  moves"));
    assert_eq!((ro.move_param, ro.move_value), (5, 0.75));

    let mut slot = TestSlot::new();
    let mut ro = RunOptions::default();
    assert_eq!(
        apply_prerequisite("bpm:90", 3, &[], &mut ro, &mut slot, &controls, 1 << 30).as_deref(),
        Some("another tempo (90 BPM)")
    );
    assert_eq!(ro.bpm, 90.0);

    let mut ro = RunOptions::default();
    assert_eq!(
        apply_prerequisite("hot", 3, &[], &mut ro, &mut slot, &controls, 1 << 30).as_deref(),
        Some("a hot input (+18 dB, peaks over 0 dBFS)")
    );
    assert_eq!(ro.input_gain, 8.0);

    let mut ro = RunOptions::default();
    assert_eq!(
        apply_prerequisite("sc", 3, &[], &mut ro, &mut slot, &controls, 1 << 30).as_deref(),
        Some("a side-chain input")
    );
    assert!(ro.sidechain);

    let mut ro = RunOptions::default();
    assert_eq!(
        apply_prerequisite("beat:4.5", 3, &[], &mut ro, &mut slot, &controls, 1 << 30).as_deref(),
        Some("a later song position (beat 4.5)")
    );
    assert_eq!(ro.start_beat, 4.5);

    // a hint applies its settings (the target kept), then its tempo / side-chain / move
    let hints = vec![Hint {
        note: "hint note".into(),
        sets: vec![(1, 0.25), (3, 0.75)],
        bpm: 90.0,
        sidechain: true,
        r#move: 5,
        move_to: 0.5,
        edit: Some(std::sync::Arc::new(|slot: &mut dyn SlotView| {
            slot.set_value(4, 0.125);
        })),
    }];
    let mut slot = TestSlot::new();
    let mut ro = RunOptions::default();
    let why = apply_prerequisite("hint:0", 0, &hints, &mut ro, &mut slot, &controls, 1 << 30);
    assert_eq!(why.as_deref(), Some("hint note"));
    // the settings, then the state edit
    assert_eq!(slot.sets, vec![(1, 0.25), (3, 0.75), (4, 0.125)]);
    assert_eq!((ro.bpm, ro.sidechain, ro.move_param, ro.move_value), (90.0, true, 5, 0.5));
}

struct NewtoneRegistry {
    items: Vec<LayoutItem>,
}

impl NewtoneRegistry {
    fn new() -> Self {
        Self {
            items: vec![
                LayoutItem {
                    r#type: 0,
                    style: 256,
                    ..Default::default()
                },
                LayoutItem {
                    r#type: 2,
                    param: Some("Slave to host playback".into()),
                    style: 2,
                    ..Default::default()
                },
            ],
        }
    }
}

impl ControlRegistry for NewtoneRegistry {
    fn layout_items(&self) -> &[LayoutItem] {
        &self.items
    }
    fn is_value_control(&self, item: &LayoutItem) -> bool {
        item.r#type != 0
    }
    fn page_tabs(&self) -> u32 {
        256
    }
    fn momentary(&self) -> u32 {
        4
    }
    fn value_type(&self) -> i32 {
        1
    }
    fn is_radio(&self, _: &LayoutItem) -> bool {
        false
    }
    fn is_tabs(&self, _: &LayoutItem) -> bool {
        false
    }
    fn is_menu(&self, _: &LayoutItem) -> bool {
        false
    }
    fn is_toggle(&self, item: &LayoutItem) -> bool {
        item.r#type == 2
    }
    fn param_index(&self, name: &str) -> i32 {
        if name == "Slave to host playback" { 0 } else { -1 }
    }
    fn state_index(&self, _: i32) -> i32 {
        -1
    }
    fn param_count(&self) -> i32 {
        1
    }
    fn param_name(&self, _: i32) -> String {
        "Slave to host playback".into()
    }
    fn option_labels(&self, _: &LayoutItem) -> Vec<String> {
        Vec::new()
    }
    fn option_value(&self, _: &LayoutItem, _: usize) -> f32 {
        0.0
    }
}

#[test]
fn controls_of_matches_cpp() {
    let mut slot = TestSlot::new();
    slot.texts = vec![
        (0, 0.0, "off".into()),
        (0, 1.0, "on".into()),
    ];
    let controls = controls_of(&slot, &NewtoneRegistry::new());
    assert_eq!(controls.len(), 1);
    let c = &controls[0];
    assert_eq!(c.param, 0);
    assert_eq!(c.name, "Slave to host playback");
    assert_eq!(c.r#type, Type::Toggle);
    assert_eq!(c.values, vec![0.0, 1.0]);
    assert_eq!(c.texts, vec!["off", "on"]);
    assert!(!c.state);
    assert!(c.in_layout);
    assert!(!c.stepped);
    assert!(!c.momentary);
    assert!(c.shown_when.is_empty());
    assert!(c.idle_when.is_empty());
}

#[test]
fn hints_for_matches_cpp() {
    let h = hints_for(EffectKind::RhythmGain);
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].note, "12 points spread over a 1-beat period");
    assert_eq!(h[0].sets.len(), 38);
    assert_eq!(h[0].sets[0], (0, 0.015625));
    assert_eq!(h[0].sets[1], (1, 1.0));
    assert_eq!(h[0].sets[37], (37, 0.5));
    assert_eq!(h[0].bpm, 0.0);
    assert!(!h[0].sidechain);
    assert_eq!(h[0].r#move, -1);
    assert!(h[0].edit.is_none());

    let h = hints_for(EffectKind::AutoPan);
    assert_eq!(
        h.iter().map(|x| x.note.as_str()).collect::<Vec<_>>(),
        vec![
            "the Rhythm voicing triggered by the audio",
            "the Rhythm voicing"
        ]
    );

    let h = hints_for(EffectKind::Reeverb2);
    assert_eq!(h[0].bpm, 90.0);

    let h = hints_for(EffectKind::FrequencySplitter);
    assert_eq!(h[0].r#move, 0);
    assert_eq!(h[0].move_to, 0.600000024);

    assert!(hints_for(EffectKind::Eq).is_empty());
}

struct PassThrough {
    controls: i32,
}

impl RunEffect for PassThrough {
    fn latency_samples(&self) -> i32 {
        0
    }
    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: &BlockContext<'_>) -> BlockOut {
        BlockOut {
            send_l: vec![0.0; 512],
            send_r: vec![0.0; 512],
            extra0_l: vec![0.0; 512],
            extra0_r: vec![0.0; 512],
            extra1_l: vec![0.0; 512],
            extra1_r: vec![0.0; 512],
        }
    }
    fn control_output(&self, _: i32) -> f32 {
        0.0
    }
    fn control_output_count(&self) -> i32 {
        self.controls
    }
}

fn fnv(parts: &[&[f32]]) -> u64 {
    let mut h = 14695981039346656037u64;
    for p in parts {
        for v in *p {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(1099511628211);
            }
        }
    }
    h
}

#[test]
fn run_with_matches_cpp() {
    let prog = programme(0.02, 0.01);
    let mut fx = PassThrough { controls: 8 };
    let out = run_with(&prog, &RunOptions::default(), &mut fx);
    // the C++ run of Newtone (pass-through): 3087 frames, latency 0, 6174 send values,
    // 7 blocks x 8 control outputs, finite, and the output hash equals the input hash
    assert_eq!(out.l.len(), 3087);
    assert_eq!(out.latency, 0);
    assert_eq!(out.send.len(), 6174);
    assert_eq!(out.ctl.len(), 56);
    assert!(out.finite);
    assert!(out.send.iter().all(|&v| v == 0.0));
    assert!(out.ctl.iter().all(|&v| v == 0.0));
    assert_eq!(out.l, prog.l);
    assert_eq!(out.r, prog.r);
    assert_eq!(fnv(&[&out.l, &out.r]), fnv(&[&prog.l, &prog.r]));
}

#[derive(Default)]
struct Recorder {
    ticks: Vec<f64>,
    side_lens: Vec<usize>,
    moves: Vec<(i32, f32)>,
    switched: i32,
}

impl RunEffect for Recorder {
    fn latency_samples(&self) -> i32 {
        0
    }
    fn process(&mut self, _: &mut [f32], _: &mut [f32], ctx: &BlockContext<'_>) -> BlockOut {
        self.ticks.push(ctx.tick);
        self.side_lens.push(ctx.side_l.len());
        BlockOut {
            send_l: vec![0.0; 512],
            send_r: vec![0.0; 512],
            extra0_l: vec![0.0; 512],
            extra0_r: vec![0.0; 512],
            extra1_l: vec![0.0; 512],
            extra1_r: vec![0.0; 512],
        }
    }
    fn control_output(&self, _: i32) -> f32 {
        0.0
    }
    fn move_control(&mut self, param: i32, value: f32) {
        self.moves.push((param, value));
    }
    fn switch(&mut self) {
        self.switched += 1;
    }
}

#[test]
fn run_with_block_bookkeeping() {
    let prog = programme(0.02, 0.01);
    let o = RunOptions {
        sidechain: true,
        move_param: 2,
        move_value: 0.5,
        switch_block: 1,
        ..Default::default()
    };
    let mut fx = Recorder::default();
    let out = run_with(&prog, &o, &mut fx);
    assert_eq!(fx.ticks.len(), 7);
    let tps = 120.0 / 60.0 * PPQ as f64 / RATE;
    for (i, t) in fx.ticks.iter().enumerate() {
        close(*t, i as f64 * 512.0 * tps, 1e-12);
    }
    assert_eq!(fx.side_lens, vec![512, 512, 512, 512, 512, 512, 15]);
    assert_eq!(fx.moves, vec![(2, 0.5)]); // pad middle 1323 -> block 2
    assert_eq!(fx.switched, 1);
    assert_eq!(out.l.len(), 3087);
}

#[test]
fn kind_report_counts_match_cpp() {
    let mut rep = KindReport::default();
    assert_eq!((rep.dead(), rep.dependent()), (0, 0));
    for status in [
        Status::Ok,
        Status::Dead,
        Status::Dependent,
        Status::NonAudio,
        Status::Dead,
    ] {
        rep.controls.push(ControlResult {
            status,
            ..Default::default()
        });
    }
    assert_eq!(rep.dead(), 2);
    assert_eq!(rep.dependent(), 1);
}

impl AuditSlot for TestSlot {
    fn value_of(&self, param: i32) -> f32 {
        self.params.get(param as usize).copied().unwrap_or(0.0)
    }
    fn text_of(&self, param: i32, value: f32) -> String {
        <Self as SlotView>::text_of(self, param, value)
    }
}

impl EditSlot for TestSlot {
    fn set_value(&mut self, param: i32, value: f32) -> bool {
        <Self as SlotView>::set_value(self, param, value)
    }
}

#[test]
fn satisfy_matches_cpp() {
    let mut slot = TestSlot::new();
    let controls = vec![Control {
        param: 0,
        values: vec![0.0, 0.5, 1.0],
        ..Default::default()
    }];
    // the owner's options are tried first: 0.5 fails (hi is exclusive), 1.0 fails, then the eighths
    satisfy(
        &mut slot,
        &controls,
        &Condition {
            param: 0,
            lo: 0.2,
            hi: 0.5,
        },
        true,
    );
    assert_eq!(slot.sets, vec![(0, 0.25)]);
    assert_eq!(slot.params[0], 0.25);

    // already satisfied: nothing is written
    let mut slot = TestSlot::new();
    let mut all = Vec::new();
    satisfy(
        &mut slot,
        &controls,
        &Condition {
            param: 0,
            lo: 0.2,
            hi: 0.5,
        },
        false,
    );
    all.extend(slot.sets.clone());
    assert!(all.is_empty());

    // hi = 1 includes the top: 0.5 is the first option that holds
    let mut slot = TestSlot::new();
    satisfy(
        &mut slot,
        &controls,
        &Condition {
            param: 0,
            lo: 0.2,
            hi: 1.0,
        },
        true,
    );
    assert_eq!(slot.sets, vec![(0, 0.5)]);

    // no owner control: the eighths alone
    let mut slot = TestSlot::new();
    satisfy(
        &mut slot,
        &[],
        &Condition {
            param: 1,
            lo: 0.6,
            hi: 1.0,
        },
        true,
    );
    assert_eq!(slot.sets, vec![(1, 0.625)]);

    // no value holds: nothing is written
    let mut slot = TestSlot::new();
    satisfy(
        &mut slot,
        &controls,
        &Condition {
            param: 0,
            lo: 2.0,
            hi: 3.0,
        },
        true,
    );
    assert!(slot.sets.is_empty());
}

struct MockFx {
    log: Vec<(f32, f32, Option<f32>, i32)>,
    new_instance: bool,
}

impl FxRender for MockFx {
    type Slot = TestSlot;
    fn render(
        &mut self,
        built: &TestSlot,
        played: &TestSlot,
        prog: &Programme,
        o: &RunOptions,
        after: Option<&TestSlot>,
    ) -> Output {
        self.log.push((
            built.params[0],
            played.params[0],
            after.map(|a| a.params[0]),
            o.switch_block,
        ));
        let g = played.params[0] * played.params[0];
        Output {
            l: prog.l.iter().map(|x| x * g).collect(),
            r: prog.r.iter().map(|x| x * g).collect(),
            ..Default::default()
        }
    }
    fn wants_new_instance(&self, _: &Control) -> bool {
        self.new_instance
    }
}

#[test]
fn variant_matches_cpp() {
    let prog = programme(0.02, 0.01);
    let mut ctx = TestSlot::new();
    ctx.params = vec![0.5];
    let mut played = ctx.clone();
    played.params = vec![0.25];

    // a plain control: the context is built, the played settings applied
    let mut fx = MockFx {
        log: Vec::new(),
        new_instance: false,
    };
    let c = Control::default();
    variant(&mut fx, &ctx, &played, &c, &prog, &RunOptions::default());
    assert_eq!(fx.log, vec![(0.5, 0.25, None, -1)]);

    // a push button: the played settings take over at the pad's middle
    let mut fx = MockFx {
        log: Vec::new(),
        new_instance: false,
    };
    let c = Control {
        momentary: true,
        ..Default::default()
    };
    variant(&mut fx, &ctx, &played, &c, &prog, &RunOptions::default());
    assert_eq!(
        fx.log,
        vec![(0.5, 0.5, Some(0.25), prog.pad_middle() / BLOCK_SIZE as i32)]
    );

    // an edit the mixer builds a new instance for: played is both context and settings
    let mut fx = MockFx {
        log: Vec::new(),
        new_instance: true,
    };
    variant(&mut fx, &ctx, &played, &Control::default(), &prog, &RunOptions::default());
    assert_eq!(fx.log, vec![(0.25, 0.25, None, -1)]);
}

#[test]
fn best_move_matches_cpp() {
    let prog = programme(0.02, 0.01);
    let mut ctx = TestSlot::new();
    ctx.params = vec![0.5];
    let c = Control {
        param: 0,
        name: "Cutoff".into(),
        values: vec![0.0, 0.5, 1.0],
        ..Default::default()
    };

    // without a record it stops at the first value past the threshold
    let mut fx = MockFx {
        log: Vec::new(),
        new_instance: false,
    };
    let best = best_move(&mut fx, &ctx, &c, &prog, &RunOptions::default(), -60.0, false, None);
    close(best, 0.0, 1e-12);
    assert_eq!(fx.log.len(), 2); // base + the first value (0)

    // with a record every value is measured: v = 1 is 9.54 dB from the 0.5 base
    let mut fx = MockFx {
        log: Vec::new(),
        new_instance: false,
    };
    let mut rec = Vec::new();
    let best = best_move(
        &mut fx,
        &ctx,
        &c,
        &prog,
        &RunOptions::default(),
        -60.0,
        false,
        Some(&mut rec),
    );
    close(best, 10.0 * 9.0f64.log10(), 1e-9);
    assert_eq!(rec.iter().map(|x| x.value).collect::<Vec<_>>(), vec![0.0, 1.0]);
    assert_eq!(rec.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["0", "1"]);
    assert_eq!(fx.log.len(), 3);
}

#[test]
fn click_finding_matches_cpp() {
    let mut cbase = Output::default();
    cbase.l = vec![0.0; 3000];
    cbase.r = vec![0.0; 3000];
    let mut out = Output::default();
    out.l = (0..3000).map(|i| 0.01 * (i % 2) as f32).collect();
    out.r = out.l.clone();
    let mut sw = Output::default();
    sw.l = vec![0.0; 3000];
    sw.r = vec![0.0; 3000];
    sw.l[1000] = 0.5;
    let c = Control {
        name: "Mode".into(),
        r#type: Type::Choice,
        ..Default::default()
    };
    let f = click_finding(&c, "b", &cbase, &out, &sw, 1000).unwrap();
    assert_eq!((f.control.as_str(), f.text.as_str(), f.what), ("Mode", "b", "click"));
    close(f.value, 20.0 * 50.0f64.log10(), 1e-6);

    // a small step: no click
    sw.l[1000] = 0.02;
    assert!(click_finding(&c, "b", &cbase, &out, &sw, 1000).is_none());

    // knobs, stepped choices, push buttons and state controls are not checked
    for edit in [
        Control {
            r#type: Type::Continuous,
            ..c.clone()
        },
        Control {
            stepped: true,
            ..c.clone()
        },
        Control {
            momentary: true,
            ..c.clone()
        },
        Control {
            state: true,
            ..c.clone()
        },
    ] {
        sw.l[1000] = 0.5;
        assert!(click_finding(&edit, "b", &cbase, &out, &sw, 1000).is_none());
    }

    // a non-finite output: no click check
    sw.l[1000] = 0.5;
    out.finite = false;
    assert!(click_finding(&c, "b", &cbase, &out, &sw, 1000).is_none());
}

#[test]
fn audit_controls_matches_cpp() {
    let prog = programme(0.02, 0.01);
    let mut fx = PassThrough { controls: 8 };
    let base = run_with(&prog, &RunOptions::default(), &mut fx);

    let mut slot = TestSlot::new();
    slot.params = vec![0.0];
    slot.texts = vec![(0, 0.0, "off".into()), (0, 1.0, "on".into())];
    let controls = controls_of(&slot, &NewtoneRegistry::new());

    let mut in_l = 0.0f64;
    let mut in_r = 0.0f64;
    for i in 0..prog.frames() as usize {
        in_l += prog.l[i] as f64;
        in_r += prog.r[i] as f64;
    }
    let input_dc = in_l.abs().max(in_r.abs()) / prog.frames() as f64;
    let opt = AuditOptions {
        quick: true,
        sound: true,
        input_dc,
        ..Default::default()
    };
    let b = base.clone();
    let rep = audit_controls(
        &slot,
        &controls,
        &base,
        move |_| b.clone(),
        &opt,
    );
    assert_eq!(rep.listed, 1);
    assert_eq!(rep.controls.len(), 1);
    assert_eq!((rep.dead(), rep.dependent()), (1, 0));
    assert!(rep.broken.is_empty());
    close(rep.noise, -300.0, 0.0);
    close(rep.peak, 0.37343770265579224, 1e-6);
    let c = &rep.controls[0];
    assert_eq!(c.status, Status::Dead);
    close(c.best, -300.0, 0.0);
    assert_eq!(c.changes.len(), 1);
    assert_eq!(c.changes[0].text, "on");
    assert_eq!(c.changes[0].value, 1.0);
}
