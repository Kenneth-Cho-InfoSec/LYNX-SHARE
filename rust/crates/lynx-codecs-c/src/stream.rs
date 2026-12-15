//! WavPack stream state and decoding (`open_utils.c`, `decorr_utils.c`,
//! `entropy_utils.c`, `unpack.c`, `unpack_floats.c`).

#![allow(dead_code)]

use crate::bitstream::Bitstream;
use crate::decorr::{
    DecorrPass, MAX_NTERMS, apply_weight, decorr_mono_pass, decorr_stereo_pass, restore_weight,
    update_weight, update_weight_clip,
};
use crate::dsd::{DsdState, init_dsd_block};
use crate::entropy::{
    WORD_EOF, WordsData, get_word, get_words_lossless, wp_exp2s,
};
use crate::floats::{FloatInfo, float_normalize, float_values};
use crate::header::*;
use crate::tables::SAMPLE_RATES;

pub const CONFIG_HYBRID_FLAG: u32 = 8;
pub const CONFIG_EXTRA_MODE: u32 = 0x200_0000;
pub const CONFIG_FLOAT_DATA: u32 = 0x80;
pub const CONFIG_MD5_CHECKSUM: u32 = 0x800_0000;
pub const CONFIG_LOSSY_MODE: u32 = 0x100_0000;
pub const CONFIG_HIGH_FLAG: u32 = 0x800;
pub const CONFIG_VERY_HIGH_FLAG: u32 = 0x1000;
pub const CONFIG_FAST_FLAG: u32 = 0x200;
pub const CONFIG_CREATE_EXE: u32 = 0x40000;
pub const CONFIG_DYNAMIC_SHAPING: u32 = 0x20000;

pub const OPEN_WVC: u32 = 0x1;
pub const OPEN_TAGS: u32 = 0x2;
pub const OPEN_WRAPPER: u32 = 0x4;
pub const OPEN_2CH_MAX: u32 = 0x8;
pub const OPEN_NORMALIZE: u32 = 0x10;
pub const OPEN_STREAMING: u32 = 0x20;
pub const OPEN_EDIT_TAGS: u32 = 0x40;
pub const OPEN_DSD_NATIVE: u32 = 0x100;
pub const OPEN_DSD_AS_PCM: u32 = 0x200;
pub const OPEN_ALT_TYPES: u32 = 0x400;
pub const OPEN_NO_CHECKSUM: u32 = 0x800;
pub const OPEN_FILE_UTF8: u32 = 0x80;
/// Worker-thread open flags: ignored here (this port decodes without
/// threads, as in C with 0 worker threads).
pub const OPEN_THREADS_SHFT: u32 = 12;
pub const OPEN_THREADS_MASK: u32 = 0xf000;

/// `MAX_WRAPPER_BYTES` (`wavpack_local.h`).
pub const MAX_WRAPPER_BYTES: usize = 16777216;

pub const OLD_MAX_STREAMS: i32 = 8;
pub const NEW_MAX_STREAMS: i32 = 4096;

#[derive(Clone, Copy, Default)]
pub struct Dc {
    pub shaping_acc: [i32; 2],
    pub shaping_delta: [i32; 2],
    pub error: [i32; 2],
}

pub struct Stream {
    pub wphdr: Header,
    pub blockbuff: Vec<u8>,
    pub block2buff: Option<Vec<u8>>,
    pub w: WordsData,
    pub sample_index: i64,
    pub bits: i32,
    pub num_terms: i32,
    pub mute_error: bool,
    pub shift: i32,
    pub lossy_blocks: bool,
    pub crc: u32,
    pub crc_x: u32,
    pub crc_wvx: u32,
    pub wvbits: Bitstream,
    pub wvcbits: Bitstream,
    pub wvxbits: Bitstream,
    pub init_done: bool,
    pub wvc_skip: bool,
    pub int32_sent_bits: u8,
    pub int32_zeros: u8,
    pub int32_ones: u8,
    pub int32_dups: u8,
    pub float_flags: u8,
    pub float_shift: u8,
    pub float_max_exp: u8,
    pub float_norm_exp: u8,
    pub int32_max_width: u8,
    pub float_max_shifted_ones: u8,
    pub float_min_shifted_zeros: u8,
    pub dc: Dc,
    pub decorr_passes: [DecorrPass; MAX_NTERMS],
    pub dsd: DsdState,
    pub stream_index: usize,
}

impl Default for Stream {
    fn default() -> Self {
        Stream {
            wphdr: Header::default(),
            blockbuff: Vec::new(),
            block2buff: None,
            w: WordsData::default(),
            sample_index: 0,
            bits: 0,
            num_terms: 0,
            mute_error: false,
            shift: 0,
            lossy_blocks: false,
            crc: 0,
            crc_x: 0,
            crc_wvx: 0,
            wvbits: Bitstream::new(),
            wvcbits: Bitstream::new(),
            wvxbits: Bitstream::new(),
            init_done: false,
            wvc_skip: false,
            int32_sent_bits: 0,
            int32_zeros: 0,
            int32_ones: 0,
            int32_dups: 0,
            float_flags: 0,
            float_shift: 0,
            float_max_exp: 0,
            float_norm_exp: 0,
            int32_max_width: 0,
            float_max_shifted_ones: 0,
            float_min_shifted_zeros: 0,
            dc: Dc::default(),
            decorr_passes: [DecorrPass::default(); MAX_NTERMS],
            dsd: DsdState::default(),
            stream_index: 0,
        }
    }
}

pub struct Context {
    pub total_samples: i64,
    pub initial_index: i64,
    pub num_channels: i32,
    pub channel_mask: u32,
    pub max_streams: i32,
    pub reduced_channels: i32,
    pub open_flags: u32,
    pub config_flags: u32,
    pub sample_rate: u32,
    pub bytes_per_sample: i32,
    pub bits_per_sample: i32,
    pub float_norm_exp: i32,
    pub norm_offset: i32,
    pub version_five: bool,
    pub lossy_blocks: bool,
    pub crc_errors: u32,
    pub wvc_flag: bool,
    pub file_format: u8,
    pub qmode: i32,
    pub channel_layout: u32,
    pub dsd_multiplier: u32,
    pub xmode: u8,
    pub file_extension: String,
    pub channel_identities: Option<Vec<u8>>,
    pub channel_reordering: Vec<u8>,
    pub error_message: String,
    pub md5_checksum: [u8; 16],
    pub md5_read: bool,
    pub wrapper_data: Vec<u8>,
}

impl Default for Context {
    fn default() -> Self {
        Context {
            total_samples: -1,
            initial_index: 0,
            num_channels: 0,
            channel_mask: 0,
            max_streams: OLD_MAX_STREAMS,
            reduced_channels: 0,
            open_flags: 0,
            config_flags: 0,
            sample_rate: 0,
            bytes_per_sample: 0,
            bits_per_sample: 0,
            float_norm_exp: 0,
            norm_offset: 0,
            version_five: false,
            lossy_blocks: false,
            crc_errors: 0,
            wvc_flag: false,
            file_format: 0,
            qmode: 0,
            channel_layout: 0,
            dsd_multiplier: 0,
            xmode: 0,
            file_extension: String::new(),
            channel_identities: None,
            channel_reordering: Vec::new(),
            error_message: String::new(),
            md5_checksum: [0; 16],
            md5_read: false,
            wrapper_data: Vec::new(),
        }
    }
}

impl Context {
    /// `WavpackGetMode()` (`common_utils.c`), without the tag bits (the
    /// caller adds `MODE_VALID_TAG`/`MODE_APETAG`). `stream0_version` is
    /// `streams[0].wphdr.version`, used by the pre-0x405 VERY_HIGH and
    /// 0x407+ DNS rules; `None` when there is no stream 0.
    pub fn mode(&self, stream0_version: Option<u16>) -> i32 {
        use crate::config::{
            MODE_DNS, MODE_EXTRA, MODE_FAST, MODE_FLOAT, MODE_HIGH, MODE_HYBRID, MODE_LOSSLESS,
            MODE_MD5, MODE_SFX, MODE_VERY_HIGH, MODE_WVC,
        };
        let mut mode = 0;
        if self.config_flags & CONFIG_HYBRID_FLAG != 0 {
            mode |= MODE_HYBRID;
        } else if self.config_flags & CONFIG_LOSSY_MODE == 0 {
            mode |= MODE_LOSSLESS;
        }
        if self.wvc_flag {
            mode |= MODE_LOSSLESS | MODE_WVC;
        }
        if self.lossy_blocks {
            mode &= !MODE_LOSSLESS;
        }
        if self.config_flags & CONFIG_FLOAT_DATA != 0 {
            mode |= MODE_FLOAT;
        }
        if self.config_flags & (CONFIG_HIGH_FLAG | CONFIG_VERY_HIGH_FLAG) != 0 {
            mode |= MODE_HIGH;
            if self.config_flags & CONFIG_VERY_HIGH_FLAG != 0
                || stream0_version.map(|v| v < 0x405).unwrap_or(false)
            {
                mode |= MODE_VERY_HIGH;
            }
        }
        if self.config_flags & CONFIG_FAST_FLAG != 0 {
            mode |= MODE_FAST;
        }
        if self.config_flags & CONFIG_EXTRA_MODE != 0 {
            mode |= MODE_EXTRA | ((self.xmode as i32) << 12);
        }
        if self.config_flags & CONFIG_CREATE_EXE != 0 {
            mode |= MODE_SFX;
        }
        if self.config_flags & CONFIG_MD5_CHECKSUM != 0 {
            mode |= MODE_MD5;
        }
        if self.config_flags & CONFIG_HYBRID_FLAG != 0
            && self.config_flags & CONFIG_DYNAMIC_SHAPING != 0
            && stream0_version.map(|v| v >= 0x407).unwrap_or(false)
        {
            mode |= MODE_DNS;
        }
        mode |= (self.qmode << 16) & 0xff_0000;
        mode
    }
}

pub(crate) struct Metadata<'a> {
    pub(crate) id: u8,
    pub(crate) data: &'a [u8],
}

pub(crate) fn read_metadata_buff<'a>(block: &'a [u8], ck_size: u32, buffptr: &mut usize) -> Option<Metadata<'a>> {
    let buffend = (ck_size as usize).saturating_add(8).min(block.len());

    if buffend.saturating_sub(*buffptr) < 2 {
        return None;
    }

    let mut id = block[*buffptr];
    *buffptr += 1;
    let mut byte_length = (block[*buffptr] as usize) << 1;
    *buffptr += 1;

    if id & ID_LARGE != 0 {
        id &= !ID_LARGE;

        if buffend.saturating_sub(*buffptr) < 2 {
            return None;
        }

        byte_length += (block[*buffptr] as usize) << 9;
        *buffptr += 1;
        byte_length += (block[*buffptr] as usize) << 17;
        *buffptr += 1;
    }

    if id & ID_ODD_SIZE != 0 {
        if byte_length == 0 {
            return None;
        }
        id &= !ID_ODD_SIZE;
        byte_length -= 1;
    }

    if byte_length != 0 {
        if buffend.saturating_sub(*buffptr) < byte_length + (byte_length & 1) {
            return None;
        }
        let data = &block[*buffptr..*buffptr + byte_length];
        *buffptr += byte_length + (byte_length & 1);
        Some(Metadata { id, data })
    } else {
        Some(Metadata {
            id,
            data: &block[*buffptr..*buffptr],
        })
    }
}

//////////////////////////// metadata handlers /////////////////////////////

fn init_wv_bitstream(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.is_empty() || md.data.len() & 1 != 0 {
        return false;
    }
    s.wvbits = Bitstream::open_read(md.data);
    true
}

fn init_wvc_bitstream(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.is_empty() || md.data.len() & 1 != 0 {
        return false;
    }
    s.wvcbits = Bitstream::open_read(md.data);
    true
}

fn init_wvx_bitstream(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.len() <= 4 || md.data.len() & 1 != 0 {
        return false;
    }

    let cp = &md.data[4..];
    s.crc_wvx = u32::from_le_bytes([md.data[0], md.data[1], md.data[2], md.data[3]]);
    s.wvxbits = Bitstream::open_read(cp);

    if md.id == ID_WVX_NEW_BITSTREAM {
        if s.wphdr.flags & FLOAT_DATA != 0 {
            s.float_min_shifted_zeros = (s.wvxbits.getbits(5) & 0x1f) as u8;
            s.float_max_shifted_ones = (s.wvxbits.getbits(5) & 0x1f) as u8;
        } else {
            s.int32_max_width = (s.wvxbits.getbits(5) & 0x1f) as u8;
        }
    }

    true
}

fn read_int32_info(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.len() != 4 {
        return false;
    }
    s.int32_sent_bits = md.data[0];
    s.int32_zeros = md.data[1];
    s.int32_ones = md.data[2];
    s.int32_dups = md.data[3];
    true
}

fn read_float_info(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.len() != 4 {
        return false;
    }
    s.float_flags = md.data[0];
    s.float_shift = md.data[1];
    s.float_max_exp = md.data[2];
    s.float_norm_exp = md.data[3];
    true
}

fn read_channel_info(ctx: &mut Context, md: &Metadata) -> bool {
    let bytecnt = md.data.len();

    if bytecnt == 0 || bytecnt > 7 {
        return false;
    }

    if ctx.num_channels == 0 {
        let mut mask = 0u32;

        if bytecnt >= 6 {
            ctx.num_channels = (md.data[0] as i32 | ((md.data[2] as i32 & 0xf) << 8)) + 1;
            ctx.max_streams = (md.data[1] as i32 | ((md.data[2] as i32 & 0xf0) << 4)) + 1;

            if ctx.num_channels < ctx.max_streams {
                return false;
            }

            let mut byteptr = 3;
            mask = md.data[byteptr] as u32;
            byteptr += 1;
            mask |= (md.data[byteptr] as u32) << 8;
            byteptr += 1;
            mask |= (md.data[byteptr] as u32) << 16;
            byteptr += 1;

            if bytecnt == 7 {
                mask |= (md.data[byteptr] as u32) << 24;
            }
        } else {
            ctx.num_channels = md.data[0] as i32;
            let mut byteptr = 1;
            let mut shift = 0;
            for _ in 1..bytecnt {
                mask |= (md.data[byteptr] as u32) << shift;
                byteptr += 1;
                shift += 8;
            }

            if ctx.num_channels > OLD_MAX_STREAMS {
                ctx.max_streams = ctx.num_channels;
            }
        }

        if ctx.num_channels > ctx.max_streams * 2 {
            return false;
        }

        ctx.channel_mask = mask;

        let mut mask_bits = 0;
        let mut mm = mask;
        while mm != 0 {
            if mm & 1 != 0 {
                mask_bits += 1;
                if mask_bits > ctx.num_channels {
                    return false;
                }
            }
            mm >>= 1;
        }
    }

    true
}

/// `read_channel_identities()`: non-empty, no zero byte; only the first
/// block is stored (C stores into `channel_identities` only when unset).
fn read_channel_identities(ctx: &mut Context, md: &Metadata) -> bool {
    if md.data.is_empty() || md.data.iter().any(|&b| b == 0) {
        return false;
    }
    if ctx.channel_identities.is_none() {
        ctx.channel_identities = Some(md.data.to_vec());
    }
    true
}

fn read_config_info(ctx: &mut Context, md: &Metadata) -> bool {
    let bytecnt = md.data.len();

    if bytecnt >= 3 {
        ctx.config_flags &= 0xff;
        ctx.config_flags |= (md.data[0] as u32) << 8;
        ctx.config_flags |= (md.data[1] as u32) << 16;
        ctx.config_flags |= (md.data[2] as u32) << 24;
        let mut bytecnt = bytecnt - 3;
        let mut p = 3;

        if bytecnt != 0 && ctx.config_flags & CONFIG_EXTRA_MODE != 0 {
            ctx.xmode = md.data[p];
            p += 1;
            bytecnt -= 1;
        }

        if bytecnt != 0 {
            ctx.qmode = (ctx.qmode & !0xff) | md.data[p] as i32;
            ctx.version_five = true;
        }
    }

    true
}

fn read_new_config_info(ctx: &mut Context, md: &Metadata) -> bool {
    ctx.version_five = true;
    ctx.file_format = 0;
    ctx.qmode = 0;
    ctx.channel_layout = 0;
    ctx.channel_reordering.clear();

    if md.data.len() >= 2 {
        ctx.file_format = md.data[0];
        ctx.qmode = (ctx.qmode & !0xff) | md.data[1] as i32;
        let mut bytecnt = md.data.len() - 2;
        let mut p = 2;

        if bytecnt != 0 {
            ctx.channel_layout = (md.data[p] as u32) << 16;
            p += 1;
            bytecnt -= 1;

            if bytecnt != 0 {
                let nchans = md.data[p] as i32;
                p += 1;
                bytecnt -= 1;
                ctx.channel_layout += nchans as u32;

                if bytecnt != 0 {
                    if bytecnt as i32 > nchans {
                        return false;
                    }
                    // Redundant reordering is not stored by the encoder, so
                    // fill the rest with the identity; out-of-range entries
                    // are clamped to 0, as in C.
                    let mut reordering = Vec::with_capacity(nchans.max(0) as usize);
                    for i in 0..nchans.max(0) {
                        if bytecnt != 0 {
                            let idx = md.data[p];
                            reordering.push(if idx as i32 >= nchans { 0 } else { idx });
                            p += 1;
                            bytecnt -= 1;
                        } else {
                            reordering.push(i as u8);
                        }
                    }
                    ctx.channel_reordering = reordering;
                }
            } else {
                ctx.channel_layout += ctx.num_channels as u32;
            }
        }
    }

    true
}

fn read_sample_rate(ctx: &mut Context, md: &Metadata) -> bool {
    let bytecnt = md.data.len();

    if bytecnt == 3 || bytecnt == 4 {
        ctx.sample_rate = md.data[0] as u32;
        ctx.sample_rate |= (md.data[1] as u32) << 8;
        ctx.sample_rate |= (md.data[2] as u32) << 16;
        if bytecnt == 4 {
            ctx.sample_rate |= ((md.data[3] & 0x7f) as u32) << 24;
        }
    }

    true
}

fn read_decorr_terms(s: &mut Stream, md: &Metadata) -> bool {
    let termcnt = md.data.len();

    if termcnt > MAX_NTERMS {
        return false;
    }

    s.num_terms = termcnt as i32;

    for (idx, &b) in md.data.iter().enumerate() {
        let dpp = &mut s.decorr_passes[termcnt - 1 - idx];
        dpp.term = (b & 0x1f) as i32 - 5;
        dpp.delta = ((b >> 5) & 0x7) as i32;

        let mono = s.wphdr.flags & MONO_DATA != 0;
        if dpp.term == 0
            || dpp.term < -3
            || (dpp.term > 8 && dpp.term < 17)
            || dpp.term > 18
            || (mono && dpp.term < 0)
        {
            return false;
        }
    }

    true
}

fn read_decorr_weights(s: &mut Stream, md: &Metadata) -> bool {
    let mut termcnt = md.data.len();

    if s.wphdr.flags & MONO_DATA == 0 {
        termcnt /= 2;
    }

    if termcnt > s.num_terms as usize {
        return false;
    }

    let num_terms = s.num_terms as usize;
    for dpp in s.decorr_passes[..num_terms].iter_mut() {
        dpp.weight_a = 0;
        dpp.weight_b = 0;
    }

    let mut p = 0usize;
    for idx in (0..num_terms).rev() {
        if termcnt == 0 {
            break;
        }
        let dpp = &mut s.decorr_passes[idx];
        dpp.weight_a = restore_weight(md.data[p] as i8);
        p += 1;
        if s.wphdr.flags & MONO_DATA == 0 {
            dpp.weight_b = restore_weight(md.data[p] as i8);
            p += 1;
        }
        termcnt -= 1;
    }

    true
}

fn read_decorr_samples(s: &mut Stream, md: &Metadata) -> bool {
    let mut byteptr = 0usize;
    let endptr = md.data.len();
    let num_terms = s.num_terms as usize;

    for dpp in s.decorr_passes[..num_terms].iter_mut() {
        dpp.samples_a = [0; 8];
        dpp.samples_b = [0; 8];
    }

    let mono = s.wphdr.flags & MONO_DATA != 0;

    if s.wphdr.version == 0x402 && s.wphdr.flags & HYBRID_FLAG != 0 {
        if byteptr + if mono { 2 } else { 4 } > endptr {
            return false;
        }
        s.dc.error[0] = wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
        byteptr += 2;
        if !mono {
            s.dc.error[1] =
                wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
            byteptr += 2;
        }
    }

    for idx in (0..num_terms).rev() {
        if byteptr >= endptr {
            break;
        }
        let dpp = &mut s.decorr_passes[idx];

        if dpp.term > 8 {
            if byteptr + if mono { 4 } else { 8 } > endptr {
                return false;
            }
            dpp.samples_a[0] =
                wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
            dpp.samples_a[1] =
                wp_exp2s(i16::from_le_bytes([md.data[byteptr + 2], md.data[byteptr + 3]]) as i32);
            byteptr += 4;
            if !mono {
                dpp.samples_b[0] =
                    wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
                dpp.samples_b[1] =
                    wp_exp2s(i16::from_le_bytes([md.data[byteptr + 2], md.data[byteptr + 3]]) as i32);
                byteptr += 4;
            }
        } else if dpp.term < 0 {
            if byteptr + 4 > endptr {
                return false;
            }
            dpp.samples_a[0] =
                wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
            dpp.samples_b[0] =
                wp_exp2s(i16::from_le_bytes([md.data[byteptr + 2], md.data[byteptr + 3]]) as i32);
            byteptr += 4;
        } else {
            let mut m = 0usize;
            let mut cnt = dpp.term;
            while cnt > 0 {
                if byteptr + if mono { 2 } else { 4 } > endptr {
                    return false;
                }
                dpp.samples_a[m] =
                    wp_exp2s(i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32);
                byteptr += 2;
                if !mono {
                    dpp.samples_b[m] = wp_exp2s(
                        i16::from_le_bytes([md.data[byteptr], md.data[byteptr + 1]]) as i32,
                    );
                    byteptr += 2;
                }
                m += 1;
                cnt -= 1;
            }
        }
    }

    byteptr == endptr
}

fn read_shaping_info(s: &mut Stream, md: &Metadata) -> bool {
    if md.data.len() == 2 {
        s.dc.shaping_acc[0] = ((restore_weight(md.data[0] as i8) as u32) << 16) as i32;
        s.dc.shaping_acc[1] = ((restore_weight(md.data[1] as i8) as u32) << 16) as i32;
        true
    } else if md.data.len() >= if s.wphdr.flags & MONO_DATA != 0 { 4 } else { 8 } {
        let mono = s.wphdr.flags & MONO_DATA != 0;
        let mut p = 0usize;
        s.dc.error[0] = wp_exp2s(i16::from_le_bytes([md.data[p], md.data[p + 1]]) as i32);
        s.dc.shaping_acc[0] = wp_exp2s(i16::from_le_bytes([md.data[p + 2], md.data[p + 3]]) as i32);
        p += 4;
        if !mono {
            s.dc.error[1] = wp_exp2s(i16::from_le_bytes([md.data[p], md.data[p + 1]]) as i32);
            s.dc.shaping_acc[1] =
                wp_exp2s(i16::from_le_bytes([md.data[p + 2], md.data[p + 3]]) as i32);
            p += 4;
        }
        if md.data.len() == if mono { 6 } else { 12 } {
            s.dc.shaping_delta[0] =
                wp_exp2s(i16::from_le_bytes([md.data[p], md.data[p + 1]]) as i32);
            if !mono {
                s.dc.shaping_delta[1] =
                    wp_exp2s(i16::from_le_bytes([md.data[p + 2], md.data[p + 3]]) as i32);
            }
        }
        true
    } else {
        false
    }
}

fn read_entropy_vars(s: &mut Stream, md: &Metadata) -> bool {
    let mono = s.wphdr.flags & MONO_DATA != 0;

    if md.data.len() != if mono { 6 } else { 12 } {
        return false;
    }

    s.w.c[0].median[0] = wp_exp2s(md.data[0] as i32 + ((md.data[1] as i32) << 8)) as u32;
    s.w.c[0].median[1] = wp_exp2s(md.data[2] as i32 + ((md.data[3] as i32) << 8)) as u32;
    s.w.c[0].median[2] = wp_exp2s(md.data[4] as i32 + ((md.data[5] as i32) << 8)) as u32;

    if !mono {
        s.w.c[1].median[0] = wp_exp2s(md.data[6] as i32 + ((md.data[7] as i32) << 8)) as u32;
        s.w.c[1].median[1] = wp_exp2s(md.data[8] as i32 + ((md.data[9] as i32) << 8)) as u32;
        s.w.c[1].median[2] = wp_exp2s(md.data[10] as i32 + ((md.data[11] as i32) << 8)) as u32;
    }

    true
}

fn read_hybrid_profile(s: &mut Stream, md: &Metadata) -> bool {
    let mono = s.wphdr.flags & MONO_DATA != 0;
    let mut p = 0usize;
    let end = md.data.len();

    if s.wphdr.flags & HYBRID_BITRATE != 0 {
        if p + if mono { 2 } else { 4 } > end {
            return false;
        }
        s.w.c[0].slow_level = wp_exp2s(md.data[p] as i32 + ((md.data[p + 1] as i32) << 8)) as u32;
        p += 2;
        if !mono {
            s.w.c[1].slow_level =
                wp_exp2s(md.data[p] as i32 + ((md.data[p + 1] as i32) << 8)) as u32;
            p += 2;
        }
    }

    if p + if mono { 2 } else { 4 } > end {
        return false;
    }
    s.w.bitrate_acc[0] = ((md.data[p] as u32 + ((md.data[p + 1] as u32) << 8)) << 16) as u32;
    p += 2;
    if !mono {
        s.w.bitrate_acc[1] = ((md.data[p] as u32 + ((md.data[p + 1] as u32) << 8)) << 16) as u32;
        p += 2;
    }

    if p < end {
        if p + if mono { 2 } else { 4 } > end {
            return false;
        }
        s.w.bitrate_delta[0] =
            wp_exp2s(i16::from_le_bytes([md.data[p], md.data[p + 1]]) as i32) as u32;
        p += 2;
        if !mono {
            s.w.bitrate_delta[1] =
                wp_exp2s(i16::from_le_bytes([md.data[p], md.data[p + 1]]) as i32) as u32;
            p += 2;
        }
        if p < end {
            return false;
        }
    } else {
        s.w.bitrate_delta[0] = 0;
        s.w.bitrate_delta[1] = 0;
    }

    true
}

/// `ID_MD5_CHECKSUM` handling in `process_metadata()`: store a 16-byte sum.
fn store_md5(ctx: &mut Context, md: &Metadata) -> bool {
    if md.data.len() == 16 {
        ctx.md5_checksum.copy_from_slice(md.data);
        ctx.config_flags |= CONFIG_MD5_CHECKSUM;
        ctx.md5_read = true;
    }
    true
}

/// `read_wrapper_data()` from `open_utils.c`.
fn read_wrapper_data(ctx: &mut Context, data: &[u8]) {
    if ctx.open_flags & OPEN_WRAPPER != 0
        && ctx.wrapper_data.len() < MAX_WRAPPER_BYTES
        && !data.is_empty()
    {
        ctx.wrapper_data.extend_from_slice(data);
    }
}

fn process_metadata(ctx: &mut Context, s: &mut Stream, md: &Metadata) -> bool {
    match md.id {
        ID_DUMMY => true,
        ID_DECORR_TERMS => read_decorr_terms(s, md),
        ID_DECORR_WEIGHTS => read_decorr_weights(s, md),
        ID_DECORR_SAMPLES => read_decorr_samples(s, md),
        ID_ENTROPY_VARS => read_entropy_vars(s, md),
        ID_HYBRID_PROFILE => read_hybrid_profile(s, md),
        ID_SHAPING_WEIGHTS => read_shaping_info(s, md),
        ID_FLOAT_INFO => read_float_info(s, md),
        ID_INT32_INFO => read_int32_info(s, md),
        ID_CHANNEL_INFO => read_channel_info(ctx, md),
        ID_CHANNEL_IDENTITIES => read_channel_identities(ctx, md),
        ID_CONFIG_BLOCK => read_config_info(ctx, md),
        ID_NEW_CONFIG_BLOCK => read_new_config_info(ctx, md),
        ID_SAMPLE_RATE => read_sample_rate(ctx, md),
        ID_WV_BITSTREAM => init_wv_bitstream(s, md),
        ID_WVC_BITSTREAM => init_wvc_bitstream(s, md),
        ID_WVX_BITSTREAM | ID_WVX_NEW_BITSTREAM => init_wvx_bitstream(s, md),
        ID_DSD_BLOCK => init_dsd_block(ctx, s, md.data),
        // `read_wrapper_data()` (`open_utils.c`): append the payload when
        // OPEN_WRAPPER was passed, the buffer is below MAX_WRAPPER_BYTES
        // and the payload is non-empty. Header payloads are collected by
        // the open-time scan in `file.rs` (all blocks, in file order);
        // trailer payloads are captured here, when the block carrying
        // them is processed for decoding (or at open for a trailer in a
        // pre-audio block), exactly as in C. ALT trailers need
        // OPEN_ALT_TYPES.
        ID_ALT_TRAILER => {
            if ctx.open_flags & OPEN_ALT_TYPES != 0 {
                read_wrapper_data(ctx, md.data);
            }
            true
        }
        ID_RIFF_TRAILER => {
            read_wrapper_data(ctx, md.data);
            true
        }
        ID_ALT_HEADER | ID_RIFF_HEADER => true,
        ID_ALT_MD5_CHECKSUM => {
            if ctx.open_flags & OPEN_ALT_TYPES == 0 {
                true
            } else {
                store_md5(ctx, md)
            }
        }
        ID_MD5_CHECKSUM => store_md5(ctx, md),
        // `ID_ALT_EXTENSION`: payload shorter than the 8-byte C buffer,
        // alphanumeric bytes only (C `isalnum`).
        ID_ALT_EXTENSION => {
            if !md.data.is_empty() && md.data.len() < 8 {
                ctx.file_extension = md
                    .data
                    .iter()
                    .filter(|b| b.is_ascii_alphanumeric())
                    .map(|&b| b as char)
                    .collect();
            }
            true
        }
        ID_BLOCK_CHECKSUM => {
            ctx.version_five = true;
            true
        }
        _ => md.id & ID_OPTIONAL_DATA != 0,
    }
}

/// `unpack_init()`.
pub fn unpack_init(ctx: &mut Context, s: &mut Stream) -> bool {
    s.num_terms = 0;
    s.mute_error = false;
    s.crc = 0xffff_ffff;
    s.crc_x = 0xffff_ffff;
    s.wvbits = Bitstream::new();
    s.wvcbits = Bitstream::new();
    s.wvxbits = Bitstream::new();
    s.decorr_passes = [DecorrPass::default(); MAX_NTERMS];
    s.dc = Dc::default();
    s.w = WordsData::default();
    s.dsd = DsdState::default();

    if s.wphdr.flags & MONO_FLAG == 0
        && ctx.num_channels != 0
        && s.wphdr.block_samples != 0
        && (ctx.reduced_channels == 1 || ctx.num_channels == 1)
    {
        s.mute_error = true;
        return false;
    }

    if s.wphdr.flags & UNKNOWN_FLAGS != 0 || (s.wphdr.flags & MONO_DATA) == MONO_DATA {
        s.mute_error = true;
        return false;
    }

    let block = std::mem::take(&mut s.blockbuff);
    let ck_size = Header::parse(&block).map(|h| h.ck_size).unwrap_or(s.wphdr.ck_size);
    let mut buffptr = 32usize;
    let mut ok = true;

    while let Some(md) = read_metadata_buff(&block, ck_size, &mut buffptr) {
        if !process_metadata(ctx, s, &md) {
            ok = false;
            break;
        }
    }

    s.blockbuff = block;

    if !ok {
        s.mute_error = true;
        return false;
    }

    // Hybrid lossless: also scan the matching correction (.wvc) block for
    // its bitstreams (wvc/wvx) when one was supplied.
    if s.wphdr.block_samples != 0 && ctx.wvc_flag && s.block2buff.is_some() {
        let block2 = s.block2buff.clone().unwrap_or_default();
        let ck_size2 = Header::parse(&block2).map(|h| h.ck_size).unwrap_or(s.wphdr.ck_size);
        let mut buffptr2 = 32usize;
        while let Some(md) = read_metadata_buff(&block2, ck_size2, &mut buffptr2) {
            if !process_metadata(ctx, s, &md) {
                s.mute_error = true;
                return false;
            }
        }
    }

    let dsd_block = s.wphdr.flags & DSD_FLAG != 0;
    if s.wphdr.block_samples != 0
        && (if dsd_block { !s.dsd.ready } else { !s.wvbits.is_open() })
    {
        if s.wvcbits.is_open() {
            ctx.error_message = "can't unpack correction files alone!".into();
        }
        s.mute_error = true;
        return false;
    }

    if s.wphdr.block_samples != 0 && !s.wvxbits.is_open() {
        if s.wphdr.flags & INT32_DATA != 0 && s.int32_sent_bits != 0 {
            ctx.lossy_blocks = true;
        }
        if s.wphdr.flags & FLOAT_DATA != 0
            && s.float_flags
                & (crate::floats::FLOAT_EXCEPTIONS
                    | crate::floats::FLOAT_ZEROS_SENT
                    | crate::floats::FLOAT_SHIFT_SENT
                    | crate::floats::FLOAT_SHIFT_SAME)
                != 0
        {
            ctx.lossy_blocks = true;
        }
    }

    if s.wphdr.block_samples != 0 {
        s.sample_index = s.wphdr.block_index();
    }

    true
}

//////////////////////////// decoding /////////////////////////////

fn fixup_samples(_ctx: &Context, s: &mut Stream, buffer: &mut [i32], sample_count: u32) {
    let flags = s.wphdr.flags;
    let lossy_flag = flags & HYBRID_FLAG != 0 && s.block2buff.is_none();
    let mut shift = ((flags & SHIFT_MASK) >> SHIFT_LSB) as i32;
    let mono = flags & MONO_DATA != 0;

    if flags & FLOAT_DATA != 0 {
        let n = if mono {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        let info = FloatInfo {
            flags: s.float_flags,
            shift: s.float_shift,
            max_exp: s.float_max_exp,
            min_shifted_zeros: s.float_min_shifted_zeros,
            max_shifted_ones: s.float_max_shifted_ones,
        };
        float_values(&info, &mut s.wvxbits, &mut buffer[..n], &mut s.crc_x);
        return;
    }

    if flags & INT32_DATA != 0 {
        let mut count = if mono {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        let sent_bits = (s.int32_sent_bits & 0x1f) as i32;
        let mut zeros = (s.int32_zeros & 0x1f) as i32;
        let mut ones = (s.int32_ones & 0x1f) as i32;
        let mut dups = (s.int32_dups & 0x1f) as i32;
        let mask = (1u32 << sent_bits) - 1;
        let mut dptr = 0usize;

        if s.wvxbits.is_open() {
            let max_width = s.int32_max_width as u32;
            let mut crc = s.crc_x;

            while count > 0 {
                count -= 1;
                if sent_bits != 0 {
                    if max_width != 0 {
                        let pvalue = if buffer[dptr] < 0 {
                            !buffer[dptr]
                        } else {
                            buffer[dptr]
                        };
                        let width = (32 - (pvalue as u32).leading_zeros()) as i32 + sent_bits;
                        let mut bits_to_read = sent_bits;

                        if width <= max_width as i32
                            || {
                                bits_to_read -= width - max_width as i32;
                                bits_to_read > 0
                            }
                        {
                            let data = s.wvxbits.getbits(bits_to_read as u32);
                            let data = data & ((1u32 << bits_to_read) - 1);
                            buffer[dptr] = ((((buffer[dptr] as u32) << bits_to_read) | data)
                                << (sent_bits - bits_to_read))
                                as i32;
                        } else {
                            buffer[dptr] = ((buffer[dptr] as u32) << sent_bits) as i32;
                        }
                    } else {
                        let data = s.wvxbits.getbits(sent_bits as u32);
                        buffer[dptr] = (((buffer[dptr] as u32) << sent_bits) | (data & mask)) as i32;
                    }
                }

                if zeros != 0 {
                    buffer[dptr] = ((buffer[dptr] as u32) << zeros) as i32;
                } else if ones != 0 {
                    buffer[dptr] = ((((buffer[dptr].wrapping_add(1)) as u32) << ones) - 1) as i32;
                } else if dups != 0 {
                    let low = buffer[dptr] & 1;
                    buffer[dptr] = ((((buffer[dptr].wrapping_add(low)) as u32) << dups) - low as u32)
                        as i32;
                }

                crc = crc
                    .wrapping_mul(9)
                    .wrapping_add((buffer[dptr] as u32 & 0xffff).wrapping_mul(3))
                    .wrapping_add((buffer[dptr] as u32 >> 16) & 0xffff);
                dptr += 1;
            }

            s.crc_x = crc;
        } else if sent_bits == 0 && zeros + ones + dups != 0 {
            while lossy_flag && (flags & BYTES_STORED) == 3 && shift < 8 {
                if zeros != 0 {
                    zeros -= 1;
                } else if ones != 0 {
                    ones -= 1;
                } else if dups != 0 {
                    dups -= 1;
                } else {
                    break;
                }
                shift += 1;
            }

            while count > 0 {
                count -= 1;
                if zeros != 0 {
                    buffer[dptr] = ((buffer[dptr] as u32) << zeros) as i32;
                } else if ones != 0 {
                    buffer[dptr] = ((((buffer[dptr].wrapping_add(1)) as u32) << ones) - 1) as i32;
                } else if dups != 0 {
                    let low = buffer[dptr] & 1;
                    buffer[dptr] = ((((buffer[dptr].wrapping_add(low)) as u32) << dups) - low as u32)
                        as i32;
                }
                dptr += 1;
            }
        } else {
            shift += zeros + sent_bits + ones + dups;
        }
    }

    shift &= 0x1f;

    if lossy_flag {
        let (min_value, max_value, min_shifted, max_shifted): (i32, i32, i32, i32);
        match flags & BYTES_STORED {
            0 => {
                let mn = (-128i32) >> shift;
                let mx = 127i32 >> shift;
                min_value = mn;
                max_value = mx;
                min_shifted = ((mn as u32) << shift) as i32;
                max_shifted = ((mx as u32) << shift) as i32;
            }
            1 => {
                let mn = (-32768i32) >> shift;
                let mx = 32767i32 >> shift;
                min_value = mn;
                max_value = mx;
                min_shifted = ((mn as u32) << shift) as i32;
                max_shifted = ((mx as u32) << shift) as i32;
            }
            2 => {
                let mn = (-8388608i32) >> shift;
                let mx = 8388607i32 >> shift;
                min_value = mn;
                max_value = mx;
                min_shifted = ((mn as u32) << shift) as i32;
                max_shifted = ((mx as u32) << shift) as i32;
            }
            _ => {
                let mn = i32::MIN >> shift;
                let mx = i32::MAX >> shift;
                min_value = mn;
                max_value = mx;
                min_shifted = ((mn as u32) << shift) as i32;
                max_shifted = ((mx as u32) << shift) as i32;
            }
        }

        let mut sc = if mono {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        let mut idx = 0;
        while sc > 0 {
            sc -= 1;
            if buffer[idx] < min_value {
                buffer[idx] = min_shifted;
            } else if buffer[idx] > max_value {
                buffer[idx] = max_shifted;
            } else {
                buffer[idx] = ((buffer[idx] as u32) << shift) as i32;
            }
            idx += 1;
        }
    } else if shift != 0 {
        let mut sc = if mono {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        for b in buffer.iter_mut().take(sc) {
            *b = ((*b as u32) << shift) as i32;
        }
        let _ = &mut sc;
    }
}

/// `unpack_samples()` for streams without a correction file.
pub fn unpack_samples(
    ctx: &mut Context,
    s: &mut Stream,
    buffer: &mut [i32],
    mut sample_count: u32,
) -> u32 {
    let flags = s.wphdr.flags;
    let mut crc = s.crc;
    let mut mute_limit = ((1i64 << ((flags & MAG_MASK) >> MAG_LSB)) + 2) as i32;
    let mut m: usize = 0;
    let mut i: u32;
    let block_index = s.wphdr.block_index();
    let block_end = block_index.wrapping_add(s.wphdr.block_samples as i64);

    if s.sample_index + sample_count as i64 > block_end
        && ((block_end - s.sample_index) as u32) < sample_count
    {
        sample_count = (block_end - s.sample_index) as u32;
    }

    if block_index > s.sample_index || s.wphdr.block_samples < sample_count {
        s.mute_error = true;
    }

    if s.mute_error {
        let words = if ctx.reduced_channels == 1
            || ctx.num_channels == 1
            || (flags & MONO_FLAG) != 0
        {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        for x in buffer.iter_mut().take(words) {
            *x = 0;
        }
        s.sample_index += sample_count as i64;
        return sample_count;
    }

    if flags & HYBRID_FLAG != 0 && s.block2buff.is_none() {
        mute_limit = mute_limit.wrapping_mul(2).wrapping_add(128);
    }

    let mut fatal = false;

    if s.block2buff.is_none() && (flags & MONO_DATA) != 0 {
        let count = sample_count as usize;

        if flags & HYBRID_FLAG != 0 {
            i = sample_count;
            for idx in 0..count {
                let v = get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 0, None);
                buffer[idx] = v;
                if v == WORD_EOF {
                    i = (idx + 1) as u32;
                    break;
                }
            }
        } else {
            i = get_words_lossless(&mut s.w, flags, &mut s.wvbits, buffer, count) as u32;
        }

        if i != sample_count {
            fatal = true;
        } else {
            let num_terms = s.num_terms as usize;
            for dpp in s.decorr_passes[..num_terms].iter_mut() {
                decorr_mono_pass(dpp, buffer, count);
            }

            for idx in 0..count {
                if (buffer[idx] as i64).abs() > mute_limit as i64 {
                    i = idx as u32;
                    break;
                }
                crc = crc.wrapping_mul(3).wrapping_add(buffer[idx] as u32);
            }
        }
    } else if s.block2buff.is_none() && (flags & MONO_DATA) == 0 {
        let count = sample_count as usize;

        if flags & HYBRID_FLAG != 0 {
            i = sample_count;
            let mut idx = 0;
            while idx < count {
                let l = get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 0, None);
                buffer[idx * 2] = l;
                if l == WORD_EOF {
                    i = idx as u32;
                    break;
                }
                let r = get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 1, None);
                buffer[idx * 2 + 1] = r;
                if r == WORD_EOF {
                    i = idx as u32;
                    break;
                }
                idx += 1;
            }
        } else {
            i = get_words_lossless(&mut s.w, flags, &mut s.wvbits, buffer, count) as u32;
        }

        if i != sample_count {
            fatal = true;
        } else {
            let num_terms = s.num_terms as usize;
            for dpp in s.decorr_passes[..num_terms].iter_mut() {
                decorr_stereo_pass(dpp, buffer, count);
            }

            m = count & (crate::decorr::MAX_TERM - 1);

            if flags & JOINT_STEREO != 0 {
                let mut idx = 0;
                while idx < count * 2 {
                    buffer[idx + 1] = buffer[idx + 1].wrapping_sub(buffer[idx] >> 1);
                    buffer[idx] = buffer[idx].wrapping_add(buffer[idx + 1]);
                    crc = crc.wrapping_add(crc.wrapping_shl(3))
                        .wrapping_add((buffer[idx] as u32) << 1)
                        .wrapping_add(buffer[idx] as u32)
                        .wrapping_add(buffer[idx + 1] as u32);
                    idx += 2;
                }
            } else {
                let mut idx = 0;
                while idx < count * 2 {
                    crc = crc.wrapping_add(crc.wrapping_shl(3))
                        .wrapping_add((buffer[idx] as u32) << 1)
                        .wrapping_add(buffer[idx] as u32)
                        .wrapping_add(buffer[idx + 1] as u32);
                    idx += 2;
                }
            }

            let mut idx = 0;
            while idx < count * 2 {
                if (buffer[idx] as i64).abs() > mute_limit as i64
                    || (buffer[idx + 1] as i64).abs() > mute_limit as i64
                {
                    i = (idx / 2) as u32;
                    break;
                }
                idx += 16;
            }
        }
    } else if flags & HYBRID_FLAG != 0 && (flags & MONO_DATA) != 0 {
        // Hybrid lossless mono data (correction file present): per-sample
        // decorrelation interleaved with the correction words.
        let count = sample_count as usize;
        let num_terms = s.num_terms as usize;
        let mut mm = 0usize;
        i = 0;
        for idx in 0..count {
            let mut correction = 0i32;
            let mut read_word =
                get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 0, Some(&mut correction));
            if read_word == WORD_EOF {
                break;
            }
            for dpp in s.decorr_passes[..num_terms].iter_mut() {
                let (sam, k) = if dpp.term > 8 {
                    let sam = if dpp.term & 1 != 0 {
                        dpp.samples_a[0]
                            .wrapping_mul(2)
                            .wrapping_sub(dpp.samples_a[1])
                    } else {
                        (dpp.samples_a[0]
                            .wrapping_mul(3)
                            .wrapping_sub(dpp.samples_a[1]))
                            >> 1
                    };
                    dpp.samples_a[1] = dpp.samples_a[0];
                    (sam, 0usize)
                } else {
                    (
                        dpp.samples_a[mm],
                        (mm as i32 + dpp.term).rem_euclid(8) as usize,
                    )
                };
                let temp = apply_weight(dpp.weight_a, sam).wrapping_add(read_word);
                update_weight(&mut dpp.weight_a, dpp.delta, sam, read_word);
                dpp.samples_a[k] = temp;
                read_word = temp;
            }
            mm = (mm + 1) & 7;

            if flags & HYBRID_SHAPE != 0 {
                s.dc.shaping_acc[0] = s.dc.shaping_acc[0].wrapping_add(s.dc.shaping_delta[0]);
                let shaping_weight = s.dc.shaping_acc[0] >> 16;
                let mut temp = apply_weight(shaping_weight, s.dc.error[0]).wrapping_neg();
                if flags & NEW_SHAPING != 0 && shaping_weight < 0 && temp != 0 {
                    if temp == s.dc.error[0] {
                        temp = if temp < 0 { temp + 1 } else { temp - 1 };
                    }
                    s.dc.error[0] = temp.wrapping_sub(correction);
                } else {
                    s.dc.error[0] = correction.wrapping_neg();
                }
                read_word = read_word
                    .wrapping_add(correction)
                    .wrapping_sub(temp);
            } else {
                read_word = read_word.wrapping_add(correction);
            }

            crc = crc
                .wrapping_add(crc << 1)
                .wrapping_add(read_word as u32);

            if (read_word as i64).abs() > mute_limit as i64 {
                break;
            }
            buffer[idx] = read_word;
            i = (idx + 1) as u32;
        }
        m = mm;
        if i != sample_count {
            fatal = true;
        }
    } else if s.block2buff.is_some() && (flags & MONO_DATA) == 0 {
        // Hybrid lossless stereo data.
        let count = sample_count as usize;
        let num_terms = s.num_terms as usize;
        let mut mm = 0usize;
        i = 0;
        for idx in 0..count {
            let mut corr = [0i32; 2];
            let mut left =
                get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 0, Some(&mut corr[0]));
            if left == WORD_EOF {
                break;
            }
            let mut right =
                get_word(&mut s.w, flags, &mut s.wvbits, &mut s.wvcbits, 1, Some(&mut corr[1]));
            if right == WORD_EOF {
                break;
            }
            let mut left_c = 0i32;
            let mut right_c = 0i32;

            if flags & CROSS_DECORR != 0 {
                left_c = left.wrapping_add(corr[0]);
                right_c = right.wrapping_add(corr[1]);
                for dpp in s.decorr_passes[..num_terms].iter_mut() {
                    // samples are read only in this pass
                    let dpp_ref = &*dpp;
                    if dpp_ref.term > 0 {
                        let (sam_a, sam_b) = if dpp_ref.term > 8 {
                            if dpp_ref.term & 1 != 0 {
                                (
                                    dpp_ref.samples_a[0]
                                        .wrapping_mul(2)
                                        .wrapping_sub(dpp_ref.samples_a[1]),
                                    dpp_ref.samples_b[0]
                                        .wrapping_mul(2)
                                        .wrapping_sub(dpp_ref.samples_b[1]),
                                )
                            } else {
                                (
                                    (dpp_ref.samples_a[0]
                                        .wrapping_mul(3)
                                        .wrapping_sub(dpp_ref.samples_a[1]))
                                        >> 1,
                                    (dpp_ref.samples_b[0]
                                        .wrapping_mul(3)
                                        .wrapping_sub(dpp_ref.samples_b[1]))
                                        >> 1,
                                )
                            }
                        } else {
                            (dpp_ref.samples_a[mm], dpp_ref.samples_b[mm])
                        };
                        left_c = left_c.wrapping_add(apply_weight(dpp_ref.weight_a, sam_a));
                        right_c = right_c.wrapping_add(apply_weight(dpp_ref.weight_b, sam_b));
                    } else if dpp_ref.term == -1 {
                        left_c =
                            left_c.wrapping_add(apply_weight(dpp_ref.weight_a, dpp_ref.samples_a[0]));
                        right_c = right_c.wrapping_add(apply_weight(dpp_ref.weight_b, left_c));
                    } else {
                        right_c =
                            right_c.wrapping_add(apply_weight(dpp_ref.weight_b, dpp_ref.samples_b[0]));
                        if dpp_ref.term == -3 {
                            left_c = left_c
                                .wrapping_add(apply_weight(dpp_ref.weight_a, dpp_ref.samples_a[0]));
                        } else {
                            left_c = left_c.wrapping_add(apply_weight(dpp_ref.weight_a, right_c));
                        }
                    }
                }
                if flags & JOINT_STEREO != 0 {
                    right_c = right_c.wrapping_sub(left_c >> 1);
                    left_c = left_c.wrapping_add(right_c);
                }
            }

            for dpp in s.decorr_passes[..num_terms].iter_mut() {
                if dpp.term > 0 {
                    let (sam_a, sam_b, k) = if dpp.term > 8 {
                        let sam_a = if dpp.term & 1 != 0 {
                            dpp.samples_a[0]
                                .wrapping_mul(2)
                                .wrapping_sub(dpp.samples_a[1])
                        } else {
                            (dpp.samples_a[0]
                                .wrapping_mul(3)
                                .wrapping_sub(dpp.samples_a[1]))
                                >> 1
                        };
                        let sam_b = if dpp.term & 1 != 0 {
                            dpp.samples_b[0]
                                .wrapping_mul(2)
                                .wrapping_sub(dpp.samples_b[1])
                        } else {
                            (dpp.samples_b[0]
                                .wrapping_mul(3)
                                .wrapping_sub(dpp.samples_b[1]))
                                >> 1
                        };
                        dpp.samples_a[1] = dpp.samples_a[0];
                        dpp.samples_b[1] = dpp.samples_b[0];
                        (sam_a, sam_b, 0usize)
                    } else {
                        (
                            dpp.samples_a[mm],
                            dpp.samples_b[mm],
                            (mm as i32 + dpp.term).rem_euclid(8) as usize,
                        )
                    };
                    let left2 = apply_weight(dpp.weight_a, sam_a).wrapping_add(left);
                    let right2 = apply_weight(dpp.weight_b, sam_b).wrapping_add(right);
                    update_weight(&mut dpp.weight_a, dpp.delta, sam_a, left);
                    update_weight(&mut dpp.weight_b, dpp.delta, sam_b, right);
                    dpp.samples_a[k] = left2;
                    left = left2;
                    dpp.samples_b[k] = right2;
                    right = right2;
                } else if dpp.term == -1 {
                    let left2 =
                        left.wrapping_add(apply_weight(dpp.weight_a, dpp.samples_a[0]));
                    update_weight_clip(&mut dpp.weight_a, dpp.delta, dpp.samples_a[0], left);
                    left = left2;
                    let right2 = right.wrapping_add(apply_weight(dpp.weight_b, left2));
                    update_weight_clip(&mut dpp.weight_b, dpp.delta, left2, right);
                    dpp.samples_a[0] = right2;
                    right = right2;
                } else {
                    let mut right2 =
                        right.wrapping_add(apply_weight(dpp.weight_b, dpp.samples_b[0]));
                    update_weight_clip(&mut dpp.weight_b, dpp.delta, dpp.samples_b[0], right);
                    right = right2;
                    if dpp.term == -3 {
                        right2 = dpp.samples_a[0];
                        dpp.samples_a[0] = right;
                    }
                    let left2 = left.wrapping_add(apply_weight(dpp.weight_a, right2));
                    update_weight_clip(&mut dpp.weight_a, dpp.delta, right2, left);
                    dpp.samples_b[0] = left2;
                    left = left2;
                }
            }
            mm = (mm + 1) & 7;

            if flags & CROSS_DECORR == 0 {
                left_c = left.wrapping_add(corr[0]);
                right_c = right.wrapping_add(corr[1]);
                if flags & JOINT_STEREO != 0 {
                    right_c = right_c.wrapping_sub(left_c >> 1);
                    left_c = left_c.wrapping_add(right_c);
                }
            }
            if flags & JOINT_STEREO != 0 {
                right = right.wrapping_sub(left >> 1);
                left = left.wrapping_add(right);
            }

            if flags & HYBRID_SHAPE != 0 {
                corr[0] = left_c.wrapping_sub(left);
                s.dc.shaping_acc[0] = s.dc.shaping_acc[0].wrapping_add(s.dc.shaping_delta[0]);
                let shaping_weight = s.dc.shaping_acc[0] >> 16;
                let mut temp = apply_weight(shaping_weight, s.dc.error[0]).wrapping_neg();
                if flags & NEW_SHAPING != 0 && shaping_weight < 0 && temp != 0 {
                    if temp == s.dc.error[0] {
                        temp = if temp < 0 { temp + 1 } else { temp - 1 };
                    }
                    s.dc.error[0] = temp.wrapping_sub(corr[0]);
                } else {
                    s.dc.error[0] = corr[0].wrapping_neg();
                }
                left = left_c.wrapping_sub(temp);

                corr[1] = right_c.wrapping_sub(right);
                s.dc.shaping_acc[1] = s.dc.shaping_acc[1].wrapping_add(s.dc.shaping_delta[1]);
                let shaping_weight1 = s.dc.shaping_acc[1] >> 16;
                let mut temp1 = apply_weight(shaping_weight1, s.dc.error[1]).wrapping_neg();
                if flags & NEW_SHAPING != 0 && shaping_weight1 < 0 && temp1 != 0 {
                    if temp1 == s.dc.error[1] {
                        temp1 = if temp1 < 0 { temp1 + 1 } else { temp1 - 1 };
                    }
                    s.dc.error[1] = temp1.wrapping_sub(corr[1]);
                } else {
                    s.dc.error[1] = corr[1].wrapping_neg();
                }
                right = right_c.wrapping_sub(temp1);
            } else {
                left = left_c;
                right = right_c;
            }

            if (left as i64).abs() > mute_limit as i64
                || (right as i64).abs() > mute_limit as i64
            {
                break;
            }
            crc = crc
                .wrapping_add(crc.wrapping_shl(3))
                .wrapping_add((left as u32) << 1)
                .wrapping_add(left as u32)
                .wrapping_add(right as u32);
            buffer[idx * 2] = left;
            buffer[idx * 2 + 1] = right;
            i = (idx + 1) as u32;
        }
        m = mm;
        if i != sample_count {
            fatal = true;
        }
    } else {
        i = 0;
        fatal = true;
    }

    if fatal {
        let words = if flags & MONO_FLAG != 0 {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        for x in buffer.iter_mut().take(words) {
            *x = 0;
        }
        s.mute_error = true;
        i = sample_count;
        if s.wvxbits.is_open() {
            s.wvxbits.close_read();
        }
    }

    if m != 0 {
        let num_terms = s.num_terms as usize;
        for dpp in s.decorr_passes[..num_terms].iter_mut() {
            if dpp.term > 0 && dpp.term <= 8 {
                let temp_a = dpp.samples_a;
                let temp_b = dpp.samples_b;
                let mut mm = m;
                for k in 0..8 {
                    dpp.samples_a[k] = temp_a[mm];
                    dpp.samples_b[k] = temp_b[mm];
                    mm = (mm + 1) & 7;
                }
            }
        }
    }

    fixup_samples(ctx, s, buffer, i);

    if flags & FLOAT_DATA != 0 && ctx.open_flags & OPEN_NORMALIZE != 0 {
        let n = if flags & MONO_DATA != 0 {
            i as usize
        } else {
            i as usize * 2
        };
        float_normalize(
            &mut buffer[..n],
            127 - s.float_norm_exp as i32 + ctx.norm_offset,
        );
    }

    if flags & FALSE_STEREO != 0 {
        let mut dptr = i as usize * 2;
        let mut sptr = i as usize;
        let mut c = i;
        while c > 0 {
            dptr -= 1;
            sptr -= 1;
            buffer[dptr] = buffer[sptr];
            dptr -= 1;
            buffer[dptr] = buffer[sptr];
            c -= 1;
        }
    }

    s.sample_index += i as i64;
    s.crc = crc;

    if !s.mute_error && s.sample_index == block_end {
        if s.crc != s.wphdr.crc || (s.wvxbits.is_open() && s.crc_x != s.crc_wvx) {
            let words = if flags & MONO_FLAG != 0 {
                sample_count as usize
            } else {
                sample_count as usize * 2
            };
            for x in buffer.iter_mut().take(words) {
                *x = 0;
            }
            s.mute_error = true;
        }
    }

    i
}

/// Sample rate as reported by `WavpackGetSampleRate`.
pub fn effective_sample_rate(ctx: &Context) -> u32 {
    if ctx.dsd_multiplier != 0 {
        ctx.sample_rate.saturating_mul(ctx.dsd_multiplier)
    } else {
        ctx.sample_rate
    }
}

/// Sample rate from a header's `SRATE` field when no metadata overrides it.
pub fn header_sample_rate(flags: u32) -> u32 {
    if flags & SRATE_MASK == SRATE_MASK {
        44100
    } else {
        SAMPLE_RATES[((flags & SRATE_MASK) >> SRATE_LSB) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_reader_rejects_truncated_block() {
        let block = [0u8; 8];
        let mut p = 7;
        assert!(read_metadata_buff(&block, 100, &mut p).is_none());
    }

    #[test]
    fn metadata_reader_rejects_odd_size_with_zero_length() {
        // ID_ODD_SIZE with byte_length 0 is malformed: C rejects it.
        let block = [ID_ODD_SIZE, 0u8];
        let mut p = 0;
        assert!(read_metadata_buff(&block, 0, &mut p).is_none());

        // Without ID_ODD_SIZE the same zero length is a valid empty entry.
        let block = [ID_DUMMY, 0u8];
        let mut p = 0;
        let md = read_metadata_buff(&block, 0, &mut p).unwrap();
        assert_eq!(md.id, ID_DUMMY);
        assert!(md.data.is_empty());
    }

    #[test]
    fn md5_metadata_is_captured_and_gated() {
        let sum = [0x42u8; 16];
        let mut s = Stream::default();

        // Plain ID_MD5_CHECKSUM populates the sum and the config flag.
        let mut ctx = Context::default();
        let md = Metadata { id: ID_MD5_CHECKSUM, data: &sum };
        assert!(process_metadata(&mut ctx, &mut s, &md));
        assert!(ctx.md5_read);
        assert_eq!(ctx.md5_checksum, sum);
        assert_ne!(ctx.config_flags & CONFIG_MD5_CHECKSUM, 0);
        assert_ne!(ctx.mode(None) & 0x800, 0); // MODE_MD5

        // Wrong length is ignored, as in C.
        let mut ctx = Context::default();
        let md = Metadata { id: ID_MD5_CHECKSUM, data: &[1, 2, 3] };
        assert!(process_metadata(&mut ctx, &mut s, &md));
        assert!(!ctx.md5_read);

        // ALT_MD5 needs OPEN_ALT_TYPES (C fallthrough gating).
        let mut ctx = Context::default();
        let md = Metadata { id: ID_ALT_MD5_CHECKSUM, data: &sum };
        assert!(process_metadata(&mut ctx, &mut s, &md));
        assert!(!ctx.md5_read);
        let mut ctx = Context::default();
        ctx.open_flags = OPEN_ALT_TYPES;
        assert!(process_metadata(&mut ctx, &mut s, &md));
        assert!(ctx.md5_read);
        assert_eq!(ctx.md5_checksum, sum);
    }

    #[test]
    fn unpack_init_rejects_mono_data_both_flags() {
        let mut ctx = Context::default();
        let mut s = Stream::default();
        s.wphdr.flags = MONO_DATA;
        s.wphdr.block_samples = 10;
        assert!(!unpack_init(&mut ctx, &mut s));
    }
}
