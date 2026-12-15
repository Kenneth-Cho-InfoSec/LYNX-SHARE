//! Port of `src/core/QuickRender.h` / `.cpp`: FL's renders that come back into the project as
//! audio clips, and the Playlist exports per track (REA round 168e): Patterns › "Quick render as
//! audio clip" / "Render as audio clip..." / "Render and replace...", Tools › "Consolidate
//! playlist selection", the Playlist track menu's "Consolidate this track", File › Export ›
//! "All playlist tracks" / "All playlist track groups", and File › Export › "Project bones...".
//! The plain logic only: which clips are rendered, over which range, and what the project looks
//! like afterwards. The renders themselves are the engine's.
//!
//! `export_bundle`'s `SongQuickRender` is the narrow boundary its plan needs (clips only);
//! this module is the full C++ surface, `Plan`/`Result`/`Start` included. Where the C++ takes a
//! `Plan&` out-parameter, the Rust functions return `(Result, Plan)`.

use lynx_core::song::automation::AutomationTargetKind;
use lynx_core::song::channel::{ChannelDef, InstrumentKind, AUDIO_CLIP_DECLICK_MODE, AUDIO_CLIP_UNITY_VOLUME};
use lynx_core::song::clip::{split_clip, Clip, ClipKind};
use lynx_core::song::meter::PPQ;
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::noteedit;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;

use crate::effect_names::effect_kind_name;

/// `quickrender::Result` (the render window's refusal reasons, FL's dialogs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Result {
    Ok,
    Empty,           // "Track is empty|This track doesn't produce audio (or is completely muted)..."
    NothingSelected, // "Nothing selected|There is no unmuted playlist selection to consolidate."
    TempoEvents,     // "Can't consolidate|One of the selected pattern clips contain tempo events..."
    NoFreeTrack,     // "Error|Can't create new playlist track !"
}

/// Where the render starts: the song start, the first clip ("From track start" / "From selection
/// start"), or the Playlist's time selection. `quickrender::Start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    SongStart,
    ClipStart,
    TimeSelection,
}

/// `quickrender::Plan`: what is rendered (unmuted, on unmuted tracks) and over which range.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub clips: Vec<i32>, // indices into song.playlist
    pub top_track: i32,  // the highest track of those clips (where the new track goes)
    pub start: i64,      // the render range (ticks)
    pub end: i64,
    pub time_selection: bool, // the range is the time selection: the clips are cut at its edges
    pub name: String,         // the file / channel name ("<source> (consolidated)", "<track> (consolidated)")
    pub colour: u32,          // the new channel's colour (the first clip's source)
}

fn track_name(song: &Song, track: i32) -> String {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() && !song.playlist_tracks[track as usize].name.is_empty() {
        return song.playlist_tracks[track as usize].name.clone();
    }
    format!("Track {}", track + 1)
}

fn is_automation(c: &Clip) -> bool {
    c.kind == ClipKind::Automation
}

/// The name of what a clip plays: the channel of an audio clip, the pattern of a pattern clip.
fn source_name(song: &Song, c: &Clip) -> String {
    if c.kind == ClipKind::Audio && c.channel >= 0 && (c.channel as usize) < song.channels.len() {
        return song.channels[c.channel as usize].name.clone();
    }
    if c.kind == ClipKind::Pattern {
        return pattern_name(song, c.pattern);
    }
    String::new()
}

/// The colour of what a clip plays (the pattern's, for a pattern clip; 0 otherwise).
fn source_colour(song: &Song, c: &Clip) -> u32 {
    if c.kind == ClipKind::Audio && c.channel >= 0 && (c.channel as usize) < song.channels.len() {
        return song.channels[c.channel as usize].colour;
    }
    if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
        return song.patterns[c.pattern as usize].colour;
    }
    0
}

/// FL refuses pattern clips whose pattern has tempo events.
fn has_tempo_events(song: &Song, c: &Clip) -> bool {
    if c.kind != ClipKind::Pattern || c.pattern < 0 || (c.pattern as usize) >= song.patterns.len() {
        return false;
    }
    song.patterns[c.pattern as usize]
        .events
        .iter()
        .any(|lane| lane.target.kind == AutomationTargetKind::Tempo && !lane.events.is_empty())
}

fn plays(song: &Song, c: &Clip) -> bool {
    !c.muted && c.length > 0 && !song.is_track_muted(c.track)
}

fn finish(song: &Song, plan: &mut Plan, from_song_start: bool, empty_result: Result) -> Result {
    if plan.clips.is_empty() {
        return empty_result;
    }

    let mut first = i64::MAX;
    let mut last: i64 = 0;
    plan.top_track = i32::MAX;
    for &i in &plan.clips {
        let c = &song.playlist[i as usize];
        if has_tempo_events(song, c) {
            return Result::TempoEvents;
        }
        first = first.min(c.start);
        last = last.max(c.end());
        plan.top_track = plan.top_track.min(c.track);
    }

    let c0 = &song.playlist[plan.clips[0] as usize];
    if plan.name.is_empty() {
        plan.name = format!("{} (consolidated)", source_name(song, c0));
    }
    plan.colour = source_colour(song, c0);

    // FL: a time selection is the range; otherwise the clips' extent, from 0 with "From song start"
    if song.has_loop() {
        plan.time_selection = true;
        plan.start = song.loop_start;
        plan.end = song.loop_end;
    } else {
        plan.start = if from_song_start { 0 } else { first };
        plan.end = last;
    }
    if from_song_start {
        plan.start = 0;
    }
    if plan.end > plan.start { Result::Ok } else { empty_result }
}

/// FL's "Pattern is empty, nothing to render.": a pattern renders when it has notes or event lanes.
pub fn pattern_renderable(song: &Song, pattern: i32) -> bool {
    if pattern < 0 || (pattern as usize) >= song.patterns.len() {
        return false;
    }
    let p = &song.patterns[pattern as usize];
    if !p.notes.is_empty() {
        return true;
    }
    p.events.iter().any(|lane| !lane.events.is_empty())
}

/// The pattern's name, or FL's "Pattern N".
pub fn pattern_name(song: &Song, pattern: i32) -> String {
    if pattern >= 0 && (pattern as usize) < song.patterns.len() && !song.patterns[pattern as usize].name.is_empty() {
        return song.patterns[pattern as usize].name.clone();
    }
    format!("Pattern {}", pattern + 1)
}

/// A channel name nothing else uses: `name`, else FL's "<name> #2", "<name> #3"... (CopyName).
pub fn unique_channel_name(song: &Song, name: &str) -> String {
    let taken = |n: &str| song.channels.iter().any(|c| c.name == n);
    if name.is_empty() || !taken(name) {
        return name.to_string();
    }
    lynx_core::copyname::next(name, taken)
}

/// The copy of the song rendered for a pattern: that pattern is the current one, played in
/// pattern mode (FL renders patterns in pattern mode, locked).
pub fn make_pattern_render_song(song: &Song, pattern: i32) -> Song {
    let mut out = song.clone();
    let last = (song.patterns.len() as i32 - 1).max(0);
    out.current_pattern = pattern.clamp(0, last);
    out.mode = PlayMode::Pattern;
    out.loop_start = 0;
    out.loop_end = 0;
    out
}

/// The channel FL's AudioTrack.fst render writes (declicked, unity volume, on the Master).
fn rendered_audio_channel(name: String, sample_path: &str, colour: u32) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = name;
    c.instrument = InstrumentKind::AudioClip;
    c.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE; // FL's AudioTrack.fst
    c.sample_path = sample_path.to_string();
    c.volume = AUDIO_CLIP_UNITY_VOLUME; // FL's AudioTrack.fst (10000): the render plays at its own level
    c.mixer_track = 0;
    c.colour = colour;
    c
}

/// After the render: a new audio clip channel with `sample_path`, named after the pattern (made
/// unique) and coloured like it, playing on the Master. With `replace` ("Render and replace")
/// every Playlist clip of the pattern becomes a clip of that channel at the same place and
/// length (a trimmed clip keeps its offset). Returns the new channel.
pub fn apply_pattern_render(song: &mut Song, pattern: i32, sample_path: &str, replace: bool) -> i32 {
    let colour = if pattern >= 0 && (pattern as usize) < song.patterns.len() {
        song.patterns[pattern as usize].colour
    } else {
        0
    };
    let c = rendered_audio_channel(unique_channel_name(song, &pattern_name(song, pattern)), sample_path, colour);
    song.channels.push(c);
    let channel = song.channels.len() as i32 - 1;

    if replace {
        for clip in song.playlist.edit().iter_mut() {
            if clip.kind == ClipKind::Pattern && clip.pattern == pattern {
                clip.kind = ClipKind::Audio;
                clip.channel = channel;
                // (the place, length, offset and mute stay)
            }
        }
    }
    channel
}

/// "Consolidate playlist selection" (Tools, Ctrl+Alt+C "From selection start" / Ctrl+Shift+Alt+C
/// "From song start"): the selected clips that play. With a time selection the range is the time
/// selection (FL keeps it), else the clips' extent; "From song start" starts at 0. Automation
/// clips are not part of the selection's extent.
pub fn plan_selection(song: &Song, selected: &[i32], from_song_start: bool) -> (Result, Plan) {
    let mut plan = Plan::default();
    for &i in selected {
        if i >= 0 && (i as usize) < song.playlist.size() {
            let c = &song.playlist[i as usize];
            if plays(song, c) && !is_automation(c) {
                plan.clips.push(i);
            }
        }
    }
    plan.clips.sort_unstable();
    plan.clips.dedup();
    let r = finish(song, &mut plan, from_song_start, Result::NothingSelected);
    (r, plan)
}

/// One track ("Consolidate this track", the exports per track): the unmuted clips of `track`,
/// with `with_group` also those of the tracks grouped under it. `start`: songStart / clipStart /
/// timeSelection (the latter needs a time selection: none = empty).
pub fn plan_track(song: &Song, track: i32, with_group: bool, start: Start) -> (Result, Plan) {
    let mut plan = Plan::default();
    if track < 0 {
        return (Result::Empty, plan);
    }
    if start == Start::TimeSelection && !song.has_loop() {
        return (Result::Empty, plan);
    }

    let mut tracks = vec![track];
    if with_group {
        tracks.extend(noteedit::group_members(song, track));
    }

    for (i, c) in song.playlist.iter().enumerate() {
        if tracks.contains(&c.track) && plays(song, c) && !is_automation(c) {
            plan.clips.push(i as i32);
        }
    }
    plan.name = format!("{} (consolidated)", track_name(song, track));
    let r = finish(song, &mut plan, start == Start::SongStart, Result::Empty);
    plan.top_track = track;
    (r, plan)
}

/// Round 190pa (P14, core/RangeEdit.h): a range on chosen tracks: the given clips over
/// [from, to), as a time selection (the clips are cut at its edges and only the parts inside are
/// muted); the new track goes above `top_track`. `NothingSelected` when nothing in the range plays.
pub fn plan_range(song: &Song, clips: &[i32], top_track: i32, from: i64, to: i64) -> (Result, Plan) {
    let mut plan = Plan::default();
    if to <= from {
        return (Result::NothingSelected, plan);
    }
    for &i in clips {
        if i >= 0 && (i as usize) < song.playlist.size() {
            let c = &song.playlist[i as usize];
            if plays(song, c) && !is_automation(c) && c.start < to && c.end() > from {
                plan.clips.push(i);
            }
        }
    }
    plan.clips.sort_unstable();
    plan.clips.dedup();
    plan.name = format!("{} (consolidated)", track_name(song, top_track.max(0)));
    let r = finish(song, &mut plan, false, Result::NothingSelected);
    if r != Result::Ok {
        return (r, plan);
    }
    plan.time_selection = true;
    plan.start = from;
    plan.end = to;
    plan.top_track = top_track.max(0);
    (Result::Ok, plan)
}

/// The copy of the song that renders a plan: only its clips and the automation clips of the other
/// tracks play, over the plan's range (loopStart/loopEnd = the range).
pub fn make_plan_render_song(song: &Song, plan: &Plan) -> Song {
    let mut out = song.clone();
    out.playlist.clear();
    for &i in &plan.clips {
        if i >= 0 && (i as usize) < song.playlist.size() {
            out.playlist.push(song.playlist[i as usize].clone());
        }
    }
    // FL mutes every other clip but the automation channels'
    for c in song.playlist.iter() {
        if is_automation(c) && !c.muted && !song.is_track_muted(c.track) {
            out.playlist.push(c.clone());
        }
    }
    out.playlist.edit().sort_by_key(|c| c.start);
    for t in out.playlist_tracks.iter_mut() {
        t.muted = false; // (the clips of muted tracks were left out above)
    }
    out.mode = PlayMode::Song;
    out.loop_start = plan.start;
    out.loop_end = plan.end.max(plan.start + 1);
    out
}

/// After the render, for a consolidation: the plan's clips are muted (with a time selection they
/// are cut at its edges first and only the parts inside it are muted), a new track is inserted at
/// the plan's top track (the old one and those below move down one; the new track is in the same
/// group as the old one was) and the old track becomes a member of the new track's group; the new
/// track holds one clip of a new audio clip channel (`sample_path`, the plan's name made unique
/// and colour, on the Master) of `length_ticks` at the plan's start. Returns the new channel.
pub fn apply_consolidation(song: &mut Song, plan: &Plan, sample_path: &str, length_ticks: i64) -> i32 {
    // the rendered clips are muted; with a time selection they are cut at its edges first and
    // only the parts inside it are muted
    let mut pieces: Vec<Clip> = Vec::new();
    for &i in &plan.clips {
        if i < 0 || (i as usize) >= song.playlist.size() {
            continue;
        }
        let idx = i as usize;
        if !plan.time_selection {
            song.playlist.edit()[idx].muted = true;
            continue;
        }
        {
            let c = &song.playlist[idx];
            if c.end() <= plan.start || c.start >= plan.end {
                continue;
            }
        }
        let mut inside_is_piece = false;
        if song.playlist[idx].start < plan.start {
            let piece = {
                let c = &mut song.playlist.edit()[idx];
                split_clip(c, plan.start, 0)
            };
            pieces.push(piece);
            inside_is_piece = true;
        }
        // `inside` is the clip itself, or the piece split off its head
        let inside_end = if inside_is_piece { pieces.last().unwrap().end() } else { song.playlist[idx].end() };
        if inside_end > plan.end {
            let after = if inside_is_piece {
                split_clip(pieces.last_mut().unwrap(), plan.end, 0)
            } else {
                let c = &mut song.playlist.edit()[idx];
                split_clip(c, plan.end, 0)
            };
            if inside_is_piece {
                pieces.last_mut().unwrap().muted = true;
            } else {
                song.playlist.edit()[idx].muted = true;
            }
            pieces.push(after);
        } else if inside_is_piece {
            pieces.last_mut().unwrap().muted = true;
        } else {
            song.playlist.edit()[idx].muted = true;
        }
    }
    for piece in pieces {
        song.playlist.push(piece);
    }

    // the new track above the consolidated one, which joins its group
    let top = plan.top_track.max(0);
    let was_grouped = (top as usize) < song.playlist_tracks.len() && song.playlist_tracks[top as usize].grouped;
    noteedit::insert_track(song, top);
    if song.playlist_tracks.len() <= top as usize + 1 {
        song.playlist_tracks.resize(top as usize + 2, Default::default());
    }
    song.playlist_tracks[top as usize].grouped = was_grouped;
    song.playlist_tracks[top as usize + 1].grouped = true;

    let ch = rendered_audio_channel(unique_channel_name(song, &plan.name), sample_path, plan.colour);
    song.channels.push(ch);
    let channel = song.channels.len() as i32 - 1;

    let mut clip = Clip::default();
    clip.kind = ClipKind::Audio;
    clip.channel = channel;
    clip.track = top;
    clip.start = plan.start;
    clip.length = length_ticks.max(1);
    song.playlist.push(clip);
    song.playlist.edit().sort_by_key(|c| c.start);
    channel
}

/// The tracks File › Export › "All playlist tracks" goes over (1..the last track with a clip);
/// with `groups` the members of a group are left out (their header renders them).
pub fn export_tracks(song: &Song, groups: bool) -> Vec<i32> {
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

/// The file name of a track's export: "<project> - <track name>"; illegal characters replaced.
pub fn track_export_name(song: &Song, project_name: &str, track: i32) -> String {
    let name = format!("{} - {}", project_name, track_name(song, track));
    name.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) || (ch as u32) < 32 { '_' } else { ch }).collect()
}

/// A name made safe as a file name (illegal characters replaced, trimmed; `fallback` when nothing
/// is left). The one law `export_bundle::safe_file_name` also applies.
pub fn safe_file_name(name: &str, fallback: &str) -> String {
    crate::export_bundle::safe_file_name(name, fallback)
}

/// One Project-bones file (`quickrender::Bone`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneKind {
    Mixer, // `track`: a mixer track with effects or a name
    Effect, // `track`, `slot`: an effect of it
    Score, // `pattern`, `channel`: the channel's notes in the pattern
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bone {
    pub kind: BoneKind,
    pub folder: String, // "Mixer", "Effects", "Scores"
    pub name: String,   // the file name without extension (unique within its folder)
    pub track: i32,
    pub slot: i32,
    pub pattern: i32,
    pub channel: i32,
}

impl Default for Bone {
    fn default() -> Self {
        Self { kind: BoneKind::Mixer, folder: String::new(), name: String::new(), track: -1, slot: -1, pattern: -1, channel: -1 }
    }
}

/// File › Export › "Project bones...": the mixer states, their effects and each channel's notes
/// per pattern, each name made unique within its folder ("<name> (2)", "<name> (3)"...).
pub fn project_bones(song: &Song) -> Vec<Bone> {
    let mut out: Vec<Bone> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    let mut add = |out: &mut Vec<Bone>, taken: &mut Vec<String>, mut b: Bone| {
        let mut name = b.name.clone();
        for k in 2.. {
            if !taken.contains(&format!("{}/{}", b.folder, name)) {
                break;
            }
            name = format!("{} ({})", b.name, k);
        }
        b.name = name;
        taken.push(format!("{}/{}", b.folder, b.name));
        out.push(b);
    };

    for (t, track) in song.mixer.iter().enumerate() {
        let t = t as i32;
        let default_name = if t == 0 { "Master".to_string() } else { format!("Insert {t}") };
        if track.effects.is_empty() && (track.name.is_empty() || track.name == default_name) {
            continue; // (an untouched insert has nothing to keep)
        }
        let track_name = if !track.name.is_empty() { track.name.clone() } else { default_name };
        add(
            &mut out,
            &mut taken,
            Bone { kind: BoneKind::Mixer, folder: "Mixer".into(), name: safe_file_name(&track_name, "Insert"), track: t, ..Default::default() },
        );
        for (s, slot) in track.effects.iter().enumerate() {
            if slot.kind == EffectKind::Parallel {
                continue; // (a container has no preset of its own: the insert's state keeps it)
            }
            let effect_name = if slot.kind == EffectKind::Plugin {
                slot.plugin.name.clone()
            } else {
                effect_kind_name(slot.kind).to_string()
            };
            add(
                &mut out,
                &mut taken,
                Bone {
                    kind: BoneKind::Effect,
                    folder: "Effects".into(),
                    name: safe_file_name(&effect_name, "Effect"),
                    track: t,
                    slot: s as i32,
                    ..Default::default()
                },
            );
        }
    }

    for (p, pattern) in song.patterns.iter().enumerate() {
        for (c, channel) in song.channels.iter().enumerate() {
            if !pattern.notes.iter().any(|n| n.channel == c as i32) {
                continue;
            }
            let name = format!("{} - {}", pattern_name(song, p as i32), channel.name);
            add(
                &mut out,
                &mut taken,
                Bone {
                    kind: BoneKind::Score,
                    folder: "Scores".into(),
                    name: safe_file_name(&name, "Score"),
                    pattern: p as i32,
                    channel: c as i32,
                    ..Default::default()
                },
            );
        }
    }
    out
}

/// The length in ticks of `seconds` of audio placed at `startTick` (the song's tempo map).
pub fn ticks_for_seconds(song: &Song, start_tick: i64, seconds: f64) -> i64 {
    if seconds <= 0.0 {
        return 0;
    }
    let step = PPQ / 16;
    let mut t = 0.0;
    let mut tick = start_tick;
    for _guard in 0..100_000_000 {
        let bpm = song.tempo_at(tick as f64).max(1.0);
        let step_seconds = (step as f64 * 60.0) / (bpm * PPQ as f64);
        if t + step_seconds >= seconds {
            return tick - start_tick + ((seconds - t) / step_seconds * step as f64 + 0.5) as i64;
        }
        t += step_seconds;
        tick += step;
    }
    tick - start_tick
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{AutomationTarget, PatternEvent, PatternEvents};
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::note::Note;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::playlist::PlaylistTrack;

    fn pattern_clip(pattern: i32, track: i32, start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Pattern, pattern, track, start, length, ..Default::default() }
    }

    // Port of tests/Rea168eTests.inc rea168e_pattern_render_names_and_empty.
    #[test]
    fn rea168e_pattern_render_names_and_empty() {
        let mut song = Song::make_default();
        song.patterns.resize(3, Pattern::default());
        song.patterns[0].notes.clear();
        song.patterns[0].events.clear();
        song.patterns[1].name = "Drums".into();
        song.patterns[1].notes.push(Note::default());
        song.patterns[2].name.clear();
        song.patterns[2].events.push(PatternEvents::default());
        // FL's "Pattern is empty, nothing to render.": no notes and no event lanes with events
        assert!(!pattern_renderable(&song, 0));
        assert!(pattern_renderable(&song, 1));
        assert!(!pattern_renderable(&song, 2)); // a lane without events
        song.patterns[2].events[0].events.push(PatternEvent::default());
        assert!(pattern_renderable(&song, 2));
        assert!(!pattern_renderable(&song, 9));
        // the file / channel name: the pattern's, else "Pattern N"
        assert_eq!(pattern_name(&song, 1), "Drums");
        assert_eq!(pattern_name(&song, 2), "Pattern 3");
        // channel names made unique as FL does: "<name> #2"
        song.channels.resize(1, ChannelDef::default());
        song.channels.edit()[0].name = "Drums".into();
        assert_eq!(unique_channel_name(&song, "Drums"), "Drums #2");
        song.channels.push(ChannelDef::default());
        song.channels.edit()[1].name = "Drums #2".into();
        assert_eq!(unique_channel_name(&song, "Drums"), "Drums #3");
        assert_eq!(unique_channel_name(&song, "Bass"), "Bass");
        assert_eq!(unique_channel_name(&song, ""), "");

        let render = make_pattern_render_song(&song, 1);
        assert_eq!(render.current_pattern, 1);
        assert_eq!(render.mode, PlayMode::Pattern);
        assert!(!render.has_loop());
        // out-of-range patterns clamp, as the C++ std::clamp does
        assert_eq!(make_pattern_render_song(&song, 99).current_pattern, 2);
        assert_eq!(make_pattern_render_song(&song, -3).current_pattern, 0);
    }

    // Port of tests/Rea168eTests.inc rea168e_render_as_clip_and_replace.
    #[test]
    fn rea168e_render_as_clip_and_replace() {
        let mut song = Song::make_default();
        song.patterns.resize(2, Pattern::default());
        song.patterns[1].name = "Lead".into();
        song.patterns[1].colour = 0xff336699;
        song.playlist.clear();
        song.playlist.push(pattern_clip(1, 0, 0, PPQ * 4));
        song.playlist.push(pattern_clip(0, 1, 0, PPQ * 4));
        let mut trimmed = pattern_clip(1, 2, PPQ * 8, PPQ * 2);
        trimmed.offset = PPQ;
        song.playlist.push(trimmed);
        let channels = song.channels.size();

        // "Render as audio clip": only the channel (without the replace flag)
        let mut a = song.clone();
        let ch = apply_pattern_render(&mut a, 1, "/tmp/Lead.wav", false);
        assert_eq!(ch as usize, channels);
        assert_eq!(a.channels.size(), channels + 1);
        let back = &a.channels[a.channels.len() - 1];
        assert_eq!(back.instrument, InstrumentKind::AudioClip);
        assert_eq!(back.sample_path, "/tmp/Lead.wav");
        assert_eq!(back.name, "Lead");
        assert_eq!(back.colour, 0xff336699);
        assert_eq!(back.mixer_track, 0);
        assert_eq!(back.sampler.declick_mode, AUDIO_CLIP_DECLICK_MODE);
        assert_eq!(back.volume, AUDIO_CLIP_UNITY_VOLUME);
        assert_eq!(a.playlist[0].kind, ClipKind::Pattern);
        assert_eq!(a.playlist[2].kind, ClipKind::Pattern);

        // "Render and replace": every clip of the pattern becomes a clip of the render
        let mut b = song;
        let ch2 = apply_pattern_render(&mut b, 1, "/tmp/Lead.wav", true);
        assert_eq!(b.playlist[0].kind, ClipKind::Audio);
        assert_eq!(b.playlist[0].channel, ch2);
        assert_eq!(b.playlist[0].length, PPQ * 4);
        assert_eq!(b.playlist[2].kind, ClipKind::Audio);
        assert_eq!(b.playlist[2].channel, ch2);
        assert_eq!(b.playlist[2].offset, PPQ);
        assert_eq!(b.playlist[2].start, PPQ * 8);
        assert_eq!(b.playlist[2].track, 2);
        assert_eq!(b.playlist[1].kind, ClipKind::Pattern);
        assert_eq!(b.playlist[1].pattern, 0); // another pattern stays
    }

    // Port of tests/Rea168eTests.inc rea168e_consolidate_selection_plan.
    #[test]
    fn rea168e_consolidate_selection_plan() {
        let mut song = Song::make_default();
        song.patterns.resize(3, Pattern::default());
        song.patterns[1].name = "Keys".into();
        song.patterns[1].colour = 0xff112233;
        song.playlist.clear();
        song.playlist_tracks.resize(6, PlaylistTrack::default());
        song.playlist.push(pattern_clip(1, 3, PPQ * 4, PPQ * 4)); // 0
        song.playlist.push(pattern_clip(2, 2, PPQ * 12, PPQ * 4)); // 1
        let mut muted_clip = pattern_clip(1, 1, 0, PPQ * 4);
        muted_clip.muted = true;
        song.playlist.push(muted_clip); // 2: muted, not part of it
        let mut automation = Clip::default();
        automation.kind = ClipKind::Automation;
        automation.track = 5;
        automation.start = 0;
        automation.length = PPQ * 32;
        song.playlist.push(automation); // 3

        // FL: "Nothing selected|..."
        assert_eq!(plan_selection(&song, &[], false).0, Result::NothingSelected);
        assert_eq!(plan_selection(&song, &[2], false).0, Result::NothingSelected);
        assert_eq!(plan_selection(&song, &[3], false).0, Result::NothingSelected); // (automation)
        assert_eq!(plan_selection(&song, &[9, -1], false).0, Result::NothingSelected); // (out of range)

        let (r, plan) = plan_selection(&song, &[1, 0, 2], false);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.clips, vec![0, 1]);
        assert_eq!(plan.top_track, 2);
        assert!(!plan.time_selection);
        assert_eq!((plan.start, plan.end), (PPQ * 4, PPQ * 16));
        // the name and colour of the first clip's source, " (consolidated)"
        assert_eq!(plan.name, "Keys (consolidated)");
        assert_eq!(plan.colour, 0xff112233);
        let (r, plan) = plan_selection(&song, &[0, 1], true);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.start, 0);
        assert_eq!(plan.end, PPQ * 16);

        // a time selection is the range (FL keeps it)
        song.loop_start = PPQ * 6;
        song.loop_end = PPQ * 14;
        let (r, plan) = plan_selection(&song, &[0, 1], false);
        assert_eq!(r, Result::Ok);
        assert!(plan.time_selection);
        assert_eq!((plan.start, plan.end), (PPQ * 6, PPQ * 14));

        // the render: only the plan's clips and the automation clips play, over the range
        let render = make_plan_render_song(&song, &plan);
        assert_eq!(render.playlist.size(), 3);
        assert_eq!(render.loop_start, PPQ * 6);
        assert_eq!(render.loop_end, PPQ * 14);
        assert_eq!(render.mode, PlayMode::Song);

        // a pattern with tempo events can't be consolidated
        song.patterns[2].events.push(PatternEvents::default());
        let lane = song.patterns[2].events.last_mut().unwrap();
        lane.target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        lane.events.push(PatternEvent::default());
        assert_eq!(plan_selection(&song, &[0, 1], false).0, Result::TempoEvents);
    }

    // Port of tests/Rea168eTests.inc rea168e_consolidate_apply.
    #[test]
    fn rea168e_consolidate_apply() {
        let mut song = Song::make_default();
        song.patterns.resize(2, Pattern::default());
        song.playlist.clear();
        song.playlist_tracks = vec![PlaylistTrack::default(); 4];
        song.playlist_tracks[1].name = "Synth".into();
        song.playlist.push(pattern_clip(1, 1, 0, PPQ * 4));
        song.playlist.push(pattern_clip(1, 1, PPQ * 8, PPQ * 4));
        song.playlist.push(pattern_clip(0, 2, 0, PPQ * 4)); // a track below: moves down

        let (r, plan) = plan_track(&song, 1, false, Start::ClipStart);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.name, "Synth (consolidated)");
        assert_eq!((plan.start, plan.end, plan.top_track), (0, PPQ * 12, 1));
        let channels = song.channels.size();
        let ch = apply_consolidation(&mut song, &plan, "/tmp/Synth (consolidated).wav", PPQ * 13);
        assert_eq!(ch as usize, channels);
        let back = &song.channels[song.channels.len() - 1];
        assert_eq!(back.name, "Synth (consolidated)");
        assert_eq!(back.instrument, InstrumentKind::AudioClip);
        assert_eq!(back.volume, AUDIO_CLIP_UNITY_VOLUME);
        assert_eq!(back.sampler.declick_mode, AUDIO_CLIP_DECLICK_MODE);
        // the new track (FL inserts it at the consolidated track): its clip; the old track
        // below it, grouped, clips muted
        assert!(song.playlist_tracks.len() >= 5);
        assert!(song.playlist_tracks[1].name.is_empty() && !song.playlist_tracks[1].grouped);
        assert_eq!(song.playlist_tracks[2].name, "Synth");
        assert!(song.playlist_tracks[2].grouped);
        let (mut on_new, mut muted_old, mut below) = (0, 0, 0);
        for c in song.playlist.iter() {
            if c.track == 1 {
                on_new += 1;
                assert_eq!(c.kind, ClipKind::Audio);
                assert_eq!(c.channel, ch);
                assert_eq!((c.start, c.length), (0, PPQ * 13));
                assert!(!c.muted);
            }
            if c.track == 2 && c.muted && c.kind == ClipKind::Pattern {
                muted_old += 1;
            }
            if c.track == 3 && !c.muted {
                below += 1;
            }
        }
        assert_eq!((on_new, muted_old, below), (1, 2, 1));
        assert_eq!(song.playlist.size(), 4);

        // with a time selection the clips are cut at its edges and only the inside is muted
        let mut t = Song::make_default();
        t.playlist.clear();
        t.playlist_tracks = vec![PlaylistTrack::default(); 2];
        t.playlist.push(pattern_clip(0, 0, 0, PPQ * 8));
        t.loop_start = PPQ * 2;
        t.loop_end = PPQ * 4;
        let (r, plan) = plan_track(&t, 0, false, Start::ClipStart);
        assert_eq!(r, Result::Ok);
        assert!(plan.time_selection);
        assert_eq!((plan.start, plan.end), (PPQ * 2, PPQ * 4));
        apply_consolidation(&mut t, &plan, "/tmp/x.wav", PPQ * 2);
        let (mut pieces, mut muted_inside) = (0, 0);
        for c in t.playlist.iter() {
            if c.track == 1 && c.kind == ClipKind::Pattern {
                pieces += 1;
                if c.muted {
                    muted_inside += 1;
                    assert_eq!((c.start, c.length, c.offset), (PPQ * 2, PPQ * 2, PPQ * 2));
                }
            }
        }
        assert_eq!((pieces, muted_inside), (3, 1));

        // a muted track and an empty one: "Track is empty"
        let mut e = Song::make_default();
        e.patterns.resize(2, Pattern::default());
        e.playlist.clear();
        e.playlist_tracks = vec![PlaylistTrack::default(); 4];
        e.playlist_tracks[1].name = "Synth".into();
        e.playlist.push(pattern_clip(1, 1, 0, PPQ * 4));
        e.playlist.push(pattern_clip(1, 1, PPQ * 8, PPQ * 4));
        e.playlist.push(pattern_clip(0, 2, 0, PPQ * 4));
        e.playlist_tracks[3].muted = true;
        assert_eq!(plan_track(&e, 3, false, Start::SongStart).0, Result::Empty);
        assert_eq!(plan_track(&e, 0, false, Start::SongStart).0, Result::Empty);
        assert_eq!(plan_track(&e, -1, false, Start::SongStart).0, Result::Empty);
        // "Time selection" without one: nothing
        assert_eq!(plan_track(&e, 3, false, Start::TimeSelection).0, Result::Empty);
    }

    // Port of tests/Rea168eTests.inc rea168e_export_tracks_and_groups.
    #[test]
    fn rea168e_export_tracks_and_groups() {
        let mut song = Song::make_default();
        song.patterns.resize(2, Pattern::default());
        song.playlist.clear();
        song.playlist_tracks = vec![PlaylistTrack::default(); 5];
        song.playlist_tracks[0].name = "Drums".into();
        song.playlist_tracks[2].grouped = true; // member of track 1's group
        song.playlist.push(pattern_clip(1, 0, PPQ * 4, PPQ * 4));
        song.playlist.push(pattern_clip(1, 1, PPQ * 8, PPQ * 4));
        song.playlist.push(pattern_clip(1, 2, PPQ * 16, PPQ * 4));
        song.playlist.push(pattern_clip(1, 3, 0, PPQ * 4));

        assert_eq!(export_tracks(&song, false), vec![0, 1, 2, 3]);
        assert_eq!(export_tracks(&song, true), vec![0, 1, 3]);
        // "<project> - <track>" (the project's file name, " - ", the track's name or "Track N")
        assert_eq!(track_export_name(&song, "My song", 0), "My song - Drums");
        assert_eq!(track_export_name(&song, "My song", 3), "My song - Track 4");
        song.playlist_tracks[1].name = "A/B".into();
        assert_eq!(track_export_name(&song, "x", 1), "x - A_B");

        // a group: the header with its members (flag 0x20), from the track's start
        let (r, plan) = plan_track(&song, 1, true, Start::ClipStart);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.clips.len(), 2);
        assert_eq!((plan.start, plan.end), (PPQ * 8, PPQ * 20));
        let (r, plan) = plan_track(&song, 1, false, Start::SongStart);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.clips.len(), 1);
        assert_eq!((plan.start, plan.end), (0, PPQ * 12));
    }

    // Port of tests/Rea168eTests.inc rea168e_ticks_for_seconds.
    #[test]
    fn rea168e_ticks_for_seconds() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.playlist.clear();
        assert_eq!(ticks_for_seconds(&song, 0, 2.0), PPQ * 4); // 2 s at 120 BPM = 4 beats
        assert_eq!(ticks_for_seconds(&song, PPQ * 8, 0.5), PPQ);
        assert_eq!(ticks_for_seconds(&song, 0, 0.0), 0);
        assert_eq!(ticks_for_seconds(&song, 0, -1.0), 0);
    }

    // Port of tests/Rea168eTests.inc rea168e_project_bones (the mastering and keys cases of that
    // file are Mastering.h / Keys, other crates' ports).
    #[test]
    fn rea168e_project_bones() {
        let mut song = Song::make_default();
        for t in song.mixer.edit().iter_mut() {
            t.effects.clear();
            t.name.clear();
        }
        for p in song.patterns.iter_mut() {
            p.notes.clear();
        }
        let tracks = song.mixer.len().max(4);
        song.mixer.resize(tracks, Default::default());
        song.mixer.edit()[1].name = "Kick/Bus".into();
        song.mixer.edit()[1].effects.resize(2, Default::default()); // two of the same effect: two files
        song.mixer.edit()[3].effects.resize(1, Default::default());
        song.mixer.edit()[2].name = "Insert 2".into(); // (a default name alone: not exported)
        song.patterns.resize(2, Pattern::default());
        song.patterns[1].name = "Verse".into();
        song.channels.resize(2, ChannelDef::default());
        song.channels.edit()[0].name = "Kick".into();
        song.channels.edit()[1].name = "Hat".into();
        let n = Note { channel: 1, ..Default::default() };
        song.patterns[1].notes.push(n.clone());
        song.patterns[1].notes.push(n);

        let bones = project_bones(&song);
        assert_eq!(bones.len(), 6);
        assert_eq!((bones[0].folder.as_str(), bones[0].name.as_str(), bones[0].track), ("Mixer", "Kick_Bus", 1));
        assert_eq!((bones[1].folder.as_str(), bones[1].slot), ("Effects", 0));
        assert_eq!(bones[2].folder, "Effects");
        assert_eq!(bones[2].slot, 1);
        assert_eq!(bones[2].name, format!("{} (2)", bones[1].name));
        assert_eq!((bones[3].folder.as_str(), bones[3].name.as_str()), ("Mixer", "Insert 3"));
        assert_eq!(bones[4].folder, "Effects");
        assert_eq!(bones[4].name, format!("{} (3)", bones[1].name));
        assert_eq!(bones[5].kind, BoneKind::Score);
        assert_eq!(bones[5].name, "Verse - Hat");
        assert_eq!((bones[5].pattern, bones[5].channel), (1, 1));
        assert_eq!(safe_file_name(" . ", "x"), "x");
    }

    // planRange (QuickRender.h, round 190pa P14): the clips inside [from, to) render as a time
    // selection over exactly that range; an empty range selects nothing.
    #[test]
    fn plan_range_selects_only_the_clips_overlapping_the_range() {
        let mut song = Song::make_default();
        song.patterns.resize(1, Pattern::default());
        song.playlist.clear();
        song.playlist_tracks = vec![PlaylistTrack::default(); 3];
        song.playlist_tracks[1].name = "Keys".into();
        song.playlist.push(pattern_clip(0, 1, 0, PPQ * 8)); // 0: overlaps the head of the range
        song.playlist.push(pattern_clip(0, 1, PPQ * 8, PPQ * 4)); // 1: entirely inside
        let mut muted_clip = pattern_clip(0, 1, PPQ * 4, PPQ * 4);
        muted_clip.muted = true;
        song.playlist.push(muted_clip); // 2: muted
        song.playlist.push(pattern_clip(0, 2, PPQ * 20, PPQ * 4)); // 3: after the range, other track

        let (r, plan) = plan_range(&song, &[0, 1, 2, 3], 1, PPQ * 2, PPQ * 10);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.clips, vec![0, 1]);
        assert!(plan.time_selection);
        assert_eq!((plan.start, plan.end), (PPQ * 2, PPQ * 10));
        assert_eq!(plan.top_track, 1);
        assert_eq!(plan.name, "Keys (consolidated)");

        assert_eq!(plan_range(&song, &[], 1, PPQ * 2, PPQ * 10).0, Result::NothingSelected);
        assert_eq!(plan_range(&song, &[0], 1, PPQ * 10, PPQ * 2).0, Result::NothingSelected);

        // the render plays the plan's clips over the range, nothing else
        let render = make_plan_render_song(&song, &plan);
        assert_eq!(render.playlist.size(), 2);
        assert_eq!((render.loop_start, render.loop_end), (PPQ * 2, PPQ * 10));
    }

    // The remaining `finish` / `planTrack` branches of QuickRender.cpp (the Rea168e cases above
    // cover the time-selection range through planSelection; Start::timeSelection is its own door):
    // with a time selection `planTrack` uses it, without one it is empty; "from song start"
    // overrides the selection's start but keeps it a time selection; an audio clip names and
    // colours the plan after its channel.
    #[test]
    fn plan_track_time_selection_and_song_start_override() {
        let mut song = Song::make_default();
        song.patterns.resize(1, Pattern::default());
        song.playlist.clear();
        song.playlist_tracks = vec![PlaylistTrack::default(); 2];
        song.playlist.push(pattern_clip(0, 0, 0, PPQ * 8));
        assert_eq!(plan_track(&song, 0, false, Start::TimeSelection).0, Result::Empty);
        song.loop_start = PPQ * 2;
        song.loop_end = PPQ * 6;
        let (r, plan) = plan_track(&song, 0, false, Start::TimeSelection);
        assert_eq!(r, Result::Ok);
        assert!(plan.time_selection);
        assert_eq!((plan.start, plan.end), (PPQ * 2, PPQ * 6));
        // from song start: start 0, still a time selection (finish's order)
        let (r, plan) = plan_selection(&song, &[0], true);
        assert_eq!(r, Result::Ok);
        assert!(plan.time_selection);
        assert_eq!((plan.start, plan.end), (0, PPQ * 6));

        // an audio clip first: the plan takes its channel's name and colour
        let mut audio = Clip::default();
        audio.kind = ClipKind::Audio;
        audio.channel = 0;
        audio.track = 1;
        audio.start = PPQ * 10;
        audio.length = PPQ * 2;
        song.channels.resize(1, ChannelDef::default());
        song.channels.edit()[0].name = "Vocal".into();
        song.channels.edit()[0].colour = 0xFF00AA55;
        song.loop_end = song.loop_start; // no time selection now
        song.playlist.push(audio);
        let (r, plan) = plan_selection(&song, &[1], false);
        assert_eq!(r, Result::Ok);
        assert_eq!(plan.name, "Vocal (consolidated)");
        assert_eq!(plan.colour, 0xFF00AA55);
    }

    // makePlanRenderSong: only the plan's clips and the *playing* automation clips render, every
    // track is unmuted in the copy, and the loop always has length.
    #[test]
    fn make_plan_render_song_keeps_only_playing_automation() {
        let mut song = Song::make_default();
        song.playlist_tracks = vec![PlaylistTrack::default(); 3];
        song.playlist_tracks[2].muted = true;
        let mut clip = pattern_clip(0, 0, 0, PPQ * 4);
        song.playlist.push(clip.clone());
        let mut auto = |track, muted| {
            let mut c = Clip::default();
            c.kind = ClipKind::Automation;
            c.track = track;
            c.muted = muted;
            c.start = PPQ;
            c.length = PPQ;
            c
        };
        song.playlist.push(auto(1, false)); // plays: kept
        song.playlist.push(auto(1, true)); // muted clip: dropped
        song.playlist.push(auto(2, false)); // on a muted track: dropped
        clip.track = 0;
        let plan = Plan { clips: vec![0], top_track: 0, start: PPQ * 4, end: PPQ * 4, ..Default::default() };
        let render = make_plan_render_song(&song, &plan);
        assert_eq!(render.playlist.size(), 2);
        assert_eq!(render.playlist[1].kind, ClipKind::Automation);
        assert!(render.playlist_tracks.iter().all(|t| !t.muted));
        assert_eq!((render.loop_start, render.loop_end), (PPQ * 4, PPQ * 4 + 1));
    }

    // applyConsolidation with a time selection: clips are cut at both edges, only the inside is
    // muted, a clip wholly outside is untouched; a grouped consolidated track hands its place
    // in the group to the new track above it.
    #[test]
    fn apply_consolidation_cuts_at_both_edges_and_keeps_the_group() {
        let mut song = Song::make_default();
        song.patterns.resize(1, Pattern::default());
        song.playlist.clear();
        song.playlist_tracks = vec![PlaylistTrack::default(); 2];
        song.playlist_tracks[1].name = "Synth".into();
        song.playlist_tracks[1].grouped = true; // member of track 0's group
        song.playlist.push(pattern_clip(0, 1, 0, PPQ * 8)); // 0: spans the whole range
        song.playlist.push(pattern_clip(0, 1, PPQ * 8, PPQ * 4)); // 1: wholly after it
        let plan = Plan {
            clips: vec![0, 1],
            top_track: 1,
            start: PPQ * 2,
            end: PPQ * 6,
            time_selection: true,
            name: "Synth (consolidated)".into(),
            ..Default::default()
        };
        let ch = apply_consolidation(&mut song, &plan, "/tmp/x.wav", PPQ * 4);
        // the new track took the consolidated track's group place; the old one joined it
        assert_eq!(song.playlist_tracks.len(), 3);
        assert!(song.playlist_tracks[1].grouped && song.playlist_tracks[1].name.is_empty());
        assert!(song.playlist_tracks[2].grouped);
        assert_eq!(song.playlist_tracks[2].name, "Synth");
        // on the old track (now 2): head unmuted, inside muted at its offset, tail and the
        // wholly-outside clip unmuted and whole
        let pieces: Vec<&Clip> = song.playlist.iter().filter(|c| c.track == 2 && c.kind == ClipKind::Pattern).collect();
        assert_eq!(pieces.len(), 4);
        assert_eq!((pieces[0].start, pieces[0].length, pieces[0].muted), (0, PPQ * 2, false));
        assert_eq!((pieces[1].start, pieces[1].length, pieces[1].offset, pieces[1].muted), (PPQ * 2, PPQ * 4, PPQ * 2, true));
        assert_eq!((pieces[2].start, pieces[2].length, pieces[2].muted), (PPQ * 6, PPQ * 2, false));
        assert_eq!((pieces[3].start, pieces[3].length, pieces[3].muted), (PPQ * 8, PPQ * 4, false));
        // the consolidated clip itself is on the new track
        let fresh: Vec<&Clip> = song.playlist.iter().filter(|c| c.channel == ch).collect();
        assert_eq!(fresh.len(), 1);
        assert_eq!((fresh[0].track, fresh[0].start, fresh[0].length), (1, PPQ * 2, PPQ * 4));
    }

    // projectBones: the Master's default name bones when it has effects, a plugin slot bones
    // under its plugin name, a parallel container is skipped, and equal names in one folder
    // are made unique.
    #[test]
    fn project_bones_master_plugin_parallel_and_unique_names() {
        use lynx_core::song::channel::PluginRef;
        use lynx_core::song::mixer::{EffectKind, EffectSlot};
        let mut song = Song::default();
        song.mixer.resize(2, Default::default());
        song.mixer.edit()[0].effects.push(EffectSlot {
            kind: EffectKind::Plugin,
            plugin: PluginRef { name: "MyPlug/".into(), ..Default::default() },
            ..Default::default()
        });
        song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::Parallel, ..Default::default() });
        song.patterns.resize(2, Pattern::default());
        song.patterns[0].name = "Verse".into();
        song.patterns[1].name = "Verse".into();
        song.channels.resize(1, ChannelDef::default());
        song.channels.edit()[0].name = "Kick".into();
        for p in song.patterns.iter_mut() {
            p.notes.push(Note { channel: 0, ..Default::default() });
        }
        let bones = project_bones(&song);
        assert_eq!(bones.len(), 4);
        assert_eq!((bones[0].folder.as_str(), bones[0].name.as_str(), bones[0].track), ("Mixer", "Master", 0));
        assert_eq!((bones[1].folder.as_str(), bones[1].name.as_str(), bones[1].slot), ("Effects", "MyPlug_", 0));
        assert_eq!(bones[2].name, "Verse - Kick");
        assert_eq!(bones[3].name, "Verse - Kick (2)");
    }

    // ticksForSeconds inside one step: the partial step rounds (half up, truncated, as the C++)
    #[test]
    fn ticks_for_seconds_partial_step_rounds_like_cpp() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.playlist.clear();
        assert_eq!(ticks_for_seconds(&song, 0, 0.1), 192);
        song.bpm = 60.0;
        assert_eq!(ticks_for_seconds(&song, 0, 1.0), PPQ);
    }
}
