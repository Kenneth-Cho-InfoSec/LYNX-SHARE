//! Ported from `tests/Own190ksTests.inc` (the `EchoGuard` test), plus edge
//! cases read from the C++ `core/OwnNotes.h` (the `own = ... > window` test,
//! the stored `now + 1`, `ownOn`, and the key range).

use lynx_core_h::own_notes::EchoGuard;

#[test]
fn echo_guard_keeps_the_plugins_own_notes_and_drops_the_echo_of_its_input() {
    let mut g = EchoGuard::new();
    let window = 2400; // 50 ms at 48 kHz
    // a pad clicked: its note on and off are the plugin's own
    assert!(g.note_out(36, true, 1000, window));
    assert!(g.note_out(36, false, 1500, window));
    // a note the host sent (the pattern, a MIDI keyboard) that a "MIDI thru" plugin passes on: not its own, nor its off
    g.note_in(38, 5000);
    assert!(!g.note_out(38, true, 5000, window));
    assert!(!g.note_out(38, true, 5000 + window, window)); // (a plugin that delays it by up to 50 ms)
    assert!(!g.note_out(38, false, 9000, window));
    // the same pad clicked later than 50 ms after the host's note: its own again
    assert!(g.note_out(38, true, 5000 + window + 1, window));
    assert!(g.note_out(38, false, 20000, window));
    // a stray note off (no note on of its own before): nothing to record
    assert!(!g.note_out(40, false, 20000, window));
    // out-of-range keys are ignored
    assert!(!g.note_out(128, true, 0, window));
    g.note_in(-1, 0);
}

#[test]
fn echo_window_is_strict_and_an_out_before_its_in_is_an_echo() {
    let mut g = EchoGuard::new();
    let window = 100;
    g.note_in(60, 1000);
    // exactly `window` samples later is still an echo: C++ tests `now - in > window`
    assert!(!g.note_out(60, true, 1000 + window, window));
    // one sample past the window is the plugin's own
    assert!(g.note_out(60, true, 1000 + window + 1, window));
    // a note out whose clock is before the note in (negative age) never beats the window
    g.note_in(62, 1000);
    assert!(!g.note_out(62, true, 999, window));
    // the in sample is stored as `now + 1`, so a note in at i64::MIN is not "never" and still echoes
    g.note_in(64, i64::MIN);
    assert!(!g.note_out(64, true, i64::MIN, window));
}

#[test]
fn echo_guard_keeps_one_verdict_per_note_on_and_only_for_keys_0_to_127() {
    let mut g = EchoGuard::new();
    let window = 10;
    // a second note in for the same key replaces the first (the guard stores only the last)
    g.note_in(70, 500);
    g.note_in(70, 900);
    assert!(!g.note_out(70, true, 905, window));
    assert!(g.note_out(70, true, 2000, window));
    // the note off repeats its note on's verdict, then is cleared: a second off records nothing
    assert!(g.note_out(70, false, 2001, window));
    assert!(!g.note_out(70, false, 2002, window));
    // an echoed note on makes its note off an echo too
    g.note_in(72, 3000);
    assert!(!g.note_out(72, true, 3000, window));
    assert!(!g.note_out(72, false, 3001, window));
    // keys 0 and 127 are valid; out-of-range note ins are dropped
    g.note_in(128, 0);
    g.note_in(-1, 0);
    assert!(g.note_out(0, true, 0, window));
    assert!(g.note_out(127, true, 0, window));
    assert!(g.note_out(127, false, 0, window)); // its own on makes its off own
}
