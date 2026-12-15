//! High-level WavPack file decoding, mirroring `open_utils.c` and
//! `unpack_utils.c` (without threads).

use crate::dsd::{DecimationContext, unpack_dsd_samples};
use crate::header::{
    DSD_FLAG, FINAL_BLOCK, HYBRID_FLAG, ID_ALT_HEADER, ID_ALT_MD5_CHECKSUM, ID_ALT_TRAILER,
    ID_MD5_CHECKSUM, ID_RIFF_HEADER, ID_RIFF_TRAILER, INITIAL_BLOCK, MONO_FLAG, SRATE_MASK,
    read_next_header, verify_single_block,
};
use crate::stream::{
    CONFIG_MD5_CHECKSUM, Context, MAX_WRAPPER_BYTES, OPEN_2CH_MAX, OPEN_ALT_TYPES,
    OPEN_DSD_AS_PCM, OPEN_DSD_NATIVE, OPEN_EDIT_TAGS, OPEN_NO_CHECKSUM, OPEN_NORMALIZE,
    OPEN_STREAMING, OPEN_TAGS, OPEN_WRAPPER, Stream, effective_sample_rate, header_sample_rate,
    read_metadata_buff, unpack_init, unpack_samples,
};
use crate::tags::{LoadedTag, load_tag};

pub struct WavpackFile<'a> {
    data: &'a [u8],
    pos: usize,
    ctx: Context,
    streams: Vec<Stream>,
    corr: &'a [u8],
    corr_pos: usize,
    decimation: Option<DecimationContext>,
    tag: LoadedTag<'a>,
    close_callback: Option<fn(&mut WavpackFile<'a>)>,
}

/// `match_wvc_header()`: 0 = use it, 1 = skip this correction block,
/// -1 = correction block is for a later .wv block.
fn match_wvc_header(
    wv_hdr: &crate::header::Header,
    wvc_hdr: &crate::header::Header,
) -> i32 {
    if wv_hdr.block_index() == wvc_hdr.block_index()
        && wv_hdr.block_samples == wvc_hdr.block_samples
    {
        if wv_hdr.flags == wvc_hdr.flags {
            return 0;
        }
        let mut wvi = 0i32;
        let mut wvci = 0i32;
        if wv_hdr.flags & INITIAL_BLOCK != 0 {
            wvi -= 1;
        }
        if wv_hdr.flags & FINAL_BLOCK != 0 {
            wvi += 1;
        }
        if wvc_hdr.flags & INITIAL_BLOCK != 0 {
            wvci -= 1;
        }
        if wvc_hdr.flags & FINAL_BLOCK != 0 {
            wvci += 1;
        }
        return if wvci - wvi < 0 { 1 } else { -1 };
    }
    if wvc_hdr
        .block_index()
        .wrapping_sub(wv_hdr.block_index())
        & 0x8000_0000_00
        != 0
    {
        1
    } else {
        -1
    }
}

fn scan_final_index(data: &[u8]) -> Option<i64> {
    let mut pos = 0usize;
    let mut final_index = -1i64;
    let mut seen = false;

    while pos < data.len() {
        let Some((hdr, skipped)) = read_next_header(data, pos) else {
            break;
        };
        let hp = pos + skipped;
        let total = hdr.ck_size as usize + 8;
        if total < 32 || hp + total > data.len() {
            break;
        }
        if hdr.block_samples != 0 {
            final_index = hdr.block_index() + hdr.block_samples as i64;
            seen = true;
        }
        pos = hp + total;
    }

    if seen { Some(final_index) } else { None }
}

/// `find_sample()`/`find_header()` from `unpack_seek.c`: locate the INITIAL
/// block whose (rebased) index range contains `sample`, returning its raw
/// header and byte offset. The C ratio search is replaced by a sequential
/// header scan over the in-memory slice; both return the same block.
fn find_block_containing(
    data: &[u8],
    sample: i64,
    initial_index: i64,
) -> Option<(crate::header::Header, usize)> {
    let mut pos = 0usize;
    while pos < data.len() {
        let (hdr, skipped) = read_next_header(data, pos)?;
        let hp = pos + skipped;
        let total = hdr.ck_size as usize + 8;
        if total < 32 || hp + total > data.len() {
            return None;
        }
        let index = hdr.block_index() - initial_index;
        if hdr.block_samples != 0
            && hdr.flags & INITIAL_BLOCK != 0
            && index <= sample
            && sample < index + hdr.block_samples as i64
        {
            return Some((hdr, hp));
        }
        pos = hp + total;
    }
    None
}

/// `seek_eof_information()` (MD5 part): walk every block's metadata for a
/// 16-byte `ID_MD5_CHECKSUM` (or `ID_ALT_MD5_CHECKSUM` with `OPEN_ALT_TYPES`).
/// C scans only near EOF on demand; scanning the whole in-memory slice at
/// open finds the same stored sum. Last one wins, as in `process_metadata`.
fn scan_md5(data: &[u8], alt_types: bool) -> Option<[u8; 16]> {
    let mut pos = 0usize;
    let mut found = None;
    while pos < data.len() {
        let Some((hdr, skipped)) = read_next_header(data, pos) else {
            break;
        };
        let hp = pos + skipped;
        let total = hdr.ck_size as usize + 8;
        if total < 32 || hp + total > data.len() {
            break;
        }
        let block = &data[hp..hp + total];
        let mut p = 32usize;
        while let Some(md) = read_metadata_buff(block, hdr.ck_size, &mut p) {
            if (md.id == ID_MD5_CHECKSUM || (alt_types && md.id == ID_ALT_MD5_CHECKSUM))
                && md.data.len() == 16
            {
                let mut sum = [0u8; 16];
                sum.copy_from_slice(md.data);
                found = Some(sum);
            }
        }
        pos = hp + total;
    }
    found
}

/// Collect wrapper payloads of the given kinds in file order. C captures
/// the RIFF header during open (the header scan here, like `scan_md5`,
/// walks the whole in-memory slice) and the trailer only after decoding
/// to the block carrying it (see `read_wrapper_data` in `stream.rs`) or
/// via `WavpackSeekTrailingWrapper`. ALT ids need `OPEN_ALT_TYPES`, and
/// nothing is collected without `OPEN_WRAPPER`. The header scan applies
/// C's `wrapper_bytes < MAX_WRAPPER_BYTES` pre-append check; the trailer
/// scan (the `seek_eof_information` path) appends unconditionally, as
/// in C.
fn scan_wrapper_headers(data: &[u8], open_flags: u32) -> Vec<u8> {
    scan_wrapper_kinds(data, open_flags, true)
}

fn scan_wrapper_trailers(data: &[u8], open_flags: u32) -> Vec<u8> {
    scan_wrapper_kinds(data, open_flags, false)
}

fn scan_wrapper_kinds(data: &[u8], open_flags: u32, headers: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if open_flags & OPEN_WRAPPER == 0 {
        return out;
    }
    let alt_types = open_flags & OPEN_ALT_TYPES != 0;
    let (plain_id, alt_id) = if headers {
        (ID_RIFF_HEADER, ID_ALT_HEADER)
    } else {
        (ID_RIFF_TRAILER, ID_ALT_TRAILER)
    };
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((hdr, skipped)) = read_next_header(data, pos) else {
            break;
        };
        let hp = pos + skipped;
        let total = hdr.ck_size as usize + 8;
        if total < 32 || hp + total > data.len() {
            break;
        }
        let block = &data[hp..hp + total];
        let mut p = 32usize;
        while let Some(md) = read_metadata_buff(block, hdr.ck_size, &mut p) {
            let is_wrapper =
                md.id == plain_id || (alt_types && md.id == alt_id);
            if is_wrapper && !md.data.is_empty() {
                if headers && out.len() >= MAX_WRAPPER_BYTES {
                    continue;
                }
                out.extend(md.data);
            }
        }
        pos = hp + total;
    }
    out
}

fn unpack_stream(ctx: &mut Context, s: &mut Stream, buf: &mut [i32], samcnt: u32) {
    if s.wphdr.flags & DSD_FLAG != 0 {
        unpack_dsd_samples(ctx, s, buf, samcnt);
    } else {
        unpack_samples(ctx, s, buf, samcnt);
    }
}

fn unpack_samples_interleave(
    ctx: &mut Context,
    s: &mut Stream,
    outbuf: &mut [i32],
    offset: usize,
    tmp: &mut [i32],
    samcnt: u32,
    num_channels: usize,
) {
    let stream_channels = if s.wphdr.flags & MONO_FLAG != 0 { 1 } else { 2 };

    if num_channels == stream_channels {
        unpack_stream(ctx, s, outbuf, samcnt);
        return;
    }

    unpack_stream(ctx, s, tmp, samcnt);

    if s.wphdr.flags & MONO_FLAG != 0 {
        for i in 0..samcnt as usize {
            outbuf[offset + i * num_channels] = tmp[i];
        }
    } else if offset == num_channels - 1 {
        for i in 0..samcnt as usize {
            outbuf[offset + i * num_channels] = tmp[i * 2];
        }
    } else {
        for i in 0..samcnt as usize {
            outbuf[offset + i * num_channels] = tmp[i * 2];
            outbuf[offset + i * num_channels + 1] = tmp[i * 2 + 1];
        }
    }
}

impl<'a> WavpackFile<'a> {
    /// Open with the flags the LYNX SHARE C++ wrapper uses
    /// (`OPEN_NORMALIZE | OPEN_2CH_MAX`).
    pub fn open(data: &'a [u8]) -> Result<Self, String> {
        Self::open_with_flags(data, OPEN_NORMALIZE | OPEN_2CH_MAX)
    }

    /// Open with explicit `OPEN_*` flags (mirrors `WavpackOpenFileInputEx64`).
    pub fn open_with_flags(data: &'a [u8], flags: u32) -> Result<Self, String> {
        Self::open_inner(data, flags, &[])
    }

    /// Open a hybrid-lossless `.wv` together with its `.wvc` correction file
    /// (mirrors `WavpackOpenFileInputEx64` with `OPEN_WVC`), using the flags
    /// the LYNX SHARE wrapper uses. Without a correction file a hybrid file
    /// decodes lossy, exactly as in C.
    pub fn open_with_correction(data: &'a [u8], correction: &'a [u8]) -> Result<Self, String> {
        Self::open_inner(data, OPEN_NORMALIZE | OPEN_2CH_MAX, correction)
    }

    /// Open with explicit `OPEN_*` flags and an optional correction file.
    /// DSD files require `OPEN_DSD_NATIVE` or `OPEN_DSD_AS_PCM` in `flags`.
    pub fn open_with_flags_and_correction(
        data: &'a [u8],
        flags: u32,
        correction: &'a [u8],
    ) -> Result<Self, String> {
        Self::open_inner(data, flags, correction)
    }

    fn open_inner(data: &'a [u8], flags: u32, correction: &'a [u8]) -> Result<Self, String> {
        if data.is_empty() {
            return Err("can't read all of WavPack file!".into());
        }

        let mut file = WavpackFile {
            data,
            pos: 0,
            ctx: Context::default(),
            streams: vec![Stream::default()],
            corr: correction,
            corr_pos: 0,
            decimation: None,
            tag: LoadedTag::default(),
            close_callback: None,
        };
        file.ctx.open_flags = flags;

        let first_byte = data[0];
        if first_byte == b'R' {
            return Err(
                "this legacy WavPack file is deprecated, use version 4.80.0 to transcode".into(),
            );
        }

        let mut num_blocks = 0;
        loop {
            if file.streams[0].wphdr.block_samples != 0 {
                break;
            }

            let start = file.pos;
            let Some((mut hdr, skipped)) = read_next_header(data, start) else {
                return Err("not compatible with this version of WavPack file!".into());
            };

            if hdr.block_samples == 0 {
                if num_blocks > 16 {
                    return Err("not compatible with this version of WavPack file!".into());
                }
                num_blocks += 1;
            }

            let hp = start + skipped;
            let total = hdr.ck_size as usize + 8;

            if hdr.ck_size < 24 || hp + total > data.len() {
                return Err("can't read all of WavPack file!".into());
            }

            let block = data[hp..hp + total].to_vec();
            file.pos = hp + total;

            file.streams[0].wphdr = hdr;
            file.streams[0].blockbuff = block;

            if !verify_single_block(&file.streams[0].blockbuff, &hdr, true) {
                file.streams[0].wphdr.block_samples = 0;
                file.streams[0].blockbuff.clear();
                file.ctx.crc_errors += 1;
                continue;
            }

            file.streams[0].init_done = false;

            if hdr.block_samples != 0 {
                if file.ctx.open_flags & OPEN_STREAMING != 0 {
                    hdr.set_block_index(0);
                } else if file.ctx.total_samples == -1 {
                    if hdr.block_index() != 0 || hdr.total_samples() == -1 {
                        file.ctx.initial_index = hdr.block_index();
                        hdr.set_block_index(0);

                        if let Some(final_index) = scan_final_index(data) {
                            file.ctx.total_samples = final_index - file.ctx.initial_index;
                        }
                    } else {
                        file.ctx.total_samples = hdr.total_samples();
                    }
                }
            } else if file.ctx.total_samples == -1
                && hdr.block_index() == 0
                && hdr.total_samples() != 0
            {
                file.ctx.total_samples = hdr.total_samples();
            }

            file.streams[0].wphdr = hdr;

            if !file.corr.is_empty()
                && hdr.block_samples != 0
                && hdr.flags & HYBRID_FLAG != 0
            {
                file.ctx.wvc_flag = true;
            }
            if file.ctx.wvc_flag && !file.read_wvc_block(0) {
                return Err("not compatible with this version of correction file!".into());
            }

            if !unpack_init(&mut file.ctx, &mut file.streams[0]) {
                return Err(if !file.ctx.error_message.is_empty() {
                    file.ctx.error_message.clone()
                } else {
                    "not compatible with this version of WavPack file!".into()
                });
            }

            if file.streams[0].wphdr.block_samples == 0 {
                file.streams[0].blockbuff.clear();
            }

            file.streams[0].init_done = true;
        }

        let flags = file.streams[0].wphdr.flags;
        file.ctx.config_flags &= !0xff;
        file.ctx.config_flags |= flags & 0xff;

        if file.ctx.num_channels == 0 {
            file.ctx.num_channels = if flags & MONO_FLAG != 0 { 1 } else { 2 };
            file.ctx.channel_mask = 5 - file.ctx.num_channels as u32;
        }

        if file.ctx.open_flags & OPEN_2CH_MAX != 0 && flags & FINAL_BLOCK == 0 {
            file.ctx.reduced_channels = if flags & MONO_FLAG != 0 { 1 } else { 2 };
        }

        if flags & DSD_FLAG != 0 {
            if file.ctx.open_flags & OPEN_DSD_NATIVE != 0 {
                file.ctx.bytes_per_sample = 1;
                file.ctx.bits_per_sample = 8;
            } else if file.ctx.open_flags & OPEN_DSD_AS_PCM != 0 {
                let chans = if file.ctx.reduced_channels != 0 {
                    file.ctx.reduced_channels
                } else {
                    file.ctx.num_channels
                };
                file.decimation = Some(DecimationContext::new(chans.max(1) as usize));
                file.ctx.bytes_per_sample = 3;
                file.ctx.bits_per_sample = 24;
            } else {
                return Err("not configured to handle DSD WavPack files!".into());
            }
        } else {
            file.ctx.bytes_per_sample = ((flags & 3) + 1) as i32;
            file.ctx.float_norm_exp = file.streams[0].float_norm_exp as i32;
            file.ctx.bits_per_sample =
                file.ctx.bytes_per_sample * 8 - ((flags >> 13) & 0x1f) as i32;
        }

        if file.ctx.sample_rate == 0 {
            if file.streams[0].wphdr.block_samples == 0 || (flags & SRATE_MASK) == SRATE_MASK {
                file.ctx.sample_rate = 44100;
            } else {
                file.ctx.sample_rate = header_sample_rate(flags);
            }
        }

        // `load_tag()` runs at open only with OPEN_TAGS/OPEN_EDIT_TAGS (C).
        if file.ctx.open_flags & (OPEN_TAGS | OPEN_EDIT_TAGS) != 0 {
            if let Some(tag) = load_tag(data) {
                file.tag = tag;
            }
            if file.ctx.open_flags & OPEN_EDIT_TAGS != 0 && !file.tag.editable_tag() {
                return Err("can't edit tags located at the beginning of files!".into());
            }
        }

        file.ctx.wrapper_data = scan_wrapper_headers(data, file.ctx.open_flags);

        if let Some(sum) = scan_md5(data, file.ctx.open_flags & OPEN_ALT_TYPES != 0) {
            file.ctx.md5_checksum = sum;
            file.ctx.md5_read = true;
            file.ctx.config_flags |= CONFIG_MD5_CHECKSUM;
        }

        Ok(file)
    }

    pub fn num_channels(&self) -> i32 {
        self.ctx.num_channels
    }

    pub fn sample_rate(&self) -> u32 {
        effective_sample_rate(&self.ctx)
    }

    pub fn bits_per_sample(&self) -> i32 {
        self.ctx.bits_per_sample
    }

    pub fn bytes_per_sample(&self) -> i32 {
        self.ctx.bytes_per_sample
    }

    pub fn total_samples(&self) -> i64 {
        self.ctx.total_samples
    }

    pub fn is_float(&self) -> bool {
        self.mode() & 0x8 != 0
    }

    fn stream0_version(&self) -> Option<u16> {
        self.streams.first().map(|s| s.wphdr.version)
    }

    pub fn is_dsd(&self) -> bool {
        self.streams.first().map(|s| s.wphdr.flags & DSD_FLAG != 0).unwrap_or(false)
    }

    /// `WavpackGetNativeSampleRate()`: for DSD this is the 1-bit rate
    /// (`sample_rate() * 8`); for PCM it equals `sample_rate()`.
    pub fn native_sample_rate(&self) -> u32 {
        let rate = effective_sample_rate(&self.ctx);
        if self.ctx.dsd_multiplier != 0 {
            rate.saturating_mul(8)
        } else {
            rate
        }
    }

    pub fn mode(&self) -> i32 {
        // `WavpackGetMode` tag bits (MODE_VALID_TAG / MODE_APETAG).
        use crate::config::{MODE_APETAG, MODE_VALID_TAG};
        let mut mode = self.ctx.mode(self.stream0_version());
        match self.tag.valid_tag() {
            b'A' => mode |= MODE_VALID_TAG | MODE_APETAG,
            b'T' => mode |= MODE_VALID_TAG,
            _ => {}
        }
        mode
    }

    /// The tag loaded at open (`OPEN_TAGS`/`OPEN_EDIT_TAGS` only), mirroring
    /// `M_Tag`; empty when tags were not requested or none is present.
    pub fn tag(&self) -> &LoadedTag<'a> {
        &self.tag
    }

    /// `valid_tag()`: `b'A'` for APEv2, `b'T'` for ID3v1, 0 for none.
    pub fn valid_tag(&self) -> u8 {
        self.tag.valid_tag()
    }

    /// `editable_tag()`: false only for a tag found at the start of file.
    pub fn editable_tag(&self) -> bool {
        self.tag.editable_tag()
    }

    /// `WavpackGetNumTagItems` / `WavpackGetNumBinaryTagItems` (slice
    /// semantics, see `LoadedTag::num_tag_items`).
    pub fn num_tag_items(&self, binary: bool) -> usize {
        self.tag.num_tag_items(binary)
    }

    /// `WavpackGetTagItem` / `WavpackGetBinaryTagItem` (slice semantics).
    pub fn get_tag_item(&self, key: &[u8], binary: bool) -> Option<&'a [u8]> {
        self.tag.get_tag_item(key, binary)
    }

    /// `WavpackGetTagItemIndexed` / `WavpackGetBinaryTagItemIndexed`
    /// (slice semantics).
    pub fn get_tag_item_indexed(&self, index: usize, binary: bool) -> Option<crate::tags::ApeItem<'a>> {
        self.tag.get_tag_item_indexed(index, binary)
    }

    pub fn num_errors(&self) -> u32 {
        self.ctx.crc_errors
    }

    /// `WavpackGetSampleIndex64()`: current position, or -1 if unknown.
    pub fn sample_index(&self) -> i64 {
        self.streams
            .first()
            .map(|s| s.sample_index)
            .unwrap_or(-1)
    }

    /// `WavpackGetMD5Sum()`: the stored 16-byte MD5 checksum of the decoded
    /// audio, or `None` when the file carries none. C reads it lazily (after
    /// the last sample, or via an EOF seek); here it is available at open.
    pub fn md5_sum(&self) -> Option<[u8; 16]> {
        if self.ctx.md5_read {
            Some(self.ctx.md5_checksum)
        } else {
            None
        }
    }

    /// `WavpackGetWrapperData()`: wrapper bytes collected so far: the
    /// header part (available at open) followed by any trailer part
    /// captured by decoding into the trailing block or by
    /// [`Self::seek_trailing_wrapper`]. Empty unless `OPEN_WRAPPER` was
    /// passed (and after `free_wrapper`).
    pub fn wrapper_data(&self) -> &[u8] {
        &self.ctx.wrapper_data
    }

    /// `WavpackGetWrapperBytes()`.
    pub fn wrapper_bytes(&self) -> u32 {
        self.ctx.wrapper_data.len() as u32
    }

    /// `WavpackFreeWrapper()`: drop all captured wrapper data.
    pub fn free_wrapper(&mut self) {
        self.ctx.wrapper_data.clear();
    }

    /// `install_close_callback()` (`common_utils.c`): install a callback
    /// run when the file is closed (explicitly via [`Self::close`] or on
    /// drop), usually to dump statistics accumulated during decoding.
    /// Passing `None` clears a previously installed callback.
    pub fn install_close_callback(&mut self, callback: Option<fn(&mut Self)>) {
        self.close_callback = callback;
    }

    /// `WavpackCloseFile()` (`common_utils.c`), adapted to safe Rust:
    /// run the close callback (once), free the streams, the wrapper
    /// data (`WavpackFreeWrapper`), the APE tag data (`free_tag`), the
    /// channel identities/reordering and the DSD decimation context
    /// (`decimate_dsd_destroy`). C frees the whole context and returns
    /// NULL; here the Rust object remains but is emptied and must not
    /// be used for decoding afterwards (`unpack_samples` returns 0).
    /// Idempotent; also run on drop.
    pub fn close(&mut self) {
        if let Some(callback) = self.close_callback.take() {
            callback(self);
        }
        self.free_streams();
        if let Some(s0) = self.streams.first_mut() {
            s0.wphdr.block_samples = 0;
            s0.wphdr.ck_size = 24;
        }
        self.pos = self.data.len();
        self.free_wrapper();
        self.tag.free_tag();
        self.ctx.channel_identities = None;
        self.ctx.channel_reordering.clear();
        self.decimation = None;
    }

    /// `WavpackSeekTrailingWrapper()` (`open_utils.c`): force the EOF
    /// scan (`seek_eof_information` with `get_wrapper`) so any trailing
    /// wrapper is appended to the wrapper buffer now, without decoding
    /// to the end of the file. Like C, this is a no-op without
    /// `OPEN_WRAPPER`; the in-memory slice is always seekable and legacy
    /// (pre-4.0) files never open here, so C's `can_seek`/`stream3`
    /// conditions always hold. The scan appends trailer payloads
    /// unconditionally (no deduplication, no size cap), as in C, and
    /// leaves the decode position untouched.
    pub fn seek_trailing_wrapper(&mut self) {
        if self.ctx.open_flags & OPEN_WRAPPER != 0 {
            let trailers = scan_wrapper_trailers(self.data, self.ctx.open_flags);
            self.ctx.wrapper_data.extend(trailers);
        }
    }

    /// `WavpackGetProgress()`: 0.0 at the start, 1.0 at the end, -1.0 when
    /// the total sample count is unknown.
    pub fn progress(&self) -> f64 {
        if self.ctx.total_samples != -1 && self.ctx.total_samples != 0 {
            self.sample_index() as f64 / self.ctx.total_samples as f64
        } else {
            -1.0
        }
    }

    /// `WavpackGetChannelMask()`: standard Microsoft channel mask, 0 when
    /// the file carries no speaker assignment.
    pub fn channel_mask(&self) -> i32 {
        self.ctx.channel_mask as i32
    }

    /// `WavpackGetReducedChannels()`: channels actually decoded (honours
    /// `OPEN_2CH_MAX`), which may differ from `num_channels()`.
    pub fn reduced_channels(&self) -> i32 {
        if self.ctx.reduced_channels != 0 {
            self.ctx.reduced_channels
        } else {
            self.ctx.num_channels
        }
    }

    /// `WavpackGetFloatNormExp()`: 127 means +/-1.0 range; with
    /// `OPEN_NORMALIZE` the normalized value is returned, as in C.
    pub fn float_norm_exp(&self) -> i32 {
        if self.ctx.open_flags & OPEN_NORMALIZE != 0 {
            127 + self.ctx.norm_offset
        } else {
            self.ctx.float_norm_exp
        }
    }

    /// `WavpackGetVersion()`: major WavPack version that created the file.
    pub fn version(&self) -> i32 {
        if self.ctx.version_five { 5 } else { 4 }
    }

    /// `WavpackGetFileFormat()`: format byte from the new-config block, 0
    /// (`WP_FORMAT_WAV`) for files that carry none.
    pub fn file_format(&self) -> u8 {
        self.ctx.file_format
    }

    /// `WavpackGetFileExtension()`: stored `ID_ALT_EXTENSION` (alphanumeric
    /// bytes only, < 8 bytes), or `"wav"` when none is stored.
    pub fn file_extension(&self) -> &str {
        if self.ctx.file_extension.is_empty() {
            "wav"
        } else {
            &self.ctx.file_extension
        }
    }

    /// `WavpackGetQualifyMode()`: low 8 bits of the qualify mode.
    pub fn qualify_mode(&self) -> i32 {
        self.ctx.qmode & 0xff
    }

    /// `WavpackGetErrorMessage()`: last error generated while decoding.
    pub fn error_message(&self) -> &str {
        &self.ctx.error_message
    }

    /// `WavpackLossyBlocks()`: any uncorrected lossy blocks read so far.
    pub fn lossy_blocks(&self) -> bool {
        self.ctx.lossy_blocks
    }

    /// `WavpackGetNumSamples()`: 32-bit truncation of `total_samples()`
    /// (`u32::MAX` when the total is unknown, as in C).
    pub fn num_samples(&self) -> u32 {
        self.total_samples() as u32
    }

    /// `WavpackGetNumSamplesInFrame()`: samples in the current block
    /// (`streams[0].wphdr.block_samples`), 0 when no block is loaded.
    /// No in-repo call site exists; the semantics are forced by the name
    /// and the single candidate field, the same one `instant_bitrate`
    /// uses for the current block.
    pub fn num_samples_in_frame(&self) -> u32 {
        self.streams.first().map(|s| s.wphdr.block_samples).unwrap_or(0)
    }

    /// The decode-side `WavpackConfig` snapshot, filled as in
    /// `open_utils.c` at open: header/config flags, channel count and
    /// mask, bytes/bits per sample, stored float norm exponent, raw
    /// (non-DSD-multiplied) sample rate, xmode, qmode and MD5 state.
    /// Encode-only fields stay zero, as in C.
    pub fn config(&self) -> crate::config::WavpackConfig {
        crate::config::WavpackConfig {
            bits_per_sample: self.ctx.bits_per_sample,
            bytes_per_sample: self.ctx.bytes_per_sample,
            qmode: self.ctx.qmode,
            flags: self.ctx.config_flags,
            xmode: self.ctx.xmode as i32,
            num_channels: self.ctx.num_channels,
            float_norm_exp: self.ctx.float_norm_exp,
            sample_rate: self.ctx.sample_rate as i32,
            channel_mask: self.ctx.channel_mask as i32,
            md5_checksum: self.ctx.md5_checksum,
            md5_read: if self.ctx.md5_read { 1 } else { 0 },
            ..Default::default()
        }
    }

    /// `WavpackGetSampleIndex()`: 32-bit truncation of `sample_index()`.
    pub fn sample_index32(&self) -> u32 {
        self.sample_index() as u32
    }

    /// `WavpackGetFileSize64()`: `.wv` plus `.wvc` byte lengths.
    pub fn file_size64(&self) -> i64 {
        (self.data.len() + self.corr.len()) as i64
    }

    /// `WavpackGetFileSize()`: 32-bit truncation of `file_size64()`.
    pub fn file_size(&self) -> u32 {
        self.file_size64() as u32
    }

    /// `WavpackGetRatio()`: compressed/uncompressed size ratio, 0.0 when
    /// it cannot be determined.
    pub fn ratio(&self) -> f64 {
        if self.ctx.total_samples != -1 && !self.data.is_empty() {
            let output_size = self.ctx.total_samples as f64
                * self.ctx.num_channels as f64
                * self.ctx.bytes_per_sample as f64;
            let input_size = (self.data.len() + self.corr.len()) as f64;
            if output_size >= 1.0 && input_size >= 1.0 {
                return input_size / output_size;
            }
        }
        0.0
    }

    /// `WavpackGetAverageBitrate(count_wvc)`: bits per second over the
    /// whole file, 0.0 when undeterminable.
    pub fn average_bitrate(&self, count_wvc: bool) -> f64 {
        let rate = self.sample_rate();
        if self.ctx.total_samples != -1 && !self.data.is_empty() && rate != 0 {
            let output_time = self.ctx.total_samples as f64 / rate as f64;
            let input_size =
                self.data.len() as f64 + if count_wvc { self.corr.len() as f64 } else { 0.0 };
            if output_time >= 0.1 && input_size >= 1.0 {
                return input_size * 8.0 / output_time;
            }
        }
        0.0
    }

    /// `WavpackGetInstantBitrate()`: bitrate of the current block from the
    /// loaded block buffers (`ckSize` fields), 0.0 when undeterminable.
    pub fn instant_bitrate(&self) -> f64 {
        let rate = self.sample_rate();
        let Some(s0) = self.streams.first() else {
            return 0.0;
        };
        if s0.wphdr.block_samples == 0 || rate == 0 {
            return 0.0;
        }
        let output_time = s0.wphdr.block_samples as f64 / rate as f64;
        let mut input_size = 0.0f64;
        for s in &self.streams {
            if s.blockbuff.len() >= 8 {
                input_size +=
                    u32::from_le_bytes([s.blockbuff[4], s.blockbuff[5], s.blockbuff[6], s.blockbuff[7]])
                        as f64;
            }
            if let Some(b2) = &s.block2buff {
                if b2.len() >= 8 {
                    input_size +=
                        u32::from_le_bytes([b2[4], b2[5], b2[6], b2[7]]) as f64;
                }
            }
        }
        if output_time > 0.0 && input_size >= 1.0 {
            input_size * 8.0 / output_time
        } else {
            0.0
        }
    }

    /// `WavpackGetChannelLayout(reorder)`: CAF channel layout tag; copies
    /// the stored reordering string into `reorder` (truncated to the slice
    /// and the stored string, unlike C's unchecked `memcpy`). Returns the
    /// layout word, whose low byte is the layout channel count.
    pub fn channel_layout(&self, reorder: &mut [u8]) -> u32 {
        let n = (self.ctx.channel_layout & 0xff) as usize;
        if n != 0 && !self.ctx.channel_reordering.is_empty() {
            let copy = n.min(reorder.len()).min(self.ctx.channel_reordering.len());
            reorder[..copy].copy_from_slice(&self.ctx.channel_reordering[..copy]);
        }
        self.ctx.channel_layout
    }

    /// `WavpackGetChannelIdentities()`: identities of all channels
    /// (Microsoft channels 1-18 from the mask first, then stored
    /// non-Microsoft identities, 0xFF for unknown), NUL-terminated as in C,
    /// so the result has `num_channels() + 1` bytes.
    pub fn channel_identities(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut num_channels = self.ctx.num_channels;
        let mut index: u32 = 1;
        let mut channel_mask = self.ctx.channel_mask;
        let src = self.ctx.channel_identities.as_deref().unwrap_or(&[]);
        let mut src_pos = 0usize;
        while num_channels > 0 {
            num_channels -= 1;
            if channel_mask != 0 {
                while channel_mask & 1 == 0 {
                    channel_mask >>= 1;
                    index += 1;
                }
                out.push(index as u8);
                index += 1;
                channel_mask >>= 1;
            } else if src_pos < src.len() && src[src_pos] != 0 {
                out.push(src[src_pos]);
                src_pos += 1;
            } else {
                out.push(0xff);
            }
        }
        out.push(0);
        out
    }

    /// `read_wvc_block()`: fetch the correction block matching stream
    /// `stream_index`'s current `.wv` block. Returns `false` only on a
    /// serious error (no more correction data / truncated block); a mere
    /// mismatch leaves `block2buff` empty so decoding falls back to lossy.
    fn read_wvc_block(&mut self, stream_index: usize) -> bool {
        loop {
            let start = self.corr_pos;
            let Some((mut hdr, skipped)) = read_next_header(self.corr, start) else {
                if let Some(s) = self.streams.get_mut(stream_index) {
                    s.wvc_skip = true;
                }
                self.ctx.crc_errors += 1;
                return false;
            };
            let hp = start + skipped;
            let orig_hdr = hdr;
            if self.ctx.open_flags & OPEN_STREAMING != 0 {
                hdr.set_block_index(0);
                if let Some(s) = self.streams.get_mut(stream_index) {
                    s.sample_index = 0;
                }
            } else {
                hdr.set_block_index(hdr.block_index() - self.ctx.initial_index);
            }

            let wv_hdr = match self.streams.get(stream_index) {
                Some(s) => s.wphdr,
                None => return false,
            };
            let compare = match_wvc_header(&wv_hdr, &hdr);
            if compare == 0 {
                let total = hdr.ck_size as usize + 8;
                if hdr.ck_size < 24 || hp + total > self.corr.len() {
                    if let Some(s) = self.streams.get_mut(stream_index) {
                        s.block2buff = None;
                        s.wvc_skip = true;
                    }
                    self.ctx.crc_errors += 1;
                    return false;
                }
                let block = self.corr[hp..hp + total].to_vec();
                self.corr_pos = hp + total;
                if !verify_single_block(&block, &orig_hdr, true) {
                    if let Some(s) = self.streams.get_mut(stream_index) {
                        s.block2buff = None;
                        s.wvc_skip = true;
                    }
                    self.ctx.crc_errors += 1;
                    return true;
                }
                if let Some(s) = self.streams.get_mut(stream_index) {
                    s.block2buff = Some(block);
                    s.wvc_skip = false;
                    s.wphdr = hdr;
                }
                return true;
            } else if compare < 0 {
                // Correction block is ahead of this .wv block: rewind so the
                // same header is found for the next .wv block.
                self.corr_pos = hp;
                if let Some(s) = self.streams.get_mut(stream_index) {
                    s.wvc_skip = true;
                }
                self.ctx.crc_errors += 1;
                return true;
            }
            // compare > 0: correction block is behind; skip it and retry.
            self.corr_pos = hp + 32;
        }
    }

    fn free_streams(&mut self) {
        for s in &mut self.streams {
            s.blockbuff.clear();
            s.block2buff = None;
        }
        self.streams.truncate(1);
    }

    /// `WavpackSeekSample()`.
    pub fn seek_sample(&mut self, sample: u32) -> bool {
        self.seek_sample64(sample as i64)
    }

    /// `WavpackSeekSample64()` from `unpack_seek.c`: position the decoder at
    /// `sample` so the next `unpack_samples` returns that frame. Returns
    /// `false` for unknown totals, out-of-range targets and streaming mode.
    /// Unlike C, a failed seek leaves the decoder usable at its old position.
    pub fn seek_sample64(&mut self, mut sample: i64) -> bool {
        if self.ctx.total_samples == -1
            || sample < 0
            || sample >= self.ctx.total_samples
            || self.ctx.open_flags & OPEN_STREAMING != 0
        {
            return false;
        }

        // DSD-as-PCM: the decimation filter needs warm-up context, so seek
        // 16 samples early, reset it there and decode the gap away below.
        let mut samples_to_decode = 0u32;
        if self.decimation.is_some() {
            if sample < 16 {
                samples_to_decode = sample as u32;
                sample = 0;
            } else {
                samples_to_decode = 16;
                sample -= 16;
            }
        }

        let contains = {
            let s = &self.streams[0];
            // An emptied blockbuff (streams freed while probing past EOF)
            // cannot be re-inited in place; reload the block instead.
            !s.blockbuff.is_empty()
                && s.wphdr.block_samples != 0
                && s.wphdr.flags & INITIAL_BLOCK != 0
                && sample >= s.wphdr.block_index()
                && sample < s.wphdr.block_index() + s.wphdr.block_samples as i64
        };

        if !contains {
            let Some((mut hdr, hp)) =
                find_block_containing(self.data, sample, self.ctx.initial_index)
            else {
                return false;
            };
            let total = hdr.ck_size as usize + 8;
            if hdr.ck_size & 1 != 0
                || hdr.ck_size < 24
                || hdr.ck_size >= 1024 * 1024
                || total < 32
                || hp + total > self.data.len()
            {
                return false;
            }
            let verify = self.ctx.open_flags & OPEN_NO_CHECKSUM == 0;
            self.free_streams();
            let block = self.data[hp..hp + total].to_vec();
            self.pos = hp + total;
            let ok = verify_single_block(&block, &hdr, verify);
            self.streams[0].wphdr = hdr;
            self.streams[0].blockbuff = block;
            if !ok {
                // C renders corrupt blocks harmless and continues; a seek
                // into such a block cannot decode, so report failure.
                self.streams[0].wphdr.ck_size = 24;
                self.streams[0].wphdr.block_samples = 0;
                return false;
            }
            hdr.set_block_index(hdr.block_index() - self.ctx.initial_index);
            self.streams[0].wphdr = hdr;
            self.streams[0].init_done = false;

            if self.ctx.wvc_flag {
                self.corr_pos = match find_block_containing(
                    self.corr,
                    sample,
                    self.ctx.initial_index,
                ) {
                    Some((_, chp)) => chp,
                    None => self.corr.len(),
                };
                if !self.read_wvc_block(0) {
                    return false;
                }
            }

            {
                let ctx = &mut self.ctx;
                let s = &mut self.streams[0];
                if !unpack_init(ctx, s) {
                    return false;
                }
                s.init_done = true;
            }
        }

        // Backward seek inside the loaded block: re-init every stream, as C.
        if sample < self.streams[0].sample_index {
            for i in 0..self.streams.len() {
                let ctx = &mut self.ctx;
                let s = &mut self.streams[i];
                if !unpack_init(ctx, s) {
                    return false;
                }
                s.init_done = true;
            }
        }

        let skip = sample - self.streams[0].sample_index;
        if skip < 0 || skip > 131072 {
            return false;
        }

        let out_channels = if self.ctx.reduced_channels != 0 {
            self.ctx.reduced_channels
        } else {
            self.ctx.num_channels
        }
        .max(1) as usize;

        if skip > 0 {
            let mut scratch = vec![0i32; skip as usize * out_channels];
            if self.unpack_samples(&mut scratch, skip as u32) as i64 != skip {
                return false;
            }
        }

        if let Some(dec) = self.decimation.as_mut() {
            dec.decimate_dsd_reset();
        }
        if samples_to_decode > 0 {
            let mut scratch = vec![0i32; samples_to_decode as usize * out_channels];
            self.unpack_samples(&mut scratch, samples_to_decode);
        }

        true
    }

    /// `WavpackUnpackSamples()`: decode up to `samples` frames, interleaved.
    /// Returns the number of complete frames decoded. The buffer must hold at
    /// least `samples * channels` integers (or `samples * reduced_channels`).
    pub fn unpack_samples(&mut self, buffer: &mut [i32], mut samples: u32) -> u32 {
        let num_channels = self.ctx.num_channels;
        let out_channels = if self.ctx.reduced_channels != 0 {
            self.ctx.reduced_channels
        } else {
            num_channels
        };

        let zero_len = (out_channels.max(0) as usize)
            .saturating_mul(samples as usize)
            .min(buffer.len());
        for x in buffer.iter_mut().take(zero_len) {
            *x = 0;
        }

        let mut samples_unpacked = 0u32;
        let mut bptr = 0usize;
        let mut file_done = false;

        while samples > 0 {
            // Ensure the current block is a fresh initial block with samples left.
            let need_new = {
                let wps = &self.streams[0];
                wps.wphdr.block_samples == 0
                    || wps.wphdr.flags & INITIAL_BLOCK == 0
                    || wps.sample_index
                        >= wps.wphdr.block_index() + wps.wphdr.block_samples as i64
            };

            if need_new {
                // C stops reading blocks once the wrapper buffer is full
                // (`wrapper_bytes >= MAX_WRAPPER_BYTES`).
                if self.ctx.wrapper_data.len() >= MAX_WRAPPER_BYTES {
                    break;
                }

                self.free_streams();

                let start = self.pos;
                let Some((mut hdr, skipped)) = read_next_header(self.data, start) else {
                    break;
                };

                let hp = start + skipped;
                let total = hdr.ck_size as usize + 8;

                if hdr.ck_size < 24 || hp + total > self.data.len() {
                    let s = &mut self.streams[0];
                    s.wphdr.block_samples = 0;
                    s.wphdr.ck_size = 24;
                    break;
                }

                let block = self.data[hp..hp + total].to_vec();
                self.pos = hp + total;
                self.streams[0].wphdr = hdr;
                self.streams[0].blockbuff = block;

                if !verify_single_block(&self.streams[0].blockbuff, &hdr, true) {
                    let s = &mut self.streams[0];
                    s.wphdr.ck_size = 24;
                    s.wphdr.block_samples = 0;
                } else {
                    if self.ctx.open_flags & OPEN_STREAMING != 0 {
                        hdr.set_block_index(0);
                        self.streams[0].sample_index = 0;
                    } else {
                        hdr.set_block_index(hdr.block_index() - self.ctx.initial_index);
                    }

                    self.streams[0].wphdr = hdr;
                    self.streams[0].init_done = false;

                    if self.ctx.wvc_flag && hdr.block_samples != 0 {
                        self.read_wvc_block(0);
                    }

                    if self.ctx.reduced_channels == 0
                        && hdr.block_samples != 0
                        && self.streams[0].sample_index != hdr.block_index()
                    {
                        self.ctx.crc_errors += 1;
                    }

                    if hdr.block_samples == 0 {
                        let ctx = &mut self.ctx;
                        let s = &mut self.streams[0];
                        if !unpack_init(ctx, s) {
                            ctx.crc_errors += 1;
                        }
                        s.init_done = true;
                    }
                }
            }

            {
                let wps = &self.streams[0];
                if wps.wphdr.block_samples == 0
                    || wps.wphdr.flags & INITIAL_BLOCK == 0
                    || wps.sample_index
                        >= wps.wphdr.block_index() + wps.wphdr.block_samples as i64
                {
                    continue;
                }
            }

            // Discontinuity: fill the gap with silence, unless it is absurd.
            if self.streams[0].sample_index < self.streams[0].wphdr.block_index() {
                let zvalue = if self.streams[0].wphdr.flags & DSD_FLAG != 0 {
                    0x55
                } else {
                    0
                };
                let diff = self.streams[0].wphdr.block_index() - self.streams[0].sample_index;
                let mut samples_to_unpack = diff as u32;

                if samples_to_unpack == 0 || samples_to_unpack > 262144 {
                    self.ctx.error_message = "discontinuity found, aborting file!".into();
                    self.streams[0].wphdr.block_samples = 0;
                    self.streams[0].wphdr.ck_size = 24;
                    break;
                }

                if samples_to_unpack > samples {
                    samples_to_unpack = samples;
                }

                self.streams[0].sample_index += samples_to_unpack as i64;
                samples_unpacked += samples_to_unpack;
                samples -= samples_to_unpack;

                let count =
                    samples_to_unpack as usize * out_channels.max(0) as usize;
                for x in buffer
                    .iter_mut()
                    .skip(bptr)
                    .take(count)
                {
                    *x = zvalue;
                }
                bptr += count;
                continue;
            }

            let mut samples_to_unpack = (self.streams[0].wphdr.block_index()
                + self.streams[0].wphdr.block_samples as i64
                - self.streams[0].sample_index) as u32;

            if samples_to_unpack > samples {
                samples_to_unpack = samples;
            }

            if !self.streams[0].init_done {
                let ctx = &mut self.ctx;
                let s = &mut self.streams[0];
                if !unpack_init(ctx, s) {
                    ctx.crc_errors += 1;
                }
            }
            self.streams[0].init_done = true;

            if self.ctx.reduced_channels == 0
                && self.streams[0].wphdr.flags & FINAL_BLOCK == 0
            {
                // multichannel: decode all streams of this block group
                let num_channels = self.ctx.num_channels.max(0) as usize;
                let mut tmp = vec![0i32; samples_to_unpack as usize * 2];
                let mut offset = 0usize;
                let mut stream_index = 0usize;

                loop {
                    if stream_index == self.streams.len() {
                        let mut s = Stream::default();
                        let start = self.pos;
                        let Some((mut hdr, skipped)) = read_next_header(self.data, start) else {
                            self.streams[0].wphdr.block_samples = 0;
                            self.streams[0].wphdr.ck_size = 24;
                            file_done = true;
                            break;
                        };
                        let hp = start + skipped;
                        let total = hdr.ck_size as usize + 8;

                        if hdr.ck_size < 24 || hp + total > self.data.len() {
                            self.streams[0].wphdr.block_samples = 0;
                            self.streams[0].wphdr.ck_size = 24;
                            file_done = true;
                            break;
                        }

                        s.wphdr = hdr;
                        s.blockbuff = self.data[hp..hp + total].to_vec();
                        self.pos = hp + total;

                        if !verify_single_block(&s.blockbuff, &hdr, true) {
                            s.wphdr.ck_size = 24;
                            s.wphdr.block_samples = 0;
                        } else {
                            if self.ctx.open_flags & OPEN_STREAMING != 0 {
                                hdr.set_block_index(0);
                                s.sample_index = 0;
                            } else {
                                hdr.set_block_index(hdr.block_index() - self.ctx.initial_index);
                            }
                            s.wphdr = hdr;
                        }

                        if self.ctx.wvc_flag && s.wphdr.block_samples != 0 {
                            self.streams.push(s);
                            self.read_wvc_block(stream_index);
                            let ctx = &mut self.ctx;
                            let st = &mut self.streams[stream_index];
                            if !unpack_init(ctx, st) {
                                ctx.crc_errors += 1;
                            }
                            st.init_done = true;
                        } else {
                            if !unpack_init(&mut self.ctx, &mut s) {
                                self.ctx.crc_errors += 1;
                            }
                            s.init_done = true;
                            self.streams.push(s);
                        }
                    }

                    unpack_samples_interleave(
                        &mut self.ctx,
                        &mut self.streams[stream_index],
                        &mut buffer[bptr..],
                        offset,
                        &mut tmp,
                        samples_to_unpack,
                        num_channels,
                    );

                    {
                        let s = &self.streams[stream_index];
                        if s.sample_index
                            == s.wphdr.block_index() + s.wphdr.block_samples as i64
                            && s.mute_error
                        {
                            self.ctx.crc_errors += 1;
                        }
                    }

                    let flags = self.streams[stream_index].wphdr.flags;

                    if flags & MONO_FLAG != 0 {
                        offset += 1;
                    } else if offset == num_channels - 1 {
                        self.ctx.crc_errors += 1;
                        offset += 1;
                    } else {
                        offset += 2;
                    }

                    if flags & FINAL_BLOCK != 0
                        || stream_index == (self.ctx.max_streams - 1) as usize
                        || offset == num_channels
                    {
                        break;
                    }
                    stream_index += 1;
                }

                if offset != num_channels {
                    let zvalue = if self.streams[0].wphdr.flags & DSD_FLAG != 0 {
                        0x55
                    } else {
                        0
                    };
                    let count = samples_to_unpack as usize * num_channels;
                    for x in buffer.iter_mut().skip(bptr).take(count) {
                        *x = zvalue;
                    }
                    self.ctx.crc_errors += 1;
                }
            } else if self.streams[0].wphdr.flags & MONO_FLAG == 0
                && (num_channels == 1 || self.ctx.reduced_channels == 1)
            {
                let count = samples_to_unpack as usize;
                for x in buffer.iter_mut().skip(bptr).take(count) {
                    *x = 0;
                }
                self.streams[0].sample_index += samples_to_unpack as i64;
                self.ctx.crc_errors += 1;
            } else {
                let ctx = &mut self.ctx;
                let s = &mut self.streams[0];
                unpack_stream(ctx, s, &mut buffer[bptr..], samples_to_unpack);

                if s.sample_index == s.wphdr.block_index() + s.wphdr.block_samples as i64
                    && s.mute_error
                {
                    ctx.crc_errors += 1;
                }
            }

            if file_done {
                self.ctx.error_message = "can't read all of last block!".into();
                break;
            }

            let channels = if self.ctx.reduced_channels != 0 {
                self.ctx.reduced_channels
            } else {
                num_channels
            } as usize;
            bptr += samples_to_unpack as usize * channels;
            samples_unpacked += samples_to_unpack;
            samples -= samples_to_unpack;

            if self.ctx.total_samples != -1
                && self.streams[0].sample_index == self.ctx.total_samples
            {
                break;
            }
        }

        if let Some(dec) = self.decimation.as_mut() {
            dec.run(buffer, samples_unpacked as usize);
        }

        samples_unpacked
    }
}

impl Drop for WavpackFile<'_> {
    /// RAII equivalent of the resource release in `WavpackCloseFile()`:
    /// runs the close callback (if still installed) and empties the
    /// streams/wrapper/tag state.
    fn drop(&mut self) {
        self.close();
    }
}
