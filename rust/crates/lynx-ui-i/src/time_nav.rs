//! Pure time-navigation decisions of `src/ui/PlaylistComponent.cpp` (the ruler's marker actions and
//! the time selection). The host applies them to the transport and the view; no JUCE here.
//! C++-derived tests: `markerAddTick` / `placeLoopMarker` / `selectTimeAroundSelection` /
//! `moveTimeSelection` (round 190ti and the FL functions in their comments).

use lynx_core::song::playlistops::splitat;
use lynx_core::song::{Marker, Song};

/// The bar line nearest `left`: the bar's start, or its end when `left` is past its middle.
pub fn bar_near(song: &Song, left: i64) -> i64 {
    let bar = song.bar_at(left.max(0));
    if left - bar.tick > bar.length / 2 {
        bar.tick + bar.length
    } else {
        bar.tick
    }
}

/// Where "Add one..." / "Add key marker" put a marker (FL FUN_01229d20): the song position when it
/// is in view, else the bar line nearest the view's left edge; the time selection's start wins
/// over both.
pub fn marker_add_tick(
    song: &Song,
    song_position: i64,
    scroll_ticks: f64,
    grid_width: i32,
    pixels_per_tick: f64,
) -> i64 {
    let left = scroll_ticks.max(0.0) as i64;
    let right = (scroll_ticks + grid_width as f64 / pixels_per_tick) as i64;
    let mut tick = song_position;
    if tick < left || tick > right {
        tick = bar_near(song, left);
    }
    if song.has_loop() {
        tick = song.loop_start;
    }
    tick
}

/// Where "Place loop" puts the loop (FL FUN_0122bb80): the bar line nearest the view's left edge,
/// or the time selection's start.
pub fn loop_place_tick(song: &Song, scroll_ticks: f64) -> i64 {
    let left = scroll_ticks.max(0.0) as i64;
    let mut tick = bar_near(song, left);
    if song.has_loop() {
        tick = song.loop_start;
    }
    tick
}

/// "Select time around selection" (FL FUN_00eb1b90 -> FUN_00e4ea50): the time selection spans the
/// selected clips, or the view when none is selected; the same span again clears it. Returns the
/// new `(loop_start, loop_end)` (`(0, 0)` when cleared).
pub fn time_around_selection(
    song: &Song,
    selection: &[i32],
    scroll_ticks: f64,
    grid_width: i32,
    pixels_per_tick: f64,
) -> (i64, i64) {
    let mut from = -1i64;
    let mut to = -1i64;
    for &i in selection {
        if i >= 0 && (i as usize) < song.playlist.len() {
            let c = &song.playlist[i as usize];
            from = if from < 0 { c.start } else { from.min(c.start) };
            to = to.max(c.end());
        }
    }
    if from < 0 {
        let left = scroll_ticks.max(0.0);
        from = left.round() as i64;
        to = (left + grid_width as f64 / pixels_per_tick).round() as i64;
    }
    let same = song.has_loop() && song.loop_start == from && song.loop_end == to;
    if same {
        (0, 0)
    } else {
        (from, to)
    }
}

/// The time selection moved by its own length (FL FUN_00e43ea0, the action's Tag ±1), not before
/// the song's start. The host then goes to song mode, jumps to `from` and scrolls it into view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeMove {
    pub from: i64,
    pub to: i64,
}

pub fn move_time_selection(song: &Song, direction: i32) -> Option<TimeMove> {
    if !song.has_loop() {
        return None;
    }
    let length = song.loop_end - song.loop_start;
    let from = song.loop_start + direction as i64 * length;
    if from < 0 {
        return None;
    }
    Some(TimeMove { from, to: from + length })
}

/// The text of a marker's tag on the ruler (`PlaylistComponent::markerLabel`): a time signature
/// shows `n/d`, an action marker its symbol (the key marker FL's note), a plain one its name.
pub fn marker_label(m: &Marker) -> String {
    use lynx_core::song::markerplan::markers;
    let mut label = m.name.clone();
    if m.is_signature() {
        let fraction = format!("{}/{}", m.numerator, m.denominator);
        if label != fraction {
            label = if label.is_empty() { fraction } else { format!("{fraction} {label}") };
        }
    }
    // FL's marker actions: a symbol before the name (unnamed: the action's name)
    if !m.is_signature() && m.action != 0 && m.action != Marker::PUNCH_IN && m.action != Marker::PUNCH_OUT {
        if label.is_empty() {
            label = markers::action_name(m.action).to_string();
        }
        let tag = if m.action == Marker::KEY_SCALE { "\u{266a}" } else { markers::action_tag(m.action) };
        label = format!("{tag} {label}");
    }
    if label.is_empty() {
        label = "*".to_string();
    }
    label
}

/// The marker tag under `(x, y)` on the ruler, -1 for none (`PlaylistComponent::markerTagAt`). The
/// tags hang at the bottom of the ruler and the later tag is drawn on top. `text_width` is the
/// caption font's width, `tick_to_x` the view.
pub fn marker_tag_at(
    x: i32,
    y: i32,
    ruler_top: i32,
    timeline_height: i32,
    header_height: i32,
    list: &[Marker],
    tick_to_x: impl Fn(f64) -> f64,
    text_width: impl Fn(&str) -> f64,
) -> i32 {
    // (round 190ri: 3 px above the 11 px tag count too, the right-click on a tag's top edge gave the ruler menu)
    if y < ruler_top + timeline_height - 14 || y >= header_height {
        return -1;
    }
    for i in (0..list.len()).rev() {
        let mx = tick_to_x(list[i].tick as f64);
        let width = text_width(&marker_label(&list[i])) + 8.0;
        if x as f64 >= mx - 2.0 && x as f64 <= mx + width {
            return i as i32;
        }
    }
    -1
}

/// "Split at playhead" (`PlaylistComponent::splitAtPlayhead`): the clips crossing `tick` (the
/// selected ones, else every clip), cut there. Returns the number of clips cut and the pieces
/// (each target and the piece after it). The host sets the pieces as the selection and sorts.
pub fn split_at_playhead(song: &mut Song, selection: &[i32], tick: i64) -> (i32, Vec<i32>) {
    let targets = splitat::clips_at(song.playlist.as_slice(), selection, tick);
    if targets.is_empty() {
        return (0, Vec::new());
    }
    let pieces = splitat::split(song.playlist.edit(), &targets, tick);
    (targets.len() as i32, pieces)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Clip;

    fn song() -> Song {
        let mut s = Song::default();
        s.beats_per_bar = 4;
        s.beat_unit = 4;
        s
    }

    /// C++ `markerAddTick` (PlaylistComponent.cpp): in view = the song position; out of view = the
    /// bar line nearest the left edge; the time selection wins.
    #[test]
    fn marker_tick_follows_the_view_and_the_time_selection() {
        let mut s = song();
        let bar = s.bar_ticks();
        let width = 800;
        let ppt = 1.0;
        assert_eq!(marker_add_tick(&s, 100, 0.0, width, ppt), 100);
        // out of view (left edge at bar 2): nearest line to bar 2 is bar 2
        assert_eq!(marker_add_tick(&s, 50 * bar, bar as f64, width, ppt), bar);
        // past the middle of the bar: the next line
        assert_eq!(marker_add_tick(&s, 50 * bar, (2 * bar + bar / 2 + 1) as f64, width, ppt), 3 * bar);
        // exactly half stays on the bar
        assert_eq!(marker_add_tick(&s, 50 * bar, (2 * bar + bar / 2) as f64, width, ppt), 2 * bar);
        // a negative scroll clamps the left edge; the right edge uses the scroll as it is
        assert_eq!(marker_add_tick(&s, 0, -100.0, width, ppt), 0);
        // the time selection's start wins
        s.loop_start = 5 * bar;
        s.loop_end = 6 * bar;
        assert_eq!(marker_add_tick(&s, 2 * bar, 0.0, width, ppt), 5 * bar);
    }

    /// C++ `placeLoopMarker`: the same nearest bar line, the time selection first.
    #[test]
    fn loop_place_uses_the_time_selection_else_the_nearest_bar() {
        let mut s = song();
        let bar = s.bar_ticks();
        assert_eq!(loop_place_tick(&s, 0.0), 0);
        assert_eq!(loop_place_tick(&s, (3 * bar + bar / 2 + 1) as f64), 4 * bar);
        assert_eq!(loop_place_tick(&s, -50.0), 0);
        s.loop_start = 7 * bar;
        s.loop_end = 8 * bar;
        assert_eq!(loop_place_tick(&s, (3 * bar) as f64), 7 * bar);
    }

    /// C++ `selectTimeAroundSelection`: the selected clips, the view when none, and the same span
    /// toggles it off.
    #[test]
    fn time_around_selection_spans_clips_or_the_view_and_toggles() {
        let mut s = song();
        s.playlist = vec![Clip { start: 100, length: 50, ..Default::default() }, Clip { start: 300, length: 20, ..Default::default() }].into();
        assert_eq!(time_around_selection(&s, &[0, 1], 0.0, 800, 1.0), (100, 320));
        assert_eq!(time_around_selection(&s, &[1, 9, -1], 0.0, 800, 1.0), (300, 320));
        // none selected: the view, rounded
        assert_eq!(time_around_selection(&s, &[], 10.4, 800, 1.0), (10, 810));
        // the same span again clears it
        s.loop_start = 100;
        s.loop_end = 320;
        assert_eq!(time_around_selection(&s, &[0, 1], 0.0, 800, 1.0), (0, 0));
    }

    /// C++ `moveTimeSelection`: by its own length, not before 0, nothing without a time selection.
    #[test]
    fn time_selection_moves_by_its_length_and_stops_at_zero() {
        let mut s = song();
        assert_eq!(move_time_selection(&s, 1), None);
        s.loop_start = 100;
        s.loop_end = 300;
        assert_eq!(move_time_selection(&s, 1), Some(TimeMove { from: 300, to: 500 }));
        s.loop_start = 300;
        s.loop_end = 500;
        assert_eq!(move_time_selection(&s, -1), Some(TimeMove { from: 100, to: 300 }));
        assert_eq!(move_time_selection(&s, -2), None);
    }

    /// C++ `markerLabel` (PlaylistComponent.cpp): the signature fraction, the action symbols,
    /// the key marker's note, `*` for a plain unnamed marker.
    #[test]
    fn marker_labels_follow_fl() {
        let sig = Marker { numerator: 3, denominator: 4, name: "Waltz".into(), ..Default::default() };
        assert_eq!(marker_label(&sig), "3/4 Waltz");
        assert_eq!(marker_label(&Marker { name: "3/4".into(), ..sig.clone() }), "3/4");
        assert_eq!(marker_label(&Marker { name: String::new(), ..sig }), "3/4");
        // an action marker: its symbol before the name, or the action's name
        assert_eq!(marker_label(&Marker { action: Marker::MARKER_LOOP, ..Default::default() }), "\u{21b6} Marker loop");
        assert_eq!(marker_label(&Marker { action: Marker::MARKER_LOOP, name: "Intro".into(), ..Default::default() }), "\u{21b6} Intro");
        // the key marker shows FL's note, not the tag's sharp
        assert_eq!(marker_label(&Marker { action: Marker::KEY_SCALE, name: "C Other Dorian".into(), ..Default::default() }), "\u{266a} C Other Dorian");
        // recording markers and plain ones keep their name
        assert_eq!(marker_label(&Marker { action: Marker::PUNCH_IN, name: "In".into(), ..Default::default() }), "In");
        assert_eq!(marker_label(&Marker::default()), "*");
    }

    /// C++ `markerTagAt`: the ruler band, the later tag on top, 2 px before and the text plus 8 px.
    #[test]
    fn marker_tags_hit_the_ruler_band() {
        let list = vec![
            Marker { tick: 0, ..Default::default() },
            Marker { tick: 100, ..Default::default() },
        ];
        let tick_to_x = |t: f64| t;
        let width = |s: &str| s.len() as f64 * 10.0; // "*" = 10
        // the band: [ruler_top + timeline_height - 14, header_height)
        assert_eq!(marker_tag_at(10, 5, 30, 24, 54, &list, tick_to_x, width), -1);
        assert_eq!(marker_tag_at(10, 40, 30, 24, 54, &list, tick_to_x, width), 0);
        assert_eq!(marker_tag_at(10, 54, 30, 24, 54, &list, tick_to_x, width), -1);
        // the second tag starts at 100: its range is [98, 118]
        assert_eq!(marker_tag_at(98, 40, 30, 24, 54, &list, tick_to_x, width), 1);
        assert_eq!(marker_tag_at(118, 40, 30, 24, 54, &list, tick_to_x, width), 1);
        assert_eq!(marker_tag_at(119, 40, 30, 24, 54, &list, tick_to_x, width), -1);
        // overlapping: the later tag wins
        let both = vec![Marker::default(), Marker::default()];
        assert_eq!(marker_tag_at(5, 40, 30, 24, 54, &both, tick_to_x, width), 1);
    }

    /// C++ `splitAtPlayhead`: the selected clips crossing the tick, else all crossing ones.
    #[test]
    fn split_at_playhead_cuts_crossing_clips() {
        let mut s = song();
        s.playlist = vec![
            Clip { start: 0, length: 100, ..Default::default() },
            Clip { start: 50, length: 100, ..Default::default() },
        ]
        .into();
        // only the selected crossing clip
        let (n, pieces) = split_at_playhead(&mut s, &[0], 50);
        assert_eq!((n, pieces), (1, vec![0, 2]));
        assert_eq!((s.playlist[0].length, s.playlist[2].start, s.playlist[2].length), (50, 50, 50));
        // a selection that crosses nothing: every crossing clip
        let (n, pieces) = split_at_playhead(&mut s, &[1], 25);
        assert_eq!((n, pieces), (1, vec![0, 3]));
        // no selection: both crossing clips
        let (n, pieces) = split_at_playhead(&mut s, &[], 75);
        assert_eq!(n, 2);
        assert_eq!(pieces.len(), 4);
        // at an edge (or past the end): nothing
        assert_eq!(split_at_playhead(&mut s, &[], 0), (0, Vec::new()));
        assert_eq!(split_at_playhead(&mut s, &[], 10_000), (0, Vec::new()));
    }
}
