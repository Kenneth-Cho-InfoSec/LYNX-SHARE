//! Playlist clips and their pattern passes. Port of `Clip`, `ClipPasses` and their helpers in `Song.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::meter::PPQ;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ClipKind {
    #[default]
    Pattern,
    Audio,
    Automation,
}

// A block in the Playlist: a section of a pattern, or a section of an audioClip channel's audio.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub pattern: i32,
    pub track: i32,
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub offset_fraction: f32,
    pub kind: ClipKind,
    pub note: u16,
    pub channel: i32,
    pub automation: i32,
    pub fade_in: i64,
    pub fade_out: i64,
    pub fade_in_tension: f32,
    pub fade_out_tension: f32,
    pub linear_fades: u8,
    pub fl_fade_flags: u32,
    pub gain: f32,
    pub pan: f32,
    pub muted: bool,
    pub ghosts_hidden: bool,
    pub pitch: f32,
    pub reversed: bool,
    pub grid_slot: i16,
    pub envelope: i32,
    pub stretch: f64,
    pub crossfade_in: i64,
    pub crossfade_out: i64,
    pub uid: u64,
    pub fade_curve: u8,
    pub follow_key: bool,
    pub key_shift: i8,
    pub groove: u32,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            pattern: 0,
            track: 0,
            start: 0,
            length: 0,
            offset: 0,
            offset_fraction: 0.0,
            kind: ClipKind::Pattern,
            note: 0,
            channel: -1,
            automation: -1,
            fade_in: 0,
            fade_out: 0,
            fade_in_tension: 0.0,
            fade_out_tension: 0.0,
            linear_fades: 0,
            fl_fade_flags: 0,
            gain: 1.0,
            pan: 0.0,
            muted: false,
            ghosts_hidden: false,
            pitch: 0.0,
            reversed: false,
            grid_slot: -1,
            envelope: -1,
            stretch: 1.0,
            crossfade_in: 0,
            crossfade_out: 0,
            uid: 0,
            fade_curve: 0,
            follow_key: false,
            key_shift: 0,
            groove: 0,
        }
    }
}

impl Clip {
    pub fn end(&self) -> i64 {
        self.start + self.length
    }
    pub fn effective_fade_in(&self) -> i64 {
        if self.crossfade_in > 0 {
            self.crossfade_in
        } else {
            self.fade_in
        }
    }
    pub fn effective_fade_out(&self) -> i64 {
        if self.crossfade_out > 0 {
            self.crossfade_out
        } else {
            self.fade_out
        }
    }
}

static STRETCHED_CLIPS_LOOP: AtomicBool = AtomicBool::new(true);

pub fn stretched_clips_loop_flag() -> &'static AtomicBool {
    &STRETCHED_CLIPS_LOOP
}
pub fn stretched_clips_loop() -> bool {
    STRETCHED_CLIPS_LOOP.load(Ordering::Relaxed)
}
pub fn set_stretched_clips_loop(on: bool) {
    STRETCHED_CLIPS_LOOP.store(on, Ordering::Relaxed);
}

// The pattern tick that song tick `tick` inside clip `c` plays, wrapped around `pattern_length` when the
// clip reaches past its pattern and stretched_clips_loop() is on.
pub fn pattern_tick_in_clip(c: &Clip, tick: f64, pattern_length: i64) -> f64 {
    let local = tick - c.start as f64 + c.offset as f64;
    if !stretched_clips_loop() || pattern_length <= 0 || c.offset + c.length <= pattern_length || local < pattern_length as f64 {
        return local;
    }
    local % pattern_length as f64
}

// The passes of a pattern clip's pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipPasses {
    pub first: i64,
    pub last: i64,
    pub length: i64,
    pub loops: bool,
}

impl Default for ClipPasses {
    fn default() -> Self {
        Self { first: 0, last: 0, length: 1, loops: false }
    }
}

pub fn clip_passes(c: &Clip, pattern_length: i64) -> ClipPasses {
    let mut p = ClipPasses { length: if pattern_length > 0 { pattern_length } else { 1 }, ..Default::default() };
    p.loops = stretched_clips_loop() && c.length > 0 && c.offset + c.length > p.length;
    if p.loops {
        p.first = c.offset / p.length;
        p.last = (c.offset + c.length - 1) / p.length;
    }
    p
}

// The fade a Playlist cut gives each of its sides at `bpm` (ticks): 5 ms, REAPER's default split fade.
pub fn cut_fade_ticks(bpm: f64) -> i64 {
    let ticks = 5.0 / 1000.0 * bpm.max(1.0) / 60.0 * PPQ as f64;
    (ticks.round() as i64).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_ends_and_fades() {
        let mut c = Clip { start: 100, length: 50, fade_in: 10, fade_out: 5, ..Default::default() };
        assert_eq!(c.end(), 150);
        assert_eq!((c.effective_fade_in(), c.effective_fade_out()), (10, 5));
        c.crossfade_in = 20;
        c.crossfade_out = 1;
        assert_eq!((c.effective_fade_in(), c.effective_fade_out()), (20, 1));
    }

    #[test]
    fn pattern_passes_loop_past_the_pattern() {
        set_stretched_clips_loop(true);
        let c = Clip { start: 100, offset: 0, length: 250, ..Default::default() };
        let p = clip_passes(&c, 100);
        assert!(p.loops);
        assert_eq!((p.first, p.last, p.length), (0, 2, 100));
        // local tick wraps inside the clip
        assert_eq!(pattern_tick_in_clip(&c, 100.0, 100), 0.0);
        assert_eq!(pattern_tick_in_clip(&c, 150.0, 100), 50.0);
        assert_eq!(pattern_tick_in_clip(&c, 220.0, 100), 20.0);
        // a clip inside one pattern pass does not wrap
        let inside = Clip { start: 0, offset: 10, length: 50, ..Default::default() };
        assert!(!clip_passes(&inside, 100).loops);
        assert_eq!(pattern_tick_in_clip(&inside, 20.0, 100), 30.0);
        // the flag off: FL's behaviour (no wrapping, one pass)
        set_stretched_clips_loop(false);
        assert!(!clip_passes(&c, 100).loops);
        assert_eq!(pattern_tick_in_clip(&c, 220.0, 100), 120.0);
        set_stretched_clips_loop(true);
    }

    #[test]
    fn cut_fade_is_five_ms() {
        // 5 ms at 120 BPM: 0.005 s · 2 beats/s · 960 ticks = 9.6 ticks
        assert_eq!(cut_fade_ticks(120.0), 10);
        assert_eq!(cut_fade_ticks(0.0), 1); // (at least one tick)
        assert!(cut_fade_ticks(240.0) > cut_fade_ticks(120.0));
    }
}
