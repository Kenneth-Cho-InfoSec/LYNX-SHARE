//! "How to use this...": the guide card of each main window (its title, four or five plain lines and the Learn page),
//! the site URLs in the app's language, the card's size and its place beside the window. Port of the JUCE-free logic of
//! `src/ui/HowTo.cpp`; the call-out box is host glue.

use crate::window_places::Rect;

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

pub const WINDOWS: [Window; WINDOW_COUNT] = [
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

pub const CARD_WIDTH: i32 = 440;

struct Guide {
    id: &'static str,
    title: &'static str,
    slug: &'static str,
    steps: &'static [&'static str],
}

const GUIDES: [Guide; WINDOW_COUNT] = [
    Guide {
        id: "playlist",
        title: "How to use the Playlist",
        slug: "pattern-tour",
        steps: &[
            "Click with the Pencil (P) to place the pattern you're editing; the toolbar's pattern box says which one.",
            "Drag a sample, a loop or a MIDI file from the Browser onto a track.",
            "Right-click a clip to delete it. Drag a clip's edge to make it longer or shorter.",
            "Song mode (beside Play) plays the whole Playlist; Pattern mode plays only the pattern.",
        ],
    },
    Guide {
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
    },
    Guide {
        id: "pianoRoll",
        title: "How to use the Piano roll",
        slug: "pattern-tour",
        steps: &[
            "Click to draw a note, right-click to delete it. Drag a note's right end to change its length.",
            "Ctrl+drag selects notes; hold Alt while dragging to move without snapping.",
            "The lane at the bottom edits each note's velocity; its chooser picks another property (pan, release, pitch...).",
            "The toolbar's tools slice, paint, mute and zoom; the menu has quantize, chords, arpeggios and more.",
        ],
    },
    Guide {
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
    },
    Guide {
        id: "browser",
        title: "How to use the Browser",
        slug: "simple-loops",
        steps: &[
            "Click a sample to hear it; drag it onto the Channel rack, the Playlist or a Mixer slot.",
            "Type in the search box to find samples, presets and plugins in every folder.",
            "Add your own sample folders in Settings › Files.",
            "Right-click a file or a folder for more: favorites, open in the file manager...",
        ],
    },
    Guide {
        id: "clipGrid",
        title: "How to use the clip grid",
        slug: "clip-launch-tour",
        steps: &[
            "Each column is a track and each row a scene. A clip's play button launches it in time with the song.",
            "The play button at the end of a row launches the whole scene; a column's stop button stops that track.",
            "Drag a loop or a sample from the Browser into a slot; double-click an empty slot for a new MIDI clip.",
            "Select a clip to edit it in the detail view below; the Device view shows the track's devices.",
        ],
    },
    Guide {
        id: "deviceView",
        title: "How to use the Device view",
        slug: "device-view",
        steps: &[
            "The selected track's instrument and effects, left to right in the order the sound goes through them.",
            "Drop an effect from the Browser onto the row to add it where you drop it.",
            "Click a device to select it, double-click its title to fold it, drag it to move it (Ctrl+drag: a copy).",
            "Right-click a device for its menu: its window, presets, delete.",
        ],
    },
    Guide {
        id: "simple",
        title: "How to use the Simple layout",
        slug: "simple-beat",
        steps: &[
            "+ Add track picks a voice to record, an instrument, drums or a sampler.",
            "The dock under the tracks has the selected track's instrument, keyboard, editor and effects.",
            "Drag loops from Loops onto the timeline: they follow the song's tempo and key.",
            "Finish gives the song a master look and saves it as WAV or MP3.",
        ],
    },
    Guide {
        id: "tracker",
        title: "How to use the Tracker",
        slug: "tracker",
        steps: &[
            "Time runs down the rows; each channel of the pattern is a column with Note, Ins, Vol, Pan, Dly and Fx fields.",
            "Turn Edit on, then type notes with the typing keyboard's two rows; 1 ends a note (OFF), Del clears a cell.",
            "Values are hex digits; the bar at the top sets the octave and the edit step (rows moved after each entry).",
            "It shows the same notes as the Piano roll: an edit in one is in the other.",
        ],
    },
    Guide {
        id: "automation",
        title: "How to use automation",
        slug: "automation-basics",
        steps: &[
            "Right-click any knob › Create automation clip: its movement is drawn as a curve over the song.",
            "In the automation editor, click to add a point and drag points to move them.",
            "Right-click a point for its menu: delete it, or pick the curve's shape (single curve, stairs, pulse...).",
            "Automation lanes (LYNX extras) show a track's automation right under it.",
        ],
    },
    Guide {
        id: "settings",
        title: "How to use Settings",
        slug: "settings-tour",
        steps: &[
            "The pages follow FL Studio's order; LYNX's own pages (Ableton Link, LYNX extras) come after a gap.",
            "Ctrl+F finds a setting on every page and outlines it; Enter goes to the next match.",
            "Reset this page puts a page's options back at their defaults, with Undo for a few seconds.",
            "The \"?\" command palette finds any setting from the main window too.",
        ],
    },
];

fn guide(w: Window) -> &'static Guide {
    &GUIDES[WINDOWS.iter().position(|x| *x == w).unwrap_or(0)]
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

pub fn step_count(w: Window) -> i32 {
    guide(w).steps.len() as i32
}

pub fn step(w: Window, index: i32) -> &'static str {
    let steps = guide(w).steps;
    if index >= 0 && (index as usize) < steps.len() { steps[index as usize] } else { "" }
}

/// A page of lynx-share.com, with `?lang=` for the app's language (empty or "en": none).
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

/// The menu item's text.
pub fn menu_item_text() -> &'static str {
    "How to use this..."
}

/// The card's height: the title, each step's wrapped lines and the buttons.
pub fn card_height(w: Window, lines_height: impl Fn(&str) -> i32) -> i32 {
    let mut h = 16 + 24 + 6;
    for i in 0..step_count(w) {
        h += lines_height(step(w, i)) + 6;
    }
    h + 10 + 28 + 14
}

/// The height of one step's text wrapped to the card's width (minus the dot and margins).
pub fn step_lines_height(text: &str, width: f32, measure: impl Fn(&str, f32) -> i32) -> i32 {
    measure(text, width - 32.0 - 28.0).max(18)
}

/// A card's rows: the title, then a numbered dot and the step's text per line.
pub fn card_rows(w: Window, lines_height: impl Fn(&str) -> i32) -> Vec<(i32, i32)> {
    let mut rows = Vec::new();
    let mut y = 16 + 24 + 6;
    for i in 0..step_count(w) {
        let h = lines_height(step(w, i));
        rows.push((i + 1, h));
        y += h + 6;
    }
    let _ = y;
    rows
}

/// The button widths (watch, close): text plus 26.
pub fn button_width(text: &str, measure: impl Fn(&str) -> f32) -> i32 {
    measure(text).ceil() as i32 + 26
}

/// The area the card points at: a big anchor is trimmed to its top-left region, so the card sits over the window's edge.
pub fn anchor_area(anchor: Rect, big_width: i32, big_height: i32) -> Rect {
    if anchor.w > big_width || anchor.h > big_height {
        Rect::new(anchor.x, anchor.y, anchor.w.min(220), anchor.h.min(60))
    } else {
        anchor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step_height(_text: &str) -> i32 {
        18
    }

    #[test]
    fn every_window_has_its_guide() {
        assert_eq!(WINDOWS.len(), WINDOW_COUNT);
        let mut ids = std::collections::BTreeSet::new();
        for w in WINDOWS {
            assert!(ids.insert(window_id(w)), "duplicate id {}", window_id(w));
            assert!(title(w).starts_with("How to use"));
            assert!(!tutorial_slug(w).is_empty());
            assert!(step_count(w) >= 4 && step_count(w) <= 5);
            for i in 0..step_count(w) {
                assert!(step(w, i).len() > 20);
            }
            assert_eq!(step(w, 99), "");
            assert_eq!(step(w, -1), "");
        }
        assert_eq!(window_id(Window::Playlist), "playlist");
        assert_eq!(step_count(Window::ChannelRack), 5);
    }

    #[test]
    fn urls_carry_the_language() {
        assert_eq!(site_url("wiki/", "en"), "https://lynx-share.com/wiki/");
        assert_eq!(site_url("wiki/", ""), "https://lynx-share.com/wiki/");
        assert_eq!(site_url("wiki/", "de"), "https://lynx-share.com/wiki/?lang=de");
        assert_eq!(site_url("wiki/", "pt-BR"), "https://lynx-share.com/wiki/?lang=pt");
        assert_eq!(tutorial_url(Window::Mixer, "en"), "https://lynx-share.com/learn/mixing-basics/");
        assert_eq!(tutorial_url(Window::Mixer, "de"), "https://lynx-share.com/learn/mixing-basics/?lang=de");
        assert_eq!(menu_item_text(), "How to use this...");
    }

    #[test]
    fn the_card_grows_with_its_steps() {
        let mixer = card_height(Window::Mixer, step_height);
        let playlist = card_height(Window::Playlist, step_height);
        assert!(mixer > playlist); // five steps against four
        assert_eq!(playlist, 16 + 24 + 6 + 4 * (18 + 6) + 10 + 28 + 14);
        assert_eq!(card_rows(Window::PianoRoll, step_height).len(), 4);
        assert_eq!(card_rows(Window::PianoRoll, step_height)[0], (1, 18));
        assert_eq!(step_lines_height("x", CARD_WIDTH as f32, |_, _| 5), 18);
        assert_eq!(step_lines_height("x", CARD_WIDTH as f32, |_, _| 40), 40);
    }

    #[test]
    fn button_widths_and_anchor_area() {
        assert_eq!(button_width("Watch the tutorial", |t| t.len() as f32 * 7.0), 18 * 7 + 26);
        assert_eq!(anchor_area(Rect::new(10, 20, 100, 50), 300, 200), Rect::new(10, 20, 100, 50));
        assert_eq!(anchor_area(Rect::new(10, 20, 1000, 500), 300, 200), Rect::new(10, 20, 220, 60));
        // one dimension over is enough to trim both
        assert_eq!(anchor_area(Rect::new(10, 20, 100, 500), 300, 200), Rect::new(10, 20, 100, 60));
    }
}
