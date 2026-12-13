//! Non-drawing logic of `src/ui/ProjectLoading.cpp`: which importer reads a project file, the progress panel's
//! geometry and the load log's text. The panel's widgets, the worker threads, the plugin host and the engine calls stay
//! with the host.

use crate::geom::Rect;

/// What reads a project file: the importers of `lynx-formats` (the FLP reader is `flp_import` / `flp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSource {
    /// An FL Studio Mobile project, a BandLab project or a tracker module: no third-party plugins.
    None,
    Lmms,
    Ableton,
    DawProject,
    Flp,
}

/// The importer for a file name (its last extension, case ignored). Anything not listed is an FLP.
pub fn project_source(file_name: &str) -> ProjectSource {
    let ext = file_name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "flm" | "songtmpl" | "blx" | "mod" | "xm" | "s3m" | "it" => ProjectSource::None,
        "mmp" | "mmpz" => ProjectSource::Lmms,
        "als" => ProjectSource::Ableton,
        "dawproject" => ProjectSource::DawProject,
        _ => ProjectSource::Flp,
    }
}

/// A plugin module slower than this offers "Continue without it".
pub const SLOW_SECONDS: f64 = 8.0;

/// Whether the wait line offers to continue without the starting plugin.
pub fn is_slow_wait(seconds: f64) -> bool {
    seconds >= SLOW_SECONDS
}

/// The progress panel's height: two lines, or three while a slow plugin starts.
pub fn panel_height(slow_wait: bool) -> i32 {
    if slow_wait { 158 } else { 104 }
}

/// The panel's box, centred in the component: at most 480 px and 32 px in from the sides.
pub fn panel_bounds(width: i32, height: i32, slow_wait: bool) -> Rect {
    let w = 480.min(width - 32);
    let h = panel_height(slow_wait);
    Rect::new((width - w) / 2, (height - h) / 2, w, h)
}

/// The bar's fraction: clamped to 0..1.
pub fn progress_fraction(shown: f64) -> f64 {
    shown.clamp(0.0, 1.0)
}

/// The bar only moves forward: the shown value follows the target up, never down.
pub fn shown_progress(shown: f64, target: f64) -> f64 {
    shown.max(target)
}

/// What the panel prints beside the bar: "<n> %" and the status line; two lines for the status while waiting.
pub fn percent_text(fraction: f64) -> String {
    format!("{} %", (fraction * 100.0).round() as i32)
}

pub fn status_lines(slow_wait: bool) -> i32 {
    if slow_wait { 2 } else { 1 }
}

/// The samples' memory as `SampleLibrary::memoryUse` reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryUse {
    pub samples: i64,
    pub sample_bytes: i64,
    pub mapped_samples: i64,
    pub mapped_bytes: i64,
    pub stretched: i64,
    pub stretched_bytes: i64,
    pub stretched_mapped: i64,
    pub stretched_mapped_bytes: i64,
    pub locked_stretched_bytes: i64,
}

fn mb(bytes: i64) -> String {
    format!("{:.1}", bytes as f64 / 1048576.0)
}

/// The one load.log line about memory: the process's private / working-set bytes and the samples' share of them.
pub fn memory_line(private_bytes: i64, working_set_bytes: i64, use_: &MemoryUse) -> String {
    let mut text = format!(
        "memory: private {} MB, working set {} MB; samples in RAM {} ({} MB), mapped {} ({} MB), stretched copies {} ({} MB",
        mb(private_bytes),
        mb(working_set_bytes),
        use_.samples,
        mb(use_.sample_bytes),
        use_.mapped_samples,
        mb(use_.mapped_bytes),
        use_.stretched,
        mb(use_.stretched_bytes)
    );
    // round 190gn (A2): of them mapped from the disk cache, and how much of that is resident and locked
    if use_.stretched_mapped > 0 {
        text.push_str(&format!(
            ", of them mapped {} ({} MB, locked {} MB)",
            use_.stretched_mapped,
            mb(use_.stretched_mapped_bytes),
            mb(use_.locked_stretched_bytes)
        ));
    }
    text.push(')');
    text
}

/// The log file after an open: the last few opens, newest at the end (the oldest cut when it grows past 60000 bytes,
/// keeping the last 40000). `timestamp` is the open's time, `table` the load trace's table.
pub fn append_load_log(previous: &str, timestamp: &str, table: &str, memory: &str) -> String {
    let mut text = previous.to_owned();
    if text.len() > 60000 {
        let mut cut = text.len() - 40000;
        while cut < text.len() && !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = text[cut..].to_owned();
    }
    text.push_str(timestamp);
    text.push('\n');
    text.push_str(table);
    text.push_str(memory);
    text.push_str("\n\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_importers() {
        assert_eq!(project_source("song.flp"), ProjectSource::Flp);
        assert_eq!(project_source("song.FLP"), ProjectSource::Flp);
        assert_eq!(project_source("mobile.flm"), ProjectSource::None);
        assert_eq!(project_source("band.blx"), ProjectSource::None);
        assert_eq!(project_source("tracker.it"), ProjectSource::None);
        assert_eq!(project_source("lmms.mmpz"), ProjectSource::Lmms);
        assert_eq!(project_source("live set.als"), ProjectSource::Ableton);
        assert_eq!(project_source("x.dawproject"), ProjectSource::DawProject);
        assert_eq!(project_source("no extension"), ProjectSource::Flp);
    }

    #[test]
    fn panel_geometry() {
        assert_eq!(panel_height(false), 104);
        assert_eq!(panel_height(true), 158);
        assert_eq!(panel_bounds(800, 600, false), Rect::new(160, 248, 480, 104));
        // narrow: 32 px in from the sides
        assert_eq!(panel_bounds(400, 200, true), Rect::new(16, 21, 368, 158));
        assert!(is_slow_wait(8.0) && !is_slow_wait(7.9));
        assert_eq!(progress_fraction(-1.0), 0.0);
        assert_eq!(progress_fraction(2.0), 1.0);
        assert_eq!(shown_progress(0.4, 0.2), 0.4);
        assert_eq!(shown_progress(0.4, 0.6), 0.6);
        assert_eq!(percent_text(0.1234), "12 %");
        assert_eq!(status_lines(false), 1);
        assert_eq!(status_lines(true), 2);
    }

    #[test]
    fn log_text() {
        let use_ = MemoryUse { samples: 10, sample_bytes: 2 * 1048576, mapped_samples: 3, mapped_bytes: 1048576, stretched: 2, stretched_bytes: 1048576, ..Default::default() };
        assert_eq!(
            memory_line(4 * 1048576, 6 * 1048576, &use_),
            "memory: private 4.0 MB, working set 6.0 MB; samples in RAM 10 (2.0 MB), mapped 3 (1.0 MB), stretched copies 2 (1.0 MB)"
        );
        let mapped = MemoryUse { stretched_mapped: 1, stretched_mapped_bytes: 1048576, locked_stretched_bytes: 524288, ..use_ };
        assert!(memory_line(0, 0, &mapped).ends_with(", of them mapped 1 (1.0 MB, locked 0.5 MB))"));
        // the log keeps the last 40000 bytes once it is over 60000
        let old = "x".repeat(70000);
        let text = append_load_log(&old, "2026-01-01 10:00", "open: x\ntotal: 1 ms\n", "memory: ()");
        assert_eq!(text.len(), 40000 + "2026-01-01 10:00\n".len() + "open: x\ntotal: 1 ms\n".len() + "memory: ()".len() + 2);
        assert!(text.ends_with("memory: ()\n\n"));
        // a cut inside a multi-byte character moves to the next boundary instead of panicking
        let multibyte = format!("a{}", "é".repeat(40000));
        let text = append_load_log(&multibyte, "t", "", "m");
        assert!(text.ends_with("t\nm\n\n"));
        assert!(text.is_char_boundary(0));
    }
}
