//! Port of `src/core/AudioToMidi.h` / `AudioToMidi.cpp`: window stitching, resampling to the model rate, Basic
//! Pitch's note creation, melody decoding, pitch bends, the drum detector, and the Song-writing half
//! (`clipFrames`, `canPlayNotes`, `addPattern`, `addClipPattern`).

use std::collections::BinaryHeap;

use crate::audio_edit::resample_channel_stop;
use crate::fft::Fft;
use lynx_core::notecurves::{NoteCurveLane, NoteCurvePoint, NoteCurves};
use lynx_core::song::{
    ChannelDef, Clip, ClipKind, InstrumentKind, Note as SongNote, PlaylistTrack, TICKS_PER_STEP,
};
use lynx_core::song::pattern::Pattern;

pub const MODEL_RATE: f64 = 22050.0;
pub const WINDOW_SAMPLES: i32 = 43844; // 2 s minus one hop: the graph's fixed input
pub const HOP: i32 = 256; // model frames are 256 samples apart
pub const OVERLAP_FRAMES: i32 = 30;
pub const OVERLAP_SAMPLES: i32 = OVERLAP_FRAMES * HOP;
pub const WINDOW_STRIDE: i32 = WINDOW_SAMPLES - OVERLAP_SAMPLES;
pub const KEYS: i32 = 88; // A0 (MIDI 21) .. C8 (108)
pub const LOWEST_KEY: i32 = 21;
pub const CONTOUR_BINS: i32 = 264; // 3 bins per semitone from A0
pub const CONTOUR_PER_KEY: i32 = 3;

pub const KICK_KEY: i32 = 36;
pub const SNARE_KEY: i32 = 38;
pub const HAT_KEY: i32 = 42;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Melody,
    Harmony,
    Drums,
}

/// A note's pitch bend: from `seconds` after the note's start it sounds `cents` off its key.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Bend {
    pub seconds: f64,
    pub cents: f32,
}

/// A found note, in seconds of the analysed audio.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub key: i32,
    pub velocity: f32,
    pub bends: Vec<Bend>,
}

/// The model's outputs over the whole audio, frame-major.
#[derive(Clone, Default)]
pub struct Posteriorgram {
    pub frames: i32,
    pub note: Vec<f32>,
    pub onset: Vec<f32>,
    pub contour: Vec<f32>,
}

pub fn num_windows(samples: i64) -> i32 {
    let padded = samples + OVERLAP_SAMPLES as i64 / 2;
    1.max((padded + WINDOW_STRIDE as i64 - 1) / WINDOW_STRIDE as i64) as i32
}

/// Runs `model` over 22.05 kHz mono audio and stitches its windows into one posteriorgram, frame k at sample k * hop.
pub fn run_model(
    mono: &[f32],
    frames_per_window: i32,
    mut model: impl FnMut(&[f32], &mut [f32], &mut [f32]) -> bool,
    progress: Option<&dyn Fn(f64)>,
    out: &mut Posteriorgram,
) -> bool {
    let frames = frames_per_window as usize;
    run_model_batched(
        mono,
        frames_per_window,
        1,
        false,
        |input, _count, note, onset, _contour| model(&input[..WINDOW_SAMPLES as usize], &mut note[..frames * KEYS as usize], &mut onset[..frames * KEYS as usize]),
        progress,
        out,
    )
}

/// The same with up to `batch` windows per model call and optional contour output.
#[allow(clippy::too_many_arguments)]
pub fn run_model_batched(
    mono: &[f32],
    frames_per_window: i32,
    batch: i32,
    with_contour: bool,
    mut model: impl FnMut(&[f32], i32, &mut [f32], &mut [f32], Option<&mut [f32]>) -> bool,
    progress: Option<&dyn Fn(f64)>,
    out: &mut Posteriorgram,
) -> bool {
    let samples = mono.len() as i64;
    let windows = num_windows(samples);
    let keep = frames_per_window - OVERLAP_FRAMES; // the frames of a window that are kept
    let batch = batch.clamp(1, 16) as usize;
    out.frames = 1.max((samples + HOP as i64 - 1) / HOP as i64) as i32;
    let keys = KEYS as usize;
    out.note = vec![0.0f32; out.frames as usize * keys];
    out.onset = vec![0.0f32; out.frames as usize * keys];
    out.contour = if with_contour {
        vec![0.0f32; out.frames as usize * CONTOUR_BINS as usize]
    } else {
        Vec::new()
    };
    if keep <= 0 {
        return false;
    }
    let fw = frames_per_window as usize;
    let per_window = fw * keys;
    let per_contour = fw * CONTOUR_BINS as usize;
    let mut input = vec![0.0f32; WINDOW_SAMPLES as usize * batch];
    let mut note = vec![0.0f32; per_window * batch];
    let mut onset = vec![0.0f32; note.len()];
    let mut contour = vec![0.0f32; if with_contour { per_contour * batch } else { 0 }];

    let mut first = 0i32;
    while first < windows {
        let count = batch.min((windows - first) as usize) as i32;
        for j in 0..count as usize {
            // window w starts half an overlap before sample w * stride
            let from = (first as i64 + j as i64) * WINDOW_STRIDE as i64 - OVERLAP_SAMPLES as i64 / 2;
            let dest = &mut input[j * WINDOW_SAMPLES as usize..(j + 1) * WINDOW_SAMPLES as usize];
            for i in 0..WINDOW_SAMPLES as i64 {
                let s = from + i;
                dest[i as usize] = if s >= 0 && s < samples { mono[s as usize] } else { 0.0 };
            }
        }
        let contour_arg = if with_contour {
            Some(&mut contour[..per_contour * count as usize])
        } else {
            None
        };
        if !model(
            &input[..WINDOW_SAMPLES as usize * count as usize],
            count,
            &mut note[..per_window * count as usize],
            &mut onset[..per_window * count as usize],
            contour_arg,
        ) {
            return false;
        }
        for j in 0..count as usize {
            let w = first as i64 + j as i64;
            // every output frame k from the window whose kept part holds it: an exact time grid
            let first_sample = w * WINDOW_STRIDE as i64;
            let last_sample = if w + 1 < windows as i64 {
                first_sample + WINDOW_STRIDE as i64
            } else {
                samples + HOP as i64
            };
            let mut k = (first_sample + HOP as i64 - 1) / HOP as i64;
            while (k * HOP as i64) < last_sample && k < out.frames as i64 {
                let local = (OVERLAP_FRAMES as i64 / 2
                    + ((k * HOP as i64 - first_sample) as f64 / HOP as f64).round() as i64)
                    .clamp(0, fw as i64 - 1) as usize;
                out.note[k as usize * keys..k as usize * keys + keys]
                    .copy_from_slice(&note[j * per_window + local * keys..j * per_window + local * keys + keys]);
                out.onset[k as usize * keys..k as usize * keys + keys]
                    .copy_from_slice(&onset[j * per_window + local * keys..j * per_window + local * keys + keys]);
                if with_contour {
                    out.contour[k as usize * CONTOUR_BINS as usize..k as usize * CONTOUR_BINS as usize + CONTOUR_BINS as usize]
                        .copy_from_slice(&contour[j * per_contour + local * CONTOUR_BINS as usize..j * per_contour + local * CONTOUR_BINS as usize + CONTOUR_BINS as usize]);
                }
                k += 1;
            }
        }
        if let Some(progress) = progress {
            progress((first + count) as f64 / windows as f64);
        }
        first += count;
    }
    true
}

// --- resampling to the model rate ---------------------------------------------------------------------------------

fn sinc_of(x: f64) -> f64 {
    if x.abs() < 1.0e-9 {
        return 1.0;
    }
    let px = 3.141592653589793 * x;
    px.sin() / px
}
fn blackman_of(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    let t = (x + 1.0) * 0.5;
    0.42 - 0.5 * (2.0 * 3.141592653589793 * t).cos() + 0.08 * (4.0 * 3.141592653589793 * t).cos()
}
fn gcd_of(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

/// The audio at the model's 22.05 kHz (the ported `audioedit::resampleChannel` with a polyphase table when the rates
/// are whole numbers).
pub fn to_model_rate(mono: &[f32], rate: f64, stop: Option<&dyn Fn() -> bool>) -> Vec<f32> {
    let n = mono.len() as i64;
    if n == 0 || !(rate > 0.0) {
        return Vec::new();
    }
    let out_frames = 1.max((n as f64 * MODEL_RATE / rate).round() as i64);
    if (rate - MODEL_RATE).abs() < 1.0 {
        return mono.to_vec();
    }
    let whole = rate.round() as i64;
    let g = gcd_of(MODEL_RATE as i64, whole);
    let up = MODEL_RATE as i64 / g;
    let down = whole / g; // input frames per output frame = down / up
    let no_stop = || false;
    let stop_ref: &dyn Fn() -> bool = stop.unwrap_or(&no_stop);
    if (whole as f64 - rate).abs() > 1.0e-9 || up > 4096 {
        return resample_channel_stop(mono, out_frames, stop_ref);
    }
    let step = down as f64 / up as f64;
    let cutoff = (1.0f64).min(1.0 / step);
    let half_width = 16.0 / cutoff;
    struct Phase {
        first: i64,
        taps: Vec<f64>,
        weights: f64,
    }
    let mut phases: Vec<Phase> = (0..up)
        .map(|p| {
            let t = (p as f64 + 0.5) * step - 0.5;
            let first = (t - half_width).ceil() as i64;
            let last = (t + half_width).floor() as i64;
            let mut taps = Vec::new();
            let mut weights = 0.0;
            for k in first..=last {
                let x = t - k as f64;
                let w = cutoff * sinc_of(cutoff * x) * blackman_of(x / half_width);
                taps.push(w);
                weights += w;
            }
            Phase { first, taps, weights }
        })
        .collect();
    let mut out = vec![0.0f32; out_frames as usize];
    for o in 0..out_frames {
        if o & 0xffff == 0 && stop_ref() {
            return Vec::new();
        }
        let ph = &mut phases[(o % up) as usize];
        let first = ph.first + (o / up) * down; // phase p + up * m sits m * down input frames later
        let taps = ph.taps.len() as i64;
        let mut sum = 0.0;
        if first >= 0 && first + taps <= n {
            for k in 0..taps {
                sum += ph.taps[k as usize] * mono[(first + k) as usize] as f64;
            }
        } else {
            for k in 0..taps {
                sum += ph.taps[k as usize] * mono[(first + k).clamp(0, n - 1) as usize] as f64;
            }
        }
        out[o as usize] = if ph.weights != 0.0 { (sum / ph.weights) as f32 } else { 0.0 };
    }
    out
}

// --- Basic Pitch note creation -----------------------------------------------------------------------------------

fn infer_onsets(pg: &Posteriorgram) -> Vec<f32> {
    let n = pg.frames as usize;
    let keys = KEYS as usize;
    let mut diff = vec![0.0f32; n * keys];
    let mut diff_max = 0.0f32;
    let mut onset_max = 0.0f32;
    for t in 2..n {
        for b in 0..keys {
            let v = pg.note[t * keys + b];
            let d = 0.0f32.max((v - pg.note[(t - 1) * keys + b]).min(v - pg.note[(t - 2) * keys + b]));
            diff[t * keys + b] = d;
            diff_max = diff_max.max(d);
        }
    }
    for &v in &pg.onset {
        onset_max = onset_max.max(v);
    }
    let mut out = pg.onset.clone();
    if diff_max > 0.0 {
        for i in 0..out.len() {
            out[i] = out[i].max(onset_max * diff[i] / diff_max);
        }
    }
    out
}

fn mean_of(pg: &Posteriorgram, from: i32, to: i32, bin: i32) -> f32 {
    if to <= from {
        return 0.0;
    }
    let mut sum = 0.0;
    for t in from..to {
        sum += pg.note[(t * KEYS + bin) as usize] as f64;
    }
    (sum / (to - from) as f64) as f32
}

#[derive(Clone, Copy)]
pub struct NoteOptions {
    pub onset_threshold: f32,
    pub frame_threshold: f32,
    pub min_note_seconds: f64,
    pub melodia_trick: bool,
    pub infer_onsets: bool,
    pub min_key: i32,
    pub max_key: i32,
    pub energy_tolerance: i32,
}

impl Default for NoteOptions {
    fn default() -> Self {
        Self {
            onset_threshold: 0.5,
            frame_threshold: 0.3,
            min_note_seconds: 0.1277,
            melodia_trick: true,
            infer_onsets: true,
            min_key: 21,
            max_key: 108,
            energy_tolerance: 11,
        }
    }
}

fn get(m: &[f32], t: i32, b: i32) -> f32 {
    m[(t * KEYS + b) as usize]
}
fn set(m: &mut [f32], t: i32, b: i32, v: f32) {
    m[(t * KEYS + b) as usize] = v;
}

/// Basic Pitch's polyphonic note creation (`note_creation.py`), frame k at k * hop / modelRate seconds.
pub fn notes_from_posteriorgram(pg: &Posteriorgram, options: &NoteOptions, time_offset: f64) -> Vec<Note> {
    let n = pg.frames;
    let mut notes: Vec<Note> = Vec::new();
    if n < 3 || pg.note.len() < (n * KEYS) as usize {
        return notes;
    }
    // constrain_frequency: bins outside the key range are silent
    let mut frames = pg.note.clone();
    let mut onsets = pg.onset.clone();
    let low_bin = (options.min_key - LOWEST_KEY).clamp(0, KEYS);
    let high_bin = (options.max_key - LOWEST_KEY + 1).clamp(0, KEYS);
    for t in 0..n {
        for b in 0..KEYS {
            if b < low_bin || b >= high_bin {
                frames[(t * KEYS + b) as usize] = 0.0;
                onsets[(t * KEYS + b) as usize] = 0.0;
            }
        }
    }
    let constrained = Posteriorgram {
        frames: n,
        note: frames.clone(),
        onset: onsets.clone(),
        contour: Vec::new(),
    };
    if options.infer_onsets {
        onsets = infer_onsets(&constrained);
    }
    let min_len = (options.min_note_seconds * MODEL_RATE / HOP as f64).round() as i32;
    let tol = options.energy_tolerance;
    let thr = options.frame_threshold;
    let mut remaining = frames.clone();
    let to_time = |frame: i32| frame as f64 * HOP as f64 / MODEL_RATE + time_offset;
    let mut added: Vec<Note> = Vec::new();

    // onset peaks (strictly above both neighbours), latest first, high keys first at a tie
    let mut t = n - 2;
    while t >= 1 {
        let mut b = KEYS - 1;
        while b >= 0 {
            let v = get(&onsets, t, b);
            if v >= options.onset_threshold && v > get(&onsets, t - 1, b) && v > get(&onsets, t + 1, b) && t < n - 1 {
                // where the energy at this key stays below the threshold for `tol` frames
                let mut i = t + 1;
                let mut k = 0;
                while i < n - 1 && k < tol {
                    k = if get(&remaining, i, b) < thr { k + 1 } else { 0 };
                    i += 1;
                }
                i -= k;
                if i - t > min_len {
                    for f in t..i {
                        for nb in (b - 1).max(0)..=(b + 1).min(KEYS - 1) {
                            set(&mut remaining, f, nb, 0.0);
                        }
                    }
                    added.push(Note {
                        start: to_time(t),
                        end: to_time(i),
                        key: b + LOWEST_KEY,
                        velocity: mean_of(&constrained, t, i, b).clamp(0.0, 1.0),
                        bends: Vec::new(),
                    });
                }
            }
            b -= 1;
        }
        t -= 1;
    }

    if options.melodia_trick {
        // the strongest frame left, again and again (the first of equal values, as numpy's argmax)
        // (values only ever drop to 0, so a queue of the frames above the threshold with stale entries skipped works)
        let mut queue: BinaryHeap<(u32, i32)> = BinaryHeap::new(); // (value bits, -index): non-negative values
        for i in 0..(n * KEYS) as usize {
            if remaining[i] > thr {
                queue.push((remaining[i].to_bits(), -(i as i32)));
            }
        }
        while let Some((bits, neg_index)) = queue.pop() {
            let value = f32::from_bits(bits);
            let index = (-neg_index) as usize;
            if remaining[index] != value {
                continue; // (cleared since)
            }
            let mid = (index / KEYS as usize) as i32;
            let b = (index % KEYS as usize) as i32;
            remaining[index] = 0.0;
            let mut i = mid + 1;
            let mut k = 0;
            while i < n - 1 && k < tol {
                k = if get(&remaining, i, b) < thr { k + 1 } else { 0 };
                for nb in (b - 1).max(0)..=(b + 1).min(KEYS - 1) {
                    set(&mut remaining, i, nb, 0.0);
                }
                i += 1;
            }
            let end = i - 1 - k;
            i = mid - 1;
            k = 0;
            while i > 0 && k < tol {
                k = if get(&remaining, i, b) < thr { k + 1 } else { 0 };
                for nb in (b - 1).max(0)..=(b + 1).min(KEYS - 1) {
                    set(&mut remaining, i, nb, 0.0);
                }
                i -= 1;
            }
            let start = i + 1 + k;
            if end - start <= min_len {
                continue;
            }
            added.push(Note {
                start: to_time(start),
                end: to_time(end),
                key: b + LOWEST_KEY,
                velocity: mean_of(&constrained, start, end, b).clamp(0.0, 1.0),
                bends: Vec::new(),
            });
        }
    }
    notes.append(&mut added);
    notes.sort_by(|a, b| {
        if a.start != b.start {
            a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.key.cmp(&b.key)
        }
    });
    notes
}

/// Keeps one note at a time: of notes starting together the loudest; a later one ends the last.
pub fn monophonic(mut notes: Vec<Note>, min_seconds: f64) -> Vec<Note> {
    notes.sort_by(|a, b| {
        if a.start != b.start {
            a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            b.velocity.partial_cmp(&a.velocity).unwrap_or(std::cmp::Ordering::Equal)
        }
    });
    let mut kept: Vec<Note> = Vec::new();
    let mut i = 0;
    while i < notes.len() {
        // notes that start together (within 50 ms): the loudest one
        let mut best = i;
        let mut j = i + 1;
        while j < notes.len() && notes[j].start - notes[i].start < 0.05 {
            if notes[j].velocity > notes[best].velocity {
                best = j;
            }
            j += 1;
        }
        let n = notes[best].clone();
        i = j;
        if let Some(last) = kept.last_mut() {
            // a weaker note inside a louder one that goes on for most of it: an overtone or a re-attack
            if n.start < last.end && last.velocity > n.velocity * 1.3 && last.end - n.start > 0.5 * (n.end - n.start) {
                continue;
            }
            last.end = last.end.min(n.start); // one note at a time: the new one ends the last
            if last.end - last.start < min_seconds {
                kept.pop();
            }
        }
        kept.push(n);
    }
    kept
}

pub fn options_for(mode: Mode) -> NoteOptions {
    let mut options = NoteOptions::default();
    options.onset_threshold = 0.7;
    options.frame_threshold = 0.4;
    options.melodia_trick = mode == Mode::Melody;
    options.min_note_seconds = if mode == Mode::Melody { 0.05 } else { 0.1277 };
    options
}

// the Melody mode's decoder after note creation: each start moved back to where its key's activation reached
// half its level (at most 5 frames, never into the previous note)
fn melody_of(pg: &Posteriorgram, notes: Vec<Note>, min_seconds: f64) -> Vec<Note> {
    let mut notes = monophonic(notes, min_seconds);
    let mut previous_end = -1.0;
    for n in &mut notes {
        let bin = n.key - LOWEST_KEY;
        let frame = (n.start * MODEL_RATE / HOP as f64).round() as i32;
        if bin < 0 || bin >= KEYS || frame < 0 || frame >= pg.frames {
            continue;
        }
        let mut level = 0.0;
        let mut count = 0;
        for f in frame..pg.frames.min(frame + 4) {
            level += pg.note[(f * KEYS + bin) as usize];
            count += 1;
        }
        level /= count.max(1) as f32;
        let mut start = frame;
        while start > 0
            && frame - start < 5
            && pg.note[((start - 1) * KEYS + bin) as usize] >= 0.5 * level
            && (start - 1) as f64 * HOP as f64 / MODEL_RATE > previous_end
        {
            start -= 1;
        }
        previous_end = n.end;
        n.start = start as f64 * HOP as f64 / MODEL_RATE;
    }
    notes
}

pub fn transcribe_mode(pg: &Posteriorgram, mode: Mode) -> Vec<Note> {
    let notes = notes_from_posteriorgram(pg, &options_for(mode), 0.0);
    if mode != Mode::Melody {
        return notes;
    }
    melody_of(pg, notes, 0.05)
}

// --- "Convert to MIDI (polyphonic)" with options ----------------------------------------------------------------

#[derive(Clone)]
pub struct ConvertOptions {
    pub polyphonic: bool,
    pub note_sensitivity: f32,
    pub split_sensitivity: f32,
    pub min_note_ms: f64,
    pub min_key: i32,
    pub max_key: i32,
    pub pitch_bends: bool,
    pub quantize: bool,
    pub grid_ticks: i64,
    pub channel: i32,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            polyphonic: true,
            note_sensitivity: 0.6,
            split_sensitivity: 0.3,
            min_note_ms: 127.7,
            min_key: LOWEST_KEY,
            max_key: LOWEST_KEY + KEYS - 1,
            pitch_bends: false,
            quantize: false,
            grid_ticks: 0,
            channel: -1,
        }
    }
}

pub fn note_options_of(o: &ConvertOptions) -> NoteOptions {
    let mut n = NoteOptions::default();
    n.frame_threshold = (1.0 - o.note_sensitivity).clamp(0.05, 0.95);
    n.onset_threshold = (1.0 - o.split_sensitivity).clamp(0.05, 0.95);
    n.min_note_seconds = o.min_note_ms.clamp(0.0, 5000.0) / 1000.0;
    n.melodia_trick = !o.polyphonic;
    n.min_key = o.min_key.min(o.max_key).clamp(LOWEST_KEY, LOWEST_KEY + KEYS - 1);
    n.max_key = o.min_key.max(o.max_key).clamp(LOWEST_KEY, LOWEST_KEY + KEYS - 1);
    n
}

pub fn transcribe_options(pg: &Posteriorgram, options: &ConvertOptions) -> Vec<Note> {
    let settings = note_options_of(options);
    let mut notes = notes_from_posteriorgram(pg, &settings, 0.0);
    if !options.polyphonic {
        notes = melody_of(pg, notes, settings.min_note_seconds);
    }
    if options.pitch_bends {
        add_pitch_bends(pg, &mut notes, BendCentre::Measured);
    }
    notes
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BendCentre {
    Measured,
    BasicPitch,
}

/// `get_pitch_bends` (n_bins_tolerance 25): each note's contour bend in cents off its key.
pub fn add_pitch_bends(pg: &Posteriorgram, notes: &mut [Note], where_: BendCentre) {
    if pg.frames <= 0 || pg.contour.len() < pg.frames as usize * CONTOUR_BINS as usize {
        return;
    }
    const TOLERANCE: i32 = 25;
    const WINDOW: usize = (2 * TOLERANCE + 1) as usize;
    // scipy.signal.windows.gaussian (51, std=5)
    let gaussian: Vec<f64> = (0..WINDOW)
        .map(|i| (-0.5 * ((i as f64 - TOLERANCE as f64) / 5.0).powi(2)).exp())
        .collect();
    for n in notes.iter_mut() {
        n.bends.clear();
        let from = ((n.start * MODEL_RATE / HOP as f64).round() as i32).clamp(0, pg.frames);
        let to = ((n.end * MODEL_RATE / HOP as f64).round() as i32).clamp(from, pg.frames);
        if to <= from {
            continue;
        }
        // midi_pitch_to_contour_bin: the model's own answer for the key is one bin up
        let centre = CONTOUR_PER_KEY * (n.key - LOWEST_KEY) + if where_ == BendCentre::Measured { 1 } else { 0 };
        let low = (centre - TOLERANCE).max(0);
        let high = CONTOUR_BINS.min(centre + TOLERANCE + 1);
        let mut values: Vec<i32> = Vec::with_capacity((to - from) as usize);
        for t in from..to {
            let row = &pg.contour[t as usize * CONTOUR_BINS as usize..(t as usize + 1) * CONTOUR_BINS as usize];
            let mut best = low;
            let mut best_value = -1.0;
            for b in low..high {
                let v = row[b as usize] as f64 * gaussian[(b - centre + TOLERANCE) as usize];
                if v > best_value {
                    best_value = v;
                    best = b;
                }
            }
            values.push(best - centre); // 1/3 semitones
        }
        if values.iter().all(|&v| v == 0) {
            continue;
        }
        // note_events_to_midi spreads a note's bends evenly from its start to its end (np.linspace)
        let span = n.end - n.start;
        let count = values.len() as i32;
        let time_of = |i: i32| if count > 1 { span * i as f64 / (count - 1) as f64 } else { 0.0 };
        let cents_of = |v: i32| v as f32 * 100.0 / CONTOUR_PER_KEY as f32;
        n.bends.push(Bend {
            seconds: 0.0,
            cents: cents_of(values[0]),
        });
        for i in 1..count {
            if values[i as usize] != values[(i - 1) as usize] {
                // a step: the value held up to the frame before, then the new one
                if n.bends.last().unwrap().seconds < time_of(i - 1) {
                    n.bends.push(Bend {
                        seconds: time_of(i - 1),
                        cents: cents_of(values[(i - 1) as usize]),
                    });
                }
                n.bends.push(Bend {
                    seconds: time_of(i),
                    cents: cents_of(values[i as usize]),
                });
            }
        }
    }
}

// --- drums ------------------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct DrumOptions {
    pub sensitivity: f32,
}

impl Default for DrumOptions {
    fn default() -> Self {
        Self { sensitivity: 0.5 }
    }
}

/// Drum hits of mono audio: kick / snare / closed hi-hat notes (1/16 s long), velocity from the hit's level.
pub fn drum_hits(mono: &[f32], rate: f64, options: &DrumOptions) -> Vec<Note> {
    let mut hits: Vec<Note> = Vec::new();
    let count = mono.len() as i64;
    if count <= 0 || rate <= 0.0 {
        return hits;
    }
    // ~46 ms windows every ~5.8 ms
    let mut size = 256usize;
    while (size as f64) < rate * 0.046 {
        size <<= 1;
    }
    let step = (rate * 256.0 / 44100.0).round().max(1.0) as i64;
    let frames = (count / step + 1) as usize;
    let fps = rate / step as f64;

    // 1/6-octave bands from 30 Hz to 16 kHz (or 0.45 x the rate)
    let top = 16000.0f64.min(rate * 0.45);
    let mut edges = Vec::new();
    let mut f = 30.0;
    while f < top * 1.0001 {
        edges.push(f);
        f *= 2.0f64.powf(1.0 / 6.0);
    }
    let num_bands = edges.len() as i32 - 1;
    if num_bands < 6 {
        return hits;
    }
    let mut band_of = vec![-1i32; size / 2 + 1];
    for bin in 0..=size / 2 {
        let hz = bin as f64 * rate / size as f64;
        for b in 0..num_bands {
            if hz >= edges[b as usize] && hz < edges[b as usize + 1] {
                band_of[bin] = b;
            }
        }
    }
    // a band narrower than a bin takes the nearest bin
    let mut nearest = vec![-1i32; num_bands as usize];
    for b in 0..num_bands {
        if !band_of.contains(&b) {
            nearest[b as usize] =
                ((edges[b as usize] * edges[b as usize + 1]).sqrt() * size as f64 / rate).round() as i32;
        }
    }

    // V: bands x frames (frame t centred on sample t * step)
    let nb = num_bands as usize;
    let nt = frames;
    let mut v = vec![1e-9f32; nb * nt];
    let window: Vec<f32> = (0..size)
        .map(|i| (0.5 - 0.5 * (2.0 * 3.141592653589793 * i as f64 / (size - 1) as f64).cos()) as f32)
        .collect();
    let fft = Fft::new(size);
    let mut re = vec![0.0f32; size];
    let mut im = vec![0.0f32; size];
    let mut magnitude = vec![0.0f32; size / 2 + 1];
    for t in 0..nt {
        let from = t as i64 * step - size as i64 / 2;
        for i in 0..size {
            let s = from + i as i64;
            re[i] = if s >= 0 && s < count { mono[s as usize] * window[i] } else { 0.0 };
            im[i] = 0.0;
        }
        fft.forward(&mut re, &mut im);
        for bin in 0..=size / 2 {
            magnitude[bin] = re[bin].hypot(im[bin]);
        }
        for bin in 0..=size / 2 {
            if band_of[bin] >= 0 {
                v[band_of[bin] as usize * nt + t] += magnitude[bin];
            }
        }
        for b in 0..nb {
            if nearest[b] >= 0 && nearest[b] <= (size / 2) as i32 {
                v[b * nt + t] += magnitude[nearest[b] as usize];
            }
        }
    }

    // templates: kick around 60 Hz (with a little click), snare body ~200 Hz plus noise around 2.5 kHz, hi-hat ~10 kHz
    const NUM_PARTS: usize = 3;
    let bump = |log_hz: f64, hz: f64, width: f64| {
        let d = (log_hz - hz.log2()) / width;
        (-0.5 * d * d).exp()
    };
    let mut w0 = vec![0.0f32; nb * NUM_PARTS];
    for b in 0..nb {
        let l = (edges[b] * edges[b + 1]).sqrt().log2();
        w0[b * NUM_PARTS] = (bump(l, 60.0, 0.7) + 0.05 * bump(l, 3000.0, 1.0)) as f32;
        w0[b * NUM_PARTS + 1] = (0.8 * bump(l, 200.0, 0.6) + 0.5 * bump(l, 2500.0, 1.6)) as f32;
        w0[b * NUM_PARTS + 2] = bump(l, 10000.0, 0.8) as f32;
    }
    let normalise = |w: &mut [f32]| {
        for k in 0..NUM_PARTS {
            let sum: f64 = (0..nb).map(|b| w[b * NUM_PARTS + k] as f64).sum();
            for b in 0..nb {
                w[b * NUM_PARTS + k] = (w[b * NUM_PARTS + k] as f64 / sum.max(1e-12)) as f32;
            }
        }
    };
    normalise(&mut w0);
    let mut w = w0.clone();
    let mean: f64 = v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64;
    let mut h = vec![(mean / NUM_PARTS as f64) as f32; NUM_PARTS * nt];

    // KL-divergence multiplicative updates; the templates adapt halfway after 20 rounds
    let mut ratio = vec![0.0f32; nb * nt];
    let mut compute_ratio = |w: &[f32], h: &[f32], ratio: &mut [f32]| {
        for b in 0..nb {
            for t in 0..nt {
                let mut wh = 1e-9;
                for k in 0..NUM_PARTS {
                    wh += w[b * NUM_PARTS + k] as f64 * h[k * nt + t] as f64;
                }
                ratio[b * nt + t] = (v[b * nt + t] as f64 / wh) as f32;
            }
        }
    };
    for round in 0..60 {
        compute_ratio(&w, &h, &mut ratio);
        for k in 0..NUM_PARTS {
            let wsum: f64 = (0..nb).map(|b| w[b * NUM_PARTS + k] as f64).sum();
            for t in 0..nt {
                let mut num = 0.0;
                for b in 0..nb {
                    num += w[b * NUM_PARTS + k] as f64 * ratio[b * nt + t] as f64;
                }
                h[k * nt + t] = (h[k * nt + t] as f64 * num / (wsum + 1e-9)) as f32;
            }
        }
        if round < 20 {
            continue;
        }
        compute_ratio(&w, &h, &mut ratio);
        let mut adapted = w.clone();
        for k in 0..NUM_PARTS {
            let hsum: f64 = (0..nt).map(|t| h[k * nt + t] as f64).sum();
            for b in 0..nb {
                let mut num = 0.0;
                for t in 0..nt {
                    num += h[k * nt + t] as f64 * ratio[b * nt + t] as f64;
                }
                adapted[b * NUM_PARTS + k] = (w[b * NUM_PARTS + k] as f64 * num / (hsum + 1e-9)) as f32;
            }
        }
        normalise(&mut adapted);
        for i in 0..w.len() {
            w[i] = 0.5 * w0[i] + 0.5 * adapted[i];
        }
    }

    // hits: peaks of each activation's rise above a share of its largest rise, at least 30 ms apart
    let threshold = 0.25 - 0.2 * options.sensitivity.clamp(0.0, 1.0);
    let gap = (0.03 * fps).round().max(1.0) as usize;
    let ring = (0.04 * fps).round().max(1.0) as usize;
    let keys_of = [KICK_KEY, SNARE_KEY, HAT_KEY];
    for k in 0..NUM_PARTS {
        let act = &h[k * nt..(k + 1) * nt];
        let peak = act.iter().cloned().fold(1e-12f32, f32::max);
        let mut rise = vec![0.0f32; nt];
        for t in 0..nt {
            rise[t] = 0.0f32.max((act[t] - if t > 0 { act[t - 1] } else { act[0] }) / peak);
        }
        for t in (1..nt).rev() {
            rise[t] = 0.5 * (rise[t] + rise[t - 1]);
        }
        let rise_max = rise.iter().cloned().fold(0.0f32, f32::max);
        if rise_max <= 0.0 {
            continue;
        }
        let mut last: i64 = -(gap as i64);
        for t in 1..frames.saturating_sub(1) {
            let rr = rise[t];
            if rr < threshold * rise_max || t as i64 - last < gap as i64 {
                continue;
            }
            let mut is_peak = true;
            for g in t.saturating_sub(gap)..=(t + gap).min(frames - 1) {
                if rise[g] > rr {
                    is_peak = false;
                    break;
                }
            }
            if !is_peak {
                continue;
            }
            let top_end = (t + gap / 2 + 1).min(frames);
            let mut top = t;
            for i in t..top_end {
                if act[i] > act[top] {
                    top = i;
                }
            }
            if keys_of[k] == SNARE_KEY
                && act[(top + ring).min(frames - 1)] < 0.3 * act[top]
                && act[top] < 0.92 * peak
            {
                continue;
            }
            last = t as i64;
            let time = 0.0f64.max((t as f64 - 0.5) * step as f64 / rate);
            hits.push(Note {
                start: time,
                end: time + 0.0625,
                key: keys_of[k],
                velocity: (act[(t + 3).min(frames - 1)] / peak).clamp(0.1, 1.0),
                bends: Vec::new(),
            });
        }
    }

    // the exact time: each hit moves to the sharpest rise of the signal's level from 20 ms before to 5 ms after
    let fine = (rate * 0.0015).round().max(1.0) as i64;
    let fine_frames = (count / fine + 1) as usize;
    let mut level = vec![0.0f32; fine_frames];
    for (fi, l) in level.iter_mut().enumerate() {
        let mut sum = 0.0;
        let from = fi as i64 * fine;
        for i in from..count.min(from + 2 * fine) {
            sum += mono[i as usize] as f64 * mono[i as usize] as f64;
        }
        *l = (10.0 * (sum / (2.0 * fine as f64) + 1e-12).log10()) as f32;
    }
    for hit in &mut hits {
        let at = (hit.start * rate / fine as f64).round() as i64;
        let mut best = at;
        let mut best_rise = -1.0e9f32;
        let lo = 2.max(at - (0.02 * rate / fine as f64).round() as i64);
        let hi = (fine_frames as i64 - 1).min(at + (0.005 * rate / fine as f64).round() as i64);
        for f in lo..=hi {
            let rise = level[f as usize] - level[(f - 2) as usize];
            if rise > best_rise {
                best_rise = rise;
                best = f;
            }
        }
        if best_rise < 3.0 {
            continue;
        }
        hit.start = 0.0f64.max((best - 1) as f64 * fine as f64 / rate);
        hit.end = hit.start + 0.0625;
    }
    hits.sort_by(|a, b| {
        if a.start != b.start {
            a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.key.cmp(&b.key)
        }
    });
    hits
}

// --- into the song -------------------------------------------------------------------------------------------------

/// Where an audio clip's notes go: the clip's file frames `[first_frame, first_frame + frames)` are analysed; frame
/// f lands at clip tick `(f - zero_frame) / frames_per_tick - offset` (mirrored when it plays backwards).
#[derive(Clone, Copy, Debug)]
pub struct ClipTiming {
    pub sample_rate: f64,    // of the file
    pub zero_frame: f64,     // the file frame at the clip's tick 0 before its offset (its played span's start)
    pub frames_per_tick: f64,
    pub span_frames: f64,     // the played span's length (for reversed clips)
    pub backwards: bool,
}

impl Default for ClipTiming {
    fn default() -> Self {
        Self { sample_rate: 44100.0, zero_frame: 0.0, frames_per_tick: 1.0, span_frames: 0.0, backwards: false }
    }
}

/// The part of the file an audio clip shows, in file frames `[first, first + count)`, clamped to the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameRange {
    pub first: i64,
    pub count: i64,
}

pub fn clip_frames(clip: &Clip, timing: &ClipTiming, file_frames: i64) -> FrameRange {
    let a = clip.offset as f64 * timing.frames_per_tick;
    let b = (clip.offset + clip.length) as f64 * timing.frames_per_tick;
    // forwards: zero + [a, b); backwards: the span read from its end
    let (from, to) = if timing.backwards {
        (timing.zero_frame + timing.span_frames - b, timing.zero_frame + timing.span_frames - a)
    } else {
        (timing.zero_frame + a, timing.zero_frame + b)
    };
    let first = (from.floor() as i64).clamp(0, file_frames);
    let last = (to.ceil() as i64).clamp(first, file_frames);
    FrameRange { first, count: last - first }
}

/// A channel the options dialog offers to play the notes: an instrument (no audio clip channel, no automation clip).
pub fn can_play_notes(channel: &ChannelDef) -> bool {
    !matches!(
        channel.instrument,
        InstrumentKind::AudioClip | InstrumentKind::Fruitydance | InstrumentKind::Videoplayer | InstrumentKind::Dashboard
    )
}

/// The (translated) names of what is added.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub pattern: String,
    pub channel: String, // melody / harmony: the Synth channel
    pub kick: String,    // drums: the three channels
    pub snare: String,
    pub hat: String,
}

/// Round 190lj: which channel plays the notes and how they are quantized.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    pub channel: i32,        // -1: new channels as above
    pub quantize_ticks: i64,  // 0: as found
}

fn insert_track(song: &mut lynx_core::song::Song, track: i32) {
    // noteedit::insertTrack (NoteEdit.cpp); NoteEdit is not ported in lynx-core yet, so the two-line track shift
    // lives here as the documented boundary.
    let track = track.max(0);
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.track >= track {
                c.track += 1;
            }
        }
    });
    let at = track as usize;
    if song.playlist_tracks.len() < at {
        song.playlist_tracks.resize(at, PlaylistTrack::default());
    }
    song.playlist_tracks.insert(at, PlaylistTrack::default());
}

/// A new pattern holding `notes` (seconds), on new channels: melody and harmony one Synth channel, drums Kick,
/// Snare and Hat channels. `tick_of` gives a time's pattern tick; notes outside `[0, length_ticks)` are cut or left
/// out (`length_ticks` 0: no limit). Returns the new pattern's index, or -1 (song untouched) when no note is left.
pub fn add_pattern(
    song: &mut lynx_core::song::Song,
    mode: Mode,
    notes: &[Note],
    tick_of: &dyn Fn(f64) -> f64,
    length_ticks: i64,
    names: &Names,
    place: &Placement,
) -> i32 {
    let drums = mode == Mode::Drums;
    // round 190lj: an existing channel plays them (melody / harmony), else new channels at the end of the rack
    let existing = !drums
        && place.channel >= 0
        && (place.channel as usize) < song.channels.size()
        && can_play_notes(&song.channels[place.channel as usize]);
    let first_channel = if existing { place.channel } else { song.channels.size() as i32 };
    let grid = if drums { 0 } else { place.quantize_ticks.max(0) };
    let mut pattern = Pattern { name: names.pattern.clone(), ..Default::default() };
    let limit = if length_ticks > 0 { length_ticks as f64 } else { f64::MAX };
    for n in notes {
        let (mut from, mut to) = (tick_of(n.start), tick_of(n.end));
        if from > to {
            std::mem::swap(&mut from, &mut to); // (a clip that plays backwards)
        }
        if to <= 0.0 || from >= limit {
            continue;
        }
        let mut note = SongNote {
            start: (0.0f64.max(from)).round() as i64,
            channel: if drums {
                first_channel + if n.key == KICK_KEY { 0 } else if n.key == SNARE_KEY { 1 } else { 2 }
            } else {
                first_channel
            },
            key: if drums { 60 } else { n.key },
            length: if drums {
                TICKS_PER_STEP
            } else {
                1.max((limit.min(to)).round() as i64 - (0.0f64.max(from)).round() as i64)
            },
            velocity: n.velocity.clamp(0.05, 1.0),
            ..Default::default()
        };
        if grid > 0 {
            // to the nearest grid line at both ends, one grid step at least, still inside the clip
            let end = (limit.min(to) / grid as f64).round() as i64 * grid;
            note.start = (0.0f64.max(from) / grid as f64).round() as i64 * grid;
            if note.start as f64 >= limit {
                note.start = 0.max((limit / grid as f64).ceil() as i64 * grid - grid);
            }
            note.length = grid.max(end - note.start);
            if (note.start + note.length) as f64 > limit && limit < f64::MAX {
                note.length = 1.max(limit.round() as i64 - note.start);
            }
        }
        if !drums && !n.bends.is_empty() {
            // the bends in the note's pitch curve, ticks from where it sounds (before any quantizing)
            let mut curves = NoteCurves::default();
            let origin = 0.0f64.max(from);
            for b in &n.bends {
                // (the song tick of the bend: in a reversed clip the note's last bends come first, sorted below)
                let at = tick_of(n.start + b.seconds);
                if at < 0.0 || at >= limit {
                    continue;
                }
                curves
                    .lane_mut(NoteCurveLane::Pitch)
                    .push(NoteCurvePoint { tick: (0.0f64.max(at - origin)) as f32, value: b.cents });
            }
            let keep = {
                curves.normalise();
                let lane = curves.lane(NoteCurveLane::Pitch);
                !lane.is_empty() && (lane.len() > 1 || lane[0].value != 0.0)
            };
            if keep {
                note.curves.set(curves);
            }
        }
        pattern.notes.push(note);
    }
    if pattern.notes.is_empty() {
        return -1;
    }
    pattern.sort_notes();

    let mut add_channel = |song: &mut lynx_core::song::Song, name: &str, kind: InstrumentKind| {
        let channel = ChannelDef {
            name: name.to_string(),
            instrument: kind,
            mixer_track: song.claim_free_insert(),
            ..Default::default()
        };
        song.channels.push(channel);
    };
    if drums {
        add_channel(song, &names.kick, InstrumentKind::Kick);
        add_channel(song, &names.snare, InstrumentKind::Snare);
        add_channel(song, &names.hat, InstrumentKind::Hat);
    } else if !existing {
        add_channel(song, &names.channel, InstrumentKind::Synth);
    }
    song.patterns.push(pattern);
    song.patterns.len() as i32 - 1
}

/// The audio clip menu's conversion: the notes (seconds from file frame `analysed_first`) as a new pattern, played
/// by a new pattern clip on a new track right under the audio clip, aligned with it and as long. Returns the new
/// pattern's index, or -1 (song untouched) when `clip_index` is no longer an audio clip of `source_path` or no note
/// falls inside the clip.
pub fn add_clip_pattern(
    song: &mut lynx_core::song::Song,
    clip_index: i32,
    source_path: &str,
    mode: Mode,
    notes: &[Note],
    analysed_first: i64,
    timing: &ClipTiming,
    names: &Names,
    place: &Placement,
) -> i32 {
    if clip_index < 0 || clip_index as usize >= song.playlist.size() || timing.frames_per_tick <= 0.0 {
        return -1;
    }
    let source = song.playlist[clip_index as usize].clone();
    if source.kind != ClipKind::Audio
        || source.channel < 0
        || source.channel as usize >= song.channels.size()
        || song.channels[source.channel as usize].sample_path != source_path
    {
        return -1;
    }

    // clip ticks of a time in the analysed audio
    let tick_of = |seconds: f64| {
        let frame = analysed_first as f64 + seconds * timing.sample_rate;
        let from_zero =
            if timing.backwards { timing.span_frames - (frame - timing.zero_frame) } else { frame - timing.zero_frame };
        from_zero / timing.frames_per_tick - source.offset as f64
    };
    let pattern_index = add_pattern(song, mode, notes, &tick_of, source.length, names, place);
    if pattern_index < 0 {
        return -1;
    }

    let track = source.track + 1;
    insert_track(song, track);
    song.playlist.push(Clip {
        kind: ClipKind::Pattern,
        pattern: pattern_index,
        track,
        start: source.start,
        length: source.length,
        ..Default::default()
    });
    pattern_index
}
