//! The output monitor's meter state machine. Port of the non-drawing part of `OutputMonitor` in
//! `src/ui/Toolbar.cpp`: the scope's silence floor, fast-attack / smooth-fall peaks with a one-second hold
//! and a two-second clip light, the per-side bars, the silence that stops the repaints, and the long view's
//! column scroll. The FFT, the overlay and every `juce::Graphics` call are host glue.

use lynx_platform::frame_ticker::fall_for;

/// Under this level the scope draws the flat line, not the noise floor.
pub const SCOPE_VISIBLE: f32 = 1.0e-4;

/// A scope frame's peak, with NaN / infinity zeroed and a near-silent frame flattened to zero.
pub fn steady_scope(samples: &mut [f32], side: &mut [f32]) -> f32 {
    let mut now = 0.0f32;
    for s in samples.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
        }
        now = now.max(s.abs());
    }
    for s in side.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
        }
    }
    if now <= SCOPE_VISIBLE {
        samples.fill(0.0);
        side.fill(0.0);
    }
    now
}

/// What a frame did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Nothing moves any more: the display stops repainting.
    Idle,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameResult {
    pub frame: Frame,
    /// Columns the long view scrolled this frame.
    pub scrolled: usize,
    /// The picture has settled (the fast display, not the long view).
    pub settled: bool,
}

/// The meter's kept state.
#[derive(Clone, Debug)]
pub struct OutputMeter {
    pub peak: f32,
    pub held: f32,
    pub hold_ms: f64,
    pub clip_ms: f64,
    pub side_peak: [f32; 2],
    pub side_held: [f32; 2],
    pub side_hold_ms: [f64; 2],
    pub side_clip_ms: [f64; 2],
    pub side_max: [f32; 2],
    pub silent_ms: f64,
    pub column: f32,
    pub column_ms: f64,
    pub last_ms: f64,
}

impl Default for OutputMeter {
    fn default() -> Self {
        Self {
            peak: 0.0,
            held: 0.0,
            hold_ms: 0.0,
            clip_ms: 0.0,
            side_peak: [0.0; 2],
            side_held: [0.0; 2],
            side_hold_ms: [0.0; 2],
            side_clip_ms: [0.0; 2],
            side_max: [0.0; 2],
            silent_ms: 0.0,
            column: 0.0,
            column_ms: 0.0,
            last_ms: 0.0,
        }
    }
}

impl OutputMeter {
    /// One display frame. `now` / `side_now` are the frame's peaks, `mode_long_view` the display's mode,
    /// `bands_settled` the spectrum bands' state, `history_size` the long view's columns.
    pub fn update(
        &mut self,
        now_ms: f64,
        now: f32,
        side_now: [f32; 2],
        mode_long_view: bool,
        meter_values: bool,
        bands_settled: bool,
        history_size: usize,
    ) -> FrameResult {
        const COLUMN_PERIOD: f64 = 1000.0 / 30.0;
        let elapsed = if self.last_ms > 0.0 { (now_ms - self.last_ms).clamp(0.0, 250.0) } else { 1000.0 / 30.0 };
        self.last_ms = now_ms;

        let mut now = now;
        self.peak = now.max(self.peak * fall_for(0.82, elapsed));

        self.hold_ms -= elapsed;
        if now >= self.held || self.hold_ms <= 0.0 {
            self.held = now;
            self.hold_ms = 1000.0;
        }

        if now >= 0.999 {
            self.clip_ms = 2000.0;
        } else {
            self.clip_ms = (self.clip_ms - elapsed).max(0.0);
        }

        for ch in 0..2 {
            let v = side_now[ch];
            self.side_peak[ch] = v.max(self.side_peak[ch] * fall_for(0.82, elapsed));
            self.side_hold_ms[ch] -= elapsed;
            if v >= self.side_held[ch] || self.side_hold_ms[ch] <= 0.0 {
                self.side_held[ch] = v;
                self.side_hold_ms[ch] = 1000.0;
            }
            if v >= 0.999 {
                self.side_clip_ms[ch] = 2000.0;
            } else {
                self.side_clip_ms[ch] = (self.side_clip_ms[ch] - elapsed).max(0.0);
            }
            if meter_values {
                self.side_max[ch] = self.side_max[ch].max(v);
            }
        }
        now = now.max(side_now[0]).max(side_now[1]);

        self.silent_ms = if now > SCOPE_VISIBLE { 0.0 } else { (self.silent_ms + elapsed).min(1.0e9) };
        if self.silent_ms > (history_size as f64 + 90.0) * COLUMN_PERIOD {
            self.peak = 0.0;
            self.held = 0.0;
            self.side_peak = [0.0; 2];
            self.side_held = [0.0; 2];
            self.column = 0.0;
            self.column_ms = 0.0;
            return FrameResult { frame: Frame::Idle, scrolled: 0, settled: true };
        }

        let settled = !mode_long_view
            && self.silent_ms > 0.0
            && self.clip_ms <= 0.0
            && self.side_clip_ms[0] <= 0.0
            && self.side_clip_ms[1] <= 0.0
            && self.side_held[0] == 0.0
            && self.side_held[1] == 0.0
            && self.side_peak[0] < 1.0e-3
            && self.side_peak[1] < 1.0e-3
            && bands_settled;
        if settled {
            self.peak = 0.0;
            self.held = 0.0;
            self.side_peak = [0.0; 2];
        }

        // long view: the level scrolls from right to left, one column per 1/30 s (the loudest frame of it)
        self.column = self.column.max(now);
        self.column_ms += elapsed;
        let mut scrolled = 0;
        if self.column_ms >= COLUMN_PERIOD {
            scrolled = history_size.min((self.column_ms / COLUMN_PERIOD) as usize);
            self.column_ms -= scrolled as f64 * COLUMN_PERIOD;
            self.column = 0.0;
        }
        if settled {
            return FrameResult { frame: Frame::Idle, scrolled, settled };
        }
        FrameResult { frame: Frame::Running, scrolled, settled }
    }
}

/// Whether the GPU overlay is wanted (`LYNX_SCOPE_OVERLAY=0` turns it off; the host decides the platform).
pub fn overlay_wanted(env_value: Option<&str>) -> bool {
    env_value != Some("0")
}

/// The overlay is only worth it on Windows; elsewhere a whole picture is sent per frame anyway.
pub fn overlay_wanted_for(windows: bool, env_value: Option<&str>) -> bool {
    windows && overlay_wanted(env_value)
}

/// The overlay's bookkeeping: a key per displayed picture, the frames it showed and whether it is up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverlayState {
    pub key: u64,
    pub frames: u64,
    pub showing: bool,
}

impl OverlayState {
    /// A new picture: its key (the host passes it with the frame).
    pub fn show(&mut self) -> u64 {
        self.key += 1;
        self.showing = true;
        self.key
    }
    /// The overlay showed a frame.
    pub fn frame(&mut self) {
        self.frames += 1;
    }
    pub fn hide(&mut self) {
        self.showing = false;
    }
}

/// What `OutputMonitor::frameChanged` / `stopOverlay` must do. Pure decision; the host does the
/// overlay call and repaint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayFramePlan {
    pub state: OverlayState,
    pub repaint: bool,
    pub hide: bool,
}

/// `OutputMonitor::frameChanged`: when the overlay is wanted, try to show the next key; on success
/// count the frame and repaint only on the first show. When not wanted, just repaint.
pub fn frame_changed(mut state: OverlayState, wanted: bool, show_succeeded: bool) -> OverlayFramePlan {
    if wanted {
        let was = state.showing;
        state.key += 1; // ++overlayKey is passed to show()
        if show_succeeded {
            state.frames += 1;
            state.showing = true;
            return OverlayFramePlan { state, repaint: !was, hide: false };
        }
        let hide = was;
        state.showing = false;
        return OverlayFramePlan { state, repaint: true, hide };
    }
    OverlayFramePlan { state, repaint: true, hide: false }
}

/// `OutputMonitor::stopOverlay`: hide the overlay and repaint once if it was showing.
pub fn stop_overlay(mut state: OverlayState) -> OverlayFramePlan {
    if state.showing {
        state.showing = false;
        return OverlayFramePlan { state, repaint: true, hide: true };
    }
    OverlayFramePlan { state, repaint: false, hide: false }
}

/// A Hann window of `size` points (0 at both ends, 1 in the middle).
pub fn hann_window(size: usize) -> Vec<f32> {
    if size <= 1 {
        return vec![1.0; size];
    }
    (0..size)
        .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (size - 1) as f64).cos()) as f32)
        .collect()
}

/// An in-place radix-2 FFT (`re` / `im` the same power-of-two length).
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n, "the FFT needs a power-of-two length");
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let (wlen_re, wlen_im) = (angle.cos(), angle.sin());
        let mut i = 0;
        while i < n {
            let (mut wr, mut wi) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (u_re, u_im) = (re[i + k], im[i + k]);
                let (v_re0, v_im0) = (re[i + k + len / 2], im[i + k + len / 2]);
                let v_re = v_re0 * wr - v_im0 * wi;
                let v_im = v_re0 * wi + v_im0 * wr;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + len / 2] = u_re - v_re;
                im[i + k + len / 2] = u_im - v_im;
                let next_re = wr * wlen_re - wi * wlen_im;
                wi = wr * wlen_im + wi * wlen_re;
                wr = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// The magnitudes of a windowed frame's first `size / 2` bins (the real FFT of `size` samples, zero padded).
pub fn magnitude_spectrum(samples: &[f32], size: usize) -> Vec<f32> {
    if size < 2 || !size.is_power_of_two() {
        return Vec::new();
    }
    let window = hann_window(size);
    let mut re = vec![0.0f64; size];
    let mut im = vec![0.0f64; size];
    for i in 0..size {
        re[i] = samples.get(i).copied().unwrap_or(0.0) as f64 * window[i] as f64;
    }
    fft(&mut re, &mut im);
    (0..size / 2).map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt() as f32).collect()
}

/// The frequency edges of band `b` of `count` on the 20 Hz … 20 kHz log axis.
pub fn band_edges(b: usize, count: usize) -> (f64, f64) {
    let span = count.max(1) as f64;
    (20.0 * 1000.0f64.powf(b as f64 / span), 20.0 * 1000.0f64.powf((b + 1) as f64 / span))
}

/// One spectrum frame: window, FFT, magnitudes, then the log bands with their ballistics.
pub fn spectrum_frame(samples: &[f32], rate: f64, bands: &mut [f32], elapsed_ms: f64) {
    let magnitudes = magnitude_spectrum(samples, 1024);
    spectrum_bands(&magnitudes, rate, bands, elapsed_ms);
}

/// Fold FFT magnitudes into log-spaced bands (20 Hz … 20 kHz), fast up and smoothly falling.
/// `magnitudes` holds the 512 real bins of a 1024-point FFT; `rate` the sample rate.
pub fn spectrum_bands(magnitudes: &[f32], rate: f64, bands: &mut [f32], elapsed_ms: f64) {
    if magnitudes.len() < 512 || bands.is_empty() {
        return;
    }
    let rate = rate.max(8000.0);
    let fall = fall_for(0.85, elapsed_ms);
    let n = bands.len();
    for (b, band) in bands.iter_mut().enumerate() {
        let (f0, f1) = band_edges(b, n);
        let mut i0 = (f0 / rate * 1024.0) as i32;
        let mut i1 = ((f1 / rate * 1024.0) as i32).max(i0 + 1);
        i0 = i0.clamp(1, 511);
        i1 = i1.clamp(i0 + 1, 512);
        let mut m = 0.0f32;
        for i in i0..i1 {
            m = m.max(magnitudes[i as usize]);
        }
        let db = if m > 0.0 { (20.0 * (m / 256.0).log10()).max(-72.0) } else { -72.0 };
        let level = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
        *band = level.max(*band * fall);
    }
}

/// A float rectangle (the C++ uses `juce::Rectangle<float>` for the display's layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn centre_y(&self) -> f32 {
        self.y + self.h / 2.0
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    pub fn with_height(mut self, h: f32) -> Self {
        self.h = h;
        self
    }

    /// `withTrimmedTop`: moves the top edge down.
    pub fn with_trimmed_top(mut self, amount: f32) -> Self {
        self.y += amount;
        self.h = (self.h - amount).max(0.0);
        self
    }

    /// Keeps the centre, sets the size.
    pub fn with_size_keeping_centre(mut self, w: f32, h: f32) -> Self {
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        self.w = w;
        self.h = h;
        self.x = cx - w / 2.0;
        self.y = cy - h / 2.0;
        self
    }

    pub fn expanded(&self, dx: f32, dy: f32) -> Self {
        Self { x: self.x - dx, y: self.y - dy, w: self.w + dx * 2.0, h: self.h + dy * 2.0 }
    }

    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
}

/// The stereo peak bars beside the scope: the right 40 % of the panel, 24…90 px wide, at most 21 px high,
/// centred on the panel's height.
pub fn bars_area(width: i32, height: i32) -> FRect {
    let area = FRect::new(3.0, 4.0, (width - 6) as f32, (height - 8) as f32);
    let w = (area.w * 0.4).round().clamp(24.0, 90.0);
    let h = area.h.min(21.0);
    FRect::new(area.right() - w, area.y, w, area.h).with_size_keeping_centre(w, h)
}

/// The peak-value texts left of the bars (26 px), when the LYNX extra is on and the panel is at least 70 px wide.
pub fn values_area(meter_values: bool, width: i32, bars: FRect) -> Option<FRect> {
    if !meter_values || width < 70 {
        return None;
    }
    Some(FRect::new(bars.x - 28.0, bars.y, 26.0, bars.h))
}

/// One side's bar: the two halves of the bars box with a 1 px gap.
pub fn bar_area(bars: FRect, side: usize) -> FRect {
    let each = ((bars.h - 1.0) / 2.0).floor();
    if side == 0 {
        bars.with_height(each)
    } else {
        bars.with_trimmed_top(bars.h - each)
    }
}

/// The meter's dB at a position across the bars (the scale is linear in dB, -60…0).
pub fn level_at(x01: f32) -> f32 {
    -60.0 + 60.0 * x01.clamp(0.0, 1.0)
}

/// A gain in dB (JUCE's `Decibels::gainToDecibels`).
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1.0e-30).log10()
}

/// A dB value as a gain (JUCE's `Decibels::decibelsToGain`).
pub fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

impl OutputMeter {
    /// The snapshot's side state (`setSidesForShot`): the held marks sit 12 % above the peaks.
    pub fn set_sides_for_shot(&mut self, left: f32, right: f32, clip_left: bool, clip_right: bool) {
        self.side_peak = [left, right];
        self.side_held = [(left * 1.12).min(1.0), (right * 1.12).min(1.0)];
        self.side_clip_ms = [if clip_left { 2000.0 } else { 0.0 }, if clip_right { 2000.0 } else { 0.0 }];
        self.side_max =
            [if clip_left { 1.0 } else { (left * 1.12).min(1.0) }, if clip_right { 1.0 } else { (right * 1.12).min(1.0) }];
    }
}

/// A snapshot scope's mid and side samples (`setScopeSidesForShot`): a 6-cycle sine pair with a phase each.
pub fn scope_sides_for_shot(left_phase: f32, right_phase: f32, size: usize) -> (Vec<f32>, Vec<f32>) {
    let mut mid = Vec::with_capacity(size);
    let mut side = Vec::with_capacity(size);
    for i in 0..size {
        let t = i as f32 / size as f32 * std::f32::consts::TAU * 6.0;
        let l = 0.45 * (t + left_phase).sin();
        let r = 0.3 * (1.5 * t + right_phase).sin();
        mid.push(0.5 * (l + r));
        side.push(0.5 * (l - r));
    }
    (mid, side)
}

/// The output display's hint strip content (`OutputMonitor::hintAt`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

/// A point on the output display and what the hint reads from it.
pub fn hint_at(x: i32, y: i32, width: i32, height: i32, mode: i32, held: f32, meter_values: bool) -> OutputHint {
    let bars = bars_area(width, height);
    if let Some(values) = values_area(meter_values, width, bars) {
        if values.expanded(1.0, 3.0).contains((x as f32, y as f32)) {
            return OutputHint {
                text: "Highest peak of each side since a reset, in dBFS (LYNX)  [LMB] reset".to_string(),
                value: String::new(),
                has_menu: true,
            };
        }
    }
    if bars.expanded(1.0, 2.0).contains((x as f32, y as f32)) {
        // FL hovering its output meter: "Peak meter (master)  -7.19dB 0.44"
        let x01 = ((x as f32 + 0.5 - bars.x) / bars.w.max(1.0)).clamp(0.0, 1.0);
        let db = level_at(x01);
        return OutputHint {
            text: "Output peak meter, left and right (a bar turns red when that side clipped). The value is the level at the pointer".to_string(),
            value: format!("{db:.2} dB  {:.2}", db_to_gain(db)),
            has_menu: true,
        };
    }
    OutputHint {
        text: format!(
            "Output: {} and the peak level of what you hear (the meter's top turns red when it clipped)  [LMB] next display  [RMB] display menu",
            mode_name(mode).to_lowercase()
        ),
        value: if held <= 1.0e-5 { "-inf dB".to_string() } else { format!("{:.1} dB", gain_to_db(held)) },
        has_menu: true,
    }
}

/// What a press on the output display asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputClick {
    Menu,
    ResetValues,
    NextMode,
    None,
}

/// The press handling of `OutputMonitor::mouseDown`, minus the menu itself.
pub fn mouse_down(left: bool, popup: bool, p: (i32, i32), width: i32, height: i32, meter_values: bool) -> OutputClick {
    if popup {
        return OutputClick::Menu;
    }
    let bars = bars_area(width, height);
    if left {
        if let Some(values) = values_area(meter_values, width, bars) {
            if values.expanded(1.0, 3.0).contains((p.0 as f32, p.1 as f32)) {
                return OutputClick::ResetValues;
            }
        }
        return OutputClick::NextMode;
    }
    OutputClick::None
}

/// A row of the output display's right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputMenuEntry {
    Header(&'static str),
    Item { label: &'static str, checked: bool, action: OutputAction },
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputAction {
    SetMode(i32),
    ToggleStereo,
    ToggleMeterValues,
    ResetPeaks,
}

/// The output display's menu: the three modes, Stereo, the peak values and the reset.
pub fn output_menu(mode: i32, stereo: bool, meter_values: bool) -> Vec<OutputMenuEntry> {
    let mut out = vec![OutputMenuEntry::Header("Output display")];
    for m in 0..MODE_COUNT {
        out.push(OutputMenuEntry::Item { label: mode_name(m), checked: mode == m, action: OutputAction::SetMode(m) });
    }
    out.push(OutputMenuEntry::Header("Oscilloscope"));
    out.push(OutputMenuEntry::Item { label: "Stereo", checked: stereo, action: OutputAction::ToggleStereo });
    out.push(OutputMenuEntry::Separator);
    out.push(OutputMenuEntry::Item { label: "Peak values on the output meter (LYNX)", checked: meter_values, action: OutputAction::ToggleMeterValues });
    out.push(OutputMenuEntry::Item { label: "Reset the peak hold and clip light", checked: false, action: OutputAction::ResetPeaks });
    out
}

pub const MODE_SCOPE: i32 = 0;
pub const MODE_LONG_VIEW: i32 = 1;
pub const MODE_SPECTRUM: i32 = 2;
pub const MODE_COUNT: i32 = 3;

/// The display mode's name.
pub fn mode_name(mode: i32) -> &'static str {
    match mode {
        MODE_LONG_VIEW => "Long view (level over time)",
        MODE_SPECTRUM => "Spectrum (low frequencies on the left)",
        _ => "Oscilloscope (waveform)",
    }
}

/// A mode from a click or the menu, clamped to the three.
pub fn clamp_mode(mode: i32) -> i32 {
    mode.clamp(0, MODE_COUNT - 1)
}

/// A click: the next mode.
pub fn next_mode(mode: i32) -> i32 {
    (clamp_mode(mode) + 1) % MODE_COUNT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_floor() {
        let mut s = [f32::NAN, 0.5, f32::INFINITY];
        let mut side = [0.1, 0.2];
        assert_eq!(steady_scope(&mut s, &mut side), 0.5);
        assert_eq!(s, [0.0, 0.5, 0.0]);
        let mut quiet = [1.0e-6f32, -2.0e-6];
        let mut side = [1.0e-6, 0.0];
        assert!(steady_scope(&mut quiet, &mut side) <= SCOPE_VISIBLE);
        assert_eq!(quiet, [0.0, 0.0]);
        assert_eq!(side, [0.0, 0.0]);
    }

    #[test]
    fn peaks_hold_and_clip() {
        let mut m = OutputMeter::default();
        // first frame: 30 ms of a full-scale peak
        let r = m.update(1000.0, 1.0, [1.0, 0.5], false, true, true, 240);
        assert_eq!(r.frame, Frame::Running);
        assert_eq!(m.clip_ms, 2000.0);
        assert_eq!(m.side_max, [1.0, 0.5]);
        // 1.5 s later a quiet frame: the peak falls, the clip light has 0.5 s left
        let r = m.update(2500.0, 0.0, [0.0, 0.0], false, true, true, 240);
        assert!(m.peak < 0.5 && m.peak > 0.0);
        assert!(m.clip_ms > 0.0 && m.clip_ms < 2000.0);
        let _ = r;
        // long silence (the elapsed time is clamped per frame): after the history has scrolled out it is idle
        let mut t = 2500.0;
        let mut r = m.update(t, 0.0, [0.0, 0.0], false, true, true, 240);
        for _ in 0..60 {
            t += 250.0;
            r = m.update(t, 0.0, [0.0, 0.0], false, true, true, 240);
        }
        assert_eq!(r.frame, Frame::Idle);
        assert_eq!(m.peak, 0.0);
    }

    #[test]
    fn settled_stops_repainting() {
        let mut m = OutputMeter::default();
        m.silent_ms = 1.0;
        let r = m.update(1000.0, 0.0, [0.0, 0.0], false, false, true, 240);
        assert!(r.settled);
        assert_eq!(r.frame, Frame::Idle);
        // the long view keeps scrolling, so it never settles
        let mut m = OutputMeter::default();
        m.silent_ms = 1.0;
        let r = m.update(1000.0, 0.0, [0.0, 0.0], true, false, true, 240);
        assert!(!r.settled);
        assert_eq!(r.frame, Frame::Running);
    }

    #[test]
    fn long_view_scrolls_by_time() {
        let mut m = OutputMeter::default();
        m.update(1000.0, 0.5, [0.0; 2], true, false, true, 240); // primes last_ms
        let r = m.update(1100.0, 0.5, [0.0; 2], true, false, true, 240); // 100 ms = 3 columns at 1/30 s
        assert_eq!(r.scrolled, 3);
        assert_eq!(m.column, 0.0);
    }

    #[test]
    fn spectrum_bands_follow_the_magnitudes() {
        let mut bands = [0.0f32; 64];
        let loud = [256.0f32; 512];
        spectrum_bands(&loud, 48000.0, &mut bands, 0.0);
        assert!(bands.iter().all(|b| (*b - 1.0).abs() < 1e-6));
        let quiet = [0.0f32; 512];
        spectrum_bands(&quiet, 48000.0, &mut bands, 1000.0 / 30.0);
        assert!(bands.iter().all(|b| (*b - 0.85).abs() < 1e-5));
        // the low bands read the low bins
        let mut only_low = [0.0f32; 512];
        only_low[1] = 256.0;
        let mut bands = [0.0f32; 64];
        spectrum_bands(&only_low, 48000.0, &mut bands, 0.0);
        assert!(bands[0] > 0.0 && bands[63] == 0.0);
    }

    #[test]
    fn output_menu_rows() {
        let menu = output_menu(MODE_LONG_VIEW, true, false);
        assert_eq!(menu[0], OutputMenuEntry::Header("Output display"));
        assert_eq!(
            menu[2],
            OutputMenuEntry::Item { label: mode_name(MODE_LONG_VIEW), checked: true, action: OutputAction::SetMode(MODE_LONG_VIEW) }
        );
        assert!(menu.contains(&OutputMenuEntry::Item { label: "Stereo", checked: true, action: OutputAction::ToggleStereo }));
        assert!(menu.contains(&OutputMenuEntry::Separator));
        assert_eq!(menu.last().unwrap().clone(), OutputMenuEntry::Item {
            label: "Reset the peak hold and clip light",
            checked: false,
            action: OutputAction::ResetPeaks
        });
    }

    #[test]
    fn window_fft_and_magnitudes() {
        let w = hann_window(5);
        assert!((w[0] - 0.0).abs() < 1e-6);
        assert!((w[4] - 0.0).abs() < 1e-6);
        assert!((w[2] - 1.0).abs() < 1e-6);
        assert_eq!(hann_window(1), vec![1.0]);
        // a pure sine peaks at its bin
        let size = 1024;
        let bin = 64;
        let samples: Vec<f32> = (0..size)
            .map(|i| (2.0 * std::f64::consts::PI * bin as f64 * i as f64 / size as f64).sin() as f32)
            .collect();
        let mags = magnitude_spectrum(&samples, size);
        assert_eq!(mags.len(), size / 2);
        let peak = (0..mags.len()).max_by(|a, b| mags[*a].partial_cmp(&mags[*b]).unwrap()).unwrap();
        assert_eq!(peak, bin);
        assert!(mags[bin] > 100.0);
        // a DC signal is bin 0
        let dc = vec![1.0f32; size];
        let mags = magnitude_spectrum(&dc, size);
        assert_eq!((0..mags.len()).max_by(|a, b| mags[*a].partial_cmp(&mags[*b]).unwrap()).unwrap(), 0);
        assert!(magnitude_spectrum(&dc, 1000).is_empty());
        assert_eq!(band_edges(0, 64).0, 20.0);
        assert!((band_edges(63, 64).1 - 20000.0).abs() < 1e-6);
        let mut bands = [0.0f32; 16];
        spectrum_frame(&samples, 48000.0, &mut bands, 0.0);
        assert!(bands.iter().any(|b| *b > 0.0));
    }

    #[test]
    fn overlay_state() {
        assert!(overlay_wanted(None));
        assert!(overlay_wanted(Some("1")));
        assert!(!overlay_wanted(Some("0")));
        assert!(overlay_wanted_for(true, None));
        assert!(!overlay_wanted_for(false, None));
        assert!(!overlay_wanted_for(true, Some("0")));
        let mut o = OverlayState::default();
        assert_eq!(o.show(), 1);
        assert_eq!(o.show(), 2);
        assert!(o.showing);
        o.frame();
        o.frame();
        assert_eq!(o.frames, 2);
        o.hide();
        assert!(!o.showing);
    }

    #[test]
    fn overlay_frame_changed_and_stop() {
        // C++ OutputMonitor::frameChanged / stopOverlay: wanted = (Windows && env!="0"), static.
        let s = OverlayState::default();
        // not wanted: just repaint, state unchanged
        let p = frame_changed(s, false, false);
        assert_eq!(p, OverlayFramePlan { state: s, repaint: true, hide: false });

        // wanted, show succeeds, first show: bump key, count frame, repaint once
        let p = frame_changed(s, true, true);
        assert_eq!(p.state, OverlayState { key: 1, frames: 1, showing: true });
        assert!(p.repaint && !p.hide);

        // wanted, show succeeds, already showing: no repaint (overlay carries it)
        let p2 = frame_changed(p.state, true, true);
        assert_eq!(p2.state, OverlayState { key: 2, frames: 2, showing: true });
        assert!(!p2.repaint && !p2.hide);

        // wanted, show fails, was showing: hide and repaint, key still bumped
        let p3 = frame_changed(p2.state, true, false);
        assert_eq!(p3.state, OverlayState { key: 3, frames: 2, showing: false });
        assert!(p3.repaint && p3.hide);

        // wanted, show fails, was not showing: repaint, no hide
        let p4 = frame_changed(s, true, false);
        assert_eq!(p4.state, OverlayState { key: 1, frames: 0, showing: false });
        assert!(p4.repaint && !p4.hide);

        // stopOverlay: hide+repaint only when showing
        let p5 = stop_overlay(OverlayState { key: 3, frames: 2, showing: true });
        assert_eq!(p5, OverlayFramePlan { state: OverlayState { key: 3, frames: 2, showing: false }, repaint: true, hide: true });
        let p6 = stop_overlay(OverlayState { key: 3, frames: 2, showing: false });
        assert_eq!(p6, OverlayFramePlan { state: OverlayState { key: 3, frames: 2, showing: false }, repaint: false, hide: false });
    }

    #[test]
    fn modes() {
        assert_eq!(mode_name(MODE_SCOPE), "Oscilloscope (waveform)");
        assert_eq!(mode_name(MODE_LONG_VIEW), "Long view (level over time)");
        assert_eq!(mode_name(MODE_SPECTRUM), "Spectrum (low frequencies on the left)");
        assert_eq!(clamp_mode(-2), 0);
        assert_eq!(clamp_mode(9), 2);
        assert_eq!(next_mode(2), 0);
        assert_eq!(next_mode(0), 1);
    }

    #[test]
    fn bars_and_values_geometry() {
        // DetailsShot190mv: the output panel at FL's 116x38
        let bars = bars_area(116, 38);
        assert_eq!(bars, FRect::new(69.0, 8.5, 44.0, 21.0));
        // 200x40: round(194 * 0.4) = 78, height capped at 21
        assert_eq!(bars_area(200, 40), FRect::new(119.0, 9.5, 78.0, 21.0));
        // the width is kept in 24..90
        assert_eq!(bars_area(40, 40).w, 24.0);
        assert_eq!(bars_area(400, 40).w, 90.0);
        // the values need the extra on and 70 px
        assert_eq!(values_area(true, 116, bars), Some(FRect::new(41.0, 8.5, 26.0, 21.0)));
        assert_eq!(values_area(false, 116, bars), None);
        assert_eq!(values_area(true, 69, bars_area(69, 38)), None);
    }

    #[test]
    fn bar_areas_split_with_a_gap() {
        // DetailsShot190kn: "left above right, a 1 px gap"
        let bars = bars_area(116, 38);
        let left = bar_area(bars, 0);
        let right = bar_area(bars, 1);
        assert_eq!(left, FRect::new(69.0, 8.5, 44.0, 10.0));
        assert_eq!(right, FRect::new(69.0, 19.5, 44.0, 10.0));
        assert!(left.bottom() < right.y);
        // an odd height leaves the extra pixel as gap (each = floor((h - 1) / 2))
        let odd = FRect::new(0.0, 0.0, 10.0, 8.0);
        assert_eq!(bar_area(odd, 0).h, 3.0);
        assert_eq!(bar_area(odd, 1).y, 5.0);
        assert_eq!(bar_area(odd, 1).h, 3.0);
    }

    #[test]
    fn level_scale_is_linear_in_db() {
        assert_eq!(level_at(0.0), -60.0);
        assert_eq!(level_at(1.0), 0.0);
        assert_eq!(level_at(0.75), -15.0);
        assert_eq!(level_at(-1.0), -60.0);
        assert_eq!(level_at(2.0), 0.0);
        assert!((gain_to_db(db_to_gain(-7.19)) + 7.19).abs() < 1e-5);
    }

    #[test]
    fn hints_name_the_area_under_the_pointer() {
        // on the bars: the level at the pointer (DetailsShot190kn)
        let bars = bars_area(116, 38);
        let x = (bars.x + bars.w * 0.75) as i32;
        let h = hint_at(x, bars.centre_y() as i32, 116, 38, MODE_SCOPE, 0.5, false);
        assert!(h.text.starts_with("Output peak meter, left and right"));
        assert!(h.has_menu);
        let expected = level_at((x as f32 + 0.5 - bars.x) / bars.w);
        assert!(h.value.ends_with(" dB") || h.value.contains(" dB  "));
        assert_eq!(h.value.split(" dB").next().unwrap(), format!("{expected:.2}"));

        // on the peak values: the reset hint
        let h = hint_at(50, 20, 116, 38, MODE_SCOPE, 0.5, true);
        assert!(h.text.contains("[LMB] reset"));
        assert_eq!(h.value, "");

        // elsewhere: the mode and the held peak
        let h = hint_at(5, 5, 116, 38, MODE_LONG_VIEW, 0.5, false);
        assert!(h.text.starts_with("Output: long view (level over time)"));
        assert_eq!(h.value, "-6.0 dB");
        let h = hint_at(5, 5, 116, 38, MODE_SCOPE, 0.0, false);
        assert_eq!(h.value, "-inf dB");
    }

    #[test]
    fn clicks_reset_values_or_switch_mode() {
        // 116 wide, values on: the values area is x 41..67, y 8.5..29.5
        assert_eq!(mouse_down(true, true, (50, 20), 116, 38, true), OutputClick::Menu);
        assert_eq!(mouse_down(true, false, (50, 20), 116, 38, true), OutputClick::ResetValues);
        assert_eq!(mouse_down(true, false, (80, 20), 116, 38, true), OutputClick::NextMode);
        // with the values off the same point just switches the display
        assert_eq!(mouse_down(true, false, (50, 20), 116, 38, false), OutputClick::NextMode);
        assert_eq!(mouse_down(false, false, (50, 20), 116, 38, true), OutputClick::None);
    }

    #[test]
    fn snapshot_side_state() {
        let mut m = OutputMeter::default();
        m.set_sides_for_shot(0.72, 0.48, false, false);
        assert_eq!(m.side_peak, [0.72, 0.48]);
        assert!((m.side_held[0] - 0.8064).abs() < 1e-6);
        assert_eq!(m.side_clip_ms, [0.0, 0.0]);
        assert!((m.side_max[0] - 0.8064).abs() < 1e-6);
        m.set_sides_for_shot(1.0, 0.55, true, false);
        assert_eq!(m.side_max, [1.0, 0.616]);
        assert_eq!(m.side_clip_ms, [2000.0, 0.0]);
        assert_eq!(m.side_held, [1.0, 0.616]);
    }

    #[test]
    fn snapshot_scope_sides() {
        let (mid, side) = scope_sides_for_shot(0.0, 1.0, 1024);
        assert_eq!(mid.len(), 1024);
        assert_eq!(side.len(), 1024);
        assert!(mid.iter().chain(side.iter()).all(|v| v.is_finite()));
        assert!(mid.iter().any(|v| v.abs() > 0.1));
        assert!(side.iter().any(|v| v.abs() > 0.1));
        // mid = (l + r) / 2 and side = (l - r) / 2: a full-scale pair stays under 0.375
        assert!(mid.iter().chain(side.iter()).all(|v| v.abs() <= 0.375 + 1e-6));
    }
}
