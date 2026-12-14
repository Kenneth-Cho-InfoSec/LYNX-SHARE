//! Exporting with video: whether there is a picture, the ffmpeg command lines and the attempts.
//! Port of the non-drawing logic of the export helpers in `src/ui/VideoTracks.cpp`
//! (`exportClip`, `hasVideo`, `videoFileFor` in [`crate::video_lanes`], `muxWithVideo`).
//!
//! Running ffmpeg is the host ([`run`]'s runner).

use lynx_core::song::video::VideoClip;
use lynx_core::song::Song;

pub fn export_clip(song: &Song) -> Option<&VideoClip> {
    song.video_tracks.iter().find(|t| !t.muted && !t.clips.is_empty()).and_then(|t| t.clips.first())
}

#[derive(Clone, Debug, PartialEq)]
pub enum MuxError {
    NoVideoClip,
    NoFfmpeg,
    UnreadableAudio(String),
    UnreadableVideo(String),
    FfmpegFailed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MuxInput {
    pub origin: f64, // where the exported audio starts in the song
    pub audio_length: f64,
    pub audio_path: String,
    pub out_path: String,
    pub ffmpeg: Option<String>,
    pub video_exists: bool,
}

// One ffmpeg run: `codec` None = the picture copied as it is, else re-encoded.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    pub codec: Option<&'static str>,
    pub args: Vec<String>,
}

fn seconds(v: f64) -> String {
    format!("{v:.6}")
}

// The attempts in order (stream copy first when it can, then H.264, then MPEG-4 Part 2).
pub fn mux_attempts(song: &Song, input: &MuxInput) -> Result<Vec<Attempt>, MuxError> {
    let clip = export_clip(song).ok_or(MuxError::NoVideoClip)?;
    let ffmpeg = input.ffmpeg.clone().ok_or(MuxError::NoFfmpeg)?;
    if input.audio_length <= 0.0 {
        return Err(MuxError::UnreadableAudio(input.audio_path.clone()));
    }
    if !input.video_exists {
        return Err(MuxError::UnreadableVideo(clip.path.clone()));
    }
    // where the clip's picture starts in the export, and from where in its file
    let frame = 1.0 / song.video.rate.fps().max(1.0);
    let mut delay = clip.start - input.origin;
    let mut from = clip.offset;
    if delay < 0.0 {
        from -= delay;
        delay = 0.0;
    }
    let base = || vec![ffmpeg.clone(), "-hide_banner".into(), "-nostdin".into(), "-y".into()];
    let mut out = Vec::new();
    if delay < frame * 0.5 && from < frame * 0.5 {
        let mut a = base();
        a.extend([
            "-i".into(),
            clip.path.clone(),
            "-i".into(),
            input.audio_path.clone(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "320k".into(),
            "-t".into(),
            seconds(input.audio_length),
            input.out_path.clone(),
        ]);
        out.push(Attempt { codec: None, args: a });
    }
    // re-encoded: black until the clip starts, the clip from `from`, as long as the audio
    let end = clip.length.min(input.audio_length - delay);
    for codec in ["libx264", "mpeg4"] {
        let mut a = base();
        a.extend([
            "-ss".into(),
            seconds(from),
            "-t".into(),
            seconds(end.max(frame)),
            "-i".into(),
            clip.path.clone(),
            "-i".into(),
            input.audio_path.clone(),
            "-filter_complex".into(),
            format!(
                "[0:v:0]tpad=start_duration={}:start_mode=add:color=black:stop_mode=add:stop_duration={},fps={}/{},format=yuv420p[v]",
                seconds(delay),
                seconds((input.audio_length - delay - end).max(0.0)),
                song.video.rate.num,
                song.video.rate.den
            ),
            "-map".into(),
            "[v]".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            codec.into(),
        ]);
        if codec == "libx264" {
            a.extend(["-crf".into(), "16".into(), "-preset".into(), "medium".into()]);
        } else {
            a.extend(["-q:v".into(), "2".into()]);
        }
        a.extend([
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "320k".into(),
            "-t".into(),
            seconds(input.audio_length),
            input.out_path.clone(),
        ]);
        out.push(Attempt { codec: Some(codec), args: a });
    }
    Ok(out)
}

// The last 600 characters of ffmpeg's log (trimmed), for the message.
pub fn log_tail(log: &str) -> String {
    let t = log.trim();
    let chars: Vec<char> = t.chars().collect();
    let from = chars.len().saturating_sub(600);
    chars[from..].iter().collect()
}

// Tries the attempts in order until one leaves the output file. The runner returns
// (exit code, output exists, ffmpeg's log).
pub fn run(attempts: &[Attempt], out_path: &str, mut runner: impl FnMut(&Attempt) -> (i32, bool, String)) -> Result<(), MuxError> {
    let mut log = String::new();
    for a in attempts {
        let (code, exists, l) = runner(a);
        log = l;
        if code == 0 && exists {
            return Ok(());
        }
    }
    let _ = out_path;
    Err(MuxError::FfmpegFailed(log_tail(&log)))
}

// One running ffmpeg: its error output and its exit code.
pub trait MuxProcess {
    // what it wrote so far (the C++ reads it while it runs)
    fn read_stderr(&mut self) -> String;
    fn wait(&mut self) -> i32;
    fn kill(&mut self);
}

// The host: starting ffmpeg and the output file.
pub trait MuxProcessHost {
    fn spawn(&self, args: &[String]) -> Option<Box<dyn MuxProcess>>;
    fn output_exists(&self, path: &str) -> bool;
    fn delete_output(&self, path: &str);
}

// Runs the attempts against a real (or fake) process host: the first that exits 0 and writes
// the output wins; otherwise the output is removed and the log returned.
pub fn run_mux(attempts: &[Attempt], host: &dyn MuxProcessHost, out_path: &str) -> Result<(), MuxError> {
    host.delete_output(out_path);
    let mut log = String::new();
    for a in attempts {
        match host.spawn(&a.args) {
            Some(mut p) => {
                log += &p.read_stderr();
                let code = p.wait();
                if code == 0 && host.output_exists(out_path) {
                    return Ok(());
                }
            }
            None => log += "ffmpeg did not start\n",
        }
    }
    host.delete_output(out_path);
    Err(MuxError::FfmpegFailed(log_tail(&log)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::video::{VideoClip, VideoSettings, VideoTrack};

    fn song_with(clip: Option<VideoClip>, muted: bool) -> Song {
        let mut song = Song::make_default();
        if let Some(c) = clip {
            song.video_tracks = vec![VideoTrack { muted, clips: vec![c], ..Default::default() }];
        }
        song.video = VideoSettings::default();
        song
    }

    fn input() -> MuxInput {
        MuxInput {
            origin: 0.0,
            audio_length: 10.0,
            audio_path: "/out/mix.wav".into(),
            out_path: "/out/mix.mp4".into(),
            ffmpeg: Some("/usr/bin/ffmpeg".into()),
            video_exists: true,
        }
    }

    #[test]
    fn the_attempts_follow_the_clip_position() {
        let clip = VideoClip { path: "/v/clip.mp4".into(), start: 0.0, offset: 0.0, length: 5.0, duration: 20.0, uid: 1 };
        let song = song_with(Some(clip.clone()), false);
        let a = mux_attempts(&song, &input()).unwrap();
        assert_eq!(a.len(), 3); // stream copy + the two encodes
        assert_eq!(a[0].codec, None);
        assert!(a[0].args.contains(&"copy".to_string()));
        assert_eq!(a[1].codec, Some("libx264"));
        assert!(a[1].args.contains(&"-crf".to_string()));
        assert_eq!(a[2].codec, Some("mpeg4"));

        // the clip starts later: no stream copy, black padded
        let mut late = clip;
        late.start = 2.0;
        let song = song_with(Some(late), false);
        let a = mux_attempts(&song, &input()).unwrap();
        assert_eq!(a.len(), 2);
        assert!(a[0].args.iter().any(|s| s.contains("tpad=start_duration=2.000000")));
        assert!(a[0].args.iter().any(|s| s.contains("fps=25/1")));
        // the clip starts before the export: from advances instead
        let early = VideoClip { start: -1.0, offset: 0.5, length: 5.0, ..VideoClip::default() };
        let song = song_with(Some(early), false);
        let a = mux_attempts(&song, &input()).unwrap();
        assert_eq!(a.len(), 2);
        assert!(a[0].args.contains(&seconds(1.5)));
    }

    #[test]
    fn the_errors() {
        let song = song_with(None, false);
        assert_eq!(mux_attempts(&song, &input()), Err(MuxError::NoVideoClip));
        let song = song_with(Some(VideoClip::default()), false);
        let mut i = input();
        i.ffmpeg = None;
        assert_eq!(mux_attempts(&song, &i), Err(MuxError::NoFfmpeg));
        i.ffmpeg = Some("ff".into());
        i.audio_length = 0.0;
        assert_eq!(mux_attempts(&song, &i), Err(MuxError::UnreadableAudio("/out/mix.wav".into())));
        i.audio_length = 1.0;
        i.video_exists = false;
        assert!(matches!(mux_attempts(&song, &i), Err(MuxError::UnreadableVideo(_))));
        // a muted track has no picture
        let song = song_with(Some(VideoClip::default()), true);
        assert_eq!(mux_attempts(&song, &input()), Err(MuxError::NoVideoClip));
    }

    #[test]
    fn the_log_tail() {
        assert_eq!(log_tail("  boom\n"), "boom");
        assert_eq!(log_tail(""), "");
        // short logs come back whole
        assert_eq!(log_tail("line 1\nline 2"), "line 1\nline 2");
        // long logs keep the last 600 characters, not bytes
        let long = "x".repeat(700);
        assert_eq!(log_tail(&long), "x".repeat(600));
        let wide = "é".repeat(700);
        assert_eq!(log_tail(&wide), "é".repeat(600));
        assert_eq!(log_tail(&wide).chars().count(), 600);
        // trimming happens first, so the tail starts at the last 600 of the trimmed log
        let padded = format!("{}\n  {}  \n", "a".repeat(50), "b".repeat(650));
        let tail = log_tail(&padded);
        assert_eq!(tail.chars().count(), 600);
        assert!(tail.chars().all(|c| c == 'b'));
    }

    #[test]
    fn the_export_clip() {
        use lynx_core::song::video::{VideoClip, VideoTrack};
        let mut song = Song::make_default();
        assert!(export_clip(&song).is_none());
        let a = VideoClip { path: "/a.mp4".into(), uid: 1, ..Default::default() };
        let b = VideoClip { path: "/b.mp4".into(), uid: 2, ..Default::default() };
        // a muted track and an empty track are skipped; the first clip of the first good one wins
        song.video_tracks = vec![
            VideoTrack { muted: true, clips: vec![a.clone()], ..Default::default() },
            VideoTrack { clips: vec![], ..Default::default() },
            VideoTrack { clips: vec![b.clone(), a.clone()], ..Default::default() },
        ];
        assert_eq!(export_clip(&song).map(|c| c.path.as_str()), Some("/b.mp4"));
        // every track muted: no picture
        for t in &mut song.video_tracks {
            t.muted = true;
        }
        assert!(export_clip(&song).is_none());
    }

    #[test]
    fn the_attempts_bound_the_picture_and_the_padding() {
        let clip = VideoClip { path: "/v/clip.mp4".into(), start: 1.0, offset: 0.0, length: 2.0, duration: 20.0, uid: 1 };
        let song = song_with(Some(clip), false);
        let mut i = input();
        i.audio_length = 10.0;
        let a = mux_attempts(&song, &i).unwrap();
        // black for the first second, two seconds of picture, black for the rest
        let filter = a[0].args.iter().find(|s| s.starts_with("[0:v:0]tpad")).unwrap();
        assert!(filter.contains("start_duration=1.000000"));
        assert!(filter.contains("stop_duration=7.000000"));
        assert!(a[0].args.windows(2).any(|w| w[0] == "-t" && w[1] == "2.000000"));
        // the audio being shorter than the delay: no negative picture length
        i.audio_length = 0.5;
        let a = mux_attempts(&song, &i).unwrap();
        let filter = a[0].args.iter().find(|s| s.starts_with("[0:v:0]tpad")).unwrap();
        assert!(filter.contains("stop_duration=0.000000"));
        assert!(a[0].args.windows(2).any(|w| w[0] == "-t" && w[1] != "0.000000"));
    }

    #[test]
    fn running_with_nothing_to_try() {
        assert_eq!(run(&[], "/out/x.mp4", |_| unreachable!()), Err(MuxError::FfmpegFailed(String::new())));
        // a host that cannot start ffmpeg: its message is the tail
        struct NoSpawn;
        impl MuxProcessHost for NoSpawn {
            fn spawn(&self, _: &[String]) -> Option<Box<dyn MuxProcess>> {
                None
            }
            fn output_exists(&self, _: &str) -> bool {
                false
            }
            fn delete_output(&self, _: &str) {}
        }
        let a = vec![Attempt { codec: None, args: vec!["x".into()] }];
        match run_mux(&a, &NoSpawn, "/out/x.mp4") {
            Err(MuxError::FfmpegFailed(log)) => assert_eq!(log, "ffmpeg did not start"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn running_tries_until_one_writes() {
        let attempts = vec![
            Attempt { codec: None, args: vec!["a".into()] },
            Attempt { codec: Some("libx264"), args: vec!["b".into()] },
        ];
        let mut tried = Vec::new();
        let r = run(&attempts, "/out/mix.mp4", |a| {
            tried.push(a.args[0].clone());
            if a.codec.is_none() {
                (1, false, "copy failed".into())
            } else {
                (0, true, String::new())
            }
        });
        assert_eq!(r, Ok(()));
        assert_eq!(tried, ["a", "b"]);
        let r = run(&attempts, "/out/mix.mp4", |_| (1, false, "x".repeat(700)));
        match r {
            Err(MuxError::FfmpegFailed(log)) => assert_eq!(log.len(), 600),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn running_behind_a_process_host() {
        use std::cell::RefCell;
        struct FakeProc {
            log: String,
            code: i32,
        }
        impl MuxProcess for FakeProc {
            fn read_stderr(&mut self) -> String {
                self.log.clone()
            }
            fn wait(&mut self) -> i32 {
                self.code
            }
            fn kill(&mut self) {}
        }
        struct FakeHost {
            codes: RefCell<Vec<i32>>,
            args: RefCell<Vec<Vec<String>>>,
            output: RefCell<bool>,
            deletes: RefCell<i32>,
        }
        impl MuxProcessHost for FakeHost {
            fn spawn(&self, args: &[String]) -> Option<Box<dyn MuxProcess>> {
                self.args.borrow_mut().push(args.to_vec());
                let code = self.codes.borrow_mut().remove(0);
                if code == 0 {
                    *self.output.borrow_mut() = true;
                }
                Some(Box::new(FakeProc { log: format!("attempt exit {code}\n"), code }))
            }
            fn output_exists(&self, _: &str) -> bool {
                *self.output.borrow()
            }
            fn delete_output(&self, _: &str) {
                *self.output.borrow_mut() = false;
                *self.deletes.borrow_mut() += 1;
            }
        }
        let attempts = vec![
            Attempt { codec: None, args: vec!["copy".into()] },
            Attempt { codec: Some("libx264"), args: vec!["x264".into()] },
            Attempt { codec: Some("mpeg4"), args: vec!["mpeg4".into()] },
        ];
        // the first two fail, the third writes
        let host = FakeHost { codes: RefCell::new(vec![1, 1, 0]), args: RefCell::new(vec![]), output: RefCell::new(false), deletes: RefCell::new(0) };
        assert_eq!(run_mux(&attempts, &host, "/out/mix.mp4"), Ok(()));
        assert_eq!(*host.args.borrow(), vec![vec!["copy".to_string()], vec!["x264".to_string()], vec!["mpeg4".to_string()]]);
        // all fail: the output is removed again
        let host = FakeHost { codes: RefCell::new(vec![1, 1, 1]), args: RefCell::new(vec![]), output: RefCell::new(true), deletes: RefCell::new(0) };
        match run_mux(&attempts, &host, "/out/mix.mp4") {
            Err(MuxError::FfmpegFailed(log)) => assert!(log.contains("mpeg4") || log.contains("exit 1")),
            other => panic!("{other:?}"),
        }
        assert!(!*host.output.borrow());
        assert_eq!(*host.deletes.borrow(), 2); // before and after
    }
}
