//! Edison's audio scripts: the host API a script sees (`enveditor`) over the audio editor's document, and the
//! script form with its remembered values.
//!
//! Port of the non-Python parts of `src/core/EdisonScript.h` / `.cpp` and `src/core/ScriptDialog.h` / `.cpp`. The
//! Python VM that runs the script text, and the `enveditor` module built around these calls, are host glue: this
//! crate ports what those calls do to the document, plus the form types, the form memory and the script text
//! normalisation. Positions are frames, both ends included (FL's convention).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use lynx_engine::audio_edit as ae;

// --- the form ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ControlType {
    /// AddInput: a number (0..1 by default).
    #[default]
    Value,
    /// AddInputKnob: a float in min..max.
    Knob,
    KnobInt,
    /// AddInputCombo: the option's index.
    Combo,
    Checkbox,
    Text,
    /// AddInputSurface (a Control Surface preset): not available in LYNX, shown as a note.
    Surface,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Control {
    pub r#type: ControlType,
    /// "Group: Label" inside a group.
    pub name: String,
    pub hint: String,
    pub value: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub options: Vec<String>,
    pub text: String,
}

impl Control {
    /// The value the script gets back, typed as the control returns it.
    pub fn answer(&self) -> ControlAnswer {
        match self.r#type {
            ControlType::KnobInt | ControlType::Combo => ControlAnswer::Int(self.value.round() as i64),
            ControlType::Checkbox => ControlAnswer::Bool(self.value >= 0.5),
            ControlType::Text => ControlAnswer::Text(self.text.clone()),
            _ => ControlAnswer::Float(self.value),
        }
    }
}

/// A control's value as the script reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlAnswer {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub title: String,
    pub description: String,
    pub controls: Vec<Control>,
    /// ScriptDialog.restoreFormValues: the last run's values come back.
    pub restore_values: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            controls: Vec::new(),
            restore_values: true,
        }
    }
}

fn memory() -> &'static Mutex<HashMap<String, Form>> {
    static MEMORY: OnceLock<Mutex<HashMap<String, Form>>> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The error text of a run that stopped for a form.
pub const NEEDS_FORM_TEXT: &str = "__lynx_needs_form__";

pub fn is_needs_form(error: &str) -> bool {
    error.contains(NEEDS_FORM_TEXT)
}

/// Keeps a form's values for its script (after the user confirms).
pub fn remember(script_key: &str, form: &Form) {
    memory()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(format!("{script_key}\n{}", form.title), form.clone());
}

/// Brings back the last values of the form's controls (nothing when the form asked not to restore).
pub fn restore(script_key: &str, form: &mut Form) {
    if !form.restore_values {
        return;
    }
    let mem = memory().lock().unwrap_or_else(|e| e.into_inner());
    let Some(old) = mem.get(&format!("{script_key}\n{}", form.title)) else {
        return;
    };
    for c in &mut form.controls {
        for o in &old.controls {
            if o.name == c.name && o.r#type == c.r#type {
                c.value = o.value.clamp(c.minimum.min(c.maximum), c.minimum.max(c.maximum));
                if c.r#type == ControlType::Value || c.r#type == ControlType::Text {
                    c.value = o.value;
                    c.text = o.text.clone();
                }
            }
        }
    }
}

/// The script's text as LYNX's Python takes it: line ends, no BOM, adjacent string literals joined.
pub fn normalized(source: &str) -> String {
    let mut s = String::with_capacity(source.len() + 1);
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
                continue;
            }
            s.push('\n');
        } else {
            s.push(bytes[i] as char);
        }
        i += 1;
    }
    if s.starts_with('\u{feff}') {
        s.drain(..'\u{feff}'.len_utf8());
    }
    s.push('\n');
    join_adjacent_strings(&s)
}

// Python joins adjacent string literals ('doesn''t' is "doesnt"); pocketpy does not, so plain literals next to each
// other on one line become one before the script runs.
fn join_adjacent_strings(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let c = b[i];
        if c == b'#' {
            // a comment, to the end of the line
            let end = b[i..].iter().position(|x| *x == b'\n').map_or(b.len(), |e| i + e);
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        if c != b'\'' && c != b'"' {
            out.push(c as char);
            i += 1;
            continue;
        }
        let prefixed = i > 0 && is_ident(b[i - 1]);
        let triple = [c, c, c];
        if b[i..].starts_with(&triple) {
            // a triple-quoted string: copied as it is
            let end = find_from(b, &triple, i + 3).map_or(b.len(), |e| e + 3);
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        // a one-line string
        let mut j = i + 1;
        while j < b.len() && b[j] != c && b[j] != b'\n' {
            j += if b[j] == b'\\' { 2 } else { 1 };
        }
        if j >= b.len() || b[j] != c {
            out.push_str(&s[i..j.min(b.len())]);
            i = j.min(b.len());
            continue;
        }
        out.push_str(&s[i..j]); // (the closing quote is written below, unless the next literal joins this one)
        i = j + 1;
        loop {
            let mut k = i;
            while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                k += 1;
            }
            if prefixed || k >= b.len() || (b[k] != b'\'' && b[k] != b'"') || b[k..].starts_with(&[b[k], b[k], b[k]]) {
                break;
            }
            let q = b[k];
            let mut m = k + 1;
            while m < b.len() && b[m] != q && b[m] != b'\n' {
                m += if b[m] == b'\\' { 2 } else { 1 };
            }
            if m >= b.len() || b[m] != q {
                break;
            }
            // its text inside this literal's quotes (an unescaped quote of ours gets a backslash)
            let mut x = k + 1;
            while x < m {
                if b[x] == b'\\' {
                    out.push_str(&s[x..(x + 2).min(m)]);
                    x += 2;
                    continue;
                }
                if b[x] == c {
                    out.push('\\');
                }
                out.push(b[x] as char);
                x += 1;
            }
            i = m + 1;
        }
        out.push(c as char);
    }
    out
}

fn find_from(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

// --- the host API over a document ---

/// A document the script works on: the editor's (id 0) and the script's own temporary samples (id 1…).
#[derive(Clone)]
pub struct ScriptSamples {
    pub editor: ae::Document,
    pub temps: Vec<ae::Document>,
    pub selection: ae::Range,
    random: u64,
}

/// A region field, as `Region.Name` / `SampleStart` / …
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionField {
    Name,
    Info,
    Start,
    End,
    Time,
    KeyNum,
}

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionValue {
    Text(String),
    Int(i64),
    Float(f64),
}

/// FL: a region whose end lies past the sample is a marker.
const MARKER_END: i64 = 0x7fffffff;

impl ScriptSamples {
    pub fn new(editor: ae::Document, selection: ae::Range) -> Self {
        let mut s = Self { editor, temps: Vec::new(), selection, random: 0x5eed };
        if s.editor.audio.channels.is_empty() {
            s.editor.audio.channels.resize(2, Vec::new());
        }
        s
    }

    pub fn doc(&self, id: i64) -> Result<&ae::Document, String> {
        if id == 0 {
            Ok(&self.editor)
        } else if id > 0 && id as usize <= self.temps.len() {
            Ok(&self.temps[id as usize - 1])
        } else {
            Err("RuntimeError: this Sample is not available".into())
        }
    }

    pub fn doc_mut(&mut self, id: i64) -> Result<&mut ae::Document, String> {
        if id == 0 {
            Ok(&mut self.editor)
        } else if id > 0 && id as usize <= self.temps.len() {
            Ok(&mut self.temps[id as usize - 1])
        } else {
            Err("RuntimeError: this Sample is not available".into())
        }
    }

    /// `Sample()`: a new empty temporary sample at the editor's rate.
    pub fn new_sample(&mut self) -> i64 {
        let rate = if self.editor.audio.sample_rate > 0.0 { self.editor.audio.sample_rate } else { 44100.0 };
        self.temps.push(ae::Document { audio: ae::silence(2, rate, 0), ..ae::Document::new() });
        self.temps.len() as i64
    }

    pub fn length(&self, id: i64) -> Result<i64, String> {
        Ok(self.doc(id)?.audio.frames())
    }

    pub fn set_length(&mut self, id: i64, n: i64) -> Result<(), String> {
        let d = self.doc_mut(id)?;
        ensure_channels(d);
        let n = n.clamp(0, 1 << 31);
        for c in &mut d.audio.channels {
            c.resize(n as usize, 0.0);
        }
        d.markers.retain(|m| m.start < n);
        for m in &mut d.markers {
            m.end = m.end.min(n);
        }
        Ok(())
    }

    pub fn channels(&self, id: i64) -> Result<i64, String> {
        Ok(self.doc(id)?.audio.num_channels().max(1) as i64)
    }

    pub fn set_channels(&mut self, id: i64, n: i64) -> Result<(), String> {
        set_channels(self.doc_mut(id)?, n as i32);
        Ok(())
    }

    pub fn sample_rate(&self, id: i64) -> Result<i64, String> {
        Ok(self.doc(id)?.audio.sample_rate.round() as i64)
    }

    pub fn set_sample_rate(&mut self, id: i64, r: i64) -> Result<(), String> {
        // the scripts lower the rate to reduce it and NormalizeFormat back: the audio is converted (resampled)
        set_rate(self.doc_mut(id)?, r.clamp(1000, 768000) as f64);
        Ok(())
    }

    pub fn get_sample(&self, id: i64, pos: i64, ch: i64) -> Result<f64, String> {
        let d = self.doc(id)?;
        if d.audio.channels.is_empty() || pos < 0 || pos >= d.audio.frames() {
            return Ok(0.0);
        }
        let c = ch.clamp(0, d.audio.num_channels() as i64 - 1) as usize;
        Ok(d.audio.channels[c][pos as usize] as f64)
    }

    pub fn set_sample(&mut self, id: i64, pos: i64, ch: i64, v: f64) -> Result<(), String> {
        let d = self.doc_mut(id)?;
        if !d.audio.channels.is_empty() && pos >= 0 && pos < d.audio.frames() && ch >= 0 && ch < d.audio.num_channels() as i64 {
            d.audio.channels[ch as usize][pos as usize] = if v.is_finite() { v as f32 } else { 0.0 };
        }
        Ok(())
    }

    /// The clipboard as a sample loads it.
    pub fn load_from_clipboard(&mut self, id: i64, clipboard: &ae::Audio) -> Result<bool, String> {
        let ok = !clipboard.channels.is_empty();
        if ok {
            let d = self.doc_mut(id)?;
            d.audio = clipboard.clone();
            d.markers.clear();
        }
        Ok(ok)
    }

    /// Loads a file through the host's loader.
    pub fn load_from_file(&mut self, id: i64, path: &str, loader: &dyn Fn(&str) -> Option<ae::Audio>) -> Result<bool, String> {
        let Some(audio) = loader(path) else { return Ok(false) };
        if audio.channels.is_empty() {
            return Ok(false);
        }
        let d = self.doc_mut(id)?;
        d.audio = audio;
        d.markers.clear();
        Ok(true)
    }

    /// `NormalizeFormat`: 1 = channels, 4 = sample rate (2, the format, is always 32-bit float here).
    pub fn normalize_format(&mut self, id: i64, source: i64, mode: i64) -> Result<(), String> {
        let src = self.doc(source)?.audio.clone();
        let d = self.doc_mut(id)?;
        if mode & 1 != 0 {
            set_channels(d, src.num_channels().max(1) as i32);
        }
        if mode & 4 != 0 {
            set_rate(d, src.sample_rate);
        }
        Ok(())
    }

    /// `ConvertToMono`: 0 merged, 1 left, 2 right.
    pub fn convert_to_mono(&mut self, id: i64, mode: i64) -> Result<(), String> {
        let d = self.doc_mut(id)?;
        if d.audio.num_channels() == 2 {
            ae::to_mono(
                d,
                match mode {
                    1 => ae::MonoSource::Left,
                    2 => ae::MonoSource::Right,
                    _ => ae::MonoSource::Merged,
                },
            );
        }
        Ok(())
    }

    /// `Editor.SelectionStartS` (which 0) / `SelectionEndS` (1), both ends included; no selection = the whole sample.
    pub fn selection(&self, which: i64) -> i64 {
        let n = self.editor.audio.frames();
        let mut r = ae::clamp(&self.editor, self.selection);
        if r.empty() {
            r = ae::Range::new(0, n);
        }
        if which == 0 { r.start } else { r.start.max(r.end - 1) }
    }

    pub fn region_count(&self, id: i64) -> Result<i64, String> {
        Ok(self.doc(id)?.markers.len() as i64)
    }

    pub fn region_get(&self, id: i64, i: i64, field: RegionField) -> Result<RegionValue, String> {
        let d = self.doc(id)?;
        if i < 0 || i as usize >= d.markers.len() {
            return Err("IndexError: region index out of range".into());
        }
        let m = &d.markers[i as usize];
        Ok(match field {
            RegionField::Name => RegionValue::Text(m.name.clone()),
            RegionField::Info => RegionValue::Text(m.info.clone()),
            RegionField::Start => RegionValue::Int(m.start),
            RegionField::End => RegionValue::Int(if m.is_region() { m.end - 1 } else { MARKER_END }),
            RegionField::Time => RegionValue::Float(m.time),
            RegionField::KeyNum => RegionValue::Int(m.key_num as i64),
        })
    }

    pub fn region_set(&mut self, id: i64, i: i64, field: RegionField, value: RegionValue) -> Result<(), String> {
        let frames = self.doc(id)?.audio.frames();
        let d = self.doc_mut(id)?;
        if i < 0 || i as usize >= d.markers.len() {
            return Err("IndexError: region index out of range".into());
        }
        let m = &mut d.markers[i as usize];
        match (field, value) {
            (RegionField::Name, RegionValue::Text(t)) => m.name = t,
            (RegionField::Info, RegionValue::Text(t)) => m.info = t,
            (RegionField::Start, RegionValue::Int(v)) => {
                let region = m.is_region();
                m.start = v.clamp(0, frames);
                m.end = if region { m.end.max(m.start + 1) } else { m.start };
            }
            (RegionField::End, RegionValue::Int(v)) => {
                // an end past the sample makes a marker; else the region ends after frame v
                m.end = if v >= frames || v < m.start { m.start } else { v + 1 };
                if v == frames - 1 && v >= m.start {
                    m.end = frames;
                }
            }
            (RegionField::Time, RegionValue::Float(f)) => m.time = f,
            (RegionField::KeyNum, RegionValue::Int(v)) => m.key_num = v as i32,
            _ => return Err("TypeError: the value's type does not fit the field".into()),
        }
        Ok(())
    }

    /// `AddRegion(name, start, end = -1)`: returns its index.
    pub fn add_region(&mut self, id: i64, name: &str, start: i64, end: i64) -> Result<i64, String> {
        let d = self.doc_mut(id)?;
        let frames = d.audio.frames();
        let mut m = ae::Marker { name: name.to_string(), start: start.clamp(0, frames), ..Default::default() };
        m.end = if end >= m.start && end < frames { end + 1 } else { m.start };
        d.markers.push(m.clone());
        ae::sort_markers(d);
        let mut index = 0;
        for (k, x) in d.markers.iter().enumerate() {
            if x.start == m.start && x.end == m.end && x.name == m.name {
                index = k as i64;
            }
        }
        Ok(index)
    }

    /// `Sample.MSToSamples(time)`: ms → frames at the sample's (rounded) rate.
    pub fn ms_to_samples(&self, id: i64, time: f64) -> Result<f64, String> {
        Ok(time * self.sample_rate(id)? as f64 / 1000.0)
    }

    /// `Sample.SamplesToMS(time)`: frames → ms.
    pub fn samples_to_ms(&self, id: i64, time: f64) -> Result<f64, String> {
        Ok(time * 1000.0 / self.sample_rate(id)? as f64)
    }

    /// `Region.Copy(source)`: every field over, through the same get/set laws.
    pub fn copy_region(&mut self, id: i64, i: i64, source_id: i64, source_i: i64) -> Result<(), String> {
        for field in [RegionField::Name, RegionField::Info, RegionField::Start, RegionField::End, RegionField::Time, RegionField::KeyNum] {
            let v = self.region_get(source_id, source_i, field)?;
            self.region_set(id, i, field, v)?;
        }
        Ok(())
    }

    pub fn delete_region(&mut self, id: i64, i: i64) -> Result<(), String> {
        let d = self.doc_mut(id)?;
        if i >= 0 && i < d.markers.len() as i64 {
            d.markers.remove(i as usize);
        }
        Ok(())
    }

    /// The `Sample` methods that run an `op` on frames `x1..x2` (both included) with up to three numeric arguments.
    pub fn op(&mut self, id: i64, op: &str, x1: i64, x2: i64, a: f64, b: f64, c: f64) -> Result<(), String> {
        let mut rng = self.random;
        let d = self.doc_mut(id)?;
        ensure_channels(d);
        let r = range_of(d, x1, x2);
        if op == "inssil" {
            if x2 >= x1 {
                ae::insert_silence(d, x1.clamp(0, d.audio.frames()), x2 - x1 + 1);
            }
            return Ok(());
        }
        if r.empty() {
            return Ok(());
        }
        match op {
            "amp" => ae::amp(d, r, a as f32, 0.0),
            "norm" => {
                let p = ae::peak(&d.audio, r);
                if p > 0.0 && a > 0.0 && !(b >= 0.5 && p <= a as f32) {
                    for ch in &mut d.audio.channels {
                        for i in r.start..r.end {
                            ch[i as usize] = (ch[i as usize] as f64 * a / p as f64) as f32;
                        }
                    }
                }
            }
            "silence" => ae::clear(d, r),
            "sine" => {
                // freq in Hz, phase in cycles, vol linear; every channel; the phase counts from x1
                let rate = if d.audio.sample_rate > 0.0 { d.audio.sample_rate } else { 44100.0 };
                for i in r.start..r.end {
                    let v = (c * (std::f64::consts::TAU * (b + a * (i - x1) as f64 / rate)).sin()) as f32;
                    for ch in &mut d.audio.channels {
                        ch[i as usize] = v;
                    }
                }
            }
            "noise" => {
                let gauss = a >= 0.5;
                for i in r.start..r.end {
                    for ch in &mut d.audio.channels {
                        ch[i as usize] = (b * noise(&mut rng, gauss)) as f32;
                    }
                }
            }
            "center" => ae::remove_dc(d, r),
            "reverse" => ae::reverse(d, r),
            "polarity" => ae::invert(d, r),
            "swap" => {
                if d.audio.num_channels() == 2 {
                    for i in r.start..r.end {
                        let v = d.audio.channels[0][i as usize];
                        d.audio.channels[0][i as usize] = d.audio.channels[1][i as usize];
                        d.audio.channels[1][i as usize] = v;
                    }
                }
            }
            "delete" => ae::erase(d, r),
            "trim" => ae::trim(d, r),
            _ => return Err("ValueError: unknown operation".into()),
        }
        self.random = rng;
        Ok(())
    }

    /// `PasteFromTo(source, x1, x2, mode)`: mode 0 inserts, 1 replaces, 2 mixes.
    pub fn paste(&mut self, id: i64, source: i64, x1: i64, x2: i64, mode: i64) -> Result<(), String> {
        let src = self.doc(source)?.audio.clone();
        let d = self.doc_mut(id)?;
        ensure_channels(d);
        // the block: the source from its start, x2 − x1 + 1 frames long (x2 = 0: the whole source), at x1
        let mut block = ae::conform(&src, d.audio.num_channels().max(1) as i32, d.audio.sample_rate);
        if x2 != 0 && x2 >= x1 {
            for c in &mut block.channels {
                c.truncate((x2 - x1 + 1) as usize);
            }
        }
        let at = x1.clamp(0, d.audio.frames());
        if block.frames() > 0 {
            match mode {
                0 => ae::insert(d, at, &block),
                1 => {
                    let end = d.audio.frames().min(at + block.frames());
                    if end > at {
                        ae::paste_replace(d, ae::Range::new(at, end), &ae::copy(&block, ae::Range::new(0, end - at)));
                    }
                }
                _ => ae::paste_mix(d, at, &block),
            }
        }
        Ok(())
    }

    // a deterministic noise source (the C++ uses mt19937; only the distribution matches here)
}

fn noise(x: &mut u64, gauss: bool) -> f64 {
    let uniform = |x: &mut u64| {
        *x ^= *x << 13;
        *x ^= *x >> 7;
        *x ^= *x << 17;
        (*x >> 11) as f64 / (1u64 << 53) as f64
    };
    let u = uniform(x);
    if !gauss {
        return u * 2.0 - 1.0;
    }
    let v = uniform(x).max(1e-12);
    (-2.0 * v.ln()).sqrt() * (std::f64::consts::TAU * u).cos()
}

// --- the run: the VM behind a trait ---

/// What the script's environment provides besides the document (all called on the script's thread).
#[derive(Default)]
pub struct Host {
    /// `LoadFromClipboard`: fills the audio; true when there was some.
    pub clipboard: Option<Box<dyn Fn(&mut ae::Audio) -> bool>>,
    /// `DeleteFromTo (..., Copy = True)`.
    pub set_clipboard: Option<Box<dyn Fn(&ae::Audio)>>,
    /// `LoadFromFile`.
    pub load_file: Option<Box<dyn Fn(&str, &mut ae::Audio) -> bool>>,
}

/// A run's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub status: Status,
    /// The form that stopped the run (NeedsForm).
    pub form: Form,
    /// Why it failed (the VM's message).
    pub error: String,
    /// `Utils.ShowMessage` texts, in order.
    pub messages: Vec<String>,
    /// `print()` output.
    pub log: String,
}

impl Default for Outcome {
    fn default() -> Self {
        Self { status: Status::Failed, form: Form::default(), error: String::new(), messages: Vec::new(), log: String::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The document holds the result.
    Done,
    /// Show the form, then run again with the answers.
    NeedsForm,
    Failed,
}

/// `NormalizeFormat` modes (`NF_NumChannels` / `NF_Format` / `NF_Samplerate` / `NF_All` in the reference).
pub const NF_NUM_CHANNELS: i64 = 1;
pub const NF_FORMAT: i64 = 2;
pub const NF_SAMPLERATE: i64 = 4;
pub const NF_ALL: i64 = 7;

/// A value crossing the host API (`_lynxedison` ↔ the VM): ints round like the natives' `argInt`, floats cast.
#[derive(Clone, Debug, PartialEq)]
pub enum ApiValue {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl ApiValue {
    pub fn as_int(&self) -> i64 {
        match self {
            ApiValue::Int(v) => *v,
            ApiValue::Float(v) => v.round_ties_even() as i64,
            ApiValue::Bool(b) => i64::from(*b),
            ApiValue::Text(t) => t.trim().parse::<f64>().map_or(0, |v| v.round_ties_even() as i64),
            ApiValue::None => 0,
        }
    }
    pub fn as_float(&self) -> f64 {
        match self {
            ApiValue::Int(v) => *v as f64,
            ApiValue::Float(v) => *v,
            ApiValue::Bool(b) => f64::from(*b),
            ApiValue::Text(t) => t.trim().parse().unwrap_or(0.0),
            ApiValue::None => 0.0,
        }
    }
    pub fn as_bool(&self) -> bool {
        match self {
            ApiValue::Bool(b) => *b,
            ApiValue::None => false,
            other => other.as_float() != 0.0,
        }
    }
}

/// A region field by the natives' number (0 Name, 1 Info, 2 SampleStart, 3 SampleEnd, 4 Time, else KeyNum).
fn region_field(n: i64) -> RegionField {
    match n {
        0 => RegionField::Name,
        1 => RegionField::Info,
        2 => RegionField::Start,
        3 => RegionField::End,
        4 => RegionField::Time,
        _ => RegionField::KeyNum,
    }
}

/// The script's environment: the documents, the selection, the clipboard and the form answers.
pub struct ScriptApi {
    pub samples: ScriptSamples,
    pub host: Host,
    answers: Vec<Form>,
    asked: usize,
    needs_form: bool,
    captured: Form,
    messages: Vec<String>,
}

impl ScriptApi {
    pub fn new(editor: ae::Document, selection: ae::Range, answers: Vec<Form>, host: Host) -> Self {
        Self { samples: ScriptSamples::new(editor, selection), host, answers, asked: 0, needs_form: false, captured: Form::default(), messages: Vec::new() }
    }

    /// A form the user answers between two runs: the answer of this form if there is one, else the run stops for it.
    pub fn ask_form(&mut self, form: Form) -> Option<Form> {
        if self.asked < self.answers.len() {
            let answer = self.answers[self.asked].clone();
            self.asked += 1;
            Some(answer)
        } else {
            self.needs_form = true;
            self.captured = form;
            None
        }
    }

    /// `Utils.ShowMessage`: kept for the editor.
    pub fn message(&mut self, text: &str) {
        self.messages.push(text.to_string());
    }

    /// `LoadFromClipboard` through the host.
    pub fn load_from_clipboard(&mut self, id: i64) -> Result<bool, String> {
        let mut audio = ae::Audio::new();
        let got = match &self.host.clipboard {
            Some(read) => read(&mut audio),
            None => false,
        };
        if !got {
            return Ok(false);
        }
        self.samples.load_from_clipboard(id, &audio)
    }

    /// `LoadFromFile` through the host.
    pub fn load_from_file(&mut self, id: i64, path: &str) -> Result<bool, String> {
        let Some(loader) = &self.host.load_file else { return Ok(false) };
        let mut audio = ae::Audio::new();
        if !loader(path, &mut audio) || audio.channels.is_empty() {
            return Ok(false);
        }
        let d = self.samples.doc_mut(id)?;
        d.audio = audio;
        d.markers.clear();
        Ok(true)
    }

    /// `LoadFromFile_Ask`: an "Open" form with one File text control; stops the run for the form when unanswered.
    pub fn ask_load(&mut self, id: i64) -> Result<bool, String> {
        if self.samples.doc(id).is_err() {
            return Err("RuntimeError: this Sample is not available".into());
        }
        let mut form = Form { title: "Open".into(), restore_values: false, ..Form::default() };
        form.controls.push(Control { r#type: ControlType::Text, name: "File".into(), hint: "file".into(), ..Control::default() });
        let Some(answer) = self.ask_form(form) else {
            return Err(NEEDS_FORM_TEXT.into());
        };
        let path = answer.controls.first().map_or(String::new(), |c| c.text.clone());
        if path.is_empty() {
            return Ok(false);
        }
        self.load_from_file(id, &path)
    }

    /// `ScriptDialog.Execute`: the answer's values, typed by each control's own kind; none when the run stops.
    pub fn execute_form(&mut self, form: Form) -> Option<Vec<ControlAnswer>> {
        let controls = form.controls.clone();
        let answer = self.ask_form(form)?;
        Some(
            controls
                .iter()
                .enumerate()
                .map(|(k, c)| {
                    let mut a = answer.controls.get(k).cloned().unwrap_or_else(|| c.clone());
                    a.r#type = c.r#type;
                    a.answer()
                })
                .collect(),
        )
    }

    /// One `_lynxedison` host call by name — every native the C++ binds (`installModule`), with the enveditor
    /// `Sample` / `Editor` / `Utils` methods being thin wrappers over these (`PasteFromTo`→paste, `sel`→
    /// SelectionStartS/EndS, `msg`→ShowMessage, `op("delete", …, copy)`→`DeleteFromTo(copy=…)`).
    ///
    /// Value shapes: new()→Int id; len/chans/rate/rcount/sel→Int; get→Float; clip/load/askload→Bool;
    /// radd→Int index; rget→the field's value; everything else→None. Bad sample ids and region indexes error
    /// exactly as the natives' `RuntimeError` / `IndexError` do.
    pub fn call(&mut self, name: &str, args: &[ApiValue]) -> Result<ApiValue, String> {
        fn int(args: &[ApiValue], i: usize) -> Result<i64, String> {
            args.get(i).map(|v| v.as_int()).ok_or_else(|| "TypeError: argument missing".to_string())
        }
        fn float(args: &[ApiValue], i: usize) -> Result<f64, String> {
            args.get(i).map(|v| v.as_float()).ok_or_else(|| "TypeError: argument missing".to_string())
        }
        fn text(args: &[ApiValue], i: usize) -> Result<String, String> {
            match args.get(i) {
                Some(ApiValue::Text(s)) => Ok(s.clone()),
                _ => Err("TypeError: a text is expected".into()),
            }
        }
        Ok(match name {
            "new" => ApiValue::Int(self.samples.new_sample()),
            "len" => ApiValue::Int(self.samples.length(int(args, 0)?)?),
            "setlen" => {
                self.samples.set_length(int(args, 0)?, int(args, 1)?)?;
                ApiValue::None
            }
            "chans" => ApiValue::Int(self.samples.channels(int(args, 0)?)?),
            "setchans" => {
                self.samples.set_channels(int(args, 0)?, int(args, 1)?)?;
                ApiValue::None
            }
            "rate" => ApiValue::Int(self.samples.sample_rate(int(args, 0)?)?),
            "setrate" => {
                self.samples.set_sample_rate(int(args, 0)?, int(args, 1)?)?;
                ApiValue::None
            }
            "get" => ApiValue::Float(self.samples.get_sample(int(args, 0)?, int(args, 1)?, int(args, 2)?)?),
            "set" => {
                self.samples.set_sample(int(args, 0)?, int(args, 1)?, int(args, 2)?, float(args, 3)?)?;
                ApiValue::None
            }
            "op" => {
                let (id, op, x1, x2, a, b, c) =
                    (int(args, 0)?, text(args, 1)?, int(args, 2)?, int(args, 3)?, float(args, 4)?, float(args, 5)?, float(args, 6)?);
                if op == "delete" && a >= 0.5 {
                    self.delete_from_to(id, x1, x2, true)?;
                } else {
                    self.samples.op(id, &op, x1, x2, a, b, c)?;
                }
                ApiValue::None
            }
            "paste" => {
                self.samples.paste(int(args, 0)?, int(args, 1)?, int(args, 2)?, int(args, 3)?, int(args, 4)?)?;
                ApiValue::None
            }
            "clip" => ApiValue::Bool(self.load_from_clipboard(int(args, 0)?)?),
            "load" => ApiValue::Bool(self.load_from_file(int(args, 0)?, &text(args, 1)?)?),
            "askload" => ApiValue::Bool(self.ask_load(int(args, 0)?)?),
            "normfmt" => {
                self.samples.normalize_format(int(args, 0)?, int(args, 1)?, int(args, 2)?)?;
                ApiValue::None
            }
            "mono" => {
                self.samples.convert_to_mono(int(args, 0)?, int(args, 1)?)?;
                ApiValue::None
            }
            "rcount" => ApiValue::Int(self.samples.region_count(int(args, 0)?)?),
            "rget" => {
                let field = region_field(int(args, 2)?);
                match self.samples.region_get(int(args, 0)?, int(args, 1)?, field)? {
                    RegionValue::Text(t) => ApiValue::Text(t),
                    RegionValue::Int(v) => ApiValue::Int(v),
                    RegionValue::Float(v) => ApiValue::Float(v),
                }
            }
            "rset" => {
                let (id, i, field) = (int(args, 0)?, int(args, 1)?, region_field(int(args, 2)?));
                let value = match field {
                    RegionField::Name | RegionField::Info => RegionValue::Text(text(args, 3)?),
                    RegionField::Time => RegionValue::Float(float(args, 3)?),
                    _ => RegionValue::Int(int(args, 3)?),
                };
                self.samples.region_set(id, i, field, value)?;
                ApiValue::None
            }
            "radd" => ApiValue::Int(self.samples.add_region(int(args, 0)?, &text(args, 1)?, int(args, 2)?, int(args, 3)?)?),
            "rdel" => {
                self.samples.delete_region(int(args, 0)?, int(args, 1)?)?;
                ApiValue::None
            }
            "sel" => ApiValue::Int(self.samples.selection(int(args, 0)?)),
            "msg" => {
                self.message(&text(args, 0)?);
                ApiValue::None
            }
            // `Utils.ProgressMsg` / `ProgressMsg`: a no-op in the reference module.
            "progressmsg" => ApiValue::None,
            _ => return Err(format!("AttributeError: _lynxedison has no '{name}'")),
        })
    }

    /// `Sample.DeleteFromTo` with the C++ `Copy` flag: the block goes to the clipboard first.
    pub fn delete_from_to(&mut self, id: i64, x1: i64, x2: i64, copy: bool) -> Result<(), String> {
        if copy {
            let r = range_of(self.samples.doc(id)?, x1, x2);
            let block = ae::copy(&self.samples.doc(id)?.audio, r);
            if let Some(set) = &self.host.set_clipboard {
                set(&block);
            }
        }
        self.samples.op(id, "delete", x1, x2, 0.0, 0.0, 0.0)
    }
}

/// The `ScriptDialog` class a script builds (ScriptDialog.cpp's Python side): controls in a named group,
/// values by name (`GetInputValue`), and `Execute` asking through the API between runs.
#[derive(Clone, Debug)]
pub struct ScriptDialog {
    pub form: Form,
    group: String,
    values: HashMap<String, ControlAnswer>,
}

impl ScriptDialog {
    pub fn new(title: &str, description: &str) -> Self {
        Self { form: Form { title: title.into(), description: description.into(), ..Form::default() }, group: String::new(), values: HashMap::new() }
    }

    fn add(&mut self, control: Control, answer: ControlAnswer) {
        let name = if self.group.is_empty() { control.name.clone() } else { format!("{}: {}", self.group, control.name) };
        self.values.insert(name.clone(), answer);
        let mut control = control;
        control.name = name;
        self.form.controls.push(control);
    }

    pub fn add_input(&mut self, name: &str, value: f64, hint: &str) {
        self.add(
            Control { r#type: ControlType::Value, name: name.into(), value, hint: hint.into(), ..Control::default() },
            ControlAnswer::Float(value),
        );
    }

    pub fn add_input_knob(&mut self, name: &str, value: f64, min: f64, max: f64, hint: &str) {
        self.add(
            Control { r#type: ControlType::Knob, name: name.into(), value, minimum: min, maximum: max, hint: hint.into(), ..Control::default() },
            ControlAnswer::Float(value),
        );
    }

    pub fn add_input_knob_int(&mut self, name: &str, value: i64, min: i64, max: i64, hint: &str) {
        self.add(
            Control {
                r#type: ControlType::KnobInt,
                name: name.into(),
                value: value as f64,
                minimum: min as f64,
                maximum: max as f64,
                hint: hint.into(),
                ..Control::default()
            },
            ControlAnswer::Int(value),
        );
    }

    /// `AddInputCombo(name, "a,b,c", value)`: the list string splits on commas.
    pub fn add_input_combo(&mut self, name: &str, value_list: &str, value: i64, hint: &str) {
        self.add_input_combo_list(name, &value_list.split(',').map(str::to_string).collect::<Vec<_>>(), value, hint);
    }

    pub fn add_input_combo_list(&mut self, name: &str, options: &[String], value: i64, hint: &str) {
        self.add(
            Control {
                r#type: ControlType::Combo,
                name: name.into(),
                value: value as f64,
                minimum: 0.0,
                maximum: (options.len().saturating_sub(1)) as f64,
                options: options.to_vec(),
                hint: hint.into(),
                ..Control::default()
            },
            ControlAnswer::Int(value),
        );
    }

    pub fn add_input_checkbox(&mut self, name: &str, value: bool, hint: &str) {
        self.add(
            Control { r#type: ControlType::Checkbox, name: name.into(), value: f64::from(value), minimum: 0.0, maximum: 1.0, hint: hint.into(), ..Control::default() },
            ControlAnswer::Bool(value),
        );
    }

    pub fn add_input_text(&mut self, name: &str, value: &str, hint: &str) {
        self.add(
            Control { r#type: ControlType::Text, name: name.into(), text: value.into(), minimum: 0.0, maximum: 0.0, hint: hint.into(), ..Control::default() },
            ControlAnswer::Text(value.into()),
        );
    }

    /// A Control Surface preset: not available here, shown as a note.
    pub fn add_input_surface(&mut self, preset_name: &str) {
        self.add(
            Control { r#type: ControlType::Surface, name: preset_name.into(), ..Control::default() },
            ControlAnswer::Float(0.0),
        );
    }

    pub fn add_group(&mut self, name: &str) {
        self.group = name.into();
    }

    pub fn end_group(&mut self) {
        self.group.clear();
    }

    pub fn set_text(&mut self, description: &str) {
        self.form.description = description.into();
    }

    /// The control's current value, typed as it returns it (0 when the name is unknown).
    pub fn get_input_value(&self, name: &str) -> ControlAnswer {
        self.values.get(name).cloned().unwrap_or(ControlAnswer::Int(0))
    }

    /// Sets a numeric control from a normalised 0…1 position in its range (knob-int and combo stay ints).
    pub fn set_normalized_value(&mut self, name: &str, value: f64) {
        for c in &self.form.controls {
            if c.name == name && matches!(c.r#type, ControlType::Value | ControlType::Knob | ControlType::KnobInt | ControlType::Combo | ControlType::Checkbox) {
                let v = c.minimum + value * (c.maximum - c.minimum);
                self.values.insert(
                    name.into(),
                    match c.r#type {
                        ControlType::KnobInt | ControlType::Combo => ControlAnswer::Int(v.round_ties_even() as i64),
                        ControlType::Checkbox => ControlAnswer::Bool(value >= 0.5),
                        _ => ControlAnswer::Float(v),
                    },
                );
            }
        }
    }

    /// `Execute`: asks through the API; on an answer the values follow it. None when the run stops for the form.
    pub fn execute(&mut self, api: &mut ScriptApi) -> Option<Vec<ControlAnswer>> {
        let answers = api.execute_form(self.form.clone())?;
        for (c, a) in self.form.controls.iter().zip(&answers) {
            self.values.insert(c.name.clone(), a.clone());
        }
        Some(answers)
    }
}

/// The embedded Python VM: runs a script against the API. The real one is the host's (pocketpy); a fake can answer
/// scripts in tests.
pub trait ScriptVm {
    fn exec(&mut self, source: &str, api: &mut ScriptApi) -> Result<(), String>;

    /// FL's preview style, after a clean `exec`: when the script defines both `createDialog()` and `apply(form)`,
    /// call `createDialog`, `Execute` its form, then `apply(form)`. Returns whether the script had that shape.
    /// (The real VM does this in Python; the fake registers the two halves.)
    fn create_dialog_apply(&mut self, _api: &mut ScriptApi) -> Result<bool, String> {
        Ok(false)
    }
}

/// Runs `source` on `doc` (the caller's copy). `answers`: the values of the forms already shown, in order. The
/// document is changed even when the run stops for a form (the caller keeps it only when done).
pub fn run(vm: &mut dyn ScriptVm, source: &str, doc: &mut ae::Document, selection: ae::Range, answers: Vec<Form>, host: Host) -> Outcome {
    let mut api = ScriptApi::new(doc.clone(), selection, answers, host);
    let text = normalized(source);
    let mut result = vm.exec(&text, &mut api);
    if result.is_ok() && !api.needs_form {
        // FL's preview style: createDialog() → Execute() → apply(form), when the script defines both halves
        result = vm.create_dialog_apply(&mut api).map(|_| ());
    }
    let mut out = Outcome::default();
    out.messages = api.messages.clone();
    if api.needs_form {
        out.status = Status::NeedsForm;
        out.form = api.captured.clone();
    } else {
        match result {
            Ok(()) => out.status = Status::Done,
            Err(e) => {
                out.status = Status::Failed;
                out.error = e;
            }
        }
    }
    if out.status == Status::Done {
        ae::sort_markers(&mut api.samples.editor);
    }
    *doc = api.samples.editor;
    out
}

/// A stand-in VM for tests: each script text runs a registered action.
pub struct FakeVm {
    actions: HashMap<String, Box<dyn Fn(&mut ScriptApi)>>,
    previews: HashMap<String, (Box<dyn Fn(&mut ScriptApi) -> ScriptDialog>, Box<dyn Fn(&mut ScriptApi, &ScriptDialog)>)>,
    current: String,
}

impl Default for FakeVm {
    fn default() -> Self {
        Self { actions: HashMap::new(), previews: HashMap::new(), current: String::new() }
    }
}

impl FakeVm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `source` (after normalisation) run `action`.
    pub fn register(&mut self, source: &str, action: impl Fn(&mut ScriptApi) + 'static) {
        self.actions.insert(normalized(source), Box::new(action));
    }

    /// FL's preview style for `source`: `create` builds the form, `apply` runs with the answered dialog.
    pub fn register_preview(
        &mut self,
        source: &str,
        create: impl Fn(&mut ScriptApi) -> ScriptDialog + 'static,
        apply: impl Fn(&mut ScriptApi, &ScriptDialog) + 'static,
    ) {
        self.previews.insert(normalized(source), (Box::new(create), Box::new(apply)));
    }
}

impl ScriptVm for FakeVm {
    fn exec(&mut self, source: &str, api: &mut ScriptApi) -> Result<(), String> {
        self.current = source.to_string();
        match self.actions.get(source) {
            Some(action) => {
                action(api);
                Ok(())
            }
            None if self.previews.contains_key(source) => Ok(()),
            None => Err("SyntaxError: this fake VM does not know the script".into()),
        }
    }

    fn create_dialog_apply(&mut self, api: &mut ScriptApi) -> Result<bool, String> {
        let Some((create, apply)) = self.previews.get(&self.current) else { return Ok(false) };
        let mut dialog = create(api);
        if dialog.execute(api).is_none() {
            return Ok(true); // the run stopped for the form
        }
        apply(api, &dialog);
        Ok(true)
    }
}

/// One of LYNX's shipped scripts (folder / name / source, EdisonScript.cpp `builtins()`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Builtin { pub folder: &'static str, pub name: &'static str, pub source: &'static str }

pub fn builtins() -> &'static [Builtin] {
    &[
        Builtin { folder: "Amp", name: "Gain", source: r##"from enveditor import *

def createDialog():
    form = ScriptDialog("Gain", "Changes the level of the selection (the whole sample without one).")
    form.AddInputKnob("Gain (dB)", 0, -24, 24)
    return form

def apply(form):
    gain = 10 ** (form.GetInputValue("Gain (dB)") / 20)
    EditorSample.AmpFromTo(Editor.SelectionStartS, Editor.SelectionEndS, gain)
"## },
        Builtin { folder: "FX", name: "Bit crusher", source: r##"from enveditor import *

def createDialog():
    form = ScriptDialog("Bit crusher", "Keeps only the given number of bits of each sample.")
    form.AddInputKnobInt("Bits", 8, 1, 24)
    form.AddInputKnob("Mix", 1, 0, 1)
    return form

def apply(form):
    steps = 2 ** (form.GetInputValue("Bits") - 1)
    wet = form.GetInputValue("Mix")
    for n in range(Editor.SelectionStartS, Editor.SelectionEndS + 1):
        for c in range(EditorSample.NumChans):
            s = EditorSample.GetSampleAt(n, c)
            EditorSample.SetSampleAt(n, c, s + (round(s * steps) / steps - s) * wet)
"## },
        Builtin { folder: "FX", name: "Ring modulator", source: r##"from enveditor import *
import math

def createDialog():
    form = ScriptDialog("Ring modulator", "Multiplies the selection by a sine.")
    form.AddInputKnob("Frequency (Hz)", 220, 1, 5000)
    form.AddInputKnob("Mix", 1, 0, 1)
    return form

def apply(form):
    f = form.GetInputValue("Frequency (Hz)")
    wet = form.GetInputValue("Mix")
    x1 = Editor.SelectionStartS
    w = 2 * math.pi * f / EditorSample.SampleRate
    for n in range(x1, Editor.SelectionEndS + 1):
        m = math.sin(w * (n - x1))
        for c in range(EditorSample.NumChans):
            s = EditorSample.GetSampleAt(n, c)
            EditorSample.SetSampleAt(n, c, s * (1 - wet) + s * m * wet)
"## },
        Builtin { folder: "Generation", name: "Sine tone", source: r##"from enveditor import *

def createDialog():
    form = ScriptDialog("Sine tone", "Writes a sine over the selection (a 1 s sample when the editor is empty).")
    form.AddInputKnob("Frequency (Hz)", 440, 1, 20000)
    form.AddInputKnob("Volume", 0.5, 0, 1)
    return form

def apply(form):
    if EditorSample.Length <= 0:
        EditorSample.Length = round(EditorSample.MSToSamples(1000))
    EditorSample.SineFromTo(Editor.SelectionStartS, Editor.SelectionEndS, form.GetInputValue("Frequency (Hz)"), 0, form.GetInputValue("Volume"))
"## },
        Builtin { folder: "Generation", name: "Noise", source: r##"from enveditor import *

def createDialog():
    form = ScriptDialog("Noise", "Writes noise over the selection (a 1 s sample when the editor is empty).")
    form.AddInputCombo("Type", "White (uniform),Gaussian", 1)
    form.AddInputKnob("Volume", 0.25, 0, 1)
    return form

def apply(form):
    if EditorSample.Length <= 0:
        EditorSample.Length = round(EditorSample.MSToSamples(1000))
    EditorSample.NoiseFromTo(Editor.SelectionStartS, Editor.SelectionEndS, form.GetInputValue("Type"), form.GetInputValue("Volume"))
"## },
        Builtin { folder: "Regions", name: "Markers to regions", source: r##"from enveditor import *

# every marker becomes a region that lasts until the next one (the last one: until the end)
for i in range(EditorSample.RegionCount):
    r = EditorSample.GetRegion(i)
    if i == EditorSample.RegionCount - 1:
        r.SampleEnd = EditorSample.Length - 1
    else:
        r.SampleEnd = EditorSample.GetRegion(i + 1).SampleStart - 1
"## },
    ]
}

/// Frames `x1..x2` (both included) → `[start, end)` clamped to the audio.
pub fn range_of(d: &ae::Document, x1: i64, x2: i64) -> ae::Range {
    let n = d.audio.frames();
    let start = x1.clamp(0, n);
    let mut end = (x2 + 1).clamp(0, n);
    if end < start {
        end = start;
    }
    ae::Range::new(start, end)
}

fn ensure_channels(d: &mut ae::Document) {
    if d.audio.channels.is_empty() {
        d.audio.channels.resize(2, Vec::new());
    }
}

fn set_channels(d: &mut ae::Document, n: i32) {
    let n = n.clamp(1, 2);
    ensure_channels(d);
    if d.audio.num_channels() as i32 == n {
        return;
    }
    if d.audio.frames() == 0 {
        d.audio.channels = vec![Vec::new(); n as usize];
        return;
    }
    if n == 1 {
        ae::to_mono(d, ae::MonoSource::Merged);
    } else {
        ae::to_stereo(d);
    }
}

fn set_rate(d: &mut ae::Document, rate: f64) {
    if rate <= 0.0 || rate == d.audio.sample_rate {
        return;
    }
    if d.audio.frames() > 1 {
        ae::resample(d, rate);
    } else {
        d.audio.sample_rate = rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: i64, channels: i32, rate: f64) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio = ae::silence(channels, rate, frames);
        for (c, ch) in d.audio.channels.iter_mut().enumerate() {
            for (i, v) in ch.iter_mut().enumerate() {
                *v = (i % 100) as f32 / 100.0 * if c == 0 { 1.0 } else { -1.0 };
            }
        }
        d
    }

    #[test]
    fn adjacent_literals_join_and_comments_triples_and_escapes_stay() {
        assert_eq!(join_adjacent_strings("'x''y'"), "'xy'");
        assert_eq!(join_adjacent_strings("'a' 'b'  'c'"), "'abc'");
        assert_eq!(join_adjacent_strings("\"q'\" + '#'"), "\"q'\" + '#'");
        assert_eq!(join_adjacent_strings("'''t''' + 'u'"), "'''t''' + 'u'");
        assert_eq!(join_adjacent_strings("'it\\'s' 'x'"), "'it\\'sx'");
        assert_eq!(join_adjacent_strings("len('\\\\' 'n')"), "len('\\\\n')");
        assert_eq!(join_adjacent_strings("'z''w' # 'q''r'"), "'zw' # 'q''r'");
        assert_eq!(join_adjacent_strings("f('a')"), "f('a')"); // a prefixed literal is not a string literal
        assert_eq!(normalized("a = 1\r\nb = 2\r"), "a = 1\nb = 2\n\n");
    }

    #[test]
    fn forms_remember_and_restore() {
        let mut f = Form { title: "Amp".into(), ..Form::default() };
        f.controls.push(Control {
            r#type: ControlType::Knob,
            name: "Volume".into(),
            value: 1.7,
            maximum: 2.0,
            ..Control::default()
        });
        remember("amp.pyscript", &f);
        f.controls[0].value = 1.0;
        restore("amp.pyscript", &mut f);
        assert_eq!(f.controls[0].value, 1.7);
        f.controls[0].value = 1.0;
        f.restore_values = false;
        restore("amp.pyscript", &mut f);
        assert_eq!(f.controls[0].value, 1.0);
        // the answers are typed as the controls return them
        assert_eq!(f.controls[0].answer(), ControlAnswer::Float(1.0));
        f.controls[0].r#type = ControlType::KnobInt;
        assert_eq!(f.controls[0].answer(), ControlAnswer::Int(1));
        assert!(is_needs_form("x __lynx_needs_form__"));
    }

    #[test]
    fn set_length_clamps_the_regions() {
        let mut s = ScriptSamples::new(ramp(1000, 2, 44100.0), ae::Range::new(0, 0));
        ae::add_region(&mut s.editor, ae::Range::new(100, 900), "r");
        ae::add_marker(&mut s.editor, 950, "m");
        s.set_length(0, 500).unwrap();
        assert_eq!(s.editor.audio.frames(), 500);
        assert_eq!(s.editor.markers.len(), 1);
        assert_eq!((s.editor.markers[0].start, s.editor.markers[0].end), (100, 500));
        // an empty document gets channels; a temp sample is 2 channels at the editor's rate
        let id = s.new_sample();
        assert_eq!(s.channels(id).unwrap(), 2);
        assert_eq!(s.sample_rate(id).unwrap(), 44100);
        s.set_length(id, 100).unwrap();
        assert_eq!(s.length(id).unwrap(), 100);
        assert!(s.length(99).is_err());
    }

    #[test]
    fn ops_write_and_reshape_the_audio() {
        let mut s = ScriptSamples::new(ramp(1000, 2, 44100.0), ae::Range::new(100, 200));
        // the sine starts at its phase (0.25 cycle = peak), both channels
        s.op(0, "sine", 0, 999, 441.0, 0.25, 0.5).unwrap();
        assert!((s.editor.audio.channels[0][0] - 0.5).abs() < 1e-4);
        assert!((s.editor.audio.channels[1][0] - 0.5).abs() < 1e-4);
        // insert silence grows, delete shrinks, trim keeps only the range
        s.op(0, "inssil", 10, 14, 0.0, 0.0, 0.0).unwrap();
        assert_eq!(s.editor.audio.frames(), 1005);
        s.op(0, "delete", 0, 4, 0.0, 0.0, 0.0).unwrap();
        assert_eq!(s.editor.audio.frames(), 1000);
        s.op(0, "trim", 100, 199, 0.0, 0.0, 0.0).unwrap();
        assert_eq!(s.editor.audio.frames(), 100);
        // normalize takes the peak to the target
        s.op(0, "norm", 0, 99, 0.5, 0.0, 0.0).unwrap();
        assert!((ae::peak(&s.editor.audio, ae::Range::new(0, 100)) - 0.5).abs() < 1e-5);
        // reverse, polarity, swap, center all run
        for op in ["reverse", "polarity", "swap", "center"] {
            s.op(0, op, 0, 99, 0.0, 0.0, 0.0).unwrap();
        }
        assert!(s.op(0, "nope", 0, 99, 0.0, 0.0, 0.0).is_err());
        // the noise is seeded: two identical runs agree
        let mut base = ae::Document::new();
        base.audio = ae::silence(2, 44100.0, 10);
        let mut a = ScriptSamples::new(base, ae::Range::new(0, 0));
        let mut b = a.clone();
        a.op(0, "noise", 0, 9, 0.0, 1.0, 0.0).unwrap();
        b.op(0, "noise", 0, 9, 0.0, 1.0, 0.0).unwrap();
        assert_eq!(a.editor.audio.channels, b.editor.audio.channels);
        assert!(a.editor.audio.channels[0].iter().any(|x| *x != 0.0));
    }

    #[test]
    fn paste_modes_and_format_conversion() {
        let mut s = ScriptSamples::new(ramp(100, 2, 44100.0), ae::Range::new(0, 0));
        let id = s.new_sample();
        s.set_length(id, 10).unwrap();
        for i in 0..10 {
            s.set_sample(id, i, 0, 0.25).unwrap();
            s.set_sample(id, i, 1, -0.25).unwrap();
        }
        // 0: insert; 1: replace; 2: mix
        s.paste(0, id, 50, 0, 0).unwrap();
        assert_eq!(s.editor.audio.frames(), 110);
        assert_eq!(s.editor.audio.channels[0][50], 0.25);
        s.paste(0, id, 0, 9, 1).unwrap();
        assert_eq!(s.editor.audio.frames(), 110);
        assert_eq!(s.editor.audio.channels[0][0], 0.25);
        let before = s.editor.audio.channels[0][20];
        s.paste(0, id, 20, 0, 2).unwrap();
        assert!((s.editor.audio.channels[0][20] - (before + 0.25)).abs() < 1e-6);
        // a temp sample at another rate, processed, back to the editor's format
        let t = s.new_sample();
        s.set_channels(t, 1).unwrap();
        s.set_length(t, 400).unwrap();
        s.set_sample_rate(t, 11025).unwrap();
        assert!((s.length(t).unwrap() - 100).abs() <= 1);
        s.normalize_format(t, 0, 7).unwrap();
        assert!((s.length(t).unwrap() - 400).abs() <= 4);
        assert_eq!(s.sample_rate(t).unwrap(), s.sample_rate(0).unwrap());
        s.convert_to_mono(0, 1).unwrap();
        assert_eq!(s.editor.audio.num_channels(), 1);
    }

    #[test]
    fn regions_read_and_write_like_fl() {
        let mut s = ScriptSamples::new(ramp(1000, 2, 44100.0), ae::Range::new(0, 0));
        ae::add_marker(&mut s.editor, 500, "m");
        // a marker reads as a region ending past the sample
        assert_eq!(s.region_get(0, 0, RegionField::End).unwrap(), RegionValue::Int(MARKER_END));
        assert_eq!(s.region_get(0, 0, RegionField::Start).unwrap(), RegionValue::Int(500));
        let i = s.add_region(0, "loop", 10, 19).unwrap();
        s.region_set(0, i, RegionField::Info, RegionValue::Text("x".into())).unwrap();
        s.region_set(0, i, RegionField::KeyNum, RegionValue::Int(60)).unwrap();
        let last = s.region_count(0).unwrap() - 1;
        s.delete_region(0, last).unwrap();
        assert_eq!(s.region_count(0).unwrap(), 1);
        let m = &s.editor.markers[0];
        assert_eq!((m.name.as_str(), m.start, m.end, m.info.as_str(), m.key_num), ("loop", 10, 20, "x", 60));
        // reading then setting the start of a region keeps it a region
        s.region_set(0, 0, RegionField::Start, RegionValue::Int(900)).unwrap();
        assert!(s.editor.markers[0].is_region());
        // out of range
        assert!(s.region_get(0, 7, RegionField::Name).is_err());
        // the selection, both ends included; none = the whole sample
        assert_eq!((s.selection(0), s.selection(1)), (0, 999));
        s.selection = ae::Range::new(10, 20);
        assert_eq!((s.selection(0), s.selection(1)), (10, 19));
    }

    #[test]
    fn a_run_drives_the_vm_and_reports() {
        let mut vm = FakeVm::new();
        vm.register("gain", |api| {
            api.samples.op(0, "amp", 0, 99, 2.0, 0.0, 0.0).unwrap();
            api.message("done");
        });
        let mut doc = ramp(100, 2, 44100.0);
        let before = doc.audio.channels[0].clone();
        let out = run(&mut vm, "gain", &mut doc, ae::Range::new(0, 0), Vec::new(), Host::default());
        assert_eq!(out.status, Status::Done, "{out:?}");
        assert_eq!(out.messages, vec!["done".to_string()]);
        assert_eq!(doc.audio.channels[0][50], before[50] * 2.0);
        // an unknown script fails with the VM's message, the document untouched
        let mut doc = ramp(100, 2, 44100.0);
        let out = run(&mut vm, "nope", &mut doc, ae::Range::new(0, 0), Vec::new(), Host::default());
        assert_eq!(out.status, Status::Failed);
        assert!(out.error.contains("SyntaxError"));
    }

    #[test]
    fn a_form_stops_the_run_and_its_answer_goes_on() {
        let mut vm = FakeVm::new();
        vm.register("ask", |api| {
            let mut f = Form { title: "Amp".into(), ..Form::default() };
            f.controls.push(Control {
                r#type: ControlType::Knob,
                name: "Volume".into(),
                value: 1.0,
                minimum: 0.0,
                maximum: 2.0,
                ..Control::default()
            });
            if let Some(answer) = api.ask_form(f) {
                api.samples.op(0, "amp", 0, 99, answer.controls[0].value, 0.0, 0.0).unwrap();
            }
        });
        let mut doc = ramp(100, 2, 44100.0);
        let before = doc.audio.channels[0][50];
        let first = run(&mut vm, "ask", &mut doc, ae::Range::new(0, 0), Vec::new(), Host::default());
        assert_eq!(first.status, Status::NeedsForm);
        assert_eq!(first.form.title, "Amp");
        assert_eq!(doc.audio.channels[0][50], before); // nothing applied yet
        let mut answer = first.form.clone();
        answer.controls[0].value = 2.0;
        let second = run(&mut vm, "ask", &mut doc, ae::Range::new(0, 0), vec![answer], Host::default());
        assert_eq!(second.status, Status::Done);
        assert!((doc.audio.channels[0][50] - before * 2.0).abs() < 1e-6);
    }

    #[test]
    fn the_host_provides_the_clipboard_and_files() {
        use std::sync::{Arc, Mutex};
        let saved: Arc<Mutex<Option<ae::Audio>>> = Arc::new(Mutex::new(None));
        let s2 = saved.clone();
        let mut host = Host {
            clipboard: Some(Box::new(|a: &mut ae::Audio| {
                *a = ae::silence(1, 22050.0, 10);
                a.channels[0][3] = 0.5;
                true
            })),
            set_clipboard: Some(Box::new(move |a: &ae::Audio| *s2.lock().unwrap() = Some(a.clone()))),
            load_file: Some(Box::new(|path: &str, a: &mut ae::Audio| {
                if path != "there.wav" {
                    return false;
                }
                *a = ae::silence(2, 44100.0, 5);
                true
            })),
        };
        let mut vm = FakeVm::new();
        vm.register("clip", |api| {
            assert!(api.load_from_clipboard(0).unwrap());
            let v = api.samples.get_sample(0, 3, 0).unwrap();
            api.samples.set_sample(0, 0, 0, v).unwrap();
            api.delete_from_to(0, 0, 4, true).unwrap();
            assert!(api.load_from_file(0, "there.wav").unwrap());
            assert!(!api.load_from_file(0, "nowhere.wav").unwrap());
        });
        let mut doc = ramp(100, 2, 44100.0);
        let out = run(&mut vm, "clip", &mut doc, ae::Range::new(0, 0), Vec::new(), std::mem::take(&mut host));
        assert_eq!(out.status, Status::Done, "{out:?}");
        let saved = saved.lock().unwrap().clone().unwrap();
        assert_eq!(saved.frames(), 5);
        assert_eq!(saved.channels[0][0], 0.5);
        assert_eq!(doc.audio.frames(), 5); // the file replaced it
    }

    #[test]
    fn every_host_call_dispatches() {
        let mut host = Host {
            clipboard: Some(Box::new(|a: &mut ae::Audio| {
                *a = ae::silence(1, 22050.0, 4);
                true
            })),
            set_clipboard: None,
            load_file: Some(Box::new(|p: &str, a: &mut ae::Audio| {
                if p == "f.wav" { *a = ae::silence(2, 44100.0, 3); true } else { false }
            })),
        };
        let mut api = ScriptApi::new(ramp(100, 2, 44100.0), ae::Range::new(0, 0), Vec::new(), std::mem::take(&mut host));
        let iv = |v: i64| ApiValue::Int(v);
        let fv = |v: f64| ApiValue::Float(v);
        assert_eq!(api.call("len", &[iv(0)]).unwrap(), iv(100));
        assert_eq!(api.call("chans", &[iv(0)]).unwrap(), iv(2));
        assert_eq!(api.call("rate", &[iv(0)]).unwrap(), iv(44100));
        assert_eq!(api.call("sel", &[iv(0)]).unwrap(), iv(0));
        assert_eq!(api.call("sel", &[iv(1)]).unwrap(), iv(99));
        assert!(api.call("get", &[iv(0), iv(0), iv(0)]).unwrap().as_float() == 0.0);
        api.call("set", &[iv(0), iv(1), iv(1), fv(-0.5)]).unwrap();
        assert_eq!(api.samples.get_sample(0, 1, 1).unwrap(), -0.5);
        // a temp sample through the natives
        let id = api.call("new", &[]).unwrap().as_int();
        assert_eq!(id, 1);
        api.call("setlen", &[iv(id), iv(10)]).unwrap();
        api.call("setchans", &[iv(id), iv(1)]).unwrap();
        api.call("setrate", &[iv(id), iv(22050)]).unwrap();
        assert_eq!(api.call("rate", &[iv(id)]).unwrap(), iv(22050));
        api.call("op", &[iv(id), ApiValue::Text("noise".into()), iv(0), iv(9), fv(0.0), fv(1.0), fv(0.0)]).unwrap();
        api.call("paste", &[iv(0), iv(id), iv(50), iv(0), iv(2)]).unwrap();
        api.call("normfmt", &[iv(id), iv(0), iv(NF_ALL)]).unwrap();
        api.call("mono", &[iv(0), iv(1)]).unwrap();
        assert_eq!(api.samples.editor.audio.num_channels(), 1);
        assert!(api.call("clip", &[iv(id)]).unwrap().as_bool());
        assert!(api.call("load", &[iv(id), ApiValue::Text("f.wav".into())]).unwrap().as_bool());
        assert!(!api.call("load", &[iv(id), ApiValue::Text("no.wav".into())]).unwrap().as_bool());
        // delete with the copy flag goes through the (absent) clipboard hook, then deletes
        api.call("op", &[iv(0), ApiValue::Text("delete".into()), iv(0), iv(9), fv(1.0), fv(0.0), fv(0.0)]).unwrap();
        // regions by number
        let at = api.call("radd", &[iv(0), ApiValue::Text("r".into()), iv(10), iv(19)]).unwrap().as_int();
        assert_eq!(api.call("rcount", &[iv(0)]).unwrap(), iv(1));
        assert_eq!(api.call("rget", &[iv(0), iv(at), iv(3)]).unwrap(), iv(19));
        api.call("rset", &[iv(0), iv(at), iv(0), ApiValue::Text("n".into())]).unwrap();
        assert_eq!(api.call("rget", &[iv(0), iv(at), iv(0)]).unwrap(), ApiValue::Text("n".into()));
        assert!(api.call("rget", &[iv(0), iv(9), iv(0)]).is_err());
        api.call("rdel", &[iv(0), iv(at)]).unwrap();
        api.call("msg", &[ApiValue::Text("hi".into())]).unwrap();
        assert_eq!(api.messages, vec!["hi".to_string()]);
        assert_eq!(api.call("progressmsg", &[ApiValue::Text("x".into()), iv(1), iv(2)]).unwrap(), ApiValue::None);
        assert!(api.call("nosuch", &[]).is_err());
        assert!(api.call("len", &[iv(99)]).is_err());
        // ms conversions + region copy
        let mut s = ScriptSamples::new(ramp(44100, 2, 44100.0), ae::Range::new(0, 0));
        assert_eq!(s.ms_to_samples(0, 1000.0).unwrap(), 44100.0);
        assert_eq!(s.samples_to_ms(0, 44100.0).unwrap(), 1000.0);
        ae::add_marker(&mut s.editor, 100, "a");
        let j = s.add_region(0, "b", 200, 299).unwrap();
        s.copy_region(0, 0, 0, j).unwrap();
        assert_eq!(s.region_get(0, 0, RegionField::Name).unwrap(), RegionValue::Text("b".into()));
    }

    #[test]
    fn ask_load_stops_for_the_open_form() {
        let host = Host {
            clipboard: None,
            set_clipboard: None,
            load_file: Some(Box::new(|p: &str, a: &mut ae::Audio| {
                if p == "there.wav" { *a = ae::silence(2, 44100.0, 5); true } else { false }
            })),
        };
        let mut api = ScriptApi::new(ramp(10, 2, 44100.0), ae::Range::new(0, 0), Vec::new(), host);
        assert!(api.ask_load(0).is_err());
        assert_eq!(api.captured.title, "Open");
        assert_eq!(api.captured.controls[0].name, "File");
        assert!(!api.captured.restore_values);
        let mut answer = api.captured.clone();
        answer.controls[0].text = "there.wav".into();
        let mut api = ScriptApi::new(ramp(10, 2, 44100.0), ae::Range::new(0, 0), vec![answer], Host::default());
        // (no load_file hook here: the answer is asked, the load itself reports false)
        assert_eq!(api.ask_load(0), Ok(false));
    }

    #[test]
    fn the_dialog_builder_groups_and_types_values() {
        let mut d = ScriptDialog::new("Gain", "desc");
        d.add_group("Amp");
        d.add_input_knob("Gain (dB)", 0.0, -24.0, 24.0, "");
        d.add_input("Plain", 0.25, "hint");
        d.end_group();
        d.add_input_combo("Type", "White (uniform),Gaussian", 1, "");
        d.add_input_checkbox("On", true, "");
        d.add_input_text("File", "x.wav", "");
        d.add_input_surface("Preset");
        d.add_input_knob_int("Bits", 8, 1, 24, "");
        assert_eq!(d.form.controls[0].name, "Amp: Gain (dB)");
        assert_eq!(d.get_input_value("Amp: Gain (dB)"), ControlAnswer::Float(0.0));
        assert_eq!(d.get_input_value("Type"), ControlAnswer::Int(1));
        assert_eq!(d.form.controls[2].options, vec!["White (uniform)".to_string(), "Gaussian".to_string()]);
        assert_eq!(d.get_input_value("nope"), ControlAnswer::Int(0));
        d.set_normalized_value("Amp: Gain (dB)", 0.5);
        assert_eq!(d.get_input_value("Amp: Gain (dB)"), ControlAnswer::Float(0.0));
        d.set_normalized_value("Bits", 0.5);
        assert_eq!(d.get_input_value("Bits"), ControlAnswer::Int(12)); // 1 + 0.5*23 = 12.5, ties-even → 12
    }

    #[test]
    fn preview_style_runs_create_execute_apply() {
        let mut vm = FakeVm::new();
        vm.register_preview(
            "gain-preview",
            |_api| {
                let mut d = ScriptDialog::new("Gain", "");
                d.add_input_knob("Gain (dB)", 0.0, -24.0, 24.0, "");
                d
            },
            |api, dialog| {
                let db = match dialog.get_input_value("Gain (dB)") {
                    ControlAnswer::Float(v) => v,
                    other => panic!("Gain (dB) is a float control, got {other:?}"),
                };
                let gain = 10f64.powf(db / 20.0);
                api.samples.op(0, "amp", 0, 99, gain, 0.0, 0.0).unwrap();
            },
        );
        let mut doc = ramp(100, 2, 44100.0);
        let before = doc.audio.channels[0][50];
        let first = run(&mut vm, "gain-preview", &mut doc, ae::Range::new(0, 0), Vec::new(), Host::default());
        assert_eq!(first.status, Status::NeedsForm, "{first:?}");
        assert_eq!(first.form.title, "Gain");
        assert_eq!(doc.audio.channels[0][50], before);
        let mut answer = first.form.clone();
        answer.controls[0].value = 20.0 * (2.0f64).log10(); // +6.02 dB ≈ ×2
        let second = run(&mut vm, "gain-preview", &mut doc, ae::Range::new(0, 0), vec![answer], Host::default());
        assert_eq!(second.status, Status::Done, "{second:?}");
        assert!((doc.audio.channels[0][50] - before * 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_builtins_are_lynxs_six() {
        let names: Vec<(&str, &str)> = builtins().iter().map(|b| (b.folder, b.name)).collect();
        assert_eq!(names, vec![("Amp", "Gain"), ("FX", "Bit crusher"), ("FX", "Ring modulator"), ("Generation", "Sine tone"), ("Generation", "Noise"), ("Regions", "Markers to regions")]);
        for b in builtins() {
            assert!(b.source.contains("from enveditor import *"), "{}", b.name);
            assert!(normalized(b.source).contains("createDialog") || b.name == "Markers to regions");
        }
    }
}
