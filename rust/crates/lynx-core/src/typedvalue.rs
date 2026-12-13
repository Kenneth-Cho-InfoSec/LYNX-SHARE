//! What a "Type in value..." box of an automation point means. Port of `core/TypedValue.h`.
//!
//! A number, read up to the first character that cannot be part of one ("25 %", "120,5" as
//! 120.5), as a percent (0..100) or, for a tempo clip, a BPM; the point's 0..1 value, clamped.
//! Nothing when no number was typed, so the dialog leaves the point as it was.

use crate::song::automation::value_from_tempo;

fn strtod_prefix(digits: &str) -> f64 {
    let mut end = digits.len();
    while end > 0 {
        if let Ok(v) = digits[..end].parse::<f64>() {
            return v;
        }
        end -= 1;
    }
    0.0
}

pub fn typed_automation_value(typed: &str, tempo: bool) -> Option<f32> {
    let mut digits = String::new();
    let start = typed.find(|c: char| !matches!(c, ' ' | '\t' | '\r' | '\n')).unwrap_or(typed.len());
    for c in typed[start..].chars() {
        if c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ',') {
            digits.push(if c == ',' { '.' } else { c });
        } else {
            break;
        }
    }
    if !digits.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let number = strtod_prefix(&digits);
    if !number.is_finite() {
        return None;
    }
    let v = if tempo { value_from_tempo(number) } else { number as f32 / 100.0 };
    Some(v.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q1b190rx_typed_automation_value() {
        assert!((typed_automation_value("25", false).unwrap() - 0.25).abs() < 1e-6);
        assert!((typed_automation_value(" 50 %", false).unwrap() - 0.5).abs() < 1e-6);
        assert!((typed_automation_value("12,5", false).unwrap() - 0.125).abs() < 1e-6);
        assert_eq!(typed_automation_value("150", false).unwrap(), 1.0);
        assert_eq!(typed_automation_value("-5", false).unwrap(), 0.0);
        assert!((typed_automation_value("120,5", true).unwrap() - value_from_tempo(120.5)).abs() < 1e-6);
        assert!(typed_automation_value("abc", false).is_none());
        assert!(typed_automation_value("", true).is_none());
        assert!(typed_automation_value("-", false).is_none());
        assert!(typed_automation_value(".", true).is_none());
        // strtod reads the longest number at the start
        assert_eq!(typed_automation_value("1.2.3", false).unwrap(), 0.012);
    }
}
