//! The ADR panel's model actions. Port of the non-drawing logic of `src/ui/AdrWindow.cpp`:
//! the cue list's add / set edge / delete / import merge, the takes' use / delete / collect, and
//! the comp strip's time ↔ x mapping. The widgets, record cycle (engine transport) and alignment
//! thread stay in the host.

use lynx_core::adr::{self, AdrCue, AdrTake, Status};
use lynx_core::song::meter::PPQ;
use lynx_core::song::video::{videotrack, VideoSettings};
use lynx_core::song::Song;

// A new cue at `at` (2 s long), snapped; selects it.
pub fn add_cue<F: Fn(f64) -> f64>(cues: &mut Vec<AdrCue>, current: &mut i32, at: f64, snap: F) {
    let id = adr::next_id(cues);
    let start = snap(at);
    cues.push(AdrCue { id: id.clone(), r#in: start, out: start + 2.0, ..Default::default() });
    adr::sort_by_time(cues);
    *current = cues.iter().position(|c| c.id == id).map(|i| i as i32).unwrap_or(0);
}

// The selected cue's in (or out) point at `t`.
pub fn set_edge(cue: &mut AdrCue, is_in: bool, t: f64) {
    if is_in {
        cue.r#in = t;
        if cue.out <= cue.r#in {
            cue.out = cue.r#in + 2.0;
        }
    } else if t > cue.r#in {
        cue.out = t;
    }
}

pub fn delete_cue(cues: &mut Vec<AdrCue>, current: &mut i32) {
    if *current >= 0 && (*current as usize) < cues.len() {
        cues.remove(*current as usize);
    }
    *current = (*current).clamp(0, (cues.len() as i32 - 1).max(0));
}

// Adds imported cues, renaming an id that already exists; sorts. Returns how many were added.
pub fn merge_import(cues: &mut Vec<AdrCue>, imported: Vec<AdrCue>) -> i32 {
    let mut n = 0;
    for mut c in imported {
        if cues.iter().any(|o| o.id == c.id) {
            c.id = adr::next_id(cues);
        }
        cues.push(c);
        n += 1;
    }
    adr::sort_by_time(cues);
    n
}

// The selected take plays the cue (the others are muted); returns (clip uid, muted) for the
// Playlist, the comp's clips included.
pub fn use_take(cue: &mut AdrCue, number: i32) -> Vec<(u64, bool)> {
    if number <= 0 {
        return Vec::new();
    }
    cue.selected = number;
    cue.comp.clear();
    let mut mutes: Vec<(u64, bool)> = cue.takes.iter().map(|t| (t.clip, t.number != number)).collect();
    mutes.extend(cue.comp_clips.iter().map(|&uid| (uid, true)));
    mutes
}

// Removes the take and its comp parts; returns its clip uid. The selected take falls back to the
// last one.
pub fn delete_take(cue: &mut AdrCue, number: i32) -> Option<u64> {
    let i = cue.takes.iter().position(|t| t.number == number)?;
    let clip = cue.takes.remove(i).clip;
    cue.comp.retain(|p| p.take != number);
    if cue.selected == number {
        cue.selected = cue.takes.last().map(|t| t.number).unwrap_or(0);
    }
    Some(clip)
}

// A new take of the cue (named, selected, the comp cleared); returns its number and the mutes of
// the older takes.
pub fn add_take(cue: &mut AdrCue, name: String, clip: u64, aligned: bool) -> (i32, Vec<(u64, bool)>) {
    let mutes: Vec<(u64, bool)> = cue.takes.iter().map(|t| (t.clip, true)).collect();
    let number = adr::next_take_number(cue);
    cue.takes.push(AdrTake { number, name, clip, aligned, ..Default::default() });
    cue.selected = number;
    cue.comp.clear();
    (number, mutes)
}

// The fresh recorded clips become takes (named); returns how many. The cue turns Recorded.
pub fn collect_takes(cue: &mut AdrCue, fresh: &[u64]) -> i32 {
    if fresh.is_empty() {
        return 0;
    }
    let mut n = 0;
    for &uid in fresh {
        let number = adr::next_take_number(cue);
        let name = adr::take_name(cue, number);
        cue.takes.push(AdrTake { number, name, clip: uid, ..Default::default() });
        cue.selected = number;
        n += 1;
    }
    cue.comp.clear();
    if cue.status == Status::Todo {
        cue.status = Status::Recorded;
    }
    n
}

// The mutes of the takes before fresh recorded clips are collected.
pub fn mutes_before_collect(cue: &AdrCue) -> Vec<(u64, bool)> {
    cue.takes.iter().map(|t| (t.clip, true)).collect()
}

// The comp strip's x of a cue time (labelWidth 54).
pub fn comp_x_of(cue: &AdrCue, width: i32, t: f64) -> i32 {
    const LABEL_WIDTH: i32 = 54;
    let span = cue.out - cue.r#in;
    if span <= 0.0 {
        return LABEL_WIDTH;
    }
    LABEL_WIDTH + ((t - cue.r#in) / span * (width - LABEL_WIDTH) as f64).round() as i32
}

// The comp strip's cue time at x, clamped to the cue.
pub fn comp_seconds_at(cue: &AdrCue, width: i32, x: i32) -> f64 {
    const LABEL_WIDTH: i32 = 54;
    let usable = (width - LABEL_WIDTH).max(1);
    (cue.r#in + (x - LABEL_WIDTH) as f64 / usable as f64 * (cue.out - cue.r#in)).clamp(cue.r#in, cue.out)
}

// One take's lane height in the comp strip (at least 12 px, as the C++).
pub fn comp_lane_height(height: i32, takes: usize) -> i32 {
    (height / takes.max(1) as i32).max(12)
}

// A finished drag on a take's lane: the range it chose, when wider than 0.01 s.
pub fn comp_drag_range(from: f64, to: f64) -> Option<(f64, f64)> {
    if (to - from).abs() > 0.01 {
        Some((from.min(to), from.max(to)))
    } else {
        None
    }
}

// A take's row label: its number, "(o)" when circled.
pub fn take_label(number: i32, circled: bool) -> String {
    if circled {
        format!("T{number} (o)")
    } else {
        format!("T{number}")
    }
}

// A song time as the project's timecode text (AdrWindow's `tc`).
pub fn timecode_text(settings: &VideoSettings, seconds: f64) -> String {
    lynx_core::videotime::format_seconds(videotrack::timecode_of(settings, seconds), &settings.rate)
}

// The song time a typed timecode means (AdrWindow's `parseTc`: the start timecode is removed).
pub fn parse_timecode_text(settings: &VideoSettings, text: &str) -> Option<f64> {
    lynx_core::videotime::parse_seconds(text, &settings.rate).map(|t| videotrack::song_of(settings, t))
}

// One copy the comp puts on the Playlist: a take's clip cut to a comp span.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CompInsert {
    pub take: i32,
    pub source_uid: u64,
    pub track: i32,
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub fade_in: i64,
    pub fade_out: i64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CompPlan {
    pub span_count: usize,
    pub track: i32,
    pub muted_takes: Vec<u64>,
    pub inserts: Vec<CompInsert>,
}

// What AdrWindow::applyComp makes: the takes muted, and each span's copy of its take's clip cut
// to the span, all on the first take's track (fades: 8 ms, at most a quarter of the part).
pub fn comp_insert_plan(cue: &AdrCue, song: &Song) -> CompPlan {
    let spans = adr::comp_spans(cue);
    let fade = (0.008 * song.bpm.max(1.0) / 60.0 * PPQ as f64).round() as i64;
    let ticks_at = |seconds: f64| videotrack::ticks_for_seconds(song, seconds.max(0.0)).round() as i64;
    let mut plan = CompPlan { span_count: spans.len(), track: -1, ..Default::default() };
    for take in &cue.takes {
        let Some(clip) = song.playlist.iter().find(|c| c.uid == take.clip) else {
            continue;
        };
        plan.muted_takes.push(take.clip);
        if plan.track < 0 {
            plan.track = clip.track;
        }
        for span in spans.iter().filter(|s| s.take == take.number) {
            let a = clip.start.max(ticks_at(span.from));
            let b = clip.end().min(ticks_at(span.to));
            if b <= a {
                continue;
            }
            let length = b - a;
            let f = fade.min(length / 4);
            plan.inserts.push(CompInsert {
                take: take.number,
                source_uid: take.clip,
                track: clip.track,
                start: a,
                length,
                offset: clip.offset + (a - clip.start),
                fade_in: f,
                fade_out: f,
            });
        }
    }
    for insert in &mut plan.inserts {
        insert.track = plan.track;
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::adr::{AdrCompPart, AdrCue, AdrTake, Status};
    use lynx_core::song::clip::Clip;

    fn cue(id: &str, in_: f64, out: f64) -> AdrCue {
        AdrCue { id: id.to_string(), r#in: in_, out, ..Default::default() }
    }

    #[test]
    fn cue_list_actions() {
        let mut cues = Vec::new();
        let mut current = -1;
        add_cue(&mut cues, &mut current, 5.0, |t| t.round());
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].id, "1");
        assert_eq!((cues[0].r#in, cues[0].out), (5.0, 7.0));
        assert_eq!(current, 0);

        // sorted by in; a new cue goes before
        add_cue(&mut cues, &mut current, 1.0, |t| t);
        assert_eq!(cues[0].r#in, 1.0);
        assert_eq!(cues[current as usize].r#in, 1.0);

        set_edge(&mut cues[0], true, 9.0);
        assert_eq!((cues[0].r#in, cues[0].out), (9.0, 11.0)); // out follows a later in
        set_edge(&mut cues[0], false, 3.0);
        assert_eq!(cues[0].out, 11.0); // an out before the in is ignored
        set_edge(&mut cues[0], false, 12.5);
        assert_eq!(cues[0].out, 12.5);

        // deleting and clamping the selection
        delete_cue(&mut cues, &mut current);
        assert_eq!(cues.len(), 1);
        assert_eq!(current, 0);
        delete_cue(&mut cues, &mut current);
        assert!(cues.is_empty());
        assert_eq!(current, 0);
    }

    #[test]
    fn importing_merges_duplicate_ids() {
        let mut cues = vec![cue("1", 0.0, 1.0)];
        let imported = vec![cue("1", 2.0, 3.0), cue("A7", 4.0, 5.0)];
        assert_eq!(merge_import(&mut cues, imported), 2);
        assert_eq!(cues.len(), 3);
        assert_eq!(cues.iter().filter(|c| c.id.starts_with('1')).count(), 1);
        assert_eq!(cues.iter().filter(|c| c.id == "2").count(), 1);
        assert_eq!(cues[0].r#in, 0.0); // sorted
        assert_eq!(cues.last().unwrap().id, "A7");
    }

    #[test]
    fn takes_use_delete_and_collect() {
        let mut c = cue("SC1", 0.0, 4.0);
        c.takes = vec![
            AdrTake { number: 1, clip: 10, ..Default::default() },
            AdrTake { number: 2, clip: 20, ..Default::default() },
        ];
        c.comp_clips = vec![30];
        c.comp = vec![AdrCompPart { from: 0.0, to: 2.0, take: 2 }];

        let mutes = use_take(&mut c, 2);
        assert_eq!(c.selected, 2);
        assert!(c.comp.is_empty());
        assert_eq!(mutes, vec![(10, true), (20, false), (30, true)]);

        // deleting the selected take falls back to the last one
        assert_eq!(delete_take(&mut c, 2), Some(20));
        assert_eq!(c.selected, 1);
        assert!(c.takes.len() == 1);
        assert_eq!(delete_take(&mut c, 99), None);

        // a new take mutes the older ones and is selected
        let (number, mutes) = add_take(&mut c, "SC1_T2".into(), 40, true);
        assert_eq!(number, 2);
        assert_eq!(mutes, vec![(10, true)]);
        assert_eq!(c.selected, 2);
        assert!(c.takes[1].aligned);

        // collecting fresh clips names them and marks the cue Recorded
        let mut d = cue("A", 0.0, 2.0);
        d.takes = vec![AdrTake { number: 1, clip: 1, ..Default::default() }];
        assert_eq!(collect_takes(&mut d, &[7, 8]), 2);
        assert_eq!(d.takes.len(), 3);
        assert_eq!(d.takes[1].name, "A_T2");
        assert_eq!(d.selected, 3);
        assert_eq!(d.status, Status::Recorded);
        assert_eq!(collect_takes(&mut d, &[]), 0);
    }

    #[test]
    fn comp_strip_mapping() {
        let c = cue("", 10.0, 14.0);
        let width = 254; // 200 px of cue
        assert_eq!(comp_x_of(&c, width, 10.0), 54);
        assert_eq!(comp_x_of(&c, width, 14.0), 254);
        assert!((comp_seconds_at(&c, width, 54) - 10.0).abs() < 1e-9);
        assert!((comp_seconds_at(&c, width, 254) - 14.0).abs() < 1e-9);
        assert!((comp_seconds_at(&c, width, 0) - 10.0).abs() < 1e-9); // clamped
        assert!((comp_seconds_at(&c, width, 999) - 14.0).abs() < 1e-9);
    }

    #[test]
    fn comp_strip_lanes_labels_and_drags() {
        // laneHeight = max(12, height / takes)
        assert_eq!(comp_lane_height(100, 3), 33);
        assert_eq!(comp_lane_height(100, 7), 14);
        assert_eq!(comp_lane_height(100, 0), 100);
        assert_eq!(comp_lane_height(13, 1), 13);
        assert_eq!(comp_lane_height(13, 2), 12);
        assert_eq!(comp_lane_height(10, 3), 12); // the 12 px floor
        assert_eq!(comp_lane_height(0, 3), 12);

        // xOf is not clamped (only paint clamps); secondsAt is
        let c = cue("", 2.0, 4.0);
        assert_eq!(comp_x_of(&c, 254, 2.5), 104);
        assert_eq!(comp_x_of(&c, 254, 3.5), 204);
        assert_eq!(comp_x_of(&c, 254, 1.9), 44);
        assert_eq!(comp_x_of(&c, 254, 4.1), 264);
        assert!((comp_seconds_at(&c, 254, 104) - 2.5).abs() < 1e-9);
        assert!((comp_seconds_at(&c, 254, 53) - 2.0).abs() < 1e-9);
        // a degenerate cue does not divide by zero
        let z = cue("", 2.0, 2.0);
        assert_eq!(comp_x_of(&z, 254, 3.0), 54);
        assert_eq!(comp_seconds_at(&z, 254, 100), 2.0);

        // a drag shorter than the C++'s 0.01 s is no range
        assert_eq!(comp_drag_range(3.0, 2.0), Some((2.0, 3.0)));
        assert_eq!(comp_drag_range(2.0, 2.01), None);
        assert_eq!(comp_drag_range(5.0, 5.005), None);
        assert_eq!(comp_drag_range(5.0, 5.02), Some((5.0, 5.02)));

        // "T" + number, "(o)" when circled
        assert_eq!(take_label(3, false), "T3");
        assert_eq!(take_label(3, true), "T3 (o)");
        assert_eq!(take_label(0, false), "T0");
        assert_eq!(take_label(12, true), "T12 (o)");
    }

    #[test]
    fn timecode_texts_round_trip() {
        let settings = VideoSettings::default(); // 25 fps
        assert_eq!(timecode_text(&settings, 0.0), "00:00:00:00");
        assert_eq!(timecode_text(&settings, 1.0), "00:00:01:00");
        assert_eq!(timecode_text(&settings, 0.04), "00:00:00:01");
        assert!((parse_timecode_text(&settings, "00:00:02:00").unwrap() - 2.0).abs() < 1e-9);
        assert!((parse_timecode_text(&settings, "00:00:00:01").unwrap() - 0.04).abs() < 1e-9);
        assert_eq!(parse_timecode_text(&settings, "not a time"), None);
        assert_eq!(parse_timecode_text(&settings, ""), None);
        assert_eq!(parse_timecode_text(&settings, "00:00:00:25"), None); // frames are 0..24
        let mut shifted = settings.clone();
        shifted.start_timecode = 3600.0;
        assert!((parse_timecode_text(&shifted, &timecode_text(&shifted, 5.0)).unwrap() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn comp_insert_plan_slices_takes_onto_the_first_track() {
        let mut c = cue("C1", 2.0, 4.0);
        c.takes = vec![
            AdrTake { number: 1, clip: 10, ..Default::default() },
            AdrTake { number: 2, clip: 20, ..Default::default() },
            AdrTake { number: 3, clip: 99, ..Default::default() }, // no clip on the Playlist
        ];
        c.comp = vec![AdrCompPart { from: 2.0, to: 3.0, take: 1 }, AdrCompPart { from: 3.0, to: 4.0, take: 2 }];
        let mut song = Song::default();
        song.bpm = 120.0;
        let (t2, t3, t4) = (
            videotrack::ticks_for_seconds(&song, 2.0).round() as i64,
            videotrack::ticks_for_seconds(&song, 3.0).round() as i64,
            videotrack::ticks_for_seconds(&song, 4.0).round() as i64,
        );
        song.playlist.push(Clip { uid: 10, track: 3, start: t2, length: t4 - t2, offset: 50, ..Default::default() });
        song.playlist.push(Clip { uid: 20, track: 5, start: t2, length: t4 - t2, offset: 100, ..Default::default() });

        let plan = comp_insert_plan(&c, &song);
        assert_eq!(plan.span_count, 2);
        assert_eq!(plan.track, 3);
        assert_eq!(plan.muted_takes, vec![10, 20]); // the take with no clip is not muted
        assert_eq!(plan.inserts.len(), 2);
        assert_eq!(plan.inserts[0].take, 1);
        assert_eq!(plan.inserts[0].source_uid, 10);
        assert_eq!(plan.inserts[0].track, 3);
        assert_eq!(plan.inserts[0].start, t2);
        assert_eq!(plan.inserts[0].length, t3 - t2);
        assert_eq!(plan.inserts[0].offset, 50);
        assert_eq!(plan.inserts[1].take, 2);
        assert_eq!(plan.inserts[1].track, 3); // the first take's track, not 5
        assert_eq!(plan.inserts[1].start, t3);
        assert_eq!(plan.inserts[1].offset, 100 + t3 - t2);
        // 8 ms at 120 BPM = 15 ticks, at most a quarter of the part
        assert_eq!(plan.inserts[0].fade_in, 15);
        assert_eq!(plan.inserts[0].fade_in, plan.inserts[0].fade_out);

        // a take clip shorter than the span is cut to the clip
        let mut short = cue("C2", 2.0, 4.0);
        short.takes = vec![AdrTake { number: 1, clip: 10, ..Default::default() }];
        short.comp = vec![AdrCompPart { from: 2.0, to: 4.0, take: 1 }];
        let mut song2 = Song::default();
        song2.bpm = 120.0;
        let (a, b) = (
            videotrack::ticks_for_seconds(&song2, 2.5).round() as i64,
            videotrack::ticks_for_seconds(&song2, 3.5).round() as i64,
        );
        song2.playlist.push(Clip { uid: 10, track: 1, start: a, length: b - a, offset: 0, ..Default::default() });
        let plan = comp_insert_plan(&short, &song2);
        assert_eq!(plan.inserts.len(), 1);
        assert_eq!(plan.inserts[0].start, a);
        assert_eq!(plan.inserts[0].length, b - a);

        // no takes: nothing to plan
        let empty = comp_insert_plan(&cue("C3", 0.0, 2.0), &song);
        assert_eq!(empty.track, -1);
        assert!(empty.inserts.is_empty() && empty.muted_takes.is_empty());
    }
}
