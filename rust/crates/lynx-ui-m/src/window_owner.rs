//! Port of the rules of `src/ui/WindowOwner.cpp`: keeping secondary windows above the main window, fitting them on
//! the screen, docking / detaching / drawing editors in the main window, and the desktop stacking order.
//!
//! The native window calls (ownership, chrome, activation) are the host's.

use crate::window_fit::{place, Box, Frame};

pub use crate::window_host::Rect;

/// The typical native title bar and borders when no LYNX window is on screen yet.
pub const TYPICAL_FRAME: Frame = Frame { left: 8, top: 32, right: 8, bottom: 8 };

/// The frame LYNX uses for a window: its own once it is on screen, else another LYNX window's (the same window
/// manager draws them), else a typical native title bar.
pub fn window_frame(own: Option<Frame>, other: Option<Frame>) -> Frame {
    own.or(other).unwrap_or(TYPICAL_FRAME)
}

/// Whether docked editors are drawn by the main window right now: only on Windows; `LYNX_EDITORS_IN_MAIN=1` / `0`
/// overrides the setting.
pub fn editors_in_main_now(windows: bool, env: Option<&str>, setting: bool) -> bool {
    if !windows {
        return false;
    }
    match env.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => setting,
    }
}

/// Whether the main window may draw a docked editor instead of a native child window: not a hosted plugin's editor,
/// not a window that asked to keep its own window, not an always-on-top one, and no native view inside.
pub fn main_window_can_draw(keep_own_window: bool, always_on_top: bool, holds_audio_editor: bool, holds_native_view: bool) -> bool {
    !(keep_own_window || always_on_top || holds_audio_editor || holds_native_view)
}

/// What `fitWindowOnScreen` knows about a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FitWindow {
    pub on_desktop: bool,
    pub visible: bool,
    /// A native child of the main window: placed in the workspace, not fitted.
    pub docked: bool,
    pub full_screen: bool,
    pub minimised: bool,
    pub resizable: bool,
    pub bounds: Rect,
    pub frame: Frame,
    /// The usable area of the window's display.
    pub area: Rect,
    pub min_size: (i32, i32),
}

/// The content bounds `fitWindowOnScreen` sets, or `None` when it leaves the window alone.
pub fn fit_window_on_screen(w: FitWindow) -> Option<Rect> {
    if !w.on_desktop || !w.visible || w.docked || w.full_screen || w.minimised {
        return None;
    }
    let mut content = w.bounds;
    if w.resizable {
        let width = content.w.min(w.area.w - w.frame.left - w.frame.right);
        let height = content.h.min(w.area.h - w.frame.top - w.frame.bottom);
        content.w = width.max(w.min_size.0).max(1);
        content.h = height.max(w.min_size.1).max(1);
    }
    let outer = Box::new(
        content.x - w.frame.left,
        content.y - w.frame.top,
        content.w + w.frame.left + w.frame.right,
        content.h + w.frame.top + w.frame.bottom,
    );
    let placed = place(outer, w.area);
    let moved = Rect::new(placed.x + w.frame.left, placed.y + w.frame.top, content.w, content.h);
    (moved != w.bounds).then_some(moved)
}

/// `keepAboveMainWindow`'s first decision: a docked window is placed in the workspace, not owned or fitted.
pub fn keeps_own_place(docked: bool) -> bool {
    !docked
}

/// One desktop window, for the stacking order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackItem {
    pub id: u64,
    /// A native child of the main window (a panel, a docked plugin window).
    pub attached_child: bool,
    /// Above the main window (owned by it, or a child).
    pub above_main: bool,
    pub showing: bool,
    pub always_on_top: bool,
    /// The window system's depth (0 = topmost), when known.
    pub depth: Option<i32>,
}

/// The desktop windows JUCE must list after the main window, back to front: the main window's attached children in
/// their stacking order first, then the windows kept above it in their screen order.
pub fn stacking_order(items: &[StackItem]) -> Vec<u64> {
    let mut children: Vec<&StackItem> = items
        .iter()
        .filter(|i| i.attached_child && i.showing && !i.always_on_top)
        .collect();
    children.sort_by_key(|i| i.depth.unwrap_or(i32::MAX));
    let mut above: Vec<&StackItem> = items
        .iter()
        .filter(|i| !i.attached_child && i.showing && !i.always_on_top && i.above_main)
        .collect();
    // on Windows: the deepest (lowest on the screen) first, so raising them in turn keeps the order
    above.sort_by_key(|i| std::cmp::Reverse(i.depth.unwrap_or(i32::MIN)));
    children.into_iter().chain(above).map(|i| i.id).collect()
}

/// Whether the desktop list already has `wanted` after `main` (`dockstack::listMatches`): `at` gives a window's place
/// in the list, -1 when it is not there.
pub fn list_matches(main: u64, wanted: &[u64], at: impl Fn(u64) -> i32) -> bool {
    crate::dock_stack::list_matches(&main, wanted, |w| at(*w))
}

/// A window that goes away while it is the active one gives the activation back to the main window, not to whatever
/// program the OS picks next (`OwnershipKeeper::componentVisibilityChanged`).
pub fn gives_activation_back_on_hide(visible: bool, active: bool) -> bool {
    !visible && active
}

/// Same, for a window deleted while it is still shown and active (`componentBeingDeleted`).
pub fn gives_activation_back_on_delete(visible: bool, has_peer: bool, foreground: bool) -> bool {
    visible && has_peer && foreground
}

/// `applyOwnership` skips a docked window: its parent is already the main window.
pub fn applies_ownership(docked: bool) -> bool {
    !docked
}

/// Whether Esc closes the window: the switch is on and the window is visible (`closeOnEscape`).
pub fn escape_closes(enabled: bool, visible: bool, is_document_window: bool) -> bool {
    enabled && visible && is_document_window
}

// --- the remaining pure decisions of `WindowOwner.cpp`: key routing, the linked / press-raised focus ----------------
// --- rules, the dock clamps, the scan-code tables, the logo tier, the GPU choice and the CPU counters. ----------------
// --- The native calls behind them (hooks, peer introspection, `GetProcessTimes`, the keyboard layouts) stay the host's. ---

/// Win32 virtual-key codes used by `juceKeyCodeOf` / `punctuationKeyCode` (`VK_*`).
mod vk {
    pub const BACK: i32 = 0x08;
    pub const TAB: i32 = 0x09;
    pub const RETURN: i32 = 0x0D;
    pub const ESCAPE: i32 = 0x1B;
    pub const SPACE: i32 = 0x20;
    pub const PRIOR: i32 = 0x21; // Page Up
    pub const NEXT: i32 = 0x22; // Page Down
    pub const END: i32 = 0x23;
    pub const HOME: i32 = 0x24;
    pub const LEFT: i32 = 0x25;
    pub const UP: i32 = 0x26;
    pub const RIGHT: i32 = 0x27;
    pub const DOWN: i32 = 0x28;
    pub const INSERT: i32 = 0x2D;
    pub const DELETE: i32 = 0x2E;
    pub const NUMPAD0: i32 = 0x60;
    pub const ADD: i32 = 0x6B; // numpad '+'
    pub const SUBTRACT: i32 = 0x6D; // numpad '-'
    pub const F1: i32 = 0x70;
    pub const OEM_1: i32 = 0xBA;
    pub const OEM_3: i32 = 0xC0;
    pub const OEM_4: i32 = 0xDB;
    pub const OEM_8: i32 = 0xDF;
}

/// The JUCE key code of a Win32 virtual key (`juceKeyCodeOf`): letters and digits keep their character, F-keys and
/// the numpad offset from their JUCE bases, everything unmapped is 0.
pub fn juce_key_code_of(vk: i32) -> i32 {
    use lynx_platform::keys::key as k;
    if (b'A' as i32..=b'Z' as i32).contains(&vk) || (b'0' as i32..=b'9' as i32).contains(&vk) {
        return vk;
    }
    if (vk::F1..=vk::F1 + 11).contains(&vk) {
        return k::F1 + (vk - vk::F1);
    }
    if (vk::NUMPAD0..=vk::NUMPAD0 + 9).contains(&vk) {
        return k::NUMPAD0 + (vk - vk::NUMPAD0);
    }
    match vk {
        vk::SPACE => k::SPACE,
        vk::RETURN => k::ENTER,
        vk::TAB => k::TAB,
        vk::DELETE => k::DEL,
        vk::BACK => k::BACKSPACE,
        vk::INSERT => k::INSERT,
        vk::UP => k::UP,
        vk::DOWN => k::DOWN,
        vk::LEFT => k::LEFT,
        vk::RIGHT => k::RIGHT,
        vk::HOME => k::HOME,
        vk::END => k::END,
        vk::PRIOR => k::PAGE_UP,
        vk::NEXT => k::PAGE_DOWN,
        vk::ADD => k::NUMPAD_PLUS,
        vk::SUBTRACT => k::NUMPAD_MINUS,
        _ => 0,
    }
}

/// Whether `vk` is one of the punctuation keys whose JUCE code comes from the layout (`punctuationKeyCode`'s range).
pub fn is_punctuation_vk(vk: i32) -> bool {
    (vk::OEM_1..=vk::OEM_3).contains(&vk) || (vk::OEM_4..=vk::OEM_8).contains(&vk)
}

/// A plain character key: a letter or a digit with neither Ctrl nor Alt held (`hostTakesShortcut`'s test; Shift is fine).
pub fn plain_character(vk: i32, ctrl: bool, alt: bool) -> bool {
    ((b'A' as i32..=b'Z' as i32).contains(&vk) || (b'0' as i32..=b'9' as i32).contains(&vk)) && !ctrl && !alt
}

/// Whether a plain-key press goes to the host (`hostTakesPlainKey`): both handlers installed, a real key code, no
/// Ctrl/Alt, the window's option allows it and the host's handler takes it.
pub fn host_takes_plain_key(has_handler: bool, has_allowed: bool, key_code: i32, ctrl: bool, alt: bool, allowed: bool, handler_takes: bool) -> bool {
    if !has_handler || !has_allowed || key_code == 0 || ctrl || alt {
        return false;
    }
    allowed && handler_takes
}

/// Whether a shortcut press goes to the host (`hostTakesShortcut`): a handler is installed, it is not Esc, the key
/// maps to a JUCE code, it is not a plain character key (those stay the plugin's), and the handler takes it.
pub fn host_takes_shortcut(vk: i32, ctrl: bool, alt: bool, has_handler: bool, handler_takes: bool) -> bool {
    if !has_handler || vk == vk::ESCAPE || juce_key_code_of(vk) == 0 {
        return false;
    }
    !plain_character(vk, ctrl, alt) && handler_takes
}

/// What a secondary window does with a key (`SecondaryKeyForwarder::keyPressed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondaryKey {
    /// Not consumed here: the window's own handling continues.
    Pass,
    /// Esc on a visible document window with the switch on: close it (asynchronously).
    CloseOnEscape,
    /// Consumed here.
    Consumed,
}

/// The forwarder's precedence: a window that owns its keys sees none of it; Esc may close; a plain key a plugin
/// window got back goes to the left-over handler when it takes it; else the window's handler decides.
#[allow(clippy::too_many_arguments)]
pub fn secondary_key_route(
    own_keys: bool,
    is_escape: bool,
    esc_enabled: bool,
    esc_visible: bool,
    esc_is_document: bool,
    plugin_window: bool,
    has_left_handler: bool,
    ctrl: bool,
    alt: bool,
    left_takes: bool,
    has_handler: bool,
    handler_takes: bool,
) -> SecondaryKey {
    if own_keys {
        return SecondaryKey::Pass;
    }
    if is_escape {
        return if escape_closes(esc_enabled, esc_visible, esc_is_document) {
            SecondaryKey::CloseOnEscape
        } else {
            SecondaryKey::Pass
        };
    }
    if plugin_window && has_left_handler && !ctrl && !alt && left_takes {
        return SecondaryKey::Consumed;
    }
    if !has_handler {
        return SecondaryKey::Pass;
    }
    if handler_takes { SecondaryKey::Consumed } else { SecondaryKey::Pass }
}

/// Whether a key a hosted plugin's view left unused goes to the host (`PluginLeftKeys`): not Esc, no Ctrl/Alt, and
/// the handler takes it.
pub fn plugin_left_key_takes(is_escape: bool, ctrl: bool, alt: bool, left_takes: bool) -> bool {
    !is_escape && !ctrl && !alt && left_takes
}

/// What an editor drawn by the main window does with a key (`EditorKeys`): Tab moves the focus on; anything else goes
/// to the main window's shortcuts and stops there (it never reaches the main window's own key handling).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKey {
    PassThrough,
    ForwardAndConsume,
}

pub fn editor_key_route(is_tab: bool) -> EditorKey {
    if is_tab {
        EditorKey::PassThrough
    } else {
        EditorKey::ForwardAndConsume
    }
}

/// The linked-window focus rule's memory (`linkedWindowFocused`): the last linked window that had the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkedFocus {
    last: Option<u64>,
}

impl LinkedFocus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Focus changed to `window`. `link_insert` is the window's marked insert slot (`None`: not a linked window, which
    /// also forgets the last one). Returns the (channel, insert) to report, or `None` when nothing is reported: no
    /// handler installed (the last window is kept), or the same window again (a click inside it, not a new focus).
    pub fn focused(&mut self, window: u64, link_insert: Option<i32>, channel: i32, handler_present: bool) -> Option<(i32, i32)> {
        let Some(insert) = link_insert else {
            self.last = None;
            return None;
        };
        if !handler_present || self.last == Some(window) {
            return None;
        }
        self.last = Some(window);
        Some((channel, insert))
    }
}

/// Issue #191's switch (`fix191On`): on unless the environment says exactly "0" (trimmed).
pub fn fix191_on(env: Option<&str>) -> bool {
    env.map(str::trim) != Some("0")
}

/// Where an editor raised by a press lives, for `keepPressRaisedEditorsInFront`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressPlace {
    /// Drawn by the main window.
    InMain,
    /// A native child of the main window.
    Attached,
    /// A window of its own: above the panels anyway, nothing to do.
    OwnWindow,
}

/// The presses that raised editors (`pressRaised`): only the current press matters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PressRaisedList {
    entries: Vec<(u64, i64)>, // (window id, mouse-down time)
}

impl PressRaisedList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `noteEditorRaised`: with the switch off or no press going on, nothing is noted. Otherwise entries of dead
    /// windows, of an older press and of this same window are forgotten, then this window is added for the press.
    pub fn note(&mut self, id: u64, press: Option<i64>, fix_on: bool, alive: impl Fn(u64) -> bool) {
        let Some(press) = press.filter(|_| fix_on) else {
            return;
        };
        self.entries.retain(|&(w, p)| alive(w) && p == press && w != id);
        self.entries.push((id, press));
    }

    /// `keepPressRaisedEditorsInFront`: the list is always consumed. Of the entries of this press, the visible ones
    /// drawn by the main window or attached as native children are raised (returned, in order); a window of its own
    /// is skipped. (`any` in the C++ is "the returned list is not empty".)
    pub fn take_raised(&mut self, press: i64, visible: impl Fn(u64) -> bool, place: impl Fn(u64) -> PressPlace) -> Vec<u64> {
        let taken = std::mem::take(&mut self.entries);
        taken
            .into_iter()
            .filter(|&(w, p)| w != 0 && p == press && visible(w))
            .filter(|&(w, _)| place(w) != PressPlace::OwnWindow)
            .map(|(w, _)| w)
            .collect()
    }
}

/// Whether a window is a floating panel window (`isFloatingPanelWindow`): it has a top-level window, it is not the
/// main window, and it carries the panel property.
pub fn is_floating_panel(has_top: bool, top_is_main: bool, panel_property: bool) -> bool {
    has_top && !top_is_main && panel_property
}

/// `openedFromFloatingPanel`: the switch on, and — for a recent press (a button held, or pressed under a second ago)
/// — the window under the mouse is a floating panel; otherwise the focused window is.
pub fn opened_from_floating_panel(fix_on: bool, dragging: bool, seconds_since_down: f64, under_mouse_is_panel: bool, focused_is_panel: bool) -> bool {
    if !fix_on {
        return false;
    }
    if dragging || seconds_since_down < 1.0 {
        under_mouse_is_panel
    } else {
        focused_is_panel
    }
}

/// `DockPlaceKeeper`: a docked window moved by its title bar or border keeps at least 80 px of its width and 24 px of
/// its height inside the workspace (x may go negative, y may not).
pub fn dock_place_clamp(x: i32, y: i32, w: i32, _h: i32, area_w: i32, area_h: i32) -> (i32, i32) {
    (x.clamp(-w + 80, (area_w - 80).max(0)), y.clamp(0, (area_h - 24).max(0)))
}

/// `dockOrKeepAbove`'s opening clamp: the window's top-left kept inside the workspace bounds.
pub fn dock_open_clamp(x: i32, y: i32, w: i32, h: i32, bounds_w: i32, bounds_h: i32) -> (i32, i32) {
    (x.clamp(0, (bounds_w - w).max(0)), y.clamp(0, (bounds_h - h).max(0)))
}

/// Whether a docked editor must move when the in-main setting flips (`moveDockedEditors`' skip test): it already is
/// where it should be, or it should move in but the main window cannot draw it.
pub fn editor_needs_move(in_main: bool, into_main: bool, can_draw: bool) -> bool {
    !(in_main == into_main || (into_main && !can_draw))
}

/// The sibling right below `stand` in the workspace's stacking order (bottom up), or `None` when it is first or not
/// among them (`moveDockedEditors`' `below`).
pub fn sibling_below(siblings: &[u64], stand: u64) -> Option<u64> {
    match siblings.iter().position(|&s| s == stand) {
        Some(i) if i > 0 => siblings.get(i - 1).copied(),
        _ => None,
    }
}

/// The size `logoAt` caches an image at: the request clamped to 8..=512 px.
pub fn logo_size(px: i32) -> i32 {
    px.clamp(8, 512)
}

/// Which embedded logo `logoAt` starts from for a (clamped) size: the tiny image up to 20 px, the small one up to
/// 32 px, else the 512 px one (then halved down, then scaled exactly by the host).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoSource {
    Tiny,
    Small,
    Full,
}

pub fn logo_source(px: i32) -> LogoSource {
    match logo_size(px) {
        ..=20 => LogoSource::Tiny,
        ..=32 => LogoSource::Small,
        _ => LogoSource::Full,
    }
}

/// The saved GPU-rendering choice (`gpuRenderingEnabled`): off only when the trimmed file says exactly "0".
pub fn gpu_rendering_from_saved(saved: &str) -> bool {
    saved.trim() != "0"
}

/// The rendering engine `applyToPeer` asks for: `None` when JUCE offers fewer than two (nothing to change), else the
/// last (Direct2D) for GPU, the first (software) against it.
pub fn wanted_rendering_engine(num_engines: usize, gpu: bool) -> Option<usize> {
    if num_engines < 2 {
        return None;
    }
    Some(if gpu { num_engines - 1 } else { 0 })
}

/// Whether the GPU choice applies to a window (`setGpuRenderingEnabled`): plugin windows stay on the software renderer.
pub fn gpu_applies_to_window(on: bool, lynx_gdi: bool) -> bool {
    on && !lynx_gdi
}

/// A FILETIME pair as seconds (`processCpuSeconds` / `threadCpuSeconds`): each count is in 100 ns units, kernel and
/// user times summed (unsigned wrap, as in the C++).
pub fn filetime_seconds(kernel_100ns: u64, user_100ns: u64) -> f64 {
    kernel_100ns.wrapping_add(user_100ns) as f64 * 1e-7
}

/// The time-stamp counter rate (`cpuCyclesPerSecond`): the cycle delta over the measured seconds, 0 when no time
/// passed (or the measurement failed).
pub fn cycles_per_second(delta_cycles: u64, delta_seconds: f64) -> f64 {
    if delta_seconds > 0.0 {
        delta_cycles as f64 / delta_seconds
    } else {
        0.0
    }
}

/// Whether a thread is among the ones `setThreadPriorities` wants: the message thread itself, a thread starting in a
/// `module:<name>` module (file name containing it, case-insensitively), or a thread whose description contains any
/// of the parts (case-sensitively, the parts as given).
pub fn thread_wanted(thread_name: &str, module_file_name: Option<&str>, parts: &[&str], message_thread: bool, is_self: bool) -> bool {
    let mut wanted = message_thread && is_self;
    for part in parts {
        if !wanted {
            if let Some(module) = part.strip_prefix("module:") {
                wanted = module_file_name
                    .map(|m| m.to_lowercase().contains(&module.to_lowercase()))
                    .unwrap_or(false);
            }
        }
    }
    if !wanted {
        wanted = parts.iter().any(|p| thread_name.contains(p));
    }
    wanted
}

/// One component of a dialog, for `firstTextField`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DialogNode {
    pub id: u64,
    pub visible: bool,
    pub enabled: bool,
    pub is_editor: bool,
    pub read_only: bool,
    pub wants_focus: bool,
    /// Position in the dialog.
    pub x: i32,
    pub y: i32,
    pub children: Vec<DialogNode>,
}

/// The editable text field a dialog focuses first (`firstTextField`): the topmost (then leftmost) visible, enabled,
/// non-read-only editor that wants the keyboard focus, found depth-first. Invisible or disabled subtrees are skipped
/// whole; a qualifying editor's own children are not searched, a non-qualifying one's are.
pub fn first_text_field(dialog: &DialogNode) -> Option<u64> {
    fn walk(node: &DialogNode, best: &mut Option<(i32, i32, u64)>) {
        for child in &node.children {
            if !child.visible || !child.enabled {
                continue;
            }
            if child.is_editor && !child.read_only && child.wants_focus {
                let better = match *best {
                    None => true,
                    Some((bx, by, _)) => child.y < by || (child.y == by && child.x < bx),
                };
                if better {
                    *best = Some((child.x, child.y, child.id));
                }
                continue;
            }
            walk(child, best);
        }
    }
    let mut best = None;
    walk(dialog, &mut best);
    best.map(|(_, _, id)| id)
}

/// The largest key code `scanCodeOfKeyCode` accepts on Windows and macOS (the others are not character keys).
pub const SCAN_CODE_MAX_BMP: i32 = 0xFFFF;
/// The largest key code it accepts on Linux / BSD (a Unicode code point).
pub const SCAN_CODE_MAX_UNICODE: i32 = 0x10FFFF;

/// The range guard of `scanCodeOfKeyCode`: above space and at most `max` (Space, F-keys, arrows, the numpad: not
/// character keys).
pub fn scan_code_in_range(code: i32, max: i32) -> bool {
    code > ' ' as i32 && code <= max
}

/// The X11 keysym of a character (`scanCodeOfKeyCode` on Linux): Latin-1 keysyms are the characters, the others are
/// `0x01000000 + code point`.
pub fn linux_keysym(ch: i32) -> u32 {
    if ch < 0x100 {
        ch as u32
    } else {
        0x0100_0000 + ch as u32
    }
}

/// The keycode window `XKeyboard::scanCodeOf` searches: from the 9th keycode (or the display's first) to the 8th past
/// the largest PC scan code; the scan code is the keycode minus 8.
pub fn x11_keycode_range(first: i32, last: i32) -> (i32, i32) {
    (first.max(9), last.min(8 + 0x7F))
}

/// macOS `kVK_ANSI_*` (0x00..0x32) to PC scan code (`scanCodeOfKeyCode`); 0: not a key of the typing block.
pub const MAC_SCAN_OF_VIRTUAL_KEY: [u8; 51] = [
    0x1E, 0x1F, 0x20, 0x21, 0x23, 0x22, 0x2C, 0x2D, 0x2E, 0x2F, 0x00, 0x30, 0x10, 0x11, 0x12, 0x13, // A S D F H G Z X C V - B Q W E R
    0x15, 0x14, 0x02, 0x03, 0x04, 0x05, 0x07, 0x06, 0x0D, 0x0A, 0x08, 0x0C, 0x09, 0x0B, 0x1B, 0x18, // Y T 1 2 3 4 6 5 = 9 7 - 8 0 ] O
    0x16, 0x1A, 0x17, 0x19, 0x00, 0x26, 0x24, 0x28, 0x25, 0x27, 0x2B, 0x33, 0x35, 0x31, 0x32, 0x34, // U [ I P Ret L J ' K ; \ , / N M .
    0x00, 0x00, 0x29,                                                                                 // Tab Space `
];

/// The scan code of the first virtual key whose (already lower-cased) character is `wanted_lower` — 0 when none of
/// the typing block produces it (`scanCodeOfKeyCode` on macOS). `translated[vk]` is the character `vk` produces in
/// the current layout, `None` when it produces none or several.
pub fn mac_scan_code(translated: &[Option<i32>], wanted_lower: i32) -> i32 {
    for (vk, &scan) in MAC_SCAN_OF_VIRTUAL_KEY.iter().enumerate() {
        if scan != 0 && translated.get(vk).copied().flatten() == Some(wanted_lower) {
            return scan as i32;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_a_window_reachable() {
        let base = FitWindow {
            on_desktop: true,
            visible: true,
            resizable: true,
            bounds: Rect::new(100, -150, 600, 1000),
            frame: Frame { left: 8, top: 32, right: 8, bottom: 8 },
            area: Rect::new(0, 0, 1280, 700),
            min_size: (320, 200),
            ..Default::default()
        };
        // the content is clamped to the screen and the title bar comes back
        let fitted = fit_window_on_screen(base).unwrap();
        assert!(fitted.y >= 0 && fitted.h <= 700 - 40);
        // inside: nothing is touched
        let inside = FitWindow { bounds: Rect::new(100, 100, 600, 400), ..base };
        assert_eq!(fit_window_on_screen(inside), None);
        // docked / hidden / minimised: left alone
        for w in [
            FitWindow { docked: true, ..base },
            FitWindow { visible: false, ..base },
            FitWindow { minimised: true, ..base },
        ] {
            assert_eq!(fit_window_on_screen(w), None);
        }
    }

    #[test]
    fn frames_and_editor_policies() {
        let own = Frame { left: 1, top: 2, right: 3, bottom: 4 };
        let other = Frame { left: 5, top: 6, right: 7, bottom: 8 };
        assert_eq!(window_frame(Some(own), Some(other)), own);
        assert_eq!(window_frame(None, Some(other)), other);
        assert_eq!(window_frame(None, None), TYPICAL_FRAME);

        assert!(editors_in_main_now(true, None, true));
        assert!(!editors_in_main_now(true, Some("0"), true));
        assert!(editors_in_main_now(true, Some("1"), false));
        assert!(!editors_in_main_now(false, Some("1"), true)); // no holes elsewhere

        assert!(main_window_can_draw(false, false, false, false));
        assert!(!main_window_can_draw(true, false, false, false));
        assert!(!main_window_can_draw(false, true, false, false));
        assert!(!main_window_can_draw(false, false, true, false));
        assert!(!main_window_can_draw(false, false, false, true));

        assert!(keeps_own_place(false));
        assert!(!keeps_own_place(true));
    }

    #[test]
    fn stack_order_is_children_then_windows_above() {
        let items = [
            StackItem { id: 1, attached_child: true, above_main: true, showing: true, always_on_top: false, depth: Some(5) },
            StackItem { id: 2, attached_child: true, above_main: true, showing: true, always_on_top: false, depth: Some(2) },
            StackItem { id: 3, attached_child: false, above_main: true, showing: true, always_on_top: false, depth: Some(9) },
            StackItem { id: 4, attached_child: false, above_main: true, showing: true, always_on_top: false, depth: Some(1) },
            StackItem { id: 5, attached_child: false, above_main: false, showing: true, always_on_top: false, depth: Some(0) },
            StackItem { id: 6, attached_child: false, above_main: true, showing: false, always_on_top: false, depth: Some(0) },
            StackItem { id: 7, attached_child: false, above_main: true, showing: true, always_on_top: true, depth: Some(0) },
        ];
        // children by depth (2 then 5), then the above windows from the deepest up (9 then 1)
        assert_eq!(stacking_order(&items), vec![2, 1, 3, 4]);
    }

    #[test]
    fn list_matches_counts_from_the_main_window() {
        let list = [10u64, 2, 3, 4];
        let at = |id: u64| list.iter().position(|&x| x == id).map(|i| i as i32).unwrap_or(-1);
        assert!(list_matches(10, &[2, 3, 4], at));
        assert!(!list_matches(10, &[3, 2], at));
        assert!(!list_matches(10, &[1], at));
        assert!(gives_activation_back_on_hide(false, true));
        assert!(!gives_activation_back_on_hide(true, true));
        assert!(!gives_activation_back_on_hide(false, false));
        assert!(gives_activation_back_on_delete(true, true, true));
        assert!(!gives_activation_back_on_delete(false, true, true));
        assert!(applies_ownership(false) && !applies_ownership(true));
        assert!(escape_closes(true, true, true));
        assert!(!escape_closes(false, true, true));
        assert!(!escape_closes(true, false, true));
    }

    /// `juceKeyCodeOf` / `punctuationKeyCode` of `WindowOwner.cpp` (Win32 VK values; JUCE bases from
    /// `lynx_platform::keys`, which mirrors `core/KeyMap.h`).
    #[test]
    fn vk_to_juce_key_codes() {
        use lynx_platform::keys::key as k;
        assert_eq!(juce_key_code_of(b'A' as i32), b'A' as i32);
        assert_eq!(juce_key_code_of(b'9' as i32), b'9' as i32);
        assert_eq!(juce_key_code_of(0x70), k::F1); // VK_F1
        assert_eq!(juce_key_code_of(0x70 + 11), k::F12);
        assert_eq!(juce_key_code_of(0x60), k::NUMPAD0); // VK_NUMPAD0
        assert_eq!(juce_key_code_of(0x69), k::NUMPAD0 + 9);
        assert_eq!(juce_key_code_of(0x20), k::SPACE); // VK_SPACE
        assert_eq!(juce_key_code_of(0x0D), k::ENTER); // VK_RETURN
        assert_eq!(juce_key_code_of(0x09), k::TAB);
        assert_eq!(juce_key_code_of(0x2E), k::DEL);
        assert_eq!(juce_key_code_of(0x08), k::BACKSPACE);
        assert_eq!(juce_key_code_of(0x2D), k::INSERT);
        assert_eq!(juce_key_code_of(0x26), k::UP);
        assert_eq!(juce_key_code_of(0x21), k::PAGE_UP); // VK_PRIOR
        assert_eq!(juce_key_code_of(0x6B), k::NUMPAD_PLUS); // VK_ADD
        assert_eq!(juce_key_code_of(0x6D), k::NUMPAD_MINUS); // VK_SUBTRACT
        assert_eq!(juce_key_code_of(0x1B), 0); // Esc: not mapped (handled as VK_ESCAPE itself)
        assert_eq!(juce_key_code_of(0x10), 0); // Shift: not mapped
        assert_eq!(juce_key_code_of(0x70 - 1), 0);
        assert_eq!(juce_key_code_of(0x70 + 12), 0);

        assert!(is_punctuation_vk(0xBA)); // VK_OEM_1
        assert!(is_punctuation_vk(0xC0)); // VK_OEM_3
        assert!(is_punctuation_vk(0xDB)); // VK_OEM_4
        assert!(is_punctuation_vk(0xDF)); // VK_OEM_8
        assert!(!is_punctuation_vk(0xC1));
        assert!(is_punctuation_vk(0xBB)); // inside the contiguous OEM_1..OEM_3 block, as ranged in the C++
    }

    #[test]
    fn host_key_taking_rules() {
        // plain keys: a letter/digit with no Ctrl/Alt (Shift is fine, it is in the key code)
        assert!(plain_character(b'Q' as i32, false, false));
        assert!(plain_character(b'5' as i32, false, false));
        assert!(!plain_character(b'Q' as i32, true, false));
        assert!(!plain_character(b'Q' as i32, false, true));
        assert!(!plain_character(0x20, false, false)); // Space is a shortcut, not a plain character

        // hostTakesPlainKey
        assert!(host_takes_plain_key(true, true, b'Q' as i32, false, false, true, true));
        assert!(!host_takes_plain_key(false, true, b'Q' as i32, false, false, true, true));
        assert!(!host_takes_plain_key(true, false, b'Q' as i32, false, false, true, true));
        assert!(!host_takes_plain_key(true, true, 0, false, false, true, true));
        assert!(!host_takes_plain_key(true, true, b'Q' as i32, true, false, true, true));
        assert!(!host_takes_plain_key(true, true, b'Q' as i32, false, true, true, true));
        assert!(!host_takes_plain_key(true, true, b'Q' as i32, false, false, false, true));
        assert!(!host_takes_plain_key(true, true, b'Q' as i32, false, false, true, false));

        // hostTakesShortcut: Space / F-keys / arrows go to the host, plain letters and Esc never do
        assert!(host_takes_shortcut(0x20, false, false, true, true)); // VK_SPACE
        assert!(host_takes_shortcut(0x70, false, false, true, true)); // VK_F1
        assert!(host_takes_shortcut(0x26, false, false, true, true)); // VK_UP
        assert!(!host_takes_shortcut(b'A' as i32, false, false, true, true));
        assert!(!host_takes_shortcut(0x1B, false, false, true, true)); // VK_ESCAPE
        assert!(!host_takes_shortcut(0x10, false, false, true, true)); // unmapped
        assert!(!host_takes_shortcut(0x20, false, false, false, true));
        assert!(!host_takes_shortcut(0x20, false, false, true, false));
        // Ctrl+A is no plain character any more: a shortcut the host may take
        assert!(host_takes_shortcut(b'A' as i32, true, false, true, true));
    }

    #[test]
    fn secondary_and_editor_key_routing() {
        // own keys: nothing runs
        assert_eq!(
            secondary_key_route(true, true, true, true, true, true, true, false, false, true, true, true),
            SecondaryKey::Pass
        );
        // Esc: closes only when the switch is on and it is a visible document window
        assert_eq!(
            secondary_key_route(false, true, true, true, true, false, false, false, false, false, true, true),
            SecondaryKey::CloseOnEscape
        );
        assert_eq!(
            secondary_key_route(false, true, false, true, true, false, false, false, false, false, true, true),
            SecondaryKey::Pass
        );
        // a plain key a plugin window got back: the left-over handler, only without Ctrl/Alt
        assert_eq!(
            secondary_key_route(false, false, true, true, true, true, true, false, false, true, true, true),
            SecondaryKey::Consumed
        );
        // with Ctrl the left-over handler is skipped, but the window handler still gets the key (fall-through)
        assert_eq!(
            secondary_key_route(false, false, true, true, true, true, true, true, false, true, true, true),
            SecondaryKey::Consumed
        );
        // no left-over take: the window handler decides; none installed: pass
        assert_eq!(
            secondary_key_route(false, false, true, true, true, true, true, false, false, false, true, true),
            SecondaryKey::Consumed
        );
        assert_eq!(
            secondary_key_route(false, false, true, true, true, false, false, false, false, false, true, false),
            SecondaryKey::Pass
        );
        assert_eq!(
            secondary_key_route(false, false, true, true, true, false, false, false, false, false, false, true),
            SecondaryKey::Pass
        );

        assert!(plugin_left_key_takes(false, false, false, true));
        assert!(!plugin_left_key_takes(true, false, false, true));
        assert!(!plugin_left_key_takes(false, true, false, true));
        assert!(!plugin_left_key_takes(false, false, true, true));
        assert!(!plugin_left_key_takes(false, false, false, false));

        assert_eq!(editor_key_route(true), EditorKey::PassThrough); // Tab moves focus
        assert_eq!(editor_key_route(false), EditorKey::ForwardAndConsume);
    }

    #[test]
    fn linked_focus_reports_once_per_window() {
        let mut f = LinkedFocus::new();
        // no handler: nothing reported, and the last window is not set (a later handler sees it as new)
        assert_eq!(f.focused(1, Some(7), 3, false), None);
        assert_eq!(f.focused(1, Some(7), 3, true), Some((3, 7)));
        // a click inside the same window: not a new focus
        assert_eq!(f.focused(1, Some(7), 3, true), None);
        // another linked window: reported (its own channel/insert)
        assert_eq!(f.focused(2, Some(9), 4, true), Some((4, 9)));
        // back to the first window after the second: new focus again
        assert_eq!(f.focused(1, Some(7), 3, true), Some((3, 7)));
        // a non-linked window forgets the last one: coming back is new
        assert_eq!(f.focused(9, None, 0, true), None);
        assert_eq!(f.focused(1, Some(7), 3, true), Some((3, 7)));
        // ...but with no insert marked and no handler, the forget still happens (checked first)
        assert_eq!(f.focused(9, None, 0, false), None);
        assert_eq!(f.focused(1, Some(7), 3, true), Some((3, 7)));
    }

    #[test]
    fn press_raised_editors_stay_in_front_of_the_press() {
        let alive = |id: u64| id != 99;
        let mut list = PressRaisedList::new();
        // switch off / no press going on: nothing noted
        list.note(1, Some(100), false, alive);
        list.note(1, None, true, alive);
        assert!(list.is_empty());
        list.note(1, Some(100), true, alive);
        list.note(2, Some(100), true, alive);
        assert_eq!(list.len(), 2);
        // noting the same window again replaces it (still one entry for it, at the back)
        list.note(1, Some(100), true, alive);
        assert_eq!(list.len(), 2);
        // a newer press forgets the older press's windows
        list.note(3, Some(200), true, alive);
        assert_eq!(list.len(), 1);
        // a dead window is pruned when the next one is noted
        list.note(99, Some(200), true, |_| true);
        list.note(4, Some(200), true, alive);
        assert_eq!(list.len(), 2);

        // keep in front: only this press's visible, in-main or attached windows are raised; the list is consumed
        let mut list = PressRaisedList::new();
        for id in [1u64, 2, 3, 4] {
            list.note(id, Some(50), true, alive);
        }
        let raised = list.take_raised(
            50,
            |id| id != 3, // 3 hidden
            |id| match id {
                1 => PressPlace::InMain,
                2 => PressPlace::Attached,
                _ => PressPlace::OwnWindow,
            },
        );
        assert_eq!(raised, vec![1, 2]);
        assert!(list.is_empty());
        // a different press time raises nothing (and still consumes)
        list.note(1, Some(50), true, alive);
        assert!(list.take_raised(60, |_| true, |_| PressPlace::Attached).is_empty());
        assert!(list.is_empty());
    }

    #[test]
    fn floating_panel_and_dock_clamps() {
        assert!(fix191_on(None));
        assert!(fix191_on(Some("")));
        assert!(fix191_on(Some("1")));
        assert!(!fix191_on(Some("0")));
        assert!(!fix191_on(Some(" 0 ")));

        assert!(is_floating_panel(true, false, true));
        assert!(!is_floating_panel(false, false, true));
        assert!(!is_floating_panel(true, true, true)); // the main window itself
        assert!(!is_floating_panel(true, false, false));

        // recent press (dragging, or under a second ago): the window under the mouse; else the focused one
        assert!(opened_from_floating_panel(true, true, 5.0, true, false));
        assert!(!opened_from_floating_panel(true, true, 5.0, false, true));
        assert!(opened_from_floating_panel(true, false, 0.5, true, false));
        assert!(opened_from_floating_panel(true, false, 2.0, false, true));
        assert!(!opened_from_floating_panel(true, false, 1.0, true, false)); // exactly 1 s: not recent
        assert!(!opened_from_floating_panel(false, true, 0.0, true, true));

        // DockPlaceKeeper: at least 80 px of width and 24 px of height stay in the workspace
        assert_eq!(dock_place_clamp(10, 10, 200, 100, 800, 600), (10, 10));
        assert_eq!(dock_place_clamp(-500, -5, 200, 100, 800, 600), (-120, 0));
        assert_eq!(dock_place_clamp(790, 590, 200, 100, 800, 600), (720, 576));
        assert_eq!(dock_place_clamp(10, 10, 200, 100, 50, 10), (0, 0)); // tiny area: the max(0, ..) bounds win

        // dockOrKeepAbove: the top-left inside the bounds
        assert_eq!(dock_open_clamp(10, 10, 200, 100, 800, 600), (10, 10));
        assert_eq!(dock_open_clamp(-5, 999, 200, 100, 800, 600), (0, 500));
        assert_eq!(dock_open_clamp(10, 10, 900, 100, 800, 600).0, 0); // wider than the area: 0

        // moveDockedEditors skip test + the sibling below
        assert!(!editor_needs_move(true, true, true));
        assert!(!editor_needs_move(false, false, false));
        assert!(editor_needs_move(true, false, true));
        assert!(editor_needs_move(false, true, true));
        assert!(!editor_needs_move(false, true, false)); // wants in, cannot be drawn: stays a child window
        assert_eq!(sibling_below(&[10, 20, 30], 30), Some(20));
        assert_eq!(sibling_below(&[10, 20, 30], 10), None);
        assert_eq!(sibling_below(&[10, 20, 30], 99), None);
        assert_eq!(sibling_below(&[], 10), None);
    }

    #[test]
    fn logo_tiers_gpu_choice_and_cpu_counters() {
        assert_eq!(logo_size(0), 8);
        assert_eq!(logo_size(8), 8);
        assert_eq!(logo_size(100), 100);
        assert_eq!(logo_size(512), 512);
        assert_eq!(logo_size(9999), 512);
        assert_eq!(logo_source(1), LogoSource::Tiny); // clamped to 8 first
        assert_eq!(logo_source(20), LogoSource::Tiny);
        assert_eq!(logo_source(21), LogoSource::Small);
        assert_eq!(logo_source(32), LogoSource::Small);
        assert_eq!(logo_source(33), LogoSource::Full);
        assert_eq!(logo_source(512), LogoSource::Full);

        assert!(!gpu_rendering_from_saved("0"));
        assert!(!gpu_rendering_from_saved(" 0\n"));
        assert!(gpu_rendering_from_saved("1"));
        assert!(gpu_rendering_from_saved(""));
        assert!(gpu_rendering_from_saved("00")); // only exactly "0" is off
        assert_eq!(wanted_rendering_engine(1, true), None);
        assert_eq!(wanted_rendering_engine(0, false), None);
        assert_eq!(wanted_rendering_engine(2, true), Some(1));
        assert_eq!(wanted_rendering_engine(3, true), Some(2));
        assert_eq!(wanted_rendering_engine(3, false), Some(0));
        assert!(gpu_applies_to_window(true, false));
        assert!(!gpu_applies_to_window(true, true)); // plugin windows stay on GDI
        assert!(!gpu_applies_to_window(false, false));

        // 10_000_000 x 100 ns = 1 s
        assert_eq!(filetime_seconds(6_000_000, 4_000_000), 1.0);
        assert_eq!(filetime_seconds(0, 0), 0.0);
        assert_eq!(cycles_per_second(3_000_000_000, 1.0), 3.0e9);
        assert_eq!(cycles_per_second(100, 0.0), 0.0);
        assert_eq!(cycles_per_second(100, -1.0), 0.0);
    }

    #[test]
    fn thread_priority_matching() {
        // the message thread itself
        assert!(thread_wanted("anything", None, &[], true, true));
        assert!(!thread_wanted("anything", None, &[], true, false));
        assert!(!thread_wanted("anything", None, &[], false, true));
        // description contains a part (case-sensitive)
        assert!(thread_wanted("AudioThread-main", None, &["Audio"], false, false));
        assert!(!thread_wanted("AudioThread-main", None, &["audio"], false, false));
        assert!(!thread_wanted("AudioThread-main", None, &["Midi"], false, false));
        // module:<name>: the module's file name contains it, case-insensitively
        assert!(thread_wanted("drv", Some("C:\\Windows\\System32\\NVDisplay.Driver.dll"), &["module:nvdisplay"], false, false));
        assert!(!thread_wanted("drv", Some("other.dll"), &["module:nvdisplay"], false, false));
        assert!(!thread_wanted("drv", None, &["module:nvdisplay"], false, false));
        // the name test sees the parts as given, module: prefix included (as in the C++)
        assert!(thread_wanted("module:foo thread", None, &["module:foo"], false, false));
        // any part may match
        assert!(thread_wanted("MidiThread", None, &["Audio", "Midi"], false, false));
    }

    fn node(id: u64, x: i32, y: i32) -> DialogNode {
        DialogNode { id, visible: true, enabled: true, x, y, ..Default::default() }
    }

    fn editor(id: u64, x: i32, y: i32) -> DialogNode {
        DialogNode { is_editor: true, wants_focus: true, ..node(id, x, y) }
    }

    #[test]
    fn first_text_field_is_topmost_then_leftmost() {
        // depth-first: a field deep in the first panel beats a later sibling panel's higher field only by position
        let dialog = DialogNode {
            children: vec![
                DialogNode { children: vec![editor(2, 50, 30), editor(3, 10, 30)], ..node(1, 0, 0) },
                editor(4, 0, 5),
            ],
            ..node(0, 0, 0)
        };
        assert_eq!(first_text_field(&dialog), Some(4)); // topmost overall
        let dialog2 = DialogNode {
            children: vec![
                DialogNode { children: vec![editor(2, 50, 30), editor(3, 10, 30)], ..node(1, 0, 0) },
                editor(4, 0, 40),
            ],
            ..node(0, 0, 0)
        };
        assert_eq!(first_text_field(&dialog2), Some(3)); // same row: leftmost

        // invisible / disabled / read-only / focus-shy fields are skipped (with their subtrees when hidden/disabled)
        let mut hidden = editor(5, 0, 0);
        hidden.visible = false;
        hidden.children = vec![editor(6, 0, 0)];
        let mut disabled = editor(7, 0, 0);
        disabled.enabled = false;
        let mut readonly = editor(8, 0, 0);
        readonly.read_only = true;
        readonly.children = vec![editor(9, 5, 5)]; // a non-qualifying editor's children are still searched
        let shy = DialogNode { is_editor: true, ..node(10, 0, 0) }; // wants_focus false
        let dialog3 = DialogNode {
            children: vec![hidden, disabled, readonly, shy, editor(11, 1, 1)],
            ..node(0, 0, 0)
        };
        assert_eq!(first_text_field(&dialog3), Some(11)); // (1,1) above the nested (5,5)
        let dialog4 = DialogNode { children: vec![dialog3.children[2].clone()], ..node(0, 0, 0) };
        assert_eq!(first_text_field(&dialog4), Some(9));

        // a qualifying editor's children are not searched (the editor itself is the candidate)
        let mut ed = editor(20, 3, 3);
        ed.children = vec![editor(21, 0, 0)];
        let dialog5 = DialogNode { children: vec![ed], ..node(0, 0, 0) };
        assert_eq!(first_text_field(&dialog5), Some(20));

        assert_eq!(first_text_field(&DialogNode::default()), None);
    }

    #[test]
    fn scan_code_guards_and_tables() {
        assert!(scan_code_in_range('A' as i32, SCAN_CODE_MAX_BMP));
        assert!(!scan_code_in_range(' ' as i32, SCAN_CODE_MAX_BMP)); // Space: not a character key here
        assert!(!scan_code_in_range(0xFFFF + 1, SCAN_CODE_MAX_BMP));
        assert!(scan_code_in_range(0x10FFFF, SCAN_CODE_MAX_UNICODE));
        assert!(!scan_code_in_range(0x110000, SCAN_CODE_MAX_UNICODE));
        assert!(!scan_code_in_range(-1, SCAN_CODE_MAX_UNICODE));

        assert_eq!(linux_keysym('a' as i32), 'a' as u32);
        assert_eq!(linux_keysym(0xFF), 0xFF);
        assert_eq!(linux_keysym(0x100), 0x0100_0100);
        assert_eq!(linux_keysym(0x3B1), 0x0100_0000 + 0x3B1); // alpha: 0x01000000 + code point

        assert_eq!(x11_keycode_range(8, 255), (9, 135));
        assert_eq!(x11_keycode_range(20, 100), (20, 100));
        assert_eq!(x11_keycode_range(200, 255), (200, 135)); // empty window, as the C++ bounds give

        // macOS: kVK_ANSI_A=0, S=1, D=2, F=3, H=4, G=5, Z=6, X=7, C=8, V=9, 0=0x1D... table entries
        assert_eq!(MAC_SCAN_OF_VIRTUAL_KEY.len(), 51);
        assert_eq!(MAC_SCAN_OF_VIRTUAL_KEY[0x00], 0x1E); // A
        assert_eq!(MAC_SCAN_OF_VIRTUAL_KEY[0x06], 0x2C); // Z
        assert_eq!(MAC_SCAN_OF_VIRTUAL_KEY[0x0A], 0x00); // '-' is not in the block? (index 10 is '-' key: scan 0... see C++)
        let mut translated: Vec<Option<i32>> = vec![None; 51];
        translated[0x00] = Some('a' as i32);
        translated[0x06] = Some('z' as i32);
        assert_eq!(mac_scan_code(&translated, 'a' as i32), 0x1E);
        assert_eq!(mac_scan_code(&translated, 'z' as i32), 0x2C);
        assert_eq!(mac_scan_code(&translated, 'q' as i32), 0);
        // first key in virtual-key order wins; a key with scan 0 never matches
        translated[0x01] = Some('a' as i32);
        assert_eq!(mac_scan_code(&translated, 'a' as i32), 0x1E);
        translated[0x00] = None;
        translated[0x0A] = Some('a' as i32); // scan 0: skipped
        assert_eq!(mac_scan_code(&translated, 'a' as i32), 0x1F); // S
        assert_eq!(mac_scan_code(&&translated[..3], 'a' as i32), 0x1F);
        assert_eq!(mac_scan_code(&[], 'a' as i32), 0);
    }
}
