//! The audio editor's edit commands: the selection edits, clipboard paste, undo history and transient navigation.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp` (`edit` / `commit` / `documentChanged`, `undo` / `redo`,
//! `copySelection` … `fade`, `pasteMixWithEnvelope`, `scratchWithEnvelope`, `pasteFitted`, `regionsTool`,
//! `historyMenu` / `curveMenu`, and `moveToTransient` over `src/core/TransientNav.h`'s frame stops). The JUCE
//! window, its painting, playback stopping and status line stay with the host; the audio operations themselves are
//! `lynx_engine::audio_edit`'s (and its click-free variants). View effects the C++ applies directly (zoom to fit
//! after a trim or a paste into empty audio, scrolling a transient into view) are reported in the outcomes.

use crate::audio_editor_overlays::EnvMode;
use crate::audio_editor_view::View;
use lynx_engine::audio_edit as ae;
use lynx_engine::audio_edit_tools::{self, DrumStretchSettings};

/// History depth byte budget of the C++ `History` (768 MiB).
pub const HISTORY_MAX_BYTES: usize = 768 << 20;

/// What an `edit(...)` call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOutcome {
    /// The edit ran and was committed.
    Applied,
    /// Empty audio, or recording in progress: `edit` returns without doing anything.
    Refused,
    /// `needsSelection` with an empty selection: the host shows "Select a part first …".
    NeedsSelection,
}

/// The editor state the edit commands read and write (the C++ member fields of the same names).
pub struct EditState {
    pub doc: ae::Document,
    pub selection: ae::Range,
    pub cursor: i64,
    pub history: ae::History,
    pub modified: bool,
    /// How often `documentChanged` ran (the C++ `docVersion`); the host's summary rebuild key.
    pub doc_version: u64,
    /// Recording is in progress (`recState != idle`): edits are refused.
    pub recording: bool,
    /// FL's click-free (smooth) editing switch, on by default.
    pub click_free: bool,
    /// The fade curve `fade` uses.
    pub fade_curve: ae::Curve,
}

impl EditState {
    /// A freshly opened document: one history state, "Empty".
    pub fn new(doc: ae::Document) -> Self {
        let mut history = ae::History::new(HISTORY_MAX_BYTES);
        history.reset(&doc, "Empty");
        Self {
            doc,
            selection: ae::Range::default(),
            cursor: 0,
            history,
            modified: false,
            doc_version: 0,
            recording: false,
            click_free: true,
            fade_curve: ae::Curve::Smooth,
        }
    }

    fn idle(&self) -> bool {
        !self.recording
    }

    /// `documentChanged` without the slot-session sync, summary rebuild, view clamp and repaint (host glue):
    /// the version bump, the selection clamped to the audio and the cursor held inside it.
    pub fn document_changed(&mut self) {
        self.doc_version = self.doc_version.wrapping_add(1);
        self.selection = ae::clamp(&self.doc, self.selection);
        self.cursor = self.cursor.clamp(0, self.doc.audio.frames());
    }

    /// `commit`: one history step, marked modified.
    pub fn commit(&mut self, label: &str) {
        self.history.commit(&self.doc, label);
        self.modified = true;
        self.document_changed();
    }

    /// `edit`: run `f` on the selection (an empty selection: the whole audio, unless `needs_selection`), remap the
    /// envelopes over a length change and keep the edited part selected, then commit under `label`.
    pub fn edit(&mut self, label: &str, needs_selection: bool, f: impl FnOnce(&mut ae::Document, ae::Range)) -> EditOutcome {
        if self.doc.audio.empty() || !self.idle() {
            return EditOutcome::Refused;
        }
        if needs_selection && self.selection.empty() {
            return EditOutcome::NeedsSelection;
        }
        let frames = self.doc.audio.frames();
        let edited = ae::or_all(&self.doc, self.selection);
        f(&mut self.doc, self.selection);
        let new_frames = self.doc.audio.frames();
        if audio_edit_tools::has_envelopes(&self.doc) && new_frames != frames {
            audio_edit_tools::remap_envelopes(&mut self.doc, frames, edited, edited.length() + (new_frames - frames));
        }
        if !self.selection.empty() {
            self.selection.end = (self.selection.end + (new_frames - frames)).max(self.selection.start);
        }
        self.commit(label);
        EditOutcome::Applied
    }

    /// `undo`.
    pub fn undo(&mut self) -> bool {
        if !self.history.can_undo() || !self.idle() {
            return false;
        }
        self.doc = self.history.undo().clone();
        self.modified = true;
        self.document_changed();
        true
    }

    /// `redo`.
    pub fn redo(&mut self) -> bool {
        if !self.history.can_redo() || !self.idle() {
            return false;
        }
        self.doc = self.history.redo().clone();
        self.modified = true;
        self.document_changed();
        true
    }

    /// `historyMenu`'s pick: jump to the state at `index`.
    pub fn jump_to_history(&mut self, index: i32) -> bool {
        if !self.idle() || index < 0 || index >= self.history.size() {
            return false;
        }
        self.doc = self.history.jump_to(index).clone();
        self.modified = true;
        self.document_changed();
        true
    }

    /// `historyMenu`: the state labels, newest first, with the current one ticked.
    pub fn history_entries(&self) -> Vec<(String, bool)> {
        (0..self.history.size())
            .rev()
            .map(|i| (self.history.label(i as usize).to_string(), i == self.history.get_position()))
            .collect()
    }

    /// `copySelection`: the selection into `clipboard`; `None` for an empty selection.
    pub fn copy_selection(&self, clipboard: &mut ae::Audio) -> Option<ae::Range> {
        if self.selection.empty() {
            return None;
        }
        *clipboard = ae::copy(&self.doc.audio, self.selection);
        Some(self.selection)
    }

    /// `cutSelection`: copy, erase (click-free when switched on), clear the selection, cursor to its start.
    pub fn cut_selection(&mut self, clipboard: &mut ae::Audio) -> EditOutcome {
        if self.selection.empty() {
            return EditOutcome::Refused;
        }
        *clipboard = ae::copy(&self.doc.audio, self.selection);
        let at = self.selection.start;
        let click_free = self.click_free;
        let outcome = self.edit("Cut", true, move |d, r| {
            if click_free {
                ae::clickfree::erase_click_free(d, r);
            } else {
                ae::erase(d, r);
            }
        });
        if outcome == EditOutcome::Applied {
            self.selection = ae::Range::default();
            self.cursor = at;
        }
        outcome
    }

    /// `trimSelection`: keep only the selection; the host zooms to fit afterwards (as the C++ does).
    pub fn trim_selection(&mut self) -> EditOutcome {
        if self.selection.empty() {
            return EditOutcome::Refused;
        }
        let click_free = self.click_free;
        let outcome = self.edit("Trim", true, move |d, r| {
            if click_free {
                ae::clickfree::trim_click_free(d, r);
            } else {
                ae::trim(d, r);
            }
        });
        if outcome == EditOutcome::Applied {
            self.selection = ae::Range::default();
            self.cursor = 0;
        }
        outcome
    }

    /// `deleteSelection`.
    pub fn delete_selection(&mut self) -> EditOutcome {
        if self.selection.empty() {
            return EditOutcome::Refused;
        }
        let at = self.selection.start;
        let click_free = self.click_free;
        let outcome = self.edit("Delete", true, move |d, r| {
            if click_free {
                ae::clickfree::erase_click_free(d, r);
            } else {
                ae::erase(d, r);
            }
        });
        if outcome == EditOutcome::Applied {
            self.selection = ae::Range::default();
            self.cursor = at;
        }
        outcome
    }

    /// `fade(in)`: a fade over the selection (or the whole audio) with the editor's fade curve.
    pub fn fade(&mut self, fade_in: bool) -> EditOutcome {
        let curve = self.fade_curve;
        if fade_in {
            self.edit("Fade in", false, move |d, r| ae::fade_in(d, r, curve))
        } else {
            self.edit("Fade out", false, move |d, r| ae::fade_out(d, r, curve))
        }
    }

    /// `regionsTool`: run `f` over the document's regions; `None` (with the host's "no regions" status) when it
    /// has none. Returns the count `f` reports.
    pub fn regions_tool(&mut self, label: &str, f: impl FnOnce(&mut ae::Document) -> i32) -> Option<i32> {
        if !self.doc.markers.iter().any(|m| m.is_region()) {
            return None;
        }
        let n = f(&mut self.doc);
        self.commit(label);
        Some(n)
    }
}

/// What a paste did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasteOutcome {
    /// The history label ("Paste" / "Paste mix").
    pub label: &'static str,
    /// Where the clipboard went in.
    pub at: i64,
    /// The pasted length in frames (the conformed clipboard in the document's format, `clip` itself into empty audio).
    pub length: i64,
    /// The audio was empty: the host zooms to fit.
    pub was_empty: bool,
}

impl EditState {
    /// `paste(mix)`: insert at the cursor, replace the selection, or (mix) sum at the cursor / selection start.
    /// The pasted part becomes the selection.
    pub fn paste(&mut self, clip: &ae::Audio, mix: bool) -> Option<PasteOutcome> {
        if clip.empty() || !self.idle() {
            return None;
        }
        let was_empty = self.doc.audio.empty();
        let at = if self.selection.empty() { self.cursor } else { self.selection.start };
        let length = if was_empty {
            clip.frames()
        } else {
            ae::conform(clip, self.doc.audio.num_channels() as i32, self.doc.audio.sample_rate).frames()
        };
        if mix {
            ae::paste_mix(&mut self.doc, at, clip);
        } else if !self.selection.empty() {
            if self.click_free {
                ae::clickfree::paste_replace_click_free(&mut self.doc, self.selection, clip);
            } else {
                ae::paste_replace(&mut self.doc, self.selection, clip);
            }
        } else if self.click_free {
            ae::clickfree::insert_click_free(&mut self.doc, at, clip);
        } else {
            ae::insert(&mut self.doc, at, clip);
        }
        self.selection = ae::Range::new(at, at + length);
        let label = if mix { "Paste mix" } else { "Paste" };
        self.commit(label);
        Some(PasteOutcome { label, at, length, was_empty })
    }

    /// `pasteFitted(drum)`: the clipboard stretched to the selection's length (pitch kept), or drum-stretched,
    /// replacing the selection. Returns the history label.
    pub fn paste_fitted(&mut self, clip: &ae::Audio, drum: bool) -> Option<&'static str> {
        if clip.empty() || self.selection.empty() || !self.idle() {
            return None;
        }
        let selection = self.selection;
        let mut part = ae::Document::new();
        part.audio = ae::conform(clip, self.doc.audio.num_channels() as i32, self.doc.audio.sample_rate);
        let ratio = selection.length() as f64 / part.audio.frames().max(1) as f64;
        if drum {
            let mut s = DrumStretchSettings::default();
            s.ratio = ratio;
            audio_edit_tools::drumloop_stretch(&mut part, ae::Range::default(), &s, None);
        } else {
            ae::time_stretch(&mut part, ae::Range::default(), ratio);
        }
        for ch in &mut part.audio.channels {
            ch.resize(selection.length().max(0) as usize, 0.0);
        }
        ae::paste_replace(&mut self.doc, selection, &part.audio);
        let label = if drum { "Paste replace (drum)" } else { "Paste stretch" };
        self.commit(label);
        Some(label)
    }
}

/// What `pasteMixWithEnvelope` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteMixOutcome {
    /// First call: the mix envelope is shown to shape (created flat at 0.5 when the document had none).
    ShowingEnvelope,
    /// Second call: mixed in; the pasted span is the selection.
    Applied(ae::Range),
    /// Empty clipboard or audio, or recording.
    Refused,
}

impl EditState {
    /// `pasteMixWithEnvelope`: the first time shows the mix envelope, the second mixes the clipboard in with it
    /// and returns to the wave view.
    pub fn paste_mix_with_envelope(&mut self, clip: &ae::Audio, env_mode: &mut EnvMode) -> PasteMixOutcome {
        if clip.empty() || self.doc.audio.empty() || !self.idle() {
            return PasteMixOutcome::Refused;
        }
        if *env_mode != EnvMode::Mix {
            if self.doc.mix_envelope.empty() {
                self.doc.mix_envelope = ae::Envelope::flat(0.5);
            }
            *env_mode = EnvMode::Mix;
            return PasteMixOutcome::ShowingEnvelope;
        }
        let at = if self.selection.empty() { self.cursor } else { self.selection.start };
        let mix = std::mem::take(&mut self.doc.mix_envelope);
        let r = audio_edit_tools::paste_mix_envelope(&mut self.doc, at, clip, &mix);
        *env_mode = EnvMode::Wave;
        self.selection = r;
        self.commit("Paste mix (envelope)");
        PasteMixOutcome::Applied(r)
    }

    /// `scratchWithEnvelope`: the first time shows the position envelope (a rising diagonal), the second renders
    /// the audio played along it and returns to the wave view.
    pub fn scratch_with_envelope(&mut self, env_mode: &mut EnvMode) -> ScratchOutcome {
        if self.doc.audio.empty() || !self.idle() {
            return ScratchOutcome::Refused;
        }
        if *env_mode != EnvMode::Scratch {
            if self.doc.scratch_envelope.empty() {
                self.doc.scratch_envelope.points = vec![
                    ae::EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
                    ae::EnvPoint { x: 1.0, y: 1.0, tension: 0.0 },
                ];
            }
            *env_mode = EnvMode::Scratch;
            return ScratchOutcome::ShowingEnvelope;
        }
        let env = std::mem::take(&mut self.doc.scratch_envelope);
        audio_edit_tools::scratch(&mut self.doc, &env, None);
        *env_mode = EnvMode::Wave;
        self.commit("Scratch (envelope)");
        ScratchOutcome::Applied
    }
}

/// `toolApply`: a tool window's edited document becomes the editor's (one undo step under `label`), the given
/// selection clamped to it. The envelopes remap over a length change against the part that was edited, as in
/// `edit`. Refused while recording.
impl EditState {
    pub fn tool_apply(&mut self, doc: ae::Document, new_selection: ae::Range, label: &str) -> bool {
        if !self.idle() {
            return false;
        }
        let frames = self.doc.audio.frames();
        let edited = ae::or_all(&self.doc, self.selection);
        self.doc = doc;
        if audio_edit_tools::has_envelopes(&self.doc) && self.doc.audio.frames() != frames {
            let delta = self.doc.audio.frames() - frames;
            audio_edit_tools::remap_envelopes(&mut self.doc, frames, edited, edited.length() + delta);
        }
        self.selection = ae::clamp(&self.doc, new_selection);
        self.commit(label);
        true
    }
}

/// What `scratchWithEnvelope` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScratchOutcome {
    ShowingEnvelope,
    Applied,
    Refused,
}

/// `curveMenu`: FL's fade curves with their names, in menu order.
pub const FADE_CURVES: [(ae::Curve, &str); 4] = [
    (ae::Curve::Smooth, "Smooth (S-curve)"),
    (ae::Curve::Linear, "Linear"),
    (ae::Curve::Exponential, "Slow start"),
    (ae::Curve::Logarithmic, "Fast start"),
];

// --- transient navigation (`moveToTransient` over `core/TransientNav.h`) ---------------------------------------

/// `transientnav::frameStops`: the attacks, or if there are none the fallback stops (the file's ends, the markers
/// and region ends) — sorted and deduplicated.
pub fn frame_stops(attacks: Vec<i64>, fallback: Vec<i64>) -> Vec<i64> {
    let mut out = if attacks.is_empty() { fallback } else { attacks };
    out.sort_unstable();
    out.dedup();
    out
}

/// `transientnav::step`: the next stop after `from` (forward) or before it (back).
pub fn transient_step(sorted: &[i64], from: i64, direction: i32) -> Option<i64> {
    if direction > 0 {
        let idx = sorted.partition_point(|&x| x <= from);
        sorted.get(idx).copied()
    } else {
        let idx = sorted.partition_point(|&x| x < from);
        if idx == 0 {
            None
        } else {
            Some(sorted[idx - 1])
        }
    }
}

/// `transientnav::extend` on a frame range: with no selection, from `position` to the next/previous stop; with
/// one, the far edge moves a stop (forward: the end, back: the start).
pub fn transient_extend(selection: ae::Range, position: i64, sorted: &[i64], direction: i32) -> ae::Range {
    if selection.empty() {
        let Some(t) = transient_step(sorted, position, direction) else {
            return selection;
        };
        return if direction > 0 {
            ae::Range::new(position, t)
        } else {
            ae::Range::new(t, position)
        };
    }
    let mut out = selection;
    if direction > 0 {
        if let Some(t) = transient_step(sorted, out.end, 1) {
            out.end = t;
        }
    } else if let Some(t) = transient_step(sorted, out.start, -1) {
        out.start = t;
    }
    out
}

/// What a transient move did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransientMove {
    /// No audio (or no sample rate): the C++ returns false.
    NoAudio,
    /// Moved; `shown` is the frame now in view (the cursor, or the selection edge that moved).
    Moved { shown: i64 },
    /// Already at the last/first stop: nothing changed, but still a handled key.
    AtStop,
}

/// `moveToTransient`: the cursor (or, with `extend`, the selection's edge) to the next/previous attack from
/// `attack_seconds` (the warp lane's attacks; empty for a file with none, which stops at its markers', regions'
/// and own ends). `view` is scrolled to centre `shown` when it falls outside the visible width, and returned.
pub fn move_to_transient(
    state: &mut EditState,
    view: View,
    width: i32,
    attack_seconds: &[f64],
    direction: i32,
    extend: bool,
) -> (TransientMove, View) {
    let frames = state.doc.audio.frames();
    let sample_rate = state.doc.audio.sample_rate;
    if frames <= 0 || !(sample_rate > 0.0) {
        return (TransientMove::NoAudio, view);
    }
    let attacks: Vec<i64> = attack_seconds.iter().map(|&a| (a * sample_rate).round() as i64).collect();
    let mut fallback = vec![0, frames];
    for m in &state.doc.markers {
        fallback.push(m.start);
        if m.is_region() {
            fallback.push(m.end);
        }
    }
    let stops = frame_stops(attacks, fallback);
    let shown = if extend {
        let next = transient_extend(state.selection, state.cursor, &stops, direction);
        if next == state.selection {
            return (TransientMove::AtStop, view);
        }
        state.selection = next;
        if direction > 0 { next.end } else { next.start }
    } else {
        let from = if state.selection.empty() {
            state.cursor
        } else if direction > 0 {
            state.selection.end
        } else {
            state.selection.start
        };
        let Some(to) = transient_step(&stops, from, direction) else {
            return (TransientMove::AtStop, view);
        };
        state.cursor = to;
        to
    };
    // `frameToX(shown)` outside the wave area: centre it in the view, clamped to the file.
    let view = if shown as f64 >= view.start && shown as f64 <= view.start + width as f64 * view.fpp {
        view
    } else {
        View { start: shown as f64 - width as f64 * view.fpp * 0.5, fpp: view.fpp }.clamped(frames, width)
    };
    (TransientMove::Moved { shown }, view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with(frames: i64, sr: f64, value: f32) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio = ae::Audio {
            channels: vec![vec![value; frames as usize]],
            sample_rate: sr,
        };
        d.title = "tone".into();
        d
    }

    fn state(frames: i64) -> EditState {
        EditState::new(doc_with(frames, 1000.0, 0.5))
    }

    #[test]
    fn an_edit_commits_and_keeps_the_edited_part_selected() {
        let mut s = state(1000);
        s.selection = ae::Range::new(100, 300);
        // insert 50 frames of silence at the selection's start, through the generic edit law
        let outcome = s.edit("Insert silence", false, |d, r| ae::insert_silence(d, r.start, 50));
        assert_eq!(outcome, EditOutcome::Applied);
        assert_eq!(s.doc.audio.frames(), 1050);
        assert_eq!(s.selection, ae::Range::new(100, 350), "the edited part grew by the inserted length");
        assert!(s.modified);
        assert_eq!(s.history.label(s.history.size() as usize - 1), "Insert silence");
        // undo / redo walk the history
        assert!(s.undo());
        assert_eq!(s.doc.audio.frames(), 1000);
        assert!(s.redo());
        assert_eq!(s.doc.audio.frames(), 1050);
    }

    #[test]
    fn edits_are_refused_for_empty_audio_recording_and_a_missing_selection() {
        let mut empty = EditState::new(ae::Document::new());
        assert_eq!(empty.edit("X", false, |_, _| {}), EditOutcome::Refused);
        let mut s = state(100);
        assert_eq!(s.edit("X", true, |_, _| {}), EditOutcome::NeedsSelection, "empty selection + needsSelection");
        s.selection = ae::Range::new(0, 10);
        s.recording = true;
        assert_eq!(s.edit("X", true, |_, _| {}), EditOutcome::Refused, "recording");
        assert!(!s.undo(), "undo is refused while recording too");
    }

    #[test]
    fn envelopes_are_remapped_over_a_length_change() {
        let mut s = state(1000);
        s.selection = ae::Range::new(500, 600);
        s.doc.volume_envelope = ae::Envelope::flat(0.8);
        s.edit("Delete", true, |d, r| ae::erase(d, r));
        assert_eq!(s.doc.audio.frames(), 900);
        // the flat envelope's end point moved with the shortened audio
        let last = s.doc.volume_envelope.points.last().unwrap();
        assert!((last.x - 1.0).abs() < 1e-9);
        assert_eq!(s.selection, ae::Range::new(500, 500), "end held at the (now empty) spot");
    }

    #[test]
    fn copy_cut_trim_and_delete_follow_the_selection_laws() {
        let mut s = state(1000);
        let mut clip = ae::Audio::new();
        assert_eq!(s.copy_selection(&mut clip), None, "nothing selected");
        assert_eq!(s.cut_selection(&mut clip), EditOutcome::Refused);
        s.selection = ae::Range::new(200, 400);
        assert_eq!(s.copy_selection(&mut clip), Some(ae::Range::new(200, 400)));
        assert_eq!(clip.frames(), 200);
        assert_eq!(s.doc.audio.frames(), 1000, "copy does not edit");
        // cut: clipboard filled, 200 frames gone, selection cleared, cursor at the cut
        assert_eq!(s.cut_selection(&mut clip), EditOutcome::Applied);
        assert_eq!(s.doc.audio.frames(), 800);
        assert!(s.selection.empty());
        assert_eq!(s.cursor, 200);
        // trim keeps only the selection and puts the cursor at 0
        s.selection = ae::Range::new(100, 300);
        assert_eq!(s.trim_selection(), EditOutcome::Applied);
        assert_eq!(s.doc.audio.frames(), 200);
        assert_eq!(s.cursor, 0);
        assert!(s.selection.empty());
        // delete clears the selection and leaves the cursor at its start
        s.selection = ae::Range::new(50, 80);
        assert_eq!(s.delete_selection(), EditOutcome::Applied);
        assert_eq!(s.doc.audio.frames(), 170);
        assert_eq!(s.cursor, 50);
    }

    #[test]
    fn paste_inserts_replaces_and_mixes() {
        let clip = ae::Audio {
            channels: vec![vec![0.25; 100]],
            sample_rate: 1000.0,
        };
        // insert at the cursor (no selection)
        let mut s = state(1000);
        s.cursor = 300;
        let out = s.paste(&clip, false).unwrap();
        assert_eq!(out.label, "Paste");
        assert_eq!(out.at, 300);
        assert_eq!(out.length, 100);
        assert!(!out.was_empty);
        assert_eq!(s.doc.audio.frames(), 1100);
        assert_eq!(s.selection, ae::Range::new(300, 400), "the pasted part is selected");
        // replace the selection
        s.selection = ae::Range::new(0, 200);
        let out = s.paste(&clip, false).unwrap();
        assert_eq!(out.at, 0);
        assert_eq!(s.doc.audio.frames(), 1000, "200 replaced by 100");
        // mix sums in place
        let mut s = state(1000);
        s.cursor = 10;
        let out = s.paste(&clip, true).unwrap();
        assert_eq!(out.label, "Paste mix");
        assert_eq!(s.doc.audio.frames(), 1000);
        assert!((s.doc.audio.channels[0][10] - 0.75).abs() < 1e-6, "0.5 + 0.25");
        // refused: empty clipboard
        assert_eq!(s.paste(&ae::Audio::new(), false), None);
    }

    #[test]
    fn paste_into_empty_audio_takes_the_clipboard_verbatim() {
        let mut s = EditState::new(ae::Document::new());
        let clip = ae::Audio {
            channels: vec![vec![0.1; 40], vec![0.2; 40]],
            sample_rate: 22050.0,
        };
        let out = s.paste(&clip, false).unwrap();
        assert!(out.was_empty);
        assert_eq!(out.length, 40);
        assert_eq!(s.doc.audio.frames(), 40);
        assert_eq!(s.selection, ae::Range::new(0, 40));
    }

    #[test]
    fn paste_fitted_stretches_to_the_selection() {
        let mut s = state(1000);
        s.selection = ae::Range::new(100, 300); // 200 frames
        let clip = ae::Audio {
            channels: vec![vec![0.3; 100]],
            sample_rate: 1000.0,
        };
        let label = s.paste_fitted(&clip, false).unwrap();
        assert_eq!(label, "Paste stretch");
        assert_eq!(s.doc.audio.frames(), 1000, "1000 - 200 + 200");
        // no selection: refused
        let mut s2 = state(1000);
        assert_eq!(s2.paste_fitted(&clip, false), None);
    }

    #[test]
    fn paste_mix_envelope_shows_then_applies() {
        let clip = ae::Audio {
            channels: vec![vec![1.0; 100]],
            sample_rate: 1000.0,
        };
        let mut s = state(1000);
        s.cursor = 200;
        let mut mode = EnvMode::Wave;
        assert_eq!(s.paste_mix_with_envelope(&clip, &mut mode), PasteMixOutcome::ShowingEnvelope);
        assert_eq!(mode, EnvMode::Mix);
        assert_eq!(s.doc.mix_envelope.points.len(), 2);
        assert_eq!(s.doc.mix_envelope.points[0].y, 0.5, "flat at 0.5");
        // second call mixes with the envelope at 0.5: halfway to the clipboard
        let r = s.paste_mix_with_envelope(&clip, &mut mode);
        assert_eq!(r, PasteMixOutcome::Applied(ae::Range::new(200, 300)));
        assert_eq!(mode, EnvMode::Wave);
        assert!(s.doc.mix_envelope.empty(), "the envelope is consumed");
        assert!((s.doc.audio.channels[0][200] - 0.75).abs() < 1e-5);
        assert_eq!(s.selection, ae::Range::new(200, 300));
    }

    #[test]
    fn scratch_shows_the_diagonal_then_renders() {
        let mut s = state(100);
        let mut mode = EnvMode::Wave;
        assert_eq!(s.scratch_with_envelope(&mut mode), ScratchOutcome::ShowingEnvelope);
        assert_eq!(mode, EnvMode::Scratch);
        let pts = &s.doc.scratch_envelope.points;
        assert_eq!(pts.len(), 2);
        assert_eq!((pts[0].x, pts[0].y), (0.0, 0.0));
        assert_eq!((pts[1].x, pts[1].y), (1.0, 1.0));
        // the rising diagonal renders the audio as it is (0.5 everywhere stays ~0.5)
        assert_eq!(s.scratch_with_envelope(&mut mode), ScratchOutcome::Applied);
        assert_eq!(mode, EnvMode::Wave);
        assert!(s.doc.scratch_envelope.empty());
        assert!((s.doc.audio.channels[0][50] - 0.5).abs() < 0.05);
    }

    #[test]
    fn fade_uses_the_editor_curve_over_the_selection_or_all() {
        let mut s = state(101);
        s.selection = ae::Range::new(0, 101);
        s.fade_curve = ae::Curve::Linear;
        assert_eq!(s.fade(true), EditOutcome::Applied);
        assert_eq!(s.doc.audio.channels[0][0], 0.0, "fade-in starts at silence");
        assert!((s.doc.audio.channels[0][100] - 0.5).abs() < 1e-6);
        assert_eq!(FADE_CURVES[0], (ae::Curve::Smooth, "Smooth (S-curve)"));
        assert_eq!(FADE_CURVES.len(), 4);
    }

    #[test]
    fn regions_tool_needs_a_region() {
        let mut s = state(1000);
        assert_eq!(s.regions_tool("Normalize all regions", |_| 3), None, "no regions yet");
        s.doc.markers.push(ae::Marker { start: 0, end: 100, ..Default::default() });
        let n = s.regions_tool("Normalize all regions", |d| {
            let n = audio_edit_tools::normalize_regions(d);
            n
        });
        assert_eq!(n, Some(1));
    }

    #[test]
    fn history_entries_are_newest_first_with_the_current_ticked() {
        let mut s = state(100);
        s.selection = ae::Range::new(0, 10);
        s.delete_selection();
        let entries = s.history_entries();
        assert_eq!(entries[0].0, "Delete");
        assert!(entries[0].1);
        assert_eq!(entries.last().unwrap().0, "Empty");
        assert!(!entries.last().unwrap().1);
        // jumping back restores the document
        assert!(s.jump_to_history(0));
        assert_eq!(s.doc.audio.frames(), 100);
        assert!(!s.jump_to_history(99));
    }

    #[test]
    fn tool_apply_replaces_the_document_as_one_step() {
        let mut s = state(1000);
        s.selection = ae::Range::new(100, 300);
        let mut processed = doc_with(500, 1000.0, 0.25);
        processed.title = "processed".into();
        assert!(s.tool_apply(processed, ae::Range::new(0, 9999), "Clean up"));
        assert_eq!(s.doc.audio.frames(), 500);
        assert_eq!(s.selection, ae::Range::new(0, 500), "the new selection is clamped to the audio");
        assert_eq!(s.history.label(s.history.size() as usize - 1), "Clean up");
        // undo brings the unprocessed audio back
        assert!(s.undo());
        assert_eq!(s.doc.audio.frames(), 1000);
        // refused while recording
        s.recording = true;
        assert!(!s.tool_apply(doc_with(10, 1000.0, 0.0), ae::Range::default(), "X"));
        assert_eq!(s.doc.audio.frames(), 1000);
    }

    #[test]
    fn transient_steps_and_extends() {
        let stops = frame_stops(vec![300, 100, 200, 200], vec![0, 999]);
        assert_eq!(stops, vec![100, 200, 300], "attacks win over the fallback, sorted and deduped");
        let fallback = frame_stops(vec![], vec![0, 500, 100, 1000]);
        assert_eq!(fallback, vec![0, 100, 500, 1000]);
        assert_eq!(transient_step(&stops, 100, 1), Some(200));
        assert_eq!(transient_step(&stops, 100, -1), None);
        assert_eq!(transient_step(&stops, 150, -1), Some(100));
        // extend from nothing, then grow the far edge
        let r = transient_extend(ae::Range::default(), 100, &stops, 1);
        assert_eq!(r, ae::Range::new(100, 200));
        let r = transient_extend(r, 999, &stops, 1);
        assert_eq!(r, ae::Range::new(100, 300));
        let r = transient_extend(r, 999, &stops, -1);
        assert_eq!(r, ae::Range::new(100, 300), "no stop before the start: unchanged");
    }

    #[test]
    fn move_to_transient_walks_attacks_and_scrolls() {
        let mut s = state(10000);
        s.cursor = 0;
        let attacks = [0.1, 0.5, 2.0]; // seconds at 1000 Hz sample rate
        let view = View::new(0.0, 10.0);
        let (m, v) = move_to_transient(&mut s, view, 100, &attacks, 1, false);
        assert_eq!(m, TransientMove::Moved { shown: 100 });
        assert_eq!(s.cursor, 100);
        assert_eq!(v, view, "still in view: no scroll");
        // walk to the far attack: it falls outside the 100 px * 10 fpp window
        let (m, v) = move_to_transient(&mut s, v, 100, &attacks, 1, false);
        assert_eq!(m, TransientMove::Moved { shown: 500 });
        let (m, v) = move_to_transient(&mut s, v, 100, &attacks, 1, false);
        assert_eq!(m, TransientMove::Moved { shown: 2000 });
        assert_eq!(v.start, 1500.0, "centred: 2000 - 100*10/2");
        // at the last attack: handled, unchanged
        let (m, _) = move_to_transient(&mut s, v, 100, &attacks, 1, false);
        assert_eq!(m, TransientMove::AtStop);
        assert_eq!(s.cursor, 2000);
    }

    #[test]
    fn move_to_transient_falls_back_to_markers_and_extends_the_selection() {
        let mut s = state(10000);
        s.doc.markers.push(ae::Marker { start: 1000, end: 1500, ..Default::default() });
        s.doc.markers.push(ae::Marker { start: 3000, end: 3000, ..Default::default() });
        s.cursor = 0;
        let view = View::new(0.0, 100.0);
        // no attacks: stops are 0, 10000 and the marker/region edges
        let (m, _) = move_to_transient(&mut s, view, 100, &[], 1, false);
        assert_eq!(m, TransientMove::Moved { shown: 1000 });
        // Shift: extend backward from the new cursor position across the selection edge
        s.selection = ae::Range::new(1500, 3000);
        s.cursor = 1500;
        let (m, _) = move_to_transient(&mut s, view, 100, &[], -1, true);
        assert_eq!(m, TransientMove::Moved { shown: 1000 });
        assert_eq!(s.selection, ae::Range::new(1000, 3000));
        // no audio at all
        let mut empty = EditState::new(ae::Document::new());
        let (m, _) = move_to_transient(&mut empty, view, 100, &[], 1, false);
        assert_eq!(m, TransientMove::NoAudio);
    }
}
