//! Translation of `tests/Markers165Tests.inc` against the public marker plan API.
//! The transport helper is the C++ test's own, rebuilt on `make_marker_plan` / `marker_step`.
//! Skipped: the `.flp` demo import (needs a file outside the repo) and the export case
//! (`exportopts::makeRenderSong` is not ported).

use lynx_core::song::marker::Marker;
use lynx_core::song::markerplan::{
    make_marker_plan, marker_step, markers, JumpKind,
};
use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{Clip, Song};

fn marker(tick: i64, action: i32, name: &str) -> Marker {
    Marker { tick, action, name: name.into(), ..Default::default() }
}

fn eight_bars() -> Song {
    let mut song = Song::default();
    song.patterns.push(Pattern { name: "P".into(), ..Default::default() });
    song.playlist.push(Clip { pattern: 0, length: 8 * 4 * PPQ as i64, ..Default::default() });
    song.mode = PlayMode::Song;
    song
}

fn bar(n: i64) -> i64 {
    (n - 1) * 4 * PPQ as i64
}

#[derive(Default)]
struct Played {
    beats: Vec<i32>,
    paused: bool,
    at: f64,
}

// The audio thread's Song-mode transport over `blocks` blocks of 512 samples at 120 BPM / 48 kHz.
fn play(song: &Song, blocks: i32, from: f64, user_jump: (i32, f64, i32)) -> Played {
    let plan = make_marker_plan(song, true);
    let tps = 120.0 * PPQ as f64 / (60.0 * 48000.0);
    let end = song.song_length() as f64;
    let mut position = from;
    if position <= 0.0 && plan.start > 0 {
        position = plan.start as f64;
    }
    let (mut pending_at, mut pending_to) = (-1.0f64, -1.0f64);
    let mut out = Played::default();
    for b in 0..blocks {
        if out.paused {
            break;
        }
        if user_jump.0 == b {
            pending_to = user_jump.1;
            pending_at = if user_jump.2 > 0 { markers::quantized_jump_tick(song, position, user_jump.2) as f64 } else { position };
        }
        let mut done = 0;
        while done < 512 && !out.paused {
            let mut n = 512 - done;
            if position >= end {
                position = plan.wrap_to as f64;
            }
            n = n.clamp(1, ((end - position) / tps).ceil() as i32);
            let step = marker_step(&plan, position, n, tps, pending_at);
            n = step.samples;
            // the beats this sub-block plays through
            let next = position + n as f64 * tps;
            // the last sample may run a fraction past the jump: a beat exactly on the jump point is not played
            let mut limit = next.min(end);
            if step.user_jump && next >= pending_at - 1e-6 {
                limit = pending_at;
            } else if let Some(j) = step.jump {
                if next >= j.at as f64 - 1e-6 {
                    limit = j.at as f64;
                }
            }
            let mut beat = (position / PPQ as f64).ceil() as i64;
            while (beat as f64 * PPQ as f64) < limit {
                out.beats.push(beat as i32);
                beat += 1;
            }
            position = next;
            if step.user_jump && position >= pending_at - 1e-6 {
                position = pending_to;
                pending_at = -1.0;
            } else if let Some(j) = step.jump {
                if position >= j.at as f64 - 1e-6 {
                    if j.kind != JumpKind::Jump {
                        position = j.to as f64;
                        out.paused = true;
                        out.at = position;
                    } else {
                        position = j.to as f64;
                    }
                }
            } else if position >= end - 1e-6 {
                position = plan.wrap_to as f64;
            }
            done += n;
        }
    }
    out
}

fn range(from: i32, to: i32) -> Vec<i32> {
    (from..to).collect()
}

fn cat(a: Vec<i32>, b: &[i32]) -> Vec<i32> {
    let mut v = a;
    v.extend_from_slice(b);
    v
}

fn starts_with(v: &[i32], prefix: &[i32]) -> bool {
    v.len() >= prefix.len() && &v[..prefix.len()] == prefix
}

#[test]
fn markers165_transport_follows_fl_sequences() {
    // fl_skip_pause_play.png: Skip at bar 2, "Here" at bar 4, Pause at bar 6 -> bar 1, bars 4-5, stop at bar 6
    {
        let mut song = eight_bars();
        song.add_marker(marker(bar(2), Marker::MARKER_SKIP, ""));
        song.add_marker(marker(bar(4), Marker::NONE, ""));
        song.add_marker(marker(bar(6), Marker::MARKER_PAUSE, ""));
        let p = play(&song, 2000, 0.0, (-1, 0.0, 0));
        assert!(p.paused);
        assert_eq!(p.beats, cat(range(0, 4), &range(12, 20)));
        // Play again from the pause: on to the song's end, then from the start
        let again = play(&song, 1300, bar(6) as f64, (-1, 0.0, 0));
        assert!(starts_with(&again.beats, &cat(cat(range(20, 32), &range(0, 4)), &range(12, 20))));
    }
    // fl_marker_loop_section.png: Marker loop at bar 3, "End" at bar 5 -> 1..4, then 3, 4, 3, 4...
    {
        let mut song = eight_bars();
        song.add_marker(marker(bar(3), Marker::MARKER_LOOP, ""));
        song.add_marker(marker(bar(5), Marker::NONE, ""));
        let p = play(&song, 1200, 0.0, (-1, 0.0, 0)); // 12.8 s = 25 beats
        assert!(starts_with(&p.beats, &cat(range(0, 16), &range(8, 16))));
        assert!(!p.paused && p.beats.len() >= 21 && p.beats[20] == 12);
    }
    // fl_start_loop_play.png: Start at bar 2, Loop at bar 5 -> plays from bar 2 to the end, then from bar 5
    {
        let mut song = eight_bars();
        song.add_marker(marker(bar(2), Marker::START, ""));
        song.add_marker(marker(bar(5), Marker::SONG_LOOP, ""));
        let p = play(&song, 2400, 0.0, (-1, 0.0, 0));
        assert!(starts_with(&p.beats, &cat(cat(range(4, 32), &range(16, 32)), &range(16, 20))));
    }
    // fl_quantized_marker_click.png: Quantize song jumps = Bars, a jump to bar 4 asked mid bar 1 happens at bar 2
    {
        let song = eight_bars();
        let p = play(&song, 400, 0.0, (50, bar(4) as f64, 2)); // block 50 = beat 1.07
        assert!(starts_with(&p.beats, &cat(range(0, 4), &range(12, 16))));
        let now = play(&song, 300, 0.0, (50, bar(4) as f64, 0)); // off: right away
        assert!(starts_with(&now.beats, &cat(range(0, 2), &range(12, 16))));
    }
}

#[test]
fn markers165_skip_jumps_to_the_next_marker_and_pause_stops_on_it() {
    let mut song = eight_bars();
    song.add_marker(marker(bar(2), Marker::MARKER_SKIP, "Skip"));
    song.add_marker(marker(bar(4), Marker::NONE, "Here"));
    song.add_marker(marker(bar(6), Marker::MARKER_PAUSE, "Pause"));
    let plan = make_marker_plan(&song, true);
    assert_eq!(plan.count, 2);
    assert_eq!(plan.jumps[0].at, bar(2));
    assert_eq!(plan.jumps[0].kind, JumpKind::Jump);
    assert_eq!(plan.jumps[0].to, bar(4));
    assert_eq!(plan.jumps[1].at, bar(6));
    assert_eq!(plan.jumps[1].kind, JumpKind::Pause);
    // reached by playing through it, not when starting on it (Play after a pause goes on, as in FL)
    assert_eq!(plan.first_in(bar(2) as f64 - 10.0, bar(2) as f64), Some(&plan.jumps[0]));
    assert_eq!(plan.first_in(bar(2) as f64, bar(2) as f64 + 100.0), None);
    assert_eq!(plan.first_in(bar(6) as f64, bar(7) as f64), None);
    assert_eq!(plan.first_in(bar(5) as f64, bar(7) as f64), Some(&plan.jumps[1]));
    // a skip with no marker after it goes to the song's end (where Song mode wraps)
    let mut last = eight_bars();
    last.add_marker(marker(bar(3), Marker::MARKER_SKIP, ""));
    let last_plan = make_marker_plan(&last, true);
    assert_eq!(last_plan.count, 1);
    assert_eq!(last_plan.jumps[0].to, last.song_length());
}

#[test]
fn markers165_plain_and_recording_markers_do_not_move_playback() {
    let mut song = eight_bars();
    song.add_marker(marker(bar(2), Marker::NONE, "A"));
    song.add_marker(marker(bar(3), Marker::PUNCH_IN, ""));
    song.add_marker(marker(bar(4), Marker::PUNCH_OUT, ""));
    song.add_marker(Marker { tick: bar(5), numerator: 3, denominator: 4, ..Default::default() });
    let plan = make_marker_plan(&song, true);
    assert_eq!(plan.count, 0);
    assert!(plan.start < 0);
    assert_eq!(plan.wrap_to, 0);
}

#[test]
fn markers165_start_and_loop_markers() {
    let mut song = eight_bars();
    song.add_marker(marker(bar(3), Marker::START, "Start"));
    song.add_marker(marker(bar(5), Marker::SONG_LOOP, "Loop"));
    let plan = make_marker_plan(&song, true);
    assert_eq!(plan.start, bar(3));
    assert_eq!(plan.wrap_to, bar(5));
    assert_eq!(plan.count, 0);
    // without a Loop marker the song starts over at the Start marker
    let mut start_only = eight_bars();
    start_only.add_marker(marker(bar(3), Marker::START, ""));
    assert_eq!(make_marker_plan(&start_only, true).wrap_to, bar(3));
}

#[test]
fn markers165_quantize_song_jumps() {
    let mut song = eight_bars();
    // off: right away
    assert_eq!(markers::quantized_jump_tick(&song, 100.0, 0), 100);
    // beats: the next beat
    assert_eq!(markers::quantized_jump_tick(&song, 100.0, 1), PPQ as i64);
    assert_eq!(markers::quantized_jump_tick(&song, PPQ as f64, 1), 2 * PPQ as i64);
    // bars: the next bar line; 2 / 4 / 8 bars: the next one of bars 1, 3, 5... / 1, 5, 9... / 1, 9...
    assert_eq!(markers::quantized_jump_tick(&song, 100.0, 2), bar(2));
    assert_eq!(markers::quantized_jump_tick(&song, bar(2) as f64 + 5.0, 3), bar(3));
    assert_eq!(markers::quantized_jump_tick(&song, bar(2) as f64 + 5.0, 4), bar(5));
    assert_eq!(markers::quantized_jump_tick(&song, bar(2) as f64 + 5.0, 5), bar(9));
    // bars follow the time signature changes: 3/4 from bar 2
    song.add_marker(Marker { tick: bar(2), numerator: 3, denominator: 4, ..Default::default() });
    assert_eq!(markers::quantized_jump_tick(&song, bar(2) as f64 + 5.0, 2), bar(2) + 3 * PPQ as i64);
}

#[test]
fn markers165_set_action() {
    let song = eight_bars();
    let mut m = marker(bar(2), Marker::NONE, "A");
    markers::set_action(&song, &mut m, Marker::TIME_SIGNATURE);
    assert!(m.is_signature() && m.numerator == 4 && m.denominator == 4 && m.action == 0);
    markers::set_action(&song, &mut m, Marker::MARKER_SKIP);
    assert!(!m.is_signature() && m.action == Marker::MARKER_SKIP);
    assert_eq!(markers::action_name(Marker::MARKER_LOOP), "Marker loop");
}

#[test]
fn markers165_marker_loop_repeats_the_section_up_to_the_next_marker() {
    let mut song = eight_bars();
    song.add_marker(marker(bar(3), Marker::MARKER_LOOP, "ML"));
    song.add_marker(marker(bar(5), Marker::NONE, "End"));
    let mut plan = make_marker_plan(&song, true);
    assert_eq!(plan.count, 1);
    assert_eq!((plan.jumps[0].at, plan.jumps[0].to), (bar(5), bar(3)));
    // reaching the marker itself does nothing
    assert_eq!(plan.first_in(bar(2) as f64, bar(3) as f64 + 10.0), None);

    let mut open = eight_bars();
    open.add_marker(marker(bar(3), Marker::MARKER_LOOP, ""));
    plan = make_marker_plan(&open, true);
    assert_eq!(plan.count, 1);
    assert_eq!((plan.jumps[0].at, plan.jumps[0].to), (open.song_length(), bar(3)));

    // a loop and a skip on the same tick: the loop (end of the earlier section) wins
    let mut both = eight_bars();
    both.add_marker(marker(bar(3), Marker::MARKER_LOOP, ""));
    both.add_marker(marker(bar(5), Marker::MARKER_SKIP, ""));
    both.add_marker(marker(bar(7), Marker::NONE, ""));
    plan = make_marker_plan(&both, true);
    assert_eq!(plan.count, 2);
    assert_eq!(plan.first_in(bar(5) as f64 - 1.0, bar(5) as f64), Some(&plan.jumps[0]));
    assert_eq!(plan.jumps[0].to, bar(3));
}

#[test]
fn markers165_time_marker_menu_commands() {
    let mut song = eight_bars();
    // "Add jump to next bar" at 6:05 (FL): a Marker skip there and a plain marker one bar later
    let at = bar(6) + PPQ as i64;
    markers::add_jump_to_next_bar(&mut song, at);
    assert_eq!(song.markers_ref().len(), 2);
    assert_eq!(song.markers_ref()[0].tick, at);
    assert_eq!(song.markers_ref()[0].action, Marker::MARKER_SKIP);
    assert_eq!(song.markers_ref()[1].tick, at + 4 * PPQ as i64);
    assert_eq!(song.markers_ref()[1].action, 0);
    let plan = make_marker_plan(&song, true);
    assert_eq!(plan.count, 1);
    assert_eq!((plan.jumps[0].at, plan.jumps[0].to), (at, at + 4 * PPQ as i64));

    // "Add one every 2 bars" over the whole song: bars 1, 3, 5, 7 (named by their number)
    let mut every = eight_bars();
    markers::add_every(&mut every, 2);
    assert_eq!(every.markers_ref().len(), 4);
    assert_eq!(every.markers_ref()[1].tick, bar(3));
    assert_eq!(every.markers_ref()[1].name, "3");
    markers::add_every(&mut every, 2); // no duplicates
    assert_eq!(every.markers_ref().len(), 4);

    // "Change to marker loop": the time selection loops
    let mut sel = eight_bars();
    sel.loop_start = bar(2);
    sel.loop_end = bar(4);
    markers::change_to_marker_loop(&mut sel);
    assert!(!sel.has_loop() && sel.markers_ref().len() == 2);
    assert_eq!(sel.markers_ref()[0].action, Marker::MARKER_LOOP);
    let plan = make_marker_plan(&sel, true);
    assert_eq!(plan.count, 1);
    assert_eq!((plan.jumps[0].at, plan.jumps[0].to), (bar(4), bar(2)));
}

// --- Markers190svTests.inc: REAPER-style command markers and =START / =END --------------------------------
// Translated: parse_commands and playback. Skipped: export_range (exportopts is not ported).

fn song_with(list: &[Marker]) -> Song {
    let mut s = eight_bars();
    for m in list {
        s.add_marker(m.clone());
    }
    s
}

#[test]
fn markers190sv_parse_commands() {
    use lynx_core::song::markerplan::markers::CommandKind;
    let s = song_with(&[marker(bar(3), Marker::NONE, "Chorus")]);
    assert!(markers::command_markers_on() && markers::range_markers_on()); // (on by default)
    assert_eq!(markers::parse_command(&s, "!stop").kind, CommandKind::Stop);
    assert_eq!(markers::parse_command(&s, "  !STOP ").kind, CommandKind::Stop); // (case and spaces)
    assert_eq!(markers::parse_command(&s, "!1016").kind, CommandKind::Stop); // REAPER's Transport: Stop
    assert_eq!(markers::parse_command(&s, "!pause").kind, CommandKind::Pause);
    assert_eq!(markers::parse_command(&s, "!1008").kind, CommandKind::Pause);
    assert_eq!(markers::parse_command(&s, "!metronome").kind, CommandKind::Metronome);
    assert_eq!(markers::parse_command(&s, "!metronome").value, 2);
    assert_eq!(markers::parse_command(&s, "!metronome on").value, 1);
    assert_eq!(markers::parse_command(&s, "!metronome off").value, 0);
    assert_eq!(markers::parse_command(&s, "!40364").kind, CommandKind::Metronome);
    let goto_bar = markers::parse_command(&s, "!goto 5");
    assert_eq!((goto_bar.kind, goto_bar.to), (CommandKind::Jump, bar(5)));
    let goto_marker = markers::parse_command(&s, "!jump chorus");
    assert_eq!((goto_marker.kind, goto_marker.to), (CommandKind::Jump, bar(3)));
    // not commands: no '!', an unknown word, a marker that is not there, a bar 0, FL's names
    for name in ["stop", "Marker", "!", "!dance", "!goto Bridge", "!goto 0", "!goto", "Start recording"] {
        assert_eq!(markers::parse_command(&s, name).kind, CommandKind::None, "{name}");
    }
    // the switch
    markers::set_command_markers_on(false);
    assert_eq!(markers::parse_command(&s, "!stop").kind, CommandKind::None);
    markers::set_command_markers_on(true);
    // the hint's text
    let mut arg = String::new();
    assert_eq!(markers::command_text(&s, "!goto 5", &mut arg), "Go to bar {0}");
    assert_eq!(arg, "5");
    assert_eq!(markers::command_text(&s, "!stop", &mut arg), "Stop");
    assert!(arg.is_empty());
    assert!(markers::command_text(&s, "Chorus", &mut arg).is_empty());
}

#[test]
fn markers190sv_playback() {
    use lynx_core::song::markerplan::markers::CommandKind;
    // !pause at bar 3: playback stops there, as FL's Marker pause
    {
        let r = play(&song_with(&[marker(bar(3), Marker::NONE, "!pause")]), 400, 0.0, (-1, 0.0, 0));
        assert!(r.paused && r.at == bar(3) as f64 && r.beats == range(0, 8));
    }
    // !stop at bar 3: stops there too (the UI then goes back as Stop does: Transport::markerStops)
    {
        let s = song_with(&[marker(bar(3), Marker::NONE, "!stop")]);
        let plan = make_marker_plan(&s, true);
        assert_eq!(plan.count, 1);
        assert_eq!((plan.jumps[0].kind, plan.jumps[0].at), (JumpKind::Stop, bar(3)));
        let r = play(&s, 400, 0.0, (-1, 0.0, 0));
        assert!(r.paused && r.beats == range(0, 8));
    }
    // !goto 7 at bar 3: bars 1-2, then 7-8
    {
        let r = play(&song_with(&[marker(bar(3), Marker::NONE, "!goto 7")]), 1000, 0.0, (-1, 0.0, 0));
        assert!(starts_with(&r.beats, &cat(range(0, 8), &range(24, 32))));
    }
    // !goto Outro (a marker's name) at bar 2
    {
        let s = song_with(&[marker(bar(2), Marker::NONE, "!goto outro"), marker(bar(6), Marker::NONE, "Outro")]);
        let r = play(&s, 1000, 0.0, (-1, 0.0, 0));
        assert!(starts_with(&r.beats, &cat(range(0, 4), &range(20, 32))));
    }
    // !metronome: a switch in the table at the marker, no jump (to = 0 off, 1 on, 2 the other way)
    {
        let s = song_with(&[marker(bar(2), Marker::NONE, "!metronome off"), marker(bar(4), Marker::NONE, "!metronome")]);
        let plan = make_marker_plan(&s, true);
        assert_eq!(plan.count, 2);
        assert_eq!((plan.jumps[0].kind, plan.jumps[0].to), (JumpKind::Metronome, 0));
        assert_eq!(plan.jumps[1].to, 2);
        let step = marker_step(&plan, bar(2) as f64 - 10.0, 512, 0.1, -1.0);
        assert_eq!(step.jump, Some(plan.jumps[0]));
        assert_eq!(step.samples, 100);
    }
    // off: nothing in the table; FL's own actions are as before
    markers::set_command_markers_on(false);
    assert_eq!(make_marker_plan(&song_with(&[marker(bar(3), Marker::NONE, "!stop")]), true).count, 0);
    markers::set_command_markers_on(true);
    // a marker with an FL action keeps it, whatever its name
    {
        let s = song_with(&[marker(bar(3), Marker::MARKER_SKIP, "!stop"), marker(bar(5), Marker::NONE, "End")]);
        let plan = make_marker_plan(&s, true);
        assert_eq!(plan.count, 1);
        assert_eq!((plan.jumps[0].kind, plan.jumps[0].to), (JumpKind::Jump, bar(5)));
    }
    let _ = CommandKind::None;
}
