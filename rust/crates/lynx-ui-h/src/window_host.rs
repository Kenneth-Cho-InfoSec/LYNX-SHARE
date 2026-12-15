//! The channel settings windows' lifecycle: their identity, title, docking, header and scaling state,
//! behind a host trait. Port of `SettingsWindow`, `ScaledContent`, `PageAspectConstrainer`,
//! `HeaderToggle`'s state and `alignAllChannelEditors` from `src/ui/ChannelSettings.cpp`, with the
//! scaling laws of `src/core/EditorScale.h`.

use lynx_platform::window_places::{Rect, WindowPlaces};

use crate::windows::{editor_title, track_name_for_title, ChannelWindows, WindowKind};

// ---- core/EditorScale.h --------------------------------------------------------------------------------------

/// LYNX's size (FL × 1.25), FL's "Host"; a channel's `editorScale` 0 means this.
pub const DEFAULT_PERCENT: i32 = 125;
pub const MIN_PERCENT: i32 = 40;
pub const MAX_PERCENT: i32 = 400;
/// FL's items.
pub const MENU_PERCENTS: [i32; 9] = [100, 125, 150, 175, 200, 250, 300, 350, 400];

/// The stored value (0 = Host) as a percentage of FL's size.
pub fn percent_of(stored: i32) -> i32 {
    if stored <= 0 { DEFAULT_PERCENT } else { stored.clamp(MIN_PERCENT, MAX_PERCENT) }
}

/// What to store for a chosen percentage (Host is the menu's 0, stored as it is).
pub fn stored_for(percent: i32) -> i32 {
    percent.clamp(MIN_PERCENT, MAX_PERCENT)
}

/// The factor the content is drawn at, against its default size.
pub fn factor_of(stored: i32) -> f64 {
    percent_of(stored) as f64 / DEFAULT_PERCENT as f64
}

/// The percentage a window dragged to `width` shows, for content whose default width is `default_width`.
pub fn percent_for_width(width: i32, default_width: i32) -> i32 {
    if default_width <= 0 {
        return DEFAULT_PERCENT;
    }
    let p = ((width as f64 * DEFAULT_PERCENT as f64 / default_width as f64).round()) as i32;
    p.clamp(MIN_PERCENT, MAX_PERCENT)
}

/// The window content's size for a page and a stored scale.
pub fn content_size(page: (i32, i32), stored: i32) -> (i32, i32) {
    let f = factor_of(stored);
    (((page.0.max(1) as f64) * f).round() as i32, ((page.1.max(1) as f64) * f).round() as i32)
}

/// `ScaledContent::resized`: the drawing factor for a content area, and the scale it implies.
pub fn scale_for_content(area: (i32, i32), page: (i32, i32), stored: i32) -> (f64, i32) {
    let factor = ((area.0 as f64 / page.0.max(1) as f64).min(area.1 as f64 / page.1.max(1) as f64)).clamp(0.05, f64::MAX);
    let percent = percent_for_width(area.0, page.0.max(1));
    let stored = if (percent - percent_of(stored)).abs() > 1 { stored_for(percent) } else { stored };
    (factor, stored)
}

/// Which edge of a window a resize drag holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
}

impl Edges {
    pub fn any(&self) -> bool {
        self.top || self.left || self.bottom || self.right
    }
}

/// `PageAspectConstrainer::checkBounds`: a window sized by its edge keeps the page's proportions, between the
/// minimum and maximum scale, and stays on screen.
pub fn aspect_bounds(page: (i32, i32), bounds: Rect, border: (i32, i32), limits: Rect, edges: Edges) -> Rect {
    if page.0 <= 0 || page.1 <= 0 || !edges.any() {
        return bounds.constrained_within(limits);
    }
    let w = (bounds.w - border.0) as f64;
    let h = (bounds.h - border.1) as f64;
    let sideways = edges.left || edges.right;
    let up_down = edges.top || edges.bottom;
    let mut factor = if sideways && !up_down {
        w / page.0 as f64
    } else if up_down && !sideways {
        h / page.1 as f64
    } else {
        (w / page.0 as f64).max(h / page.1 as f64)
    };
    factor = factor.clamp(MIN_PERCENT as f64 / DEFAULT_PERCENT as f64, MAX_PERCENT as f64 / DEFAULT_PERCENT as f64);
    let new_w = (page.0 as f64 * factor).round() as i32 + border.0;
    let new_h = (page.1 as f64 * factor).round() as i32 + border.1;
    let mut out = bounds;
    if edges.left {
        out.x = bounds.x + bounds.w - new_w; // (setLeft: the right edge stays, the width shrinks)
        out.w = new_w;
    } else {
        out.w = new_w;
    }
    if edges.top {
        out.y = bounds.y + bounds.h - new_h; // (setTop: the bottom edge stays)
        out.h = new_h;
    } else {
        out.h = new_h;
    }
    out.constrained_within(limits)
}

// ---- the window state ----------------------------------------------------------------------------------------

/// One channel window's state that outlives a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowState {
    pub channel: i32,
    pub kind: WindowKind,
    /// The channel's runtime identity, so a window follows it when rows move.
    pub instance_id: u64,
    pub docked: bool,
    pub header_collapsed: bool,
    pub stored_scale: i32,
    pub position: Option<(i32, i32)>,
    /// When the window last came to the front (ms), for the preset arrows' guard.
    pub front_at_ms: Option<u64>,
}

impl WindowState {
    pub fn new(channel: i32, kind: WindowKind, instance_id: u64, stored_scale: i32) -> Self {
        Self { channel, kind, instance_id, docked: false, header_collapsed: false, stored_scale, position: None, front_at_ms: None }
    }

    pub fn is_modulation(&self) -> bool {
        self.kind == WindowKind::Modulation
    }

    pub fn title(&self, channel_name: &str, track_name: &str) -> String {
        editor_title(channel_name, track_name, self.is_modulation())
    }

    /// The header's hidden-state key in the window places.
    pub fn header_memory(&self, uid: u64) -> String {
        WindowPlaces::header_key("channel", &WindowPlaces::channel_key(uid, self.channel))
    }

    pub fn set_header_collapsed(&mut self, collapsed: bool) {
        self.header_collapsed = collapsed;
    }

    pub fn set_scale(&mut self, stored: i32) {
        self.stored_scale = if stored <= 0 { 0 } else { stored_for(stored) };
    }

    pub fn content_size(&self, page: (i32, i32)) -> (i32, i32) {
        content_size(page, self.stored_scale)
    }

    /// ◀ ▶ step only when the window was already in front (a click that brings it there loads nothing).
    pub fn arrows_armed(&self, now_ms: u64) -> bool {
        match self.front_at_ms {
            Some(at) => now_ms.saturating_sub(at) > 300,
            None => true,
        }
    }

    pub fn brought_to_front(&mut self, now_ms: u64) {
        self.front_at_ms = Some(now_ms);
    }
}

// ---- the host ------------------------------------------------------------------------------------------------

/// The window calls the host makes (JUCE's `DocumentWindow` and friends).
pub trait WindowHost {
    fn set_title(&mut self, title: &str);
    fn set_visible(&mut self, visible: bool);
    fn centre_with_size(&mut self, size: (i32, i32));
    fn set_position(&mut self, at: (i32, i32));
    fn position(&self) -> (i32, i32);
    fn dock_or_keep_above(&mut self) -> bool;
    fn set_header_collapsed(&mut self, collapsed: bool);
    fn set_preset_title_look(&mut self, on: bool);
    fn close(&mut self);
    fn is_active(&self) -> bool;
    /// The docked chrome: LYNX's own title bar (26 px, close button alone, presets in it).
    fn set_docked_chrome(&mut self, _docked: bool) {}
}

/// What docking a window means for its chrome (the C++ `SettingsWindow` constructor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockChrome {
    pub title_height: i32,
    pub close_only: bool,
    pub presets_in_title: bool,
    /// The wrapper menu's "Detached" item is ticked exactly when not docked.
    pub detached_checked: bool,
}

pub fn dock_chrome(docked: bool) -> DockChrome {
    DockChrome {
        title_height: if docked { DOCKED_TITLE_HEIGHT } else { 0 },
        close_only: docked,
        presets_in_title: docked,
        detached_checked: !docked,
    }
}

/// A dock toggle: the chrome follows, and a docked window applies its remembered header state and
/// moves the preset bar into the title; undocking gives the title look back.
pub fn set_docked(state: &mut WindowState, host: &mut impl WindowHost, docked: bool) {
    state.docked = docked;
    host.set_docked_chrome(docked);
    if docked {
        host.set_header_collapsed(state.header_collapsed);
        host.set_preset_title_look(true);
    } else {
        host.set_preset_title_look(false);
    }
}

/// Choosing a scaling: store it and resize the (host-owned) window to the page's new content size.
pub fn apply_scaling(state: &mut WindowState, host: &mut impl WindowHost, page: (i32, i32), percent: i32) -> (i32, i32) {
    state.set_scale(percent);
    let size = state.content_size(page);
    host.centre_with_size(size);
    size
}

impl WindowState {
    /// A resize drag ended: the width's percentage becomes the stored scale (a pixel of rounding
    /// is not a new size, as in [`scale_for_content`]). Returns the stored scale.
    pub fn on_resize_end(&mut self, width: i32, default_width: i32) -> i32 {
        let percent = percent_for_width(width, default_width);
        if (percent - percent_of(self.stored_scale)).abs() > 1 {
            self.stored_scale = stored_for(percent);
        }
        self.stored_scale
    }
}

/// Opens (or focuses) a channel window. Returns false when it was already open (it was brought to front).
pub fn open_window(
    windows: &mut ChannelWindows,
    states: &mut Vec<WindowState>,
    host: &mut impl WindowHost,
    channel: i32,
    kind: WindowKind,
    instance_id: u64,
    stored_scale: i32,
    channel_name: &str,
    insert_name: &str,
) -> bool {
    let (entry, was_open) = windows.open_window(channel, kind);
    if was_open {
        return false;
    }
    let mut state = WindowState::new(entry.channel, entry.kind, instance_id, stored_scale);
    let track = track_name_for_title(0, insert_name);
    host.set_title(&state.title(channel_name, &track));
    host.centre_with_size(state.content_size((1, 1)));
    if let Some(at) = state.position {
        host.set_position(at);
    }
    host.set_visible(true);
    state.docked = host.dock_or_keep_above();
    if state.docked {
        host.set_header_collapsed(state.header_collapsed);
        host.set_preset_title_look(true);
    }
    states.push(state);
    true
}

/// Closes a channel's settings window (not its modulation window).
pub fn close_window(windows: &mut ChannelWindows, states: &mut Vec<WindowState>, host: &mut impl WindowHost, channel: i32) {
    if windows.is_open(channel) {
        host.close();
    }
    windows.close_channel(channel);
    states.retain(|s| !(s.channel == channel && s.kind == WindowKind::Channel));
}

/// The outcome of "Align all channel editors".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignOutcome {
    /// The channel editor that gave the place.
    pub reference: i32,
    pub at: (i32, i32),
    /// The channel editors that moved.
    pub moved: Vec<i32>,
}

/// FL's AlignAllChannelEditorsAction: the focused channel editor (else the selected channel's, else the first
/// open one) gives the place; every channel editor goes there.
pub fn align_all_editors(windows: &ChannelWindows, states: &mut [WindowState], selected: i32, active: Option<i32>, host: &mut impl WindowHost) -> Option<AlignOutcome> {
    let reference = windows.align_reference(active, selected)?;
    let at = states.iter().find(|s| s.channel == reference && s.kind == WindowKind::Channel).and_then(|s| s.position).unwrap_or_else(|| host.position());
    let mut moved = Vec::new();
    for state in states.iter_mut().filter(|s| s.kind == WindowKind::Channel) {
        state.position = Some(at);
        if state.channel != reference {
            moved.push(state.channel);
        }
    }
    host.set_position(at);
    Some(AlignOutcome { reference, at, moved })
}

/// The preset bar's title-bar guard: a press is armed unless the window just came to the front.
pub fn preset_press_armed(front_at_ms: Option<u64>, now_ms: u64) -> bool {
    match front_at_ms {
        Some(at) => now_ms.saturating_sub(at) > 300,
        None => true,
    }
}

/// The scaling menu's items: "Host" then FL's percentages, the stored one ticked.
pub fn scaling_menu(stored: i32) -> Vec<(String, bool)> {
    let shown = percent_of(stored);
    let mut out = vec![("Host".to_owned(), stored <= 0)];
    for p in MENU_PERCENTS {
        out.push((format!("{p}%"), stored > 0 && shown == p));
    }
    out
}

/// The shot route's window size: the docked title bar is 26 px over the content.
pub const DOCKED_TITLE_HEIGHT: i32 = 26;

/// The preset bar's width in a title bar.
pub const TITLE_PRESETS_WIDTH: i32 = 190;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        title: String,
        visible: bool,
        size: (i32, i32),
        position: (i32, i32),
        docked: bool,
        header: Option<bool>,
        preset_title: Option<bool>,
        closed: bool,
        active: bool,
    }

    impl WindowHost for Recorder {
        fn set_title(&mut self, title: &str) {
            self.title = title.to_owned();
        }
        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
        }
        fn centre_with_size(&mut self, size: (i32, i32)) {
            self.size = size;
        }
        fn set_position(&mut self, at: (i32, i32)) {
            self.position = at;
        }
        fn position(&self) -> (i32, i32) {
            self.position
        }
        fn dock_or_keep_above(&mut self) -> bool {
            self.docked
        }
        fn set_header_collapsed(&mut self, collapsed: bool) {
            self.header = Some(collapsed);
        }
        fn set_preset_title_look(&mut self, on: bool) {
            self.preset_title = Some(on);
        }
        fn close(&mut self) {
            self.closed = true;
        }
        fn is_active(&self) -> bool {
            self.active
        }
    }

    #[test]
    fn scale_laws() {
        // U190heTests.inc: FL's PluginScalingMenu, 100 % … 400 %; LYNX opens at FL's size × 1.25
        assert_eq!(MENU_PERCENTS[0], 100);
        assert_eq!(*MENU_PERCENTS.last().unwrap(), 400);
        assert_eq!(percent_of(0), 125); // FL's "Host"
        assert_eq!(percent_of(200), 200);
        assert_eq!(percent_of(10), 40);
        assert_eq!(percent_of(5), MIN_PERCENT);
        assert_eq!(percent_of(999), 400);
        assert_eq!(percent_of(9000), MAX_PERCENT);
        assert_eq!(stored_for(125), 125);
        assert_eq!(stored_for(200), 200);
        assert_eq!(stored_for(1), 40);
        assert_eq!(stored_for(-3), MIN_PERCENT);
        assert_eq!(stored_for(100), 100);
        assert_eq!(factor_of(0), 1.0);
        assert_eq!(factor_of(250), 2.0);
        assert!((factor_of(100) - 0.8).abs() < 1e-9);
        assert_eq!(percent_for_width(800, 800), 125); // unchanged
        assert_eq!(percent_for_width(640, 800), 100); // FL's own size
        assert_eq!(percent_for_width(1600, 800), 250);
        assert_eq!(percent_for_width(10, 800), MIN_PERCENT);
        assert_eq!(percent_for_width(100000, 800), MAX_PERCENT);
        assert_eq!(percent_for_width(500, 0), DEFAULT_PERCENT); // no page yet
        assert_eq!(percent_for_width(250, 100), 313);
        assert_eq!(percent_for_width(10, 100), 40);
        assert_eq!(percent_for_width(1, 0), 125);
        assert_eq!(content_size((100, 50), 0), (100, 50));
        assert_eq!(content_size((100, 50), 250), (200, 100));
        let (factor, stored) = scale_for_content((200, 100), (100, 50), 0);
        assert_eq!(factor, 2.0);
        assert_eq!(stored, 250);
        // a pixel of rounding is not a new size
        let (_, stored) = scale_for_content((101, 51), (100, 50), 0);
        assert_eq!(stored, 0);
    }

    #[test]
    fn aspect_bounds_keep_the_page_proportions() {
        let page = (100, 50);
        let limits = Rect::new(0, 0, 2000, 2000);
        let bounds = Rect::new(0, 0, 250, 125);
        assert_eq!(aspect_bounds(page, bounds, (0, 0), limits, Edges { right: true, ..Edges::default() }), bounds);
        let wide = Rect::new(0, 0, 400, 125);
        let out = aspect_bounds(page, wide, (0, 0), limits, Edges { right: true, ..Edges::default() });
        assert_eq!(out.w, 320); // clamped to the 400 % maximum
        assert_eq!(out.h, 160); // height follows the width
        // a top-left drag keeps the opposite corner
        let out = aspect_bounds(page, Rect::new(50, 50, 250, 125), (0, 0), limits, Edges { top: true, left: true, ..Edges::default() });
        assert_eq!(out.x + out.w, 300);
        assert_eq!(out.y + out.h, 175);
        // the maximum scale clamps
        let out = aspect_bounds(page, Rect::new(0, 0, 3000, 3000), (0, 0), limits, Edges { right: true, ..Edges::default() });
        assert_eq!(out.w, 320); // 400 % of 100 at the default 125 % → factor 3.2
        // a move (no edge) only stays on screen
        let out = aspect_bounds(page, Rect::new(-50, 10, 250, 125), (0, 0), limits, Edges::default());
        assert_eq!(out.x, 0);
        // no edge means no aspect work at all
        assert!(!Edges::default().any());
        assert!(Edges { bottom: true, ..Edges::default() }.any());
    }

    #[test]
    fn aspect_bounds_from_the_left_and_top_keep_the_far_edge() {
        // JUCE's bounds.setLeft() / setTop(): the opposite edge stays, so the width / height becomes the
        // constrained one (PageAspectConstrainer::checkBounds).
        let page = (100, 50);
        let limits = Rect::new(0, 0, 2000, 2000);
        let out = aspect_bounds(page, Rect::new(100, 100, 400, 125), (0, 0), limits, Edges { left: true, ..Edges::default() });
        assert_eq!((out.x, out.w), (180, 320)); // 400 % maximum: right edge 500 kept
        assert_eq!(out.x + out.w, 500);
        let out = aspect_bounds(page, Rect::new(100, 100, 250, 300), (0, 0), limits, Edges { top: true, ..Edges::default() });
        assert_eq!((out.y, out.h), (240, 160)); // bottom edge 400 kept
        assert_eq!(out.y + out.h, 400);
        // the border is outside the page: a right drag of 250 x 125 with a 20 x 10 border is already exact
        let out = aspect_bounds(page, Rect::new(0, 0, 250, 125), (20, 10), limits, Edges { right: true, ..Edges::default() });
        assert_eq!((out.w, out.h), (250, 125));
        // both axes: the larger factor wins, then the maximum clamps
        let out = aspect_bounds(page, Rect::new(0, 0, 400, 125), (0, 0), limits, Edges { right: true, bottom: true, ..Edges::default() });
        assert_eq!((out.w, out.h), (320, 160));
    }

    #[test]
    fn window_identity_and_title() {
        let mut w = WindowState::new(3, WindowKind::Channel, 77, 0);
        assert_eq!(w.title("Kick", "Master"), "Kick (Master)");
        w.kind = WindowKind::Modulation;
        assert!(w.is_modulation());
        assert_eq!(w.title("Kick", "Master"), "Kick (Master) - Envelope / instrument");
        assert_eq!(w.header_memory(0), "channel|chi:3");
        assert_eq!(w.header_memory(9), "channel|ch:9");
    }

    #[test]
    fn front_guard_arrows() {
        let mut w = WindowState::new(0, WindowKind::Channel, 1, 0);
        assert!(w.arrows_armed(1000));
        w.brought_to_front(1000);
        assert!(!w.arrows_armed(1100));
        assert!(w.arrows_armed(1400));
        assert!(!preset_press_armed(Some(1000), 1100));
        assert!(preset_press_armed(None, 0));
    }

    #[test]
    fn open_focus_and_close() {
        let mut windows = ChannelWindows::default();
        let mut states = Vec::new();
        let mut host = Recorder::default();
        assert!(open_window(&mut windows, &mut states, &mut host, 2, WindowKind::Channel, 5, 0, "Kick", ""));
        assert_eq!(host.title, "Kick (Master)");
        assert!(host.visible);
        assert_eq!(states.len(), 1);
        assert!(!open_window(&mut windows, &mut states, &mut host, 2, WindowKind::Channel, 5, 0, "Kick", ""));
        close_window(&mut windows, &mut states, &mut host, 2);
        assert!(host.closed);
        assert!(states.is_empty());
        assert!(!windows.is_open(2));
    }

    #[test]
    fn open_docked_moves_the_presets_to_the_title() {
        let mut windows = ChannelWindows::default();
        let mut states = Vec::new();
        let mut host = Recorder { docked: true, ..Recorder::default() };
        open_window(&mut windows, &mut states, &mut host, 1, WindowKind::Channel, 1, 250, "Pad", "");
        assert!(states[0].docked);
        assert_eq!(host.header, Some(false));
        assert_eq!(host.preset_title, Some(true));
        assert_eq!(host.size, (2, 2)); // page (1,1) at 200 %
    }

    #[test]
    fn align_moves_every_channel_editor() {
        let mut windows = ChannelWindows::default();
        windows.open_window(5, WindowKind::Channel);
        windows.open_window(2, WindowKind::Channel);
        let mut states = vec![
            WindowState { position: Some((10, 20)), ..WindowState::new(5, WindowKind::Channel, 1, 0) },
            WindowState { position: Some((300, 400)), ..WindowState::new(2, WindowKind::Channel, 2, 0) },
            WindowState { position: Some((7, 8)), ..WindowState::new(9, WindowKind::Modulation, 3, 0) },
        ];
        let mut host = Recorder { position: (10, 20), ..Recorder::default() };
        let out = align_all_editors(&windows, &mut states, 2, Some(2), &mut host).unwrap();
        assert_eq!(out.reference, 2);
        assert_eq!(out.at, (300, 400));
        assert_eq!(out.moved, vec![5]);
        assert_eq!(states[0].position, Some((300, 400)));
        assert_eq!(states[2].position, Some((7, 8))); // the modulation window stays
        assert_eq!(host.position, (300, 400));
        assert!(align_all_editors(&ChannelWindows::default(), &mut states, 0, None, &mut host).is_none());
    }

    #[test]
    fn dock_chrome_and_scaling_lifecycle() {
        let docked = dock_chrome(true);
        assert_eq!((docked.title_height, docked.close_only, docked.presets_in_title, docked.detached_checked), (26, true, true, false));
        let free = dock_chrome(false);
        assert_eq!((free.title_height, free.close_only, free.presets_in_title, free.detached_checked), (0, false, false, true));

        let mut host = Recorder::default();
        let mut w = WindowState::new(1, WindowKind::Channel, 1, 0);
        w.set_header_collapsed(true);
        set_docked(&mut w, &mut host, true);
        assert!(w.docked);
        assert_eq!(host.header, Some(true)); // the remembered header state is applied
        assert_eq!(host.preset_title, Some(true));
        set_docked(&mut w, &mut host, false);
        assert_eq!(host.preset_title, Some(false));

        let size = apply_scaling(&mut w, &mut host, (100, 50), 250);
        assert_eq!(size, (200, 100));
        assert_eq!(host.size, (200, 100));
        assert_eq!(w.stored_scale, 250);
        apply_scaling(&mut w, &mut host, (100, 50), 0); // Host: stored 0, factor 1
        assert_eq!(w.stored_scale, 0);
        assert_eq!(w.on_resize_end(101, 100), 0); // rounding: no new size
        assert_eq!(w.on_resize_end(200, 100), 250);
    }

    #[test]
    fn scaling_menu_ticks_the_stored_size() {
        let menu = scaling_menu(0);
        assert_eq!(menu[0], ("Host".to_owned(), true));
        assert_eq!(menu[1], ("100%".to_owned(), false));
        let menu = scaling_menu(200);
        assert_eq!(menu[0], ("Host".to_owned(), false));
        assert!(menu.iter().any(|(t, on)| t == "200%" && *on));
        assert_eq!(menu.len(), 10);
        let mut w = WindowState::new(0, WindowKind::Channel, 1, 0);
        w.set_scale(250);
        assert_eq!(w.stored_scale, 250);
        w.set_scale(125);
        assert_eq!(w.stored_scale, 125);
    }
}
