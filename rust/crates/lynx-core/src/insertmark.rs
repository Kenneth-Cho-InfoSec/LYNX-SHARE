//! Live's insert marker (round 190mk, details DL-70): a 1 px line on an empty Arrangement lane that
//! pulses smoothly between cyan and white, with Live's status-bar texts. Port of
//! `core/InsertMark.h`.

pub const PERIOD_MS: f64 = 1200.0;
pub const CYAN: u32 = 0xff03c3d5; // (3,195,213)
pub const WHITE: u32 = 0xffffffff;

// 0 = cyan, 1 = white: a triangle starting cyan at the click, white at half a period.
pub fn pulse(ms_since_set: f64) -> f64 {
    if !(ms_since_set > 0.0) {
        return 0.0;
    }
    let phase = ms_since_set % PERIOD_MS / PERIOD_MS; // 0..1
    if phase < 0.5 { phase * 2.0 } else { (1.0 - phase) * 2.0 }
}

pub fn colour_at(ms_since_set: f64) -> u32 {
    let t = pulse(ms_since_set);
    let mix = |a: i32, b: i32| (a as f64 + (b as f64 - a as f64) * t).round() as u32;
    0xff00_0000 | (mix(3, 255) << 16) | (mix(195, 255) << 8) | mix(213, 255)
}

// "63.1.1": Live's bars.beats.sixteenths (all 1-based); `beat_ticks` = the beat of the meter in force.
pub fn position_text(bar: i32, ticks_into_bar: i64, beat_ticks: i64, sixteenth_ticks: i64) -> String {
    if beat_ticks <= 0 || sixteenth_ticks <= 0 {
        return format!("{bar}.1.1");
    }
    let into = ticks_into_bar.max(0);
    let beat = into / beat_ticks + 1;
    let sixteenth = (into % beat_ticks) / sixteenth_ticks + 1;
    format!("{bar}.{beat}.{sixteenth}")
}

// "1:29:102": minutes, seconds (2 digits), milliseconds (3 digits), as Live's status bar.
pub fn time_text(seconds: f64) -> String {
    let ms = ((seconds.max(0.0)) * 1000.0 + 1.0e-6).floor() as i64;
    format!("{}:{:02}:{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    // details190mk_insert_mark_pulse_and_texts
    #[test]
    fn insert_mark_pulse_and_texts() {
        assert_eq!(colour_at(0.0), CYAN);
        assert_eq!(colour_at(600.0), WHITE);
        assert_eq!(colour_at(1200.0), CYAN);
        assert_eq!(colour_at(2400.0), CYAN);
        let mid = colour_at(300.0); // halfway: (129,225,234)
        assert!(((mid >> 16) & 0xff) == 129 && ((mid >> 8) & 0xff) == 225 && (mid & 0xff) == 234);
        assert!((pulse(900.0) - 0.5).abs() < 1.0e-9);
        assert_eq!(position_text(63, 0, 960, 240), "63.1.1");
        assert_eq!(position_text(5, 960 * 2 + 240 * 3, 960, 240), "5.3.4");
        assert_eq!(time_text(89.102), "1:29:102");
        assert_eq!(time_text(0.0), "0:00:000");
        assert_eq!(time_text(600.5), "10:00:500");
    }
}
