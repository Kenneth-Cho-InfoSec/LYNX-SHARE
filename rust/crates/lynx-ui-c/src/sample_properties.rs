//! Port of `src/core/SampleProps.h` and `src/ui/SampleProperties.cpp`: FL Edison's "Sample properties" form. The tempo
//! ↔ length maths, the pitch rounding, the rate / channel / precision changes, the form values, and the sampler
//! keyboard's key geometry, hit testing and range drag. The window's widgets are host glue.

use crate::render::{Paint, Rect};

/// Frames per beat helpers.
pub fn beats_of(tempo: f64, frames: f64, sample_rate: f64) -> f64 {
    if sample_rate > 0.0 {
        frames * tempo / (sample_rate * 60.0)
    } else {
        0.0
    }
}

pub fn tempo_of(beats: f64, frames: f64, sample_rate: f64) -> f64 {
    if frames > 0.0 {
        sample_rate * beats * 60.0 / frames
    } else {
        0.0
    }
}

/// FL's Round: banker's rounding, as cvtsd2si in the default mode.
pub fn fl_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

pub fn clamp_typed_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) {
        0.0
    } else {
        tempo.min(100000.0)
    }
}

/// "Quick estimation for short loops": the length in beats (0 = none) and the tempo it gives.
pub fn quick_beats(frames: f64, sample_rate: f64, project_tempo: f64) -> (i32, f64) {
    let bar_frames = 240000.0 / project_tempo.max(1.0e-9) * sample_rate * 0.001; // one bar
    let mut beats: i64 = 4;
    if frames >= 1.0 {
        if frames / bar_frames >= 0.75 {
            beats = (fl_round(frames / bar_frames) * 4).min(256);
        } else {
            beats = 2;
        }
    }
    let tempo_out = tempo_of(beats as f64, frames, sample_rate);
    if tempo_out < 30.0 || tempo_out > 240.0 {
        beats = 0;
    }
    (beats as i32, tempo_out)
}

/// The Limit menu: a tempo above 1 halved or doubled into `[low, 2·low]`.
pub fn limit_tempo(tempo: f64, low: i32) -> f64 {
    let mut tempo = tempo;
    if tempo > 1.0 && low > 0 {
        if tempo <= (low * 2) as f64 {
            while tempo < low as f64 {
                tempo *= 2.0;
            }
        } else {
            while ((low * 2) as f64) < tempo {
                tempo /= 2.0;
            }
        }
    }
    tempo
}

/// Round: the fine tune's whole semitones go into the middle note (0..127), the fine tune becomes 0.
pub fn round_pitch(middle_note: &mut i32, fine_tune: &mut f64) {
    *middle_note = ((*middle_note as i64 + fl_round(*fine_tune / 100.0)).clamp(0, 127)) as i32;
    *fine_tune = 0.0;
}

/// Autodetect pitch: a detected pitch in semitones (< 0 = none) → middle note and fine cents.
pub fn from_detected_pitch(semitones: f64) -> Option<(i32, i32)> {
    if !(semitones >= 0.0) {
        return None;
    }
    let cents = fl_round(semitones * 100.0) as i32;
    Some(((cents / 100).clamp(0, 127), cents % 100))
}

pub fn accepted_rate(rate: f64) -> f64 {
    if !(rate >= 1.0) {
        1.0
    } else {
        rate.min(100000000.0)
    }
}

pub fn accepted_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) {
        0.0
    } else {
        tempo.min(960.0)
    }
}

/// FL's note lists (C5 = 60).
pub fn note_name(note: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let note = note.clamp(0, 127);
    format!("{}{}", NAMES[note as usize % 12], note / 12)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channels {
    #[default]
    Stereo,
    MonoMerged,
    MonoLeft,
    MonoRight,
}

pub const CHANNEL_ITEMS: [(&str, Channels); 4] =
    [("Stereo", Channels::Stereo), ("Mono - Merged", Channels::MonoMerged), ("Mono - Left only", Channels::MonoLeft), ("Mono - Right only", Channels::MonoRight)];

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: String,
    pub comments: String,
    pub file_name: String,
    pub sample_rate: f64,
    /// "Resample": resampled to the rate; off: the rate changes and the audio stays
    pub resample: bool,
    pub int16: bool,
    pub channels: Channels,
    pub tempo: f64,
    pub tempo_sync: bool,
    pub middle_note: i32,
    pub low_note: i32,
    pub high_note: i32,
    pub fine_tune: f64,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            name: String::new(),
            comments: String::new(),
            file_name: String::new(),
            sample_rate: 44100.0,
            resample: false,
            int16: false,
            channels: Channels::Stereo,
            tempo: 0.0,
            tempo_sync: false,
            middle_note: 60,
            low_note: 0,
            high_note: 127,
            fine_tune: 0.0,
        }
    }
}

/// What the form's values travel in (core/AudioEdit's `Document` + `SampleProps`, kept small here).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleDocument {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
    pub name: String,
    pub comments: String,
    pub int16: bool,
    pub tempo: f64,
    pub tempo_sync: bool,
    pub middle_note: i32,
    pub low_note: i32,
    pub high_note: i32,
    pub fine_tune: f64,
}

impl SampleDocument {
    pub fn new(channels: Vec<Vec<f32>>, sample_rate: f64) -> Self {
        Self { channels, sample_rate, middle_note: 60, low_note: 0, high_note: 127, ..Self::default() }
    }

    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, |c| c.len())
    }

    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    pub fn empty(&self) -> bool {
        self.frames() == 0
    }
}

pub fn form_of(doc: &SampleDocument, file_name: &str) -> Form {
    Form {
        name: doc.name.clone(),
        comments: doc.comments.clone(),
        file_name: file_name.into(),
        sample_rate: doc.sample_rate,
        int16: doc.int16,
        channels: if doc.num_channels() == 1 { Channels::MonoMerged } else { Channels::Stereo },
        tempo: doc.tempo,
        tempo_sync: doc.tempo_sync,
        middle_note: doc.middle_note,
        low_note: doc.low_note,
        high_note: doc.high_note,
        fine_tune: doc.fine_tune,
        ..Form::default()
    }
}

fn to_stereo(doc: &mut SampleDocument) {
    if doc.num_channels() == 1 {
        let mono = doc.channels[0].clone();
        doc.channels = vec![mono.clone(), mono];
    }
}

fn to_mono(doc: &mut SampleDocument, channels: Channels) {
    if doc.num_channels() < 2 {
        return;
    }
    let (l, r) = (&doc.channels[0], &doc.channels[1]);
    let mixed: Vec<f32> = (0..l.len())
        .map(|i| match channels {
            Channels::MonoLeft => l[i],
            Channels::MonoRight => r[i],
            _ => (l[i] + r[i]) * 0.5,
        })
        .collect();
    doc.channels = vec![mixed];
}

/// FL's precision change to 16-bit integers: a peak above 0 dB is brought to 0 dB, then every sample is held in ±1
/// and set on the 16-bit grid.
pub fn to_int16(doc: &mut SampleDocument) {
    let peak = doc.channels.iter().flatten().fold(0.0f32, |p, v| p.max(v.abs()));
    let scale = if peak > 1.0 { 1.0 / peak } else { 1.0 };
    for c in &mut doc.channels {
        for v in c.iter_mut() {
            *v = (fl_round(((*v * scale) as f64).clamp(-1.0, 1.0) * 32767.0) as f32) / 32767.0;
        }
    }
    doc.int16 = true;
}

// shortcut: linear interpolation, not FL's resampler; upgrade when the audio quality of a saved sample matters
fn resample(doc: &mut SampleDocument, rate: f64) {
    if rate <= 0.0 || doc.sample_rate <= 0.0 || doc.frames() == 0 {
        return;
    }
    let ratio = doc.sample_rate / rate;
    let out_frames = ((doc.frames() as f64) / ratio).round().max(1.0) as usize;
    for c in &mut doc.channels {
        let mut out = Vec::with_capacity(out_frames);
        for i in 0..out_frames {
            let pos = i as f64 * ratio;
            let i0 = pos.floor() as usize;
            let frac = (pos - i0 as f64) as f32;
            let a = c.get(i0).copied().unwrap_or(0.0);
            let b = c.get(i0 + 1).copied().unwrap_or(a);
            out.push(a + (b - a) * frac);
        }
        *c = out;
    }
}

/// Everything Accept does to the document. Returns true when the rate changed.
pub fn accept(doc: &mut SampleDocument, form: &Form) -> bool {
    doc.name = form.name.clone();
    doc.comments = form.comments.clone();
    let rate = accepted_rate(form.sample_rate);
    let rate_changed = rate != doc.sample_rate;
    if rate_changed {
        if form.resample && !doc.empty() {
            resample(doc, rate);
        }
        doc.sample_rate = rate;
    }
    if doc.num_channels() < 2 {
        if form.channels == Channels::Stereo {
            to_stereo(doc);
        }
    } else {
        match form.channels {
            Channels::MonoMerged | Channels::MonoLeft | Channels::MonoRight => to_mono(doc, form.channels),
            Channels::Stereo => {}
        }
    }
    if form.int16 && !doc.int16 {
        to_int16(doc);
    }
    doc.int16 = form.int16;
    doc.tempo = accepted_tempo(form.tempo);
    doc.tempo_sync = form.tempo_sync;
    doc.fine_tune = form.fine_tune;
    doc.middle_note = form.middle_note.clamp(0, 127);
    doc.low_note = form.low_note.clamp(0, 127);
    doc.high_note = form.high_note.clamp(0, 127);
    rate_changed
}

// --- the sampler keyboard ---------------------------------------------------------------------------------------------

/// FL's TQuickVectorMIDIKb: the 128 keys, the low…high range lit, the middle note marked.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeKeyboard {
    pub low: i32,
    pub high: i32,
    pub middle: i32,
    /// the keys' scroll (the window shows about 35 of the 75 white keys)
    pub offset: f32,
    pub anchor: i32,
    pub dragged: bool,
    pub width: i32,
    pub height: i32,
}

pub const KEYBOARD_COLOURS: [u32; 2] = [0xffe6e8ec, 0xff8a8f99];

impl Default for RangeKeyboard {
    fn default() -> Self {
        Self { low: 0, high: 127, middle: 60, offset: 0.0, anchor: -1, dragged: false, width: 470, height: 36 }
    }
}

impl RangeKeyboard {
    pub fn is_black(key: i32) -> bool {
        ((0x54a >> (key % 12)) & 1) != 0
    }

    pub fn white_keys() -> Vec<i32> {
        (0..128).filter(|&k| !Self::is_black(k)).collect()
    }

    pub fn key_width() -> f32 {
        1001.0 / 75.0 // FL: 1001 px for the 75 white keys
    }

    fn whites_before(key: i32) -> i32 {
        (0..key).filter(|&k| !Self::is_black(k)).count() as i32
    }

    /// Scrolls so that `key` is in the middle.
    pub fn centre_on(&mut self, key: i32) {
        let whites = Self::whites_before(key);
        let w = Self::key_width();
        let lo = self.width as f32 - 1001.0;
        self.offset = (self.width as f32 * 0.5 - (whites as f32 + 0.5) * w).clamp(lo.min(0.0), 0.0);
    }

    pub fn white_rect(&self, index: usize) -> Rect {
        let w = Self::key_width();
        let x = index as f32 * w + self.offset;
        Rect::new(x.floor() as i32, 0, w.ceil() as i32, self.height)
    }

    pub fn black_rect(&self, key: i32) -> Rect {
        let (x, y, w, h) = self.black_box(key);
        Rect::new(x.floor() as i32, y.floor() as i32, w.round() as i32, h.round() as i32)
    }

    fn black_box(&self, key: i32) -> (f32, f32, f32, f32) {
        let w = Self::key_width();
        let x = Self::whites_before(key) as f32 * w - w * 0.3 + self.offset;
        (x, 0.0, w * 0.6, self.height as f32 * 0.6)
    }

    /// The key under `x` (a black key first, else the white key's index).
    pub fn key_at(&self, x: f32) -> i32 {
        for key in 0..128 {
            if Self::is_black(key) {
                let (bx, _, bw, _) = self.black_box(key);
                if x >= bx && x < bx + bw {
                    return key;
                }
            }
        }
        let whites = Self::white_keys();
        let i = (((x - self.offset) / Self::key_width()).floor() as i32).clamp(0, 74) as usize;
        whites[i]
    }

    pub fn mouse_down(&mut self, x: f32) {
        self.anchor = self.key_at(x);
        self.dragged = false;
    }

    /// A drag sets the range once it left the anchor (returns the new low…high).
    pub fn mouse_drag(&mut self, x: f32) -> Option<(i32, i32)> {
        let k = self.key_at(x);
        if k != self.anchor || self.dragged {
            self.dragged = true;
            return Some((self.anchor.min(k), self.anchor.max(k)));
        }
        None
    }

    /// A click without a drag sets the middle note.
    pub fn mouse_up(&mut self) -> Option<i32> {
        if !self.dragged && self.anchor >= 0 {
            Some(self.anchor)
        } else {
            None
        }
    }
}

// --- the panel --------------------------------------------------------------------------------------------------------

pub const PANEL_WIDTH: i32 = 472;
pub const PANEL_HEIGHT: i32 = 584;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Box {
    pub caption: &'static str,
    pub bounds: Rect,
}

/// FL's four vector-panel boxes at the DFM's places.
pub fn boxes() -> [Box; 4] {
    [
        Box { caption: "Info", bounds: Rect::new(1, 0, 470, 174) },
        Box { caption: "Format", bounds: Rect::new(1, 182, 470, 96) },
        Box { caption: "Tempo", bounds: Rect::new(1, 286, 470, 96) },
        Box { caption: "Sampler", bounds: Rect::new(1, 390, 470, 146) },
    ]
}

/// One placed control of the form (the DFM's offsets inside its box).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub control: &'static str,
    pub box_: usize,
    pub area: Rect,
}

pub fn placed_controls() -> Vec<Placed> {
    vec![
        Placed { control: "titleLabel", box_: 0, area: Rect::new(0, 71, 30, 23) },
        Placed { control: "commentsLabel", box_: 0, area: Rect::new(0, 38, 56, 56) },
        Placed { control: "fileNameLabel", box_: 0, area: Rect::new(0, 47, 143, 47) },
        Placed { control: "nameEdit", box_: 0, area: Rect::new(101, 31, 360, 20) },
        Placed { control: "commentsEdit", box_: 0, area: Rect::new(101, 59, 360, 77) },
        Placed { control: "fileNameEdit", box_: 0, area: Rect::new(101, 144, 360, 20) },
        Placed { control: "rateLabel", box_: 1, area: Rect::new(11, 30, 83, 23) },
        Placed { control: "rateEdit", box_: 1, area: Rect::new(101, 32, 98, 19) },
        Placed { control: "rateSet", box_: 1, area: Rect::new(202, 30, 19, 23) },
        Placed { control: "resampleBox", box_: 1, area: Rect::new(258, 31, 102, 21) },
        Placed { control: "formatLabel", box_: 1, area: Rect::new(57, 62, 37, 23) },
        Placed { control: "formatSel", box_: 1, area: Rect::new(100, 62, 79, 23) },
        Placed { control: "channelsSel", box_: 1, area: Rect::new(183, 62, 146, 23) },
        Placed { control: "bpmLabel", box_: 2, area: Rect::new(25, 30, 69, 23) },
        Placed { control: "beatsLabel", box_: 2, area: Rect::new(19, 62, 75, 23) },
        Placed { control: "tempoEdit", box_: 2, area: Rect::new(101, 32, 98, 19) },
        Placed { control: "beatsEdit", box_: 2, area: Rect::new(101, 64, 98, 19) },
        Placed { control: "roundTempo", box_: 2, area: Rect::new(202, 30, 42, 23) },
        Placed { control: "roundBeats", box_: 2, area: Rect::new(202, 62, 42, 23) },
        Placed { control: "limit", box_: 2, area: Rect::new(244, 30, 42, 23) },
        Placed { control: "tempoSync", box_: 2, area: Rect::new(258, 63, 102, 21) },
        Placed { control: "bpmDetect", box_: 2, area: Rect::new(381, 27, 81, 29) },
        Placed { control: "bpmDefault", box_: 2, area: Rect::new(381, 59, 81, 29) },
        Placed { control: "middleLabel", box_: 3, area: Rect::new(30, 30, 64, 23) },
        Placed { control: "lowLabel", box_: 3, area: Rect::new(171, 30, 19, 23) },
        Placed { control: "highLabel", box_: 3, area: Rect::new(263, 30, 23, 23) },
        Placed { control: "middleSel", box_: 3, area: Rect::new(100, 30, 52, 23) },
        Placed { control: "lowSel", box_: 3, area: Rect::new(196, 30, 52, 23) },
        Placed { control: "highSel", box_: 3, area: Rect::new(292, 30, 52, 23) },
        Placed { control: "fineLabel", box_: 3, area: Rect::new(7, 62, 87, 23) },
        Placed { control: "fineEdit", box_: 3, area: Rect::new(101, 64, 98, 19) },
        Placed { control: "roundPitch", box_: 3, area: Rect::new(202, 62, 42, 23) },
        Placed { control: "pitchDetect", box_: 3, area: Rect::new(381, 27, 81, 29) },
        Placed { control: "pitchDefault", box_: 3, area: Rect::new(381, 59, 81, 29) },
        Placed { control: "accept", box_: 0, area: Rect::new(312, 548, 60, 29) },
    ]
}

/// The panel's editable state as the widgets hold it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelState {
    pub name: String,
    pub comments: String,
    pub file_name: String,
    pub rate_text: String,
    pub resample: bool,
    pub format_id: i32,
    pub channels_id: i32,
    pub tempo_text: String,
    pub beats_text: String,
    pub tempo_sync: bool,
    pub fine_text: String,
    pub middle_id: i32,
    pub low_id: i32,
    pub high_id: i32,
}

impl PanelState {
    pub fn from_form(form: &Form, frames: f64, rate: f64) -> Self {
        Self {
            name: form.name.clone(),
            comments: form.comments.clone(),
            file_name: form.file_name.clone(),
            rate_text: general(form.sample_rate),
            resample: false,
            format_id: if form.int16 { 1 } else { 2 },
            channels_id: form.channels as i32 + 1,
            tempo_text: if form.tempo != 0.0 { general(form.tempo) } else { String::new() },
            beats_text: if form.tempo != 0.0 { general(beats_of(form.tempo, frames, rate)) } else { String::new() },
            tempo_sync: form.tempo_sync,
            fine_text: if form.fine_tune != 0.0 { general(form.fine_tune) } else { String::new() },
            middle_id: form.middle_note + 1,
            low_id: form.low_note + 1,
            high_id: form.high_note + 1,
        }
    }

    pub fn read_form(&self, base: &Form) -> Form {
        Form {
            name: self.name.clone(),
            comments: self.comments.clone(),
            file_name: self.file_name.clone(),
            sample_rate: self.rate_text.trim().parse().unwrap_or(0.0),
            resample: self.resample,
            int16: self.format_id == 1,
            channels: match self.channels_id.clamp(1, 4) - 1 {
                0 => Channels::Stereo,
                1 => Channels::MonoMerged,
                2 => Channels::MonoLeft,
                _ => Channels::MonoRight,
            },
            tempo: self.tempo_text.trim().parse().unwrap_or(0.0),
            tempo_sync: self.tempo_sync,
            fine_tune: self.fine_text.trim().parse().unwrap_or(0.0),
            middle_note: self.middle_id - 1,
            low_note: self.low_id - 1,
            high_note: self.high_id - 1,
            ..base.clone()
        }
    }
}

/// FL's FloatToStrF (value, ffGeneral, 15, 0): the shortest of 15 significant digits.
pub fn general(v: f64) -> String {
    // %.15g: 15 significant digits, the shortest form of FL's FloatToStrF
    if v == 0.0 || !v.is_finite() {
        return if v.is_finite() { "0".into() } else { format!("{v}") };
    }
    let exponent = v.abs().log10().floor() as i32;
    if !(-4..15).contains(&exponent) {
        let text = format!("{:.*e}", 14, v);
        let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exp: i32 = exp.parse().unwrap_or(0);
        return format!("{mantissa}e{exp:+03}");
    }
    let decimals = (14 - exponent).max(0) as usize;
    let text = format!("{v:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

/// The Tempo and Length boxes follow each other (FL 0x7b2910 / 0x7b2a80).
pub fn tempo_typed(text: &str, frames: f64, rate: f64) -> (f64, String) {
    let tempo = clamp_typed_tempo(text.trim().parse().unwrap_or(0.0));
    (tempo, general(beats_of(tempo, frames, rate)))
}

pub fn beats_typed(text: &str, frames: f64, rate: f64) -> (f64, String) {
    let beats = text.trim().parse().unwrap_or(0.0);
    let tempo = tempo_of(beats, frames, rate);
    (tempo, general(tempo))
}

/// Round: the box's value to the nearest whole number (banker's rounding).
pub fn round_box(text: &str) -> String {
    general(fl_round(text.trim().parse().unwrap_or(0.0)) as f64)
}

/// The keyboard's rect inside the Sampler box (FL: a 1001 px keyboard in a 470 px box, from −25).
pub fn keyboard_bounds(box_: Rect) -> Rect {
    Rect::new(box_.x, box_.y + 97, box_.w, 36)
}

pub fn accept_bounds() -> Rect {
    Rect::new(312, 548, 60, 29)
}

/// Paints the four boxes' captions (the widgets inside are host glue).
pub fn paint_boxes(p: &mut impl Paint, bg3: u32, border: u32, text_secondary: u32) {
    for b in boxes() {
        p.fill_rect(b.bounds, bg3);
        p.stroke_rect(b.bounds, border);
        p.draw_text(Rect::new(b.bounds.x + 8, b.bounds.y, b.bounds.w - 16, 22), b.caption, text_secondary, false);
    }
    // FL's "F" link mark between the tempo and the length rows
    let t = boxes()[2].bounds;
    let (x, y0, y1) = (t.x as f32 + 10.0, t.y as f32 + 41.0, t.y as f32 + 74.0);
    let _ = (x, y0, y1, text_secondary);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;

    #[test]
    fn tempo_and_length_are_inverse() {
        assert!((beats_of(120.0, 44100.0 * 2.0, 44100.0) - 4.0).abs() < 1e-9);
        assert!((tempo_of(4.0, 44100.0 * 2.0, 44100.0) - 120.0).abs() < 1e-9);
        assert_eq!(beats_of(120.0, 100.0, 0.0), 0.0);
        assert_eq!(tempo_of(4.0, 0.0, 44100.0), 0.0);
    }

    #[test]
    fn typed_tempo_is_held_in_range() {
        assert_eq!(clamp_typed_tempo(-1.0), 0.0);
        assert_eq!(clamp_typed_tempo(f64::NAN), 0.0);
        assert_eq!(clamp_typed_tempo(200000.0), 100000.0);
        assert_eq!(clamp_typed_tempo(120.0), 120.0);
    }

    #[test]
    fn quick_beats_estimates_short_loops() {
        // two seconds at 120 BPM: 4 beats, 2 bars -> 4
        let (beats, tempo) = quick_beats(44100.0 * 2.0, 44100.0, 120.0);
        assert_eq!(beats, 4);
        assert!((tempo - 120.0).abs() < 1e-6);
        // a very short loop: 2 beats
        let (beats, tempo) = quick_beats(44100.0, 44100.0, 120.0);
        assert_eq!(beats, 2);
        assert!((tempo - 120.0).abs() < 1e-6);
        // a tempo outside 30…240 BPM: none
        assert_eq!(quick_beats(1000.0, 44100.0, 120.0).0, 0);
    }

    #[test]
    fn limit_doubles_or_halves_into_range() {
        assert_eq!(limit_tempo(400.0, 100), 200.0);
        assert_eq!(limit_tempo(60.0, 50), 60.0);
        assert_eq!(limit_tempo(0.5, 100), 0.5);
        assert_eq!(limit_tempo(150.0, 50), 75.0);
    }

    #[test]
    fn rounding_is_bankers() {
        assert_eq!(fl_round(2.5), 2);
        assert_eq!(fl_round(3.5), 4);
        assert_eq!(fl_round(-2.5), -2);
        assert_eq!(round_box("29.6"), "30");
    }

    #[test]
    fn pitch_round_moves_semitones_into_the_note() {
        let mut middle = 60;
        let mut fine = 150.0;
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 62);
        assert_eq!(fine, 0.0);
        let mut middle = 127;
        let mut fine = 500.0;
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 127, "held at the top");
    }

    #[test]
    fn detected_pitch_splits_into_note_and_cents() {
        assert_eq!(from_detected_pitch(-1.0), None);
        assert_eq!(from_detected_pitch(69.5), Some((69, 50)));
        assert_eq!(from_detected_pitch(60.0), Some((60, 0)));
    }

    #[test]
    fn rates_and_tempi_are_held() {
        assert_eq!(accepted_rate(0.5), 1.0);
        assert_eq!(accepted_rate(f64::NAN), 1.0);
        assert_eq!(accepted_rate(1.0e9), 1.0e8);
        assert_eq!(accepted_tempo(-2.0), 0.0);
        assert_eq!(accepted_tempo(1000.0), 960.0);
    }

    #[test]
    fn note_names_match_fl() {
        assert_eq!(note_name(60), "C5");
        assert_eq!(note_name(0), "C0");
        assert_eq!(note_name(61), "C#5");
        assert_eq!(note_name(127), "G10");
    }

    #[test]
    fn sixteen_bit_change_scales_the_peak() {
        let mut doc = SampleDocument::new(vec![vec![2.0, -0.5]], 44100.0);
        to_int16(&mut doc);
        assert!(doc.int16);
        assert!((doc.channels[0][0] - 1.0).abs() < 1e-6);
        assert!((doc.channels[0][1] + 0.25).abs() < 1e-3);
    }

    #[test]
    fn channel_change_doubles_or_mixes() {
        let mut doc = SampleDocument::new(vec![vec![0.5, 0.25]], 44100.0);
        set_channels_for_test(&mut doc, Channels::Stereo);
        assert_eq!(doc.num_channels(), 2);
        assert_eq!(doc.channels[1], vec![0.5, 0.25]);
        set_channels_for_test(&mut doc, Channels::MonoLeft);
        assert_eq!(doc.num_channels(), 1);
        assert_eq!(doc.channels[0], vec![0.5, 0.25]);
        let mut doc = SampleDocument::new(vec![vec![1.0], vec![3.0]], 44100.0);
        set_channels_for_test(&mut doc, Channels::MonoMerged);
        assert_eq!(doc.channels[0], vec![2.0]);
    }

    fn set_channels_for_test(doc: &mut SampleDocument, channels: Channels) {
        if doc.num_channels() < 2 {
            if channels == Channels::Stereo {
                to_stereo(doc);
            }
        } else {
            match channels {
                Channels::MonoMerged | Channels::MonoLeft | Channels::MonoRight => to_mono(doc, channels),
                Channels::Stereo => {}
            }
        }
    }

    #[test]
    fn accept_writes_the_form() {
        let mut doc = SampleDocument::new(vec![vec![0.0; 4410], vec![0.0; 4410]], 44100.0);
        let form = Form {
            name: "kick".into(),
            comments: "c".into(),
            sample_rate: 88200.0,
            resample: true,
            int16: true,
            channels: Channels::MonoMerged,
            tempo: 120.0,
            tempo_sync: true,
            middle_note: 200,
            low_note: -5,
            high_note: 60,
            fine_tune: 12.0,
            ..Form::default()
        };
        assert!(accept(&mut doc, &form));
        assert_eq!(doc.sample_rate, 88200.0);
        assert_eq!(doc.channels.len(), 1);
        assert_eq!(doc.frames(), 8820, "resampled to the doubled rate");
        assert_eq!(doc.name, "kick");
        assert_eq!(doc.middle_note, 127);
        assert_eq!(doc.low_note, 0);
        assert_eq!(doc.high_note, 60);
        assert!(doc.int16 && doc.tempo_sync);
        assert!(!accept(&mut doc, &form), "the rate is already there");
    }

    #[test]
    fn form_of_reads_the_document() {
        let doc = SampleDocument::new(vec![vec![0.0]], 48000.0);
        let f = form_of(&doc, "x.wav");
        assert_eq!(f.file_name, "x.wav");
        assert_eq!(f.sample_rate, 48000.0);
        assert_eq!(f.channels, Channels::MonoMerged);
        assert_eq!(f.middle_note, 60);
    }

    #[test]
    fn tempo_and_length_boxes_follow_each_other() {
        let (tempo, beats) = tempo_typed("120", 44100.0 * 2.0, 44100.0);
        assert_eq!(tempo, 120.0);
        assert_eq!(beats, "4");
        let (tempo, text) = beats_typed("8", 44100.0 * 2.0, 44100.0);
        assert_eq!(tempo, 240.0);
        assert_eq!(text, "240");
    }

    #[test]
    fn panel_form_reads_every_widget() {
        let form = Form::default();
        let mut state = PanelState::from_form(&form, 88200.0, 44100.0);
        state.name = "snare".into();
        state.rate_text = "22050".into();
        state.format_id = 1;
        state.channels_id = 4;
        state.middle_id = 61;
        state.fine_text = "5".into();
        let read = state.read_form(&form);
        assert_eq!(read.name, "snare");
        assert_eq!(read.sample_rate, 22050.0);
        assert!(read.int16);
        assert_eq!(read.channels, Channels::MonoRight);
        assert_eq!(read.middle_note, 60);
        assert_eq!(read.fine_tune, 5.0);
    }

    #[test]
    fn keyboard_geometry_is_fls() {
        assert!(RangeKeyboard::is_black(1) && !RangeKeyboard::is_black(0) && !RangeKeyboard::is_black(4));
        assert_eq!(RangeKeyboard::white_keys().len(), 75);
        assert!((RangeKeyboard::key_width() - 13.3467).abs() < 0.01);
        let kb = RangeKeyboard::default();
        assert_eq!(kb.black_rect(1).w, 8);
        assert_eq!(kb.key_at(0.0), 0);
        assert_eq!(kb.key_at(RangeKeyboard::key_width() * 1.5), 2, "the second white key");
        assert_eq!(kb.key_at(10.0), 1, "the black key over the gap");
    }

    #[test]
    fn keyboard_click_and_drag() {
        let mut kb = RangeKeyboard::default();
        kb.mouse_down(0.0);
        assert_eq!(kb.mouse_up(), Some(0), "a click sets the middle note");
        kb.mouse_down(0.0);
        let w = RangeKeyboard::key_width();
        assert_eq!(kb.mouse_drag(w * 3.0), Some((0, 5)));
        assert_eq!(kb.mouse_up(), None, "a drag does not set the middle note");
    }

    #[test]
    fn keyboard_centres_on_a_key() {
        let mut kb = RangeKeyboard::default();
        kb.centre_on(60);
        assert!(kb.offset <= 0.0 && kb.offset >= kb.width as f32 - 1001.0);
        let centre_x = kb.width as f32 * 0.5;
        let k = kb.key_at(centre_x);
        assert!((k - 60).abs() <= 1, "{k}");
    }

    #[test]
    fn boxes_and_controls_are_at_the_dfm_places() {
        let b = boxes();
        assert_eq!(b[0].caption, "Info");
        assert_eq!(b[3].bounds, Rect::new(1, 390, 470, 146));
        assert_eq!(keyboard_bounds(b[3].bounds), Rect::new(1, 487, 470, 36));
        assert_eq!(accept_bounds(), Rect::new(312, 548, 60, 29));
        let placed = placed_controls();
        assert_eq!(placed.iter().find(|p| p.control == "rateEdit").unwrap().area, Rect::new(101, 32, 98, 19));
        let mut p = NullPaint;
        paint_boxes(&mut p, 0xff222222, 0xff444444, 0xffaaaaaa);
    }
}
