//! Port of `src/core/Dropouts.h`'s cause and of the `AudioEngine::DropoutInfo` it fills.
//!
//! These belong to `lynx-core` / the engine crate: they are here because the plugin monitor
//! mirrors them and no shared crate has them yet.

/// Why a dropout happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cause {
    #[default]
    None,
    /// a block over its deadline, or the load near it
    Processing,
    /// the driver / system was late while the load stayed low
    System,
}

/// Under this highest load (1 = the whole deadline) a dropout is the system's, not the processing's.
pub const LOW_LOAD: f64 = 0.7;

/// What the engine reports about dropouts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropoutInfo {
    pub count: u64,
    pub processing: u64,
    pub system: u64,
    /// since the last one (-1: none yet)
    pub seconds_ago: i64,
    pub cause: Cause,
    /// "Insert 2 / 1 Serum", a channel's name; empty = not known
    pub slowest: String,
    pub slowest_ms: f64,
    /// the highest load around it (1 = the whole deadline)
    pub load: f64,
    /// the device's buffer
    pub buffer_ms: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let d = DropoutInfo::default();
        assert_eq!(d.count, 0);
        assert_eq!(d.cause, Cause::None);
        assert_eq!(LOW_LOAD, 0.7);
        assert_ne!(Cause::Processing, Cause::System);
    }
}
