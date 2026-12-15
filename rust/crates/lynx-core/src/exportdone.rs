//! Issue #280 (round 190qr): what LYNX does when an export (Export audio, stems, sections) has finished —
//! two LYNX extras, off by default. FL Studio 2026 closes its render window and says nothing (its only
//! option is "Show file(s) when complete"; LYNX puts the result in the hint bar, round 170h).
//! Settings › LYNX extras, ui-options.txt "exportDoneSound" / "exportDoneWindow". No JUCE.
//!
//! Port of `core/ExportDone.h` (header-only in the C++). The C++ `std::function<void()> playSound` (bound
//! by the app to its engine's preview voice; empty in tests and off-screen runs) is a plain function
//! pointer here: the app installs a non-capturing callback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static SOUND: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicBool = AtomicBool::new(false);

/// "Play a sound when an export finishes": LYNX's short chime through the audio device.
pub fn sound() -> bool {
    SOUND.load(Ordering::Relaxed)
}

pub fn set_sound(on: bool) {
    SOUND.store(on, Ordering::Relaxed);
}

/// "Show a window when an export finishes": the file(s), length, peak and loudness, with Show in folder
/// and OK buttons.
pub fn window() -> bool {
    WINDOW.load(Ordering::Relaxed)
}

pub fn set_window(on: bool) {
    WINDOW.store(on, Ordering::Relaxed);
}

fn play_sound_slot() -> &'static Mutex<Option<fn()>> {
    static SLOT: OnceLock<Mutex<Option<fn()>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// The app plays the chime (bound by the app to its engine's preview voice); empty in tests and
/// off-screen runs. Installing `None` clears the binding.
pub fn set_play_sound(callback: Option<fn()>) {
    *play_sound_slot().lock().unwrap_or_else(|e| e.into_inner()) = callback;
}

/// Play the bound chime, if any (the C++ calls the empty `std::function` only when the sound extra is on;
/// the binding itself is what is stored here).
pub fn play_sound() {
    let callback = *play_sound_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(callback) = callback {
        callback();
    }
}

pub fn has_play_sound() -> bool {
    play_sound_slot().lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static CHIMES: AtomicU32 = AtomicU32::new(0);
    fn chime() {
        CHIMES.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn off_by_default_and_the_chime_binding() {
        set_sound(false);
        set_window(false);
        set_play_sound(None);
        assert!(!sound() && !window()); // FL says nothing when an export finishes
        assert!(!has_play_sound());
        play_sound(); // empty binding: a no-op in tests and off-screen runs, as in the C++

        set_sound(true);
        set_window(true);
        assert!(sound() && window());

        let before = CHIMES.load(Ordering::SeqCst);
        set_play_sound(Some(chime));
        assert!(has_play_sound());
        play_sound();
        play_sound();
        assert_eq!(CHIMES.load(Ordering::SeqCst), before + 2);

        set_play_sound(None);
        set_sound(false);
        set_window(false);
        assert!(!has_play_sound() && !sound() && !window());
    }
}
