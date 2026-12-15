//! Non-drawing logic of `src/ui/FlStudioExportDialog.cpp`: the plan line under the export options, the report's
//! body text and the file / render folder names. The window, the render thread and the FL Studio export itself stay
//! with the host.

use crate::file_names;

/// What LYNX-only plugins become in the FL Studio project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxOnly {
    /// Option A: render them to audio first (sounds the same).
    RenderAudio,
    /// Option B: the nearest FL plugin (stays editable, may sound different).
    Substitute,
}

/// The file's extension for the chosen format: a zipped loop package or a plain project.
pub fn export_extension(zip: bool) -> &'static str {
    if zip { ".zip" } else { ".flp" }
}

/// `FlExportPanel::update`'s text: what the chosen mode does with the plan's channels and inserts, then what the
/// report lists. `tr` translates a template with its `{0}`s.
pub fn plan_text(mode: LynxOnly, channels: usize, inserts: usize, tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut text = if mode == LynxOnly::RenderAudio {
        if channels == 0 && inserts == 0 {
            tr("Nothing needs rendering: everything goes over as FL Studio's own data.", &[])
        } else {
            let channels = channels.to_string();
            let inserts = inserts.to_string();
            tr(
                "{0} channel(s) and {1} mixer insert(s) will be rendered to audio first.",
                &[&channels, &inserts],
            )
        }
    } else {
        tr(
            "LYNX-only effects become the nearest FL plugin where there is one; LYNX-only instruments are left out.",
            &[],
        )
    };
    text.push('\n');
    text.push_str(&tr("A report lists what went over exactly, what was rendered, replaced or left out.", &[]));
    text
}

/// `ReportPanel`'s body: the export's report, or that everything went over.
pub fn report_body(text: &str, tr: impl Fn(&str, &[&str]) -> String) -> String {
    if text.is_empty() { tr("Everything went over as FL Studio's own data.", &[]) } else { text.to_string() }
}

/// `chooseFile`'s start name: the project's legal name and the format's extension.
pub fn export_file_name(project_name: &str, zip: bool) -> String {
    format!("{}{}", file_names::legal_name(project_name), export_extension(zip))
}

/// `FlExportThread`'s render folder's name: the package's temporary folder, else "<target stem> audio"
/// beside the project.
pub fn render_folder_name(zip: bool, target_stem: &str) -> String {
    if zip { "LYNX FL export".to_string() } else { format!("{target_stem} audio") }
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

    // FlStudioExportDialog.cpp `chooseFile()`
    #[test]
    fn the_export_extension_follows_the_format() {
        assert_eq!(export_extension(true), ".zip");
        assert_eq!(export_extension(false), ".flp");
    }

    // FlStudioExportDialog.cpp `update()`
    #[test]
    fn the_plan_line_names_what_is_rendered_or_substituted() {
        assert_eq!(
            plan_text(LynxOnly::RenderAudio, 0, 0, tr),
            "Nothing needs rendering: everything goes over as FL Studio's own data.\nA report lists what went over exactly, what was rendered, replaced or left out."
        );
        assert_eq!(
            plan_text(LynxOnly::RenderAudio, 2, 3, tr),
            "2 channel(s) and 3 mixer insert(s) will be rendered to audio first.\nA report lists what went over exactly, what was rendered, replaced or left out."
        );
        assert_eq!(
            plan_text(LynxOnly::Substitute, 2, 3, tr),
            "LYNX-only effects become the nearest FL plugin where there is one; LYNX-only instruments are left out.\nA report lists what went over exactly, what was rendered, replaced or left out."
        );
    }

    // FlStudioExportDialog.cpp `ReportPanel`, `chooseFile` and `FlExportThread`
    #[test]
    fn the_report_names_and_render_folder() {
        assert_eq!(report_body("", tr), "Everything went over as FL Studio's own data.");
        assert_eq!(report_body("3 channels left out", tr), "3 channels left out");

        assert_eq!(export_file_name("Song", false), "Song.flp");
        assert_eq!(export_file_name("Song", true), "Song.zip");
        assert_eq!(export_file_name("a/b", false), "a_b.flp");

        assert_eq!(render_folder_name(false, "Song"), "Song audio");
        assert_eq!(render_folder_name(true, "Song"), "LYNX FL export"); // the package's temporary folder
    }
}
