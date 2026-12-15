//! UTF-8 file paths (round 190vi, issue #400): on Windows the narrow file APIs read a char path in the ANSI
//! code page, not UTF-8, so every path that leaves a string for the file system goes through here — on Windows
//! it becomes UTF-16, elsewhere the bytes stay as they are. Port of `core/Utf8Path.h`.

use std::fs::OpenOptions;
use std::path::PathBuf;

/// UTF-8 -> UTF-16 code units. Lenient: a byte that is not valid UTF-8 becomes U+FFFD (and only that byte is skipped).
pub fn wide(s: &[u8]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut i = 0usize;
    while i < s.len() {
        let c = s[i] as u32;
        let extra: i32 = if c < 0x80 {
            0
        } else if (0x80..0xC0).contains(&c) {
            -1
        } else if (0xC0..0xE0).contains(&c) {
            1
        } else if (0xE0..0xF0).contains(&c) {
            2
        } else if (0xF0..0xF8).contains(&c) {
            3
        } else {
            -1
        };
        let mut cp: u32 = if extra == 0 {
            c
        } else if extra == 1 {
            c & 0x1F
        } else if extra == 2 {
            c & 0x0F
        } else {
            c & 0x07
        };
        // (the C++ condition: `extra >= 0 && i + extra < s.size()`)
        let mut valid = extra >= 0 && i + (extra as usize) < s.len();
        let mut k = 1usize;
        while valid && (k as i32) <= extra {
            let b = s[i + k] as u32;
            valid = (0x80..0xC0).contains(&b);
            cp = (cp << 6) | (b & 0x3F);
            k += 1;
        }
        if !valid || cp > 0x10FFFF || (0xD800..=0xDFFF).contains(&cp) {
            out.push(0xFFFD);
            i += 1;
            continue;
        }
        i += extra as usize + 1;
        if cp >= 0x10000 {
            let cp = cp - 0x10000;
            out.push((0xD800 + (cp >> 10)) as u16);
            out.push((0xDC00 + (cp & 0x3FF)) as u16);
        } else {
            out.push(cp as u16);
        }
    }
    out
}

/// UTF-16 -> UTF-8 (a lone surrogate becomes U+FFFD).
pub fn utf8(w: &[u16]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(w.len());
    let mut i = 0usize;
    while i < w.len() {
        let mut cp = w[i] as u32;
        if (0xD800..=0xDBFF).contains(&cp) && i + 1 < w.len() && (0xDC00..=0xDFFF).contains(&(w[i + 1] as u32)) {
            cp = 0x10000 + ((cp - 0xD800) << 10) + ((w[i + 1] as u32) - 0xDC00);
            i += 1;
        } else if (0xD800..=0xDFFF).contains(&cp) {
            cp = 0xFFFD;
        }
        if cp < 0x80 {
            out.push(cp as u8);
        } else if cp < 0x800 {
            out.push((0xC0 | (cp >> 6)) as u8);
            out.push((0x80 | (cp & 0x3F)) as u8);
        } else if cp < 0x10000 {
            out.push((0xE0 | (cp >> 12)) as u8);
            out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
            out.push((0x80 | (cp & 0x3F)) as u8);
        } else {
            out.push((0xF0 | (cp >> 18)) as u8);
            out.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
            out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
            out.push((0x80 | (cp & 0x3F)) as u8);
        }
        i += 1;
    }
    out
}

/// A UTF-8 path as a `PathBuf` (UTF-16 on Windows, the bytes as they are elsewhere).
pub fn from_utf8(utf8_path: &[u8]) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_wide(&wide(utf8_path)))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(utf8_path.to_vec()))
    }
}

/// A `PathBuf` (or a part of one: file name, stem, extension) as UTF-8 bytes.
pub fn to_utf8(p: &std::path::Path) -> Vec<u8> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        utf8(p.as_os_str().encode_wide().collect::<Vec<u16>>().as_slice())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        p.as_os_str().as_bytes().to_vec()
    }
}

/// Open a UTF-8 path with a C `fopen` mode ("rb", "wb", "ab+", ...); `None` when it cannot be opened.
pub fn open_file(utf8_path: &[u8], mode: &str) -> Option<std::fs::File> {
    let mut opts = OpenOptions::new();
    let plus = mode.contains('+');
    match mode.as_bytes().first().copied() {
        Some(b'r') => {
            opts.read(true);
        }
        Some(b'w') => {
            opts.write(true).truncate(true).create(true);
        }
        Some(b'a') => {
            opts.write(true).append(true).create(true);
        }
        Some(b'x') => {
            opts.write(true).create_new(true);
        }
        _ => return None,
    }
    if plus && !mode.starts_with('r') {
        opts.read(true);
    }
    opts.open(from_utf8(utf8_path)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER_NAME: &[u8] = b"Frau unterm T\xc3\xbcrchlitz durchschieben \xc3\xa4\xc3\xb6\xc3\xbc \xc3\x9f \xc3\xa9 \xe4\xbe\x8b \xf0\x9f\x8e\xb5";

    // unicodepath190vi_utf8_paths_round_trip
    #[test]
    fn utf8_paths_round_trip() {
        assert_eq!(&to_utf8(&from_utf8(FOLDER_NAME)), FOLDER_NAME);
        assert_eq!(to_utf8(&from_utf8(b"plain.wav")), b"plain.wav".to_vec());
        let mut joined = b"/a/".to_vec();
        joined.extend_from_slice(FOLDER_NAME);
        joined.extend_from_slice(b"/x.wav");
        let p = from_utf8(&joined);
        assert_eq!(to_utf8(p.file_name().map(std::path::Path::new).unwrap_or(std::path::Path::new(""))), b"x.wav".to_vec());
        let parent = p.parent().unwrap();
        assert_eq!(to_utf8(std::path::Path::new(parent.file_name().unwrap())), FOLDER_NAME.to_vec());
        let stem_path = from_utf8(b"Fr\xc3\xbc\x68.wav");
        assert_eq!(to_utf8(std::path::Path::new(stem_path.file_stem().unwrap())), b"Fr\xc3\xbc\x68".to_vec());

        // UTF-16, the surrogate pair included (what _wfopen and the W functions get)
        let w = wide(b"T\xc3\xbc\xe4\xbe\x8b\xf0\x9f\x8e\xb5");
        assert_eq!(w, "Tü例🎵".encode_utf16().collect::<Vec<u16>>());
        // bytes that are not UTF-8 never throw: U+FFFD (the open fails cleanly)
        assert_eq!(wide(b"a\xffb"), vec![b'a' as u16, 0xFFFD, b'b' as u16]);
        assert_eq!(utf8(&wide(b"a\xffb")), "a\u{fffd}b".as_bytes().to_vec());
        // utf16 -> utf8: a lone surrogate becomes U+FFFD, a pair decodes
        assert_eq!(utf8(&[0xD800, b'a' as u16]), "\u{fffd}a".as_bytes().to_vec());
        assert_eq!(utf8(&"Tü例🎵".encode_utf16().collect::<Vec<u16>>()), b"T\xc3\xbc\xe4\xbe\x8b\xf0\x9f\x8e\xb5".to_vec());
        // a truncated sequence: each leftover byte is its own replacement
        assert_eq!(wide(b"\xe4\xbe"), vec![0xFFFD, 0xFFFD]);
        // round trip of the folder name through wide/utf8
        assert_eq!(utf8(&wide(FOLDER_NAME)), FOLDER_NAME.to_vec());
    }

    // unicodepath190vi_writers_in_a_unicode_folder (the openFile part)
    #[test]
    fn open_file_in_a_unicode_folder() {
        let dir = std::env::temp_dir().join(format!("lynx-utf8path-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = dir.join(std::str::from_utf8(FOLDER_NAME).unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let path_bytes = to_utf8(&folder.join("例.txt"));
        {
            use std::io::Write;
            let mut f = open_file(&path_bytes, "wb").expect("wb opens");
            f.write_all(b"ok").unwrap();
        }
        let mut back = String::new();
        {
            use std::io::Read;
            let mut f = open_file(&path_bytes, "rb").expect("rb opens");
            f.read_to_string(&mut back).unwrap();
        }
        assert_eq!(back, "ok");
        assert!(open_file(&path_bytes, "xb").is_none()); // exclusive create: it exists
        assert!(open_file(b"/nonexistent-lynx-dir/x.txt", "rb").is_none());
        assert!(open_file(&path_bytes, "zb").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
