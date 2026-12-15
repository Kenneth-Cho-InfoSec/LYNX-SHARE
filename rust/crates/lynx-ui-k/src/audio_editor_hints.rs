//! The audio editor's waveform mouse hint.
//!
//! Port of `waveHintAt` / `waveHintForSnapshot` in `src/ui/AudioEditor.cpp`: the time under the pointer and its
//! level in the channel's lane, as the small readout the editor shows. The JUCE tooltip stays with the host.

use crate::audio_editor_paint::lane_bounds;

/// The readout: the time text and the level text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub value: String,
}

fn contains(area: (f32, f32, f32, f32), x: i32, y: i32) -> bool {
    (x as f32) >= area.0 && (x as f32) < area.0 + area.2 && (y as f32) >= area.1 && (y as f32) < area.1 + area.3
}

/// `waveHintAt`: `None` when the editor shows no hint (empty audio, a point outside the wave area, a spectrum-only
/// view, or a bad rate).
pub fn wave_hint_at(
    p: (i32, i32),
    wave_area: (f32, f32, f32, f32),
    channels: usize,
    sample_rate: f64,
    frames: i64,
    spectrum_view: bool,
    dual_view: bool,
    x_to_frame: impl Fn(i32) -> i64,
) -> Option<Hint> {
    if frames <= 0 || channels == 0 || !contains(wave_area, p.0, p.1) || (spectrum_view && !dual_view) || !(sample_rate > 0.0) {
        return None;
    }
    let lanes = channels.max(1) as i32;
    let lane_index = (((p.1 as f32 - wave_area.1) * lanes as f32 / wave_area.3.max(1.0)) as i32).clamp(0, lanes - 1);
    let lane = lane_bounds(lane_index, channels, wave_area);
    let half = (lane.3 * 0.5 - 2.0).max(1.0);
    let level = (((lane.1 + lane.3 * 0.5) - p.1 as f32).abs() / half).clamp(0.0, 1.0);
    let ms = ((x_to_frame(p.0) as f64) * 1000.0 / sample_rate).floor() as i64;
    let (minutes, seconds, millis) = (ms / 60000, (ms / 1000) % 60, ms % 1000);
    let text = if minutes > 0 {
        format!("{minutes}:{seconds:02}:{millis:03}")
    } else {
        format!("{seconds:02}:{millis:03}")
    };
    let db = if level > 0.0 { format!("{:.2}", 20.0 * (level as f64).log10()) } else { "-inf".into() };
    Some(Hint { text, value: format!("{db}dB {level:.2}") })
}

/// `waveHintForSnapshot`: the hint at a point given as fractions of the wave area.
#[allow(clippy::too_many_arguments)]
pub fn wave_hint_for_snapshot(
    fx: f32,
    fy: f32,
    wave_area: (f32, f32, f32, f32),
    channels: usize,
    sample_rate: f64,
    frames: i64,
    spectrum_view: bool,
    dual_view: bool,
    x_to_frame: impl Fn(i32) -> i64,
) -> Option<Hint> {
    let x = wave_area.0.round() as i32 + (wave_area.2 * fx).round() as i32;
    let y = wave_area.1.round() as i32 + (wave_area.3 * fy).round() as i32;
    wave_hint_at((x, y), wave_area, channels, sample_rate, frames, spectrum_view, dual_view, x_to_frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> (f32, f32, f32, f32) {
        (0.0, 0.0, 200.0, 100.0)
    }

    fn id(v: i32) -> i64 {
        v as i64
    }

    fn hint(p: (i32, i32), channels: usize) -> Option<Hint> {
        wave_hint_at(p, area(), channels, 1000.0, 1000, false, false, id)
    }

    #[test]
    fn no_hint_without_audio_a_point_or_a_rate() {
        assert_eq!(wave_hint_at((10, 10), area(), 1, 1000.0, 0, false, false, id), None, "no audio");
        assert_eq!(wave_hint_at((10, 10), area(), 1, 0.0, 1000, false, false, id), None, "no rate");
        assert_eq!(wave_hint_at((10, 10), area(), 0, 1000.0, 1000, false, false, id), None, "no channels");
        assert_eq!(wave_hint_at((200, 10), area(), 1, 1000.0, 1000, false, false, id), None, "right edge is outside");
        assert_eq!(wave_hint_at((10, 100), area(), 1, 1000.0, 1000, false, false, id), None, "bottom edge is outside");
        assert!(wave_hint_at((199, 99), area(), 1, 1000.0, 1000, false, false, id).is_some());
        // the spectrum-only view shows none; the dual view does
        assert_eq!(wave_hint_at((10, 10), area(), 1, 1000.0, 1000, true, false, id), None);
        assert!(wave_hint_at((10, 10), area(), 1, 1000.0, 1000, true, true, id).is_some());
    }

    #[test]
    fn the_hint_is_the_time_and_the_level_in_the_lane() {
        // the middle is level 0, 100 ms in
        assert_eq!(hint((100, 50), 1), Some(Hint { text: "00:100".into(), value: "-infdB 0.00".into() }));
        // 40 px above the centre of a 48 px half: 0.83
        let h = hint((50, 10), 1).unwrap();
        assert_eq!(h.text, "00:050");
        assert_eq!(h.value, "-1.58dB 0.83");
        // held at full scale
        assert_eq!(hint((50, 98), 1).unwrap().value, "0.00dB 1.00");
        // minutes appear once the time passes one
        let h = wave_hint_at((100, 50), area(), 1, 1000.0, 1000, false, false, |_| 61_500).unwrap();
        assert_eq!(h.text, "1:01:500");
    }

    #[test]
    fn the_lane_is_the_one_under_the_pointer() {
        // two lanes of 50 px: y 75 is the second, its centre
        let h = hint((100, 75), 2).unwrap();
        assert_eq!(h.value, "-infdB 0.00");
        // in one lane that same point is 25 px above the centre (half 48)
        let h = hint((100, 75), 1).unwrap();
        assert_eq!(h.value, "-5.67dB 0.52");
        // outside the lanes vertically it is held to the first / last, at full level
        assert_eq!(hint((100, 0), 2).unwrap().value, "0.00dB 1.00");
        assert_eq!(hint((100, 99), 2).unwrap().value, "0.00dB 1.00");
    }

    #[test]
    fn a_snapshot_point_is_a_fraction_of_the_area() {
        let h = wave_hint_for_snapshot(0.5, 0.5, area(), 1, 1000.0, 1000, false, false, id).unwrap();
        assert_eq!(h, hint((100, 50), 1).unwrap());
        // the wave area's own origin is added
        let moved = (10.0, 20.0, 200.0, 100.0);
        let h = wave_hint_for_snapshot(0.5, 0.5, moved, 1, 1000.0, 1000, false, false, id).unwrap();
        assert_eq!(h.text, "00:110");
    }
}
