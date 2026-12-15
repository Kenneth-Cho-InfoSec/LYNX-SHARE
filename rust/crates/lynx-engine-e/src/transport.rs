//! Port of `src/engine/Transport.h`: the transport state shared between the UI and the audio thread.
//!
//! Atomics only: the audio thread never blocks waiting for the UI. The position (in ticks, `PPQ`) is written only by
//! the audio thread. This is the state publication of `AudioEngine`'s callback (tempo, position, count-in, loop,
//! markers, render-ahead block), not the rendering itself.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};

use lynx_core::song::markerplan::{JumpKind, MAX_JUMPS, MarkerJump, MarkerPlan};
use lynx_core::song::meter::PPQ;

pub const MAX_SIGNATURES: usize = 64;

/// One Playlist time-signature segment for the metronome: the bar starts at `tick` and has
/// `length` ticks clicked in beats of `beat` ticks (a 6/8 bar clicks six eighths).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    pub tick: i64,
    pub length: i64,
    pub beat: i64,
}

pub const RELAXED: Ordering = Ordering::Relaxed;

/// One atomic double. `lynx-engine` has one too, but the callback also needs `swap` and `compare_exchange`.
#[derive(Default)]
pub struct AtomicF64(AtomicU64);

impl AtomicF64 {
    pub const fn new(v: f64) -> Self {
        Self(AtomicU64::new(v.to_bits()))
    }
    pub fn load(&self, order: Ordering) -> f64 {
        f64::from_bits(self.0.load(order))
    }
    pub fn store(&self, v: f64, order: Ordering) {
        self.0.store(v.to_bits(), order)
    }
    pub fn swap(&self, v: f64, order: Ordering) -> f64 {
        f64::from_bits(self.0.swap(v.to_bits(), order))
    }
    pub fn compare_exchange(&self, current: f64, new: f64, success: Ordering, failure: Ordering) -> Result<f64, f64> {
        self.0
            .compare_exchange(current.to_bits(), new.to_bits(), success, failure)
            .map(f64::from_bits)
            .map_err(f64::from_bits)
    }
}

pub struct Transport {
    pub playing: AtomicBool,
    pub metronome: AtomicBool,
    /// Live's metronome option "Enable Only While Recording" (a UI setting).
    pub metronome_only_recording: AtomicBool,
    /// FL's Metronome sound menu order: 0 Hi-hat, 1 Tick (FL's default), 2 Beep, 3 Cowbell, 4 Pulse.
    pub metronome_sound: AtomicI32,
    /// LYNX's metronome volume trim (0..1.25; 1 = FL's level).
    pub metronome_volume: AtomicF64,
    /// FL's Settings > Audio > Mixer > "Metronome track": 0 = "---" (the Master), n = insert n.
    pub metronome_track: AtomicI32,
    /// "Play truncated notes on transport" (FL's default: on) and "Reset plugins on transport" (default: off).
    pub play_truncated_on_transport: AtomicBool,
    pub reset_plugins_on_transport: AtomicBool,
    /// Raised each time the user moves the position (seek, rewind, quantized / marker jump). Audio thread only.
    pub user_jumps: AtomicU32,
    pub recording: AtomicBool,
    pub bpm: AtomicF64,
    /// External clock sync: > 0 = the tempo LYNX follows from an incoming MIDI clock, over the song's.
    pub external_bpm: AtomicF64,
    /// Ableton Link: > 0 = the tempo LYNX plays at in a Link session, over the song's.
    pub link_bpm: AtomicF64,
    /// Play was pressed in a Link session with other peers: playback waits for the session's phase.
    pub link_waiting: AtomicBool,
    /// The tempo the song plays at without an override and whether it has any (written by the rack's processor).
    pub song_tempo_now: AtomicF64,
    pub song_tempo_map: AtomicBool,
    /// The project's tempo and the Link quantum in beats, published with the song.
    pub project_bpm: AtomicF64,
    pub link_quantum: AtomicF64,
    pub beats_per_bar: AtomicI32,
    pub beat_unit: AtomicI32,

    /// Playlist time-signature changes for the metronome (song mode), under a seqlock: odd version while writing.
    pub signature_tick: [AtomicI64; MAX_SIGNATURES],
    pub signature_length: [AtomicI64; MAX_SIGNATURES],
    pub signature_beat: [AtomicI64; MAX_SIGNATURES],
    pub signature_count: AtomicI32,
    pub signature_version: AtomicU32,

    pub sample_rate: AtomicF64,
    pub position_ticks: AtomicF64,
    /// Count-in before recording: ticks of pre-roll left. While > 0 playback has not started.
    pub count_in: AtomicF64,
    pub rewind_requested: AtomicBool,
    /// < 0 = none; the audio thread applies it on the next block.
    pub seek_request: AtomicF64,

    /// Playlist loop region (song mode only). end <= start = disabled.
    pub song_mode: AtomicBool,
    pub loop_start: AtomicF64,
    pub loop_end: AtomicF64,
    /// Song::songLength(): without a loop region Song mode loops there.
    pub song_end: AtomicF64,
    /// Performance mode: the song loops back to its Start marker.
    pub song_start: AtomicF64,

    /// The Playlist markers' actions for the audio thread, published under a seqlock.
    pub marker_at: [AtomicI64; MAX_JUMPS],
    pub marker_to: [AtomicI64; MAX_JUMPS],
    pub marker_kind: [AtomicI32; MAX_JUMPS],
    pub marker_count: AtomicI32,
    pub marker_wrap_to: AtomicI64,
    pub marker_start: AtomicI64,
    pub marker_song_end: AtomicI64,
    pub marker_version: AtomicU32,
    /// LYNX command markers: "!stop" reached and "!metronome" switches made.
    pub marker_stops: AtomicI32,
    pub marker_metronome: AtomicI32,

    /// A jump asked by the user while playing (FL's "Quantize song jumps"; < 0 = none).
    pub pending_jump_at: AtomicF64,
    pub pending_jump_to: AtomicF64,

    /// Render-ahead: the tempo the position moves with while part of the rack renders ahead (> 0).
    pub pinned_bpm: AtomicF64,
    /// The device callback's block (samples) and where its current sub-block starts.
    pub callback_samples: AtomicI32,
    pub callback_offset: AtomicI32,
    pub in_device_callback: AtomicBool,
    /// The callback's own view of `playing` for that sub-block.
    pub callback_playing: AtomicBool,

    /// FL's tempo menu "Half speed": 0.5 = the song plays at half its tempo, the tempo shown stays.
    pub play_speed: AtomicF64,
}

impl Default for Transport {
    fn default() -> Self {
        let zeros_i64 = || std::array::from_fn(|_| AtomicI64::new(0));
        let zeros_i32 = || std::array::from_fn(|_| AtomicI32::new(0));
        Self {
            playing: AtomicBool::new(false),
            metronome: AtomicBool::new(false),
            metronome_only_recording: AtomicBool::new(false),
            metronome_sound: AtomicI32::new(1),
            metronome_volume: AtomicF64::new(1.0),
            metronome_track: AtomicI32::new(0),
            play_truncated_on_transport: AtomicBool::new(true),
            reset_plugins_on_transport: AtomicBool::new(false),
            user_jumps: AtomicU32::new(0),
            recording: AtomicBool::new(false),
            bpm: AtomicF64::new(130.0),
            external_bpm: AtomicF64::new(0.0),
            link_bpm: AtomicF64::new(0.0),
            link_waiting: AtomicBool::new(false),
            song_tempo_now: AtomicF64::new(0.0),
            song_tempo_map: AtomicBool::new(false),
            project_bpm: AtomicF64::new(130.0),
            link_quantum: AtomicF64::new(4.0),
            beats_per_bar: AtomicI32::new(4),
            beat_unit: AtomicI32::new(4),
            signature_tick: zeros_i64(),
            signature_length: zeros_i64(),
            signature_beat: zeros_i64(),
            signature_count: AtomicI32::new(0),
            signature_version: AtomicU32::new(0),
            sample_rate: AtomicF64::new(44100.0),
            position_ticks: AtomicF64::new(0.0),
            count_in: AtomicF64::new(0.0),
            rewind_requested: AtomicBool::new(false),
            seek_request: AtomicF64::new(-1.0),
            song_mode: AtomicBool::new(false),
            loop_start: AtomicF64::new(0.0),
            loop_end: AtomicF64::new(0.0),
            song_end: AtomicF64::new(0.0),
            song_start: AtomicF64::new(0.0),
            marker_at: zeros_i64(),
            marker_to: zeros_i64(),
            marker_kind: zeros_i32(),
            marker_count: AtomicI32::new(0),
            marker_wrap_to: AtomicI64::new(0),
            marker_start: AtomicI64::new(-1),
            marker_song_end: AtomicI64::new(0),
            marker_version: AtomicU32::new(0),
            marker_stops: AtomicI32::new(0),
            marker_metronome: AtomicI32::new(0),
            pending_jump_at: AtomicF64::new(-1.0),
            pending_jump_to: AtomicF64::new(-1.0),
            pinned_bpm: AtomicF64::new(0.0),
            callback_samples: AtomicI32::new(0),
            callback_offset: AtomicI32::new(0),
            in_device_callback: AtomicBool::new(false),
            callback_playing: AtomicBool::new(false),
            play_speed: AtomicF64::new(1.0),
        }
    }
}

fn kind_to_i32(kind: JumpKind) -> i32 {
    match kind {
        JumpKind::Jump => 1,
        JumpKind::Pause => 2,
        JumpKind::JumpThenPause => 3,
        JumpKind::Stop => 4,
        JumpKind::Metronome => 5,
    }
}

fn kind_from_i32(v: i32) -> JumpKind {
    match v {
        2 => JumpKind::Pause,
        3 => JumpKind::JumpThenPause,
        4 => JumpKind::Stop,
        5 => JumpKind::Metronome,
        _ => JumpKind::Jump,
    }
}

/// What position requests were taken (the callback's `takePositionRequests` takes both, rewind first).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PositionRequests {
    pub rewind: bool,
    pub seek: Option<f64>,
}

impl Transport {
    /// Takes the UI's Rewind / seek requests and moves the position. The seek is applied after the rewind, as in
    /// the C++.
    pub fn take_position_requests(&self) -> PositionRequests {
        let mut taken = PositionRequests::default();
        if self.rewind_requested.swap(false, RELAXED) {
            self.position_ticks.store(0.0, RELAXED);
            self.user_jumps.fetch_add(1, RELAXED);
            taken.rewind = true;
        }
        let target = self.seek_request.swap(-1.0, RELAXED);
        if target >= 0.0 {
            self.position_ticks.store(target, RELAXED);
            self.user_jumps.fetch_add(1, RELAXED);
            taken.seek = Some(target);
        }
        taken
    }

    /// Samples of the block the count-in still covers (0 when playback runs).
    pub fn count_in_samples(&self, count_in: f64, num_samples: i32) -> i32 {
        if !(count_in > 0.0) || self.playing.load(RELAXED) {
            return 0;
        }
        let tps = self.ticks_per_sample().max(1e-9);
        ((count_in / tps - 1e-6).ceil() as i32).clamp(0, num_samples.max(0))
    }

    /// One sub-block of the count-in, the C++ compare-exchange: a Stop pressed meanwhile set `count_in` to 0 and
    /// must win (None). Some(ends): the update won, and playback starts when the count-in ended.
    pub fn update_count_in(&self, count_in_at_start: f64, count_in_now: f64, count_in_samples: i32, done: i32, n: i32) -> Option<bool> {
        let tps = self.ticks_per_sample().max(1e-9);
        let raw_left = count_in_at_start - (done + n) as f64 * tps;
        let left = raw_left.max(0.0);
        let ends = done + n >= count_in_samples && raw_left <= 1.0e-6;
        match self.count_in.compare_exchange(count_in_now, if ends { 0.0 } else { left }, RELAXED, RELAXED) {
            Ok(_) => {
                if ends {
                    self.playing.store(true, RELAXED);
                }
                Some(ends)
            }
            Err(_) => None,
        }
    }

    pub fn publish_markers(&self, plan: &MarkerPlan) {
        self.marker_version.fetch_add(1, Ordering::AcqRel); // odd: writing
        let count = plan.count.min(MAX_JUMPS);
        for i in 0..count {
            let jump = plan.jumps[i];
            self.marker_at[i].store(jump.at, RELAXED);
            self.marker_to[i].store(jump.to, RELAXED);
            self.marker_kind[i].store(kind_to_i32(jump.kind), RELAXED);
        }
        self.marker_count.store(count as i32, RELAXED);
        self.marker_wrap_to.store(plan.wrap_to, RELAXED);
        self.marker_start.store(plan.start, RELAXED);
        self.marker_song_end.store(plan.song_end, RELAXED);
        self.marker_version.fetch_add(1, Ordering::AcqRel); // even: ready
    }

    /// Audio thread: refreshes `plan` when a new table is complete (false = kept as it was).
    pub fn read_markers(&self, plan: &mut MarkerPlan, version: &mut u32) -> bool {
        let before = self.marker_version.load(Ordering::Acquire);
        if (before & 1) != 0 || before == *version {
            return false;
        }
        let mut copy = MarkerPlan::default();
        copy.count = self.marker_count.load(RELAXED).clamp(0, MAX_JUMPS as i32) as usize;
        for i in 0..copy.count {
            copy.jumps[i] = MarkerJump {
                at: self.marker_at[i].load(RELAXED),
                kind: kind_from_i32(self.marker_kind[i].load(RELAXED)),
                to: self.marker_to[i].load(RELAXED),
            };
        }
        copy.wrap_to = self.marker_wrap_to.load(RELAXED);
        copy.start = self.marker_start.load(RELAXED);
        copy.song_end = self.marker_song_end.load(RELAXED);
        if self.marker_version.load(Ordering::Acquire) != before {
            return false;
        }
        *plan = copy;
        *version = before;
        true
    }

    /// Publishes the metronome's time-signature table under the seqlock, as `AudioEngine`'s song
    /// publication does: slot 0 is the song's own meter at tick 0, then each signature change
    /// `(tick, numerator, denominator)` in order (a change at tick <= 0 replaces slot 0). A bar's
    /// length is `max(1, PPQ·4·num / max(1, den))` ticks and its beat `max(1, length / max(1, num))`.
    pub fn publish_signatures(&self, bar_ticks: i64, beat_ticks: i64, changes: &[(i64, i32, i32)]) {
        self.signature_version.fetch_add(1, Ordering::AcqRel); // odd: writing
        let mut count = 0usize;
        self.signature_tick[0].store(0, RELAXED);
        self.signature_length[0].store(bar_ticks, RELAXED);
        self.signature_beat[0].store(beat_ticks, RELAXED);
        count += 1;
        for &(tick, numerator, denominator) in changes {
            if count >= MAX_SIGNATURES {
                break;
            }
            let length = (PPQ as i64 * 4 * numerator as i64 / denominator.max(1) as i64).max(1);
            let beat = (length / numerator.max(1) as i64).max(1);
            let slot = if tick <= 0 {
                0
            } else {
                let s = count;
                count += 1;
                s
            };
            self.signature_tick[slot].store(tick.max(0), RELAXED);
            self.signature_length[slot].store(length, RELAXED);
            self.signature_beat[slot].store(beat, RELAXED);
        }
        self.signature_count.store(count as i32, RELAXED);
        self.signature_version.fetch_add(1, Ordering::AcqRel); // even: ready
    }

    /// Audio thread: refreshes `out` (and returns the valid count) when a new table is complete;
    /// `None` = kept as it was (writing, already seen, or changed again while reading).
    pub fn read_signatures(&self, out: &mut [Signature; MAX_SIGNATURES], version: &mut u32) -> Option<usize> {
        let before = self.signature_version.load(Ordering::Acquire);
        if (before & 1) != 0 || before == *version {
            return None;
        }
        let count = self.signature_count.load(RELAXED).clamp(0, MAX_SIGNATURES as i32) as usize;
        for i in 0..count {
            out[i] = Signature {
                tick: self.signature_tick[i].load(RELAXED),
                length: self.signature_length[i].load(RELAXED),
                beat: self.signature_beat[i].load(RELAXED),
            };
        }
        if self.signature_version.load(Ordering::Acquire) != before {
            return None;
        }
        *version = before;
        Some(count)
    }

    /// The tempo that replaces the song's now: an external MIDI clock's, else the Link session's (0 = none).
    pub fn override_bpm(&self) -> f64 {
        let external = self.external_bpm.load(RELAXED);
        if external > 0.0 { external } else { self.link_bpm.load(RELAXED) }
    }

    pub fn ticks_per_sample(&self) -> f64 {
        // an external clock or Link first, then the pinned tempo, then the song's; Half speed scales both
        let over = self.override_bpm();
        let pinned = self.pinned_bpm.load(RELAXED);
        let speed = self.play_speed.load(RELAXED);
        let bpm = if over > 0.0 {
            over * speed
        } else if pinned > 0.0 {
            pinned
        } else {
            self.bpm.load(RELAXED) * speed
        };
        bpm * PPQ as f64 / (60.0 * self.sample_rate.load(RELAXED))
    }

    pub fn position_in_beats(&self) -> f64 {
        self.position_ticks.load(RELAXED) / PPQ as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_ticks_per_sample_follows_the_overrides() {
        let t = Transport::default();
        t.sample_rate.store(48000.0, RELAXED);
        t.bpm.store(120.0, RELAXED);
        assert!((t.ticks_per_sample() - 120.0 * 960.0 / (60.0 * 48000.0)).abs() < 1e-12);
        // half speed
        t.play_speed.store(0.5, RELAXED);
        assert!((t.ticks_per_sample() - 60.0 * 960.0 / (60.0 * 48000.0)).abs() < 1e-12);
        t.play_speed.store(1.0, RELAXED);
        // a pinned tempo (render-ahead) wins over the song's, not over an external clock
        t.pinned_bpm.store(90.0, RELAXED);
        assert!((t.ticks_per_sample() - 90.0 * 960.0 / (60.0 * 48000.0)).abs() < 1e-12);
        t.external_bpm.store(140.0, RELAXED);
        assert!((t.ticks_per_sample() - 140.0 * 960.0 / (60.0 * 48000.0)).abs() < 1e-12);
        t.external_bpm.store(0.0, RELAXED);
        t.link_bpm.store(100.0, RELAXED);
        assert!((t.ticks_per_sample() - 100.0 * 960.0 / (60.0 * 48000.0)).abs() < 1e-12);
        t.position_ticks.store(1920.0, RELAXED);
        assert_eq!(t.position_in_beats(), 2.0);
    }

    #[test]
    fn transport_callback_position_and_count_in_steps() {
        let t = Transport::default();
        t.sample_rate.store(48000.0, RELAXED);
        t.bpm.store(120.0, RELAXED);

        // a seek request is taken once, then the position stays
        t.seek_request.store(1234.0, RELAXED);
        assert_eq!(t.take_position_requests(), PositionRequests { rewind: false, seek: Some(1234.0) });
        assert_eq!(t.position_ticks.load(RELAXED), 1234.0);
        assert_eq!(t.take_position_requests(), PositionRequests::default());
        assert_eq!(t.user_jumps.load(RELAXED), 1);

        // both in the same block: the rewind first, then the seek (as the C++ applies them)
        t.seek_request.store(500.0, RELAXED);
        t.rewind_requested.store(true, RELAXED);
        assert_eq!(t.take_position_requests(), PositionRequests { rewind: true, seek: Some(500.0) });
        assert_eq!(t.position_ticks.load(RELAXED), 500.0);
        assert_eq!(t.seek_request.load(RELAXED), -1.0);
        assert_eq!(t.user_jumps.load(RELAXED), 3);

        // the count-in: 400 ticks at 0.04 ticks/sample = 10000 samples
        let count_in = 400.0;
        t.count_in.store(count_in, RELAXED);
        assert_eq!(t.count_in_samples(count_in, 256), 256); // clamped to the block
        assert_eq!(t.update_count_in(count_in, count_in, 10000, 0, 256), Some(false));
        assert!((t.count_in.load(RELAXED) - (400.0 - 256.0 * 0.04)).abs() < 1e-9);
        // the block that ends it: the position starts at the last sample
        assert_eq!(t.update_count_in(count_in, t.count_in.load(RELAXED), 10000, 9744, 256), Some(true));
        assert_eq!(t.count_in.load(RELAXED), 0.0);
        assert!(t.playing.load(RELAXED));

        // a Stop meanwhile set count_in to 0: the compare-exchange does not overwrite it
        let t2 = Transport::default();
        t2.sample_rate.store(48000.0, RELAXED);
        t2.bpm.store(120.0, RELAXED);
        t2.count_in.store(0.0, RELAXED);
        assert_eq!(t2.update_count_in(400.0, 400.0, 10000, 0, 256), None);
        assert_eq!(t2.count_in.load(RELAXED), 0.0);
        assert!(!t2.playing.load(RELAXED));
    }

    #[test]
    fn transport_markers_are_published_and_read_once() {
        let t = Transport::default();
        let mut plan = MarkerPlan::default();
        plan.count = 2;
        plan.jumps[0] = MarkerJump { at: 100, kind: JumpKind::Jump, to: 10 };
        plan.jumps[1] = MarkerJump { at: 200, kind: JumpKind::Metronome, to: 1 };
        plan.wrap_to = 5;
        plan.start = 3;
        plan.song_end = 900;
        t.publish_markers(&plan);

        let mut read = MarkerPlan::default();
        let mut version = 0;
        assert!(t.read_markers(&mut read, &mut version));
        assert_eq!(read, plan);
        // nothing new: kept as it was
        assert!(!t.read_markers(&mut read, &mut version));

        plan.count = 1;
        plan.jumps[0] = MarkerJump { at: 50, kind: JumpKind::Pause, to: 0 };
        t.publish_markers(&plan);
        assert!(t.read_markers(&mut read, &mut version));
        assert_eq!(read.count, 1);
        assert_eq!(read.jumps[0].kind, JumpKind::Pause);
    }

    #[test]
    fn transport_signatures_are_published_and_read_once() {
        let t = Transport::default();
        let mut out = [Signature::default(); MAX_SIGNATURES];
        let mut version = 0;
        // nothing published yet: version 0 is the reader's, so nothing new
        assert_eq!(t.read_signatures(&mut out, &mut version), None);

        // the song's own meter alone
        t.publish_signatures(384, 96, &[]);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(1));
        assert_eq!(out[0], Signature { tick: 0, length: 384, beat: 96 });
        assert_eq!(t.read_signatures(&mut out, &mut version), None);

        // 6/8 at tick 768: length PPQ(960)·4·6/8 = 2880, beat 2880/6 = 480; 3/4 at 1536: 2880 / 960
        t.publish_signatures(384, 96, &[(768, 6, 8), (1536, 3, 4)]);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(3));
        assert_eq!(out[1], Signature { tick: 768, length: 2880, beat: 480 });
        assert_eq!(out[2], Signature { tick: 1536, length: 2880, beat: 960 });

        // a change at tick 0 replaces the default slot instead of appending
        t.publish_signatures(384, 96, &[(0, 6, 8)]);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(1));
        assert_eq!(out[0], Signature { tick: 0, length: 2880, beat: 480 });

        // a negative tick clamps to 0 (and also replaces slot 0)
        t.publish_signatures(384, 96, &[(-50, 2, 4)]);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(1));
        assert_eq!(out[0], Signature { tick: 0, length: 1920, beat: 960 });

        // denominator 0 reads as 1, as the C++ jmax(1, ...)
        t.publish_signatures(384, 96, &[(96, 2, 0)]);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(2));
        assert_eq!(out[1], Signature { tick: 96, length: 7680, beat: 3840 });

        // the table caps at MAX_SIGNATURES entries
        let many: Vec<(i64, i32, i32)> = (1..=100).map(|k| (k * 96, 4, 4)).collect();
        t.publish_signatures(384, 96, &many);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(MAX_SIGNATURES));
        assert_eq!(out[MAX_SIGNATURES - 1].tick, 63 * 96);

        // while the writer holds the version odd, readers keep their copy
        t.signature_version.fetch_add(1, Ordering::AcqRel);
        assert_eq!(t.read_signatures(&mut out, &mut version), None);
        t.signature_version.fetch_add(1, Ordering::AcqRel);
        assert_eq!(t.read_signatures(&mut out, &mut version), Some(MAX_SIGNATURES));
    }
}
