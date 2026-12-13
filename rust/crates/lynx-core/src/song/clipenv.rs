//! Audio clip envelopes. Port of `src/core/ClipEnvelope.h`.

use super::automation::{automation_curve_at, leveladjust, Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::clip::{Clip, ClipKind};
use super::links::ClipEnvelope;
use super::song::Song;
use super::values::level_adjust_gain;

pub const VOLUME_LANE: u8 = 1;
pub const PAN_LANE: u8 = 2;
pub const VOLUME_NEUTRAL: f32 = 1.0;
pub const PAN_NEUTRAL: f32 = 0.5;

pub fn neutral_of(lane: u8) -> f32 {
    if lane == PAN_LANE { PAN_NEUTRAL } else { VOLUME_NEUTRAL }
}

// FL's Levels-adjustment law: value 0..1 (1 = unity).
pub fn gain_of(v: f32) -> f32 {
    level_adjust_gain(v.clamp(0.0, 1.0))
}

// A pan value 0..1 (0.5 = centre) as an offset -1..1.
pub fn pan_of(v: f32) -> f32 {
    v.clamp(0.0, 1.0) * 2.0 - 1.0
}

pub fn flat(lane: &[AutomationPoint], neutral: f32) -> bool {
    lane.iter().all(|p| (p.value - neutral).abs() <= 1.0e-6)
}

pub fn active(e: &ClipEnvelope) -> bool {
    !flat(&e.volume, VOLUME_NEUTRAL) || !flat(&e.pan, PAN_NEUTRAL)
}

pub fn of<'a>(song: &'a Song, c: &Clip) -> Option<&'a ClipEnvelope> {
    if c.kind != ClipKind::Audio || c.envelope < 0 || c.envelope as usize >= song.clip_envelopes.len() {
        return None;
    }
    Some(&song.clip_envelopes[c.envelope as usize])
}

pub fn active_of<'a>(song: &'a Song, c: &Clip) -> Option<&'a ClipEnvelope> {
    of(song, c).filter(|e| active(e))
}

pub fn lane_of<'a>(e: &'a ClipEnvelope, lane: u8) -> &'a [AutomationPoint] {
    if lane == PAN_LANE { &e.pan } else { &e.volume }
}

pub fn lane_of_mut<'a>(e: &'a mut ClipEnvelope, lane: u8) -> &'a mut Vec<AutomationPoint> {
    if lane == PAN_LANE { &mut e.pan } else { &mut e.volume }
}

pub fn value_at(e: &ClipEnvelope, lane: u8, tick: f64) -> f32 {
    let points = lane_of(e, lane);
    if points.is_empty() { neutral_of(lane) } else { automation_curve_at(points, tick) }
}

pub fn gain_at(e: &ClipEnvelope, tick: f64) -> f32 {
    if e.volume.is_empty() { 1.0 } else { gain_of(automation_curve_at(&e.volume, tick)) }
}

pub fn pan_at(e: &ClipEnvelope, tick: f64) -> f32 {
    if e.pan.is_empty() { 0.0 } else { pan_of(automation_curve_at(&e.pan, tick)) }
}

// Clip time of a song tick.
pub fn clip_tick(c: &Clip, song_tick: f64) -> f64 {
    c.offset as f64 + c.offset_fraction as f64 + song_tick - c.start as f64
}

pub fn users(song: &Song, index: i32) -> i32 {
    let mut n = 0;
    let mut visit = |list: &[Clip]| {
        for c in list {
            if c.kind == ClipKind::Audio && c.envelope == index {
                n += 1;
            }
        }
    };
    visit(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            visit(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        visit(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                visit(&version.clips);
            }
        }
    }
    n
}

pub fn default_lane(c: &Clip, lane: u8) -> Vec<AutomationPoint> {
    let neutral = neutral_of(lane);
    vec![
        AutomationPoint { tick: c.offset, value: neutral, ..Default::default() },
        AutomationPoint { tick: c.offset + c.length.max(1), value: neutral, ..Default::default() },
    ]
}

// The clip's own envelope, to edit (copy on write).
pub fn own<'a>(song: &'a mut Song, c: &mut Clip) -> &'a mut ClipEnvelope {
    if c.envelope < 0 || c.envelope as usize >= song.clip_envelopes.len() {
        song.clip_envelopes.push(ClipEnvelope::default());
        c.envelope = song.clip_envelopes.len() as i32 - 1;
    } else if users(song, c.envelope) > 1 {
        let copy = song.clip_envelopes[c.envelope as usize].clone();
        song.clip_envelopes.push(copy);
        c.envelope = song.clip_envelopes.len() as i32 - 1;
    }
    &mut song.clip_envelopes[c.envelope as usize]
}

pub fn show(song: &mut Song, c: &mut Clip, lane: u8) {
    if c.kind != ClipKind::Audio {
        return;
    }
    if lane == 0 {
        if let Some(e) = of(song, c) {
            if e.shown == 0 {
                return;
            }
        } else {
            return;
        }
    }
    let needs_lane = of(song, c).map(|e| lane != 0 && lane_of(e, lane).is_empty()).unwrap_or(true);
    let default = if needs_lane { Some(default_lane(c, lane)) } else { None };
    let e = own(song, c);
    e.shown = lane;
    if let Some(default) = default {
        *lane_of_mut(e, lane) = default;
    }
}

pub fn reset(song: &mut Song, c: &mut Clip, lane: u8) {
    if of(song, c).is_none() {
        return;
    }
    let shown = song.clip_envelopes[c.envelope as usize].shown;
    let default = if shown == lane { Some(default_lane(c, lane)) } else { None };
    let e = own(song, c);
    *lane_of_mut(e, lane) = default.unwrap_or_default();
}

pub fn scale(song: &mut Song, c: &mut Clip, factor: f64) {
    if !(factor > 0.0) || factor == 1.0 || of(song, c).is_none() {
        return;
    }
    let e = own(song, c);
    for lane in [&mut e.volume, &mut e.pan] {
        for p in lane {
            p.tick = (p.tick as f64 * factor).round() as i64;
        }
    }
}

pub fn scale_from(song: &mut Song, c: &mut Clip, from_index: i32, factor: f64) {
    if from_index < 0 || from_index as usize >= song.clip_envelopes.len() || !(factor > 0.0) {
        return;
    }
    let mut scaled = song.clip_envelopes[from_index as usize].clone();
    for lane in [&mut scaled.volume, &mut scaled.pan] {
        for p in lane {
            p.tick = (p.tick as f64 * factor).round() as i64;
        }
    }
    if c.envelope >= 0
        && (c.envelope as usize) < song.clip_envelopes.len()
        && c.envelope != from_index
        && users(song, c.envelope) == 1
    {
        song.clip_envelopes[c.envelope as usize] = scaled;
    } else {
        song.clip_envelopes.push(scaled);
        c.envelope = song.clip_envelopes.len() as i32 - 1;
    }
}

pub fn shift(song: &mut Song, c: &mut Clip, ticks: f64) {
    if of(song, c).is_none() || ticks == 0.0 {
        return;
    }
    let e = own(song, c);
    for lane in [&mut e.volume, &mut e.pan] {
        for p in lane {
            p.tick = (p.tick as f64 + ticks).round() as i64;
        }
    }
}

// For the save: old index -> new index of the envelopes clips use (-1 = unused), in the order of first use.
pub fn used_order(song: &Song, count: Option<&mut i32>) -> Vec<i32> {
    let mut remap = vec![-1; song.clip_envelopes.len()];
    let mut next = 0;
    let mut visit = |list: &[Clip]| {
        for c in list {
            if c.kind == ClipKind::Audio
                && c.envelope >= 0
                && (c.envelope as usize) < remap.len()
                && remap[c.envelope as usize] < 0
            {
                remap[c.envelope as usize] = next;
                next += 1;
            }
        }
    };
    visit(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            visit(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        visit(&grid.clips);
    }
    if let Some(count) = count {
        *count = next;
    }
    remap
}

pub fn any_active(song: &Song) -> bool {
    let mut any = false;
    let mut visit = |list: &[Clip]| {
        for c in list {
            any = any || active_of(song, c).is_some();
        }
    };
    visit(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            visit(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        visit(&grid.clips);
    }
    any
}

// ---- Live (.als) --------------------------------------------------------------------

pub mod livelaw {
    pub const QUAD_A: f64 = -50.0;
    pub const QUAD_B: f64 = 1.0;
    pub const QUAD_C: f64 = -21.8;
    pub const LINE_AT: f64 = -0.98;
    pub const LINE_DB: f64 = -69.4;
    pub const LINE_SLOPE: f64 = 51.35;
    pub const KNEE_HIGH: f64 = -0.2;
}

pub fn live_gain_db(mut l: f64) -> f64 {
    use livelaw::*;
    if !(l > -1.0) {
        return f64::NEG_INFINITY;
    }
    l = l.min(1.0);
    if l >= KNEE_HIGH {
        return 20.0 * (l - 1.0);
    }
    (QUAD_A * l * l + QUAD_B * l + QUAD_C).max(LINE_DB + LINE_SLOPE * (l - LINE_AT))
}

pub fn live_gain(l: f64) -> f64 {
    if l > -1.0 { 10.0f64.powf(live_gain_db(l) / 20.0) } else { 0.0 }
}

pub fn live_value_of_gain(gain: f64) -> f64 {
    use livelaw::*;
    if !(gain > 0.0) {
        return -1.0;
    }
    let db = 20.0 * gain.log10();
    if db >= -24.0 {
        return 1.0f64.min(1.0 + db / 20.0);
    }
    let disc = QUAD_B * QUAD_B - 4.0 * QUAD_A * (QUAD_C - db);
    let on_quad = if disc >= 0.0 { (-QUAD_B + disc.sqrt()) / (2.0 * QUAD_A) } else { -1.0 };
    let on_line = LINE_AT + (db - LINE_DB) / LINE_SLOPE;
    on_quad.min(on_line).clamp(-1.0, KNEE_HIGH)
}

pub fn volume_to_live(v: f32) -> f64 {
    if v >= 1.0 { 1.0 } else { live_value_of_gain(gain_of(v) as f64) }
}

pub fn volume_from_live(l: f64) -> f32 {
    if l >= 1.0 {
        return 1.0;
    }
    let g = live_gain(l);
    ((10.0 * g + 1.0).ln() / 11.0f64.ln()).clamp(0.0, 1.0) as f32
}

pub fn pan_to_live(v: f32) -> f64 {
    v.clamp(0.0, 1.0) as f64 * 2.0 - 1.0
}

pub fn pan_from_live(l: f64) -> f32 {
    ((l + 1.0) * 0.5).clamp(0.0, 1.0) as f32
}

pub fn to_live(lane: u8, v: f32) -> f64 {
    if lane == PAN_LANE { pan_to_live(v) } else { volume_to_live(v) }
}

pub fn from_live(lane: u8, l: f64) -> f32 {
    if lane == PAN_LANE { pan_from_live(l) } else { volume_from_live(l) }
}

// Cuts a source segment into pieces until the two laws agree within `tol_db`.
pub fn subdivide<SourceAt, Map, DbT, DbS, Add>(
    t0: f64,
    t1: f64,
    source_at: &SourceAt,
    mapped: &Map,
    db_of_target: &DbT,
    db_of_source: &DbS,
    add: &Add,
    tol_db: f64,
    depth: i32,
) where
    SourceAt: Fn(f64) -> f64,
    Map: Fn(f64) -> f64,
    DbT: Fn(f64) -> f64,
    DbS: Fn(f64) -> f64,
    Add: Fn(f64, f64),
{
    let a = mapped(source_at(t0));
    let b = mapped(source_at(t1));
    let tm = 0.5 * (t0 + t1);
    let mut off = 0.0f64;
    for f in [0.25, 0.5, 0.75] {
        let truth = db_of_source(source_at(t0 + (t1 - t0) * f));
        let straight = db_of_target(a + (b - a) * f);
        off = off.max((truth.max(-66.0) - straight.max(-66.0)).abs());
    }
    if depth < 12 && t1 > t0 && off > tol_db {
        subdivide(t0, tm, source_at, mapped, db_of_target, db_of_source, add, tol_db, depth + 1);
        subdivide(tm, t1, source_at, mapped, db_of_target, db_of_source, add, tol_db, depth + 1);
        return;
    }
    add(t1, b);
}

pub fn lane_db(v: f32) -> f64 {
    let g = gain_of(v);
    if g > 0.0 { 20.0 * (g as f64).log10() } else { -200.0 }
}

pub fn live_db(l: f64) -> f64 {
    if l > -1.0 { live_gain_db(l) } else { -200.0 }
}

// ---- FL (.flp): FL's Automate > Volume / Panning over the clip -----------------------

pub fn lane_points(lane: &[AutomationPoint], c: &Clip, map: fn(f32) -> f32, after: f32) -> Vec<AutomationPoint> {
    let mut out = Vec::new();
    let from = c.offset as f64 + c.offset_fraction as f64;
    let length = c.length.max(1) as f64;
    let mut add = |t: f64, value: f32, tension: f32, mode: u8| {
        out.push(AutomationPoint {
            tick: t.clamp(0.0, length).round() as i64,
            value: map(value).clamp(0.0, 1.0),
            tension,
            mode,
        });
    };
    let mut first = 0;
    while first < lane.len() && lane[first].tick as f64 <= from {
        first += 1;
    }
    let start_tension = if first > 0 && first < lane.len() { lane[first - 1].tension } else { 0.0 };
    let start_mode = if first > 0 && first < lane.len() { lane[first - 1].mode } else { 0 };
    add(0.0, automation_curve_at(lane, from), if first == 0 { 0.0 } else { start_tension }, if first == 0 { 0 } else { start_mode });
    for p in &lane[first..] {
        if (p.tick as f64) >= from + length {
            break;
        }
        add(p.tick as f64 - from, p.value, p.tension, p.mode);
    }
    add(length, automation_curve_at(lane, from + length), 0.0, 0);
    let mut end = *out.last().unwrap();
    end.value = after;
    out.push(end);
    out
}

// Every active envelope of the Playlist becomes an automation clip of its channel's Levels adjustment;
// the clips lose their envelope. Returns the automation clips made.
pub fn bake_to_automation(song: &mut Song) -> i32 {
    let mut made = 0;
    let count = song.playlist.size();
    for i in 0..count {
        let c = song.playlist[i].clone();
        let Some(e) = active_of(song, &c) else {
            continue;
        };
        if c.channel < 0 || c.channel as usize >= song.channels.size() {
            continue;
        }
        let env = e.clone();
        let channel_name = song.channels[c.channel as usize].name.clone();
        for lane in [VOLUME_LANE, PAN_LANE] {
            let points = lane_of(&env, lane);
            if flat(points, neutral_of(lane)) {
                continue;
            }
            let mut a = Automation::default();
            a.name = format!("{}{}", channel_name, if lane == VOLUME_LANE { " - Clip volume" } else { " - Clip pan" });
            a.target = AutomationTarget {
                kind: AutomationTargetKind::ChannelAdjust,
                index: c.channel,
                param: if lane == VOLUME_LANE { leveladjust::VOLUME } else { leveladjust::PAN },
                ..Default::default()
            };
            a.points = crate::cowvector::CowVector::from_vec(if lane == VOLUME_LANE {
                lane_points(points, &c, |v| v * 0.5, 0.5)
            } else {
                lane_points(points, &c, |v| v, 0.5)
            });
            song.automations.push(a);
            let mut clip = Clip::default();
            clip.kind = ClipKind::Automation;
            clip.automation = song.automations.size() as i32 - 1;
            clip.track = c.track;
            clip.start = c.start;
            clip.length = c.length.max(1);
            song.playlist.push(clip);
            made += 1;
        }
        song.playlist.edit()[i].envelope = -1;
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(len: i64) -> Clip {
        Clip { kind: ClipKind::Audio, length: len, ..Default::default() }
    }

    #[test]
    fn lanes_and_activity() {
        assert_eq!(neutral_of(VOLUME_LANE), 1.0);
        assert_eq!(neutral_of(PAN_LANE), 0.5);
        assert_eq!(gain_of(1.0), 1.0);
        assert!(gain_of(0.0) < gain_of(1.0));
        assert_eq!(pan_of(0.5), 0.0);
        let flat_lane = vec![AutomationPoint { tick: 0, value: 1.0, ..Default::default() }];
        assert!(flat(&flat_lane, 1.0));
        let e = ClipEnvelope { volume: vec![AutomationPoint { tick: 0, value: 0.5, ..Default::default() }], ..Default::default() };
        assert!(active(&e));
        assert_eq!(value_at(&ClipEnvelope::default(), PAN_LANE, 10.0), 0.5);
        assert_eq!(gain_at(&e, 0.0), gain_of(0.5));
    }

    #[test]
    fn own_copies_a_shared_envelope() {
        let mut song = Song::default();
        song.clip_envelopes.push(ClipEnvelope::default());
        let mut a = Clip { kind: ClipKind::Audio, envelope: 0, ..Default::default() };
        let mut b = a.clone();
        song.playlist.push(a.clone());
        song.playlist.push(b.clone());
        own(&mut song, &mut a).shown = 1;
        assert_eq!(song.clip_envelopes.len(), 2);
        assert_eq!(a.envelope, 1);
        assert_eq!(b.envelope, 0);
        let _ = &mut b;
    }

    #[test]
    fn show_reset_scale_and_shift() {
        let mut song = Song::default();
        let mut c = clip(100);
        show(&mut song, &mut c, VOLUME_LANE);
        assert_eq!(song.clip_envelopes.len(), 1);
        assert_eq!(song.clip_envelopes[0].shown, VOLUME_LANE);
        assert_eq!(song.clip_envelopes[0].volume.len(), 2);
        scale(&mut song, &mut c, 2.0);
        assert_eq!(song.clip_envelopes[0].volume[1].tick, 200);
        shift(&mut song, &mut c, -50.0);
        assert_eq!(song.clip_envelopes[0].volume[1].tick, 150);
        reset(&mut song, &mut c, VOLUME_LANE);
        assert_eq!(song.clip_envelopes[0].volume[1].tick, 100);
        show(&mut song, &mut c, 0);
        assert_eq!(song.clip_envelopes[0].shown, 0);
        // a non-audio clip has none
        let mut p = Clip::default();
        show(&mut song, &mut p, PAN_LANE);
        assert_eq!(p.envelope, -1);
    }

    #[test]
    fn live_law_round_trips() {
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let l = volume_to_live(v);
            let back = volume_from_live(l);
            assert!((back - v).abs() < 0.01, "{v} -> {l} -> {back}");
            assert!((lane_db(v) - live_db(l)).abs() < 0.05 || v == 0.0);
        }
        assert_eq!(live_gain(1.0), 1.0);
        assert_eq!(live_gain(-1.0), 0.0);
        assert_eq!(pan_to_live(0.5), 0.0);
        assert_eq!(pan_from_live(0.0), 0.5);
        assert_eq!(to_live(PAN_LANE, 1.0), 1.0);
    }

    #[test]
    fn used_order_and_bake() {
        let mut song = Song::default();
        song.clip_envelopes.push(ClipEnvelope { volume: vec![AutomationPoint { tick: 0, value: 0.5, ..Default::default() }], ..Default::default() });
        song.channels.push(Default::default());
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, envelope: 0, start: 10, length: 100, ..Default::default() });
        let mut count = 0;
        let remap = used_order(&song, Some(&mut count));
        assert_eq!((count, remap[0]), (1, 0));
        assert!(any_active(&song));
        assert_eq!(bake_to_automation(&mut song), 1);
        assert_eq!(song.playlist[0].envelope, -1);
        assert_eq!(song.playlist.size(), 2);
        assert_eq!(song.playlist[1].kind, ClipKind::Automation);
        assert!(!any_active(&song));
    }

    #[test]
    fn scale_from_reuses_a_single_use_entry() {
        let mut song = Song::default();
        song.clip_envelopes.push(ClipEnvelope { volume: vec![AutomationPoint { tick: 10, value: 0.5, ..Default::default() }], ..Default::default() });
        let mut c = Clip { kind: ClipKind::Audio, envelope: 0, ..Default::default() };
        song.playlist.push(c.clone());
        scale_from(&mut song, &mut c, 0, 2.0);
        // the clip's own entry is the source's: a copy is made
        assert_eq!(song.clip_envelopes.len(), 2);
        assert_eq!(c.envelope, 1);
        assert_eq!(song.clip_envelopes[1].volume[0].tick, 20);
        // a shared source gets a new entry too
        song.playlist.push(Clip { kind: ClipKind::Audio, envelope: 0, ..Default::default() });
        let mut d = Clip { kind: ClipKind::Audio, envelope: 0, ..Default::default() };
        scale_from(&mut song, &mut d, 0, 2.0);
        assert_eq!(song.clip_envelopes.len(), 3);
        assert_eq!(d.envelope, 2);
    }
}
