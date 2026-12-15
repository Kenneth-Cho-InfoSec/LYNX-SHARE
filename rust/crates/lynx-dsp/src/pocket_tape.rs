//! Port of `src/core/PocketTape.h` (round 188h): FL Studio Mobile's "tape" — a loop whose phase
//! advances by a speed (one loop = the delay); each sample is recorded with its time stamp and the
//! previous loop is read back by linear interpolation between stamps; the speed glides to its target
//! by 0.1 % per sample (a Time change bends the pitch). Used by Pocket Tape Delay and Pocket
//! MultiFX's flanger; internal to the Pocket engines.
//!
//! Operation order and the float/double roundings follow the header: the read-back fraction mixes
//! `float`-cast stamps in double, the read sample is rounded to `float`, and values under 1e-9 in
//! magnitude read back as exact silence.

/// One recorded sample and the loop phase at which it was written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub s: f32,
    pub t: f64,
}

/// One loop of stamped points, plus the point just before index 0 (the previous loop's last point,
/// one loop earlier).
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    /// Count recorded + one extra point appended at the wrap.
    pub points: Vec<Point>,
    pub before: Point,
    pub count: i32,
    pub cursor: i32,
}

impl Default for Loop {
    fn default() -> Self {
        Loop {
            points: Vec::new(),
            before: Point { s: 0.0, t: -1.0 },
            count: 0,
            cursor: 0,
        }
    }
}

impl Loop {
    fn clear(&mut self) {
        for p in &mut self.points {
            *p = Point::default();
        }
        self.before = Point { s: 0.0, t: -1.0 };
        self.count = 0;
        self.cursor = 0;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tape {
    pub w: Loop,
    pub r: Loop,
    pub n: i32,
    pub pos: f64,
    pub v: f64,
    pub target: f64,
    pub fb: f32,
}

impl Default for Tape {
    fn default() -> Self {
        Tape {
            w: Loop::default(),
            r: Loop::default(),
            n: 4,
            pos: 0.0,
            v: -1.0,
            target: 0.0,
            fb: 0.0,
        }
    }
}

impl Tape {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allocate(&mut self, samples: i32) {
        self.n = samples;
        let len = (samples as i64 + 258).max(0) as usize;
        self.w.points = vec![Point::default(); len];
        self.r.points = vec![Point::default(); len];
    }

    pub fn clear(&mut self) {
        self.w.clear();
        self.r.clear();
        self.pos = 0.0;
        self.v = -1.0;
    }

    pub fn set_delay(&mut self, t: f64) {
        let t = if !t.is_finite() || t < 0.0 { 0.0 } else { t };
        let m = 2.0 / self.n as f64;
        self.target = 1.0 / (((1.0 - m) * t + m) * self.n as f64);
    }

    pub fn tick(&mut self, x: f32) -> f32 {
        let mut echo = 0.0f32;
        while self.r.cursor <= self.r.count {
            let p0 = if self.r.cursor == 0 {
                self.r.before
            } else {
                self.r.points[(self.r.cursor - 1) as usize]
            };
            let p1 = self.r.points[self.r.cursor as usize];
            if self.pos <= p1.t {
                let t0 = p0.t as f32;
                let t1 = p1.t as f32;
                let frac = if t0 < t1 {
                    (self.pos - t0 as f64) / (t1 - t0) as f64
                } else {
                    0.0
                };
                echo = (p0.s as f64 + (p1.s as f64 - p0.s as f64) * frac) as f32;
                if echo > -1e-9 && echo < 1e-9 {
                    echo = 0.0;
                }
                break;
            }
            self.r.cursor += 1;
        }
        self.advance(x + echo * 1.0f32 * self.fb);
        echo
    }

    pub fn advance(&mut self, y: f32) {
        if self.v < 0.0 {
            self.v = self.target;
        }
        self.pos += self.v.clamp(1.0 / self.n as f64, 0.9);
        if self.pos >= 1.0 {
            self.w.before = if self.r.count > 0 {
                self.r.points[(self.r.count - 1) as usize]
            } else {
                Point::default()
            };
            self.w.before.t -= 1.0;
            if self.w.count < self.w.points.len() as i32 {
                self.w.points[self.w.count as usize] = Point { s: y, t: self.pos };
            }
            self.w.cursor = 0;
            std::mem::swap(&mut self.w, &mut self.r);
            self.pos -= 1.0;
            self.w.count = 0;
        }
        if self.w.count < self.w.points.len() as i32 - 1 {
            self.w.points[self.w.count as usize] = Point { s: y, t: self.pos };
            self.w.count += 1;
        }
        self.v += (self.target - self.v) * 0.001;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(tape: &mut Tape, input: &[f32]) -> Vec<f32> {
        input.iter().map(|&x| tape.tick(x)).collect()
    }

    #[test]
    fn defaults_and_allocate() {
        let mut tape = Tape::new();
        assert_eq!(tape.n, 4);
        assert_eq!(tape.pos, 0.0);
        assert_eq!(tape.v, -1.0);
        assert_eq!(tape.target, 0.0);
        assert_eq!(tape.fb, 0.0);
        assert_eq!(tape.w.before, Point { s: 0.0, t: -1.0 });
        tape.allocate(100);
        assert_eq!(tape.n, 100);
        assert_eq!(tape.w.points.len(), 358);
        assert_eq!(tape.r.points.len(), 358);
        assert!(tape.w.points.iter().all(|p| *p == Point::default()));
    }

    #[test]
    fn set_delay_law() {
        let mut tape = Tape::new();
        tape.allocate(1000);
        tape.set_delay(1.0);
        assert!((tape.target - 0.001).abs() < 1e-12);
        tape.set_delay(0.5);
        assert!((tape.target - 1.0 / 501.0).abs() < 1e-12, "{}", tape.target);
        tape.set_delay(0.0);
        assert!((tape.target - 0.5).abs() < 1e-12);
        // negative and non-finite delays read as 0
        for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            tape.set_delay(bad);
            assert!((tape.target - 0.5).abs() < 1e-12, "{bad} -> {}", tape.target);
        }
    }

    #[test]
    fn impulse_echoes_one_loop_later_through_interpolation() {
        // One loop = n samples at setDelay(1): the first read-back interpolates from the
        // pre-loop point (t=-1, s=0) toward the impulse stamp (t=1/8, s=1) at phase 0,
        // giving 8/9; the stamp itself is reached exactly one tick later.
        let mut tape = Tape::new();
        tape.allocate(8);
        tape.set_delay(1.0);
        let mut input = vec![0.0f32; 24];
        input[0] = 1.0;
        let out = run(&mut tape, &input);
        assert!(out[..8].iter().all(|&e| e == 0.0), "{out:?}");
        assert!((out[8] - 8.0 / 9.0).abs() < 1e-6, "{}", out[8]);
        assert_eq!(out[9], 1.0);
        assert!(out[10..].iter().all(|&e| e == 0.0), "{out:?}");
    }

    #[test]
    fn feedback_repeats_the_loop_at_the_feedback_gain() {
        let mut tape = Tape::new();
        tape.allocate(8);
        tape.set_delay(1.0);
        tape.fb = 0.5;
        let mut input = vec![0.0f32; 40];
        input[0] = 1.0;
        let out = run(&mut tape, &input);
        let second_loop_peak = out[17..25].iter().cloned().fold(0.0f32, f32::max);
        assert!((second_loop_peak - 0.5).abs() < 1e-6, "peak {second_loop_peak}");
        let third_loop_peak = out[25..33].iter().cloned().fold(0.0f32, f32::max);
        assert!((third_loop_peak - 0.25).abs() < 1e-6, "peak {third_loop_peak}");
    }

    #[test]
    fn silence_and_sub_threshold_read_back_as_zero() {
        let mut tape = Tape::new();
        tape.allocate(16);
        tape.set_delay(1.0);
        tape.fb = 0.9;
        let out = run(&mut tape, &vec![0.0f32; 64]);
        assert!(out.iter().all(|&e| e == 0.0));
        // echoes under 1e-9 in magnitude are flushed to exact zero
        let mut tape = Tape::new();
        tape.allocate(16);
        tape.set_delay(1.0);
        tape.fb = 1.0;
        let mut input = vec![0.0f32; 64];
        input[0] = 1e-12;
        let out = run(&mut tape, &input);
        assert!(out.iter().all(|&e| e == 0.0), "{out:?}");
    }

    #[test]
    fn speed_glides_by_a_tenth_of_a_percent_per_sample() {
        let mut tape = Tape::new();
        tape.allocate(1000);
        tape.set_delay(1.0);
        tape.tick(0.0);
        // first advance snaps the -1 sentinel to the target
        assert!((tape.v - 0.001).abs() < 1e-12, "{}", tape.v);
        tape.set_delay(0.0); // target now 0.5
        let before = tape.v;
        tape.advance(0.0);
        let expected = before + (0.5 - before) * 0.001;
        assert!((tape.v - expected).abs() < 1e-12, "{} vs {expected}", tape.v);
    }

    #[test]
    fn clear_restarts_the_tape_but_keeps_the_delay() {
        let mut tape = Tape::new();
        tape.allocate(8);
        tape.set_delay(1.0);
        let mut input = vec![0.0f32; 20];
        input[0] = 1.0;
        let _ = run(&mut tape, &input);
        tape.clear();
        assert_eq!(tape.pos, 0.0);
        assert_eq!(tape.v, -1.0);
        assert_eq!(tape.w.count, 0);
        assert_eq!(tape.r.count, 0);
        assert_eq!(tape.w.cursor, 0);
        assert_eq!(tape.w.before, Point { s: 0.0, t: -1.0 });
        assert!((tape.target - 0.125).abs() < 1e-12);
        let out = run(&mut tape, &input);
        assert!(out[..8].iter().all(|&e| e == 0.0));
        assert_eq!(out[9], 1.0);
    }

    #[test]
    fn longer_delay_is_a_proportional_loop() {
        // setDelay(0.25) on n=64: target = 1/((1-2/64)*0.25*64 + ... ) per the header formula;
        // the loop still takes 64 ticks per wrap, so the impulse peaks 64 ticks later.
        let mut tape = Tape::new();
        tape.allocate(64);
        tape.set_delay(0.25);
        let mut input = vec![0.0f32; 140];
        input[0] = 0.75;
        let out = run(&mut tape, &input);
        assert!(out[..64].iter().all(|&e| e == 0.0));
        let peak_at = out
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(peak_at, 65, "out={out:?}");
        assert_eq!(out[65], 0.75);
    }
}
