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

/// The displays `DynamicsDisplays::paint` handles. (`emberbands` only when the slot is Ember,
/// `paint_handles_ember` spells that out; `crestsceq` is painted unconditionally but is not live.)
pub fn paint_handles(id: &str) -> bool {
    matches!(
        id,
        "grhistory"
            | "levels"
            | "prismbands"
            | "crestcurve"
            | "sentrycurve"
            | "crestmeters"
            | "crestsceq"
            | "emberbands"
    )
}

/// `paint`'s ember conditional: `emberbands` is handled only for an Ember slot.
pub fn paint_handles_ember(id: &str, is_ember: bool) -> bool {
    if id == "emberbands" {
        is_ember
    } else {
        paint_handles(id)
    }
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

/// The tick frequencies `freqLabels` draws on the log axis.
pub const FREQ_TICKS: [f64; 8] = [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0];

/// Those ticks as (Hz, x, label) in `area`.
pub fn freq_ticks(area: Area) -> Vec<(f64, f32, String)> {
    FREQ_TICKS.iter().map(|&hz| (hz, freq_x(hz, area.x, area.w), freq_label(hz))).collect()
}

/// The Prism / Ember crossover law (both are 30 Hz … 18 kHz, log): a 0 … 1 control value as Hz.
pub fn crossover_hz(value: f32) -> f64 {
    30.0 * 600.0f64.powf(value.clamp(0.0, 1.0) as f64)
}

/// Its inverse: Hz as the 0 … 1 control value (clamped).
pub fn crossover_value(hz: f64) -> f32 {
    ((hz / 30.0).ln() / 600.0f64.ln()).clamp(0.0, 1.0) as f32
}

/// `crossoverValueAt`: the crossover control value for the frequency at `x`. The display area is
/// reduced by a flat 6 px first (not scaled), and the frequency comes from the 20 Hz … 20 kHz axis.
pub fn crossover_value_at(area: Area, x: f32) -> f32 {
    let a = area.reduced(6.0);
    crossover_value(freq_at(x, a.x, a.w))
}

/// The band edges in `area` for the given crossover frequencies: the left edge, one x per
/// crossover, then the right edge (`crossover_hz` = the nb − 1 crossovers in use).
pub fn band_edges(area: Area, crossovers_hz: &[f64]) -> Vec<f32> {
    let mut edges = vec![area.x];
    edges.extend(crossovers_hz.iter().map(|&hz| freq_x(hz, area.x, area.w)));
    edges.push(area.x + area.w);
    edges
}

/// The band rectangles between those edges (each at least 1 px wide, as painted).
pub fn band_areas(area: Area, crossovers_hz: &[f64]) -> Vec<Area> {
    let edges = band_edges(area, crossovers_hz);
    edges.windows(2).map(|e| Area::new(e[0], area.y, (e[1] - e[0]).max(1.0), area.h)).collect()
}

/// A Prism band's live gain change: the meter (0 … 1) × 30 dB plus the band level, 0 when off.
pub fn live_band_gain(meter01: f32, on: bool, level_db: f64) -> f64 {
    if on { meter01 as f64 * 30.0 + level_db } else { 0.0 }
}

/// The Prism gain bar in a band: from the middle line, up = boost, down = reduction, ±18 dB
/// over half the height. `gain_change_db` is the meter part only (0 when the band is off).
pub fn gain_bar(band: Area, s: f32, gain_change_db: f32) -> Area {
    let mid = band.y + band.h * 0.5;
    let h_bar = band.h * 0.5 * (gain_change_db / 18.0).clamp(-1.0, 1.0);
    let y = if h_bar < 0.0 { mid } else { mid - h_bar };
    Area::new(band.x + band.w * 0.5 - 10.0 * s, y, 20.0 * s, h_bar.abs())
}

/// A Prism band's fill alpha.
pub fn band_alpha_prism(on: bool, enabled: bool) -> f32 {
    if on && enabled { 0.10 } else { 0.03 }
}

/// An Ember band's fill alpha: 0.08 + 0.25 × drive / 36 dB when enabled, else 0.03.
pub fn band_alpha_ember(enabled: bool, drive_db: f32) -> f32 {
    if enabled { 0.08 + 0.25 * drive_db / 36.0 } else { 0.03 }
}

/// A response curve over the log axis (`crestsceq`: 200 steps, ±24 dB; `prismbands`: 240 steps,
/// ±18 dB): `db_at(hz)` as points, 0 dB at the centre, clamped to the range.
pub fn response_points(area: Area, steps: usize, range_db: f32, db_at: impl Fn(f64) -> f64) -> Vec<(f32, f32)> {
    let steps = steps.max(1);
    let centre_y = area.y + area.h * 0.5;
    (0..=steps)
        .map(|i| {
            let hz = 20.0 * 1000.0f64.powf(i as f64 / steps as f64);
            let db = db_at(hz) as f32;
            (freq_x(hz, area.x, area.w), centre_y - area.h * 0.5 * (db / range_db).clamp(-1.0, 1.0))
        })
        .collect()
}

/// A meter bar's colour band: clip above −0.5 dB, mid above −12 dB, else low.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterBand {
    Clip,
    Mid,
    Low,
}

pub fn meter_band(db: f32) -> MeterBand {
    if db > -0.5 {
        MeterBand::Clip
    } else if db > -12.0 {
        MeterBand::Mid
    } else {
        MeterBand::Low
    }
}

/// The `grhistory` paths as data, in paint order: the input fill polygon (it starts at the
/// bottom-left, then the input line, then closes at the bottom-right), the output line, and
/// the gain-reduction fill (from the top, `gr` × 30 / 24 down the height). Oldest first.
pub fn history_plot(area: Area, h: &History) -> (Vec<(f32, f32)>, Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let n = HISTORY_LENGTH;
    let bottom = area.y + area.h;
    let mut in_fill = vec![(area.x, bottom)];
    let mut out_line = Vec::with_capacity(n);
    let mut gr_fill = vec![(area.x, area.y)];
    for i in 0..n {
        let k = (h.pos + i) % n;
        let x = area.x + area.w * i as f32 / (n - 1) as f32;
        in_fill.push((x, level_y(peak_db(h.in_[k]), area.y, area.h, -60.0)));
        let yo = level_y(peak_db(h.out[k]), area.y, area.h, -60.0);
        out_line.push((x, yo));
        gr_fill.push((x, area.y + area.h * (h.gr[k] * 30.0 / 24.0).clamp(0.0, 1.0)));
    }
    in_fill.push((area.x + area.w, bottom));
    gr_fill.push((area.x + area.w, area.y));
    (in_fill, out_line, gr_fill)
}

/// The `grhistory` threshold line: drawn only below 0.5 dB (other kinds pass 1.0, no line).
/// Returns (y, "−12.3 dB" label) over the −60 … 0 dB axis.
pub fn threshold_line(area: Area, thr_db: f32) -> Option<(f32, String)> {
    if thr_db < 0.5 {
        Some((level_y(thr_db, area.y, area.h, -60.0), format!("{thr_db:.1} dB")))
    } else {
        None
    }
}

/// The `crestmeters` layout: three columns (In, Out, GR) with a dB scale on the right.
/// `rect` is the display's full rectangle; it is reduced by 6 × `s` first, as in `paint`.
pub struct CrestMeters {
    pub cols: [Area; 3],
    /// Fill top of the In / Out columns (−60 … 0 dB over the column).
    pub level_tops: [f32; 2],
    pub level_bands: [MeterBand; 2],
    /// The GR column's fill height (the 0 … 1 reduction over the full height, from the top).
    pub gr_height: f32,
    /// The right-hand scale ticks: (dB, y) for 0, −12, …, −60 over the plot area.
    pub scale_ticks: Vec<(i32, f32)>,
}

pub fn crest_meters(rect: Area, s: f32, in_db: f32, out_db: f32, gr01: f32) -> CrestMeters {
    let a = rect.reduced(6.0 * s);
    let bars_w = (a.w - 24.0 * s).max(0.0);
    let w = bars_w / 3.0;
    let label_h = 12.0 * s;
    let plot_y = a.y + label_h;
    let plot_h = (a.h - label_h).max(0.0);
    let mut cols = [Area::default(); 3];
    for (k, col) in cols.iter_mut().enumerate() {
        *col = Area::new(a.x + w * k as f32 + 2.0 * s, plot_y, (w - 4.0 * s).max(0.0), plot_h);
    }
    let dbs = [in_db, out_db];
    CrestMeters {
        level_tops: [level_y(dbs[0], plot_y, plot_h, -60.0), level_y(dbs[1], plot_y, plot_h, -60.0)],
        level_bands: [meter_band(dbs[0]), meter_band(dbs[1])],
        gr_height: plot_h * gr01.clamp(0.0, 1.0),
        scale_ticks: (0..=5).map(|i| (-12 * i, level_y(-12.0 * i as f32, plot_y, plot_h, -60.0))).collect(),
        cols,
    }
}

/// One `levels` row: the label rect, the bar rect, its filled width and colour band.
pub struct LevelRow {
    pub label: Area,
    pub bar: Area,
    pub fill_width: f32,
    pub band: MeterBand,
}

/// The `levels` display (In / Out peak bars, −60 … 0 dB) as data. `rect` is reduced by 6 × `s`,
/// then by 1 × `s` vertically, as in `paint`.
pub fn level_rows(rect: Area, s: f32, dbs: [f32; 2]) -> Vec<LevelRow> {
    let a = rect.reduced(6.0 * s);
    let rows_y = a.y + s;
    let rows_h = (a.h - 2.0 * s).max(0.0);
    let h2 = rows_h * 0.5;
    (0..2)
        .map(|k| {
            let row = Area::new(a.x, rows_y + h2 * k as f32, a.w, (h2 - 2.0 * s).max(0.0));
            let bar = Area::new(row.x + 28.0 * s, row.y, (row.w - 28.0 * s).max(0.0), row.h);
            let f = ((dbs[k] + 60.0) / 60.0).clamp(0.0, 1.0);
            LevelRow { label: Area::new(row.x, row.y, 26.0 * s, row.h), fill_width: bar.w * f, bar, band: meter_band(dbs[k]) }
        })
        .collect()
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
        // the curve runs from the low input to unity: unity is the last point, at the top
        assert_eq!(points[0].1, 30.0);
        assert_eq!(points[6].1, 0.0);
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

    #[test]
    fn crossover_value_at_and_law() {
        // both Prism and Ember: 30 * 600^v, inverse clamped (DynamicsSuite.cpp / MixSuite.cpp)
        assert!((crossover_hz(0.0) - 30.0).abs() < 1e-9);
        assert!((crossover_hz(1.0) - 18000.0).abs() < 1e-6);
        assert!((crossover_hz(0.5) - 30.0 * 600.0f64.sqrt()).abs() < 1e-6);
        assert_eq!(crossover_value(30.0), 0.0);
        assert_eq!(crossover_value(18000.0), 1.0);
        assert_eq!(crossover_value(20.0), 0.0);
        assert_eq!(crossover_value(20000.0), 1.0);
        assert!((crossover_value(crossover_hz(0.25)) - 0.25).abs() < 1e-6);
        // the display area is reduced by a flat 6 px: left edge of the reduced area is 20 Hz -> 0
        let area = Area::new(0.0, 0.0, 320.0, 100.0);
        assert_eq!(crossover_value_at(area, 6.0), 0.0);
        assert_eq!(crossover_value_at(area, 0.0), 0.0);
        assert_eq!(crossover_value_at(area, 314.0), 1.0);
        assert_eq!(crossover_value_at(area, 400.0), 1.0);
        // and it round-trips a crossover placed by crossover_hz through freq_x
        let a = area.reduced(6.0);
        let x = freq_x(crossover_hz(0.5), a.x, a.w);
        assert!((crossover_value_at(area, x) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn paint_ids_include_sceq_and_emberbands() {
        // paint() handles crestsceq unconditionally and emberbands only for Ember; neither is live
        assert!(paint_handles("crestsceq") && paint_handles("emberbands"));
        assert!(!is_live("crestsceq") && !is_live("emberbands"));
        assert!(paint_handles_ember("emberbands", true));
        assert!(!paint_handles_ember("emberbands", false));
        assert!(paint_handles_ember("levels", false));
        assert!(!paint_handles("nope"));
    }

    #[test]
    fn freq_ticks_and_band_geometry() {
        let area = Area::new(10.0, 0.0, 300.0, 100.0);
        let ticks = freq_ticks(area);
        assert_eq!(ticks.len(), 8);
        assert_eq!(ticks[0].2, "50");
        assert_eq!(ticks[4], (1000.0, ticks[4].1, "1k".to_string()));
        assert!(ticks.windows(2).all(|w| w[0].1 < w[1].1));

        let edges = band_edges(area, &[300.0, 3000.0]);
        assert_eq!(edges.len(), 4);
        assert_eq!(edges[0], 10.0);
        assert_eq!(*edges.last().unwrap(), 310.0);
        assert!((edges[1] - freq_x(300.0, 10.0, 300.0)).abs() < 1e-6);
        let bands = band_areas(area, &[300.0, 3000.0]);
        assert_eq!(bands.len(), 3);
        assert!((bands.iter().map(|b| b.w).sum::<f32>() - 300.0).abs() < 1e-3);
        assert!(bands.iter().all(|b| b.y == 0.0 && b.h == 100.0));

        // live gain: meter * 30 + level when on, 0 when off
        assert_eq!(live_band_gain(0.5, true, -3.0), 12.0);
        assert_eq!(live_band_gain(0.5, false, -3.0), 0.0);
        // gain bar: +18 dB fills the top half, -18 the bottom half, 0 nothing, clamped beyond
        let band = Area::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(gain_bar(band, 1.0, 18.0), Area::new(40.0, 0.0, 20.0, 50.0));
        assert_eq!(gain_bar(band, 1.0, -18.0), Area::new(40.0, 50.0, 20.0, 50.0));
        assert_eq!(gain_bar(band, 1.0, 0.0), Area::new(40.0, 50.0, 20.0, 0.0));
        assert_eq!(gain_bar(band, 1.0, 99.0), gain_bar(band, 1.0, 18.0));
        assert_eq!(gain_bar(band, 2.0, 9.0), Area::new(30.0, 25.0, 40.0, 25.0));
        assert_eq!(band_alpha_prism(true, true), 0.10);
        assert_eq!(band_alpha_prism(true, false), 0.03);
        assert_eq!(band_alpha_prism(false, true), 0.03);
        assert!((band_alpha_ember(true, 36.0) - 0.33).abs() < 1e-7);
        assert_eq!(band_alpha_ember(false, 36.0), 0.03);
    }

    #[test]
    fn response_points_centre_and_clamps() {
        let area = Area::new(0.0, 0.0, 300.0, 100.0);
        let flat = response_points(area, 200, 24.0, |_| 0.0);
        assert_eq!(flat.len(), 201);
        assert!(flat.iter().all(|p| p.1 == 50.0));
        assert_eq!(flat[0].0, 0.0);
        assert!((flat.last().unwrap().0 - 300.0).abs() < 1e-3);
        let top = response_points(area, 4, 18.0, |_| 36.0);
        assert!(top.iter().all(|p| p.1 == 0.0));
        let bottom = response_points(area, 4, 18.0, |_| -36.0);
        assert!(bottom.iter().all(|p| p.1 == 100.0));
    }

    #[test]
    fn history_plot_and_threshold() {
        let area = Area::new(0.0, 0.0, 179.0, 100.0);
        let mut h = History::default();
        h.push(1.0, 1.0, 0.5);
        h.push(0.4, 0.0, 0.0);
        let (in_fill, out_line, gr_fill) = history_plot(area, &h);
        // input fill: bottom-left, one point per column, bottom-right (181 vertices)
        assert_eq!(in_fill.len(), HISTORY_LENGTH + 2);
        assert_eq!(in_fill[0], (0.0, 100.0));
        assert_eq!(*in_fill.last().unwrap(), (179.0, 100.0));
        // oldest first: the two pushed columns are the last two; silence (0) sits at the bottom
        assert_eq!(in_fill[HISTORY_LENGTH].1, 100.0);
        assert!((out_line[HISTORY_LENGTH - 2].1 - level_y(peak_db(0.5), 0.0, 100.0, -60.0)).abs() < 1e-6);
        // gr fill: top-left, columns (1.0 * 30/24 clamps to the bottom), top-right
        assert_eq!(gr_fill.len(), HISTORY_LENGTH + 2);
        assert_eq!(gr_fill[0], (0.0, 0.0));
        assert_eq!(gr_fill[HISTORY_LENGTH - 1].1, 100.0); // first push: 1.0 * 30/24 clamps to the bottom
        assert_eq!(gr_fill[HISTORY_LENGTH].1, 50.0); // second push: 0.4 * 30/24 of the height
        assert_eq!(*gr_fill.last().unwrap(), (179.0, 0.0));

        assert_eq!(threshold_line(area, 1.0), None);
        assert_eq!(threshold_line(area, 0.5), None);
        let (y, label) = threshold_line(area, -12.0).unwrap();
        assert!((y - 20.0).abs() < 1e-5);
        assert_eq!(label, "-12.0 dB");
    }

    #[test]
    fn crest_meters_and_level_rows() {
        // full rect 132x112, s=1: reduced 6 -> 120x100 at (6,6); bars 96 wide, plot below a 12 label
        let m = crest_meters(Area::new(0.0, 0.0, 132.0, 112.0), 1.0, 0.0, -60.0, 1.5);
        assert_eq!(m.cols[0], Area::new(8.0, 18.0, 28.0, 88.0));
        assert_eq!(m.cols[1].x, 40.0);
        assert_eq!(m.cols[2].x, 72.0);
        assert_eq!(m.level_tops, [18.0, 106.0]);
        assert_eq!(m.level_bands, [MeterBand::Clip, MeterBand::Low]);
        assert_eq!(m.gr_height, 88.0); // clamped from 1.5
        assert_eq!(m.scale_ticks.len(), 6);
        assert_eq!(m.scale_ticks[0], (0, 18.0));
        assert_eq!(m.scale_ticks[5].0, -60);
        assert!((m.scale_ticks[5].1 - 106.0).abs() < 1e-5);
        // colour bands: clip strictly above -0.5, mid strictly above -12
        assert_eq!(meter_band(-0.5), MeterBand::Mid);
        assert_eq!(meter_band(-12.0), MeterBand::Low);
        assert_eq!(meter_band(-0.4), MeterBand::Clip);
        assert_eq!(meter_band(-11.9), MeterBand::Mid);

        // levels: rect 128x106, s=1 -> rows area y=7 h=92, two 46-high rows less 2px
        let rows = level_rows(Area::new(0.0, 0.0, 128.0, 106.0), 1.0, [-30.0, 0.0]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].bar, Area::new(34.0, 7.0, 88.0, 44.0));
        assert_eq!(rows[0].label.w, 26.0);
        assert_eq!(rows[0].fill_width, 44.0);
        assert_eq!(rows[0].band, MeterBand::Low);
        assert_eq!(rows[1].bar.y, 53.0);
        assert_eq!(rows[1].fill_width, rows[1].bar.w);
        assert_eq!(rows[1].band, MeterBand::Clip);
        assert_eq!(level_rows(Area::new(0.0, 0.0, 128.0, 106.0), 1.0, [-90.0, 30.0])[0].fill_width, 0.0);
    }
}
