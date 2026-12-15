//! Safe Rust port of minimp3's decoder core (`third_party/minimp3/minimp3.h`, CC0).
//!
//! The C source is the reference: same functions, same order of floating point
//! operations, same tables. Layer III decodes through the main path; layers I
//! and II (minimp3's `L12_*` path) through the `l12_*` functions below.

use super::tables::*;

pub const MAX_SAMPLES_PER_FRAME: usize = 1152 * 2;
pub const MAX_FREE_FORMAT_FRAME_SIZE: usize = 2304;
const MAX_FRAME_SYNC_MATCHES: usize = 10;
const MAX_L3_FRAME_PAYLOAD_BYTES: usize = MAX_FREE_FORMAT_FRAME_SIZE;
const MAX_BITRESERVOIR_BYTES: usize = 511;
const SHORT_BLOCK_TYPE: u32 = 2;
const STOP_BLOCK_TYPE: u32 = 3;
const HDR_SIZE: usize = 4;
const MODE_MONO: usize = 3;
const MODE_JOINT_STEREO: usize = 1;

const BITS_DEQUANTIZER_OUT: i32 = -1;
const MAX_SCF: i32 = 255 + BITS_DEQUANTIZER_OUT * 4 - 210;
const MAX_SCFI: i32 = (MAX_SCF + 3) & !3;

#[inline]
pub(crate) fn hdr_is_mono(h: &[u8]) -> bool {
    (h[3] & 0xC0) == 0xC0
}
#[inline]
fn hdr_is_ms_stereo(h: &[u8]) -> bool {
    (h[3] & 0xE0) == 0x60
}
#[inline]
fn hdr_is_free_format(h: &[u8]) -> bool {
    (h[2] & 0xF0) == 0
}
#[inline]
pub(crate) fn hdr_is_crc(h: &[u8]) -> bool {
    (h[1] & 1) == 0
}
#[inline]
fn hdr_test_padding(h: &[u8]) -> bool {
    (h[2] & 0x2) != 0
}
#[inline]
fn hdr_test_mpeg1(h: &[u8]) -> bool {
    (h[1] & 0x8) != 0
}
#[inline]
fn hdr_test_not_mpeg25(h: &[u8]) -> bool {
    (h[1] & 0x10) != 0
}
#[inline]
fn hdr_test_i_stereo(h: &[u8]) -> bool {
    (h[3] & 0x10) != 0
}
#[inline]
fn hdr_test_ms_stereo(h: &[u8]) -> bool {
    (h[3] & 0x20) != 0
}
#[inline]
fn hdr_get_layer(h: &[u8]) -> usize {
    ((h[1] >> 1) & 3) as usize
}
#[inline]
fn hdr_get_stereo_mode(h: &[u8]) -> usize {
    ((h[3] >> 6) & 3) as usize
}
#[inline]
fn hdr_get_stereo_mode_ext(h: &[u8]) -> usize {
    ((h[3] >> 4) & 3) as usize
}
#[inline]
fn hdr_get_bitrate(h: &[u8]) -> usize {
    (h[2] >> 4) as usize
}
#[inline]
fn hdr_get_sample_rate(h: &[u8]) -> usize {
    ((h[2] >> 2) & 3) as usize
}
#[inline]
fn hdr_get_my_sample_rate(h: &[u8]) -> usize {
    hdr_get_sample_rate(h) + ((((h[1] >> 3) & 1) + ((h[1] >> 4) & 1)) as usize) * 3
}
#[inline]
fn hdr_is_frame_576(h: &[u8]) -> bool {
    (h[1] & 14) == 2
}
#[inline]
fn hdr_is_layer_1(h: &[u8]) -> bool {
    (h[1] & 6) == 6
}

pub(crate) fn hdr_valid(h: &[u8]) -> bool {
    h.len() >= 4
        && h[0] == 0xff
        && ((h[1] & 0xF0) == 0xf0 || (h[1] & 0xFE) == 0xe2)
        && hdr_get_layer(h) != 0
        && hdr_get_bitrate(h) != 15
        && hdr_get_sample_rate(h) != 3
}

fn hdr_compare(h1: &[u8], h2: &[u8]) -> bool {
    h2.len() >= 4
        && hdr_valid(h2)
        && ((h1[1] ^ h2[1]) & 0xFE) == 0
        && ((h1[2] ^ h2[2]) & 0x0C) == 0
        && hdr_is_free_format(h1) == hdr_is_free_format(h2)
}

pub(crate) fn hdr_bitrate_kbps(h: &[u8]) -> u32 {
    let layer = hdr_get_layer(h);
    if layer == 0 {
        return 0;
    }
    2 * HALFRATE[(hdr_test_mpeg1(h) as usize) * 45 + (layer - 1) * 15 + hdr_get_bitrate(h)] as u32
}

pub(crate) fn hdr_sample_rate_hz(h: &[u8]) -> u32 {
    let mut hz = G_HZ[hdr_get_sample_rate(h)];
    if !hdr_test_mpeg1(h) {
        hz >>= 1;
    }
    if !hdr_test_not_mpeg25(h) {
        hz >>= 1;
    }
    hz
}

pub(crate) fn hdr_frame_samples(h: &[u8]) -> usize {
    if hdr_is_layer_1(h) {
        384
    } else if hdr_is_frame_576(h) {
        576
    } else {
        1152
    }
}

pub(crate) fn hdr_frame_bytes(h: &[u8], free_format_size: i32) -> i32 {
    let hz = hdr_sample_rate_hz(h) as i32;
    let mut frame_bytes = if hz > 0 {
        (hdr_frame_samples(h) as i32) * hdr_bitrate_kbps(h) as i32 * 125 / hz
    } else {
        0
    };
    if hdr_is_layer_1(h) {
        frame_bytes &= !3; // slot align
    }
    if frame_bytes != 0 { frame_bytes } else { free_format_size }
}

pub(crate) fn hdr_padding(h: &[u8]) -> i32 {
    if hdr_test_padding(h) {
        if hdr_is_layer_1(h) { 4 } else { 1 }
    } else {
        0
    }
}

/// Bit reader over a byte slice, mirroring minimp3's `bs_t`.
#[derive(Clone, Copy)]
pub(crate) struct Bs<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
    pub limit: usize,
}

impl<'a> Bs<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Bs { buf, pos: 0, limit: buf.len() * 8 }
    }
}

#[inline]
fn byte_at(buf: &[u8], i: usize) -> u8 {
    buf.get(i).copied().unwrap_or(0)
}

pub(crate) fn get_bits(bs: &mut Bs, n: usize) -> u32 {
    let s = bs.pos & 7;
    let mut shl = n as i32 + s as i32;
    let mut p = bs.pos >> 3;
    bs.pos += n;
    if bs.pos > bs.limit {
        return 0;
    }
    let mut next = (byte_at(bs.buf, p) & (255u8 >> s)) as u32;
    p += 1;
    let mut cache = 0u32;
    loop {
        shl -= 8;
        if shl <= 0 {
            break;
        }
        cache |= next << shl;
        next = byte_at(bs.buf, p) as u32;
        p += 1;
    }
    cache | (next >> (-shl))
}

#[derive(Clone, Copy)]
pub(crate) struct GrInfo {
    pub sfbtab: &'static [u8],
    pub part_23_length: u16,
    pub big_values: u16,
    pub scalefac_compress: u16,
    pub global_gain: u8,
    pub block_type: u8,
    pub mixed_block_flag: u8,
    pub n_long_sfb: u8,
    pub n_short_sfb: u8,
    pub table_select: [u8; 3],
    pub region_count: [u8; 3],
    pub subblock_gain: [u8; 3],
    pub preflag: u8,
    pub scalefac_scale: u8,
    pub count1_table: u8,
    pub scfsi: u8,
}

impl Default for GrInfo {
    fn default() -> Self {
        GrInfo {
            sfbtab: &[],
            part_23_length: 0,
            big_values: 0,
            scalefac_compress: 0,
            global_gain: 0,
            block_type: 0,
            mixed_block_flag: 0,
            n_long_sfb: 0,
            n_short_sfb: 0,
            table_select: [0; 3],
            region_count: [0; 3],
            subblock_gain: [0; 3],
            preflag: 0,
            scalefac_scale: 0,
            count1_table: 0,
            scfsi: 0,
        }
    }
}

struct Scratch {
    maindata: [u8; MAX_BITRESERVOIR_BYTES + MAX_L3_FRAME_PAYLOAD_BYTES],
    maindata_len: usize,
    bs_pos: usize,
    gr_info: [GrInfo; 4],
    grbuf: [f32; 2 * 576],
    scf: [f32; 40],
    syn: [f32; (18 + 15) * 2 * 32],
    ist_pos: [[u8; 39]; 2],
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch {
            maindata: [0; MAX_BITRESERVOIR_BYTES + MAX_L3_FRAME_PAYLOAD_BYTES],
            maindata_len: 0,
            bs_pos: 0,
            gr_info: [GrInfo::default(); 4],
            grbuf: [0.0; 2 * 576],
            scf: [0.0; 40],
            syn: [0.0; (18 + 15) * 2 * 32],
            ist_pos: [[0; 39]; 2],
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct FrameInfo {
    pub frame_bytes: i32,
    pub frame_offset: i32,
    pub channels: i32,
    pub hz: i32,
    pub layer: i32,
    pub bitrate_kbps: i32,
}

#[derive(Clone)]
pub struct Mp3Dec {
    mdct_overlap: [[f32; 9 * 32]; 2],
    qmf_state: [f32; 15 * 2 * 32],
    reserv: i32,
    free_format_bytes: i32,
    header: [u8; 4],
    reserv_buf: [u8; MAX_BITRESERVOIR_BYTES],
}

impl Default for Mp3Dec {
    fn default() -> Self {
        Mp3Dec {
            mdct_overlap: [[0.0; 9 * 32]; 2],
            qmf_state: [0.0; 15 * 2 * 32],
            reserv: 0,
            free_format_bytes: 0,
            header: [0; 4],
            reserv_buf: [0; MAX_BITRESERVOIR_BYTES],
        }
    }
}

pub fn mp3dec_init(dec: &mut Mp3Dec) {
    dec.header[0] = 0;
}

pub(crate) fn l3_read_side_info(bs: &mut Bs, gr: &mut [GrInfo; 4], hdr: &[u8]) -> i32 {
    let mut tables: u32;
    let mut scfsi: u32 = 0;
    let main_data_begin: i32;
    let mut part_23_sum: i32 = 0;
    let mut sr_idx = hdr_get_my_sample_rate(hdr);
    if sr_idx != 0 {
        sr_idx -= 1;
    }
    let mut gr_count = if hdr_is_mono(hdr) { 1 } else { 2 };

    if hdr_test_mpeg1(hdr) {
        gr_count *= 2;
        main_data_begin = get_bits(bs, 9) as i32;
        scfsi = get_bits(bs, 7 + gr_count);
    } else {
        main_data_begin = (get_bits(bs, 8 + gr_count) >> gr_count) as i32;
    }

    let mut g = 0usize;
    loop {
        if hdr_is_mono(hdr) {
            scfsi <<= 4;
        }
        let gi = &mut gr[g];
        gi.part_23_length = get_bits(bs, 12) as u16;
        part_23_sum += gi.part_23_length as i32;
        gi.big_values = get_bits(bs, 9) as u16;
        if gi.big_values > 288 {
            return -1;
        }
        gi.global_gain = get_bits(bs, 8) as u8;
        gi.scalefac_compress = get_bits(bs, if hdr_test_mpeg1(hdr) { 4 } else { 9 }) as u16;
        gi.sfbtab = &G_SCF_LONG[sr_idx * 23..sr_idx * 23 + 23];
        gi.n_long_sfb = 22;
        gi.n_short_sfb = 0;
        if get_bits(bs, 1) != 0 {
            gi.block_type = get_bits(bs, 2) as u8;
            if gi.block_type == 0 {
                return -1;
            }
            gi.mixed_block_flag = get_bits(bs, 1) as u8;
            gi.region_count[0] = 7;
            gi.region_count[1] = 255;
            if gi.block_type as u32 == SHORT_BLOCK_TYPE {
                scfsi &= 0x0F0F;
                if gi.mixed_block_flag == 0 {
                    gi.region_count[0] = 8;
                    gi.sfbtab = &G_SCF_SHORT[sr_idx * 40..sr_idx * 40 + 40];
                    gi.n_long_sfb = 0;
                    gi.n_short_sfb = 39;
                } else {
                    gi.sfbtab = &G_SCF_MIXED[sr_idx * 40..sr_idx * 40 + 40];
                    gi.n_long_sfb = if hdr_test_mpeg1(hdr) { 8 } else { 6 };
                    gi.n_short_sfb = 30;
                }
            }
            tables = get_bits(bs, 10);
            tables <<= 5;
            gi.subblock_gain[0] = get_bits(bs, 3) as u8;
            gi.subblock_gain[1] = get_bits(bs, 3) as u8;
            gi.subblock_gain[2] = get_bits(bs, 3) as u8;
        } else {
            gi.block_type = 0;
            gi.mixed_block_flag = 0;
            tables = get_bits(bs, 15);
            gi.region_count[0] = get_bits(bs, 4) as u8;
            gi.region_count[1] = get_bits(bs, 3) as u8;
            gi.region_count[2] = 255;
        }
        gi.table_select[0] = (tables >> 10) as u8;
        gi.table_select[1] = ((tables >> 5) & 31) as u8;
        gi.table_select[2] = (tables & 31) as u8;
        gi.preflag = if hdr_test_mpeg1(hdr) {
            get_bits(bs, 1) as u8
        } else if gi.scalefac_compress >= 500 {
            1
        } else {
            0
        };
        gi.scalefac_scale = get_bits(bs, 1) as u8;
        gi.count1_table = get_bits(bs, 1) as u8;
        gi.scfsi = ((scfsi >> 12) & 15) as u8;
        scfsi <<= 4;
        g += 1;
        gr_count -= 1;
        if gr_count == 0 {
            break;
        }
    }

    if part_23_sum as i64 + bs.pos as i64 > bs.limit as i64 + main_data_begin as i64 * 8 {
        return -1;
    }
    main_data_begin
}

fn l3_read_scalefactors(
    scf: &mut [u8],
    ist_pos: &mut [u8],
    scf_size: &[u8],
    scf_count: &[u8],
    bitbuf: &mut Bs,
    mut scfsi: i32,
) {
    let mut scf_i = 0usize;
    let mut ist_i = 0usize;
    let mut i = 0usize;
    while i < 4 && scf_count[i] != 0 {
        let cnt = scf_count[i] as usize;
        if scfsi & 8 != 0 {
            scf[scf_i..scf_i + cnt].copy_from_slice(&ist_pos[ist_i..ist_i + cnt]);
        } else {
            let bits = scf_size[i] as usize;
            if bits == 0 {
                scf[scf_i..scf_i + cnt].fill(0);
                ist_pos[ist_i..ist_i + cnt].fill(0);
            } else {
                let max_scf: i32 = if scfsi < 0 { (1 << bits) - 1 } else { -1 };
                for k in 0..cnt {
                    let s = get_bits(bitbuf, bits) as i32;
                    ist_pos[ist_i + k] = if s == max_scf { u8::MAX } else { s as u8 };
                    scf[scf_i + k] = s as u8;
                }
            }
        }
        ist_i += cnt;
        scf_i += cnt;
        i += 1;
        scfsi *= 2;
    }
    // C writes these at the advanced pointer, i.e. just past the last band
    let n = scf_i;
    if n + 3 <= scf.len() {
        scf[n] = 0;
        scf[n + 1] = 0;
        scf[n + 2] = 0;
    }
}

fn l3_ldexp_q2(mut y: f32, mut exp_q2: i32) -> f32 {
    loop {
        let e = (30 * 4).min(exp_q2);
        let scale = if e >= 0 {
            ((1u32 << 30) >> (e >> 2)) as f32
        } else {
            0.0 // unreachable for valid streams; the C shift is undefined here
        };
        y *= G_EXPFRAC[(e & 3) as usize] * scale;
        exp_q2 -= e;
        if exp_q2 <= 0 {
            break;
        }
    }
    y
}

fn l3_decode_scalefactors(
    hdr: &[u8],
    ist_pos: &mut [u8],
    bs: &mut Bs,
    gr: &GrInfo,
    scf: &mut [f32],
    ch: usize,
) {
    let idx = (gr.n_short_sfb != 0) as usize + (gr.n_long_sfb == 0) as usize;
    let mut scf_partition = idx * 28;
    let mut scf_size = [0u8; 4];
    let mut iscf = [0u8; 40];
    let scf_shift = gr.scalefac_scale as i32 + 1;
    let mut scfsi = gr.scfsi as i32;

    if hdr_test_mpeg1(hdr) {
        let part = G_SCFC_DECODE[gr.scalefac_compress as usize] as usize;
        scf_size[0] = (part >> 2) as u8;
        scf_size[1] = (part >> 2) as u8;
        scf_size[2] = (part & 3) as u8;
        scf_size[3] = (part & 3) as u8;
    } else {
        let ist = (hdr_test_i_stereo(hdr) && ch != 0) as i32;
        let mut sfc = (gr.scalefac_compress >> ist) as i32;
        let mut k = ist * 3 * 4;
        while sfc >= 0 {
            let mut modprod = 1i32;
            for i in (0..4).rev() {
                let m = *G_MOD.get(k as usize + i).unwrap_or(&1) as i32;
                scf_size[i] = (sfc / modprod % m) as u8;
                modprod *= m;
            }
            sfc -= modprod;
            k += 4;
        }
        scf_partition = (scf_partition + k as usize).min(G_SCF_PARTITIONS.len());
        scfsi = -16;
    }
    l3_read_scalefactors(
        &mut iscf,
        ist_pos,
        &scf_size,
        &G_SCF_PARTITIONS[scf_partition..],
        bs,
        scfsi,
    );

    if gr.n_short_sfb != 0 {
        let sh = 3 - scf_shift;
        let mut i = 0usize;
        while i < gr.n_short_sfb as usize {
            iscf[gr.n_long_sfb as usize + i] += gr.subblock_gain[0] << sh;
            iscf[gr.n_long_sfb as usize + i + 1] += gr.subblock_gain[1] << sh;
            iscf[gr.n_long_sfb as usize + i + 2] += gr.subblock_gain[2] << sh;
            i += 3;
        }
    } else if gr.preflag != 0 {
        for i in 0..10 {
            iscf[11 + i] += G_PREAMP[i];
        }
    }

    let gain_exp = gr.global_gain as i32 + BITS_DEQUANTIZER_OUT * 4
        - 210
        - if hdr_is_ms_stereo(hdr) { 2 } else { 0 };
    let gain = l3_ldexp_q2((1 << (MAX_SCFI / 4)) as f32, MAX_SCFI - gain_exp);
    for i in 0..(gr.n_long_sfb as usize + gr.n_short_sfb as usize) {
        scf[i] = l3_ldexp_q2(gain, (iscf[i] as i32) << scf_shift);
    }
}

fn l3_pow_43(x: i32) -> f32 {
    let mut mult = 256.0f32;
    let mut x = x;
    if x < 129 {
        return G_POW43[16 + x as usize];
    }
    if x < 1024 {
        mult = 16.0;
        x <<= 3;
    }
    let sign = 2 * x & 64;
    let frac = ((x & 63) - sign) as f32 / ((x & !63) + sign) as f32;
    G_POW43[16 + ((x + sign) >> 6) as usize] * (1.0 + frac * ((4.0 / 3.0) + frac * (2.0 / 9.0))) * mult
}

#[inline]
fn tab_at(i: usize) -> i32 {
    TABS.get(i).copied().unwrap_or(0) as i32
}

fn l3_huffman(
    dst: &mut [f32],
    bs: &mut Bs,
    gr_info: &GrInfo,
    scf: &[f32],
    layer3gr_limit: usize,
) -> bool {
    let sfb = gr_info.sfbtab;
    let mut bs_next = bs.pos / 8;
    let mut bs_cache = (((byte_at(bs.buf, bs_next) as u32 * 256
        + byte_at(bs.buf, bs_next + 1) as u32)
        * 256
        + byte_at(bs.buf, bs_next + 2) as u32)
        * 256
        + byte_at(bs.buf, bs_next + 3) as u32)
        << (bs.pos & 7);
    let mut bs_sh: i32 = (bs.pos & 7) as i32 - 8;
    bs_next += 4;

    macro_rules! peek {
        ($n:expr) => {
            bs_cache >> (32 - $n)
        };
    }
    macro_rules! flush {
        ($n:expr) => {{
            let n: u32 = $n as u32;
            bs_cache = bs_cache.wrapping_shl(n);
            bs_sh += n as i32;
        }};
    }
    macro_rules! check_bits {
        () => {
            while bs_sh >= 0 {
                bs_cache |= (byte_at(bs.buf, bs_next) as u32).wrapping_shl(bs_sh as u32);
                bs_next += 1;
                bs_sh -= 8;
            }
        };
    }
    macro_rules! bs_pos {
        () => {
            (bs_next as i64) * 8 - 24 + bs_sh as i64
        };
    }

    let mut one = 0.0f32;
    let mut ireg = 0usize;
    let mut big_val_cnt = gr_info.big_values as i32;
    let mut sfb_i = 0usize;
    let mut scf_i = 0usize;
    let mut dst_i = 0usize;

    while big_val_cnt > 0 {
        let tab_num = gr_info.table_select[ireg] as usize;
        let mut sfb_cnt = gr_info.region_count[ireg] as i32;
        ireg += 1;
        let codebook = TABINDEX[tab_num] as usize;
        let linbits = G_LINBITS[tab_num] as usize;
        loop {
            let np = (sfb.get(sfb_i).copied().unwrap_or(0) / 2) as i32;
            sfb_i += 1;
            let mut pairs = big_val_cnt.min(np);
            one = scf.get(scf_i).copied().unwrap_or(0.0);
            scf_i += 1;
            loop {
                let mut w = 5usize;
                let mut leaf = tab_at(codebook + peek!(w) as usize);
                while leaf < 0 {
                    flush!(w);
                    w = (leaf & 7) as usize;
                    leaf = tab_at((codebook as i32 + peek!(w) as i32 - (leaf >> 3)) as usize);
                }
                flush!(leaf >> 8);

                let mut j = 0;
                while j < 2 {
                    let lsb = (leaf & 0x0F) as usize;
                    if linbits != 0 && lsb == 15 {
                        let l = lsb + peek!(linbits) as usize;
                        flush!(linbits);
                        check_bits!();
                        if let Some(d) = dst.get_mut(dst_i) {
                            *d = one
                                * l3_pow_43(l as i32)
                                * if (bs_cache as i32) < 0 { -1.0 } else { 1.0 };
                        }
                    } else {
                        if let Some(d) = dst.get_mut(dst_i) {
                            *d = G_POW43[16 + lsb - 16 * ((bs_cache >> 31) as usize)] * one;
                        }
                    }
                    flush!(if lsb != 0 { 1 } else { 0 });
                    leaf >>= 4;
                    dst_i += 1;
                    j += 1;
                }
                check_bits!();
                pairs -= 1;
                if pairs == 0 {
                    break;
                }
            }
            big_val_cnt -= np;
            sfb_cnt -= 1;
            if !(big_val_cnt > 0 && sfb_cnt >= 0) {
                break;
            }
        }
    }
    let overread = bs_pos!() > layer3gr_limit as i64;

    let mut np = 1 - big_val_cnt;
    loop {
        let codebook_count1: &[u8; 28] = if gr_info.count1_table != 0 {
            // tab33 has 16 entries; use the first 16 of a 28 view via a local copy
            &TAB33_PADDED
        } else {
            &TAB32
        };
        let mut leaf = codebook_count1[peek!(4) as usize] as i32;
        if leaf & 8 == 0 {
            let sh = 32 - (leaf & 3);
            leaf = codebook_count1[((leaf >> 3) + ((bs_cache << 4 >> sh) as i32)) as usize] as i32;
        }
        flush!((leaf & 7) as usize);
        if bs_pos!() > layer3gr_limit as i64 {
            break;
        }
        macro_rules! reload_scalefactor {
            () => {
                np -= 1;
                if np == 0 {
                    np = (sfb.get(sfb_i).copied().unwrap_or(0) / 2) as i32;
                    sfb_i += 1;
                    if np == 0 {
                        break;
                    }
                    one = scf.get(scf_i).copied().unwrap_or(0.0);
                    scf_i += 1;
                }
            };
        }
        macro_rules! deq_count1 {
            ($s:expr) => {
                if leaf & (128 >> $s) != 0 {
                    if let Some(d) = dst.get_mut(dst_i + $s) {
                        *d = if (bs_cache as i32) < 0 { -one } else { one };
                    }
                    flush!(1);
                }
            };
        }
        reload_scalefactor!();
        deq_count1!(0);
        deq_count1!(1);
        reload_scalefactor!();
        deq_count1!(2);
        deq_count1!(3);
        check_bits!();
        dst_i += 4;
    }

    bs.pos = layer3gr_limit;
    overread
}

/// `tab33` padded to 28 entries so both count1 codebooks share one index type.
/// Only the first 16 entries are ever addressed for tab33 (4-bit peek and the
/// (leaf >> 3) + 2-bit offset stay below 16).
const TAB33_PADDED: [u8; 28] = {
    let mut t = [0u8; 28];
    let mut i = 0;
    while i < 16 {
        t[i] = TAB33[i];
        i += 1;
    }
    t
};

fn l3_midside_stereo(left: &mut [f32], n: usize) {
    for i in 0..n {
        let a = left[i];
        let b = left[576 + i];
        left[i] = a + b;
        left[576 + i] = a - b;
    }
}

fn l3_intensity_stereo_band(left: &mut [f32], n: usize, kl: f32, kr: f32) {
    for i in 0..n {
        left[576 + i] = left[i] * kr;
        left[i] *= kl;
    }
}

fn l3_stereo_top_band(right: &[f32], sfb: &[u8], nbands: usize, max_band: &mut [i32; 3]) {
    max_band[0] = -1;
    max_band[1] = -1;
    max_band[2] = -1;
    let mut off = 0usize;
    for i in 0..nbands {
        let len = sfb.get(i).copied().unwrap_or(0) as usize;
        let mut k = 0usize;
        while k < len {
            let a = right.get(off + k).copied().unwrap_or(0.0);
            let b = right.get(off + k + 1).copied().unwrap_or(0.0);
            if a != 0.0 || b != 0.0 {
                max_band[i % 3] = i as i32;
                break;
            }
            k += 2;
        }
        off += len;
    }
}

fn l3_stereo_process(
    left: &mut [f32],
    ist_pos: &[u8],
    sfb: &[u8],
    hdr: &[u8],
    max_band: &[i32; 3],
    mpeg2_sh: u32,
) {
    let max_pos: u32 = if hdr_test_mpeg1(hdr) { 7 } else { 64 };
    let mut off = 0usize;
    let mut i = 0usize;
    while sfb.get(i).copied().unwrap_or(0) != 0 {
        let len = sfb[i] as usize;
        let ipos = ist_pos.get(i).copied().unwrap_or(0) as u32;
        if (i as i32) > max_band[i % 3] && ipos < max_pos {
            let s = if hdr_test_ms_stereo(hdr) { 1.41421356f32 } else { 1.0 };
            let (mut kl, mut kr);
            if hdr_test_mpeg1(hdr) {
                kl = G_PAN[2 * ipos as usize];
                kr = G_PAN[2 * ipos as usize + 1];
            } else {
                kl = 1.0;
                kr = l3_ldexp_q2(1.0, (((ipos + 1) >> 1) << mpeg2_sh) as i32);
                if ipos & 1 != 0 {
                    kl = kr;
                    kr = 1.0;
                }
            }
            l3_intensity_stereo_band(&mut left[off..], len, kl * s, kr * s);
        } else if hdr_test_ms_stereo(hdr) {
            for k in 0..len {
                let a = left[off + k];
                let b = left[576 + off + k];
                left[off + k] = a + b;
                left[576 + off + k] = a - b;
            }
        }
        off += len;
        i += 1;
    }
}

fn l3_intensity_stereo(left: &mut [f32], ist_pos: &mut [u8], gr: &[GrInfo], hdr: &[u8]) {
    let mut max_band = [0i32; 3];
    let n_sfb = gr[0].n_long_sfb as usize + gr[0].n_short_sfb as usize;
    let max_blocks = if gr[0].n_short_sfb != 0 { 3 } else { 1 };

    l3_stereo_top_band(&left[576..], gr[0].sfbtab, n_sfb, &mut max_band);
    if gr[0].n_long_sfb != 0 {
        max_band[0] = max_band[0].max(max_band[1]).max(max_band[2]);
        max_band[1] = max_band[0];
        max_band[2] = max_band[0];
    }
    for i in 0..max_blocks {
        let default_pos = if hdr_test_mpeg1(hdr) { 3 } else { 0 };
        let itop = n_sfb - max_blocks + i;
        let prev = itop as i32 - max_blocks as i32;
        let val = if max_band[i] >= prev || prev < 0 {
            default_pos
        } else {
            ist_pos[prev as usize]
        };
        if let Some(slot) = ist_pos.get_mut(itop) {
            *slot = val;
        }
    }
    let mpeg2_sh = (gr[1].scalefac_compress & 1) as u32;
    l3_stereo_process(left, ist_pos, gr[0].sfbtab, hdr, &max_band, mpeg2_sh);
}

fn l3_reorder(grbuf: &mut [f32], scratch: &mut [f32], sfb: &[u8]) {
    let mut src = 0usize;
    let mut dst = 0usize;
    let mut sfb_i = 0usize;
    loop {
        let len = sfb.get(sfb_i).copied().unwrap_or(0) as usize;
        if len == 0 {
            break;
        }
        sfb_i += 3;
        for _ in 0..len {
            let a = grbuf.get(src).copied().unwrap_or(0.0);
            let b = grbuf.get(src + len).copied().unwrap_or(0.0);
            let c = grbuf.get(src + 2 * len).copied().unwrap_or(0.0);
            if dst + 2 < scratch.len() {
                scratch[dst] = a;
                scratch[dst + 1] = b;
                scratch[dst + 2] = c;
            }
            dst += 3;
            src += 1;
        }
        src += 2 * len;
    }
    grbuf[..dst].copy_from_slice(&scratch[..dst]);
}

fn l3_antialias(grbuf: &mut [f32], mut nbands: i32) {
    let mut off = 0usize;
    while nbands > 0 {
        for i in 0..8 {
            let u = grbuf[off + 18 + i];
            let d = grbuf[off + 17 - i];
            grbuf[off + 18 + i] = u * G_AA[i] - d * G_AA[8 + i];
            grbuf[off + 17 - i] = u * G_AA[8 + i] + d * G_AA[i];
        }
        off += 18;
        nbands -= 1;
    }
}

fn l3_dct3_9(y: &mut [f32; 9]) {
    let (mut s0, mut s1, mut s2, mut s3, mut s4, mut s5, mut s6, mut s7, mut s8);
    let (mut t0, mut t2, mut t4);

    s0 = y[0];
    s2 = y[2];
    s4 = y[4];
    s6 = y[6];
    s8 = y[8];
    t0 = s0 + s6 * 0.5;
    s0 -= s6;
    t4 = (s4 + s2) * 0.93969262;
    t2 = (s8 + s2) * 0.76604444;
    s6 = (s4 - s8) * 0.17364818;
    s4 += s8 - s2;

    s2 = s0 - s4 * 0.5;
    y[4] = s4 + s0;
    s8 = t0 - t2 + s6;
    s0 = t0 - t4 + t2;
    s4 = t0 + t4 - s6;

    s1 = y[1];
    s3 = y[3];
    s5 = y[5];
    s7 = y[7];

    s3 *= 0.86602540;
    t0 = (s5 + s1) * 0.98480775;
    t4 = (s5 - s7) * 0.34202014;
    t2 = (s1 + s7) * 0.64278761;
    s1 = (s1 - s5 - s7) * 0.86602540;

    s5 = t0 - s3 - t2;
    s7 = t4 - s3 - t0;
    s3 = t4 + s3 - t2;

    y[0] = s4 - s7;
    y[1] = s2 + s1;
    y[2] = s0 - s3;
    y[3] = s8 + s5;
    y[5] = s8 - s5;
    y[6] = s0 + s3;
    y[7] = s2 - s1;
    y[8] = s4 + s7;
}

fn l3_imdct36(grbuf: &mut [f32], overlap: &mut [f32], window: &[f32], nbands: usize) {
    for j in 0..nbands {
        let g = j * 18;
        let o = j * 9;
        let mut co = [0.0f32; 9];
        let mut si = [0.0f32; 9];
        co[0] = -grbuf[g];
        si[0] = grbuf[g + 17];
        for i in 0..4 {
            si[8 - 2 * i] = grbuf[g + 4 * i + 1] - grbuf[g + 4 * i + 2];
            co[1 + 2 * i] = grbuf[g + 4 * i + 1] + grbuf[g + 4 * i + 2];
            si[7 - 2 * i] = grbuf[g + 4 * i + 4] - grbuf[g + 4 * i + 3];
            co[2 + 2 * i] = -(grbuf[g + 4 * i + 3] + grbuf[g + 4 * i + 4]);
        }
        l3_dct3_9(&mut co);
        l3_dct3_9(&mut si);

        si[1] = -si[1];
        si[3] = -si[3];
        si[5] = -si[5];
        si[7] = -si[7];

        for i in 0..9 {
            let ovl = overlap[o + i];
            let sum = co[i] * G_TWID9[9 + i] + si[i] * G_TWID9[i];
            overlap[o + i] = co[i] * G_TWID9[i] - si[i] * G_TWID9[9 + i];
            grbuf[g + i] = ovl * window[i] - sum * window[9 + i];
            grbuf[g + 17 - i] = ovl * window[9 + i] + sum * window[i];
        }
    }
}

fn l3_idct3(x0: f32, x1: f32, x2: f32, dst: &mut [f32]) {
    let m1 = x1 * 0.86602540;
    let a1 = x0 - x2 * 0.5;
    dst[1] = x0 + x2;
    dst[0] = a1 + m1;
    dst[2] = a1 - m1;
}

fn l3_imdct12(x: &[f32], dst: &mut [f32], overlap: &mut [f32]) {
    let mut co = [0.0f32; 3];
    let mut si = [0.0f32; 3];

    l3_idct3(-x[0], x[6] + x[3], x[12] + x[9], &mut co);
    l3_idct3(x[15], x[12] - x[9], x[6] - x[3], &mut si);
    si[1] = -si[1];

    for i in 0..3 {
        let ovl = overlap[i];
        let sum = co[i] * G_TWID3[3 + i] + si[i] * G_TWID3[i];
        overlap[i] = co[i] * G_TWID3[i] - si[i] * G_TWID3[3 + i];
        dst[i] = ovl * G_TWID3[2 - i] - sum * G_TWID3[5 - i];
        dst[5 - i] = ovl * G_TWID3[5 - i] + sum * G_TWID3[2 - i];
    }
}

fn l3_imdct_short(grbuf: &mut [f32], overlap: &mut [f32], mut nbands: usize) {
    let mut g = 0usize;
    let mut o = 0usize;
    while nbands > 0 {
        let mut tmp = [0.0f32; 18];
        tmp.copy_from_slice(&grbuf[g..g + 18]);
        grbuf[g..g + 6].copy_from_slice(&overlap[o..o + 6]);
        let (ov_lo, ov_hi) = overlap[o..o + 9].split_at_mut(6);
        l3_imdct12(&tmp, &mut grbuf[g + 6..g + 12], ov_hi);
        l3_imdct12(&tmp[1..], &mut grbuf[g + 12..g + 18], ov_hi);
        l3_imdct12(&tmp[2..], ov_lo, ov_hi);
        o += 9;
        g += 18;
        nbands -= 1;
    }
}

fn l3_change_sign(grbuf: &mut [f32]) {
    let mut off = 18usize;
    let mut b = 0;
    while b < 32 {
        for i in (1..18).step_by(2) {
            grbuf[off + i] = -grbuf[off + i];
        }
        off += 36;
        b += 2;
    }
}

fn l3_imdct_gr(grbuf: &mut [f32], overlap: &mut [f32], block_type: u32, n_long_bands: u32) {
    let mut g = 0usize;
    let mut o = 0usize;
    if n_long_bands != 0 {
        l3_imdct36(grbuf, overlap, &G_MDCT_WINDOW[..18], n_long_bands as usize);
        g += 18 * n_long_bands as usize;
        o += 9 * n_long_bands as usize;
    }
    if block_type == SHORT_BLOCK_TYPE {
        l3_imdct_short(&mut grbuf[g..], &mut overlap[o..], 32 - n_long_bands as usize);
    } else {
        let win = if block_type == STOP_BLOCK_TYPE { &G_MDCT_WINDOW[18..36] } else { &G_MDCT_WINDOW[..18] };
        l3_imdct36(&mut grbuf[g..], &mut overlap[o..], win, 32 - n_long_bands as usize);
    }
}

fn l3_save_reservoir(h: &mut Mp3Dec, bs_pos: usize, bs_limit: usize, maindata: &[u8]) {
    let mut pos = (bs_pos + 7) / 8;
    // bs_limit is the maindata length in bytes (the C bs.limit is that times 8)
    let mut remains = bs_limit as i32 - pos as i32;
    if remains > MAX_BITRESERVOIR_BYTES as i32 {
        pos += (remains - MAX_BITRESERVOIR_BYTES as i32) as usize;
        remains = MAX_BITRESERVOIR_BYTES as i32;
    }
    if remains > 0 {
        let r = remains as usize;
        h.reserv_buf[..r].copy_from_slice(&maindata[pos..pos + r]);
    }
    h.reserv = remains;
}

fn l3_restore_reservoir(
    h: &Mp3Dec,
    bs: &Bs,
    maindata: &mut [u8],
    maindata_len: &mut usize,
    bs_pos: &mut usize,
    main_data_begin: i32,
) -> bool {
    let frame_bytes = (bs.limit - bs.pos) / 8;
    let bytes_have = h.reserv.min(main_data_begin).max(0) as usize;
    let from = (h.reserv - main_data_begin).max(0) as usize;
    maindata[..bytes_have].copy_from_slice(&h.reserv_buf[from..from + bytes_have]);
    let frame_start = bs.pos / 8;
    maindata[bytes_have..bytes_have + frame_bytes]
        .copy_from_slice(&bs.buf[frame_start..frame_start + frame_bytes]);
    *maindata_len = bytes_have + frame_bytes;
    *bs_pos = 0;
    h.reserv >= main_data_begin
}

fn l3_decode(h: &mut Mp3Dec, s: &mut Scratch, gr_base: usize, nch: usize) {
    let header = h.header;
    let Scratch { maindata, maindata_len, bs_pos, gr_info, grbuf, scf, syn, ist_pos } = s;
    let mut bs = Bs { buf: &maindata[..*maindata_len], pos: *bs_pos, limit: *maindata_len * 8 };

    for ch in 0..nch {
        let limit = bs.pos + gr_info[gr_base + ch].part_23_length as usize;
        l3_decode_scalefactors(&header, &mut ist_pos[ch], &mut bs, &gr_info[gr_base + ch], scf, ch);
        if l3_huffman(
            &mut grbuf[ch * 576..ch * 576 + 576],
            &mut bs,
            &gr_info[gr_base + ch],
            scf,
            limit,
        ) {
            grbuf[ch * 576..ch * 576 + 576].fill(0.0);
        }
    }

    if hdr_test_i_stereo(&header) {
        l3_intensity_stereo(grbuf, &mut ist_pos[1], &gr_info[gr_base..], &header);
    } else if hdr_is_ms_stereo(&header) {
        l3_midside_stereo(grbuf, 576);
    }

    for ch in 0..nch {
        let gi = &gr_info[gr_base + ch];
        let mut aa_bands = 31i32;
        let n_long_bands = (if gi.mixed_block_flag != 0 { 2 } else { 0 })
            << (hdr_get_my_sample_rate(&header) == 2) as u32;

        if gi.n_short_sfb != 0 {
            aa_bands = n_long_bands as i32 - 1;
            l3_reorder(
                &mut grbuf[ch * 576 + n_long_bands as usize * 18..],
                syn,
                &gi.sfbtab[gi.n_long_sfb as usize..],
            );
        }

        l3_antialias(&mut grbuf[ch * 576..ch * 576 + 576], aa_bands);
        l3_imdct_gr(
            &mut grbuf[ch * 576..ch * 576 + 576],
            &mut h.mdct_overlap[ch],
            gi.block_type as u32,
            n_long_bands,
        );
        l3_change_sign(&mut grbuf[ch * 576..ch * 576 + 576]);
    }
    *bs_pos = bs.pos;
}


// ---------------------------------------------------------------------------
// MPEG audio layers I and II (minimp3's L12_* path)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct L12SubbandAlloc {
    tab_offset: u8,
    code_tab_width: u8,
    band_count: u8,
}

#[derive(Clone, Copy)]
struct L12ScaleInfo {
    scf: [f32; 3 * 64],
    total_bands: u8,
    stereo_bands: u8,
    bitalloc: [u8; 64],
    scfcod: [u8; 64],
}

impl Default for L12ScaleInfo {
    fn default() -> Self {
        L12ScaleInfo {
            scf: [0.0; 3 * 64],
            total_bands: 0,
            stereo_bands: 0,
            bitalloc: [0; 64],
            scfcod: [0; 64],
        }
    }
}

fn l12_subband_alloc_table(hdr: &[u8], sci: &mut L12ScaleInfo) -> &'static [L12SubbandAlloc] {
    const ALLOC_L1: [L12SubbandAlloc; 1] = [L12SubbandAlloc { tab_offset: 76, code_tab_width: 4, band_count: 32 }];
    const ALLOC_L2M2: [L12SubbandAlloc; 3] = [
        L12SubbandAlloc { tab_offset: 60, code_tab_width: 4, band_count: 4 },
        L12SubbandAlloc { tab_offset: 44, code_tab_width: 3, band_count: 7 },
        L12SubbandAlloc { tab_offset: 44, code_tab_width: 2, band_count: 19 },
    ];
    const ALLOC_L2M1: [L12SubbandAlloc; 4] = [
        L12SubbandAlloc { tab_offset: 0, code_tab_width: 4, band_count: 3 },
        L12SubbandAlloc { tab_offset: 16, code_tab_width: 4, band_count: 8 },
        L12SubbandAlloc { tab_offset: 32, code_tab_width: 3, band_count: 12 },
        L12SubbandAlloc { tab_offset: 40, code_tab_width: 2, band_count: 7 },
    ];
    const ALLOC_L2M1_LOWRATE: [L12SubbandAlloc; 2] = [
        L12SubbandAlloc { tab_offset: 44, code_tab_width: 4, band_count: 2 },
        L12SubbandAlloc { tab_offset: 44, code_tab_width: 3, band_count: 10 },
    ];

    let mode = hdr_get_stereo_mode(hdr);
    let stereo_bands = if mode == MODE_MONO {
        0
    } else if mode == MODE_JOINT_STEREO {
        (hdr_get_stereo_mode_ext(hdr) << 2) + 4
    } else {
        32
    };

    let (mut alloc, mut nbands): (&'static [L12SubbandAlloc], usize);
    if hdr_is_layer_1(hdr) {
        alloc = &ALLOC_L1;
        nbands = 32;
    } else if !hdr_test_mpeg1(hdr) {
        alloc = &ALLOC_L2M2;
        nbands = 30;
    } else {
        let sample_rate_idx = hdr_get_sample_rate(hdr);
        let mut kbps = hdr_bitrate_kbps(hdr) >> (mode != MODE_MONO) as u32;
        if kbps == 0 {
            // free-format
            kbps = 192;
        }
        alloc = &ALLOC_L2M1;
        nbands = 27;
        if kbps < 56 {
            alloc = &ALLOC_L2M1_LOWRATE;
            nbands = if sample_rate_idx == 2 { 12 } else { 8 };
        } else if kbps >= 96 && sample_rate_idx != 1 {
            nbands = 30;
        }
    }

    sci.total_bands = nbands as u8;
    sci.stereo_bands = stereo_bands.min(nbands) as u8;
    alloc
}

fn l12_read_scalefactors(
    bs: &mut Bs,
    pba: &[u8],
    scfcod: &[u8],
    bands: usize,
    scf: &mut [f32],
) {
    let mut scf_i = 0usize;
    for i in 0..bands {
        let mut s = 0.0f32;
        let ba = pba[i] as usize;
        let mask = if ba != 0 { 4 + ((19 >> scfcod[i]) & 3) } else { 0 };
        let mut m = 4;
        while m != 0 {
            if mask & m != 0 {
                let b = get_bits(bs, 6) as usize;
                let idx = ba as isize * 3 - 6 + (b % 3) as isize;
                let deq = if idx >= 0 {
                    G_DEQ_L12.get(idx as usize).copied().unwrap_or(0.0)
                } else {
                    0.0
                };
                s = deq * ((1u32 << 21) >> (b / 3)) as f32;
            }
            if scf_i < scf.len() {
                scf[scf_i] = s;
            }
            scf_i += 1;
            m >>= 1;
        }
    }
}

fn l12_read_scale_info(hdr: &[u8], bs: &mut Bs, sci: &mut L12ScaleInfo) {
    let alloc = l12_subband_alloc_table(hdr, sci);

    let mut k = 0usize;
    let mut ba_bits = 0usize;
    let mut ba_code_off = 0usize;
    let mut alloc_i = 0usize;

    for i in 0..sci.total_bands as usize {
        if i == k {
            let a = alloc[alloc_i];
            alloc_i += 1;
            k += a.band_count as usize;
            ba_bits = a.code_tab_width as usize;
            ba_code_off = a.tab_offset as usize;
        }
        let mut ba = G_BITALLOC_CODE_TAB[ba_code_off + get_bits(bs, ba_bits) as usize];
        sci.bitalloc[2 * i] = ba;
        if i < sci.stereo_bands as usize {
            ba = G_BITALLOC_CODE_TAB[ba_code_off + get_bits(bs, ba_bits) as usize];
        }
        sci.bitalloc[2 * i + 1] = if sci.stereo_bands != 0 { ba } else { 0 };
    }

    for i in 0..2 * sci.total_bands as usize {
        sci.scfcod[i] = if sci.bitalloc[i] != 0 {
            if hdr_is_layer_1(hdr) { 2 } else { get_bits(bs, 2) as u8 }
        } else {
            6
        };
    }

    let bands = sci.total_bands as usize * 2;
    l12_read_scalefactors(bs, &sci.bitalloc, &sci.scfcod, bands, &mut sci.scf);

    for i in sci.stereo_bands as usize..sci.total_bands as usize {
        sci.bitalloc[2 * i + 1] = 0;
    }
}

fn l12_dequantize_granule(
    grbuf: &mut [f32],
    bs: &mut Bs,
    sci: &L12ScaleInfo,
    group_size: usize,
) -> usize {
    let mut choff: isize = 576;
    for j in 0..4 {
        let mut dst: isize = (group_size * j) as isize;
        for i in 0..2 * sci.total_bands as usize {
            let ba = sci.bitalloc[i] as i32;
            if ba != 0 {
                if ba < 17 {
                    let half = (1i32 << (ba - 1)) - 1;
                    for k in 0..group_size {
                        let idx = (dst + k as isize) as usize;
                        grbuf[idx] = (get_bits(bs, ba as usize) as i32 - half) as f32;
                    }
                } else {
                    let modulus = (2u32 << (ba - 17)) + 1; // 3, 5, 9
                    let mut code = get_bits(bs, (modulus + 2 - (modulus >> 3)) as usize); // 5, 7, 10
                    for k in 0..group_size {
                        let idx = (dst + k as isize) as usize;
                        grbuf[idx] = ((code % modulus) as i32 - (modulus / 2) as i32) as f32;
                        code /= modulus;
                    }
                }
            }
            dst += choff;
            choff = 18 - choff;
        }
    }
    group_size * 4
}

fn l12_apply_scf_384(sci: &L12ScaleInfo, scf: &[f32], dst: &mut [f32]) {
    let sb = sci.stereo_bands as usize;
    let tb = sci.total_bands as usize;
    dst.copy_within(sb * 18..tb * 18, 576 + sb * 18);
    let mut d = 0usize;
    let mut scf_i = 0usize;
    for _ in 0..tb {
        for k in 0..12 {
            dst[d + k] *= scf[scf_i];
            dst[d + k + 576] *= scf[scf_i + 3];
        }
        d += 18;
        scf_i += 6;
    }
}

fn mp3d_dct_ii(grbuf: &mut [f32], n: usize) {
    for k in 0..n {
        let mut t = [[0.0f32; 8]; 4];
        for i in 0..8 {
            let x0 = grbuf[i * 18 + k];
            let x1 = grbuf[(15 - i) * 18 + k];
            let x2 = grbuf[(16 + i) * 18 + k];
            let x3 = grbuf[(31 - i) * 18 + k];
            let t0 = x0 + x3;
            let t1 = x1 + x2;
            let t2 = (x1 - x2) * G_SEC[3 * i];
            let t3 = (x0 - x3) * G_SEC[3 * i + 1];
            t[0][i] = t0 + t1;
            t[1][i] = (t0 - t1) * G_SEC[3 * i + 2];
            t[2][i] = t3 + t2;
            t[3][i] = (t3 - t2) * G_SEC[3 * i + 2];
        }
        for i in 0..4 {
            let x = &mut t[i];
            let (mut x0, mut x1, mut x2, mut x3, mut x4, mut x5, mut x6, mut x7);
            x0 = x[0];
            x1 = x[1];
            x2 = x[2];
            x3 = x[3];
            x4 = x[4];
            x5 = x[5];
            x6 = x[6];
            x7 = x[7];
            let mut xt;
            xt = x0 - x7;
            x0 += x7;
            x7 = x1 - x6;
            x1 += x6;
            x6 = x2 - x5;
            x2 += x5;
            x5 = x3 - x4;
            x3 += x4;
            x4 = x0 - x3;
            x0 += x3;
            x3 = x1 - x2;
            x1 += x2;
            x[0] = x0 + x1;
            x[4] = (x0 - x1) * 0.70710677;
            x5 += x6;
            x6 = (x6 + x7) * 0.70710677;
            x7 += xt;
            x3 = (x3 + x4) * 0.70710677;
            x5 -= x7 * 0.198912367; // rotate by PI/8
            x7 += x5 * 0.382683432;
            x5 -= x7 * 0.198912367;
            x0 = xt - x6;
            xt += x6;
            x[1] = (xt + x7) * 0.50979561;
            x[2] = (x4 + x3) * 0.54119611;
            x[3] = (x0 - x5) * 0.60134488;
            x[5] = (x0 + x5) * 0.89997619;
            x[6] = (x4 - x3) * 1.30656302;
            x[7] = (xt - x7) * 2.56291556;
        }
        let mut y = k;
        for i in 0..7 {
            grbuf[y] = t[0][i];
            // The C SIMD path (the one x86-64 builds use) computes
            // t[3][i] + t[3][i+1] first; keep that association for bit-exactness.
            let s = t[3][i] + t[3][i + 1];
            grbuf[18 + y] = t[2][i] + s;
            grbuf[2 * 18 + y] = t[1][i] + t[1][i + 1];
            grbuf[3 * 18 + y] = t[2][i + 1] + s;
            y += 4 * 18;
        }
        grbuf[y] = t[0][7];
        grbuf[18 + y] = t[2][7] + t[3][7];
        grbuf[2 * 18 + y] = t[1][7];
        grbuf[3 * 18 + y] = t[3][7];
    }
}

#[inline]
fn mp3d_scale_pcm(sample: f32) -> f32 {
    sample * (1.0 / 32768.0)
}

fn mp3d_synth_pair(pcm: &mut [f32], nch: usize, z: &[f32]) {
    let mut a;
    a = (z[14 * 64] - z[0]) * 29.0;
    a += (z[64] + z[13 * 64]) * 213.0;
    a += (z[12 * 64] - z[2 * 64]) * 459.0;
    a += (z[3 * 64] + z[11 * 64]) * 2037.0;
    a += (z[10 * 64] - z[4 * 64]) * 5153.0;
    a += (z[5 * 64] + z[9 * 64]) * 6574.0;
    a += (z[8 * 64] - z[6 * 64]) * 37489.0;
    a += z[7 * 64] * 75038.0;
    pcm[0] = mp3d_scale_pcm(a);

    let z = &z[2..];
    a = z[14 * 64] * 104.0;
    a += z[12 * 64] * 1567.0;
    a += z[10 * 64] * 9727.0;
    a += z[8 * 64] * 64019.0;
    a += z[6 * 64] * -9975.0;
    a += z[4 * 64] * -45.0;
    a += z[2 * 64] * 146.0;
    a += z[0] * -5.0;
    pcm[16 * nch] = mp3d_scale_pcm(a);
}

fn mp3d_synth(xl: &[f32], dstl: &mut [f32], nch: usize, lins: &mut [f32]) {
    let xr_off = 576 * (nch - 1);
    let dstr_off = nch - 1;

    // `zlin` is `lins + 15*64`; indices may be negative in the C pointer arithmetic,
    // so they are resolved against the base offset here.
    let zlin_base: isize = 15 * 64;
    macro_rules! zl {
        ($i:expr) => {
            lins[(zlin_base + (($i) as isize)) as usize]
        };
    }

    zl!(4 * 15) = xl[18 * 16];
    zl!(4 * 15 + 1) = xl[xr_off + 18 * 16];
    zl!(4 * 15 + 2) = xl[0];
    zl!(4 * 15 + 3) = xl[xr_off];

    zl!(4 * 31) = xl[1 + 18 * 16];
    zl!(4 * 31 + 1) = xl[xr_off + 1 + 18 * 16];
    zl!(4 * 31 + 2) = xl[1];
    zl!(4 * 31 + 3) = xl[xr_off + 1];

    {
        let base = 4 * 15 + 1;
        let mut tmp = [0.0f32; 32 * 2];
        mp3d_synth_pair(&mut tmp, nch, &lins[base..]);
        dstl[dstr_off] = tmp[0];
        dstl[dstr_off + 16 * nch] = tmp[16 * nch];
    }
    {
        let base = 4 * 15 + 64 + 1;
        let mut tmp = [0.0f32; 32 * 2];
        mp3d_synth_pair(&mut tmp, nch, &lins[base..]);
        dstl[dstr_off + 32 * nch] = tmp[0];
        dstl[dstr_off + 32 * nch + 16 * nch] = tmp[16 * nch];
    }
    {
        let base = 4 * 15;
        let mut tmp = [0.0f32; 32 * 2];
        mp3d_synth_pair(&mut tmp, nch, &lins[base..]);
        dstl[0] = tmp[0];
        dstl[16 * nch] = tmp[16 * nch];
    }
    {
        let base = 4 * 15 + 64;
        let mut tmp = [0.0f32; 32 * 2];
        mp3d_synth_pair(&mut tmp, nch, &lins[base..]);
        dstl[32 * nch] = tmp[0];
        dstl[32 * nch + 16 * nch] = tmp[16 * nch];
    }

    let mut w = 0usize;
    for i in (0..=14).rev() {
        let ii = i as isize;
        let mut a = [0.0f32; 4];
        let mut b = [0.0f32; 4];

        zl!(4 * ii) = xl[18 * (31 - i)];
        zl!(4 * ii + 1) = xl[xr_off + 18 * (31 - i)];
        zl!(4 * ii + 2) = xl[1 + 18 * (31 - i)];
        zl!(4 * ii + 3) = xl[xr_off + 1 + 18 * (31 - i)];
        zl!(4 * (ii + 16)) = xl[1 + 18 * (1 + i)];
        zl!(4 * (ii + 16) + 1) = xl[xr_off + 1 + 18 * (1 + i)];
        zl!(4 * (ii - 16) + 2) = xl[18 * (1 + i)];
        zl!(4 * (ii - 16) + 3) = xl[xr_off + 18 * (1 + i)];

        macro_rules! load {
            ($k:expr) => {{
                let w0 = G_WIN[w];
                let w1 = G_WIN[w + 1];
                w += 2;
                let vz = 4 * ii - ($k) * 64;
                let vy = 4 * ii - (15 - $k) * 64;
                (w0, w1, vz, vy)
            }};
        }
        macro_rules! s0 {
            ($k:expr) => {{
                let (w0, w1, vz, vy) = load!($k);
                for j in 0..4isize {
                    b[j as usize] = zl!(vz + j) * w1 + zl!(vy + j) * w0;
                    a[j as usize] = zl!(vz + j) * w0 - zl!(vy + j) * w1;
                }
            }};
        }
        macro_rules! s1 {
            ($k:expr) => {{
                let (w0, w1, vz, vy) = load!($k);
                for j in 0..4isize {
                    b[j as usize] += zl!(vz + j) * w1 + zl!(vy + j) * w0;
                    a[j as usize] += zl!(vz + j) * w0 - zl!(vy + j) * w1;
                }
            }};
        }
        macro_rules! s2 {
            ($k:expr) => {{
                let (w0, w1, vz, vy) = load!($k);
                for j in 0..4isize {
                    b[j as usize] += zl!(vz + j) * w1 + zl!(vy + j) * w0;
                    a[j as usize] += zl!(vy + j) * w1 - zl!(vz + j) * w0;
                }
            }};
        }
        s0!(0);
        s2!(1);
        s1!(2);
        s2!(3);
        s1!(4);
        s2!(5);
        s1!(6);
        s2!(7);

        dstl[dstr_off + (15 - i) * nch] = mp3d_scale_pcm(a[1]);
        dstl[dstr_off + (17 + i) * nch] = mp3d_scale_pcm(b[1]);
        dstl[(15 - i) * nch] = mp3d_scale_pcm(a[0]);
        dstl[(17 + i) * nch] = mp3d_scale_pcm(b[0]);
        dstl[dstr_off + (47 - i) * nch] = mp3d_scale_pcm(a[3]);
        dstl[dstr_off + (49 + i) * nch] = mp3d_scale_pcm(b[3]);
        dstl[(47 - i) * nch] = mp3d_scale_pcm(a[2]);
        dstl[(49 + i) * nch] = mp3d_scale_pcm(b[2]);
    }
}

fn mp3d_synth_granule(
    qmf_state: &mut [f32],
    grbuf: &mut [f32],
    nbands: usize,
    nch: usize,
    pcm: &mut [f32],
    lins: &mut [f32],
) {
    for i in 0..nch {
        mp3d_dct_ii(&mut grbuf[576 * i..], nbands);
    }

    lins[..15 * 64].copy_from_slice(&qmf_state[..15 * 64]);

    let mut i = 0;
    while i < nbands {
        let pcm_off = 32 * nch * i;
        let lins_off = i * 64;
        mp3d_synth(
            &grbuf[i..],
            &mut pcm[pcm_off..],
            nch,
            &mut lins[lins_off..],
        );
        i += 2;
    }
    if nch == 1 {
        let mut i = 0;
        while i < 15 * 64 {
            qmf_state[i] = lins[nbands * 64 + i];
            i += 2;
        }
    } else {
        qmf_state[..15 * 64].copy_from_slice(&lins[nbands * 64..nbands * 64 + 15 * 64]);
    }
}

fn mp3d_match_frame(hdr: &[u8], mp3_bytes: i32, frame_bytes: i32) -> i32 {
    let mut i = 0usize;
    let mut nmatch = 0;
    while nmatch < MAX_FRAME_SYNC_MATCHES {
        i += (hdr_frame_bytes(&hdr[i..], frame_bytes) + hdr_padding(&hdr[i..])) as usize;
        if i + HDR_SIZE > mp3_bytes as usize {
            return (nmatch > 0) as i32;
        }
        if !hdr_compare(hdr, &hdr[i..]) {
            return 0;
        }
        nmatch += 1;
    }
    1
}

pub(crate) fn mp3d_find_frame(
    mp3: &[u8],
    free_format_bytes: &mut i32,
    ptr_frame_bytes: &mut i32,
) -> usize {
    let mp3_bytes = mp3.len() as i32;
    let mut i = 0i32;
    while i < mp3_bytes - HDR_SIZE as i32 {
        let p = i as usize;
        if hdr_valid(&mp3[p..]) {
            let mut frame_bytes = hdr_frame_bytes(&mp3[p..], *free_format_bytes);
            let mut frame_and_padding = frame_bytes + hdr_padding(&mp3[p..]);

            let mut k = HDR_SIZE as i32;
            while frame_bytes == 0 && k < MAX_FREE_FORMAT_FRAME_SIZE as i32 && i + 2 * k < mp3_bytes - HDR_SIZE as i32 {
                if hdr_compare(&mp3[p..], &mp3[p + k as usize..]) {
                    let fb = k - hdr_padding(&mp3[p..]);
                    let nextfb = fb + hdr_padding(&mp3[p + k as usize..]);
                    if i + k + nextfb + HDR_SIZE as i32 > mp3_bytes
                        || !hdr_compare(&mp3[p..], &mp3[p + (k + nextfb) as usize..])
                    {
                        k += 1;
                        continue;
                    }
                    frame_and_padding = k;
                    frame_bytes = fb;
                    *free_format_bytes = fb;
                }
                k += 1;
            }
            if (frame_bytes != 0
                && i + frame_and_padding <= mp3_bytes
                && mp3d_match_frame(&mp3[p..], mp3_bytes - i, frame_bytes) != 0)
                || (i == 0 && frame_and_padding == mp3_bytes)
            {
                *ptr_frame_bytes = frame_and_padding;
                return i as usize;
            }
            *free_format_bytes = 0;
        }
        i += 1;
    }
    *ptr_frame_bytes = 0;
    mp3.len()
}

pub fn mp3dec_decode_frame(
    dec: &mut Mp3Dec,
    mp3: &[u8],
    mut pcm: Option<&mut [f32]>,
    info: &mut FrameInfo,
) -> i32 {
    let mp3_bytes = mp3.len() as i32;
    let mut i = 0i32;
    let mut frame_size = 0i32;

    if mp3_bytes > 4 && dec.header[0] == 0xff && hdr_compare(&dec.header, mp3) {
        frame_size = hdr_frame_bytes(mp3, dec.free_format_bytes) + hdr_padding(mp3);
        if frame_size != mp3_bytes
            && (frame_size + HDR_SIZE as i32 > mp3_bytes
                || !hdr_compare(mp3, &mp3[frame_size as usize..]))
        {
            frame_size = 0;
        }
    }
    if frame_size == 0 {
        *dec = Mp3Dec::default();
        i = mp3d_find_frame(mp3, &mut dec.free_format_bytes, &mut frame_size) as i32;
        if frame_size == 0 || i + frame_size > mp3_bytes {
            info.frame_bytes = i;
            return 0;
        }
    }

    let hdr = &mp3[i as usize..i as usize + HDR_SIZE];
    dec.header.copy_from_slice(hdr);
    info.frame_bytes = i + frame_size;
    info.frame_offset = i;
    info.channels = if hdr_is_mono(hdr) { 1 } else { 2 };
    info.hz = hdr_sample_rate_hz(hdr) as i32;
    info.layer = 4 - hdr_get_layer(hdr) as i32;
    info.bitrate_kbps = hdr_bitrate_kbps(hdr) as i32;

    if pcm.is_none() {
        return hdr_frame_samples(hdr) as i32;
    }

    let mut scratch = Scratch::default();
    let mut bs_frame = Bs::new(&mp3[i as usize + HDR_SIZE..i as usize + frame_size as usize]);
    if hdr_is_crc(hdr) {
        get_bits(&mut bs_frame, 16);
    }

    if info.layer == 3 {
        let main_data_begin = l3_read_side_info(&mut bs_frame, &mut scratch.gr_info, hdr);
        if main_data_begin < 0 || bs_frame.pos > bs_frame.limit {
            mp3dec_init(dec);
            return 0;
        }
        let success = l3_restore_reservoir(
            dec,
            &bs_frame,
            &mut scratch.maindata,
            &mut scratch.maindata_len,
            &mut scratch.bs_pos,
            main_data_begin,
        );
        if success {
            let ngranules = if hdr_test_mpeg1(hdr) { 2 } else { 1 };
            let channels = info.channels as usize;
            for igr in 0..ngranules {
                scratch.grbuf.fill(0.0);
                l3_decode(dec, &mut scratch, igr * channels, channels);
                let p = pcm.as_mut().unwrap();
                let off = igr * 576 * channels;
                mp3d_synth_granule(
                    &mut dec.qmf_state,
                    &mut scratch.grbuf,
                    18,
                    channels,
                    &mut p[off..],
                    &mut scratch.syn,
                );
            }
        }
        l3_save_reservoir(dec, scratch.bs_pos, scratch.maindata_len, &scratch.maindata);
        return (success as i32) * hdr_frame_samples(&dec.header) as i32;
    } else {
        // MPEG audio layers I and II
        let mut sci = L12ScaleInfo::default();
        l12_read_scale_info(hdr, &mut bs_frame, &mut sci);

        scratch.grbuf.fill(0.0);
        let channels = info.channels as usize;
        let mut i = 0usize;
        let mut pcm_off = 0usize;
        for igr in 0..3 {
            i += l12_dequantize_granule(
                &mut scratch.grbuf[i..],
                &mut bs_frame,
                &sci,
                info.layer as usize | 1,
            );
            if i == 12 {
                i = 0;
                l12_apply_scf_384(&sci, &sci.scf[igr..], &mut scratch.grbuf);
                let p = pcm.as_mut().unwrap();
                mp3d_synth_granule(
                    &mut dec.qmf_state,
                    &mut scratch.grbuf,
                    12,
                    channels,
                    &mut p[pcm_off..],
                    &mut scratch.syn,
                );
                scratch.grbuf.fill(0.0);
                pcm_off += 384 * channels;
            }
            if bs_frame.pos > bs_frame.limit {
                mp3dec_init(dec);
                return 0;
            }
        }
        return hdr_frame_samples(hdr) as i32;
    }
}

/// `mp3dec_f32_to_s16` (the `MINIMP3_FLOAT_OUTPUT` conversion): scales by
/// 32768 and converts to `i16`.
///
/// The C build on x86-64 (the production build, as for the synthesis
/// association in `mp3d_synth_granule`) converts the bulk of the samples
/// through its SSE path: the scaled value is clamped to
/// `[-32768, 32767]` (`_mm_min_ps`/`_mm_max_ps`, which also map a NaN input
/// to 32767) and then rounded to nearest, ties to even
/// (`_mm_cvtps_epi32`). It does that for groups of eight, so only the first
/// `n & !7` samples take that path. The remaining tail (< 8 samples) is the
/// C scalar loop, transcribed as-is: `>= 32766.5` saturates to 32767,
/// `<= -32767.5` to -32768, otherwise `(sample + 0.5)` truncated toward
/// zero, minus one when that result is negative (the C comment calls it
/// "away from zero"; it rounds ties away from zero, and, as in C, scaled
/// values in (-1.5, -0.5) land on 0). Where the C cast of a NaN tail sample
/// is undefined, Rust's saturating cast yields 0.
///
/// Converts the first `min(input.len(), out.len())` samples.
pub fn mp3dec_f32_to_s16(input: &[f32], out: &mut [i16]) {
    let n = input.len().min(out.len());
    let aligned = n & !7;
    for i in 0..aligned {
        let sample = input[i] * 32768.0;
        let clamped = sample.min(32767.0).max(-32768.0);
        out[i] = clamped.round_ties_even() as i16;
    }
    for i in aligned..n {
        let sample = input[i] * 32768.0;
        if sample >= 32766.5 {
            out[i] = 32767;
        } else if sample <= -32767.5 {
            out[i] = -32768;
        } else {
            let s = (sample + 0.5) as i16;
            out[i] = s - i16::from(s < 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hashf(p: &[f32]) -> u64 {
        let mut h: u64 = 1469598103934665603;
        for f in p {
            let u = f.to_bits();
            for b in 0..4 {
                h ^= ((u >> (8 * b)) & 255) as u64;
                h = h.wrapping_mul(1099511628211);
            }
        }
        h
    }

    // The expected hashes are the C decoder's own output (x86-64 build).

    #[test]
    fn dct_matches_c() {
        let mut x = [0.0f32; 576];
        for i in 0..576 {
            x[i] = ((i * 37) % 101) as f32 - 50.0;
            x[i] = x[i] * 0.013 + i as f32 * 1e-4;
        }
        mp3d_dct_ii(&mut x, 18);
        assert_eq!(hashf(&x), 0x6e0ca1a70c036d2c);
    }

    #[test]
    fn synth_matches_c() {
        let mut qmf = [0.0f32; 15 * 2 * 32];
        let mut grbuf = [0.0f32; 2 * 576];
        let mut syn = [0.0f32; (18 + 15) * 2 * 32];
        let mut pcm = [0.0f32; 2 * 1152];
        for i in 0..15 * 2 * 32 {
            qmf[i] = (((i * 13) % 37) as f32 - 18.0) * 0.01;
        }
        for i in 0..2 * 576 {
            grbuf[i] = (((i * 29) % 53) as f32 - 26.0) * 0.02;
        }
        mp3d_synth_granule(&mut qmf, &mut grbuf, 18, 2, &mut pcm, &mut syn);
        assert_eq!(hashf(&pcm), 0x20a751d35d22ce01);
    }

    #[test]
    fn header_fields_match_minimp3() {
        // MPEG-1 layer III 128 kbps 44.1 kHz stereo
        let h = [0xFF, 0xFB, 0x90, 0x00];
        assert!(hdr_valid(&h));
        assert_eq!(hdr_sample_rate_hz(&h), 44100);
        assert_eq!(hdr_bitrate_kbps(&h), 128);
        assert_eq!(hdr_frame_samples(&h), 1152);
        assert_eq!(hdr_frame_bytes(&h, 0), 417);
        assert_eq!(hdr_padding(&h), 0);
        assert!(!hdr_is_mono(&h));
        assert!(!hdr_is_crc(&h));
        // the padding bit adds a slot (4 bytes in layer I, else 1)
        assert_eq!(hdr_padding(&[0xFF, 0xFB, 0x92, 0x00]), 1);
        assert_eq!(hdr_padding(&[0xFF, 0xFF, 0x92, 0x00]), 4);
        // mono is channel mode 3
        assert!(hdr_is_mono(&[0xFF, 0xFB, 0x90, 0xC0]));
        // CRC when the protection bit is 0
        assert!(hdr_is_crc(&[0xFF, 0xFA, 0x90, 0x00]));

        // MPEG-2 and MPEG-2.5: half and quarter rate, 576 samples
        let h2 = [0xFF, 0xF3, 0x80, 0x00];
        assert_eq!(hdr_sample_rate_hz(&h2), 22050);
        assert_eq!(hdr_frame_samples(&h2), 576);
        let h25 = [0xFF, 0xE3, 0x80, 0x00];
        assert_eq!(hdr_sample_rate_hz(&h25), 11025);
        assert_eq!(hdr_frame_samples(&h25), 576);
        // layer I: 384 samples, 4-byte padding slots
        let h1 = [0xFF, 0xFF, 0x90, 0x00];
        assert_eq!(hdr_frame_samples(&h1), 384);

        // free format: the given size, else 0
        let free = [0xFF, 0xFB, 0x00, 0x00];
        assert!(hdr_is_free_format(&free));
        assert_eq!(hdr_frame_bytes(&free, 123), 123);
        assert_eq!(hdr_frame_bytes(&free, 0), 0);

        // reserved fields refuse a header
        assert!(!hdr_valid(&[0xFE, 0xFB, 0x90, 0x00]));
        assert!(!hdr_valid(&[0xFF, 0xFB, 0xF0, 0x00])); // bitrate 15
        assert!(!hdr_valid(&[0xFF, 0xFB, 0x9C, 0x00])); // rate 3
        assert!(!hdr_valid(&[0xFF, 0xF9, 0x90, 0x00])); // layer 0
        assert!(!hdr_valid(&[0xFF, 0xFB, 0x90]));
    }

    #[test]
    fn reservoir_save_restore_matches_c() {
        let mut h = Mp3Dec::default();
        let maindata = [1u8, 2, 3, 4, 5, 6, 7, 8];
        l3_save_reservoir(&mut h, 0, 8, &maindata);
        assert_eq!(h.reserv, 8);
        assert_eq!(&h.reserv_buf[..8], &maindata);

        // the next frame asks for 4 bytes: the newest 4 from the reservoir, then the frame's own
        let bs = Bs { buf: &[9, 10], pos: 0, limit: 16 };
        let mut out = [0u8; 16];
        let (mut len, mut pos) = (0usize, 99usize);
        assert!(l3_restore_reservoir(&h, &bs, &mut out, &mut len, &mut pos, 4));
        assert_eq!(&out[..6], &[5, 6, 7, 8, 9, 10]);
        assert_eq!((len, pos), (6, 0));

        // asking for more than the reservoir has: all of it, and false
        assert!(!l3_restore_reservoir(&h, &bs, &mut out, &mut len, &mut pos, 10));
        assert_eq!(&out[..10], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

        // more than the reservoir holds: only its newest MAX_BITRESERVOIR_BYTES are kept
        let big = vec![7u8; MAX_BITRESERVOIR_BYTES + 100];
        l3_save_reservoir(&mut h, 0, big.len(), &big);
        assert_eq!(h.reserv, MAX_BITRESERVOIR_BYTES as i32);
        assert!(h.reserv_buf[..MAX_BITRESERVOIR_BYTES].iter().all(|&b| b == 7));

        // nothing left over: an empty reservoir
        l3_save_reservoir(&mut h, 8, 1, &big);
        assert_eq!(h.reserv, 0);
    }

    fn mix(h: &mut u64, v: u64) {
        for b in 0..8 {
            *h ^= (v >> (8 * b)) & 255;
            *h = h.wrapping_mul(1099511628211);
        }
    }

    #[test]
    fn huffman_matches_c() {
        // the C build's L3_huffman on this table/bitstream (oracle: third_party/minimp3)
        const SFB: [u8; 23] = [4; 23];
        let mut gr = GrInfo::default();
        gr.sfbtab = &SFB;
        gr.big_values = 8;
        gr.table_select[0] = 1;
        gr.region_count[0] = 30;
        let data: [u8; 32] = [
            0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
            0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0x0f, 0x1e, 0x2d, 0x3c, 0x4b, 0x5a, 0x69, 0x78,
        ];
        let mut bs = Bs::new(&data);
        let mut scf = [0.0f32; 40];
        for (i, s) in scf.iter_mut().enumerate() {
            *s = 1.0 + i as f32 * 0.01;
        }
        let mut dst = [0.0f32; 576];
        let limit = bs.limit;
        let overread = l3_huffman(&mut dst, &mut bs, &gr, &scf, limit);
        assert!(!overread);
        assert_eq!(hashf(&dst), 0xda2f6cc661e7e01d);
        assert_eq!((bs.pos, bs.limit), (256, 256));
    }

    #[test]
    fn imdct_band_bounds_match_c() {
        // C L3_imdct_gr at the n_long_bands bounds (0, 16, 32) for every block type
        let expected: [[(u64, u64); 3]; 4] = [
            [
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
            ],
            [
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
            ],
            [
                (0xb4936fb7f691894b, 0xa19713d13ffc7664),
                (0xc3d0141c5e1c57fa, 0x1a671969ccaddf1a),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
            ],
            [
                (0xf9e139aa65e16b3d, 0xb76e0f50a4769705),
                (0x425143f4df094dcc, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
            ],
        ];
        for (bt, per_bt) in expected.iter().enumerate() {
            for (n, &(eg, eo)) in per_bt.iter().enumerate() {
                let nb = (n * 16) as u32;
                let mut g = [0.0f32; 576];
                let mut o = [0.0f32; 9 * 32];
                for (i, v) in g.iter_mut().enumerate() {
                    *v = (((i * 31) % 67) as f32 - 33.0) * 0.011;
                }
                for (i, v) in o.iter_mut().enumerate() {
                    *v = (((i * 17) % 41) as f32 - 20.0) * 0.007;
                }
                l3_imdct_gr(&mut g, &mut o, bt as u32, nb);
                assert_eq!((hashf(&g), hashf(&o)), (eg, eo), "bt{} nb{}", bt, nb);
            }
        }
    }

    fn side_info_digest(data: &[u8]) -> (usize, u64) {
        let mut h: u64 = 1469598103934665603;
        let mut pos = 0usize;
        let mut frames = 0usize;
        while pos < data.len() {
            let (mut free, mut frame_bytes) = (0i32, 0i32);
            let at = mp3d_find_frame(&data[pos..], &mut free, &mut frame_bytes);
            if frame_bytes == 0 || at + frame_bytes as usize > data.len() - pos {
                break;
            }
            let hdr = &data[pos + at..];
            if ((hdr[1] >> 1) & 3) == 1 {
                let mut bs = Bs::new(&hdr[HDR_SIZE..frame_bytes as usize]);
                if hdr_is_crc(hdr) {
                    get_bits(&mut bs, 16);
                }
                let mut gr = [GrInfo::default(); 4];
                let mdb = l3_read_side_info(&mut bs, &mut gr, hdr);
                mix(&mut h, mdb as i64 as u64);
                for g in &gr {
                    for v in [
                        g.part_23_length as u64,
                        g.big_values as u64,
                        g.scalefac_compress as u64,
                        g.global_gain as u64,
                        g.block_type as u64,
                        g.mixed_block_flag as u64,
                        g.n_long_sfb as u64,
                        g.n_short_sfb as u64,
                    ] {
                        mix(&mut h, v);
                    }
                    for k in 0..3 {
                        mix(&mut h, g.table_select[k] as u64);
                    }
                    for k in 0..3 {
                        mix(&mut h, g.region_count[k] as u64);
                    }
                    for k in 0..3 {
                        mix(&mut h, g.subblock_gain[k] as u64);
                    }
                    for v in [
                        g.preflag as u64,
                        g.scalefac_scale as u64,
                        g.count1_table as u64,
                        g.scfsi as u64,
                    ] {
                        mix(&mut h, v);
                    }
                }
                frames += 1;
            }
            pos += at + frame_bytes as usize;
        }
        (frames, h)
    }

    #[test]
    fn side_info_matches_c() {
        // C L3_read_side_info over every layer III frame of the fixtures
        let cbr: &[u8] = include_bytes!("../../tests/fixtures/cbr128_noheader.mp3");
        assert_eq!(side_info_digest(cbr), (11, 0x0267f14f9b6bcf6a));
        let mpeg2: &[u8] = include_bytes!("../../tests/fixtures/mpeg2_22k.mp3");
        assert_eq!(side_info_digest(mpeg2), (13, 0x4c0b14869bda51b8));
    }

    #[test]
    fn imdct_matches_c() {
        let mut grbuf = [0.0f32; 2 * 576];
        let mut overlap = [0.0f32; 2 * 9 * 32];
        for i in 0..2 * 576 {
            grbuf[i] = (((i * 31) % 67) as f32 - 33.0) * 0.011;
        }
        for i in 0..2 * 9 * 32 {
            overlap[i] = (((i * 17) % 41) as f32 - 20.0) * 0.007;
        }
        let expected: [[(u64, u64); 4]; 2] = [
            [
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0x2a1407b5c517d8e5, 0xb76e0f50a4769705),
                (0xb4936fb7f691894b, 0xa19713d13ffc7664),
                (0x4e9fc5e63faa710c, 0xb76e0f50a4769705),
            ],
            [
                (0x6e26416b51090b32, 0x5016dc3865667273),
                (0x6e26416b51090b32, 0x5016dc3865667273),
                (0x599a721a54193673, 0x2341f406aff17ac2),
                (0x01c9e1aa9ef5b64f, 0x5016dc3865667273),
            ],
        ];
        for ch in 0..2 {
            for bt in 0..4u32 {
                let mut g = [0.0f32; 576];
                let mut o = [0.0f32; 9 * 32];
                g.copy_from_slice(&grbuf[ch * 576..ch * 576 + 576]);
                o.copy_from_slice(&overlap[ch * 9 * 32..ch * 9 * 32 + 9 * 32]);
                l3_imdct_gr(&mut g, &mut o, bt, if bt == 2 { 0 } else { 4 });
                assert_eq!((hashf(&g), hashf(&o)), expected[ch][bt as usize], "ch{} bt{}", ch, bt);
            }
        }
    }

    #[test]
    fn f32_to_s16_matches_c_sse_bulk_and_scalar_tail() {
        // Samples are given as scaled/32768 values so `in * 32768` is exact.
        let scaled = |v: f32| v / 32768.0;
        // First eight: the SSE path (clamp, round ties to even).
        // 2.5 -> 2 and -2.5 -> -2 (ties to even), 1.5 -> 2, 3.5 -> 4;
        // clamping at both ends; -0.9 -> -1.
        // 15 samples: eight through the bulk path, seven through the tail.
        let mut out = [0i16; 15];
        mp3dec_f32_to_s16(
            &[
                scaled(2.5),
                scaled(-2.5),
                scaled(1.5),
                scaled(3.5),
                scaled(40000.0),
                scaled(-40000.0),
                scaled(-0.9),
                scaled(0.4),
                // Tail (scalar loop): ties away from zero.
                scaled(2.5),
                scaled(-2.5),
                scaled(32766.5),
                scaled(-32767.5),
                scaled(32766.4),
                scaled(-32767.4),
                // The C tail's (-1.5, -0.5) interval truncates to 0.
                scaled(-0.9),
            ],
            &mut out,
        );
        assert_eq!(
            out,
            [2, -2, 2, 4, 32767, -32768, -1, 0, 3, -3, 32767, -32768, 32766, -32767, 0]
        );

        // Short inputs are all tail; a NaN in the bulk clamps to 32767
        // (minps with the limit as second operand), in the tail it casts to 0.
        let mut bulk = [0i16; 8];
        mp3dec_f32_to_s16(
            &[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5, -0.5, 1.0, -1.0, 0.25],
            &mut bulk,
        );
        assert_eq!(bulk[..3], [32767, 32767, -32768]);
        let mut short = [7i16; 3];
        mp3dec_f32_to_s16(&[scaled(2.5), f32::NAN, scaled(-2.5)], &mut short);
        assert_eq!(short, [3, 0, -3]);

        // Only min(input, out) samples are converted; the rest is untouched.
        let mut one = [9i16];
        mp3dec_f32_to_s16(&[0.5, 0.5], &mut one);
        assert_eq!(one, [16384]);
        let mut three = [9i16; 3];
        mp3dec_f32_to_s16(&[0.5], &mut three);
        assert_eq!(three, [16384, 9, 9]);
    }
}
