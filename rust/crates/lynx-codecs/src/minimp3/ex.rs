//! Safe Rust port of minimp3_ex's in-memory helpers
//! (`third_party/minimp3/minimp3_ex.h`): ID3 skipping, the Xing/Info + LAME
//! header check, `mp3dec_detect_buf`, `mp3dec_iterate_buf`, and
//! `mp3dec_load_buf` (minimp3's own whole-file decoder).

use super::core::{
    get_bits, hdr_bitrate_kbps, hdr_frame_bytes, hdr_frame_samples, hdr_is_crc, hdr_is_mono,
    hdr_padding, hdr_sample_rate_hz, l3_read_side_info, mp3dec_decode_frame, mp3dec_init,
    mp3d_find_frame, Bs, FrameInfo, GrInfo, Mp3Dec, MAX_SAMPLES_PER_FRAME,
};

const HDR_SIZE: usize = 4;

/// Buffer holding at least 10 consecutive MP3 frames (`MINIMP3_BUF_SIZE`).
pub const MINIMP3_BUF_SIZE: usize = 16 * 1024;
/// Bytes needed to judge an ID3v2 header (`MINIMP3_ID3_DETECT_SIZE`).
pub const MINIMP3_ID3_DETECT_SIZE: usize = 10;

pub const MP3D_E_PARAM: i32 = -1;
pub const MP3D_E_MEMORY: i32 = -2;
pub const MP3D_E_IOERROR: i32 = -3;
/// Not MP3 (or too small to tell); also used by callbacks to stop processing.
pub const MP3D_E_USER: i32 = -4;
pub const MP3D_E_DECODE: i32 = -5;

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

/// `mp3dec_detect_buf`: 0 when `buf` looks like MP3 (a valid ID3v2 header is
/// enough evidence, else `mp3d_find_frame` must find a frame in the first
/// `MINIMP3_BUF_SIZE` bytes), `MP3D_E_USER` otherwise.
pub fn mp3dec_detect_buf(buf: &[u8]) -> i32 {
    let mut filled = buf.len();
    if filled < MINIMP3_ID3_DETECT_SIZE {
        return MP3D_E_USER; // too small, can't be mp3/mpa
    }
    if skip_id3v2(buf, filled) != 0 {
        return 0;
    }
    skip_id3v1(buf, &mut filled);
    if filled > MINIMP3_BUF_SIZE {
        filled = MINIMP3_BUF_SIZE;
    }
    let mut free_format_bytes = 0;
    let mut frame_size = 0;
    mp3d_find_frame(&buf[..filled], &mut free_format_bytes, &mut frame_size);
    if frame_size != 0 {
        0 // consecutive frames found
    } else {
        MP3D_E_USER
    }
}

/// `mp3dec_iterate_buf`: calls `callback(frame, frame_size, free_format_bytes,
/// remaining_bytes, offset, &frame_info)` for each frame after one ID3 skip;
/// `offset` is from the start of the original `buf` (ID3 and skipped junk
/// included) and `remaining_bytes` includes the frame passed. A non-zero
/// callback return stops iteration and is returned, else 0.
pub fn mp3dec_iterate_buf<F>(buf: &[u8], callback: &mut F) -> i32
where
    F: FnMut(&[u8], i32, i32, i32, usize, &FrameInfo) -> i32,
{
    iterate_buf_inner(buf, &mut |rest, frame_size, free, remaining, offset, info| {
        callback(&rest[..frame_size as usize], frame_size, free, remaining, offset, info)
    })
}

/// Like `mp3dec_iterate_buf`, but the callback gets the whole remaining
/// slice from the frame header (`&rest[..remaining]`), as in C where the
/// frame pointer aliases the caller's buffer.
fn iterate_buf_inner<F>(buf: &[u8], callback: &mut F) -> i32
where
    F: FnMut(&[u8], i32, i32, i32, usize, &FrameInfo) -> i32,
{
    let orig_buf = buf;
    let (mut rest, mut buf_size) = skip_id3(buf);
    if buf_size == 0 {
        return 0;
    }
    let mut frame_info = FrameInfo::default();
    loop {
        let mut free_format_bytes = 0;
        let mut frame_size = 0;
        let i = mp3d_find_frame(&rest[..buf_size], &mut free_format_bytes, &mut frame_size);
        rest = &rest[i..];
        buf_size -= i;
        if i != 0 && frame_size == 0 {
            continue;
        }
        if frame_size == 0 {
            break;
        }
        let hdr = rest;
        frame_info.channels = if hdr_is_mono(hdr) { 1 } else { 2 };
        frame_info.hz = hdr_sample_rate_hz(hdr) as i32;
        frame_info.layer = 4 - ((hdr[1] >> 1) & 3) as i32;
        frame_info.bitrate_kbps = hdr_bitrate_kbps(hdr) as i32;
        frame_info.frame_bytes = frame_size;
        let ret = callback(
            &rest[..buf_size],
            frame_size,
            free_format_bytes,
            buf_size as i32,
            orig_buf.len() - rest.len(),
            &frame_info,
        );
        if ret != 0 {
            return ret;
        }
        rest = &rest[frame_size as usize..];
        buf_size -= frame_size as usize;
    }
    0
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
/// `mp3dec_load_buf` with no progress callback. `None` mirrors a non-zero
/// return code (see [`mp3dec_load_buf_with_progress`]).
pub fn mp3dec_load_buf(dec: &mut Mp3Dec, input: &[u8]) -> Option<FileInfo> {
    let (ret, info) = mp3dec_load_buf_with_progress(dec, input, None);
    if ret == 0 { Some(info) } else { None }
}

/// `mp3dec_load_buf` with its `MP3D_PROGRESS_CB`, returning the C status
/// code and the filled `FileInfo` (zeroed on the early exits, as in C).
/// In C this is `mp3dec_load_cb` with `io == NULL`: after each frame that
/// produced samples, `progress` gets `(orig_buf_size, orig_buf_size -
/// buf_size, &frame_info)` — the second argument is the byte offset
/// consumed so far in the original input — and its non-zero return stops
/// the decode with that code, keeping the samples decoded so far (after
/// the usual padding cut and average-bitrate bookkeeping). A frame whose
/// rate, layer or channel count disagrees with the first likewise stops
/// with `MP3D_E_DECODE`, keeping the samples before it.
pub fn mp3dec_load_buf_with_progress(
    dec: &mut Mp3Dec,
    input: &[u8],
    mut progress: Option<&mut dyn FnMut(usize, u64, &FrameInfo) -> i32>,
) -> (i32, FileInfo) {
    let orig_buf_size = input.len();
    let mut to_skip: usize = 0;
    let mut detected_samples: u64 = 0;
    let (mut buf, mut buf_size) = skip_id3(input);
    if buf_size == 0 {
        return (0, FileInfo::default());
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
            return (0, FileInfo::default());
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
                return (0, FileInfo::default());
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
    let mut ret = 0i32;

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
                ret = MP3D_E_DECODE;
                break;
            }
            if info.channels != 0 && info.channels != frame_info.channels {
                ret = MP3D_E_DECODE;
                break;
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
            if let Some(cb) = progress.as_deref_mut() {
                // C's non-io branch has already advanced `buf_size` past
                // this frame, so the offset is measured from the start of
                // the original buffer.
                ret = cb(orig_buf_size, (orig_buf_size - buf_size) as u64, &frame_info);
                if ret != 0 {
                    break;
                }
            }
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
    (ret, info)
}

/// Streaming IO for the `_cb` variants, mirroring `mp3dec_io_t`:
/// `read` fills as much of `buf` as available and returns the byte count,
/// `seek` returns 0 on success and non-zero on error (as in C).
pub trait DecIo {
    fn read(&mut self, buf: &mut [u8]) -> usize;
    fn seek(&mut self, position: u64) -> i32;
}

/// In-memory `DecIo` over a byte slice (the `_buf` source behind `_cb`).
pub struct SliceIo<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> SliceIo<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        SliceIo { data, pos: 0 }
    }
}

impl DecIo for SliceIo<'_> {
    fn read(&mut self, buf: &mut [u8]) -> usize {
        if self.pos >= self.data.len() {
            return 0;
        }
        let n = buf.len().min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        n
    }
    fn seek(&mut self, position: u64) -> i32 {
        self.pos = usize::try_from(position).unwrap_or(usize::MAX);
        0
    }
}

fn fill_frame_info(hdr: &[u8], frame_size: i32, info: &mut FrameInfo) {
    info.channels = if hdr_is_mono(hdr) { 1 } else { 2 };
    info.hz = hdr_sample_rate_hz(hdr) as i32;
    info.layer = 4 - ((hdr[1] >> 1) & 3) as i32;
    info.bitrate_kbps = hdr_bitrate_kbps(hdr) as i32;
    info.frame_bytes = frame_size;
}

/// Refill `buf[..filled]` after consuming, keeping >= `MINIMP3_BUF_SIZE`
/// bytes when more input exists. `check_over` mirrors the C sites that
/// validate `readed > requested` (impossible for a compliant `DecIo`).
fn cb_refill<I: DecIo + ?Sized>(
    io: &mut I,
    buf: &mut [u8],
    filled: &mut usize,
    consumed: &mut usize,
    eof: &mut bool,
    check_over: bool,
) -> Result<(), i32> {
    if *eof || *filled - *consumed >= MINIMP3_BUF_SIZE {
        return Ok(());
    }
    buf.copy_within(*consumed..*filled, 0);
    *filled -= *consumed;
    *consumed = 0;
    let avail = buf.len() - *filled;
    let readed = io.read(&mut buf[*filled..]);
    if check_over && readed > avail {
        return Err(MP3D_E_IOERROR);
    }
    if readed != avail {
        *eof = true;
    }
    *filled += readed;
    if *eof {
        skip_id3v1(buf, filled);
    }
    Ok(())
}

/// `mp3dec_detect_cb`: like `mp3dec_detect_buf` but reading through `io`
/// into the caller scratch `buf` (must hold at least `MINIMP3_BUF_SIZE`).
pub fn mp3dec_detect_cb<I: DecIo>(io: &mut I, buf: &mut [u8]) -> i32 {
    if buf.len() < MINIMP3_BUF_SIZE {
        return MP3D_E_PARAM;
    }
    if io.seek(0) != 0 {
        return MP3D_E_IOERROR;
    }
    let mut filled = io.read(&mut buf[..MINIMP3_ID3_DETECT_SIZE]);
    if filled > MINIMP3_ID3_DETECT_SIZE {
        return MP3D_E_IOERROR;
    }
    if filled < MINIMP3_ID3_DETECT_SIZE {
        return MP3D_E_USER;
    }
    if skip_id3v2(buf, filled) != 0 {
        return 0;
    }
    let readed = io.read(&mut buf[MINIMP3_ID3_DETECT_SIZE..]);
    if readed > buf.len() - MINIMP3_ID3_DETECT_SIZE {
        return MP3D_E_IOERROR;
    }
    filled += readed;
    if filled < MINIMP3_BUF_SIZE {
        skip_id3v1(buf, &mut filled);
    }
    let mut free_format_bytes = 0;
    let mut frame_size = 0;
    mp3d_find_frame(&buf[..filled], &mut free_format_bytes, &mut frame_size);
    if frame_size != 0 {
        0
    } else {
        MP3D_E_USER
    }
}

/// Inner form of `mp3dec_iterate_cb`: callback gets the remaining slice
/// from the frame header (as C's aliased buffer) for the index builder.
fn iterate_cb_inner<I, F>(io: &mut I, buf: &mut [u8], callback: &mut F) -> i32
where
    I: DecIo + ?Sized,
    F: FnMut(&[u8], i32, i32, i32, u64, &FrameInfo) -> i32,
{
    if buf.len() < MINIMP3_BUF_SIZE {
        return MP3D_E_PARAM;
    }
    let mut filled = io.read(&mut buf[..MINIMP3_ID3_DETECT_SIZE]);
    let mut consumed = 0usize;
    let mut readed: u64 = 0;
    let mut eof = false;
    if filled > MINIMP3_ID3_DETECT_SIZE {
        return MP3D_E_IOERROR;
    }
    if filled != MINIMP3_ID3_DETECT_SIZE {
        return 0;
    }
    let id3v2size = skip_id3v2(buf, filled);
    if id3v2size != 0 {
        if io.seek(id3v2size as u64) != 0 {
            return MP3D_E_IOERROR;
        }
        filled = io.read(buf);
        if filled > buf.len() {
            return MP3D_E_IOERROR;
        }
        readed += id3v2size as u64;
    } else {
        let n = io.read(&mut buf[MINIMP3_ID3_DETECT_SIZE..]);
        if n > buf.len() - MINIMP3_ID3_DETECT_SIZE {
            return MP3D_E_IOERROR;
        }
        filled += n;
    }
    if filled < MINIMP3_BUF_SIZE {
        skip_id3v1(buf, &mut filled);
    }
    let mut frame_info = FrameInfo::default();
    loop {
        let mut free_format_bytes = 0;
        let mut frame_size = 0;
        let i = mp3d_find_frame(
            &buf[consumed..filled],
            &mut free_format_bytes,
            &mut frame_size,
        );
        if i != 0 && frame_size == 0 {
            consumed += i;
            continue;
        }
        if frame_size == 0 {
            break;
        }
        let hdr_pos = consumed + i;
        fill_frame_info(&buf[hdr_pos..], frame_size, &mut frame_info);
        readed += i as u64;
        let ret = callback(
            &buf[hdr_pos..filled],
            frame_size,
            free_format_bytes,
            (filled - consumed) as i32,
            readed,
            &frame_info,
        );
        if ret != 0 {
            return ret;
        }
        readed += frame_size as u64;
        consumed = hdr_pos + frame_size as usize;
        if let Err(e) = cb_refill(io, buf, &mut filled, &mut consumed, &mut eof, true) {
            return e;
        }
    }
    0
}

/// `mp3dec_iterate_cb`: streaming twin of `mp3dec_iterate_buf`; `offset`
/// is the logical file offset and `remaining` is bytes buffered from the
/// pre-junk position (as in C). Callback needs no stop possible here beyond
/// returning non-zero, which is propagated.
pub fn mp3dec_iterate_cb<I, F>(io: &mut I, buf: &mut [u8], callback: &mut F) -> i32
where
    I: DecIo,
    F: FnMut(&[u8], i32, i32, i32, u64, &FrameInfo) -> i32,
{
    iterate_cb_inner(io, buf, &mut |rest, fs, free, rem, off, info| {
        callback(&rest[..fs as usize], fs, free, rem, off, info)
    })
}

/// `mp3dec_load_cb`: streaming twin of the `mp3dec_load_buf` logic over
/// `io` + scratch `buf` (>= `MINIMP3_BUF_SIZE`). Returns the C status code
/// (0 on success / empty-input early exits, `MP3D_E_*` on error) and the
/// filled `FileInfo` (zeroed on early exits). The progress callback gets
/// `(buf.len(), 0, &frame_info)` per frame: in C's io branch the local
/// `buf_size` never shrinks, so its reported offset stays 0.
pub fn mp3dec_load_cb<I: DecIo>(
    dec: &mut Mp3Dec,
    io: &mut I,
    buf: &mut [u8],
    progress: Option<&mut dyn FnMut(usize, u64, &FrameInfo) -> i32>,
) -> (i32, FileInfo) {
    let mut info = FileInfo::default();
    if buf.len() < MINIMP3_BUF_SIZE {
        return (MP3D_E_PARAM, info);
    }
    let mut progress = progress;
    let mut detected_samples: u64 = 0;
    let mut to_skip: i32 = 0;
    let mut filled;
    let mut consumed = 0usize;
    let mut eof = false;
    let mut ret = 0i32;
    if io.seek(0) != 0 {
        return (MP3D_E_IOERROR, info);
    }
    filled = io.read(&mut buf[..MINIMP3_ID3_DETECT_SIZE]);
    if filled > MINIMP3_ID3_DETECT_SIZE {
        return (MP3D_E_IOERROR, info);
    }
    if filled != MINIMP3_ID3_DETECT_SIZE {
        return (0, info);
    }
    let id3v2size = skip_id3v2(buf, filled);
    if id3v2size != 0 {
        if io.seek(id3v2size as u64) != 0 {
            return (MP3D_E_IOERROR, info);
        }
        filled = io.read(buf);
        if filled > buf.len() {
            return (MP3D_E_IOERROR, info);
        }
    } else {
        let readed = io.read(&mut buf[MINIMP3_ID3_DETECT_SIZE..]);
        if readed > buf.len() - MINIMP3_ID3_DETECT_SIZE {
            return (MP3D_E_IOERROR, info);
        }
        filled += readed;
    }
    if filled < MINIMP3_BUF_SIZE {
        skip_id3v1(buf, &mut filled);
    }

    mp3dec_init(dec);
    let mut frame_info = FrameInfo::default();
    let samples: i32;
    loop {
        if let Err(e) = cb_refill(io, buf, &mut filled, &mut consumed, &mut eof, true) {
            return (e, info);
        }
        let mut free_format_bytes = 0;
        let mut frame_size = 0;
        let i = mp3d_find_frame(&buf[consumed..filled], &mut free_format_bytes, &mut frame_size);
        consumed += i;
        if i != 0 && frame_size == 0 {
            continue;
        }
        if frame_size == 0 {
            return (0, info);
        }
        fill_frame_info(&buf[consumed..], frame_size, &mut frame_info);
        samples = hdr_frame_samples(&buf[consumed..]) as i32 * frame_info.channels;
        if frame_info.layer != 3 {
            break;
        }
        let mut frames = 0u32;
        let mut delay = 0i32;
        let mut padding = 0i32;
        let vret = check_vbrtag(&buf[consumed..], frame_size, &mut frames, &mut delay, &mut padding);
        if vret > 0 {
            padding *= frame_info.channels;
            to_skip = delay * frame_info.channels;
            detected_samples = samples as u64 * frames as u64;
            if detected_samples >= to_skip as u64 {
                detected_samples -= to_skip as u64;
            }
            if padding > 0 && detected_samples >= padding as u64 {
                detected_samples -= padding as u64;
            }
            if detected_samples == 0 {
                return (0, info);
            }
        }
        if vret != 0 {
            consumed += frame_size as usize;
        }
        break;
    }

    let initial = if detected_samples != 0 {
        detected_samples as usize
    } else {
        (buf.len() / frame_info.frame_bytes.max(1) as usize) * samples.max(0) as usize
    } + MAX_SAMPLES_PER_FRAME;
    info.buffer = vec![0.0; initial];
    info.channels = frame_info.channels;
    info.hz = frame_info.hz;
    info.layer = frame_info.layer;
    let mut frames_count = 0u64;
    let mut avg_bitrate = 0u64;

    loop {
        if info.buffer.len() - info.samples < MAX_SAMPLES_PER_FRAME {
            let n = info.buffer.len() * 2;
            info.buffer.resize(n, 0.0);
        }
        if let Err(e) = cb_refill(io, buf, &mut filled, &mut consumed, &mut eof, false) {
            return (e, info);
        }
        let end = info.samples + MAX_SAMPLES_PER_FRAME;
        let pcm = &mut info.buffer[info.samples..end];
        let mut s = mp3dec_decode_frame(dec, &buf[consumed..filled], Some(pcm), &mut frame_info);
        consumed += frame_info.frame_bytes.max(0) as usize;
        if s > 0 {
            if info.hz != frame_info.hz || info.layer != frame_info.layer {
                ret = MP3D_E_DECODE;
                break;
            }
            if info.channels != 0 && info.channels != frame_info.channels {
                ret = MP3D_E_DECODE;
                break;
            }
            s *= frame_info.channels;
            if to_skip > 0 {
                let skip = (s as usize).min(to_skip as usize);
                to_skip -= skip as i32;
                s -= skip as i32;
                info.buffer.copy_within(skip..skip + s as usize, 0);
            }
            info.samples += s as usize;
            avg_bitrate += frame_info.bitrate_kbps as u64;
            frames_count += 1;
            if let Some(cb) = progress.as_deref_mut() {
                ret = cb(buf.len(), 0, &frame_info);
                if ret != 0 {
                    break;
                }
            }
        }
        if frame_info.frame_bytes == 0 {
            break;
        }
    }
    if detected_samples != 0 && info.samples as u64 > detected_samples {
        info.samples = detected_samples as usize;
    }
    info.buffer.truncate(info.samples);
    if frames_count != 0 {
        info.avg_bitrate_kbps = (avg_bitrate / frames_count) as u32;
    }
    (ret, info)
}

/// `mp3dec_ex` flags: seek positions are sample counts, not bytes.
pub const MP3D_SEEK_TO_SAMPLE: i32 = 1;
/// Open without scanning for samples/index unless a VBR tag gives them.
pub const MP3D_DO_NOT_SCAN: i32 = 2;
pub const MP3D_FLAGS_MASK: i32 = 3;
/// Scratch size for `ex_open_cb` (`MINIMP3_IO_SIZE`).
pub const MINIMP3_IO_SIZE: usize = 128 * 1024;
/// Frames pre-decoded before a sample seek target (`MINIMP3_PREDECODE_FRAMES`).
pub const MINIMP3_PREDECODE_FRAMES: usize = 2;

/// One frame-index entry (`mp3dec_frame_t`): cumulative sample at `offset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameIndex {
    pub sample: u64,
    pub offset: u64,
}

enum ExSource<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
    Scratch(Vec<u8>),
}

impl<'a> ExSource<'a> {
    fn slice(&self) -> &[u8] {
        match self {
            ExSource::Borrowed(b) => b,
            ExSource::Owned(v) | ExSource::Scratch(v) => v,
        }
    }
    fn len(&self) -> usize {
        self.slice().len()
    }
}

/// Streaming decoder with seeking (`mp3dec_ex_t`): built by
/// `mp3dec_ex_open_buf` / `mp3dec_ex_open_cb` / `mp3dec_ex_open_file`,
/// positioned with `ex_seek`, drained with `ex_read_frame` / `ex_read`.
pub struct DecEx<'a> {
    pub mp3d: Mp3Dec,
    source: ExSource<'a>,
    io: Option<Box<dyn DecIo>>,
    pub index: Vec<FrameIndex>,
    pub offset: u64,
    pub samples: u64,
    pub detected_samples: u64,
    pub cur_sample: u64,
    pub start_offset: u64,
    pub end_offset: u64,
    pub info: FrameInfo,
    buffer: Vec<f32>,
    input_consumed: usize,
    input_filled: usize,
    pub flags: i32,
    pub is_file: bool,
    pub vbr_tag_found: bool,
    pub indexes_built: bool,
    free_format_bytes: i32,
    buffer_samples: i32,
    buffer_consumed: i32,
    to_skip: i32,
    start_delay: i32,
    pub last_error: i32,
}

impl<'a> DecEx<'a> {
    fn new(source: ExSource<'a>, io: Option<Box<dyn DecIo>>, flags: i32) -> Self {
        DecEx {
            mp3d: Mp3Dec::default(),
            source,
            io,
            index: Vec::new(),
            offset: 0,
            samples: 0,
            detected_samples: 0,
            cur_sample: 0,
            start_offset: 0,
            end_offset: 0,
            info: FrameInfo::default(),
            buffer: vec![0.0; MAX_SAMPLES_PER_FRAME],
            input_consumed: 0,
            input_filled: 0,
            flags,
            is_file: false,
            vbr_tag_found: false,
            indexes_built: false,
            free_format_bytes: 0,
            buffer_samples: 0,
            buffer_consumed: 0,
            to_skip: 0,
            start_delay: 0,
            last_error: 0,
        }
    }

    /// Decoded frame buffer (valid range is what `ex_read_frame` returned).
    pub fn buffer(&self) -> &[f32] {
        &self.buffer
    }

    /// `mp3dec_load_index`: index one frame; decode-attempt the first
    /// frames (up to 256) until samples flow, so `sample` counts real
    /// decoded samples for the un-decodable head. Stops with
    /// `MP3D_E_USER` when a VBR tag proves the length (no full scan).
    fn load_index(
        &mut self,
        rest: &[u8],
        frame_size: i32,
        free_format_bytes: i32,
        buf_size: usize,
        offset: u64,
        info: &FrameInfo,
    ) -> i32 {
        if self.index.is_empty() && self.start_offset == 0 {
            self.info = *info;
            self.start_offset = offset;
            self.offset = offset;
            self.end_offset = offset + buf_size as u64;
            self.free_format_bytes = free_format_bytes;
            if self.info.layer == 3 {
                let mut frames = 0u32;
                let mut delay = 0i32;
                let mut padding = 0i32;
                let ret = check_vbrtag(&rest[..frame_size as usize], frame_size, &mut frames, &mut delay, &mut padding);
                if ret != 0 {
                    self.start_offset = offset + frame_size as u64;
                    self.offset = self.start_offset;
                }
                if ret > 0 {
                    padding *= info.channels;
                    self.start_delay = delay * info.channels;
                    self.to_skip = self.start_delay;
                    self.samples = hdr_frame_samples(&rest[..]) as u64
                        * info.channels as u64
                        * frames as u64;
                    if self.samples >= self.start_delay as u64 {
                        self.samples -= self.start_delay as u64;
                    }
                    if padding > 0 && self.samples >= padding as u64 {
                        self.samples -= padding as u64;
                    }
                    self.detected_samples = self.samples;
                    self.vbr_tag_found = true;
                    return MP3D_E_USER;
                } else if ret < 0 {
                    return 0;
                }
            }
        }
        if self.flags & MP3D_DO_NOT_SCAN != 0 {
            return MP3D_E_USER;
        }
        self.index.push(FrameIndex { sample: self.samples, offset });
        if self.buffer_samples == 0 && self.index.len() < 256 {
            let mut info2 = *info;
            let n = (rest.len()).min(buf_size);
            self.buffer_samples =
                mp3dec_decode_frame(&mut self.mp3d, &rest[..n], Some(&mut self.buffer), &mut info2);
            self.samples += self.buffer_samples as u64 * info.channels as u64;
        } else {
            self.samples += hdr_frame_samples(rest) as u64 * info.channels as u64;
        }
        0
    }

    fn finish_open(&mut self, flags: i32) {
        mp3dec_init(&mut self.mp3d);
        self.buffer_samples = 0;
        self.indexes_built = !(self.vbr_tag_found || flags & MP3D_DO_NOT_SCAN != 0);
        self.flags &= !MP3D_DO_NOT_SCAN;
    }

    /// Scan `data` building the index (buf/owned sources; `data` must not
    /// borrow from `self`).
    fn index_scan_buf(&mut self, data: &[u8]) -> i32 {
        iterate_buf_inner(data, &mut |rest, fs, free, rem, off, info| {
            self.load_index(rest, fs, free, rem as usize, off as u64, info)
        })
    }

    /// Whole frame bytes at `offset` (io seek+read, or source slice).
    /// `None` on IO failure or out-of-range (C would read out of bounds).
    fn frame_at(&mut self, offset: u64) -> Option<Vec<u8>> {
        let off = usize::try_from(offset).ok()?;
        if self.io.is_some() {
            let mut hdr = [0u8; HDR_SIZE];
            {
                let io = self.io.as_mut()?;
                if io.seek(offset) != 0 {
                    return None;
                }
                if io.read(&mut hdr) != HDR_SIZE {
                    return None;
                }
            }
            let fs = hdr_frame_bytes(&hdr, self.free_format_bytes) + hdr_padding(&hdr);
            if fs < HDR_SIZE as i32 {
                return None;
            }
            let mut frame = vec![0u8; fs as usize];
            frame[..HDR_SIZE].copy_from_slice(&hdr);
            let io = self.io.as_mut()?;
            if io.read(&mut frame[HDR_SIZE..]) != fs as usize - HDR_SIZE {
                return None;
            }
            Some(frame)
        } else {
            let data = self.source.slice();
            let hdr = data.get(off..off + HDR_SIZE)?;
            let fs = hdr_frame_bytes(hdr, self.free_format_bytes) + hdr_padding(hdr);
            if fs < HDR_SIZE as i32 {
                return None;
            }
            data.get(off..off + fs as usize).map(<[u8]>::to_vec)
        }
    }

    /// 4-byte header at `offset` for the undecodable-head skip in seek.
    fn header_at(&mut self, offset: u64) -> Option<[u8; HDR_SIZE]> {
        let off = usize::try_from(offset).ok()?;
        if self.io.is_some() {
            let mut hdr = [0u8; HDR_SIZE];
            let io = self.io.as_mut()?;
            if io.seek(offset) != 0 || io.read(&mut hdr) != HDR_SIZE {
                return None;
            }
            Some(hdr)
        } else {
            self.source.slice().get(off..off + HDR_SIZE).map(|s| s.try_into().unwrap())
        }
    }

    fn seek_exit(&mut self) -> i32 {
        if let Some(io) = self.io.as_mut() {
            if io.seek(self.offset) != 0 {
                return MP3D_E_IOERROR;
            }
        }
        self.buffer_samples = 0;
        self.buffer_consumed = 0;
        self.input_consumed = 0;
        self.input_filled = 0;
        self.last_error = 0;
        mp3dec_init(&mut self.mp3d);
        0
    }

    /// `mp3dec_ex_seek`: position by byte (`SEEK_TO_BYTE`) or by sample
    /// (`MP3D_SEEK_TO_SAMPLE`, default 0 = byte mode as in C).
    pub fn ex_seek(&mut self, position: u64) -> i32 {
        if self.flags & MP3D_SEEK_TO_SAMPLE == 0 {
            self.offset = if self.io.is_some() {
                position
            } else {
                position.min(self.source.len() as u64)
            };
            self.cur_sample = 0;
            return self.seek_exit();
        }
        let mut position = position;
        if self.samples != 0 && position > self.samples {
            position = self.samples;
        }
        self.cur_sample = position;
        let pos = position
            .checked_add(self.start_delay as u64)
            .unwrap_or(u64::MAX);
        if pos == 0 {
            self.offset = self.start_offset;
            self.to_skip = 0;
            return self.seek_exit();
        }
        if !self.indexes_built {
            self.indexes_built = true;
            self.samples = 0;
            self.buffer_samples = 0;
            let ret = if self.io.is_some() {
                let start = self.start_offset;
                if let Some(io) = self.io.as_mut() {
                    if io.seek(start) != 0 {
                        return MP3D_E_IOERROR;
                    }
                }
                let mut io = self.io.take().unwrap();
                let mut scratch = match std::mem::replace(
                    &mut self.source,
                    ExSource::Scratch(vec![]),
                ) {
                    ExSource::Scratch(v) => v,
                    other => {
                        self.source = other;
                        vec![0u8; MINIMP3_IO_SIZE]
                    }
                };
                let r = iterate_cb_inner(io.as_mut(), &mut scratch, &mut |rest, fs, free, rem, off, info| {
                    self.load_index(rest, fs, free, rem as usize, off, info)
                });
                self.source = ExSource::Scratch(scratch);
                self.io = Some(io);
                r
            } else {
                let start = usize::try_from(self.start_offset).unwrap_or(usize::MAX);
                let data_len = self.source.len();
                let data: Vec<u8> = if start <= data_len {
                    self.source.slice()[start.min(data_len)..].to_vec()
                } else {
                    Vec::new()
                };
                let r = self.index_scan_buf(&data);
                r
            };
            if ret != 0 && ret != MP3D_E_USER {
                return ret;
            }
            for f in self.index.iter_mut() {
                f.offset += self.start_offset;
            }
            self.samples = self.detected_samples;
        }
        if self.index.is_empty() {
            self.offset = self.start_offset;
            self.to_skip = 0;
            return self.seek_exit();
        }
        let mut i = idx_binary_search(&self.index, pos);
        if i > 0 {
            let skip = MINIMP3_PREDECODE_FRAMES.min(i);
            i -= skip;
            if self.info.layer == 3 {
                let mut to_fill: i32 = 511;
                while i > 0 && to_fill > 0 {
                    let prev_off = self.index[i - 1].offset;
                    let Some(frame) = self.frame_at(prev_off) else { break };
                    let mut bs = Bs::new(&frame[HDR_SIZE..]);
                    if hdr_is_crc(&frame) {
                        get_bits(&mut bs, 16);
                    }
                    i -= 1;
                    let mut gr = [GrInfo::default(); 4];
                    if l3_read_side_info(&mut bs, &mut gr, &frame) < 0 {
                        break;
                    }
                    let frame_bytes = ((bs.limit - bs.pos) / 8) as i32;
                    to_fill -= to_fill.min(frame_bytes);
                }
            }
        }
        self.offset = self.index[i].offset;
        self.to_skip = if pos > self.index[i].sample {
            let d = pos - self.index[i].sample;
            if d > i32::MAX as u64 { i32::MAX } else { d as i32 }
        } else {
            0
        };
        while i + 1 < self.index.len()
            && self.index[i].sample == 0
            && self.index[i + 1].sample == 0
        {
            let Some(hdr) = self.header_at(self.index[i].offset) else { break };
            let frame_samples = hdr_frame_samples(&hdr) as i32 * self.info.channels;
            self.to_skip = self.to_skip.saturating_add(frame_samples);
            i += 1;
        }
        self.seek_exit()
    }

    /// `mp3dec_ex_read_frame`: decode the next frame chunk (at most
    /// `max_samples` per-channel? no — total samples incl. channels, as
    /// in C) into the internal buffer; returns the slice just decoded.
    pub fn ex_read_frame<'s>(
        &'s mut self,
        frame_info: &mut FrameInfo,
        max_samples: usize,
    ) -> &'s [f32] {
        if self.detected_samples != 0 && self.cur_sample >= self.detected_samples {
            return &[];
        }
        if self.last_error != 0 {
            return &[];
        }
        let end_offset = if self.end_offset != 0 {
            self.end_offset
        } else {
            self.source.len() as u64
        };
        let mut eof = false;
        while self.buffer_consumed == self.buffer_samples {
            // decode one frame; capture decode-start bytes for skip logic
            let dec_start: Vec<u8>;
            if self.io.is_some() {
                if !eof && self.input_filled - self.input_consumed < MINIMP3_BUF_SIZE {
                    let consumed = self.input_consumed;
                    let filled = self.input_filled;
                    let mut scratch = match std::mem::replace(
                        &mut self.source,
                        ExSource::Scratch(vec![]),
                    ) {
                        ExSource::Scratch(v) => v,
                        other => {
                            self.source = other;
                            vec![0u8; MINIMP3_IO_SIZE]
                        }
                    };
                    scratch.copy_within(consumed..filled, 0);
                    self.input_filled = filled - consumed;
                    self.input_consumed = 0;
                    let avail = scratch.len() - self.input_filled;
                    let readed = {
                        let io = self.io.as_mut().unwrap();
                        io.read(&mut scratch[self.input_filled..])
                    };
                    if readed > avail {
                        self.last_error = MP3D_E_IOERROR;
                        self.source = ExSource::Scratch(scratch);
                        return &[];
                    }
                    if readed != avail {
                        eof = true;
                    }
                    self.input_filled += readed;
                    if eof {
                        let mut f = self.input_filled;
                        skip_id3v1(&scratch, &mut f);
                        self.input_filled = f;
                    }
                    dec_start = scratch[self.input_consumed..self.input_filled].to_vec();
                    let n = mp3dec_decode_frame(
                        &mut self.mp3d,
                        &dec_start.clone(),
                        Some(&mut self.buffer),
                        frame_info,
                    );
                    self.buffer_samples = n;
                    self.source = ExSource::Scratch(scratch);
                } else {
                    let scratch = match std::mem::replace(
                        &mut self.source,
                        ExSource::Scratch(vec![]),
                    ) {
                        ExSource::Scratch(v) => v,
                        other => {
                            self.source = other;
                            vec![0u8; MINIMP3_IO_SIZE]
                        }
                    };
                    if self.input_filled - self.input_consumed == 0 {
                        self.source = ExSource::Scratch(scratch);
                        return &[];
                    }
                    dec_start = scratch[self.input_consumed..self.input_filled].to_vec();
                    let n = mp3dec_decode_frame(
                        &mut self.mp3d,
                        &dec_start.clone(),
                        Some(&mut self.buffer),
                        frame_info,
                    );
                    self.buffer_samples = n;
                    self.source = ExSource::Scratch(scratch);
                }
                self.input_consumed += frame_info.frame_bytes.max(0) as usize;
            } else {
                let off = usize::try_from(self.offset).unwrap_or(usize::MAX);
                let end = usize::try_from(end_offset).unwrap_or(usize::MAX);
                let data = self.source.slice();
                if off >= end || off >= data.len() {
                    return &[];
                }
                let input = &data[off..end.min(data.len())];
                dec_start = input[..4.min(input.len())].to_vec();
                let n = mp3dec_decode_frame(
                    &mut self.mp3d,
                    input,
                    Some(&mut self.buffer),
                    frame_info,
                );
                self.buffer_samples = n;
                // `input` borrowed only `data` (immutable); fields disjoint ok
            }
            self.buffer_consumed = 0;
            if self.info.hz != frame_info.hz || self.info.layer != frame_info.layer {
                self.last_error = MP3D_E_DECODE;
                return &[];
            }
            if self.buffer_samples != 0 {
                self.buffer_samples *= frame_info.channels;
                if self.to_skip > 0 {
                    let skip = (self.buffer_samples as usize).min(self.to_skip as usize);
                    self.buffer_consumed += skip as i32;
                    self.to_skip -= skip as i32;
                }
                if self.buffer_consumed != self.buffer_samples
                    && self.info.channels != frame_info.channels
                {
                    self.last_error = MP3D_E_DECODE;
                    return &[];
                }
            } else if self.to_skip > 0 {
                let fs = hdr_frame_samples(&dec_start) as i32 * frame_info.channels;
                self.to_skip -= self.to_skip.min(fs);
            }
            self.offset += frame_info.frame_bytes.max(0) as u64;
        }
        let mut out = ((self.buffer_samples - self.buffer_consumed) as usize).min(max_samples);
        if self.detected_samples != 0 && self.cur_sample + out as u64 >= self.detected_samples {
            out = self.detected_samples.saturating_sub(self.cur_sample) as usize;
        }
        self.cur_sample += out as u64;
        let start = self.buffer_consumed as usize;
        self.buffer_consumed += out as i32;
        &self.buffer[start..start + out]
    }

    /// `mp3dec_ex_read`: copy up to `buf.len()` decoded samples (channels
    /// included) and return the count.
    pub fn ex_read(&mut self, buf: &mut [f32]) -> usize {
        let mut frame_info = FrameInfo::default();
        let mut done = 0usize;
        while done < buf.len() {
            let n = {
                let s = self.ex_read_frame(&mut frame_info, buf.len() - done);
                buf[done..done + s.len()].copy_from_slice(s);
                s.len()
            };
            if n == 0 {
                break;
            }
            done += n;
        }
        done
    }
}

/// `mp3dec_idx_binary_search` (non-linear-search build), index arithmetic
/// mirrored with signed bounds so `mid` never exceeds the slice.
fn idx_binary_search(idx: &[FrameIndex], position: u64) -> usize {
    let num = idx.len() as i64;
    let mut end: i64 = num;
    let mut start: i64 = 0;
    let mut index: i64 = 0;
    while start <= end {
        let mid = (start + end) / 2;
        if mid < 0 || mid >= num {
            break;
        }
        let m = mid as usize;
        if idx[m].sample >= position {
            if idx[m].sample == position {
                return m;
            }
            end = mid - 1;
        } else {
            index = mid;
            start = mid + 1;
            if start == num {
                break;
            }
        }
    }
    index.max(0) as usize
}

/// `mp3dec_ex_open_buf`: seekable decoder over a borrowed in-memory file.
pub fn mp3dec_ex_open_buf<'a>(buf: &'a [u8], flags: i32) -> (i32, Option<DecEx<'a>>) {
    if flags & !MP3D_FLAGS_MASK != 0 {
        return (MP3D_E_PARAM, None);
    }
    let mut dec = DecEx::new(ExSource::Borrowed(buf), None, flags);
    mp3dec_init(&mut dec.mp3d);
    let ret = dec.index_scan_buf(buf);
    if ret != 0 && ret != MP3D_E_USER {
        return (ret, None);
    }
    dec.finish_open(flags);
    (0, Some(dec))
}

fn ex_open_owned(data: Vec<u8>, flags: i32) -> (i32, Option<DecEx<'static>>) {
    let mut dec = DecEx::new(ExSource::Owned(data), None, flags);
    mp3dec_init(&mut dec.mp3d);
    let taken = match std::mem::replace(&mut dec.source, ExSource::Owned(Vec::new())) {
        ExSource::Owned(v) => v,
        _ => unreachable!("owned source"),
    };
    let ret = dec.index_scan_buf(&taken);
    dec.source = ExSource::Owned(taken);
    if ret != 0 && ret != MP3D_E_USER {
        return (ret, None);
    }
    dec.finish_open(flags);
    (0, Some(dec))
}

/// `mp3dec_ex_open_cb`: seekable decoder streaming through `io`
/// (128 KiB scratch buffer owned by the decoder).
pub fn mp3dec_ex_open_cb<I: DecIo + 'static>(mut io: I, flags: i32) -> (i32, Option<DecEx<'static>>) {
    if flags & !MP3D_FLAGS_MASK != 0 {
        return (MP3D_E_PARAM, None);
    }
    let mut dec = DecEx::new(ExSource::Scratch(vec![0u8; MINIMP3_IO_SIZE]), None, flags);
    mp3dec_init(&mut dec.mp3d);
    if io.seek(0) != 0 {
        return (MP3D_E_IOERROR, None);
    }
    let mut scratch = match std::mem::replace(&mut dec.source, ExSource::Scratch(vec![])) {
        ExSource::Scratch(v) => v,
        _ => unreachable!(),
    };
    let ret = iterate_cb_inner(&mut io, &mut scratch, &mut |rest, fs, free, rem, off, info| {
        dec.load_index(rest, fs, free, rem as usize, off, info)
    });
    dec.source = ExSource::Scratch(scratch);
    if ret != 0 && ret != MP3D_E_USER {
        return (ret, None);
    }
    if io.seek(dec.start_offset) != 0 {
        return (MP3D_E_IOERROR, None);
    }
    dec.io = Some(Box::new(io));
    dec.finish_open(flags);
    (0, Some(dec))
}

/// `mp3dec_ex_close`: drop the index and buffered samples (Rust frees the
/// rest on drop; kept for C-API parity / explicit teardown in tests).
pub fn mp3dec_ex_close(dec: &mut DecEx) {
    dec.index.clear();
    dec.buffer = Vec::new();
    dec.buffer_samples = 0;
    dec.buffer_consumed = 0;
    dec.last_error = 0;
}

/// `mp3dec_detect` (stdio): whole-file read + `mp3dec_detect_buf`.
pub fn mp3dec_detect_file(path: &std::path::Path) -> i32 {
    match std::fs::read(path) {
        Err(_) => MP3D_E_IOERROR,
        Ok(b) => mp3dec_detect_buf(&b),
    }
}

/// `mp3dec_iterate` (stdio): whole-file read + `mp3dec_iterate_buf`.
pub fn mp3dec_iterate_file<F>(path: &std::path::Path, callback: &mut F) -> i32
where
    F: FnMut(&[u8], i32, i32, i32, usize, &FrameInfo) -> i32,
{
    match std::fs::read(path) {
        Err(_) => MP3D_E_IOERROR,
        Ok(b) => mp3dec_iterate_buf(&b, callback),
    }
}

/// `mp3dec_load` (stdio): whole-file read, decoded via the streaming
/// loader over a slice source (same status codes as `mp3dec_load_cb`).
pub fn mp3dec_load_file(
    dec: &mut Mp3Dec,
    path: &std::path::Path,
    progress: Option<&mut dyn FnMut(usize, u64, &FrameInfo) -> i32>,
) -> (i32, FileInfo) {
    match std::fs::read(path) {
        Err(_) => (MP3D_E_IOERROR, FileInfo::default()),
        Ok(b) => {
            let mut io = SliceIo::new(&b);
            let mut scratch = vec![0u8; MINIMP3_BUF_SIZE * 8];
            mp3dec_load_cb(dec, &mut io, &mut scratch, progress)
        }
    }
}

/// `mp3dec_ex_open` (stdio): whole-file read + owned-source ex decoder.
pub fn mp3dec_ex_open_file(path: &std::path::Path, flags: i32) -> (i32, Option<DecEx<'static>>) {
    match std::fs::read(path) {
        Err(_) => (MP3D_E_IOERROR, None),
        Ok(b) => {
            let (ret, mut dec) = ex_open_owned(b, flags);
            if let Some(d) = dec.as_mut() {
                d.is_file = true; // mp3dec_ex_open_mapinfo
            }
            (ret, dec)
        }
    }
}

/// Pure part of the Windows `_w` variants: a NUL-terminated UTF-16LE
/// (`wchar_t`) path becomes a `PathBuf`, stopping at the first NUL as a
/// C string would. Available on every platform (lossy UTF-16 decode off
/// Windows) so the conversion itself is testable anywhere; the `_w`
/// entry points below are `#[cfg(windows)]` like the C API.
pub fn wide_path_to_path(wide: &[u16]) -> std::path::PathBuf {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    let units = &wide[..end];
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        std::path::PathBuf::from(std::ffi::OsString::from_wide(units))
    }
    #[cfg(not(windows))]
    {
        std::path::PathBuf::from(String::from_utf16_lossy(units))
    }
}

/// Encode a path as a NUL-terminated UTF-16LE (`wchar_t`) slice, for
/// `_w` callers and round-trip tests of `wide_path_to_path`.
pub fn path_to_wide(path: &std::path::Path) -> Vec<u16> {
    let mut v: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    v.push(0);
    v
}

/// Whole-file read with C `open_file` result codes: `MP3D_E_PARAM` for an
/// empty (null-equivalent) wide name, `MP3D_E_IOERROR` on read failure.
fn wide_read_whole_file(wide: &[u16]) -> Result<Vec<u8>, i32> {
    if wide.is_empty() {
        return Err(MP3D_E_PARAM);
    }
    std::fs::read(wide_path_to_path(wide)).map_err(|_| MP3D_E_IOERROR)
}

/// `mp3dec_detect_w` (Windows): UTF-16LE path, whole-file read semantics.
#[cfg(windows)]
pub fn mp3dec_detect_w(wide: &[u16]) -> i32 {
    match wide_read_whole_file(wide) {
        Err(e) => e,
        Ok(b) => mp3dec_detect_buf(&b),
    }
}

/// `mp3dec_iterate_w` (Windows): UTF-16LE path, whole-file read.
#[cfg(windows)]
pub fn mp3dec_iterate_w<F>(wide: &[u16], callback: &mut F) -> i32
where
    F: FnMut(&[u8], i32, i32, i32, usize, &FrameInfo) -> i32,
{
    match wide_read_whole_file(wide) {
        Err(e) => e,
        Ok(b) => mp3dec_iterate_buf(&b, callback),
    }
}

/// `mp3dec_load_w` (Windows): UTF-16LE path, whole-file read, decoded via
/// the streaming loader (same codes as `mp3dec_load_cb`).
#[cfg(windows)]
pub fn mp3dec_load_w(
    dec: &mut Mp3Dec,
    wide: &[u16],
    progress: Option<&mut dyn FnMut(usize, u64, &FrameInfo) -> i32>,
) -> (i32, FileInfo) {
    match wide_read_whole_file(wide) {
        Err(e) => (e, FileInfo::default()),
        Ok(b) => {
            let mut io = SliceIo::new(&b);
            let mut scratch = vec![0u8; MINIMP3_BUF_SIZE * 8];
            mp3dec_load_cb(dec, &mut io, &mut scratch, progress)
        }
    }
}

/// `mp3dec_ex_open_w` (Windows): UTF-16LE path, whole-file read +
/// owned-source ex decoder (`is_file` set, as `mp3dec_ex_open_mapinfo`).
#[cfg(windows)]
pub fn mp3dec_ex_open_w(wide: &[u16], flags: i32) -> (i32, Option<DecEx<'static>>) {
    match wide_read_whole_file(wide) {
        Err(e) => (e, None),
        Ok(b) => {
            let (ret, mut dec) = ex_open_owned(b, flags);
            if let Some(d) = dec.as_mut() {
                d.is_file = true;
            }
            (ret, dec)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CBR128: &[u8] = include_bytes!("../../tests/fixtures/cbr128_header.mp3");
    const CBR128_NOHEADER: &[u8] = include_bytes!("../../tests/fixtures/cbr128_noheader.mp3");
    const MONO96: &[u8] = include_bytes!("../../tests/fixtures/mono96_header.mp3");
    const FREE400: &[u8] = include_bytes!("../../tests/fixtures/free400.mp3");

    #[test]
    fn detect_buf_accepts_real_mp3_and_id3v2_evidence() {
        assert_eq!(mp3dec_detect_buf(CBR128), 0);
        assert_eq!(mp3dec_detect_buf(MONO96), 0);
        // valid ID3v2 header alone is enough evidence, no frame needed
        assert_eq!(mp3dec_detect_buf(b"ID3\x03\x00\x00\x00\x00\x00\x00"), 0);
        assert_eq!(mp3dec_detect_buf(b"ID3\x03\x00\x00\x00\x00\x00\x05junk"), 0);
    }

    #[test]
    fn detect_buf_rejects_garbage_short_and_bad_id3() {
        assert_eq!(mp3dec_detect_buf(b""), MP3D_E_USER);
        assert_eq!(mp3dec_detect_buf(b"123456789"), MP3D_E_USER);
        assert_eq!(mp3dec_detect_buf(b"not audio at all here"), MP3D_E_USER);
        // synch-safe byte with high bit set: not a valid ID3v2 header, no frame
        assert_eq!(mp3dec_detect_buf(b"ID3\x03\x00\x00\x80\x00\x00\x00"), MP3D_E_USER);
        assert_eq!(mp3dec_detect_buf(&[0u8; 64]), MP3D_E_USER);
    }

    #[test]
    fn id3_skipping_edges_match_the_c() {
        // ID3v1: only a trailing 128-byte "TAG"; then the 227-byte "TAG+" before it
        let mut audio = vec![7u8; 300];
        let mut v1 = vec![0u8; 128];
        v1[..3].copy_from_slice(b"TAG");
        audio.extend_from_slice(&v1);
        let mut n = audio.len();
        skip_id3v1(&audio, &mut n);
        assert_eq!(n, 300);
        // a "TAG+" extension is removed too when the 128-byte tag follows it
        let mut plus = vec![0u8; 227];
        plus[..4].copy_from_slice(b"TAG+");
        audio.splice(audio.len() - 128..audio.len() - 128, plus);
        let mut n = audio.len();
        skip_id3v1(&audio, &mut n);
        assert_eq!(n, 300);
        // "TAG+" without the trailing "TAG" is not a tag; APEv2 is left alone
        let mut only_plus = vec![0u8; 227];
        only_plus[..4].copy_from_slice(b"TAG+");
        let mut n = only_plus.len();
        skip_id3v1(&only_plus, &mut n);
        assert_eq!(n, 227);
        let mut ape = vec![0u8; 64];
        ape[32..40].copy_from_slice(b"APETAGEX");
        let mut n = ape.len();
        skip_id3v1(&ape, &mut n);
        assert_eq!(n, 64);
        // shorter than a tag: untouched
        let mut n = 127;
        skip_id3v1(&[0u8; 127], &mut n);
        assert_eq!(n, 127);

        // ID3v2: synch-safe size + 10, plus 10 for the footer flag; bad bytes refuse
        assert_eq!(skip_id3v2(b"ID3\x03\x00\x00\x00\x00\x00\x05", 10), 15);
        assert_eq!(skip_id3v2(b"ID3\x04\x00\x10\x00\x00\x00\x05", 10), 25);
        assert_eq!(skip_id3v2(b"ID3\x03\x00\x00\x80\x00\x00\x00", 10), 0);
        assert_eq!(skip_id3v2(b"ID3\x03\x00\x00\x00\x00\x00", 9), 0);
        assert_eq!(skip_id3v2(b"ID3", 3), 0);
        assert_eq!(skip_id3v2(b"not a tag!", 10), 0);

        // the pair: the tag at the start, the ID3v1 at the end
        let mut file = b"ID3\x03\x00\x00\x00\x00\x00\x02".to_vec();
        file.extend_from_slice(&[1, 2]);
        file.extend_from_slice(&[9u8; 40]);
        file.extend_from_slice(&v1);
        let (rest, size) = skip_id3(&file);
        assert_eq!(&rest[..size], &[9u8; 40][..]);
        assert_eq!(size, 40);
        // a tag longer than the file leaves nothing
        let (rest, size) = skip_id3(b"ID3\x03\x00\x00\x00\x00\x00\x7f");
        assert!(rest.is_empty() && size == 0);
    }

    #[test]
    fn vbrtag_edges_match_the_c() {
        let mut free = 0;
        let mut frame_bytes = 0;
        let at = mp3d_find_frame(CBR128, &mut free, &mut frame_bytes);
        assert!(frame_bytes > 0);

        // the real Xing/Info frame: frames and the LAME delay/padding
        let (mut frames, mut delay, mut padding) = (0u32, 0i32, 0i32);
        assert_eq!(check_vbrtag(&CBR128[at..], frame_bytes, &mut frames, &mut delay, &mut padding), 1);
        assert!(frames > 0);
        assert_eq!(delay, 576 + 529);
        assert!(padding >= 0);

        // the frames flag cleared: -1 (a tag without a frame count)
        let mut no_frames = CBR128[at..at + frame_bytes as usize].to_vec();
        let tag = no_frames.windows(4).position(|w| w == b"Xing" || w == b"Info").expect("tag") + 7;
        no_frames[tag] &= !1;
        let (mut frames, mut delay, mut padding) = (0u32, 0i32, 0i32);
        assert_eq!(check_vbrtag(&no_frames, frame_bytes, &mut frames, &mut delay, &mut padding), -1);

        // no tag in a plain frame, and a frame too short for one
        let at = mp3d_find_frame(CBR128_NOHEADER, &mut free, &mut frame_bytes);
        assert!(frame_bytes > 0);
        let (mut frames, mut delay, mut padding) = (0u32, 0i32, 0i32);
        assert_eq!(check_vbrtag(&CBR128_NOHEADER[at..], frame_bytes, &mut frames, &mut delay, &mut padding), 0);
        assert_eq!(check_vbrtag(&CBR128[at..], 11, &mut frames, &mut delay, &mut padding), 0);
    }

    #[test]
    fn iterate_buf_walks_every_frame_of_a_fixture() {
        let mut count = 0usize;
        let mut bytes = 0usize;
        let mut first_offset = usize::MAX;
        let mut first_hz = 0;
        let mut channels = 0;
        let mut layer = 0;
        let ret = mp3dec_iterate_buf(CBR128, &mut |frame, frame_size, _free, remaining, offset, info| {
            assert_eq!(frame.len(), frame_size as usize);
            assert!(remaining >= frame_size);
            assert_eq!(&CBR128[offset..offset + 2], &[0xff, frame[1]]);
            if count == 0 {
                first_offset = offset;
                first_hz = info.hz;
                channels = info.channels;
                layer = info.layer;
            }
            assert_eq!(info.hz, first_hz);
            count += 1;
            bytes += frame_size as usize;
            0
        });
        assert_eq!(ret, 0);
        // exact values from the vendored C `mp3dec_iterate_buf` on this fixture
        assert_eq!(count, 12);
        assert_eq!(first_offset, 44);
        assert_eq!(first_hz, 44100);
        assert_eq!(channels, 2);
        assert_eq!(layer, 3);
        // first frame sits after the ID3v2 tag (or at 0 without damage)
        assert!(first_offset < CBR128.len());
        assert!(bytes <= CBR128.len());
    }

    #[test]
    fn iterate_buf_mono_reports_one_channel() {
        let mut channels = 0;
        let ret = mp3dec_iterate_buf(MONO96, &mut |_f, _s, _free, _rem, _off, info| {
            channels = info.channels;
            0
        });
        assert_eq!(ret, 0);
        assert_eq!(channels, 1);
    }

    #[test]
    fn iterate_buf_callback_stop_code_is_returned() {
        let mut count = 0usize;
        let ret = mp3dec_iterate_buf(CBR128, &mut |_f, _s, _free, _rem, _off, _info| {
            count += 1;
            -7
        });
        assert_eq!(ret, -7);
        assert_eq!(count, 1);
    }

    #[test]
    fn iterate_buf_free_format_does_not_panic() {
        assert_eq!(mp3dec_detect_buf(FREE400), 0);
        let mut count = 0usize;
        let ret = mp3dec_iterate_buf(FREE400, &mut |_f, _s, _free, _rem, _off, _info| {
            count += 1;
            0
        });
        assert_eq!(ret, 0);
        assert!(count > 0);
    }

    fn fnv(samples: &[f32]) -> u64 {
        let mut h = 1469598103934665603u64;
        for s in samples {
            h ^= s.to_bits() as u64;
            h = h.wrapping_mul(1099511628211);
        }
        h
    }

    struct FailSeekIo;
    impl DecIo for FailSeekIo {
        fn read(&mut self, _buf: &mut [u8]) -> usize {
            0
        }
        fn seek(&mut self, _pos: u64) -> i32 {
            -9
        }
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn detect_cb_matches_buf_and_errors() {
        let mut buf = vec![0u8; MINIMP3_BUF_SIZE];
        let mut io = SliceIo::new(CBR128);
        assert_eq!(mp3dec_detect_cb(&mut io, &mut buf), 0);
        let mut io = SliceIo::new(b"12345");
        assert_eq!(mp3dec_detect_cb(&mut io, &mut buf), MP3D_E_USER);
        let mut io = SliceIo::new(&[0u8; 64]);
        assert_eq!(mp3dec_detect_cb(&mut io, &mut buf), MP3D_E_USER);
        assert_eq!(mp3dec_detect_cb(&mut FailSeekIo, &mut buf), MP3D_E_IOERROR);
        let mut tiny = vec![0u8; 64];
        let mut io = SliceIo::new(CBR128);
        assert_eq!(mp3dec_detect_cb(&mut io, &mut tiny), MP3D_E_PARAM);
    }

    #[test]
    fn iterate_cb_matches_buf_walk() {
        let mut via_buf: Vec<(u64, i32, i32)> = Vec::new();
        let r1 = mp3dec_iterate_buf(CBR128, &mut |_f, fs, _free, _rem, off, info| {
            via_buf.push((off as u64, fs, info.hz));
            0
        });
        let mut via_cb: Vec<(u64, i32, i32)> = Vec::new();
        let mut io = SliceIo::new(CBR128);
        let mut buf = vec![0u8; MINIMP3_BUF_SIZE];
        let r2 = mp3dec_iterate_cb(&mut io, &mut buf, &mut |_f, fs, _free, _rem, off, info| {
            via_cb.push((off, fs, info.hz));
            0
        });
        assert_eq!((r1, r2), (0, 0));
        assert_eq!(via_buf.len(), 12);
        assert_eq!(via_cb, via_buf);
        // seek-failing io surfaces as IO error through cb open path too
        let mut io = FailSeekIo;
        assert_eq!(mp3dec_iterate_cb(
            &mut io,
            &mut buf,
            &mut |_, _, _, _, _, _| 0
        ), 0); // read returns 0 != 10: C returns 0
    }

    #[test]
    fn load_cb_bit_exact_vs_buf_and_c_oracle() {
        let mut dec = Mp3Dec::default();
        let mut io = SliceIo::new(CBR128);
        let mut scratch = vec![0u8; MINIMP3_BUF_SIZE * 2];
        let (ret, info) = mp3dec_load_cb(&mut dec, &mut io, &mut scratch, None);
        assert_eq!(ret, 0);
        assert_eq!(info.samples, 22050);
        assert_eq!(info.channels, 2);
        assert_eq!(info.hz, 44100);
        assert_eq!(info.layer, 3);
        // C harness (MINIMP3_FLOAT_OUTPUT) load_cb hash for this fixture
        assert_eq!(fnv(&info.buffer), 81384150158848955);
        let mut dec2 = Mp3Dec::default();
        let direct = mp3dec_load_buf(&mut dec2, CBR128).expect("load_buf");
        assert_eq!(info.buffer, direct.buffer);
        // progress callback stops with its code
        let mut dec3 = Mp3Dec::default();
        let mut io3 = SliceIo::new(CBR128);
        let (ret3, _) = mp3dec_load_cb(
            &mut dec3,
            &mut io3,
            &mut scratch,
            Some(&mut |_, _, _| -7),
        );
        assert_eq!(ret3, -7);
        // tiny scratch is a param error
        let mut dec4 = Mp3Dec::default();
        let mut io4 = SliceIo::new(CBR128);
        let mut tiny = vec![0u8; 64];
        let (ret4, info4) = mp3dec_load_cb(&mut dec4, &mut io4, &mut tiny, None);
        assert_eq!(ret4, MP3D_E_PARAM);
        assert_eq!(info4.samples, 0);
    }

    #[test]
    fn load_buf_with_progress_matches_c_contract() {
        // Full run: the callback sees (orig_size, consumed_offset, info)
        // after every decoded frame, offsets strictly increasing to the
        // end of the input, and the result is load_buf's.
        let mut calls: Vec<(usize, u64, i32, i32, i32)> = Vec::new();
        let mut dec = Mp3Dec::default();
        let (ret, info) = mp3dec_load_buf_with_progress(
            &mut dec,
            CBR128,
            Some(&mut |orig, off, fi| {
                calls.push((orig, off, fi.channels, fi.hz, fi.layer));
                0
            }),
        );
        assert_eq!(ret, 0);
        assert_eq!(info.samples, 22050);
        assert!(!calls.is_empty());
        assert!(calls.iter().all(|c| c.0 == CBR128.len()));
        assert!(calls.windows(2).all(|w| w[0].1 < w[1].1));
        assert_eq!(calls.last().unwrap().1, CBR128.len() as u64);
        assert!(calls.iter().all(|c| c.2 == 2 && c.3 == 44100 && c.4 == 3));
        let mut dec2 = Mp3Dec::default();
        let direct = mp3dec_load_buf(&mut dec2, CBR128).expect("load_buf");
        assert_eq!(info.buffer, direct.buffer);
        assert_eq!(info.avg_bitrate_kbps, direct.avg_bitrate_kbps);

        // A non-zero return stops on that frame: that code comes back, the
        // samples kept are a prefix of the full decode, and the wrapper
        // (load_buf, which passes no callback) is unaffected.
        let mut seen = 0usize;
        let mut dec3 = Mp3Dec::default();
        let (ret3, info3) = mp3dec_load_buf_with_progress(
            &mut dec3,
            CBR128,
            Some(&mut |_orig, _off, _fi| {
                seen += 1;
                if seen == 2 { -7 } else { 0 }
            }),
        );
        assert_eq!(ret3, -7);
        assert_eq!(seen, 2);
        assert!(info3.samples > 0 && info3.samples < info.samples);
        assert_eq!(info3.buffer, info.buffer[..info3.samples]);
        // avg_bitrate is over the frames actually counted (C computes it
        // after the loop regardless of the stop).
        assert!(info3.avg_bitrate_kbps > 0);

        // Early exits are C's `return 0` with a zeroed info, not an error:
        // empty after the ID3 skip, and no frame at all.
        let mut dec4 = Mp3Dec::default();
        let (ret4, info4) = mp3dec_load_buf_with_progress(&mut dec4, b"ID3", None);
        assert_eq!((ret4, info4.samples, info4.channels), (0, 0, 0));
        let mut dec5 = Mp3Dec::default();
        let (ret5, info5) =
            mp3dec_load_buf_with_progress(&mut dec5, b"not an mp3 stream at all", None);
        assert_eq!((ret5, info5.samples, info5.channels), (0, 0, 0));
        assert!(info5.buffer.is_empty());
    }

    #[test]
    fn ex_open_buf_vbr_start_and_readall_matches_c() {
        let (ret, dec) = mp3dec_ex_open_buf(CBR128, MP3D_SEEK_TO_SAMPLE);
        assert_eq!(ret, 0);
        let mut dec = dec.expect("open");
        assert_eq!(dec.samples, 22050);
        assert_eq!(dec.detected_samples, 22050);
        assert!(dec.index.is_empty());
        assert!(!dec.indexes_built);
        assert!(dec.vbr_tag_found);
        assert_eq!(dec.start_offset, 461);
        assert_eq!(dec.info.hz, 44100);
        let mut fi = FrameInfo::default();
        let mut h = 1469598103934665603u64;
        let mut total = 0usize;
        loop {
            let s = dec.ex_read_frame(&mut fi, 65536);
            if s.is_empty() {
                break;
            }
            for x in s.iter() {
                h ^= x.to_bits() as u64;
                h = h.wrapping_mul(1099511628211);
            }
            total += s.len();
        }
        assert_eq!(total, 22050);
        assert_eq!(h, 81384150158848955);
        assert_eq!(dec.last_error, 0);
    }

    #[test]
    fn ex_seek_sample_rebuilds_index_and_reads_like_c() {
        let (_ret, dec) = mp3dec_ex_open_buf(CBR128, MP3D_SEEK_TO_SAMPLE);
        let mut dec = dec.unwrap();
        assert_eq!(dec.ex_seek(10000), 0);
        assert_eq!(dec.offset, 878);
        assert_eq!(dec.cur_sample, 10000);
        assert!(dec.indexes_built);
        assert!(!dec.index.is_empty());
        let mut out = vec![0f32; 8192];
        let n = dec.ex_read(&mut out);
        assert_eq!(n, 8192);
        assert_eq!(fnv(&out), 3730566505217852108);
        // seek past end clamps to total samples; nothing left to read
        assert_eq!(dec.ex_seek(999_999_999), 0);
        assert_eq!(dec.cur_sample, 22050);
        let mut out2 = vec![0f32; 16];
        assert_eq!(dec.ex_read(&mut out2), 0);
    }

    #[test]
    fn ex_seek_byte_mode_matches_c() {
        let (_ret, dec) = mp3dec_ex_open_buf(CBR128, 0);
        let mut dec = dec.unwrap();
        assert_eq!(dec.ex_seek(1000), 0);
        assert_eq!(dec.offset, 1000);
        assert_eq!(dec.cur_sample, 0);
        let mut out = vec![0f32; 8192];
        let n = dec.ex_read(&mut out);
        assert_eq!(n, 8192);
        assert_eq!(fnv(&out), 3424205060873694890);
    }

    #[test]
    fn ex_open_cb_slice_matches_buf_seek_and_read() {
        let (ret, dec) = mp3dec_ex_open_cb(SliceIo::new(CBR128), MP3D_SEEK_TO_SAMPLE);
        assert_eq!(ret, 0);
        let mut dec = dec.expect("cb open");
        assert_eq!(dec.samples, 22050);
        let mut out = vec![0f32; 65536];
        let n = dec.ex_read(&mut out);
        assert_eq!(n, 22050);
        assert_eq!(fnv(&out[..n]), 81384150158848955);
        assert_eq!(dec.ex_seek(10000), 0);
        let mut out2 = vec![0f32; 8192];
        let n2 = dec.ex_read(&mut out2);
        assert_eq!(n2, 8192);
        assert_eq!(fnv(&out2), 3730566505217852108);
    }

    #[test]
    fn ex_open_rejects_bad_flags_and_close_clears() {
        let (ret, dec) = mp3dec_ex_open_buf(CBR128, 99);
        assert_eq!(ret, MP3D_E_PARAM);
        assert!(dec.is_none());
        let (_r, dec) = mp3dec_ex_open_buf(MONO96, 0);
        let mut dec = dec.unwrap();
        assert_eq!(dec.info.channels, 1);
        mp3dec_ex_close(&mut dec);
        assert!(dec.index.is_empty());
        assert!(dec.buffer().is_empty());
    }

    #[test]
    fn file_wrappers_match_buf_results() {
        let p = fixture("cbr128_header.mp3");
        assert_eq!(mp3dec_detect_file(&p), 0);
        assert_eq!(mp3dec_detect_file(&fixture("nope.mp3")), MP3D_E_IOERROR);
        let mut count = 0usize;
        let ret = mp3dec_iterate_file(&p, &mut |_, _, _, _, _, _| {
            count += 1;
            0
        });
        assert_eq!(ret, 0);
        assert_eq!(count, 12);
        let mut dec = Mp3Dec::default();
        let (ret, info) = mp3dec_load_file(&mut dec, &p, None);
        assert_eq!(ret, 0);
        assert_eq!(info.samples, 22050);
        assert_eq!(fnv(&info.buffer), 81384150158848955);
        let (ret, dec) = mp3dec_ex_open_file(&p, MP3D_SEEK_TO_SAMPLE);
        assert_eq!(ret, 0);
        let mut dec = dec.unwrap();
        let mut out = vec![0f32; 65536];
        let n = dec.ex_read(&mut out);
        assert_eq!(n, 22050);
        assert_eq!(fnv(&out[..n]), 81384150158848955);
        let (ret, dec) = mp3dec_ex_open_file(&fixture("nope.mp3"), 0);
        assert_eq!(ret, MP3D_E_IOERROR);
        assert!(dec.is_none());
    }

    #[test]
    fn wide_path_conversion_nul_and_surrogates() {
        // plain ASCII + NUL terminator
        let wide: Vec<u16> = "C:\\music\\tone.mp3".encode_utf16().chain([0]).collect();
        assert_eq!(wide_path_to_path(&wide), std::path::Path::new("C:\\music\\tone.mp3"));
        // stops at first NUL (C string semantics), ignores what follows
        let mut wide2 = wide.clone();
        wide2.extend("ignored".encode_utf16());
        assert_eq!(wide_path_to_path(&wide2), wide_path_to_path(&wide));
        // no terminator: whole slice
        assert_eq!(wide_path_to_path(&[b'a' as u16]), std::path::Path::new("a"));
        assert_eq!(wide_path_to_path(&[]), std::path::Path::new(""));
        // surrogate pair (emoji) round-trips through lossy UTF-16
        let emoji: Vec<u16> = "a\u{1F600}b\0".encode_utf16().collect();
        assert_eq!(wide_path_to_path(&emoji), std::path::Path::new("a\u{1F600}b"));
        // lone surrogate: lossy replacement off Windows; WTF-8 kept on Windows
        let lone = [b'a' as u16, 0xD800, b'b' as u16, 0];
        #[cfg(not(windows))]
        assert_eq!(wide_path_to_path(&lone), std::path::Path::new("a\u{FFFD}b"));
        #[cfg(windows)]
        assert_eq!(wide_path_to_path(&lone).to_string_lossy(), "a\u{FFFD}b");
        // round-trip path -> wide -> path (fixture path, relative part)
        let p = fixture("cbr128_header.mp3");
        let w = path_to_wide(&p);
        assert_eq!(*w.last().unwrap(), 0);
        assert_eq!(wide_path_to_path(&w), p);
        // empty wide name mirrors C null file_name -> MP3D_E_PARAM
        assert_eq!(wide_read_whole_file(&[]), Err(MP3D_E_PARAM));
        assert_eq!(
            wide_read_whole_file(&path_to_wide(&fixture("nope.mp3"))),
            Err(MP3D_E_IOERROR)
        );
        let bytes = wide_read_whole_file(&w).expect("readable");
        assert_eq!(bytes.len(), CBR128.len());
    }

    struct XorShift(u64);
    impl XorShift {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    fn ex_readall(dec: &mut DecEx, chunk: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let mut buf = vec![0f32; chunk.max(1)];
        loop {
            let n = dec.ex_read(&mut buf);
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        out
    }

    #[test]
    fn ex_seek_property_random_seeks_match_sequential_slices() {
        for (data, name) in [
            (CBR128, "cbr128"),
            (MONO96, "mono96"),
            (include_bytes!("../../tests/fixtures/vbr_header.mp3").as_slice(), "vbr"),
        ] {
            let (_r, dec0) = mp3dec_ex_open_buf(data, MP3D_SEEK_TO_SAMPLE);
            let mut dec0 = dec0.unwrap();
            let total = dec0.detected_samples;
            assert!(total > 0, "{name}");
            std::hint::black_box(name);
            let sequential = ex_readall(&mut dec0, 4096);
            assert_eq!(sequential.len() as u64, total, "{name} readall len");
            assert!(sequential.iter().all(|s| s.is_finite()));

            let (_r, dec) = mp3dec_ex_open_buf(data, MP3D_SEEK_TO_SAMPLE);
            let mut dec = dec.unwrap();
            let mut rng = XorShift(0x9E3779B97F4A7C15);
            for trial in 0..48 {
                let pos = rng.below(total + 1);
                assert_eq!(dec.ex_seek(pos), 0, "{name} seek {pos}");
                assert_eq!(dec.cur_sample, pos);
                let want = ((total - pos) as usize).min(3000);
                let mut got = vec![0f32; 3000];
                let n = dec.ex_read(&mut got);
                assert_eq!(n, want, "{name} trial {trial} pos {pos} count");
                assert_eq!(
                    &got[..n],
                    &sequential[pos as usize..pos as usize + n],
                    "{name} trial {trial} pos {pos} samples"
                );
            }
            // seek(0) after random seeks restores the sequential stream
            assert_eq!(dec.ex_seek(0), 0);
            assert_eq!(ex_readall(&mut dec, 777), sequential, "{name} re-readall");
        }
    }

    #[test]
    fn ex_seek_property_random_chunk_reads_match_sequential() {
        let (_r, dec0) = mp3dec_ex_open_buf(CBR128, MP3D_SEEK_TO_SAMPLE);
        let mut dec0 = dec0.unwrap();
        let sequential = ex_readall(&mut dec0, 1 << 15);
        let (_r, dec) = mp3dec_ex_open_buf(CBR128, MP3D_SEEK_TO_SAMPLE);
        let mut dec = dec.unwrap();
        let mut rng = XorShift(0xD1B54A32D192ED03);
        let mut out: Vec<f32> = Vec::new();
        loop {
            let chunk = 1 + rng.below(5000) as usize;
            let mut buf = vec![0f32; chunk];
            let n = dec.ex_read(&mut buf);
            out.extend_from_slice(&buf[..n]);
            if n < chunk {
                break;
            }
        }
        assert_eq!(out, sequential);
    }

    #[test]
    fn ex_seek_property_cb_random_seeks_match_buf() {
        let (_r, dec0) = mp3dec_ex_open_buf(CBR128, MP3D_SEEK_TO_SAMPLE);
        let mut dec0 = dec0.unwrap();
        let sequential = ex_readall(&mut dec0, 4096);
        let total = sequential.len() as u64;
        let (ret, dec) = mp3dec_ex_open_cb(SliceIo::new(CBR128), MP3D_SEEK_TO_SAMPLE);
        assert_eq!(ret, 0);
        let mut dec = dec.unwrap();
        let mut rng = XorShift(0x2545F4914F6CDD1D);
        for trial in 0..24 {
            let pos = rng.below(total + 1);
            assert_eq!(dec.ex_seek(pos), 0, "cb seek {pos}");
            let want = ((total - pos) as usize).min(2048);
            let mut got = vec![0f32; 2048];
            let n = dec.ex_read(&mut got);
            assert_eq!(n, want, "cb trial {trial} pos {pos} count");
            assert_eq!(&got[..n], &sequential[pos as usize..pos as usize + n], "cb pos {pos}");
        }
    }

    #[test]
    fn iterate_buf_empty_and_junk_prefix() {
        let ret = mp3dec_iterate_buf(b"", &mut |_, _, _, _, _, _| panic!("no frames"));
        assert_eq!(ret, 0);
        let mut junk = b"junkjunk".to_vec();
        junk.extend_from_slice(CBR128);
        let mut first_offset = 0usize;
        let mut saw = false;
        let ret = mp3dec_iterate_buf(&junk, &mut |_f, _s, _free, _rem, offset, _info| {
            if !saw {
                first_offset = offset;
                saw = true;
            }
            0
        });
        assert_eq!(ret, 0);
        assert!(saw);
        assert!(first_offset >= 8);
    }
}
