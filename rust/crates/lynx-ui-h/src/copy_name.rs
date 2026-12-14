//! The name of a copy (Clone, Make unique...), as FL 2026 names it. Port of `core/CopyName.h`.
//!
//! The clone of "foo" is "foo #2", and a clone of that one is "foo #3", never "foo #2 #2"
//! ("foo #2" cloned while #3 and #4 exist gives "foo #5").

/// The number after the last " #" of `name` (2 or more digits allowed), or 0 when the name has no
/// such ending. Returns `(number, base)`.
pub fn copy_number(name: &str) -> (i32, &str) {
    let Some(hash) = name.rfind(" #") else { return (0, name) };
    if hash == 0 {
        return (0, name);
    }
    let digits = &name[hash + 2..];
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return (0, name);
    }
    let Ok(n) = digits.parse::<i32>() else { return (0, name) };
    if n < 1 {
        return (0, name);
    }
    (n, &name[..hash])
}

/// The copy's name: `<base> #n`, n counting on from the number `name` already ends in, the first one
/// `taken` does not hold.
pub fn next(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (number, base) = copy_number(name);
    let mut n = number.max(1) + 1;
    loop {
        let made = format!("{base} #{n}");
        if !taken(&made) {
            return made;
        }
        n += 1;
    }
}

/// "Pattern <n>": the number a pattern shows while it has no name of its own. 0 for any other name.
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

    #[test]
    fn copy_numbers() {
        assert_eq!(copy_number("foo"), (0, "foo"));
        assert_eq!(copy_number("foo #2"), (2, "foo"));
        assert_eq!(copy_number("foo #12"), (12, "foo"));
        assert_eq!(copy_number("foo #"), (0, "foo #"));
        assert_eq!(copy_number("foo #0"), (0, "foo #0"));
        assert_eq!(copy_number(" #2"), (0, " #2"));
        assert_eq!(copy_number("foo #x"), (0, "foo #x"));
    }

    #[test]
    fn next_skips_taken_names() {
        let taken = |n: &str| matches!(n, "foo #2" | "foo #3");
        assert_eq!(next("foo", taken), "foo #4");
        assert_eq!(next("foo #2", |_| false), "foo #3");
        assert_eq!(next("foo #9", |_| false), "foo #10");
        // Community190riTests.inc: an older LYNX's name goes on counting; a name with no number gets " #2"
        let none = |_: &str| false;
        assert_eq!(next("foo", none), "foo #2");
        assert_eq!(next("foo #2 #2", none), "foo #2 #3");
        assert_eq!(next("C #x", none), "C #x #2");
        assert_eq!(next("C#", none), "C# #2");
        assert_eq!(next(" #3", none), " #3 #2");
        assert_eq!(next("", none), " #2");
    }

    #[test]
    fn default_pattern_numbers() {
        assert_eq!(default_pattern_number("Pattern 1"), 1);
        assert_eq!(default_pattern_number("Pattern 12"), 12);
        assert_eq!(default_pattern_number("Pattern 0"), 0);
        assert_eq!(default_pattern_number("Pattern 1 #2"), 0);
        assert_eq!(default_pattern_number("Patterns"), 0);
        assert_eq!(default_pattern_number("Pattern 01"), 0);
        assert_eq!(default_pattern_number("Pattern "), 0);
        assert_eq!(default_pattern_number("Bass"), 0);
        assert_eq!(default_pattern_number("Pattern 1234567"), 0);
    }
}
