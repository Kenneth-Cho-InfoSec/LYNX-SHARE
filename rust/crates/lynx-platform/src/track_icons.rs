//! LYNX's icon catalog for channels, mixer inserts and Playlist tracks: FL's saved icon index mapped to LYNX's own
//! icon names, the picker's word search (English or the user's language) and its navigation. Port of the model of
//! `src/core/TrackIcons.h` and the picker logic of `src/ui/TrackIcons.cpp`; drawing the glyphs is host glue.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    None, Kick, Snare, HiHat, Cymbal, Clap, Percussion, Shaker, Tambourine, Cowbell, DrumMachine,
    AcousticGuitar, ElectricGuitar, Strings, Brass, Saxophone, Flute, Organ, Piano, Keyboard, Harp, Bell, TuningFork,
    Melody, Bass, Synth, SquareSynth, Pad, Pluck, Arpeggio, Wobble,
    Vocals, MaleVocals, FemaleVocals, Vocoder, Microphone,
    Sample, Loop, Audio, Notes, Steps, Automation, Nature, Film, Vinyl,
    Effect, Reverb, Equalizer, Compressor, Filter, Riser, Send, Bus, Master, Sidechain, Plugin, Knob, Midi, Headphones,
    Speaker,
    Number1, Number2, Number3, Number4, Number5, Number6, Number7, Number8, Number9,
    Smile, Fire, Cloud, Heart, Clock, Gear, Folder, Lock, Tag,
}

pub const ICON_COUNT: usize = Icon::Tag as usize + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub icon: Icon,
    /// The index LYNX saves for this icon (FL's glyph U+F400 + index).
    pub fl_index: i32,
    pub name: &'static str,
}

macro_rules! entries {
    ($(($icon:ident, $fl:expr, $name:expr)),* $(,)?) => {
        &[$(Entry { icon: Icon::$icon, fl_index: $fl, name: $name }),*]
    };
}

/// The picker's icons in its order (no `Tag`: that one only stands in for FL icons LYNX has no own one for).
pub const ENTRIES: &[Entry] = entries![
    (None, 0, "None"),
    (Kick, 5, "Kick"), (Snare, 4, "Snare"), (HiHat, 239, "Hi-hat"), (Cymbal, 6, "Cymbal"), (Clap, 132, "Clap"),
    (Percussion, 7, "Percussion"), (Shaker, 129, "Shaker"), (Tambourine, 128, "Tambourine"), (Cowbell, 121, "Cowbell"),
    (DrumMachine, 111, "Drum machine"),
    (AcousticGuitar, 1, "Acoustic guitar"), (ElectricGuitar, 2, "Electric guitar"), (Strings, 3, "Strings"),
    (Brass, 8, "Brass"), (Saxophone, 120, "Saxophone"), (Flute, 91, "Flute"), (Organ, 9, "Organ"), (Piano, 12, "Piano"),
    (Keyboard, 237, "Keyboard"), (Harp, 11, "Harp"), (Bell, 78, "Bell"), (TuningFork, 15, "Tuning fork"),
    (Melody, 13, "Melody"), (Bass, 14, "Bass"), (Synth, 16, "Synth"), (SquareSynth, 17, "Square synth"),
    (Pad, 86, "Pad"), (Pluck, 87, "Pluck"), (Arpeggio, 109, "Arpeggio"), (Wobble, 122, "Wobble"),
    (Vocals, 20, "Vocals"), (MaleVocals, 21, "Male vocals"), (FemaleVocals, 22, "Female vocals"),
    (Vocoder, 23, "Vocoder"), (Microphone, 30, "Microphone"),
    (Sample, 18, "Sample"), (Loop, 19, "Loop"), (Audio, 75, "Audio"), (Notes, 70, "Notes"), (Steps, 72, "Steps"),
    (Automation, 73, "Automation"), (Nature, 24, "Nature"), (Film, 25, "Film"), (Vinyl, 88, "Vinyl"),
    (Effect, 26, "Effect"), (Reverb, 119, "Reverb"), (Equalizer, 117, "EQ"), (Compressor, 82, "Compressor"),
    (Filter, 114, "Filter"), (Riser, 115, "Riser"), (Send, 118, "Send"), (Bus, 39, "Bus"), (Master, 116, "Master"),
    (Sidechain, 93, "Sidechain"), (Plugin, 27, "Plugin"), (Knob, 36, "Knob"), (Midi, 96, "MIDI"),
    (Headphones, 28, "Headphones"), (Speaker, 29, "Speaker"),
    (Number1, 59, "1"), (Number2, 60, "2"), (Number3, 61, "3"), (Number4, 62, "4"), (Number5, 63, "5"),
    (Number6, 64, "6"), (Number7, 65, "7"), (Number8, 66, "8"), (Number9, 67, "9"),
    (Smile, 97, "Smile"), (Fire, 126, "Fire"), (Cloud, 133, "Cloud"), (Heart, 43, "Good"), (Clock, 99, "Clock"),
    (Gear, 104, "Gear"), (Folder, 110, "Folder"), (Lock, 92, "Lock"),
];

/// The FL index LYNX saves for an icon (Tag and unknown: 0).
pub fn fl_index_of(icon: Icon) -> i32 {
    ENTRIES.iter().find(|e| e.icon == icon).map(|e| e.fl_index).unwrap_or(0)
}

pub fn name_of(icon: Icon) -> &'static str {
    ENTRIES.iter().find(|e| e.icon == icon).map(|e| e.name).unwrap_or("Other")
}

/// The LYNX icon shown for FL's index: its own icon, else the closest one, else `Tag` (0 and negatives: none).
pub fn icon_for(fl_index: i32) -> Icon {
    if fl_index <= 0 {
        return Icon::None;
    }
    if let Some(e) = ENTRIES.iter().find(|e| e.fl_index == fl_index) {
        return e.icon;
    }
    match fl_index {
        10 => Icon::Flute,
        31 => Icon::Send,
        32 => Icon::Vinyl,
        33 => Icon::Microphone,
        34 => Icon::Speaker,
        35 | 124 => Icon::Knob,
        38 => Icon::Film,
        44 => Icon::Tag,
        46..=58 => Icon::Speaker,
        68 | 69 => Icon::Bus,
        71 | 100 => Icon::Notes,
        74 => Icon::Automation,
        79 | 81 | 89 => Icon::Bell,
        80 => Icon::Cymbal,
        83 | 85 | 127 => Icon::Synth,
        84 => Icon::Filter,
        90 => Icon::AcousticGuitar,
        94 | 125 => Icon::Plugin,
        95 => Icon::Gear,
        103 => Icon::Loop,
        106 | 113 | 130 => Icon::Folder,
        107 => Icon::Sidechain,
        112 => Icon::Flute,
        123 => Icon::DrumMachine,
        131 => Icon::Clap,
        240 => Icon::Clock,
        _ => Icon::Tag,
    }
}

fn lower(c: u8) -> u8 {
    c.to_ascii_lowercase()
}

/// Whether `word` starts a word of `text` (a word starts at the text's start or after a space, '-', '(' or '/').
pub fn starts_words(text: &str, word: &str) -> bool {
    let t = text.as_bytes();
    let w = word.as_bytes();
    if w.is_empty() {
        return true;
    }
    for i in 0..=t.len().saturating_sub(w.len()) {
        let at_start = i == 0 || matches!(t[i - 1], b' ' | b'-' | b'(' | b'/');
        if !at_start {
            continue;
        }
        if w.iter().enumerate().all(|(k, c)| lower(t[i + k]) == lower(*c)) {
            return true;
        }
    }
    false
}

/// Every word of the query starts a word of the English name or of the translated one (empty: matches).
pub fn matches(query: &str, english: &str, translated: &str) -> bool {
    let mut any = false;
    for word in query.split(' ').filter(|w| !w.is_empty()) {
        any = true;
        if !starts_words(english, word) && (translated.is_empty() || !starts_words(translated, word)) {
            return false;
        }
    }
    any || query.trim_matches(' ').is_empty()
}

/// The entries a query matches, as indices into [`ENTRIES`].
pub fn search(query: &str, translate: impl Fn(&str) -> String) -> Vec<usize> {
    ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, e)| matches(query, e.name, &translate(e.name)))
        .map(|(i, _)| i)
        .collect()
}

/// The picker: the shown entries, the current one and the picked FL index.
#[derive(Clone, Debug)]
pub struct Picker {
    pub shown: Vec<usize>,
    pub selected: usize,
    pub picked_fl_index: i32,
    pub columns: i32,
}

impl Picker {
    pub fn new(current_fl_index: i32, columns: i32) -> Self {
        Self { shown: (0..ENTRIES.len()).collect(), selected: 0, picked_fl_index: current_fl_index, columns: columns.max(1) }
    }

    pub fn set_query(&mut self, query: &str, translate: impl Fn(&str) -> String) {
        self.shown = search(query, translate);
        self.selected = 0;
    }

    pub fn shown_count(&self) -> usize {
        self.shown.len()
    }

    /// FL's index of the k-th shown icon (-1 past the end).
    pub fn shown_fl_index(&self, k: i32) -> i32 {
        if k >= 0 && (k as usize) < self.shown.len() {
            ENTRIES[self.shown[k as usize]].fl_index
        } else {
            -1
        }
    }

    /// Picks the first shown icon (Enter in the search box).
    pub fn pick_first_shown(&mut self) -> bool {
        let Some(&first) = self.shown.first() else {
            return false;
        };
        self.pick_entry(first);
        true
    }

    /// Picks the icon with FL's index, wherever it is shown.
    pub fn pick(&mut self, fl_index: i32) {
        if let Some(i) = ENTRIES.iter().position(|e| e.fl_index == fl_index) {
            self.pick_entry(i);
        }
    }

    pub fn pick_entry(&mut self, entry: usize) {
        if entry < ENTRIES.len() {
            self.picked_fl_index = ENTRIES[entry].fl_index;
        }
    }

    /// The grid's row / column of an entry index.
    pub fn cell_of(&self, entry: usize) -> (i32, i32) {
        let c = self.columns.max(1);
        (entry as i32 / c, entry as i32 % c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fl_indices_map_to_lynx_icons() {
        // tests/Mixer168hTests.inc: mixer168h_track_icons_map_fl_indices
        // every LYNX icon but `Tag` is in the picker once, with a distinct FL index
        let mut fl_seen = std::collections::HashSet::new();
        let mut icon_seen = std::collections::HashSet::new();
        for e in ENTRIES {
            assert!(icon_seen.insert(e.icon as usize));
            assert!(fl_seen.insert(e.fl_index));
            assert_eq!(icon_for(e.fl_index), e.icon); // what LYNX saves reads back as the same icon
            assert_eq!(fl_index_of(e.icon), e.fl_index);
            assert!(!e.name.is_empty());
        }
        assert_eq!(icon_seen.len(), ICON_COUNT - 1);
        assert!(!icon_seen.contains(&(Icon::Tag as usize)));
        assert_eq!(ENTRIES[0].icon, Icon::None);
        assert_eq!(ENTRIES[0].fl_index, 0);

        // FL's glyph names (U+F400 + index) against the demo projects' names
        assert_eq!(icon_for(5), Icon::Kick);
        assert_eq!(icon_for(4), Icon::Snare);
        assert_eq!(icon_for(239), Icon::HiHat);
        assert_eq!(icon_for(6), Icon::Cymbal);
        assert_eq!(icon_for(20), Icon::Vocals);
        assert_eq!(icon_for(3), Icon::Strings);
        assert_eq!(icon_for(14), Icon::Bass);
        assert_eq!(icon_for(12), Icon::Piano);
        assert_eq!(icon_for(93), Icon::Sidechain);
        assert_eq!(icon_for(116), Icon::Master);
        assert_eq!(icon_for(119), Icon::Reverb);
        assert_eq!(icon_for(132), Icon::Clap);
        assert_eq!(icon_for(59), Icon::Number1);
        assert_eq!(icon_for(67), Icon::Number9);
        // FL icons LYNX has no own one for: the closest, else a label; 0 / negative: none
        assert_eq!(icon_for(10), Icon::Flute);
        assert_eq!(icon_for(80), Icon::Cymbal);
        assert_eq!(icon_for(90), Icon::AcousticGuitar);
        assert_eq!(icon_for(74), Icon::Automation);
        assert_eq!(icon_for(200), Icon::Tag);
        assert_eq!(icon_for(0xFFFF), Icon::Tag);
        assert_eq!(icon_for(0), Icon::None);
        assert_eq!(icon_for(-3), Icon::None);
        assert_eq!(fl_index_of(Icon::Tag), 0);
        assert_eq!(icon_for(31), Icon::Send); // a near icon
        assert_eq!(icon_for(50), Icon::Speaker);
        assert_eq!(icon_for(9999), Icon::Tag);
        assert_eq!(name_of(Icon::HiHat), "Hi-hat");
        assert_eq!(name_of(Icon::Tag), "Other");
    }

    #[test]
    fn the_search_matches_word_starts() {
        assert!(matches("", "anything", ""));
        assert!(matches("  ", "anything", ""));
        assert!(matches("hat", "Hi-hat", ""));
        assert!(matches("hi hat", "Hi-hat", ""));
        assert!(matches("el gu", "Electric guitar", ""));
        assert!(!matches("ectric", "Electric guitar", ""));
        assert!(matches("guit", "Electric guitar", "Gitarre elektrisch"));
        assert!(matches("elek", "Electric guitar", "Gitarre elektrisch"));
        assert!(matches("guit elek", "Electric guitar", "Gitarre elektrisch")); // each word may match either name
        // every word must match: "hat" does not start a word of "Kick"
        assert!(!matches("kick hat", "Kick", ""));
        let found = search("hat", |_| String::new());
        assert_eq!(found, vec![ENTRIES.iter().position(|e| e.icon == Icon::HiHat).unwrap()]);
    }

    #[test]
    fn the_picker_filters_and_picks() {
        let mut p = Picker::new(0, 10);
        assert_eq!(p.shown_count(), ENTRIES.len());
        p.set_query("synth", |_| String::new());
        let names: Vec<_> = p.shown.iter().map(|i| ENTRIES[*i].name).collect();
        assert!(names.contains(&"Synth") && names.contains(&"Square synth"));
        assert!(names.iter().all(|n| matches("synth", n, "")));
        assert!(p.pick_first_shown());
        assert_eq!(p.picked_fl_index, 16); // Synth
        p.set_query("nothing", |_| String::new());
        assert!(!p.pick_first_shown());
        assert_eq!(p.shown_fl_index(0), -1);
        p.set_query("", |_| String::new());
        p.pick(239);
        assert_eq!(p.picked_fl_index, 239);
        p.pick(123456);
        assert_eq!(p.picked_fl_index, 239); // unchanged
        assert_eq!(p.cell_of(11), (1, 1));
        assert_eq!(p.cell_of(10), (1, 0));
    }
}
