//! Port of the pure parts of `src/platform/NativeEmbed.{h,cpp}` and the editor-scaling marks.
//!
//! The native child view itself is OS/JUCE-only: a child HWND on Windows, an NSView on macOS, an XEmbed window on
//! Linux. What is portable is which CLAP window API a platform uses and how a hosted editor's reported size maps
//! onto LYNX's window (round 190oh, FL's wrapper Settings › GUI).

/// The CLAP window API this platform uses (matches `CLAP_WINDOW_API_*`).
pub fn clap_window_api() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "cocoa"
    } else {
        "x11"
    }
}

/// The marks `setEditorScaling` puts on an editor: DPI-unaware, and whether its reported size is in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorScaling {
    pub dpi_unaware: bool,
    /// the C++ `lynxScaleEditorDimensions` property: set by either option
    pub scale_editor_dimensions: bool,
}

/// The marks for an editor (`setEditorScaling`), before it is told scale 1 so that it sizes itself again.
pub fn editor_scaling(dpi_unaware: bool, scale_dims: bool) -> EditorScaling {
    EditorScaling { dpi_unaware, scale_editor_dimensions: dpi_unaware || scale_dims }
}

impl EditorScaling {
    /// The scale a reported editor size is divided by (1 for a marked editor).
    pub fn size_scale(&self, primary_scale: f64) -> f64 {
        if self.scale_editor_dimensions { 1.0 } else { primary_scale }
    }

    /// The scale the plugin is told (1 for a DPI-unaware editor).
    pub fn content_scale(&self, primary_scale: f64) -> f64 {
        if self.dpi_unaware { 1.0 } else { primary_scale }
    }
}

/// How many of the window `native_window` and the windows inside it are DPI-unaware, and how many there are.
/// `-1` where there is no such thing (not Windows, or no window): the C++ walks HWNDs with user32.
pub fn dpi_unaware_window_count(_native_window: usize) -> (i32, i32) {
    (-1, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_api_per_platform() {
        let expected = if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "cocoa" } else { "x11" };
        assert_eq!(clap_window_api(), expected);
    }

    #[test]
    fn editor_scaling_marks_and_scales() {
        // an unmarked editor is sized as before: everything by the display's scale
        let plain = EditorScaling::default();
        assert_eq!(plain.size_scale(1.5), 1.5);
        assert_eq!(plain.content_scale(1.5), 1.5);
        // DPI-unaware: the plugin is told 1, its size is in the window's pixels
        let unaware = editor_scaling(true, false);
        assert!(unaware.scale_editor_dimensions);
        assert_eq!(unaware.size_scale(1.5), 1.0);
        assert_eq!(unaware.content_scale(1.5), 1.0);
        // "Scale editor dimensions": size taken as logical pixels, content scale still the display's
        let dims = editor_scaling(false, true);
        assert_eq!(dims.size_scale(1.5), 1.0);
        assert_eq!(dims.content_scale(1.5), 1.5);
        // either option marks the dimensions
        assert!(editor_scaling(false, true).scale_editor_dimensions);
        assert!(!editor_scaling(false, false).scale_editor_dimensions);
        assert_eq!(dpi_unaware_window_count(0), (-1, 0));
    }
}
