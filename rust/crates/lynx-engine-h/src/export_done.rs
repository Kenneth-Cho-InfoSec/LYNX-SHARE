//! What LYNX does when an export finishes. Port of `src/core/ExportDone.h` (issue #280, round 190qr).
//!
//! Two LYNX extras, off by default: play a short chime and/or show a window with the file(s), length, peak and
//! loudness. The app binds the chime to its engine's preview voice.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static SOUND: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicBool = AtomicBool::new(false);

/// "Play a sound when an export finishes".
pub fn sound() -> bool {
    SOUND.load(Ordering::Relaxed)
}
pub fn set_sound(on: bool) {
    SOUND.store(on, Ordering::Relaxed);
}

/// "Show a window when an export finishes".
pub fn window() -> bool {
    WINDOW.load(Ordering::Relaxed)
}
pub fn set_window(on: bool) {
    WINDOW.store(on, Ordering::Relaxed);
}

type Hook = Box<dyn Fn() + Send>;
static PLAY_SOUND: Mutex<Option<Hook>> = Mutex::new(None);

/// Binds (or, with `None`, clears) what plays the chime; empty in tests and off-screen runs.
pub fn set_play_sound(hook: Option<Hook>) {
    *PLAY_SOUND.lock().unwrap() = hook;
}

/// Plays the chime when one is bound.
pub fn play_sound() {
    if let Some(hook) = PLAY_SOUND.lock().unwrap().as_ref() {
        hook();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_hook() {
        assert!(!sound() && !window());
        set_sound(true);
        set_window(true);
        assert!(sound() && window());
        set_sound(false);
        set_window(false);
        let hits = std::sync::Arc::new(AtomicBool::new(false));
        let flag = hits.clone();
        set_play_sound(Some(Box::new(move || flag.store(true, Ordering::Relaxed))));
        play_sound();
        assert!(hits.load(Ordering::Relaxed));
        set_play_sound(None);
    }
}
