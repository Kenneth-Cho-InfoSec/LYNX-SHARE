//! The remaining decisions of `src/ui/TempoTapper.cpp` not already in `lynx_platform::tempo_tapper`
//! (the remembered "Apply tempo" switch and the mute beats) or `lynx_platform::value_math` (the tap
//! maths, the nearest beat, the nudge): the countdown to a reset, the state text, the snapshot taps and
//! what a tap does. The tool window and its JUCE paint are host glue.

use lynx_platform::value_math::{self, TapState, TapTempo};

/// The share of the reset wait still left, 0…1 (0 with no taps).
pub fn wait_left(count: usize, last_tap_ms: f64, now_ms: f64) -> f64 {
    if count == 0 {
        return 0.0;
    }
    let elapsed = now_ms - last_tap_ms;
    (1.0 - elapsed / TapTempo::RESET_MS).clamp(0.0, 1.0)
}

/// What the tapper shows under the tempo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateText {
    ClickThePad,
    Waiting,
    Tapping(usize),
    Stable(usize),
}

pub fn state_text(state: TapState, count: usize, wait_left: f64) -> StateText {
    if count > 0 && wait_left <= 0.0 {
        return StateText::ClickThePad;
    }
    match state {
        TapState::Waiting => {
            if count == 0 {
                StateText::ClickThePad
            } else {
                StateText::Waiting
            }
        }
        TapState::Tapping => StateText::Tapping(count),
        TapState::Stable => StateText::Stable(count),
    }
}

impl StateText {
    /// The English the JUCE panel translates.
    pub fn english(self) -> String {
        match self {
            StateText::ClickThePad => "Click the pad or press any key on each beat".to_string(),
            StateText::Waiting => "Waiting for more taps...".to_string(),
            StateText::Tapping(n) => format!("Tapping... ({n} taps)"),
            StateText::Stable(n) => format!("Stable ({n} taps)"),
        }
    }
}

/// The tap times a snapshot fakes: `count` taps `bpm` apart, the last at `now_ms`.
pub fn snapshot_tap_times(count: usize, bpm: f64, now_ms: f64) -> Vec<f64> {
    let interval = 60000.0 / bpm.max(1.0);
    let start = now_ms - interval * (count as f64 - 1.0);
    (0..count).map(|i| start + interval * i as f64).collect()
}

/// The tempo a tap sets: clamped, or None when the song already has it.
pub fn tempo_to_set(song_bpm: f64, tapped: f64) -> Option<f64> {
    let bpm = value_math::clamp_tempo(tapped);
    if (bpm - song_bpm).abs() > 1e-9 { Some(bpm) } else { None }
}

/// The tempo a held nudge runs at (4 % slower / faster by default).
pub fn nudge_tempo(base_bpm: f64, faster: bool, percent: f64) -> f64 {
    value_math::nudged_tempo(base_bpm, faster, percent)
}

/// What one tap asks the engine to do (in this order).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapActions {
    /// Sync is on and the engine waits for input: start a "Wait for input" playback.
    pub start_wait_playback: bool,
    /// Sync is on and the transport plays: put the playhead on the nearest beat.
    pub seek_nearest_beat: bool,
    /// Mute all audio for this many beats (Mute ticked and Apply tempo on, the 2nd to 5th tap).
    pub mute_beats: Option<f64>,
}

pub fn tap_actions(sync_on: bool, waiting_for_input: bool, playing: bool, mute_on: bool, apply_on: bool, tap_count: usize) -> TapActions {
    TapActions {
        start_wait_playback: sync_on && waiting_for_input,
        seek_nearest_beat: sync_on && !waiting_for_input && playing,
        mute_beats: lynx_platform::tempo_tapper::mute_beats_after_tap(mute_on, apply_on, tap_count),
    }
}

/// A held nudge: the base tempo to restore, and the tempo to run at while it is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nudge {
    pub active: bool,
    pub base_bpm: f64,
}

/// A nudge button pressed (down) or released: the new state and the tempo to set (None: nothing).
pub fn nudge_step(state: Nudge, down: bool, faster: bool, song_bpm: f64, percent: f64) -> (Nudge, Option<f64>) {
    if down && !state.active {
        let base = song_bpm;
        (Nudge { active: true, base_bpm: base }, Some(nudge_tempo(base, faster, percent)))
    } else if !down && state.active {
        (Nudge { active: false, base_bpm: state.base_bpm }, Some(state.base_bpm))
    } else {
        (state, None)
    }
}

/// What the tapper needs from the engine (the JUCE window's `AudioEngine` implements it).
pub trait TapperHost {
    fn song_bpm(&self) -> f64;
    fn position_ticks(&self) -> f64;
    fn playing(&self) -> bool;
    fn waiting_for_input(&self) -> bool;
    /// The song's tempo follows the taps (`clipops::followTempo`).
    fn follow_tempo(&mut self, bpm: f64);
    /// A tempo set without an undo step (the nudge).
    fn set_tempo(&mut self, bpm: f64, undo: bool);
    fn seek(&mut self, ticks: f64);
    fn start_wait_playback(&mut self);
    fn mute_for_beats(&mut self, beats: f64);
}

/// The tapper tool window: opened, then the keyboard focus grabbed once it shows (and once more when the
/// window's activation arrives).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TapperWindow {
    pub open: bool,
    pub focus_requested: bool,
    pub focus_grabbed: bool,
}

impl TapperWindow {
    /// Opening asks for the focus.
    pub fn open(&mut self) {
        self.open = true;
        self.focus_requested = true;
        self.focus_grabbed = false;
    }
    /// Once shown: true when the focus should be grabbed now.
    pub fn shown(&mut self) -> bool {
        if self.open && self.focus_requested && !self.focus_grabbed {
            self.focus_grabbed = true;
            return true;
        }
        false
    }
    /// The window's activation arrived: grab the focus once more.
    pub fn activated(&mut self) -> bool {
        if self.open && self.focus_requested {
            return true;
        }
        false
    }
    pub fn close(&mut self) {
        *self = TapperWindow::default();
    }
}

/// The tapper panel's kept state.
#[derive(Clone, Debug)]
pub struct TapperState {
    pub taps: TapTempo,
    pub last_bpm: f64,
    pub apply_tempo: bool,
    pub sync: bool,
    pub mute: bool,
    pub flash: f32,
    pub nudge: Nudge,
}

impl Default for TapperState {
    fn default() -> Self {
        Self { taps: TapTempo::default(), last_bpm: 0.0, apply_tempo: true, sync: false, mute: false, flash: 0.0, nudge: Nudge::default() }
    }
}

/// What one tap did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapOutcome {
    /// The measured tempo, when there were at least two taps.
    pub bpm: Option<f64>,
    /// The tempo applied to the song (Apply tempo on).
    pub apply_bpm: Option<f64>,
    pub actions: TapActions,
}

impl TapperState {
    /// A tap at `now_ms` (a monotonic clock).
    pub fn tap(&mut self, now_ms: f64, waiting_for_input: bool, playing: bool) -> TapOutcome {
        let bpm = self.taps.tap(now_ms);
        if let Some(b) = bpm {
            self.last_bpm = b;
        }
        let apply_bpm = if self.apply_tempo { bpm } else { None };
        let actions = tap_actions(self.sync, waiting_for_input, playing, self.mute, self.apply_tempo, self.taps.count());
        self.flash = 1.0;
        TapOutcome { bpm, apply_bpm, actions }
    }

    /// The "Apply tempo" box: remembered; on, it applies the last measured tempo again.
    pub fn set_apply_tempo(&mut self, on: bool) -> Option<f64> {
        self.apply_tempo = on;
        lynx_platform::tempo_tapper::set_apply_tempo(on);
        if on && self.last_bpm > 0.0 { Some(self.last_bpm) } else { None }
    }

    pub fn wait_left(&self, now_ms: f64) -> f64 {
        wait_left(self.taps.count(), self.taps.last_tap(), now_ms)
    }

    pub fn state_text(&self, now_ms: f64) -> StateText {
        state_text(self.taps.state(), self.taps.count(), self.wait_left(now_ms))
    }

    /// One 30 Hz tick: the flash fades, a run of taps resets after its wait. True when a repaint is needed.
    pub fn tick(&mut self, now_ms: f64) -> bool {
        if self.flash > 0.0 {
            self.flash = (self.flash - 0.2).max(0.0);
        }
        let repaint = self.flash > 0.0 || self.taps.count() > 0;
        if self.taps.count() > 0 && self.wait_left(now_ms) <= 0.0 {
            self.taps.reset();
        }
        repaint
    }
}

impl TapperState {
    /// A tap with the engine edits it asks for: follow the tempo, sync, mute.
    pub fn run_tap(&mut self, host: &mut impl TapperHost, now_ms: f64) -> TapOutcome {
        let outcome = self.tap(now_ms, host.waiting_for_input(), host.playing());
        if let Some(bpm) = outcome.apply_bpm {
            if (bpm - host.song_bpm()).abs() > 1e-9 {
                host.follow_tempo(bpm);
            }
        }
        if outcome.actions.start_wait_playback {
            host.start_wait_playback();
        } else if outcome.actions.seek_nearest_beat {
            let ticks = value_math::nearest_beat_ticks(host.position_ticks());
            host.seek(ticks);
        }
        if let Some(beats) = outcome.actions.mute_beats {
            host.mute_for_beats(beats);
        }
        outcome
    }

    /// A nudge button pressed (down) or released: the tempo edit it asks for.
    pub fn run_nudge(&mut self, host: &mut impl TapperHost, down: bool, faster: bool, percent: f64) -> Option<f64> {
        let (state, bpm) = nudge_step(self.nudge, down, faster, host.song_bpm(), percent);
        self.nudge = state;
        if let Some(bpm) = bpm {
            host.set_tempo(bpm, false);
        }
        bpm
    }
}

/// The tapper window's size.
pub const TAPPER_SIZE: (i32, i32) = (240, 362);

/// An integer rectangle of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    /// Remove `h` from the top.
    fn top(&mut self, h: i32) -> Rect {
        let r = Rect { h: h.min(self.h), ..*self };
        self.y += r.h;
        self.h -= r.h;
        r
    }
    /// Remove `w` from the left.
    fn left(&mut self, w: i32) -> Rect {
        let r = Rect { w: w.min(self.w), ..*self };
        self.x += r.w;
        self.w -= r.w;
        r
    }
    fn reduced(&self, dx: i32, dy: i32) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, w: (self.w - 2 * dx).max(0), h: (self.h - 2 * dy).max(0) }
    }
}

/// The tap pad.
pub fn pad_bounds() -> Rect {
    Rect { x: 12, y: 12, w: TAPPER_SIZE.0 - 24, h: 140 }
}

/// The tempo and state lines.
pub fn info_bounds() -> Rect {
    let pad = pad_bounds();
    Rect { x: 12, y: pad.y + pad.h + 8, w: TAPPER_SIZE.0 - 24, h: 44 }
}

/// The countdown gauge.
pub fn gauge_bounds() -> Rect {
    let info = info_bounds();
    Rect { x: 12, y: info.y + info.h + 2, w: TAPPER_SIZE.0 - 24, h: 4 }
}

/// Where the tapper's controls sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TapperLayout {
    pub nudge_slower: Rect,
    pub nudge_faster: Rect,
    pub apply_tempo: Rect,
    pub sync: Rect,
    pub mute: Rect,
    pub now: Rect,
}

/// `TempoTapperPanel::resized`.
pub fn tapper_layout() -> TapperLayout {
    let mut r = Rect { x: 12, y: 12, w: TAPPER_SIZE.0 - 24, h: TAPPER_SIZE.1 - 24 };
    r.top(pad_bounds().h + 8 + 44 + 10);
    let mut nudges = r.top(30);
    let nudge_slower = nudges.left(nudges.w / 2).reduced(2, 0);
    let nudge_faster = nudges.reduced(2, 0);
    r.top(6);
    let mut toggles = r.top(24);
    let apply_tempo = toggles.left(toggles.w * 3 / 5);
    let sync = toggles;
    r.top(6);
    let mut muting = r.top(24);
    let mute = muting.left(muting.w * 3 / 5);
    let now = muting.reduced(2, 0);
    TapperLayout { nudge_slower, nudge_faster, apply_tempo, sync, mute, now }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_and_state_text() {
        assert_eq!(wait_left(0, -1.0, 1000.0), 0.0);
        assert_eq!(wait_left(2, 1000.0, 1000.0), 1.0);
        assert_eq!(wait_left(2, 1000.0, 2000.0), 0.5);
        assert_eq!(wait_left(2, 1000.0, 5000.0), 0.0);
        assert_eq!(state_text(TapState::Waiting, 0, 0.0), StateText::ClickThePad);
        assert_eq!(state_text(TapState::Waiting, 1, 0.9), StateText::Waiting);
        assert_eq!(state_text(TapState::Tapping, 3, 0.9), StateText::Tapping(3));
        assert_eq!(state_text(TapState::Stable, 4, 0.9), StateText::Stable(4));
        assert_eq!(state_text(TapState::Stable, 4, 0.0), StateText::ClickThePad);
        assert_eq!(StateText::Tapping(3).english(), "Tapping... (3 taps)");
    }

    // TempoTapperPanel::resized / padBounds / paint
    #[test]
    fn panel_layout() {
        assert_eq!(pad_bounds(), Rect { x: 12, y: 12, w: 216, h: 140 });
        assert_eq!(info_bounds(), Rect { x: 12, y: 160, w: 216, h: 44 });
        assert_eq!(gauge_bounds(), Rect { x: 12, y: 206, w: 216, h: 4 });
        let l = tapper_layout();
        assert_eq!(l.nudge_slower, Rect { x: 14, y: 214, w: 104, h: 30 });
        assert_eq!(l.nudge_faster, Rect { x: 122, y: 214, w: 104, h: 30 });
        assert_eq!(l.apply_tempo, Rect { x: 12, y: 250, w: 129, h: 24 });
        assert_eq!(l.sync, Rect { x: 141, y: 250, w: 87, h: 24 });
        assert_eq!(l.mute, Rect { x: 12, y: 280, w: 129, h: 24 });
        assert_eq!(l.now, Rect { x: 143, y: 280, w: 83, h: 24 });
        assert_eq!(TAPPER_SIZE, (240, 362));
    }

    #[test]
    fn snapshot_and_nudge() {
        let times = snapshot_tap_times(3, 120.0, 10000.0);
        assert_eq!(times, vec![9000.0, 9500.0, 10000.0]);
        let mut taps = TapTempo::default();
        let mut last = 0.0;
        for t in times {
            if let Some(b) = taps.tap(t) {
                last = b;
            }
        }
        assert_eq!(last, 120.0);
        assert_eq!(tempo_to_set(120.0, 120.0), None);
        assert_eq!(tempo_to_set(120.0, 130.0), Some(130.0));
        assert_eq!(nudge_tempo(100.0, true, 4.0), 104.0);
        assert_eq!(nudge_tempo(100.0, false, 4.0), 96.0);
    }

    #[test]
    fn tap_actions_and_nudge_state() {
        let a = tap_actions(true, true, false, true, true, 3);
        assert!(a.start_wait_playback && !a.seek_nearest_beat && a.mute_beats == Some(7.0));
        let a = tap_actions(true, false, true, false, true, 3);
        assert!(!a.start_wait_playback && a.seek_nearest_beat && a.mute_beats.is_none());
        let a = tap_actions(false, true, true, true, true, 2);
        assert!(!a.start_wait_playback && !a.seek_nearest_beat && a.mute_beats == Some(7.0));
        assert_eq!(tap_actions(true, false, false, true, true, 2).mute_beats, Some(7.0));
        assert_eq!(tap_actions(true, false, false, true, true, 6).mute_beats, None);

        let (n, bpm) = nudge_step(Nudge::default(), true, true, 100.0, 4.0);
        assert!(n.active && bpm == Some(104.0) && n.base_bpm == 100.0);
        let (n, bpm) = nudge_step(n, true, true, 104.0, 4.0); // a second press while held
        assert!(n.active && bpm.is_none());
        let (n, bpm) = nudge_step(n, false, true, 104.0, 4.0);
        assert!(!n.active && bpm == Some(100.0));
        let (_, bpm) = nudge_step(n, false, true, 100.0, 4.0);
        assert!(bpm.is_none());
    }

    #[test]
    fn tapper_state() {
        let mut st = TapperState { apply_tempo: true, mute: true, sync: true, ..TapperState::default() };
        let o = st.tap(1000.0, false, true);
        assert!(o.bpm.is_none() && o.apply_bpm.is_none());
        assert!(o.actions.seek_nearest_beat);
        assert_eq!(st.flash, 1.0);
        let o = st.tap(1500.0, false, true);
        assert_eq!(o.bpm, Some(120.0));
        assert_eq!(o.apply_bpm, Some(120.0));
        assert_eq!(o.actions.mute_beats, Some(7.0)); // the 2nd tap
        let o = st.tap(2000.0, true, false);
        assert!(o.actions.start_wait_playback && !o.actions.seek_nearest_beat);
        assert_eq!(st.state_text(2000.0), StateText::Tapping(3));
        // the wait runs out: the text asks for taps and the next tick resets the run
        assert_eq!(st.wait_left(9000.0), 0.0);
        assert!(st.tick(9000.0));
        assert_eq!(st.taps.count(), 0);
        assert_eq!(st.state_text(9000.0), StateText::ClickThePad);
        // Apply tempo off: remembered, measuring only; on again returns the last tempo
        assert_eq!(st.set_apply_tempo(false), None);
        assert!(!lynx_platform::tempo_tapper::apply_tempo());
        let o = st.tap(10_000.0, false, false);
        let _ = o;
        let o = st.tap(10_500.0, false, false);
        assert_eq!(o.bpm, Some(120.0));
        assert_eq!(o.apply_bpm, None);
        assert_eq!(st.set_apply_tempo(true), Some(120.0));
        assert!(lynx_platform::tempo_tapper::apply_tempo());
    }

    #[derive(Default)]
    struct FakeHost {
        bpm: f64,
        position: f64,
        playing: bool,
        waiting: bool,
        followed: Vec<f64>,
        tempo_set: Vec<(f64, bool)>,
        seeks: Vec<f64>,
        waits: i32,
        mutes: Vec<f64>,
    }
    impl TapperHost for FakeHost {
        fn song_bpm(&self) -> f64 {
            self.bpm
        }
        fn position_ticks(&self) -> f64 {
            self.position
        }
        fn playing(&self) -> bool {
            self.playing
        }
        fn waiting_for_input(&self) -> bool {
            self.waiting
        }
        fn follow_tempo(&mut self, bpm: f64) {
            self.followed.push(bpm);
        }
        fn set_tempo(&mut self, bpm: f64, undo: bool) {
            self.tempo_set.push((bpm, undo));
        }
        fn seek(&mut self, ticks: f64) {
            self.seeks.push(ticks);
        }
        fn start_wait_playback(&mut self) {
            self.waits += 1;
        }
        fn mute_for_beats(&mut self, beats: f64) {
            self.mutes.push(beats);
        }
    }

    #[test]
    fn tool_window_state() {
        let mut w = TapperWindow::default();
        assert!(!w.shown());
        w.open();
        assert!(w.open && w.focus_requested && !w.focus_grabbed);
        assert!(w.shown());
        assert!(!w.shown());
        assert!(w.activated());
        w.close();
        assert_eq!(w, TapperWindow::default());
    }

    #[test]
    fn engine_edits_behind_the_host() {
        use lynx_core::song::meter::PPQ;
        let mut host = FakeHost { bpm: 100.0, position: PPQ as f64 * 1.6, playing: true, ..FakeHost::default() };
        let mut st = TapperState { apply_tempo: true, mute: true, sync: true, ..TapperState::default() };
        st.run_tap(&mut host, 1000.0); // sync seeks even on the first tap
        assert!(host.followed.is_empty() && host.mutes.is_empty());
        assert_eq!(host.seeks, vec![PPQ as f64 * 2.0]);
        st.run_tap(&mut host, 1500.0); // 120 BPM
        assert_eq!(host.followed, vec![120.0]);
        assert_eq!(host.seeks, vec![PPQ as f64 * 2.0, PPQ as f64 * 2.0]);
        assert_eq!(host.mutes, vec![7.0]);
        host.waiting = true;
        host.playing = false;
        st.run_tap(&mut host, 2000.0);
        assert_eq!(host.waits, 1);
        // the nudge sets and restores the tempo without undo
        assert_eq!(st.run_nudge(&mut host, true, true, 4.0), Some(104.0));
        assert_eq!(host.tempo_set, vec![(104.0, false)]);
        assert_eq!(st.run_nudge(&mut host, false, true, 4.0), Some(100.0));
        assert_eq!(host.tempo_set, vec![(104.0, false), (100.0, false)]);
    }
}
