//! The start-up splash card's animation maths: the easing curves, the logo's drop with its bounces on the floor, the
//! impact glow / ripple / shadow, the minimum duration and the fade. Port of the pure logic of `src/ui/Splash.cpp`;
//! drawing the frame with `juce::Graphics` is host glue. (The start-up sound's impact time lives in the app's engine
//! module; [`IMPACT_TIME`] is its value here.)

pub const WIDTH: i32 = 560;
pub const HEIGHT: i32 = 340;
/// Seconds from the process start before the card may close.
pub const MINIMUM_DURATION: f64 = 2.1;
pub const FADE_OUT_TIME: f64 = 0.25;
/// When the start-up sound's first "pop" lands (the drop's first touch).
pub const IMPACT_TIME: f64 = 0.42;
/// The drop lasts so that its first touch is the sound's landing pop.
pub const DROP_TIME: f64 = IMPACT_TIME * 2.75;
pub const TOUCHES: [f64; 3] = [DROP_TIME / 2.75, DROP_TIME * 2.0 / 2.75, DROP_TIME * 2.5 / 2.75];
pub const TOUCH_STRENGTH: [f64; 3] = [1.0, 0.35, 0.12];

pub fn clamp01(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}

pub fn ease_out_cubic(u: f64) -> f64 {
    1.0 - (1.0 - clamp01(u)).powi(3)
}

pub fn ease_out_back(u: f64) -> f64 {
    let u = clamp01(u);
    const C1: f64 = 1.5;
    const C3: f64 = C1 + 1.0;
    1.0 + C3 * (u - 1.0).powi(3) + C1 * (u - 1.0).powi(2)
}

/// A ball dropped on the floor: 0 = up, 1 = resting; it touches at 1/2.75, 2/2.75, 2.5/2.75 and 1.
pub fn ease_out_bounce(u: f64) -> f64 {
    let u = clamp01(u);
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    let arc = |v: f64, centre: f64, floor: f64| N1 * (v - centre) * (v - centre) + floor;
    if u < 1.0 / D1 {
        return N1 * u * u;
    }
    if u < 2.0 / D1 {
        return arc(u, 1.5 / D1, 0.75);
    }
    if u < 2.5 / D1 {
        return arc(u, 2.25 / D1, 0.9375);
    }
    arc(u, 2.625 / D1, 0.984375)
}

/// The impact at time `t`: each touch adds a decaying hit.
pub fn impact_at(t: f64) -> f64 {
    let mut k = 0.0;
    for i in 0..3 {
        if t >= TOUCHES[i] {
            k += TOUCH_STRENGTH[i] * (-(t - TOUCHES[i]) / 0.07).exp();
        }
    }
    k
}

/// The card's duration given that the process started `since_process_start` seconds before its clock: the rest of
/// the minimum, but at least the logo's landing.
pub fn remaining_duration(since_process_start: f64, landing: f64) -> f64 {
    landing.max(MINIMUM_DURATION - since_process_start.max(0.0))
}

/// The card's opacity while fading (`None` before the fade starts).
pub fn fade_alpha(seconds_since_fade: f64) -> Option<f64> {
    if seconds_since_fade < 0.0 {
        return None;
    }
    Some(1.0 - clamp01(seconds_since_fade / FADE_OUT_TIME))
}

/// The logo's fall: how far above its resting place it is, and how settled it is after the first touch.
pub fn drop_lift(t: f64, fall: f64) -> f64 {
    (1.0 - ease_out_bounce(t / DROP_TIME)) * fall
}

pub fn drop_settled(t: f64) -> f64 {
    ease_out_cubic((t - TOUCHES[0]) / 0.5)
}

/// The logo's tilt (degrees) as it falls and settles upright.
pub fn logo_angle(t: f64) -> f64 {
    -26.0 * (1.0 - ease_out_back(t / 0.95))
}

/// The logo's squash on a touch: (x, y) scale around 1.
pub fn logo_squash(t: f64) -> (f64, f64) {
    let impact = impact_at(t);
    (1.0 + 0.06 * impact, 1.0 - 0.10 * impact)
}

/// The warm glow's alpha behind the logo.
pub fn glow_alpha(t: f64) -> f64 {
    let settled = drop_settled(t);
    let base = if t < TOUCHES[0] { 0.05 * clamp01(t / TOUCHES[0]) } else { 0.05 + 0.13 * settled };
    (base + 0.2 * impact_at(t)).clamp(0.0, 0.5)
}

/// The first touch's ripple: (radius, alpha), while it runs.
pub fn ripple(t: f64) -> Option<(f64, f64)> {
    if t <= TOUCHES[0] || t >= TOUCHES[0] + 0.7 {
        return None;
    }
    let s = (t - TOUCHES[0]) / 0.7;
    Some((24.0 + 150.0 * ease_out_cubic(s), 0.4 * (1.0 - s)))
}

/// The shadow under the logo: (width factor, alpha).
pub fn shadow(t: f64, mark_width: f64, fall: f64) -> (f64, f64) {
    let near = 1.0 - (drop_lift(t, fall) / fall).clamp(0.0, 1.0);
    let w = 0.62 * mark_width * (0.35 + 0.65 * near) * (1.0 + 0.15 * impact_at(t));
    (w, 0.55 * near * clamp01(t / 0.15))
}

/// The progress bar's fill (0..1) at `t` over `bar_duration`.
pub fn progress(t: f64, bar_duration: f64) -> f64 {
    ease_out_cubic((t / bar_duration.max(0.1)).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_hit_their_ends() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert!((ease_out_back(1.0) - 1.0).abs() < 1.0e-9);
        assert!(ease_out_back(0.6) > 1.0); // overshoot
        assert_eq!(ease_out_bounce(0.0), 0.0);
        assert!((ease_out_bounce(1.0) - 1.0).abs() < 1.0e-9);
        assert!((ease_out_bounce(1.0 / 2.75) - 1.0).abs() < 1.0e-9); // the first touch
    }

    #[test]
    fn impact_decays_after_each_touch() {
        assert_eq!(impact_at(0.0), 0.0);
        assert!(impact_at(TOUCHES[0]) > 0.99);
        assert!(impact_at(TOUCHES[0] + 0.07) < impact_at(TOUCHES[0]));
        assert!(impact_at(TOUCHES[1]) > impact_at(TOUCHES[1] + 0.2));
    }

    #[test]
    fn the_drop_lands_and_squashes() {
        assert!((drop_lift(0.0, 300.0) - 300.0).abs() < 1.0e-9);
        assert!(drop_lift(DROP_TIME, 300.0).abs() < 1.0e-9);
        assert!(drop_settled(TOUCHES[0]) >= 0.0 && drop_settled(TOUCHES[0] + 1.0) == 1.0);
        assert!(logo_angle(0.0) < -20.0 && logo_angle(0.95).abs() < 1.0e-9);
        let (sx, sy) = logo_squash(TOUCHES[0]);
        assert!(sx > 1.0 && sy < 1.0);
    }

    #[test]
    fn glow_ripple_and_shadow_follow_the_touches() {
        assert!(glow_alpha(TOUCHES[0]) > glow_alpha(0.1));
        assert!(glow_alpha(10.0) <= 0.5);
        assert_eq!(ripple(TOUCHES[0]), None);
        let (r, a) = ripple(TOUCHES[0] + 0.35).unwrap();
        assert!(r > 24.0 && a > 0.0);
        assert_eq!(ripple(TOUCHES[0] + 0.7), None);
        let (w0, a0) = shadow(0.0, 100.0, 300.0);
        let (w1, a1) = shadow(TOUCHES[0], 100.0, 300.0);
        assert!(w1 > w0 && a1 > a0);
    }

    #[test]
    fn duration_progress_and_fade() {
        assert_eq!(remaining_duration(0.5, 1.05), 1.6);
        assert_eq!(remaining_duration(5.0, 1.05), 1.05);
        assert_eq!(remaining_duration(-1.0, 1.05), 2.1);
        assert_eq!(progress(0.0, 2.1), 0.0);
        assert_eq!(progress(2.1, 2.1), 1.0);
        assert_eq!(progress(10.0, 2.1), 1.0);
        assert_eq!(fade_alpha(-0.1), None);
        assert_eq!(fade_alpha(0.0), Some(1.0));
        assert_eq!(fade_alpha(FADE_OUT_TIME), Some(0.0));
    }
}
