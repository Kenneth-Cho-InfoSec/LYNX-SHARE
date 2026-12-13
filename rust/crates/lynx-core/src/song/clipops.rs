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
}
