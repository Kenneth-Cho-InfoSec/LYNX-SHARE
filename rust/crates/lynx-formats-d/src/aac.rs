//! M4A export (AAC-LC in an MPEG-4 audio file), encoded by the operating system's own encoder. Port of
//! `src/engine/AacEncoder.{h,cpp}`.
//!
//! LYNX ships no AAC encoder of its own: Windows uses Media Foundation
//! (`aac_windows.rs`, `AacEncoderWindows.cpp`) and macOS AudioToolbox (`aac_macos.rs`,
//! `AacEncoderMac.cpp`). On Linux and the BSDs no system AAC encoder can be called without bundling
//! one, so [`available`] is false there and the Export window leaves M4A out.

use std::path::Path;

#[cfg(target_os = "macos")]
#[path = "aac_macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "aac_windows.rs"]
mod platform;
#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use std::path::Path;

    pub fn available() -> bool {
        false
    }

    pub fn unavailable_reason() -> String {
        "M4A (AAC) export is not available on Linux: it uses the operating system's AAC encoder (Windows, macOS)"
            .to_string()
    }

    pub fn encode(_path: &Path, _prepared: &super::Prepared) -> Result<(), String> {
        Err(unavailable_reason())
    }
}

// The OS modules are type-checked on every host (no linking): they cannot run elsewhere, but
// their Rust must still compile.
#[cfg(all(test, feature = "os-typecheck", not(windows)))]
#[path = "aac_windows.rs"]
mod windows_typecheck;
#[cfg(all(test, feature = "os-typecheck", not(target_os = "macos")))]
#[path = "aac_macos.rs"]
mod macos_typecheck;

/// Whether this system can write M4A (checked once by the platform code, then cached).
pub fn available() -> bool {
    platform::available()
}

/// Why [`available`] is false, for the command line and the window's tooltip ("" when available).
pub fn unavailable_reason() -> String {
    if available() {
        String::new()
    } else {
        platform::unavailable_reason()
    }
}

/// The validated, interleaving-ready input every platform encoder takes.
#[derive(Debug)]
#[allow(dead_code)] // the OS encoder modules read it; on Linux only the tests do
pub(crate) struct Prepared {
    pub channels: usize,
    pub sample_rate: u32,
    pub kbps: u32,
    pub frames: usize,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// The portable part of `encode`: channel, rate and bitrate handling and the samples kept at hand.
pub(crate) fn prepare(
    left: &[f32],
    right: &[f32],
    frames: u64,
    channels: i32,
    sample_rate: i32,
    kbps: i32,
) -> Result<Prepared, String> {
    let channels = if channels == 1 { 1 } else { 2 };
    if sample_rate != 44100 && sample_rate != 48000 {
        return Err("M4A export: the AAC encoder takes 44100 or 48000 Hz".into());
    }
    let kbps = if kbps <= 112 {
        96
    } else if kbps <= 144 {
        128
    } else if kbps <= 176 {
        160
    } else {
        192
    };
    if frames == 0 || left.is_empty() {
        return Err("M4A export: nothing to write".into());
    }
    let right = if right.is_empty() { left } else { right };
    let frames = (frames as usize).min(left.len()).min(right.len());
    if frames == 0 {
        return Err("M4A export: nothing to write".into());
    }
    Ok(Prepared {
        channels,
        sample_rate: sample_rate as u32,
        kbps: kbps as u32,
        frames,
        left: left[..frames].to_vec(),
        right: right[..frames].to_vec(),
    })
}

/// Writes `frames` frames of `channels` (1 or 2) float channels as AAC-LC at `kbps` into the MPEG-4
/// file at `path`. Fails with [`unavailable_reason`] when the system cannot encode.
#[allow(clippy::too_many_arguments)]
pub fn encode(
    path: &Path,
    left: &[f32],
    right: &[f32],
    frames: u64,
    channels: i32,
    sample_rate: i32,
    kbps: i32,
) -> Result<(), String> {
    if !available() {
        return Err(unavailable_reason());
    }
    let prepared = prepare(left, right, frames, channels, sample_rate, kbps)?;
    platform::encode(path, &prepared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_matches_the_platform() {
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert!(!available());
            assert!(unavailable_reason().contains("not available on Linux"));
            let err = encode(Path::new("/tmp/x.m4a"), &[0.0], &[0.0], 1, 1, 44100, 128).unwrap_err();
            assert!(err.contains("not available on Linux"));
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            // the OS encoder decides; the reason is empty exactly when it is available
            assert_eq!(unavailable_reason().is_empty(), available());
        }
    }

    #[test]
    fn prepares_channels_rate_and_bitrate() {
        let p = prepare(&[0.0, 0.5, -0.5], &[1.0, -1.0, 0.0], 3, 3, 44100, 100).expect("prepares");
        assert_eq!((p.channels, p.sample_rate, p.kbps, p.frames), (2, 44100, 96, 3));
        assert_eq!(p.left, [0.0, 0.5, -0.5]);
        assert_eq!(p.right, [1.0, -1.0, 0.0]);

        // mono: the right channel is the left one
        let p = prepare(&[0.1, 0.2], &[], 2, 1, 48000, 200).expect("prepares");
        assert_eq!((p.channels, p.kbps), (1, 192));
        assert_eq!(p.right, p.left);

        // other channel counts become stereo, other rates are refused
        assert_eq!(prepare(&[0.0], &[0.0], 1, 7, 44100, 128).unwrap().channels, 2);
        assert!(prepare(&[0.0], &[0.0], 1, 2, 22050, 128).unwrap_err().contains("44100 or 48000"));
        // nothing to write
        assert!(prepare(&[], &[], 0, 2, 44100, 128).unwrap_err().contains("nothing to write"));
        // a frame count beyond the samples is clamped, not read out of bounds
        assert_eq!(prepare(&[0.0, 0.0], &[0.0, 0.0], 99, 2, 44100, 128).unwrap().frames, 2);
    }
}
