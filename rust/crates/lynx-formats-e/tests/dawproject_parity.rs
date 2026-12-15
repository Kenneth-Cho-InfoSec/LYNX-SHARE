//! A saved project through DAWproject export, LYNX's extras injection, and import again: the model
//! boundary keeps what it can, and the extras element carries what it cannot.
//!
//! Derived from `tests/DawProject190jfTests.inc`'s export / import round trip and LYNX's
//! `<LynxExtras>` extension.

use lynx_formats::dawproject::{export_daw_project, import_daw_project, is_daw_project_data};
use lynx_formats::model::{
    ClipInfo, ClipKind, MarkerInfo, MemoryProject, NoteInfo, PatternInfo, ProjectSink as _, SongInfo, TrackInfo,
};
use lynx_formats::zip;
use lynx_formats_e::dawproject_package::{
    ArrangementInfo, DawProjectExtras, PatternBlock, SignaturePoint, SongLoop, TempoPoint, VcaFader, inject_extras,
};

fn project() -> MemoryProject {
    let mut song = MemoryProject::new();
    song.set_info(SongInfo { title: "Parity".into(), artist: "Me".into(), bpm: 120.0, numerator: 4, denominator: 4, ..Default::default() });
    let track = song.add_track(TrackInfo { name: "Synth".into(), ..Default::default() });
    let pattern = song.add_pattern(PatternInfo {
        name: "P".into(),
        length_ticks: 1920,
        notes: vec![NoteInfo { start: 0, length: 960, key: 60, velocity: 1.0, ..Default::default() }],
        ..Default::default()
    });
    song.add_clip(ClipInfo { kind: ClipKind::Pattern, track, pattern: Some(pattern), length: 1920, ..Default::default() });
    song.add_marker(MarkerInfo { tick: 960, name: "M".into(), ..Default::default() });
    song
}

#[test]
fn a_saved_project_survives_export_extras_and_import() {
    let song = project();
    let bytes = export_daw_project(&song);
    assert!(is_daw_project_data(&bytes));

    let reader = zip::Reader::open(&bytes).unwrap();
    let project_xml = String::from_utf8(reader.extract_name("project.xml", 512 << 20).unwrap()).unwrap();
    let metadata = reader.extract_name("metadata.xml", 16 << 20).unwrap();

    let extras = DawProjectExtras {
        vca_faders: vec![VcaFader {
            name: "Drums".into(),
            colour: 0xFF00_00FF,
            level: 0.75,
            muted: true,
            members: vec![1, 3],
            parent: -1,
        }],
        arrangements: vec![ArrangementInfo {
            name: "Alt".into(),
            loop_start: 0,
            loop_end: 3840,
            pattern_blocks: vec![PatternBlock { pattern: 0, start: 960, muted: true }],
        }],
        current_arrangement: 0,
        pattern_blocks: vec![PatternBlock { pattern: 0, start: 1920, muted: false }],
        song_loop: Some(SongLoop { start: 0, end: 7680, off: false }),
        tempo_points: vec![TempoPoint { time: 0.0, bpm: 120.0, linear: false }, TempoPoint { time: 8.0, bpm: 180.0, linear: true }],
        tempo_time_unit: "beats".into(),
        signature_points: vec![SignaturePoint { time: 0.0, numerator: 7, denominator: 8 }],
        signature_time_unit: "beats".into(),
        ..Default::default()
    };
    let injected = inject_extras(&project_xml, &extras);
    let archive = zip::write(&[
        zip::NewEntry { name: "project.xml".into(), data: injected.into_bytes() },
        zip::NewEntry { name: "metadata.xml".into(), data: metadata },
    ])
    .unwrap();

    // the extras element reads back
    let read = DawProjectExtras::read(&archive).unwrap();
    assert_eq!(read.vca_faders, extras.vca_faders);
    assert_eq!(read.arrangements, extras.arrangements);
    assert_eq!(read.current_arrangement, 0);
    assert_eq!(read.pattern_blocks, extras.pattern_blocks);
    assert_eq!(read.song_loop, extras.song_loop);
    assert_eq!(read.tempo_points, extras.tempo_points);
    assert_eq!(read.tempo_time_unit, "beats");
    assert_eq!(read.signature_points, extras.signature_points);
    assert_eq!(read.signature_time_unit, "beats");

    // and the model's own data is still there
    let (back, _) = import_daw_project(&archive).unwrap();
    assert_eq!(back.info.title, "Parity");
    assert_eq!(back.info.artist, "Me");
    assert_eq!(back.info.bpm, 120.0);
    assert_eq!(back.tracks[0].name, "Synth");
    assert_eq!(back.patterns.len(), 1);
    assert_eq!(back.patterns[0].notes.len(), 1);
    assert_eq!(back.patterns[0].notes[0].key, 60);
    assert_eq!(back.clips.len(), 1);
    assert_eq!(back.clips[0].kind, ClipKind::Pattern);
    assert_eq!(back.markers[0].name, "M");
}
