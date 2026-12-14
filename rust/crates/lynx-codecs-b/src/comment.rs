//! Vorbis comment header, ported from libvorbis (`third_party/vorbis/src/info.c`:
//! `_vorbis_unpack_comment`, `vorbis_comment_add` / `add_tag`, `vorbis_comment_query` /
//! `query_count`). The C++ wrapper builds one of these per link via
//! `vorbis_synthesis_headerin`; the audio path never read it back, so the port
//! kept only the framing-bit check. Fields are raw bytes: libvorbis stores
//! `char*` strings and never validates UTF-8.

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct VorbisComment {
    pub vendor: Vec<u8>,
    pub comments: Vec<Vec<u8>>,
}

fn to_upper(c: u8) -> u8 {
    // libvorbis `_v_toupper`: only 'a'..='z' fold.
    if c.is_ascii_lowercase() {
        c & !0x20
    } else {
        c
    }
}

fn tag_matches(comment: &[u8], tag: &[u8]) -> bool {
    // `tagcompare(comment, "tag=", taglen)`: the whole `tag=` prefix must fit.
    comment.len() >= tag.len() + 1
        && comment[tag.len()] == b'='
        && comment[..tag.len()]
            .iter()
            .zip(tag)
            .all(|(&a, &b)| to_upper(a) == to_upper(b))
}

impl VorbisComment {
    pub fn new() -> Self {
        Self::default()
    }

    /// `vorbis_comment_add`: append one raw `tag=value` (or any) comment.
    pub fn add(&mut self, comment: &[u8]) {
        self.comments.push(comment.to_vec());
    }

    /// `vorbis_comment_add_tag`: append `tag=contents`.
    pub fn add_tag(&mut self, tag: &[u8], contents: &[u8]) {
        let mut c = Vec::with_capacity(tag.len() + 1 + contents.len());
        c.extend_from_slice(tag);
        c.push(b'=');
        c.extend_from_slice(contents);
        self.comments.push(c);
    }

    /// `vorbis_comment_query`: value of the `count`-th (0-based) comment whose
    /// tag matches case-insensitively, or `None`. A tag absent from every
    /// comment, or past the last match, gives `None`.
    pub fn query(&self, tag: &[u8], count: usize) -> Option<&[u8]> {
        let mut found = 0usize;
        for c in &self.comments {
            if tag_matches(c, tag) {
                if count == found {
                    return Some(&c[tag.len() + 1..]);
                }
                found += 1;
            }
        }
        None
    }

    /// `vorbis_comment_query_count`: how many comments carry this tag.
    pub fn query_count(&self, tag: &[u8]) -> usize {
        self.comments.iter().filter(|c| tag_matches(c, tag)).count()
    }

    pub fn clear(&mut self) {
        self.vendor.clear();
        self.comments.clear();
    }
}

/// Parses a comment-header packet (type byte 3, "vorbis", vendor, comments,
/// framing bit), as `_vorbis_unpack_comment` does. The caller has already
/// checked the "vorbis" pattern; lengths are bounds-checked against what
/// remains, and the comment count against the remaining bytes/4 (each comment
/// needs at least its 4-byte length), exactly as libvorbis guards it.
pub fn parse(p: &[u8]) -> Result<VorbisComment, ()> {
    if p.len() < 7 || p[0] != 3 {
        return Err(());
    }
    let mut pos = 7usize;
    let read_u32 = |pos: &mut usize| -> Result<u32, ()> {
        let v = p.get(*pos..*pos + 4).ok_or(())?;
        *pos += 4;
        Ok(u32::from_le_bytes(v.try_into().unwrap()))
    };
    let vlen = read_u32(&mut pos)? as usize;
    if vlen > p.len().saturating_sub(pos) {
        return Err(());
    }
    let vendor = p[pos..pos + vlen].to_vec();
    pos += vlen;
    let count = read_u32(&mut pos)? as usize;
    if count > (p.len() - pos) / 4 {
        return Err(());
    }
    let mut comments = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u32(&mut pos)? as usize;
        if len > p.len().saturating_sub(pos) {
            return Err(());
        }
        comments.push(p[pos..pos + len].to_vec());
        pos += len;
    }
    if p.get(pos).map_or(true, |&b| b & 1 == 0) {
        return Err(());
    }
    Ok(VorbisComment { vendor, comments })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(vendor: &[u8], comments: &[&[u8]], framing: u8) -> Vec<u8> {
        let mut p = vec![3u8];
        p.extend_from_slice(b"vorbis");
        p.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        p.extend_from_slice(vendor);
        p.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for c in comments {
            p.extend_from_slice(&(c.len() as u32).to_le_bytes());
            p.extend_from_slice(c);
        }
        p.push(framing);
        p
    }

    #[test]
    fn parses_vendor_and_comments() {
        let c = parse(&packet(b"Lavf61.1.100", &[b"encoder=Lavc61.3.100 libvorbis"], 1)).unwrap();
        assert_eq!(c.vendor, b"Lavf61.1.100");
        assert_eq!(c.comments, vec![b"encoder=Lavc61.3.100 libvorbis".to_vec()]);
        let empty = parse(&packet(b"", &[], 1)).unwrap();
        assert!(empty.vendor.is_empty() && empty.comments.is_empty());
    }

    #[test]
    fn query_is_case_insensitive_and_indexed() {
        let mut c = VorbisComment::new();
        c.add_tag(b"Title", b"one");
        c.add(b"noequals");
        c.add_tag(b"TITLE", b"two");
        c.add_tag(b"tit", b"prefix-is-not-the-tag");
        assert_eq!(c.query(b"title", 0), Some(b"one".as_slice()));
        assert_eq!(c.query(b"TITLE", 1), Some(b"two".as_slice()));
        assert_eq!(c.query(b"Title", 2), None);
        assert_eq!(c.query(b"missing", 0), None);
        assert_eq!(c.query_count(b"tItLe"), 2);
        assert_eq!(c.query_count(b"noequals"), 0); // needs the '=' 
        assert_eq!(c.query(b"tit", 0), Some(b"prefix-is-not-the-tag".as_slice()));
    }

    #[test]
    fn query_never_matches_past_comment_end() {
        let mut c = VorbisComment::new();
        c.add(b"ab"); // shorter than "abc="
        c.add(b"abc"); // no '=' room
        assert_eq!(c.query(b"abc", 0), None);
        assert_eq!(c.query_count(b"ab"), 0);
        c.add(b"abc=");
        assert_eq!(c.query(b"abc", 0), Some(b"".as_slice()));
    }

    #[test]
    fn add_tag_and_clear() {
        let mut c = VorbisComment::new();
        c.vendor = b"v".to_vec();
        c.add_tag(b"k", b"v=with=equals");
        assert_eq!(c.comments, vec![b"k=v=with=equals".to_vec()]);
        assert_eq!(c.query(b"K", 0), Some(b"v=with=equals".as_slice()));
        c.clear();
        assert!(c.vendor.is_empty() && c.comments.is_empty());
    }

    #[test]
    fn malformed_packets_are_rejected() {
        assert!(parse(&[]).is_err());
        assert!(parse(&packet(b"v", &[], 0)).is_err()); // framing bit clear
        assert!(parse(&packet(b"v", &[b"a=b"], 2)).is_err()); // bit0 clear
        let mut p = packet(b"vendor", &[b"a=b"], 1);
        p.truncate(p.len() - 3);
        assert!(parse(&p).is_err()); // truncated comment body
        let mut p = packet(b"vendor", &[], 1);
        p[7] = 0xff; // absurd vendor length
        assert!(parse(&p).is_err());
        let mut p = packet(b"", &[], 1);
        p[11] = 0xff; // absurd comment count (libvorbis: remaining>>2 guard)
        assert!(parse(&p).is_err());
        let mut p = packet(b"", &[b"a=b"], 1);
        p[0] = 5; // wrong packet type
        assert!(parse(&p).is_err());
    }
}
