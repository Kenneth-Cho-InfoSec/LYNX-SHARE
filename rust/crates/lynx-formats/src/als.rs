//! Port of the format-level helpers of src/core/AlsImport.cpp / AlsExport.cpp: what an Ableton Live set is
//! (gzip-compressed XML), Live's time-signature code, its colour table and the VST3 id layout.

use crate::gzip;
use crate::xml;

/// Ticks per quarter note of the model.
pub const PPQ: i64 = 960;

pub fn ticks_of(beats: f64) -> i64 {
    (beats * PPQ as f64).round() as i64
}

/// Live's time-signature code: `code % 99 + 1` over `1 << (code / 99)`.
pub fn time_signature(code: i32) -> Option<(i32, i32)> {
    if !(0..=494).contains(&code) {
        return None;
    }
    Some((code % 99 + 1, 1 << (code / 99)))
}

pub fn time_signature_code(numerator: i32, denominator: i32) -> i32 {
    let mut log = 0;
    while (1 << log) < denominator && log < 4 {
        log += 1;
    }
    numerator.clamp(1, 99) - 1 + 99 * log
}

/// Live 12.4's 70 clip / track colours (index 0..69), 0xFFRRGGBB.
pub const LIVE_COLOURS: [u32; 70] = [
    0xffff94a6, 0xffffa529, 0xffcc9927, 0xfff7f47c, 0xffbffb00, 0xff1aff2f, 0xff25ffa8, 0xff5cffe8, 0xff8bc5ff, 0xff5480e4,
    0xff92a7ff, 0xffd86ce4, 0xffe553a0, 0xffffffff, 0xffff3636, 0xfff66c03, 0xff99724b, 0xfffff034, 0xff87ff67, 0xff3dc300,
    0xff00bfaf, 0xff19e9ff, 0xff10a4ee, 0xff007dc0, 0xff886ce4, 0xffb677c6, 0xffff39d4, 0xffd0d0d0, 0xffe2675a, 0xffffa374,
    0xffd3ad71, 0xffedffae, 0xffd2e498, 0xffbad074, 0xff9bc48d, 0xffd4fde1, 0xffcdf1f8, 0xffb9c1e3, 0xffcdbbe4, 0xffae98e5,
    0xffe5dce1, 0xffa9a9a9, 0xffc6928b, 0xffb78256, 0xff99836a, 0xffbfba69, 0xffa6be00, 0xff7db04d, 0xff88c2ba, 0xff9bb3c4,
    0xff85a5c2, 0xff8393cc, 0xffa595b5, 0xffbf9fbe, 0xffbc7196, 0xff7b7b7b, 0xffaf3333, 0xffa95131, 0xff724f41, 0xffdbc300,
    0xff85961f, 0xff539f31, 0xff0a9c8e, 0xff236384, 0xff1a2f96, 0xff2f52a2, 0xff624bad, 0xffa34bad, 0xffcc2e6e, 0xff3c3c3c,
];

/// The colour Live shows for an index (0 = none for an out-of-range index).
pub fn live_colour(index: i32) -> u32 {
    if (0..70).contains(&index) {
        LIVE_COLOURS[index as usize]
    } else {
        0
    }
}

/// Live's colour index nearest to an ARGB colour (−1 for none).
pub fn colour_index(argb: u32) -> i32 {
    if argb == 0 {
        return -1;
    }
    let r = (argb >> 16) & 255;
    let g = (argb >> 8) & 255;
    let b = argb & 255;
    let mut best = 0;
    let mut best_d = i32::MAX;
    for (i, c) in LIVE_COLOURS.iter().enumerate() {
        let dr = ((c >> 16) & 255) as i32 - r as i32;
        let dg = ((c >> 8) & 255) as i32 - g as i32;
        let db = (c & 255) as i32 - b as i32;
        let d = dr * dr + dg * dg + db * db;
        if d < best_d {
            best_d = d;
            best = i as i32;
        }
    }
    best
}

/// VST3 class id fields as the 16 COM bytes Live saves.
pub fn vst3_class_id(fields: [i32; 4]) -> [u8; 16] {
    let mut d = [0u8; 16];
    let l1 = fields[0] as u32;
    let l2 = fields[1] as u32;
    let l3 = fields[2] as u32;
    let l4 = fields[3] as u32;
    d[0..4].copy_from_slice(&l1.to_le_bytes());
    d[4] = (l2 >> 16) as u8;
    d[5] = (l2 >> 24) as u8;
    d[6] = l2 as u8;
    d[7] = (l2 >> 8) as u8;
    for k in 0..4 {
        d[8 + k] = (l3 >> (24 - 8 * k)) as u8;
        d[12 + k] = (l4 >> (24 - 8 * k)) as u8;
    }
    d
}

/// The inverse of [`vst3_class_id`].
pub fn vst3_fields(d: [u8; 16]) -> [i32; 4] {
    let l1 = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
    let l2 = ((d[4] as u32) << 16) | ((d[5] as u32) << 24) | d[6] as u32 | ((d[7] as u32) << 8);
    let mut l3 = 0u32;
    let mut l4 = 0u32;
    for k in 0..4 {
        l3 = (l3 << 8) | d[8 + k] as u32;
        l4 = (l4 << 8) | d[12 + k] as u32;
    }
    [l1 as i32, l2 as i32, l3 as i32, l4 as i32]
}

pub fn hex_decode(text: &str) -> Vec<u8> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 2 != 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for c in clean.chunks(2) {
        let Ok(s) = std::str::from_utf8(c) else { return Vec::new() };
        let Ok(v) = u8::from_str_radix(s, 16) else { return Vec::new() };
        out.push(v);
    }
    out
}

pub fn hex_encode(bytes: &[u8], line_bytes: usize) -> String {
    let line = line_bytes.max(1);
    let mut out = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % line == 0 {
            out.push('\n');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Whether the bytes are an ALS project: gzipped, or plain XML with an Ableton root.
pub fn is_als_data(data: &[u8]) -> bool {
    if gzip::is_gzip(data) {
        return true;
    }
    let head = &data[..data.len().min(512)];
    let text = String::from_utf8_lossy(head);
    text.contains("<Ableton") || (text.trim_start().starts_with("<?xml") && text.contains("Ableton"))
}

/// The XML bytes of an ALS file (decompressed when gzipped).
pub fn decode(data: &[u8]) -> Result<Vec<u8>, String> {
    if gzip::is_gzip(data) {
        gzip::decompress(data, 1 << 30).ok_or_else(|| "corrupt gzip data".to_string())
    } else {
        Ok(data.to_vec())
    }
}

/// Parses an ALS file into an XML document.
pub fn parse_document(data: &[u8]) -> Result<xml::Document, String> {
    let bytes = decode(data)?;
    let text = String::from_utf8(bytes).map_err(|_| "the ALS is not UTF-8".to_string())?;
    let mut doc = xml::Document::default();
    doc.parse(text)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_signature_round_trip() {
        // Als175aTests.inc als175a_format_helpers, exact codes
        assert_eq!(time_signature(201), Some((4, 4)));
        assert_eq!(time_signature(2), Some((3, 1))); // 3/1: code 2 = 3 / 2^0
        assert_eq!(time_signature(302), Some((6, 8)));
        assert_eq!(time_signature_code(4, 4), 201);
        assert_eq!(time_signature_code(6, 8), 302);
        assert_eq!(time_signature_code(7, 16), 402);
        assert_eq!(time_signature(-1), None);
        for (n, d) in [(3, 4), (5, 8), (7, 16), (12, 4), (1, 1)] {
            let code = time_signature_code(n, d);
            assert_eq!(time_signature(code), Some((n, d)), "{n}/{d} -> {code}");
        }
    }

    // AlsImport175aTests.inc als175a_detects_sets
    #[test]
    fn detects_sets() {
        let xml = b"<Ableton MajorVersion=\"5\"><LiveSet/></Ableton>";
        let packed = gzip::compress_stored(xml);
        assert!(is_als_data(&packed));
        assert!(is_als_data(xml));
        assert!(!is_als_data(b"FLhd\x06\x00\x00\x00"));
        assert_eq!(decode(&packed).unwrap(), xml);
        assert_eq!(decode(xml).unwrap(), xml);
        let mut damaged = packed.clone();
        damaged.truncate(damaged.len() - 9);
        assert!(decode(&damaged).is_err());
    }

    #[test]
    fn colours_round_trip() {
        for i in 0..70 {
            assert_eq!(colour_index(live_colour(i)), i);
        }
        assert_eq!(colour_index(0), -1);
        // Live shows nothing for an index outside its table
        assert_eq!(live_colour(-1), 0);
        assert_eq!(live_colour(70), 0);
    }

    #[test]
    fn vst3_round_trip() {
        let fields = [0x1234_5678i32, 0x9abc_def0u32 as i32, 0x1122_3344, 0x5566_7788];
        assert_eq!(vst3_fields(vst3_class_id(fields)), fields);
        // kHs Gain's Uid fields as Live 12.4 saved them: JUCE's normalised uniqueId is 0x878ab867
        let khs = [-1481959855i32, 7488716, 14899853, 7635833];
        let id = vst3_class_id(khs);
        assert_eq!(vst3_fields(id), khs);
        let make = |a: u32, b: u32, c: u32, e: u32| (a << 24) | (b << 16) | (c << 8) | e;
        let longs = [
            make(id[3] as u32, id[2] as u32, id[1] as u32, id[0] as u32),
            make(id[5] as u32, id[4] as u32, id[7] as u32, id[6] as u32),
            make(id[8] as u32, id[9] as u32, id[10] as u32, id[11] as u32),
            make(id[12] as u32, id[13] as u32, id[14] as u32, id[15] as u32),
        ];
        let mut hash = 0u32;
        for l in longs {
            hash = hash.wrapping_mul(31).wrapping_add(l);
        }
        assert_eq!(hash, 0x878a_b867);
    }

    #[test]
    fn hex_round_trip() {
        let bytes = [0u8, 1, 15, 16, 255, 128];
        assert_eq!(hex_decode(&hex_encode(&bytes, 3)), bytes);
        // whitespace is ignored; a bad digit or an odd tail gives nothing
        assert_eq!(hex_decode("0a 0B\n\t0c"), vec![0x0A, 0x0B, 0x0C]);
        assert!(hex_decode("0g").is_empty());
        assert!(hex_decode("abc").is_empty());
    }
}
