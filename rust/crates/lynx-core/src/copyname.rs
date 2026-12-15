//! The name of a copy (Clone, Make unique...), as FL 2026 names it (round 190ri): the clone of
//! "foo" is "foo #2", and a clone of that is "foo #3", never "foo #2 #2". Port of `core/CopyName.h`.

// The number after the last " #" of `name` (2 or more digits allowed), or 0 when the name has no
// such ending. `base` gets the name without that ending (the whole name when 0).
pub fn copy_number(name: &str, base: &mut String) -> i32 {
    *base = name.to_string();
    let hash = match name.rfind(" #") {
        Some(h) if h > 0 => h,
        _ => return 0,
    };
    let digits = &name[hash + 2..];
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    let n: i32 = digits.parse().unwrap_or(0);
    if n < 1 {
        return 0;
    }
    *base = name[..hash].to_string();
    n
}

// The copy's name: "<base> #n", n counting on from the number `name` already ends in, the first
// one `taken` does not hold.
pub fn next(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    let mut n = copy_number(name, &mut base).max(1) + 1;
    loop {
        let made = format!("{base} #{n}");
        if !taken(&made) {
            return made;
        }
        n += 1;
    }
}

// "Pattern <n>": the name a pattern shows while it has none of its own. Returns n, or 0 for any
// other name.
pub fn default_pattern_number(name: &str) -> i32 {
    const PREFIX: &str = "Pattern ";
    if name.len() <= PREFIX.len() || name.len() > PREFIX.len() + 6 || !name.starts_with(PREFIX) {
        return 0;
    }
    let digits = &name[PREFIX.len()..];
    if digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    digits.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // community190ri_clone_names (the pure lines; the Song cloning is another slice)
    #[test]
    fn clone_names() {
        let none = |_: &str| false;
        assert_eq!(next("foo", none), "foo #2");
        assert_eq!(next("foo #2", none), "foo #3");
        assert_eq!(next("foo #9", none), "foo #10");
        assert_eq!(next("foo #2 #2", none), "foo #2 #3"); // (an older LYNX's name goes on counting)
        assert_eq!(next("C #x", none), "C #x #2");
        assert_eq!(next("C#", none), "C# #2");
        assert_eq!(next(" #3", none), " #3 #2");
        assert_eq!(next("", none), " #2");
        assert!(default_pattern_number("Pattern 12") == 12 && default_pattern_number("Pattern 0") == 0);
        assert!(default_pattern_number("Pattern 1 #2") == 0 && default_pattern_number("Patterns") == 0);
        assert_eq!(default_pattern_number("Pattern "), 0);
    }
}
