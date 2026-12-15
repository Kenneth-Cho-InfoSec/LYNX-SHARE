//! Ogg page and packet layer.
//!
//! This mirrors the behaviour of the libogg functions the C++ wrapper
//! (`src/core/OggVorbis.cpp`) relies on: `ogg_sync_pageout` (scan the byte
//! stream for pages, skipping anything that is not a valid page) and
//! `ogg_stream_pagein` / `ogg_stream_packetout` (assemble packets for one
//! logical stream, reporting holes when pages are missing).
//!
//! Pages are validated with the Ogg CRC (poly 0x04c11db7, init 0, no final
//! xor), exactly like libogg does in `ogg_sync_pageout`.

use std::collections::VecDeque;

const CAPTURE: &[u8; 4] = b"OggS";
const HEADER_SIZE: usize = 27;

/// One Ogg page, borrowed from the input buffer.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    /// Byte offset of the page in the input.
    pub offset: usize,
    pub header_type: u8,
    pub granule: u64,
    pub serial: u32,
    pub sequence: u32,
    pub segments: &'a [u8],
    pub body: &'a [u8],
}

impl Page<'_> {
    pub fn continued(&self) -> bool {
        self.header_type & 1 != 0
    }
    pub fn eos(&self) -> bool {
        self.header_type & 4 != 0
    }
}

/// Incremental page scanner over a byte slice.
pub struct PageReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> PageReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Reader starting at a byte offset (used for seeking).
    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos: pos.min(data.len()),
        }
    }

    /// Current byte position (start of the next unread page).
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Returns the next valid page, silently skipping non-page bytes and
    /// pages with a bad CRC / version (what libogg's sync layer does).
    pub fn next_page(&mut self) -> Option<Page<'a>> {
        match self.try_next_page() {
            PageAttempt::Page(p) => Some(p),
            // At end of input an incomplete page is dropped wholesale.
            PageAttempt::NeedMore => {
                self.pos = self.data.len();
                None
            }
        }
    }

    /// Streaming variant of [`Self::next_page`]: when the buffer ends inside
    /// a page (or inside a capture pattern), returns `NeedMore` with `pos`
    /// at the start of the incomplete page — or, when no capture pattern is
    /// present, with all but the last 3 bytes scanned past (so a pattern
    /// straddling the buffer end is not lost, stb pushdata's `-3` rule).
    /// Bad-version/bad-CRC pages are skipped exactly as in `next_page`.
    pub fn try_next_page(&mut self) -> PageAttempt<'a> {
        loop {
            let Some(rel) = find(&self.data[self.pos..], CAPTURE) else {
                self.pos = self.data.len().saturating_sub(3).max(self.pos.min(self.data.len()));
                return PageAttempt::NeedMore;
            };
            let start = rel + self.pos;
            self.pos = start;
            let rest = &self.data[start..];
            if rest.len() < HEADER_SIZE {
                return PageAttempt::NeedMore;
            }
            if rest[4] != 0 {
                // Unknown stream structure version.
                self.pos = start + 1;
                continue;
            }
            let seg_count = rest[26] as usize;
            let header_len = HEADER_SIZE + seg_count;
            if rest.len() < header_len {
                return PageAttempt::NeedMore;
            }
            let body_len: usize = rest[HEADER_SIZE..header_len]
                .iter()
                .map(|&s| s as usize)
                .sum();
            let total = header_len + body_len;
            if rest.len() < total {
                return PageAttempt::NeedMore;
            }
            let stored_crc = u32::from_le_bytes([rest[22], rest[23], rest[24], rest[25]]);
            if stored_crc != ogg_crc(&rest[..total]) {
                // Bad page: resync one byte later.
                self.pos = start + 1;
                continue;
            }
            let page = Page {
                offset: start,
                header_type: rest[5],
                granule: u64::from_le_bytes(rest[6..14].try_into().unwrap()),
                serial: u32::from_le_bytes(rest[14..18].try_into().unwrap()),
                sequence: u32::from_le_bytes(rest[18..22].try_into().unwrap()),
                segments: &rest[HEADER_SIZE..header_len],
                body: &rest[header_len..total],
            };
            self.pos = start + total;
            return PageAttempt::Page(page);
        }
    }
}

/// Outcome of [`PageReader::try_next_page`].
pub enum PageAttempt<'a> {
    Page(Page<'a>),
    /// Buffer ends mid-page (or mid-capture); `pos` is where to resume.
    NeedMore,
}

fn find(haystack: &[u8], needle: &[u8; 4]) -> Option<usize> {
    if haystack.len() < 4 {
        return None;
    }
    haystack.windows(4).position(|w| w == needle)
}

/// Ogg CRC32: poly 0x04c11db7, initial value 0, no reflection, no final xor.
/// The four CRC bytes of a page are treated as zero.
fn ogg_crc(page: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for (i, &byte) in page.iter().enumerate() {
        let byte = if (22..26).contains(&i) { 0 } else { byte };
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// What `packetout` hands back.
#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    /// A complete packet and the granule position of the page it ended on
    /// (`u64::MAX` when the page carried no granule position).
    Data(Vec<u8>, u64),
    /// A hole: one or more pages were lost, so the packet sequence skipped.
    Hole,
}

/// Per-logical-stream packet assembler (libogg `ogg_stream_state`).
pub struct StreamState {
    serial: u32,
    next_page: Option<u32>,
    partial: Vec<u8>,
    queue: VecDeque<Packet>,
    // Byte offset just past each queued packet's last segment (parallel
    // to `queue`; stb pull's stream pointer after reading that packet).
    ends: VecDeque<usize>,
    last_end: usize,
    last_granule: u64,
    eos: bool,
}

impl StreamState {
    pub fn new(serial: u32) -> Self {
        Self {
            serial,
            next_page: None,
            partial: Vec::new(),
            queue: VecDeque::new(),
            ends: VecDeque::new(),
            last_end: 0,
            last_granule: u64::MAX,
            eos: false,
        }
    }

    /// Feed a page. Pages of other serial numbers are ignored, like
    /// `ogg_stream_pagein` returning -1 for a wrong serial.
    pub fn pagein(&mut self, page: &Page<'_>) {
        if page.serial != self.serial {
            return;
        }
        let mut completed: Vec<(Vec<u8>, usize)> = Vec::new();
        let body_start = page.offset + HEADER_SIZE + page.segments.len();

        // Detect a gap in the page sequence: the partial packet is lost and
        // the reader is told about a hole once.
        if let Some(expected) = self.next_page {
            if page.sequence != expected {
                self.partial.clear();
                self.queue.push_back(Packet::Hole);
                self.ends.push_back(body_start);
            }
        }
        self.next_page = Some(page.sequence.wrapping_add(1));

        let mut segment = 0usize;
        let mut body = 0usize;

        if page.continued() && self.partial.is_empty() {
            // We missed the start of the continued packet: discard whole
            // segments until one ends it.
            while segment < page.segments.len() {
                let len = page.segments[segment] as usize;
                segment += 1;
                body += len;
                if len < 255 {
                    break;
                }
            }
        } else if !page.continued() && !self.partial.is_empty() {
            // A truncated packet with no continuation marker.
            self.partial.clear();
        }

        while segment < page.segments.len() {
            let len = page.segments[segment] as usize;
            segment += 1;
            let end = body + len;
            if end > page.body.len() {
                // Malformed page: stop and keep what we have.
                self.partial.clear();
                return;
            }
            self.partial.extend_from_slice(&page.body[body..end]);
            body = end;
            if len < 255 {
                completed.push((std::mem::take(&mut self.partial), body_start + body));
            }
        }

        if let Some((pkt, pkt_end)) = completed.pop() {
            // The page granule belongs to the last packet that completed.
            let granule = page.granule;
            for (p, e) in completed {
                self.queue.push_back(Packet::Data(p, u64::MAX));
                self.ends.push_back(e);
            }
            self.queue.push_back(Packet::Data(pkt, granule));
            self.ends.push_back(pkt_end);
        } else {
            for (p, e) in completed {
                self.queue.push_back(Packet::Data(p, u64::MAX));
                self.ends.push_back(e);
            }
        }

        if page.granule != u64::MAX {
            self.last_granule = page.granule;
        }
        if page.eos() {
            self.eos = true;
        }
    }

    pub fn packetout(&mut self) -> Option<Packet> {
        if let Some(e) = self.ends.pop_front() {
            self.last_end = e;
        }
        self.queue.pop_front()
    }

    /// Byte offset just past the last `packetout` packet's final segment
    /// (stb pull's file offset after reading that packet; for a hole, the
    /// start of the page that revealed it). 0 before any packet.
    pub fn last_packet_end(&self) -> usize {
        self.last_end
    }

    /// Whether a completed packet (or hole) is waiting.
    pub fn queued(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Granule position of the last page seen (total samples per channel
    /// for the link), or `u64::MAX` when none was present.
    pub fn last_granule(&self) -> u64 {
        self.last_granule
    }

    pub fn eos(&self) -> bool {
        self.eos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a page with a valid CRC from lacing values and a body.
    fn make_page(serial: u32, seq: u32, flags: u8, granule: u64, lacing: &[u8], body: &[u8]) -> Vec<u8> {
        let mut page = Vec::new();
        page.extend_from_slice(CAPTURE);
        page.push(0);
        page.push(flags);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&serial.to_le_bytes());
        page.extend_from_slice(&seq.to_le_bytes());
        page.extend_from_slice(&[0, 0, 0, 0]);
        page.push(lacing.len() as u8);
        page.extend_from_slice(lacing);
        page.extend_from_slice(body);
        let crc = ogg_crc(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }

    #[test]
    fn parses_a_page_and_assembles_packets() {
        // Two packets: "abc" (3 bytes) and "de" (2 bytes).
        let page = make_page(7, 0, 2, 1234, &[3, 2], b"abcde");
        let mut reader = PageReader::new(&page);
        let p = reader.next_page().expect("page");
        assert_eq!(p.serial, 7);
        assert_eq!(p.sequence, 0);
        assert_eq!(p.granule, 1234);
        assert_eq!(p.body, b"abcde");

        let mut stream = StreamState::new(7);
        stream.pagein(&p);
        assert_eq!(stream.packetout(), Some(Packet::Data(b"abc".to_vec(), u64::MAX)));
        // 27-byte header + 2 segment bytes; "abc" ends at 29+3.
        assert_eq!(stream.last_packet_end(), 32);
        assert_eq!(stream.packetout(), Some(Packet::Data(b"de".to_vec(), 1234)));
        assert_eq!(stream.last_packet_end(), 34);
        assert_eq!(stream.packetout(), None);
        assert_eq!(stream.last_granule(), 1234);
    }

    #[test]
    fn packet_spanning_pages() {
        // First page: one segment of 255 bytes (continues).
        let body1 = vec![1u8; 255];
        let p1 = make_page(1, 0, 2, u64::MAX, &[255], &body1);
        // Second page: continuation, final 2 bytes.
        let p2 = make_page(1, 1, 1, 42, &[2], &[9, 9]);
        let data = [p1, p2].concat();
        let mut reader = PageReader::new(&data);
        let a = reader.next_page().unwrap();
        let b = reader.next_page().unwrap();
        let mut stream = StreamState::new(1);
        stream.pagein(&a);
        assert_eq!(stream.packetout(), None);
        stream.pagein(&b);
        let Packet::Data(pkt, g) = stream.packetout().unwrap() else {
            panic!("expected packet")
        };
        assert_eq!(pkt.len(), 257);
        assert_eq!(&pkt[..255], &body1[..]);
        assert_eq!(&pkt[255..], &[9, 9]);
        assert_eq!(g, 42);
    }

    #[test]
    fn missing_page_reports_hole() {
        let p0 = make_page(3, 0, 2, u64::MAX, &[1], b"a");
        // page 1 is missing
        let p2 = make_page(3, 2, 0, 10, &[1], b"b");
        let data = [p0, p2].concat();
        let mut reader = PageReader::new(&data);
        let mut stream = StreamState::new(3);
        stream.pagein(&reader.next_page().unwrap());
        assert_eq!(stream.packetout(), Some(Packet::Data(b"a".to_vec(), u64::MAX)));
        stream.pagein(&reader.next_page().unwrap());
        assert_eq!(stream.packetout(), Some(Packet::Hole));
        assert_eq!(stream.packetout(), Some(Packet::Data(b"b".to_vec(), 10)));
    }

    #[test]
    fn bad_crc_is_skipped() {
        // Corrupt the body, then the stored CRC itself: both pages are
        // rejected and the reader resyncs on the next good page.
        for corrupt in [28usize, 22] {
            let mut page = make_page(5, 0, 2, 0, &[1], b"x");
            page[corrupt] ^= 0xff;
            let good = make_page(5, 1, 0, 0, &[1], b"y");
            let data = [page, good].concat();
            let mut reader = PageReader::new(&data);
            let p = reader.next_page().unwrap();
            assert_eq!(p.sequence, 1, "corrupt byte {corrupt}");
            assert_eq!(p.body, b"y");
            assert!(reader.next_page().is_none());
        }
    }

    #[test]
    fn truncated_page_after_a_valid_one_is_dropped() {
        let good = make_page(1, 0, 2, 0, &[3], b"abc");
        let second = make_page(1, 1, 0, 0, &[5], b"hello");
        // Cut inside the capture pattern, the fixed header, the segment
        // table and the body.
        for cut in [1usize, 4, 20, 26, 27, 28, second.len() - 1] {
            let data = [good.clone(), second[..cut].to_vec()].concat();
            let mut reader = PageReader::new(&data);
            assert_eq!(reader.next_page().unwrap().sequence, 0);
            assert!(reader.next_page().is_none(), "cut {cut}");
            if cut >= 4 {
                assert_eq!(reader.position(), data.len(), "cut {cut}");
            }
        }
    }

    #[test]
    fn empty_and_garbage_inputs_have_no_pages() {
        assert!(PageReader::new(b"").next_page().is_none());
        assert!(PageReader::new(b"Ogg").next_page().is_none());
        assert!(PageReader::new(b"OggS").next_page().is_none());
        let garbage: Vec<u8> = (0..1024u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        assert!(PageReader::new(&garbage).next_page().is_none());
    }

    #[test]
    fn serial_mismatch_is_ignored_without_a_hole() {
        let a0 = make_page(10, 0, 2, u64::MAX, &[1], b"a");
        let b0 = make_page(20, 0, 2, 0, &[1], b"b");
        let a1 = make_page(10, 1, 0, 7, &[1], b"c");
        let data = [a0, b0, a1].concat();
        let mut reader = PageReader::new(&data);
        let mut stream = StreamState::new(10);
        for _ in 0..3 {
            stream.pagein(&reader.next_page().unwrap());
        }
        assert_eq!(stream.packetout(), Some(Packet::Data(b"a".to_vec(), u64::MAX)));
        assert_eq!(stream.packetout(), Some(Packet::Data(b"c".to_vec(), 7)));
        assert_eq!(stream.packetout(), None);
    }

    #[test]
    fn eos_is_reported_and_an_empty_page_is_allowed() {
        // BOS | EOS, no segments, no body.
        let p = make_page(4, 0, 6, 100, &[], b"");
        let mut reader = PageReader::new(&p);
        let page = reader.next_page().unwrap();
        assert!(page.eos());
        assert!(!page.continued());
        let mut stream = StreamState::new(4);
        stream.pagein(&page);
        assert!(stream.eos());
        assert_eq!(stream.packetout(), None);
        assert_eq!(stream.last_granule(), 100);
    }

    #[test]
    fn oversized_packet_spans_many_pages() {
        // Four pages of 255 segments x 255 bytes: no packet ends until the
        // short final page, so one 260 107-byte packet is assembled.
        let mut data = Vec::new();
        for k in 0..4u32 {
            let flags = if k == 0 { 2 } else { 1 };
            data.extend_from_slice(&make_page(
                9,
                k,
                flags,
                u64::MAX,
                &[255u8; 255],
                &vec![k as u8; 255 * 255],
            ));
        }
        data.extend_from_slice(&make_page(9, 4, 1, 12345, &[7], &[0xAA; 7]));

        let mut reader = PageReader::new(&data);
        let mut stream = StreamState::new(9);
        while let Some(p) = reader.next_page() {
            stream.pagein(&p);
        }
        let Packet::Data(pkt, granule) = stream.packetout().unwrap() else {
            panic!("expected packet")
        };
        assert_eq!(pkt.len(), 4 * 255 * 255 + 7);
        assert_eq!(&pkt[..255 * 255], &vec![0u8; 255 * 255][..]);
        assert_eq!(&pkt[pkt.len() - 7..], &[0xAA; 7]);
        assert_eq!(granule, 12345);
        assert_eq!(stream.packetout(), None);
    }

    #[test]
    fn continued_page_without_a_partial_skips_to_the_next_packet() {
        // First page seen is marked continued, so the start of its packet
        // was lost: whole segments are skipped until one ends the packet,
        // then the next packet is returned normally.
        let p = make_page(2, 0, 1, 9, &[3, 2], &[2, 2, 2, 3, 4]);
        let mut reader = PageReader::new(&p);
        let mut stream = StreamState::new(2);
        stream.pagein(&reader.next_page().unwrap());
        assert_eq!(stream.packetout(), Some(Packet::Data(vec![3, 4], 9)));
        assert_eq!(stream.packetout(), None);
    }

    #[test]
    fn packet_without_continuation_is_dropped() {
        // A page not marked continued starts a new packet: the prefix from
        // the previous page is lost instead of being concatenated (libogg
        // would concatenate, but the Vorbis spec requires the flag).
        let p0 = make_page(6, 0, 2, u64::MAX, &[255], &[1u8; 255]);
        let p1 = make_page(6, 1, 0, 3, &[2], &[7, 8]);
        let data = [p0, p1].concat();
        let mut reader = PageReader::new(&data);
        let mut stream = StreamState::new(6);
        stream.pagein(&reader.next_page().unwrap());
        stream.pagein(&reader.next_page().unwrap());
        assert_eq!(stream.packetout(), Some(Packet::Data(vec![7, 8], 3)));
        assert_eq!(stream.packetout(), None);
    }

    #[test]
    fn random_page_bytes_never_panic() {
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let mut stream = StreamState::new(0);
        for _ in 0..300 {
            let mut buf = Vec::new();
            if next() % 2 == 0 {
                let n = (next() % 512) as usize;
                for _ in 0..n {
                    buf.push(next() as u8);
                }
            } else {
                let lacing = [(next() % 256) as u8, (next() % 4) as u8];
                let body_len: usize = lacing.iter().map(|&l| l as usize).sum();
                let body: Vec<u8> = (0..body_len).map(|_| next() as u8).collect();
                buf = make_page(
                    next() % 3,
                    next() % 4,
                    next() as u8,
                    next() as u64,
                    &lacing,
                    &body,
                );
            }
            let mut reader = PageReader::new(&buf);
            while let Some(p) = reader.next_page() {
                stream.pagein(&p);
                while stream.packetout().is_some() {}
            }
        }
    }
}
