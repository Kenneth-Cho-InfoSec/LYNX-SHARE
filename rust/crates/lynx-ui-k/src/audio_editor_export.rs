//! Sending the edited audio out: file names, region export parts, the Playlist track search and the sampler sends.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp`'s output section (`safeTitle`, `exportRegions`,
//! `sendToPlaylist`, `sendRangeToNewSampler`, `sourceChannelValid`, `selectedSamplerChannel`). Writing the WAVs,
//! the file choosers and the song edits stay with the host; this module decides the names, the parts, where on
//! the Playlist the clip lands and which channel a send targets.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::meter::PPQ;
use lynx_core::song::Clip;
use lynx_engine::audio_edit as ae;

/// JUCE's `File::createLegalFileName`: the characters illegal in a file name become underscores.
pub fn legal_file_name(name: &str) -> String {
    name.chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect()
}

/// `safeTitle`: the document title as a legal file name, trimmed; "Audio" when nothing is left.
pub fn safe_title(title: &str) -> String {
    let t = legal_file_name(title).trim().to_string();
    if t.is_empty() { "Audio".to_string() } else { t }
}

/// One exported part: its frame range and the region's name (empty for a marker stretch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportPart {
    pub range: ae::Range,
    pub name: String,
}

/// `exportRegions`' parts: every region, or (with no regions) every stretch between markers — from the file's
/// start to the first marker after it, between markers, and from the last to the file's end.
pub fn export_parts(doc: &ae::Document) -> Vec<ExportPart> {
    let mut parts: Vec<ExportPart> = doc
        .markers
        .iter()
        .filter(|m| m.is_region())
        .map(|m| ExportPart { range: ae::Range::new(m.start, m.end), name: m.name.clone() })
        .collect();
    if parts.is_empty() {
        let mut from = 0i64;
        for m in &doc.markers {
            if m.start > from {
                parts.push(ExportPart { range: ae::Range::new(from, m.start), name: String::new() });
                from = m.start;
            }
        }
        if from > 0 && from < doc.audio.frames() {
            parts.push(ExportPart { range: ae::Range::new(from, doc.audio.frames()), name: String::new() });
        }
    }
    parts
}

/// The file name (without extension) of the `index`-th exported part: the region's legal name, or the safe
/// title and the 1-based number padded to two digits.
pub fn export_part_name(safe_title: &str, index: usize, part_name: &str) -> String {
    if part_name.is_empty() {
        format!("{} {:02}", safe_title, index + 1)
    } else {
        legal_file_name(part_name)
    }
}

/// Where `sendToPlaylist` puts the clip: its length (the audio's seconds at the song tempo, at least a sixteenth;
/// the C++ cast truncates), its start (the beat of the song position) and the first track with room for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaylistSlot {
    pub track: i32,
    pub start: i64,
    pub length: i64,
}

pub fn playlist_slot(seconds: f64, bpm: f64, position_ticks: i64, playlist: &[Clip]) -> PlaylistSlot {
    let length = (PPQ / 4).max((seconds * bpm / 60.0 * PPQ as f64) as i64);
    let start = (position_ticks / PPQ) * PPQ;
    let mut track = 0;
    loop {
        let busy = playlist
            .iter()
            .any(|c| c.track == track && c.start < start + length && c.end() > start);
        if !busy {
            break;
        }
        track += 1;
    }
    PlaylistSlot { track, start, length }
}

/// `sendRangeToNewSampler`'s part document: the range's audio under the document's title, its loop remapped when
/// the loop lies wholly inside the range. `None` for empty audio or an empty (clamped) range.
pub fn part_document(doc: &ae::Document, range: ae::Range) -> Option<ae::Document> {
    let range = ae::clamp(doc, range);
    if doc.audio.empty() || range.empty() {
        return None;
    }
    let mut part = ae::Document::new();
    part.audio = ae::copy(&doc.audio, range);
    part.title = doc.title.clone();
    if doc.has_loop() && doc.loop_start >= range.start && doc.loop_end <= range.end {
        ae::set_loop(&mut part, ae::Range::new(doc.loop_start - range.start, doc.loop_end - range.start));
    }
    Some(part)
}

/// The stem of the written edit file (`writeEditFile`'s `safeTitle() + " (edit)"`; a part send uses " (part)").
pub fn edit_file_stem(safe_title: &str, part: bool) -> String {
    format!("{} ({})", safe_title, if part { "part" } else { "edit" })
}

/// `sourceChannelValid`: the editor's channel source still points at the channel's current sample path.
pub fn source_channel_valid(is_channel: bool, index: i32, channels: &[ChannelDef], source_path: &str) -> bool {
    is_channel
        && index >= 0
        && (index as usize) < channels.len()
        && channels[index as usize].sample_path == source_path
}

/// `selectedSamplerChannel`: the selected channel when it plays a sample (a Sampler or an audio clip), else −1.
pub fn selected_sampler_channel(selected: i32, channels: &[ChannelDef]) -> i32 {
    if selected < 0 || selected as usize >= channels.len() {
        return -1;
    }
    match channels[selected as usize].instrument {
        InstrumentKind::Sampler | InstrumentKind::AudioClip => selected,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(frames: i64, title: &str) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio = ae::Audio { channels: vec![vec![0.5; frames as usize]], sample_rate: 1000.0 };
        d.title = title.into();
        d
    }

    #[test]
    fn safe_title_makes_legal_names() {
        assert_eq!(safe_title("my/tone:take?"), "my_tone_take_");
        assert_eq!(safe_title("  hi there  "), "hi there");
        assert_eq!(safe_title(""), "Audio");
        assert_eq!(safe_title("   "), "Audio");
        assert_eq!(legal_file_name("a\\b|c"), "a_b_c");
        assert_eq!(edit_file_stem("kick", false), "kick (edit)");
        assert_eq!(edit_file_stem("kick", true), "kick (part)");
    }

    #[test]
    fn export_parts_prefers_regions() {
        let mut d = doc(1000, "loop");
        d.markers.push(ae::Marker { start: 100, end: 300, name: "intro".into(), ..Default::default() });
        d.markers.push(ae::Marker { start: 400, end: 400, name: "plain".into(), ..Default::default() });
        d.markers.push(ae::Marker { start: 500, end: 700, name: "a/b".into(), ..Default::default() });
        let parts = export_parts(&d);
        assert_eq!(parts.len(), 2, "only the regions");
        assert_eq!(parts[0].range, ae::Range::new(100, 300));
        assert_eq!(export_part_name("loop", 0, &parts[0].name), "intro");
        assert_eq!(export_part_name("loop", 1, &parts[1].name), "a_b");
    }

    #[test]
    fn export_parts_fall_back_to_marker_stretches() {
        let mut d = doc(1000, "loop");
        d.markers.push(ae::Marker { start: 0, end: 0, ..Default::default() }); // at the very start: no stretch before it
        d.markers.push(ae::Marker { start: 300, end: 300, ..Default::default() });
        d.markers.push(ae::Marker { start: 700, end: 700, ..Default::default() });
        let parts = export_parts(&d);
        let ranges: Vec<ae::Range> = parts.iter().map(|p| p.range).collect();
        assert_eq!(ranges, vec![ae::Range::new(0, 300), ae::Range::new(300, 700), ae::Range::new(700, 1000)]);
        assert_eq!(export_part_name("loop", 0, ""), "loop 01");
        assert_eq!(export_part_name("loop", 11, ""), "loop 12");
        // no markers at all: no parts (the host shows "No regions or markers to export")
        assert!(export_parts(&doc(1000, "x")).is_empty());
    }

    #[test]
    fn playlist_slot_measures_and_finds_a_free_track() {
        // 1.5 s at 120 BPM = 3 beats = 2880 ticks; position 5000 ticks sits in beat 5 (4800)
        let slot = playlist_slot(1.5, 120.0, 5000, &[]);
        assert_eq!(slot, PlaylistSlot { track: 0, start: 4800, length: 2880 });
        // a clip overlapping that span on track 0 pushes it to track 1; one ending exactly at start does not
        let mut clip = Clip::default();
        clip.track = 0;
        clip.start = 4000;
        clip.length = 1000; // ends 5000 > 4800
        assert_eq!(playlist_slot(1.5, 120.0, 5000, &[clip.clone()]).track, 1);
        clip.start = 1920;
        clip.length = 2880; // ends exactly at 4800
        assert_eq!(playlist_slot(1.5, 120.0, 5000, &[clip]).track, 0);
        // a tiny audio still gets a sixteenth
        assert_eq!(playlist_slot(0.001, 120.0, 0, &[]).length, PPQ / 4);
    }

    #[test]
    fn part_document_keeps_title_and_remaps_a_contained_loop() {
        let mut d = doc(1000, "kick");
        d.loop_start = 200;
        d.loop_end = 600;
        let part = part_document(&d, ae::Range::new(100, 800)).unwrap();
        assert_eq!(part.audio.frames(), 700);
        assert_eq!(part.title, "kick");
        assert_eq!((part.loop_start, part.loop_end), (100, 500));
        // a loop sticking out of the range is dropped
        let part = part_document(&d, ae::Range::new(300, 800)).unwrap();
        assert!(!part.has_loop());
        // empty range / empty audio
        assert_eq!(part_document(&d, ae::Range::new(500, 500)), None);
        assert_eq!(part_document(&ae::Document::new(), ae::Range::new(0, 10)), None);
    }

    #[test]
    fn source_and_selected_channel_checks() {
        let mut a = ChannelDef::default();
        a.instrument = InstrumentKind::Sampler;
        a.sample_path = "kick.wav".into();
        let mut b = ChannelDef::default();
        b.instrument = InstrumentKind::Synth;
        let channels = vec![a, b];
        assert!(source_channel_valid(true, 0, &channels, "kick.wav"));
        assert!(!source_channel_valid(true, 0, &channels, "moved.wav"), "the channel was repointed");
        assert!(!source_channel_valid(false, 0, &channels, "kick.wav"), "not a channel source");
        assert!(!source_channel_valid(true, 5, &channels, "kick.wav"));
        assert_eq!(selected_sampler_channel(0, &channels), 0);
        assert_eq!(selected_sampler_channel(1, &channels), -1, "a synth plays no sample");
        assert_eq!(selected_sampler_channel(-1, &channels), -1);
        assert_eq!(selected_sampler_channel(9, &channels), -1);
    }
}
