//! The file-preview player's pure logic. Port of `src/engine/PreviewPlayer.{h,cpp}` (the audio
//! graph node that plays a sample-browser / audio-editor preview outside the song), over a
//! plain stereo sample instead of JUCE's `AudioProcessor` + `SampleData`: `play`,
//! `play_browser` (with its range and 10 ms fade-out), `play_scrub`, the "preview in time"
//! beat wait, looping, editor/browser volumes — rendered with the FL resampler kernel
//! (`flresampler`).
//!
//! Boundary: the Cue-out routing in `processBlock` (Live's Cue mode through the hardware
//! buses) needs the device graph, so `render_block` is the whole node here; the transport is a
//! snapshot the caller refreshes (`set_transport`) instead of a pointer read per block.

use std::sync::Arc;

use crate::flresampler::{self, Kernel};

/// A stereo sample to preview (the C++ `SampleData`'s frames / left / right / sample rate).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewSample {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: f64,
}

impl PreviewSample {
    pub fn frames(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn new(left: Vec<f32>, right: Vec<f32>, sample_rate: f64) -> Self {
        Self { left, right, sample_rate }
    }
}

/// Where the song transport is, for an on-beat Browser preview.
#[derive(Clone, Copy, Debug, Default)]
pub struct TransportPos {
    pub playing: bool,
    /// The transport's playhead, in ticks.
    pub position_ticks: f64,
    /// Song ticks per output sample.
    pub ticks_per_sample: f64,
}

const PPQ: f64 = 960.0;

/// How many samples until the next beat (round 190aq: the sample starts when the next beat is
/// heard; a stopped transport means it starts at once, which is 0 samples away).
pub fn samples_to_next_beat(position_ticks: f64, ticks_per_sample: f64, latency_samples: i32) -> f64 {
    if !(ticks_per_sample > 0.0) {
        return 0.0;
    }
    let heard = position_ticks - latency_samples as f64 * ticks_per_sample;
    let mut phase = heard % PPQ;
    if phase < 0.0 {
        phase += PPQ;
    }
    if phase < 1.0e-9 {
        return 0.0;
    }
    (PPQ - phase) / ticks_per_sample
}

// --- Browser preview range (core/BrowserSend.h, browserpreview) ---------------------------------------------------

/// FL's preview length default: 5 seconds of a file unless "Full sample preview" is on.
pub const BROWSER_PREVIEW_SECONDS: f64 = 5.0;

/// The part of a file of `frames` frames at `sample_rate` a preview plays: from
/// `start_fraction` (0..1) for `seconds`, or to the end when `full`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrowserRange {
    /// First frame.
    pub start: i64,
    /// One past the last frame played.
    pub end: i64,
    /// Ends before the file does (a short fade-out there, no click).
    pub capped: bool,
}

pub fn browser_range(frames: i64, sample_rate: f64, start_fraction: f64, full: bool, seconds: f64) -> BrowserRange {
    if frames <= 0 {
        return BrowserRange::default();
    }
    let clamped = start_fraction.clamp(0.0, 1.0);
    let start = (frames as f64 * clamped) as i64;
    let start = start.min(frames - 1);
    let mut range = BrowserRange { start, end: frames, capped: false };
    if !full && sample_rate > 0.0 && seconds > 0.0 {
        let limit = (seconds * sample_rate + 0.5) as i64;
        if start + limit < frames {
            range.end = start + limit;
            range.capped = true;
        }
    }
    range
}

/// The fade-out at a capped end, in device samples (10 ms).
pub fn fade_samples(device_rate: f64) -> i64 {
    ((device_rate * 0.01) as i64).max(1)
}

/// The gain of a sample `left` samples before a capped end.
pub fn fade_gain(left: f64, fade: i64) -> f32 {
    if left >= fade as f64 {
        1.0
    } else {
        (left.max(0.0) / fade.max(1) as f64) as f32
    }
}

/// Plays a file preview (the audio thread's view: `play` swaps a pending sample in at the next
/// block). `render_block` writes a stereo block (left/right slices of equal length).
pub struct PreviewPlayer {
    current: Option<Arc<PreviewSample>>,
    pending: Option<Arc<PreviewSample>>,
    has_pending: bool,
    pending_loop: bool,
    looping: bool,
    pending_gain: f32,
    gain: f32,
    pending_browser: bool,
    browser: bool,
    pending_on_beat: bool,
    waiting_for_beat: bool,
    transport: Option<TransportPos>,
    sync_latency: i32,
    beat_starts: i32,
    pending_editor: bool,
    editor: bool,
    pending_scrub: bool,
    scrubbing: bool,
    scrub_speed: f64,
    pending_start: i64,
    pending_end: i64,
    next_start: i64,
    next_end: i64,
    pending_fade: bool,
    next_fade: bool,
    fading: bool,
    end_position: f64,
    volume: f32,
    editor_volume: f32,
    play_position: f64,
    position: f64,
    device_rate: f64,
    kernel: Kernel,
    tap_l: [f32; 1024],
    tap_r: [f32; 1024],
}

impl Default for PreviewPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewPlayer {
    pub fn new() -> Self {
        let mut kernel = Kernel::default();
        kernel.set_quality(flresampler::LIVE_QUALITY);
        Self {
            current: None,
            pending: None,
            has_pending: false,
            pending_loop: false,
            looping: false,
            pending_gain: 0.8,
            gain: 0.8,
            pending_browser: false,
            browser: false,
            pending_on_beat: false,
            waiting_for_beat: false,
            transport: None,
            sync_latency: 0,
            beat_starts: 0,
            pending_editor: false,
            editor: false,
            pending_scrub: false,
            scrubbing: false,
            scrub_speed: 0.0,
            pending_start: 0,
            pending_end: 0,
            next_start: 0,
            next_end: 0,
            pending_fade: false,
            next_fade: false,
            fading: false,
            end_position: -1.0,
            volume: 1.0,
            editor_volume: 1.0,
            play_position: -1.0,
            position: 0.0,
            device_rate: 44100.0,
            kernel,
            tap_l: [0.0; 1024],
            tap_r: [0.0; 1024],
        }
    }

    pub fn prepare_to_play(&mut self, sample_rate: f64) {
        self.device_rate = sample_rate;
    }

    /// `None` to stop. `editor`: the Audio Editor's playback, whose level also follows its
    /// volume knob while it plays. `start_frame`: where it starts in the sample.
    pub fn play(&mut self, sample: Option<Arc<PreviewSample>>, loop_: bool, gain: f32, editor: bool, start_frame: i64) {
        self.pending = sample;
        self.pending_loop = loop_;
        self.pending_gain = gain;
        self.pending_browser = false;
        self.pending_on_beat = false;
        self.pending_editor = editor;
        self.pending_start = start_frame.max(0);
        self.pending_end = 0;
        self.pending_fade = false;
        self.pending_scrub = false;
        self.has_pending = true;
    }

    /// Edison's Scrub button: the editor's sample from `start_frame` at `set_scrub_speed` (× the
    /// normal rate; negative = backward; 0 = held and silent), held at the ends instead of
    /// stopping. `play` / `play_browser` / `play(None)` end it.
    pub fn play_scrub(&mut self, sample: Option<Arc<PreviewSample>>, start_frame: i64, gain: f32) {
        self.scrub_speed = 0.0; // (FL: a press starts paused)
        self.pending = sample;
        self.pending_loop = false;
        self.pending_gain = gain;
        self.pending_browser = false;
        self.pending_on_beat = false;
        self.pending_editor = true;
        self.pending_start = start_frame.max(0);
        self.pending_end = 0;
        self.pending_fade = false;
        self.pending_scrub = true;
        self.has_pending = true;
    }

    pub fn set_scrub_speed(&mut self, speed: f64) {
        self.scrub_speed = speed;
    }

    /// A Browser preview: like `play`, and the level also follows the preview volume
    /// (`set_volume`). `on_beat`: while the transport plays, the sample starts when the next
    /// beat is heard; with the transport stopped it starts at once.
    pub fn play_browser(&mut self, sample: Option<Arc<PreviewSample>>, gain: f32, on_beat: bool) {
        self.pending_start = std::mem::take(&mut self.next_start);
        self.pending_end = std::mem::take(&mut self.next_end);
        self.pending_fade = std::mem::take(&mut self.next_fade);
        self.pending = sample;
        self.pending_loop = false;
        self.pending_gain = gain;
        self.pending_browser = true;
        self.pending_on_beat = on_beat;
        self.pending_editor = false;
        self.pending_scrub = false;
        self.has_pending = true;
    }

    /// The part of the sample a Browser preview plays, in frames — from `start_frame` to
    /// `end_frame` (exclusive; <= 0: the end), with a 10 ms fade-out when `fade_out`. Applies
    /// to the next `play_browser`.
    pub fn set_browser_range(&mut self, start_frame: i64, end_frame: i64, fade_out: bool) {
        self.next_start = start_frame;
        self.next_end = end_frame;
        self.next_fade = fade_out;
    }

    /// The transport whose beats an `on_beat` preview waits for (`None`: none, it starts at
    /// once).
    pub fn set_transport(&mut self, transport: Option<TransportPos>) {
        self.transport = transport;
    }

    /// How late the song is heard against the transport (the PDC total, in samples).
    pub fn set_sync_latency(&mut self, samples: i32) {
        self.sync_latency = samples;
    }

    /// How many previews started on a beat (diagnostics, tests).
    pub fn beat_starts(&self) -> i32 {
        self.beat_starts
    }

    /// The Browser's preview volume as a gain. Applies at once.
    pub fn set_volume(&mut self, gain: f32) {
        self.volume = gain;
    }

    /// The Audio Editor's playback volume as a gain. Applies at once.
    pub fn set_editor_volume(&mut self, gain: f32) {
        self.editor_volume = gain;
    }

    /// The frame being played in the current sample, or -1 when nothing plays.
    pub fn get_play_position(&self) -> f64 {
        self.play_position
    }

    pub fn render_block(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        for v in out_l.iter_mut().chain(out_r.iter_mut()) {
            *v = 0.0;
        }
        let n = out_l.len().min(out_r.len());
        let (out_l, out_r) = (&mut out_l[..n], &mut out_r[..n]);
        if n < 2 {
            // (the C++ node needs a stereo buffer; a shorter one renders nothing)
            if self.has_pending || self.current.is_some() {
                self.swap_pending();
            }
            self.play_position = -1.0;
            return;
        }

        if self.has_pending {
            self.swap_pending();
        }

        // "Preview in time": while the transport plays, the sample starts where the next beat
        // is heard — inside this block, or it keeps waiting; a stopped transport (or none)
        // starts it at once
        let mut start_at = 0usize;
        if self.waiting_for_beat {
            match self.transport {
                None => self.waiting_for_beat = false,
                Some(t) if !t.playing || self.current.is_none() => self.waiting_for_beat = false,
                Some(t) => {
                    let wait = samples_to_next_beat(t.position_ticks, t.ticks_per_sample, self.sync_latency);
                    if wait >= n as f64 {
                        self.play_position = 0.0; // (about to play: the Browser shows it as playing)
                        return;
                    }
                    start_at = (wait.round() as i64).clamp(0, n as i64 - 1) as usize;
                    self.waiting_for_beat = false;
                    self.beat_starts += 1;
                }
            }
        }

        let Some(current) = self.current.clone() else {
            self.play_position = -1.0;
            return;
        };
        let frames = current.frames();
        if frames < 2 {
            self.play_position = -1.0;
            return;
        }
        let l = &current.left;
        let r = &current.right;
        let file_last = (frames - 1) as f64;
        let last = if self.end_position > 0.0 && self.end_position < file_last { self.end_position } else { file_last };
        let rate = if self.device_rate > 0.0 { current.sample_rate / self.device_rate } else { 1.0 };
        let level = self.gain
            * if self.browser {
                self.volume
            } else if self.editor {
                self.editor_volume
            } else {
                1.0
            };

        if self.scrubbing {
            // Edison's Scrub: held at the ends instead of stopping
            let speed = rate * self.scrub_speed;
            self.kernel.set_speed(rate.max(speed.abs()));
            let half = self.kernel.half_width.max(1) as i64;
            let last_frame = last as i64;
            for i in 0..n {
                if speed == 0.0 {
                    break; // (paused: silent)
                }
                let whole = flresampler::whole_frames(self.position);
                let frac = self.position - whole as f64;
                for t in 0..2 * half {
                    let q = (whole - half + 1 + t).clamp(0, last_frame) as usize;
                    self.tap_l[t as usize] = l[q];
                    self.tap_r[t as usize] = r[q];
                }
                let hw = self.kernel.half_width as usize;
                let (yl, yr) = flresampler::interpolate(&self.kernel, &self.tap_l[..2 * hw], &self.tap_r[..2 * hw], frac);
                out_l[i] = level * yl;
                out_r[i] = level * yr;
                self.position = (self.position + speed).clamp(0.0, last);
            }
            self.play_position = self.position;
            return;
        }

        self.kernel.set_speed(rate);
        let half = self.kernel.half_width.max(1) as i64;
        let last_frame = last as i64;
        let mut i = start_at;
        while i < n && self.position < last {
            let whole = flresampler::whole_frames(self.position);
            let frac = self.position - whole as f64;
            let (yl, yr) = if rate == 1.0 && frac == 0.0 {
                (l[whole as usize], r[whole as usize])
            } else if whole - half + 1 >= 0 && whole + half <= last_frame && !self.looping {
                let a = (whole - half + 1) as usize;
                let hw = self.kernel.half_width as usize;
                flresampler::interpolate(&self.kernel, &l[a..a + 2 * hw], &r[a..a + 2 * hw], frac)
            } else {
                for t in 0..2 * half {
                    let mut q = whole - half + 1 + t;
                    if self.looping && last_frame > 0 {
                        q = ((q % last_frame) + last_frame) % last_frame;
                    }
                    let q = q.clamp(0, last_frame) as usize;
                    self.tap_l[t as usize] = l[q];
                    self.tap_r[t as usize] = r[q];
                }
                let hw = self.kernel.half_width as usize;
                flresampler::interpolate(&self.kernel, &self.tap_l[..2 * hw], &self.tap_r[..2 * hw], frac)
            };
            let mut g = level;
            if self.fading {
                // a capped preview fades out over its last 10 ms (no click at the cut)
                g *= fade_gain((last - self.position) / rate.max(f64::MIN_POSITIVE), fade_samples(self.device_rate));
            }
            out_l[i] = g * yl;
            out_r[i] = g * yr;
            self.position += rate;
            if self.looping && self.position >= last {
                self.position -= last;
            }
            i += 1;
        }
        self.play_position = if self.position < last { self.position } else { -1.0 };
    }

    fn swap_pending(&mut self) {
        self.current = self.pending.take();
        self.has_pending = false;
        self.looping = self.pending_loop;
        self.gain = self.pending_gain;
        self.browser = self.pending_browser;
        self.editor = self.pending_editor;
        self.scrubbing = self.pending_scrub;
        self.waiting_for_beat = self.pending_on_beat;
        self.position = 0.0;
        self.end_position = -1.0;
        self.fading = false;
        if let Some(current) = &self.current {
            let frames = current.frames();
            if frames > 1 {
                let frames_i = frames as i64;
                self.position = self.pending_start.clamp(0, frames_i - 1) as f64;
                if self.pending_end > 0 && self.pending_end < frames_i {
                    self.end_position = self.pending_end as f64;
                    self.fading = self.pending_fade;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(frames: usize, rate: f64) -> Arc<PreviewSample> {
        Arc::new(PreviewSample::new(
            (0..frames).map(|i| i as f32 / frames as f32).collect(),
            (0..frames).map(|i| i as f32 / frames as f32).collect(),
            rate,
        ))
    }

    #[test]
    fn plays_at_the_device_rate_and_stops() {
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        p.play(Some(sample(10, 100.0)), false, 1.0, false, 0);
        let (mut l, mut r) = (vec![0.0; 4], vec![0.0; 4]);
        p.render_block(&mut l, &mut r);
        assert!((l[0]).abs() < 1e-4, "first frame is frame 0: {l:?}");
        assert!(l[3] > l[0]);
        assert_eq!(p.get_play_position(), 4.0);
        p.render_block(&mut l, &mut r);
        p.render_block(&mut l, &mut r);
        assert_eq!(p.get_play_position(), -1.0, "past the end it stops");

        // stopping swaps in silence at the next block
        p.play(Some(sample(10, 100.0)), false, 1.0, false, 0);
        p.render_block(&mut l, &mut r);
        p.play(None, false, 1.0, false, 0);
        p.render_block(&mut l, &mut r);
        assert!(l.iter().all(|v| *v == 0.0));
        assert_eq!(p.get_play_position(), -1.0);
    }

    #[test]
    fn loops_and_honours_the_browser_range() {
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        p.play(Some(sample(4, 100.0)), true, 1.0, false, 0);
        let (mut l, mut r) = (vec![0.0; 3], vec![0.0; 3]);
        p.render_block(&mut l, &mut r);
        assert!(p.get_play_position() >= 0.0, "a loop never ends");

        // a capped browser range ends at its end frame (and fades there)
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        p.set_browser_range(0, 3, true);
        p.play_browser(Some(sample(100, 100.0)), 1.0, false);
        let (mut l, mut r) = (vec![0.0; 8], vec![0.0; 8]);
        p.render_block(&mut l, &mut r);
        assert_eq!(p.get_play_position(), -1.0, "the capped range is over");
        assert!(l[2] < l[1] + 0.02, "fading near the cap: {l:?}");
    }

    #[test]
    fn an_on_beat_preview_waits_for_the_beat() {
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        // transport playing, half a beat (480 ticks) away, 1 tick per sample -> waits 480 samples
        p.set_transport(Some(TransportPos { playing: true, position_ticks: 480.0, ticks_per_sample: 1.0 }));
        p.play_browser(Some(sample(100, 100.0)), 1.0, true);
        let (mut l, mut r) = (vec![9.0; 16], vec![9.0; 16]);
        p.render_block(&mut l, &mut r);
        assert!(l.iter().all(|v| *v == 0.0), "still waiting");
        assert_eq!(p.get_play_position(), 0.0);
        assert_eq!(p.beat_starts(), 0);

        // 10 samples to the beat: starts inside the block at sample 10
        p.set_transport(Some(TransportPos { playing: true, position_ticks: 950.0, ticks_per_sample: 1.0 }));
        p.render_block(&mut l, &mut r);
        assert_eq!(p.beat_starts(), 1);
        assert!(l[..10].iter().all(|v| *v == 0.0));
        assert!(l[10] != 0.0 || l[11] != 0.0);

        // a stopped transport starts at once
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        p.set_transport(Some(TransportPos { playing: false, position_ticks: 0.0, ticks_per_sample: 1.0 }));
        p.play_browser(Some(sample(100, 100.0)), 1.0, true);
        let (mut l, mut r) = (vec![0.0; 4], vec![0.0; 4]);
        p.render_block(&mut l, &mut r);
        assert!(l[1] != 0.0 || l[2] != 0.0);
    }

    #[test]
    fn scrub_moves_at_its_speed_and_holds_at_the_ends() {
        let mut p = PreviewPlayer::new();
        p.prepare_to_play(100.0);
        p.play_scrub(Some(sample(100, 100.0)), 50, 1.0);
        p.set_scrub_speed(1.0);
        let (mut l, mut r) = (vec![0.0; 4], vec![0.0; 4]);
        p.render_block(&mut l, &mut r);
        assert!((p.get_play_position() - 54.0).abs() < 1.0, "scrubbed forward: {}", p.get_play_position());

        p.set_scrub_speed(0.0);
        p.render_block(&mut l, &mut r);
        assert!(l.iter().all(|v| *v == 0.0), "held and silent");

        p.set_scrub_speed(-1000.0);
        p.render_block(&mut l, &mut r);
        assert_eq!(p.get_play_position(), 0.0, "held at the start");
    }

    #[test]
    fn browser_range_and_fades_match_fl() {
        let full = browser_range(1000, 100.0, 0.0, true, BROWSER_PREVIEW_SECONDS);
        assert_eq!((full.start, full.end, full.capped), (0, 1000, false));
        let capped = browser_range(100000, 100.0, 0.5, false, BROWSER_PREVIEW_SECONDS);
        assert_eq!((capped.start, capped.end, capped.capped), (50000, 50500, true));
        assert_eq!(browser_range(0, 100.0, 0.0, false, 5.0).end, 0);
        assert_eq!(fade_samples(44100.0), 441);
        assert_eq!(fade_gain(1000.0, 441), 1.0);
        assert_eq!(fade_gain(0.0, 441), 0.0);
        assert!((fade_gain(220.5, 441) - 0.5).abs() < 1e-6);

        assert_eq!(samples_to_next_beat(0.0, 1.0, 0), 0.0);
        assert_eq!(samples_to_next_beat(480.0, 1.0, 0), 480.0);
        assert_eq!(samples_to_next_beat(0.0, 0.0, 0), 0.0);
        assert!((samples_to_next_beat(100.0, 2.0, 10) - 440.0).abs() < 1e-9);
    }
}
