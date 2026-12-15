//! Port of `src/engine/PreviewPlayer.{h,cpp}`: the graph node playing a file preview outside the song.
//!
//! JUCE's `AudioProcessor` becomes a plain player rendering into caller buffers; FL's sinc kernel
//! (`flrs::`) is the boundary — playback resamples linearly (the same stand-in the metronome uses),
//! so a rate-mismatched file is not yet bit-identical to FL's. Everything else is ported: the pending
//! swap, loop / browser / editor gains, the Browser range with its 10 ms fade, "preview in time"
//! (wait for the next beat), Edison scrub and the play position.

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use lynx_engine_e::transport::AtomicF64;

fn load_f32(a: &AtomicU32) -> f32 { f32::from_bits(a.load(Ordering::Relaxed)) }
fn store_f32(a: &AtomicU32, v: f32) { a.store(v.to_bits(), Ordering::Relaxed); }
use std::sync::{Arc, Mutex};

use lynx_engine::time_stretch::SampleData;

pub const PPQ: f64 = 960.0;

/// `previewtempo::samplesToNextBeat` (`src/core/PreviewTempo.h`).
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

/// `browserpreview::fadeSamples` / `fadeGain` (`src/core/BrowserSend.h`): a 10 ms fade at a capped end.
pub fn fade_samples(device_rate: f64) -> i32 {
    ((device_rate * 0.01) as i32).max(1)
}
pub fn fade_gain(left: f64, fade: i32) -> f32 {
    if left >= fade as f64 { 1.0 } else { (left / fade as f64).max(0.0) as f32 }
}

/// What an on-beat preview watches: the transport atomics it needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct BeatSource {
    pub playing: bool,
    pub position_ticks: f64,
    pub ticks_per_sample: f64,
}

#[derive(Clone, Copy)]
struct Pending {
    looping: bool,
    browser: bool,
    editor: bool,
    scrub: bool,
    on_beat: bool,
    gain: f32,
    start: i64,
    end: i64,
    fade: bool,
}

/// The preview player. `play*` is the UI thread, `render_block` the audio thread (as in the C++).
#[derive(Default)]
pub struct PreviewPlayer {
    pending: Mutex<Option<(Option<Arc<SampleData>>, Pending)>>,
    current: Option<Arc<SampleData>>,
    looping: bool,
    browser: bool,
    editor: bool,
    scrubbing: bool,
    waiting_for_beat: bool,
    gain: f32,
    position: f64,
    end_position: f64,
    fading: bool,
    device_rate: f64,
    next_range: Mutex<(i64, i64, bool)>,
    volume: AtomicU32,
    editor_volume: AtomicU32,
    scrub_speed: AtomicF64,
    play_position: AtomicF64,
    sync_latency: AtomicI32,
    beat_starts: AtomicU32,
    beat_source: Mutex<Option<BeatSource>>,
}

impl PreviewPlayer {
    pub fn new() -> Self {
        Self {
            device_rate: 44100.0,
            gain: 0.8,
            volume: AtomicU32::new(1.0f32.to_bits()),
            editor_volume: AtomicU32::new(1.0f32.to_bits()),
            scrub_speed: AtomicF64::new(0.0),
            play_position: AtomicF64::new(-1.0),
            end_position: -1.0,
            ..Self::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn queue(&self, sample: Option<Arc<SampleData>>, p: Pending) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some((sample, p));
    }

    /// `play`: nullptr stops. `start_frame` is clamped when the block starts.
    pub fn play(&self, sample: Option<Arc<SampleData>>, loop_: bool, gain: f32, editor: bool, start_frame: i64) {
        self.queue(sample, Pending { looping: loop_, gain, editor, start: start_frame.max(0), end: 0, fade: false, browser: false, scrub: false, on_beat: false });
    }

    pub fn play_scrub(&self, sample: Option<Arc<SampleData>>, start_frame: i64, gain: f32) {
        self.scrub_speed.store(0.0, Ordering::Relaxed);
        self.queue(sample, Pending { looping: false, gain, editor: true, start: start_frame.max(0), end: 0, fade: false, browser: false, scrub: true, on_beat: false });
    }

    /// `playBrowser`: the range set by [`Self::set_browser_range`] applies to this preview only.
    pub fn play_browser(&self, sample: Option<Arc<SampleData>>, gain: f32, on_beat: bool) {
        let mut range = self.next_range.lock().unwrap_or_else(|e| e.into_inner());
        let (start, end, fade) = std::mem::take(&mut *range);
        drop(range);
        self.queue(sample, Pending { looping: false, gain, editor: false, start, end, fade, browser: true, scrub: false, on_beat });
    }

    pub fn set_browser_range(&self, start: i64, end: i64, fade_out: bool) {
        *self.next_range.lock().unwrap_or_else(|e| e.into_inner()) = (start, end, fade_out);
    }

    pub fn set_transport(&self, source: Option<BeatSource>) {
        *self.beat_source.lock().unwrap_or_else(|e| e.into_inner()) = source;
    }
    pub fn set_sync_latency(&self, samples: i32) {
        self.sync_latency.store(samples, Ordering::Relaxed);
    }
    pub fn beat_starts(&self) -> i32 {
        self.beat_starts.load(Ordering::Relaxed) as i32
    }
    pub fn set_volume(&self, gain: f32) {
        store_f32(&self.volume, gain);
    }
    pub fn set_editor_volume(&self, gain: f32) {
        store_f32(&self.editor_volume, gain);
    }
    pub fn set_scrub_speed(&self, speed: f64) {
        self.scrub_speed.store(speed, Ordering::Relaxed);
    }
    pub fn get_play_position(&self) -> f64 {
        self.play_position.load(Ordering::Relaxed)
    }
    pub fn prepare(&mut self, sample_rate: f64) {
        self.device_rate = sample_rate;
    }
    pub fn stop(&self) {
        self.play(None, false, 0.8, false, 0);
    }

    fn take_pending(&mut self) {
        let Some((sample, p)) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        self.current = sample;
        self.looping = p.looping;
        self.gain = p.gain;
        self.browser = p.browser;
        self.editor = p.editor;
        self.scrubbing = p.scrub;
        self.waiting_for_beat = p.on_beat;
        self.position = 0.0;
        self.end_position = -1.0;
        self.fading = false;
        if let Some(s) = &self.current {
            if s.frames() > 1 {
                let frames = s.frames();
                self.position = p.start.clamp(0, frames - 1) as f64;
                if p.end > 0 && p.end < frames {
                    self.end_position = p.end as f64;
                    self.fading = p.fade;
                }
            }
        }
    }

    /// `processBlock`: stereo is written to `out[0]`/`out[1]` (mono content duplicated); <2 channels or
    /// <2 frames means silence, as in the C++.
    pub fn render_block(&mut self, out: &mut [&mut [f32]]) {
        for ch in out.iter_mut() {
            ch.fill(0.0);
        }
        self.take_pending();

        let mut start_at = 0usize;
        if self.waiting_for_beat {
            let source = *self.beat_source.lock().unwrap_or_else(|e| e.into_inner());
            let frames = out.first().map(|c| c.len()).unwrap_or(0);
            match source {
                None => self.waiting_for_beat = false,
                Some(t) if !t.playing => self.waiting_for_beat = false,
                Some(t) => {
                    let wait = samples_to_next_beat(t.position_ticks, t.ticks_per_sample, self.sync_latency.load(Ordering::Relaxed));
                    if wait >= frames as f64 {
                        self.play_position.store(0.0, Ordering::Relaxed);
                        return;
                    }
                    start_at = (wait.round() as i64).clamp(0, frames.saturating_sub(1).max(0) as i64) as usize;
                    self.waiting_for_beat = false;
                    self.beat_starts.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let Some(sample) = self.current.clone() else {
            self.play_position.store(-1.0, Ordering::Relaxed);
            return;
        };
        if sample.frames() < 2 || out.len() < 2 || out[0].is_empty() {
            self.play_position.store(-1.0, Ordering::Relaxed);
            return;
        }
        let (l, r): (&[f32], &[f32]) = (&sample.left, if sample.right.is_empty() { &sample.left } else { &sample.right });
        let file_last = (sample.frames() - 1) as f64;
        let last = if self.end_position > 0.0 && self.end_position < file_last { self.end_position } else { file_last };
        let rate = if self.device_rate > 0.0 { sample.sample_rate / self.device_rate } else { 1.0 };
        let level = self.gain
            * if self.browser {
                load_f32(&self.volume)
            } else if self.editor {
                load_f32(&self.editor_volume)
            } else {
                1.0
            };
        let frames = out[0].len().min(out[1].len());
        let at = |pos: f64| -> (f32, f32) {
            let whole = pos.floor().clamp(0.0, file_last) as usize;
            let frac = (pos - whole as f64).clamp(0.0, 1.0) as f32;
            let yl = l[whole] * (1.0 - frac) + l[(whole + 1).min(l.len() - 1)] * frac;
            let yr = r[whole] * (1.0 - frac) + r[(whole + 1).min(r.len() - 1)] * frac;
            (yl, yr)
        };

        if self.scrubbing {
            let speed = rate * self.scrub_speed.load(Ordering::Relaxed);
            let (o0, o1) = out.split_at_mut(1);
            for slot in o0[0].iter_mut().zip(o1[0].iter_mut()).take(frames) {
                if speed == 0.0 {
                    break;
                }
                let (yl, yr) = at(self.position);
                *slot.0 = level * yl;
                *slot.1 = level * yr;
                self.position = (self.position + speed).clamp(0.0, last);
            }
            self.play_position.store(self.position, Ordering::Relaxed);
            return;
        }

        let fade = fade_samples(self.device_rate);
        for i in start_at..frames {
            if self.position >= last && !self.looping {
                break;
            }
            let (yl, yr) = at(self.position.min(last));
            let mut g = level;
            if self.fading {
                g *= fade_gain((last - self.position) / rate.max(1e-12), fade);
            }
            out[0][i] = g * yl;
            out[1][i] = g * yr;
            self.position += rate;
            if self.looping && self.position >= last && last > 0.0 {
                self.position -= last;
                if self.position >= last {
                    self.position = 0.0;
                }
            }
        }
        self.play_position.store(if self.position < last { self.position } else { -1.0 }, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(rate: f64, l: &[f32], r: &[f32]) -> Arc<SampleData> {
        Arc::new(SampleData { sample_rate: rate, left: l.to_vec(), right: r.to_vec(), ..Default::default() })
    }

    #[test]
    fn plays_at_gain_and_stops_at_the_end() {
        let mut p = PreviewPlayer::new();
        p.prepare(48000.0);
        p.play(Some(sample(48000.0, &[0.0, 0.5, -0.5, 0.25], &[])), false, 0.8, false, 0);
        let mut l = [0f32; 6];
        let mut r = [0f32; 6];
        p.render_block(&mut [&mut l, &mut r]);
        assert_eq!(l[0], 0.0);
        assert!((l[1] - 0.4).abs() < 1e-6);
        assert_eq!(l, r); // mono duplicated
        assert_eq!(p.get_play_position(), -1.0); // past the last frame
        p.render_block(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn loops_and_applies_browser_volume_and_range_fade() {
        let mut p = PreviewPlayer::new();
        p.prepare(1000.0);
        p.set_volume(0.5);
        p.set_browser_range(0, 3, true);
        p.play_browser(Some(sample(1000.0, &[1.0, 1.0, 1.0, 1.0], &[1.0, 1.0, 1.0, 1.0])), 1.0, false);
        let mut l = [0f32; 3];
        let mut r = [0f32; 3];
        p.render_block(&mut [&mut l, &mut r]);
        // at 1000 Hz the 10 ms fade is 10 samples, so the whole 3-sample range sits inside the
        // fade window: fadeGain((3, 2, 1), 10) * volume 0.5, as in the C++
        assert!((l[0] - 0.15).abs() < 1e-6, "l[0]={}", l[0]);
        assert!((l[1] - 0.10).abs() < 1e-6, "l[1]={}", l[1]);
        assert!((l[2] - 0.05).abs() < 1e-6, "l[2]={}", l[2]);
        assert!(l[2] < l[1] && l[2] > 0.0); // fading into the capped end
        // loop wraps
        let mut p = PreviewPlayer::new();
        p.prepare(1000.0);
        p.play(Some(sample(1000.0, &[1.0, 0.0], &[])), true, 1.0, false, 0);
        let mut l = [0f32; 4];
        let mut r = [0f32; 4];
        p.render_block(&mut [&mut l, &mut r]);
        assert_eq!(l[0], 1.0);
        assert!(p.get_play_position() >= 0.0);
    }

    #[test]
    fn on_beat_waits_for_the_next_beat() {
        assert_eq!(samples_to_next_beat(0.0, 1.0, 0), 0.0);
        assert!((samples_to_next_beat(480.0, 1.0, 0) - 480.0).abs() < 1e-9);
        let mut p = PreviewPlayer::new();
        p.prepare(1000.0);
        p.set_transport(Some(BeatSource { playing: true, position_ticks: 0.0, ticks_per_sample: 10.0 }));
        p.play_browser(Some(sample(1000.0, &[1.0, 1.0], &[])), 1.0, true);
        // position 0 is on a beat: starts at once
        let mut l = [0f32; 4];
        let mut r = [0f32; 4];
        p.render_block(&mut [&mut l, &mut r]);
        assert_eq!(p.beat_starts(), 1);
        assert_eq!(l[0], 1.0);
        // mid-beat: silent this block, position reported 0
        let mut p = PreviewPlayer::new();
        p.prepare(1000.0);
        p.set_transport(Some(BeatSource { playing: true, position_ticks: 480.0, ticks_per_sample: 1.0 }));
        p.play_browser(Some(sample(1000.0, &[1.0, 1.0], &[])), 1.0, true);
        p.render_block(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.0));
        assert_eq!(p.get_play_position(), 0.0);
        assert_eq!(p.beat_starts(), 0);
    }

    #[test]
    fn scrub_holds_at_the_ends_and_pauses_at_zero() {
        let mut p = PreviewPlayer::new();
        p.prepare(1000.0);
        p.play_scrub(Some(sample(1000.0, &[0.0, 1.0, 0.0], &[])), 1, 1.0);
        let mut l = [9f32; 3];
        let mut r = [9f32; 3];
        p.render_block(&mut [&mut l, &mut r]); // speed 0: paused, silent
        assert!(l.iter().all(|v| *v == 0.0));
        p.set_scrub_speed(1.0);
        p.render_block(&mut [&mut l, &mut r]);
        assert_eq!(l[0], 1.0);
        assert_eq!(p.get_play_position(), 2.0); // clamped at the last frame
    }

    #[test]
    fn stop_and_absent_sample_are_silent() {
        let mut p = PreviewPlayer::new();
        let mut l = [1f32; 2];
        let mut r = [1f32; 2];
        p.render_block(&mut [&mut l, &mut r]);
        assert_eq!(l, [0.0, 0.0]);
        assert_eq!(p.get_play_position(), -1.0);
    }
}
