//! Translation of `typeahead170b_letters_step_through_the_items_starting_with_them` from
//! `tests/Typeahead170bTests.inc`, against the public `next_type_ahead` in `lynx-core`'s preferences.
//! Skipped: nothing else in that file (its one case is translated whole).

use lynx_core::preferences::next_type_ahead;

fn to_labels(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn typeahead170b_letters_step_through_the_items_starting_with_them() {
    // a categorized menu: headings and separators can't be highlighted
    let labels = to_labels(&["LYNX SHARE", "Echoform", "EQ", "Halo", "", "Misc", "Effector", "exciter", "Pitch Shifter"]);
    let selectable = [false, true, true, true, false, false, true, true, true];
    // "e" from nothing highlighted: the first E, then the next ones (across the headings, as one
    // menu window), wrapping
    assert_eq!(next_type_ahead(&labels, &selectable, -1, 'e'), 1);
    assert_eq!(next_type_ahead(&labels, &selectable, 1, 'e'), 2);
    assert_eq!(next_type_ahead(&labels, &selectable, 2, 'E'), 6);
    assert_eq!(next_type_ahead(&labels, &selectable, 6, 'e'), 7); // (any case)
    assert_eq!(next_type_ahead(&labels, &selectable, 7, 'e'), 1);
    // from an item the mouse highlighted: the next match after it
    assert_eq!(next_type_ahead(&labels, &selectable, 3, 'e'), 6);
    // a heading never takes the highlight ("LYNX SHARE", "Misc")
    assert_eq!(next_type_ahead(&labels, &selectable, -1, 'l'), -1);
    assert_eq!(next_type_ahead(&labels, &selectable, -1, 'm'), -1);
    // the only match stays highlighted, no match does nothing
    assert_eq!(next_type_ahead(&labels, &selectable, 8, 'p'), 8);
    assert_eq!(next_type_ahead(&labels, &selectable, 2, 'z'), -1);
    assert_eq!(next_type_ahead(&labels, &selectable, 2, ' '), -1);
    // leading spaces are skipped, a digit works like a letter
    assert_eq!(next_type_ahead(&to_labels(&["  3x Osc", "BooBass"]), &[true, true], -1, '3'), 0);
    assert_eq!(next_type_ahead(&[], &[], -1, 'a'), -1);
}
