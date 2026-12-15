//! Non-drawing logic of `src/ui/DawProjectExport.cpp`: the key a hosted plugin's record is kept under, the text of the
//! report after writing, the embedded-sample limit and names, and the target's file name. The window, the sample
//! reading and the file writing stay with the host.

use crate::file_names;

/// `maxEmbeddedBytes`: a sample bigger than this is referenced where it is instead of embedded.
pub const MAX_EMBEDDED_BYTES: i64 = 512 << 20;

/// `recordKey`: an instrument's record and an effect's never collide (the prefix, then the id and the state).
pub fn record_key(id: &str, state: &str, instrument: bool) -> String {
    format!("{}\x1f{}\x1f{}", if instrument { "i" } else { "e" }, id, state)
}

/// `DawProjectThread::report`'s text: "<file> saved.", then either that everything went over or the notes, at most 30
/// lines and the count of the rest. `tr` translates a template with its `{0}`s.
pub fn report_text(file_name: &str, notes: &[String], tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut text = tr("{0} saved.", &[file_name]);
    if notes.is_empty() {
        text.push_str("\n\n");
        text.push_str(&tr("Everything went over to the DAWproject file.", &[]));
    } else {
        text.push_str("\n\n");
        text.push_str(&tr("Not carried over or approximated:", &[]));
        for note in notes.iter().take(30) {
            text.push_str("\n- ");
            text.push_str(note);
        }
        if notes.len() > 30 {
            text.push('\n');
            text.push_str(&tr("... and {0} more", &[&(notes.len() - 30).to_string()]));
        }
    }
    text
}

/// `writeWith`'s `readFile` for a sample decoded to WAV / FLAC: embedded when it has bytes and fits.
pub fn embeds_decoded(size: i64) -> bool {
    size != 0 && size <= MAX_EMBEDDED_BYTES
}

/// `writeWith`'s `readFile` for a file read as it is: embedded when it exists and fits.
pub fn embeds_file(exists: bool, size: i64) -> bool {
    exists && size <= MAX_EMBEDDED_BYTES
}

/// `embeddedName`: a decoded sample goes in under its stem and the format it was written as; any
/// other file keeps its own name.
pub fn embedded_sample_name(file_name: &str, decoded: bool, flac: bool) -> String {
    if decoded {
        format!("{}{}", file_names::without_extension(file_name), if flac { ".flac" } else { ".wav" })
    } else {
        file_name.to_string()
    }
}

/// `showDawProjectExport`'s suggested name: the project's legal name (or "LYNX SHARE") and ".dawproject".
pub fn dawproject_file_name(project_name: &str) -> String {
    let stem = file_names::legal_name(if project_name.is_empty() { "LYNX SHARE" } else { project_name });
    format!("{stem}.dawproject")
}

/// `showDawProjectExport`'s target: ".dawproject" kept, else made the extension.
pub fn with_dawproject_extension(path: &str) -> String {
    if file_names::has_extension(path, "dawproject") { path.to_string() } else { file_names::with_extension(path, "dawproject") }
}

/// `sampleFormat`: a sample can be described when it has a rate and a length; its seconds, rate and
/// channels.
pub fn sample_format(frames: i64, sample_rate: i32, channels: i32) -> Option<(f64, i32, i32)> {
    if sample_rate <= 0 {
        return None;
    }
    let seconds = frames as f64 / f64::from(sample_rate);
    if seconds > 0.0 { Some((seconds, sample_rate, channels)) } else { None }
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

    #[test]
    fn plugin_records_are_keyed_by_kind_id_and_state() {
        assert_eq!(record_key("VST3-abc", "state1", true), "i\x1fVST3-abc\x1fstate1");
        assert_eq!(record_key("VST3-abc", "state1", false), "e\x1fVST3-abc\x1fstate1");
        // the same plugin as an instrument and as an effect: two records
        assert_ne!(record_key("x", "s", true), record_key("x", "s", false));
    }

    #[test]
    fn the_report_lists_at_most_thirty_notes() {
        assert_eq!(report_text("Song.dawproject", &[], tr), "Song.dawproject saved.\n\nEverything went over to the DAWproject file.");
        let few = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            report_text("Song.dawproject", &few, tr),
            "Song.dawproject saved.\n\nNot carried over or approximated:\n- a\n- b"
        );
        let many: Vec<String> = (0..32).map(|i| format!("n{i}")).collect();
        let text = report_text("Song.dawproject", &many, tr);
        assert!(text.ends_with("\n- n29\n... and 2 more"));
        assert!(!text.contains("n30"));
        // exactly 30: no count line
        let text = report_text("x", &many[..30], tr);
        assert!(text.contains("- n29") && !text.contains("more"));
    }

    // DawProjectExport.cpp `writeWith`'s readFile: the 512 MiB embed limit
    #[test]
    fn samples_are_embedded_only_under_the_limit() {
        assert_eq!(MAX_EMBEDDED_BYTES, 536_870_912);
        assert!(!embeds_decoded(0)); // nothing decoded
        assert!(embeds_decoded(1));
        assert!(embeds_decoded(MAX_EMBEDDED_BYTES));
        assert!(!embeds_decoded(MAX_EMBEDDED_BYTES + 1));
        assert!(!embeds_file(false, 0)); // no file
        assert!(embeds_file(true, 0));
        assert!(embeds_file(true, MAX_EMBEDDED_BYTES));
        assert!(!embeds_file(true, MAX_EMBEDDED_BYTES + 1));
    }

    // DawProjectExport.cpp `embeddedName` and `showDawProjectExport`: the names and the extension
    #[test]
    fn embedded_and_target_names() {
        assert_eq!(embedded_sample_name("kick.wav", false, true), "kick.wav"); // read as it is
        assert_eq!(embedded_sample_name("kick.wv", true, false), "kick.wav"); // decoded to a WAV
        assert_eq!(embedded_sample_name("kick.wv", true, true), "kick.flac"); // or a lossless FLAC
        assert_eq!(embedded_sample_name("a.b.wv", true, false), "a.b.wav");
        assert_eq!(embedded_sample_name(".hidden", true, false), ".wav"); // JUCE: a dotfile has no stem

        assert_eq!(dawproject_file_name("Song"), "Song.dawproject");
        assert_eq!(dawproject_file_name(""), "LYNX SHARE.dawproject");
        assert_eq!(dawproject_file_name("a/b"), "a_b.dawproject");

        assert_eq!(with_dawproject_extension("Song"), "Song.dawproject");
        assert_eq!(with_dawproject_extension("Song.dawproject"), "Song.dawproject");
        assert_eq!(with_dawproject_extension("Song.DAWPROJECT"), "Song.DAWPROJECT"); // any case
        assert_eq!(with_dawproject_extension("Song.flp"), "Song.dawproject");
    }

    // DawProjectExport.cpp `sampleFormat`: the sample's seconds, rate and channels, else nothing
    #[test]
    fn a_sample_format_needs_a_rate_and_a_length() {
        assert_eq!(sample_format(48000, 48000, 2), Some((1.0, 48000, 2)));
        assert_eq!(sample_format(24000, 48000, 1), Some((0.5, 48000, 1)));
        assert_eq!(sample_format(0, 48000, 2), None); // no length
        assert_eq!(sample_format(48000, 0, 2), None); // no rate
        assert_eq!(sample_format(48000, -48000, 2), None);
        assert_eq!(sample_format(-1, 48000, 2), None);
    }
}
