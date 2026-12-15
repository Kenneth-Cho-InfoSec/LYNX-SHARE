//! Port of the pure-logic surface of `src/core/PolyEdit.{h,cpp}`: "Edit notes (polyphonic)" (round 190lk /
//! 190lo) — per-note editing of chords and polyphonic audio clips.
//!
//! Ported: the saved model itself (`Edit`, `Note`, `Model`), the pitch-track split (`pitchParts` /
//! `pitchCurveOf`: the Newtone-style drift and modulation scales plus a drawn curve), the engine note
//! order (`analysisIndex` / `activeNotes`), the "LXPE" saved form (`write` / `parse`, versions 1 and 2),
//! `stateKey` and `sameNotes`.
//!
//! Not ported (absent, not stubbed): everything that needs PitchNet's polyphonic engine and
//! `SampleData`, neither of which has a port this crate may use — `analyse`, `toAnalysis`, `render`,
//! `renderNote` and `prepareMasks`. The render cache and the prepared-analysis store policies
//! themselves are ported below as the generic `RenderCache` / `PreparedStore` local views (the
//! C++ `renderedFor`/`remember`/`keepPrepared`/`takePrepared` over `SampleData` / `Analysis`
//! payloads); the audio/analysis objects they would hold stay with those types.

use std::collections::BTreeMap;

/// Round 190lo: how notes are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detector {
    /// PitchNet's harmonic-sum detector and note filter (with Basic Pitch's posteriorgram as evidence when given).
    Harmonic,
    /// PitchNet's Basic Pitch-guided detector everywhere (needs evidence).
    Guided,
    /// Harmonic, then the guided detector in the regions where Basic Pitch hears notes the harmonic one missed.
    Fallback,
}

/// Round 190lo: the options `analyse` is called with (the engine side is not ported here).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalyseOptions {
    pub detector: Detector,
    /// Keep the rejected candidates (`Note::active == false`) for note assignment.
    pub keep_candidates: bool,
    /// …those the note filter gave at least this probability, 0.1 s or longer.
    pub candidate_floor: f32,
    /// Split notes at slow re-attacks (pads, strings: the same pitch in the next chord).
    pub slow_reattacks: bool,
    /// With evidence: a candidate the filter nearly took and Basic Pitch hears becomes a note.
    pub rescue_heard: bool,
}

impl Default for AnalyseOptions {
    fn default() -> Self {
        Self { detector: Detector::Fallback, keep_candidates: true, candidate_floor: 0.1, slow_reattacks: true, rescue_heard: true }
    }
}

/// One note's edit (PitchNet's NoteEdit; round 190lo: the pitch curve as Melodyne's / Newtone's
/// modulation and drift scales plus a drawn curve).
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Pitch offset (whole semitones from the UI; cents with Alt).
    pub semitones: f32,
    /// Level.
    pub gain_db: f32,
    pub move_seconds: f64,
    /// Length ratio 0.25 .. 4 (the attack keeps its speed).
    pub stretch: f32,
    pub mute: bool,
    /// The note's own pitch movement, split as in Newtone's natural engine (round 190li): the drift
    /// (the slow wander around the note's centre, below ~3 Hz) and the modulation (vibrato, the rest),
    /// each scaled 0 .. 2 (1 = as played, 0 = flat).
    pub modulation: f32,
    pub drift: f32,
    /// A drawn pitch curve, semitones per analysis frame from the note's first frame (empty = none).
    pub curve: Vec<f32>,
}

impl Default for Edit {
    fn default() -> Self {
        Self { semitones: 0.0, gain_db: 0.0, move_seconds: 0.0, stretch: 1.0, mute: false, modulation: 1.0, drift: 1.0, curve: Vec::new() }
    }
}

impl Edit {
    pub fn pitch_moves(&self) -> bool {
        self.modulation != 1.0 || self.drift != 1.0 || self.curve.iter().any(|&v| v != 0.0)
    }
    pub fn identity(&self) -> bool {
        !self.mute && self.semitones == 0.0 && self.gain_db == 0.0 && self.move_seconds == 0.0 && self.stretch == 1.0 && !self.pitch_moves()
    }
}

/// One analysed note (an active note of PitchNet's analysis). Frames are analysis hops.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub start_frame: i32,
    /// Inclusive.
    pub end_frame: i32,
    /// Hz per frame, startFrame..endFrame.
    pub f0: Vec<f32>,
    pub inharmonicity: f32,
    pub energy: f64,
    pub probability: f32,
    /// False = a candidate the note filter rejected (an overtone, a ghost, or a note it missed):
    /// drawn faint, and the user can make it a note ("note assignment", as Melodyne's). True for
    /// every note of a round-190lk (version 1) blob.
    pub active: bool,
}

impl Default for Note {
    fn default() -> Self {
        Self { start_frame: 0, end_frame: 0, f0: Vec::new(), inharmonicity: 0.0, energy: 0.0, probability: 1.0, active: true }
    }
}

impl Note {
    /// Clamped to the note's frames.
    pub fn f0_at(&self, frame: i32) -> f32 {
        if self.f0.is_empty() {
            return 0.0;
        }
        let idx = (frame - self.start_frame).clamp(0, self.f0.len() as i32 - 1);
        self.f0[idx as usize]
    }

    /// The note's pitch (MIDI, fractional): the median of its voiced f0.
    pub fn median_midi(&self) -> f32 {
        let mut v: Vec<f32> = self.f0.iter().copied().filter(|&f| f > 0.0).collect();
        if v.is_empty() {
            return 0.0;
        }
        let mid = v.len() / 2;
        // std::nth_element's element at size()/2 (every value here is > 0, so the order is total)
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        69.0f32 + 12.0f32 * (v[mid] / 440.0f32).log2()
    }
}

/// The analysed notes and the edits, in the compact binary form saved with the project ("LXPE").
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub sample_rate: f64,
    /// The source's length when it was analysed (another length: analyse again).
    pub frames: i64,
    pub fft_size: i32,
    pub hop: i32,
    /// Basic Pitch's posteriorgram was used by the note filter.
    pub evidence: bool,
    /// Sorted by start.
    pub notes: Vec<Note>,
    /// Note index -> edit (identity edits are not kept).
    pub edits: BTreeMap<i32, Edit>,
    /// Edited notes take their part of what no note owns (PitchNet's Lab default).
    pub take_background: bool,
    /// A moved note's copy joins what stays by level, not by a complex sum that partly cancels in the
    /// bins it shares (third_party/pitchnet-poly `Params::overlapAwareMoves`); false for round-190lk blobs.
    pub overlap_aware_moves: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            sample_rate: 0.0,
            frames: 0,
            fft_size: 4096,
            hop: 512,
            evidence: false,
            notes: Vec::new(),
            edits: BTreeMap::new(),
            take_background: true,
            overlap_aware_moves: true,
        }
    }
}

impl Model {
    pub fn edited(&self) -> bool {
        self.edits.iter().any(|(&k, e)| {
            k >= 0 && (k as usize) < self.notes.len() && self.notes[k as usize].active && !e.identity()
        })
    }
    pub fn frame_seconds(&self) -> f64 {
        if self.sample_rate > 0.0 {
            self.hop as f64 / self.sample_rate
        } else {
            0.0
        }
    }
}

/// The index of model note `k` in `toAnalysis()`'s object (the engine wants the active notes first;
/// candidates follow), -1 when out of range. Changing a note's `active` changes the mapping.
pub fn analysis_index(m: &Model, k: i32) -> i32 {
    if k < 0 || k as usize >= m.notes.len() {
        return -1;
    }
    let mut before = 0i32;
    let mut active = 0i32;
    for (i, n) in m.notes.iter().enumerate() {
        if n.active {
            active += 1;
        }
        if (i as i32) < k && n.active == m.notes[k as usize].active {
            before += 1;
        }
    }
    if m.notes[k as usize].active {
        before
    } else {
        active + before
    }
}

/// The active notes' indices, in order (the identity of an analysis object: same list = the same masks).
pub fn active_notes(m: &Model) -> Vec<i32> {
    m.notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.active)
        .map(|(i, _)| i as i32)
        .collect()
}

/// A note's pitch track split for the modulation / drift scales: per frame of the note, the centre
/// (MIDI), the drift (slow wander around it, semitones) and the modulation (the rest).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PitchParts {
    pub centre: f32,
    pub drift: Vec<f32>,
    pub modulation: Vec<f32>,
}

/// Two passes of a centred moving average of `width` frames (190li's drift filter), over the voiced frames.
fn smoothed(x: &[f32], width: i32) -> Vec<f32> {
    let pass = |input: &[f32]| -> Vec<f32> {
        let h = (width / 2).max(0) as usize;
        let mut o = vec![0.0f32; input.len()];
        for i in 0..input.len() {
            let lo = i.saturating_sub(h);
            let hi = (i + h).min(input.len() - 1);
            let mut sum = 0.0f64;
            let mut n = 0i32;
            for v in &input[lo..=hi] {
                sum += *v as f64;
                n += 1;
            }
            o[i] = (sum / n.max(1) as f64) as f32;
        }
        o
    };
    pass(&pass(x))
}

pub fn pitch_parts(n: &Note, frame_seconds: f64) -> PitchParts {
    let mut out = PitchParts::default();
    out.centre = n.median_midi();
    if n.f0.is_empty() || frame_seconds <= 0.0 {
        return out;
    }
    let dev: Vec<f32> = n
        .f0
        .iter()
        .map(|&f| if f > 0.0 { 69.0f32 + 12.0f32 * (f / 440.0f32).log2() - out.centre } else { 0.0 })
        .collect();
    // drift: 2 x 180 ms (a 5.5 Hz vibrato's period: it is removed); modulation: the rest after
    // 2 x 35 ms (the frame-to-frame noise of the pitch track stays as it is, it is not scaled)
    let slow = smoothed(&dev, ((0.18 / frame_seconds).round() as i32).max(1));
    let fine = smoothed(&dev, ((0.035 / frame_seconds).round() as i32).max(1));
    out.drift = slow.clone();
    out.modulation = fine.iter().zip(&slow).map(|(f, s)| f - s).collect();
    out
}

/// The per-frame pitch offset (semitones, without `Edit::semitones`) the engine applies for `edit` on
/// `note`; empty = none.
pub fn pitch_curve_of(n: &Note, e: &Edit, frame_seconds: f64) -> Vec<f32> {
    if !e.pitch_moves() || n.f0.is_empty() {
        return Vec::new();
    }
    let mut c = vec![0.0f32; n.f0.len()];
    if e.modulation != 1.0 || e.drift != 1.0 {
        let parts = pitch_parts(n, frame_seconds);
        for i in 0..c.len() {
            c[i] = (e.drift - 1.0) * parts.drift[i] + (e.modulation - 1.0) * parts.modulation[i];
        }
    }
    for i in 0..c.len().min(e.curve.len()) {
        c[i] += e.curve[i];
    }
    c
}

// ------------------------------------------------------------------------------------------------- evidence helpers
//
// The round-190lo helpers `analyse` applies to the detector's notes when Basic Pitch's posteriorgram is given
// (C++ anonymous-namespace helpers in PolyEdit.cpp). They are pure logic over this crate's `Note` and PitchNet's
// plain `NoteEvidence` data (third_party/pitchnet-poly/PolyEngine.h), so they port without the PitchNet engine;
// `analyse` itself (which drives the engine) stays absent, as documented at the top of this file.

/// PitchNet's `NoteEvidence`: Basic Pitch's posteriorgram as evidence for the note filter / guided detector
/// (a documented local view of the plain data struct; the engine that consumes it is not ported here).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteEvidence {
    /// Seconds, ascending.
    pub frame_times: Vec<f32>,
    /// `[frames x 88]` posteriors (one band per piano key, band = midi − 21).
    pub note: Vec<f32>,
}

impl NoteEvidence {
    pub fn empty(&self) -> bool {
        self.frame_times.is_empty()
    }

    fn bands(&self) -> usize {
        if self.frame_times.is_empty() {
            0
        } else {
            self.note.len() / self.frame_times.len()
        }
    }
}

fn midi_of(f0: f32) -> f32 {
    69.0f32 + 12.0f32 * (f0 / 440.0f32).log2()
}

/// Whether `n` sounds `midi` (within `tolerance` semitones, 0.6 by default in the C++) at `frame`.
pub fn covers(n: &Note, midi: f64, frame: i32) -> bool {
    covers_with_tolerance(n, midi, frame, 0.6)
}

pub fn covers_with_tolerance(n: &Note, midi: f64, frame: i32, tolerance: f32) -> bool {
    frame >= n.start_frame
        && frame <= n.end_frame
        && n.f0_at(frame) > 0.0
        && (midi_of(n.f0_at(frame)) - midi as f32).abs() < tolerance
}

/// Round 190lo: the regions (frame ranges) where Basic Pitch hears a note no active note covers.
pub fn missed_regions(notes: &[Note], ev: &NoteEvidence, frame_seconds: f64, num_frames: i32) -> Vec<(i32, i32)> {
    const SURE: f32 = 0.5; // posterior of a sounding note
    const MIN_SECONDS: f64 = 0.25;
    const JOIN_SECONDS: f64 = 0.3;
    const PAD_SECONDS: f64 = 0.5;
    if frame_seconds <= 0.0 || num_frames <= 0 {
        return Vec::new();
    }
    let mut missed = vec![0u8; num_frames.max(0) as usize];
    let bands = ev.bands();
    for f in 0..ev.frame_times.len() {
        let frame = (ev.frame_times[f] as f64 / frame_seconds).round() as i32;
        if frame < 0 || frame >= num_frames {
            continue;
        }
        for b in 0..bands {
            if ev.note[f * bands + b] < SURE {
                continue;
            }
            let midi = 21.0 + b as f64;
            let hit = notes.iter().any(|n| n.active && covers(n, midi, frame));
            if !hit {
                missed[frame as usize] = 1;
            }
        }
    }
    let mut runs: Vec<(i32, i32)> = Vec::new();
    let join = (JOIN_SECONDS / frame_seconds).round() as i32;
    let min_len = (MIN_SECONDS / frame_seconds).round() as i32;
    for t in 0..num_frames {
        if missed[t as usize] == 0 {
            continue;
        }
        if !runs.is_empty() && t - runs.last().unwrap().1 <= join {
            runs.last_mut().unwrap().1 = t;
        } else {
            runs.push((t, t));
        }
    }
    let mut out: Vec<(i32, i32)> = Vec::new();
    let pad = (PAD_SECONDS / frame_seconds).round() as i32;
    for &(a, b) in &runs {
        // (count the missed frames: a few stray posteriors are not a missed note)
        let mut count = 0;
        for t in a..=b {
            count += missed[t as usize] as i32;
        }
        if count < min_len {
            continue;
        }
        let lo = (a - pad).max(0);
        let hi = (b + pad).min(num_frames - 1);
        if !out.is_empty() && lo <= out.last().unwrap().1 {
            out.last_mut().unwrap().1 = hi;
        } else {
            out.push((lo, hi));
        }
    }
    out
}

/// Basic Pitch's mean note posterior at a note's semitone over its frames (−1 = no evidence there).
pub fn support(n: &Note, ev: &NoteEvidence, frame_seconds: f64) -> f64 {
    if ev.empty() {
        return -1.0;
    }
    let bands = ev.bands();
    let band = (n.median_midi() as f64).round() as i64 - 21;
    if band < 0 || band as usize >= bands {
        return -1.0;
    }
    let mut sum = 0.0;
    let mut count = 0i32;
    for f in 0..ev.frame_times.len() {
        if ev.frame_times[f] as f64 >= n.start_frame as f64 * frame_seconds
            && ev.frame_times[f] as f64 <= n.end_frame as f64 * frame_seconds
        {
            sum += ev.note[f * bands + band as usize] as f64;
            count += 1;
        }
    }
    if count > 0 {
        sum / count as f64
    } else {
        -1.0
    }
}

/// Round 190lo: a note split at slow re-attacks (`Params::slowReattacks`) leaves pieces of one pitch end to end; a piece
/// Basic Pitch hardly hears while another piece of the chain is clearly heard is a tail the tracker carried on, not a
/// note: it becomes a candidate.
pub fn drop_unheard_pieces(active: &mut Vec<Note>, candidates: &mut Vec<Note>, ev: &NoteEvidence, frame_seconds: f64) {
    const QUIET: f64 = 0.15;
    const SHARE: f64 = 0.25;
    let medians: Vec<f32> = active.iter().map(|n| n.median_midi()).collect();
    let mut chain = vec![-1i32; active.len()];
    let mut chains = 0i32;
    for i in 0..active.len() {
        if chain[i] < 0 {
            chain[i] = chains;
            chains += 1;
        }
        for j in 0..active.len() {
            if j != i
                && chain[j] < 0
                && (active[j].start_frame - (active[i].end_frame + 1)).abs() <= 1
                && (medians[j] - medians[i]).abs() < 0.3
            {
                chain[j] = chain[i];
            }
        }
    }
    let mut heard = vec![0.0f64; active.len()];
    let mut best = vec![0.0f64; chains as usize];
    let mut pieces = vec![0i32; chains as usize];
    for i in 0..active.len() {
        heard[i] = support(&active[i], ev, frame_seconds);
        let c = chain[i] as usize;
        best[c] = best[c].max(heard[i]);
        pieces[c] += 1;
    }
    let mut kept: Vec<Note> = Vec::new();
    for (i, mut note) in std::mem::take(active).into_iter().enumerate() {
        let c = chain[i] as usize;
        if pieces[c] > 1 && heard[i] >= 0.0 && heard[i] < QUIET && heard[i] < SHARE * best[c] {
            note.active = false;
            candidates.push(note);
        } else {
            kept.push(note);
        }
    }
    *active = kept;
}

/// Round 190lo: a candidate the note filter only just rejected that Basic Pitch clearly hears is a note, unless it sits
/// an octave (or two) above a note sounding with it: octave ghosts are where both the filter and Basic Pitch are least sure.
pub fn rescue_heard_candidates(active: &mut Vec<Note>, candidates: &mut Vec<Note>, ev: &NoteEvidence, frame_seconds: f64) {
    const NEARLY_NOTE: f32 = 0.35; // note filter probability (a note from 0.5)
    const HEARD: f64 = 0.3; // Basic Pitch's mean posterior at its semitone
    const MIN_SECONDS: f64 = 0.2;
    let before = active.len();
    let mut kept: Vec<Note> = Vec::new();
    for mut c in std::mem::take(candidates) {
        let midi = c.median_midi();
        let octave_above = active[..before].iter().any(|a| {
            let overlap = a.end_frame.min(c.end_frame) - a.start_frame.max(c.start_frame);
            let up = midi - a.median_midi();
            overlap > 0 && ((up - 12.0).abs() < 0.5 || (up - 24.0).abs() < 0.5)
        });
        let doubles = active.iter().any(|a| {
            a.end_frame.min(c.end_frame) > a.start_frame.max(c.start_frame)
                && (a.median_midi() - midi).abs() < 0.6
        });
        if c.probability >= NEARLY_NOTE
            && (c.end_frame - c.start_frame) as f64 * frame_seconds >= MIN_SECONDS
            && !octave_above
            && !doubles
            && support(&c, ev, frame_seconds) >= HEARD
        {
            c.active = true;
            active.push(c);
        } else {
            kept.push(c);
        }
    }
    *candidates = kept;
}

/// A documented local view of `SampleData` holding only the fields the helpers below read (the C++ type
/// lives in `core/Instruments.h`, which has no port this crate may use): the channel buffers and the rate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleData {
    pub left: Vec<f32>,
    /// Empty for a mono sample.
    pub right: Vec<f32>,
    pub sample_rate: f64,
}

/// The mono mix of a sample: the left channel, or the average of the channels where the right is present
/// (the left repeated past its end).
pub fn mono_of(s: &SampleData) -> Vec<f32> {
    let mut m = vec![0.0f32; s.left.len()];
    if s.right.is_empty() {
        m.copy_from_slice(&s.left);
    } else {
        for i in 0..m.len() {
            let r = if i < s.right.len() { s.right[i] } else { s.left[i] };
            m[i] = 0.5 * (s.left[i] + r);
        }
    }
    m
}

/// The sample's channels (left, and right when it has one).
pub fn channels_of(s: &SampleData) -> Vec<Vec<f32>> {
    let mut c = vec![s.left.clone()];
    if !s.right.is_empty() {
        c.push(s.right.clone());
    }
    c
}

/// Whether `m` was analysed from this sample (same rate within half a hertz, same frame count, sane framing).
pub fn fits(m: &Model, s: &SampleData) -> bool {
    m.sample_rate > 0.0 && (m.sample_rate - s.sample_rate).abs() < 0.5 && m.frames == s.left.len() as i64 && m.hop > 0 && m.fft_size > 0
}

/// A documented local view of PitchNet's `NoteEdit` holding the fields `edits_of` writes (the engine that
/// consumes it is not ported here).
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEdit {
    pub semitones: f32,
    pub pitch_curve: Vec<f32>,
    pub gain_db: f32,
    pub mute: bool,
    pub time_offset_seconds: f64,
    /// Clamped to 0.25..4 by `edits_of`.
    pub stretch: f32,
    pub take_background: bool,
}

/// The model's edits in the engine's form, keyed by `analysisIndex`: out-of-range, identity and
/// candidate-note edits are dropped, the stretch is clamped to 0.25..4, and every edit takes the
/// model's `takeBackground`.
pub fn edits_of(m: &Model) -> BTreeMap<i32, NoteEdit> {
    let mut out = BTreeMap::new();
    for (&k, e) in &m.edits {
        if k < 0 || k as usize >= m.notes.len() || e.identity() || !m.notes[k as usize].active {
            continue;
        }
        let n = &m.notes[k as usize];
        out.insert(
            analysis_index(m, k),
            NoteEdit {
                pitch_curve: pitch_curve_of(n, e, m.frame_seconds()),
                semitones: e.semitones,
                gain_db: e.gain_db,
                mute: e.mute,
                time_offset_seconds: e.move_seconds,
                stretch: e.stretch.clamp(0.25, 4.0),
                take_background: m.take_background,
            },
        );
    }
    out
}

// ---- the saved form ("LXPE" + version): 1 = round 190lk; 2 = round 190lo ---------------------------

/// The blob version `write` produces.
pub const FORMAT_VERSION: u32 = 2;

// The C++ serialises with memcpy; on every target LYNX runs on that is the little-endian form below.
trait LeBytes: Copy {
    type Bytes: AsRef<[u8]>;
    fn to_le(self) -> Self::Bytes;
    fn from_le(bytes: &[u8]) -> Self;
}

macro_rules! le_bytes {
    ($t:ty, $n:literal) => {
        impl LeBytes for $t {
            type Bytes = [u8; $n];
            fn to_le(self) -> Self::Bytes {
                self.to_le_bytes()
            }
            fn from_le(bytes: &[u8]) -> Self {
                <$t>::from_le_bytes(bytes.try_into().expect("the declared byte width"))
            }
        }
    };
}
le_bytes!(u8, 1);
le_bytes!(u32, 4);
le_bytes!(i32, 4);
le_bytes!(i64, 8);
le_bytes!(f32, 4);
le_bytes!(f64, 8);

struct Out<'a> {
    b: &'a mut Vec<u8>,
}

impl Out<'_> {
    fn put<T: LeBytes>(&mut self, v: &T) {
        self.b.extend_from_slice((*v).to_le().as_ref());
    }
}

struct In<'a> {
    b: &'a [u8],
    at: usize,
    ok: bool,
}

impl<'a> In<'a> {
    fn get<T: LeBytes + Default>(&mut self) -> T {
        let size = std::mem::size_of::<T>();
        if self.at + size > self.b.len() {
            self.ok = false;
            return T::default();
        }
        let v = T::from_le(&self.b[self.at..self.at + size]);
        self.at += size;
        v
    }
}

fn fnv(b: &[u8]) -> u64 {
    let mut h = 1469598103934665603u64;
    for &c in b {
        h = (h ^ c as u64).wrapping_mul(1099511628211);
    }
    h
}

/// A short key of a blob's edit state (for stretch / precompute caches); "" for an empty blob.
pub fn state_key(blob: &[u8]) -> String {
    if blob.is_empty() {
        return String::new();
    }
    format!("pe{:016x}", fnv(blob))
}

/// Serialises `m` ("LXPE" + version 2). An empty blob = not edited in the polyphonic editor.
pub fn write(m: &Model) -> Vec<u8> {
    let mut b: Vec<u8> = vec![b'L', b'X', b'P', b'E'];
    let mut o = Out { b: &mut b };
    o.put(&FORMAT_VERSION);
    o.put(&m.sample_rate);
    o.put(&m.frames);
    o.put(&m.fft_size);
    o.put(&m.hop);
    let flags: u8 = (if m.evidence { 1 } else { 0 }) | (if m.take_background { 2 } else { 0 }) | (if m.overlap_aware_moves { 4 } else { 0 });
    o.put(&flags);
    o.put(&(m.notes.len() as u32));
    for n in &m.notes {
        o.put(&n.start_frame);
        o.put(&n.end_frame);
        o.put(&n.inharmonicity);
        o.put(&n.energy);
        o.put(&n.probability);
        o.put(&(n.active as u8)); // (version 2)
        o.put(&(n.f0.len() as u32));
        for f in &n.f0 {
            o.put(f);
        }
    }
    let edits = m.edits.values().filter(|e| !e.identity()).count() as u32;
    o.put(&edits);
    for (&k, e) in &m.edits {
        if e.identity() {
            continue;
        }
        o.put(&k);
        o.put(&e.semitones);
        o.put(&e.gain_db);
        o.put(&e.move_seconds);
        o.put(&e.stretch);
        o.put(&(e.mute as u8));
        // (version 2)
        o.put(&e.modulation);
        o.put(&e.drift);
        o.put(&(e.curve.len() as u32));
        for v in &e.curve {
            o.put(v);
        }
    }
    b
}

/// Parses a blob `write` (or round 190lk's version 1) produced; `None` when it is not one.
pub fn parse(blob: &[u8]) -> Option<Model> {
    if blob.len() < 8 || blob[0] != b'L' || blob[1] != b'X' || blob[2] != b'P' || blob[3] != b'E' {
        return None;
    }
    let mut inp = In { b: blob, at: 4, ok: true };
    let version: u32 = inp.get();
    if version < 1 || version > FORMAT_VERSION {
        return None;
    }
    let mut m = Model::default();
    m.sample_rate = inp.get();
    m.frames = inp.get();
    m.fft_size = inp.get();
    m.hop = inp.get();
    let flags: u8 = inp.get();
    m.evidence = flags & 1 != 0;
    m.take_background = flags & 2 != 0;
    m.overlap_aware_moves = flags & 4 != 0;
    let count: u32 = inp.get();
    if !inp.ok || count as usize > blob.len() {
        return None;
    }
    for _ in 0..count {
        if !inp.ok {
            break;
        }
        let mut n = Note::default();
        n.start_frame = inp.get();
        n.end_frame = inp.get();
        n.inharmonicity = inp.get();
        n.energy = inp.get();
        n.probability = inp.get();
        if version >= 2 {
            n.active = inp.get::<u8>() != 0;
        }
        let frames: u32 = inp.get();
        if !inp.ok || frames as usize * 4 > blob.len() - inp.at {
            return None;
        }
        n.f0 = (0..frames).map(|_| inp.get::<f32>()).collect();
        m.notes.push(n);
    }
    let edits: u32 = inp.get();
    for _ in 0..edits {
        if !inp.ok {
            break;
        }
        let k: i32 = inp.get();
        let mut e = Edit::default();
        e.semitones = inp.get();
        e.gain_db = inp.get();
        e.move_seconds = inp.get();
        e.stretch = inp.get();
        e.mute = inp.get::<u8>() != 0;
        if version >= 2 {
            e.modulation = inp.get();
            e.drift = inp.get();
            let points: u32 = inp.get();
            if !inp.ok || points as usize * 4 > blob.len() - inp.at {
                return None;
            }
            e.curve = (0..points).map(|_| inp.get::<f32>()).collect();
        }
        if k >= 0 && (k as usize) < m.notes.len() {
            m.edits.insert(k, e);
        }
    }
    if !inp.ok || m.fft_size <= 0 || m.hop <= 0 || m.sample_rate <= 0.0 {
        return None;
    }
    Some(m)
}

/// Two models with the same analysed notes (their `active` flags may differ: a note assignment).
pub fn same_notes(a: &Model, b: &Model) -> bool {
    if a.notes.len() != b.notes.len() {
        return false;
    }
    a.notes.iter().zip(&b.notes).all(|(x, y)| {
        x.start_frame == y.start_frame && x.end_frame == y.end_frame && x.f0 == y.f0 && x.inharmonicity == y.inharmonicity
    })
}

// ------------------------------------------------------------------------------------------------- render cache
//
// The C++ render cache (`PolyEdit.cpp`): at most 6 renders, two edit states per sample (now and
// the one before: undo), and ~400 MB in all; the newest one always stays. Most recent first;
// a lookup hit moves its entry to the front. `V` is the rendered payload (the C++ `SampleData`);
// `bytes_of` is the C++ `bytesOf` (its `(left + right) * sizeof (float)`).

pub const CACHE_ENTRIES: usize = 6;
pub const STATES_PER_KEY: usize = 2;
pub const CACHE_BYTES: usize = 400 << 20;

struct Cached<V> {
    key: String,
    state: u64,
    value: V,
}

pub struct RenderCache<V> {
    cache: Vec<Cached<V>>, // most recent first
}

impl<V> Default for RenderCache<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> RenderCache<V> {
    pub fn new() -> Self {
        Self { cache: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// The C++ `lookup`: a hit is spliced to the front (most recent).
    pub fn lookup(&mut self, key: &str, state: u64) -> Option<&V> {
        let at = self.cache.iter().position(|c| c.key == key && c.state == state)?;
        let hit = self.cache.remove(at);
        self.cache.insert(0, hit);
        Some(&self.cache[0].value)
    }

    /// The C++ `store` (also `remember`'s write path): replace any entry for
    /// the same key+state, push at the front, then evict from the back.
    pub fn store(&mut self, key: &str, state: u64, value: V, bytes_of: &dyn Fn(&V) -> usize) {
        self.cache.retain(|c| !(c.key == key && c.state == state));
        self.cache.insert(0, Cached { key: key.to_string(), state, value });
        let new_key = self.cache[0].key.clone();
        let mut same_key = 0usize;
        let mut total = 0usize;
        let mut it = 0usize;
        while it < self.cache.len() {
            let bytes = bytes_of(&self.cache[it].value);
            // `it == begin || ((key != new || ++sameKey < STATES) && total + bytes <= BYTES && distance < ENTRIES)`
            // with the C++ short-circuit order (and its `sameKey` side effect) preserved.
            let keep = it == 0
                || ((self.cache[it].key != new_key || {
                    same_key += 1;
                    same_key < STATES_PER_KEY
                }) && total + bytes <= CACHE_BYTES
                    && it < CACHE_ENTRIES);
            if !keep {
                self.cache.remove(it);
                continue;
            }
            if it == 0 && self.cache[it].key == new_key {
                same_key = 0;
            }
            total += bytes;
            it += 1;
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

// ------------------------------------------------------------------------------------------------- prepared store
//
// The C++ prepared-analysis store (`PolyEdit.cpp`): at most 4 objects / ~256 MB of masks are
// kept, the oldest go first, and the newest always stays. `V` is the analysis payload (the C++
// `polyphonic::Analysis`); `bytes_of` is `polyphonic::maskBytes`. Identity for `take` is the
// full `notes` equality of the C++ (`it->notes == model.notes`, `Note`'s defaulted `==`),
// not the looser `sameNotes`.

pub const PREPARED_ENTRIES: usize = 4;
pub const PREPARED_BYTES: usize = 256 << 20;

struct Prepared<V> {
    key: String,
    notes: Vec<Note>,
    value: V,
}

pub struct PreparedStore<V> {
    store: Vec<Prepared<V>>, // most recent first
}

impl<V> Default for PreparedStore<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> PreparedStore<V> {
    pub fn new() -> Self {
        Self { store: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    /// The C++ `keepPrepared`: drop any entry for the key, push at the front, evict the oldest.
    pub fn keep(&mut self, key: &str, notes: Vec<Note>, value: V, bytes_of: &dyn Fn(&V) -> usize) {
        self.store.retain(|p| p.key != key);
        self.store.insert(0, Prepared { key: key.to_string(), notes, value });
        let mut bytes = 0usize;
        let mut count = 0usize;
        let mut it = 0usize;
        while it < self.store.len() {
            bytes += bytes_of(&self.store[it].value);
            count += 1;
            if count > PREPARED_ENTRIES || (count > 1 && bytes > PREPARED_BYTES) {
                self.store.remove(it);
            } else {
                it += 1;
            }
        }
    }

    /// The C++ `takePrepared`: the first entry for the key is removed either way;
    /// its value comes back only when the notes are fully equal.
    pub fn take(&mut self, key: &str, notes: &[Note]) -> Option<V> {
        let at = self.store.iter().position(|p| p.key == key)?;
        let hit = self.store.remove(at);
        if hit.notes == notes {
            Some(hit.value)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.store.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32], from: usize, to: usize) -> f64 {
        let mut s = 0.0;
        for x in &v[from..to] {
            s += (*x as f64) * (*x as f64);
        }
        (s / (to - from) as f64).sqrt()
    }

    // PolyEdit190lkTests.inc `polyedit190lk_saved_model_round_trip`
    #[test]
    fn saved_model_round_trip() {
        let mut m = Model::default();
        m.sample_rate = 48000.0;
        m.frames = 123456;
        m.evidence = true;
        m.take_background = false;
        let mut a = Note::default();
        a.start_frame = 3;
        a.end_frame = 5;
        a.f0 = vec![261.6, 261.7, 261.5];
        a.inharmonicity = 1.5e-4;
        a.energy = 2.5;
        a.probability = 0.9;
        m.notes = vec![a.clone(), a];
        m.notes[1].f0 = vec![330.0];
        m.notes[1].start_frame = 9;
        m.notes[1].end_frame = 9;
        m.edits.insert(1, Edit { semitones: -1.0, gain_db: -6.0, move_seconds: 0.125, stretch: 1.5, mute: false, ..Default::default() });
        m.edits.insert(0, Edit::default()); // (an identity edit is not kept)
        let blob = write(&m);
        assert!(blob.len() > 8 && blob[0] == b'L' && blob[3] == b'E');
        let back = parse(&blob).expect("a written model parses");
        let mut expected = m.clone();
        expected.edits.remove(&0);
        assert_eq!(back, expected);
        assert!(back.edited() && (back.notes[0].median_midi() - 60.0).abs() < 0.05);
        // broken blobs: nothing
        assert!(parse(&[]).is_none());
        assert!(parse(&[b'L', b'X', b'N', b'T', 1, 0, 0, 0]).is_none());
        let mut cut = blob.clone();
        cut.truncate(cut.len() - 7);
        assert!(parse(&cut).is_none());
        // little-endian: the version is stored low byte first, as the C++ memcpy writes it
        assert_eq!(&blob[4..8], &2u32.to_le_bytes());
        assert_eq!(&blob[8..16], &48000.0f64.to_le_bytes());
        // a different edit state, a different key; the same one, the same
        let mut m2 = m.clone();
        m2.edits.get_mut(&1).unwrap().semitones = -2.0;
        assert_ne!(state_key(&write(&m2)), state_key(&blob));
        assert_eq!(state_key(&write(&m)), state_key(&blob));
        assert!(state_key(&[]).is_empty());
        assert!(state_key(&blob).starts_with("pe") && state_key(&blob).len() == 18);
    }

    // PolyEdit190loTests.inc `pe190lo::version1Blob`: a version-1 (round 190lk) blob, byte for byte
    fn version1_blob() -> Vec<u8> {
        let mut b: Vec<u8> = vec![b'L', b'X', b'P', b'E'];
        let mut put = |v: &[u8]| b.extend_from_slice(v);
        put(&1u32.to_le_bytes());
        put(&48000.0f64.to_le_bytes());
        put(&96000i64.to_le_bytes());
        put(&4096i32.to_le_bytes());
        put(&512i32.to_le_bytes());
        put(&3u8.to_le_bytes());
        put(&1u32.to_le_bytes());
        put(&10i32.to_le_bytes());
        put(&12i32.to_le_bytes());
        put(&0.0f32.to_le_bytes());
        put(&1.0f64.to_le_bytes());
        put(&0.9f32.to_le_bytes());
        put(&3u32.to_le_bytes());
        for _ in 0..3 {
            put(&440.0f32.to_le_bytes());
        }
        put(&1u32.to_le_bytes());
        put(&0i32.to_le_bytes());
        put(&2.0f32.to_le_bytes());
        put(&(-3.0f32).to_le_bytes());
        put(&0.0f64.to_le_bytes());
        put(&1.0f32.to_le_bytes());
        put(&0u8.to_le_bytes());
        b
    }

    // PolyEdit190loTests.inc `polyedit190lo_version2_round_trip_and_version1_still_reads`
    #[test]
    fn version2_round_trip_and_version1_still_reads() {
        let mut m = Model::default();
        m.sample_rate = 44100.0;
        m.frames = 44100;
        let mut a = Note::default();
        a.start_frame = 2;
        a.end_frame = 4;
        a.f0 = vec![220.0, 220.5, 219.5];
        let mut candidate = a.clone();
        candidate.active = false;
        candidate.probability = 0.2;
        m.notes = vec![a, candidate];
        let e = Edit { modulation: 0.0, drift: 1.5, curve: vec![0.0, 0.25, 0.5], ..Default::default() };
        m.edits.insert(0, e.clone());
        let back = parse(&write(&m)).expect("a version-2 model parses");
        assert_eq!(back, m);
        assert!(back.notes[0].active && !back.notes[1].active && back.edits[&0].curve.len() == 3);
        // an edit of the pitch movement only is an edit
        assert!(!e.identity() && e.pitch_moves());
        assert!(Edit::default().identity() && !Edit::default().pitch_moves());
        let flat_curve = Edit { curve: vec![0.0, 0.0], ..Default::default() };
        assert!(flat_curve.identity());
        // round 190lk's version 1: every note is a note, the edit has no pitch movement
        let v1 = parse(&version1_blob()).expect("a version-1 blob reads");
        assert_eq!(v1.notes.len(), 1);
        assert!(v1.notes[0].active && v1.notes[0].f0.len() == 3);
        assert_eq!(v1.edits.len(), 1);
        assert_eq!(v1.edits[&0].semitones, 2.0);
        assert_eq!(v1.edits[&0].gain_db, -3.0);
        assert_eq!(v1.edits[&0].modulation, 1.0);
        assert_eq!(v1.edits[&0].drift, 1.0);
        assert!(v1.edits[&0].curve.is_empty());
        assert!(v1.overlap_aware_moves == false && v1.evidence && v1.take_background);
        // cut short: nothing
        let mut cut = write(&m);
        cut.truncate(cut.len() - 3);
        assert!(parse(&cut).is_none());
    }

    // PolyEdit190loTests.inc `polyedit190lo_candidates_come_after_the_notes_for_the_engine` (the
    // toAnalysis ordering itself needs the PitchNet engine, which is not ported here)
    #[test]
    fn candidates_come_after_the_notes_for_the_engine() {
        let mut m = Model::default();
        m.sample_rate = 44100.0;
        m.frames = 44100;
        let n = Note { f0: vec![220.0], ..Default::default() };
        m.notes = vec![n.clone(), n.clone(), n.clone(), n];
        m.notes[1].active = false;
        m.notes[3].active = false;
        assert_eq!(analysis_index(&m, 0), 0);
        assert_eq!(analysis_index(&m, 2), 1);
        assert_eq!(analysis_index(&m, 1), 2);
        assert_eq!(analysis_index(&m, 3), 3);
        assert_eq!(analysis_index(&m, -1), -1);
        assert_eq!(analysis_index(&m, 4), -1);
        assert_eq!(active_notes(&m), vec![0, 2]);
        // an edit of a candidate does nothing until it is made a note
        m.edits.insert(1, Edit { semitones: 2.0, ..Default::default() });
        assert!(!m.edited());
        m.notes[1].active = true;
        assert!(m.edited());
        assert_eq!(analysis_index(&m, 1), 1);
        assert_eq!(analysis_index(&m, 2), 2);
    }

    // PolyEdit190loTests.inc `pe190lo::wobbly` + `polyedit190lo_modulation_and_drift_split_the_pitch_track`
    fn wobbly(midi: f64, frames: i32, frame_seconds: f64, depth: f64, rise: f64) -> Note {
        let mut n = Note::default();
        n.start_frame = 0;
        n.end_frame = frames - 1;
        for i in 0..frames {
            let t = i as f64 * frame_seconds;
            let mm = midi + depth * (2.0 * std::f64::consts::PI * 5.5 * t).sin() + rise * i as f64 / frames as f64;
            n.f0.push((440.0 * 2f64.powf((mm - 69.0) / 12.0)) as f32);
        }
        n
    }

    #[test]
    fn modulation_and_drift_split_the_pitch_track() {
        let fs = 512.0 / 44100.0;
        let n = wobbly(60.0, 260, fs, 0.4, 0.6);
        let parts = pitch_parts(&n, fs);
        assert_eq!(parts.drift.len(), n.f0.len());
        assert_eq!(parts.modulation.len(), n.f0.len());
        // (away from the ends: the vibrato is in the modulation, the slow rise in the drift)
        let mod_rms = rms(&parts.modulation, 40, 220);
        assert!(mod_rms > 0.2 && mod_rms < 0.35, "modulation rms {mod_rms}");
        assert!(parts.drift[220] - parts.drift[40] > 0.3 && parts.drift[220] - parts.drift[40] < 0.5);
        // modulation 0 takes the vibrato out, drift 0 the rise; 1 / 1 is nothing
        let flat = Edit { modulation: 0.0, ..Default::default() };
        let c = pitch_curve_of(&n, &flat, fs);
        assert_eq!(c.len(), n.f0.len());
        let left: Vec<f32> = parts.modulation.iter().zip(&c).map(|(p, x)| p + x).collect();
        assert!(rms(&left, 40, 220) < 0.01);
        assert!(pitch_curve_of(&n, &Edit::default(), fs).is_empty());
        let drawn = Edit { curve: vec![1.0; 10], ..Default::default() };
        let d = pitch_curve_of(&n, &drawn, fs);
        assert_eq!(d.len(), n.f0.len());
        assert_eq!(d[5], 1.0);
        assert_eq!(d[20], 0.0);
    }

    #[test]
    fn note_accessors_and_same_notes() {
        let mut n = Note::default();
        n.start_frame = 10;
        n.f0 = vec![100.0, 200.0, 400.0];
        assert_eq!(n.f0_at(10), 100.0);
        assert_eq!(n.f0_at(0), 100.0); // clamped to the first frame
        assert_eq!(n.f0_at(99), 400.0); // clamped to the last
        assert_eq!(Note::default().f0_at(3), 0.0);
        assert_eq!(Note::default().median_midi(), 0.0);
        // unvoiced (0 Hz) frames do not vote for the median
        let mut u = Note::default();
        u.f0 = vec![0.0, 440.0, 440.0];
        assert_eq!(u.median_midi(), 69.0);

        let mut a = Model::default();
        a.notes = vec![n.clone()];
        let mut b = a.clone();
        assert!(same_notes(&a, &b));
        // active may differ (a note assignment); energy and probability are not part of "the notes"
        b.notes[0].active = false;
        b.notes[0].energy = 9.0;
        b.notes[0].probability = 0.1;
        assert!(same_notes(&a, &b));
        b.notes[0].f0[0] = 101.0;
        assert!(!same_notes(&a, &b));
        b.notes.push(n);
        assert!(!same_notes(&a, &b));
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse(&[b'L', b'X', b'P', b'E']).is_none()); // too short for a version
        assert!(parse(&[b'L', b'X', b'P', b'E', 9, 0, 0, 0]).is_none()); // a version from the future
        assert!(parse(&[b'L', b'X', b'P', b'E', 0, 0, 0, 0]).is_none()); // version 0
        // a blob whose header claims a sane version but stops: nothing
        let mut b: Vec<u8> = vec![b'L', b'X', b'P', b'E'];
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&44100.0f64.to_le_bytes());
        b.extend_from_slice(&44100i64.to_le_bytes());
        b.extend_from_slice(&(-1i32).to_le_bytes()); // fftSize <= 0 at the end
        b.extend_from_slice(&512i32.to_le_bytes());
        b.push(0);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        assert!(parse(&b).is_none());
    }

    #[test]
    fn render_cache_states_entries_and_bytes_eviction() {
        // Payloads are their own byte sizes (the C++ bytesOf over SampleData here is the test's).
        let bytes = |v: &usize| *v;
        let mut c: RenderCache<usize> = RenderCache::new();
        c.store("chord.wav", 1, 10, &bytes);
        c.store("chord.wav", 2, 20, &bytes);
        assert_eq!(c.lookup("chord.wav", 1), Some(&10));
        assert_eq!(c.lookup("chord.wav", 99), None);
        // A third state for the same key evicts the oldest of the three (two states per key);
        // the lookup above promoted state 1, so state 2 is the one that goes.
        c.store("chord.wav", 3, 30, &bytes);
        assert_eq!(c.len(), 2);
        assert_eq!(c.lookup("chord.wav", 3), Some(&30));
        assert_eq!(c.lookup("chord.wav", 1), Some(&10));
        assert_eq!(c.lookup("chord.wav", 2), None);
        // Re-storing the same key+state replaces it (the `remember` path).
        c.store("chord.wav", 2, 21, &bytes);
        assert_eq!(c.lookup("chord.wav", 2), Some(&21));
        assert_eq!(c.len(), 2);

        // At most six entries: the seventh distinct key evicts the oldest.
        let mut c: RenderCache<usize> = RenderCache::new();
        for i in 0..7u64 {
            c.store(&format!("key{i}"), 1, 10, &bytes);
        }
        assert_eq!(c.len(), CACHE_ENTRIES);
        assert_eq!(c.lookup("key0", 1), None);
        assert!(c.lookup("key6", 1).is_some());

        // A lookup hit promotes its entry to the front, sparing it the next eviction.
        let mut c: RenderCache<usize> = RenderCache::new();
        for i in 0..6u64 {
            c.store(&format!("key{i}"), 1, 10, &bytes);
        }
        assert!(c.lookup("key0", 1).is_some());
        c.store("key6", 1, 10, &bytes);
        assert!(c.lookup("key0", 1).is_some());
        assert_eq!(c.lookup("key1", 1), None);

        // The byte budget: the newest always stays, an older oversized render goes.
        let mut c: RenderCache<usize> = RenderCache::new();
        c.store("a", 1, 300_000_000, &bytes);
        c.store("b", 1, 300_000_000, &bytes);
        assert_eq!(c.len(), 1);
        assert!(c.lookup("b", 1).is_some());
        assert_eq!(c.lookup("a", 1), None);
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn prepared_store_identity_and_eviction() {
        let bytes = |v: &usize| *v;
        let note = |f0: f32| Note { f0: vec![f0], ..Note::default() };
        let mut s: PreparedStore<usize> = PreparedStore::new();
        s.keep("chord.wav", vec![note(440.0)], 10, &bytes);
        assert_eq!(s.len(), 1);
        // Full-note equality: energy differs -> taken out but not returned (the C++ `==`).
        let mut other = note(440.0);
        other.energy = 9.0;
        assert_eq!(s.take("chord.wav", &[other]), None);
        assert_eq!(s.len(), 0);
        s.keep("chord.wav", vec![note(440.0)], 11, &bytes);
        assert_eq!(s.take("chord.wav", &[note(440.0)]), Some(11));
        assert_eq!(s.take("chord.wav", &[note(440.0)]), None);
        // Keeping the same key replaces its entry.
        s.keep("k", vec![note(220.0)], 20, &bytes);
        s.keep("k", vec![note(330.0)], 21, &bytes);
        assert_eq!(s.len(), 1);
        assert_eq!(s.take("k", &[note(330.0)]), Some(21));

        // At most four objects, oldest first out.
        let mut s: PreparedStore<usize> = PreparedStore::new();
        for i in 0..5 {
            s.keep(&format!("k{i}"), vec![note(i as f32)], 10, &bytes);
        }
        assert_eq!(s.len(), PREPARED_ENTRIES);
        assert_eq!(s.take("k0", &[note(0.0)]), None);
        assert_eq!(s.take("k4", &[note(4.0)]), Some(10));

        // The byte budget keeps the newest even when it alone exceeds it.
        let mut s: PreparedStore<usize> = PreparedStore::new();
        s.keep("big", vec![note(1.0)], 300_000_000, &bytes);
        assert_eq!(s.len(), 1);
        s.keep("big2", vec![note(2.0)], 300_000_000, &bytes);
        assert_eq!(s.len(), 1);
        assert_eq!(s.take("big2", &[note(2.0)]), Some(300_000_000));
        s.clear();
        assert!(s.is_empty());
    }

    // ---- round 190lo evidence helpers (PolyEdit.cpp's missedRegions / support / dropUnheardPieces /
    // rescueHeardCandidates), hand-derived from that law: the C++ tests reach them only through analyse()
    // with the PitchNet engine, which is not ported here.

    fn const_note(midi: f32, start: i32, end: i32, probability: f32) -> Note {
        let f = 440.0f32 * 2f32.powf((midi - 69.0) / 12.0);
        Note { start_frame: start, end_frame: end, f0: vec![f; (end - start + 1).max(0) as usize], probability, ..Note::default() }
    }

    // 88 bands at `frame_seconds` spacing; `bands` sets (band, first frame, end frame inclusive, value).
    fn evidence(frame_seconds: f32, frames: i32, bands: &[(usize, i32, i32, f32)]) -> NoteEvidence {
        let mut ev = NoteEvidence { frame_times: (0..frames).map(|f| f as f32 * frame_seconds).collect(), note: vec![0.0; frames as usize * 88] };
        for &(b, lo, hi, v) in bands {
            for f in lo..=hi {
                ev.note[f as usize * 88 + b] = v;
            }
        }
        ev
    }

    #[test]
    fn covers_and_support() {
        let n = const_note(60.0, 0, 9, 0.9);
        assert!(covers(&n, 60.0, 5));
        assert!(!covers(&n, 61.0, 5));
        assert!(!covers(&n, 60.0, 10));
        let unvoiced = Note { f0: vec![0.0; 10], ..const_note(60.0, 0, 9, 0.9) };
        assert!(!covers(&unvoiced, 60.0, 5));
        // band 39 = midi 60; frames at 0, .25, .5, .75 (exact in binary floating point)
        let mut ev = evidence(0.25, 4, &[(39, 0, 3, 0.0)]);
        ev.note[0 * 88 + 39] = 0.9;
        ev.note[1 * 88 + 39] = 0.3;
        ev.note[2 * 88 + 39] = 0.6;
        ev.note[3 * 88 + 39] = 1.0;
        let n = const_note(60.0, 0, 2, 0.9); // its frames cover t = 0, .25, .5 only
        assert!((support(&n, &ev, 0.25) - 0.6).abs() < 1e-6);
        assert_eq!(support(&const_note(61.0, 0, 2, 0.9), &ev, 0.25), 0.0); // band 40 is silent
        assert_eq!(support(&n, &NoteEvidence::default(), 0.25), -1.0);
    }

    #[test]
    fn missed_regions_match_the_cpp_law() {
        // fs = 0.25: join = round(0.3/0.25) = 1, minLen = round(0.25/0.25) = 1, pad = round(0.5/0.25) = 2
        let active = vec![const_note(60.0, 0, 9, 0.9)];
        let ev = evidence(0.25, 20, &[(39, 0, 19, 0.9), (43, 12, 15, 0.9), (48, 0, 0, 0.9)]);
        // midi 60 is covered on 0..9 and missed 10..19; midi 69 is a stray at frame 0
        assert_eq!(missed_regions(&active, &ev, 0.25, 20), vec![(0, 2), (8, 19)]);
        // fs = 0.01: join = 30, minLen = 25, pad = 50 — three stray frames are not a missed note
        let ev = evidence(0.01, 100, &[(48, 40, 42, 0.9)]);
        assert!(missed_regions(&[], &ev, 0.01, 100).is_empty());
        let ev = evidence(0.01, 100, &[(48, 10, 49, 0.9)]);
        assert_eq!(missed_regions(&[], &ev, 0.01, 100), vec![(0, 99)]);
        assert!(missed_regions(&[], &NoteEvidence::default(), 0.01, 100).is_empty());
    }

    #[test]
    fn drop_unheard_pieces_demotes_the_quiet_tail() {
        // A (midi 60, frames 0..39) clearly heard, B (its continuation, 40..79) hardly: B becomes a candidate.
        // C (midi 67, alone) is quiet but unchained, so it stays.
        let ev = evidence(0.25, 80, &[(39, 0, 39, 0.8), (39, 40, 79, 0.05)]);
        let mut active = vec![const_note(60.0, 0, 39, 0.9), const_note(60.0, 40, 79, 0.9), const_note(67.0, 0, 39, 0.9)];
        let mut candidates = Vec::new();
        drop_unheard_pieces(&mut active, &mut candidates, &ev, 0.25);
        assert_eq!(active.len(), 2);
        assert_eq!((active[0].start_frame, active[1].start_frame), (0, 0));
        assert_eq!(candidates.len(), 1);
        assert_eq!((candidates[0].start_frame, candidates[0].end_frame), (40, 79));
        assert!(!candidates[0].active);
        // no evidence: support is -1 everywhere, nothing is dropped
        let mut active2 = vec![const_note(60.0, 0, 39, 0.9), const_note(60.0, 40, 79, 0.9)];
        let mut cand2 = Vec::new();
        drop_unheard_pieces(&mut active2, &mut cand2, &NoteEvidence::default(), 0.25);
        assert_eq!((active2.len(), cand2.len()), (2, 0));
    }

    #[test]
    fn rescue_heard_candidates_rules() {
        // fs = 0.25, 40 evidence frames. Active: midi 60. Candidates by band (midi - 21):
        // 64 (band 43, posterior .9, p .4) rescued; 72 (band 51, .9, p .4) is an octave above 60: held back;
        // 65 (band 44, .9, p .2) below the note filter's nearly-note 0.35: held back;
        // 67 (band 46, .9, p .4) but one frame long (0 s < 0.2): held back;
        // 69 (band 48, .1, p .4) not clearly heard: held back.
        let ev = evidence(0.25, 40, &[(43, 0, 19, 0.9), (51, 0, 19, 0.9), (44, 0, 19, 0.9), (46, 0, 19, 0.9), (48, 0, 19, 0.1)]);
        let mut active = vec![const_note(60.0, 0, 39, 0.9)];
        let mut candidates = vec![
            const_note(64.0, 0, 19, 0.4),
            const_note(72.0, 0, 19, 0.4),
            const_note(65.0, 0, 19, 0.2),
            const_note(67.0, 0, 0, 0.4),
            const_note(69.0, 0, 19, 0.4),
        ];
        for c in &mut candidates {
            c.active = false;
        }
        rescue_heard_candidates(&mut active, &mut candidates, &ev, 0.25);
        assert_eq!(active.len(), 2);
        assert!(active[1].active);
        assert!((active[1].median_midi() - 64.0).abs() < 0.01);
        let left: Vec<i32> = candidates.iter().map(|c| c.median_midi().round() as i32).collect();
        assert_eq!(left, vec![72, 65, 67, 69]);
        assert!(candidates.iter().all(|c| !c.active));
    }

    #[test]
    fn mono_channels_fits_and_edits_of() {
        let mono = SampleData { left: vec![1.0, 2.0, 3.0], right: Vec::new(), sample_rate: 48000.0 };
        assert_eq!(mono_of(&mono), vec![1.0, 2.0, 3.0]);
        assert_eq!(channels_of(&mono), vec![vec![1.0, 2.0, 3.0]]);
        // a short right channel repeats the left past its end
        let stereo = SampleData { left: vec![1.0, 2.0, 3.0], right: vec![10.0, 20.0], sample_rate: 48000.0 };
        assert_eq!(mono_of(&stereo), vec![5.5, 11.0, 3.0]);
        assert_eq!(channels_of(&stereo).len(), 2);

        let mut m = Model { sample_rate: 48000.0, frames: 3, ..Model::default() };
        assert!(fits(&m, &mono));
        assert!(fits(&m, &SampleData { sample_rate: 48000.4, ..mono.clone() }));
        assert!(!fits(&m, &SampleData { sample_rate: 48000.6, ..mono.clone() }));
        assert!(!fits(&m, &SampleData { left: vec![1.0], ..mono.clone() }));
        m.hop = 0;
        assert!(!fits(&m, &mono));

        // editsOf: out-of-range / identity / candidate edits go, the stretch clamps, keys are analysis indices
        let mut m = Model { sample_rate: 48000.0, frames: 3, take_background: false, ..Model::default() };
        let mut cand = const_note(64.0, 0, 2, 0.3);
        cand.active = false;
        m.notes = vec![const_note(60.0, 0, 2, 0.9), cand, const_note(67.0, 0, 2, 0.9)];
        let e = Edit { semitones: 2.0, gain_db: -3.0, move_seconds: 0.125, stretch: 5.0, modulation: 0.5, ..Default::default() };
        m.edits.insert(0, e.clone());
        m.edits.insert(1, Edit { semitones: 1.0, ..Default::default() }); // on a candidate
        m.edits.insert(2, Edit::default()); // identity
        m.edits.insert(9, Edit { semitones: 1.0, ..Default::default() }); // out of range
        let out = edits_of(&m);
        assert_eq!(out.len(), 1);
        let got = &out[&0]; // analysisIndex of the first active note
        assert_eq!(got.semitones, 2.0);
        assert_eq!(got.gain_db, -3.0);
        assert_eq!(got.time_offset_seconds, 0.125);
        assert_eq!(got.stretch, 4.0);
        assert!(!got.take_background);
        assert_eq!(got.pitch_curve, pitch_curve_of(&m.notes[0], &e, m.frame_seconds()));
    }
}
