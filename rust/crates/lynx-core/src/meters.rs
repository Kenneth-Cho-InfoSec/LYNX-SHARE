//! Peaks per mixer track, written by the audio thread and read by the UI. Port of
//! `src/core/Meters.h` (`lynx::MeterBank`).
//!
//! Audio accumulates the maximum; the UI reads and resets (`take_peak`), so no peak is lost
//! between two screen frames. Each reader (Mixer, Playlist headers, Session mixer, activity
//! strips, the Simple top bar's Master meter) has its own copy of the peaks since its last read.
//!
//! Boundary: the C++ bank also carries the audio editor's recording tap (`capture`), the audio
//! logger's tap and memory (`logTap`, `rollingLog`), the real-time bounce's tap (`bounceTap`) and
//! the Master loudness readout (`loudness`). Those types have no port in this crate
//! (`AudioCapture` lives in `lynx-engine`; `MasterLoudness` is unported), so they are not carried
//! here — everything the bank itself does with peaks, power sums and correlation sums is ported.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use crate::song::meter::MAX_MIXER_TRACKS;

/// `std::atomic<float>`: the bits in an `AtomicU32` (the same wrapper `lynx-engine` uses).
#[derive(Debug)]
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn load(&self, order: Ordering) -> f32 {
        f32::from_bits(self.0.load(order))
    }
    #[allow(dead_code)]
    fn store(&self, v: f32, order: Ordering) {
        self.0.store(v.to_bits(), order)
    }
    fn swap(&self, v: f32, order: Ordering) -> f32 {
        f32::from_bits(self.0.swap(v.to_bits(), order))
    }
    fn compare_exchange_weak(
        &self,
        current: f32,
        new: f32,
        success: Ordering,
        failure: Ordering,
    ) -> Result<f32, f32> {
        self.0
            .compare_exchange_weak(current.to_bits(), new.to_bits(), success, failure)
            .map(|_| current)
            .map_err(f32::from_bits)
    }
}

fn raise(slot: &AtomicF32, value: f32) {
    let mut current = slot.load(Ordering::Relaxed);
    while value > current {
        match slot.compare_exchange_weak(current, value, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => current = actual,
        }
    }
}

fn add_to(slot: &AtomicF32, value: f32) {
    let mut current = slot.load(Ordering::Relaxed);
    loop {
        match slot.compare_exchange_weak(current, current + value, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => current = actual,
        }
    }
}

struct TrackPeaks {
    peak: [AtomicF32; 2],
    view: [AtomicF32; 2],
    session: [AtomicF32; 2],
    activity: [AtomicF32; 2],
    power: [AtomicF32; 2], // (round 190lr: sums of squares, only while power_wanted)
    power_frames: AtomicI32,
    correlation: [AtomicF32; 3], // (round 190qh: L·R, L², R², only while correlation_wanted)
}

impl TrackPeaks {
    fn new() -> Self {
        Self {
            peak: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            view: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            session: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            activity: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            power: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            power_frames: AtomicI32::new(0),
            correlation: [AtomicF32::new(0.0), AtomicF32::new(0.0), AtomicF32::new(0.0)],
        }
    }
}

pub struct MeterBank {
    tracks: Box<[TrackPeaks]>,
    master_bar: [AtomicF32; 2],
    // Round 190lr (DL-108, Live's mixer "shows both peak and RMS output levels"): the mean square
    // of the samples since the last read, for the Session mixer's RMS bars. The audio thread adds
    // the blocks' sums of squares only while a reader wants them (`power_wanted`, set while Live's
    // look of the Session mixer shows), so nothing is summed otherwise.
    pub power_wanted: AtomicBool,
    // (UI thread) when the reader last took them; the main window's timer clears `power_wanted`
    // a second after the last read, so a hidden Session mixer leaves nothing summed.
    pub power_read_ms: u32,
    // Round 190qh (D2-MX3, a LYNX extra: the Mixer's View › "Correlation bars"): per insert, the
    // sums of L·R, L² and R² since the last read, from the same tap as the peaks. Summed only
    // while the bars show (`correlation_wanted`, cleared a second after the last read like
    // `power_wanted`), so nothing is computed otherwise.
    pub correlation_wanted: AtomicBool,
    pub correlation_read_ms: u32,
}

impl Default for MeterBank {
    fn default() -> Self {
        Self {
            tracks: (0..MAX_MIXER_TRACKS).map(|_| TrackPeaks::new()).collect(),
            master_bar: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            power_wanted: AtomicBool::new(false),
            power_read_ms: 0,
            correlation_wanted: AtomicBool::new(false),
            correlation_read_ms: 0,
        }
    }
}

impl MeterBank {
    fn slot(&self, track: i32) -> Option<&TrackPeaks> {
        if track < 0 || track >= MAX_MIXER_TRACKS {
            return None;
        }
        Some(&self.tracks[track as usize])
    }

    pub fn accumulate(&self, track: i32, left: f32, right: f32) {
        let Some(t) = self.slot(track) else { return };
        raise(&t.peak[0], left);
        raise(&t.peak[1], right);
        raise(&t.view[0], left);
        raise(&t.view[1], right);
        raise(&t.session[0], left);
        raise(&t.session[1], right);
        raise(&t.activity[0], left);
        raise(&t.activity[1], right);
        if track == 0 {
            // (round 190jj: the Simple top bar's master meter reads the Master only)
            raise(&self.master_bar[0], left);
            raise(&self.master_bar[1], right);
        }
    }

    /// UI: peak since the last read. channel 0 = left, 1 = right.
    pub fn take_peak(&self, track: i32, channel: i32) -> f32 {
        match self.slot(track) {
            Some(t) => t.peak[(channel & 1) as usize].swap(0.0, Ordering::Relaxed),
            None => 0.0,
        }
    }

    /// The same peaks for a second reader (round 190w: the Playlist track headers' levels, FL's
    /// "Show levels on audio tracks"), so the Mixer's meters and the headers never take each
    /// other's peaks.
    pub fn take_view_peak(&self, track: i32, channel: i32) -> f32 {
        match self.slot(track) {
            Some(t) => t.view[(channel & 1) as usize].swap(0.0, Ordering::Relaxed),
            None => 0.0,
        }
    }

    /// A third reader (round 190dr: the Session mixer's meters under the clip grid), so it takes
    /// no peaks from the Mixer or the Playlist headers.
    pub fn take_session_peak(&self, track: i32, channel: i32) -> f32 {
        match self.slot(track) {
            Some(t) => t.session[(channel & 1) as usize].swap(0.0, Ordering::Relaxed),
            None => 0.0,
        }
    }

    /// A fourth reader (round 190im: the Playlist's activity strips, FL's lit column beside the
    /// track headers, whose brightness follows the level), so it takes no peaks from the Mixer,
    /// the headers or the Session mixer.
    pub fn take_activity_peak(&self, track: i32, channel: i32) -> f32 {
        match self.slot(track) {
            Some(t) => t.activity[(channel & 1) as usize].swap(0.0, Ordering::Relaxed),
            None => 0.0,
        }
    }

    /// A fifth reader, of the Master only (round 190jj: BandLab's master meter behind the master
    /// volume in the Simple top bar), so it takes no peaks from the Mixer's Master strip.
    pub fn take_master_bar_peak(&self, channel: i32) -> f32 {
        self.master_bar[(channel & 1) as usize].swap(0.0, Ordering::Relaxed)
    }

    pub fn expire_power(&self, now_ms: u32) {
        if self.power_wanted.load(Ordering::Relaxed)
            && now_ms.wrapping_sub(self.power_read_ms) > 1000
        {
            self.power_wanted.store(false, Ordering::Relaxed);
        }
    }

    pub fn accumulate_power(&self, track: i32, sum_left: f32, sum_right: f32, frames: i32) {
        if frames <= 0 {
            return;
        }
        let Some(t) = self.slot(track) else { return };
        add_to(&t.power[0], sum_left);
        add_to(&t.power[1], sum_right);
        t.power_frames.fetch_add(frames, Ordering::Relaxed);
    }

    /// The mean square of each side since the last read (`None`: no samples came) — the C++
    /// `bool takeSessionPower(track, left, right)` with its out-parameters.
    pub fn take_session_power(&self, track: i32) -> Option<(f32, f32)> {
        let t = self.slot(track)?;
        let frames = t.power_frames.swap(0, Ordering::Relaxed);
        let l = t.power[0].swap(0.0, Ordering::Relaxed);
        let r = t.power[1].swap(0.0, Ordering::Relaxed);
        if frames <= 0 {
            return None;
        }
        Some((l.max(0.0) / frames as f32, r.max(0.0) / frames as f32))
    }

    /// The sums themselves, for the render-ahead's replay (it keeps them per block and adds them
    /// back in time) — the C++ `bool takePowerSums(track, left, right, frames)`.
    pub fn take_power_sums(&self, track: i32) -> Option<(f32, f32, i32)> {
        let t = self.slot(track)?;
        let frames = t.power_frames.swap(0, Ordering::Relaxed);
        let left = t.power[0].swap(0.0, Ordering::Relaxed);
        let right = t.power[1].swap(0.0, Ordering::Relaxed);
        if frames > 0 {
            Some((left, right, frames))
        } else {
            None
        }
    }

    pub fn expire_correlation(&self, now_ms: u32) {
        if self.correlation_wanted.load(Ordering::Relaxed)
            && now_ms.wrapping_sub(self.correlation_read_ms) > 1000
        {
            self.correlation_wanted.store(false, Ordering::Relaxed);
        }
    }

    pub fn accumulate_correlation(&self, track: i32, products: f32, squares_left: f32, squares_right: f32) {
        let Some(t) = self.slot(track) else { return };
        add_to(&t.correlation[0], products);
        add_to(&t.correlation[1], squares_left);
        add_to(&t.correlation[2], squares_right);
    }

    /// The sums since the last read (all 0: nothing came, or no such track) — the C++
    /// `takeCorrelationSums(track, products, squaresLeft, squaresRight)`.
    pub fn take_correlation_sums(&self, track: i32) -> (f32, f32, f32) {
        match self.slot(track) {
            Some(t) => (
                t.correlation[0].swap(0.0, Ordering::Relaxed),
                t.correlation[1].swap(0.0, Ordering::Relaxed),
                t.correlation[2].swap(0.0, Ordering::Relaxed),
            ),
            None => (0.0, 0.0, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r190w_meter_bank_view_peaks_do_not_steal_the_mixers (TrackMeters190wTests.inc).
    #[test]
    fn view_peaks_do_not_steal_the_mixers() {
        let bank = MeterBank::default();
        bank.accumulate(3, 0.5, 0.25);
        assert_eq!(bank.take_peak(3, 0), 0.5); // the Mixer reads its peak
        assert_eq!(bank.take_view_peak(3, 0), 0.5); // the Playlist headers still get theirs
        assert_eq!(bank.take_view_peak(3, 1), 0.25);
        assert_eq!(bank.take_view_peak(3, 0), 0.0); // read and reset
        assert_eq!(bank.take_peak(3, 1), 0.25);
        assert_eq!(
            (bank.take_view_peak(-1, 0), bank.take_view_peak(MAX_MIXER_TRACKS, 0)),
            (0.0, 0.0)
        );
        // Channel masking: any odd channel is the right side.
        bank.accumulate(3, 0.75, 0.125);
        assert_eq!(bank.take_peak(3, 3), 0.125);
        assert_eq!(bank.take_peak(3, -2), 0.75);
    }

    // details190im_meter_bank_activity_peaks_are_a_reader_of_their_own (Details190imTests.inc).
    #[test]
    fn activity_peaks_are_a_reader_of_their_own() {
        let bank = MeterBank::default();
        bank.accumulate(5, 0.5, 0.25);
        assert_eq!(bank.take_peak(5, 0), 0.5); // the Mixer takes its peak...
        assert_eq!(bank.take_view_peak(5, 1), 0.25); // ...the headers theirs...
        assert_eq!(bank.take_activity_peak(5, 0), 0.5); // ...and the activity strips still get theirs
        assert_eq!(bank.take_activity_peak(5, 1), 0.25);
        assert_eq!(bank.take_activity_peak(5, 0), 0.0); // read and reset
        assert_eq!(bank.take_session_peak(5, 0), 0.5); // (the Session mixer's untouched)
        assert_eq!(
            (bank.take_activity_peak(-1, 0), bank.take_activity_peak(MAX_MIXER_TRACKS, 0)),
            (0.0, 0.0)
        );
        // A later, smaller block does not lower a peak already accumulated.
        bank.accumulate(5, 0.25, 0.5);
        bank.accumulate(5, 0.125, 0.125);
        assert_eq!((bank.take_peak(5, 0), bank.take_peak(5, 1)), (0.25, 0.5));
    }

    // capfix190jj_master_bar_meter_reads_the_master_only (Capfix190jjTests.inc).
    #[test]
    fn master_bar_meter_reads_the_master_only() {
        let bank = MeterBank::default();
        bank.accumulate(3, 0.9, 0.9); // (an insert: not the Master)
        assert_eq!((bank.take_master_bar_peak(0), bank.take_master_bar_peak(1)), (0.0, 0.0));
        bank.accumulate(0, 0.5, 0.25);
        bank.accumulate(0, 0.4, 0.75);
        assert_eq!(bank.take_master_bar_peak(0), 0.5);
        assert_eq!(bank.take_master_bar_peak(1), 0.75);
        assert_eq!(bank.take_master_bar_peak(0), 0.0); // (taken: the next frame starts again)
        // its own reader: the Mixer's Master strip still gets its peaks
        assert_eq!((bank.take_peak(0, 0), bank.take_peak(0, 1)), (0.5, 0.75));
    }

    // Header-derived edges (no dedicated C++ test): power sums, mean squares, expiry, correlation.
    #[test]
    fn power_sums_and_mean_squares() {
        let mut bank = MeterBank::default();
        assert_eq!(bank.take_session_power(2), None);
        assert_eq!(bank.take_power_sums(2), None);
        bank.accumulate_power(2, 0.0, 0.0, 0); // no frames: ignored
        bank.accumulate_power(2, 1.0, 4.0, -8); // negative frames: ignored
        bank.accumulate_power(-1, 1.0, 1.0, 8); // no such track
        assert_eq!(bank.take_session_power(2), None);

        bank.accumulate_power(2, 0.5, 1.0, 100);
        bank.accumulate_power(2, 0.5, -3.0, 100);
        // Mean squares: (1.0/200, max(0,-2.0)/200) — the sums are taken even when negative.
        assert_eq!(bank.take_session_power(2), Some((0.005, 0.0)));
        assert_eq!(bank.take_session_power(2), None); // taken

        bank.accumulate_power(2, 0.25, 0.75, 50);
        assert_eq!(bank.take_power_sums(2), Some((0.25, 0.75, 50))); // raw sums, for replay
        assert_eq!(bank.take_power_sums(2), None);
        assert_eq!(bank.take_session_power(MAX_MIXER_TRACKS), None);

        // Expiry: only while wanted, and strictly more than a second after the last read.
        assert!(!bank.power_wanted.load(Ordering::Relaxed));
        bank.power_wanted.store(true, Ordering::Relaxed);
        bank.power_read_ms = 10_000;
        bank.expire_power(11_000);
        assert!(bank.power_wanted.load(Ordering::Relaxed)); // exactly 1000: still wanted
        bank.expire_power(11_001);
        assert!(!bank.power_wanted.load(Ordering::Relaxed));
        bank.expire_power(999_999); // not wanted: stays clear
        assert!(!bank.power_wanted.load(Ordering::Relaxed));
    }

    #[test]
    fn correlation_sums() {
        let mut bank = MeterBank::default();
        assert_eq!(bank.take_correlation_sums(4), (0.0, 0.0, 0.0));
        assert_eq!(bank.take_correlation_sums(-1), (0.0, 0.0, 0.0));
        assert_eq!(bank.take_correlation_sums(MAX_MIXER_TRACKS), (0.0, 0.0, 0.0));
        bank.accumulate_correlation(4, 0.5, 0.25, 0.75);
        bank.accumulate_correlation(4, 0.25, 0.25, -0.25);
        bank.accumulate_correlation(MAX_MIXER_TRACKS, 9.0, 9.0, 9.0); // ignored
        assert_eq!(bank.take_correlation_sums(4), (0.75, 0.5, 0.5));
        assert_eq!(bank.take_correlation_sums(4), (0.0, 0.0, 0.0)); // taken

        bank.correlation_wanted.store(true, Ordering::Relaxed);
        bank.correlation_read_ms = 500;
        bank.expire_correlation(1500);
        assert!(bank.correlation_wanted.load(Ordering::Relaxed));
        bank.expire_correlation(1501);
        assert!(!bank.correlation_wanted.load(Ordering::Relaxed));
    }
}
