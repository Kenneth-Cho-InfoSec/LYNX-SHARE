//! The non-drawing decisions of LYNX's dynamics and design displays. Port of the helpers of
//! `src/ui/DynamicsDisplays.{h,cpp}` and `src/ui/DesignDisplays.inc` that do not paint: the rolling meter
//! history, which displays are live, the dB / frequency mapping and the crossover hit tests. Every
//! `juce::Graphics` call is host glue.

/// Recent values of a slot's meters (pushed at the editor's 30 Hz refresh): 6 s.
pub const HISTORY_LENGTH: usize = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub gr: [f32; HISTORY_LENGTH],
    pub in_: [f32; HISTORY_LENGTH],
    pub out: [f32; HISTORY_LENGTH],
    pub pos: usize,
}

impl Default for History {
    fn default() -> Self {
        Self { gr: [0.0; HISTORY_LENGTH], in_: [0.0; HISTORY_LENGTH], out: [0.0; HISTORY_LENGTH], pos: 0 }
    }
}

impl History {
    pub fn push(&mut self, reduction01: f32, in_peak: f32, out_peak: f32) {
        self.gr[self.pos] = reduction01;
        self.in_[self.pos] = in_peak;
        self.out[self.pos] = out_peak;
        self.pos = (self.pos + 1) % HISTORY_LENGTH;
    }
}

/// Displays that change with the audio (the editor refreshes them at 30 Hz).
pub fn is_live(id: &str) -> bool {
    matches!(id, "grhistory" | "levels" | "prismbands" | "crestcurve" | "sentrycurve" | "crestmeters")
}

/// The displays `DynamicsDisplays::paint` handles.
pub fn paint_handles(id: &str) -> bool {
    matches!(id, "grhistory" | "levels" | "prismbands" | "crestcurve" | "sentrycurve" | "crestmeters")
}

/// The displays the designed effect editors draw (`DesignDisplays.inc`).
pub fn design_handles(id: &str) -> bool {
    matches!(
        id,
        "fxresponse"
            | "fxtransfer"
            | "spreadfield"
            | "fshift"
            | "lowlifter"
            | "peakmeter"
            | "delaytaps"
            | "reverbspace"
            | "chorusvoices"
            | "utilitymatrix"
            | "rhythmcurve"
            | "pitchshift"
            | "distructormodule"
    )
}

pub fn design_is_live(id: &str) -> bool {
    id == "peakmeter"
}

/// A dB level as a y in `area`, from `lo` dB at the bottom to 0 dB at the top.
pub fn level_y(db: f32, top: f32, height: f32, lo: f32) -> f32 {
    top + height - height * ((db - lo) / -lo).clamp(0.0, 1.0)
}

/// A linear peak in dB (-120 for silence).
pub fn peak_db(linear: f32) -> f32 {
    if linear > 1e-6 { 20.0 * linear.log10() } else { -120.0 }
}

/// The log frequency axis 20 Hz … 20 kHz: `hz` at `x` in a `width`-wide area starting at `x0`.
pub fn freq_x(hz: f64, x0: f32, width: f32) -> f32 {
    x0 + width * ((hz.clamp(20.0, 20000.0) / 20.0).ln() / 1000.0f64.ln()) as f32
}

/// The frequency at `x` on that axis.
pub fn freq_at(x: f32, x0: f32, width: f32) -> f64 {
    let t = if width > 0.0 { ((x - x0) / width) as f64 } else { 0.0 };
    20.0 * 1000.0f64.powf(t.clamp(0.0, 1.0))
}

/// A frequency label on the log axis: "50", "1k", "20k".
pub fn freq_label(hz: f64) -> String {
    if hz >= 1000.0 { format!("{}k", (hz / 1000.0) as i32) } else { format!("{}", hz as i32) }
}

/// A band's readout: "Band 2  3.5 dB".
pub fn band_text(index: usize, gain_change_db: f32) -> String {
    format!("Band {}  {:.1} dB", index + 1, gain_change_db)
}

/// A shaper band's two lines: the style in capitals over its drive.
pub fn drive_text(style: &str, drive_db: f32) -> String {
    format!("{}\n{:.1} dB", style.to_uppercase(), drive_db)
}

/// The stereo image's caption: "Width 100 %   Separation 50 %" (+ "   Bass in mono").
pub fn stereo_text(width: f32, separation: f32, mono: bool) -> String {
    let mut t = format!("Width {} %   Separation {} %", (width * 100.0).round() as i32, (separation * 100.0).round() as i32);
    if mono {
        t.push_str("   Bass in mono");
    }
    t
}

/// A semitone count and its cents: "+3 st  +12 ct".
pub fn tuning_text(semitones: i32, cents: f64) -> String {
    format!("{}{} st  {}{} ct", if semitones > 0 { "+" } else { "" }, semitones, if cents >= 0.0 { "+" } else { "" }, cents as i32)
}

/// What a designed display shows (`DesignDisplays.inc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignKind {
    FxResponse,
    FxTransfer,
    SpreadField,
    FShift,
    LowLifter,
    PeakMeter,
    DelayTaps,
    ReverbSpace,
    ChorusVoices,
    UtilityMatrix,
    RhythmCurve,
    PitchShift,
    DistructorModule,
}

pub fn design_kind(id: &str) -> Option<DesignKind> {
    Some(match id {
        "fxresponse" => DesignKind::FxResponse,
        "fxtransfer" => DesignKind::FxTransfer,
        "spreadfield" => DesignKind::SpreadField,
        "fshift" => DesignKind::FShift,
        "lowlifter" => DesignKind::LowLifter,
        "peakmeter" => DesignKind::PeakMeter,
        "delaytaps" => DesignKind::DelayTaps,
        "reverbspace" => DesignKind::ReverbSpace,
        "chorusvoices" => DesignKind::ChorusVoices,
        "utilitymatrix" => DesignKind::UtilityMatrix,
        "rhythmcurve" => DesignKind::RhythmCurve,
        "pitchshift" => DesignKind::PitchShift,
        "distructormodule" => DesignKind::DistructorModule,
        _ => return None,
    })
}

pub fn design_is_live_kind(kind: DesignKind) -> bool {
    kind == DesignKind::PeakMeter
}

/// The grid lines of a graph: x of each vertical, y of each horizontal (the edges excluded).
pub fn grid_positions(area: Area, columns: i32, rows: i32) -> (Vec<f32>, Vec<f32>) {
    let xs = (1..columns).map(|i| area.x + area.w * i as f32 / columns as f32).collect();
    let ys = (1..rows).map(|i| area.y + area.h * i as f32 / rows as f32).collect();
    (xs, ys)
}

/// The points of a transfer curve over `lo` … 0 dB, with the live input's dot (if above `lo`).
pub fn transfer_curve_points(
    area: Area,
    lo: f32,
    steps: usize,
    gain_at: impl Fn(f64) -> f64,
    live_in: Option<f32>,
) -> (Vec<(f32, f32)>, Option<(f32, f32)>) {
    let steps = steps.max(1);
    let mut points = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let input = lo as f64 + (0.0 - lo as f64) * i as f64 / steps as f64;
        let output = input + gain_at(input);
        points.push((area.x + area.w * i as f32 / steps as f32, level_y(output as f32, area.y, area.h, lo)));
    }
    let dot = live_in.filter(|v| *v > lo).map(|v| {
        let x = area.x + area.w * (v - lo) / -lo;
        (x, level_y(v, area.y, area.h, lo))
    });
    (points, dot)
}

/// The history's columns, oldest first (the ring from the next-write slot): (gain reduction, input peak,
/// output peak). The unfilled start reads as zeros.
pub fn history_columns(h: &History) -> Vec<(f32, f32, f32)> {
    (0..HISTORY_LENGTH)
        .map(|i| {
            let at = (h.pos + i) % HISTORY_LENGTH;
            (h.gr[at], h.in_[at], h.out[at])
        })
        .collect()
}

/// A float rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn reduced(&self, by: f32) -> Self {
        Self { x: self.x + by, y: self.y + by, w: (self.w - 2.0 * by).max(0.0), h: (self.h - 2.0 * by).max(0.0) }
    }
}

/// The crossover parameter nearest `x` (within `tolerance`), -1 if none. `crossovers` = (parameter, Hz).
pub fn crossover_near(crossovers: &[(i32, f64)], area: Area, x: f32, tolerance: f32) -> i32 {
    let a = area.reduced(6.0);
    let mut best = -1;
    let mut best_dist = tolerance;
    for &(param, hz) in crossovers {
        let d = (freq_x(hz, a.x, a.w) - x).abs();
        if d <= best_dist {
            best_dist = d;
            best = param;
        }
    }
    best
}

/// The band at `x` (0 below the first crossover, then one per crossover).
pub fn band_at(crossovers: &[(i32, f64)], area: Area, x: f32) -> i32 {
    let a = area.reduced(6.0);
    let mut band = 0;
    for &(_, hz) in crossovers {
        if x > freq_x(hz, a.x, a.w) {
            band += 1;
        }
    }
    band
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_rolls() {
        let mut h = History::default();
        h.push(0.1, 0.2, 0.3);
        assert_eq!((h.gr[0], h.in_[0], h.out[0], h.pos), (0.1, 0.2, 0.3, 1));
        h.pos = HISTORY_LENGTH - 1;
        h.push(0.4, 0.5, 0.6);
        assert_eq!(h.pos, 0);
        assert_eq!(h.gr[HISTORY_LENGTH - 1], 0.4);
    }

    #[test]
    fn display_lists() {
        assert!(is_live("levels") && !is_live("fxresponse"));
        assert!(paint_handles("prismbands"));
        assert!(design_handles("fxresponse") && design_handles("peakmeter"));
        assert!(design_is_live("peakmeter") && !design_is_live("fxresponse"));
        assert!(!design_handles("nope"));
        assert_eq!(design_kind("peakmeter"), Some(DesignKind::PeakMeter));
        assert_eq!(design_kind("fxresponse"), Some(DesignKind::FxResponse));
        assert_eq!(design_kind("nope"), None);
        assert!(design_is_live_kind(DesignKind::PeakMeter));
        assert!(!design_is_live_kind(DesignKind::FxResponse));
    }

    #[test]
    fn levels_and_frequencies() {
        assert_eq!(level_y(0.0, 0.0, 100.0, -60.0), 0.0);
        assert_eq!(level_y(-60.0, 0.0, 100.0, -60.0), 100.0);
        assert_eq!(level_y(-30.0, 0.0, 100.0, -60.0), 50.0);
        assert_eq!(level_y(-100.0, 10.0, 100.0, -60.0), 110.0);
        assert_eq!(peak_db(0.0), -120.0);
        assert!((peak_db(1.0)).abs() < 1e-6);
        assert!((peak_db(0.5) + 6.0206).abs() < 1e-3);
        let x0 = 10.0;
        let w = 300.0;
        assert!((freq_x(20.0, x0, w) - x0).abs() < 1e-4);
        assert!((freq_x(20000.0, x0, w) - (x0 + w)).abs() < 1e-3);
        assert!((freq_at(freq_x(1000.0, x0, w), x0, w) - 1000.0).abs() < 1.0);
    }

    #[test]
    fn paint_texts() {
        assert_eq!(freq_label(50.0), "50");
        assert_eq!(freq_label(1000.0), "1k");
        assert_eq!(freq_label(20000.0), "20k");
        assert_eq!(band_text(1, 3.54), "Band 2  3.5 dB");
        assert_eq!(drive_text("soft", 2.0), "SOFT\n2.0 dB");
        assert_eq!(stereo_text(1.0, 0.5, false), "Width 100 %   Separation 50 %");
        assert!(stereo_text(1.0, 0.5, true).ends_with("Bass in mono"));
        assert_eq!(tuning_text(-2, -12.4), "-2 st  -12 ct");
        assert_eq!(tuning_text(3, 12.4), "+3 st  +12 ct");
    }

    #[test]
    fn crossover_hit_tests() {
        let area = Area::new(0.0, 0.0, 320.0, 100.0); // reduced: x 6 … 314
        let a = area.reduced(6.0);
        let x300 = freq_x(300.0, a.x, a.w);
        let cross = [(1, 300.0), (2, 3000.0)];
        assert_eq!(crossover_near(&cross, area, x300 + 2.0, 5.0), 1);
        assert_eq!(crossover_near(&cross, area, x300 + 50.0, 5.0), -1);
        assert_eq!(band_at(&cross, area, x300 + 1.0), 1);
        assert_eq!(band_at(&cross, area, 0.0), 0);
        assert_eq!(band_at(&cross, area, 400.0), 2);
    }

    #[test]
    fn paint_geometry_as_data() {
        let area = Area::new(0.0, 0.0, 60.0, 60.0);
        let (xs, ys) = grid_positions(area, 6, 6);
        assert_eq!(xs, vec![10.0, 20.0, 30.0, 40.0, 50.0]);
        assert_eq!(ys.len(), 5);
        let (points, dot) = transfer_curve_points(area, -60.0, 6, |x| -0.5 * x, Some(0.0));
        assert_eq!(points.len(), 7);
        assert_eq!(points[0].0, 0.0);
        assert_eq!(points[6].0, 60.0);
        // unity input at the top of the area; half the gain reduction puts the output lower
        assert_eq!(points[0].1, 0.0);
        assert!(points[6].1 > 0.0);
        assert!(dot.is_some());
        assert!(transfer_curve_points(area, -60.0, 6, |_| 0.0, Some(-80.0)).1.is_none());

        let mut h = History::default();
        h.push(0.1, 0.2, 0.3);
        h.push(0.4, 0.5, 0.6);
        let cols = history_columns(&h);
        assert_eq!(cols.len(), HISTORY_LENGTH);
        assert_eq!(cols[HISTORY_LENGTH - 2], (0.1, 0.2, 0.3));
        assert_eq!(cols[HISTORY_LENGTH - 1], (0.4, 0.5, 0.6));
        assert_eq!(cols[0], (0.0, 0.0, 0.0));
    }
}
