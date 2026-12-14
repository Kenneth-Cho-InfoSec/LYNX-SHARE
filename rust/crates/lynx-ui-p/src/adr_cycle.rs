//! The ADR record cycle and take alignment. Port of the non-drawing logic of `AdrPanel` in
//! `src/ui/AdrWindow.cpp`: the Rehearse / Record / Play cycle (what it saves, what it sets, when
//! it stops and finishes), the monitoring plan (the guide's routing and the beeps) and aligning
//! a take to the guide.
//!
//! Dialogue alignment itself is `lynx-engine-i`'s port of `core/DialogueAlign` (checked: it has
//! it, `lynx-core-j` does not), reused here. The engine transport, the sample library, the WAV
//! writer and the worker thread are the host.

use std::collections::HashSet;
use std::sync::Arc;

use lynx_core::adr::{self, AdrCue, AdrSettings, Status};
use lynx_core::song::project::PlayMode;
use lynx_engine_i::dialogue_align::{self, Map, Options};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Idle,
    Rehearse,
    Record,
    Playback,
}

// The record options the cycle changes (the host maps them to the engine's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordOptions {
    pub record_audio: bool,
    pub record_notes: bool,
    pub record_automation: bool,
    pub ask_what_to_record: bool,
    pub count_in_bars: i32,
    pub wait_for_input: bool,
    pub pre_roll_seconds: f64,
    pub post_roll_seconds: f64,
    pub punch_loop_region: bool,
    pub loop_record: bool,
    pub pre_roll_bars: i32,
    pub post_roll_bars: i32,
}

#[derive(Clone, Debug)]
pub struct CycleState {
    pub mode: Mode,
    pub cue: AdrCue,
    pub saved_options: RecordOptions,
    pub saved_loop: (i64, i64),
    pub saved_mode: PlayMode,
    pub before: HashSet<u64>,
    pub before_count: usize,
    pub armed_by_us: i32,
    pub stop_at: f64,
    pub was_playing: bool,
    pub shown_cue_at_playhead: i32,
}

impl Default for CycleState {
    fn default() -> Self {
        Self {
            mode: Mode::Idle,
            cue: AdrCue::default(),
            saved_options: RecordOptions::default(),
            saved_loop: (0, 0),
            saved_mode: PlayMode::default(),
            before: HashSet::new(),
            before_count: 0,
            armed_by_us: -1,
            stop_at: 0.0,
            was_playing: false,
            shown_cue_at_playhead: -2,
        }
    }
}

// What the panel knows when a button starts the cycle.
#[derive(Clone, Debug, Default)]
pub struct StartEnv {
    pub current_cue: Option<AdrCue>,
    pub settings: AdrSettings,
    pub record_options: RecordOptions,
    pub loop_region: (i64, i64),
    pub play_mode: PlayMode,
    pub playlist_uids: Vec<u64>,
    pub record_insert_armed: bool,
    pub any_insert_armed: bool,
    pub in_ticks: i64,
    pub out_ticks: i64,
    pub play_seek_ticks: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StartOutcome {
    // already running: the host stops the engine
    AlreadyRunning,
    // nothing to do; the host shows the message
    NoCue,
    NeedsArmedInsert,
    // set the record options and the loop, arm `insert`, record from `seek_ticks`
    Record { seek_ticks: i64, loop_region: (i64, i64), options: RecordOptions, arm_insert: i32 },
    // play from `seek_ticks`
    Playback { seek_ticks: i64 },
}

pub fn start(state: &mut CycleState, requested: Mode, env: &StartEnv) -> StartOutcome {
    if state.mode != Mode::Idle {
        return StartOutcome::AlreadyRunning;
    }
    let Some(c) = &env.current_cue else {
        return StartOutcome::NoCue;
    };
    state.cue = c.clone();
    state.saved_options = env.record_options.clone();
    state.saved_loop = env.loop_region;
    state.saved_mode = env.play_mode;
    state.before = env.playlist_uids.iter().copied().collect();
    state.before_count = env.playlist_uids.len();
    let st = &env.settings;
    let mut arm_insert = -1;
    if requested == Mode::Record {
        if st.record_insert > 0 && !env.record_insert_armed {
            arm_insert = st.record_insert;
            state.armed_by_us = st.record_insert;
        }
        if !env.any_insert_armed && arm_insert < 0 {
            return StartOutcome::NeedsArmedInsert;
        }
    }
    state.mode = requested;
    state.stop_at = state.cue.out + st.post_roll;
    state.was_playing = false;
    if requested == Mode::Record {
        let options = RecordOptions {
            record_audio: true,
            record_notes: false,
            record_automation: false,
            ask_what_to_record: false,
            count_in_bars: 0,
            wait_for_input: false,
            pre_roll_seconds: st.pre_roll,
            post_roll_seconds: if st.cycle { -1.0 } else { st.post_roll },
            punch_loop_region: !st.cycle,
            loop_record: st.cycle,
            pre_roll_bars: 0,
            post_roll_bars: 0,
        };
        StartOutcome::Record {
            seek_ticks: env.in_ticks,
            loop_region: (env.in_ticks, env.out_ticks),
            options,
            arm_insert,
        }
    } else {
        StartOutcome::Playback { seek_ticks: env.play_seek_ticks }
    }
}

// The guide's routing while rehearsing / recording (headphones) or playing back (muted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideRoute {
    None,
    Mute,
    ToOutput(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorPlan {
    pub guide: GuideRoute,
    pub beep: Option<Vec<f64>>, // the beep times (song seconds); the host makes the channel and clips
    pub beep_output: Option<i32>,
}

pub fn monitor_plan(mode: Mode, settings: &AdrSettings, beeps_available: bool, cue_in: f64) -> MonitorPlan {
    let guide = if settings.guide_insert > 0 {
        if mode == Mode::Playback {
            GuideRoute::Mute
        } else if settings.headphone_output >= 0 {
            GuideRoute::ToOutput(settings.headphone_output)
        } else {
            GuideRoute::None
        }
    } else {
        GuideRoute::None
    };
    let beep = if mode != Mode::Playback && settings.beeps && beeps_available {
        Some(adr::beep_times(cue_in).into_iter().filter(|&t| t >= 0.0).collect())
    } else {
        None
    };
    let beep_output = if beep.is_some() && settings.headphone_output >= 0 { Some(settings.headphone_output) } else { None };
    MonitorPlan { guide, beep, beep_output }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FinishPlan {
    pub was_mode: Mode,
    pub stop_recording: bool,
    pub restore_options: bool,
    pub restore_monitoring: bool,
    pub disarm_insert: i32,
    pub restore_loop: (i64, i64),
    pub restore_mode: PlayMode,
    pub collect_takes: bool,
}

// Ends the cycle: the host restores the transport, the options, the monitoring and the insert,
// then collects the recorded takes.
pub fn finish(state: &mut CycleState) -> FinishPlan {
    let m = state.mode;
    state.mode = Mode::Idle;
    let plan = FinishPlan {
        was_mode: m,
        stop_recording: m == Mode::Record,
        restore_options: true,
        restore_monitoring: true,
        disarm_insert: state.armed_by_us,
        restore_loop: state.saved_loop,
        restore_mode: state.saved_mode,
        collect_takes: m == Mode::Record,
    };
    state.armed_by_us = -1;
    plan
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerAction {
    None,
    Stop,
    Finish,
}

// The 30 Hz tick: stops at the cue's end and finishes when the transport stops.
pub fn timer_tick(state: &mut CycleState, playing: bool, now_seconds: f64) -> TimerAction {
    if state.mode == Mode::Idle {
        return TimerAction::None;
    }
    if playing {
        state.was_playing = true;
    }
    if state.mode != Mode::Record && playing && now_seconds >= state.stop_at {
        return TimerAction::Stop;
    }
    if state.was_playing && !playing {
        return TimerAction::Finish;
    }
    TimerAction::None
}

// The clips a take added: playlist indices (uid 0: everything from beforeCount on).
pub fn fresh_clips(playlist_uids: &[u64], before: &HashSet<u64>, before_count: usize) -> Vec<usize> {
    playlist_uids
        .iter()
        .enumerate()
        .filter(|(i, uid)| if **uid == 0 { *i >= before_count } else { !before.contains(uid) })
        .map(|(i, _)| i)
        .collect()
}

// --- alignment ---------------------------------------------------------------------------------------

// Linear resampling (the C++ AdrWindow helper).
pub fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if (from - to).abs() < 1e-6 || x.is_empty() {
        return x.to_vec();
    }
    let n = (x.len() as f64 * to / from).floor() as usize;
    let mut y = Vec::with_capacity(n);
    for i in 0..n {
        let pos = i as f64 * from / to;
        let k = pos as usize;
        let f = (pos - k as f64) as f32;
        let a = x[k.min(x.len() - 1)];
        let b = x[(k + 1).min(x.len() - 1)];
        y.push(a + (b - a) * f);
    }
    y
}

pub const ANALYSIS_RATE: f64 = 16000.0;

#[derive(Clone, Debug)]
pub struct AlignResult {
    pub map: Map,
    pub warped: Vec<f32>,
    pub rate: f64,
}

// Aligns `take` to `guide` (both mono at their own rates) over the cue, then renders the take
// along the map. None when no map was found.
pub fn align_take(guide: &[f32], guide_rate: f64, take: &[f32], take_rate: f64, from: f64, to: f64) -> Option<AlignResult> {
    let g = resample(guide, guide_rate, ANALYSIS_RATE);
    let t = resample(take, take_rate, ANALYSIS_RATE);
    let map = dialogue_align::align(&g, &t, ANALYSIS_RATE, &Options::default());
    if map.is_empty() {
        return None;
    }
    let out_length = (((to - from) * take_rate).round() as usize).max(0);
    let warped = dialogue_align::warp(take, take_rate, &map, out_length);
    Some(AlignResult { map, warped, rate: take_rate })
}

// The take's status after alignment: a new aligned take of the cue.
pub fn aligned_take(cue: &mut AdrCue, name: String, clip: u64) -> i32 {
    let number = adr::next_take_number(cue);
    cue.takes.push(adr::AdrTake { number, name, clip, aligned: true, ..Default::default() });
    cue.selected = number;
    cue.comp.clear();
    number
}

// Marks the cue Recorded when it was still To do (collecting takes).
pub fn recorded(cue: &mut AdrCue) {
    if cue.status == Status::Todo {
        cue.status = Status::Recorded;
    }
}

// A decoded audio source: the fake host's (the engine's sample library in the C++).
pub trait TakeAudio {
    fn rate(&self) -> f64;
    fn mono(&self, from: f64, to: f64, clip_start: f64, offset_seconds: f64) -> Vec<f32>;
}

// A take's audio between song times [from, to) from `source` (mono, the file's rate).
pub fn clip_audio(source: &dyn TakeAudio, from: f64, to: f64, clip_start: f64, offset_seconds: f64) -> Vec<f32> {
    let rate = source.rate();
    let a = ((from - clip_start + offset_seconds) * rate).round() as i64;
    let b = ((to - clip_start + offset_seconds) * rate).round() as i64;
    let n = (b - a).max(0) as usize;
    let mut out = vec![0.0f32; n];
    if n > 0 {
        let got = source.mono(from, to, clip_start, offset_seconds);
        for (i, v) in got.into_iter().take(n).enumerate() {
            out[i] = v;
        }
    }
    out
}

// The track shared between the UI and a decoder (kept for the align thread).
pub type SharedTrack = Arc<lynx_core_j::video_player::AudioTrack>;

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::adr::AdrCue;

    fn cue(id: &str, in_: f64, out: f64) -> AdrCue {
        AdrCue { id: id.into(), r#in: in_, out, ..Default::default() }
    }

    #[test]
    fn the_record_cycle() {
        let mut env = StartEnv::default();
        env.settings = AdrSettings::default();
        env.record_options = RecordOptions { record_audio: false, ..Default::default() };
        env.loop_region = (10, 20);
        env.play_mode = PlayMode::Pattern;
        env.in_ticks = 100;
        env.out_ticks = 200;
        env.play_seek_ticks = 75;
        env.playlist_uids = vec![1, 2, 3];

        let mut st = CycleState::default();
        assert_eq!(start(&mut st, Mode::Record, &env), StartOutcome::NoCue);
        env.current_cue = Some(cue("A", 1.0, 3.0));
        // a record insert not armed: arm it; with none armed at all: stop
        assert_eq!(start(&mut st, Mode::Record, &env), StartOutcome::NeedsArmedInsert);
        assert_eq!(st.armed_by_us, -1); // insert 0 is not one
        env.settings.record_insert = 3;
        let StartOutcome::Record { seek_ticks, loop_region, options, arm_insert } = start(&mut st, Mode::Record, &env) else {
            panic!("record")
        };
        assert_eq!(st.armed_by_us, 3);
        assert_eq!(seek_ticks, 100);
        assert_eq!(loop_region, (100, 200));
        assert_eq!(arm_insert, 3);
        assert!(options.record_audio && !options.record_notes && options.post_roll_seconds == 1.0);
        assert_eq!(st.stop_at, 4.0);
        assert_eq!(st.before.len(), 3);
        // already running: stop
        assert_eq!(start(&mut st, Mode::Record, &env), StartOutcome::AlreadyRunning);

        // playback seeks before the in point
        let mut st = CycleState::default();
        assert_eq!(start(&mut st, Mode::Playback, &env), StartOutcome::Playback { seek_ticks: 75 });

        // the timer: stop at the end, then finish when the transport stops
        st.was_playing = true;
        assert_eq!(timer_tick(&mut st, true, 10.0), TimerAction::Stop);
        assert_eq!(timer_tick(&mut st, false, 10.0), TimerAction::Finish);
        let plan = finish(&mut st);
        assert!(plan.restore_monitoring && plan.restore_options && !plan.collect_takes);
        assert_eq!(plan.restore_loop, (10, 20));
        assert_eq!(plan.restore_mode, PlayMode::Pattern);
        assert_eq!(st.mode, Mode::Idle);
    }

    #[test]
    fn the_monitoring_plan() {
        let mut s = AdrSettings::default();
        s.guide_insert = 2;
        s.headphone_output = 1;
        let p = monitor_plan(Mode::Rehearse, &s, true, 4.0);
        assert_eq!(p.guide, GuideRoute::ToOutput(1));
        assert_eq!(p.beep, Some(vec![1.0, 2.0, 3.0]));
        assert_eq!(p.beep_output, Some(1));
        assert_eq!(monitor_plan(Mode::Playback, &s, true, 4.0).guide, GuideRoute::Mute);
        assert_eq!(monitor_plan(Mode::Playback, &s, true, 4.0).beep, None);
        s.headphone_output = -1;
        assert_eq!(monitor_plan(Mode::Record, &s, true, 1.0).guide, GuideRoute::None);
        s.beeps = false;
        assert_eq!(monitor_plan(Mode::Record, &s, true, 4.0).beep, None);
        s.guide_insert = -1;
        assert_eq!(monitor_plan(Mode::Record, &s, true, 4.0).guide, GuideRoute::None);
    }

    #[test]
    fn fresh_clips_and_aligned_takes() {
        let before: HashSet<u64> = [1, 2].into();
        assert_eq!(fresh_clips(&[1, 2, 0, 7], &before, 2), vec![2, 3]);
        let mut c = cue("A", 0.0, 2.0);
        c.takes.push(adr::AdrTake { number: 1, clip: 1, ..Default::default() });
        assert_eq!(aligned_take(&mut c, "A_T2-aligned".into(), 9), 2);
        assert!(c.takes[1].aligned);
        assert_eq!(c.selected, 2);
        recorded(&mut c);
        assert_eq!(c.status, Status::Recorded);
    }

    #[test]
    fn resampling_is_linear() {
        let x = [0.0f32, 1.0, 0.0, -1.0];
        assert_eq!(resample(&x, 4.0, 4.0), x.to_vec());
        let y = resample(&x, 4.0, 8.0);
        assert_eq!(y.len(), 8);
        assert_eq!(y[0], 0.0);
        assert_eq!(y[1], 0.5);
        assert_eq!(y[2], 1.0);
        let z = resample(&x, 4.0, 2.0);
        assert_eq!(z.len(), 2);
        assert_eq!(z[0], 0.0);
        assert_eq!(z[1], 0.0);
    }

    // tests/Video174dTests.inc: video174d_dialogue_alignment, through the ADR align path and a
    // fake take-audio host.
    #[test]
    fn video174d_dialogue_alignment() {
        const SR: f64 = 16000.0;
        struct Syl {
            start: f64,
            length: f64,
            f0: f64,
        }
        let guide_syl = [
            Syl { start: 0.20, length: 0.18, f0: 140.0 },
            Syl { start: 0.45, length: 0.12, f0: 220.0 },
            Syl { start: 0.62, length: 0.25, f0: 170.0 },
            Syl { start: 1.05, length: 0.15, f0: 260.0 },
            Syl { start: 1.30, length: 0.20, f0: 120.0 },
        ];
        let take_syl = [
            Syl { start: 0.35, length: 0.18, f0: 140.0 },
            Syl { start: 0.62, length: 0.16, f0: 220.0 },
            Syl { start: 0.86, length: 0.32, f0: 170.0 },
            Syl { start: 1.30, length: 0.15, f0: 260.0 },
            Syl { start: 1.52, length: 0.20, f0: 120.0 },
        ];
        let render = |syl: &[Syl], total: f64| {
            let mut x = vec![0.0f32; (total * SR) as usize];
            let mut noise: u32 = 1;
            for v in x.iter_mut() {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = 0.002 * ((noise >> 9) as f32 / 8388608.0 - 1.0); // room noise
            }
            for s in syl {
                let mut i = (s.start * SR) as usize;
                while i < ((s.start + s.length) * SR) as usize && i < x.len() {
                    let t = i as f64 / SR - s.start;
                    let env = (std::f64::consts::PI * t / s.length).sin();
                    let phase = 2.0 * std::f64::consts::PI * s.f0 * (t + 0.2 * t * t / s.length);
                    let mut v = 0.0;
                    for h in 1..=12 {
                        v += (phase * h as f64).sin() / h as f64 * if h == (s.f0 / 50.0) as i32 % 7 + 2 { 3.0 } else { 1.0 };
                    }
                    x[i] += (0.15 * env * v) as f32;
                    i += 1;
                }
            }
            x
        };
        let guide = render(&guide_syl, 1.7);
        let take = render(&take_syl, 1.9);
        let r = align_take(&guide, SR, &take, SR, 0.0, 1.7).expect("a map");
        let mut worst = 0.0f64;
        for k in 0..guide_syl.len() {
            for f in [0.25, 0.5, 0.75] {
                let g = guide_syl[k].start + f * guide_syl[k].length;
                let want = take_syl[k].start + f * take_syl[k].length;
                worst = worst.max((r.map.take_at(g) - want).abs());
            }
        }
        eprintln!("dialogue alignment: worst syllable error {:.1} ms", worst * 1000.0);
        assert!(worst < 0.025);
        // the warped take follows the guide's length and its syllables' energy
        assert_eq!(r.warped.len(), (1.7 * SR) as usize);
        let energy = |x: &[f32], from: f64, to: f64| -> f64 {
            let mut e = 0.0;
            let mut i = (from * SR) as usize;
            while i < (to * SR) as usize && i < x.len() {
                e += x[i] as f64 * x[i] as f64;
                i += 1;
            }
            e
        };
        for s in &guide_syl {
            assert!(
                energy(&r.warped, s.start + 0.02, s.start + s.length - 0.02)
                    > 20.0 * energy(&r.warped, s.start - 0.06, s.start - 0.02) + 1e-9
            );
        }
    }

    #[test]
    fn a_drifted_take_is_aligned_back() {
        const SR: f64 = 16000.0;
        const SHIFT: f64 = 0.15;
        let burst = |offset: f64| -> Vec<f32> {
            (0..SR as usize)
                .map(|i| {
                    let t = i as f64 / SR - offset;
                    if (0.2..0.6).contains(&t) { (2.0 * std::f64::consts::PI * 180.0 * t).sin() as f32 * 0.4 } else { 0.0 }
                })
                .collect()
        };
        let guide = burst(0.0);
        let take = burst(SHIFT); // the same line, a constant drift later
        let r = align_take(&guide, SR, &take, SR, 0.0, 1.0).expect("a map");
        let at_in = r.map.take_at(0.4);
        assert!((at_in - (0.4 + SHIFT)).abs() < 0.03, "take at 0.4 s: {at_in}");
        assert!((r.map.take_at(0.25) - (0.25 + SHIFT)).abs() < 0.03);
        assert_eq!(r.warped.len(), SR as usize);
    }

    #[test]
    fn clip_audio_reads_the_host() {
        struct Host;
        impl TakeAudio for Host {
            fn rate(&self) -> f64 {
                1000.0
            }
            fn mono(&self, _from: f64, _to: f64, _clip_start: f64, _offset: f64) -> Vec<f32> {
                vec![1.0, 2.0, 3.0]
            }
        }
        // [1, 2) at rate 1000 from clip start 1, offset 0: 1000 samples, the host's 3 then silence
        let a = clip_audio(&Host, 1.0, 2.0, 1.0, 0.0);
        assert_eq!(a.len(), 1000);
        assert_eq!(&a[..4], &[1.0, 2.0, 3.0, 0.0]);
    }
}
