//! Port of the pure-logic parts of `src/core/Mp3Encoder.{h,cpp}`:
//! `Mp3Scan`, `scan_mp3`, `plain_ascii`, and the decisions `Mp3Encoder::open`
//! makes before handing settings to LAME (channel normalisation and mode, the ID3
//! title/artist gating), plus `encode`/`finish` output-buffer sizing and
//! bookkeeping (`encode_output`/`finish_output`, the LAME call supplied by the
//! caller). The `Mp3Encoder` class itself wraps `libmp3lame` and is not ported
//! in this pure-Rust crate.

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

/// Error `Mp3Encoder::open` reports when `lame_init` fails.
pub const ENCODER_START_ERROR: &str = "the MP3 encoder could not start";
/// Error `Mp3Encoder::open` reports when `lame_init_params` rejects the settings.
pub const ENCODER_SETTINGS_ERROR: &str = "the MP3 encoder does not accept these settings";

/// The LAME channel mode `Mp3Encoder::open` selects from the normalised
/// channel count: `MONO` for one channel, `JOINT_STEREO` otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderMode {
    Mono,
    JointStereo,
}

/// Settings `Mp3Encoder::open` passes to LAME, with its own decisions applied:
/// anything but exactly one channel becomes two (`numChannels == 1 ? 1 : 2`,
/// so LAME runs joint-stereo rather than mono), the matching mode (`MONO`
/// vs `JOINT_STEREO`), quality 2, and no VBR tag (constant bitrate). Rates
/// and kbps pass through unchanged; whether LAME accepts them is
/// `lame_init_params`' call, which this crate does not make.
/// `title`/`artist` hold the fields `open` puts in the ID3 tag: a field is
/// kept only when it is non-empty and plain ASCII, each judged on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncoderConfig {
    pub input_rate: i32,
    pub output_rate: i32,
    /// Normalised channel count: 1 or 2.
    pub channels: i32,
    /// `channels == 1 ? MONO : JOINT_STEREO`.
    pub mode: EncoderMode,
    pub kbps: i32,
    /// LAME quality passed by `open` (near-best psychoacoustics).
    pub quality: i32,
    /// `open` always disables the VBR tag (CBR: no Xing header to patch).
    pub write_vbr_tag: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
}

impl EncoderConfig {
    /// `open` initialises an ID3v2 tag only when at least one of title/artist
    /// is non-empty plain ASCII.
    pub fn writes_id3(&self) -> bool {
        self.title.is_some() || self.artist.is_some()
    }

    /// The right-channel samples `encode` hands to LAME: for mono (`MONO`)
    /// it passes `left` again, ignoring `right` (`channels == 1 ? left :
    /// right` in `Mp3Encoder::encode`); otherwise `right` itself.
    pub fn right_channel<'a>(&self, left: &'a [f32], right: &'a [f32]) -> &'a [f32] {
        if self.channels == 1 {
            left
        } else {
            right
        }
    }
}

/// One ID3 field as `open` stores it: `Some` only for non-empty plain ASCII.
fn id3_field(s: &str) -> Option<String> {
    if !s.is_empty() && plain_ascii(s) {
        Some(s.to_owned())
    } else {
        None
    }
}

/// The settings `Mp3Encoder::open(input_rate, output_rate, num_channels, kbps,
/// title, artist)` would hand to LAME.
pub fn encoder_config(
    input_rate: i32,
    output_rate: i32,
    num_channels: i32,
    kbps: i32,
    title: &str,
    artist: &str,
) -> EncoderConfig {
    let channels = if num_channels == 1 { 1 } else { 2 };
    EncoderConfig {
        input_rate,
        output_rate,
        channels,
        mode: if channels == 1 {
            EncoderMode::Mono
        } else {
            EncoderMode::JointStereo
        },
        kbps,
        quality: 2,
        write_vbr_tag: false,
        title: id3_field(title),
        artist: id3_field(artist),
    }
}

/// `Mp3Encoder::open`'s control flow without LAME: if `init` (the
/// `lame_init` call) fails, the start error and `params` is never called;
/// otherwise `params` is `lame_init_params` on the config [`open`] built
/// from the same arguments, and its failure is the settings error. On
/// success the config is returned (the handle LAME owns stays caller's).
///
/// [`open`]: encoder_config
pub fn open_encoder(
    input_rate: i32,
    output_rate: i32,
    num_channels: i32,
    kbps: i32,
    title: &str,
    artist: &str,
    init: impl FnOnce() -> bool,
    params: impl FnOnce(&EncoderConfig) -> bool,
) -> Result<EncoderConfig, &'static str> {
    if !init() {
        return Err(ENCODER_START_ERROR);
    }
    let config = encoder_config(input_rate, output_rate, num_channels, kbps, title, artist);
    if !params(&config) {
        return Err(ENCODER_SETTINGS_ERROR);
    }
    Ok(config)
}

/// Output room `encode` reserves for `n` input frames:
/// `(std::size_t) (1.25 * n + 7200)` (double math, truncated). `encode`
/// returns before sizing when `n <= 0`; callers pass a positive count.
pub fn encode_capacity(n: i32) -> usize {
    (1.25 * f64::from(n) + 7200.0) as usize
}

/// Output room `finish` reserves for the flush: 7200 bytes.
pub fn finish_capacity() -> usize {
    7200
}

/// `Mp3Encoder::encode`'s output bookkeeping without LAME: `write` is the
/// `lame_encode_buffer_ieee_float` call. Returns the C++ result: `handle_open`
/// when `n <= 0` (nothing is written), else whether LAME succeeded. The bytes
/// LAME wrote are kept; a negative count (an error) keeps none.
pub fn encode_output(
    out: &mut Vec<u8>,
    n: i32,
    handle_open: bool,
    write: impl FnOnce(&mut [u8]) -> i32,
) -> bool {
    if !handle_open {
        return false;
    }
    if n <= 0 {
        return true;
    }
    let start = out.len();
    out.resize(start + encode_capacity(n), 0);
    let written = write(&mut out[start..]);
    out.resize(start + written.max(0) as usize, 0);
    written >= 0
}

/// `Mp3Encoder::encode` with the channel choice made: `write` is the
/// `lame_encode_buffer_ieee_float(left, channels == 1 ? left : right, n,
/// room)` call for the `left.len()` frames, and the bookkeeping (room,
/// keeping the written prefix, the negative-count error) is
/// [`encode_output`]'s. Mono passes the left block again, ignoring `right`.
pub fn encode_block(
    out: &mut Vec<u8>,
    config: &EncoderConfig,
    left: &[f32],
    right: &[f32],
    handle_open: bool,
    write: impl FnOnce(&[f32], &mut [u8]) -> i32,
) -> bool {
    let right = config.right_channel(left, right);
    encode_output(out, left.len() as i32, handle_open, |room| write(right, room))
}

/// `Mp3Encoder::finish`'s output bookkeeping without LAME: `write` is the
/// `lame_encode_flush` call. Returns whether LAME succeeded; the bytes it wrote
/// are kept, a negative count (an error) keeps none.
pub fn finish_output(
    out: &mut Vec<u8>,
    handle_open: bool,
    write: impl FnOnce(&mut [u8]) -> i32,
) -> bool {
    if !handle_open {
        return false;
    }
    let start = out.len();
    out.resize(start + finish_capacity(), 0);
    let written = write(&mut out[start..]);
    out.resize(start + written.max(0) as usize, 0);
    written >= 0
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

        // Free-format bitrate index 0
        let mut bad_bit = make_frame(9, 0, 0, false);
        bad_bit[2] &= 0x0f; // bit_index = 0
        assert_eq!(scan_mp3(&bad_bit), Mp3Scan::default());

        let mut bad_rate = make_frame(9, 0, 0, false);
        bad_rate[2] |= 0x0c; // rate_index = 3
        assert_eq!(scan_mp3(&bad_rate), Mp3Scan::default());
    }

    #[test]
    fn scan_stops_at_reserved_bitrate_layer_and_version_fields() {
        // scanMp3 breaks (keeping frames counted so far) on bitrate index 15,
        // any layer other than III, and any version other than MPEG-1.
        let mut bad15 = make_frame(9, 0, 0, false);
        bad15[2] = (15 << 4) | (bad15[2] & 0x0f);
        assert_eq!(scan_mp3(&bad15), Mp3Scan::default());

        // byte1 with the sync kept, so the break is the field check, not sync loss:
        // layer I (11), layer II (10), reserved layer (00);
        // MPEG-2.5 (00), reserved version (01), MPEG-2 (10).
        for byte1 in [0xffu8, 0xfd, 0xf9, 0xe3, 0xeb, 0xf3] {
            let mut bad = make_frame(9, 0, 0, false);
            bad[1] = byte1;
            assert_eq!(scan_mp3(&bad), Mp3Scan::default(), "byte1={byte1:#04x}");
        }

        // Mid-stream the valid frame before the bad header still counts.
        let mut bytes = make_frame(9, 0, 0, false);
        bytes.extend_from_slice(&bad15);
        let scan = scan_mp3(&bytes);
        assert_eq!(scan.frames, 1);
        assert_eq!(scan.kbps, 128);

        let mut bad_rate_mid = make_frame(9, 0, 0, false);
        bad_rate_mid[2] |= 0x0c; // rate_index = 3
        let mut bytes = make_frame(9, 0, 0, false);
        bytes.extend_from_slice(&bad_rate_mid);
        assert_eq!(scan_mp3(&bytes).frames, 1);
    }

    #[test]
    fn scan_counts_only_frames_before_junk_or_truncation() {
        // Non-sync junk where the next frame should be: stop, keep the first frame.
        let mut bytes = make_frame(9, 0, 0, false);
        bytes.extend_from_slice(&[0xff, 0x00, 0x90, 0x00]);
        bytes.extend_from_slice(&make_frame(9, 0, 0, false));
        assert_eq!(scan_mp3(&bytes).frames, 1);

        // Two trailing bytes are not a header.
        let mut bytes = make_frame(9, 0, 0, false);
        bytes.extend_from_slice(&[0xff, 0xfb]);
        assert_eq!(scan_mp3(&bytes).frames, 1);

        // A header whose body is cut still counts (scanMp3 only reads headers).
        let frame = make_frame(9, 0, 0, false);
        let scan = scan_mp3(&frame[..100]);
        assert_eq!(
            scan,
            Mp3Scan {
                frames: 1,
                kbps: 128,
                sample_rate: 44100,
                channels: 2,
            }
        );
        assert_eq!(scan_mp3(&frame[..3]), Mp3Scan::default());
    }

    #[test]
    fn scan_keeps_first_frames_rate_and_channels() {
        // Only frames==0 sets rate/channels; later frames advance by their own
        // rate/kbps frame length but never overwrite them.
        let mut bytes = make_frame(9, 0, 0, false); // 128 kbps, 44100, stereo
        bytes.extend_from_slice(&make_frame(9, 1, 0, true)); // 128 kbps, 48000, mono
        bytes.extend_from_slice(&make_frame(9, 0, 0, false));
        assert_eq!(
            scan_mp3(&bytes),
            Mp3Scan {
                frames: 3,
                kbps: 128,
                sample_rate: 44100,
                channels: 2,
            }
        );

        // Returning to the first bitrate after a mixed one still reports VBR.
        let mut bytes = make_frame(9, 0, 0, false);
        bytes.extend_from_slice(&make_frame(11, 0, 0, false)); // 192 kbps
        bytes.extend_from_slice(&make_frame(9, 0, 0, false));
        let scan = scan_mp3(&bytes);
        assert_eq!(scan.frames, 3);
        assert_eq!(scan.kbps, 0);
    }

    #[test]
    fn scan_channel_mode_only_mono_is_one_channel() {
        // (byte3 >> 6) == 3 is mono; stereo/joint/dual all scan as 2 channels.
        for mode in [0u8, 1, 2] {
            let mut frame = make_frame(9, 0, 0, false);
            frame[3] = mode << 6;
            assert_eq!(scan_mp3(&frame).channels, 2, "mode={mode}");
        }
        let mut frame = make_frame(9, 0, 0, false);
        frame[3] = 3 << 6;
        assert_eq!(scan_mp3(&frame).channels, 1);

        // Lowest table entries: 32 kbps at 32000 Hz.
        let mut bytes = make_frame(1, 2, 0, false);
        bytes.extend_from_slice(&make_frame(1, 2, 1, false));
        assert_eq!(
            scan_mp3(&bytes),
            Mp3Scan {
                frames: 2,
                kbps: 32,
                sample_rate: 32000,
                channels: 2,
            }
        );
    }

    #[test]
    fn scan_id3v2_size_masked_synch_safe_and_footer_flag_ignored() {
        // scanMp3 masks each size byte with 0x7f (unlike minimp3's skip, it
        // does not add a footer when flag bit 0x10 is set).
        let mut tag = make_id3v2(20);
        for b in &mut tag[6..10] {
            *b |= 0x80;
        }
        tag[5] |= 0x10; // footer flag, but no footer bytes follow the payload
        let mut bytes = tag;
        bytes.extend_from_slice(&make_frame(9, 0, 0, false));
        bytes.extend_from_slice(&make_frame(9, 0, 0, false));
        assert_eq!(scan_mp3(&bytes).frames, 2);
    }

    #[test]
    fn encoder_config_matches_dialogs84_open_calls() {
        // DialogsTests84.inc `export_mp3_encoder_frames`: the two tagged opens
        // and the untagged resampled one (96 kHz in, 48 kHz out, no title/artist).
        let stereo = encoder_config(44100, 44100, 2, 320, "Night Drive", "LYNX");
        assert_eq!(
            stereo,
            EncoderConfig {
                input_rate: 44100,
                output_rate: 44100,
                channels: 2,
                mode: EncoderMode::JointStereo,
                kbps: 320,
                quality: 2,
                write_vbr_tag: false,
                title: Some("Night Drive".into()),
                artist: Some("LYNX".into()),
            }
        );
        assert!(stereo.writes_id3());

        let mono = encoder_config(48000, 48000, 1, 128, "Night Drive", "LYNX");
        assert_eq!(mono.channels, 1);
        assert_eq!(mono.mode, EncoderMode::Mono);
        assert_eq!(mono.kbps, 128);
        assert!(mono.writes_id3());

        let resampled = encoder_config(96000, 48000, 2, 256, "", "");
        assert_eq!(resampled.input_rate, 96000);
        assert_eq!(resampled.output_rate, 48000);
        assert_eq!(resampled.title, None);
        assert_eq!(resampled.artist, None);
        assert!(!resampled.writes_id3());
    }

    #[test]
    fn encoder_config_id3_gating_and_channel_normalisation() {
        // Each field is judged on its own: a bad title does not drop a good artist.
        let bad_title = encoder_config(44100, 44100, 2, 128, "Café", "LYNX");
        assert_eq!(bad_title.title, None);
        assert_eq!(bad_title.artist.as_deref(), Some("LYNX"));
        assert!(bad_title.writes_id3());

        let bad_artist = encoder_config(44100, 44100, 2, 128, "Night Drive", "LYNX\n");
        assert_eq!(bad_artist.title.as_deref(), Some("Night Drive"));
        assert_eq!(bad_artist.artist, None);
        assert!(bad_artist.writes_id3());

        for (title, artist) in [("Café", "LYNX\x7f"), ("", ""), ("\t", "")] {
            let cfg = encoder_config(44100, 44100, 2, 128, title, artist);
            assert!(!cfg.writes_id3(), "{title:?}/{artist:?}");
        }
        // Whitespace-only but printable ASCII is kept (only emptiness is excluded).
        let spaces = encoder_config(44100, 44100, 2, 128, "  ", "");
        assert_eq!(spaces.title.as_deref(), Some("  "));

        // `numChannels == 1 ? 1 : 2`: everything else, including 0 and negatives, is stereo.
        assert_eq!(encoder_config(44100, 44100, 1, 128, "", "").channels, 1);
        for n in [0, 2, 3, -1] {
            assert_eq!(encoder_config(44100, 44100, n, 128, "", "").channels, 2, "channels={n}");
        }
    }

    #[test]
    fn encoder_mode_and_mono_right_alias_match_cpp_open_and_encode() {
        // open(): lame_set_mode(gf, channels == 1 ? MONO : JOINT_STEREO) on the
        // normalised count, so only exactly one input channel is mono.
        assert_eq!(
            encoder_config(44100, 44100, 1, 128, "", "").mode,
            EncoderMode::Mono
        );
        for n in [0, 2, 3, -1] {
            assert_eq!(
                encoder_config(44100, 44100, n, 128, "", "").mode,
                EncoderMode::JointStereo,
                "channels={n}"
            );
        }

        // encode(): lame_encode_buffer_ieee_float(..., left, channels == 1 ?
        // left : right, ...) — mono passes the left block again and never
        // reads the right one; stereo passes right through unchanged.
        let left = [0.25f32, -0.5];
        let right = [0.75f32, 1.0];
        let mono = encoder_config(44100, 44100, 1, 128, "", "");
        assert!(std::ptr::eq(mono.right_channel(&left, &right), &left));
        assert_eq!(mono.right_channel(&left, &[]), left);
        let stereo = encoder_config(44100, 44100, 2, 128, "", "");
        assert!(std::ptr::eq(stereo.right_channel(&left, &right), &right));
        assert_eq!(stereo.mode, EncoderMode::JointStereo);
    }

    #[test]
    fn open_encoder_matches_cpp_open_control_flow() {
        // lame_init fails: start error, lame_init_params never runs.
        let err = open_encoder(44100, 44100, 2, 320, "Night Drive", "LYNX", || false, |_| {
            panic!("params must not run when init failed")
        });
        assert_eq!(err, Err(ENCODER_START_ERROR));

        // lame_init_params rejects: settings error, and it saw the config
        // open() built (channels normalised, mode, quality, ID3 gating).
        let err = open_encoder(
            96000, 48000, 1, 256, "Night Drive", "Caf\u{e9}",
            || true,
            |cfg| {
                assert_eq!(cfg.channels, 1);
                assert_eq!(cfg.mode, EncoderMode::Mono);
                assert_eq!(cfg.input_rate, 96000);
                assert_eq!(cfg.output_rate, 48000);
                assert_eq!(cfg.quality, 2);
                assert!(!cfg.write_vbr_tag);
                assert_eq!(cfg.title.as_deref(), Some("Night Drive"));
                assert_eq!(cfg.artist, None);
                false
            },
        );
        assert_eq!(err, Err(ENCODER_SETTINGS_ERROR));

        // both succeed: the config open() handed LAME
        let cfg = open_encoder(44100, 44100, 2, 320, "", "", || true, |_| true).unwrap();
        assert_eq!(cfg.channels, 2);
        assert_eq!(cfg.mode, EncoderMode::JointStereo);
        assert!(!cfg.writes_id3());
    }

    #[test]
    fn encode_block_passes_the_cpp_channel_choice_to_lame() {
        // Stereo: LAME gets (left, right); mono: (left, left), right unread.
        let left = [0.1f32, 0.2, 0.3];
        let right = [0.9f32, 0.8, 0.7];
        let stereo = encoder_config(44100, 44100, 2, 128, "", "");
        let mut out = vec![9u8];
        let ok = encode_block(&mut out, &stereo, &left, &right, true, |r, room| {
            assert!(std::ptr::eq(r, &right[..]));
            assert_eq!(room.len(), encode_capacity(3));
            room[0] = 5;
            1
        });
        assert!(ok);
        assert_eq!(out, [9, 5]);

        let mono = encoder_config(44100, 44100, 1, 128, "", "");
        let mut out = vec![9u8];
        let ok = encode_block(&mut out, &mono, &left, &[], true, |r, _room| {
            assert!(std::ptr::eq(r, &left[..]));
            0
        });
        assert!(ok);
        assert_eq!(out, [9]);

        // No handle: false, nothing written (the C++ early return).
        let mut out = vec![9u8];
        assert!(!encode_block(&mut out, &stereo, &left, &right, false, |_, _| {
            panic!("no handle writes nothing")
        }));
        assert_eq!(out, [9]);
        // No frames with a handle: true, nothing written.
        assert!(encode_block(&mut out, &stereo, &[], &[], true, |_, _| {
            panic!("no frames write nothing")
        }));
        assert_eq!(out, [9]);
        // A LAME error keeps none of the room.
        assert!(!encode_block(&mut out, &stereo, &left, &right, true, |_, _| -1));
        assert_eq!(out, [9]);
    }

    #[test]
    fn encoder_capacities_match_cpp_sizing() {
        // encode: (size_t)(1.25 * n + 7200); finish: 7200.
        assert_eq!(encode_capacity(4096), 12_320); // the 4096-frame blocks of DialogsTests84
        assert_eq!(encode_capacity(1152), 8_640);
        assert_eq!(encode_capacity(3), 7_203);
        assert_eq!(encode_capacity(1), 7_201);
        assert_eq!(finish_capacity(), 7_200);
        assert_eq!(ENCODER_START_ERROR, "the MP3 encoder could not start");
        assert_eq!(ENCODER_SETTINGS_ERROR, "the MP3 encoder does not accept these settings");
    }

    #[test]
    fn encode_output_matches_cpp_bookkeeping() {
        // no handle: false, nothing written; n <= 0 with a handle: true, nothing written
        let mut out = vec![9u8];
        assert!(!encode_output(&mut out, 10, false, |_| panic!("no handle writes nothing")));
        assert_eq!(out, [9]);
        assert!(encode_output(&mut out, 0, true, |_| panic!("no frames write nothing")));
        assert!(encode_output(&mut out, -3, true, |_| panic!("no frames write nothing")));
        assert_eq!(out, [9]);

        // 4096-frame blocks (DialogsTests84): the C++ room, the written bytes kept
        let mut out = vec![9u8];
        let ok = encode_output(&mut out, 4096, true, |room| {
            assert_eq!(room.len(), encode_capacity(4096));
            assert!(room.iter().all(|&b| b == 0)); // resize() zeroes the room
            room[..3].copy_from_slice(&[1, 2, 3]);
            3
        });
        assert!(ok);
        assert_eq!(out, [9, 1, 2, 3]);

        // a LAME error keeps none of the room and reports false
        let mut out = vec![9u8];
        assert!(!encode_output(&mut out, 1152, true, |_| -1));
        assert_eq!(out, [9]);
    }

    #[test]
    fn finish_output_matches_cpp_bookkeeping() {
        let mut out = vec![9u8];
        assert!(!finish_output(&mut out, false, |_| panic!("no handle writes nothing")));
        assert_eq!(out, [9]);

        let mut out = vec![9u8];
        let ok = finish_output(&mut out, true, |room| {
            assert_eq!(room.len(), finish_capacity());
            room[0] = 7;
            1
        });
        assert!(ok);
        assert_eq!(out, [9, 7]);

        let mut out = vec![9u8];
        assert!(!finish_output(&mut out, true, |_| -2));
        assert_eq!(out, [9]);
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
