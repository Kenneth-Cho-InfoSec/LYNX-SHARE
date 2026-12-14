//! FL's Channel Rack looping (FL 20.5+; REA_rodada165f-rack §1): per pattern, the Loop button switches it on and its
//! menu picks the type (Loop step channels / Loop all channels / Advanced looping). A looping channel plays its notes
//! up to its loop point and then again from the pattern's start, up to the pattern's end — channels of different
//! lengths in one pattern (polyrhythms). "Burn to pattern" writes those repeats as real notes and switches the
//! channel's loop off. Our own code from FL's observed behaviour ([DECOMP] FLEngine FUN_012cfd20 / FUN_01064140 /
//! FUN_01063c80). Port of `core/ChannelLoops.{h,cpp}`. No JUCE.

use crate::cowvector::CowVector;

use super::meter::{Meter, TICKS_PER_STEP};
use super::note::Note;
use super::pattern::{ChannelLoop, Pattern, RackLoopMode};
use super::song::Song;

fn find_entry<'a>(pattern: &'a Pattern, channel: i32) -> Option<&'a ChannelLoop> {
    pattern.channel_loops.iter().find(|l| l.channel == channel)
}

// FL's step channel (FUN_01001570: no note of its own length): the rack shows it as steps
fn is_step_channel(pattern: &Pattern, channel: i32) -> bool {
    !pattern.notes.iter().any(|n| {
        n.channel == channel
            && (n.start % TICKS_PER_STEP != 0 || n.length > TICKS_PER_STEP || n.key != 60 || n.slide || n.porta)
    })
}

fn has_notes(pattern: &Pattern, channel: i32) -> bool {
    pattern.notes.iter().any(|n| n.channel == channel)
}

// The channel's stored loop point in the pattern (ChannelLoop::dontLoop when it has none).
pub fn stored_setting(pattern: &Pattern, channel: i32) -> i32 {
    find_entry(pattern, channel).map_or(ChannelLoop::DONT_LOOP, |e| e.setting)
}

pub fn has_stored_setting(pattern: &Pattern, channel: i32) -> bool {
    find_entry(pattern, channel).is_some()
}

// Stores a loop point (adds or replaces the channel's entry).
pub fn set_setting(pattern: &mut Pattern, channel: i32, setting: i32) {
    for l in &mut pattern.channel_loops {
        if l.channel == channel {
            l.setting = setting;
            return;
        }
    }
    pattern.channel_loops.push(ChannelLoop { channel, setting });
}

// The loop point the channel plays with: none while the pattern's looping is off; otherwise its stored one, or (FL's
// "Loop step channels" / "Loop all channels" without one) the next bar — step channels only for the first type.
pub fn effective_setting(pattern: &Pattern, channel: i32) -> i32 {
    if !pattern.loop_on {
        return ChannelLoop::DONT_LOOP;
    }
    if let Some(e) = find_entry(pattern, channel) {
        return e.setting;
    }
    // FL fills in "Bar" for the channels the type loops when it is switched on (FUN_01045450)
    if pattern.loop_mode == RackLoopMode::All
        || (pattern.loop_mode == RackLoopMode::Steps && is_step_channel(pattern, channel))
    {
        return ChannelLoop::NEXT_BAR;
    }
    ChannelLoop::DONT_LOOP
}

// The last tick a channel's (not muted) notes cover in the pattern: start + length − 1 of the latest one (−1: none).
pub fn last_tick(pattern: &Pattern, channel: i32) -> i64 {
    let mut last = -1i64;
    for n in pattern.notes.iter() {
        if n.channel == channel && !n.muted {
            last = last.max(n.start + (n.length - 1).max(0));
        }
    }
    last
}

fn boundary_after(last: i64, setting: i32, meter: Meter) -> i64 {
    let last = last.max(0);
    let unit = if setting == ChannelLoop::NEXT_STEP {
        TICKS_PER_STEP
    } else if setting == ChannelLoop::NEXT_BEAT {
        meter.beat() // (round 190fg: the meter's beat, FL's steps per beat)
    } else {
        meter.bar()
    };
    (last / unit + 1) * unit
}

// The loop length in ticks for `setting` (0: none): the next step / beat / bar after the channel's last note, or
// N steps; at most the pattern's length (`pattern_length`), and the whole pattern when it would be 0.
pub fn loop_length(pattern: &Pattern, channel: i32, setting: i32, pattern_length: i64, meter: Meter) -> i64 {
    if setting == ChannelLoop::DONT_LOOP || pattern_length <= 0 {
        return 0;
    }
    let mut length = if setting > 0 {
        (setting as i64).saturating_mul(TICKS_PER_STEP)
    } else {
        boundary_after(last_tick(pattern, channel), setting, meter)
    };
    length = length.min(pattern_length);
    if length > 0 { length } else { pattern_length }
}

// FL's "Set to next beat" / "Set to next bar": the fixed setting (in steps) of the next beat / bar after the last note.
pub fn next_boundary_steps(pattern: &Pattern, channel: i32, boundary: i32, meter: Meter) -> i32 {
    let ticks = boundary_after(
        last_tick(pattern, channel),
        if boundary == ChannelLoop::NEXT_BAR {
            ChannelLoop::NEXT_BAR
        } else {
            ChannelLoop::NEXT_BEAT
        },
        meter,
    );
    (ticks / TICKS_PER_STEP).max(1) as i32
}

// The notes the channel plays in one pass of the pattern with loop length `length` (> 0, < pattern_length): its own
// notes before the loop point, then repeated every `length` ticks while they start before the pattern's end (the
// repeats end at the pattern's end at the latest).
pub fn expand_channel(pattern: &mut Pattern, channel: i32, length: i64, pattern_length: i64) {
    if length <= 0 || length >= pattern_length {
        return;
    }
    let mut source: Vec<Note> = Vec::new();
    let mut kept: Vec<Note> = Vec::with_capacity(pattern.notes.size());
    for n in pattern.notes.iter() {
        if n.channel != channel {
            kept.push(n.clone());
        } else if n.start < length {
            // FL plays only the notes before the loop point (FUN_01064140)
            source.push(n.clone());
        }
    }
    for n in &source {
        kept.push(n.clone());
    }
    let mut offset = length;
    while offset < pattern_length {
        for n in &source {
            let mut copy = n.clone();
            copy.start += offset;
            if copy.start >= pattern_length {
                continue;
            }
            copy.length = copy.length.min(pattern_length - copy.start);
            kept.push(copy);
        }
        offset += length;
    }
    pattern.notes = CowVector::from_vec(kept);
    pattern.sort_notes();
}

// What the engine plays: every looping channel of a pattern with looping on written out as notes (the pattern keeps
// its length). Run on the snapshot the audio thread gets, never on the edited song.
pub fn expand_pattern(pattern: &mut Pattern, meter: Meter) {
    if !pattern.loop_on {
        return;
    }
    let pattern_length = pattern.effective_length(meter);
    // one pass: each channel's last tick, then its loop length (O(notes), not O(channels × notes); the engine
    // snapshot runs this on every edit)
    let mut max_channel = -1i32;
    for n in pattern.notes.iter() {
        max_channel = max_channel.max(n.channel);
    }
    if max_channel < 0 {
        pattern.loop_on = false;
        return;
    }
    let count = max_channel as usize + 1;
    let mut last = vec![-1i64; count];
    let mut present = vec![false; count];
    let mut not_step = vec![false; count];
    for n in pattern.notes.iter() {
        if n.channel < 0 {
            continue;
        }
        let c = n.channel as usize;
        present[c] = true;
        if n.start % TICKS_PER_STEP != 0 || n.length > TICKS_PER_STEP || n.key != 60 || n.slide || n.porta {
            // as is_step_channel
            not_step[c] = true;
        }
        if !n.muted {
            last[c] = last[c].max(n.start + (n.length - 1).max(0));
        }
    }
    let mut length = vec![0i64; count];
    let mut any = false;
    for c in 0..count {
        if !present[c] {
            continue;
        }
        let setting = match find_entry(pattern, c as i32) {
            Some(e) => e.setting,
            None if pattern.loop_mode == RackLoopMode::All
                || (pattern.loop_mode == RackLoopMode::Steps && !not_step[c]) =>
            {
                ChannelLoop::NEXT_BAR
            }
            None => ChannelLoop::DONT_LOOP, // = effective_setting
        };
        let mut l = 0i64;
        if setting != ChannelLoop::DONT_LOOP && pattern_length > 0 {
            l = if setting > 0 {
                (setting as i64).saturating_mul(TICKS_PER_STEP)
            } else {
                boundary_after(last[c], setting, meter)
            };
            l = l.min(pattern_length);
            if l <= 0 {
                l = pattern_length;
            }
        }
        if l > 0 && l < pattern_length {
            length[c] = l;
            any = true;
        }
    }
    if any {
        let mut out: Vec<Note> = Vec::with_capacity(pattern.notes.size() * 2);
        for n in pattern.notes.iter() {
            let l = if n.channel >= 0 { length[n.channel as usize] } else { 0 };
            if l <= 0 {
                out.push(n.clone());
                continue;
            }
            if n.start >= l {
                // FL plays only the notes before the loop point (FUN_01064140)
                continue;
            }
            let mut offset = 0i64;
            while n.start + offset < pattern_length {
                let mut copy = n.clone();
                copy.start += offset;
                if offset > 0 {
                    copy.length = copy.length.min(pattern_length - copy.start);
                }
                out.push(copy);
                offset += l;
            }
        }
        pattern.notes = CowVector::from_vec(out);
        pattern.sort_notes();
    }
    if pattern.set_length() <= 0 {
        // (round 190uf: a draft length with notes is automatic)
        pattern.length_ticks = pattern_length;
        pattern.draft_length = false; // the repeats never make an automatic length longer
    }
    pattern.loop_on = false;
}

pub fn expand_song(song: &mut Song) {
    let meter = song.meter();
    for p in &mut song.patterns {
        expand_pattern(p, meter);
    }
}

pub fn looping_channels(pattern: &Pattern, meter: Meter) -> Vec<i32> {
    let mut out = Vec::new();
    if !pattern.loop_on {
        return out;
    }
    let pattern_length = pattern.effective_length(meter);
    let mut channels: Vec<i32> = Vec::new();
    for n in pattern.notes.iter() {
        if !channels.contains(&n.channel) {
            channels.push(n.channel);
        }
    }
    channels.sort();
    for c in channels {
        let length = loop_length(pattern, c, effective_setting(pattern, c), pattern_length, meter);
        if length > 0 && length < pattern_length {
            out.push(c);
        }
    }
    out
}

// "Burn to pattern": the channel's repeats become real notes and its loop point is "Don't loop". Returns false when
// the channel did not loop (nothing changed).
pub fn burn_channel(pattern: &mut Pattern, channel: i32, meter: Meter) -> bool {
    if !pattern.loop_on || !has_notes(pattern, channel) {
        return false;
    }
    let setting = effective_setting(pattern, channel);
    if setting == ChannelLoop::DONT_LOOP {
        return false;
    }
    let pattern_length = pattern.effective_length(meter);
    let length = loop_length(pattern, channel, setting, pattern_length, meter);
    let auto_ = pattern.set_length() <= 0; // (round 190uf: setLength)
    if length > 0 && length < pattern_length {
        expand_channel(pattern, channel, length, pattern_length);
    }
    // (FL's burn: the loop point becomes "Don't loop", FUN_012cf150)
    set_setting(pattern, channel, ChannelLoop::DONT_LOOP);
    if auto_ && pattern.effective_length(meter) != pattern_length {
        pattern.length_ticks = pattern_length;
        pattern.draft_length = false;
    }
    true
}

// "Burn all looping channels" (selectedOnly empty) / "Burn selected channels": how many channels were burnt.
pub fn burn_channels(pattern: &mut Pattern, channels: &[i32], meter: Meter) -> i32 {
    let mut burnt = 0;
    let list: Vec<i32> = if channels.is_empty() {
        looping_channels(pattern, meter)
    } else {
        channels.to_vec()
    };
    for c in list {
        if burn_channel(pattern, c, meter) {
            burnt += 1;
        }
    }
    burnt
}

// The text FL's loop control shows: "..." none, "Step", "Beat", "Bar", or the steps ("12").
pub fn setting_text(setting: i32) -> String {
    match setting {
        ChannelLoop::DONT_LOOP => "...".to_string(),
        ChannelLoop::NEXT_STEP => "Step".to_string(),
        ChannelLoop::NEXT_BEAT => "Beat".to_string(),
        ChannelLoop::NEXT_BAR => "Bar".to_string(),
        _ => setting.to_string(),
    }
}

// Channel indices of the loop entries after a channel was removed (its entry goes) / the channels were reordered
// (newIndexOf[old] = new index).
pub fn remove_channel(pattern: &mut Pattern, channel: i32) {
    pattern.channel_loops.retain(|l| l.channel != channel);
    for l in &mut pattern.channel_loops {
        if l.channel > channel {
            l.channel -= 1;
        }
    }
}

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
    use crate::song::meter::PPQ;

    const STEP: i64 = TICKS_PER_STEP;
    const BEAT: i64 = PPQ;
    const BAR: i64 = 4 * PPQ;

    fn step_note(channel: i32, s: i64) -> Note {
        Note { channel, start: s * STEP, length: STEP, ..Default::default() }
    }

    fn starts_of(p: &Pattern, channel: i32) -> Vec<i64> {
        p.notes.iter().filter(|n| n.channel == channel).map(|n| n.start).collect()
    }

    // rack165_loop_lengths_follow_fl_rules (tests/Rack165Tests.inc)
    #[test]
    fn loop_lengths_follow_fl_rules() {
        let mut p = Pattern::default();
        p.length_ticks = 2 * BAR;
        p.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(0, 4)]);
        // FUN_012cfd20: the next step / beat / bar after the last tick the notes cover
        assert_eq!(last_tick(&p, 0), 5 * STEP - 1);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_STEP, 2 * BAR, Meter::new(4, 4)), 5 * STEP);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BEAT, 2 * BAR, Meter::new(4, 4)), 2 * BEAT);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, Meter::new(4, 4)), BAR);
        assert_eq!(loop_length(&p, 0, 3, 2 * BAR, Meter::new(4, 4)), 3 * STEP); // N steps
        assert_eq!(loop_length(&p, 0, 99, 2 * BAR, Meter::new(4, 4)), 2 * BAR); // at most the pattern
        assert_eq!(loop_length(&p, 0, ChannelLoop::DONT_LOOP, 2 * BAR, Meter::new(4, 4)), 0);
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, Meter::new(3, 4)), 3 * BEAT); // 3/4 bars
        // "Set to next beat / bar": a fixed loop point in steps
        assert_eq!(next_boundary_steps(&p, 0, ChannelLoop::NEXT_BEAT, Meter::new(4, 4)), 8);
        assert_eq!(next_boundary_steps(&p, 0, ChannelLoop::NEXT_BAR, Meter::new(4, 4)), 16);
        // muted notes don't count
        p.notes.push(step_note(0, 20));
        p.notes.edit().last_mut().unwrap().muted = true;
        assert_eq!(loop_length(&p, 0, ChannelLoop::NEXT_BAR, 2 * BAR, Meter::new(4, 4)), BAR);
        assert_eq!(setting_text(ChannelLoop::DONT_LOOP), "...");
        assert_eq!(setting_text(-3), "Bar");
        assert_eq!(setting_text(12), "12");
    }

    // rack165_loop_types_pick_the_channels
    #[test]
    fn loop_types_pick_the_channels() {
        let mut p = Pattern::default();
        p.length_ticks = 2 * BAR;
        let mut held = Note::default(); // a Piano Roll note: two steps long
        held.channel = 1;
        held.length = 2 * STEP;
        p.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(0, 4), held]);

        assert_eq!(effective_setting(&p, 0), ChannelLoop::DONT_LOOP); // looping off
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Steps;
        assert_eq!(effective_setting(&p, 0), ChannelLoop::NEXT_BAR);
        assert_eq!(effective_setting(&p, 1), ChannelLoop::DONT_LOOP); // not a step channel
        p.loop_mode = RackLoopMode::All;
        assert_eq!(effective_setting(&p, 1), ChannelLoop::NEXT_BAR);
        p.loop_mode = RackLoopMode::Advanced;
        assert_eq!(effective_setting(&p, 0), ChannelLoop::DONT_LOOP);
        set_setting(&mut p, 0, 3);
        set_setting(&mut p, 0, 6); // replaces
        assert_eq!(p.channel_loops.len(), 1);
        assert_eq!(effective_setting(&p, 0), 6);
        assert!(has_stored_setting(&p, 0) && !has_stored_setting(&p, 1));
        p.loop_mode = RackLoopMode::Steps; // a stored point wins in every type
        assert_eq!(effective_setting(&p, 0), 6);
    }

    // rack165_expand_plays_polyrhythms
    #[test]
    fn expand_plays_polyrhythms() {
        let mut p = Pattern::default();
        p.length_ticks = BAR;
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Advanced;
        p.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(0, 5), step_note(1, 0)]);
        set_setting(&mut p, 0, 3); // every 3 steps: the step at 5 is past the loop point and doesn't play
        set_setting(&mut p, 1, 5);
        let mut played = p.clone();
        expand_pattern(&mut played, Meter::new(4, 4));
        assert_eq!(starts_of(&played, 0), vec![0, 3 * STEP, 6 * STEP, 9 * STEP, 12 * STEP, 15 * STEP]);
        assert_eq!(starts_of(&played, 1), vec![0, 5 * STEP, 10 * STEP, 15 * STEP]);
        assert_eq!(played.length_ticks, BAR);
        assert!(!played.loop_on);
        // the pattern itself is untouched
        assert_eq!(starts_of(&p, 0).len(), 2);

        // automatic length: a 1-bar drum loop under a 3-bar bass line repeats to the end; the length stays 3 bars
        let mut q = Pattern::default();
        q.loop_on = true;
        q.loop_mode = RackLoopMode::All;
        let mut bass = Note::default();
        bass.channel = 1;
        bass.start = 0;
        bass.length = 3 * BAR - STEP;
        bass.key = 36;
        q.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(0, 8), bass]);
        assert_eq!(q.effective_length(Meter::new(4, 4)), 3 * BAR);
        expand_pattern(&mut q, Meter::new(4, 4));
        assert_eq!(starts_of(&q, 0).len(), 6);
        assert_eq!(starts_of(&q, 1).len(), 1);
        assert_eq!(q.effective_length(Meter::new(4, 4)), 3 * BAR);

        // a repeat that would run past the pattern's end is cut there
        let mut r = Pattern::default();
        r.length_ticks = BAR;
        r.loop_on = true;
        r.loop_mode = RackLoopMode::Advanced;
        let mut long_note = Note::default();
        long_note.length = 3 * STEP;
        r.notes = CowVector::from_vec(vec![long_note]);
        set_setting(&mut r, 0, 6);
        expand_pattern(&mut r, Meter::new(4, 4));
        assert_eq!(r.notes.size(), 3);
        assert_eq!(r.notes.iter().last().unwrap().start, 12 * STEP);
        assert_eq!(r.notes.iter().last().unwrap().length, 3 * STEP);
        set_setting(&mut r, 0, 7);
    }

    // rack165_burn_to_pattern
    #[test]
    fn burn_to_pattern() {
        let mut p = Pattern::default();
        p.length_ticks = BAR;
        p.loop_on = true;
        p.loop_mode = RackLoopMode::Advanced;
        p.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(1, 0), step_note(2, 0)]);
        set_setting(&mut p, 0, 4);
        set_setting(&mut p, 1, 8);
        assert_eq!(looping_channels(&p, Meter::new(4, 4)), vec![0, 1]);
        assert!(burn_channel(&mut p, 0, Meter::new(4, 4)));
        assert_eq!(starts_of(&p, 0).len(), 4);
        assert_eq!(stored_setting(&p, 0), ChannelLoop::DONT_LOOP);
        assert!(!burn_channel(&mut p, 2, Meter::new(4, 4))); // not looping
        assert_eq!(burn_channels(&mut p, &[], Meter::new(4, 4)), 1); // the rest: channel 1
        assert_eq!(starts_of(&p, 1).len(), 2);
        assert!(looping_channels(&p, Meter::new(4, 4)).is_empty());
        // what plays is the same before and after
        let mut before = p.clone();
        set_setting(&mut before, 2, 2);
        let mut played = before.clone();
        expand_pattern(&mut played, Meter::new(4, 4));
        burn_channels(&mut before, &[], Meter::new(4, 4));
        assert_eq!(starts_of(&played, 2), starts_of(&before, 2));
    }

    // rack165_loop_points_follow_channel_edits (loop-entry half; Song::remove_channel / permuteChannels
    // are covered by song.rs / rackops.rs)
    #[test]
    fn loop_points_follow_channel_edits() {
        let mut p = Pattern::default();
        p.notes = CowVector::from_vec(vec![step_note(0, 0), step_note(1, 0), step_note(2, 0)]);
        p.channel_loops = vec![
            ChannelLoop { channel: 0, setting: 4 },
            ChannelLoop { channel: 1, setting: 5 },
            ChannelLoop { channel: 2, setting: 6 },
        ];
        remove_channel(&mut p, 1);
        assert_eq!(
            p.channel_loops,
            vec![ChannelLoop { channel: 0, setting: 4 }, ChannelLoop { channel: 1, setting: 6 }]
        );
        remap_channels(&mut p, &[1, 0]);
        assert_eq!(stored_setting(&p, 0), 6);
        assert_eq!(stored_setting(&p, 1), 4);
    }

    #[test]
    fn expand_song_and_empty_pattern() {
        let mut p = Pattern::default();
        p.loop_on = true;
        expand_pattern(&mut p, Meter::new(4, 4));
        assert!(!p.loop_on); // no notes: looping switched off, as C++
        let mut song = Song::default();
        let mut q = Pattern::default();
        q.length_ticks = BAR;
        q.loop_on = true;
        q.loop_mode = RackLoopMode::Advanced;
        q.notes = CowVector::from_vec(vec![step_note(0, 0)]);
        set_setting(&mut q, 0, 4);
        song.patterns.push(q);
        expand_song(&mut song);
        // a 4-step loop in a 16-step bar repeats 4 times
        assert_eq!(starts_of(&song.patterns[0], 0), vec![0, 4 * STEP, 8 * STEP, 12 * STEP]);
        assert!(!song.patterns[0].loop_on);
    }
}
