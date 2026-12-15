//! Offline mode (round 190nx): `LYNX_OFFLINE=1` in the environment, or `--offline` on the command
//! line, guarantees that LYNX SHARE opens no network connection of its own. Port of
//! `core/Offline.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static OFFLINE: AtomicBool = AtomicBool::new(false);

// `--offline` (set once, early in main); tests also use it to turn the mode on and off.
pub fn set(on: bool) {
    OFFLINE.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    OFFLINE.load(Ordering::Relaxed) || env_on()
}

// "1", "true", "yes", "on" or any other non-empty value except "0", "false", "no", "off".
fn env_on() -> bool {
    match std::env::var("LYNX_OFFLINE") {
        Ok(e) if !e.is_empty() => e != "0" && e != "false" && e != "no" && e != "off",
        _ => false,
    }
}

// English text of the reason (callers pass it through tr()).
pub const WHY_SHORT: &str = "offline mode (LYNX_OFFLINE or --offline)";

#[cfg(test)]
mod tests {
    use super::*;

    // offline190nx_the_environment_variable_and_the_flag_turn_the_mode_on
    #[test]
    fn the_environment_variable_and_the_flag_turn_the_mode_on() {
        let saved = std::env::var("LYNX_OFFLINE").unwrap_or_default();
        let set_env = |v: &str| {
            // (the test is the only reader of LYNX_OFFLINE)
            unsafe {
                if v.is_empty() {
                    std::env::remove_var("LYNX_OFFLINE");
                } else {
                    std::env::set_var("LYNX_OFFLINE", v);
                }
            }
        };
        set(false);
        set_env("");
        assert!(!enabled());
        for on in ["1", "true", "yes", "on", "anything"] {
            set_env(on);
            assert!(enabled());
        }
        for no in ["0", "false", "no", "off"] {
            set_env(no);
            assert!(!enabled());
        }
        set_env("");
        set(true); // --offline
        assert!(enabled());
        set(false);
        assert!(!enabled());
        set_env(&saved);
    }
}
