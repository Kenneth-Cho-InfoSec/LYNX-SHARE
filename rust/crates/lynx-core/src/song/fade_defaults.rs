//! Clip fade and crossfade defaults, and the fades a Playlist cut gives its pieces.
//! Port of `core/FadeDefaults.h` (header only).

use std::cell::RefCell;

use super::clip::{Clip, ClipKind};
use super::meter::PPQ;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    SCurve, // FL's default fade curve
    Straight, // FL's shape 1 (Clip::linear_fades)
    EqualPower, // crossfades only (Clip::fade_curve)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SplitCrossfade {
    #[default]
    None,
    Left,
    Right,
    Centred,
}

pub const MIN_MS: i32 = 1;
pub const MAX_FADE_MS: i32 = 2000;
pub const MAX_CROSSFADE_MS: i32 = 1000;

// The user's settings (Settings › Project › Clip fades and crossfades).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    pub fade_ms: i32,
    pub fade_shape: Shape,
    pub crossfade_ms: i32,
    pub crossfade_shape: Shape,
    pub imported: bool,
    pub recorded: bool,
    pub split: bool,
    pub split_crossfade: SplitCrossfade,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            fade_ms: 5,
            fade_shape: Shape::SCurve,
            crossfade_ms: 10,
            crossfade_shape: Shape::SCurve,
            imported: false,
            recorded: false,
            split: false,
            split_crossfade: SplitCrossfade::None,
        }
    }
}

impl Defaults {
    pub fn is_default(&self) -> bool {
        *self == Defaults::default()
    }
    pub fn any_on(&self) -> bool {
        self.imported || self.recorded || self.split || self.split_crossfade != SplitCrossfade::None
    }

    // "fade=5;fadeShape=0;xfade=10;xfadeShape=0;imported=0;recorded=0;split=0;splitXfade=0"
    // (empty for the default)
    pub fn to_string_opt(&self) -> String {
        if self.is_default() {
            return String::new();
        }
        format!(
            "fade={};fadeShape={};xfade={};xfadeShape={};imported={};recorded={};split={};splitXfade={}",
            self.fade_ms,
            self.fade_shape as i32,
            self.crossfade_ms,
            self.crossfade_shape as i32,
            if self.imported { 1 } else { 0 },
            if self.recorded { 1 } else { 0 },
            if self.split { 1 } else { 0 },
            self.split_crossfade as i32
        )
    }

    pub fn from_string(text: &str) -> Defaults {
        let mut d = Defaults::default();
        for part in text.split(';') {
            let Some(eq) = part.find('=') else { continue };
            let key = &part[..eq];
            let value: i32 = part[eq + 1..].trim().parse().unwrap_or(0);
            match key {
                "fade" => d.fade_ms = value.clamp(MIN_MS, MAX_FADE_MS),
                "fadeShape" => d.fade_shape = if value == 1 { Shape::Straight } else { Shape::SCurve },
                "xfade" => d.crossfade_ms = value.clamp(MIN_MS, MAX_CROSSFADE_MS),
                "xfadeShape" => d.crossfade_shape = if value == 2 { Shape::EqualPower } else { Shape::SCurve },
                "imported" => d.imported = value != 0,
                "recorded" => d.recorded = value != 0,
                "split" => d.split = value != 0,
                "splitXfade" => {
                    d.split_crossfade = match value.clamp(0, 3) {
                        1 => SplitCrossfade::Left,
                        2 => SplitCrossfade::Right,
                        3 => SplitCrossfade::Centred,
                        _ => SplitCrossfade::None,
                    }
                }
                _ => {}
            }
        }
        d
    }
}

thread_local! {
    static CURRENT: RefCell<Defaults> = const { RefCell::new(Defaults {
        fade_ms: 5,
        fade_shape: Shape::SCurve,
        crossfade_ms: 10,
        crossfade_shape: Shape::SCurve,
        imported: false,
        recorded: false,
        split: false,
        split_crossfade: SplitCrossfade::None,
    }) };
}

// The user's settings.
pub fn current() -> Defaults {
    CURRENT.with(|d| *d.borrow())
}
pub fn set_current(d: Defaults) {
    CURRENT.with(|c| *c.borrow_mut() = d);
}

pub fn shape_name(s: Shape) -> &'static str {
    match s {
        Shape::Straight => "Straight",
        Shape::EqualPower => "Equal power",
        Shape::SCurve => "S curve (FL)",
    }
}

pub fn split_crossfade_name(s: SplitCrossfade) -> &'static str {
    match s {
        SplitCrossfade::Left => "Crossfade left of the cut",
        SplitCrossfade::Right => "Crossfade right of the cut",
        SplitCrossfade::Centred => "Crossfade centred on the cut",
        SplitCrossfade::None => "No crossfade (FL)",
    }
}

pub fn ms_to_ticks(ms: i32, bpm: f64) -> i64 {
    let ticks = ms as f64 / 1000.0 * bpm.max(1.0) / 60.0 * PPQ as f64;
    (ticks.round() as i64).max(1)
}

// A side's curve: 0 the fade-in, 1 the fade-out.
pub fn set_shape(c: &mut Clip, side: i32, shape: Shape) {
    let bit: u8 = if side == 0 { 1 } else { 2 };
    c.linear_fades = if shape == Shape::Straight { c.linear_fades | bit } else { c.linear_fades & !bit };
    c.fade_curve = if shape == Shape::EqualPower { c.fade_curve | bit } else { c.fade_curve & !bit };
    if side == 0 {
        c.fade_in_tension = 0.0;
    } else {
        c.fade_out_tension = 0.0;
    }
}

// A fade in and out of `ticks` on an audio clip that has none (at most half the clip each),
// marked manual (FL's fade flags bits 0 / 1).
pub fn fade_edges(c: &mut Clip, ticks: i64, shape: Shape) {
    if c.kind != ClipKind::Audio || ticks <= 0 || c.length < 4 {
        return;
    }
    let f = ticks.min(c.length / 2);
    if c.fade_in <= 0 {
        c.fade_in = f;
        c.fl_fade_flags |= 1;
        set_shape(c, 0, shape);
    }
    if c.fade_out <= 0 {
        c.fade_out = f;
        c.fl_fade_flags |= 2;
        set_shape(c, 1, shape);
    }
}

pub fn on_imported(c: &mut Clip, bpm: f64, d: &Defaults) {
    if d.imported {
        fade_edges(c, ms_to_ticks(d.fade_ms, bpm), d.fade_shape);
    }
}
pub fn on_recorded(c: &mut Clip, bpm: f64, d: &Defaults) {
    if d.recorded {
        fade_edges(c, ms_to_ticks(d.fade_ms, bpm), d.fade_shape);
    }
}

// The fades a cut gives its pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitFades {
    pub fade: i64,
    pub fade_shape: Shape,
    pub crossfade: i64,
    pub crossfade_shape: Shape,
    pub r#where: SplitCrossfade,
}

impl Default for SplitFades {
    fn default() -> Self {
        Self { fade: 0, fade_shape: Shape::SCurve, crossfade: 0, crossfade_shape: Shape::SCurve, r#where: SplitCrossfade::None }
    }
}

thread_local! {
    static ACTIVE_SPLIT: RefCell<Option<SplitFades>> = const { RefCell::new(None) };
}

// The settings of the cut gesture running now, if any.
pub fn active_split() -> Option<SplitFades> {
    ACTIVE_SPLIT.with(|a| *a.borrow())
}

// Open while a Playlist cut gesture runs: splitClip gives the pieces the fades.
pub struct SplitScope {
    fades: SplitFades,
    previous: Option<SplitFades>,
    open: bool,
}

impl SplitScope {
    pub fn new(bpm: f64, d: &Defaults) -> Self {
        let mut scope = Self { fades: SplitFades::default(), previous: None, open: false };
        if !d.split && d.split_crossfade == SplitCrossfade::None {
            return scope;
        }
        scope.fades.fade = if d.split { ms_to_ticks(d.fade_ms, bpm) } else { 0 };
        scope.fades.fade_shape = d.fade_shape;
        scope.fades.crossfade = if d.split_crossfade != SplitCrossfade::None { ms_to_ticks(d.crossfade_ms, bpm) } else { 0 };
        scope.fades.crossfade_shape = d.crossfade_shape;
        scope.fades.r#where = d.split_crossfade;
        ACTIVE_SPLIT.with(|a| {
            let mut a = a.borrow_mut();
            scope.previous = *a;
            *a = Some(scope.fades);
        });
        scope.open = true;
        scope
    }
}

impl Drop for SplitScope {
    fn drop(&mut self) {
        if self.open {
            let previous = self.previous;
            ACTIVE_SPLIT.with(|a| *a.borrow_mut() = previous);
        }
    }
}

// splitClip's last step: the fades, then the crossfade (a crossfade needs audio on the other
// side; a reversed clip gets the fades only).
pub fn apply_split(left: &mut Clip, right: &mut Clip, f: &SplitFades) {
    if left.kind != ClipKind::Audio {
        return;
    }
    if f.fade > 0 {
        left.fade_out = (f.fade.min(left.length - left.fade_in)).max(0);
        right.fade_in = (f.fade.min(right.length - right.fade_out)).max(0);
        if left.fade_out > 0 {
            left.fl_fade_flags |= 2;
            set_shape(left, 1, f.fade_shape);
        }
        if right.fade_in > 0 {
            right.fl_fade_flags |= 1;
            set_shape(right, 0, f.fade_shape);
        }
    }
    if f.crossfade <= 0 || f.r#where == SplitCrossfade::None || left.reversed {
        return;
    }
    let room = (left.length - left.fade_in).min(right.length - right.fade_out) - 1;
    let x = f.crossfade.min(room);
    if x <= 0 {
        return;
    }
    // the right piece starts earlier
    let before = match f.r#where {
        SplitCrossfade::Left => x,
        SplitCrossfade::Right => 0,
        _ => x / 2,
    };
    let after = x - before; // the left piece goes on
    right.start -= before;
    right.offset -= before;
    right.length += before;
    left.length += after;
    left.fade_out = x;
    right.fade_in = x;
    left.fl_fade_flags |= 2;
    right.fl_fade_flags |= 1;
    set_shape(left, 1, f.crossfade_shape);
    set_shape(right, 0, f.crossfade_shape);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio_clip(length: i64) -> Clip {
        Clip { kind: ClipKind::Audio, length, ..Default::default() }
    }

    #[test]
    fn settings_text_round_trips() {
        let d = Defaults::default();
        assert!(d.is_default());
        assert!(!d.any_on());
        assert_eq!(d.to_string_opt(), "");
        let mut d = d;
        d.fade_ms = 25;
        d.fade_shape = Shape::Straight;
        d.crossfade_ms = 40;
        d.crossfade_shape = Shape::EqualPower;
        d.imported = true;
        d.recorded = true;
        d.split = true;
        d.split_crossfade = SplitCrossfade::Centred;
        d.fade_ms = 25;
        assert!(d.any_on());
        let back = Defaults::from_string(&d.to_string_opt());
        assert_eq!(back, d);
        // clamped and unknown keys ignored
        let c = Defaults::from_string("fade=0;xfade=99999;splitXfade=9;nope=4");
        assert_eq!(c.fade_ms, MIN_MS);
        assert_eq!(c.crossfade_ms, MAX_CROSSFADE_MS);
        assert_eq!(c.split_crossfade, SplitCrossfade::Centred);
    }

    #[test]
    fn shapes_set_the_fade_bits() {
        let mut c = audio_clip(1000);
        set_shape(&mut c, 0, Shape::Straight);
        assert_eq!(c.linear_fades & 1, 1);
        set_shape(&mut c, 1, Shape::EqualPower);
        assert_eq!(c.fade_curve & 2, 2);
        assert_eq!(c.linear_fades & 2, 0);
        set_shape(&mut c, 0, Shape::SCurve);
        assert_eq!(c.linear_fades & 1, 0);
    }

    #[test]
    fn imported_fades_follow_the_switch() {
        let mut c = audio_clip(1000);
        on_imported(&mut c, 120.0, &Defaults::default());
        assert_eq!(c.fade_in, 0);
        let d = Defaults { imported: true, ..Default::default() };
        on_imported(&mut c, 120.0, &d);
        assert!(c.fade_in > 0);
        assert_eq!(c.fade_in, c.fade_out);
        assert_eq!(c.fl_fade_flags & 3, 3);
        // a clip too short for two fades is left alone
        let mut short = audio_clip(3);
        on_imported(&mut short, 120.0, &d);
        assert_eq!(short.fade_in, 0);
        // an existing fade is kept
        let mut with = audio_clip(1000);
        with.fade_in = 7;
        on_imported(&mut with, 120.0, &d);
        assert_eq!(with.fade_in, 7);
    }

    #[test]
    fn a_split_scope_sets_and_restores_the_active_fades() {
        assert_eq!(active_split(), None);
        let d = Defaults { split: true, split_crossfade: SplitCrossfade::Left, ..Default::default() };
        {
            let _scope = SplitScope::new(120.0, &d);
            let f = active_split().unwrap();
            assert!(f.fade > 0 && f.crossfade > 0);
            assert_eq!(f.r#where, SplitCrossfade::Left);
        }
        assert_eq!(active_split(), None);
        // nothing switched on: no scope
        let _none = SplitScope::new(120.0, &Defaults::default());
        assert_eq!(active_split(), None);
    }

    #[test]
    fn a_split_crossfade_overlaps_the_pieces() {
        let mut left = audio_clip(1000);
        let mut right = Clip { start: 1000, offset: 1000, ..audio_clip(1000) };
        let f = SplitFades { fade: 100, crossfade: 200, r#where: SplitCrossfade::Centred, ..Default::default() };
        apply_split(&mut left, &mut right, &f);
        assert_eq!(left.fade_out, 200);
        assert_eq!(right.fade_in, 200);
        assert_eq!(left.length, 1000 + 100);
        assert_eq!(right.start, 900);
        assert_eq!(right.length, 1100);
        // a pattern clip gets nothing
        let mut pl = Clip::default();
        let mut pr = Clip::default();
        apply_split(&mut pl, &mut pr, &f);
        assert_eq!(pl, Clip::default());
    }
}
