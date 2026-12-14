//! A guest's area of a project, cut out as a part and merged back. Port of `src/core/SessionParts.{h,cpp}`
//! (Online Sessions, round 168a): `invite`, `guestCopy`, `extract`, `merge` and `keepOnlyPart`.
//!
//! Whose a thing is: channels, patterns, automations and clips by the tag in their uid
//! (`session_ids::tag_of`); the notes of channel C in any pattern belong to C's owner (the "notes slice");
//! inserts and Playlist rows by the participant's reserved ranges. A part holds the participant's own
//! entities plus "stubs" — other people's patterns / channels his things refer to — which the merge only
//! uses to find their counterpart by uid and never writes.

use std::collections::{BTreeMap, HashMap};

use lynx_core::cowvector::CowVector;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::meter::MAX_MIXER_TRACKS;
use lynx_core::song::mixer::MixerTrack;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlist::PlaylistTrack;
use lynx_core::song::project::{Arrangement, SessionParticipant, session};
use lynx_core::song::session_ids::{refs, tag_of};
use lynx_core::song::song::Song;

/// The participant a channel belongs to (its uid tag; 0 = no uid yet).
pub fn owner_of_channel(c: &ChannelDef) -> u32 {
    tag_of(c.uid)
}

fn lower(s: &str) -> String {
    s.chars().map(|ch| if ('A'..='Z').contains(&ch) { ch.to_ascii_lowercase() } else { ch }).collect()
}

// A read-only pass over every clip list, in `Song::for_each_clip_list`'s order (the current playlist, the
// other arrangements, the clip grid and the stored track versions).
fn for_each_clip_list_ref<F: FnMut(&[Clip])>(song: &Song, mut f: F) {
    f(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            f(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                f(&version.clips);
            }
        }
    }
}

// The last Playlist row anything uses (clips of every arrangement, named / coloured rows), -1 if none.
fn last_used_row(song: &Song) -> i32 {
    let mut last = -1;
    for_each_clip_list_ref(song, |list| {
        for c in list {
            last = last.max(c.track);
        }
    });
    for (r, t) in song.playlist_tracks.iter().enumerate() {
        if !t.name.is_empty() || t.colour != 0 || t.mode != PlaylistTrackMode::Unassigned || t.muted {
            last = last.max(r as i32);
        }
    }
    last
}

fn last_used_insert(song: &Song) -> i32 {
    let mut last = 0;
    for t in 1..song.mixer.size() as i32 {
        if song.insert_in_use(t) {
            last = t;
        }
    }
    last
}

// First index of each nonzero uid (the C++ `indexByUid`, whose `emplace` keeps the first).
fn index_by_uid<T>(list: &[T], uid_of: impl Fn(&T) -> u64) -> HashMap<u64, i32> {
    let mut out = HashMap::new();
    for (i, item) in list.iter().enumerate() {
        let uid = uid_of(item);
        if uid != 0 {
            out.entry(uid).or_insert(i as i32);
        }
    }
    out
}

fn mapped(map: &[i32], i: i32) -> i32 {
    if i >= 0 && (i as usize) < map.len() {
        map[i as usize]
    } else {
        -1
    }
}

fn remap_target(t: &mut AutomationTarget, channel_map: &[i32], insert_map: &BTreeMap<i32, i32>) {
    if refs::targets_channel(t) {
        t.index = mapped(channel_map, t.index);
        if t.index < 0 {
            t.kind = AutomationTargetKind::None;
            t.index = 0;
        }
    } else if refs::targets_insert(t) {
        if let Some(to) = insert_map.get(&t.index) {
            t.index = *to;
        }
        if t.kind == AutomationTargetKind::MixerSend {
            if let Some(to) = insert_map.get(&t.slot) {
                t.slot = *to;
            }
        }
    }
}

// The target belongs to participant `tag`'s area (his channel, or an insert of his range), judged on
// channel uid tags alone so callers can ask while mutating the song.
fn target_is_theirs_tags(channel_tags: &[u32], t: &AutomationTarget, tag: u32, who: Option<&SessionParticipant>) -> bool {
    if refs::targets_channel(t) {
        t.index >= 0 && (t.index as usize) < channel_tags.len() && channel_tags[t.index as usize] == tag
    } else if refs::targets_insert(t) {
        who.map(|w| w.owns_insert(t.index)).unwrap_or(false)
    } else {
        false
    }
}

fn channel_tags(song: &Song) -> Vec<u32> {
    song.channels.iter().map(|c| tag_of(c.uid)).collect()
}

// The target belongs to participant `tag`'s area of `song` (his channel, or an insert of his range).
fn target_is_theirs(song: &Song, t: &AutomationTarget, tag: u32, who: Option<&SessionParticipant>) -> bool {
    if refs::targets_channel(t) {
        return t.index >= 0
            && (t.index as usize) < song.channels.size()
            && tag_of(song.channels[t.index as usize].uid) == tag;
    }
    if refs::targets_insert(t) {
        return who.map(|w| w.owns_insert(t.index)).unwrap_or(false);
    }
    false
}

/// Adds (or finds, by name) the guest a project is sent to: a new tag, his reserved inserts and rows after
/// whatever the project uses and the other guests' ranges, his colour and whether he may keep a full copy.
/// The host's own record (tag 1, `host_name`) is created first if missing. Returns his index in
/// `session.participants`, or `None` when the session is full (`max_records` records in all; live sessions
/// allow more records than people online at once, so someone new can join after someone else left for good).
pub fn invite(host: &mut Song, host_name: &str, guest_name: &str, colour: u32, keep_full: bool, max_records: i32) -> Option<usize> {
    let session_info = &mut host.session;
    if session_info.find(session::HOST_TAG).is_none() {
        let mut me = SessionParticipant::default();
        me.tag = session::HOST_TAG;
        me.name = if host_name.is_empty() { "Host".to_string() } else { host_name.to_string() };
        session_info.participants.insert(0, me);
    } else if !host_name.is_empty() {
        if let Some(p) = session_info.find_mut(session::HOST_TAG) {
            p.name = host_name.to_string();
        }
    }

    for (i, p) in host.session.participants.iter_mut().enumerate() {
        if p.tag != session::HOST_TAG && lower(&p.name) == lower(guest_name) {
            if colour != 0 {
                p.colour = colour;
            }
            p.keep_full = keep_full;
            return Some(i);
        }
    }
    if (host.session.participants.len() as i32) >= max_records.max(session::MAX_PARTICIPANTS) {
        return None;
    }

    let mut tag = session::HOST_TAG;
    let mut insert_start = last_used_insert(host) + 1;
    let mut row_start = last_used_row(host) + 1;
    for p in &host.session.participants {
        tag = tag.max(p.tag);
        if p.insert_count > 0 {
            insert_start = insert_start.max(p.insert_first + p.insert_count);
        }
        if p.row_count > 0 {
            row_start = row_start.max(p.row_first + p.row_count);
        }
    }
    let insert_first = insert_start.clamp(1, MAX_MIXER_TRACKS - 1);
    let guest = SessionParticipant {
        tag: tag + 1,
        name: guest_name.to_string(),
        colour,
        keep_full,
        insert_first,
        insert_count: (MAX_MIXER_TRACKS - insert_first).clamp(0, session::INSERTS_PER_GUEST),
        row_first: row_start,
        row_count: session::ROWS_PER_GUEST,
    };
    host.session.participants.push(guest);
    Some(host.session.participants.len() - 1)
}

/// The copy of the host's project the guest gets: the same song, edited as `guest_tag` from now on.
pub fn guest_copy(host: &Song, guest_tag: u32) -> Song {
    let mut copy = host.clone();
    copy.session.me = guest_tag;
    copy
}

fn is_mine(tag: u32, uid: u64) -> bool {
    uid != 0 && tag_of(uid) == tag
}

// His channel's slot in the part, adding a stub of the host's channel on demand.
fn channel_ref(song: &Song, part: &mut Song, channel_map: &mut Vec<i32>, i: i32) -> i32 {
    if i < 0 || i as usize >= song.channels.size() {
        return -1;
    }
    if channel_map[i as usize] < 0 {
        let c = &song.channels[i as usize];
        let mut stub = ChannelDef::default();
        stub.name = c.name.clone();
        stub.uid = c.uid;
        stub.instrument = InstrumentKind::Sampler;
        stub.muted = true;
        channel_map[i as usize] = part.channels.size() as i32;
        part.channels.push(stub);
    }
    channel_map[i as usize]
}

// His pattern's slot in the part, adding a stub of the host's pattern on demand.
fn pattern_ref(song: &Song, part: &mut Song, pattern_map: &mut Vec<i32>, p: i32) -> i32 {
    if p < 0 || p as usize >= song.patterns.len() {
        return -1;
    }
    if pattern_map[p as usize] < 0 {
        let mut stub = Pattern::default();
        stub.name = song.patterns[p as usize].name.clone();
        stub.uid = song.patterns[p as usize].uid;
        stub.length_ticks = song.patterns[p as usize].length_ticks;
        pattern_map[p as usize] = part.patterns.len() as i32;
        part.patterns.push(stub);
    }
    pattern_map[p as usize]
}

fn take_clips(
    song: &Song,
    part: &mut Song,
    channel_map: &mut Vec<i32>,
    pattern_map: &mut Vec<i32>,
    automation_map: &[i32],
    tag: u32,
    list: &[Clip],
) -> Vec<Clip> {
    let mut out = Vec::new();
    for c in list {
        if !is_mine(tag, c.uid) {
            continue;
        }
        let mut copy = c.clone();
        if c.kind == ClipKind::Pattern {
            copy.pattern = pattern_ref(song, part, pattern_map, c.pattern);
        } else if c.kind == ClipKind::Audio {
            copy.channel = channel_ref(song, part, channel_map, c.channel);
        } else {
            copy.automation = mapped(automation_map, c.automation);
        }
        if (c.kind == ClipKind::Pattern && copy.pattern < 0)
            || (c.kind == ClipKind::Audio && copy.channel < 0)
            || (c.kind == ClipKind::Automation && copy.automation < 0)
        {
            continue;
        }
        out.push(copy);
    }
    out
}

/// The part of participant `tag` in `song` (normally the guest's own copy, tag = song.session.me).
pub fn extract(song: &Song, tag: u32) -> Song {
    let who = song.session.find(tag).cloned();
    let mut part = Song::default();
    part.bpm = song.bpm;
    part.beats_per_bar = song.beats_per_bar;
    part.beat_unit = song.beat_unit;
    part.swing = song.swing;
    part.master_pitch = song.master_pitch;
    part.project_id = song.project_id.clone();
    part.next_uid = song.next_uid;
    part.session = song.session.clone();
    part.info.title = song.info.title.clone();
    part.channel_groups = song.channel_groups.clone();
    part.patterns.clear();
    part.arrangements.clear();
    part.playlist.clear();
    part.mixer.clear();
    part.mode = song.mode;

    // Channels: his own, then stubs of the others his things refer to (added on demand).
    let mut channel_map = vec![-1; song.channels.size()];
    for i in 0..song.channels.size() {
        if is_mine(tag, song.channels[i].uid) {
            channel_map[i] = part.channels.size() as i32;
            let c = song.channels[i].clone();
            part.channels.push(c);
        }
    }
    let own_count = part.channels.size();
    for idx in 0..own_count {
        let children = part.channels[idx].layer.children.clone();
        let remapped: Vec<i32> = children.iter().map(|&child| channel_ref(song, &mut part, &mut channel_map, child)).collect();
        part.channels.edit()[idx].layer.children = remapped;
    }

    // Inserts: the mixer as long as the song's, only his range filled in (the others stay default and are
    // never written back); his channels' routing outside the range points at the host's inserts as it is.
    part.mixer = CowVector::from_vec(Song::default_mixer(song.mixer.size() as i32 - 1));
    if let Some(who) = &who {
        for t in who.insert_first..who.insert_first + who.insert_count {
            if t > 0 && (t as usize) < song.mixer.size() {
                let track = song.mixer[t as usize].clone();
                part.mixer.edit()[t as usize] = track;
            }
        }
    }

    let tags = channel_tags(song);
    let mine_target = |t: &AutomationTarget| target_is_theirs_tags(&tags, t, tag, who.as_ref());

    // Patterns: his, those with his notes slices, and stubs of those his clips play.
    let mut pattern_map = vec![-1; song.patterns.len()];
    for (p, src) in song.patterns.iter().enumerate() {
        let mut out = Pattern {
            name: src.name.clone(),
            length_ticks: src.length_ticks,
            draft_length: src.draft_length,
            colour: src.colour,
            loop_on: src.loop_on,
            loop_mode: src.loop_mode,
            uid: src.uid,
            ..Default::default()
        };
        for n in src.notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < song.channels.size() && is_mine(tag, song.channels[n.channel as usize].uid) {
                let mut n = n.clone();
                n.channel = channel_map[n.channel as usize];
                out.notes.push(n);
            }
        }
        for l in &src.channel_loops {
            if l.channel >= 0 && (l.channel as usize) < song.channels.size() && is_mine(tag, song.channels[l.channel as usize].uid) {
                let mut l = *l;
                l.channel = channel_map[l.channel as usize];
                out.channel_loops.push(l);
            }
        }
        for lane in &src.events {
            if mine_target(&lane.target) {
                let mut lane = lane.clone();
                if refs::targets_channel(&lane.target) {
                    lane.target.index = channel_map[lane.target.index as usize];
                }
                out.events.push(lane);
            }
        }
        if is_mine(tag, src.uid) || !out.notes.is_empty() || !out.channel_loops.is_empty() || !out.events.is_empty() {
            pattern_map[p] = part.patterns.len() as i32;
            part.patterns.push(out);
        }
    }

    // Automations of his targets (or made by him for one of his live sources).
    let mut automation_map = vec![-1; song.automations.size()];
    for a in 0..song.automations.size() {
        let src = song.automations[a].clone();
        let live_mine = src.source.channel >= 0
            && (src.source.channel as usize) < song.channels.size()
            && is_mine(tag, song.channels[src.source.channel as usize].uid);
        if !mine_target(&src.target) && !(is_mine(tag, src.uid) && live_mine) {
            continue;
        }
        let mut out = src;
        if refs::targets_channel(&out.target) {
            out.target.index = channel_map[out.target.index as usize];
        }
        out.source.channel = if out.source.channel >= 0 {
            channel_ref(song, &mut part, &mut channel_map, out.source.channel)
        } else {
            -1
        };
        automation_map[a] = part.automations.size() as i32;
        part.automations.push(out);
    }

    // Clips he made, in every arrangement.
    for (a, arrangement) in song.arrangements.iter().enumerate() {
        let mut out = Arrangement { name: arrangement.name.clone(), uid: arrangement.uid, ..Default::default() };
        if a as i32 != song.current_arrangement {
            let clips = take_clips(song, &mut part, &mut channel_map, &mut pattern_map, &automation_map, tag, arrangement.clips.as_slice());
            out.clips = CowVector::from_vec(clips);
        }
        part.arrangements.push(out);
    }
    if part.arrangements.is_empty() {
        part.arrangements.push(Arrangement::default());
    }
    part.current_arrangement = song.current_arrangement.clamp(0, part.arrangements.len() as i32 - 1);
    let playlist = take_clips(song, &mut part, &mut channel_map, &mut pattern_map, &automation_map, tag, song.playlist.as_slice());
    part.playlist = CowVector::from_vec(playlist);

    // His rows' headers.
    if let Some(who) = &who {
        if who.row_count > 0 {
            part.playlist_tracks = vec![PlaylistTrack::default(); song.playlist_tracks.len()];
            for r in who.row_first..who.row_first + who.row_count {
                if r >= 0 && (r as usize) < song.playlist_tracks.len() {
                    part.playlist_tracks[r as usize] = song.playlist_tracks[r as usize].clone();
                }
            }
            for t in &mut part.playlist_tracks {
                t.channel = if t.channel >= 0 && (t.channel as usize) < channel_map.len() && channel_map[t.channel as usize] >= 0 {
                    channel_map[t.channel as usize]
                } else {
                    -1
                };
            }
        }
    }

    // Controller links and initial values of his targets.
    for l in &song.midi_links {
        if mine_target(&l.target) {
            let mut copy = l.clone();
            if refs::targets_channel(&copy.target) {
                copy.target.index = channel_map[copy.target.index as usize];
            }
            part.midi_links.push(copy);
        }
    }
    for v in &song.initial_values {
        if mine_target(&v.target) {
            let mut copy = *v;
            if refs::targets_channel(&copy.target) {
                copy.target.index = channel_map[copy.target.index as usize];
            }
            part.initial_values.push(copy);
        }
    }

    if part.patterns.is_empty() {
        part.patterns.push(Pattern { name: "Pattern 1".to_string(), ..Default::default() });
    }
    part.current_pattern = 0;
    part
}

/// What `merge` did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub channels: i32,
    pub patterns: i32,
    pub notes: i32,
    pub clips: i32,
    pub automations: i32,
    pub inserts: i32,
    pub rows: i32,
    pub removed: i32, // entities of that guest the part no longer has (deleted by him since)
    pub moved_inserts: Vec<(i32, i32)>, // his insert -> where it went (the host used it meanwhile)
    pub row_shift: i32,     // his rows moved down by that much (the host used them meanwhile)
    pub guest: String,
    pub ok: bool,
    pub error: String,
}

fn add_clips(
    host: &mut Song,
    list: &[Clip],
    host_arrangement: i32,
    pattern_map: &[i32],
    channel_map: &[i32],
    automation_map: &[i32],
    row_shift: i32,
    who: &SessionParticipant,
    report: &mut MergeReport,
) {
    let row_of = |r: i32| if who.owns_row(r) { r + row_shift } else { r };
    let on_playlist = host_arrangement == host.current_arrangement
        || host_arrangement < 0
        || host_arrangement as usize >= host.arrangements.len();
    let target: &mut Vec<Clip> = if on_playlist {
        host.playlist.edit()
    } else {
        host.arrangements[host_arrangement as usize].clips.edit()
    };
    for c in list {
        let mut c = c.clone();
        if c.kind == ClipKind::Pattern {
            c.pattern = mapped(pattern_map, c.pattern);
        } else if c.kind == ClipKind::Audio {
            c.channel = mapped(channel_map, c.channel);
        } else {
            c.automation = mapped(automation_map, c.automation);
        }
        if (c.kind == ClipKind::Pattern && c.pattern < 0)
            || (c.kind == ClipKind::Audio && c.channel < 0)
            || (c.kind == ClipKind::Automation && c.automation < 0)
        {
            continue;
        }
        c.track = row_of(c.track);
        c.crossfade_in = 0;
        c.crossfade_out = 0;
        target.push(c);
        report.clips += 1;
    }
}

/// Brings participant `tag`'s part into the host's project as his area: his channels, patterns, notes
/// slices, automations and clips replace what an earlier merge of his left (by uid; nothing of another
/// participant is changed), his reserved inserts and rows are written (moved elsewhere if the host used
/// them meanwhile), his colour goes on what has none.
pub fn merge(host: &mut Song, part: &Song, tag: u32) -> MergeReport {
    let mut report = MergeReport::default();
    if tag == session::HOST_TAG || tag == 0 {
        report.error = "a part of the host's own".to_string();
        return report;
    }
    if !host.project_id.is_empty() && !part.project_id.is_empty() && host.project_id != part.project_id {
        report.error = "the part belongs to another project".to_string();
        return report;
    }

    // Who: the host's record (his ranges as the host gave them), else the part's; the part's name/colour win.
    let mut who = part.session.find(tag).cloned().unwrap_or_default();
    if let Some(p) = host.session.find(tag).cloned() {
        let (colour, name) = (who.colour, who.name.clone());
        who = p;
        if !name.is_empty() {
            who.name = name;
        }
        if colour != 0 {
            who.colour = colour;
        }
    }
    who.tag = tag;
    report.guest = who.name.clone();
    let is_theirs = |uid: u64| is_mine(tag, uid);

    // 1. What an earlier merge of his left and the part no longer has (he deleted it since).
    {
        let mut in_part: HashMap<u64, ()> = HashMap::new();
        for c in part.channels.iter() {
            if is_theirs(c.uid) {
                in_part.insert(c.uid, ());
            }
        }
        for i in (0..host.channels.size() as i32).rev() {
            let uid = host.channels[i as usize].uid;
            if is_theirs(uid) && !in_part.contains_key(&uid) {
                host.remove_channel(i);
                report.removed += 1;
            }
        }
    }
    {
        let mut in_part: HashMap<u64, ()> = HashMap::new();
        for a in part.automations.iter() {
            if a.uid != 0 {
                in_part.insert(a.uid, ());
            }
        }
        for i in (0..host.automations.size() as i32).rev() {
            let a = host.automations[i as usize].clone();
            if in_part.contains_key(&a.uid) {
                continue;
            }
            if is_theirs(a.uid) || target_is_theirs(host, &a.target, tag, Some(&who)) {
                host.remove_automation(i);
                report.removed += 1;
            }
        }
    }
    host.for_each_clip_list(|list| {
        list.retain(|c| !is_theirs(c.uid));
    });

    // 2. Channels (his replace their counterparts by uid; stubs find theirs).
    let mut channel_map = vec![-1; part.channels.size()];
    {
        let by_uid = index_by_uid(host.channels.as_slice(), |c| c.uid);
        for i in 0..part.channels.size() {
            let c = part.channels[i].clone();
            let found = by_uid.get(&c.uid).copied();
            if is_theirs(c.uid) {
                if let Some(h) = found {
                    channel_map[i] = h;
                    host.channels.edit()[h as usize] = c;
                } else {
                    channel_map[i] = host.channels.size() as i32;
                    host.channels.push(c);
                }
                report.channels += 1;
            } else if let Some(h) = found {
                channel_map[i] = h;
            }
        }
    }

    // 3. Inserts of his range: written where they are, or moved to a free insert when the host routed one
    // of his own channels into it meanwhile.
    let mut insert_map: BTreeMap<i32, i32> = BTreeMap::new();
    if who.insert_count > 0 {
        let host_uses = |host: &Song, t: i32| host.channels.iter().any(|c| c.mixer_track == t && !is_theirs(c.uid));
        for t in who.insert_first.max(1)..who.insert_first + who.insert_count {
            if t as usize >= part.mixer.size() {
                break;
            }
            let part_uses = part.insert_in_use(t)
                || part.channels.iter().any(|c| c.mixer_track == t && is_theirs(c.uid));
            if !part_uses {
                continue;
            }
            let mut target = t;
            if (t as usize) < host.mixer.size() && host_uses(host, t) {
                // The host's own claim skips reserved ranges, so this is a channel he routed there by hand.
                let saved_me = host.session.me;
                host.session.me = session::HOST_TAG;
                target = host.claim_free_insert();
                host.session.me = saved_me;
                if target <= 0 {
                    continue;
                }
                report.moved_inserts.push((t, target));
            }
            insert_map.insert(t, target);
        }
    }
    for (&from, &to) in &insert_map {
        while (host.mixer.size() as i32) <= to && (host.mixer.size() as i32) < MAX_MIXER_TRACKS {
            let name = format!("Insert {}", host.mixer.size());
            host.mixer.push(MixerTrack { name, ..Default::default() });
        }
        if to as usize >= host.mixer.size() {
            continue;
        }
        let mut track = part.mixer[from as usize].clone();
        if track.name == format!("Insert {from}") {
            track.name = format!("Insert {to}");
        }
        if track.colour == 0 {
            track.colour = who.colour;
        }
        host.mixer.edit()[to as usize] = track;
        report.inserts += 1;
    }

    // 4. Patterns: his headers, the others found by uid (a host pattern deleted since that has his notes
    // comes back as a pattern of his).
    let mut pattern_map = vec![-1; part.patterns.len()];
    {
        let host_by_uid = index_by_uid(&host.patterns, |p| p.uid);
        for (i, p) in part.patterns.iter().enumerate() {
            let found = host_by_uid.get(&p.uid).copied();
            let fresh_header = |fresh: &mut Pattern| {
                fresh.name = p.name.clone();
                fresh.length_ticks = p.length_ticks;
                fresh.colour = p.colour;
                fresh.loop_on = p.loop_on;
                fresh.loop_mode = p.loop_mode;
                fresh.draft_length = p.draft_length;
            };
            if let Some(h) = found {
                pattern_map[i] = h;
                if is_theirs(p.uid) {
                    fresh_header(&mut host.patterns[h as usize]);
                    report.patterns += 1;
                }
            } else if is_theirs(p.uid) || !p.notes.is_empty() {
                let mut fresh = Pattern::default();
                fresh_header(&mut fresh);
                fresh.uid = p.uid;
                pattern_map[i] = host.patterns.len() as i32;
                host.patterns.push(fresh);
                report.patterns += 1;
            }
        }
    }

    // Channel group indices of his channels (by name) and the references between his channels / to inserts.
    for i in 0..part.channels.size() {
        let h = channel_map[i];
        if h < 0 || !is_theirs(part.channels[i].uid) {
            continue;
        }
        let group_name = {
            let c = &host.channels[h as usize];
            if c.group >= 0 && (c.group as usize) < part.channel_groups.len() {
                Some(part.channel_groups[c.group as usize].clone())
            } else {
                None
            }
        };
        let c = &mut host.channels.edit()[h as usize];
        c.group = match &group_name {
            Some(name) => {
                let host_groups = &mut host.channel_groups;
                match host_groups.iter().position(|g| g == name) {
                    Some(pos) => pos as i32,
                    None => {
                        host_groups.push(name.clone());
                        (host_groups.len() - 1) as i32
                    }
                }
            }
            None => -1,
        };
        if let Some(to) = insert_map.get(&c.mixer_track) {
            c.mixer_track = *to;
        }
        if c.mixer_track as usize >= host.mixer.size() {
            c.mixer_track = 0;
        }
        let children = c.layer.children.clone();
        c.layer.children = children.iter().filter_map(|&child| {
            let m = mapped(&channel_map, child);
            if m >= 0 { Some(m) } else { None }
        }).collect();
        if c.colour == 0 {
            c.colour = who.colour;
        }
    }
    // Sends / side-chains of his inserts that point at other inserts of his range.
    for (&_from, &to) in &insert_map {
        let mut view = Song::default();
        view.mixer.push(host.mixer[to as usize].clone());
        refs::for_each_insert_ref(&mut view, |t| {
            if let Some(mapped_to) = insert_map.get(t) {
                *t = *mapped_to;
            }
        });
        let track = view.mixer[0].clone();
        host.mixer.edit()[to as usize] = track;
    }

    // 5. Notes slices: his channels' notes everywhere are replaced by the part's.
    let theirs_channel: Vec<bool> = host.channels.iter().map(|c| is_theirs(c.uid)).collect();
    let tags = channel_tags(host);
    let theirs = |c: i32| c >= 0 && (c as usize) < theirs_channel.len() && theirs_channel[c as usize];
    for p in &mut host.patterns {
        p.notes.edit().retain(|n| !theirs(n.channel));
        p.channel_loops.retain(|l| !theirs(l.channel));
        p.events.retain(|lane| !target_is_theirs_tags(&tags, &lane.target, tag, Some(&who)));
    }
    for (i, src) in part.patterns.iter().enumerate() {
        let h = pattern_map[i];
        if h < 0 {
            continue;
        }
        for n in src.notes.iter() {
            let mut n = n.clone();
            n.channel = mapped(&channel_map, n.channel);
            if n.channel >= 0 && theirs(n.channel) {
                host.patterns[h as usize].notes.push(n);
                report.notes += 1;
            }
        }
        for l in &src.channel_loops {
            let mut l = *l;
            l.channel = mapped(&channel_map, l.channel);
            if l.channel >= 0 && theirs(l.channel) {
                host.patterns[h as usize].channel_loops.push(l);
            }
        }
        for lane in &src.events {
            let mut lane = lane.clone();
            remap_target(&mut lane.target, &channel_map, &insert_map);
            if lane.target.kind != AutomationTargetKind::None {
                host.patterns[h as usize].events.push(lane);
            }
        }
        host.patterns[h as usize].sort_notes();
    }

    // 6. Automations.
    let mut automation_map = vec![-1; part.automations.size()];
    {
        let by_uid = index_by_uid(host.automations.as_slice(), |a| a.uid);
        for i in 0..part.automations.size() {
            let mut a = part.automations[i].clone();
            remap_target(&mut a.target, &channel_map, &insert_map);
            a.source.channel = if a.source.channel >= 0 { mapped(&channel_map, a.source.channel) } else { -1 };
            if let Some(to) = insert_map.get(&a.source.track) {
                a.source.track = *to;
            }
            if let Some(h) = by_uid.get(&a.uid).copied() {
                automation_map[i] = h;
                host.automations.edit()[h as usize] = a;
            } else {
                automation_map[i] = host.automations.size() as i32;
                host.automations.push(a);
            }
            report.automations += 1;
        }
    }

    // 7. Clips, row by row: his reserved rows move down past the host's when the host put clips there meanwhile.
    {
        let mut host_on_his_rows = false;
        for_each_clip_list_ref(host, |list| {
            for c in list {
                if who.owns_row(c.track) && !is_theirs(c.uid) {
                    host_on_his_rows = true;
                }
            }
        });
        if host_on_his_rows {
            let mut last = -1;
            for_each_clip_list_ref(host, |list| {
                for c in list {
                    last = last.max(c.track);
                }
            });
            report.row_shift = last + 1 - who.row_first;
        }
    }
    let mut arrangement_map = vec![host.current_arrangement; part.arrangements.len()];
    {
        let by_uid = index_by_uid(&host.arrangements, |a| a.uid);
        for (i, a) in part.arrangements.iter().enumerate() {
            if let Some(h) = by_uid.get(&a.uid).copied() {
                arrangement_map[i] = h;
            }
        }
    }
    for (i, a) in part.arrangements.iter().enumerate() {
        if i as i32 != part.current_arrangement {
            let host_i = arrangement_map[i];
            add_clips(host, a.clips.as_slice(), host_i, &pattern_map, &channel_map, &automation_map, report.row_shift, &who, &mut report);
        }
    }
    let current_host = if part.current_arrangement >= 0 && (part.current_arrangement as usize) < arrangement_map.len() {
        arrangement_map[part.current_arrangement as usize]
    } else {
        host.current_arrangement
    };
    add_clips(host, part.playlist.as_slice(), current_host, &pattern_map, &channel_map, &automation_map, report.row_shift, &who, &mut report);
    host.playlist.edit().sort_by_key(|c| c.start);

    // 8. His rows' headers (a name and his colour on the first one he uses).
    if who.row_count > 0 {
        let mut used = vec![false; who.row_count as usize];
        for_each_clip_list_ref(host, |list| {
            for c in list {
                if is_theirs(c.uid) {
                    let r = c.track - report.row_shift - who.row_first;
                    if r >= 0 && r < who.row_count {
                        used[r as usize] = true;
                    }
                }
            }
        });
        let mut first = true;
        for r in 0..who.row_count {
            let from = who.row_first + r;
            let to = from + report.row_shift;
            let mut header = if from >= 0 && (from as usize) < part.playlist_tracks.len() {
                part.playlist_tracks[from as usize].clone()
            } else {
                PlaylistTrack::default()
            };
            if !used[r as usize] && header.name.is_empty() {
                continue;
            }
            if (host.playlist_tracks.len() as i32) <= to {
                host.playlist_tracks.resize((to + 1) as usize, PlaylistTrack::default());
            }
            header.channel = if header.channel >= 0 { mapped(&channel_map, header.channel) } else { -1 };
            if let Some(mapped_to) = insert_map.get(&header.mixer_track) {
                header.mixer_track = *mapped_to;
            }
            if header.colour == 0 {
                header.colour = who.colour;
            }
            if first && header.name.is_empty() {
                header.name = who.name.clone();
            }
            header.grouped = !first;
            first = false;
            host.playlist_tracks[to as usize] = header;
            report.rows += 1;
        }
    }

    // 9. Controller links and initial values of his targets.
    let tags = channel_tags(host);
    host.midi_links.retain(|l| !target_is_theirs_tags(&tags, &l.target, tag, Some(&who)));
    host.initial_values.retain(|v| !target_is_theirs_tags(&tags, &v.target, tag, Some(&who)));
    for l in &part.midi_links {
        let mut l = l.clone();
        remap_target(&mut l.target, &channel_map, &insert_map);
        if l.target.kind != AutomationTargetKind::None {
            host.midi_links.push(l);
        }
    }
    for v in &part.initial_values {
        let mut v = *v;
        remap_target(&mut v.target, &channel_map, &insert_map);
        if v.target.kind != AutomationTargetKind::None {
            host.initial_values.push(v);
        }
    }

    // 10. The participant's record (his name / colour as he sent them).
    if let Some(p) = host.session.find_mut(tag) {
        p.name = who.name.clone();
        p.colour = who.colour;
    } else if (host.session.participants.len() as i32) < session::MAX_PARTICIPANTS {
        host.session.participants.push(who);
    }

    lynx_core::song::session_ids::normalize(host);
    report.ok = true;
    report
}

/// After "Send my part back" when the host did not allow a full copy: the guest's copy reduced to his
/// own part, still a project that opens and plays (other people's channels, patterns without his notes,
/// clips, automations, inserts and rows are gone).
pub fn keep_only_part(guest: &Song) -> Song {
    let mut out = guest.clone();
    let me = guest.session.me;
    let who = guest.session.self_participant().cloned();
    let mine = |uid: u64| is_mine(me, uid);

    for i in (0..out.channels.size() as i32).rev() {
        if !mine(out.channels[i as usize].uid) {
            out.remove_channel(i);
        }
    }
    for i in (0..out.automations.size() as i32).rev() {
        let a = out.automations[i as usize].clone();
        let theirs = target_is_theirs(&out, &a.target, me, who.as_ref());
        if !theirs && !mine(a.uid) {
            out.remove_automation(i);
        } else if !theirs {
            out.automations.edit()[i as usize].target = AutomationTarget::default();
        }
    }
    out.for_each_clip_list(|list| {
        list.retain(|c| mine(c.uid));
    });
    for i in (0..out.patterns.len() as i32).rev() {
        let tags = channel_tags(&out);
        out.patterns[i as usize]
            .events
            .retain(|lane| !target_is_theirs_tags(&tags, &lane.target, me, who.as_ref()));
        let mut used = false;
        for_each_clip_list_ref(&out, |list| {
            for c in list {
                used = used || (c.kind == ClipKind::Pattern && c.pattern == i);
            }
        });
        if !mine(out.patterns[i as usize].uid) && out.patterns[i as usize].notes.is_empty() && !used {
            out.remove_pattern(i);
        }
    }
    for t in 1..out.mixer.size() as i32 {
        if who.as_ref().map(|w| !w.owns_insert(t)).unwrap_or(true) {
            let routed = out.channels.iter().any(|c| c.mixer_track == t);
            if routed {
                out.mixer.edit()[t as usize].effects.clear();
                out.mixer.edit()[t as usize].stand_ins.clear();
            } else {
                let mut m = MixerTrack::default();
                m.name = format!("Insert {t}");
                out.mixer.edit()[t as usize] = m;
            }
        }
    }
    if !out.mixer.is_empty() {
        out.mixer.edit()[0].effects.clear();
        out.mixer.edit()[0].stand_ins.clear();
    }
    for r in 0..out.playlist_tracks.len() as i32 {
        if who.as_ref().map(|w| !w.owns_row(r)).unwrap_or(true) {
            out.playlist_tracks[r as usize] = PlaylistTrack::default();
        }
    }
    let tags = channel_tags(&out);
    out.midi_links.retain(|l| target_is_theirs_tags(&tags, &l.target, me, who.as_ref()));
    out.initial_values.retain(|v| target_is_theirs_tags(&tags, &v.target, me, who.as_ref()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{Automation, AutomationTarget};
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::note::Note;
    use lynx_core::song::session_ids;

    fn channel(name: &str, insert: i32) -> ChannelDef {
        ChannelDef { name: name.to_string(), instrument: InstrumentKind::Synth, mixer_track: insert, ..Default::default() }
    }

    fn note(channel: i32, start: i64, length: i64, key: i32) -> Note {
        Note { channel, start, length, key, ..Default::default() }
    }

    // session168aHostSong: two channels, two patterns, three clips, insert 1 used
    fn host_song() -> Song {
        let mut s = Song::make_default();
        s.channels.clear();
        s.patterns.clear();
        s.playlist.clear();
        s.channels.push(channel("Kick", 1));
        s.channels.push(channel("Bass", 2));
        let mut beat = Pattern::default();
        beat.name = "Beat".to_string();
        beat.notes.push(note(0, 0, 240, 36));
        beat.notes.push(note(1, 960, 480, 40));
        s.patterns.push(beat);
        let mut fill = Pattern::default();
        fill.name = "Fill".to_string();
        fill.notes.push(note(0, 0, 240, 38));
        s.patterns.push(fill);
        for i in 0..2 {
            let mut c = Clip::default();
            c.pattern = i;
            c.track = 0;
            c.start = i as i64 * 3840;
            c.length = 3840;
            s.playlist.push(c);
        }
        s.mixer.edit()[1].name = "Kick bus".to_string();
        session_ids::normalize(&mut s);
        s
    }

    // session168a_invite_ranges_and_limit
    #[test]
    fn session168a_invite_ranges_and_limit() {
        let mut s = host_song();
        s.mixer.edit()[5].name = "FX".to_string(); // insert 5 in use
        let ana = invite(&mut s, "Carlos", "Ana", 0xFF3366FF, false, session::MAX_PARTICIPANTS).expect("Ana invited");
        let p = &s.session.participants[ana];
        assert_eq!(p.tag, 2);
        assert_eq!(p.insert_first, 6);
        assert_eq!(p.insert_count, session::INSERTS_PER_GUEST);
        assert_eq!(p.row_first, 1);
        assert_eq!(p.row_count, session::ROWS_PER_GUEST);
        assert!(!p.keep_full);
        assert_eq!(s.session.participants.len(), 2);
        assert_eq!(s.session.participants[0].name, "Carlos");

        // The same friend again: his record (and ranges) are reused, the keep choice updated.
        let again = invite(&mut s, "Carlos", "ana", 0, true, session::MAX_PARTICIPANTS).expect("Ana again");
        assert_eq!(again, ana);
        let p = &s.session.participants[again];
        assert_eq!(p.tag, 2);
        assert_eq!(p.insert_first, 6);
        assert!(p.keep_full);
        assert_eq!(p.colour, 0xFF3366FF); // (colour 0 keeps the old one)

        let pedro = invite(&mut s, "Carlos", "Pedro", 0, false, session::MAX_PARTICIPANTS).expect("Pedro invited");
        let p = &s.session.participants[pedro];
        assert_eq!(p.tag, 3);
        assert_eq!(p.insert_first, 26);
        assert_eq!(p.row_first, 17);
        assert!(invite(&mut s, "Carlos", "Bia", 0, false, session::MAX_PARTICIPANTS).is_some());
        assert!(invite(&mut s, "Carlos", "Duda", 0, false, session::MAX_PARTICIPANTS).is_none()); // 4 at most

        // The host's own new channels skip the inserts reserved for his guests.
        let mut host = s.clone();
        for t in 1..host.mixer.size() {
            if !host.insert_in_use(t as i32) {
                host.mixer.edit()[t].name = format!("taken {t}"); // every existing insert used
            }
        }
        let free = host.claim_free_insert();
        assert!(free > 0 && !host.session.reserved_for_other(true, free));
        let guest = guest_copy(&s, 3);
        assert_eq!(guest.clone().claim_free_insert(), 26);
    }

    // session168a_part_round_trip_merges_without_clobbering (the pure-logic half; the stand-in rendering
    // tests of the same file need the engine and are not here)
    #[test]
    fn session168a_part_round_trip_merges_without_clobbering() {
        let mut host = host_song();
        let ana = invite(&mut host, "Carlos", "Ana", 0xFF3366FF, false, session::MAX_PARTICIPANTS).expect("Ana invited");
        let (ana_tag, ana_inserts, ana_rows) = {
            let p = &host.session.participants[ana];
            (p.tag, p.insert_first, p.row_first)
        };
        let mut guest = guest_copy(&host, ana_tag);

        // Ana's work: a channel on her insert, notes in the host's "Beat" pattern, a pattern of her own on
        // her row, an automation of her channel's volume with its clip. A change she must not be able to
        // push: the host's Kick volume, and a host note she deletes.
        guest.channels.push(channel("Guitar", 0));
        let guitar_insert = guest.claim_free_insert();
        let guest_last = guest.channels.size() - 1;
        guest.channels.edit()[guest_last].mixer_track = guitar_insert;
        session_ids::normalize(&mut guest);
        let guitar = guest.channels.size() as i32 - 1;
        assert_eq!(guest.channels[guitar as usize].mixer_track, ana_inserts);
        guest.mixer.edit()[ana_inserts as usize].name = "Guitar FX".to_string();
        guest.mixer.edit()[ana_inserts as usize].volume = 0.5;
        guest.patterns[0].notes.push(note(guitar, 1920, 960, 64));
        guest.patterns[0].sort_notes();
        let mut solo = Pattern::default();
        solo.name = "Solo".to_string();
        solo.notes.push(note(guitar, 0, 3840, 67));
        guest.patterns.push(solo);
        session_ids::normalize(&mut guest);
        let mut solo_clip = Clip::default();
        solo_clip.pattern = 2;
        solo_clip.track = ana_rows;
        solo_clip.start = 3840;
        solo_clip.length = 3840;
        guest.playlist.push(solo_clip);
        let mut fade = Automation::default();
        fade.name = "Guitar volume".to_string();
        fade.target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: guitar, ..Default::default() };
        fade.points.push(lynx_core::song::automation::AutomationPoint { tick: 0, value: 0.2, tension: 0.0, mode: 0 });
        fade.points.push(lynx_core::song::automation::AutomationPoint { tick: 3840, value: 0.9, tension: 0.0, mode: 0 });
        guest.automations.push(fade);
        let mut fade_clip = Clip::default();
        fade_clip.kind = ClipKind::Automation;
        fade_clip.automation = 0;
        fade_clip.track = ana_rows + 1;
        fade_clip.length = 3840;
        guest.playlist.push(fade_clip);
        guest.channels.edit()[0].volume = 0.1; // the host's Kick: not hers
        guest.patterns[0].notes.edit().remove(0); // a host note deleted by her: not hers either
        session_ids::normalize(&mut guest);

        // meanwhile the host keeps working: a new channel and a note in "Beat"
        host.channels.push(channel("Hat", 0));
        let hat_insert = host.claim_free_insert(); // (skips Ana's reserved inserts)
        let host_last = host.channels.size() - 1;
        host.channels.edit()[host_last].mixer_track = hat_insert;
        assert!(!host.session.reserved_for_other(true, hat_insert));
        host.patterns[0].notes.push(note(2, 480, 120, 42));
        host.patterns[0].sort_notes();
        session_ids::normalize(&mut host);
        let host_kick_volume = host.channels[0].volume;
        let host_beat_notes = host.patterns[0].notes.size();

        let part = extract(&guest, ana_tag);
        // the part holds only her things (+ stubs of the host's patterns her clips/notes refer to)
        let hers = part.channels.iter().filter(|c| session_ids::tag_of(c.uid) == ana_tag).count();
        assert_eq!(hers, 1);
        assert_eq!(part.mixer[ana_inserts as usize].name, "Guitar FX");
        assert_ne!(part.mixer[1].name, "Kick bus");

        let mut merged = host.clone();
        let report = merge(&mut merged, &part, ana_tag);
        assert!(report.ok, "merge failed: {}", report.error);
        assert_eq!(report.channels, 1);
        assert_eq!(report.notes, 2);
        assert_eq!(report.clips, 2);
        assert_eq!(report.automations, 1);
        assert_eq!(merged.channels.size(), 4);
        let g = &merged.channels[merged.channels.size() - 1];
        assert_eq!(g.name, "Guitar");
        assert_eq!(session_ids::tag_of(g.uid), ana_tag);
        assert_eq!(g.colour, 0xFF3366FF);
        assert_eq!(g.mixer_track, ana_inserts);
        assert_eq!(merged.mixer[ana_inserts as usize].name, "Guitar FX");
        assert_eq!(merged.mixer[ana_inserts as usize].volume, 0.5f32);
        // the host's things as the HOST left them (Kick's volume, the note she deleted, his Hat note)
        assert_eq!(merged.channels[0].volume, host_kick_volume);
        assert_eq!(merged.patterns[0].notes.size(), host_beat_notes + 1);
        assert!(merged.patterns[0].notes.iter().any(|n| n.channel == 3 && n.key == 64));
        assert!(merged.patterns[0].notes.iter().any(|n| n.channel == 2 && n.key == 42));
        assert_eq!(merged.patterns.len(), 3);
        assert_eq!(merged.patterns[2].name, "Solo");
        assert_eq!(merged.patterns[2].notes.size(), 1);
        assert_eq!(merged.patterns[2].notes[0].channel, 3);
        assert_eq!(merged.automations.size(), 1);
        assert_eq!(merged.automations[0].target.index, 3);
        let mut on_her_rows = 0;
        for c in merged.playlist.iter() {
            if c.track >= ana_rows {
                on_her_rows += 1;
                assert!(
                    (c.kind == ClipKind::Pattern && c.pattern == 2)
                        || (c.kind == ClipKind::Automation && c.automation == 0)
                );
            }
        }
        assert_eq!(on_her_rows, 2);
        assert!(merged.playlist_tracks.len() as i32 > ana_rows);
        assert_eq!(merged.playlist_tracks[ana_rows as usize].name, "Ana");
        assert_eq!(merged.playlist_tracks[ana_rows as usize].colour, 0xFF3366FF);

        // merging the same part again changes nothing (her area is replaced, not added twice)
        let mut twice = merged.clone();
        merge(&mut twice, &part, ana_tag);
        assert_eq!(twice.channels, merged.channels);
        assert_eq!(twice.playlist.size(), merged.playlist.size());
        assert_eq!(twice.automations.size(), merged.automations.size());
        assert_eq!(twice.patterns[0].notes.size(), merged.patterns[0].notes.size());
        assert_eq!(twice.patterns.len(), merged.patterns.len());

        // she deletes her automation and changes her solo; the next part replaces what the first left
        let mut guest2 = guest.clone();
        guest2.remove_automation(0);
        guest2.patterns[2].notes.edit()[0].key = 69;
        let r2 = merge(&mut merged, &extract(&guest2, ana_tag), ana_tag);
        assert!(r2.ok && merged.automations.is_empty() && merged.patterns[2].notes[0].key == 69 && merged.channels.size() == 4);

        // a part of another project is refused
        let mut stranger = part.clone();
        stranger.project_id = session_ids::new_project_id();
        let mut copy = merged.clone();
        assert!(!merge(&mut copy, &stranger, ana_tag).ok);
        // and the host's own tag is refused outright
        assert!(!merge(&mut copy, &part, session::HOST_TAG).ok);

        // the host routed one of his own channels into her reserved insert by hand: hers moves to a free insert
        let mut busy = host.clone();
        busy.channels.edit()[1].mixer_track = ana_inserts;
        let r3 = merge(&mut busy, &part, ana_tag);
        assert!(r3.ok && r3.moved_inserts.len() == 1 && r3.moved_inserts[0].0 == ana_inserts);
        assert_eq!(busy.channels[busy.channels.size() - 1].mixer_track, r3.moved_inserts[0].1);
        assert_eq!(busy.channels[1].mixer_track, ana_inserts);
        assert_eq!(busy.mixer[r3.moved_inserts[0].1 as usize].name, "Guitar FX");

        // ... and clips the host put on her rows push hers down
        let mut rows = host.clone();
        let mut intruder = Clip::default();
        intruder.pattern = 0;
        intruder.track = ana_rows;
        intruder.length = 960;
        rows.playlist.push(intruder);
        session_ids::normalize(&mut rows);
        let r4 = merge(&mut rows, &part, ana_tag);
        assert!(r4.ok && r4.row_shift > 0);
        for c in rows.playlist.iter() {
            if session_ids::tag_of(c.uid) == ana_tag {
                assert!(c.track >= ana_rows + r4.row_shift);
            }
        }

        // the guest keeps only her part: her channel, her pattern and her notes, nothing of the host's
        let own = keep_only_part(&guest);
        assert_eq!(own.channels.size(), 1);
        assert_eq!(own.channels[0].name, "Guitar");
        assert_eq!(owner_of_channel(&own.channels[0]), ana_tag);
        for p in &own.patterns {
            for n in p.notes.iter() {
                assert_eq!(n.channel, 0);
            }
        }
        for c in own.playlist.iter() {
            assert_eq!(session_ids::tag_of(c.uid), ana_tag);
        }
        assert_eq!(own.mixer[1].name, "Insert 1");
        assert_eq!(own.mixer[ana_inserts as usize].name, "Guitar FX");
    }
}
