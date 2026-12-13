//! Port of `src/core/FileMarkers.h`: a WAV's cue points and regions on a Playlist audio clip. The colours and the
//! drawing stay with the host; this holds the regions, the flags where the clip plays them, the hint text and "Copy
//! file markers to the Playlist". `SampleData` has no file markers in the Rust sample model, so [`FileMarker`] is
//! defined here (the C++ nested type).

use lynx_core::song::clip::Clip;
use lynx_core::song::Marker;
use lynx_core::song::WarpPoint;

use crate::warp_markers::{beat_at, clip_tick_of_beat};

pub const MARKER_COLOUR: u32 = 0xffdd_a770;
pub const REGION_START_COLOUR: u32 = 0xff6d_a7e0;
pub const REGION_END_COLOUR: u32 = 0xff4d_87c1;
pub const LINE_COLOUR: u32 = 0xff20_2c33;

/// A cue point or a region of the file, in frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMarker {
    pub start: i64,
    pub end: i64,
    pub name: String,
}

impl FileMarker {
    pub fn new(start: i64, end: i64, name: impl Into<String>) -> Self {
        Self { start, end, name: name.into() }
    }
    /// A region carries an end past its start (an `ltxt` length).
    pub fn is_region(&self) -> bool {
        self.end > self.start
    }
}

/// One region of "Select region": `[first, end)` frames and its label ("" = unnamed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub first: i64,
    pub end: i64,
    pub name: String,
}

/// The regions of the file: a plain cue point runs to the next cue point's start (or the file's end), a region to
/// its own end.
pub fn regions(mut cues: Vec<FileMarker>, frames: i64) -> Vec<Region> {
    cues.sort_by_key(|c| c.start); // stable
    let mut out = Vec::new();
    for i in 0..cues.len() {
        let first = cues[i].start.clamp(0, frames);
        let end = if cues[i].is_region() {
            cues[i].end.clamp(first, frames)
        } else {
            let mut end = frames;
            for next in &cues[i + 1..] {
                if next.start > cues[i].start {
                    end = next.start.clamp(first, frames);
                    break;
                }
            }
            end
        };
        if end > first {
            out.push(Region { first, end, name: cues[i].name.clone() });
        }
    }
    out
}

/// A cue point where the clip plays it: the Playlist tick of its start (and of a region's end).
#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    pub tick: f64,
    pub end_tick: f64,
    pub marker: FileMarker,
}

impl Default for Flag {
    fn default() -> Self {
        Self { tick: 0.0, end_tick: -1.0, marker: FileMarker::default() }
    }
}

/// `tick_of` maps a file frame to the song tick it plays at, or NaN outside what plays.
pub fn flags(cues: &[FileMarker], tick_of: impl Fn(f64) -> f64) -> Vec<Flag> {
    let mut out = Vec::new();
    for m in cues {
        let t = tick_of(m.start as f64);
        let e = if m.is_region() { tick_of(m.end as f64) } else { f64::NAN };
        if t.is_finite() || e.is_finite() {
            out.push(Flag {
                tick: if t.is_finite() { t } else { -1.0 },
                end_tick: if e.is_finite() { e } else { -1.0 },
                marker: m.clone(),
            });
        }
    }
    out
}

/// A WAV path carries file markers (PlaylistStretch190st.inc).
pub fn is_wav_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 4
        && b[b.len() - 4] == b'.'
        && (b[b.len() - 3] | 0x20) == b'w'
        && (b[b.len() - 2] | 0x20) == b'a'
        && (b[b.len() - 1] | 0x20) == b'v'
}

/// The song tick where a file `frame` plays in `clip`, or NaN when it is outside the clip.
/// `markers` are the clip's warped markers (from `clip_warp_markers`); empty means the clip is not warped.
/// `per_tick` and `span_first` are the unwarped mapping (frames per song tick, and the first frame of the span).
pub fn clip_frame_tick(
    clip: &Clip,
    markers: &[WarpPoint],
    frame: f64,
    sample_rate: f64,
    span_first: f64,
    per_tick: f64,
) -> f64 {
    let tick = if markers.len() >= 2 {
        if !(sample_rate > 0.0) {
            return f64::NAN;
        }
        clip_tick_of_beat(clip, beat_at(markers, frame / sample_rate))
    } else if per_tick > 0.0 {
        clip.start as f64 - (clip.offset as f64 + clip.offset_fraction as f64) + (frame - span_first) / per_tick
    } else {
        return f64::NAN;
    };
    let end = clip.end() as f64;
    if tick >= clip.start as f64 && tick <= end { tick } else { f64::NAN }
}

/// The flag whose start or end line is within `tolerance_px` of `x` (the top strip hit test). Returns its index.
pub fn flag_at(flags: &[Flag], x: i32, tick_to_x: impl Fn(f64) -> f64, tolerance_px: f64) -> Option<usize> {
    for (i, f) in flags.iter().enumerate() {
        for tick in [f.tick, f.end_tick] {
            if tick >= 0.0 && (tick_to_x(tick) - x as f64).abs() <= tolerance_px {
                return Some(i);
            }
        }
    }
    None
}

/// m:ss.mmm, the hint bar's file time ("0:01.000").
pub fn time_text(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as i64;
    format!("{}:{:02}.{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

/// The hint of a flag: a marker or a region with its name and file time.
pub fn flag_hint(f: &Flag, sample_rate: f64, tr: impl Fn(&str, &[&str]) -> String) -> String {
    let name = &f.marker.name;
    let at = time_text(f.marker.start as f64 / sample_rate);
    if f.marker.is_region() {
        let to = time_text(f.marker.end as f64 / sample_rate);
        if name.is_empty() {
            tr("Region - {0} to {1}", &[&at, &to])
        } else {
            tr("Region \"{0}\" - {1} to {2}", &[name, &at, &to])
        }
    } else if name.is_empty() {
        tr("Marker - {0}", &[&at])
    } else {
        tr("Marker \"{0}\" - {1}", &[name, &at])
    }
}

/// "Copy file markers to the Playlist": a plain Playlist marker per cue point that plays (its start's tick,
/// rounded), named by its label (unnamed: `unnamed` + its number); one already there (same tick and name) is not
/// added twice. Returns the markers added (sorted into `markers`).
pub fn copy_to_song(markers: &mut Vec<Marker>, flags: &[Flag], unnamed: &str) -> i32 {
    let mut added = 0;
    let mut number = 0;
    for f in flags {
        number += 1;
        if f.tick < 0.0 {
            continue;
        }
        let m = Marker {
            tick: f.tick.round() as i64,
            name: if f.marker.name.is_empty() { format!("{unnamed} {number}") } else { f.marker.name.clone() },
            ..Default::default()
        };
        if markers.iter().any(|x| x.tick == m.tick && x.name == m.name && !x.is_signature()) {
            continue;
        }
        markers.push(m);
        added += 1;
    }
    markers.sort_by_key(|m| m.tick); // stable
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_run_to_the_next_cue_or_their_own_end() {
        let cues = vec![FileMarker::new(100, 0, "a"), FileMarker::new(0, 0, "b"), FileMarker::new(300, 400, "r")];
        let r = regions(cues, 500);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].first, r[0].end), (0, 100));
        assert_eq!((r[1].first, r[1].end), (100, 300));
        assert_eq!((r[2].first, r[2].end), (300, 400));
        assert_eq!(r[2].name, "r");
        // clamped to the file and empty regions dropped
        let r = regions(vec![FileMarker::new(600, 700, ""), FileMarker::new(450, 0, "")], 500);
        assert_eq!(r, vec![Region { first: 450, end: 500, name: String::new() }]);
    }

    #[test]
    fn flags_keep_what_plays() {
        let cues = vec![FileMarker::new(10, 0, "m"), FileMarker::new(20, 30, "r"), FileMarker::new(999, 0, "off")];
        let shown = flags(&cues, |frame| if frame < 100.0 { frame * 2.0 } else { f64::NAN });
        assert_eq!(shown.len(), 2);
        assert_eq!((shown[0].tick, shown[0].end_tick), (20.0, -1.0));
        assert_eq!((shown[1].tick, shown[1].end_tick), (40.0, 60.0));
        // a region whose start is off but end plays keeps the end
        let shown = flags(&[FileMarker::new(999, 0, "off")], |_| f64::NAN);
        assert!(shown.is_empty());
    }

    #[test]
    fn time_and_hint_text() {
        assert_eq!(time_text(1.0), "0:01.000");
        assert_eq!(time_text(61.5), "1:01.500");
        assert_eq!(time_text(-1.0), "0:00.000");
        let plain = |s: &str, a: &[&str]| {
            let mut out = s.to_string();
            for (i, v) in a.iter().enumerate() {
                out = out.replace(&format!("{{{i}}}"), v);
            }
            out
        };
        let f = Flag { tick: 0.0, end_tick: -1.0, marker: FileMarker::new(480, 0, "") };
        assert_eq!(flag_hint(&f, 480.0, plain), "Marker - 0:01.000");
        let f = Flag { tick: 0.0, end_tick: 1.0, marker: FileMarker::new(0, 480, "Intro") };
        assert_eq!(flag_hint(&f, 480.0, plain), "Region \"Intro\" - 0:00.000 to 0:01.000");
    }

    #[test]
    fn copying_markers_to_the_playlist() {
        let flags = vec![
            Flag { tick: 100.4, end_tick: -1.0, marker: FileMarker::new(0, 0, "A") },
            Flag { tick: 100.2, end_tick: -1.0, marker: FileMarker::new(0, 0, "B") },
            Flag { tick: -1.0, end_tick: -1.0, marker: FileMarker::new(0, 0, "off") },
        ];
        let mut markers = vec![Marker { tick: 100, name: "A".into(), ..Default::default() }];
        assert_eq!(copy_to_song(&mut markers, &flags, "Marker"), 1);
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].tick, 100);
        assert_eq!(markers[1].name, "B");
        // unnamed markers take their number
        let flags = vec![Flag { tick: 5.0, end_tick: -1.0, marker: FileMarker::new(0, 0, "") }];
        let mut markers = Vec::new();
        copy_to_song(&mut markers, &flags, "Marker");
        assert_eq!(markers[0].name, "Marker 1");
    }

    #[test]
    fn wav_path_guard() {
        assert!(is_wav_path("foo.wav"));
        assert!(is_wav_path("FOO.WAV"));
        assert!(is_wav_path("/a/b/c.WaV"));
        assert!(!is_wav_path("foo.mp3"));
        assert!(!is_wav_path("wav"));
        assert!(!is_wav_path(".wav")); // len == 4, not > 4
    }

    #[test]
    fn unwarped_frame_tick_maps_into_the_clip() {
        let clip = Clip { start: 100, offset: 0, length: 200, ..Default::default() };
        // per_tick = 2 frames per tick, span starts at frame 0
        let t = clip_frame_tick(&clip, &[], 100.0, 48000.0, 0.0, 2.0);
        assert!((t - 150.0).abs() < 1e-9);
        // before the clip
        assert!(clip_frame_tick(&clip, &[], -1.0, 48000.0, 0.0, 2.0).is_nan());
        // after the clip
        assert!(clip_frame_tick(&clip, &[], 1000.0, 48000.0, 0.0, 2.0).is_nan());
        // no mapping
        assert!(clip_frame_tick(&clip, &[], 100.0, 48000.0, 0.0, 0.0).is_nan());
    }

    #[test]
    fn warped_frame_tick_uses_markers() {
        let clip = Clip { start: 100, offset: 0, length: 960, stretch: 1.0, ..Default::default() };
        let markers = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 1.0 }];
        // frame at 0.5s, 48000Hz -> beat 0.5 -> tick = start + 0.5*PPQ
        let t = clip_frame_tick(&clip, &markers, 24000.0, 48000.0, 0.0, 0.0);
        assert!((t - (100.0 + 0.5 * lynx_core::song::meter::PPQ as f64)).abs() < 1e-6);
        // outside the clip
        assert!(clip_frame_tick(&clip, &markers, 480000.0, 48000.0, 0.0, 0.0).is_nan());
    }

    #[test]
    fn flag_hit_test() {
        let flags = vec![
            Flag { tick: 10.0, end_tick: -1.0, marker: FileMarker::new(0, 0, "a") },
            Flag { tick: 20.0, end_tick: 30.0, marker: FileMarker::new(0, 0, "r") },
        ];
        let tick_to_x = |t: f64| 100.0 + t * 10.0; // 10px per tick
        assert_eq!(flag_at(&flags, 200, tick_to_x, 3.0), Some(0)); // tick 10 -> x 200
        assert_eq!(flag_at(&flags, 202, tick_to_x, 3.0), Some(0));
        assert_eq!(flag_at(&flags, 204, tick_to_x, 3.0), None); // just outside
        assert_eq!(flag_at(&flags, 400, tick_to_x, 3.0), Some(1)); // region end at 30 -> x 400
        assert_eq!(flag_at(&flags, 500, tick_to_x, 3.0), None);
    }
}
