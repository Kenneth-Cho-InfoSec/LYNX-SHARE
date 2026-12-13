//! The lifecycle decisions of `src/ui/AdrWindow.cpp` as data: what the transport buttons do, the record options it
//! sets, what finishing restores, and which clips a take added.
//!
//! The panel, the engine calls and the widgets are the host's; the ADR session model is `lynx-core::adr`.

/// The ADR transport mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Rehearse,
    Record,
    Playback,
}

/// What a transport button press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAction {
    /// A cycle is running: the press stops it.
    Stop,
    /// No cue is selected: say "Add a cue first".
    NoCue,
    /// Recording was asked for but no insert is armed: say "Arm a mixer insert".
    NeedArmedInsert,
    /// Arm `insert` first, then start.
    ArmAndStart(i32),
    /// Start the cycle.
    Start,
}

/// `AdrPanel::start`: a press during a cycle stops it; otherwise the cue and (for recording) the armed insert decide.
pub fn start_action(
    mode: Mode,
    has_cue: bool,
    requested: Mode,
    record_insert: i32,
    insert_armed: bool,
    any_armed: bool,
) -> StartAction {
    if mode != Mode::Idle {
        return StartAction::Stop;
    }
    if !has_cue {
        return StartAction::NoCue;
    }
    if requested == Mode::Record {
        if record_insert > 0 && !insert_armed {
            return StartAction::ArmAndStart(record_insert);
        }
        if !any_armed {
            return StartAction::NeedArmedInsert;
        }
    }
    StartAction::Start
}

/// The record options a recording cycle sets (the fields the panel changes; the rest stay as saved).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordOptions {
    pub record_audio: bool,
    pub record_notes: bool,
    pub record_automation: bool,
    pub ask_what_to_record: bool,
    pub count_in_bars: i32,
    pub wait_for_input: bool,
    pub pre_roll_seconds: f64,
    /// -1 with cycle: to the loop's end.
    pub post_roll_seconds: f64,
    pub punch_loop_region: bool,
    pub loop_record: bool,
    pub pre_roll_bars: i32,
    pub post_roll_bars: i32,
}

/// `start (Mode::record)`'s options: audio only, the cue's pre-roll, cycle or punch, no count-in.
pub fn record_options(pre_roll: f64, post_roll: f64, cycle: bool) -> RecordOptions {
    RecordOptions {
        record_audio: true,
        record_notes: false,
        record_automation: false,
        ask_what_to_record: false,
        count_in_bars: 0,
        wait_for_input: false,
        pre_roll_seconds: pre_roll,
        post_roll_seconds: if cycle { -1.0 } else { post_roll },
        punch_loop_region: !cycle,
        loop_record: cycle,
        pre_roll_bars: 0,
        post_roll_bars: 0,
    }
}

/// What `finish` does, by the mode that was running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinishEffects {
    pub stop_recording: bool,
    pub restore_options: bool,
    pub restore_loop_and_mode: bool,
    pub collect_takes: bool,
}

/// `AdrPanel::finish`: everything is restored; a recording also stops and collects its takes.
pub fn finish_effects(was: Mode) -> FinishEffects {
    FinishEffects {
        stop_recording: was == Mode::Record,
        restore_options: true,
        restore_loop_and_mode: true,
        collect_takes: was == Mode::Record,
    }
}

/// The clips a take added: audio clips with a new uid (or, uid 0, at or after the old count).
pub fn fresh_take_clips(clips: &[(u64, bool)], before: &[u64], before_count: usize) -> Vec<usize> {
    clips
        .iter()
        .enumerate()
        .filter(|(i, (uid, audio))| *audio && (*uid == 0 && *i >= before_count || *uid != 0 && !before.contains(uid)))
        .map(|(i, _)| i)
        .collect()
}

/// The combo id of an insert choice: "(none)" is 1, insert `i` is `i + 2`.
pub fn insert_choice_id(insert: i32) -> i32 {
    if insert >= 1 { insert + 2 } else { 1 }
}

/// The insert choices: "(none)", then every mixer insert but the Master.
pub fn insert_choices(names: &[String]) -> Vec<(String, i32)> {
    let mut out = vec![("(none)".to_string(), 1)];
    for (i, name) in names.iter().enumerate().skip(1) {
        out.push((if name.is_empty() { format!("Insert {i}") } else { format!("Insert {i} - {name}") }, i as i32 + 2));
    }
    out
}

/// What the panel enables with the selected cue (line, character, notes, in, out, delete, rehearse, record, play).
pub const CUE_BUTTONS: usize = 9;

pub fn cue_buttons_enabled(has_cue: bool) -> [bool; CUE_BUTTONS] {
    [has_cue; CUE_BUTTONS]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_during_a_cycle_stops_it() {
        assert_eq!(start_action(Mode::Record, true, Mode::Playback, 0, false, false), StartAction::Stop);
        assert_eq!(start_action(Mode::Idle, false, Mode::Rehearse, 0, false, false), StartAction::NoCue);
        assert_eq!(start_action(Mode::Idle, true, Mode::Record, 3, false, false), StartAction::ArmAndStart(3));
        assert_eq!(start_action(Mode::Idle, true, Mode::Record, 0, false, false), StartAction::NeedArmedInsert);
        assert_eq!(start_action(Mode::Idle, true, Mode::Record, 3, true, true), StartAction::Start);
        assert_eq!(start_action(Mode::Idle, true, Mode::Rehearse, 0, false, false), StartAction::Start);
        // an armed insert elsewhere is enough
        assert_eq!(start_action(Mode::Idle, true, Mode::Record, 0, false, true), StartAction::Start);
    }

    #[test]
    fn record_options_and_finish() {
        let o = record_options(2.0, 3.0, false);
        assert!(o.record_audio && !o.record_notes && !o.record_automation);
        assert_eq!(o.pre_roll_seconds, 2.0);
        assert_eq!(o.post_roll_seconds, 3.0);
        assert!(o.punch_loop_region && !o.loop_record);
        let c = record_options(2.0, 3.0, true);
        assert_eq!(c.post_roll_seconds, -1.0);
        assert!(!c.punch_loop_region && c.loop_record);
        assert_eq!(
            finish_effects(Mode::Record),
            FinishEffects { stop_recording: true, restore_options: true, restore_loop_and_mode: true, collect_takes: true }
        );
        assert!(!finish_effects(Mode::Playback).stop_recording);
    }

    #[test]
    fn takes_and_choices() {
        let clips = [(1, true), (2, false), (0, true), (0, true), (3, true)];
        assert_eq!(fresh_take_clips(&clips, &[1, 2], 3), vec![3, 4]);
        assert_eq!(fresh_take_clips(&clips, &[1, 2, 3], 3), vec![3]);
        assert_eq!(insert_choice_id(-1), 1);
        assert_eq!(insert_choice_id(0), 1);
        assert_eq!(insert_choice_id(1), 3);
        let choices = insert_choices(&["Master".into(), "Bass".into(), "".into()]);
        assert_eq!(choices, vec![("(none)".into(), 1), ("Insert 1 - Bass".into(), 3), ("Insert 2".into(), 4)]);
        assert_eq!(cue_buttons_enabled(true), [true; CUE_BUTTONS]);
        assert_eq!(cue_buttons_enabled(false), [false; CUE_BUTTONS]);
    }
}
