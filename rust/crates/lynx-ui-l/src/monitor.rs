//! Port of the JUCE-free logic of `src/ui/PluginMonitorWindow.cpp`: the dropout line, the
//! millisecond read-outs and the load colours' thresholds. The monitor table, measuring and the
//! audio engine are host glue. `DropoutInfo` and its cause mirror `AudioEngine.h` and
//! `core/Dropouts.h`, which are not ported yet.

use crate::dropouts::{Cause, DropoutInfo};
/// A decimal with `digits` places, rounded half away from zero as JUCE's String(value, digits).
fn fixed(value: f64, digits: u32) -> String {
    let scale = 10f64.powi(digits as i32);
    let rounded = (value * scale).round() / scale;
    format!("{rounded:.*}", digits as usize)
}

/// A call's length: "-" for none, two decimals under 10 ms, one above.
pub fn milliseconds(ms: f64) -> String {
    if ms < 0.005 {
        "-".to_owned()
    } else if ms < 10.0 {
        format!("{} ms", fixed(ms, 2))
    } else {
        format!("{} ms", fixed(ms, 1))
    }
}

/// A load as the table shows it: "-" under 0.05 %, one decimal under 10 %, else whole %.
pub fn percent(v: f64) -> String {
    if v < 0.05 {
        "-".to_owned()
    } else if v < 10.0 {
        format!("{}%", fixed(v, 1))
    } else {
        format!("{}%", v.round() as i64)
    }
}

/// The fraction of the "Now" bar filled: current load clamped to one core.
pub fn load_bar_fraction(current: f64) -> f64 {
    (current / 100.0).clamp(0.0, 1.0)
}

/// Longest turns red at half the audio buffer or more (and only with a known buffer).
pub fn longest_is_hot(longest_ms: f64, buffer_ms: f64) -> bool {
    buffer_ms > 0.0 && longest_ms >= 0.5 * buffer_ms
}

/// The Peak cell is red from 60 %.
pub fn peak_is_hot(peak: f64) -> bool {
    peak >= 60.0
}

/// The header columns, in order: Plugin, Where, Now, Average, Peak, Longest, Spikes.
pub const MONITOR_COLUMNS: [&str; 7] = ["Plugin", "Where", "Now", "Average", "Peak", "Longest", "Spikes"];

/// The sort a header click asks for (the Where column sorts by name, as in the C++ table).
pub fn sort_for_monitor_column(column: usize) -> Option<crate::hosts::MonitorSort> {
    use crate::hosts::MonitorSort;
    Some(match column {
        0 | 1 => MonitorSort::Name,
        2 => MonitorSort::Current,
        3 => MonitorSort::Average,
        4 => MonitorSort::Peak,
        5 => MonitorSort::Longest,
        6 => MonitorSort::Spikes,
        _ => return None,
    })
}

/// The seven column rects `(x, width)` for a table `width` px wide (the C++ `columns()`).
pub fn monitor_columns(width: i32) -> [(i32, i32); 7] {
    let num = 84;
    let name = (120).max((width - 5 * num) * 45 / 100);
    let x = [0, name, width - 5 * num, width - 4 * num + 20, width - 3 * num, width - 2 * num, width - num];
    let w = [name, width - name - 5 * num, num + 20, num - 20, num, num, num];
    std::array::from_fn(|i| (x[i], w[i]))
}

pub const MONITOR_HEADER_HEIGHT: i32 = 24;
pub const MONITOR_ROW_HEIGHT: i32 = 22;

/// The table's ideal height: header + at least one row.
pub fn monitor_ideal_height(row_count: usize) -> i32 {
    MONITOR_HEADER_HEIGHT + (row_count.max(1) as i32) * MONITOR_ROW_HEIGHT
}

/// The load colour's band: low under 25 %, mid under 60 %, else the clip colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadLevel {
    Low,
    Mid,
    Clip,
}

pub fn load_level(load: f64) -> LoadLevel {
    if load < 25.0 {
        LoadLevel::Low
    } else if load < 60.0 {
        LoadLevel::Mid
    } else {
        LoadLevel::Clip
    }
}

/// The dropouts in a sentence or two (empty: none yet).
pub fn describe_dropout_info(d: &DropoutInfo) -> String {
    if d.count == 0 {
        return String::new();
    }
    let mut text = format!(
        "Dropouts since the start: {} (the last {} s ago).",
        d.count, d.seconds_ago
    );
    let load = (d.load * 100.0).round() as i64;
    if d.cause == Cause::System {
        text.push_str(&format!(
            " Cause: driver or system latency (the load was only {load}%). Try a larger buffer or another driver."
        ));
    } else if !d.slowest.is_empty() {
        text.push_str(&format!(
            " Cause: the processing took longer than the buffer ({} ms). Slowest in that block: {} ({} ms).",
            fixed(d.buffer_ms, 1),
            d.slowest,
            fixed(d.slowest_ms, 1)
        ));
    } else {
        text.push_str(&format!(
            " Cause: the processing came near the buffer's limit ({load}%). Try a larger buffer, or freeze the heaviest channels."
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn milliseconds_switch_at_ten() {
        assert_eq!(milliseconds(0.0), "-");
        assert_eq!(milliseconds(0.0049), "-");
        assert_eq!(milliseconds(0.005), "0.01 ms");
        assert_eq!(milliseconds(9.999), "10.00 ms");
        assert_eq!(milliseconds(10.0), "10.0 ms");
        assert_eq!(milliseconds(123.456), "123.5 ms");
    }

    #[test]
    fn load_bands() {
        assert_eq!(load_level(0.0), LoadLevel::Low);
        assert_eq!(load_level(24.9), LoadLevel::Low);
        assert_eq!(load_level(25.0), LoadLevel::Mid);
        assert_eq!(load_level(59.9), LoadLevel::Mid);
        assert_eq!(load_level(60.0), LoadLevel::Clip);
    }

    #[test]
    fn percent_and_hot_rules() {
        assert_eq!(percent(0.0), "-");
        assert_eq!(percent(0.04), "-");
        assert_eq!(percent(0.05), "0.1%");
        assert_eq!(percent(9.96), "10.0%");
        assert_eq!(percent(10.0), "10%");
        assert_eq!(percent(61.6), "62%");
        assert_eq!(load_bar_fraction(50.0), 0.5);
        assert_eq!(load_bar_fraction(250.0), 1.0);
        assert_eq!(load_bar_fraction(-1.0), 0.0);
        assert!(longest_is_hot(2.7, 5.33));
        assert!(!longest_is_hot(2.6, 5.33));
        assert!(!longest_is_hot(99.0, 0.0));
        assert!(peak_is_hot(60.0) && !peak_is_hot(59.9));
        use crate::hosts::MonitorSort;
        assert_eq!(sort_for_monitor_column(1), Some(MonitorSort::Name));
        assert_eq!(sort_for_monitor_column(6), Some(MonitorSort::Spikes));
        assert_eq!(sort_for_monitor_column(7), None);
        let cols = monitor_columns(840);
        assert_eq!(cols[0], (0, 189));
        assert_eq!(cols[6], (756, 84));
        assert_eq!(monitor_ideal_height(0), 46);
        assert_eq!(monitor_ideal_height(3), 24 + 66);
    }

    #[test]
    fn dropout_sentences() {
        assert_eq!(describe_dropout_info(&DropoutInfo::default()), "");
        let system = DropoutInfo {
            count: 3,
            seconds_ago: 12,
            cause: Cause::System,
            load: 0.42,
            ..Default::default()
        };
        assert_eq!(
            describe_dropout_info(&system),
            "Dropouts since the start: 3 (the last 12 s ago). Cause: driver or system latency (the load was only 42%). \
             Try a larger buffer or another driver."
        );
        let slow = DropoutInfo {
            count: 1,
            seconds_ago: 2,
            cause: Cause::Processing,
            slowest: "Insert 2 / 1 Serum".to_owned(),
            slowest_ms: 8.25,
            buffer_ms: 5.33,
            load: 1.2,
            ..Default::default()
        };
        assert_eq!(
            describe_dropout_info(&slow),
            "Dropouts since the start: 1 (the last 2 s ago). Cause: the processing took longer than the buffer (5.3 ms). \
             Slowest in that block: Insert 2 / 1 Serum (8.3 ms)."
        );
        let near = DropoutInfo { count: 2, seconds_ago: 1, load: 0.94, ..Default::default() };
        assert!(describe_dropout_info(&near).contains("near the buffer's limit (94%)"));
    }
}
