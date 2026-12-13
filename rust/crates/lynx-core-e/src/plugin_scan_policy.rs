//! How long the plugin scan waits for the child process that describes one plugin file. Port of
//! `core/PluginScanPolicy.h` (round 190fw, issue #162; the Waves shell rule of round 107).

pub const BASE_TIMEOUT_MS: i32 = 30_000; // a file with one plugin (or whose class count is not known)
pub const PER_CLASS_MS: i32 = 2_000; // each further class
pub const MAX_TIMEOUT_MS: i32 = 45 * 60 * 1000; // never wait longer than this for one file

pub fn timeout_ms(classes: i32) -> i32 {
    if classes <= 1 {
        return BASE_TIMEOUT_MS;
    }
    let extra = (classes - 1) as i64 * PER_CLASS_MS as i64;
    (BASE_TIMEOUT_MS as i64 + extra).min(MAX_TIMEOUT_MS as i64) as i32
}

// What the scan child is doing; the parent only gives up on one that has done nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChildActivity {
    pub cpu_ms: i64,     // user + kernel CPU time so far
    pub read_bytes: i64, // bytes read from files so far
    pub faults: i64,     // page faults so far
    pub windows: i32,    // visible top-level windows it shows now
}

pub const STALL_MS: i32 = BASE_TIMEOUT_MS; // nothing done for this long: hung
pub const BUSY_CAP_MS: i32 = 5 * 60 * 1000; // working (or waiting on its window) never longer than this
pub const BUSY_CPU_PERCENT: i64 = 5; // CPU time per interval that counts as work
pub const BUSY_READ_BYTES: i64 = 1 << 20; // or this much read in one interval
pub const BUSY_FAULTS: i64 = 256; // or this many page faults in one interval

// Whether the child did something between two reports `interval_ms` apart.
pub fn child_worked(before: &ChildActivity, now: &ChildActivity, interval_ms: i32) -> bool {
    now.windows > 0
        || (now.cpu_ms - before.cpu_ms) * 100 >= BUSY_CPU_PERCENT * interval_ms.max(1) as i64
        || now.read_bytes - before.read_bytes >= BUSY_READ_BYTES
        || now.faults - before.faults >= BUSY_FAULTS
}

// One scan child, from the parent's side: the limit for its file and the time it last did something.
#[derive(Clone, Debug)]
pub struct ChildWatch {
    base: i32,
    stall_limit: i32,
    cap_limit: i32,
    classes: i32,
    last: ChildActivity,
    last_at: i32,
    last_work: i32,
    seen: bool,
}

impl Default for ChildWatch {
    fn default() -> Self {
        Self::new(BASE_TIMEOUT_MS, STALL_MS, BUSY_CAP_MS)
    }
}

impl ChildWatch {
    pub fn new(base_ms: i32, stall: i32, cap: i32) -> Self {
        Self {
            base: base_ms,
            stall_limit: stall,
            cap_limit: cap,
            classes: 0,
            last: ChildActivity::default(),
            last_at: 0,
            last_work: -1,
            seen: false,
        }
    }

    // The number of plugins in the file, once the child has said it.
    pub fn set_classes(&mut self, count: i32) {
        self.classes = count;
    }

    // A report of the child at `elapsed_ms` after its start.
    pub fn report(&mut self, elapsed_ms: i32, now: ChildActivity) {
        if self.seen && child_worked(&self.last, &now, elapsed_ms - self.last_at) {
            self.last_work = elapsed_ms;
        }
        self.last = now;
        self.last_at = elapsed_ms;
        self.seen = true;
    }

    pub fn limit_ms(&self) -> i32 {
        let extra = if self.classes > 1 {
            ((self.classes - 1) as i64 * PER_CLASS_MS as i64).min(MAX_TIMEOUT_MS as i64)
        } else {
            0
        };
        (self.base as i64 + extra).min(MAX_TIMEOUT_MS as i64) as i32
    }

    // True once the child should be killed.
    pub fn expired(&self, elapsed_ms: i32) -> bool {
        let limit = self.limit_ms();
        if elapsed_ms < limit {
            return false;
        }
        // past the limit: only a child that still works (and not past the cap) gets more time
        self.last_work < 0 || elapsed_ms - self.last_work >= self.stall_limit || elapsed_ms >= limit.max(self.cap_limit)
    }

    // Why it was killed, for scan-failures.log.
    pub fn why(&self, elapsed_ms: i32) -> &'static str {
        if self.last_work >= 0 && elapsed_ms - self.last_work < self.stall_limit {
            "still busy at the limit"
        } else if self.last_work >= 0 {
            "stopped working"
        } else {
            "no sign of work"
        }
    }

    pub fn last_work_ms(&self) -> i32 {
        self.last_work
    }
}

// The format a file the scan could not describe belongs to, for the Plugin Manager's "Failed to
// load" rows. The names are the hosts' format names (JUCE's, and "VST" for VST2).
pub fn format_of_file(path: &str) -> &'static str {
    let mut lower = path.to_ascii_lowercase();
    while lower.ends_with('/') || lower.ends_with('\\') {
        lower.pop();
    }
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

// What the LV2 folders hold: each bundle and the date of its newest .ttl. An LV2 plugin has no file
// of its own to compare, so this text stands for all.
pub fn lv2_stamp(mut bundles: Vec<(String, i64)>) -> String {
    bundles.sort();
    let mut stamp = String::new();
    for (path, newest_ttl) in bundles {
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

    // tests/Flvsti190fwTests.inc: flvsti190fw_scan_child_work_is_cpu_reads_faults_or_a_window
    #[test]
    fn flvsti190fw_scan_child_work_is_cpu_reads_faults_or_a_window() {
        // CPU: 5 % of the interval or more
        assert!(child_worked(&act(1000, 0, 0, 0), &act(1025, 0, 0, 0), 500));
        assert!(!child_worked(&act(1000, 0, 0, 0), &act(1024, 0, 0, 0), 500));
        assert!(!child_worked(&act(1000, 0, 0, 0), &act(1000, 0, 0, 0), 500));
        // a disk-bound boot shows as reads or page faults, not CPU
        assert!(child_worked(&act(0, 0, 0, 0), &act(0, 1 << 20, 0, 0), 500));
        assert!(!child_worked(&act(0, 0, 0, 0), &act(0, (1 << 20) - 1, 0, 0), 500));
        assert!(child_worked(&act(0, 0, 100, 0), &act(0, 0, 356, 0), 500));
        assert!(!child_worked(&act(0, 0, 100, 0), &act(0, 0, 355, 0), 500));
        // a window on screen waits for the user: counts as alive
        assert!(child_worked(&act(0, 0, 0, 0), &act(0, 0, 0, 1), 500));
        // a zero interval never divides by zero
        assert!(child_worked(&act(0, 0, 0, 0), &act(1, 0, 0, 0), 0));
    }

    // tests/Flvsti190fwTests.inc: flvsti190fw_scan_child_that_sits_still_ends_at_the_old_limit
    #[test]
    fn flvsti190fw_scan_child_that_sits_still_ends_at_the_old_limit() {
        let watch = ChildWatch::default();
        assert_eq!(watch.limit_ms(), BASE_TIMEOUT_MS);
        // no report at all: exactly the old rule
        assert!(!watch.expired(29999));
        assert!(watch.expired(30000));
        assert_eq!(watch.why(30000), "no sign of work");
        // reports that show nothing: same
        let mut idle = ChildWatch::default();
        let mut t = 0;
        while t <= 30000 {
            idle.report(t, act(100, 0, 0, 0));
            t += 500;
        }
        assert!(!idle.expired(29999));
        assert!(idle.expired(30000));
    }

    // tests/Flvsti190fwTests.inc: flvsti190fw_scan_child_that_works_gets_more_time_up_to_the_cap
    #[test]
    fn flvsti190fw_scan_child_that_works_gets_more_time_up_to_the_cap() {
        // FL's engine still booting at 30 s: kept while it works
        let mut boot = ChildWatch::default();
        let mut cpu = 0;
        let mut t = 0;
        while t <= 40000 {
            cpu += 200;
            boot.report(t, act(cpu, 0, 0, 0));
            t += 500;
        }
        assert!(!boot.expired(40000));
        assert_eq!(boot.why(40000), "still busy at the limit");
        // then it stops working (a hang after a busy start): killed `stallMs` after its last work
        let mut t = 40500;
        while t <= 70000 {
            boot.report(t, act(cpu, 0, 0, 0));
            t += 500;
        }
        assert!(!boot.expired(69999));
        assert!(boot.expired(70000));
        assert_eq!(boot.why(70000), "stopped working");
        // busy for ever: ends at the cap
        let mut spin = ChildWatch::default();
        let mut cpu = 0;
        let mut t = 0;
        while t <= BUSY_CAP_MS {
            cpu += 400;
            spin.report(t, act(cpu, 0, 0, 0));
            t += 500;
        }
        assert!(!spin.expired(BUSY_CAP_MS - 1));
        assert!(spin.expired(BUSY_CAP_MS));
        // a window waiting for the user: kept up to the cap
        let mut dialog = ChildWatch::default();
        let mut t = 0;
        while t <= 120000 {
            dialog.report(t, act(10, 0, 0, 1));
            t += 500;
        }
        assert!(!dialog.expired(120000));
        assert!(dialog.expired(BUSY_CAP_MS));
        // work only early on: no extension past the old limit plus the stall time
        let mut early = ChildWatch::default();
        early.report(0, act(0, 0, 0, 0));
        early.report(500, act(300, 0, 0, 0));
        let mut t = 1000;
        while t <= 40000 {
            early.report(t, act(300, 0, 0, 0));
            t += 500;
        }
        assert!(!early.expired(30000)); // (worked at 0.5 s: dead only 30 s after that)
        assert!(early.expired(30500));
    }

    // tests/Flvsti190fwTests.inc: flvsti190fw_scan_child_limit_still_grows_with_the_class_count
    #[test]
    fn flvsti190fw_scan_child_limit_still_grows_with_the_class_count() {
        for classes in [0, 1, 2, 400, 100000] {
            let mut watch = ChildWatch::default();
            watch.set_classes(classes);
            assert_eq!(watch.limit_ms(), timeout_ms(classes));
        }
        let mut shell = ChildWatch::default();
        shell.set_classes(400);
        let mut cpu = 0;
        let mut t = 0;
        while t <= timeout_ms(400) {
            cpu += 5000;
            shell.report(t, act(cpu, 0, 0, 0));
            t += 5000;
        }
        assert!(!shell.expired(timeout_ms(400) - 1));
        // test limits (LYNX_TEST_SCAN_MS) are the constructor's
        let quick = ChildWatch::new(2000, 2000, 8000);
        assert_eq!(quick.limit_ms(), 2000);
        assert!(quick.expired(2000));
    }

    // tests/Flvsti190fwTests.inc: flvsti190fw_failed_rows_show_the_file_format
    #[test]
    fn flvsti190fw_failed_rows_show_the_file_format() {
        assert_eq!(format_of_file("C:\\Program Files\\Common Files\\VST2\\FL Studio VSTi.dll"), "VST");
        assert_eq!(format_of_file("C:\\Program Files\\Common Files\\VST2\\FL Studio VSTi (Multi).DLL"), "VST");
        assert_eq!(format_of_file("/home/a/.vst/plugin.so"), "VST");
        assert_eq!(format_of_file("C:\\Program Files\\Common Files\\VST3\\Harrison\\Harrison DeNoiser.vst3"), "VST3");
        assert_eq!(format_of_file("C:\\Program Files\\Common Files\\VST3\\Sonible.vst3\\"), "VST3");
        assert_eq!(format_of_file("C:\\Program Files\\Common Files\\CLAP\\Surge XT.clap"), "CLAP");
        assert_eq!(format_of_file("urn:lynx-test:a"), "LV2");
        assert_eq!(format_of_file("http://lsp-plug.in/plugins/lv2/comp"), "LV2");
        assert_eq!(format_of_file("lv2-folders:/usr/lib/lv2"), "LV2");
        assert_eq!(format_of_file("/Library/Audio/Plug-Ins/Components/Foo.component"), "AudioUnit");
    }

    // tests/Issue85Tests.inc: the LV2 folder stamp
    #[test]
    fn issue85_lv2_stamp() {
        let stamp = lv2_stamp(vec![("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 200)]);
        assert_eq!(stamp, lv2_stamp(vec![("/usr/lib/lv2/b.lv2".into(), 200), ("/usr/lib/lv2/a.lv2".into(), 100)]));
        assert_ne!(stamp, lv2_stamp(vec![("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 201)]));
        assert_ne!(stamp, lv2_stamp(vec![("/usr/lib/lv2/a.lv2".into(), 100)]));
        assert_ne!(
            stamp,
            lv2_stamp(vec![("/usr/lib/lv2/a.lv2".into(), 100), ("/usr/lib/lv2/b.lv2".into(), 200), ("/usr/lib/lv2/c.lv2".into(), 1)])
        );
        assert!(lv2_stamp(vec![]).is_empty());
    }
}
