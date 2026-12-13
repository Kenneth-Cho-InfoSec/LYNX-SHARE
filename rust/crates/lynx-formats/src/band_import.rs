//! Port of src/core/BandImport.cpp: GarageBand project (.band) import. A LYNX-own import (FL Studio has none),
//! clean-room: the reader is `band_format`. The song becomes one track per GarageBand track, mapped into the
//! `ProjectSink` boundary.
//!
//!  - tempo, signature, key, title; GarageBand for iOS's song sections as markers; signature changes as markers;
//!  - a software-instrument track → an Instrument track whose MIDI regions are patterns at their places; a drum kit
//!    (by its name) → a Drums track whose notes go to kick / snare / clap / hat by General MIDI key; the instrument
//!    sound itself is not stored in a readable form, so the track plays a named preset chosen by the patch name;
//!  - a Sampler instrument the user made (its .exs and recordings in Media/Sampler) → a Sampler track playing those
//!    samples (root key, key / velocity range, fine tune);
//!  - the patch's category ("Drums", "Smart Drums") makes a drum kit too, whatever its name;
//!  - an audio track → an Audio track whose regions are audio clips of the files in the package's Media folder (trim
//!    and length kept); files that are not in the package are listed as missing;
//!  - each track's fader, pan and mute on its insert / track.
//!
//! Everything else is listed in the report: effects, Smart Drums / Drummer / pattern regions, folders and take
//! folders, tempo changes, MIDI controllers, region fades.

use crate::band_format as band;
use crate::model::{
    ChannelInfo, ClipInfo, ClipKind, InstrumentInfo, MarkerAction, MarkerInfo, MemoryProject, MixerValue, NoteInfo,
    PatternInfo, ProjectSink, SectionInfo, SongInfo, TrackInfo, TrackKind, TrackMixerValue, ZoneInfo,
};
use std::collections::BTreeMap;

pub const PPQ: i64 = 960;
pub const MIN_TEMPO: f64 = 10.0;
pub const MAX_TEMPO: f64 = 522.0;
pub const MAX_FADER_GAIN: f32 = 1.9031;

// FL mixer fader curve: g = (11^v - 1) / 10 with v = position * 1.25 (0 dB at 0.8; +5.6 dB at maximum).
pub fn fader_gain(position: f32) -> f32 {
    let v = position.clamp(0.0, 1.0) * 1.25;
    (11.0f32.powf(v) - 1.0) / 10.0
}

// Logic's fader byte: 90 = 0 dB, 127 = +6 dB (Logic's manual); between them and below, the square law that meets
// both points (40·log10(v / 90) dB: +5.99 dB at 127). Approximate: the curve between the points is not published.
pub fn logic_fader_gain(v: i32) -> f32 {
    if v <= 0 {
        return 0.0;
    }
    let g = v as f64 / 90.0;
    (g * g) as f32
}

// Its inverse: the fader position (0..1) that gives `gain`.
pub fn fader_position(gain: f32) -> f32 {
    if !(gain > 0.0) {
        return 0.0;
    }
    ((10.0 * gain as f64 + 1.0).ln() / 11.0f64.ln() / 1.25) as f32
}

/// The import report (the fields of the C++ `FlpImportReport` that this importer fills).
#[derive(Clone, Debug, Default)]
pub struct BandImportReport {
    pub converted: BTreeMap<String, i32>,
    pub approximated: BTreeMap<String, i32>,
    pub not_reproduced: BTreeMap<String, i32>,
    pub partial_effects: BTreeMap<String, i32>,
    pub missing_files: Vec<(String, String)>, // (path, where it is used)
    pub missing_samples: i32,
}

impl BandImportReport {
    fn note(list: &mut BTreeMap<String, i32>, what: &str, n: i32) {
        if n > 0 {
            *list.entry(what.to_string()).or_insert(0) += n;
        }
    }
    pub fn converted(&mut self, what: &str, n: i32) {
        Self::note(&mut self.converted, what, n);
    }
    pub fn approximated(&mut self, what: &str, n: i32) {
        Self::note(&mut self.approximated, what, n);
    }
    pub fn not_reproduced(&mut self, what: &str, n: i32) {
        Self::note(&mut self.not_reproduced, what, n);
    }
    pub fn partial_effects(&mut self, what: &str, n: i32) {
        Self::note(&mut self.partial_effects, what, n);
    }
    pub fn add_missing_file(&mut self, path: &str, used_by: &str) {
        self.missing_files.push((path.to_string(), used_by.to_string()));
    }
}

/// The .band package as a set of files: a filesystem or zip adapter fills `files` with the paths
/// ("Alternatives/000/ProjectData", "Media/...") and their bytes.
#[derive(Clone, Debug, Default)]
pub struct BandImportOptions {
    pub package_folder: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub relocations: BTreeMap<String, String>,
}

impl BandImportOptions {
    fn file_exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }
    fn read_file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }
}

#[derive(Clone, Debug)]
pub struct BandImportResult {
    pub project: MemoryProject,
    pub report: BandImportReport,
}

fn lowercase(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn has(name: &str, words: &[&str]) -> bool {
    words.iter().any(|w| name.contains(w))
}

fn join_path(folder: &str, rel: &str) -> String {
    if folder.is_empty() {
        return rel.to_string();
    }
    let last = folder.as_bytes()[folder.len() - 1];
    if last == b'/' || last == b'\\' { format!("{folder}{rel}") } else { format!("{folder}/{rel}") }
}

fn parent_of(path: &str) -> String {
    let p = path.trim_end_matches(['/', '\\']);
    match p.rfind(['/', '\\']) {
        Some(slash) => p[..slash].to_string(),
        None => String::new(),
    }
}

fn stem_of(file: &str) -> String {
    let f = file.trim_end_matches(['/', '\\']);
    let slash = f.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    let mut s = &f[slash..];
    if let Some(dot) = s.rfind('.') {
        if dot > 0 {
            s = &s[..dot];
        }
    }
    s.to_string()
}

/// The built-in synth preset a GarageBand patch name plays with, and whether the name is a drum kit's.
pub fn band_preset_for(patch_name: &str) -> &'static str {
    let n = lowercase(patch_name);
    if has(&n, &["sub bass", "808"]) {
        return "808 Bass";
    }
    if has(&n, &["bass"]) {
        return "Reese Bass";
    }
    if has(&n, &["guitar", "harp", "pizz", "pluck", "koto", "pipa", "guzheng", "banjo", "ukulele", "mandolin", "arp"]) {
        return "Pluck";
    }
    if has(&n, &["string", "violin", "viola", "cello", "erhu", "orchestra", "choir", "pad", "ambient", "atmos", "voices", "ensemble"]) {
        return "Pad";
    }
    if has(
        &n,
        &["piano", "grand", "keys", "rhodes", "wurli", "clav", "organ", "electric piano", "bell", "glock", "celest", "marimba", "vibra", "xylo", "music box", "chime"],
    ) {
        return "Bell";
    }
    if has(&n, &["saw", "trance", "supersaw"]) {
        return "Supersaw";
    }
    if has(&n, &["riser", "sweep", "noise", "fx", "uplifter"]) {
        return "Noise (risers)";
    }
    if has(
        &n,
        &["lead", "synth", "melody", "flute", "brass", "horn", "trumpet", "trombone", "sax", "clarinet", "oboe", "bassoon", "woodwind", "whistle", "square", "sine"],
    ) {
        return "Lead";
    }
    "Default"
}

pub fn band_drum_kit_name(patch_name: &str) -> bool {
    let n = lowercase(patch_name);
    has(&n, &["drum", " kit", "drummer", "percussion", "beat", "808 kit", "trap kit"]) || n == "kit"
}

/// Whether a GarageBand track plays a drum kit: its patch's category or instrument when the project names them,
/// else its name.
pub fn band_drum_track(track: &band::Track) -> bool {
    if track.audio {
        return false;
    }
    if track.category == "Drums"
        || track.category == "Smart Drums"
        || track.category == "Drummer"
        || track.unit == "Drum Kit"
        || track.unit == "Drum Kits"
    {
        return true;
    }
    band_drum_kit_name(&track.name)
}

/// The built-in drum a General MIDI drum key plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrumSound {
    Kick,
    Snare,
    Clap,
    Hat,
}

pub fn band_drum_for(key: i32) -> DrumSound {
    match key {
        35 | 36 => DrumSound::Kick,
        37 | 38 | 40 | 41 | 43 | 45 | 47 | 48 | 50 => DrumSound::Snare,
        39 => DrumSound::Clap,
        _ => DrumSound::Hat, // hats, cymbals, shakers and the rest
    }
}

fn drum_slot(sound: DrumSound) -> usize {
    match sound {
        DrumSound::Kick => 0,
        DrumSound::Snare => 1,
        DrumSound::Clap => 2,
        DrumSound::Hat => 3,
    }
}

fn drum_name(sound: DrumSound) -> &'static str {
    match sound {
        DrumSound::Kick => "Kick",
        DrumSound::Snare => "Snare",
        DrumSound::Clap => "Clap",
        DrumSound::Hat => "Hat",
    }
}

/// The GarageBand project as a LYNX project.
pub fn import_band(project: &band::Project, options: &BandImportOptions) -> BandImportResult {
    let mut song = MemoryProject::new();
    let mut report = BandImportReport::default();
    song.set_info(SongInfo {
        title: project.title.clone(),
        bpm: if project.bpm > 0.0 { project.bpm } else { 120.0 }.clamp(MIN_TEMPO, MAX_TEMPO),
        numerator: project.numerator.clamp(1, 32),
        denominator: if [2, 4, 8, 16].contains(&project.denominator) { project.denominator } else { 4 },
        key_root: if project.key_root >= 0 { project.key_root } else { -1 },
        key_minor: project.key_minor,
        ..Default::default()
    });
    if !project.tempo_changes.is_empty() {
        report.not_reproduced("GarageBand: tempo changes (the song plays at its first tempo)", project.tempo_changes.len() as i32);
    }

    // song sections (GarageBand for iOS) and markers; signature changes
    let mut sections = 0;
    for (tick, name) in &project.markers {
        let name = if name.is_empty() {
            sections += 1;
            format!("Section {sections}")
        } else {
            name.clone()
        };
        song.add_marker(MarkerInfo { tick: *tick, name, numerator: 4, denominator: 4, action: MarkerAction::Normal, ..Default::default() });
    }
    if sections > 0 {
        report.converted("GarageBand: song sections (as markers; their letters are not read)", sections);
    }
    for (tick, meter) in &project.meters {
        song.add_marker(MarkerInfo {
            tick: *tick,
            name: String::new(),
            numerator: meter.0,
            denominator: meter.1,
            action: MarkerAction::TimeSignature,
            ..Default::default()
        });
    }

    let seconds_to_ticks = song.info.bpm / 60.0 * PPQ as f64;
    let sample_rate = if project.sample_rate > 0.0 { project.sample_rate } else { 44100.0 };
    let resolve = |file: &str| -> String {
        let folder = &options.package_folder;
        for candidate in [
            join_path(folder, &format!("Media/{file}")),
            join_path(folder, &format!("Media/Audio Files/{file}")),
            join_path(folder, &format!("Audio Files/{file}")),
            join_path(folder, file),
            join_path(&parent_of(folder), file),
        ] {
            if let Some(r) = options.relocations.get(&candidate) {
                if !r.is_empty() {
                    return r.clone();
                }
            }
            if options.file_exists(&candidate) {
                return candidate;
            }
        }
        String::new()
    };

    let mut missing_seen: BTreeMap<String, i32> = BTreeMap::new();
    let mut missing = |report: &mut BandImportReport, path: &str, context: &str| {
        if missing_seen.get(path).copied().unwrap_or(0) == 0 {
            report.missing_samples += 1;
        }
        *missing_seen.entry(path.to_string()).or_insert(0) += 1;
        report.add_missing_file(path, context);
    };

    for track in &project.tracks {
        // the sampler zones (sample paths resolved against the package)
        let mut zone_paths: Vec<(String, ZoneInfo)> = Vec::new();
        if !track.sampler_instrument.is_empty() {
            let exs_path = join_path(&options.package_folder, &format!("Media/Sampler/Sampler Instruments/{}", track.sampler_instrument));
            if let Some(exs_bytes) = options.read_file(&exs_path) {
                if let Some(exs) = band::read_exs(exs_bytes) {
                    for z in &exs {
                        let rel = format!("Media/Sampler/Sampler Files/{}", z.sample);
                        let mut path = join_path(&options.package_folder, &rel);
                        if let Some(r) = options.relocations.get(&path) {
                            if !r.is_empty() {
                                path = r.clone();
                            }
                        } else if !options.file_exists(&path) {
                            missing(&mut report, &path, &format!("Sampler: {}", track.name));
                            continue;
                        }
                        zone_paths.push((
                            path,
                            ZoneInfo {
                                sample: 0,
                                root_key: z.root_key,
                                low_key: z.low_key.min(z.high_key),
                                high_key: z.low_key.max(z.high_key),
                                low_velocity: z.low_velocity.min(z.high_velocity),
                                high_velocity: z.low_velocity.max(z.high_velocity),
                                tune: z.fine_tune as f32,
                                pan: 0.0,
                            },
                        ));
                    }
                }
            }
        }
        let drums = zone_paths.is_empty() && band_drum_track(track);

        // the track's kind and its channels
        let mut channels: Vec<usize> = Vec::new();
        let kind = if track.audio {
            TrackKind::Audio
        } else if !zone_paths.is_empty() {
            TrackKind::Sampler
        } else if drums {
            TrackKind::Drums
        } else {
            TrackKind::Instrument
        };
        let track_id = song.add_track(TrackInfo {
            name: track.name.clone(),
            audio: track.audio,
            muted: false,
            kind,
            arrangement: 0,
        });

        if track.audio {
            // audio channels are made per region below
        } else if !zone_paths.is_empty() {
            let mut zones = Vec::new();
            for (path, mut zone) in zone_paths {
                zone.sample = song.add_sample(crate::model::SampleInfo { name: stem_of(&path), path: Some(path), ..Default::default() });
                zones.push(zone);
            }
            let instrument = song.add_instrument(InstrumentInfo { name: track.name.clone(), zones, ..Default::default() });
            channels.push(song.add_channel(ChannelInfo { name: track.name.clone(), instrument: Some(instrument), ..Default::default() }));
            report.approximated(
                &format!(
                    "GarageBand Sampler instrument \"{}\" (its own samples, keys and tuning; the Sampler's envelope, loop and filter are not read)",
                    track.name
                ),
                1,
            );
        } else if drums {
            for sound in [DrumSound::Kick, DrumSound::Snare, DrumSound::Clap, DrumSound::Hat] {
                let instrument = song.add_instrument(InstrumentInfo { name: drum_name(sound).into(), ..Default::default() });
                let ch = song.add_channel(ChannelInfo { name: drum_name(sound).into(), instrument: Some(instrument), ..Default::default() });
                channels.push(ch);
                song.set_mixer(MixerValue { channel: ch, volume: 0.8, pan: 0.0 });
            }
            report.approximated(&format!("GarageBand drum kit \"{}\" (LYNX's built-in kick, snare, clap and hat)", track.name), 1);
        } else {
            let preset = band_preset_for(&track.name);
            let instrument = song.add_instrument(InstrumentInfo { name: track.name.clone(), preset: Some(preset.into()), ..Default::default() });
            channels.push(song.add_channel(ChannelInfo { name: track.name.clone(), instrument: Some(instrument), ..Default::default() }));
            report.approximated(&format!("GarageBand instrument \"{}\" (LYNX's built-in synth, {} preset)", track.name, preset), 1);
        }
        // fader, pan, mute
        if track.volume_known {
            let gain = logic_fader_gain(track.volume);
            song.set_track_mixer(TrackMixerValue {
                track: track_id,
                volume: fader_position(gain.min(MAX_FADER_GAIN)),
                pan: ((track.pan - 64) as f32 / 63.0).clamp(-1.0, 1.0),
            });
            if gain > MAX_FADER_GAIN * 1.0001 {
                report.partial_effects("GarageBand: track level above +5.6 dB (capped)", 1);
            }
        }
        if track.muted {
            song.set_track_muted(track_id, true);
            report.converted("GarageBand: track mute", 1);
        }

        let mut audio_channels: BTreeMap<String, usize> = BTreeMap::new();
        for region in &track.regions {
            if region.audio {
                let path = resolve(&region.file);
                if path.is_empty() {
                    let shown = join_path(&options.package_folder, &format!("Media/{}", region.file));
                    missing(&mut report, &shown, &format!("Audio clip: {}", track.name));
                    continue;
                }
                let channel = *audio_channels.entry(path.clone()).or_insert_with(|| {
                    let ch = song.add_channel(ChannelInfo {
                        name: stem_of(&region.file),
                        instrument: None,
                        sample_path: path.clone(),
                        ..Default::default()
                    });
                    song.set_mixer(MixerValue { channel: ch, volume: 0.8, pan: 0.0 });
                    channels.push(ch);
                    ch
                });
                let offset = region.trim_samples as f64 / sample_rate * seconds_to_ticks;
                let offset_rounded = offset.round() as i64;
                song.add_clip(ClipInfo {
                    kind: ClipKind::Audio,
                    track: track_id,
                    pattern: None,
                    channel: Some(channel),
                    start: region.start,
                    length: (region.length_samples as f64 / sample_rate * seconds_to_ticks).round().max(1.0) as i64,
                    offset: offset_rounded,
                    offset_fraction: (offset - offset_rounded as f64) as f32,
                    ..Default::default()
                });
                report.converted("GarageBand: audio region", 1);
                if region.fades {
                    report.not_reproduced("GarageBand: audio region fades", 1);
                }
                continue;
            }
            if region.folder {
                report.not_reproduced("GarageBand: folder / take folder regions (their inner regions)", 1);
                continue;
            }
            if region.pattern_content {
                report.not_reproduced(
                    &format!("GarageBand: Smart Drums, Drummer and pattern regions (\"{}\")", region.name),
                    1,
                );
                if region.notes.is_empty() {
                    continue;
                }
            }
            let pattern_length = region.length.max(1);
            let mut pattern = PatternInfo {
                name: if region.name.is_empty() { track.name.clone() } else { region.name.clone() },
                length_ticks: pattern_length,
                notes: Vec::new(),
                ..Default::default()
            };
            for n in &region.notes {
                let length = n.length.clamp(1, (pattern_length - n.tick).max(1));
                let (channel, key) = if drums {
                    let slot = drum_slot(band_drum_for(n.key));
                    (*channels.get(slot).unwrap_or(&channels[0]), 60)
                } else {
                    (channels.first().copied().unwrap_or(0), n.key)
                };
                pattern.notes.push(NoteInfo {
                    start: n.tick,
                    length,
                    key,
                    velocity: (n.velocity as f32 / 127.0).clamp(0.0, 1.0),
                    pan: 0.0,
                    channel,
                    ..Default::default()
                });
            }
            pattern.sort_notes();
            let pattern_id = song.add_pattern(pattern);
            song.add_clip(ClipInfo {
                kind: ClipKind::Pattern,
                track: track_id,
                pattern: Some(pattern_id),
                channel: None,
                start: region.start,
                length: pattern_length,
                offset: 0,
                offset_fraction: 0.0,
                ..Default::default()
            });
            report.converted("GarageBand: MIDI region", 1);
            if region.controller_events > 0 {
                report.not_reproduced("GarageBand: MIDI controllers (sustain pedal, pitch bend, modulation...)", region.controller_events);
            }
        }
    }
    if !project.tracks.is_empty() {
        report.not_reproduced("GarageBand: the tracks' effects and instrument settings (not converted)", 1);
    }
    song.clips.sort_by_key(|c| c.start);
    if song.patterns.is_empty() {
        song.add_pattern(PatternInfo::default()); // (a song keeps at least one pattern)
    }

    // GarageBand's song sections / arrangement markers also fill the Sections lane (each to the next one)
    if sections > 0 || !project.markers.is_empty() {
        let end = song.clips.iter().map(|c| c.start + c.length).max().unwrap_or(0);
        let mut markers: Vec<(i64, String)> = song
            .markers
            .iter()
            .filter(|m| m.action == MarkerAction::Normal)
            .map(|m| (m.tick, m.name.clone()))
            .collect();
        markers.sort_by_key(|m| m.0);
        let mut made = 0;
        for (i, (tick, name)) in markers.iter().enumerate() {
            let next = markers.get(i + 1).map(|n| n.0).unwrap_or(end.max(*tick));
            song.add_section(SectionInfo { start: *tick, length: (next - *tick).max(0), name: name.clone() });
            made += 1;
        }
        if made > 0 {
            report.converted("GarageBand: song sections (also in the Sections lane)", made);
        }
    }

    BandImportResult { project: song, report }
}

/// Reads the package and imports it. `Err` (English) when it is not readable.
pub fn import_band_package(options: &BandImportOptions) -> Result<BandImportResult, String> {
    let folder = &options.package_folder;
    let mut song: Option<Vec<u8>> = None;
    let mut why = String::new();
    for name in ["Alternatives/000/ProjectData", "projectData"] {
        let Some(bytes) = options.read_file(&join_path(folder, name)) else { continue };
        if bytes.is_empty() {
            continue;
        }
        match band::song_from_project_data(bytes) {
            Ok(s) => {
                song = Some(s);
                break;
            }
            Err(e) => why = e,
        }
    }
    let song = song.ok_or_else(|| if why.is_empty() { "no GarageBand song in this folder".to_string() } else { why })?;
    let mut project = band::parse_song(&song)?;
    for name in ["Output/metadata.plist", "Alternatives/000/MetaData.plist"] {
        if let Some(bytes) = options.read_file(&join_path(folder, name)) {
            if !bytes.is_empty() {
                band::apply_metadata(bytes, &mut project);
            }
        }
    }
    // the name the user gave the file (GarageBand for iOS keeps "My Song N" as the summary's title)
    let name = stem_of(folder);
    if !name.is_empty() {
        project.title = name;
    }
    Ok(import_band(&project, options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProjectSource;

    fn track(name: &str) -> band::Track {
        band::Track { name: name.into(), ..Default::default() }
    }

    #[test]
    fn preset_and_drum_classification() {
        assert_eq!(band_preset_for("Sub Bass"), "808 Bass");
        assert_eq!(band_preset_for("Grand Piano"), "Bell");
        assert_eq!(band_preset_for("Trance Saw"), "Supersaw");
        assert_eq!(band_preset_for("Flute Lead"), "Lead");
        assert_eq!(band_preset_for("Mystery"), "Default");
        assert!(band_drum_kit_name("Studio Drum Kit"));
        assert!(!band_drum_kit_name("Grand Piano"));
        assert!(band_drum_track(&track("Drum Kit")));
        assert!(band_drum_track(&band::Track { category: "Drums".into(), ..track("X") }));
        assert!(!band_drum_track(&band::Track { audio: true, ..track("Drums") }));
        assert_eq!(band_drum_for(36), DrumSound::Kick);
        assert_eq!(band_drum_for(38), DrumSound::Snare);
        assert_eq!(band_drum_for(39), DrumSound::Clap);
        assert_eq!(band_drum_for(42), DrumSound::Hat);
    }

    #[test]
    fn fader_curve_round_trips() {
        assert!((fader_gain(0.8) - 1.0).abs() < 1e-5); // 0 dB at 0.8
        for k in 0..=20 {
            let v = k as f32 / 20.0;
            assert!((fader_position(fader_gain(v)) - v).abs() < 1e-5);
        }
    }

    fn song_with_tracks() -> band::Project {
        let mut p = band::Project { title: "Band Song".into(), bpm: 100.0, numerator: 3, denominator: 4, key_root: 2, key_minor: true, ..Default::default() };
        p.markers.push((0, "Intro".into()));
        p.markers.push((3840, "Verse".into()));
        p.meters.push((960, (6, 8)));
        let mut t = track("Grand Piano");
        t.volume = 90;
        t.pan = 64;
        t.volume_known = true;
        t.regions.push(band::Region {
            audio: false,
            name: "Piano".into(),
            start: 0,
            length: 1920,
            notes: vec![band::Note { tick: 0, key: 60, velocity: 100, length: 480 }, band::Note { tick: 480, key: 64, velocity: 80, length: 480 }],
            controller_events: 2,
            ..Default::default()
        });
        p.tracks.push(t);
        let mut d = track("Drum Kit");
        d.regions.push(band::Region {
            audio: false,
            start: 960,
            length: 960,
            notes: vec![band::Note { tick: 0, key: 36, velocity: 127, length: 120 }, band::Note { tick: 240, key: 38, velocity: 100, length: 120 }],
            ..Default::default()
        });
        p.tracks.push(d);
        let mut a = track("Guitar");
        a.audio = true;
        a.regions.push(band::Region {
            audio: true,
            file: "g.wav".into(),
            start: 1920,
            trim_samples: 44100,
            length_samples: 88200,
            fades: true,
            ..Default::default()
        });
        p.tracks.push(a);
        p
    }

    #[test]
    fn imports_tracks_patterns_and_audio() {
        let mut opts = BandImportOptions { package_folder: "/pkg".into(), ..Default::default() };
        opts.files.insert("/pkg/Media/g.wav".into(), vec![1, 2, 3]);
        let out = import_band(&song_with_tracks(), &opts);
        let p = &out.project;
        assert_eq!(p.info().title, "Band Song");
        assert_eq!(p.info().bpm, 100.0);
        assert_eq!(p.info().numerator, 3);
        assert_eq!(p.info().key_root, 2);
        assert!(p.info().key_minor);
        // markers: two sections and a signature change
        assert_eq!(p.markers().len(), 3);
        assert_eq!(p.markers()[0].name, "Intro");
        assert_eq!(p.markers()[2].action, MarkerAction::TimeSignature);
        // tracks: instrument, drums, audio
        assert_eq!(p.tracks().len(), 3);
        assert_eq!(p.tracks()[0].kind, TrackKind::Instrument);
        assert_eq!(p.tracks()[1].kind, TrackKind::Drums);
        assert_eq!(p.tracks()[2].kind, TrackKind::Audio);
        // the piano's instrument has a preset and one channel
        assert_eq!(p.instruments()[0].preset.as_deref(), Some("Bell"));
        // the drum kit made four channels and four instruments
        assert_eq!(p.channels().len(), 1 + 4 + 1);
        // patterns: piano + drums (the audio region is a clip, not a pattern)
        assert_eq!(p.patterns().len(), 2);
        assert_eq!(p.patterns()[0].notes.len(), 2);
        assert_eq!(p.patterns()[0].notes[1].key, 64);
        assert_eq!(p.patterns()[1].notes[0].key, 60); // a drum note plays a kit channel at key 60
        // audio clip: 1 s trim and 2 s length at 100 BPM, 960 ppq
        let audio = p.clips().iter().find(|c| c.kind == ClipKind::Audio).unwrap();
        assert_eq!(audio.offset, 1600); // 1 s at 100 BPM, 960 ppq: 100/60*960 ticks
        assert_eq!(audio.channel, Some(5));
        // track mixer from the fader byte
        assert!((p.track_mixer()[0].volume - 0.8).abs() < 1e-5);
        // the report lists what was left out
        assert!(out.report.not_reproduced.contains_key("GarageBand: MIDI controllers (sustain pedal, pitch bend, modulation...)"));
        assert!(out.report.not_reproduced.contains_key("GarageBand: audio region fades"));
        assert!(out.report.converted.get("GarageBand: MIDI region").copied().unwrap_or(0) == 2);
        // sections lane
        assert_eq!(p.sections().len(), 2);
    }

    #[test]
    fn package_import_needs_a_song() {
        let opts = BandImportOptions::default();
        let err = import_band_package(&opts).unwrap_err();
        assert!(err.contains("no GarageBand song"));
    }
}
