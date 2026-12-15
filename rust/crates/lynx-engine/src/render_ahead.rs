//! Port of `src/core/RenderAhead.h` / `RenderAhead.cpp`: the app-wide option, the live-target seqlock, the transport
//! model and sub-block planning, the counters and the split CPU meter, the probe's verdict, and now the `Block`,
//! the partition (`partitionOf` / `computePartition` over a `Song` + `MixerGraph`) and the `RenderAhead` ring class.
//!
//! Boundary: the render-ahead *thread* and snapshot exchange are the caller's (the ring is filled by `produce`
//! from whatever thread the engine chooses); the two `RackCore`s and their split boundaries are `rack_render`'s.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};

use lynx_core::song::markerplan::MarkerPlan;
use lynx_core::song::scheduler::playback_loop;
use lynx_core::song::PPQ;

/// Options > Audio settings > "Render ahead (lower CPU at small buffers)": on by default (O22).
pub fn render_ahead_option() -> &'static AtomicBool {
    static ON: AtomicBool = AtomicBool::new(true);
    &ON
}

pub mod renderahead {
    use super::*;
    use lynx_core::song::markerplan::{marker_step, transport_reached, transport_samples_until};

    /// The live targets the engine knows (UI / MIDI threads write, the audio thread reads): a seqlock.
    pub const MAX_CHANNELS: usize = 64;
    pub const MAX_TRACKS: usize = 32;

    #[derive(Debug)]
    pub struct Targets {
        version_counter: AtomicU32,
        channel_list: [AtomicI32; MAX_CHANNELS],
        track_list: [AtomicI32; MAX_TRACKS],
        channel_total: AtomicI32,
        track_total: AtomicI32,
        tweaks: AtomicU32,
    }

    impl Default for Targets {
        fn default() -> Self {
            Self {
                version_counter: AtomicU32::new(0),
                channel_list: std::array::from_fn(|_| AtomicI32::new(0)),
                track_list: std::array::from_fn(|_| AtomicI32::new(0)),
                channel_total: AtomicI32::new(0),
                track_total: AtomicI32::new(0),
                tweaks: AtomicU32::new(0),
            }
        }
    }

    impl Targets {
        pub fn publish(&self, channels: &[i32], tracks: &[i32]) {
            let channel_count = channels.len().min(MAX_CHANNELS);
            let track_count = tracks.len().min(MAX_TRACKS);
            self.version_counter.fetch_add(1, Ordering::AcqRel); // odd: writing
            for (i, &c) in channels.iter().take(channel_count).enumerate() {
                self.channel_list[i].store(c, Ordering::Relaxed);
            }
            for (i, &t) in tracks.iter().take(track_count).enumerate() {
                self.track_list[i].store(t, Ordering::Relaxed);
            }
            self.channel_total.store(channel_count as i32, Ordering::Relaxed);
            self.track_total.store(track_count as i32, Ordering::Relaxed);
            self.version_counter.fetch_add(1, Ordering::AcqRel); // even: ready
        }

        /// False: unchanged since `version` (or being written: try again next block).
        pub fn read(
            &self,
            channels: &mut [i32; MAX_CHANNELS],
            channel_count: &mut i32,
            tracks: &mut [i32; MAX_TRACKS],
            track_count: &mut i32,
            version: &mut u32,
        ) -> bool {
            let before = self.version_counter.load(Ordering::Acquire);
            if (before & 1) != 0 || before == *version {
                return false;
            }
            let nc = self.channel_total.load(Ordering::Relaxed).clamp(0, MAX_CHANNELS as i32);
            let nt = self.track_total.load(Ordering::Relaxed).clamp(0, MAX_TRACKS as i32);
            let mut c = [0; MAX_CHANNELS];
            let mut t = [0; MAX_TRACKS];
            for i in 0..nc as usize {
                c[i] = self.channel_list[i].load(Ordering::Relaxed);
            }
            for i in 0..nt as usize {
                t[i] = self.track_list[i].load(Ordering::Relaxed);
            }
            if self.version_counter.load(Ordering::Acquire) != before {
                return false; // written meanwhile: next block
            }
            *channels = c;
            *tracks = t;
            *channel_count = nc;
            *track_count = nt;
            *version = before;
            true
        }

        /// An edit that may reach the part rendered ahead without a new snapshot.
        pub fn tweaked(&self) {
            self.tweaks.fetch_add(1, Ordering::Relaxed);
        }
        pub fn tweak_count(&self) -> u32 {
            self.tweaks.load(Ordering::Relaxed)
        }
    }

    /// The device callback's transport, as it moves the song position block by block.
    #[derive(Clone, Debug, Default)]
    pub struct TransportModel {
        pub sample_rate: f64,
        pub device_block: i32,
        pub offset: i32,
        pub song_mode: bool,
        pub loop_start: f64,
        pub loop_end: f64,
        pub song_end: f64,
        pub song_start: f64,
        pub linear: bool,
        pub through_region: bool,
        pub markers: Option<MarkerPlan>,
        pub pending_at: f64, // the user's quantized jump waiting at this tick (< 0 = none)
        pub predictable: bool,
    }

    impl TransportModel {
        pub fn new() -> Self {
            Self { sample_rate: 44100.0, predictable: true, pending_at: -1.0, ..Default::default() }
        }
    }

    impl PartialEq for TransportModel {
        fn eq(&self, o: &Self) -> bool {
            // (offset is where the current sub-block starts: it moves every sub-block and changes no prediction)
            self.sample_rate == o.sample_rate
                && self.device_block == o.device_block
                && self.song_mode == o.song_mode
                && self.loop_start == o.loop_start
                && self.loop_end == o.loop_end
                && self.song_end == o.song_end
                && self.song_start == o.song_start
                && self.linear == o.linear
                && self.through_region == o.through_region
                && self.pending_at == o.pending_at
                && self.predictable == o.predictable
                && self.markers.is_some() == o.markers.is_some()
                && match (&self.markers, &o.markers) {
                    (None, _) => true,
                    (Some(a), Some(b)) => {
                        a.count == b.count
                            && a.wrap_to == b.wrap_to
                            && a.start == b.start
                            && a.jumps[..a.count.min(a.jumps.len())]
                                .iter()
                                .zip(b.jumps.iter())
                                .all(|(x, y)| x.at == y.at && x.to == y.to && x.kind == y.kind)
                    }
                    _ => false,
                }
        }
    }

    /// One sub-block of the device callback while playing.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct SubBlock {
        pub start: f64, // the sub-block's first tick (after a wrap at the loop's end)
        pub samples: i32,
        pub next: f64, // the transport's position after it (wrapped at the loop's end)
        pub last: bool, // a marker jump / pause is due after it: nothing after it can be foreseen
    }

    /// The transport's ticks per sample at `bpm`.
    pub fn transport_tps(bpm: f64, sample_rate: f64) -> f64 {
        bpm * PPQ as f64 / (60.0 * sample_rate)
    }

    /// `AudioEngine::audioDeviceIOCallbackWithContext`, one turn of its loop while playing.
    pub fn plan_sub_block(m: &TransportModel, position: f64, done: i32, tps: f64) -> SubBlock {
        let mut position = position;
        let mut s = SubBlock::default();
        let mut n = m.device_block - done;
        let lp = playback_loop(
            m.song_mode,
            if m.through_region { 0.0 } else { m.loop_start },
            if m.through_region { 0.0 } else { m.loop_end },
            if m.linear { 0.0 } else { m.song_end },
            m.song_start,
        );
        let looping = lp.active() && tps > 0.0;
        let region_on = !m.through_region && m.loop_end > m.loop_start;
        let wrap_to = m.markers.as_ref().map_or(0.0, |p| p.wrap_to as f64);
        let song_wrap = if region_on { lp.start } else { wrap_to.clamp(lp.start, (lp.start).max(lp.end - 1.0)) };
        if looping {
            if transport_reached(position, lp.end) {
                position = song_wrap;
            }
            n = transport_samples_until(position, lp.end, tps, n);
        }
        let mut jump = None;
        let mut user_jump = false;
        if tps > 0.0 && m.song_mode {
            if let Some(markers) = &m.markers {
                let step = marker_step(markers, position, n, tps, m.pending_at);
                n = step.samples;
                jump = step.jump;
                user_jump = step.user_jump;
            }
        }
        s.start = position;
        s.samples = n;
        let mut after = position + n as f64 * tps;
        if user_jump && transport_reached(after, m.pending_at) {
            s.last = true; // the user's quantized jump: the callback moves the position
        } else if let Some(j) = jump {
            if transport_reached(after, j.at as f64) {
                s.last = true; // a marker jump / pause
            }
        } else if looping && transport_reached(after, lp.end) {
            after = song_wrap;
        }
        s.next = after;
        s
    }

    /// Counters for the tests, perfbench and the CPU panel.
    #[derive(Debug, Default)]
    pub struct Stats {
        pub blocks: AtomicU64,
        pub from_ring: AtomicU64,
        pub waited: AtomicU64,
        pub inline: AtomicU64,
        pub flushes: AtomicU64,
        pub drains: AtomicU64,
        pub engagements: AtomicU64,
        pub partition_changes: AtomicU64,
        pub promoted: AtomicU64,
        pub split_mismatches: AtomicU64,
        pub states_swapped: AtomicU64,
        pub backoffs: AtomicU64,
        pub probes: AtomicU64,
        pub kept_on: AtomicU64,
        pub kept_off: AtomicU64,
        pub kept_for_overruns: AtomicU64,
        // the last probe: the rack's CPU (% of a core) and overruns per minute, render-ahead off and on
        pub probe_cpu_off: AtomicU32,
        pub probe_cpu_on: AtomicU32,
        pub probe_over_off: AtomicU32,
        pub probe_over_on: AtomicU32,
        pub ahead_channels: AtomicI32,
        pub ahead_tracks: AtomicI32,
        pub boundary: AtomicI32,
        pub window: AtomicI32,
        pub engaged: AtomicBool,
        // the split CPU meter: the callback's own time, the render-ahead thread's, and the audio, in ns
        pub live_ns: AtomicU64,
        pub ahead_ns: AtomicU64,
        pub audio_ns: AtomicU64,
    }

    impl Stats {
        pub fn probe_cpu_off(&self) -> f32 {
            f32::from_bits(self.probe_cpu_off.load(Ordering::Relaxed))
        }
        pub fn probe_cpu_on(&self) -> f32 {
            f32::from_bits(self.probe_cpu_on.load(Ordering::Relaxed))
        }
        pub fn probe_over_off(&self) -> f32 {
            f32::from_bits(self.probe_over_off.load(Ordering::Relaxed))
        }
        pub fn probe_over_on(&self) -> f32 {
            f32::from_bits(self.probe_over_on.load(Ordering::Relaxed))
        }
    }

    /// The split CPU meter's figures between two readings: the live part and the part rendered ahead as shares of
    /// real time (1 = one core for the whole time the audio lasts).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct SplitLoad {
        pub live: f64,
        pub ahead: f64,
        pub valid: bool, // false: no audio was rendered since the last reading
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct SplitLoadReader {
        last_live: u64,
        last_ahead: u64,
        last_audio: u64,
    }

    impl SplitLoadReader {
        pub fn take(&mut self, stats: &Stats) -> SplitLoad {
            let live = stats.live_ns.load(Ordering::Relaxed);
            let ahead = stats.ahead_ns.load(Ordering::Relaxed);
            let audio = stats.audio_ns.load(Ordering::Relaxed);
            let mut out = SplitLoad::default();
            if audio > self.last_audio && live >= self.last_live && ahead >= self.last_ahead {
                let span = (audio - self.last_audio) as f64;
                out = SplitLoad {
                    live: (live - self.last_live) as f64 / span,
                    ahead: (ahead - self.last_ahead) as f64 / span,
                    valid: true,
                };
            }
            self.last_live = live;
            self.last_ahead = ahead;
            self.last_audio = audio;
            out
        }
    }

    // RenderAhead's probe constants.
    pub const PROBE_OVERRUN_GAIN: f64 = 0.8;
    pub const PROBE_CPU_GAIN: f64 = 0.9;
    pub const PROBE_CPU_MARGIN: f64 = 1.02;
    pub const PROBE_MUCH_FEWER: f64 = 0.25;
    pub const PROBE_CPU_MARGIN_MUCH_FEWER: f64 = 1.05;
    pub const FAVOUR_FEWER_OVERRUNS: bool = true;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ProbeVerdict {
        pub keep: bool,
        pub for_overruns: bool,
    }

    /// The probe's verdict: from the rack's CPU share (of a core) and the overruns per second measured with
    /// render-ahead off and on.
    pub fn probe_verdict(cpu_share_off: f64, cpu_share_on: f64, over_rate_off: f64, over_rate_on: f64) -> ProbeVerdict {
        let fewer_overruns = over_rate_on <= over_rate_off * PROBE_OVERRUN_GAIN && over_rate_off > 0.0;
        let much_fewer = over_rate_on <= over_rate_off * PROBE_MUCH_FEWER && over_rate_off > 0.0;
        let less_cpu = cpu_share_on <= cpu_share_off * PROBE_CPU_GAIN;
        let cpu_win = less_cpu && over_rate_on <= over_rate_off;
        let for_overruns = FAVOUR_FEWER_OVERRUNS
            && ((fewer_overruns && cpu_share_on <= cpu_share_off * PROBE_CPU_MARGIN)
                || (much_fewer && cpu_share_on <= cpu_share_off * PROBE_CPU_MARGIN_MUCH_FEWER));
        let keep = cpu_win || for_overruns;
        ProbeVerdict { keep, for_overruns: keep && !cpu_win }
    }

    // --- the callback's block and the partition (RenderAhead.h `Block`, `partitionOf`) ---------------------------

    use crate::rack_render::{MixerGraph, Split, SplitKind, MAX_MIXER_TRACKS as RACK_TRACKS, MAX_RENDER_CHANNELS};
    use lynx_core::song::{
        AutomationTarget, AutomationTargetKind, InstrumentKind, Song,
    };

    /// What the callback renders now (`renderahead::Block`, ChannelRackProcessor::processBlock).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Block {
        pub playing: bool,
        pub start_tick: f64,
        pub samples: i32,
        pub tps: f64,
        pub tempo_override: f64, // an external MIDI clock's tempo (> 0: no render-ahead)
        pub play_truncated: bool,
        pub reset_plugins: bool,
        pub user_jumps: u32,
        pub metronome_track: i32, // the metronome's insert (live)
        pub side_track: i32,      // the side-chain bus's insert (live)
        pub capture_track: i32,   // an insert the audio editor records (live)
        pub metering: bool,       // false: an export through the graph (no render-ahead)
    }

    impl Block {
        pub fn new() -> Self {
            Self { play_truncated: true, metering: true, metronome_track: 0, side_track: -1, capture_track: -1, ..Default::default() }
        }
    }

    /// `RenderAhead::Partition`: the live/ahead splits and the ahead units of one state.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Partition {
        pub live_split: Split,
        pub ahead_split: Split,
        pub ahead_channel: Vec<u8>,
        pub ahead_track: Vec<u8>,
        pub ahead_track_list: Vec<i16>,
        pub ahead_automations: Vec<i32>,
    }

    impl Partition {
        pub fn ahead_channel_count(&self) -> i32 {
            self.ahead_channel.iter().filter(|&&v| v != 0).count() as i32
        }
        pub fn ahead_track_count(&self) -> i32 {
            self.ahead_track_list.len() as i32
        }
        /// `Partition::sameUnits`.
        pub fn same_units(&self, o: &Partition) -> bool {
            self.ahead_channel == o.ahead_channel
                && self.ahead_track == o.ahead_track
                && self.live_split.slots == o.live_split.slots
                && self.live_split.slot_kind[..self.live_split.slots.max(0) as usize]
                    == o.live_split.slot_kind[..o.live_split.slots.max(0) as usize]
                && self.live_split.slot_unit[..self.live_split.slots.max(0) as usize]
                    == o.live_split.slot_unit[..o.live_split.slots.max(0) as usize]
        }
    }

    fn target_units(t: &AutomationTarget, c_max: i32, t_max: i32, track: impl Fn(i32) -> i32, out: &mut [i32; 2]) -> i32 {
        match t.kind {
            AutomationTargetKind::ChannelVolume
            | AutomationTargetKind::ChannelPan
            | AutomationTargetKind::ChannelParam
            | AutomationTargetKind::ChannelAdjust => {
                if t.index >= 0 && t.index < c_max {
                    out[0] = t.index;
                    1
                } else {
                    0
                }
            }
            AutomationTargetKind::MixerVolume
            | AutomationTargetKind::MixerPan
            | AutomationTargetKind::EffectParam
            | AutomationTargetKind::EffectMix => {
                if t.index >= 0 && t.index < t_max {
                    out[0] = track(t.index);
                    1
                } else {
                    0
                }
            }
            AutomationTargetKind::MixerSend => {
                let mut n = 0;
                if t.index >= 0 && t.index < t_max {
                    out[n] = track(t.index);
                    n += 1;
                }
                if t.slot >= 0 && t.slot < t_max {
                    out[n] = track(t.slot);
                    n += 1;
                }
                n as i32
            }
            _ => 0,
        }
    }

    /// `RenderAhead::partitionOf` / `computePartition` over a `Song` and its `MixerGraph`: which channels and
    /// inserts stay live (rendered now) and which render ahead. `editor_live_track(t)` marks inserts an open
    /// editor keeps in time with its pictures. None = nothing worth rendering ahead (or a live tempo controller).
    pub fn partition_of(
        song: &Song,
        graph: &MixerGraph,
        block: &Block,
        live_channels: &[i32],
        live_tracks: &[i32],
        editor_live_track: impl Fn(i32) -> bool,
    ) -> Option<Partition> {
        // a controller driving the tempo: the positions depend on a unit's output, nothing can be foreseen
        if song.automations.iter().any(|a| a.is_live() && a.target.kind == AutomationTargetKind::Tempo) {
            return None;
        }
        let c_max = song.channels.size().min(MAX_RENDER_CHANNELS).max(0) as i32;
        let t_max = (song.mixer.size() as i32).clamp(1, RACK_TRACKS as i32);
        let n_nodes = (c_max + t_max) as usize;
        let track = |t: i32| c_max + t;
        let ok_channel = |c: i32| c >= 0 && c < c_max;
        let ok_track = |t: i32| t >= 0 && t < t_max;
        let mut parent: Vec<usize> = (0..n_nodes).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let mut live = vec![false; n_nodes];
        // --- live seeds
        live[track(0) as usize] = true; // the Master: its effects, its captures, the device
        for t in 1..t_max {
            if song.mixer[t as usize].input_channel >= 0 {
                live[track(t) as usize] = true;
            }
            if editor_live_track(t) {
                live[track(t) as usize] = true;
            }
        }
        for t in [block.metronome_track, block.side_track, block.capture_track] {
            if ok_track(t) {
                live[track(t) as usize] = true;
            }
        }
        for &c in &graph.audio_thread_channels {
            if ok_channel(c) {
                live[c as usize] = true;
            }
        }
        for layer in &graph.audio_thread_layers {
            for &t in layer {
                if ok_track(t) {
                    live[track(t) as usize] = true;
                }
            }
        }
        for &c in live_channels.iter().take(64) {
            if ok_channel(c) {
                live[c as usize] = true;
            }
        }
        for &t in live_tracks.iter().take(32) {
            if ok_track(t) {
                live[track(t) as usize] = true;
            }
        }
        // --- units tied together: a Layer and its children; a live automation's source and what it drives
        let mut unite = |parent: &mut Vec<usize>, a: i32, b: i32| {
            if a < 0 || b < 0 {
                return;
            }
            let (ra, rb) = (find(parent, a as usize), find(parent, b as usize));
            if ra != rb {
                parent[ra] = rb;
            }
        };
        for (ci, ch) in song.channels.iter().enumerate() {
            if ch.instrument == InstrumentKind::Layer {
                for &child in &ch.layer.children {
                    if ok_channel(child) {
                        unite(&mut parent, ci as i32, child);
                    }
                }
            }
            // (a Patcher generator's rack children: the C++ rackOf() channel list has no counterpart in the
            // Rust model yet — RackDoc holds chains, not channels — so that union is left with the patcher port)
        }
        // cut groups: a channel and the channels each channel cuts when it plays stay on one side
        // (`state.cutTargets`, RackRenderer.cpp build)
        for (ci, targets) in crate::rack_render::cut_targets(song).iter().enumerate() {
            for &d in targets {
                if ok_channel(d) {
                    unite(&mut parent, ci as i32, d);
                }
            }
        }
        // a plugin MIDI Out's targets (`state.midiOutTargets`): the source plugin and the plugins whose
        // input port is its output port. The Patcher-port routes of buildMidiRoutes have no counterpart in
        // the Rust model yet (no patcher MIDI-port helpers in lynx-core), so those unions wait with it.
        for (ci, ch) in song.channels.iter().enumerate() {
            if ch.instrument != InstrumentKind::Plugin || ch.plugin.midi_out_port < 0 {
                continue;
            }
            for (ti, target) in song.channels.iter().enumerate() {
                if ti != ci
                    && target.instrument == InstrumentKind::Plugin
                    && target.plugin.midi_in_port == ch.plugin.midi_out_port
                    && ok_channel(ti as i32)
                {
                    unite(&mut parent, ci as i32, ti as i32);
                }
            }
        }
        let live_autos: Vec<i32> = song
            .automations
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_live())
            .map(|(i, _)| i as i32)
            .collect();
        for &a in &live_autos {
            let automation = &song.automations[a as usize];
            let src = &automation.source;
            let source = if src.channel >= 0 {
                if ok_channel(src.channel) { src.channel } else { -1 }
            } else if ok_track(src.track) {
                track(src.track)
            } else {
                -1
            };
            if source < 0 {
                continue;
            }
            let mut units = [0i32; 2];
            for k in 0..target_units(&automation.target, c_max, t_max, track, &mut units) {
                unite(&mut parent, source, units[k as usize]);
            }
        }
        // a modulator's host and what it drives stay on one side
        for modu in &song.modulators {
            let host = &modu.host;
            let mut source = -1;
            match host.kind {
                AutomationTargetKind::ChannelVolume
                | AutomationTargetKind::ChannelPan
                | AutomationTargetKind::ChannelParam
                | AutomationTargetKind::ChannelAdjust => {
                    if ok_channel(host.index) {
                        source = host.index;
                    }
                }
                _ => {
                    if ok_track(host.index) {
                        source = track(host.index);
                    }
                }
            }
            if source < 0 {
                continue;
            }
            for route in &modu.routes {
                let mut units = [0i32; 2];
                for k in 0..target_units(&route.target, c_max, t_max, track, &mut units) {
                    unite(&mut parent, source, units[k as usize]);
                }
            }
        }
        // --- the closure: a group with a live member is live; whatever a live unit feeds is live
        let mut group_live = vec![false; n_nodes];
        loop {
            let mut changed = false;
            for i in 0..n_nodes {
                if live[i] {
                    let r = find(&mut parent, i);
                    group_live[r] = true;
                }
            }
            for i in 0..n_nodes {
                if !live[i] && group_live[find(&mut parent, i)] {
                    live[i] = true;
                    changed = true;
                }
            }
            for t in 1..t_max {
                if live[track(t) as usize] {
                    continue;
                }
                let mut feeds = false;
                for c in 0..c_max {
                    if song.channels[c as usize].mixer_track.clamp(0, t_max - 1) == t && live[c as usize] {
                        feeds = true;
                    }
                }
                if (t as usize) < graph.mixer_inputs.len() {
                    for input in &graph.mixer_inputs[t as usize] {
                        if ok_track(input.source) && live[track(input.source) as usize] {
                            feeds = true;
                        }
                    }
                }
                let effects = &song.mixer[t as usize].effects;
                let connections = graph.slot_connections.get(t as usize);
                for (i, fx) in effects.iter().enumerate() {
                    let side_main = connections.and_then(|c| c.get(i)).map_or(-1, |c| c.main_source);
                    let side_side = connections.and_then(|c| c.get(i)).map_or(-1, |c| c.side_source);
                    for source in [fx.sidechain, fx.sidechain2, side_main, side_side] {
                        if ok_track(source) && source != t && live[track(source) as usize] {
                            feeds = true;
                        }
                    }
                }
                if feeds {
                    live[track(t) as usize] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // --- the two views and the boundary
        let mut p = Partition {
            live_split: Split::new(),
            ahead_split: Split::new(),
            ahead_channel: vec![0; MAX_RENDER_CHANNELS.min(song.channels.size()).max(0)],
            ahead_track: vec![0; RACK_TRACKS.min((song.mixer.size()).max(1))],
            ahead_track_list: Vec::new(),
            ahead_automations: Vec::new(),
        };
        let mut ahead_channel_count = 0i32;
        for c in 0..MAX_RENDER_CHANNELS as i32 {
            let ahead = ok_channel(c) && !live[c as usize];
            if (c as usize) < p.ahead_channel.len() {
                p.ahead_channel[c as usize] = ahead as u8;
            }
            p.live_split.foreign_channel[c as usize] = ahead as u8;
            p.ahead_split.foreign_channel[c as usize] = (!ahead) as u8;
            if ahead {
                ahead_channel_count += 1;
            }
        }
        // the Master is never ahead (it is a live seed): foreign = the inverse, as computed above
        for t in 0..RACK_TRACKS as i32 {
            let ahead = ok_track(t) && !live[track(t) as usize];
            if (t as usize) < p.ahead_track.len() {
                p.ahead_track[t as usize] = ahead as u8;
            }
            p.live_split.foreign_track[t as usize] = ahead as u8;
            p.ahead_split.foreign_track[t as usize] = (!ahead) as u8;
            if ahead {
                p.ahead_track_list.push(t as i16);
            }
        }
        // (nothing worth it: no channel and no insert with effects to render ahead)
        let mut ahead_work = ahead_channel_count > 0;
        if !ahead_work {
            for &t in &p.ahead_track_list {
                if !song.mixer[t as usize].effects.is_empty() {
                    ahead_work = true;
                    break;
                }
            }
        }
        if !ahead_work {
            return None;
        }
        let mut overflow = false;
        for t in 0..t_max {
            if !live[track(t) as usize] {
                continue;
            }
            for c in 0..c_max {
                if song.channels[c as usize].mixer_track.clamp(0, t_max - 1) == t && !live[c as usize] {
                    overflow |= !p.live_split.add_slot(SplitKind::Channel, c);
                }
            }
            if (t as usize) < graph.mixer_inputs.len() {
                for input in graph.mixer_inputs[t as usize].clone() {
                    if ok_track(input.source) && !live[track(input.source) as usize] {
                        if input.tap >= 0 {
                            overflow |= !p.live_split.add_slot(SplitKind::Tap, input.tap);
                        } else {
                            overflow |= !p.live_split.add_slot(SplitKind::Track, input.source);
                        }
                    }
                }
            }
            let effects = &song.mixer[t as usize].effects;
            let connections = graph.slot_connections.get(t as usize);
            for (i, fx) in effects.iter().enumerate() {
                let side_main = connections.and_then(|c| c.get(i)).map_or(-1, |c| c.main_source);
                let side_side = connections.and_then(|c| c.get(i)).map_or(-1, |c| c.side_source);
                for source in [fx.sidechain, fx.sidechain2, side_main, side_side] {
                    if ok_track(source) && source != t && !live[track(source) as usize] {
                        overflow |= !p.live_split.add_slot(SplitKind::Track, source);
                    }
                }
            }
        }
        if overflow {
            return None;
        }
        p.ahead_split.channel_slot = p.live_split.channel_slot.clone();
        p.ahead_split.track_slot = p.live_split.track_slot.clone();
        p.ahead_split.tap_slot = p.live_split.tap_slot.clone();
        p.ahead_split.slot_kind = p.live_split.slot_kind.clone();
        p.ahead_split.slot_unit = p.live_split.slot_unit.clone();
        p.ahead_split.slots = p.live_split.slots;
        p.ahead_split.exports = true;
        p.live_split.exports = false;
        for &a in &live_autos {
            let src = &song.automations[a as usize].source;
            let ahead_source = if src.channel >= 0 {
                ok_channel(src.channel) && !live[src.channel as usize]
            } else {
                ok_track(src.track) && !live[track(src.track) as usize]
            };
            if ahead_source {
                p.ahead_automations.push(a);
            }
        }
        Some(p)
    }
}

// --- the RenderAhead class (RenderAhead.cpp): the ring, engage/disengage, halt/resume -----------------------------

use crate::rack_render::{Split, SplitBlock};

/// The probe / engagement-rule constants (`RenderAhead.h`).
pub const ENGAGE_LOAD: f64 = 0.20;
pub const ENGAGE_SPIKE: f64 = 0.60;
pub const IDLE_LOAD: f64 = 0.08;
pub const IDLE_SECONDS: f64 = 10.0;
pub const PROBE_SECONDS: f64 = 3.0;
pub const PROBE_WARMUP: f64 = 0.25;
pub const DECIDED_SECONDS: f64 = 60.0;
pub const PROBE_TRIGGER_OVERRUNS: f64 = 1.0;
pub const PROBE_TRIGGER_LOAD: f64 = 0.5;
pub const PROBE_MAX_WORK: f64 = 0.7;
pub const PROBE_ROUNDS: i32 = 2;
pub const BACKOFF_HEAVY_SECONDS: f64 = 1.0;
pub const BACKOFF_WAIT_SHARE: f64 = 0.05;
pub const BACKOFF_WINDOW_SECONDS: f64 = 2.0;
pub const BACKOFF_SECONDS: f64 = 0.0;
pub const SERIAL_LIMIT: f64 = 0.7;

/// `RenderAhead::Probe`: where the engagement probe stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProbeState {
    #[default]
    None,
    Off,
    On,
    DecidedOn,
    DecidedOff,
}

/// Ring capacity (`RenderAhead.cpp` maxEntries).
pub const MAX_ENTRIES: usize = 64;
/// Samples per boundary slot and side for all the ring's entries (`poolSamples`).
pub const POOL_SAMPLES: usize = 4096;
/// How often the open editors' live meters are looked at, in samples (`editorPollSamples`).
pub const EDITOR_POLL_SAMPLES: i32 = 2048;
/// The tweak hold while edits keep coming, in ms (`tweakHoldMs`).
pub const TWEAK_HOLD_MS: i32 = 250;

/// Where a live note is played (`RenderAhead::routeLiveEvents`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveRoute {
    /// The live renderer's own queue.
    Local,
    /// A channel of the part rendered ahead, already promoted to the live part.
    ForwardKnown,
    /// A channel of the part rendered ahead, joining the live part now.
    ForwardNewPromotion,
    /// Channel < 0 (panic, Stop sound): both parts.
    Both,
}

/// The thread's worker choice for one job (`threadLoop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadJobDecision {
    pub use_workers: bool,
    pub park_after: bool,
}

/// One rendered-ahead block in the ring (`RenderAhead::Entry`): its boundary block, where it starts, and (in this
/// port) the master audio it rendered, which the callback plays back.
#[derive(Clone, Debug)]
pub struct Entry {
    pub block: SplitBlock,
    pub start: f64,
    pub samples: i32,
    pub playing: bool,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub ready: bool,
}

impl Entry {
    fn new(stride: i32) -> Self {
        Self { block: SplitBlock::new(stride), start: 0.0, samples: 0, playing: false, left: Vec::new(), right: Vec::new(), ready: false }
    }
}

/// The render-ahead ring: the callback plays blocks from the ring (`process_block`); the ahead side fills it
/// (`produce`). The thread itself is the engine's choice — this class is the synchronised ring and its counters.
pub struct RenderAhead {
    pub stats: renderahead::Stats,
    entries: Vec<Entry>,
    read_index: usize,
    write_index: usize,
    entry_count: usize,
    target_fill: i32,
    stride: i32,
    window_samples: i32,
    always_engage: bool,
    halted: AtomicBool,
    engaged: AtomicBool,
    current: Option<renderahead::Partition>,
    pinned: AtomicU32,
    // the probe / load / back-off state (RenderAhead.h, RenderAhead.cpp `account` / `noteLoad`)
    sample_rate: f64,
    probe: ProbeState,
    probe_left: f64,
    decided_left: f64,
    warmup_left: f64,
    probe_round: i32,
    cpu_off: f64,
    cpu_on: f64,
    seconds_off: f64,
    seconds_on: f64,
    over_off: i32,
    over_on: i32,
    decided_state: u64,
    off_hold: f64,
    work_share: f64,
    recent_overruns: f64,
    load_average: f64,
    spiked: bool,
    idle_for: f64,
    ahead_cpu_ns: AtomicU64,
    last_workers_cpu: u64,
    last_ahead_cpu: u64,
    drain: AtomicBool,
    heavy_for: f64,
    window_seconds: f64,
    window_blocks: i32,
    window_waits: i32,
    backoff_left: f64,
    backoff_state: u64,
    backoff_pending: bool,
    // the scheduling decisions (`RenderAhead::prepare` / `producing` / threadLoop's job choice, `processBlock`'s
    // want / steady / tweak hold / editor poll / promotion routing): the thread itself stays the engine's choice
    running: AtomicBool,
    model_stop: AtomicBool,
    tweak_hold_samples: AtomicI32,
    max_block: i32,
    next_position: f64,
    next_done: i32,
    serial_load: f64,
    serial_load_seen: AtomicU32,
    jobs_since_serial: i32,
    owner: AtomicI32,
    thread_model: Option<renderahead::TransportModel>,
    last_model: Option<renderahead::TransportModel>,
    job_block: renderahead::Block,
    job_recording: bool,
    job_linear: bool,
    job_pattern_origin: f64,
    last_tweaks: u32,
    last_block_size: i32,
    stable_samples: i32,
    editor_poll: i32,
    engage_blocked: bool,
    blocked_serial: u64,
    blocked_targets: u32,
    blocked_live_seed: i32,
    sticky_on: bool,
    promoted_channels: [i32; 64],
    promoted_count: i32,
    promotion_pending: bool,
    partition_targets: u32,
}

impl Default for RenderAhead {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RenderAhead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderAhead")
            .field("engaged", &self.engaged.load(Ordering::Relaxed))
            .field("entry_count", &self.entry_count)
            .field("target_fill", &self.target_fill)
            .field("stride", &self.stride)
            .finish()
    }
}

impl RenderAhead {
    pub fn new() -> Self {
        Self {
            stats: renderahead::Stats::default(),
            entries: (0..MAX_ENTRIES).map(|_| Entry::new(0)).collect(),
            read_index: 0,
            write_index: 0,
            entry_count: 0,
            target_fill: 0,
            stride: 0,
            window_samples: 1024,
            always_engage: false,
            halted: AtomicBool::new(false),
            engaged: AtomicBool::new(false),
            current: None,
            pinned: AtomicU32::new(0),
            sample_rate: 44100.0,
            probe: ProbeState::None,
            probe_left: 0.0,
            decided_left: 0.0,
            warmup_left: 0.0,
            probe_round: 0,
            cpu_off: 0.0,
            cpu_on: 0.0,
            seconds_off: 0.0,
            seconds_on: 0.0,
            over_off: 0,
            over_on: 0,
            decided_state: 0,
            off_hold: DECIDED_SECONDS,
            work_share: 0.0,
            recent_overruns: 0.0,
            load_average: 0.0,
            spiked: false,
            idle_for: 0.0,
            ahead_cpu_ns: AtomicU64::new(0),
            last_workers_cpu: 0,
            last_ahead_cpu: 0,
            drain: AtomicBool::new(false),
            heavy_for: 0.0,
            window_seconds: 0.0,
            window_blocks: 0,
            window_waits: 0,
            backoff_left: 0.0,
            backoff_state: 0,
            backoff_pending: false,
            running: AtomicBool::new(false),
            model_stop: AtomicBool::new(true),
            tweak_hold_samples: AtomicI32::new(0),
            max_block: 0,
            next_position: 0.0,
            next_done: 0,
            serial_load: 0.0,
            serial_load_seen: AtomicU32::new(0),
            jobs_since_serial: 0,
            owner: AtomicI32::new(0),
            thread_model: None,
            last_model: None,
            job_block: renderahead::Block::new(),
            job_recording: false,
            job_linear: false,
            job_pattern_origin: -1.0,
            last_tweaks: 0,
            last_block_size: 0,
            stable_samples: 0,
            editor_poll: 0,
            engage_blocked: false,
            blocked_serial: 0,
            blocked_targets: u32::MAX,
            blocked_live_seed: 0,
            sticky_on: false,
            promoted_channels: [0; 64],
            promoted_count: 0,
            promotion_pending: false,
            partition_targets: u32::MAX,
        }
    }

    /// The window in samples (default about 23 ms; tests use other values).
    pub fn set_window_samples(&mut self, samples: i32) {
        self.window_samples = samples;
    }
    pub fn set_always_engage(&mut self, always: bool) {
        self.always_engage = always;
    }
    pub fn always_engage(&self) -> bool {
        self.always_engage
    }

    /// The tempo the next sub-block moves with while render-ahead runs (> 0; set by the engine at engage time).
    pub fn pinned_bpm(&self) -> f64 {
        f32::from_bits(self.pinned.load(Ordering::Relaxed)) as f64
    }
    pub fn set_pinned_bpm(&self, bpm: f64) {
        self.pinned.store((bpm as f32).to_bits(), Ordering::Relaxed);
    }

    /// The workers are the ahead side's while engaged (`ownsWorkers`).
    pub fn owns_workers(&self) -> bool {
        self.engaged.load(Ordering::Relaxed)
    }
    pub fn engaged(&self) -> bool {
        self.engaged.load(Ordering::Relaxed)
    }
    pub fn current_partition(&self) -> Option<&renderahead::Partition> {
        self.current.as_ref()
    }
    pub fn entries_ready(&self) -> usize {
        self.entries[..self.entry_count].iter().filter(|e| e.ready).count()
    }
    pub fn target_fill(&self) -> i32 {
        self.target_fill
    }
    pub fn stride(&self) -> i32 {
        self.stride
    }

    /// `RenderAhead::engage`'s ring arithmetic: false = the stride cannot ring (too few entries, or over the max block).
    pub fn engage(&mut self, partition: renderahead::Partition, stride: i32, max_block: i32) -> bool {
        let rings = MAX_ENTRIES.min(POOL_SAMPLES / (stride.max(1) as usize));
        if rings < 2 || stride > max_block {
            return false;
        }
        self.stride = stride;
        self.entry_count = rings;
        self.target_fill = ((self.window_samples + stride - 1) / stride).clamp(1, rings as i32 - 1);
        for e in self.entries.iter_mut().take(rings) {
            *e = Entry::new(stride);
        }
        self.read_index = 0;
        self.write_index = 0;
        self.stats.ahead_channels.store(partition.ahead_channel_count(), Ordering::Relaxed);
        self.stats.ahead_tracks.store(partition.ahead_track_count(), Ordering::Relaxed);
        self.stats.boundary.store(partition.live_split.slots, Ordering::Relaxed);
        self.stats.window.store(self.target_fill * stride, Ordering::Relaxed);
        self.stats.engagements.fetch_add(1, Ordering::Relaxed);
        self.stats.engaged.store(true, Ordering::Relaxed);
        // (the back-off rules start counting afresh; the thread is idle)
        self.serial_load = 0.0;
        self.serial_load_seen.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.jobs_since_serial = 0;
        self.model_stop.store(true, Ordering::Release);
        self.running.store(false, Ordering::Relaxed);
        self.heavy_for = 0.0;
        self.window_seconds = 0.0;
        self.window_blocks = 0;
        self.window_waits = 0;
        self.drain.store(false, Ordering::Relaxed);
        self.current = Some(partition);
        self.engaged.store(true, Ordering::Release);
        true
    }

    /// `RenderAhead::disengage`: drops the ring; `dropped` blocks that were ready count as flushes.
    pub fn disengage(&mut self, dropped: bool) {
        if !self.engaged.load(Ordering::Relaxed) {
            return;
        }
        if dropped && self.entries_ready() > 0 {
            self.stats.flushes.fetch_add(1, Ordering::Relaxed);
        }
        self.running.store(false, Ordering::SeqCst);
        self.engaged.store(false, Ordering::Release);
        self.stats.engaged.store(false, Ordering::Relaxed);
        self.drain.store(false, Ordering::Relaxed);
        for e in self.entries.iter_mut() {
            e.ready = false;
        }
        self.read_index = 0;
        self.write_index = 0;
    }

    /// The render-ahead side renders one block into the ring (nothing when halted, disengaged or the ring is full).
    /// `render` fills `left`/`right` (the master audio) and returns the block's boundary.
    pub fn produce(
        &mut self,
        start_tick: f64,
        samples: i32,
        playing: bool,
        render: &mut dyn FnMut(&mut [f32], &mut [f32]) -> SplitBlock,
    ) -> bool {
        if self.halted.load(Ordering::Relaxed) || !self.engaged.load(Ordering::Relaxed) || self.entry_count == 0 {
            return false;
        }
        let at = self.write_index % self.entry_count;
        if self.entries[at].ready {
            return false; // the ring is full
        }
        let n = samples.max(0) as usize;
        let (mut left, mut right) = (vec![0.0f32; n], vec![0.0f32; n]);
        let boundary = render(&mut left, &mut right);
        let e = &mut self.entries[at];
        e.block = boundary;
        e.start = start_tick;
        e.samples = samples;
        e.playing = playing;
        e.left = left;
        e.right = right;
        e.ready = true;
        self.write_index += 1;
        true
    }

    /// One callback sub-block (`processBlock`'s engaged path): from the ring when a block waits there, else
    /// rendered here (`render_inline`), counted in the Stats either way.
    pub fn process_block(
        &mut self,
        samples: i32,
        left: &mut [f32],
        right: &mut [f32],
        render_inline: &mut dyn FnMut(&mut [f32], &mut [f32]),
    ) {
        let n = samples.max(0) as usize;
        self.stats.blocks.fetch_add(1, Ordering::Relaxed);
        if self.engaged.load(Ordering::Relaxed) && self.entry_count > 0 {
            let at = self.read_index % self.entry_count;
            if self.entries[at].ready {
                let entry = self.entries[at].clone();
                if entry.samples != samples {
                    self.stats.split_mismatches.fetch_add(1, Ordering::Relaxed);
                }
                let avail = n.min(entry.left.len());
                left[..avail].copy_from_slice(&entry.left[..avail]);
                right[..avail].copy_from_slice(&entry.right[..avail]);
                self.entries[at].ready = false;
                self.read_index += 1;
                self.stats.from_ring.fetch_add(1, Ordering::Relaxed);
                return;
            }
            self.stats.waited.fetch_add(1, Ordering::Relaxed); // the thread is rendering it: wait for it (here: render it)
        }
        render_inline(&mut left[..n], &mut right[..n]);
        self.stats.inline.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
    }
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
    pub fn probe_state(&self) -> ProbeState {
        self.probe
    }
    pub fn load_average(&self) -> f64 {
        self.load_average
    }
    pub fn spiked(&self) -> bool {
        self.spiked
    }
    pub fn idle_for(&self) -> f64 {
        self.idle_for
    }
    pub fn drain_requested(&self) -> bool {
        self.drain.load(Ordering::Acquire)
    }
    pub fn backoff_left(&self) -> f64 {
        self.backoff_left
    }
    /// The ahead thread's accumulated CPU (`aheadCpuNs`): the engine's thread adds per block it renders.
    pub fn add_ahead_cpu_ns(&self, ns: u64) {
        self.ahead_cpu_ns.fetch_add(ns, Ordering::Relaxed);
    }
    pub fn ahead_cpu_ns(&self) -> u64 {
        self.ahead_cpu_ns.load(Ordering::Relaxed)
    }

    /// `RenderAhead::renderAheadAllowed`.
    pub fn render_ahead_allowed(&self) -> bool {
        self.always_engage || matches!(self.probe, ProbeState::On | ProbeState::DecidedOn)
    }

    /// `RenderAhead::noteLoad`: the load average over about half a second, the spike latch, and the idle time.
    pub fn note_load(&mut self, ns: f64, samples: i32, playing: bool) {
        if samples <= 0 || self.sample_rate <= 0.0 {
            return;
        }
        let seconds = samples as f64 / self.sample_rate;
        let load = ns * 1.0e-9 / seconds;
        let a = (seconds / 0.5).min(1.0);
        self.load_average += a * (load - self.load_average);
        // one heavy block arms it until the average has had a second to settle (decays with it)
        self.spiked = playing && (load >= ENGAGE_SPIKE || (self.spiked && self.load_average >= ENGAGE_LOAD * 0.5));
        self.idle_for = if self.engaged.load(Ordering::Relaxed) && self.load_average < IDLE_LOAD {
            self.idle_for + seconds
        } else {
            0.0
        };
    }

    /// The idle hand-back (`processBlock`): a long quiet stretch while engaged asks for a drain. True: newly asked.
    pub fn check_idle(&mut self) -> bool {
        if !self.always_engage && self.idle_for >= IDLE_SECONDS && !self.drain.load(Ordering::Relaxed) {
            self.idle_for = 0.0;
            self.sticky_on = false;
            self.engage_blocked = false;
            self.drain.store(true, Ordering::Release); // (disengaged cleanly at the next sync)
            return true;
        }
        false
    }

    // --- the scheduling decisions (RenderAhead.cpp `prepare` / `producing` / threadLoop job choice / `processBlock`'s
    //     want, steady block size, tweak hold, editor poll and live-note routing) -----------------------------

    /// `RenderAhead::prepare`: (re)size for a device rate/block (no callback runs the rack now). A window the caller
    /// never set becomes about 23 ms (`lround (0.0232 * rate)`); an engaged ring is dropped first.
    pub fn prepare(&mut self, rate: f64, max_block_size: i32) {
        self.running.store(false, Ordering::SeqCst);
        if self.engaged.load(Ordering::Relaxed) {
            let dropped = self.ring_fill() != 0;
            self.disengage(dropped);
        }
        self.sample_rate = rate;
        self.max_block = max_block_size.max(64);
        self.halted.store(false, Ordering::SeqCst);
        if self.window_samples <= 0 {
            self.window_samples = (0.0232 * rate).round() as i32;
        }
        self.entry_count = 0;
        self.read_index = 0;
        self.write_index = 0;
    }
    pub fn max_block(&self) -> i32 {
        self.max_block
    }
    pub fn window_samples(&self) -> i32 {
        self.window_samples
    }
    pub fn entry_count(&self) -> usize {
        self.entry_count
    }
    /// Blocks written but not yet played (`writeIndex - readIndex`).
    pub fn ring_fill(&self) -> i32 {
        self.write_index.saturating_sub(self.read_index) as i32
    }
    pub fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Release);
    }
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
    pub fn set_drain(&self, drain: bool) {
        self.drain.store(drain, Ordering::Release);
    }
    pub fn model_stop(&self) -> bool {
        self.model_stop.load(Ordering::Acquire)
    }

    /// The tweak hold's length in samples: 250 ms at the sample rate, truncated as the C++ cast.
    pub fn tweak_hold_length(&self) -> i32 {
        (self.sample_rate * TWEAK_HOLD_MS as f64 / 1000.0) as i32
    }
    pub fn tweak_hold_samples(&self) -> i32 {
        self.tweak_hold_samples.load(Ordering::Relaxed)
    }
    /// A tweak (or a new snapshot): the window holds at one block for the hold.
    pub fn hold_tweak_window(&self) {
        self.tweak_hold_samples.store(self.tweak_hold_length(), Ordering::Relaxed);
    }
    /// `processBlock`'s tweak hold per block: a changed tweak count re-arms it (that block does not count down),
    /// otherwise it counts down by the block's samples.
    pub fn tweak_tick(&mut self, tweak_count: u32, samples: i32) {
        if tweak_count != self.last_tweaks {
            self.last_tweaks = tweak_count;
            self.hold_tweak_window();
        } else {
            let hold = self.tweak_hold_samples.load(Ordering::Relaxed);
            if hold > 0 {
                self.tweak_hold_samples.store((hold - samples).max(0), Ordering::Relaxed);
            }
        }
    }
    /// The fill the thread works to: one block while the tweak hold runs, else the window's.
    pub fn effective_target_fill(&self) -> i32 {
        if self.tweak_hold_samples.load(Ordering::Relaxed) > 0 { 1 } else { self.target_fill }
    }

    /// `RenderAhead::producing`: the thread may render into the ring.
    pub fn producing(&self) -> bool {
        if !self.running.load(Ordering::Acquire)
            || self.drain.load(Ordering::Acquire)
            || self.model_stop.load(Ordering::Acquire)
            || self.halted.load(Ordering::Acquire)
        {
            return false;
        }
        let fill = self.ring_fill();
        fill < self.effective_target_fill() && fill < self.entry_count as i32 - 1
    }

    /// The callback's tail (`processBlock`'s end): the thread runs again unless draining, and it is woken when the
    /// callback claimed the renderer or the fill fell to half the (effective) target. True: wake it.
    pub fn callback_tail(&self, claimed: bool) -> bool {
        if !self.drain.load(Ordering::Relaxed) {
            self.running.store(true, Ordering::Release);
        }
        claimed || self.ring_fill() <= self.effective_target_fill() / 2
    }

    /// The block-size stability (`processBlock`'s head): a changed device block resets the count.
    pub fn note_block_size(&mut self, device_block: i32, samples: i32) {
        if device_block != self.last_block_size {
            self.last_block_size = device_block;
            self.stable_samples = 0;
        } else {
            self.stable_samples = (self.stable_samples + samples).min(1 << 30);
        }
    }
    pub fn stable_samples(&self) -> i32 {
        self.stable_samples
    }
    /// Render-ahead waits for a steady block size (or starts freely before the first engagement).
    pub fn steady(&self) -> bool {
        self.stable_samples >= (self.sample_rate * 0.5) as i32
            || self.stats.engagements.load(Ordering::Relaxed) == 0
    }

    /// `processBlock`'s `want`: every condition for having render-ahead at all this block.
    pub fn want(&self, option_on: bool, model: Option<&renderahead::TransportModel>, block: &renderahead::Block, audio_pool_empty: bool) -> bool {
        option_on
            && model.is_some_and(|m| m.predictable && block.playing && m.device_block > 0 && m.device_block <= self.max_block)
            && block.metering
            && block.tempo_override <= 0.0
            && block.samples > 0
            && !audio_pool_empty
    }
    /// `processBlock`'s `hardStop`: drop what was rendered ahead and render everything live.
    pub fn hard_stop(&self, model: Option<&renderahead::TransportModel>, block: &renderahead::Block, audio_pool_empty: bool) -> bool {
        !block.playing
            || model.is_none_or(|m| !m.predictable || m.device_block != self.stride)
            || !block.metering
            || block.tempo_override > 0.0
            || block.samples <= 0
            || audio_pool_empty
    }

    /// The open editors are re-polled every 2048 samples (`editorPollSamples`): true when this block polls.
    pub fn editor_poll_tick(&mut self, samples: i32) -> bool {
        self.editor_poll += samples;
        if self.editor_poll >= EDITOR_POLL_SAMPLES {
            self.editor_poll = 0;
            true
        } else {
            false
        }
    }

    /// A state with nothing to render ahead is not looked at again until it, the targets, or the live seed change.
    pub fn engage_blocked_for(&self, serial: u64, target_version: u32, promoted_count: i32) -> bool {
        self.engage_blocked && self.blocked_serial == serial && self.blocked_targets == target_version && self.blocked_live_seed == promoted_count
    }
    /// Records an engage attempt (`stickyOn` follows a success; the blocked key is the values just tried).
    pub fn record_engage_attempt(&mut self, engaged: bool, serial: u64, target_version: u32, promoted_count: i32) {
        self.sticky_on = self.sticky_on || engaged;
        self.engage_blocked = !engaged;
        self.blocked_serial = serial;
        self.blocked_targets = target_version;
        self.blocked_live_seed = promoted_count;
    }
    pub fn sticky_on(&self) -> bool {
        self.sticky_on
    }
    /// Playback stopped: the channels played live leave the live part, and stickiness ends.
    pub fn on_not_playing(&mut self) {
        self.promoted_count = 0;
        self.sticky_on = false;
    }
    pub fn promoted_count(&self) -> i32 {
        self.promoted_count
    }
    pub fn promotion_pending(&self) -> bool {
        self.promotion_pending
    }
    /// `partitionTargets` change detection (`processBlock`): a promotion or a new target version asks for a new
    /// partition at the next sync. True: changed (and the pending flags are consumed).
    pub fn partition_changed_tick(&mut self, target_version: u32) -> bool {
        if self.promotion_pending || target_version != self.partition_targets {
            self.promotion_pending = false;
            self.partition_targets = target_version;
            true
        } else {
            false
        }
    }

    /// `routeLiveEvents` for one note: where it is played, and whether its channel joins the live part.
    pub fn route_live_event(&mut self, channel: i32) -> LiveRoute {
        if channel < 0 {
            return LiveRoute::Both; // panic, Stop sound: both parts
        }
        let ahead = channel < crate::rack_render::MAX_RENDER_CHANNELS as i32
            && self.current.as_ref().is_some_and(|p| p.ahead_channel.get(channel as usize).copied().unwrap_or(0) != 0);
        if !ahead {
            return LiveRoute::Local;
        }
        if self.promoted_channels[..self.promoted_count.max(0) as usize].contains(&channel) {
            return LiveRoute::ForwardKnown;
        }
        if self.promoted_count < self.promoted_channels.len() as i32 {
            self.promoted_channels[self.promoted_count as usize] = channel;
            self.promoted_count += 1;
            self.promotion_pending = true;
            self.stats.promoted.fetch_add(1, Ordering::Relaxed);
            return LiveRoute::ForwardNewPromotion;
        }
        LiveRoute::ForwardKnown
    }

    /// Who works the ahead renderer: 0 nobody, 1 the render-ahead thread, 2 the audio callback.
    pub fn owner(&self) -> i32 {
        self.owner.load(Ordering::Acquire)
    }
    /// The thread's one attempt to take the renderer (`threadLoop`).
    pub fn try_claim_for_thread(&self) -> bool {
        self.owner.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
    /// The callback spins until the thread finishes its block, then holds the renderer (`claimForCallback`).
    pub fn claim_for_callback(&self) -> bool {
        let mut spins: u32 = 0;
        loop {
            if self.owner.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                return true;
            }
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if spins & 1023 == 1023 {
                std::thread::yield_now();
            }
        }
    }
    pub fn release_claim(&self) {
        self.owner.store(0, Ordering::Release);
    }

    /// `engage`'s transport copy: the thread's model and the last model are this one, and nothing past the last
    /// planned block can be foreseen until the callback renders one here.
    pub fn adopt_thread_model(&mut self, model: renderahead::TransportModel) {
        self.last_model = Some(model.clone());
        self.thread_model = Some(model);
        self.model_stop.store(true, Ordering::Release);
    }
    /// The jobs' transport options (`engage`'s `jobBlock` and the live input's flags).
    pub fn set_job_options(&mut self, block: &renderahead::Block, recording: bool, linear: bool, origin: f64) {
        self.job_block = *block;
        self.job_recording = recording;
        self.job_linear = linear;
        self.job_pattern_origin = origin;
    }
    /// `processBlock`'s options check: any change waits for a sync (drain).
    pub fn job_options_changed(&self, recording: bool, linear: bool, origin: f64, block: &renderahead::Block, model: &renderahead::TransportModel) -> bool {
        recording != self.job_recording
            || linear != self.job_linear
            || origin != self.job_pattern_origin
            || block.play_truncated != self.job_block.play_truncated
            || block.reset_plugins != self.job_block.reset_plugins
            || self.last_model.as_ref().is_none_or(|m| m != model)
    }

    /// The thread's next block (`threadLoop`): only while producing, planned from where the last job ended.
    pub fn plan_thread_job(&self, tps: f64) -> Option<renderahead::SubBlock> {
        let model = self.thread_model.as_ref()?;
        if !self.producing() {
            return None;
        }
        Some(renderahead::plan_sub_block(model, self.next_position, self.next_done, tps))
    }
    /// After a thread job (`threadLoop`'s tail): where the next block starts, and whether anything past it is foreseen.
    pub fn advance_thread_model(&mut self, sb: &renderahead::SubBlock, device_block: i32) {
        self.next_position = sb.next;
        self.next_done = if self.next_done + sb.samples >= device_block { 0 } else { self.next_done + sb.samples };
        self.model_stop.store(sb.last, Ordering::Release);
    }
    /// After an inline job (`processBlock`'s sync point): the thread goes on after this block only when the model
    /// planned exactly the block the callback played. True: matched.
    pub fn sync_model_after_inline(&mut self, sb: &renderahead::SubBlock, start_tick: f64, samples: i32, offset: i32, device_block: i32) -> bool {
        if sb.start == start_tick && sb.samples == samples {
            self.next_position = sb.next;
            self.next_done = if offset + samples >= device_block { 0 } else { offset + samples };
            self.model_stop.store(sb.last, Ordering::Release);
            true
        } else {
            self.model_stop.store(true, Ordering::Release);
            false
        }
    }
    pub fn next_position(&self) -> f64 {
        self.next_position
    }
    pub fn next_done(&self) -> i32 {
        self.next_done
    }

    /// `threadLoop`'s worker choice: serial while the window is comfortable, the workers when it runs thin, for
    /// good while one thread cannot keep up (a serial block now and then re-measures), and while the UI starves
    /// the workers only when the ring is about to run dry. `park_after`: the window is full, the workers sleep.
    pub fn thread_job_decision(&self, fill: i32, pool_present: bool, starving: bool, last: bool) -> ThreadJobDecision {
        let target = self.target_fill;
        let heavy = self.serial_load >= SERIAL_LIMIT && !(self.jobs_since_serial >= 256 && fill >= target / 2);
        let use_workers = pool_present && if starving { fill < 2 } else { fill < (target / 3).max(1) || heavy };
        ThreadJobDecision { use_workers, park_after: use_workers && (fill + 1 >= target || last) }
    }
    /// `threadLoop`'s bookkeeping: a worker job counts toward the next serial measure; a serial job re-measures
    /// the serial load (an EMA over job time / block time) and resets that count.
    pub fn note_thread_job(&mut self, use_workers: bool, job_ns: f64, samples: i32, sample_rate: f64) {
        if use_workers {
            self.jobs_since_serial += 1;
        } else if samples > 0 && sample_rate > 0.0 {
            let load = job_ns * 1.0e-9 * sample_rate / samples as f64;
            self.serial_load += 0.1 * (load - self.serial_load);
            self.serial_load_seen.store((self.serial_load as f32).to_bits(), Ordering::Relaxed);
            self.jobs_since_serial = 0;
        }
    }
    pub fn serial_load(&self) -> f64 {
        self.serial_load
    }
    pub fn serial_load_seen(&self) -> f32 {
        f32::from_bits(self.serial_load_seen.load(Ordering::Relaxed))
    }
    pub fn jobs_since_serial(&self) -> i32 {
        self.jobs_since_serial
    }
    /// While the UI starves and two or more blocks wait in the ring, the thread gives the screen as long as the
    /// block took (0.5..4 ms). None: no pacing.
    pub fn pace_ms(&self, job_ns: f64, starving: bool, fill: i32, last: bool) -> Option<f64> {
        if starving && fill + 1 >= 2 && !last {
            Some((job_ns * 1.0e-6).clamp(0.5, 4.0))
        } else {
            None
        }
    }

    /// `RenderAhead::account`: the probe the engine runs with render-ahead off the always-engage path.
    /// `state_serial` is the snapshot's serial (0 when there is none); `live_work_share` is the live
    /// renderer's `lastWorkShare()` while off; `workers_cpu_ns` is the pool's CPU counter.
    pub fn account(&mut self, wall_ns: f64, cpu_ns: f64, samples: i32, playing: bool, state_serial: u64, live_work_share: f64, workers_cpu_ns: u64) {
        if self.always_engage || samples <= 0 || self.sample_rate <= 0.0 {
            return;
        }
        let seconds = samples as f64 / self.sample_rate;
        let over = wall_ns * 1.0e-9 > seconds;
        // the rack's CPU in this block: the callback's here, the workers' and the thread's since the last block
        let ahead_ns = self.ahead_cpu_ns.load(Ordering::Relaxed);
        let rack_ns = cpu_ns + (workers_cpu_ns.wrapping_sub(self.last_workers_cpu)) as f64 + (ahead_ns.wrapping_sub(self.last_ahead_cpu)) as f64;
        self.last_workers_cpu = workers_cpu_ns;
        self.last_ahead_cpu = ahead_ns;
        if !playing {
            return;
        }
        self.recent_overruns += (seconds / 2.0).min(1.0) * ((if over { 1.0 / seconds } else { 0.0 }) - self.recent_overruns);
        if !self.engaged.load(Ordering::Relaxed) {
            self.work_share += (seconds / 2.0).min(1.0) * (live_work_share - self.work_share);
        }
        let engaged = self.engaged.load(Ordering::Relaxed);
        let changed = self.decided_state != state_serial;
        match self.probe {
            ProbeState::None => {
                if !engaged && (self.recent_overruns >= PROBE_TRIGGER_OVERRUNS || self.load_average >= PROBE_TRIGGER_LOAD) && self.work_share <= PROBE_MAX_WORK {
                    self.probe = ProbeState::Off;
                    self.probe_left = PROBE_SECONDS;
                    self.probe_round = 0;
                    self.cpu_off = 0.0;
                    self.cpu_on = 0.0;
                    self.seconds_off = 0.0;
                    self.seconds_on = 0.0;
                    self.over_off = 0;
                    self.over_on = 0;
                    self.stats.probes.fetch_add(1, Ordering::Relaxed);
                }
            }
            ProbeState::Off => {
                if engaged {
                    // (still draining from the last "on" window)
                } else {
                    self.cpu_off += rack_ns;
                    self.seconds_off += seconds;
                    self.over_off += over as i32;
                    self.probe_left -= seconds;
                    if self.probe_left <= 0.0 {
                        self.probe = ProbeState::On;
                        self.probe_left = PROBE_SECONDS;
                        self.warmup_left = PROBE_WARMUP;
                    }
                }
            }
            ProbeState::On => {
                if !engaged {
                    // it could not start (nothing to render ahead, backed off): off it is
                    self.warmup_left -= seconds;
                    if self.warmup_left < -1.0 {
                        self.probe = ProbeState::DecidedOff;
                        self.decided_left = DECIDED_SECONDS;
                        self.decided_state = state_serial;
                        self.stats.kept_off.fetch_add(1, Ordering::Relaxed);
                    }
                } else {
                    self.warmup_left -= seconds;
                    if self.warmup_left <= 0.0 {
                        // (past its warm-up: its first blocks fill the window)
                        self.cpu_on += rack_ns;
                        self.seconds_on += seconds;
                        self.over_on += over as i32;
                        self.probe_left -= seconds;
                        if self.probe_left <= 0.0 {
                            self.probe_round += 1;
                            if self.probe_round < PROBE_ROUNDS {
                                self.probe = ProbeState::Off;
                                self.probe_left = PROBE_SECONDS;
                                self.drain.store(true, Ordering::Release); // (off again, cleanly)
                            } else {
                                let cpu_share_off = if self.seconds_off > 0.0 { self.cpu_off * 1.0e-9 / self.seconds_off } else { 0.0 };
                                let cpu_share_on = if self.seconds_on > 0.0 { self.cpu_on * 1.0e-9 / self.seconds_on } else { 0.0 };
                                let over_rate_off = if self.seconds_off > 0.0 { self.over_off as f64 / self.seconds_off } else { 0.0 };
                                let over_rate_on = if self.seconds_on > 0.0 { self.over_on as f64 / self.seconds_on } else { 0.0 };
                                self.stats.probe_cpu_off.store(((100.0 * cpu_share_off) as f32).to_bits(), Ordering::Relaxed);
                                self.stats.probe_cpu_on.store(((100.0 * cpu_share_on) as f32).to_bits(), Ordering::Relaxed);
                                self.stats.probe_over_off.store(((60.0 * over_rate_off) as f32).to_bits(), Ordering::Relaxed);
                                self.stats.probe_over_on.store(((60.0 * over_rate_on) as f32).to_bits(), Ordering::Relaxed);
                                let verdict = renderahead::probe_verdict(cpu_share_off, cpu_share_on, over_rate_off, over_rate_on);
                                let keep = verdict.keep;
                                self.probe = if keep { ProbeState::DecidedOn } else { ProbeState::DecidedOff };
                                // (a project that keeps losing is probed less and less often: the probe's own "on" windows cost)
                                self.decided_left = if keep { DECIDED_SECONDS } else { self.off_hold };
                                self.off_hold = if keep { DECIDED_SECONDS } else { (self.off_hold * 2.0).min(600.0) };
                                self.decided_state = state_serial;
                                if keep {
                                    self.stats.kept_on.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    self.stats.kept_off.fetch_add(1, Ordering::Relaxed);
                                }
                                if verdict.for_overruns {
                                    self.stats.kept_for_overruns.fetch_add(1, Ordering::Relaxed);
                                }
                                if !keep {
                                    self.drain.store(true, Ordering::Release);
                                }
                            }
                        }
                    }
                }
            }
            ProbeState::DecidedOn | ProbeState::DecidedOff => {
                self.decided_left -= seconds;
                if self.decided_left <= 0.0 || changed {
                    self.probe = ProbeState::None; // (measured again when the load asks)
                    if engaged {
                        self.drain.store(true, Ordering::Release);
                    }
                }
            }
        }
    }

    /// One waited inline block (`processBlock` counts a wait when the tweak hold is off).
    pub fn note_window_wait(&mut self) {
        self.window_waits += 1;
    }

    /// The back-off window (`processBlock`'s tail): a window stopping too many blocks backs render-ahead
    /// off until the next sync takes the back-off. True: backed off now.
    pub fn backoff_window_tick(&mut self, samples: i32, serial_load_seen: f64) -> bool {
        if samples <= 0 || self.sample_rate <= 0.0 {
            return false;
        }
        let seconds = samples as f64 / self.sample_rate;
        self.heavy_for = if serial_load_seen >= SERIAL_LIMIT { self.heavy_for + seconds } else { 0.0 };
        self.window_blocks += 1;
        self.window_seconds += seconds;
        let mut back_off = false;
        if self.window_seconds >= BACKOFF_WINDOW_SECONDS {
            back_off = (self.window_waits as f64) > BACKOFF_WAIT_SHARE * self.window_blocks as f64;
            self.window_blocks = 0;
            self.window_waits = 0;
            self.window_seconds = 0.0;
        }
        if back_off && self.probe == ProbeState::DecidedOn && !self.always_engage && !self.drain.load(Ordering::Relaxed) {
            self.heavy_for = 0.0;
            self.backoff_pending = true;
            self.drain.store(true, Ordering::Release);
            self.stats.backoffs.fetch_add(1, Ordering::Relaxed);
            self.probe = ProbeState::None; // (the window stopped absorbing anything: measured again)
            return true;
        }
        false
    }

    /// At a sync, a pending back-off starts its hold (`backoffLeft = backoffSeconds`, for `state_serial`).
    pub fn apply_backoff_pending(&mut self, state_serial: u64) {
        if self.backoff_pending {
            self.backoff_pending = false;
            self.backoff_left = BACKOFF_SECONDS;
            self.backoff_state = state_serial;
        }
    }

    /// Sets a back-off hold (the sync's `apply_backoff_pending` with a directly known hold).
    pub fn set_backoff(&mut self, left_seconds: f64, state_serial: u64) {
        self.backoff_left = left_seconds;
        self.backoff_state = state_serial;
    }

    /// The back-off countdown (`processBlock`, disengaged path): up, or until the project changes.
    pub fn backoff_tick(&mut self, samples: i32, playing: bool, state_serial: u64) -> f64 {
        if self.backoff_left > 0.0 && playing {
            self.backoff_left = if state_serial != self.backoff_state {
                0.0
            } else if self.sample_rate > 0.0 {
                (self.backoff_left - samples as f64 / self.sample_rate).max(0.0)
            } else {
                self.backoff_left
            };
        }
        self.backoff_left
    }

    /// `needed` in `processBlock`: allowed, and not backed off (or always engaging).
    pub fn render_ahead_needed(&self) -> bool {
        self.render_ahead_allowed() && (self.always_engage || self.backoff_left <= 0.0)
    }

    /// The render-ahead thread renders nothing more (the engine is going away); `prepare`/`resume` lets it work again.
    pub fn halt(&mut self) {
        self.halted.store(true, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
        if self.engaged.load(Ordering::Relaxed) {
            self.disengage(self.entries_ready() > 0);
        }
    }
    pub fn resume(&self) {
        self.halted.store(false, Ordering::SeqCst);
    }
    pub fn halted(&self) -> bool {
        self.halted.load(Ordering::Relaxed)
    }
}

/// The live split a partition hands the live renderer (and the ahead split its exporter).
pub fn splits_of(partition: &renderahead::Partition) -> (Split, Split) {
    (partition.live_split.clone(), partition.ahead_split.clone())
}
