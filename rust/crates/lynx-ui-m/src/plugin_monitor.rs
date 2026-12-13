//! Port of the rules of `src/ui/PluginMonitorWindow.cpp`: the numbers' text and colours, the dropout sentence, the
//! table's columns and the row descriptions.
//!
//! The JUCE table, labels and viewport are the host's.

pub use crate::window_host::Rect;

/// A load figure as the table shows it: "-" under 0.05 %, one decimal under 10 %, else whole percent.
pub fn percent(v: f64) -> String {
    if v < 0.05 {
        "-".into()
    } else if v < 10.0 {
        format!("{v:.1}%")
    } else {
        format!("{}%", v.round() as i64)
    }
}

/// A call's length: "-" for none, two decimals under 10 ms, else one.
pub fn milliseconds(ms: f64) -> String {
    if ms < 0.005 {
        "-".into()
    } else if ms < 10.0 {
        format!("{ms:.2} ms")
    } else {
        format!("{ms:.1} ms")
    }
}

/// The colour band of a load: under 25 % low, under 60 % mid, else the clip colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadColour {
    Low,
    Mid,
    Clip,
}

pub fn load_colour(v: f64) -> LoadColour {
    if v < 25.0 {
        LoadColour::Low
    } else if v < 60.0 {
        LoadColour::Mid
    } else {
        LoadColour::Clip
    }
}

/// Why a dropout happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cause {
    #[default]
    Processing,
    System,
}

/// The dropouts since the start, as `AudioEngine::DropoutInfo` gives them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropoutInfo {
    pub count: i64,
    pub seconds_ago: i64,
    pub load: f64,
    pub cause: Cause,
    pub slowest: String,
    pub slowest_ms: f64,
    pub buffer_ms: f64,
}

/// The dropouts in a sentence or two (empty: none yet): how many, when the last one was, and why (the processing,
/// naming the slowest call of that block, or the driver / system while the load was low, with what to try).
pub fn describe_dropout_info(d: &DropoutInfo) -> String {
    if d.count == 0 {
        return String::new();
    }
    let load = (d.load * 100.0).round() as i64;
    let mut text = format!("Dropouts since the start: {} (the last {} s ago).", d.count, d.seconds_ago);
    if d.cause == Cause::System {
        text.push_str(&format!(
            " Cause: driver or system latency (the load was only {load}%). Try a larger buffer or another driver."
        ));
    } else if !d.slowest.is_empty() {
        text.push_str(&format!(
            " Cause: the processing took longer than the buffer ({:.1} ms). Slowest in that block: {} ({:.1} ms).",
            d.buffer_ms, d.slowest, d.slowest_ms
        ));
    } else {
        text.push_str(&format!(
            " Cause: the processing came near the buffer's limit ({load}%). Try a larger buffer, or freeze the heaviest channels."
        ));
    }
    text
}

/// What a row measures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub key: u64,
    pub name: String,
    pub where_: String,
    pub plugin: bool,
    pub channel: i32,
    pub track: i32,
    pub slot: i32,
}

/// One measured plugin / channel / insert.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub source: Source,
    pub current: f64,
    pub average: f64,
    pub peak: f64,
    pub longest_ms: f64,
    pub spikes: u64,
}

/// The table's sortable columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Where,
    Current,
    Average,
    Peak,
    Longest,
    Spikes,
}

/// The sort each column asks for (the "Where" column is not sortable: it asks for the name).
pub const fn sort_keys() -> [SortBy; 7] {
    [SortBy::Name, SortBy::Name, SortBy::Current, SortBy::Average, SortBy::Peak, SortBy::Longest, SortBy::Spikes]
}

pub const HEADER_HEIGHT: i32 = 24;
pub const ROW_HEIGHT: i32 = 22;
pub const COLUMN_COUNT: usize = 7;

/// The seven columns of the table at `width` x `height`.
pub fn columns(width: i32, height: i32) -> [Rect; COLUMN_COUNT] {
    let num = 84;
    let name = (width - 5 * num).max(120) * 45 / 100;
    [
        Rect::new(0, 0, name, height),
        Rect::new(name, 0, width - name - 5 * num, height),
        Rect::new(width - 5 * num, 0, num + 20, height),
        Rect::new(width - 4 * num + 20, 0, num - 20, height),
        Rect::new(width - 3 * num, 0, num, height),
        Rect::new(width - 2 * num, 0, num, height),
        Rect::new(width - num, 0, num, height),
    ]
}

/// The table's height for `rows` (at least one row's room).
pub fn ideal_height(rows: usize) -> i32 {
    HEADER_HEIGHT + rows.max(1) as i32 * ROW_HEIGHT
}

/// "Plugins only": keep the third-party plugins.
pub fn plugins_only(rows: Vec<Row>) -> Vec<Row> {
    rows.into_iter().filter(|r| r.source.plugin).collect()
}

/// A row's "Where" text: the channel and its name, or the insert and its slot.
pub fn describe_source(source: &Source, channel_name: &str) -> String {
    if source.channel >= 0 {
        let mut text = format!("Channel {}", source.channel + 1);
        if !channel_name.is_empty() && channel_name != source.name {
            text.push_str(" - ");
            text.push_str(channel_name);
        }
        return text;
    }
    let track = if source.track == 0 { "Master".to_string() } else { format!("Insert {}", source.track) };
    format!("{track}  ·  slot {}", source.slot + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(percent(0.0), "-");
        assert_eq!(percent(0.049), "-");
        assert_eq!(percent(0.05), "0.1%");
        assert_eq!(percent(9.94), "9.9%");
        assert_eq!(percent(10.0), "10%");
        assert_eq!(percent(59.6), "60%");
        assert_eq!(milliseconds(0.0), "-");
        assert_eq!(milliseconds(1.234), "1.23 ms");
        assert_eq!(milliseconds(12.34), "12.3 ms");
        assert_eq!(load_colour(0.0), LoadColour::Low);
        assert_eq!(load_colour(24.9), LoadColour::Low);
        assert_eq!(load_colour(25.0), LoadColour::Mid);
        assert_eq!(load_colour(60.0), LoadColour::Clip);
    }

    #[test]
    fn dropout_sentences() {
        assert_eq!(describe_dropout_info(&DropoutInfo::default()), "");
        let system = DropoutInfo { count: 2, seconds_ago: 14, load: 0.23, cause: Cause::System, ..Default::default() };
        assert!(describe_dropout_info(&system).contains("driver or system latency (the load was only 23%)"));
        let slow = DropoutInfo {
            count: 1,
            seconds_ago: 3,
            load: 0.5,
            cause: Cause::Processing,
            slowest: "Serum".into(),
            slowest_ms: 12.0,
            buffer_ms: 10.7,
        };
        let text = describe_dropout_info(&slow);
        assert!(text.contains("(10.7 ms)") && text.contains("Serum (12.0 ms)"));
        let near = DropoutInfo { count: 1, seconds_ago: 3, load: 0.9, ..Default::default() };
        assert!(describe_dropout_info(&near).contains("near the buffer's limit (90%)"));
    }

    #[test]
    fn columns_and_rows() {
        let cols = columns(840, 400);
        assert_eq!(cols[0].w, 189); // (840 - 420) * 45 / 100
        assert_eq!(cols[1], Rect::new(189, 0, 231, 400));
        assert_eq!(cols[6], Rect::new(756, 0, 84, 400));
        assert_eq!(cols[0].w + cols[1].w + 5 * 84, 840);
        assert_eq!(ideal_height(0), HEADER_HEIGHT + ROW_HEIGHT);
        assert_eq!(ideal_height(3), HEADER_HEIGHT + 3 * ROW_HEIGHT);
        assert_eq!(sort_keys()[1], SortBy::Name);

        let channel = Source { channel: 2, name: "Kick".into(), ..Default::default() };
        assert_eq!(describe_source(&channel, "Kick"), "Channel 3");
        assert_eq!(describe_source(&channel, "Bass drum"), "Channel 3 - Bass drum");
        let insert = Source { channel: -1, track: 4, slot: 1, ..Default::default() };
        assert_eq!(describe_source(&insert, ""), "Insert 4  ·  slot 2");
        assert_eq!(describe_source(&Source { track: 0, ..insert }, ""), "Master  ·  slot 2");

        let rows = vec![
            Row { source: Source { plugin: true, ..Default::default() }, ..Default::default() },
            Row::default(),
        ];
        assert_eq!(plugins_only(rows).len(), 1);
    }
}
