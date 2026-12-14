//! Port of `src/core/GrossBeatLocator.h` (round 190jd).
//!
//! Gross Beat's playback locator in FL's colours: a 1 px line whose colour cycles once per beat — cream on the
//! beat, then warm orange and dusty red by the end of the beat — with a trail of up to 3 px to its left that fades
//! with it and moves in jumps at about 21 Hz. LYNX's own playhead style stays the default; this one is an option
//! of the editor's Options menu.

use std::sync::atomic::{AtomicBool, Ordering};

static FL_STYLE: AtomicBool = AtomicBool::new(false);

/// The editor's style switch ("grossBeatFlLocator"; off = LYNX's playhead colour).
pub fn fl_style() -> bool {
    FL_STYLE.load(Ordering::Relaxed)
}

pub fn set_fl_style(on: bool) {
    FL_STYLE.store(on, Ordering::Relaxed);
}

/// How often FL's locator moves (jumps of 21–31 px every ~47 ms in the film).
pub const FL_RATE_HZ: f64 = 21.0;

/// How many colour steps a beat is drawn in (the GPU overlay caches one picture per step: a bounded set).
pub const STEPS_PER_BEAT: i32 = 16;

/// Where in the beat the locator is (0 on the beat … just under 1 at its end), from the envelope position 0..1
/// of `beats` beats.
pub fn beat_phase(position: f64, beats: i32) -> f64 {
    let b = position.clamp(0.0, 1.0) * beats as f64;
    b - b.floor()
}

/// The phase rounded down to its colour step (0 … `STEPS_PER_BEAT` - 1).
pub fn step_of(phase: f64) -> i32 {
    ((phase * STEPS_PER_BEAT as f64).floor() as i32).clamp(0, STEPS_PER_BEAT - 1)
}

/// The line's colour (0xAARRGGBB) at a phase of the beat: the measured key colours, linearly between them.
pub fn line_colour(phase: f64) -> u32 {
    const KEYS: [(f64, u32); 7] = [
        (0.00, 0xFFFCC1),
        (0.15, 0xFECE93),
        (0.35, 0xE1B179),
        (0.50, 0xCD9D65),
        (0.65, 0xB07D5E),
        (0.80, 0x8F5F5A),
        (1.00, 0x764A5A),
    ];
    let p = phase.clamp(0.0, 1.0);
    let mut k = 0usize;
    while k + 2 < KEYS.len() && p > KEYS[k + 1].0 {
        k += 1;
    }
    let t = (p - KEYS[k].0) / (KEYS[k + 1].0 - KEYS[k].0);
    let mix = |a: u32, b: u32, shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xFF) as f64;
        let cb = ((b >> shift) & 0xFF) as f64;
        ((ca + (cb - ca) * t.clamp(0.0, 1.0)).round() as u32) << shift
    };
    0xFF00_0000 | mix(KEYS[k].1, KEYS[k + 1].1, 16) | mix(KEYS[k].1, KEYS[k + 1].1, 8) | mix(KEYS[k].1, KEYS[k + 1].1, 0)
}

/// The trail's opacity `px` pixels left of the line (1 … 3) at a phase: 3 px on the beat, fading out over the
/// beat (FL: 3 px next to the cream line, 2 px on the orange, 1 px or none on the red).
pub fn trail_alpha(px: i32, phase: f64) -> f32 {
    if !(1..=3).contains(&px) {
        return 0.0;
    }
    const BASE: [f32; 3] = [0.42, 0.24, 0.10];
    let fresh = 1.0 - phase.clamp(0.0, 1.0) * 1.15; // (gone shortly before the beat's end)
    let reach = 3.0 * fresh.max(0.0); // how many pixels the trail still has
    if px as f64 > reach + 0.5 {
        return 0.0;
    }
    (BASE[(px - 1) as usize] as f64 * fresh.max(0.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    // livefix190jd_gross_beat_fl_locator_colours (tests/Livefix190jdTests.inc)
    #[test]
    fn fl_locator_colours() {
        assert_eq!(line_colour(0.0), 0xFFFF_FCC1); // cream on the beat
        assert_eq!(line_colour(1.0), 0xFF76_4A5A); // dusty red at its end
        assert_eq!(line_colour(0.35), 0xFFE1_B179); // orange between
        // the colour only darkens over the beat
        for i in 1..=20 {
            let a = line_colour((i - 1) as f64 / 20.0);
            let b = line_colour(i as f64 / 20.0);
            assert!(((a >> 16) & 0xFF) >= ((b >> 16) & 0xFF), "{a:#x} -> {b:#x}");
        }
        assert!((beat_phase(0.0, 4) - 0.0).abs() < 1e-9);
        assert!((beat_phase(0.3, 4) - 0.2).abs() < 1e-9); // 1.2 beats of 4
        assert_eq!(step_of(0.0), 0);
        assert_eq!(step_of(0.999), STEPS_PER_BEAT - 1);
        // 3 px on the beat, nearer pixels stronger, none at the beat's end
        assert!(trail_alpha(1, 0.0) > trail_alpha(2, 0.0) && trail_alpha(2, 0.0) > trail_alpha(3, 0.0) && trail_alpha(3, 0.0) > 0.0);
        assert_eq!(trail_alpha(3, 0.6), 0.0);
        assert_eq!(trail_alpha(1, 0.95), 0.0);
        assert_eq!(trail_alpha(4, 0.0), 0.0);
        assert_eq!(trail_alpha(0, 0.0), 0.0);
    }

    #[test]
    fn fl_locator_edges() {
        assert_eq!(FL_RATE_HZ, 21.0);
        // every measured key colour is hit exactly at its phase
        for (at, rgb) in [(0.0, 0xFFFCC1), (0.15, 0xFECE93), (0.35, 0xE1B179), (0.50, 0xCD9D65), (0.65, 0xB07D5E), (0.80, 0x8F5F5A), (1.0, 0x764A5A)] {
            assert_eq!(line_colour(at), 0xFF00_0000 | rgb, "phase {at}");
        }
        // out-of-range phases clamp to the ends
        assert_eq!(line_colour(-0.5), line_colour(0.0));
        assert_eq!(line_colour(1.5), line_colour(1.0));
        // midpoint of the first segment lerps per channel (lround)
        assert_eq!(line_colour(0.075), 0xFFFF_E5AA);
        assert_eq!(beat_phase(1.0, 4), 0.0); // exactly at the bar's end: start of the next beat
        assert_eq!(beat_phase(2.0, 4), 0.0); // clamped to the bar first
        assert_eq!(beat_phase(-1.0, 4), 0.0);
        assert!((beat_phase(0.25, 4) - 0.0).abs() < 1e-9); // 1 beat in
        assert!((beat_phase(0.9, 3) - 0.7).abs() < 1e-9); // 2.7 beats of 3
        assert_eq!(step_of(1.0), STEPS_PER_BEAT - 1);
        assert_eq!(step_of(-0.2), 0);
        assert_eq!(step_of(0.5), 8);
        // trail: full strength at phase 0, shrinking reach as the beat runs out
        assert!((trail_alpha(1, 0.0) - 0.42).abs() < 1e-6);
        assert!((trail_alpha(2, 0.0) - 0.24).abs() < 1e-6);
        assert!((trail_alpha(3, 0.0) - 0.10).abs() < 1e-6);
        assert_eq!(trail_alpha(2, 0.5), 0.0); // reach 1.275 px: px 2 is past reach + 0.5
        assert!(trail_alpha(1, 0.5) > 0.0);
        assert_eq!(trail_alpha(1, 1.0), 0.0);
        assert_eq!(trail_alpha(1, -1.0), trail_alpha(1, 0.0)); // phase clamped
        assert_eq!(trail_alpha(-1, 0.0), 0.0);
        // style switch default off, and toggling round-trips
        assert!(!fl_style());
        set_fl_style(true);
        assert!(fl_style());
        set_fl_style(false);
        assert!(!fl_style());
    }
}
