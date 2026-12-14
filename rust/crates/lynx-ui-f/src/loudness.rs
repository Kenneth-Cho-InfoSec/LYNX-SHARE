//! Port of `src/core/MasterLoudness.h`'s pure logic and the loudness panel's scale.
//!
//! `MasterLoudness` here is the single-threaded model of the C++ class: the same state machine
//! (`setEnabled`, `reset`, `push`, `read`) over `lynx-dsp`'s `Meter` (the port of `core/Loudness.h`).
//! The C++ atomics only hand the same values between the audio and UI threads; the host keeps the
//! live wrapper. The panel's plate, Reset and bar areas are in `mixer_component`; this module has
//! the readings' text, the bar's LUFS scale, its ticks and the panel's row boxes.

use lynx_dsp::loudness::Meter;
use lynx_platform::window_places::Rect;

/// A value the meter has nothing to say about yet (silence, or less than 400 ms / 3 s measured).
pub const SILENCE: f32 = lynx_dsp::loudness::SILENCE as f32;

/// The bar's ends in LUFS.
pub const BAR_TOP: f32 = 0.0;
pub const BAR_BOTTOM: f32 = -42.0;
/// The captions' and values' rows.
pub const ROWS_TOP: i32 = 24;
pub const ROW_HEIGHT: i32 = 16;

/// A value the meter has nothing to say about yet.
pub fn measured(value: f32) -> bool {
    value > -100.0
}

/// The mixer's text for a loudness or true-peak value: one decimal, `--.-` while there is nothing to show.
pub fn format_loudness(value: f32) -> String {
    if !measured(value) {
        return "--.-".to_string();
    }
    let text = format!("{value:.1}");
    if text == "-0.0" { "0.0".to_string() } else { text }
}

/// The Master's loudness readout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub momentary: f32,
    pub short_term: f32,
    pub integrated: f32,
    pub true_peak: f32,
}

impl Default for Reading {
    fn default() -> Self {
        Self { momentary: SILENCE, short_term: SILENCE, integrated: SILENCE, true_peak: SILENCE }
    }
}

/// The C++ `MasterLoudness`, single-threaded: off measures nothing; on publishes once per 100 ms.
pub struct MasterLoudness {
    enabled: bool,
    wanted: u32, // the measurement asked for; `done` is the one the meter runs
    done: u32,
    reading: Reading,
    meter: Meter,
    rate: f64,
    since_update: i32,
    period: i32,
}

impl MasterLoudness {
    pub fn new() -> Self {
        Self {
            enabled: false,
            wanted: 1,
            done: 0,
            reading: Reading::default(),
            meter: Meter::new(),
            rate: 0.0,
            since_update: 0,
            period: 4800,
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        if on && !self.enabled {
            self.reset(); // a fresh measurement each time it is switched on
        }
        self.enabled = on;
        if !on {
            self.publish(Reading::default());
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Starts the integrated loudness and the true-peak maximum again.
    pub fn reset(&mut self) {
        self.wanted = self.wanted.wrapping_add(1);
        self.publish(Reading::default());
    }

    pub fn read(&self) -> Reading {
        self.reading
    }

    /// The audio thread's block: no allocation, no lock, one publish per 100 ms.
    pub fn push(&mut self, left: &[f32], right: &[f32], n: usize, sample_rate: f64) {
        if !self.enabled {
            return;
        }
        if self.wanted != self.done || sample_rate != self.rate {
            self.done = self.wanted;
            self.rate = sample_rate;
            self.meter.prepare(sample_rate);
            self.since_update = 0;
            self.period = ((sample_rate * 0.1).round() as i32).max(1);
        }
        self.meter.process(left, right, n);
        self.since_update += n as i32;
        if self.since_update < self.period {
            return;
        }
        self.since_update %= self.period;
        if self.wanted != self.done {
            return; // a reset arrived during this block: the cleared reading stays
        }
        self.publish(Reading {
            momentary: self.meter.momentary() as f32,
            short_term: self.meter.short_term_loudness() as f32,
            integrated: self.meter.integrated_loudness() as f32,
            true_peak: self.meter.true_peak_db() as f32,
        });
    }

    fn publish(&mut self, reading: Reading) {
        self.reading = reading;
    }
}

impl Default for MasterLoudness {
    fn default() -> Self {
        Self::new()
    }
}

/// A float box (the C++ paints ticks and labels in `juce::Rectangle<float>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One LUFS scale tick of the short-term bar: its value, y, the tick mark and the label box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleTick {
    pub lufs: i32,
    pub y: f32,
    pub tick: BoxF,
    pub label: BoxF,
}

/// Where a LUFS value sits on the bar, 0 at the bottom and 1 at the top.
pub fn bar_position(lufs: f32) -> f32 {
    ((lufs - BAR_BOTTOM) / (BAR_TOP - BAR_BOTTOM)).clamp(0.0, 1.0)
}

/// The bar's scale: a tick every 6 LU from 0 down to -42, a label only where 10 px of text fit.
pub fn scale_ticks(bar: Rect, area_right: i32) -> Vec<ScaleTick> {
    const TEXT_HEIGHT: f32 = 10.0;
    let bar_right = (bar.x + bar.w) as f32;
    let mut out = Vec::new();
    let mut last_y = -100.0f32;
    let mut lufs = 0;
    while lufs >= BAR_BOTTOM as i32 {
        let y = (bar.y + bar.h) as f32 - bar_position(lufs as f32) * bar.h as f32;
        if y - last_y < TEXT_HEIGHT + 1.0 {
            lufs -= 6;
            continue;
        }
        last_y = y;
        out.push(ScaleTick {
            lufs,
            y,
            tick: BoxF { x: bar_right + 1.0, y: y - 0.5, w: 3.0, h: 1.0 },
            label: BoxF {
                x: bar_right + 5.0,
                y: (y - TEXT_HEIGHT * 0.5).max(bar.y as f32).min((bar.y + bar.h) as f32 - TEXT_HEIGHT),
                w: (area_right as f32 - bar_right) - 9.0,
                h: TEXT_HEIGHT,
            },
        });
        lufs -= 6;
    }
    out
}

/// The short-term fill inside the bar's well (the bottom `h` pixels), if the meter measured it.
pub fn bar_fill(bar: Rect, short_term: f32) -> Option<Rect> {
    if !measured(short_term) {
        return None;
    }
    let h = (bar_position(short_term) * bar.h as f32).round() as i32;
    Some(Rect::new(bar.x + 1, bar.y + bar.h - h, bar.w - 2, h))
}

/// The integrated loudness's line across the bar, if the meter measured it.
pub fn integrated_line(bar: Rect, integrated: f32) -> Option<BoxF> {
    if !measured(integrated) {
        return None;
    }
    let y = (bar.y + bar.h) as f32 - bar_position(integrated) * bar.h as f32;
    Some(BoxF { x: bar.x as f32 - 2.0, y: y - 1.0, w: bar.w as f32 + 4.0, h: 2.0 })
}

/// The `LUFS` title above the values.
pub fn title_box(area: Rect) -> Rect {
    Rect::new(area.x, 4, area.w, 13)
}

/// A value's caption (`S`, `I`, `TP`).
pub fn caption_box(area: Rect, row: i32) -> Rect {
    Rect::new(area.x + 5, ROWS_TOP + row * ROW_HEIGHT, 14, ROW_HEIGHT)
}

/// A value's text box.
pub fn value_box(area: Rect, row: i32) -> Rect {
    Rect::new(area.x + 18, ROWS_TOP + row * ROW_HEIGHT, area.w - 23, ROW_HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI: f64 = 3.14159265358979323846;

    /// `seconds` of a stereo 1 kHz sine at `dbfs`, pushed in uneven blocks as a device would.
    fn push_tone(tap: &mut MasterLoudness, sample_rate: f64, seconds: f64, dbfs: f64, at: &mut i64) {
        let gain = 10.0f64.powf(dbfs / 20.0);
        let sizes = [512usize, 37, 441, 1024, 1];
        let mut l = [0.0f32; 1024];
        let mut r = [0.0f32; 1024];
        let mut left = (seconds * sample_rate).round() as i64;
        let mut b = 0;
        while left > 0 {
            let n = left.min(sizes[b % 5] as i64) as usize;
            for i in 0..n {
                let v = (gain * (2.0 * PI * 1000.0 * (*at + i as i64) as f64 / sample_rate).sin()) as f32;
                l[i] = v;
                r[i] = v;
            }
            tap.push(&l, &r, n, sample_rate);
            *at += n as i64;
            left -= n as i64;
            b += 1;
        }
    }

    #[test]
    fn the_loudness_text() {
        assert_eq!(format_loudness(SILENCE), "--.-");
        assert_eq!(format_loudness(-14.23), "-14.2");
        assert_eq!(format_loudness(-9.96), "-10.0");
        assert_eq!(format_loudness(-0.04), "0.0"); // never "-0.0"
        assert_eq!(format_loudness(1.47), "1.5");
    }

    #[test]
    fn measured_only_above_the_floor() {
        assert!(!measured(SILENCE));
        assert!(!measured(-100.0));
        assert!(measured(-99.9));
        assert!(measured(0.0));
    }

    #[test]
    fn the_bar_scale_positions() {
        assert_eq!(bar_position(-42.0), 0.0);
        assert_eq!(bar_position(-21.0), 0.5);
        assert_eq!(bar_position(0.0), 1.0);
        assert_eq!(bar_position(6.0), 1.0); // clamped
        assert_eq!(bar_position(-50.0), 0.0);
    }

    #[test]
    fn the_scale_ticks_every_six_lu_where_the_text_fits() {
        let bar = Rect::new(10, 100, 8, 300);
        let ticks = scale_ticks(bar, 60);
        assert_eq!(ticks.len(), 8);
        assert_eq!(ticks[0].lufs, 0);
        assert_eq!(ticks[0].y, 100.0);
        assert_eq!(ticks[0].tick, BoxF { x: 19.0, y: 99.5, w: 3.0, h: 1.0 });
        assert_eq!(ticks[0].label, BoxF { x: 23.0, y: 100.0, w: 33.0, h: 10.0 }); // the top label pushed down
        assert_eq!(ticks[7].lufs, -42);
        assert_eq!(ticks[7].y, 400.0);
        assert_eq!(ticks[7].label.y, 390.0); // the bottom label pulled up

        // a short bar: every other label would not fit, so it is skipped
        let short = scale_ticks(Rect::new(10, 100, 8, 60), 60);
        assert_eq!(short.iter().map(|t| t.lufs).collect::<Vec<_>>(), vec![0, -12, -24, -36]);
    }

    #[test]
    fn the_bar_fill_and_the_integrated_line() {
        let bar = Rect::new(10, 100, 8, 300);
        assert_eq!(bar_fill(bar, -21.0), Some(Rect::new(11, 250, 6, 150)));
        assert_eq!(bar_fill(bar, SILENCE), None);
        assert_eq!(integrated_line(bar, -21.0), Some(BoxF { x: 8.0, y: 249.0, w: 12.0, h: 2.0 }));
        assert_eq!(integrated_line(bar, SILENCE), None);
    }

    #[test]
    fn the_panels_row_boxes() {
        let area = Rect::new(103, 2, 54, 598);
        assert_eq!(title_box(area), Rect::new(103, 4, 54, 13));
        assert_eq!(caption_box(area, 1), Rect::new(108, 40, 14, 16));
        assert_eq!(value_box(area, 2), Rect::new(121, 56, 31, 16));
    }

    #[test]
    fn loudness_off_measures_nothing() {
        let mut tap = MasterLoudness::new();
        assert!(!tap.is_enabled()); // off by default
        let mut at = 0;
        push_tone(&mut tap, 48000.0, 5.0, -10.0, &mut at);
        let v = tap.read();
        assert!(!measured(v.momentary) && !measured(v.short_term));
        assert!(!measured(v.integrated) && !measured(v.true_peak));
        // what was played while it was off is not in the measurement once it is switched on
        tap.set_enabled(true);
        push_tone(&mut tap, 48000.0, 5.0, -30.0, &mut at);
        assert!((tap.read().integrated + 30.0).abs() < 0.1 && (tap.read().true_peak + 30.0).abs() < 0.1);
    }

    #[test]
    fn loudness_matches_ebu_3341() {
        // tests/Loudness190amTests.inc: a stereo 1 kHz sine at -23 dBFS reads -23.0 LUFS (M, S and I), 0.1 LU tolerance
        for sr in [44100.0, 48000.0, 96000.0] {
            // case 1: 20 s of the tone
            let mut tap = MasterLoudness::new();
            tap.set_enabled(true);
            let mut at = 0;
            push_tone(&mut tap, sr, 20.0, -23.0, &mut at);
            let v = tap.read();
            assert!((v.momentary + 23.0).abs() < 0.1, "{sr} M {}", v.momentary);
            assert!((v.short_term + 23.0).abs() < 0.1, "{sr} S {}", v.short_term);
            assert!((v.integrated + 23.0).abs() < 0.1, "{sr} I {}", v.integrated);
            assert!((v.true_peak + 23.0).abs() < 0.1, "{sr} TP {}", v.true_peak);
        }
        // (cases 3 and 5 are the gating's own: one rate is enough, the C++ repeats them for every rate)
        // case 3: -36 dBFS 10 s, -23 dBFS 60 s, -36 dBFS 10 s: the relative gate leaves -23.0 LUFS
        let mut tap = MasterLoudness::new();
        tap.set_enabled(true);
        let mut at = 0;
        push_tone(&mut tap, 48000.0, 10.0, -36.0, &mut at);
        push_tone(&mut tap, 48000.0, 60.0, -23.0, &mut at);
        push_tone(&mut tap, 48000.0, 10.0, -36.0, &mut at);
        assert!((tap.read().integrated + 23.0).abs() < 0.1, "I {}", tap.read().integrated);
        assert!((tap.read().short_term + 36.0).abs() < 0.1, "S {}", tap.read().short_term); // the last 3 s
        // case 5: -26 dBFS 20 s, -20 dBFS 20.1 s, -26 dBFS 20 s = -23.0 LUFS, the true peak -20
        let mut tap = MasterLoudness::new();
        tap.set_enabled(true);
        let mut at = 0;
        push_tone(&mut tap, 48000.0, 20.0, -26.0, &mut at);
        push_tone(&mut tap, 48000.0, 20.1, -20.0, &mut at);
        push_tone(&mut tap, 48000.0, 20.0, -26.0, &mut at);
        assert!((tap.read().integrated + 23.0).abs() < 0.1, "I {}", tap.read().integrated);
        assert!((tap.read().true_peak + 20.0).abs() < 0.1, "TP {}", tap.read().true_peak); // the highest since the start
    }

    #[test]
    fn loudness_reset_rate_change_and_silence() {
        let mut tap = MasterLoudness::new();
        tap.set_enabled(true);
        let mut at = 0;
        push_tone(&mut tap, 48000.0, 5.0, -12.0, &mut at);
        assert!((tap.read().integrated + 12.0).abs() < 0.1);

        // Reset: blank at once, then a measurement that knows nothing of what came before
        tap.reset();
        assert_eq!(tap.read(), Reading::default());
        push_tone(&mut tap, 48000.0, 5.0, -30.0, &mut at);
        assert!((tap.read().integrated + 30.0).abs() < 0.1 && (tap.read().true_peak + 30.0).abs() < 0.1);

        // another sample rate starts again too (the filters are made for the rate)
        at = 0;
        push_tone(&mut tap, 44100.0, 5.0, -18.0, &mut at);
        assert!((tap.read().integrated + 18.0).abs() < 0.1 && (tap.read().true_peak + 18.0).abs() < 0.1);

        // off: blank; on again: a fresh measurement
        tap.set_enabled(false);
        assert_eq!(tap.read(), Reading::default());
        tap.set_enabled(true);
        push_tone(&mut tap, 44100.0, 5.0, -40.0, &mut at);
        assert!((tap.read().integrated + 40.0).abs() < 0.1);

        // nothing but silence: nothing to show (the absolute gate), never a number like -120
        let mut quiet = MasterLoudness::new();
        quiet.set_enabled(true);
        let zeros = [0.0f32; 4800];
        for _ in 0..50 {
            quiet.push(&zeros, &zeros, 4800, 48000.0);
        }
        assert!(!measured(quiet.read().integrated) && !measured(quiet.read().true_peak));
    }
}
