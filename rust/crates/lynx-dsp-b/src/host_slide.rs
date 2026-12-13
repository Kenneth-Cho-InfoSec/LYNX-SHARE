//! Port of `src/core/HostSlide.h` (+ `HostSlide.cpp` where it has a body).
//!
//! FL's slide notes on a native generator (issue #14): a slide note does not start a voice; the host moves the
//! pitch of the channel's sounding voices to the slide note's pitch, linearly in cents, over the slide note's
//! length. One `HostSlide` per voice. The rack sets the thread-local `pending_*` values around the engine calls;
//! they mirror the C++ statics one for one.

use std::cell::RefCell;

#[derive(Clone, Copy, Debug)]
pub struct GlideIn {
    pub from_cents: f32,
    pub samples: f32,
    pub taken: bool,
}

impl Default for GlideIn {
    fn default() -> Self {
        Self { from_cents: 0.0, samples: 0.0, taken: false }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Steps {
    pub ticks: i32,
    pub fraction: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Shift {
    pub on: bool,
    pub cents: f32,
    pub slide_key: i32,
    pub keys: [u64; 2],
}

impl Default for Shift {
    fn default() -> Self {
        Self { on: false, cents: 0.0, slide_key: 60, keys: [0; 2] }
    }
}

impl Shift {
    pub fn moves(&self, key: i32) -> bool {
        key >= 0 && key < 128 && ((self.keys[(key >> 6) as usize] >> (key & 63)) & 1) != 0
    }
}

thread_local! {
    static PENDING_GLIDE: RefCell<GlideIn> = RefCell::new(GlideIn::default());
    static PENDING_STEPS: RefCell<Steps> = RefCell::new(Steps::default());
    static PENDING_SHIFT: RefCell<Shift> = RefCell::new(Shift::default());
}

pub fn pending_glide<R>(f: impl FnOnce(&mut GlideIn) -> R) -> R {
    PENDING_GLIDE.with(|g| f(&mut g.borrow_mut()))
}

pub fn pending_steps<R>(f: impl FnOnce(&Steps) -> R) -> R {
    PENDING_STEPS.with(|s| f(&s.borrow()))
}

pub fn pending_shift<R>(f: impl FnOnce(&Shift) -> R) -> R {
    PENDING_SHIFT.with(|s| f(&s.borrow()))
}

/// set a pending glide (the rack's side of `HostSlide::pendingGlide()`)
pub fn set_pending_glide(g: GlideIn) {
    PENDING_GLIDE.with(|p| *p.borrow_mut() = g);
}

/// set pending steps (the rack's side of `HostSlide::pendingSteps()`)
pub fn set_pending_steps(s: Steps) {
    PENDING_STEPS.with(|p| *p.borrow_mut() = s);
}

/// set the pending shift (the rack's side of `HostSlide::pendingShift()`)
pub fn set_pending_shift(s: Shift) {
    PENDING_SHIFT.with(|p| *p.borrow_mut() = s);
}

#[derive(Clone, Copy, Debug)]
pub struct HostSlide {
    pub cents: f32,  // how far the voice has moved from its note's pitch
    pub target: f32, // where it is going (cents from its note's pitch)
    pub left: f32,   // samples still to go
    pub step: f32,   // cents per sample
    // the channel PITCH knob and main pitch, live (round 167a)
    pub live_ref: f32,     // what the voice took at its note on (NaN = not tracked)
    pub live_applied: f32, // how far the voice has moved since
    pub jump: f32,         // a move the next advance() applies at once
    pub steps_left: i32,   // steps of a stepped slide still to come
    pub step_size: f32,    // cents each
    pub step_every: f64,   // samples between two steps
    pub step_due: f64,     // until the next one
}

impl Default for HostSlide {
    fn default() -> Self {
        Self {
            cents: 0.0,
            target: 0.0,
            left: 0.0,
            step: 0.0,
            live_ref: f32::NAN,
            live_applied: 0.0,
            jump: 0.0,
            steps_left: 0,
            step_size: 0.0,
            step_every: 0.0,
            step_due: 0.0,
        }
    }
}

impl HostSlide {
    /// the note on: the channel's pitch the voice was started with; `rate` = engine samples per host sample
    pub fn anchor(&mut self, live_ref: f32, rate: f32) {
        self.live_ref = live_ref;
        self.live_applied = 0.0;
        let (from, samples) = pending_glide(|g| (g.from_cents, g.samples));
        if samples > 0.0 {
            self.jump = 0.0;
            self.cents = 0.0;
            self.start(-from, samples * rate);
            pending_glide(|g| g.taken = true);
        }
    }

    /// the channel's pitch now: the voice jumps to it (applied at the next advance())
    pub fn follow(&mut self, now: f32) {
        if self.live_ref.is_nan() || !now.is_finite() {
            return;
        }
        let want = now - self.live_ref;
        if want != self.live_applied {
            self.jump += want - self.live_applied;
            self.live_applied = want;
        }
    }

    /// glide from where the voice is now to `to_cents` (from its note's pitch) over `samples`
    pub fn start(&mut self, mut to_cents: f32, samples: f32) {
        let (shift_on, moves, shift_cents, slide_key) =
            pending_shift(|s| (s.on, s.moves(s.slide_key - (to_cents / 100.0).round() as i32), s.cents, s.slide_key));
        let _ = slide_key;
        if shift_on {
            if !moves {
                return;
            }
            to_cents = shift_cents + if self.live_ref.is_nan() { 0.0 } else { self.live_applied };
        }
        self.target = to_cents - self.jump;
        self.left = fmax(1.0, samples);
        let steps_ticks = pending_steps(|s| s.ticks);
        let steps_fraction = pending_steps(|s| s.fraction);
        if steps_ticks > 0 {
            self.steps_left = steps_ticks + 1;
            self.step_size = (self.target - self.cents) / self.steps_left as f32;
            self.step_every = self.left as f64 * steps_fraction as f64;
            self.step_due = 0.0;
            self.step = 0.0;
            return;
        }
        self.steps_left = 0;
        self.step = (self.target - self.cents) / self.left;
    }

    /// `n` samples went by: the new offset (cents)
    pub fn advance(&mut self, n: f32) -> f32 {
        if self.jump != 0.0 {
            self.cents += self.jump;
            self.target += self.jump;
            self.jump = 0.0;
        }
        if self.left <= 0.0 {
            return self.cents;
        }
        if self.steps_left > 0 {
            let mut remaining = n as f64;
            let tolerance = 1.0e-3 * self.step_every + 1.0e-6;
            while self.steps_left > 0 && remaining + tolerance >= self.step_due {
                remaining -= self.step_due;
                self.step_due = self.step_every;
                self.cents += self.step_size;
                self.steps_left -= 1;
            }
            if self.steps_left == 0 {
                self.cents = self.target;
                self.left = 0.0;
            } else {
                self.step_due -= remaining;
            }
            return self.cents;
        }
        if n >= self.left {
            self.cents = self.target;
            self.left = 0.0;
        } else {
            self.cents += self.step * n;
            self.left -= n;
        }
        self.cents
    }

    /// for an engine that moves the pitch before it renders `n` samples
    pub fn advance_first(&mut self, n: f32) -> f32 {
        if self.steps_left <= 0 {
            return self.advance(n);
        }
        let now = self.advance(0.0);
        if self.steps_left > 0 {
            self.step_due -= n as f64;
        }
        now
    }

    pub fn moving(&self) -> bool {
        self.left > 0.0 || self.jump != 0.0
    }

    pub fn stepping(&self) -> bool {
        self.steps_left > 0
    }
}

/// What an engine keeps of `Instrument::setChannelPitchNow` (round 167a).
#[derive(Clone, Copy, Debug)]
pub struct LiveChannelPitch {
    pub knob: f32,
    pub rest: f32,
}

impl Default for LiveChannelPitch {
    fn default() -> Self {
        Self { knob: f32::NAN, rest: f32::NAN }
    }
}

impl LiveChannelPitch {
    pub fn set(&mut self, k: f32, r: f32) {
        self.knob = k;
        self.rest = r;
    }
    pub fn now(&self) -> f32 {
        self.knob + self.rest
    }
    /// a voice started with `knob_used` + this block's fine tune and main pitch
    pub fn reference(&self, knob_used: f32) -> f32 {
        knob_used + self.rest
    }
}

#[inline]
pub fn fmax(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}
#[inline]
pub fn fmin(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}
#[inline]
pub fn fmax64(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}
#[inline]
pub fn fmin64(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
