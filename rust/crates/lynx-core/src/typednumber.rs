//! What a typed value box reads: a number up to the first character that can't be part of one.
//! Port of `src/core/TypedNumber.h`.

pub fn typed_number(typed: &str) -> Option<f64> {
    let mut digits = String::new();
    let start = typed.find(|c: char| !matches!(c, ' ' | '\t' | '\r' | '\n')).unwrap_or(typed.len());
    for c in typed[start..].chars() {
        if c.is_ascii_digit() || c == '+' || c == '-' || c == '.' || c == ',' {
            digits.push(if c == ',' { '.' } else { c });
        } else {
            break;
        }
    }
    if !digits.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    // strtod reads the longest valid prefix
    let mut best: Option<f64> = None;
    for end in 1..=digits.len() {
        if !digits.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = digits[..end].parse::<f64>() {
            best = Some(v);
        }
    }
    match best {
        Some(n) if n.is_finite() => Some(n),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q1c190rz_typed_numbers() {
        assert!(typed_number("abc").is_none());
        assert!(typed_number("").is_none());
        assert!(typed_number(" BPM").is_none());
        assert_eq!(typed_number("98.5 BPM").unwrap(), 98.5);
        assert_eq!(typed_number("120,5").unwrap(), 120.5);
        assert_eq!(typed_number(" -12 cents").unwrap(), -12.0);
        assert_eq!(typed_number("140").unwrap(), 140.0);
    }
}
