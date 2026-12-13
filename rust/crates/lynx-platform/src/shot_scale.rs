//! Port of `src/core/ShotScale.h` and the non-drawing part of `src/ui/ShotScale.h`: the pixel scale of the headless
//! picture routes and their file suffix. `--shot-scale` / `LYNX_SHOT_SCALE` / `LYNX_PARITYSHOT_SCALE`, and
//! `--shot-suffix` / `LYNX_SHOT_SUFFIX`.
//!
//! The C++ returns 0 from `parse` for unreadable text; [`parse`] does the same so the callers' "not given" stays one
//! value. Drawing the picture at the scale is the host's JUCE call.

pub const MIN_SCALE: f32 = 1.0;
pub const MAX_SCALE: f32 = 4.0;

/// "2", "1.5", "2x", "200%", " 3 " -> the scale (1..4); empty or unreadable text -> 0 (not given).
pub fn parse(text: &str) -> f32 {
    let mut t = text.trim();
    if t.is_empty() {
        return 0.0;
    }
    let mut percent = false;
    if let Some(rest) = t.strip_suffix('%') {
        percent = true;
        t = rest;
    } else if let Some(rest) = t.strip_suffix(['x', 'X']) {
        t = rest;
    }
    if t.is_empty() {
        return 0.0;
    }
    // strtod takes a prefix; the C++ requires the whole text to be consumed
    let mut chars = t.char_indices();
    let start = match chars.next() {
        Some((_, c)) if c.is_ascii_digit() || c == '.' || c == '+' || c == '-' => 0,
        _ => return 0.0,
    };
    let mut end = start;
    for (i, c) in t.char_indices() {
        if c.is_ascii_digit() || c == '.' || ((c == '+' || c == '-') && i == 0) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    if end == start {
        return 0.0;
    }
    let Ok(value) = t[..end].parse::<f64>() else { return 0.0 };
    if t[end..].chars().next().is_some() || !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let scale = if percent { value / 100.0 } else { value } as f32;
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

/// The scale in force: the argument wins, then the environment, then the parity alias, else 1. `given` tells whether
/// any of them was set (some routes change more than the pixel density when asked).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub scale: f32,
    pub given: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self { scale: 1.0, given: false }
    }
}

pub fn choose(argument: &str, environment: &str, parity_environment: &str) -> Choice {
    for text in [argument, environment, parity_environment] {
        let s = parse(text);
        if s > 0.0 {
            return Choice { scale: s, given: true };
        }
    }
    Choice::default()
}

/// "a/b/name.png" + "@2x" -> "a/b/name@2x.png" (before the extension; no extension: at the end).
pub fn with_suffix(path: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        return path.to_owned();
    }
    let slash = path.rfind(['/', '\\']);
    let dot = path.rfind('.');
    let extension = match dot {
        None => false,
        Some(d) => slash.is_none_or(|s| d > s) && Some(d) != slash.map(|s| s + 1) && d != 0,
    };
    if !extension {
        return format!("{path}{suffix}");
    }
    let d = dot.unwrap();
    format!("{}{}{}", &path[..d], suffix, &path[d..])
}

/// A size in logical pixels at the scale.
pub fn pixels(logical: i32, scale: f32) -> i32 {
    (logical as f64 * scale as f64).round() as i32
}

/// The arguments a picture route keeps: the scale and suffix given on its command line, and the resulting scale.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotArguments {
    pub argument_scale: String,
    pub suffix: String,
    pub environment_scale: String,
    pub parity_environment_scale: String,
    pub environment_suffix: String,
    /// a route's own scale for the pictures it composes (0 = none)
    pub override_scale: f32,
}

impl ShotArguments {
    /// Takes `--shot-scale <v>` and `--shot-suffix <text>` out of the arguments (so positional ones stay put).
    pub fn take_arguments(&mut self, args: &[String]) -> Vec<String> {
        let mut args = args.to_vec();
        for flag in ["--shot-scale", "--shot-suffix"] {
            if let Some(i) = args.iter().position(|a| a == flag) {
                let value = args.get(i + 1).cloned().unwrap_or_default();
                if flag == "--shot-scale" {
                    self.argument_scale = value;
                } else {
                    self.suffix = value;
                }
                let n = if i + 1 < args.len() { 2 } else { 1 };
                args.drain(i..i + n);
            }
        }
        args
    }

    pub fn choice(&self) -> Choice {
        choose(&self.argument_scale, &self.environment_scale, &self.parity_environment_scale)
    }

    pub fn scale(&self) -> f32 {
        if self.override_scale > 0.0 { self.override_scale } else { self.choice().scale }
    }

    pub fn given(&self) -> bool {
        self.choice().given
    }

    /// The file a picture route writes: the path with the suffix before its extension.
    pub fn file_name(&self, path: &str) -> String {
        let suffix = if self.suffix.is_empty() { &self.environment_suffix } else { &self.suffix };
        with_suffix(path, suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/ShotScale190biTests.inc
    #[test]
    fn s190bi_shot_scale_parse() {
        for bad in ["", "   ", "abc", "2abc", "-2", "0", "x", "nan"] {
            assert_eq!(parse(bad), 0.0, "{bad:?}");
        }
        assert_eq!(parse("1"), 1.0);
        assert_eq!(parse("1.5"), 1.5);
        assert_eq!(parse("2"), 2.0);
        assert_eq!(parse(" 3 "), 3.0);
        assert_eq!(parse("2x"), 2.0);
        assert_eq!(parse("200%"), 2.0);
        assert_eq!(parse("150%"), 1.5);
        assert_eq!(parse("0.5"), 1.0); // never below 1
        assert_eq!(parse("9"), 4.0); // at most 4
    }

    #[test]
    fn s190bi_shot_scale_default_is_unchanged() {
        let none = choose("", "", "");
        assert_eq!(none, Choice { scale: 1.0, given: false });
        assert_eq!(pixels(1600, none.scale), 1600);
        assert_eq!(pixels(900, none.scale), 900);
        let junk = choose("big", "", "");
        assert_eq!(junk, Choice { scale: 1.0, given: false });
        let one = choose("1", "", "");
        assert_eq!(one, Choice { scale: 1.0, given: true });
    }

    #[test]
    fn s190bi_shot_scale_order_and_alias() {
        assert_eq!(choose("2", "3", "1.5").scale, 2.0);
        assert_eq!(choose("", "3", "1.5").scale, 3.0);
        assert_eq!(choose("", "", "1.5").scale, 1.5);
        assert!(choose("", "", "1.5").given);
        assert_eq!(choose("junk", "2", "").scale, 2.0);
        assert_eq!(pixels(1600, 1.5), 2400);
        assert_eq!(pixels(517, 1.5), 776);
    }

    #[test]
    fn s190bi_shot_suffix() {
        assert_eq!(with_suffix("out/s-mixer.png", ""), "out/s-mixer.png");
        assert_eq!(with_suffix("out/s-mixer.png", "@2x"), "out/s-mixer@2x.png");
        assert_eq!(with_suffix("C:\\shots\\Facet EQ.png", "@2x"), "C:\\shots\\Facet EQ@2x.png");
        assert_eq!(with_suffix("out.dir/name", "@2x"), "out.dir/name@2x");
        assert_eq!(with_suffix("out/.hidden", "@2x"), "out/.hidden@2x");
        assert_eq!(with_suffix("a.b.png", "-200"), "a.b-200.png");
    }

    #[test]
    fn arguments_are_taken_out_and_kept() {
        let mut a = ShotArguments { environment_scale: "1.5".into(), environment_suffix: "@env".into(), ..ShotArguments::default() };
        let rest = a.take_arguments(&["--shot-scale".into(), "2x".into(), "out.png".into(), "--shot-suffix".into(), "@2x".into()]);
        assert_eq!(rest, vec!["out.png"]);
        assert_eq!(a.scale(), 2.0);
        assert!(a.given());
        assert_eq!(a.file_name("out/s.png"), "out/s@2x.png");
        // the flag without a value is removed too
        let mut b = ShotArguments::default();
        assert!(b.take_arguments(&["--shot-scale".into()]).is_empty());
        assert_eq!(b.argument_scale, "");
        // an override wins over the asked scale
        let c = ShotArguments { override_scale: 1.25, ..ShotArguments::default() };
        assert_eq!(c.scale(), 1.25);
    }
}
