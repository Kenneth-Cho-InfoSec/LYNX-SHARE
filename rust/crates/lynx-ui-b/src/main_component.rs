//! Port of the non-drawing decisions of `src/ui/MainComponent.cpp` this crate covers: which key context has focus,
//! the plain-key test, the play-mode switch, panel visibility and the Channel Rack fit. The window, its menus and
//! painting stay the host.

use lynx_core::song::project::PlayMode;
use lynx_core::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
    Browser,
    #[default]
    None,
}

/// The key map's contexts (the C++ `keys::Context`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Context {
    #[default]
    Global,
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
    Browser,
}

/// The context the focused panel gives the key map. A Piano Roll docked in the detail view takes the keys first.
pub fn focus_context(piano_roll_keys_here: bool, focused: Panel) -> Context {
    if piano_roll_keys_here {
        return Context::PianoRoll;
    }
    match focused {
        Panel::Playlist => Context::Playlist,
        Panel::ChannelRack => Context::ChannelRack,
        Panel::PianoRoll => Context::PianoRoll,
        Panel::Mixer => Context::Mixer,
        Panel::Browser => Context::Browser,
        Panel::None => Context::Global,
    }
}

pub const CTRL: u32 = 1;
pub const ALT: u32 = 2;
pub const SHIFT: u32 = 4;

/// A key with none of Ctrl, Alt or Shift.
pub fn is_plain_key(mods: u32) -> bool {
    mods & (CTRL | ALT | SHIFT) == 0
}

/// FL's Play / Pattern switch.
pub fn toggle_mode(song: &mut Song) {
    song.mode = if song.mode == PlayMode::Song { PlayMode::Pattern } else { PlayMode::Song };
}

/// The panels shown, in the workspace's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelSet {
    pub shown: Vec<Panel>,
}

impl PanelSet {
    pub fn is_shown(&self, panel: Panel) -> bool {
        self.shown.contains(&panel)
    }

    pub fn show(&mut self, panel: Panel) {
        if panel != Panel::None && !self.is_shown(panel) {
            self.shown.push(panel);
        }
    }

    pub fn hide(&mut self, panel: Panel) {
        self.shown.retain(|&p| p != panel);
    }

    pub fn toggle(&mut self, panel: Panel) {
        if self.is_shown(panel) {
            self.hide(panel);
        } else {
            self.show(panel);
        }
    }
}

/// The Channel Rack's fitted width (the C++ `fitChannelRack`): at most two bars of steps and never past the
/// desktop's right edge from where the rack is. Returns the content width and whether the rack scrolls sideways.
pub fn fit_channel_rack(
    workspace_width: i32,
    rack_x: i32,
    scrollbar: i32,
    width_for_steps_32: i32,
    natural_width: i32,
) -> (i32, bool) {
    let max_width = (workspace_width - 16 - rack_x - scrollbar - 8).max(300).min(width_for_steps_32);
    let content_width = natural_width.min(max_width);
    let needs_horizontal = natural_width > content_width;
    (content_width, needs_horizontal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_follows_the_panel() {
        assert_eq!(focus_context(false, Panel::Playlist), Context::Playlist);
        assert_eq!(focus_context(false, Panel::ChannelRack), Context::ChannelRack);
        assert_eq!(focus_context(false, Panel::PianoRoll), Context::PianoRoll);
        assert_eq!(focus_context(false, Panel::Mixer), Context::Mixer);
        assert_eq!(focus_context(false, Panel::Browser), Context::Browser);
        assert_eq!(focus_context(false, Panel::None), Context::Global);
        assert_eq!(focus_context(true, Panel::Mixer), Context::PianoRoll);
    }

    #[test]
    fn plain_keys_have_no_modifier() {
        assert!(is_plain_key(0));
        assert!(!is_plain_key(SHIFT));
        assert!(!is_plain_key(CTRL | ALT));
    }

    #[test]
    fn mode_toggles_between_song_and_pattern() {
        let mut s = Song::default();
        s.mode = PlayMode::Song;
        toggle_mode(&mut s);
        assert_eq!(s.mode, PlayMode::Pattern);
        toggle_mode(&mut s);
        assert_eq!(s.mode, PlayMode::Song);
    }

    #[test]
    fn panels_show_hide_and_toggle() {
        let mut p = PanelSet::default();
        assert!(!p.is_shown(Panel::Mixer));
        p.toggle(Panel::Mixer);
        assert!(p.is_shown(Panel::Mixer));
        p.toggle(Panel::Mixer);
        assert!(!p.is_shown(Panel::Mixer));
        p.show(Panel::Browser);
        p.show(Panel::Browser);
        assert_eq!(p.shown, vec![Panel::Browser]);
        p.hide(Panel::Browser);
        assert!(p.shown.is_empty());
    }

    #[test]
    fn channel_rack_fit_stops_at_two_bars_or_the_desktop_edge() {
        // the desktop edge is nearer: 1920 - 16 - 300 - 14 - 8 = 1582
        let (w, needs) = fit_channel_rack(1920, 300, 14, 2000, 3000);
        assert_eq!((w, needs), (1582, true));
        // two bars of steps are narrower
        let (w, needs) = fit_channel_rack(1920, 300, 14, 700, 3000);
        assert_eq!((w, needs), (700, true));
        // the rack fits
        let (w, needs) = fit_channel_rack(1920, 300, 14, 2000, 500);
        assert_eq!((w, needs), (500, false));
        // a small desktop: at least 300 wide
        let (w, _) = fit_channel_rack(400, 350, 14, 2000, 3000);
        assert_eq!(w, 300);
    }
}
