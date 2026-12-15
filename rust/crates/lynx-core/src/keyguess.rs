//! "Guess from notes" for the project key (round 184a S11, design §3.1): which key the song's notes are in. A
//! pitch-class histogram of every pattern note, weighted by length, is scored against each common scale (the Key
//! menu's first entries, `crate::projectkey::common_first`) on each of the 12 roots: the share of the notes in the
//! scale, plus a bonus for the notes on the root and its fifth (that is what tells C major from A minor, or D Dorian,
//! on the same notes). Percussion is left out: a channel that only ever plays one key (FL's step sequencer puts every
//! step on C5) is a drum sound, not a pitch. Port of `core/KeyGuess.h`; it reads the song and changes nothing.

use std::collections::HashSet;

use crate::projectkey::{self, Key};
use crate::song::song::Song;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidate {
    pub key: Key,
    pub score: f32,
    pub notes_in_scale: i32, // pitched notes whose key is in the scale ("%d of %d notes in scale")
    pub notes: i32,          // pitched notes counted
}

/// How many of the common scales are tried (Major, Minor, the pentatonics, Blues, Harmonic minor, Dorian,
/// Mixolydian, Phrygian, Lydian: the ten the Key menu lists first).
pub const COMMON_SCALES: i32 = 10;

/// The channels whose notes count: those with at least two different keys over the whole song (a drum sound plays one).
pub fn pitched_channels(song: &Song) -> Vec<bool> {
    let mut keys: Vec<HashSet<i32>> = vec![HashSet::new(); song.channels.size()];
    for p in &song.patterns {
        for n in p.notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < keys.len() && keys[n.channel as usize].len() < 2 {
                keys[n.channel as usize].insert(n.key);
            }
        }
    }
    keys.iter().map(|k| k.len() >= 2).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Histogram {
    pub weight: [f64; 12], // note length in ticks per pitch class
    pub keys: Vec<i32>,    // every pitched, unmuted note's key
    pub total: f64,
}

pub fn histogram(song: &Song) -> Histogram {
    let mut h = Histogram::default();
    let pitched = pitched_channels(song);
    for p in &song.patterns {
        for n in p.notes.iter() {
            if n.muted || n.channel < 0 || n.channel as usize >= pitched.len() || !pitched[n.channel as usize] {
                continue;
            }
            let w = n.length.max(1) as f64;
            h.weight[n.key.rem_euclid(12) as usize] += w;
            h.total += w;
            h.keys.push(n.key);
        }
    }
    h
}

/// The best `count` keys for the histogram, best first. Empty when there is no pitched note.
pub fn guess_histogram(h: &Histogram, count: i32) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = Vec::new();
    if h.total <= 0.0 {
        return all;
    }
    let order = projectkey::common_first();
    let scales = COMMON_SCALES.min(order.len() as i32);
    for s in 0..scales {
        let fl_scale = order[s as usize];
        for root in 0..12 {
            let key = Key { root, fl_scale };
            let degrees = projectkey::intervals(&key);
            let mut inside = 0.0;
            for d in degrees {
                inside += h.weight[((root + d) % 12) as usize];
            }
            let has_fifth = degrees.contains(&7);
            let tonic = h.weight[root as usize] + if has_fifth { 0.5 * h.weight[((root + 7) % 12) as usize] } else { 0.0 };
            let mut c = Candidate { key, ..Default::default() };
            // in-scale share first; the tonic decides between scales with the same notes; a hair for the menu's order
            // (Major before its pentatonic when the notes fit both)
            c.score = (inside / h.total + 0.3 * tonic / h.total - 0.0001 * s as f64) as f32;
            c.notes = h.keys.len() as i32;
            for k in &h.keys {
                if projectkey::contains(&key, *k) {
                    c.notes_in_scale += 1;
                }
            }
            all.push(c);
        }
    }
    // std::stable_sort, best first
    all.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    if (all.len() as i32) > count {
        all.truncate(count.max(0) as usize);
    }
    all
}

pub fn guess(song: &Song) -> Vec<Candidate> {
    guess_histogram(&histogram(song), 3)
}

pub fn guess_count(song: &Song, count: i32) -> Vec<Candidate> {
    guess_histogram(&histogram(song), count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projectkey;
    use crate::song::meter::PPQ;
    use crate::song::note::Note;
    use crate::song::pattern::Pattern;

    fn scale_index(name: &str) -> i32 {
        // notetools::flReferenceScales() lookup, as in KeyGuess184aTests.inc
        projectkey::fl_reference_scales()
            .iter()
            .position(|s| s.name == name)
            .map(|i| i as i32)
            .unwrap_or(-1)
    }

    // keyguess184a::songOf: one pattern on channel 0; channel 1 plays a kick on one key (percussion).
    fn song_of(keys: &[i32], len: i64) -> Song {
        let mut s = Song::default();
        s.channels.push(Default::default());
        s.channels.push(Default::default());
        let mut p = Pattern::default();
        let mut t = 0;
        for k in keys {
            p.notes.push(Note { channel: 0, key: *k, start: t, length: len, ..Default::default() });
            t += len;
        }
        for i in 0..16 {
            // a four-on-the-floor kick on C5, never a pitch
            p.notes.push(Note { channel: 1, key: 61, start: i * PPQ, length: PPQ / 4, ..Default::default() });
        }
        s.patterns.push(p);
        s
    }

    fn song_of_default_len(keys: &[i32]) -> Song {
        song_of(keys, PPQ)
    }

    // simple184a_keyguess_major_minor_modes (KeyGuess184aTests.inc)
    #[test]
    fn major_minor_modes() {
        let major = scale_index("Major (Ionian)");
        let minor = scale_index("Minor Natural (Aeolian)");
        let dorian = scale_index("Other Dorian");
        let mixolydian = scale_index("Other Mixolydian");
        let harmonic = scale_index("Minor Harmonic");
        assert!(major >= 0 && minor >= 0 && dorian >= 0 && mixolydian >= 0 && harmonic >= 0);

        // C major: the scale up and down, starting and ending on C, with C and G held longest
        let s = song_of_default_len(&[60, 62, 64, 65, 67, 69, 71, 72, 67, 64, 60, 60, 67]);
        let g = guess(&s);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].key, Key { root: 0, fl_scale: major });
        assert_eq!((g[0].notes, g[0].notes_in_scale), (13, 13)); // the kick is not counted
        assert!(g[0].score > g[1].score);

        // A minor: the same notes, on A and E
        let s = song_of_default_len(&[57, 59, 60, 62, 64, 65, 67, 69, 64, 60, 57, 57, 64, 45, 45]);
        assert_eq!(guess(&s)[0].key, Key { root: 9, fl_scale: minor });

        // D Dorian: D minor with a B natural, centred on D
        let s = song_of_default_len(&[62, 64, 65, 67, 69, 71, 72, 74, 69, 71, 62, 62, 50, 50, 57]);
        assert_eq!(guess(&s)[0].key, Key { root: 2, fl_scale: dorian });

        // G Mixolydian: G major with F natural, centred on G
        let s = song_of_default_len(&[55, 57, 59, 60, 62, 64, 65, 67, 65, 62, 55, 55, 43, 43, 62]);
        assert_eq!(guess(&s)[0].key, Key { root: 7, fl_scale: mixolydian });

        // E harmonic minor: E minor with D#
        let s = song_of_default_len(&[52, 54, 55, 57, 59, 60, 63, 64, 63, 64, 59, 52, 40, 40, 59]);
        let g = guess(&s);
        assert_eq!(g[0].key, Key { root: 4, fl_scale: harmonic });
        assert_eq!(g[0].notes_in_scale, g[0].notes);
    }

    // simple184a_keyguess_edges (KeyGuess184aTests.inc)
    #[test]
    fn edges() {
        // nothing pitched: no guess
        assert!(guess(&Song::default()).is_empty());
        assert!(guess(&song_of_default_len(&[])).is_empty());

        // a wrong note is counted out of the total, not dropped
        let s = song_of_default_len(&[60, 62, 64, 65, 67, 69, 71, 72, 60, 61]);
        let g = guess_count(&s, 5);
        assert_eq!(g.len(), 5);
        assert_eq!(g[0].key.root, 0);
        assert_eq!((g[0].notes, g[0].notes_in_scale), (10, 9));

        // muted notes are skipped; longer notes weigh more (a held A over short Cs makes A the centre)
        let mut s = song_of_default_len(&[60, 64, 67, 69, 72]);
        for n in s.patterns[0].notes.edit().iter_mut() {
            if n.channel == 0 && n.key == 72 {
                n.muted = true;
            }
        }
        assert_eq!(histogram(&s).keys.len(), 4);
        let mut s = song_of(&[57, 60, 64, 57, 62, 65, 57, 59, 64], PPQ / 4);
        for n in s.patterns[0].notes.edit().iter_mut() {
            if n.channel == 0 && n.key == 57 {
                n.length = 4 * PPQ;
            }
        }
        let g = guess(&s);
        assert_eq!(g[0].key.root, 9);
        // the guess never changes the song
        let before = s.scale_highlight;
        guess(&s);
        assert_eq!(s.scale_highlight, before);
        // count 0
        assert!(guess_count(&s, 0).is_empty());
    }
}
