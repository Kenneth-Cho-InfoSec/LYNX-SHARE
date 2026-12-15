//! Port of `src/core/Templates.h` / `.cpp`: the built-in new-project templates, the New project
//! window's setup/name/path laws, `TemplateChoice` / `StartupProject`, and `NewProjectDefaults`
//! with `applyNewProjectDefaults`. The name/path helpers also exist in the UI crate's save flow;
//! this is the canonical core port the C++ tests (`DialogsTests84.inc`) drive.
//!
//! shortcut: the three synth presets the templates use ("808 Bass", "Reese Bass", "Pluck") are
//! spelled out here from `SynthPresets.cpp` instead of depending on `lynx-plugin-d`'s preset
//! table; upgrade to that table if a template ever needs another preset.

use std::sync::Mutex;

use lynx_core::song::channel::{ChannelDef, ForeignPluginFormat, InstrumentKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::meter::{MAX_MIXER_TRACKS, PPQ, TICKS_PER_STEP};
use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerTrack};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlistops::{autolink, trackmodes};
use lynx_core::song::project::ProjectInfo;
use lynx_core::song::song::Song;
use lynx_core::song::values::{SynthOscillator, Waveform};
use lynx_core::cowvector::CowVector;

fn preset(name: &str) -> lynx_core::song::channel::SynthSettings {
    use Waveform as W;
    let osc = |wave: Waveform, octave: i32, detune: f32, level: f32| SynthOscillator { wave, octave, detune, level, semitones: 0, pan: 0.0 };
    let make = |oscs: [SynthOscillator; 3], attack: f32, decay: f32, sustain: f32, release: f32, cutoff: f32, resonance: f32| {
        let mut p = lynx_core::song::channel::SynthSettings::default();
        p.osc = oscs;
        p.attack = attack;
        p.decay = decay;
        p.sustain = sustain;
        p.release = release;
        p.cutoff = cutoff;
        p.resonance = resonance;
        p
    };
    match name {
        "808 Bass" => make([osc(W::Sine, -1, 0.0, 1.0), osc(W::Triangle, 0, 0.0, 0.15), SynthOscillator::default()], 0.002, 1.2, 0.0, 0.3, 4000.0, 0.0),
        "Reese Bass" => make([osc(W::Saw, -1, -12.0, 0.7), osc(W::Saw, -1, 12.0, 0.7), osc(W::Square, -2, 0.0, 0.3)], 0.005, 0.3, 1.0, 0.15, 900.0, 0.3),
        "Pluck" => make([osc(W::Square, 0, 0.0, 0.7), osc(W::Saw, 1, 5.0, 0.3), SynthOscillator::default()], 0.001, 0.25, 0.0, 0.2, 3500.0, 0.35),
        _ => lynx_core::song::channel::SynthSettings::default(),
    }
}

fn synth_channel(name: &str, preset_name: &str, track: i32, volume: f32) -> ChannelDef {
    ChannelDef {
        name: name.to_string(),
        instrument: InstrumentKind::Synth,
        synth: preset(preset_name),
        mixer_track: track,
        volume,
        ..Default::default()
    }
}

fn steps(p: &mut Pattern, channel: i32, list: &[i32], velocity: f32) {
    for &s in list {
        p.notes.push(Note { start: s as i64 * TICKS_PER_STEP, channel, velocity, ..Default::default() });
    }
}

/// `{step, length in steps, key}` triples, as the C++ `notes` helper takes.
fn step_notes(p: &mut Pattern, channel: i32, list: &[(i32, i32, i32)]) {
    for &(step, length, key) in list {
        p.notes.push(Note {
            start: step as i64 * TICKS_PER_STEP,
            length: length as i64 * TICKS_PER_STEP,
            key,
            channel,
            ..Default::default()
        });
    }
}

/// The "Default" new project: the channel set with its inserts and the Master limiter, and EMPTY
/// steps (the four-on-the-floor is the "Basic beat" template).
fn default_channels_project() -> Song {
    let mut s = Song::make_default();
    if let Some(p) = s.patterns.first_mut() {
        p.notes.clear();
    }
    s
}

pub fn template_names() -> Vec<String> {
    ["Empty", "Basic beat", "Trap with 808", "House"].iter().map(|s| s.to_string()).collect()
}

pub fn make_template(index: i32) -> Song {
    if index == 1 {
        return Song::make_default();
    }
    if index == 0 {
        // FL's Empty template: one Sampler channel with no sample on the Master, an empty
        // pattern, empty inserts, nothing on the Master, 140 BPM.
        let mut s = Song::make_default();
        s.channels.clear();
        s.channels.push(ChannelDef {
            name: "Sampler".to_string(),
            instrument: InstrumentKind::Sampler,
            mixer_track: 0,
            ..Default::default()
        });
        if let Some(p) = s.patterns.first_mut() {
            p.notes.clear();
        }
        if !s.mixer.is_empty() {
            s.mixer.edit()[0].effects.clear();
        }
        s.bpm = 140.0;
        return s;
    }

    let mut s = Song::make_default();
    if s.patterns.is_empty() {
        s.patterns.push(Pattern::default());
    }
    s.patterns[0].notes.clear();
    if index == 2 {
        // trap: 140 BPM, fast hats, 808 with slide
        s.bpm = 140.0;
        s.patterns[0].name = "Trap".to_string();
        s.patterns[0].length_ticks = PPQ * 4 * 2;
        steps(&mut s.patterns[0], 0, &[0, 10, 16, 26], 0.9);
        steps(&mut s.patterns[0], 3, &[8, 24], 0.78);
        for i in 0..32 {
            if i % 2 == 0 {
                steps(&mut s.patterns[0], 2, &[i], if i % 4 == 0 { 0.7 } else { 0.45 });
            }
        }
        steps(&mut s.patterns[0], 2, &[13, 29], 0.5);
        s.channels.edit()[4] = synth_channel("808", "808 Bass", 5, 0.85);
        step_notes(&mut s.patterns[0], 4, &[(0, 6, 36), (10, 4, 36), (16, 6, 39), (26, 6, 34)]);
        s.patterns[0].notes.push(Note {
            start: 28 * TICKS_PER_STEP,
            length: 2 * TICKS_PER_STEP,
            key: 41,
            channel: 4,
            slide: true,
            ..Default::default()
        });
        s.swing = 0.0;
    } else {
        // house: 124 BPM, four on the floor, clap, off-beat hats, bass and chord
        s.bpm = 124.0;
        s.patterns[0].name = "House".to_string();
        steps(&mut s.patterns[0], 0, &[0, 4, 8, 12], 0.9);
        steps(&mut s.patterns[0], 1, &[4, 12], 0.78);
        steps(&mut s.patterns[0], 2, &[2, 6, 10, 14], 0.6);
        s.channels.edit()[4] = synth_channel("Bass", "Reese Bass", 5, 0.78);
        step_notes(&mut s.patterns[0], 4, &[(2, 2, 33), (6, 2, 33), (10, 2, 36), (14, 2, 31)]);
        s.channels.push(synth_channel("Chord", "Pluck", 6, 0.6));
        for key in [57, 60, 64] {
            step_notes(&mut s.patterns[0], 5, &[(3, 1, key), (7, 1, key), (11, 1, key)]);
        }
        s.swing = 0.15;
    }
    s.patterns[0].sort_notes();
    s
}

/// A name usable as a file name: characters Windows refuses become '_', spaces/dots trimmed at
/// the ends; empty → "Untitled". Windows device names ("CON", "nul.backup", "COM1"...) also get
/// a '_' (after the stem), with or without an extension.
pub fn legal_project_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let first = out.find(|c| c != ' ' && c != '.');
    let Some(first) = first else { return "Untitled".to_string() };
    out = out[first..].to_string();
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        return "Untitled".to_string();
    }
    let stem_end = out.find('.').unwrap_or(out.len());
    let stem: String = out[..stem_end].chars().map(|c| c.to_ascii_uppercase()).collect();
    let numbered = stem.chars().count() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.chars().nth(3).is_some_and(|c| ('1'..='9').contains(&c));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered {
        out.insert(stem_end, '_');
    }
    out
}

/// The New project window's choices: name, folder, time settings and credits.
#[derive(Clone, Debug, PartialEq)]
pub struct NewProjectSetup {
    pub name: String, // the project's name (file name)
    pub folder: String, // where it is saved; empty = not saved yet
    pub own_folder: bool, // create "<folder>/<name>/" for it
    pub bpm: f64,
    pub beats_per_bar: i32,
    pub info: ProjectInfo,
}

impl Default for NewProjectSetup {
    fn default() -> Self {
        Self { name: String::new(), folder: String::new(), own_folder: true, bpm: 130.0, beats_per_bar: 4, info: ProjectInfo::default() }
    }
}

/// Where the project file goes: "<folder>/<name>/<name><ext>" with ownFolder, else
/// "<folder>/<name><ext>"; empty when there is no folder. Uses '/' (the caller converts).
pub fn new_project_path(setup: &NewProjectSetup, extension: &str) -> String {
    if setup.folder.is_empty() {
        return String::new();
    }
    let mut folder = setup.folder.clone();
    while folder.chars().count() > 1 && (folder.ends_with('/') || folder.ends_with('\\')) {
        folder.pop();
    }
    let name = legal_project_name(&setup.name);
    format!("{folder}/{}{name}{extension}", if setup.own_folder { format!("{name}/") } else { String::new() })
}

/// The first save of a new project makes its folder for it (issue #251 follow-up): the result is
/// "<dir>/<name>/<name><ext>" with the name made legal, or "<dir>/<name><ext>" when <dir> already
/// is that folder. Uses '/' (the caller converts).
pub fn project_folder_save_path(chosen_file: &str, extension: &str) -> String {
    let slash = chosen_file.rfind(['/', '\\']);
    let (dir_raw, mut name) = match slash {
        None => (String::new(), chosen_file.to_string()),
        Some(0) => ("/".to_string(), chosen_file[1..].to_string()),
        Some(i) => (chosen_file[..i].to_string(), chosen_file[i + 1..].to_string()),
    };
    if name.len() > extension.len() && name.as_bytes()[name.len() - extension.len()..].eq_ignore_ascii_case(extension.as_bytes()) {
        name.truncate(name.len() - extension.len());
    }
    let name = legal_project_name(&name);
    let mut dir = dir_raw.replace('\\', "/");
    while dir.chars().count() > 1 && dir.ends_with('/') {
        dir.pop();
    }
    let dir_name = dir.rfind('/').map(|i| &dir[i + 1..]).unwrap_or(&dir);
    let prefix = if dir.is_empty() { String::new() } else if dir == "/" { dir.clone() } else { format!("{dir}/") };
    format!("{prefix}{}{name}{extension}", if dir_name == name { String::new() } else { format!("{name}/") })
}

/// FL names new projects for you: with no name of the user's the first of "Project_1",
/// "Project_2"... whose project file (and, with ownFolder, its folder) is not in `folder` yet; a
/// taken user name gets "_2", "_3"... Never an "already exists" error.
pub fn free_project_name(folder: &str, base: &str, own_folder: bool, extension: &str) -> String {
    let series = base.chars().all(|c| c == ' ' || c == '\t');
    let stem = if series { "Project".to_string() } else { legal_project_name(base) };
    let candidate = |n: i32| if n == 0 { stem.clone() } else { format!("{stem}_{}", if series { n } else { n + 1 }) };
    let mut setup = NewProjectSetup { folder: folder.to_string(), own_folder, ..Default::default() };
    let start = if series { 1 } else { 0 };
    for n in start..10000 {
        setup.name = candidate(n);
        let path = new_project_path(&setup, extension);
        if path.is_empty() {
            return setup.name; // (not saved yet: no folder to clash with)
        }
        let p = std::path::Path::new(&path);
        if p.exists() {
            continue;
        }
        if own_folder {
            if let Some(parent) = p.parent() {
                if parent.exists() {
                    continue;
                }
            }
        }
        return setup.name;
    }
    candidate(start)
}

/// Applies the time settings (tempo 10..522, beats per bar 1..16) and the credits to a template song.
pub fn apply_setup(song: &mut Song, setup: &NewProjectSetup) {
    song.bpm = setup.bpm.clamp(10.0, 522.0);
    song.beats_per_bar = setup.beats_per_bar.clamp(1, 16);
    song.info = setup.info.clone();
    if song.info.title.is_empty() && !setup.name.is_empty() {
        song.info.title = setup.name.clone();
    }
}

/// What a new project starts with in the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MasterChain {
    Empty,      // nothing on the Master
    Clipper,    // a soft clipper only (transparent below 0 dB)
    #[default]
    LynxDefault, // LYNX's template: a limiter (transparent up to -0.3 dB)
}

/// Options › Mixer: how many inserts, the Master's chain and the clean-mixer switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewProjectDefaults {
    pub inserts: i32, // 0..maxMixerTracks - 1
    pub master: MasterChain,
    pub clean_mixer: bool,
    pub playlist_tracks: i32, // tracks the Playlist shows at least (1..500)
    pub auto_crossfades: bool,
    pub link_tracks: bool,
    pub clip_launch_strips: bool,
}

pub const DEFAULT_INSERTS: i32 = 16;

impl Default for NewProjectDefaults {
    fn default() -> Self {
        Self {
            inserts: DEFAULT_INSERTS,
            master: MasterChain::LynxDefault,
            clean_mixer: false,
            playlist_tracks: 16,
            auto_crossfades: true,
            link_tracks: false,
            clip_launch_strips: true,
        }
    }
}

// `std::stoi`: the longest valid numeric prefix, nothing on failure (the C++ catch-all fallback).
fn stoi_prefix(value: &str) -> Option<i32> {
    let s = value.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    s[..i].parse::<i64>().ok().and_then(|v| i32::try_from(v).ok())
}

impl NewProjectDefaults {
    /// The `ui-options.txt` lines (`newInserts=…` etc.), in the C++ order.
    pub fn to_text(&self) -> String {
        let chain = match self.master {
            MasterChain::Empty => "empty",
            MasterChain::Clipper => "clipper",
            MasterChain::LynxDefault => "default",
        };
        format!(
            "newInserts={}\nnewMasterChain={chain}\nnewCleanMixer={}\nplaylistTracks={}\nnewAutoCrossfades={}\nnewLinkTracks={}\nnewClipLaunchStrips={}\n",
            self.inserts,
            self.clean_mixer as i32,
            self.playlist_tracks,
            self.auto_crossfades as i32,
            self.link_tracks as i32,
            self.clip_launch_strips as i32,
        )
    }

    /// Whether `key` is one of `to_text`'s keys (issue #170: the loader missed `newLinkTracks`
    /// once, so it was saved but never read back).
    pub fn owns_key(key: &str) -> bool {
        matches!(key, "newInserts" | "newMasterChain" | "newCleanMixer" | "playlistTracks" | "newAutoCrossfades" | "newLinkTracks" | "newClipLaunchStrips")
    }

    pub fn read_key(&mut self, key: &str, value: &str) {
        let number = |fallback: i32| stoi_prefix(value).unwrap_or(fallback);
        match key {
            "newInserts" => self.inserts = number(DEFAULT_INSERTS).clamp(0, MAX_MIXER_TRACKS - 1),
            "newMasterChain" => {
                self.master = match value {
                    "empty" => MasterChain::Empty,
                    "clipper" => MasterChain::Clipper,
                    _ => MasterChain::LynxDefault,
                }
            }
            "newCleanMixer" => self.clean_mixer = value == "1",
            "playlistTracks" => self.playlist_tracks = number(16).clamp(1, 500),
            "newAutoCrossfades" => self.auto_crossfades = value != "0",
            "newLinkTracks" => self.link_tracks = value == "1",
            "newClipLaunchStrips" => self.clip_launch_strips = value == "1",
            _ => {}
        }
    }
}

static NEW_PROJECT_DEFAULTS: Mutex<NewProjectDefaults> = Mutex::new(NewProjectDefaults {
    inserts: DEFAULT_INSERTS,
    master: MasterChain::LynxDefault,
    clean_mixer: false,
    playlist_tracks: 16,
    auto_crossfades: true,
    link_tracks: false,
    clip_launch_strips: true,
});

/// The app's current new-project defaults (the C++ returns a mutable global; here a snapshot).
pub fn new_project_defaults() -> NewProjectDefaults {
    *NEW_PROJECT_DEFAULTS.lock().unwrap()
}

pub fn set_new_project_defaults(defaults: NewProjectDefaults) {
    *NEW_PROJECT_DEFAULTS.lock().unwrap() = defaults;
}

/// Applies the defaults to a template song: exactly `inserts` inserts (channels routed past them
/// go to the Master), the Master's chain, the clean-mixer switch. Insert effects are kept.
pub fn apply_new_project_defaults(song: &mut Song, defaults: &NewProjectDefaults) {
    let inserts = defaults.inserts.clamp(0, MAX_MIXER_TRACKS - 1);
    if song.mixer.is_empty() {
        song.mixer = CowVector::from_vec(Song::default_mixer(inserts));
    } else if song.mixer.size() > (inserts + 1) as usize {
        song.mixer.resize((inserts + 1) as usize, MixerTrack::default());
    } else {
        while song.mixer.size() < (inserts + 1) as usize {
            let mut track = MixerTrack::default();
            track.name = format!("Insert {}", song.mixer.size());
            song.mixer.push(track);
        }
    }

    // nothing may point past the last insert
    for c in song.channels.edit() {
        if c.mixer_track > inserts {
            c.mixer_track = 0;
        }
    }
    for m in song.mixer.edit() {
        m.sends.retain(|s| s.target <= inserts);
    }
    for p in &mut song.playlist_tracks {
        if p.mixer_track > inserts {
            p.mixer_track = -1;
        }
    }

    match defaults.master {
        MasterChain::Empty => song.mixer.edit()[0].effects.clear(),
        MasterChain::Clipper => {
            song.mixer.edit()[0].effects.clear();
            song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::FruitySoftClipper, ..Default::default() });
        }
        MasterChain::LynxDefault => {} // the template's own chain
    }

    song.clean_mixer = defaults.clean_mixer;
    song.auto_crossfades = defaults.auto_crossfades;
    song.link_tracks_to_mixer = defaults.link_tracks;
    if defaults.link_tracks {
        autolink::set_on(song, true, None);
    }
    song.play_truncated_notes = true; // (on in FL's Empty template and new projects)
    song.mute_runs_effects = true; // (FL's muted insert)
    song.pattern_clip_takeover = true; // (FL's pattern clip takeover, issue #158)
    song.slide_note_props = true; // (issue #236)
    song.export_markers = true; // (FL's export follows the Start and skip markers)
}

/// Live's new set gives every track its own mixer strip: the first `tracks` Playlist tracks are
/// linked to inserts 1..N in order. Returns how many tracks were linked.
pub fn link_clip_launch_strips(song: &mut Song, tracks: i32) -> i32 {
    autolink::set_on(song, true, None);
    let mut linked = 0;
    let last = tracks.min(song.mixer.size() as i32 - 1);
    for t in 0..last {
        let mixer = t + 1;
        if (t as usize) < song.playlist_tracks.len() && song.playlist_tracks[t as usize].mode != PlaylistTrackMode::Unassigned {
            continue;
        }
        if (t as usize) < song.channels.size() && song.channels[t as usize].mixer_track == mixer && trackmodes::make_instrument_track(song, t, t) {
            linked += 1;
            continue;
        }
        if trackmodes::can_link_to_mixer_track(song, t, mixer) && trackmodes::link_to_mixer_track(song, t, mixer) {
            linked += 1;
        }
    }
    linked
}

/// A new project plays hosted plugins at FL's wrapper level: taken unless the song already holds
/// a hosted plugin channel made under LYNX's own law.
pub fn adopt_fl_plugin_levels(song: &mut Song) -> bool {
    if !song.fl_plugin_levels
        && !song.channels.iter().any(|c| c.instrument == InstrumentKind::Plugin || c.plugin.foreign.format != ForeignPluginFormat::None)
    {
        song.fl_plugin_levels = true;
    }
    song.fl_plugin_levels
}

/// A new project from a built-in template (-1 = LYNX's default song) with the current defaults applied.
pub fn make_new_project(template_index: i32) -> Song {
    let mut song = if template_index < 0 { default_channels_project() } else { make_template(template_index) };
    let defaults = new_project_defaults();
    apply_new_project_defaults(&mut song, &defaults);
    adopt_fl_plugin_levels(&mut song);
    song
}

/// A user template's name from its file name ("Trap kit.lynx" → "Trap kit").
pub fn template_display_name(file_name: &str) -> String {
    let name = match file_name.rfind(['/', '\\']) {
        Some(i) => &file_name[i + 1..],
        None => file_name,
    };
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// The default template (issue #123): "" = LYNX's default song, "builtin:<name>" = a built-in
/// template, "user:<file name>" = a .lynx file in the user's templates folder. Anything
/// unreadable reads as LYNX's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TemplateChoiceKind {
    #[default]
    LynxDefault,
    BuiltIn,
    User,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TemplateChoice {
    pub kind: TemplateChoiceKind,
    pub name: String, // the built-in template's name, or the user template's file name
}

impl TemplateChoice {
    pub fn is_lynx_default(&self) -> bool {
        self.kind == TemplateChoiceKind::LynxDefault
    }

    pub fn to_text(&self) -> String {
        if self.name.is_empty() {
            return String::new();
        }
        match self.kind {
            TemplateChoiceKind::BuiltIn => format!("builtin:{}", self.name),
            TemplateChoiceKind::User => format!("user:{}", self.name),
            TemplateChoiceKind::LynxDefault => String::new(),
        }
    }

    pub fn parse(text: &str) -> Self {
        let take = |prefix: &str, kind: TemplateChoiceKind| -> Option<Self> {
            let name = text.strip_prefix(prefix)?;
            if name.is_empty() || name.contains(['/', '\\', '\r', '\n']) || name == "." || name == ".." {
                return None;
            }
            Some(Self { kind, name: name.to_string() })
        };
        if let Some(c) = take("builtin:", TemplateChoiceKind::BuiltIn) {
            if built_in_template_index(&c.name) >= 0 {
                return c;
            }
        }
        if let Some(c) = take("user:", TemplateChoiceKind::User) {
            return c;
        }
        Self::default()
    }
}

/// What LYNX opens at start-up without a file to open ("empty" / "template" / "last").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StartupProject {
    EmptyProject,
    #[default]
    DefaultTemplate,
    LastProject,
}

pub fn startup_project_text(choice: StartupProject) -> &'static str {
    match choice {
        StartupProject::EmptyProject => "empty",
        StartupProject::LastProject => "last",
        StartupProject::DefaultTemplate => "template",
    }
}

pub fn parse_startup_project(text: &str) -> StartupProject {
    match text {
        "empty" => StartupProject::EmptyProject,
        "last" => StartupProject::LastProject,
        _ => StartupProject::DefaultTemplate,
    }
}

/// The index of a built-in template by its name, or -1.
pub fn built_in_template_index(name: &str) -> i32 {
    template_names().iter().position(|n| n == name).map(|i| i as i32).unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // DialogsTests84.inc `new_project_setup_and_templates`
    #[test]
    fn new_project_setup_and_templates() {
        assert_eq!(legal_project_name("  My: song?. "), "My_ song_");
        assert_eq!(legal_project_name(" .. "), "Untitled");
        assert_eq!(legal_project_name("CON"), "CON_");
        assert_eq!(legal_project_name("nul.mix"), "nul_.mix");
        assert_eq!(legal_project_name("com7"), "com7_");
        assert_eq!(legal_project_name("Console"), "Console");
        assert_eq!(legal_project_name("COM10"), "COM10");
        assert_eq!(legal_project_name("LPT"), "LPT");

        let mut s = NewProjectSetup::default();
        s.name = "Night Drive".to_string();
        assert_eq!(new_project_path(&s, ".lynx"), "");
        s.folder = "C:\\Music\\".to_string();
        assert_eq!(new_project_path(&s, ".lynx"), "C:\\Music/Night Drive/Night Drive.lynx");
        s.own_folder = false;
        s.folder = "/home/x".to_string();
        assert_eq!(new_project_path(&s, ".lynx"), "/home/x/Night Drive.lynx");

        s.bpm = 900.0;
        s.beats_per_bar = 7;
        s.info.author = "Me".to_string();
        let mut song = make_template(0);
        apply_setup(&mut song, &s);
        assert_eq!(song.bpm, 522.0);
        assert_eq!(song.beats_per_bar, 7);
        assert_eq!(song.info.author, "Me");
        assert_eq!(song.info.title, "Night Drive");
        assert_eq!(template_display_name("C:/T/Trap kit.lynx"), "Trap kit");
        assert_eq!(template_display_name(".hidden"), ".hidden");
    }

    // DialogsTests84.inc `empty_template_is_one_sampler`
    #[test]
    fn empty_template_is_one_sampler() {
        let empty = make_template(built_in_template_index("Empty"));
        assert_eq!(empty.channels.size(), 1);
        let c = &empty.channels[0];
        assert_eq!(c.instrument, InstrumentKind::Sampler);
        assert_eq!(c.name, "Sampler");
        assert_eq!(c.mixer_track, 0);
        assert!(c.sample_path.is_empty());
        assert_eq!(empty.patterns.len(), 1);
        assert!(empty.patterns[0].notes.is_empty());
        assert!(empty.mixer[0].effects.is_empty());
        assert_eq!(empty.bpm, 140.0);
        assert!(!make_new_project(-1).mixer[0].effects.is_empty());
        assert_eq!(make_new_project(built_in_template_index("Empty")).channels.size(), 1);

        let defaults = make_new_project(-1);
        assert_eq!(defaults.channels.size(), 5);
        assert_eq!(defaults.channels[0].name, "Kick");
        assert_eq!(defaults.channels[defaults.channels.size() - 1].name, "Synth");
        assert_eq!(defaults.patterns.len(), 1);
        assert!(defaults.patterns[0].notes.is_empty());
    }

    // DialogsTests84.inc `default_template_choice_text_round_trip_and_rejects_paths`
    #[test]
    fn default_template_choice_text_round_trip_and_rejects_paths() {
        use TemplateChoiceKind as K;
        assert!(TemplateChoice::parse("").is_lynx_default());
        assert_eq!(TemplateChoice::default().to_text(), "");
        let house = TemplateChoice { kind: K::BuiltIn, name: "House".to_string() };
        assert_eq!(house.to_text(), "builtin:House");
        assert_eq!(TemplateChoice::parse("builtin:House"), house);
        let mine = TemplateChoice { kind: K::User, name: "Vocal chain.lynx".to_string() };
        assert_eq!(mine.to_text(), "user:Vocal chain.lynx");
        assert_eq!(TemplateChoice::parse(&mine.to_text()), mine);
        for bad in ["builtin:Nope", "user:../x.lynx", "user:C:\\x.lynx", "user:a/b.lynx", "user:", "builtin:", "user:..", "file:x.lynx", "garbage"] {
            assert!(TemplateChoice::parse(bad).is_lynx_default(), "{bad}");
        }
        assert_eq!(built_in_template_index("Empty"), 0);
        assert_eq!(built_in_template_index("House"), 3);
        assert_eq!(built_in_template_index("house"), -1);
        for c in [StartupProject::EmptyProject, StartupProject::DefaultTemplate, StartupProject::LastProject] {
            assert_eq!(parse_startup_project(startup_project_text(c)), c);
        }
        assert_eq!(parse_startup_project(""), StartupProject::DefaultTemplate);
        assert_eq!(parse_startup_project("x"), StartupProject::DefaultTemplate);
        for name in template_names() {
            let c = TemplateChoice { kind: K::BuiltIn, name: name.clone() };
            assert_eq!(TemplateChoice::parse(&c.to_text()).name, name);
        }
    }

    // DialogsTests84.inc `new_project_names_are_filled_in_and_never_clash`
    #[test]
    fn new_project_names_are_filled_in_and_never_clash() {
        use std::path::PathBuf;
        let dir: PathBuf = std::env::temp_dir().join(format!("lynx_core_f_newproject_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |rel: &str| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"x").unwrap();
        };
        let d = dir.to_string_lossy().into_owned();

        assert_eq!(free_project_name(&d, "", true, ".lynx"), "Project_1");
        assert_eq!(free_project_name(&d, "  ", true, ".lynx"), "Project_1");
        write("Project_1/Project_1.lynx");
        assert_eq!(free_project_name(&d, "", true, ".lynx"), "Project_2");
        write("Project_2/Project_2.lynx");
        assert_eq!(free_project_name(&d, "", true, ".lynx"), "Project_3");
        std::fs::create_dir_all(dir.join("Project_3")).unwrap();
        assert_eq!(free_project_name(&d, "", true, ".lynx"), "Project_4");

        write("flat/Project_1.lynx");
        let flat = dir.join("flat").to_string_lossy().into_owned();
        assert_eq!(free_project_name(&flat, "", false, ".lynx"), "Project_2");
        assert_eq!(free_project_name(&flat, "Sketch", false, ".lynx"), "Sketch");

        write("My Song/My Song.lynx");
        assert_eq!(free_project_name(&d, "My Song", true, ".lynx"), "My Song_2");
        write("My Song_2/My Song_2.lynx");
        assert_eq!(free_project_name(&d, "My Song", true, ".lynx"), "My Song_3");
        assert_eq!(free_project_name(&d, "My: Song?", true, ".lynx"), "My_ Song_");

        assert_eq!(free_project_name("", "", true, ".lynx"), "Project_1");
        assert_eq!(free_project_name("", "Sketch", true, ".lynx"), "Sketch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // DialogsTests84.inc `project_folder_save_path_190sq`
    #[test]
    fn project_folder_save_path_190sq() {
        assert_eq!(project_folder_save_path("/home/y/Desktop/test.lynx", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/test", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/Test.LYNX", ".lynx"), "/home/y/Desktop/Test/Test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/test/test.lynx", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/my:song?. .lynx", ".lynx"), "/home/y/Desktop/my_song_/my_song_.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/beat.v2.lynx", ".lynx"), "/home/y/Desktop/beat.v2/beat.v2.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/ .lynx", ".lynx"), "/home/y/Desktop/Untitled/Untitled.lynx");
        assert_eq!(project_folder_save_path("C:\\Users\\y\\Music\\Night Drive.lynx", ".lynx"), "C:/Users/y/Music/Night Drive/Night Drive.lynx");
        assert_eq!(project_folder_save_path("/beat.lynx", ".lynx"), "/beat/beat.lynx");
    }

    // Templates.cpp trap/house contents (DialogsTests84 covered only Empty/Default above)
    #[test]
    fn trap_and_house_templates_contents() {
        let trap = make_template(2);
        assert_eq!(trap.bpm, 140.0);
        assert_eq!(trap.patterns[0].name, "Trap");
        assert_eq!(trap.patterns[0].length_ticks, PPQ * 4 * 2);
        assert_eq!(trap.channels[4].name, "808");
        assert_eq!(trap.channels[4].instrument, InstrumentKind::Synth);
        assert_eq!(trap.channels[4].mixer_track, 5);
        assert!(trap.patterns[0].notes.iter().any(|n| n.slide && n.key == 41 && n.channel == 4 && n.start == 28 * TICKS_PER_STEP));
        let starts: Vec<i64> = trap.patterns[0].notes.iter().map(|n| n.start).collect();
        assert!(starts.windows(2).all(|w| w[0] <= w[1]));

        let house = make_template(3);
        assert_eq!(house.bpm, 124.0);
        assert_eq!(house.patterns[0].name, "House");
        assert_eq!(house.channels.size(), 6);
        assert_eq!(house.channels[4].name, "Bass");
        assert_eq!(house.channels[5].name, "Chord");
        assert_eq!(house.channels[5].mixer_track, 6);
        assert!(house.patterns[0].notes.iter().any(|n| n.channel == 5 && n.key == 57));
        assert_eq!(house.swing, 0.15);
        // an out-of-range index takes the house branch, as in the C++
        assert_eq!(make_template(99).bpm, 124.0);
        assert!(!make_template(1).patterns[0].notes.is_empty()); // Basic beat keeps makeDefault's steps
    }

    #[test]
    fn new_project_defaults_text_round_trip_and_clamping() {
        let d = NewProjectDefaults::default();
        assert!(d.to_text().starts_with("newInserts=16\n"));
        // ui-options.txt round trip (UserFix190ibTests.inc, Workflow163Tests.inc): every saved key
        // is read back; non-default values so a key the reader misses shows
        let d = NewProjectDefaults { inserts: 3, master: MasterChain::Clipper, clean_mixer: true, playlist_tracks: 7, auto_crossfades: false, link_tracks: true, clip_launch_strips: false };
        let mut back = NewProjectDefaults::default();
        for (k, v) in d.to_text().lines().map(|l| l.split_once('=').unwrap()) {
            assert!(NewProjectDefaults::owns_key(k), "{k}");
            back.read_key(k, v);
        }
        assert_eq!(back, d);
        let mut d = NewProjectDefaults::default();
        d.read_key("newInserts", "9999");
        assert_eq!(d.inserts, MAX_MIXER_TRACKS - 1);
        d.read_key("newInserts", "junk");
        assert_eq!(d.inserts, DEFAULT_INSERTS);
        d.read_key("newInserts", "3 tracks");
        assert_eq!(d.inserts, 3); // std::stoi prefix
        d.read_key("playlistTracks", "0");
        assert_eq!(d.playlist_tracks, 1);
        d.read_key("newMasterChain", "bogus");
        assert_eq!(d.master, MasterChain::LynxDefault);
        d.read_key("unknownKey", "1");
        assert_eq!(d, NewProjectDefaults { inserts: 3, playlist_tracks: 1, ..NewProjectDefaults::default() });

        // applyNewProjectDefaults: the mixer is resized, strays repointed, the chain swapped
        let mut song = Song::make_default();
        let n = song.mixer.size() as i32;
        song.channels.edit()[0].mixer_track = 999;
        song.mixer.edit()[1].sends.push(lynx_core::song::values::MixerSend { target: 999, level: 1.0, pre: false });
        let mut defs = NewProjectDefaults::default();
        defs.inserts = 4;
        defs.master = MasterChain::Clipper;
        defs.clean_mixer = true;
        apply_new_project_defaults(&mut song, &defs);
        assert_eq!(song.mixer.size(), 5);
        assert!(song.mixer.size() as i32 != n || n == 5);
        assert_eq!(song.channels[0].mixer_track, 0);
        assert!(song.mixer[1].sends.is_empty());
        assert_eq!(song.mixer[0].effects.size(), 1);
        assert_eq!(song.mixer[0].effects[0].kind, EffectKind::FruitySoftClipper);
        assert!(song.clean_mixer && song.play_truncated_notes && song.pattern_clip_takeover && song.export_markers);
        defs.master = MasterChain::Empty;
        apply_new_project_defaults(&mut song, &defs);
        assert!(song.mixer[0].effects.is_empty());
        defs.inserts = 8;
        apply_new_project_defaults(&mut song, &defs);
        assert_eq!(song.mixer.size(), 9);
        assert_eq!(song.mixer[1].name, "Insert 1");
    }

    // Workflow163Tests.inc `workflow163_new_project_defaults`
    #[test]
    fn workflow163_new_project_defaults() {
        // as before: 16 inserts and LYNX's limiter on the Master
        let mut song = Song::make_default();
        apply_new_project_defaults(&mut song, &NewProjectDefaults::default());
        assert_eq!(song.mixer.size(), 17);
        assert_eq!(song.mixer[0].effects.size(), 1);
        assert_eq!(song.mixer[0].effects[0].kind, EffectKind::Limiter);
        assert!(!song.clean_mixer);

        // no inserts, nothing on the Master, clean: the template's channels go to the Master
        let bare = NewProjectDefaults { inserts: 0, master: MasterChain::Empty, clean_mixer: true, ..Default::default() };
        let mut song = Song::make_default();
        apply_new_project_defaults(&mut song, &bare);
        assert_eq!(song.mixer.size(), 1);
        assert!(song.mixer[0].effects.is_empty() && song.clean_mixer);
        assert!(song.channels.iter().all(|c| c.mixer_track == 0));
        assert_eq!(song.claim_free_insert(), 1);
        assert_eq!(song.mixer.size(), 2);

        // a clipper only, 4 inserts: the 5th channel goes to the Master, the others keep theirs
        let clip = NewProjectDefaults { inserts: 4, master: MasterChain::Clipper, ..Default::default() };
        let mut song = Song::make_default();
        apply_new_project_defaults(&mut song, &clip);
        assert_eq!(song.mixer.size(), 5);
        assert_eq!(song.mixer[0].effects.size(), 1);
        assert_eq!(song.mixer[0].effects[0].kind, EffectKind::FruitySoftClipper);
        assert_eq!(song.channels[0].mixer_track, 1);
        assert_eq!(song.channels[3].mixer_track, 4);
        assert_eq!(song.channels[4].mixer_track, 0);

        // many inserts
        let many = NewProjectDefaults { inserts: 125, ..Default::default() };
        let mut song = make_template(2);
        apply_new_project_defaults(&mut song, &many);
        assert_eq!(song.mixer.size(), 126);
        assert_eq!(song.mixer[125].name, "Insert 125");
    }

    // Design190ooTests.inc `design190oo_cliplaunch_strips_option`
    #[test]
    fn design190oo_cliplaunch_strips_option() {
        let mut d = NewProjectDefaults::default();
        assert!(d.clip_launch_strips && d.to_text().contains("newClipLaunchStrips=1"));
        assert!(NewProjectDefaults::owns_key("newClipLaunchStrips"));
        d.read_key("newClipLaunchStrips", "0");
        assert!(!d.clip_launch_strips);
        let mut d = NewProjectDefaults::default();
        d.clip_launch_strips = false;
        assert!(d.to_text().contains("newClipLaunchStrips=0"));

        let mut song = make_new_project(-1);
        apply_new_project_defaults(&mut song, &NewProjectDefaults::default());
        let mixer_size = song.mixer.size();
        let channel_tracks: Vec<i32> = song.channels.iter().map(|c| c.mixer_track).collect();
        assert_eq!(link_clip_launch_strips(&mut song, 16), 16);
        assert!(song.link_tracks_to_mixer);
        for t in 0..16 {
            assert_eq!(autolink::linked_insert_of(&song, t), t + 1, "track {t}");
            if (t as usize) < song.channels.size() {
                let track = &song.playlist_tracks[t as usize];
                assert_eq!(track.mode, PlaylistTrackMode::Instrument, "track {t}");
                assert_eq!(track.channel, t, "track {t}");
                assert_eq!(track.name, song.channels[t as usize].name, "track {t}");
            } else {
                assert_eq!(song.playlist_tracks[t as usize].mode, PlaylistTrackMode::Audio, "track {t}");
            }
        }
        // nothing is routed differently: same channels on same inserts, same number of inserts
        assert_eq!(song.mixer.size(), mixer_size);
        assert_eq!(channel_tracks, song.channels.iter().map(|c| c.mixer_track).collect::<Vec<_>>());
        // a second call links nothing more; fewer inserts than tracks: only as many as inserts
        assert_eq!(link_clip_launch_strips(&mut song, 16), 0);
        let mut small = make_template(0);
        let mut four = NewProjectDefaults::default();
        four.inserts = 4;
        apply_new_project_defaults(&mut small, &four);
        assert_eq!(link_clip_launch_strips(&mut small, 16), 4);
        assert_eq!(autolink::linked_insert_of(&small, 4), -1);
    }

    // PlugLevel190adTests.inc (the `adoptFlPluginLevels` part): a user's template without a
    // hosted plugin takes FL's levels; one made under LYNX's law keeps its own
    #[test]
    fn plug190ad_adopt_fl_plugin_levels() {
        use lynx_core::song::channel::{ChannelDef, ForeignPluginFormat, InstrumentKind};
        // File > New and every built-in template: FL's levels (make_new_project adopts them)
        assert!(make_new_project(-1).fl_plugin_levels);
        for i in 0..template_names().len() as i32 {
            let song = make_new_project(i);
            assert!(song.fl_plugin_levels, "template {i}");
            assert!(song.channels.iter().all(|c| c.instrument != InstrumentKind::Plugin));
        }
        // what a project saved before reads as (no key): LYNX's own law
        assert!(!Song::make_default().fl_plugin_levels);
        assert!(!Song::default().fl_plugin_levels);
        let mut plain = Song::make_default();
        assert!(adopt_fl_plugin_levels(&mut plain) && plain.fl_plugin_levels);
        assert!(adopt_fl_plugin_levels(&mut plain)); // idempotent
        let mut with_plugin = Song::make_default();
        with_plugin.channels.edit().push(ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() });
        with_plugin.channels.edit()[0].plugin.id = "x".into();
        assert!(!adopt_fl_plugin_levels(&mut with_plugin) && !with_plugin.fl_plugin_levels);
        // a plugin not installed here is still a hosted plugin's channel (the foreign format alone blocks adoption)
        let mut missing = Song::make_default();
        missing.channels.edit().push(ChannelDef::default());
        missing.channels.edit()[0].plugin.foreign.format = ForeignPluginFormat::Vst3;
        assert!(!adopt_fl_plugin_levels(&mut missing) && !missing.fl_plugin_levels);
        with_plugin.fl_plugin_levels = true; // (a template saved from now on: already FL's)
        assert!(adopt_fl_plugin_levels(&mut with_plugin) && with_plugin.fl_plugin_levels);
    }
}
