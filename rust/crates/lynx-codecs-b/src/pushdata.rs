//! stb_vorbis pushdata + short-sample surfaces (`third_party/stb_vorbis/stb_vorbis.c`):
//! `stb_vorbis_open_pushdata` / `_decode_frame_pushdata` / `_flush_pushdata` and the
//! pull-API integer conversion (`_get_frame_short[_interleaved]`,
//! `_get_samples_short_interleaved`, `_decode_memory`), adapted to safe Rust.
//!
//! The C contract hands the caller a raw slice and a consumed count; this port
//! buffers internally instead: `push` appends, `decode_frame` returns
//! `(consumed, Option<frame>)` where `consumed` is how many buffered bytes the
//! call dropped (scanned garbage + delivered pages) and `None` means "need more
//! data" (or finished). Concatenating every frame equals whole-buffer
//! [`crate::decode`] sample-for-sample: same page/packet layer, same per-packet
//! `finish_frame` trimming.
//!
//! Short conversion keeps stb's fast float→int (active in the C++ build, which
//! never defines `STB_VORBIS_NO_FAST_SCALED_FLOAT`) and its channel-coercion
//! rules. One deliberate deviation: stb's interleaved mono path asserts
//! `buf_c == 2` and would run its stereo writer into a 1-channel buffer; here
//! interleaved mono sums all channels, as the planar path and stb's own docs
//! specify.

use crate::ogg::{PageAttempt, PageReader, Packet, StreamState};
use crate::vorbis::Vorbis;
use crate::{Decoded, VorbisComment};

/// stb_vorbis error codes (`enum STBVorbisError` in `stb_vorbis.c`),
/// reported by `get_error` on both decoders. Values are the C enum's.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum StbError {
    #[default]
    NoError = 0,
    NeedMoreData = 1,
    InvalidApiMixing = 2,
    OutOfMem = 3,
    FeatureNotSupported = 4,
    TooManyChannels = 5,
    FileOpenFailure = 6,
    SeekWithoutLength = 7,
    UnexpectedEof = 10,
    SeekInvalid = 11,
    InvalidSetup = 20,
    InvalidStream = 21,
    MissingCapturePattern = 30,
    InvalidStreamStructureVersion = 31,
    ContinuedPacketFlagInvalid = 32,
    IncorrectStreamSerialNumber = 33,
    InvalidFirstPage = 34,
    BadPacketType = 35,
    CantFindLastPage = 36,
    SeekFailed = 37,
    OggSkeletonNotSupported = 38,
}

impl StbError {
    /// The C enum value (`stb_vorbis_get_error`'s return).
    pub fn code(self) -> i32 {
        self as i32
    }
}

/// Byte offset just past the third (setup) packet in `bytes`, scanning
/// pages/packets over the slice — stb open_pushdata's `data_used`.
fn setup_packet_end(bytes: &[u8]) -> Option<usize> {
    let mut reader = PageReader::new(bytes);
    let page = reader.next_page()?;
    let mut stream = StreamState::new(page.serial);
    stream.pagein(&page);
    let mut packets = 0;
    loop {
        match stream.packetout() {
            Some(Packet::Data(_, _)) => {
                packets += 1;
                if packets == 3 {
                    return Some(stream.last_packet_end());
                }
            }
            Some(Packet::Hole) => return None,
            None => match reader.next_page() {
                Some(p) => stream.pagein(&p),
                None => return None,
            },
        }
    }
}

/// One decoded audio packet's samples, planar (one vec per channel).
#[derive(Debug, Clone, PartialEq)]
pub struct PushFrame {
    pub data: Vec<Vec<f32>>,
}

impl PushFrame {
    pub fn samples(&self) -> usize {
        self.data.first().map_or(0, |c| c.len())
    }
    pub fn channels(&self) -> usize {
        self.data.len()
    }
}

/// Stream info once the first link's setup header is parsed
/// (stb `stb_vorbis_get_info` + `get_comment`).
#[derive(Debug, Clone, PartialEq)]
pub struct PushInfo {
    pub sample_rate: u32,
    pub channels: usize,
    pub bitrate_upper: i32,
    pub bitrate_nominal: i32,
    pub bitrate_lower: i32,
    /// stb `stb_vorbis_get_info`'s `max_frame_size` (`blocksize_1 >> 1`):
    /// the most samples one frame can deliver per channel.
    pub max_frame_size: usize,
    /// stb `get_info`'s `temp_memory_required`: the pure formula over the
    /// setup data (see `Vorbis::temp_memory_required`).
    pub temp_memory_required: usize,
    /// stb `get_info`'s `setup_memory_required`: the sum of stb's
    /// `setup_malloc` sizes (8-rounded) over the comment, codebooks,
    /// floors, residues, mappings, decode buffers, MDCT tables and the
    /// `stb_vorbis` state struct (see `Vorbis::setup_memory_required`).
    /// Nothing here sizes a caller buffer — the field is carried for
    /// `get_info` parity with the C decoder.
    pub setup_memory_required: usize,
    /// stb `get_info`'s `setup_temp_memory_required`: the max recorded
    /// setup-time temporary allocation (see
    /// `Vorbis::setup_temp_memory_required`).
    pub setup_temp_memory_required: usize,
    pub comment: VorbisComment,
}

/// Buffer-fed streaming decoder (stb pushdata mode), single logical stream at
/// a time; chained links restart like [`crate::decode`]'s page loop.
pub struct PushDecoder {
    buf: Vec<u8>,
    dec: Option<Vorbis>,
    stream: Option<StreamState>,
    headers_read: u8,
    have_setup: bool,
    first_channels: Option<usize>,
    first_info: Option<PushInfo>,
    done: bool,
    eof: bool,
    // Cursor for the samples-spanning short reader.
    pending: Option<Vec<Vec<f32>>>,
    pending_pos: usize,
    // Frame decoded by open_pushdata's header drive, handed back first.
    queued: Option<PushFrame>,
    // stb_vorbis_get_sample_offset state: samples delivered since the
    // current link's setup (or the last flush), valid once the first audio
    // frame of the link has been delivered.
    delivered: u64,
    offset_valid: bool,
    // Last stb error (stb_vorbis_get_error): set on header failure.
    error: StbError,
}

impl Default for PushDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl PushDecoder {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            dec: None,
            stream: None,
            headers_read: 0,
            have_setup: false,
            first_channels: None,
            first_info: None,
            done: false,
            eof: false,
            pending: None,
            pending_pos: 0,
            queued: None,
            delivered: 0,
            offset_valid: false,
            error: StbError::NoError,
        }
    }

    /// stb_vorbis_open_pushdata over an initial block: parses the three
    /// header packets out of `bytes` and returns the decoder plus the
    /// consumed count — the byte offset just past the setup packet
    /// (`f->stream - data` in stb). The decoder keeps a buffered copy of
    /// the whole block (this port's push adaptation), so bytes past the
    /// consumed count are already queued for `decode_frame`.
    ///
    /// Errors mirror stb's `*error` out-param: `NeedMoreData` when the
    /// block ends before the headers complete (stb's contract: re-present
    /// a larger block from the start — here, just call again with more),
    /// otherwise the header packet's stb code (`InvalidFirstPage`,
    /// `TooManyChannels`, `InvalidSetup`, `InvalidStream` for a hole).
    /// A 3–16 channel stream sets up in stb but is refused by this
    /// port's mono/stereo surface, reported as `TooManyChannels`.
    pub fn open_pushdata(bytes: &[u8]) -> Result<(Self, usize), StbError> {
        let mut dec = Self::new();
        dec.push(bytes);
        loop {
            if dec.done {
                return Err(if dec.error == StbError::NoError {
                    StbError::TooManyChannels
                } else {
                    dec.error
                });
            }
            if dec.have_setup {
                let consumed = setup_packet_end(bytes).unwrap_or(bytes.len());
                return Ok((dec, consumed));
            }
            let (consumed, frame) = dec.decode_frame();
            if dec.have_setup && !dec.done {
                // decode_frame ran past the setup packet into the first
                // audio packet; stb's open stops at setup, so hand that
                // frame back as the first decode_frame result.
                dec.queued = frame;
                let consumed = setup_packet_end(bytes).unwrap_or(bytes.len());
                return Ok((dec, consumed));
            }
            if dec.done {
                continue;
            }
            if consumed == 0 {
                return Err(StbError::NeedMoreData);
            }
        }
    }

    /// Append bytes (any chunking; partial pages are held, not consumed).
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Bytes currently buffered (not yet consumed).
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// True once no further frame can arrive (`finish` drained the tail, bad
    /// headers, or a chained link refused).
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// stb_vorbis_get_error: the last error, clearing it. Header failures
    /// set it (id/comment/setup packet codes); needing more data in push
    /// mode is not an error here, mirroring pushdata resync.
    pub fn get_error(&mut self) -> StbError {
        std::mem::replace(&mut self.error, StbError::NoError)
    }

    /// Stream info, once the first link's headers are parsed.
    pub fn info(&self) -> Option<&PushInfo> {
        self.first_info.as_ref()
    }

    /// stb_vorbis_get_sample_offset (push mode): samples delivered by
    /// `decode_frame` since the current link's setup (or the last
    /// `flush`), or `None` while unknown — before the first audio frame
    /// and after a flush, until the resynced stream delivers again.
    /// One adaptation: stb re-anchors at absolute granule positions after
    /// a flush; here delivery counts restart at the flush.
    pub fn sample_offset(&self) -> Option<i64> {
        if self.offset_valid {
            Some(self.delivered as i64)
        } else {
            None
        }
    }

    /// stb_vorbis_get_file_offset in push mode: always 0.
    pub fn file_offset(&self) -> usize {
        0
    }

    /// stb_vorbis_stream_length_in_samples in push mode: stb has no
    /// file to scan for the last page, so it fails with
    /// `VORBIS_invalid_api_mixing` and returns 0 (verified against the
    /// C decoder's pushdata open). The length is not computable from
    /// the buffered bytes alone in this port either: push mode never
    /// promised it, pull mode does.
    pub fn stream_length_in_samples(&mut self) -> u64 {
        self.error = StbError::InvalidApiMixing;
        0
    }

    /// stb_vorbis_stream_length_in_seconds in push mode: 0 with
    /// `InvalidApiMixing` set, via the samples call above.
    pub fn stream_length_in_seconds(&mut self) -> f32 {
        let rate = self.first_info.as_ref().map_or(1, |i| i.sample_rate.max(1));
        self.stream_length_in_samples() as f32 / rate as f32
    }

    /// stb_vorbis_seek_frame in push mode: pull-only in stb; returns
    /// false with `InvalidApiMixing` set and the decoder untouched
    /// (use `flush` + re-push to resync a push stream).
    pub fn seek_frame(&mut self, _sample: u64) -> bool {
        self.error = StbError::InvalidApiMixing;
        false
    }

    /// stb_vorbis_seek in push mode: see `seek_frame`.
    pub fn seek(&mut self, _sample: u64) -> bool {
        self.error = StbError::InvalidApiMixing;
        false
    }

    /// stb_vorbis_seek_start in push mode: see `seek_frame`.
    pub fn seek_start(&mut self) -> bool {
        self.error = StbError::InvalidApiMixing;
        false
    }

    /// Signal end of input: an incomplete trailing page is dropped rather
    /// than awaited. Queued packets still decode.
    pub fn finish(&mut self) {
        self.eof = true;
    }

    /// stb_vorbis_flush_pushdata: drop buffered bytes and resync at the next
    /// valid page. Parsed setup is kept (audio packets resume directly, the
    /// first after the flush producing 0 samples); before setup, headers are
    /// re-read from the resynced stream.
    pub fn flush(&mut self) {
        self.buf.clear();
        self.stream = None;
        self.pending = None;
        self.pending_pos = 0;
        self.queued = None;
        self.delivered = 0;
        self.offset_valid = false;
        self.done = false;
        if self.have_setup {
            if let Some(dec) = &mut self.dec {
                dec.reset_stream();
            }
            self.headers_read = 3;
        } else {
            self.dec = None;
            self.headers_read = 0;
        }
    }

    /// Deliver one complete page from `buf` into the current stream.
    /// Returns bytes consumed (delivered page, or garbage scanned past).
    fn deliver_page(&mut self) -> usize {
        let mut reader = PageReader::at(&self.buf, 0);
        match reader.try_next_page() {
            PageAttempt::Page(page) => {
                let end = reader.position();
                if self.stream.is_none() {
                    let serial = page.serial;
                    self.stream = Some(StreamState::new(serial));
                    // A retained decoder (flush) keeps its setup; a fresh one
                    // (new link / first stream) re-reads the three headers.
                    if self.dec.is_none() {
                        self.dec = Some(Vorbis::new());
                        self.headers_read = 0;
                    }
                }
                if let Some(s) = &mut self.stream {
                    s.pagein(&page);
                }
                drop(reader);
                self.buf.drain(..end);
                end
            }
            PageAttempt::NeedMore => {
                let pos = reader.position();
                drop(reader);
                self.buf.drain(..pos);
                pos
            }
        }
    }

    /// Decode one packet's frame. Returns `(consumed, frame)`; `frame` is
    /// `None` when more input is needed (or the decoder is done). A frame
    /// with 0 samples is returned for the first packet of a link, mirroring
    /// stb's always-empty first pushdata frame.
    pub fn decode_frame(&mut self) -> (usize, Option<PushFrame>) {
        if let Some(f) = self.queued.take() {
            return (0, Some(f));
        }
        let mut consumed = 0usize;
        loop {
            if self.done {
                return (consumed, None);
            }
            // EOS page fed and its packets drained: next page is a new link.
            if self.stream.as_ref().is_some_and(|s| s.eos() && !s.queued()) {
                self.stream = None;
                self.dec = None;
                self.headers_read = 0;
                continue;
            }
            let packet = self.stream.as_mut().and_then(|s| s.packetout());
            match packet {
                Some(Packet::Hole) => {
                    if self.headers_read < 3 {
                        self.error = StbError::InvalidStream;
                        self.done = true;
                        return (consumed, None);
                    }
                    if let Some(dec) = &mut self.dec {
                        dec.hole();
                    }
                }
                Some(Packet::Data(pkt, granule)) => {
                    let eos = self.stream.as_ref().is_some_and(|s| s.eos());
                    if self.headers_read < 3 {
                        let dec = self.dec.as_mut().expect("dec with stream");
                        let r = match self.headers_read {
                            0 => dec.read_id_header(&pkt),
                            1 => dec.read_comment_header(&pkt),
                            _ => dec.read_setup_header(&pkt),
                        };
                        if let Err(e) = r {
                            self.error = e;
                            self.done = true;
                            return (consumed, None);
                        }
                        self.headers_read += 1;
                        if self.headers_read == 3 {
                            self.have_setup = true;
                            let dec = self.dec.as_ref().expect("dec");
                            let channels = dec.channels();
                            if channels == 0
                                || channels > 2
                                || self.first_channels.is_some_and(|c| c != channels)
                            {
                                self.done = true;
                                return (consumed, None);
                            }
                            // A new link restarts sample delivery.
                            self.delivered = 0;
                            self.offset_valid = false;
                            if self.first_channels.is_none() {
                                self.first_channels = Some(channels);
                                self.first_info = Some(PushInfo {
                                    sample_rate: dec.sample_rate(),
                                    channels,
                                    bitrate_upper: dec.bitrate_upper,
                                    bitrate_nominal: dec.bitrate_nominal,
                                    bitrate_lower: dec.bitrate_lower,
                                    max_frame_size: dec.max_frame_size(),
                                    temp_memory_required: dec.temp_memory_required(),
                                    setup_memory_required: dec.setup_memory_required(),
                                    setup_temp_memory_required: dec.setup_temp_memory_required(),
                                    comment: dec.comment.clone(),
                                });
                            }
                        }
                        continue;
                    }
                    if let Some((len, left, right)) =
                        self.dec.as_mut().expect("dec").decode_audio_packet(&pkt)
                    {
                        let channels = self.dec.as_ref().expect("dec").channels();
                        let (left, produced) = self
                            .dec
                            .as_mut()
                            .expect("dec")
                            .finish_frame(len, left, right, granule, eos);
                        let mut data = vec![Vec::new(); channels];
                        if produced > 0 {
                            self.dec
                                .as_ref()
                                .expect("dec")
                                .read_samples(left, produced, &mut data);
                        }
                        self.delivered = self.delivered.saturating_add(produced as u64);
                        self.offset_valid = true;
                        return (consumed, Some(PushFrame { data }));
                    }
                    // Undecodable packet: skipped, as `decode` skips it.
                }
                None => {
                    let drained = self.deliver_page();
                    consumed += drained;
                    if drained == 0 {
                        if self.eof {
                            consumed += self.buf.len();
                            self.buf.clear();
                            self.done = true;
                        }
                        return (consumed, None);
                    }
                }
            }
        }
    }

    /// Drain every frame available (after `finish`, this is the tail too).
    pub fn drain_frames(&mut self) -> Vec<PushFrame> {
        let mut out = Vec::new();
        loop {
            match self.decode_frame().1 {
                Some(f) => out.push(f),
                None => break,
            }
        }
        out
    }

    /// Next frame converted to planar shorts (`stb_vorbis_get_frame_short`).
    pub fn decode_frame_short(&mut self, num_c: usize) -> (usize, Option<Vec<Vec<i16>>>) {
        let (consumed, frame) = self.decode_frame();
        (consumed, frame.map(|f| convert_short_planar(&f.data, num_c)))
    }

    /// Next frame converted to interleaved shorts
    /// (`stb_vorbis_get_frame_short_interleaved`).
    pub fn decode_frame_short_interleaved(
        &mut self,
        num_c: usize,
    ) -> (usize, Option<Vec<i16>>) {
        let (consumed, frame) = self.decode_frame();
        (consumed, frame.map(|f| convert_short_interleaved(&f.data, num_c)))
    }

    /// Up to `max_samples` samples per channel, spanning frames
    /// (`stb_vorbis_get_samples_short_interleaved`); fewer at end of stream.
    /// Returns interleaved `num_c`-channel shorts.
    pub fn read_samples_short_interleaved(
        &mut self,
        num_c: usize,
        max_samples: usize,
    ) -> Vec<i16> {
        let mut out = Vec::new();
        if num_c == 0 || max_samples == 0 {
            return out;
        }
        while out.len() / num_c < max_samples {
            if self.pending.is_none() || self.pending_pos >= self.pending.as_ref().expect("p").first().map_or(0, |c| c.len()) {
                match self.decode_frame().1 {
                    Some(f) if f.samples() > 0 => {
                        self.pending = Some(f.data);
                        self.pending_pos = 0;
                    }
                    Some(_) => continue, // zero-sample first frame
                    None => break,
                }
            }
            let p = self.pending.as_ref().expect("pending");
            let avail = p.first().map_or(0, |c| c.len()) - self.pending_pos;
            let take = avail.min(max_samples - out.len() / num_c);
            let slices: Vec<&[f32]> = p
                .iter()
                .map(|c| &c[self.pending_pos..self.pending_pos + take])
                .collect();
            out.extend(convert_slices_interleaved(&slices, num_c));
            self.pending_pos += take;
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Short conversion (stb pull-API integer conversion)
// ---------------------------------------------------------------------------

/// stb's FAST_SCALED_FLOAT_TO_INT at shift 15 (the build the C++ app uses):
/// add the magic constant in f32, subtract its integer addend, clamp.
pub fn float_to_short(x: f32) -> i16 {
    // MAGIC(15) = 1.5 * 2^8 + 0.5 / 2^15, ADDEND(15) = 135 * 2^23 + 2^22.
    const MAGIC: f32 = 1.5f32 * 256.0 + 0.5f32 / 32768.0;
    const ADDEND: i32 = (135 << 23) + (1 << 22);
    let v = ((x + MAGIC).to_bits() as i32).wrapping_sub(ADDEND);
    if (v.wrapping_add(32768) as u32) > 65535 {
        if v < 0 {
            -32768
        } else {
            32767
        }
    } else {
        v as i16
    }
}

const PLAYBACK_MONO: u8 = 1;
const PLAYBACK_LEFT: u8 = 2;
const PLAYBACK_RIGHT: u8 = 4;
const L: u8 = PLAYBACK_LEFT | PLAYBACK_MONO;
const C: u8 = PLAYBACK_LEFT | PLAYBACK_RIGHT | PLAYBACK_MONO;
const R: u8 = PLAYBACK_RIGHT | PLAYBACK_MONO;
// stb channel_position[7][6], rows 1..=6.
const CHANNEL_POSITION: [&[u8]; 7] = [
    &[],
    &[C],
    &[L, R],
    &[L, C, R],
    &[L, R, L, R],
    &[L, C, R, L, R],
    &[L, C, R, L, R, C],
];

fn coerced(channels: &[&[f32]], num_c: usize, target: usize, samples: usize) -> Vec<i16> {
    // compute_samples: sum of channels carrying the target's mask bit.
    let mask = match num_c {
        1 => PLAYBACK_MONO,
        _ => [PLAYBACK_LEFT, PLAYBACK_RIGHT][target],
    };
    let mut buf = vec![0f32; samples];
    for (j, ch) in channels.iter().enumerate() {
        if CHANNEL_POSITION[channels.len()][j] & mask != 0 {
            for i in 0..samples {
                buf[i] += ch[i];
            }
        }
    }
    buf.iter().map(|&x| float_to_short(x)).collect()
}

fn convert_slices_planar(channels: &[&[f32]], num_c: usize) -> Vec<Vec<i16>> {
    let data_c = channels.len();
    let samples = channels.first().map_or(0, |c| c.len());
    if num_c == 0 || data_c == 0 {
        return vec![Vec::new(); num_c];
    }
    if num_c != data_c && num_c <= 2 && data_c <= 6 {
        (0..num_c).map(|t| coerced(channels, num_c, t, samples)).collect()
    } else {
        let limit = num_c.min(data_c);
        let mut out: Vec<Vec<i16>> = channels[..limit]
            .iter()
            .map(|c| c.iter().map(|&x| float_to_short(x)).collect())
            .collect();
        while out.len() < num_c {
            out.push(vec![0; samples]);
        }
        out
    }
}

fn convert_slices_interleaved(channels: &[&[f32]], num_c: usize) -> Vec<i16> {
    let data_c = channels.len();
    let samples = channels.first().map_or(0, |c| c.len());
    if num_c == 0 || data_c == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(samples * num_c);
    if num_c != data_c && num_c <= 2 && data_c <= 6 {
        let planar = convert_slices_planar(channels, num_c);
        for i in 0..samples {
            for t in 0..num_c {
                out.push(planar[t][i]);
            }
        }
        out
    } else {
        let limit = num_c.min(data_c);
        for i in 0..samples {
            for t in 0..limit {
                out.push(float_to_short(channels[t][i]));
            }
            for _ in limit..num_c {
                out.push(0);
            }
        }
        out
    }
}

/// Planar frame → `num_c` planar short channels (stb coercion rules).
pub fn convert_short_planar(data: &[Vec<f32>], num_c: usize) -> Vec<Vec<i16>> {
    let slices: Vec<&[f32]> = data.iter().map(|c| c.as_slice()).collect();
    convert_slices_planar(&slices, num_c)
}

/// Planar frame → interleaved shorts at `num_c` channels.
pub fn convert_short_interleaved(data: &[Vec<f32>], num_c: usize) -> Vec<i16> {
    let slices: Vec<&[f32]> = data.iter().map(|c| c.as_slice()).collect();
    convert_slices_interleaved(&slices, num_c)
}

/// Whole-buffer decode to native-channel interleaved shorts
/// (stb_vorbis_decode_memory). `None` when no stream headers parse.
/// Like stb's pull-based decode_memory this stops at the first
/// link's EOS — chained links are not decoded (unlike
/// [`crate::decode`] and the pushdata surface): the C decoder
/// returns 11025 samples for a doubled tone.ogg either way.
pub fn decode_memory_short(bytes: &[u8]) -> Option<(usize, Vec<i16>)> {
    let mut dec = PullDecoder::try_open_memory(bytes).ok()?;
    let channels = dec.info().channels;
    let mut out = Vec::new();
    while let Some(frame) = dec.get_frame_float() {
        out.extend(convert_short_interleaved(&frame.data, channels));
    }
    Some((channels, out))
}

/// stb_vorbis_decode_filename: decode an entire file (first link,
/// pull semantics) to native-channel interleaved shorts, returning
/// `(channels, sample_rate, samples)`. stb collapses every open
/// failure to -1; here the specific `StbError` is kept
/// (`FileOpenFailure` for an unreadable path, the header code
/// otherwise). stb's -2 (out of memory) has no counterpart: safe Rust
/// allocation failure aborts rather than returning.
pub fn decode_filename_short(
    path: impl AsRef<std::path::Path>,
) -> Result<(usize, u32, Vec<i16>), StbError> {
    let mut dec = PullDecoder::try_open_filename(path)?;
    let channels = dec.info().channels;
    let sample_rate = dec.info().sample_rate;
    let mut out = Vec::new();
    while let Some(frame) = dec.get_frame_float() {
        out.extend(convert_short_interleaved(&frame.data, channels));
    }
    Ok((channels, sample_rate, out))
}

/// Whole-buffer decode via the float path, for equivalence checks against
/// the pushdata surface.
pub fn decode_float_via_push(bytes: &[u8]) -> Option<Decoded> {
    let mut dec = PushDecoder::new();
    dec.push(bytes);
    dec.finish();
    let mut out: Option<Decoded> = None;
    for f in dec.drain_frames() {
        let d = out.get_or_insert_with(|| Decoded {
            sample_rate: dec.info().map_or(0, |i| i.sample_rate),
            channels: f.channels(),
            bitrate_upper: dec.info().map_or(0, |i| i.bitrate_upper),
            bitrate_nominal: dec.info().map_or(0, |i| i.bitrate_nominal),
            bitrate_lower: dec.info().map_or(0, |i| i.bitrate_lower),
            data: vec![Vec::new(); f.channels()],
            comment: dec.info().map_or_else(VorbisComment::new, |i| i.comment.clone()),
        });
        for (c, ch) in f.data.iter().enumerate() {
            d.data[c].extend_from_slice(ch);
        }
    }
    out
}


// ---------------------------------------------------------------------------
// Buffer-backed pull surface (stb_vorbis_open_memory / _open_file_section
// semantics over a slice, plus _open_filename over a path)
// ---------------------------------------------------------------------------

/// Pull decoder over an in-memory Ogg Vorbis stream (stb pull mode):
/// first logical link only (stb pull stops at its EOS, unlike the C++
/// wrapper's chained [`crate::decode`]), first packet pumped empty at open.
/// Frames are decoded eagerly into memory — the slice is already whole-buffer
/// here, so this trades stb's on-demand decode for an exact cursor over
/// packet frames; every read/seek below is over those frames.
pub struct PullDecoder {
    info: PushInfo,
    frames: Vec<PushFrame>,
    starts: Vec<u64>,
    total: u64,
    frame_idx: usize,
    pos_in_frame: usize,
    next_sample: u64,
    error: StbError,
    // stb_vorbis_get_file_offset state: byte offset (section-relative)
    // just past the last packet the cursor has consumed; see file_offset.
    frame_offsets: Vec<usize>,
    initial_offset: usize,
    file_offset: usize,
    // Granule position of the first link's EOS page, when one was found
    // with a granule other than -1: stb's stream length source (see
    // `stream_length_in_samples`). `None` = not findable, as when the
    // EOS page is missing or its granule is -1.
    eos_granule: Option<u64>,
    // Whether the CantFindLastPage error for a missing length has been
    // reported yet: stb computes (and caches) the length on first use,
    // setting the error only on that first computation.
    length_error_reported: bool,
}

/// Granule position of the first end-of-stream page in `bytes` (the
/// page stb's `stb_vorbis_stream_length_in_samples` stops at: the first
/// page carrying the EOS flag, whatever its serial), or `None` when no
/// such page exists or its granule is -1 (`u64::MAX`). Bad-CRC pages are
/// skipped by the page reader, as in stb's `vorbis_find_page`.
fn first_link_eos_granule(bytes: &[u8]) -> Option<u64> {
    let mut reader = PageReader::new(bytes);
    while let Some(page) = reader.next_page() {
        if page.eos() {
            return if page.granule == u64::MAX {
                None
            } else {
                Some(page.granule)
            };
        }
    }
    None
}

fn decode_first_link_frames(
    bytes: &[u8],
) -> Result<(PushInfo, Vec<PushFrame>, usize, Vec<usize>, Option<u64>), StbError> {
    let mut reader = PageReader::new(bytes);
    let page = reader.next_page().ok_or(StbError::UnexpectedEof)?;
    let mut stream = StreamState::new(page.serial);
    stream.pagein(&page);
    let mut dec = Vorbis::new();
    crate::read_headers(&mut reader, &mut stream, &mut dec)?;
    let channels = dec.channels();
    if channels == 0 {
        return Err(StbError::InvalidFirstPage);
    }
    if channels > 2 {
        // This port's pull surface accepts mono/stereo only (stb's own
        // limit is 16 channels, enforced in the id-header check).
        return Err(StbError::TooManyChannels);
    }
    let info = PushInfo {
        sample_rate: dec.sample_rate(),
        channels,
        bitrate_upper: dec.bitrate_upper,
        bitrate_nominal: dec.bitrate_nominal,
        bitrate_lower: dec.bitrate_lower,
        max_frame_size: dec.max_frame_size(),
        temp_memory_required: dec.temp_memory_required(),
        setup_memory_required: dec.setup_memory_required(),
        setup_temp_memory_required: dec.setup_temp_memory_required(),
        comment: dec.comment.clone(),
    };
    let after_headers = reader.position();
    let mut frames = Vec::new();
    let mut frame_offsets = Vec::new();
    let mut first_audio_end: Option<usize> = None;
    let mut raw_eos = stream.eos();
    loop {
        loop {
            match stream.packetout() {
                Some(Packet::Data(pkt, granule)) => {
                    let pkt_end = stream.last_packet_end();
                    if first_audio_end.is_none() {
                        first_audio_end = Some(pkt_end);
                    }
                    if let Some((len, left, right)) = dec.decode_audio_packet(&pkt) {
                        let (left, produced) =
                            dec.finish_frame(len, left, right, granule, stream.eos());
                        if produced > 0 {
                            let mut data = vec![Vec::new(); channels];
                            dec.read_samples(left, produced, &mut data);
                            frames.push(PushFrame { data });
                            frame_offsets.push(pkt_end);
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
    // stb pumps the first audio packet at open, so the initial offset is
    // just past that packet; a stream with no audio packet keeps the
    // position after the header pages.
    let initial_offset = first_audio_end.unwrap_or(after_headers);
    Ok((
        info,
        frames,
        initial_offset,
        frame_offsets,
        first_link_eos_granule(bytes),
    ))
}

impl PullDecoder {
    /// stb_vorbis_open_memory over a complete in-memory stream, with the
    /// stb error (`*error` out-param) on failure.
    pub fn try_open_memory(bytes: &[u8]) -> Result<Self, StbError> {
        let (info, frames, initial_offset, frame_offsets, eos_granule) =
            decode_first_link_frames(bytes)?;
        let mut starts = Vec::with_capacity(frames.len());
        let mut total = 0u64;
        for f in &frames {
            starts.push(total);
            total += f.samples() as u64;
        }
        Ok(Self {
            info,
            frames,
            starts,
            total,
            frame_idx: 0,
            pos_in_frame: 0,
            next_sample: 0,
            error: StbError::NoError,
            frame_offsets,
            initial_offset,
            file_offset: initial_offset,
            eos_granule,
            length_error_reported: false,
        })
    }

    /// stb_vorbis_open_memory over a complete in-memory stream.
    pub fn open_memory(bytes: &[u8]) -> Option<Self> {
        Self::try_open_memory(bytes).ok()
    }

    /// stb_vorbis_open_file_section over a slice: only
    /// `bytes[offset..offset+len]` (clamped to the slice) is the stream;
    /// sample positions are relative to the section start.
    pub fn open_section(bytes: &[u8], offset: usize, len: usize) -> Option<Self> {
        Self::try_open_section(bytes, offset, len).ok()
    }

    /// `open_section` with the stb error on failure: an empty or
    /// out-of-range section is `UnexpectedEof`, as with `try_open_memory`.
    pub fn try_open_section(
        bytes: &[u8],
        offset: usize,
        len: usize,
    ) -> Result<Self, StbError> {
        if len == 0 || offset >= bytes.len() {
            return Err(StbError::UnexpectedEof);
        }
        let end = offset.saturating_add(len).min(bytes.len());
        Self::try_open_memory(&bytes[offset..end])
    }

    /// stb_vorbis_open_filename: read the whole file, then open it as
    /// memory. A file that cannot be opened or read sets
    /// `VORBIS_file_open_failure` (stb's `*error` on `fopen` failure);
    /// header failures carry the usual stb codes from
    /// `try_open_memory`. (stb's FILE*-based `open_file`/
    /// `open_file_section` have no direct counterpart: the Rust idiom
    /// is to read the bytes — or the section — and use
    /// `try_open_memory` / `try_open_section`.)
    pub fn try_open_filename(
        path: impl AsRef<std::path::Path>,
    ) -> Result<Self, StbError> {
        let bytes = std::fs::read(path).map_err(|_| StbError::FileOpenFailure)?;
        Self::try_open_memory(&bytes)
    }

    /// `try_open_filename` as an `Option`.
    pub fn open_filename(path: impl AsRef<std::path::Path>) -> Option<Self> {
        Self::try_open_filename(path).ok()
    }

    /// stb_vorbis_get_error: the last error, clearing it. Failed seeks
    /// set `SeekInvalid` (past the length) or `SeekWithoutLength` (no
    /// length known); the first length computation on a stream whose
    /// length cannot be found sets `CantFindLastPage`.
    pub fn get_error(&mut self) -> StbError {
        std::mem::replace(&mut self.error, StbError::NoError)
    }

    pub fn info(&self) -> &PushInfo {
        &self.info
    }

    pub fn comment(&self) -> &VorbisComment {
        &self.info.comment
    }

    /// stb_vorbis_stream_length_in_samples: the first link's last-page
    /// (EOS page) granule position, saturating to `0xfffffffe` when the
    /// granule's high word is nonzero, as stb does. When no EOS page
    /// with a granule can be found it returns 0 and sets
    /// `CantFindLastPage` — on the first computation only; stb caches
    /// the unknown result and later calls return 0 silently. For
    /// well-formed streams the granule equals the decoded sample count.
    pub fn stream_length_in_samples(&mut self) -> u64 {
        match self.eos_granule {
            Some(g) if g > u32::MAX as u64 => 0xFFFF_FFFE,
            // stb's SAMPLE_unknown sentinel collides with this one
            // granule value: it is reported as 0, without an error.
            Some(0xFFFF_FFFF) => 0,
            Some(g) => g,
            None => {
                if !self.length_error_reported {
                    self.length_error_reported = true;
                    self.error = StbError::CantFindLastPage;
                }
                0
            }
        }
    }

    pub fn stream_length_in_seconds(&mut self) -> f32 {
        self.stream_length_in_samples() as f32 / self.info.sample_rate.max(1) as f32
    }

    /// Absolute sample position (per channel) of the next sample to be
    /// returned (stb_vorbis_get_sample_offset; always known here).
    pub fn sample_offset(&self) -> u64 {
        self.next_sample
    }

    pub fn at_end(&self) -> bool {
        self.frame_idx >= self.frames.len()
    }

    /// stb_vorbis_get_file_offset (pull mode): byte offset from the start
    /// of the stream (the section start for `open_section`) just past the
    /// last packet the cursor consumed. At open that is the first audio
    /// packet stb pumps; reads advance it frame by frame; `seek_frame`
    /// leaves it past the pumped previous packet, `seek` past the landed
    /// frame's packet. In push mode stb returns 0 (see
    /// [`PushDecoder::file_offset`]).
    pub fn file_offset(&self) -> usize {
        self.file_offset
    }

    fn set_end(&mut self) {
        self.frame_idx = self.frames.len();
        self.pos_in_frame = 0;
        self.next_sample = self.total;
        self.file_offset = self
            .frame_offsets
            .last()
            .copied()
            .unwrap_or(self.initial_offset);
    }

    /// stb_vorbis_seek_frame: position so the next `get_frame_*` returns the
    /// frame containing `sample` (frame start <= sample). Mirrors stb's
    /// `seek_to_sample_coarse` validation: a stream with no known length
    /// fails with `SeekWithoutLength`, a sample past the granule length
    /// with `SeekInvalid`, both leaving the cursor untouched; a sample
    /// exactly at the length lands on the last frame, as stb's linear
    /// search does. (`SeekFailed` covers a nonzero granule length with
    /// no decoded audio at all, which stb's pump would also fail on.)
    pub fn seek_frame(&mut self, sample: u64) -> bool {
        let length = self.stream_length_in_samples();
        if length == 0 {
            self.error = StbError::SeekWithoutLength;
            return false;
        }
        if sample > length {
            self.error = StbError::SeekInvalid;
            return false;
        }
        if self.frames.is_empty() {
            self.error = StbError::SeekFailed;
            return false;
        }
        if sample >= self.total && sample != length {
            self.error = StbError::SeekFailed;
            return false;
        }
        let effective = if sample >= self.total {
            self.total - 1
        } else {
            sample
        };
        let i = self.starts.partition_point(|&s| s <= effective) - 1;
        self.frame_idx = i;
        self.pos_in_frame = 0;
        self.next_sample = self.starts[i];
        // stb's coarse seek pumps the previous packet into the window.
        self.file_offset = if i == 0 {
            self.initial_offset
        } else {
            self.frame_offsets[i - 1]
        };
        true
    }

    /// stb_vorbis_seek: next sample returned is exactly `sample`.
    /// True when `sample <= length` (and the length is known); failures
    /// follow `seek_frame`'s errors and leave the cursor untouched.
    /// `seek(length)` lands at the end; `seek(0)` keeps `seek_frame`'s
    /// file offset, as stb's does (its coarse seek reaches sample 0 via
    /// seek_start without reading a frame through).
    pub fn seek(&mut self, sample: u64) -> bool {
        if !self.seek_frame(sample) {
            return false;
        }
        let idx = self.frame_idx;
        let frame_start = self.starts[idx];
        let frame_len = self.frames[idx].samples() as u64;
        if sample >= frame_start + frame_len {
            // sample == length == (or beyond) the decoded total: at end.
            self.set_end();
            return true;
        }
        if sample == 0 {
            return true;
        }
        self.pos_in_frame = (sample - frame_start) as usize;
        self.next_sample = sample;
        // stb's exact seek reads the landed frame through get_frame_*.
        self.file_offset = self.frame_offsets[idx];
        true
    }

    /// stb_vorbis_seek_start: rewind to the first audio packet and pump
    /// its frame. Unlike `seek(0)` it does not consult the stream
    /// length (stb seeks even when the length is unknown), and it
    /// fails — without setting an error — when there is no audio
    /// packet to pump, again as stb's pump reports plain failure.
    pub fn seek_start(&mut self) -> bool {
        self.frame_idx = 0;
        self.pos_in_frame = 0;
        self.next_sample = 0;
        self.file_offset = self.initial_offset;
        !self.frames.is_empty()
    }

    /// Next whole frame (stb_vorbis_get_frame_float). A cursor left mid-frame
    /// by a samples read or exact seek skips to the following frame, as
    /// stb's per-packet decode does.
    fn next_whole_frame(&mut self) -> Option<PushFrame> {
        if self.pos_in_frame > 0 {
            self.frame_idx += 1;
            self.pos_in_frame = 0;
        }
        let idx = self.frame_idx;
        let f = self.frames.get(idx)?.clone();
        self.frame_idx += 1;
        self.file_offset = self.frame_offsets[idx];
        self.next_sample = if self.frame_idx < self.frames.len() {
            self.starts[self.frame_idx]
        } else {
            self.total
        };
        Some(f)
    }

    pub fn get_frame_float(&mut self) -> Option<PushFrame> {
        self.next_whole_frame()
    }

    /// Collect up to `n` samples per channel (native layout) from the cursor.
    fn collect(&mut self, n: usize) -> Vec<Vec<f32>> {
        let data_c = self.info.channels;
        let mut out = vec![Vec::new(); data_c];
        let mut taken = 0usize;
        while taken < n && self.frame_idx < self.frames.len() {
            let frame = &self.frames[self.frame_idx];
            let avail = frame.samples() - self.pos_in_frame;
            let take = avail.min(n - taken);
            for c in 0..data_c {
                out[c].extend_from_slice(
                    &frame.data[c][self.pos_in_frame..self.pos_in_frame + take],
                );
            }
            self.pos_in_frame += take;
            taken += take;
            self.next_sample += take as u64;
            self.file_offset = self.frame_offsets[self.frame_idx];
            if self.pos_in_frame >= frame.samples() {
                self.frame_idx += 1;
                self.pos_in_frame = 0;
            }
        }
        out
    }

    /// stb_vorbis_get_samples_float: planar, NO coercion (first channels
    /// copied, extra requested channels zero-filled). Returns one vec per
    /// requested channel, length = samples actually read.
    pub fn get_samples_float(&mut self, channels: usize, num_samples: usize) -> Vec<Vec<f32>> {
        if channels == 0 {
            return Vec::new();
        }
        let native = self.collect(num_samples);
        let got = native.first().map_or(0, |c| c.len());
        let mut out: Vec<Vec<f32>> = native.into_iter().take(channels).collect();
        while out.len() < channels {
            out.push(vec![0.0; got]);
        }
        out
    }

    /// stb_vorbis_get_samples_float_interleaved (no coercion).
    pub fn get_samples_float_interleaved(
        &mut self,
        channels: usize,
        num_samples: usize,
    ) -> Vec<f32> {
        if channels == 0 {
            return Vec::new();
        }
        let planar = self.get_samples_float(channels, num_samples);
        let got = planar.first().map_or(0, |c| c.len());
        let mut out = Vec::with_capacity(got * channels);
        for i in 0..got {
            for c in &planar {
                out.push(c[i]);
            }
        }
        out
    }

    fn frame_slices(frame: &PushFrame, samples: usize) -> Vec<&[f32]> {
        frame.data.iter().map(|c| &c[..samples]).collect()
    }

    /// stb_vorbis_get_frame_short: whole next frame coerced to `num_c`
    /// planar channels, truncated to `max_samples` (remainder discarded).
    pub fn get_frame_short(&mut self, num_c: usize, max_samples: usize) -> Vec<Vec<i16>> {
        match self.next_whole_frame() {
            Some(f) => {
                let n = f.samples().min(max_samples);
                convert_slices_planar(&Self::frame_slices(&f, n), num_c)
            }
            None => vec![Vec::new(); num_c],
        }
    }

    /// stb_vorbis_get_frame_short_interleaved (mono delegates to planar).
    pub fn get_frame_short_interleaved(&mut self, num_c: usize, max_shorts: usize) -> Vec<i16> {
        if num_c == 0 {
            let _ = self.next_whole_frame();
            return Vec::new();
        }
        if num_c == 1 {
            let planar = self.get_frame_short(1, max_shorts);
            return planar.into_iter().next().unwrap_or_default();
        }
        match self.next_whole_frame() {
            Some(f) => {
                let n = f.samples().min(max_shorts / num_c);
                convert_slices_interleaved(&Self::frame_slices(&f, n), num_c)
            }
            None => Vec::new(),
        }
    }

    /// stb_vorbis_get_samples_short: planar, spanning frames, WITH coercion.
    pub fn get_samples_short(&mut self, num_c: usize, num_samples: usize) -> Vec<Vec<i16>> {
        if num_c == 0 {
            return Vec::new();
        }
        let native = self.collect(num_samples);
        let slices: Vec<&[f32]> = native.iter().map(|c| c.as_slice()).collect();
        convert_slices_planar(&slices, num_c)
    }

    /// stb_vorbis_get_samples_short_interleaved: spanning, WITH coercion;
    /// reads `num_shorts / channels` samples per channel.
    pub fn get_samples_short_interleaved(
        &mut self,
        num_c: usize,
        num_shorts: usize,
    ) -> Vec<i16> {
        if num_c == 0 {
            return Vec::new();
        }
        let native = self.collect(num_shorts / num_c);
        let slices: Vec<&[f32]> = native.iter().map(|c| c.as_slice()).collect();
        convert_slices_interleaved(&slices, num_c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_to_short_matches_stb_fast_path() {
        // Values worked out from stb's MAGIC/ADDEND macro by hand (f32
        // arithmetic): exact for dyadic inputs, half-LSB ties to even,
        // clamped outside [-1, 1].
        let cases: [(f32, i16); 14] = [
            (0.0, 0),
            (-0.0, 0),
            (1.0, 32767),
            (-1.0, -32768),
            (0.5, 16384),
            (-0.5, -16384),
            (0.25, 8192),
            (-0.25, -8192),
            (1.0 / 32768.0, 1),
            (-1.0 / 32768.0, -1),
            (0.5 / 32768.0, 0),
            (1.5 / 32768.0, 2),
            (2.0, 32767),
            (-2.0, -32768),
        ];
        for (x, want) in cases {
            assert_eq!(float_to_short(x), want, "x={x}");
        }
        assert_eq!(float_to_short(32767.0 / 32768.0), 32767);
    }

    fn frame(channels: &[&[f32]]) -> Vec<Vec<f32>> {
        channels.iter().map(|c| c.to_vec()).collect()
    }

    #[test]
    fn stereo_to_mono_sums_channels() {
        // stb docs: M=1 sums all channels (every position carries MONO).
        let f = frame(&[&[0.25, -0.5], &[0.25, 0.5]]);
        assert_eq!(convert_short_planar(&f, 1), vec![vec![16384, 0]]);
        assert_eq!(convert_short_interleaved(&f, 1), vec![16384, 0]);
    }

    #[test]
    fn mono_to_stereo_duplicates_center() {
        // 1 channel is C (LEFT|RIGHT|MONO): both outputs get it.
        let f = frame(&[&[0.5, -0.25]]);
        assert_eq!(
            convert_short_planar(&f, 2),
            vec![vec![16384, -8192], vec![16384, -8192]]
        );
        assert_eq!(
            convert_short_interleaved(&f, 2),
            vec![16384, 16384, -8192, -8192]
        );
    }

    #[test]
    fn three_and_four_channel_coercion_uses_position_table() {
        // 3ch = L,C,R: left = L+C, right = C+R.
        let f3 = frame(&[&[0.25], &[0.25], &[0.25]]);
        assert_eq!(convert_short_planar(&f3, 2), vec![vec![16384], vec![16384]]);
        // 4ch = L,R,L,R: left = ch0+ch2, right = ch1+ch3.
        let f4 = frame(&[&[0.5], &[0.25], &[0.25], &[-0.25]]);
        assert_eq!(convert_short_planar(&f4, 2), vec![vec![24576], vec![0]]);
    }

    #[test]
    fn expansion_and_oversized_inputs_fall_back_to_copy_and_zero() {
        // num_c > 2: first channels copied, rest zero (no coercion).
        let f = frame(&[&[0.5], &[0.25]]);
        assert_eq!(
            convert_short_planar(&f, 4),
            vec![vec![16384], vec![8192], vec![0], vec![0]]
        );
        // data_c > 6: no coercion either; first min(M, N) copied.
        let f7 = frame(&[&[0.5], &[0.25], &[1.0], &[1.0], &[1.0], &[1.0], &[1.0]]);
        assert_eq!(convert_short_planar(&f7, 2), vec![vec![16384], vec![8192]]);
        assert_eq!(convert_short_interleaved(&f7, 3), vec![16384, 8192, 32767]);
        // Same channel count: straight copy.
        assert_eq!(convert_short_interleaved(&f, 2), vec![16384, 8192]);
        // Degenerate requests.
        assert!(convert_short_planar(&f, 0).is_empty());
        assert!(convert_short_interleaved(&[], 2).is_empty());
    }
}
