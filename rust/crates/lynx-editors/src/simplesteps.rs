//! Port of `src/core/SimpleSteps.{h,cpp}`: the Simple workflow's Drum Machine page (round 190lr, DS-39;
//! BandLab's web Studio drum machine dock): a Drums track's step grid in the track dock, with BandLab's
//! patterns A–H, Length, Swing, its own ▶ and a typing key per row.
//!
//! It is a view of what the Drums track already is (`core/SimpleTracks.h`, decision D3): the kit's channels
//! in the track's Channel Rack group, one insert, and the track's pattern clips. Nothing new is saved:
//!  - a row is one kit channel (the channels that play through the track's insert and make notes, in channel
//!    order), drawn bottom-up as BandLab draws its kit (the kick at the bottom), each with BandLab's typing
//!    key (bottom to top A O F I E J K L: the eight rows a kit shows there);
//!  - pattern A is the track's own pattern, B…H are the patterns named "<track> B" … "<track> H" (made the
//!    first time their letter is picked, empty, as long as A);
//!  - a step is FL's step (a sixteenth); Length is the pattern's length in bars.
//!
//! `core/SimpleTracks` has no port in `lynx-core` yet, so the two readers this module needs from it —
//! `kindOf` (is this a Drums track?) and `insertOf` (the insert it plays through) — are ported locally
//! below, exactly as in `SimpleTracks.cpp`, until that module lands.

use lynx_core::song::clip::ClipKind;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::meter::TICKS_PER_STEP;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{Clip, InstrumentKind, Song};

pub const LETTER_COUNT: i32 = 8; // A … H
pub const KEYED_ROWS: i32 = 8; // BandLab's kit rows with a typing key

/// BandLab's Length choices, in bars.
pub const LENGTH_CHOICES: [i32; 3] = [1, 2, 4];

const ROW_KEYS: &[u8] = b"AOFIEJKL"; // BandLab's row keys, bottom row first

fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && (insert as usize) < song.mixer.len()
}

fn valid_channel(song: &Song, channel: i32) -> bool {
    channel >= 0 && (channel as usize) < song.channels.len()
}

fn valid_pattern(song: &Song, pattern: i32) -> bool {
    pattern >= 0 && pattern < song.patterns.len() as i32
}

/// `simpletracks::insertHasInstruments`: a channel on `insert` that makes notes (not audio clip / controller).
fn insert_has_instruments(song: &Song, insert: i32) -> bool {
    song.channels
        .iter()
        .any(|c| c.mixer_track == insert && c.instrument != InstrumentKind::AudioClip && c.instrument != InstrumentKind::Controller)
}

/// `simpletracks::kindOf` restricted to the answer this module asks: is the track a Drums track?
/// (Voice/Guitar/Bass/Audio read back as audio, Instrument/Sampler follow their channel, and a pads
/// track — Sampler kit channels marked `simplePad.index >= 0` on an audio track's insert — is not Drums.)
fn is_drums_track(song: &Song, track: i32) -> bool {
    if track < 0 || track as usize >= song.playlist_tracks.len() {
        return false;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode != PlaylistTrackMode::Audio || !valid_insert(song, t.mixer_track) {
        return false;
    }
    if !insert_has_instruments(song, t.mixer_track) {
        return false;
    }
    let pads = song
        .channels
        .iter()
        .any(|c| c.mixer_track == t.mixer_track && c.simple_pad.index >= 0);
    !pads
}

/// `simpletracks::insertOf`: the insert a Simple track plays through, or -1.
fn insert_of(song: &Song, track: i32) -> i32 {
    if track < 0 || track as usize >= song.playlist_tracks.len() {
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

fn letter_name(song: &Song, track: i32, letter: i32) -> String {
    let base = &song.playlist_tracks[track as usize].name;
    if letter == 0 {
        base.clone()
    } else {
        format!("{} {}", base, (b'A' + letter as u8) as char)
    }
}

/// The kit rows of Drums track `track`: song channel indices in channel order (row 0 = the first kit
/// channel, drawn at the bottom). Empty for a track that is not a Drums track.
pub fn kit_rows(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if !is_drums_track(song, track) {
        return out;
    }
    let insert = insert_of(song, track);
    for (i, c) in song.channels.iter().enumerate() {
        if c.mixer_track == insert
            && c.instrument != InstrumentKind::AudioClip
            && c.instrument != InstrumentKind::Controller
            && c.simple_pad.index < 0
        {
            out.push(i as i32);
        }
    }
    out
}

/// BandLab's typing key of row `row` (0 = the bottom row): A O F I E J K L; 0 above the eighth row.
pub fn row_key(row: i32) -> u8 {
    if row >= 0 && row < KEYED_ROWS {
        ROW_KEYS[row as usize]
    } else {
        0
    }
}

/// The row a typing key plays (any case), −1 when it is none of them.
pub fn row_for_key(mut key_code: i32) -> i32 {
    if (b'a' as i32) <= key_code && key_code <= (b'z' as i32) {
        key_code -= (b'a' - b'A') as i32;
    }
    for i in 0..KEYED_ROWS {
        if ROW_KEYS[i as usize] as i32 == key_code {
            return i;
        }
    }
    -1
}

/// The pattern of letter `letter` (0 = A … 7 = H) of the Drums track, −1 when it does not exist yet.
pub fn letter_pattern(song: &Song, track: i32, letter: i32) -> i32 {
    if letter < 0 || letter >= LETTER_COUNT || !is_drums_track(song, track) {
        return -1;
    }
    let name = letter_name(song, track, letter);
    if !song.playlist_tracks[track as usize].name.is_empty() {
        for (p, pat) in song.patterns.iter().enumerate() {
            if pat.name == name {
                return p as i32;
            }
        }
    }
    if letter != 0 {
        return -1;
    }
    // A: the track's first pattern clip (a pattern renamed by hand, or a track without a name)
    let mut first: Option<&Clip> = None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.track == track && valid_pattern(song, c.pattern) {
            if first.is_none() || c.start < first.unwrap().start {
                first = Some(c);
            }
        }
    }
    first.map(|c| c.pattern).unwrap_or(-1)
}

/// The letters that have a pattern (bit n = letter n).
pub fn letters_with_pattern(song: &Song, track: i32) -> u32 {
    let mut bits = 0u32;
    for l in 0..LETTER_COUNT {
        if letter_pattern(song, track, l) >= 0 {
            bits |= 1u32 << l;
        }
    }
    bits
}

/// The letter whose pattern is `pattern` on that track, −1 for none.
pub fn letter_of(song: &Song, track: i32, pattern: i32) -> i32 {
    for l in 0..LETTER_COUNT {
        if pattern >= 0 && letter_pattern(song, track, l) == pattern {
            return l;
        }
    }
    -1
}

/// The pattern of `letter`, made when missing: empty, as long as A, the track's colour, named
/// "<track> B" … (A is made as "<track>"). −1 for a track that is not a Drums track.
pub fn ensure_letter(song: &mut Song, track: i32, letter: i32) -> i32 {
    if letter < 0 || letter >= LETTER_COUNT || !is_drums_track(song, track) {
        return -1;
    }
    let have = letter_pattern(song, track, letter);
    if have >= 0 {
        return have;
    }
    let a = letter_pattern(song, track, 0);
    let mut p = Pattern::default();
    p.name = letter_name(song, track, letter);
    let t_colour = song.playlist_tracks[track as usize].colour;
    p.colour = if valid_pattern(song, a) { song.patterns[a as usize].colour } else { t_colour };
    p.length_ticks = if valid_pattern(song, a) {
        song.patterns[a as usize].effective_length(song.meter())
    } else {
        song.bar_ticks()
    };
    song.patterns.push(p);
    song.patterns.len() as i32 - 1
}

/// "Add A": a clip of the letter's pattern on the track at `at` (ticks; BandLab: exactly at the playhead,
/// unsnapped), as long as the pattern. It overwrites what lies under it on the track: a clip it starts
/// inside keeps its left part, a clip it ends inside goes on from its end, a clip it covers goes.
/// Returns the new clip's index in `song.playlist` (the last), −1 when the letter has no pattern.
pub fn add_letter_clip(song: &mut Song, track: i32, letter: i32, at: i64) -> i32 {
    let p = letter_pattern(song, track, letter);
    if p < 0 {
        return -1;
    }
    let mut clip = Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = p;
    clip.track = track;
    clip.start = at.max(0);
    clip.length = song.patterns[p as usize].effective_length(song.meter());
    // BandLab (capture C f): the new region overwrites what lies under it on the track — a region it starts
    // inside keeps its left part, one it ends inside goes on from its end (its own content, same end), one
    // it covers goes
    let from = clip.start;
    let to = clip.start + clip.length;
    let mut rights: Vec<Clip> = Vec::new();
    let mut clips = std::mem::take(song.playlist.edit());
    let mut kept: Vec<Clip> = Vec::with_capacity(clips.len());
    for c in clips.drain(..) {
        if c.track != track || c.start >= to || c.end() <= from {
            kept.push(c);
            continue;
        }
        if c.end() > to {
            let mut right = c.clone();
            right.offset += to - c.start;
            right.start = to;
            right.length = c.end() - to;
            right.uid = 0;
            rights.push(right);
        }
        if c.start < from {
            let len = from - c.start;
            let mut left = c;
            left.length = len;
            kept.push(left);
        }
        // else: covered by the new clip — it goes
    }
    kept.extend(rights);
    *song.playlist.edit() = kept;
    song.playlist.push(clip);
    song.playlist.len() as i32 - 1
}

/// The step count of a pattern of that song (its length in sixteenths; at least one bar).
pub fn step_count(song: &Song, pattern: i32) -> i32 {
    if !valid_pattern(song, pattern) {
        return 0;
    }
    let len = song.patterns[pattern as usize].effective_length(song.meter());
    ((len + TICKS_PER_STEP - 1) / TICKS_PER_STEP).max(1) as i32
}

/// The pattern's length in whole bars (1 at least).
pub fn length_bars(song: &Song, pattern: i32) -> i32 {
    if !valid_pattern(song, pattern) {
        return 1;
    }
    let bar = song.bar_ticks().max(1);
    ((song.patterns[pattern as usize].effective_length(song.meter()) + bar - 1) / bar).max(1) as i32
}

/// Sets the pattern's length to `bars` bars of the song's meter (1…8); the track's clips of it follow.
/// Notes past the new end stay in the pattern and come back when it grows.
pub fn set_length_bars(song: &mut Song, pattern: i32, bars: i32) {
    if valid_pattern(song, pattern) {
        song.patterns[pattern as usize].length_ticks = bars.clamp(1, 8) as i64 * song.bar_ticks();
    }
}

/// The step a velocity 0..1 is drawn with: BandLab draws a step at the default velocity in the track
/// colour and a softer step darker; LYNX's law: the share of the colour = 0.45 + 0.55 × velocity /
/// the default (capped at 1).
pub fn shade(velocity: f32) -> f32 {
    const STANDARD: f32 = 0.78; // Note's default velocity (FL's 100 of 128)
    (0.45f32 + 0.55f32 * velocity / STANDARD).clamp(0.45, 1.0)
}

/// The step of `pattern` the song plays now on that track, −1 when none: in Song mode a clip of the
/// pattern on the track under the position (the clip's own start offset and repeats counted); in Pattern
/// mode with that pattern current, the position in the pattern.
pub fn playing_step(song: &Song, track: i32, pattern: i32, pos: f64, playing: bool) -> i32 {
    if !playing || !valid_pattern(song, pattern) || pos < 0.0 {
        return -1;
    }
    let period = song.patterns[pattern as usize].effective_length(song.meter()) as f64;
    if period <= 0.0 {
        return -1;
    }
    let mut at = -1.0f64;
    if song.mode == PlayMode::Pattern {
        if song.current_pattern != pattern {
            return -1;
        }
        at = pos % period;
    } else {
        for c in song.playlist.iter() {
            if c.kind == ClipKind::Pattern
                && c.track == track
                && c.pattern == pattern
                && !c.muted
                && pos >= c.start as f64
                && pos < (c.start + c.length) as f64
            {
                at = (pos - c.start as f64 + c.offset as f64) % period;
                break;
            }
        }
    }
    if at < 0.0 {
        -1
    } else {
        (at / TICKS_PER_STEP as f64) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::links::PlaylistTrackMode;
    use lynx_core::song::playlist::PlaylistTrack;
    use lynx_core::song::Note;

    // Details190lrTests.inc `details190lr::drumSong`: a Drums track with a three-sound kit and a one-bar
    // starter (kick on steps 0 and 8), the starter pattern's clip filled over 2 bars. Built by hand here
    // (the C++ builds it with simpletracks::addTrack, whose local kindOf/insertOf view is ported above):
    // one audio track named "Drums" linked to insert 1, the kit channels on that insert, pattern A named
    // "Drums" with clips at 0 and at one bar.
    fn drum_song() -> (Song, i32) {
        let mut song = Song::default();
        song.mixer = CowVector::from_vec(Song::default_mixer(4));
        let track = 0;
        let mut t = PlaylistTrack::default();
        t.name = "Drums".to_string();
        t.mode = PlaylistTrackMode::Audio;
        t.mixer_track = 1;
        song.playlist_tracks.push(t);

        for name in ["Kick", "Snare", "Hat"] {
            let mut c = lynx_core::song::ChannelDef::default();
            c.name = name.to_string();
            c.instrument = InstrumentKind::Sampler;
            c.mixer_track = 1;
            song.channels.push(c);
        }

        let mut p = Pattern::default();
        p.name = "Drums".to_string();
        p.length_ticks = 16 * TICKS_PER_STEP;
        for step in [0, 8] {
            let mut n = Note::default();
            n.start = step * TICKS_PER_STEP;
            n.channel = 0;
            p.notes.push(n);
        }
        song.patterns.push(p);

        let bar = song.bar_ticks();
        for start in [0, bar] {
            let mut c = Clip::default();
            c.kind = ClipKind::Pattern;
            c.pattern = 0;
            c.track = track;
            c.start = start;
            c.length = bar;
            song.playlist.push(c);
        }
        song.mode = PlayMode::Song;
        (song, track)
    }

    #[test]
    fn drum_machine_rows_letters_and_clips() {
        // BandLab's drum machine is a view of the Drums track: one row per kit sound (kick at the bottom,
        // key A), pattern A is the track's own pattern, B … H are made on demand as "<track> B" …
        let (mut song, track) = drum_song();
        let rows = kit_rows(&song, track);
        assert_eq!(rows.len(), 3);
        assert_eq!(song.channels[rows[0] as usize].name, "Kick");
        assert_eq!(row_key(0), b'A');
        assert_eq!(row_key(1), b'O');
        assert_eq!(row_key(7), b'L');
        assert_eq!(row_key(8), 0);
        assert_eq!(row_for_key('f' as i32), 2);
        assert_eq!(row_for_key('L' as i32), 7);
        assert_eq!(row_for_key('Z' as i32), -1);

        let a = letter_pattern(&song, track, 0);
        assert!(a >= 0 && song.patterns[a as usize].name == "Drums");
        assert_eq!(step_count(&song, a), 16);
        assert_eq!(length_bars(&song, a), 1);
        assert!(song.patterns[a as usize].has_step(rows[0], 8));
        assert!(letter_pattern(&song, track, 1) < 0);
        assert_eq!(letters_with_pattern(&song, track), 1);

        let b = ensure_letter(&mut song, track, 1);
        assert!(b >= 0 && song.patterns[b as usize].name == "Drums B" && song.patterns[b as usize].notes.is_empty());
        assert_eq!(ensure_letter(&mut song, track, 1), b); // (made once)
        assert_eq!(step_count(&song, b), 16);
        assert_eq!(letter_of(&song, track, b), 1);
        assert_eq!(letters_with_pattern(&song, track), 3);

        // Length: bars of the meter; the steps follow
        set_length_bars(&mut song, b, 2);
        assert_eq!(step_count(&song, b), 32);
        assert_eq!(length_bars(&mut song, b), 2);

        // Add B at the playhead, unsnapped (BandLab): it overwrites the part of A's second clip under it
        // (A keeps its left part)
        let bar = song.bar_ticks();
        let before = song.playlist.len();
        let clip = add_letter_clip(&mut song, track, 1, bar + 500);
        assert!(clip >= 0 && song.playlist.len() == before + 1 && clip == song.playlist.len() as i32 - 1);
        assert_eq!(song.playlist[clip as usize].start, bar + 500);
        assert_eq!(song.playlist[clip as usize].length, 2 * bar);
        let length_at = |song: &Song, start: i64| -> i64 {
            for c in song.playlist.iter() {
                if c.track == track && c.start == start {
                    return c.length;
                }
            }
            -1
        };
        assert_eq!(length_at(&song, 0), bar);
        assert_eq!(length_at(&song, bar), 500);
        assert_eq!(add_letter_clip(&mut song, track, 5, 0), -1); // (F has no pattern)

        // the playing step: in the clip of B (song mode), and nothing outside the track's clips of that pattern
        assert_eq!(playing_step(&song, track, b, (bar + 500 + 5 * TICKS_PER_STEP + 10) as f64, true), 5);
        assert_eq!(playing_step(&song, track, b, (bar + 500 + 5 * TICKS_PER_STEP) as f64, false), -1);
        assert_eq!(playing_step(&song, track, b, 10.0, true), -1);
        assert_eq!(playing_step(&song, track, a, (bar / 2 + 3 * TICKS_PER_STEP) as f64, true), 11); // (A's first clip)

        // A one bar long put in the middle of B's clip: B keeps its left part, and goes on after A from where it was
        let inside = bar + 500 + bar / 2;
        assert!(add_letter_clip(&mut song, track, 0, inside) >= 0);
        assert_eq!(length_at(&song, bar + 500), bar / 2);
        assert_eq!(length_at(&song, inside), bar);
        let mut right = false;
        for c in song.playlist.iter() {
            if c.track == track && c.pattern == b && c.start == inside + bar {
                right = c.offset == bar / 2 + bar && c.end() == 3 * bar + 500;
            }
        }
        assert!(right);

        song.mode = PlayMode::Pattern;
        song.current_pattern = a;
        assert_eq!(playing_step(&song, track, a, (7 * bar + 9 * TICKS_PER_STEP) as f64, true), 9);
        assert_eq!(playing_step(&song, track, b, 0.0, true), -1);

        // velocity shade: the default velocity is the full colour, softer is darker, never below 0.45
        assert_eq!(shade(0.78), 1.0);
        assert_eq!(shade(1.0), 1.0);
        assert!(shade(0.39) < 0.8);
        assert_eq!(shade(0.0), 0.45);

        // not a Drums track: nothing
        assert!(kit_rows(&song, track + 1).is_empty());
        assert_eq!(letter_pattern(&song, track + 1, 0), -1);
        assert_eq!(ensure_letter(&mut song, track + 1, 1), -1);
    }

    #[test]
    fn letters_survive_a_track_rename() {
        // The C++ test renames through simpletracks::rename (not ported here); renaming the track and its
        // letter patterns by hand is exactly what that rename does to the names this module reads.
        let (mut song, track) = drum_song();
        let a = letter_pattern(&song, track, 0);
        let b = ensure_letter(&mut song, track, 1);
        song.playlist_tracks[track as usize].name = "Beat".to_string();
        song.patterns[a as usize].name = "Beat".to_string();
        song.patterns[b as usize].name = "Beat B".to_string();
        assert_eq!(letter_pattern(&song, track, 0), a);
        assert_eq!(letter_pattern(&song, track, 1), b);
    }

    #[test]
    fn row_keys_and_shade_edges() {
        assert_eq!(row_key(-1), 0);
        assert_eq!(row_key(2), b'F');
        assert_eq!(row_for_key('a' as i32), 0);
        assert_eq!(row_for_key('k' as i32), 6);
        assert_eq!(row_for_key(0), -1);
        assert_eq!(LENGTH_CHOICES, [1, 2, 4]);
        // longer than a bar rounds the bar count up; an unknown pattern has no steps and one bar
        let (song, _track) = drum_song();
        assert_eq!(step_count(&song, 99), 0);
        assert_eq!(length_bars(&song, 99), 1);
        assert_eq!(playing_step(&song, 0, 99, 0.0, true), -1);
        assert_eq!(playing_step(&song, 0, 0, -1.0, true), -1);
    }
}
