//! Ogg Vorbis decoding, ported from the LYNX SHARE C++ sources.
//!
//! Wrapper semantics follow `src/core/OggVorbis.cpp`: the whole file is
//! scanned for Ogg pages (so an Ogg stream embedded in a WAV "data" chunk is
//! handled by simply skipping the RIFF bytes), only the first page's serial
//! number is decoded, holes in the packet sequence are skipped, decoding of a
//! stream ends at the first end-of-stream page, and a following chained stream
//! is decoded too when it starts with Vorbis headers.
//!
//! The Vorbis decoder itself is ported from `third_party/stb_vorbis`
//! (public domain / MIT). See `PORTING.md`.

pub mod comment;
pub mod pushdata;

mod mdct;
mod ogg;
mod vorbis;

pub use comment::VorbisComment;
pub use vorbis::IdHeader;
pub use pushdata::{
    PullDecoder, PushDecoder, PushFrame, PushInfo, StbError, convert_short_interleaved,
    convert_short_planar, decode_filename_short, decode_memory_short, float_to_short,
};

use ogg::{Packet, PageReader, StreamState};
use vorbis::Vorbis;

/// Decoded audio: one vector per channel, all the same length.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Decoded {
    pub sample_rate: u32,
    pub channels: usize,
    /// libvorbis `vorbis_info` bitrate fields from the first link's id
    /// header (signed, packet order upper/nominal/lower; 0 = unset).
    pub bitrate_upper: i32,
    pub bitrate_nominal: i32,
    pub bitrate_lower: i32,
    pub data: Vec<Vec<f32>>,
    /// First link's comment header (libvorbis `vorbis_comment`); empty when
    /// the stream carried none. Chained links keep the first link's, like
    /// `sample_rate`/`channels`.
    pub comment: VorbisComment,
}

/// A place to start decoding for a seek: the byte offset of an Ogg page that
/// begins a packet, and the sample position that page's first output sample
/// corresponds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekPoint {
    pub page_offset: usize,
    pub sample: u64,
}

/// True when `bytes` is a RIFF/WAVE file whose format tag is one of FL's Ogg
/// Vorbis tags (0x674F, 0x6750, 0x6751).
pub fn is_ogg_wav(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return false;
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let chunk = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap());
        if &bytes[pos..pos + 4] == b"fmt " {
            if pos + 10 > bytes.len() {
                return false;
            }
            let tag = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
            return tag == 0x674F || tag == 0x6750 || tag == 0x6751;
        }
        pos += 8usize
            .saturating_add(chunk as usize)
            .saturating_add((chunk & 1) as usize);
    }
    false
}

/// True when `bytes` starts with an Ogg page ("OggS").
pub fn is_ogg_stream(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[0..4] == b"OggS"
}

/// The first link's comment header (vendor + tags), without decoding audio —
/// stb_vorbis' `stb_vorbis_get_comment` / the wrapper's `vorbis_comment`.
/// Scans the whole input for the first valid Vorbis link, like [`decode`].
/// `None` when no page with valid id+comment headers is found.
pub fn comment(bytes: &[u8]) -> Option<VorbisComment> {
    if bytes.is_empty() {
        return None;
    }
    let mut reader = PageReader::new(bytes);
    while let Some(page) = reader.next_page() {
        let mut stream = StreamState::new(page.serial);
        stream.pagein(&page);
        let mut dec = Vorbis::new();
        let mut headers = 0;
        let mut failed = false;
        while headers < 2 {
            match stream.packetout() {
                Some(Packet::Data(pkt, _)) => {
                    let r = if headers == 0 {
                        dec.read_id_header(&pkt)
                    } else {
                        dec.read_comment_header(&pkt)
                    };
                    if r.is_err() {
                        failed = true;
                        break;
                    }
                    headers += 1;
                }
                Some(Packet::Hole) => {
                    failed = true;
                    break;
                }
                None => {
                    if headers == 0 {
                        failed = true;
                        break;
                    }
                    match reader.next_page() {
                        Some(p) => stream.pagein(&p),
                        None => return None,
                    }
                }
            }
        }
        if !failed && headers == 2 {
            return Some(dec.comment);
        }
    }
    None
}

/// Reads the three Vorbis header packets from `stream`, fetching pages from
/// `reader` as needed. Err carries the stb error for the failure: the
/// packet's own code, `InvalidStream` for a hole, `UnexpectedEof` when the
/// input ends before the headers complete.
fn read_headers(
    reader: &mut PageReader<'_>,
    stream: &mut StreamState,
    dec: &mut Vorbis,
) -> Result<(), StbError> {
    let mut headers = 0;
    while headers < 3 {
        match stream.packetout() {
            Some(Packet::Data(pkt, _)) => {
                let r = match headers {
                    0 => dec.read_id_header(&pkt),
                    1 => dec.read_comment_header(&pkt),
                    _ => dec.read_setup_header(&pkt),
                };
                r?;
                headers += 1;
            }
            // A hole in the header packets means a page was lost: the
            // wrapper gives up on the link (`r < 0` fails its header loop).
            Some(Packet::Hole) => return Err(StbError::InvalidStream),
            None => {
                if headers == 0 {
                    return Err(StbError::UnexpectedEof);
                }
                match reader.next_page() {
                    Some(p) => stream.pagein(&p),
                    None => return Err(StbError::UnexpectedEof),
                }
            }
        }
    }
    Ok(())
}

/// Round 190px (perf 7): the last Ogg page's granule position (the stream's
/// length in samples per channel for a stream that starts at 0), or 0 when
/// there is none to trust. Used only as a capacity hint for decoded vectors.
fn length_hint(bytes: &[u8]) -> usize {
    let mut at = bytes.len().saturating_sub(27);
    while at > 0 {
        at -= 1;
        if &bytes[at..at + 5] == b"OggS\0" {
            let g = u64::from_le_bytes(bytes[at + 6..at + 14].try_into().unwrap());
            // -1 (u64::MAX): no packet ends on that page; > 24h at 384 kHz: not a length.
            return if g == u64::MAX || g > 384_000 * 86_400 {
                0
            } else {
                g as usize
            };
        }
    }
    0
}

/// Decodes an Ogg-in-WAV file or a plain Ogg Vorbis file as FL's loader does.
/// Only mono and stereo streams are accepted. Returns `None` when no Vorbis
/// stream could be decoded.
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    if bytes.is_empty() {
        return None;
    }
    let mut reader = PageReader::new(bytes);
    let mut out = Decoded::default();
    let mut first = true;

    while let Some(page) = reader.next_page() {
        let mut stream = StreamState::new(page.serial);
        stream.pagein(&page);
        let mut dec = Vorbis::new();

        if read_headers(&mut reader, &mut stream, &mut dec).is_err() {
            break;
        }

        let channels = dec.channels();
        if channels == 0 || channels > 2 || (!first && channels != out.channels) {
            break;
        }
        if first {
            out.channels = channels;
            out.sample_rate = dec.sample_rate();
            out.bitrate_upper = dec.bitrate_upper;
            out.bitrate_nominal = dec.bitrate_nominal;
            out.bitrate_lower = dec.bitrate_lower;
            out.comment = dec.comment.clone();
            out.data = vec![Vec::new(); channels];
            let hint = length_hint(bytes);
            if hint > 0 {
                for d in &mut out.data {
                    d.reserve(hint.saturating_add(8192));
                }
            }
            first = false;
        }

        // Audio packets; the stream ends at the first end-of-stream page of
        // any serial (matches libvorbis' page-eos check in the C++ wrapper).
        // The decoder keeps libvorbis' raw output: it trims the first and
        // last packets itself from the granule positions, and nothing else.
        let mut raw_eos = stream.eos();
        loop {
            loop {
                match stream.packetout() {
                    Some(Packet::Data(pkt, granule)) => {
                        if let Some((len, left, right)) = dec.decode_audio_packet(&pkt) {
                            let (left, produced) =
                                dec.finish_frame(len, left, right, granule, stream.eos());
                            if produced > 0 {
                                dec.read_samples(left, produced, &mut out.data);
                            }
                        }
                    }
                    Some(Packet::Hole) => dec.hole(),
                    None => break,
                }
            }
            if raw_eos {
                break;
            }
            match reader.next_page() {
                Some(p) => {
                    raw_eos = p.eos();
                    stream.pagein(&p);
                }
                None => break,
            }
        }
    }

    for d in &mut out.data {
        if d.capacity().saturating_sub(d.len()) > 16384 {
            d.shrink_to_fit();
        }
    }

    if out.channels == 0 { None } else { Some(out) }
}

/// A logical Vorbis link (one chained stream).
#[derive(Clone, Copy, Debug)]
struct LinkSpan {
    header_offset: usize,
    serial: u32,
    samples: u64,
}

fn scan_links(bytes: &[u8]) -> Vec<LinkSpan> {
    let mut reader = PageReader::new(bytes);
    let mut links = Vec::new();
    let mut cur: Option<LinkSpan> = None;
    while let Some(page) = reader.next_page() {
        if cur.is_none() {
            cur = Some(LinkSpan {
                header_offset: page.offset,
                serial: page.serial,
                samples: if page.granule == u64::MAX { 0 } else { page.granule },
            });
        }
        if let Some(ref mut c) = cur {
            if page.serial == c.serial && page.granule != u64::MAX {
                c.samples = page.granule;
            }
            if page.eos() {
                links.push(*c);
                cur = None;
            }
        }
    }
    if let Some(c) = cur {
        links.push(c);
    }
    links
}

fn open_headers_at(bytes: &[u8], link: &LinkSpan) -> Option<(Vorbis, usize, u64)> {
    let mut reader = PageReader::at(bytes, link.header_offset);
    let page = reader.next_page()?;
    if page.serial != link.serial {
        return None;
    }
    let mut stream = StreamState::new(page.serial);
    stream.pagein(&page);
    let mut dec = Vorbis::new();
    if read_headers(&mut reader, &mut stream, &mut dec).is_err() {
        return None;
    }
    let granule = match stream.last_granule() {
        u64::MAX => 0,
        g => g,
    };
    Some((dec, reader.position(), granule))
}

#[derive(Clone, Copy)]
struct PageInfo {
    offset: usize,
    granule: Option<u64>,
    continued: bool,
}

fn page_index(bytes: &[u8], from: usize, serial: u32) -> Vec<PageInfo> {
    let mut reader = PageReader::at(bytes, from);
    let mut pages = Vec::new();
    while let Some(p) = reader.next_page() {
        if p.serial == serial {
            pages.push(PageInfo {
                offset: p.offset,
                granule: if p.granule == u64::MAX { None } else { Some(p.granule) },
                continued: p.continued(),
            });
        }
        if p.eos() {
            break;
        }
    }
    pages
}

fn find_seek_page_in_link(bytes: &[u8], link: &LinkSpan, local_target: u64) -> Option<SeekPoint> {
    let (_dec, audio_start, header_granule) = open_headers_at(bytes, link)?;
    let pages = page_index(bytes, audio_start, link.serial);
    if pages.is_empty() {
        return Some(SeekPoint { page_offset: link.header_offset, sample: 0 });
    }
    let known: Vec<(usize, u64)> = pages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.granule.map(|g| (i, g)))
        .collect();

    let mut idx = if known.is_empty() {
        0
    } else {
        let pos = known.partition_point(|&(_, g)| g <= local_target);
        if pos == 0 { known[0].0 } else { known[pos - 1].0 }
    };

    // Never start in the middle of a packet.
    while idx > 0 && pages[idx].continued {
        idx -= 1;
    }

    let base = known
        .iter()
        .rev()
        .find(|&&(i, _)| i < idx)
        .map(|&(_, g)| g)
        .unwrap_or(header_granule);

    Some(SeekPoint {
        page_offset: pages[idx].offset,
        sample: base,
    })
}

/// Finds where to start decoding so that the first output sample is at most
/// `target` (bisection over the pages' granule positions). Works across
/// chained links.
pub fn find_seek_page(bytes: &[u8], target: u64) -> Option<SeekPoint> {
    let links = scan_links(bytes);
    if links.is_empty() {
        return None;
    }
    let mut cum: u64 = 0;
    for (i, link) in links.iter().enumerate() {
        let next = cum.saturating_add(link.samples);
        let is_last = i + 1 == links.len();
        if target < next || is_last {
            let local = target.saturating_sub(cum);
            return find_seek_page_in_link(bytes, link, local);
        }
        cum = next;
    }
    None
}

fn decode_link_from(
    out: &mut Decoded,
    dec: &mut Vorbis,
    bytes: &[u8],
    link: &LinkSpan,
    point: &SeekPoint,
    local_target: u64,
) -> Option<()> {
    let channels = dec.channels();
    if channels == 0 {
        return None;
    }
    let mut reader = PageReader::at(bytes, point.page_offset);
    let mut stream = StreamState::new(link.serial);

    // Before the first known granule we buffer; afterwards `skip` is the
    // number of samples still to drop before `local_target`.
    let mut pending = vec![Vec::new(); channels];
    let mut started = false;
    let mut skip = 0u64;

    loop {
        loop {
            match stream.packetout() {
                Some(Packet::Data(pkt, granule)) => {
                    if let Some((len, left, right)) = dec.decode_audio_packet(&pkt) {
                        let (left, produced) =
                            dec.finish_frame(len, left, right, granule, stream.eos());
                        if produced == 0 {
                            continue;
                        }
                        if !started {
                            dec.read_samples(left, produced, &mut pending);
                            if granule != u64::MAX {
                                let plen = pending[0].len() as i128;
                                let start_abs = if stream.eos() {
                                    point.sample as i128
                                } else {
                                    granule as i128 - plen
                                };
                                let target = local_target as i128;
                                let drop = (target - start_abs).clamp(0, plen) as usize;
                                for c in 0..channels {
                                    out.data[c].extend_from_slice(&pending[c][drop..]);
                                    pending[c].clear();
                                }
                                skip = (target - (start_abs + plen)).clamp(0, u64::MAX as i128) as u64;
                                started = true;
                            }
                        } else {
                            let drop = skip.min(produced as u64) as usize;
                            let take = produced - drop;
                            if take > 0 {
                                dec.read_samples(left + drop, take, &mut out.data);
                            }
                            skip -= drop as u64;
                        }
                    }
                }
                Some(Packet::Hole) => dec.hole(),
                None => break,
            }
        }
        if stream.eos() {
            break;
        }
        match reader.next_page() {
            Some(p) => stream.pagein(&p),
            None => break,
        }
    }

    if !started {
        // No granule was available (truncated stream): fall back to the
        // seek point's nominal position.
        let drop = (local_target.saturating_sub(point.sample) as usize)
            .min(pending.first().map_or(0, |p| p.len()));
        for c in 0..channels {
            out.data[c].extend_from_slice(&pending[c][drop..]);
        }
    }

    let total = stream.last_granule();
    if total != u64::MAX {
        let want = total.saturating_sub(local_target) as usize;
        for d in out.data.iter_mut() {
            if want < d.len() {
                d.truncate(want);
            }
        }
    }
    Some(())
}

fn decode_link_full(out: &mut Decoded, bytes: &[u8], link: &LinkSpan) -> Option<()> {
    let mut reader = PageReader::at(bytes, link.header_offset);
    let page = reader.next_page()?;
    if page.serial != link.serial {
        return None;
    }
    let mut stream = StreamState::new(link.serial);
    stream.pagein(&page);
    let mut dec = Vorbis::new();
    if read_headers(&mut reader, &mut stream, &mut dec).is_err() {
        return None;
    }
    let channels = dec.channels();
    if channels == 0 || channels > 2 || channels != out.channels {
        return None;
    }

    let mut raw_eos = stream.eos();
    loop {
        loop {
            match stream.packetout() {
                Some(Packet::Data(pkt, granule)) => {
                    if let Some((len, left, right)) = dec.decode_audio_packet(&pkt) {
                        let (left, produced) =
                            dec.finish_frame(len, left, right, granule, stream.eos());
                        if produced > 0 {
                            dec.read_samples(left, produced, &mut out.data);
                        }
                    }
                }
                Some(Packet::Hole) => dec.hole(),
                None => break,
            }
        }
        if raw_eos {
            break;
        }
        match reader.next_page() {
            Some(p) => {
                raw_eos = p.eos();
                stream.pagein(&p);
            }
            None => break,
        }
    }
    Some(())
}

/// Decodes from `target` samples to the end. Works across chained links.
/// Returns `None` when the stream cannot be opened.
pub fn decode_from(bytes: &[u8], target: u64) -> Option<Decoded> {
    let links = scan_links(bytes);
    if links.is_empty() {
        return None;
    }
    let mut cum: u64 = 0;
    let mut link_idx = 0usize;
    let mut local_target = 0u64;
    for (i, link) in links.iter().enumerate() {
        let next = cum.saturating_add(link.samples);
        let is_last = i + 1 == links.len();
        if target < next || is_last {
            link_idx = i;
            local_target = target.saturating_sub(cum);
            break;
        }
        cum = next;
    }

    let link = &links[link_idx];
    let (mut dec, _, _) = open_headers_at(bytes, link)?;
    let local_point = find_seek_page_in_link(bytes, link, local_target)?;
    let channels = dec.channels();
    if channels == 0 {
        return None;
    }
    let mut out = Decoded {
        sample_rate: dec.sample_rate(),
        channels,
        bitrate_upper: dec.bitrate_upper,
        bitrate_nominal: dec.bitrate_nominal,
        bitrate_lower: dec.bitrate_lower,
        data: vec![Vec::new(); channels],
        comment: dec.comment.clone(),
    };
    decode_link_from(&mut out, &mut dec, bytes, link, &local_point, local_target)?;
    for next_link in &links[link_idx + 1..] {
        if decode_link_full(&mut out, bytes, next_link).is_none() {
            break;
        }
    }
    Some(out)
}
