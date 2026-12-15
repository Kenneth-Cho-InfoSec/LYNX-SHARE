//! The Simple workflow's Sampler track (round 190fo): 16 pads in a 4 × 4 grid, each holding one
//! sound. Each pad is one FL Sampler channel playing through the track's one insert; its
//! settings are the channel's own fields, and `ChannelDef::simple_pad` keeps the few a channel
//! has no field for (mode, tone, release, group, colour), which `apply` turns into the
//! channel's settings.
//!
//! Port of `core/SimplePads.{h,cpp}`. The `simpletracks::kindOf` / `insertOf` questions those
//! use to find a pad's track are not in this crate yet (SimpleTracks lives with the Simple
//! layout's track creation), so the pads-relevant slice of them is ported locally below,
//! exactly as `SimpleTracks.cpp` decides it for an audio track.

use crate::song::channel::{ChannelDef, InstrumentKind, SampleZone};
use crate::song::links::PlaylistTrackMode;
use crate::song::song::Song;

pub const PAD_COUNT: i32 = 16;
pub const PAD_KEY: i32 = 60; // the note a pad channel plays its sample at (FL's C5)
pub const GROUP_COUNT: i32 = 4; // choke groups 1…4 (0 = none)
pub const COLOUR_COUNT: i32 = 8; // pad colours 1…8 (0 = the track's)
pub const MAX_ATTACK: f32 = 1.0;
pub const MAX_RELEASE: f32 = 4.0;
pub const MAX_PITCH: f32 = 12.0;
pub const ONE_SHOT_SECONDS: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Gate,
    OneShot,
    Loop,
}

pub fn mode_of(channel: &ChannelDef) -> Mode {
    match channel.simple_pad.mode {
        1 => Mode::OneShot,
        2 => Mode::Loop,
        _ => Mode::Gate,
    }
}

/// "Gate", "One-shot", "Loop" (English, for tr()).
pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Gate => "Gate",
        Mode::OneShot => "One-shot",
        Mode::Loop => "Loop",
    }
}

const KEY_ROWS: &[u8; 16] = b"VBNMFGHJRTYU4567"; // pad 0 … 15, bottom row first

/// The typing key that plays pad `pad` (0…15, bottom-left first); `'\0'` for a pad out of range.
pub fn typing_key(pad: i32) -> char {
    if (0..PAD_COUNT).contains(&pad) {
        KEY_ROWS[pad as usize] as char
    } else {
        '\0'
    }
}

/// The pad a typing key plays (any case), −1 when the key is not one of them.
pub fn pad_for_key(key_code: i32) -> i32 {
    let mut key_code = key_code;
    if ('a' as i32..='z' as i32).contains(&key_code) {
        key_code -= 'a' as i32 - 'A' as i32;
    }
    for i in 0..PAD_COUNT {
        if KEY_ROWS[i as usize] as i32 == key_code {
            return i;
        }
    }
    -1
}

/// One knob from a low-pass (below 0) through off (0) to a high-pass (above 0): an even sweep
/// per octave, low-pass 22.05 kHz → 100 Hz, high-pass 20 Hz → 8 kHz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub on: bool,
    pub filter_type: i32, // SamplerSettings::filter_type: 0 low-pass, 2 high-pass
    pub cutoff: f32,
}

impl Default for Tone {
    fn default() -> Self {
        Self { on: false, filter_type: 0, cutoff: 20000.0 }
    }
}

pub fn tone_filter(tone: f32) -> Tone {
    let mut t = Tone::default();
    let tone = tone.clamp(-1.0, 1.0);
    if tone.abs() < 0.005 {
        return t;
    }
    t.on = true;
    if tone < 0.0 {
        t.filter_type = 0;
        t.cutoff = 22050.0 * (100.0f32 / 22050.0).powf(-tone);
    } else {
        t.filter_type = 2;
        t.cutoff = 20.0 * 400.0f32.powf(tone);
    }
    t
}

/// "Off", "Low-pass 1.2 kHz", "High-pass 300 Hz" (English; the UI translates the words).
pub fn tone_text(tone: f32) -> String {
    let t = tone_filter(tone);
    if !t.on {
        return "Off".to_string();
    }
    let buf = if t.cutoff >= 1000.0 {
        format!("{:.1} kHz", t.cutoff / 1000.0)
    } else {
        format!("{} Hz", t.cutoff.round() as i32)
    };
    format!("{}{}", if t.filter_type == 0 { "Low-pass " } else { "High-pass " }, buf)
}


/// Puts a pad's own settings into its channel's sampler: the mode (gate: a short release at
/// least; one-shot: plays the region to its end; loop: the region repeats while the note is
/// held, through one zone whose loop is the region), the release, the tone filter and the
/// choke group (a cut group of this insert only). `sample_frames` is the sample's length
/// (0 = unknown: a loop pad then plays as a gate pad).
pub fn apply(channel: &mut ChannelDef, sample_frames: i64) {
    let mode = mode_of(channel);
    channel.simple_pad.release = channel.simple_pad.release.clamp(0.0, MAX_RELEASE);
    let sampler = &mut channel.sampler;
    sampler.decay = 0.0;
    sampler.sustain = 1.0;
    // a gate or loop pad stops when its key is let go: at least 5 ms of release (no click);
    // 0 means one-shot to the Sampler
    sampler.release = if mode == Mode::OneShot { 0.0 } else { channel.simple_pad.release.max(0.005) };
    sampler.attack = sampler.attack.clamp(0.0, MAX_ATTACK);
    sampler.pitch = sampler.pitch.clamp(-MAX_PITCH, MAX_PITCH);

    let tone = tone_filter(channel.simple_pad.tone);
    sampler.filter_type = tone.filter_type;
    sampler.cutoff = if tone.on { tone.cutoff } else { 20000.0 };
    if !tone.on {
        sampler.filter_type = 0;
    }

    // choke group: FL's cut groups are song-wide numbers, so a pad's group is made this
    // insert's own
    channel.simple_pad.group = channel.simple_pad.group.clamp(0, GROUP_COUNT);
    let cut = if channel.simple_pad.group > 0 {
        1000 + channel.mixer_track.max(0) * 8 + channel.simple_pad.group
    } else {
        0
    };
    channel.cut_group = cut;
    channel.cut_by = cut;

    // loop: one zone over every key, its loop = the played region, repeated while the note
    // is held
    channel.zones.clear();
    if mode == Mode::Loop && sample_frames > 32 && !channel.sample_path.is_empty() {
        let first = (channel.sampler.region_start.clamp(0.0, 1.0) as f64 * sample_frames as f64).floor() as i64;
        let last = (channel.sampler.region_end.clamp(0.0, 1.0) as f64 * sample_frames as f64).floor() as i64 - 1;
        if last > first + 32 {
            channel.zones.push(SampleZone {
                path: channel.sample_path.clone(),
                root_key: PAD_KEY,
                loop_start: first,
                loop_end: last,
                loop_mode: 2,
                ..Default::default()
            });
        }
    }
    channel.simple_pad.colour = channel.simple_pad.colour.clamp(0, COLOUR_COUNT);
}

/// The 16 empty pads of a new Sampler track (no sample yet; the caller adds them as the
/// track's kit): Sampler channels named "Pad 1"…"Pad 16".
pub fn empty_kit() -> Vec<ChannelDef> {
    let mut kit = Vec::new();
    for i in 0..PAD_COUNT {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.name = format!("Pad {}", i + 1);
        c.simple_pad.index = i;
        apply(&mut c, 0);
        kit.push(c);
    }
    kit
}

// --- the pads-relevant slice of core/SimpleTracks.cpp ---------------------------------------
// `kindOf` decides "pads" for an audio track linked to an insert that has instruments, one of
// them marked as a pad channel; `insertOf` is that track's mixer track. `validInsert` there
// also requires insert > 0.

fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && insert < song.mixer.len() as i32
}

fn insert_of(song: &Song, track: i32) -> i32 {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return -1;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode == PlaylistTrackMode::Audio && valid_insert(song, t.mixer_track) {
        return t.mixer_track;
    }
    -1
}

fn valid_track(song: &Song, track: i32) -> bool {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return false;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode != PlaylistTrackMode::Audio || !valid_insert(song, t.mixer_track) {
        return false;
    }
    let insert = t.mixer_track;
    let has_instruments = song.channels.iter().any(|c| {
        c.mixer_track == insert && c.instrument != InstrumentKind::AudioClip && c.instrument != InstrumentKind::Controller
    });
    has_instruments
        && song.channels.iter().any(|c| c.mixer_track == insert && c.simple_pad.index >= 0)
}

/// The channel of pad `pad` on Sampler track `track`, −1 when there is none.
pub fn pad_channel(song: &Song, track: i32, pad: i32) -> i32 {
    if !(0..PAD_COUNT).contains(&pad) || !valid_track(song, track) {
        return -1;
    }
    let insert = insert_of(song, track);
    for (i, c) in song.channels.iter().enumerate() {
        if c.mixer_track == insert && c.simple_pad.index == pad {
            return i as i32;
        }
    }
    -1
}

/// The channels of the track's pads by pad index (−1 for a missing pad), always PAD_COUNT
/// entries.
pub fn pad_channels(song: &Song, track: i32) -> Vec<i32> {
    let mut out = vec![-1; PAD_COUNT as usize];
    if !valid_track(song, track) {
        return out;
    }
    let insert = insert_of(song, track);
    for (i, c) in song.channels.iter().enumerate() {
        if c.mixer_track == insert
            && (0..PAD_COUNT).contains(&c.simple_pad.index)
            && out[c.simple_pad.index as usize] < 0
        {
            out[c.simple_pad.index as usize] = i as i32;
        }
    }
    out
}

/// True when the pad has a sample.
pub fn has_sample(song: &Song, track: i32, pad: i32) -> bool {
    let c = pad_channel(song, track, pad);
    c >= 0 && !song.channels[c as usize].sample_path.is_empty()
}

fn pad_at(song: &mut Song, track: i32, pad: i32) -> Option<usize> {
    let c = pad_channel(song, track, pad);
    if c >= 0 {
        Some(c as usize)
    } else {
        None
    }
}

/// A sample on a pad: the channel's sample and name; region, reverse, gain and the pad's
/// tone / pitch reset (volume, pan, group and colour stay: they belong to the pad). The mode
/// follows the sound when its length is known (`seconds` > 0): a short hit (up to
/// ONE_SHOT_SECONDS) plays One-shot, anything longer Gate. `seconds` = 0 keeps the pad's mode.
pub fn load_sample(song: &mut Song, track: i32, pad: i32, path: &str, name: &str, sample_frames: i64, seconds: f64) -> bool {
    let Some(c) = pad_at(song, track, pad) else { return false };
    if path.is_empty() {
        return false;
    }
    {
        let ch = &mut song.channels.edit()[c];
        ch.sample_path = path.to_string();
        ch.name = if name.is_empty() { format!("Pad {}", pad + 1) } else { name.to_string() };
        ch.sampler.region_start = 0.0;
        ch.sampler.region_end = 1.0;
        ch.sampler.reverse = false;
        ch.sampler.gain_db = 0.0;
        ch.sampler.pitch = 0.0;
        ch.simple_pad.tone = 0.0;
        if seconds > 0.0 {
            ch.simple_pad.mode = if seconds <= ONE_SHOT_SECONDS { 1 } else { 0 };
        }
    }
    let ch = &mut song.channels.edit()[c];
    apply(ch, sample_frames);
    true
}

pub fn clear_pad(song: &mut Song, track: i32, pad: i32) -> bool {
    let Some(c) = pad_at(song, track, pad) else { return false };
    let (keep, insert, group, colour, uid) = {
        let ch = &song.channels[c];
        (ch.simple_pad.index, ch.mixer_track, ch.group, ch.colour, ch.uid)
    };
    let mut fresh = ChannelDef::default();
    fresh.instrument = InstrumentKind::Sampler;
    fresh.name = format!("Pad {}", pad + 1);
    fresh.mixer_track = insert;
    fresh.group = group;
    fresh.colour = colour;
    fresh.uid = uid;
    fresh.simple_pad.index = keep;
    song.channels.edit()[c] = fresh;
    let ch = &mut song.channels.edit()[c];
    apply(ch, 0);
    true
}

/// Copies pad `from` (sound and settings) onto pad `to`.
pub fn copy_pad(song: &mut Song, track: i32, from: i32, to: i32, sample_frames: i64) -> bool {
    let a = pad_channel(song, track, from);
    let b = pad_channel(song, track, to);
    if a < 0 || b < 0 || a == b {
        return false;
    }
    let src = song.channels[a as usize].clone();
    {
        let dst = &mut song.channels.edit()[b as usize];
        let uid = dst.uid;
        dst.sample_path = src.sample_path.clone();
        dst.name = src.name.clone();
        dst.sampler = src.sampler.clone();
        dst.volume = src.volume;
        dst.pan = src.pan;
        dst.simple_pad = src.simple_pad;
        dst.simple_pad.index = to;
        dst.uid = uid;
    }
    let dst = &mut song.channels.edit()[b as usize];
    apply(dst, sample_frames);
    true
}

/// Swaps two pads (sound, settings and notes go with the pad: the pads' places change, the
/// music doesn't).
pub fn swap_pads(song: &mut Song, track: i32, a: i32, b: i32) -> bool {
    let ca = pad_channel(song, track, a);
    let cb = pad_channel(song, track, b);
    if ca < 0 || cb < 0 || ca == cb {
        return false;
    }
    let channels = song.channels.edit();
    let ia = channels[ca as usize].simple_pad.index;
    channels[ca as usize].simple_pad.index = channels[cb as usize].simple_pad.index;
    channels[cb as usize].simple_pad.index = ia;
    true
}

/// Normalize: the gain (dB, within the Sampler's ±24) that brings `peak` (linear, of the
/// played region) to 0 dBFS.
pub fn normalize_gain_db(peak: f32) -> f32 {
    if !(peak > 1.0e-6) {
        return 0.0;
    }
    (-20.0 * peak.log10()).clamp(-24.0, 24.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::playlist::PlaylistTrack;

    /// A Sampler track with its 16 pads on a default song, built the way SimpleTracks'
    /// addTrack lands the kit: one audio track linked to insert 1, the pads' channels on it
    /// in one channel group.
    fn pads_song() -> (Song, i32, i32) {
        let mut s = Song::make_default();
        // A track of our own at the end of the playlist tracks.
        s.playlist_tracks.push(PlaylistTrack::default());
        let track = s.playlist_tracks.len() as i32 - 1;
        let insert = 1;
        {
            let t = &mut s.playlist_tracks[track as usize];
            t.mode = PlaylistTrackMode::Audio;
            t.mixer_track = insert;
            t.name = "Sampler".to_string();
        }
        let mut kit = empty_kit();
        for c in &mut kit {
            c.mixer_track = insert;
            c.group = 3;
        }
        for c in kit {
            s.channels.edit().push(c);
        }
        (s, track, insert)
    }

    // simple190fo_pads_track_shape (SimplePads190foTests.inc; the addTrack half is
    // SimpleTracks', covered with that port)
    #[test]
    fn pads_track_shape() {
        let (mut s, track, insert) = pads_song();
        let chans = pad_channels(&s, track);
        assert_eq!(chans.len(), PAD_COUNT as usize);
        for p in 0..PAD_COUNT {
            let c = chans[p as usize];
            assert!(c >= 0 && pad_channel(&s, track, p) == c);
            let ch = &s.channels[c as usize];
            assert_eq!(ch.instrument, InstrumentKind::Sampler);
            assert_eq!(ch.mixer_track, insert);
            assert_eq!(ch.group, 3);
            assert!(ch.sample_path.is_empty() && !has_sample(&s, track, p));
            assert_eq!(ch.name, format!("Pad {}", p + 1));
        }
        assert_eq!(pad_channel(&s, track, 16), -1);
        assert_eq!(pad_channel(&s, track, -1), -1);
        // a track that is not a pads track has no pads (a kit channel elsewhere is not a pad
        // of this track): clear the pad marks and the track stops being one
        for c in s.channels.edit().iter_mut() {
            if c.mixer_track == insert {
                c.simple_pad.index = -1;
            }
        }
        assert_eq!(pad_channel(&s, track, 0), -1);
        assert!(pad_channels(&s, track).iter().all(|&c| c == -1));
        // (restore one channel's mark so apply's choke groups below see a pads track again is
        // unnecessary: apply works on the channel alone)
        let _ = &mut s;
    }

    #[test]
    fn choke_groups_are_per_insert() {
        let (mut s, track, insert) = pads_song();
        let other_track = {
            s.playlist_tracks.push(PlaylistTrack::default());
            let t = s.playlist_tracks.len() as i32 - 1;
            t as i32
        };
        s.playlist_tracks[other_track as usize].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[other_track as usize].mixer_track = 2;
        let mut kit = empty_kit();
        for c in &mut kit {
            c.mixer_track = 2;
        }
        for c in kit {
            s.channels.edit().push(c);
        }
        let a = pad_channel(&s, track, 0) as usize;
        let b = pad_channel(&s, other_track, 0) as usize;
        s.channels.edit()[a].simple_pad.group = 1;
        s.channels.edit()[b].simple_pad.group = 1;
        apply(&mut s.channels.edit()[a], 0);
        apply(&mut s.channels.edit()[b], 0);
        let (a_group, a_cut_by) = (s.channels[a].cut_group, s.channels[a].cut_by);
        let (b_group, _b_cut_by) = (s.channels[b].cut_group, s.channels[b].cut_by);
        assert!(a_group > 0 && a_group == a_cut_by && b_group > 0 && a_group != b_group);
        assert_eq!(insert, 1);
    }

    // simple190fo_pad_keys_tone_and_modes (SimplePads190foTests.inc)
    #[test]
    fn pad_keys_tone_and_modes() {
        let rows = "VBNMFGHJRTYU4567";
        for p in 0..PAD_COUNT {
            assert_eq!(typing_key(p), rows.chars().nth(p as usize).unwrap());
            assert_eq!(pad_for_key(rows.chars().nth(p as usize).unwrap() as i32), p);
            let lower = rows.chars().nth(p as usize).unwrap().to_ascii_lowercase();
            assert_eq!(pad_for_key(lower as i32), p);
        }
        assert_eq!(pad_for_key('Z' as i32), -1);
        assert_eq!(pad_for_key('8' as i32), -1);
        assert_eq!(typing_key(16), '\0');
        assert_eq!(typing_key(-1), '\0');

        // tone: off at 0, low-pass 22.05 kHz → 100 Hz, high-pass 20 Hz → 8 kHz, even per octave
        assert!(!tone_filter(0.0).on && tone_text(0.0) == "Off");
        assert_eq!(tone_filter(-1.0).filter_type, 0);
        assert!((tone_filter(-1.0).cutoff - 100.0).abs() < 0.5);
        assert!((tone_filter(-0.5).cutoff - (22050.0f32 * 100.0).sqrt()).abs() < 1.0);
        assert_eq!(tone_filter(1.0).filter_type, 2);
        assert!((tone_filter(1.0).cutoff - 8000.0).abs() < 1.0);
        assert!(tone_filter(0.5).cutoff > 300.0 && tone_filter(0.5).cutoff < 500.0);
        assert_eq!(tone_text(-1.0), "Low-pass 100 Hz");
        assert_eq!(tone_text(1.0), "High-pass 8.0 kHz");
        assert_eq!(mode_name(Mode::Gate), "Gate");
        assert_eq!(mode_name(Mode::OneShot), "One-shot");
        assert_eq!(mode_name(Mode::Loop), "Loop");

        // modes on the channel: gate = a release of 5 ms at least, one-shot = the
        // Sampler's one-shot, loop = one zone
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sample_path = "tone".to_string();
        c.mixer_track = 3;
        c.simple_pad.index = 0;
        apply(&mut c, 9600);
        assert_eq!(mode_of(&c), Mode::Gate);
        assert!(c.sampler.release >= 0.005 && c.zones.is_empty());
        c.simple_pad.release = 0.3;
        apply(&mut c, 9600);
        assert!((c.sampler.release - 0.3).abs() < 1.0e-6);
        c.simple_pad.mode = 1;
        apply(&mut c, 9600);
        assert_eq!(c.sampler.release, 0.0);
        assert!(c.zones.is_empty());
        c.simple_pad.mode = 2;
        c.sampler.region_start = 0.25;
        c.sampler.region_end = 0.75;
        apply(&mut c, 9600);
        assert_eq!(c.zones.len(), 1);
        assert_eq!(c.zones[0].loop_mode, 2);
        assert_eq!(c.zones[0].loop_start, 2400);
        assert_eq!(c.zones[0].loop_end, 7199);
        assert_eq!(c.zones[0].root_key, PAD_KEY);
        assert_eq!(c.zones[0].path, "tone");
        apply(&mut c, 0); // (length unknown: plays as a gate pad)
        assert!(c.zones.is_empty());
        c.simple_pad.mode = 0;
        // ranges are kept
        c.sampler.pitch = 30.0;
        c.sampler.attack = 5.0;
        c.simple_pad.release = 9.0;
        c.simple_pad.group = 7;
        apply(&mut c, 9600);
        assert_eq!(c.sampler.pitch, MAX_PITCH);
        assert_eq!(c.sampler.attack, MAX_ATTACK);
        assert_eq!(c.simple_pad.release, MAX_RELEASE);
        assert_eq!(c.simple_pad.group, 4);
        assert!((normalize_gain_db(0.5) - 6.0206).abs() < 0.01);
        assert_eq!(normalize_gain_db(0.0), 0.0);
        assert_eq!(normalize_gain_db(0.001), 24.0);
    }

    // simple190fo_pad_edits (SimplePads190foTests.inc)
    #[test]
    fn pad_edits() {
        let (mut s, track, insert) = pads_song();
        assert!(load_sample(&mut s, track, 2, "/kits/snare.wav", "snare", 9600, 0.0));
        let c2 = pad_channel(&s, track, 2);
        assert_eq!(s.channels[c2 as usize].sample_path, "/kits/snare.wav");
        assert_eq!(s.channels[c2 as usize].name, "snare");
        assert!(has_sample(&s, track, 2));
        s.channels.edit()[c2 as usize].simple_pad.mode = 1;
        s.channels.edit()[c2 as usize].volume = 0.5;
        s.channels.edit()[c2 as usize].sampler.pitch = 3.0;
        // a new sample keeps the pad's mode (length unknown) and volume, resets pitch and region
        assert!(load_sample(&mut s, track, 2, "/kits/clap.wav", "clap", 9600, 0.0));
        assert_eq!(s.channels[c2 as usize].simple_pad.mode, 1);
        assert_eq!(s.channels[c2 as usize].volume, 0.5);
        assert_eq!(s.channels[c2 as usize].sampler.pitch, 0.0);
        // with its length known: a short hit plays One-shot, a longer sound Gate
        assert!(load_sample(&mut s, track, 2, "/kits/pad.wav", "pad", 96000, 2.0));
        assert_eq!(s.channels[c2 as usize].simple_pad.mode, 0);
        assert!(load_sample(&mut s, track, 2, "/kits/clap.wav", "clap", 9600, 0.2));
        assert_eq!(s.channels[c2 as usize].simple_pad.mode, 1);
        // copy, swap (the notes stay on their channels: the music doesn't change), clear
        assert!(copy_pad(&mut s, track, 2, 9, 9600));
        let c9 = pad_channel(&s, track, 9);
        assert_ne!(c9, c2);
        assert_eq!(s.channels[c9 as usize].sample_path, "/kits/clap.wav");
        assert_eq!(s.channels[c9 as usize].simple_pad.index, 9);
        assert_eq!(s.channels[c9 as usize].volume, 0.5);
        assert!(swap_pads(&mut s, track, 2, 5));
        assert_eq!(pad_channel(&s, track, 5), c2);
        assert_eq!(s.channels[c2 as usize].simple_pad.index, 5);
        assert!(clear_pad(&mut s, track, 5));
        assert_eq!(s.channels[c2 as usize].sample_path, "");
        assert_eq!(s.channels[c2 as usize].simple_pad.index, 5);
        assert_eq!(s.channels[c2 as usize].mixer_track, insert);
        assert_eq!(s.channels[c2 as usize].group, 3);
        assert_eq!(s.channels[c2 as usize].name, "Pad 6");
        assert!(!copy_pad(&mut s, track, 3, 3, 0));
        assert!(!swap_pads(&mut s, track, 3, 99));
        assert!(!load_sample(&mut s, 99, 0, "x", "x", 0, 0.0));
        assert_eq!(pad_channels(&s, track).len(), PAD_COUNT as usize);
    }
}
