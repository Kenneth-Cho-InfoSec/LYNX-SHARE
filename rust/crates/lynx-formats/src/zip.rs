//! Port of src/core/ZipLite.cpp: a small ZIP reader and writer (the container of DAWproject files).
//!
//! Reading: the central directory (found from the end-of-central-directory record, ZIP64 records and extra fields
//! included), entries stored (method 0) or deflated (method 8), each one's CRC-32 checked. Writing: every entry
//! stored (method 0), names flagged UTF-8, a fixed date so the same input always gives the same bytes.

use crate::gzip;
use crate::inflate::inflate_zlib;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const END_SIG: u32 = 0x0605_4b50;
const END64_LOCATOR_SIG: u32 = 0x0706_4b50;
const END64_SIG: u32 = 0x0606_4b50;

fn le16(p: &[u8]) -> u16 {
    p[0] as u16 | ((p[1] as u16) << 8)
}
fn le32(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8) | ((p[2] as u32) << 16) | ((p[3] as u32) << 24)
}
fn le64(p: &[u8]) -> u64 {
    le32(p) as u64 | ((le32(&p[4..]) as u64) << 32)
}

fn put16(out: &mut Vec<u8>, v: u32) {
    out.push(v as u8);
    out.push((v >> 8) as u8);
}
fn put32(out: &mut Vec<u8>, v: u32) {
    put16(out, v & 0xFFFF);
    put16(out, v >> 16);
}

fn normalised(name: &str) -> String {
    let mut s = name.replace('\\', "/");
    while s.starts_with("./") {
        s.drain(0..2);
    }
    while s.starts_with('/') {
        s.remove(0);
    }
    s.make_ascii_lowercase();
    s
}

pub fn is_zip(data: &[u8]) -> bool {
    data.len() >= 22 && (le32(data) == LOCAL_SIG || le32(data) == END_SIG)
}

#[derive(Clone, Default)]
pub struct EntryInfo {
    pub name: String, // as stored ('/' separated)
    pub method: u16,  // 0 stored, 8 deflated
    pub flags: u16,
    pub crc: u32,
    pub compressed_size: u64,
    pub size: u64,
    pub local_offset: u64,
}

impl EntryInfo {
    pub fn is_directory(&self) -> bool {
        self.name.ends_with('/')
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    list: Vec<EntryInfo>,
}

impl<'a> Reader<'a> {
    /// Reads the central directory. `Err` for anything that is not a readable archive.
    pub fn open(data: &'a [u8]) -> Result<Self, String> {
        let mut reader = Reader { bytes: data, list: Vec::new() };
        reader.read()?;
        Ok(reader)
    }

    fn read(&mut self) -> Result<(), String> {
        let data = self.bytes;
        let size = data.len();
        if size < 22 {
            return Err("not a ZIP archive (too short)".into());
        }
        // the end record: the last signature within the comment's reach
        let lowest = if size >= 22 + 65535 { size - 22 - 65535 } else { 0 };
        let mut end_at = None;
        let mut i = size - 22 + 1;
        while i > lowest {
            i -= 1;
            if i + 4 <= size && le32(&data[i..]) == END_SIG && i + 22 + le16(&data[i + 20..]) as usize <= size {
                end_at = Some(i);
                break;
            }
        }
        let Some(end_at) = end_at else {
            return Err("not a ZIP archive (no end of central directory)".into());
        };
        let e = &data[end_at..];
        if le16(&e[4..]) != 0 || le16(&e[6..]) != 0 {
            return Err("multi-disk ZIP archives are not supported".into());
        }
        let mut count = le16(&e[10..]) as u64;
        let mut dir_size = le32(&e[12..]) as u64;
        let mut dir_offset = le32(&e[16..]) as u64;
        if count == 0xFFFF || dir_size == 0xFFFF_FFFF || dir_offset == 0xFFFF_FFFF {
            // ZIP64: the locator sits right before the end record and points at the ZIP64 end record
            if end_at < 20 || le32(&data[end_at - 20..]) != END64_LOCATOR_SIG {
                return Err("ZIP64 archive without its locator".into());
            }
            let at = le64(&data[end_at - 20 + 8..]);
            let at = at as usize;
            if at > size || size - at < 56 || le32(&data[at..]) != END64_SIG {
                return Err("ZIP64 end record missing".into());
            }
            count = le64(&data[at + 32..]);
            dir_size = le64(&data[at + 40..]);
            dir_offset = le64(&data[at + 48..]);
        }
        if dir_offset > size as u64 || dir_size > size as u64 - dir_offset {
            return Err("central directory outside the file".into());
        }
        if count > dir_size / 46 + 1 {
            return Err("central directory too short for its entries".into());
        }
        let mut pos = dir_offset as usize;
        let dir_end = (dir_offset + dir_size) as usize;
        self.list.reserve(count as usize);
        for _ in 0..count {
            if pos + 46 > dir_end || le32(&data[pos..]) != CENTRAL_SIG {
                return Err("corrupt central directory".into());
            }
            let c = &data[pos..];
            let mut info = EntryInfo {
                flags: le16(&c[8..]),
                method: le16(&c[10..]),
                crc: le32(&c[16..]),
                compressed_size: le32(&c[20..]) as u64,
                size: le32(&c[24..]) as u64,
                local_offset: le32(&c[42..]) as u64,
                name: String::new(),
            };
            let name_len = le16(&c[28..]) as usize;
            let extra_len = le16(&c[30..]) as usize;
            let comment_len = le16(&c[32..]) as usize;
            if pos + 46 + name_len + extra_len + comment_len > dir_end {
                return Err("corrupt central directory entry".into());
            }
            info.name = String::from_utf8_lossy(&c[46..46 + name_len]).into_owned();
            // ZIP64 extra field: the 64-bit values of the fields saturated above, in their order
            let x = &c[46 + name_len..46 + name_len + extra_len];
            let mut q = 0usize;
            while q + 4 <= extra_len {
                let id = le16(&x[q..]);
                let n = le16(&x[q + 2..]) as usize;
                if q + 4 + n > extra_len {
                    break;
                }
                if id == 0x0001 {
                    let mut r = q + 4;
                    let mut take = |v: &mut u64| {
                        if *v == 0xFFFF_FFFF && r + 8 <= q + 4 + n {
                            *v = le64(&x[r..]);
                            r += 8;
                        }
                    };
                    take(&mut info.size);
                    take(&mut info.compressed_size);
                    take(&mut info.local_offset);
                }
                q += 4 + n;
            }
            self.list.push(info);
            pos += 46 + name_len + extra_len + comment_len;
        }
        Ok(())
    }

    pub fn entries(&self) -> &[EntryInfo] {
        &self.list
    }

    /// The entry named `name` (exact match first, then ignoring case and '\\' vs '/', a leading "./" or '/').
    pub fn find(&self, name: &str) -> Option<usize> {
        if let Some(i) = self.list.iter().position(|e| e.name == name) {
            return Some(i);
        }
        let want = normalised(name);
        self.list.iter().position(|e| normalised(&e.name) == want)
    }

    /// The uncompressed bytes of entry `index`.
    pub fn extract(&self, index: usize, max_size: usize) -> Result<Vec<u8>, String> {
        let Some(e) = self.list.get(index) else { return Err("no such entry".into()) };
        if e.flags & 1 != 0 {
            return Err(format!("encrypted entry: {}", e.name));
        }
        if e.size > max_size as u64 {
            return Err(format!("entry too large: {}", e.name));
        }
        let length = self.bytes.len();
        let local = e.local_offset as usize;
        if local > length || length - local < 30 || le32(&self.bytes[local..]) != LOCAL_SIG {
            return Err(format!("corrupt local header: {}", e.name));
        }
        let h = &self.bytes[local..];
        let start = local + 30 + le16(&h[26..]) as usize + le16(&h[28..]) as usize;
        if start > length || e.compressed_size > (length - start) as u64 {
            return Err(format!("truncated entry: {}", e.name));
        }
        let p = &self.bytes[start..];
        let out = if e.method == 0 {
            if e.compressed_size != e.size {
                return Err(format!("stored entry with two sizes: {}", e.name));
            }
            p[..e.size as usize].to_vec()
        } else if e.method == 8 {
            let inflated = inflate_zlib(
                &p[..e.compressed_size as usize],
                true,
                std::cmp::min(max_size as u64, e.size) as usize,
            );
            match inflated {
                Some(v) if v.len() as u64 == e.size => v,
                _ => return Err(format!("corrupt deflated data: {}", e.name)),
            }
        } else {
            return Err(format!("unsupported compression method {}: {}", e.method, e.name));
        };
        if gzip::crc32(&out, 0) != e.crc {
            return Err(format!("CRC mismatch: {}", e.name));
        }
        Ok(out)
    }

    /// The uncompressed bytes of the entry named `name`.
    pub fn extract_name(&self, name: &str, max_size: usize) -> Result<Vec<u8>, String> {
        match self.find(name) {
            Some(i) => self.extract(i, max_size),
            None => Err(format!("no entry {name}")),
        }
    }
}

pub struct NewEntry {
    pub name: String,
    pub data: Vec<u8>,
}

/// The archive of `entries` (stored, in order). `Err` when it would need ZIP64 or a name is empty or too long.
pub fn write(entries: &[NewEntry]) -> Result<Vec<u8>, String> {
    const DOS_TIME: u32 = 0;
    const DOS_DATE: u32 = (0 << 9) | (1 << 5) | 1; // 1980-01-01 00:00
    const UTF8_FLAG: u16 = 0x0800;
    let mut out: Vec<u8> = Vec::new();
    let mut dir: Vec<u8> = Vec::new();
    if entries.len() >= 0xFFFF {
        return Err("too many entries for a ZIP archive without ZIP64".into());
    }
    let mut total: u64 = 0;
    for e in entries {
        total += 30 + 46 + 2 * e.name.len() as u64 + e.data.len() as u64;
    }
    if total + 22 >= 0xFFFF_FFFF {
        return Err("archive too large for a ZIP archive without ZIP64".into());
    }
    out.reserve(total as usize + 22);
    for e in entries {
        if e.name.is_empty() || e.name.len() > 0xFFFF {
            return Err("bad entry name".into());
        }
        let crc = gzip::crc32(&e.data, 0);
        let offset = out.len() as u32;
        let size = e.data.len() as u32;
        put32(&mut out, LOCAL_SIG);
        put16(&mut out, 20); // version needed: 2.0
        put16(&mut out, UTF8_FLAG as u32);
        put16(&mut out, 0); // stored
        put16(&mut out, DOS_TIME);
        put16(&mut out, DOS_DATE);
        put32(&mut out, crc);
        put32(&mut out, size);
        put32(&mut out, size);
        put16(&mut out, e.name.len() as u32);
        put16(&mut out, 0);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.data);

        put32(&mut dir, CENTRAL_SIG);
        put16(&mut dir, 20); // made by: MS-DOS / FAT, 2.0
        put16(&mut dir, 20);
        put16(&mut dir, UTF8_FLAG as u32);
        put16(&mut dir, 0);
        put16(&mut dir, DOS_TIME);
        put16(&mut dir, DOS_DATE);
        put32(&mut dir, crc);
        put32(&mut dir, size);
        put32(&mut dir, size);
        put16(&mut dir, e.name.len() as u32);
        put16(&mut dir, 0); // extra
        put16(&mut dir, 0); // comment
        put16(&mut dir, 0); // disk
        put16(&mut dir, 0); // internal attributes
        put32(&mut dir, 0); // external attributes
        put32(&mut dir, offset);
        dir.extend_from_slice(e.name.as_bytes());
    }
    let dir_offset = out.len() as u32;
    out.extend_from_slice(&dir);
    put32(&mut out, END_SIG);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, entries.len() as u32);
    put16(&mut out, entries.len() as u32);
    put32(&mut out, dir.len() as u32);
    put32(&mut out, dir_offset);
    put16(&mut out, 0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let entries: Vec<NewEntry> = files.iter().map(|(n, d)| NewEntry { name: n.to_string(), data: d.to_vec() }).collect();
        write(&entries).unwrap()
    }

    #[test]
    fn round_trip() {
        let big: Vec<u8> = (0..70000usize).map(|i| (i * 7 + (i >> 9)) as u8).collect();
        let bytes = zip_of(&[
            ("project.xml", b"<Project/>"),
            ("empty.bin", &[]),
            ("audio/Ação 1.wav", &big),
            ("plugins/a/b.fxp", &[1, 2, 3]),
        ]);
        assert!(is_zip(&bytes));
        let z = Reader::open(&bytes).unwrap();
        assert_eq!(z.entries().len(), 4);
        assert_eq!(z.entries()[2].name, "audio/Ação 1.wav");
        assert_eq!(z.entries()[2].size, big.len() as u64);
        assert_eq!(z.entries()[2].method, 0);
        assert_eq!(z.extract_name("project.xml", usize::MAX).unwrap(), b"<Project/>");
        assert!(z.extract_name("empty.bin", usize::MAX).unwrap().is_empty());
        assert_eq!(z.extract_name("audio/Ação 1.wav", usize::MAX).unwrap(), big);
        // names: '\' and case and a leading "./" are forgiven; a missing one is an error
        assert_eq!(z.find("PLUGINS\\a\\B.FXP"), Some(3));
        assert_eq!(z.find("./project.xml"), Some(0));
        assert_eq!(z.find("nope"), None);
        assert!(z.extract_name("nope", usize::MAX).is_err());
        // the same input always gives the same bytes (fixed dates)
        assert_eq!(
            zip_of(&[
                ("project.xml", b"<Project/>"),
                ("empty.bin", &[]),
                ("audio/Ação 1.wav", &big),
                ("plugins/a/b.fxp", &[1, 2, 3]),
            ]),
            bytes
        );

        // a flipped byte in an entry's data: the CRC catches it
        let mut bad = bytes.clone();
        bad[30 + "project.xml".len() + 2] ^= 0x20;
        let b = Reader::open(&bad).unwrap();
        let err = b.extract_name("project.xml", usize::MAX).unwrap_err();
        assert!(err.contains("CRC"), "{err}");
        // truncated: no end record
        assert!(Reader::open(&bytes[..bytes.len() / 2]).is_err());
        assert!(!is_zip(&bytes[..10]));
    }

    #[test]
    fn deflated_entries_from_another_writer() {
        // A ZIP Python's zipfile wrote with DEFLATE (project.xml and notes/a.txt)
        let deflated: &[u8] = &[
            0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xa2, 0x62, 0x70, 0x5d, 0x14, 0xd1, 0x2b, 0x24, 0x77, 0x00,
            0x00, 0x00, 0x9e, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00, 0x70, 0x72, 0x6f, 0x6a, 0x65, 0x63, 0x74, 0x2e, 0x78, 0x6d,
            0x6c, 0xb3, 0xb1, 0xaf, 0xc8, 0xcd, 0x51, 0x28, 0x4b, 0x2d, 0x2a, 0xce, 0xcc, 0xcf, 0xb3, 0x55, 0x32, 0xd4, 0x33, 0x50,
            0xb2, 0xb7, 0xe3, 0xb2, 0x09, 0x28, 0xca, 0xcf, 0x4a, 0x4d, 0x2e, 0x41, 0x95, 0xb0, 0xb3, 0x71, 0x2c, 0x28, 0xc8, 0xc9,
            0x4c, 0x4e, 0x2c, 0x01, 0x0a, 0x29, 0xe4, 0x25, 0xe6, 0xa6, 0xda, 0x2a, 0xb9, 0xa4, 0xa6, 0xe5, 0x24, 0x96, 0xa4, 0xa6,
            0x28, 0x21, 0x29, 0x55, 0xd2, 0xb7, 0xb3, 0x09, 0x29, 0x4a, 0xcc, 0x2b, 0x2e, 0xc8, 0x2f, 0x2a, 0x01, 0x32, 0x53, 0x73,
            0x0b, 0xf2, 0x15, 0x32, 0x53, 0x6c, 0x95, 0x4a, 0x94, 0x14, 0x4a, 0xf3, 0x32, 0x4b, 0x6c, 0x95, 0x92, 0x0a, 0x72, 0x81,
            0x1a, 0x12, 0x73, 0x4a, 0x81, 0x26, 0x58, 0x5a, 0x82, 0xd4, 0xeb, 0x23, 0x69, 0xd0, 0x87, 0xda, 0x6e, 0xc7, 0x05, 0x00,
            0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xa2, 0x62, 0x70, 0x5d, 0x57, 0x37, 0x62, 0x85, 0x0b, 0x00,
            0x00, 0x00, 0x23, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00, 0x6e, 0x6f, 0x74, 0x65, 0x73, 0x2f, 0x61, 0x2e, 0x74, 0x78,
            0x74, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0xc0, 0x47, 0x02, 0x00, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00,
            0x00, 0x00, 0x08, 0x00, 0xa2, 0x62, 0x70, 0x5d, 0x14, 0xd1, 0x2b, 0x24, 0x77, 0x00, 0x00, 0x00, 0x9e, 0x00, 0x00, 0x00,
            0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x70, 0x72,
            0x6f, 0x6a, 0x65, 0x63, 0x74, 0x2e, 0x78, 0x6d, 0x6c, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x08,
            0x00, 0xa2, 0x62, 0x70, 0x5d, 0x57, 0x37, 0x62, 0x85, 0x0b, 0x00, 0x00, 0x00, 0x23, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x01, 0xa0, 0x00, 0x00, 0x00, 0x6e, 0x6f, 0x74, 0x65, 0x73,
            0x2f, 0x61, 0x2e, 0x74, 0x78, 0x74, 0x50, 0x4b, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x72, 0x00,
            0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let d = Reader::open(deflated).unwrap();
        assert_eq!(d.entries().len(), 2);
        assert_eq!(d.entries()[0].method, 8);
        assert_eq!(d.extract_name("notes/a.txt", usize::MAX).unwrap(), b"hello hello hello hello hello hello");
        let project = d.extract_name("project.xml", usize::MAX).unwrap();
        assert!(String::from_utf8_lossy(&project).contains("<Application name=\"Deflated\""));
    }
}
