//! Ported from `tests/Donate190fqTests.inc` (the `SupportNote.h` rules; the app / file / menu checks stay
//! in C++).

use lynx_core_h::support_note::{
    can_show_now, choose, count_start, from_text, note_shown, quiet_environment, set_show, to_text, Choice,
    Moment, State,
};

// n starts of a person's app; the start at which the note was due, or -1
fn starts_until_shown(s: &mut State, max_starts: i32) -> i32 {
    for k in 1..=max_starts {
        if count_start(s, false) {
            note_shown(s);
            return k;
        }
    }
    -1
}

#[test]
fn the_tenth_start_shows_the_note_once() {
    let mut s = State::default();
    assert!(s.launches == 0 && s.next_at == 10 && s.show);
    for _ in 1..=9 {
        assert!(!count_start(&mut s, false));
    }
    assert_eq!(s.launches, 9);
    assert!(count_start(&mut s, false)); // the 10th
    note_shown(&mut s);
    assert_eq!(s.next_at, 40);
    // the card left without an answer: like Not now, starts 11..39 are quiet, the 40th shows it again
    for _ in 11..=39 {
        assert!(!count_start(&mut s, false));
    }
    assert!(count_start(&mut s, false));
    assert_eq!(s.launches, 40);
}

#[test]
fn not_now_waits_thirty_more_starts() {
    let mut s = State::default();
    assert_eq!(starts_until_shown(&mut s, 100), 10);
    choose(&mut s, Choice::NotNow);
    assert!(s.next_at == 40 && s.show);
    assert_eq!(starts_until_shown(&mut s, 100), 30); // start 40
    choose(&mut s, Choice::NotNow);
    assert_eq!(starts_until_shown(&mut s, 100), 30); // start 70
    assert_eq!(s.launches, 70);
}

#[test]
fn dont_show_again_and_support_mean_never() {
    for c in [Choice::Never, Choice::Support] {
        let mut s = State::default();
        assert_eq!(starts_until_shown(&mut s, 100), 10);
        choose(&mut s, c);
        assert!(!s.show);
        assert_eq!(starts_until_shown(&mut s, 5000), -1);
        assert_eq!(s.launches, 5010); // (still counted)
    }
}

#[test]
fn the_settings_box_off_means_never_and_on_counts_from_now() {
    let mut s = State::default();
    set_show(&mut s, false);
    assert_eq!(starts_until_shown(&mut s, 1000), -1);
    assert_eq!(s.launches, 1000);
    set_show(&mut s, true); // on again: not at the very next start, 30 starts later
    assert!(s.show && s.next_at == 1030);
    assert_eq!(starts_until_shown(&mut s, 100), 30);
    // on again before the first mark was passed: the mark stays
    let mut fresh = State::default();
    set_show(&mut fresh, false);
    for _ in 0..3 {
        count_start(&mut fresh, false);
    }
    set_show(&mut fresh, true);
    assert_eq!(fresh.next_at, 10);
    assert_eq!(starts_until_shown(&mut fresh, 100), 7);
}

#[test]
fn test_and_ci_runs_never_count_or_show() {
    let mut s = State::default();
    for _ in 0..1000 {
        assert!(!count_start(&mut s, true));
    }
    assert_eq!(s, State::default());
    assert!(quiet_environment(true, "", "", "")); // LYNX_TEST_MODE
    assert!(quiet_environment(false, "true", "", "")); // CI=true
    assert!(quiet_environment(false, "1", "", ""));
    assert!(quiet_environment(false, "", "true", "")); // GITHUB_ACTIONS
    assert!(quiet_environment(false, "", "", "1")); // LYNX_NO_SUPPORT_NOTE
    assert!(!quiet_environment(false, "", "", "")); // a person's start
    assert!(!quiet_environment(false, "0", "false", "0"));
}

#[test]
fn the_card_waits_for_a_quiet_moment() {
    assert!(can_show_now(&Moment::new()));
    assert!(!can_show_now(&Moment {
        dialog_open: true,
        window_showing: true,
        ..Moment::default()
    }));
    assert!(!can_show_now(&Moment {
        playing: true,
        window_showing: true,
        ..Moment::default()
    }));
    assert!(!can_show_now(&Moment {
        recording: true,
        window_showing: true,
        ..Moment::default()
    }));
    assert!(!can_show_now(&Moment::default())); // minimised
}

#[test]
fn state_round_trips_and_survives_a_broken_file() {
    let s = State {
        launches: 57,
        next_at: 70,
        show: false,
    };
    assert_eq!(to_text(&s), "launches=57\nnext=70\nshow=0\n");
    assert_eq!(from_text(&to_text(&s)), s);
    assert_eq!(
        from_text("launches=12\r\nnext=40\r\nshow=1\r\n"),
        State {
            launches: 12,
            next_at: 40,
            show: true
        }
    );
    assert_eq!(from_text(""), State::default());
    assert_eq!(
        from_text("garbage\nlaunches=x\nnext=-4\nother=1"),
        State::default()
    );
    assert_eq!(
        from_text("show=0"),
        State {
            launches: 0,
            next_at: 10,
            show: false
        }
    );
}
