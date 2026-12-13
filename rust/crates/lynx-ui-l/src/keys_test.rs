//! Port of the JUCE-free logic of `src/ui/PluginKeysTest.{h,cpp}`: the step check that turns
//! counted key messages into a report line and an overall result. Posting keys, subclassing the
//! window procedure and reading the focus are Windows host glue.

/// What reached the plugin's view since the last check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub down: i32,
    pub up: i32,
    /// how often the host was asked to take a press
    pub plain: i32,
    /// how often a press came back unused
    pub left: i32,
    /// LYNX shortcuts run over the plugin
    pub shortcuts: i32,
}

impl Counts {
    pub fn reset(&mut self) {
        *self = Counts::default();
    }
}

/// One check's report: `keys_<name> view_down=… view_up=… host_asked=… came_back_unused=… expected=d/u/p OK|FAILED`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub ok: bool,
    pub report: String,
}

/// The C++ `check` lambda of `pluginKeysTestTick`: `want_plain` None = not checked.
pub fn check(
    name: &str,
    want_down: i32,
    want_up: i32,
    want_plain: Option<i32>,
    counts: &mut Counts,
    has_focus: bool,
    ok: bool,
) -> StepResult {
    let good = counts.down == want_down
        && counts.up == want_up
        && want_plain.map_or(true, |p| counts.plain == p)
        && has_focus;
    let ok = ok && good;
    let report = format!(
        "keys_{name} view_down={} view_up={} host_asked={} came_back_unused={} expected={}/{}/{} {}",
        counts.down,
        counts.up,
        counts.plain,
        counts.left,
        want_down,
        want_up,
        want_plain.unwrap_or(-1),
        if good { "OK" } else { "FAILED" }
    );
    counts.reset();
    StepResult { ok, report }
}

/// LYNX's shortcut over the plugin: the press and its repeat run it, the plugin sees none.
pub fn shortcut_with_repeat_ok(counts: &Counts) -> bool {
    counts.shortcuts == 2 && counts.down == 0 && counts.up == 0
}

/// A plugin in another process: neither key path may touch keys that reach LYNX's side.
pub fn separate_process_ok(counts: &Counts) -> bool {
    counts.plain == 0 && counts.left == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_reports_and_resets() {
        let mut counts = Counts { down: 2, up: 1, plain: 0, left: 3, shortcuts: 0 };
        let r = check("option_off", 2, 1, Some(0), &mut counts, true, true);
        assert!(r.ok);
        assert_eq!(
            r.report,
            "keys_option_off view_down=2 view_up=1 host_asked=0 came_back_unused=3 expected=2/1/0 OK"
        );
        assert_eq!(counts, Counts::default());

        let mut counts = Counts { down: 2, up: 1, ..Default::default() };
        let r = check("option_on", 0, 0, Some(2), &mut counts, true, true);
        assert!(!r.ok);
        assert!(r.report.ends_with("expected=0/0/2 FAILED"));

        // a failed check stays failed
        let mut counts = Counts::default();
        assert!(!check("x", 0, 0, None, &mut counts, true, false).ok);
        // no focus is a failure
        assert!(!check("x", 0, 0, None, &mut counts, false, true).ok);
        // want_plain None skips the host count
        let mut counts = Counts { plain: 7, ..Default::default() };
        assert!(check("x", 0, 0, None, &mut counts, true, true).ok);
        assert!(check("x", 0, 0, Some(7), &mut Counts { plain: 7, ..Default::default() }, true, true).ok);
    }

    #[test]
    fn the_two_path_rules() {
        let mut c = Counts { shortcuts: 2, ..Default::default() };
        assert!(shortcut_with_repeat_ok(&c));
        c.down = 1;
        assert!(!shortcut_with_repeat_ok(&c));
        assert!(separate_process_ok(&Counts::default()));
        assert!(!separate_process_ok(&Counts { plain: 1, ..Default::default() }));
        assert!(!separate_process_ok(&Counts { left: 1, ..Default::default() }));
    }
}

// --- the platform harness -----------------------------------------------------------------------------

/// The keys the scripted run posts.
pub const VK_F12: u32 = 0x7B;
pub const VK_Q: u32 = 0x51;
pub const VK_W: u32 = 0x57;

/// What the run asks of the platform: post keys to the plugin's focused native view, subclass its
/// window procedure to count what reaches it, and make / focus a native text field.
pub trait KeyTestHost {
    /// The editor's top-level window.
    fn root(&mut self) -> u64;
    /// The deepest visible child of `parent` (the plugin's own view).
    fn deepest_child(&mut self, parent: u64) -> u64;
    /// Counts key messages reaching `view` from now on.
    fn attach(&mut self, view: u64) -> bool;
    /// Stops counting and restores the view's procedure.
    fn detach(&mut self, view: u64);
    /// Posts a press, its repeat and its release, as a real key does.
    fn post_press(&mut self, view: u64, key: u32);
    fn counts(&self) -> Counts;
    fn reset_counts(&mut self);
    fn has_focus(&self) -> bool;
    fn focus(&mut self, view: u64);
    /// The class name of the focused window ("EDIT" for the text field).
    fn focus_class(&self) -> String;
    fn set_option(&mut self, on: bool);
    /// Whether the host takes a press when the option is on.
    fn set_plain_answer(&mut self, takes: bool);
    fn create_text_field(&mut self, parent: u64) -> u64;
    fn destroy_text_field(&mut self, field: u64);
}

/// One tick's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyTick {
    /// keep ticking
    Continue(String),
    /// the run ended: everything passed or not
    Finished(bool, String),
}

/// `pluginKeysTestTick` without JUCE: one call per timer tick, the phases of the C++ script.
pub struct KeyTestRun {
    separate_process: bool,
    phase: i32,
    view: u64,
    field: u64,
    ok: bool,
}

impl KeyTestRun {
    pub fn new(separate_process: bool) -> Self {
        Self { separate_process, phase: 0, view: 0, field: 0, ok: true }
    }

    /// One tick. `host` does the platform work; the returned line is what the C++ `step` shows.
    pub fn tick(&mut self, host: &mut dyn KeyTestHost) -> KeyTick {
        let checked = |name: &str, down: i32, up: i32, plain: Option<i32>, run: &mut KeyTestRun, host: &mut dyn KeyTestHost| {
            let mut counts = host.counts();
            let r = check(name, down, up, plain, &mut counts, host.has_focus(), run.ok);
            host.reset_counts();
            run.ok = r.ok;
            KeyTick::Continue(r.report)
        };
        if self.separate_process {
            match self.phase {
                0 => {
                    host.set_option(true);
                    self.phase += 1;
                    KeyTick::Continue("keys_separate_process".to_owned())
                }
                1 => {
                    let root = host.root();
                    host.focus(root);
                    host.post_press(root, VK_Q);
                    self.phase += 1;
                    KeyTick::Continue("keys_separate_process posted".to_owned())
                }
                _ => {
                    let good = separate_process_ok(&host.counts());
                    host.set_option(false);
                    self.phase += 1;
                    KeyTick::Finished(
                        good,
                        format!(
                            "keys_separate_process host_asked={} came_back_unused={} expected=0/0 {}; keys_result={}",
                            host.counts().plain,
                            host.counts().left,
                            if good { "OK" } else { "FAILED" },
                            if good { "OK" } else { "FAILED" }
                        ),
                    )
                }
            }
        } else {
            match self.phase {
                0 => {
                    let root = host.root();
                    self.view = host.deepest_child(root);
                    let attached = host.attach(self.view);
                    let is_root = self.view == root;
                    host.post_press(self.view, VK_F12);
                    self.phase += 1;
                    KeyTick::Continue(format!(
                        "keys_view_class={} is_root={} attached={attached}",
                        host.focus_class(),
                        is_root as i32
                    ))
                }
                1 => {
                    let good = shortcut_with_repeat_ok(&host.counts());
                    self.ok = self.ok && good;
                    let c = host.counts();
                    host.reset_counts();
                    self.phase += 1;
                    host.post_press(self.view, VK_Q);
                    KeyTick::Continue(format!(
                        "keys_shortcut_with_repeat shortcuts={} view_down={} view_up={} expected=2/0/0 {}",
                        c.shortcuts,
                        c.down,
                        c.up,
                        if good { "OK" } else { "FAILED" }
                    ))
                }
                2 => {
                    let r = checked("option_off", 2, 1, Some(0), self, host);
                    host.set_option(true);
                    host.post_press(self.view, VK_Q);
                    self.phase += 1;
                    r
                }
                3 => {
                    let r = checked("option_on", 0, 0, Some(2), self, host);
                    host.set_plain_answer(false);
                    host.post_press(self.view, VK_W);
                    self.phase += 1;
                    r
                }
                4 => {
                    let r = checked("option_on_host_declines", 2, 1, Some(1), self, host);
                    host.detach(self.view);
                    let root = host.root();
                    self.field = host.create_text_field(root);
                    host.focus(self.field);
                    host.set_plain_answer(true);
                    host.post_press(self.field, VK_Q);
                    self.phase += 1;
                    r
                }
                _ => {
                    let r = checked("native_text_field_option_on", 2, 1, Some(0), self, host);
                    host.destroy_text_field(self.field);
                    host.set_option(false);
                    self.phase += 1;
                    let report = match r {
                        KeyTick::Continue(line) => line,
                        KeyTick::Finished(_, line) => line,
                    };
                    KeyTick::Finished(
                        self.ok,
                        format!("{report}; keys_result={}", if self.ok { "OK" } else { "FAILED" }),
                    )
                }
            }
        }
    }
}

/// A host that behaves as the C++ script expects, for the tests on every platform: the view
/// counts real key messages, the host takes a press when the option is on and it answers so.
#[derive(Clone, Debug, Default)]
pub struct FakeKeyTestHost {
    pub counts: Counts,
    pub option: bool,
    pub plain_answer: bool,
    pub focused: bool,
    pub view: u64,
    pub field: u64,
    pub focus: String,
    pub attached: bool,
    pub posted: Vec<(u64, u32)>,
    /// a plugin in another process: keys reaching LYNX's side are none
    pub separate_process: bool,
}

impl KeyTestHost for FakeKeyTestHost {
    fn root(&mut self) -> u64 {
        1
    }
    fn deepest_child(&mut self, _parent: u64) -> u64 {
        self.view = 2;
        self.focus = "PluginView".to_owned();
        self.focused = true;
        2
    }
    fn attach(&mut self, _view: u64) -> bool {
        self.attached = true;
        self.counts = Counts::default();
        true
    }
    fn detach(&mut self, _view: u64) {
        self.attached = false;
    }
    fn post_press(&mut self, view: u64, key: u32) {
        self.posted.push((view, key));
        if self.separate_process {
            return;
        }
        if view == self.field {
            if self.option {
                // the native text field's own window procedure gets every key
                self.counts.down += 2;
                self.counts.up += 1;
            }
            return;
        }
        if key == VK_F12 {
            self.counts.shortcuts += 2; // the press and its repeat
            return;
        }
        if self.option {
            if self.plain_answer {
                self.counts.plain += 2; // asked on the press and its repeat
                return;
            }
            self.counts.plain += 1;
        }
        self.counts.down += 2;
        self.counts.up += 1;
    }
    fn counts(&self) -> Counts {
        self.counts
    }
    fn reset_counts(&mut self) {
        self.counts = Counts::default();
    }
    fn has_focus(&self) -> bool {
        self.focused
    }
    fn focus(&mut self, view: u64) {
        self.focused = true;
        self.focus = if view == self.field { "EDIT".to_owned() } else { "PluginView".to_owned() };
    }
    fn focus_class(&self) -> String {
        self.focus.clone()
    }
    fn set_option(&mut self, on: bool) {
        self.option = on;
    }
    fn set_plain_answer(&mut self, takes: bool) {
        self.plain_answer = takes;
    }
    fn create_text_field(&mut self, _parent: u64) -> u64 {
        self.field = 3;
        3
    }
    fn destroy_text_field(&mut self, _field: u64) {
        self.field = 0;
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;

    fn run(separate: bool) -> (bool, Vec<String>) {
        let mut host = FakeKeyTestHost { plain_answer: true, separate_process: separate, ..Default::default() };
        let mut run = KeyTestRun::new(separate);
        let mut lines = Vec::new();
        for _ in 0..20 {
            match run.tick(&mut host) {
                KeyTick::Continue(line) => lines.push(line),
                KeyTick::Finished(ok, line) => {
                    lines.push(line);
                    return (ok, lines);
                }
            }
        }
        panic!("the run did not finish: {lines:?}");
    }

    #[test]
    fn the_scripted_run_passes_on_the_fake() {
        let (ok, lines) = run(false);
        assert!(ok, "{lines:#?}");
        assert!(lines.iter().any(|l| l.contains("keys_shortcut_with_repeat") && l.ends_with("OK")));
        assert!(lines.iter().any(|l| l.starts_with("keys_option_off") && l.ends_with("OK")));
        assert!(lines.iter().any(|l| l.starts_with("keys_option_on ") && l.ends_with("OK")));
        assert!(lines.iter().any(|l| l.starts_with("keys_option_on_host_declines") && l.ends_with("OK")));
        assert!(lines.iter().any(|l| l.starts_with("keys_native_text_field_option_on") && l.ends_with("OK")));
        assert!(lines.last().unwrap().ends_with("keys_result=OK"));

        let (ok, lines) = run(true);
        assert!(ok, "{lines:#?}");
        assert!(lines.last().unwrap().ends_with("keys_result=OK"));
    }
}
