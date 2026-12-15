//! Pure layout constants and geometry helpers from `src/ui/ClipGridComponent.cpp`.
//!
//! The widget, painting and engine-facing behaviour stay in the host; this module holds the small
//! pieces that are pure layout math.

use lynx_core::layoutstyle;
use lynx_core::song::project::{FollowKind, LaunchMode, LaunchQuant};
use lynx_platform::delete_fade::RectF;

/// The clip grid's fixed layout numbers.
pub const FOOTER_HEIGHT: i32 = 30;
pub const MIN_COLUMNS: i32 = 8;
pub const MIN_ROWS: i32 = 8;
pub const ARM_WIDTH: i32 = 22;
pub const FIXED_LENGTHS: [i32; 6] = [1, 2, 4, 8, 16, 32];
pub const TEMPO_FIELD_WIDTH: i32 = 46;
pub const SIGNATURE_FIELD_WIDTH: i32 = 42;
pub const SCENE_FIELDS_WIDTH: i32 = TEMPO_FIELD_WIDTH + SIGNATURE_FIELD_WIDTH + 4;
pub const LIVE_BLINK_PERIOD_MS: i32 = 400;
pub const CLASSIC_BLINK_PHASE_MS: i32 = 150;
pub const MAP_STRIP_HEIGHT: i32 = 19;
/// The miniature's time window (beats / steps) and step count.
pub const MINIATURE_BEATS: i32 = 20;
pub const MINIATURE_STEPS: i32 = 80;
/// Live 12.4.16's launch triangle of a scene without its own tempo / signature (`#1E1E1E`).
pub const LIVE_SCENE_TRIANGLE: u32 = 0xff1e_1e1e;

/// A size of the grid in round 181a's classic look and in Live's (round 190ig, CL-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookMetric {
    pub classic: i32,
    pub live: i32,
}

impl LookMetric {
    pub const fn get(self, live_look: bool) -> i32 {
        if live_look { self.live } else { self.classic }
    }
}

pub const HEADER_HEIGHT: LookMetric = LookMetric { classic: 26, live: 19 };
pub const ROW_HEIGHT: LookMetric = LookMetric { classic: 24, live: 18 };
pub const COLUMN_WIDTH: LookMetric = LookMetric { classic: 104, live: 76 };
pub const LAUNCH_ZONE: LookMetric = LookMetric { classic: 20, live: 17 };
pub const STATUS_HEIGHT: LookMetric = LookMetric { classic: 22, live: 19 };

/// Whether the grid uses the Live look (`!classic_look && style == ClipLaunch`).
pub const fn live_look(classic_look: bool, is_clip_launch_style: bool) -> bool {
    !classic_look && is_clip_launch_style
}

/// Same as `live_look`, reading `lynx_core::layoutstyle::current()`.
pub fn live_look_current(classic_look: bool) -> bool {
    live_look(classic_look, layoutstyle::current() == layoutstyle::Style::ClipLaunch)
}

/// Scene column base width (Live's 84 px cells + 2 px separator vs classic 128 px).
pub const fn scene_base_width(live_look: bool) -> i32 {
    if live_look { 86 } else { 128 }
}

/// Total scene column width including the optional tempo/signature fields.
pub const fn scene_width(live_look: bool, scene_fields_on: bool) -> i32 {
    scene_base_width(live_look) + if scene_fields_on { SCENE_FIELDS_WIDTH } else { 0 }
}

/// Blink phase counter compared by repaint hashes.
/// Classic look: 150 ms ticks; Live look: 30 Hz (33 ms ticks), or 0 when motion is disabled.
pub const fn blink_phase(live_look: bool, motion_enabled: bool, now_ms: u32) -> u32 {
    if !live_look {
        now_ms / CLASSIC_BLINK_PHASE_MS as u32
    } else if !motion_enabled {
        0
    } else {
        now_ms / 33
    }
}

/// Waiting-launch/stop pulse level in `0.0..=1.0`.
/// `snapshot_phase`: `Some(1)` -> `0.655`, `Some(0)` -> `0.16`, `None` -> clock-driven (or `0.655` when motion is off).
pub fn live_pulse(snapshot_phase: Option<i32>, motion_enabled: bool, now_ms: u32) -> f32 {
    if let Some(p) = snapshot_phase.filter(|&p| p >= 0) {
        return if p == 1 { 0.655 } else { 0.16 };
    }
    if !motion_enabled {
        return 0.655;
    }
    let phase = (now_ms % LIVE_BLINK_PERIOD_MS as u32) as f64 / LIVE_BLINK_PERIOD_MS as f64;
    (0.5 - 0.5 * (std::f64::consts::TAU * phase).cos()) as f32
}

pub const QUANT_NAMES: &[(LaunchQuant, &str)] = &[
    (LaunchQuant::Global, "Global"),
    (LaunchQuant::None, "None"),
    (LaunchQuant::Bars8, "8 bars"),
    (LaunchQuant::Bars4, "4 bars"),
    (LaunchQuant::Bars2, "2 bars"),
    (LaunchQuant::Bar, "1 bar"),
    (LaunchQuant::Half, "1/2"),
    (LaunchQuant::HalfTriplet, "1/2T"),
    (LaunchQuant::Quarter, "1/4"),
    (LaunchQuant::QuarterTriplet, "1/4T"),
    (LaunchQuant::Eighth, "1/8"),
    (LaunchQuant::EighthTriplet, "1/8T"),
    (LaunchQuant::Sixteenth, "1/16"),
    (LaunchQuant::SixteenthTriplet, "1/16T"),
    (LaunchQuant::ThirtySecond, "1/32"),
];

pub const MODE_NAMES: &[(LaunchMode, &str)] = &[
    (LaunchMode::Trigger, "Trigger"),
    (LaunchMode::Gate, "Gate"),
    (LaunchMode::Toggle, "Toggle"),
    (LaunchMode::Repeat, "Repeat"),
];

pub const FOLLOW_NAMES: &[(FollowKind, &str)] = &[
    (FollowKind::None, "No action"),
    (FollowKind::Stop, "Stop"),
    (FollowKind::PlayAgain, "Play again"),
    (FollowKind::Previous, "Previous"),
    (FollowKind::Next, "Next"),
    (FollowKind::First, "First"),
    (FollowKind::Last, "Last"),
    (FollowKind::Any, "Any"),
    (FollowKind::Other, "Other"),
];

pub fn quant_name(q: LaunchQuant) -> &'static str {
    QUANT_NAMES.iter().find(|&&(k, _)| k == q).map(|&(_, s)| s).unwrap_or("")
}

pub fn mode_name(m: LaunchMode) -> &'static str {
    MODE_NAMES.iter().find(|&&(k, _)| k == m).map(|&(_, s)| s).unwrap_or("")
}

pub fn follow_name(k: FollowKind) -> &'static str {
    FOLLOW_NAMES.iter().find(|&&(fk, _)| fk == k).map(|&(_, s)| s).unwrap_or("")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectI {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn centre_x(self) -> i32 {
        self.x + self.w / 2
    }

    pub const fn with_width(self, w: i32) -> Self {
        Self { w, ..self }
    }

    /// JUCE's `reduced (dx, dy)`: both sides in, so the size loses twice the amount.
    pub const fn reduced(self, dx: i32, dy: i32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, w: self.w - 2 * dx, h: self.h - 2 * dy }
    }

    pub const fn with_trimmed_top(self, n: i32) -> Self {
        Self { y: self.y + n, h: self.h - n, ..self }
    }

    pub const fn with_trimmed_bottom(self, n: i32) -> Self {
        Self { h: self.h - n, ..self }
    }

    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// The scene cell's fields: `1` = tempo, `2`/`3` = the time signature (both parts share one box).
/// `r` is the scene cell; the boxes sit at its right edge.
pub fn scene_field_box(r: RectI, field: i32) -> RectI {
    let right = r.right() - 3;
    if field >= 2 {
        RectI::new(right - SIGNATURE_FIELD_WIDTH, r.y, SIGNATURE_FIELD_WIDTH, r.h)
    } else {
        RectI::new(
            right - SIGNATURE_FIELD_WIDTH - 2 - TEMPO_FIELD_WIDTH,
            r.y,
            TEMPO_FIELD_WIDTH,
            r.h,
        )
    }
}

/// The field of a scene cell hit at `(px, py)`: `1` tempo, `2` numerator, `3` denominator, `0` none.
/// Mirrors `ClipGridComponent::sceneFieldAt`'s pure geometry (the caller supplies the cell rect).
pub fn scene_field_at(r: RectI, px: i32, py: i32) -> i32 {
    if scene_field_box(r, 1).contains(px, py) {
        return 1;
    }
    let sig = scene_field_box(r, 2);
    if sig.contains(px, py) {
        return if px < sig.centre_x() { 2 } else { 3 };
    }
    0
}

/// The miniature's step size in ticks (whole beats over `MINIATURE_STEPS`), at least 1.
/// The C++ takes the song but uses only the constant PPQ; pass `ppq` explicitly.
pub fn miniature_step_ticks(ppq: i64) -> i64 {
    (MINIATURE_BEATS as i64 * ppq / MINIATURE_STEPS as i64).max(1)
}

/// The launch zone of a slot whose left edge is `x`: Live's 16 px zone, the 1 px divider after it.
/// Returns the play triangle as a float rect (x, y, w, h).
pub fn live_triangle(cell_x: i32, cell_y: i32, cell_w: i32, cell_h: i32) -> RectF {
    let _ = cell_w;
    RectF {
        x: cell_x as f32 + 4.0,
        y: cell_y as f32 + cell_h as f32 * 0.5 - 4.5,
        w: 7.5,
        h: 9.0,
    }
}

/// FNV-style mix used by ClipGrid/Tracker paint-state hashes (`mixBits`).
pub fn mix_bits(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(1_099_511_628_211)
}

/// The raw bits of an `f32` as a u64 (`bitsOf`), for paint-state hashing.
pub fn bits_of_f32(v: f32) -> u64 {
    v.to_bits() as u64
}

/// The raw bits of an `f64` as a u64 (`bitsOf`), for paint-state hashing.
pub fn bits_of_f64(v: f64) -> u64 {
    v.to_bits()
}

/// A playing one-shot clip's (Loop off) time left in seconds at the song's tempo; -1.0 when not one
/// (`ClipGridComponent::oneShotSecondsLeft`, pure math).
pub fn one_shot_seconds_left(one_shot: bool, length_ticks: i64, ppq: i64, bpm: f64, progress: f32) -> f64 {
    if !one_shot {
        return -1.0;
    }
    let bpm = bpm.max(1.0);
    let ppq = ppq.max(1) as f64;
    (1.0 - (progress.clamp(0.0, 1.0) as f64)) * (length_ticks as f64) / ppq * 60.0 / bpm
}

/// One Arrangement clip's block in the track-status miniature: the x of its start and of its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MiniatureBlock {
    pub x0: i32,
    pub x1: i32,
}

impl MiniatureBlock {
    /// The drawn width: at least one pixel.
    pub const fn width(self) -> i32 {
        let w = self.x1 - self.x0;
        if w < 1 { 1 } else { w }
    }
}

/// The Arrangement miniature of a playing track: its clips' blocks and the song position's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MiniatureView {
    pub blocks: Vec<MiniatureBlock>,
    pub line_x: i32,
}

/// The miniature's step in ticks (`miniatureStepTicks`): whole steps of 20 beats over 80.
pub fn miniature_position_step(ppq: i64) -> i64 {
    1.max(MINIATURE_BEATS as i64 * ppq / MINIATURE_STEPS as i64)
}

/// `ClipGridComponent::paintMiniature`'s geometry, without the paint: `clips` are one track's
/// unmuted clips as `(start, length)` ticks, already filtered by track (the C++ skips a clip of
/// another track, a muted one, or one with no length here too). `None` when the area is too small
/// to draw (the C++ returns before painting).
pub fn miniature_view(area: RectI, ppq: i64, position_ticks: i64, clips: &[(i64, i64)]) -> Option<MiniatureView> {
    if area.w < 4 || area.h < 4 {
        return None;
    }
    let span = MINIATURE_BEATS as f64 * ppq as f64;
    let px_per_tick = area.w as f64 / span;
    let step = miniature_position_step(ppq) as f64;
    // the position on its step, and the half view the line leaves behind it (the line stops at the middle)
    let pos = (0.0f64.max(position_ticks as f64) / step).floor() * step;
    let half = (area.w as f64 * 0.5).floor() / px_per_tick;
    let from = 0.0f64.max(pos - half);
    let to = from + span;
    let mut blocks = Vec::new();
    for &(start, length) in clips {
        if length <= 0 || (start + length) as f64 <= from || start as f64 >= to {
            continue;
        }
        let x0 = (area.x as f32 + ((0.0f64.max(start as f64 - from) * px_per_tick) as f32)).round() as i32;
        let x1 = (area.x as f32 + ((span.min((start + length) as f64 - from) * px_per_tick) as f32)).round() as i32;
        blocks.push(MiniatureBlock { x0, x1 });
    }
    let line_x = area.x + ((pos - from) * px_per_tick).round() as i32;
    Some(MiniatureView { blocks, line_x })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_source() {
        assert_eq!(FOOTER_HEIGHT, 30);
        assert_eq!(MIN_COLUMNS, 8);
        assert_eq!(MIN_ROWS, 8);
        assert_eq!(ARM_WIDTH, 22);
        assert_eq!(FIXED_LENGTHS, [1, 2, 4, 8, 16, 32]);
        assert_eq!(TEMPO_FIELD_WIDTH, 46);
        assert_eq!(SIGNATURE_FIELD_WIDTH, 42);
        assert_eq!(SCENE_FIELDS_WIDTH, 92);
        assert_eq!(LIVE_BLINK_PERIOD_MS, 400);
        assert_eq!(CLASSIC_BLINK_PHASE_MS, 150);
        assert_eq!(MAP_STRIP_HEIGHT, 19);
        assert_eq!(MINIATURE_BEATS, 20);
        assert_eq!(MINIATURE_STEPS, 80);
    }

    #[test]
    fn scene_field_boxes() {
        // A representative scene cell (x, y, w, h). The boxes sit at the right edge minus 3px.
        let r = RectI::new(0, 10, 200, 20);
        let tempo = scene_field_box(r, 1);
        let sig = scene_field_box(r, 2);
        let sig3 = scene_field_box(r, 3);
        assert_eq!(sig, sig3, "both sig parts share one box");
        // sig at the far right: right - 3 - 42 = 155
        assert_eq!(sig, RectI::new(155, 10, 42, 20));
        // tempo left of sig with a 2px gap: 155 - 2 - 46 = 107
        assert_eq!(tempo, RectI::new(107, 10, 46, 20));
        // they don't overlap and sig is right of tempo
        assert!(tempo.right() + 2 <= sig.x);
        assert_eq!(sig.right(), r.right() - 3);
    }

    #[test]
    fn scene_field_hit_test() {
        let r = RectI::new(0, 0, 200, 20);
        let tempo = scene_field_box(r, 1);
        let sig = scene_field_box(r, 2);
        assert_eq!(scene_field_at(r, tempo.x + 1, 5), 1);
        // left half of sig = numerator, right half = denominator
        assert_eq!(scene_field_at(r, sig.x + 1, 5), 2);
        assert_eq!(scene_field_at(r, sig.right() - 1, 5), 3);
        // outside
        assert_eq!(scene_field_at(r, 0, 5), 0);
        assert_eq!(scene_field_at(r, 199, 25), 0);
    }

    #[test]
    fn miniature_step_ticks_value() {
        // ppq 96 (the project constant) -> 20*96/80 = 24
        assert_eq!(miniature_step_ticks(96), 24);
        // never below 1
        assert_eq!(miniature_step_ticks(0), 1);
        assert_eq!(miniature_step_ticks(1), 1);
    }

    #[test]
    fn live_triangle_geometry() {
        let t = live_triangle(10, 20, 100, 30);
        assert_eq!(t.x, 14.0);
        assert_eq!(t.w, 7.5);
        assert_eq!(t.h, 9.0);
        // centred vertically: cell centre is 20 + 15 = 35, triangle top = 35 - 4.5 = 30.5
        assert!((t.y - 30.5).abs() < 1e-6);
    }

    #[test]
    fn look_metrics_and_scene_width() {
        assert_eq!(LIVE_SCENE_TRIANGLE, 0xff1e_1e1e);
        assert_eq!(HEADER_HEIGHT.get(false), 26);
        assert_eq!(HEADER_HEIGHT.get(true), 19);
        assert_eq!(ROW_HEIGHT.get(false), 24);
        assert_eq!(ROW_HEIGHT.get(true), 18);
        assert_eq!(COLUMN_WIDTH.get(false), 104);
        assert_eq!(COLUMN_WIDTH.get(true), 76);
        assert_eq!(LAUNCH_ZONE.get(false), 20);
        assert_eq!(LAUNCH_ZONE.get(true), 17);
        assert_eq!(STATUS_HEIGHT.get(false), 22);
        assert_eq!(STATUS_HEIGHT.get(true), 19);

        assert!(live_look(false, true));
        assert!(!live_look(true, true));
        assert!(!live_look(false, false));

        assert_eq!(scene_base_width(false), 128);
        assert_eq!(scene_base_width(true), 86);
        assert_eq!(scene_width(true, false), 86);
        assert_eq!(scene_width(true, true), 86 + SCENE_FIELDS_WIDTH);
        assert_eq!(scene_width(false, true), 128 + SCENE_FIELDS_WIDTH);
    }

    #[test]
    fn blink_and_pulse_math() {
        assert_eq!(blink_phase(false, true, 450), 3);
        assert_eq!(blink_phase(true, false, 999), 0);
        assert_eq!(blink_phase(true, true, 330), 10);

        assert!((live_pulse(Some(1), true, 0) - 0.655).abs() < 1e-6);
        assert!((live_pulse(Some(0), true, 0) - 0.16).abs() < 1e-6);
        assert!((live_pulse(None, false, 100) - 0.655).abs() < 1e-6);
        assert!((live_pulse(None, true, 0) - 0.0).abs() < 1e-6);
        assert!((live_pulse(None, true, 200) - 1.0).abs() < 1e-6);
        assert!((live_pulse(None, true, 100) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn miniature_blocks_and_playhead() {
        let area = RectI::new(10, 20, 55, 13);
        let ppq = 96;
        assert_eq!(miniature_position_step(ppq), 24);
        assert_eq!(miniature_position_step(0), 1);

        // at the start: the clips run from the area's left edge, the line sits on it
        let v = miniature_view(area, ppq, 0, &[(0, 1920), (960, 960), (1920, 100), (0, 0), (-50, 40), (-50, 100)]).unwrap();
        assert_eq!(
            v.blocks,
            vec![
                MiniatureBlock { x0: 10, x1: 65 },
                MiniatureBlock { x0: 38, x1: 65 }, // 960 ticks = 27.5 px: rounds away from zero
                MiniatureBlock { x0: 10, x1: 11 },
            ]
        ); // the clip at 1920 is past the span, the empty one has no length, the one ending at 0 is behind
        assert_eq!(v.line_x, 10);
        assert_eq!(v.blocks[0].width(), 55);

        // a step later: the same span, the line 27 px in (the half view is 942.5 ticks)
        let v = miniature_view(area, ppq, 960, &[(0, 1920)]).unwrap();
        assert_eq!(v.blocks, vec![MiniatureBlock { x0: 10, x1: 65 }]);
        assert_eq!(v.line_x, 37);

        // past the middle: the line stays at the middle, the clips scroll left
        let v = miniature_view(area, ppq, 2000, &[(0, 1920), (1000, 100)]).unwrap();
        assert_eq!(v.blocks[0], MiniatureBlock { x0: 10, x1: 35 });
        assert_eq!(v.blocks[1], MiniatureBlock { x0: 10, x1: 11 });
        assert_eq!(v.blocks[1].width(), 1);
        assert_eq!(v.line_x, 37);

        // a clip that starts exactly at the span's end is out; one that ends exactly at its start is out
        assert!(miniature_view(area, ppq, 0, &[(1920, 10)]).unwrap().blocks.is_empty());
        assert!(miniature_view(area, ppq, 0, &[(-10, 10)]).unwrap().blocks.is_empty());
        // the position never goes below zero
        assert_eq!(miniature_view(area, ppq, -5, &[]).unwrap().line_x, 10);

        // too small to draw (the C++ returns before painting)
        assert_eq!(miniature_view(RectI::new(0, 0, 3, 13), ppq, 0, &[(0, 1)]), None);
        assert_eq!(miniature_view(RectI::new(0, 0, 55, 3), ppq, 0, &[(0, 1)]), None);
    }

    #[test]
    fn launch_and_follow_name_tables() {
        assert_eq!(QUANT_NAMES.len(), 15);
        assert_eq!(MODE_NAMES.len(), 4);
        assert_eq!(FOLLOW_NAMES.len(), 9);
        for &(q, s) in QUANT_NAMES {
            assert_eq!(quant_name(q), s);
        }
        for &(m, s) in MODE_NAMES {
            assert_eq!(mode_name(m), s);
        }
        for &(k, s) in FOLLOW_NAMES {
            assert_eq!(follow_name(k), s);
        }
        assert_eq!(quant_name(LaunchQuant::Global), "Global");
        assert_eq!(quant_name(LaunchQuant::QuarterTriplet), "1/4T");
        assert_eq!(quant_name(LaunchQuant::ThirtySecond), "1/32");
        assert_eq!(mode_name(LaunchMode::Trigger), "Trigger");
        assert_eq!(mode_name(LaunchMode::Repeat), "Repeat");
        assert_eq!(follow_name(FollowKind::None), "No action");
        assert_eq!(follow_name(FollowKind::PlayAgain), "Play again");
        assert_eq!(follow_name(FollowKind::Other), "Other");
    }
}
