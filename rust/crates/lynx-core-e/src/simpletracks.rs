//! Adding a track in the Simple workflow (round 184a, slice S2; port of `core/SimpleTracks.{h,cpp}`).
//! In the Simple workflow a track is one Playlist track, one mixer insert and (for an instrument) one
//! channel, made and named together, built from FL's own track modes (`song::playlistops::trackmodes`)
//! so the project stays an ordinary FL-style project.

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::{Meter, PPQ};
use lynx_core::song::mixer::{EffectKind, RecordSource, MAX_EFFECT_PARAMS};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlistops::{pltracks, trackmodes};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{InstrumentKind, MixerSend, Song, UNITY_FADER};
use lynx_platform::track_icons::Icon;

pub const PLAYLIST_TRACK_COUNT: i32 = 500; // FL's Playlist tracks (trackmodes use the same bound)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Voice,      // a microphone or any sound (audio track, mono input)
    Instrument, // a sound played on keys (instrument track)
    Drums,      // a step-grid beat (kit channels in one group, one insert)
    Sampler,    // one sample played over the keyboard (instrument track with a sampler channel)
    Guitar,     // an instrument cable (audio track, mono input)
    Bass,       // an instrument cable (audio track, mono input)
    Audio,      // imported audio or a dropped loop (audio track, no input)
    Pads,       // round 190fo: 16 pads, one sample each (the pads' Sampler channels in one group, one insert)
}

/// "Voice", "Instrument", "Drums", "Sampler", "Guitar", "Bass", "Audio", "Sampler" (pads).
pub fn default_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Voice => "Voice",
        Kind::Instrument => "Instrument",
        Kind::Drums => "Drums",
        Kind::Sampler | Kind::Pads => "Sampler",
        Kind::Guitar => "Guitar",
        Kind::Bass => "Bass",
        Kind::Audio => "Audio",
    }
}

/// The colour a new track of this kind takes (0xFFRRGGBB), the same for its track, insert and channels.
pub fn default_colour(kind: Kind) -> u32 {
    // LYNX's own track colours, one per kind (muted tones that read on the dark theme next to the red accent)
    match kind {
        Kind::Voice => 0xFFD0645A,
        Kind::Instrument => 0xFF4FA3A5,
        Kind::Drums => 0xFFD39B3E,
        Kind::Sampler | Kind::Pads => 0xFF8E6CC9,
        Kind::Guitar => 0xFF5C9E5A,
        Kind::Bass => 0xFF4C7FC2,
        Kind::Audio => 0xFF9A8F7F,
    }
}

/// voice, guitar, bass, audio
pub fn is_audio_kind(kind: Kind) -> bool {
    matches!(kind, Kind::Voice | Kind::Guitar | Kind::Bass | Kind::Audio)
}

/// The kind's type icon (round 190jc), drawn in the Simple header, the dock and the New-track chooser
/// for a track whose own icon is not set (the song is not changed).
pub fn icon_of(kind: Kind) -> Icon {
    match kind {
        Kind::Voice => Icon::Microphone,
        Kind::Instrument => Icon::Piano,
        Kind::Drums => Icon::DrumMachine,
        Kind::Sampler => Icon::Sample,
        Kind::Pads => Icon::Steps,
        Kind::Guitar => Icon::ElectricGuitar,
        Kind::Bass => Icon::Bass,
        Kind::Audio => Icon::Audio,
    }
}

fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && insert < song.mixer.size() as i32
}

fn valid_channel(song: &Song, channel: i32) -> bool {
    channel >= 0 && channel < song.channels.size() as i32
}

fn track_at(song: &mut Song, track: i32) {
    if song.playlist_tracks.len() as i32 <= track {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
}

/// Every clip in every clip list, read-only (the Playlist, the other arrangements, the clip grid and
/// the inactive track versions — `Song::forEachClipList`).
fn each_clip(song: &Song) -> Vec<&Clip> {
    let mut out: Vec<&Clip> = Vec::new();
    for c in song.playlist.iter() {
        out.push(c);
    }
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            for c in a.clips.iter() {
                out.push(c);
            }
        }
    }
    if let Some(grid) = &song.clip_grid {
        for c in &grid.clips {
            out.push(c);
        }
    }
    for t in &song.playlist_tracks {
        for (v, ver) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                for c in &ver.clips {
                    out.push(c);
                }
            }
        }
    }
    out
}

fn track_used(song: &Song, t: i32) -> bool {
    t < song.playlist_tracks.len() as i32
        && (song.playlist_tracks[t as usize].mode != PlaylistTrackMode::Unassigned
            || !song.playlist_tracks[t as usize].name.is_empty())
}

/// The first Playlist track nothing uses yet: no clip on it in any clip list (every arrangement and
/// the clip grid), no track mode, no name. -1 when all of FL's 500 tracks are used.
pub fn next_empty_track(song: &Song) -> i32 {
    let mut used = vec![false; PLAYLIST_TRACK_COUNT as usize];
    for c in each_clip(song) {
        if c.track >= 0 && c.track < PLAYLIST_TRACK_COUNT {
            used[c.track as usize] = true;
        }
    }
    for t in 0..(song.playlist_tracks.len() as i32).min(PLAYLIST_TRACK_COUNT) {
        if track_used(song, t) {
            used[t as usize] = true;
        }
    }
    for t in 0..PLAYLIST_TRACK_COUNT {
        if !used[t as usize] {
            return t;
        }
    }
    -1
}

/// The track under the last one the song uses (a clip in any clip list, a mode or a name). When FL's
/// last track (500) is used: `next_empty_track` (-1 when all are).
pub fn append_track(song: &Song) -> i32 {
    let mut last = -1;
    for c in each_clip(song) {
        if c.track >= 0 && c.track < PLAYLIST_TRACK_COUNT {
            last = last.max(c.track);
        }
    }
    let mut t = (song.playlist_tracks.len() as i32).min(PLAYLIST_TRACK_COUNT) - 1;
    while t > last {
        if track_used(song, t) {
            last = t;
        }
        t -= 1;
    }
    if last + 1 < PLAYLIST_TRACK_COUNT {
        last + 1
    } else {
        next_empty_track(song)
    }
}

/// The rows the Simple layout shows (round 190jc): every track up to the last one the song uses (a
/// clip in the Playlist, a mode or a name), then the "+" row (`append_track`); at least 1, at most `rows`.
pub fn rows_shown(song: &Song, rows: i32) -> i32 {
    let mut last = -1;
    for c in song.playlist.iter() {
        last = last.max(c.track);
    }
    let mut t = song.playlist_tracks.len() as i32 - 1;
    while t > last {
        let pt = &song.playlist_tracks[t as usize];
        if pt.mode != PlaylistTrackMode::Unassigned || !pt.name.is_empty() {
            last = t;
        }
        t -= 1;
    }
    (last.max(append_track(song)) + 1).clamp(1, rows.max(1))
}

/// The project has a track already (a clip in any clip list, a track mode or a name).
pub fn any_track(song: &Song) -> bool {
    if !each_clip(song).is_empty() {
        return true;
    }
    (0..song.playlist_tracks.len() as i32).any(|t| track_used(song, t))
}

/// Playlist menu › "Drop strip under the tracks, always" in the Simple layout (off: the strip shows
/// only while the project is empty). A caller-owned setting, kept here as in the C++.
pub static DROP_STRIP_ALWAYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub kind: Kind,
    pub name: String, // empty: default_name(kind), numbered when taken ("Voice 2")
    // Instrument and Sampler: the channel to put on the track, built by the caller (plugin, preset or
    // sample). Its name and colour are replaced by the track's; its mixer track by the track's insert.
    pub channel: Option<ChannelDef>,
    // Drums: the kit's channels in row order, and the starter beat whose notes' `channel` is the index
    // into `kit`. Pads: the 16 pads' channels and the same pattern rules as Drums.
    // Instrument / Sampler (imported MIDI track): notes for the channel, placed at the song's start as
    // a pattern named after the track; nullopt: nothing placed.
    pub kit: Vec<ChannelDef>,
    pub pattern: Option<Pattern>,
    pub bpm: f64, // Drums: > 0 sets the project's tempo too, in the same edit
    // Drums (round 190t): > 0 repeats the pattern's clip from the song's start until it covers this
    // many bars. 0: one clip.
    pub fill_bars: i32,
    // Audio (imported file or dropped loop): the file, played from the song's start by an audio clip
    // channel routed to the track's insert, `audio_length` ticks long (> 0). Empty: no clip.
    pub audio_file: String,
    pub audio_length: i64,
    // Audio and Instrument with notes: where the clip starts, in ticks (>= 0)
    pub start: i64,
    // Audio (round 190p: a loop keeps time): > 0 makes the file last this many beats at any tempo
    // (its channel's stretch, pitch kept), and the clip is that long whatever `audio_length` says.
    pub audio_beats: f32,
    // Instrument / Sampler without notes (round 190ds): an empty pattern of `empty_bars` bars placed
    // on the track from `start` (0: none, as before)
    pub empty_bars: i32,
    // Audio (round 190ds): the file's key (root 0..11, −1 unknown), how it was found (1 name,
    // 2 detected) and whether the clip follows the project key
    pub audio_key_root: i32,
    pub audio_key_minor: bool,
    pub audio_key_source: i32,
    pub follow_key: bool,
    // Voice, Guitar, Bass: the insert's audio input (the device's input channel, 0-based; -1 none)
    // and whether the next channel is taken too. Audio (imports) has no input.
    pub input: i32,
    pub input_stereo: bool,
}

impl Default for Kind {
    fn default() -> Self {
        Kind::Instrument
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackError {
    None,
    NoFreeTrack,    // all 500 Playlist tracks are used
    MixerFull,      // FL: "Can't create new audio or instrument track: no available mixer tracks"
    NoChannel,      // Instrument / Sampler without a channel, Drums without a kit
    NotAnInstrument, // the channel is an audio clip or controller channel
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddResult {
    pub error: TrackError,
    pub track: i32,              // the Playlist track
    pub insert: i32,             // its mixer insert
    pub channels: Vec<i32>,      // the channels made (Instrument/Sampler: one; Drums: the kit, in row order; Audio: the clip's)
    pub pattern: i32,            // Drums, or an Instrument with notes: the pattern placed at the song's start
    pub group: i32,              // Drums: the Channel Rack group (index into Song::channelGroups)
}

impl Default for AddResult {
    fn default() -> Self {
        Self { error: TrackError::None, track: -1, insert: -1, channels: Vec::new(), pattern: -1, group: -1 }
    }
}

impl AddResult {
    pub fn ok(&self) -> bool {
        self.error == TrackError::None
    }
}

fn failed(error: TrackError) -> AddResult {
    AddResult { error, ..Default::default() }
}

// The name a new track gets: the asked one or the kind's, unique among the tracks ("Voice", "Voice 2"...)
fn new_track_name(song: &Song, request: &Request) -> String {
    let base: &str = if request.name.is_empty() { default_name(request.kind) } else { &request.name };
    pltracks::unique_track_name(song, base, -1)
}

fn name_insert(song: &mut Song, insert: i32, name: &str, colour: u32) {
    if !valid_insert(song, insert) {
        return;
    }
    let m = &mut song.mixer.edit()[insert as usize];
    m.name = name.to_string();
    m.colour = colour;
}

fn add_audio(song: &mut Song, track: i32, request: &Request) -> AddResult {
    let mut r = AddResult::default();
    let name = new_track_name(song, request);
    let colour = default_colour(request.kind);
    track_at(song, track);
    song.playlist_tracks[track as usize].name = name.clone();
    song.playlist_tracks[track as usize].colour = colour;
    if !trackmodes::make_audio_track(song, track) {
        return failed(TrackError::MixerFull);
    }
    let insert = song.playlist_tracks[track as usize].mixer_track;
    name_insert(song, insert, &name, colour);
    {
        let m = &mut song.mixer.edit()[insert as usize];
        if request.kind == Kind::Audio {
            m.input_channel = -1;
        } else {
            m.input_channel = request.input.max(-1);
            m.input_stereo = request.input_stereo;
            // a voice / guitar / bass track records its input alone (FL's answer "Yes" to "switch to
            // External input only"): with FL's default Post EQ the take also held whatever else played
            if m.input_channel >= 0 {
                m.record_source = RecordSource::ExternalInput;
            }
        }
    }
    r.track = track;
    r.insert = insert;
    if request.kind == Kind::Audio && !request.audio_file.is_empty() && request.audio_length > 0 {
        // the file on the track from the song's start, its channel playing through the track's insert
        let mut c = ChannelDef::default();
        let mut stem = match request.audio_file.rfind(['/', '\\']) {
            Some(at) => request.audio_file[at + 1..].to_string(),
            Option::None => request.audio_file.clone(),
        };
        if let Some(dot) = stem.rfind('.') {
            if dot > 0 {
                stem.truncate(dot);
            }
        }
        c.name = stem;
        c.instrument = InstrumentKind::AudioClip;
        c.sample_path = request.audio_file.clone();
        c.mixer_track = insert;
        if request.audio_beats > 0.0 {
            // a loop: it lasts that many beats at any tempo, at its own pitch (round 190p)
            c.sampler.stretch_beats = request.audio_beats;
            c.sampler.keep_pitch = true;
        }
        if request.audio_key_root >= 0 {
            // the file's key (round 190ds)
            c.sampler.loop_key_root = request.audio_key_root % 12;
            c.sampler.loop_key_minor = request.audio_key_minor;
            c.sampler.loop_key_source = request.audio_key_source.clamp(0, 3) as u8;
        }
        song.channels.push(c);
        r.channels = vec![song.channels.size() as i32 - 1];
        let mut clip = Clip::default();
        clip.follow_key = request.follow_key;
        clip.kind = ClipKind::Audio;
        clip.channel = r.channels[0];
        clip.track = track;
        clip.start = request.start.max(0);
        clip.length = if request.audio_beats > 0.0 {
            ((request.audio_beats as f64) * PPQ as f64).round().max(1.0) as i64
        } else {
            request.audio_length
        };
        lynx_core::song::fade_defaults::on_imported(&mut clip, song.bpm, &lynx_core::song::fade_defaults::current());
        let project = lynx_core::projectkey::get(song);
        lynx_core::projectkey::retune_clip(&mut clip, song, project.as_ref()); // (moved to the project key)
        song.playlist.push(clip);
        song.mode = PlayMode::Song;
    }
    r
}

// The notes of `request.pattern` on `channel`, placed at the song's start on `track`
fn place_instrument_notes(song: &mut Song, track: i32, channel: i32, name: &str, colour: u32, r: &mut AddResult, request: &Request) {
    if request.pattern.is_none() && request.empty_bars <= 0 {
        return;
    }
    let mut pattern = match &request.pattern {
        Some(p) => p.clone(),
        Option::None => {
            let mut p = Pattern::default();
            p.length_ticks = request.empty_bars as i64 * song.bar_ticks();
            p.draft_length = true; // (round 190uf: bars to write into; once written, the notes' length)
            p
        }
    };
    pattern.name = name.to_string();
    pattern.colour = colour;
    pattern.track_clip = lynx_core::song::trackclips::owns(song, track); // (round 190ne: the track's own clip)
    for n in pattern.notes.edit().iter_mut() {
        n.channel = channel;
    }
    pattern.sort_notes();
    song.patterns.push(pattern);
    r.pattern = song.patterns.len() as i32 - 1;
    let mut clip = Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = r.pattern;
    clip.track = track;
    clip.start = request.start.max(0);
    clip.length = song.patterns[r.pattern as usize].effective_length(song.meter());
    song.playlist.push(clip);
    song.mode = PlayMode::Song;
}

fn add_instrument(song: &mut Song, track: i32, request: &Request) -> AddResult {
    let Some(request_channel) = &request.channel else {
        return failed(TrackError::NoChannel);
    };
    let instrument = request_channel.instrument;
    if instrument == InstrumentKind::AudioClip || instrument == InstrumentKind::Controller {
        return failed(TrackError::NotAnInstrument);
    }
    if request.kind == Kind::Sampler && instrument != InstrumentKind::Sampler {
        return failed(TrackError::NoChannel);
    }

    let name = new_track_name(song, request);
    let colour = default_colour(request.kind);
    let mut channel = request_channel.clone();
    channel.name = name.clone();
    channel.colour = colour;
    channel.mixer_track = 0; // a free insert of its own (makeInstrumentTrack)
    channel.group = -1;
    song.channels.push(channel);
    let index = song.channels.size() as i32 - 1;

    track_at(song, track);
    song.playlist_tracks[track as usize].name = name.clone();
    song.playlist_tracks[track as usize].colour = colour;
    if !trackmodes::make_instrument_track(song, track, index) {
        return failed(TrackError::MixerFull);
    }
    let mut r = AddResult::default();
    r.track = track;
    r.insert = song.channels[index as usize].mixer_track;
    r.channels = vec![index];
    name_insert(song, r.insert, &name, colour);
    place_instrument_notes(song, track, index, &name, colour, &mut r, request);
    r
}

fn add_drums(song: &mut Song, track: i32, request: &Request) -> AddResult {
    if request.kit.is_empty() {
        return failed(TrackError::NoChannel);
    }
    let insert = trackmodes::free_mixer_track(song);
    if insert <= 0 {
        return failed(TrackError::MixerFull);
    }

    let mut r = AddResult::default();
    let name = new_track_name(song, request);
    let colour = default_colour(request.kind);
    song.channel_groups.push(name.clone());
    r.group = song.channel_groups.len() as i32 - 1;

    let first = song.channels.size() as i32;
    for kit_channel in &request.kit {
        let mut channel = kit_channel.clone();
        channel.mixer_track = insert;
        channel.group = r.group;
        channel.colour = colour;
        if request.kind == Kind::Pads {
            lynx_core::simplepads::apply(&mut channel, 0); // (its choke group becomes this insert's own)
        }
        song.channels.push(channel);
        r.channels.push(song.channels.size() as i32 - 1);
    }

    let mut pattern = request.pattern.clone().unwrap_or_default();
    pattern.name = name.clone();
    pattern.colour = colour;
    // the starter's notes name kit rows: they become the kit's channels; anything else is dropped
    let mut notes: Vec<_> = Vec::new();
    for n in pattern.notes.iter() {
        if n.channel >= 0 && n.channel < request.kit.len() as i32 {
            let mut n = n.clone();
            n.channel = first + n.channel;
            notes.push(n);
        }
    }
    notes.sort_by(|a, b| a.start.cmp(&b.start)); // (stable, as the C++)
    pattern.notes = lynx_core::cowvector::CowVector::from_vec(notes);
    song.patterns.push(pattern);
    r.pattern = song.patterns.len() as i32 - 1;

    // FL's audio track linked to the drums' insert: the track keeps its insert while its pattern is empty
    track_at(song, track);
    {
        let t = &mut song.playlist_tracks[track as usize];
        t.name = name.clone();
        t.colour = colour;
        t.mode = PlaylistTrackMode::Audio;
        t.mixer_track = insert;
        t.channel = -1;
    }
    name_insert(song, insert, &name, colour);

    let mut clip = Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = r.pattern;
    clip.track = track;
    clip.start = 0;
    clip.length = song.patterns[r.pattern as usize].effective_length(song.meter());
    song.playlist.push(clip.clone());
    // the same pattern again and again until `fill_bars` bars are covered (whole clips)
    let wanted = request.fill_bars.clamp(0, 64) as i64 * song.bar_ticks();
    let mut at = clip.length;
    while clip.length > 0 && at < wanted {
        clip.start = at;
        song.playlist.push(clip.clone());
        at += clip.length;
    }
    song.mode = PlayMode::Song; // (the Simple workflow plays the song)
    if request.bpm > 0.0 {
        song.bpm = request.bpm.clamp(10.0, 999.0);
    }

    r.track = track;
    r.insert = insert;
    r
}

/// Adds a track of `request.kind` under the last used track (`append_track`). On an error the song
/// is left as it was.
pub fn add_track(song: &mut Song, request: &Request) -> AddResult {
    let track = append_track(song); // (round 190uq: under the last track, where the round "+" is)
    if track < 0 {
        return failed(TrackError::NoFreeTrack);
    }

    // built on a copy: an error leaves the song exactly as it was (a free insert may already have been added)
    let mut work = song.clone();
    let r = match request.kind {
        Kind::Instrument | Kind::Sampler => add_instrument(&mut work, track, request),
        Kind::Drums | Kind::Pads => add_drums(&mut work, track, request),
        Kind::Voice | Kind::Guitar | Kind::Bass | Kind::Audio => add_audio(&mut work, track, request),
    };
    if r.ok() {
        *song = work;
    }
    r
}

/// Renames a Simple track everywhere: the Playlist track, its insert and its channel (Drums: its
/// group and its pattern when they carry the old name). An empty name is ignored. Returns the name
/// given (made unique among the tracks), or empty when the request was ignored.
pub fn rename(song: &mut Song, track: i32, name: &str) -> String {
    if name.is_empty() || track < 0 || track >= PLAYLIST_TRACK_COUNT {
        return String::new();
    }
    let kind = kind_of(song, track);
    let unique = pltracks::unique_track_name(song, name, track);
    track_at(song, track);
    let old = song.playlist_tracks[track as usize].name.clone();
    song.playlist_tracks[track as usize].name = unique.clone();
    let Some(kind) = kind else {
        return unique;
    };

    let insert = insert_of(song, track);
    if valid_insert(song, insert) {
        song.mixer.edit()[insert as usize].name = unique.clone();
    }
    if (kind == Kind::Instrument || kind == Kind::Sampler) && valid_channel(song, song.playlist_tracks[track as usize].channel) {
        let ch = song.playlist_tracks[track as usize].channel;
        song.channels.edit()[ch as usize].name = unique.clone();
    }
    if (kind == Kind::Drums || kind == Kind::Pads) && !old.is_empty() {
        // the kit's group and the track's pattern carry the track's name
        for c in song.channels.iter() {
            if c.mixer_track == insert && c.group >= 0 && (c.group as usize) < song.channel_groups.len() && song.channel_groups[c.group as usize] == old {
                song.channel_groups[c.group as usize] = unique.clone();
            }
        }
        let mut pattern_indexes: Vec<usize> = Vec::new();
        for clip in song.playlist.iter() {
            if clip.track == track && clip.kind == ClipKind::Pattern && clip.pattern >= 0 && (clip.pattern as usize) < song.patterns.len() && song.patterns[clip.pattern as usize].name == old {
                pattern_indexes.push(clip.pattern as usize);
            }
        }
        for i in pattern_indexes {
            song.patterns[i].name = unique.clone();
        }
        // round 190lr: the Drum Machine's patterns B … H ("<track> B") keep their letter
        for p in song.patterns.iter_mut() {
            let bytes = p.name.as_bytes();
            if p.name.len() == old.len() + 2
                && p.name.starts_with(&old)
                && bytes[old.len()] == b' '
                && (b'B'..=b'H').contains(&bytes[bytes.len() - 1])
            {
                p.name = format!("{}{}", unique, &p.name[old.len()..]);
            }
        }
    }
    unique
}

/// Gives a Simple track, its insert and its channel (Drums: its kit) the colour `colour`
/// (0xFFRRGGBB; 0 = the default).
pub fn recolour(song: &mut Song, track: i32, colour: u32) {
    let Some(kind) = kind_of(song, track) else {
        return;
    };
    track_at(song, track);
    song.playlist_tracks[track as usize].colour = colour;
    let insert = insert_of(song, track);
    if valid_insert(song, insert) {
        song.mixer.edit()[insert as usize].colour = colour;
    }
    if (kind == Kind::Instrument || kind == Kind::Sampler) && valid_channel(song, song.playlist_tracks[track as usize].channel) {
        let ch = song.playlist_tracks[track as usize].channel;
        song.channels.edit()[ch as usize].colour = colour;
    }
    if kind == Kind::Drums || kind == Kind::Pads {
        for c in song.channels.edit().iter_mut() {
            if c.mixer_track == insert && c.instrument != InstrumentKind::AudioClip {
                c.colour = colour;
            }
        }
    }
}

// The channels whose sound plays through `insert` and that make notes (not audio clip or controller channels)
fn insert_has_instruments(song: &Song, insert: i32) -> bool {
    song.channels.iter().any(|c| c.mixer_track == insert && c.instrument != InstrumentKind::AudioClip && c.instrument != InstrumentKind::Controller)
}

/// What a track is, read back from the song (its track mode and what plays through its insert).
/// Voice, Guitar, Bass and imported audio all read back as `audio`. nullopt for a track that is none
/// of these (an FL track without a mode, or a mode whose insert or channel is gone).
pub fn kind_of(song: &Song, track: i32) -> Option<Kind> {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return Option::None;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode == PlaylistTrackMode::Instrument && valid_channel(song, t.channel) {
        return Some(if song.channels[t.channel as usize].instrument == InstrumentKind::Sampler {
            Kind::Sampler
        } else {
            Kind::Instrument
        });
    }
    if t.mode == PlaylistTrackMode::Audio && valid_insert(song, t.mixer_track) {
        if !insert_has_instruments(song, t.mixer_track) {
            return Some(Kind::Audio);
        }
        // round 190fo: a Sampler track's pads are marked on their channels
        let pads = song.channels.iter().any(|c| c.mixer_track == t.mixer_track && c.simple_pad.index >= 0);
        return Some(if pads { Kind::Pads } else { Kind::Drums });
    }
    Option::None
}

/// The insert a Simple track plays through, or -1 (the same rule as `kind_of`).
pub fn insert_of(song: &Song, track: i32) -> i32 {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return -1;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode == PlaylistTrackMode::Instrument && valid_channel(song, t.channel) {
        let insert = song.channels[t.channel as usize].mixer_track;
        return if valid_insert(song, insert) {
            insert
        } else if valid_insert(song, t.mixer_track) {
            t.mixer_track
        } else {
            -1
        };
    }
    if t.mode == PlaylistTrackMode::Audio && valid_insert(song, t.mixer_track) {
        return t.mixer_track;
    }
    -1
}

/// The tempo `loop_beats` reads in a name (0 = none) and whether the name says "bpm".
pub fn tempo_in_name(name: &str, mut explicit_bpm: Option<&mut bool>) -> f64 {
    if let Some(b) = explicit_bpm.as_mut() {
        **b = false;
    }
    let mut stem = name.to_string();
    if let Some(dot) = stem.rfind('.') {
        if dot > 0 {
            stem.truncate(dot);
        }
    }
    if lynx_core::autowarp::bpm_in_name(&stem) > 0.0 {
        if let Some(b) = explicit_bpm.as_mut() {
            **b = true;
        }
        return lynx_core::autowarp::bpm_in_name(&stem);
    }
    // a whole number from 60 to 200 between separators (not part of a word: "Dm7", "808s", "4bars" don't count)
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut end = i;
        let mut digits = true;
        while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
            digits = digits && bytes[end].is_ascii_digit();
            end += 1;
        }
        if digits && end - i >= 2 && end - i <= 3 {
            if let Ok(bpm) = stem[i..end].parse::<i32>() {
                if (60..=200).contains(&bpm) {
                    return bpm as f64;
                }
            }
        }
        i = end;
    }
    0.0
}

/// A loop keeps time (round 190p). How many beats an imported or dropped audio file should last so
/// that it follows the project's tempo, or 0 when it is not a loop made for a tempo.
pub fn loop_beats(name: &str, seconds: f64, acid_beats: f32, meter: Meter) -> f32 {
    if !(seconds > 0.0) || seconds > 70.0 {
        return 0.0;
    }
    if acid_beats > 0.0 {
        return acid_beats;
    }
    let mut explicit_bpm = false;
    let bpm = tempo_in_name(name, Some(&mut explicit_bpm));
    if !(bpm > 0.0) {
        return 0.0;
    }
    let beats = seconds * bpm / 60.0;
    let bar = meter.bar() as f64 / PPQ as f64; // (in quarter notes)
    let bars = (beats / bar).round();
    if bars >= 1.0 && (beats - bars * bar).abs() <= 0.25 {
        return (bars * bar) as f32;
    }
    let whole = beats.round();
    if whole >= 1.0 && whole < bar && (beats - whole).abs() <= 0.08 {
        return whole as f32;
    }
    if explicit_bpm && beats >= 1.0 {
        beats as f32
    } else {
        0.0
    }
}

/// Whether a project has nothing in it yet: no clip in any clip list, no note in any pattern, no
/// Playlist track with a mode or a name. Channels without notes and inserts don't count.
pub fn is_empty_song(song: &Song) -> bool {
    if !each_clip(song).is_empty() {
        return false;
    }
    for p in &song.patterns {
        if !p.notes.is_empty() {
            return false;
        }
    }
    for t in &song.playlist_tracks {
        if t.mode != PlaylistTrackMode::Unassigned || !t.name.is_empty() {
            return false;
        }
    }
    true
}

/// The pattern a Simple Instrument / Sampler track's notes are written into (round 190ds): the
/// pattern of the track's first pattern clip; with none, an empty `bars`-bar pattern named after
/// the track is made and placed at the song's start. -1 for a track that is not an Instrument /
/// Sampler track.
pub fn ensure_pattern(song: &mut Song, track: i32, bars: i32, mut made: Option<&mut bool>) -> i32 {
    if let Some(m) = made.as_mut() {
        **m = false;
    }
    if pattern_of(song, track) >= 0 {
        return pattern_of(song, track);
    }
    let kind = kind_of(song, track);
    if kind != Some(Kind::Instrument) && kind != Some(Kind::Sampler) {
        return -1;
    }
    let t = &song.playlist_tracks[track as usize];
    let channel = t.channel;
    let mut pattern = Pattern::default();
    pattern.name = if !t.name.is_empty() { t.name.clone() } else { song.channels[channel as usize].name.clone() };
    pattern.colour = song.channels[channel as usize].colour;
    pattern.length_ticks = bars.max(1) as i64 * song.bar_ticks();
    pattern.draft_length = true; // (round 190uf: bars to write into; once written, the notes' length)
    pattern.track_clip = lynx_core::song::trackclips::owns(song, track); // (round 190ne)
    song.patterns.push(pattern);
    let mut clip = Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = song.patterns.len() as i32 - 1;
    clip.track = track;
    clip.start = 0;
    clip.length = song.patterns.last().unwrap().effective_length(song.meter());
    song.playlist.push(clip);
    song.mode = PlayMode::Song;
    if let Some(m) = made {
        *m = true;
    }
    song.patterns.len() as i32 - 1
}

/// The pattern `ensure_pattern` would give without making one (-1: none yet)
pub fn pattern_of(song: &Song, track: i32) -> i32 {
    let kind = kind_of(song, track);
    if kind != Some(Kind::Instrument) && kind != Some(Kind::Sampler) {
        return -1;
    }
    let mut first: Option<&Clip> = Option::None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.track == track && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
            if first.is_none_or(|f| c.start < f.start) {
                first = Some(c);
            }
        }
    }
    first.map_or(-1, |c| c.pattern)
}

/// Round 190qp: the pattern the dock's Editor tab shows: the current pattern while a pattern clip
/// on the track plays it, else `pattern_of`. -1 as `pattern_of`.
pub fn editor_pattern(song: &Song, track: i32) -> i32 {
    let first = pattern_of(song, track);
    if first < 0 {
        return -1;
    }
    let current = song.current_pattern;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.track == track && c.pattern == current {
            return current;
        }
    }
    first
}

/// "Reset all tracks" (round 190fo): every Simple track's insert back to unity level and centre pan
/// (its effects, sends and channels stay). Returns how many inserts changed.
pub fn reset_levels(song: &mut Song) -> i32 {
    let mut changed = 0;
    for t in 0..song.playlist_tracks.len() as i32 {
        if kind_of(song, t).is_none() {
            continue;
        }
        let insert = insert_of(song, t);
        if !valid_insert(song, insert) {
            continue;
        }
        let m = &mut song.mixer.edit()[insert as usize];
        if m.volume != UNITY_FADER || m.pan != 0.0 {
            m.volume = UNITY_FADER;
            m.pan = 0.0;
            changed += 1;
        }
    }
    changed
}

// --- The Simple layout's shared sends (round 190fo / 190ot) -------------------------------------------

/// The insert named "Reverb" whose first effect is Atrium; -1 when there is none.
pub fn shared_reverb(song: &Song) -> i32 {
    for i in 1..song.mixer.size() as i32 {
        let m = &song.mixer[i as usize];
        if m.name == "Reverb" && !m.effects.is_empty() && m.effects[0].kind == EffectKind::Atrium {
            return i;
        }
    }
    -1
}

/// The shared Reverb insert, made the first time (a free insert, Atrium fully wet with a medium
/// room, to the Master). -1 when there is no free insert.
pub fn ensure_shared_reverb(song: &mut Song) -> i32 {
    let have = shared_reverb(song);
    if have >= 0 {
        return have;
    }
    let insert = trackmodes::free_mixer_track(song);
    if insert <= 0 || insert >= song.mixer.size() as i32 {
        return -1;
    }
    let mut fx = lynx_effect_registry::make_effect_slot(EffectKind::Atrium);
    // a return: only the reverb (Mix fully wet), a medium room, the lows kept out of it
    for (name, value) in [("Mix", 1.0f32), ("Decay", 0.44), ("Low cut", 0.2)] {
        let p = lynx_plugin_d::effect_presets::param_index_of(EffectKind::Atrium, name);
        if p >= 0 && (p as usize) < MAX_EFFECT_PARAMS {
            fx.params[p as usize] = value;
        }
    }
    let m = &mut song.mixer.edit()[insert as usize];
    m.name = "Reverb".to_string();
    m.colour = 0xFF5B7FA6;
    m.input_channel = -1;
    m.effects.push(fx);
    insert
}

fn bus_send(song: &Song, insert: i32, bus: i32) -> f32 {
    if bus < 0 || insert <= 0 || insert >= song.mixer.size() as i32 || insert == bus {
        return 0.0;
    }
    for s in &song.mixer[insert as usize].sends {
        if s.target == bus {
            return s.level;
        }
    }
    0.0
}

fn set_bus_send(song: &mut Song, insert: i32, level: f32, bus: i32) -> bool {
    if bus < 0 || bus == insert {
        return level <= 0.0;
    }
    let sends = &mut song.mixer.edit()[insert as usize].sends;
    if let Some(at) = sends.iter().position(|s| s.target == bus) {
        if level <= 0.0 {
            sends.remove(at);
        } else {
            sends[at].level = level;
        }
    } else if level > 0.0 {
        sends.push(MixerSend { target: bus, level, ..Default::default() });
    }
    true
}

/// A track's send level to the shared Reverb (0 without one).
pub fn reverb_send(song: &Song, insert: i32) -> f32 {
    bus_send(song, insert, shared_reverb(song))
}

/// Sets a track's send to the shared Reverb (linear gain 0…1; level 0 removes the send, and a send
/// at 0 never makes the insert).
pub fn set_reverb_send(song: &mut Song, insert: i32, level: f32) -> bool {
    if insert <= 0 || insert >= song.mixer.size() as i32 {
        return false;
    }
    let level = level.clamp(0.0, 1.0);
    let reverb = if level > 0.0 { ensure_shared_reverb(song) } else { shared_reverb(song) };
    if reverb < 0 || reverb == insert {
        return level <= 0.0;
    }
    set_bus_send(song, insert, level, reverb)
}

/// The insert named "Echo" whose first effect is Echoform; -1 when there is none.
pub fn shared_echo(song: &Song) -> i32 {
    for i in 1..song.mixer.size() as i32 {
        let m = &song.mixer[i as usize];
        if m.name == "Echo" && !m.effects.is_empty() && m.effects[0].kind == EffectKind::Echoform {
            return i;
        }
    }
    -1
}

// echoform::Param indices (core/EchoSuite.h: mix, style, syncL, noteL, timeL, syncR, noteR, ...).
const ECHO_MIX: usize = 0;
const ECHO_SYNC_L: usize = 2;
const ECHO_NOTE_L: usize = 3;
const ECHO_SYNC_R: usize = 5;
const ECHO_NOTE_R: usize = 6;
const ECHO_FEEDBACK: usize = 11;
const ECHO_LOW_CUT: usize = 17;
const ECHO_HIGH_CUT: usize = 18;

/// The shared Echo insert, made the first time (a free insert, Echoform fully wet, both sides a
/// dotted quarter note at the project's tempo, 35 % feedback, darker repeats without lows, to the
/// Master). -1 when there is no free insert.
pub fn ensure_shared_echo(song: &mut Song) -> i32 {
    let have = shared_echo(song);
    if have >= 0 {
        return have;
    }
    let insert = trackmodes::free_mixer_track(song);
    if insert <= 0 || insert >= song.mixer.size() as i32 {
        return -1;
    }
    let mut fx = lynx_effect_registry::make_effect_slot(EffectKind::Echoform);
    // a return: only the echoes (Mix fully wet); both sides a dotted quarter at the project's tempo
    // (Sync "dotted" = 0.75, Note 1/4 = 0.45), feedback 35 % (0 … 200 % over 0 … 1), the repeats a
    // little darker and without lows
    for (param, value) in [
        (ECHO_MIX, 1.0f32),
        (ECHO_SYNC_L, 0.75),
        (ECHO_NOTE_L, 0.45),
        (ECHO_SYNC_R, 0.75),
        (ECHO_NOTE_R, 0.45),
        (ECHO_FEEDBACK, 0.175),
        (ECHO_LOW_CUT, 0.15),
        (ECHO_HIGH_CUT, 0.5),
    ] {
        fx.params[param] = value;
    }
    let m = &mut song.mixer.edit()[insert as usize];
    m.name = "Echo".to_string();
    m.colour = 0xFF4F9A8C;
    m.input_channel = -1;
    m.effects.push(fx);
    insert
}

/// A track's send level to the shared Echo (0 without one).
pub fn echo_send(song: &Song, insert: i32) -> f32 {
    bus_send(song, insert, shared_echo(song))
}

/// Sets a track's send to the shared Echo (linear gain 0…1; level 0 removes the send).
pub fn set_echo_send(song: &mut Song, insert: i32, level: f32) -> bool {
    if insert <= 0 || insert >= song.mixer.size() as i32 {
        return false;
    }
    let level = level.clamp(0.0, 1.0);
    let bus = if level > 0.0 { ensure_shared_echo(song) } else { shared_echo(song) };
    set_bus_send(song, insert, level, bus)
}

// --- "Duck under..." (round 190ot): a Fruity Limiter keyed by the trigger's insert -------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuckStyle {
    Subtle,  // a gentle dip
    Pumping, // the classic pump (a new duck's start)
    Hard,    // the track nearly gone on each hit
}

/// "Subtle", "Pumping", "Hard" (English, for tr()).
pub fn duck_style_name(style: DuckStyle) -> &'static str {
    match style {
        DuckStyle::Subtle => "Subtle",
        DuckStyle::Pumping => "Pumping",
        DuckStyle::Hard => "Hard",
    }
}

/// The Amount the style sets: 0.3, 0.55, 0.85.
pub fn duck_amount(style: DuckStyle) -> f32 {
    match style {
        DuckStyle::Subtle => 0.3,
        DuckStyle::Pumping => 0.55,
        DuckStyle::Hard => 0.85,
    }
}

/// The duck slot of `insert` (a Fruity Limiter whose goal is goals::duck), −1 when there is none.
pub fn duck_slot(song: &Song, insert: i32) -> i32 {
    if !valid_insert(song, insert) {
        return -1;
    }
    let fx = &song.mixer[insert as usize].effects;
    for i in 0..fx.size() as i32 {
        let e = &fx[i as usize];
        if e.goal == lynx_plugin_d::goal_knobs::DUCK as u8 && e.kind == EffectKind::FruityLimiter {
            return i;
        }
    }
    -1
}

/// The insert the duck listens to, −1 when there is no duck (or it listens to nothing).
pub fn duck_trigger(song: &Song, insert: i32) -> i32 {
    let slot = duck_slot(song, insert);
    if slot < 0 {
        -1
    } else {
        song.mixer[insert as usize].effects[slot as usize].sidechain
    }
}

// the level-0 send `from` → `to` made for a side input goes when no effect of `to` listens to `from`
// any more (a send with a level is the user's own and stays)
fn drop_unused_sidechain_send(song: &mut Song, from: i32, to: i32) {
    if from <= 0 || from >= song.mixer.size() as i32 || !valid_insert(song, to) {
        return;
    }
    let listens = song.mixer[to as usize].effects.iter().any(|e| e.sidechain == from || e.sidechain2 == from);
    if listens {
        return;
    }
    let sends = &mut song.mixer.edit()[from as usize].sends;
    sends.retain(|s| !(s.target == to && s.level <= 0.0));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuckResult {
    Set,     // the track ducks under `trigger` (a new slot, or the old one re-keyed)
    Removed, // trigger < 0: the duck slot is gone, with the level-0 send it made when nothing else listens to it
    Cycle,   // `trigger` is fed by the track: a sidechain would make a loop; nothing changed
    Full,    // all 10 slots of the insert are taken; nothing changed
    Invalid, // no such insert, or trigger == insert
}

/// Ducks insert `insert` under insert `trigger` (−1: no duck). `amount` < 0 keeps the slot's Amount
/// (a new one starts at Pumping). A trigger changed from another insert takes that insert's level-0
/// send away when nothing else listens to it.
pub fn set_duck(song: &mut Song, insert: i32, trigger: i32, amount: f32) -> DuckResult {
    use lynx_core::song::mixerops::{remove_effect_keep_rows, sidechain_from, SidechainPick};
    if !valid_insert(song, insert) || trigger == insert || (trigger >= 0 && !valid_insert(song, trigger)) {
        return DuckResult::Invalid;
    }
    let mut slot = duck_slot(song, insert);
    let old = if slot >= 0 {
        song.mixer[insert as usize].effects[slot as usize].sidechain
    } else {
        -1
    };
    if trigger < 0 {
        if slot >= 0 {
            remove_effect_keep_rows(song, insert, slot);
            drop_unused_sidechain_send(song, old, insert);
        }
        return DuckResult::Removed;
    }
    if !song.routes(trigger, insert) && !song.can_route(trigger, insert) {
        return DuckResult::Cycle;
    }
    if slot < 0 {
        let at = song.mixer[insert as usize].effects.size() as i32;
        slot = insert_effect_at(
            song,
            insert,
            lynx_plugin_d::goal_knobs::make(lynx_plugin_d::goal_knobs::DUCK, amount),
            at,
        );
        if slot < 0 {
            return DuckResult::Full;
        }
    } else if amount >= 0.0 {
        let fx = &mut song.mixer.edit()[insert as usize].effects.edit()[slot as usize];
        lynx_plugin_d::goal_knobs::set_amount(fx, amount);
    }
    if sidechain_from(song, insert, slot as usize, trigger, false) != SidechainPick::Linked {
        return DuckResult::Invalid; // (checked above: not reached)
    }
    if old != trigger {
        drop_unused_sidechain_send(song, old, insert);
    }
    DuckResult::Set
}

// `detailchain::insertEffectAt` (core/DetailChain.h) — the same law `lynx_plugin_d::plugin_drop`
// carries privately; needed here to append the duck slot at the end of the chain.
fn insert_effect_at(song: &mut Song, track: i32, fx: lynx_core::song::mixer::EffectSlot, position: i32) -> i32 {
    use lynx_core::song::mixer::MAX_EFFECT_SLOTS;
    use lynx_core::song::mixerops::{effect_rows, move_effect_to_row};
    if track < 0 || track as usize >= song.mixer.size() {
        return -1;
    }
    let n = song.mixer[track as usize].effects.size() as i32;
    if n as usize >= MAX_EFFECT_SLOTS {
        return -1;
    }
    let max = MAX_EFFECT_SLOTS as i32;
    let position = position.clamp(0, n);
    let rows = effect_rows(&song.mixer[track as usize].effects);
    let row_at = |i: i32, rows: &[i32], n: i32| -> i32 {
        if i < 0 {
            -1
        } else if i >= n {
            max
        } else {
            rows[i as usize]
        }
    };

    if row_at(position, &rows, n) - row_at(position - 1, &rows, n) < 2 {
        let mut want = rows.clone();
        let mut done = false;
        // the effects from `position` on, one row further down each where needed
        {
            let mut next = row_at(position - 1, &rows, n) + 2;
            for i in position..n {
                want[i as usize] = rows[i as usize].max(next);
                next = want[i as usize] + 1;
            }
        }
        if position < n && want[(n - 1) as usize] < max {
            for i in (position..n).rev() {
                // (from the last: each target row is free)
                move_effect_to_row(song, track, i, want[i as usize]);
            }
            done = true;
        }
        if !done {
            want = rows.clone();
            let mut next = row_at(position, &rows, n) - 2;
            for i in (0..position).rev() {
                want[i as usize] = rows[i as usize].min(next);
                next = want[i as usize] - 1;
            }
            if position > 0 && want[0] >= 0 {
                for i in 0..position {
                    // (from the first: each target row is free)
                    move_effect_to_row(song, track, i, want[i as usize]);
                }
                done = true;
            }
        }
        if !done {
            // packed: rows 0.. with a hole at `position`
            for i in 0..n {
                move_effect_to_row(song, track, i, i);
            }
            for i in (position..n).rev() {
                move_effect_to_row(song, track, i, i + 1);
            }
        }
    }
    let after = effect_rows(&song.mixer[track as usize].effects);
    let row = if position == 0 {
        if n == 0 { 0 } else { (after[0] - 1).max(0) }
    } else {
        after[(position - 1) as usize] + 1
    };
    insert_effect_at_row_local(song, track, fx, row)
}

// `mixerops::insertEffectAtRow` as in the C++ (normalized rows + applyRows + tidyRows); the
// lynx-core `insert_effect_at_row` partitions on raw row fields (-1 = packed sorts last), which
// puts a new effect before packed ones instead of after.
fn tidy_rows_local(fx: &mut [lynx_core::song::mixer::EffectSlot]) {
    for (i, e) in fx.iter().enumerate() {
        if e.row != i as i32 && e.row != -1 {
            return;
        }
    }
    for e in fx.iter_mut() {
        e.row = -1;
    }
}

fn apply_rows_local(song: &mut Song, track: i32, rows: &[i32]) {
    let n = song.mixer[track as usize].effects.size();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| rows[i]); // (stable, as the C++)
    let mut at: Vec<usize> = (0..n).collect(); // at[position] = original index now there
    for pos in 0..n {
        let want = order[pos];
        let k = (pos..n).find(|&k| at[k] == want).unwrap();
        if k != pos {
            song.swap_effect_slots(track, pos as i32, k as i32); // (automations follow)
            at.swap(pos, k);
        }
    }
    let fx = &mut song.mixer.edit()[track as usize].effects.edit();
    for pos in 0..n {
        fx[pos].row = rows[at[pos]];
    }
    tidy_rows_local(fx);
}

fn insert_effect_at_row_local(song: &mut Song, track: i32, fx: lynx_core::song::mixer::EffectSlot, row: i32) -> i32 {
    use lynx_core::song::mixer::MAX_EFFECT_SLOTS;
    use lynx_core::song::mixerops::{effect_at_row, effect_rows};
    if track < 0 || track as usize >= song.mixer.size() || row < 0 || row as usize >= MAX_EFFECT_SLOTS {
        return -1;
    }
    if song.mixer[track as usize].effects.size() >= MAX_EFFECT_SLOTS || effect_at_row(&song.mixer[track as usize].effects, row) >= 0 {
        return -1;
    }
    let mut rows = effect_rows(&song.mixer[track as usize].effects);
    song.mixer.edit()[track as usize].effects.push(fx);
    rows.push(row);
    apply_rows_local(song, track, &rows);
    effect_at_row(&song.mixer[track as usize].effects, row)
}

/// Turns the duck's Amount knob; false without a duck.
pub fn set_duck_amount(song: &mut Song, insert: i32, amount: f32) -> bool {
    let slot = duck_slot(song, insert);
    if slot < 0 {
        return false;
    }
    let fx = &mut song.mixer.edit()[insert as usize].effects.edit()[slot as usize];
    lynx_plugin_d::goal_knobs::set_amount(fx, amount);
    true
}

/// "03_Lead Vox" → "Lead Vox", "01 Drums" → "Drums", "12-Bass" → "Bass"; anything else stays (a bare
/// number too).
pub fn stem_track_name(stem: &str) -> String {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < stem.len() && i < 3 && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i >= stem.len() || !(bytes[i] == b'_' || bytes[i] == b' ' || bytes[i] == b'-') {
        return stem.to_string();
    }
    let mut j = i;
    while j < stem.len() && (bytes[j] == b'_' || bytes[j] == b' ' || bytes[j] == b'-') {
        j += 1;
    }
    if j < stem.len() {
        stem[j..].to_string()
    } else {
        stem.to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FolderItem {
    pub path: String,
    pub name: String,
    pub midi: bool,
    pub muted: bool,
}

/// Round 190fo: a folder of stems and MIDI files brought in at once. `paths` are the folder's files
/// (any order, sub-folders allowed, '/' separated); the plan keeps the audio and MIDI files in name
/// order (the number first), names each track after its file without the number, skips the
/// "(all tracks)" MIDI file and the "<name> - mixdown" audio file of LYNX's export, and marks a MIDI
/// file whose track name an audio file also has (`muted`).
pub fn folder_plan(mut paths: Vec<String>) -> Vec<FolderItem> {
    fn lower(s: &str) -> String {
        s.chars().map(|c| c.to_ascii_lowercase()).collect()
    }
    fn file_name(p: &str) -> &str {
        match p.rfind('/') {
            Some(at) => &p[at + 1..],
            Option::None => p,
        }
    }
    fn stem_of(f: &str) -> &str {
        match f.rfind('.') {
            Some(dot) => &f[..dot],
            Option::None => f,
        }
    }
    fn ext_of(f: &str) -> String {
        match f.rfind('.') {
            Some(dot) => lower(&f[dot + 1..]),
            Option::None => String::new(),
        }
    }
    // natural order of the file names (01 < 2 < 10), then the path
    fn natural_less(a: &str, b: &str) -> bool {
        let x = lower(file_name(a));
        let y = lower(file_name(b));
        let (xb, yb) = (x.as_bytes(), y.as_bytes());
        let (mut i, mut j) = (0usize, 0usize);
        while i < xb.len() && j < yb.len() {
            if xb[i].is_ascii_digit() && yb[j].is_ascii_digit() {
                let (mut ei, mut ej) = (i, j);
                while ei < xb.len() && xb[ei].is_ascii_digit() {
                    ei += 1;
                }
                while ej < yb.len() && yb[ej].is_ascii_digit() {
                    ej += 1;
                }
                let nx: u64 = x[i..ei].parse().unwrap_or(0);
                let ny: u64 = y[j..ej].parse().unwrap_or(0);
                if nx != ny {
                    return nx < ny;
                }
                i = ei;
                j = ej;
                continue;
            }
            if xb[i] != yb[j] {
                return xb[i] < yb[j];
            }
            i += 1;
            j += 1;
        }
        if xb.len() - i != yb.len() - j {
            xb.len() - i < yb.len() - j
        } else {
            a < b
        }
    }
    paths.sort_by(|a, b| {
        if natural_less(a, b) {
            std::cmp::Ordering::Less
        } else if natural_less(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });

    let mut out: Vec<FolderItem> = Vec::new();
    let mut audio_names: Vec<String> = Vec::new();
    for p in &paths {
        let file = file_name(p);
        let ext = ext_of(file);
        if file.is_empty() || file.starts_with('.') {
            continue;
        }
        let midi = ext == "mid" || ext == "midi";
        if !midi && (ext == "speech" || !lynx_core::samplefiles::is_sample_extension(&ext)) {
            continue;
        }
        let stem = stem_of(file);
        if midi && lower(stem).contains("(all tracks)") {
            continue;
        }
        let stem_lower = lower(stem);
        if !midi && stem_lower.len() >= 9 && stem_lower.ends_with("- mixdown") {
            continue; // (LYNX's export puts the whole song beside the stems)
        }
        let item = FolderItem { path: p.clone(), name: stem_track_name(stem), midi, muted: false };
        if !midi {
            audio_names.push(lower(&item.name));
        }
        out.push(item);
    }
    for item in out.iter_mut() {
        if item.midi && audio_names.iter().any(|n| *n == lower(&item.name)) {
            item.muted = true;
        }
    }
    // audio first, then MIDI, each in name order (the stems are the song; the notes come after them)
    let mut audio: Vec<FolderItem> = Vec::new();
    let mut midis: Vec<FolderItem> = Vec::new();
    for item in out {
        if item.midi {
            midis.push(item);
        } else {
            audio.push(item);
        }
    }
    audio.extend(midis);
    audio
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::mixer::EffectSlot;
    use lynx_core::song::note::Note;
    use lynx_core::song::project::Arrangement;
    use lynx_core::song::{MixerTrack, PPQ};

    // tests/SimpleTracks184aTests.inc: a project as a new one starts: Master and a few free inserts
    fn fresh_song(inserts: i32) -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(inserts.max(0)));
        s
    }

    fn synth_channel(name: &str) -> ChannelDef {
        ChannelDef { name: name.to_string(), instrument: InstrumentKind::Synth, ..Default::default() }
    }

    fn sampler_channel(path: &str) -> ChannelDef {
        ChannelDef { name: "vox".to_string(), instrument: InstrumentKind::Sampler, sample_path: path.to_string(), ..Default::default() }
    }

    fn step_note(row: i32, start: i64) -> Note {
        Note { channel: row, key: 60, start, length: PPQ / 4, ..Default::default() }
    }

    fn audio_track(s: &mut Song, name: &str, file: &str) -> AddResult {
        let q = Request { kind: Kind::Audio, name: name.to_string(), audio_file: file.to_string(), audio_length: 8 * PPQ, ..Default::default() };
        add_track(s, &q)
    }

    #[test]
    fn simple184a_voice_track_is_an_audio_track_with_its_own_insert() {
        let mut s = fresh_song(4);
        let q = Request { kind: Kind::Voice, input: 1, ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(r.track, 0);
        assert_eq!(r.insert, 1);
        assert!(r.channels.is_empty());
        let t = &s.playlist_tracks[0];
        assert_eq!(t.mode, PlaylistTrackMode::Audio);
        assert_eq!(t.mixer_track, 1);
        assert_eq!(t.name, "Voice");
        assert_eq!(s.mixer[1].name, "Voice");
        assert_eq!(t.colour, default_colour(Kind::Voice));
        assert_eq!(s.mixer[1].colour, t.colour);
        assert_eq!(s.mixer[1].input_channel, 1);
        assert!(!s.mixer[1].input_stereo); // a microphone: mono
        assert_eq!(kind_of(&s, 0), Some(Kind::Audio));
        assert_eq!(insert_of(&s, 0), 1);
        assert_eq!(s.channels.size(), 0); // a recording makes its audio clip channel later
    }

    #[test]
    fn simple184a_audio_import_track_has_no_input() {
        let mut s = fresh_song(4);
        let q = Request { kind: Kind::Audio, name: "Loop 120".to_string(), ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(s.playlist_tracks[r.track as usize].name, "Loop 120");
        assert_eq!(s.mixer[r.insert as usize].input_channel, -1);
        assert_eq!(kind_of(&s, r.track), Some(Kind::Audio));
    }

    #[test]
    fn simple184a_instrument_track_owns_one_channel_and_one_insert() {
        let mut s = fresh_song(4);
        s.channels.push(synth_channel("Old")); // a channel already there (on the Master)
        let q = Request { kind: Kind::Instrument, channel: Some(synth_channel("Deep Sub")), ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(r.channels, vec![1]);
        assert_eq!(s.channels.size(), 2);
        let c = &s.channels[1];
        assert_eq!(c.name, "Instrument"); // the track's name, so track, channel and insert read the same
        assert_eq!(c.mixer_track, r.insert);
        assert_eq!(r.insert, 1);
        assert_eq!(c.colour, default_colour(Kind::Instrument));
        let t = &s.playlist_tracks[r.track as usize];
        assert_eq!(t.mode, PlaylistTrackMode::Instrument);
        assert_eq!(t.channel, 1);
        assert_eq!(t.mixer_track, 1);
        assert_eq!(s.mixer[1].name, "Instrument");
        assert_eq!(kind_of(&s, r.track), Some(Kind::Instrument));
        assert_eq!(insert_of(&s, r.track), 1);
        assert_eq!(s.channels[0].mixer_track, 0); // the other channel is untouched
    }

    #[test]
    fn simple184a_sampler_track_needs_a_sampler_channel() {
        let mut s = fresh_song(4);
        let mut q = Request { kind: Kind::Sampler, channel: Some(sampler_channel("C:/samples/vox.wav")), ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(kind_of(&s, r.track), Some(Kind::Sampler));
        assert_eq!(s.channels[r.channels[0] as usize].sample_path, "C:/samples/vox.wav");
        assert_eq!(s.playlist_tracks[r.track as usize].name, "Sampler");

        let (channels, tracks) = (s.channels.size(), s.playlist_tracks.clone());
        q.channel = Some(synth_channel("Synth"));
        let r = add_track(&mut s, &q);
        assert_eq!(r.error, TrackError::NoChannel);
        assert_eq!(s.channels.size(), channels);
        assert_eq!(s.playlist_tracks, tracks);
    }

    #[test]
    fn simple184a_instrument_errors_leave_the_song_alone() {
        let mut s = fresh_song(4);
        let mut q = Request { kind: Kind::Instrument, ..Default::default() };
        assert_eq!(add_track(&mut s, &q).error, TrackError::NoChannel);
        let mut clip = synth_channel("Synth");
        clip.instrument = InstrumentKind::AudioClip;
        q.channel = Some(clip);
        assert_eq!(add_track(&mut s, &q).error, TrackError::NotAnInstrument);
        assert_eq!(s.channels.size(), 0);
        assert!(s.playlist_tracks.is_empty());
        assert_eq!(s.mixer.size(), 5);
    }

    #[test]
    fn simple184a_mixer_full_is_refused_without_a_trace() {
        use lynx_core::song::MAX_MIXER_TRACKS;
        // every insert in use and the mixer at FL's maximum: nothing can be linked
        let mut s = fresh_song(MAX_MIXER_TRACKS - 1);
        for i in 1..MAX_MIXER_TRACKS {
            let mut c = synth_channel("Synth");
            c.mixer_track = i;
            s.channels.push(c);
        }
        let before = (s.channels.size(), s.playlist_tracks.clone(), s.mixer.size(), s.channel_groups.clone(), s.patterns.len());
        let mut q = Request { kind: Kind::Voice, ..Default::default() };
        assert_eq!(add_track(&mut s, &q).error, TrackError::MixerFull);
        q.kind = Kind::Instrument;
        q.channel = Some(synth_channel("Synth"));
        assert_eq!(add_track(&mut s, &q).error, TrackError::MixerFull);
        q.kind = Kind::Drums;
        q.channel = Option::None;
        q.kit = vec![synth_channel("Kick")];
        assert_eq!(add_track(&mut s, &q).error, TrackError::MixerFull);
        assert_eq!(s.channels.size(), before.0);
        assert_eq!(s.playlist_tracks, before.1);
        assert_eq!(s.mixer.size(), before.2);
        assert_eq!(s.channel_groups, before.3);
        assert_eq!(s.patterns.len(), before.4);
    }

    #[test]
    fn simple184a_a_new_insert_is_added_when_none_is_free() {
        let mut s = fresh_song(1);
        let mut q = Request { kind: Kind::Guitar, ..Default::default() };
        assert_eq!(add_track(&mut s, &q).insert, 1);
        q.kind = Kind::Bass;
        let r = add_track(&mut s, &q);
        assert!(r.ok() && r.insert == 2 && s.mixer.size() == 3);
        assert_eq!(s.mixer[2].name, "Bass");
        assert_eq!(r.track, 1);
    }

    #[test]
    fn simple184a_drums_are_a_kit_group_on_one_insert() {
        let mut s = fresh_song(4);
        s.channels.push(synth_channel("Lead")); // channel 0, on the Master
        let mut kit: Vec<ChannelDef> = ["Kick", "Snare", "Hat"]
            .iter()
            .map(|name| ChannelDef { instrument: InstrumentKind::Sampler, ..synth_channel(name) })
            .collect();
        let mut beat = Pattern::default();
        beat.notes = CowVector::from_vec(vec![
            step_note(0, 0),
            step_note(2, PPQ / 2),
            step_note(1, PPQ),
            step_note(7, PPQ),
            step_note(0, 2 * PPQ),
        ]); // row 7: none
        let mut q = Request { kind: Kind::Drums, kit: std::mem::take(&mut kit), pattern: Some(beat), ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(r.channels, vec![1, 2, 3]);
        assert_eq!(r.insert, 1);
        for ch in &r.channels {
            assert_eq!(s.channels[*ch as usize].mixer_track, 1); // ONE insert for the whole kit
            assert_eq!(s.channels[*ch as usize].group, r.group);
        }
        assert_eq!(s.channels[1].name, "Kick");
        assert_eq!(s.channels[3].name, "Hat"); // rows keep their sounds' names
        assert!(r.group >= 0 && s.channel_groups[r.group as usize] == "Drums");
        let p = &s.patterns[r.pattern as usize];
        assert_eq!(p.name, "Drums");
        assert_eq!(p.notes.size(), 4); // the note on a missing row is dropped
        assert_eq!(p.notes[0].channel, 1);
        assert_eq!(p.notes[1].channel, 3);
        assert_eq!(p.notes[2].channel, 2);
        assert_eq!(p.notes[3].channel, 1);
        // the pattern is placed at the song's start on the track
        assert_eq!(s.playlist.size(), 1);
        assert_eq!(s.playlist[0].track, r.track);
        assert_eq!(s.playlist[0].start, 0);
        assert_eq!(s.playlist[0].pattern, r.pattern);
        assert_eq!(s.playlist[0].length, 4 * PPQ);
        let t = &s.playlist_tracks[r.track as usize];
        assert_eq!(t.mode, PlaylistTrackMode::Audio);
        assert_eq!(t.mixer_track, 1);
        assert_eq!(s.mixer[1].name, "Drums");
        assert_eq!(kind_of(&s, r.track), Some(Kind::Drums));
        assert_eq!(insert_of(&s, r.track), 1);
        assert_eq!(s.channels[0].mixer_track, 0);

        // an empty starter: one empty bar, and the track still knows its insert
        let empty = Request { kind: Kind::Drums, kit: vec![synth_channel("Kick")], ..Default::default() };
        let e = add_track(&mut s, &empty);
        assert!(e.ok() && e.track == 1 && e.insert == 2);
        assert!(s.patterns[e.pattern as usize].notes.is_empty());
        assert_eq!(s.playlist[s.playlist.size() - 1].length, 4 * PPQ);
        assert_eq!(s.playlist_tracks[1].name, "Drums 2");
        assert_eq!(s.channel_groups[e.group as usize], "Drums 2");
        assert_eq!(kind_of(&s, 1), Some(Kind::Drums));
        let _ = &mut q;
    }

    #[test]
    fn simple184a_next_empty_track_skips_used_ones() {
        let mut s = fresh_song(4);
        assert_eq!(next_empty_track(&s), 0);
        s.playlist.push(Clip { track: 0, length: PPQ, ..Default::default() });
        assert_eq!(next_empty_track(&s), 1);
        s.playlist_tracks.resize(3, Default::default());
        s.playlist_tracks[1].name = "Named".to_string();
        assert_eq!(next_empty_track(&s), 2);
        // a clip in another arrangement counts too
        s.arrangements.push(Arrangement::default());
        s.arrangements[1].clips.push(Clip { pattern: 0, track: 2, start: 0, length: PPQ, ..Default::default() });
        assert_eq!(next_empty_track(&s), 3);
        // an FL project's track with a mode but no clips is taken
        s.playlist_tracks.resize(4, Default::default());
        s.playlist_tracks[3].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[3].mixer_track = 1;
        assert_eq!(next_empty_track(&s), 4);
    }

    #[test]
    fn simple184a_rename_changes_track_insert_and_channel_together() {
        let mut s = fresh_song(4);
        let mut q = Request { kind: Kind::Instrument, channel: Some(synth_channel("Synth")), ..Default::default() };
        let keys = add_track(&mut s, &q);
        q.kind = Kind::Drums;
        q.channel = Option::None;
        q.kit = vec![synth_channel("Kick"), synth_channel("Snare")];
        let drums = add_track(&mut s, &q);
        q.kind = Kind::Voice;
        q.kit = Vec::new();
        let voice = add_track(&mut s, &q);

        assert_eq!(rename(&mut s, keys.track, "Bass"), "Bass");
        assert_eq!(s.playlist_tracks[keys.track as usize].name, "Bass");
        assert_eq!(s.channels[keys.channels[0] as usize].name, "Bass");
        assert_eq!(s.mixer[keys.insert as usize].name, "Bass");

        assert_eq!(rename(&mut s, drums.track, "Beat"), "Beat");
        assert_eq!(s.mixer[drums.insert as usize].name, "Beat");
        assert_eq!(s.channel_groups[drums.group as usize], "Beat");
        assert_eq!(s.patterns[drums.pattern as usize].name, "Beat");
        assert_eq!(s.channels[drums.channels[0] as usize].name, "Kick"); // the kit's rows keep their names

        // a name another track has is numbered
        assert_eq!(rename(&mut s, voice.track, "Beat"), "Beat 2");
        assert_eq!(s.mixer[voice.insert as usize].name, "Beat 2");
        // empty: ignored
        assert!(rename(&mut s, voice.track, "").is_empty());
        assert_eq!(s.playlist_tracks[voice.track as usize].name, "Beat 2");
    }

    #[test]
    fn simple184a_kind_of_other_tracks() {
        let mut s = fresh_song(4);
        assert_eq!(kind_of(&s, 0), Option::None); // no such track yet
        assert_eq!(insert_of(&s, 0), -1);
        s.playlist_tracks.resize(2, Default::default());
        assert_eq!(kind_of(&s, 0), Option::None); // an FL track without a mode
        s.playlist_tracks[1].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[1].mixer_track = 9; // gone
        assert_eq!(kind_of(&s, 1), Option::None);
        assert_eq!(insert_of(&s, 1), -1);
        // an audio track whose insert only holds audio clip channels is audio, not drums
        s.playlist_tracks[1].mixer_track = 2;
        let mut clip_channel = synth_channel("take");
        clip_channel.instrument = InstrumentKind::AudioClip;
        clip_channel.mixer_track = 2;
        s.channels.push(clip_channel);
        assert_eq!(kind_of(&s, 1), Some(Kind::Audio));
    }

    #[test]
    fn simple184a_kinds_names_and_colours() {
        let all = [Kind::Voice, Kind::Instrument, Kind::Drums, Kind::Sampler, Kind::Guitar, Kind::Bass, Kind::Audio];
        for a in all {
            assert!(!default_name(a).is_empty());
            assert_eq!(default_colour(a) >> 24, 0xFF);
            for b in all {
                if a != b {
                    assert_ne!(default_colour(a), default_colour(b));
                    assert_ne!(default_name(a), default_name(b));
                }
            }
        }
        assert!(is_audio_kind(Kind::Voice) && is_audio_kind(Kind::Guitar) && is_audio_kind(Kind::Bass) && is_audio_kind(Kind::Audio));
        assert!(!is_audio_kind(Kind::Instrument) && !is_audio_kind(Kind::Drums) && !is_audio_kind(Kind::Sampler));
    }

    // tests/Simple190uqTests.inc: simple190uq_the_plus_row_is_under_the_last_track
    #[test]
    fn simple190uq_the_plus_row_is_under_the_last_track() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        assert_eq!(append_track(&s), 0);
        s.playlist.push(Clip { kind: ClipKind::Pattern, track: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, track: 2, ..Default::default() }); // (a clip moved two rows down)
        assert_eq!(next_empty_track(&s), 1);
        assert_eq!(append_track(&s), 3);
        assert_eq!(rows_shown(&s, 500), 4);
        let q = Request { kind: Kind::Voice, ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok() && r.track == 3); // a new track goes under the last one, not into the gap
        // a named track below counts as used
        s.playlist_tracks.resize(10, Default::default());
        s.playlist_tracks[8].name = "Later".to_string();
        assert_eq!(append_track(&s), 9);
    }

    // tests/SimpleChooser184aTests.inc: simple190p_a_loop_keeps_time (the tempo half)
    #[test]
    fn simple190p_loop_beats_and_tempo_in_name() {
        let mut said = false;
        assert_eq!(tempo_in_name("DL1_102_Dm_Regulators_Stack_Verse.wav", Some(&mut said)), 102.0);
        assert!(!said);
        assert_eq!(tempo_in_name("Funky Guitar 98.wav", Option::None), 98.0);
        assert_eq!(tempo_in_name("Break Scatty 174 bpm.wav", Some(&mut said)), 174.0);
        assert!(said);
        assert_eq!(tempo_in_name("loop_128BPM", Option::None), 128.0);
        assert_eq!(tempo_in_name("808 Kick 01.wav", Option::None), 0.0); // out of range, too short
        assert_eq!(tempo_in_name("Chord Dm7 4bars.wav", Option::None), 0.0); // numbers inside words
        assert_eq!(tempo_in_name("Lead vocal.wav", Option::None), 0.0);
        assert_eq!(tempo_in_name("120.wav", Option::None), 120.0);
        assert_eq!(tempo_in_name("Take 1200.wav", Option::None), 0.0);
        let m44 = Meter::new(4, 4);
        assert_eq!(loop_beats("DL1_102_Dm_Regulators_Stack_Verse.wav", 16.0 * 60.0 / 102.0, 0.0, m44), 16.0);
        assert_eq!(loop_beats("Funky Guitar 98.wav", 8.0 * 60.0 / 98.0 + 0.05, 0.0, m44), 8.0); // a little padding
        assert_eq!(loop_beats("Waltz 90.wav", 6.0 * 60.0 / 90.0, 0.0, Meter::new(3, 4)), 6.0);
        assert_eq!(loop_beats("Hat 120.wav", 0.5, 0.0, m44), 1.0); // one beat
        assert_eq!(loop_beats("Hat 120.wav", 1.0, 0.0, m44), 2.0); // half a bar
        assert_eq!(loop_beats("Take 90.wav", 13.7, 0.0, m44), 0.0);
        assert_eq!(loop_beats("Lead vocal.wav", 8.0, 0.0, m44), 0.0);
        assert_eq!(loop_beats("My song 120.wav", 180.0, 0.0, m44), 0.0);
        assert!((loop_beats("Pad 100 bpm.wav", 10.5, 0.0, m44) - 17.5).abs() < 1.0e-4); // "bpm" keeps a loop with a tail
        assert_eq!(loop_beats("Pad 100 bpm.wav", 10.5, 8.0, m44), 8.0); // the ACID beat count wins
        assert_eq!(loop_beats("anything.wav", 4.0, 8.0, m44), 8.0);
        assert_eq!(loop_beats("Song 100 bpm.wav", 200.0, 0.0, m44), 0.0); // long files are left alone
        assert_eq!(loop_beats("anything.wav", 0.0, 8.0, m44), 0.0);
        // the track: the channel is stretched to the beats with its pitch kept, and the clip is that long
        let mut s = Song::default();
        s.mixer.resize(3, MixerTrack::default());
        let q = Request {
            kind: Kind::Audio,
            audio_file: "D:/loops/DL1_102_Dm_Regulators_Stack_Verse.wav".to_string(),
            audio_length: 13 * PPQ,
            audio_beats: 16.0,
            ..Default::default()
        };
        let r = add_track(&mut s, &q);
        assert!(r.ok() && r.channels.len() == 1);
        let c = &s.channels[r.channels[0] as usize];
        assert_eq!(c.sampler.stretch_beats, 16.0);
        assert!(c.sampler.keep_pitch);
        assert_eq!(s.playlist.size(), 1);
        assert_eq!(s.playlist[0].length, 16 * PPQ);
    }

    // tests/SimplePads190foTests.inc: simple190fo_folder_of_stems_and_midi (stem names + folder plan)
    #[test]
    fn simple190fo_folder_of_stems_and_midi() {
        assert_eq!(stem_track_name("03_Lead Vox"), "Lead Vox");
        assert_eq!(stem_track_name("01 Drums"), "Drums");
        assert_eq!(stem_track_name("12-Bass"), "Bass");
        assert_eq!(stem_track_name("2024"), "2024");
        assert_eq!(stem_track_name("Kick 808"), "Kick 808");
        assert_eq!(stem_track_name("1999_"), "1999_");
        // the other app's "download stems": NN_name, in number order (10 after 9)
        let bl = folder_plan(vec!["10_Pad.wav".into(), "02_Bass.m4a".into(), "01_Drums.wav".into(), "09_Keys.wav".into(), "notes.txt".into(), ".DS_Store".into()]);
        assert_eq!(bl.len(), 4);
        assert_eq!(bl[0].name, "Drums");
        assert_eq!(bl[1].name, "Bass");
        assert_eq!(bl[2].name, "Keys");
        assert_eq!(bl[3].name, "Pad");
        assert!(!bl[0].midi && !bl[0].muted);
        // LYNX's own export for other apps: Stems/ and MIDI/, the "(all tracks)" file and the mixdown left out, a MIDI
        // file whose stem is there comes in muted, one with no stem doesn't
        let ly = folder_plan(vec![
            "MIDI/02 Keys.mid".into(),
            "Stems/01 Drums.wav".into(),
            "Stems/02 Keys.wav".into(),
            "MIDI/My song (all tracks).mid".into(),
            "My song - mixdown.wav".into(),
            "README.txt".into(),
            "MIDI/03 Lead.mid".into(),
        ]);
        assert_eq!(ly.len(), 4);
        assert_eq!(ly[0].path, "Stems/01 Drums.wav");
        assert_eq!(ly[1].path, "Stems/02 Keys.wav"); // (audio first)
        assert!(ly[2].midi && ly[2].name == "Keys" && ly[2].muted);
        assert!(ly[3].midi && ly[3].name == "Lead" && !ly[3].muted);
        assert!(folder_plan(vec![]).is_empty() && folder_plan(vec!["a.txt".into(), "b.pdf".into()]).is_empty());
    }

    // tests/SimpleDuck190otTests.inc: simpleduck190ot_duck_under_makes_fl_sidechain_routing
    #[test]
    fn simpleduck190ot_duck_under_makes_fl_sidechain_routing() {
        let mut s = fresh_song(4);
        let kick = audio_track(&mut s, "Kick", "kick.wav").insert;
        let pad = audio_track(&mut s, "Pad", "pad.wav").insert;
        assert!(kick > 0 && pad > 0 && kick != pad);
        assert!(duck_slot(&s, pad) < 0 && duck_trigger(&s, pad) == -1);

        // a chain already there: the duck goes last
        s.mixer.edit()[pad as usize].effects.push(lynx_effect_registry::make_effect_slot(EffectKind::Eq));
        assert_eq!(set_duck(&mut s, pad, kick, -1.0), DuckResult::Set);
        let slot = duck_slot(&s, pad);
        assert_eq!(slot, 1);
        let fx = &s.mixer[pad as usize].effects[slot as usize];
        assert_eq!(fx.kind, EffectKind::FruityLimiter);
        assert_eq!(fx.goal, lynx_plugin_d::goal_knobs::DUCK as u8);
        assert!(lynx_plugin_d::goal_knobs::active(fx));
        assert_eq!(fx.sidechain, kick);
        assert!((fx.goal_amount - duck_amount(DuckStyle::Pumping)).abs() < 1.0e-6);
        assert_eq!(duck_trigger(&s, pad), kick);
        // FL's "Sidechain to this track": a level-0 send, the kick still on the Master
        assert!(s.routes(kick, pad) && s.route_level(kick, pad) == 0.0 && s.mixer[kick as usize].to_master);
        assert_eq!(lynx_core::song::mixerops::sole_sidechain_sender(&s, pad), kick);
        assert_eq!(lynx_core::song::mixerops::sidechain_index_of(&s, pad, kick), 1);

        // the styles and the knob
        assert!(set_duck_amount(&mut s, pad, duck_amount(DuckStyle::Hard)));
        assert!((s.mixer[pad as usize].effects[slot as usize].goal_amount - 0.85).abs() < 1.0e-6);
        assert!(!set_duck_amount(&mut s, kick, 0.5)); // (no duck there)
        assert_eq!(duck_style_name(DuckStyle::Subtle), "Subtle");
        assert!(duck_amount(DuckStyle::Subtle) < duck_amount(DuckStyle::Pumping));

        // another trigger: the slot is re-keyed (Amount kept), the kick's level-0 send goes; the third track's comes
        let hat = audio_track(&mut s, "Hat", "pad.wav").insert;
        assert_eq!(set_duck(&mut s, pad, hat, -1.0), DuckResult::Set);
        assert_eq!(duck_slot(&s, pad), slot);
        assert_eq!(duck_trigger(&s, pad), hat);
        assert!((s.mixer[pad as usize].effects[slot as usize].goal_amount - 0.85).abs() < 1.0e-6);
        assert!(!s.routes(kick, pad) && s.routes(hat, pad) && s.route_level(hat, pad) == 0.0);

        // a send with a level of the user's own is kept when the duck goes
        s.set_route_level(hat, pad, 0.5);
        assert_eq!(set_duck(&mut s, pad, -1, -1.0), DuckResult::Removed);
        assert!(duck_slot(&s, pad) < 0 && s.mixer[pad as usize].effects.size() == 1 && s.routes(hat, pad));
        // ... and a level-0 one made for the duck goes with it
        assert_eq!(set_duck(&mut s, pad, kick, -1.0), DuckResult::Set);
        assert!(s.routes(kick, pad));
        assert_eq!(set_duck(&mut s, pad, -1, -1.0), DuckResult::Removed);
        assert!(!s.routes(kick, pad));
        assert_eq!(set_duck(&mut s, pad, -1, -1.0), DuckResult::Removed); // (nothing to remove: fine)

        // a loop: the pad feeds the kick, so the kick cannot key the pad; nothing changes
        s.set_route(pad, kick, true, 1.0);
        let before = s.mixer.clone();
        assert_eq!(set_duck(&mut s, pad, kick, -1.0), DuckResult::Cycle);
        assert_eq!(s.mixer, before);
        assert_eq!(set_duck(&mut s, pad, pad, -1.0), DuckResult::Invalid);
        assert_eq!(set_duck(&mut s, 99, kick, -1.0), DuckResult::Invalid);

        // a full chain: nothing changes
        let mut f = fresh_song(4);
        let k2 = audio_track(&mut f, "Kick", "kick.wav").insert;
        let p2 = audio_track(&mut f, "Pad", "pad.wav").insert;
        for _ in 0..lynx_core::song::MAX_EFFECT_SLOTS {
            f.mixer.edit()[p2 as usize].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        }
        let full = f.mixer.clone();
        assert_eq!(set_duck(&mut f, p2, k2, -1.0), DuckResult::Full);
        assert_eq!(f.mixer, full);
    }

    // tests/SimpleDuck190otTests.inc: simpleduck190ot_echo_send_is_a_shared_insert
    #[test]
    fn simpleduck190ot_echo_send_is_a_shared_insert() {
        let mut s = fresh_song(4);
        let kick = audio_track(&mut s, "Kick", "kick.wav").insert;
        let pad = audio_track(&mut s, "Pad", "pad.wav").insert;
        // a send at 0 makes no insert
        let mixer_before = s.mixer.clone();
        assert!(set_echo_send(&mut s, pad, 0.0));
        assert_eq!(s.mixer, mixer_before);
        assert_eq!(shared_echo(&s), -1);
        assert_eq!(echo_send(&s, pad), 0.0);
        // the first send makes the Echo insert: Echoform fully wet, a dotted quarter on both sides, 35 % feedback
        assert!(set_echo_send(&mut s, pad, 0.4));
        let echo = shared_echo(&s);
        assert!(echo > 0 && echo != kick && echo != pad);
        assert_eq!(s.mixer[echo as usize].name, "Echo");
        let fx = &s.mixer[echo as usize].effects[0];
        assert_eq!(fx.kind, EffectKind::Echoform);
        assert_eq!(fx.params[ECHO_MIX], 1.0);
        assert_eq!(fx.params[ECHO_SYNC_L], 0.75);
        assert_eq!(fx.params[ECHO_NOTE_L], 0.45);
        assert_eq!(fx.params[ECHO_SYNC_R], 0.75);
        assert_eq!(fx.params[ECHO_NOTE_R], 0.45);
        assert_eq!(fx.params[ECHO_FEEDBACK], 0.175);
        assert_eq!(fx.params[ECHO_LOW_CUT], 0.15);
        assert_eq!(fx.params[ECHO_HIGH_CUT], 0.5);
        assert!(s.mixer[echo as usize].to_master && s.mixer[echo as usize].input_channel == -1);
        // an ordinary FL send from the track's insert
        assert!(s.routes(pad, echo) && (s.route_level(pad, echo) - 0.4).abs() < 1.0e-6 && (echo_send(&s, pad) - 0.4).abs() < 1.0e-6);
        // a second track shares it; the echo is not a Simple track
        assert!(set_echo_send(&mut s, kick, 0.2) && shared_echo(&s) == echo && s.routes(kick, echo));
        for t in 0..s.playlist_tracks.len() as i32 {
            assert_ne!(insert_of(&s, t), echo);
        }
        // the Echo and the Reverb are two inserts
        assert!(set_reverb_send(&mut s, pad, 0.3));
        let reverb = shared_reverb(&s);
        assert!(reverb > 0 && reverb != echo);
        assert_eq!(s.mixer[reverb as usize].effects[0].kind, EffectKind::Atrium);
        assert_eq!(s.mixer[reverb as usize].effects[0].params[lynx_plugin_d::effect_presets::param_index_of(EffectKind::Atrium, "Mix") as usize], 1.0);
        // 0 removes the send, the insert stays (the other track still uses it)
        assert!(set_echo_send(&mut s, pad, 0.0) && !s.routes(pad, echo) && shared_echo(&s) == echo);
        // the echo cannot send into itself
        assert!(!set_echo_send(&mut s, echo, 0.5) || !s.routes(echo, echo));
    }

    // ensurePattern / editorPattern (round 190ds / 190qp) over an Instrument track with notes
    #[test]
    fn ensure_pattern_makes_and_reuses_the_tracks_pattern() {
        let mut s = fresh_song(4);
        let mut q = Request { kind: Kind::Instrument, channel: Some(synth_channel("Synth")), ..Default::default() };
        let r = add_track(&mut s, &q);
        assert!(r.ok());
        assert_eq!(pattern_of(&s, r.track), -1);
        let mut made = false;
        let p = ensure_pattern(&mut s, r.track, 4, Some(&mut made));
        assert!(made && p >= 0);
        assert_eq!(pattern_of(&s, r.track), p);
        assert_eq!(editor_pattern(&s, r.track), p);
        let mut made2 = true;
        assert_eq!(ensure_pattern(&mut s, r.track, 4, Some(&mut made2)), p);
        assert!(!made2);
        assert_eq!(s.patterns.len(), 1);
        assert_eq!(s.patterns[p as usize].length_ticks, 4 * s.bar_ticks());
        assert!(s.patterns[p as usize].draft_length);
        // notes placed by addTrack with a pattern land on the same track's first clip
        q.pattern = Some(Pattern { notes: CowVector::from_vec(vec![step_note(0, 0)]), ..Default::default() });
        let r2 = add_track(&mut s, &q);
        assert!(r2.ok() && r2.pattern >= 0);
        assert_eq!(pattern_of(&s, r2.track), r2.pattern);
        assert_eq!(s.patterns[r2.pattern as usize].notes[0].channel, r2.channels[0]);
        // not an Instrument track: -1
        let v = add_track(&mut s, &Request { kind: Kind::Voice, ..Default::default() });
        assert_eq!(ensure_pattern(&mut s, v.track, 4, Option::None), -1);
    }
}
