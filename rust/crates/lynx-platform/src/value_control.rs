//! LYNX's control contract: the value spec (range, interval, display / typed text), the drag and wheel laws and the
//! hint of a value control. Port of the pure logic of `src/ui/ValueControl.{h,cpp}`; the JUCE widgets, menus and the
//! floating value tip are host glue. The arithmetic itself lives in [`crate::value_math`] (`core/ValueMath.h`).

use crate::value_math as vm;
use lynx_core::layoutstyle::{self, Style};
use lynx_core::song::meter::UNITY_FADER;
use lynx_core::song::song::fader_gain;

/// One control's contract: its range, step and how its value is shown and typed.
#[derive(Default)]
pub struct ValueSpec {
    pub name: String,
    pub minimum: f64,
    pub maximum: f64,
    pub default_value: f64,
    /// > 0: integer-like controls (a route box).
    pub interval: f64,
    /// Drag distance that sweeps the whole range.
    pub pixels_for_range: f64,
    /// > 0: value change per wheel notch; 0 = 2 % of the range.
    pub wheel_per_notch: f64,
    /// FL's Pattern-layout wheel: the step of a notch (0 = 5 % of the range) and the share Ctrl takes.
    pub fl_wheel_step: f64,
    pub fl_wheel_fine: f64,
    /// An Alt+wheel stop between the ends (a fader's 0 dB; a digit wheel's last stop).
    pub fl_wheel_stop: Option<f64>,
    /// FL's number wheel: its drag law and its Pattern-layout wheel.
    pub digit_wheel: bool,
    /// Shown value -> text, stored value <- typed text.
    pub to_text: Option<fn(f64) -> String>,
    pub from_text: Option<fn(&str) -> Option<f64>>,
}

impl ValueSpec {
    pub fn new(name: &str, minimum: f64, maximum: f64, default_value: f64) -> Self {
        Self {
            name: name.to_string(),
            minimum,
            maximum,
            default_value,
            pixels_for_range: 150.0,
            fl_wheel_fine: 0.5,
            ..Self::default()
        }
    }

    pub fn text(&self, value: f64) -> String {
        if let Some(f) = self.to_text {
            return f(value);
        }
        number(value, if self.interval >= 1.0 { 0 } else { 3 })
    }

    pub fn parse(&self, typed: &str) -> Option<f64> {
        let value = match self.from_text {
            Some(f) => f(typed),
            None => leading_number(typed),
        }?;
        if !value.is_finite() {
            return None;
        }
        Some(vm::snap_to_interval(value.clamp(self.minimum, self.maximum), self.minimum, self.interval))
    }
}

/// A number as the controls show it: `decimals` places, trailing zeros trimmed, never "-0".
pub fn number(v: f64, decimals: i32) -> String {
    let mut s = if decimals <= 0 {
        format!("{}", v.round() as i64)
    } else {
        format!("{:.*}", decimals as usize, v)
    };
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".to_string() } else { s }
}

/// The first number in typed text (a leading sign, digits, one dot; a comma reads as a dot).
pub fn leading_number(typed: &str) -> Option<f64> {
    let t = typed.trim().replace(',', ".");
    let digits: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '+' || *c == '-' || *c == '.')
        .collect();
    if digits.is_empty() || digits.chars().all(|c| c == '+' || c == '-' || c == '.') {
        return None;
    }
    digits.parse().ok()
}

fn gain_to_db(gain: f32) -> f64 {
    20.0 * (gain as f64).log10()
}

fn db_to_gain(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

/// A utility volume (metronome, Browser preview) as "71% (-6.0 dB)".
pub fn utility_volume_text(volume: f64) -> String {
    let v = vm::clamp_utility_volume(volume);
    let gain = vm::utility_gain(v);
    let db = if gain > 0.0 {
        format!("{:.1} dB", gain_to_db(gain))
    } else {
        "-inf dB".to_string()
    };
    format!("{}% ({}{})", (v * 100.0).round() as i64, if gain > 1.0 { "+" } else { "" }, db)
}

/// 0..1 shown as a percentage.
pub fn percent_spec(name: &str, default_value: f64) -> ValueSpec {
    let mut s = ValueSpec::new(name, 0.0, 1.0, default_value);
    s.to_text = Some(|v| format!("{}%", (v * 100.0).round() as i64));
    s.from_text = Some(|t| leading_number(t).map(|v| v / 100.0));
    s
}

/// -1..1 shown as "50% left" / "Centered" / "50% right".
pub fn pan_spec(name: &str) -> ValueSpec {
    let mut s = ValueSpec::new(name, -1.0, 1.0, 0.0);
    s.fl_wheel_step = 0.06;
    s.fl_wheel_fine = 2.0 / 3.0;
    s.to_text = Some(|v| {
        let percent = (v.abs() * 100.0).round() as i64;
        if percent == 0 {
            "Centered".to_string()
        } else if v < 0.0 {
            format!("{percent}% left")
        } else {
            format!("{percent}% right")
        }
    });
    s.from_text = Some(|t| {
        let lower = t.to_lowercase();
        let mut v = leading_number(&lower);
        if v.is_none() {
            if lower.trim().starts_with('c') {
                return Some(0.0);
            }
            let digits: String = lower.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
            v = leading_number(&digits);
        }
        let mut pan = v? / 100.0;
        let trimmed = lower.trim();
        if trimmed.contains("left")
            || trimmed.contains("esq")
            || trimmed.starts_with('l')
            || trimmed.ends_with('l')
        {
            pan = -pan.abs();
        }
        Some(pan)
    });
    s
}

/// 0..1 fader shown in dB (the fader curve is `lynx_core`'s).
pub fn fader_spec(name: &str, default_value: f64) -> ValueSpec {
    let mut s = ValueSpec::new(name, 0.0, 1.0, default_value);
    s.pixels_for_range = 200.0;
    s.fl_wheel_step = 1.0 / 125.0;
    s.fl_wheel_fine = 1.0 / 3.0;
    s.fl_wheel_stop = Some(UNITY_FADER as f64);
    s.to_text = Some(|v| {
        let gain = fader_gain(v as f32);
        if gain <= 1.0e-5 {
            "-inf dB".to_string()
        } else {
            format!("{:.1} dB", gain_to_db(gain))
        }
    });
    s.from_text = Some(|t| {
        if t.trim().to_lowercase().starts_with("-inf") {
            return Some(0.0);
        }
        let db = leading_number(t)?;
        let target = db_to_gain(db);
        // invert the monotonic fader curve by bisection
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if fader_gain(mid as f32) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some((lo + hi) / 2.0)
    });
    s
}

/// A type-in parser for any display function: the value whose shown number is closest to the typed one.
pub fn inverse_of(to_text: fn(f64) -> String, minimum: f64, maximum: f64) -> impl Fn(&str) -> Option<f64> {
    move |typed: &str| {
        let wanted = leading_number(typed)?;
        let mut best = None;
        let mut best_distance = 0.0;
        const STEPS: i32 = 2000;
        for i in 0..=STEPS {
            let v = minimum + (maximum - minimum) * i as f64 / STEPS as f64;
            if let Some(shown) = leading_number(&to_text(v)) {
                let d = (shown - wanted).abs();
                if best.is_none() || d < best_distance {
                    best = Some(v);
                    best_distance = d;
                }
            }
        }
        best
    }
}

/// FL's number wheel on an integer spec: one notch = one interval, an 8 px drag per step.
pub fn digit_wheel(mut spec: ValueSpec) -> ValueSpec {
    spec.interval = spec.interval.max(1.0);
    spec.wheel_per_notch = 1.0;
    spec.digit_wheel = true;
    spec.pixels_for_range =
        vm::DIGIT_WHEEL_PIXELS * ((spec.maximum - spec.minimum) / spec.interval).max(1.0);
    spec
}

/// The modifiers a gesture holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub middle: bool,
    pub left: bool,
    pub popup: bool,
}

/// One drag gesture on a custom-painted control.
#[derive(Clone, Copy, Debug, Default)]
pub struct ValueDrag {
    start_value: f64,
    anchor_y: f64,
    scale: f64,
    digit_ctrl: bool,
    active: bool,
}

impl ValueDrag {
    pub fn begin(&mut self, value: f64, pointer_y: f64, mods: Mods) {
        self.start_value = value;
        self.anchor_y = pointer_y;
        self.scale = vm::fine_scale(mods.ctrl, mods.shift);
        self.digit_ctrl = mods.ctrl;
        self.active = true;
    }

    pub fn update(&mut self, pointer_y: f64, spec: &ValueSpec, mods: Mods) -> f64 {
        if spec.digit_wheel {
            if mods.ctrl != self.digit_ctrl {
                self.start_value = vm::digit_wheel_drag(
                    self.start_value,
                    self.anchor_y - pointer_y,
                    self.digit_ctrl,
                    spec.minimum,
                    spec.maximum,
                );
                self.anchor_y = pointer_y;
                self.digit_ctrl = mods.ctrl;
            }
            return vm::digit_wheel_drag(
                self.start_value,
                self.anchor_y - pointer_y,
                mods.ctrl,
                spec.minimum,
                spec.maximum,
            );
        }
        let now_scale = vm::fine_scale(mods.ctrl, mods.shift);
        if now_scale != self.scale {
            self.start_value = vm::drag_value_scaled(
                self.start_value,
                self.anchor_y - pointer_y,
                spec.minimum,
                spec.maximum,
                spec.pixels_for_range,
                self.scale,
            );
            self.anchor_y = pointer_y;
            self.scale = now_scale;
        }
        let v = vm::drag_value_scaled(
            self.start_value,
            self.anchor_y - pointer_y,
            spec.minimum,
            spec.maximum,
            spec.pixels_for_range,
            self.scale,
        );
        vm::snap_to_interval(v, spec.minimum, spec.interval)
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn end(&mut self) {
        self.active = false;
    }
}

/// Alt+left-click or middle-click resets a control.
pub fn is_reset_click(mods: Mods) -> bool {
    mods.middle || (mods.left && mods.alt && !mods.ctrl)
}

/// One wheel notch's delta on this platform (Linux).
pub fn wheel_notch_size() -> f64 {
    if cfg!(windows) {
        120.0 * 0.5 / 256.0
    } else if cfg!(any(target_os = "linux", target_os = "freebsd")) {
        50.0 / 256.0
    } else {
        0.12
    }
}

/// Value after a wheel move over a control (`None`: the wheel did not move, or a view keeps scrolling).
pub fn wheel_value(
    value: f64,
    delta_y: f64,
    delta_x: f64,
    reversed: bool,
    mods: Mods,
    spec: &ValueSpec,
    wheel_scrolling: bool,
) -> Option<f64> {
    let delta = if delta_y.abs() >= delta_x.abs() { delta_y } else { -delta_x };
    if delta == 0.0 || wheel_scrolling {
        return None;
    }
    let notches = (if reversed { -1.0 } else { 1.0 }) * vm::wheel_notches(delta, wheel_notch_size());
    let pattern = layoutstyle::current() == Style::Pattern;
    if spec.digit_wheel && pattern {
        return Some(vm::fl_digit_wheel_value(
            value,
            notches,
            spec.minimum,
            spec.maximum,
            spec.fl_wheel_stop,
            mods.shift,
            mods.alt,
        ));
    }
    if spec.wheel_per_notch <= 0.0 && pattern {
        return Some(vm::fl_wheel_value(
            value,
            notches,
            spec.minimum,
            spec.maximum,
            spec.fl_wheel_stop,
            if spec.fl_wheel_step > 0.0 { spec.fl_wheel_step } else { 0.05 * (spec.maximum - spec.minimum) },
            spec.fl_wheel_fine,
            vm::fl_wheel_mods(mods.ctrl, mods.shift, mods.alt),
        ));
    }
    if spec.wheel_per_notch > 0.0 {
        let step = (spec.wheel_per_notch * vm::fine_scale(mods.ctrl, mods.shift)).max(spec.interval);
        return Some((value + notches * step).clamp(spec.minimum, spec.maximum));
    }
    Some(vm::wheel_value_scaled(
        value,
        notches,
        spec.minimum,
        spec.maximum,
        vm::fine_scale(mods.ctrl, mods.shift),
        spec.interval,
    ))
}

/// What a hint strip shows for what is under the mouse.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub value: String,
    pub automatable: bool,
    pub has_menu: bool,
    pub mark: HintMark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HintMark {
    #[default]
    None,
    Warning,
    Note,
}

impl Hint {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.value.is_empty()
    }
}

/// Hint for a value control described by a spec.
pub fn value_hint(spec: &ValueSpec, value: f64, gesture: &str) -> Hint {
    Hint {
        text: if gesture.is_empty() { spec.name.clone() } else { format!("{} - {}", spec.name, gesture) },
        value: spec.text(value),
        automatable: false,
        has_menu: true,
        mark: HintMark::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_text_keeps_a_whole_number_whole() {
        assert_eq!(number(96.1953, 0), "96");
        assert_eq!(number(2.5, 0), "3");
        assert_eq!(number(1.2300, 3), "1.23");
        assert_eq!(number(-0.2, 0), "0");
        assert_eq!(number(0.0, 3), "0");
    }

    #[test]
    fn leading_number_reads_the_first_number() {
        assert_eq!(leading_number("  -12.5 dB"), Some(-12.5));
        assert_eq!(leading_number("50,5 %"), Some(50.5));
        assert_eq!(leading_number("-inf dB"), None);
        assert_eq!(leading_number("."), None);
        assert_eq!(leading_number("abc 4"), None);
    }

    #[test]
    fn percent_and_pan_text_and_parse() {
        let p = percent_spec("Volume", 0.8);
        assert_eq!(p.text(0.5), "50%");
        assert_eq!(p.parse("25%"), Some(0.25));
        assert_eq!(p.parse("200"), Some(1.0)); // clamped
        let pan = pan_spec("Pan");
        assert_eq!(pan.text(0.0), "Centered");
        assert_eq!(pan.text(-0.5), "50% left");
        assert_eq!(pan.text(0.25), "25% right");
        assert_eq!(pan.parse("50 L"), Some(-0.5));
        assert_eq!(pan.parse("50 right"), Some(0.5));
        assert_eq!(pan.parse("c"), Some(0.0));
        assert_eq!(pan.parse("esquerda 30"), Some(-0.3));
    }

    #[test]
    fn fader_text_and_parse_follow_the_curve() {
        let f = fader_spec("Fader", UNITY_FADER as f64);
        assert_eq!(f.text(0.0), "-inf dB");
        assert_eq!(f.parse("-inf"), Some(0.0));
        assert!(f.text(UNITY_FADER as f64).starts_with("0.0 dB"));
        let back = f.parse("0 dB").unwrap();
        assert!((back - UNITY_FADER as f64).abs() < 0.01);
    }

    #[test]
    fn utility_volume_text_has_percent_and_db() {
        assert_eq!(utility_volume_text(1.0), "100% (0.0 dB)");
        assert_eq!(utility_volume_text(0.0), "0% (-inf dB)");
        assert!(utility_volume_text(2.0).starts_with("125% (+"));
    }

    #[test]
    fn inverse_of_finds_the_shown_number() {
        let inverse = inverse_of(|v| format!("{}", v * 100.0), 0.0, 1.0);
        assert!((inverse("50").unwrap() - 0.5).abs() < 0.001);
        assert_eq!(inverse("nope"), None);
    }

    #[test]
    fn digit_wheel_is_integer_like() {
        let s = digit_wheel(ValueSpec::new("Track", 1.0, 10.0, 1.0));
        assert_eq!(s.interval, 1.0);
        assert!(s.digit_wheel);
        assert_eq!(s.pixels_for_range, vm::DIGIT_WHEEL_PIXELS * 9.0);
    }

    #[test]
    fn drag_is_clamped_and_fine_with_ctrl() {
        let spec = ValueSpec::new("Volume", 0.0, 1.0, 0.0);
        let mut d = ValueDrag::default();
        d.begin(0.0, 100.0, Mods::default());
        assert_eq!(d.update(25.0, &spec, Mods::default()), 0.5); // 75 px up of 150
        assert!(d.is_active());
        d.end();
        assert!(!d.is_active());
        let mut fine = ValueDrag::default();
        fine.begin(0.0, 100.0, Mods { ctrl: true, ..Mods::default() });
        assert!((fine.update(25.0, &spec, Mods { ctrl: true, ..Mods::default() }) - 0.05).abs() < 1.0e-12);
        // switching mid-drag continues from the shown value (the fine value stays, the pixels do not jump)
        assert_eq!(fine.update(25.0, &spec, Mods::default()), 0.05000000000000001);
    }

    #[test]
    fn digit_drag_moves_one_step_every_eight_pixels() {
        let spec = digit_wheel(ValueSpec::new("Track", 1.0, 10.0, 1.0));
        let mut d = ValueDrag::default();
        d.begin(5.0, 100.0, Mods::default());
        assert_eq!(d.update(92.0, &spec, Mods::default()), 6.0);
        assert_eq!(d.update(84.0, &spec, Mods::default()), 7.0);
    }

    #[test]
    fn reset_click_is_alt_left_or_middle() {
        assert!(is_reset_click(Mods { middle: true, ..Mods::default() }));
        assert!(is_reset_click(Mods { left: true, alt: true, ..Mods::default() }));
        assert!(!is_reset_click(Mods { left: true, alt: true, ctrl: true, ..Mods::default() }));
        assert!(!is_reset_click(Mods { left: true, ..Mods::default() }));
    }

    #[test]
    fn wheel_moves_by_the_spec_step() {
        let mut spec = ValueSpec::new("Volume", 0.0, 1.0, 0.0);
        spec.wheel_per_notch = 0.02;
        let v = wheel_value(0.5, wheel_notch_size(), 0.0, false, Mods::default(), &spec, false).unwrap();
        assert!((v - 0.52).abs() < 1.0e-9);
        let fine = wheel_value(0.5, wheel_notch_size(), 0.0, false, Mods { ctrl: true, ..Mods::default() }, &spec, false).unwrap();
        assert!((fine - 0.502).abs() < 1.0e-9);
        assert_eq!(wheel_value(0.5, 0.0, 0.0, false, Mods::default(), &spec, false), None);
        assert_eq!(wheel_value(0.5, 0.5, 0.0, false, Mods::default(), &spec, true), None);
    }

    #[test]
    fn hint_carries_name_and_value() {
        let h = value_hint(&percent_spec("Volume", 0.5), 0.5, "drag");
        assert_eq!(h.text, "Volume - drag");
        assert_eq!(h.value, "50%");
        assert!(h.has_menu && !h.automatable);
        assert!(!h.is_empty());
        assert!(Hint::default().is_empty());
    }
}
