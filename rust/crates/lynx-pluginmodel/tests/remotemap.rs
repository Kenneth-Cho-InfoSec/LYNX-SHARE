use lynx_core::preferences::{GlobalLink, GlobalMapping, MidiPrefs};
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::links::{LINK_NOTE_BASE, RemoteAction};
use lynx_core::song::project::ClipGrid;
use lynx_core::song::Song;
use lynx_pluginmodel::remotemap as rm;

fn song_with_scenes(scenes: usize) -> Song {
    let mut song = Song::default();
    let grid = ClipGrid {
        scenes: (0..scenes).map(|_| Default::default()).collect(),
        ..Default::default()
    };
    song.clip_grid = Some(grid);
    song
}

fn parameter() -> AutomationTarget {
    AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() }
}

#[test]
fn every_action_target_round_trips() {
    let actions = [
        RemoteAction::CrossfaderLeft,
        RemoteAction::CrossfaderCentre,
        RemoteAction::CrossfaderRight,
        RemoteAction::SceneUp,
        RemoteAction::SceneDown,
        RemoteAction::LaunchSelectedScene,
        RemoteAction::CancelLaunch,
    ];
    let _ = [
        RemoteAction::Parameter,
        RemoteAction::ClipSlot,
        RemoteAction::SceneLaunch,
        RemoteAction::TrackStop,
        RemoteAction::StopAllClips,
        RemoteAction::Play,
        RemoteAction::Stop,
        RemoteAction::Record,
        RemoteAction::SessionRecord,
        RemoteAction::Metronome,
        RemoteAction::CrossfaderLeft,
        RemoteAction::CrossfaderCentre,
        RemoteAction::CrossfaderRight,
        RemoteAction::SceneUp,
        RemoteAction::SceneDown,
        RemoteAction::LaunchSelectedScene,
        RemoteAction::CancelLaunch,
        RemoteAction::LaunchSelectedClip,
        RemoteAction::Overdub,
        RemoteAction::LoopSwitch,
        RemoteAction::PunchIn,
        RemoteAction::PunchOut,
    ];
    for action in actions {
        let target = rm::Target::of(action);
        assert!(rm::valid(&target), "{action:?}");
        assert!(rm::is_button(&target));
        assert!(rm::can_be_global(&target), "{action:?}");
    }
}

#[test]
fn clip_launch_key_and_midi_mappings() {
    let mut song = song_with_scenes(4);
    let clip = rm::Target::selected_clip(2);
    assert!(rm::valid(&clip));
    assert!(!rm::can_be_global(&clip));
    assert!(!rm::valid(&rm::Target::selected_clip(-1)));

    assert_eq!(rm::assign_key(&mut song, &rm::Target::of(RemoteAction::SceneDown), 'J' as i32), rm::Refusal::None);
    assert_eq!(rm::assign_key(&mut song, &clip, 'K' as i32), rm::Refusal::None);
    assert_eq!(
        rm::assign_midi(&mut song, &rm::Target::of(RemoteAction::CrossfaderLeft), rm::MidiControl { channel: 0, number: 20, port: -1 }),
        rm::Refusal::None
    );

    let fires = rm::key_fires(&song, 'K' as i32, true);
    assert_eq!(fires.len(), 1);
    assert_eq!(fires[0].target, clip);
    assert_eq!(fires[0].edge, rm::Edge::Press);
    assert_eq!(rm::key_of(&song, &rm::Target::of(RemoteAction::SceneDown)).key, 'J' as i32);

    let cc = rm::midi_fires(&song, 0, 20, 64, 0, -1);
    assert_eq!(cc.len(), 1);
    assert_eq!(cc[0].edge, rm::Edge::Press);
    assert_eq!(cc[0].target.action, RemoteAction::CrossfaderLeft);
    assert_eq!(rm::midi_fires(&song, 0, 20, 63, 64, -1)[0].edge, rm::Edge::Release);
}

#[test]
fn ranges_and_edges() {
    assert_eq!(rm::apply_range(0.5, 0.2, 0.8), 0.5);
    assert_eq!(rm::apply_range(0.5, 0.8, 0.2), 0.5);
    assert_eq!(rm::apply_range(-1.0, 0.2, 0.8), 0.2);
    assert_eq!(rm::apply_range(f32::NAN, 0.2, 0.8), 0.2);
    assert_eq!(rm::key_toggle(0.2, 0.2, 0.8), 0.8);
    assert_eq!(rm::key_toggle(0.5, 0.2, 0.8), 0.2);
    assert_eq!(rm::midi_edge(20, 64, 0), rm::Edge::Press);
    assert_eq!(rm::midi_edge(20, 63, 64), rm::Edge::Release);
    assert_eq!(rm::midi_edge(20, 64, 64), rm::Edge::None);
    assert_eq!(rm::midi_edge(LINK_NOTE_BASE + 3, 1, 0), rm::Edge::Press);
    assert_eq!(rm::midi_edge(LINK_NOTE_BASE + 3, 0, 1), rm::Edge::Release);
}

#[test]
fn assignment_refusals_and_unmap() {
    let mut song = song_with_scenes(4);
    let control = rm::MidiControl { channel: 0, number: 21, port: -1 };
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::slot(2, 0), control), rm::Refusal::None);
    // Same control on another slot of the same track is refused.
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::slot(2, 1), control), rm::Refusal::SameTrack);
    // A scene cannot take a control already launching a slot.
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::scene_launch(0), control), rm::Refusal::UsedBySlot);
    // Invalid control / target.
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::slot(2, 0), rm::MidiControl { number: -1, ..control }), rm::Refusal::Invalid);
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::of(RemoteAction::Play), rm::MidiControl { number: 200, ..control }), rm::Refusal::Invalid);

    let removed = rm::unmap(&mut song, &rm::Target::slot(2, 0), rm::Mode::Midi);
    assert_eq!(removed, 1);
    assert!(song.remote_mappings.is_empty());
}

#[test]
fn parameter_links_and_rows() {
    let mut song = Song::default();
    let target = rm::Target::parameter(parameter());
    assert_eq!(rm::assign_midi(&mut song, &target, rm::MidiControl { channel: 2, number: 74, port: 1 }), rm::Refusal::None);
    assert_eq!(song.midi_links.len(), 1);
    assert_eq!(song.midi_links[0].port, 1);
    // Learning the same parameter again replaces its link.
    assert_eq!(rm::assign_midi(&mut song, &target, rm::MidiControl { channel: 3, number: 75, port: -1 }), rm::Refusal::None);
    assert_eq!(song.midi_links.len(), 1);

    let rows = rm::rows(&song, rm::Mode::Midi);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].link && rows[0].has_range);
    assert!(rm::set_range(&mut song, &rows[0], 0.25, 1.5));
    assert_eq!((song.midi_links[0].min, song.midi_links[0].max), (0.25, 1.0));
    assert!(rm::invert_range(&mut song, &rows[0]));
    assert_eq!((song.midi_links[0].min, song.midi_links[0].max), (1.0, 0.0));
    assert!(rm::remove_row(&mut song, &rows[0]));
    assert!(song.midi_links.is_empty());

    assert_eq!(rm::midi_of(&song, &target).found, false);
}

#[test]
fn text_for_controls_and_notes() {
    assert_eq!(rm::note_text(60), "C3");
    assert_eq!(rm::note_text(-5), "C-2");
    assert_eq!(rm::note_text(200), "G8");
    assert_eq!(rm::control_text(16), "CC 16");
    assert_eq!(rm::control_text(LINK_NOTE_BASE + 60), "C3");
    assert_eq!(rm::control_text(128), "");
}

#[test]
fn global_mapping_round_trip() {
    let mut song = song_with_scenes(3);
    let mut prefs = MidiPrefs::default();
    let target = rm::Target::scene_launch(1);
    assert_eq!(rm::assign_midi(&mut song, &target, rm::MidiControl { channel: 0, number: 30, port: -1 }), rm::Refusal::None);

    let row = rm::rows(&song, rm::Mode::Midi)[0].clone();
    assert!(rm::can_move(&song, &prefs, &row, true));
    assert!(rm::move_to_every_project(&mut song, &mut prefs, &row));
    assert!(song.remote_mappings.is_empty());
    assert_eq!(prefs.global_mappings.len(), 1);
    assert_eq!(prefs.global_mappings[0], GlobalMapping { channel: 0, number: 30, port: -1, action: 2, scene: 1 });

    let global_rows = rm::global_rows(&song, &prefs);
    assert_eq!(global_rows.len(), 1);
    assert!(global_rows[0].global && !global_rows[0].overridden);
    assert_eq!(rm::midi_of_with_prefs(&song, &prefs, &target).number, 30);
    assert_eq!(rm::active_global_mappings(&song, &prefs).len(), 1);

    // A project mapping of the same control overrides the global one.
    assert_eq!(rm::assign_midi(&mut song, &target, rm::MidiControl { channel: 0, number: 30, port: -1 }), rm::Refusal::None);
    assert!(rm::global_rows(&song, &prefs)[0].overridden);
    assert!(rm::active_global_mappings(&song, &prefs).is_empty());

    // Moving back removes the project mapping first.
    let row = rm::global_rows(&song, &prefs)[0].clone();
    assert!(rm::move_to_this_project(&mut song, &mut prefs, &row));
    assert!(prefs.global_mappings.is_empty());
    assert_eq!(song.remote_mappings.len(), 1);
}

#[test]
fn global_parameter_link_round_trip() {
    let mut song = Song::default();
    let mut prefs = MidiPrefs::default();
    let target = rm::Target::parameter(parameter());
    assert_eq!(rm::assign_midi(&mut song, &target, rm::MidiControl { channel: 1, number: 40, port: 2 }), rm::Refusal::None);
    let row = rm::rows(&song, rm::Mode::Midi)[0].clone();
    assert!(rm::move_to_every_project(&mut song, &mut prefs, &row));
    assert_eq!(prefs.global_links.len(), 1);
    assert_eq!(prefs.global_links[0].channel, 1);
    assert_eq!(prefs.global_links[0].port, 2);
    assert_eq!(rm::midi_of_with_prefs(&song, &prefs, &target).number, 40);

    let row = rm::global_rows(&song, &prefs)[0].clone();
    assert!(rm::set_global_range(&mut prefs, &row, -1.0, 2.0));
    assert_eq!((prefs.global_links[0].min, prefs.global_links[0].max), (0.0, 1.0));
    assert!(rm::move_to_this_project(&mut song, &mut prefs, &row));
    assert!(prefs.global_links.is_empty());
    assert_eq!(song.midi_links.len(), 1);
}

#[test]
fn scene_rows_follow_insert_and_remove() {
    let mut song = song_with_scenes(4);
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::slot(1, 2), rm::MidiControl { channel: 0, number: 10, port: -1 }), rm::Refusal::None);
    rm::scenes_inserted(&mut song, 2);
    assert_eq!(song.remote_mappings[0].scene, 3);
    rm::scene_removed(&mut song, 1);
    assert_eq!(song.remote_mappings[0].scene, 2);
    rm::scene_removed(&mut song, 2);
    assert!(song.remote_mappings.is_empty());
}

#[test]
fn used_numbers_bits() {
    let mut song = Song::default();
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::of(RemoteAction::Play), rm::MidiControl { channel: 0, number: 65, port: -1 }), rm::Refusal::None);
    assert_eq!(rm::assign_midi(&mut song, &rm::Target::of(RemoteAction::Stop), rm::MidiControl { channel: 0, number: LINK_NOTE_BASE + 3, port: -1 }), rm::Refusal::None);
    let mut ccs = [0u64; 2];
    let mut notes = [0u64; 2];
    rm::used_numbers(&song, &mut ccs, &mut notes);
    assert_eq!(ccs, [0, 1u64 << 1]);
    assert_eq!(notes, [1u64 << 3, 0]);

    let global = vec![lynx_core::song::links::RemoteMapping { number: 2, ..Default::default() }];
    let mut ccs = [0u64; 2];
    let mut notes = [0u64; 2];
    rm::used_numbers_with_global(&global, &mut ccs, &mut notes);
    assert_eq!(ccs, [1u64 << 2, 0]);
    assert_eq!(notes, [0, 0]);
}

#[test]
fn global_link_with_invalid_target_is_inactive() {
    let song = Song::default();
    let prefs = MidiPrefs {
        global_links: vec![GlobalLink { kind: 0, ..Default::default() }],
        ..Default::default()
    };
    assert_eq!(rm::active_global_mappings(&song, &prefs).len(), 0);
}
