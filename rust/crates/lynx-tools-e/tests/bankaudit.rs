// bankaudit (tools/bankaudit.cpp): the pure logic (presets.txt parsing, channel buildability
// through the ported BankStates, report figures) and the binary, whose fruitkick / drumaxx /
// drumsynth lines are pinned to the C++ oracle's output on the same presets. Plucked, drumpad
// and sakura have no Instrument port yet and are reported unavailable.

use std::process::Command;

use lynx_tools_e::bankaudit::*;

#[test]
fn preset_file_round_trip_through_parsers() {
    let text = "# LYNX bank candidates\n\
                fruitkick|kicks|Deep|60:100:0.5;62:80:0.4@1.2|100,-500,70,130,20,5\n\
                plucked|keys|Short|48|200,30,1,0,1\n\
                unknown|misc|Nope|60|1,2,3\n";
    let entries = parse_presets(text);
    assert_eq!(entries.len(), 3);
    assert!(buildable(&entries[0]));
    assert!(buildable(&entries[1]));
    assert!(!buildable(&entries[2])); // the C++ prints "(cannot build)" and counts it bad
    assert_eq!(cannot_build_line(&entries[2].name), format!("{:<28}  (cannot build)\n", "Nope"));

    let notes = parse_notes(&entries[0].notes_text);
    assert_eq!(render_length_frames(&notes, 48000), ((1.2 + 0.4 + 4.0) * 48000.0) as usize);
    assert_eq!(events_in_block(&notes, 0.0, 0.25).len(), 1);
    assert_eq!(events_in_block(&notes, 0.25, 1.2), vec![NoteEvent::Off { key: 60 }]);
}

#[test]
fn figures_for_a_decayed_tone_buffer() {
    // a 220 Hz tone at 0.25 amplitude decaying to silence halfway: the length figure is the
    // last frame above peak*0.001, here just past the midpoint
    let rate = 48000;
    let total = rate as usize;
    let mut x = vec![0.0f32; total];
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f64 / rate as f64;
        let env = if i < total / 2 { 1.0 } else { 0.0 };
        *v = (0.25 * env * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32;
    }
    let s = analyse(&x, &x, rate);
    assert!((s.peak - 0.25).abs() < 0.002);
    assert_eq!(s.last, total / 2 - 1);
    assert!((s.body_hz - 220.0).abs() < 8.0, "body {}", s.body_hz);
    let line = report_line("kicks", "Tone", &s, rate);
    assert!(line.contains("len  0.50 s"), "{line}");
    assert!(!line.contains("CHECK"), "{line}");

    // the WAV dump keeps a 0.1 s tail past the last audible frame
    let kept = wav_trimmed_len(total, s.last, rate);
    assert_eq!(kept, total / 2 - 1 + rate as usize / 10);
    let w = write_wav16(&x[..kept], &x[..kept], rate);
    assert_eq!(w.len(), 44 + 4 * kept);
}

// --- the binary: exit codes and lines pinned to the C++ bankaudit oracle ---------------------

fn run_bin(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bankaudit")).args(args).output().unwrap()
}

fn presets_file(text: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("bankaudit-presets-{}-{n}.txt", std::process::id()));
    std::fs::write(&p, text).unwrap();
    p
}

#[test]
fn usage_error_is_exit_2() {
    let o = run_bin(&[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("usage: bankaudit"));
}

#[test]
fn cannot_build_lines_and_exit_1() {
    // oracle: build-cpp bankaudit on this file prints exactly these lines and exits 1
    let f = presets_file("nosuch|misc|Nope|60|1,2,3\nfruitkick|kicks|Short|60|1\n");
    let o = run_bin(&[f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "Nope                          (cannot build)\nShort                         (cannot build)\n"
    );
}

#[test]
fn fruitkick_line_matches_the_cpp_oracle() {
    let f = presets_file("fruitkick|kicks|Deep|60:100:0.5|100,-500,70,130,20,5\n");
    let o = run_bin(&[f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "kicks        Deep                         peak   -4.6  rms  -19.0  len  0.50 s  centroid    135 Hz  body     49 Hz  width 0.00\n"
    );
}

#[test]
fn drumaxx_line_matches_the_cpp_oracle() {
    let voice = vec!["0.5"; 38].join(",");
    let f = presets_file(&format!("drumaxx|kits|Kit1|36:100:0.5|36,0.8,0.5,{voice}\n"));
    let o = run_bin(&[f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "kits         Kit1                         peak  -19.5  rms  -38.6  len  0.42 s  centroid    609 Hz  body    178 Hz  width 0.00\n"
    );
}

#[test]
fn drumsynth_silent_defaults_match_the_cpp_oracle() {
    // fresh-patch defaults with the level at 0: silent in the oracle too (CHECK, exit 1)
    let mut v = vec!["0"; 38];
    v[4] = "500";
    v[10] = "500";
    v[15] = "-1";
    for i in [5, 6, 7, 8, 9, 11, 12, 13, 14, 17, 19, 20, 21] {
        v[i] = "64";
    }
    v[35] = "50";
    v[37] = "64";
    let f = presets_file(&format!("drumsynth|kits|Kit2|48:100:0.5|48,{}\n", v.join(",")));
    let o = run_bin(&[f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "kits         Kit2                         peak -180.0  rms -180.0  len  0.00 s  centroid      0 Hz  body      0 Hz  width 0.00  <-- CHECK\n"
    );
}

#[test]
fn plucked_is_unavailable_without_an_engine() {
    let f = presets_file("plucked|keys|P|60|200,30,1,0,1\n");
    let o = run_bin(&[f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no render engine"));
}

#[test]
fn wav_dump_writes_the_trimmed_file() {
    let dir = std::env::temp_dir().join(format!("bankaudit-wavs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = presets_file("fruitkick|kicks|Deep|60:100:0.5|100,-500,70,130,20,5\n");
    let o = run_bin(&[f.to_str().unwrap(), dir.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0));
    let w = std::fs::read(dir.join(wav_file_name("fruitkick", "Deep"))).unwrap();
    assert_eq!(&w[0..4], b"RIFF");
    assert!(w.len() > 44);
    let _ = std::fs::remove_dir_all(&dir);
}
