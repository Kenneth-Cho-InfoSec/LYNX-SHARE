//! Port of `src/core/ValueMath.h`: the arithmetic of LYNX's control contract (how a drag, a fine drag or a wheel
//! notch changes a value, the tempo display's digit drag, and tap tempo).

pub const PPQ: i32 = 960;
pub const MIN_TEMPO: f64 = 10.0;
pub const MAX_TEMPO: f64 = 522.0;

/// Ctrl+drag / Ctrl+wheel move 10x less.
pub const FINE_FACTOR: f64 = 0.1;
/// Ctrl+Shift: 100x less.
pub const ULTRA_FINE_FACTOR: f64 = 0.01;

/// How much a drag or wheel step is scaled by the modifiers held: Ctrl = fine, Ctrl+Shift = ultra-fine.
pub fn fine_scale(ctrl: bool, shift: bool) -> f64 {
    if !ctrl {
        1.0
    } else if shift {
        ULTRA_FINE_FACTOR
    } else {
        FINE_FACTOR
    }
}

/// One wheel notch = 2% of the range.
pub const WHEEL_STEP: f64 = 1.0 / 50.0;

/// Value after dragging `pixels_up` pixels from `start`; `pixels_for_range` pixels sweep the whole range.
pub fn drag_value_scaled(start: f64, pixels_up: f64, minimum: f64, maximum: f64, pixels_for_range: f64, scale: f64) -> f64 {
    let per_pixel = (maximum - minimum) / pixels_for_range.max(1.0) * scale;
    (start + pixels_up * per_pixel).clamp(minimum, maximum)
}

pub fn drag_value(start: f64, pixels_up: f64, minimum: f64, maximum: f64, pixels_for_range: f64, fine: bool) -> f64 {
    drag_value_scaled(start, pixels_up, minimum, maximum, pixels_for_range, if fine { FINE_FACTOR } else { 1.0 })
}

/// How many wheel notches a wheel event moved (never 0 for a move).
pub fn wheel_notches(delta: f64, notch_size: f64) -> f64 {
    if delta == 0.0 {
        return 0.0;
    }
    let n = (delta.abs() / notch_size.max(1.0e-6)).round().max(1.0);
    if delta > 0.0 { n } else { -n }
}

/// Wheel steps that move a mixer slot: a mouse wheel's notch is one step; a trackpad's small deltas add up in
/// `accumulator` until one step's worth (`smooth_step`), and its inertia moves nothing.
pub fn slot_wheel_steps(accumulator: &mut f64, delta: f64, smooth: bool, inertial: bool, smooth_step: f64) -> i32 {
    if inertial || delta == 0.0 {
        return 0;
    }
    if !smooth {
        *accumulator = 0.0;
        return if delta > 0.0 { 1 } else { -1 };
    }
    if (*accumulator > 0.0) != (delta > 0.0) {
        *accumulator = 0.0; // (the direction changed)
    }
    *accumulator += delta;
    let steps = (*accumulator / smooth_step) as i32;
    *accumulator -= steps as f64 * smooth_step;
    steps
}

/// Value after `notches` wheel notches (positive = up). `interval` > 0: at least one interval per notch.
pub fn wheel_value_scaled(value: f64, notches: f64, minimum: f64, maximum: f64, scale: f64, interval: f64) -> f64 {
    let mut delta = notches * (maximum - minimum) * WHEEL_STEP * scale;
    if interval > 0.0 && delta.abs() < interval && delta != 0.0 {
        delta = if delta < 0.0 { -interval } else { interval };
    }
    (value + delta).clamp(minimum, maximum)
}

pub fn wheel_value(value: f64, notches: f64, minimum: f64, maximum: f64, fine: bool, interval: f64) -> f64 {
    wheel_value_scaled(value, notches, minimum, maximum, if fine { FINE_FACTOR } else { 1.0 }, interval)
}

/// FL's wheel on a knob or a fader: what the modifiers mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMods {
    Plain,
    Fine,
    Coarse,
    UltraFine,
    Jump,
}

pub fn fl_wheel_mods(ctrl_fine: bool, shift: bool, alt: bool) -> WheelMods {
    if alt {
        return WheelMods::Jump;
    }
    if ctrl_fine {
        return if shift { WheelMods::UltraFine } else { WheelMods::Fine };
    }
    if shift { WheelMods::Coarse } else { WheelMods::Plain }
}

/// FL's wheel value: Shift doubles the step, Ctrl takes `fine_share` of it, Alt jumps to the next stop.
pub fn fl_wheel_value(
    value: f64,
    notches: f64,
    minimum: f64,
    maximum: f64,
    mid_stop: Option<f64>,
    step: f64,
    fine_share: f64,
    mods: WheelMods,
) -> f64 {
    if notches == 0.0 || !(maximum > minimum) {
        return value;
    }
    if mods == WheelMods::Jump {
        let eps = (maximum - minimum) * 1.0e-6;
        let stops = [minimum, mid_stop.unwrap_or(minimum).clamp(minimum, maximum), maximum];
        if notches > 0.0 {
            for s in stops {
                if s > value + eps {
                    return s;
                }
            }
            return maximum;
        }
        for i in (0..3).rev() {
            if stops[i] < value - eps {
                return stops[i];
            }
        }
        return minimum;
    }
    let scale = match mods {
        WheelMods::Fine => fine_share,
        WheelMods::Coarse => 2.0,
        WheelMods::UltraFine => ULTRA_FINE_FACTOR,
        _ => 1.0,
    };
    (value + notches * step * scale).clamp(minimum, maximum)
}

/// FL's tempo display: the digit under the pointer picks the unit (1 BPM on the whole number, 0.1 on the tenths,
/// 0.01 on the hundredths, 0.001 right of them).
pub fn fl_tempo_unit_at(x_from_decimals: f64, digit_width: f64) -> f64 {
    if x_from_decimals < 0.0 {
        return 1.0;
    }
    let digit = if digit_width > 0.0 { (x_from_decimals / digit_width).floor() as i32 } else { 2 };
    if digit <= 0 {
        0.1
    } else if digit == 1 {
        0.01
    } else {
        0.001
    }
}

/// FL's tempo under the wheel: one unit of the digit under the pointer a notch, Shift two.
pub fn fl_tempo_wheel_step(unit: f64, shift: bool) -> f64 {
    unit * if shift { 2.0 } else { 1.0 }
}

/// FL's tempo drag: one unit of the pressed digit every 4 pixels (Ctrl: every 16), counted from the press and cut
/// toward zero, linear however far.
pub fn fl_tempo_drag(start_bpm: f64, pixels_up: f64, unit: f64, ctrl: bool) -> f64 {
    let units = (pixels_up / if ctrl { 16.0 } else { 4.0 }).trunc();
    (((start_bpm + units * unit) * 1000.0).round() / 1000.0).clamp(MIN_TEMPO, MAX_TEMPO)
}

pub const DIGIT_WHEEL_PIXELS: f64 = 8.0;
pub const DIGIT_WHEEL_PIXELS_FINE: f64 = 32.0;

/// Delphi's Round: half to even.
pub fn round_half_even(v: f64) -> f64 {
    let down = v.floor();
    let rest = v - down;
    if rest > 0.5 {
        return down + 1.0;
    }
    if rest < 0.5 {
        return down;
    }
    if down % 2.0 == 0.0 { down } else { down + 1.0 }
}

/// FL's number wheel: a drag moves the value one step every 8 pixels (Ctrl: 32), rounded half to even.
pub fn digit_wheel_drag(start: f64, pixels_up: f64, ctrl: bool, minimum: f64, maximum: f64) -> f64 {
    round_half_even(start + pixels_up / if ctrl { DIGIT_WHEEL_PIXELS_FINE } else { DIGIT_WHEEL_PIXELS }).clamp(minimum, maximum)
}

/// FL's number wheel under the wheel: one step a notch, Shift two, Ctrl one; Alt jumps to the next stop.
pub fn fl_digit_wheel_value(value: f64, notches: f64, minimum: f64, maximum: f64, last_stop: Option<f64>, shift: bool, alt: bool) -> f64 {
    if notches == 0.0 || !(maximum > minimum) {
        return value;
    }
    if alt {
        let top = last_stop.unwrap_or(maximum).clamp(minimum, maximum);
        if notches > 0.0 {
            return if value < top - 0.5 { top } else { value };
        }
        return if value > top + 0.5 {
            top
        } else if value > minimum + 0.5 {
            minimum
        } else {
            value
        };
    }
    (value + notches * if shift { 2.0 } else { 1.0 }).clamp(minimum, maximum)
}

/// A wheel that scrolls a view keeps scrolling it while the wheel keeps turning.
#[derive(Clone, Copy, Debug)]
pub struct WheelScrollLatch {
    pub last_scroll_ms: f64,
}

impl Default for WheelScrollLatch {
    fn default() -> Self {
        Self { last_scroll_ms: -1.0e12 }
    }
}

impl WheelScrollLatch {
    pub const HOLD_MS: f64 = 400.0;
    pub fn scrolled(&mut self, now_ms: f64) {
        self.last_scroll_ms = now_ms;
    }
    pub fn scrolling(&self, now_ms: f64) -> bool {
        now_ms >= self.last_scroll_ms && now_ms - self.last_scroll_ms < Self::HOLD_MS
    }
}

/// A wheel gesture belongs to what it started on: a gesture begins with the first wheel event after `gap_ms`
/// without any.
#[derive(Clone, Copy, Debug)]
pub struct WheelGestureLatch {
    pub last_event_ms: f64,
}

impl Default for WheelGestureLatch {
    fn default() -> Self {
        Self { last_event_ms: -1.0e12 }
    }
}

impl WheelGestureLatch {
    pub const GAP_MS: f64 = 300.0;
    pub fn begins(&mut self, now_ms: f64) -> bool {
        let starts = !(now_ms >= self.last_event_ms && now_ms - self.last_event_ms < Self::GAP_MS);
        self.last_event_ms = now_ms;
        starts
    }
}

pub fn snap_to_interval(value: f64, minimum: f64, interval: f64) -> f64 {
    if interval > 0.0 { minimum + ((value - minimum) / interval).round() * interval } else { value }
}

pub fn clamp_tempo(bpm: f64) -> f64 {
    bpm.clamp(MIN_TEMPO, MAX_TEMPO)
}

/// The tempo display dragged by its digits.
pub fn tempo_drag(start_bpm: f64, pixels_up: f64, on_decimals: bool, fine: bool) -> f64 {
    const PIXELS_PER_STEP: f64 = 4.0;
    let mut delta = if on_decimals { pixels_up * 0.01 } else { (pixels_up / PIXELS_PER_STEP).trunc() };
    if fine {
        delta = if on_decimals { pixels_up * 0.001 } else { pixels_up / PIXELS_PER_STEP * 0.1 };
    }
    let bpm = start_bpm + delta;
    let bpm = if on_decimals || fine { (bpm * 1000.0).round() / 1000.0 } else { (bpm * 100.0).round() / 100.0 };
    clamp_tempo(bpm)
}

pub fn half_tempo(bpm: f64) -> f64 {
    clamp_tempo(bpm / 2.0)
}

pub fn double_tempo(bpm: f64) -> f64 {
    clamp_tempo(bpm * 2.0)
}

/// Tap tempo: the tempo follows the average interval of the recent taps.
#[derive(Clone, Debug, Default)]
pub struct TapTempo {
    taps: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapState {
    Waiting,
    Tapping,
    Stable,
}

impl TapTempo {
    pub const RESET_MS: f64 = 2000.0;
    pub const MAX_TAPS: usize = 8;

    /// `time_ms`: a monotonic clock. Returns the tempo once there are at least two taps.
    pub fn tap(&mut self, time_ms: f64) -> Option<f64> {
        if let Some(&last) = self.taps.last() {
            if time_ms - last > Self::RESET_MS || time_ms <= last {
                self.taps.clear();
            }
        }
        self.taps.push(time_ms);
        if self.taps.len() > Self::MAX_TAPS {
            self.taps.remove(0);
        }
        if self.taps.len() < 2 {
            return None;
        }
        let interval = (self.taps.last().unwrap() - self.taps[0]) / (self.taps.len() - 1) as f64;
        Some(clamp_tempo((60000.0 / interval * 100.0).round() / 100.0))
    }

    pub fn count(&self) -> usize {
        self.taps.len()
    }

    pub fn reset(&mut self) {
        self.taps.clear();
    }

    /// Waiting for the second tap, tapping (the tempo still moves), or stable (at least four taps whose intervals
    /// all stay within 4% of their mean).
    pub fn state(&self) -> TapState {
        if self.taps.len() < 2 {
            return TapState::Waiting;
        }
        if self.taps.len() < 4 {
            return TapState::Tapping;
        }
        let mean = (self.taps.last().unwrap() - self.taps[0]) / (self.taps.len() - 1) as f64;
        for i in 1..self.taps.len() {
            if ((self.taps[i] - self.taps[i - 1]) - mean).abs() > 0.04 * mean {
                return TapState::Tapping;
            }
        }
        TapState::Stable
    }

    /// The time of the last tap (ms), or a negative value before the first.
    pub fn last_tap(&self) -> f64 {
        self.taps.last().copied().unwrap_or(-1.0)
    }
}

/// The tempo tapper's "Sync": a tap during playback puts the playhead on the nearest beat.
pub fn nearest_beat_ticks(ticks: f64) -> f64 {
    (ticks / PPQ as f64).round().max(0.0) * PPQ as f64
}

/// The tempo tapper's nudge buttons: while one is held the tempo runs `percent` faster or slower.
pub fn nudged_tempo(bpm: f64, faster: bool, percent: f64) -> f64 {
    clamp_tempo(bpm * (1.0 + (if faster { percent } else { -percent }) / 100.0))
}

pub const MAX_UTILITY_VOLUME: f64 = 1.25;

/// A utility volume knob: 0..125%, 100% = the default level; the gain follows the square of the knob.
pub fn utility_gain(volume: f64) -> f32 {
    if !volume.is_finite() {
        return 1.0;
    }
    let v = volume.clamp(0.0, MAX_UTILITY_VOLUME);
    (v * v) as f32
}

pub fn metronome_gain(volume: f64) -> f32 {
    utility_gain(volume)
}

pub fn preview_gain(volume: f64) -> f32 {
    utility_gain(volume)
}

pub fn clamp_utility_volume(volume: f64) -> f64 {
    if volume.is_finite() { volume.clamp(0.0, MAX_UTILITY_VOLUME) } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Feat132Tests.inc
    #[test]
    fn tap_tempo_states() {
        let mut taps = TapTempo::default();
        assert!(taps.state() == TapState::Waiting && taps.last_tap() < 0.0);
        assert!(taps.tap(1000.0).is_none());
        assert_eq!(taps.state(), TapState::Waiting);
        assert!(taps.tap(1500.0).is_some());
        assert_eq!(taps.tap(2000.0), Some(120.0));
        assert_eq!(taps.state(), TapState::Tapping); // three taps: still moving
        taps.tap(2500.0);
        assert!(taps.state() == TapState::Stable && taps.last_tap() == 2500.0);
        // an uneven tap (30% late) is not stable
        taps.tap(3150.0);
        assert_eq!(taps.state(), TapState::Tapping);
        // a pause longer than the reset starts over
        assert!(taps.tap(3150.0 + TapTempo::RESET_MS + 1.0).is_none() && taps.count() == 1);
    }

    #[test]
    fn tapper_sync_and_nudge() {
        assert_eq!(nearest_beat_ticks(0.0), 0.0);
        assert_eq!(nearest_beat_ticks(PPQ as f64 * 3.4), PPQ as f64 * 3.0);
        assert_eq!(nearest_beat_ticks(PPQ as f64 * 3.6), PPQ as f64 * 4.0);
        assert_eq!(nearest_beat_ticks(-50.0), 0.0);
        assert!((nudged_tempo(100.0, true, 4.0) - 104.0).abs() < 1e-9);
        assert!((nudged_tempo(100.0, false, 4.0) - 96.0).abs() < 1e-9);
        assert_eq!(nudged_tempo(MAX_TEMPO, true, 4.0), MAX_TEMPO);
    }

    #[test]
    fn utility_volumes() {
        assert_eq!(metronome_gain(1.0), 1.0);
        assert_eq!(preview_gain(1.0), 1.0); // 100% keeps the old levels
        assert_eq!(metronome_gain(0.0), 0.0);
        assert!((20.0 * (preview_gain(0.5) as f64).log10() + 12.0412).abs() < 1e-3); // 50% = -12 dB
        assert_eq!(metronome_gain(9.0), metronome_gain(MAX_UTILITY_VOLUME));
        assert!((metronome_gain(MAX_UTILITY_VOLUME) - 1.5625).abs() < 1e-6);
        assert!(clamp_utility_volume(-1.0) == 0.0 && clamp_utility_volume(f64::NAN) == 1.0 && clamp_utility_volume(0.4) == 0.4);
    }

    #[test]
    fn drag_and_wheel_maths() {
        assert_eq!(fine_scale(false, false), 1.0);
        assert_eq!(fine_scale(true, false), FINE_FACTOR);
        assert_eq!(fine_scale(true, true), ULTRA_FINE_FACTOR);
        assert_eq!(drag_value(0.0, 50.0, 0.0, 100.0, 100.0, false), 50.0);
        assert_eq!(drag_value(0.0, 50.0, 0.0, 100.0, 100.0, true), 5.0);
        assert_eq!(drag_value(90.0, 50.0, 0.0, 100.0, 100.0, false), 100.0);
        assert_eq!(wheel_notches(0.0, 0.5), 0.0);
        assert_eq!(wheel_notches(0.5, 0.5), 1.0);
        assert_eq!(wheel_notches(-1.5, 0.5), -3.0);
        assert_eq!(wheel_value(0.5, 1.0, 0.0, 1.0, false, 0.0), 0.52);
        let mut acc = 0.0;
        assert_eq!(slot_wheel_steps(&mut acc, 0.1, true, false, 0.3), 0);
        assert_eq!(slot_wheel_steps(&mut acc, 0.2, true, false, 0.3), 1);
        assert_eq!(slot_wheel_steps(&mut acc, 0.5, true, true, 0.3), 0); // inertia
        assert_eq!(slot_wheel_steps(&mut acc, -0.1, false, false, 0.3), -1);
    }

    #[test]
    fn fl_wheel_and_digit_wheel() {
        assert_eq!(fl_wheel_mods(false, false, false), WheelMods::Plain);
        assert_eq!(fl_wheel_mods(true, false, false), WheelMods::Fine);
        assert_eq!(fl_wheel_mods(false, true, false), WheelMods::Coarse);
        assert_eq!(fl_wheel_mods(true, true, false), WheelMods::UltraFine);
        assert_eq!(fl_wheel_mods(false, false, true), WheelMods::Jump);
        assert_eq!(fl_wheel_value(0.5, 1.0, 0.0, 1.0, None, 0.05, 0.5, WheelMods::Plain), 0.55);
        assert_eq!(fl_wheel_value(0.5, 1.0, 0.0, 1.0, None, 0.05, 0.5, WheelMods::Coarse), 0.6);
        assert_eq!(fl_wheel_value(0.5, 1.0, 0.0, 1.0, None, 0.05, 0.5, WheelMods::Fine), 0.525);
        assert_eq!(fl_wheel_value(0.1, 1.0, 0.0, 1.0, Some(0.7), 0.05, 0.5, WheelMods::Jump), 0.7);
        assert_eq!(fl_wheel_value(0.8, 1.0, 0.0, 1.0, Some(0.7), 0.05, 0.5, WheelMods::Jump), 1.0);
        assert_eq!(fl_wheel_value(0.8, -0.1, 0.0, 1.0, Some(0.7), 0.05, 0.5, WheelMods::Jump), 0.7);
        assert_eq!(round_half_even(15.5), 16.0);
        assert_eq!(round_half_even(14.5), 14.0);
        assert_eq!(digit_wheel_drag(16.0, -4.0, false, 0.0, 100.0), 16.0);
        assert_eq!(digit_wheel_drag(15.0, -4.0, false, 0.0, 100.0), 14.0);
        assert_eq!(fl_digit_wheel_value(10.0, 1.0, 0.0, 20.0, Some(16.0), false, true), 16.0);
        assert_eq!(fl_digit_wheel_value(16.0, 1.0, 0.0, 20.0, Some(16.0), false, true), 16.0);
    }

    #[test]
    fn tempo_maths() {
        assert_eq!(snap_to_interval(10.4, 0.0, 5.0), 10.0);
        assert_eq!(snap_to_interval(10.4, 0.0, 0.0), 10.4);
        assert_eq!(half_tempo(120.0), 60.0);
        assert_eq!(double_tempo(300.0), MAX_TEMPO);
        assert_eq!(clamp_tempo(1000.0), MAX_TEMPO);
        assert_eq!(tempo_drag(120.0, 4.0, false, false), 121.0);
        assert_eq!(fl_tempo_unit_at(-1.0, 10.0), 1.0);
        assert_eq!(fl_tempo_unit_at(5.0, 10.0), 0.1);
        assert_eq!(fl_tempo_unit_at(15.0, 10.0), 0.01);
        assert_eq!(fl_tempo_unit_at(25.0, 10.0), 0.001);
        assert_eq!(fl_tempo_wheel_step(0.1, true), 0.2);
        assert_eq!(fl_tempo_drag(130.530, -4.0, 1.0, false), 129.53);
        let mut latch = WheelScrollLatch::default();
        assert!(!latch.scrolling(0.0));
        latch.scrolled(100.0);
        assert!(latch.scrolling(200.0) && !latch.scrolling(600.0));
        let mut gesture = WheelGestureLatch::default();
        assert!(gesture.begins(0.0));
        assert!(!gesture.begins(100.0));
        assert!(gesture.begins(500.0));
    }
}
