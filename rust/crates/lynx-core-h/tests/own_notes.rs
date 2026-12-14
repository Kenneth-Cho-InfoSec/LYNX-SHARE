//! Ported from `tests/Own190ksTests.inc` (the `EchoGuard` test).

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
