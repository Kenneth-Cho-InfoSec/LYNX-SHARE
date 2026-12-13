//! Port of the pure text of `src/ui/LoopInfo.cpp` (`rowText`) and the display helpers of `src/core/LoopAnalysis.cpp`
//! (`tempoText`, `keyText`).
//!
//! The analysis itself (audio detection, the cache, the worker) and the Browser row are outside this crate's scope:
//! [`LoopResult`] is the documented boundary view of the `loopanalysis::Result` fields these texts read, and
//! [`LoopKey`] the `keyfollow::LoopKey`.

use crate::i18n::{tr, tr_args};
use lynx_core::song::{Meter, PPQ};

/// Where a tempo came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TempoSource {
    #[default]
    None,
    /// the WAV's ACID beat count
    Acid,
    /// the file name
    Name,
    /// the audio
    Detected,
}

/// Where a key came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeySource {
    #[default]
    None,
    /// the file name
    Name,
    /// the audio
    Detected,
}

/// A loop's key: root 0 = C … 11 = B.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopKey {
    pub root: i32,
    pub minor: bool,
}

/// The fields of `loopanalysis::Result` this crate reads (the text form reads all of them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopResult {
    pub seconds: f64,
    pub bpm: f64,
    pub tempo_confidence: f64,
    /// the file's length in beats at `bpm`
    pub beats: f64,
    /// a loop of whole beats (4 or more, within 4 % of a beat)
    pub whole_beats: bool,
    pub tempo_source: TempoSource,
    pub key: Option<LoopKey>,
    pub key_confidence: f32,
    pub key_source: KeySource,
}

impl LoopResult {
    pub fn is_loop(&self) -> bool {
        self.whole_beats && self.bpm > 0.0
    }
}

/// "A Minor Natural (Aeolian)"'s root: the pitch class as C, C#, D … B.
pub fn root_name(root: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[root.rem_euclid(12) as usize]
}

/// "102 BPM" (no decimals within 0.05), or "" without a tempo.
pub fn tempo_text(r: &LoopResult) -> String {
    if !(r.bpm > 0.0) {
        return String::new();
    }
    let whole = (r.bpm - r.bpm.round()).abs() < 0.05;
    if whole {
        format!("{:.0} BPM", r.bpm)
    } else {
        format!("{:.1} BPM", r.bpm)
    }
}

/// "D minor" / "D min", or "" without a key.
pub fn key_text(r: &LoopResult, short: bool) -> String {
    let Some(k) = r.key else { return String::new() };
    let mode = match (short, k.minor) {
        (true, true) => " min",
        (true, false) => " maj",
        (false, true) => " minor",
        (false, false) => " major",
    };
    format!("{}{mode}", root_name(k.root))
}

/// What a Browser row of a loop shows ("4 bars · 102bpm · D min"), the parts separated by a middle dot; "" when
/// nothing is known.
pub fn row_text(r: &LoopResult, meter: Meter) -> String {
    let mut parts: Vec<String> = Vec::new();
    if r.is_loop() {
        let bar_beats = meter.bar() as f64 / PPQ as f64;
        let bars = r.beats / bar_beats;
        let whole = bars.round();
        if (bars - whole).abs() < 0.02 && whole >= 1.0 {
            if whole == 1.0 {
                parts.push(tr("1 bar"));
            } else {
                parts.push(tr_args("{0} bars", &[&(whole as i64).to_string()]));
            }
        }
    }
    if r.bpm > 0.0 && (r.is_loop() || r.tempo_source != TempoSource::Detected) {
        let decimals = if (r.bpm - r.bpm.round()).abs() < 0.05 { 0 } else { 1 };
        let bpm = format!("{:.decimals$}", r.bpm);
        parts.push(tr_args("{0} BPM", &[&bpm]));
    }
    if let Some(k) = r.key {
        parts.push(format!("{} {}", root_name(k.root), if k.minor { tr("minor") } else { tr("major") }));
    }
    parts.join(" \u{b7} ")
}

/// A file's identity in the cache: path, size and modification time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub path: String,
    pub size: i64,
    pub modified: i64,
}

/// One line per file: "path\tsize\tmodified\tseconds\tbpm\tconfidence\tbeats\twhole\ttempoSource\tkey\tminor\tkeyConfidence\tkeySource"
/// (key -1 = none). Paths with a tab or a line break are not kept.
pub fn to_text(stamp: &Stamp, r: &LoopResult) -> String {
    if stamp.path.contains(['\t', '\r', '\n']) {
        return String::new();
    }
    let key = r.key.map(|k| k.root).unwrap_or(-1);
    let minor = r.key.is_some_and(|k| k.minor) as i32;
    format!(
        "{}\t{}\t{}\t{:.4}\t{:.4}\t{:.3}\t{:.4}\t{}\t{}\t{}\t{}\t{:.3}\t{}",
        stamp.path,
        stamp.size,
        stamp.modified,
        r.seconds,
        r.bpm,
        r.tempo_confidence,
        r.beats,
        r.whole_beats as i32,
        tempo_source_id(r.tempo_source),
        key,
        minor,
        r.key_confidence,
        key_source_id(r.key_source),
    )
}

fn tempo_source_id(s: TempoSource) -> i32 {
    match s {
        TempoSource::None => 0,
        TempoSource::Acid => 1,
        TempoSource::Name => 2,
        TempoSource::Detected => 3,
    }
}

fn tempo_source_from(id: i32) -> Option<TempoSource> {
    Some(match id {
        0 => TempoSource::None,
        1 => TempoSource::Acid,
        2 => TempoSource::Name,
        3 => TempoSource::Detected,
        _ => return None,
    })
}

fn key_source_id(s: KeySource) -> i32 {
    match s {
        KeySource::None => 0,
        KeySource::Name => 1,
        KeySource::Detected => 2,
    }
}

/// Reads a line of [`to_text`]; None for a line it cannot read.
pub fn from_text(line: &str) -> Option<(Stamp, LoopResult)> {
    let (path, rest) = line.split_once('\t')?;
    if path.is_empty() {
        return None;
    }
    let fields: Vec<&str> = rest.split_whitespace().collect();
    if fields.len() < 12 {
        return None;
    }
    let int = |i: usize| fields[i].parse::<i64>().ok();
    let float = |i: usize| fields[i].parse::<f64>().ok();
    let mut r = LoopResult::default();
    let stamp = Stamp { path: path.to_owned(), size: int(0)?, modified: int(1)? };
    r.seconds = float(2)?;
    r.bpm = float(3)?;
    r.tempo_confidence = float(4)?;
    r.beats = float(5)?;
    r.whole_beats = int(6)? != 0;
    r.tempo_source = tempo_source_from(int(7)? as i32)?;
    let key = int(8)? as i32;
    let minor = int(9)? != 0;
    r.key_confidence = float(10)? as f32;
    let key_source = int(11)? as i32;
    if !(0..=2).contains(&key_source) || key > 11 {
        return None;
    }
    r.key = (key >= 0).then_some(LoopKey { root: key, minor });
    r.key_source = if r.key.is_some() {
        match key_source {
            0 => KeySource::None,
            1 => KeySource::Name,
            _ => KeySource::Detected,
        }
    } else {
        KeySource::None
    };
    Some((stamp, r))
}

/// Results kept per file (path + size + modification time), in insertion order, trimmed to the newest half beyond
/// `CAPACITY` entries.
#[derive(Clone, Debug, Default)]
pub struct Cache {
    entries: std::collections::HashMap<String, (Stamp, LoopResult)>,
    order: Vec<String>,
}

impl Cache {
    pub const CAPACITY: usize = 8192;

    /// The result kept for `stamp`, when the file's size and time still match.
    pub fn find(&self, stamp: &Stamp) -> Option<&LoopResult> {
        self.entries.get(&stamp.path).filter(|(s, _)| s == stamp).map(|(_, r)| r)
    }

    /// The result kept for `path`, whatever its stamp (the worker's newest answer for it).
    pub fn find_path(&self, path: &str) -> Option<&LoopResult> {
        self.entries.get(path).map(|(_, r)| r)
    }

    /// Insertion order (saving).
    pub fn all(&self) -> Vec<(&Stamp, &LoopResult)> {
        self.order.iter().filter_map(|p| self.entries.get(p).map(|(s, r)| (s, r))).collect()
    }

    pub fn put(&mut self, stamp: Stamp, result: LoopResult) {
        if !self.entries.contains_key(&stamp.path) {
            self.order.push(stamp.path.clone());
        }
        self.entries.insert(stamp.path.clone(), (stamp, result));
        if self.entries.len() > Self::CAPACITY {
            let drop = self.order.len() / 2;
            for path in &self.order[..drop] {
                self.entries.remove(path);
            }
            self.order.drain(..drop);
        }
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

/// The files a worker request queues: not known yet, an audio extension, and not FL's ".speech".
pub fn request_paths(known: impl Fn(&str) -> bool, paths: &[String], is_sample_extension: impl Fn(&str) -> bool) -> Vec<String> {
    let mut wanted = Vec::new();
    for p in paths {
        if known(p) {
            continue;
        }
        if let Some(dot) = p.rfind('.') {
            if is_sample_extension(&p[dot + 1..]) && p.len() - dot != 7 {
                wanted.push(p.clone());
            }
        }
    }
    wanted
}

/// The cache as the lines of "loop-analysis.txt" (insertion order).
pub fn cache_text(cache: &Cache) -> String {
    let mut text = String::new();
    for (stamp, r) in cache.all() {
        let line = to_text(stamp, r);
        if !line.is_empty() {
            text += &line;
            text += "\n";
        }
    }
    text
}

/// Reads lines back into the cache (a line that cannot be read is skipped; a stamp already there stays). Returns how
/// many were added.
pub fn load_cache_text(text: &str, cache: &mut Cache) -> usize {
    let mut added = 0;
    for line in text.lines() {
        if let Some((stamp, r)) = from_text(line) {
            if cache.find(&stamp).is_none() {
                cache.put(stamp, r);
                added += 1;
            }
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result() -> LoopResult {
        LoopResult { bpm: 0.0, beats: 0.0, whole_beats: false, tempo_source: TempoSource::None, key: None, ..LoopResult::default() }
    }

    #[test]
    fn tempo_and_key_text() {
        let mut r = result();
        assert_eq!(tempo_text(&r), "");
        assert_eq!(key_text(&r, false), "");
        r.bpm = 102.0;
        assert_eq!(tempo_text(&r), "102 BPM");
        r.bpm = 102.46;
        assert_eq!(tempo_text(&r), "102.5 BPM");
        r.key = Some(LoopKey { root: 2, minor: true });
        assert_eq!(key_text(&r, false), "D minor");
        assert_eq!(key_text(&r, true), "D min");
        r.key = Some(LoopKey { root: 11, minor: false });
        assert_eq!(key_text(&r, true), "B maj");
        assert_eq!(root_name(13), "C#");
        assert_eq!(root_name(-1), "B");
    }

    #[test]
    fn browser_row_parts() {
        let meter = Meter::default(); // 4/4: one bar = 4 beats
        let mut r = result();
        assert_eq!(row_text(&r, meter), "");
        // 16 beats = 4 bars, a loop
        r = LoopResult { bpm: 102.0, beats: 16.0, whole_beats: true, tempo_source: TempoSource::Detected, key: Some(LoopKey { root: 2, minor: true }), ..LoopResult::default() };
        assert_eq!(row_text(&r, meter), "4 bars \u{b7} 102 BPM \u{b7} D minor");
        // one bar, with a tempo that came from the file's name (shown even without whole beats)
        r = LoopResult { bpm: 120.0, beats: 4.0, whole_beats: true, tempo_source: TempoSource::Name, key: None, ..LoopResult::default() };
        assert_eq!(row_text(&r, meter), "1 bar \u{b7} 120 BPM");
        // a detected tempo of a non-loop is left out; an odd beat count has no bar count
        r = LoopResult { bpm: 100.0, beats: 5.0, whole_beats: false, tempo_source: TempoSource::Detected, key: None, ..LoopResult::default() };
        assert_eq!(row_text(&r, meter), "");
        r = LoopResult { bpm: 100.0, beats: 5.0, whole_beats: true, tempo_source: TempoSource::Name, key: None, ..LoopResult::default() };
        assert_eq!(row_text(&r, meter), "100 BPM");
        // 3/4: a bar is 3 beats
        r = LoopResult { bpm: 90.0, beats: 6.0, whole_beats: true, tempo_source: TempoSource::Acid, key: Some(LoopKey { root: 7, minor: false }), ..LoopResult::default() };
        assert_eq!(row_text(&r, Meter::new(3, 4)), "2 bars \u{b7} 90 BPM \u{b7} G major");
    }

    // tests/LoopAnalysis190kxTests.inc: loop190kx_cache_is_per_file_stamp_and_round_trips_as_text
    #[test]
    fn cache_is_per_file_stamp_and_round_trips_as_text() {
        let mut cache = Cache::default();
        let r = LoopResult {
            seconds: 7.74,
            bpm: 124.0,
            tempo_confidence: 0.8,
            beats: 16.0,
            whole_beats: true,
            tempo_source: TempoSource::Detected,
            key: Some(LoopKey { root: 2, minor: true }),
            key_confidence: 0.5,
            key_source: KeySource::Detected,
        };
        let stamp = Stamp { path: "/loops/Groove 1.wav".into(), size: 1234, modified: 99 };
        cache.put(stamp.clone(), r);
        assert!(cache.find(&stamp).is_some());
        assert!(cache.find(&Stamp { size: 1235, ..stamp.clone() }).is_none()); // the file changed: analysed again
        assert!(cache.find(&Stamp { modified: 100, ..stamp.clone() }).is_none());
        assert!(cache.find_path(&stamp.path).is_some());
        let line = to_text(&stamp, &r);
        let (s2, r2) = from_text(&line).unwrap();
        assert_eq!(s2, stamp);
        assert!((r2.bpm - 124.0).abs() < 1.0e-6 && r2.whole_beats && r2.key == r.key && r2.key_source == r.key_source);
        assert!(r2.tempo_source == r.tempo_source && (r2.beats - 16.0).abs() < 1.0e-6);
        assert!(from_text("garbage").is_none());
        assert!(to_text(&Stamp { path: "/a\tb.wav".into(), size: 1, modified: 1 }, &r).is_empty()); // (a tab in the path: not kept)
        // the oldest half goes beyond the capacity (the C++ loop runs to capacity too)
        for i in 0..=Cache::CAPACITY {
            cache.put(Stamp { path: format!("/f{i}"), size: 1, modified: 1 }, r);
        }
        assert!(cache.size() <= Cache::CAPACITY && cache.size() > Cache::CAPACITY / 3);
        assert!(cache.find(&Stamp { path: format!("/f{}", Cache::CAPACITY), size: 1, modified: 1 }).is_some()); // the newest stays
    }

    #[test]
    fn worker_requests_skip_known_and_non_audio() {
        let known = |p: &str| p == "/d/a.wav";
        let audio = |e: &str| matches!(e, "wav" | "mp3");
        let paths: Vec<String> = ["/d/a.wav", "/d/b.mp3", "/d/c.txt", "/d/d", "/d/e.speech", "/d/f.wav"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(request_paths(known, &paths, audio), vec!["/d/b.mp3", "/d/f.wav"]);
        assert!(request_paths(|_| true, &paths, audio).is_empty());
        assert!(request_paths(|_| false, &[], audio).is_empty());
    }

    #[test]
    fn the_cache_saves_and_loads_as_lines() {
        let mut cache = Cache::default();
        let r = LoopResult { bpm: 120.0, beats: 8.0, whole_beats: true, tempo_source: TempoSource::Name, key: Some(LoopKey { root: 9, minor: true }), ..LoopResult::default() };
        let stamp = Stamp { path: "/l/a.wav".into(), size: 10, modified: 20 };
        cache.put(stamp.clone(), r);
        cache.put(Stamp { path: "/l/b.wav".into(), size: 1, modified: 2 }, LoopResult::default());
        let text = cache_text(&cache);
        assert_eq!(text.lines().count(), 2);
        let mut read = Cache::default();
        assert_eq!(load_cache_text(&text, &mut read), 2);
        assert_eq!(read.find(&stamp), Some(&r));
        // a stamp already there is not replaced
        assert_eq!(load_cache_text(&text, &mut read), 0);
        assert_eq!(load_cache_text("garbage\n", &mut read), 0);
    }
}
