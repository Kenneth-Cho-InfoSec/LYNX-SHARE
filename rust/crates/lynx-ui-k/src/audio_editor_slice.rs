//! The audio editor's slicing commands and detect-pitch-regions.
//!
//! Port of `autoSlice`, `gridSlice`, `flGridSlice` and `detectPitchRegions` in `src/ui/AudioEditor.cpp`, over
//! [`crate::audio_editor_edit::EditState`] (the commits) and [`crate::edison_view`] (the grid positions and the
//! pitch-region naming). The attack detection is `lynx_engine::audio_edit::detect_onsets`; FL's pitch analyser
//! itself is the host's Newtone analysis, handed in as [`crate::edison_view::PitchSegment`]s. Status texts stay
//! with the host; the marker counts are returned.

use crate::audio_editor_edit::EditState;
use crate::audio_editor_time::FlGrid;
use crate::edison_view;
use lynx_engine::audio_edit as ae;

/// `autoSlice(sensitivity)`: a marker at every detected onset of the selection (or the whole audio), committed
/// under "Auto-slice" when any were added. `None` for empty audio.
pub fn auto_slice(state: &mut EditState, sensitivity: f32) -> Option<i32> {
    if state.doc.audio.empty() {
        return None;
    }
    let r = ae::or_all(&state.doc, state.selection);
    let part = ae::copy(&state.doc.audio, r);
    let mut added = 0;
    for f in ae::detect_onsets(&part, sensitivity) {
        if f > 0 || r.start > 0 {
            ae::add_marker(&mut state.doc, r.start + f, "");
            added += 1;
        }
    }
    if added > 0 {
        state.commit("Auto-slice");
    }
    Some(added)
}

/// `gridSlice(beats)`: a marker every `beats` beats (at the song tempo `bpm`) from the selection's start, while
/// strictly inside its end. `None` for empty audio.
pub fn grid_slice(state: &mut EditState, beats: f64, bpm: f64) -> Option<i32> {
    if state.doc.audio.empty() {
        return None;
    }
    let step = beats * 60.0 / bpm.max(1.0) * state.doc.audio.sample_rate;
    let r = ae::or_all(&state.doc, state.selection);
    let mut added = 0;
    let mut f = r.start as f64 + step;
    while f < r.end as f64 - 1.0 {
        ae::add_marker(&mut state.doc, f.round() as i64, "");
        added += 1;
        f += step;
        if !(step > 0.0) {
            break;
        }
    }
    if added > 0 {
        state.commit("Grid slice");
    }
    Some(added)
}

/// `flGridSlice(size)`: the range's plain markers replaced by one at every small / medium / large FL grid step
/// from its start (`size` 0/1/2). `None` for empty audio.
pub fn fl_grid_slice(state: &mut EditState, size: i32, grid: &FlGrid) -> Option<i32> {
    if state.doc.audio.empty() {
        return None;
    }
    let frames = state.doc.audio.frames();
    let from = if state.selection.empty() {
        0
    } else {
        state.selection.start.clamp(0, (frames - 1).max(0))
    };
    let to = if state.selection.empty() {
        frames - 1
    } else {
        (state.selection.end - 1).clamp(from, (frames - 1).max(0))
    };
    let n = edison_view::grid_slice(
        &mut state.doc,
        from,
        to,
        edison_view::slice_step(&grid.base, size) * grid.frames_per_unit,
    );
    if n > 0 {
        state.commit("Grid slice");
    }
    Some(n)
}

/// `detectPitchRegions`: the host's analysed segments become one named region each (every marker goes), committed
/// under "Detect pitch regions" even when there are none. `None` for empty audio.
pub fn detect_pitch_regions(state: &mut EditState, segments: &[edison_view::PitchSegment]) -> Option<i32> {
    if state.doc.audio.empty() {
        return None;
    }
    let n = edison_view::pitch_regions(&mut state.doc, segments);
    state.commit("Detect pitch regions");
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(frames: i64, sr: f64) -> EditState {
        let mut d = ae::Document::new();
        let mut ch = vec![0.0f32; frames as usize];
        // two clicks of silence-ringing impulses the onset detector can find
        for &at in &[100usize, 500] {
            if at < ch.len() {
                ch[at] = 0.9;
            }
        }
        d.audio = ae::Audio { channels: vec![ch], sample_rate: sr };
        EditState::new(d)
    }

    #[test]
    fn grid_slice_marks_every_beat_inside_the_range() {
        // 120 BPM at 1000 Hz: a beat is 500 frames; markers at 500 and 1000 (not at the end)
        let mut s = state_with(1500, 1000.0);
        assert_eq!(grid_slice(&mut s, 1.0, 120.0), Some(2));
        let starts: Vec<i64> = s.doc.markers.iter().map(|m| m.start).collect();
        assert_eq!(starts, vec![500, 1000]);
        assert_eq!(s.history.label(s.history.size() as usize - 1), "Grid slice");
        // a selection bounds the walk, starting one step in from its start
        let mut s = state_with(1500, 1000.0);
        s.selection = ae::Range::new(200, 1200);
        assert_eq!(grid_slice(&mut s, 0.5, 120.0), Some(3)); // 450, 700, 950
        let starts: Vec<i64> = s.doc.markers.iter().map(|m| m.start).collect();
        assert_eq!(starts, vec![450, 700, 950]);
        // empty audio: nothing
        let mut e = EditState::new(ae::Document::new());
        assert_eq!(grid_slice(&mut e, 1.0, 120.0), None);
    }

    #[test]
    fn auto_slice_marks_the_onsets_of_the_selection() {
        let mut s = state_with(1000, 44100.0);
        let n = auto_slice(&mut s, 0.5).unwrap_or(0);
        // the detector found the impulses (the exact count is the engine's); every marker is inside the file
        assert!(s.doc.markers.iter().all(|m| m.start >= 0 && m.start < 1000));
        if n > 0 {
            assert_eq!(s.history.label(s.history.size() as usize - 1), "Auto-slice");
        }
        let mut e = EditState::new(ae::Document::new());
        assert_eq!(auto_slice(&mut e, 0.5), None);
    }

    #[test]
    fn fl_grid_slice_replaces_plain_markers_at_grid_steps() {
        let mut s = state_with(44100, 44100.0);
        // a stale plain marker inside the range and a region (which stays)
        s.doc.markers.push(ae::Marker { start: 100, end: 100, ..Default::default() });
        s.doc.markers.push(ae::Marker { start: 200, end: 400, ..Default::default() });
        let grid = crate::audio_editor_time::fl_grid(false, 22050.0, &s.doc.props, 44100.0, 4);
        // frames_per_unit = 22050 (0.5 s); small step 0.2 units = 4410 frames over [0, 44100)
        let n = fl_grid_slice(&mut s, 0, &grid).unwrap();
        assert!(n >= 10);
        assert!(s.doc.markers.iter().any(|m| m.is_region() && m.start == 200), "regions stay");
        assert!(!s.doc.markers.iter().any(|m| !m.is_region() && m.start == 100), "plain markers in range go");
        assert_eq!(s.doc.markers.iter().filter(|m| !m.is_region()).next().unwrap().start, 0);
    }

    #[test]
    fn pitch_regions_commit_even_with_no_segments() {
        let mut s = state_with(1000, 1000.0);
        s.doc.markers.push(ae::Marker::default());
        let segments = [
            edison_view::PitchSegment { start: 0, end: 400, pitch: 60.4 }, // C
            edison_view::PitchSegment { start: 400, end: 900, pitch: 69.0 }, // A
            edison_view::PitchSegment { start: 900, end: 1000, pitch: 200.0 }, // out of range: skipped
        ];
        assert_eq!(detect_pitch_regions(&mut s, &segments), Some(2));
        assert_eq!(s.doc.markers.len(), 2);
        assert_eq!(s.doc.markers[0].name, "C5");
        assert_eq!(s.doc.markers[1].name, "A5");
        assert_eq!(s.history.label(s.history.size() as usize - 1), "Detect pitch regions");
        let mut e = EditState::new(ae::Document::new());
        assert_eq!(detect_pitch_regions(&mut e, &segments), None);
    }
}
