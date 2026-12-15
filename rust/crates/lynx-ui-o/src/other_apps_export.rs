//! Non-drawing logic of `src/ui/OtherAppsExport.cpp`: the text of the bundle report, the MIDI events' values, the
//! exported track's name and the contents card's height. The window, the renders, the MIDI / Live / FL writes and the
//! zip stay with the host.

use crate::file_names;

/// `BundleReportPanel`'s text: the files not written first (each indented), a blank line, then the files written.
/// `tr` translates a template with its `{0}`s.
pub fn bundle_report_text(written: &[String], failed: &[String], tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut text = String::new();
    if !failed.is_empty() {
        text.push_str(&tr("Not written:", &[]));
        text.push('\n');
        for f in failed {
            text.push_str("  ");
            text.push_str(f);
            text.push('\n');
        }
        text.push('\n');
    }
    text.push_str(&tr("Written:", &[]));
    text.push('\n');
    for w in written {
        text.push_str("  ");
        text.push_str(w);
        text.push('\n');
    }
    text
}

/// `write`'s step count for the progress bar: each stem, the mixdown, the MIDI files, the Live set, the FL project
/// (counts 2).
pub fn bundle_steps(stems: usize, has_mixdown: bool) -> f64 {
    stems as f64 + f64::from(has_mixdown) + 1.0 + 1.0 + 2.0
}

/// `OtherAppsPanel::update`'s text: what the bundle holds, its bullets, the optional mixdown and the zipped line.
/// `tr` translates a template with its `{0}`s.
pub fn bundle_contents_text(
    stems: usize,
    midi: usize,
    all_midi: bool,
    mixdown: bool,
    zip: bool,
    tr: impl Fn(&str, &[&str]) -> String,
) -> String {
    let dot = "• ";
    let mut text = String::new();
    text.push_str(dot);
    text.push_str(&tr(
        "Stems: {0} audio file(s), one per track (WAV, 24-bit, all the same length)",
        &[&stems.to_string()],
    ));
    text.push('\n');
    text.push_str(dot);
    if midi == 0 && !all_midi {
        text.push_str(&tr("MIDI: none (no notes in the song)", &[]));
    } else {
        text.push_str(&tr(
            "MIDI: {0} file(s) with the tempo and the key",
            &[&(midi + usize::from(all_midi)).to_string()],
        ));
    }
    text.push('\n');
    text.push_str(dot);
    text.push_str(&tr("Ableton Live set (.als), with its samples", &[]));
    text.push('\n');
    text.push_str(dot);
    text.push_str(&tr("FL Studio project (.flp)", &[]));
    text.push('\n');
    if mixdown {
        text.push_str(dot);
        text.push_str(&tr("Mixdown (WAV)", &[]));
        text.push('\n');
    }
    text.push_str(dot);
    text.push_str(&tr("README.txt: tempo, key and how to bring the files in", &[]));
    text.push('\n');
    if zip {
        text.push_str(&tr("Everything zipped into one .zip file.", &[]));
    }
    text
}

/// `writeMidi`'s velocity: 1..127 (a silent note still sounds), rounded.
pub fn midi_velocity(velocity: f32) -> u8 {
    (velocity * 127.0).round().clamp(1.0, 127.0) as u8
}

/// `writeMidi`'s MIDI channel from a note's colour (0-based): 1..16.
pub fn midi_channel(colour: i32) -> i32 {
    (colour + 1).clamp(1, 16)
}

/// `writeMidi`'s note-off tick: at least one tick after the note-on.
pub fn midi_note_off(start: i64, length: i64) -> i64 {
    start + length.max(1)
}

/// `writeMidi`'s tempo meta event (microseconds a quarter note), at least 1 bpm.
pub fn midi_tempo_microseconds(bpm: f64) -> i32 {
    (60_000_000.0 / bpm.max(1.0)).round() as i32
}

/// `writeMidi`'s track name for a channel: its name, or "Channel" when there is no such channel.
pub fn midi_track_name(name: Option<&str>) -> &str {
    name.unwrap_or("Channel")
}

/// `exportOneTrack`'s track name: the track's own, or "Track {0}" (1-based) when it has none.
/// `tr` translates a template with its `{0}`s.
pub fn track_name(name: &str, track: i32, tr: impl Fn(&str, &[&str]) -> String) -> String {
    if name.is_empty() { tr("Track {0}", &[&(track + 1).to_string()]) } else { name.to_string() }
}

/// `exportOneTrack`'s file name: "<track>.mid", else "<project or LYNX SHARE> - <track>.wav", made legal.
pub fn track_export_file_name(as_midi: bool, project_name: &str, track_name: &str) -> String {
    let name = if as_midi {
        format!("{track_name}.mid")
    } else {
        let project = if project_name.is_empty() { "LYNX SHARE" } else { project_name };
        format!("{project} - {track_name}.wav")
    };
    file_names::legal_name(&name)
}

/// `OtherAppsPanel::resized`'s card height: 14 px plus 15 px a line, at least one line.
pub fn bundle_card_height(lines: usize) -> i32 {
    14 + 15 * lines.max(1) as i32
}

/// `juce::StringArray::fromLines (text.trim())`: how many non-empty lines the text has.
pub fn contents_lines(text: &str) -> usize {
    text.trim().split(['\n', '\r']).filter(|l| !l.is_empty()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(template: &str, args: &[&str]) -> String {
        let mut out = template.to_string();
        for (i, a) in args.iter().enumerate() {
            out = out.replace(&format!("{{{i}}}"), a);
        }
        out
    }

    // OtherAppsExport.cpp `write()` and `OtherAppsPanel::update()`
    #[test]
    fn the_bundle_plan_counts_and_contents() {
        assert_eq!(bundle_steps(3, false), 7.0);
        assert_eq!(bundle_steps(3, true), 8.0);
        assert_eq!(bundle_steps(0, false), 4.0);

        let text = bundle_contents_text(3, 2, false, false, false, tr);
        assert!(text.starts_with("• Stems: 3 audio file(s), one per track (WAV, 24-bit, all the same length)\n"));
        assert!(text.contains("• MIDI: 2 file(s) with the tempo and the key\n")); // (2 tracks, no all-MIDI file)
        assert!(text.contains("• Ableton Live set (.als), with its samples\n• FL Studio project (.flp)\n"));
        assert!(!text.contains("Mixdown") && !text.contains("zipped"));
        assert!(text.ends_with("• README.txt: tempo, key and how to bring the files in\n"));

        let text = bundle_contents_text(0, 0, false, true, true, tr);
        assert!(text.contains("• MIDI: none (no notes in the song)\n"));
        assert!(text.contains("• Mixdown (WAV)\n"));
        assert!(text.ends_with("Everything zipped into one .zip file."));
        // the all-MIDI file is counted when there are notes but no track files
        assert!(bundle_contents_text(0, 0, true, false, false, tr).contains("• MIDI: 1 file(s)"));
    }

    #[test]
    fn the_bundle_report_lists_failures_first() {
        let written = vec!["Mix.wav".to_string(), "Song.mid".to_string()];
        let failed = vec!["Bass.wav: disk full".to_string()];
        assert_eq!(
            bundle_report_text(&written, &failed, tr),
            "Not written:\n  Bass.wav: disk full\n\nWritten:\n  Mix.wav\n  Song.mid\n"
        );
        // nothing failed: the written list alone
        assert_eq!(bundle_report_text(&written, &[], tr), "Written:\n  Mix.wav\n  Song.mid\n");
        // nothing written: the failures, then an empty written list
        assert_eq!(bundle_report_text(&[], &failed, tr), "Not written:\n  Bass.wav: disk full\n\nWritten:\n");
        assert_eq!(bundle_report_text(&[], &[], tr), "Written:\n");
    }

    // OtherAppsExport.cpp `writeMidi`: the velocity, the channel from the colour and the note-off
    #[test]
    fn midi_notes_are_clamped_and_last_a_tick() {
        assert_eq!(midi_velocity(0.0), 1); // a silent note still sounds
        assert_eq!(midi_velocity(-1.0), 1);
        assert_eq!(midi_velocity(0.5), 64);
        assert_eq!(midi_velocity(1.0), 127);
        assert_eq!(midi_velocity(2.0), 127);

        assert_eq!(midi_channel(0), 1);
        assert_eq!(midi_channel(15), 16);
        assert_eq!(midi_channel(-5), 1);
        assert_eq!(midi_channel(20), 16);

        assert_eq!(midi_note_off(100, 20), 120);
        assert_eq!(midi_note_off(100, 0), 101); // a zero-length note is one tick
        assert_eq!(midi_note_off(100, -3), 101);

        assert_eq!(midi_tempo_microseconds(120.0), 500_000);
        assert_eq!(midi_tempo_microseconds(60.0), 1_000_000);
        assert_eq!(midi_tempo_microseconds(0.0), 60_000_000); // at least 1 bpm
        assert_eq!(midi_tempo_microseconds(0.5), 60_000_000);

        assert_eq!(midi_track_name(Some("Bass")), "Bass");
        assert_eq!(midi_track_name(Some("")), ""); // a channel with no name stays empty
        assert_eq!(midi_track_name(None), "Channel");
    }

    // OtherAppsExport.cpp `exportOneTrack`: the track's fallback name and the file name
    #[test]
    fn a_track_export_is_named_after_the_project_and_track() {
        assert_eq!(track_name("", 2, tr), "Track 3");
        assert_eq!(track_name("Bass", 2, tr), "Bass");

        assert_eq!(track_export_file_name(false, "Song", "Bass"), "Song - Bass.wav");
        assert_eq!(track_export_file_name(false, "", "Bass"), "LYNX SHARE - Bass.wav");
        assert_eq!(track_export_file_name(true, "Song", "Bass"), "Bass.mid"); // MIDI: the track alone
        assert_eq!(track_export_file_name(true, "", "a/b"), "a_b.mid"); // made legal
        assert_eq!(track_export_file_name(false, "a:b", "c*d"), "a_b - c_d.wav");
    }

    // OtherAppsExport.cpp `OtherAppsPanel::resized`: the card fits its lines
    #[test]
    fn the_contents_card_fits_its_lines() {
        assert_eq!(contents_lines("a\nb\nc\n"), 3);
        assert_eq!(contents_lines("  \n a \n\n b \n"), 2); // trimmed, empty lines dropped
        assert_eq!(contents_lines(""), 0);

        assert_eq!(bundle_card_height(0), 29); // at least one line
        assert_eq!(bundle_card_height(6), 104);
        assert_eq!(bundle_card_height(7), 119); // with the "zipped" line

        let five = bundle_contents_text(3, 2, false, false, false, tr);
        let seven = bundle_contents_text(3, 2, false, true, true, tr);
        assert_eq!(contents_lines(&five), 5); // stems, MIDI, Live, FL, README
        assert_eq!(contents_lines(&seven), 7); // plus the mixdown and the "zipped" line
        assert_eq!(bundle_card_height(contents_lines(&seven)), 119);
    }
}
