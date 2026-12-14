//! Port of `src/core/TextSize.h`: LYNX's text roles scaled per role (Settings › General › Text size).
//!
//! Every role takes the chosen percentage, except the two that sit in boxes of a fixed size: the transport position
//! (`Display`) and the small grid numbers (`Caption`) grow up to 125 % and stay there.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Caption = 0,
    Small = 1,
    Body = 2,
    Title = 3,
    Display = 4,
}

pub const MINIMUM: i32 = 90;
pub const MAXIMUM: i32 = 150;
pub const STANDARD: i32 = 100;
pub const CHOICES: [i32; 5] = [90, 100, 110, 125, 150];
/// caption and display stop here
pub const FIXED_BOX_LIMIT: i32 = 125;

pub fn clamp(percent: i32) -> i32 {
    percent.clamp(MINIMUM, MAXIMUM)
}

/// The percentage `role` is drawn at when the setting is `percent`.
pub fn for_role(percent: i32, role: Role) -> i32 {
    let p = clamp(percent);
    if matches!(role, Role::Caption | Role::Display) && p > FIXED_BOX_LIMIT {
        return FIXED_BOX_LIMIT;
    }
    p
}

pub fn scaled(base: f32, percent: i32, role: Role) -> f32 {
    base * for_role(percent, role) as f32 / 100.0
}

/// The saved text ("125"); anything else (an empty or broken file) is the standard size.
pub fn parse(text: &str) -> i32 {
    let mut value = 0i32;
    let mut digits = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            value = value * 10 + (ch as i32 - '0' as i32);
            digits = true;
            if value > 1000 {
                return STANDARD;
            }
        } else if matches!(ch, ' ' | '\n' | '\r' | '\t' | '%') {
            continue;
        } else {
            return STANDARD;
        }
    }
    if digits { clamp(value) } else { STANDARD }
}

/// The text roles drawn in the bold face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bold {
    Off = 0,
    Labels = 1,
    All = 2,
}

pub fn bold_for(setting: i32, role: Role) -> bool {
    if setting == Bold::All as i32 {
        return true;
    }
    setting == Bold::Labels as i32 && matches!(role, Role::Small | Role::Body)
}

/// The saved text ("1"); anything else is off.
pub fn parse_bold(text: &str) -> i32 {
    for ch in text.chars() {
        if ch == '1' || ch == '2' {
            return ch as i32 - '0' as i32;
        } else if !matches!(ch, ' ' | '\n' | '\r' | '\t') {
            return Bold::Off as i32;
        }
    }
    Bold::Off as i32
}

/// The role a font of `size` px is, from the sizes the roles have now: the nearest one, the boundary half-way between
/// two roles belongs to the lower one.
pub fn role_of(size: f32, sizes: &[f32; 5]) -> Role {
    for i in 0..4 {
        if size <= (sizes[i] + sizes[i + 1]) * 0.5 {
            return match i {
                0 => Role::Caption,
                1 => Role::Small,
                2 => Role::Body,
                _ => Role::Title,
            };
        }
    }
    Role::Display
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Bugs190irTests.inc: bugs190ir_text_size_per_role
    #[test]
    fn fixed_box_roles_stop_at_125() {
        assert_eq!(for_role(100, Role::Body), 100);
        assert_eq!(for_role(100, Role::Caption), 100);
        assert_eq!(for_role(150, Role::Body), 150);
        assert_eq!(for_role(150, Role::Small), 150);
        assert_eq!(for_role(150, Role::Title), 150);
        // the roles in boxes of a fixed size stop at 125 %
        assert_eq!(for_role(150, Role::Caption), 125);
        assert_eq!(for_role(150, Role::Display), 125);
        assert_eq!(for_role(125, Role::Display), 125);
        assert_eq!(for_role(110, Role::Display), 110);
        assert_eq!(for_role(90, Role::Caption), 90);
        assert_eq!(for_role(300, Role::Body), 150);
        assert_eq!(for_role(10, Role::Body), 90); // clamped
        assert_eq!(for_role(80, Role::Body), 90);
        assert_eq!(clamp(200), 150);
        assert!((scaled(13.0, 125, Role::Body) - 16.25).abs() < 0.001);
        assert!((scaled(20.0, 150, Role::Display) - 25.0).abs() < 0.001);
        assert!((scaled(10.0, 125, Role::Body) - 12.5).abs() < 1e-6);
        for c in CHOICES {
            assert!(c >= MINIMUM && c <= MAXIMUM);
        }
    }

    #[test]
    fn saved_text_parsing() {
        assert_eq!(parse("125"), 125);
        assert_eq!(parse("125\n"), 125);
        assert_eq!(parse(" 110% "), 110);
        assert_eq!(parse(""), 100);
        assert_eq!(parse("abc"), 100);
        assert_eq!(parse("9999"), 100);
        assert_eq!(parse("400"), 150);
        assert_eq!(parse("50"), 90);
        assert_eq!(parse("99999999"), 100);
        assert_eq!(parse_bold("1"), 1);
        assert_eq!(parse_bold("2\n"), 2);
        assert_eq!(parse_bold("2"), 2);
        assert_eq!(parse_bold("x"), 0);
        assert_eq!(parse_bold(""), 0);
        assert_eq!(parse_bold("7"), 0);
    }

    // tests/Polish190jpTests.inc: polish190jp_bold_text_per_role
    #[test]
    fn bold_text_per_role() {
        // off: nothing; labels: the small and body roles (labels, buttons, menus, lists); all: every role
        for role in [Role::Caption, Role::Small, Role::Body, Role::Title, Role::Display] {
            assert!(!bold_for(Bold::Off as i32, role));
            assert!(bold_for(Bold::All as i32, role));
            assert_eq!(bold_for(Bold::Labels as i32, role), role == Role::Small || role == Role::Body);
        }
    }

    #[test]
    fn role_of_boundaries() {
        let sizes = [11.0, 12.0, 13.0, 15.0, 20.0];
        assert_eq!(role_of(10.0, &sizes), Role::Caption);
        assert_eq!(role_of(11.0, &sizes), Role::Caption);
        assert_eq!(role_of(11.5, &sizes), Role::Caption); // half-way belongs to the lower one
        assert_eq!(role_of(11.51, &sizes), Role::Small);
        assert_eq!(role_of(12.0, &sizes), Role::Small);
        assert_eq!(role_of(13.0, &sizes), Role::Body);
        assert_eq!(role_of(14.0, &sizes), Role::Body);
        assert_eq!(role_of(15.0, &sizes), Role::Title);
        assert_eq!(role_of(16.0, &sizes), Role::Title);
        assert_eq!(role_of(18.0, &sizes), Role::Display);
        assert_eq!(role_of(9.0, &sizes), Role::Caption);
        assert_eq!(role_of(26.0, &sizes), Role::Display);
        // the roles at 150 %
        let mut large = [0.0f32; 5];
        for i in 0..5 {
            large[i] = scaled(sizes[i], 150, [Role::Caption, Role::Small, Role::Body, Role::Title, Role::Display][i]);
        }
        assert_eq!(role_of(large[2], &large), Role::Body);
        assert_eq!(role_of(large[3], &large), Role::Title);
    }
}
