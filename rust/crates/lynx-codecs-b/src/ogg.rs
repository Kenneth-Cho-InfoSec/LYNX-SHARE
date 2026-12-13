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
        loop {
            let start = find(&self.data[self.pos..], CAPTURE)? + self.pos;
            self.pos = start;
            let rest = &self.data[start..];
            if rest.len() < HEADER_SIZE {
                self.pos = self.data.len();
                return None;
            }
            if rest[4] != 0 {
                // Unknown stream structure version.
                self.pos = start + 1;
                continue;
            }
            let seg_count = rest[26] as usize;
            let header_len = HEADER_SIZE + seg_count;
            if rest.len() < header_len {
                self.pos = self.data.len();
                return None;
            }
            let body_len: usize = rest[HEADER_SIZE..header_len]
                .iter()
                .map(|&s| s as usize)
                .sum();
            let total = header_len + body_len;
            if rest.len() < total {
                self.pos = self.data.len();
                return None;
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
            return Some(page);
        }
    }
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
        let mut completed: Vec<Vec<u8>> = Vec::new();

        // Detect a gap in the page sequence: the partial packet is lost and
        // the reader is told about a hole once.
        if let Some(expected) = self.next_page {
            if page.sequence != expected {
                self.partial.clear();
                self.queue.push_back(Packet::Hole);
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
                completed.push(std::mem::take(&mut self.partial));
            }
        }

        if let Some(pkt) = completed.pop() {
            // The page granule belongs to the last packet that completed.
            let granule = page.granule;
            for p in completed {
                self.queue.push_back(Packet::Data(p, u64::MAX));
            }
            self.queue.push_back(Packet::Data(pkt, granule));
        } else {
            for p in completed {
                self.queue.push_back(Packet::Data(p, u64::MAX));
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
        self.queue.pop_front()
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
        assert_eq!(stream.packetout(), Some(Packet::Data(b"de".to_vec(), 1234)));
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
        let mut page = make_page(5, 0, 2, 0, &[1], b"x");
        page[28] ^= 0xff;
        let good = make_page(5, 1, 0, 0, &[1], b"y");
        let data = [page, good].concat();
        let mut reader = PageReader::new(&data);
        let p = reader.next_page().unwrap();
        assert_eq!(p.sequence, 1);
    }
}
