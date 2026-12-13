//! Port of the rules of `src/ui/ToolWindow.cpp`: the keyed tool windows (one per key), their placement and resize
//! limits, focus on open, and the close that gives the main window the activation back.
//!
//! JUCE's `DocumentWindow` and the asynchronous delete are the host's ([`WindowHost`]).

use crate::window_host::{centred, resize_limits, Lifecycle, Rect, WindowHost, WindowKind, WindowSpec};

/// A component tree as the focus-on-open search sees it (`focusOnOpenTarget`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusNode {
    /// `focusOnOpen` was called on it.
    pub marked: bool,
    pub showing: bool,
    pub children: Vec<FocusNode>,
}

impl FocusNode {
    pub fn new(marked: bool, showing: bool, children: Vec<FocusNode>) -> Self {
        Self { marked, showing, children }
    }
}

/// The first marked, showing component in the tree, depth first (children in order).
pub fn focus_target(root: &FocusNode) -> Option<&FocusNode> {
    if root.marked && root.showing {
        return Some(root);
    }
    root.children.iter().find_map(focus_target)
}

/// What opening a tool window needs to know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolSpec {
    pub title: String,
    /// `""`: a window of its own, not found or replaced by key.
    pub key: String,
    pub size: (i32, i32),
    pub resizable: bool,
}

struct Entry<H> {
    handle: H,
    key: String,
    lifecycle: Lifecycle,
}

/// The open tool windows of one host.
pub struct ToolWindows<H: WindowHost> {
    host: H,
    entries: Vec<Entry<H::Handle>>,
}

impl<H: WindowHost> ToolWindows<H> {
    pub fn new(host: H) -> Self {
        Self { host, entries: Vec::new() }
    }

    pub fn host(&self) -> &H {
        &self.host
    }
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    /// The visible window with `key` (`findToolWindow`).
    pub fn find(&self, key: &str) -> Option<H::Handle> {
        self.entries
            .iter()
            .find(|e| e.key == key && e.lifecycle.is_visible())
            .map(|e| e.handle)
    }

    /// Opens a tool window: an old one with the same key closes first, the new one is centred on the main window (or
    /// the screen), gets the resize limits and gives the marked component the focus.
    pub fn open(
        &mut self,
        spec: ToolSpec,
        main_window: Option<(H::Handle, Rect, bool)>,
        screen: Rect,
        focus: Option<&FocusNode>,
    ) -> H::Handle {
        if !spec.key.is_empty() {
            if let Some(old) = self.find(&spec.key) {
                self.close(old, main_window.map(|(h, _, _)| h));
            }
        }
        let size = spec.size;
        let place = centred(size, main_window.map(|(_, bounds, _)| bounds), screen);
        let window = self.host.create(WindowSpec {
            kind: WindowKind::Tool,
            title: spec.title,
            key: spec.key.clone(),
            resizable: spec.resizable,
            owned_by_main: true,
            place: Some(place),
            size,
            ..Default::default()
        });
        self.entries.push(Entry { handle: window, key: spec.key, lifecycle: Lifecycle::new() });
        if let Some(entry) = self.entries.last_mut() {
            entry.lifecycle.created();
        }
        self.host.show(window);
        if spec.resizable {
            let (min_w, min_h, max_w, max_h) = resize_limits(size.0, size.1);
            let _ = (min_w, min_h, max_w, max_h); // the host applies them to its constrainer
        }
        // the main window is activated first when the window closes; on open the marked box takes the focus
        if focus.and_then(focus_target).is_some() {
            self.host.focus(window);
        }
        window
    }

    /// `closeSoon`: the main window takes the activation first (when this one has it), then the window hides and is
    /// deleted asynchronously.
    pub fn close(&mut self, window: H::Handle, main_window: Option<H::Handle>) {
        let Some(entry) = self.entries.iter_mut().find(|e| e.handle == window) else {
            return;
        };
        if entry.lifecycle.is_visible() {
            if let Some(main) = main_window {
                self.host.focus(main);
            }
        }
        if entry.lifecycle.begin_close() {
            self.host.hide(window);
            entry.lifecycle.finish_close();
            self.host.close(window);
        }
        self.entries.retain(|e| e.handle != window);
    }

    /// `closeToolWindowOf`: the window holding `content` (the caller knows its handle).
    pub fn close_all(&mut self, main_window: Option<H::Handle>) {
        let handles: Vec<_> = self.entries.iter().map(|e| e.handle).collect();
        for handle in handles {
            self.close(handle, main_window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_host::fake::FakeHost;

    fn spec(key: &str) -> ToolSpec {
        ToolSpec { title: "T".into(), key: key.into(), size: (400, 300), resizable: true }
    }

    #[test]
    fn same_key_closes_the_old_window() {
        let mut tools = ToolWindows::new(FakeHost::new());
        let first = tools.open(spec("k"), None, Rect::new(0, 0, 1000, 700), None);
        let second = tools.open(spec("k"), None, Rect::new(0, 0, 1000, 700), None);
        assert_ne!(first, second);
        assert_eq!(tools.find("k"), Some(second));
        // the old one was hidden and closed before the new one was created
        let calls: Vec<_> = tools.host().calls.iter().map(|(c, h)| (*c, *h)).collect();
        let old_hide = calls.iter().position(|c| *c == ("hide", first)).unwrap();
        let new_create = calls.iter().position(|c| *c == ("create", second)).unwrap();
        assert!(old_hide < new_create);
        assert_eq!(tools.host().count("close"), 1);
    }

    #[test]
    fn centred_on_the_main_window_and_limits() {
        let mut tools = ToolWindows::new(FakeHost::new());
        let main = tools.host_mut().create(WindowSpec::default());
        tools.open(spec(""), Some((main, Rect::new(100, 100, 1000, 800), true)), Rect::new(0, 0, 1920, 1080), None);
        let opened = &tools.host().specs.last().unwrap();
        assert_eq!(opened.place, Some(Rect::new(400, 350, 400, 300)));
        assert!(opened.resizable && opened.owned_by_main);
        assert_eq!(resize_limits(400, 300), (320, 200, 8192, 8192));
    }

    #[test]
    fn marked_component_takes_the_focus() {
        let mut tools = ToolWindows::new(FakeHost::new());
        let tree = FocusNode::new(
            false,
            true,
            vec![
                FocusNode::new(false, true, vec![]),
                FocusNode::new(false, true, vec![FocusNode::new(true, true, vec![])]),
                FocusNode::new(true, false, vec![]),
            ],
        );
        assert!(focus_target(&tree).is_some());
        tools.open(spec("k"), None, Rect::default(), Some(&tree));
        assert_eq!(tools.host().count("focus"), 1);
        // nothing marked: the window keeps its normal focus
        let mut tools = ToolWindows::new(FakeHost::new());
        tools.open(spec("k"), None, Rect::default(), Some(&FocusNode::new(false, true, vec![])));
        assert_eq!(tools.host().count("focus"), 0);
    }

    #[test]
    fn close_gives_the_main_window_the_activation_back() {
        let mut tools = ToolWindows::new(FakeHost::new());
        let main = tools.host_mut().create(WindowSpec::default());
        let window = tools.open(spec("k"), None, Rect::default(), None);
        tools.close(window, Some(main));
        let calls: Vec<_> = tools.host().calls.iter().map(|(c, h)| (*c, *h)).collect();
        let focus_main = calls.iter().position(|c| *c == ("focus", main)).unwrap();
        let hide = calls.iter().position(|c| *c == ("hide", window)).unwrap();
        let close = calls.iter().position(|c| *c == ("close", window)).unwrap();
        assert!(focus_main < hide && hide < close);
        assert_eq!(tools.find("k"), None);
    }
}
