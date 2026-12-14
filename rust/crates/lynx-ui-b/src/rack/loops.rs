//! Port of `src/core/ChannelLoops.cpp`: FL's Channel Rack looping, loop points and "Burn to pattern".

use lynx_core::song::meter::{Meter, TICKS_PER_STEP};
use lynx_core::song::pattern::{ChannelLoop, Pattern, RackLoopMode};
use lynx_core::song::Note;

fn find_entry(pattern: &Pattern, channel: i32) -> Option<&ChannelLoop> {
    pattern.channel_loops.iter().find(|l| l.channel == channel)
}

/// FL's step channel (no note of its own length): the rack shows it as steps.
fn is_step_channel(pattern: &Pattern, channel: i32) -> bool {
    !pattern.notes.iter().any(|n| {
        n.channel == channel && (n.start % TICKS_PER_STEP != 0 || n.length > TICKS_PER_STEP || n.key != 60 || n.slide || n.porta)
    })
}

pub fn stored_setting(pattern: &Pattern, channel: i32) -> i32 {
    find_entry(pattern, channel).map(|e| e.setting).unwrap_or(ChannelLoop::DONT_LOOP)
}

pub fn has_stored_setting(pattern: &Pattern, channel: i32) -> bool {
    find_entry(pattern, channel).is_some()
}

pub fn set_setting(pattern: &mut Pattern, channel: i32, setting: i32) {
    if let Some(l) = pattern.channel_loops.iter_mut().find(|l| l.channel == channel) {
        l.setting = setting;
        return;
    }
    pattern.channel_loops.push(ChannelLoop { channel, setting });
}

/// The loop point the channel plays with: none while the pattern's looping is off.
pub fn effective_setting(pattern: &Pattern, channel: i32) -> i32 {
    if !pattern.loop_on {
        return ChannelLoop::DONT_LOOP;
    }
    if let Some(e) = find_entry(pattern, channel) {
        return e.setting;
    }
    if pattern.loop_mode == RackLoopMode::All
        || (pattern.loop_mode == RackLoopMode::Steps && is_step_channel(pattern, channel))
    {
        return ChannelLoop::NEXT_BAR;
    }
    ChannelLoop::DONT_LOOP
}

/// The last tick a channel's (not muted) notes cover: start + length - 1 of the latest one (-1: none).
pub fn last_tick(pattern: &Pattern, channel: i32) -> i64 {
    let mut last = -1;
    for n in pattern.notes.iter().filter(|n| n.channel == channel && !n.muted) {
        last = last.max(n.start + (n.length - 1).max(0));
    }
    last
}

fn boundary_after(last: i64, setting: i32, meter: Meter) -> i64 {
    let last = last.max(0);
    let unit = match setting {
        ChannelLoop::NEXT_STEP => TICKS_PER_STEP,
        ChannelLoop::NEXT_BEAT => meter.beat(),
        _ => meter.bar(),
    };
    (last / unit + 1) * unit
}

/// The loop length in ticks for `setting` (0: none), at most the pattern's length.
pub fn loop_length(pattern: &Pattern, channel: i32, setting: i32, pattern_length: i64, meter: Meter) -> i64 {
    if setting == ChannelLoop::DONT_LOOP || pattern_length <= 0 {
        return 0;
    }
    let mut length = if setting > 0 {
        setting as i64 * TICKS_PER_STEP
    } else {
        boundary_after(last_tick(pattern, channel), setting, meter)
    };
    length = length.min(pattern_length);
    if length > 0 { length } else { pattern_length }
}

/// FL's "Set to next beat" / "Set to next bar": the fixed setting (in steps) of the next beat / bar after the last
/// note.
pub fn next_boundary_steps(pattern: &Pattern, channel: i32, boundary: i32, meter: Meter) -> i32 {
    let setting = if boundary == ChannelLoop::NEXT_BAR { ChannelLoop::NEXT_BAR } else { ChannelLoop::NEXT_BEAT };
    let ticks = boundary_after(last_tick(pattern, channel), setting, meter);
    (ticks / TICKS_PER_STEP).max(1) as i32
}

/// The notes the channel plays in one pass with loop length `length`: its own notes before the loop point, then
/// repeated every `length` ticks while they start before the pattern's end.
pub fn expand_channel(pattern: &mut Pattern, channel: i32, length: i64, pattern_length: i64) {
    if length <= 0 || length >= pattern_length {
        return;
    }
    let mut kept: Vec<Note> = Vec::with_capacity(pattern.notes.size());
    let mut source: Vec<Note> = Vec::new();
    for n in pattern.notes.iter() {
        if n.channel != channel {
            kept.push(n.clone());
        } else if n.start < length {
            source.push(n.clone());
        }
    }
    for n in &source {
        kept.push(n.clone());
    }
    let mut offset = length;
    while offset < pattern_length {
        for n in &source {
            let mut n = n.clone();
            n.start += offset;
            if n.start >= pattern_length {
                continue;
            }
            n.length = n.length.min(pattern_length - n.start);
            kept.push(n);
        }
        offset += length;
    }
    *pattern.notes.edit() = kept;
    pattern.sort_notes();
}

/// What the engine plays: every looping channel of a pattern with looping on written out as notes.
pub fn expand_pattern(pattern: &mut Pattern, meter: Meter) {
    if !pattern.loop_on {
        return;
    }
    let pattern_length = pattern.effective_length(meter);
    let mut max_channel = -1;
    for n in pattern.notes.iter() {
        max_channel = max_channel.max(n.channel);
    }
    if max_channel < 0 {
        pattern.loop_on = false;
        return;
    }
    let len = max_channel as usize + 1;
    let mut last = vec![-1i64; len];
    let mut present = vec![false; len];
    let mut not_step = vec![false; len];
    for n in pattern.notes.iter() {
        if n.channel < 0 {
            continue;
        }
        let c = n.channel as usize;
        present[c] = true;
        if n.start % TICKS_PER_STEP != 0 || n.length > TICKS_PER_STEP || n.key != 60 || n.slide || n.porta {
            not_step[c] = true;
        }
        if !n.muted {
            last[c] = last[c].max(n.start + (n.length - 1).max(0));
        }
    }
    let mut lengths = vec![0i64; len];
    let mut any = false;
    for c in 0..len {
        if !present[c] {
            continue;
        }
        let setting = match find_entry(pattern, c as i32) {
            Some(entry) => entry.setting,
            None => {
                if pattern.loop_mode == RackLoopMode::All
                    || (pattern.loop_mode == RackLoopMode::Steps && !not_step[c])
                {
                    ChannelLoop::NEXT_BAR
                } else {
                    ChannelLoop::DONT_LOOP
                }
            }
        };
        let mut l = 0;
        if setting != ChannelLoop::DONT_LOOP && pattern_length > 0 {
            l = if setting > 0 {
                setting as i64 * TICKS_PER_STEP
            } else {
                boundary_after(last[c], setting, meter)
            };
            l = l.min(pattern_length);
            if l <= 0 {
                l = pattern_length;
            }
        }
        if l > 0 && l < pattern_length {
            lengths[c] = l;
            any = true;
        }
    }
    if any {
        for c in 0..len {
            if lengths[c] > 0 {
                expand_channel(pattern, c as i32, lengths[c], pattern_length);
            }
        }
        pattern.loop_on = false;
    }
}

pub fn expand_song(song: &mut lynx_core::song::Song) {
    let meter = song.meter();
    for p in &mut song.patterns {
        expand_pattern(p, meter);
    }
}

/// "Burn to pattern": the channel's repeats become real notes and its loop point is "Don't loop".
pub fn burn_channel(pattern: &mut Pattern, channel: i32, meter: Meter) -> bool {
    let setting = effective_setting(pattern, channel);
    if setting == ChannelLoop::DONT_LOOP {
        return false;
    }
    let length = loop_length(pattern, channel, setting, pattern.effective_length(meter), meter);
    if length <= 0 || length >= pattern.effective_length(meter) {
        return false;
    }
    expand_channel(pattern, channel, length, pattern.effective_length(meter));
    set_setting(pattern, channel, ChannelLoop::DONT_LOOP);
    true
}

/// "Burn all looping channels" (empty `channels`) / "Burn selected channels": how many channels were burnt.
pub fn burn_channels(pattern: &mut Pattern, channels: &[i32], meter: Meter) -> i32 {
    let list = if channels.is_empty() { looping_channels(pattern, meter) } else { channels.to_vec() };
    let mut n = 0;
    for c in list {
        if burn_channel(pattern, c, meter) {
            n += 1;
        }
    }
    n
}

pub fn looping_channels(pattern: &Pattern, meter: Meter) -> Vec<i32> {
    let mut seen = Vec::new();
    for n in pattern.notes.iter() {
        if !seen.contains(&n.channel) {
            seen.push(n.channel);
        }
    }
    seen.retain(|&c| {
        let s = effective_setting(pattern, c);
        s != ChannelLoop::DONT_LOOP && {
            let l = loop_length(pattern, c, s, pattern.effective_length(meter), meter);
            l > 0 && l < pattern.effective_length(meter)
        }
    });
    seen
}

/// The text FL's loop control shows: "..." none, "Step", "Beat", "Bar", or the steps ("12").
pub fn setting_text(setting: i32) -> String {
    match setting {
        ChannelLoop::DONT_LOOP => "...".into(),
        ChannelLoop::NEXT_STEP => "Step".into(),
        ChannelLoop::NEXT_BEAT => "Beat".into(),
        ChannelLoop::NEXT_BAR => "Bar".into(),
        n => n.to_string(),
    }
}

/// Channel indices of the loop entries after a channel was removed.
pub fn remove_channel(pattern: &mut Pattern, channel: i32) {
    pattern.channel_loops.retain(|l| l.channel != channel);
    for l in &mut pattern.channel_loops {
        if l.channel > channel {
            l.channel -= 1;
        }
    }
}

/// Channel indices of the loop entries after the channels were reordered (newIndexOf[old] = new index).
pub fn remap_channels(pattern: &mut Pattern, new_index_of: &[i32]) {
    for l in &mut pattern.channel_loops {
        if l.channel >= 0 && (l.channel as usize) < new_index_of.len() {
            l.channel = new_index_of[l.channel as usize];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::{PPQ, STEPS_PER_BEAT};

    const STEP: i64 = PPQ / STEPS_PER_BEAT as i64;
    const BEAT: i64 = PPQ;
    const BAR: i64 = 4 * PPQ;

    fn step_note(channel: i32, s: i64) -> Note {
        Note { channel, start: s * STEP, length: STEP, key: 60, ..Default::default() }
    }

    fn starts_of(p: &Pattern, channel: i32) -> Vec<i64> {
        p.notes.iter().filter(|n| n.channel == channel).map(|n| n.start).collect()
    }

    // tests/Rack165Tests.inc
    #[test]
    fn rack165_loop_lengths_follow_fl_rules() {
        let mut p = Pattern::default();
        p.length_ticks = 2 * BAR;
        p.notes = vec![step_note(0, 0), step_note(0, 4)].into();
        assert_eq!(last_tick(&p, 0), 5 * STEP - 1);
        let m = Meter { beats: 4, unit: 4 };
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_STEP, 2 * BAR, m), 5 * STEP);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BEAT, 2 * BAR, m), 2 * BEAT);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, m), BAR);
        assert_eq!(loop_length(&p, 0, 3, 2 * BAR, m), 3 * STEP);
        assert_eq!(loop_length(&p, 0, 99, 2 * BAR, m), 2 * BAR);
        assert_eq!(loop_length(&p, 0, ChannelLoop::DONT_LOOP, 2 * BAR, m), 0);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, Meter { beats: 3, unit: 4 }), 3 * BEAT);
        assert_eq!(next_boundary_steps(&p, 0, ChannelLoop::NEXT_BEAT, m), 8);
        assert_eq!(next_boundary_steps(&p, 0, ChannelLoop::NEXT_BAR, m), 16);
        let mut n = step_note(0, 20);
        n.muted = true;
        p.notes.push(n);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, m), BAR);
        assert_eq!(setting_text(ChannelLoop::DONT_LOOP), "...");
        assert_eq!(setting_text(-3), "Bar");
        assert_eq!(setting_text(12), "12");
    }

    #[test]
    fn rack165_loop_types_pick_the_channels() {
        let mut p = Pattern::default();
        p.length_ticks = 2 * BAR;
        p.notes = vec![step_note(0, 0), step_note(0, 4)].into();
        p.notes.push(Note { channel: 1, length: 2 * STEP, key: 60, ..Default::default() });
        assert_eq!(effective_setting(&p, 0), ChannelLoop::DONT_LOOP);
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Steps;
        assert_eq!(effective_setting(&p, 0), ChannelLoop::NEXT_BAR);
        assert_eq!(effective_setting(&p, 1), ChannelLoop::DONT_LOOP);
        p.loop_mode = RackLoopMode::All;
        assert_eq!(effective_setting(&p, 1), ChannelLoop::NEXT_BAR);
        p.loop_mode = RackLoopMode::Advanced;
        assert_eq!(effective_setting(&p, 0), ChannelLoop::DONT_LOOP);
        set_setting(&mut p, 0, 3);
        set_setting(&mut p, 0, 6);
        assert_eq!((p.channel_loops.len(), effective_setting(&p, 0)), (1, 6));
        p.loop_mode = RackLoopMode::Steps;
        assert_eq!(effective_setting(&p, 0), 6);
    }

    #[test]
    fn rack165_expand_plays_polyrhythms() {
        let mut p = Pattern::default();
        p.length_ticks = BAR;
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Advanced;
        p.notes = vec![step_note(0, 0), step_note(0, 5), step_note(1, 0)].into();
        set_setting(&mut p, 0, 3);
        set_setting(&mut p, 1, 5);
        let mut played = p.clone();
        expand_pattern(&mut played, Meter { beats: 4, unit: 4 });
        assert_eq!(starts_of(&played, 0), vec![0, 3 * STEP, 6 * STEP, 9 * STEP, 12 * STEP, 15 * STEP]);
        assert_eq!(starts_of(&played, 1), vec![0, 5 * STEP, 10 * STEP, 15 * STEP]);
        assert_eq!(played.length_ticks, BAR);
        assert!(!played.loop_on);
        assert_eq!(starts_of(&p, 0).len(), 2);

        let mut q = Pattern::default();
        q.loop_on = true;
        q.loop_mode = RackLoopMode::All;
        q.notes = vec![step_note(0, 0), step_note(0, 8)].into();
        q.notes.push(Note { channel: 1, start: 0, length: 3 * BAR - STEP, key: 36, ..Default::default() });
        assert_eq!(q.effective_length(Meter { beats: 4, unit: 4 }), 3 * BAR);
        expand_pattern(&mut q, Meter { beats: 4, unit: 4 });
        assert_eq!((starts_of(&q, 0).len(), starts_of(&q, 1).len()), (6, 1));
        assert_eq!(q.effective_length(Meter { beats: 4, unit: 4 }), 3 * BAR);

        let mut r = Pattern::default();
        r.length_ticks = BAR;
        r.loop_on = true;
        r.loop_mode = RackLoopMode::Advanced;
        r.notes = vec![Note { length: 3 * STEP, key: 60, ..Default::default() }].into();
        set_setting(&mut r, 0, 6);
        expand_pattern(&mut r, Meter { beats: 4, unit: 4 });
        assert_eq!(r.notes.size(), 3);
        assert_eq!((r.notes[2].start, r.notes[2].length), (12 * STEP, 3 * STEP));
    }

    #[test]
    fn rack165_loop_points_follow_channel_edits() {
        let mut p = Pattern::default();
        p.notes = vec![step_note(0, 0), step_note(1, 0), step_note(2, 0)].into();
        p.channel_loops = vec![
            ChannelLoop { channel: 0, setting: 4 },
            ChannelLoop { channel: 1, setting: 5 },
            ChannelLoop { channel: 2, setting: 6 },
        ];
        // a removed channel takes its loop point and the later channels move down
        remove_channel(&mut p, 1);
        assert_eq!(p.channel_loops, vec![ChannelLoop { channel: 0, setting: 4 }, ChannelLoop { channel: 1, setting: 6 }]);
        // a reorder carries the loop points with the channels (newIndexOf[old])
        remap_channels(&mut p, &[1, 0]);
        assert_eq!(stored_setting(&p, 0), 6);
        assert_eq!(stored_setting(&p, 1), 4);
        assert!(has_stored_setting(&p, 0));
    }

    #[test]
    fn rack165_burn_to_pattern() {
        let mut p = Pattern::default();
        p.length_ticks = BAR;
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Advanced;
        p.notes = vec![step_note(0, 0), step_note(1, 0), step_note(2, 0)].into();
        set_setting(&mut p, 0, 4);
        set_setting(&mut p, 1, 8);
        let m = Meter { beats: 4, unit: 4 };
        assert_eq!(looping_channels(&p, m), vec![0, 1]);
        assert!(burn_channel(&mut p, 0, m));
        assert_eq!(starts_of(&p, 0).len(), 4);
        assert_eq!(stored_setting(&p, 0), ChannelLoop::DONT_LOOP);
        assert!(!burn_channel(&mut p, 2, m));
        assert_eq!(burn_channels(&mut p, &[], m), 1);
        assert_eq!(starts_of(&p, 1).len(), 2);
        assert!(looping_channels(&p, m).is_empty());
        let mut before = p.clone();
        set_setting(&mut before, 2, 2);
        let mut played = before.clone();
        expand_pattern(&mut played, m);
        burn_channels(&mut before, &[], m);
        assert_eq!(starts_of(&played, 2), starts_of(&before, 2));
    }
}
