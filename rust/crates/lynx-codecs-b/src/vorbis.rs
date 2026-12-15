//! Vorbis decoder, ported from `third_party/stb_vorbis/stb_vorbis.c`
//! (public domain / MIT, Sean Barrett).
//!
//! The structure follows the C source closely: setup-header parsing builds
//! codebooks, floors, residues, mappings and modes; each audio packet is
//! bit-unpacked into floors and residues, inverse-coupled, multiplied by the
//! floor curve and transformed with the inverse MDCT; `finish_frame` overlaps
//! consecutive windows.
//!
//! stb_vorbis does not implement floor 0 (pre-2004 files); this port fills
//! that gap from the specification and libvorbis. See `PORTING.md`.

use crate::mdct::{bit_reverse, compute_window, ilog, Mdct};

const NO_CODE: u8 = 255;
const EOP: i32 = -1;
const FAST_HUFFMAN_LENGTH: usize = 10;
const FAST_HUFFMAN_TABLE_SIZE: usize = 1 << FAST_HUFFMAN_LENGTH;
const FAST_HUFFMAN_TABLE_MASK: u32 = FAST_HUFFMAN_TABLE_SIZE as u32 - 1;

type Result<T> = std::result::Result<T, crate::pushdata::StbError>;

use crate::pushdata::StbError;

fn vorbis_validate(data: &[u8]) -> bool {
    data.len() >= 6 && &data[..6] == b"vorbis"
}

fn float32_unpack(x: u32) -> f32 {
    let mantissa = x & 0x1f_ffff;
    let sign = x & 0x8000_0000;
    let exp = (x & 0x7fe0_0000) >> 21;
    let res = if sign != 0 {
        -(mantissa as f64)
    } else {
        mantissa as f64
    };
    (res * 2f64.powi(exp as i32 - 788)) as f32
}

fn lookup1_values(entries: i32, dim: i32) -> i32 {
    if dim <= 0 {
        return -1;
    }
    let mut r = ((entries as f64).ln() / dim as f64).exp().floor() as i32;
    if ((r + 1) as f64).powi(dim) <= entries as f64 {
        r += 1;
    }
    if ((r + 1) as f64).powi(dim) <= entries as f64 {
        return -1;
    }
    if (r as f64).powi(dim) > entries as f64 {
        return -1;
    }
    r
}

// ---------------------------------------------------------------------------
// Bit reader over one packet
// ---------------------------------------------------------------------------

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    valid_bits: i32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            acc: 0,
            valid_bits: 0,
        }
    }

    fn no_more_bytes(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn get8_raw(&mut self) -> i32 {
        if self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            b as i32
        } else {
            EOP
        }
    }

    fn get_bits(&mut self, n: i32) -> u32 {
        if self.valid_bits < 0 {
            return 0;
        }
        if self.valid_bits < n {
            if n > 24 {
                let z = self.get_bits(24);
                return z + (self.get_bits(n - 24) << 24);
            }
            if self.valid_bits == 0 {
                self.acc = 0;
            }
            while self.valid_bits < n {
                let z = self.get8_raw();
                if z == EOP {
                    self.valid_bits = -1;
                    return 0;
                }
                self.acc += (z as u32) << self.valid_bits;
                self.valid_bits += 8;
            }
        }
        let z = self.acc & ((1u32 << n) - 1);
        self.acc >>= n;
        self.valid_bits -= n;
        z
    }

    fn prep_huffman(&mut self) {
        if self.valid_bits < 0 {
            return;
        }
        if self.valid_bits <= 24 {
            if self.valid_bits == 0 {
                self.acc = 0;
            }
            loop {
                if self.no_more_bytes() {
                    return;
                }
                let z = self.get8_raw();
                if z == EOP {
                    return;
                }
                self.acc += (z as u32) << self.valid_bits;
                self.valid_bits += 8;
                if self.valid_bits > 24 {
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Codebook
// ---------------------------------------------------------------------------

/// LSB-first bit writer (libvorbis `oggpack_write`), the exact inverse
/// of [`Bits`]: values are emitted low-bit first into bytes low-bit
/// first, zero-padded at the end.
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    nbits: u32,
    total_bits: usize,
}

impl BitWriter {
    fn write(&mut self, value: u32, bits: u32) {
        let mut value = value;
        let mut bits = bits;
        while bits > 0 {
            let take = bits.min(32 - self.nbits);
            let mask = if take == 32 { u32::MAX } else { (1u64 << take) as u32 - 1 };
            self.acc |= (value & mask) << self.nbits;
            self.nbits += take;
            value >>= take;
            bits -= take;
            self.total_bits += take as usize;
            if self.nbits == 32 {
                self.out.extend_from_slice(&self.acc.to_le_bytes());
                self.acc = 0;
                self.nbits = 0;
            }
        }
    }

    /// Flushes the partial byte (zero-padded) and returns the bytes and
    /// the total bit count written.
    fn finish(mut self) -> (Vec<u8>, usize) {
        while self.nbits > 0 {
            let take = self.nbits.min(8);
            self.out.push((self.acc & 0xff) as u8);
            self.acc >>= take;
            self.nbits -= take;
        }
        (self.out, self.total_bits)
    }
}

/// Writes one codebook exactly as libvorbis `vorbis_staticbook_pack`
/// (`third_party/vorbis/src/codebook.c`) does: magic, dimensions,
/// entries, ordered/unordered length coding as flagged in the stream,
/// map type, and for mapped books the
/// packed float32 min/delta, quant bits, sequence flag, and quantized
/// values. Returns `None` where the C function returns -1 (no
/// quantlist, unknown map type) or the retained raw fields are absent.
fn pack_codebook_into(c: &Codebook, w: &mut BitWriter) -> Option<()> {
    if c.entries == 0 || c.raw_lengths.len() != c.entries {
        return None;
    }
    let lengths = &c.raw_lengths;
    w.write(0x564342, 24);
    w.write(c.dimensions as u32, 16);
    w.write(c.entries as u32, 24);

    // The stream's own ordered flag is kept: equal lengths can be coded
    // either way, and the fixture packet pins which one libvorbis wrote.
    if c.raw_ordered {
        if lengths[0] == 0 {
            return None;
        }
        w.write(1, 1);
        w.write((lengths[0] - 1) as u32, 5);
        let mut count = 0usize;
        for i in 1..c.entries {
            let (this, last) = (lengths[i], lengths[i - 1]);
            if this > last {
                for _ in last..this {
                    w.write((i - count) as u32, ilog((c.entries - count) as i32) as u32);
                    count = i;
                }
            }
        }
        w.write(
            (c.entries - count) as u32,
            ilog((c.entries - count) as i32) as u32,
        );
    } else {
        w.write(0, 1);
        if lengths.iter().all(|&l| l != 0) {
            w.write(0, 1);
            for &l in lengths {
                w.write((l - 1) as u32, 5);
            }
        } else {
            w.write(1, 1);
            for &l in lengths {
                if l == 0 {
                    w.write(0, 1);
                } else {
                    w.write(1, 1);
                    w.write((l - 1) as u32, 5);
                }
            }
        }
    }

    let maptype = c.raw_lookup_type;
    w.write(maptype as u32, 4);
    match maptype {
        0 => {}
        1 | 2 => {
            if c.quantlist.is_empty() || c.value_bits == 0 {
                return None;
            }
            w.write(c.q_min_bits, 32);
            w.write(c.q_delta_bits, 32);
            w.write((c.value_bits - 1) as u32, 4);
            w.write(c.sequence_p as u32, 1);
            let quantvals: usize = if maptype == 1 {
                let v = lookup1_values(c.entries as i32, c.dimensions as i32);
                if v < 0 {
                    return None;
                }
                v as usize
            } else {
                c.entries.checked_mul(c.dimensions)?
            };
            if c.quantlist.len() < quantvals {
                return None;
            }
            for &q in &c.quantlist[..quantvals] {
                w.write(q, c.value_bits as u32);
            }
        }
        _ => return None,
    }
    Some(())
}

/// `vorbis_staticbook_pack` for one codebook: the packed bytes
/// (zero-padded to a byte boundary) and the exact bit count.
fn pack_codebook(c: &Codebook) -> Option<(Vec<u8>, usize)> {
    let mut w = BitWriter::default();
    pack_codebook_into(c, &mut w)?;
    Some(w.finish())
}

#[derive(Default)]
struct Codebook {
    dimensions: usize,
    entries: usize,
    codeword_lengths: Vec<u8>,
    minimum_value: f32,
    delta_value: f32,
    value_bits: u8,
    lookup_type: u8,
    sequence_p: bool,
    sparse: bool,
    lookup_values: u32,
    multiplicands: Vec<f32>,
    codewords: Vec<u32>,
    sorted_codewords: Vec<u32>,
    sorted_values: Vec<i32>,
    sorted_entries: usize,
    fast_huffman: Vec<i16>,
    // Raw fields as read from the bitstream, retained for
    // `pack_codebook` (libvorbis `vorbis_staticbook_pack`): the parse
    // above destructively expands lookup type 1, dequantizes the value
    // list, and collapses sparse lengths, none of which is invertible.
    raw_lengths: Vec<u8>, // per entry, 0 = unused
    raw_ordered: bool,   // length coding was ordered in the stream
    // The sparse flag and present-entry count as read from the stream,
    // before stb's sparse->dense conversion below can clear `sparse`:
    // both feed `setup_temp_memory_required` (see `Vorbis::setup_temp_memory_required`).
    raw_sparse: bool,
    raw_total: usize,
    raw_lookup_type: u8,
    q_min_bits: u32,
    q_delta_bits: u32,
    quantlist: Vec<u32>,
}

fn add_entry(
    c: &mut Codebook,
    huff_code: u32,
    symbol: usize,
    count: usize,
    len: u8,
    values: &mut [u32],
) {
    if !c.sparse {
        c.codewords[symbol] = huff_code;
    } else {
        c.codewords[count] = huff_code;
        c.codeword_lengths[count] = len;
        values[count] = symbol as u32;
    }
}

fn compute_codewords(c: &mut Codebook, len: &[u8], n: usize, values: &mut [u32]) -> bool {
    let mut available = [0u32; 32];
    let mut m = 0usize;
    let mut k = 0usize;
    while k < n {
        if len[k] < NO_CODE {
            break;
        }
        k += 1;
    }
    if k == n {
        // no entries with a code
        return true;
    }
    if len[k] >= 32 {
        return false;
    }
    add_entry(c, 0, k, m, len[k], values);
    m += 1;
    for i in 1..=len[k] as usize {
        available[i] = 1u32 << (32 - i);
    }
    for i in (k + 1)..n {
        let mut z = len[i] as i32;
        if z == NO_CODE as i32 {
            continue;
        }
        if z >= 32 {
            return false;
        }
        while z > 0 && available[z as usize] == 0 {
            z -= 1;
        }
        if z == 0 {
            return false;
        }
        let res = available[z as usize];
        available[z as usize] = 0;
        add_entry(c, bit_reverse(res), i, m, len[i], values);
        m += 1;
        if z != len[i] as i32 {
            let mut y = len[i] as i32;
            while y > z {
                available[y as usize] = res + (1u32 << (32 - y));
                y -= 1;
            }
        }
    }
    true
}

fn include_in_sort(c: &Codebook, len: u8) -> bool {
    if c.sparse {
        return len != NO_CODE;
    }
    if len == NO_CODE {
        return false;
    }
    len > 10
}

fn compute_sorted_huffman(c: &mut Codebook, lengths: &[u8], values: &[u32]) {
    if !c.sparse {
        let mut k = 0;
        for i in 0..c.entries {
            if include_in_sort(c, lengths[i]) {
                c.sorted_codewords[k] = bit_reverse(c.codewords[i]);
                k += 1;
            }
        }
    } else {
        for i in 0..c.sorted_entries {
            c.sorted_codewords[i] = bit_reverse(c.codewords[i]);
        }
    }

    c.sorted_codewords[..c.sorted_entries].sort_unstable();
    if !c.sorted_codewords.is_empty() {
        let last = c.sorted_codewords.len() - 1;
        c.sorted_codewords[last] = u32::MAX;
    }

    let len = if c.sparse { c.sorted_entries } else { c.entries };
    for i in 0..len {
        let huff_len = if c.sparse { lengths[values[i] as usize] } else { lengths[i] };
        if include_in_sort(c, huff_len) {
            let code = bit_reverse(c.codewords[i]);
            let mut x = 0usize;
            let mut n = c.sorted_entries;
            while n > 1 {
                let m = x + (n >> 1);
                if c.sorted_codewords[m] <= code {
                    x = m;
                    n -= n >> 1;
                } else {
                    n >>= 1;
                }
            }
            if c.sparse {
                c.sorted_values[x] = values[i] as i32;
                c.codeword_lengths[x] = huff_len;
            } else {
                c.sorted_values[x] = i as i32;
            }
        }
    }
}

/// `DECODE_RAW`: returns the symbol, or -1 on end-of-packet / error.
fn decode_raw(br: &mut Bits, c: &Codebook) -> i32 {
    br.prep_huffman();

    if c.codewords.is_empty() && c.sorted_codewords.is_empty() {
        return -1;
    }

    let use_binary = if c.entries > 8 {
        !c.sorted_codewords.is_empty()
    } else {
        c.codewords.is_empty()
    };

    if use_binary {
        let code = bit_reverse(br.acc);
        let mut x = 0usize;
        let mut n = c.sorted_entries;
        while n > 1 {
            let m = x + (n >> 1);
            if c.sorted_codewords[m] <= code {
                x = m;
                n -= n >> 1;
            } else {
                n >>= 1;
            }
        }
        let mut xi = x;
        if !c.sparse {
            xi = c.sorted_values[x] as usize;
        }
        let len = c.codeword_lengths[xi] as i32;
        if br.valid_bits >= len {
            br.acc >>= len;
            br.valid_bits -= len;
            return xi as i32;
        }
        br.valid_bits = 0;
        return -1;
    }

    for i in 0..c.entries {
        let l = c.codeword_lengths[i];
        if l == NO_CODE {
            continue;
        }
        if c.codewords[i] == (br.acc & ((1u32 << l) - 1)) {
            if br.valid_bits >= l as i32 {
                br.acc >>= l;
                br.valid_bits -= l as i32;
                return i as i32;
            }
            br.valid_bits = 0;
            return -1;
        }
    }
    br.valid_bits = 0;
    -1
}

/// `compute_accelerated_huffman`: fills the 1024-entry fast lookup table.
fn compute_accelerated_huffman(c: &mut Codebook) {
    c.fast_huffman = vec![-1i16; FAST_HUFFMAN_TABLE_SIZE];
    let mut len = if c.sparse { c.sorted_entries } else { c.entries };
    if len > 32767 {
        len = 32767;
    }
    for i in 0..len {
        let l = c.codeword_lengths[i] as usize;
        if l <= FAST_HUFFMAN_LENGTH && l > 0 {
            let mut z = if c.sparse {
                bit_reverse(c.sorted_codewords[i])
            } else {
                c.codewords[i]
            };
            while (z as usize) < FAST_HUFFMAN_TABLE_SIZE {
                c.fast_huffman[z as usize] = i as i16;
                z += 1 << l;
            }
        }
    }
}

/// `DECODE_RAW`: fast table lookup for short codes, then the slow path.
fn decode_scalar(br: &mut Bits, c: &Codebook) -> i32 {
    if br.valid_bits < FAST_HUFFMAN_LENGTH as i32 {
        br.prep_huffman();
    }
    let mut i = c.fast_huffman[(br.acc & FAST_HUFFMAN_TABLE_MASK) as usize] as i32;
    if i >= 0 {
        let n = c.codeword_lengths[i as usize] as i32;
        br.acc >>= n;
        br.valid_bits -= n;
        if br.valid_bits < 0 {
            br.valid_bits = 0;
            return -1;
        }
        return i;
    }
    i = decode_raw(br, c);
    i
}

/// `DECODE`: raw decode plus the sparse symbol remap.
fn decode(br: &mut Bits, c: &Codebook) -> i32 {
    let z = decode_scalar(br, c);
    if c.sparse && z >= 0 {
        c.sorted_values[z as usize]
    } else {
        z
    }
}

fn codebook_decode_start(br: &mut Bits, c: &Codebook) -> i32 {
    if c.lookup_type == 0 {
        return -1;
    }
    let z = decode_scalar(br, c);
    if z < 0 {
        if br.no_more_bytes() {
            return z;
        }
        return -1;
    }
    z
}

fn codebook_decode(br: &mut Bits, c: &Codebook, output: &mut [f32], len: usize) -> bool {
    let z = codebook_decode_start(br, c);
    if z < 0 {
        return false;
    }
    let len = len.min(c.dimensions).min(output.len());
    let z = z as usize * c.dimensions;
    if z + len > c.multiplicands.len() {
        return false;
    }
    if c.sequence_p {
        let mut last = 0.0f32;
        for i in 0..len {
            let val = c.multiplicands[z + i] + last;
            output[i] += val;
            last = val + c.minimum_value;
        }
    } else {
        for i in 0..len {
            output[i] += c.multiplicands[z + i];
        }
    }
    true
}

fn codebook_decode_step(
    br: &mut Bits,
    c: &Codebook,
    output: &mut [f32],
    len: usize,
    step: usize,
) -> bool {
    let z = codebook_decode_start(br, c);
    if z < 0 {
        return false;
    }
    let len = len.min(c.dimensions);
    let mut last = 0.0f32;
    let z = z as usize * c.dimensions;
    if z + len > c.multiplicands.len() {
        return false;
    }
    for i in 0..len {
        let val = c.multiplicands[z + i] + last;
        if i * step < output.len() {
            output[i * step] += val;
        }
        if c.sequence_p {
            last = val;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn codebook_decode_deinterleave_repeat(
    br: &mut Bits,
    c: &Codebook,
    buffers: &mut [Vec<f32>],
    chan_of: &[Option<usize>],
    ch: usize,
    c_inter: &mut usize,
    p_inter: &mut usize,
    len: usize,
    mut total_decode: usize,
) -> bool {
    if c.lookup_type == 0 {
        return false;
    }
    let mut effective = c.dimensions;
    while total_decode > 0 {
        let mut last = 0.0f32;
        let z = decode_scalar(br, c);
        if z < 0 {
            return false;
        }
        let z = z as usize;
        let used = *p_inter * ch + *c_inter;
        if used + effective > len * ch {
            let e = (len * ch) as isize - (*p_inter * ch) as isize + *c_inter as isize;
            effective = e.max(0) as usize;
        }
        if effective == 0 {
            break;
        }
        let z = z * c.dimensions;
        if z + effective > c.multiplicands.len() {
            return false;
        }
        if c.sequence_p {
            for i in 0..effective {
                let val = c.multiplicands[z + i] + last;
                if let Some(a) = chan_of[*c_inter] {
                    if *p_inter < buffers[a].len() {
                        buffers[a][*p_inter] += val;
                    }
                }
                *c_inter += 1;
                if *c_inter == ch {
                    *c_inter = 0;
                    *p_inter += 1;
                }
                last = val;
            }
        } else {
            for i in 0..effective {
                let val = c.multiplicands[z + i] + last;
                if let Some(a) = chan_of[*c_inter] {
                    if *p_inter < buffers[a].len() {
                        buffers[a][*p_inter] += val;
                    }
                }
                *c_inter += 1;
                if *c_inter == ch {
                    *c_inter = 0;
                    *p_inter += 1;
                }
            }
        }
        total_decode -= effective;
    }
    true
}

// ---------------------------------------------------------------------------
// Floor / residue / mapping / mode
// ---------------------------------------------------------------------------

struct Floor0 {
    order: usize,
    rate: u32,
    bark_map_size: usize,
    amplitude_bits: u8,
    amplitude_offset: u8,
    book_list: Vec<u8>,
    /// Bark index for every spectral bin, per block size.
    linearmap: [Vec<usize>; 2],
}

#[derive(Clone)]
struct Floor1 {
    partitions: usize,
    partition_class_list: Vec<u8>,
    class_dimensions: Vec<u8>,
    class_subclasses: Vec<u8>,
    class_masterbooks: Vec<u8>,
    subclass_books: Vec<[i16; 8]>,
    xlist: Vec<u16>,
    sorted_order: Vec<u8>,
    neighbors: Vec<[u8; 2]>,
    floor1_multiplier: u8,
    values: usize,
}

enum Floor {
    Floor0(Floor0),
    Floor1(Floor1),
}

/// Writes one floor-0 configuration as libvorbis `floor0_unpack`
/// (`third_party/vorbis/src/floor0.c`) reads it: order, rate, Bark map
/// size, amplitude bits and offset, book count and book list.
fn pack_floor0_into(g: &Floor0, w: &mut BitWriter) {
    w.write(g.order as u32, 8);
    w.write(g.rate, 16);
    w.write(g.bark_map_size as u32, 16);
    w.write(g.amplitude_bits as u32, 6);
    w.write(g.amplitude_offset as u32, 8);
    w.write(g.book_list.len() as u32 - 1, 4);
    for &b in &g.book_list {
        w.write(b as u32, 8);
    }
}

/// Writes one floor-1 configuration exactly as libvorbis `floor1_pack`
/// (`third_party/vorbis/src/floor1.c`) does: partitions and their classes,
/// the class table, the multiplier, range bits and the post list.
fn pack_floor1_into(g: &Floor1, w: &mut BitWriter) {
    w.write(g.partitions as u32, 5);
    let mut maxclass: i32 = -1;
    for &pc in &g.partition_class_list {
        w.write(pc as u32, 4);
        if pc as i32 > maxclass {
            maxclass = pc as i32;
        }
    }
    for j in 0..(maxclass + 1) as usize {
        w.write(g.class_dimensions[j] as u32 - 1, 3);
        w.write(g.class_subclasses[j] as u32, 2);
        if g.class_subclasses[j] != 0 {
            w.write(g.class_masterbooks[j] as u32, 8);
        }
        for k in 0..(1usize << g.class_subclasses[j]) {
            w.write((g.subclass_books[j][k] + 1) as u32, 8);
        }
    }
    w.write(g.floor1_multiplier as u32 - 1, 2);
    let maxposit = g.xlist[1] as i32;
    let rangebits = ilog(maxposit - 1) as u32;
    w.write(rangebits, 4);
    let mut count = 0usize;
    let mut k = 0usize;
    for j in 0..g.partitions {
        count += g.class_dimensions[g.partition_class_list[j] as usize] as usize;
        while k < count {
            w.write(g.xlist[k + 2] as u32, rangebits);
            k += 1;
        }
    }
}

struct Residue {
    begin: u32,
    end: u32,
    part_size: u32,
    classbook: usize,
    classdata: Vec<Vec<u8>>,
    residue_books: Vec<[i16; 8]>,
}

/// Writes one residue configuration exactly as libvorbis `res0_pack`
/// (`third_party/vorbis/src/res0.c`, shared by residue types 0, 1 and 2)
/// does: begin/end, grouping, partition count, group book, the per-class
/// stage bitmask and the stage book list.
fn pack_residue_into(r: &Residue, w: &mut BitWriter) {
    w.write(r.begin, 24);
    w.write(r.end, 24);
    w.write(r.part_size - 1, 24);
    w.write(r.residue_books.len() as u32 - 1, 6);
    w.write(r.classbook as u32, 8);
    for books in &r.residue_books {
        let mut secondstages = 0u32;
        for (k, &b) in books.iter().enumerate() {
            if b != -1 {
                secondstages |= 1 << k;
            }
        }
        if ilog(secondstages as i32) > 3 {
            w.write(secondstages, 3);
            w.write(1, 1);
            w.write(secondstages >> 3, 5);
        } else {
            w.write(secondstages, 4);
        }
    }
    for books in &r.residue_books {
        for &b in books.iter() {
            if b != -1 {
                w.write(b as u32, 8);
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct MappingChannel {
    magnitude: u8,
    angle: u8,
    mux: u8,
}

#[derive(Clone)]
struct Mapping {
    coupling_steps: usize,
    chan: Vec<MappingChannel>,
    submaps: usize,
    submap_floor: Vec<u8>,
    submap_residue: Vec<u8>,
}

/// Writes one mapping exactly as libvorbis `mapping0_pack`
/// (`third_party/vorbis/src/mapping0.c`) does: submap and coupling flags,
/// coupling mag/angle pairs, reserved bits, channel mux list (only with
/// several submaps) and each submap's floor/residue indices.
fn pack_mapping_into(m: &Mapping, w: &mut BitWriter) {
    if m.submaps > 1 {
        w.write(1, 1);
        w.write(m.submaps as u32 - 1, 4);
    } else {
        w.write(0, 1);
    }
    if m.coupling_steps > 0 {
        w.write(1, 1);
        w.write(m.coupling_steps as u32 - 1, 8);
        let bits = ilog(m.chan.len() as i32 - 1) as u32;
        for c in &m.chan[..m.coupling_steps] {
            w.write(c.magnitude as u32, bits);
            w.write(c.angle as u32, bits);
        }
    } else {
        w.write(0, 1);
    }
    w.write(0, 2); // reserved
    if m.submaps > 1 {
        for c in &m.chan {
            w.write(c.mux as u32, 4);
        }
    }
    for j in 0..m.submaps {
        w.write(0, 8); // time submap unused
        w.write(m.submap_floor[j] as u32, 8);
        w.write(m.submap_residue[j] as u32, 8);
    }
}

#[derive(Clone, Copy)]
struct Mode {
    blockflag: bool,
    mapping: usize,
}

/// Writes one mode exactly as libvorbis `_vorbis_pack_books`
/// (`third_party/vorbis/src/info.c`) does: block flag, window type,
/// transform type and mapping index. The parser only accepts window and
/// transform type 0, so those are what a parsed mode holds.
fn pack_mode_into(m: &Mode, w: &mut BitWriter) {
    w.write(m.blockflag as u32, 1);
    w.write(0, 16); // windowtype
    w.write(0, 16); // transformtype
    w.write(m.mapping as u32, 8);
}

fn neighbors(x: &[u16], n: usize) -> (i32, i32) {
    let mut low = -1i32;
    let mut high = 65536i32;
    let mut plow = 0i32;
    let mut phigh = 0i32;
    for i in 0..n {
        let xi = x[i] as i32;
        if xi > low && x[i] < x[n] {
            plow = i as i32;
            low = xi;
        }
        if xi < high && x[i] > x[n] {
            phigh = i as i32;
            high = xi;
        }
    }
    (plow, phigh)
}

fn predict_point(x: i32, x0: i32, x1: i32, y0: i32, y1: i32) -> i32 {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx == 0 {
        return y0;
    }
    let err = dy.abs() * (x - x0);
    let off = err / adx;
    if dy < 0 { y0 - off } else { y0 + off }
}

/// The 256-entry `inverse_db_table` from the Vorbis specification.
static INVERSE_DB_TABLE: [f32; 256] = [
    1.0649863e-07, 1.1341951e-07, 1.2079015e-07, 1.2863978e-07, 1.3699951e-07, 1.4590251e-07,
    1.5538408e-07, 1.6548181e-07, 1.7623575e-07, 1.8768855e-07, 1.9988561e-07, 2.1287530e-07,
    2.2670913e-07, 2.4144197e-07, 2.5713223e-07, 2.7384213e-07, 2.9163793e-07, 3.1059021e-07,
    3.3077411e-07, 3.5226968e-07, 3.7516214e-07, 3.9954229e-07, 4.2550680e-07, 4.5315863e-07,
    4.8260743e-07, 5.1396998e-07, 5.4737065e-07, 5.8294187e-07, 6.2082472e-07, 6.6116941e-07,
    7.0413592e-07, 7.4989464e-07, 7.9862701e-07, 8.5052630e-07, 9.0579828e-07, 9.6466216e-07,
    1.0273513e-06, 1.0941144e-06, 1.1652161e-06, 1.2409384e-06, 1.3215816e-06, 1.4074654e-06,
    1.4989305e-06, 1.5963394e-06, 1.7000785e-06, 1.8105592e-06, 1.9282195e-06, 2.0535261e-06,
    2.1869758e-06, 2.3290978e-06, 2.4804557e-06, 2.6416497e-06, 2.8133190e-06, 2.9961443e-06,
    3.1908506e-06, 3.3982101e-06, 3.6190449e-06, 3.8542308e-06, 4.1047004e-06, 4.3714470e-06,
    4.6555282e-06, 4.9580707e-06, 5.2802740e-06, 5.6234160e-06, 5.9888572e-06, 6.3780469e-06,
    6.7925283e-06, 7.2339451e-06, 7.7040476e-06, 8.2047000e-06, 8.7378876e-06, 9.3057248e-06,
    9.9104632e-06, 1.0554501e-05, 1.1240392e-05, 1.1970856e-05, 1.2748789e-05, 1.3577278e-05,
    1.4459606e-05, 1.5399272e-05, 1.6400004e-05, 1.7465768e-05, 1.8600792e-05, 1.9809576e-05,
    2.1096914e-05, 2.2467911e-05, 2.3928002e-05, 2.5482978e-05, 2.7139006e-05, 2.8902651e-05,
    3.0780908e-05, 3.2781225e-05, 3.4911534e-05, 3.7180282e-05, 3.9596466e-05, 4.2169667e-05,
    4.4910090e-05, 4.7828601e-05, 5.0936773e-05, 5.4246931e-05, 5.7772202e-05, 6.1526565e-05,
    6.5524908e-05, 6.9783085e-05, 7.4317983e-05, 7.9147585e-05, 8.4291040e-05, 8.9768747e-05,
    9.5602426e-05, 0.00010181521, 0.00010843174, 0.00011547824, 0.00012298267, 0.00013097477,
    0.00013948625, 0.00014855085, 0.00015820453, 0.00016848555, 0.00017943469, 0.00019109536,
    0.00020351382, 0.00021673929, 0.00023082423, 0.00024582449, 0.00026179955, 0.00027881276,
    0.00029693158, 0.00031622787, 0.00033677814, 0.00035866388, 0.00038197188, 0.00040679456,
    0.00043323036, 0.00046138411, 0.00049136745, 0.00052329927, 0.00055730621, 0.00059352311,
    0.00063209358, 0.00067317058, 0.000716917, 0.0007635063, 0.00081312324, 0.00086596457,
    0.00092223983, 0.00098217216, 0.0010459992, 0.0011139742, 0.0011863665, 0.0012634633,
    0.0013455702, 0.0014330129, 0.0015261382, 0.0016253153, 0.0017309374, 0.0018434235,
    0.0019632195, 0.0020908006, 0.0022266726, 0.0023713743, 0.0025254795, 0.0026895994,
    0.0028643847, 0.0030505286, 0.0032487691, 0.0034598925, 0.0036847358, 0.0039241906,
    0.0041792066, 0.004450795, 0.0047400328, 0.0050480668, 0.0053761186, 0.0057254891,
    0.0060975636, 0.0064938176, 0.0069158225, 0.0073652516, 0.0078438871, 0.0083536271,
    0.0088964928, 0.009474637, 0.010090352, 0.01074608, 0.011444421, 0.012188144, 0.012980198,
    0.013823725, 0.014722068, 0.015678791, 0.016697687, 0.017782797, 0.018938423, 0.020169149,
    0.021479854, 0.022875735, 0.02436233, 0.025945531, 0.027631618, 0.029427276, 0.031339626,
    0.033376252, 0.035545228, 0.037855157, 0.040315199, 0.042935108, 0.045725273, 0.048696758,
    0.051861348, 0.055231591, 0.05882085, 0.062643361, 0.066714279, 0.071049749, 0.075666962,
    0.080584227, 0.085821044, 0.091398179, 0.097337747, 0.1036633, 0.11039993, 0.11757434,
    0.12521498, 0.13335215, 0.14201813, 0.15124727, 0.16107617, 0.1715438, 0.18269168,
    0.19456402, 0.20720788, 0.22067342, 0.23501402, 0.25028656, 0.26655159, 0.28387361,
    0.30232132, 0.32196786, 0.34289114, 0.36517414, 0.38890521, 0.41417847, 0.44109412,
    0.4697589, 0.50028648, 0.53279791, 0.56742212, 0.6042964, 0.64356699, 0.68538959,
    0.72993007, 0.77736504, 0.8278826, 0.88168307, 0.9389798, 1.0,
];

fn draw_line(output: &mut [f32], x0: i32, y0: i32, x1: i32, y1: i32, n: i32) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let mut ady = dy.abs();
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    ady -= base.abs() * adx;
    let mut x1 = x1;
    if x1 > n {
        x1 = n;
    }
    let mut x = x0;
    let mut y = y0;
    let mut err = 0;
    if x < x1 {
        if x >= 0 && (x as usize) < output.len() {
            output[x as usize] *= INVERSE_DB_TABLE[(y & 255) as usize];
        }
        x += 1;
        while x < x1 {
            err += ady;
            if err >= adx {
                err -= adx;
                y += sy;
            } else {
                y += base;
            }
            if x >= 0 && (x as usize) < output.len() {
                output[x as usize] *= INVERSE_DB_TABLE[(y & 255) as usize];
            }
            x += 1;
        }
    }
}

fn do_floor(g: &Floor1, final_y: &[i32], target: &mut [f32], n2: usize) {
    let mut lx = 0usize;
    let mut ly = final_y[0] * g.floor1_multiplier as i32;
    for q in 1..g.values {
        let j = g.sorted_order[q] as usize;
        if final_y[j] >= 0 {
            let hy = final_y[j] * g.floor1_multiplier as i32;
            let hx = g.xlist[j] as usize;
            if lx != hx {
                draw_line(target, lx as i32, ly, hx as i32, hy, n2 as i32);
            }
            lx = hx;
            ly = hy;
        }
    }
    if lx < n2 {
        for t in target.iter_mut().take(n2).skip(lx) {
            *t *= INVERSE_DB_TABLE[(ly & 255) as usize];
        }
    }
}

fn to_bark(n: f32) -> f32 {
    13.1 * (0.00074 * n).atan() + 2.24 * (n * n * 1.85e-8).atan() + 1e-4 * n
}

/// Linear (spectral bin) to Bark-band map used by floor 0.
fn bark_map(rate: u32, bark_map_size: usize, n: usize) -> Vec<usize> {
    let ln = bark_map_size;
    let scale = ln as f32 / to_bark(rate as f32 / 2.0);
    let mut map = vec![0usize; n];
    for (j, v) in map.iter_mut().enumerate() {
        let b = to_bark((rate as f32 / 2.0) / n as f32 * j as f32) * scale;
        let mut val = b.floor() as i32;
        if val < 0 {
            val = 0;
        }
        if val as usize >= ln {
            val = ln as i32 - 1;
        }
        *v = val as usize;
    }
    map
}

/// Floor 0 packet decode: amplitude, book number and LSP coefficients.
fn decode_floor0(
    br: &mut Bits,
    g: &Floor0,
    codebooks: &[Codebook],
    _n: usize,
) -> Option<(Vec<f32>, f32)> {
    if g.amplitude_bits == 0 || g.amplitude_bits > 24 {
        return None;
    }
    let amplitude = br.get_bits(g.amplitude_bits as i32);
    if amplitude == 0 {
        return None;
    }
    let booknum = br.get_bits(ilog(g.book_list.len() as i32));
    if booknum as usize >= g.book_list.len() {
        return None;
    }
    let book = &codebooks[g.book_list[booknum as usize] as usize];
    if book.dimensions == 0 {
        return None;
    }
    let mut lsp = vec![0.0f32; g.order];
    let mut j = 0usize;
    while j < g.order {
        let len = (g.order - j).min(book.dimensions);
        if !codebook_decode(br, book, &mut lsp[j..], len) {
            return None;
        }
        j += book.dimensions;
    }
    let mut last = 0.0f32;
    let mut j = 0usize;
    while j < g.order {
        let mut k = 0;
        while j < g.order && k < book.dimensions {
            lsp[j] += last;
            j += 1;
            k += 1;
        }
        last = lsp[j - 1];
    }
    let maxval = ((1u32 << g.amplitude_bits) - 1) as f32;
    let amp = amplitude as f32 / maxval * g.amplitude_offset as f32;
    Some((lsp, amp))
}

/// Multiplies the residue buffer by the floor 0 spectral envelope.
fn apply_floor0(
    target: &mut [f32],
    map: &[usize],
    ln: usize,
    lsp: &[f32],
    amp: f32,
    ampoffset: f32,
    n: usize,
) {
    let m = lsp.len();
    if m == 0 || ln == 0 || map.len() < n {
        return;
    }
    let mut lsp = lsp.to_vec();
    for v in lsp.iter_mut() {
        *v = 2.0 * v.cos();
    }
    let wdel = std::f32::consts::PI / ln as f32;
    let mut i = 0usize;
    while i < n {
        let k = map[i].min(ln - 1);
        let w = 2.0 * (wdel * k as f32).cos();
        let mut p = 0.5f32;
        let mut q = 0.5f32;
        let mut j = 1usize;
        while j < m {
            q *= w - lsp[j - 1];
            p *= w - lsp[j];
            j += 2;
        }
        if j == m {
            q *= w - lsp[j - 1];
            p *= p * (4.0 - w * w);
            q *= q;
        } else {
            p *= p * (2.0 - w);
            q *= q * (2.0 + w);
        }
        let denom = (p + q).max(0.0).sqrt();
        let qv = if denom > 0.0 {
            ((amp / denom - ampoffset) * 0.11512925).exp()
        } else {
            0.0
        };
        while i < n && map[i].min(ln - 1) == k {
            target[i] *= qv;
            i += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_residue(
    br: &mut Bits,
    codebooks: &[Codebook],
    r: &Residue,
    rtype: u16,
    ch: usize,
    n: usize,
    buffers: &mut [Vec<f32>],
    chan_of: &[Option<usize>],
    do_not_decode: &[bool],
) -> bool {
    let classwords = codebooks[r.classbook].dimensions;
    if classwords == 0 {
        return false;
    }
    let actual_size = if rtype == 2 { n * 2 } else { n };
    let limit_begin = (r.begin as usize).min(actual_size);
    let limit_end = (r.end as usize).min(actual_size);
    let n_read = limit_end.saturating_sub(limit_begin);
    let part_size = r.part_size as usize;
    if part_size == 0 {
        return false;
    }
    let part_read = n_read / part_size;

    let mut part_classdata = vec![vec![0usize; part_read]; ch];

    for j in 0..ch {
        if !do_not_decode[j] {
            if let Some(a) = chan_of[j] {
                for v in buffers[a][..n].iter_mut() {
                    *v = 0.0;
                }
            }
        }
    }

    if rtype == 2 && ch != 1 {
        let mut any = false;
        for j in 0..ch {
            if !do_not_decode[j] {
                any = true;
                break;
            }
        }
        if !any {
            return true;
        }
        for pass in 0..8 {
            let mut pcount = 0usize;
            let mut class_set = 0usize;
            while pcount < part_read {
                let z = r.begin as usize + pcount * part_size;
                let mut c_inter = z % ch;
                let mut p_inter = z / ch;
                if pass == 0 {
                    let q = decode(br, &codebooks[r.classbook]);
                    if q < 0 {
                        return true;
                    }
                    part_classdata[0][class_set] = q as usize;
                }
                for i in 0..classwords {
                    if pcount >= part_read {
                        break;
                    }
                    let z = r.begin as usize + pcount * part_size;
                    let q = part_classdata[0][class_set];
                    let cl = r.classdata[q][i] as usize;
                    let b = r.residue_books[cl][pass];
                    if b >= 0 {
                        let book = &codebooks[b as usize];
                        if !codebook_decode_deinterleave_repeat(
                            br,
                            book,
                            buffers,
                            chan_of,
                            ch,
                            &mut c_inter,
                            &mut p_inter,
                            n,
                            part_size,
                        ) {
                            return false;
                        }
                    } else {
                        let z2 = z + part_size;
                        c_inter = z2 % ch;
                        p_inter = z2 / ch;
                    }
                    pcount += 1;
                }
                class_set += 1;
            }
        }
        return true;
    }

    for pass in 0..8 {
        let mut pcount = 0usize;
        let mut class_set = 0usize;
        while pcount < part_read {
            if pass == 0 {
                for j in 0..ch {
                    if !do_not_decode[j] {
                        let q = decode(br, &codebooks[r.classbook]);
                        if q < 0 {
                            return true;
                        }
                        part_classdata[j][class_set] = q as usize;
                    }
                }
            }
            for i in 0..classwords {
                if pcount >= part_read {
                    break;
                }
                for j in 0..ch {
                    if !do_not_decode[j] {
                        let q = part_classdata[j][class_set];
                        let cl = r.classdata[q][i] as usize;
                        let b = r.residue_books[cl][pass];
                        if b >= 0 {
                            let book = &codebooks[b as usize];
                            let offset = r.begin as usize + pcount * part_size;
                            let Some(actual) = chan_of[j] else { continue };
                            if rtype == 0 {
                                let step = part_size / book.dimensions;
                                for k in 0..step {
                                    if offset + k >= buffers[actual].len() {
                                        break;
                                    }
                                    let len = (part_size as isize - offset as isize - k as isize)
                                        .max(0) as usize;
                                    if !codebook_decode_step(
                                        br,
                                        book,
                                        &mut buffers[actual][offset + k..],
                                        len,
                                        step,
                                    ) {
                                        return true;
                                    }
                                }
                            } else {
                                let mut k = 0usize;
                                let mut off = offset;
                                while k < part_size && off < buffers[actual].len() {
                                    if !codebook_decode(
                                        br,
                                        book,
                                        &mut buffers[actual][off..],
                                        part_size - k,
                                    ) {
                                        return true;
                                    }
                                    k += book.dimensions;
                                    off += book.dimensions;
                                }
                            }
                        }
                    }
                }
                pcount += 1;
            }
            class_set += 1;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------

/// Identification-header fields (libvorbis `vorbis_info` subset), as
/// packed by `_vorbis_pack_info` in `third_party/vorbis/src/info.c`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct IdHeader {
    pub channels: u8,
    pub sample_rate: u32,
    pub bitrate_upper: i32,
    pub bitrate_nominal: i32,
    pub bitrate_lower: i32,
    pub blocksize0: u32,
    pub blocksize1: u32,
}

impl IdHeader {
    /// `_vorbis_pack_info`: type byte 1, "vorbis", version 0, channels,
    /// rate, the three signed bitrates, blocksize logs
    /// (`ilog(blocksize-1)`, 4 bits each), framing bit. Returns `None`
    /// where libvorbis fails with `OV_EFAULT`: blocksize0 below 64 or
    /// blocksize1 below blocksize0.
    pub fn pack(&self) -> Option<Vec<u8>> {
        if self.blocksize0 < 64 || self.blocksize1 < self.blocksize0 {
            return None;
        }
        let mut out = Vec::with_capacity(30);
        out.push(1);
        out.extend_from_slice(b"vorbis");
        out.extend_from_slice(&0u32.to_le_bytes()); // version
        out.push(self.channels);
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&self.bitrate_upper.to_le_bytes());
        out.extend_from_slice(&self.bitrate_nominal.to_le_bytes());
        out.extend_from_slice(&self.bitrate_lower.to_le_bytes());
        let log0 = ilog(self.blocksize0 as i32 - 1) as u8;
        let log1 = ilog(self.blocksize1 as i32 - 1) as u8;
        out.push(log0 | (log1 << 4));
        out.push(1); // framing bit, zero-padded to the byte boundary
        Some(out)
    }
}

pub struct Vorbis {
    pub sample_rate: u32,
    pub channels: usize,
    /// libvorbis `vorbis_info` bitrate fields from the id header (bytes
    /// 16..28, signed LE, in packet order upper/nominal/lower; 0 = unset).
    pub bitrate_upper: i32,
    pub bitrate_nominal: i32,
    pub bitrate_lower: i32,
    pub comment: crate::comment::VorbisComment,
    blocksize: [usize; 2],
    codebooks: Vec<Codebook>,
    floor_config: Vec<Floor>,
    residue_types: Vec<u16>,
    residue_config: Vec<Residue>,
    mapping: Vec<Mapping>,
    mode_config: Vec<Mode>,

    channel_buffers: Vec<Vec<f32>>,
    previous_window: Vec<Vec<f32>>,
    final_y: Vec<Vec<i32>>,
    floor0_data: Vec<Option<(Vec<f32>, f32)>>,
    previous_length: usize,
    first_decode: bool,
    discard_samples_deferred: usize,
    samples_output: u64,

    // libvorbis' granule-position tracking (block.c, vorbis_synthesis_blockin).
    granulepos: i64,
    sequence: i64,
    sample_count: i64,
    previous_block: usize,
    current_block: usize,
    packetno: u32,
    current_packetno: u32,

    window: [Vec<f32>; 2],
    mdct: [Option<Mdct>; 2],
    longest_floorlist: usize,
}

// ---------------------------------------------------------------------------
// C struct sizes for stb's setup-memory accounting
// ---------------------------------------------------------------------------

/// `sizeof` of a C struct laid out from its fields' `(size, align)`
/// pairs, with the usual padding/alignment rules: each field starts at
/// the next offset aligned to its alignment, and the struct size is
/// rounded up to the largest field alignment. Sizes are parametric in
/// the host pointer size (the only platform-dependent field kind here:
/// `int`/`float`/`short` are 4/4/2 in both ILP32 and LP64), so the
/// results track the C build this port mirrors. On LP64 they reproduce
/// stb_vorbis.c's `sizeof` exactly (pinned by a unit test against the
/// compiled C values: Codebook 2120, Floor 1596, Residue 32, Mapping
/// 48, stb_vorbis 1904).
fn c_layout(fields: &[(usize, usize)]) -> usize {
    let (mut off, mut align) = (0usize, 1usize);
    for &(sz, al) in fields {
        align = align.max(al);
        off = off.div_ceil(al) * al + sz;
    }
    off.div_ceil(align) * align
}

fn c_ptr() -> (usize, usize) {
    let p = std::mem::size_of::<usize>();
    (p, p)
}

/// `sizeof(Codebook)` (stb_vorbis.c): two ints, the codeword-lengths
/// pointer, two floats, four flag bytes, lookup_values, two pointers,
/// the `int16 fast_huffman[1 << STB_VORBIS_FAST_HUFFMAN_LENGTH]` table
/// (the default `STB_VORBIS_FAST_HUFFMAN_SHORT`), then the sorted-table
/// pointers and count.
fn codebook_c_size() -> usize {
    let ptr = c_ptr();
    c_layout(&[
        (4, 4),
        (4, 4),
        ptr,
        (4, 4),
        (4, 4),
        (1, 1),
        (1, 1),
        (1, 1),
        (1, 1),
        (4, 4),
        ptr,
        ptr,
        (2 * FAST_HUFFMAN_TABLE_SIZE, 2),
        ptr,
        ptr,
        (4, 4),
    ])
}

/// `sizeof(Floor)` (the union): Floor1 dominates Floor0.
fn floor_c_size() -> usize {
    let floor0 = c_layout(&[(1, 1), (2, 2), (2, 2), (1, 1), (1, 1), (1, 1), (16, 1)]);
    let floor1 = c_layout(&[
        (1, 1),
        (32, 1),
        (16, 1),
        (16, 1),
        (16, 1),
        (2 * 16 * 8, 2),
        (2 * (31 * 8 + 2), 2),
        (31 * 8 + 2, 1),
        (2 * (31 * 8 + 2), 1),
        (1, 1),
        (1, 1),
        (4, 4),
    ]);
    // Union alignment is the larger member alignment (Floor1's int).
    floor0.max(floor1).div_ceil(4) * 4
}

/// `sizeof(Residue)`: three u32s, two bytes, two pointers.
fn residue_c_size() -> usize {
    let ptr = c_ptr();
    c_layout(&[(4, 4), (4, 4), (4, 4), (1, 1), (1, 1), ptr, ptr])
}

/// `sizeof(Mapping)`: coupling count, channel pointer, submap count
/// and the fixed submap_floor/submap_residue[15] arrays.
fn mapping_c_size() -> usize {
    let ptr = c_ptr();
    c_layout(&[(2, 2), ptr, (1, 1), (15, 1), (15, 1)])
}

/// `sizeof(struct stb_vorbis)` with stb's default feature set (stdio,
/// pushdata and pull APIs all compiled in, the deferred-floor path):
/// the state `vorbis_alloc` allocates with `setup_malloc` at open.
fn stb_vorbis_c_size() -> usize {
    let ptr = c_ptr();
    let p = std::mem::size_of::<usize>();
    let i32f = (4, 4);
    let u16_64 = (2 * 64, 2);
    let ptr16 = (p * 16, p);
    let mode64 = (c_layout(&[(1, 1), (1, 1), (2, 2), (2, 2)]) * 64, 2);
    let probed = (c_layout(&[i32f, i32f, i32f]), 4);
    let alloc = (c_layout(&[ptr, i32f]), p);
    let crcscan4 = (c_layout(&[i32f, i32f, i32f, i32f, i32f]) * 4, 4);
    c_layout(&[
        i32f, i32f, i32f, i32f, i32f, // rate, channels, setup/temp mem fields
        ptr, i32f, ptr, // vendor, comment count/list
        ptr, i32f, i32f, // FILE*, f_start, close_on_free
        ptr, ptr, ptr, i32f, (1, 1), i32f, // stream span, len, push_mode, first audio
        probed, probed, // p_first, p_last
        alloc, i32f, i32f, // alloc buffer descriptor, offsets
        i32f, i32f, // eof, error
        (8, 4), i32f, i32f, i32f, ptr, i32f, u16_64, ptr, i32f, u16_64, ptr, i32f,
        ptr, i32f, mode64, i32f, // header info (blocksize..mode_config, total)
        ptr16, ptr16, ptr16, i32f, ptr16, // channel buffers, outputs, prev window, finalY
        i32f, i32f, // current_loc(+valid)
        (p * 6, p), (2 * p, p), (2 * p, p), // A/B/C, window, bit_reverse
        i32f, i32f, i32f, (255, 1), (1, 1), (1, 1), (1, 1), i32f, i32f, i32f, i32f,
        i32f, i32f, i32f, i32f, i32f, i32f, i32f, // page/packet streaming state
        i32f, crcscan4, i32f, i32f, // page_crc_tests, scan, channel buffer span
    ])
}

impl Vorbis {
    pub fn new() -> Self {
        Self {
            sample_rate: 0,
            channels: 0,
            bitrate_upper: 0,
            bitrate_nominal: 0,
            bitrate_lower: 0,
            comment: crate::comment::VorbisComment::new(),
            blocksize: [0, 0],
            codebooks: Vec::new(),
            floor_config: Vec::new(),
            residue_types: Vec::new(),
            residue_config: Vec::new(),
            mapping: Vec::new(),
            mode_config: Vec::new(),
            channel_buffers: Vec::new(),
            previous_window: Vec::new(),
            final_y: Vec::new(),
            floor0_data: Vec::new(),
            previous_length: 0,
            first_decode: true,
            discard_samples_deferred: 0,
            samples_output: 0,
            granulepos: -1,
            sequence: -1,
            sample_count: -1,
            previous_block: 0,
            current_block: 0,
            packetno: 0,
            current_packetno: 0,
            window: [Vec::new(), Vec::new()],
            mdct: [None, None],
            longest_floorlist: 0,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The parsed id-header fields (`_vorbis_pack_info`'s input), for
    /// re-packing the identification packet.
    pub fn id_header(&self) -> IdHeader {
        IdHeader {
            channels: self.channels as u8,
            sample_rate: self.sample_rate,
            bitrate_upper: self.bitrate_upper,
            bitrate_nominal: self.bitrate_nominal,
            bitrate_lower: self.bitrate_lower,
            blocksize0: self.blocksize[0] as u32,
            blocksize1: self.blocksize[1] as u32,
        }
    }

    /// stb `stb_vorbis_get_info`'s `max_frame_size`: `blocksize_1 >> 1`
    /// (0 before the id header sets the block sizes).
    pub fn max_frame_size(&self) -> usize {
        self.blocksize[1] >> 1
    }

    /// stb `stb_vorbis_get_info`'s `temp_memory_required`, the one memory
    /// field stb computes as a pure formula from the setup data:
    /// `max(blocksize_1 * sizeof(float) / 2, channels * (sizeof(void*) +
    /// max_part_read * sizeof(uint8*)))`, where `max_part_read` is the
    /// largest clamped residue read length divided by its part size.
    /// Pointer sizes are the host's, as in the C build. stb's other two
    /// `get_info` memory fields, `setup_memory_required` and
    /// `setup_temp_memory_required`, are ported below: they are pure
    /// sums/maxima over stb's setup allocation calls, with each size
    /// rounded up to 8 (`setup_malloc`) and the C struct sizes taken
    /// from the field layouts above.
    pub fn temp_memory_required(&self) -> usize {
        let bs1 = self.blocksize[1];
        let actual = bs1 / 2;
        let mut max_part_read = 0usize;
        for r in &self.residue_config {
            if r.part_size == 0 {
                continue;
            }
            let begin = (r.begin as usize).min(actual);
            let end = (r.end as usize).min(actual);
            let n_read = end.saturating_sub(begin);
            max_part_read = max_part_read.max(n_read / r.part_size as usize);
        }
        let ptr = std::mem::size_of::<usize>();
        let classify_mem = self.channels * (ptr + max_part_read * ptr);
        let imdct_mem = bs1 * std::mem::size_of::<f32>() / 2;
        classify_mem.max(imdct_mem)
    }

    /// stb `stb_vorbis_get_info`'s `setup_memory_required`: the sum of
    /// every `setup_malloc` size during setup (each rounded up to a
    /// multiple of 8), in stb's accounting order: the comment strings,
    /// the codebook array and per-book tables (codeword lengths and
    /// codes for dense books, only the sorted-lengths slice for sparse
    /// ones, plus the sorted tables and multiplicands when present),
    /// the floor/residue/mapping arrays and their per-entry allocations,
    /// the per-channel decode buffers, both blocksizes' MDCT/window/
    /// bit-reversal tables, and finally the `stb_vorbis` state struct
    /// itself (`vorbis_alloc`). Meaningful once the setup header has
    /// been parsed, as with stb's `get_info` after a successful open.
    /// The sum saturates instead of wrapping the C `unsigned int`:
    /// valid streams stay far below either limit.
    pub fn setup_memory_required(&self) -> usize {
        let ptr = std::mem::size_of::<usize>();
        let mut total = 0usize;
        let mut add = |sz: usize| total = total.saturating_add(sz.div_ceil(8) * 8);
        // Comment header: vendor and entries are NUL-terminated copies.
        add(self.comment.vendor.len() + 1);
        if !self.comment.comments.is_empty() {
            add(ptr * self.comment.comments.len());
            for c in &self.comment.comments {
                add(c.len() + 1);
            }
        }
        // Codebooks.
        add(codebook_c_size() * self.codebooks.len());
        for c in &self.codebooks {
            if c.sparse {
                if c.sorted_entries > 0 {
                    add(c.sorted_entries);
                }
            } else {
                add(c.entries);
                add(4 * c.entries); // codewords (u32)
            }
            if c.sorted_entries > 0 {
                add(4 * (c.sorted_entries + 1)); // sorted_codewords
                add(4 * (c.sorted_entries + 1)); // sorted_values
            }
            add(4 * c.multiplicands.len()); // codetype == float
        }
        // Floors.
        add(floor_c_size() * self.floor_config.len());
        // Residues: books array, classdata pointer array, one row per
        // classbook entry.
        add(residue_c_size() * self.residue_config.len());
        for r in &self.residue_config {
            add(16 * r.residue_books.len()); // short[8] per classification
            let entries = self
                .codebooks
                .get(r.classbook)
                .map_or(0, |b| b.entries);
            add(ptr * entries);
            for row in &r.classdata {
                add(row.len());
            }
        }
        // Mappings: array plus one channel block per mapping.
        add(mapping_c_size() * self.mapping.len());
        for _ in &self.mapping {
            add(3 * self.channels); // MappingChannel is 3 bytes
        }
        // Per-channel decode buffers (deferred-floor build).
        for _ in 0..self.channels {
            add(4 * self.blocksize[1]);
            add(4 * (self.blocksize[1] / 2));
            add(2 * self.longest_floorlist);
        }
        // init_blocksize for both blocksizes: A, B, C, window, bit_reverse.
        for &n in &self.blocksize {
            add(4 * (n / 2));
            add(4 * (n / 2));
            add(4 * (n / 4));
            add(4 * (n / 2));
            add(2 * (n / 8));
        }
        // vorbis_alloc: the stb_vorbis state struct itself.
        add(stb_vorbis_c_size());
        total
    }

    /// stb `get_info`'s `setup_temp_memory_required`: the largest
    /// temporary allocation stb's setup accounting records, over two
    /// `setup_temp_malloc` sites in `start_decoder`'s codebook loop:
    /// a sparse book converted to dense records its `entries` count
    /// (unrounded), and a book left sparse records
    /// `entries + (sizeof(u32) + sizeof(u32)) * sorted_entries`.
    /// 0 when no codebook takes either branch.
    pub fn setup_temp_memory_required(&self) -> usize {
        let mut required = 0usize;
        for c in &self.codebooks {
            if c.raw_sparse && c.raw_total >= (c.entries >> 2) {
                required = required.max(c.entries);
            }
            if c.sparse {
                required = required.max(
                    c.entries
                        .saturating_add(8usize.saturating_mul(c.sorted_entries)),
                );
            }
        }
        required
    }

    pub fn read_id_header(&mut self, p: &[u8]) -> Result<()> {
        // stb start_decoder: a first packet of exactly 64 bytes beginning
        // "fishead\0" is an Ogg skeleton header, refined to
        // VORBIS_ogg_skeleton_not_supported instead of invalid_first_page.
        if p.len() == 64 && p.starts_with(b"fishead\0") {
            return Err(StbError::OggSkeletonNotSupported);
        }
        // stb start_decoder: id-packet failures are VORBIS_invalid_first_page,
        // except channels > STB_VORBIS_MAX_CHANNELS (16) and blocksize
        // range errors (VORBIS_invalid_setup, handled below).
        if p.len() < 30 || p[0] != 1 || !vorbis_validate(&p[1..]) {
            return Err(StbError::InvalidFirstPage);
        }
        let version = u32::from_le_bytes(p[7..11].try_into().unwrap());
        if version != 0 {
            return Err(StbError::InvalidFirstPage);
        }
        let channels = p[11] as usize;
        if channels == 0 {
            return Err(StbError::InvalidFirstPage);
        }
        if channels > 16 {
            return Err(StbError::TooManyChannels);
        }
        let rate = u32::from_le_bytes(p[12..16].try_into().unwrap());
        if rate == 0 {
            return Err(StbError::InvalidFirstPage);
        }
        // libvorbis `_vorbis_unpack_info`: bitrate fields are signed, packet
        // order upper / nominal / lower, no range validation (0 = unset).
        let bitrate_upper = i32::from_le_bytes(p[16..20].try_into().unwrap());
        let bitrate_nominal = i32::from_le_bytes(p[20..24].try_into().unwrap());
        let bitrate_lower = i32::from_le_bytes(p[24..28].try_into().unwrap());
        let x = p[28];
        let log0 = x & 15;
        let log1 = x >> 4;
        if !(6..=13).contains(&log0) || !(6..=13).contains(&log1) || log0 > log1 {
            return Err(StbError::InvalidSetup);
        }
        if p[29] & 1 == 0 {
            return Err(StbError::InvalidFirstPage);
        }
        self.channels = channels;
        self.sample_rate = rate;
        self.bitrate_upper = bitrate_upper;
        self.bitrate_nominal = bitrate_nominal;
        self.bitrate_lower = bitrate_lower;
        self.blocksize = [1usize << log0, 1usize << log1];
        Ok(())
    }

    pub fn read_comment_header(&mut self, p: &[u8]) -> Result<()> {
        // stb: comment-packet failures are VORBIS_invalid_setup.
        if p.len() < 7 || p[0] != 3 || !vorbis_validate(&p[1..]) {
            return Err(StbError::InvalidSetup);
        }
        // libvorbis `_vorbis_unpack_comment`, kept (not just framing-checked)
        // so callers can query vendor/tags as `vorbis_comment_query` does.
        self.comment = crate::comment::parse(p).map_err(|_| StbError::InvalidSetup)?;
        Ok(())
    }

    pub fn read_setup_header(&mut self, p: &[u8]) -> Result<()> {
        // stb: setup-packet failures are VORBIS_invalid_setup.
        if p.len() < 7 || p[0] != 5 || !vorbis_validate(&p[1..]) {
            return Err(StbError::InvalidSetup);
        }
        let mut br = Bits::new(&p[7..]);
        self.parse_setup(&mut br)?;
        self.init_buffers();
        Ok(())
    }

    fn parse_setup(&mut self, br: &mut Bits) -> Result<()> {
        // codebooks
        let codebook_count = br.get_bits(8) as usize + 1;
        if codebook_count > 256 {
            return Err(StbError::InvalidSetup);
        }
        self.codebooks = Vec::with_capacity(codebook_count);
        for _ in 0..codebook_count {
            let c = self.parse_codebook(br)?;
            self.codebooks.push(c);
        }

        // time domain transfers (unused)
        let x = br.get_bits(6) + 1;
        for _ in 0..x {
            if br.get_bits(16) != 0 {
                return Err(StbError::InvalidSetup);
            }
        }

        // floors
        let floor_count = br.get_bits(6) as usize + 1;
        for _ in 0..floor_count {
            let t = br.get_bits(16);
            if t > 1 {
                return Err(StbError::InvalidSetup);
            }
            if t == 0 {
                let g = self.parse_floor0(br)?;
                self.floor_config.push(Floor::Floor0(g));
            } else {
                let g = self.parse_floor1(br)?;
                if g.values > self.longest_floorlist {
                    self.longest_floorlist = g.values;
                }
                self.floor_config.push(Floor::Floor1(g));
            }
        }

        // residues
        let residue_count = br.get_bits(6) as usize + 1;
        for _ in 0..residue_count {
            let t = br.get_bits(16);
            if t > 2 {
                return Err(StbError::InvalidSetup);
            }
            self.residue_types.push(t as u16);
            let begin = br.get_bits(24);
            let end = br.get_bits(24);
            if end < begin {
                return Err(StbError::InvalidSetup);
            }
            let part_size = br.get_bits(24) + 1;
            let classifications = br.get_bits(6) + 1;
            let classbook = br.get_bits(8) as usize;
            if classbook >= self.codebooks.len() {
                return Err(StbError::InvalidSetup);
            }
            let mut cascade = vec![0u8; classifications as usize];
            for c in cascade.iter_mut() {
                let low = br.get_bits(3) as u8;
                let high = if br.get_bits(1) == 1 {
                    br.get_bits(5) as u8
                } else {
                    0
                };
                *c = high * 8 + low;
            }
            let mut residue_books = vec![[-1i16; 8]; classifications as usize];
            for (j, cascade_j) in cascade.iter().enumerate() {
                for k in 0..8 {
                    if cascade_j & (1 << k) != 0 {
                        let b = br.get_bits(8) as i16;
                        if b as usize >= self.codebooks.len() {
                            return Err(StbError::InvalidSetup);
                        }
                        residue_books[j][k] = b;
                    }
                }
            }
            let classwords = self.codebooks[classbook].dimensions;
            let entries = self.codebooks[classbook].entries;
            if entries.checked_mul(classwords).map_or(true, |v| v > (1 << 24)) {
                return Err(StbError::InvalidSetup);
            }
            let mut classdata = Vec::with_capacity(entries);
            for j in 0..entries {
                let mut tmp = j;
                let mut row = vec![0u8; classwords];
                for k in (0..classwords).rev() {
                    row[k] = (tmp % classifications as usize) as u8;
                    tmp /= classifications as usize;
                }
                classdata.push(row);
            }
            self.residue_config.push(Residue {
                begin,
                end,
                part_size,
                classbook,
                classdata,
                residue_books,
            });
        }

        // mappings
        let mapping_count = br.get_bits(6) as usize + 1;
        for _ in 0..mapping_count {
            let mapping_type = br.get_bits(16);
            if mapping_type != 0 {
                return Err(StbError::InvalidSetup);
            }
            let mut chan = vec![MappingChannel::default(); self.channels];
            let submaps = if br.get_bits(1) == 1 {
                br.get_bits(4) as usize + 1
            } else {
                1
            };
            let coupling_steps = if br.get_bits(1) == 1 {
                let cs = br.get_bits(8) as usize + 1;
                if cs > self.channels {
                    return Err(StbError::InvalidSetup);
                }
                for k in 0..cs {
                    let mag = br.get_bits(ilog(self.channels as i32 - 1));
                    let ang = br.get_bits(ilog(self.channels as i32 - 1));
                    if mag as usize >= self.channels
                        || ang as usize >= self.channels
                        || mag == ang
                    {
                        return Err(StbError::InvalidSetup);
                    }
                    chan[k].magnitude = mag as u8;
                    chan[k].angle = ang as u8;
                }
                cs
            } else {
                0
            };
            if br.get_bits(2) != 0 {
                return Err(StbError::InvalidSetup);
            }
            if submaps > 1 {
                for c in chan.iter_mut() {
                    c.mux = br.get_bits(4) as u8;
                    if c.mux as usize >= submaps {
                        return Err(StbError::InvalidSetup);
                    }
                }
            } else {
                for c in chan.iter_mut() {
                    c.mux = 0;
                }
            }
            let mut submap_floor = vec![0u8; submaps];
            let mut submap_residue = vec![0u8; submaps];
            for j in 0..submaps {
                br.get_bits(8);
                submap_floor[j] = br.get_bits(8) as u8;
                submap_residue[j] = br.get_bits(8) as u8;
                if submap_floor[j] as usize >= self.floor_config.len()
                    || submap_residue[j] as usize >= self.residue_config.len()
                {
                    return Err(StbError::InvalidSetup);
                }
            }
            self.mapping.push(Mapping {
                coupling_steps,
                chan,
                submaps,
                submap_floor,
                submap_residue,
            });
        }

        // modes
        let mode_count = br.get_bits(6) as usize + 1;
        for _ in 0..mode_count {
            let blockflag = br.get_bits(1) == 1;
            let windowtype = br.get_bits(16);
            let transformtype = br.get_bits(16);
            let mapping = br.get_bits(8) as usize;
            if windowtype != 0 || transformtype != 0 || mapping >= self.mapping.len() {
                return Err(StbError::InvalidSetup);
            }
            self.mode_config.push(Mode { blockflag, mapping });
        }

        Ok(())
    }

    fn parse_codebook(&self, br: &mut Bits) -> Result<Codebook> {
        let mut c = Codebook::default();
        if br.get_bits(8) != 0x42 || br.get_bits(8) != 0x43 || br.get_bits(8) != 0x56 {
            return Err(StbError::InvalidSetup);
        }
        let x = br.get_bits(8);
        c.dimensions = ((br.get_bits(8) << 8) + x) as usize;
        let x = br.get_bits(8);
        let y = br.get_bits(8);
        c.entries = ((br.get_bits(8) << 16) + (y << 8) + x) as usize;
        let ordered = br.get_bits(1) == 1;
        c.raw_ordered = ordered;
        c.sparse = if ordered {
            false
        } else {
            br.get_bits(1) == 1
        };
        if c.dimensions == 0 && c.entries != 0 {
            return Err(StbError::InvalidSetup);
        }
        if c.entries > (1 << 24) {
            return Err(StbError::InvalidSetup);
        }

        c.raw_sparse = c.sparse;
        let mut lengths = vec![0u8; c.entries];
        let mut total = 0usize;
        if ordered {
            let mut current_entry = 0usize;
            let mut current_length = br.get_bits(5) + 1;
            while current_entry < c.entries {
                let limit = c.entries - current_entry;
                let n = br.get_bits(ilog(limit as i32)) as usize;
                if current_length >= 32 {
                    return Err(StbError::InvalidSetup);
                }
                if current_entry + n > c.entries {
                    return Err(StbError::InvalidSetup);
                }
                for l in lengths[current_entry..current_entry + n].iter_mut() {
                    *l = current_length as u8;
                }
                current_entry += n;
                current_length += 1;
            }
        } else {
            for j in 0..c.entries {
                let present = if c.sparse { br.get_bits(1) == 1 } else { true };
                if present {
                    lengths[j] = br.get_bits(5) as u8 + 1;
                    total += 1;
                    if lengths[j] == 32 {
                        return Err(StbError::InvalidSetup);
                    }
                } else {
                    lengths[j] = NO_CODE;
                }
            }
        }

        c.raw_total = total;
        if c.sparse && total >= c.entries >> 2 {
            c.codeword_lengths = lengths.clone();
            c.sparse = false;
        }
        if !c.sparse {
            c.codeword_lengths = lengths.clone();
        }
        c.raw_lengths = lengths
            .iter()
            .map(|&l| if l == NO_CODE { 0 } else { l })
            .collect();

        let sorted_count = if c.sparse {
            total
        } else {
            lengths
                .iter()
                .filter(|&&l| l > 10 && l != NO_CODE)
                .count()
        };
        c.sorted_entries = sorted_count;

        let mut values: Vec<u32> = Vec::new();
        if !c.sparse {
            c.codewords = vec![0u32; c.entries];
        } else if c.sorted_entries > 0 {
            c.codeword_lengths = vec![0u8; c.sorted_entries];
            c.codewords = vec![0u32; c.sorted_entries];
            values = vec![0u32; c.sorted_entries];
        }

        let entries = c.entries;
        if !compute_codewords(&mut c, &lengths, entries, &mut values) {
            return Err(StbError::InvalidSetup);
        }

        if c.sorted_entries > 0 {
            c.sorted_codewords = vec![0u32; c.sorted_entries + 1];
            c.sorted_values = vec![0i32; c.sorted_entries];
            compute_sorted_huffman(&mut c, &lengths, &values);
        }

        if c.sparse {
            c.codewords = Vec::new();
        }

        compute_accelerated_huffman(&mut c);

        c.lookup_type = br.get_bits(4) as u8;
        c.raw_lookup_type = c.lookup_type;
        if c.lookup_type > 2 {
            return Err(StbError::InvalidSetup);
        }
        if c.lookup_type > 0 {
            c.q_min_bits = br.get_bits(32);
            c.minimum_value = float32_unpack(c.q_min_bits);
            c.q_delta_bits = br.get_bits(32);
            c.delta_value = float32_unpack(c.q_delta_bits);
            c.value_bits = br.get_bits(4) as u8 + 1;
            c.sequence_p = br.get_bits(1) == 1;
            if c.lookup_type == 1 {
                let v = lookup1_values(c.entries as i32, c.dimensions as i32);
                if v < 0 {
                    return Err(StbError::InvalidSetup);
                }
                c.lookup_values = v as u32;
            } else {
                c.lookup_values = (c.entries as u64)
                    .checked_mul(c.dimensions as u64)
                    .filter(|&v| v <= u32::MAX as u64)
                    .ok_or(StbError::InvalidSetup)? as u32;
            }
            if c.lookup_values == 0 {
                return Err(StbError::InvalidSetup);
            }
            // Bound the multiplicand table so a malformed header cannot ask
            // for gigabytes of memory.
            if c.lookup_values > (1 << 24) {
                return Err(StbError::InvalidSetup);
            }
            let mut mults = vec![0u16; c.lookup_values as usize];
            for m in mults.iter_mut() {
                *m = br.get_bits(c.value_bits as i32) as u16;
            }
            c.quantlist = mults.iter().map(|&m| m as u32).collect();

            if c.lookup_type == 1 {
                let sparse = c.sparse;
                let mut last = 0.0f32;
                let len = if sparse { c.sorted_entries } else { c.entries };
                if len.checked_mul(c.dimensions).map_or(true, |v| v > (1 << 24)) {
                    return Err(StbError::InvalidSetup);
                }
                if !(sparse && c.sorted_entries == 0) {
                    c.multiplicands = vec![0.0f32; len * c.dimensions];
                    for j in 0..len {
                        let z = if sparse { c.sorted_values[j] as u32 } else { j as u32 };
                        let mut div = 1u32;
                        for k in 0..c.dimensions {
                            let off = ((z / div) % c.lookup_values) as usize;
                            let val = mults[off] as f32 * c.delta_value + c.minimum_value + last;
                            c.multiplicands[j * c.dimensions + k] = val;
                            if c.sequence_p {
                                last = val;
                            }
                            if k + 1 < c.dimensions {
                                if div > u32::MAX / c.lookup_values {
                                    return Err(StbError::InvalidSetup);
                                }
                                div *= c.lookup_values;
                            }
                        }
                    }
                    c.lookup_type = 2;
                }
            } else {
                let mut last = 0.0f32;
                c.multiplicands = vec![0.0f32; c.lookup_values as usize];
                for j in 0..c.lookup_values as usize {
                    let val = mults[j] as f32 * c.delta_value + c.minimum_value + last;
                    c.multiplicands[j] = val;
                    if c.sequence_p {
                        last = val;
                    }
                }
            }
        }

        Ok(c)
    }

    fn parse_floor0(&self, br: &mut Bits) -> Result<Floor0> {
        let order = br.get_bits(8) as usize;
        let rate = br.get_bits(16);
        let bark_map_size = br.get_bits(16) as usize;
        let amplitude_bits = br.get_bits(6) as u8;
        let amplitude_offset = br.get_bits(8) as u8;
        let number_of_books = br.get_bits(4) as usize + 1;
        if order == 0 || rate == 0 || bark_map_size == 0 || amplitude_bits == 0
            || amplitude_bits > 24
        {
            return Err(StbError::InvalidSetup);
        }
        let mut book_list = vec![0u8; number_of_books];
        for b in book_list.iter_mut() {
            *b = br.get_bits(8) as u8;
            let book = &self.codebooks[*b as usize];
            // floor 0 needs a vector codebook with a value mapping
            if book.lookup_type == 0 || book.dimensions == 0 {
                return Err(StbError::InvalidSetup);
            }
        }
        let mut linearmap = [Vec::new(), Vec::new()];
        for w in 0..2 {
            linearmap[w] = bark_map(rate, bark_map_size, self.blocksize[w] / 2);
        }
        Ok(Floor0 {
            order,
            rate,
            bark_map_size,
            amplitude_bits,
            amplitude_offset,
            book_list,
            linearmap,
        })
    }

    fn parse_floor1(&self, br: &mut Bits) -> Result<Floor1> {
        let partitions = br.get_bits(5) as usize;
        let mut partition_class_list = vec![0u8; partitions];
        let mut max_class: i32 = -1;
        for p in partition_class_list.iter_mut() {
            let c = br.get_bits(4) as u8;
            *p = c;
            if c as i32 > max_class {
                max_class = c as i32;
            }
        }
        let nclass = if max_class >= 0 { max_class as usize + 1 } else { 0 };
        let mut class_dimensions = vec![0u8; nclass];
        let mut class_subclasses = vec![0u8; nclass];
        let mut class_masterbooks = vec![0u8; nclass];
        let mut subclass_books = vec![[-1i16; 8]; nclass];
        for j in 0..nclass {
            class_dimensions[j] = br.get_bits(3) as u8 + 1;
            class_subclasses[j] = br.get_bits(2) as u8;
            if class_subclasses[j] != 0 {
                class_masterbooks[j] = br.get_bits(8) as u8;
                if class_masterbooks[j] as usize >= self.codebooks.len() {
                    return Err(StbError::InvalidSetup);
                }
            }
            for k in 0..(1usize << class_subclasses[j]) {
                let b = br.get_bits(8) as i32 - 1;
                subclass_books[j][k] = b as i16;
                if b >= self.codebooks.len() as i32 {
                    return Err(StbError::InvalidSetup);
                }
            }
        }
        let floor1_multiplier = br.get_bits(2) as u8 + 1;
        let rangebits = br.get_bits(4) as u8;
        let mut xlist = vec![0u16; 31 * 8 + 2];
        xlist[0] = 0;
        xlist[1] = 1 << rangebits;
        let mut values = 2usize;
        for j in 0..partitions {
            let c = partition_class_list[j] as usize;
            for _ in 0..class_dimensions[c] {
                if values >= xlist.len() {
                    return Err(StbError::InvalidSetup);
                }
                xlist[values] = br.get_bits(rangebits as i32) as u16;
                values += 1;
            }
        }
        let mut order: Vec<(u16, u16)> = (0..values).map(|j| (xlist[j], j as u16)).collect();
        order.sort_by_key(|&(x, _)| x);
        for j in 0..values.saturating_sub(1) {
            if order[j].0 == order[j + 1].0 {
                return Err(StbError::InvalidSetup);
            }
        }
        let mut sorted_order = vec![0u8; values];
        for j in 0..values {
            sorted_order[j] = order[j].1 as u8;
        }
        let mut neigh = vec![[0u8; 2]; values];
        for j in 2..values {
            let (low, hi) = neighbors(&xlist, j);
            neigh[j] = [low as u8, hi as u8];
        }

        Ok(Floor1 {
            partitions,
            partition_class_list,
            class_dimensions,
            class_subclasses,
            class_masterbooks,
            subclass_books,
            xlist,
            sorted_order,
            neighbors: neigh,
            floor1_multiplier,
            values,
        })
    }

    fn init_buffers(&mut self) {
        let bs1 = self.blocksize[1];
        self.channel_buffers = vec![vec![0.0f32; bs1]; self.channels];
        self.previous_window = vec![vec![0.0f32; bs1 / 2]; self.channels];
        let fl = self.longest_floorlist.max(2);
        self.final_y = vec![vec![0i32; fl]; self.channels];
        self.floor0_data = vec![None; self.channels];
        self.window = [compute_window(self.blocksize[0]), compute_window(self.blocksize[1])];
        self.mdct = [Some(Mdct::new(self.blocksize[0])), Some(Mdct::new(self.blocksize[1]))];
        self.previous_length = 0;
        self.granulepos = -1;
        self.sequence = -1;
        self.sample_count = -1;
        self.previous_block = 0;
        self.current_block = 0;
        // The three header packets were the first packets of the logical stream.
        self.packetno = 3;
    }

    fn get_window(&self, len: usize) -> Option<&[f32]> {
        let doubled = len << 1;
        if doubled == self.blocksize[0] {
            Some(&self.window[0])
        } else if doubled == self.blocksize[1] {
            Some(&self.window[1])
        } else {
            None
        }
    }

    fn decode_initial(&mut self, br: &mut Bits) -> Option<(usize, usize, usize, usize, usize, usize)> {
        if br.get_bits(1) != 0 {
            return None;
        }
        let i = br.get_bits(ilog(self.mode_config.len() as i32 - 1)) as usize;
        if i >= self.mode_config.len() {
            return None;
        }
        let m = self.mode_config[i];
        let (n, prev, next) = if m.blockflag {
            (self.blocksize[1], br.get_bits(1), br.get_bits(1))
        } else {
            (self.blocksize[0], 0, 0)
        };
        let window_center = n >> 1;
        let (left_start, left_end) = if m.blockflag && prev == 0 {
            ((n - self.blocksize[0]) >> 2, (n + self.blocksize[0]) >> 2)
        } else {
            (0, window_center)
        };
        let (right_start, right_end) = if m.blockflag && next == 0 {
            ((n * 3 - self.blocksize[0]) >> 2, (n * 3 + self.blocksize[0]) >> 2)
        } else {
            (window_center, n)
        };
        Some((i, n, left_start, left_end, right_start, right_end))
    }

    /// A packet hole from the Ogg layer: libogg counts it as a packet, so the
    /// next decoded packet is out of sequence and its granule count restarts.
    pub fn hole(&mut self) {
        self.packetno = self.packetno.wrapping_add(1);
    }

    /// stb_vorbis_flush_pushdata's decoder reset: parsed setup (codebooks,
    /// floors, modes) is kept; window/sample state is dropped so the next
    /// packet starts a fresh overlap (its `finish_frame` produces 0, as
    /// `previous_length == 0`) and granulepos/sequence re-establish from the
    /// next page. `first_decode` goes false, per stb.
    pub fn reset_stream(&mut self) {
        self.previous_length = 0;
        self.first_decode = false;
        self.discard_samples_deferred = 0;
        self.samples_output = 0;
        self.granulepos = -1;
        self.sequence = -1;
        self.sample_count = -1;
    }

    /// Decodes one audio packet. Returns `(len, left, right)` for
    /// `finish_frame`, or `None` for a packet that produced no frame.
    pub fn decode_audio_packet(&mut self, packet: &[u8]) -> Option<(usize, usize, usize)> {
        // libogg counts every packet it hands out, including the ones the
        // Vorbis decoder rejects.
        self.current_packetno = self.packetno;
        self.packetno = self.packetno.wrapping_add(1);
        let mut br = Bits::new(packet);
        let (mode, n, left_start, left_end, right_start, right_end) =
            self.decode_initial(&mut br)?;
        let (len, left) = self.decode_packet_rest(
            &mut br,
            mode,
            n,
            left_start,
            left_end,
            right_start,
            right_end,
        )?;
        Some((len, left, right_start))
    }

    #[allow(clippy::too_many_arguments)]
    fn decode_packet_rest(
        &mut self,
        br: &mut Bits,
        mode: usize,
        n: usize,
        mut left_start: usize,
        _left_end: usize,
        right_start: usize,
        right_end: usize,
    ) -> Option<(usize, usize)> {
        let n2 = n >> 1;
        let blockflag = self.mode_config[mode].blockflag;
        self.current_block = blockflag as usize;
        let map = self.mapping[self.mode_config[mode].mapping].clone();

        let mut zero_channel = vec![false; self.channels];
        let mut really_zero_channel = vec![false; self.channels];

        // FLOORS
        {
            let channels = self.channels;
            let Vorbis {
                floor_config,
                floor0_data,
                codebooks,
                final_y,
                ..
            } = self;
            for i in 0..channels {
                let s = map.chan[i].mux as usize;
                let floor_idx = map.submap_floor[s] as usize;
                match &floor_config[floor_idx] {
                    Floor::Floor0(g) => {
                        let r = decode_floor0(br, g, codebooks, n2);
                        if r.is_none() {
                            zero_channel[i] = true;
                        }
                        floor0_data[i] = r;
                    }
                    Floor::Floor1(g) => {
                        if br.get_bits(1) != 0 {
                            let range_list = [256i32, 128, 86, 64];
                            let range = range_list[g.floor1_multiplier as usize - 1];
                            let mut offset = 2usize;
                            let values = g.values;
                            let partitions = g.partitions;
                            let fy = &mut final_y[i];
                            fy[0] = br.get_bits(ilog(range) - 1) as i32;
                            fy[1] = br.get_bits(ilog(range) - 1) as i32;
                            for j in 0..partitions {
                                let pclass = g.partition_class_list[j] as usize;
                                let cdim = g.class_dimensions[pclass];
                                let cbits = g.class_subclasses[pclass];
                                let csub = (1i32 << cbits) - 1;
                                let mut cval = 0i32;
                                if cbits != 0 {
                                    cval = decode(br, &codebooks[g.class_masterbooks[pclass] as usize]);
                                }
                                for _k in 0..cdim {
                                    let book = g.subclass_books[pclass][(cval & csub) as usize];
                                    cval >>= cbits;
                                    if book >= 0 {
                                        let temp = decode(br, &codebooks[book as usize]);
                                        if offset < fy.len() {
                                            fy[offset] = temp;
                                        }
                                        offset += 1;
                                    } else {
                                        if offset < fy.len() {
                                            fy[offset] = 0;
                                        }
                                        offset += 1;
                                    }
                                }
                            }
                            if br.valid_bits == -1 {
                                zero_channel[i] = true;
                                continue;
                            }
                            let mut step2 = vec![false; values];
                            step2[0] = true;
                            step2[1] = true;
                            for j in 2..values {
                                let low = g.neighbors[j][0] as usize;
                                let high = g.neighbors[j][1] as usize;
                                let pred = predict_point(
                                    g.xlist[j] as i32,
                                    g.xlist[low] as i32,
                                    g.xlist[high] as i32,
                                    fy[low],
                                    fy[high],
                                );
                                let val = fy[j];
                                let highroom = range - pred;
                                let lowroom = pred;
                                let room = if highroom < lowroom {
                                    highroom * 2
                                } else {
                                    lowroom * 2
                                };
                                if val != 0 {
                                    step2[low] = true;
                                    step2[high] = true;
                                    step2[j] = true;
                                    if val >= room {
                                        if highroom > lowroom {
                                            fy[j] = val - lowroom + pred;
                                        } else {
                                            fy[j] = pred - val + highroom - 1;
                                        }
                                    } else if val & 1 != 0 {
                                        fy[j] = pred - ((val + 1) >> 1);
                                    } else {
                                        fy[j] = pred + (val >> 1);
                                    }
                                } else {
                                    step2[j] = false;
                                    fy[j] = pred;
                                }
                            }
                            for j in 0..values {
                                if !step2[j] {
                                    fy[j] = -1;
                                }
                            }
                        } else {
                            zero_channel[i] = true;
                        }
                    }
                }
            }
        }

        really_zero_channel.copy_from_slice(&zero_channel);
        for i in 0..map.coupling_steps {
            let mag = map.chan[i].magnitude as usize;
            let ang = map.chan[i].angle as usize;
            if !zero_channel[mag] || !zero_channel[ang] {
                zero_channel[mag] = false;
                zero_channel[ang] = false;
            }
        }

        // RESIDUE DECODE
        {
            let Vorbis {
                codebooks,
                residue_types,
                residue_config,
                channel_buffers,
                ..
            } = self;
            for i in 0..map.submaps {
                let mut chan_of = vec![None; self_channels(channel_buffers)];
                let mut do_not = vec![false; self_channels(channel_buffers)];
                let mut ch = 0usize;
                for j in 0..self_channels(channel_buffers) {
                    if map.chan[j].mux as usize == i {
                        if zero_channel[j] {
                            do_not[ch] = true;
                            chan_of[ch] = None;
                        } else {
                            do_not[ch] = false;
                            chan_of[ch] = Some(j);
                        }
                        ch += 1;
                    }
                }
                let rn = map.submap_residue[i] as usize;
                decode_residue(
                    br,
                    codebooks,
                    &residue_config[rn],
                    residue_types[rn],
                    ch,
                    n2,
                    channel_buffers,
                    &chan_of,
                    &do_not,
                );
            }
        }

        // INVERSE COUPLING
        for i in (0..map.coupling_steps).rev() {
            let mag = map.chan[i].magnitude as usize;
            let ang = map.chan[i].angle as usize;
            for j in 0..n2 {
                let m = self.channel_buffers[mag][j];
                let a = self.channel_buffers[ang][j];
                let (m2, a2) = if m > 0.0 {
                    if a > 0.0 {
                        (m, m - a)
                    } else {
                        (m + a, m)
                    }
                } else if a > 0.0 {
                    (m, m + a)
                } else {
                    (m - a, m)
                };
                self.channel_buffers[mag][j] = m2;
                self.channel_buffers[ang][j] = a2;
            }
        }

        // finish the floors
        for i in 0..self.channels {
            if really_zero_channel[i] {
                for v in self.channel_buffers[i][..n2].iter_mut() {
                    *v = 0.0;
                }
                continue;
            }
            let s = map.chan[i].mux as usize;
            let floor_idx = map.submap_floor[s] as usize;
            let Vorbis {
                floor_config,
                final_y,
                floor0_data,
                channel_buffers,
                ..
            } = self;
            match &floor_config[floor_idx] {
                Floor::Floor1(g) => do_floor(g, &final_y[i], &mut channel_buffers[i], n2),
                Floor::Floor0(g) => match &floor0_data[i] {
                    Some((lsp, amp)) => apply_floor0(
                        &mut channel_buffers[i],
                        &g.linearmap[if blockflag { 1 } else { 0 }],
                        g.bark_map_size,
                        lsp,
                        *amp,
                        g.amplitude_offset as f32,
                        n2,
                    ),
                    None => {
                        for v in channel_buffers[i][..n2].iter_mut() {
                            *v = 0.0;
                        }
                    }
                },
            }
        }

        // INVERSE MDCT
        let b = if blockflag { 1 } else { 0 };
        if let Some(mdct) = &self.mdct[b] {
            for i in 0..self.channels {
                mdct.inverse(&mut self.channel_buffers[i]);
            }
        }

        if self.first_decode {
            self.discard_samples_deferred = n - right_end;
            self.first_decode = false;
        } else if self.discard_samples_deferred != 0 {
            if self.discard_samples_deferred >= right_start - left_start {
                self.discard_samples_deferred -= right_start - left_start;
                left_start = right_start;
            } else {
                left_start += self.discard_samples_deferred;
                self.discard_samples_deferred = 0;
            }
        }

        Some((right_end, left_start))
    }

    /// Overlap-adds the current frame with the previous one and returns the
    /// number of finished samples starting at `left`.
    ///
    /// `granule` is the page granule position of the packet (`u64::MAX` when
    /// it carried none) and `eos` is the end-of-stream flag of its packet.
    /// The granule bookkeeping is libvorbis' `vorbis_synthesis_blockin`: the
    /// count is lost after a packet hole and recovered from the next page
    /// granule, which then trims the start (or the end, at EOS) of a frame.
    pub fn finish_frame(
        &mut self,
        len: usize,
        left: usize,
        right: usize,
        granule: u64,
        eos: bool,
    ) -> (usize, usize) {
        if self.previous_length > 0 {
            let n = self.previous_length;
            if let Some(w) = self.get_window(n) {
                let w = w.to_vec();
                for i in 0..self.channels {
                    let pw = &self.previous_window[i];
                    for j in 0..n {
                        if left + j < self.channel_buffers[i].len()
                            && j < pw.len()
                            && n - 1 - j < w.len()
                        {
                            self.channel_buffers[i][left + j] = self.channel_buffers[i][left + j]
                                * w[j]
                                + pw[j] * w[n - 1 - j];
                        }
                    }
                }
            }
        }

        let prev = self.previous_length;
        self.previous_length = len.saturating_sub(right);
        if std::env::var_os("LYNX_TRACE").is_some() {
            eprintln!(
                "finish_frame pktno={} granule={} eos={} len={len} left={left} right={right} prev={prev} new_prev={}",
                self.current_packetno, granule, eos, self.previous_length
            );
        }
        let copy = self.previous_length.min(self.previous_window.first().map_or(0, |v| v.len()));
        for i in 0..self.channels {
            for j in 0..copy {
                self.previous_window[i][j] = self.channel_buffers[i][right + j];
            }
        }

        // libvorbis emits exactly one frame advance per block after the
        // first (short/long transitions included), where stb's overlap
        // returns a shorter range. Keep libvorbis' count so a malformed
        // stream that resets the granule count has the same length.
        let advance =
            (self.blocksize[self.previous_block] / 4 + self.blocksize[self.current_block] / 4) as i64;
        let limit = self
            .channel_buffers
            .first()
            .map_or(0, |b| b.len().saturating_sub(left));
        let produced = if prev == 0 {
            0
        } else {
            (advance as usize).min(limit) as i64
        };
        let mut trim_start = 0i64;
        let mut trim_end = 0i64;

        // libvorbis block.c: sequence tracking, then granule position.
        let seq = self.current_packetno as i64;
        if self.sequence == -1 || self.sequence + 1 != seq {
            self.granulepos = -1;
            self.sample_count = -1;
        }
        self.sequence = seq;

        if self.sample_count == -1 {
            self.sample_count = 0;
        } else {
            self.sample_count += advance;
        }

        let packet_granule = if granule == u64::MAX { -1 } else { granule as i64 };
        if self.granulepos == -1 {
            if packet_granule != -1 {
                self.granulepos = packet_granule;
                if self.sample_count > self.granulepos {
                    let extra = (self.sample_count - packet_granule).max(0);
                    if eos {
                        trim_end = extra.min(produced);
                    } else {
                        trim_start = extra.min(produced);
                    }
                }
            }
        } else {
            self.granulepos += advance;
            if packet_granule != -1 && self.granulepos != packet_granule {
                if self.granulepos > packet_granule && eos {
                    trim_end = (self.granulepos - packet_granule).min(produced);
                }
                self.granulepos = packet_granule;
            }
        }
        if std::env::var_os("LYNX_TRACE").is_some() {
            eprintln!(
                "  seq={seq} advance={advance} sample_count={} granulepos={} pkt_granule={packet_granule} produced={produced} trim_start={trim_start} trim_end={trim_end}",
                self.sample_count, self.granulepos
            );
        }
        self.previous_block = self.current_block;

        let left = left + trim_start as usize;
        if prev == 0 {
            return (left, 0);
        }

        let produced = (produced - trim_start - trim_end).max(0) as usize;
        self.samples_output += produced as u64;
        (left, produced)
    }

    /// Copies `count` finished samples starting at `left` into per-channel
    /// output vectors.
    pub fn read_samples(&self, left: usize, count: usize, out: &mut [Vec<f32>]) {
        for c in 0..self.channels {
            if let Some(dst) = out.get_mut(c) {
                dst.extend_from_slice(&self.channel_buffers[c][left..left + count]);
            }
        }
    }
}

fn self_channels(buffers: &[Vec<f32>]) -> usize {
    buffers.len()
}

impl Default for Vorbis {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_codebook() -> Codebook {
        let mut c = Codebook {
            dimensions: 1,
            entries: 2,
            codeword_lengths: vec![1, 1],
            codewords: vec![0, 1],
            lookup_type: 2,
            lookup_values: 2,
            multiplicands: vec![1.0, 2.0],
            ..Default::default()
        };
        compute_accelerated_huffman(&mut c);
        c
    }

    fn floor0() -> Floor0 {
        Floor0 {
            order: 2,
            rate: 22050,
            bark_map_size: 8,
            amplitude_bits: 4,
            amplitude_offset: 20,
            book_list: vec![0],
            linearmap: [bark_map(22050, 8, 32), bark_map(22050, 8, 64)],
        }
    }

    #[test]
    fn bark_map_is_monotonic_and_in_range() {
        let map = bark_map(44100, 32, 1024);
        assert_eq!(map.len(), 1024);
        for w in map.windows(2) {
            assert!(w[0] <= w[1]);
        }
        assert!(map.iter().all(|&v| v < 32));
    }

    #[test]
    fn temp_memory_required_matches_stb_formula() {
        // stb start_decoder: max(imdct_mem, classify_mem) with
        // imdct_mem = blocksize_1 * sizeof(float) / 2 and
        // classify_mem = channels * (sizeof(void*) + max_part_read *
        // sizeof(uint8*)); part_read uses begin/end clamped to
        // blocksize_1/2. Pointer size is the host's.
        let ptr = std::mem::size_of::<usize>();
        let residue = |begin, end, part_size| Residue {
            begin,
            end,
            part_size,
            classbook: 0,
            classdata: Vec::new(),
            residue_books: Vec::new(),
        };

        // IMDCT branch dominates: bs1=1024 -> 2048; classify would be
        // 1 * (ptr + 16*ptr).
        let mut v = Vorbis::new();
        v.channels = 1;
        v.blocksize = [512, 1024];
        v.residue_config = vec![residue(0, 512, 32)];
        assert_eq!(v.temp_memory_required(), 2048);

        // Classify branch dominates: bs1=64 -> imdct 128; channels=2,
        // part_read = 32/1 = 32 -> 2 * (ptr + 32*ptr).
        let mut v = Vorbis::new();
        v.channels = 2;
        v.blocksize = [32, 64];
        v.residue_config = vec![residue(0, 32, 1)];
        assert_eq!(v.temp_memory_required(), 2 * (ptr + 32 * ptr));

        // Clamping: begin/end past bs1/2 clamp; the wider residue wins.
        let mut v = Vorbis::new();
        v.channels = 1;
        v.blocksize = [512, 1024];
        v.residue_config = vec![residue(600, 2000, 1), residue(400, 900, 10)];
        // part_reads: 0 and (512-400)/10 = 11 -> classify = ptr + 11*ptr.
        assert_eq!(v.temp_memory_required(), 2048);
        v.blocksize = [16, 32];
        // imdct = 64; clamped reads: (16-16)/1=0, (16-16)/10=0 -> ptr.
        assert_eq!(v.temp_memory_required(), 64.max(ptr));

        // No residues: max_part_read = 0.
        let mut v = Vorbis::new();
        v.channels = 3;
        v.blocksize = [8, 16];
        assert_eq!(v.temp_memory_required(), 32.max(3 * ptr));
    }

    #[test]
    fn c_struct_sizes_match_c_oracle_on_lp64() {
        // sizeof values printed by compiling stb_vorbis.c itself on
        // LP64 (gcc, x86_64): the layout helper must reproduce them.
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(codebook_c_size(), 2120);
            assert_eq!(floor_c_size(), 1596);
            assert_eq!(residue_c_size(), 32);
            assert_eq!(mapping_c_size(), 48);
            assert_eq!(stb_vorbis_c_size(), 1904);
        }
        // Each size is a multiple of its struct alignment (the Floor
        // union's alignment is 4, the rest carry a pointer on LP64).
        assert_eq!(codebook_c_size() % 8, 0);
        assert_eq!(floor_c_size() % 4, 0);
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(residue_c_size() % 8, 0);
            assert_eq!(mapping_c_size() % 8, 0);
            assert_eq!(stb_vorbis_c_size() % 8, 0);
        }
    }

    #[test]
    fn setup_temp_memory_required_matches_stb_codebook_branches() {
        // stb start_decoder codebook loop: a sparse book converted to
        // dense (present >= entries/4) records `entries`; a book left
        // sparse records `entries + 8 * sorted_entries`. Both are
        // unrounded maxima over the books.
        let book = |entries, sorted, sparse, raw_sparse, raw_total| Codebook {
            entries,
            sorted_entries: sorted,
            sparse,
            raw_sparse,
            raw_total,
            ..Default::default()
        };
        let mut v = Vorbis::new();
        // Dense from the start: neither branch.
        v.codebooks = vec![book(100, 0, false, false, 0)];
        assert_eq!(v.setup_temp_memory_required(), 0);
        // Sparse, few present (10 < 25): left sparse -> 100 + 8*10.
        v.codebooks = vec![book(100, 10, true, true, 10)];
        assert_eq!(v.setup_temp_memory_required(), 180);
        // Sparse, dense enough (25 >= 25): converted -> entries.
        v.codebooks = vec![book(100, 0, false, true, 25)];
        assert_eq!(v.setup_temp_memory_required(), 100);
        // The maximum across books wins.
        v.codebooks.push(book(50, 40, true, true, 1));
        assert_eq!(v.setup_temp_memory_required(), 370);
    }

    #[test]
    fn setup_memory_required_rounds_each_allocation_to_8() {
        // setup_malloc rounds every request up to a multiple of 8
        // before adding it. With no setup parsed, the only terms are
        // the (empty) vendor's 1 byte and the stb_vorbis state struct
        // from vorbis_alloc.
        let v = Vorbis::new();
        assert_eq!(v.setup_memory_required(), 8 + stb_vorbis_c_size());
        // Vendor "ab" (3 bytes -> 8) and one 1-byte comment
        // (list pointer 8/4 + entry 2 -> 8): +16 over the empty case
        // beyond the vendor term already counted.
        let mut v = Vorbis::new();
        v.comment.vendor = b"ab".to_vec();
        v.comment.comments = vec![b"x".to_vec()];
        let ptr = std::mem::size_of::<usize>();
        let want = 8 + (ptr.div_ceil(8) * 8) + 8 + stb_vorbis_c_size();
        assert_eq!(v.setup_memory_required(), want);
    }

    #[test]
    fn codebook_reads_low_bits_first() {
        let books = [simple_codebook()];
        let mut br = Bits::new(&[0x2f]);
        assert_eq!(br.get_bits(4), 15);
        let mut out = [0.0f32];
        assert!(codebook_decode(&mut br, &books[0], &mut out, 1));
        eprintln!("first out {:?} acc {} vb {}", out, br.acc, br.valid_bits);
        assert_eq!(out[0], 1.0);
    }

    #[test]
    fn floor0_decodes_amplitude_and_lsp() {
        let books = [simple_codebook()];
        let g = floor0();
        // amplitude=15 (4 bits), book number 0 (1 bit, ilog(1)==1),
        // then codewords 0 and 1 (one bit each).
        let packet = [0x4f];
        let mut br = Bits::new(&packet);
        let (lsp, amp) = decode_floor0(&mut br, &g, &books, 32).expect("floor 0");
        assert_eq!(amp, 20.0);
        assert_eq!(lsp, vec![1.0, 3.0]);
    }

    #[test]
    fn floor0_zero_amplitude_is_unused() {
        let books = [simple_codebook()];
        let g = floor0();
        // amplitude=0
        let packet = [0x00];
        let mut br = Bits::new(&packet);
        assert!(decode_floor0(&mut br, &g, &books, 32).is_none());
    }

    /// A minimal, valid Vorbis identification header.
    fn id_header(channels: u8, rate: u32) -> Vec<u8> {
        let mut p = vec![1];
        p.extend_from_slice(b"vorbis");
        p.extend_from_slice(&0u32.to_le_bytes()); // version
        p.push(channels);
        p.extend_from_slice(&rate.to_le_bytes());
        p.extend_from_slice(&[0; 12]); // bitrate upper / nominal / lower
        p.push(0x66); // blocksize: 64 / 64
        p.push(1); // framing
        p
    }

    #[test]
    fn id_header_rejects_zero_channels() {
        assert!(Vorbis::new().read_id_header(&id_header(1, 44100)).is_ok());
        assert!(Vorbis::new().read_id_header(&id_header(0, 44100)).is_err());
        // The Vorbis header itself allows up to 255 channels; the wrapper's
        // mono/stereo limit is enforced at the stream level, and > 16 is
        // rejected here (stb_vorbis' CHANNELS limit).
        assert!(Vorbis::new().read_id_header(&id_header(17, 44100)).is_err());
        assert!(Vorbis::new().read_id_header(&id_header(2, 0)).is_err());
    }

    #[test]
    fn id_header_bitrates_are_signed_le_upper_nominal_lower() {
        // libvorbis `_vorbis_unpack_info` order, distinct values pin the
        // field order; negatives/i32 extremes pin the signed cast.
        let mut p = id_header(2, 44100);
        p[16..20].copy_from_slice(&(-1i32).to_le_bytes()); // upper
        p[20..24].copy_from_slice(&77_333i32.to_le_bytes()); // nominal
        p[24..28].copy_from_slice(&i32::MIN.to_le_bytes()); // lower
        let mut v = Vorbis::new();
        v.read_id_header(&p).unwrap();
        assert_eq!(v.bitrate_upper, -1);
        assert_eq!(v.bitrate_nominal, 77_333);
        assert_eq!(v.bitrate_lower, i32::MIN);
        // unset (all zero) stays zero, as in the fixtures
        let mut v = Vorbis::new();
        v.read_id_header(&id_header(1, 44100)).unwrap();
        assert_eq!((v.bitrate_upper, v.bitrate_nominal, v.bitrate_lower), (0, 0, 0));
    }

    #[test]
    fn pack_id_header_matches_libvorbis_layout() {
        // Hand-derived from _vorbis_pack_info: 1, "vorbis", version,
        // channels, rate, bitrates (signed LE, upper/nominal/lower),
        // blocksize byte (ilog(511)=9 | ilog(1023)=10<<4), framing.
        let h = IdHeader {
            channels: 2,
            sample_rate: 44100,
            bitrate_upper: -1,
            bitrate_nominal: 77_333,
            bitrate_lower: i32::MIN,
            blocksize0: 512,
            blocksize1: 1024,
        };
        let mut want = vec![1u8];
        want.extend_from_slice(b"vorbis");
        want.extend_from_slice(&0u32.to_le_bytes());
        want.push(2);
        want.extend_from_slice(&44100u32.to_le_bytes());
        want.extend_from_slice(&(-1i32).to_le_bytes());
        want.extend_from_slice(&77_333i32.to_le_bytes());
        want.extend_from_slice(&i32::MIN.to_le_bytes());
        want.push(0xa9); // log0=9, log1=10
        want.push(1);
        assert_eq!(h.pack().unwrap(), want);

        // Round trip through the parser.
        let mut v = Vorbis::new();
        v.read_id_header(&h.pack().unwrap()).unwrap();
        assert_eq!(v.id_header(), h);
    }

    fn raw_codebook(
        dimensions: usize,
        lengths: &[u8],
        lookup_type: u8,
    ) -> Codebook {
        Codebook {
            dimensions,
            entries: lengths.len(),
            raw_lengths: lengths.to_vec(),
            raw_lookup_type: lookup_type,
            ..Default::default()
        }
    }

    #[test]
    fn bit_writer_inverts_bit_reader() {
        let mut w = BitWriter::default();
        let cases: [(u32, u32); 8] = [
            (0x564342, 24),
            (5, 5),
            (31, 5),
            (0xdeadbeef, 32),
            (1, 1),
            (0, 7),
            (3, 2),
            (0xffff, 16),
        ];
        for &(v, b) in &cases {
            w.write(v, b);
        }
        let (bytes, total) = w.finish();
        assert_eq!(total, 92);
        let mut br = Bits::new(&bytes);
        for &(v, b) in &cases {
            assert_eq!(br.get_bits(b as i32), v, "bits={b}");
        }
    }

    #[test]
    fn pack_codebook_round_trips_through_parse() {
        let parse_pack = |c: &Codebook| {
            let (bytes, _bits) = pack_codebook(c).expect("packs");
            Vorbis::new().parse_codebook(&mut Bits::new(&bytes)).expect("parses")
        };

        // Ordered lengths, no mapping.
        let c = raw_codebook(2, &[1, 2, 3, 3], 0);
        let back = parse_pack(&c);
        assert_eq!(back.raw_lengths, c.raw_lengths);
        assert_eq!((back.dimensions, back.entries), (2, 4));
        assert_eq!(back.raw_lookup_type, 0);

        // Unordered, no unused entries.
        let c = raw_codebook(1, &[2, 1, 3, 3], 0);
        let back = parse_pack(&c);
        assert_eq!(back.raw_lengths, c.raw_lengths);

        // Unordered with unused entries (sparse tag in the stream).
        let c = raw_codebook(1, &[0, 1, 2, 2], 0);
        let back = parse_pack(&c);
        assert_eq!(back.raw_lengths, c.raw_lengths);

        // Map type 1: quantvals = lookup1_values(8, 2) = 2.
        let mut c = raw_codebook(2, &[3; 8], 1);
        c.q_min_bits = 0x1234_5678;
        c.q_delta_bits = 0x0fed_cba9;
        c.value_bits = 4;
        c.sequence_p = true;
        c.quantlist = vec![5, 9];
        let back = parse_pack(&c);
        assert_eq!(back.raw_lengths, c.raw_lengths);
        assert_eq!(back.raw_lookup_type, 1);
        assert_eq!((back.q_min_bits, back.q_delta_bits), (c.q_min_bits, c.q_delta_bits));
        assert_eq!((back.value_bits, back.sequence_p), (4, true));
        assert_eq!(back.quantlist, c.quantlist);

        // Map type 2: quantvals = entries * dim = 4.
        let mut c = raw_codebook(2, &[1, 1], 2);
        c.q_min_bits = 0x8000_0001;
        c.q_delta_bits = 0x7fff_ffff;
        c.value_bits = 3;
        c.quantlist = vec![0, 7, 3, 5];
        let back = parse_pack(&c);
        assert_eq!(back.raw_lookup_type, 2);
        assert_eq!(back.quantlist, c.quantlist);

        // C returns -1: unknown map type, mapped book without quantlist.
        assert!(pack_codebook(&raw_codebook(1, &[1], 3)).is_none());
        let mut c = raw_codebook(1, &[1], 1);
        c.value_bits = 4;
        assert!(pack_codebook(&c).is_none());
    }

    #[test]
    fn pack_codebooks_reproduces_fixture_setup_bits() {
        // Oracle: the fixtures' setup packets (encoded by libvorbis).
        // Packing every parsed codebook back must reproduce the setup
        // packet's codebook section bit for bit (the bytes after it are
        // the times/floors/residues/maps/modes sections).
        for fixture in [
            include_bytes!("../tests/data/tone.ogg").as_slice(),
            include_bytes!("../tests/data/mono.ogg").as_slice(),
        ] {
            let mut reader = crate::ogg::PageReader::new(fixture);
            let first = reader.next_page().unwrap();
            let mut stream = crate::ogg::StreamState::new(first.serial);
            stream.pagein(&first);
            let mut v = Vorbis::new();
            let setup = loop {
                match stream.packetout() {
                    Some(crate::ogg::Packet::Data(p, _)) => {
                        if p.first() == Some(&1) {
                            v.read_id_header(&p).unwrap();
                        } else if p.first() == Some(&5) {
                            break p;
                        }
                    }
                    Some(crate::ogg::Packet::Hole) => panic!("hole in headers"),
                    None => {
                        let p = reader.next_page().unwrap();
                        stream.pagein(&p);
                    }
                }
            };
            v.read_setup_header(&setup).unwrap();
            assert!(!v.codebooks.is_empty());

            let mut w = BitWriter::default();
            for c in &v.codebooks {
                pack_codebook_into(c, &mut w).expect("fixture codebook packs");
            }
            let (bytes, bits) = w.finish();
            // setup[7] is the codebook count byte (written by parse_setup,
            // not by vorbis_staticbook_pack); the codebook section starts at 8.
            let want = &setup[8..];
            assert!(want.len() >= bytes.len(), "packed codebooks overrun setup packet");
            for (i, &b) in bytes.iter().enumerate() {
                if i + 1 == bytes.len() && bits % 8 != 0 {
                    let mask = (1u8 << (bits % 8)) - 1;
                    assert_eq!(b & mask, want[i] & mask, "byte {i}");
                } else {
                    assert_eq!(b, want[i], "byte {i}");
                }
            }
        }
    }

    #[test]
    fn pack_floor1_reproduces_fixture_setup_bits() {
        // Oracle: the fixtures' setup packets (encoded by libvorbis).
        // Packing every parsed floor-1 configuration back must reproduce
        // the floor section bit for bit.
        for fixture in [
            include_bytes!("../tests/data/tone.ogg").as_slice(),
            include_bytes!("../tests/data/mono.ogg").as_slice(),
        ] {
            let mut reader = crate::ogg::PageReader::new(fixture);
            let first = reader.next_page().unwrap();
            let mut stream = crate::ogg::StreamState::new(first.serial);
            stream.pagein(&first);
            let mut id = Vec::new();
            let setup = loop {
                match stream.packetout() {
                    Some(crate::ogg::Packet::Data(p, _)) => {
                        if p.first() == Some(&1) {
                            id = p;
                        } else if p.first() == Some(&5) {
                            break p;
                        }
                    }
                    Some(crate::ogg::Packet::Hole) => panic!("hole in headers"),
                    None => {
                        let p = reader.next_page().unwrap();
                        stream.pagein(&p);
                    }
                }
            };
            let mut v = Vorbis::new();
            v.read_id_header(&id).unwrap();
            v.read_setup_header(&setup).unwrap();

            // Walk the oracle setup packet to the floor section.
            let mut br = Bits::new(&setup[7..]);
            let codebook_count = br.get_bits(8) as usize + 1;
            for _ in 0..codebook_count {
                v.parse_codebook(&mut br).unwrap();
            }
            let x = br.get_bits(6) + 1; // time domain transfers
            for _ in 0..x {
                br.get_bits(16);
            }
            let floor_count = br.get_bits(6);
            assert_eq!(floor_count as usize + 1, v.floor_config.len());

            let mut w = BitWriter::default();
            for f in &v.floor_config {
                match f {
                    Floor::Floor1(g) => {
                        w.write(1, 16);
                        pack_floor1_into(g, &mut w);
                    }
                    Floor::Floor0(_) => panic!("fixture has floor 0"),
                }
            }
            let (bytes, bits) = w.finish();
            let mut packed = Bits::new(&bytes);
            for i in 0..bits {
                assert_eq!(packed.get_bits(1), br.get_bits(1), "bit {i}");
            }
        }
    }

    #[test]
    fn pack_residue_reproduces_fixture_setup_bits() {
        // Oracle: the fixtures' setup packets (encoded by libvorbis).
        // Packing every parsed residue configuration back must reproduce
        // the residue section bit for bit.
        for fixture in [
            include_bytes!("../tests/data/tone.ogg").as_slice(),
            include_bytes!("../tests/data/mono.ogg").as_slice(),
        ] {
            let mut reader = crate::ogg::PageReader::new(fixture);
            let first = reader.next_page().unwrap();
            let mut stream = crate::ogg::StreamState::new(first.serial);
            stream.pagein(&first);
            let mut id = Vec::new();
            let setup = loop {
                match stream.packetout() {
                    Some(crate::ogg::Packet::Data(p, _)) => {
                        if p.first() == Some(&1) {
                            id = p;
                        } else if p.first() == Some(&5) {
                            break p;
                        }
                    }
                    Some(crate::ogg::Packet::Hole) => panic!("hole in headers"),
                    None => {
                        let p = reader.next_page().unwrap();
                        stream.pagein(&p);
                    }
                }
            };
            let mut v = Vorbis::new();
            v.read_id_header(&id).unwrap();
            v.read_setup_header(&setup).unwrap();

            // Walk the oracle setup packet to the residue section.
            let mut br = Bits::new(&setup[7..]);
            let codebook_count = br.get_bits(8) as usize + 1;
            for _ in 0..codebook_count {
                v.parse_codebook(&mut br).unwrap();
            }
            let x = br.get_bits(6) + 1; // time domain transfers
            for _ in 0..x {
                br.get_bits(16);
            }
            let floor_count = br.get_bits(6) as usize + 1;
            for _ in 0..floor_count {
                assert_eq!(br.get_bits(16), 1, "fixture has floor 0");
                v.parse_floor1(&mut br).unwrap();
            }
            let residue_count = br.get_bits(6) as usize + 1;
            assert_eq!(residue_count, v.residue_config.len());

            for r in &v.residue_config {
                let t = br.get_bits(16);
                assert!(t <= 2);
                let mut w = BitWriter::default();
                pack_residue_into(r, &mut w);
                let (bytes, bits) = w.finish();
                let mut packed = Bits::new(&bytes);
                for i in 0..bits {
                    assert_eq!(packed.get_bits(1), br.get_bits(1), "bit {i}");
                }
            }
        }
    }

    #[test]
    fn pack_mapping_reproduces_fixture_setup_bits() {
        // Oracle: the fixtures' setup packets (encoded by libvorbis).
        // Packing every parsed mapping back must reproduce the mapping
        // section bit for bit.
        for fixture in [
            include_bytes!("../tests/data/tone.ogg").as_slice(),
            include_bytes!("../tests/data/mono.ogg").as_slice(),
        ] {
            let mut reader = crate::ogg::PageReader::new(fixture);
            let first = reader.next_page().unwrap();
            let mut stream = crate::ogg::StreamState::new(first.serial);
            stream.pagein(&first);
            let mut id = Vec::new();
            let setup = loop {
                match stream.packetout() {
                    Some(crate::ogg::Packet::Data(p, _)) => {
                        if p.first() == Some(&1) {
                            id = p;
                        } else if p.first() == Some(&5) {
                            break p;
                        }
                    }
                    Some(crate::ogg::Packet::Hole) => panic!("hole in headers"),
                    None => {
                        let p = reader.next_page().unwrap();
                        stream.pagein(&p);
                    }
                }
            };
            let mut v = Vorbis::new();
            v.read_id_header(&id).unwrap();
            v.read_setup_header(&setup).unwrap();

            // Walk the oracle setup packet to the mapping section.
            let mut br = Bits::new(&setup[7..]);
            let codebook_count = br.get_bits(8) as usize + 1;
            for _ in 0..codebook_count {
                v.parse_codebook(&mut br).unwrap();
            }
            let x = br.get_bits(6) + 1; // time domain transfers
            for _ in 0..x {
                br.get_bits(16);
            }
            let floor_count = br.get_bits(6) as usize + 1;
            for _ in 0..floor_count {
                assert_eq!(br.get_bits(16), 1, "fixture has floor 0");
                v.parse_floor1(&mut br).unwrap();
            }
            let residue_count = br.get_bits(6) as usize + 1;
            for i in 0..residue_count {
                assert!(br.get_bits(16) <= 2);
                let mut rw = BitWriter::default();
                pack_residue_into(&v.residue_config[i], &mut rw);
                let mut left = rw.finish().1;
                while left > 0 {
                    let n = left.min(24);
                    br.get_bits(n as i32);
                    left -= n;
                }
            }
            let mapping_count = br.get_bits(6) as usize + 1;
            assert_eq!(mapping_count, v.mapping.len());

            for m in &v.mapping {
                assert_eq!(br.get_bits(16), 0);
                let mut w = BitWriter::default();
                pack_mapping_into(m, &mut w);
                let (bytes, bits) = w.finish();
                let mut packed = Bits::new(&bytes);
                for i in 0..bits {
                    assert_eq!(packed.get_bits(1), br.get_bits(1), "bit {i}");
                }
            }
        }
    }

    #[test]
    fn pack_setup_reproduces_fixture_packet() {
        // Oracle: the fixtures' setup packets (encoded by libvorbis).
        // Reassembling the whole setup payload from the parsed state must
        // reproduce the packet byte for byte (floor 0 and floor 1).
        for fixture in [
            include_bytes!("../tests/data/tone.ogg").as_slice(),
            include_bytes!("../tests/data/mono.ogg").as_slice(),
            include_bytes!("../tests/data/floor0.ogg").as_slice(),
        ] {
            let mut reader = crate::ogg::PageReader::new(fixture);
            let first = reader.next_page().unwrap();
            let mut stream = crate::ogg::StreamState::new(first.serial);
            stream.pagein(&first);
            let mut id = Vec::new();
            let setup = loop {
                match stream.packetout() {
                    Some(crate::ogg::Packet::Data(p, _)) => {
                        if p.first() == Some(&1) {
                            id = p;
                        } else if p.first() == Some(&5) {
                            break p;
                        }
                    }
                    Some(crate::ogg::Packet::Hole) => panic!("hole in headers"),
                    None => {
                        let p = reader.next_page().unwrap();
                        stream.pagein(&p);
                    }
                }
            };
            let mut v = Vorbis::new();
            v.read_id_header(&id).unwrap();
            v.read_setup_header(&setup).unwrap();

            let mut w = BitWriter::default();
            w.write(v.codebooks.len() as u32 - 1, 8);
            for c in &v.codebooks {
                pack_codebook_into(c, &mut w).expect("fixture codebook packs");
            }
            w.write(0, 6); // time domain transfers
            w.write(0, 16);
            w.write(v.floor_config.len() as u32 - 1, 6);
            for f in &v.floor_config {
                match f {
                    Floor::Floor0(g) => {
                        w.write(0, 16);
                        pack_floor0_into(g, &mut w);
                    }
                    Floor::Floor1(g) => {
                        w.write(1, 16);
                        pack_floor1_into(g, &mut w);
                    }
                }
            }
            w.write(v.residue_config.len() as u32 - 1, 6);
            for (i, r) in v.residue_config.iter().enumerate() {
                w.write(v.residue_types[i] as u32, 16);
                pack_residue_into(r, &mut w);
            }
            w.write(v.mapping.len() as u32 - 1, 6);
            for m in &v.mapping {
                w.write(0, 16); // mapping type
                pack_mapping_into(m, &mut w);
            }
            w.write(v.mode_config.len() as u32 - 1, 6);
            for m in &v.mode_config {
                pack_mode_into(m, &mut w);
            }
            w.write(1, 1); // framing bit
            let (bytes, bits) = w.finish();

            let want = &setup[7..];
            assert_eq!(bytes.len(), want.len(), "setup length");
            for (i, &b) in bytes.iter().enumerate() {
                if i + 1 == bytes.len() && bits % 8 != 0 {
                    let mask = (1u8 << (bits % 8)) - 1;
                    assert_eq!(b & mask, want[i] & mask, "byte {i}");
                } else {
                    assert_eq!(b, want[i], "byte {i}");
                }
            }
        }
    }

    #[test]
    fn pack_id_header_mirrors_ov_efault_preconditions() {
        // _vorbis_pack_info fails when blocksizes[0] < 64 or
        // blocksizes[1] < blocksizes[0].
        let base = IdHeader {
            channels: 1,
            sample_rate: 8000,
            blocksize0: 64,
            blocksize1: 64,
            ..Default::default()
        };
        assert!(base.pack().is_some());
        assert_eq!(IdHeader { blocksize0: 32, ..base }.pack(), None);
        assert_eq!(IdHeader { blocksize1: 32, ..base }.pack(), None);
        assert_eq!(IdHeader { blocksize0: 0, blocksize1: 0, ..base }.pack(), None);
    }

    #[test]
    fn pack_floor0_round_trips_through_parse() {
        let mut v = Vorbis::new();
        v.blocksize = [64, 128];
        v.codebooks = vec![simple_codebook()];
        let g = floor0();

        let mut w = BitWriter::default();
        pack_floor0_into(&g, &mut w);
        let (bytes, bits) = w.finish();
        let mut br = Bits::new(&bytes);
        let back = v.parse_floor0(&mut br).unwrap();

        assert_eq!(back.order, g.order);
        assert_eq!(back.rate, g.rate);
        assert_eq!(back.bark_map_size, g.bark_map_size);
        assert_eq!(back.amplitude_bits, g.amplitude_bits);
        assert_eq!(back.amplitude_offset, g.amplitude_offset);
        assert_eq!(back.book_list, g.book_list);
        // The packed fields are exactly the consumed bits.
        assert_eq!(br.get_bits(1), 0);
        assert_eq!(bits, 8 + 16 + 16 + 6 + 8 + 4 + 8);
    }

    #[test]
    fn floor0_curve_scales_the_target() {
        let g = floor0();
        let mut target = vec![1.0f32; 64];
        apply_floor0(
            &mut target,
            &g.linearmap[1],
            g.bark_map_size,
            &[1.0, 3.0],
            20.0,
            20.0,
            64,
        );
        assert!(target.iter().all(|v| v.is_finite()));
        assert!(target.iter().any(|v| (*v - 1.0).abs() > 1e-3));
        assert!(target.iter().all(|v| *v >= 0.0));
    }
}
