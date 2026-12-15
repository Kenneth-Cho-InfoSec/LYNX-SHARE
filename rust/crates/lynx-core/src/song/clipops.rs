//! Playlist clip tools: joins, crossfades, fades and curves, mute and gain helpers.
//! Port of the corresponding slice of `src/core/ClipOps.h`. The sample-file tools (pitch / reverse /
//! unique / merge / normalize / automate) wait for the SampleData view they need.

use super::clip::{Clip, ClipKind};
use super::song::Song;
use crate::cowvector::CowVector;

// ---- FL's per-clip declicker ---------------------------------------------------------

pub const DECLICK_AUTOMATIC: i32 = 0;
pub const DECLICK_JOINED: i32 = 1;
pub const DECLICK_ENABLED: i32 = 2;
pub const DECLICK_DISABLED: i32 = 3;

pub fn declick_choice(c: &Clip, side: i32) -> i32 {
    ((c.fl_fade_flags >> if side == 0 { 2 } else { 14 }) & 7) as i32
}

pub fn set_declick_choice(c: &mut Clip, side: i32, choice: i32) {
    let shift = if side == 0 { 2 } else { 14 };
    c.fl_fade_flags = (c.fl_fade_flags & !(7u32 << shift)) | (((choice as u32) & 7) << shift);
}

pub fn manual_fade(c: &Clip, side: i32) -> bool {
    c.fl_fade_flags & if side == 0 { 1 } else { 2 } != 0
}

pub fn set_manual_fade(c: &mut Clip, side: i32, on: bool) {
    let bit = if side == 0 { 1 } else { 2 };
    c.fl_fade_flags = if on { c.fl_fade_flags | bit } else { c.fl_fade_flags & !bit };
    if !on {
        if side == 0 {
            c.fade_in = 0;
        } else {
            c.fade_out = 0;
        }
    }
}

// ---- joins --------------------------------------------------------------------------

// `b` continues `a`: the right piece of a cut and its left piece.
pub fn continues_clip(a: &Clip, b: &Clip) -> bool {
    a.kind == ClipKind::Audio
        && b.kind == ClipKind::Audio
        && a.track == b.track
        && a.channel == b.channel
        && a.end() == b.start
        && ((a.offset + a.length) as f64 + a.offset_fraction as f64 - b.offset as f64 - b.offset_fraction as f64).abs() <= 1.0
        && a.pitch == b.pitch
        && a.stretch == b.stretch
        && a.reversed == b.reversed
}

const JOIN_IN_MASK: u32 = 7 << 2;
const JOIN_OUT_MASK: u32 = 7 << 14;
const JOIN_IN_JOINED: u32 = 1 << 2;
const JOIN_OUT_JOINED: u32 = 1 << 14;

// The join marks as they should be; true when `flags` differ from the clips'.
pub fn join_flags_of(clips: &[Clip], flags: &mut Vec<u32>) -> bool {
    let any = clips
        .iter()
        .any(|c| c.kind == ClipKind::Audio && ((c.fl_fade_flags & JOIN_IN_MASK) == JOIN_IN_JOINED || (c.fl_fade_flags & JOIN_OUT_MASK) == JOIN_OUT_JOINED));
    if !any {
        return false;
    }
    let mut by_end: Vec<usize> = (0..clips.len()).collect();
    let mut by_start: Vec<usize> = (0..clips.len()).collect();
    by_end.sort_by(|&x, &y| {
        let (a, b) = (&clips[x], &clips[y]);
        if a.track != b.track { a.track.cmp(&b.track) } else { a.end().cmp(&b.end()) }
    });
    by_start.sort_by(|&x, &y| {
        let (a, b) = (&clips[x], &clips[y]);
        if a.track != b.track { a.track.cmp(&b.track) } else { a.start.cmp(&b.start) }
    });
    let joined_before = |b: &Clip| {
        let at = by_end.partition_point(|&x| {
            let a = &clips[x];
            if a.track != b.track { a.track < b.track } else { a.end() < b.start }
        });
        by_end[at..]
            .iter()
            .take_while(|&&x| clips[x].track == b.track && clips[x].end() == b.start)
            .any(|&x| continues_clip(&clips[x], b))
    };
    let joined_after = |a: &Clip| {
        let at = by_start.partition_point(|&x| {
            let b = &clips[x];
            if b.track != a.track { b.track < a.track } else { b.start < a.end() }
        });
        by_start[at..]
            .iter()
            .take_while(|&&x| clips[x].track == a.track && clips[x].start == a.end())
            .any(|&x| continues_clip(a, &clips[x]))
    };
    flags.clear();
    flags.resize(clips.len(), 0);
    let mut changed = false;
    for (i, c) in clips.iter().enumerate() {
        let mut f = c.fl_fade_flags;
        if c.kind == ClipKind::Audio && (f & JOIN_IN_MASK) == JOIN_IN_JOINED && !joined_before(c) {
            f &= !JOIN_IN_MASK;
        }
        if c.kind == ClipKind::Audio && (f & JOIN_OUT_MASK) == JOIN_OUT_JOINED && !joined_after(c) {
            f &= !JOIN_OUT_MASK;
        }
        flags[i] = f;
        changed = changed || f != c.fl_fade_flags;
    }
    changed
}

pub fn update_joins(clips: &mut [Clip]) {
    let mut flags = Vec::new();
    if join_flags_of(clips, &mut flags) {
        for (c, f) in clips.iter_mut().zip(flags) {
            c.fl_fade_flags = f;
        }
    }
}

// ---- automatic crossfades -----------------------------------------------------------

pub fn crossfades_of(clips: &[Clip], on: bool, fade_in: &mut Vec<i64>, fade_out: &mut Vec<i64>) {
    fade_in.clear();
    fade_in.resize(clips.len(), 0);
    fade_out.clear();
    fade_out.resize(clips.len(), 0);
    if !on {
        return;
    }
    let mut order: Vec<usize> = (0..clips.len()).filter(|&i| clips[i].kind == ClipKind::Audio && clips[i].length > 0).collect();
    order.sort_by(|&a, &b| if clips[a].track != clips[b].track { clips[a].track.cmp(&clips[b].track) } else { clips[a].start.cmp(&clips[b].start) });
    for k in 1..order.len() {
        let (a, b) = (&clips[order[k - 1]], &clips[order[k]]);
        if a.track != b.track || b.start <= a.start || b.start >= a.end() || b.end() <= a.end() {
            continue;
        }
        if (a.fade_curve & 2) != 0 && (b.fade_curve & 1) != 0 {
            continue;
        }
        let overlap = a.end() - b.start;
        fade_out[order[k - 1]] = fade_out[order[k - 1]].max(overlap);
        fade_in[order[k]] = fade_in[order[k]].max(overlap);
    }
}

pub fn update_crossfades(clips: &mut Vec<Clip>, on: bool) {
    update_joins(clips);
    let (mut fade_in, mut fade_out) = (Vec::new(), Vec::new());
    crossfades_of(clips, on, &mut fade_in, &mut fade_out);
    for (i, c) in clips.iter_mut().enumerate() {
        c.crossfade_in = fade_in[i];
        c.crossfade_out = fade_out[i];
    }
}

pub fn update_crossfades_list(list: &mut CowVector<Clip>, on: bool) {
    let mut flags = Vec::new();
    if join_flags_of(list.as_slice(), &mut flags) {
        for (c, f) in list.edit().iter_mut().zip(flags) {
            c.fl_fade_flags = f;
        }
    }
    let (mut fade_in, mut fade_out) = (Vec::new(), Vec::new());
    crossfades_of(list.as_slice(), on, &mut fade_in, &mut fade_out);
    for i in 0..list.size() {
        if list[i].crossfade_in != fade_in[i] || list[i].crossfade_out != fade_out[i] {
            let clips = list.edit();
            for j in i..clips.len() {
                clips[j].crossfade_in = fade_in[j];
                clips[j].crossfade_out = fade_out[j];
            }
            break;
        }
    }
}

pub fn update_crossfades_song(song: &mut Song) {
    let on = song.auto_crossfades;
    let mut playlist = std::mem::take(&mut song.playlist);
    update_crossfades_list(&mut playlist, on);
    song.playlist = playlist;
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement {
            let mut clips = std::mem::take(&mut song.arrangements[i].clips);
            update_crossfades_list(&mut clips, on);
            song.arrangements[i].clips = clips;
        }
    }
    if let Some(grid) = &mut song.clip_grid {
        update_crossfades(&mut grid.clips, on);
    }
    for t in &mut song.playlist_tracks {
        for v in &mut t.versions {
            update_crossfades(&mut v.clips, on);
        }
    }
}

// ---- tempo and curves ---------------------------------------------------------------

pub fn follow_tempo(song: &mut Song, new_bpm: f64) {
    let old_bpm = song.bpm;
    song.bpm = new_bpm;
    if !(old_bpm > 0.0) || !(new_bpm > 0.0) || old_bpm == new_bpm {
        return;
    }
    let factor = new_bpm / old_bpm;
    let scaled = |ticks: i64| (ticks as f64 * factor).round() as i64;
    let stretch_channels: Vec<bool> = song.channels.iter().map(|c| c.sampler.stretch_beats > 0.0).collect();
    let channel_count = song.channels.size();
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind != ClipKind::Audio
                || c.channel < 0
                || c.channel as usize >= channel_count
                || stretch_channels[c.channel as usize]
            {
                continue;
            }
            c.length = scaled(c.length).max(1);
            let offset = (c.offset as f64 + c.offset_fraction as f64) * factor;
            c.offset = (offset.round() as i64).max(0);
            c.offset_fraction = if c.offset > 0 { (offset - c.offset as f64) as f32 } else { 0.0 };
            c.fade_in = scaled(c.fade_in).clamp(0, c.length);
            c.fade_out = scaled(c.fade_out).clamp(0, c.length - c.fade_in);
        }
    });
}

// FL's crossfade curve: an S whose fade-in and fade-out add up to 1.
pub fn crossfade_curve(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    0.5 - 0.5 * (std::f32::consts::PI * x).cos()
}

// FL's fade tension on a fade's curve y (0..1).
pub fn fade_tension_curve(y: f32, tension: f32) -> f32 {
    let t = ((tension as f64 * 100.0).round() * 0.01) as f32;
    if t == 0.0 {
        return y;
    }
    let a = t.abs();
    let range = (a as f64 + 1.0).ln();
    if t > 0.0 {
        (1.0 - ((1.0 - y as f64) * range).exp_m1() / a as f64) as f32
    } else {
        ((y as f64 * range).exp_m1() / a as f64) as f32
    }
}

pub const FADE_TENSION_SLOPE: f64 = 17.10105;
pub const FADE_TENSION_PER_PIXEL: f64 = 1.0 / 174.0;

pub fn fade_tension_from_handle(v: f64) -> f32 {
    let v = v.clamp(-1.0, 1.0);
    let a = 0.1 * ((FADE_TENSION_SLOPE * v.abs()).exp() - 1.0);
    if v < 0.0 { -a as f32 } else { a as f32 }
}

pub fn fade_tension_handle(raw: f32) -> f64 {
    if !raw.is_finite() || raw == 0.0 {
        return 0.0;
    }
    let v = 1.0f64.min((10.0 * raw.abs() as f64 + 1.0).ln() / FADE_TENSION_SLOPE);
    if raw < 0.0 { -v } else { v }
}

pub fn fade_level(x: f32, rising: bool, linear: bool, tension: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let y0 = if rising { x } else { 1.0 - x };
    let y = if linear { y0 } else { crossfade_curve(y0) };
    if tension != 0.0 { fade_tension_curve(y, tension) } else { y }
}

pub fn equal_power_curve(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (std::f32::consts::FRAC_PI_2 * x).sin()
}

pub fn fade_preview_gain(c: &Clip, tick: f64) -> f32 {
    let fade_in = c.effective_fade_in() as f64;
    let fade_out = c.effective_fade_out() as f64;
    let length = c.length as f64;
    let mut gain = 1.0f32;
    if fade_in > 0.0 && tick < fade_in {
        let t = (tick / fade_in).max(0.0) as f32;
        gain *= if (c.fade_curve & 1) != 0 {
            equal_power_curve(t)
        } else if c.crossfade_in > 0 {
            crossfade_curve(t)
        } else {
            fade_level(t, true, (c.linear_fades & 1) != 0, c.fade_in_tension)
        };
    }
    if fade_out > 0.0 && tick > length - fade_out {
        let t = ((tick - (length - fade_out)) / fade_out).min(1.0) as f32;
        gain *= if (c.fade_curve & 2) != 0 {
            equal_power_curve(1.0 - t)
        } else if c.crossfade_out > 0 {
            crossfade_curve(1.0 - t)
        } else {
            fade_level(t, false, (c.linear_fades & 2) != 0, c.fade_out_tension)
        };
    }
    gain.clamp(0.0, 1.0)
}

pub const CLIP_GAIN_MIN_DB: f64 = -96.1;
pub const CLIP_GAIN_MAX_DB: f64 = 36.0;
pub const CLIP_GAIN_DB_PER_PIXEL: f64 = 0.05;

pub fn clip_gain_to_db(gain: f32) -> f64 {
    if gain <= 0.0 {
        CLIP_GAIN_MIN_DB
    } else {
        (20.0 * (gain as f64).log10()).clamp(CLIP_GAIN_MIN_DB, CLIP_GAIN_MAX_DB)
    }
}

pub fn clip_gain_from_db(db: f64) -> f32 {
    10.0f64.powf(db.clamp(CLIP_GAIN_MIN_DB, CLIP_GAIN_MAX_DB) / 20.0) as f32
}

// ---- clips of the Playlist ----------------------------------------------------------

pub fn stacked_clips(song: &Song) -> Vec<i32> {
    let mut out = Vec::new();
    let list = &song.playlist;
    for a in 0..list.size() {
        for b in 0..list.size() {
            let c = &list[a];
            let o = &list[b];
            if a == b || o.track != c.track || o.start > c.start || o.end() < c.end() {
                continue;
            }
            if !(o.start == c.start && o.end() == c.end()) || b < a {
                out.push(a as i32);
                break;
            }
        }
    }
    out
}

pub fn muted_clips(song: &Song) -> Vec<i32> {
    (0..song.playlist.size() as i32).filter(|&i| song.playlist[i as usize].muted).collect()
}

pub fn set_clips_muted(song: &mut Song, selection: &[i32], mute: bool, from: i64, to: i64) -> i32 {
    let mut changed = 0;
    let mut apply = |song: &mut Song, i: i32| {
        if i < 0 || i as usize >= song.playlist.size() {
            return;
        }
        let c = &mut song.playlist.edit()[i as usize];
        if c.start < from || c.start > to {
            return;
        }
        if c.muted != mute {
            c.muted = mute;
            changed += 1;
        }
    };
    if selection.is_empty() {
        for i in 0..song.playlist.size() as i32 {
            apply(song, i);
        }
    } else {
        for &i in selection {
            apply(song, i);
        }
    }
    changed
}

pub fn all_clips_muted(song: &Song, selection: &[i32], from: i64, to: i64) -> bool {
    let mut seen = 0;
    let mut muted = |i: i32| -> bool {
        if i < 0 || i as usize >= song.playlist.size() {
            return true;
        }
        let c = &song.playlist[i as usize];
        if c.start < from || c.start > to {
            return true;
        }
        seen += 1;
        c.muted
    };
    let mut all = true;
    if selection.is_empty() {
        for i in 0..song.playlist.size() as i32 {
            all = muted(i) && all;
        }
    } else {
        for &i in selection {
            all = muted(i) && all;
        }
    }
    all && seen > 0
}

// ---- FL's Create crossfade ----------------------------------------------------------

pub fn fl_crossfade_pair(a: &Clip, b: &Clip) -> bool {
    !manual_fade(a, 1) && !manual_fade(b, 0) && a.fade_out == b.fade_in && a.end() - a.fade_out == b.start
}

pub fn crossfade_neighbour(clips: &[Clip], index: i32, side: i32) -> i32 {
    if index < 0 || index as usize >= clips.len() {
        return -1;
    }
    let c = &clips[index as usize];
    let before = |x: i32, y: i32| {
        let (a, b) = (&clips[x as usize], &clips[y as usize]);
        if a.start != b.start { a.start < b.start } else { x < y }
    };
    let end = |k: &Clip| k.start + k.length.max(1);
    if side == 0 {
        let mut best = -1;
        for i in 0..clips.len() as i32 {
            let o = &clips[i as usize];
            if i == index || o.track != c.track || !before(i, index) || (best >= 0 && before(i, best)) {
                continue;
            }
            if c.start < end(o) || fl_crossfade_pair(o, c) {
                best = i;
            }
        }
        return best;
    }
    let mut later: Vec<i32> = (0..clips.len() as i32)
        .filter(|&i| i != index && clips[i as usize].track == c.track && before(index, i))
        .collect();
    later.sort_by(|&a, &b| if before(a, b) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
    for i in later {
        let o = &clips[i as usize];
        if end(c) < o.start {
            break;
        }
        if o.start < end(c) || fl_crossfade_pair(c, o) {
            return i;
        }
    }
    -1
}

pub fn create_crossfade(a: &mut Clip, b: &mut Clip) -> bool {
    let overlap = a.start + a.length.max(1) - b.start;
    if overlap <= 0 || overlap > a.length.min(b.length) {
        return false;
    }
    a.fl_fade_flags &= !2;
    b.fl_fade_flags &= !1;
    if a.kind == ClipKind::Pattern || b.kind == ClipKind::Pattern {
        return false;
    }
    a.fade_out = overlap;
    a.fade_in = a.length.min(a.fade_in);
    a.fade_out = 0.max(a.fade_out.min(a.length - a.fade_in));
    b.fade_in = overlap;
    b.fade_out = b.length.min(b.fade_out);
    b.fade_in = 0.max(b.fade_in.min(b.length - b.fade_out));
    true
}

pub fn create_crossfades(clips: &mut [Clip], clicked: i32, side: i32, selection: &[i32]) -> i32 {
    if clicked < 0 || clicked as usize >= clips.len() {
        return 0;
    }
    let selected = selection.contains(&clicked);
    let mut changed = 0;
    if !selected {
        let other = crossfade_neighbour(clips, clicked, side);
        if other >= 0 {
            let (a, b) = if side == 0 { (other, clicked) } else { (clicked, other) };
            let (left, right) = clips.split_at_mut(b as usize);
            if create_crossfade(&mut left[a as usize], &mut right[0]) {
                changed += 1;
            }
        }
        return changed;
    }
    for &i in selection {
        if i < 0 || i as usize >= clips.len() {
            continue;
        }
        let next = crossfade_neighbour(clips, i, 1);
        let (a, b) = if next >= 0 { (i, next) } else { (crossfade_neighbour(clips, i, 0), i) };
        if a >= 0 && b >= 0 {
            let (left, right) = clips.split_at_mut(b as usize);
            if create_crossfade(&mut left[a as usize], &mut right[0]) {
                changed += 1;
            }
        }
    }
    changed
}

pub fn can_create_crossfade(clips: &[Clip], targets: &[i32], side: i32, selection: &[i32]) -> bool {
    let is_selected = |i: i32| selection.contains(&i);
    for &i in targets {
        let mut other = crossfade_neighbour(clips, i, if side < 0 { 0 } else { side });
        if side < 0 && other < 0 {
            other = crossfade_neighbour(clips, i, 1);
        }
        if other >= 0 && is_selected(other) == is_selected(i) {
            return true;
        }
    }
    false
}

pub fn show_crossfade_selected(clips: &[Clip], clicked: i32, selection: &[i32]) -> bool {
    if !selection.contains(&clicked) {
        return false;
    }
    let targets: Vec<i32> = selection.iter().copied().filter(|&i| i >= 0 && (i as usize) < clips.len()).collect();
    can_create_crossfade(clips, &targets, -1, selection)
}

// ---- audio file timing --------------------------------------------------------------

pub fn frames_per_tick(sampler: &super::channel::SamplerSettings, file_frames: f64, file_rate: f64, bpm: f64) -> f64 {
    if sampler.stretch_beats > 0.0 && file_frames > 0.0 {
        return file_frames / (sampler.stretch_beats as f64 * super::meter::PPQ as f64);
    }
    60.0 / (bpm.max(1.0) * super::meter::PPQ as f64) * file_rate
}

pub fn file_ticks(sampler: &super::channel::SamplerSettings, file_frames: f64, file_rate: f64, bpm: f64) -> i64 {
    let per_tick = frames_per_tick(sampler, file_frames, file_rate, bpm);
    if per_tick > 0.0 { (file_frames / per_tick).round() as i64 } else { 0 }
}

// How much faster an audio clip's channel reads its file because of its pitch: 2^(semitones/12), or 1 with "keep pitch".
pub fn clip_speed(channel: &super::channel::ChannelDef) -> f64 {
    if channel.sampler.keep_pitch {
        return 1.0;
    }
    let semitones = channel.sampler.pitch.clamp(-24.0, 24.0) as f64 + channel.misc.fine_tune as f64 / 100.0;
    (semitones / 12.0).exp2()
}

pub fn frames_per_tick_channel(channel: &super::channel::ChannelDef, file_frames: f64, file_rate: f64, bpm: f64) -> f64 {
    frames_per_tick(&channel.sampler, file_frames, file_rate, bpm) * clip_speed(channel)
}

pub fn file_ticks_channel(channel: &super::channel::ChannelDef, file_frames: f64, file_rate: f64, bpm: f64) -> i64 {
    let per_tick = frames_per_tick_channel(channel, file_frames, file_rate, bpm);
    if per_tick > 0.0 { (file_frames / per_tick).round() as i64 } else { 0 }
}

// An audio clip's speed with FL 2026's own clip pitch and clip stretch.
pub fn clip_speed_clip(channel: &super::channel::ChannelDef, clip: &Clip) -> f64 {
    clip_speed(channel) / clip.stretch.clamp(0.01, 100.0)
}

pub fn frames_per_tick_clip(channel: &super::channel::ChannelDef, clip: &Clip, file_frames: f64, file_rate: f64, bpm: f64) -> f64 {
    frames_per_tick(&channel.sampler, file_frames, file_rate, bpm) * clip_speed_clip(channel, clip)
}

pub fn file_ticks_clip(channel: &super::channel::ChannelDef, clip: &Clip, file_frames: f64, file_rate: f64, bpm: f64) -> i64 {
    let per_tick = frames_per_tick_clip(channel, clip, file_frames, file_rate, bpm);
    if per_tick > 0.0 { (file_frames / per_tick).round() as i64 } else { 0 }
}

// The clip reads its file backwards: the channel's Reverse, flipped again by the clip's own reverse.
pub fn plays_backwards(channel: &super::channel::ChannelDef, clip: &Clip) -> bool {
    channel.sampler.reverse != clip.reversed
}

// ---- pitch / reverse of audio clips -------------------------------------------------

// Keys 7 / 8: every selected audio clip's pitch moves one semitone, clamped to -12..+12.
pub fn pitch_audio_clips(song: &mut Song, mut clips: Vec<i32>, semitones: i32, incremental: bool) -> bool {
    if incremental {
        clips.sort();
        clips.dedup();
    }
    let mut any = false;
    let mut step = semitones;
    for i in clips {
        if i >= 0 && (i as usize) < song.playlist.size() && song.playlist[i as usize].kind == ClipKind::Audio {
            let c = &mut song.playlist.edit()[i as usize];
            c.pitch = (c.pitch + step as f32).clamp(-12.0, 12.0);
            if incremental {
                step += if semitones < 0 { -1 } else { 1 };
            }
            any = true;
        }
    }
    any
}

// Key 9: toggles each selected audio clip's reverse; the part of the file it shows mirrors.
pub fn reverse_audio_clips<F: FnMut(i32) -> i64>(song: &mut Song, clips: &[i32], mut whole_file_ticks: F) -> bool {
    let mut any = false;
    for &i in clips {
        if i >= 0 && (i as usize) < song.playlist.size() && song.playlist[i as usize].kind == ClipKind::Audio {
            let file = whole_file_ticks(i);
            let c = &mut song.playlist.edit()[i as usize];
            c.reversed = !c.reversed;
            if file > 0 {
                let played = c.length.min((file - c.offset).max(0));
                c.offset = (file - (c.offset + played)).max(0);
                c.offset_fraction = 0.0;
            }
            any = true;
        }
    }
    any
}

// Scales every clip of audio channel `channel` after its file's length in ticks changed from `before` to `after`.
pub fn rescale_clips_of(song: &mut Song, channel: i32, before: i64, after: i64) {
    if before <= 0 || after <= 0 || before == after {
        return;
    }
    let k = after as f64 / before as f64;
    for c in song.playlist.edit() {
        if c.kind == ClipKind::Audio && c.channel == channel {
            let exact = (c.offset as f64 + c.offset_fraction as f64) * k;
            c.offset = exact.round() as i64;
            c.offset_fraction = (exact - c.offset as f64) as f32;
            c.length = ((c.length as f64 * k).round() as i64).max(1);
            c.fade_in = (c.fade_in as f64 * k).round() as i64;
            c.fade_out = (c.fade_out as f64 * k).round() as i64;
        }
    }
}

// The "Pitch..." command on a sample channel or an audio clip's channel.
pub fn set_channel_pitch(
    song: &mut Song,
    channel: i32,
    semitones: f64,
    cents: f64,
    keep_length: bool,
    file_frames: f64,
    file_rate: f64,
) {
    if channel < 0 || channel as usize >= song.channels.size() {
        return;
    }
    let audio = song.channels[channel as usize].instrument == super::channel::InstrumentKind::AudioClip;
    let before = if audio && file_frames > 0.0 {
        file_ticks_channel(&song.channels[channel as usize], file_frames, file_rate, song.bpm)
    } else {
        0
    };
    {
        let ch = &mut song.channels.edit()[channel as usize];
        ch.sampler.pitch = (semitones + cents / 100.0).clamp(-24.0, 24.0) as f32;
        ch.sampler.keep_pitch = keep_length;
    }
    if audio && file_frames > 0.0 {
        let after = file_ticks_channel(&song.channels[channel as usize], file_frames, file_rate, song.bpm);
        rescale_clips_of(song, channel, before, after);
    }
}

// ---- make unique / merge ------------------------------------------------------------

// Audio "Make unique": the clips get their own copy of the audio channel. Returns the new channel, or -1.
pub fn make_audio_unique(song: &mut Song, clips: &[i32]) -> i32 {
    let mut source = -1;
    for &i in clips {
        if i >= 0 && (i as usize) < song.playlist.size() && song.playlist[i as usize].kind == ClipKind::Audio {
            source = song.playlist[i as usize].channel;
            break;
        }
    }
    if source < 0 || source as usize >= song.channels.size() {
        return -1;
    }
    let mut copy = song.channels[source as usize].clone();
    copy.name = super::playlistops::unique_channel_name(song, &copy.name);
    song.channels.push(copy);
    let channel = song.channels.size() as i32 - 1;
    for &i in clips {
        if i >= 0
            && (i as usize) < song.playlist.size()
            && song.playlist[i as usize].kind == ClipKind::Audio
            && song.playlist[i as usize].channel == source
        {
            song.playlist.edit()[i as usize].channel = channel;
        }
    }
    channel
}

// Merge: clips of the same source on the same track that continue each other become one clip.
pub fn can_merge(song: &Song, clips: &[i32]) -> bool {
    if clips.len() < 2 {
        return false;
    }
    let mut list = Vec::new();
    for &i in clips {
        if i < 0 || i as usize >= song.playlist.size() {
            return false;
        }
        list.push(song.playlist[i as usize].clone());
    }
    list.sort_by_key(|c| c.start);
    let f = &list[0];
    if f.kind == ClipKind::Automation {
        return false;
    }
    for i in 1..list.len() {
        let (a, b) = (&list[i - 1], &list[i]);
        if b.kind != f.kind
            || b.track != f.track
            || b.muted != f.muted
            || (b.gain - f.gain).abs() > 1.0e-6
            || (f.kind == ClipKind::Pattern && b.pattern != f.pattern)
            || (f.kind == ClipKind::Audio && b.channel != f.channel)
        {
            return false;
        }
        if b.start != a.end() || b.offset != a.offset + a.length {
            return false;
        }
    }
    true
}

pub fn merge_clips(song: &mut Song, mut clips: Vec<i32>) -> bool {
    if !can_merge(song, &clips) {
        return false;
    }
    clips.sort_by_key(|&i| song.playlist[i as usize].start);
    let mut merged = song.playlist[clips[0] as usize].clone();
    let last = song.playlist[*clips.last().unwrap() as usize].clone();
    merged.length = last.end() - merged.start;
    merged.fade_out = last.fade_out;

    let mut doomed = clips.clone();
    doomed.sort_by(|a, b| b.cmp(a));
    for i in doomed {
        song.playlist.erase(i as usize);
    }
    song.playlist.push(merged);
    true
}

// FL's track menu "Merge clips": every run of clips that continue each other on `track` becomes one clip.
pub fn merge_track_clips(song: &mut Song, track: i32) -> i32 {
    let mut removed = 0;
    let mut again = true;
    while again {
        again = false;
        let mut on_track: Vec<i32> = (0..song.playlist.size() as i32)
            .filter(|&i| song.playlist[i as usize].track == track)
            .collect();
        on_track.sort_by_key(|&i| song.playlist[i as usize].start);
        let mut i = 0;
        while i + 1 < on_track.len() && !again {
            let mut run = vec![on_track[i]];
            let mut j = i + 1;
            while j < on_track.len() && can_merge(song, &[run[run.len() - 1], on_track[j]]) {
                run.push(on_track[j]);
                j += 1;
            }
            if run.len() > 1 && merge_clips(song, run.clone()) {
                removed += run.len() as i32 - 1;
                again = true;
            }
            i += 1;
        }
    }
    removed
}

// FL's clip menu "Select source pattern / channel": the clips (of that kind) play another source.
pub fn set_clip_source(song: &mut Song, clips: &[i32], kind: ClipKind, source: i32) {
    for &i in clips {
        if i < 0 || i as usize >= song.playlist.size() || song.playlist[i as usize].kind != kind {
            continue;
        }
        let patterns = song.patterns.len() as i32;
        let channels = song.channels.size() as i32;
        let automations = song.automations.size() as i32;
        let c = &mut song.playlist.edit()[i as usize];
        match kind {
            ClipKind::Pattern if source >= 0 && source < patterns => c.pattern = source,
            ClipKind::Audio if source >= 0 && source < channels => c.channel = source,
            ClipKind::Automation if source >= 0 && source < automations => c.automation = source,
            _ => {}
        }
    }
}

// Reverse an audio clip: the channel plays its file backwards (all clips of that channel, as in FL).
pub fn reverse_audio(song: &mut Song, clip: i32, whole_file_ticks: i64) {
    if clip < 0 || clip as usize >= song.playlist.size() {
        return;
    }
    let channel = song.playlist[clip as usize].channel;
    if song.playlist[clip as usize].kind != ClipKind::Audio || channel < 0 || channel as usize >= song.channels.size() {
        return;
    }
    song.channels.edit()[channel as usize].sampler.reverse = !song.channels[channel as usize].sampler.reverse;
    if whole_file_ticks <= 0 {
        return;
    }
    for c in song.playlist.edit() {
        if c.kind == ClipKind::Audio && c.channel == channel {
            let played = c.length.min((whole_file_ticks - c.offset).max(0));
            c.offset = (whole_file_ticks - (c.offset + played)).max(0);
        }
    }
}

// Playlist › Edit › Shift left / right: the selected clips move by `delta` ticks, none starting before the song start.
pub fn shift_clips_in_time(playlist: &mut [Clip], selection: &[i32], delta: i64) -> i64 {
    let mut delta = delta;
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            delta = delta.max(-playlist[i as usize].start);
        }
    }
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            playlist[i as usize].start += delta;
        }
    }
    delta
}

// Playlist › Edit › "Nudge clips with mouse wheel" (Shift+wheel, round 189g; checked in FL 2026: the clips
// stay, their content moves, "playlist shift clip"): the content of the chosen clips moves `delta` ticks
// earlier (their offset grows; negative = later), held so that no offset goes below 0. Returns the shift applied.
pub fn shift_clip_content(playlist: &mut [Clip], clips: &[i32], delta_in: i64) -> i64 {
    let mut delta = delta_in;
    for &i in clips {
        if i >= 0 && (i as usize) < playlist.len() {
            delta = delta.max(-playlist[i as usize].offset);
        }
    }
    for &i in clips {
        if i >= 0 && (i as usize) < playlist.len() {
            playlist[i as usize].offset += delta;
        }
    }
    delta
}

// Playlist › Edit › Shift up / down (Shift+Up / Shift+Down, round 189e): the selected clips move `tracks`
// tracks (negative = up), held inside tracks 0..499. Returns the move applied.
pub fn shift_clips_track(playlist: &mut [Clip], selection: &[i32], tracks_in: i32) -> i32 {
    let mut tracks = tracks_in;
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            let track = playlist[i as usize].track;
            tracks = tracks.clamp(-track, 499 - track);
        }
    }
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            playlist[i as usize].track += tracks;
        }
    }
    tracks
}

// FL's fine step: one pixel's worth of ticks at the current zoom, never less than one tick.
pub fn pixel_step_ticks(pixels_per_tick: f64) -> i64 {
    if pixels_per_tick > 0.0 { (1.0 / pixels_per_tick).round().max(1.0) as i64 } else { 1 }
}

// Playlist › Select › "Invert selection".
pub fn inverted_selection(clip_count: i32, selection: &[i32]) -> Vec<i32> {
    let mut chosen = vec![false; clip_count.max(0) as usize];
    for &i in selection {
        if i >= 0 && i < clip_count {
            chosen[i as usize] = true;
        }
    }
    (0..clip_count).filter(|&i| !chosen[i as usize]).collect()
}

// Make unique as sample: the clip now plays `channel`, a file holding what it played, from its start.
pub fn reset_rendered_clip(c: &mut Clip, channel: i32) {
    c.channel = channel;
    c.offset = 0;
    c.offset_fraction = 0.0;
    c.pitch = 0.0;
    c.stretch = 1.0;
    c.reversed = false;
}

// ---- normalize ---------------------------------------------------------------------

pub const NORMALIZE_GAIN_MIN: f32 = 1.5667499610572122e-05;
pub const NORMALIZE_GAIN_MAX: f32 = 63.095699310302734;

pub fn normalize_gain(peak: f32, current: f32) -> f32 {
    if peak == 0.0 { current } else { (1.0 / peak).clamp(NORMALIZE_GAIN_MIN, NORMALIZE_GAIN_MAX) }
}

// "Normalize selection as a group": every selected audio clip gets 1 / the largest peak; all silent = no change.
pub fn group_normalize_gain(peaks: &[f32]) -> f32 {
    let top = peaks.iter().copied().fold(0.0f32, f32::max);
    if top == 0.0 { 0.0 } else { 1.0 / top }
}

// ---- automate ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomateWhat {
    Panning,
    Volume,
}

pub fn automate_target(song: &Song, clip: i32, what: AutomateWhat) -> super::automation::AutomationTarget {
    let mut t = super::automation::AutomationTarget::default();
    if clip < 0 || clip as usize >= song.playlist.size() {
        return t;
    }
    let c = &song.playlist[clip as usize];
    if c.kind != ClipKind::Audio || c.channel < 0 || c.channel as usize >= song.channels.size() {
        return t;
    }
    t.kind = super::automation::AutomationTargetKind::ChannelAdjust;
    t.index = c.channel;
    t.param = if what == AutomateWhat::Panning {
        super::automation::leveladjust::PAN
    } else {
        super::automation::leveladjust::VOLUME
    };
    t
}

pub fn automate_name(song: &Song, target: &super::automation::AutomationTarget, base: &str) -> String {
    let same = song
        .automations
        .iter()
        .filter(|a| a.target == *target && !a.is_live())
        .count();
    if same == 0 { base.to_string() } else { format!("{base} #{}", same + 1) }
}

// Adds an automation clip of the audio clip's channel pan / volume, where the clip is. Returns the new automation index.
pub fn automate_audio_clip(song: &mut Song, clip: i32, what: AutomateWhat, name: &str) -> i32 {
    let target = automate_target(song, clip, what);
    if target.kind == super::automation::AutomationTargetKind::None {
        return -1;
    }
    let audio = song.playlist[clip as usize].clone();
    let mut value = song.target_value(&target).clamp(0.0, 1.0);
    if what == AutomateWhat::Volume {
        value = value.min(0.5);
    }
    let length = audio.length.max(1);

    let mut a = super::automation::Automation::default();
    a.name = name.to_string();
    a.target = target;
    a.points = CowVector::from_vec(vec![
        super::automation::AutomationPoint { tick: 0, value, tension: 0.0, ..Default::default() },
        super::automation::AutomationPoint { tick: length, value, tension: 0.0, ..Default::default() },
    ]);
    song.automations.push(a);

    let mut made = Clip::default();
    made.kind = ClipKind::Automation;
    made.automation = song.automations.size() as i32 - 1;
    made.track = audio.track;
    made.start = audio.start;
    made.length = length;
    song.playlist.push(made);
    song.automations.size() as i32 - 1
}

// ---- crossfade with ----------------------------------------------------------------

// The audio clips of OTHER channels that overlap `clip` in time (on any track), in Playlist order.
pub fn crossfade_candidates(song: &Song, clip: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if clip < 0 || clip as usize >= song.playlist.size() {
        return out;
    }
    let a = &song.playlist[clip as usize];
    if a.kind != ClipKind::Audio {
        return out;
    }
    for i in 0..song.playlist.size() {
        let b = &song.playlist[i];
        if i as i32 != clip && b.kind == ClipKind::Audio && b.grid_slot < 0 && b.channel != a.channel && b.start < a.end() && a.start < b.end() {
            out.push(i as i32);
        }
    }
    out
}

pub const CROSSFADE_OUT_FORMULA: &str = "0.5*Tension(Input,10)";
pub const CROSSFADE_IN_FORMULA: &str = "0.5-0.5*Tension(Input,-10)";

// The clip FL makes: "<A> to <B> crossfade" on A's track over the time both play, a ramp from 1 down to 0.
pub fn crossfade_with(song: &mut Song, clip: i32, other: i32) -> i32 {
    let candidates = crossfade_candidates(song, clip);
    if !candidates.contains(&other) {
        return -1;
    }
    let a = song.playlist[clip as usize].clone();
    let b = song.playlist[other as usize].clone();
    if a.channel < 0 || a.channel as usize >= song.channels.size() || b.channel < 0 || b.channel as usize >= song.channels.size() {
        return -1;
    }
    let from = a.start.max(b.start);
    let to = a.end().min(b.end());
    let mut automation = super::automation::Automation::default();
    automation.name = format!(
        "{} to {} crossfade",
        song.channels[a.channel as usize].name, song.channels[b.channel as usize].name
    );
    let out_target = super::automation::AutomationTarget {
        kind: super::automation::AutomationTargetKind::ChannelAdjust,
        index: a.channel,
        slot: 0,
        param: super::automation::leveladjust::VOLUME,
    };
    let in_target = super::automation::AutomationTarget {
        kind: super::automation::AutomationTargetKind::ChannelAdjust,
        index: b.channel,
        slot: 0,
        param: super::automation::leveladjust::VOLUME,
    };
    automation.links = vec![
        super::automation::AutomationLink { target: out_target, formula: CROSSFADE_OUT_FORMULA.to_string(), scale: Vec::new() },
        super::automation::AutomationLink { target: in_target, formula: CROSSFADE_IN_FORMULA.to_string(), scale: Vec::new() },
    ];
    automation.target = automation.links[0].target;
    automation.points = CowVector::from_vec(vec![
        super::automation::AutomationPoint { tick: 0, value: 1.0, tension: 0.0, ..Default::default() },
        super::automation::AutomationPoint { tick: to - from, value: 0.0, tension: 0.0, ..Default::default() },
    ]);
    song.automations.push(automation);

    let mut made = Clip::default();
    made.kind = ClipKind::Automation;
    made.automation = song.automations.size() as i32 - 1;
    made.track = a.track;
    made.start = from;
    made.length = (to - from).max(1);
    song.playlist.push(made);
    song.automations.size() as i32 - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Audio, start, length, offset: start, ..Default::default() }
    }

    #[test]
    fn declick_bits_and_manual_fades() {
        let mut c = Clip::default();
        assert_eq!(declick_choice(&c, 0), DECLICK_AUTOMATIC);
        set_declick_choice(&mut c, 0, DECLICK_DISABLED);
        set_declick_choice(&mut c, 1, DECLICK_JOINED);
        assert_eq!(declick_choice(&c, 0), DECLICK_DISABLED);
        assert_eq!(declick_choice(&c, 1), DECLICK_JOINED);
        assert!(!manual_fade(&c, 0));
        set_manual_fade(&mut c, 0, true);
        assert!(manual_fade(&c, 0));
        c.fade_in = 10;
        set_manual_fade(&mut c, 0, false);
        assert_eq!(c.fade_in, 0);
    }

    #[test]
    fn joins_hold_only_while_the_clips_continue() {
        let mut a = audio(0, 100);
        let mut b = audio(100, 100);
        b.offset = 100;
        a.fl_fade_flags = 1 << 14;
        b.fl_fade_flags = 1 << 2;
        let mut flags = Vec::new();
        assert!(!join_flags_of(&[a.clone(), b.clone()], &mut flags));
        let mut clips = vec![a.clone(), b.clone()];
        update_joins(&mut clips);
        assert_eq!(clips[0].fl_fade_flags & (7 << 14), 1 << 14);
        assert_eq!(clips[1].fl_fade_flags & (7 << 2), 1 << 2);
        // moved apart: the marks go
        let mut moved = b.clone();
        moved.start = 200;
        moved.offset = 200;
        let mut clips = vec![a, moved];
        update_joins(&mut clips);
        assert_eq!(clips[0].fl_fade_flags & (7 << 14), 0);
        assert_eq!(clips[1].fl_fade_flags & (7 << 2), 0);
    }

    #[test]
    fn automatic_crossfades_over_the_overlap() {
        let clips = vec![audio(0, 100), audio(80, 100), audio(300, 50)];
        let (mut fade_in, mut fade_out) = (Vec::new(), Vec::new());
        crossfades_of(&clips, true, &mut fade_in, &mut fade_out);
        assert_eq!(fade_out[0], 20);
        assert_eq!(fade_in[1], 20);
        assert_eq!(fade_in[2], 0);
        crossfades_of(&clips, false, &mut fade_in, &mut fade_out);
        assert!(fade_in.iter().all(|&x| x == 0));
        // a comp crossfade keeps its own curve
        let mut comp = clips.clone();
        comp[0].fade_curve = 2;
        comp[1].fade_curve = 1;
        crossfades_of(&comp, true, &mut fade_in, &mut fade_out);
        assert_eq!(fade_out[0], 0);
    }

    fn shifted_clip(track: i32, start: i64, length: i64) -> Clip {
        Clip { track, start, length, ..Default::default() }
    }

    #[test]
    fn playlist189e_shift_clips_track_held_in_range() {
        // From tests/Playlist189eTests.inc + tests/PlaylistKeys190agTests.inc.
        let mut clips = vec![shifted_clip(0, 96, 100), shifted_clip(3, 400, 100), shifted_clip(5, 0, 100)];
        assert_eq!(shift_clips_track(&mut clips, &[0, 1], 1), 1);
        assert_eq!((clips[0].track, clips[1].track, clips[2].track), (1, 4, 5));
        assert_eq!(shift_clips_track(&mut clips, &[0, 1], -3), -1);
        assert_eq!((clips[0].track, clips[1].track), (0, 3)); // (not above track 0)
        clips[2].track = 499;
        assert_eq!(shift_clips_track(&mut clips, &[2], 1), 0);
        assert_eq!(clips[2].track, 499);
        // the selection stops together at the first and last track (190ag)
        let mut clips = vec![shifted_clip(0, 0, 96), shifted_clip(2, 0, 96), shifted_clip(498, 0, 96)];
        assert_eq!(shift_clips_track(&mut clips, &[0, 1], -1), 0);
        assert_eq!((clips[0].track, clips[1].track), (0, 2));
        assert_eq!(shift_clips_track(&mut clips, &[1], -1), -1);
        assert_eq!(clips[1].track, 1);
        assert_eq!(shift_clips_track(&mut clips, &[1, 2], 1), 1);
        assert_eq!((clips[1].track, clips[2].track), (2, 499));
        assert_eq!(shift_clips_track(&mut clips, &[1, 2], 1), 0);
        assert_eq!((clips[1].track, clips[2].track), (2, 499));
        assert!(clips.iter().all(|c| c.start == 0)); // a track shift never touches the time position
    }

    #[test]
    fn playlist189g_wheel_nudge_shifts_the_content_not_the_clip() {
        // From tests/Playlist189gTests.inc.
        let mut clips = vec![shifted_clip(0, 384, 384), shifted_clip(0, 768, 384), shifted_clip(0, 0, 96)];
        clips[0].offset = 10;
        clips[1].offset = 50;
        // up: the content moves earlier, the clips stay
        assert_eq!(shift_clip_content(&mut clips, &[0, 1], 35), 35);
        assert_eq!((clips[0].offset, clips[1].offset, clips[0].start, clips[1].start, clips[2].offset), (45, 85, 384, 768, 0));
        // down: held at the first offset reaching 0
        assert_eq!(shift_clip_content(&mut clips, &[0, 1], -100), -45);
        assert_eq!((clips[0].offset, clips[1].offset), (0, 40));
    }

    #[test]
    fn curves_and_tensions() {
        assert_eq!(crossfade_curve(0.0), 0.0);
        assert!((crossfade_curve(0.5) - 0.5).abs() < 1e-6);
        assert!((crossfade_curve(1.0) - 1.0).abs() < 1e-6);
        assert_eq!(fade_tension_curve(0.5, 0.0), 0.5);
        assert!(fade_tension_curve(0.5, 0.5) > 0.5);
        assert!(fade_tension_curve(0.5, -0.5) < 0.5);
        for v in [-1.0, -0.5, 0.0, 0.25, 0.5, 1.0] {
            assert!((fade_tension_handle(fade_tension_from_handle(v)) - v).abs() < 1e-6, "{v}");
        }
        assert_eq!(fade_level(0.5, true, false, 0.0), 0.5);
        assert_eq!(equal_power_curve(0.0), 0.0);
        assert!((equal_power_curve(0.5) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn fade_preview_and_gain() {
        let mut c = audio(0, 100);
        c.fade_in = 20;
        c.fade_out = 20;
        assert_eq!(fade_preview_gain(&c, 50.0), 1.0);
        assert!(fade_preview_gain(&c, 0.0) < 0.1);
        assert!(fade_preview_gain(&c, 10.0) > fade_preview_gain(&c, 5.0));
        assert!(fade_preview_gain(&c, 99.0) < 0.1);
        assert_eq!(clip_gain_to_db(1.0), 0.0);
        assert_eq!(clip_gain_to_db(0.0), CLIP_GAIN_MIN_DB);
        assert_eq!(clip_gain_from_db(0.0), 1.0);
        assert!((clip_gain_to_db(clip_gain_from_db(100.0)) - CLIP_GAIN_MAX_DB).abs() < 1e-5);
    }

    #[test]
    fn mute_helpers() {
        let mut s = Song::default();
        s.playlist.push(audio(0, 10));
        s.playlist.push(audio(100, 10));
        assert_eq!(set_clips_muted(&mut s, &[], true, 0, i64::MAX), 2);
        assert!(all_clips_muted(&s, &[], 0, i64::MAX));
        assert_eq!(muted_clips(&s), vec![0, 1]);
        assert_eq!(set_clips_muted(&mut s, &[0], false, 0, i64::MAX), 1);
        assert!(!all_clips_muted(&s, &[], 0, i64::MAX));
        assert_eq!(set_clips_muted(&mut s, &[1], false, 200, i64::MAX), 0); // outside the range
        assert!(all_clips_muted(&Song::default(), &[], 0, i64::MAX) == false);
    }

    #[test]
    fn stacked_clips_are_found() {
        let mut s = Song::default();
        s.playlist.push(audio(0, 100));
        s.playlist.push(audio(0, 100)); // the same span: only the later one is stacked
        s.playlist.push(audio(10, 20)); // inside the first
        assert_eq!(stacked_clips(&s), vec![1, 2]);
    }

    #[test]
    fn create_crossfade_between_neighbours() {
        let mut a = audio(0, 100);
        a.fade_out = 20;
        let mut b = audio(80, 100);
        b.fade_in = 20;
        assert!(fl_crossfade_pair(&a, &b));
        assert!(create_crossfade(&mut a, &mut b));
        assert_eq!((a.fade_out, b.fade_in), (20, 20));
        assert!(!manual_fade(&a, 1) && !manual_fade(&b, 0));

        let mut clips = vec![audio(0, 100), audio(80, 100)];
        assert_eq!(crossfade_neighbour(&clips, 0, 1), 1);
        assert_eq!(crossfade_neighbour(&clips, 1, 0), 0);
        assert_eq!(create_crossfades(&mut clips, 0, 1, &[0]), 1);
        assert_eq!(clips[0].fade_out, 20);
        assert!(can_create_crossfade(&clips, &[0], 1, &[0, 1]));
        assert!(show_crossfade_selected(&clips, 0, &[0, 1]));
        assert!(!show_crossfade_selected(&clips, 2, &[0, 1]));
        // pattern clips get no fades
        let mut p = Clip { kind: ClipKind::Pattern, start: 0, length: 100, ..Default::default() };
        let mut q = Clip { kind: ClipKind::Pattern, start: 80, length: 100, ..Default::default() };
        assert!(!create_crossfade(&mut p, &mut q));
    }

    #[test]
    fn follow_tempo_scales_audio_clips() {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.channels.push(Default::default());
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, length: 100, fade_in: 50, ..Default::default() });
        follow_tempo(&mut s, 240.0);
        assert_eq!(s.playlist[0].length, 200);
        assert_eq!(s.playlist[0].fade_in, 100);
        assert_eq!(s.bpm, 240.0);
        // a stretched channel keeps its clip
        s.channels.edit()[0].sampler.stretch_beats = 4.0;
        follow_tempo(&mut s, 120.0);
        assert_eq!(s.playlist[0].length, 200);
    }

    #[test]
    fn merge_track_clips_and_source() {
        let mut s = Song::default();
        s.patterns.resize(2, Default::default());
        let mut clip = |track: i32, start: i64, length: i64, offset: i64, pattern: i32| {
            s.playlist.push(Clip { track, start, length, offset, pattern, ..Default::default() });
        };
        clip(0, 0, 100, 0, 0);
        clip(0, 100, 100, 100, 0);
        clip(0, 200, 50, 200, 0);
        clip(0, 400, 100, 0, 0);
        clip(0, 500, 100, 100, 0);
        clip(1, 0, 100, 0, 0);
        assert_eq!(merge_track_clips(&mut s, 0), 3);
        let on_track: Vec<&Clip> = s.playlist.iter().filter(|c| c.track == 0).collect();
        assert_eq!(on_track.len(), 2);
        assert_eq!(on_track.iter().map(|c| c.length).max(), Some(250));
        assert_eq!(s.playlist.size(), 3);
        assert_eq!(merge_track_clips(&mut s, 0), 0);
        set_clip_source(&mut s, &[0, 1], ClipKind::Pattern, 1);
        assert_eq!(s.playlist[0].pattern, 1);
        assert_eq!(s.playlist[1].pattern, 1);
        set_clip_source(&mut s, &[0], ClipKind::Pattern, 7);
        assert_eq!(s.playlist[0].pattern, 1);
    }

    #[test]
    fn audio_pitch_and_reverse_keep_the_played_audio() {
        let mut s = Song::default();
        s.channels.push(Default::default());
        s.playlist.push(audio(0, 100));
        assert!(pitch_audio_clips(&mut s, vec![0], 3, false));
        assert_eq!(s.playlist[0].pitch, 3.0);
        // incremental: 1, 2, 3...
        assert!(pitch_audio_clips(&mut s, vec![0], 1, true));
        // reverse: file 1000, offset 100, length 100 -> offset 1000 - 200 = 800
        let mut c = audio(0, 100);
        c.offset = 100;
        s.playlist = crate::cowvector::CowVector::from_vec(vec![c]);
        assert!(reverse_audio_clips(&mut s, &[0], |_| 1000));
        assert_eq!(s.playlist[0].offset, 800);
        assert!(s.playlist[0].reversed);
        // a pattern clip is left alone
        s.playlist.push(Clip::default());
        assert!(!reverse_audio_clips(&mut s, &[1], |_| 1000));
    }

    // playlistview190so_incremental_pitch_moves_each_audio_clip_one_semitone_more
    #[test]
    fn incremental_pitch_moves_each_audio_clip_one_semitone_more() {
        let mut s = Song::default();
        for i in 0..5 {
            let mut c = Clip::default();
            c.kind = if i == 2 { ClipKind::Pattern } else { ClipKind::Audio };
            c.track = i;
            s.playlist.push(c);
        }
        // (selection order differs from the clip order: FL walks its clip list)
        assert!(pitch_audio_clips(&mut s, vec![4, 0, 1, 2], -1, true));
        assert_eq!(s.playlist[0].pitch, -1.0);
        assert_eq!(s.playlist[1].pitch, -2.0);
        assert_eq!(s.playlist[2].pitch, 0.0); // a pattern clip has no pitch
        assert_eq!(s.playlist[4].pitch, -3.0);
        assert_eq!(s.playlist[3].pitch, 0.0); // not selected
        assert!(pitch_audio_clips(&mut s, vec![0, 1], 1, false)); // plain: one semitone each
        assert_eq!((s.playlist[0].pitch, s.playlist[1].pitch), (0.0, -1.0));
        for _ in 0..20 {
            pitch_audio_clips(&mut s, vec![0, 1, 3, 4], 1, true);
        }
        assert_eq!(s.playlist[4].pitch, 12.0); // clamped to +12
    }

    #[test]
    fn normalize_and_group_gain() {
        assert!((normalize_gain(0.5, 1.0) - 2.0).abs() < 1e-6);
        assert_eq!(normalize_gain(0.0, 0.7), 0.7);
        assert_eq!(normalize_gain(1.0e-6, 1.0), NORMALIZE_GAIN_MAX);
        assert_eq!(normalize_gain(1.0e6, 1.0), NORMALIZE_GAIN_MIN);
        assert!((20.0 * NORMALIZE_GAIN_MAX.log10() - 36.0).abs() < 0.001);
        assert!((group_normalize_gain(&[0.25, 0.5, 0.1]) - 2.0).abs() < 1e-6);
        assert_eq!(group_normalize_gain(&[0.0, 0.0]), 0.0);
    }
}
