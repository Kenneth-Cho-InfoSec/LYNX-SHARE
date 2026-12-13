//! The Playlist's drag state from `src/ui/PlaylistComponent.h` / `.cpp`, as pure state machines: the fade handle and
//! fade tension, warp / stretch marker drags (with the audio sliding under the marker) and the knife line. The
//! `Drag` enum is the component's; only the transitions that change the song are here, the rest (mouse capture,
//! repaint, hints) is the host.

use lynx_core::song::clipops;
use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::noteedit;
use lynx_core::song::WarpPoint;
use crate::warp_markers::{clip_tick_of_beat, seconds_at, MIN_BEAT_GAP, MIN_SECOND_GAP};

/// The Playlist's drag kinds (PlaylistComponent.h).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drag {
    #[default]
    None,
    Move,
    Resize,
    TrimLeft,
    Slip,
    Erase,
    Seek,
    Loop,
    Select,
    FadeIn,
    FadeOut,
    Paint,
    Muting,
    Knife,
    ZoomRange,
    Listen,
    Pan,
    TimeMove,
    TimeShift,
    AutoPoint,
    AutoTension,
    LanePoint,
    LaneTension,
    LaneDraw,
    TrackResize,
    HeaderSelect,
    Preview,
    TrackZoom,
    HeightZoom,
    TimeZoom,
    PerfLaunch,
    ClipGain,
    Swipe,
    WarpMarker,
    StretchGrip,
    TempoMarker,
    Marker,
    HeaderMove,
    RegionLoop,
    HeaderWidth,
    FadeTension,
    PointBand,
    PointsMove,
    Pen,
    Range,
    RangeMove,
}

fn clamped_stretch(clip: &Clip) -> f64 {
    clip.stretch.clamp(0.01, 100.0)
}

/// The tension change of one pixel of vertical drag (ClipOps.h).
pub const FADE_TENSION_PER_PIXEL: f64 = 1.0 / 174.0;

/// The fade length a handle drag wants: from the clip's edge to `tick`, inside the clip.
pub fn fade_drag_length(clip: &Clip, fade_in: bool, tick: i64) -> i64 {
    let length = if fade_in { tick - clip.start } else { clip.end() - tick };
    length.clamp(0, clip.length)
}

/// Sets one side's fade (held so the two fit the clip) and FL's manual bit. Returns whether the clip changed.
pub fn apply_fade(clip: &mut Clip, fade_in: bool, length: i64) -> bool {
    let length = length.min(clip.length - if fade_in { clip.fade_out } else { clip.fade_in }).max(0);
    if (if fade_in { clip.fade_in } else { clip.fade_out }) == length && clipops::manual_fade(clip, if fade_in { 0 } else { 1 }) {
        return false;
    }
    if fade_in {
        clip.fade_in = length;
    } else {
        clip.fade_out = length;
    }
    clipops::set_manual_fade(clip, if fade_in { 0 } else { 1 }, true);
    true
}

/// FL's tension drag: `start` at the press, `dy` pixels up, clamped to -1..1; the stored raw value.
pub fn fade_tension_value(start: f32, start_y: i32, y: i32) -> f32 {
    let v = (start as f64 + (start_y - y) as f64 * FADE_TENSION_PER_PIXEL).clamp(-1.0, 1.0) as f32;
    clipops::fade_tension_from_handle(v as f64)
}

/// A warp marker's new beat while it is dragged to `tick` (snapped to the grid when `snap_on`), between its neighbours.
pub fn warp_drag_beats(
    clip: &Clip,
    markers: &[WarpPoint],
    index: i32,
    tick: f64,
    snap_on: bool,
    snap: impl Fn(f64) -> i64,
) -> f64 {
    if index <= 0 || index as usize >= markers.len() {
        return 0.0;
    }
    let tick = if snap_on { snap(tick + 0.5) as f64 } else { tick };
    let beats = (tick - clip_tick_of_beat(clip, 0.0)) / (PPQ as f64 * clamped_stretch(clip));
    let i = index as usize;
    let lo = markers[i - 1].beats + MIN_BEAT_GAP;
    let hi = if i + 1 < markers.len() { markers[i + 1].beats - MIN_BEAT_GAP } else { 1.0e6 };
    beats.clamp(lo, hi.max(lo))
}

/// The stretch-marker drag that slides the audio under the marker (issue #314): the file second the dragged marker
/// takes, between its neighbours and the file's end.
pub fn warp_slide_seconds(before: &[WarpPoint], index: i32, delta_beats: f64, file_seconds: f64) -> f64 {
    if index <= 0 || index as usize >= before.len() {
        return 0.0;
    }
    let i = index as usize;
    let lo = before[i - 1].seconds + MIN_SECOND_GAP;
    let hi = if i + 1 < before.len() { before[i + 1].seconds - MIN_SECOND_GAP } else { file_seconds };
    seconds_at(before, before[i].beats - delta_beats).clamp(lo, hi.max(lo))
}

/// The knife's line while it is dragged: its end point, Shift slants it, Alt frees it from the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnifeDrag {
    pub to_x: i32,
    pub to_y: i32,
    pub slanted: bool,
    pub snaps: bool,
}

pub fn knife_drag(x: i32, y: i32, shift: bool, alt: bool) -> KnifeDrag {
    KnifeDrag { to_x: x, to_y: y, slanted: shift, snaps: !alt }
}

/// A tick snapped to the grid (the press's half step rounds to the nearest line).
pub fn snap_tick(tick: f64, grid: i64, on: bool) -> i64 {
    if on && grid > 0 {
        ((tick + grid as f64 / 2.0) / grid as f64).floor() as i64 * grid
    } else {
        tick as i64
    }
}

fn minimum_length(grid: i64, snap_on: bool) -> i64 {
    if snap_on { grid.max(10) } else { 10 }
}

/// The grabbed clip's length when its right edge is dragged to `pointer_tick`.
pub fn resize_length(clip: &Clip, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    (snap_tick(pointer_tick, grid, snap_on) - clip.start).max(minimum_length(grid, snap_on))
}

/// Every dragged clip's length when the grabbed one (`grabbed` in `originals`) is resized: the same delta, each at its
/// own minimum.
pub fn resize_lengths(originals: &[Clip], grabbed: usize, pointer_tick: f64, grid: i64, snap_on: bool) -> Vec<i64> {
    let Some(g) = originals.get(grabbed) else { return Vec::new() };
    let minimum = minimum_length(grid, snap_on);
    let delta = resize_length(g, pointer_tick, grid, snap_on) - g.length;
    originals.iter().map(|c| (c.length + delta).max(minimum)).collect()
}

/// The grabbed clip's new start when its left edge is dragged to `pointer_tick` (the content stays put).
pub fn trim_left_start(clip: &Clip, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    let minimum = minimum_length(grid, snap_on);
    let delta = snap_tick(pointer_tick, grid, snap_on) - clip.start;
    let mut probe = clip.clone();
    noteedit::trim_start(&mut probe, clip.start + delta, minimum);
    probe.start
}

/// The content shift of a slip drag.
pub fn slip_delta(down_tick: f64, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    snap_tick(pointer_tick, grid, snap_on) - snap_tick(down_tick, grid, snap_on)
}

/// The time / track delta of a move of the grabbed clip (`grabbed` in `originals`), clamped so the group keeps its shape.
pub fn move_delta(originals: &[Clip], grabbed: usize, wanted_start: i64, wanted_track: i32) -> (i64, i32) {
    let Some(g) = originals.get(grabbed) else { return (0, 0) };
    let mut dt = wanted_start - g.start;
    let mut dtr = wanted_track - g.track;
    for c in originals {
        dt = dt.max(-c.start);
        dtr = dtr.clamp(-c.track, 499 - c.track);
    }
    (dt, dtr)
}

/// The gain drag's dB per pixel (ClipOps.h).
pub const CLIP_GAIN_DB_PER_PIXEL: f64 = 0.05;

/// A clip's gain while its bottom handle is dragged from `start_db` at `start_y` to `y`.
pub fn clip_gain(start_db: f64, start_y: i32, y: i32) -> f32 {
    clipops::clip_gain_from_db(start_db + (start_y - y) as f64 * CLIP_GAIN_DB_PER_PIXEL)
}

/// What the knife's line reads from the Playlist.
pub trait SliceGeometry {
    fn clip_at(&self, x: i32, y: i32) -> Option<usize>;
    fn x_to_tick(&self, x: i32) -> f64;
    fn track_to_y(&self, track: i32) -> i32;
    fn height_of(&self, track: i32) -> i32;
    fn y_to_track(&self, y: i32) -> i32;
    fn snap(&self, tick: f64, on: bool) -> i64;
    fn grid_ticks(&self) -> i64;
}

/// The cuts a knife gesture makes: (clip index, tick). A click cuts the clip under it, a plain drag every clip on the
/// tracks from the press to the pointer at the pointer's x, a slanted (Shift) line every track it crosses at its middle.
pub fn knife_cuts(playlist: &[Clip], g: &dyn SliceGeometry, from: (i32, i32), to: (i32, i32), snap_on: bool, slanted: bool) -> Vec<(usize, i64)> {
    let mut cuts = Vec::new();
    let round = if snap_on { g.grid_ticks() as f64 / 2.0 } else { 0.0 };
    if (from.0 - to.0).abs() + (from.1 - to.1).abs() < 3 {
        if let Some(hit) = g.clip_at(from.0, from.1) {
            let tick = g.snap(g.x_to_tick(from.0) + round, snap_on);
            let c = &playlist[hit];
            if tick > c.start && tick < c.end() {
                cuts.push((hit, tick));
            }
        }
    } else if !slanted {
        let (first, last) = (g.y_to_track(from.1).min(g.y_to_track(to.1)), g.y_to_track(from.1).max(g.y_to_track(to.1)));
        let top = g.track_to_y(first);
        let bottom = g.track_to_y(last) + g.height_of(last);
        let tick = g.snap(g.x_to_tick(to.0) + round, snap_on);
        for (i, c) in playlist.iter().enumerate() {
            let row_y = g.track_to_y(c.track) + g.height_of(c.track) / 2;
            if row_y >= top && row_y < bottom && tick > c.start && tick < c.end() {
                cuts.push((i, tick));
            }
        }
    } else {
        let (top, bottom) = (from.1.min(to.1), from.1.max(to.1));
        for (i, c) in playlist.iter().enumerate() {
            let track_height = g.height_of(c.track);
            let row_y = g.track_to_y(c.track) + track_height / 2;
            if row_y < top - track_height / 2 || row_y > bottom + track_height / 2 {
                continue;
            }
            let y = row_y.clamp(top, bottom);
            let x = if from.1 == to.1 {
                from.0 as f64
            } else {
                from.0 as f64 + (y - from.1) as f64 * (to.0 - from.0) as f64 / (to.1 - from.1) as f64
            };
            let tick = g.snap(g.x_to_tick(x.round() as i32) + round, snap_on);
            if tick > c.start && tick < c.end() {
                cuts.push((i, tick));
            }
        }
    }
    cuts
}

/// Applies the knife's cuts (the left pieces stay, the right ones are appended). Returns how many clips were split.
pub fn apply_knife(song: &mut lynx_core::song::Song, cuts: &[(usize, i64)]) -> usize {
    use lynx_core::song::playlistops::splitat;
    let mut split = 0;
    for &(i, tick) in cuts {
        let pieces = splitat::split(song.playlist.edit(), &[i as i32], tick);
        split += pieces.len() / 2;
    }
    split
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Song;

    fn clip() -> Clip {
        Clip { start: 100, length: 400, ..Default::default() }
    }

    #[test]
    fn fade_lengths_are_held_inside_the_clip() {
        let c = clip();
        assert_eq!(fade_drag_length(&c, true, 250), 150);
        assert_eq!(fade_drag_length(&c, false, 250), 250);
        assert_eq!(fade_drag_length(&c, true, 50), 0);
        assert_eq!(fade_drag_length(&c, false, 900), 0);
        let mut c = clip();
        assert!(apply_fade(&mut c, true, 150));
        assert_eq!(c.fade_in, 150);
        assert!(clipops::manual_fade(&c, 0));
        // the second side keeps the first
        apply_fade(&mut c, false, 400);
        assert_eq!(c.fade_out, 250);
        assert!(!apply_fade(&mut c, true, 150)); // no change
    }

    #[test]
    fn fade_tension_reads_the_drag() {
        let raw = fade_tension_value(0.0, 100, 50);
        assert!((clipops::fade_tension_handle(raw) - 50.0 / 174.0).abs() < 1e-6);
        let held = fade_tension_value(0.5, 100, 0);
        assert!((clipops::fade_tension_handle(held) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn warp_marker_drags() {
        let c = Clip { start: 0, length: 1000, stretch: 1.0, ..Default::default() };
        let m = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 1.0 }, WarpPoint { seconds: 2.0, beats: 2.0 }];
        // to beat 1.5 (tick 1.5 * 96)
        let b = warp_drag_beats(&c, &m, 1, 1.5 * PPQ as f64, false, |t| t as i64);
        assert!((b - 1.5).abs() < 1e-9);
        // clamped by the next marker
        let b = warp_drag_beats(&c, &m, 1, 5.0 * PPQ as f64, false, |t| t as i64);
        assert!((b - (2.0 - MIN_BEAT_GAP)).abs() < 1e-9);
        // snapped
        let b = warp_drag_beats(&c, &m, 1, 1.4 * PPQ as f64, true, |_| PPQ);
        assert!((b - 1.0).abs() < 1e-9);
        // the start marker never moves
        assert_eq!(warp_drag_beats(&c, &m, 0, 500.0, false, |t| t as i64), 0.0);
        // sliding: half a beat earlier / later than it plays now
        let s = warp_slide_seconds(&m, 1, 0.5, 2.0);
        assert!((s - 0.5).abs() < 1e-9);
        let s = warp_slide_seconds(&m, 1, -0.5, 2.0);
        assert!((s - 1.5).abs() < 1e-9);
        let s = warp_slide_seconds(&m, 1, 100.0, 2.0);
        assert!((s - MIN_SECOND_GAP).abs() < 1e-9);
    }

    #[test]
    fn the_knife_line() {
        assert_eq!(knife_drag(10, 20, false, false), KnifeDrag { to_x: 10, to_y: 20, slanted: false, snaps: true });
        assert_eq!(knife_drag(10, 20, true, true), KnifeDrag { to_x: 10, to_y: 20, slanted: true, snaps: false });
    }

    #[test]
    fn knife_cuts_and_clip_gain() {
        struct Fake;
        impl SliceGeometry for Fake {
            fn clip_at(&self, x: i32, y: i32) -> Option<usize> {
                playlist().iter().position(|c| {
                    let (track, start, length) = (c.track, c.start, c.length);
                    y >= 40 + track * 40 && y < 40 + track * 40 + 40 && x >= 100 + (start as f64 * 0.1) as i32 && x < 100 + ((start + length) as f64 * 0.1) as i32
                })
            }
            fn x_to_tick(&self, x: i32) -> f64 {
                (x - 100) as f64 / 0.1
            }
            fn track_to_y(&self, track: i32) -> i32 {
                40 + track * 40
            }
            fn height_of(&self, _track: i32) -> i32 {
                40
            }
            fn y_to_track(&self, y: i32) -> i32 {
                ((y - 40) / 40).clamp(0, 1)
            }
            fn snap(&self, tick: f64, on: bool) -> i64 {
                if on { ((tick + 48.0) / 96.0).floor() as i64 * 96 } else { tick as i64 }
            }
            fn grid_ticks(&self) -> i64 {
                96
            }
        }
        fn playlist() -> Vec<Clip> {
            vec![
                Clip { track: 0, start: 0, length: 960, ..Default::default() },
                Clip { track: 1, start: 960, length: 960, ..Default::default() },
            ]
        }
        // a click cuts the clip under it
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (110, 50), true, false);
        assert_eq!(cuts, vec![(0, 96)]);
        // a plain drag cuts every clip on the crossed tracks at the pointer's x
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (150, 90), true, false);
        assert_eq!(cuts.len(), 2);
        assert!(cuts.iter().all(|&(_, tick)| tick == 480));
        // a slanted line cuts where it crosses each row's middle
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (210, 90), false, true);
        assert_eq!(cuts.len(), 2);
        // applying appends the right pieces
        let mut song = Song::default();
        song.playlist.assign(playlist());
        assert_eq!(apply_knife(&mut song, &[(0, 480)]), 1);
        assert_eq!(song.playlist.size(), 3);
        assert_eq!(song.playlist[0].length, 480);
        assert_eq!(song.playlist[2].start, 480);
        assert_eq!(song.playlist[2].length, 480);
        // the gain drag: monotone, clamped by the core's range
        assert_eq!(clip_gain(0.0, 100, 100), clipops::clip_gain_from_db(0.0));
        assert!(clip_gain(0.0, 100, 50) > clip_gain(0.0, 100, 100));
        assert_eq!(clip_gain(30.0, 0, 1000), clipops::clip_gain_from_db(-20.0));
    }

    #[test]
    fn resize_trim_slip_and_move() {
        let c = Clip { start: 100, length: 400, track: 3, ..Default::default() };
        // snapped to a 96 grid at the press's half step
        assert_eq!(snap_tick(140.0, 96, true), 96);
        assert_eq!(snap_tick(140.0, 96, false), 140);
        assert_eq!(resize_length(&c, 340.0, 96, true), 284); // 340 snaps to 384
        assert_eq!(resize_length(&c, 110.0, 96, true), 96); // the minimum is one grid step
        assert_eq!(resize_length(&c, 110.0, 96, false), 10);
        let originals = vec![c.clone(), Clip { start: 600, length: 200, ..Default::default() }];
        assert_eq!(resize_lengths(&originals, 0, 500.0, 96, false), vec![400, 200]);
        // trimming the left edge keeps the content: start moves, length shrinks
        assert_eq!(trim_left_start(&c, 200.0, 96, false), 200);
        assert_eq!(trim_left_start(&c, 50.0, 96, false), 100); // no content before the offset
        // slip and move
        assert_eq!(slip_delta(100.0, 250.0, 96, true), 192);
        assert_eq!(slip_delta(100.0, 250.0, 96, false), 150);
        assert_eq!(move_delta(&originals, 0, -50, 900), (-100, 496));
        assert_eq!(move_delta(&originals, 1, 900, -5), (300, 0));
    }
}
