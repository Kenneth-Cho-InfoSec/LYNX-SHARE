//! The channel settings windows: which are open, which channels have a settings window, their titles
//! and the "Align all channel editors" reference. Port of `SettingsWindow`'s registry and the public
//! `ChannelSettings.cpp` functions that are not drawing.

use lynx_core::song::channel::InstrumentKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    Channel,
    Modulation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub channel: i32,
    pub kind: WindowKind,
}

/// The open channel windows (the C++ `windows()` vector).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelWindows {
    pub open: Vec<OpenWindow>,
}

impl ChannelWindows {
    /// Opens a window, or reports the one already open (the C++ brings it to front instead).
    pub fn open_window(&mut self, channel: i32, kind: WindowKind) -> (OpenWindow, bool) {
        if let Some(&w) = self.open.iter().find(|w| w.channel == channel && w.kind == kind) {
            return (w, true);
        }
        let w = OpenWindow { channel, kind };
        self.open.push(w);
        (w, false)
    }

    /// A channel's settings window (not its modulation window) is open.
    pub fn is_open(&self, channel: i32) -> bool {
        self.open.iter().any(|w| w.channel == channel && w.kind == WindowKind::Channel)
    }

    /// Closes a channel's settings window (the modulation window stays).
    pub fn close_channel(&mut self, channel: i32) {
        self.open.retain(|w| !(w.channel == channel && w.kind == WindowKind::Channel));
    }

    pub fn close_all(&mut self) {
        self.open.clear();
    }

    /// The channel whose editor gives the place to the rest: the focused one (else the selected
    /// channel's, else the first open one). None: no channel editor is open.
    pub fn align_reference(&self, active: Option<i32>, selected: i32) -> Option<i32> {
        if let Some(ch) = active {
            if self.open.iter().any(|w| w.channel == ch && w.kind == WindowKind::Channel) {
                return Some(ch);
            }
        }
        if self.open.iter().any(|w| w.channel == selected && w.kind == WindowKind::Channel) {
            return Some(selected);
        }
        self.open.iter().find(|w| w.kind == WindowKind::Channel).map(|w| w.channel)
    }

    /// The tab a shot route shows: `tab` < 0 = the last one.
    pub fn shot_tab(tab: i32, tab_count: i32) -> i32 {
        if tab < 0 { (tab_count - 1).max(0) } else { tab }
    }
}

/// Whether a kind has a channel settings window (the C++ `hasChannelSettings`).
pub fn has_channel_settings(kind: InstrumentKind) -> bool {
    use InstrumentKind::*;
    matches!(
        kind,
        Synth
            | Sampler
            | AudioClip
            | Controller
            | MidiOut
            | Sakura
            | Drumpad
            | Boobass
            | Drumsynth
            | Harmless
            | Harmor
            | Gms
            | Morphine
            | Ogun
            | Minisynth
            | Dx10
            | Kepler
            | KeplerExo
            | Poizone
            | Fruitkick
            | Bassdrum
            | Toxic
            | Threeosc
            | Autogun
            | Transistorbass
            | Simsynth
            | Wasp
            | Plucked
            | Beepmap
            | Sawer
            | Flkeys
            | Granulizer
            | Drumaxx
            | Slayer
            | Fruitydance
            | Sytrus
            | Soundfont
            | Layer
            | Dashboard
            | Voltage
            | Vfx
            | Wavetraveller
            | Fruityslicer
            | Slicex
            | Fpc
            | PocketSuperSaw
            | Tetra
            | Helix
            | Braid
            | LynxModel
            | Kick
            | Snare
            | Clap
            | Hat
    )
}

/// A channel window's title: the channel's name, then its mixer track (FL's "Name (Master)").
pub fn editor_title(channel_name: &str, track_name: &str, modulation: bool) -> String {
    let mut out = format!("{channel_name} ({track_name})");
    if modulation {
        out.push_str(" - Envelope / instrument");
    }
    out
}

/// The mixer track's name in the title: "Master", the insert's own name, else "Insert n".
pub fn track_name_for_title(track: i32, insert_name: &str) -> String {
    if track <= 0 {
        "Master".into()
    } else if insert_name.is_empty() {
        format!("Insert {track}")
    } else {
        insert_name.to_owned()
    }
}

/// A window follows its channel when the channel moved rows: the channel's new index, or None when it
/// is still at `channel` (or went away). The instance id is the identity, not the row.
pub fn moved_channel(defs: &[lynx_core::song::channel::ChannelDef], channel: i32, instance_id: u64) -> Option<i32> {
    if instance_id == 0 {
        return None;
    }
    if channel >= 0 && (channel as usize) < defs.len() && defs[channel as usize].instance.id == instance_id {
        return None;
    }
    defs.iter().position(|d| d.instance.id == instance_id).map(|i| i as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_close_and_dedupe() {
        let mut w = ChannelWindows::default();
        let (a, was) = w.open_window(3, WindowKind::Channel);
        assert_eq!(a.channel, 3);
        assert!(!was);
        let (_, was) = w.open_window(3, WindowKind::Channel);
        assert!(was);
        w.open_window(3, WindowKind::Modulation);
        assert_eq!(w.open.len(), 2);
        assert!(w.is_open(3));
        w.close_channel(3);
        assert!(!w.is_open(3));
        assert_eq!(w.open.len(), 1); // the modulation window stays
        w.close_all();
        assert!(w.open.is_empty());
    }

    #[test]
    fn align_picks_the_reference() {
        let mut w = ChannelWindows::default();
        assert_eq!(w.align_reference(None, 0), None);
        w.open_window(5, WindowKind::Channel);
        w.open_window(2, WindowKind::Channel);
        w.open_window(9, WindowKind::Modulation);
        assert_eq!(w.align_reference(Some(2), 5), Some(2));
        assert_eq!(w.align_reference(Some(9), 5), Some(5)); // the modulation window gives no place
        assert_eq!(w.align_reference(None, 2), Some(2));
        assert_eq!(w.align_reference(None, 7), Some(5)); // the first open channel editor
        w.close_all();
        w.open_window(4, WindowKind::Modulation);
        assert_eq!(w.align_reference(None, 4), None); // modulation windows are not aligned
    }

    #[test]
    fn settings_exist_for_the_fl_kinds() {
        assert!(has_channel_settings(InstrumentKind::Synth));
        assert!(has_channel_settings(InstrumentKind::Sampler));
        assert!(has_channel_settings(InstrumentKind::Kick));
        assert!(has_channel_settings(InstrumentKind::LynxModel));
        assert!(!has_channel_settings(InstrumentKind::Plugin));
        assert!(!has_channel_settings(InstrumentKind::Patcher));
    }

    #[test]
    fn titles() {
        assert_eq!(editor_title("Kick", "Master", false), "Kick (Master)");
        assert_eq!(editor_title("Kick", "Drums", true), "Kick (Drums) - Envelope / instrument");
        assert_eq!(track_name_for_title(0, "x"), "Master");
        assert_eq!(track_name_for_title(3, ""), "Insert 3");
        assert_eq!(track_name_for_title(3, "Bass"), "Bass");
        assert_eq!(ChannelWindows::shot_tab(-1, 3), 2);
        assert_eq!(ChannelWindows::shot_tab(1, 3), 1);
        assert_eq!(ChannelWindows::shot_tab(-1, 0), 0);
    }

    #[test]
    fn follows_a_moved_channel() {
        use lynx_core::song::channel::ChannelDef;
        let mut a = ChannelDef::default();
        a.instance.id = 7;
        let mut b = ChannelDef::default();
        b.instance.id = 8;
        let defs = [a, b];
        assert_eq!(moved_channel(&defs, 0, 7), None); // still at its row
        assert_eq!(moved_channel(&defs, 1, 7), Some(0)); // it moved up
        assert_eq!(moved_channel(&defs, 0, 9), None); // gone
        assert_eq!(moved_channel(&defs, 0, 0), None);
    }
}
