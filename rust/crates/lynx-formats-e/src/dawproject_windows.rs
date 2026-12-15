//! The timeline-window geometry of `Imp` in `src/core/DawProject.cpp`: scope time conversion
//! (`toBeats` / `spanBeats`), clip-window expansion (`readClip`), the point/warp/pattern/audio clip
//! geometry (`readPoints`, `readAudio`, `readNotes`) and the automation value laws (`mapValue`).
//! The model-level import in `lynx-formats::dawproject` does not carry these; they work on the
//! local `Win` / `Scope` boundary types, as the C++ ones do before they touch the song.

use crate::dawproject_ext::{gain_of_volume, pan_of_value, Pass, TempoMap};
use crate::dawproject_helpers::{ticks_of, PPQ};
use crate::dawproject_package::WarpPoint;
use lynx_core::song::{fader_position, meter_unit, value_from_tempo, MAX_FADER_GAIN};

/// Content time `c` in `[from, to)` plays at song beat `c + off` (C++ `Win`).
#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub off: f64,
    pub from: f64,
    pub to: f64,
    pub fade_in: f64, // beats
    pub fade_out: f64,
    pub muted: bool,
    pub name: String,
    pub colour: u32,
}

impl Default for Win {
    fn default() -> Self {
        Self {
            off: 0.0,
            from: -1.0e18,
            to: 1.0e18,
            fade_in: 0.0,
            fade_out: 0.0,
            muted: false,
            name: String::new(),
            colour: 0,
        }
    }
}

impl Win {
    pub fn bounded(&self) -> bool {
        self.from > -1.0e17 && self.to < 1.0e17
    }
}

/// A timeline scope (C++ `Scope`): the unit and windows a timeline is read through.
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub track: String,
    pub seconds: bool, // the timeline's unit
    pub top: bool,     // the arrangement's own timeline (seconds there follow the tempo map)
    pub wins: Vec<Win>,
}

impl Default for Scope {
    fn default() -> Self {
        Self { track: String::new(), seconds: false, top: true, wins: vec![Win::default()] }
    }
}

impl Scope {
    pub fn to_beats(&self, v: f64, tempo: &TempoMap, bpm: f64) -> f64 {
        if !self.seconds {
            v
        } else if self.top {
            tempo.beat_at(v)
        } else {
            v * bpm / 60.0
        }
    }

    pub fn span_beats(&self, t: f64, d: f64, tempo: &TempoMap, bpm: f64) -> f64 {
        if !self.seconds {
            d
        } else if self.top {
            tempo.beat_at(t + d) - tempo.beat_at(t)
        } else {
            d * bpm / 60.0
        }
    }
}

/// The inner windows a clip puts over its content (`readClip`, C++ lines 1412-1428): each parent
/// window crossed with each loop pass, the clip's fades only at the played head/tail (a parent
/// window's fade where the content was cut by the window), the clip's mute/name/colour winning.
pub fn expand_clip_wins(
    parent: &[Win],
    clip_time_beats: f64,
    passes: &[Pass],
    fade_in: f64,
    fade_out: f64,
    clip_enabled: bool,
    clip_name: &str,
    clip_colour: Option<u32>,
) -> Vec<Win> {
    let mut inner = Vec::new();
    for w in parent {
        for (k, p) in passes.iter().enumerate() {
            let dshift = clip_time_beats + p.at - p.from; // content c -> parent time c + dshift
            let mut x = Win::default();
            x.from = p.from.max(w.from - dshift);
            x.to = p.to.min(w.to - dshift);
            if x.to <= x.from + 1e-12 {
                continue;
            }
            x.off = dshift + w.off;
            x.fade_in = if k == 0 && (x.from - p.from).abs() < 1e-9 {
                fade_in
            } else if (x.from - (w.from - dshift)).abs() < 1e-9 {
                w.fade_in
            } else {
                0.0
            };
            x.fade_out = if k + 1 == passes.len() && (x.to - p.to).abs() < 1e-9 {
                fade_out
            } else if (x.to - (w.to - dshift)).abs() < 1e-9 {
                w.fade_out
            } else {
                0.0
            };
            x.muted = w.muted || !clip_enabled;
            x.name = if clip_name.is_empty() { w.name.clone() } else { clip_name.to_string() };
            x.colour = clip_colour.unwrap_or(w.colour);
            inner.push(x);
        }
    }
    inner
}

/// One automation point before its law is applied (`readPoints`' `Raw`): song beat, raw value,
/// interpolation shape and (for time signatures) numerator/denominator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPoint {
    pub beat: f64,
    pub value: f64,
    pub linear: bool,
    pub numerator: i32,
    pub denominator: i32,
}

/// The first window holding content beat `t` (unbounded windows hold everything), shifted by that
/// window's offset (`readPoints`, C++ lines 1793-1798).
pub fn point_through_wins(wins: &[Win], t: f64, value: f64, linear: bool, numerator: i32, denominator: i32) -> Option<RawPoint> {
    for w in wins {
        if !w.bounded() || (t >= w.from - 1e-9 && t <= w.to + 1e-9) {
            return Some(RawPoint { beat: t + w.off, value, linear, numerator, denominator });
        }
    }
    None
}

/// Bounds and shift of a `Notes` element (`readNotes`, C++ lines 1459-1472): the lowest note beat
/// (and any bounded window start), the highest note end, and the shift that moves a negative low
/// back to 0. `notes` are `(time_beats, span_beats)`.
pub fn notes_bounds(notes: &[(f64, f64)], wins: &[Win]) -> (f64, f64, f64) {
    let (mut lo, mut hi) = (1.0e18f64, -1.0e18f64);
    for &(t, span) in notes {
        lo = lo.min(t);
        hi = hi.max(t + span);
    }
    if notes.is_empty() {
        lo = 0.0;
        hi = 0.0;
    }
    for w in wins {
        if w.bounded() {
            lo = lo.min(w.from);
        }
    }
    let shift = if lo < 0.0 { -lo } else { 0.0 };
    (lo, hi, shift)
}

/// A pattern clip's ticks over one window (`readNotes`, C++ lines 1507-1527).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternClipGeom {
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub muted: bool,
}

pub fn pattern_clip_geometries(wins: &[Win], lo: f64, hi: f64, shift: f64) -> Vec<PatternClipGeom> {
    let mut out = Vec::new();
    for w in wins {
        let from = if w.bounded() { w.from } else { w.from.max(lo) };
        let to = if w.bounded() { w.to } else { w.to.min(hi.max(lo + 1.0 / PPQ as f64)) };
        let mut g = PatternClipGeom {
            start: ticks_of(from + w.off),
            length: ticks_of(to - from),
            offset: (ticks_of(from + shift)).max(0),
            muted: w.muted,
        };
        if g.start < 0 {
            g.offset -= g.start;
            g.length += g.start;
            g.start = 0;
        }
        if g.length > 0 {
            out.push(g);
        }
    }
    out
}

/// The cleaned warp map of an audio file (`readAudio`'s `marks`, C++ lines 1651-1677): marks are
/// `(file seconds, content beats)`; duplicates that do not advance both axes drop out, the map is
/// shifted by the first segment's intercept `b0`, anchored at `(0, 0)`, and extended to the file's
/// end at the last segment's slope. A single mark leaves no map (only `b0`).
#[derive(Clone, Debug, PartialEq)]
pub struct WarpClean {
    pub warp: Vec<WarpPoint>,
    pub b0: f64,
    pub single: bool,
}

pub fn clean_warp_marks(marks: &[(f64, f64)], seconds: f64, bpm: f64) -> WarpClean {
    let mut sorted: Vec<(f64, f64)> = marks.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut clean: Vec<(f64, f64)> = Vec::new();
    for m in sorted {
        if clean.is_empty() || (m.0 > clean.last().unwrap().0 + 1e-9 && m.1 > clean.last().unwrap().1 + 1e-9) {
            clean.push(m);
        }
    }
    let mut warp: Vec<WarpPoint> = Vec::new();
    let mut b0 = 0.0;
    let mut single = false;
    if clean.len() >= 2 {
        let slope0 = (clean[1].1 - clean[0].1) / (clean[1].0 - clean[0].0);
        b0 = clean[0].1 - clean[0].0 * slope0;
        if clean[0].0 > 1e-9 {
            warp.push(WarpPoint { beats: 0.0, seconds: 0.0 });
        }
        for &(sec, beat) in &clean {
            warp.push(WarpPoint { beats: beat - b0, seconds: sec });
        }
        if warp.first().unwrap().seconds <= 1e-9 {
            warp[0] = WarpPoint { beats: 0.0, seconds: 0.0 };
        }
        let n = clean.len();
        let slope_n = (clean[n - 1].1 - clean[n - 2].1) / (clean[n - 1].0 - clean[n - 2].0);
        if seconds > warp.last().unwrap().seconds + 1e-6 {
            let last = *warp.last().unwrap();
            warp.push(WarpPoint {
                beats: last.beats + (seconds - last.seconds) * slope_n,
                seconds,
            });
        }
    } else if clean.len() == 1 {
        b0 = clean[0].1 - clean[0].0 * bpm / 60.0;
        single = true;
    }
    WarpClean { warp, b0, single }
}

/// Where the file's content ends, in content beats (`readAudio`, C++ line 1710).
pub fn warp_content_end(clean: &WarpClean, seconds: f64, bpm: f64) -> f64 {
    if clean.warp.len() >= 2 {
        clean.b0 + clean.warp.last().unwrap().beats
    } else {
        clean.b0 + seconds * bpm / 60.0
    }
}

/// An audio clip's ticks over one window (`readAudio`, C++ lines 1711-1744), with the fractional
/// sample offset and the fades clamped into the clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioClipGeom {
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub offset_fraction: f32,
    pub fade_in: i64,
    pub fade_out: i64,
    pub muted: bool,
}

pub fn audio_clip_geometries(wins: &[Win], b0: f64, content_end: f64) -> Vec<AudioClipGeom> {
    let mut out = Vec::new();
    for w in wins {
        let from = if w.bounded() { w.from } else { w.from.max(b0) };
        let to = if w.bounded() { w.to } else { w.to.min(content_end) };
        if to <= from + 1e-9 {
            continue;
        }
        let mut g = AudioClipGeom {
            start: ticks_of(from + w.off),
            length: ticks_of(to - from),
            offset: 0,
            offset_fraction: 0.0,
            fade_in: 0,
            fade_out: 0,
            muted: w.muted,
        };
        let mut off = (from - b0) * PPQ as f64;
        if off < 0.0 {
            let cut = (-off).round() as i64;
            g.start += cut;
            g.length -= cut;
            off = 0.0;
        }
        g.offset = off.round() as i64;
        g.offset_fraction = (off - g.offset as f64) as f32;
        let max_fade = g.length.max(0);
        g.fade_in = ticks_of(w.fade_in).clamp(0, max_fade);
        g.fade_out = ticks_of(w.fade_out).clamp(0, max_fade);
        if g.start < 0 {
            g.offset -= g.start;
            g.length += g.start;
            g.start = 0;
        }
        if g.length > 0 {
            out.push(g);
        }
    }
    out
}

/// How an automation target's raw DAWproject value becomes a LYNX value (C++ `Law`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    Fader,
    Pan,
    Range,
    Tempo,
    Signature,
}

/// A `readPoints` target's law data (C++ `Target` without the song-side identity).
#[derive(Clone, Debug, PartialEq)]
pub struct LawTarget {
    pub law: Law,
    pub min: f64,
    pub max: f64,
    pub unit: String,
}

/// `mapValue` (C++ lines 1747-1759): fader/pan go through LYNX's laws, tempo through the tempo
/// value, everything else is the plain `min..max` range clamp (a `Signature` target falls through).
pub fn map_value(t: &LawTarget, v: f64, unit: &str) -> f32 {
    let u = if unit.is_empty() { &t.unit } else { unit };
    match t.law {
        Law::Fader => {
            fader_position(gain_of_volume(v, u, t.max).clamp(0.0, MAX_FADER_GAIN as f64) as f32)
        }
        Law::Pan => ((pan_of_value(v, u, t.min, t.max) + 1.0) * 0.5) as f32,
        Law::Tempo => value_from_tempo(v).clamp(0.0, 1.0),
        Law::Range | Law::Signature => {
            if t.max > t.min {
                ((v - t.min) / (t.max - t.min)).clamp(0.0, 1.0) as f32
            } else {
                v.clamp(0.0, 1.0) as f32
            }
        }
    }
}

/// `finishSignatures`' first-point rule (C++ lines 2037-2041): a point at beat 0 whose denominator
/// is already a valid meter unit and whose numerator is 1..=32 sets the song meter instead of a
/// marker. `Some((beats_per_bar, beat_unit))` in that case.
pub fn signature_initial(beat: f64, numerator: i32, denominator: i32) -> Option<(i32, i32)> {
    if beat <= 1e-9 && meter_unit(denominator) == denominator && (1..=32).contains(&numerator) {
        Some((numerator, denominator))
    } else {
        None
    }
}

/// One time-signature marker `finishSignatures` adds (the non-initial points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignatureMarker {
    pub tick: i64,
    pub numerator: i32,
    pub denominator: i32,
}

/// The outcome of `Imp::finishSignatures` (C++ lines 2033-2050): `meter` is the song meter a
/// beat-0 point set (`None` when no point qualified, so the song keeps its own), `markers` the
/// time-signature markers the other points became, in list order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignaturesFinish {
    pub meter: Option<(i32, i32)>,
    pub markers: Vec<SignatureMarker>,
}

/// `finishSignatures` over raw `(beat, numerator, denominator)` points: a qualifying beat-0 point
/// sets the meter (the last one wins, as each assignment overwrites), every other point becomes a
/// marker at its clamped tick with numerator clamped to 1..=32 and denominator `meter_unit`.
pub fn finish_signatures(points: &[(f64, i32, i32)]) -> SignaturesFinish {
    let mut out = SignaturesFinish::default();
    for &(beat, n, d) in points {
        if let Some(meter) = signature_initial(beat, n, d) {
            out.meter = Some(meter);
            continue;
        }
        out.markers.push(SignatureMarker {
            tick: ticks_of(beat).max(0),
            numerator: n.clamp(1, 32),
            denominator: meter_unit(d),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dawproject_ext::{passes_of, TempoMapPoint};

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn bounded(off: f64, from: f64, to: f64) -> Win {
        Win { off, from, to, ..Win::default() }
    }

    // Ported from DawProject190jfTests.inc (handmade_features): the looped notes clip
    // <Clip time="4" duration="6" playStart="1" loopStart="0" loopEnd="2" name="Riff"> over notes
    // at 0/1/1.5 beats gives passes (start, length, offset) =
    // (3840,960,960), (4800,1920,0), (6720,1920,0), (8640,960,0) ticks.
    #[test]
    fn looped_notes_clip_geometry_matches_cpp() {
        let passes = passes_of(6.0, 1.0, true, 0.0, 2.0);
        let wins = expand_clip_wins(&[Win::default()], 4.0, &passes, 0.0, 0.0, true, "Riff", None);
        let (lo, hi, shift) = notes_bounds(&[(0.0, 0.5), (1.0, 0.5), (1.5, 0.25)], &wins);
        assert_eq!((lo, hi, shift), (0.0, 1.75, 0.0));
        let geoms = pattern_clip_geometries(&wins, lo, hi, shift);
        let got: Vec<(i64, i64, i64)> = geoms.iter().map(|g| (g.start, g.length, g.offset)).collect();
        assert_eq!(got, vec![(3840, 960, 960), (4800, 1920, 0), (6720, 1920, 0), (8640, 960, 0)]);
        assert!(geoms.iter().all(|g| !g.muted));
        assert!(wins.iter().all(|w| w.name == "Riff"));
    }

    #[test]
    fn clip_window_fades_mute_and_overrides() {
        // the played head/tail take the clip's fades; a disabled clip mutes; empty name keeps parent's
        let mut parent = bounded(2.0, 0.0, 10.0);
        parent.fade_in = 0.25;
        parent.fade_out = 0.5;
        parent.name = "Parent".into();
        parent.colour = 7;
        let passes = [Pass { at: 0.0, from: 2.0, to: 6.0 }];
        let wins = expand_clip_wins(std::slice::from_ref(&parent), 0.0, &passes, 1.0, 2.0, false, "", None);
        assert_eq!(wins.len(), 1);
        let w = &wins[0];
        assert_eq!((w.from, w.to, w.off), (2.0, 6.0, 0.0)); // dshift = -2, off = -2 + 2
        assert_eq!((w.fade_in, w.fade_out), (1.0, 2.0));
        assert!(w.muted && w.name == "Parent" && w.colour == 7);

        // a window cut by the parent keeps the parent's fade on that side, not the clip's
        let mut head = bounded(2.0, 5.0, 10.0);
        head.fade_in = 0.25;
        head.fade_out = 0.5;
        head.name = "Parent".into();
        head.colour = 7;
        let wins = expand_clip_wins(std::slice::from_ref(&head), 0.0, &[Pass { at: 0.0, from: 0.0, to: 8.0 }], 1.0, 2.0, true, "Clip", Some(9));
        let w = &wins[0];
        assert_eq!((w.from, w.to), (5.0, 8.0));
        assert_eq!((w.fade_in, w.fade_out), (0.25, 2.0));
        assert_eq!((w.name.as_str(), w.colour), ("Clip", 9));

        // a pass wholly outside the parent window drops out
        assert!(expand_clip_wins(std::slice::from_ref(&parent), 20.0, &[Pass { at: 0.0, from: 0.0, to: 2.0 }], 0.0, 0.0, true, "", None).is_empty());
    }

    #[test]
    fn scope_time_conversion() {
        let tempo = TempoMap::new(120.0, vec![TempoMapPoint { beat: 4.0, bpm: 120.0, linear: false }]);
        let mut top = Scope { seconds: true, ..Scope::default() };
        top.track = "syn".into();
        assert!(near(top.to_beats(3.0, &tempo, 90.0), 6.0)); // 3 s at 120 bpm (after the 2 s point)
        assert!(near(top.span_beats(1.0, 2.0, &tempo, 90.0), 4.0));
        let inner = Scope { seconds: true, top: false, ..Scope::default() };
        assert!(near(inner.to_beats(60.0, &tempo, 90.0), 90.0)); // content seconds at the project tempo
        assert!(near(inner.span_beats(60.0, 2.0, &tempo, 90.0), 3.0));
        let beats = Scope::default();
        assert_eq!((beats.to_beats(7.5, &tempo, 90.0), beats.span_beats(7.5, 2.0, &tempo, 90.0)), (7.5, 2.0));
        assert!(beats.top && beats.wins.len() == 1 && !beats.wins[0].bounded());
    }

    #[test]
    fn points_first_matching_window_wins() {
        let wins = vec![bounded(10.0, 0.0, 2.0), bounded(20.0, 2.0, 4.0)];
        let p = point_through_wins(&wins, 2.0, 0.5, true, 4, 4).unwrap(); // the boundary belongs to the first
        assert_eq!((p.beat, p.value, p.linear), (12.0, 0.5, true));
        assert_eq!(point_through_wins(&wins, 3.0, 1.0, false, 7, 8).unwrap().beat, 23.0);
        assert_eq!(point_through_wins(&wins, 99.0, 1.0, false, 4, 4), None);
        assert_eq!(point_through_wins(&[], 0.0, 1.0, false, 4, 4), None);
        let open = vec![Win { off: 3.0, ..Win::default() }];
        assert_eq!(point_through_wins(&open, -50.0, 0.25, false, 4, 4).unwrap().beat, -47.0);
    }

    #[test]
    fn notes_bounds_and_negative_shift() {
        assert_eq!(notes_bounds(&[], &[]), (0.0, 0.0, 0.0));
        assert_eq!(notes_bounds(&[(-1.0, 0.5), (0.0, 1.0)], &[]), (-1.0, 1.0, 1.0));
        // a bounded window starting earlier pulls the low (and the shift) down with it
        assert_eq!(notes_bounds(&[(0.0, 1.0)], &[bounded(0.0, -2.0, 5.0)]), (-2.0, 1.0, 2.0));
        // a negative start is trimmed into the clip, offset growing by the cut
        let wins = vec![bounded(-2.0, 0.0, 4.0)];
        let g = pattern_clip_geometries(&wins, 0.0, 4.0, 0.0);
        assert_eq!(g, vec![PatternClipGeom { start: 0, length: 1920, offset: 1920, muted: false }]);
    }

    // Ported from readAudio's mark cleaning (the Bitwig example's warp of DawProject190jfTests.inc
    // carries this map): sort, drop non-advancing marks, shift by b0, anchor, extend at the slope.
    #[test]
    fn warp_marks_are_cleaned_and_shifted() {
        let clean = clean_warp_marks(&[(2.0, 4.0), (0.0, 0.0), (1.0, 2.0), (1.0, 2.5), (3.0, 3.0)], 5.0, 120.0);
        assert!(!clean.single && near(clean.b0, 0.0));
        assert_eq!(
            clean.warp.iter().map(|w| (w.seconds, w.beats)).collect::<Vec<_>>(),
            vec![(0.0, 0.0), (1.0, 2.0), (2.0, 4.0), (5.0, 10.0)]
        );
        assert!(near(warp_content_end(&clean, 5.0, 120.0), 10.0));

        // a map starting mid-file: b0 = 1, a (0,0) anchor is prepended, the end extends at slope 2
        let clean = clean_warp_marks(&[(1.0, 3.0), (2.0, 5.0)], 3.0, 120.0);
        assert!(near(clean.b0, 1.0));
        assert_eq!(
            clean.warp.iter().map(|w| (w.seconds, w.beats)).collect::<Vec<_>>(),
            vec![(0.0, 0.0), (1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]
        );
        assert!(near(warp_content_end(&clean, 3.0, 120.0), 7.0));

        // one mark: no map, b0 places the content (plays at its own speed)
        let clean = clean_warp_marks(&[(2.0, 10.0)], 4.0, 120.0);
        assert!(clean.single && clean.warp.is_empty() && near(clean.b0, 6.0));
        assert!(near(warp_content_end(&clean, 4.0, 120.0), 14.0));
        let none = clean_warp_marks(&[], 4.0, 120.0);
        assert!(!none.single && near(warp_content_end(&none, 4.0, 120.0), 8.0));
    }

    #[test]
    fn audio_clip_geometry_offset_and_fades() {
        // unbounded window over content starting at beat b0
        let wins = vec![Win { fade_in: 0.5, fade_out: 99.0, ..Win::default() }];
        let g = audio_clip_geometries(&wins, 1.0, 5.0);
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].start, g[0].length, g[0].offset), (960, 3840, 0));
        assert_eq!((g[0].fade_in, g[0].fade_out), (480, 3840)); // the fade-out clamps into the clip

        // a window starting before the content: the cut moves start/length, offset never negative
        let wins = vec![bounded(0.0, 0.0, 2.0)];
        let g = audio_clip_geometries(&wins, 1.0, 5.0);
        assert_eq!((g[0].start, g[0].length, g[0].offset), (960, 960, 0));

        // a window entirely before the content drops out
        assert!(audio_clip_geometries(&[bounded(0.0, -4.0, -1.0)], 1.0, 5.0).is_empty());
    }

    // Ported from DawProject190jfTests.inc (units): the automation value laws of mapValue.
    #[test]
    fn map_value_laws() {
        let fader = LawTarget { law: Law::Fader, min: 0.0, max: 2.0, unit: "decibel".into() };
        let v = map_value(&fader, -6.0, "");
        assert_eq!(v, fader_position(gain_of_volume(-6.0, "decibel", 2.0) as f32));
        assert!(v > 0.0 && v < 1.0);
        // above the fader top the gain clamps to maxFaderGain first
        assert_eq!(map_value(&fader, 30.0, "linear"), fader_position(MAX_FADER_GAIN));

        let pan = LawTarget { law: Law::Pan, min: 0.0, max: 1.0, unit: "normalized".into() };
        assert!(near(map_value(&pan, 0.5, "") as f64, 0.5));
        assert!(near(map_value(&pan, 0.0, "") as f64, 0.0));
        // the Points' own unit wins over the target's
        let pct = LawTarget { law: Law::Pan, min: -100.0, max: 100.0, unit: "linear".into() };
        assert!(near(map_value(&pct, 50.0, "percent") as f64, 0.75));

        let tempo = LawTarget { law: Law::Tempo, min: 0.0, max: 1.0, unit: String::new() };
        assert_eq!(map_value(&tempo, 10.0, ""), 0.0);
        assert_eq!(map_value(&tempo, 522.0, ""), 1.0);
        assert_eq!(map_value(&tempo, 9999.0, ""), 1.0);
        assert_eq!(map_value(&tempo, -5.0, ""), 0.0);

        let range = LawTarget { law: Law::Range, min: 10.0, max: 20.0, unit: String::new() };
        assert_eq!((map_value(&range, 15.0, ""), map_value(&range, 25.0, ""), map_value(&range, 5.0, "")), (0.5, 1.0, 0.0));
        let flat = LawTarget { law: Law::Range, min: 5.0, max: 5.0, unit: String::new() };
        assert_eq!((map_value(&flat, 0.25, ""), map_value(&flat, 2.0, "")), (0.25, 1.0));
        let sig = LawTarget { law: Law::Signature, min: 0.0, max: 1.0, unit: String::new() };
        assert_eq!(map_value(&sig, 0.75, ""), 0.75);
    }

    #[test]
    fn signature_initial_point_rule() {
        assert_eq!(signature_initial(0.0, 7, 8), Some((7, 8))); // the handmade test's 7/8
        assert_eq!(signature_initial(1e-9, 4, 4), Some((4, 4)));
        assert_eq!(signature_initial(0.0, 4, 3), None); // 3 is not a meter unit: a marker instead
        assert_eq!(signature_initial(0.0, 33, 4), None);
        assert_eq!(signature_initial(0.0, 0, 4), None);
        assert_eq!(signature_initial(14.0, 4, 4), None);
    }

    // Ported from Imp::finishSignatures (DawProject.cpp lines 2033-2050) with the handmade
    // project's 7/8 initial meter and its 4/4 change at tick 13440 (14 beats).
    #[test]
    fn finish_signatures_meter_and_markers() {
        let got = finish_signatures(&[(0.0, 7, 8), (14.0, 4, 4)]);
        assert_eq!(got.meter, Some((7, 8)));
        assert_eq!(got.markers, vec![SignatureMarker { tick: 13440, numerator: 4, denominator: 4 }]);
        // no points: nothing changes
        assert_eq!(finish_signatures(&[]), SignaturesFinish::default());
        // a beat-0 point that does not qualify (denominator 3, numerator 40) becomes a clamped marker at tick 0
        let got = finish_signatures(&[(0.0, 40, 3)]);
        assert_eq!(got.meter, None);
        assert_eq!(got.markers, vec![SignatureMarker { tick: 0, numerator: 32, denominator: 4 }]);
        // numerator clamped below, denominator through meterUnit, negative beats at tick 0, last initial wins
        let got = finish_signatures(&[(0.0, 5, 4), (-3.0, 0, 7), (0.0, 3, 8), (2.0, 6, 0)]);
        assert_eq!(got.meter, Some((3, 8)));
        assert_eq!(got.markers, vec![SignatureMarker { tick: 0, numerator: 1, denominator: 8 }, SignatureMarker { tick: 1920, numerator: 6, denominator: 4 }]);
    }
}
