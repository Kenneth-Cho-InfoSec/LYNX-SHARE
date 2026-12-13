//! Edison's effect: the take's lock-free ring, the record / play heads and the session that keeps a slot's audio.
//!
//! Port of the realtime half of `src/core/EdisonFx.h` / `.cpp` (the `Processor` and `Session`) against this crate's
//! [`crate::edison_fx`] parameters and `Gate`, and `lynx_engine::audio_edit`'s document. The atomics that hand audio
//! between the audio thread and the message thread stay atomics here; the host's `Effect` trait and slot registry are
//! host glue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use lynx_core::song::meter::PPQ;
use lynx_engine::audio_edit as ae;

use crate::edison_fx::{
    Decision, Gate, IGNORE_OWN_SELECTION, MUTE_INPUT, Mode, NOISE_THRESHOLD, Params, Phase, SLAVE, max_frames_of, mode_of,
};

/// The take ring's capacity: ~11 s at 48 kHz between two drains.
pub const RING_CAPACITY: usize = 1 << 19;
/// How many "Song jump" positions the audio thread can hand over.
pub const JUMP_SLOTS: usize = 64;

/// A lock-free single-producer / single-consumer ring of samples (stored as their bits).
pub struct Ring {
    data: Vec<AtomicU32>,
    mask: u64,
    write: AtomicU64,
    read: AtomicU64,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(2).next_power_of_two();
        Self {
            data: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            mask: cap as u64 - 1,
            write: AtomicU64::new(0),
            read: AtomicU64::new(0),
        }
    }

    pub fn capacity(&self) -> u64 {
        self.mask + 1
    }

    /// Samples written and not read yet.
    pub fn available(&self) -> u64 {
        self.write.load(Ordering::Acquire) - self.read.load(Ordering::Acquire)
    }

    /// Writes as many of `samples` as fit; returns how many.
    pub fn write(&self, samples: &[f32]) -> usize {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        let space = self.capacity() - (w - r);
        let count = (samples.len() as u64).min(space) as usize;
        for (i, s) in samples.iter().take(count).enumerate() {
            self.data[((w + i as u64) & self.mask) as usize].store(s.to_bits(), Ordering::Relaxed);
        }
        self.write.store(w + count as u64, Ordering::Release);
        count
    }

    /// Reads at most `max` samples, appending them to `out`; returns how many.
    pub fn read_into(&self, out: &mut Vec<f32>, max: usize) -> usize {
        let r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        let count = ((w - r) as usize).min(max);
        for i in 0..count {
            out.push(f32::from_bits(self.data[((r + i as u64) & self.mask) as usize].load(Ordering::Relaxed)));
        }
        self.read.store(r + count as u64, Ordering::Release);
        count
    }

    /// Throws away what was written and not read.
    pub fn drop_pending(&self) {
        self.read.store(self.write.load(Ordering::Acquire), Ordering::Release);
    }
}

/// What a processor plays: a clip (the editor's playback) or the slot's content (slave playback).
#[derive(Clone, Default)]
struct Source {
    audio: Option<Arc<ae::Audio>>,
    loop_: bool,
    gain: f32,
    offset: i64,
}

impl Source {
    fn frames(&self) -> i64 {
        self.audio.as_ref().map_or(0, |a| a.frames())
    }
    fn empty(&self) -> bool {
        self.audio.is_none()
    }
}

/// Edison in an effect slot: recording the input, and playing a clip or the content.
pub struct Processor {
    rate: f64,
    song_ticks: f64,
    expected_ticks: f64,
    host_playing: bool,
    was_playing: bool,
    slave_engaged: bool,

    // recording (the audio thread writes; the message thread sets the atomics)
    gate: Gate,
    want_record: bool,
    limit_hit: bool,
    recording: bool,
    shown_phase: Phase,
    written: i64,
    ring_l: Ring,
    ring_r: Ring,
    dropped: i64,
    pre_l: Vec<f32>,
    pre_r: Vec<f32>,
    pre_pos: usize,
    pre_count: usize,
    jump_at: [i64; JUMP_SLOTS],
    jump_write: u32,
    jump_read: u32,
    meter: f32,

    // playback: the message thread sets the "pending" ones, the audio thread applies them
    pending_clip: Source,
    clip: Source,
    pending_content: Source,
    content: Source,
    has_pending_clip: bool,
    has_pending_content: bool,
    clip_position: f64,
    slave_position: f64,
    shown_position: f64,
}

impl Default for Processor {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor {
    pub fn new() -> Self {
        let mut p = Self {
            rate: 44100.0,
            song_ticks: 0.0,
            expected_ticks: 0.0,
            host_playing: false,
            was_playing: false,
            slave_engaged: false,
            gate: Gate::new(),
            want_record: false,
            limit_hit: false,
            recording: false,
            shown_phase: Phase::Off,
            written: 0,
            ring_l: Ring::new(RING_CAPACITY),
            ring_r: Ring::new(RING_CAPACITY),
            dropped: 0,
            pre_l: Vec::new(),
            pre_r: Vec::new(),
            pre_pos: 0,
            pre_count: 0,
            jump_at: [0; JUMP_SLOTS],
            jump_write: 0,
            jump_read: 0,
            meter: 0.0,
            pending_clip: Source::default(),
            clip: Source::default(),
            pending_content: Source::default(),
            content: Source::default(),
            has_pending_clip: false,
            has_pending_content: false,
            clip_position: 0.0,
            slave_position: 0.0,
            shown_position: -1.0,
        };
        p.prepare(44100.0);
        p
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.gate.prepare(self.rate);
        self.pre_l = vec![0.0; self.gate.pre_roll_frames() as usize];
        self.pre_r = vec![0.0; self.gate.pre_roll_frames() as usize];
        self.pre_pos = 0;
        self.pre_count = 0;
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    pub fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.host_playing = playing;
    }

    // --- message thread: recording ---

    pub fn set_recording(&mut self, on: bool) {
        if on {
            // what an earlier take left behind is dropped (the audio thread is not writing: Record is off)
            self.ring_l.drop_pending();
            self.ring_r.drop_pending();
            self.jump_read = self.jump_write;
            self.dropped = 0;
            self.limit_hit = false;
        }
        self.want_record = on;
        if !on {
            self.shown_phase = Phase::Off;
        }
    }

    pub fn is_recording(&self) -> bool {
        self.want_record
    }

    pub fn phase(&self) -> Phase {
        self.shown_phase
    }

    /// The take reached the maximum recording time and Record went off by itself.
    pub fn reached_limit(&self) -> bool {
        self.limit_hit
    }

    /// Appends what was recorded since the last call; `jumps`: the take frames where the song position jumped.
    /// `take_frames`: how many frames the take held before this call. Returns the frames appended.
    pub fn drain(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, jumps: &mut Vec<i64>, take_frames: i64) -> i32 {
        let n = self.ring_l.available() as usize;
        self.ring_l.read_into(l, n);
        self.ring_r.read_into(r, n);
        // (a jump is stored as the take frame it happened at)
        while self.jump_read != self.jump_write {
            let j = self.jump_at[self.jump_read as usize % JUMP_SLOTS];
            jumps.push(j.min(take_frames + n as i64));
            self.jump_read = self.jump_read.wrapping_add(1);
        }
        n as i32
    }

    pub fn dropped_frames(&self) -> i64 {
        self.dropped
    }

    /// The input's highest peak since the last call.
    pub fn input_peak(&mut self) -> f32 {
        std::mem::take(&mut self.meter)
    }

    // --- message thread: playback ---

    /// Plays `clip` into the slot's output (none stops). `gain` linear.
    pub fn play(&mut self, clip: Option<Arc<ae::Audio>>, loop_: bool, gain: f32) {
        let stops = clip.is_none();
        self.pending_clip = Source { audio: clip, loop_, gain, offset: 0 };
        self.has_pending_clip = true;
        if stops {
            self.shown_position = -1.0;
        }
    }

    /// The frame of the clip being played, or −1.
    pub fn play_position(&self) -> f64 {
        self.shown_position
    }

    /// What slave mode plays: the whole content, and the content frame that sounds at song time 0.
    pub fn set_content(&mut self, content: Option<Arc<ae::Audio>>, offset: i64) {
        self.pending_content = Source { audio: content, loop_: false, gain: 1.0, offset };
        self.has_pending_content = true;
    }

    // --- the audio thread ---

    fn write(&mut self, l: &[f32], r: &[f32], n: usize) {
        let space = (self.ring_l.capacity() - self.ring_l.available()) as usize;
        let count = n.min(space);
        self.ring_l.write(&l[..count]);
        self.ring_r.write(&r[..count]);
        self.written += count as i64;
        if count < n {
            self.dropped += (n - count) as i64;
        }
    }

    fn keep_pre_roll(&mut self, l: &[f32], r: &[f32], n: usize) {
        let size = self.pre_l.len();
        if size == 0 {
            return;
        }
        let from = n.saturating_sub(size); // only the last `size` frames of a long block matter
        for i in from..n {
            self.pre_l[self.pre_pos] = l[i];
            self.pre_r[self.pre_pos] = r[i];
            self.pre_pos = if self.pre_pos + 1 == size { 0 } else { self.pre_pos + 1 };
        }
        self.pre_count = size.min(self.pre_count + (n - from));
    }

    fn write_pre_roll(&mut self) {
        let size = self.pre_l.len();
        if size == 0 {
            return;
        }
        let mut at = (self.pre_pos + size - self.pre_count) % size;
        while self.pre_count > 0 {
            let run = self.pre_count.min(size - at);
            let (pl, pr) = (self.pre_l[at..at + run].to_vec(), self.pre_r[at..at + run].to_vec());
            self.write(&pl, &pr, run);
            at = if at + run == size { 0 } else { at + run };
            self.pre_count -= run;
        }
        self.pre_pos = 0;
    }

    // Adds `s` from `position` (source frames) to the block; 4-point Hermite between frames, the frames themselves
    // when the position is whole.
    fn render(s: &Source, position: &mut f64, step: f64, l: &mut [f32], r: &mut [f32], n: usize, stop_at_end: bool) {
        let Some(a) = s.audio.as_deref() else { return };
        let frames = a.frames();
        if frames < 1 {
            return;
        }
        let sl = &a.channels[0];
        let sr = if a.num_channels() > 1 { &a.channels[1] } else { sl };
        let last = frames - 1;
        let at = |d: &[f32], mut i: i64| -> f32 {
            if s.loop_ && !stop_at_end {
                i = ((i % frames) + frames) % frames;
            }
            if i < 0 || i > last { 0.0 } else { d[i as usize] }
        };
        for i in 0..n {
            if *position >= frames as f64 {
                if stop_at_end || !s.loop_ {
                    break;
                }
                *position %= frames as f64;
            }
            if *position >= 0.0 {
                let whole = *position as i64;
                let frac = (*position - whole as f64) as f32;
                let (yl, yr);
                if frac == 0.0 {
                    yl = sl[whole as usize];
                    yr = sr[whole as usize];
                } else {
                    let hermite = |xm1: f32, x0: f32, x1: f32, x2: f32| -> f32 {
                        let c = (x1 - xm1) * 0.5;
                        let v = x0 - x1;
                        let w = c + v;
                        let a2 = w + v + (x2 - x0) * 0.5;
                        let b = w + a2;
                        ((a2 * frac - b) * frac + c) * frac + x0
                    };
                    yl = hermite(at(sl, whole - 1), at(sl, whole), at(sl, whole + 1), at(sl, whole + 2));
                    yr = hermite(at(sr, whole - 1), at(sr, whole), at(sr, whole + 1), at(sr, whole + 2));
                }
                l[i] += s.gain * yl;
                r[i] += s.gain * yr;
            }
            *position += step;
        }
    }

    /// One block: record the input into the take, then pass the input on (or mute it) and add the playback.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], params: &Params, bpm: f64) {
        let n = left.len().min(right.len());
        let sr = self.rate;
        let ticks_per_sample = bpm.max(1.0) / 60.0 * PPQ as f64 / sr;
        let drift = (self.song_ticks - self.expected_ticks).abs();
        let continuing = self.host_playing && self.was_playing;
        let reseek = !continuing || drift > 1.0; // slave playback follows the song position
        let jumped = continuing && drift > PPQ as f64 * 0.25; // a jump worth a marker
        self.expected_ticks = self.song_ticks + n as f64 * ticks_per_sample;
        self.was_playing = self.host_playing;

        // --- recording: the slot's input, before anything else touches it ---
        let want = self.want_record;
        if want != self.recording {
            self.recording = want;
            if want {
                self.gate.arm(mode_of(params));
                self.written = 0;
                self.pre_pos = 0;
                self.pre_count = 0;
            } else {
                self.gate.disarm();
            }
        }
        if self.recording {
            if self.gate.mode() != mode_of(params) {
                self.gate.arm(mode_of(params));
            }
            let mut peak = 0.0f32;
            for i in 0..n {
                peak = peak.max(left[i].abs()).max(right[i].abs());
            }
            self.meter = self.meter.max(peak);
            let d: Decision = self.gate.block(peak, n as i32, self.host_playing, jumped, params[NOISE_THRESHOLD].max(0.0));
            if d.write {
                if d.pre_roll {
                    self.write_pre_roll();
                }
                if d.jump_marker {
                    let jw = self.jump_write;
                    if jw.wrapping_sub(self.jump_read) < JUMP_SLOTS as u32 {
                        self.jump_at[jw as usize % JUMP_SLOTS] = self.written;
                        self.jump_write = jw.wrapping_add(1);
                    }
                }
                self.write(left, right, n);
                let limit = max_frames_of(params, sr);
                if limit > 0 && self.written >= limit {
                    self.limit_hit = true;
                    self.want_record = false;
                    self.recording = false;
                    self.gate.disarm();
                }
            } else if matches!(self.gate.mode(), Mode::OnInput | Mode::Input) {
                self.keep_pre_roll(left, right, n);
            }
            self.shown_phase = self.gate.phase();
        }

        // --- the input goes on, or not ---
        if params[MUTE_INPUT] >= 0.5 {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
        }

        // --- playback, added to it ---
        if self.has_pending_clip {
            self.clip = std::mem::take(&mut self.pending_clip);
            self.has_pending_clip = false;
            self.clip_position = 0.0;
        }
        if self.has_pending_content {
            self.content = std::mem::take(&mut self.pending_content);
            self.has_pending_content = false;
            self.slave_engaged = false;
        }

        let slaved = params[SLAVE] >= 0.5 && self.host_playing && !self.content.empty() && self.content.frames() > 0;
        if slaved {
            let rate = self.content.audio.as_ref().unwrap().sample_rate;
            if !self.slave_engaged || reseek {
                self.slave_position = self.song_ticks / (PPQ as f64 * bpm.max(1.0) / 60.0) * rate
                    + if params[IGNORE_OWN_SELECTION] >= 0.5 { 0.0 } else { self.content.offset as f64 };
            }
            self.slave_engaged = true;
            let frames = self.content.frames();
            Self::render(&self.content, &mut self.slave_position, rate / sr, left, right, n, true);
            self.shown_position = if self.slave_position < frames as f64 { self.slave_position } else { -1.0 };
            return;
        }
        self.slave_engaged = false;

        let clip_frames = self.clip.frames();
        if !self.clip.empty() && clip_frames > 0 {
            let samp = self.clip.audio.as_ref().unwrap().sample_rate;
            if self.clip.loop_ || self.clip_position < clip_frames as f64 {
                Self::render(&self.clip, &mut self.clip_position, samp / sr, left, right, n, false);
                self.shown_position = if self.clip.loop_ || self.clip_position < clip_frames as f64 {
                    self.clip_position
                } else {
                    -1.0
                };
                return;
            }
        }
        self.shown_position = -1.0;
    }
}

/// The slot's document and the take being recorded, on the message thread.
#[derive(Clone)]
pub struct Session {
    instance: u64,
    doc: ae::Document,
    rev: u64,
    file: String,
    changed: bool,
    slave_offset: i64,
    players: Vec<Weak<Mutex<Processor>>>,
    active: bool,
    appending: bool,
    take_rate: f64,
    take_l: Vec<f32>,
    take_r: Vec<f32>,
    jumps: Vec<i64>,
    lost: i64,
}

impl Session {
    pub fn new(instance_id: u64) -> Self {
        Self {
            instance: instance_id,
            doc: ae::Document::new(),
            rev: 0,
            file: String::new(),
            changed: false,
            slave_offset: 0,
            players: Vec::new(),
            active: false,
            appending: true,
            take_rate: 44100.0,
            take_l: Vec::new(),
            take_r: Vec::new(),
            jumps: Vec::new(),
            lost: 0,
        }
    }

    pub fn id(&self) -> u64 {
        self.instance
    }
    pub fn document(&self) -> &ae::Document {
        &self.doc
    }
    /// Counts every change of the document (the editor window follows it).
    pub fn revision(&self) -> u64 {
        self.rev
    }
    /// The file the document was read from or last written to ("" = none).
    pub fn path(&self) -> &str {
        &self.file
    }
    pub fn dirty(&self) -> bool {
        self.changed
    }
    pub fn recording(&self) -> bool {
        self.active
    }
    pub fn take_frames(&self) -> i64 {
        self.take_l.len() as i64
    }
    pub fn dropped_frames(&self) -> i64 {
        self.lost
    }

    /// Every document change counts and reaches the attached processors' slave content.
    fn changed_document(&mut self) {
        self.rev += 1;
        self.players.retain(|p| p.upgrade().is_some());
        let audio = Arc::new(self.doc.audio.clone());
        for p in &self.players {
            if let Some(proc) = p.upgrade() {
                proc.lock().unwrap_or_else(|e| e.into_inner()).set_content(Some(audio.clone()), self.slave_offset);
            }
        }
    }

    /// A processor whose slave playback follows this session (the slot's effect).
    pub fn attach(&mut self, p: &Arc<Mutex<Processor>>) {
        let audio = Arc::new(self.doc.audio.clone());
        p.lock().unwrap_or_else(|e| e.into_inner()).set_content(Some(audio), self.slave_offset);
        self.players.push(Arc::downgrade(p));
    }

    /// The editor's edits.
    pub fn set_document(&mut self, d: ae::Document) {
        self.doc = d;
        self.changed = true;
        self.changed_document();
    }

    pub fn set_slave_offset(&mut self, selection_start: i64) {
        let offset = selection_start.max(0);
        if offset == self.slave_offset {
            return;
        }
        self.slave_offset = offset;
        let audio = Arc::new(self.doc.audio.clone());
        for p in &self.players {
            if let Some(proc) = p.upgrade() {
                proc.lock().unwrap_or_else(|e| e.into_inner()).set_content(Some(audio.clone()), self.slave_offset);
            }
        }
    }

    pub fn slave_offset(&self) -> i64 {
        self.slave_offset
    }

    /// Reads a WAV (markers and loop inside), else `fallback`.
    pub fn load(&mut self, path: &str, fallback: Option<&ae::Audio>) {
        let mut d = ae::Document::new();
        let mut ok = false;
        if let Ok(bytes) = std::fs::read(path) {
            ok = ae::decode_wav(&bytes, &mut d);
        }
        if !ok {
            d = ae::Document::new();
            if let Some(f) = fallback {
                if !f.channels.is_empty() {
                    d.audio = f.clone();
                }
            }
        }
        self.doc = d;
        self.file = path.to_string();
        self.changed = false;
        self.changed_document();
    }

    /// Reads the WAV image inside FL's saved state.
    pub fn load_fl_state(&mut self, state: &[u8]) {
        let mut d = ae::Document::new();
        if let Some(parsed) = crate::edison_fx::parse_fl_state(state) {
            if parsed.wav_size > 0 {
                let image = &state[parsed.wav_offset..parsed.wav_offset + parsed.wav_size];
                if !ae::decode_wav(image, &mut d) {
                    d = ae::Document::new();
                }
            }
        }
        self.doc = d;
        self.file.clear();
        self.changed = false;
        self.changed_document();
    }

    /// Writes the document to `path` (a WAV) and remembers it; an empty document forgets its file instead.
    pub fn save(&mut self, path: &str) -> bool {
        if self.doc.audio.empty() {
            self.file.clear();
            self.changed = false;
            return true;
        }
        if path.is_empty() {
            return false;
        }
        let bytes = ae::encode_wav(&self.doc, ae::WavFormat::Float32);
        if std::fs::write(path, bytes).is_err() {
            return false;
        }
        self.file = path.to_string();
        self.changed = false;
        true
    }

    /// A path that changed under a running effect: an empty session reads it, one that holds audio keeps it.
    pub fn follow_path(&mut self, sample_path: &str, state: &[u8], fallback: Option<&ae::Audio>) {
        if self.path() == sample_path || self.dirty() || self.recording() {
            return;
        }
        if !self.doc.audio.empty() {
            return;
        }
        if !sample_path.is_empty() {
            self.load(sample_path, fallback);
        } else if !state.is_empty() {
            self.load_fl_state(state);
        } else {
            self.set_document(ae::Document::new());
            self.save("");
        }
    }

    // --- recording ---

    pub fn start(&mut self, p: &mut Processor, append_take: bool) -> bool {
        if self.active {
            return false;
        }
        self.appending = append_take;
        self.take_rate = p.sample_rate();
        self.take_l.clear();
        self.take_r.clear();
        self.jumps.clear();
        self.lost = 0;
        self.active = true;
        p.play(None, false, 1.0);
        p.set_recording(true);
        true
    }

    /// Moves what was recorded into the take; ends the recording when the recorder stopped by itself. Returns
    /// whether a recording is still going on.
    pub fn pump(&mut self, p: &mut Processor) -> bool {
        if !self.active {
            return false;
        }
        let take_frames = self.take_frames();
        p.drain(&mut self.take_l, &mut self.take_r, &mut self.jumps, take_frames);
        self.lost = p.dropped_frames();
        if !p.is_recording() {
            // (the maximum recording time)
            self.stop(p);
            return false;
        }
        true
    }

    /// The take joins the document (nothing recorded: the document is left alone).
    pub fn stop(&mut self, p: &mut Processor) {
        if !self.active {
            return;
        }
        self.active = false;
        p.set_recording(false);
        let take_frames = self.take_frames();
        p.drain(&mut self.take_l, &mut self.take_r, &mut self.jumps, take_frames);
        self.lost = p.dropped_frames();
        if !self.take_l.is_empty() {
            let take = self.take();
            self.doc = crate::edison_fx::with_take(&self.doc, &take, &self.jumps, self.appending);
            self.changed = true;
            self.changed_document();
        }
        self.take_l.clear();
        self.take_r.clear();
        self.jumps.clear();
    }

    pub fn phase(&self, p: &Processor) -> Phase {
        if !self.active {
            return Phase::Off;
        }
        p.phase()
    }

    fn take(&self) -> ae::Audio {
        ae::Audio { channels: vec![self.take_l.clone(), self.take_r.clone()], sample_rate: self.take_rate }
    }

    /// The document as it will be when the recording stops now.
    pub fn preview(&self) -> ae::Document {
        if self.active && !self.take_l.is_empty() {
            crate::edison_fx::with_take(&self.doc, &self.take(), &self.jumps, self.appending)
        } else {
            self.doc.clone()
        }
    }

    /// Where the take starts in [`Session::preview`].
    pub fn take_start(&self) -> i64 {
        if self.active && self.appending { self.doc.audio.frames() } else { 0 }
    }
}

// --- the registry (EdisonFx.cpp: sessionFor / findSession / sessions / followPath) ---

fn registry() -> &'static Mutex<HashMap<u64, Weak<Mutex<Session>>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u64, Weak<Mutex<Session>>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The session of a slot instance, when one is alive.
pub fn find_session(instance_id: u64) -> Option<Arc<Mutex<Session>>> {
    let map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&instance_id).and_then(Weak::upgrade)
}

/// The session of a slot instance: found, or made (its audio read from `sample_path`, else from FL's `state`).
pub fn session_for(
    instance_id: u64,
    sample_path: &str,
    state: &[u8],
    fallback: Option<&ae::Audio>,
) -> Arc<Mutex<Session>> {
    if let Some(found) = find_session(instance_id) {
        return found;
    }
    let made = Arc::new(Mutex::new(Session::new(instance_id)));
    {
        let mut session = made.lock().unwrap_or_else(|e| e.into_inner());
        if !sample_path.is_empty() {
            session.load(sample_path, fallback);
        } else if !state.is_empty() {
            session.load_fl_state(state);
        }
    }
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(raced) = map.get(&instance_id).and_then(Weak::upgrade) {
        return raced;
    }
    map.insert(instance_id, Arc::downgrade(&made));
    made
}

/// Every session alive (dead entries are pruned).
pub fn sessions() -> Vec<Arc<Mutex<Session>>> {
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, weak| weak.upgrade().is_some());
    map.values().filter_map(Weak::upgrade).collect()
}

/// A slot's path changed while its effect kept running: an empty session reads it (see
/// [`Session::follow_path`]); nothing happens when no session is alive.
pub fn follow_path_slot(instance_id: u64, sample_path: &str, state: &[u8], fallback: Option<&ae::Audio>) {
    if let Some(session) = find_session(instance_id) {
        session.lock().unwrap_or_else(|e| e.into_inner()).follow_path(sample_path, state, fallback);
    }
}

/// The slot's processor with its session attached (the effect the host installs): the processor keeps no
/// reference back, so the caller keeps both alive.
pub fn make_processor(
    instance_id: u64,
    sample_path: &str,
    state: &[u8],
    fallback: Option<&ae::Audio>,
    sample_rate: f64,
) -> (Arc<Mutex<Processor>>, Arc<Mutex<Session>>) {
    let session = session_for(instance_id, sample_path, state, fallback);
    let mut processor = Processor::new();
    processor.prepare(sample_rate);
    let processor = Arc::new(Mutex::new(processor));
    session.lock().unwrap_or_else(|e| e.into_inner()).attach(&processor);
    (processor, session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edison_fx::{
        APPEND, LOOP_PLAY, MAX_MINUTES, MAX_TIME, MUTE_INPUT, RECORD_MODE, defaults, max_time_index_of, mode_value, param_text,
    };

    const PPQ_F: f64 = PPQ as f64;

    fn ramp(frames: i64, rate: f64) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        d.audio.channels = vec![vec![0.0f32; frames as usize]; 2];
        for i in 0..frames as usize {
            d.audio.channels[0][i] = (i % 200) as f32 / 400.0;
            d.audio.channels[1][i] = -((i % 300) as f32) / 600.0;
        }
        d
    }

    fn run(p: &mut Processor, params: &Params, level: f32, blocks: usize, n: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; n];
        for _ in 0..blocks {
            let mut l = vec![level; n];
            let mut r = vec![-level; n];
            p.process(&mut l, &mut r, params, 120.0);
            out = l;
        }
        out
    }

    #[test]
    fn the_ring_carries_samples_between_threads() {
        let ring = Ring::new(8);
        assert_eq!(ring.capacity(), 8);
        assert_eq!(ring.available(), 0);
        assert_eq!(ring.write(&[1.0, 2.0, 3.0]), 3);
        assert_eq!(ring.available(), 3);
        let mut out = Vec::new();
        assert_eq!(ring.read_into(&mut out, 2), 2);
        assert_eq!(out, vec![1.0, 2.0]);
        assert_eq!(ring.available(), 1);
        // full: only what fits
        assert_eq!(ring.write(&[4.0; 10]), 7);
        assert_eq!(ring.available(), 8);
        out.clear();
        ring.read_into(&mut out, 100);
        assert_eq!(out, vec![3.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0]);
        ring.write(&[9.0]);
        ring.drop_pending();
        assert_eq!(ring.available(), 0);
    }

    #[test]
    fn idle_passes_the_audio_through_bit_exact() {
        let mut p = Processor::new();
        p.prepare(48000.0);
        let params = defaults();
        let mut seed: u32 = 11;
        for block in 0..60 {
            let n = 1 + (seed % 700) as usize;
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            for i in 0..n {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                l[i] = (seed >> 8) as f32 / 8388608.0 - 1.0;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                r[i] = ((seed >> 8) as f32 / 8388608.0 - 1.0) * 1.0e-30; // (denormal-sized values too)
            }
            let (in_l, in_r) = (l.clone(), r.clone());
            p.set_song_position(block as f64 * 37.0);
            p.set_playing(block % 3 == 0);
            p.process(&mut l, &mut r, &params, 128.0);
            assert_eq!(l, in_l);
            assert_eq!(r, in_r);
        }
        assert_eq!(p.phase(), Phase::Off);
        assert!(p.play_position() < 0.0);
        // …and while it records too (recording only reads the input)
        p.set_recording(true);
        let mut now = params;
        now[RECORD_MODE] = mode_value(Mode::Now);
        let mut l = vec![0.25f32; 256];
        let mut r = vec![-0.5f32; 256];
        p.process(&mut l, &mut r, &now, 128.0);
        assert_eq!((l[0], l[255], r[0], r[255]), (0.25, 0.25, -0.5, -0.5));
        assert_eq!(p.phase(), Phase::Recording);
        p.set_recording(false);
    }

    #[test]
    fn mute_input_silences_the_slot_but_still_records_and_plays() {
        let mut p = Processor::new();
        p.prepare(44100.0);
        let mut params = defaults();
        params[MUTE_INPUT] = 1.0;
        params[RECORD_MODE] = mode_value(Mode::Now);
        let out = run(&mut p, &params, 0.5, 1, 441);
        assert_eq!((out[0], out[440]), (0.0, 0.0));
        p.set_recording(true);
        let out = run(&mut p, &params, 0.5, 3, 441);
        assert_eq!(out[0], 0.0);
        let (mut l, mut r, mut jumps) = (Vec::new(), Vec::new(), Vec::new());
        assert_eq!(p.drain(&mut l, &mut r, &mut jumps, 0), 3 * 441);
        assert_eq!((l.len(), l[0], r[0], l[l.len() - 1]), (3 * 441, 0.5, -0.5, 0.5));
        p.set_recording(false);

        // playback is added after the mute: the clip is heard alone
        let doc = Arc::new(ramp(1000, 44100.0).audio);
        p.play(Some(doc.clone()), false, 1.0);
        let mut pl = vec![0.5f32; 441];
        let mut pr = vec![0.5f32; 441];
        p.process(&mut pl, &mut pr, &params, 120.0);
        for i in 0..441 {
            assert_eq!(pl[i], doc.channels[0][i]);
            assert_eq!(pr[i], doc.channels[1][i]);
        }
        assert!((p.play_position() - 441.0).abs() < 1e-9);
        // unmuted: input + clip
        params[MUTE_INPUT] = 0.0;
        pl.fill(0.5);
        pr.fill(0.5);
        p.process(&mut pl, &mut pr, &params, 120.0);
        assert!((pl[0] - (0.5 + doc.channels[0][441])).abs() < 1e-7);
        // the clip ends: silence added, the position gone
        run(&mut p, &params, 0.0, 3, 441);
        assert!(p.play_position() < 0.0);
        let out = run(&mut p, &params, 0.125, 1, 441);
        assert_eq!((out[0], out[440]), (0.125, 0.125));
        // a looped clip goes round
        p.play(Some(doc.clone()), true, 1.0);
        run(&mut p, &params, 0.0, 5, 441);
        assert!(p.play_position() >= 0.0 && p.play_position() < 1000.0);
        p.play(None, false, 1.0);
        let out = run(&mut p, &params, 0.125, 1, 441);
        assert_eq!(out[0], 0.125);
    }

    #[test]
    fn on_input_keeps_the_pre_roll_and_the_take_is_the_input() {
        let mut p = Processor::new();
        p.prepare(44100.0);
        let params = defaults(); // On input, threshold 0.02
        p.set_recording(true);
        run(&mut p, &params, 0.001, 30, 441); // 0.3 s of near-silence: waiting
        assert_eq!(p.phase(), Phase::Waiting);
        let (mut l, mut r, mut jumps) = (Vec::new(), Vec::new(), Vec::new());
        assert_eq!(p.drain(&mut l, &mut r, &mut jumps, 0), 0);
        run(&mut p, &params, 0.5, 2, 441);
        assert_eq!(p.phase(), Phase::Recording);
        run(&mut p, &params, 0.0, 4, 441); // silence does not stop it
        assert_eq!(p.phase(), Phase::Recording);
        p.drain(&mut l, &mut r, &mut jumps, 0);
        // 0.1 s of pre-roll (4410 frames of the near-silence), the two loud blocks, the four silent ones
        assert_eq!(l.len(), 4410 + 6 * 441);
        assert_eq!((l[0], l[4409], l[4410], r[4410]), (0.001, 0.001, 0.5, -0.5));
        assert_eq!(l[4410 + 2 * 441], 0.0);
        assert!(jumps.is_empty());
        assert_eq!(p.dropped_frames(), 0);
        p.set_recording(false);
        assert_eq!(p.phase(), Phase::Off);
    }

    #[test]
    fn on_play_records_only_while_the_song_plays_and_notes_jumps() {
        let mut p = Processor::new();
        p.prepare(44100.0);
        let mut params = defaults();
        params[RECORD_MODE] = mode_value(Mode::OnPlay);
        p.set_recording(true);
        let ticks_per_block = 441.0 / 44100.0 * (120.0 / 60.0) * PPQ_F;
        let mut tick = 0.0f64;
        let block = |p: &mut Processor, playing: bool, level: f32, tick: &mut f64| {
            p.set_song_position(*tick);
            p.set_playing(playing);
            run(p, &params, level, 1, 441);
            if playing {
                *tick += ticks_per_block;
            }
        };
        for _ in 0..5 {
            block(&mut p, false, 0.5, &mut tick);
        }
        assert_eq!(p.phase(), Phase::Waiting);
        for _ in 0..10 {
            block(&mut p, true, 0.25, &mut tick);
        }
        assert_eq!(p.phase(), Phase::Recording);
        tick = 4.0 * PPQ_F * 8.0; // the song jumps eight bars on
        for _ in 0..10 {
            block(&mut p, true, 0.75, &mut tick);
        }
        for _ in 0..5 {
            block(&mut p, false, 0.5, &mut tick);
        }
        assert_eq!(p.phase(), Phase::Waiting);
        let (mut l, mut r, mut jumps) = (Vec::new(), Vec::new(), Vec::new());
        p.drain(&mut l, &mut r, &mut jumps, 0);
        assert_eq!(l.len(), 20 * 441);
        assert_eq!((l[0], l[10 * 441 - 1], l[10 * 441]), (0.25, 0.25, 0.75));
        // the take's start and the jump
        assert_eq!(jumps, vec![0, 10 * 441]);
        p.set_recording(false);
    }

    #[test]
    fn the_maximum_recording_time_ends_the_take() {
        let mut p = Processor::new();
        p.prepare(1000.0); // (a low rate: one minute is 60000 frames)
        let mut params = defaults();
        params[RECORD_MODE] = mode_value(Mode::Now);
        params[MAX_TIME] = 1.0 / 6.0; // 1 minute
        assert_eq!(max_frames_of(&params, 1000.0), 60000);
        p.set_recording(true);
        run(&mut p, &params, 0.5, 59, 1000);
        assert!(p.is_recording() && !p.reached_limit());
        run(&mut p, &params, 0.5, 3, 1000);
        assert!(!p.is_recording());
        assert!(p.reached_limit());
        let (mut l, mut r, mut jumps) = (Vec::new(), Vec::new(), Vec::new());
        p.drain(&mut l, &mut r, &mut jumps, 0);
        assert_eq!(l.len(), 60000);
        // forever: goes on
        params[MAX_TIME] = 0.0;
        p.set_recording(true);
        assert!(!p.reached_limit());
        run(&mut p, &params, 0.5, 70, 1000);
        assert!(p.is_recording());
        p.set_recording(false);
    }

    #[test]
    fn slave_playback_plays_the_content_at_the_song_time() {
        let mut p = Processor::new();
        p.prepare(44100.0);
        let mut params = defaults();
        params[SLAVE] = 1.0;
        let doc = Arc::new(ramp(44100, 44100.0).audio);
        p.set_content(Some(doc.clone()), 0);

        let (mut l, mut r) = (vec![0.0f32; 441], vec![0.0f32; 441]);
        // stopped: nothing is added
        p.set_playing(false);
        p.set_song_position(0.0);
        p.process(&mut l, &mut r, &params, 120.0);
        assert_eq!(l[5], 0.0);
        // playing from the start of the song: the content from its first frame
        p.set_playing(true);
        p.process(&mut l, &mut r, &params, 120.0);
        for i in 0..441 {
            assert_eq!(l[i], doc.channels[0][i]);
        }
        // the song jumps to 0.5 s (one beat at 120): the content follows
        l.fill(0.0);
        r.fill(0.0);
        p.set_song_position(PPQ_F);
        p.process(&mut l, &mut r, &params, 120.0);
        assert!((l[0] - doc.channels[0][22050]).abs() < 1e-6);
        assert!((r[440] - doc.channels[1][22050 + 440]).abs() < 1e-6);
        // with a selection the content starts at it; "ignore own selection" undoes that
        p.set_content(Some(doc.clone()), 1000);
        l.fill(0.0);
        p.set_song_position(0.0);
        p.process(&mut l, &mut r, &params, 120.0);
        assert!((l[0] - doc.channels[0][1000]).abs() < 1e-6);
        let mut ignoring = params;
        ignoring[IGNORE_OWN_SELECTION] = 1.0;
        l.fill(0.0);
        p.set_song_position(0.0);
        p.process(&mut l, &mut r, &ignoring, 120.0);
        assert!((l[0] - doc.channels[0][0]).abs() < 1e-6);
        assert!((l[7] - doc.channels[0][7]).abs() < 1e-6);
        // past the end of the content: silence
        l.fill(0.0);
        p.set_song_position(16.0 * PPQ_F);
        p.process(&mut l, &mut r, &params, 120.0);
        assert_eq!((l[0], l[440]), (0.0, 0.0));
        // Slave off: the song plays, the content does not
        let mut off = params;
        off[SLAVE] = 0.0;
        p.set_song_position(0.0);
        p.process(&mut l, &mut r, &off, 120.0);
        assert_eq!((l[0], l[440]), (0.0, 0.0));
    }

    #[test]
    fn a_session_records_the_take_into_the_document() {
        let mut p = Processor::new();
        p.prepare(44100.0);
        let mut params = defaults();
        params[RECORD_MODE] = mode_value(Mode::Now);
        let mut session = Session::new(7);
        assert!(session.document().audio.empty() && !session.dirty() && session.path().is_empty());
        let revision = session.revision();
        assert!(session.start(&mut p, true));
        assert!(session.recording());
        run(&mut p, &params, 0.5, 10, 441);
        assert!(session.pump(&mut p));
        assert_eq!(session.take_frames(), 4410);
        assert_eq!(session.preview().audio.frames(), 4410);
        assert!(session.document().audio.empty()); // the document changes when the take ends
        run(&mut p, &params, 0.25, 10, 441);
        session.stop(&mut p);
        assert!(!session.recording() && !p.is_recording());
        assert_eq!(session.document().audio.frames(), 8820);
        assert_eq!((session.document().audio.channels[0][0], session.document().audio.channels[0][8819]), (0.5, 0.25));
        assert!(session.dirty());
        assert_ne!(session.revision(), revision);

        // a second take with Append: after the first; without: instead of it
        assert!(session.start(&mut p, true));
        assert_eq!(session.take_start(), 8820);
        run(&mut p, &params, 0.75, 5, 441);
        session.stop(&mut p);
        assert_eq!(session.document().audio.frames(), 8820 + 2205);
        assert_eq!(session.document().audio.channels[0][8820], 0.75);
        assert!(session.start(&mut p, false));
        assert_eq!(session.take_start(), 0);
        run(&mut p, &params, 0.125, 5, 441);
        session.stop(&mut p);
        assert_eq!(session.document().audio.frames(), 2205);
        assert_eq!(session.document().audio.channels[0][0], 0.125);

        // a recording with nothing in it leaves the audio alone
        assert!(session.start(&mut p, false));
        session.stop(&mut p);
        assert_eq!(session.document().audio.frames(), 2205);
    }

    #[test]
    fn a_session_round_trips_through_its_wav() {
        let dir = std::env::temp_dir().join(format!("lynx-edison-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take.wav").to_string_lossy().into_owned();

        let mut session = Session::new(1);
        let mut doc = ramp(5000, 48000.0);
        ae::add_marker(&mut doc, 1200, "verse");
        ae::add_marker(&mut doc, 3000, "");
        ae::set_loop(&mut doc, ae::Range::new(500, 4000));
        session.set_document(doc.clone());
        assert!(session.dirty());
        assert!(session.save(&path));
        assert!(!session.dirty());
        assert_eq!(session.path(), path);

        // "opened again": another session reads the file
        let mut loaded = Session::new(2);
        loaded.load(&path, None);
        let got = loaded.document().clone();
        assert_eq!(got.audio.sample_rate, 48000.0);
        assert_eq!((got.audio.num_channels(), got.audio.frames()), (2, 5000));
        assert_eq!(got.audio.channels, doc.audio.channels); // 32-bit float: bit for bit
        assert_eq!(got.markers.len(), 2);
        assert_eq!((got.markers[0].start, got.markers[0].name.as_str(), got.markers[1].start), (1200, "verse", 3000));
        assert_eq!((got.loop_start, got.loop_end), (500, 4000));
        assert!(!loaded.dirty());

        // a path that changes under a running effect: one that holds audio keeps it
        let other = dir.join("other.wav").to_string_lossy().into_owned();
        assert!(Session::new(3).save("")); // nothing to write: true
        let mut writer = Session::new(4);
        writer.set_document(ramp(700, 44100.0));
        assert!(writer.save(&other));
        loaded.follow_path(&other, &[], None);
        assert_eq!(loaded.document().audio.frames(), 5000);
        assert_eq!(loaded.path(), path);
        loaded.follow_path(&dir.join("missing.wav").to_string_lossy(), &[], None);
        assert_eq!(loaded.document().audio.frames(), 5000);
        loaded.set_document(ae::Document::new());
        assert!(loaded.save(""));
        loaded.follow_path(&other, &[], None);
        assert_eq!((loaded.document().audio.frames(), loaded.path()), (700, other.as_str()));
        assert!(!loaded.dirty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_registry_finds_or_makes_one_session_per_instance() {
        let a = session_for(9_001, "", &[], None);
        let b = session_for(9_001, "", &[], None);
        assert!(Arc::ptr_eq(&a, &b), "the same instance, the same session");
        assert!(find_session(9_001).is_some());
        assert!(sessions().iter().any(|s| Arc::ptr_eq(s, &a)));
        // an attached processor hears the document change as slave content
        let (processor, session) = make_processor(9_002, "", &[], None, 44100.0);
        {
            let mut s = session.lock().unwrap();
            s.set_document(ramp(44100, 44100.0));
            s.set_slave_offset(0);
        }
        let mut params = defaults();
        params[SLAVE] = 1.0;
        let mut p = processor.lock().unwrap();
        p.set_playing(true);
        p.set_song_position(0.0);
        let (mut l, mut r) = (vec![0.0f32; 441], vec![0.0f32; 441]);
        p.process(&mut l, &mut r, &params, 120.0);
        let doc = session.lock().unwrap().document().audio.channels[0].clone();
        assert_eq!(l[10], doc[10]);
        // follow_path_slot on an unknown instance is a no-op
        follow_path_slot(9_999, "x.wav", &[], None);
        assert!(find_session(9_999).is_none());
    }

    #[test]
    fn the_parameter_texts() {
        let p = defaults();
        assert_eq!(param_text(RECORD_MODE, p[RECORD_MODE]), "On input");
        assert_eq!(param_text(MAX_TIME, p[MAX_TIME]), "30 min");
        assert_eq!(param_text(NOISE_THRESHOLD, 0.0), "-inf dB");
        assert_eq!(param_text(APPEND, 1.0), "on");
        assert_eq!(param_text(MUTE_INPUT, 0.0), "off");
        assert_eq!(max_time_index_of(&p), 5);
        assert_eq!(MAX_MINUTES[5], 30);
    }
}
