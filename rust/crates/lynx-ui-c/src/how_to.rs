//! Port of `src/ui/HowTo.cpp`: the guide card's content table (four lines per main window), the Learn page URLs in the
//! app's language, the card's height and button layout, and where the card points. Drawing is host glue.

use crate::render::{Paint, Rect};

pub const CARD_WIDTH: i32 = 440;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
    Browser,
    ClipGrid,
    DeviceView,
    Simple,
    Tracker,
    Automation,
    Settings,
}

pub const WINDOW_COUNT: usize = 11;
pub const ALL_WINDOWS: [Window; WINDOW_COUNT] = [
    Window::Playlist,
    Window::ChannelRack,
    Window::PianoRoll,
    Window::Mixer,
    Window::Browser,
    Window::ClipGrid,
    Window::DeviceView,
    Window::Simple,
    Window::Tracker,
    Window::Automation,
    Window::Settings,
];

struct Guide {
    id: &'static str,
    title: &'static str,
    slug: &'static str,
    steps: &'static [&'static str],
}

fn guide(w: Window) -> &'static Guide {
    const PLAYLIST: Guide = Guide {
        id: "playlist",
        title: "How to use the Playlist",
        slug: "pattern-tour",
        steps: &[
            "Click with the Pencil (P) to place the pattern you're editing; the toolbar's pattern box says which one.",
            "Drag a sample, a loop or a MIDI file from the Browser onto a track.",
            "Right-click a clip to delete it. Drag a clip's edge to make it longer or shorter.",
            "Song mode (beside Play) plays the whole Playlist; Pattern mode plays only the pattern.",
        ],
    };
    const CHANNEL_RACK: Guide = Guide {
        id: "channelRack",
        title: "How to use the Channel rack",
        slug: "pattern-tour",
        steps: &[
            "Each row is a channel: an instrument or a sample. Click its steps to switch them on, right-click to switch them off.",
            "The two knobs beside a channel's name set its volume and pan.",
            "Click a channel's name for its settings; right-click it for its menu (Piano roll, rename, replace...).",
            "The + under the channels adds an instrument, a sample player or a plugin.",
            "The number box beside the knobs is the Mixer track the channel plays through: drag it to change it, double-click it to show it.",
        ],
    };
    const PIANO_ROLL: Guide = Guide {
        id: "pianoRoll",
        title: "How to use the Piano roll",
        slug: "pattern-tour",
        steps: &[
            "Click to draw a note, right-click to delete it. Drag a note's right end to change its length.",
            "Ctrl+drag selects notes; hold Alt while dragging to move without snapping.",
            "The lane at the bottom edits each note's velocity; its chooser picks another property (pan, release, pitch...).",
            "The toolbar's tools slice, paint, mute and zoom; the menu has quantize, chords, arpeggios and more.",
        ],
    };
    const MIXER: Guide = Guide {
        id: "mixer",
        title: "How to use the Mixer",
        slug: "mixing-basics",
        steps: &[
            "Each insert is a track with its own effects and fader; the Master is the first one, everything ends there.",
            "Click an empty effect slot (the list on the right) to add an effect to the selected insert.",
            "To route an insert into another, select it, then click the arrow at the bottom of the one it should go to.",
            "Right-click that arrow for a sidechain; right-click an insert's name for its menu (rename, color, render...).",
            "Each channel plays into the insert in its box in the Channel rack; Playlist tracks only hold clips. Want them paired? Playlist menu › Link Playlist tracks to mixer tracks.",
        ],
    };
    const BROWSER: Guide = Guide {
        id: "browser",
        title: "How to use the Browser",
        slug: "simple-loops",
        steps: &[
            "Click a sample to hear it; drag it onto the Channel rack, the Playlist or a Mixer slot.",
            "Type in the search box to find samples, presets and plugins in every folder.",
            "Add your own sample folders in Settings › Files.",
            "Right-click a file or a folder for more: favorites, open in the file manager...",
        ],
    };
    const CLIP_GRID: Guide = Guide {
        id: "clipGrid",
        title: "How to use the clip grid",
        slug: "clip-launch-tour",
        steps: &[
            "Each column is a track and each row a scene. A clip's play button launches it in time with the song.",
            "The play button at the end of a row launches the whole scene; a column's stop button stops that track.",
            "Drag a loop or a sample from the Browser into a slot; double-click an empty slot for a new MIDI clip.",
            "Select a clip to edit it in the detail view below; the Device view shows the track's devices.",
        ],
    };
    const DEVICE_VIEW: Guide = Guide {
        id: "deviceView",
        title: "How to use the Device view",
        slug: "device-view",
        steps: &[
            "The selected track's instrument and effects, left to right in the order the sound goes through them.",
            "Drop an effect from the Browser onto the row to add it where you drop it.",
            "Click a device to select it, double-click its title to fold it, drag it to move it (Ctrl+drag: a copy).",
            "Right-click a device for its menu: its window, presets, delete.",
        ],
    };
    const SIMPLE: Guide = Guide {
        id: "simple",
        title: "How to use the Simple layout",
        slug: "simple-beat",
        steps: &[
            "+ Add track picks a voice to record, an instrument, drums or a sampler.",
            "The dock under the tracks has the selected track's instrument, keyboard, editor and effects.",
            "Drag loops from Loops onto the timeline: they follow the song's tempo and key.",
            "Finish gives the song a master look and saves it as WAV or MP3.",
        ],
    };
    const TRACKER: Guide = Guide {
        id: "tracker",
        title: "How to use the Tracker",
        slug: "tracker",
        steps: &[
            "Time runs down the rows; each channel of the pattern is a column with Note, Ins, Vol, Pan, Dly and Fx fields.",
            "Turn Edit on, then type notes with the typing keyboard's two rows; 1 ends a note (OFF), Del clears a cell.",
            "Values are hex digits; the bar at the top sets the octave and the edit step (rows moved after each entry).",
            "It shows the same notes as the Piano roll: an edit in one is in the other.",
        ],
    };
    const AUTOMATION: Guide = Guide {
        id: "automation",
        title: "How to use automation",
        slug: "automation-basics",
        steps: &[
            "Right-click any knob › Create automation clip: its movement is drawn as a curve over the song.",
            "In the automation editor, click to add a point and drag points to move them.",
            "Right-click a point for its menu: delete it, or pick the curve's shape (single curve, stairs, pulse...).",
            "Automation lanes (LYNX extras) show a track's automation right under it.",
        ],
    };
    const SETTINGS: Guide = Guide {
        id: "settings",
        title: "How to use Settings",
        slug: "settings-tour",
        steps: &[
            "The pages follow FL Studio's order; LYNX's own pages (Ableton Link, LYNX extras) come after a gap.",
            "Ctrl+F finds a setting on every page and outlines it; Enter goes to the next match.",
            "Reset this page puts a page's options back at their defaults, with Undo for a few seconds.",
            "The \"?\" command palette finds any setting from the main window too.",
        ],
    };
    match w {
        Window::Playlist => &PLAYLIST,
        Window::ChannelRack => &CHANNEL_RACK,
        Window::PianoRoll => &PIANO_ROLL,
        Window::Mixer => &MIXER,
        Window::Browser => &BROWSER,
        Window::ClipGrid => &CLIP_GRID,
        Window::DeviceView => &DEVICE_VIEW,
        Window::Simple => &SIMPLE,
        Window::Tracker => &TRACKER,
        Window::Automation => &AUTOMATION,
        Window::Settings => &SETTINGS,
    }
}

pub fn window_id(w: Window) -> &'static str {
    guide(w).id
}

pub fn title(w: Window) -> &'static str {
    guide(w).title
}

pub fn tutorial_slug(w: Window) -> &'static str {
    guide(w).slug
}

pub fn step_count(w: Window) -> usize {
    guide(w).steps.len()
}

pub fn step(w: Window, index: usize) -> &'static str {
    guide(w).steps.get(index).copied().unwrap_or("")
}

/// `https://lynx-share.com/<path>` with `?lang=` for a language other than English (`pt-BR` is `pt`).
pub fn site_url(path: &str, language: &str) -> String {
    let mut url = format!("https://lynx-share.com/{path}");
    if !language.is_empty() && language != "en" {
        url.push_str("?lang=");
        url.push_str(if language == "pt-BR" { "pt" } else { language });
    }
    url
}

pub fn tutorial_url(w: Window, language: &str) -> String {
    site_url(&format!("learn/{}/", tutorial_slug(w)), language)
}

/// The card's rects: the watch and close buttons at the bottom right.
#[derive(Clone, Copy, Debug, Default)]
pub struct CardLayout {
    pub content: Rect,
    pub watch: Rect,
    pub close: Rect,
}

/// The card's height: title, the steps (each at its measured line height) and the buttons.
pub fn ideal_height(w: Window, mut lines_height: impl FnMut(&str) -> i32) -> i32 {
    let mut h = 16 + 24 + 6;
    for i in 0..step_count(w) {
        h += lines_height(step(w, i)) + 6;
    }
    h + 10 + 28 + 14
}

impl CardLayout {
    pub fn new(height: i32, watch_width: i32, close_width: i32) -> Self {
        let content = Rect::new(16, 16, CARD_WIDTH - 32, height - 32);
        let mut r = Rect::new(0, 0, CARD_WIDTH, height).reduced(16, 14);
        let mut bottom = r.remove_from_bottom(28);
        let close = bottom.remove_from_right(close_width);
        bottom.remove_from_right(8);
        let watch = bottom.remove_from_right(watch_width);
        Self { content, watch, close }
    }

    /// The step rows: a numbered dot and the text, top to bottom.
    pub fn step_rows(w: Window, mut lines_height: impl FnMut(&str) -> i32) -> Vec<Rect> {
        let mut r = Rect::new(16, 16 + 24 + 6, CARD_WIDTH - 32, 1000);
        let mut out = Vec::new();
        for i in 0..step_count(w) {
            let h = lines_height(step(w, i));
            out.push(r.remove_from_top(h));
            r.remove_from_top(6);
        }
        out
    }

    pub fn escape_closes() -> bool {
        true
    }

    pub fn paint_steps(w: Window, p: &mut impl Paint, accent: u32, on_accent: u32) {
        for (i, row) in Self::step_rows(w, |_| 18).into_iter().enumerate() {
            p.fill_circle(row.x as f32 + 11.0, row.y as f32 + 9.0, 8.5, accent);
            p.draw_text(Rect::new(row.x, row.y, 22, 18), &(i + 1).to_string(), on_accent, true);
            p.draw_text(Rect::new(row.x + 28, row.y, row.w - 28, row.h), step(w, i), 0xffbbbbbb, false);
        }
    }
}

/// Where the call-out points when opened from an anchor: beside a big window, its top-left corner region.
pub fn anchor_area(anchor: Rect) -> Rect {
    if anchor.w > 300 || anchor.h > 200 {
        Rect::new(anchor.x, anchor.y, anchor.w.min(220), anchor.h.min(60))
    } else {
        anchor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;

    #[test]
    fn every_window_has_content() {
        for w in ALL_WINDOWS {
            assert!(!window_id(w).is_empty());
            assert!(title(w).starts_with("How to use"));
            assert!(!tutorial_slug(w).is_empty());
            assert!(step_count(w) >= 4);
            assert_eq!(step(w, step_count(w)), "", "past the end");
        }
        assert_eq!(window_id(Window::ChannelRack), "channelRack");
        assert_eq!(step_count(Window::ChannelRack), 5);
    }

    #[test]
    fn urls_carry_the_language() {
        assert_eq!(site_url("learn/x/", "en"), "https://lynx-share.com/learn/x/");
        assert_eq!(site_url("learn/x/", ""), "https://lynx-share.com/learn/x/");
        assert_eq!(site_url("learn/x/", "pt-BR"), "https://lynx-share.com/learn/x/?lang=pt");
        assert_eq!(site_url("learn/x/", "de"), "https://lynx-share.com/learn/x/?lang=de");
        assert_eq!(tutorial_url(Window::Mixer, "en"), "https://lynx-share.com/learn/mixing-basics/");
    }

    #[test]
    fn height_adds_the_measured_lines() {
        let h = ideal_height(Window::Playlist, |_| 20);
        assert_eq!(h, 16 + 24 + 6 + 4 * 26 + 10 + 28 + 14);
    }

    #[test]
    fn buttons_sit_at_the_bottom_right() {
        let l = CardLayout::new(300, 120, 60);
        assert_eq!(l.watch.w, 120);
        assert_eq!(l.close.w, 60);
        assert_eq!(l.close.right(), CARD_WIDTH - 16);
        assert_eq!(l.watch.right(), l.close.x - 8);
        assert_eq!(l.watch.y, 300 - 14 - 28);
        assert_eq!(l.content, Rect::new(16, 16, CARD_WIDTH - 32, 300 - 32));
    }

    #[test]
    fn step_rows_stack_down_the_card() {
        let rows = CardLayout::step_rows(Window::Mixer, |_| 20);
        assert_eq!(rows.len(), step_count(Window::Mixer));
        assert_eq!(rows[0], Rect::new(16, 46, CARD_WIDTH - 32, 20));
        assert_eq!(rows[1].y, 46 + 26);
    }

    #[test]
    fn a_big_anchor_points_at_its_corner() {
        assert_eq!(anchor_area(Rect::new(10, 20, 800, 600)), Rect::new(10, 20, 220, 60));
        assert_eq!(anchor_area(Rect::new(10, 20, 100, 30)), Rect::new(10, 20, 100, 30));
    }

    #[test]
    fn escape_closes_the_card() {
        assert!(CardLayout::escape_closes());
        CardLayout::paint_steps(Window::Simple, &mut NullPaint, 0xffff0000, 0xffffffff);
    }
}
