//! Port of `src/core/ExportBundle.h` / `.cpp`: the plan of the "Export for other apps"
//! folder, its MIDI notes, key signature and README. The renderer is behind the `QuickRender`
//! boundary, implemented here for `Song` from `lynx-core`'s Playlist.

use lynx_core::song::clip::ClipKind;
use lynx_core::song::meter::meter_unit;
use lynx_core::song::note::Note;
use lynx_core::song::patternblocks;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;
use lynx_midi::keyregions::{intervals, name as key_name, project_key_get};

use crate::export_options::{format_duration, length_in_bars};

// The public half of QuickRender this crate needs. A renderer that can say which Playlist
// tracks sound and which clips play on them implements it; `SongQuickRender` is the
// lynx-core implementation used by `plan`.
pub trait QuickRender {
    fn export_tracks(&self, song: &Song, groups: bool) -> Vec<i32>;
    /// The Playlist indices that play on `track`, or None when the track does not render.
    fn plan_track(&self, song: &Song, track: i32, with_group: bool, from_song_start: bool) -> Option<Vec<usize>>;
    fn safe_file_name(&self, name: &str, fallback: &str) -> String;
}

/// The `QuickRender` of a plain `Song`: tracks up to the last clip, clips that are not muted
/// on tracks that are not muted, tempo-event pattern clips refused (as FL's render does).
#[derive(Clone, Copy, Debug, Default)]
pub struct SongQuickRender;

fn track_name(song: &Song, track: i32) -> String {
    if track >= 0
        && (track as usize) < song.playlist_tracks.len()
        && !song.playlist_tracks[track as usize].name.is_empty()
    {
        return song.playlist_tracks[track as usize].name.clone();
    }
    format!("Track {}", track + 1)
}

fn has_tempo_events(song: &Song, c: &lynx_core::song::clip::Clip) -> bool {
    if c.kind != ClipKind::Pattern || c.pattern < 0 || c.pattern as usize >= song.patterns.len() {
        return false;
    }
    song.patterns[c.pattern as usize].events.iter().any(|lane| {
        lane.target.kind == lynx_core::song::automation::AutomationTargetKind::Tempo && !lane.events.is_empty()
    })
}

impl QuickRender for SongQuickRender {
    fn export_tracks(&self, song: &Song, groups: bool) -> Vec<i32> {
        let mut last = -1;
        for c in song.playlist.iter() {
            last = last.max(c.track);
        }
        let mut out = Vec::new();
        for t in 0..=last {
            if !groups || t as usize >= song.playlist_tracks.len() || !song.playlist_tracks[t as usize].grouped {
                out.push(t);
            }
        }
        out
    }

    fn plan_track(&self, song: &Song, track: i32, with_group: bool, from_song_start: bool) -> Option<Vec<usize>> {
        if track < 0 {
            return None;
        }
        let mut tracks = vec![track];
        if with_group {
            tracks.extend(lynx_core::song::noteedit::group_members(song, track));
        }
        let mut clips = Vec::new();
        for (i, c) in song.playlist.iter().enumerate() {
            if tracks.contains(&c.track)
                && !c.muted
                && c.length > 0
                && !song.is_track_muted(c.track)
                && c.kind != ClipKind::Automation
            {
                if has_tempo_events(song, c) {
                    return None;
                }
                clips.push(i);
            }
        }
        if clips.is_empty() {
            return None;
        }
        let first = clips.iter().map(|i| song.playlist[*i].start).min().unwrap();
        let last = clips.iter().map(|i| song.playlist[*i].end()).max().unwrap();
        let (start, end) = if song.has_loop() {
            (song.loop_start, song.loop_end)
        } else {
            (if from_song_start { 0 } else { first }, last)
        };
        let start = if from_song_start { 0 } else { start };
        (end > start).then_some(clips)
    }

    fn safe_file_name(&self, name: &str, fallback: &str) -> String {
        safe_file_name(name, fallback)
    }
}

/// A file name every system takes, or `fallback` when nothing is left.
pub fn safe_file_name(name: &str, fallback: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|ch| if "\\/:*?\"<>|".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    out = out.trim_matches([' ', '.']).to_string();
    if out.is_empty() { fallback.to_string() } else { out }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub mixdown: bool,
    pub zip: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { mixdown: true, zip: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackFile {
    pub track: i32,
    pub number: i32,
    pub name: String,
    pub path: String,
    pub clips: Vec<usize>,
}

// ExportBundle.h: track starts at -1 (derive(Default) would give 0).
impl Default for TrackFile {
    fn default() -> Self {
        Self { track: -1, number: 0, name: String::new(), path: String::new(), clips: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    pub folder: String,
    pub end_tick: i64,
    pub stems: Vec<TrackFile>,
    pub midi: Vec<TrackFile>,
    pub all_midi: String,
    pub als: String,
    pub als_folder: String,
    pub flp: String,
    pub mixdown: String,
    pub readme: String,
    pub zip: bool,
}

// ExportBundle.h: readme defaults to "README.txt".
impl Default for Plan {
    fn default() -> Self {
        Self {
            name: String::new(),
            folder: String::new(),
            end_tick: 0,
            stems: Vec::new(),
            midi: Vec::new(),
            all_midi: String::new(),
            als: String::new(),
            als_folder: String::new(),
            flp: String::new(),
            mixdown: String::new(),
            readme: "README.txt".to_string(),
            zip: false,
        }
    }
}

impl Plan {
    pub fn empty(&self) -> bool {
        self.stems.is_empty() && self.all_midi.is_empty()
    }
}

/// The copy of `song` a bundle is planned from, with Pattern Blocks as clips on their own tracks.
pub fn prepared(song: &Song) -> Song {
    let mut out = song.clone();
    if patternblocks::active(&out) {
        patternblocks::normalize(&mut out.blocks, out.patterns.len() as i32);
        let clips = patternblocks::as_clips(&out);
        if clips.is_empty() {
            out.blocks.clear();
        } else {
            let mut next = 0;
            for c in out.playlist.iter() {
                next = next.max(c.track + 1);
            }
            for (t, pt) in out.playlist_tracks.iter().enumerate() {
                if !pt.name.is_empty()
                    || pt.colour != 0
                    || pt.locked_to_content
                    || pt.mode != lynx_core::song::links::PlaylistTrackMode::Unassigned
                {
                    next = next.max(t as i32 + 1);
                }
            }
            let mut row = -1;
            let mut track = next - 1;
            for mut c in clips {
                if c.pattern != row {
                    row = c.pattern;
                    track += 1;
                    if out.playlist_tracks.len() <= track as usize {
                        out.playlist_tracks.resize(track as usize + 1, Default::default());
                    }
                    out.playlist_tracks[track as usize].locked_to_content = true;
                    if let Some(p) = out.patterns.get(row as usize) {
                        out.playlist_tracks[track as usize].name = p.name.clone();
                        out.playlist_tracks[track as usize].colour = p.colour;
                    }
                }
                c.track = track;
                out.playlist.push(c);
            }
            out.playlist.edit().sort_by_key(|c| c.start);
            out.blocks.clear();
        }
    }
    out.mode = PlayMode::Song;
    out
}

/// The bundle plan; `project_name` empty means "LYNX SHARE".
pub fn plan(song: &Song, project_name: &str, options: Options) -> Plan {
    plan_with(&SongQuickRender, song, project_name, options)
}

/// The bundle plan with another `QuickRender`.
pub fn plan_with(render: &dyn QuickRender, song: &Song, project_name: &str, options: Options) -> Plan {
    let mut p = Plan {
        name: render.safe_file_name(project_name, "LYNX SHARE"),
        end_tick: song.song_length(),
        zip: options.zip,
        readme: "README.txt".to_string(),
        ..Default::default()
    };
    p.folder = format!("{} (for other apps)", p.name);
    let mut number = 0;
    for t in render.export_tracks(song, false) {
        let Some(clips) = render.plan_track(song, t, false, true) else { continue };
        if clips.is_empty() {
            continue;
        }
        number += 1;
        let mut f = TrackFile {
            track: t,
            number,
            name: track_name(song, t),
            clips,
            ..Default::default()
        };
        let stem = format!("{:02} {}", f.number, render.safe_file_name(&f.name, &format!("Track {}", t + 1)));
        f.path = format!("Stems/{stem}.wav");
        if has_pattern_clip(song, &f.clips) && !track_notes(song, &f).is_empty() {
            let mut m = f.clone();
            m.path = format!("MIDI/{stem}.mid");
            p.midi.push(m);
        }
        p.stems.push(f);
    }
    if !song_notes(song).is_empty() {
        p.all_midi = format!("MIDI/{} (all tracks).mid", p.name);
    }
    p.als_folder = format!("{} Project", p.name);
    p.als = format!("{}/{}.als", p.als_folder, p.name);
    p.flp = format!("{}.flp", p.name);
    if options.mixdown {
        p.mixdown = format!("{} - mixdown.wav", p.name);
    }
    p
}

fn has_pattern_clip(song: &Song, clips: &[usize]) -> bool {
    clips.iter().any(|i| *i < song.playlist.size() && song.playlist[*i].kind == ClipKind::Pattern)
}

/// The notes a track's MIDI file holds; empty when the track has no pattern clip.
pub fn track_notes(song: &Song, track: &TrackFile) -> Vec<Note> {
    if !has_pattern_clip(song, &track.clips) {
        return Vec::new();
    }
    let mut only = song.clone();
    only.playlist.clear();
    for i in &track.clips {
        if *i < song.playlist.size() && song.playlist[*i].kind == ClipKind::Pattern {
            only.playlist.push(song.playlist[*i].clone());
        }
    }
    only.mode = PlayMode::Song;
    midi_export_notes(&only)
}

/// The whole song's notes; empty when no pattern clip plays.
pub fn song_notes(song: &Song) -> Vec<Note> {
    if !song.playlist.iter().any(|c| c.kind == ClipKind::Pattern && !c.muted) {
        return Vec::new();
    }
    let mut s = song.clone();
    s.mode = PlayMode::Song;
    midi_export_notes(&s)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeySignature {
    pub sharps: i32,
    pub minor: bool,
}

/// The MIDI key signature of the project key.
pub fn key_signature(song: &Song) -> Option<KeySignature> {
    let key = project_key_get(song)?;
    let d = intervals(key);
    let minor = d.contains(&3) && !d.contains(&4);
    let major = (key.root + if minor { 3 } else { 0 }) % 12;
    let mut fifths = (major * 7) % 12;
    if fifths > 6 {
        fifths -= 12;
    }
    Some(KeySignature { sharps: fifths, minor })
}

/// "120 BPM".
pub fn tempo_text(song: &Song) -> String {
    let bpm = song.bpm;
    if (bpm - bpm.round()).abs() < 0.005 {
        format!("{} BPM", bpm.round() as i32)
    } else {
        format!("{bpm:.2} BPM")
    }
}

/// "A Minor Natural (Aeolian)" or "none".
pub fn key_text(song: &Song) -> String {
    project_key_get(song).map(key_name).unwrap_or_else(|| "none".to_string())
}

/// README.txt for the folder.
pub fn readme(
    song: &Song,
    plan: &Plan,
    seconds: f64,
    written: &[String],
    failed: &[String],
) -> String {
    let mut r = String::new();
    let mut line = |s: &str| {
        r.push_str(s);
        r.push_str("\r\n");
    };
    line(&format!("{} - exported for other apps by LYNX SHARE", plan.name));
    line("");
    line(&format!("Tempo:          {}", tempo_text(song)));
    line(&format!(
        "Time signature: {}/{}",
        song.beats_per_bar.max(1),
        meter_unit(song.beat_unit)
    ));
    line(&format!("Key:            {}", key_text(song)));
    let bars = (length_in_bars(seconds, song.bpm, song.meter()) - 1e-9).ceil() as i32;
    line(&format!("Length:         {} ({} bars)", format_duration(seconds), bars.max(0)));
    line("");
    line("Files:");
    for w in written {
        line(&format!("  {w}"));
    }
    if !failed.is_empty() {
        line("");
        line("Not written:");
        for f in failed {
            line(&format!("  {f}"));
        }
    }
    line("");
    line("How to use them:");
    line(&format!(
        "- Any app: start a new project at {} and drop every file of Stems at the very start",
        tempo_text(song)
    ));
    line("  (bar 1). They all start at the song's start and have the same length, so they line up. The stems have no");
    line("  Master effects: together they are the mix before the Master. The mixdown is the finished sound.");
    line("- MIDI: each .mid file holds the tempo, the time signature and the key. Load it on an instrument track, or");
    line("  load the \"all tracks\" file to get every part at once.");
    if !plan.als.is_empty() {
        line(&format!("- Ableton Live 12: open \"{}\" (its samples are in that folder).", plan.als));
    }
    if !plan.flp.is_empty() {
        line(&format!("- FL Studio: open \"{}\". Sounds only LYNX SHARE has are in it as audio.", plan.flp));
    }
    line("- Online studios and other apps: import the stems as audio tracks and the .mid files as MIDI tracks.");
    r
}

// The bundle uses the same MIDI note rule as the export options.
fn midi_export_notes(song: &Song) -> Vec<Note> {
    crate::export_render::midi_export_notes(song)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::note::Note;
    use lynx_core::song::song::Song;
    use lynx_midi::keyregions::{fl_scale_named, project_key_set, Key};

    const PPQ: i64 = 960;

    fn song() -> Song {
        let mut s = Song::default();
        s.bpm = 92.0;
        s.beats_per_bar = 4;
        s.mixer.resize(5, Default::default());
        s.channels.resize(3, Default::default());
        s.channels.edit()[0].name = "Kick".into();
        s.channels.edit()[1].name = "Bass".into();
        s.channels.edit()[2].name = "Vocal".into();
        s.channels.edit()[2].instrument = InstrumentKind::AudioClip;
        s.patterns.resize(2, Default::default());
        for i in 0..4 {
            s.patterns[0].notes.push(Note { channel: 0, key: 60, start: i * PPQ, length: PPQ / 4, ..Default::default() });
        }
        s.patterns[1].notes.push(Note { channel: 1, key: 45, start: 0, length: PPQ * 2, ..Default::default() });
        s.playlist_tracks.resize(5, Default::default());
        s.playlist_tracks[0].name = "Drums 1".into();
        s.playlist_tracks[1].name = "Voice: take/2".into();
        s.playlist_tracks[3].name = "Bass".into();
        let bar = PPQ * 4;
        let mut drums = Clip { track: 0, pattern: 0, length: bar, ..Default::default() };
        s.playlist.push(drums.clone());
        drums.start = bar;
        s.playlist.push(drums);
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 2, track: 1, start: bar, length: bar * 3, ..Default::default() });
        let bass = Clip { track: 3, pattern: 1, length: bar, ..Default::default() };
        s.playlist.push(bass.clone());
        s.playlist.push(Clip { track: 4, muted: true, ..bass });
        s
    }

    #[test]
    fn bundle184a_plan_has_one_stem_per_track_that_sounds() {
        let s = song();
        let p = plan(&s, "My Song", Options::default());
        assert_eq!(p.folder, "My Song (for other apps)");
        assert_eq!(p.stems.len(), 3);
        assert_eq!((p.stems[0].track, p.stems[0].path.as_str()), (0, "Stems/01 Drums 1.wav"));
        assert_eq!(p.stems[1].track, 1);
        assert_eq!(p.stems[1].number, 2);
        assert!(!p.stems[1].path.contains(':'));
        assert!(p.stems[1].path.contains("take"));
        assert!(p.stems[1].path.starts_with("Stems/"));
        assert!(!p.stems[1].path[6..].contains('/'));
        assert_eq!((p.stems[2].track, p.stems[2].path.as_str()), (3, "Stems/03 Bass.wav"));
        assert_eq!(p.stems[0].clips.len(), 2);
        assert_eq!(p.end_tick, PPQ * 4 * 4);
    }

    #[test]
    fn bundle184a_midi_only_for_tracks_with_notes() {
        let s = song();
        let p = plan(&s, "My Song", Options::default());
        assert_eq!(p.midi.len(), 2);
        assert_eq!(p.midi[0].path, "MIDI/01 Drums 1.mid");
        assert_eq!(p.midi[1].path, "MIDI/03 Bass.mid");
        assert_eq!(p.all_midi, "MIDI/My Song (all tracks).mid");
        let drums = track_notes(&s, &p.midi[0]);
        assert_eq!(drums.len(), 8);
        assert!(drums.iter().all(|n| n.channel == 0));
        assert!(track_notes(&s, &p.stems[1]).is_empty());
        assert_eq!(song_notes(&s).len(), 9);
    }

    #[test]
    fn bundle184a_audio_only_song_has_no_midi() {
        let mut s = song();
        s.playlist.edit().retain(|c| c.kind != ClipKind::Pattern);
        let p = plan(&s, "", Options::default());
        assert_eq!(p.name, "LYNX SHARE");
        assert_eq!(p.stems.len(), 1);
        assert!(p.midi.is_empty());
        assert!(p.all_midi.is_empty());
        assert!(song_notes(&s).is_empty());
    }

    #[test]
    fn bundle184a_options_and_other_files() {
        let s = song();
        let p = plan(&s, "Beat", Options::default());
        assert_eq!(p.mixdown, "Beat - mixdown.wav");
        assert_eq!(p.flp, "Beat.flp");
        assert_eq!((p.als.as_str(), p.als_folder.as_str()), ("Beat Project/Beat.als", "Beat Project"));
        assert!(!p.zip);
        let p = plan(&s, "Beat", Options { mixdown: false, zip: true });
        assert!(p.mixdown.is_empty());
        assert!(p.zip);
        assert!(plan(&Song::default(), "x", Options::default()).empty());
    }

    #[test]
    fn bundle184a_key_signature_from_the_project_key() {
        let mut s = Song::default();
        assert!(key_signature(&s).is_none());
        assert_eq!(key_text(&s), "none");
        let mut sig = |root: i32, scale: &str| {
            project_key_set(&mut s, Some(Key { root, fl_scale: fl_scale_named(scale) }));
            key_signature(&s).unwrap()
        };
        assert_eq!(sig(9, "Minor Natural (Aeolian)"), KeySignature { sharps: 0, minor: true });
        assert_eq!(sig(4, "Major (Ionian)"), KeySignature { sharps: 4, minor: false });
        assert_eq!(sig(5, "Major (Ionian)"), KeySignature { sharps: -1, minor: false });
        assert_eq!(sig(10, "Major (Ionian)"), KeySignature { sharps: -2, minor: false });
        assert_eq!(sig(6, "Major (Ionian)"), KeySignature { sharps: 6, minor: false });
        assert_eq!(sig(1, "Minor Natural (Aeolian)"), KeySignature { sharps: 4, minor: true });
        assert_eq!(sig(2, "Minor Natural (Aeolian)"), KeySignature { sharps: -1, minor: true });
        assert_eq!(sig(7, "Other Mixolydian"), KeySignature { sharps: 1, minor: false });
        assert!(key_text(&s).starts_with("G "));
    }

    #[test]
    fn struct_defaults_match_the_cpp_header() {
        assert_eq!(TrackFile::default().track, -1);
        assert_eq!(Plan::default().readme, "README.txt");
    }

    #[test]
    fn bundle184a_readme_lists_tempo_key_and_files() {
        let mut s = song();
        project_key_set(&mut s, Some(Key { root: 9, fl_scale: fl_scale_named("Minor Natural (Aeolian)") }));
        let p = plan(&s, "My Song", Options::default());
        let text = readme(&s, &p, 125.0, &[p.stems[0].path.clone(), p.flp.clone()], &[format!("{} (could not write)", p.als)]);
        assert!(text.contains("92 BPM"));
        assert!(text.contains("4/4"));
        assert!(text.contains("A Minor Natural (Aeolian)"));
        assert!(text.contains("2:05"));
        assert!(text.contains("Stems/01 Drums 1.wav"));
        assert!(text.contains("Not written:"));
        assert!(text.contains("\r\n"));
        s.bpm = 128.5;
        assert_eq!(tempo_text(&s), "128.50 BPM");
    }

    #[test]
    fn bundle184a_pattern_blocks_become_tracks() {
        let mut s = song();
        s.playlist.clear();
        s.pattern_blocks_on = true;
        assert!(patternblocks::place(&mut s, 0, 0));
        assert!(patternblocks::place(&mut s, 1, PPQ * 4));
        assert!(plan(&s, "x", Options::default()).stems.is_empty());
        let ready = prepared(&s);
        let p = plan(&ready, "x", Options::default());
        assert_eq!(p.stems.len(), 2);
        assert_eq!(p.midi.len(), 2);
    }

    // QuickRender.cpp `safeFileName`: illegal/control chars become '_', edge spaces and
    // dots are trimmed, and an empty result falls back
    #[test]
    fn safe_file_name_matches_cpp() {
        assert_eq!(safe_file_name("My Song", "LYNX SHARE"), "My Song");
        assert_eq!(safe_file_name("a/b\\c:d*e?f\"g<h>i|j", "fb"), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(safe_file_name("a\tb\u{1}c", "fb"), "a_b_c");
        assert_eq!(safe_file_name("  ..Song..  ", "fb"), "Song");
        assert_eq!(safe_file_name(". . .", "LYNX SHARE"), "LYNX SHARE");
        assert_eq!(safe_file_name("", "fb"), "fb");
        assert_eq!(safe_file_name("...", "fb"), "fb");
        // interior dots/spaces survive; the fallback itself is returned verbatim
        assert_eq!(safe_file_name("my.song v2", "fb"), "my.song v2");
        assert_eq!(safe_file_name("", "Track 3"), "Track 3");
    }
}
