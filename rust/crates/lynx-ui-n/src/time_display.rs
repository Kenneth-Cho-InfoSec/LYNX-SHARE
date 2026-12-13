//! The toolbar's time display readouts. Port of the decisions of `TimeDisplay` in `src/ui/Toolbar.cpp`: FL's
//! bar:step:tick and bar:beat:step, minutes:seconds:hundredths, SMPTE, the count-in texts and the click's mode
//! cycle. The JUCE paint and the right-click menu widget are host glue.

use lynx_core::countin;
use lynx_core::song::markerplan;
use lynx_core::song::meter::{Meter, PPQ, TICKS_PER_STEP};
use lynx_core::song::song::Song;
use lynx_core::timecode;

use crate::toolbar_layout::Look;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// FL's B:S:T (Pattern toolbar) or bar:beat:step (other looks)
    Bars,
    Clock,
    Smpte,
    Beats,
}

/// FL's time panel in B:S:T, "1:01:00" = bar 1, step 01, tick 00. Steps are the sixteenths of the bar; the
/// ticks are FL's at 96 PPQ: 24 per step.
pub fn bar_step_tick(song: &Song, ticks: f64, meter: Meter) -> String {
    let bar;
    let mut into_bar;
    if song.mode == lynx_core::song::project::PlayMode::Song {
        let current = song.bar_at(ticks as i64);
        bar = current.number;
        into_bar = ticks - current.tick as f64;
    } else {
        let per_bar = meter.bar() as f64;
        bar = (ticks / per_bar) as i32 + 1;
        into_bar = ticks % per_bar;
    }
    into_bar = into_bar.max(0.0);
    let step = (into_bar / TICKS_PER_STEP as f64) as i32 + 1;
    const FL_TICKS_PER_STEP: i32 = 24;
    let tick = ((into_bar % TICKS_PER_STEP as f64) * FL_TICKS_PER_STEP as f64 / TICKS_PER_STEP as f64) as i32;
    format!("{}:{:02}:{:02}", bar, step, tick.clamp(0, FL_TICKS_PER_STEP - 1))
}

/// bar : beat : step (beats of the meter in force, eighths in 6/8; the steps are sixteenths into the beat).
pub fn bar_beat_step(song: &Song, ticks: f64, meter: Meter) -> String {
    let bar;
    let into_bar;
    let mut beat_length = meter.beat() as f64;
    if song.mode == lynx_core::song::project::PlayMode::Song {
        let current = song.bar_at(ticks as i64);
        bar = current.number;
        into_bar = ticks - current.tick as f64;
        let (_, denominator) = markerplan::markers::signature_at(song, ticks as i64);
        beat_length = PPQ as f64 * 4.0 / denominator.max(1) as f64;
    } else {
        let per_bar = meter.bar() as f64;
        bar = (ticks / per_bar) as i32 + 1;
        into_bar = ticks % per_bar;
    }
    let beat = (into_bar / beat_length) as i32 + 1;
    let step = ((into_bar % beat_length) / TICKS_PER_STEP as f64) as i32 + 1;
    format!("{} : {} : {}", bar, beat, step)
}

/// The length the position bar spans: the song's length, or the current pattern's.
pub fn loop_length(song: &Song) -> f64 {
    if song.patterns.is_empty() {
        return 1.0;
    }
    let length = if song.mode == lynx_core::song::project::PlayMode::Song {
        song.song_length()
    } else {
        let index = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1);
        song.patterns[index as usize].effective_length(song.meter())
    };
    length.max(1) as f64
}

/// The playhead in ticks: in Song mode the engine's own (it counts on while a take records); in Pattern mode
/// the transport wrapped into the pattern.
pub fn playhead_ticks(song: &Song, song_playhead: f64, transport_ticks: f64) -> f64 {
    if song.mode == lynx_core::song::project::PlayMode::Song {
        song_playhead
    } else {
        transport_ticks.max(0.0) % loop_length(song)
    }
}

/// The click's cycle: bars/beats -> clock -> SMPTE -> bars.
pub fn next_mode(mode: Mode) -> Mode {
    match mode {
        Mode::Bars | Mode::Beats => Mode::Clock,
        Mode::Clock => Mode::Smpte,
        Mode::Smpte => Mode::Bars,
    }
}

/// The caption at the display's corner.
pub fn caption(mode: Mode) -> &'static str {
    match mode {
        Mode::Clock => "M:S:CS",
        Mode::Smpte => "SMPTE",
        Mode::Beats => "BAR:BEAT:STEP",
        Mode::Bars => "B:S:T",
    }
}

/// FL's "REC IN n" before the position, 0 when not counting in.
pub fn count_in_text(ticks_left: f64, beat_unit: i32) -> Option<String> {
    let left = countin::beats_left(ticks_left, beat_unit, PPQ as i32);
    if left > 0 { Some(format!("REC IN {left}")) } else { None }
}

/// Live's Arrangement Position during the count-in ("-2 : 1 : 1"), None when not counting in.
pub fn live_count_in_text(ticks_left: f64, beats_per_bar: i32, beat_unit: i32) -> Option<String> {
    let p = countin::live_position(ticks_left, beats_per_bar, beat_unit, PPQ as i32);
    if p.bar < 0 { Some(format!("{} : {} : {}", p.bar, p.beat, p.sixteenth)) } else { None }
}

/// BandLab's negative count-in ("-00:01.7"), in minutes : seconds : hundredths whatever the mode.
pub fn simple_count_in_text(ticks_left: f64, bpm: f64) -> String {
    let left = ticks_left.max(0.0) * 60.0 / (bpm.max(1.0) * PPQ as f64);
    let whole = left as i32;
    format!("-{} : {:02} : {:02}", whole / 60, whole % 60, (99.0f64).min((left - whole as f64) * 100.0) as i32)
}

/// minutes : seconds : hundredths (FL's "M:S:CS" without spaces in the Pattern toolbar).
pub fn clock_text(seconds: f64, fl: bool) -> String {
    let whole = seconds as i32;
    let hundredths = ((seconds - whole as f64) * 100.0) as i32;
    if fl {
        format!("{}:{:02}:{:02}", whole / 60, whole % 60, hundredths)
    } else {
        format!("{} : {:02} : {:02}", whole / 60, whole % 60, hundredths)
    }
}

/// SMPTE time code at a rate index.
pub fn smpte_text(seconds: f64, rate_index: i32) -> String {
    timecode::format(seconds, rate_index)
}

/// The time display's seconds-for-ticks sum, kept between calls: the same additions in the same order as
/// `Song::seconds_for_ticks`, continued from where the last call stopped. Reset when the song's stamp, tempo,
/// mode or pattern changes (or on a seek back).
#[derive(Default)]
pub struct SecondsForTicks {
    stamp: u64,
    bpm: f64,
    mode: i32,
    pattern: i32,
    whole: i64,
    seconds: f64,
    song: usize,
    clips: Vec<lynx_core::song::clip::Clip>,
}

impl SecondsForTicks {
    /// `cached`: the UI paint cache is on (otherwise the song's own sum is used).
    pub fn seconds(&mut self, song: &Song, stamp: u64, ticks: i64, cached: bool) -> f64 {
        use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};
        use lynx_core::song::tempomap;
        if !cached || !tempomap::active(song) {
            return song.seconds_for_ticks(ticks);
        }
        let id = song as *const Song as usize;
        if self.stamp != stamp || self.bpm != song.bpm || self.mode != song.mode as i32 || self.pattern != song.current_pattern || ticks < self.whole || self.song != id {
            self.stamp = stamp;
            self.bpm = song.bpm;
            self.mode = song.mode as i32;
            self.pattern = song.current_pattern;
            self.whole = 0;
            self.seconds = 0.0;
            self.song = id;
            self.clips = tempomap::tempo_clips(song).into_iter().cloned().collect();
        }
        let clips: Vec<&lynx_core::song::clip::Clip> = self.clips.iter().collect();
        let step = TICKS_PER_STEP;
        while self.whole + step <= ticks {
            let tempo = tempomap::tempo_at_in(song, &clips, self.whole as f64).max(1.0);
            self.seconds += step as f64 * 60.0 / (tempo * PPQ as f64);
            self.whole += step;
        }
        let mut seconds = self.seconds;
        if let Some(rest) = ticks.checked_sub(self.whole) {
            if rest > 0 {
                let tempo = tempomap::tempo_at_in(song, &clips, self.whole as f64).max(1.0);
                seconds += rest as f64 * 60.0 / (tempo * PPQ as f64);
            }
        }
        seconds
    }
}

/// A row of the time display's right-click menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimeMenuEntry {
    Header(&'static str),
    /// A mode (and, for SMPTE, its frame rate).
    Mode { label: String, mode: Mode, rate: i32, checked: bool },
    /// The "Secondary time unit (LYNX)" submenu.
    Secondary,
}

/// The time display's menu for a look: FL's B:S:T first (with LYNX's bar:beat:step kept), the clock, every
/// SMPTE rate, and in the FL look the second readout's submenu.
pub fn time_menu(look: Look, mode: Mode, smpte_rate: i32) -> Vec<TimeMenuEntry> {
    let mut out = vec![TimeMenuEntry::Header("Mode")];
    if look == Look::Fl {
        out.push(TimeMenuEntry::Mode { label: "Bar : Step : Tick".into(), mode: Mode::Bars, rate: -1, checked: mode == Mode::Bars });
        out.push(TimeMenuEntry::Mode { label: "Bar : Beat : Step".into(), mode: Mode::Beats, rate: -1, checked: mode == Mode::Beats });
    } else {
        out.push(TimeMenuEntry::Mode {
            label: "Bar : Beat : Step".into(),
            mode: Mode::Bars,
            rate: -1,
            checked: mode == Mode::Bars || mode == Mode::Beats,
        });
    }
    out.push(TimeMenuEntry::Mode { label: "Minute : Second : Centisecond".into(), mode: Mode::Clock, rate: -1, checked: mode == Mode::Clock });
    for i in 0..timecode::RATE_COUNT {
        out.push(TimeMenuEntry::Mode {
            label: timecode::menu_label(i as i32),
            mode: Mode::Smpte,
            rate: i as i32,
            checked: mode == Mode::Smpte && smpte_rate == i as i32,
        });
    }
    if look == Look::Fl {
        out.push(TimeMenuEntry::Secondary);
    }
    out
}

/// The second readout's unit (the time display's right-click menu › Secondary time unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Secondary {
    None,
    #[default]
    Automatic,
    Bars,
    Clock,
    Smpte,
    Beats,
}

/// What the second readout shows for a main display showing time (M:S:CS or SMPTE) or bars.
pub fn resolve_secondary(unit: Secondary, main_shows_time: bool) -> Secondary {
    if unit == Secondary::Automatic {
        if main_shows_time { Secondary::Bars } else { Secondary::Clock }
    } else {
        unit
    }
}

pub fn secondary_unit_to_int(s: Secondary) -> i32 {
    s as i32
}

pub fn secondary_unit_from_int(v: i32) -> Secondary {
    match v {
        0 => Secondary::None,
        2 => Secondary::Bars,
        3 => Secondary::Clock,
        4 => Secondary::Smpte,
        5 => Secondary::Beats,
        _ => Secondary::Automatic,
    }
}

/// The mode the second readout asks the main display for.
pub fn secondary_mode(unit: Secondary, main_shows_time: bool) -> Mode {
    match resolve_secondary(unit, main_shows_time) {
        Secondary::Clock => Mode::Clock,
        Secondary::Smpte => Mode::Smpte,
        Secondary::Beats => Mode::Beats,
        Secondary::Bars | Secondary::Automatic | Secondary::None => Mode::Bars,
    }
}

/// A click on the second readout: the next unit (time, bars, SMPTE).
pub fn secondary_next(mode: Mode) -> Secondary {
    match mode {
        Mode::Clock => Secondary::Smpte,
        Mode::Smpte => Secondary::Bars,
        _ => Secondary::Clock,
    }
}

pub fn secondary_caption(mode: Mode) -> &'static str {
    match mode {
        Mode::Clock => "M:S:CS",
        Mode::Smpte => "SMPTE",
        Mode::Beats => "BAR:BEAT:STEP",
        Mode::Bars => "B:S:T",
    }
}

/// The last `n` characters dropped (a whole character, never half of one).
pub fn drop_last_characters(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if n >= count {
        return "";
    }
    match s.char_indices().nth(count - n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Whether only the ticks changed in FL's B:S:T (then a repaint waits up to 100 ms).
pub fn ticks_only(look_fl: bool, mode_bars: bool, text: &str, shown: &str) -> bool {
    look_fl && mode_bars && text.chars().count() == shown.chars().count() && text.chars().count() > 3
        && drop_last_characters(text, 2) == drop_last_characters(shown, 2)
}

/// Whether the time display repaints now (a new text, unless only the ticks changed a moment ago).
pub fn should_update(shown: &str, text: &str, ticks_only: bool, ms_since_shown: u32) -> bool {
    text != shown && !(ticks_only && ms_since_shown < 100)
}

/// A click / drag on the song position bar: the tick, snapped to a step unless Alt.
pub fn seek_ticks(x: f64, track_x: f64, track_w: f64, length: f64, alt: bool, ticks_per_step: f64) -> f64 {
    let fraction = ((x - track_x) / track_w.max(1.0)).clamp(0.0, 1.0);
    let mut ticks = fraction * length;
    if !alt {
        ticks = (ticks / ticks_per_step).round() * ticks_per_step;
    }
    ticks.clamp(0.0, (length - 1.0).max(0.0))
}

/// The wheel over the song position bar (one bar a notch, reversed wheels the other way).
pub fn wheel_seek_ticks(position: f64, length: f64, bar: f64, delta_y: f64, delta_x: f64, reversed: bool) -> Option<f64> {
    let delta = if delta_y.abs() >= delta_x.abs() { delta_y } else { -delta_x };
    if delta == 0.0 {
        return None;
    }
    let current = (position / bar).round() * bar;
    let step = if delta > 0.0 { -bar } else { bar } * if reversed { -1.0 } else { 1.0 };
    Some((current + step).clamp(0.0, (length - bar).max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::project::PlayMode;

    #[test]
    fn fl_bar_step_tick_and_bar_beat_step() {
        let mut s = Song::make_default();
        s.beats_per_bar = 4;
        s.beat_unit = 4;
        s.mode = PlayMode::Pattern;
        let meter = s.meter();
        assert_eq!(bar_step_tick(&s, 0.0, meter), "1:01:00");
        assert_eq!(bar_step_tick(&s, TICKS_PER_STEP as f64, meter), "1:02:00");
        assert_eq!(bar_step_tick(&s, (meter.bar() + 2 * TICKS_PER_STEP) as f64, meter), "2:03:00");
        assert_eq!(bar_beat_step(&s, 0.0, meter), "1 : 1 : 1");
        assert_eq!(bar_beat_step(&s, PPQ as f64, meter), "1 : 2 : 1");
    }

    #[test]
    fn modes_cycle_and_texts() {
        assert_eq!(next_mode(Mode::Bars), Mode::Clock);
        assert_eq!(next_mode(Mode::Clock), Mode::Smpte);
        assert_eq!(next_mode(Mode::Smpte), Mode::Bars);
        assert_eq!(clock_text(61.5, false), "1 : 01 : 50");
        assert_eq!(clock_text(61.5, true), "1:01:50");
        assert_eq!(smpte_text(1.0, 1), "00:00:01:00");
        assert_eq!(count_in_text(PPQ as f64 * 4.0, 4), Some("REC IN 4".into()));
        assert_eq!(count_in_text(0.0, 4), None);
    }

    #[test]
    fn secondary_unit_and_repaint_rules() {
        assert_eq!(resolve_secondary(Secondary::Automatic, false), Secondary::Clock);
        assert_eq!(resolve_secondary(Secondary::Automatic, true), Secondary::Bars);
        assert_eq!(resolve_secondary(Secondary::Beats, true), Secondary::Beats);
        for s in [Secondary::None, Secondary::Automatic, Secondary::Bars, Secondary::Clock, Secondary::Smpte, Secondary::Beats] {
            assert_eq!(secondary_unit_from_int(secondary_unit_to_int(s)), s);
        }
        assert_eq!(secondary_unit_from_int(99), Secondary::Automatic);
        assert_eq!(secondary_mode(Secondary::Automatic, false), Mode::Clock);
        assert_eq!(secondary_mode(Secondary::Automatic, true), Mode::Bars);
        assert_eq!(secondary_next(Mode::Clock), Secondary::Smpte);
        assert_eq!(secondary_next(Mode::Smpte), Secondary::Bars);
        assert_eq!(secondary_next(Mode::Bars), Secondary::Clock);
        assert_eq!(secondary_caption(Mode::Clock), "M:S:CS");
        // UTF-8 is never cut in half
        assert_eq!(drop_last_characters("1:2:é😀", 2), "1:2:");
        assert_eq!(drop_last_characters("ab", 5), "");
        assert!(ticks_only(true, true, "1:02:03", "1:02:04"));
        assert!(!ticks_only(true, true, "1:03:00", "1:02:04"));
        assert!(!ticks_only(false, true, "1:02:03", "1:02:04"));
        assert!(should_update("a", "b", false, 0));
        assert!(!should_update("a", "b", true, 50));
        assert!(should_update("a", "b", true, 100));
    }

    #[test]
    fn seconds_cache_matches_the_song() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        let mut cache = SecondsForTicks::default();
        for ticks in [0, 1, 960, 961, 3840, 10000] {
            let got = cache.seconds(&song, 1, ticks, true);
            assert!((got - song.seconds_for_ticks(ticks)).abs() < 1e-9, "tick {ticks}: {got}");
        }
        // an edit (a new stamp) starts the sum again
        song.bpm = 90.0;
        let got = cache.seconds(&song, 2, 5000, true);
        assert!((got - song.seconds_for_ticks(5000)).abs() < 1e-9);
        // a seek back restarts it too
        let got = cache.seconds(&song, 2, 100, true);
        assert!((got - song.seconds_for_ticks(100)).abs() < 1e-9);
        // uncached: the song's own
        assert_eq!(cache.seconds(&song, 2, 1234, false), song.seconds_for_ticks(1234));
    }

    #[test]
    fn time_menu_rows() {
        let fl = time_menu(Look::Fl, Mode::Bars, 5);
        assert_eq!(fl[0], TimeMenuEntry::Header("Mode"));
        assert_eq!(fl[1], TimeMenuEntry::Mode { label: "Bar : Step : Tick".into(), mode: Mode::Bars, rate: -1, checked: true });
        assert_eq!(fl[2], TimeMenuEntry::Mode { label: "Bar : Beat : Step".into(), mode: Mode::Beats, rate: -1, checked: false });
        assert_eq!(fl[3], TimeMenuEntry::Mode { label: "Minute : Second : Centisecond".into(), mode: Mode::Clock, rate: -1, checked: false });
        assert_eq!(fl.len(), 4 + 13 + 1);
        assert_eq!(fl.last(), Some(&TimeMenuEntry::Secondary));
        assert!(matches!(&fl[4], TimeMenuEntry::Mode { rate, checked, .. } if *rate == 0 && !*checked));
        let smpte = time_menu(Look::Fl, Mode::Smpte, 5);
        assert!(matches!(&smpte[4 + 5], TimeMenuEntry::Mode { rate, checked, .. } if *rate == 5 && *checked));
        let live = time_menu(Look::Live, Mode::Beats, 0);
        assert_eq!(live.len(), 1 + 1 + 1 + 13);
        assert!(matches!(&live[1], TimeMenuEntry::Mode { checked, .. } if *checked));
        assert!(!live.contains(&TimeMenuEntry::Secondary));
    }

    #[test]
    fn song_position_math() {
        // 1000 ticks over a 100 px track: x 50 = half, snapped to 240
        assert_eq!(seek_ticks(50.0, 0.0, 100.0, 1000.0, false, 240.0), 480.0);
        assert_eq!(seek_ticks(50.0, 0.0, 100.0, 1000.0, true, 240.0), 500.0);
        assert_eq!(seek_ticks(-10.0, 0.0, 100.0, 1000.0, true, 240.0), 0.0);
        assert_eq!(seek_ticks(500.0, 0.0, 100.0, 1000.0, true, 240.0), 999.0);
        assert_eq!(wheel_seek_ticks(3840.0, 20000.0, 3840.0, 1.0, 0.0, false), Some(0.0));
        assert_eq!(wheel_seek_ticks(3840.0, 20000.0, 3840.0, -1.0, 0.0, false), Some(7680.0));
        assert_eq!(wheel_seek_ticks(3840.0, 20000.0, 3840.0, 1.0, 0.0, true), Some(7680.0));
        assert_eq!(wheel_seek_ticks(3840.0, 20000.0, 3840.0, 0.0, 0.0, false), None);
    }
}
