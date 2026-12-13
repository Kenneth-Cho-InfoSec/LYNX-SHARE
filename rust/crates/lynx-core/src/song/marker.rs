//! Playlist markers. Port of the `Marker` struct of `Song.h`.

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub tick: i64,
    pub name: String,
    pub numerator: i32,
    pub denominator: i32,
    pub action: i32,
    pub key_root: i32,
    pub key_fl_scale: i32,
    pub notes: String,
}

impl Marker {
    pub const NONE: i32 = 0;
    pub const MARKER_LOOP: i32 = 1;
    pub const MARKER_SKIP: i32 = 2;
    pub const MARKER_PAUSE: i32 = 3;
    pub const SONG_LOOP: i32 = 4;
    pub const START: i32 = 5;
    pub const PATTERN_LENGTH: i32 = 6;
    pub const BAR_OVERRIDE: i32 = 7;
    pub const TIME_SIGNATURE: i32 = 8;
    pub const PUNCH_IN: i32 = 9;
    pub const PUNCH_OUT: i32 = 10;
    pub const LOOP_LENGTH: i32 = 11;
    pub const KEY_SCALE: i32 = 12;
    pub const SONG_START: i32 = Self::START;

    pub fn is_signature(&self) -> bool {
        self.numerator > 0
    }
}

impl Default for Marker {
    fn default() -> Self {
        Self {
            tick: 0,
            name: String::new(),
            numerator: 0,
            denominator: 4,
            action: 0,
            key_root: 0,
            key_fl_scale: -2,
            notes: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_with_a_numerator_is_a_signature_change() {
        assert!(!Marker::default().is_signature());
        assert!(Marker { numerator: 6, denominator: 8, ..Default::default() }.is_signature());
        assert_eq!(Marker::SONG_START, Marker::START);
    }
}
