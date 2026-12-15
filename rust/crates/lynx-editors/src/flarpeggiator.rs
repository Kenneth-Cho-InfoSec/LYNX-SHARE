//! Port of `src/core/FlArpeggiator.h`: FL Studio's Piano roll arpeggiator tool, Tools › Arpeggiate (round 190jv,
//! coverage prtools-0003; TPRArpForm, REA of FLEngine_x64.dll in docs/analise/REA_rodada190jv.md, "pr" § arpeggiator).
//! FL plays a *pattern* (an .fsc score of FL's Data/Patches/Scores/Arpeggiator folder, read from the user's FL install,
//! never shipped) over the chords of the notes:
//!
//! The pattern (the form's loader FUN_00df2680):
//!  - its loop is the end of its last note (TScore length FUN_010620e0: start + max (length, 1)); a note of colour 12
//!    instead sets the loop to its own length and is dropped;
//!  - every start × Time mul and every length × Time mul (× Gate when the note is shorter than the loop), rounded, at
//!    least FL's minimum note length; the loop × Time mul, at least 1. Time mul (wheel 1…7) = 1/8 1/4 1/2 1 2 3 4
//!    (table 0x15280f8), Gate = wheel / 48 (wheel 0…48).
//! The chords (the apply FUN_00df2bd0): the notes are read in time order; the notes that sound together are "held",
//! sorted by key (lowest first). The time is cut into segments wherever a note starts or ends; in each segment the
//! pattern plays from its loop position:
//!  - a pattern note's key k: k % 12 picks the held note (k % 12 modulo the number held; Pattern mode Flip counts from
//!    the top, Alternate flips every other loop pass), k / 12 − 5 the octave (FL's C5 = 0); Range (octaves, 1…6) adds
//!    the loop pass modulo Range (Range mode Flip / Alternate as the Pattern mode, Alternate on every other Range
//!    cycle) except for a pattern note of colour 8;
//!  - Sync Time: the loop runs from the pattern's start; Block: it restarts when a note starts after a silence; Chord: it
//!    restarts at every chord change;
//!  - a note cut by the segment's end, or as long as the loop, is "open": the next note of the same key, channel and
//!    flags with the same pan / velocity / Mod X / Mod Y that starts while it plays (or right at its end) extends it
//!    instead of starting again — except at a segment start where the loop restarted;
//!  - the note takes the held note's properties; the pattern note's slide flag and porta (toggled) and its levels:
//!    velocity × pattern velocity / 100, the others + (pattern − centre), each by its strength wheel (0…128; FL's
//!    PAN VEL REL MOD X MOD Y PITCH, FUN_00df2ad0), clamped to FL's ranges;
//!  - Group notes: every source note without a group gets a new group, which its arpeggiated notes share.
//! The notes that took part are replaced by the result; the others stay. Header only in C++, no JUCE.

use lynx_core::song::pattern::Pattern;
use lynx_core::song::Note;

use crate::pianorolltools::{Score, PPQ};

/// FL's Pattern mode / Range mode items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Flip,
    Alternate,
}

/// FL's Sync items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sync {
    #[default]
    Time,
    Block,
    Chord,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub pattern_mode: Mode,
    pub range_mode: Mode,
    pub sync: Sync,
    /// Octaves, FL's ArpRangeSelect 1…6.
    pub range: i32,
    /// FL's TimeMulWheel 1…7 (4 = ×1).
    pub time_mul: i32,
    /// FL's GateWheel 0…48 (48 = 100 %).
    pub gate: i32,
    pub group_notes: bool,
    /// FL's level wheels 0…128 in its order: PAN VEL REL MOD X MOD Y PITCH (all 128 by default).
    pub strength: [i32; 6],
}

impl Default for Options {
    fn default() -> Self {
        Self {
            pattern_mode: Mode::Normal,
            range_mode: Mode::Normal,
            sync: Sync::Time,
            range: 1,
            time_mul: 4,
            gate: 48,
            group_notes: false,
            strength: [128, 128, 128, 128, 128, 128],
        }
    }
}

/// FL's Time mul table (0x15280f8).
pub fn time_multiplier(wheel: i32) -> f32 {
    const TABLE: [f32; 8] = [0.0, 0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0];
    TABLE[wheel.clamp(1, 7) as usize]
}

/// FL's minimum note length (4 ticks at FL's PPQ 96).
pub const MIN_LENGTH: i64 = PPQ / 24;

/// A pattern note in FL's byte levels (as FL keeps them).
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub start: i64,
    pub length: i64,
    pub key: i32,
    pub colour: i32,
    pub slide: bool,
    pub porta: bool,
    /// Pan vel release modX modY finePitch (FL bytes).
    pub level: [i32; 6],
}

impl Default for Step {
    fn default() -> Self {
        Self { start: 0, length: 0, key: 60, colour: 0, slide: false, porta: false, level: [64, 100, 64, 128, 128, 120] }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    /// In time order.
    pub steps: Vec<Step>,
    pub loop_ticks: i64,
}

impl Default for Prepared {
    fn default() -> Self {
        Self { steps: Vec::new(), loop_ticks: 1 }
    }
}

pub mod detail {
    use lynx_core::song::Note;

    /// Delphi Round: round half to even (C++ `nearbyint`).
    pub fn round(v: f64) -> i64 {
        v.round_ties_even() as i64
    }

    pub fn byte_of(v: f64, lo: i32, hi: i32) -> i32 {
        (v.round() as i32).clamp(lo, hi)
    }

    /// FL's level table (0x15d51a8): the maximum and the centre of pan, velocity, release, Mod X, Mod Y, fine pitch.
    pub const LEVEL_MAX: [i32; 6] = [128, 128, 128, 255, 255, 240];
    pub const LEVEL_CENTRE: [i32; 6] = [64, 100, 64, 128, 128, 120];

    pub fn bytes_of(n: &Note) -> [i32; 6] {
        [
            byte_of(64.0 + n.pan as f64 * 64.0, 0, 128),
            byte_of(n.velocity as f64 * 128.0, 0, 128),
            byte_of(n.release as f64 * 128.0, 0, 128),
            byte_of(n.mod_x as f64 * 256.0, 0, 255),
            byte_of(n.mod_y as f64 * 256.0, 0, 255),
            byte_of(120.0 + n.fine_pitch as f64, 0, 240),
        ]
    }

    /// FUN_00df2ad0: one level of a new note from its held note's byte `h` and the pattern's byte `p`, by strength `s`.
    pub fn blend(k: usize, h: i32, p: i32, s: i32) -> i32 {
        let target = if k == 1 { ((p as u32).wrapping_mul(h as u32) / 100) as i32 } else { p + (h - LEVEL_CENTRE[k]) };
        // (Delphi: (d * s) div 128, toward zero) — Rust integer division truncates toward zero, as C++.
        let r = h + (target - h) * s / 128;
        r.clamp(0, LEVEL_MAX[k])
    }
}

/// The loader's law on a parsed .fsc (LYNX ticks).
pub fn prepare(score: &Score, o: &Options) -> Prepared {
    let mut out = Prepared::default();
    let mut loop_ticks: i64 = 0;
    for n in &score.notes {
        loop_ticks = loop_ticks.max(n.start + n.length.max(1));
    }
    let mul = time_multiplier(o.time_mul);
    let gate = (o.gate.clamp(0, 48) as f64 / 48.0) as f32;
    for n in &score.notes {
        if n.colour == 12 {
            // the loop-length marker
            loop_ticks = n.length;
            continue;
        }
        let mut s = Step::default();
        s.start = detail::round((n.start as f32 * mul) as f64);
        let mut factor = mul;
        if n.length < loop_ticks {
            factor *= gate;
        }
        s.length = MIN_LENGTH.max(detail::round((n.length as f32 * factor) as f64));
        s.key = n.key;
        s.colour = n.colour;
        s.slide = n.slide;
        s.porta = n.porta;
        s.level = [
            detail::byte_of(64.0 + n.pan as f64 * 64.0, 0, 128),
            detail::byte_of(n.velocity as f64 * 128.0, 0, 128),
            detail::byte_of(n.release as f64 * 128.0, 0, 128),
            detail::byte_of(n.mod_x as f64 * 255.0, 0, 255),
            detail::byte_of(n.mod_y as f64 * 255.0, 0, 255),
            detail::byte_of(120.0 + n.fine_pitch as f64, 0, 240),
        ];
        out.steps.push(s);
    }
    out.steps.sort_by_key(|s| s.start); // stable in Rust (sort_by_key is stable)
    out.loop_ticks = 1.max(detail::round((loop_ticks as f32 * mul) as f64));
    out
}

struct Out {
    note: Note,
    level: [i32; 6],
    open: bool,
}

/// Arpeggiates the notes `indices` of `pattern` (FL: the selection, or all of the channel's notes) with `arp`.
/// Returns the indices of the new notes (after sorting).
pub fn apply(pattern: &mut Pattern, indices: &[i32], arp: &Prepared, o: &Options) -> Vec<i32> {
    const NONE: i64 = i64::MAX;
    let mut source: Vec<usize> = Vec::new();
    for &i in indices {
        if i >= 0 && (i as usize) < pattern.notes.len() && pattern.notes[i as usize].length > 0 {
            source.push(i as usize);
        }
    }
    source.sort_unstable();
    source.dedup();
    if source.is_empty() || arp.steps.is_empty() {
        return Vec::new();
    }
    // stable sort by start (Rust sort_by_key is stable)
    source.sort_by_key(|&a| pattern.notes[a].start);

    let mut notes: Vec<Note> = source.iter().map(|&i| pattern.notes[i].clone()).collect();
    let mut next_group: i32 = 0;
    for n in pattern.notes.iter() {
        next_group = next_group.max(n.group);
    }

    let end_of = |notes: &[Note], h: usize| notes[h].start + notes[h].length;

    let mut out: Vec<Out> = Vec::new();
    let mut held: Vec<usize> = Vec::new();
    let mut cs: i64 = NONE;
    let mut ce: i64 = NONE;
    let mut origin: i64 = 0;
    let loop_ticks = 1i64.max(arp.loop_ticks);
    let range = o.range.clamp(1, 6);

    let mut i: i64 = 0;
    while i < notes.len() as i64 || ce != NONE {
        let mut do_flush = false;
        if i < notes.len() as i64 {
            let idx = i as usize;
            if cs != NONE && cs < notes[idx].start {
                ce = ce.min(notes[idx].start);
                do_flush = true;
                held.retain(|&h| end_of(&notes, h) > cs);
                i -= 1; // (read again after the flush)
            } else {
                cs = notes[idx].start;
                held.retain(|&h| end_of(&notes, h) > cs);
                if (held.is_empty() && o.sync == Sync::Block) || o.sync == Sync::Chord {
                    origin = cs;
                }
                ce = ce.min(notes[idx].start + notes[idx].length);
                let at = held.iter().position(|&h| !(notes[h].key < notes[idx].key)).unwrap_or(held.len());
                held.insert(at, idx);
                if o.group_notes && notes[idx].group == 0 {
                    next_group = (next_group + 1).min(0xffff);
                    notes[idx].group = next_group;
                }
            }
        } else {
            do_flush = ce != NONE;
            held.retain(|&h| end_of(&notes, h) > cs);
        }

        if do_flush {
            if !held.is_empty() {
                let count = held.len() as i64;
                let since = (cs - origin) as u64;
                let mut cycle = (since / loop_ticks as u64) as i64;
                let mut offset = -((since % loop_ticks as u64) as i64);
                let mut k: usize = 0;
                loop {
                    let p = arp.steps[k].clone();
                    let octave = p.key / 12;
                    let rank = p.key % 12;
                    let mut pick = (rank % count as i32) as usize;
                    if o.pattern_mode == Mode::Flip || (o.pattern_mode == Mode::Alternate && (cycle & 1) == 1) {
                        pick = (count - pick as i64 - 1) as usize;
                    }
                    let h = notes[held[pick]].clone();
                    let mut shift = octave - 5;
                    if range != 1 && p.colour != 8 {
                        let mut r = (cycle % range as i64) as i32;
                        if o.range_mode == Mode::Flip
                            || (o.range_mode == Mode::Alternate && ((cycle / range as i64) & 1) == 1)
                        {
                            r = range - r - 1;
                        }
                        shift += r;
                    }
                    let mut t = cs + offset + p.start;
                    if t >= ce {
                        break;
                    }
                    let available = ce - t;
                    let mut length = p.length.min(available);
                    if t < cs {
                        length -= cs - t;
                        t = cs;
                    }
                    if length > 0 {
                        let mut n = Out {
                            note: h.clone(),
                            level: [0; 6],
                            open: available < p.length || loop_ticks <= p.length,
                        };
                        n.note.start = t;
                        n.note.length = length;
                        n.note.key = (h.key + shift * 12).clamp(0, 127);
                        n.note.slide = p.slide;
                        n.note.porta = h.porta != p.porta;
                        let held_level = detail::bytes_of(&h);
                        for l in 0..6 {
                            n.level[l] = detail::blend(l, held_level[l], p.level[l], o.strength[l].clamp(0, 128));
                        }
                        // (a level that did not move keeps the held note's exact value)
                        if n.level[0] != held_level[0] {
                            n.note.pan = (n.level[0] - 64) as f32 / 64.0;
                        }
                        if n.level[1] != held_level[1] {
                            n.note.velocity = n.level[1] as f32 / 128.0;
                        }
                        if n.level[2] != held_level[2] {
                            n.note.release = n.level[2] as f32 / 128.0;
                        }
                        if n.level[3] != held_level[3] {
                            n.note.mod_x = n.level[3] as f32 / 256.0;
                        }
                        if n.level[4] != held_level[4] {
                            n.note.mod_y = n.level[4] as f32 / 256.0;
                        }
                        if n.level[5] != held_level[5] {
                            n.note.fine_pitch = (n.level[5] - 120) as f32;
                        }

                        // FUN_01060620: the first note of the same channel, flags and key that plays over [t − 1, t − 1 + length)
                        let mut merged = false;
                        let from = t - 1;
                        for e in out.iter_mut() {
                            let e_len = e.note.length.max(1);
                            if e.note.channel != n.note.channel
                                || e.note.slide != n.note.slide
                                || e.note.key != n.note.key
                                || from + length.max(1) <= e.note.start
                                || from >= e.note.start + e_len
                            {
                                continue;
                            }
                            if e.open
                                && (cs < from || origin != cs)
                                && e.level[0] == n.level[0]
                                && e.level[1] == n.level[1]
                                && e.level[3] == n.level[3]
                                && e.level[4] == n.level[4]
                            {
                                e.note.length = e.note.length.max(t + length - e.note.start);
                                e.open = n.open;
                                e.note.porta = n.note.porta;
                                e.note.colour = n.note.colour;
                                e.note.muted = n.note.muted;
                                merged = true;
                            }
                            break;
                        }
                        if !merged {
                            let at = out.partition_point(|x| x.note.start <= n.note.start);
                            out.insert(at, n);
                        }
                    }
                    if k + 1 == arp.steps.len() {
                        k = 0;
                        offset += loop_ticks;
                        cycle += 1;
                    } else {
                        k += 1;
                    }
                }
            }
            let old = ce;
            cs = ce;
            ce = NONE;
            for &h in held.iter() {
                let end = end_of(&notes, h);
                if old + 1 <= end && end <= ce {
                    ce = end;
                    if o.sync == Sync::Chord {
                        origin = old;
                    }
                }
            }
            // C++ iterates held backwards; the resulting ce is the smallest such end either way,
            // and origin is set to `old` whenever any matches — same outcome.
        }
        i += 1;
    }

    // the source notes go, the result comes in
    source.sort_unstable();
    {
        let pat_notes = pattern.notes.edit();
        for &idx in source.iter().rev() {
            pat_notes.remove(idx);
        }
        let first = pat_notes.len();
        for n in &out {
            pat_notes.push(n.note.clone());
        }
        let added: Vec<Note> = pat_notes[first..].to_vec();
        pattern.sort_notes();
        let mut result = Vec::new();
        for (pi, pn) in pattern.notes.iter().enumerate() {
            for a in &added {
                if pn.start == a.start && pn.key == a.key && pn.length == a.length && pn.channel == a.channel {
                    result.push(pi as i32);
                    break;
                }
            }
        }
        return result;
    }
}

#[cfg(test)]
mod tests {
    // Tests derived from tests/PrArp190jvTests.inc (round 190jv, helper "pr"; expected results computed by hand
    // from the law in the C++ header). The C++ test's final file-text checks (the dialog lists FL's Arpeggiator
    // folder and calls flarp::apply) are host glue, not this crate's pure logic; its score round trip is kept.
    use super::*;
    use crate::pianorolltools::{parse_score, write_score, ScoreNote};

    const SIXTEENTH: i64 = PPQ / 4; // FL's 24 ticks at PPQ 96

    // a pattern as FL's arpeggiator files hold them: keys 60 + rank, one sixteenth each (FL's Default.fsc: 1 2 3)
    fn score(keys: &[i32]) -> Score {
        score_len(keys, SIXTEENTH)
    }

    fn score_len(keys: &[i32], length: i64) -> Score {
        let mut s = Score::default();
        let mut t = 0;
        for &k in keys {
            s.notes.push(ScoreNote { start: t, length, key: k, ..Default::default() });
            t += SIXTEENTH;
        }
        s
    }

    fn chord(keys: &[i32], start: i64, length: i64) -> Pattern {
        chord_ch(keys, start, length, 0, Pattern::default())
    }

    fn chord_ch(keys: &[i32], start: i64, length: i64, channel: i32, mut p: Pattern) -> Pattern {
        for &k in keys {
            p.notes.edit().push(Note { channel, key: k, start, length, ..Default::default() });
        }
        p.sort_notes();
        p
    }

    fn all(p: &Pattern) -> Vec<i32> {
        (0..p.notes.len() as i32).collect()
    }

    fn apply_all(p: &mut Pattern, arp: &Prepared, o: &Options) -> Vec<i32> {
        let idx = all(p);
        apply(p, &idx, arp, o)
    }

    // (start, key) of every note, in time order
    fn starts(p: &Pattern) -> Vec<(i64, i32)> {
        let mut v: Vec<(i64, i32)> = p.notes.iter().map(|n| (n.start, n.key)).collect();
        v.sort();
        v
    }

    fn keys_in_order(p: &Pattern) -> Vec<i32> {
        starts(p).into_iter().map(|(_, k)| k).collect()
    }

    #[test]
    fn loader_time_mul_gate_and_loop() {
        let o = Options::default();
        let mut prepared = prepare(&score(&[60, 61, 62]), &o);
        assert_eq!(prepared.loop_ticks, 3 * SIXTEENTH); // the end of the last note
        assert_eq!(prepared.steps.len(), 3);
        assert_eq!(prepared.steps[1].start, SIXTEENTH);
        assert_eq!(prepared.steps[2].length, SIXTEENTH);
        // FL's Time mul table: wheel 1…7 = 1/8 1/4 1/2 1 2 3 4
        assert_eq!(time_multiplier(1), 0.125f32);
        assert_eq!(time_multiplier(3), 0.5f32);
        assert_eq!(time_multiplier(4), 1.0f32);
        assert_eq!(time_multiplier(7), 4.0f32);
        let o = Options { time_mul: 3, gate: 24, ..Default::default() }; // ×1/2, 50 %
        prepared = prepare(&score(&[60, 61, 62]), &o);
        assert_eq!(prepared.loop_ticks, 3 * SIXTEENTH / 2);
        assert_eq!(prepared.steps[1].start, SIXTEENTH / 2);
        assert_eq!(prepared.steps[1].length, SIXTEENTH / 4);
        // the gate leaves a note as long as the loop alone; FL's minimum length (4 ticks at PPQ 96)
        let mut held = score(&[60, 61, 62]);
        held.notes[0].length = 3 * SIXTEENTH;
        let o = Options { time_mul: 4, gate: 0, ..Default::default() };
        prepared = prepare(&held, &o);
        assert_eq!(prepared.steps[0].length, 3 * SIXTEENTH);
        assert_eq!(prepared.steps[1].length, MIN_LENGTH);
        assert_eq!(MIN_LENGTH, PPQ / 24);
        // a colour-12 note sets the loop to its own length and is dropped
        let mut marked = score(&[60, 61]);
        let marker = ScoreNote { length: 8 * SIXTEENTH, colour: 12, key: 72, ..Default::default() };
        marked.notes.insert(0, marker);
        prepared = prepare(&marked, &Options::default());
        assert_eq!(prepared.loop_ticks, 8 * SIXTEENTH);
        assert_eq!(prepared.steps.len(), 2);
    }

    #[test]
    fn default_pattern_on_a_chord() {
        // C E G held for one bar, FL's 1 2 3 pattern: C E G C E G … every sixteenth, 16 notes
        let mut p = chord(&[60, 64, 67], 0, 16 * SIXTEENTH);
        let added = apply_all(&mut p, &prepare(&score(&[60, 61, 62]), &Options::default()), &Options::default());
        assert_eq!(added.len(), 16);
        assert_eq!(p.notes.len(), 16);
        let keys = keys_in_order(&p);
        for i in 0..16 {
            assert_eq!(keys[i], [60, 64, 67][i % 3]);
        }
        assert_eq!(starts(&p)[15].0, 15 * SIXTEENTH);
        assert_eq!(p.notes.iter().last().unwrap().length, SIXTEENTH);
        // two held notes: rank % 2 (C E C C E C …)
        let mut two = chord(&[60, 64], 0, 6 * SIXTEENTH);
        apply_all(&mut two, &prepare(&score(&[60, 61, 62]), &Options::default()), &Options::default());
        assert_eq!(keys_in_order(&two), vec![60, 64, 60, 60, 64, 60]);
        // the pattern's octave: key 72 = one octave up (k / 12 − 5)
        let mut up = chord(&[60, 64, 67], 0, 2 * SIXTEENTH);
        apply_all(&mut up, &prepare(&score(&[72, 49]), &Options::default()), &Options::default());
        assert_eq!(keys_in_order(&up), vec![72, 52]);
    }

    #[test]
    fn pattern_and_range_modes() {
        let run = |o: &Options, n16: i64| {
            let mut p = chord(&[60, 64, 67], 0, n16 * SIXTEENTH);
            apply_all(&mut p, &prepare(&score(&[60, 61, 62]), o), o);
            keys_in_order(&p)
        };
        let mut o = Options { pattern_mode: Mode::Flip, ..Default::default() };
        assert_eq!(run(&o, 6), vec![67, 64, 60, 67, 64, 60]);
        o.pattern_mode = Mode::Alternate; // every other loop pass from the top
        assert_eq!(run(&o, 9), vec![60, 64, 67, 67, 64, 60, 60, 64, 67]);
        o = Options { range: 2, ..Default::default() }; // the loop pass modulo the range adds octaves
        assert_eq!(run(&o, 9), vec![60, 64, 67, 72, 76, 79, 60, 64, 67]);
        o.range_mode = Mode::Flip;
        assert_eq!(run(&o, 6), vec![72, 76, 79, 60, 64, 67]);
        o.range = 3;
        o.range_mode = Mode::Alternate; // 0 1 2 then 2 1 0 (every other Range cycle reversed)
        assert_eq!(
            run(&o, 18),
            vec![60, 64, 67, 72, 76, 79, 84, 88, 91, 84, 88, 91, 72, 76, 79, 60, 64, 67]
        );
        // a pattern note of colour 8 keeps its octave whatever the range
        let o = Options { range: 2, ..Default::default() };
        let mut fixed = score(&[60, 61, 62]);
        fixed.notes[2].colour = 8;
        let mut p = chord(&[60, 64, 67], 0, 6 * SIXTEENTH);
        apply_all(&mut p, &prepare(&fixed, &o), &o);
        assert_eq!(keys_in_order(&p), vec![60, 64, 67, 72, 76, 67]);
    }

    #[test]
    fn sync_time_block_chord() {
        let run = |sync: Sync| {
            let mut p = chord(&[60, 64, 67], 0, 8 * SIXTEENTH);
            p = chord_ch(&[65, 69, 72], 8 * SIXTEENTH, 8 * SIXTEENTH, 0, p);
            let o = Options { sync, ..Default::default() };
            apply_all(&mut p, &prepare(&score(&[60, 61, 62]), &o), &o);
            keys_in_order(&p)
        };
        // Time: the loop runs on from the pattern's start — the F chord comes in on rank 3
        assert_eq!(
            run(Sync::Time),
            vec![60, 64, 67, 60, 64, 67, 60, 64, 72, 65, 69, 72, 65, 69, 72, 65]
        );
        // Block: the C chord ended where F starts (nothing held): F starts its loop
        assert_eq!(
            run(Sync::Block),
            vec![60, 64, 67, 60, 64, 67, 60, 64, 65, 69, 72, 65, 69, 72, 65, 69]
        );
        assert_eq!(
            run(Sync::Chord),
            vec![60, 64, 67, 60, 64, 67, 60, 64, 65, 69, 72, 65, 69, 72, 65, 69]
        );
        // Block vs Chord: a held bass note under both chords — Block keeps the loop running, Chord restarts it
        let over_bass = |sync: Sync| {
            let mut p = chord(&[48], 0, 8 * SIXTEENTH);
            p = chord_ch(&[64], 0, 4 * SIXTEENTH, 0, p);
            p = chord_ch(&[65], 4 * SIXTEENTH, 4 * SIXTEENTH, 0, p);
            let o = Options { sync, ..Default::default() };
            apply_all(&mut p, &prepare(&score(&[60, 61, 62]), &o), &o);
            keys_in_order(&p)
        };
        assert_eq!(over_bass(Sync::Block), vec![48, 64, 48, 48, 65, 48, 48, 65]);
        assert_eq!(over_bass(Sync::Chord), vec![48, 64, 48, 48, 48, 65, 48, 48]);
    }

    #[test]
    fn open_notes_join_and_levels() {
        // "1- 2 3": the first pattern note lasts the whole loop, so it is open: the next pass's C joins it
        let mut held = score(&[60, 61, 62]);
        held.notes[0].length = 3 * SIXTEENTH;
        let mut p = chord(&[60, 64, 67], 0, 6 * SIXTEENTH);
        apply_all(&mut p, &prepare(&held, &Options::default()), &Options::default());
        assert_eq!(
            starts(&p),
            vec![(0, 60), (SIXTEENTH, 64), (2 * SIXTEENTH, 67), (4 * SIXTEENTH, 64), (5 * SIXTEENTH, 67)]
        );
        assert_eq!(p.notes.iter().next().unwrap().key, 60);
        assert_eq!(p.notes.iter().next().unwrap().length, 6 * SIXTEENTH);

        // levels: velocity × pattern / 100, the others + (pattern − centre); by the strength (FUN_00df2ad0)
        let mut lv = score(&[60]);
        lv.notes[0].velocity = 50.0 / 128.0; // FL byte 50
        lv.notes[0].pan = 0.5; // FL byte 96
        lv.notes[0].porta = true;
        lv.notes[0].slide = true;
        let mut q = chord(&[60], 0, SIXTEENTH);
        q.notes.edit()[0].velocity = 100.0 / 128.0;
        apply_all(&mut q, &prepare(&lv, &Options::default()), &Options::default());
        assert_eq!(q.notes.len(), 1);
        assert_eq!(q.notes[0].velocity, 50.0f32 / 128.0);
        assert_eq!(q.notes[0].pan, 0.5f32);
        assert!(q.notes[0].porta && q.notes[0].slide); // the pattern's slide flag; its porta toggles the held note's
        let half = Options { strength: [64, 64, 128, 128, 128, 128], ..Default::default() }; // PAN VEL at 50 %
        let mut r = chord(&[60], 0, SIXTEENTH);
        r.notes.edit()[0].velocity = 100.0 / 128.0;
        apply_all(&mut r, &prepare(&lv, &half), &half);
        assert_eq!(r.notes[0].velocity, 75.0f32 / 128.0);
        assert_eq!(r.notes[0].pan, 0.25f32);
        assert_eq!(detail::blend(1, 100, 50, 64), 75);
        assert_eq!(detail::blend(0, 64, 96, 128), 96);
        assert_eq!(detail::blend(0, 120, 128, 128), 128); // clamped to FL's range
        assert_eq!(detail::blend(5, 120, 120, 0), 120);
    }

    #[test]
    fn only_the_chosen_notes_and_groups() {
        // channel 1's chord is not chosen: it stays as it is
        let mut p = chord(&[60, 64, 67], 0, 3 * SIXTEENTH);
        p = chord_ch(&[40], 0, 3 * SIXTEENTH, 1, p);
        let chosen: Vec<i32> = (0..p.notes.len() as i32).filter(|&i| p.notes[i as usize].channel == 0).collect();
        let o = Options { group_notes: true, ..Default::default() };
        let added = apply(&mut p, &chosen, &prepare(&score(&[60, 61, 62]), &o), &o);
        assert_eq!(added.len(), 3);
        assert_eq!(p.notes.len(), 4);
        assert_eq!(
            p.notes.iter().filter(|n| n.channel == 1 && n.key == 40 && n.length == 3 * SIXTEENTH).count(),
            1
        );
        // Group notes: each source note gets its own new group, its copies share it
        let groups: std::collections::HashSet<i32> = added.iter().map(|&i| p.notes[i as usize].group).collect();
        assert_eq!(groups.len(), 3);
        assert!(!groups.contains(&0));
        // no pattern / no notes: nothing happens
        let mut same = chord(&[60], 0, SIXTEENTH);
        assert!(apply_all(&mut same, &Prepared::default(), &Options::default()).is_empty());
        assert_eq!(same.notes.len(), 1);
    }

    #[test]
    fn reads_fl_arpeggiator_scores() {
        // an .fsc as FL writes it (prtools::writeScore), read back and prepared: FL's 1 2 3 at LYNX's PPQ
        let mut notes = Vec::new();
        for k in 0..3 {
            notes.push(Note { start: k * SIXTEENTH, length: SIXTEENTH, key: (60 + k) as i32, ..Default::default() });
        }
        let bytes = write_score(&notes);
        let parsed = parse_score(&bytes).expect("write_score output parses");
        let prepared = prepare(&parsed, &Options::default());
        assert_eq!(prepared.loop_ticks, 3 * SIXTEENTH);
        assert_eq!(prepared.steps.len(), 3);
        assert_eq!(prepared.steps[2].key, 62);
    }
}
