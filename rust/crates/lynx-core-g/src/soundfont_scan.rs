//! The quick SoundFont listing: `sf::scanFont` / `sf::scanFontFile` of `core/SoundFontLoad.cpp`
//! (the `locate` RIFF walk and `infoOf`), producing `sf::FontInfo` — the font's INAM name and its
//! preset list in file order, with the hydra validated so a damaged file is rejected before it is
//! parsed. Only the header chunks are read: the file scan never reads the sample data (the `sdta`
//! sub-chunks keep their claimed sizes in a shortened copy, exactly as the C++ builds one), so a
//! bank whose samples are absent still scans. This is the scan step only — `parseFont` (the full
//! merge into [`crate::sfzload::Font`]) is deliberately not here.
//!
//! This repeats the RIFF walk of `soundfont_program::find_chunks` because the C++ `locate` has
//! behaviour that walk does not: the `need_samples = false` claimed-size `smpl` span (above), the
//! `INAM` name and `ifil` version, and the exact error strings. When `parseFont` lands, the two
//! walks should merge into this one. The preset records reuse
//! [`crate::soundfont_program::PresetInfo`].
//!
//! Malformed input never panics. Tests are the scan halves of `tests/SoundFont158Tests.inc`
//! (`soundfont158_parse_generated_font`'s quick scan, `soundfont158_damaged_files`) and
//! `tests/Issues167oTests.inc` (the SFZ delegation of `scanFontFile`).

use crate::sfz::{is_sfz_path, scan_file};
use crate::soundfont_program::PresetInfo;

/// `sf::FontInfo`: the INAM name, the presets in the file's order, and whether the font validated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontInfo {
    pub name: String,
    pub presets: Vec<PresetInfo>,
    pub valid: bool,
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn u16le(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}

/// `Span` + `Chunks` of `locate`: `(offset, size)` into the scanned bytes, `None` where the C++
/// span's data is null. For `smpl` under `need_samples = false` the size is the chunk's claimed
/// length, which may run past the bytes actually scanned (the file scan drops the sample data).
#[derive(Default)]
struct Chunks {
    inam: Option<(usize, usize)>,
    smpl: Option<(usize, usize)>,
    #[allow(dead_code)]
    sm24: Option<(usize, usize)>,
    phdr: Option<(usize, usize)>,
    pbag: Option<(usize, usize)>,
    pmod: Option<(usize, usize)>,
    pgen: Option<(usize, usize)>,
    inst: Option<(usize, usize)>,
    ibag: Option<(usize, usize)>,
    imod: Option<(usize, usize)>,
    igen: Option<(usize, usize)>,
    shdr: Option<(usize, usize)>,
    version_major: u16,
    ok: bool,
    error: String,
}

/// `clean20`: the 20-byte name field up to the first NUL, non-printables as `?`, trailing spaces off.
fn clean20(d: &[u8], o: usize) -> String {
    let mut s = String::new();
    for i in 0..20 {
        let c = if o + i < d.len() { d[o + i] } else { 0 };
        if c == 0 {
            break;
        }
        s.push(if (32..127).contains(&c) { c as char } else { '?' });
    }
    while s.ends_with(' ') {
        s.pop();
    }
    s
}

/// Walks RIFF `sfbk` → LIST `INFO` / `sdta` / `pdta`. `data` may hold only the header part of a
/// file (scan) when the sample chunk was skipped: then `smpl` keeps its claimed size (see above).
/// Error strings are the C++'s.
fn locate(data: &[u8], need_samples: bool) -> Chunks {
    let mut c = Chunks { version_major: 2, ..Chunks::default() };
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"sfbk" {
        c.error = "not a SoundFont (no RIFF sfbk header)".into();
        return c;
    }
    let riff_end = (8 + u32le(data, 4) as usize).min(data.len());
    let mut pos = 12usize;
    while pos + 8 <= riff_end {
        let id = &data[pos..pos + 4];
        let len = u32le(data, pos + 4) as usize;
        let body = pos + 8;
        if id == b"LIST" && len >= 4 && body + 4 <= data.len() {
            let list_end = (body + len).min(data.len());
            let typ = &data[body..body + 4];
            let mut p = body + 4;
            while p + 8 <= list_end {
                let sid = &data[p..p + 4];
                let slen = u32le(data, p + 4) as usize;
                let sbody = p + 8;
                let avail = if sbody <= list_end { slen.min(list_end - sbody) } else { 0 };
                let span = Some((sbody, avail));
                if typ == b"INFO" {
                    if sid == b"INAM" {
                        c.inam = span;
                    } else if sid == b"ifil" && avail >= 2 {
                        c.version_major = u16le(data, sbody);
                    }
                } else if typ == b"sdta" {
                    if sid == b"smpl" {
                        c.smpl = Some((sbody, if need_samples { avail } else { slen }));
                    } else if sid == b"sm24" {
                        c.sm24 = span;
                    }
                } else if typ == b"pdta" {
                    let slot = match sid {
                        b"phdr" => Some(&mut c.phdr),
                        b"pbag" => Some(&mut c.pbag),
                        b"pmod" => Some(&mut c.pmod),
                        b"pgen" => Some(&mut c.pgen),
                        b"inst" => Some(&mut c.inst),
                        b"ibag" => Some(&mut c.ibag),
                        b"imod" => Some(&mut c.imod),
                        b"igen" => Some(&mut c.igen),
                        b"shdr" => Some(&mut c.shdr),
                        _ => None,
                    };
                    if let Some(s) = slot {
                        *s = span;
                    }
                }
                if slen > list_end.saturating_sub(sbody.min(list_end)) {
                    break;
                }
                p = sbody + slen + (slen & 1);
            }
        }
        if len > riff_end.saturating_sub(body.min(riff_end)) {
            break;
        }
        pos = body + len + (len & 1);
    }

    let records = |s: &Option<(usize, usize)>, rec: usize| -> usize {
        match s {
            Some((_, n)) if n % rec == 0 => n / rec,
            _ => 0,
        }
    };
    if records(&c.phdr, 38) < 2
        || records(&c.pbag, 4) < 1
        || records(&c.pgen, 4) < 1
        || records(&c.inst, 22) < 2
        || records(&c.ibag, 4) < 1
        || records(&c.igen, 4) < 1
        || records(&c.shdr, 46) < 2
    {
        c.error = "incomplete SoundFont (preset data missing)".into();
        return c;
    }
    match c.smpl {
        Some((_, n)) if n >= 2 => {}
        _ => {
            c.error = "SoundFont without sample data".into();
            return c;
        }
    }
    // the hydra's indices: every bag / generator range in bounds and in order
    let check = |span: &(usize, usize), rec: usize, at: usize, children: usize| -> bool {
        let (off, size) = *span;
        let mut last = 0usize;
        for i in 0..size / rec {
            let idx = u16le(data, off + i * rec + at) as usize;
            if idx < last || idx > children {
                return false;
            }
            last = idx;
        }
        true
    };
    if !check(&c.phdr.unwrap(), 38, 24, c.pbag.unwrap().1 / 4 - 1)
        || !check(&c.pbag.unwrap(), 4, 0, c.pgen.unwrap().1 / 4)
        || !check(&c.inst.unwrap(), 22, 20, c.ibag.unwrap().1 / 4 - 1)
        || !check(&c.ibag.unwrap(), 4, 0, c.igen.unwrap().1 / 4)
    {
        c.error = "damaged SoundFont (preset data out of range)".into();
        return c;
    }
    c.ok = true;
    c
}

/// `infoOf`: the name from INAM (to the first NUL, at most 256 bytes) and every preset record but
/// the terminal one, in file order. A font `locate` rejected describes nothing. The name bytes are
/// read lossily, as `soundfont_index` reads INAM: the C++ `std::string` can hold bytes a Rust
/// `String` cannot, and for the valid UTF-8 / ASCII names fonts carry the two agree.
fn info_of(c: &Chunks, data: &[u8]) -> FontInfo {
    if !c.ok {
        return FontInfo::default();
    }
    let mut info = FontInfo { valid: true, ..FontInfo::default() };
    if let Some((off, size)) = c.inam {
        let avail = &data[off..(off + size).min(data.len())];
        let n = avail.iter().position(|b| *b == 0).unwrap_or(avail.len()).min(256);
        info.name = String::from_utf8_lossy(&avail[..n]).into_owned();
    }
    let (off, size) = c.phdr.unwrap();
    for i in 0..(size / 38).saturating_sub(1) {
        let r = off + i * 38;
        info.presets.push(PresetInfo {
            name: clean20(data, r),
            bank: u16le(data, r + 22) as i32,
            program: u16le(data, r + 20) as i32,
        });
    }
    info
}

/// `sf::scanFont`: the quick listing of a font already in memory (SF2 and SF3 alike — the scan
/// reads only the RIFF/pdta headers; SF3's compressed samples are never decoded). An SFZ text is
/// not a SoundFont here and scans invalid, as in the C++ (its `scanFontFile` is the SFZ-aware one).
pub fn scan_font(bytes: &[u8]) -> FontInfo {
    info_of(&locate(bytes, true), bytes)
}

/// `sf::scanFontFile`: the quick listing of a file, reading the chunk headers and every chunk but
/// the sample data (at most 64 MiB copied). An `.sfz` path delegates to the SFZ scan
/// ([`crate::sfz::scan_file`], over a lossy text read), as in the C++. An unreadable or non-font
/// file scans invalid.
pub fn scan_font_file(path: &str) -> FontInfo {
    use std::io::{Read, Seek, SeekFrom};

    if is_sfz_path(path) {
        let read_text = |p: &str| {
            std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
        };
        let info = scan_file(path, &read_text);
        return FontInfo {
            name: info.name,
            presets: info.presets.into_iter().map(|(name, bank, program)| PresetInfo { name, bank, program }).collect(),
            valid: info.valid,
        };
    }

    const CAP: u64 = 64 << 20;
    let Ok(mut f) = std::fs::File::open(path) else { return FontInfo::default() };
    let file_size = f.seek(SeekFrom::End(0)).unwrap_or(0);
    let read_at = |f: &mut std::fs::File, at: u64, buf: &mut [u8]| -> bool {
        f.seek(SeekFrom::Start(at)).is_ok() && f.read_exact(buf).is_ok()
    };
    let _ = f.seek(SeekFrom::Start(0));
    let mut head = [0u8; 12];
    if file_size < 12 || !read_at(&mut f, 0, &mut head) || &head[0..4] != b"RIFF" || &head[8..12] != b"sfbk" {
        return FontInfo::default();
    }
    // a copy of the file with the sample chunk's contents left out (its header kept, its size intact)
    let mut bytes: Vec<u8> = head.to_vec();
    let mut pos: u64 = 12;
    while pos + 12 <= file_size && (bytes.len() as u64) < CAP {
        let mut h = [0u8; 12];
        if !read_at(&mut f, pos, &mut h) {
            break;
        }
        let len = u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64;
        if &h[0..4] == b"LIST" && &h[8..12] == b"sdta" {
            // keep only the sub-chunk headers
            bytes.extend_from_slice(&h);
            let list_at = bytes.len() - 12;
            let mut p = pos + 12;
            let end = file_size.min(pos + 8 + len);
            while p + 8 <= end {
                let mut s = [0u8; 8];
                if !read_at(&mut f, p, &mut s) {
                    break;
                }
                bytes.extend_from_slice(&s);
                let slen = u32::from_le_bytes(s[4..8].try_into().unwrap()) as u64;
                p += 8 + slen + (slen & 1);
            }
            // the LIST's own size now covers only what was copied (the sample sizes stay in their headers)
            let copied = (bytes.len() - list_at - 8) as u32;
            bytes[list_at + 4..list_at + 8].copy_from_slice(&copied.to_le_bytes());
        } else {
            let take = (8 + len).min(file_size - pos);
            if take > CAP {
                break;
            }
            let at = bytes.len();
            bytes.resize(at + take as usize, 0);
            let buf = &mut bytes[at..];
            let _ = f.seek(SeekFrom::Start(pos));
            let _ = f.read_exact(buf); // (the C++ ignores a short read; the rest stays zero)
            if len & 1 == 1 {
                bytes.push(0);
            }
        }
        pos += 8 + len + (len & 1);
    }
    // the RIFF size of the shortened copy
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    // the sample chunk keeps its real size (its data was not read); locate() only checks it is there
    info_of(&locate(&bytes, false), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soundfont_program::{make_test_font, TestPreset};

    fn preset(name: &str, bank: i32, program: i32) -> TestPreset {
        TestPreset { name: name.into(), bank, program, exclusive_class: 0, loop_: true }
    }

    /// The `soundfont158_parse_generated_font` bank (3 layers, the C++ default rate).
    fn font_bytes() -> Vec<u8> {
        make_test_font(
            &[preset("Grand Piano", 0, 0), preset("808 Kit", 128, 0), preset("Warm Pad", 0, 89)],
            3,
            22050,
        )
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("lynx-core-g-scan-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// The offset of the first `id` chunk in the bytes, as the C++ tests' `shdr` search does.
    fn find_id(d: &[u8], id: &[u8; 4]) -> usize {
        d.windows(4).position(|w| w == id).expect("chunk id present")
    }

    fn put_u16(d: &mut [u8], at: usize, v: u16) {
        d[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn put_u32(d: &mut [u8], at: usize, v: u32) {
        d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn scan_font_reads_name_and_presets_in_file_order() {
        // `soundfont158_parse_generated_font`: the quick scan reads the same presets the parse
        // does (file order here; parseFont sorts), bank/program from the phdr record.
        let info = scan_font(&font_bytes());
        assert!(info.valid);
        assert_eq!(info.name, "LYNX test font"); // the generated font's INAM
        assert_eq!(
            info.presets,
            vec![
                PresetInfo { name: "Grand Piano".into(), bank: 0, program: 0 },
                PresetInfo { name: "808 Kit".into(), bank: 128, program: 0 },
                PresetInfo { name: "Warm Pad".into(), bank: 0, program: 89 },
            ]
        );
        // the terminal (EOP) record is not a preset
        assert_eq!(info.presets.len(), 3);
    }

    #[test]
    fn scan_font_file_matches_scan_font_without_reading_samples() {
        // `soundfont158_parse_generated_font`: scanFontFile == scanFont, presets and name.
        let bytes = font_bytes();
        let dir = temp_dir("file");
        let path = dir.join("font.sf2");
        std::fs::write(&path, &bytes).unwrap();
        let file_info = scan_font_file(path.to_str().unwrap());
        assert_eq!(file_info, scan_font(&bytes));
        assert_eq!(file_info.name, "LYNX test font");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_font_file_is_valid_when_the_sample_data_is_absent() {
        // The shortened copy scanFontFile builds: the smpl header stays (with its real size),
        // its data is gone, RIFF/LIST sizes rewritten. In memory that scans invalid (the
        // clamped span is empty); from the file the claimed size keeps it valid.
        let mut bytes = font_bytes();
        let smpl_at = find_id(&bytes, b"smpl");
        let slen = u32le(&bytes, smpl_at + 4) as usize;
        let body = smpl_at + 8;
        let removed = slen + (slen & 1);
        bytes.drain(body..body + removed);
        // the sdta LIST now covers only its type and the smpl header
        let list_len_at = smpl_at - 4 - 4; // smpl id, back over "sdta" to the LIST length field
        put_u32(&mut bytes, list_len_at, 4 + 8);
        let total = bytes.len() as u32 - 8;
        put_u32(&mut bytes, 4, total);

        assert!(!scan_font(&bytes).valid);
        assert_eq!(locate(&bytes, true).error, "SoundFont without sample data");

        let dir = temp_dir("nosamples");
        let path = dir.join("font.sf2");
        std::fs::write(&path, &bytes).unwrap();
        let info = scan_font_file(path.to_str().unwrap());
        assert!(info.valid);
        assert_eq!(info.name, "LYNX test font");
        assert_eq!(info.presets.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_files_scan_invalid_with_the_cpp_errors() {
        // `soundfont158_damaged_files`: emptiness, garbage and every truncation are rejected.
        let bytes = font_bytes();
        assert_eq!(scan_font(b""), FontInfo::default());
        assert_eq!(scan_font(&vec![0u8; 100]), FontInfo::default());
        assert_eq!(locate(b"", true).error, "not a SoundFont (no RIFF sfbk header)");
        let mut bad_magic = bytes.clone();
        bad_magic[8..12].copy_from_slice(b"WAVE");
        assert!(!scan_font(&bad_magic).valid);
        // The C++ loop: every truncation is scanned without crashing, and few validate — a
        // cut landing on a whole-record boundary in the last (shdr) chunk still passes
        // locate's checks, in the C++ exactly as here, hence `< 50` and not `== 0`.
        let mut still_valid = 0usize;
        let mut len = 0usize;
        while len < bytes.len() {
            if scan_font(&bytes[..len]).valid {
                still_valid += 1;
            }
            len += 7;
        }
        assert!(still_valid < 50, "{still_valid} truncations must not validate");
        assert!(!scan_font(&bytes[..bytes.len() / 2]).valid);
        assert!(scan_font(&bytes).valid);

        // a renamed pdta chunk: the preset data is missing
        let mut no_phdr = bytes.clone();
        let at = find_id(&no_phdr, b"phdr");
        no_phdr[at] = b'X';
        assert_eq!(locate(&no_phdr, true).error, "incomplete SoundFont (preset data missing)");
        assert_eq!(scan_font(&no_phdr), FontInfo::default());

        // a bag index past the end of its children: damaged, in the C++'s words
        let mut bad_index = bytes.clone();
        let phdr = find_id(&bad_index, b"phdr") + 8;
        put_u16(&mut bad_index, phdr + 24, 9999); // presetBagNdx of the first preset
        assert_eq!(locate(&bad_index, true).error, "damaged SoundFont (preset data out of range)");
        assert!(!scan_font(&bad_index).valid);
    }

    #[test]
    fn preset_names_follow_clean20_and_the_font_name_inam_rules() {
        // clean20: non-printable -> '?', the rest to the first NUL, trailing spaces trimmed.
        let bytes = make_test_font(&[preset("A\u{1}B   ", 0, 0)], 1, 22050);
        let info = scan_font(&bytes);
        assert_eq!(info.presets[0].name, "A?B");

        // INAM stops at its NUL; without INAM the (valid) font has no name.
        let mut named = font_bytes();
        let inam = find_id(&named, b"INAM") + 8;
        named[inam..inam + 13].copy_from_slice(b"My Font\0trail");
        assert_eq!(scan_font(&named).name, "My Font");
        let mut unnamed = font_bytes();
        let at = find_id(&unnamed, b"INAM");
        unnamed[at + 3] = b'X';
        let info = scan_font(&unnamed);
        assert!(info.valid);
        assert_eq!(info.name, "");

        // ... and the name is capped at 256 bytes, as infoOf's loop bound.
        let mut d = font_bytes();
        d.extend(std::iter::repeat_n(b'x', 300));
        let mut c = locate(&d, true);
        assert!(c.ok);
        c.inam = Some((d.len() - 300, 300));
        assert_eq!(info_of(&c, &d).name.len(), 256);
    }

    #[test]
    fn version_major_comes_from_ifil_but_does_not_gate_the_scan() {
        let mut bytes = font_bytes();
        let ifil = find_id(&bytes, b"ifil") + 8;
        assert_eq!(locate(&bytes, true).version_major, 2); // the generated font's ifil 2.1
        put_u16(&mut bytes, ifil, 3);
        assert_eq!(locate(&bytes, true).version_major, 3);
        assert!(scan_font(&bytes).valid); // locate records it; infoOf never reads it
    }

    #[test]
    fn scan_font_file_delegates_sfz_paths_like_the_cpp() {
        // `Issues167oTests.inc`: scanFontFile on an .sfz is the SFZ scan — one preset named
        // after the file; no sampled region, invalid.
        let dir = temp_dir("sfz");
        let path = dir.join("Test Piano.sfz");
        std::fs::write(&path, "<region> sample=a440.wav key=60\n").unwrap();
        let info = scan_font_file(path.to_str().unwrap());
        assert!(info.valid);
        assert_eq!(info.name, "Test Piano");
        assert_eq!(info.presets, vec![PresetInfo { name: "Test Piano".into(), bank: 0, program: 0 }]);

        let empty = dir.join("empty.sfz");
        std::fs::write(&empty, "<region> lokey=1").unwrap();
        assert_eq!(scan_font_file(empty.to_str().unwrap()), FontInfo::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_font_file_rejects_missing_and_non_font_files() {
        assert_eq!(scan_font_file("/nonexistent/lynx/font.sf2"), FontInfo::default());
        let dir = temp_dir("bad");
        for (name, bytes) in [("empty.sf2", &b""[..]), ("short.sf2", &b"RIFF"[..]), ("wave.sf2", &b"RIFF\0\0\0\0WAVE"[..])] {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(scan_font_file(path.to_str().unwrap()), FontInfo::default(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
