//! Port of `src/core/PastePlace.h`: where Ctrl+V puts the clipboard's notes or clips, per layout.
//!
//! Pattern layout follows FL: the time selection (else the last ruler click) when in view, else
//! the bar line nearest the view's left edge, and a paste exactly onto the source moves one grid
//! step right. Clip-launch uses Live's insert marker (the selection start or song position), Simple
//! uses the playhead. With no place known, everything stays where it was copied from.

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

pub const fn rule_for(style: Style) -> Rule {
    match style {
        Style::ClipLaunch => Rule::LiveInsert,
        Style::Simple => Rule::Playhead,
        Style::Pattern => Rule::FlView,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    pub start: i64,
    pub length: i64,
}

impl Bar {
    pub const fn new(start: i64, length: i64) -> Self {
        Self { start, length }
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

pub const fn in_view(w: &Where, tick: i64) -> bool {
    tick >= 0 && tick >= w.view_from && tick < w.view_to
}

/// An anchor at the very start does not count: FL keeps "no time selection" as 0..0.
pub const fn anchor_in_view(w: &Where, tick: i64) -> bool {
    tick > 0 && in_view(w, tick)
}

/// The bar line nearest `tick` (FL's choice: past half the bar, the next).
pub fn nearest_bar_line<F: Fn(i64) -> Bar>(tick: i64, bar_at: F) -> i64 {
    let bar = bar_at(tick.max(0));
    if tick - bar.start > bar.length / 2 {
        bar.start + bar.length
    } else {
        bar.start
    }
}

pub fn fl_start<F: Fn(i64) -> Bar>(w: &Where, bar_at: F) -> i64 {
    let mut target;
    if anchor_in_view(w, w.selection) {
        target = w.selection;
    } else if anchor_in_view(w, w.ruler_mark) {
        target = w.ruler_mark;
    } else {
        let source = bar_at(w.first.max(0));
        target = nearest_bar_line(w.view_from, &bar_at) + (w.first - source.start);
    }
    if target == w.first {
        target += w.grid;
    }
    target
}

/// The tick the clipboard's earliest item moves to under `rule`.
pub fn start<F: Fn(i64) -> Bar>(rule: Rule, w: &Where, bar_at: F) -> i64 {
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

impl UniformBars {
    pub const fn new(length: i64) -> Self {
        Self { length }
    }
}

impl Default for UniformBars {
    fn default() -> Self {
        Self { length: 1 }
    }
}

impl UniformBars {
    pub fn bar(&self, tick: i64) -> Bar {
        let n = tick.max(0) / self.length;
        Bar::new(n * self.length, self.length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190mqTests.inc
    #[test]
    fn issues190mq_paste_layout_rules() {
        assert_eq!(rule_for(Style::Pattern), Rule::FlView);
        assert_eq!(rule_for(Style::ClipLaunch), Rule::LiveInsert);
        assert_eq!(rule_for(Style::Simple), Rule::Playhead);

        let bars = UniformBars::new(384);
        let mut w = Where { first: 2 * 384 + 96, view_from: 20 * 384, view_to: 30 * 384, ..Default::default() };
        // Live: the time selection's start, else the insert marker (the song position), else in place
        w.position = 5 * 384 + 10;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.bar(t)), 5 * 384 + 10);
        w.selection = 7 * 384;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.bar(t)), 7 * 384);
        // BandLab: the playhead, whatever the selection
        assert_eq!(start(Rule::Playhead, &w, |t| bars.bar(t)), 5 * 384 + 10);
        w.position = -1;
        w.selection = -1;
        assert_eq!(start(Rule::LiveInsert, &w, |t| bars.bar(t)), w.first);
        assert_eq!(start(Rule::Playhead, &w, |t| bars.bar(t)), w.first);
    }

    #[test]
    fn issues190mq_fl_paste_rule_matches_the_capture() {
        let (bar, beat, step) = (3840, 960, 240);
        let bars = UniformBars::new(bar);
        let at = |t| bars.bar(t);
        let mut w = Where { first: 2 * beat + step, grid: step, ..Default::default() };
        // f28 / f04: view from bar 1, no anchor: onto itself, so one grid step later
        w.view_from = 0;
        w.view_to = 3 * bar;
        assert_eq!(start(Rule::FlView, &w, at), w.first + step);
        // f20: left edge bar 3 + 0.63 beats -> bar 3 + 2.25 beats
        w.view_from = 2 * bar + 630 * beat / 1000;
        w.view_to = w.view_from + 2 * bar;
        assert_eq!(start(Rule::FlView, &w, at), 2 * bar + 2 * beat + step);
        // f23: left edge bar 3 + 2.03 beats -> the nearest bar line, bar 4
        w.view_from = 2 * bar + 2030 * beat / 1000;
        w.view_to = w.view_from + 2 * bar;
        assert_eq!(start(Rule::FlView, &w, at), 3 * bar + 2 * beat + step);
        // f18: left edge bar 2 + 2.93 beats -> bar 3
        w.view_from = bar + 2930 * beat / 1000;
        assert_eq!(start(Rule::FlView, &w, at), 2 * bar + 2 * beat + step);
        // f13 / f16: a ruler click in view is the anchor
        w.view_from = 4 * bar;
        w.view_to = 7 * bar;
        w.ruler_mark = 5 * bar + 2 * beat;
        assert_eq!(start(Rule::FlView, &w, at), 5 * bar + 2 * beat);
        // f18: the anchor out of view does not count
        w.view_to = 5 * bar;
        assert_eq!(start(Rule::FlView, &w, at), 4 * bar + 2 * beat + step);
        // f25 / p10: a time selection in view wins; p17: out of view, the view rule
        w.view_to = 7 * bar;
        w.selection = 6 * bar + beat;
        assert_eq!(start(Rule::FlView, &w, at), 6 * bar + beat);
        w.view_from = 7 * bar;
        w.view_to = 9 * bar;
        assert_eq!(start(Rule::FlView, &w, at), 7 * bar + 2 * beat + step);
        // an anchor at the very start is none
        let at_start = Where { first: 2 * beat + step, view_to: 3 * bar, selection: 0, ruler_mark: 0, grid: step, ..Default::default() };
        assert_eq!(start(Rule::FlView, &at_start, at), 2 * beat + 2 * step);
        // the anchor exactly on the source: moved a grid step too
        let same = Where { first: 2 * beat, view_to: bar, ruler_mark: 2 * beat, grid: step, ..Default::default() };
        assert_eq!(start(Rule::FlView, &same, at), 2 * beat + step);
    }

    #[test]
    fn issues190mq_fl_paste_bar_lines_follow_time_signatures() {
        // bars of 3 beats then of 4 (a signature change at tick 2880)
        let bar_at = |t: i64| {
            if t < 2880 {
                Bar::new(t / 2880 * 2880, 2880)
            } else {
                Bar::new(2880 + (t - 2880) / 3840 * 3840, 3840)
            }
        };
        assert_eq!(nearest_bar_line(2880 + 100, bar_at), 2880);
        assert_eq!(nearest_bar_line(2880 + 2000, bar_at), 2880 + 3840);
        assert_eq!(nearest_bar_line(1000, bar_at), 0);
        assert_eq!(nearest_bar_line(1500, bar_at), 2880);
        let w = Where { first: 960, view_from: 2880 + 3840 * 3, view_to: 2880 + 3840 * 3 + 3840 * 4, ..Default::default() };
        assert_eq!(start(Rule::FlView, &w, bar_at), 2880 + 3840 * 3 + 960);
    }
}
