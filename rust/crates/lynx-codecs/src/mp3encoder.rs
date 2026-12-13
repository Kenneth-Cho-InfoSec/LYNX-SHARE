//! Port of the pure-logic parts of `src/core/Mp3Encoder.{h,cpp}`:
//! `Mp3Scan`, `scan_mp3`, and `plain_ascii` (the `Mp3Encoder` class itself wraps
//! `libmp3lame`).

/// Summary of consecutive MPEG-1 Layer III frames found in an MP3 byte stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mp3Scan {
    pub frames: i32,
    /// Constant bitrate in kbps, or `0` when frames have differing bitrates (VBR)
    /// or no frames were found.
    pub kbps: i32,
    pub sample_rate: i32,
    pub channels: i32,
}

/// Returns `true` when every byte in `s` is printable 7-bit ASCII (`32..127`),
/// matching `plainAscii` in `core/Mp3Encoder.cpp`.
pub fn plain_ascii(s: &str) -> bool {
    s.bytes().all(|b| (32..127).contains(&b))
}

/// Parses MPEG-1 Layer III frame headers in `bytes` (after an optional ID3v2
/// tag): the number of frames found in a row, their bitrate (`kbps`, `0` when
/// they differ) and sample rate.
pub fn scan_mp3(bytes: &[u8]) -> Mp3Scan {
    const RATES1: [i32; 3] = [44100, 48000, 32000];
    const KBPS1: [i32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];

    let mut scan = Mp3Scan::default();
    let mut pos: usize = 0;

    if bytes.len() >= 10 && &bytes[..3] == b"ID3" {
        let tag_size = ((bytes[6] as usize & 0x7f) << 21)
            | ((bytes[7] as usize & 0x7f) << 14)
            | ((bytes[8] as usize & 0x7f) << 7)
            | (bytes[9] as usize & 0x7f);
        pos = 10usize.saturating_add(tag_size);
    }

    let mut mixed = false;

    while pos.saturating_add(4) <= bytes.len() {
        if bytes[pos] != 0xff || (bytes[pos + 1] & 0xe0) != 0xe0 {
            break;
        }
        let version = (bytes[pos + 1] >> 3) & 3; // 3 = MPEG-1
        let layer = (bytes[pos + 1] >> 1) & 3; // 1 = layer III
        let bit_index = (bytes[pos + 2] >> 4) as usize;
        let rate_index = ((bytes[pos + 2] >> 2) & 3) as usize;
        let padding = ((bytes[pos + 2] >> 1) & 1) as usize;
        if version != 3 || layer != 1 || bit_index == 0 || bit_index == 15 || rate_index == 3 {
            break;
        }
        let kbps = KBPS1[bit_index];
        let rate = RATES1[rate_index];
        if scan.frames == 0 {
            scan.kbps = kbps;
            scan.sample_rate = rate;
            scan.channels = if (bytes[pos + 3] >> 6) == 3 { 1 } else { 2 };
        } else if kbps != scan.kbps {
            mixed = true;
        }
        scan.frames += 1;
        pos += 144_000usize * (kbps as usize) / (rate as usize) + padding;
    }

    if mixed {
        scan.kbps = 0;
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    const CBR128_HEADER: &[u8] = include_bytes!("../tests/fixtures/cbr128_header.mp3");
    const CBR128_NOHEADER: &[u8] = include_bytes!("../tests/fixtures/cbr128_noheader.mp3");
    const MONO96_HEADER: &[u8] = include_bytes!("../tests/fixtures/mono96_header.mp3");
    const VBR_HEADER: &[u8] = include_bytes!("../tests/fixtures/vbr_header.mp3");
    const MPEG2_22K: &[u8] = include_bytes!("../tests/fixtures/mpeg2_22k.mp3");

    fn make_frame(bit_index: u8, rate_index: u8, padding: u8, mono: bool) -> Vec<u8> {
        const RATES: [usize; 3] = [44100, 48000, 32000];
        const KBPS: [usize; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
        let frame_len = 144_000 * KBPS[bit_index as usize] / RATES[rate_index as usize] + padding as usize;
        let mut frame = vec![0u8; frame_len];
        frame[0] = 0xff;
        frame[1] = 0xfb; // MPEG-1 (11), Layer III (01), no CRC (1)
        frame[2] = (bit_index << 4) | (rate_index << 2) | (padding << 1);
        frame[3] = if mono { 0xc0 } else { 0x40 }; // 3 = mono, 1 = joint stereo
        frame
    }

    fn make_id3v2(payload_len: usize) -> Vec<u8> {
        let mut tag = Vec::with_capacity(10 + payload_len);
        tag.extend_from_slice(b"ID3\x03\x00\x00");
        tag.push(((payload_len >> 21) & 0x7f) as u8);
        tag.push(((payload_len >> 14) & 0x7f) as u8);
        tag.push(((payload_len >> 7) & 0x7f) as u8);
        tag.push((payload_len & 0x7f) as u8);
        tag.resize(10 + payload_len, 0);
        tag
    }

    #[test]
    fn scans_synthetic_cbr_with_id3v2_like_dialogs_tests() {
        // Mirrors DialogsTests84.inc `export_mp3_encoder_frames`:
        // ID3v2 tag + CBR 320 kbps 44.1 kHz stereo, and CBR 128 kbps 48 kHz mono.
        let mut stereo_320 = make_id3v2(128);
        for _ in 0..38 {
            stereo_320.extend_from_slice(&make_frame(14, 0, 0, false));
        }
        let s1 = scan_mp3(&stereo_320);
        assert_eq!(
            s1,
            Mp3Scan {
                frames: 38,
                kbps: 320,
                sample_rate: 44100,
                channels: 2,
            }
        );

        let mut mono_128 = make_id3v2(256);
        for i in 0..42 {
            mono_128.extend_from_slice(&make_frame(9, 1, (i % 2) as u8, true));
        }
        let s2 = scan_mp3(&mono_128);
        assert_eq!(
            s2,
            Mp3Scan {
                frames: 42,
                kbps: 128,
                sample_rate: 48000,
                channels: 1,
            }
        );
    }

    #[test]
    fn mixed_bitrates_report_zero_kbps() {
        let mut bytes = make_frame(9, 0, 0, false); // 128 kbps
        bytes.extend_from_slice(&make_frame(11, 0, 0, false)); // 192 kbps
        let scan = scan_mp3(&bytes);
        assert_eq!(
            scan,
            Mp3Scan {
                frames: 2,
                kbps: 0,
                sample_rate: 44100,
                channels: 2,
            }
        );
    }

    #[test]
    fn scans_real_fixtures() {
        let cbr_hdr = scan_mp3(CBR128_HEADER);
        assert!(cbr_hdr.frames > 0);
        assert_eq!(cbr_hdr.kbps, 128);
        assert_eq!(cbr_hdr.sample_rate, 44100);
        assert_eq!(cbr_hdr.channels, 2);

        let cbr_nohdr = scan_mp3(CBR128_NOHEADER);
        assert!(cbr_nohdr.frames > 0);
        assert_eq!(cbr_nohdr.kbps, 128);
        assert_eq!(cbr_nohdr.sample_rate, 44100);
        assert_eq!(cbr_nohdr.channels, 2);

        let mono = scan_mp3(MONO96_HEADER);
        assert!(mono.frames > 0);
        assert_eq!(mono.kbps, 96);
        assert_eq!(mono.sample_rate, 44100);
        assert_eq!(mono.channels, 1);

        let vbr = scan_mp3(VBR_HEADER);
        assert!(vbr.frames > 0);
        assert_eq!(vbr.kbps, 0);
        assert_eq!(vbr.sample_rate, 44100);

        // MPEG-2 is outside scan_mp3's MPEG-1 Layer III scope.
        assert_eq!(scan_mp3(MPEG2_22K), Mp3Scan::default());
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert_eq!(scan_mp3(&[]), Mp3Scan::default());
        assert_eq!(scan_mp3(b"not an mp3"), Mp3Scan::default());
        assert_eq!(scan_mp3(&make_id3v2(500)[..10]), Mp3Scan::default());

        // Free-format bitrate index 0 or invalid 15
        let mut bad_bit = make_frame(9, 0, 0, false);
        bad_bit[2] &= 0x0f; // bit_index = 0
        assert_eq!(scan_mp3(&bad_bit), Mp3Scan::default());

        let mut bad_rate = make_frame(9, 0, 0, false);
        bad_rate[2] |= 0x0c; // rate_index = 3
        assert_eq!(scan_mp3(&bad_rate), Mp3Scan::default());
    }

    #[test]
    fn plain_ascii_matches_cpp() {
        assert!(plain_ascii(""));
        assert!(plain_ascii("Night Drive"));
        assert!(plain_ascii(" ~!@#$%^&*()_+-="));
        assert!(!plain_ascii("Night\nDrive"));
        assert!(!plain_ascii("Night\x7fDrive"));
        assert!(!plain_ascii("Café"));
    }
}
