//! FL's slide notes of no length. Port of `src/core/StepSlide.h`.

use super::note::Note;

pub fn is(n: &Note) -> bool {
    n.slide && n.held && n.length == 1
}

pub fn make(n: &mut Note) {
    n.length = 1;
    n.held = true;
}

pub const PILL_WIDTH: f32 = 7.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_of_no_length_is_one_tick() {
        let mut n = Note { slide: true, ..Default::default() };
        assert!(!is(&n));
        make(&mut n);
        assert!(is(&n));
        assert_eq!(n.length, 1);
        n.length = 10;
        assert!(!is(&n));
    }
}
