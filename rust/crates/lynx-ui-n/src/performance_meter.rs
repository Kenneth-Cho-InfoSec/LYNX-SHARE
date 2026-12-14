//! Pure decisions of the CPU/performance meter in `src/ui/Toolbar.cpp`: the bar/graph geometry, the
//! paint-change signature, the realtime underrun state and the refresh/view choices. The JUCE component and
//! its painting stay in the host.

use crate::toolbar_layout::Look;
use crate::toolbar_misc::{peak_mark_x, Rect, HISTORY_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondView {
    VoiceCount,
    FramesPerSecond,
}

/// FL's "%d underruns": the driver's own count when it reports one (>= 0), else the estimate
/// (blocks over the deadline + late calls). Mirrors `RtStats::underrunCount`.
pub fn underrun_count(over_budget: u64, late_calls: u64, device_xruns: i32) -> u64 {
    if device_xruns >= 0 { device_xruns as u64 } else { over_budget + late_calls }
}

/// The CPU bar's box inside the panel (the upper row minus caption/value/underrun room).
pub fn bar_box(width: i32, height: i32, show_underruns: bool) -> Rect {
    let pad = if height < 50 { 1 } else { 4 };
    let row_h = (height / 2 - pad * 2).max(0);
    let mut x = 30;
    let mut right = width - 34;
    if show_underruns {
        right -= 26;
    }
    let w = (right - x).max(0);
    // reduced (2, 3)
    x += 2;
    let y = pad + 3;
    let h = (row_h - 6).max(0);
    let w = (w - 4).max(0);
    Rect::new(x, y, w, h)
}

/// The running graph under the bar (empty on the Live look or when the bar is too small).
pub fn graph_area(live_look: bool, bar: Rect) -> Rect {
    if live_look {
        return Rect::new(0, 0, 0, 0);
    }
    if bar.h >= 11 {
        // withTrimmedTop(6).reduced(1, 0)
        Rect::new(bar.x + 1, bar.y + 6, (bar.w - 2).max(0), (bar.h - 6).max(0))
    } else {
        Rect::new(0, 0, 0, 0)
    }
}

/// The rows the graph maps a 0..1 value over (at least 1).
pub fn graph_rows(graph: Rect) -> f32 {
    (graph.h as f32 - 1.0).max(1.0)
}

/// The paint signature: changes only when a pixel would change.
pub fn paint_signature(
    cpu_smoothed: f64,
    bar_width: i32,
    memory_bytes: i64,
    second_view: SecondView,
    fps: i32,
    voices: i32,
    cpu_history_count: usize,
    cpu_history: &[f32; HISTORY_SIZE],
    rows: f32,
) -> i64 {
    let mut sig = (cpu_smoothed * 100.0).round() as i64;
    sig = sig * 31 + (cpu_smoothed * bar_width as f64).round() as i64;
    sig = sig * 31 + (memory_bytes / (1024 * 1024));
    sig = sig * 31 + match second_view {
        SecondView::FramesPerSecond => 100000 + fps as i64,
        SecondView::VoiceCount => voices as i64,
    };
    sig = sig * 31 + (cpu_history_count.min(2) as i64);
    for (i, &v) in cpu_history.iter().enumerate() {
        let quant = (v as f64 * rows as f64).round() as i64;
        sig = sig.wrapping_mul(1000003).wrapping_add(quant * 7 + i as i64);
    }
    sig
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealtimeState {
    pub over_deadline: u64,
    pub late_calls: u64,
    pub device_underruns: i32,
    pub underruns: u64,
    pub peak_load: f64,
    pub last_glitch_at_ms: u32,
    pub glitch_shown: bool,
}

impl Default for RealtimeState {
    fn default() -> Self {
        Self {
            over_deadline: 0,
            late_calls: 0,
            device_underruns: -1,
            underruns: 0,
            peak_load: 0.0,
            last_glitch_at_ms: 0,
            glitch_shown: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealtimeUpdate {
    pub state: RealtimeState,
    pub changed: bool,
}

/// Apply one realtime stats sample. `now_ms` is a millisecond clock (like juce::Time::getMillisecondCounter()).
pub fn realtime_update(
    prev: RealtimeState,
    over: u64,
    late: u64,
    peak: f64,
    device: i32,
    now_ms: u32,
    bar_width: f32,
) -> RealtimeUpdate {
    let count = underrun_count(over, late, device);
    let mut last_glitch_at_ms = prev.last_glitch_at_ms;
    if over > prev.over_deadline || late > prev.late_calls || count > prev.underruns {
        last_glitch_at_ms = now_ms.max(1);
    }
    let glitch_lit = last_glitch_at_ms != 0 && now_ms.wrapping_sub(last_glitch_at_ms) < 5000;
    let changed = count != prev.underruns
        || peak_mark_x(bar_width, peak) != peak_mark_x(bar_width, prev.peak_load)
        || glitch_lit != prev.glitch_shown;
    RealtimeUpdate {
        state: RealtimeState {
            over_deadline: over,
            late_calls: late,
            device_underruns: device,
            underruns: count,
            peak_load: peak,
            last_glitch_at_ms,
            glitch_shown: glitch_lit,
        },
        changed,
    }
}

/// The glitch edge is still lit at `now_ms`.
pub fn glitch_lit(last_glitch_at_ms: u32, now_ms: u32) -> bool {
    last_glitch_at_ms != 0 && now_ms.wrapping_sub(last_glitch_at_ms) < 5000
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitState {
    pub live: f64,
    pub ahead: f64,
    pub last_live_ns: u64,
    pub last_ahead_ns: u64,
    pub last_audio_ns: u64,
}

/// Update the live/ahead CPU split from cumulative nanosecond counters.
pub fn split_update(prev: SplitState, live_ns: u64, ahead_ns: u64, audio_ns: u64) -> SplitState {
    let (mut live, mut ahead) = (prev.live, prev.ahead);
    if audio_ns > prev.last_audio_ns && live_ns >= prev.last_live_ns && ahead_ns >= prev.last_ahead_ns {
        let span = (audio_ns - prev.last_audio_ns) as f64;
        live = (live_ns - prev.last_live_ns) as f64 / span;
        ahead = (ahead_ns - prev.last_ahead_ns) as f64 / span;
    } else if audio_ns == prev.last_audio_ns {
        // nothing rendered since: no device running
        live = 0.0;
        ahead = 0.0;
    }
    SplitState { live, ahead, last_live_ns: live_ns, last_ahead_ns: ahead_ns, last_audio_ns: audio_ns }
}

/// Which area of the performance meter a point hits (for hints).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfHit {
    Cpu,
    Ram,
    Polyphony,
}

/// The hint strip's content for the performance meter (`PerformanceMeter::hintAt`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

/// Everything `hintAt` reads. Text fields follow the C++ members of the same meaning.
#[derive(Clone, Copy, Debug)]
pub struct PerfHintState<'a> {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub cpu: f64,
    pub peak_load: f64,
    pub underruns: u64,
    pub over_deadline: u64,
    pub late_calls: u64,
    pub split_live: f64,
    pub split_ahead: f64,
    pub memory: i64,
    pub voices: i32,
    pub peak_voices: i32,
    pub look: Look,
    pub smart_tip: &'a str,
    pub dropout_text: &'a str,
    pub driver_tip: &'a str,
    pub heaviest: &'a [&'a str],
}

fn part(text: &mut String, s: &str) {
    text.push_str("  ");
    text.push_str(s);
}

pub fn hint_at(s: &PerfHintState) -> PerfHint {
    let mut h = PerfHint::default();
    if s.y < s.height / 2 {
        if !s.smart_tip.is_empty() {
            h.text.push_str(s.smart_tip);
            h.text.push_str("  ");
        }
        h.text.push_str("CPU: how much of the audio deadline the processing takes; near 100% the sound breaks up");
        if s.underruns > 0 {
            part(&mut h.text, &format!("{} underruns (the sound broke up; red number)", s.underruns));
        }
        if s.over_deadline > 0 || s.late_calls > 0 {
            part(
                &mut h.text,
                &format!(
                    "{} audio blocks missed the deadline (crackles), the device called late {} times; log: audio-glitches.log",
                    s.over_deadline, s.late_calls
                ),
            );
        }
        if !s.heaviest.is_empty() {
            part(&mut h.text, &format!("Heaviest: {}", s.heaviest.join(", ")));
        }
        if !s.dropout_text.is_empty() {
            part(&mut h.text, s.dropout_text);
        }
        if s.underruns > 0 && !s.driver_tip.is_empty() {
            part(
                &mut h.text,
                &format!(
                    "Tip: Windows Audio (shared) drops out more easily; choose the ASIO driver \"{}\" in Options > Audio settings.",
                    s.driver_tip
                ),
            );
        }
        h.value = format!("{:.1}%", s.cpu * 100.0);
        if s.peak_load > 0.0 {
            h.value.push_str(&format!("  (peak {}%)", (s.peak_load * 100.0).round() as i64));
        }
        if s.split_ahead >= 0.0005 {
            part(
                &mut h.text,
                &format!(
                    "Live part {:.1}%, rendered ahead {:.1}% (together {:.1}% of one core).",
                    s.split_live * 100.0,
                    s.split_ahead * 100.0,
                    (s.split_live + s.split_ahead) * 100.0
                ),
            );
        }
        if s.look != Look::Live {
            part(&mut h.text, "The graph under the bar is the load over the last seconds.");
        }
        part(&mut h.text, "[Double-click] plugin performance monitor  [RMB] refresh rate");
        h.has_menu = true;
    } else if s.x < s.width * 58 / 100 {
        h.text = "RAM: memory used by LYNX SHARE (samples, plugins, undo history)".to_string();
        h.value = format!("{:.0} MB", s.memory as f64 / (1024.0 * 1024.0));
    } else {
        h.text =
            "Polyphony: voices being mixed now (notes sounding and still releasing, audio and automation clips playing)"
                .to_string();
        h.value = format!("{}  (max {})", s.voices, s.peak_voices);
    }
    h
}

pub fn perf_hit(x: i32, y: i32, width: i32, height: i32) -> PerfHit {
    if y < height / 2 {
        PerfHit::Cpu
    } else if x < width * 58 / 100 {
        PerfHit::Ram
    } else {
        PerfHit::Polyphony
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underrun_count_prefers_device() {
        assert_eq!(underrun_count(5, 3, 10), 10);
        assert_eq!(underrun_count(5, 3, 0), 0);
        assert_eq!(underrun_count(5, 3, -1), 8);
        // tests/FixedBlockTests118.inc: underrun_count_prefers_the_driver
        assert_eq!(underrun_count(3, 2, -1), 5);
        assert_eq!(underrun_count(3, 2, 0), 0);
        assert_eq!(underrun_count(0, 0, 7), 7);
    }

    #[test]
    fn bar_and_graph_geometry() {
        // 200x40, no underruns: pad 1 (h < 50), row1 = 20 - 2 = 18, box = (30+2, 1+3, 200-34-30-4, 18-6)
        let b = bar_box(200, 40, false);
        assert_eq!(b, Rect::new(32, 4, 132, 12));
        let g = graph_area(false, b);
        assert_eq!(g, Rect::new(33, 10, 130, 6));
        // 200x80: pad 4, row1 = 40 - 8 = 32
        let b2 = bar_box(200, 80, false);
        assert_eq!(b2, Rect::new(32, 7, 132, 26));
        let g2 = graph_area(false, b2);
        assert_eq!(g2.x, b2.x + 1);
        assert_eq!(g2.y, b2.y + 6);
        assert_eq!(g2.w, b2.w - 2);
        assert_eq!(g2.h, b2.h - 6);
        assert_eq!(graph_area(true, b2), Rect::new(0, 0, 0, 0));
        // a bar shorter than 11 px has no graph
        assert_eq!(graph_area(false, Rect::new(0, 0, 10, 10)), Rect::new(0, 0, 0, 0));
        // underruns eat 26 px
        let b3 = bar_box(200, 40, true);
        assert_eq!(b3.w, b.w - 26);
    }

    #[test]
    fn paint_signature_changes_on_visible_changes() {
        let h = [0.0f32; HISTORY_SIZE];
        let a = paint_signature(0.25, 100, 1024 * 1024 * 512, SecondView::VoiceCount, 60, 12, 10, &h, 20.0);
        let b = paint_signature(0.25, 100, 1024 * 1024 * 512, SecondView::VoiceCount, 60, 12, 10, &h, 20.0);
        assert_eq!(a, b);
        // cpu change
        assert_ne!(a, paint_signature(0.26, 100, 1024 * 1024 * 512, SecondView::VoiceCount, 60, 12, 10, &h, 20.0));
        // memory change (1 MB step matters)
        assert_ne!(a, paint_signature(0.25, 100, 1024 * 1024 * 513, SecondView::VoiceCount, 60, 12, 10, &h, 20.0));
        // view switch
        let fps = paint_signature(0.25, 100, 1024 * 1024 * 512, SecondView::FramesPerSecond, 60, 12, 10, &h, 20.0);
        assert_ne!(a, fps);
        // history row change
        let mut h2 = h;
        h2[HISTORY_SIZE - 1] = 0.5;
        assert_ne!(a, paint_signature(0.25, 100, 1024 * 1024 * 512, SecondView::VoiceCount, 60, 12, 10, &h2, 20.0));
    }

    #[test]
    fn realtime_update_tracks_glitches_and_changes() {
        let s = RealtimeState::default();
        let u = realtime_update(s, 0, 0, 0.0, -1, 1000, 100.0);
        assert!(!u.changed);
        assert_eq!(u.state.underruns, 0);
        // a new over-deadline block lights the glitch and bumps count
        let u2 = realtime_update(u.state, 1, 0, 0.5, -1, 2000, 100.0);
        assert!(u2.changed);
        assert!(u2.state.glitch_shown);
        assert_eq!(u2.state.underruns, 1);
        assert_eq!(u2.state.last_glitch_at_ms, 2000);
        // same counters but glitch still lit -> no change once shown
        let u3 = realtime_update(u2.state, 1, 0, 0.5, -1, 3000, 100.0);
        assert!(!u3.changed);
        assert!(u3.state.glitch_shown);
        // glitch expires
        let u4 = realtime_update(u2.state, 1, 0, 0.5, -1, 8000, 100.0);
        assert!(u4.changed);
        assert!(!u4.state.glitch_shown);
        // peak mark moving is a change
        let u5 = realtime_update(u4.state, 1, 0, 0.9, -1, 8100, 100.0);
        assert!(u5.changed);
        assert!(glitch_lit(100, 4000));
        assert!(!glitch_lit(100, 6000));
        assert!(!glitch_lit(0, 100));
    }

    #[test]
    fn split_update_tracks_live_and_ahead() {
        let s = SplitState::default();
        // counters are cumulative from zero, so the first sample is already a delta over 1000 ns
        let s = split_update(s, 100, 50, 1000);
        assert!((s.live - 0.1).abs() < 1e-9);
        assert!((s.ahead - 0.05).abs() < 1e-9);
        let s = split_update(s, 200, 100, 2000);
        assert!((s.live - 0.1).abs() < 1e-9);
        assert!((s.ahead - 0.05).abs() < 1e-9);
        // no device running (audio ns unchanged) clears the split
        let s = split_update(s, 200, 100, 2000);
        assert_eq!(s.live, 0.0);
        assert_eq!(s.ahead, 0.0);
        // counters going backwards keep previous split
        let s2 = SplitState { live: 0.2, ahead: 0.1, last_live_ns: 200, last_ahead_ns: 100, last_audio_ns: 2000 };
        let s3 = split_update(s2, 150, 100, 3000);
        assert_eq!(s3.live, 0.2);
        assert_eq!(s3.ahead, 0.1);
    }

    #[test]
    fn perf_hit_regions() {
        assert_eq!(perf_hit(10, 5, 200, 40), PerfHit::Cpu);
        assert_eq!(perf_hit(10, 30, 200, 40), PerfHit::Ram);
        assert_eq!(perf_hit(150, 30, 200, 40), PerfHit::Polyphony);
        // boundary: 58% of width
        assert_eq!(perf_hit(116, 30, 200, 40), PerfHit::Polyphony); // 116 < 116 is false
        assert_eq!(perf_hit(115, 30, 200, 40), PerfHit::Ram);
    }

    fn hint_state<'a>() -> PerfHintState<'a> {
        PerfHintState {
            x: 10,
            y: 5,
            width: 200,
            height: 40,
            cpu: 0.25,
            peak_load: 0.0,
            underruns: 0,
            over_deadline: 0,
            late_calls: 0,
            split_live: 0.0,
            split_ahead: 0.0,
            memory: 512 * 1024 * 1024,
            voices: 12,
            peak_voices: 40,
            look: Look::Fl,
            smart_tip: "",
            dropout_text: "",
            driver_tip: "",
            heaviest: &[],
        }
    }

    #[test]
    fn cpu_hint_text_and_value() {
        let h = hint_at(&hint_state());
        assert!(h.text.starts_with("CPU: how much of the audio deadline"));
        assert!(h.text.ends_with("[Double-click] plugin performance monitor  [RMB] refresh rate"));
        assert!(h.text.contains("The graph under the bar"));
        assert_eq!(h.value, "25.0%");
        assert!(h.has_menu);

        // the Live look has no graph note
        let mut s = hint_state();
        s.look = Look::Live;
        assert!(!hint_at(&s).text.contains("The graph under the bar"));

        // a peak is shown only when there is one
        s.peak_load = 0.456;
        assert_eq!(hint_at(&s).value, "25.0%  (peak 46%)");
    }

    #[test]
    fn cpu_hint_lists_glitches() {
        let mut s = hint_state();
        s.underruns = 7;
        s.over_deadline = 3;
        s.late_calls = 2;
        s.heaviest = &["Serum", "Kick"];
        s.dropout_text = "Driver dropped out.";
        s.driver_tip = "Focusrite USB ASIO";
        let h = hint_at(&s);
        assert!(h.text.contains("7 underruns (the sound broke up; red number)"));
        assert!(h.text.contains("3 audio blocks missed the deadline (crackles), the device called late 2 times; log: audio-glitches.log"));
        assert!(h.text.contains("Heaviest: Serum, Kick"));
        assert!(h.text.contains("Driver dropped out."));
        assert!(h.text.contains("choose the ASIO driver \"Focusrite USB ASIO\""));
        // the driver tip needs at least one underrun
        let mut s2 = s;
        s2.underruns = 0;
        assert!(!hint_at(&s2).text.contains("ASIO driver"));
        // and a driver name
        let mut s3 = s;
        s3.driver_tip = "";
        assert!(!hint_at(&s3).text.contains("ASIO driver"));
    }

    #[test]
    fn cpu_hint_smart_tip_and_split() {
        let mut s = hint_state();
        s.smart_tip = "Close the plugin editor to save CPU.";
        s.split_live = 0.2;
        s.split_ahead = 0.1;
        let h = hint_at(&s);
        assert!(h.text.starts_with("Close the plugin editor to save CPU.  CPU:"));
        assert!(h.text.contains("Live part 20.0%, rendered ahead 10.0% (together 30.0% of one core)."));
        // below 0.05% the split is not worth a hint
        s.split_ahead = 0.0004;
        assert!(!hint_at(&s).text.contains("rendered ahead"));
        s.split_ahead = 0.0005;
        assert!(hint_at(&s).text.contains("rendered ahead"));
    }

    #[test]
    fn ram_and_polyphony_hints() {
        let mut s = hint_state();
        s.y = 30;
        s.x = 115; // 200 * 58 / 100 = 116
        let ram = hint_at(&s);
        assert_eq!(ram.text, "RAM: memory used by LYNX SHARE (samples, plugins, undo history)");
        assert_eq!(ram.value, "512 MB");
        assert!(!ram.has_menu);

        s.x = 116;
        let poly = hint_at(&s);
        assert!(poly.text.starts_with("Polyphony: voices being mixed now"));
        assert_eq!(poly.value, "12  (max 40)");
        assert!(!poly.has_menu);
    }
}
