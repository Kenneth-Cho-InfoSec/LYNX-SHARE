//! APEv2 / ID3v1 tag loading (`tags.c: load_tag`, `wavpack_local.h` structs).
//!
//! Slice port of `load_tag`: search order is (1) APEv2 footer at EOF,
//! (2) APEv2 footer just before an ID3v1 tag at EOF (falling back to the
//! ID3v1 tag), (3) APEv2 header at the start of the file. Item layout inside
//! the tag follows the APEv2 standard (`key\0`, value size, item flags,
//! value), which is how the loaded bytes are structured; the vendored tree
//! does not include `tag_utils.c`, so key lookup semantics follow the spec.

/// `sizeof (APE_Tag_Hdr)`.
pub const APE_TAG_HEADER_LEN: usize = 32;
/// `sizeof (ID3_Tag)`.
pub const ID3_TAG_LEN: usize = 128;
/// `APE_TAG_MAX_LENGTH`.
pub const APE_TAG_MAX_LENGTH: i32 = 1024 * 1024 * 16;
pub const APE_TAG_TYPE_BINARY: u32 = 0x1;
pub const APE_TAG_THIS_IS_HEADER: u32 = 0x2000_0000;
pub const APE_TAG_CONTAINS_HEADER: u32 = 0x8000_0000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApeTagHeader {
    pub version: i32,
    pub length: i32,
    pub item_count: i32,
    pub flags: u32,
}

fn parse_ape_header(buf: &[u8]) -> Option<ApeTagHeader> {
    if buf.len() < APE_TAG_HEADER_LEN || &buf[0..8] != b"APETAGEX" {
        return None;
    }
    let le = |off: usize| i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
    Some(ApeTagHeader {
        version: le(8),
        length: le(12),
        item_count: le(16),
        flags: le(20) as u32,
    })
}

/// Validity conditions from `load_tag` (before the tag bytes are read).
fn ape_header_valid(hdr: &ApeTagHeader) -> bool {
    hdr.version == 2000
        && hdr.item_count != 0
        && hdr.length > APE_TAG_HEADER_LEN as i32
        && hdr.length <= APE_TAG_MAX_LENGTH
}

/// ID3v1 tag (128 bytes at EOF). Fields are the raw fixed-width slices per
/// `ID3_Tag` in `wavpack_local.h`, trailing NUL/space padding trimmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Id3Tag<'a> {
    pub raw: &'a [u8],
}

fn trim_field(field: &[u8]) -> &[u8] {
    let mut end = field.len();
    while end > 0 && (field[end - 1] == 0 || field[end - 1] == b' ') {
        end -= 1;
    }
    &field[..end]
}

impl<'a> Id3Tag<'a> {
    pub fn title(&self) -> &'a [u8] {
        trim_field(&self.raw[3..33])
    }
    pub fn artist(&self) -> &'a [u8] {
        trim_field(&self.raw[33..63])
    }
    pub fn album(&self) -> &'a [u8] {
        trim_field(&self.raw[63..93])
    }
    pub fn year(&self) -> &'a [u8] {
        trim_field(&self.raw[93..97])
    }
    pub fn comment(&self) -> &'a [u8] {
        trim_field(&self.raw[97..127])
    }
    pub fn genre(&self) -> u8 {
        self.raw[127]
    }
}

/// One APEv2 item: NUL-terminated key, then value size and item flags
/// (u32 LE each), then the value bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApeItem<'a> {
    pub key: &'a [u8],
    pub flags: u32,
    pub value: &'a [u8],
}

/// Parse items from a tag body. Stops at the first malformed item
/// (unterminated key, truncated size/flags or value), keeping prior items.
pub fn parse_ape_items(data: &[u8]) -> Vec<ApeItem<'_>> {
    let mut items = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let Some(nul) = data[pos..].iter().position(|&b| b == 0) else {
            break;
        };
        let key = &data[pos..pos + nul];
        let meta = pos + nul + 1;
        if meta + 8 > data.len() {
            break;
        }
        let value_size = u32::from_le_bytes([
            data[meta],
            data[meta + 1],
            data[meta + 2],
            data[meta + 3],
        ]) as usize;
        let flags = u32::from_le_bytes([
            data[meta + 4],
            data[meta + 5],
            data[meta + 6],
            data[meta + 7],
        ]);
        let vstart = meta + 8;
        let Some(vend) = vstart.checked_add(value_size) else {
            break;
        };
        if vend > data.len() {
            break;
        }
        items.push(ApeItem {
            key,
            flags,
            value: &data[vstart..vend],
        });
        pos = vend;
    }
    items
}

/// The loaded tag (`M_Tag`): at most one of the two kinds is populated,
/// because `load_tag` clears the ID3v1 tag when an APEv2 tag is found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadedTag<'a> {
    pub id3: Option<Id3Tag<'a>>,
    pub ape_header: Option<ApeTagHeader>,
    /// Item bytes after the first APE header (`ape_tag_data`): the tag
    /// length minus its 32-byte header/footer.
    pub ape_data: &'a [u8],
    pub tag_begins_file: bool,
    /// `tag_file_pos`: offset from EOF (negative) of the tag start for
    /// footer-found tags; 0 for header-found tags, as in C.
    pub tag_file_pos: i64,
}

impl<'a> LoadedTag<'a> {
    /// `valid_tag()`: `b'A'` for APEv2, `b'T'` for ID3v1, 0 for none.
    pub fn valid_tag(&self) -> u8 {
        if self.ape_header.is_some() {
            b'A'
        } else if self.id3.is_some() {
            b'T'
        } else {
            0
        }
    }

    /// `editable_tag()`.
    pub fn editable_tag(&self) -> bool {
        !self.tag_begins_file
    }

    /// `free_tag()` from `tags.c`: release the APE tag data buffer.
    /// C frees only `ape_tag_data` (setting it NULL); the header struct,
    /// any ID3v1 tag and `tag_begins_file` are left untouched, so
    /// `valid_tag()` still reports the loaded kind while the item
    /// getters find nothing. Idempotent.
    pub fn free_tag(&mut self) {
        self.ape_data = &[];
    }

    pub fn items(&self) -> Vec<ApeItem<'a>> {
        parse_ape_items(self.ape_data)
    }

    /// First item whose key matches (ASCII case-insensitive, per APEv2).
    pub fn get(&self, key: &[u8]) -> Option<&'a [u8]> {
        self.items()
            .into_iter()
            .find(|item| item.key.eq_ignore_ascii_case(key))
            .map(|item| item.value)
    }

    // --- Slice semantics for `WavpackGetTagItem*` family (`tag_utils.c`,
    // absent from the vendored tree). Derived from the in-repo layouts:
    // APEv2 item flags (`APE_TAG_TYPE_BINARY` in `wavpack_local.h`) split
    // items into text/binary classes, and the ID3v1 struct fields map to
    // the canonical keys Title/Artist/Album/Year/Comment in struct order
    // (empty fields skipped; the genre byte has no in-repo name table, so
    // it is not exposed as an item). Counts follow the parsed items, not
    // the header `item_count`, matching a slice walk over the tag data.

    fn id3_items(&self) -> Vec<ApeItem<'a>> {
        let Some(id3) = self.id3 else {
            return Vec::new();
        };
        let fields: [(&'static [u8], &'a [u8]); 5] = [
            (b"Title", id3.title()),
            (b"Artist", id3.artist()),
            (b"Album", id3.album()),
            (b"Year", id3.year()),
            (b"Comment", id3.comment()),
        ];
        fields
            .into_iter()
            .filter(|&(_, value)| !value.is_empty())
            .map(|(key, value)| ApeItem {
                key,
                flags: 0,
                value,
            })
            .collect()
    }

    /// Items of one class (`binary` = `APE_TAG_TYPE_BINARY` items), in
    /// file order. For ID3v1 tags the text class is the struct fields.
    pub fn items_in_class(&self, binary: bool) -> Vec<ApeItem<'a>> {
        if self.ape_header.is_some() {
            self.items()
                .into_iter()
                .filter(|item| (item.flags & APE_TAG_TYPE_BINARY != 0) == binary)
                .collect()
        } else if binary {
            Vec::new()
        } else {
            self.id3_items()
        }
    }

    /// `WavpackGetNumTagItems` (`binary=false`) /
    /// `WavpackGetNumBinaryTagItems` (`binary=true`).
    pub fn num_tag_items(&self, binary: bool) -> usize {
        self.items_in_class(binary).len()
    }

    /// `WavpackGetTagItem` / `WavpackGetBinaryTagItem`: first value in the
    /// class whose key matches (ASCII case-insensitive).
    pub fn get_tag_item(&self, key: &[u8], binary: bool) -> Option<&'a [u8]> {
        self.items_in_class(binary)
            .into_iter()
            .find(|item| item.key.eq_ignore_ascii_case(key))
            .map(|item| item.value)
    }

    /// `WavpackGetTagItemIndexed` / `WavpackGetBinaryTagItemIndexed`:
    /// the `index`-th item (0-based) of the class, in file order.
    pub fn get_tag_item_indexed(&self, index: usize, binary: bool) -> Option<ApeItem<'a>> {
        self.items_in_class(binary).into_iter().nth(index)
    }
}

enum ApeOutcome<'a> {
    Found(LoadedTag<'a>),
    /// Descriptor present but the tag it describes is broken: C returns
    /// FALSE at once (`CLEAR (*m_tag); return FALSE`) without fallbacks.
    HardFail,
    Miss,
}

/// Try the APE descriptor at `desc_pos` describing the tag area ending at
/// `tag_area_end` (mirrors the reader positioning in `load_tag`).
fn ape_from_descriptor<'a>(
    data: &'a [u8],
    desc_pos: usize,
    tag_area_end: usize,
    id3_present: bool,
    begins_file: bool,
) -> ApeOutcome<'a> {
    let Some(hdr) = data
        .get(desc_pos..desc_pos + APE_TAG_HEADER_LEN)
        .and_then(parse_ape_header)
    else {
        return ApeOutcome::Miss;
    };
    if !ape_header_valid(&hdr) {
        return ApeOutcome::Miss;
    }
    let length = hdr.length as usize;

    if hdr.flags & APE_TAG_THIS_IS_HEADER != 0 {
        let start = desc_pos + APE_TAG_HEADER_LEN;
        let Some(items) = start
            .checked_add(length - APE_TAG_HEADER_LEN)
            .and_then(|end| data.get(start..end))
        else {
            return ApeOutcome::HardFail;
        };
        return ApeOutcome::Found(LoadedTag {
            ape_header: Some(hdr),
            ape_data: items,
            tag_begins_file: begins_file,
            ..Default::default()
        });
    }

    // Footer: the tag (items, plus header when flagged) precedes it.
    let contains_header = hdr.flags & APE_TAG_CONTAINS_HEADER != 0;
    let Some(mut start) = tag_area_end
        .checked_sub(length + if contains_header { APE_TAG_HEADER_LEN } else { 0 })
    else {
        return ApeOutcome::HardFail;
    };
    let mut header = hdr;
    if contains_header {
        let Some(hdr2) = data
            .get(start..start + APE_TAG_HEADER_LEN)
            .and_then(parse_ape_header)
        else {
            return ApeOutcome::HardFail;
        };
        if hdr2.version != hdr.version
            || hdr2.item_count != hdr.item_count
            || hdr2.length != hdr.length
        {
            return ApeOutcome::HardFail;
        }
        header = hdr2; // C replaces the footer image with the header image
        start += APE_TAG_HEADER_LEN;
    }
    let Some(items) = start
        .checked_add(length - APE_TAG_HEADER_LEN)
        .and_then(|end| data.get(start..end))
    else {
        return ApeOutcome::HardFail;
    };
    let file_pos = -((if id3_present { ID3_TAG_LEN } else { 0 }) as i64
        + length as i64
        + if contains_header {
            APE_TAG_HEADER_LEN as i64
        } else {
            0
        });
    ApeOutcome::Found(LoadedTag {
        ape_header: Some(header),
        ape_data: items,
        tag_begins_file: begins_file,
        tag_file_pos: file_pos,
        ..Default::default()
    })
}

/// `load_tag()` over a complete in-memory file. Returns `None` when no
/// valid tag is present (or a located tag is corrupt, per C hard failures).
pub fn load_tag(data: &[u8]) -> Option<LoadedTag<'_>> {
    let len = data.len();

    // Case 1: APEv2 footer at EOF.
    if len >= APE_TAG_HEADER_LEN {
        match ape_from_descriptor(data, len - APE_TAG_HEADER_LEN, len, false, false) {
            ApeOutcome::Found(tag) => return Some(tag),
            ApeOutcome::HardFail => return None,
            ApeOutcome::Miss => {}
        }
    }

    // Case 2: ID3v1 at EOF, with an APEv2 footer immediately before it.
    let id3 = if len >= ID3_TAG_LEN && &data[len - ID3_TAG_LEN..len - ID3_TAG_LEN + 3] == b"TAG" {
        Some(Id3Tag {
            raw: &data[len - ID3_TAG_LEN..],
        })
    } else {
        None
    };
    if let Some(id3) = id3 {
        if len >= ID3_TAG_LEN + APE_TAG_HEADER_LEN {
            let desc = len - ID3_TAG_LEN - APE_TAG_HEADER_LEN;
            match ape_from_descriptor(data, desc, len - ID3_TAG_LEN, true, false) {
                ApeOutcome::Found(tag) => return Some(tag),
                ApeOutcome::HardFail => return None,
                ApeOutcome::Miss => {}
            }
        }
        // Settle for the ID3v1 tag (C clears the APE header image).
        return Some(LoadedTag {
            id3: Some(id3),
            tag_file_pos: -(ID3_TAG_LEN as i64),
            ..Default::default()
        });
    }

    // Case 3: APEv2 header at the beginning of the file.
    match ape_from_descriptor(data, 0, len, false, true) {
        ApeOutcome::Found(tag) => Some(tag),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ape_header(version: i32, length: i32, items: i32, flags: u32) -> [u8; 32] {
        let mut h = [0u8; 32];
        h[0..8].copy_from_slice(b"APETAGEX");
        h[8..12].copy_from_slice(&version.to_le_bytes());
        h[12..16].copy_from_slice(&length.to_le_bytes());
        h[16..20].copy_from_slice(&items.to_le_bytes());
        h[20..24].copy_from_slice(&flags.to_le_bytes());
        h
    }

    fn ape_item(key: &[u8], flags: u32, value: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(key);
        v.push(0);
        v.extend((value.len() as u32).to_le_bytes());
        v.extend(flags.to_le_bytes());
        v.extend(value);
        v
    }

    fn sample_items() -> Vec<u8> {
        let mut v = ape_item(b"Title", 0, b"Hello");
        v.extend(ape_item(b"Artist", 0, b"Someone"));
        v
    }

    /// [prefix][items][footer] with footer flags as given.
    fn footer_tag(prefix: &[u8], items: &[u8], count: i32, flags: u32, with_header: bool) -> Vec<u8> {
        let length = (items.len() + APE_TAG_HEADER_LEN) as i32;
        let mut v = prefix.to_vec();
        if with_header {
            v.extend(ape_header(2000, length, count, APE_TAG_THIS_IS_HEADER));
        }
        v.extend(items);
        v.extend(ape_header(2000, length, count, flags));
        v
    }

    fn id3_tag(title: &str) -> Vec<u8> {
        let mut v = vec![0u8; ID3_TAG_LEN];
        v[0..3].copy_from_slice(b"TAG");
        v[3..3 + title.len()].copy_from_slice(title.as_bytes());
        v[93..97].copy_from_slice(b"1999");
        v[127] = 17;
        v
    }

    #[test]
    fn footer_only_tag_loads_items() {
        let items = sample_items();
        let data = footer_tag(b"wvpk-audio-bytes", &items, 2, 0, false);
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        assert!(tag.editable_tag());
        assert_eq!(tag.ape_data, items.as_slice());
        let hdr = tag.ape_header.unwrap();
        assert_eq!(hdr.version, 2000);
        assert_eq!(hdr.item_count, 2);
        assert_eq!(hdr.length as usize, items.len() + 32);
        assert_eq!(tag.tag_file_pos, -((items.len() + 32) as i64));

        let parsed = tag.items();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].key, b"Title");
        assert_eq!(parsed[0].value, b"Hello");
        assert_eq!(parsed[1].key, b"Artist");
        assert_eq!(tag.get(b"title"), Some(b"Hello".as_slice()));
        assert_eq!(tag.get(b"ARTIST"), Some(b"Someone".as_slice()));
        assert_eq!(tag.get(b"Missing"), None);
    }

    #[test]
    fn header_and_footer_tag_uses_header_image() {
        let items = sample_items();
        let data = footer_tag(
            b"audio",
            &items,
            2,
            APE_TAG_CONTAINS_HEADER,
            true,
        );
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        let hdr = tag.ape_header.unwrap();
        assert_ne!(hdr.flags & APE_TAG_THIS_IS_HEADER, 0); // header image wins
        assert_eq!(tag.ape_data, items.as_slice());
        assert_eq!(
            tag.tag_file_pos,
            -((items.len() + 32 + 32) as i64)
        );
    }

    #[test]
    fn header_at_file_start_is_read_only() {
        let items = sample_items();
        let length = (items.len() + 32) as i32;
        let mut data = ape_header(2000, length, 2, APE_TAG_THIS_IS_HEADER).to_vec();
        data.extend(&items);
        data.extend(b"wvpk rest");

        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        assert!(tag.tag_begins_file);
        assert!(!tag.editable_tag());
        assert_eq!(tag.tag_file_pos, 0);
        assert_eq!(tag.get(b"Title"), Some(b"Hello".as_slice()));
    }

    #[test]
    fn id3_only_and_ape_before_id3() {
        let mut data = b"audio".to_vec();
        data.extend(id3_tag("Song"));
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'T');
        assert_eq!(tag.id3.unwrap().title(), b"Song");
        assert_eq!(tag.id3.unwrap().year(), b"1999");
        assert_eq!(tag.id3.unwrap().genre(), 17);
        assert_eq!(tag.tag_file_pos, -128);
        assert!(tag.ape_header.is_none());

        // APE footer right before the ID3v1 tag wins; ID3 is cleared (C).
        let items = sample_items();
        let mut data = footer_tag(b"audio", &items, 2, 0, false);
        data.extend(id3_tag("Song"));
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        assert!(tag.id3.is_none());
        assert_eq!(tag.ape_data, items.as_slice());
        assert_eq!(tag.tag_file_pos, -((items.len() + 32 + 128) as i64));
    }

    #[test]
    fn corrupt_and_absent_tags() {
        assert_eq!(load_tag(b""), None);
        assert_eq!(load_tag(b"short"), None);
        assert_eq!(load_tag(b"wvpk no tag here at all........"), None);

        // Bad version in footer -> miss, no tag.
        let items = sample_items();
        let mut data = b"audio".to_vec();
        data.extend(&items);
        data.extend(ape_header(1000, (items.len() + 32) as i32, 2, 0));
        assert_eq!(load_tag(&data), None);

        // Oversized length claim (> APE_TAG_MAX_LENGTH) -> miss.
        let mut data = b"audio".to_vec();
        data.extend(ape_header(2000, APE_TAG_MAX_LENGTH + 32, 1, 0));
        assert_eq!(load_tag(&data), None);

        // Contains-header flag but the header image disagrees on item
        // count -> hard fail, even though an ID3v1 tag follows.
        let length = (items.len() + 32) as i32;
        let mut data = b"audio".to_vec();
        data.extend(ape_header(2000, length, 99, APE_TAG_THIS_IS_HEADER));
        data.extend(&items);
        data.extend(ape_header(2000, length, 2, APE_TAG_CONTAINS_HEADER));
        data.extend(id3_tag("Song"));
        assert_eq!(load_tag(&data), None);
    }

    #[test]
    fn item_parse_stops_at_malformed_tail() {
        let mut data = sample_items();
        data.extend(b"BrokenKeyWithoutNull");
        assert_eq!(parse_ape_items(&data).len(), 2);

        // Truncated value: second item dropped, first kept.
        let mut data = ape_item(b"Title", 0, b"Hello");
        let mut tail = ape_item(b"Artist", 0, b"Someone");
        tail.truncate(tail.len() - 3);
        data.extend(tail);
        let items = parse_ape_items(&data);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].value, b"Hello");

        // Binary values keep embedded NULs; flags pass through.
        let data = ape_item(b"Cover", APE_TAG_TYPE_BINARY, &[0, 1, 0, 255]);
        let items = parse_ape_items(&data);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].flags, 1);
        assert_eq!(items[0].value, &[0, 1, 0, 255]);
    }

    #[test]
    fn adversarial_descriptors() {
        let items = sample_items();

        // Footer claims a length extending past EOF: hard fail, no tag.
        let mut data = b"audio".to_vec();
        data.extend(&items);
        data.extend(ape_header(
            2000,
            (items.len() + 32 + 1000) as i32,
            2,
            0,
        ));
        assert_eq!(load_tag(&data), None);

        // Contains-header footer whose claimed span underflows the file.
        let mut data = b"audio".to_vec();
        data.extend(&items);
        data.extend(ape_header(
            2000,
            (items.len() + 32 + 1000) as i32,
            2,
            APE_TAG_CONTAINS_HEADER,
        ));
        assert_eq!(load_tag(&data), None);

        // Header-at-start claims items past EOF: hard fail (no ID3 fallback).
        let mut data = ape_header(2000, 100_000, 1, APE_TAG_THIS_IS_HEADER).to_vec();
        data.extend(b"tiny");
        assert_eq!(load_tag(&data), None);

        // Short inputs: partial magic, and a header claiming length == 32
        // (not > header size) is a miss, not a tag.
        assert_eq!(load_tag(b"APETAGEX"), None);
        let data = ape_header(2000, 32, 1, 0).to_vec();
        assert_eq!(load_tag(&data), None);

        // Zero items but a 1-byte body: tag found, parses to no items.
        let mut data = b"ab".to_vec();
        data.push(0);
        data.extend(ape_header(2000, 33, 1, 0));
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        assert_eq!(tag.ape_data, &[0]);
        assert!(tag.items().is_empty());
    }

    #[test]
    fn overlapping_tag_regions() {
        // ID3v1 tag immediately preceded by a bad-version APE footer:
        // stage 2 misses on the footer and falls back to the ID3v1 tag.
        let items = sample_items();
        let mut data = b"audio".to_vec();
        data.extend(&items);
        data.extend(ape_header(1000, (items.len() + 32) as i32, 2, 0));
        data.extend(id3_tag("Song"));
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'T');
        assert_eq!(tag.id3.unwrap().title(), b"Song");

        // File of exactly 128 bytes that is only an ID3v1 tag: the
        // pre-ID3 footer probe must not underflow.
        let data = id3_tag("Tiny");
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'T');
        assert_eq!(tag.id3.unwrap().title(), b"Tiny");

        // APE footer whose claimed span covers the whole file, including
        // where an ID3v1 magic sits inside the item bytes: stage 1 wins.
        let mut data = id3_tag("Inner");
        data.extend(ape_header(2000, 160, 1, 0));
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.valid_tag(), b'A');
        assert!(tag.id3.is_none());
        assert_eq!(tag.ape_data.len(), 128);
        assert_eq!(&tag.ape_data[0..3], b"TAG");
    }

    #[test]
    fn tag_item_classes_split_text_and_binary() {
        // Title(text), Cover(binary), Artist(text), Cover2(binary):
        // class counts, indexed order within class, key lookup per class.
        let mut items = ape_item(b"Title", 0, b"Hello");
        items.extend(ape_item(b"Cover", APE_TAG_TYPE_BINARY, &[0, 1, 2]));
        items.extend(ape_item(b"Artist", 0, b"Someone"));
        items.extend(ape_item(b"Cover2", APE_TAG_TYPE_BINARY, &[9]));
        let data = footer_tag(b"audio", &items, 4, 0, false);
        let tag = load_tag(&data).unwrap();

        assert_eq!(tag.num_tag_items(false), 2);
        assert_eq!(tag.num_tag_items(true), 2);
        assert_eq!(tag.get_tag_item(b"title", false), Some(b"Hello".as_slice()));
        assert_eq!(tag.get_tag_item(b"Cover", false), None);
        assert_eq!(
            tag.get_tag_item(b"cover", true),
            Some([0u8, 1, 2].as_slice())
        );
        assert_eq!(tag.get_tag_item(b"Artist", true), None);

        let first = tag.get_tag_item_indexed(0, false).unwrap();
        assert_eq!(first.key, b"Title");
        let second = tag.get_tag_item_indexed(1, false).unwrap();
        assert_eq!(second.key, b"Artist");
        assert_eq!(second.value, b"Someone");
        assert_eq!(tag.get_tag_item_indexed(2, false), None);
        let bin = tag.get_tag_item_indexed(1, true).unwrap();
        assert_eq!(bin.key, b"Cover2");
        assert_eq!(bin.flags & APE_TAG_TYPE_BINARY, APE_TAG_TYPE_BINARY);
        assert_eq!(tag.get_tag_item_indexed(2, true), None);
        assert_eq!(tag.get_tag_item_indexed(usize::MAX, false), None);
    }

    #[test]
    fn tag_item_api_on_id3_and_empty_tags() {
        // ID3v1: non-empty struct fields only, in struct order; no binary.
        let mut data = b"audio".to_vec();
        data.extend(id3_tag("Song")); // also sets year 1999, genre 17
        let tag = load_tag(&data).unwrap();
        assert_eq!(tag.num_tag_items(false), 2);
        assert_eq!(tag.num_tag_items(true), 0);
        assert_eq!(tag.get_tag_item(b"TITLE", false), Some(b"Song".as_slice()));
        assert_eq!(tag.get_tag_item(b"Year", false), Some(b"1999".as_slice()));
        assert_eq!(tag.get_tag_item(b"Artist", false), None);
        assert_eq!(tag.get_tag_item(b"Genre", false), None); // no in-repo table
        assert_eq!(tag.get_tag_item(b"Title", true), None);
        let item = tag.get_tag_item_indexed(1, false).unwrap();
        assert_eq!(item.key, b"Year");
        assert_eq!(item.flags, 0);
        assert_eq!(tag.get_tag_item_indexed(2, false), None);

        let tag = LoadedTag::default();
        assert_eq!(tag.num_tag_items(false), 0);
        assert_eq!(tag.num_tag_items(true), 0);
        assert_eq!(tag.get_tag_item(b"Title", false), None);
        assert_eq!(tag.get_tag_item_indexed(0, true), None);
    }

    #[test]
    fn empty_tag_is_invalid_and_editable() {
        let tag = LoadedTag::default();
        assert_eq!(tag.valid_tag(), 0);
        assert!(tag.editable_tag());
        assert!(tag.items().is_empty());
        assert_eq!(tag.get(b"Title"), None);
    }
}
