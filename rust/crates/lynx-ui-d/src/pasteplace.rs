//! Where Ctrl+V puts the clipboard's notes or clips, per layout. Port of `src/core/PastePlace.h`.
//!
//! - Pattern layout: FL's rule (an anchor in view, else the nearest bar line, then one grid step
//!   right when the result lands on the source).
//! - Clip-launch layout: the time selection's start, else the song position.
//! - Simple layout: the song position.
//!
//! No JUCE.

use lynx_core::layoutstyle::Style;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Pattern layout.
    FlView,
    /// Clip-launch layout.
    LiveInsert,
    /// Simple layout.
    Playhead,
}

pub fn rule_for(style: Style) -> Rule {
    match style {
        Style::ClipLaunch => Rule::LiveInsert,
        Style::Simple => Rule::Playhead,
        Style::Pattern => Rule::FlView,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub start: i64,
    pub length: i64,
}

impl Default for Bar {
    fn default() -> Self {
        Self { start: 0, length: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Where {
    /// The clipboard's earliest start (ticks).
    pub first: i64,
    pub view_from: i64,
    pub view_to: i64,
    /// The time selection's start; -1 = none.
    pub selection: i64,
    /// FL: the last single click on the ruler; -1 = none (or cleared).
    pub ruler_mark: i64,
    /// The song position (Live's insert marker / BandLab's playhead); -1 = unknown.
    pub position: i64,
    /// The snap step (FL rule 3); 0 = none.
    pub grid: i64,
}

impl Default for Where {
    fn default() -> Self {
        Self { first: 0, view_from: 0, view_to: 0, selection: -1, ruler_mark: -1, position: -1, grid: 0 }
    }
}

pub fn in_view(w: &Where, tick: i64) -> bool {
    tick >= 0 && tick >= w.view_from && tick < w.view_to
}

/// An anchor at the very start does not count: FL keeps "no time selection" as 0..0.
pub fn anchor_in_view(w: &Where, tick: i64) -> bool {
    tick > 0 && in_view(w, tick)
}

/// The bar line nearest `tick` (past half the bar, the next).
pub fn nearest_bar_line(mut tick: i64, mut bar_at: impl FnMut(i64) -> Bar) -> i64 {
    if tick < 0 {
        tick = 0;
    }
    let bar = bar_at(tick);
    if tick - bar.start > bar.length / 2 {
        bar.start + bar.length
    } else {
        bar.start
    }
}

pub fn fl_start(w: &Where, mut bar_at: impl FnMut(i64) -> Bar) -> i64 {
    let mut target = if anchor_in_view(w, w.selection) {
        w.selection
    } else if anchor_in_view(w, w.ruler_mark) {
        w.ruler_mark
    } else {
        nearest_bar_line(w.view_from, &mut bar_at)
            + (w.first - bar_at(if w.first < 0 { 0 } else { w.first }).start)
    };
    if target == w.first {
        target += w.grid;
    }
    target
}

/// The tick the clipboard's earliest item moves to under `rule`.
pub fn start(rule: Rule, w: &Where, mut bar_at: impl FnMut(i64) -> Bar) -> i64 {
    match rule {
        Rule::FlView => fl_start(w, bar_at),
        Rule::LiveInsert => {
            if w.selection >= 0 {
                w.selection
            } else if w.position >= 0 {
                w.position
            } else {
                w.first
            }
        }
        Rule::Playhead => {
            if w.position >= 0 {
                w.position
            } else {
                w.first
            }
        }
    }
}

/// Uniform bars of `length` ticks (a pattern's bars).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UniformBars {
    pub length: i64,
}

impl Default for UniformBars {
    fn default() -> Self {
        Self { length: 1 }
    }
}

impl UniformBars {
    pub fn at(&self, tick: i64) -> Bar {
        let n = if tick < 0 { 0 } else { tick / self.length };
        Bar { start: n * self.length, length: self.length }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190mqTests.inc: issues190mq_paste_layout_rules
    #[test]
    fn paste_layout_rules() {
        assert_eq!(rule_for(Style::Pattern), Rule::FlView);
        assert_eq!(rule_for(Style::ClipLaunch), Rule::LiveInsert);
        assert_eq!(rule_for(Style::Simple), Rule::Playhead);

        let bars = UniformBars { length: 384 };
        let mut w = Where { first: 2 * 384 + 96, view_from: 20 * 384, view_to: 30 * 384, ..Default::default() };
        w.position = 5 * 384 + 10;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.at(t)), 5 * 384 + 10);
        w.selection = 7 * 384;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.at(t)), 7 * 384);
        assert_eq!(start(Rule::Playhead, &w, |t| bars.at(t)), 5 * 384 + 10);
        w.position = -1;
        w.selection = -1;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.at(t)), w.first);
        assert_eq!(start(Rule::Playhead, &w, |t| bars.at(t)), w.first);
    }

    // tests/Issues190mqTests.inc: issues190mq_fl_paste_rule_matches_the_capture
    #[test]
    fn fl_paste_rule_matches_the_capture() {
        const BAR: i64 = 3840;
        const BEAT: i64 = 960;
        const STEP: i64 = 240;
        let bars = UniformBars { length: BAR };
        let mut w = Where { first: 2 * BEAT + STEP, grid: STEP, ..Default::default() };
        // f28 / f04: view from bar 1, no anchor: onto itself, so one grid step later
        w.view_from = 0;
        w.view_to = 3 * BAR;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), w.first + STEP);
        // f20: left edge bar 3 + 0.63 beats -> bar 3 + 2.25 beats
        w.view_from = 2 * BAR + 630 * BEAT / 1000;
        w.view_to = w.view_from + 2 * BAR;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 2 * BAR + 2 * BEAT + STEP);
        // f23: left edge bar 3 + 2.03 beats -> the nearest bar line, bar 4
        w.view_from = 2 * BAR + 2030 * BEAT / 1000;
        w.view_to = w.view_from + 2 * BAR;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 3 * BAR + 2 * BEAT + STEP);
        // f18: left edge bar 2 + 2.93 beats -> bar 3
        w.view_from = BAR + 2930 * BEAT / 1000;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 2 * BAR + 2 * BEAT + STEP);
        // f13 / f16: a ruler click in view is the anchor
        w.view_from = 4 * BAR;
        w.view_to = 7 * BAR;
        w.ruler_mark = 5 * BAR + 2 * BEAT;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 5 * BAR + 2 * BEAT);
        // f18: the anchor out of view does not count
        w.view_to = 5 * BAR;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 4 * BAR + 2 * BEAT + STEP);
        // f25 / p10: a time selection in view wins; p17: out of view, the view rule
        w.view_to = 7 * BAR;
        w.selection = 6 * BAR + BEAT;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 6 * BAR + BEAT);
        w.view_from = 7 * BAR;
        w.view_to = 9 * BAR;
        assert_eq!(start(Rule::FlView, &w, |t| bars.at(t)), 7 * BAR + 2 * BEAT + STEP);
        // an anchor at the very start is none
        let at_start = Where {
            first: 2 * BEAT + STEP,
            view_to: 3 * BAR,
            selection: 0,
            ruler_mark: 0,
            grid: STEP,
            ..Default::default()
        };
        assert_eq!(start(Rule::FlView, &at_start, |t| bars.at(t)), 2 * BEAT + 2 * STEP);
        // the anchor exactly on the source: moved a grid step too
        let same = Where { first: 2 * BEAT, view_to: BAR, ruler_mark: 2 * BEAT, grid: STEP, ..Default::default() };
        assert_eq!(start(Rule::FlView, &same, |t| bars.at(t)), 2 * BEAT + STEP);
    }

    // tests/Issues190mqTests.inc: issues190mq_fl_paste_bar_lines_follow_time_signatures
    #[test]
    fn fl_paste_bar_lines_follow_time_signatures() {
        let bar_at = |t: i64| {
            if t < 2880 {
                Bar { start: t / 2880 * 2880, length: 2880 }
            } else {
                Bar { start: 2880 + (t - 2880) / 3840 * 3840, length: 3840 }
            }
        };
        assert_eq!(nearest_bar_line(2880 + 100, bar_at), 2880);
        assert_eq!(nearest_bar_line(2880 + 2000, bar_at), 2880 + 3840);
        assert_eq!(nearest_bar_line(1000, bar_at), 0);
        assert_eq!(nearest_bar_line(1500, bar_at), 2880);
        let w = Where {
            first: 960,
            view_from: 2880 + 3840 * 3,
            view_to: 2880 + 3840 * 3 + 3840 * 4,
            ..Default::default()
        };
        assert_eq!(start(Rule::FlView, &w, bar_at), 2880 + 3840 * 3 + 960);
    }
}
