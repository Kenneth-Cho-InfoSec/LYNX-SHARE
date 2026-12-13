//! The minimal window host the ported window front ends run on: create / show / hide / close / resize / focus / DPI.
//!
//! The C++ files subclass JUCE's `DocumentWindow` and call the OS through JUCE. The rules that decide *what* to do
//! (placement, z-order, modality, lifecycle, keyed windows, focus) are ported in Rust; the actual window creation stays
//! the host's job behind [`WindowHost`].

pub use crate::window_fit::Box as Rect;

/// What kind of window it is (the C++ classes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowKind {
    #[default]
    Tool,
    Plugin,
    Adr,
    PluginMonitor,
    LoopStarter,
    MacMenuBar,
    VideoMedia,
}

/// How a window takes input from the other windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Modality {
    /// Not modal.
    #[default]
    None,
    /// Modal to its parent window (JUCE's `enterModalState`).
    Window,
    /// Modal to the whole application.
    Application,
}

/// What the host creates a window from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowSpec {
    pub kind: WindowKind,
    pub title: String,
    /// The key tool windows are found and replaced by (`""`: none).
    pub key: String,
    pub resizable: bool,
    pub modal: Modality,
    /// Kept above the main window (owned by it), not above other programs.
    pub owned_by_main: bool,
    pub always_on_top: bool,
    /// Where it opens (top-left); `None`: centred.
    pub place: Option<Rect>,
    pub size: (i32, i32),
    /// A native child of the main window (docked), not a window of its own.
    pub docked: bool,
}

/// The lifecycle of one window, independent of the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Hidden,
    Showing,
    Closing,
    Closed,
}

/// A window's lifecycle state machine: shown / hidden, a close that finishes later (the C++ hides and deletes
/// asynchronously), and a reopen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lifecycle {
    state: State,
}

impl Lifecycle {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Showing | State::Hidden | State::Closing)
    }
    pub fn is_visible(&self) -> bool {
        self.state == State::Showing
    }
    /// A window was created.
    pub fn created(&mut self) -> bool {
        if self.state != State::Closed && self.state != State::Hidden {
            return false;
        }
        self.state = State::Showing;
        true
    }
    pub fn show(&mut self) -> bool {
        if !matches!(self.state, State::Hidden) {
            return false;
        }
        self.state = State::Showing;
        true
    }
    pub fn hide(&mut self) -> bool {
        if self.state != State::Showing {
            return false;
        }
        self.state = State::Hidden;
        true
    }
    /// A close was asked for: the window hides now and is deleted later.
    pub fn begin_close(&mut self) -> bool {
        if !matches!(self.state, State::Showing | State::Hidden) {
            return false;
        }
        self.state = State::Closing;
        true
    }
    /// The asynchronous delete ran.
    pub fn finish_close(&mut self) -> bool {
        if self.state != State::Closing {
            return false;
        }
        self.state = State::Closed;
        true
    }
}

/// The host: the only part that touches JUCE / the OS.
pub trait WindowHost {
    type Handle: Copy + Eq + std::fmt::Debug;

    fn create(&mut self, spec: WindowSpec) -> Self::Handle;
    fn show(&mut self, window: Self::Handle);
    fn hide(&mut self, window: Self::Handle);
    fn close(&mut self, window: Self::Handle);
    fn resize(&mut self, window: Self::Handle, bounds: Rect);
    fn focus(&mut self, window: Self::Handle);
    /// The display scale factor of the window (1.0 = 100 %).
    fn dpi_scale(&mut self, window: Self::Handle) -> f64;
}

/// A window's outer size centred on `parent` (or on the primary screen `screen` when there is no parent).
pub fn centred(size: (i32, i32), parent: Option<Rect>, screen: Rect) -> Rect {
    let area = parent.unwrap_or(screen);
    Rect::new(
        area.x + (area.w - size.0) / 2,
        area.y + (area.h - size.1) / 2,
        size.0,
        size.1,
    )
}

/// A resizable tool window's size limits: at least 320 x 200 (or a third of its size), at most 8192.
pub fn resize_limits(w: i32, h: i32) -> (i32, i32, i32, i32) {
    (320.max(w / 3), 200.max(h / 3), 8192, 8192)
}

/// A window kept reachable on its screen (the usable area `screen`).
pub fn fit_on_screen(bounds: Rect, screen: Rect) -> Rect {
    crate::window_fit::place(bounds, screen)
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// A host that records every call, for the window rules' tests.
    #[derive(Debug, Default)]
    pub struct FakeHost {
        pub specs: Vec<WindowSpec>,
        pub calls: Vec<(&'static str, usize)>,
        pub bounds: Vec<Rect>,
        pub dpi: Vec<f64>,
    }

    impl FakeHost {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn count(&self, call: &str) -> usize {
            self.calls.iter().filter(|(c, _)| *c == call).count()
        }
    }

    impl WindowHost for FakeHost {
        type Handle = usize;

        fn create(&mut self, spec: WindowSpec) -> Self::Handle {
            self.specs.push(spec);
            self.bounds.push(Rect::default());
            self.dpi.push(1.0);
            self.calls.push(("create", self.specs.len() - 1));
            self.specs.len() - 1
        }
        fn show(&mut self, window: Self::Handle) {
            self.calls.push(("show", window));
        }
        fn hide(&mut self, window: Self::Handle) {
            self.calls.push(("hide", window));
        }
        fn close(&mut self, window: Self::Handle) {
            self.calls.push(("close", window));
        }
        fn resize(&mut self, window: Self::Handle, bounds: Rect) {
            self.bounds[window] = bounds;
            self.calls.push(("resize", window));
        }
        fn focus(&mut self, window: Self::Handle) {
            self.calls.push(("focus", window));
        }
        fn dpi_scale(&mut self, window: Self::Handle) -> f64 {
            self.dpi[window]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_hides_then_deletes() {
        let mut l = Lifecycle::new();
        assert_eq!(l.state(), State::Hidden);
        assert!(l.created());
        assert!(l.is_visible());
        assert!(l.begin_close());
        assert!(!l.is_visible() && l.is_open());
        assert!(l.finish_close());
        assert!(!l.is_open());
        assert!(l.created()); // a new window after the old one went away
        assert!(l.hide());
        assert!(l.show());
        assert!(!l.show()); // already showing
        assert_eq!(l.state(), State::Showing);
    }

    #[test]
    fn placement_and_limits() {
        assert_eq!(centred((400, 300), Some(Rect::new(100, 100, 1000, 800)), Rect::new(0, 0, 1920, 1080)), Rect::new(400, 350, 400, 300));
        assert_eq!(centred((400, 300), None, Rect::new(0, 0, 1000, 700)), Rect::new(300, 200, 400, 300));
        assert_eq!(resize_limits(900, 600), (320, 200, 8192, 8192));
        assert_eq!(resize_limits(1500, 900), (500, 300, 8192, 8192));
        assert_eq!(fit_on_screen(Rect::new(100, -50, 600, 900), Rect::new(0, 0, 1280, 700)), Rect::new(100, 0, 600, 900));
    }
}
