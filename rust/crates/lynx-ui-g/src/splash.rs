//! The start-up splash screen's model: its options, its animation curves and how long it stays.
//! Port of the pure parts of `src/ui/Splash.cpp` (the card's drawing is host glue).

/// Seconds from the start of the start-up sound to the landing "pop" (core/StartupSound.h).
pub const IMPACT_TIME: f64 = 0.29;
pub const MINIMUM_DURATION: f64 = 2.1;
pub const FADE_OUT_TIME: f64 = 0.25;
pub const LANDING: f64 = 1.05;
pub const WIDTH: i32 = 560;
pub const HEIGHT: i32 = 340;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupOptions {
    pub splash: bool,
    pub sound: bool,
}

impl Default for StartupOptions {
    fn default() -> Self {
        StartupOptions { splash: true, sound: true }
    }
}

impl StartupOptions {
    /// From ui-options.txt (keys "splash" and "startupSound"): a value other than "0" is on.
    pub fn parse(text: &str) -> Self {
        let mut options = StartupOptions::default();
        for line in text.lines() {
            let key = line.split('=').next().unwrap_or("").trim();
            let value = line.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
            let on = value != "0";
            match key {
                "splash" => options.splash = on,
                "startupSound" => options.sound = on,
                _ => {}
            }
        }
        options
    }
}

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

/// A ball dropped on the floor: 0 = up, 1 = resting; it touches the floor at u = 1/2.75, 2/2.75, 2.5/2.75, 1.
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

/// The drop lasts so that its first touch is the sound's landing "pop".
pub const DROP_TIME: f64 = IMPACT_TIME * 2.75;

/// How strong the impact is at time `t` (the three touches, each decaying).
pub fn impact_at(t: f64) -> f64 {
    const STRENGTH: [f64; 3] = [1.0, 0.35, 0.12];
    let touches = touches();
    let mut k = 0.0;
    for i in 0..3 {
        if t >= touches[i] {
            k += STRENGTH[i] * (-(t - touches[i]) / 0.07).exp();
        }
    }
    k
}

/// How long the card stays given that the process started `since_process_start` seconds before its
/// clock: the rest of [`MINIMUM_DURATION`], but at least `landing` (the logo's drop).
pub fn remaining_duration(since_process_start: f64, landing: f64) -> f64 {
    landing.max(MINIMUM_DURATION - since_process_start.max(0.0))
}

// --- what the card draws at a moment (the decisions; the drawing is the host's) -------------------

pub const MARK_HEIGHT: f64 = 184.0;
pub const REST_X: f64 = 168.0;
pub const REST_BOTTOM: f64 = 270.0;
pub const FALL: f64 = 300.0;
pub const WORD_LEFT: f64 = 300.0;
pub const BASELINE: f64 = 150.0;
pub const BASELINE_2: f64 = 188.0;
pub const LANDING_SECONDS: f64 = 1.05;

/// The first touch of the drop (the sound's "pop").
pub fn first_touch() -> f64 {
    DROP_TIME / 2.75
}

fn touches() -> [f64; 3] {
    [DROP_TIME / 2.75, DROP_TIME * 2.0 / 2.75, DROP_TIME * 2.5 / 2.75]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripple {
    pub radius: f64,
    pub alpha: f64,
}

/// One letter's slide-and-fade progress.
pub fn letter_progress(t: f64, start: f64, i: usize) -> f64 {
    ease_out_cubic((t - start - 0.075 * i as f64) / 0.30)
}

/// Everything the card draws at time `t`, as numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct SplashLook {
    /// the logo's height above its resting place (0: resting)
    pub logo_lift: f64,
    pub logo_alpha: f64,
    pub logo_angle_rad: f64,
    pub squash_x: f64,
    pub squash_y: f64,
    pub glow_alpha: f64,
    pub ripple: Option<Ripple>,
    pub shadow_width_factor: f64,
    pub shadow_alpha: f64,
    pub lynx_letters: [f64; 4],
    pub share_letters: [f64; 5],
    pub underline_width: f64,
    pub info_alpha: f64,
    pub bar_progress: f64,
    /// the drop's frames are counted until here
    pub drop_running: bool,
}

pub fn look_at(t: f64, bar_duration: f64) -> SplashLook {
    let touch = first_touch();
    let lift = (1.0 - ease_out_bounce(t / DROP_TIME)) * FALL;
    let impact = impact_at(t);
    let settled = ease_out_cubic((t - touch) / 0.5);
    let glow = ((if t < touch { 0.05 * clamp01(t / touch) } else { 0.05 + 0.13 * settled }) + 0.2 * impact).clamp(0.0, 0.5);
    let ripple = if t > touch && t < touch + 0.7 {
        let s = (t - touch) / 0.7;
        Some(Ripple { radius: 24.0 + 150.0 * ease_out_cubic(s), alpha: 0.4 * (1.0 - s) })
    } else {
        None
    };
    let near = 1.0 - (lift / FALL).clamp(0.0, 1.0);
    let mut lynx_letters = [0.0; 4];
    for (i, p) in lynx_letters.iter_mut().enumerate() {
        *p = letter_progress(t, 0.50, i);
    }
    let mut share_letters = [0.0; 5];
    for (i, p) in share_letters.iter_mut().enumerate() {
        *p = letter_progress(t, 0.68, i);
    }
    SplashLook {
        logo_lift: lift,
        logo_alpha: clamp01(t / 0.18),
        logo_angle_rad: (-26.0f64 * (1.0 - ease_out_back(t / 0.95))).to_radians(),
        squash_x: 1.0 + 0.06 * impact,
        squash_y: 1.0 - 0.10 * impact,
        glow_alpha: glow,
        ripple,
        shadow_width_factor: (0.35 + 0.65 * near) * (1.0 + 0.15 * impact),
        shadow_alpha: 0.55 * near * clamp01(t / 0.15),
        lynx_letters,
        share_letters,
        underline_width: 54.0 * ease_out_cubic((t - 0.95) / 0.35),
        info_alpha: ease_out_cubic((t - LANDING_SECONDS) / 0.35),
        bar_progress: ease_out_cubic((t / bar_duration.max(0.1)).min(1.0)),
        drop_running: t <= LANDING_SECONDS,
    }
}

/// The card's opacity while it fades out.
pub fn fade_alpha(seconds_since_fade_start: f64) -> f64 {
    1.0 - clamp01(seconds_since_fade_start / FADE_OUT_TIME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_options_read_ui_options() {
        assert_eq!(StartupOptions::parse(""), StartupOptions::default());
        assert_eq!(StartupOptions::parse("splash=0\nstartupSound=0\n"), StartupOptions { splash: false, sound: false });
        assert_eq!(StartupOptions::parse(" splash = 1 \nstartupSound=true\n"), StartupOptions::default());
        // only "0" is off (the C++ compares the text with "0")
        assert_eq!(StartupOptions::parse("splash=false\n"), StartupOptions::default());
        assert_eq!(StartupOptions::parse("other=0\n"), StartupOptions::default());
    }

    #[test]
    fn easing_curves_are_clamped_and_hit_their_ends() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(-1.0), 0.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert_eq!(ease_out_back(0.0), -0.0);
        assert_eq!(ease_out_back(1.0), 1.0);
        assert!(ease_out_back(0.8) > 1.0); // overshoots
        for u in [1.0 / 2.75, 2.0 / 2.75, 2.5 / 2.75, 1.0] {
            assert!((ease_out_bounce(u) - 1.0).abs() < 1e-12, "u={u}");
        }
        assert_eq!(ease_out_bounce(0.0), 0.0);
        let mut previous: f64 = -1.0;
        for i in 0..=100 {
            let v = ease_out_bounce(i as f64 / 100.0);
            assert!((0.0..=1.0).contains(&v));
            previous = previous.max(v);
        }
        assert!(previous <= 1.0);
    }

    #[test]
    fn the_drop_lands_once_then_bounces() {
        assert_eq!(impact_at(0.0), 0.0);
        let landing = impact_at(IMPACT_TIME);
        assert!((landing - 1.0).abs() < 1e-12, "{landing}");
        assert!(impact_at(IMPACT_TIME + 0.07) < landing);
        assert!(impact_at(IMPACT_TIME + 0.07) > 0.3);
        // the second touch adds a smaller bounce
        assert!(impact_at(DROP_TIME * 2.0 / 2.75) > 0.35);
        assert_eq!(impact_at(-1.0), 0.0);
    }

    #[test]
    fn the_card_stays_for_the_rest_of_its_minimum_but_never_less_than_the_drop() {
        assert_eq!(remaining_duration(0.0, LANDING), MINIMUM_DURATION);
        assert_eq!(remaining_duration(1.0, LANDING), MINIMUM_DURATION - 1.0);
        assert_eq!(remaining_duration(2.0, LANDING), LANDING);
        assert_eq!(remaining_duration(-5.0, LANDING), MINIMUM_DURATION); // a clock not started yet
        assert_eq!(remaining_duration(0.0, 5.0), 5.0);
    }

    #[test]
    fn the_look_falls_lands_and_settles() {
        let at0 = look_at(0.0, MINIMUM_DURATION);
        assert_eq!(at0.logo_lift, FALL); // starts up
        assert_eq!(at0.logo_alpha, 0.0);
        assert!(at0.ripple.is_none() && at0.glow_alpha >= 0.0);
        // at the first touch it rests, glows and ripples
        let touch = first_touch();
        let landed = look_at(touch, MINIMUM_DURATION);
        assert!(landed.logo_lift.abs() < 1e-9);
        let just_after = look_at(touch + 0.01, MINIMUM_DURATION);
        assert!(just_after.glow_alpha > at0.glow_alpha);
        let ripple = just_after.ripple.expect("ripple at the touch");
        assert!(ripple.alpha > 0.0 && ripple.radius >= 24.0);
        // the ripple ends
        assert!(look_at(touch + 0.7, MINIMUM_DURATION).ripple.is_none());
        // logo alpha is in by 0.18 s
        assert_eq!(look_at(0.18, MINIMUM_DURATION).logo_alpha, 1.0);
        // the letters come in one after another, the underline after them
        let letters = look_at(1.0, MINIMUM_DURATION);
        assert!(letters.lynx_letters[0] > letters.lynx_letters[3]);
        assert!(letters.share_letters[0] > letters.share_letters[4]);
        assert!(letters.underline_width > 0.0);
        // the info block waits for the landing
        assert_eq!(look_at(LANDING_SECONDS - 0.01, MINIMUM_DURATION).info_alpha, 0.0);
        assert!(look_at(LANDING_SECONDS + 0.35, MINIMUM_DURATION).info_alpha > 0.99);
        // the bar fills over its duration and stops at the end
        assert!(look_at(1.0, 2.0).bar_progress > 0.0 && look_at(1.0, 2.0).bar_progress < 1.0);
        assert_eq!(look_at(2.0, 2.0).bar_progress, 1.0);
        assert_eq!(look_at(5.0, 2.0).bar_progress, 1.0);
        // a zero or tiny duration never divides by zero
        assert!(look_at(0.0, 0.0).bar_progress.is_finite());
        // the drop's frames stop at the landing
        assert!(look_at(LANDING_SECONDS, MINIMUM_DURATION).drop_running);
        assert!(!look_at(LANDING_SECONDS + 0.01, MINIMUM_DURATION).drop_running);
    }

    #[test]
    fn the_fade_goes_from_one_to_zero() {
        assert_eq!(fade_alpha(0.0), 1.0);
        assert_eq!(fade_alpha(FADE_OUT_TIME / 2.0), 0.5);
        assert_eq!(fade_alpha(FADE_OUT_TIME), 0.0);
        assert_eq!(fade_alpha(1.0), 0.0);
    }
}
