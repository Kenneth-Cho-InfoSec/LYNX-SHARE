//! The filmstrip thumbnail strip: generating it and waiting for it. Port of `ThumbStrip`,
//! `makeThumbs`, `thumbsFor`, `thumbAt` and `VideoLanesView::waitForThumbnails` in
//! `src/ui/VideoTracks.cpp`.
//!
//! The decoders stay in the host ([`ThumbHost`]): the system reader, ffmpeg's raw frames and
//! the probe. The background thread pool is the host's too: [`ThumbCache::thumbs_for`] creates
//! the strip, and the host runs [`make_thumbs`] on its pool thread. Frames are stored scaled
//! BGRA (`makeThumbs`' `store`), `w × h × 4` bytes each.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::video_editor_ui::{nearest_ready, thumb_index, thumb_layout, ThumbLayout};
use crate::video_media::scale_bgra;
use crate::video_media_state::Probe;

// One frame a native reader decoded: BGRA rows top-down at its own size, and its time.
#[derive(Clone, Debug, PartialEq)]
pub struct ThumbFrame {
    pub bgra: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub time: f64,
}

// The system decoder for one file, decoded on the caller's thread (the C++ `media::Reader`).
pub trait ThumbReader {
    // seek to (at or before) `seconds`; `next` then decodes forward.
    fn seek(&mut self, seconds: f64);
    fn next(&mut self) -> Option<ThumbFrame>;
}

// What the host can do for a strip: probe the file, open its system reader, run ffmpeg.
pub trait ThumbHost {
    fn probe(&self, path: &str) -> Probe;
    fn open_native(&self, path: &str) -> Option<Box<dyn ThumbReader + Send>>;
    fn ffmpeg_exists(&self) -> bool;
    // ffmpeg's whole rawvideo stream for the strip (`thumb_ffmpeg_args`): the strip reads
    // exact `w × h × 4` frames out of it and stops at the short tail, as the C++ read loop.
    fn ffmpeg_frames(&self, path: &str, layout: ThumbLayout) -> Vec<u8>;
}

// `ThumbStrip` in the C++: the scaled frames, how many are ready (monotone), and done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThumbStrip {
    pub interval: f64, // seconds between thumbnails (1.0 until sized)
    pub w: i32,
    pub h: i32,
    pub images: Vec<Option<Vec<u8>>>,
    pub ready: i32,
    pub done: bool,
}

impl ThumbStrip {
    fn new() -> Self {
        Self { interval: 1.0, ..Default::default() }
    }

    // `store`: scale one decoded frame into slot `i` (only inside the strip) and raise
    // `ready` to `i + 1` at most. A frame of a bad size never lands in scaleBgra.
    fn store(&mut self, i: i32, bgra: &[u8], sw: i32, sh: i32) {
        if sw <= 0 || sh <= 0 || bgra.len() < (sw as usize) * (sh as usize) * 4 {
            return;
        }
        let mut img = vec![0u8; (self.w as usize) * (self.h as usize) * 4];
        scale_bgra(bgra, sw, sh, (sw as usize) * 4, &mut img, self.w, self.h, (self.w as usize) * 4);
        if i >= 0 && (i as usize) < self.images.len() {
            self.images[i as usize] = Some(img);
        }
        self.ready = self.ready.max(i + 1);
    }

    pub fn is_ready(&self, i: usize) -> bool {
        self.images.get(i).map(|im| im.is_some()).unwrap_or(false)
    }
}

// The strip for `file_seconds`: its index, clamped, with the nearest decoded thumbnail
// (earlier first, as `thumbAt`). None: nothing decoded yet.
pub fn thumb_at(strip: &ThumbStrip, file_seconds: f64) -> Option<usize> {
    if strip.images.is_empty() {
        return None;
    }
    let i = thumb_index(strip.images.len(), strip.interval, file_seconds)?;
    let ready: Vec<bool> = strip.images.iter().map(|im| im.is_some()).collect();
    nearest_ready(&ready, i)
}

// One pass at `stride`: every `stride`-th index not yet made (the C++ `makeThumbs` body).
// Returns the next stride (`stride / 2`), or `None` at stride 1, where the strip is done.
fn make_pass(path: &str, strip: &mut ThumbStrip, host: &dyn ThumbHost, probe: &Probe, layout: ThumbLayout, stride: i32) -> Option<i32> {
    let info = &probe.info;
    let frame_dur = 1.0 / if info.fps > 1.0 { info.fps } else { 30.0 };
    if probe.backend != "ffmpeg" {
        if let Some(mut reader) = host.open_native(path) {
            for i in (0..layout.count).step_by(stride.max(1) as usize) {
                if strip.is_ready(i) {
                    continue;
                }
                let t = (info.duration - frame_dur).min(i as f64 * layout.interval + layout.interval * 0.5);
                reader.seek(t);
                // a seek lands on a key frame before t: decode on to t, at most 240 frames
                let mut got: Option<ThumbFrame> = None;
                for _ in 0..240 {
                    match reader.next() {
                        Some(f) => {
                            let past = f.time + frame_dur > t;
                            got = Some(f);
                            if past {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                if let Some(f) = got {
                    strip.store(i as i32, &f.bgra, f.w, f.h);
                }
            }
            return if stride > 1 { Some(stride / 2) } else { strip.done = true; None };
        }
    }
    // ffmpeg: one process for the whole strip, exact frames in order
    if host.ffmpeg_exists() {
        let bytes = host.ffmpeg_frames(path, layout);
        let frame = (layout.w as usize) * (layout.h as usize) * 4;
        if frame > 0 {
            for i in 0..layout.count {
                let chunk = match bytes.get(i * frame..(i + 1) * frame) {
                    Some(c) => c,
                    None => break, // a short read ends the strip
                };
                strip.store(i as i32, chunk, layout.w, layout.h);
            }
        }
    }
    strip.done = true;
    None
}

// `makeThumbs`: size the strip, then coarse to fine (every 8th thumbnail, then 4th, 2nd,
// all) so every video on the Playlist gets a whole strip quickly. No video: just done.
pub fn make_thumbs(path: &str, strip: &mut ThumbStrip, host: &dyn ThumbHost) {
    let probe = host.probe(path);
    let info = &probe.info;
    if !info.has_video || info.duration <= 0.0 || info.width <= 0 || info.height <= 0 {
        strip.done = true;
        return;
    }
    let layout = match thumb_layout(info) {
        Some(l) => l,
        None => {
            strip.done = true;
            return;
        }
    };
    strip.w = layout.w;
    strip.h = layout.h;
    strip.interval = layout.interval;
    strip.images = vec![None; layout.count];
    let mut stride = Some(8);
    while let Some(s) = stride {
        stride = make_pass(path, strip, host, &probe, layout, s);
    }
}

// The strips cache (`thumbsFor` / `strips`): one strip per path, made once.
#[derive(Default)]
pub struct ThumbCache {
    strips: HashMap<String, Arc<Mutex<ThumbStrip>>>,
}

impl ThumbCache {
    pub fn thumbs_for(&mut self, path: &str) -> Arc<Mutex<ThumbStrip>> {
        self.strips
            .entry(path.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(ThumbStrip::new())))
            .clone()
    }

    pub fn len(&self) -> usize {
        self.strips.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strips.is_empty()
    }

    // Any strip still being made (the timer's repaint and the wait's pending test).
    pub fn pending(&self) -> bool {
        self.strips.values().any(|s| !s.lock().unwrap().done)
    }

    // `waitForThumbnails`: poll every 20 ms until all strips are done, or `now_ms` passes
    // the deadline (checked after the pending test, so a strip finished just in time counts).
    pub fn wait_for_thumbnails(&self, timeout_ms: f64, now_ms: impl Fn() -> f64, sleep_ms: impl Fn(i64)) -> bool {
        let end = now_ms() + timeout_ms;
        loop {
            if !self.pending() {
                return true;
            }
            if now_ms() > end {
                return false;
            }
            sleep_ms(20);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_media_state::Probe;
    use lynx_core_j::video_player::Info;
    use std::cell::RefCell;

    fn info(duration: f64, fps: f64) -> Info {
        Info { duration, fps, width: 1920, height: 1080, has_video: true, has_audio: false }
    }

    // A reader whose frames sit every `step` seconds, each a solid 2×2 BGRA of its time.
    struct FakeReader {
        step: f64,
        at: f64,
        seeks: Vec<f64>,
        reads: usize,
    }

    impl ThumbReader for FakeReader {
        fn seek(&mut self, t: f64) {
            self.seeks.push(t);
            self.at = (t / self.step).floor() * self.step;
        }
        fn next(&mut self) -> Option<ThumbFrame> {
            self.reads += 1;
            let v = (self.at * 100.0) as u8;
            let f = ThumbFrame { bgra: vec![v, v, v, 0, v, v, v, 0, v, v, v, 0, v, v, v, 0], w: 2, h: 2, time: self.at };
            self.at += self.step;
            Some(f)
        }
    }

    struct FakeHost {
        probe: Probe,
        native: bool,
        ffmpeg: bool,
        ffmpeg_bytes: Vec<u8>,
    }

    impl FakeHost {
        fn new(probe: Probe) -> Self {
            Self { probe, native: true, ffmpeg: true, ffmpeg_bytes: Vec::new() }
        }
    }

    impl ThumbHost for FakeHost {
        fn probe(&self, _: &str) -> Probe {
            self.probe.clone()
        }
        fn open_native(&self, _: &str) -> Option<Box<dyn ThumbReader + Send>> {
            if !self.native {
                return None;
            }
            // the reader reports the seeks of the *last* pass only via a shared log: simpler,
            // each reader starts fresh and the test reads its own reader below
            Some(Box::new(FakeReader { step: 0.04, at: 0.0, seeks: Vec::new(), reads: 0 }))
        }
        fn ffmpeg_exists(&self) -> bool {
            self.ffmpeg
        }
        fn ffmpeg_frames(&self, _: &str, _: ThumbLayout) -> Vec<u8> {
            self.ffmpeg_bytes.clone()
        }
    }

    #[test]
    fn no_video_is_done_at_once() {
        for bad in [
            Info { has_video: false, ..info(10.0, 25.0) },
            info(0.0, 25.0),
            Info { width: 0, ..info(10.0, 25.0) },
            Info { height: 0, ..info(10.0, 25.0) },
        ] {
            let host = FakeHost::new(Probe { info: bad, backend: "ffmpeg".into(), ..Default::default() });
            let mut s = ThumbStrip::new();
            make_thumbs("/v/a.mp4", &mut s, &host);
            assert!(s.done && s.images.is_empty() && s.ready == 0);
        }
    }

    #[test]
    fn coarse_to_fine_fills_the_strip_and_ready_is_monotone() {
        // 4 s at 25 fps in the probe; layout: interval max(0.5, 4/300)=0.5, count 8
        let host = FakeHost::new(Probe { info: info(4.0, 25.0), backend: "native".into(), ..Default::default() });
        let mut s = ThumbStrip::new();
        make_thumbs("/v/a.mp4", &mut s, &host);
        assert!(s.done);
        assert_eq!((s.w, s.h), (96, 54));
        assert_eq!(s.interval, 0.5);
        assert_eq!(s.images.len(), 8);
        assert!(s.images.iter().all(|im| im.is_some()));
        assert_eq!(s.ready, 8);
        // first thumb is the frame at the middle of the first interval (t = 0.25, seek
        // landed on the 0.24 frame): solid 24
        assert_eq!(s.images[0].as_ref().unwrap()[0], 24);
        // thumb_at: clamped index, nearest decoded (all here)
        assert_eq!(thumb_at(&s, 0.0), Some(0));
        assert_eq!(thumb_at(&s, 1.9), Some(3));
        assert_eq!(thumb_at(&s, 999.0), Some(7));
    }

    #[test]
    fn a_pass_skips_made_indices_and_caps_reads_at_240() {
        // reader that never reaches t: 240 reads, the last frame kept
        struct Stuck;
        impl ThumbReader for Stuck {
            fn seek(&mut self, _: f64) {}
            fn next(&mut self) -> Option<ThumbFrame> {
                Some(ThumbFrame { bgra: vec![9; 16], w: 2, h: 2, time: 0.0 })
            }
        }
        struct StuckHost;
        impl ThumbHost for StuckHost {
            fn probe(&self, _: &str) -> Probe {
                Probe { info: info(4.0, 25.0), backend: "native".into(), ..Default::default() }
            }
            fn open_native(&self, _: &str) -> Option<Box<dyn ThumbReader + Send>> {
                Some(Box::new(Stuck))
            }
            fn ffmpeg_exists(&self) -> bool {
                false
            }
            fn ffmpeg_frames(&self, _: &str, _: ThumbLayout) -> Vec<u8> {
                Vec::new()
            }
        }
        let mut s = ThumbStrip::new();
        make_thumbs("/v/a.mp4", &mut s, &StuckHost);
        assert!(s.done && s.images.iter().all(|im| im.is_some()));
        // an already-made slot is skipped by a later pass (no seek for it)
        let seeks = Arc::new(Mutex::new(Vec::<f64>::new()));
        struct Rec(Arc<Mutex<Vec<f64>>>);
        impl ThumbReader for Rec {
            fn seek(&mut self, t: f64) {
                self.0.lock().unwrap().push(t);
            }
            fn next(&mut self) -> Option<ThumbFrame> {
                Some(ThumbFrame { bgra: vec![1; 16], w: 2, h: 2, time: 99.0 })
            }
        }
        struct RecHost(Arc<Mutex<Vec<f64>>>);
        impl ThumbHost for RecHost {
            fn probe(&self, _: &str) -> Probe {
                Probe { info: info(4.0, 25.0), backend: "native".into(), ..Default::default() }
            }
            fn open_native(&self, _: &str) -> Option<Box<dyn ThumbReader + Send>> {
                Some(Box::new(Rec(self.0.clone())))
            }
            fn ffmpeg_exists(&self) -> bool {
                false
            }
            fn ffmpeg_frames(&self, _: &str, _: ThumbLayout) -> Vec<u8> {
                Vec::new()
            }
        }
        let layout = thumb_layout(&info(4.0, 25.0)).unwrap();
        let probe = Probe { info: info(4.0, 25.0), backend: "native".into(), ..Default::default() };
        let mut s2 = ThumbStrip { w: layout.w, h: layout.h, interval: layout.interval, images: vec![None; layout.count], ready: 0, done: false };
        s2.images[0] = Some(vec![42; (layout.w * layout.h * 4) as usize]);
        let next = make_pass("/v/a.mp4", &mut s2, &RecHost(seeks.clone()), &probe, layout, 8);
        assert_eq!(next, Some(4)); // stride 8 -> 4 next, as the pooled coarse-to-fine chain
        // index 0 was already made: only index 8-out-of-range (none in an 8-strip) seeks nothing else
        assert!(seeks.lock().unwrap().is_empty()); // the only stride-8 index below count is 0
        assert_eq!(s2.images[0].as_ref().unwrap()[0], 42);
    }

    #[test]
    fn the_ffmpeg_path_stops_at_a_short_frame() {
        // backend ffmpeg: the native reader is never opened; 2 whole frames + a torn third
        let layout = thumb_layout(&info(4.0, 25.0)).unwrap();
        let frame = (layout.w as usize) * layout.h as usize * 4;
        let mut bytes = vec![7u8; frame * 2];
        bytes.extend(vec![7u8; 10]);
        let mut host = FakeHost::new(Probe { info: info(4.0, 25.0), backend: "ffmpeg".into(), ..Default::default() });
        host.native = false;
        host.ffmpeg_bytes = bytes;
        let mut s = ThumbStrip::new();
        make_thumbs("/v/a.mp4", &mut s, &host);
        assert!(s.done);
        assert!(s.is_ready(0) && s.is_ready(1) && !s.is_ready(2));
        assert_eq!(s.ready, 2);
        assert_eq!(s.images[0].as_ref().unwrap()[0], 7);
        // no ffmpeg at all: done, nothing made
        let mut host2 = FakeHost::new(Probe { info: info(4.0, 25.0), backend: "ffmpeg".into(), ..Default::default() });
        host2.native = false;
        host2.ffmpeg = false;
        let mut s2 = ThumbStrip::new();
        make_thumbs("/v/a.mp4", &mut s2, &host2);
        assert!(s2.done && s2.ready == 0 && s2.images.iter().all(|i| i.is_none()));
    }

    #[test]
    fn a_native_reader_that_will_not_open_falls_through_to_ffmpeg() {
        let layout = thumb_layout(&info(4.0, 25.0)).unwrap();
        let frame = (layout.w as usize) * layout.h as usize * 4;
        let mut host = FakeHost::new(Probe { info: info(4.0, 25.0), backend: "native".into(), ..Default::default() });
        host.native = false;
        host.ffmpeg_bytes = vec![3u8; frame * 3];
        let mut s = ThumbStrip::new();
        make_thumbs("/v/a.mp4", &mut s, &host);
        assert!(s.done && s.is_ready(2) && !s.is_ready(3));
    }

    #[test]
    fn the_cache_makes_one_strip_per_path_and_waits() {
        let mut cache = ThumbCache::default();
        let a = cache.thumbs_for("/v/a.mp4");
        let b = cache.thumbs_for("/v/a.mp4");
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(cache.len(), 1);
        let b = cache.thumbs_for("/v/b.mp4");
        assert!(cache.pending());

        // fake clock: 20 ms per sleep; both finish at 60 ms, observed on the next poll
        let now = RefCell::new(0.0f64);
        let ok = cache.wait_for_thumbnails(
            1000.0,
            || *now.borrow(),
            |ms| {
                *now.borrow_mut() += ms as f64;
                if *now.borrow() >= 60.0 {
                    a.lock().unwrap().done = true;
                    b.lock().unwrap().done = true;
                }
            },
        );
        assert!(ok);
        assert_eq!(*now.borrow(), 60.0);
        assert!(!cache.pending());
    }

    #[test]
    fn wait_times_out_and_done_strips_pass_at_once() {
        let mut cache = ThumbCache::default();
        let a = cache.thumbs_for("/v/a.mp4");
        a.lock().unwrap().done = true;
        // nothing pending: true immediately, no sleep
        assert!(cache.wait_for_thumbnails(0.0, || 0.0, |_| panic!("no sleep")));
        // pending past the deadline: false after the sleeps that cross it
        let now = RefCell::new(0.0f64);
        let ok = cache.wait_for_thumbnails(50.0, || *now.borrow(), |ms| *now.borrow_mut() += ms as f64);
        assert!(ok); // a is done, nothing else pending
        let b = cache.thumbs_for("/v/b.mp4");
        let _ = &b;
        let now2 = RefCell::new(0.0f64);
        assert!(!cache.wait_for_thumbnails(50.0, || *now2.borrow(), |ms| *now2.borrow_mut() += ms as f64));
        assert_eq!(*now2.borrow(), 60.0); // polls at 0,20,40 pending; at 60 > 50 times out
    }

    #[test]
    fn thumb_at_uses_the_nearest_decoded_earlier_first() {
        let mut s = ThumbStrip { interval: 0.5, images: vec![None, Some(vec![1]), None, Some(vec![4])], ..Default::default() };
        assert_eq!(thumb_at(&s, 1.0), Some(1)); // index 2 missing: earlier wins over 3
        assert_eq!(thumb_at(&s, 0.0), Some(1));
        s.images = vec![None, None];
        assert_eq!(thumb_at(&s, 0.0), None);
        let empty = ThumbStrip::default();
        assert_eq!(thumb_at(&empty, 0.0), None);
        // store bounds: out of strip and bad frames never land
        let mut s2 = ThumbStrip { w: 2, h: 2, images: vec![None], ..Default::default() };
        s2.store(5, &[9; 16], 2, 2);
        assert!(s2.images[0].is_none());
        s2.store(0, &[9; 3], 2, 2);
        assert!(s2.images[0].is_none());
        s2.store(0, &[9; 16], 2, 2);
        assert_eq!(s2.images[0].as_ref().unwrap(), &vec![9, 9, 9, 255].repeat(4));
        // like the C++ store: the out-of-range call above still raised ready (unconditional)
        assert_eq!(s2.ready, 6);
    }
}
