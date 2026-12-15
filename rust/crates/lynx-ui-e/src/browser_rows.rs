//! Port of the row presentation helpers of `src/ui/BrowserComponent.cpp` (the anonymous namespace):
//! which files the Browser lists, a row's icon and hint, the Current-project sections and the
//! top-level folders' colours. JUCE drawing stays in the host.

use std::collections::BTreeSet;

use lynx_core::samplefiles::is_sample_extension;
use lynx_ui_b::browser::view::{listed, type_chosen, ContentFilter};

/// Extensions the ALL tab's file listing takes besides audio (`isListed` in the C++).
const LISTED_EXTENSIONS: &[&str] =
    &["mid", "midi", "lynx", "flp", "als", "flm", "fst", "sf2", "sf3", "sfz", "dwp", "dwb", "gig", "nki", "mod", "xm", "s3m", "it", "mmp", "mmpz"];

pub(crate) fn extension(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(dot) if dot + 1 < file_name.len() => file_name[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub(crate) fn has_extension(file_name: &str, list: &[&str]) -> bool {
    let ext = extension(file_name);
    !ext.is_empty() && list.contains(&ext.as_str())
}

/// `SampleLibrary::isSampleFile`: an audio file the sample library reads.
pub fn is_audio(file_name: &str) -> bool {
    is_sample_extension(&extension(file_name))
}

/// The Browser's ALL-tab file test: audio or one of the project / preset / instrument kinds it
/// opens (`isListed` in the C++).
pub fn is_listed(file_name: &str) -> bool {
    is_audio(file_name) || has_extension(file_name, LISTED_EXTENSIONS)
}

/// `BrowserComponent::lists`: a file the tab's / Live entry's filter lists and the user's
/// chosen file types keep; folders are always listed.
pub fn lists(file_name: &str, is_directory: bool, filter: ContentFilter, types: &BTreeSet<String>) -> bool {
    is_directory || (listed(file_name, filter) && type_chosen(file_name, types))
}

/// The row / entry icon (`Icon` in the C++), by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowIcon {
    Folder,
    AudioFile,
    PianoRoll,
    Project,
    Preset,
    File,
    Undo,
    Pattern,
    Mixer,
    Keyboard,
    Automate,
}

impl RowIcon {
    /// The name the host's icon set uses.
    pub fn name(self) -> &'static str {
        match self {
            RowIcon::Folder => "folder",
            RowIcon::AudioFile => "audioFile",
            RowIcon::PianoRoll => "pianoRoll",
            RowIcon::Project => "project",
            RowIcon::Preset => "preset",
            RowIcon::File => "file",
            RowIcon::Undo => "undo",
            RowIcon::Pattern => "pattern",
            RowIcon::Mixer => "mixer",
            RowIcon::Keyboard => "keyboard",
            RowIcon::Automate => "automate",
        }
    }
}

const MIDI_EXTENSIONS: &[&str] = &["mid", "midi"];
const PROJECT_EXTENSIONS: &[&str] = &["lynx", "flp", "als", "flm", "mmp", "mmpz"];
const PRESET_EXTENSIONS: &[&str] =
    &["fst", "sf2", "sf3", "sfz", "lynxpreset", "fxp", "fxb", "vstpreset", "adv", "adg", "dwp", "dwb", "gig", "nki"];

/// A file row's icon (`iconFor`): a folder wins, then audio, MIDI, projects, presets, else a file.
pub fn icon_for(file_name: &str, folder: bool) -> RowIcon {
    if folder {
        return RowIcon::Folder;
    }
    if is_audio(file_name) {
        return RowIcon::AudioFile;
    }
    if has_extension(file_name, MIDI_EXTENSIONS) {
        return RowIcon::PianoRoll;
    }
    if has_extension(file_name, PROJECT_EXTENSIONS) {
        return RowIcon::Project;
    }
    if has_extension(file_name, PRESET_EXTENSIONS) {
        return RowIcon::Preset;
    }
    RowIcon::File
}

/// The Current project's sections, in FL's order (`Category` + `categories` in the C++).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    History,
    Patterns,
    Effects,
    Generators,
    Automation,
    Initialized,
    Samples,
}

pub const CATEGORIES: [Category; 7] = [
    Category::History,
    Category::Patterns,
    Category::Effects,
    Category::Generators,
    Category::Automation,
    Category::Initialized,
    Category::Samples,
];

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Category::History => "History",
            Category::Patterns => "Patterns",
            Category::Effects => "Effects",
            Category::Generators => "Generators",
            Category::Automation => "Automation",
            Category::Initialized => "Initialized controls",
            Category::Samples => "Audio files",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Category::History => "Undo history of this project: [LMB] go back to that step",
            Category::Patterns => "Patterns of this project, in their colours",
            Category::Effects => "Effects in use, with the insert they sit on",
            Category::Generators => "Generators in use (the Channel Rack's channels), with the insert they play into",
            Category::Automation => "Automation clips of this project",
            Category::Initialized => {
                "Initialized controls: to be reset when the song starts (a control's menu > Init song with this position)"
            }
            Category::Samples => "Audio files used by this project (samples, audio clips), in the colour of the channel that plays them",
        }
    }

    pub fn icon(self) -> RowIcon {
        match self {
            Category::History => RowIcon::Undo,
            Category::Patterns => RowIcon::Pattern,
            Category::Effects => RowIcon::Mixer,
            Category::Generators => RowIcon::Keyboard,
            Category::Automation | Category::Initialized => RowIcon::Automate,
            Category::Samples => RowIcon::AudioFile,
        }
    }
}

/// Each top-level folder has its own colour (`rootColour`), as ARGB.
pub const ROOT_COLOURS: [u32; 9] = [
    0xff6ea8fe, 0xff3ddc84, 0xffe58fd0, 0xffb39ddb, 0xffb39ddb, 0xfff5b942, 0xff4cc9c0, 0xfff2a65a, 0xff9fb7d0,
];
const ROOT_COLOUR_DEFAULT: u32 = 0xff8fd18c;

pub fn root_colour(index: i32) -> u32 {
    if index >= 0 && (index as usize) < ROOT_COLOURS.len() {
        ROOT_COLOURS[index as usize]
    } else {
        ROOT_COLOUR_DEFAULT
    }
}

// --- colours ----------------------------------------------------------------------------------

fn channels(argb: u32) -> [f32; 3] {
    [(argb >> 16 & 0xff) as f32 / 255.0, (argb >> 8 & 0xff) as f32 / 255.0, (argb & 0xff) as f32 / 255.0]
}

fn to_argb(alpha: u32, [r, g, b]: [f32; 3]) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    alpha << 24 | c(r) << 16 | c(g) << 8 | c(b)
}

/// Hue (0..1), saturation and brightness, as `juce::Colour` reads them.
fn to_hsb(argb: u32) -> (f32, f32, f32) {
    let [r, g, b] = channels(argb);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    (hue, if max <= 0.0 { 0.0 } else { delta / max }, max)
}

fn from_hsb(alpha: u32, hue: f32, saturation: f32, brightness: f32) -> u32 {
    let h = hue.rem_euclid(1.0) * 6.0;
    let s = saturation.clamp(0.0, 1.0);
    let v = brightness.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    to_argb(alpha, [r + m, g + m, b + m])
}

/// A user / channel colour made readable as text and icons on the Browser's dark rows
/// (`readable`): 80% of the saturation, brightness raised 0.15 and clamped to 0.72..0.92.
pub fn readable(argb: u32) -> u32 {
    let alpha = argb >> 24;
    let (h, s, v) = to_hsb(argb);
    from_hsb(alpha, h, s * 0.8, (v + 0.15).clamp(0.72, 0.92))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_and_listed_files() {
        for name in ["kick.wav", "loop.AIFF", "x.flac", "a.ogg", "b.mp3", "c.wv", "d.speech", "e.ncw", "f.m4a", "g.aac"] {
            assert!(is_audio(name), "{name}");
            assert!(is_listed(name), "{name}");
        }
        for name in ["song.mid", "p.lynx", "x.flp", "s.als", "m.flm", "p.fst", "s.sf2", "s.sfz", "m.mod", "t.xm", "s.s3m", "i.it", "l.mmp", "l.mmpz"] {
            assert!(!is_audio(name), "{name}");
            assert!(is_listed(name), "{name}");
        }
        assert!(!is_listed("notes.txt"));
        assert!(!is_listed("noextension"));
        assert!(!is_listed("."));
        // the extension is the last dot's, any case
        assert!(is_listed("kick.WAV"));
        assert!(!is_listed("wav.txt"));
    }

    /// `BrowserComponent::lists` over `tests/Browser190vhTests.inc`'s single extension list:
    /// the filter and the chosen types both apply, a folder always passes.
    #[test]
    fn browser190vh_lists_applies_the_filter_and_the_chosen_types() {
        let none = BTreeSet::new();
        assert!(lists("kick.m4a", false, ContentFilter::Audio, &none));
        assert!(lists("kick.AAC", false, ContentFilter::All, &none));
        assert!(!lists("notes.txt", false, ContentFilter::All, &none));
        assert!(!lists("song.flp", false, ContentFilter::Audio, &none));
        assert!(lists("song.flp", false, ContentFilter::Projects, &none));
        // a chosen type list drops the rest (none chosen = every type)
        let wav: BTreeSet<String> = ["wav".to_string()].into();
        assert!(lists("kick.wav", false, ContentFilter::Audio, &wav));
        assert!(!lists("kick.m4a", false, ContentFilter::Audio, &wav));
        // folders stay, whatever their name and the filters say
        assert!(lists("Drums", true, ContentFilter::Projects, &wav));
        assert!(lists("notes.txt", true, ContentFilter::Audio, &wav));
    }

    #[test]
    fn row_icons_go_folder_audio_midi_project_preset_file() {
        assert_eq!(icon_for("anything.txt", true), RowIcon::Folder);
        assert_eq!(icon_for("kick.wav", false), RowIcon::AudioFile);
        assert_eq!(icon_for("song.mid", false), RowIcon::PianoRoll);
        assert_eq!(icon_for("song.MIDI", false), RowIcon::PianoRoll);
        assert_eq!(icon_for("p.lynx", false), RowIcon::Project);
        assert_eq!(icon_for("p.als", false), RowIcon::Project);
        assert_eq!(icon_for("p.mmpz", false), RowIcon::Project);
        assert_eq!(icon_for("p.fst", false), RowIcon::Preset);
        assert_eq!(icon_for("p.lynxpreset", false), RowIcon::Preset);
        assert_eq!(icon_for("p.nki", false), RowIcon::Preset);
        assert_eq!(icon_for("notes.txt", false), RowIcon::File);
        assert_eq!(icon_for("noextension", false), RowIcon::File);
        // audio wins over a preset extension
        assert_eq!(icon_for("sound.sfz.wav", false), RowIcon::AudioFile);
    }

    #[test]
    fn project_categories_are_in_fl_order() {
        assert_eq!(CATEGORIES.len(), 7);
        assert_eq!(CATEGORIES[0], Category::History);
        assert_eq!(CATEGORIES[6], Category::Samples);
        let names: Vec<&str> = CATEGORIES.iter().map(|c| c.name()).collect();
        assert_eq!(names, ["History", "Patterns", "Effects", "Generators", "Automation", "Initialized controls", "Audio files"]);
        for c in CATEGORIES {
            assert!(!c.hint().is_empty());
        }
        assert_eq!(Category::History.icon(), RowIcon::Undo);
        assert_eq!(Category::Patterns.icon(), RowIcon::Pattern);
        assert_eq!(Category::Effects.icon(), RowIcon::Mixer);
        assert_eq!(Category::Generators.icon(), RowIcon::Keyboard);
        assert_eq!(Category::Automation.icon(), RowIcon::Automate);
        assert_eq!(Category::Initialized.icon(), RowIcon::Automate);
        assert_eq!(Category::Samples.icon(), RowIcon::AudioFile);
    }

    #[test]
    fn root_colours_are_the_palette_then_a_default() {
        assert_eq!(root_colour(0), 0xff6ea8fe);
        assert_eq!(root_colour(8), 0xff9fb7d0);
        assert_eq!(root_colour(3), root_colour(4)); // two entries share a colour, as in the C++
        assert_eq!(root_colour(-1), ROOT_COLOUR_DEFAULT);
        assert_eq!(root_colour(9), ROOT_COLOUR_DEFAULT);
    }

    #[test]
    fn readable_lifts_brightness_and_lowers_saturation() {
        let dark = readable(0xff204060);
        let (h0, s0, v0) = to_hsb(0xff204060);
        let (h1, s1, v1) = to_hsb(dark);
        assert!((h0 - h1).abs() < 0.01);
        assert!((s1 - s0 * 0.8).abs() < 0.01);
        assert!((v1 - (v0 + 0.15).clamp(0.72, 0.92)).abs() < 0.01);
        // the alpha stays
        assert_eq!(dark >> 24, 0xff);
        // a bright colour is capped at 0.92 (a byte rounds a hair over)
        assert!(to_hsb(readable(0xffffffff)).2 <= 0.922);
        // a dark one is lifted to 0.72
        assert!(to_hsb(readable(0xff000000)).2 >= 0.719);
    }
}
