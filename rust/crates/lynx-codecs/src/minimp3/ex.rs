//! Safe Rust port of minimp3_ex's in-memory helpers
//! (`third_party/minimp3/minimp3_ex.h`): ID3 skipping, the Xing/Info + LAME
//! header check, and `mp3dec_load_buf` (minimp3's own whole-file decoder).

use super::core::{
    get_bits, hdr_bitrate_kbps, hdr_frame_samples, hdr_is_crc, hdr_is_mono,
    hdr_sample_rate_hz, l3_read_side_info, mp3dec_decode_frame, mp3dec_init, mp3d_find_frame, Bs,
    FrameInfo, GrInfo, Mp3Dec, MAX_SAMPLES_PER_FRAME,
};

const HDR_SIZE: usize = 4;

/// Removes a trailing ID3v1 tag and its "TAG+" extension. APEv2 is left alone,
/// as in the C build (MINIMP3_NOSKIP_APEV2).
pub fn skip_id3v1(buf: &[u8], len: &mut usize) {
    let mut n = *len;
    if n >= 128 && &buf[n - 128..n - 125] == b"TAG" {
        n -= 128;
        if n >= 227 && &buf[n - 227..n - 223] == b"TAG+" {
            n -= 227;
        }
    }
    *len = n;
}

/// Size of the ID3v2 tag at `buf`, if any (0 otherwise).
pub fn skip_id3v2(buf: &[u8], buf_size: usize) -> usize {
    if buf_size >= 10
        && buf.len() >= 10
        && &buf[..3] == b"ID3"
        && !((buf[5] & 15) != 0
            || (buf[6] & 0x80) != 0
            || (buf[7] & 0x80) != 0
            || (buf[8] & 0x80) != 0
            || (buf[9] & 0x80) != 0)
    {
        let mut size = (((buf[6] & 0x7f) as usize) << 21)
            | (((buf[7] & 0x7f) as usize) << 14)
            | (((buf[8] & 0x7f) as usize) << 7)
            | (buf[9] & 0x7f) as usize;
        size += 10;
        if buf[5] & 16 != 0 {
            size += 10; // footer
        }
        return size;
    }
    0
}

/// Skip one ID3v2 tag at the start and a trailing ID3v1 tag.
pub fn skip_id3(buf: &[u8]) -> (&[u8], usize) {
    let mut size = buf.len();
    let id3 = skip_id3v2(buf, size);
    let mut off = 0;
    if id3 != 0 {
        off = id3.min(size);
        size -= off;
    }
    let mut s = size;
    skip_id3v1(&buf[off..], &mut s);
    (&buf[off..], s)
}

/// `1` when the frame starts with a Xing/Info tag (frames/delay/padding filled),
/// `-1` for a Xing/Info tag without a frame count, `0` when there is no tag.
pub fn check_vbrtag(
    frame: &[u8],
    frame_size: i32,
    frames: &mut u32,
    delay: &mut i32,
    padding: &mut i32,
) -> i32 {
    const FRAMES_FLAG: i32 = 1;
    const BYTES_FLAG: i32 = 2;
    const TOC_FLAG: i32 = 4;
    const VBR_SCALE_FLAG: i32 = 8;
    let mut gr_info = [GrInfo::default(); 4];
    if frame_size < (HDR_SIZE + 8) as i32 {
        return 0;
    }
    let frame_size = frame_size as usize;
    let mut bs = Bs::new(&frame[HDR_SIZE..frame_size]);
    if hdr_is_crc(frame) {
        get_bits(&mut bs, 16);
    }
    if l3_read_side_info(&mut bs, &mut gr_info, frame) < 0 {
        return 0; // side info corrupted
    }

    let mut tag_off = HDR_SIZE + bs.pos / 8;
    if tag_off > frame_size || frame_size - tag_off < 8 {
        return 0;
    }
    let tag = &frame[tag_off..];
    if &tag[..4] != b"Xing" && &tag[..4] != b"Info" {
        return 0;
    }
    let flags = tag[7] as i32;
    if flags & FRAMES_FLAG == 0 {
        return -1;
    }
    tag_off += 8;
    if frame_size - tag_off < 4 {
        return 0;
    }
    let tag = &frame[tag_off..];
    *frames = ((tag[0] as u32) << 24)
        | ((tag[1] as u32) << 16)
        | ((tag[2] as u32) << 8)
        | tag[3] as u32;
    tag_off += 4;
    if flags & BYTES_FLAG != 0 {
        if frame_size - tag_off < 4 {
            return 0;
        }
        tag_off += 4;
    }
    if flags & TOC_FLAG != 0 {
        if frame_size - tag_off < 100 {
            return 0;
        }
        tag_off += 100;
    }
    if flags & VBR_SCALE_FLAG != 0 {
        if frame_size - tag_off < 4 {
            return 0;
        }
        tag_off += 4;
    }
    *delay = 0;
    *padding = 0;
    if frame_size - tag_off < 1 {
        return 0;
    }
    let tag = &frame[tag_off..];
    if tag[0] != 0 {
        // extension, LAME, Lavc, etc. Should be the same structure.
        if frame_size - tag_off <= 35 {
            return 0;
        }
        tag_off += 21;
        let tag = &frame[tag_off..];
        *delay = (((tag[0] as i32) << 4) | (tag[1] >> 4) as i32) + (528 + 1);
        *padding = ((((tag[1] & 0xF) as i32) << 8) | tag[2] as i32) - (528 + 1);
    }
    1
}

/// Result of `mp3dec_load_buf`, mirroring `mp3dec_file_info_t`.
#[derive(Default, Clone)]
pub struct FileInfo {
    pub buffer: Vec<f32>,
    pub samples: usize,
    pub channels: i32,
    pub hz: i32,
    pub layer: i32,
    pub avg_bitrate_kbps: u32,
}

/// Decodes a whole file held in memory (gapless, one ID3v2 tag), like
/// `mp3dec_load_buf`. `None` mirrors a non-zero return code.
pub fn mp3dec_load_buf(dec: &mut Mp3Dec, input: &[u8]) -> Option<FileInfo> {
    let mut to_skip: usize = 0;
    let mut detected_samples: u64 = 0;
    let (mut buf, mut buf_size) = skip_id3(input);
    if buf_size == 0 {
        return None;
    }
    mp3dec_init(dec);
    let mut frame_info = FrameInfo::default();
    let samples: i32;
    loop {
        let mut free_format_bytes = 0;
        let mut frame_size = 0;
        let i = mp3d_find_frame(&buf[..buf_size], &mut free_format_bytes, &mut frame_size);
        buf = &buf[i..];
        buf_size -= i;
        if i != 0 && frame_size == 0 {
            continue;
        }
        if frame_size == 0 {
            return None;
        }
        let hdr = buf;
        frame_info.channels = if hdr_is_mono(hdr) { 1 } else { 2 };
        frame_info.hz = hdr_sample_rate_hz(hdr) as i32;
        frame_info.layer = 4 - ((hdr[1] >> 1) & 3) as i32;
        frame_info.bitrate_kbps = hdr_bitrate_kbps(hdr) as i32;
        frame_info.frame_bytes = frame_size;
        samples = hdr_frame_samples(hdr) as i32 * frame_info.channels;
        if frame_info.layer != 3 {
            break;
        }
        let mut frames = 0u32;
        let mut delay = 0i32;
        let mut padding = 0i32;
        let ret = check_vbrtag(hdr, frame_size, &mut frames, &mut delay, &mut padding);
        if ret > 0 {
            padding *= frame_info.channels;
            to_skip = (delay * frame_info.channels) as usize;
            detected_samples = samples as u64 * frames as u64;
            if detected_samples >= to_skip as u64 {
                detected_samples -= to_skip as u64;
            }
            if padding > 0 && detected_samples >= padding as u64 {
                detected_samples -= padding as u64;
            }
            if detected_samples == 0 {
                return None;
            }
        }
        if ret != 0 {
            buf = &buf[frame_size as usize..];
            buf_size -= frame_size as usize;
        }
        break;
    }

    let initial = if detected_samples != 0 {
        detected_samples as usize
    } else {
        (buf_size / frame_info.frame_bytes.max(1) as usize) * samples as usize
    } + MAX_SAMPLES_PER_FRAME;
    let mut info = FileInfo {
        buffer: vec![0.0; initial],
        samples: 0,
        channels: frame_info.channels,
        hz: frame_info.hz,
        layer: frame_info.layer,
        avg_bitrate_kbps: 0,
    };
    let mut frames_count = 0u64;
    let mut avg_bitrate = 0u64;

    loop {
        if info.buffer.len() - info.samples < MAX_SAMPLES_PER_FRAME {
            let n = info.buffer.len() * 2;
            info.buffer.resize(n, 0.0);
        }
        let mut s = {
            let pcm = &mut info.buffer[info.samples..info.samples + MAX_SAMPLES_PER_FRAME];
            mp3dec_decode_frame(
                dec,
                &buf[..buf_size.min(i32::MAX as usize)],
                Some(pcm),
                &mut frame_info,
            )
        };
        buf = &buf[frame_info.frame_bytes as usize..];
        buf_size = buf_size.saturating_sub(frame_info.frame_bytes as usize);
        if s > 0 {
            if info.hz != frame_info.hz || info.layer != frame_info.layer {
                return None;
            }
            if info.channels != 0 && info.channels != frame_info.channels {
                return None;
            }
            s *= frame_info.channels;
            if to_skip != 0 {
                let skip = (s as usize).min(to_skip);
                to_skip -= skip;
                s -= skip as i32;
                info.buffer.copy_within(skip..skip + s as usize, 0);
            }
            info.samples += s as usize;
            avg_bitrate += frame_info.bitrate_kbps as u64;
            frames_count += 1;
        }
        if frame_info.frame_bytes == 0 {
            break;
        }
    }
    if detected_samples != 0 && info.samples as u64 > detected_samples {
        info.samples = detected_samples as usize; // cut padding
    }
    info.buffer.truncate(info.samples);
    if frames_count != 0 {
        info.avg_bitrate_kbps = (avg_bitrate / frames_count) as u32;
    }
    Some(info)
}
