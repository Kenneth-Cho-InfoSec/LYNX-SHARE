//! Port of `src/core/Mp3Decoder.{h,cpp}`: MP3 decoding on top of minimp3, with
//! FL Studio's timing (the Xing/Info frame plays as silence, nothing trimmed)
//! and gapless timing (the LAME/Lavc delay and padding removed).

use crate::minimp3::core::{
    hdr_frame_samples, mp3dec_decode_frame, mp3dec_init, mp3d_find_frame, FrameInfo, Mp3Dec,
    MAX_SAMPLES_PER_FRAME,
};
use crate::minimp3::ex::{
    check_vbrtag, mp3dec_load_buf, skip_id3v1, skip_id3v2,
};

/// Name of this decoder for cache keys (bumped when the decoded samples of a
/// file can change).
pub const DECODER_ID: &str = "minimp3-fl-1";

#[derive(Default, Clone, Debug)]
pub struct Info {
    pub sample_rate: i32,
    pub channels: i32,
    pub layer: i32,
    pub first_bitrate_kbps: i32,
    pub xing_header: bool,
    pub lame_header: bool,
    pub header_frame_samples: i32,
    pub encoder_delay: i32,
    pub encoder_padding: i32,
    pub leading_silence: i32,
    pub trimmed_start: i32,
    pub trimmed_end: i32,
    pub frames: i64,
}

#[derive(Default, Clone, Debug)]
pub struct Decoded {
    pub info: Info,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    /// FL's: raw stream, the Xing/Info frame as silence (what LYNX loads).
    FlStudio,
    /// The original's length and start (LAME/Lavc header).
    Gapless,
}

fn starts_with(p: &[u8], magic: &[u8]) -> bool {
    p.len() >= magic.len() && &p[..magic.len()] == magic
}

/// Every ID3v2 tag at the start (some taggers write two in a row); returns the
/// offset of what follows.
fn skip_id3v2_tags(data: &[u8]) -> usize {
    let mut pos = 0usize;
    while pos < data.len() {
        let tag = skip_id3v2(&data[pos..], data.len() - pos);
        if tag == 0 {
            break;
        }
        pos += tag.min(data.len() - pos);
    }
    pos
}

/// The end of the audio: ID3v1 (and its "TAG+" extension), APEv2 and Lyrics3 v2
/// tags removed, in any order.
fn audio_end(data: &[u8], begin: usize, size: usize) -> usize {
    let mut end = size;
    for _ in 0..3 {
        if end <= begin {
            break;
        }
        let before = end;
        let mut rest = end - begin;
        skip_id3v1(&data[begin..], &mut rest);
        end = begin + rest;
        // APEv2 footer: its size counts the items and the footer, plus a
        // 32-byte header when flag bit 31 says there is one
        if end - begin > 32 && &data[end - 32..end - 24] == b"APETAGEX" {
            let f = &data[end - 32..end];
            let le32 = |at: usize| -> usize {
                f[at] as usize
                    | ((f[at + 1] as usize) << 8)
                    | ((f[at + 2] as usize) << 16)
                    | ((f[at + 3] as usize) << 24)
            };
            let tag_bytes = le32(12) + if le32(20) & (1usize << 31) != 0 { 32 } else { 0 };
            if tag_bytes >= 32 && tag_bytes <= end - begin {
                end -= tag_bytes;
            }
        }
        // Lyrics3 v2: "...LYRICS200" with a 6-digit size before it
        if end - begin > 15 && &data[end - 9..end] == b"LYRICS200" {
            let mut n = 0usize;
            let mut digits = true;
            for i in 0..6 {
                let c = data[end - 15 + i];
                digits = digits && c.is_ascii_digit();
                n = n * 10 + c.wrapping_sub(b'0') as usize;
            }
            if digits && n + 15 <= end - begin {
                end -= n + 15;
            }
        }
        if end == before {
            break;
        }
    }
    end
}

/// A plausible MPEG audio header (sync, layer, bitrate and rate fields not
/// reserved).
fn valid_header(h: &[u8]) -> bool {
    h.len() >= 3
        && h[0] == 0xFF
        && (h[1] & 0xE0) == 0xE0
        && (h[1] & 0x18) != 0x08
        && (h[1] & 0x06) != 0
        && (h[2] & 0xF0) != 0xF0
        && (h[2] & 0x0C) != 0x0C
}

/// Whether the bytes look like an MPEG audio stream: an ID3v2 tag, or (in the
/// first `size` bytes) a frame header followed by another one where the first
/// frame ends. WAV/AIFF/FLAC/Ogg/WavPack signatures are never taken for MP3.
pub fn looks_like_mp3(head: &[u8]) -> bool {
    if head.len() < 4 {
        return false;
    }
    for magic in [
        &b"RIFF"[..],
        b"RIFX",
        b"RF64",
        b"FORM",
        b"fLaC",
        b"OggS",
        b"wvpk",
        b"caff",
        b"MThd",
    ] {
        if starts_with(head, magic) {
            return false;
        }
    }
    if skip_id3v2(head, head.len()) != 0 {
        return true;
    }

    // two headers in a row within the first bytes (free-format frames:
    // minimp3's own frame search)
    let mut free_format = 0;
    let mut frame_bytes = 0;
    let window = &head[..head.len().min(1 << 20)];
    let at = mp3d_find_frame(window, &mut free_format, &mut frame_bytes);
    frame_bytes > 0 && at + 4 <= head.len() && valid_header(&head[at..])
}

/// Decodes a whole file held in memory. `None` when no audio frame was found.
pub fn decode(data: &[u8], timing: Timing) -> Option<Decoded> {
    let mut out = Decoded::default();
    if data.len() < 4 {
        return None;
    }

    let begin = skip_id3v2_tags(data);
    let end = audio_end(data, begin, data.len());
    if end <= begin {
        return None;
    }

    let buf = &data[begin..end];
    let total = buf.len();
    let mut pos = 0usize;

    // the first frame: a Xing/Info header is a silent frame that only describes
    // the stream
    let mut tagged_frames = 0u32;
    let mut delay = 0i32;
    let mut padding = 0i32;
    {
        let mut free_format = 0;
        let mut frame_bytes = 0;
        let window = total.min(1 << 24);
        let at = mp3d_find_frame(&buf[..window], &mut free_format, &mut frame_bytes);
        if frame_bytes <= 0 {
            return None;
        }
        let first = &buf[at..];
        if ((first[1] >> 1) & 3) == 1 {
            // layer III
            let tag = check_vbrtag(first, frame_bytes, &mut tagged_frames, &mut delay, &mut padding);
            if tag != 0 {
                out.info.xing_header = true;
                out.info.header_frame_samples = hdr_frame_samples(first) as i32;
                pos = at + frame_bytes as usize;
            }
            if tag > 0 && (delay > 0 || padding != 0) {
                out.info.lame_header = true;
            }
            if tag <= 0 {
                tagged_frames = 0;
                delay = 0;
                padding = 0;
            }
            if out.info.lame_header {
                out.info.encoder_delay = delay;
                out.info.encoder_padding = padding;
            }
        }
    }

    let mut dec = Mp3Dec::default();
    mp3dec_init(&mut dec);
    let mut pcm = vec![0.0f32; MAX_SAMPLES_PER_FRAME];
    let mut audio_frames = 0u32;
    let mut decoded = 0i64;

    // reserve from the stream's size and the first frame's bitrate
    let mut reserved = false;

    while pos < total {
        let mut info = FrameInfo::default();
        let chunk = (total - pos).min(1 << 24);
        let samples = mp3dec_decode_frame(&mut dec, &buf[pos..pos + chunk], Some(&mut pcm), &mut info);
        if info.frame_bytes <= 0 {
            break;
        }
        pos += info.frame_bytes as usize;
        if samples <= 0 {
            // junk skipped (no header: hz 0), or a frame that could not be
            // decoded. Before the first audio this is the bit reservoir filling
            // up; later a damaged frame keeps its place as silence (the rest
            // stays in time)
            if info.hz <= 0 || decoded == 0 || info.hz != out.info.sample_rate {
                continue;
            }
            let silent = if info.layer == 1 {
                384
            } else if info.layer == 3 && info.hz < 32000 {
                576
            } else {
                1152
            };
            out.left.extend(std::iter::repeat_n(0.0f32, silent));
            if out.info.channels > 1 {
                out.right.extend(std::iter::repeat_n(0.0f32, silent));
            }
            decoded += silent as i64;
            audio_frames += 1;
            continue;
        }

        if out.info.sample_rate == 0 {
            out.info.sample_rate = info.hz;
            out.info.channels = info.channels.clamp(1, 2);
            out.info.layer = info.layer;
            out.info.first_bitrate_kbps = info.bitrate_kbps;
        }
        // a frame at another sample rate (a stream glued to another one) is
        // left out
        if info.hz != out.info.sample_rate {
            continue;
        }
        audio_frames += 1;

        if !reserved && info.bitrate_kbps > 0 {
            let seconds = total as f64 * 8.0 / (1000.0 * info.bitrate_kbps as f64);
            let estimate =
                (seconds * info.hz as f64 * 1.05 + 4096.0).min(2.0e9) as usize;
            out.left.reserve(estimate);
            if out.info.channels > 1 {
                out.right.reserve(estimate);
            }
            reserved = true;
        }

        let stereo_frame = info.channels > 1;
        for i in 0..samples as usize {
            let l = pcm[if stereo_frame { 2 * i } else { i }];
            let r = if stereo_frame { pcm[2 * i + 1] } else { l };
            if out.info.channels > 1 {
                out.left.push(l);
                out.right.push(r);
            } else {
                out.left.push(if stereo_frame { 0.5 * (l + r) } else { l });
            }
        }
        decoded += samples as i64;
    }

    if decoded <= 0 || out.info.sample_rate <= 0 {
        return None;
    }

    match timing {
        Timing::FlStudio => {
            // FL: the header frame plays as a frame of silence, nothing trimmed
            let lead = out.info.header_frame_samples.max(0) as usize;
            if lead > 0 {
                out.left.splice(0..0, std::iter::repeat_n(0.0f32, lead));
                if !out.right.is_empty() {
                    out.right.splice(0..0, std::iter::repeat_n(0.0f32, lead));
                }
                out.info.leading_silence = lead as i32;
            }
        }
        Timing::Gapless => {
            // the encoder's delay (with the decoder's 529) at the start; its
            // padding at the end only when the stream has the frames the header
            // announced (a cut file keeps everything it has)
            let mut first = delay.max(0) as i64;
            let mut last = decoded;
            if out.info.lame_header && padding > 0 && audio_frames == tagged_frames {
                last = first.max(decoded - padding as i64);
            }
            first = first.min(last);
            out.info.trimmed_start = first as i32;
            out.info.trimmed_end = (decoded - last) as i32;

            let trim = |v: &mut Vec<f32>| {
                if v.is_empty() {
                    return;
                }
                v.truncate(last as usize);
                v.drain(0..first as usize);
                v.shrink_to_fit();
            };
            trim(&mut out.left);
            trim(&mut out.right);
        }
    }
    out.info.frames = out.left.len() as i64;
    if out.info.frames > 0 { Some(out) } else { None }
}

/// minimp3's own whole-file decoder (mp3dec_load_buf: gapless, one ID3v2 tag)
/// into the same layout, for the tests (Timing::Gapless must give its samples
/// bit for bit).
pub fn decode_reference(data: &[u8]) -> Option<Decoded> {
    let mut dec = Mp3Dec::default();
    let info = mp3dec_load_buf(&mut dec, data)?;
    if info.samples == 0 || info.channels < 1 {
        return None;
    }
    let channels = info.channels as usize;
    let frames = info.samples / channels;
    if frames == 0 {
        return None;
    }
    let mut out = Decoded::default();
    out.info.sample_rate = info.hz;
    out.info.channels = channels.min(2) as i32;
    out.info.layer = info.layer;
    out.left.resize(frames, 0.0);
    if channels > 1 {
        out.right.resize(frames, 0.0);
    }
    for i in 0..frames {
        out.left[i] = info.buffer[i * channels];
        if channels > 1 {
            out.right[i] = info.buffer[i * channels + 1];
        }
    }
    out.info.frames = frames as i64;
    Some(out)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(v: &[f32]) -> u64 {
        let mut h: u64 = 1469598103934665603;
        for f in v {
            for b in f.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(1099511628211);
            }
        }
        h
    }

    struct Case {
        name: &'static str,
        data: &'static [u8],
        rate: i32,
        channels: i32,
        header_samples: i32,
        // (fl left, fl right, gapless left, gapless right)
        fl: (u64, u64),
        gapless: (u64, u64),
        fl_frames: i64,
        gapless_frames: i64,
    }

    // Expected hashes come from the C++ Mp3Decoder (minimp3, x86-64) on the
    // same fixtures; gapless must also equal minimp3's own whole-file decoder.
    const CASES: &[Case] = &[
        Case {
            name: "cbr128_header",
            data: include_bytes!("../tests/fixtures/cbr128_header.mp3"),
            rate: 44100, channels: 2, header_samples: 1152,
            fl: (0x5da5ce577b1327df, 0x96414b355157d5f1),
            gapless: (0x934dec4de830cc3b, 0x4ca25b4e68536b51),
            fl_frames: 13824, gapless_frames: 11025,
        },
        Case {
            name: "cbr128_noheader",
            data: include_bytes!("../tests/fixtures/cbr128_noheader.mp3"),
            rate: 44100, channels: 2, header_samples: 0,
            fl: (0x77f8928f9d204fdf, 0xb0940f6d7364fdf1),
            gapless: (0x77f8928f9d204fdf, 0xb0940f6d7364fdf1),
            fl_frames: 12672, gapless_frames: 12672,
        },
        Case {
            name: "mono96_header",
            data: include_bytes!("../tests/fixtures/mono96_header.mp3"),
            rate: 44100, channels: 1, header_samples: 1152,
            fl: (0xe20372f107af9b79, 0x14650fb0739d0383),
            gapless: (0xa39aeafb4fcd11f8, 0x14650fb0739d0383),
            fl_frames: 13824, gapless_frames: 11025,
        },
        Case {
            name: "mpeg2_22k",
            data: include_bytes!("../tests/fixtures/mpeg2_22k.mp3"),
            rate: 22050, channels: 2, header_samples: 576,
            fl: (0xc3a82635b8907343, 0x2850d830d82a94d3),
            gapless: (0x6e9868948e3d0ad2, 0xd387a2b342a184fd),
            fl_frames: 7488, gapless_frames: 5513,
        },
        Case {
            name: "layer2_192",
            data: include_bytes!("../tests/fixtures/layer2_192.mp2"),
            rate: 44100, channels: 2, header_samples: 0,
            fl: (0x5c2daec8327b533e, 0x9f428b52a289edb4),
            gapless: (0x5c2daec8327b533e, 0x9f428b52a289edb4),
            fl_frames: 11520, gapless_frames: 11520,
        },
        Case {
            name: "layer2_mono_22k",
            data: include_bytes!("../tests/fixtures/layer2_mono_22k.mp2"),
            rate: 22050, channels: 1, header_samples: 0,
            fl: (0x0e3129229a34e0d8, 0x14650fb0739d0383),
            gapless: (0x0e3129229a34e0d8, 0x14650fb0739d0383),
            fl_frames: 5760, gapless_frames: 5760,
        },
        Case {
            name: "layer1_tones",
            data: include_bytes!("../tests/fixtures/layer1_tones.mp1"),
            rate: 44100, channels: 2, header_samples: 0,
            fl: (0xa86420352a4739d1, 0x3b6f2bb102c34b83),
            gapless: (0xa86420352a4739d1, 0x3b6f2bb102c34b83),
            fl_frames: 384, gapless_frames: 384,
        },
        Case {
            name: "free400",
            data: include_bytes!("../tests/fixtures/free400.mp3"),
            rate: 44100, channels: 2, header_samples: 0,
            fl: (0x77cbd1a58a23c8e9, 0x94557d8d44b5fefd),
            gapless: (0x77cbd1a58a23c8e9, 0x94557d8d44b5fefd),
            fl_frames: 12672, gapless_frames: 12672,
        },
        Case {
            name: "mpeg25_11k",
            data: include_bytes!("../tests/fixtures/mpeg25_11k_ff.mp3"),
            rate: 11025, channels: 2, header_samples: 576,
            fl: (0x3472ac354be22a82, 0x746867c900ea4376),
            gapless: (0x938bd288098a2143, 0x181cb903768b192c),
            fl_frames: 4608, gapless_frames: 2756,
        },
        Case {
            name: "vbr_header",
            data: include_bytes!("../tests/fixtures/vbr_header.mp3"),
            rate: 44100, channels: 2, header_samples: 1152,
            fl: (0x706725a8992be5f5, 0xfc0792b21562de03),
            gapless: (0xfa37139e48b72255, 0x330ed10ef9da80b0),
            fl_frames: 13824, gapless_frames: 11025,
        },
    ];

    #[test]
    fn decodes_like_the_c_decoder_with_fl_timing_and_gapless() {
        for c in CASES {
            assert!(looks_like_mp3(c.data), "{}: not detected", c.name);
            let fl = decode(c.data, Timing::FlStudio).unwrap_or_else(|| panic!("{}: fl", c.name));
            let g = decode(c.data, Timing::Gapless).unwrap_or_else(|| panic!("{}: gapless", c.name));
            let r = decode_reference(c.data).unwrap_or_else(|| panic!("{}: reference", c.name));

            assert_eq!((fl.info.sample_rate, fl.info.channels), (c.rate, c.channels), "{}", c.name);
            assert_eq!((g.info.sample_rate, g.info.channels), (c.rate, c.channels), "{}", c.name);
            assert_eq!(fl.right.is_empty(), c.channels == 1, "{}", c.name);
            assert_eq!(fl.info.header_frame_samples, c.header_samples, "{}", c.name);
            assert_eq!(fl.info.leading_silence, c.header_samples, "{}", c.name);
            assert_eq!(fl.info.frames, c.fl_frames, "{}", c.name);
            assert_eq!((fnv(&fl.left), fnv(&fl.right)), c.fl, "{}: fl samples", c.name);

            // gapless: minimp3's own decoder, bit for bit
            assert_eq!((fnv(&g.left), fnv(&g.right)), c.gapless, "{}: gapless samples", c.name);
            assert_eq!(g.left.len(), r.left.len(), "{}", c.name);
            assert_eq!(fnv(&g.left), fnv(&r.left), "{}: gapless vs reference", c.name);
            assert_eq!(fnv(&g.right), fnv(&r.right), "{}: gapless vs reference R", c.name);
            assert_eq!(g.info.frames, c.gapless_frames, "{}", c.name);
        }
    }

    #[test]
    fn lame_header_trimming_is_consistent_with_fl_timing() {
        // header cases: FL = header silence + the raw stream; gapless = the
        // raw stream without the encoder delay/padding.
        for c in CASES.iter().filter(|c| c.header_samples != 0) {
            let fl = decode(c.data, Timing::FlStudio).unwrap();
            let g = decode(c.data, Timing::Gapless).unwrap();
            assert!(fl.info.xing_header && fl.info.lame_header, "{}", c.name);
            assert_eq!(fl.info.encoder_delay, 576 + 529, "{}", c.name);
            assert_eq!(g.info.trimmed_start, fl.info.encoder_delay, "{}", c.name);
            assert_eq!(g.info.trimmed_end, fl.info.encoder_padding, "{}", c.name);
            assert_eq!(
                fl.info.frames,
                g.info.frames + fl.info.header_frame_samples as i64
                    + fl.info.encoder_delay as i64
                    + fl.info.encoder_padding as i64,
                "{}",
                c.name
            );
            // the first header frame is silence
            let lead = fl.info.header_frame_samples as usize;
            assert!(fl.left[..lead].iter().all(|&v| v == 0.0), "{}", c.name);
        }
    }

    fn syncsafe(n: usize) -> [u8; 4] {
        [
            ((n >> 21) & 127) as u8,
            ((n >> 14) & 127) as u8,
            ((n >> 7) & 127) as u8,
            (n & 127) as u8,
        ]
    }

    // an ID3v2.4 tag with an APIC frame of `picture_bytes` full of fake frame syncs
    fn id3v2(picture_bytes: usize, footer: bool) -> Vec<u8> {
        let mut pic = vec![0u8, b'i', b'm', b'a', b'g', b'e', b'/', b'j', b'p', b'e', b'g', 0, 3, 0, 0xFF, 0xD8];
        for i in 0..picture_bytes {
            pic.push(if i % 4 == 0 {
                0xFF
            } else if i % 4 == 1 {
                match i % 3 {
                    0 => 0xFB,
                    1 => 0xF3,
                    _ => 0xE2,
                }
            } else {
                ((i * 37) & 0xFF) as u8
            });
        }
        let mut body = b"APIC".to_vec();
        body.extend_from_slice(&syncsafe(pic.len()));
        body.extend_from_slice(&[0, 0]);
        body.extend_from_slice(&pic);
        let mut tag = vec![b'I', b'D', b'3', 4, 0, if footer { 0x10 } else { 0 }];
        let total = syncsafe(body.len());
        tag.extend_from_slice(&total);
        tag.extend_from_slice(&body);
        if footer {
            tag.extend_from_slice(&[b'3', b'D', b'I', 4, 0, 0x10]);
            tag.extend_from_slice(&total);
        }
        tag
    }

    #[test]
    fn tags_and_junk_around_the_stream_decode_to_the_same_samples() {
        let plain = decode(CASES[0].data, Timing::FlStudio).unwrap();
        let mut wrapped = id3v2(300000, false);
        wrapped.extend_from_slice(&id3v2(2000, true)); // two tags in a row
        for i in 0..700 {
            wrapped.push(if i % 2 != 0 { 0x00 } else { 0xFF }); // padding/junk
        }
        wrapped.extend_from_slice(CASES[0].data);
        // APEv2 footer (its size counts items + footer)
        let ape = [
            b'A', b'P', b'E', b'T', b'A', b'G', b'E', b'X', 0xD0, 0x07, 0, 0, 32, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        wrapped.extend_from_slice(&ape);
        let mut v1 = [0u8; 128];
        v1[0..3].copy_from_slice(b"TAG");
        wrapped.extend_from_slice(&v1);

        assert!(looks_like_mp3(&wrapped[..4096]));
        let tagged = decode(&wrapped, Timing::FlStudio).unwrap();
        assert_eq!(tagged.left.len(), plain.left.len());
        assert_eq!(fnv(&tagged.left), fnv(&plain.left));
        assert_eq!(fnv(&tagged.right), fnv(&plain.right));
    }

    #[test]
    fn cut_file_keeps_what_it_has() {
        let plain = decode(CASES[0].data, Timing::FlStudio).unwrap();
        let cut = decode(&CASES[0].data[..CASES[0].data.len() - 300], Timing::FlStudio).unwrap();
        assert!(cut.left.len() < plain.left.len());
        assert!(cut.left.len() > plain.left.len() - 3000);
    }

    #[test]
    fn garbage_empty_and_other_formats_are_not_mp3() {
        let mut junk = vec![0u8; 50000];
        let mut seed: u32 = 7;
        for b in &mut junk {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            *b = (seed >> 24) as u8;
        }
        assert!(decode(&junk, Timing::FlStudio).is_none());
        assert!(decode(&[], Timing::FlStudio).is_none());
        assert!(decode_reference(&junk).is_none());
        let wav = [b'R', b'I', b'F', b'F', 0, 0, 0, 0, b'W', b'A', b'V', b'E', 0xFF, 0xFB, 0x90, 0x44];
        assert!(!looks_like_mp3(&wav));
        assert!(!looks_like_mp3(b"OggS...."));
        assert!(!looks_like_mp3(b"fLaC...."));
        assert!(!looks_like_mp3(b"wvpk...."));
        assert!(!looks_like_mp3(b"RIFF"));
    }

    #[test]
    fn malformed_streams_do_not_panic() {
        for c in CASES.iter().take(3) {
            let data = c.data;
            for cut in [0, 4, 10, 100, 200, 500, data.len() / 2, data.len() - 1] {
                let d = &data[..cut.min(data.len())];
                let _ = decode(d, Timing::FlStudio);
                let _ = decode(d, Timing::Gapless);
                let _ = decode_reference(d);
            }
            let mut x = data.to_vec();
            let mut seed = 1u32;
            for _ in 0..64 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = (seed as usize) % x.len();
                x[at] ^= 1 << ((seed >> 16) & 7);
                let _ = decode(&x, Timing::FlStudio);
                let _ = decode(&x, Timing::Gapless);
                let _ = decode_reference(&x);
            }
        }
    }
}
