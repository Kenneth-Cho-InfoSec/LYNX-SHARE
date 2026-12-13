//! Translation of `flpexport171e_writer_reads_back` from `tests/FlpExport171eTests.inc`, against the
//! public FLP writer/reader (`flp::write_project` / `flp::parse_project`).
//! Skipped: the other cases in that file drive the whole `Song -> .flp` conversion and `flpexport` helpers
//! that are not public in the Rust module.

use lynx_formats::flp::{Arrangement, Channel, ChannelType, MixerInsert, Note, Pattern, PlaylistItem, Project};
use lynx_formats::flp_write::write_project;
use lynx_formats::flp::parse_project;
use lynx_formats::flp_write::WriteOptions;

#[test]
fn flpexport171e_writer_reads_back() {
    let mut p = Project::default();
    p.tempo = 97.5;
    p.title = "Title ç".into();
    p.channels.push(Channel {
        index: 0,
        channel_type: ChannelType::Sampler,
        name: "Kick".into(),
        sample_path: "C:/k.wav".into(),
        has_levels: true,
        volume: 9000,
        pan: 3200,
        ..Default::default()
    });
    let mut pat = Pattern { index: 1, name: "P".into(), ..Default::default() };
    pat.notes.push(Note { position: 96, length: 0, key: 64, velocity: 90, ..Default::default() });
    p.patterns.push(pat);
    let mut a = Arrangement { name: "Main".into(), ..Default::default() };
    a.items.push(PlaylistItem { position: 384, length: 384, index: 1, track: 2, ..Default::default() });
    p.arrangements.push(a);
    let m = MixerInsert { index: 1, name: "Bus".into(), routes: vec![0, 3], has_routes: true, ..Default::default() };
    p.mixer.push(MixerInsert::default());
    p.mixer.push(m);

    let bytes = write_project(&p, &WriteOptions::default());
    let back = parse_project(&bytes, false).expect("the written project reads back");
    assert_eq!(back.version, "26.1.7.5654");
    assert_eq!(back.tempo, 97.5);
    assert_eq!(back.title, "Title ç");
    assert_eq!(back.channels.len(), 1);
    assert_eq!(back.channels[0].name, "Kick");
    assert_eq!(back.channels[0].sample_path, "C:/k.wav");
    assert_eq!((back.channels[0].volume, back.channels[0].pan), (9000, 3200));
    assert_eq!(back.patterns.len(), 1);
    assert_eq!(back.patterns[0].notes.len(), 1);
    assert_eq!(back.patterns[0].notes[0].key, 64);
    assert_eq!((back.patterns[0].notes[0].position, back.patterns[0].notes[0].velocity), (96, 90));
    assert_eq!(back.arrangements.len(), 1);
    assert_eq!(back.arrangements[0].items.len(), 1);
    assert_eq!(back.arrangements[0].items[0].track, 2);
    assert_eq!(back.arrangements[0].items[0].position, 384);
    assert_eq!(back.arrangements[0].name, "Main");
    assert_eq!(back.mixer_track_count, 127);
    assert_eq!(back.mixer.len(), 127);
    assert!(back.mixer.len() > 1);
    assert_eq!(back.mixer[1].name, "Bus");
    assert_eq!(back.mixer[1].routes, vec![0, 3]);
    // undescribed inserts route to the Master, as FL's defaults
    assert!(back.mixer.len() > 7);
    assert_eq!(back.mixer[7].routes, vec![0]);
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
}
