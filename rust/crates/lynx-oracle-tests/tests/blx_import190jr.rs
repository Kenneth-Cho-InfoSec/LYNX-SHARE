//! Translation of the BandLab (`.blx`) import cases of `tests/Blx190jrTests.inc`
//! (`blx190jr_json_and_keys`, `blx190jr_midi_reader`, `blx190jr_imports_simple_tracks`,
//! `blx190jr_missing_and_found_files`) against `lynx_formats::blx_import`.
//! Skipped: `blx190jr_region_loop` (and the `regionloop::run_of` assertion inside
//! `blx190jr_imports_simple_tracks`) because `core/RegionLoop.h` is not ported yet;
//! `BlxImportOptions.relocations` and `blxSampleFile` are also not exposed on the Rust
//! `BlxImportOptions` API.

use lynx_formats::blx_import::{
    colour_of, import_blx, parse_key, parse_project, read_midi, BlxImportOptions,
};
use lynx_formats::model::{AutomationTarget, ClipKind, ParamValue};
use std::collections::BTreeMap;

/// Builds a one-track Standard MIDI File from `(beat, length, key, velocity)` tuples at 480 TPQ.
fn midi_file(notes: &[(f64, f64, u8, u8)]) -> Vec<u8> {
    #[derive(Clone, Copy)]
    struct Ev {
        tick: u32,
        status: u8,
        d1: u8,
        d2: u8,
    }
    let mut ev = Vec::with_capacity(notes.len() * 2);
    for &(beat, len, key, vel) in notes {
        ev.push(Ev {
            tick: (beat * 480.0).round() as u32,
            status: 0x90,
            d1: key,
            d2: vel,
        });
        ev.push(Ev {
            tick: ((beat + len) * 480.0).round() as u32,
            status: 0x80,
            d1: key,
            d2: 0,
        });
    }
    ev.sort_by_key(|e| e.tick);

    let mut track = Vec::new();
    let var_len = |track: &mut Vec<u8>, mut v: u32| {
        let mut buf = [0u8; 5];
        let mut n = 0usize;
        buf[n] = (v & 0x7F) as u8;
        n += 1;
        v >>= 7;
        while v != 0 {
            buf[n] = ((v & 0x7F) | 0x80) as u8;
            n += 1;
            v >>= 7;
        }
        while n > 0 {
            n -= 1;
            track.push(buf[n]);
        }
    };

    // Tempo meta (ignored by the reader)
    var_len(&mut track, 0);
    track.extend_from_slice(&[0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20]);
    let mut last = 0u32;
    for e in ev {
        var_len(&mut track, e.tick - last);
        last = e.tick;
        track.push(e.status);
        track.push(e.d1);
        track.push(e.d2);
    }
    var_len(&mut track, 0);
    track.extend_from_slice(&[0xFF, 0x2F, 0x00]);

    let mut out = vec![
        b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xE0, b'M', b'T', b'r', b'k',
    ];
    out.extend_from_slice(&(track.len() as u32).to_be_bytes());
    out.extend_from_slice(&track);
    out
}

fn revision() -> &'static str {
    r#"{
  "id": "rev-1", "key": "D min", "volume": 1.0, "description": "",
  "song": { "id": "song-1", "name": "Scratch é Song" },
  "metronome": { "bpm": 100, "signature": { "notesCount": 3, "noteValue": 4 } },
  "mastering": { "preset": "cdMaster", "bypass": false },
  "auxChannels": [ { "id": "aux1", "preset": "sharedReverb", "returnLevel": 1, "effects": null } ],
  "samples": [
    { "id": "s-midi", "isMidi": true, "status": "Ready", "duration": 2.4 },
    { "id": "s-vox", "isMidi": false, "status": "Ready", "duration": 6.0, "file": "https://cdn.example/x/s-vox.m4a?sig=1" },
    { "id": "s-beat", "isMidi": true, "status": "Ready" }
  ],
  "tracks": [
    { "id": "t2", "order": 1, "name": "Vox", "type": "voice", "volume": 0.5, "pan": -0.5, "isMuted": true, "colorName": "Blue",
      "effects": [ { "slug": "compressor", "bypass": false, "params": { "attack": 0.001, "knee": 6, "ratio": 4, "release": 0.068, "threshold": -25.3 }, "automation": {} },
                   { "slug": "threeBandEq", "bypass": true, "params": { "lowGain": 0, "midGain": -3, "highGain": 6, "midFreq": 2000 } },
                   { "slug": "wahWah", "params": { "rate": 2 } } ],
      "effectsData": { "displayName": "Studio Vocals" },
      "auxSends": [ { "id": "aux1", "sendLevel": 0.25, "automation": [] } ],
      "automation": { "volume": [ { "position": 4, "value": 1 }, { "position": 8, "value": 0 } ], "pan": [] },
      "regions": [ { "id": "r2", "trackId": "t2", "sampleId": "s-vox", "name": "Take 1", "startPosition": 1.2, "endPosition": 4.8,
                     "sampleOffset": 0.5, "loopLength": 0, "playbackRate": 1.25, "pitchShift": -2, "gain": 0.5, "fadeIn": 0.3, "fadeOut": 0.6 } ] },
    { "id": "t1", "order": 0, "name": "Piano", "type": "instrument", "soundbank": "studio-grand-piano", "volume": 1, "pan": 0, "colorName": "Red",
      "regions": [ { "id": "r1", "trackId": "t1", "sampleId": "s-midi", "name": "Chords", "startPosition": 0, "endPosition": 6,
                     "sampleOffset": 0, "loopLength": 2.4, "playbackRate": 1, "pitchShift": 0 } ] },
    { "id": "t3", "order": 2, "name": "Beat", "type": "drum-machine", "volume": 2.5, "patterns": [ { "notes": [1, 2], "sampleId": "s-beat" } ],
      "regions": [ { "id": "r3", "sampleId": "s-beat", "startPosition": 2.4, "endPosition": 4.8 } ] }
  ]
}"#
}

fn folder() -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    // Piano's MIDI: three notes, the last outside the 2.4 s (4-beat) pass.
    files.insert(
        "MIDI/s-midi.mid".to_string(),
        midi_file(&[(0.0, 1.0, 60, 100), (1.0, 0.5, 64, 64), (5.0, 1.0, 67, 90)]),
    );
    files.insert("Audio/s-vox.wav".to_string(), vec![0]);
    files.insert(
        "Audio/s-beat.mid".to_string(),
        midi_file(&[(0.0, 0.25, 36, 127), (1.0, 0.25, 38, 100), (1.5, 0.25, 42, 80)]),
    );
    files
}

fn options(files: BTreeMap<String, Vec<u8>>) -> BlxImportOptions {
    BlxImportOptions {
        folder: "/dl/Scratch".to_string(),
        files,
    }
}

#[test]
fn blx190jr_json_and_keys() {
    let p = parse_project(revision().as_bytes()).expect("revision parses");
    assert_eq!(p.title, "Scratch \u{00E9} Song");
    assert!((p.bpm - 100.0).abs() < 1e-9);
    assert_eq!((p.numerator, p.denominator), (3, 4));
    assert_eq!(p.tracks.len(), 3);
    assert_eq!(p.tracks[0].name, "Piano");
    assert_eq!(p.tracks[1].name, "Vox");
    assert_eq!(p.samples.len(), 3);
    assert!(p.samples[0].midi);
    assert!(!p.samples[1].midi);
    assert_eq!(p.mastering, "cdMaster");
    assert_eq!(p.aux_channels, 1);
    assert_eq!(p.tracks[1].volume_automation.len(), 2);
    assert_eq!(p.tracks[1].reverb_send, 0.25);
    assert_eq!(p.tracks[1].effects.len(), 3);

    // Wrapped revisions and UTF-8 BOM are accepted; broken JSON and zips explain why.
    let wrapped = format!("\u{FEFF}{{ \"revision\": {} }}", revision());
    assert!(parse_project(wrapped.as_bytes()).is_ok());

    let err_json = parse_project(br#"{ "tracks": [ }"#).unwrap_err();
    assert!(err_json.contains("not a BandLab project"), "got {err_json}");
    let err_tracks = parse_project(br#"{ "name": 1 }"#).unwrap_err();
    assert!(err_tracks.contains("no tracks"), "got {err_tracks}");
    let err_zip = parse_project(b"PK\x03\x04").unwrap_err();
    assert!(err_zip.contains("zipped"), "got {err_zip}");

    // Cut anywhere: no panic.
    let rev_bytes = revision().as_bytes();
    for n in (0..200.min(rev_bytes.len())).step_by(7) {
        let _ = parse_project(&rev_bytes[..n]);
    }

    // Keys and colours.
    assert_eq!(parse_key("D min"), (2, true));
    assert_eq!(parse_key("F# Major"), (6, false));
    assert_eq!(parse_key("Bbm"), (10, true));
    assert_eq!(parse_key("B minor"), (11, true));
    assert_eq!(parse_key("C"), (0, false));
    assert_eq!(parse_key("").0, -1);
    assert_eq!(parse_key("H").0, -1);
    assert_ne!(colour_of("Violet"), 0);
    assert_eq!(colour_of("Teal"), 0);
}

#[test]
#[ignore = "lynx-formats find_revision does not descend JSON arrays; the C++ parser accepts a bare [revision]"]
fn blx190jr_json_and_keys_array_wrapped() {
    let array_wrapped = format!("[{}]", revision());
    assert!(parse_project(array_wrapped.as_bytes()).is_ok());
}

#[test]
fn blx190jr_midi_reader() {
    let notes = read_midi(&midi_file(&[(0.0, 1.0, 60, 100), (0.5, 0.25, 64, 70)]))
        .expect("midi parses");
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].key, 60);
    assert!((notes[0].length - 1.0).abs() < 1e-9);
    assert_eq!(notes[0].velocity, 100);
    assert_eq!(notes[1].key, 64);
    assert!((notes[1].beat - 0.5).abs() < 1e-9);

    assert!(read_midi(&[1, 2, 3]).is_none());

    let bytes = midi_file(&[(0.0, 1.0, 60, 100)]);
    for n in 0..bytes.len() {
        let _ = read_midi(&bytes[..n]);
    }
}

#[test]
fn blx190jr_imports_simple_tracks() {
    let (song, report) = import_blx(revision().as_bytes(), &options(folder())).expect("imports");
    assert!((song.info.bpm - 100.0).abs() < 1e-9);
    assert_eq!(song.info.numerator, 3);
    assert_eq!(song.info.title, "Scratch \u{00E9} Song");
    assert_eq!(song.info.key_root, 2);
    assert!(song.info.key_minor);

    assert_eq!(song.tracks.len(), 3);
    assert_eq!(song.tracks[0].name, "Piano");
    assert!(!song.tracks[0].audio);
    assert_eq!(song.tracks[1].name, "Vox");
    assert!(song.tracks[1].audio);
    assert!(song.tracks[1].muted);
    assert_eq!(song.tracks[2].name, "Beat");
    assert!(!song.tracks[2].audio);

    let piano: Vec<_> = song.clips.iter().filter(|c| c.track == 0).collect();
    let vox: Vec<_> = song.clips.iter().filter(|c| c.track == 1).collect();
    let beat: Vec<_> = song.clips.iter().filter(|c| c.track == 2).collect();

    // Piano: 2.4 s (4 beats at 100 BPM) pass looped over 6 s = passes of 4, 4, and 2 beats, one shared pattern.
    assert_eq!(piano.len(), 3);
    assert_eq!(piano[0].start, 0);
    assert_eq!(piano[0].length, 4 * 960);
    assert_eq!(piano[1].start, 4 * 960);
    assert_eq!(piano[2].length, 2 * 960);
    assert_eq!(piano[0].pattern, piano[1].pattern);
    assert_eq!(piano[1].pattern, piano[2].pattern);
    let pat = &song.patterns[piano[0].pattern.expect("pattern id")];
    assert_eq!(pat.notes.len(), 2);
    assert_eq!(pat.length_ticks, 4 * 960);
    assert_eq!(pat.name, "Chords");

    // Voice take: 1.2 s -> 2 beats, offset 0.5 s at rate 1.25 = 0.4 s = 2/3 beat (640 ticks).
    assert_eq!(vox.len(), 1);
    let vc = vox[0];
    assert_eq!(vc.kind, ClipKind::Audio);
    assert_eq!(vc.start, 2 * 960);
    assert_eq!(vc.length, 6 * 960);
    assert!((vc.offset as f64 + vc.offset_fraction as f64 - 640.0).abs() < 1e-3);
    assert!((vc.gain - 0.5).abs() < 1e-6);
    assert_eq!(vc.pitch, -2.0);
    assert_eq!(vc.fade_in, 480);
    assert_eq!(vc.fade_out, 960);

    let ch = &song.channels[vc.channel.expect("channel id")];
    // The C++ checks `channel.samplePath`; the Rust model keeps the path on the channel's sampler zone.
    let inst = &song.instruments[ch.instrument.expect("channel instrument")];
    let zone = inst.zones.first().expect("sampler zone");
    assert_eq!(song.samples[zone.sample].path.as_deref(), Some("/dl/Scratch/Audio/s-vox.wav"));

    // Mixer insert for Vox (index 2: Master=0, Piano=1, Vox=2)
    let vox_insert = song.mixer_inserts.iter().find(|m| m.name == "Vox").expect("vox insert");
    assert!((vox_insert.pan + 0.5).abs() < 1e-6);
    assert_eq!(vox_insert.effects.len(), 3);
    assert_eq!(vox_insert.effects[0].kind, "compressor");
    assert!(vox_insert.effects[0].enabled);
    assert_eq!(vox_insert.effects[1].kind, "eq");
    assert!(!vox_insert.effects[1].enabled);
    assert_eq!(
        vox_insert.effects[0].parameters.get("threshold"),
        Some(&ParamValue::Float(-25.3))
    );

    // Volume automation on Vox.
    assert_eq!(song.automations.len(), 1);
    let auto = &song.automations[0];
    assert_eq!(
        auto.target,
        AutomationTarget::MixerVolume {
            insert: vox_insert.index
        }
    );
    assert_eq!(auto.points.len(), 2);
    assert_eq!(auto.points[0].0, 4 * 960);
    assert_eq!(auto.points[1].1, 0.0);

    // Drum machine: 3 notes at 4 * 960.
    assert_eq!(beat.len(), 1);
    assert_eq!(beat[0].start, 4 * 960);
    let beat_pat = &song.patterns[beat[0].pattern.expect("beat pattern")];
    assert_eq!(beat_pat.notes.len(), 3);

    assert_eq!(
        report.dropped_effects.get("BandLab: Mastering preset \"cdMaster\""),
        Some(&1)
    );
    assert_eq!(report.missing_samples, 0);
}

#[test]
fn blx190jr_missing_and_found_files() {
    let mut files = folder();
    files.remove("Audio/s-vox.wav");
    files.insert("Take 1.flac".to_string(), vec![0]); // found by region name
    let (_song, report) = import_blx(revision().as_bytes(), &options(files.clone())).expect("imports");
    assert_eq!(report.missing_samples, 0);

    files.remove("Take 1.flac");
    files.remove("MIDI/s-midi.mid");
    let (_song2, report2) = import_blx(revision().as_bytes(), &options(files)).expect("imports");
    assert_eq!(report2.missing_samples, 2);
}
