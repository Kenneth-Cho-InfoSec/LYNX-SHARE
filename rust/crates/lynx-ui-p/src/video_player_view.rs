//! The Video Player's typed time. Port of `typingFps` and `parseTime` in
//! `src/ui/VideoPlayerView.cpp`; the editors, the video surface and the ffmpeg calls stay in the
//! host.

use lynx_core_j::video_player::{
    self,
    time_display::{HMS, SMPTE23976, SMPTE24, SMPTE25, SMPTE2997DROP, SMPTE30, SMPTEAUTO},
    Settings,
};

// The extensions the Video Player takes (a file drop).
pub const VIDEO_EXTENSIONS: &str =
    "mp4;m4v;mov;avi;mkv;webm;wmv;flv;mpg;mpeg;ts;gif;ogv;3gp";

// Whether a path has one of `VIDEO_EXTENSIONS` after its last dot (case-insensitive, as
// juce::File::hasFileExtension).
pub fn is_video_file_name(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    let ext = ext.to_ascii_lowercase();
    VIDEO_EXTENSIONS.split(';').any(|e| e == ext)
}

// FL's times: seconds ↔ 100 ns units.
pub fn seconds(units: i64) -> f64 {
    units as f64 / video_player::UNITS_PER_SECOND as f64
}

pub fn units(s: f64) -> i64 {
    (s.max(0.0) * video_player::UNITS_PER_SECOND as f64).round() as i64
}

// The end time shown: the set end, else the video's own length.
pub fn end_time(s: &Settings, duration: f64) -> f64 {
    if s.end > 0 {
        seconds(s.end)
    } else {
        duration
    }
}

// FL's start / end type-in: sets the range from a typed time (`duration` limits the end).
pub fn set_range(s: &mut Settings, is_start: bool, t: f64, duration: f64) {
    if is_start {
        s.start = units(t);
        if s.end > 0 && s.end < s.start {
            s.end = s.start;
        }
    } else {
        s.end = units(t.min(duration));
        if s.end < s.start {
            s.start = s.end;
        }
    }
}

// Applies a typed start (0) / end (1) time; None when it is not a number.
pub fn apply_typed_range(s: &mut Settings, which: i32, typed: &str, mode: i32, video_fps: f64, duration: f64) -> Option<f64> {
    let t = parse_time(typed, mode, video_fps)?;
    set_range(s, which == 0, t.max(0.0), duration);
    Some(t)
}

// FL's frames per second for a typed time in a SMPTE display (1 for H:M:S:Ms).
pub fn typing_fps(mode: i32, video_fps: f64) -> i32 {
    match mode {
        SMPTE23976 | SMPTE24 => 24,
        SMPTE25 => 25,
        SMPTE2997DROP | SMPTE30 => 30,
        SMPTEAUTO => 1.max(video_fps.round() as i32),
        HMS => 1,
        _ => 1.max(video_player::time_display_fps(mode, video_fps).round() as i32),
    }
}

// FL's typed time: whole numbers split at ':' — S, S:x, M:S:x or H:M:S:x, where x is milliseconds,
// or frames in an SMPTE time display; a '-' anywhere makes it negative. Not a number: None.
pub fn parse_time(typed: &str, mode: i32, video_fps: f64) -> Option<f64> {
    let negative = typed.contains('-');
    let cleaned = typed.trim().replace('-', "");
    let parts: Vec<&str> = cleaned.split(':').map(|p| p.trim()).collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    if parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let frames = mode != HMS;
    let fps = typing_fps(mode, video_fps);
    let last = |p: &str| -> f64 {
        let v: i64 = p.parse().unwrap_or(0);
        if frames {
            ((v % fps as i64) as f64 * 1000.0 / fps as f64).round()
        } else {
            v as f64
        }
    };
    let (h, m, sec, ms);
    match parts.len() {
        1 => {
            h = 0.0;
            m = 0.0;
            sec = parts[0].parse().unwrap_or(0) as f64;
            ms = 0.0;
        }
        2 => {
            h = 0.0;
            m = 0.0;
            sec = parts[0].parse().unwrap_or(0) as f64;
            ms = last(parts[1]);
        }
        3 => {
            h = 0.0;
            m = parts[0].parse().unwrap_or(0) as f64;
            sec = parts[1].parse().unwrap_or(0) as f64;
            ms = last(parts[2]);
        }
        _ => {
            h = parts[0].parse().unwrap_or(0) as f64;
            m = parts[1].parse().unwrap_or(0) as f64;
            sec = parts[2].parse().unwrap_or(0) as f64;
            ms = last(parts[3]);
        }
    }
    let t = ((h * 60.0 + m) * 60.0 + sec) + ms / 1000.0;
    Some(if negative { -t } else { t })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core_j::video_player::time_display::{SMPTE2997, SMPTE60};

    #[test]
    fn typed_times() {
        assert_eq!(parse_time("12", HMS, 0.0), Some(12.0));
        assert_eq!(parse_time("1:250", HMS, 0.0), Some(1.25));
        assert_eq!(parse_time("2:03:04", HMS, 0.0), Some(123.0 + 0.004));
        assert_eq!(parse_time("1:02:03:04", HMS, 0.0), Some(3723.004));
        assert_eq!(parse_time("-1:30", HMS, 0.0), Some(-1.03));
        assert_eq!(parse_time(" 1:2 ", HMS, 0.0), Some(1.002));
        assert_eq!(parse_time("1:2:0", HMS, 0.0), Some(62.0));
        // SMPTE: the last field is frames at the display's whole rate
        assert_eq!(parse_time("0:0:1:12", SMPTE25, 0.0), Some(1.48));
        assert_eq!(parse_time("1:0", SMPTE30, 0.0), Some(1.0));
        assert_eq!(parse_time("0:0:0:15", SMPTE2997, 0.0), Some(0.5));
        assert_eq!(parse_time("0:0:0:30", SMPTE60, 0.0), Some(0.5));
        assert_eq!(typing_fps(SMPTEAUTO, 23.6), 24);
        // empty fields, letters and more than four fields are not a number
        assert_eq!(parse_time("1::2", HMS, 0.0), None);
        assert_eq!(parse_time("1:x", HMS, 0.0), None);
        assert_eq!(parse_time("1:2:3:4:5", HMS, 0.0), None);
        assert_eq!(parse_time("", HMS, 0.0), None);
    }

    #[test]
    fn editor_ranges_and_video_files() {
        assert!(is_video_file_name("/a/B.MP4"));
        assert!(is_video_file_name("x.gif"));
        assert!(!is_video_file_name("x.wav"));
        assert!(!is_video_file_name("noext"));
        assert!(!is_video_file_name("/a.mp4/thing"));

        assert_eq!(seconds(units(2.5)), 2.5);
        assert_eq!(units(-1.0), 0); // clamped

        let mut s = Settings::default();
        s.start = units(2.0);
        s.end = units(5.0);
        assert_eq!(end_time(&s, 10.0), 5.0);
        s.end = 0;
        assert_eq!(end_time(&s, 10.0), 10.0);

        // start typed past the end: the end stays 0 ("the video's end") and is not moved
        assert_eq!(apply_typed_range(&mut s, 0, "7", HMS, 0.0, 10.0), Some(7.0));
        assert_eq!(s.start, units(7.0));
        assert_eq!(s.end, 0);
        // end typed before the start moves the start down; the video's length limits it
        assert_eq!(apply_typed_range(&mut s, 1, "1", HMS, 0.0, 10.0), Some(1.0));
        assert_eq!(s.end, units(1.0));
        assert_eq!(s.start, units(1.0));
        apply_typed_range(&mut s, 1, "20", HMS, 0.0, 10.0);
        assert_eq!(s.end, units(10.0));
        // not a number: unchanged
        assert_eq!(apply_typed_range(&mut s, 0, "x", HMS, 0.0, 10.0), None);
        assert_eq!(s.start, units(1.0));
    }

    // VideoPlayerView.cpp: setRange (isStart, t).
    #[test]
    fn setting_the_range() {
        let mut s = Settings::default();
        // start typed with no end: the end stays 0 ("the video's end")
        set_range(&mut s, true, 2.0, 10.0);
        assert_eq!((s.start, s.end), (units(2.0), 0));
        // start past a set end pulls the end up to it
        s.end = units(5.0);
        set_range(&mut s, true, 7.0, 10.0);
        assert_eq!((s.start, s.end), (units(7.0), units(7.0)));
        // start before the end leaves the end alone
        set_range(&mut s, true, 3.0, 10.0);
        assert_eq!((s.start, s.end), (units(3.0), units(7.0)));
        // a negative start clamps to 0
        set_range(&mut s, true, -1.0, 10.0);
        assert_eq!((s.start, s.end), (0, units(7.0)));
        // the end is limited by the video's length; the start is already 0 so it stays
        set_range(&mut s, false, 20.0, 10.0);
        assert_eq!((s.start, s.end), (0, units(10.0)));
        // an end before the start pulls the start down with it
        s.start = units(6.0);
        set_range(&mut s, false, 3.0, 10.0);
        assert_eq!((s.start, s.end), (units(3.0), units(3.0)));
        // an end after the start leaves the start alone
        s.start = units(1.0);
        set_range(&mut s, false, 4.0, 10.0);
        assert_eq!((s.start, s.end), (units(1.0), units(4.0)));
        // equal times: neither moves (the comparisons are strict)
        set_range(&mut s, true, 4.0, 10.0);
        assert_eq!((s.start, s.end), (units(4.0), units(4.0)));
    }

    // tests/Video174dTests.inc: video174d_player_clock_follows_the_tempo (the instrument is
    // lynx-core-j's, the song and its tempo map the fake host's).
    #[test]
    fn video174d_player_clock_follows_the_tempo() {
        use lynx_core::song::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
        use lynx_core::song::channel::{ChannelDef, InstrumentKind};
        use lynx_core::song::clip::{Clip, ClipKind};
        use lynx_core::song::meter::PPQ;
        use lynx_core::song::project::PlayMode;
        use lynx_core::song::Song;
        use lynx_core_j::video_player as vp;

        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.mode = PlayMode::Song;
        let bar = PPQ * 4;
        let mut tempo = Automation::default();
        tempo.target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        tempo.points = vec![
            AutomationPoint { tick: 0, value: lynx_core::song::automation::value_from_tempo(120.0), ..Default::default() },
            AutomationPoint { tick: bar * 4 - 1, value: lynx_core::song::automation::value_from_tempo(120.0), ..Default::default() },
            AutomationPoint { tick: bar * 4, value: lynx_core::song::automation::value_from_tempo(60.0), ..Default::default() },
            AutomationPoint { tick: bar * 8, value: lynx_core::song::automation::value_from_tempo(60.0), ..Default::default() },
        ]
        .into();
        song.automations.push(tempo);
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: bar * 8, ..Default::default() });
        vp::publish_tempo(&song);

        let mut inst = vp::make_instrument();
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Videoplayer;
        def.plugin_state = vp::write(&vp::Settings::default()).into();
        inst.prepare(48000.0);
        inst.configure(&def, song.bpm);
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        let mut time_at = |inst: &mut vp::VideoInstrument, ticks: i64| {
            inst.set_song_position(ticks as f64);
            inst.render(&mut l, &mut r, 64, 1.0, 1.0);
            vp::player_of(inst).current_time()
        };
        assert!((time_at(&mut inst, bar * 2) - 4.0).abs() < 1e-3); // 8 beats at 120
        assert!((time_at(&mut inst, bar * 5) - song.seconds_for_ticks(bar * 5)).abs() < 1e-3);
        assert!((time_at(&mut inst, bar * 5) - 12.0).abs() < 0.05); // 8 s + 4 beats at 60 (not 10 s)
        // no tempo automation: the song's tempo
        vp::publish_tempo(&Song::make_default());
        inst.configure(&def, 120.0);
        assert!((time_at(&mut inst, bar * 5) - 10.0).abs() < 1e-3);
    }
}
