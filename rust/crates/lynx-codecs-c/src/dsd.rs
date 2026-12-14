//! DSD block decoding (`unpack_dsd.c`): stored, fast (range-coded) and
//! high (adaptive binary arithmetic) modes, plus the PCM decimation filter
//! used for `OPEN_DSD_AS_PCM`.
//!
//! All arithmetic is wrapping `i32`/`u32`, mirroring the C types, and every
//! read is bounds-checked so malformed blocks fail instead of panicking.

use crate::header::{FALSE_STEREO, MONO_DATA, MONO_FLAG};
use crate::stream::{Context, Stream};

pub const MAX_HISTORY_BITS: u32 = 5;
pub const MAX_BYTES_PER_BIN: u32 = 1280;

// high-mode constants (`unpack_dsd.c`)
const PTABLE_BINS: usize = 256;
const UP: i32 = 0x0100_00fe;
const DOWN: i32 = 0x0001_0000;
const DECAY: i32 = 8;
const PRECISION: i32 = 20;
const VALUE_ONE: i32 = 1 << PRECISION;
const PRECISION_USE: i32 = 12;
const RATE_S: u8 = 20;

#[derive(Clone, Copy, Default)]
pub struct DsdFilter {
    pub value: i32,
    pub filter0: i32,
    pub filter1: i32,
    pub filter2: i32,
    pub filter3: i32,
    pub filter4: i32,
    pub filter5: i32,
    pub filter6: i32,
    pub factor: i32,
    pub byte: u32,
}

#[derive(Clone, Default)]
pub struct DsdState {
    /// Owned copy of the `ID_DSD_BLOCK` payload; indexes below refer to it.
    pub data: Vec<u8>,
    pub byteptr: usize,
    pub mode: u8,
    pub ready: bool,
    pub history_bins: usize,
    pub p0: usize,
    pub p1: usize,
    pub low: u32,
    pub high: u32,
    pub value: u32,
    /// `[history_bin][256]` probabilities.
    pub probabilities: Vec<[u8; 256]>,
    /// `[history_bin][256]` cumulative probabilities.
    pub summed: Vec<[u16; 256]>,
    pub filters: [DsdFilter; 2],
    pub ptable: Vec<i32>,
}

impl DsdState {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.data.get(self.byteptr)?;
        self.byteptr += 1;
        Some(b)
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.byteptr)
    }
}

/// `init_dsd_block()`. Returns `false` on any malformed/truncated payload.
pub fn init_dsd_block(ctx: &mut Context, s: &mut Stream, md_data: &[u8]) -> bool {
    if md_data.len() < 2 {
        return false;
    }
    let mut dsd = DsdState {
        data: md_data.to_vec(),
        ..Default::default()
    };
    if dsd.data[0] > 31 {
        return false;
    }
    // Only stream 0 publishes the multiplier (as in C).
    if s.stream_index == 0 {
        ctx.dsd_multiplier = 1u32 << dsd.data[0];
    }
    dsd.byteptr = 1;
    let Some(mode) = dsd.byte() else { return false };
    dsd.mode = mode;

    let flags = s.wphdr.flags;
    match mode {
        0 => {
            let channels: usize = if flags & MONO_DATA != 0 { 1 } else { 2 };
            let expected = (s.wphdr.block_samples as usize)
                .checked_mul(channels)
                .unwrap_or(usize::MAX);
            if dsd.remaining() != expected {
                return false;
            }
            dsd.ready = true;
            s.dsd = dsd;
            true
        }
        1 => {
            let ok = init_fast(&mut dsd);
            if ok {
                s.dsd = dsd;
            }
            ok
        }
        3 => {
            let mono = flags & MONO_DATA != 0;
            let ok = init_high(&mut dsd, mono);
            if ok {
                s.dsd = dsd;
            }
            ok
        }
        _ => false,
    }
}

fn init_fast(dsd: &mut DsdState) -> bool {
    let Some(history_bits) = dsd.byte() else {
        return false;
    };
    if history_bits as u32 > MAX_HISTORY_BITS {
        return false;
    }
    let bins = 1usize << history_bits;
    dsd.history_bins = bins;
    dsd.probabilities = vec![[0u8; 256]; bins];
    dsd.summed = vec![[0u16; 256]; bins];

    let Some(max_probability) = dsd.byte() else {
        return false;
    };
    if max_probability < 0xff {
        let total = bins * 256;
        let mut out = 0usize;
        while out < total {
            let Some(code) = dsd.byte() else { break };
            if code > max_probability {
                let mut zcount = (code - max_probability) as usize;
                while out < total && zcount > 0 {
                    // probabilities are zero-initialised
                    out += 1;
                    zcount -= 1;
                }
            } else if code != 0 {
                dsd.probabilities[out / 256][out % 256] = code;
                out += 1;
            } else {
                break;
            }
        }
        if out < total {
            return false;
        }
        if dsd.byteptr < dsd.data.len() {
            // C consumes one byte here and requires it to be zero.
            if dsd.byte().unwrap_or(1) != 0 {
                return false;
            }
        }
    } else {
        let need = bins * 256;
        if dsd.remaining() <= need {
            return false;
        }
        for slot in dsd.probabilities.iter_mut().flatten() {
            *slot = dsd.data[dsd.byteptr];
            dsd.byteptr += 1;
        }
    }

    let mut total_summed: u32 = 0;
    for bi in 0..bins {
        let mut sum: u32 = 0;
        for i in 0..256 {
            sum += dsd.probabilities[bi][i] as u32;
            dsd.summed[bi][i] = sum as u16;
        }
        if sum != 0 {
            total_summed += sum;
            if total_summed > (bins as u32) * MAX_BYTES_PER_BIN {
                return false;
            }
        }
    }

    if dsd.remaining() < 4 || total_summed > (bins as u32) * MAX_BYTES_PER_BIN {
        return false;
    }
    dsd.value = 0;
    for _ in 0..4 {
        let b = dsd.byte().unwrap_or(0);
        dsd.value = (dsd.value << 8) | b as u32;
    }
    dsd.p0 = 0;
    dsd.p1 = 0;
    dsd.low = 0;
    dsd.high = 0xffff_ffff;
    dsd.ready = true;
    true
}

fn dsd_byte_ready(low: u32, high: u32) -> bool {
    (low ^ high) & 0xff00_0000 == 0
}

fn decode_fast(s: &mut Stream, buffer: &mut [i32], sample_count: u32) -> bool {
    let flags = s.wphdr.flags;
    let mut total = sample_count as usize;
    if flags & MONO_DATA == 0 {
        total *= 2;
    }
    // Take the tables out so the state can be mutated freely below.
    let probabilities = std::mem::take(&mut s.dsd.probabilities);
    let summed = std::mem::take(&mut s.dsd.summed);
    let mut out = 0usize;
    let mut ok = true;

    while out < total {
        let p0 = s.dsd.p0;
        if p0 >= summed.len() || summed[p0][255] == 0 {
            ok = false;
            break;
        }
        let total_prob = summed[p0][255] as u32;
        let mut mult = s.dsd.high.wrapping_sub(s.dsd.low) / total_prob;
        if mult == 0 {
            if s.dsd.remaining() >= 4 {
                for _ in 0..4 {
                    let b = s.dsd.byte().unwrap_or(0);
                    s.dsd.value = (s.dsd.value << 8) | b as u32;
                }
            }
            s.dsd.low = 0;
            s.dsd.high = 0xffff_ffff;
            mult = s.dsd.high / total_prob;
            if mult == 0 {
                ok = false;
                break;
            }
        }
        let index = s.dsd.value.wrapping_sub(s.dsd.low) / mult;
        if index >= total_prob {
            ok = false;
            break;
        }
        // First symbol whose cumulative probability exceeds `index`
        // (equivalent to C's value_lookup table, which skips zero counts).
        let code = summed[p0].partition_point(|&v| (v as u32) <= index);
        if code >= 256 || out >= buffer.len() {
            ok = false;
            break;
        }
        let code_u = code as u32;
        buffer[out] = code as i32;
        out += 1;
        if code != 0 {
            s.dsd.low = s.dsd.low.wrapping_add(summed[p0][code - 1] as u32 * mult);
        }
        s.dsd.high = s
            .dsd
            .low
            .wrapping_add(probabilities[p0][code] as u32 * mult)
            .wrapping_sub(1);
        s.crc = s
            .crc
            .wrapping_add(s.crc << 1)
            .wrapping_add(code_u);

        if flags & MONO_DATA != 0 {
            s.dsd.p0 = code & (s.dsd.history_bins - 1);
        } else {
            s.dsd.p0 = s.dsd.p1;
            s.dsd.p1 = code & (s.dsd.history_bins - 1);
        }

        while dsd_byte_ready(s.dsd.low, s.dsd.high) && s.dsd.byteptr < s.dsd.data.len() {
            let b = s.dsd.byte().unwrap_or(0);
            s.dsd.value = (s.dsd.value << 8) | b as u32;
            s.dsd.high = (s.dsd.high << 8) | 0xff;
            s.dsd.low <<= 8;
        }
    }

    s.dsd.probabilities = probabilities;
    s.dsd.summed = summed;
    ok
}

fn init_ptable(table: &mut [i32], rate_i: i32, rate_s: i32) -> bool {
    let mut value: i32 = 0x808000;
    let mut rate: i32 = rate_i.wrapping_shl(8);
    // Guard against absurd rates in malformed blocks: valid encoders use
    // small rates and `value` falls to DOWN quickly. The iteration cap is
    // far above any valid stream (initial burst is ~256 steps).
    let mut steps = 0i64;
    let mut run = |value: &mut i32, count: i32| -> bool {
        if count < 0 {
            return false;
        }
        for _ in 0..count {
            *value = value.wrapping_add((DOWN.wrapping_sub(*value)) >> DECAY);
            steps += 1;
            if steps > 4_000_000 {
                return false;
            }
        }
        true
    };
    if !run(&mut value, (rate.wrapping_add(128)) >> 8) {
        return false;
    }
    for i in 0..PTABLE_BINS / 2 {
        table[i] = value;
        table[PTABLE_BINS - 1 - i] = 0x100ffff - value;
        if value > 0x010000 {
            rate = rate.wrapping_add((rate.wrapping_mul(rate_s).wrapping_add(128)) >> 8);
            if !run(&mut value, (rate.wrapping_add(64)) >> 7) {
                return false;
            }
        }
    }
    true
}

fn init_high(dsd: &mut DsdState, mono: bool) -> bool {
    if dsd.remaining() < if mono { 13 } else { 20 } {
        return false;
    }
    let rate_i = dsd.byte().unwrap_or(0) as i32;
    let rate_s = dsd.byte().unwrap_or(0);
    if rate_s != RATE_S {
        return false;
    }
    dsd.ptable = vec![0; PTABLE_BINS];
    if !init_ptable(&mut dsd.ptable, rate_i, rate_s as i32) {
        return false;
    }
    let channels = if mono { 1 } else { 2 };
    for ci in 0..channels {
        let f1 = (dsd.byte().unwrap_or(0) as i32) << (PRECISION - 8);
        let f2 = (dsd.byte().unwrap_or(0) as i32) << (PRECISION - 8);
        let f3 = (dsd.byte().unwrap_or(0) as i32) << (PRECISION - 8);
        let f4 = (dsd.byte().unwrap_or(0) as i32) << (PRECISION - 8);
        let f5 = (dsd.byte().unwrap_or(0) as i32) << (PRECISION - 8);
        let mut factor = (dsd.byte().unwrap_or(0) as i32) & 0xff;
        factor |= ((dsd.byte().unwrap_or(0) as i32) << 8) & 0xff00;
        let f = &mut dsd.filters[ci];
        f.filter1 = f1;
        f.filter2 = f2;
        f.filter3 = f3;
        f.filter4 = f4;
        f.filter5 = f5;
        f.filter6 = 0;
        f.factor = ((factor as u32) << 16) as i32 >> 16;
    }
    dsd.high = 0xffff_ffff;
    dsd.low = 0;
    dsd.value = 0;
    for _ in 0..4 {
        let b = dsd.byte().unwrap_or(0);
        dsd.value = (dsd.value << 8) | b as u32;
    }
    dsd.ready = true;
    true
}

fn dsd_high_step(s: &mut Stream, chan: usize) {
    // One bit for one channel, exactly as in `decode_high()`.
    let idx = ((s.dsd.filters[chan].value >> (PRECISION - PRECISION_USE)) & 0xff) as usize;
    let pval = s.dsd.ptable.get(idx).copied().unwrap_or(0);
    let split = s.dsd.low.wrapping_add(
        (s.dsd.high.wrapping_sub(s.dsd.low) >> 8)
            .wrapping_mul((pval >> 16) as u32),
    );
    let f0: i32;
    let new_pval: i32;
    if s.dsd.value <= split {
        s.dsd.high = split;
        new_pval = pval.wrapping_add((UP.wrapping_sub(pval)) >> DECAY);
        f0 = -1;
    } else {
        s.dsd.low = split.wrapping_add(1);
        new_pval = pval.wrapping_add((DOWN.wrapping_sub(pval)) >> DECAY);
        f0 = 0;
    }
    if let Some(slot) = s.dsd.ptable.get_mut(idx) {
        *slot = new_pval;
    }
    while dsd_byte_ready(s.dsd.low, s.dsd.high) && s.dsd.byteptr < s.dsd.data.len() {
        let b = s.dsd.byte().unwrap_or(0);
        s.dsd.value = (s.dsd.value << 8) | b as u32;
        s.dsd.high = (s.dsd.high << 8) | 0xff;
        s.dsd.low <<= 8;
    }

    let f = &mut s.dsd.filters[chan];
    f.filter0 = f0;
    f.value = f.value.wrapping_add(f.filter6.wrapping_mul(8));
    f.byte = (f.byte << 1) | ((f0 & 1) as u32);
    f.factor = f.factor.wrapping_add(
        (((f.value ^ f.filter0) >> 31) | 1)
            & ((f.value ^ f.value.wrapping_sub(f.filter6.wrapping_mul(16))) >> 31),
    );
    f.filter1 = f
        .filter1
        .wrapping_add(((f.filter0 & VALUE_ONE).wrapping_sub(f.filter1)) >> 6);
    f.filter2 = f
        .filter2
        .wrapping_add(((f.filter0 & VALUE_ONE).wrapping_sub(f.filter2)) >> 4);
    f.filter3 = f.filter3.wrapping_add((f.filter2.wrapping_sub(f.filter3)) >> 4);
    f.filter4 = f.filter4.wrapping_add((f.filter3.wrapping_sub(f.filter4)) >> 4);
    f.value = (f.filter4.wrapping_sub(f.filter5)) >> 4;
    f.filter5 = f.filter5.wrapping_add(f.value);
    f.filter6 = f.filter6.wrapping_add((f.value.wrapping_sub(f.filter6)) >> 3);
    f.value = f.filter1.wrapping_sub(f.filter5)
        .wrapping_add((f.filter6.wrapping_mul(f.factor)) >> 2);
}

fn decode_high(s: &mut Stream, buffer: &mut [i32], sample_count: u32) -> bool {
    let stereo = s.wphdr.flags & MONO_DATA == 0;
    let mut out = 0usize;
    for _ in 0..sample_count {
        for chan in 0..2usize {
            if chan == 1 && !stereo {
                continue;
            }
            let f = &s.dsd.filters[chan];
            let v = f.filter1.wrapping_sub(f.filter5)
                .wrapping_add((f.filter6.wrapping_mul(f.factor)) >> 2);
            s.dsd.filters[chan].value = v;
        }
        for _ in 0..8 {
            dsd_high_step(s, 0);
            if stereo {
                dsd_high_step(s, 1);
            }
        }
        let b0 = s.dsd.filters[0].byte & 0xff;
        s.crc = s.crc.wrapping_add(s.crc << 1).wrapping_add(b0);
        if out >= buffer.len() {
            return false;
        }
        buffer[out] = b0 as i32;
        out += 1;
        s.dsd.filters[0].factor -= (s.dsd.filters[0].factor.wrapping_add(512)) >> 10;
        if stereo {
            let b1 = s.dsd.filters[1].byte & 0xff;
            s.crc = s.crc.wrapping_add(s.crc << 1).wrapping_add(b1);
            if out >= buffer.len() {
                return false;
            }
            buffer[out] = b1 as i32;
            out += 1;
            s.dsd.filters[1].factor -= (s.dsd.filters[1].factor.wrapping_add(512)) >> 10;
        }
    }
    true
}

/// `unpack_dsd_samples()`.
pub fn unpack_dsd_samples(
    ctx: &mut Context,
    s: &mut Stream,
    buffer: &mut [i32],
    mut sample_count: u32,
) -> u32 {
    let flags = s.wphdr.flags;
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

    if !s.mute_error {
        match s.dsd.mode {
            0 => {
                let mut total = sample_count as usize
                    * if flags & MONO_DATA != 0 { 1 } else { 2 };
                if s.dsd.remaining() < total {
                    total = s.dsd.remaining();
                }
                let mut i = 0usize;
                while i < total {
                    let Some(b) = s.dsd.byte() else { break };
                    s.crc = s.crc.wrapping_add(s.crc << 1).wrapping_add(b as u32);
                    if i < buffer.len() {
                        buffer[i] = b as i32;
                    }
                    i += 1;
                }
            }
            1 => {
                if !decode_fast(s, buffer, sample_count) {
                    s.mute_error = true;
                }
            }
            _ => {
                if !decode_high(s, buffer, sample_count) {
                    s.mute_error = true;
                }
            }
        }

        if s.sample_index + sample_count as i64 == block_end
            && !s.mute_error
            && s.crc != s.wphdr.crc
        {
            s.mute_error = true;
        }
    }

    if s.mute_error {
        let words = if ctx.reduced_channels == 1
            || ctx.num_channels == 1
            || flags & MONO_FLAG != 0
        {
            sample_count as usize
        } else {
            sample_count as usize * 2
        };
        for x in buffer.iter_mut().take(words) {
            *x = 0x55;
        }
        s.sample_index += sample_count as i64;
        return sample_count;
    }

    if flags & FALSE_STEREO != 0 {
        let mut dptr = sample_count as usize * 2;
        let mut sptr = sample_count as usize;
        let mut c = sample_count as i32;
        while c > 0 {
            c -= 1;
            dptr -= 1;
            sptr -= 1;
            if dptr < buffer.len() && sptr < buffer.len() {
                buffer[dptr] = buffer[sptr];
                buffer[dptr - 1] = buffer[sptr];
            }
        }
    }

    s.sample_index += sample_count as i64;
    sample_count
}

//////////////////////////// PCM decimation //////////////////////////////

const DECM_FILTER: [i32; 56] = [
    4, 17, 56, 147, 336, 692, 1315, 2337, 3926, 6281, 9631, 14216, 20275, 28021, 37619, 49155,
    62616, 77870, 94649, 112551, 131049, 149507, 167220, 183448, 197472, 208636, 216402, 220385,
    220385, 216402, 208636, 197472, 183448, 167220, 149507, 131049, 112551, 94649, 77870, 62616,
    49155, 37619, 28021, 20275, 14216, 9631, 6281, 3926, 2337, 1315, 692, 336, 147, 56, 17, 4,
];
const HISTORY_BYTES: usize = 7;

pub struct DecimationContext {
    conv_tables: [[i32; 256]; HISTORY_BYTES],
    chans: Vec<[u8; HISTORY_BYTES]>,
    num_channels: usize,
    reset: bool,
}

impl DecimationContext {
    pub fn new(num_channels: usize) -> Self {
        let mut ctx = DecimationContext {
            conv_tables: [[0; 256]; HISTORY_BYTES],
            chans: vec![[0x55; HISTORY_BYTES]; num_channels.max(1)],
            num_channels: num_channels.max(1),
            reset: true,
        };
        let filter_sum: f64 = DECM_FILTER.iter().map(|&v| v as f64).sum();
        let filter_scale = (((1u32 << 23) as f64) - 1.0) / filter_sum * 16.0;
        for (i, &term) in DECM_FILTER.iter().enumerate() {
            let scaled = (term as f64 * filter_scale + 0.5).floor() as i32;
            if scaled != 0 {
                for j in 0..256usize {
                    if j as i32 & (0x80 >> (i & 0x7)) != 0 {
                        ctx.conv_tables[i >> 3][j] =
                            ctx.conv_tables[i >> 3][j].wrapping_add(scaled);
                    } else {
                        ctx.conv_tables[i >> 3][j] =
                            ctx.conv_tables[i >> 3][j].wrapping_sub(scaled);
                    }
                }
            }
        }
        ctx.reset_state();
        ctx
    }

    fn reset_state(&mut self) {
        for ch in &mut self.chans {
            ch.fill(0x55);
        }
        self.reset = true;
    }

    /// `decimate_dsd_reset()`.
    pub fn decimate_dsd_reset(&mut self) {
        self.reset_state();
    }

    /// `decimate_dsd_run()`: `samples` holds `num_samples` interleaved frames.
    pub fn run(&mut self, samples: &mut [i32], num_samples: usize) {
        let nc = self.num_channels;
        let mut chan = 0usize;
        let mut remaining = num_samples;
        let mut ptr = 0usize;
        while remaining > 0 {
            if chan >= self.chans.len() || ptr >= samples.len() {
                break;
            }
            let input = samples[ptr] as u8;
            let mut sum: i32 = 0;
            {
                let delay = &mut self.chans[chan];
                for i in 0..HISTORY_BYTES - 1 {
                    delay[i] = delay[i + 1];
                    sum = sum.wrapping_add(self.conv_tables[i][delay[i] as usize]);
                }
                delay[HISTORY_BYTES - 1] = input;
                sum = sum.wrapping_add(
                    self.conv_tables[HISTORY_BYTES - 1][delay[HISTORY_BYTES - 1] as usize],
                );
            }
            samples[ptr] = (sum.wrapping_add(8)) >> 4;
            ptr += 1;
            chan += 1;
            if chan == nc {
                chan = 0;
                remaining -= 1;
            }
        }
        if self.reset {
            extrapolate_pcm(samples, HISTORY_BYTES - 1, num_samples, nc);
            self.reset = false;
        }
    }
}

fn extrapolate_pcm(
    samples: &mut [i32],
    samples_to_extrapolate: usize,
    samples_visible: usize,
    num_channels: usize,
) {
    let min_period = 5usize;
    let mut max_period = 10usize;
    if samples_visible < samples_to_extrapolate + min_period * 2 {
        return;
    }
    if samples_visible < samples_to_extrapolate + max_period * 2 {
        max_period = (samples_visible - samples_to_extrapolate) / 2;
    }
    if max_period < min_period || num_channels == 0 {
        return;
    }
    for chan in 0..num_channels {
        // Guard the full window we are about to read.
        let last = chan
            .checked_add((samples_to_extrapolate + 2 * max_period - 1) * num_channels);
        let Some(last) = last else { continue };
        if last >= samples.len() {
            continue;
        }
        let mut left_value_ave = 0.0f32;
        let mut right_value_ave = 0.0f32;
        for period in min_period..=max_period {
            let left_ratio =
                (samples_to_extrapolate as f32 + period as f32 / 2.0) / period as f32;
            let right_ratio = (period as f32 / 2.0) / period as f32;
            let sam1 = chan + samples_to_extrapolate * num_channels;
            let sam2 = sam1 + period * num_channels;
            let mut ave1 = 0.0f32;
            let mut ave2 = 0.0f32;
            for i in 0..period {
                ave1 += samples[sam1 + i * num_channels] as f32 / period as f32;
                ave2 += samples[sam2 + i * num_channels] as f32 / period as f32;
            }
            left_value_ave += ave1 + (ave1 - ave2) * left_ratio;
            right_value_ave += ave1 + (ave1 - ave2) * right_ratio;
        }
        let count = (max_period - min_period + 1) as f32;
        right_value_ave /= count;
        left_value_ave /= count;
        let slope =
            (right_value_ave - left_value_ave) / (samples_to_extrapolate - 1) as f32;
        for i in 0..samples_to_extrapolate {
            let v = left_value_ave + i as f32 * slope + 0.5;
            samples[chan + i * num_channels] = v as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_rejects_short_and_bad_mode() {
        let mut ctx = Context::default();
        let mut s = Stream::default();
        s.wphdr.block_samples = 4;
        assert!(!init_dsd_block(&mut ctx, &mut s, &[0]));
        assert!(!init_dsd_block(&mut ctx, &mut s, &[0, 9, 0, 0]));
        // stored mode with wrong payload length
        assert!(!init_dsd_block(&mut ctx, &mut s, &[0, 0, 1]));
    }

    #[test]
    fn stored_mode_roundtrip_and_crc() {
        let mut ctx = Context::default();
        let mut s = Stream::default();
        s.wphdr.flags = MONO_FLAG; // mono stream, 4 bytes of DSD
        s.wphdr.block_samples = 4;
        s.wphdr.crc = {
            let mut crc = 0xffff_ffffu32;
            for &b in &[0x55u8, 0x12, 0xab, 0x00] {
                crc = crc.wrapping_add(crc << 1).wrapping_add(b as u32);
            }
            crc
        };
        assert!(init_dsd_block(&mut ctx, &mut s, &[1, 0, 0x55, 0x12, 0xab, 0x00]));
        s.crc = 0xffff_ffff;
        let mut buf = [0i32; 4];
        assert_eq!(unpack_dsd_samples(&mut ctx, &mut s, &mut buf, 4), 4);
        assert_eq!(buf, [0x55, 0x12, 0xab, 0x00]);
    }

    #[test]
    fn decimate_reset_is_idempotent() {
        // `decimate_dsd_reset()` twice must equal once, and equal a fresh
        // context: the seek path resets then decodes warm-up frames.
        let input: Vec<i32> = (0..512)
            .map(|i| ((i * 37 + 11) % 251) as i32 - 128)
            .collect();

        let mut fresh = DecimationContext::new(2);
        let mut expected = input.clone();
        fresh.run(&mut expected, 256);

        let mut used = DecimationContext::new(2);
        let mut warm = input.clone();
        used.run(&mut warm, 256);
        used.decimate_dsd_reset();
        used.decimate_dsd_reset();
        let mut after = input.clone();
        used.run(&mut after, 256);
        assert_eq!(after, expected);

        // Resetting again reproduces the same output yet again.
        used.decimate_dsd_reset();
        let mut again = input.clone();
        used.run(&mut again, 256);
        assert_eq!(again, expected);
    }

    #[test]
    fn decimation_of_constant_is_finite() {
        let mut dec = DecimationContext::new(1);
        let mut buf = vec![0x55i32; 64];
        dec.run(&mut buf, 64);
        assert!(buf.iter().all(|&v| v == buf[0]));
    }
}
