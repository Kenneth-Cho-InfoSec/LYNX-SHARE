//! Port of `src/core/PluginScanPolicy.h`: how long the plugin scan waits for the child that describes one plugin
//! file, and how it watches a child that is still working.
//!
//! A file can hold many plugins (a Waves shell declares hundreds of classes, each created and initialised to be
//! described), so the limit grows with the class count the child reports. Past the limit the parent only gives up on a
//! child that has done nothing for [`STALL_MS`], or that has been busy for [`BUSY_CAP_MS`]. The format of a file the
//! scan could not describe, and the stamp of the LV2 folders, are here too.

pub const BASE_TIMEOUT_MS: i64 = 30_000;
pub const PER_CLASS_MS: i64 = 2_000;
pub const MAX_TIMEOUT_MS: i64 = 45 * 60 * 1000;

/// The scan limit for a file holding `classes` plugins (0 or 1: the base limit).
pub fn timeout_ms(classes: i64) -> i64 {
    if classes <= 1 {
        return BASE_TIMEOUT_MS;
    }
    (BASE_TIMEOUT_MS + (classes - 1).saturating_mul(PER_CLASS_MS)).min(MAX_TIMEOUT_MS)
}

/// What the scan child reports about its work: CPU time, bytes read, page faults and visible windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChildActivity {
    pub cpu_ms: i64,
    pub read_bytes: i64,
    pub faults: i64,
    pub windows: i32,
}

pub const STALL_MS: i64 = BASE_TIMEOUT_MS;
pub const BUSY_CAP_MS: i64 = 5 * 60 * 1000;
pub const BUSY_CPU_PERCENT: i64 = 5;
pub const BUSY_READ_BYTES: i64 = 1 << 20;
pub const BUSY_FAULTS: i64 = 256;

/// Whether the child did something between two reports `interval_ms` apart.
pub fn child_worked(before: &ChildActivity, now: &ChildActivity, interval_ms: i64) -> bool {
    now.windows > 0
        || (now.cpu_ms - before.cpu_ms) * 100 >= BUSY_CPU_PERCENT * interval_ms.max(1)
        || now.read_bytes - before.read_bytes >= BUSY_READ_BYTES
        || now.faults - before.faults >= BUSY_FAULTS
}

/// One scan child, from the parent's side: the limit for its file and the time it last did something.
#[derive(Clone, Debug)]
pub struct ChildWatch {
    base: i64,
    stall_limit: i64,
    cap_limit: i64,
    classes: i64,
    last: ChildActivity,
    last_at: i64,
    last_work: i64,
    seen: bool,
}

impl Default for ChildWatch {
    fn default() -> Self {
        Self::new(BASE_TIMEOUT_MS, STALL_MS, BUSY_CAP_MS)
    }
}

impl ChildWatch {
    pub fn new(base_ms: i64, stall: i64, cap: i64) -> Self {
        Self { base: base_ms, stall_limit: stall, cap_limit: cap, classes: 0, last: ChildActivity::default(), last_at: 0, last_work: -1, seen: false }
    }

    /// The number of plugins in the file, once the child has said it.
    pub fn set_classes(&mut self, count: i64) {
        self.classes = count;
    }

    /// A report of the child at `elapsed_ms` after its start.
    pub fn report(&mut self, elapsed_ms: i64, now: ChildActivity) {
        if self.seen && child_worked(&self.last, &now, elapsed_ms - self.last_at) {
            self.last_work = elapsed_ms;
        }
        self.last = now;
        self.last_at = elapsed_ms;
        self.seen = true;
    }

    pub fn limit_ms(&self) -> i64 {
        let extra = if self.classes > 1 { (self.classes - 1).saturating_mul(PER_CLASS_MS).min(MAX_TIMEOUT_MS) } else { 0 };
        (self.base + extra).min(MAX_TIMEOUT_MS)
    }

    /// True once the child should be killed.
    pub fn expired(&self, elapsed_ms: i64) -> bool {
        let limit = self.limit_ms();
        if elapsed_ms < limit {
            return false;
        }
        self.last_work < 0 || elapsed_ms - self.last_work >= self.stall_limit || elapsed_ms >= limit.max(self.cap_limit)
    }

    /// Why it was killed, for scan-failures.log.
    pub fn why(&self, elapsed_ms: i64) -> &'static str {
        if self.last_work >= 0 && elapsed_ms - self.last_work < self.stall_limit {
            "still busy at the limit"
        } else if self.last_work >= 0 {
            "stopped working"
        } else {
            "no sign of work"
        }
    }

    pub fn last_work_ms(&self) -> i64 {
        self.last_work
    }
}

/// The format a file the scan could not describe belongs to, for the Plugin Manager's "Failed to load" rows. The
/// names are the hosts' format names (JUCE's, and "VST" for VST2).
pub fn format_of_file(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    let lower = lower.trim_end_matches(['/', '\\']);
    let ends = |tail: &str| lower.len() >= tail.len() && lower.ends_with(tail);
    if lower.starts_with("lv2-folders:") || ends(".lv2") || lower.contains("://") || lower.starts_with("urn:") {
        return "LV2";
    }
    if ends(".clap") {
        return "CLAP";
    }
    if ends(".vst3") {
        return "VST3";
    }
    if ends(".dll") || ends(".so") || ends(".vst") {
        return "VST";
    }
    if ends(".component") {
        return "AudioUnit";
    }
    "VST3"
}

/// What the LV2 folders hold: each bundle and the date of its newest `.ttl`, in any order the disk lists them. An LV2
/// plugin has no file of its own to compare, so this text stands for all of them.
pub fn lv2_stamp(bundles: &[(String, i64)]) -> String {
    let mut sorted = bundles.to_vec();
    sorted.sort();
    let mut stamp = String::new();
    for (path, newest_ttl) in sorted {
        stamp.push_str(&path);
        stamp.push('|');
        stamp.push_str(&newest_ttl.to_string());
        stamp.push('\n');
    }
    stamp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(cpu_ms: i64, read_bytes: i64, faults: i64, windows: i32) -> ChildActivity {
        ChildActivity { cpu_ms, read_bytes, faults, windows }
    }

    // tests/VocalLevel107Tests.inc
    #[test]
    fn scan_waits_longer_for_files_with_many_plugins() {
        assert_eq!(timeout_ms(0), 30_000);
        assert_eq!(timeout_ms(1), 30_000);
        assert_eq!(timeout_ms(2), 32_000);
        assert_eq!(timeout_ms(400), 30_000 + 399 * 2_000);
        assert!(timeout_ms(400) > 10 * 60 * 1000);
        assert_eq!(timeout_ms(100_000), MAX_TIMEOUT_MS);
        assert_eq!(timeout_ms(1 << 30), MAX_TIMEOUT_MS);
    }

    // tests/Flvsti190fwTests.inc
    #[test]
    fn scan_child_work_is_cpu_reads_faults_or_a_window() {
        assert!(child_worked(&act(1000, 0, 0, 0), &act(1025, 0, 0, 0), 500));
        assert!(!child_worked(&act(1000, 0, 0, 0), &act(1024, 0, 0, 0), 500));
        assert!(!child_worked(&act(1000, 0, 0, 0), &act(1000, 0, 0, 0), 500));
        assert!(child_worked(&act(0, 0, 0, 0), &act(0, 1 << 20, 0, 0), 500));
        assert!(!child_worked(&act(0, 0, 0, 0), &act(0, (1 << 20) - 1, 0, 0), 500));
        assert!(child_worked(&act(0, 0, 100, 0), &act(0, 0, 356, 0), 500));
        assert!(!child_worked(&act(0, 0, 100, 0), &act(0, 0, 355, 0), 500));
        assert!(child_worked(&act(0, 0, 0, 0), &act(0, 0, 0, 1), 500));
        assert!(child_worked(&act(0, 0, 0, 0), &act(1, 0, 0, 0), 0));
    }

    #[test]
    fn a_child_that_sits_still_ends_at_the_old_limit() {
        let watch = ChildWatch::default();
        assert_eq!(watch.limit_ms(), BASE_TIMEOUT_MS);
        assert!(!watch.expired(29_999));
        assert!(watch.expired(30_000));
        assert_eq!(watch.why(30_000), "no sign of work");

        let mut idle = ChildWatch::default();
        for t in (0..=30_000).step_by(500) {
            idle.report(t, act(100, 0, 0, 0));
        }
        assert!(!idle.expired(29_999));
        assert!(idle.expired(30_000));
    }

    #[test]
    fn a_child_that_works_gets_more_time_up_to_the_cap() {
        let mut boot = ChildWatch::default();
        let mut cpu = 0;
        for t in (0..=40_000).step_by(500) {
            cpu += 200;
            boot.report(t, act(cpu, 0, 0, 0));
        }
        assert!(!boot.expired(40_000));
        assert_eq!(boot.why(40_000), "still busy at the limit");
        for t in (40_500..=70_000).step_by(500) {
            boot.report(t, act(cpu, 0, 0, 0));
        }
        assert!(!boot.expired(69_999));
        assert!(boot.expired(70_000));
        assert_eq!(boot.why(70_000), "stopped working");

        let mut spin = ChildWatch::default();
        cpu = 0;
        for t in (0..=BUSY_CAP_MS).step_by(500) {
            cpu += 400;
            spin.report(t, act(cpu, 0, 0, 0));
        }
        assert!(!spin.expired(BUSY_CAP_MS - 1));
        assert!(spin.expired(BUSY_CAP_MS));

        let mut dialog = ChildWatch::default();
        for t in (0..=120_000).step_by(500) {
            dialog.report(t, act(10, 0, 0, 1));
        }
        assert!(!dialog.expired(120_000));
        assert!(dialog.expired(BUSY_CAP_MS));

        let mut early = ChildWatch::default();
        early.report(0, act(0, 0, 0, 0));
        early.report(500, act(300, 0, 0, 0));
        for t in (1000..=40_000).step_by(500) {
            early.report(t, act(300, 0, 0, 0));
        }
        assert!(!early.expired(30_000));
        assert!(early.expired(30_500));
    }

    #[test]
    fn the_limit_still_grows_with_the_class_count() {
        for classes in [0, 1, 2, 400, 100_000] {
            let mut watch = ChildWatch::default();
            watch.set_classes(classes);
            assert_eq!(watch.limit_ms(), timeout_ms(classes));
        }
        let mut shell = ChildWatch::default();
        shell.set_classes(400);
        let mut cpu = 0;
        for t in (0..=timeout_ms(400)).step_by(5000) {
            cpu += 5000;
            shell.report(t, act(cpu, 0, 0, 0));
        }
        assert!(!shell.expired(timeout_ms(400) - 1));
        let quick = ChildWatch::new(2000, 2000, 8000);
        assert_eq!(quick.limit_ms(), 2000);
        assert!(quick.expired(2000));
    }

    #[test]
    fn failed_rows_show_the_file_format() {
        assert_eq!(format_of_file(r"C:\Program Files\Common Files\VST2\FL Studio VSTi.dll"), "VST");
        assert_eq!(format_of_file(r"C:\Program Files\Common Files\VST2\FL Studio VSTi (Multi).DLL"), "VST");
        assert_eq!(format_of_file("/home/a/.vst/plugin.so"), "VST");
        assert_eq!(format_of_file(r"C:\Program Files\Common Files\VST3\Harrison\Harrison DeNoiser.vst3"), "VST3");
        assert_eq!(format_of_file(r"C:\Program Files\Common Files\VST3\Sonible.vst3\"), "VST3");
        assert_eq!(format_of_file(r"C:\Program Files\Common Files\CLAP\Surge XT.clap"), "CLAP");
        assert_eq!(format_of_file("urn:lynx-test:a"), "LV2");
        assert_eq!(format_of_file("http://lsp-plug.in/plugins/lv2/comp"), "LV2");
        assert_eq!(format_of_file("lv2-folders:/usr/lib/lv2"), "LV2");
        assert_eq!(format_of_file("/Library/Audio/Plug-Ins/Components/Foo.component"), "AudioUnit");
    }

    // tests/Issue85Tests.inc
    #[test]
    fn lv2_stamp_changes_only_when_a_bundle_does() {
        let stamp = lv2_stamp(&[("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 200)]);
        assert_eq!(lv2_stamp(&[("/usr/lib/lv2/b.lv2".into(), 200), ("/usr/lib/lv2/a.lv2".into(), 100)]), stamp);
        assert_ne!(lv2_stamp(&[("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 201)]), stamp);
        assert_ne!(lv2_stamp(&[("/usr/lib/lv2/a.lv2".into(), 100)]), stamp);
        assert_ne!(
            lv2_stamp(&[("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 200), ("/usr/lib/lv2/c.lv2".into(), 1)]),
            stamp
        );
        assert!(lv2_stamp(&[]).is_empty());
    }
}
