//! Port of `src/core/ClipWarp.h`.
//!
//! Warp from the Playlist: the audio clip menu's "Auto-warp" and "Quantize audio" run the audio editor's own commands on
//! the clicked clip; on a clip with markers a double-click on its flag strip adds one, and Alt + drag near a marker
//! moves it. Each is one undoable edit; a clip whose channel other clips also play gets its own channel first.
//!
//! `ClipSample`'s warp switch (`isWarped`, `warpedBeats`, `setWarp`) lives here; the rest of the module is
//! `clip_sample.rs`.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::layoutstyle::Style;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::{InstrumentKind, SamplerSettings, Song, WarpPoint};
use lynx_engine::time_stretch::{SampleData, detect_attacks};

use crate::auto_warp;
use crate::warp_edit;
use crate::warp_tools;

static SHOW_SPEEDS: AtomicBool = AtomicBool::new(true);
static DROP_AUTO_WARP_PATTERN: AtomicBool = AtomicBool::new(false);
static DROP_AUTO_WARP_CLIP_LAUNCH: AtomicBool = AtomicBool::new(true);

pub fn show_speeds() -> bool {
    SHOW_SPEEDS.load(Ordering::Relaxed)
}
pub fn set_show_speeds(on: bool) {
    SHOW_SPEEDS.store(on, Ordering::Relaxed);
}
pub fn drop_auto_warp_pattern() -> bool {
    DROP_AUTO_WARP_PATTERN.load(Ordering::Relaxed)
}
pub fn set_drop_auto_warp_pattern(on: bool) {
    DROP_AUTO_WARP_PATTERN.store(on, Ordering::Relaxed);
}
pub fn drop_auto_warp_clip_launch() -> bool {
    DROP_AUTO_WARP_CLIP_LAUNCH.load(Ordering::Relaxed)
}
pub fn set_drop_auto_warp_clip_launch(on: bool) {
    DROP_AUTO_WARP_CLIP_LAUNCH.store(on, Ordering::Relaxed);
}

pub fn file_seconds(sample: &SampleData) -> f64 {
    if sample.sample_rate > 0.0 { sample.frames() as f64 / sample.sample_rate } else { 0.0 }
}

// `clipsample::isWarped`.
pub fn is_warped(s: &SamplerSettings) -> bool {
    s.stretch_beats > 0.0
}

// `clipsample::warpedBeats`: the beats the file lasts when warped.
pub fn warped_beats(s: &SamplerSettings, file_seconds: f64, bpm: f64) -> f64 {
    if s.warp.len() >= 2 {
        let mut copy = s.clone();
        warp_edit::sync_length(&mut copy, file_seconds);
        copy.stretch_beats as f64
    } else {
        file_seconds * bpm.max(1.0) / 60.0
    }
}

/// The Warp switch on channel `channel`'s sample (a file of `file_seconds`). The markers stay while it is off. Its
/// offset and length scale with the content's new length. Returns false when nothing changed.
pub fn set_warp(song: &mut Song, channel: i32, on: bool, file_seconds: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() || !(file_seconds > 0.0) {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    if is_warped(sampler) == on {
        return false;
    }
    let unwarped = file_seconds * song.bpm.max(1.0) / 60.0;
    let warped = if on { warped_beats(sampler, file_seconds, song.bpm) } else { sampler.stretch_beats as f64 };
    if !(warped > 0.0) {
        return false;
    }
    let scale = if on { warped / unwarped } else { unwarped / warped };
    let stretch = if on { warped as f32 } else { 0.0f32 };
    song.channels[channel as usize].sampler.stretch_beats = stretch;
    if (scale - 1.0).abs() > 1.0e-9 {
        song.for_each_clip_list(|clips| {
            for c in clips {
                if c.kind == ClipKind::Audio && c.channel == channel {
                    let offset = (c.offset as f64 + c.offset_fraction as f64) * scale;
                    c.offset = offset.floor() as i64;
                    c.offset_fraction = (offset - c.offset as f64) as f32;
                    c.length = (((c.length as f64) * scale).round() as i64).max(1);
                    c.fade_in = c.fade_in.min(c.length);
                    c.fade_out = c.fade_out.min(c.length - c.fade_in);
                }
            }
        });
    }
    true
}

/// Auto-warp: markers from the tempo (the file name's, else its length) and, in a long recording, on every bar.
/// Returns the markers placed (0: nothing to lock to, the song unchanged).
pub fn auto_warp(song: &mut Song, clip: i32, sample: &SampleData, file_name: &str) -> i32 {
    let seconds = file_seconds(sample);
    if !(seconds > 0.0) {
        return 0;
    }
    let o = auto_warp::Options {
        song_bpm: song.bpm,
        beats_per_bar: song.beats_per_bar.max(1) as f64,
        known_bpm: auto_warp::bpm_in_name(file_name),
        ..Default::default()
    };
    let result = auto_warp::analyse(sample, o);
    if result.markers.len() < 2 {
        return 0;
    }
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return 0;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    warp_edit::ensure_markers(sampler, seconds, song.bpm);
    sampler.warp = result.markers.clone();
    sampler.keep_pitch = true;
    warp_edit::sync_length(sampler, seconds);
    result.markers.len() as i32
}

/// The attacks of the file (seconds), as the audio editor finds them for Quantize audio.
pub fn attacks(sample: &SampleData) -> Vec<f64> {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return Vec::new();
    }
    let mut mono = sample.left.clone();
    if sample.is_stereo() {
        for i in 0..mono.len() {
            mono[i] = 0.5 * (mono[i] + sample.right[i]);
        }
    }
    detect_attacks(&mono, sample.sample_rate, 6.0).into_iter().map(|a| a as f64 / sample.sample_rate).collect()
}

/// Quantize audio over the part of the file the clip plays, to the audio editor's default grid (1/16, 100 %).
pub fn quantize(song: &mut Song, clip: i32, sample: &SampleData, grid_beats: f64, amount: f64) -> i32 {
    let seconds = file_seconds(sample);
    if !(seconds > 0.0) {
        return 0;
    }
    let points = attacks(sample);
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return 0;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    warp_edit::ensure_markers(sampler, seconds, song.bpm);
    let placed = warp_tools::quantize(sampler, &points, 0.0, seconds, grid_beats, amount);
    warp_edit::sync_length(sampler, seconds);
    placed
}

/// A double-click on the warp flag strip of a Playlist clip: a marker where the clip plays file second `seconds`.
pub fn add_marker(song: &mut Song, clip: i32, seconds: f64, file_seconds: f64) -> i32 {
    if !(file_seconds > 0.0) || seconds <= 0.0 || seconds >= file_seconds {
        return -1;
    }
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return -1;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    let played = warp_edit::editable_markers(sampler, file_seconds);
    if played.len() >= 2 {
        sampler.warp = played;
    }
    warp_edit::ensure_markers(sampler, file_seconds, song.bpm);
    let added = warp_edit::add_marker(sampler, seconds);
    warp_edit::sync_length(sampler, file_seconds);
    added
}

/// "Edit stretch markers": the clip's channel gets its start and end markers at its current timing.
pub fn begin_edit(song: &mut Song, clip: i32, file_seconds: f64) -> bool {
    if !(file_seconds > 0.0) {
        return false;
    }
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    if warp_edit::editable_markers(sampler, file_seconds).len() >= 2 {
        sampler.warp = warp_edit::editable_markers(sampler, file_seconds);
    }
    warp_edit::ensure_markers(sampler, file_seconds, song.bpm)
}

/// "Add markers at transients": a marker on every attack of the file, on the beat it plays now.
pub fn add_at_transients(song: &mut Song, clip: i32, sample: &SampleData) -> i32 {
    let seconds = file_seconds(sample);
    if !begin_edit(song, clip, seconds) {
        return 0;
    }
    let channel = song.playlist[clip as usize].channel;
    let points = attacks(sample);
    let sampler = &mut song.channels[channel as usize].sampler;
    let added = warp_tools::insert_markers(sampler, &points);
    warp_edit::sync_length(sampler, seconds);
    added
}

/// "Remove all stretch markers": the channel plays at one speed again over the beats it lasts now.
pub fn remove_all(song: &mut Song, clip: i32) -> bool {
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() || song.channels[channel as usize].sampler.warp.is_empty() {
        return false;
    }
    song.channels[channel as usize].sampler.warp.clear();
    true
}

/// A flag's own menu: marker `index` removed.
pub fn remove_marker(song: &mut Song, clip: i32, index: i32, file_seconds: f64) -> bool {
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    sampler.warp = warp_edit::editable_markers(sampler, file_seconds);
    let removed = warp_edit::remove_marker(sampler, index);
    warp_edit::sync_length(sampler, file_seconds);
    removed
}

/// A flag's own menu: marker `index` moved onto beat `beats`.
pub fn move_marker(song: &mut Song, clip: i32, index: i32, beats: f64, file_seconds: f64) -> bool {
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    sampler.warp = warp_edit::editable_markers(sampler, file_seconds);
    if index <= 0 || index >= sampler.warp.len() as i32 {
        return false;
    }
    warp_edit::move_marker(sampler, index, beats, file_seconds);
    true
}

/// Shift + drag on a flag: the marker stays on its beat, the audio under it slides to file second `seconds`.
pub fn slide_marker(song: &mut Song, clip: i32, index: i32, seconds: f64, file_seconds: f64) -> bool {
    let channel = warp_edit::channel_for_clip_edit(song, clip);
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    sampler.warp = warp_edit::editable_markers(sampler, file_seconds);
    let slid = warp_tools::slide_marker(sampler, index, seconds);
    warp_edit::sync_length(sampler, file_seconds);
    slid
}

/// The playback speed of each stretch between two markers: > 1 faster than the file, < 1 slower.
pub fn speeds(markers: &[WarpPoint], bpm: f64, clip_stretch: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for k in 0..markers.len().saturating_sub(1) {
        let played = (markers[k + 1].beats - markers[k].beats) * 60.0 / bpm.max(1.0) * clip_stretch.clamp(0.01, 100.0);
        out.push(if played > 0.0 { (markers[k + 1].seconds - markers[k].seconds) / played } else { 1.0 });
    }
    out
}

pub fn drop_auto_warps(style: Style) -> bool {
    match style {
        Style::ClipLaunch => drop_auto_warp_clip_launch(),
        Style::Pattern => drop_auto_warp_pattern(),
        Style::Simple => false,
    }
}

/// Which dropped samples are warped: one with a tempo in its name, else one of 2 seconds or more whose analysis gives
/// a tempo of 60…200 BPM over at least one bar.
pub fn drop_warps(r: &auto_warp::Result, seconds: f64, tempo_in_name: bool, beats_per_bar: f64) -> bool {
    if r.markers.len() < 2 {
        return false;
    }
    if tempo_in_name {
        return true;
    }
    let beats = r.markers.last().unwrap().beats - r.markers[0].beats;
    seconds >= 2.0 && r.bpm >= 60.0 && r.bpm <= 200.0 && beats >= beats_per_bar - 1.0e-6
}

/// Auto-warp channel `channel` (an audio clip channel just made for a dropped file). False when it stays at its own
/// speed.
pub fn auto_warp_dropped(song: &mut Song, channel: i32, sample: &SampleData, file_name: &str) -> bool {
    if channel < 0
        || channel as usize >= song.channels.size()
        || song.channels[channel as usize].instrument != InstrumentKind::AudioClip
    {
        return false;
    }
    let seconds = file_seconds(sample);
    if !(seconds > 0.0) || is_warped(&song.channels[channel as usize].sampler) {
        return false;
    }
    let o = auto_warp::Options {
        song_bpm: song.bpm,
        beats_per_bar: song.beats_per_bar.max(1) as f64,
        known_bpm: auto_warp::bpm_in_name(file_name),
        ..Default::default()
    };
    let result = auto_warp::analyse(sample, o);
    if !drop_warps(&result, seconds, o.known_bpm > 0.0, o.beats_per_bar) {
        return false;
    }
    song.channels[channel as usize].sampler.warp = result.markers;
    song.channels[channel as usize].sampler.keep_pitch = true;
    set_warp(song, channel, true, seconds)
}
