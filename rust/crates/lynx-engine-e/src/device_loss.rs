//! Port of `src/core/DeviceLoss.h`: the bookkeeping for the audio device in use going away and coming back.
//!
//! The device in use was unplugged, or its driver or PipeWire node was removed. JUCE closes it and opens what is
//! left (the system default), or nothing; LYNX kept "recording" into a take that no longer grew, said nothing, and
//! stayed on the other device when the first came back. [`Watch`] is fed the device open now and whether each
//! device is still listed; it says what happened and the engine stops a recording (the take is kept), posts the
//! notice and reopens the device.

/// A device as the engine sees it: the device type's name and the device's name ("" = none open).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub kind: String,
    pub name: String,
}

impl Device {
    pub fn new(kind: impl Into<String>, name: impl Into<String>) -> Self {
        Self { kind: kind.into(), name: name.into() }
    }
    pub fn empty(&self) -> bool {
        self.name.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    Lost,   // `lost()` went away; `fallback()` (maybe none) was opened in its place
    Reopen, // `lost()` is listed again and nothing else was chosen meanwhile: open it again
}

/// The C++ `Watch`: `update` takes the device open now and a predicate "is this device listed now?".
#[derive(Default)]
pub struct Watch {
    running: Device,
    gone: Device,
    fallback: Device,
}

impl Watch {
    pub fn update(&mut self, now: &Device, listed: impl Fn(&Device) -> bool) -> Event {
        if !self.gone.empty() {
            if !now.empty() && now != &self.fallback && now != &self.gone {
                self.gone = Device::default(); // the user chose another device meanwhile: that choice stays
                self.running = now.clone();
                return Event::None;
            }
            if now == &self.gone {
                self.gone = Device::default(); // (it came back by itself: JUCE or the driver reopened it)
                self.running = now.clone();
                return Event::None;
            }
            return if listed(&self.gone) { Event::Reopen } else { Event::None };
        }
        if self.running.empty() || now == &self.running {
            if !now.empty() {
                self.running = now.clone();
            }
            return Event::None;
        }
        if listed(&self.running) {
            self.running = now.clone(); // another device was chosen while this one is still there: a switch, not a loss
            return Event::None;
        }
        self.gone = self.running.clone();
        self.fallback = now.clone();
        self.running = now.clone();
        Event::Lost
    }

    /// The reopen worked (`now` is the device again) or was given up.
    pub fn reopened(&mut self, now: &Device) {
        self.gone = Device::default();
        self.running = now.clone();
    }

    pub fn lost(&self) -> &Device {
        &self.gone
    }
    pub fn fallback(&self) -> &Device {
        &self.fallback
    }
    pub fn current(&self) -> &Device {
        &self.running
    }
}

/// The reopen tries after a lost device (`watchAudioDevice`: one every 2 s, given up after 10 = 20 s).
#[derive(Default)]
pub struct ReopenRetry {
    tries: i32,
    last_ms: f64,
}

impl ReopenRetry {
    /// The device went away: start counting.
    pub fn lost(&mut self, now_ms: f64) {
        self.tries = 0;
        self.last_ms = now_ms;
    }

    /// Whether to try now (the driver gets a moment after the device is listed again).
    pub fn should_try(&mut self, now_ms: f64) -> bool {
        if now_ms - self.last_ms < 2000.0 {
            return false;
        }
        self.last_ms = now_ms;
        true
    }

    /// The try failed: true when it was the last one (given up).
    pub fn failed(&mut self) -> bool {
        self.tries += 1;
        self.tries >= 10
    }

    pub fn succeeded(&mut self) {
        self.tries = 0;
    }

    pub fn tries(&self) -> i32 {
        self.tries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(kind: &str, name: &str) -> Device {
        Device::new(kind, name)
    }

    #[test]
    fn device_loss_reports_lost_and_reopen() {
        let mut w = Watch::default();
        let speakers = d("WASAPI", "Speakers");
        assert_eq!(w.update(&speakers, |_| true), Event::None);
        assert_eq!(w.current(), &speakers);

        // the device is gone; the fallback opened in its place
        let fallback = d("WASAPI", "Laptop speakers");
        let listed = |x: &Device| x == &fallback; // the old one is no longer listed
        assert_eq!(w.update(&fallback, listed), Event::Lost);
        assert_eq!(w.lost(), &speakers);
        assert_eq!(w.fallback(), &fallback);

        // still gone: nothing to do
        assert_eq!(w.update(&fallback, listed), Event::None);

        // it is listed again: reopen
        let listed_again = |_: &Device| true;
        assert_eq!(w.update(&fallback, listed_again), Event::Reopen);

        // the reopen worked
        w.reopened(&speakers);
        assert!(w.lost().empty());
        assert_eq!(w.current(), &speakers);
    }

    #[test]
    fn device_loss_keeps_a_user_choice_and_ignores_switches() {
        let mut w = Watch::default();
        let a = d("ASIO", "A");
        let b = d("ASIO", "B");
        w.update(&a, |_| true);
        // the user switched to B while A is still listed: a switch, not a loss
        assert_eq!(w.update(&b, |x| x == &a || x == &b), Event::None);
        assert_eq!(w.current(), &b);

        // A goes away, B is the fallback
        let c = d("ASIO", "C");
        assert_eq!(w.update(&c, |x| x == &c), Event::Lost);
        // the user chose D meanwhile: the choice stays, no reopen of A
        let dd = d("ASIO", "D");
        assert_eq!(w.update(&dd, |_| true), Event::None);
        assert!(w.lost().empty());

        // a device coming back by itself is not reported
        let mut w2 = Watch::default();
        w2.update(&a, |_| true);
        w2.update(&b, |_| false);
        assert_eq!(w2.update(&a, |_| true), Event::None);
        assert!(w2.lost().empty());
    }

    #[test]
    fn device_reopen_tries_every_two_seconds_and_gives_up_after_twenty() {
        let mut r = ReopenRetry::default();
        r.lost(1000.0);
        assert!(!r.should_try(1500.0)); // the driver gets a moment
        assert!(r.should_try(3000.0));
        for i in 0..9 {
            assert!(!r.failed(), "try {i}");
        }
        assert!(r.failed()); // the 10th: given up after 20 s
        r.succeeded();
        assert_eq!(r.tries(), 0);
    }
}
