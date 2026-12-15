// loop_accuracy: the loop analysis accuracy table over LYNX's own synthetic corpus.
// loop_accuracy [--legacy] [--list] [--filter=drums-rock] [--sweep | --tempo-sweep]
//   --legacy: keyfollow::detectKey and tempodetect::detect, the detectors before round 190kx
//   --sweep / --tempo-sweep: key / tempo settings tried (a "!" marks a class where a setting is worse than the legacy)
//
// Port of tools/loop_accuracy.cpp.

use std::collections::BTreeMap;
use std::time::Instant;

use lynx_engine_g::tempo_detect;
use lynx_tools_d::loop_analysis::{KeyOptions, analyse, detect_key, detect_tempo, key_options, tempo_options};
use lynx_tools_d::loop_corpus::{self, Item};
use lynx_ui_e::key_follow;

fn tempo_class(got: f64, want: f64) -> &'static str {
    if !(got > 0.0) {
        return "none";
    }
    let r = got / want;
    let near = |x: f64| (r / x - 1.0).abs() < 0.01;
    if near(1.0) {
        "exact"
    } else if near(2.0) || near(0.5) {
        "octave"
    } else if near(1.5) || near(2.0 / 3.0) || near(3.0) || near(1.0 / 3.0) || near(0.75) || near(4.0 / 3.0) {
        "third"
    } else {
        "other"
    }
}

fn key_class(got_root: i32, got_minor: bool, got: bool, root: i32, minor: bool) -> &'static str {
    if root < 0 {
        return if got { "false" } else { "none-ok" };
    }
    if !got {
        return "none";
    }
    if got_root == root && got_minor == minor {
        return "exact";
    }
    let rel = |r: i32, m: bool| (r + if m { 3 } else { 0 }) % 12;
    if rel(got_root, got_minor) == rel(root, minor) {
        return "relative";
    }
    if got_minor == minor && ((got_root - root + 12) % 12 == 7 || (got_root - root + 12) % 12 == 5) {
        return "fifth";
    }
    if got_root == root {
        return "parallel";
    }
    "other"
}

fn group(it: &Item) -> String {
    let at = it.name.find('-').map(|i| it.name[i + 1..].find('-').map(|j| i + 1 + j)).flatten();
    match at {
        Some(i) => it.name[..i].to_string(),
        None => it.name.clone(),
    }
}

fn right_of(it: &Item) -> Option<&[f32]> {
    if it.audio.right.is_empty() { None } else { Some(&it.audio.right) }
}

fn legacy_tempo(it: &Item) -> tempo_detect::Result {
    tempo_detect::detect(&it.audio.left, right_of(it), it.audio.frames() as usize, it.audio.sample_rate, Default::default())
}

fn legacy_key(it: &Item) -> key_follow::Detection {
    key_follow::detect_key(&it.audio.left, right_of(it), it.audio.sample_rate)
}

fn main() {
    let mut legacy = false;
    let mut list = false;
    let mut sweep = false;
    let mut tempo_sweep = false;
    let mut filter = String::new();
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--legacy" => legacy = true,
            "--list" => list = true,
            "--sweep" => sweep = true,
            "--tempo-sweep" => tempo_sweep = true,
            _ => {
                if let Some(v) = a.strip_prefix("--filter=") {
                    filter = v.to_string();
                }
            }
        }
    }
    let mut items = loop_corpus::corpus(false, &filter);
    if !filter.is_empty() {
        items.retain(|it| it.name.contains(&filter));
    }
    if tempo_sweep {
        let mut legacy_exact: BTreeMap<String, i32> = BTreeMap::new();
        for it in &items {
            if it.bpm > 0.0 {
                let r = legacy_tempo(it);
                *legacy_exact.entry(group(it)).or_insert(0) += (tempo_class(r.bpm, it.bpm) == "exact") as i32;
            }
        }
        let legacy_total: i32 = legacy_exact.values().sum();
        println!("legacy total {legacy_total}");
        for share in [0.6, 0.75] {
            for sigma in [0.8] {
                for ratio in [1.5] {
                    for level in [2.0] {
                        {
                            let mut o = tempo_options();
                            o.loop_share = share;
                            o.prior_sigma = sigma;
                            o.backbeat_ratio = ratio;
                            o.kick_ratio = level;
                        }
                        let mut exact: BTreeMap<String, i32> = BTreeMap::new();
                        let mut total = 0;
                        for it in &items {
                            if it.bpm > 0.0 {
                                let t = detect_tempo(&it.audio);
                                let ok = t.confidence >= tempo_options().min_confidence && tempo_class(t.bpm, it.bpm) == "exact";
                                *exact.entry(group(it)).or_insert(0) += ok as i32;
                                total += ok as i32;
                            }
                        }
                        let mut worse = String::new();
                        for (k, v) in &legacy_exact {
                            let e = exact.get(k).copied().unwrap_or(0);
                            if e < *v {
                                worse.push_str(&format!(" !{k} {e}<{v}"));
                            }
                        }
                        println!("share {share:.2} sigma {sigma:.1} ratio {ratio:.2} kick {level:.1} | exact {total}{worse}");
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                    }
                }
            }
        }
        return;
    }
    if sweep {
        struct Try {
            o: KeyOptions,
        }
        let mut tries: Vec<Try> = Vec::new();
        for frames in [1, 2] {
            for _start_weight in [2.0] {
                for _start_seconds in [0.5] {
                    for margin in [0.05] {
                        let mut o = KeyOptions::default();
                        o.hpss_frames = frames;
                        o.tonic_start = 2.0;
                        o.start_seconds = 0.5;
                        o.min_margin = margin;
                        tries.push(Try { o });
                    }
                }
            }
        }
        let mut legacy_exact: BTreeMap<String, i32> = BTreeMap::new();
        for it in &items {
            if it.key_root >= 0 {
                let d = legacy_key(it);
                let ok = d.key.map(|k| k.root == it.key_root && k.minor == it.minor).unwrap_or(false);
                *legacy_exact.entry(group(it)).or_insert(0) += ok as i32;
            }
        }
        for t in &tries {
            {
                let mut o = key_options();
                *o = t.o;
            }
            let (mut exact, mut relative, mut fifth, mut other, mut none, mut false_key, mut keyed, mut unkeyed) =
                (0, 0, 0, 0, 0, 0, 0, 0);
            let mut class_exact: BTreeMap<String, i32> = BTreeMap::new();
            for it in &items {
                let d = detect_key(&it.audio);
                let k = d.key;
                let c = key_class(k.map(|k| k.root).unwrap_or(-1), k.map(|k| k.minor).unwrap_or(false), k.is_some(), it.key_root, it.minor);
                if it.key_root >= 0 {
                    *class_exact.entry(group(it)).or_insert(0) += (c == "exact") as i32;
                    keyed += 1;
                    match c {
                        "exact" => exact += 1,
                        "relative" => relative += 1,
                        "fifth" => fifth += 1,
                        "none" => none += 1,
                        _ => other += 1,
                    }
                } else {
                    unkeyed += 1;
                    false_key += (c == "false") as i32;
                }
            }
            let mut worse = String::new();
            for (k, v) in &legacy_exact {
                let e = class_exact.get(k).copied().unwrap_or(0);
                if e < *v {
                    worse.push_str(&format!(" !{k} {e}<{v}"));
                }
            }
            println!(
                "hpss {} start {:.1} x {:.2} s margin {:.2} | exact {:3}/{} rel {:3} fifth {:2} other {:3} none {:3} | false {:3}/{}{}",
                t.o.hpss_frames, t.o.tonic_start, t.o.start_seconds, t.o.min_margin, exact, keyed, relative, fifth, other, none, false_key, unkeyed, worse
            );
        }
        return;
    }
    let mut key_table: BTreeMap<String, BTreeMap<String, i32>> = BTreeMap::new();
    let mut tempo_table: BTreeMap<String, BTreeMap<String, i32>> = BTreeMap::new();
    let mut whole_table: BTreeMap<String, BTreeMap<String, i32>> = BTreeMap::new();
    let (mut seconds, mut audio) = (0.0, 0.0);
    for it in &items {
        let t0 = Instant::now();
        let (mut kr, mut km, mut kg) = (-1, false, false);
        let (bpm, whole);
        if legacy {
            let d = legacy_key(it);
            if let Some(k) = d.key {
                kr = k.root;
                km = k.minor;
                kg = true;
            }
            let r = legacy_tempo(it);
            bpm = r.bpm;
            whole = r.beats >= 3.9 && (r.beats - r.beats.round()).abs() <= 0.04 && r.confidence >= 0.35;
        } else {
            let a = analyse(&it.audio, &format!("{}.wav", it.name), false);
            if let Some(k) = a.key {
                kr = k.root;
                km = k.minor;
                kg = true;
            }
            bpm = a.bpm;
            whole = a.whole_beats;
        }
        seconds += t0.elapsed().as_secs_f64();
        audio += it.audio.frames() as f64 / it.audio.sample_rate;
        let g = format!(
            "{} {}",
            match it.kind {
                loop_corpus::Kind::Drums => "drums",
                loop_corpus::Kind::Tonal => "tonal",
                loop_corpus::Kind::Mixed => "mixed",
                loop_corpus::Kind::OneShot => "1shot",
            },
            it.style
        );
        let kc = key_class(kr, km, kg, it.key_root, it.minor);
        *key_table.entry(g.clone()).or_default().entry(kc.to_string()).or_insert(0) += 1;
        *key_table.entry("ALL".to_string()).or_default().entry(kc.to_string()).or_insert(0) += 1;
        if it.bpm > 0.0 {
            let tc = tempo_class(bpm, it.bpm);
            *tempo_table.entry(g.clone()).or_default().entry(tc.to_string()).or_insert(0) += 1;
            *tempo_table.entry("ALL".to_string()).or_default().entry(tc.to_string()).or_insert(0) += 1;
            let ok = whole && (bpm * it.beats / it.bpm - (bpm * it.beats / it.bpm).round()).abs() < 0.05;
            *whole_table.entry(g.clone()).or_default().entry(if ok { "whole-ok" } else { "whole-miss" }.to_string()).or_insert(0) += 1;
            *whole_table.entry("ALL".to_string()).or_default().entry(if ok { "whole-ok" } else { "whole-miss" }.to_string()).or_insert(0) += 1;
        } else {
            let c = if whole { "whole-false" } else { "whole-none-ok" };
            *whole_table.entry(g.clone()).or_default().entry(c.to_string()).or_insert(0) += 1;
        }
        if list {
            println!(
                "{:<36} bpm {:7.2} (want {:6.1}) {:<6} | key {:<3}{} (want {}{}) {}",
                it.name,
                bpm,
                it.bpm,
                tempo_class(bpm, if it.bpm > 0.0 { it.bpm } else { 1.0 }),
                if kg { loop_corpus::note_name(kr) } else { "-" },
                if kg && km { "m" } else { "" },
                if it.key_root >= 0 { loop_corpus::note_name(it.key_root) } else { "-" },
                if it.minor { "m" } else { "" },
                kc
            );
        }
    }
    let print = |title: &str, t: &BTreeMap<String, BTreeMap<String, i32>>, cols: &[&str]| {
        println!("\n{title}");
        print!("{:<18}", "class");
        for c in cols {
            print!(" {:>9}", c);
        }
        println!();
        for (g, row) in t {
            let n: i32 = row.values().sum();
            print!("{:<18}", g);
            for c in cols {
                match row.get(*c) {
                    Some(v) => print!(" {:>9}", format!("{v}/{n}")),
                    None => print!(" {:>9}", "-"),
                }
            }
            println!();
        }
    };
    print("KEY", &key_table, &["exact", "relative", "fifth", "parallel", "other", "none", "none-ok", "false"]);
    print("TEMPO", &tempo_table, &["exact", "octave", "third", "other", "none"]);
    print("WHOLE BEATS", &whole_table, &["whole-ok", "whole-miss", "whole-none-ok", "whole-false"]);
    println!(
        "\n{} items, {:.1} s of audio analysed in {:.2} s ({:.1} ms per second of audio)",
        items.len(),
        audio,
        seconds,
        if audio > 0.0 { 1000.0 * seconds / audio } else { 0.0 }
    );
}
