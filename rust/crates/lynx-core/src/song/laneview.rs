//! Automation clips as foldable child lanes under the track that owns their control
//! (`clipsToLanes`: every automation clip whose control belongs to a track moves into that
//! track's lane, in one undo step; the lane is built from what plays, so the song sounds the
//! same), and the middle ground (`laneRangeToClip`: part of a lane becomes an automation clip of
//! its own). Port of `src/core/LaneView.h`.

use super::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::clip::{Clip, ClipKind};
use super::links::{AutomationLane, PlaylistTrackMode};
use super::meter::PPQ;
use super::song::Song;

// The track that owns `target`: one that already has a lane for it; the instrument track of its
// channel; a track linked to its mixer insert (a channel's own insert counts). -1: none (tempo,
// the Master, an unlinked insert...).
pub fn owner_track(song: &Song, target: &AutomationTarget) -> i32 {
    let tracks = &song.playlist_tracks;
    for (t, track) in tracks.iter().enumerate() {
        for l in &track.lanes {
            if l.automation >= 0
                && (l.automation as usize) < song.automations.size()
                && song.automations.as_slice()[l.automation as usize].target == *target
            {
                return t as i32;
            }
        }
    }
    let (mut channel, mut insert) = (-1, -1);
    match target.kind {
        AutomationTargetKind::ChannelVolume
        | AutomationTargetKind::ChannelPan
        | AutomationTargetKind::ChannelParam
        | AutomationTargetKind::ChannelAdjust => {
            channel = target.index;
            if channel >= 0 && (channel as usize) < song.channels.size() {
                insert = song.channels.as_slice()[channel as usize].mixer_track;
            }
        }
        AutomationTargetKind::MixerVolume
        | AutomationTargetKind::MixerPan
        | AutomationTargetKind::EffectParam
        | AutomationTargetKind::EffectMix
        | AutomationTargetKind::MixerSend => insert = target.index,
        _ => {}
    }
    if channel >= 0 {
        for (t, track) in tracks.iter().enumerate() {
            if track.mode == PlaylistTrackMode::Instrument && track.channel == channel {
                return t as i32;
            }
        }
    }
    if insert > 0 {
        for (t, track) in tracks.iter().enumerate() {
            if track.mode != PlaylistTrackMode::Unassigned && track.mixer_track == insert {
                return t as i32;
            }
        }
    }
    -1
}

// What an automation clip drives: the automation's target, or its one target link's (a clip
// linked to several controls is none of a lane's: AutomationTargetKind::none).
pub fn driven_target(a: &Automation) -> AutomationTarget {
    if a.links.is_empty() {
        return a.target;
    }
    if a.links.len() == 1 && a.links[0].formula.is_empty() {
        return a.links[0].target;
    }
    AutomationTarget::default()
}

// The value automation `a` puts on its target at clip time `t` (offset included): its curve, its
// MIN / MAX knobs and its link's scale, as the engine plays it (the LFO is not: clips with one
// are not moved).
pub fn played_value(a: &Automation, t: f64) -> f32 {
    let mut v = a.value_at(t);
    if a.reranged() {
        v = a.rerange(v);
    }
    if a.links.len() == 1 {
        v = a.links[0].scaled(v);
    }
    v
}

// Per automation: it is a lane of a track (its own clips, if any, don't play as clips).
pub fn lane_flags(song: &Song) -> Vec<u8> {
    let mut flags = vec![0u8; song.automations.size()];
    for t in &song.playlist_tracks {
        for l in &t.lanes {
            if l.automation >= 0 && (l.automation as usize) < flags.len() {
                flags[l.automation as usize] = 1;
            }
        }
    }
    flags
}

// Whether clip `c` of the current arrangement plays automation the engine drives from the
// Playlist now (unmuted clip, track and automation channel, not a live link, not a lane's, not
// launched in Performance mode). `lanes`: lane_flags.
pub fn clip_plays(song: &Song, c: &Clip, lanes: &[u8]) -> bool {
    if c.kind != ClipKind::Automation
        || c.grid_slot >= 0
        || c.length <= 0
        || c.automation < 0
        || (c.automation as usize) >= song.automations.size()
        || c.muted
        || song.is_track_muted(c.track)
        || song.in_performance_zone(c)
        || ((c.automation as usize) < lanes.len() && lanes[c.automation as usize] != 0)
    {
        return false;
    }
    let a = &song.automations.as_slice()[c.automation as usize];
    !a.is_live() && !a.muted && !a.points.is_empty()
}

// Automation `a` is started by steps / notes on its Channel rack row (FL's automation clip row).
pub fn triggered_by_notes(song: &Song, a: i32) -> bool {
    song.patterns.iter().any(|p| p.auto_notes.as_slice().iter().any(|n| n.channel == a))
}

// Clip `index` can go into a lane: it plays, its automation is a plain one (no LFO, at most one
// link without a formula, not the ruler's tempo markers, not started by notes) and a track owns
// its control.
pub fn movable(song: &Song, index: i32, lanes: &[u8]) -> bool {
    if index < 0 || index as usize >= song.playlist.size() || !clip_plays(song, &song.playlist.as_slice()[index as usize], lanes) {
        return false;
    }
    let a = song.playlist.as_slice()[index as usize].automation;
    let automation = &song.automations.as_slice()[a as usize];
    let target = driven_target(automation);
    target.kind != AutomationTargetKind::None
        && target.kind != AutomationTargetKind::Tempo
        && !automation.lfo.on
        && !automation.tempo_markers
        && !triggered_by_notes(song, a)
        && owner_track(song, &target) >= 0
}

// The automation clips of the current arrangement `clips_to_lanes` would move (indices into
// Song::playlist).
pub fn movable_clips(song: &Song) -> Vec<i32> {
    let mut out = Vec::new();
    let mut triggered = vec![0u8; song.automations.size()];
    for p in &song.patterns {
        for n in p.auto_notes.as_slice() {
            if n.channel >= 0 && (n.channel as usize) < triggered.len() {
                triggered[n.channel as usize] = 1;
            }
        }
    }
    let mut owners = vec![-2i32; song.automations.size()]; // (per automation: its owner track, found once)
    let lanes = lane_flags(song);
    for (i, c) in song.playlist.as_slice().iter().enumerate() {
        if !clip_plays(song, c, &lanes) || triggered[c.automation as usize] != 0 {
            continue;
        }
        let automation = &song.automations.as_slice()[c.automation as usize];
        let target = driven_target(automation);
        if target.kind == AutomationTargetKind::None
            || target.kind == AutomationTargetKind::Tempo
            || automation.lfo.on
            || automation.tempo_markers
        {
            continue;
        }
        if owners[c.automation as usize] == -2 {
            owners[c.automation as usize] = owner_track(song, &target);
        }
        if owners[c.automation as usize] >= 0 {
            out.push(i as i32);
        }
    }
    out
}

// The lane automation track `track` has for `target`, -1: none.
pub fn lane_of(song: &Song, track: i32, target: &AutomationTarget) -> i32 {
    if track < 0 || track as usize >= song.playlist_tracks.len() {
        return -1;
    }
    for l in &song.playlist_tracks[track as usize].lanes {
        if l.automation >= 0
            && (l.automation as usize) < song.automations.size()
            && song.automations.as_slice()[l.automation as usize].target == *target
        {
            return l.automation;
        }
    }
    -1
}

// Douglas-Peucker on a run of straight points: the points a straight line between their
// neighbours gives within `eps` (0..1 of the control) go. The two ends always stay.
pub fn simplify(input: &[AutomationPoint], eps: f32) -> Vec<AutomationPoint> {
    if input.len() <= 2 {
        return input.to_vec();
    }
    let mut keep = vec![false; input.len()];
    keep[0] = true;
    keep[input.len() - 1] = true;
    let mut stack = vec![(0usize, input.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let span = (input[b].tick - input[a].tick) as f64;
        let mut worst = -1.0f64;
        let mut at = a;
        for k in a + 1..b {
            let x = if span > 0.0 {
                (input[k].tick - input[a].tick) as f64 / span
            } else {
                0.0
            };
            let line = input[a].value as f64 + (input[b].value as f64 - input[a].value as f64) * x;
            let d = (input[k].value as f64 - line).abs();
            if d > worst {
                worst = d;
                at = k;
            }
        }
        if worst > eps as f64 {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    input.iter().zip(keep.iter()).filter(|(_, k)| **k).map(|(p, _)| *p).collect()
}

fn push_point(out: &mut Vec<AutomationPoint>, tick: i64, value: f32, tension: f32, mode: u8) {
    let value = value.clamp(0.0, 1.0);
    if !out.is_empty() && tick <= out.last().unwrap().tick {
        if tick < out.last().unwrap().tick {
            return;
        }
        *out.last_mut().unwrap() = AutomationPoint { tick, value, tension, mode }; // (the later one at the same tick wins)
        return;
    }
    out.push(AutomationPoint { tick, value, tension, mode });
}

// The curve (song ticks, the target's own 0..1) a lane needs to play what `target` plays now:
// clips `clips` (indices into Song::playlist; the clips of the target that play) decide by the
// engine's rule — inside clips the one started last (a tie: the lower automation, then the
// earlier clip), between them the value the clip that ended last ended on — and where no clip
// plays, `lane` (a lane the track has already, which plays there) or, before the first clip, the
// control's own value `own` (NaN: the first clip's start value). A clip's part is sampled as it
// plays (every 1/16 beat, each of its points and the tick before) and simplified back.
pub fn played_curve(song: &Song, clips: &[i32], lane: Option<&Automation>, own: f32) -> Vec<AutomationPoint> {
    let mut out: Vec<AutomationPoint> = Vec::new();
    if clips.is_empty() {
        return match lane {
            Some(l) => l.points.as_slice().to_vec(),
            None => out,
        };
    }
    let mut edges: Vec<i64> = Vec::new();
    for &i in clips {
        let c = &song.playlist.as_slice()[i as usize];
        edges.push(c.start);
        edges.push(c.end());
    }
    edges.sort();
    edges.dedup();

    let add_lane = |out: &mut Vec<AutomationPoint>, from: i64, to: i64, lane: &Automation| {
        push_point(out, from, lane.value_at(from as f64), 0.0, 0);
        for p in lane.points.as_slice() {
            if p.tick > from && p.tick < to {
                push_point(out, p.tick, p.value, p.tension, p.mode);
            }
        }
        if to - 1 > from && to != i64::MAX {
            push_point(out, to - 1, lane.value_at((to - 1) as f64), 0.0, 0);
        }
    };
    let start_value = |c: &Clip| played_value(&song.automations.as_slice()[c.automation as usize], c.offset as f64);
    let end_value = |c: &Clip| {
        played_value(
            &song.automations.as_slice()[c.automation as usize],
            (c.length + c.offset) as f64,
        )
    };

    // Before the first clip.
    let first_idx = clips
        .iter()
        .min_by_key(|&&i| song.playlist.as_slice()[i as usize].start)
        .copied()
        .unwrap();
    let first = &song.playlist.as_slice()[first_idx as usize];
    if let Some(lane) = lane {
        add_lane(&mut out, 0, edges[0], lane);
    } else if edges[0] > 0 {
        let before = if own.is_nan() { start_value(first) } else { own };
        push_point(&mut out, 0, before, 0.0, 0);
        if edges[0] - 1 > 0 {
            push_point(&mut out, edges[0] - 1, before, 0.0, 0); // (held up to the first clip, not a ramp into it)
        }
    }

    for (e, &from) in edges.iter().enumerate() {
        let to = if e + 1 < edges.len() { edges[e + 1] } else { i64::MAX };
        let mut playing: Option<(usize, i32)> = None; // (clip list index, playlist index)
        let mut ended: Option<usize> = None;
        for &i in clips {
            let c = &song.playlist.as_slice()[i as usize];
            if c.start <= from && c.end() > from {
                let better = match playing {
                    None => true,
                    Some((p, _)) => {
                        let pc = &song.playlist.as_slice()[p];
                        c.start > pc.start
                            || (c.start == pc.start && (c.automation < pc.automation || (c.automation == pc.automation && i < playing.unwrap().1)))
                    }
                };
                if better {
                    playing = Some((i as usize, i));
                }
            } else if c.end() <= from {
                let better = match ended {
                    None => true,
                    Some(p) => {
                        let pc = &song.playlist.as_slice()[p];
                        c.end() > pc.end() || (c.end() == pc.end() && c.start > pc.start)
                    }
                };
                if better {
                    ended = Some(i as usize);
                }
            }
        }
        if playing.is_none() {
            if let Some(lane) = lane {
                add_lane(&mut out, from, to, lane);
            } else if let Some(p) = ended {
                let held = end_value(&song.playlist.as_slice()[p]);
                push_point(&mut out, from, held, 0.0, 0);
                if to != i64::MAX && to - 1 > from {
                    push_point(&mut out, to - 1, held, 0.0, 0);
                }
            }
            continue;
        }
        let (pi, _) = playing.unwrap();
        let playing_clip = &song.playlist.as_slice()[pi];
        let a = &song.automations.as_slice()[playing_clip.automation as usize];
        let shift = playing_clip.start - playing_clip.offset; // song tick = clip time + shift
        let last = to.min(playing_clip.end()) - 1; // (the interval's last tick)
        // What plays, sampled: every 1/16 beat, each point of the curve and the tick before it
        // (a jump stays a jump), the interval's two ends; simplify() takes back what a straight
        // line gives.
        let sixteenth = PPQ / 16;
        let mut ticks: Vec<i64> = vec![from, last];
        let mut t = (from / sixteenth + 1) * sixteenth;
        while t < last {
            ticks.push(t);
            t += sixteenth;
        }
        for p in a.points.as_slice() {
            for cand in [p.tick + shift - 1, p.tick + shift] {
                if cand > from && cand < last {
                    ticks.push(cand);
                }
            }
        }
        ticks.sort();
        ticks.dedup();
        let part: Vec<AutomationPoint> = ticks
            .iter()
            .map(|&t| AutomationPoint {
                tick: t,
                value: played_value(a, (t - shift) as f64).clamp(0.0, 1.0),
                tension: 0.0,
                mode: 0,
            })
            .collect();
        for p in simplify(&part, 1.0e-3) {
            push_point(&mut out, p.tick, p.value, 0.0, 0);
        }
    }
    // A flat run keeps its two ends only.
    let mut slim: Vec<AutomationPoint> = Vec::new();
    for (k, p) in out.iter().enumerate() {
        let flat_before = k > 0 && out[k - 1].value == p.value && out[k - 1].mode == 0 && out[k - 1].tension == 0.0;
        let flat_after = k + 1 < out.len() && out[k + 1].value == p.value && out[k + 1].mode == 0 && out[k + 1].tension == 0.0;
        if !(flat_before && flat_after) {
            slim.push(*p);
        }
    }
    slim
}

struct Group {
    target: AutomationTarget,
    owner: i32,
    lane: i32,
    moved: Vec<i32>,
    sources: Vec<i32>,
    points: Vec<AutomationPoint>,
    name: String,
    colour: u32,
}

// Moves the clips `chosen` (indices into Song::playlist; the ones that are not `movable` are
// left) into lanes of the tracks that own their controls, in one edit: per control the lane
// plays what played before (played_curve over every clip of that control that plays). An
// automation whose clips all moved goes (or becomes the lane: it keeps its slot). Returns how
// many clips moved.
pub fn clips_into_lanes(song: &mut Song, mut chosen: Vec<i32>) -> i32 {
    let lanes = lane_flags(song);
    chosen.retain(|&i| movable(song, i, &lanes));
    chosen.sort();
    chosen.dedup();
    if chosen.is_empty() {
        return 0;
    }

    let mut groups: Vec<Group> = Vec::new();
    for &i in &chosen {
        let a = song.playlist.as_slice()[i as usize].automation;
        let target = driven_target(&song.automations.as_slice()[a as usize]);
        let gi = match groups.iter().position(|g| g.target == target) {
            Some(gi) => gi,
            None => {
                let owner = owner_track(song, &target);
                let lane = lane_of(song, owner, &target);
                groups.push(Group { target, owner, lane, moved: Vec::new(), sources: Vec::new(), points: Vec::new(), name: String::new(), colour: 0 });
                groups.len() - 1
            }
        };
        groups[gi].moved.push(i);
        if !groups[gi].sources.contains(&a) {
            groups[gi].sources.push(a);
        }
    }
    // Every clip of each control that plays (the ones that stay clips too), in one pass.
    let mut playing: Vec<Vec<i32>> = vec![Vec::new(); groups.len()];
    for (i, c) in song.playlist.as_slice().iter().enumerate() {
        if !clip_plays(song, c, &lanes) {
            continue;
        }
        let target = driven_target(&song.automations.as_slice()[c.automation as usize]);
        for (g, group) in groups.iter().enumerate() {
            if group.target == target {
                playing[g].push(i as i32);
            }
        }
    }
    for k in 0..groups.len() {
        groups[k].sources.sort();
        let (name, colour) = {
            let named = &song.automations.as_slice()[groups[k].sources[0] as usize];
            (named.name.clone(), named.colour)
        };
        groups[k].name = name;
        groups[k].colour = colour;
        let own = song.target_value(&groups[k].target.clone());
        let lane_clone = if groups[k].lane >= 0 {
            Some(song.automations.as_slice()[groups[k].lane as usize].clone())
        } else {
            None
        };
        groups[k].points = played_curve(song, &playing[k].clone(), lane_clone.as_ref(), if own >= 0.0 { own } else { f32::NAN });
    }

    // The clips go (from the last: the indices before stay valid).
    for &i in chosen.iter().rev() {
        song.playlist.edit().remove(i as usize);
    }

    // Still used after the move: by a clip of any list, a lane, a track version's lane, steps.
    let mut used = vec![0u8; song.automations.size()];
    song.for_each_clip_list(|list| {
        for k in list.iter() {
            if k.kind == ClipKind::Automation && k.automation >= 0 && (k.automation as usize) < used.len() {
                used[k.automation as usize] = 1;
            }
        }
    });
    for t in &song.playlist_tracks {
        for l in &t.lanes {
            if l.automation >= 0 && (l.automation as usize) < used.len() {
                used[l.automation as usize] = 1;
            }
        }
        for v in &t.versions {
            for l in &v.lanes {
                if l.automation >= 0 && (l.automation as usize) < used.len() {
                    used[l.automation as usize] = 1;
                }
            }
        }
    }
    for p in &song.patterns {
        for n in p.auto_notes.as_slice() {
            if n.channel >= 0 && (n.channel as usize) < used.len() {
                used[n.channel as usize] = 1;
            }
        }
    }

    let mut sources: Vec<i32> = Vec::new();
    for g in &mut groups {
        if g.owner < 0 {
            continue;
        }
        if g.lane >= 0 {
            song.automations.edit()[g.lane as usize].points.assign(std::mem::take(&mut g.points));
            continue;
        }
        // The lane takes the slot of its lowest automation nothing else uses (the engine plays
        // the first 1024 only).
        let mut slot = -1;
        for &a in &g.sources {
            if used[a as usize] == 0 {
                slot = a;
                break;
            }
        }
        if slot >= 0 {
            let a = &mut song.automations.edit()[slot as usize];
            let uid = a.uid;
            *a = Automation::default();
            a.uid = uid;
            a.name = g.name.clone();
            a.colour = g.colour;
            a.target = g.target;
            a.points.assign(std::mem::take(&mut g.points));
            used[slot as usize] = 1;
        } else {
            let mut a = Automation::default();
            a.name = g.name.clone();
            a.colour = g.colour;
            a.target = g.target;
            a.points.assign(std::mem::take(&mut g.points));
            song.automations.push(a);
            slot = song.automations.size() as i32 - 1;
            used.push(1);
        }
        if song.playlist_tracks.len() <= g.owner as usize {
            song.playlist_tracks.resize(g.owner as usize + 1, super::playlist::PlaylistTrack::default());
        }
        song.playlist_tracks[g.owner as usize].lanes.push(AutomationLane { automation: slot, height: 0 });
        song.playlist_tracks[g.owner as usize].lanes_folded = false;
        sources.extend(g.sources.iter().copied());
    }
    for g in &groups {
        if g.lane >= 0 {
            sources.extend(g.sources.iter().copied());
        }
    }
    sources.sort();
    sources.reverse();
    sources.dedup();
    for a in sources {
        if (a as usize) < used.len() && used[a as usize] == 0 {
            song.remove_automation(a);
        }
    }
    chosen.len() as i32
}

// "Move automation clips into their tracks' lanes": every movable clip of the current
// arrangement. Returns how many.
pub fn clips_to_lanes(song: &mut Song) -> i32 {
    let chosen = movable_clips(song);
    clips_into_lanes(song, chosen)
}

// How many lanes the tracks have (what "Turn automation lanes back into clips" turns).
pub fn lane_count(song: &Song) -> i32 {
    song.playlist_tracks.iter().map(|t| t.lanes.len() as i32).sum()
}

// The middle ground: the part [from, to) of lane `lane` of `track` becomes an automation clip
// of its own, drawn under the track on a track that holds only automation clips of this control
// and is free there, else on the first empty unassigned track. The lane keeps its points: the
// clip plays the same values and wins over the lane where it plays. Returns the clip's index,
// -1 when nothing was made.
pub fn lane_range_to_clip(song: &mut Song, track: i32, lane: i32, from: i64, to: i64) -> i32 {
    if track < 0
        || track as usize >= song.playlist_tracks.len()
        || lane < 0
        || lane as usize >= song.playlist_tracks[track as usize].lanes.len()
        || from < 0
        || to <= from
    {
        return -1;
    }
    let a = song.playlist_tracks[track as usize].lanes[lane as usize].automation;
    if a < 0 || a as usize >= song.automations.size() {
        return -1;
    }
    let source = song.automations.as_slice()[a as usize].clone(); // (a copy: the list grows)
    let mut part = Automation::default();
    part.target = source.target;
    part.colour = source.colour;
    part.name = source.name.clone();
    let mut points = vec![AutomationPoint { tick: 0, value: source.value_at(from as f64), tension: 0.0, mode: 0 }];
    for p in source.points.as_slice() {
        if p.tick > from && p.tick < to {
            points.push(AutomationPoint { tick: p.tick - from, value: p.value, tension: p.tension, mode: p.mode });
        }
    }
    // The first point continues the shape of the segment it was cut from.
    let src_points = source.points.as_slice();
    for k in 0..src_points.len().saturating_sub(1) {
        if src_points[k].tick <= from && src_points[k + 1].tick > from {
            points[0].tension = src_points[k].tension;
            points[0].mode = src_points[k].mode;
        }
    }
    points.push(AutomationPoint { tick: to - from, value: source.value_at(to as f64), tension: 0.0, mode: 0 });
    part.points.assign(points);
    song.automations.push(part);

    let free_on = |song: &Song, t: i32| {
        !song
            .playlist
            .as_slice()
            .iter()
            .any(|c| c.track == t && c.grid_slot < 0 && c.start < to && c.end() > from)
    };
    let mut clip = Clip { kind: ClipKind::Automation, automation: song.automations.size() as i32 - 1, start: from, length: to - from, track: -1, ..Default::default() };
    // A track already holding this control's clips (cliplanes draws it under its owner).
    for c in song.playlist.as_slice().iter().cloned().collect::<Vec<_>>() {
        if c.kind == ClipKind::Automation
            && c.grid_slot < 0
            && c.automation >= 0
            && c.automation < song.automations.size() as i32 - 1
            && song.automations.as_slice()[c.automation as usize].target == source.target
            && free_on(song, c.track)
            && (c.track as usize >= song.playlist_tracks.len() || song.playlist_tracks[c.track as usize].mode == PlaylistTrackMode::Unassigned)
        {
            clip.track = c.track;
            break;
        }
    }
    if clip.track < 0 {
        for t in 0..500 {
            let unassigned = t as usize >= song.playlist_tracks.len()
                || (song.playlist_tracks[t as usize].mode == PlaylistTrackMode::Unassigned
                    && song.playlist_tracks[t as usize].lanes.is_empty()
                    && !song.playlist_tracks[t as usize].grouped);
            if unassigned && !song.playlist.as_slice().iter().any(|c| c.track == t) {
                clip.track = t;
                break;
            }
        }
    }
    if clip.track < 0 {
        song.automations.pop();
        return -1;
    }
    song.playlist.push(clip);
    song.playlist.size() as i32 - 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::channel::ChannelDef;
    use crate::song::clip::Clip;
    use crate::song::meter::PPQ;
    use crate::song::playlist::PlaylistTrack;
    use crate::song::playlistops::autolanes;
    use crate::song::playlistviewoptions::cliplanes;

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, tension: 0.0, mode: 0 }
    }

    fn automation_clip(automation: i32, track: i32, start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Automation, automation, track, start, length, ..Default::default() }
    }

    // discord190qu::leadSong: the Lead (channel 0, volume 0.62) on instrument track 2.
    fn lead_song() -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "Lead".to_string(), volume: 0.62, ..Default::default() });
        s.playlist_tracks.resize(3, PlaylistTrack::default());
        s.playlist_tracks[2].mode = PlaylistTrackMode::Instrument;
        s.playlist_tracks[2].channel = 0;
        s
    }

    fn ramp(from: f32, to: f32, length: i64) -> Automation {
        let mut a = Automation::default();
        a.name = "Lead volume".to_string();
        a.target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        a.points.assign(vec![point(0, from), point(length, to)]);
        a
    }

    fn lane_automation(song: &Song, track: i32) -> i32 {
        song.playlist_tracks[track as usize].lanes[0].automation
    }

    // Douglas-Peucker keeps the ends and drops points a straight line gives within eps.
    #[test]
    fn simplify_drops_straight_points() {
        let straight = vec![point(0, 0.0), point(10, 0.5), point(20, 1.0)];
        assert_eq!(simplify(&straight, 1.0e-3), vec![point(0, 0.0), point(20, 1.0)]);
        let bent = vec![point(0, 0.0), point(10, 0.9), point(20, 1.0)];
        assert_eq!(simplify(&bent, 1.0e-3).len(), 3);
        assert_eq!(simplify(&bent[..2], 1.0e-3).len(), 2);
    }

    // drivenTarget / ownerTrack branches (workflow190iu tail + header rules).
    #[test]
    fn driven_target_and_owner_track() {
        let mut a = ramp(0.2, 0.9, 4 * PPQ);
        assert_eq!(driven_target(&a), a.target);
        a.links.push(crate::song::automation::AutomationLink {
            target: AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 0, slot: 0, param: 0 },
            formula: String::new(),
            scale: Vec::new(),
        });
        assert_eq!(driven_target(&a).kind, AutomationTargetKind::ChannelPan);
        a.links[0].formula = "x".to_string();
        assert_eq!(driven_target(&a).kind, AutomationTargetKind::None); // a formula link drives nothing here
        a.links.push(crate::song::automation::AutomationLink::default());
        assert_eq!(driven_target(&a).kind, AutomationTargetKind::None); // several links: none

        let mut s = lead_song();
        let vol = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        assert_eq!(owner_track(&s, &vol), 2);
        assert_eq!(owner_track(&s, &AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 }), -1);
        assert_eq!(owner_track(&s, &AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, slot: 0, param: 0 }), -1); // the Master
        s.channels.edit()[0].mixer_track = 2;
        s.playlist_tracks[2].mixer_track = 2; // (the linked insert, as makeInstrumentTrack sets it)
        assert_eq!(owner_track(&s, &AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, slot: 0, param: 0 }), 2);
    }

    // workflow190iu_automation_clips_move_into_their_tracks_lanes
    #[test]
    fn automation_clips_move_into_their_tracks_lanes() {
        let mut s = lead_song();
        s.playlist_tracks.resize(7, PlaylistTrack::default());
        // Lead on instrument track 2 (lead_song), envelope owned by it; tempo has no owner.
        s.automations.assign(vec![
            {
                let mut v = ramp(0.2, 0.9, 4 * PPQ);
                v.name = "Lead volume".to_string();
                v
            },
            {
                let mut t = Automation::default();
                t.name = "Tempo".to_string();
                t.target = AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 };
                t.points.assign(vec![point(0, 0.5)]);
                t
            },
        ]);
        s.playlist.push(automation_clip(0, 5, 8 * PPQ, 4 * PPQ));
        s.playlist.push(automation_clip(1, 6, 8 * PPQ, 4 * PPQ));
        let vol_target = s.automations.as_slice()[0].target;
        assert_eq!(owner_track(&s, &vol_target), 2);
        assert_eq!(movable_clips(&s), vec![0]);
        let value_mid = s.automations.as_slice()[0].value_at(2.0 * PPQ as f64);
        assert_eq!(clips_to_lanes(&mut s), 1);
        // The clip went into a lane under track 2; the tempo clip stayed.
        assert_eq!(s.playlist.size(), 1);
        assert_eq!(s.automations.as_slice()[s.playlist.as_slice()[0].automation as usize].name, "Tempo");
        assert_eq!(s.playlist_tracks[2].lanes.len(), 1);
        let lane = lane_automation(&s, 2);
        assert_eq!(s.automations.as_slice()[lane as usize].target, vol_target);
        assert_eq!(s.automations.size(), 2); // (tempo + the lane; the old Lead volume automation is gone)
        assert!((s.automations.as_slice()[lane as usize].value_at(10.0 * PPQ as f64) - value_mid).abs() < 0.02);
        assert!(movable_clips(&s).is_empty());
    }

    // discord190qu_lanes_hold_the_last_value_between_clips (lane values + slot reuse)
    #[test]
    fn lanes_hold_the_last_value_between_clips() {
        let mut s = lead_song();
        let mut second = ramp(0.3, 0.5, 4 * PPQ);
        second.name = "Lead volume #2".to_string();
        s.automations.assign(vec![ramp(0.1, 0.9, 4 * PPQ), second]);
        s.playlist.push(automation_clip(0, 5, 4 * PPQ, 4 * PPQ));
        s.playlist.push(automation_clip(1, 5, 16 * PPQ, 4 * PPQ));
        assert_eq!(clips_to_lanes(&mut s), 2);
        let lane = lane_automation(&s, 2);
        // Between the clips: the first clip's end value (0.9), not its start.
        assert!((s.automations.as_slice()[lane as usize].value_at(12.0 * PPQ as f64) - 0.9).abs() < 1.0e-6);
        // Before the first: the channel's own volume.
        assert!((s.automations.as_slice()[lane as usize].value_at(PPQ as f64) - 0.62).abs() < 1.0e-6);
        // Inside the second clip: its curve.
        assert!((s.automations.as_slice()[lane as usize].value_at(18.0 * PPQ as f64) - 0.4).abs() < 0.01);
        // The lane took the first automation's slot (nothing else uses it), the second automation went.
        assert_eq!((s.automations.size(), lane), (1, 0));
        assert!(s.playlist.is_empty());
    }

    // discord190qu_lanes_keep_min_max_scale_mute_and_overlaps
    #[test]
    fn lanes_keep_min_max_scale_mute_and_overlaps() {
        let mut s = lead_song();
        let mut reranged = ramp(0.0, 1.0, 8 * PPQ);
        reranged.range_min = 0.2;
        reranged.range_max = 0.6;
        let mut scaled = ramp(0.0, 1.0, 8 * PPQ);
        scaled.name = "Lead volume #2".to_string();
        scaled.links.push(crate::song::automation::AutomationLink {
            target: scaled.target,
            formula: String::new(),
            scale: vec![0.0, 0.05, 0.2, 0.6, 1.0],
        });
        let mut lfo = ramp(0.5, 0.5, 4 * PPQ);
        lfo.name = "Lead volume #4".to_string();
        lfo.lfo.on = true;
        s.automations.assign(vec![reranged, scaled, ramp(0.9, 0.9, 4 * PPQ), lfo]);
        s.playlist.push(automation_clip(0, 5, 0, 8 * PPQ));
        s.playlist.push(automation_clip(1, 6, 4 * PPQ, 8 * PPQ)); // (overlap: the later start wins)
        let mut muted_clip = automation_clip(2, 5, 20 * PPQ, 4 * PPQ);
        muted_clip.muted = true;
        s.playlist.push(muted_clip);
        s.playlist.push(automation_clip(3, 7, 32 * PPQ, 4 * PPQ));
        assert_eq!(movable_clips(&s), vec![0, 1]); // (the muted clip and the LFO clip stay clips)
        assert_eq!(clips_to_lanes(&mut s), 2);
        assert_eq!(s.playlist.size(), 2);
        assert!(s.playlist.as_slice()[0].muted);
        assert!(s.automations.as_slice()[s.playlist.as_slice()[1].automation as usize].lfo.on);
        let lane = lane_automation(&s, 2);
        let lane_auto = &s.automations.as_slice()[lane as usize];
        // Before the overlap: the reranged curve (0.2..0.6 over 8 bars beats): at 2*ppq, 0.2+0.4*0.25.
        assert!((lane_auto.value_at(2.0 * PPQ as f64) - 0.3).abs() < 0.01, "{}", lane_auto.value_at(2.0 * PPQ as f64));
        // In the overlap the scaled clip wins: raw 0.25 through scale [0,.05,.2,.6,1] is 0.05.
        assert!((lane_auto.value_at(6.0 * PPQ as f64) - 0.05).abs() < 0.01, "{}", lane_auto.value_at(6.0 * PPQ as f64));
    }

    // discord190qu_lanes_back_to_clips_and_middle_ground
    #[test]
    fn lanes_back_to_clips_and_middle_ground() {
        let mut s = lead_song();
        let mut second = ramp(0.3, 0.5, 4 * PPQ);
        second.name = "Lead volume #2".to_string();
        s.automations.assign(vec![ramp(0.1, 0.9, 4 * PPQ), second]);
        s.playlist.push(automation_clip(0, 5, 4 * PPQ, 4 * PPQ));
        s.playlist.push(automation_clip(1, 5, 16 * PPQ, 4 * PPQ));
        // Only the selected clip (the second): the lane plays the rest, the first clip still wins where it plays.
        assert_eq!(clips_into_lanes(&mut s, vec![1]), 1);
        assert_eq!((s.playlist.size(), s.playlist_tracks[2].lanes.len()), (1, 1));
        let lane = lane_automation(&s, 2);
        assert!((s.automations.as_slice()[lane as usize].value_at(6.0 * PPQ as f64) - 0.5).abs() < 0.01); // first clip: 0.1->0.9 at half = 0.5
        assert!((s.automations.as_slice()[lane as usize].value_at(18.0 * PPQ as f64) - 0.4).abs() < 0.01); // second clip's curve in the lane
        // The time selection of the lane as a clip; nothing sounds different, drawn under the track.
        let with_lane = s.clone();
        let made = lane_range_to_clip(&mut s, 2, 0, 15 * PPQ, 19 * PPQ);
        assert!(made >= 0);
        let made_clip = s.playlist.as_slice()[made as usize].clone();
        assert_eq!((made_clip.start, made_clip.length), (15 * PPQ, 4 * PPQ));
        assert_ne!(made_clip.track, 2);
        assert_eq!(s.playlist_tracks[2].mode, PlaylistTrackMode::Instrument);
        assert_eq!(cliplanes::project(&s, 20, true).owner_of(made_clip.track), 2);
        assert_eq!(lane_range_to_clip(&mut s, 2, 0, 5, 5), -1);
        assert_eq!(lane_range_to_clip(&mut s, 9, 0, 0, PPQ), -1);
        // And back: every lane a clip again.
        let mut back = with_lane;
        assert_eq!(lane_count(&back), 1);
        assert_eq!(autolanes::lanes_to_clips(&mut back), 1);
        assert_eq!(lane_count(&back), 0);
    }
}
