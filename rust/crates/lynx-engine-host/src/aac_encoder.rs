//! Port of `src/engine/AacEncoder.{h,cpp}`: M4A export. LYNX ships no AAC encoder; the operating
//! system's is called (Windows Media Foundation, macOS AudioToolbox). On Linux and the BSDs no system
//! AAC encoder can be called without bundling one, so it is not available (the branch ported here).
//!
//! The platform encoders are behind [`AacBackend`]; [`NoSystemEncoder`] is the Linux / BSD answer.

/// The system's AAC encoder.
pub trait AacBackend {
    fn available(&self) -> bool;
    /// Why it is not available ("" when it is).
    fn unavailable_reason(&self) -> String;
    /// Writes `frames` frames of `channels` (1 or 2) float channels at `sample_rate` as AAC-LC at `kbps`.
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        utf8_path: &str,
        left: &[f32],
        right: &[f32],
        frames: i64,
        channels: i32,
        sample_rate: i32,
        kbps: i32,
    ) -> Result<(), String>;
}

/// Linux and the BSDs: no system AAC encoder to call.
pub struct NoSystemEncoder;

impl AacBackend for NoSystemEncoder {
    fn available(&self) -> bool {
        false
    }
    fn unavailable_reason(&self) -> String {
        "M4A (AAC) export is not available on Linux: it uses the operating system's AAC encoder (Windows, macOS)".to_string()
    }
    fn encode(&self, _: &str, _: &[f32], _: &[f32], _: i64, _: i32, _: i32, _: i32) -> Result<(), String> {
        Err(self.unavailable_reason())
    }
}

pub fn available(backend: &dyn AacBackend) -> bool {
    backend.available()
}

pub fn unavailable_reason(backend: &dyn AacBackend) -> String {
    backend.unavailable_reason()
}

#[allow(clippy::too_many_arguments)]
pub fn encode(
    backend: &dyn AacBackend,
    utf8_path: &str,
    left: &[f32],
    right: &[f32],
    frames: i64,
    channels: i32,
    sample_rate: i32,
    kbps: i32,
) -> Result<(), String> {
    backend.encode(utf8_path, left, right, frames, channels, sample_rate, kbps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_system_encoder_on_linux() {
        let e = NoSystemEncoder;
        assert!(!available(&e));
        assert!(unavailable_reason(&e).contains("not available on Linux"));
        assert!(encode(&e, "out.m4a", &[0.0], &[0.0], 1, 2, 44100, 128).is_err());
    }

    struct Fake;
    impl AacBackend for Fake {
        fn available(&self) -> bool {
            true
        }
        fn unavailable_reason(&self) -> String {
            String::new()
        }
        fn encode(&self, path: &str, l: &[f32], r: &[f32], frames: i64, channels: i32, rate: i32, kbps: i32) -> Result<(), String> {
            assert_eq!((path, frames, channels, rate, kbps), ("x.m4a", 2, 2, 48000, 160));
            assert_eq!(l.len(), 2);
            assert_eq!(r.len(), 2);
            Ok(())
        }
    }

    #[test]
    fn the_interface_passes_everything_through() {
        assert!(available(&Fake));
        assert_eq!(unavailable_reason(&Fake), "");
        encode(&Fake, "x.m4a", &[0.0, 1.0], &[1.0, 0.0], 2, 2, 48000, 160).unwrap();
    }
}
