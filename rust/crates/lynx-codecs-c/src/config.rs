//! Encode-side configuration surface (`wavpack.h`): the `WavpackConfig`
//! struct, `CONFIG_*` / `QMODE_*` constants, and the decode-side snapshot
//! filled by `open_utils.c` (`WavpackFile::config`).
//!
//! The encoder itself (`pack_utils.c`: `WavpackSetConfiguration`,
//! `WavpackSetChannelLayout`, block packing) is not vendored, so no
//! encode-side validation is ported; on the decode path C leaves the
//! encode-only fields (`bitrate`, `shaping_weight`, `block_samples`,
//! `worker_threads`) at their zero-initialized values.

pub const CONFIG_HYBRID_FLAG: u32 = 8;
pub const CONFIG_JOINT_STEREO: u32 = 0x10;
pub const CONFIG_CROSS_DECORR: u32 = 0x20;
pub const CONFIG_HYBRID_SHAPE: u32 = 0x40;
pub const CONFIG_FAST_FLAG: u32 = 0x200;
pub const CONFIG_HIGH_FLAG: u32 = 0x800;
pub const CONFIG_VERY_HIGH_FLAG: u32 = 0x1000;
pub const CONFIG_BITRATE_KBPS: u32 = 0x2000;
pub const CONFIG_SHAPE_OVERRIDE: u32 = 0x8000;
pub const CONFIG_JOINT_OVERRIDE: u32 = 0x10000;
pub const CONFIG_DYNAMIC_SHAPING: u32 = 0x20000;
pub const CONFIG_CREATE_EXE: u32 = 0x40000;
pub const CONFIG_CREATE_WVC: u32 = 0x80000;
pub const CONFIG_OPTIMIZE_WVC: u32 = 0x100000;
pub const CONFIG_COMPATIBLE_WRITE: u32 = 0x400000;
pub const CONFIG_CALC_NOISE: u32 = 0x800000;
pub const CONFIG_EXTRA_MODE: u32 = 0x200_0000;
pub const CONFIG_SKIP_WVX: u32 = 0x400_0000;
pub const CONFIG_MD5_CHECKSUM: u32 = 0x800_0000;
pub const CONFIG_MERGE_BLOCKS: u32 = 0x1000_0000;
pub const CONFIG_PAIR_UNDEF_CHANS: u32 = 0x2000_0000;
pub const CONFIG_OPTIMIZE_32BIT: u32 = 0x4000_0000;
pub const CONFIG_OPTIMIZE_MONO: u32 = 0x8000_0000;

pub const QMODE_BIG_ENDIAN: i32 = 0x1;
pub const QMODE_SIGNED_BYTES: i32 = 0x2;
pub const QMODE_UNSIGNED_WORDS: i32 = 0x4;
pub const QMODE_REORDERED_CHANS: i32 = 0x8;
pub const QMODE_DSD_LSB_FIRST: i32 = 0x10;
pub const QMODE_DSD_MSB_FIRST: i32 = 0x20;
pub const QMODE_DSD_IN_BLOCKS: i32 = 0x40;
pub const QMODE_DSD_AUDIO: i32 = QMODE_DSD_LSB_FIRST | QMODE_DSD_MSB_FIRST;
pub const QMODE_ADOBE_MODE: i32 = 0x100;
pub const QMODE_NO_STORE_WRAPPER: i32 = 0x200;
pub const QMODE_CHANS_UNASSIGNED: i32 = 0x400;
pub const QMODE_IGNORE_LENGTH: i32 = 0x800;
pub const QMODE_RAW_PCM: i32 = 0x1000;
pub const QMODE_EVEN_BYTE_DEPTH: i32 = 0x2000;

/// `MODE_*` bits returned by `WavpackGetMode()` (`wavpack.h`).
pub const MODE_WVC: i32 = 0x1;
pub const MODE_LOSSLESS: i32 = 0x2;
pub const MODE_HYBRID: i32 = 0x4;
pub const MODE_FLOAT: i32 = 0x8;
pub const MODE_VALID_TAG: i32 = 0x10;
pub const MODE_HIGH: i32 = 0x20;
pub const MODE_FAST: i32 = 0x40;
pub const MODE_EXTRA: i32 = 0x80;
pub const MODE_APETAG: i32 = 0x100;
pub const MODE_SFX: i32 = 0x200;
pub const MODE_VERY_HIGH: i32 = 0x400;
pub const MODE_MD5: i32 = 0x800;
pub const MODE_XMODE: i32 = 0x7000;
pub const MODE_DNS: i32 = 0x8000;

/// `WP_FORMAT_*` values returned by `WavpackGetFileFormat()` (`wavpack.h`).
pub const WP_FORMAT_WAV: u8 = 0;
pub const WP_FORMAT_W64: u8 = 1;
pub const WP_FORMAT_CAF: u8 = 2;
pub const WP_FORMAT_DFF: u8 = 3;
pub const WP_FORMAT_DSF: u8 = 4;
pub const WP_FORMAT_AIF: u8 = 5;

/// `WAVPACK_MAX_CHANS`: max channels handled by the format and library.
pub const WAVPACK_MAX_CHANS: i32 = 4096;
/// `WAVPACK_MAX_CLI_CHANS`.
pub const WAVPACK_MAX_CLI_CHANS: i32 = 256;
/// `MAX_WAVPACK_SAMPLES`.
pub const MAX_WAVPACK_SAMPLES: i64 = (1 << 40) - 257;

/// `WavpackConfig` (`wavpack.h`), minus the unused `tag_strings` pointer;
/// `num_tag_strings` is kept (also unused upstream).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WavpackConfig {
    pub bitrate: f32,
    pub shaping_weight: f32,
    pub bits_per_sample: i32,
    pub bytes_per_sample: i32,
    pub qmode: i32,
    pub flags: u32,
    pub xmode: i32,
    pub num_channels: i32,
    pub float_norm_exp: i32,
    pub block_samples: i32,
    pub worker_threads: i32,
    pub sample_rate: i32,
    pub channel_mask: i32,
    pub md5_checksum: [u8; 16],
    pub md5_read: u8,
    pub num_tag_strings: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_wavpack_h() {
        assert_eq!(CONFIG_HYBRID_FLAG, 8);
        assert_eq!(CONFIG_FAST_FLAG, 0x200);
        assert_eq!(CONFIG_HIGH_FLAG, 0x800);
        assert_eq!(CONFIG_VERY_HIGH_FLAG, 0x1000);
        assert_eq!(CONFIG_EXTRA_MODE, 0x200_0000);
        assert_eq!(CONFIG_MD5_CHECKSUM, 0x800_0000);
        assert_eq!(CONFIG_OPTIMIZE_MONO, 0x8000_0000);
        assert_eq!(QMODE_DSD_AUDIO, 0x30);
        assert_eq!(QMODE_EVEN_BYTE_DEPTH, 0x2000);
        assert_eq!(WAVPACK_MAX_CLI_CHANS, 256);
        assert_eq!(MAX_WAVPACK_SAMPLES, (1i64 << 40) - 257);
        assert_eq!(MODE_WVC, 0x1);
        assert_eq!(MODE_LOSSLESS, 0x2);
        assert_eq!(MODE_HYBRID, 0x4);
        assert_eq!(MODE_FLOAT, 0x8);
        assert_eq!(MODE_VALID_TAG, 0x10);
        assert_eq!(MODE_HIGH, 0x20);
        assert_eq!(MODE_FAST, 0x40);
        assert_eq!(MODE_EXTRA, 0x80);
        assert_eq!(MODE_APETAG, 0x100);
        assert_eq!(MODE_SFX, 0x200);
        assert_eq!(MODE_VERY_HIGH, 0x400);
        assert_eq!(MODE_MD5, 0x800);
        assert_eq!(MODE_XMODE, 0x7000);
        assert_eq!(MODE_DNS, 0x8000);
        assert_eq!(WP_FORMAT_WAV, 0);
        assert_eq!(WP_FORMAT_W64, 1);
        assert_eq!(WP_FORMAT_CAF, 2);
        assert_eq!(WP_FORMAT_DFF, 3);
        assert_eq!(WP_FORMAT_DSF, 4);
        assert_eq!(WP_FORMAT_AIF, 5);
        assert_eq!(WAVPACK_MAX_CHANS, 4096);
    }

    #[test]
    fn default_config_is_zeroed() {
        let config = WavpackConfig::default();
        assert_eq!(config.bitrate, 0.0);
        assert_eq!(config.flags, 0);
        assert_eq!(config.md5_checksum, [0u8; 16]);
        assert_eq!(config.md5_read, 0);
    }
}
