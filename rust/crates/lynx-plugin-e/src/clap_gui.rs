//! Port of the GUI extension and the host timer / message-loop dispatch of `src/plugin/ClapEntry.cpp`, as pure state
//! machines with callbacks. The JUCE `AudioProcessorEditor` and the native window are the host side; what they are
//! asked to do, and in which order, is here.
//!
//! In the C++ every callback of `clap_plugin_gui_t` and `clap_plugin_timer_support_t` is a lambda over the
//! `ClapPlugin`'s `editor` and the host's timer; [`GuiExtension`] and [`TimerDispatch`] keep that state, and the
//! editor factory / message queue are given as callbacks.

/// The native window API a build speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPlatform {
    Windows,
    Mac,
    Linux,
}

/// `CLAP_WINDOW_API_*`.
pub const WINDOW_API_WIN32: &str = "win32";
pub const WINDOW_API_COCOA: &str = "cocoa";
pub const WINDOW_API_X11: &str = "x11";

pub fn native_api(platform: WindowPlatform) -> &'static str {
    match platform {
        WindowPlatform::Windows => WINDOW_API_WIN32,
        WindowPlatform::Mac => WINDOW_API_COCOA,
        WindowPlatform::Linux => WINDOW_API_X11,
    }
}

/// A native parent window (the C++ `clap_window_t`'s handle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowHandle(pub u64);

/// What the host's editor is now (the C++ `ClapPlugin::editor` and its attached state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorState {
    pub width: u32,
    pub height: u32,
    pub visible: bool,
    pub parent: Option<WindowHandle>,
}

/// `clap_plugin_gui_t` over a processor whose editor is made on demand.
#[derive(Clone, Debug)]
pub struct GuiExtension {
    platform: WindowPlatform,
    editor: Option<EditorState>,
}

impl GuiExtension {
    pub fn new(platform: WindowPlatform) -> Self {
        Self { platform, editor: None }
    }

    pub fn editor(&self) -> Option<&EditorState> {
        self.editor.as_ref()
    }

    /// `is_api`: only the native API, never floating.
    pub fn is_api(&self, api: &str, floating: bool) -> bool {
        !floating && api == native_api(self.platform)
    }

    /// `get`: the native API, not floating (the C++ always succeeds).
    pub fn api(&self) -> (&'static str, bool) {
        (native_api(self.platform), false)
    }

    /// `create`: the native API, not floating, then the processor's editor (made if needed). `make_editor` is the
    /// `createEditorIfNeeded` callback: its size, or None when the processor refuses. Like the C++'s
    /// `editor.reset(createEditorIfNeeded())`, the new editor replaces any old one, and a refusal clears it; a wrong
    /// API or floating leaves the old editor alone.
    pub fn create(&mut self, api: &str, floating: bool, make_editor: impl FnOnce() -> Option<(u32, u32)>) -> bool {
        if !self.is_api(api, floating) {
            return false;
        }
        match make_editor() {
            Some((width, height)) => {
                self.editor = Some(EditorState { width, height, visible: false, parent: None });
                true
            }
            None => {
                self.editor = None;
                false
            }
        }
    }

    /// `destroy`: the editor is destroyed (the processor is told first in the C++).
    pub fn destroy(&mut self) {
        self.editor = None;
    }

    /// `set_scale`: not supported.
    pub fn set_scale(&mut self, _scale: f64) -> bool {
        false
    }

    /// `get_size`: the editor's size, None without an editor.
    pub fn get_size(&self) -> Option<(u32, u32)> {
        self.editor.as_ref().map(|e| (e.width, e.height))
    }

    /// `can_resize`: no.
    pub fn can_resize(&self) -> bool {
        false
    }

    /// `get_resize_hints`: none.
    pub fn get_resize_hints(&self) -> Option<(bool, bool)> {
        None
    }

    /// `adjust_size`: any size is accepted.
    pub fn adjust_size(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        Some((width, height))
    }

    /// `set_size`: the editor takes it; false without an editor.
    pub fn set_size(&mut self, width: u32, height: u32) -> bool {
        match self.editor.as_mut() {
            Some(editor) => {
                editor.width = width;
                editor.height = height;
                true
            }
            None => false,
        }
    }

    /// `set_parent`: the editor goes to the native window and is shown; false without an editor.
    pub fn set_parent(&mut self, window: WindowHandle) -> bool {
        match self.editor.as_mut() {
            Some(editor) => {
                editor.parent = Some(window);
                editor.visible = true;
                true
            }
            None => false,
        }
    }

    /// `set_transient`: not supported.
    pub fn set_transient(&mut self, _window: WindowHandle) -> bool {
        false
    }

    /// `suggest_title`: nothing.
    pub fn suggest_title(&mut self, _title: &str) {}

    /// `show`: true even without an editor (the C++ says so); the editor is made visible.
    pub fn show(&mut self) -> bool {
        if let Some(editor) = self.editor.as_mut() {
            editor.visible = true;
        }
        true
    }

    /// `hide`: true even without an editor; the editor is hidden.
    pub fn hide(&mut self) -> bool {
        if let Some(editor) = self.editor.as_mut() {
            editor.visible = false;
        }
        true
    }
}

/// The host's timer-support extension (`clap_host_timer_support_t`).
pub trait HostTimer {
    /// `register_timer`: the timer id, or None when the host refuses.
    fn register_timer(&mut self, interval_ms: u32) -> Option<u32>;
    fn unregister_timer(&mut self, timer_id: u32);
}

/// The clock the timer schedules against (the app's monotonic clock; a fake one in tests).
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// A clock moved by the test.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManualClock {
    now_ms: u64,
}

impl ManualClock {
    pub fn new(now_ms: u64) -> Self {
        Self { now_ms }
    }
    pub fn set(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }
    pub fn advance(&mut self, ms: u64) {
        self.now_ms = self.now_ms.saturating_add(ms);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }
}

/// What dispatching one message asked of the timer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageEffect {
    #[default]
    None,
    /// The message asked the timer to run again (a nested callback in the C++): deferred to the next tick, never
    /// run inside the current one (re-entrancy).
    TickAgain,
}

/// The host's message queue (`dispatchNextMessageOnSystemQueue (true)` on Linux / BSD).
pub trait MessageQueue {
    /// Dispatches one pending message; None when the queue is empty.
    fn dispatch_next(&mut self) -> Option<MessageEffect>;
}

/// What one [`TimerDispatch::tick`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickOutcome {
    /// timer callbacks run (catch-up included)
    pub callbacks: usize,
    /// messages dispatched
    pub dispatched: usize,
    /// callbacks skipped by the catch-up cap (the timer was very late)
    pub dropped_callbacks: usize,
    /// messages that asked for another tick (deferred, not run inside this one)
    pub requested_again: usize,
}

impl TickOutcome {
    pub fn any(&self) -> bool {
        self.callbacks > 0 || self.dropped_callbacks > 0
    }
}

/// The timer the CLAP entry registers on Linux / BSD so the host's message loop pumps JUCE's queue, and the callback
/// that dispatches at most 16 messages per tick. On Windows / macOS the host owns the loop and none is registered.
///
/// Scheduling rules:
/// - the timer is periodic from its due time, not from when the callback ran: a late callback does not drift it;
/// - a late callback catches up at most [`TimerDispatch::MAX_CATCH_UP`] ticks and drops the rest (recorded), so a
///   long stall cannot produce an unbounded message burst; after it the timer realigns to now + interval;
/// - each tick dispatches at most [`TimerDispatch::MAX_PER_TICK`] messages, even when the queue stays full;
/// - a message that asks for another tick is counted, never run re-entrantly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimerDispatch {
    pub timer_id: Option<u32>,
    pub interval_ms: u32,
    /// when the next callback is due (from the start, advanced by whole intervals)
    pub next_due_ms: u64,
    pub ticks: u64,
    pub dispatched: u64,
    pub dropped: u64,
    pub requested_again: u64,
}

impl TimerDispatch {
    /// The C++ registers a 16 ms timer.
    pub const INTERVAL_MS: u32 = 16;
    /// At most this many messages per timer callback.
    pub const MAX_PER_TICK: usize = 16;
    /// At most this many callbacks for one late timer event.
    pub const MAX_CATCH_UP: usize = 4;

    /// Whether this platform registers the timer (the C++ `#if JUCE_LINUX || JUCE_BSD`).
    pub fn uses_host_timer(platform: WindowPlatform) -> bool {
        platform == WindowPlatform::Linux
    }

    /// `init`: registers the timer when the platform needs it and the host has the extension.
    pub fn start(&mut self, platform: WindowPlatform, host: &mut impl HostTimer, clock: &impl Clock) -> bool {
        if !Self::uses_host_timer(platform) || self.timer_id.is_some() {
            return false;
        }
        self.interval_ms = Self::INTERVAL_MS;
        self.timer_id = host.register_timer(self.interval_ms);
        if self.timer_id.is_some() {
            self.next_due_ms = clock.now_ms() + u64::from(self.interval_ms);
        }
        self.timer_id.is_some()
    }

    /// The timer callback at the clock's time.
    pub fn tick(&mut self, clock: &impl Clock, queue: &mut impl MessageQueue) -> TickOutcome {
        let mut outcome = TickOutcome::default();
        if self.timer_id.is_none() || self.interval_ms == 0 {
            return outcome;
        }
        let now = clock.now_ms();
        if now < self.next_due_ms {
            return outcome;
        }
        let late = (now - self.next_due_ms) / u64::from(self.interval_ms) + 1;
        let callbacks = (late as usize).min(Self::MAX_CATCH_UP);
        outcome.dropped_callbacks = late as usize - callbacks;
        for _ in 0..callbacks {
            outcome.callbacks += 1;
            let mut n = 0;
            while n < Self::MAX_PER_TICK {
                match queue.dispatch_next() {
                    None => break,
                    Some(effect) => {
                        n += 1;
                        if effect == MessageEffect::TickAgain {
                            outcome.requested_again += 1;
                        }
                    }
                }
            }
            outcome.dispatched += n;
        }
        // periodic from the due time; after a long stall, realign so the backlog does not grow
        self.next_due_ms += late * u64::from(self.interval_ms);
        if self.next_due_ms <= now {
            self.next_due_ms = now + u64::from(self.interval_ms);
        }
        self.ticks += outcome.callbacks as u64;
        self.dispatched += outcome.dispatched as u64;
        self.dropped += outcome.dropped_callbacks as u64;
        self.requested_again += outcome.requested_again as u64;
        outcome
    }

    /// The destructor: unregisters the timer.
    pub fn stop(&mut self, host: &mut impl HostTimer) {
        if let Some(id) = self.timer_id.take() {
            host.unregister_timer(id);
        }
        self.interval_ms = 0;
        self.next_due_ms = 0;
    }

    /// `on_main_thread`: nothing (the host calls it on the main thread already).
    pub fn on_main_thread(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gui_lives_on_the_native_api_and_follows_the_editor() {
        let mut gui = GuiExtension::new(WindowPlatform::Linux);
        assert_eq!(gui.api(), (WINDOW_API_X11, false));
        assert_eq!(GuiExtension::new(WindowPlatform::Windows).api(), (WINDOW_API_WIN32, false));
        assert_eq!(GuiExtension::new(WindowPlatform::Mac).api(), (WINDOW_API_COCOA, false));
        assert!(!GuiExtension::new(WindowPlatform::Mac).is_api(WINDOW_API_X11, false));
        assert!(gui.is_api(WINDOW_API_X11, false));
        assert!(!gui.is_api(WINDOW_API_X11, true)); // floating is refused
        assert!(!gui.is_api(WINDOW_API_COCOA, false));
        // no editor yet: the calls that need one fail
        assert!(gui.get_size().is_none());
        assert!(!gui.set_size(100, 50));
        assert!(!gui.set_parent(WindowHandle(1)));
        assert!(gui.show() && gui.hide());
        // create on the wrong API or floating: no editor is made
        let mut made = 0;
        assert!(!gui.create(WINDOW_API_COCOA, false, || Some((10, 10))));
        assert!(!gui.create(WINDOW_API_X11, true, || Some((10, 10))));
        assert!(gui.editor().is_none());
        assert!(gui.create(WINDOW_API_X11, false, || {
            made += 1;
            Some((320, 200))
        }));
        assert_eq!(made, 1);
        assert_eq!(gui.get_size(), Some((320, 200)));
        // the editor takes the host's size; it cannot be resized by itself
        assert!(gui.set_size(400, 300));
        assert_eq!(gui.get_size(), Some((400, 300)));
        assert!(!gui.can_resize());
        assert_eq!(gui.adjust_size(50, 60), Some((50, 60)));
        assert!(gui.get_resize_hints().is_none());
        assert!(!gui.set_scale(2.0));
        // parenting shows it; hiding and showing follow
        assert!(gui.set_parent(WindowHandle(7)));
        let editor = gui.editor().unwrap();
        assert_eq!(editor.parent, Some(WindowHandle(7)));
        assert!(editor.visible);
        gui.hide();
        assert!(!gui.editor().unwrap().visible);
        gui.show();
        assert!(gui.editor().unwrap().visible);
        assert!(!gui.set_transient(WindowHandle(8)));
        gui.suggest_title("LYNX");
        // destroy: gone, and create makes a new one
        gui.destroy();
        assert!(gui.editor().is_none());
        assert!(gui.create(WINDOW_API_X11, false, || Some((1, 2))));
        assert_eq!(gui.get_size(), Some((1, 2)));
    }

    #[derive(Default)]
    struct FakeTimer {
        registered: Vec<u32>,
        unregistered: Vec<u32>,
        next_id: u32,
        refuse: bool,
    }

    impl HostTimer for FakeTimer {
        fn register_timer(&mut self, interval_ms: u32) -> Option<u32> {
            if self.refuse {
                return None;
            }
            self.registered.push(interval_ms);
            self.next_id += 1;
            Some(self.next_id)
        }
        fn unregister_timer(&mut self, timer_id: u32) {
            self.unregistered.push(timer_id);
        }
    }

    #[derive(Default)]
    struct FakeQueue {
        pending: Vec<MessageEffect>,
    }

    impl MessageQueue for FakeQueue {
        fn dispatch_next(&mut self) -> Option<MessageEffect> {
            if self.pending.is_empty() {
                None
            } else {
                Some(self.pending.remove(0))
            }
        }
    }

    fn started() -> (TimerDispatch, FakeTimer, ManualClock) {
        let mut timer = TimerDispatch::default();
        let mut host = FakeTimer::default();
        let mut clock = ManualClock::new(1000);
        assert!(timer.start(WindowPlatform::Linux, &mut host, &clock));
        clock.advance(16);
        (timer, host, clock)
    }

    #[test]
    fn the_host_timer_registers_once_and_stops() {
        let mut timer = TimerDispatch::default();
        let mut host = FakeTimer::default();
        let clock = ManualClock::new(0);
        // Windows / macOS: the host owns the message loop, no timer is registered
        assert!(!timer.start(WindowPlatform::Windows, &mut host, &clock));
        assert!(host.registered.is_empty());
        // Linux: a 16 ms timer, due one interval from now
        assert!(timer.start(WindowPlatform::Linux, &mut host, &clock));
        assert_eq!((host.registered.as_slice(), timer.next_due_ms), (&[16u32][..], 16));
        // starting twice does not register twice
        assert!(!timer.start(WindowPlatform::Linux, &mut host, &clock));
        assert_eq!(host.registered, vec![16]);
        timer.stop(&mut host);
        assert_eq!(host.unregistered, vec![1]);
        assert!(timer.timer_id.is_none());
        assert_eq!((timer.interval_ms, timer.next_due_ms), (0, 0));
        // a host without the timer extension: nothing registered
        let mut refusing = FakeTimer { refuse: true, ..FakeTimer::default() };
        assert!(!TimerDispatch::default().start(WindowPlatform::Linux, &mut refusing, &clock));
    }

    #[test]
    fn the_burst_limit_holds_even_when_the_queue_stays_full() {
        let (mut timer, _host, mut clock) = started();
        // 40 messages waiting: 16, 16, 8, then none
        let mut queue = FakeQueue { pending: vec![MessageEffect::None; 40] };
        assert_eq!(timer.tick(&clock, &mut queue).dispatched, 16);
        assert_eq!(queue.pending.len(), 24);
        clock.advance(16);
        assert_eq!(timer.tick(&clock, &mut queue).dispatched, 16);
        clock.advance(16);
        assert_eq!(timer.tick(&clock, &mut queue).dispatched, 8);
        clock.advance(16);
        assert_eq!(timer.tick(&clock, &mut queue).dispatched, 0);
        assert_eq!(timer.dispatched, 40);
        // an empty queue still runs the due callback (the callback is the timer, the messages are optional)
        assert_eq!(timer.ticks, 4);

        // a message that enqueues another is still bounded by the per-tick limit: the rest waits for the next tick
        struct Growing {
            left: usize,
        }
        impl MessageQueue for Growing {
            fn dispatch_next(&mut self) -> Option<MessageEffect> {
                if self.left == 0 {
                    return None;
                }
                self.left -= 1;
                self.left += 1; // it posts another
                Some(MessageEffect::None)
            }
        }
        let mut growing = Growing { left: 5 };
        clock.advance(16);
        let outcome = timer.tick(&clock, &mut growing);
        assert_eq!(outcome.dispatched, TimerDispatch::MAX_PER_TICK);
        assert_eq!(growing.left, 5); // nothing was lost, only deferred
    }

    #[test]
    fn a_late_timer_catches_up_without_drifting_and_a_stall_is_capped() {
        let (mut timer, _host, mut clock) = started();
        let mut queue = FakeQueue::default();
        // on time: one callback
        let outcome = timer.tick(&clock, &mut queue);
        assert_eq!((outcome.callbacks, outcome.dropped_callbacks), (1, 0));
        // 3 intervals late: three callbacks, no drift (the timer is periodic from its due time)
        clock.advance(48);
        let outcome = timer.tick(&clock, &mut queue);
        assert_eq!((outcome.callbacks, outcome.dropped_callbacks), (3, 0));
        assert_eq!(timer.next_due_ms, clock.now_ms() + 16);
        // a long stall: at most four callbacks, the rest dropped, and the timer realigns
        clock.advance(16 * 100);
        let outcome = timer.tick(&clock, &mut queue);
        assert_eq!(outcome.callbacks, TimerDispatch::MAX_CATCH_UP);
        assert_eq!(outcome.dropped_callbacks, 100 - TimerDispatch::MAX_CATCH_UP);
        assert_eq!(timer.dropped, outcome.dropped_callbacks as u64);
        assert!(timer.next_due_ms > clock.now_ms());
        // before the due time: nothing
        let outcome = timer.tick(&clock, &mut queue);
        assert!(!outcome.any());
    }

    #[test]
    fn a_message_asking_for_another_tick_is_deferred_not_reentered() {
        let (mut timer, _host, clock) = started();
        let mut queue = FakeQueue { pending: vec![MessageEffect::TickAgain, MessageEffect::None, MessageEffect::TickAgain] };
        let outcome = timer.tick(&clock, &mut queue);
        assert_eq!(outcome.callbacks, 1); // one callback: no nested one ran
        assert_eq!(outcome.requested_again, 2);
        assert_eq!(timer.requested_again, 2);
        assert!(queue.pending.is_empty());
        // the deferred request runs on the next due tick like any message
        let mut queue = FakeQueue { pending: vec![MessageEffect::None] };
        assert_eq!(timer.tick(&clock, &mut queue).requested_again, 0);
    }

    #[test]
    fn an_unstarted_timer_does_nothing_and_a_backwards_clock_is_safe() {
        let mut timer = TimerDispatch::default();
        let clock = ManualClock::new(50);
        let mut queue = FakeQueue { pending: vec![MessageEffect::None; 3] };
        let outcome = timer.tick(&clock, &mut queue);
        assert!(!outcome.any() && outcome.dispatched == 0);
        assert_eq!(queue.pending.len(), 3); // untouched

        let (mut timer, _host, mut clock) = started();
        // exactly at the due time: one callback
        let due = timer.next_due_ms;
        clock.set(due);
        assert_eq!(timer.tick(&clock, &mut queue).callbacks, 1);
        // a clock that went backwards (a reset) is before the next due time: nothing, no panic
        clock.set(0);
        let outcome = timer.tick(&clock, &mut queue);
        assert!(!outcome.any());
        assert!(timer.next_due_ms > 0);
    }

    #[test]
    fn each_catch_up_callback_has_its_own_burst_limit() {
        let (mut timer, _host, mut clock) = started();
        let mut queue = FakeQueue { pending: vec![MessageEffect::None; 100] };
        clock.advance(32); // three intervals late: three callbacks
        let outcome = timer.tick(&clock, &mut queue);
        assert_eq!(outcome.callbacks, 3);
        assert_eq!(outcome.dispatched, 3 * TimerDispatch::MAX_PER_TICK);
        assert_eq!(queue.pending.len(), 100 - 3 * TimerDispatch::MAX_PER_TICK);
    }

    #[test]
    fn a_new_editor_replaces_the_old_and_a_refused_create_clears_it() {
        let mut gui = GuiExtension::new(WindowPlatform::Linux);
        assert!(gui.create(WINDOW_API_X11, false, || Some((320, 200))));
        assert!(gui.set_parent(WindowHandle(7)));
        // a second create replaces the editor: new size, unparented, hidden again
        assert!(gui.create(WINDOW_API_X11, false, || Some((640, 480))));
        let editor = gui.editor().unwrap();
        assert_eq!((editor.width, editor.height, editor.parent, editor.visible), (640, 480, None, false));
        // the wrong API refuses before touching the editor
        assert!(!gui.create(WINDOW_API_COCOA, false, || None));
        assert_eq!(gui.get_size(), Some((640, 480)));
        // the processor refuses: the old editor is gone (the C++'s editor.reset(nullptr))
        assert!(!gui.create(WINDOW_API_X11, false, || None));
        assert!(gui.editor().is_none());
    }

    #[test]
    fn a_refused_timer_registration_can_be_retried_and_stop_is_idempotent() {
        let mut timer = TimerDispatch::default();
        let mut host = FakeTimer { refuse: true, ..FakeTimer::default() };
        let clock = ManualClock::new(100);
        assert!(!timer.start(WindowPlatform::Linux, &mut host, &clock));
        assert!(timer.timer_id.is_none());
        // the host gains the extension later: the same dispatch registers then
        host.refuse = false;
        assert!(timer.start(WindowPlatform::Linux, &mut host, &clock));
        assert_eq!(timer.next_due_ms, 116);
        timer.stop(&mut host);
        timer.stop(&mut host);
        assert_eq!(host.unregistered, vec![1]); // unregistered once, not twice
        // a zero interval (a half-built dispatch) ticks nothing instead of dividing by zero
        let mut broken = TimerDispatch { timer_id: Some(9), interval_ms: 0, ..TimerDispatch::default() };
        let mut queue = FakeQueue { pending: vec![MessageEffect::None] };
        assert!(!broken.tick(&clock, &mut queue).any());
        assert_eq!(queue.pending.len(), 1);
        // the fake clock pins at the top instead of wrapping or panicking
        let mut clock = ManualClock::new(u64::MAX - 4);
        clock.advance(16);
        assert_eq!(clock.now_ms(), u64::MAX);
    }

    #[test]
    fn timer_id_zero_is_a_real_registration() {
        struct ZeroTimer;
        impl HostTimer for ZeroTimer {
            fn register_timer(&mut self, _interval_ms: u32) -> Option<u32> {
                Some(0)
            }
            fn unregister_timer(&mut self, timer_id: u32) {
                assert_eq!(timer_id, 0);
            }
        }
        let mut timer = TimerDispatch::default();
        let clock = ManualClock::new(0);
        assert!(timer.start(WindowPlatform::Linux, &mut ZeroTimer, &clock));
        let mut clock = clock;
        clock.advance(16);
        let mut queue = FakeQueue { pending: vec![MessageEffect::None] };
        assert_eq!(timer.tick(&clock, &mut queue).dispatched, 1);
        timer.stop(&mut ZeroTimer);
    }

    #[test]
    fn tick_again_every_message_is_bounded_across_catch_up_callbacks() {
        let (mut timer, _host, mut clock) = started();
        struct AlwaysAgain;
        impl MessageQueue for AlwaysAgain {
            fn dispatch_next(&mut self) -> Option<MessageEffect> {
                Some(MessageEffect::TickAgain)
            }
        }
        clock.advance(32); // three callbacks in this tick
        let outcome = timer.tick(&clock, &mut AlwaysAgain);
        assert_eq!(outcome.callbacks, 3);
        assert_eq!(outcome.dispatched, 3 * TimerDispatch::MAX_PER_TICK);
        assert_eq!(outcome.requested_again, outcome.dispatched);
        assert_eq!(timer.requested_again, outcome.requested_again as u64);
    }

    #[test]
    fn a_restarted_timer_schedules_from_the_new_time() {
        let (mut timer, mut host, mut clock) = started();
        timer.stop(&mut host);
        clock.advance(1000);
        assert!(timer.start(WindowPlatform::Linux, &mut host, &clock));
        assert_eq!(timer.next_due_ms, clock.now_ms() + 16);
        // the old due time would have been far in the past; no burst
        let mut queue = FakeQueue::default();
        let outcome = timer.tick(&clock, &mut queue);
        assert!(!outcome.any());
        clock.advance(16);
        assert_eq!(timer.tick(&clock, &mut queue).callbacks, 1);
    }
}
