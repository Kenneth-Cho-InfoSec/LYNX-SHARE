//! Port of `src/core/RackAutomation.h`: FL's automation clip channels as rows among the Channel Rack's channel rows.

use lynx_core::song::automation::Automation;
use lynx_core::song::Song;

use super::filter;

/// FL's built-in filter group of the automation clip channels.
pub const GROUP_NAME: &str = "Automation clips";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub automation: i32,
    /// The row sits above channel row `gap` (channels.size(): after the last channel).
    pub gap: i32,
}

/// The gap of automation `a`'s row (-1 and anything past the end: after the last channel).
pub fn gap_of(song: &Song, a: &Automation) -> i32 {
    let count = song.channels.size() as i32;
    if a.rack_slot < 0 || a.rack_slot > count { count } else { a.rack_slot }
}

/// The automations that are FL automation clips, so they get a row.
pub fn clip_flags(song: &Song) -> Vec<bool> {
    let mut flags = vec![true; song.automations.size()];
    for (i, a) in song.automations.iter().enumerate() {
        if a.is_live() || a.tempo_markers || a.points.is_empty() {
            flags[i] = false;
        }
    }
    for t in &song.playlist_tracks {
        for l in &t.lanes {
            if l.automation >= 0 && (l.automation as usize) < flags.len() {
                flags[l.automation as usize] = false;
            }
        }
    }
    flags
}

pub fn listed(song: &Song, automation: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.size() {
        return false;
    }
    clip_flags(song)[automation as usize]
}

/// The automation rows in the rack's order: by gap, then in the automations' order.
pub fn rows(song: &Song) -> Vec<Row> {
    let flags = clip_flags(song);
    let mut out: Vec<Row> = (0..song.automations.size())
        .filter(|&i| flags[i])
        .map(|i| Row { automation: i as i32, gap: gap_of(song, &song.automations[i]) })
        .collect();
    out.sort_by_key(|r| r.gap); // stable
    out
}

/// `before[k]` = how many of `rows` sit above channel row `k` (`k` = channels.size(): the "add channel" row).
pub fn rows_before(song: &Song, rows: &[Row]) -> Vec<i32> {
    let mut before = vec![0; song.channels.size() + 1];
    for r in rows {
        if r.gap >= 0 && (r.gap as usize) < before.len() {
            before[r.gap as usize] += 1;
        }
    }
    for k in 1..before.len() {
        before[k] += before[k - 1];
    }
    before
}

/// The whole rack top to bottom: channel rows and automation rows interleaved (the "add channel" row not included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub automation: bool,
    pub index: i32,
}

pub fn order(song: &Song) -> Vec<Entry> {
    let mut out = Vec::new();
    let list = rows(song);
    let mut next = 0;
    for c in 0..=song.channels.size() as i32 {
        while next < list.len() && list[next].gap == c {
            out.push(Entry { automation: true, index: list[next].automation });
            next += 1;
        }
        if c < song.channels.size() as i32 {
            out.push(Entry { automation: false, index: c });
        }
    }
    out
}

/// Whether the rack shows the automation rows under its filter.
pub fn shown_under(song: &Song, filter: i32) -> bool {
    if filter == filter::ALL {
        return true;
    }
    filter >= 0
        && (filter as usize) < song.channel_groups.len()
        && song.channel_groups[filter as usize] == GROUP_NAME
}

/// `count` channels were inserted at row `index`: the rows at or below it move down with the channels there.
pub fn channels_inserted(song: &mut Song, index: i32, count: i32) {
    for a in song.automations.edit().iter_mut() {
        if a.rack_slot >= index {
            a.rack_slot += count;
        }
    }
}

/// Moves automation `automation`'s row past the channel row above (delta < 0) or below it; false at the top / bottom.
pub fn move_row(song: &mut Song, automation: i32, delta: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.size() || delta == 0 {
        return false;
    }
    let count = song.channels.size() as i32;
    let a = &mut song.automations[automation as usize];
    let from = if a.rack_slot < 0 || a.rack_slot > count { count } else { a.rack_slot };
    let to = (from + if delta < 0 { -1 } else { 1 }).clamp(0, count);
    if to == from {
        return false;
    }
    a.rack_slot = to;
    true
}

/// The selected channels moved one row pass an automation row next to them: that row goes to the block's other side
/// and the channels keep their rows. Returns the automation and its new rackSlot, (-1, 0) when there is none.
pub fn pass_for(song: &Song, selection: &[i32], delta: i32) -> (i32, i32) {
    let mut selection = selection.to_vec();
    selection.sort_unstable();
    selection.dedup();
    let count = song.channels.size() as i32;
    if selection.is_empty()
        || delta == 0
        || selection[0] < 0
        || selection[selection.len() - 1] >= count
        || selection[selection.len() - 1] - selection[0] + 1 != selection.len() as i32
    {
        return (-1, 0);
    }
    let first = selection[0];
    let last = selection[selection.len() - 1];
    let list = rows(song);
    if delta < 0 {
        for r in list.iter().rev() {
            if r.gap == first {
                return (r.automation, last + 1);
            }
        }
    } else {
        for r in &list {
            if r.gap == last + 1 {
                return (r.automation, first);
            }
        }
    }
    (-1, 0)
}

pub fn pass_row(song: &mut Song, selection: &[i32], delta: i32) -> bool {
    let (automation, slot) = pass_for(song, selection, delta);
    if automation < 0 {
        return false;
    }
    song.automations[automation as usize].rack_slot = slot;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::rackops::{clone_channel, insert_channel, move_channels};
    use lynx_core::song::ChannelDef;

    fn clip(name: &str, slot: i32) -> Automation {
        let mut a = Automation::default();
        a.name = name.into();
        a.points = vec![Default::default(), Default::default()].into();
        a.rack_slot = slot;
        a
    }

    fn rack(channels: usize) -> Song {
        let mut s = Song::default();
        for c in 0..channels {
            s.channels.push(ChannelDef { name: ((b'A' + c as u8) as char).to_string(), ..Default::default() });
        }
        s
    }

    fn text(s: &Song) -> String {
        let mut out = String::new();
        for e in order(s) {
            if e.automation {
                out += &format!("[{}]", s.automations[e.index as usize].name);
            } else {
                out += &s.channels[e.index as usize].name;
            }
        }
        out
    }

    // tests/RackAutomation190ooTests.inc
    #[test]
    fn rackauto190oo_old_project_rows_after_the_channels() {
        let mut s = rack(3);
        assert!(rows(&s).is_empty() && rows_before(&s, &[]) == vec![0, 0, 0, 0]);
        s.automations.push(clip("x", -1));
        s.automations.push(clip("y", -1));
        assert_eq!(Automation::default().rack_slot, -1);
        assert_eq!(text(&s), "ABC[x][y]");
        assert_eq!(rows_before(&s, &rows(&s)), vec![0, 0, 0, 2]);
        s.automations[0].rack_slot = 9;
        assert_eq!(text(&s), "ABC[x][y]");
    }

    #[test]
    fn rackauto190oo_only_clips_get_rows() {
        let mut s = rack(2);
        s.automations.push(clip("clip", 1));
        let mut live = clip("peak", 1);
        live.source.track = 1;
        s.automations.push(live);
        let mut markers = clip("tempo", 1);
        markers.tempo_markers = true;
        s.automations.push(markers);
        s.automations.push(clip("lane", 1));
        s.playlist_tracks.resize(1, Default::default());
        s.playlist_tracks[0].lanes.push(Default::default());
        s.playlist_tracks[0].lanes[0].automation = 3;
        let mut empty = clip("empty", 1);
        empty.points.clear();
        s.automations.push(empty);
        assert_eq!(text(&s), "A[clip]B");
        assert!(listed(&s, 0) && !listed(&s, 1) && !listed(&s, 2) && !listed(&s, 3) && !listed(&s, 4));
    }

    #[test]
    fn rackauto190oo_rows_stay_put_while_channels_change() {
        let mut s = rack(3);
        s.automations.push(clip("x", 2));
        assert_eq!(text(&s), "AB[x]C");
        insert_channel(&mut s, 1, ChannelDef::default());
        s.channels[1].name = "N".into();
        assert_eq!(text(&s), "ANB[x]C");
        assert_eq!(s.automations[0].rack_slot, 3);
        clone_channel(&mut s, 2);
        assert_eq!(text(&s), "ANBB #2[x]C");
        s.remove_channel(0);
        assert_eq!(text(&s), "NBB #2[x]C");
        assert_eq!(s.automations[0].rack_slot, 3);
        s.remove_channel(3);
        assert_eq!(text(&s), "NBB #2[x]");
        let mut t = rack(3);
        t.automations.push(clip("x", 1));
        let mut selection = vec![2];
        assert!(move_channels(&mut t, &mut selection, -1));
        assert_eq!(text(&t), "A[x]CB");
    }

    #[test]
    fn rackauto190oo_drum_kit_split_keeps_rows_under_the_kit() {
        let mut s = rack(2); // A (the kit) B
        s.automations.push(clip("x", 1)); // A [x] B
        // the kit splits into three pads: two more channels at its place, the row goes with the channels below it
        channels_inserted(&mut s, 0, 2);
        assert_eq!(s.automations[0].rack_slot, 3);
        channels_inserted(&mut s, 5, 1); // below the row: nothing moves
        assert_eq!(s.automations[0].rack_slot, 3);
        channels_inserted(&mut s, 3, 1); // at the row: it moves down
        assert_eq!(s.automations[0].rack_slot, 4);
    }

    #[test]
    fn rackauto190oo_reorder_like_fl() {
        let mut s = rack(3);
        s.automations.push(clip("x", -1));
        assert!(move_row(&mut s, 0, -1) && text(&s) == "AB[x]C");
        assert!(move_row(&mut s, 0, -1) && move_row(&mut s, 0, -1) && text(&s) == "[x]ABC");
        assert!(!move_row(&mut s, 0, -1));
        assert!(move_row(&mut s, 0, 1) && text(&s) == "A[x]BC");
        assert!(!move_row(&mut s, 5, 1));

        assert!(pass_row(&mut s, &[1], -1) && text(&s) == "AB[x]C");
        let mut t = rack(3);
        t.automations.push(clip("x", 2));
        assert!(pass_row(&mut t, &[0, 1], 1) && text(&t) == "[x]ABC");
        assert!(pass_row(&mut t, &[1, 0], -1) && text(&t) == "AB[x]C");
        assert!(pass_row(&mut t, &[2], -1) && text(&t) == "ABC[x]");
        assert!(!pass_row(&mut t, &[0], -1));
        assert!(!pass_row(&mut t, &[0], 1));
        assert_eq!(pass_for(&t, &[0, 2], -1).0, -1);
        assert_eq!((t.channels[0].name.as_str(), t.channels[1].name.as_str(), t.channels[2].name.as_str()), ("A", "B", "C"));
    }

    #[test]
    fn rackauto190oo_deleting_a_clip_removes_its_row() {
        let mut s = rack(2);
        s.automations.push(clip("x", 1));
        s.automations.push(clip("y", 1));
        s.automations.push(clip("z", -1));
        assert_eq!(text(&s), "A[x][y]B[z]");
        s.remove_automation(1);
        assert_eq!(text(&s), "A[x]B[z]");
        assert_eq!(rows(&s), vec![Row { automation: 0, gap: 1 }, Row { automation: 1, gap: 2 }]);
    }

    #[test]
    fn rackauto190oo_filter_views() {
        let mut s = rack(1);
        s.channel_groups = vec!["Drums".into(), GROUP_NAME.into()];
        assert!(shown_under(&s, filter::ALL));
        assert!(!shown_under(&s, filter::UNSORTED) && !shown_under(&s, filter::AUDIO_CLIPS));
        assert!(!shown_under(&s, 0) && shown_under(&s, 1));
    }
}
