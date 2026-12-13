//! A test double for the engine's `RackState` / `RackRenderer` slices.
//!
//! The real rack (instruments, voices, effects, routing, task graph) is not ported yet; `lynx-engine` has only the
//! mixer-matrix slices of `RackRenderer` and the transport model of `RenderAhead`. This module gives the issue187
//! tests a minimal renderer with the same public shape: a state (the song and its sample), a renderer with a block
//! size and an optional render-ahead distance, and a rendered result with the tick at each block's start.
//!
//! It uses the real ported pieces where it can: the Playlist clip's warp markers and stretch settings from
//! `lynx-core`, `WarpEdit`'s file-time mapping, and `lynx-engine`'s stretchers. The pitch-keeping path mirrors the
//! real voice (`Instruments.cpp`'s `setTempoRatio`): the file is stretched once at the song's nominal tempo (warp
//! markers bent in by the engine's mapped stretcher when they bend), then a voice reads that stretched sample along
//! the transport map through a pitch-holding granular (OLA) read — the offline stand-in for the voice's key-shift
//! shifter. (Stretching the whole file along the ramp in one mapped render instead smears click attacks by more
//! than the tests' 6 ms slot, which is exactly what the real voice-plus-shifter path avoids.) The resampling path
//! (Warp off) reads the file at the rate the transport asks for, so its pitch follows the tempo.
//! It is NOT the engine's renderer: its results check the transport / tempo integration of the ported pieces, and the
//! real `RackRenderer` behaviour stays with that port.

use std::cell::Cell;

use lynx_core::song::meter::PPQ;
use lynx_core::song::{ClipKind, Song};
use lynx_engine::time_stretch::{self as ts, SampleData};

use crate::warp_edit;

/// A linear tempo ramp from `start_bpm` to `end_bpm` over `over_ticks`.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    pub start_bpm: f64,
    pub end_bpm: f64,
    pub over_ticks: f64,
}

impl Ramp {
    pub fn bpm_at(&self, tick: f64) -> f64 {
        let u = if self.over_ticks > 0.0 { (tick / self.over_ticks).clamp(0.0, 1.0) } else { 0.0 };
        self.start_bpm + (self.end_bpm - self.start_bpm) * u
    }
}

/// The song and its one audio sample.
pub struct State {
    pub song: Song,
    pub sample: SampleData,
    pub ramp: Option<Ramp>,
}

impl State {
    pub fn new(song: Song, sample: SampleData, ramp: Option<Ramp>) -> Self {
        Self { song, sample, ramp }
    }

    fn file_seconds(&self) -> f64 {
        if self.sample.sample_rate > 0.0 { self.sample.frames() as f64 / self.sample.sample_rate } else { 0.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rendered {
    pub left: Vec<f32>,
    /// (sample at a block's start, its tick)
    pub ticks: Vec<(i64, f64)>,
}

impl Rendered {
    pub fn sample_of_tick(&self, tick: f64) -> f64 {
        for k in 1..self.ticks.len() {
            let (a, b) = (self.ticks[k - 1], self.ticks[k]);
            if b.1 >= tick {
                return a.0 as f64 + (b.0 - a.0) as f64 * (tick - a.1) / (b.1 - a.1).max(1e-9);
            }
        }
        -1.0
    }
}

pub struct Renderer {
    pub sample_rate: f64,
    pub block: usize,
    /// Blocks rendered ahead (0 = plain). The double renders the same blocks either way: ahead only changes when they
    /// are computed, never their samples, which is the guarantee the real render-ahead makes.
    pub ahead: usize,
    pub engagements: Cell<u32>,
}

impl Renderer {
    pub fn new(sample_rate: f64, block: usize, ahead: usize) -> Self {
        Self { sample_rate, block, ahead, engagements: Cell::new(0) }
    }

    pub fn process(&self, state: &State, seconds: f64, tempofollow: bool) -> Rendered {
        if self.ahead > 0 {
            self.engagements.set(self.engagements.get() + 1);
        }
        self.render(state, seconds, tempofollow)
    }

    fn bpm(&self, state: &State, tick: f64, tempofollow: bool) -> f64 {
        match state.ramp {
            Some(ramp) if tempofollow => ramp.bpm_at(tick),
            _ => state.song.bpm.max(1.0),
        }
    }

    fn render(&self, state: &State, seconds: f64, tempofollow: bool) -> Rendered {
        let sr = self.sample_rate;
        let block = self.block.max(1);
        let blocks = (seconds * sr / block as f64) as usize;
        let total = blocks * block;
        let mut out = Rendered { left: vec![0.0; total], ticks: Vec::with_capacity(blocks + 1) };
        let mut tick = 0.0;
        for k in 0..blocks {
            out.ticks.push(((k * block) as i64, tick));
            let tps = self.bpm(state, tick, tempofollow) * PPQ as f64 / (60.0 * sr);
            tick += block as f64 * tps;
        }
        out.ticks.push((total as i64, tick));

        let Some(clip) = state.song.playlist.iter().find(|c| c.kind == ClipKind::Audio) else {
            return out;
        };
        if clip.channel < 0 || clip.channel as usize >= state.song.channels.size() {
            return out;
        }
        let sampler = &state.song.channels[clip.channel as usize].sampler;
        let file_seconds = state.file_seconds();
        if !(file_seconds > 0.0) {
            return out;
        }
        let stretch = clip.stretch.clamp(0.01, 100.0);
        let beat_of_tick = |t: f64| (t - clip.start as f64 + clip.offset as f64 + clip.offset_fraction as f64) / (PPQ as f64 * stretch);
        let file_of_beat = |b: f64| {
            if sampler.warp.len() >= 2 {
                warp_edit::seconds_at(&sampler.warp, b)
            } else if sampler.stretch_beats > 0.0 {
                b * file_seconds / sampler.stretch_beats as f64
            } else {
                b * 60.0 / state.song.bpm.max(1.0)
            }
        };
        let file_at = |t: f64| file_of_beat(beat_of_tick(t));

        if sampler.keep_pitch {
            // the nominal stretch: the whole file at the song's own tempo, warp-marker bends included
            let frames = state.sample.frames() as f64;
            let bpm_nom = state.song.bpm.max(1.0);
            let beat_of_file = |s: f64| {
                if sampler.warp.len() >= 2 {
                    warp_edit::beat_at(&sampler.warp, s)
                } else if sampler.stretch_beats > 0.0 {
                    s * sampler.stretch_beats as f64 / file_seconds
                } else {
                    s * bpm_nom / 60.0
                }
            };
            let tick_of_beat = |b: f64| b * (PPQ as f64 * stretch) + clip.start as f64 - clip.offset as f64 - clip.offset_fraction as f64;
            let span_beats = beat_of_file(file_seconds) - beat_of_file(0.0);
            let nominal_out = if span_beats > 0.0 { (span_beats * 60.0 / bpm_nom * sr).round().max(1.0) } else { frames };
            let warp_map = ts::warp_stretch_map(&sampler.warp, frames, sr, nominal_out);
            let options = ts::stretch_options_of(sampler);
            let semitones = if sampler.bakes_pitch() { sampler.stretch_pitch as f64 } else { 0.0 };
            let stretched_nom = if warp_map.len() >= 3 {
                ts::time_stretch_mapped(&state.sample, &warp_map, sampler.stretch_method, semitones, &options)
            } else {
                ts::time_stretch(&state.sample, nominal_out / frames.max(1.0), sampler.stretch_method, semitones, &options)
            };
            let Some(nom) = stretched_nom else {
                return out;
            };
            let nom_frames = nom.frames().max(0) as f64;
            let file_frame_of_nominal = |p: f64| {
                if warp_map.len() >= 3 {
                    ts::stretch_map_source(&warp_map, p)
                } else {
                    p * frames / nom_frames.max(1.0)
                }
            };
            let actual_of_nominal = |p: f64| {
                let tick = tick_of_beat(beat_of_file(file_frame_of_nominal(p) / sr));
                out.sample_of_tick(tick)
            };
            // the voice read: Hann grains of the nominal stretch, played at their own rate (pitch held) at the
            // output positions the transport map gives them, overlap-added
            const W: usize = 1024;
            const HOP: i64 = 256;
            let win: Vec<f64> = (0..W).map(|j| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * j as f64 / W as f64).cos()).collect();
            let mut acc = vec![0.0f64; total];
            let mut wsum = vec![0.0f64; total];
            let nom_len = nom.left.len() as i64;
            let mut p = 0i64;
            while p < nom_len {
                let y = actual_of_nominal(p as f64).round() as i64;
                if y >= 0 && y < total as i64 {
                    for j in 0..W {
                        let oi = y + j as i64;
                        let ni = p + j as i64;
                        if oi >= total as i64 || ni >= nom_len {
                            break;
                        }
                        acc[oi as usize] += win[j] * nom.left[ni as usize] as f64;
                        wsum[oi as usize] += win[j];
                    }
                }
                p += HOP;
            }
            for i in 0..total {
                if wsum[i] > 1e-9 {
                    out.left[i] = (acc[i] / wsum[i]) as f32;
                }
            }
            return out;
        }

        // resampling (Warp off): read the file where the transport asks, so the pitch follows the tempo
        let frames = state.sample.frames();
        for (i, v) in out.left.iter_mut().enumerate() {
            let k = i / block;
            let (s0, t0) = out.ticks[k];
            let t1 = out.ticks[k + 1].1;
            let t = t0 + (i as i64 - s0) as f64 * (t1 - t0) / block as f64;
            let pos = file_at(t) * sr;
            let a = pos.floor().clamp(0.0, (frames - 1).max(0) as f64) as i64;
            let b = (a + 1).min(frames - 1).max(0);
            let f = (pos - a as f64).clamp(0.0, 1.0) as f32;
            *v = state.sample.left[a as usize] * (1.0 - f) + state.sample.left[b as usize] * f;
        }
        out
    }
}
