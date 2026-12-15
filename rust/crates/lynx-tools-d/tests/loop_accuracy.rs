// C++-derived checks of the loop analysis (tests/LoopAnalysis190kxTests.inc) and oracle parity of
// tools/loop_accuracy.cpp.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use lynx_engine::time_stretch::SampleData;
use lynx_engine_g::tempo_detect;
use lynx_tools_d::loop_analysis::{analyse, tempo_text};
use lynx_tools_d::loop_corpus::{self, Item};
use lynx_ui_e::key_follow::{self, LoopKey};

fn same_tempo(got: f64, want: f64) -> bool {
    got > 0.0 && (got / want - 1.0).abs() < 0.01
}

fn same_key(k: Option<LoopKey>, it: &Item) -> bool {
    k.map(|k| k.root == it.key_root && k.minor == it.minor).unwrap_or(false)
}

fn group(it: &Item) -> String {
    let at = it.name.find('-').and_then(|i| it.name[i + 1..].find('-').map(|j| i + 1 + j));
    at.map(|i| it.name[..i].to_string()).unwrap_or_else(|| it.name.clone())
}

fn right(it: &Item) -> Option<&[f32]> {
    if it.audio.right.is_empty() { None } else { Some(&it.audio.right) }
}

#[test]
fn tempo_beats_the_old_detector_in_every_class() {
    let mut exact: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let (mut fresh, mut old, mut whole_new, mut whole_old, mut loops) = (0, 0, 0, 0, 0);
    for it in loop_corpus::corpus(true, "") {
        if !(it.bpm > 0.0) {
            continue;
        }
        loops += 1;
        let a = analyse(&it.audio, &format!("{}.wav", it.name), false);
        let l = tempo_detect::detect(&it.audio.left, right(&it), it.audio.frames() as usize, it.audio.sample_rate, Default::default());
        let legacy_ok = same_tempo(l.bpm, it.bpm) && l.confidence >= 0.35;
        let e = exact.entry(group(&it)).or_insert((0, 0));
        e.0 += same_tempo(a.bpm, it.bpm) as i32;
        e.1 += legacy_ok as i32;
        fresh += same_tempo(a.bpm, it.bpm) as i32;
        old += legacy_ok as i32;
        whole_new += (a.whole_beats && (a.beats - a.beats.round()).abs() < 0.05) as i32;
        whole_old += (l.beats >= 3.9 && (l.beats - l.beats.round()).abs() <= 0.04 && l.confidence >= 0.35) as i32;
    }
    for (g, (new, legacy)) in &exact {
        assert!(new >= legacy, "{g}: tempo exact {new} < legacy {legacy}");
    }
    assert!(fresh >= old + loops / 6, "tempo exact {fresh} of {loops} (legacy {old})");
    assert!(whole_new >= whole_old, "whole-beat loops {whole_new} < legacy {whole_old}");
}

#[test]
fn key_beats_the_old_detector_and_drums_get_no_key() {
    let mut exact: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let (mut fresh, mut old, mut keyed, mut false_new, mut false_old, mut unkeyed) = (0, 0, 0, 0, 0, 0);
    for it in loop_corpus::corpus(true, "") {
        let d = lynx_tools_d::loop_analysis::detect_key(&it.audio);
        let l = key_follow::detect_key(&it.audio.left, right(&it), it.audio.sample_rate);
        if it.key_root >= 0 {
            keyed += 1;
            fresh += same_key(d.key, &it) as i32;
            old += same_key(l.key, &it) as i32;
            let e = exact.entry(group(&it)).or_insert((0, 0));
            e.0 += same_key(d.key, &it) as i32;
            e.1 += same_key(l.key, &it) as i32;
        } else {
            unkeyed += 1;
            false_new += d.key.is_some() as i32;
            false_old += l.key.is_some() as i32;
        }
    }
    for (g, (new, legacy)) in &exact {
        assert!(*new + 1 >= *legacy, "{g}: key exact {new} < legacy {legacy}");
    }
    assert!(fresh > old, "key exact {fresh} of {keyed} (legacy {old})");
    assert!(false_new <= false_old && false_new * 5 <= unkeyed, "false keys {false_new} of {unkeyed} (legacy {false_old})");
}

#[test]
fn name_and_acid_come_first_and_long_files_are_left_alone() {
    let drums = loop_corpus::drums("house", 124.0, 4, 3);
    let mut acid = drums.audio.clone();
    acid.acid_beats = 16.0;
    let r = analyse(&acid, "Loop 120 Am.wav", true);
    assert!(r.tempo_source == lynx_tools_d::loop_analysis::TempoSource::Acid && (r.bpm - 124.0).abs() < 0.01 && r.whole_beats);
    assert!(r.key_source == lynx_tools_d::loop_analysis::KeySource::Name && r.key == Some(LoopKey { root: 9, minor: true }));
    let r = analyse(&drums.audio, "Groove 1.wav", true);
    assert!(r.tempo_source == lynx_tools_d::loop_analysis::TempoSource::Detected && (r.bpm - 124.0).abs() < 0.01 && r.whole_beats && r.is_loop());
    assert!(r.key_source == lynx_tools_d::loop_analysis::KeySource::None && r.key.is_none());
    assert_eq!(tempo_text(&r), "124 BPM");
    let mut song = SampleData { sample_rate: 44100.0, ..Default::default() };
    song.left = vec![0.0; (71.0 * 44100.0) as usize];
    for (i, v) in drums.audio.left.iter().enumerate() {
        song.left[i] = *v;
    }
    let r = analyse(&song, "Song.wav", true);
    assert!(r.bpm == 0.0 && !r.whole_beats && r.key.is_none() && r.seconds > 70.0);
    let mut take = loop_corpus::drums("rock", 100.0, 4, 6).audio;
    let extra = (0.73 * take.sample_rate) as usize;
    for i in 0..extra {
        take.left.push(take.left[i]);
    }
    take.right.clear();
    let r = analyse(&take, "Take 3.wav", true);
    assert!(!r.whole_beats && (r.bpm - 100.0).abs() < 1.0, "take {} BPM, {} beats", r.bpm, r.beats);
    let hit = loop_corpus::one_shot(false, 0, 4);
    let r = analyse(&hit.audio, "Kick.wav", true);
    assert!(!r.is_loop() && r.key.is_none());
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LOOP_ACCURACY_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/loop_accuracy");
    p.exists().then_some(p)
}

#[test]
fn matches_the_cpp_tool() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/loop_accuracy not built");
        return;
    };
    let args = ["--filter=drums-house", "--list"];
    let run = |bin: &std::path::Path| -> String {
        let out = Command::new(bin).args(args).output().unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let without_timing = |s: &str| -> String {
        s.lines().filter(|l| !l.contains("analysed in")).collect::<Vec<_>>().join("\n")
    };
    let cpp_text = run(&cpp);
    let rust_text = run(&std::path::Path::new(env!("CARGO_BIN_EXE_loop_accuracy")));
    assert_eq!(without_timing(&rust_text), without_timing(&cpp_text));
}
