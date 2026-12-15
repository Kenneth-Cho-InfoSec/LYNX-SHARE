//! Non-drawing logic of `src/ui/FlmExportDialog.cpp`: the text of the list after saving a copy as an FL Studio Mobile
//! project, the file's name and the loss line for missing samples. The window, the file choosers and the writing stay
//! with the host.

use crate::file_names;

/// One thing the copy loses (`core/FlmExport.h`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlmExportLoss {
    /// English, with `{0}` for `detail` (translated by the UI).
    pub text: String,
    /// What it applies to (names).
    pub detail: String,
    /// true: the copy may sound different; false: left out, the sound stays.
    pub sound: bool,
}

/// `flmExportLossText`: the losses grouped into "May sound different there:" and "Left out (the sound stays):", one
/// "- " line each; nothing lost says the copy holds the whole project. `tr` translates a template with its `{0}`s.
pub fn flm_export_loss_text(lost: &[FlmExportLoss], tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut sound = String::new();
    let mut other = String::new();
    for l in lost {
        let line = format!("- {}\n", tr(&l.text, &[&l.detail]).trim_end());
        if l.sound { sound.push_str(&line) } else { other.push_str(&line) }
    }
    let mut text = String::new();
    if !sound.is_empty() {
        text.push_str(&tr("May sound different there:", &[]));
        text.push('\n');
        text.push_str(&sound);
        text.push('\n');
    }
    if !other.is_empty() {
        text.push_str(&tr("Left out (the sound stays):", &[]));
        text.push('\n');
        text.push_str(&other);
    }
    if text.is_empty() {
        text = tr("Nothing is lost: the copy holds the whole project.", &[]);
    }
    text.trim_end().to_string()
}

/// `showFlmExportDialog`'s file name: the project's legal name and ".flm".
pub fn flm_file_name(project_name: &str) -> String {
    format!("{}.flm", file_names::legal_name(project_name))
}

/// The chooser's result: ".flm" kept, else made the extension.
pub fn with_flm_extension(path: &str) -> String {
    if file_names::has_extension(path, "flm") { path.to_string() } else { file_names::with_extension(path, "flm") }
}

/// `writeFlmCopy`'s loss line for samples not found on this computer (none when all were there).
pub fn missing_samples_loss(missing: usize) -> Option<FlmExportLoss> {
    if missing == 0 {
        return None;
    }
    Some(FlmExportLoss {
        text: "Samples not found on this computer ({0}): their notes stay, FL Studio Mobile plays nothing for them".into(),
        detail: missing.to_string(),
        sound: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // the C++ `tr (template, {0})`: fill {0} with the first argument, leave a template without one as it is
    fn tr(template: &str, args: &[&str]) -> String {
        match args.first() {
            Some(a) => template.replace("{0}", a),
            None => template.to_string(),
        }
    }

    #[test]
    fn losses_are_grouped_and_trimmed() {
        let lost = [
            FlmExportLoss { text: "Sample {0} is missing".into(), detail: "kick.wav".into(), sound: true },
            FlmExportLoss { text: "Effect {0} has no copy  ".into(), detail: "Delay".into(), sound: false },
            FlmExportLoss { text: "Plugin {0} is a stand-in".into(), detail: "Synth".into(), sound: true },
        ];
        assert_eq!(
            flm_export_loss_text(&lost, tr),
            "May sound different there:\n- Sample kick.wav is missing\n- Plugin Synth is a stand-in\n\nLeft out (the sound stays):\n- Effect Delay has no copy"
        );
        // one group only: no heading for the other, no blank line at the end
        assert_eq!(
            flm_export_loss_text(&lost[1..2], tr),
            "Left out (the sound stays):\n- Effect Delay has no copy"
        );
        assert_eq!(flm_export_loss_text(&lost[..1], tr), "May sound different there:\n- Sample kick.wav is missing");
        // nothing lost
        assert_eq!(flm_export_loss_text(&[], tr), "Nothing is lost: the copy holds the whole project.");
    }

    #[test]
    fn each_group_keeps_the_entries_order() {
        let lost = [
            FlmExportLoss { text: "other 1".into(), detail: String::new(), sound: false },
            FlmExportLoss { text: "sound 1".into(), detail: String::new(), sound: true },
            FlmExportLoss { text: "other 2".into(), detail: String::new(), sound: false },
            FlmExportLoss { text: "sound 2".into(), detail: String::new(), sound: true },
        ];
        // the sound group is always printed first, each group in the list's order
        assert_eq!(
            flm_export_loss_text(&lost, tr),
            "May sound different there:\n- sound 1\n- sound 2\n\nLeft out (the sound stays):\n- other 1\n- other 2"
        );
        // a translated line with nothing left: the dash stays, the trailing blanks go
        let empty = [FlmExportLoss { text: "  ".into(), detail: "x".into(), sound: true }];
        let blanks = |t: &str, _: &[&str]| if t == "  " { "   ".to_string() } else { t.to_string() };
        assert_eq!(flm_export_loss_text(&empty, blanks), "May sound different there:\n-");
        // the detail fills every {0}, a template without one is unchanged
        let two = [FlmExportLoss { text: "{0} and {0}".into(), detail: "d".into(), sound: true }];
        assert_eq!(flm_export_loss_text(&two, tr), "May sound different there:\n- d and d");
    }

    // FlmExportDialog.cpp `showFlmExportDialog` / the chooser and `writeFlmCopy`
    #[test]
    fn the_copy_name_and_the_missing_samples_line() {
        assert_eq!(flm_file_name("Song"), "Song.flm");
        assert_eq!(flm_file_name("a/b"), "a_b.flm");

        assert_eq!(with_flm_extension("Song"), "Song.flm");
        assert_eq!(with_flm_extension("Song.flm"), "Song.flm");
        assert_eq!(with_flm_extension("Song.FLM"), "Song.FLM"); // any case
        assert_eq!(with_flm_extension("Song.wav"), "Song.flm");

        assert_eq!(missing_samples_loss(0), None); // every sample was there
        let loss = missing_samples_loss(3).unwrap();
        assert_eq!(loss.detail, "3");
        assert!(loss.sound); // the notes stay, the sound goes
        assert_eq!(
            flm_export_loss_text(&[loss], tr),
            "May sound different there:\n- Samples not found on this computer (3): their notes stay, FL Studio Mobile plays nothing for them"
        );
    }
}
