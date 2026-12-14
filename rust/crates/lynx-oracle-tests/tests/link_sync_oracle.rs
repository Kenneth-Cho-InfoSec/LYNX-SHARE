//! Oracle for `Link190glTests.inc`: the pure Link rules (`core/LinkSync.h`) against the C++ CHECKs.
//! The expected values are read out of the C++ source at run time.
//!
//! Translated: the launch quantum, the phase and its error, the next matching beat, the toggle text,
//! `follow`, the tempo arbiter rules, the network tempo identity, and the MidiPrefs round trip.
//! Not translated: the toolbar-group case (already a unit test in `lynx-ui-n`'s toolbar_layout).

use lynx_core::preferences::MidiPrefs;
use lynx_core::song::project::LaunchQuant;
use lynx_engine_e::link_sync::{
    display_tempo, follow, next_beat_with_phase, phase, phase_error, quantum_beats, same_tempo, toggle_text,
    ArbiterInput, FollowLaw, TempoArbiter,
};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn source() -> String {
    let path = repo_root().join("tests/Link190glTests.inc");
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// Every `name (args)` call in the source, with the text that follows its closing parenthesis.
fn calls<'a>(src: &'a str, name: &str) -> Vec<(Vec<&'a str>, &'a str)> {
    let needle = format!("{name} (");
    let mut out = Vec::new();
    for line in src.lines() {
        let mut rest = line;
        while let Some(at) = rest.find(&needle) {
            let after = &rest[at + needle.len()..];
            let (args, tail) = split_call(after);
            out.push((args, tail));
            rest = tail;
        }
    }
    out
}

/// Splits `args)` at top-level commas; returns the arguments and the rest after the `)`.
fn split_call(text: &str) -> (Vec<&str>, &str) {
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut start = 0usize;
    let mut args = Vec::new();
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b',' if depth == 1 => {
                args.push(text[start..i].trim());
                start = i + 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    args.push(text[start..i].trim());
                    return (args, &text[i + 1..]);
                }
            }
            _ => {}
        }
    }
    panic!("unterminated call: {text}")
}

/// The expression after a call, up to the `)` that closes `std::abs` or the `<` of the tolerance.
fn take_expr(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' if depth == 0 => return &text[..i],
            b')' => depth -= 1,
            b'<' if depth == 0 => return &text[..i],
            _ => {}
        }
    }
    text
}

/// A number expression with + - * / and parentheses (the C++ writes `12.0 - 1e-12`, `1.0 / 6.0`).
fn eval(text: &str) -> f64 {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
                self.i += 1;
            }
        }
        fn expr(&mut self) -> f64 {
            let mut v = self.term();
            loop {
                self.ws();
                match self.b.get(self.i) {
                    Some(b'+') => {
                        self.i += 1;
                        v += self.term();
                    }
                    Some(b'-') => {
                        self.i += 1;
                        v -= self.term();
                    }
                    _ => return v,
                }
            }
        }
        fn term(&mut self) -> f64 {
            let mut v = self.factor();
            loop {
                self.ws();
                match self.b.get(self.i) {
                    Some(b'*') => {
                        self.i += 1;
                        v *= self.factor();
                    }
                    Some(b'/') => {
                        self.i += 1;
                        v /= self.factor();
                    }
                    _ => return v,
                }
            }
        }
        fn factor(&mut self) -> f64 {
            self.ws();
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
                return -self.factor();
            }
            if self.b.get(self.i) == Some(&b'+') {
                self.i += 1;
                return self.factor();
            }
            if self.b.get(self.i) == Some(&b'(') {
                self.i += 1;
                let v = self.expr();
                self.ws();
                assert_eq!(self.b.get(self.i), Some(&b')'));
                self.i += 1;
                return v;
            }
            let start = self.i;
            while self.i < self.b.len() {
                let c = self.b[self.i];
                if c.is_ascii_digit() || c == b'.' {
                    self.i += 1;
                } else if c == b'e' || c == b'E' {
                    self.i += 1;
                    if matches!(self.b.get(self.i), Some(b'+') | Some(b'-')) {
                        self.i += 1;
                    }
                } else {
                    break;
                }
            }
            std::str::from_utf8(&self.b[start..self.i])
                .unwrap()
                .parse()
                .unwrap_or_else(|_| panic!("cannot read a number at {:?}", &text_rest(self.b, start)))
        }
    }
    fn text_rest(b: &[u8], start: usize) -> String {
        String::from_utf8_lossy(&b[start..]).into_owned()
    }
    let mut p = P { b: text.as_bytes(), i: 0 };
    let v = p.expr();
    p.ws();
    assert_eq!(p.i, p.b.len(), "trailing text in {text:?}");
    v
}

/// The expected value of a call: `== x` (exact), or `- x` / `+ x` inside `std::abs` (a tolerance).
fn expected(tail: &str) -> (f64, bool) {
    let t = tail.trim_start();
    if let Some(rest) = t.strip_prefix("==") {
        return (eval(take_expr(rest).trim()), true);
    }
    if let Some(rest) = t.strip_prefix('-') {
        return (eval(take_expr(rest).trim()), false);
    }
    if let Some(rest) = t.strip_prefix('+') {
        return (-eval(take_expr(rest).trim()), false);
    }
    panic!("cannot read the expectation after {tail:?}")
}

fn launch_quant(name: &str) -> LaunchQuant {
    match name.trim().trim_start_matches("LaunchQuant::") {
        "bar" => LaunchQuant::Bar,
        "bars2" => LaunchQuant::Bars2,
        "bars4" => LaunchQuant::Bars4,
        "bars8" => LaunchQuant::Bars8,
        "half" => LaunchQuant::Half,
        "none" => LaunchQuant::None,
        "quarter" => LaunchQuant::Quarter,
        "sixteenth" => LaunchQuant::Sixteenth,
        other => panic!("unmapped LaunchQuant::{other}"),
    }
}

fn close(got: f64, want: f64, exact: bool) {
    if exact {
        assert_eq!(got, want);
    } else {
        assert!((got - want).abs() < 1e-9, "{got} vs {want}");
    }
}

#[test]
fn link_rules_match_the_cpp_checks() {
    let src = source();

    let mut checked = 0;
    for (args, tail) in calls(&src, "quantumBeats") {
        let got = quantum_beats(launch_quant(args[0]), eval(args[1]) as i32);
        let (want, exact) = expected(tail);
        close(got, want, exact);
        checked += 1;
    }

    for (args, tail) in calls(&src, "phase") {
        let (want, exact) = expected(tail);
        close(phase(eval(args[0]), eval(args[1])), want, exact);
        checked += 1;
    }

    for (args, tail) in calls(&src, "phaseError") {
        let (want, exact) = expected(tail);
        close(phase_error(eval(args[0]), eval(args[1]), eval(args[2])), want, exact);
        checked += 1;
    }
    // phaseError (1.0, 1.0, 0.0): a zero quantum
    assert_eq!(phase_error(1.0, 1.0, 0.0), 0.0);

    for (args, tail) in calls(&src, "nextBeatWithPhase") {
        let args: Vec<f64> = args.iter().map(|a| eval(a)).collect();
        let (want, exact) = expected(tail);
        close(next_beat_with_phase(args[0], args[1], args[2]), want, exact);
        checked += 1;
    }

    for (args, _) in calls(&src, "toggleText") {
        let enabled = args[0] == "true";
        let peers: i32 = args[1].parse().expect("peers");
        let got = toggle_text(enabled, peers);
        let line = src.lines().find(|l| l.contains(&format!("toggleText ({}, {}) ==", args[0], args[1]))).expect("the C++ line");
        let want = line.split("== \"").nth(1).and_then(|r| r.split('"').next()).expect("a quoted text");
        assert_eq!(got, want);
        checked += 1;
    }

    assert!(checked >= 15, "only {checked} Link checks were read from the C++ file");
}

// link190gl_follow_nudges_small_errors_and_jumps_big_ones (Link190glTests.inc)
#[test]
fn link190gl_follow_matches_the_cpp_checks() {
    let law = FollowLaw::default();
    let f = follow(120.0, 0.0002, &law);
    assert!(f.bpm == 120.0 && f.jump == 0.0, "dead band: {f:?}");
    let f = follow(120.0, 0.01, &law);
    assert!(f.jump == 0.0 && f.bpm > 120.0 && f.bpm <= 120.0 * 1.03 + 1e-9, "{f:?}");
    assert!((f.bpm - (120.0 + 60.0 * 0.01 / 0.5)).abs() < 1e-9);
    let f = follow(120.0, -0.04, &law);
    assert!(f.jump == 0.0 && (f.bpm - 120.0 * 0.97).abs() < 1e-9, "{f:?}");
    let f = follow(98.0, 0.3, &law);
    assert!(f.jump == 0.3 && f.bpm == 98.0, "{f:?}");
    let f = follow(98.0, -1.7, &law);
    assert_eq!(f.jump, -1.7);
}

// link190gl_tempo_rules (Link190glTests.inc)
#[test]
fn link190gl_tempo_rules_match_the_cpp_checks() {
    let mut a = TempoArbiter::default();
    let mut input = ArbiterInput {
        session_bpm: 97.0,
        project_bpm: 120.0,
        song_bpm: 120.0,
        ..Default::default()
    };
    a.reset(&input);
    let out = a.step(&input);
    assert!(out.propose == 0.0 && out.play == 97.0, "rule 1: {out:?}");

    input.project_bpm = 125.0;
    input.song_bpm = 125.0;
    let out = a.step(&input);
    assert!(out.propose == 125.0 && out.play == 125.0, "rule 2 project: {out:?}");
    input.session_bpm = 125.0;
    let out = a.step(&input);
    assert!(out.propose == 0.0 && out.play == 125.0 && !a.changed_by_peer(), "{out:?}");

    input.session_bpm = 133.0;
    let out = a.step(&input);
    assert!(out.propose == 0.0 && out.play == 133.0 && a.changed_by_peer(), "peer: {out:?}");

    input.tempo_map = true;
    input.playing = true;
    input.started = true;
    input.song_bpm = 140.0;
    let out = a.step(&input);
    assert!(out.propose == 140.0 && !a.automation_overridden(), "rule 2 automation: {out:?}");
    input.started = false;
    input.session_bpm = 140.0;
    input.song_bpm = 141.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 141.0);
    input.session_bpm = 141.0;
    a.step(&input);

    input.session_bpm = 90.0;
    let out = a.step(&input);
    assert!(out.play == 90.0 && a.automation_overridden(), "rule 3: {out:?}");
    input.song_bpm = 150.0;
    let out = a.step(&input);
    assert!(out.propose == 0.0 && out.play == 90.0, "overridden: {out:?}");
    input.project_bpm = 100.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 100.0);
    input.session_bpm = 100.0;
    a.step(&input);
    input.started = true;
    input.song_bpm = 151.0;
    let out = a.step(&input);
    assert!(out.propose == 151.0 && !a.automation_overridden(), "restart clears: {out:?}");
    input.started = false;
    input.session_bpm = 151.0;
    a.step(&input);

    input.playing = false;
    input.song_bpm = 77.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 0.0, "stopped seek: {out:?}");

    input.external_bpm = 128.0;
    let out = a.step(&input);
    assert!(out.propose == 128.0 && out.play == 128.0, "rule 4: {out:?}");
    input.session_bpm = 128.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 0.0);
    input.session_bpm = 110.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 128.0, "clock re-proposes: {out:?}");
}

// link190gl_tempo_from_the_network_is_the_same_tempo (Link190glTests.inc)
#[test]
fn link190gl_network_tempo_matches_the_cpp_checks() {
    let from_network = 60.0e6 / 545455.0;
    assert!(same_tempo(110.0, from_network) && !same_tempo(110.0, 110.01));
    assert!((display_tempo(from_network) - 110.0).abs() < 1e-12 && display_tempo(96.99995) == 97.0);

    let mut a = TempoArbiter::default();
    let mut input = ArbiterInput {
        session_bpm: 120.0,
        project_bpm: 120.0,
        song_bpm: 120.0,
        ..Default::default()
    };
    a.reset(&input);
    input.project_bpm = 110.0;
    let out = a.step(&input);
    assert_eq!(out.propose, 110.0);
    input.session_bpm = from_network;
    let out = a.step(&input);
    assert!(out.propose == 0.0 && !a.changed_by_peer(), "network tempo is same tempo: {out:?}");
}

// link190gl_prefs_roundtrip_and_old_files (Link190glTests.inc)
#[test]
fn link190gl_prefs_roundtrip_matches_the_cpp_checks() {
    let p = MidiPrefs::default();
    assert!(!p.link && !p.link_start_stop_sync);
    assert!(!p.to_text().contains("abletonLink"), "unchanged file while off: {:?}", p.to_text());

    let mut p = MidiPrefs::default();
    p.link = true;
    p.link_start_stop_sync = true;
    let back = MidiPrefs::from_text(&p.to_text());
    assert!(back.link && back.link_start_stop_sync);
    assert_eq!(back, p);

    let both = MidiPrefs::from_text("link=7|0|4|2|0|0\nabletonLink=1\n");
    assert!(both.link && !both.link_start_stop_sync && both.global_links.len() == 1 && both.global_links[0].cc == 7);
    assert_eq!(MidiPrefs::from_text(&both.to_text()), both);
    let only_link_line = MidiPrefs::from_text("link=7|0|4|2|0|0\n");
    assert!(only_link_line.global_links.len() == 1 && !only_link_line.link, "controller link is not Ableton Link");

    let old = MidiPrefs::from_text("velocity=linear\npickup=0\nfootPedal=1\n");
    assert!(!old.link && !old.link_start_stop_sync);
}
