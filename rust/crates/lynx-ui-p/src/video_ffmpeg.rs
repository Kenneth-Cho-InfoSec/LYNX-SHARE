//! The ffmpeg frame process behind `FrameDecoder`. Port of `runFfmpeg`, `startProcess`,
//! `readFrame` and `stopProcess` in `src/ui/VideoMedia.cpp`.
//!
//! The process is the host ([`ProcessHost`] / [`Process`]): spawning, reading its stdout and
//! killing it. This module builds the command line, keeps the stream's state (seek, frame queue,
//! late frames, end of stream) and publishes decoded frames. The thread and the JUCE image stay
//! in the host.

use crate::video_media_state::{frame_duration, FrameDecoderState};

// One running child process: its stdout and its life.
pub trait Process {
    fn is_running(&self) -> bool;
    // stdout bytes, 0 when none is ready / it ended
    fn read(&mut self, buf: &mut [u8]) -> usize;
    fn kill(&mut self);
}

// What the host provides: the located ffmpeg and process creation.
pub trait ProcessHost {
    fn ffmpeg_path(&self) -> Option<String>;
    fn spawn(&self, args: &[String]) -> Option<Box<dyn Process>>;
}

// The command line of one decode (`startProcess`).
pub fn ffmpeg_args(ffmpeg: &str, path: &str, t: f64, w: i32, h: i32, fps: f64, moving: bool) -> Vec<String> {
    let mut a: Vec<String> = vec![
        ffmpeg.to_string(),
        "-nostdin".into(),
        "-v".into(),
        "quiet".into(),
        "-ss".into(),
        format!("{t:.3}"),
        "-i".into(),
        path.to_string(),
        "-an".into(),
        "-sn".into(),
    ];
    if !moving {
        a.push("-frames:v".into());
        a.push("1".into());
    }
    a.push("-vf".into());
    a.push(format!("fps={fps:.6},scale={w}:{h}:flags=bilinear"));
    a.push("-pix_fmt".into());
    a.push("bgra".into());
    a.push("-f".into());
    a.push("rawvideo".into());
    a.push("-".into());
    a
}

// A frame the decoder shows: BGRA rows (src), scaled to w × h by the host, at `time`.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub bgra: Vec<u8>,
    pub src_w: i32,
    pub src_h: i32,
    pub w: i32,
    pub h: i32,
    pub time: f64,
}

// What one poll of the frame loop did next.
#[derive(Clone, Debug, PartialEq)]
pub enum Poll {
    Wait(i32),
    Published(Published),
    Dropped,
    // the source changed: the caller starts its loop again for the new one
    SourceChanged,
    // a process could not be started
    Idle,
}

// The ffmpeg half of FrameDecoder: the process and the stream's position in it.
pub struct FfmpegDecoder {
    process: Option<Box<dyn Process>>,
    stream_start: f64,
    next_time: f64,
    eof_time: f64,
    fps: f64,
    w: i32,
    h: i32,
    streaming: bool,
    current: String,
    last_shown: f64,
    pub frames: i32,
    pub dropped: i32,
}

impl Default for FfmpegDecoder {
    fn default() -> Self {
        Self {
            process: None,
            stream_start: -1.0,
            next_time: 0.0,
            eof_time: -1.0,
            fps: 30.0,
            w: 0,
            h: 0,
            streaming: false,
            current: String::new(),
            last_shown: -1e9,
            frames: 0,
            dropped: 0,
        }
    }
}

impl FfmpegDecoder {
    // One pass of the C++ loop (the `wait`s come back as `Poll::Wait`, the caller sleeps).
    pub fn poll(&mut self, state: &mut FrameDecoderState, host: &dyn ProcessHost, entry: &str) -> Poll {
        let (t, moving, fresh) = state.take_want();
        let p = state.path.clone();
        if fresh {
            self.w = state.width.min(1920);
            self.h = state.height.min(1080);
            self.fps = if state.info.fps > 1.0 && state.info.fps < 240.0 { state.info.fps } else { 30.0 };
        }
        if p != entry {
            self.stop_process();
            state.restart = true; // (the next source's loop starts fresh)
            return Poll::SourceChanged;
        }
        if p.is_empty() || self.w <= 0 || self.h <= 0 {
            self.stop_process();
            self.streaming = false;
            return Poll::Wait(100);
        }
        let frame_time = 1.0 / self.fps;
        if fresh {
            self.eof_time = -1.0;
            self.last_shown = -1e9;
        }
        let mut bytes = vec![0u8; self.w as usize * self.h as usize * 4];
        if !moving {
            if (t - self.last_shown).abs() < frame_time * 0.5 {
                if self.streaming {
                    self.stop_process();
                    self.streaming = false;
                }
                return Poll::Wait(50);
            }
            self.start_process(host, &p, t, false);
            self.current = p;
            self.streaming = false;
            if self.read_frame(&mut bytes) {
                let out = self.publish(bytes, self.w, self.h, self.w, self.h, t);
                self.last_shown = t;
                self.stop_process();
                return out;
            }
            self.last_shown = t; // (past the end: the last frame stays)
            self.stop_process();
            return Poll::Idle;
        }
        if !self.streaming && self.eof_time >= 0.0 && p == self.current && t >= self.eof_time - frame_time {
            return Poll::Wait(50);
        }
        if !self.streaming || p != self.current || t < self.stream_start - 1e-3 || t > self.next_time + 1.0 {
            self.start_process(host, &p, t, true);
            self.current = p;
            self.stream_start = t;
            self.next_time = t;
            self.eof_time = -1.0;
            self.streaming = self.process.is_some();
            if !self.streaming {
                return Poll::Wait(200);
            }
        }
        if self.next_time > t + 0.04 {
            return Poll::Wait((((self.next_time - t - 0.04) * 1000.0) as i32).clamp(2, 30));
        }
        if !self.read_frame(&mut bytes) {
            self.stop_process();
            self.streaming = false;
            self.eof_time = self.next_time;
            return Poll::Idle;
        }
        let ft = self.next_time;
        self.next_time += frame_time;
        if self.next_time <= t {
            self.dropped += 1;
            return Poll::Dropped; // late: on to the frame of now
        }
        let out = self.publish(bytes, self.w, self.h, self.w, self.h, ft);
        self.last_shown = ft;
        out
    }

    fn start_process(&mut self, host: &dyn ProcessHost, p: &str, t: f64, moving: bool) {
        self.stop_process();
        let Some(ffmpeg) = host.ffmpeg_path() else { return };
        let args = ffmpeg_args(&ffmpeg, p, t, self.w, self.h, self.fps, moving);
        self.process = host.spawn(&args);
    }

    fn stop_process(&mut self) {
        if let Some(mut old) = self.process.take() {
            if old.is_running() {
                old.kill();
            }
        }
    }

    fn read_frame(&mut self, bytes: &mut [u8]) -> bool {
        let mut got = 0;
        while got < bytes.len() {
            let Some(p) = self.process.as_mut() else { return false };
            let n = p.read(&mut bytes[got..]);
            if n == 0 {
                return false;
            }
            got += n;
        }
        true
    }

    fn publish(&mut self, bgra: Vec<u8>, src_w: i32, src_h: i32, mut w: i32, mut h: i32, t: f64) -> Poll {
        if src_w <= 0 || src_h <= 0 {
            return Poll::Idle;
        }
        // never larger than the source (the window scales up when it draws)
        if w > src_w || h > src_h {
            w = src_w;
            h = src_h;
        }
        self.frames += 1;
        Poll::Published(Published { bgra, src_w, src_h, w, h, time: t })
    }

    pub fn frame_duration(&self) -> f64 {
        frame_duration(self.fps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_media_state::FrameDecoderState;
    use lynx_core_j::video_player::Info;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Default)]
    struct FakeProc {
        data: VecDeque<u8>,
        running: bool,
        killed: Rc<RefCell<i32>>,
    }

    impl Process for FakeProc {
        fn is_running(&self) -> bool {
            self.running
        }
        fn read(&mut self, buf: &mut [u8]) -> usize {
            let mut n = 0;
            while n < buf.len() {
                let Some(b) = self.data.pop_front() else { break };
                buf[n] = b;
                n += 1;
            }
            n
        }
        fn kill(&mut self) {
            self.running = false;
            *self.killed.borrow_mut() += 1;
        }
    }

    #[derive(Default)]
    struct FakeHost {
        args: RefCell<Vec<Vec<String>>>,
        data: RefCell<Vec<u8>>,
        spawned: RefCell<bool>,
        killed: Rc<RefCell<i32>>,
    }

    impl ProcessHost for FakeHost {
        fn ffmpeg_path(&self) -> Option<String> {
            Some("/usr/bin/ffmpeg".into())
        }
        fn spawn(&self, args: &[String]) -> Option<Box<dyn Process>> {
            self.args.borrow_mut().push(args.to_vec());
            if !*self.spawned.borrow() {
                return None;
            }
            Some(Box::new(FakeProc {
                data: self.data.borrow().clone().into(),
                running: true,
                killed: self.killed.clone(),
            }))
        }
    }

    fn state(path: &str, w: i32, h: i32) -> FrameDecoderState {
        let mut s = FrameDecoderState::default();
        s.set_source(path, Info { fps: 25.0, ..Default::default() });
        s.set_size(w, h);
        s
    }

    #[test]
    fn the_command_line() {
        let a = ffmpeg_args("/ff", "/v.mp4", 1.25, 640, 360, 25.0, true);
        assert_eq!(&a[..4], ["/ff", "-nostdin", "-v", "quiet"]);
        assert_eq!(a[5], "1.250");
        assert!(!a.contains(&"-frames:v".to_string()));
        assert_eq!(a[a.len() - 6], "fps=25.000000,scale=640:360:flags=bilinear");
        let b = ffmpeg_args("/ff", "/v.mp4", 0.0, 2, 2, 30.0, false);
        assert!(b.contains(&"-frames:v".to_string()));
        assert_eq!(b[b.len() - 4], "bgra");
    }

    #[test]
    fn still_frames_are_one_shot() {
        let host = FakeHost { spawned: RefCell::new(true), ..Default::default() };
        *(host.data.borrow_mut()) = vec![7u8; 16 * 16 * 4];
        let mut st = state("/v.mp4", 2, 2);
        st.request(0.0, false);
        let mut d = FfmpegDecoder::default();
        match d.poll(&mut st, &host, "/v.mp4") {
            Poll::Published(p) => {
                assert_eq!((p.w, p.h, p.time), (16, 16, 0.0));
                assert_eq!(p.bgra.len(), 16 * 16 * 4);
            }
            other => panic!("{other:?}"),
        }
        // the same time again: nothing to do
        assert_eq!(d.poll(&mut st, &host, "/v.mp4"), Poll::Wait(50));
        assert_eq!(host.args.borrow().len(), 1);
    }

    #[test]
    fn streaming_publishes_late_frames_and_drops_them() {
        let host = FakeHost { spawned: RefCell::new(true), ..Default::default() };
        // many 2×2 frames
        *(host.data.borrow_mut()) = vec![1u8; 16 * 16 * 4 * 20];
        let mut st = state("/v.mp4", 2, 2);
        let mut d = FfmpegDecoder::default();
        st.request(1.0, true);
        let Poll::Published(p) = d.poll(&mut st, &host, "/v.mp4") else { panic!("first frame") };
        assert_eq!(p.time, 1.0);
        // the wanted time jumps ahead inside the stream: the frames decoded before it are late
        st.request(1.5, true);
        assert_eq!(d.poll(&mut st, &host, "/v.mp4"), Poll::Dropped);
        assert_eq!(d.dropped, 1);
        // far ahead: a new process (seek)
        let before = host.args.borrow().len();
        st.request(5.0, true);
        let _ = d.poll(&mut st, &host, "/v.mp4");
        assert!(host.args.borrow().len() > before);
        // a source change stops the process
        st.path = "/other.mp4".into();
        assert_eq!(d.poll(&mut st, &host, "/v.mp4"), Poll::SourceChanged);
        assert!(*host.killed.borrow() >= 1); // the running process was killed
        assert!(st.restart);
    }

    #[test]
    fn the_decoder_frame_duration() {
        let mut d = FfmpegDecoder::default();
        assert_eq!(d.frame_duration(), 1.0 / 30.0); // the default rate
        d.fps = 25.0;
        assert_eq!(d.frame_duration(), 0.04);
        d.fps = 0.0;
        assert_eq!(d.frame_duration(), 1.0 / 30.0); // an unknown rate
    }

    #[test]
    fn no_process_means_waiting() {
        let host = FakeHost { spawned: RefCell::new(false), ..Default::default() };
        let mut st = state("/v.mp4", 2, 2);
        let mut d = FfmpegDecoder::default();
        st.request(0.0, true);
        assert_eq!(d.poll(&mut st, &host, "/v.mp4"), Poll::Wait(200));
        // no ffmpeg at all: the still path does nothing
        struct NoFfmpeg;
        impl ProcessHost for NoFfmpeg {
            fn ffmpeg_path(&self) -> Option<String> {
                None
            }
            fn spawn(&self, _: &[String]) -> Option<Box<dyn Process>> {
                None
            }
        }
        let mut st2 = state("/v.mp4", 2, 2);
        st2.request(0.0, false);
        assert_eq!(d.poll(&mut st2, &NoFfmpeg, "/v.mp4"), Poll::Idle);
    }
}
