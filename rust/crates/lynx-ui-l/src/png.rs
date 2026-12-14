//! A PNG decoder for picker pictures: chunks, zlib (the DEFLATE below), all five
//! scanline filters, colour types 0/2/3/4/6 at their legal bit depths (16-bit keeps the high
//! byte), palette + tRNS alpha, and Adam7 interlace. Plus the picker's FL scaling: halving
//! steps then a final resize, and the ×1.1 brightening (`brighten` in PluginPickerView.cpp).

/// A decoded picture, straight-alpha RGBA8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let i = ((y as usize) * self.width as usize + x as usize) * 4;
        self.rgba[i..i + 4].try_into().unwrap()
    }
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

fn paeth(a: i32, b: i32, c: i32) -> u8 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn channels(color: u8) -> Option<usize> {
    Some(match color {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return None,
    })
}

fn legal_depth(color: u8, depth: u8) -> bool {
    match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    }
}

/// Bytes in one scanline of `pixels` pixels at this depth/channels (packed bits when < 8).
fn row_bytes(pixels: usize, depth: u8, ch: usize) -> usize {
    (pixels * ch * depth as usize).div_ceil(8)
}

/// The raw sample of pixel/channel in a scanline.
fn sample(row: &[u8], x: usize, ch: usize, channels: usize, depth: u8) -> u16 {
    match depth {
        16 => {
            let i = (x * channels + ch) * 2;
            u16::from_be_bytes([row[i], row[i + 1]])
        }
        8 => row[x * channels + ch] as u16,
        1 | 2 | 4 => {
            let bit = x * depth as usize;
            let shift = 8 - depth as usize - (bit % 8);
            let mask = ((1u16 << depth) - 1) as u8;
            ((row[bit / 8] >> shift) & mask) as u16
        }
        _ => 0,
    }
}

fn to8(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        _ => (v * 255 / ((1u32 << depth) - 1) as u16) as u8,
    }
}

/// One pass decoded into `(pass_x, pass_y) -> RGBA pixels` rows (unfiltered scanlines).
fn decode_pass(
    data: &[u8],
    pw: usize,
    ph: usize,
    depth: u8,
    color: u8,
    ch: usize,
    palette: &[[u8; 3]],
    trns: &[u8],
) -> Option<Vec<Vec<u8>>> {
    let stride = row_bytes(pw, depth, ch);
    let bpp = (ch * depth as usize).div_ceil(8).max(1);
    if data.len() < ph * (stride + 1) {
        return None;
    }
    let mut rows: Vec<Vec<u8>> = Vec::with_capacity(ph);
    let mut prev = vec![0u8; stride];
    let mut at = 0usize;
    for _ in 0..ph {
        let filter = data[at];
        let mut row = data[at + 1..at + 1 + stride].to_vec();
        at += stride + 1;
        for i in 0..stride {
            let a = if i >= bpp { row[i - bpp] } else { 0 } as i32;
            let b = prev[i] as i32;
            let c = if i >= bpp { prev[i - bpp] } else { 0 } as i32;
            row[i] = match filter {
                0 => row[i],
                1 => row[i].wrapping_add(a as u8),
                2 => row[i].wrapping_add(b as u8),
                3 => row[i].wrapping_add(((a + b) / 2) as u8),
                4 => row[i].wrapping_add(paeth(a, b, c)),
                _ => return None,
            };
        }
        prev.clone_from(&row);
        let mut rgba = vec![0u8; pw * 4];
        for x in 0..pw {
            let px = match color {
                3 => {
                    let idx = sample(&row, x, 0, ch, depth) as usize;
                    let rgb = palette.get(idx).copied()?;
                    let a = if idx < trns.len() { trns[idx] } else { 255 };
                    [rgb[0], rgb[1], rgb[2], a]
                }
                0 => {
                    let g = to8(sample(&row, x, 0, ch, depth), depth);
                    [g, g, g, 255]
                }
                4 => {
                    let g = to8(sample(&row, x, 0, ch, depth), depth);
                    [g, g, g, to8(sample(&row, x, 1, ch, depth), depth)]
                }
                2 => [
                    to8(sample(&row, x, 0, ch, depth), depth),
                    to8(sample(&row, x, 1, ch, depth), depth),
                    to8(sample(&row, x, 2, ch, depth), depth),
                    255,
                ],
                _ => [
                    to8(sample(&row, x, 0, ch, depth), depth),
                    to8(sample(&row, x, 1, ch, depth), depth),
                    to8(sample(&row, x, 2, ch, depth), depth),
                    to8(sample(&row, x, 3, ch, depth), depth),
                ],
            };
            rgba[x * 4..x * 4 + 4].copy_from_slice(&px);
        }
        rows.push(rgba);
    }
    Some(rows)
}

/// Decodes a whole PNG file. `None` on anything malformed or unsupported.
pub fn decode_png(bytes: &[u8]) -> Option<Image> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (mut w, mut h, mut depth, mut color, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let (mut palette, mut trns, mut idat) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 8usize;
    let mut seen_ihdr = false;
    while at + 8 <= bytes.len() {
        let len = be32(bytes, at) as usize;
        let kind = &bytes[at + 4..at + 8];
        let end = at + 8 + len;
        if end > bytes.len() {
            return None;
        }
        let body = &bytes[at + 8..end];
        match kind {
            b"IHDR" if len == 13 => {
                w = be32(body, 0) as usize;
                h = be32(body, 4) as usize;
                depth = body[8];
                color = body[9];
                if body[10] != 0 || body[11] != 0 || w == 0 || h == 0 || !legal_depth(color, depth) {
                    return None;
                }
                interlace = body[12];
                seen_ihdr = true;
            }
            b"PLTE" => {
                for rgb in body.chunks_exact(3) {
                    palette.push([rgb[0], rgb[1], rgb[2]]);
                }
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at = end + 4; // skip CRC
    }
    if !seen_ihdr || idat.is_empty() {
        return None;
    }
    let ch = channels(color)?;
    // Expected inflated size, passes included (Adam7), caps the inflate.
    const PASSES: [(usize, usize, usize, usize); 7] =
        [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let expected: usize = if interlace == 1 {
        PASSES
            .iter()
            .map(|&(x0, y0, dx, dy)| {
                let pw = w.saturating_sub(x0).div_ceil(dx);
                let ph = h.saturating_sub(y0).div_ceil(dy);
                // a pass with no pixels in one direction has no rows and is skipped below
                if pw == 0 || ph == 0 { 0 } else { ph * (row_bytes(pw, depth, ch) + 1) }
            })
            .sum()
    } else {
        h * (row_bytes(w, depth, ch) + 1)
    };
    let raw = inflate_zlib(&idat, false, expected + 4096)?;
    if raw.len() < expected {
        return None;
    }

    let mut rgba = vec![0u8; w * h * 4];
    if interlace == 1 {
        let mut at = 0usize;
        for &(x0, y0, dx, dy) in &PASSES {
            let pw = w.saturating_sub(x0).div_ceil(dx);
            let ph = h.saturating_sub(y0).div_ceil(dy);
            if pw == 0 || ph == 0 {
                continue;
            }
            let take = ph * (row_bytes(pw, depth, ch) + 1);
            let rows = decode_pass(&raw[at..at + take], pw, ph, depth, color, ch, &palette, &trns)?;
            at += take;
            for (ry, row) in rows.iter().enumerate() {
                for rx in 0..pw {
                    let dst = (((y0 + ry * dy) * w) + (x0 + rx * dx)) * 4;
                    rgba[dst..dst + 4].copy_from_slice(&row[rx * 4..rx * 4 + 4]);
                }
            }
        }
    } else {
        let rows = decode_pass(&raw, w, h, depth, color, ch, &palette, &trns)?;
        for (y, row) in rows.iter().enumerate() {
            rgba[y * w * 4..(y + 1) * w * 4].copy_from_slice(row);
        }
    }
    Some(Image { width: w as i32, height: h as i32, rgba })
}

/// FL multiplies a picker bitmap by 1.1 (once, on the worker thread): RGB up, alpha kept.
pub fn brighten(image: &mut Image) {
    let up = |v: u8| ((v as u32 * 11 + 5) / 10).min(255) as u8;
    for px in image.rgba.chunks_exact_mut(4) {
        px[0] = up(px[0]);
        px[1] = up(px[1]);
        px[2] = up(px[2]);
    }
}

/// Box-average resize (each destination pixel averages its source rectangle).
pub fn resize(image: &Image, w: i32, h: i32) -> Image {
    if w <= 0 || h <= 0 || image.width <= 0 || image.height <= 0 {
        return Image { width: w.max(0), height: h.max(0), rgba: Vec::new() };
    }
    let (sw, sh) = (image.width as usize, image.height as usize);
    let (dw, dh) = (w as usize, h as usize);
    let mut out = vec![0u8; dw * dh * 4];
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = ((dx + 1) * sw / dw).max(x0 + 1).min(sw);
            let (mut sum, mut n) = ([0u64; 4], 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = image.pixel(x as i32, y as i32);
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += v as u64;
                    }
                    n += 1;
                }
            }
            let o = (dy * dw + dx) * 4;
            for (i, s) in sum.iter().enumerate() {
                out[o + i] = ((s + n / 2) / n) as u8;
            }
        }
    }
    Image { width: w, height: h, rgba: out }
}

/// `fitImage`: halving steps while at least 2× the target, then the final resize.
pub fn fit_image(image: &Image, w: i32, h: i32) -> Image {
    let mut from = image.clone();
    while from.width >= w * 2 && from.height >= h * 2 && w > 0 && h > 0 {
        from = resize(&from, from.width / 2, from.height / 2);
    }
    if from.width == w && from.height == h {
        from
    } else {
        resize(&from, w, h)
    }
}

/// The picker's worker job for one file: decode, budget its size, fit it to the shown size
/// (half its pixels at `scale`), brighten it. Returns `(fitted, budgeted_size)`.
pub fn decode_for_picker(bytes: &[u8], scale: f64) -> Option<(Image, (i32, i32))> {
    let source = decode_png(bytes)?;
    let size = crate::picker_view::budgeted(source.width, source.height);
    let (w, h) = crate::picker_view::shown_picture_size(size, scale);
    let mut fitted = fit_image(&source, w, h);
    brighten(&mut fitted);
    Some((fitted, size))
}

// --- DEFLATE (the zlib stream in IDAT), as in lynx-formats' inflate.rs -------------

struct BitReader<'a> {
    data: &'a [u8],
    size: usize,
    pos: usize,
    bit_buf: u32,
    bit_count: i32,
    overrun: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, size: data.len(), pos: 0, bit_buf: 0, bit_count: 0, overrun: false }
    }

    fn bit(&mut self) -> i32 {
        if self.bit_count == 0 {
            if self.pos >= self.size {
                self.overrun = true;
                return 0;
            }
            self.bit_buf = self.data[self.pos] as u32;
            self.pos += 1;
            self.bit_count = 8;
        }
        let b = (self.bit_buf & 1) as i32;
        self.bit_buf >>= 1;
        self.bit_count -= 1;
        b
    }

    // n <= 16, LSB first
    fn bits(&mut self, n: i32) -> i32 {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit() << i;
        }
        v
    }
}

// canonical Huffman: count per length + symbols in order
struct Huffman {
    count: [u16; 16],
    symbol: [u16; 320],
}

impl Huffman {
    fn new() -> Self {
        Self { count: [0; 16], symbol: [0; 320] }
    }

    fn build(&mut self, lengths: &[u8]) -> bool {
        self.count = [0; 16];
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        self.count[0] = 0;

        let mut left: i32 = 1;
        for len in 1..16 {
            left = (left << 1) - self.count[len] as i32;
            if left < 0 {
                return false; // too many codes
            }
        }

        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + self.count[len];
        }
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                self.symbol[offs[l as usize] as usize] = i as u16;
                offs[l as usize] += 1;
            }
        }
        true
    }

    fn decode(&self, input: &mut BitReader) -> i32 {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= input.bit();
            let c = self.count[len] as i32;
            if code - c < first {
                let at = index + (code - first);
                // the C++ indexes a fixed 320-entry table here; guard corrupt input instead of panicking
                if at < 0 || at >= 320 {
                    return -1;
                }
                return self.symbol[at as usize] as i32;
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
            if input.overrun {
                return -1;
            }
        }
        -1
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn inflate_block(input: &mut BitReader, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, max_size: usize) -> bool {
    loop {
        let sym = lit.decode(input);
        if sym < 0 || input.overrun {
            return false;
        }
        if sym < 256 {
            if out.len() >= max_size {
                return false;
            }
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return true;
        }

        let li = (sym - 257) as usize;
        if li >= 29 {
            return false;
        }
        let length = LENGTH_BASE[li] as usize + input.bits(LENGTH_EXTRA[li] as i32) as usize;
        let di = dist.decode(input);
        if di < 0 || di >= 30 {
            return false;
        }
        let distance = DIST_BASE[di as usize] as usize + input.bits(DIST_EXTRA[di as usize] as i32) as usize;
        if distance > out.len() || out.len() + length > max_size || input.overrun {
            return false;
        }
        let from = out.len() - distance;
        for i in 0..length {
            let b = out[from + i];
            out.push(b);
        }
    }
}

/// Inflates a zlib stream (`raw` = a bare DEFLATE stream). `None` on corrupt input or more than `max_size` bytes.
fn inflate_zlib(data: &[u8], raw: bool, max_size: usize) -> Option<Vec<u8>> {
    let mut data = data;
    if !raw {
        if data.len() < 2
            || (data[0] & 0x0f) != 8
            || (((data[0] as u32) << 8) | data[1] as u32) % 31 != 0
            || (data[1] & 0x20) != 0
        {
            return None;
        }
        data = &data[2..];
    }

    let mut input = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();

    let mut last = false;
    while !last {
        last = input.bit() != 0;
        let block_type = input.bits(2);

        match block_type {
            0 => {
                // uncompressed
                input.bit_count = 0;
                if input.pos + 4 > input.size {
                    return None;
                }
                let len = (data[input.pos] as usize) | ((data[input.pos + 1] as usize) << 8);
                let nlen = (data[input.pos + 2] as usize) | ((data[input.pos + 3] as usize) << 8);
                input.pos += 4;
                if (len ^ 0xffff) != nlen || input.pos + len > input.size || out.len() + len > max_size {
                    return None;
                }
                out.extend_from_slice(&data[input.pos..input.pos + len]);
                input.pos += len;
            }
            1 => {
                // fixed Huffman
                let mut l = [0u8; 288];
                for (i, v) in l.iter_mut().enumerate() {
                    *v = if i < 144 {
                        8
                    } else if i < 256 {
                        9
                    } else if i < 280 {
                        7
                    } else {
                        8
                    };
                }
                let d = [5u8; 30];
                let mut lit = Huffman::new();
                let mut dist = Huffman::new();
                lit.build(&l);
                dist.build(&d);
                if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                    return None;
                }
            }
            2 => {
                // dynamic Huffman
                let hlit = input.bits(5) as usize + 257;
                let hdist = input.bits(5) as usize + 1;
                let hclen = input.bits(4) as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return None;
                }
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = input.bits(3) as u8;
                }
                let mut clh = Huffman::new();
                if !clh.build(&cl) {
                    return None;
                }

                let mut lengths = [0u8; 320];
                let mut n = 0usize;
                while n < hlit + hdist {
                    let sym = clh.decode(&mut input);
                    if sym < 0 || input.overrun {
                        return None;
                    }
                    if sym < 16 {
                        lengths[n] = sym as u8;
                        n += 1;
                        continue;
                    }
                    let mut repeat;
                    let value;
                    if sym == 16 {
                        if n == 0 {
                            return None;
                        }
                        value = lengths[n - 1];
                        repeat = 3 + input.bits(2) as usize;
                    } else if sym == 17 {
                        value = 0;
                        repeat = 3 + input.bits(3) as usize;
                    } else {
                        value = 0;
                        repeat = 11 + input.bits(7) as usize;
                    }
                    if n + repeat > hlit + hdist {
                        return None;
                    }
                    while repeat > 0 {
                        lengths[n] = value;
                        n += 1;
                        repeat -= 1;
                    }
                }

                let mut lit = Huffman::new();
                let mut dist = Huffman::new();
                if lengths[256] == 0 || !lit.build(&lengths[..hlit]) || !dist.build(&lengths[hlit..hlit + hdist]) {
                    return None;
                }
                if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                    return None;
                }
            }
            _ => return None,
        }

        if input.overrun {
            return None;
        }
    }

    Some(out)
}

/// zlib stream with stored (uncompressed) blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut i = 0usize;
    loop {
        let len = std::cmp::min(65535, data.len() - i);
        let last = i + len >= data.len();
        out.push(if last { 1 } else { 0 });
        out.push((len & 0xff) as u8);
        out.push((len >> 8) as u8);
        out.push((!len & 0xff) as u8);
        out.push(((!len >> 8) & 0xff) as u8);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
        if i >= data.len() {
            break;
        }
    }
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &c in data {
        a = (a + c as u32) % 65521;
        b = (b + a) % 65521;
    }
    let ad = (b << 16) | a;
    for s in (0..=24).rev().step_by(8) {
        out.push((ad >> s) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tiny PNG builder (stored zlib blocks via lynx-formats, CRC zeroed — the decoder skips it)
    fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = (body.len() as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v.extend_from_slice(&[0, 0, 0, 0]);
        v
    }
    fn png(w: u32, h: u32, depth: u8, color: u8, interlace: u8, extra: &[u8], scanlines: &[u8]) -> Vec<u8> {
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[depth, color, 0, 0, interlace]);
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.extend(chunk(b"IHDR", &ihdr));
        v.extend_from_slice(extra);
        v.extend(chunk(b"IDAT", &zlib_stored(scanlines)));
        v.extend(chunk(b"IEND", &[]));
        v
    }

    #[test]
    fn decodes_rgba_gray_palette_and_filters() {
        // 2x1 RGBA8, filter 0
        let img = decode_png(&png(2, 1, 8, 6, 0, b"", &[0, 255, 0, 0, 255, 0, 255, 0, 128])).unwrap();
        assert_eq!(img.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(img.pixel(1, 0), [0, 255, 0, 128]);
        // 3x1 gray8, filter 2 (Up) on row1 of a 3x2: row0 = 10,20,30; row1 stored = +5 each
        let img = decode_png(&png(3, 2, 8, 0, 0, b"", &[0, 10, 20, 30, 2, 5, 5, 5])).unwrap();
        assert_eq!(img.pixel(2, 1), [35, 35, 35, 255]);
        // filter 1 (Sub): first pixel raw, rest deltas: 100, +10, +10
        let img = decode_png(&png(3, 1, 8, 2, 0, b"", &[1, 100, 0, 0, 10, 10, 10, 10, 10, 10])).unwrap();
        assert_eq!(img.pixel(1, 0), [110, 10, 10, 255]);
        assert_eq!(img.pixel(2, 0), [120, 20, 20, 255]);
        // palette 2x1 8-bit index 1,0 with tRNS alpha [40]
        let plte = chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
        let trns = chunk(b"tRNS", &[40, 255]);
        let mut extra = plte;
        extra.extend_from_slice(&trns);
        let img = decode_png(&png(2, 1, 8, 3, 0, &extra, &[0, 1, 0])).unwrap();
        assert_eq!(img.pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(img.pixel(1, 0), [255, 0, 0, 40]);
        // bad signature / truncated / missing palette index
        assert!(decode_png(b"not a png").is_none());
        assert!(decode_png(&png(1, 1, 8, 3, 0, b"", &[0, 0])).is_none());
        assert!(decode_png(&png(2, 2, 8, 6, 0, b"", &[0, 1, 2])).is_none());
    }

    #[test]
    fn decodes_packed_gray_and_16bit_and_interlace() {
        // 4x1 gray1: bits 1011 -> 255,0,255,255
        let img = decode_png(&png(4, 1, 1, 0, 0, b"", &[0, 0b1011_0000])).unwrap();
        assert_eq!(img.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(img.pixel(1, 0), [0, 0, 0, 255]);
        assert_eq!(img.pixel(3, 0), [255, 255, 255, 255]);
        // 1x1 RGB16: 0xFFFF, 0x8080, 0x0000 -> high bytes
        let img = decode_png(&png(1, 1, 16, 2, 0, b"", &[0, 0xFF, 0xFF, 0x80, 0x80, 0, 0])).unwrap();
        assert_eq!(img.pixel(0, 0), [255, 128, 0, 255]);
        // 2x2 gray8 interlaced: pass1 (0,0): px(0,0)=10 ; pass6 (1,0): px(1,0)=20 ;
        // pass5 (0,2?) rows... build explicitly: passes with pixels:
        // p1: x{0} y{0} ->10 ; p2: x{4..} none ; p3: y{4} none ; p4: x{2} y{0} none(2 wide -> x=2 out) ;
        // p5: y{2} none ; p6: x{1} y{0} ->20 ; p7: x{0,1} y{1} ->30,40 ; plus p4 y{0}?? w=2: pass4 x0=2 none.
        // p7 dy=2 y{1}. Also pass1.. order: [p1,p2,p3,p4,p5,p6,p7]
        let scan: &[u8] = &[0, 10, 0, 20, 0, 30, 40];
        let img = decode_png(&png(2, 2, 8, 0, 1, b"", scan)).unwrap();
        assert_eq!(img.pixel(0, 0), [10, 10, 10, 255]);
        assert_eq!(img.pixel(1, 0), [20, 20, 20, 255]);
        assert_eq!(img.pixel(0, 1), [30, 30, 30, 255]);
        assert_eq!(img.pixel(1, 1), [40, 40, 40, 255]);
    }

    #[test]
    fn brighten_fit_and_picker_decode() {
        let mut img = Image { width: 2, height: 1, rgba: vec![100, 200, 255, 77, 0, 10, 20, 255] };
        brighten(&mut img);
        assert_eq!(img.pixel(0, 0), [110, 220, 255, 77]);
        assert_eq!(img.pixel(1, 0), [0, 11, 22, 255]);
        // 4x4 -> fit to 2x2 by one halving (values are their x+4y)
        let big = Image {
            width: 4,
            height: 4,
            rgba: (0..16).flat_map(|i| [i * 10, i * 10, i * 10, 255]).collect(),
        };
        let small = fit_image(&big, 2, 2);
        assert_eq!(small.pixel(0, 0), [25, 25, 25, 255]); // mean of 0,10,40,50
        let png = png(2, 1, 8, 6, 0, b"", &[0, 100, 0, 0, 255, 200, 0, 0, 255]);
        let (fitted, size) = decode_for_picker(&png, 1.0).unwrap();
        assert_eq!(size, (1, 1)); // FL's budget: half the editor
        assert_eq!((fitted.width, fitted.height), (1, 1)); // half size, at least 1
        assert_eq!(fitted.pixel(0, 0), [165, 0, 0, 255]); // mean(100,200)=150, brightened 165
    }
}
