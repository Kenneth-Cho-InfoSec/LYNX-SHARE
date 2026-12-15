//! Round 190bi: the pixel scale of the headless picture routes (--snapshot, --plugui, --pluginthumbs,
//! --flextrashot, --danceshot, --parityshot and the other *shot routes). The same layout is drawn at that many
//! pixels per logical pixel (vector and text drawn at the scale, as on a 150 % / 200 % display), so the website and
//! the README get sharp pictures on dense screens. Chosen with `--shot-scale <v>` or the environment variable
//! LYNX_SHOT_SCALE (the older LYNX_PARITYSHOT_SCALE of round 190ar still works); no option = 1, the pictures stay
//! exactly as before.
//! This part is plain C++ (no JUCE) so the core tests can check it; ui/ShotScale.h holds the drawing helpers.
//!
//! Port of `core/ShotScale.h`. The C++ used `strtod`, which also accepts "inf"/"nan"/hex floats; the finite check
//! plus the whole-string rule below keep the tested behaviour (all of ShotScale190biTests.inc) — see `parse`.`

pub const MIN_SCALE: f32 = 1.0;
pub const MAX_SCALE: f32 = 4.0;

/// "2", "1.5", "2x", "200%", " 3 " -> the scale (kept within 1..4); empty or unreadable text -> 0 (= not given)
pub fn parse(text: &str) -> f32 {
    let mut t = text.trim_matches(|c| c == ' ' || c == '\t');
    if t.is_empty() {
        return 0.0;
    }
    let mut percent = false;
    if let Some(stripped) = t.strip_suffix('%') {
        percent = true;
        t = stripped;
    } else if let Some(stripped) = t.strip_suffix(['x', 'X']) {
        t = stripped;
    }
    if t.is_empty() {
        return 0.0;
    }
    // strtod's whole-string rule: Rust's parser accepts the same decimal forms and rejects trailing junk;
    // "inf"/"nan" parse in Rust too but are not finite / not > 0, so they fall out below as in the C++.
    let Ok(value) = t.parse::<f64>() else {
        return 0.0;
    };
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let scale = (if percent { value / 100.0 } else { value }) as f32;
    if scale < MIN_SCALE {
        MIN_SCALE
    } else if scale > MAX_SCALE {
        MAX_SCALE
    } else {
        scale
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub scale: f32,
    pub given: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            scale: 1.0,
            given: false,
        }
    }
}

/// The scale in force: the argument (--shot-scale) wins, then LYNX_SHOT_SCALE, then LYNX_PARITYSHOT_SCALE, else 1.
/// `given` tells whether any of them was set (some routes change more than the pixel density when asked:
/// --pluginthumbs then draws the whole editor instead of the picker's small thumbnail)
pub fn choose(argument: &str, environment: &str, parity_environment: &str) -> Choice {
    for text in [argument, environment, parity_environment] {
        let s = parse(text);
        if s > 0.0 {
            return Choice {
                scale: s,
                given: true,
            };
        }
    }
    Choice::default()
}

/// "a/b/name.png" + "@2x" -> "a/b/name@2x.png" (the suffix goes before the extension; no extension: at the end)
pub fn with_suffix(path: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        return path.to_owned();
    }
    let slash = path.rfind(['/', '\\']);
    let dot = path.rfind('.');
    let no_extension = match (dot, slash) {
        (None, _) => true,
        (Some(d), Some(s)) => d < s || d == s + 1,
        (Some(d), None) => d == 0,
    };
    if no_extension {
        format!("{path}{suffix}")
    } else {
        let d = dot.unwrap();
        format!("{}{suffix}{}", &path[..d], &path[d..])
    }
}

/// A size in logical pixels at the scale (what the picture's width / height becomes)
pub fn pixels(logical: i32, scale: f32) -> i32 {
    (logical as f64 * scale as f64).round() as i32 // std::lround: half away from zero
}

#[cfg(test)]
mod tests {
    use super::*;

    // s190bi_shot_scale_parse (ShotScale190biTests.inc)
    #[test]
    fn shot_scale_parse() {
        assert_eq!(parse(""), 0.0);
        assert_eq!(parse("   "), 0.0);
        assert_eq!(parse("abc"), 0.0);
        assert_eq!(parse("2abc"), 0.0);
        assert_eq!(parse("-2"), 0.0);
        assert_eq!(parse("0"), 0.0);
        assert_eq!(parse("x"), 0.0);
        assert_eq!(parse("nan"), 0.0);
        assert_eq!(parse("1"), 1.0);
        assert_eq!(parse("1.5"), 1.5);
        assert_eq!(parse("2"), 2.0);
        assert_eq!(parse(" 3 "), 3.0);
        assert_eq!(parse("2x"), 2.0);
        assert_eq!(parse("200%"), 2.0);
        assert_eq!(parse("150%"), 1.5);
        assert_eq!(parse("0.5"), 1.0); // never below 1
        assert_eq!(parse("9"), 4.0); // at most 4
        assert_eq!(parse("inf"), 0.0);
        assert_eq!(parse("%"), 0.0);
        assert_eq!(parse("2X"), 2.0);
    }

    // s190bi_shot_scale_default_is_unchanged + s190bi_shot_scale_order_and_alias (ShotScale190biTests.inc)
    #[test]
    fn shot_scale_default_unchanged_and_order() {
        // nothing set: scale 1, not given -> the routes keep their old pictures
        let none = choose("", "", "");
        assert_eq!((none.scale, none.given), (1.0, false));
        assert_eq!(pixels(1600, none.scale), 1600);
        assert_eq!(pixels(900, none.scale), 900);
        // unreadable values count as not set
        let junk = choose("big", "", "");
        assert_eq!((junk.scale, junk.given), (1.0, false));
        // "1" is given (an explicit 1x picture) but the scale stays 1
        let one = choose("1", "", "");
        assert_eq!((one.scale, one.given), (1.0, true));

        assert_eq!(choose("2", "3", "1.5").scale, 2.0); // the argument wins
        assert_eq!(choose("", "3", "1.5").scale, 3.0); // then LYNX_SHOT_SCALE
        assert_eq!(choose("", "", "1.5").scale, 1.5); // then LYNX_PARITYSHOT_SCALE (round 190ar)
        assert!(choose("", "", "1.5").given);
        assert_eq!(choose("junk", "2", "").scale, 2.0); // an unreadable argument does not hide the variable
        assert_eq!(pixels(1600, 1.5), 2400);
        assert_eq!(pixels(517, 1.5), 776); // 775.5 rounds half away from zero
    }

    // s190bi_shot_suffix (ShotScale190biTests.inc)
    #[test]
    fn shot_suffix() {
        assert_eq!(with_suffix("out/s-mixer.png", ""), "out/s-mixer.png");
        assert_eq!(with_suffix("out/s-mixer.png", "@2x"), "out/s-mixer@2x.png");
        assert_eq!(with_suffix("C:\\shots\\Facet EQ.png", "@2x"), "C:\\shots\\Facet EQ@2x.png");
        assert_eq!(with_suffix("out.dir/name", "@2x"), "out.dir/name@2x");
        assert_eq!(with_suffix("out/.hidden", "@2x"), "out/.hidden@2x");
        assert_eq!(with_suffix("a.b.png", "-200"), "a.b-200.png");
        assert_eq!(with_suffix(".hidden", "@2x"), ".hidden@2x");
        assert_eq!(with_suffix("noext", "@2x"), "noext@2x");
    }
}
