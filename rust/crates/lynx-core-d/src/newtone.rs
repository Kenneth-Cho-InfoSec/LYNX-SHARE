//! FL Newtone / Newtime (pure part): saved-state records, the engine project XML
//! (tracks and pitch notes), parameter law, and Newtime warp markers.
//! Port of the pure logic of `src/core/NewtoneFx.h/.cpp`. The audio engines
//! (Engine, renderEdits, renderWarp, analysis, editor tools) stay in the DSP crates.

use lynx_core::song::meter::PPQ;
use lynx_core::song::note::Note as SongNote;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::song::Song;

pub const PARAM_COUNT: usize = 1;
pub const PARAM_SLAVE: usize = 0;
/// A fresh slot's parameters: slave to host playback off.
pub const DEFAULT_PARAMS: [f32; PARAM_COUNT] = [0.0];

pub const LATEST_ENGINE: i32 = 1;
pub const WARP_VERSION: u32 = 1;

// --- notes and tracks ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub orig_start: i64,
    pub orig_end: i64,
    pub cur_start: i64,
    pub cur_end: i64,
    pub orig_pitch: f64,
    pub shift: f64, // fCurrentPitchOffset + fAdditionalPitchOffset, semitones
    pub stretch: f64,
    pub volume: f64,
    pub formant: f64,
    pub drift: f64,
    pub smooth_in: f64,
    pub smooth_out: f64,
    pub orig_smooth_in: f64,
    pub orig_smooth_out: f64,
    pub fade_in_time: f64,
    pub fade_out_time: f64,
    pub fade_in_gain: f64,
    pub fade_out_gain: f64,
    pub vib_period: f64, // fVibFreq is a period in seconds
    pub vib_amp_start: f64,
    pub vib_amp_end: f64,
    pub trem_amp: f64,
    pub ramp_in: f64,
    pub ramp_out: f64,
    pub enabled: bool,
    pub valid_end: i64, // 0 = unvoiced note; -1 = not known (the whole note)
    pub velocity: f64,  // -1 = not known
    pub modulation: f64,
    pub pitch_drift: f64,
    pub sung_pitch: f64, // 0 = not known
}

impl Default for Note {
    fn default() -> Self {
        Self {
            orig_start: 0,
            orig_end: 0,
            cur_start: 0,
            cur_end: 0,
            orig_pitch: 0.0,
            shift: 0.0,
            stretch: 1.0,
            volume: 1.0,
            formant: 1.0,
            drift: 1.0,
            smooth_in: 0.0,
            smooth_out: 0.0,
            orig_smooth_in: 0.0,
            orig_smooth_out: 0.0,
            fade_in_time: 0.0,
            fade_out_time: 0.0,
            fade_in_gain: 1.0,
            fade_out_gain: 1.0,
            vib_period: 0.0,
            vib_amp_start: 0.0,
            vib_amp_end: 0.0,
            trem_amp: 0.0,
            ramp_in: 0.0,
            ramp_out: 0.0,
            enabled: true,
            valid_end: -1,
            velocity: -1.0,
            modulation: 1.0,
            pitch_drift: 1.0,
            sung_pitch: 0.0,
        }
    }
}

fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > 1.0e-6 * b.abs().max(1.0)
}

impl Note {
    pub fn voiced(&self) -> bool {
        self.valid_end != 0
    }

    pub fn voiced_end(&self) -> i64 {
        if self.valid_end > self.orig_start {
            self.valid_end.min(self.orig_end)
        } else {
            self.orig_end
        }
    }

    /// The render differs from the source over this note.
    pub fn edited(&self, global_formant: f64) -> bool {
        differs(self.shift, 0.0)
            || differs(self.drift, 1.0)
            || differs(self.stretch, 1.0)
            || self.cur_start != self.orig_start
            || differs(self.volume, 1.0)
            || differs(self.formant * global_formant, 1.0)
            || !self.enabled
            || self.vib_period > 0.0
            || differs(self.trem_amp, 0.0)
            || differs(self.fade_in_gain, 1.0)
            || differs(self.fade_out_gain, 1.0)
            || differs(self.ramp_in, 0.0)
            || differs(self.ramp_out, 0.0)
            || differs(self.modulation, 1.0)
            || differs(self.pitch_drift, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub number: i32,
    pub time_warp: bool, // "CzplJTimelineWarpSource" (Newtime); otherwise Newtone
    pub file_path: Vec<u8>,
    pub notes: i32, // pitch objects ("NumOfPitches")
    pub frames: i64,
    pub self_bpm: f64,
    pub edited: bool,
    pub pitches: Vec<Note>,
    pub global_formant: f64,
    pub centre: f64,
    pub variation: f64,
    pub transition: f64,
    pub key: i32, // FL's KeyIdx; -1 = not known
    pub engine: i32,
    pub fine_split: bool,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            number: 0,
            time_warp: false,
            file_path: Vec::new(),
            notes: 0,
            frames: 0,
            self_bpm: 0.0,
            edited: false,
            pitches: Vec::new(),
            global_formant: 1.0,
            centre: 0.0,
            variation: 1.0,
            transition: 1.0,
            key: -1,
            engine: 0,
            fine_split: false,
        }
    }
}

// --- the saved state -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub version: i32, // Newtone 0, Newtime 1
    pub editor_width: i32,
    pub editor_height: i32,
    pub flags: u32, // bit 2: slave to host playback
    pub source_path: Vec<u8>,
    pub project_xml: Vec<u8>,
    pub tracks: Vec<Track>,
}

impl State {
    pub fn slave(&self) -> bool {
        self.flags & 4 != 0
    }

    pub fn edited(&self) -> bool {
        self.tracks.iter().any(|t| t.edited)
    }
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

fn i64_at(d: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

// Record 2: FL's VST-wrapper record around the engine's chunk, which is JUCE's binary XML ("VC2!", u32 size, text)
fn project_xml_of(d: &[u8]) -> Vec<u8> {
    let n = d.len();
    let mut i = 0;
    while i + 8 <= n {
        if &d[i..i + 4] == b"VC2!" {
            let size = i32_at(d, i + 4) as u32 as usize;
            let from = i + 8;
            let mut len = size.min(n - from);
            while len > 0 && d[from + len - 1] == 0 {
                len -= 1;
            }
            return d[from..from + len].to_vec();
        }
        i += 1;
    }
    Vec::new()
}

// --- the project XML (a byte scan, as in the C++) --------------------------------------------------------------------

// value of attribute `name` in the XML element starting at `tag` (up to its '>'); None = absent
fn attribute(xml: &[u8], tag: usize, name: &str) -> Option<Vec<u8>> {
    let end = find_byte(xml, tag, b'>');
    let mut key = Vec::with_capacity(name.len() + 3);
    key.push(b' ');
    key.extend_from_slice(name.as_bytes());
    key.extend_from_slice(b"=\"");
    let at = find_sub(xml, tag, &key)?;
    if let Some(end) = end {
        if at > end {
            return None;
        }
    }
    let from = at + key.len();
    let to = find_byte(xml, from, b'"')?;
    // the five XML entities JUCE writes
    const ENTITIES: [(&[u8], u8); 5] = [
        (b"&amp;", b'&'),
        (b"&lt;", b'<'),
        (b"&gt;", b'>'),
        (b"&quot;", b'"'),
        (b"&apos;", b'\''),
    ];
    let mut v = Vec::with_capacity(to - from);
    let mut i = from;
    while i < to {
        if xml[i] == b'&' {
            let mut done = false;
            for (e, c) in ENTITIES {
                if i + e.len() <= to && &xml[i..i + e.len()] == e {
                    v.push(c);
                    i += e.len();
                    done = true;
                    break;
                }
            }
            if done {
                continue;
            }
        }
        v.push(xml[i]);
        i += 1;
    }
    Some(v)
}

fn find_byte(haystack: &[u8], from: usize, b: u8) -> Option<usize> {
    (from..haystack.len()).find(|&i| haystack[i] == b)
}

fn find_sub(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (from..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

// strtod's prefix parse: the longest valid numeric prefix, else the fallback
fn strtod_prefix(v: &[u8]) -> Option<f64> {
    let s = std::str::from_utf8(v).ok()?;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    s[start..i].parse::<f64>().ok()
}

fn number(xml: &[u8], tag: usize, name: &str, fallback: f64) -> f64 {
    match attribute(xml, tag, name) {
        Some(v) => strtod_prefix(&v).unwrap_or(fallback),
        None => fallback,
    }
}

// the element names that start with `prefix` + digits, from `from` up to `limit`
fn elements(xml: &[u8], prefix: &str, from: usize, limit: usize) -> Vec<usize> {
    let mut open = Vec::with_capacity(prefix.len() + 1);
    open.push(b'<');
    open.extend_from_slice(prefix.as_bytes());
    let mut out = Vec::new();
    let mut at = from;
    while let Some(found) = find_sub(xml, at, &open) {
        if found >= limit {
            break;
        }
        if found + open.len() < xml.len() && xml[found + open.len()].is_ascii_digit() {
            out.push(found);
        }
        at = found + 1;
    }
    out
}

fn note_edited(xml: &[u8], tag: usize) -> bool {
    let n = |name: &str, fallback: f64| number(xml, tag, name, fallback);
    differs(n("fCurPitch", 0.0), n("fOrigPitch", 0.0))
        || differs(n("iCurLength", 0.0), n("iOrigLength", 0.0))
        || differs(n("iCurStartSamplePos", 0.0), n("iOrigStartSamplePos", 0.0))
        || differs(n("fCurVolume", 1.0), 1.0)
        || differs(n("fCurFormantFactor", 1.0), 1.0)
        || differs(n("fCurrentPitchOffset", 0.0), 0.0)
        || differs(n("fAdditionalPitchOffset", 0.0), 0.0)
        || differs(n("fDrift", 1.0), 1.0)
        || differs(n("fCurInvStretchFactor", 1.0), 1.0)
        || differs(n("fTremAmp", 0.0), 0.0)
        || differs(n("fVibAmpStart", 0.0), 0.0)
        || differs(n("fTimeVariationOffset", 0.0), 0.0)
        || differs(n("fRampIn", 0.0), 0.0)
        || differs(n("fRampOut", 0.0), 0.0)
        || n("bIsEnabled", 1.0) == 0.0
}

fn global_edited(xml: &[u8], tag: usize) -> bool {
    let n = |name: &str, fallback: f64| number(xml, tag, name, fallback);
    differs(n("GlobalTune", 0.0), 0.0)
        || differs(n("GlobalDrift", 1.0), 1.0)
        || differs(n("GlobalFormantShift", 1.0), 1.0)
        || differs(n("GlobalTimeVariation", 0.0), 0.0)
        || differs(n("GlobalTimeQuantize", 0.0), 0.0)
        || n("EnableTempoAdaption", 0.0) != 0.0
        || differs(n("PlaybackOffset", 0.0), 0.0)
}

fn read_tracks(s: &mut State) {
    let xml = s.project_xml.clone();
    let Some(tracks_at) = find_sub(&xml, 0, b"<Tracks") else {
        return;
    };
    let track_tags = elements(&xml, "Trk_", tracks_at, xml.len());
    let mut tracks = Vec::with_capacity(track_tags.len());
    for (k, &tag) in track_tags.iter().enumerate() {
        let limit = if k + 1 < track_tags.len() { track_tags[k + 1] } else { xml.len() };
        let mut t = Track::default();
        t.number = number(&xml, tag, "TrackNum", k as f64) as i32;
        t.time_warp = attribute(&xml, tag, "Type").map(|v| find_sub(&v, 0, b"TimelineWarp").is_some()).unwrap_or(false);
        t.file_path = attribute(&xml, tag, "FilePath").unwrap_or_default();

        if let Some(object) = find_sub(&xml, tag, b"<AudioObject") {
            if object < limit {
                t.frames = number(&xml, object, "OriginalFileLength", 0.0) as i64;
                t.self_bpm = number(&xml, object, "SelfBPM", 0.0);
                t.edited = global_edited(&xml, object);
                t.global_formant = number(&xml, object, "GlobalFormantShift", 1.0);
                t.key = number(&xml, object, "KeyIdx", -1.0) as i32;

                for note in elements(&xml, "Pitch_", object, limit) {
                    t.notes += 1;
                    t.edited = t.edited || note_edited(&xml, note);
                    let v = |name: &str, fallback: f64| number(&xml, note, name, fallback);
                    let mut p = Note::default();
                    p.orig_start = v("iOrigStartSamplePos", 0.0) as i64;
                    p.orig_end = v("iOrigEndSamplePos", p.orig_start as f64) as i64;
                    p.cur_start = v("iCurStartSamplePos", p.orig_start as f64) as i64;
                    p.cur_end = v("iCurEndSamplePos", p.orig_end as f64) as i64;
                    p.orig_pitch = v("fOrigPitch", 0.0);
                    p.shift = v("fCurrentPitchOffset", 0.0) + v("fAdditionalPitchOffset", 0.0);
                    p.stretch = v("fCurInvStretchFactor", 1.0);
                    p.volume = v("fCurVolume", 1.0);
                    p.formant = v("fCurFormantFactor", 1.0);
                    p.drift = v("fDrift", 1.0);
                    p.smooth_in = v("fPitchSmoothInTime", 0.0);
                    p.smooth_out = v("fPitchSmoothOutTime", 0.0);
                    p.orig_smooth_in = v("fOrigPitchSmoothInTime", p.smooth_in);
                    p.orig_smooth_out = v("fOrigPitchSmoothOutTime", p.smooth_out);
                    p.fade_in_time = v("fVolumeFadeInTime", 0.0);
                    p.fade_out_time = v("fVolumeFadeOutTime", 0.0);
                    p.fade_in_gain = v("fVolumeFadeInGain", 1.0);
                    p.fade_out_gain = v("fVolumeFadeOutGain", 1.0);
                    p.vib_period = v("fVibFreq", 0.0);
                    p.vib_amp_start = v("fVibAmpStart", 0.0);
                    p.vib_amp_end = v("fVibAmpEnd", 0.0);
                    p.trem_amp = v("fTremAmp", 0.0);
                    p.ramp_in = v("fRampIn", 0.0);
                    p.ramp_out = v("fRampOut", 0.0);
                    p.enabled = v("bIsEnabled", 1.0) != 0.0;
                    p.valid_end = v("iOrigValidNoteEnd", -1.0) as i64;
                    p.velocity = v("fOrigVelocity", -1.0);
                    if !p.stretch.is_finite() || p.stretch <= 0.0 {
                        p.stretch = 1.0;
                    }
                    t.pitches.push(p);
                }
            }
        }
        tracks.push(t);
    }
    s.tracks = tracks;
}

/// None = not a Newtone/Newtime state (wrong version, broken records, no options record).
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(d, 0);

    // Newtone loads versions <= 0, Newtime <= 1
    if s.version < 0 || s.version > 1 {
        return None;
    }

    // records: i32 id, i64 size, data
    let mut at = 4usize;
    let mut saw_options = false;
    while at + 12 <= d.len() {
        let id = i32_at(d, at);
        let size = i64_at(d, at + 4);
        at += 12;
        if size < 0 || size as u64 > (d.len() - at) as u64 {
            return None;
        }
        let p = at;
        let n = size as usize;
        match id {
            1 if n >= 12 => {
                s.editor_width = i32_at(d, p);
                s.editor_height = i32_at(d, p + 4);
                s.flags = i32_at(d, p + 8) as u32;
                saw_options = true;
            }
            2 => s.project_xml = project_xml_of(&d[p..p + n]),
            3 => s.source_path = d[p..p + n].to_vec(),
            _ => {}
        }
        at += n;
    }
    if at != d.len() || !saw_options {
        return None;
    }
    read_tracks(&mut s);
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    if !params.is_empty() {
        params[PARAM_SLAVE] = if s.slave() { 1.0 } else { 0.0 };
    }
}

pub fn param_text(param: usize, value: f32) -> String {
    if param == PARAM_SLAVE {
        if value >= 0.5 {
            "on".to_string()
        } else {
            "off".to_string()
        }
    } else {
        String::new()
    }
}

// --- LYNX's native track ("LXNT") ------------------------------------------------------------------------------------

pub const NATIVE_VERSION: u32 = 5; // 2: + the editor's knobs, the notes' pitch ramps and analysed smooth times;
// 3: + each note's voiced end and analysed velocity; 4: + the engine revision, each note's
// modulation / pitch drift; 5: + the analysis's "Separate close notes" (fineSplit)

struct NativeReader<'a> {
    d: &'a [u8],
    at: usize,
    ok: bool,
}

impl<'a> NativeReader<'a> {
    fn take<T>(&mut self, n: usize, f: impl Fn(&[u8]) -> T, zero: T) -> T {
        if self.at + n > self.d.len() {
            self.ok = false;
            return zero;
        }
        let v = f(&self.d[self.at..self.at + n]);
        self.at += n;
        v
    }
    fn get_u32(&mut self) -> u32 {
        self.take(4, |b| u32::from_le_bytes(b.try_into().unwrap()), 0)
    }
    fn get_i32(&mut self) -> i32 {
        self.take(4, |b| i32::from_le_bytes(b.try_into().unwrap()), 0)
    }
    fn get_i64(&mut self) -> i64 {
        self.take(8, |b| i64::from_le_bytes(b.try_into().unwrap()), 0)
    }
    fn get_f64(&mut self) -> f64 {
        self.take(8, |b| f64::from_le_bytes(b.try_into().unwrap()), 0.0)
    }
    fn get_u8(&mut self) -> u8 {
        self.take(1, |b| b[0], 0)
    }
}

fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// A track that uses nothing of version 4 is written as version 3, byte for byte as before;
/// version 5 only for a fine-split analysis.
pub fn write_native(track: &Track) -> Vec<u8> {
    let v4 = track.engine != 0
        || track.pitches.iter().any(|p| p.modulation != 1.0 || p.pitch_drift != 1.0);
    write_native_version(track, if track.fine_split { 5 } else if v4 { 4 } else { 3 })
}

/// The same in an older layout (clamped to 2…5: version 2 is what releases before round
/// natives190kj read, for "Save a copy").
pub fn write_native_version(track: &Track, version: u32) -> Vec<u8> {
    let version = version.clamp(2, NATIVE_VERSION);
    let mut out = b"LXNT".to_vec();
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&track.frames.to_le_bytes());
    put_f64(&mut out, track.global_formant);
    put_f64(&mut out, track.centre);
    put_f64(&mut out, track.variation);
    put_f64(&mut out, track.transition);
    if version >= 3 {
        out.extend_from_slice(&track.key.to_le_bytes());
    }
    if version >= 4 {
        out.extend_from_slice(&track.engine.to_le_bytes());
    }
    if version >= 5 {
        out.push(if track.fine_split { 1 } else { 0 });
    }
    out.extend_from_slice(&(track.pitches.len() as u32).to_le_bytes());
    for p in &track.pitches {
        for v in [p.orig_start, p.orig_end, p.cur_start, p.cur_end] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [
            p.orig_pitch, p.shift, p.stretch, p.volume, p.formant, p.drift, p.smooth_in, p.smooth_out, p.fade_in_time,
            p.fade_out_time, p.fade_in_gain, p.fade_out_gain, p.vib_period, p.vib_amp_start, p.vib_amp_end, p.trem_amp,
        ] {
            put_f64(&mut out, v);
        }
        out.push(if p.enabled { 1 } else { 0 });
        put_f64(&mut out, p.ramp_in);
        put_f64(&mut out, p.ramp_out);
        put_f64(&mut out, p.orig_smooth_in);
        put_f64(&mut out, p.orig_smooth_out);
        if version >= 3 {
            out.extend_from_slice(&p.valid_end.to_le_bytes());
            put_f64(&mut out, p.velocity);
        }
        if version >= 4 {
            put_f64(&mut out, p.modulation);
            put_f64(&mut out, p.pitch_drift);
            put_f64(&mut out, p.sung_pitch);
        }
    }
    out
}

/// The layout version of a state ("LXNT"; 0: not one).
pub fn native_version_of(state: &[u8]) -> u32 {
    if state.len() >= 8 && &state[0..4] == b"LXNT" {
        u32::from_le_bytes(state[4..8].try_into().unwrap())
    } else {
        0
    }
}

pub fn parse_native(state: &[u8]) -> Option<Track> {
    if state.len() < 8 || &state[0..4] != b"LXNT" {
        return None;
    }
    let mut r = NativeReader { d: state, at: 4, ok: true };
    let version = r.get_u32();
    if !(1..=NATIVE_VERSION).contains(&version) {
        return None;
    }
    let mut t = Track::default();
    t.frames = r.get_i64();
    t.global_formant = r.get_f64();
    if version >= 2 {
        t.centre = r.get_f64();
        t.variation = r.get_f64();
        t.transition = r.get_f64();
    }
    if version >= 3 {
        t.key = r.get_i32();
    }
    if version >= 4 {
        t.engine = r.get_i32();
    }
    if version >= 5 {
        t.fine_split = r.get_u8() != 0;
    }
    let count = r.get_u32();
    if !r.ok || count > 100000 {
        return None;
    }
    for _ in 0..count {
        if !r.ok {
            break;
        }
        let mut p = Note::default();
        p.orig_start = r.get_i64();
        p.orig_end = r.get_i64();
        p.cur_start = r.get_i64();
        p.cur_end = r.get_i64();
        p.orig_pitch = r.get_f64();
        p.shift = r.get_f64();
        p.stretch = r.get_f64();
        p.volume = r.get_f64();
        p.formant = r.get_f64();
        p.drift = r.get_f64();
        p.smooth_in = r.get_f64();
        p.smooth_out = r.get_f64();
        p.fade_in_time = r.get_f64();
        p.fade_out_time = r.get_f64();
        p.fade_in_gain = r.get_f64();
        p.fade_out_gain = r.get_f64();
        p.vib_period = r.get_f64();
        p.vib_amp_start = r.get_f64();
        p.vib_amp_end = r.get_f64();
        p.trem_amp = r.get_f64();
        p.enabled = r.get_u8() != 0;
        if version >= 2 {
            p.ramp_in = r.get_f64();
            p.ramp_out = r.get_f64();
            p.orig_smooth_in = r.get_f64();
            p.orig_smooth_out = r.get_f64();
        } else {
            p.orig_smooth_in = p.smooth_in;
            p.orig_smooth_out = p.smooth_out;
        }
        if version >= 3 {
            p.valid_end = r.get_i64();
            p.velocity = r.get_f64();
        }
        if version >= 4 {
            p.modulation = r.get_f64();
            p.pitch_drift = r.get_f64();
            p.sung_pitch = r.get_f64();
        }
        t.pitches.push(p);
    }
    if !r.ok || r.at != state.len() {
        return None;
    }
    t.notes = t.pitches.len() as i32;
    t.edited = t.pitches.iter().any(|p| p.edited(t.global_formant));
    Some(t)
}

/// The track a slot's state describes: LYNX's own, or the first Newtone track of FL's state.
pub fn track_of(state: &[u8]) -> Option<Track> {
    if let Some(t) = parse_native(state) {
        return Some(t);
    }
    let s = parse(state)?;
    let first = s.tracks.first()?;
    if first.time_warp {
        return None;
    }
    Some(first.clone())
}

// --- Newtime warp ("LXNW") -------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WarpMarker {
    pub source: i64,
    pub output: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarpMap {
    pub frames: i64,
    pub markers: Vec<WarpMarker>,
}

pub fn write_warp(map: &WarpMap) -> Vec<u8> {
    let mut out = b"LXNW".to_vec();
    out.extend(WARP_VERSION.to_le_bytes());
    out.extend(map.frames.to_le_bytes());
    out.extend((map.markers.len() as u32).to_le_bytes());
    for m in &map.markers {
        out.extend(m.source.to_le_bytes());
        out.extend(m.output.to_le_bytes());
    }
    out
}

pub fn parse_warp(state: &[u8]) -> Option<WarpMap> {
    if state.len() < 8 || &state[0..4] != b"LXNW" {
        return None;
    }
    let mut at = 4usize;
    let mut ok = true;
    let get32 = |at: &mut usize, ok: &mut bool| -> u32 {
        if *at + 4 > state.len() {
            *ok = false;
            return 0;
        }
        let v = u32::from_le_bytes(state[*at..*at + 4].try_into().unwrap());
        *at += 4;
        v
    };
    if get32(&mut at, &mut ok) != WARP_VERSION {
        return None;
    }
    let mut m = WarpMap::default();
    if at + 8 > state.len() {
        return None;
    }
    m.frames = i64_at(state, at);
    at += 8;
    let count = get32(&mut at, &mut ok);
    if !ok || count > 100000 {
        return None;
    }
    for _ in 0..count {
        if !ok {
            break;
        }
        if at + 16 > state.len() {
            ok = false;
            break;
        }
        let w = WarpMarker { source: i64_at(state, at), output: i64_at(state, at + 8) };
        at += 16;
        // (markers must increase on both axes)
        if w.source <= 0
            || w.output <= 0
            || m.markers.last().map(|b| w.source <= b.source || w.output <= b.output).unwrap_or(false)
        {
            return None;
        }
        m.markers.push(w);
    }
    if !ok || at != state.len() {
        return None;
    }
    Some(m)
}

// the markers with the implicit start and end ones: (source, output) points, increasing
fn warp_points(map: &WarpMap, frames: i64) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    for m in &map.markers {
        // (a marker at the very end: FL's last segment end)
        if (m.source as f64) <= frames as f64 && (m.source as f64) > pts.last().unwrap().0 && (m.output as f64) > pts.last().unwrap().1 {
            pts.push((m.source as f64, m.output as f64));
        }
    }
    let last = *pts.last().unwrap();
    let prev = pts[pts.len().saturating_sub(2)];
    let slope = if pts.len() >= 2 {
        (last.1 - prev.1) / (last.0 - prev.0).max(1.0)
    } else {
        1.0
    };
    if (frames as f64) > last.0 {
        pts.push((frames as f64, last.1 + slope * (frames as f64 - last.0)));
    }
    pts
}

pub fn warped_length(map: &WarpMap, frames: i64) -> i64 {
    warp_points(map, frames).last().unwrap().1.round() as i64
}

pub fn warp_to_output(map: &WarpMap, frames: i64, source: f64) -> f64 {
    let pts = warp_points(map, frames);
    for i in 1..pts.len() {
        if source <= pts[i].0 || i + 1 == pts.len() {
            let (a, b) = (pts[i - 1], pts[i]);
            return a.1 + (source - a.0) * (b.1 - a.1) / (b.0 - a.0).max(1.0e-9);
        }
    }
    source
}

pub fn warp_to_source(map: &WarpMap, frames: i64, output: f64) -> f64 {
    let pts = warp_points(map, frames);
    for i in 1..pts.len() {
        if output <= pts[i].1 || i + 1 == pts.len() {
            let (a, b) = (pts[i - 1], pts[i]);
            return a.0 + (output - a.1) * (b.0 - a.0) / (b.1 - a.1).max(1.0e-9);
        }
    }
    output
}

/// FL's Newtime warp: a TimelineWarp track's segments become the markers
/// (each segment's source start → its output start, and the last one's end).
pub fn warp_from_track(track: &Track) -> Option<WarpMap> {
    if !track.time_warp || track.pitches.is_empty() {
        return None;
    }
    let mut m = WarpMap {
        frames: if track.frames > 0 { track.frames } else { track.pitches.last().unwrap().orig_end },
        markers: Vec::new(),
    };
    let add = |m: &mut WarpMap, source: i64, output: i64| {
        if source <= 0 || output <= 0 {
            return;
        }
        if m.markers.last().map(|b| source <= b.source || output <= b.output).unwrap_or(false) {
            return;
        }
        m.markers.push(WarpMarker { source, output });
    };
    for p in &track.pitches {
        add(&mut m, p.orig_start, p.cur_start);
    }
    let last = track.pitches.last().unwrap();
    add(&mut m, last.orig_end, last.cur_end);
    Some(m)
}

/// The warp a slot's state describes: LYNX's own ("LXNW") or the first Newtime track of FL's state.
pub fn warp_of(state: &[u8]) -> Option<WarpMap> {
    if let Some(native) = parse_warp(state) {
        return Some(native);
    }
    if let Some(s) = parse(state) {
        for t in &s.tracks {
            if t.time_warp {
                return warp_from_track(t);
            }
        }
    }
    None
}

/// FL Newtone / Newtime's Snap to grid: moved to the nearest line of beat / division
/// at the song tempo, counted from the sample's start; division <= 0 = Off.
pub fn snap_to_beat_grid(position: i64, sample_rate: f64, bpm: f64, division: i32) -> i64 {
    if division <= 0 || sample_rate <= 0.0 || bpm <= 0.0 {
        return position;
    }
    let step = sample_rate * 60.0 / bpm / division as f64;
    ((position as f64 / step).round() * step).round() as i64
}

// --- the editor's note tools (pure note operations) ------------------------------------------------------------------

fn chosen_indices(len: usize, which: &[i32]) -> Vec<usize> {
    if which.is_empty() {
        (0..len).collect()
    } else {
        which.iter().filter(|&&k| k >= 0 && (k as usize) < len).map(|&k| k as usize).collect()
    }
}

fn refresh_edited(t: &mut Track) {
    t.notes = t.pitches.len() as i32;
    let gf = t.global_formant;
    t.edited = t.pitches.iter().any(|p| p.edited(gf));
}

/// Cut mode: note k becomes two at output sample `at` (strictly inside it); the halves keep every edit.
/// `pitch_of` gives the source's median pitch over a source range (each half's origPitch); None keeps the note's.
pub fn split_note(track: &mut Track, k: usize, at: i64, pitch_of: Option<&dyn Fn(i64, i64) -> f64>) -> bool {
    if k >= track.pitches.len() {
        return false;
    }
    let p = &track.pitches[k];
    if at <= p.cur_start || at >= p.cur_end {
        return false;
    }
    if p.orig_end - 1 < p.orig_start + 1 {
        return false;
    }
    let src = (p.orig_start + ((at - p.cur_start) as f64 * p.stretch).round() as i64).clamp(p.orig_start + 1, p.orig_end - 1);
    if src <= p.orig_start || src >= p.orig_end {
        return false;
    }
    let mut b = track.pitches[k].clone();
    track.pitches[k].cur_end = at;
    track.pitches[k].orig_end = src;
    b.cur_start = at;
    b.orig_start = src;
    // the cut is a hard boundary: no pitch ramp across it, and each half's own ramps stay at its outer end
    track.pitches[k].ramp_out = 0.0;
    b.ramp_in = 0.0;
    if let Some(f) = pitch_of {
        let (a_start, a_end) = (track.pitches[k].orig_start, track.pitches[k].orig_end);
        let v = f(a_start, a_end);
        if v > 0.0 {
            track.pitches[k].orig_pitch = v;
        }
        let v = f(b.orig_start, b.orig_end);
        if v > 0.0 {
            b.orig_pitch = v;
        }
        // (the shift stays: each half sounds as before; origPitch is what the editor shows and snaps)
    }
    track.pitches.insert(k + 1, b);
    refresh_edited(track);
    true
}

/// Glue: note k joins the note before it (adjacent in the source and in time, same stretch);
/// the joined note keeps the earlier one's edits, its pitch = the length-weighted mean.
pub fn glue_note(track: &mut Track, k: usize) -> bool {
    if k == 0 || k >= track.pitches.len() {
        return false;
    }
    {
        let a = &track.pitches[k - 1];
        let b = &track.pitches[k];
        if a.cur_end != b.cur_start || a.orig_end != b.orig_start || differs(a.stretch, b.stretch) {
            return false;
        }
    }
    let (la, lb) = {
        let a = &track.pitches[k - 1];
        let b = &track.pitches[k];
        ((a.orig_end - a.orig_start) as f64, (b.orig_end - b.orig_start) as f64)
    };
    let b = track.pitches[k].clone();
    let a = &mut track.pitches[k - 1];
    if a.orig_pitch > 0.0 && b.orig_pitch > 0.0 && la + lb > 0.0 {
        a.orig_pitch = (a.orig_pitch * la + b.orig_pitch * lb) / (la + lb);
    }
    a.cur_end = b.cur_end;
    a.orig_end = b.orig_end;
    a.ramp_out = b.ramp_out;
    a.smooth_out = b.smooth_out;
    a.orig_smooth_out = b.orig_smooth_out;
    track.pitches.remove(k);
    refresh_edited(track);
    true
}

/// Center: every chosen note lands on its semitone by `amount` (0 = as sung, 1 = exactly), keeping the
/// semitone it was moved to.
pub fn apply_centre(track: &mut Track, amount: f64, which: &[i32]) {
    let amount = amount.clamp(0.0, 1.0);
    // (engine 1: the note's sung centre instead of FL's origPitch)
    let natural = track.engine >= 1;
    for idx in chosen_indices(track.pitches.len(), which) {
        let p = &mut track.pitches[idx];
        if p.orig_pitch <= 0.0 {
            continue;
        }
        let pitch = if natural && p.sung_pitch > 0.0 { p.sung_pitch } else { p.orig_pitch };
        let target = (pitch + p.shift).round(); // the semitone the note is on now
        let detune = pitch - pitch.round(); // how far it was sung from its own semitone
        p.shift = target - pitch + (1.0 - amount) * detune;
    }
    if which.is_empty() {
        track.centre = amount;
    }
    refresh_edited(track);
}

/// Variation: their drift (0 = flat, 1 = as sung; FL's knob goes to 200 %).
pub fn apply_variation(track: &mut Track, amount: f64, which: &[i32]) {
    let amount = amount.clamp(0.0, 2.0);
    for idx in chosen_indices(track.pitches.len(), which) {
        track.pitches[idx].drift = amount;
    }
    if which.is_empty() {
        track.variation = amount;
    }
    refresh_edited(track);
}

/// Transition: their smooth times = analysed × factor.
pub fn apply_transition(track: &mut Track, factor: f64, which: &[i32]) {
    let factor = factor.clamp(0.0, 2.0);
    for idx in chosen_indices(track.pitches.len(), which) {
        let p = &mut track.pitches[idx];
        p.smooth_in = p.orig_smooth_in * factor;
        p.smooth_out = p.orig_smooth_out * factor;
    }
    if which.is_empty() {
        track.transition = factor;
    }
    refresh_edited(track);
}

/// Pitch modulation (vibrato: the fast deviation), 0 = removed, 1 = as sung, 2 = doubled.
pub fn apply_modulation(track: &mut Track, amount: f64, which: &[i32]) {
    let amount = amount.clamp(0.0, 2.0);
    for idx in chosen_indices(track.pitches.len(), which) {
        track.pitches[idx].modulation = amount;
    }
    refresh_edited(track);
}

/// Pitch drift (the slow deviation), 0 = removed, 1 = as sung, 2 = doubled.
pub fn apply_pitch_drift(track: &mut Track, amount: f64, which: &[i32]) {
    let amount = amount.clamp(0.0, 2.0);
    for idx in chosen_indices(track.pitches.len(), which) {
        track.pitches[idx].pitch_drift = amount;
    }
    refresh_edited(track);
}

/// Correct pitch (Melodyne's macro): centre `centre` and drift `drift` amounts, 0..1, vibrato kept.
pub fn correct_pitch(track: &mut Track, centre: f64, drift: f64, which: &[i32]) {
    apply_centre(track, centre, which);
    apply_pitch_drift(track, 1.0 - drift.clamp(0.0, 1.0), which);
}

/// The nearest allowed note to `pitch` (MIDI) in a scale: `mask` bit n = pitch class (key + n) % 12 allowed;
/// 0xFFF = chromatic. Ties go down.
pub fn nearest_in_scale(pitch: f64, key: i32, mask_in: u16) -> f64 {
    let mut mask = mask_in & 0xFFF;
    if mask == 0 {
        mask = 0xFFF;
    }
    let base = pitch.floor();
    let mut best = pitch.round();
    let mut dist = 1.0e9;
    for d in -12..=12 {
        let m = base + d as f64;
        let cls = (((m as i32 - key) % 12) + 12) % 12;
        if (mask >> cls) & 1 == 0 {
            continue;
        }
        let e = (m - pitch).abs();
        if e < dist - 1.0e-9 {
            best = m;
            dist = e;
        }
    }
    best
}

/// Snap to scale: the chosen notes move to the nearest allowed note (whole semitones, the sung detune removed).
pub fn snap_to_scale(track: &mut Track, key: i32, mask: u16, which: &[i32]) {
    for idx in chosen_indices(track.pitches.len(), which) {
        let p = &mut track.pitches[idx];
        if p.orig_pitch > 0.0 {
            p.shift = nearest_in_scale(p.orig_pitch + p.shift, key, mask) - p.orig_pitch;
        }
    }
    refresh_edited(track);
}

/// The track's notes as a score: enabled voiced notes, key = the semitone they sound at, times in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScoreNote {
    pub start: f64,
    pub length: f64,
    pub key: i32,
    pub velocity: f32,
}

impl Default for ScoreNote {
    fn default() -> Self {
        Self { start: 0.0, length: 0.0, key: 60, velocity: 0.78 }
    }
}

pub fn score(track: &Track, sample_rate: f64) -> Vec<ScoreNote> {
    let mut out = Vec::new();
    if sample_rate <= 0.0 {
        return out;
    }
    for p in &track.pitches {
        if p.enabled && p.voiced() && p.orig_pitch > 0.0 && p.cur_end > p.cur_start {
            // (a note's voiced part; the silence FL's analysis gives it after its voice is not in the score)
            let end = (p.cur_end as f64).min(p.cur_start as f64 + (p.voiced_end() - p.orig_start) as f64 / p.stretch.max(1.0e-9));
            out.push(ScoreNote {
                start: p.cur_start as f64 / sample_rate,
                length: (1.0f64).max(end - p.cur_start as f64) / sample_rate,
                key: ((p.orig_pitch + p.shift).round() as i32).clamp(0, 127),
                velocity: (0.78 * p.volume).clamp(0.0, 1.0) as f32,
            });
        }
    }
    out
}

/// A note the pitch analysis found (Edison's "Convert to score and dump to piano roll"): source frames, [start, end).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedNote {
    pub start: i64,
    pub end: i64,
    pub key: i32,
    pub velocity: f32,
}

impl Default for DetectedNote {
    fn default() -> Self {
        Self { start: 0, end: 0, key: 60, velocity: 1.0 }
    }
}

/// Puts detected notes into the selected channel of the current pattern, replacing that channel's notes there.
/// Position = frames / rate × tempo / 60 × PPQ (rounded); notes of 3 ticks or less at FL's PPQ 96 are left out
/// (LYNX: 30 ticks at PPQ 960). Returns how many notes went in.
pub fn dump_score(song: &mut Song, channel: i32, notes: &[DetectedNote], sample_rate: f64) -> i32 {
    if sample_rate <= 0.0 || channel < 0 {
        return 0;
    }
    if song.patterns.is_empty() {
        song.patterns.push(Pattern::default());
    }
    song.current_pattern = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1);
    let ticks_per_frame = song.bpm / 60.0 * PPQ as f64 / sample_rate;
    let shortest = 3 * PPQ / 96;
    let pattern = song.active_pattern_mut();
    pattern.notes.edit().retain(|n| n.channel != channel);
    let mut count = 0;
    for d in notes {
        let start = ((d.start as f64 * ticks_per_frame).round() as i64).max(0);
        let end = ((d.end as f64 * ticks_per_frame).round() as i64).max(0);
        if end - start <= shortest {
            continue;
        }
        let mut n = SongNote::default();
        n.start = start;
        n.length = end - start;
        n.channel = channel;
        n.key = d.key;
        n.velocity = d.velocity.clamp(0.0, 1.0);
        pattern.notes.push(n);
        count += 1;
    }
    pattern.sort_notes();
    count
}

/// The key of a track's notes as FL's KeyIdx (0-11 C..B major, 12-23 C..B minor): Krumhansl-Schmuckler on the
/// voiced notes' pitch classes weighted by length; -1 without voiced notes.
pub fn detect_key(track: &Track) -> i32 {
    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let mut h = [0.0f64; 12];
    let mut any = false;
    for p in &track.pitches {
        if p.voiced() && p.orig_pitch > 0.0 {
            let k = p.orig_pitch.round() as i32;
            h[(((k % 12) + 12) % 12) as usize] += (p.voiced_end() - p.orig_start) as f64;
            any = true;
        }
    }
    if !any {
        return -1;
    }
    let corr = |prof: &[f64; 12], tonic: i32| -> f64 {
        let mx = h.iter().sum::<f64>() / 12.0;
        let my = prof.iter().sum::<f64>() / 12.0;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let x = h[((i as i32 + tonic) % 12) as usize] - mx;
            let y = prof[i] - my;
            sxy += x * y;
            sxx += x * x;
            syy += y * y;
        }
        if sxx > 0.0 && syy > 0.0 {
            sxy / (sxx * syy).sqrt()
        } else {
            -2.0
        }
    };
    let mut best = 0;
    let mut best_score = -3.0;
    for k in 0..24 {
        let r = if k < 12 { corr(&MAJOR, k % 12) } else { corr(&MINOR, k % 12) };
        if r > best_score {
            best_score = r;
            best = k;
        }
    }
    best
}

/// A key's scale as a Snap-to-scale mask (bits from the key's tonic; natural minor for 12-23).
pub fn key_scale_mask(key: i32) -> u16 {
    if key < 0 {
        0xFFF
    } else if key < 12 {
        0b101010110101
    } else {
        0b010110101101
    }
}

/// Select time around selection: the output time [start, end) the chosen notes take (their voiced parts).
pub fn time_around(track: &Track, which: &[i32]) -> (i64, i64) {
    let (mut a, mut b) = (-1i64, -1i64);
    for &k in which {
        if k < 0 || k as usize >= track.pitches.len() {
            continue;
        }
        let p = &track.pitches[k as usize];
        let end = p.cur_start + ((p.voiced_end() - p.orig_start) as f64 / p.stretch.max(1.0e-9)).round() as i64;
        a = if a < 0 { p.cur_start } else { a.min(p.cur_start) };
        b = b.max(p.cur_end.min(end));
    }
    (a, b)
}

/// The voiced notes that overlap output time [a, b) (Select before / after current selection).
pub fn notes_in(track: &Track, a: i64, b: i64) -> Vec<i32> {
    track
        .pitches
        .iter()
        .enumerate()
        .filter(|(_, p)| p.voiced() && p.cur_start < b && p.cur_end > a)
        .map(|(k, _)| k as i32)
        .collect()
}

/// Quantize time: the chosen notes' starts (all when none) moved to the nearest line of a grid of `grid`
/// output samples; the note before a joined one ends there; both keep their audio, stretched to the new lengths.
pub fn quantize_time(track: &mut Track, which: &[i32], grid: f64) {
    if !(grid > 0.0) {
        return;
    }
    for k in chosen_indices(track.pitches.len(), which) {
        if k == 0 || !track.pitches[k].voiced() {
            continue; // (the first note keeps the file's start)
        }
        let to = ((track.pitches[k].cur_start as f64 / grid).round() * grid).round() as i64;
        let joined = track.pitches[k - 1].cur_end == track.pitches[k].cur_start;
        let (lo, hi) = (track.pitches[k - 1].cur_start + 1, track.pitches[k].cur_end - 1);
        if to < lo || to > hi {
            continue;
        }
        track.pitches[k].cur_start = to;
        if joined {
            track.pitches[k - 1].cur_end = to;
        }
        for q in [k - 1, k] {
            let p = &mut track.pitches[q];
            let out_len = (p.cur_end - p.cur_start).max(1);
            p.stretch = (p.orig_end - p.orig_start) as f64 / out_len as f64;
            if (p.stretch - 1.0).abs() < 1.0e-9 {
                p.stretch = 1.0;
            }
        }
    }
    let gf = track.global_formant;
    track.edited = track.pitches.iter().any(|p| p.edited(gf));
}

/// Sync: every note placed and stretched by `ratio` (output length / source length; 1 = as recorded), pitch kept.
pub fn stretch_all(track: &mut Track, ratio: f64) {
    if !(ratio > 0.0) || !ratio.is_finite() {
        return;
    }
    for p in &mut track.pitches {
        p.cur_start = (p.orig_start as f64 * ratio).round() as i64;
        p.cur_end = (p.orig_end as f64 * ratio).round() as i64;
        if p.cur_end < p.cur_start + 1 {
            p.cur_end = p.cur_start + 1;
        }
        p.stretch = if (ratio - 1.0).abs() < 1.0e-12 {
            1.0
        } else {
            (p.orig_end - p.orig_start) as f64 / (p.cur_end - p.cur_start) as f64
        };
    }
    let gf = track.global_formant;
    track.edited = track.pitches.iter().any(|p| p.edited(gf));
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::EffectKind;

    // The state builder of tests/tests.cpp (namespace newtonetest): options, wrapper record, source path.
    fn put32(b: &mut Vec<u8>, v: i32) {
        b.extend(v.to_le_bytes());
    }
    fn put64(b: &mut Vec<u8>, v: i64) {
        b.extend(v.to_le_bytes());
    }
    fn record(b: &mut Vec<u8>, id: i32, d: &[u8]) {
        put32(b, id);
        put64(b, d.len() as i64);
        b.extend_from_slice(d);
    }
    fn fl_state(version: i32, flags: u32, xml: &str, source: &str) -> Vec<u8> {
        let mut b = Vec::new();
        let mut r1 = Vec::new();
        put32(&mut b, version);
        put32(&mut r1, 727);
        put32(&mut r1, 582);
        put32(&mut r1, flags as i32);
        r1.resize(0x28, 0);
        record(&mut b, 1, &r1);
        let mut chunk = b"VC2!".to_vec();
        put32(&mut chunk, xml.len() as i32 + 1);
        chunk.extend_from_slice(xml.as_bytes());
        chunk.push(0);
        let mut r2 = Vec::new();
        put32(&mut r2, -9);
        r2.push(0x0c);
        put32(&mut r2, -2);
        put64(&mut r2, chunk.len() as i64);
        put32(&mut r2, 0);
        r2.extend_from_slice(&chunk);
        record(&mut b, 2, &r2);
        record(&mut b, 3, source.as_bytes());
        record(&mut b, 4, &[0u8; 12]);
        record(&mut b, 5, &[0u8; 16]);
        record(&mut b, 6, &[0u8; 32]);
        b
    }
    fn xml_with_track(edited: bool) -> &'static str {
        if edited {
            "<NewToneProject NumOfTracks=\"1\"><Tracks><Trk_0 TrackNum=\"0\" Type=\"class CzplJPositionablePSOLASource\" \
             FilePath=\"C:\\tmp\\a&amp;b.wav\"><AudioObject SelfBPM=\"120.0\" OriginalFileLength=\"1000\" GlobalTune=\"0.0\">\
             <Pitch_0 fOrigPitch=\"60.0\" fCurPitch=\"60.0\" iOrigLength=\"500\" iCurLength=\"500\"/>\
             <Pitch_1 fOrigPitch=\"62.0\" fCurPitch=\"64.0\" iOrigLength=\"500\" iCurLength=\"500\"/></AudioObject></Trk_0></Tracks></NewToneProject>"
        } else {
            "<NewToneProject NumOfTracks=\"1\"><Tracks><Trk_0 TrackNum=\"0\" Type=\"class CzplJTimelineWarpSource\" \
             FilePath=\"x.wav\"><AudioObject SelfBPM=\"80.0\" OriginalFileLength=\"1000\">\
             <Pitch_0 fOrigPitch=\"60.0\" fCurPitch=\"60.0\" fCurVolume=\"1.0\"/></AudioObject></Trk_0></Tracks></NewToneProject>"
        }
    }

    // FL's Newtime XML of tests/Ntt167Tests.inc: three segments, the second marker moved `moved` later.
    fn newtime_xml(moved: i64) -> String {
        let seg = |k: i32, os: i64, oe: i64, cs: i64, ce: i64| {
            format!(
                "<Pitch_{k} bIsEnabled=\"1\" fOrigPitch=\"60.0\" iOrigStartSamplePos=\"{os}\" iOrigEndSamplePos=\"{oe}\" \
                 iCurStartSamplePos=\"{cs}\" iCurEndSamplePos=\"{ce}\" fCurInvStretchFactor=\"{}\"/>",
                (oe - os) as f64 / (ce - cs) as f64
            )
        };
        format!(
            "<NewToneProject NumOfTracks=\"1\"><Tracks><Trk_0 TrackNum=\"0\" Type=\"class CzplJTimelineWarpSource\" FilePath=\"x.wav\">\
             <AudioObject SelfBPM=\"120.0\" OriginalFileLength=\"3000\" NumOfPitches=\"3\">{}",
            seg(0, 0, 1000, 0, 1000) + &seg(1, 1000, 2000, 1000, 2000 + moved) + &seg(2, 2000, 3000, 2000 + moved, 3000)
        ) + "</AudioObject></Trk_0></Tracks></NewToneProject>"
    }

    // Derived from tests/tests.cpp TEST (newtone_state)
    #[test]
    fn newtone_state() {
        let a = parse(&fl_state(0, 5, xml_with_track(true), "%FLStudioUserData%\\vox.wav")).expect("newtone v0");
        assert_eq!(a.version, 0);
        assert_eq!(a.editor_width, 727);
        assert_eq!(a.editor_height, 582);
        assert!(a.slave());
        assert_eq!(a.source_path, b"%FLStudioUserData%\\vox.wav".to_vec());
        assert_eq!(a.tracks.len(), 1);
        assert_eq!(a.tracks[0].notes, 2);
        assert_eq!(a.tracks[0].frames, 1000);
        assert!(!a.tracks[0].time_warp);
        assert_eq!(a.tracks[0].file_path, b"C:\\tmp\\a&b.wav".to_vec());
        assert_eq!(a.tracks[0].self_bpm, 120.0);
        assert!(a.tracks[0].edited && a.edited()); // note 1 moved from 62 to 64

        let b = parse(&fl_state(1, 0x41, xml_with_track(false), "")).expect("newtime v1");
        assert!(!b.slave() && b.source_path.is_empty());
        assert_eq!(b.tracks.len(), 1);
        assert!(b.tracks[0].time_warp && !b.edited());

        // an empty project, as the installation's presets
        let c = parse(&fl_state(0, 1, "<NewToneProject NumOfTracks=\"0\"><Tracks/></NewToneProject>", "")).expect("empty");
        assert!(c.tracks.is_empty());

        // broken: other version, truncated record, no options record
        assert!(parse(&fl_state(2, 1, "", "")).is_none());
        let mut cut = fl_state(0, 1, xml_with_track(true), "");
        cut.truncate(cut.len() - 3);
        assert!(parse(&cut).is_none());
        assert!(parse(&[0, 0, 0, 0]).is_none());

        // the FL import keeps the state and takes the slave switch as the editable parameter
        let raw = fl_state(0, 5, xml_with_track(false), "");
        let slot = crate::fl_effects::effect_from_fl("Newtone", &raw, 120.0).expect("newtone slot");
        assert_eq!(slot.kind, EffectKind::Newtone);
        assert_eq!(slot.state.as_slice(), raw.as_slice());
        assert_eq!(slot.params[0], 1.0);
        let slot2 = crate::fl_effects::effect_from_fl("Newtime", &fl_state(1, 0x41, xml_with_track(false), ""), 120.0).expect("newtime slot");
        assert_eq!(slot2.kind, EffectKind::Newtime);
        assert_eq!(slot2.params[0], 0.0);
        assert_eq!(param_text(0, 1.0), "on");
        assert_eq!(param_text(0, 0.0), "off");
        assert_eq!(param_text(1, 1.0), "");

        // garbage still yields the slot, with the default (slave off) parameter
        let broken = crate::fl_effects::effect_from_fl("Newtone", &[1, 2, 3], 120.0).expect("broken slot");
        assert_eq!(broken.kind, EffectKind::Newtone);
        assert_eq!(broken.params[0], 0.0);
        assert!(broken.state.as_slice().is_empty());
    }

    fn one_note_track() -> Track {
        let mut p = Note::default();
        p.orig_start = 0;
        p.orig_end = 44100;
        p.cur_start = 0;
        p.cur_end = 44100;
        p.orig_pitch = 57.0;
        let mut t = Track::default();
        t.frames = 44100;
        t.pitches = vec![p];
        t
    }

    // Derived from FlNewt165Tests.inc (flnewt165_newtone_fl_fields_and_native_v2),
    // Natives190kjNewtoneTests.inc (natives190kj_newtone_native_v3_and_old_states),
    // Newtone190lmTests.inc (layout selection) and Natives142Tests.inc (trackOf)
    #[test]
    fn native_lxnt_roundtrips_and_versions() {
        let mut t = one_note_track();
        t.centre = 0.5;
        t.variation = 0.25;
        t.transition = 1.5;
        t.key = 9;
        t.pitches[0].ramp_in = 2.0;
        t.pitches[0].orig_smooth_in = 1234.0;
        t.pitches[0].valid_end = 40000;
        t.pitches[0].velocity = 0.8;

        // a plain track is layout 3 and keeps the voiced end / velocity and the key
        let bytes = write_native(&t);
        assert_eq!(native_version_of(&bytes), 3);
        let back = parse_native(&bytes).expect("v3 parses");
        assert_eq!(back.centre, 0.5);
        assert_eq!(back.variation, 0.25);
        assert_eq!(back.transition, 1.5);
        assert_eq!(back.key, 9);
        assert_eq!(back.notes, 1);
        assert_eq!(back.pitches[0].ramp_in, 2.0);
        assert_eq!(back.pitches[0].orig_smooth_in, 1234.0);
        assert_eq!(back.pitches[0].valid_end, 40000);
        assert_eq!(back.pitches[0].velocity, 0.8);
        assert_eq!(write_native(&back), bytes); // byte-exact round trip

        // layout 2 (a down-version copy): knobs and ramps kept, the v3 fields back to defaults
        let old = parse_native(&write_native_version(&t, 2)).expect("v2 parses");
        assert_eq!(old.key, -1);
        assert_eq!(old.centre, 0.5);
        assert_eq!(old.pitches[0].ramp_in, 2.0);
        assert_eq!(old.pitches[0].orig_smooth_in, 1234.0);
        assert_eq!(old.pitches[0].valid_end, -1);
        assert!(old.pitches[0].voiced());
        assert_eq!(old.pitches[0].voiced_end(), old.pitches[0].orig_end);
        assert_eq!(old.pitches[0].velocity, -1.0);
        // the requested version is clamped to 2...
        assert_eq!(native_version_of(&write_native_version(&t, 1)), 2);
        assert_eq!(native_version_of(&write_native_version(&t, 99)), 5);

        // version 4 with the natural engine, version 5 only for a fine-split analysis; the
        // fine-split flag is not written into layout 4
        let mut natural = t.clone();
        natural.engine = LATEST_ENGINE;
        assert_eq!(native_version_of(&write_native(&natural)), 4);
        let nat4 = parse_native(&write_native(&natural)).unwrap();
        assert_eq!(nat4.engine, LATEST_ENGINE);
        assert!(!nat4.fine_split);
        let mut flagged = natural.clone();
        flagged.fine_split = true;
        assert_eq!(write_native_version(&flagged, 4), write_native_version(&natural, 4));
        assert_eq!(native_version_of(&write_native(&flagged)), 5);
        let fresh = parse_native(&write_native(&flagged)).unwrap();
        assert!(fresh.fine_split && fresh.engine == LATEST_ENGINE);
        // a modulation / pitch-drift edit alone also takes layout 4
        let mut drifted = t.clone();
        drifted.pitches[0].pitch_drift = 0.5;
        assert_eq!(native_version_of(&write_native(&drifted)), 4);

        // trackOf reads LYNX's own state; trailing bytes are not ours
        assert!(track_of(&bytes).is_some());
        assert_eq!(native_version_of(b"LXNWxxxx"), 0);
        assert_eq!(native_version_of(&[1, 2, 3]), 0);
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(parse_native(&trailing).is_none());

        // broken states: bad magic, version 0 and 6, too many notes, truncated
        assert!(parse_native(&[1, 2, 3]).is_none());
        let mut v = bytes.clone();
        v[4] = 0;
        assert!(parse_native(&v).is_none());
        v[4] = 6;
        assert!(parse_native(&v).is_none());
        let mut v = write_native(&t);
        let count_at = 4 + 4 + 8 + 4 * 8 + 4; // magic, version, frames, the four doubles, the key
        v[count_at..count_at + 4].copy_from_slice(&100001u32.to_le_bytes());
        assert!(parse_native(&v).is_none());
        let mut cut = bytes.clone();
        cut.truncate(cut.len() - 1);
        assert!(parse_native(&cut).is_none());
    }

    #[test]
    fn native_lxnt_v1_loads_with_defaults() {
        // FlNewt165Tests.inc: version 1 (rounds 142-165) still loads: no knobs, no ramps,
        // the analysed times = the current ones
        let mut d = b"LXNT".to_vec();
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&1000i64.to_le_bytes());
        d.extend_from_slice(&1.0f64.to_le_bytes());
        d.extend_from_slice(&1u32.to_le_bytes());
        for v in [0i64, 1000, 0, 1000] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        for v in [60.0f64, 2.0, 1.0, 1.0, 1.0, 1.0, 700.0, 500.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.push(1);
        let old = parse_native(&d).expect("v1 parses");
        assert_eq!(old.pitches.len(), 1);
        assert!(old.edited); // shift 2.0
        assert_eq!(old.centre, 0.0);
        assert_eq!(old.transition, 1.0);
        assert_eq!(old.pitches[0].shift, 2.0);
        assert_eq!(old.pitches[0].orig_smooth_in, 700.0);
        assert_eq!(old.pitches[0].orig_smooth_out, 500.0);
        assert_eq!(old.pitches[0].ramp_in, 0.0);
        assert_eq!(old.pitches[0].valid_end, -1);
        assert_eq!(old.pitches[0].modulation, 1.0);
    }

    // Derived from tests/tests.cpp TEST (newtone_state) defaults + Effects.cpp info
    #[test]
    fn defaults_and_note_laws() {
        assert_eq!(DEFAULT_PARAMS, [0.0]);
        let mut p = [1.0f32; 2];
        let mut s = State::default();
        to_params(&s, &mut p);
        assert_eq!(p[0], 0.0);
        s.flags = 4;
        to_params(&s, &mut p);
        assert_eq!(p[0], 1.0);

        let n = Note::default();
        assert!(!n.edited(1.0));
        assert!(n.voiced() && n.voiced_end() == n.orig_end);
        let mut moved = n.clone();
        moved.cur_start = 5;
        assert!(moved.edited(1.0) && moved.voiced());
        let mut silent = n.clone();
        silent.valid_end = 0;
        assert!(!silent.voiced());
        let mut disabled = n.clone();
        disabled.enabled = false;
        assert!(disabled.edited(1.0));
        let t = Track::default();
        assert_eq!((t.centre, t.variation, t.transition, t.key, t.engine), (0.0, 1.0, 1.0, -1, 0));
        assert_eq!(LATEST_ENGINE, 1);
    }

    // Derived from tests/Ntt167Tests.inc TEST (ntt167_newtime_imports_fl_warp_markers), pure parts
    #[test]
    fn newtime_warp_markers() {
        let st = fl_state(1, 4, &newtime_xml(300), "C:\\x.wav");
        let map = warp_of(&st).expect("warp");
        assert_eq!(map.frames, 3000);
        assert_eq!(
            map.markers,
            vec![
                WarpMarker { source: 1000, output: 1000 },
                WarpMarker { source: 2000, output: 2300 },
                WarpMarker { source: 3000, output: 3000 },
            ]
        );
        assert_eq!(warped_length(&map, 3000), 3000);
        assert!((warp_to_output(&map, 3000, 1500.0) - 1650.0).abs() < 1.0e-9); // segment 1 stretched 1.3x
        assert!((warp_to_output(&map, 3000, 2500.0) - 2650.0).abs() < 1.0e-9); // segment 2 squeezed to 700
        assert!((warp_to_source(&map, 3000, 1650.0) - 1500.0).abs() < 1.0e-9);
        assert!((warp_to_source(&map, 3000, 2650.0) - 2500.0).abs() < 1.0e-9);
        // a Newtone state is no warp; LYNX's own markers still read
        assert!(warp_of(&fl_state(0, 4, xml_with_track(true), "")).is_none());
        assert_eq!(parse_warp(&write_warp(&map)), Some(map.clone()));
        assert_eq!(warp_of(&write_warp(&map)), Some(map));

        // broken LXNW: bad magic, trailing bytes, non-increasing markers
        assert!(parse_warp(b"NOPE").is_none());
        let mut trailing = write_warp(&WarpMap::default());
        trailing.push(0);
        assert!(parse_warp(&trailing).is_none());
        let bad = WarpMap {
            frames: 10,
            markers: vec![WarpMarker { source: 5, output: 5 }, WarpMarker { source: 5, output: 6 }],
        };
        assert!(parse_warp(&write_warp(&bad)).is_none());
    }

    // Derived from NewtoneFx.cpp warpPoints / parseWarp / warpFromTrack: identity without
    // markers, markers past the end ignored, malformed LXNW rejected.
    #[test]
    fn warp_edges_identity_and_rejects() {
        let empty = WarpMap { frames: 1000, markers: Vec::new() };
        assert_eq!(warped_length(&empty, 1000), 1000);
        assert_eq!(warp_to_output(&empty, 1000, 250.0), 250.0);
        assert_eq!(warp_to_source(&empty, 1000, 250.0), 250.0);

        let beyond = WarpMap { frames: 1000, markers: vec![WarpMarker { source: 2000, output: 2500 }] };
        assert_eq!(warped_length(&beyond, 1000), 1000); // the marker is past the sample end
        assert_eq!(warp_to_output(&beyond, 1000, 500.0), 500.0);

        let good = write_warp(&empty);
        let mut v = good.clone();
        v[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert!(parse_warp(&v).is_none()); // other version
        let mut v = good.clone();
        v[16..20].copy_from_slice(&100_001u32.to_le_bytes());
        assert!(parse_warp(&v).is_none()); // absurd marker count
        let mut v = good.clone();
        v[16..20].copy_from_slice(&1u32.to_le_bytes());
        v.extend_from_slice(&0i64.to_le_bytes()); // source 0
        v.extend_from_slice(&5i64.to_le_bytes());
        assert!(parse_warp(&v).is_none());
        let mut v = good.clone();
        v[16..20].copy_from_slice(&1u32.to_le_bytes());
        v.extend_from_slice(&5i64.to_le_bytes()); // a cut marker
        assert!(parse_warp(&v).is_none());

        let mut t = Track { time_warp: true, ..Track::default() };
        assert!(warp_from_track(&t).is_none()); // no notes
        let mut p = Note::default();
        p.orig_start = 0;
        p.cur_start = 0;
        p.orig_end = 100;
        p.cur_end = 100;
        t.pitches.push(p);
        assert_eq!(warp_from_track(&t).unwrap().markers, vec![WarpMarker { source: 100, output: 100 }]);
    }

    // Derived from tests/Ntt167Tests.inc TEST (ntt167_newtone_snap_to_beat_grid)
    #[test]
    fn snap_grid() {
        // FL's Snap to grid menu (Beat, 1/2 ... 1/8 beat, Off): at 120 BPM / 44.1 kHz a beat is 22050 samples
        assert_eq!(snap_to_beat_grid(12000, 44100.0, 120.0, 1), 22050);
        assert_eq!(snap_to_beat_grid(10000, 44100.0, 120.0, 1), 0);
        assert_eq!(snap_to_beat_grid(6000, 44100.0, 120.0, 4), 5513); // 5512.5 rounds up
        assert_eq!(snap_to_beat_grid(2000, 44100.0, 120.0, 8), 2756);
        assert_eq!(snap_to_beat_grid(7400, 44100.0, 120.0, 3), 7350);
        assert_eq!(snap_to_beat_grid(7400, 44100.0, 120.0, 0), 7400); // Off
        assert_eq!(snap_to_beat_grid(7400, 44100.0, 0.0, 4), 7400);
    }

    // Derived from tests/FlNewt165Tests.inc TEST (flnewt165_newtone_editor_tools)
    #[test]
    fn editor_tools() {
        let mut t = Track::default();
        t.frames = 30000;
        for k in 0..3i64 {
            let mut p = Note::default();
            p.orig_start = k * 10000;
            p.cur_start = p.orig_start;
            p.orig_end = (k + 1) * 10000;
            p.cur_end = p.orig_end;
            p.orig_pitch = 60.3 + k as f64; // sung 30 cents sharp
            p.smooth_in = 600.0;
            p.smooth_out = p.smooth_in;
            p.orig_smooth_in = p.smooth_in;
            p.orig_smooth_out = p.smooth_in;
            t.pitches.push(p);
        }
        t.pitches[1].shift = 2.0; // moved up two semitones by hand

        // Center: on the semitone the note is on, by the amount; 0 = as sung (keeping the hand-moved semitone)
        apply_centre(&mut t, 1.0, &[]);
        assert!((t.pitches[0].orig_pitch + t.pitches[0].shift - 60.0).abs() < 1e-9);
        assert!((t.pitches[1].orig_pitch + t.pitches[1].shift - 63.0).abs() < 1e-9);
        apply_centre(&mut t, 0.5, &[0]);
        assert!((t.pitches[0].orig_pitch + t.pitches[0].shift - 60.15).abs() < 1e-9 && t.centre == 1.0); // one note: the knob stays
        apply_centre(&mut t, 0.0, &[]);
        assert!(t.pitches[0].shift.abs() < 1e-9 && (t.pitches[1].shift - 2.0).abs() < 1e-9 && t.centre == 0.0);

        // Variation = the drift, Transition = x the analysed smooth times
        apply_variation(&mut t, 0.25, &[]);
        assert_eq!(t.pitches[2].drift, 0.25);
        assert_eq!(t.variation, 0.25);
        assert!(t.edited);
        apply_transition(&mut t, 0.5, &[1]);
        assert_eq!(t.pitches[1].smooth_in, 300.0);
        assert_eq!(t.pitches[0].smooth_in, 600.0);

        // snap to scale (C major): C#+0.3 -> D (ties go down), and only scale notes are targets
        assert_eq!(nearest_in_scale(61.3, 0, 0b101010110101), 62.0);
        assert_eq!(nearest_in_scale(61.0, 0, 0b101010110101), 60.0);
        assert_eq!(nearest_in_scale(66.4, 7, 0b101010110101), 66.0); // (G major has F#)
        assert_eq!(nearest_in_scale(61.6, 0, 0xFFF), 62.0);
        assert_eq!(nearest_in_scale(60.5, 0, 0), 60.0); // (an empty mask is chromatic; ties go down, as FL's)
        assert_eq!(nearest_in_scale(61.5, 0, 0b101010110101), 62.0); // (C# is not in C major: D)
        snap_to_scale(&mut t, 0, 0b101010110101, &[]);
        assert!((t.pitches[1].orig_pitch + t.pitches[1].shift - 64.0).abs() < 1e-9); // (63.3 -> E)

        // cut: two notes, every edit kept, the pitch of each half from the source; glue joins them back
        t.pitches[2].volume = 0.5;
        t.pitches[2].ramp_in = 1.0;
        t.pitches[2].ramp_out = -1.0;
        let pitch_of = |a: i64, _b: i64| if a < 25000 { 62.2 } else { 62.4 };
        assert!(!split_note(&mut t, 2, 20000, Some(&pitch_of))); // (not strictly inside)
        assert!(split_note(&mut t, 2, 25000, Some(&pitch_of)) && t.pitches.len() == 4 && t.notes == 4);
        assert_eq!(t.pitches[2].cur_end, 25000);
        assert_eq!(t.pitches[3].cur_start, 25000);
        assert_eq!(t.pitches[2].orig_end, 25000);
        assert_eq!(t.pitches[3].orig_start, 25000);
        assert_eq!(t.pitches[2].volume, 0.5);
        assert_eq!(t.pitches[3].volume, 0.5);
        assert_eq!(t.pitches[2].ramp_in, 1.0);
        assert_eq!(t.pitches[2].ramp_out, 0.0);
        assert_eq!(t.pitches[3].ramp_in, 0.0);
        assert_eq!(t.pitches[3].ramp_out, -1.0);
        assert_eq!(t.pitches[2].orig_pitch, 62.2);
        assert_eq!(t.pitches[3].orig_pitch, 62.4);
        assert!(glue_note(&mut t, 3) && t.pitches.len() == 3);
        assert_eq!(t.pitches[2].cur_end, 30000);
        assert_eq!(t.pitches[2].ramp_out, -1.0);
        assert!((t.pitches[2].orig_pitch - 62.3).abs() < 1e-9);
        t.pitches[2].cur_start += 100; // (no longer adjacent: not glued)
        assert!(!glue_note(&mut t, 2) && !glue_note(&mut t, 0));

        // score: the sounding semitones, disabled notes left out
        t.pitches[0].enabled = false;
        let notes = score(&t, 10000.0);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].key, 64);
        assert_eq!(notes[0].start, 1.0);
        assert_eq!(notes[0].length, 1.0);
        assert_eq!(notes[1].key, 62);
    }

    // Derived from tests/Natives190kjNewtoneTests.inc TEST (natives190kj_newtone_editor_commands),
    // pure parts, on a hand-built track with the same tiling their analysis produces.
    #[test]
    fn editor_commands() {
        let note = |orig_start, orig_end, pitch, valid_end| {
            let mut p = Note::default();
            p.orig_start = orig_start;
            p.cur_start = p.orig_start;
            p.orig_end = orig_end;
            p.cur_end = p.orig_end;
            p.orig_pitch = pitch;
            p.valid_end = valid_end;
            p
        };
        let mut t = Track::default();
        t.pitches = vec![
            note(0, 4410, 60.4, 0),          // lead-in: unvoiced
            note(4410, 22050, 60.4, 10000),  // voiced to 10000
            note(22050, 44100, 64.4, 30000), // voiced to 30000
            note(44100, 88200, 67.4, 60000),
        ];
        // Select time around selection: from the first chosen note's start to the last one's voice end
        let (a, b) = time_around(&t, &[1, 2]);
        assert_eq!(a, t.pitches[1].cur_start);
        assert_eq!(b, t.pitches[2].valid_end);
        // the notes in a time range: voiced notes only (not the lead-in)
        assert_eq!(notes_in(&t, 0, t.pitches[2].cur_start), vec![1]);
        assert_eq!(notes_in(&t, t.pitches[2].cur_start, 88200), vec![2, 3]);

        // the score: voiced notes from their start to their voice's end (no silence, no lead-in)
        t.pitches[3].shift = 2.0;
        let sc = score(&t, 44100.0);
        assert_eq!(sc.len(), 3);
        assert!((sc[0].start - t.pitches[1].cur_start as f64 / 44100.0).abs() < 1e-9);
        assert!((sc[0].length - (t.pitches[1].valid_end - t.pitches[1].orig_start) as f64 / 44100.0).abs() < 1e-9);
        assert_eq!(sc[2].key, 69);

        // Sync: every note placed and stretched by the ratio; back to 1 restores the recorded timing
        let mut u = t.clone();
        stretch_all(&mut u, 1.25);
        assert_eq!(u.pitches[2].cur_start, (t.pitches[2].orig_start as f64 * 1.25).round() as i64);
        assert!((u.pitches[2].stretch - 0.8).abs() < 0.001 && u.edited);
        stretch_all(&mut u, 1.0);
        assert_eq!(u.pitches[2].cur_start, t.pitches[2].orig_start);
        assert_eq!(u.pitches[2].stretch, 1.0);

        // Quantize time: note starts to the grid, the joined note before ends there, both stretched
        let mut qz = t.clone();
        qz.pitches[1].cur_end = 21000;
        qz.pitches[2].cur_start = 21000;
        qz.pitches[2].cur_end = 43000;
        quantize_time(&mut qz, &[2], 11025.0); // (a 1/4 beat at 60 BPM)
        assert_eq!(qz.pitches[2].cur_start % 11025, 0);
        assert_eq!(qz.pitches[1].cur_end, qz.pitches[2].cur_start);
        assert!((qz.pitches[2].stretch * (qz.pitches[2].cur_end - qz.pitches[2].cur_start) as f64
            - (qz.pitches[2].orig_end - qz.pitches[2].orig_start) as f64)
            .abs()
            < 1e-6);
        assert_eq!(qz.pitches[0].cur_start, 0);
        assert!(qz.edited);

        // key detection / scale masks (Natives190kjNewtoneTests.inc: keyScaleMask values)
        assert_eq!(key_scale_mask(0), 0b101010110101);
        assert_eq!(key_scale_mask(21), 0b010110101101);
        assert_eq!(key_scale_mask(-1), 0xFFF);
        // Krumhansl-Schmuckler weighs the voiced lengths: equal weights on the C major triad give C major
        for p in &mut t.pitches[1..] {
            p.valid_end = p.orig_start + 10000;
        }
        assert_eq!(detect_key(&t), 0);
        assert_eq!(detect_key(&Track::default()), -1);
    }

    // Derived from tests/Score167Tests.inc (score167_detects_the_melody), the dump part.
    #[test]
    fn dump_score_replaces_one_channel_in_the_current_pattern() {
        let mut song = Song::default();
        song.bpm = 120.0;
        song.patterns = vec![Pattern::default(), Pattern::default()];
        song.current_pattern = 1;
        let mut old = SongNote::default();
        old.channel = 2;
        old.key = 30;
        song.patterns[1].notes.push(old.clone());
        old.channel = 0;
        song.patterns[1].notes.push(old);

        let notes = [
            DetectedNote { start: 0, end: 44100, key: 60, velocity: 0.5 },
            DetectedNote { start: 22050, end: 44100, key: 64, velocity: 1.5 },
            DetectedNote { start: 0, end: 441, key: 67, velocity: 0.2 }, // 0.01 s at 120 BPM = 19 ticks: left out
        ];
        let count = dump_score(&mut song, 2, &notes, 44100.0);
        assert_eq!(count, 2);
        let of_two = song.patterns[1].notes.iter().filter(|n| n.channel == 2).count();
        let of_zero = song.patterns[1].notes.iter().filter(|n| n.channel == 0).count();
        assert_eq!((of_two, of_zero), (2, 1));
        assert!(song.patterns[0].notes.is_empty());
        let first = song.patterns[1].notes.iter().find(|n| n.channel == 2).unwrap();
        assert_eq!(first.start, (notes[0].start as f64 / 44100.0 * 2.0 * PPQ as f64).round() as i64);
        assert_eq!((first.key, first.velocity, first.length), (60, 0.5, 1920));
        assert_eq!(song.patterns[1].notes.iter().filter(|n| n.channel == 2).map(|n| n.velocity).fold(0.0, f32::max), 1.0); // clamped

        // no rate or channel: nothing changes
        let before: Vec<(i64, i32)> = song.patterns[1].notes.iter().map(|n| (n.start, n.key)).collect();
        assert_eq!(dump_score(&mut song, 2, &notes, 0.0), 0);
        assert_eq!(dump_score(&mut song, -1, &notes, 44100.0), 0);
        let after: Vec<(i64, i32)> = song.patterns[1].notes.iter().map(|n| (n.start, n.key)).collect();
        assert_eq!(after, before);
    }
}
