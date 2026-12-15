//! The dead-editor-window state of `CrashGuard.cpp`'s guarded message dispatch (`dispatchGuarded`,
//! `underDeadWindow`, `isDead`): a faulted plugin editor stays dead until it is closed, and its messages are
//! dropped (a dirty one would be painted again at once). The Win32 calls (`GetAncestor`, `GetWindow`,
//! `ValidateRect`, `DispatchMessageW`, the SEH filter) stay OS glue; the window relationships come in as
//! closures.

/// The most faulted editor windows remembered (the C++ `maxDeadWindows`).
pub const MAX_DEAD_WINDOWS: usize = 16;
/// The most windows walked up one owner chain.
pub const MAX_OWNER_DEPTH: usize = 8;
/// `WM_PAINT`: a dropped paint of a dead window is validated instead.
pub const WM_PAINT: u32 = 0x000F;

/// The faulted editor roots (top-level windows) that are still dead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeadWindows {
    windows: [usize; MAX_DEAD_WINDOWS],
}

impl DeadWindows {
    /// Whether `root` is a faulted editor (a null handle never is).
    pub fn is_dead(&self, root: usize) -> bool {
        root != 0 && self.windows.contains(&root)
    }

    /// The editor is gone (`forgetWindow`): its handle may be reused.
    pub fn forget(&mut self, root: usize) {
        for window in &mut self.windows {
            if *window == root {
                *window = 0;
            }
        }
    }

    /// Remembers a faulted editor in the first free slot (or where it already is). A full list keeps the old ones.
    pub fn remember(&mut self, root: usize) {
        for window in &mut self.windows {
            if *window == 0 || *window == root {
                *window = root;
                break;
            }
        }
    }

    /// `underDeadWindow`: the window, its top-level window, or a window up its owner chain (at most
    /// [`MAX_OWNER_DEPTH`] roots) is a faulted editor. LYNX makes plugin windows owned by the main window,
    /// so the owner chain is walked instead of `GA_ROOTOWNER`.
    pub fn under_dead_window(
        &self,
        window: usize,
        mut root_of: impl FnMut(usize) -> Option<usize>,
        mut owner_of: impl FnMut(usize) -> Option<usize>,
    ) -> bool {
        if window == 0 {
            return false;
        }
        let mut h = root_of(window);
        for _ in 0..MAX_OWNER_DEPTH {
            let Some(root) = h else { return false };
            if self.is_dead(root) {
                return true;
            }
            h = owner_of(root).and_then(&mut root_of);
        }
        false
    }
}

/// What `dispatchGuarded` does with one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAction {
    Dispatch,
    /// A dead editor's message: dropped.
    Drop,
    /// A dead editor's `WM_PAINT`: dropped, and the window validated so it is not asked again.
    ValidateAndDrop,
}

impl DeadWindows {
    /// The message decision: a faulted editor's messages are dropped until it is closed.
    pub fn message_action(
        &self,
        window: usize,
        message: u32,
        root_of: impl FnMut(usize) -> Option<usize>,
        owner_of: impl FnMut(usize) -> Option<usize>,
    ) -> MessageAction {
        if window != 0 && self.under_dead_window(window, root_of, owner_of) {
            if message == WM_PAINT {
                MessageAction::ValidateAndDrop
            } else {
                MessageAction::Drop
            }
        } else {
            MessageAction::Dispatch
        }
    }
}

/// A fault caught for a plugin editor window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowFaultCaught {
    pub root: usize,
    pub module: String,
    pub frame: usize,
}

/// `windowFilter`'s attribution: the first frame outside Windows' modules decides who faulted (a C++ throw
/// starts in KERNELBASE's `RaiseException`). A frame in no module is skipped (a plugin's JIT); a LYNX frame
/// stays a crash (its crash file and report); a module path is offered to `claim`, which returns the editor's
/// top-level window when it owns one. `window` is the message's window handle.
pub fn window_filter_decision(
    window: usize,
    code: u32,
    frames: &[usize],
    modules: &dyn crate::crash_handlers::ModuleTable,
    mut claim: impl FnMut(usize, &str) -> Option<usize>,
) -> Option<WindowFaultCaught> {
    if !crate::crash_handlers::window_fault_catchable(code) {
        return None;
    }
    for (i, &address) in frames.iter().enumerate() {
        let Some(module) = modules.module_of(address) else { continue };
        let Some(path) = modules.name(module) else { continue };
        if modules.is_system(module) {
            continue;
        }
        if !modules.is_lynx_executable(module) {
            if let Some(root) = claim(window, path) {
                return Some(WindowFaultCaught { root, module: path.to_owned(), frame: i });
            }
        }
        break;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn chain(pairs: &[(usize, usize)]) -> (HashMap<usize, usize>, HashMap<usize, usize>) {
        // every handle is its own root, and pairs give child -> owner
        let mut root = HashMap::new();
        let mut owner = HashMap::new();
        for &(child, parent) in pairs {
            root.insert(child, child);
            root.insert(parent, parent);
            owner.insert(child, parent);
        }
        (root, owner)
    }

    #[test]
    fn dead_windows_are_remembered_once_until_forgotten() {
        let mut dead = DeadWindows::default();
        assert!(!dead.is_dead(0));
        dead.remember(7);
        dead.remember(7);
        dead.remember(9);
        assert!(dead.is_dead(7) && dead.is_dead(9) && !dead.is_dead(8));
        dead.forget(7);
        assert!(!dead.is_dead(7) && dead.is_dead(9));
        dead.forget(7); // (already gone)
        for i in 1..=MAX_DEAD_WINDOWS {
            dead.remember(i);
        }
        // full: the old entries stay, a new one is not kept
        dead.remember(MAX_DEAD_WINDOWS + 1);
        assert!(dead.is_dead(9) && !dead.is_dead(MAX_DEAD_WINDOWS + 1));
    }

    #[test]
    fn the_owner_chain_is_walked_up_to_eight_roots() {
        let mut dead = DeadWindows::default();
        dead.remember(100);
        let (root, owner) = chain(&[(1, 2), (2, 100)]);
        assert!(dead.under_dead_window(1, |w| root.get(&w).copied(), |w| owner.get(&w).copied()));
        assert!(!dead.under_dead_window(0, |w| root.get(&w).copied(), |w| owner.get(&w).copied()));
        // the window itself, and the top-level window, count
        assert!(dead.under_dead_window(100, |w| root.get(&w).copied(), |w| owner.get(&w).copied()));
        // a dead editor nine roots up is past the cap
        let mut deep = DeadWindows::default();
        deep.remember(999);
        let pairs: Vec<(usize, usize)> = (1..=8).map(|i| (i, i + 1)).chain([(9, 999)]).collect();
        let (root, owner) = chain(&pairs);
        assert!(!deep.under_dead_window(1, |w| root.get(&w).copied(), |w| owner.get(&w).copied()));
        let pairs: Vec<(usize, usize)> = (1..=6).map(|i| (i, i + 1)).chain([(7, 999)]).collect();
        let (root, owner) = chain(&pairs);
        assert!(deep.under_dead_window(1, |w| root.get(&w).copied(), |w| owner.get(&w).copied()));
    }

    #[test]
    fn the_first_frame_outside_windows_decides_who_faulted() {
        use crate::crash_handlers::{ModuleId, ModuleTable};
        const LYNX: usize = 0x1_0000;
        const SYS: usize = 0x2_0000;
        const PLUG: usize = 0x3_0000;
        const JIT: usize = 0x4_0000;
        struct Modules;
        impl ModuleTable for Modules {
            fn module_of(&self, address: usize) -> Option<ModuleId> {
                [LYNX, SYS, PLUG, JIT].into_iter().find(|m| address >= *m && address < m + 0x1000).map(ModuleId)
            }
            fn is_system(&self, module: ModuleId) -> bool {
                module.0 == SYS
            }
            fn is_lynx_executable(&self, module: ModuleId) -> bool {
                module.0 == LYNX
            }
            fn name(&self, module: ModuleId) -> Option<&str> {
                match module.0 {
                    LYNX => Some("C:\\LYNX\\LYNX.exe"),
                    SYS => Some("C:\\Windows\\System32\\KERNELBASE.dll"),
                    PLUG => Some("C:\\Plugins\\a.vst3"),
                    _ => None,
                }
            }
        }
        let caught = window_filter_decision(5, 0xC000_0005, &[SYS, JIT, PLUG + 0x10, PLUG], &Modules, |window, path| {
            assert_eq!(window, 5);
            (path == "C:\\Plugins\\a.vst3").then_some(77)
        })
        .expect("caught");
        assert_eq!(caught, WindowFaultCaught { root: 77, module: "C:\\Plugins\\a.vst3".into(), frame: 2 });
        // the window does not claim it: no catch
        assert_eq!(window_filter_decision(5, 0xC000_0005, &[PLUG], &Modules, |_, _| None), None);
        // LYNX's own frame is never offered, and ends the walk
        let mut claims = 0;
        assert_eq!(window_filter_decision(5, 0xC000_0005, &[LYNX, PLUG], &Modules, |_, _| { claims += 1; Some(1) }), None);
        assert_eq!(claims, 0);
        // a code the editor may not catch, and an empty walk
        assert_eq!(window_filter_decision(5, 0xC000_0374, &[PLUG], &Modules, |_, _| Some(1)), None);
        assert_eq!(window_filter_decision(5, 0xC000_0005, &[], &Modules, |_, _| Some(1)), None);
    }

    #[test]
    fn a_dead_editors_messages_are_dropped_and_its_paint_validated() {
        let mut dead = DeadWindows::default();
        dead.remember(100);
        let (root, owner) = chain(&[(1, 100)]);
        let action = |window, message| dead.message_action(window, message, |w| root.get(&w).copied(), |w| owner.get(&w).copied());
        assert_eq!(action(1, WM_PAINT), MessageAction::ValidateAndDrop);
        assert_eq!(action(1, 0x0201), MessageAction::Drop);
        assert_eq!(action(2, 0x0201), MessageAction::Dispatch);
        assert_eq!(action(0, WM_PAINT), MessageAction::Dispatch); // (no window: dispatched)
    }
}
