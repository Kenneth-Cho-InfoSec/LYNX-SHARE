//! High-level WavPack file decoding, mirroring `open_utils.c` and
//! `unpack_utils.c` (without threads).

use crate::dsd::{DecimationContext, unpack_dsd_samples};
use crate::header::{
    DSD_FLAG, FINAL_BLOCK, HYBRID_FLAG, INITIAL_BLOCK, MONO_FLAG, SRATE_MASK, read_next_header,
    verify_single_block,
};
use crate::stream::{
    Context, OPEN_2CH_MAX, OPEN_DSD_AS_PCM, OPEN_DSD_NATIVE, OPEN_NORMALIZE, OPEN_STREAMING,
    Stream, effective_sample_rate, header_sample_rate, unpack_init, unpack_samples,
};

pub struct WavpackFile<'a> {
    data: &'a [u8],
    pos: usize,
    ctx: Context,
    streams: Vec<Stream>,
    corr: &'a [u8],
    corr_pos: usize,
    decimation: Option<DecimationContext>,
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
        self.ctx.mode() & 0x8 != 0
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
        self.ctx.mode()
    }

    pub fn num_errors(&self) -> u32 {
        self.ctx.crc_errors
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
