//! Host-facing types of `src/core/Instruments.h` and their globals:
//! `HostTimeline`, `HostBlockClock`, `HostedKeys`, the host block offset and
//! latency shift, and the render-quality flags.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use crate::instrument::{KEYS, MIDI_CHANNELS};

/// An `atomic<double>`: Rust has no AtomicF64, so the bits live in an AtomicU64.
#[derive(Debug, Default)]
pub struct AtomicF64(AtomicU64);

impl AtomicF64 {
    pub const fn new(v: f64) -> Self {
        Self(AtomicU64::new(v.to_bits()))
    }
    pub fn load(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }
    pub fn store(&self, v: f64) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

impl From<f64> for AtomicF64 {
    fn from(v: f64) -> Self {
        Self::new(v)
    }
}

/// Where the song is, for hosted plugins.
#[derive(Debug)]
pub struct HostTimeline {
    pub tick: AtomicF64,
    pub loop_start: AtomicF64,
    pub loop_end: AtomicF64,
    pub looping: AtomicBool,
    pub bpm: AtomicF64,
    pub sample_rate: AtomicF64,
    pub playing: AtomicBool,
    pub beats_per_bar: AtomicI32,
    pub beat_unit: AtomicI32,
    pub ticks_per_sample: AtomicF64,
    pub chunk: AtomicU64,
    pub wrap_at: AtomicF64,
    pub wrap_to: AtomicF64,
    pub passed_wrap: AtomicBool,
}

impl Default for HostTimeline {
    fn default() -> Self {
        Self {
            tick: AtomicF64::new(0.0),
            loop_start: AtomicF64::new(0.0),
            loop_end: AtomicF64::new(0.0),
            looping: AtomicBool::new(false),
            bpm: AtomicF64::new(120.0),
            sample_rate: AtomicF64::new(44100.0),
            playing: AtomicBool::new(false),
            beats_per_bar: AtomicI32::new(4),
            beat_unit: AtomicI32::new(4),
            ticks_per_sample: AtomicF64::new(0.0),
            chunk: AtomicU64::new(0),
            wrap_at: AtomicF64::new(0.0),
            wrap_to: AtomicF64::new(0.0),
            passed_wrap: AtomicBool::new(false),
        }
    }
}

impl HostTimeline {
    pub fn tick_at(&self, sample_offset: i32) -> f64 {
        let start = self.tick.load();
        let tps = self.ticks_per_sample.load();
        let at = start + sample_offset as f64 * tps;
        let wrap = self.wrap_at.load();
        // (half a sample's leeway: the scheduler puts the wrap's events on the nearest sample)
        if wrap > 0.0 && tps > 0.0 && start < wrap && at >= wrap - 0.5 * tps {
            return self.wrap_to.load() + (at - wrap).max(0.0);
        }
        at
    }

    /// The position of the audio a slot gets `late` samples behind the song.
    pub fn tick_late(&self, sample_offset: i32, late: i32) -> f64 {
        let tps = self.ticks_per_sample.load();
        if late <= 0 || tps <= 0.0 {
            return self.tick_at(sample_offset);
        }
        let start = self.tick.load();
        let at = start + (sample_offset - late) as f64 * tps;
        let wrap = self.wrap_at.load();
        let to = self.wrap_to.load();
        if wrap > 0.0 && start < wrap && at >= wrap - 0.5 * tps {
            return to + (at - wrap).max(0.0);
        }
        if wrap > to && start >= to && at < to && self.passed_wrap.load(Ordering::Relaxed) {
            return to.max(wrap - (to - at)); // (a delay longer than the loop: its start)
        }
        at
    }
}

thread_local! {
    static THREAD_TIMELINE: RefCell<Option<Arc<HostTimeline>>> = const { RefCell::new(None) };
}

/// The thread's host timeline, or the process-wide one.
pub fn host_timeline() -> Arc<HostTimeline> {
    if let Some(t) = THREAD_TIMELINE.with(|t| t.borrow().clone()) {
        return t;
    }
    static DEFAULT: OnceLock<Arc<HostTimeline>> = OnceLock::new();
    DEFAULT.get_or_init(|| Arc::new(HostTimeline::default())).clone()
}

/// Sets (or clears) the thread's timeline; returns the previous one.
pub fn swap_thread_host_timeline(timeline: Option<Arc<HostTimeline>>) -> Option<Arc<HostTimeline>> {
    THREAD_TIMELINE.with(|t| t.replace(timeline))
}

thread_local! {
    static HOST_BLOCK_OFFSET: Cell<i32> = const { Cell::new(0) };
    static HOST_LATENCY_SHIFT: Cell<i32> = const { Cell::new(0) };
}

/// Where in the current chunk the block this thread processes starts (samples).
pub fn set_host_block_offset(samples: i32) {
    HOST_BLOCK_OFFSET.with(|c| c.set(samples));
}
pub fn host_block_offset() -> i32 {
    HOST_BLOCK_OFFSET.with(|c| c.get())
}

/// How late the audio of the effect slot this thread processes is (samples).
pub fn set_host_latency_shift(samples: i32) {
    HOST_LATENCY_SHIFT.with(|c| c.set(samples));
}
pub fn host_latency_shift() -> i32 {
    HOST_LATENCY_SHIFT.with(|c| c.get())
}

/// The song position the play head of hosted plugins reports on this thread.
pub fn host_play_head_tick() -> f64 {
    let late = host_latency_shift();
    let t = host_timeline();
    if late > 0 {
        t.tick_late(host_block_offset(), late)
    } else {
        t.tick_at(host_block_offset())
    }
}

/// A hosted generator's sample position within the renderer's chunk.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostBlockClock {
    pub seen_chunk: u64,
    pub offset: i32,
}

impl HostBlockClock {
    pub fn new() -> Self {
        Self { seen_chunk: u64::MAX, offset: 0 }
    }
    pub fn start(&mut self, chunk: u64) -> i32 {
        if chunk != self.seen_chunk {
            self.seen_chunk = chunk;
            self.offset = 0;
        }
        self.offset
    }
    pub fn advance(&mut self, samples: i32) {
        self.offset += samples;
    }
}

/// The keys a hosted plugin was sent a note on for, per MIDI channel.
#[derive(Clone, Copy, Debug)]
pub struct HostedKeys {
    pub bits: [[u64; 2]; MIDI_CHANNELS],
}

impl Default for HostedKeys {
    fn default() -> Self {
        Self { bits: [[0; 2]; MIDI_CHANNELS] }
    }
}

impl HostedKeys {
    pub fn set(&mut self, channel: i32, key: i32, on: bool) {
        if !(0..MIDI_CHANNELS as i32).contains(&channel) || !(0..KEYS as i32).contains(&key) {
            return;
        }
        let word = &mut self.bits[channel as usize][(key >> 6) as usize];
        let bit = 1u64 << (key & 63);
        *word = if on { *word | bit } else { *word & !bit };
    }

    pub fn held(&self, channel: i32, key: i32) -> bool {
        (0..MIDI_CHANNELS as i32).contains(&channel)
            && (0..KEYS as i32).contains(&key)
            && (self.bits[channel as usize][(key >> 6) as usize] >> (key & 63)) & 1 != 0
    }

    pub fn any(&self) -> bool {
        self.bits.iter().any(|c| c[0] != 0 || c[1] != 0)
    }

    /// Calls `note_off(channel, key)` for every held key, then forgets them.
    pub fn release_all(&mut self, mut note_off: impl FnMut(i32, i32)) {
        for ch in 0..MIDI_CHANNELS as i32 {
            for key in 0..KEYS as i32 {
                if self.held(ch, key) {
                    note_off(ch, key);
                }
            }
        }
        self.bits = [[0; 2]; MIDI_CHANNELS];
    }
}

static OFFLINE_RENDERING: AtomicBool = AtomicBool::new(false);
static RENDER_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static HQ_FOR_ALL_PLUGINS: AtomicBool = AtomicBool::new(false);
static SAMPLE_ACCURATE_AUTOMATION: AtomicBool = AtomicBool::new(true);
static SYNTH_VOICE_LANES: AtomicBool = AtomicBool::new(true);

pub fn set_offline_rendering(on: bool) {
    OFFLINE_RENDERING.store(on, Ordering::SeqCst);
}
pub fn offline_rendering() -> bool {
    OFFLINE_RENDERING.load(Ordering::SeqCst)
}
pub fn set_render_in_progress(on: bool) {
    RENDER_IN_PROGRESS.store(on, Ordering::SeqCst);
}
pub fn render_in_progress() -> bool {
    RENDER_IN_PROGRESS.load(Ordering::SeqCst)
}
pub fn set_hq_for_all_plugins(on: bool) {
    HQ_FOR_ALL_PLUGINS.store(on, Ordering::SeqCst);
}
pub fn hq_for_all_plugins() -> bool {
    HQ_FOR_ALL_PLUGINS.load(Ordering::Relaxed)
}
pub fn set_sample_accurate_automation(on: bool) {
    SAMPLE_ACCURATE_AUTOMATION.store(on, Ordering::SeqCst);
}
pub fn sample_accurate_automation() -> bool {
    SAMPLE_ACCURATE_AUTOMATION.load(Ordering::Relaxed)
}
pub fn set_synth_voice_lanes(on: bool) {
    SYNTH_VOICE_LANES.store(on, Ordering::Relaxed);
}
pub fn synth_voice_lanes() -> bool {
    SYNTH_VOICE_LANES.load(Ordering::Relaxed)
}

const _: () = assert!(MIDI_CHANNELS == 16);
const _: () = assert!(KEYS == 128);
