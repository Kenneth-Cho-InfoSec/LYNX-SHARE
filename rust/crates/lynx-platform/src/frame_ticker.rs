//! Display-rate animation pacing: which display frames a capped animation runs on, the Animation rate's even divisor,
//! the frame-rate read-out and the time-based meter falloff. Port of the pure logic of `src/ui/FrameTicker.h` and the
//! header-only `src/core/FramePacing.h`; the JUCE vertical-blank attachment, timer and window plumbing are host glue.

/// The animation rate setting: 0 = the display's refresh, a positive cap in Hz, or [`BALANCED_CAP`].
pub const BALANCED_CAP: f64 = -1.0;

fn same(a: f64, b: f64) -> bool {
    a == b
}

/// A cap runs on every n-th display frame, a whole divisor of the refresh (2 % slack, so a 59.94 Hz display with a
/// 60 Hz cap runs at its refresh).
pub fn even_divisor(refresh_hz: f64, cap_hz: f64) -> i32 {
    if refresh_hz <= 0.0 || cap_hz == 0.0 {
        return 1;
    }
    if cap_hz < 0.0 {
        let mut n = 1;
        while refresh_hz / n as f64 > 100.0 * 1.02 && n < 64 {
            n *= 2;
        }
        return n;
    }
    let mut n = 1;
    while refresh_hz / n as f64 > cap_hz * 1.02 && n < 64 {
        n += 1;
    }
    n
}

/// Which display frames a capped animation runs on: time based, a frame once its due time is reached (half a frame
/// early counts), then the due time moves on by one interval. A stamp seen again gets the same answer.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    last_stamp_ms: f64,
    due_ms: f64,
    last_ran: bool,
}

impl Pacer {
    pub fn new() -> Self {
        Self { last_stamp_ms: -1.0, due_ms: 0.0, last_ran: false }
    }

    pub fn runs(&mut self, stamp_ms: f64, period_ms: f64, cap_hz: f64) -> bool {
        if cap_hz <= 0.0 || period_ms <= 0.0 || cap_hz * period_ms / 1000.0 >= 0.9 {
            return true;
        }
        if same(stamp_ms, self.last_stamp_ms) {
            return self.last_ran;
        }
        self.last_stamp_ms = stamp_ms;
        let interval = 1000.0 / cap_hz;
        self.last_ran = stamp_ms + 0.5 * period_ms >= self.due_ms;
        if self.last_ran {
            // on cadence; after a stall it starts again from now instead of catching up
            self.due_ms = (self.due_ms + interval).max(stamp_ms + 0.5 * interval);
        }
        self.last_ran
    }
}

/// Every n-th frame, counted from the frame it last ran on (half a frame of slack for the stamps' jitter).
#[derive(Clone, Debug, Default)]
pub struct Divider {
    last_stamp_ms: f64,
    next_ms: f64,
    last_ran: bool,
}

impl Divider {
    pub fn new() -> Self {
        Self { last_stamp_ms: -1.0, next_ms: 0.0, last_ran: false }
    }

    pub fn runs(&mut self, stamp_ms: f64, period_ms: f64, n: i32) -> bool {
        if n <= 1 || period_ms <= 0.0 {
            return true;
        }
        if same(stamp_ms, self.last_stamp_ms) {
            return self.last_ran;
        }
        self.last_stamp_ms = stamp_ms;
        self.last_ran = stamp_ms >= self.next_ms;
        if self.last_ran {
            self.next_ms = stamp_ms + (n as f64 - 0.5) * period_ms;
        }
        self.last_ran
    }
}

/// The rate LYNX's moving views are drawn at: the display's refresh under the Animation rate cap (0 before the first
/// vertical blank).
pub fn ui_frame_rate(period_ms: f64, rate_limit: i32) -> i32 {
    if period_ms <= 0.0 {
        return 0;
    }
    let refresh = 1000.0 / period_ms;
    let n = if rate_limit != 0 {
        even_divisor(refresh, if rate_limit < 0 { BALANCED_CAP } else { rate_limit as f64 })
    } else {
        1
    };
    (refresh / n.max(1) as f64).round() as i32
}

/// Whether a ticker with `max_hz` runs on this display frame: the user's cap first (evenly), else the ticker's own cap.
pub fn ticker_runs(
    stamp_ms: f64,
    period_ms: f64,
    max_hz: f64,
    rate_limit: i32,
    divider: &mut Divider,
    pacer: &mut Pacer,
) -> bool {
    if period_ms > 0.0 {
        let n = if rate_limit != 0 {
            even_divisor(1000.0 / period_ms, if rate_limit < 0 { BALANCED_CAP } else { rate_limit as f64 })
        } else {
            1
        };
        // 2 % slack: a 72 Hz cap on a 144 Hz display is the same rate as Balanced and must run on the same frames
        if n > 1 && max_hz >= 0.98 * 1000.0 / period_ms / n as f64 {
            return divider.runs(stamp_ms, period_ms, n);
        }
        return pacer.runs(stamp_ms, period_ms, max_hz);
    }
    true
}

/// A smoothed display frame period from vertical-blank stamps (the first stamp starts it).
pub fn track_frame_period(period_ms: &mut f64, last_frame_ms: &mut f64, frame_ms: f64) {
    if *last_frame_ms > 0.0 {
        let delta = frame_ms - *last_frame_ms;
        if delta > 2.0 && delta < 50.0 {
            *period_ms = if *period_ms <= 0.0 { delta } else { *period_ms + 0.05 * (delta.min(*period_ms * 1.5) - *period_ms) };
        }
    }
    *last_frame_ms = frame_ms;
}

/// Time-based falloff for display ballistics written per 30 Hz tick: `per_tick` applied for `elapsed_ms` of display
/// time (a 144 Hz frame falls by per_tick^(30/144): the same dB per second as before).
pub fn fall_for(per_tick: f32, elapsed_ms: f64) -> f32 {
    (per_tick as f64).powf((elapsed_ms / (1000.0 / 30.0)).clamp(0.0, 30.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_divisor_is_whole_and_even() {
        assert_eq!(even_divisor(144.0, 60.0), 3);
        assert_eq!(even_divisor(144.0, 30.0), 5);
        assert_eq!(even_divisor(120.0, 60.0), 2);
        assert_eq!(even_divisor(144.0, 0.0), 1);
        assert_eq!(even_divisor(144.0, BALANCED_CAP), 2);
        assert_eq!(even_divisor(240.0, BALANCED_CAP), 4);
        assert_eq!(even_divisor(60.0, BALANCED_CAP), 1);
        assert_eq!(even_divisor(0.0, 60.0), 1);
    }

    #[test]
    fn pacer_runs_on_cadence_and_repeats_a_stamp() {
        let mut p = Pacer::new();
        // 72 Hz cap on a 144 Hz display (period 6.94 ms): frames 0, 2, 4...
        assert!(p.runs(0.0, 6.94, 72.0));
        assert!(!p.runs(6.94, 6.94, 72.0));
        assert!(p.runs(13.88, 6.94, 72.0));
        // the same stamp again (another ticker on the same blank) gets the same answer
        assert!(p.runs(13.88, 6.94, 72.0));
        // a cap at the refresh runs every frame
        let mut all = Pacer::new();
        assert!(all.runs(0.0, 6.94, 144.0) && all.runs(6.94, 6.94, 144.0));
    }

    #[test]
    fn divider_runs_every_nth_frame() {
        let mut d = Divider::new();
        assert!(d.runs(0.0, 10.0, 3));
        assert!(!d.runs(10.0, 10.0, 3));
        assert!(!d.runs(20.0, 10.0, 3));
        assert!(d.runs(30.0, 10.0, 3));
        assert!(d.runs(40.0, 10.0, 1)); // n = 1: every frame
        // the same stamp gets the same answer
        let mut again = Divider::new();
        assert!(again.runs(50.0, 10.0, 3));
        assert!(again.runs(50.0, 10.0, 3));
    }

    #[test]
    fn a_ticker_follows_the_user_cap_then_its_own() {
        let mut d = Divider::new();
        let mut p = Pacer::new();
        // 144 Hz display, no user cap, a 72 Hz ticker: every other frame
        assert!(ticker_runs(0.0, 6.94, 72.0, 0, &mut d, &mut p));
        assert!(!ticker_runs(6.94, 6.94, 72.0, 0, &mut d, &mut p));
        assert!(ticker_runs(13.88, 6.94, 72.0, 0, &mut d, &mut p));
        // a 60 Hz user cap: every third frame, on the same frames for every ticker
        let mut d = Divider::new();
        let mut p = Pacer::new();
        assert!(ticker_runs(0.0, 6.94, 170.0, 60, &mut d, &mut p));
        assert!(!ticker_runs(6.94, 6.94, 170.0, 60, &mut d, &mut p));
        assert!(!ticker_runs(13.88, 6.94, 170.0, 60, &mut d, &mut p));
        assert!(ticker_runs(20.82, 6.94, 170.0, 60, &mut d, &mut p));
    }

    #[test]
    fn frame_rate_and_period() {
        assert_eq!(ui_frame_rate(0.0, 0), 0);
        assert_eq!(ui_frame_rate(1000.0 / 144.0, 0), 144);
        assert_eq!(ui_frame_rate(1000.0 / 144.0, 60), 48);
        assert_eq!(ui_frame_rate(1000.0 / 144.0, BALANCED_CAP as i32), 72);
        let (mut period, mut last) = (0.0, 0.0);
        track_frame_period(&mut period, &mut last, 100.0);
        assert_eq!(period, 0.0);
        track_frame_period(&mut period, &mut last, 106.94);
        assert!((period - 6.94).abs() < 1.0e-9);
        track_frame_period(&mut period, &mut last, 113.88);
        assert!(period > 6.9 && period < 7.0);
    }

    #[test]
    fn falloff_is_per_second() {
        assert_eq!(fall_for(0.5, 1000.0 / 30.0), 0.5);
        let at_144 = fall_for(0.5, 1000.0 / 144.0);
        assert!(at_144 > 0.5);
        // a shorter frame falls less, and a value above the floor keeps falling towards it
        let next = fall_for(at_144, 1000.0 / 144.0);
        assert!(next > at_144 && next < 1.0);
        assert_eq!(fall_for(0.5, 0.0), 1.0);
    }
}
