//! File › Export › "Master..." (round 168e), LYNX's own version: the render mastered on this
//! computer instead of an online service. Port of the pure surface of `core/Mastering.{h,cpp}`
//! (`targets`, `Settings`); `process` / `measure` need the loudness meter and the Apex Limiter
//! (other crates).

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub target_lufs: f64, // integrated loudness of the result
    pub ceiling_db: f64,  // true-peak ceiling (dBTP)
}

impl Default for Settings {
    fn default() -> Self {
        Self { target_lufs: -14.0, ceiling_db: -1.0 }
    }
}

// The targets offered (LUFS), loudest first.
pub fn targets() -> &'static [f64] {
    &[-9.0, -11.0, -14.0, -16.0, -23.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    // rea168e_mastering (the targets line; process / measure are another slice)
    #[test]
    fn mastering_targets() {
        assert!(targets().len() == 5 && targets()[2] == -14.0);
        assert_eq!(Settings::default().target_lufs, -14.0);
        assert_eq!(Settings::default().ceiling_db, -1.0);
    }
}
