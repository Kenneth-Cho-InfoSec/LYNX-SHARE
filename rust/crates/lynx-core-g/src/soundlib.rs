//! The Simple workflow's sound picker list. Port of `core/SoundLibrary.{h,cpp}`
//! (round 190bu / 190dg): LYNX's own sounds (built-in synth presets and engine banks), the
//! user's SoundFont presets and the installed instrument plugins, by category then name.
//! Picking a sound puts its instrument and settings on a channel and leaves the channel's
//! own settings (name, level, pan, insert, colour, arpeggiator...) alone.

use std::cmp::Ordering;

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;
use lynx_plugin_d::{preset_cycle, synth_presets};

use crate::soundfont_index::{self, IndexedFont};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum Category {
    Keys,
    Bass,
    Lead,
    Pad,
    Pluck,
    Synths,
    Bells,
    Organ,
    Strings,
    Brass,
    Voices,
    Guitar,
    Drums,
    Effects,
    Count,
}

pub fn category_name(c: Category) -> &'static str {
    match c {
        Category::Keys => "Keys",
        Category::Bass => "Bass",
        Category::Lead => "Lead",
        Category::Pad => "Pad",
        Category::Pluck => "Pluck",
        Category::Synths => "Synths and samplers",
        Category::Bells => "Bells",
        Category::Organ => "Organ",
        Category::Strings => "Strings",
        Category::Brass => "Brass and winds",
        Category::Voices => "Voices",
        Category::Guitar => "Guitar",
        Category::Drums => "Drums and 808",
        Category::Effects => "Effects",
        Category::Count => "",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Synth,
    Bank,
    SoundFont,
    Plugin,
}

#[derive(Clone, Debug)]
pub struct Sound {
    /// "Deep Sub"; preset names are shown as they are
    pub name: String,
    pub category: Category,
    pub source: Source,
    pub kind: InstrumentKind,
    /// synth: the preset in `synth_presets()`; bank: the preset in `bank_of(kind)`
    pub index: i32,
    /// soundFont: the file and its preset
    pub font_path: String,
    pub bank: i32,
    pub program: i32,
    /// plugin: the plugin host's identifier
    pub plugin_id: String,
    /// what it is made with, for the list's second column ("LYNX synth", the font's name)
    pub origin: String,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            name: String::new(),
            category: Category::Keys,
            source: Source::Synth,
            kind: InstrumentKind::Synth,
            index: 0,
            font_path: String::new(),
            bank: 0,
            program: 0,
            plugin_id: String::new(),
            origin: String::new(),
        }
    }
}

/// The C++ `operator==`: the sound's identity, not its display text.
impl PartialEq for Sound {
    fn eq(&self, o: &Self) -> bool {
        self.source == o.source
            && self.kind == o.kind
            && self.index == o.index
            && self.font_path == o.font_path
            && self.bank == o.bank
            && self.program == o.program
            && self.plugin_id == o.plugin_id
    }
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn has(text: &str, word: &str) -> bool {
    text.contains(word)
}

/// The engine's name for the list's second column, as the Channel rack's menus name it.
/// The named engines are `natives::instrumentEngines()` (`core/NativeEngines.cpp`).
fn engine_name(kind: InstrumentKind) -> String {
    if kind == InstrumentKind::Synth {
        return "LYNX synth".to_owned();
    }
    let named = match kind {
        InstrumentKind::Threeosc => "3x Osc",
        InstrumentKind::Sytrus => "Sytrus",
        InstrumentKind::Harmor => "Harmor",
        InstrumentKind::Harmless => "Harmless",
        InstrumentKind::Gms => "GMS",
        InstrumentKind::Morphine => "Morphine",
        InstrumentKind::Ogun => "Ogun",
        InstrumentKind::Autogun => "Autogun",
        InstrumentKind::Toxic => "Toxic Biohazard",
        InstrumentKind::Poizone => "PoiZone",
        InstrumentKind::Sakura => "Sakura",
        InstrumentKind::Kepler => "Kepler",
        InstrumentKind::KeplerExo => "Kepler Exo",
        InstrumentKind::Transistorbass => "Transistor Bass",
        InstrumentKind::Boobass => "BooBass",
        InstrumentKind::Simsynth => "SimSynth",
        InstrumentKind::Minisynth => "MiniSynth",
        InstrumentKind::PocketSuperSaw => "Pocket SuperSaw",
        InstrumentKind::Tetra => "Tetra",
        InstrumentKind::Helix => "Helix",
        InstrumentKind::Braid => "Braid",
        InstrumentKind::LynxModel => "LYNX Model",
        InstrumentKind::Dx10 => "Fruity DX10",
        InstrumentKind::Plucked => "Plucked!",
        InstrumentKind::Sawer => "Sawer",
        InstrumentKind::Beepmap => "BeepMap",
        InstrumentKind::Flkeys => "FL Keys",
        InstrumentKind::Slayer => "FL Slayer",
        InstrumentKind::Granulizer => "Fruity Granulizer",
        InstrumentKind::Wavetraveller => "Wave Traveller",
        InstrumentKind::Fruityslicer => "Fruity Slicer",
        InstrumentKind::Slicex => "Slicex",
        InstrumentKind::Drumaxx => "Drumaxx",
        InstrumentKind::Drumsynth => "Fruity DrumSynth Live",
        InstrumentKind::Drumpad => "Drumpad",
        InstrumentKind::Fpc => "FPC",
        InstrumentKind::Directwave => "DirectWave",
        InstrumentKind::Fruitkick => "Fruit Kick",
        InstrumentKind::Bassdrum => "BassDrum",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    match kind {
        InstrumentKind::Drumsynth => "Fruity DrumSynth Live".to_owned(),
        InstrumentKind::Kick => "LYNX Kick".to_owned(),
        InstrumentKind::Snare => "LYNX Snare".to_owned(),
        InstrumentKind::Clap => "LYNX Clap".to_owned(),
        InstrumentKind::Hat => "LYNX Hat".to_owned(),
        _ => "LYNX".to_owned(),
    }
}

fn drum_kind(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Fruitkick
            | InstrumentKind::Drumpad
            | InstrumentKind::Drumaxx
            | InstrumentKind::Drumsynth
            | InstrumentKind::Kick
            | InstrumentKind::Snare
            | InstrumentKind::Clap
            | InstrumentKind::Hat
    )
}

fn sort_sounds(list: &mut [Sound]) {
    list.sort_by(|a, b| {
        a.category.cmp(&b.category).then_with(|| {
            let c = preset_cycle::compare_natural(&a.name, &b.name);
            if c != 0 {
                return if c < 0 { Ordering::Less } else { Ordering::Greater };
            }
            match preset_cycle::compare_natural(&a.origin, &b.origin) {
                c if c < 0 => Ordering::Less,
                c if c > 0 => Ordering::Greater,
                _ => Ordering::Equal,
            }
        })
    });
}

/// The category of a preset from its bank category / General MIDI family ("Bass", "Synth pad",
/// "Drums"...), refined by words in its name and tags ("808" and "kick" are drums, "choir" is a
/// voice, "bell" a bell...). Words in the name win over the family.
pub fn category_for(family: &str, name: &str, tags: &[String]) -> Category {
    let f = lower(family);
    let mut words = lower(name);
    for t in tags {
        words.push(' ');
        words.push_str(&lower(t));
    }

    // a whole word or a word's start ("bell" in "bells", not "tom" in "atom")
    let word_at = |w: &str| {
        let b = words.as_bytes();
        let mut from = 0usize;
        while let Some(rel) = words[from..].find(w) {
            let at = from + rel;
            if at == 0 || !b[at - 1].is_ascii_alphabetic() {
                return true;
            }
            from = at + 1;
        }
        false
    };

    const BY_WORD: &[(&str, Category)] = &[
        ("808", Category::Drums),
        ("909", Category::Drums),
        ("kick", Category::Drums),
        ("snare", Category::Drums),
        ("hihat", Category::Drums),
        ("hi-hat", Category::Drums),
        ("clap", Category::Drums),
        ("tom", Category::Drums),
        ("cymbal", Category::Drums),
        ("drum", Category::Drums),
        ("perc", Category::Drums),
        ("choir", Category::Voices),
        ("vox", Category::Voices),
        ("voice", Category::Voices),
        ("vocal", Category::Voices),
        ("organ", Category::Organ),
        ("bell", Category::Bells),
        ("chime", Category::Bells),
        ("glock", Category::Bells),
        ("marimba", Category::Bells),
        ("vibra", Category::Bells),
        ("xylo", Category::Bells),
        ("celesta", Category::Bells),
        ("kalimba", Category::Bells),
        ("string", Category::Strings),
        ("violin", Category::Strings),
        ("cello", Category::Strings),
        ("viola", Category::Strings),
        ("harp", Category::Strings),
        ("brass", Category::Brass),
        ("trumpet", Category::Brass),
        ("trombone", Category::Brass),
        ("horn", Category::Brass),
        ("sax", Category::Brass),
        ("flute", Category::Brass),
        ("clarinet", Category::Brass),
        ("oboe", Category::Brass),
        ("guitar", Category::Guitar),
        ("gtr", Category::Guitar),
        ("banjo", Category::Guitar),
        ("sitar", Category::Guitar),
        ("koto", Category::Guitar),
    ];
    for (word, category) in BY_WORD.iter().copied() {
        if word_at(word) {
            return category;
        }
    }

    const BY_FAMILY: &[(&str, Category)] = &[
        ("drum", Category::Drums),
        ("percussive", Category::Drums),
        ("bass", Category::Bass),
        ("lead", Category::Lead),
        ("arp", Category::Lead),
        ("pad", Category::Pad),
        ("chord", Category::Pad),
        ("pluck", Category::Pluck),
        ("chromatic", Category::Bells),
        ("organ", Category::Organ),
        ("string", Category::Strings),
        ("ensemble", Category::Strings),
        ("brass", Category::Brass),
        ("reed", Category::Brass),
        ("pipe", Category::Brass),
        ("guitar", Category::Guitar),
        ("ethnic", Category::Guitar),
        ("fx", Category::Effects),
        ("effect", Category::Effects),
        ("texture", Category::Effects),
        ("stretch", Category::Effects),
        ("rhythm", Category::Effects),
        ("piano", Category::Keys),
        ("keys", Category::Keys),
    ];
    for (word, category) in BY_FAMILY.iter().copied() {
        if has(&f, word) {
            return category;
        }
    }
    if word_at("bass") || word_at("sub") {
        return Category::Bass;
    }
    if word_at("lead") {
        return Category::Lead;
    }
    if word_at("pad") {
        return Category::Pad;
    }
    if word_at("pluck") {
        return Category::Pluck;
    }
    if word_at("noise") || word_at("riser") || word_at("fx") {
        return Category::Effects;
    }
    Category::Keys
}

/// LYNX's own sounds, by category then name ("Init" presets are left out: they are starting
/// points, not sounds). The C++ builds this once (`static`); here it is rebuilt per call
/// because the bank registry is run-time (see `lynx_platform::lynx_banks`).
pub fn built_in() -> Vec<Sound> {
    let mut out = Vec::new();
    let presets = synth_presets::synth_presets();
    for (i, (name, _)) in presets.iter().enumerate() {
        let mut s = Sound::default();
        s.name = if i == 0 { "Simple saw".to_owned() } else { (*name).to_owned() };
        s.category = if i == 0 { Category::Lead } else { category_for("", name, &[]) };
        s.source = Source::Synth;
        s.kind = InstrumentKind::Synth;
        s.index = i as i32;
        s.origin = engine_name(InstrumentKind::Synth);
        out.push(s);
    }
    for kind in lynx_banks::kinds_with_banks() {
        if kind == InstrumentKind::Granulizer {
            continue; // it plays a sample of the user's: nothing to hear without one
        }
        let Some(bank) = lynx_banks::bank_of(kind) else { continue };
        for (i, preset) in bank.iter().enumerate() {
            // (the C++ also skips a preset with no `apply`; the Rust registry's presets always carry one)
            if lower(&preset.category) == "init" {
                continue;
            }
            let mut s = Sound::default();
            s.name = preset.name.clone();
            s.category = if drum_kind(kind) {
                Category::Drums
            } else {
                category_for(&preset.category, &preset.name, &preset.tags)
            };
            s.source = Source::Bank;
            s.kind = kind;
            s.index = i as i32;
            s.origin = engine_name(kind);
            out.push(s);
        }
    }
    sort_sounds(&mut out);
    out
}

/// The presets of the user's SoundFont files, by category then name.
pub fn from_fonts(fonts: &[IndexedFont]) -> Vec<Sound> {
    let mut out = Vec::new();
    for font in fonts {
        for p in &font.presets {
            let mut s = Sound::default();
            s.name = if p.name.is_empty() { font.name.clone() } else { p.name.clone() };
            s.category = category_for(soundfont_index::category(p.bank, p.program, &p.name), &p.name, &[]);
            s.source = Source::SoundFont;
            s.kind = InstrumentKind::Soundfont;
            s.font_path = font.path.clone();
            s.bank = p.bank;
            s.program = p.program;
            s.origin = font.name.clone();
            out.push(s);
        }
    }
    sort_sounds(&mut out);
    out
}

/// An installed instrument plugin as the plugin host lists it.
#[derive(Clone, Debug, Default)]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub format: String,
    /// the plugin's own category ("Instrument|Synth", "Instrument|Drum", "Synth"...; may be empty)
    pub category: String,
}

/// The category of an installed instrument: words in its name first ("808", "Piano", "Strings"...),
/// then its own category (Drum, Piano, Organ...), else Synths and samplers.
pub fn plugin_category(category: &str, name: &str) -> Category {
    let by_name = category_for("", name, &[]);
    let n = lower(name);
    let name_says = by_name != Category::Keys
        || has(&n, "piano")
        || has(&n, "keys")
        || has(&n, "rhodes")
        || has(&n, "wurli");
    if name_says {
        return by_name;
    }
    let c = lower(category);
    if has(&c, "drum") || has(&c, "percussion") {
        return Category::Drums;
    }
    if has(&c, "piano") || has(&c, "keys") {
        return Category::Keys;
    }
    if has(&c, "organ") {
        return Category::Organ;
    }
    if has(&c, "string") {
        return Category::Strings;
    }
    if has(&c, "bass") {
        return Category::Bass;
    }
    Category::Synths
}

/// The installed instrument plugins as sounds (one each, named as the plugin, the vendor and
/// format in the second column), by category then name.
pub fn from_plugins(plugins: &[InstalledPlugin]) -> Vec<Sound> {
    let mut out = Vec::new();
    for p in plugins {
        if p.id.is_empty() {
            continue;
        }
        let mut s = Sound::default();
        s.name = if p.name.is_empty() { p.id.clone() } else { p.name.clone() };
        s.category = plugin_category(&p.category, &s.name);
        s.source = Source::Plugin;
        s.kind = InstrumentKind::Plugin;
        s.plugin_id = p.id.clone();
        s.origin = if p.vendor.is_empty() {
            p.format.clone()
        } else if p.format.is_empty() {
            p.vendor.clone()
        } else {
            format!("{} \u{00b7} {}", p.vendor, p.format)
        };
        out.push(s);
    }
    sort_sounds(&mut out);
    out
}

/// The indices of the sounds of `list` in `category` whose name or origin holds every word of
/// `query` (case-insensitive; "" = all of the category), in list order.
pub fn filter(list: &[Sound], category: Category, query: &str) -> Vec<i32> {
    let words: Vec<String> = lower(query).split_whitespace().map(str::to_owned).collect();
    let mut out = Vec::new();
    for (i, s) in list.iter().enumerate() {
        if s.category != category {
            continue;
        }
        let text = lower(&format!("{} {}", s.name, s.origin));
        if words.iter().all(|w| text.contains(w.as_str())) {
            out.push(i as i32);
        }
    }
    out
}

/// `sf::makeChannel` (`core/SoundFont.cpp`): a new LYNX Soundfont channel.
fn soundfont_channel(font_path: &str, bank: i32, program: i32) -> ChannelDef {
    use lynx_core_i::soundfont_params::{default_params, P_BANK, P_PROGRAM};
    let mut c = ChannelDef::default();
    c.name = "LYNX Soundfont".to_owned();
    c.instrument = InstrumentKind::Soundfont;
    c.sample_path = font_path.to_owned();
    let mut params = default_params().to_vec();
    params[P_BANK] = bank.clamp(0, 128) as f32;
    params[P_PROGRAM] = program.clamp(0, 127) as f32;
    c.model_params = params;
    c
}

/// A new channel that plays the sound (named after it). None when it can't be built (a bad index).
pub fn channel_for(sound: &Sound) -> Option<ChannelDef> {
    match sound.source {
        Source::Synth => {
            let presets = synth_presets::synth_presets();
            let preset = presets.get(usize::try_from(sound.index).ok()?)?;
            let mut def = ChannelDef::default();
            def.instrument = InstrumentKind::Synth;
            def.synth = preset.1.clone();
            def.name = sound.name.clone();
            Some(def)
        }
        Source::Bank => {
            let mut def = ChannelDef::default();
            def.instrument = sound.kind;
            let mut out = lynx_banks::with_preset(&def, sound.index)?;
            out.name = sound.name.clone();
            Some(out)
        }
        Source::SoundFont => {
            if sound.font_path.is_empty() {
                return None;
            }
            let mut def = soundfont_channel(&sound.font_path, sound.bank, sound.program);
            def.name = sound.name.clone();
            Some(def)
        }
        Source::Plugin => {
            if sound.plugin_id.is_empty() {
                return None;
            }
            let mut def = ChannelDef::default();
            def.name = sound.name.clone();
            def.instrument = InstrumentKind::Plugin;
            def.plugin.id = sound.plugin_id.clone();
            def.plugin.name = sound.name.clone();
            Some(def)
        }
    }
}

/// `current` playing the sound instead of its own: the instrument and its settings from the
/// sound, everything else (name, level, pan, insert, colour, group, arpeggiator, Misc tab,
/// key labels) kept.
pub fn with_sound(current: &ChannelDef, sound: &Sound) -> Option<ChannelDef> {
    let fresh = channel_for(sound)?;
    let mut out = current.clone();
    out.instrument = fresh.instrument;
    out.sample_path = fresh.sample_path;
    out.zones = fresh.zones;
    out.plugin = fresh.plugin;
    out.controller_state = fresh.controller_state;
    out.model_params = fresh.model_params;
    out.plugin_state = fresh.plugin_state;
    out.sampler = fresh.sampler;
    out.synth = fresh.synth;
    out.patcher = fresh.patcher;
    Some(out)
}

/// Whether two channels play the same sound (the instrument and its settings; not the
/// channel's own settings) - the fields `with_sound` takes from a sound.
pub fn same_sound(a: &ChannelDef, b: &ChannelDef) -> bool {
    a.instrument == b.instrument
        && a.sample_path == b.sample_path
        && a.model_params == b.model_params
        && a.plugin_state == b.plugin_state
        && a.synth == b.synth
        && a.sampler == b.sampler
        && a.zones == b.zones
        && a.plugin == b.plugin
        && a.controller_state == b.controller_state
        && a.patcher == b.patcher
}

/// The sound of `list` that `channel` plays now (-1: none of them, e.g. edited by hand or
/// another instrument).
pub fn find(list: &[Sound], channel: &ChannelDef) -> i32 {
    for (i, s) in list.iter().enumerate() {
        if s.kind != channel.instrument {
            continue;
        }
        if s.source == Source::SoundFont && s.font_path != channel.sample_path {
            continue;
        }
        if s.source == Source::Plugin {
            if channel.plugin.id == s.plugin_id {
                return i as i32;
            }
            continue;
        }
        if let Some(c) = channel_for(s) {
            if same_sound(&c, channel) {
                return i as i32;
            }
        }
    }
    -1
}

/// The previous / next sound of the same category in `list` from position `current`
/// (wrapping); with current < 0 the first (delta > 0) or last sound of `fallback`.
/// -1 for an empty category.
pub fn step(list: &[Sound], current: i32, delta: i32, fallback: Category) -> i32 {
    let category = if current >= 0 && (current as usize) < list.len() {
        list[current as usize].category
    } else {
        fallback
    };
    let same = filter(list, category, "");
    if same.is_empty() {
        return -1;
    }
    let at = same.iter().position(|&i| i == current).map(|p| p as i32).unwrap_or(-1);
    same[preset_cycle::step(at, delta, same.len() as i32) as usize]
}

/// The notes an audition of the sound plays, one after the other: a chord's notes, low notes
/// for a bass, a kit's kick, snare and hat, one hit for a single drum.
pub fn audition_keys(sound: &Sound) -> Vec<i32> {
    if sound.category == Category::Drums {
        let kit = sound.source == Source::SoundFont
            || matches!(sound.kind, InstrumentKind::Drumaxx | InstrumentKind::Drumsynth);
        return if kit { vec![36, 38, 42, 36] } else { vec![60] };
    }
    if sound.category == Category::Bass {
        return vec![36, 43, 48];
    }
    vec![60, 64, 67]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The bank registry is process-wide; the tests that touch it serialise on this.
    static BANK_LOCK: Mutex<()> = Mutex::new(());

    const ALL: [Category; 14] = [
        Category::Keys,
        Category::Bass,
        Category::Lead,
        Category::Pad,
        Category::Pluck,
        Category::Synths,
        Category::Bells,
        Category::Organ,
        Category::Strings,
        Category::Brass,
        Category::Voices,
        Category::Guitar,
        Category::Drums,
        Category::Effects,
    ];

    fn mine() -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Synth;
        c.name = "My track".to_owned();
        c.volume = 0.42;
        c.pan = -0.25;
        c.mixer_track = 7;
        c.colour = 0xff112233;
        c
    }

    fn test_bank() -> Vec<lynx_banks::Preset> {
        vec![
            lynx_banks::Preset::new("Init", "Init", vec![], |c| c.volume = 0.5),
            lynx_banks::Preset::new("Deep Drum", "Drums", vec!["thump".into()], |c| c.model_params = vec![3.0]),
            lynx_banks::Preset::new("Warm Pad", "Pad", vec![], |c| c.model_params = vec![4.0]),
        ]
    }

    /// Tests from `tests/SimpleFx190buTests.inc` (`simplefx190bu_sound_library`), minus the
    /// audio-render audition, plus the bank-free parts of the plugin test's list laws.
    #[test]
    fn categories_and_builtin_list() {
        let _hold = BANK_LOCK.lock().unwrap();
        for cat in ALL {
            assert!(category_name(cat).len() > 2, "{cat:?}");
        }
        assert_eq!(category_for("Bass", "Deep Sub", &[]), Category::Bass);
        assert_eq!(category_for("", "808 Kick", &[]), Category::Drums);
        assert_eq!(category_for("Pad", "Warm Choir", &[]), Category::Voices);
        assert_eq!(category_for("Synth pad", "Slow Sweep", &[]), Category::Pad);
        assert_eq!(category_for("", "Church Organ", &[]), Category::Organ);
        assert_eq!(category_for("", "Glass Bell", &[]), Category::Bells);
        assert_eq!(category_for("", "Grand Piano", &[]), Category::Keys);
        // a word's start only: "tom" inside "atom" is no drum
        assert_eq!(category_for("", "Atom", &[]), Category::Keys);
        assert_eq!(category_for("", "Plain", &["kick".into()]), Category::Drums);
        assert_eq!(category_for("Percussive", "Loop", &[]), Category::Drums);
        assert_eq!(category_for("", "Soft Pluck", &[]), Category::Pluck);
        assert_eq!(category_for("", "Noise Riser", &[]), Category::Effects);

        lynx_banks::register_bank(InstrumentKind::Sytrus, Some(test_bank));
        lynx_banks::register_bank(InstrumentKind::Granulizer, Some(test_bank));
        let list = built_in();

        // 9 synth presets + 2 bank sounds (Init skipped, the Granulizer bank skipped whole)
        assert_eq!(list.len(), 11);
        assert!(list.iter().all(|s| !s.name.is_empty() && !s.origin.is_empty() && s.source != Source::SoundFont));
        assert!(list.iter().all(|s| s.source != Source::Bank || s.kind == InstrumentKind::Sytrus));

        let mut categories_used = 0;
        for cat in ALL {
            let rows = filter(&list, cat, "");
            if !rows.is_empty() {
                categories_used += 1;
            }
            assert!(rows.windows(2).all(|w| w[0] < w[1]));
            for &r in &rows {
                assert_eq!(list[r as usize].category, cat);
            }
        }
        assert!(categories_used >= 6);
        // by category, then by name
        assert!(list.windows(2).all(|w| (w[0].category as i32) <= (w[1].category as i32)));

        let mine = mine();
        for (i, s) in list.iter().enumerate() {
            let def = channel_for(s).unwrap_or_else(|| panic!("no channel for {}", s.name));
            assert_eq!((def.instrument, def.name.as_str()), (s.kind, s.name.as_str()));
            let swapped = with_sound(&mine, s).expect("with_sound");
            assert_eq!(
                (swapped.name.as_str(), swapped.volume, swapped.pan, swapped.mixer_track, swapped.colour),
                ("My track", 0.42, -0.25, 7, 0xff112233)
            );
            assert!(same_sound(&swapped, &def), "{}", s.name);
            let found = find(&list, &swapped);
            assert!(found >= 0, "{}", s.name);
            if found != i as i32 {
                let again = channel_for(&list[found as usize]).expect("channel again");
                assert!(same_sound(&again, &def), "{}", s.name);
            }
        }

        // a sound edited by hand is none of the list
        let def = channel_for(&list[0]).expect("first");
        let mut other = ChannelDef::default();
        other.instrument = InstrumentKind::Sampler;
        assert_eq!(find(&list, &other), -1);
        assert!(!same_sound(&def, &other));

        // bad indices build nothing
        let mut bad = list[0].clone();
        bad.source = Source::Synth;
        bad.index = 9999;
        assert!(channel_for(&bad).is_none());
        let mut bad_font = Sound::default();
        bad_font.source = Source::SoundFont;
        assert!(channel_for(&bad_font).is_none());

        // step inside the category and wrap
        for cat in ALL {
            let rows = filter(&list, cat, "");
            if rows.is_empty() {
                assert_eq!(step(&list, -1, 1, cat), -1);
                continue;
            }
            assert_eq!(step(&list, -1, 1, cat), rows[0]);
            assert_eq!(step(&list, -1, -1, cat), *rows.last().unwrap());
            assert_eq!(step(&list, *rows.last().unwrap(), 1, cat), rows[0]);
            assert_eq!(step(&list, rows[0], -1, cat), *rows.last().unwrap());
            if rows.len() > 1 {
                assert_eq!(step(&list, rows[0], 1, cat), rows[1]);
            }
        }

        // the search: every word, in the name or the origin, any case
        let first = list[filter(&list, Category::Bass, "")[0] as usize].clone();
        assert!(!filter(&list, Category::Bass, &format!("  {} ", &first.name[..3.min(first.name.len())])).is_empty());
        assert!(filter(&list, Category::Bass, "zzzzqq").is_empty());
        assert!(filter(&list, Category::Bass, &format!("{} zzzzqq", first.name)).is_empty());
        assert!(!filter(&list, Category::Bass, "LYNX").is_empty()); // the origin counts too

        lynx_banks::register_bank(InstrumentKind::Sytrus, None);
        lynx_banks::register_bank(InstrumentKind::Granulizer, None);
    }

    /// Tests from `tests/SimpleFx190buTests.inc`: the user's SoundFonts through `from_fonts`.
    #[test]
    fn sounds_from_fonts() {
        let font = IndexedFont {
            path: "/fonts/Band.sf2".to_owned(),
            name: "Band".to_owned(),
            size: 0,
            time: 0,
            presets: vec![
                crate::soundfont_program::PresetInfo { name: "Grand".into(), bank: 0, program: 0 },
                crate::soundfont_program::PresetInfo { name: "Finger Bass".into(), bank: 0, program: 33 },
                crate::soundfont_program::PresetInfo { name: "Standard Kit".into(), bank: 128, program: 0 },
                crate::soundfont_program::PresetInfo { name: "Strings".into(), bank: 0, program: 48 },
            ],
        };
        let fonts = from_fonts(std::slice::from_ref(&font));
        assert_eq!(fonts.len(), 4);
        let in_cat = |c: Category| {
            let rows = filter(&fonts, c, "");
            if rows.len() == 1 {
                fonts[rows[0] as usize].name.clone()
            } else {
                String::new()
            }
        };
        assert_eq!(in_cat(Category::Keys), "Grand");
        assert_eq!(in_cat(Category::Bass), "Finger Bass");
        assert_eq!(in_cat(Category::Drums), "Standard Kit");
        assert_eq!(in_cat(Category::Strings), "Strings");

        let bass = fonts[filter(&fonts, Category::Bass, "")[0] as usize].clone();
        assert_eq!((bass.origin.as_str(), bass.source), ("Band", Source::SoundFont));
        let def = with_sound(&mine(), &bass).expect("with_sound");
        assert_eq!(
            (def.instrument, def.sample_path.as_str(), def.name.as_str()),
            (InstrumentKind::Soundfont, "/fonts/Band.sf2", "My track")
        );
        // the SoundFont channel carries the font file and its preset (sf::makeChannel)
        assert_eq!(def.model_params.len(), 32);
        assert_eq!((def.model_params[0], def.model_params[1]), (0.0, 33.0));
        assert_eq!(find(&fonts, &def), filter(&fonts, Category::Bass, "")[0]);
        assert_eq!(find(&built_in(), &def), -1);

        // an unnamed preset takes the font's name
        let mut named = font.clone();
        named.presets[0].name.clear();
        let sounds = from_fonts(&[named]);
        assert!(sounds.iter().any(|s| s.name == "Band"));
    }

    /// Tests from `tests/SimpleGate190dgTests.inc` (`simple190dg_sound_library_plugins`).
    #[test]
    fn sounds_from_plugins() {
        assert_eq!(plugin_category("Instrument|Synth", "Vital"), Category::Synths);
        assert_eq!(plugin_category("Instrument|Drum", "Battery"), Category::Drums);
        assert_eq!(plugin_category("Instrument|Piano", "Grand"), Category::Keys);
        assert_eq!(plugin_category("Instrument|Synth", "Keyscape"), Category::Keys);
        assert_eq!(plugin_category("Synth", "808 Studio"), Category::Drums);
        assert_eq!(plugin_category("Instrument|Synth|Sampler", "Orchestral Strings"), Category::Strings);
        assert_eq!(plugin_category("", "Sub Bass Machine"), Category::Bass);
        assert_eq!(plugin_category("Instrument|Organ", "B-3"), Category::Organ);
        assert_eq!(plugin_category("", ""), Category::Synths);
        assert!(category_name(Category::Synths).len() > 3);

        let plugin = |id: &str, name: &str, vendor: &str, format: &str, category: &str| InstalledPlugin {
            id: id.into(),
            name: name.into(),
            vendor: vendor.into(),
            format: format.into(),
            category: category.into(),
        };
        let list = from_plugins(&[
            plugin("VST3-Vital-1", "Vital", "Vital Audio", "VST3", "Instrument|Synth"),
            plugin("VST3-Drums-2", "Kit Maker", "Someone", "VST3", "Instrument|Drum"),
            plugin("", "No id", "", "", ""),
        ]);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|s| s.source == Source::Plugin && s.kind == InstrumentKind::Plugin && !s.plugin_id.is_empty()));

        let synths = filter(&list, Category::Synths, "");
        assert_eq!(synths.len(), 1);
        let vital = &list[synths[0] as usize];
        assert_eq!(vital.name, "Vital");
        assert_eq!(vital.origin, "Vital Audio \u{00b7} VST3");
        assert_eq!(filter(&list, Category::Drums, "kit").len(), 1);
        assert!(filter(&list, Category::Drums, "vital").is_empty());

        let def = with_sound(&mine(), vital).expect("with_sound");
        assert_eq!(
            (def.instrument, def.plugin.id.as_str(), def.plugin.name.as_str(), def.name.as_str(), def.volume, def.mixer_track),
            (InstrumentKind::Plugin, "VST3-Vital-1", "Vital", "My track", 0.42, 7)
        );
        // a running plugin saves a state of its own: the pick is still found by its plugin
        let mut running = def.clone();
        running.plugin.state = "c3RhdGU=".into();
        assert_eq!(find(&list, &running), synths[0]);
        running.plugin.id = "VST3-Other".to_owned();
        assert_eq!(find(&list, &running), -1);
        assert_eq!(audition_keys(&list[filter(&list, Category::Drums, "")[0] as usize]), vec![60]);
    }

    #[test]
    fn sound_identity_and_filter_edges() {
        // the C++ operator== compares the identity, not the display text
        let mut a = Sound::default();
        a.name = "Zed".into(); a.category = Category::Bass; a.source = Source::Synth;
        a.kind = InstrumentKind::Synth; a.index = 1; a.origin = "LYNX synth".into();
        let mut b = a.clone();
        b.name = "Other".into(); b.category = Category::Pad; b.origin = "X".into();
        assert_eq!(a, b);
        b.index = 2;
        assert_ne!(a, b);
        b.index = 1; b.font_path = "/f.sf2".into();
        assert_ne!(a, b);
        // every query word must be in the name or the origin, in any case
        let list = vec![a.clone(), Sound { name: "Alpha Bass".into(), origin: "Font A".into(), ..a.clone() }];
        assert_eq!(filter(&list, Category::Bass, ""), vec![0, 1]);
        assert_eq!(filter(&list, Category::Bass, "zed"), vec![0]);
        assert_eq!(filter(&list, Category::Bass, "font"), vec![1]);
        assert_eq!(filter(&list, Category::Bass, "  alpha   FONT "), vec![1]);
        assert!(filter(&list, Category::Bass, "alpha zed").is_empty());
        assert!(filter(&list, Category::Pad, "").is_empty());
    }

    #[test]
    fn category_boundaries_and_plugin_rules() {
        // a word's start only
        assert_eq!(category_for("", "tom", &[]), Category::Drums);
        assert_eq!(category_for("", "-tom", &[]), Category::Drums);
        assert_eq!(category_for("", "atom", &[]), Category::Keys);
        assert_eq!(category_for("", "atomic tom", &[]), Category::Drums);
        // name words win over the family; the word list wins over the family list
        assert_eq!(category_for("Bass", "Choir", &[]), Category::Voices);
        assert_eq!(category_for("Bass Pad", "Warm", &[]), Category::Bass);
        assert_eq!(category_for("", "Bell Bass", &[]), Category::Bells);
        assert_eq!(category_for("", "Sub", &[]), Category::Bass);
        assert_eq!(category_for("", "", &[]), Category::Keys);
        // plugin: a name that says something first, then its own category
        assert_eq!(plugin_category("Instrument|Drum", "Piano Keys"), Category::Keys);
        assert_eq!(plugin_category("Instrument|Bass", "Pad Thing"), Category::Pad);
        assert_eq!(plugin_category("Bass", ""), Category::Bass);
        assert_eq!(plugin_category("Instrument|Strings", "No Name Words"), Category::Strings);
        assert_eq!(plugin_category("", ""), Category::Synths);
        // the category order and every label
        assert!(Category::Effects < Category::Count);
        for cat in ALL { assert!(!category_name(cat).is_empty()); }
        assert_eq!(category_name(Category::Count), "");
    }

    #[test]
    fn plugin_origins_font_identity_and_step() {
        let plugin = |id: &str, name: &str, vendor: &str, format: &str| InstalledPlugin {
            id: id.into(), name: name.into(), vendor: vendor.into(), format: format.into(), category: String::new(),
        };
        let list = from_plugins(&[
            plugin("a", "A", "", "VST3"),
            plugin("b", "B", "Vendor", ""),
            plugin("c", "C", "", ""),
            plugin("d", "", "", ""),
        ]);
        let origin = |id: &str| list.iter().find(|s| s.plugin_id == id).unwrap().origin.clone();
        assert_eq!(origin("a"), "VST3");
        assert_eq!(origin("b"), "Vendor");
        assert_eq!(origin("c"), "");
        assert_eq!(list.iter().find(|s| s.plugin_id == "d").unwrap().name, "d");

        // a SoundFont sound is identified by its file and preset: another font with the same preset is no match
        let font = |path: &str, name: &str| IndexedFont {
            path: path.into(), name: name.into(), size: 0, time: 0,
            presets: vec![crate::soundfont_program::PresetInfo { name: "P".into(), bank: 0, program: 1 }],
        };
        let one = from_fonts(&[font("/f/1.sf2", "F1")]);
        let def = channel_for(&one[0]).unwrap();
        assert_eq!(find(&one, &def), 0);
        let two = from_fonts(&[font("/f/2.sf2", "F2")]);
        assert_eq!(find(&two, &def), -1);

        // step uses the current sound's category; out of range uses the fallback; it wraps
        let s = |name: &str, category| Sound { name: name.into(), category, ..Default::default() };
        let list = vec![s("k0", Category::Keys), s("b0", Category::Bass), s("k1", Category::Keys)];
        assert_eq!(step(&list, 0, 1, Category::Bass), 2);
        assert_eq!(step(&list, 2, 1, Category::Bass), 0);
        assert_eq!(step(&list, 1, -1, Category::Keys), 1);
        assert_eq!(step(&list, 99, 1, Category::Bass), 1);
    }

    /// `auditionKeys` (the render half of `simplefx190bu_every_sound_auditions` needs the
    /// engine, which is not model logic; the keys are the pure part).
    #[test]
    fn audition_key_sets() {
        let mut s = Sound::default();
        s.source = Source::SoundFont;
        s.category = Category::Drums;
        assert_eq!(audition_keys(&s), vec![36, 38, 42, 36]); // a kit
        s.kind = InstrumentKind::Drumaxx;
        assert_eq!(audition_keys(&s), vec![36, 38, 42, 36]);
        s.source = Source::Synth;
        s.kind = InstrumentKind::Synth;
        assert_eq!(audition_keys(&s), vec![60]); // one drum on middle C
        s.category = Category::Bass;
        assert_eq!(audition_keys(&s), vec![36, 43, 48]);
        s.category = Category::Pad;
        assert_eq!(audition_keys(&s), vec![60, 64, 67]);
        // empty list steps nowhere
        assert_eq!(step(&[], -1, 1, Category::Keys), -1);
        assert_eq!(category_name(Category::Count), "");
    }
}
