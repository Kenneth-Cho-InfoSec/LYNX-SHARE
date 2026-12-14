//! What a recording in progress looks like before it is placed: the growing waveform of an audio take
//! (`LivePeaks`) and where the part being recorded shows on the song timeline (`AudioSpan`).
//!
//! Port of `core/LiveRecordView.h`.

use std::sync::Mutex;

struct Peaks {
    peaks: Vec<f32>,
    pending: f32,
    pending_frames: i32,
    frames: i64,
}

/// The waveform outline of an audio take being recorded: the largest |sample| over every
/// `FRAMES_PER_PEAK` frames, all channels together. Writer: the recording thread. Reader: the UI.
pub struct LivePeaks {
    inner: Mutex<Peaks>,
}

impl Default for LivePeaks {
    fn default() -> Self {
        Self::new()
    }
}

impl LivePeaks {
    pub const FRAMES_PER_PEAK: i32 = 256;

    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Peaks {
                peaks: Vec::new(),
                pending: 0.0,
                pending_frames: 0,
                frames: 0,
            }),
        }
    }

    /// Appends `n` frames. `data` is one slice per channel; `None` is a null channel (skipped). An
    /// empty `data` is the C++ null input.
    pub fn append(&self, data: &[Option<&[f32]>], n: i32) {
        if data.is_empty() || n <= 0 {
            return;
        }
        let mut p = self.inner.lock().unwrap();
        for i in 0..n as usize {
            for channel in data {
                if let Some(samples) = channel {
                    if let Some(&sample) = samples.get(i) {
                        p.pending = p.pending.max(sample.abs());
                    }
                }
            }
            p.pending_frames += 1;
            if p.pending_frames == Self::FRAMES_PER_PEAK {
                let done = p.pending;
                p.peaks.push(done);
                p.pending = 0.0;
                p.pending_frames = 0;
            }
        }
        p.frames += i64::from(n);
    }

    /// The largest |sample| so far (a take of pure digital silence means the input gave nothing).
    pub fn max_peak(&self) -> f32 {
        let p = self.inner.lock().unwrap();
        p.peaks
            .iter()
            .copied()
            .fold(p.pending, f32::max)
    }

    /// Frames appended so far.
    pub fn size(&self) -> i64 {
        self.inner.lock().unwrap().frames
    }

    /// `count` values: the largest |sample| over
    /// `[first_frame + k * frames_per_value, first_frame + (k + 1) * frames_per_value)`
    /// (0 where nothing was recorded). One lock for the whole column set.
    pub fn read(&self, first_frame: f64, frames_per_value: f64, count: usize, out: &mut [f32]) {
        if count == 0 {
            return;
        }
        let p = self.inner.lock().unwrap();
        let available = p.peaks.len() as i64;
        for k in 0..count {
            let from = (first_frame + k as f64 * frames_per_value) / f64::from(Self::FRAMES_PER_PEAK);
            let to =
                (first_frame + (k + 1) as f64 * frames_per_value) / f64::from(Self::FRAMES_PER_PEAK);
            let mut a = from.floor() as i64;
            let mut b = to.ceil() as i64;
            a = a.clamp(0, available);
            b = b.max(a + 1).clamp(0, available);
            let mut v = 0.0f32;
            for i in a..b {
                v = v.max(p.peaks[i as usize]);
            }
            if p.pending_frames > 0 && from < available as f64 + 1.0 && to > available as f64 {
                v = v.max(p.pending); // the newest frames, not a whole peak yet
            }
            if let Some(slot) = out.get_mut(k) {
                *slot = v;
            }
        }
    }
}

/// Where the part of an audio take that is being recorded shows on the song timeline.
/// `start_tick` = the transport position of the take's first sample, `frames` = frames recorded,
/// `ticks_per_sample` at the take's tempo, `latency` = the compensation in samples,
/// `last_wrap` = the take frame at which the transport last jumped back to `loop_start`
/// (loop recording; < 0: never). Frame f sounds at `start_tick + (f - latency) * ticks_per_sample`.
/// Only the current pass shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioSpan {
    /// song tick of the span's first frame
    pub start: f64,
    /// ticks
    pub length: f64,
    /// take frame at `start`
    pub first_frame: f64,
    pub ticks_per_sample: f64,
}

impl AudioSpan {
    pub fn valid(&self) -> bool {
        self.length > 0.0
    }
}

pub fn audio_span(
    start_tick: f64,
    frames: i64,
    ticks_per_sample: f64,
    latency: i32,
    last_wrap: i64,
    loop_start: i64,
) -> AudioSpan {
    let mut s = AudioSpan {
        ticks_per_sample,
        ..AudioSpan::default()
    };
    if start_tick < 0.0 || frames <= 0 || ticks_per_sample <= 0.0 {
        return s;
    }
    if last_wrap >= 0 {
        s.first_frame = (last_wrap + i64::from(latency.max(0))) as f64;
        s.start = loop_start as f64;
    } else {
        s.first_frame = 0.0;
        s.start = start_tick - f64::from(latency) * ticks_per_sample;
    }
    s.length = (0.0f64).max((frames as f64 - s.first_frame) * ticks_per_sample);
    if s.start < 0.0 {
        // a take that starts before the song: what lies before 0 is not shown, as it is not placed
        s.first_frame += -s.start / ticks_per_sample;
        s.length = (0.0f64).max(s.length + s.start);
        s.start = 0.0;
    }
    s
}
