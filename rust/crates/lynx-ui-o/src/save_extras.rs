//! Port of `src/core/SaveExtras.h`: the three LYNX extras for saving and exporting (off by default), kept as process
//! flags read by the windows. `ui-options.txt` reads / writes them in the host.

use std::sync::atomic::{AtomicBool, Ordering};

static ALWAYS_COLLECT: AtomicBool = AtomicBool::new(false);
static EXPORT_NO_DIALOG: AtomicBool = AtomicBool::new(false);
static SAVE_WINDOW_ALWAYS: AtomicBool = AtomicBool::new(false);

/// Issue #251: "Always collect and save" - every save first copies the project's outside files into
/// `<project folder>/Samples/Imported` and switches the project to the copies.
pub fn always_collect() -> bool {
    ALWAYS_COLLECT.load(Ordering::Relaxed)
}

pub fn set_always_collect(on: bool) {
    ALWAYS_COLLECT.store(on, Ordering::Relaxed);
}

/// Issue #215: "Export to the File name's folder without asking" - Export... writes straight to the resolved name
/// inside the export folder, without the file dialog (an existing file is still confirmed).
pub fn export_no_dialog() -> bool {
    EXPORT_NO_DIALOG.load(Ordering::Relaxed)
}

pub fn set_export_no_dialog(on: bool) {
    EXPORT_NO_DIALOG.store(on, Ordering::Relaxed);
}

/// PR #373: "Save as and Save to new project folder use the Save as window (LYNX)".
pub fn save_window_always() -> bool {
    SAVE_WINDOW_ALWAYS.load(Ordering::Relaxed)
}

pub fn set_save_window_always(on: bool) {
    SAVE_WINDOW_ALWAYS.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    // one flags test: the process-wide values, restored after it
    #[test]
    fn extras_are_off_by_default_and_can_be_set() {
        let (a, b, c) = (always_collect(), export_no_dialog(), save_window_always());
        assert!(!a && !b && !c);
        set_always_collect(true);
        set_export_no_dialog(true);
        set_save_window_always(true);
        assert!(always_collect() && export_no_dialog() && save_window_always());
        set_always_collect(a);
        set_export_no_dialog(b);
        set_save_window_always(c);
    }
}
