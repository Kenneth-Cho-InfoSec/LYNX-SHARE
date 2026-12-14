//! Port of `src/core/OverloadGuard.h` / `OverloadGuard.cpp`.
//!
//! FL's Options > Audio > "Safe overloads": when the audio callbacks miss their deadline in most of the last
//! 100 ms AND the message thread's 30 Hz pulse is late, the device callback gives up a slice of the CPU after each
//! block. See the C++ header for the full rationale.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

/// One atomic double (std has no `AtomicF64`).
#[derive(Default)]
pub struct AtomicDouble(AtomicU64);

impl AtomicDouble {
    pub const fn new(v: f64) -> Self {
        Self(AtomicU64::new(v.to_bits()))
    }
    pub fn load(&self, order: Ordering) -> f64 {
        f64::from_bits(self.0.load(order))
    }
    pub fn store(&self, v: f64, order: Ordering) {
        self.0.store(v.to_bits(), order)
    }
    pub fn swap(&self, v: f64, order: Ordering) -> f64 {
        f64::from_bits(self.0.swap(v.to_bits(), order))
    }
}

/// The decision's numbers (the tests use them; `LYNX_SAFE_OVERLOADS="share=1,..."` sets them for an A/B).
#[derive(Clone, Copy)]
pub struct Params {
    pub window_ms: f64,
    pub ui_late_ms: f64,
    pub release_ms: f64,
    pub stop_grace_ms: f64,
    pub yield_share: f64,
    pub min_yield_ms: f64,
    pub max_yield_ms: f64,
    pub need_ui_late: bool,
    pub probe_every_ms: f64,
    pub probe_ms: f64,
    pub ahead_late_ms: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            window_ms: 100.0,
            ui_late_ms: 50.0,
            release_ms: 500.0,
            stop_grace_ms: 3000.0,
            yield_share: 1.5,
            min_yield_ms: 0.5,
            max_yield_ms: 10.0,
            need_ui_late: true,
            probe_every_ms: 0.0,
            probe_ms: 250.0,
            ahead_late_ms: 50.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    NotReleased = 0,
    ReleasedOnStop = 1,
    ReleasedOnLoad = 2,
    ReleasedOnProbe = 3,
}

pub struct OverloadGuard {
    p: Params,
    enabled: AtomicBool,
    engaged_flag: AtomicBool,
    recording_audio: AtomicBool,
    state: AtomicI32,
    release_reason: AtomicI32,
    release_at: AtomicDouble,
    release_lag: AtomicDouble,
    last_ui_ms: AtomicDouble,
    engagements: AtomicU64,
    yielded_us: AtomicU64,
    paced_us: AtomicU64,
    paced_count: AtomicU64,
    // audio thread only
    window_start_ms: f64,
    last_overload_ms: f64,
    window_calls: i32,
    window_over: i32,
    last_window_overloaded: bool,
    probing: bool,
    probe_at_ms: f64,
    probe_start_ms: f64,
    probe_calls: i32,
    probe_over: i32,
    clear_since_ms: f64,
    was_playing: bool,
    stopped_at_ms: f64,
}

impl Default for OverloadGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl OverloadGuard {
    pub fn new() -> Self {
        Self {
            p: Params::default(),
            enabled: AtomicBool::new(true),
            engaged_flag: AtomicBool::new(false),
            recording_audio: AtomicBool::new(false),
            state: AtomicI32::new(0),
            release_reason: AtomicI32::new(Reason::NotReleased as i32),
            release_at: AtomicDouble::new(0.0),
            release_lag: AtomicDouble::new(0.0),
            last_ui_ms: AtomicDouble::new(0.0),
            engagements: AtomicU64::new(0),
            yielded_us: AtomicU64::new(0),
            paced_us: AtomicU64::new(0),
            paced_count: AtomicU64::new(0),
            window_start_ms: 0.0,
            last_overload_ms: -1.0e12,
            window_calls: 0,
            window_over: 0,
            last_window_overloaded: false,
            probing: false,
            probe_at_ms: 0.0,
            probe_start_ms: 0.0,
            probe_calls: 0,
            probe_over: 0,
            clear_since_ms: -1.0,
            was_playing: false,
            stopped_at_ms: -1.0e12,
        }
    }

    pub fn params(&self) -> &Params {
        &self.p
    }

    /// "key=value,..." (missing keys keep their value; any thread before the device starts).
    pub fn configure(&mut self, spec: Option<&str>) {
        let Some(spec) = spec else { return };
        let mut rest = spec;
        loop {
            // find key up to '=' or ','
            let eq = rest.find(|c| c == '=' || c == ',').unwrap_or(rest.len());
            if eq >= rest.len() || rest.as_bytes()[eq] != b'=' {
                // skip this token
                if eq >= rest.len() {
                    break;
                }
                rest = &rest[eq + 1..];
                if rest.is_empty() {
                    break;
                }
                continue;
            }
            let key = &rest[..eq];
            let after = &rest[eq + 1..];
            // strtod: parse a leading number
            let (v, consumed) = parse_f64_prefix(after);
            match key {
                "share" => self.p.yield_share = v,
                "min" => self.p.min_yield_ms = v,
                "max" => self.p.max_yield_ms = v,
                "window" => self.p.window_ms = v,
                "late" => self.p.ui_late_ms = v,
                "release" => self.p.release_ms = v,
                "ui" => self.p.need_ui_late = v != 0.0,
                "probe" => self.p.probe_ms = v,
                "probeevery" => self.p.probe_every_ms = v,
                "stopgrace" => self.p.stop_grace_ms = v,
                "ralate" => self.p.ahead_late_ms = v,
                _ => {}
            }
            let mut tail = &after[consumed..];
            if let Some(comma) = tail.find(',') {
                tail = &tail[comma + 1..];
            } else {
                tail = "";
            }
            rest = tail;
            if rest.is_empty() {
                break;
            }
        }
    }

    /// Settings > Audio > "Safe overloads" (FL's default: on). Any thread.
    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Audio takes are being recorded: the guard never yields then.
    pub fn set_recording_audio(&self, on: bool) {
        self.recording_audio.store(on, Ordering::Relaxed);
    }
    pub fn is_recording_audio(&self) -> bool {
        self.recording_audio.load(Ordering::Relaxed)
    }

    /// Message thread: its 30 Hz pulse, `now_ms` on the callbacks' clock.
    pub fn ui_pulse(&self, now_ms: f64) {
        self.last_ui_ms.store(now_ms, Ordering::Relaxed);
    }

    /// The UI starves right now: "Safe overloads" on and the 30 Hz pulse late by `ahead_late_ms`.
    pub fn ui_starving(&self, now_ms: f64) -> bool {
        let ui = self.last_ui_ms.load(Ordering::Relaxed);
        self.enabled.load(Ordering::Relaxed) && ui > 0.0 && now_ms - ui > self.p.ahead_late_ms
    }

    /// What the render-ahead thread gave up that way.
    pub fn note_paced(&self, ms: f64) {
        self.paced_us.fetch_add((ms * 1000.0) as u64, Ordering::Relaxed);
        self.paced_count.fetch_add(1, Ordering::Relaxed);
    }
    pub fn paced_ms(&self) -> f64 {
        self.paced_us.load(Ordering::Relaxed) as f64 / 1000.0
    }
    pub fn times_paced(&self) -> u64 {
        self.paced_count.load(Ordering::Relaxed)
    }

    /// Audio thread, after every device callback (its output written). Returns how long to yield now (ms).
    pub fn after_callback(&mut self, now_ms: f64, used_ms: f64, budget_ms: f64, playing: bool) -> f64 {
        if self.window_start_ms <= 0.0 || now_ms < self.window_start_ms {
            self.window_start_ms = now_ms;
        }
        self.window_calls += 1;
        let over = budget_ms > 0.0 && used_ms >= budget_ms;
        if over {
            self.window_over += 1;
            self.clear_since_ms = -1.0;
        } else if self.clear_since_ms < 0.0 {
            self.clear_since_ms = now_ms;
        }
        if now_ms - self.window_start_ms >= self.p.window_ms {
            self.last_window_overloaded =
                self.window_over * 2 > self.window_calls && (self.window_calls >= 4 || self.window_over >= 2);
            if self.last_window_overloaded {
                self.last_overload_ms = now_ms;
            }
            self.window_start_ms = now_ms;
            self.window_calls = 0;
            self.window_over = 0;
        }
        // the transport's stop (seen here, on the audio thread)
        if playing {
            self.stopped_at_ms = -1.0e12;
        } else if self.was_playing {
            self.stopped_at_ms = now_ms;
        }
        let just_stopped = self.was_playing && !playing;
        self.was_playing = playing;

        let mut on = self.engaged_flag.load(Ordering::Relaxed);
        if !self.enabled.load(Ordering::Relaxed) || self.recording_audio.load(Ordering::Relaxed) {
            on = false;
        } else if !on {
            let ui = self.last_ui_ms.load(Ordering::Relaxed);
            if self.last_window_overloaded
                && (!self.p.need_ui_late || (ui > 0.0 && now_ms - ui > self.p.ui_late_ms))
                && now_ms - self.stopped_at_ms > self.p.stop_grace_ms
            {
                on = true;
                self.probe_at_ms = now_ms + self.p.probe_every_ms;
                self.probing = false;
                self.engagements.fetch_add(1, Ordering::Relaxed);
            }
        } else if just_stopped {
            on = false;
            self.note_release(now_ms, Reason::ReleasedOnStop, 0.0);
        } else if now_ms - self.last_overload_ms > self.p.release_ms {
            on = false;
            let lag = if self.clear_since_ms >= 0.0 {
                now_ms - self.clear_since_ms
            } else {
                0.0
            };
            self.note_release(now_ms, Reason::ReleasedOnLoad, lag);
        } else if self.probing {
            // the probe: no yield; its callbacks decide
            self.probe_calls += 1;
            if budget_ms > 0.0 && used_ms >= budget_ms {
                self.probe_over += 1;
            }
            if now_ms - self.probe_start_ms >= self.p.probe_ms {
                self.probing = false;
                self.probe_at_ms = now_ms + self.p.probe_every_ms;
                if !(self.probe_calls >= 4 && self.probe_over * 2 > self.probe_calls) {
                    on = false; // the audio keeps up without yielding: recovered
                    let lag = if self.clear_since_ms >= 0.0 {
                        now_ms - self.clear_since_ms
                    } else {
                        0.0
                    };
                    self.note_release(now_ms, Reason::ReleasedOnProbe, lag);
                }
            }
            if on {
                self.set_state(on, 2);
                return 0.0;
            }
        } else if self.p.probe_every_ms > 0.0 && now_ms >= self.probe_at_ms {
            self.probing = true;
            self.probe_start_ms = now_ms;
            self.probe_calls = 0;
            self.probe_over = 0;
            self.set_state(on, 2);
            return 0.0;
        }
        self.set_state(on, if on { 1 } else { 0 });
        if !on {
            return 0.0;
        }
        let y = (used_ms * self.p.yield_share).clamp(self.p.min_yield_ms, self.p.max_yield_ms);
        self.yielded_us.fetch_add((y * 1000.0) as u64, Ordering::Relaxed);
        y
    }

    /// A pause in the callbacks (device restarted / stopped): the window starts again.
    pub fn restart(&mut self) {
        self.window_start_ms = 0.0;
        self.window_calls = 0;
        self.window_over = 0;
        self.last_window_overloaded = false;
        self.probing = false;
        self.clear_since_ms = -1.0;
        self.set_state(false, 0);
    }

    pub fn engaged(&self) -> bool {
        self.engaged_flag.load(Ordering::Relaxed)
    }
    pub fn times_engaged(&self) -> u64 {
        self.engagements.load(Ordering::Relaxed)
    }
    pub fn yielded_ms(&self) -> f64 {
        self.yielded_us.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn last_release_at_ms(&self) -> f64 {
        self.release_at.load(Ordering::Relaxed)
    }
    pub fn last_release_reason(&self) -> Reason {
        match self.release_reason.load(Ordering::Relaxed) {
            1 => Reason::ReleasedOnStop,
            2 => Reason::ReleasedOnLoad,
            3 => Reason::ReleasedOnProbe,
            _ => Reason::NotReleased,
        }
    }
    pub fn last_release_lag_ms(&self) -> f64 {
        self.release_lag.load(Ordering::Relaxed)
    }
    /// 0 off, 1 yielding, 2 engaged in a probe (no yield).
    pub fn state_tag(&self) -> i32 {
        self.state.load(Ordering::Relaxed)
    }

    /// Sleeps the calling thread for `ms`.
    pub fn sleep_for(ms: f64) {
        if ms > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(ms / 1000.0));
        }
    }

    fn set_state(&self, on: bool, tag: i32) {
        self.engaged_flag.store(on, Ordering::Relaxed);
        self.state.store(tag, Ordering::Relaxed);
    }

    fn note_release(&mut self, now_ms: f64, why: Reason, lag_ms: f64) {
        self.probing = false;
        self.release_at.store(now_ms, Ordering::Relaxed);
        self.release_reason.store(why as i32, Ordering::Relaxed);
        self.release_lag.store(lag_ms, Ordering::Relaxed);
    }
}

/// `strtod`-like prefix parse: returns the value and how many bytes were consumed.
fn parse_f64_prefix(s: &str) -> (f64, usize) {
    let bytes = s.as_bytes();
    let mut end = 0;
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_exp = false;
    while end < bytes.len() {
        let c = bytes[end];
        match c {
            b'0'..=b'9' => seen_digit = true,
            b'+' | b'-' if end == 0 || (seen_exp && matches!(bytes[end - 1], b'e' | b'E')) => {}
            b'.' if !seen_dot && !seen_exp => seen_dot = true,
            b'e' | b'E' if seen_digit && !seen_exp => seen_exp = true,
            _ => break,
        }
        end += 1;
    }
    let text = &s[..end];
    (text.parse::<f64>().unwrap_or(0.0), end)
}
