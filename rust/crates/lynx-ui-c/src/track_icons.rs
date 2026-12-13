//! Port of `src/core/TrackIcons.h` and `src/ui/TrackIcons.cpp`: LYNX's icon set (each icon's FL index and English
// name), the FL-index mapping, the picker's word search, and the icon grid's layout / hit testing / selection.
// Drawing the 24x24 glyph is host glue over [`DrawsTrackIcon`].

use crate::render::{Paint, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    None,
    // drums and percussion
    Kick,
    Snare,
    HiHat,
    Cymbal,
    Clap,
    Percussion,
    Shaker,
    Tambourine,
    Cowbell,
    DrumMachine,
    // instruments
    AcousticGuitar,
    ElectricGuitar,
    Strings,
    Brass,
    Saxophone,
    Flute,
    Organ,
    Piano,
    Keyboard,
    Harp,
    Bell,
    TuningFork,
    Melody,
    Bass,
    Synth,
    SquareSynth,
    Pad,
    Pluck,
    Arpeggio,
    Wobble,
    // voice
    Vocals,
    MaleVocals,
    FemaleVocals,
    Vocoder,
    Microphone,
    // audio and samples
    Sample,
    Loop,
    Audio,
    Notes,
    Steps,
    Automation,
    Nature,
    Film,
    Vinyl,
    // effects and routing
    Effect,
    Reverb,
    Equalizer,
    Compressor,
    Filter,
    Riser,
    Send,
    Bus,
    Master,
    Sidechain,
    Plugin,
    Knob,
    Midi,
    Headphones,
    Speaker,
    // numbers 1..9
    Number1,
    Number2,
    Number3,
    Number4,
    Number5,
    Number6,
    Number7,
    Number8,
    Number9,
    // misc
    Smile,
    Fire,
    Cloud,
    Heart,
    Clock,
    Gear,
    Folder,
    Lock,
    /// an FL icon LYNX has no own one for: a label
    Tag,
}

pub const ALL_ICONS: [Icon; 78] = [
    Icon::None,
    Icon::Kick,
    Icon::Snare,
    Icon::HiHat,
    Icon::Cymbal,
    Icon::Clap,
    Icon::Percussion,
    Icon::Shaker,
    Icon::Tambourine,
    Icon::Cowbell,
    Icon::DrumMachine,
    Icon::AcousticGuitar,
    Icon::ElectricGuitar,
    Icon::Strings,
    Icon::Brass,
    Icon::Saxophone,
    Icon::Flute,
    Icon::Organ,
    Icon::Piano,
    Icon::Keyboard,
    Icon::Harp,
    Icon::Bell,
    Icon::TuningFork,
    Icon::Melody,
    Icon::Bass,
    Icon::Synth,
    Icon::SquareSynth,
    Icon::Pad,
    Icon::Pluck,
    Icon::Arpeggio,
    Icon::Wobble,
    Icon::Vocals,
    Icon::MaleVocals,
    Icon::FemaleVocals,
    Icon::Vocoder,
    Icon::Microphone,
    Icon::Sample,
    Icon::Loop,
    Icon::Audio,
    Icon::Notes,
    Icon::Steps,
    Icon::Automation,
    Icon::Nature,
    Icon::Film,
    Icon::Vinyl,
    Icon::Effect,
    Icon::Reverb,
    Icon::Equalizer,
    Icon::Compressor,
    Icon::Filter,
    Icon::Riser,
    Icon::Send,
    Icon::Bus,
    Icon::Master,
    Icon::Sidechain,
    Icon::Plugin,
    Icon::Knob,
    Icon::Midi,
    Icon::Headphones,
    Icon::Speaker,
    Icon::Number1,
    Icon::Number2,
    Icon::Number3,
    Icon::Number4,
    Icon::Number5,
    Icon::Number6,
    Icon::Number7,
    Icon::Number8,
    Icon::Number9,
    Icon::Smile,
    Icon::Fire,
    Icon::Cloud,
    Icon::Heart,
    Icon::Clock,
    Icon::Gear,
    Icon::Folder,
    Icon::Lock,
    Icon::Tag,
];

pub struct Entry {
    pub icon: Icon,
    /// the index LYNX saves for this icon (FL's glyph U+F400 + flIndex)
    pub fl_index: i32,
    pub name: &'static str,
}

/// The picker's icons in its order (no `Tag`: that one only stands in for FL icons LYNX has no own one for).
pub const ENTRIES: [Entry; 77] = [
    Entry { icon: Icon::None, fl_index: 0, name: "None" },
    Entry { icon: Icon::Kick, fl_index: 5, name: "Kick" },
    Entry { icon: Icon::Snare, fl_index: 4, name: "Snare" },
    Entry { icon: Icon::HiHat, fl_index: 239, name: "Hi-hat" },
    Entry { icon: Icon::Cymbal, fl_index: 6, name: "Cymbal" },
    Entry { icon: Icon::Clap, fl_index: 132, name: "Clap" },
    Entry { icon: Icon::Percussion, fl_index: 7, name: "Percussion" },
    Entry { icon: Icon::Shaker, fl_index: 129, name: "Shaker" },
    Entry { icon: Icon::Tambourine, fl_index: 128, name: "Tambourine" },
    Entry { icon: Icon::Cowbell, fl_index: 121, name: "Cowbell" },
    Entry { icon: Icon::DrumMachine, fl_index: 111, name: "Drum machine" },
    Entry { icon: Icon::AcousticGuitar, fl_index: 1, name: "Acoustic guitar" },
    Entry { icon: Icon::ElectricGuitar, fl_index: 2, name: "Electric guitar" },
    Entry { icon: Icon::Strings, fl_index: 3, name: "Strings" },
    Entry { icon: Icon::Brass, fl_index: 8, name: "Brass" },
    Entry { icon: Icon::Saxophone, fl_index: 120, name: "Saxophone" },
    Entry { icon: Icon::Flute, fl_index: 91, name: "Flute" },
    Entry { icon: Icon::Organ, fl_index: 9, name: "Organ" },
    Entry { icon: Icon::Piano, fl_index: 12, name: "Piano" },
    Entry { icon: Icon::Keyboard, fl_index: 237, name: "Keyboard" },
    Entry { icon: Icon::Harp, fl_index: 11, name: "Harp" },
    Entry { icon: Icon::Bell, fl_index: 78, name: "Bell" },
    Entry { icon: Icon::TuningFork, fl_index: 15, name: "Tuning fork" },
    Entry { icon: Icon::Melody, fl_index: 13, name: "Melody" },
    Entry { icon: Icon::Bass, fl_index: 14, name: "Bass" },
    Entry { icon: Icon::Synth, fl_index: 16, name: "Synth" },
    Entry { icon: Icon::SquareSynth, fl_index: 17, name: "Square synth" },
    Entry { icon: Icon::Pad, fl_index: 86, name: "Pad" },
    Entry { icon: Icon::Pluck, fl_index: 87, name: "Pluck" },
    Entry { icon: Icon::Arpeggio, fl_index: 109, name: "Arpeggio" },
    Entry { icon: Icon::Wobble, fl_index: 122, name: "Wobble" },
    Entry { icon: Icon::Vocals, fl_index: 20, name: "Vocals" },
    Entry { icon: Icon::MaleVocals, fl_index: 21, name: "Male vocals" },
    Entry { icon: Icon::FemaleVocals, fl_index: 22, name: "Female vocals" },
    Entry { icon: Icon::Vocoder, fl_index: 23, name: "Vocoder" },
    Entry { icon: Icon::Microphone, fl_index: 30, name: "Microphone" },
    Entry { icon: Icon::Sample, fl_index: 18, name: "Sample" },
    Entry { icon: Icon::Loop, fl_index: 19, name: "Loop" },
    Entry { icon: Icon::Audio, fl_index: 75, name: "Audio" },
    Entry { icon: Icon::Notes, fl_index: 70, name: "Notes" },
    Entry { icon: Icon::Steps, fl_index: 72, name: "Steps" },
    Entry { icon: Icon::Automation, fl_index: 73, name: "Automation" },
    Entry { icon: Icon::Nature, fl_index: 24, name: "Nature" },
    Entry { icon: Icon::Film, fl_index: 25, name: "Film" },
    Entry { icon: Icon::Vinyl, fl_index: 88, name: "Vinyl" },
    Entry { icon: Icon::Effect, fl_index: 26, name: "Effect" },
    Entry { icon: Icon::Reverb, fl_index: 119, name: "Reverb" },
    Entry { icon: Icon::Equalizer, fl_index: 117, name: "EQ" },
    Entry { icon: Icon::Compressor, fl_index: 82, name: "Compressor" },
    Entry { icon: Icon::Filter, fl_index: 114, name: "Filter" },
    Entry { icon: Icon::Riser, fl_index: 115, name: "Riser" },
    Entry { icon: Icon::Send, fl_index: 118, name: "Send" },
    Entry { icon: Icon::Bus, fl_index: 39, name: "Bus" },
    Entry { icon: Icon::Master, fl_index: 116, name: "Master" },
    Entry { icon: Icon::Sidechain, fl_index: 93, name: "Sidechain" },
    Entry { icon: Icon::Plugin, fl_index: 27, name: "Plugin" },
    Entry { icon: Icon::Knob, fl_index: 36, name: "Knob" },
    Entry { icon: Icon::Midi, fl_index: 96, name: "MIDI" },
    Entry { icon: Icon::Headphones, fl_index: 28, name: "Headphones" },
    Entry { icon: Icon::Speaker, fl_index: 29, name: "Speaker" },
    Entry { icon: Icon::Number1, fl_index: 59, name: "1" },
    Entry { icon: Icon::Number2, fl_index: 60, name: "2" },
    Entry { icon: Icon::Number3, fl_index: 61, name: "3" },
    Entry { icon: Icon::Number4, fl_index: 62, name: "4" },
    Entry { icon: Icon::Number5, fl_index: 63, name: "5" },
    Entry { icon: Icon::Number6, fl_index: 64, name: "6" },
    Entry { icon: Icon::Number7, fl_index: 65, name: "7" },
    Entry { icon: Icon::Number8, fl_index: 66, name: "8" },
    Entry { icon: Icon::Number9, fl_index: 67, name: "9" },
    Entry { icon: Icon::Smile, fl_index: 97, name: "Smile" },
    Entry { icon: Icon::Fire, fl_index: 126, name: "Fire" },
    Entry { icon: Icon::Cloud, fl_index: 133, name: "Cloud" },
    Entry { icon: Icon::Heart, fl_index: 43, name: "Good" },
    Entry { icon: Icon::Clock, fl_index: 99, name: "Clock" },
    Entry { icon: Icon::Gear, fl_index: 104, name: "Gear" },
    Entry { icon: Icon::Folder, fl_index: 110, name: "Folder" },
    Entry { icon: Icon::Lock, fl_index: 92, name: "Lock" },
];

/// The FL index LYNX saves for `icon` (`Tag` and unknown: 0).
pub fn fl_index_of(icon: Icon) -> i32 {
    ENTRIES.iter().find(|e| e.icon == icon).map_or(0, |e| e.fl_index)
}

pub fn name_of(icon: Icon) -> &'static str {
    ENTRIES.iter().find(|e| e.icon == icon).map_or("Other", |e| e.name)
}

/// The LYNX icon shown for FL's index `flIndex`: its own icon, else the closest one, else `Tag` (any other non-zero
/// index); 0 and negatives: none.
pub fn icon_for(fl_index: i32) -> Icon {
    if fl_index <= 0 {
        return Icon::None;
    }
    if let Some(e) = ENTRIES.iter().find(|e| e.fl_index == fl_index) {
        return e.icon;
    }
    match fl_index {
        10 => Icon::Flute,           // pan flute
        31 => Icon::Send,            // jack plug
        32 => Icon::Vinyl,           // CD / DVD
        33 => Icon::Microphone,      // in
        34 => Icon::Speaker,         // out
        35 => Icon::Knob,            // joystick (remote control)
        38 => Icon::Film,            // visual
        44 => Icon::Tag,             // bad
        46..=58 => Icon::Speaker,    // speaker positions, quad front / rear, mono, stereo, left, right
        68 | 69 => Icon::Bus,
        71 => Icon::Notes,           // melodic score
        74 => Icon::Automation,
        79 | 81 | 89 => Icon::Bell,   // triangle, glockenspiel, chimes
        80 => Icon::Cymbal,          // gong
        83 | 85 | 127 => Icon::Synth, // additive, FM, Harmor
        84 => Icon::Filter,          // subtractive
        90 => Icon::AcousticGuitar,  // banjo
        94 | 125 => Icon::Plugin,     // patch, building block
        95 => Icon::Gear,            // wrench
        100 => Icon::Notes,          // pencil
        103 => Icon::Loop,           // scissors (sliced)
        106 | 113 | 130 => Icon::Folder, // package, project, library
        107 => Icon::Sidechain,      // magnet
        112 => Icon::Flute,          // whistle
        123 => Icon::DrumMachine,    // pads
        124 => Icon::Knob,           // touchscreen
        131 => Icon::Clap,           // snap
        240 => Icon::Clock,          // small clock
        _ => Icon::Tag,
    }
}

fn starts_words(text: &str, word: &str) -> bool {
    let text = text.as_bytes();
    let word = word.as_bytes();
    if word.is_empty() {
        return true;
    }
    if word.len() > text.len() {
        return false;
    }
    for i in 0..=text.len().saturating_sub(word.len()) {
        let at_start = i == 0 || matches!(text[i - 1], b' ' | b'-' | b'(' | b'/');
        if !at_start {
            continue;
        }
        if text[i..].iter().zip(word).take(word.len()).all(|(a, b)| a.eq_ignore_ascii_case(b)) {
            return true;
        }
    }
    false
}

/// Whether every word of `query` starts a word of `english` or of `translated` (ASCII case ignored). An empty query
/// matches.
pub fn matches(query: &str, english: &str, translated: &str) -> bool {
    let mut any = false;
    for word in query.split(' ').filter(|w| !w.is_empty()) {
        any = true;
        if !starts_words(english, word) && (translated.is_empty() || !starts_words(translated, word)) {
            return false;
        }
    }
    any || query.chars().all(|c| c == ' ')
}

/// The indices into [`ENTRIES`] matching `query`, with each entry's name translated by `translate`.
pub fn search(query: &str, translate: impl Fn(&str) -> String) -> Vec<usize> {
    ENTRIES.iter().enumerate().filter(|(_, e)| matches(query, e.name, &translate(e.name))).map(|(i, _)| i).collect()
}

// --- the grid ---------------------------------------------------------------------------------------------------------

pub const CELL: i32 = 30;
pub const MARGIN: i32 = 6;
pub const FOOTER: i32 = 22;

/// The icon grid: LYNX's icons in rows, the current one highlighted, the hovered one's name in the footer.
#[derive(Clone, Debug)]
pub struct IconGrid {
    pub current: Icon,
    pub columns: i32,
    /// indices into [`ENTRIES`], in the picker's order
    pub shown: Vec<usize>,
    /// index into `shown`
    pub hovered: i32,
}

impl IconGrid {
    pub fn new(current_fl_index: i32, columns: i32) -> Self {
        let columns = columns.max(4);
        Self { current: icon_for(current_fl_index), columns, shown: (0..ENTRIES.len()).collect(), hovered: -1 }
    }

    pub fn width(&self) -> i32 {
        self.columns * CELL + 2 * MARGIN
    }

    pub fn height(&self) -> i32 {
        ((ENTRIES.len() as i32 + self.columns - 1) / self.columns) * CELL + 2 * MARGIN + FOOTER
    }

    pub fn set_shown(&mut self, indices: Vec<usize>) {
        self.shown = indices;
        self.hovered = -1;
    }

    pub fn set_current(&mut self, icon: Icon) {
        self.current = icon;
    }

    pub fn cell_bounds(&self, k: usize) -> Rect {
        let k = k as i32;
        Rect::new(MARGIN + (k % self.columns) * CELL, MARGIN + (k / self.columns) * CELL, CELL, CELL)
    }

    pub fn index_at(&self, x: i32, y: i32) -> i32 {
        (0..self.shown.len()).find(|&k| self.cell_bounds(k).contains(x, y)).map_or(-1, |k| k as i32)
    }

    /// A click: sets the current icon and returns the entry's FL index to report.
    pub fn pick_entry(&mut self, entry: usize) -> Option<i32> {
        let e = ENTRIES.get(entry)?;
        self.current = e.icon;
        Some(e.fl_index)
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        self.hovered = self.index_at(x, y);
    }

    pub fn mouse_exit(&mut self) {
        self.hovered = -1;
    }

    pub fn mouse_up(&mut self, x: i32, y: i32) -> Option<i32> {
        let i = self.index_at(x, y);
        if i >= 0 {
            self.pick_entry(self.shown[i as usize])
        } else {
            None
        }
    }

    pub fn footer_text(&self) -> String {
        if self.shown.is_empty() {
            return "No icon matches".into();
        }
        let icon = if self.hovered >= 0 {
            ENTRIES[self.shown[self.hovered as usize]].icon
        } else {
            self.current
        };
        name_of(icon).into()
    }

    /// The grid's cells and footer text (the icons themselves are host glue).
    pub fn paint(&self, p: &mut (impl Paint + DrawsTrackIcon), accent: u32, bg2: u32, bg4: u32, text: u32, text_primary: u32) {
        p.fill_rect(Rect::new(0, 0, self.width(), self.height()), bg2);
        for (k, &entry) in self.shown.iter().enumerate() {
            let e = &ENTRIES[entry];
            let r = self.cell_bounds(k).reduced(2, 2);
            let is_current = e.icon == self.current;
            if is_current || k as i32 == self.hovered {
                p.fill_rounded_rect(r, 3.0, if is_current { accent & 0x59ffffff } else { bg4 });
            }
            p.draw_track_icon(e.icon, r.reduced(5, 5), if is_current { text_primary } else { text });
        }
        let footer = Rect::new(MARGIN, self.height() - FOOTER, self.width() - 2 * MARGIN, FOOTER);
        p.draw_text(footer, &self.footer_text(), text, false);
    }
}

/// The final JUCE call: a host draws one of LYNX's 24x24 glyphs fitted into `area`.
pub trait DrawsTrackIcon {
    fn draw_track_icon(&mut self, icon: Icon, area: Rect, argb: u32);
}

// --- the picker -------------------------------------------------------------------------------------------------------

pub const SEARCH_HEIGHT: i32 = 26;
pub const GAP: i32 = 4;

/// The search box over the grid: typing narrows the grid, Enter picks the first icon shown.
#[derive(Clone, Debug)]
pub struct TrackIconPicker {
    pub picked: i32,
    pub query: String,
    pub grid: IconGrid,
}

impl TrackIconPicker {
    pub fn new(current_fl_index: i32, columns: i32) -> Self {
        Self { picked: current_fl_index, query: String::new(), grid: IconGrid::new(current_fl_index, columns) }
    }

    pub fn width(&self) -> i32 {
        self.grid.width()
    }

    pub fn height(&self) -> i32 {
        SEARCH_HEIGHT + GAP + self.grid.height()
    }

    pub fn set_query(&mut self, query: &str) {
        self.query = query.into();
        self.grid.set_shown(search(query, |s| s.to_string()));
    }

    pub fn shown_count(&self) -> usize {
        self.grid.shown.len()
    }

    /// FL's index of the k-th icon shown (-1 past the end).
    pub fn shown_fl_index(&self, k: i32) -> i32 {
        usize::try_from(k).ok().and_then(|k| self.grid.shown.get(k)).map_or(-1, |&i| ENTRIES[i].fl_index)
    }

    pub fn pick_first_shown(&mut self) -> bool {
        match self.grid.shown.first().copied() {
            Some(entry) => {
                self.picked = self.grid.pick_entry(entry).unwrap_or(0);
                true
            }
            None => false,
        }
    }

    pub fn pick(&mut self, fl_index: i32) {
        if let Some(i) = ENTRIES.iter().position(|e| e.fl_index == fl_index) {
            self.picked = self.grid.pick_entry(i).unwrap_or(0);
        }
    }

    /// Enter in the search box picks the first icon shown at once (when the search is not blank).
    pub fn return_key(&mut self) -> bool {
        if !self.query.trim().is_empty() {
            self.pick_first_shown();
        }
        false // the dialog's OK still takes it
    }

    pub fn layout(&self) -> (Rect, Rect) {
        let mut r = Rect::new(0, 0, self.width(), self.height());
        let search = r.remove_from_top(SEARCH_HEIGHT).reduced(MARGIN, 0);
        r.remove_from_top(GAP);
        (search, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;
    use std::collections::HashSet;

    struct Host;
    impl DrawsTrackIcon for Host {
        fn draw_track_icon(&mut self, _: Icon, _: Rect, _: u32) {}
    }
    impl Paint for Host {
        fn fill_rect(&mut self, _: Rect, _: u32) {}
        fn fill_rounded_rect(&mut self, _: Rect, _: f32, _: u32) {}
        fn stroke_rounded_rect(&mut self, _: Rect, _: f32, _: u32) {}
        fn stroke_rect(&mut self, _: Rect, _: u32) {}
        fn fill_circle(&mut self, _: f32, _: f32, _: f32, _: u32) {}
        fn stroke_circle(&mut self, _: f32, _: f32, _: f32, _: f32, _: u32) {}
        fn fill_wedge(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: u32) {}
        fn fill_vertical_gradient(&mut self, _: Rect, _: u32, _: u32, _: f32) {}
        fn fill_radial_gradient(&mut self, _: f32, _: f32, _: f32, _: u32, _: u32) {}
        fn draw_text(&mut self, _: Rect, _: &str, _: u32, _: bool) {}
        fn text_width(&self, t: &str) -> i32 {
            t.len() as i32 * 7
        }
    }

    #[test]
    fn every_icon_maps_both_ways() {
        let mut fl = HashSet::new();
        let mut icons = HashSet::new();
        for e in &ENTRIES {
            assert!(icons.insert(e.icon as u8), "{:?}", e.icon);
            assert!(fl.insert(e.fl_index));
            assert_eq!(icon_for(e.fl_index), e.icon);
            assert_eq!(fl_index_of(e.icon), e.fl_index);
            assert!(!e.name.is_empty());
        }
        assert_eq!(icons.len(), ALL_ICONS.len() - 1);
        assert!(!icons.contains(&(Icon::Tag as u8)));
        assert_eq!(ENTRIES[0].icon, Icon::None);
        assert_eq!(ENTRIES[0].fl_index, 0);
        assert_eq!(fl_index_of(Icon::Tag), 0);
    }

    #[test]
    fn fl_indices_map_to_the_closest_icon() {
        assert_eq!(icon_for(5), Icon::Kick);
        assert_eq!(icon_for(4), Icon::Snare);
        assert_eq!(icon_for(239), Icon::HiHat);
        assert_eq!(icon_for(20), Icon::Vocals);
        assert_eq!(icon_for(93), Icon::Sidechain);
        assert_eq!(icon_for(59), Icon::Number1);
        assert_eq!(icon_for(67), Icon::Number9);
        assert_eq!(icon_for(10), Icon::Flute);
        assert_eq!(icon_for(80), Icon::Cymbal);
        assert_eq!(icon_for(90), Icon::AcousticGuitar);
        assert_eq!(icon_for(74), Icon::Automation);
        assert_eq!(icon_for(200), Icon::Tag);
        assert_eq!(icon_for(0xFFFF), Icon::Tag);
        assert_eq!(icon_for(0), Icon::None);
        assert_eq!(icon_for(-3), Icon::None);
    }

    #[test]
    fn search_matches_word_starts() {
        let english = |s: &str| s.to_string();
        assert_eq!(search("", english).len(), ENTRIES.len());
        let hat = search("hat", english);
        assert_eq!(hat.len(), 1);
        assert_eq!(ENTRIES[hat[0]].icon, Icon::HiHat);
        let guitar = search("el gu", english);
        assert_eq!(guitar.len(), 1);
        assert_eq!(ENTRIES[guitar[0]].icon, Icon::ElectricGuitar);
        assert_eq!(search("GUITAR", english).len(), 2);
        assert!(search("zzz", english).is_empty());
        assert!(!matches("tar", "Guitar", ""));
        let portuguese = |s: &str| if s == "Kick" { "Bumbo".to_string() } else { s.to_string() };
        let bumbo = search("bum", portuguese);
        assert_eq!(bumbo.len(), 1);
        assert_eq!(ENTRIES[bumbo[0]].icon, Icon::Kick);
    }

    #[test]
    fn grid_layout_and_hit_testing() {
        let mut g = IconGrid::new(5, 10); // kick
        assert_eq!(g.current, Icon::Kick);
        assert_eq!(g.cell_bounds(0), Rect::new(6, 6, 30, 30));
        assert_eq!(g.cell_bounds(10), Rect::new(6, 36, 30, 30));
        assert_eq!(g.index_at(10, 10), 0);
        assert_eq!(g.index_at(5, 5), -1);
        g.mouse_move(10, 40);
        assert_eq!(g.hovered, 10);
        g.mouse_exit();
        assert_eq!(g.hovered, -1);
        let picked = g.mouse_up(10, 40);
        assert_eq!(picked, Some(ENTRIES[10].fl_index));
        assert_eq!(g.current, ENTRIES[10].icon);
        assert_eq!(g.mouse_up(5, 5), None);
        // a minimum of 4 columns
        assert_eq!(IconGrid::new(0, 1).columns, 4);
    }

    #[test]
    fn picker_search_and_enter() {
        let mut p = TrackIconPicker::new(5, 10);
        assert_eq!(p.shown_count(), ENTRIES.len());
        assert_eq!(p.shown_fl_index(0), 0);
        p.set_query("hat");
        assert_eq!(p.shown_count(), 1);
        assert_eq!(p.shown_fl_index(0), 239);
        assert_eq!(p.shown_fl_index(1), -1);
        assert!(!p.return_key(), "the dialog's OK still takes the key");
        assert_eq!(p.picked, 239);
        assert_eq!(p.grid.current, Icon::HiHat);
        p.set_query("zzz");
        assert!(!p.pick_first_shown());
        assert!(!p.return_key());
        p.pick(4);
        assert_eq!(p.picked, 4);
        assert_eq!(p.grid.current, Icon::Snare);
        p.pick(9999);
        assert_eq!(p.picked, 4, "an unknown FL index changes nothing");
        let (search, grid) = p.layout();
        assert_eq!(search, Rect::new(6, 0, p.width() - 12, SEARCH_HEIGHT));
        assert_eq!(grid.y, SEARCH_HEIGHT + GAP);
    }

    #[test]
    fn footer_names_the_hovered_or_current_icon() {
        let mut g = IconGrid::new(5, 10);
        assert_eq!(g.footer_text(), "Kick");
        g.mouse_move(10, 10);
        assert_eq!(g.footer_text(), "None");
        g.set_shown(vec![]);
        assert_eq!(g.footer_text(), "No icon matches");
    }

    #[test]
    fn grid_paints_through_the_host() {
        let g = IconGrid::new(5, 10);
        let mut host = Host;
        g.paint(&mut host, 0xffff0000, 0xff000000, 0xff222222, 0xffaaaaaa, 0xffffffff);
        let mut host = Host;
        g.paint(&mut host, 0xffff0000, 0xff000000, 0xff222222, 0xffaaaaaa, 0xffffffff);
        let _ = NullPaint; // the pure paint host needs the icon method too
    }
}
