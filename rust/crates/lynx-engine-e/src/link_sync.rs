//! Port of `src/core/LinkSync.h`: LYNX's rules for Ableton Link without Link's networking.
//!
//! Pure functions and [`TempoArbiter`], allocation-free so the audio thread can run them once per
//! device block.

use lynx_core::song::meter::{Meter, PPQ};
use lynx_core::song::project::LaunchQuant;

/// The Link quantum in beats (quarter notes) for the clip grid's global launch quantisation:
/// one bar = `beats_per_bar` beats. `None` and quantisations under one beat give 1 beat.
pub fn quantum_beats(global_quant: LaunchQuant, beats_per_bar: i32) -> f64 {
    let bar = beats_per_bar.max(1) as f64;
    match global_quant {
        LaunchQuant::Bars8 => 8.0 * bar,
        LaunchQuant::Bars4 => 4.0 * bar,
        LaunchQuant::Bars2 => 2.0 * bar,
        LaunchQuant::Bar => bar,
        LaunchQuant::Half => 2.0,
        LaunchQuant::Global
        | LaunchQuant::None
        | LaunchQuant::HalfTriplet
        | LaunchQuant::Quarter
        | LaunchQuant::QuarterTriplet
        | LaunchQuant::Eighth
        | LaunchQuant::EighthTriplet
        | LaunchQuant::Sixteenth
        | LaunchQuant::SixteenthTriplet
        | LaunchQuant::ThirtySecond => 1.0,
    }
}

/// The same for the song's meter: a bar is the meter's bar in quarter notes (6/8 = 3 beats, 7/8 = 3.5).
pub fn quantum_beats_meter(global_quant: LaunchQuant, meter: Meter) -> f64 {
    let bar = (meter.bar() as f64 / PPQ as f64).max(1.0);
    let in_bars = quantum_beats(global_quant, 1);
    match global_quant {
        LaunchQuant::Bars8 | LaunchQuant::Bars4 | LaunchQuant::Bars2 | LaunchQuant::Bar => in_bars * bar,
        _ => quantum_beats(global_quant, 4),
    }
}

/// The phase of `beats` in `[0, quantum)` (negative beats too).
pub fn phase(beats: f64, quantum: f64) -> f64 {
    if quantum <= 0.0 {
        return 0.0;
    }
    let p = beats % quantum;
    if p < 0.0 {
        p + quantum
    } else if p >= quantum {
        0.0
    } else {
        p
    }
}

/// How far LYNX's clock is behind the session (beats; negative = ahead), taken on the phase only
/// and wrapped into `(-quantum / 2, quantum / 2]`: the shortest way to the session's phase.
pub fn phase_error(session_beats: f64, local_beats: f64, quantum: f64) -> f64 {
    if quantum <= 0.0 {
        return 0.0;
    }
    let mut e = phase(session_beats, quantum) - phase(local_beats, quantum);
    if e > quantum / 2.0 {
        e -= quantum;
    } else if e <= -quantum / 2.0 {
        e += quantum;
    }
    e
}

/// The session beat at or after `from_beat` whose phase is `target_phase`: where a start waits for.
pub fn next_beat_with_phase(from_beat: f64, target_phase: f64, quantum: f64) -> f64 {
    if quantum <= 0.0 {
        return from_beat;
    }
    let mut d = phase(target_phase, quantum) - phase(from_beat, quantum);
    if d < 0.0 {
        d += quantum;
    }
    if d >= quantum - 1.0e-9 {
        d = 0.0;
    }
    from_beat + d
}

/// How LYNX keeps its running clock on the session while it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowLaw {
    /// Beats: closer than this, the session tempo as it is.
    pub dead_band: f64,
    /// Beats: further than this, the clock jumps (about 25 ms at 120 BPM).
    pub jump_beats: f64,
    /// A smaller error closes over about this many seconds...
    pub catch_up_seconds: f64,
    /// ...with the tempo at most this fraction off the session's (e.g. 0.03 = 3%).
    pub max_nudge: f64,
}

impl Default for FollowLaw {
    fn default() -> Self {
        Self {
            dead_band: 0.0005,
            jump_beats: 0.05,
            catch_up_seconds: 0.5,
            max_nudge: 0.03,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    /// The tempo to play this block at.
    pub bpm: f64,
    /// Non-zero: move the clock by this many beats first (then play at the session tempo).
    pub jump: f64,
}

impl Default for Follow {
    fn default() -> Self {
        Self { bpm: 120.0, jump: 0.0 }
    }
}

/// `error` = `phase_error(session, local)`: positive = LYNX is behind.
pub fn follow(session_bpm: f64, error: f64, law: &FollowLaw) -> Follow {
    let mut f = Follow {
        bpm: session_bpm,
        jump: 0.0,
    };
    if error.abs() > law.jump_beats {
        f.jump = error;
        return f;
    }
    if error.abs() <= law.dead_band {
        return f;
    }
    let extra = 60.0 * error / law.catch_up_seconds.max(0.05);
    let limit = session_bpm * law.max_nudge;
    f.bpm = session_bpm + extra.clamp(-limit, limit);
    f
}

/// Two tempos Link treats as one: peers exchange a tempo as whole microseconds per beat, so 110 BPM
/// comes back from the network as `60e6 / 545455 = 109.99991` BPM. Within a microsecond per beat =
/// the same tempo.
pub fn same_tempo(a: f64, b: f64) -> bool {
    if a <= 0.0 || b <= 0.0 {
        return a == b;
    }
    (60.0e6 / a - 60.0e6 / b).abs() <= 1.0
}

/// The tempo as shown and kept by LYNX: to a thousandth of a BPM (`109.99991` from the network shows
/// as `110.000`).
pub fn display_tempo(bpm: f64) -> f64 {
    (bpm * 1000.0).round() / 1000.0
}

/// Tempo arbitration between LYNX's own tempo and the session's (rules 1-4). Audio thread, once per block.
#[derive(Clone, Debug, Default)]
pub struct TempoArbiter {
    last_project: f64,
    last_song: f64,
    last_session: f64,
    overridden: bool,
    remote_changed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ArbiterInput {
    /// The session's tempo now.
    pub session_bpm: f64,
    /// The project's tempo (`Song::bpm`, as the user set it).
    pub project_bpm: f64,
    /// The tempo the song plays at now without Link (its automation / tempo events).
    pub song_bpm: f64,
    /// The song has tempo automation or tempo events.
    pub tempo_map: bool,
    pub playing: bool,
    /// Playback started at this block.
    pub started: bool,
    /// `> 0`: an external MIDI clock LYNX follows (rule 4).
    pub external_bpm: f64,
}

impl Default for ArbiterInput {
    fn default() -> Self {
        Self {
            session_bpm: 120.0,
            project_bpm: 120.0,
            song_bpm: 120.0,
            tempo_map: false,
            playing: false,
            started: false,
            external_bpm: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArbiterOutput {
    /// `> 0`: commit this tempo to the session.
    pub propose: f64,
    /// The tempo LYNX plays at (before the phase nudge).
    pub play: f64,
}

impl Default for ArbiterOutput {
    fn default() -> Self {
        Self {
            propose: 0.0,
            play: 120.0,
        }
    }
}

impl TempoArbiter {
    const EPS: f64 = 1.0e-6;

    /// Link was switched on: the session starts from (or is joined with) these values.
    pub fn reset(&mut self, input: &ArbiterInput) {
        self.last_project = input.project_bpm;
        self.last_song = input.song_bpm;
        self.last_session = input.session_bpm;
        self.overridden = false;
        self.remote_changed = false;
    }

    pub fn step(&mut self, input: &ArbiterInput) -> ArbiterOutput {
        let mut out = ArbiterOutput {
            propose: 0.0,
            play: input.session_bpm,
        };
        // Another peer's change: whatever the session says now that we did not propose (rule 3).
        if !same_tempo(input.session_bpm, self.last_session) {
            self.remote_changed = true;
            if input.playing && input.tempo_map {
                self.overridden = true;
            }
        }
        if input.started {
            self.overridden = false;
        }

        let mut propose = 0.0;
        if input.external_bpm > 0.0 {
            propose = input.external_bpm;
        } else if (input.project_bpm - self.last_project).abs() > Self::EPS {
            propose = input.project_bpm;
        } else if input.tempo_map
            && input.playing
            && !self.overridden
            && ((input.song_bpm - self.last_song).abs() > Self::EPS || input.started)
        {
            propose = input.song_bpm;
        }

        self.last_project = input.project_bpm;
        self.last_song = input.song_bpm;
        if propose > 0.0 && !same_tempo(propose, input.session_bpm) {
            out.propose = propose;
            out.play = propose;
            self.remote_changed = false;
        }
        self.last_session = out.play;
        out
    }

    pub fn automation_overridden(&self) -> bool {
        self.overridden
    }

    /// A peer changed the tempo after LYNX last set it (the project takes that tempo when Link is switched off).
    pub fn changed_by_peer(&self) -> bool {
        self.remote_changed
    }
}

/// The control-bar toggle's text, as the reference DAW: `"Link"` while off, then the number of peers
/// (`"1 Link"`, `"2 Links"`; `"0 Links"` alone).
pub fn toggle_text(enabled: bool, peers: i32) -> String {
    if !enabled {
        return "Link".to_string();
    }
    let n = peers.max(0);
    format!("{n} {}", if n == 1 { "Link" } else { "Links" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link190gl_quantum_is_the_global_launch_quantisation() {
        assert_eq!(quantum_beats(LaunchQuant::Bar, 4), 4.0);
        assert_eq!(quantum_beats(LaunchQuant::Bar, 3), 3.0);
        assert_eq!(quantum_beats(LaunchQuant::Bars2, 4), 8.0);
        assert_eq!(quantum_beats(LaunchQuant::Bars4, 4), 16.0);
        assert_eq!(quantum_beats(LaunchQuant::Bars8, 4), 32.0);
        assert_eq!(quantum_beats(LaunchQuant::Half, 4), 2.0);
        // none and anything under one beat: one beat
        assert_eq!(quantum_beats(LaunchQuant::None, 4), 1.0);
        assert_eq!(quantum_beats(LaunchQuant::Quarter, 4), 1.0);
        assert_eq!(quantum_beats(LaunchQuant::Sixteenth, 4), 1.0);
        assert_eq!(quantum_beats(LaunchQuant::Bar, 0), 1.0);

        // Meter-aware variant (6/8 = 3 beats, 7/8 = 3.5)
        assert_eq!(quantum_beats_meter(LaunchQuant::Bar, Meter::new(6, 8)), 3.0);
        assert_eq!(quantum_beats_meter(LaunchQuant::Bars2, Meter::new(7, 8)), 7.0);
        assert_eq!(quantum_beats_meter(LaunchQuant::Half, Meter::new(6, 8)), 2.0);
    }

    #[test]
    fn link190gl_phase_and_error_wrap_the_short_way() {
        assert!((phase(5.5, 4.0) - 1.5).abs() < 1e-12);
        assert!((phase(-0.5, 4.0) - 3.5).abs() < 1e-12);
        assert_eq!(phase(8.0, 4.0), 0.0);
        // the session at beat 4.1, LYNX at 7.95: 0.15 behind across the bar line (not 3.85 ahead)
        assert!((phase_error(4.1, 7.95, 4.0) - 0.15).abs() < 1e-9);
        assert!((phase_error(7.95, 4.1, 4.0) + 0.15).abs() < 1e-9);
        // half a quantum: one direction only
        assert!((phase_error(2.0, 0.0, 4.0) - 2.0).abs() < 1e-9);
        assert!((phase_error(0.0, 2.0, 4.0) - 2.0).abs() < 1e-9);
        assert_eq!(phase_error(1.0, 1.0, 0.0), 0.0);
    }

    #[test]
    fn link190gl_start_waits_for_the_matching_phase() {
        // LYNX starts at bar 1 (phase 0): the session at beat 9.3 of a 4-beat quantum -> beat 12
        assert!((next_beat_with_phase(9.3, 0.0, 4.0) - 12.0).abs() < 1e-9);
        // LYNX starts on the bar's 2nd beat (song beat 5 = phase 1): the next session beat with phase 1 after 9.3 is 13
        assert!((next_beat_with_phase(9.3, 5.0, 4.0) - 13.0).abs() < 1e-9);
        // already there: no wait
        assert!((next_beat_with_phase(12.0, 0.0, 4.0) - 12.0).abs() < 1e-9);
        assert!((next_beat_with_phase(12.0 - 1e-12, 0.0, 4.0) - (12.0 - 1e-12)).abs() < 1e-9);
    }

    #[test]
    fn link190gl_follow_nudges_small_errors_and_jumps_big_ones() {
        let law = FollowLaw::default();
        // inside the dead band: the session tempo as it is
        let f = follow(120.0, 0.0002, &law);
        assert!(f.bpm == 120.0 && f.jump == 0.0);
        // behind by 0.01 beat: a little faster, never more than 3 %
        let f = follow(120.0, 0.01, &law);
        assert!(f.jump == 0.0 && f.bpm > 120.0 && f.bpm <= 120.0 * 1.03 + 1e-9);
        assert!((f.bpm - (120.0 + 60.0 * 0.01 / 0.5)).abs() < 1e-9);
        // ahead by 0.04 beat: slower, clamped
        let f = follow(120.0, -0.04, &law);
        assert!(f.jump == 0.0 && (f.bpm - 120.0 * 0.97).abs() < 1e-9);
        // further than the jump threshold: a jump by the error, at the session tempo
        let f = follow(98.0, 0.3, &law);
        assert!(f.jump == 0.3 && f.bpm == 98.0);
        let f = follow(98.0, -1.7, &law);
        assert_eq!(f.jump, -1.7);
    }

    #[test]
    fn link190gl_tempo_rules() {
        let mut a = TempoArbiter::default();
        let mut input = ArbiterInput {
            session_bpm: 97.0, // joined a session at 97 BPM: its tempo wins (rule 1)
            project_bpm: 120.0,
            song_bpm: 120.0,
            ..Default::default()
        };
        a.reset(&input);
        let out = a.step(&input);
        assert!(out.propose == 0.0 && out.play == 97.0);

        // rule 2: the project tempo edited -> proposed, and played at once
        input.project_bpm = 125.0;
        input.song_bpm = 125.0;
        let out = a.step(&input);
        assert!(out.propose == 125.0 && out.play == 125.0);
        input.session_bpm = 125.0; // (the session took it)
        let out = a.step(&input);
        assert!(out.propose == 0.0 && out.play == 125.0 && !a.changed_by_peer());

        // a peer changes the tempo: LYNX follows, and remembers that a peer set it
        input.session_bpm = 133.0;
        let out = a.step(&input);
        assert!(out.propose == 0.0 && out.play == 133.0 && a.changed_by_peer());

        // rule 2: the song's tempo automation while it plays goes to the session
        input.tempo_map = true;
        input.playing = true;
        input.started = true;
        input.song_bpm = 140.0;
        let out = a.step(&input);
        assert!(out.propose == 140.0 && !a.automation_overridden());
        input.started = false;
        input.session_bpm = 140.0;
        input.song_bpm = 141.0;
        let out = a.step(&input);
        assert_eq!(out.propose, 141.0);
        input.session_bpm = 141.0;
        a.step(&input);

        // rule 3: a peer's change overrides the automation until playback starts again
        input.session_bpm = 90.0;
        let out = a.step(&input);
        assert!(out.play == 90.0 && a.automation_overridden());
        input.song_bpm = 150.0; // the automation moves on: not proposed
        let out = a.step(&input);
        assert!(out.propose == 0.0 && out.play == 90.0);
        // ...but an edit of the project tempo still is
        input.project_bpm = 100.0;
        let out = a.step(&input);
        assert_eq!(out.propose, 100.0);
        input.session_bpm = 100.0;
        a.step(&input);
        // the next start ends the override: the automation's tempo goes out again
        input.started = true;
        input.song_bpm = 151.0;
        let out = a.step(&input);
        assert!(out.propose == 151.0 && !a.automation_overridden());
        input.started = false;
        input.session_bpm = 151.0;
        a.step(&input);

        // stopped: automation values (a seek) are not proposed
        input.playing = false;
        input.song_bpm = 77.0;
        let out = a.step(&input);
        assert_eq!(out.propose, 0.0);

        // rule 4: an external MIDI clock LYNX follows wins over the peers
        input.external_bpm = 128.0;
        let out = a.step(&input);
        assert!(out.propose == 128.0 && out.play == 128.0);
        input.session_bpm = 128.0;
        let out = a.step(&input);
        assert_eq!(out.propose, 0.0);
        input.session_bpm = 110.0; // a peer moves it: the clock's tempo goes out again
        let out = a.step(&input);
        assert_eq!(out.propose, 128.0);
    }

    #[test]
    fn link190gl_tempo_from_the_network_is_the_same_tempo() {
        let from_network = 60.0e6 / 545455.0;
        assert!(same_tempo(110.0, from_network) && !same_tempo(110.0, 110.01));
        assert!((display_tempo(from_network) - 110.0).abs() < 1e-12);
        assert_eq!(display_tempo(96.99995), 97.0);
        let mut a = TempoArbiter::default();
        let mut input = ArbiterInput {
            session_bpm: 120.0,
            project_bpm: 120.0,
            song_bpm: 120.0,
            ..Default::default()
        };
        a.reset(&input);
        input.project_bpm = 110.0;
        let out = a.step(&input);
        assert_eq!(out.propose, 110.0);
        input.session_bpm = from_network;
        let out = a.step(&input);
        assert!(out.propose == 0.0 && !a.changed_by_peer());
    }

    #[test]
    fn link190gl_toggle_text_as_the_reference() {
        assert_eq!(toggle_text(false, 3), "Link");
        assert_eq!(toggle_text(true, 0), "0 Links");
        assert_eq!(toggle_text(true, 1), "1 Link");
        assert_eq!(toggle_text(true, 2), "2 Links");
    }
}
