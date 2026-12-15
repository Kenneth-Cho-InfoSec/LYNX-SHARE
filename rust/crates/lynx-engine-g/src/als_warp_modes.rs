//! ALS warp-mode fields: a documented extension while `lynx-formats` does not carry them.
//!
//! Live's `.als` keeps a clip's warp mode and its settings inside the `AudioClip` element: `<WarpMode Value="4" />`,
//! `GranularityTones`, `GranularityTexture`, `FluctuationTexture`, `TransientResolution`, `TransientLoopMode`,
//! `TransientEnvelope`, `ComplexProFormants`, `ComplexProEnvelope`, and the clip transposition `PitchCoarse` /
//! `PitchFine`. `lynx-formats`' importer and exporter ignore them, so this module reads them from the ALS XML and
//! writes them back into an exported XML, keyed by the clip's sample path, and can apply them to a `SamplerSettings`
//! (Live's mode mapping and offline-transposition rule, as in the C++ import). It belongs in `lynx-formats` once
//! that crate carries the fields (only this crate may be edited here).
//!
//! The clip's warp markers (`WarpMarkers`/`WarpMarker` SecTime/BeatTime) are the same stopgap: formats does not
//! carry them either, so `read_warp_markers` / `write_warp_markers` move them between the XML and a channel's
//! `warp` points, and `export_warp_points` is the C++ export's point list (`src/core/AlsExport.cpp`).

use lynx_core::song::{SamplerSettings, StretchMethod, WarpModeSettings, WarpPoint};
use lynx_engine::time_stretch::{stretch_map_output, warp_stretch_map};
use lynx_formats::xml::{Document, Element};

/// One audio clip's warp mode as Live's XML has it.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpModeFields {
    /// Live's `WarpMode` number (0 = Beats, 1 = Tones, 2 = Texture, 3 = Re-Pitch, 4 = Complex, 6 = Complex Pro).
    pub warp_mode: i32,
    pub settings: WarpModeSettings,
    /// The clip's transposition in semitones (`PitchCoarse`), plus `PitchFine` hundredths.
    pub pitch_coarse: f32,
    pub pitch_fine: f32,
}

fn audio_clips<'a>(e: Element<'a>, out: &mut Vec<Element<'a>>) {
    if e.name() == "AudioClip" {
        out.push(e);
    }
    for child in e.children("") {
        audio_clips(child, out);
    }
}

fn clip_path(clip: &Element<'_>) -> String {
    let Some(fileref) = clip.find("FileRef") else {
        return String::new();
    };
    let path = fileref.value("Path", "");
    if !path.is_empty() { path } else { fileref.value("RelativePath", "") }
}

fn number(clip: &Element<'_>, name: &str, fallback: f64) -> f64 {
    clip.number(name, fallback)
}

/// Every audio clip's warp mode, keyed by its sample path, in the order the clips appear.
pub fn read(xml: &str) -> Vec<(String, WarpModeFields)> {
    let mut doc = Document::default();
    if doc.parse(xml.to_string()).is_err() {
        return Vec::new();
    }
    let Some(root) = doc.root() else {
        return Vec::new();
    };
    let mut clips = Vec::new();
    audio_clips(root, &mut clips);
    let mut out = Vec::new();
    for clip in clips {
        let path = clip_path(&clip);
        let mode = number(&clip, "WarpMode", 0.0) as i32;
        let d = WarpModeSettings::default();
        let settings = WarpModeSettings {
            beats_preserve: number(&clip, "TransientResolution", d.beats_preserve as f64) as u8,
            beats_loop: number(&clip, "TransientLoopMode", d.beats_loop as f64) as u8,
            beats_envelope: number(&clip, "TransientEnvelope", d.beats_envelope as f64) as f32,
            tones_grain: number(&clip, "GranularityTones", d.tones_grain as f64) as f32,
            texture_grain: number(&clip, "GranularityTexture", d.texture_grain as f64) as f32,
            texture_flux: number(&clip, "FluctuationTexture", d.texture_flux as f64) as f32,
            pro_formants: number(&clip, "ComplexProFormants", d.pro_formants as f64) as f32,
            pro_envelope: number(&clip, "ComplexProEnvelope", d.pro_envelope as f64) as f32,
            complex_pro: mode == 6,
            ..d
        };
        out.push((path, WarpModeFields {
            warp_mode: mode,
            settings,
            pitch_coarse: number(&clip, "PitchCoarse", 0.0) as f32,
            pitch_fine: number(&clip, "PitchFine", 0.0) as f32,
        }));
    }
    out
}

fn tag(name: &str, value: impl std::fmt::Display) -> String {
    format!("<{name} Value=\"{value}\" />")
}

/// The XML with each clip's warp mode written back into its `AudioClip` (matched by sample path). An empty path
/// matches the first clip without one. Clips whose path is not in `fields` are left alone.
pub fn write(xml: &str, fields: &[(String, WarpModeFields)]) -> String {
    let mut out = String::with_capacity(xml.len() + fields.len() * 256);
    let mut rest = xml;
    let mut used = vec![false; fields.len()];
    while let Some(open) = rest.find("<AudioClip") {
        let (before, from_open) = rest.split_at(open);
        out.push_str(before);
        let Some(tag_end) = from_open.find('>') else {
            out.push_str(from_open);
            return out;
        };
        let (open_tag, after) = from_open.split_at(tag_end + 1);
        out.push_str(open_tag);
        let Some(close) = after.find("</AudioClip>") else {
            out.push_str(after);
            return out;
        };
        let (body, rest_part) = after.split_at(close);
        rest = &rest_part["</AudioClip>".len()..];
        // the clip's path, from its FileRef
        let mut doc = Document::default();
        let path = doc
            .parse(open_tag.to_string() + body + "</AudioClip>")
            .ok()
            .and_then(|_| doc.root())
            .map(|root| {
                let mut clips = Vec::new();
                audio_clips(root, &mut clips);
                clips.first().map(clip_path).unwrap_or_default()
            })
            .unwrap_or_default();
        let found = fields.iter().enumerate().position(|(k, (p, _))| !used[k] && *p == path);
        if let Some(k) = found {
            used[k] = true;
            let f = &fields[k].1;
            out.push_str(&tag("WarpMode", f.warp_mode));
            out.push_str(&tag("GranularityTones", f.settings.tones_grain));
            out.push_str(&tag("GranularityTexture", f.settings.texture_grain));
            out.push_str(&tag("FluctuationTexture", f.settings.texture_flux));
            out.push_str(&tag("TransientResolution", f.settings.beats_preserve));
            out.push_str(&tag("TransientLoopMode", f.settings.beats_loop));
            out.push_str(&tag("TransientEnvelope", f.settings.beats_envelope));
            out.push_str(&tag("ComplexProFormants", f.settings.pro_formants));
            out.push_str(&tag("ComplexProEnvelope", f.settings.pro_envelope));
            out.push_str(&tag("PitchCoarse", f.pitch_coarse));
            out.push_str(&tag("PitchFine", f.pitch_fine));
        }
        out.push_str(body);
        out.push_str("</AudioClip>");
    }
    out.push_str(rest);
    out
}

/// Applies one clip's fields to a channel's sampler, as the C++ ALS import does (`applyWarpMode` plus the
/// offline-transposition rule): Live's mode number to LYNX's method (3 = Re-Pitch resamples, 6 = Complex Pro),
/// the settings clamped to what LYNX keeps, and the clip's transposition (`PitchCoarse` + `PitchFine`/100) baked
/// into `stretch_pitch` for the modes that render it offline (Beats, Texture, Complex Pro) — for the others it
/// stays on the clip. Returns the pitch the clip itself should carry (0 when baked).
pub fn apply(s: &mut SamplerSettings, f: &WarpModeFields) -> f32 {
    let mode = f.warp_mode;
    s.keep_pitch = mode != 3;
    s.stretch_method = match mode {
        0 => StretchMethod::Beats,
        1 => StretchMethod::Tones,
        2 => StretchMethod::Texture,
        _ => StretchMethod::Complex,
    };
    let w = &f.settings;
    s.warp_modes.beats_preserve = w.beats_preserve.min(WarpModeSettings::PRESERVE_TRANSIENTS as u8);
    s.warp_modes.beats_loop = w.beats_loop.min(2);
    s.warp_modes.beats_envelope = w.beats_envelope.clamp(0.0, 100.0);
    s.warp_modes.tones_grain = w.tones_grain.clamp(WarpModeSettings::TONES_GRAIN_MIN as f32, WarpModeSettings::TONES_GRAIN_MAX as f32);
    s.warp_modes.texture_grain = w.texture_grain.clamp(WarpModeSettings::TEXTURE_GRAIN_MIN as f32, WarpModeSettings::TEXTURE_GRAIN_MAX as f32);
    s.warp_modes.texture_flux = w.texture_flux.clamp(0.0, 100.0);
    s.warp_modes.pro_formants = w.pro_formants.clamp(0.0, 100.0);
    s.warp_modes.pro_envelope = w.pro_envelope.clamp(8.0, 256.0);
    s.warp_modes.complex_pro = mode == 6;
    s.warp_modes.beats_law = w.beats_law;
    s.warp_modes.warp_law = w.warp_law;
    let transpose = (f.pitch_coarse + f.pitch_fine / 100.0).clamp(-48.0, 48.0);
    if s.keep_pitch && s.bakes_pitch() && transpose != 0.0 {
        s.stretch_pitch = transpose;
        0.0
    } else {
        transpose
    }
}

/// Every audio clip's warp markers (`WarpMarkers`/`WarpMarker` SecTime/BeatTime), keyed by sample path, in clip
/// order, each clip's markers sorted by (seconds, beats) as the C++ import sorts them. A clip with no markers
/// reads as an empty list.
pub fn read_warp_markers(xml: &str) -> Vec<(String, Vec<WarpPoint>)> {
    let mut doc = Document::default();
    if doc.parse(xml.to_string()).is_err() {
        return Vec::new();
    }
    let Some(root) = doc.root() else {
        return Vec::new();
    };
    let mut clips = Vec::new();
    audio_clips(root, &mut clips);
    let mut out = Vec::new();
    for clip in clips {
        let path = clip_path(&clip);
        let mut marks: Vec<WarpPoint> = Vec::new();
        if let Some(markers) = clip.find("WarpMarkers") {
            for m in markers.children("WarpMarker") {
                let num = |attr: &str| m.attr(attr).trim().parse::<f64>().unwrap_or(0.0);
                marks.push(WarpPoint { seconds: num("SecTime"), beats: num("BeatTime") });
            }
        }
        marks.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap_or(std::cmp::Ordering::Equal).then(a.beats.partial_cmp(&b.beats).unwrap_or(std::cmp::Ordering::Equal)));
        out.push((path, marks));
    }
    out
}

fn warp_markers_xml(points: &[WarpPoint]) -> String {
    let mut s = String::from("<WarpMarkers>");
    for (k, p) in points.iter().enumerate() {
        s += &format!("<WarpMarker Id=\"{k}\" SecTime=\"{}\" BeatTime=\"{}\" />", p.seconds, p.beats);
    }
    s += "</WarpMarkers>";
    s
}

/// The XML with each clip's warp markers written into its `AudioClip` (matched by sample path, first match wins):
/// an existing `WarpMarkers` element is replaced, otherwise one is appended at the clip's end. Clips whose path is
/// not in `markers` are left alone; an empty point list writes an empty element.
pub fn write_warp_markers(xml: &str, markers: &[(String, &[WarpPoint])]) -> String {
    // (share the clip walk with `write` by rebuilding with the same path matching)
    let mut out = String::with_capacity(xml.len() + markers.len() * 128);
    let mut rest = xml;
    let mut used = vec![false; markers.len()];
    while let Some(open) = rest.find("<AudioClip") {
        let (before, from_open) = rest.split_at(open);
        out.push_str(before);
        let Some(tag_end) = from_open.find('>') else {
            out.push_str(from_open);
            return out;
        };
        let (open_tag, after) = from_open.split_at(tag_end + 1);
        out.push_str(open_tag);
        let Some(close) = after.find("</AudioClip>") else {
            out.push_str(after);
            return out;
        };
        let (body, rest_part) = after.split_at(close);
        rest = &rest_part["</AudioClip>".len()..];
        let mut doc = Document::default();
        let path = doc
            .parse(open_tag.to_string() + body + "</AudioClip>")
            .ok()
            .and_then(|_| doc.root())
            .map(|root| {
                let mut clips = Vec::new();
                audio_clips(root, &mut clips);
                clips.first().map(clip_path).unwrap_or_default()
            })
            .unwrap_or_default();
        let found = markers.iter().enumerate().position(|(k, (p, _))| !used[k] && *p == path);
        let mut body = body.to_string();
        if let Some(k) = found {
            used[k] = true;
            let replacement = warp_markers_xml(markers[k].1);
            if let Some(start) = body.find("<WarpMarkers") {
                if let Some(end) = body[start..].find("</WarpMarkers>") {
                    body.replace_range(start..start + end + "</WarpMarkers>".len(), &replacement);
                } else if let Some(end) = body[start..].find("/>") {
                    body.replace_range(start..start + end + 2, &replacement);
                } else {
                    body.push_str(&replacement);
                }
            } else {
                body.push_str(&replacement);
            }
        }
        out.push_str(&body);
        out.push_str("</AudioClip>");
    }
    out.push_str(rest);
    out
}

/// The export's warp-marker points for a channel (`src/core/AlsExport.cpp`): the file's start and end, and in
/// between the channel's warp markers when they bend the tempo, each at its content beat (the file spans
/// `stretch_beats \u00b7 clip_stretch`). `seconds` is the file's length (0 or less: a 1 s span at the song tempo).
pub fn export_warp_points(s: &SamplerSettings, seconds: f64, bpm: f64, clip_stretch: f64) -> Vec<WarpPoint> {
    let span_seconds = if seconds > 0.0 { seconds } else { 1.0 };
    let beats_per_second = (if s.keep_pitch && s.stretch_beats > 0.0 && seconds > 0.0 {
        s.stretch_beats as f64 / seconds
    } else {
        bpm / 60.0
    }) * clip_stretch;
    let mut points = vec![
        WarpPoint { seconds: 0.0, beats: 0.0 },
        WarpPoint { seconds: span_seconds, beats: span_seconds * beats_per_second },
    ];
    if !(s.keep_pitch && s.stretch_beats > 0.0 && seconds > 0.0) || warp_stretch_map(&s.warp, seconds * 1000.0, 1000.0, s.stretch_beats as f64 * 1000.0).is_empty() {
        return points;
    }
    let mut beats_of: Vec<(f64, f64)> = Vec::new();
    for w in &s.warp {
        if beats_of.last().is_none_or(|last: &(f64, f64)| w.seconds > last.0 + 1.0e-9 && w.beats > last.1 + 1.0e-9) {
            beats_of.push((w.seconds, w.beats));
        }
    }
    let b0 = stretch_map_output(&beats_of, 0.0);
    let b1 = stretch_map_output(&beats_of, seconds);
    if !(b1 > b0) {
        return points;
    }
    let scale = s.stretch_beats as f64 * clip_stretch / (b1 - b0);
    points = vec![WarpPoint { seconds: 0.0, beats: 0.0 }];
    for (sec, beat) in &beats_of {
        if *sec > 1.0e-6 && *sec < seconds - 1.0e-6 {
            points.push(WarpPoint { seconds: *sec, beats: (beat - b0) * scale });
        }
    }
    points.push(WarpPoint { seconds, beats: (b1 - b0) * scale });
    points
}
