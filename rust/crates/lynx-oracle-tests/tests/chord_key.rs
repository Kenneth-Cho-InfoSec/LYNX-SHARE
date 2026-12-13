//! Translation of `tests/ChordKey190tyTests.inc` (round 190ty, issue #369): the Chord helper reads the key
//! from the selected chord and the chords before it, with the scale hint; the selected chord's root no longer
//! forces the tonic (core/ModalHelper.h).

use lynx_platform::modal_helper::{
    analyse, borrowed_chords, movement, numeral, numeral_figure, related_keys, spell_in, spelled_name, Analysis,
    KeyHint, Mode, Quality, Scale,
};
use lynx_platform::piano_roll_tools::Chord;
use lynx_core::notenames::Style;

fn ch(root: i32, intervals: &[i32]) -> Vec<i32> {
    intervals.iter().map(|i| root + i).collect()
}
fn maj(root: i32) -> Vec<i32> { ch(root, &[0, 4, 7]) }
fn mnr(root: i32) -> Vec<i32> { ch(root, &[0, 3, 7]) }
fn dom7(root: i32) -> Vec<i32> { ch(root, &[0, 4, 7, 10]) }
fn min7(root: i32) -> Vec<i32> { ch(root, &[0, 3, 7, 10]) }
fn maj7(root: i32) -> Vec<i32> { ch(root, &[0, 4, 7, 11]) }
fn is(a: &Analysis, tonic: i32, mode: Mode) -> bool {
    a.valid && a.key.tonic == tonic && a.key.mode == mode
}
fn figure(a: &Analysis) -> String { numeral_figure(&a.key, &a.chord, a.quality) }

#[test]
fn chordkey190ty_issue369_c_f_dm7_is_c_major_ii7() {
    // the issue's progression: C, F, then Dm7 selected (D5 F5 A5 C6) — C Ionian, Dm7 = ii7 (it read D Dorian, i)
    let a = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], None, None, None);
    assert!(is(&a, 0, Mode::Ionian) && a.context_chords == 2);
    assert_eq!(numeral(&a.key, a.chord.root, a.quality), "ii");
    assert_eq!(figure(&a), "ii7");
    assert_eq!(spelled_name(&spell_in(&a.key, a.chord.root, a.quality), Style::English), "D");
    assert!(a.runner_up.is_some() && a.score > a.runner_up_score);
    // the same with the issue's own scale set (C Major in the Piano roll): C Ionian, by a wider margin
    let hinted = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11])), None, None);
    assert!(is(&hinted, 0, Mode::Ionian) && hinted.hinted && hinted.score - hinted.runner_up_score > a.score - a.runner_up_score);
    // the related keys and the borrowed chords follow the inferred key: C's parallel minor first, borrowings as C's
    let keys = related_keys(&a);
    assert!(!keys.is_empty() && keys[0].scale.tonic == 0 && keys[0].scale.mode == Mode::Aeolian);
    let chords = borrowed_chords(&a, &keys[0]);
    assert!(!chords.is_empty() && chords[0].numeral == "iv" && chords[0].chord.root == 5);
    // the movement stays from the selected chord's root (D → F: up a minor 3rd)
    assert!(!chords.is_empty() && chords[0].movement.up == 3);
    // the screenshot's own voicings: Cmaj9 (C5 E5 G5 B5 D6), Fmaj9 (F5 A5 C6 E6 G6), Dm9 selected (D5 F5 A5 C6 E6)
    let shot = analyse(&[62, 65, 69, 72, 76], &[vec![60, 64, 67, 71, 74], vec![65, 69, 72, 76, 79]], None, None, None);
    assert!(is(&shot, 0, Mode::Ionian) && numeral(&shot.key, shot.chord.root, shot.quality) == "ii");
    // the header's "the selected chord's root" keeps the helper's first rule: D as the tonic, Dm7 = i7
    let from_chord = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], None, Some(2), None);
    assert!(from_chord.key.tonic == 2 && from_chord.forced_tonic && figure(&from_chord) == "i7");
}

#[test]
fn chordkey190ty_minor_key_with_its_dominant() {
    // Am Dm E7: A minor (Aeolian with the harmonic minor's raised 7th), E7 = V7
    let a = analyse(&dom7(64), &[mnr(57), mnr(62)], None, None, None);
    assert!(is(&a, 9, Mode::Aeolian) && figure(&a) == "V7");
    // the Andalusian cadence Am G F E: A minor, E = V
    let a = analyse(&maj(64), &[mnr(57), maj(55), maj(53)], None, None, None);
    assert!(is(&a, 9, Mode::Aeolian) && numeral(&a.key, a.chord.root, a.quality) == "V");
    // A7 → Dm: the V → i cadence makes D minor
    assert!(is(&analyse(&mnr(62), &[dom7(57)], None, None, None), 2, Mode::Aeolian));
}

#[test]
fn chordkey190ty_mixolydian_choice_documented() {
    // C B♭ F (F selected): C Mixolydian — I ♭VII IV, the same numerals as C major with a borrowed ♭VII. LYNX picks the
    // mode whose notes hold every chord (B♭ is Mixolydian's own 7th); a C major scale set turns it into C Ionian.
    let a = analyse(&maj(65), &[maj(60), maj(58)], None, None, None);
    assert!(is(&a, 0, Mode::Mixolydian) && numeral(&a.key, a.chord.root, a.quality) == "IV");
    assert_eq!(numeral(&a.key, 10, Quality::Major), "\u{266d}VII");
    let hinted = analyse(&maj(65), &[maj(60), maj(58)], Some(KeyHint::from_scale(&Scale::new(0, Mode::Ionian))), None, None);
    assert!(is(&hinted, 0, Mode::Ionian) && numeral(&hinted.key, hinted.chord.root, hinted.quality) == "IV");
    assert_eq!(numeral(&hinted.key, 10, Quality::Major), "\u{266d}VII");
    // B♭ F C (C selected) ends on F major's V: F Ionian (no first-chord C to say otherwise)
    let a = analyse(&maj(60), &[maj(58), maj(65)], None, None, None);
    assert!(is(&a, 5, Mode::Ionian) && numeral(&a.key, a.chord.root, a.quality) == "V");
}

#[test]
fn chordkey190ty_common_progressions() {
    // Am F G C (the discussion's mockup): C Ionian, C = I (the G → C cadence)
    assert!(is(&analyse(&maj(60), &[mnr(57), maj(53), maj(55)], None, None, None), 0, Mode::Ionian));
    // ii V I: Dm7 G7 Cmaj7 — C Ionian, Cmaj7 = Imaj7; Dm7 G7 alone — G7 is C's V7 (a dominant 7th never reads as the tonic)
    let a = analyse(&maj7(60), &[min7(62), dom7(55)], None, None, None);
    assert!(is(&a, 0, Mode::Ionian) && figure(&a) == "Imaj7");
    let a = analyse(&dom7(55), &[min7(62)], None, None, None);
    assert!(is(&a, 0, Mode::Ionian) && figure(&a) == "V7");
    // C F G Dm: C Ionian, Dm = ii
    assert!(is(&analyse(&mnr(62), &[maj(60), maj(65), maj(67)], None, None, None), 0, Mode::Ionian));
    // Cm A♭ B♭: C Aeolian
    assert!(is(&analyse(&maj(58), &[mnr(60), maj(56)], None, None, None), 0, Mode::Aeolian));
    // a lone chord: its own major or natural minor (equal evidence: Ionian / Aeolian over the modes)
    assert!(is(&analyse(&maj(60), &[], None, None, None), 0, Mode::Ionian));
    assert!(is(&analyse(&mnr(62), &[], None, None, None), 2, Mode::Aeolian));
    // the diminished sevenths' figures: Bø7 in C = viiø7, G♯°7 in A harmonic minor = vii°7
    let half_dim = Chord::new(11, &[0, 3, 6, 10]);
    let full_dim = Chord::new(8, &[0, 3, 6, 9]);
    assert_eq!(numeral_figure(&Scale::new(0, Mode::Ionian), &half_dim, Quality::Diminished), "vii\u{00f8}7");
    assert_eq!(numeral_figure(&Scale::new(9, Mode::HarmonicMinor), &full_dim, Quality::Diminished), "vii\u{00b0}7");
}

#[test]
fn chordkey190ty_scale_hint_decides_ambiguity() {
    let c_major = KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]);
    let a_minor = KeyHint::new(9, vec![0, 2, 3, 5, 7, 8, 10]);
    // F G: C major's IV V without a hint; with A minor set, A minor's VI VII; with C major set, C's IV V
    assert!(is(&analyse(&maj(67), &[maj(65)], None, None, None), 0, Mode::Ionian));
    assert!(is(&analyse(&maj(67), &[maj(65)], Some(a_minor.clone()), None, None), 9, Mode::Aeolian));
    assert!(is(&analyse(&maj(67), &[maj(65)], Some(c_major.clone()), None, None), 0, Mode::Ionian));
    // Am F C G (G selected): the hint picks between the relative keys
    let loop_ = vec![mnr(57), maj(53), maj(60)];
    assert!(is(&analyse(&maj(55), &loop_, Some(c_major.clone()), None, None), 0, Mode::Ionian));
    assert!(is(&analyse(&maj(55), &loop_, Some(a_minor.clone()), None, None), 9, Mode::Aeolian));
    // clear evidence wins over a hint: D G A Bm with C major set stays D major
    assert!(is(&analyse(&mnr(59), &[maj(62), maj(67), maj(69)], Some(c_major.clone()), None, None), 2, Mode::Ionian));
    // and Am Dm E7 with C major set is still A minor (the relative key's notes are a hint too)
    assert!(is(&analyse(&dom7(64), &[mnr(57), mnr(62)], Some(c_major.clone()), None, None), 9, Mode::Aeolian));
    // a pentatonic hint is a hint too: C major pentatonic makes F G read in C
    assert!(is(&analyse(&maj(67), &[maj(65)], Some(KeyHint::new(0, vec![0, 2, 4, 7, 9])), None, None), 0, Mode::Ionian));
    // an empty hint is no hint
    assert!(!analyse(&maj(67), &[maj(65)], Some(KeyHint::default()), None, None).hinted);
    // a fixed mode still searches the tonic: the Dorian that holds F and G best is D Dorian
    let dorian = analyse(&maj(67), &[maj(65)], None, None, Some(Mode::Dorian));
    assert!(dorian.key.mode == Mode::Dorian && dorian.key.tonic == 2 && dorian.forced_mode);
    // a fixed harmonic minor is read as Aeolian and shown as the harmonic minor
    let hm = analyse(&dom7(64), &[mnr(57), mnr(62)], None, None, Some(Mode::HarmonicMinor));
    assert!(hm.key.tonic == 9 && hm.key.mode == Mode::HarmonicMinor);
}
