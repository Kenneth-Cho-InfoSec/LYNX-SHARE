//! Port of the state machine of `src/engine/AbletonLink.{h,cpp}`: LYNX as a peer of an Ableton Link session —
//! the message-thread switches (`set_enabled`, `propose_tempo`, start-stop-sync takes), the atomics the UI reads,
//! and the audio-thread `begin_block` that follows the session's tempo and phase (rules 1–4 are
//! `lynx-engine-e`'s `link_sync` arbiter, reused here). The networking is Ableton's Link library in the C++; here
//! it is the [`LinkSession`] boundary (capture / commit a session state, the host-time filter), which a real
//! binding and the tests' fake both implement. `--linktest` (`selfTest`) and `makeTestPeer` need the live
//! library and a network, so they stay with that binding; nothing here opens a socket until a session exists,
//! exactly as in the C++ ("tests, --snapshot and renders never open a socket").
//!
//! The C++ audio thread reads the impl through an atomic pointer and its atomics lock-free; here the session and
//! the audio-thread state sit behind mutexes (the host's other device ports take the same boundary), and the
//! message-thread flags stay atomics with the same relaxed loads.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use lynx_engine_e::link_sync::{self, ArbiterInput, TempoArbiter};

/// `ppq` in AbletonLink.cpp (`Song.h`): ticks per quarter note.
pub const PPQ: f64 = 960.0;

/// The transport fields `beginBlock` reads and writes (the C++ `Transport` atomics; `linkWaiting`'s
/// compare-exchange on true is a plain read-and-clear here because the caller holds the transport).
#[derive(Clone, Debug)]
pub struct LinkTransport {
    pub playing: bool,
    pub link_waiting: bool,
    pub position_ticks: f64,
    pub link_quantum: f64,
    pub project_bpm: f64,
    pub song_tempo_now: f64,
    pub song_tempo_map: bool,
    pub external_bpm: f64,
    pub link_bpm: f64,
    pub user_jumps: u64,
}

impl Default for LinkTransport {
    fn default() -> Self {
        Self {
            playing: false,
            link_waiting: false,
            position_ticks: 0.0,
            link_quantum: 4.0,
            project_bpm: 120.0,
            song_tempo_now: 120.0,
            song_tempo_map: false,
            external_bpm: 0.0,
            link_bpm: 0.0,
            user_jumps: 0,
        }
    }
}

/// One captured Link session state (`ableton::Link::SessionState`), with the operations `beginBlock` performs on
/// it before committing. Times are host times in microseconds, as Link's clock gives them.
pub trait SessionState {
    fn tempo(&self) -> f64;
    fn is_playing(&self) -> bool;
    fn beat_at_time(&self, host_time_us: i64, quantum: f64) -> f64;
    fn time_at_beat(&self, beat: f64, quantum: f64) -> i64;
    fn request_beat_at_time(&mut self, beat: f64, host_time_us: i64, quantum: f64);
    fn request_beat_at_start_playing_time(&mut self, beat: f64, quantum: f64);
    fn set_is_playing(&mut self, playing: bool, host_time_us: i64);
    fn set_is_playing_and_request_beat_at_time(&mut self, playing: bool, host_time_us: i64, beat: f64, quantum: f64);
    fn set_tempo(&mut self, bpm: f64, host_time_us: i64);
}

/// The Link session itself (`ableton::Link` plus its `HostTimeFilter`): created on the first switch-on with the
/// clamped project tempo, enabled/disabled from the message thread, captured on the audio thread.
pub trait LinkSession {
    type State: SessionState;

    fn new_session(bpm: f64) -> Self;
    fn is_enabled(&self) -> bool;
    fn enable(&mut self, on: bool);
    fn enable_start_stop_sync(&mut self, on: bool);
    /// How many peers the session currently has (Link's callback in the C++ stores this into the atomic).
    fn num_peers(&self) -> usize;
    fn clock_micros(&self) -> i64;
    /// The app-thread state (`captureAppSessionState`): its tempo, and setting it (`commitAppSessionState`).
    fn app_tempo(&self) -> f64;
    fn app_set_tempo(&mut self, bpm: f64, at_us: i64);

    fn capture_audio_state(&mut self) -> Self::State;
    fn commit_audio_state(&mut self, state: Self::State);

    /// The host-time filter: `sampleTimeToHostTime`, and the reset when the sample clock starts over.
    fn reset_host_time_filter(&mut self);
    fn sample_time_to_host_time(&mut self, sample_time: f64) -> i64;
}

/// The audio-thread cost of `begin_block` (`AbletonLink::Stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub blocks: u64,
    pub mean_us: f64,
    pub max_us: f64,
}

#[derive(Default)]
struct Rt {
    active: bool,
    seen_resets: u32,
    running: bool,
    pending: bool,
    start_beat: f64,
    steady: f64,
    session_playing: bool,
    answering_peer: bool,
    sample_rate: f64,
    sample_time: i64,
    arbiter: TempoArbiter,
}

impl Rt {
    fn new() -> Self {
        Self { sample_rate: 44100.0, ..Self::default() }
    }
}

/// `lynx::AbletonLink`, generic over the session binding.
pub struct AbletonLink<S: LinkSession> {
    session: Mutex<Option<S>>,
    rt: Mutex<Rt>,
    enabled: AtomicBool,
    start_stop: AtomicBool,
    peer_tempo: AtomicBool,
    remote_start: AtomicBool,
    remote_stop: AtomicBool,
    num_peers: AtomicI32,
    shown_tempo: AtomicU64, // f64 bits
    progress: AtomicU64,    // f64 bits
    resets: AtomicU32,
    stat_blocks: AtomicU64,
    stat_sum: AtomicU64, // f64 bits
    stat_max: AtomicU64, // f64 bits
}

fn f64_bits(v: f64) -> AtomicU64 {
    AtomicU64::new(v.to_bits())
}

impl<S: LinkSession> AbletonLink<S> {
    pub fn new() -> Self {
        Self {
            session: Mutex::new(None),
            rt: Mutex::new(Rt::new()),
            enabled: AtomicBool::new(false),
            start_stop: AtomicBool::new(false),
            peer_tempo: AtomicBool::new(false),
            remote_start: AtomicBool::new(false),
            remote_stop: AtomicBool::new(false),
            num_peers: AtomicI32::new(0),
            shown_tempo: f64_bits(0.0),
            progress: f64_bits(-1.0),
            resets: AtomicU32::new(0),
            stat_blocks: AtomicU64::new(0),
            stat_sum: f64_bits(0.0),
            stat_max: f64_bits(0.0),
        }
    }

    fn lock_session(&self) -> std::sync::MutexGuard<'_, Option<S>> {
        self.session.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn lock_rt(&self) -> std::sync::MutexGuard<'_, Rt> {
        self.rt.lock().unwrap_or_else(|p| p.into_inner())
    }

    // --- message thread ----------------------------------------------------------------------------------------------

    /// Joins or leaves the network session. On joining, a session of LYNX alone takes `project_bpm`; a running
    /// one keeps its tempo (the first peer sets it). The session is created here, on the first switch-on.
    pub fn set_enabled(&self, on: bool, project_bpm: f64) {
        let mut guard = self.lock_session();
        if on && guard.is_none() {
            let mut session = S::new_session(project_bpm.clamp(20.0, 999.0));
            let start_stop = self.start_stop.load(Ordering::Relaxed);
            session.enable_start_stop_sync(start_stop);
            *guard = Some(session);
        }
        let Some(session) = guard.as_mut() else { return };
        self.num_peers.store(session.num_peers() as i32, Ordering::Relaxed);
        if on && !session.is_enabled() {
            // alone, the session keeps LYNX's tempo; joining a running session, its tempo wins (Link merges them)
            let at = session.clock_micros();
            session.app_set_tempo(project_bpm.clamp(20.0, 999.0), at);
            self.resets.fetch_add(1, Ordering::Relaxed);
            self.peer_tempo.store(false, Ordering::Relaxed);
        }
        session.enable(on);
        self.enabled.store(on, Ordering::Relaxed);
        if !on {
            self.num_peers.store(0, Ordering::Relaxed);
            self.shown_tempo.store(0.0f64.to_bits(), Ordering::Relaxed);
            self.progress.store((-1.0f64).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_start_stop_sync(&self, on: bool) {
        self.start_stop.store(on, Ordering::Relaxed);
        if let Some(session) = self.lock_session().as_mut() {
            session.enable_start_stop_sync(on);
        }
    }

    pub fn start_stop_sync(&self) -> bool {
        self.start_stop.load(Ordering::Relaxed)
    }

    pub fn peers(&self) -> i32 {
        self.num_peers.load(Ordering::Relaxed)
    }

    /// The session's tempo as the audio thread last saw it (0 = Link off or not running yet).
    pub fn session_tempo(&self) -> f64 {
        f64::from_bits(self.shown_tempo.load(Ordering::Relaxed))
    }

    /// While the transport is stopped (or waits for the session) with another peer: how far the session is
    /// through the quantum, counted to where Play would start (0..1); -1 = nothing to show.
    pub fn start_progress(&self) -> f64 {
        f64::from_bits(self.progress.load(Ordering::Relaxed))
    }

    /// A peer changed the tempo since LYNX last set it (the project takes it when Link is switched off).
    pub fn tempo_changed_by_peer(&self) -> bool {
        self.peer_tempo.load(Ordering::Relaxed)
    }

    /// A tempo the user set (sent at once, without waiting for the next block).
    pub fn propose_tempo(&self, bpm: f64) {
        if !self.enabled.load(Ordering::Relaxed) || bpm <= 0.0 {
            return;
        }
        let mut guard = self.lock_session();
        let Some(session) = guard.as_mut() else { return };
        if (session.app_tempo() - bpm).abs() < 1.0e-6 {
            return;
        }
        let at = session.clock_micros();
        session.app_set_tempo(bpm, at);
    }

    /// Start Stop Sync: a peer started / stopped the session. True once per start.
    pub fn take_remote_start(&self) -> bool {
        self.remote_start.swap(false, Ordering::Relaxed)
    }

    pub fn take_remote_stop(&self) -> bool {
        self.remote_stop.swap(false, Ordering::Relaxed)
    }

    // --- audio thread --------------------------------------------------------------------------------------------------

    pub fn device_started(&self, sample_rate: f64) {
        {
            let mut rt = self.lock_rt();
            rt.sample_rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
            rt.sample_time = 0;
        }
        if let Some(session) = self.lock_session().as_mut() {
            session.reset_host_time_filter(); // (reserved storage: no allocation)
        }
    }

    /// Before the block: the session's tempo and phase move the transport (its `link_bpm`, a jump of
    /// `position_ticks`, a start that waits). Returns the sample of this block where playback starts (the engine
    /// splits the block there and sets `playing`), or -1. `output_latency_ms` = when the block's first sample is
    /// heard after the callback.
    pub fn begin_block(&self, transport: &mut LinkTransport, num_samples: i32, output_latency_ms: f64) -> i32 {
        let on = self.enabled.load(Ordering::Relaxed) && self.lock_session().is_some();
        if !on {
            let mut rt = self.lock_rt();
            if rt.active {
                rt.active = false;
                transport.link_bpm = 0.0;
                // a start that was waiting goes ahead at once
                if transport.link_waiting {
                    transport.link_waiting = false;
                    transport.playing = true;
                }
            }
            return -1;
        }
        let cost_start = Instant::now();
        let mut rt = self.lock_rt();
        let sr = rt.sample_rate;
        let reset_count = self.resets.load(Ordering::Relaxed);
        let fresh = !rt.active || reset_count != rt.seen_resets;
        let mut guard = self.lock_session();
        let session = guard.as_mut().expect("checked above");
        if fresh {
            // (the sample clock didn't run while Link was off: its host-time fit starts over; no allocation)
            session.reset_host_time_filter();
            rt.sample_time = 0;
        }
        let host_time = session.sample_time_to_host_time(rt.sample_time as f64)
            + (output_latency_ms * 1000.0).round() as i64;
        rt.sample_time += num_samples as i64;
        let mut state = session.capture_audio_state();
        let mut commit = false;
        let quantum = transport.link_quantum.max(1.0);
        let position_beats = transport.position_ticks / PPQ;
        let playing = transport.playing;
        let external = transport.external_bpm;
        let peers = {
            let n = session.num_peers() as i32;
            self.num_peers.store(n, Ordering::Relaxed);
            n
        };
        let sync_start_stop = self.start_stop.load(Ordering::Relaxed);
        let mut start_sample: i32 = -1;
        let mut started = false;

        let mut input = ArbiterInput {
            session_bpm: state.tempo(),
            project_bpm: transport.project_bpm,
            song_bpm: if transport.song_tempo_now <= 0.0 {
                transport.project_bpm
            } else {
                transport.song_tempo_now
            },
            tempo_map: transport.song_tempo_map,
            external_bpm: external,
            ..ArbiterInput::default()
        };

        // Link was just switched on (or on again): LYNX's state starts over
        if fresh {
            rt.active = true;
            rt.seen_resets = reset_count;
            rt.pending = false;
            rt.running = playing;
            rt.steady = position_beats;
            rt.session_playing = state.is_playing();
            rt.arbiter.reset(&input);
            // already playing alone: the session takes LYNX's beat (with peers LYNX moves to theirs, below)
            if playing {
                state.request_beat_at_time(position_beats, host_time, quantum);
                commit = true;
            }
        }

        // Start Stop Sync: a peer's start or stop since the last block (the UI presses Play / Stop, so everything
        // a press does happens; the start then lands on the peer's start time)
        if sync_start_stop && state.is_playing() != rt.session_playing {
            if state.is_playing() && !rt.running && !rt.pending && !playing {
                self.remote_start.store(true, Ordering::Relaxed);
                rt.answering_peer = true;
            } else if !state.is_playing() && (rt.running || rt.pending) {
                self.remote_stop.store(true, Ordering::Relaxed);
            }
        }

        // a Stop pressed while the start was waiting
        if rt.pending && !transport.link_waiting {
            rt.pending = false;
            if sync_start_stop {
                state.set_is_playing(false, host_time);
                commit = true;
            }
        }

        // Play pressed (by the user, or by the UI for a peer's start): the session decides when
        if playing && !rt.running && !rt.pending {
            rt.start_beat = position_beats;
            if sync_start_stop && state.is_playing() && rt.answering_peer {
                state.request_beat_at_start_playing_time(position_beats, quantum); // (a peer's start: on its start time)
            } else if sync_start_stop && state.is_playing() {
                state.request_beat_at_time(position_beats, host_time, quantum); // (joining peers that play: the next phase)
            } else if sync_start_stop {
                state.set_is_playing_and_request_beat_at_time(true, host_time, position_beats, quantum);
            } else {
                state.request_beat_at_time(position_beats, host_time, quantum);
            }
            rt.answering_peer = false;
            commit = true;
            let start_at = state.time_at_beat(position_beats, quantum);
            let half_sample = (0.5e6 / sr) as i64;
            if external > 0.0 || start_at <= host_time + half_sample || peers == 0 {
                rt.running = true;
                rt.steady = position_beats;
                started = true;
            } else {
                transport.playing = false; // nothing plays until the session's phase
                transport.link_waiting = true;
                rt.pending = true;
            }
        } else if !playing && rt.running {
            // stopped (Stop, a marker pause, a peer's stop pressed by the UI)
            rt.running = false;
            if sync_start_stop {
                state.set_is_playing(false, host_time);
                commit = true;
            }
        }

        // a waiting start: this block if the session reaches the phase in it
        if rt.pending {
            let start_at = state.time_at_beat(rt.start_beat, quantum);
            let offset = (start_at - host_time) as f64 * sr / 1.0e6;
            if offset < num_samples as f64 {
                if transport.link_waiting {
                    transport.link_waiting = false;
                    start_sample = ((offset - 1.0e-6).ceil() as i32).clamp(0, num_samples - 1);
                    rt.running = true;
                    started = true;
                    rt.steady = rt.start_beat; // (at start_sample)
                }
                rt.pending = false;
            }
        }

        // the tempo (core/LinkSync.h rules 1-4, lynx-engine-e's arbiter)
        input.playing = rt.running;
        input.started = started;
        let tempo = rt.arbiter.step(&input);
        if tempo.propose > 0.0 {
            state.set_tempo(tempo.propose, host_time);
            commit = true;
        }
        let session_tempo = state.tempo();
        // the values the rest of this block reads from the state (the C++ reads them off the captured state
        // object after committing it; here they are taken before the commit consumes it)
        let session_playing = state.is_playing();
        let session_beat = state.beat_at_time(host_time, quantum);
        if commit {
            session.commit_audio_state(state);
        }
        rt.session_playing = session_playing;
        self.peer_tempo.store(rt.arbiter.changed_by_peer(), Ordering::Relaxed);

        // the phase: LYNX's clock follows the session (nudged, or a jump when far off); an external clock owns it
        let mut bpm = tempo.play;
        if rt.running && !started && external <= 0.0 {
            let error = link_sync::phase_error(session_beat, rt.steady, quantum);
            let follow = link_sync::follow(tempo.play, error, &link_sync::FollowLaw::default());
            if follow.jump != 0.0 {
                transport.position_ticks += follow.jump * PPQ;
                transport.user_jumps += 1;
                rt.steady += follow.jump;
            }
            bpm = follow.bpm;
        }
        transport.link_bpm = bpm;
        if rt.running {
            rt.steady += (num_samples - start_sample.max(0)) as f64 * bpm / (60.0 * sr);
        }

        // what the UI shows
        self.shown_tempo.store(link_sync::display_tempo(session_tempo).to_bits(), Ordering::Relaxed);
        if !rt.running && peers > 0 {
            let from = if rt.pending { rt.start_beat } else { position_beats };
            let shown = link_sync::phase(session_beat - from, quantum) / quantum;
            self.progress.store(shown.to_bits(), Ordering::Relaxed);
        } else {
            self.progress.store((-1.0f64).to_bits(), Ordering::Relaxed);
        }

        let us = cost_start.elapsed().as_secs_f64() * 1.0e6;
        self.stat_blocks.fetch_add(1, Ordering::Relaxed);
        let sum = f64::from_bits(self.stat_sum.load(Ordering::Relaxed)) + us;
        self.stat_sum.store(sum.to_bits(), Ordering::Relaxed);
        if us > f64::from_bits(self.stat_max.load(Ordering::Relaxed)) {
            self.stat_max.store(us.to_bits(), Ordering::Relaxed);
        }
        start_sample
    }

    pub fn stats(&self) -> Stats {
        let blocks = self.stat_blocks.load(Ordering::Relaxed);
        Stats {
            blocks,
            mean_us: if blocks > 0 {
                f64::from_bits(self.stat_sum.load(Ordering::Relaxed)) / blocks as f64
            } else {
                0.0
            },
            max_us: f64::from_bits(self.stat_max.load(Ordering::Relaxed)),
        }
    }

    pub fn reset_stats(&self) {
        self.stat_blocks.store(0, Ordering::Relaxed);
        self.stat_sum.store(0.0f64.to_bits(), Ordering::Relaxed);
        self.stat_max.store(0.0f64.to_bits(), Ordering::Relaxed);
    }
}

impl<S: LinkSession> Default for AbletonLink<S> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct FakeState {
        tempo: f64,
        playing: bool,
        anchor_beat: f64,
        anchor_time: i64,
        start_time: i64,
        next_start: Option<i64>,
    }

    impl FakeState {
        fn beat_at(&self, t: i64) -> f64 {
            self.anchor_beat + (t - self.anchor_time) as f64 * self.tempo / 60.0e6
        }
        fn align_to(&mut self, beat: f64, t: i64, quantum: f64) {
            // the beat at `t` takes `beat`'s phase, on the shortest way (Link's requestBeatAtTime)
            let err = link_sync::phase_error(beat, self.beat_at(t), quantum);
            let at_t = self.beat_at(t) + err;
            self.anchor_beat = at_t;
            self.anchor_time = t;
        }
    }

    impl SessionState for FakeState {
        fn tempo(&self) -> f64 {
            self.tempo
        }
        fn is_playing(&self) -> bool {
            self.playing
        }
        fn beat_at_time(&self, host_time_us: i64, _quantum: f64) -> f64 {
            self.beat_at(host_time_us)
        }
        fn time_at_beat(&self, beat: f64, quantum: f64) -> i64 {
            if let Some(t) = self.next_start {
                return t;
            }
            let at_anchor = self.beat_at(self.anchor_time);
            let target = link_sync::next_beat_with_phase(at_anchor, beat, quantum);
            self.anchor_time + ((target - self.anchor_beat) * 60.0e6 / self.tempo).round() as i64
        }
        fn request_beat_at_time(&mut self, beat: f64, host_time_us: i64, quantum: f64) {
            self.align_to(beat, host_time_us, quantum);
        }
        fn request_beat_at_start_playing_time(&mut self, beat: f64, quantum: f64) {
            self.align_to(beat, self.start_time, quantum);
        }
        fn set_is_playing(&mut self, playing: bool, host_time_us: i64) {
            self.playing = playing;
            if playing {
                self.start_time = host_time_us;
            }
            let b = self.beat_at(host_time_us);
            self.anchor_beat = b;
            self.anchor_time = host_time_us;
        }
        fn set_is_playing_and_request_beat_at_time(&mut self, playing: bool, host_time_us: i64, beat: f64, quantum: f64) {
            self.playing = playing;
            self.start_time = host_time_us;
            self.align_to(beat, host_time_us, quantum);
        }
        fn set_tempo(&mut self, bpm: f64, host_time_us: i64) {
            let b = self.beat_at(host_time_us);
            self.anchor_beat = b;
            self.anchor_time = host_time_us;
            self.tempo = bpm;
        }
    }

    struct FakeSession {
        state: FakeState,
        enabled: bool,
        peers: usize,
        clock: i64,
        rate: f64,
        created_bpm: f64,
    }

    impl LinkSession for FakeSession {
        type State = FakeState;

        fn new_session(bpm: f64) -> Self {
            Self {
                state: FakeState { tempo: bpm, playing: false, anchor_beat: 0.0, anchor_time: 0, start_time: 0, next_start: None },
                enabled: false,
                peers: 0,
                clock: 0,
                rate: 48000.0,
                created_bpm: bpm,
            }
        }
        fn is_enabled(&self) -> bool {
            self.enabled
        }
        fn enable(&mut self, on: bool) {
            self.enabled = on;
        }
        fn enable_start_stop_sync(&mut self, _on: bool) {}
        fn num_peers(&self) -> usize {
            self.peers
        }
        fn clock_micros(&self) -> i64 {
            self.clock
        }
        fn app_tempo(&self) -> f64 {
            self.state.tempo
        }
        fn app_set_tempo(&mut self, bpm: f64, at_us: i64) {
            self.state.set_tempo(bpm, at_us);
        }
        fn capture_audio_state(&mut self) -> FakeState {
            self.state.clone()
        }
        fn commit_audio_state(&mut self, state: FakeState) {
            self.state = state;
        }
        fn reset_host_time_filter(&mut self) {}
        fn sample_time_to_host_time(&mut self, sample_time: f64) -> i64 {
            // the simulated callback clock: 256 frames at 48 kHz, host time advancing with the samples
            (sample_time * 1.0e6 / self.rate).round() as i64
        }
    }

    fn link_with_peers(peers: usize) -> AbletonLink<FakeSession> {
        let link = AbletonLink::<FakeSession>::new();
        link.set_enabled(true, 120.0);
        {
            let mut guard = link.lock_session();
            guard.as_mut().unwrap().peers = peers;
        }
        link.device_started(48000.0);
        link
    }

    #[test]
    fn disabled_link_never_touches_the_transport() {
        let link: AbletonLink<FakeSession> = AbletonLink::new();
        let mut t = LinkTransport::default();
        assert_eq!(link.begin_block(&mut t, 256, 0.0), -1);
        assert_eq!(t.link_bpm, 0.0);
        assert!(!link.is_enabled());
    }

    #[test]
    fn creation_clamps_the_tempo_and_first_enable_resets() {
        let link: AbletonLink<FakeSession> = AbletonLink::new();
        link.set_enabled(true, 5000.0);
        assert_eq!(link.lock_session().as_ref().unwrap().created_bpm, 999.0);
        assert!(link.is_enabled());
        // switching off clears what the UI shows
        link.set_enabled(false, 120.0);
        assert_eq!(link.peers(), 0);
        assert_eq!(link.session_tempo(), 0.0);
        assert_eq!(link.start_progress(), -1.0);
    }

    #[test]
    fn alone_play_starts_at_once_and_the_clock_advances() {
        let link = link_with_peers(0);
        let mut t = LinkTransport::default();
        t.playing = true;
        assert_eq!(link.begin_block(&mut t, 256, 0.0), -1);
        assert!(t.playing);
        assert_eq!(t.link_bpm, 120.0);
        assert_eq!(link.session_tempo(), 120.0);
        // a second block: the steady clock advanced by 256 frames at 120 BPM / 48 kHz = 0.010666.. beats
        link.begin_block(&mut t, 256, 0.0);
        let stats = link.stats();
        assert_eq!(stats.blocks, 2);
        assert!(stats.max_us >= stats.mean_us);
    }

    #[test]
    fn waiting_start_lands_inside_the_block_that_reaches_it() {
        let link = link_with_peers(1);
        link.set_start_stop_sync(true);
        {
            // the peers already play; the session's start for our beat is at host time 12000 us
            let mut guard = link.lock_session();
            let s = guard.as_mut().unwrap();
            s.state.playing = true;
            s.state.next_start = Some(12000);
        }
        let mut t = LinkTransport::default();
        link.begin_block(&mut t, 256, 0.0); // the fresh block: Link on, transport still stopped
        t.playing = true;
        assert_eq!(link.begin_block(&mut t, 256, 0.0), -1);
        assert!(!t.playing); // nothing plays until the session's phase
        assert!(t.link_waiting);
        let progress = link.start_progress();
        assert!((0.0..1.0).contains(&progress), "progress {progress}");
        // next block (5333 us later) is past the start: playback begins inside it
        let start = link.begin_block(&mut t, 256, 0.0);
        assert!(!t.link_waiting);
        assert!((0..256).contains(&start), "start sample {start}");
        assert_eq!(link.start_progress(), -1.0); // running now: nothing to show
    }

    #[test]
    fn a_stop_while_waiting_cancels_the_start() {
        let link = link_with_peers(1);
        link.set_start_stop_sync(true);
        {
            let mut guard = link.lock_session();
            let s = guard.as_mut().unwrap();
            s.state.playing = true;
            s.state.next_start = Some(12000);
        }
        let mut t = LinkTransport::default();
        link.begin_block(&mut t, 256, 0.0);
        t.playing = true;
        link.begin_block(&mut t, 256, 0.0);
        assert!(t.link_waiting);
        t.playing = false;
        t.link_waiting = false; // the UI's Stop clears it; beginBlock then cancels the wait
        assert_eq!(link.begin_block(&mut t, 256, 0.0), -1);
        assert!(!link.lock_session().as_ref().unwrap().state.playing);
    }

    #[test]
    fn peer_tempo_and_project_edit_are_arbitrated() {
        let link = link_with_peers(1);
        let mut t = LinkTransport::default();
        t.playing = true;
        link.begin_block(&mut t, 256, 0.0); // starts (next_start unset: phase aligned)
        // a peer changes the tempo while the song has a tempo map: overridden, and marked changed-by-peer
        t.song_tempo_map = true;
        {
            let mut guard = link.lock_session();
            let s = guard.as_mut().unwrap();
            s.state.set_tempo(133.0, 5333); // at this block's host time, so the phase error stays ~0
        }
        link.begin_block(&mut t, 256, 0.0);
        assert_eq!(t.link_bpm, 133.0);
        assert!(link.tempo_changed_by_peer());
        // the user edits the project tempo: proposed to the session at once, and no longer a peer's change
        t.project_bpm = 110.0;
        t.song_tempo_now = 110.0;
        link.begin_block(&mut t, 256, 0.0);
        assert_eq!(link.lock_session().as_ref().unwrap().state.tempo, 110.0);
        assert_eq!(t.link_bpm, 110.0);
        assert!(!link.tempo_changed_by_peer());
    }

    #[test]
    fn far_phase_error_jumps_the_position() {
        let link = link_with_peers(1);
        let mut t = LinkTransport::default();
        t.playing = true;
        link.begin_block(&mut t, 256, 0.0);
        let before = t.position_ticks;
        {
            // the session's phase moves 0.1 beats (more than the 0.05 jump threshold)
            let mut guard = link.lock_session();
            guard.as_mut().unwrap().state.anchor_beat += 0.1;
        }
        link.begin_block(&mut t, 256, 0.0);
        assert_eq!(t.user_jumps, 1);
        assert!((t.position_ticks - before - 0.1 * PPQ).abs() < 1.0e-9, "ticks {}", t.position_ticks - before);
    }

    #[test]
    fn remote_start_and_stop_are_taken_once() {
        let link = link_with_peers(1);
        link.set_start_stop_sync(true);
        let mut t = LinkTransport::default();
        link.begin_block(&mut t, 256, 0.0);
        {
            link.lock_session().as_mut().unwrap().state.playing = true;
        }
        link.begin_block(&mut t, 256, 0.0);
        assert!(link.take_remote_start());
        assert!(!link.take_remote_start());
        // the UI presses Play for the peer; then the peer stops while we run
        t.playing = true;
        link.begin_block(&mut t, 256, 0.0);
        {
            link.lock_session().as_mut().unwrap().state.playing = false;
        }
        link.begin_block(&mut t, 256, 0.0);
        assert!(link.take_remote_stop());
        assert!(!link.take_remote_stop());
    }

    #[test]
    fn propose_tempo_only_when_on_and_changed() {
        let link = link_with_peers(0);
        link.propose_tempo(120.0); // unchanged: nothing happens
        link.propose_tempo(90.0);
        assert_eq!(link.lock_session().as_ref().unwrap().state.tempo, 90.0);
        link.set_enabled(false, 120.0);
        link.propose_tempo(80.0); // off: ignored
        assert_eq!(link.lock_session().as_ref().unwrap().state.tempo, 90.0);
    }

    #[test]
    fn switching_off_releases_a_waiting_start() {
        let link = link_with_peers(1);
        link.set_start_stop_sync(true);
        {
            let mut guard = link.lock_session();
            let s = guard.as_mut().unwrap();
            s.state.playing = true;
            s.state.next_start = Some(12000);
        }
        let mut t = LinkTransport::default();
        link.begin_block(&mut t, 256, 0.0);
        t.playing = true;
        link.begin_block(&mut t, 256, 0.0);
        assert!(t.link_waiting);
        link.set_enabled(false, 120.0);
        assert_eq!(link.begin_block(&mut t, 256, 0.0), -1);
        assert!(t.playing);
        assert!(!t.link_waiting);
        assert_eq!(t.link_bpm, 0.0);
    }
}
