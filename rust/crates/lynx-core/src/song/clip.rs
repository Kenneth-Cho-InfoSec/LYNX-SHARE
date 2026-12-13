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

// Splits a clip at `tick` (absolute): the original keeps the start and the return value is the rest.
// `tick` must be inside the clip. `cut_fade` is the fade each side of the cut gets.
pub fn split_clip(clip: &mut Clip, tick: i64, cut_fade: i64) -> Clip {
    let mut rest = clip.clone();
    let head = (tick - clip.start).clamp(1, (clip.length - 1).max(1));
    clip.length = head;
    rest.start = clip.start + head;
    rest.offset = clip.offset + head;
    rest.length -= head;
    if clip.kind == ClipKind::Audio {
        // the fade-in stays on the left piece, the fade-out on the right one; the cut's sides lose
        // their fade, tension, shape and manual bit and get FL's declicker choice "Automatic,
        // joined seamlessly" (1), which FL's Slice tool writes there: the pieces play as the uncut
        // clip did
        clip.fade_out = 0;
        clip.fade_out_tension = 0.0;
        clip.linear_fades &= !2u8;
        clip.fade_curve &= !2u8;
        clip.fl_fade_flags = (clip.fl_fade_flags & !(2u32 | (7u32 << 14) | (3u32 << 12))) | (1u32 << 14);
        rest.fade_in = 0;
        rest.fade_in_tension = 0.0;
        rest.linear_fades &= !1u8;
        rest.fade_curve &= !1u8;
        rest.fl_fade_flags = (rest.fl_fade_flags & !(1u32 | (7u32 << 2) | (3u32 << 8))) | (1u32 << 2);
        clip.fade_in = clip.fade_in.min(clip.length);
        rest.fade_out = rest.fade_out.min(rest.length);
        clip.crossfade_in = clip.crossfade_in.min(clip.length);
        clip.crossfade_out = 0;
        rest.crossfade_in = 0;
        rest.crossfade_out = rest.crossfade_out.min(rest.length);
        if cut_fade > 0 {
            // (a fade the user can see and move: FL keeps a fade only on a side marked manual)
            clip.fade_out = (cut_fade.min(clip.length - clip.fade_in)).max(0);
            rest.fade_in = (cut_fade.min(rest.length - rest.fade_out)).max(0);
            if clip.fade_out > 0 {
                clip.fl_fade_flags |= 2;
            }
            if rest.fade_in > 0 {
                rest.fl_fade_flags |= 1;
            }
        // the user's split fades / crossfade, only inside a Playlist cut gesture
        } else if let Some(fades) = super::fade_defaults::active_split() {
            super::fade_defaults::apply_split(clip, &mut rest, &fades);
        }
    }
    rest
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

    #[test]
    fn splitting_keeps_the_outer_fades() {
        let mut c = Clip {
            kind: ClipKind::Audio,
            start: 100,
            length: 400,
            offset: 50,
            fade_in: 20,
            fade_out: 30,
            ..Default::default()
        };
        let rest = split_clip(&mut c, 300, 0);
        assert_eq!(c.length, 200);
        assert_eq!(rest.start, 300);
        assert_eq!(rest.offset, 250);
        assert_eq!(rest.length, 200);
        assert_eq!(c.fade_in, 20);
        assert_eq!(c.fade_out, 0);
        assert_eq!(rest.fade_in, 0);
        assert_eq!(rest.fade_out, 30);

        // a cut fade marks both sides manual
        let mut c2 = Clip { kind: ClipKind::Audio, length: 400, ..Default::default() };
        let r2 = split_clip(&mut c2, 200, 50);
        assert_eq!(c2.fade_out, 50);
        assert_eq!(r2.fade_in, 50);
        assert_eq!(c2.fl_fade_flags & 2, 2);
        assert_eq!(r2.fl_fade_flags & 1, 1);

        // a pattern clip: only the length and position change
        let mut p = Clip { start: 0, length: 100, ..Default::default() };
        let pr = split_clip(&mut p, 40, 0);
        assert_eq!((p.start, p.length), (0, 40));
        assert_eq!((pr.start, pr.length), (40, 60));
    }
}
