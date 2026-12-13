//! The `IMFSourceReader` boundary behind [`crate::media_decoder`]: the reader calls as a Rust trait, the
//! Media-Foundation rules on top (stream selection, format, time 0, frame conversion, audio), and a mock reader so the
//! rules run on every platform.
//!
//! On Windows the trait is implemented by raw COM vtable calls (`cfg(windows)`, all `unsafe` and documented there);
//! `open_com` creates the source reader. On other platforms only the mock exists, for the tests.

use crate::media_decoder::{AudioTrack, Decoder, Frame, Info};
use crate::video_media;
use std::collections::BTreeMap;

/// The stream ids `IMFSourceReader` uses.
pub const ALL_STREAMS: u32 = 0xFFFF_FFFE;
pub const FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
pub const FIRST_AUDIO_STREAM: u32 = 0xFFFF_FFFD;
pub const MEDIA_SOURCE: u32 = 0xFFFF_FFFF;

/// `MF_SOURCE_READERF_*` flags.
pub const FLAG_END_OF_STREAM: u32 = 0x1;
pub const FLAG_ERROR: u32 = 0x2;
pub const FLAG_CURRENT_MEDIA_TYPE_CHANGED: u32 = 0x8;

/// A failed HRESULT.
pub const E_FAIL: i32 = 0x8000_4005u32 as i32;

/// What a media type says (the attributes the decoder reads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaTypeInfo {
    pub major_video: bool,
    pub major_audio: bool,
    pub subtype_rgb32: bool,
    pub subtype_float: bool,
    pub frame_w: u32,
    pub frame_h: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub stride: i32,
    /// (offset x, offset y, width, height) of the picture inside the coded frame.
    pub aperture: Option<(i32, i32, i32, i32)>,
    pub channels: u32,
    pub sample_rate: u32,
    pub bits: u32,
}

impl MediaTypeInfo {
    pub fn fps(&self) -> f64 {
        if self.fps_num > 0 && self.fps_den > 0 { self.fps_num as f64 / self.fps_den as f64 } else { 0.0 }
    }
}

/// One decoded buffer from the reader.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleData {
    pub timestamp: i64,
    pub bytes: Vec<u8>,
    /// The row stride (negative: bottom-up buffers).
    pub pitch: i32,
}

/// One `ReadSample` result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadSample {
    pub stream_index: u32,
    pub flags: u32,
    pub timestamp: i64,
    pub sample: Option<SampleData>,
}

/// The `IMFSourceReader` calls the decoder makes. `Err` is an HRESULT.
pub trait SourceReader {
    fn set_stream_selection(&mut self, stream: u32, selected: bool) -> Result<(), i32>;
    /// `MF_PD_DURATION` in seconds.
    fn duration(&mut self) -> Result<f64, i32>;
    fn native_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32>;
    /// Sets RGB32 output on the first video stream and returns its current type.
    fn set_video_type(&mut self) -> Result<MediaTypeInfo, i32>;
    /// Sets float audio output (at `rate` when given) and returns its current type.
    fn set_audio_type(&mut self, rate: Option<u32>) -> Result<MediaTypeInfo, i32>;
    fn current_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32>;
    /// Media time (the origin included).
    fn set_position(&mut self, seconds: f64) -> Result<(), i32>;
    fn read_sample(&mut self, stream: u32) -> Result<ReadSample, i32>;
}

/// A decoder over the reader: it keeps the first frame's timestamp as time 0 and turns samples into [`Frame`]s.
pub struct MfReader {
    reader: Box<dyn SourceReader>,
    info: Info,
    format: MediaTypeInfo,
    origin: f64,
}

impl MfReader {
    /// Opens the reader: no stream selected, the duration, whether there is sound, then RGB32 video.
    /// `None` when the file has neither a picture nor sound.
    pub fn open(mut reader: Box<dyn SourceReader>) -> Option<Self> {
        let _ = reader.set_stream_selection(ALL_STREAMS, false);
        let mut info = Info { duration: reader.duration().unwrap_or(0.0), ..Default::default() };
        info.has_audio = reader.native_type(FIRST_AUDIO_STREAM).is_ok();
        if let Ok(native) = reader.native_type(FIRST_VIDEO_STREAM) {
            info.fps = native.fps();
            if reader.set_stream_selection(FIRST_VIDEO_STREAM, true).is_ok() {
                if let Ok(format) = reader.set_video_type() {
                    info.width = format.frame_w as i32;
                    info.height = format.frame_h as i32;
                    // the first frame's own timestamp is time 0
                    let origin = match reader.read_sample(FIRST_VIDEO_STREAM) {
                        Ok(ReadSample { sample: Some(sample), .. }) => video_media::origin_of(sample.timestamp),
                        _ => 0.0,
                    };
                    let _ = reader.set_position(origin);
                    info.has_video = true;
                    if info.fps <= 0.0 {
                        info.fps = 30.0;
                    }
                    return Some(Self { reader, info, format, origin });
                }
            }
        }
        if info.has_audio {
            Some(Self { reader, info, format: MediaTypeInfo::default(), origin: 0.0 })
        } else {
            None
        }
    }

    pub fn format(&self) -> &MediaTypeInfo {
        &self.format
    }

    pub fn origin(&self) -> f64 {
        self.origin
    }
}

/// A sample as a picture: the display aperture, the stride (bottom-up rows first), opaque BGRA.
pub fn frame_from_sample(format: &MediaTypeInfo, sample: &SampleData) -> Option<Frame> {
    let a = video_media::aperture(format.frame_w as i32, format.frame_h as i32, format.aperture);
    if a.width <= 0 || a.height <= 0 {
        return None;
    }
    let pitch = if sample.pitch != 0 {
        sample.pitch
    } else if format.stride != 0 {
        format.stride
    } else {
        format.frame_w as i32 * 4
    };
    let base = video_media::bottom_up_base(pitch, format.frame_h as i32);
    let row_bytes = a.width as usize * 4;
    let mut bgra = vec![0u8; row_bytes * a.height as usize];
    for y in 0..a.height {
        let src = base + video_media::row_offset(y, pitch, a.top, a.left);
        if src < 0 || src as usize + row_bytes > sample.bytes.len() {
            return None;
        }
        let dst = y as usize * row_bytes;
        bgra[dst..dst + row_bytes].copy_from_slice(&sample.bytes[src as usize..src as usize + row_bytes]);
    }
    video_media::force_alpha(&mut bgra);
    Some(Frame { bgra, width: a.width, height: a.height, time: 0.0 })
}

impl Decoder for MfReader {
    fn info(&self) -> Info {
        self.info.clone()
    }

    fn seek(&mut self, seconds: f64) -> bool {
        self.info.has_video && self.reader.set_position(seconds.max(0.0) + self.origin).is_ok()
    }

    fn next_frame(&mut self) -> Option<Frame> {
        if !self.info.has_video {
            return None;
        }
        for _ in 0..64 {
            let read = self.reader.read_sample(FIRST_VIDEO_STREAM).ok()?;
            if read.flags & (FLAG_END_OF_STREAM | FLAG_ERROR) != 0 {
                return None;
            }
            if read.flags & FLAG_CURRENT_MEDIA_TYPE_CHANGED != 0 {
                self.format = self.reader.current_type(FIRST_VIDEO_STREAM).ok()?;
            }
            let Some(sample) = read.sample else { continue };
            if let Some(frame) = frame_from_sample(&self.format, &sample) {
                return Some(Frame { time: sample.timestamp as f64 / 1.0e7 - self.origin, ..frame });
            }
        }
        None
    }

    fn decode_audio(&mut self, rate: f64) -> Option<AudioTrack> {
        if !self.info.has_audio {
            return None;
        }
        self.reader.set_stream_selection(FIRST_AUDIO_STREAM, true).ok()?;
        let format = self.reader.set_audio_type(Some(rate.round().max(1.0) as u32)).ok()?;
        let channels = format.channels.max(1) as usize;
        let file_rate = format.sample_rate as f64;
        let mut stereo: Vec<f32> = Vec::new();
        loop {
            let read = self.reader.read_sample(FIRST_AUDIO_STREAM).ok()?;
            if read.flags & (FLAG_END_OF_STREAM | FLAG_ERROR) != 0 {
                break;
            }
            if let Some(sample) = read.sample {
                let floats: Vec<f32> = sample
                    .bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                stereo.extend(video_media::downmix_stereo(&floats, channels));
            }
        }
        if stereo.is_empty() {
            return None;
        }
        Some(AudioTrack { rate, samples: video_media::resample_stereo_to_i16(&stereo, file_rate, rate) })
    }
}

/// A scripted [`SourceReader`] for the tests.
#[derive(Debug, Default)]
pub struct MockSourceReader {
    pub video_native: Option<MediaTypeInfo>,
    pub audio_native: Option<MediaTypeInfo>,
    pub video_format: MediaTypeInfo,
    pub audio_format: MediaTypeInfo,
    pub duration: f64,
    pub samples: BTreeMap<u32, Vec<ReadSample>>,
    at: BTreeMap<u32, usize>,
    pub calls: std::rc::Rc<std::cell::RefCell<Vec<Call>>>,
    pub position: Option<f64>,
}

/// A recorded mock call.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    SetStreamSelection(u32, bool),
    Duration,
    NativeType(u32),
    SetVideoType,
    SetAudioType(Option<u32>),
    CurrentType(u32),
    SetPosition(f64),
    ReadSample(u32),
}

impl MockSourceReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// The call log, kept after the reader is boxed.
    pub fn shared_calls(&self) -> std::rc::Rc<std::cell::RefCell<Vec<Call>>> {
        self.calls.clone()
    }

    fn record(&self, call: Call) {
        self.calls.borrow_mut().push(call);
    }

    /// A video reader: its type, the given samples.
    pub fn with_video(format: MediaTypeInfo, samples: Vec<ReadSample>) -> Self {
        let mut me = Self { video_native: Some(format.clone()), video_format: format, ..Self::new() };
        me.samples.insert(FIRST_VIDEO_STREAM, samples);
        me
    }

    pub fn with_audio(format: MediaTypeInfo, samples: Vec<ReadSample>) -> Self {
        let mut me = Self { audio_native: Some(format.clone()), audio_format: format, ..Self::new() };
        me.samples.insert(FIRST_AUDIO_STREAM, samples);
        me
    }

    fn sample(&mut self, stream: u32) -> ReadSample {
        let at = self.at.entry(stream).or_insert(0);
        let list = self.samples.entry(stream).or_default();
        let out = list.get(*at).cloned().unwrap_or(ReadSample { stream_index: stream, flags: FLAG_END_OF_STREAM, ..Default::default() });
        *at += 1;
        out
    }
}

impl SourceReader for MockSourceReader {
    fn set_stream_selection(&mut self, stream: u32, selected: bool) -> Result<(), i32> {
        self.record(Call::SetStreamSelection(stream, selected));
        Ok(())
    }
    fn duration(&mut self) -> Result<f64, i32> {
        self.record(Call::Duration);
        Ok(self.duration)
    }
    fn native_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32> {
        self.record(Call::NativeType(stream));
        match stream {
            FIRST_VIDEO_STREAM => self.video_native.clone().ok_or(E_FAIL),
            FIRST_AUDIO_STREAM => self.audio_native.clone().ok_or(E_FAIL),
            _ => Err(E_FAIL),
        }
    }
    fn set_video_type(&mut self) -> Result<MediaTypeInfo, i32> {
        self.record(Call::SetVideoType);
        Ok(self.video_format.clone())
    }
    fn set_audio_type(&mut self, rate: Option<u32>) -> Result<MediaTypeInfo, i32> {
        self.record(Call::SetAudioType(rate));
        Ok(self.audio_format.clone())
    }
    fn current_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32> {
        self.record(Call::CurrentType(stream));
        Ok(match stream {
            FIRST_VIDEO_STREAM => self.video_format.clone(),
            FIRST_AUDIO_STREAM => self.audio_format.clone(),
            _ => MediaTypeInfo::default(),
        })
    }
    fn set_position(&mut self, seconds: f64) -> Result<(), i32> {
        self.record(Call::SetPosition(seconds));
        self.position = Some(seconds);
        self.at.clear(); // play from the start again
        Ok(())
    }
    fn read_sample(&mut self, stream: u32) -> Result<ReadSample, i32> {
        self.record(Call::ReadSample(stream));
        Ok(self.sample(stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video_format() -> MediaTypeInfo {
        MediaTypeInfo {
            major_video: true,
            subtype_rgb32: true,
            frame_w: 4,
            frame_h: 4,
            fps_num: 25,
            fps_den: 1,
            stride: 16,
            ..Default::default()
        }
    }

    fn sample(timestamp: i64, bytes: Vec<u8>) -> ReadSample {
        ReadSample {
            stream_index: FIRST_VIDEO_STREAM,
            timestamp,
            sample: Some(SampleData { timestamp, bytes, pitch: 16 }),
            ..Default::default()
        }
    }

    #[test]
    fn open_selects_the_video_stream_and_makes_the_first_frame_time_zero() {
        let format = video_format();
        let mut first = vec![0u8; 64];
        first[0] = 7;
        let mut second = vec![0u8; 64];
        second[0] = 9;
        let mock = MockSourceReader::with_video(format, vec![sample(800_000, first), sample(1_000_000, second)]);
        let calls = mock.shared_calls();
        let mut reader = MfReader::open(Box::new(mock)).unwrap();
        assert!(reader.info().has_video);
        assert_eq!(reader.info().fps, 25.0);
        assert_eq!(reader.info().width, 4);
        assert_eq!(reader.origin(), 0.08);

        // the first sample was read for the origin, then the position went back to it
        let calls = calls.borrow();
        assert!(calls.contains(&Call::SetStreamSelection(ALL_STREAMS, false)));
        assert!(calls.contains(&Call::SetStreamSelection(FIRST_VIDEO_STREAM, true)));
        assert!(calls.contains(&Call::SetVideoType));
        assert!(calls.contains(&Call::SetPosition(0.08)));
        drop(calls);

        let frame = reader.next_frame().unwrap();
        assert_eq!(frame.time, 0.0);
        assert_eq!(frame.bgra[0], 7);
        assert_eq!(frame.bgra[3], 255);
        let frame = reader.next_frame().unwrap();
        assert!((frame.time - 0.02).abs() < 1e-9);
        assert!(reader.next_frame().is_none()); // end of the script
    }

    #[test]
    fn frame_conversion_uses_the_aperture_flips_bottom_up_and_sets_alpha() {
        let format = MediaTypeInfo {
            aperture: Some((1, 1, 2, 2)),
            frame_w: 4,
            frame_h: 4,
            stride: -16,
            ..video_format()
        };
        // rows 0..3, each 16 bytes; a pixel is (row*16 + x*4) .. +3
        let bytes: Vec<u8> = (0..64).map(|i| i as u8).collect();
        let s = SampleData { timestamp: 0, bytes, pitch: -16 };
        let frame = frame_from_sample(&format, &s).unwrap();
        assert_eq!((frame.width, frame.height), (2, 2));
        // bottom-up: the top row is the last in memory; the aperture starts at (1, 1)
        let row = |y: usize| (2 - y) * 16 + 1 * 4;
        assert_eq!(&frame.bgra[0..4], &[row(0) as u8, row(0) as u8 + 1, row(0) as u8 + 2, 255]);
        assert_eq!(&frame.bgra[4..8], &[row(0) as u8 + 4, row(0) as u8 + 5, row(0) as u8 + 6, 255]);
        assert_eq!(&frame.bgra[8..12], &[row(1) as u8, row(1) as u8 + 1, row(1) as u8 + 2, 255]);
        // a buffer too short: no frame
        assert!(frame_from_sample(&format, &SampleData { bytes: vec![0; 3], ..s.clone() }).is_none());
    }

    #[test]
    fn audio_samples_are_downmixed_and_resampled() {
        let format = MediaTypeInfo { major_audio: true, subtype_float: true, channels: 2, sample_rate: 48000, bits: 32, ..Default::default() };
        let floats: [f32; 8] = [0.0, 0.0, 0.5, -0.5, 1.0, -1.0, 0.25, -0.25];
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        let block = ReadSample {
            stream_index: FIRST_AUDIO_STREAM,
            sample: Some(SampleData { timestamp: 0, bytes, pitch: 0 }),
            ..Default::default()
        };
        let mock = MockSourceReader::with_audio(format, vec![block]);
        let mut reader = MfReader::open(Box::new(mock)).unwrap();
        assert!(reader.info().has_audio && !reader.info().has_video);
        let track = reader.decode_audio(24000.0).unwrap();
        assert_eq!(track.rate, 24000.0);
        // 4 frames in, 2 frames out at half the rate
        assert_eq!(track.samples.len(), 4);
        assert_eq!(track.samples[0], 0);
        assert_eq!(track.samples[1], 0);
    }

    #[test]
    fn a_file_with_neither_picture_nor_sound_does_not_open() {
        assert!(MfReader::open(Box::new(MockSourceReader::new())).is_none());
    }
}

// --- Windows: the raw IMFSourceReader COM boundary ---------------------------------------------------------------

/// The `IMFSourceReader` COM implementation (`cfg(windows)`), all of it `unsafe`.
///
/// The COM interfaces are called through their vtable: `IUnknown` (0 QueryInterface, 1 AddRef, 2 Release), the
/// `IMFAttributes` methods `IMFMediaType` inherits (7 GetUINT32, 10 GetGUID, 15 GetBlob, 21 SetUINT32, 24 SetGUID), the
/// `IMFSourceReader` methods (4 SetStreamSelection, 5 GetNativeMediaType, 6 GetCurrentMediaType, 7 SetCurrentMediaType,
/// 8 SetCurrentPosition, 9 ReadSample, 12 GetPresentationAttribute), `IMFSample` (4 GetTimeStamp,
/// 8 ConvertToContiguousBuffer) and `IMFMediaBuffer` (3 Lock, 4 Unlock). The GUIDs are the Media Foundation SDK's.
///
/// SAFETY: every call takes a live COM pointer created by `open_com` (or returned by the SDK), on the thread that
/// created the reader; `ComSourceReader` releases what it owns on `Drop`. The apartment is multithreaded
/// (`CoInitializeEx` with `COINIT_MULTITHREADED`), and `PROPVARIANT` is laid out for 64-bit Windows.
#[cfg(windows)]
mod com {
    // Every operation in an `unsafe fn` here is covered by the module's SAFETY note above.
    #![allow(unsafe_op_in_unsafe_fn)]

    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    type Hr = i32;
    type U32 = u32;
    type Bool = i32;

    const RPC_E_CHANGED_MODE: Hr = 0x8001_0106u32 as i32;
    const MF_VERSION: U32 = 0x0002_0070;
    const MFSTARTUP_LITE: U32 = 1;
    const VT_UI8: u16 = 21;
    const VT_I8: u16 = 20;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
        Guid { data1, data2, data3, data4 }
    }

    const GUID_NULL: Guid = guid(0, 0, 0, [0; 8]);
    const MF_MT_MAJOR_TYPE: Guid = guid(0x48eba18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
    const MF_MT_SUBTYPE: Guid = guid(0xf7e34c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
    const MF_MEDIA_TYPE_VIDEO: Guid = guid(0x73646976, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    const MF_MEDIA_TYPE_AUDIO: Guid = guid(0x73647561, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    const MF_VIDEO_FORMAT_RGB32: Guid = guid(0x00000016, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    const MF_AUDIO_FORMAT_FLOAT: Guid = guid(0x00000003, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    const MF_MT_FRAME_SIZE: Guid = guid(0x1652c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
    const MF_MT_FRAME_RATE: Guid = guid(0xc459a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
    const MF_MT_DEFAULT_STRIDE: Guid = guid(0x644b4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
    const MF_MT_MINIMUM_DISPLAY_APERTURE: Guid = guid(0xd7388766, 0x18fe, 0x48c6, [0xa1, 0x77, 0xee, 0x89, 0x48, 0x67, 0xc8, 0xc4]);
    const MF_MT_AUDIO_NUM_CHANNELS: Guid = guid(0x37e48bf5, 0x645e, 0x4c5b, [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a]);
    const MF_MT_AUDIO_SAMPLES_PER_SECOND: Guid = guid(0x5faeeae7, 0x0290, 0x4c31, [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba]);
    const MF_MT_AUDIO_BITS_PER_SAMPLE: Guid = guid(0xf2deb57f, 0x40fa, 0x4764, [0xaa, 0x33, 0xed, 0x4f, 0x2d, 0x1f, 0xf6, 0x69]);
    const MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING: Guid =
        guid(0xfb394f3d, 0xccf1, 0x42ee, [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d]);
    const MF_PD_DURATION: Guid = guid(0x6c990d33, 0xbb8e, 0x477a, [0x85, 0x98, 0x0d, 0x5d, 0x96, 0xfc, 0xd8, 0x8a]);

    /// `PROPVARIANT` on 64-bit Windows.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PropVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        data: [u64; 2],
    }

    impl PropVariant {
        fn zero() -> Self {
            Self { vt: 0, r1: 0, r2: 0, r3: 0, data: [0; 2] }
        }
        fn i8(value: i64) -> Self {
            Self { vt: VT_I8, data: [value as u64, 0], ..Self::zero() }
        }
        fn as_u64(&self) -> Option<u64> {
            (self.vt == VT_UI8).then(|| self.data[0])
        }
    }

    /// `MFVideoArea`: `MFOffset OffsetX; SIZE Area;`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct MfOffset {
        fract: u16,
        value: i16,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct MfSize {
        cx: i32,
        cy: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct MfVideoArea {
        offset_x: MfOffset,
        offset_y: MfOffset,
        area: MfSize,
    }

    macro_rules! com_call {
        ($this:expr, $index:expr, fn($($arg:ty),*) -> $ret:ty $(, $value:expr)*) => {{
            let this = $this as *mut c_void;
            // SAFETY: `this` is a live COM interface pointer and the vtable slot has this signature (documented on
            // the module); the arguments match it.
            unsafe {
                let vtable = *(this as *mut *const *const c_void);
                let method: unsafe extern "system" fn(*mut c_void $(, $arg)*) -> $ret =
                    std::mem::transmute(*vtable.add($index));
                method(this $(, $value)*)
            }
        }};
    }

    fn check(hr: Hr) -> Result<(), Hr> {
        if hr >= 0 { Ok(()) } else { Err(hr) }
    }

    /// `IUnknown::Release`.
    unsafe fn release(ptr: *mut c_void) {
        if !ptr.is_null() {
            let _: U32 = com_call!(ptr, 2, fn() -> U32);
        }
    }

    unsafe fn attr_set_u32(obj: *mut c_void, key: *const Guid, value: U32) -> Hr {
        com_call!(obj, 21, fn(*const Guid, U32) -> Hr, key, value)
    }
    unsafe fn attr_get_u32(obj: *mut c_void, key: *const Guid, out: *mut U32) -> Hr {
        com_call!(obj, 7, fn(*const Guid, *mut U32) -> Hr, key, out)
    }
    unsafe fn attr_set_guid(obj: *mut c_void, key: *const Guid, value: *const Guid) -> Hr {
        com_call!(obj, 24, fn(*const Guid, *const Guid) -> Hr, key, value)
    }
    unsafe fn attr_get_guid(obj: *mut c_void, key: *const Guid, out: *mut Guid) -> Hr {
        com_call!(obj, 10, fn(*const Guid, *mut Guid) -> Hr, key, out)
    }
    unsafe fn attr_get_blob(obj: *mut c_void, key: *const Guid, buf: *mut u8, size: U32, out: *mut U32) -> Hr {
        com_call!(obj, 15, fn(*const Guid, *mut u8, U32, *mut U32) -> Hr, key, buf, size, out)
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, co_init: U32) -> Hr;
        fn CoUninitialize();
    }
    #[link(name = "mfplat")]
    unsafe extern "system" {
        fn MFStartup(version: U32, flags: U32) -> Hr;
        fn MFShutdown() -> Hr;
        fn MFCreateAttributes(out: *mut *mut c_void, initial: U32) -> Hr;
        fn MFCreateMediaType(out: *mut *mut c_void) -> Hr;
        fn MFGetAttributeSize(attributes: *mut c_void, key: *const Guid, width: *mut U32, height: *mut U32) -> Hr;
        fn MFGetAttributeRatio(attributes: *mut c_void, key: *const Guid, num: *mut U32, den: *mut U32) -> Hr;
    }
    #[link(name = "mfreadwrite")]
    unsafe extern "system" {
        fn MFCreateSourceReaderFromURL(url: *const u16, attributes: *mut c_void, out: *mut *mut c_void) -> Hr;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn media_type_info(media_type: *mut c_void) -> Result<MediaTypeInfo, Hr> {
        let mut major = Guid::default();
        check(attr_get_guid(media_type, &MF_MT_MAJOR_TYPE, &mut major))?;
        let mut subtype = Guid::default();
        check(attr_get_guid(media_type, &MF_MT_SUBTYPE, &mut subtype))?;
        let mut info = MediaTypeInfo {
            major_video: major == MF_MEDIA_TYPE_VIDEO,
            major_audio: major == MF_MEDIA_TYPE_AUDIO,
            subtype_rgb32: subtype == MF_VIDEO_FORMAT_RGB32,
            subtype_float: subtype == MF_AUDIO_FORMAT_FLOAT,
            ..Default::default()
        };
        if info.major_video {
            let (mut w, mut h) = (0, 0);
            if MFGetAttributeSize(media_type, &MF_MT_FRAME_SIZE, &mut w, &mut h) >= 0 {
                info.frame_w = w;
                info.frame_h = h;
            }
            let (mut num, mut den) = (0, 0);
            if MFGetAttributeRatio(media_type, &MF_MT_FRAME_RATE, &mut num, &mut den) >= 0 {
                info.fps_num = num;
                info.fps_den = den;
            }
            let mut stride = 0;
            if attr_get_u32(media_type, &MF_MT_DEFAULT_STRIDE, &mut stride) >= 0 {
                info.stride = stride as i32;
            }
            let mut area = MfVideoArea::default();
            let mut size = 0;
            if attr_get_blob(
                media_type,
                &MF_MT_MINIMUM_DISPLAY_APERTURE,
                &mut area as *mut _ as *mut u8,
                std::mem::size_of::<MfVideoArea>() as U32,
                &mut size,
            ) >= 0
                && size as usize == std::mem::size_of::<MfVideoArea>()
            {
                info.aperture = Some((area.offset_x.value as i32, area.offset_y.value as i32, area.area.cx, area.area.cy));
            }
        }
        if info.major_audio {
            let mut value = 0;
            if attr_get_u32(media_type, &MF_MT_AUDIO_NUM_CHANNELS, &mut value) >= 0 {
                info.channels = value;
            }
            if attr_get_u32(media_type, &MF_MT_AUDIO_SAMPLES_PER_SECOND, &mut value) >= 0 {
                info.sample_rate = value;
            }
            if attr_get_u32(media_type, &MF_MT_AUDIO_BITS_PER_SAMPLE, &mut value) >= 0 {
                info.bits = value;
            }
        }
        Ok(info)
    }

    /// The COM `IMFSourceReader`.
    pub struct ComSourceReader {
        reader: *mut c_void,
        co_initialized: bool,
    }

    impl SourceReader for ComSourceReader {
        fn set_stream_selection(&mut self, stream: u32, selected: bool) -> Result<(), i32> {
            // SAFETY: the reader from open_com is live.
            check(com_call!(self.reader, 4, fn(U32, Bool) -> Hr, stream, selected as Bool))
        }

        fn duration(&mut self) -> Result<f64, i32> {
            let mut var = PropVariant::zero();
            // SAFETY: the reader is live; the PROPVARIANT is a local.
            let hr = com_call!(self.reader, 12, fn(U32, *const Guid, *mut PropVariant) -> Hr, MEDIA_SOURCE, &MF_PD_DURATION, &mut var);
            check(hr)?;
            Ok(var.as_u64().map(|q| q as f64 / 1.0e7).unwrap_or(0.0))
        }

        fn native_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32> {
            let mut media_type: *mut c_void = ptr::null_mut();
            // SAFETY: the reader is live; media_type comes back owned.
            let hr = com_call!(self.reader, 5, fn(U32, U32, *mut *mut c_void) -> Hr, stream, 0, &mut media_type);
            check(hr)?;
            // SAFETY: media_type is the type the SDK just made.
            let info = unsafe { media_type_info(media_type) };
            unsafe { release(media_type) };
            info
        }

        fn set_video_type(&mut self) -> Result<MediaTypeInfo, i32> {
            let mut media_type: *mut c_void = ptr::null_mut();
            // SAFETY: SDK call; media_type is released below.
            unsafe {
                check(MFCreateMediaType(&mut media_type))?;
                let mut hr = attr_set_guid(media_type, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO);
                if hr >= 0 {
                    hr = attr_set_guid(media_type, &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_RGB32);
                }
                if hr >= 0 {
                    hr = com_call!(self.reader, 7, fn(U32, *mut U32, *mut c_void) -> Hr, FIRST_VIDEO_STREAM, ptr::null_mut(), media_type);
                }
                release(media_type);
                check(hr)?;
            }
            self.current_type(FIRST_VIDEO_STREAM)
        }

        fn set_audio_type(&mut self, _rate: Option<u32>) -> Result<MediaTypeInfo, i32> {
            let mut media_type: *mut c_void = ptr::null_mut();
            // SAFETY: SDK call; media_type is released below. Only the float subtype is asked: the file's own
            // channel count and rate come back, and the Rust side downmixes and resamples.
            unsafe {
                check(MFCreateMediaType(&mut media_type))?;
                let mut hr = attr_set_guid(media_type, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_AUDIO);
                if hr >= 0 {
                    hr = attr_set_guid(media_type, &MF_MT_SUBTYPE, &MF_AUDIO_FORMAT_FLOAT);
                }
                if hr >= 0 {
                    hr = com_call!(self.reader, 7, fn(U32, *mut U32, *mut c_void) -> Hr, FIRST_AUDIO_STREAM, ptr::null_mut(), media_type);
                }
                release(media_type);
                check(hr)?;
            }
            self.current_type(FIRST_AUDIO_STREAM)
        }

        fn current_type(&mut self, stream: u32) -> Result<MediaTypeInfo, i32> {
            let mut media_type: *mut c_void = ptr::null_mut();
            // SAFETY: the reader is live; media_type comes back owned.
            let hr = com_call!(self.reader, 6, fn(U32, *mut *mut c_void) -> Hr, stream, &mut media_type);
            check(hr)?;
            // SAFETY: media_type is the type the SDK just made.
            let info = unsafe { media_type_info(media_type) };
            unsafe { release(media_type) };
            info
        }

        fn set_position(&mut self, seconds: f64) -> Result<(), i32> {
            let mut var = PropVariant::i8((seconds.max(0.0) * 1.0e7).round() as i64);
            // SAFETY: the reader is live; the PROPVARIANT is a local.
            check(com_call!(self.reader, 8, fn(*const Guid, *mut PropVariant) -> Hr, &GUID_NULL, &mut var))
        }

        fn read_sample(&mut self, stream: u32) -> Result<ReadSample, i32> {
            let (mut actual, mut flags, mut timestamp) = (0u32, 0u32, 0i64);
            let mut sample: *mut c_void = ptr::null_mut();
            // SAFETY: the reader is live; sample comes back owned.
            let hr = com_call!(
                self.reader, 9, fn(U32, *mut U32, *mut U32, *mut i64, *mut *mut c_void) -> Hr, stream, &mut actual, &mut flags, &mut timestamp, &mut sample
            );
            check(hr)?;
            let mut data = None;
            if !sample.is_null() {
                let mut sample_time = timestamp;
                // SAFETY: sample is live.
                let hr = com_call!(sample, 4, fn(*mut i64) -> Hr, &mut sample_time);
                if hr < 0 {
                    sample_time = timestamp;
                }
                let mut buffer: *mut c_void = ptr::null_mut();
                // SAFETY: sample is live; buffer comes back owned.
                let hr = com_call!(sample, 8, fn(*mut *mut c_void) -> Hr, &mut buffer);
                if hr >= 0 && !buffer.is_null() {
                    let (mut bytes_ptr, mut max, mut len) = (ptr::null_mut::<u8>(), 0u32, 0u32);
                    // SAFETY: buffer is live; the lock gives a view of len bytes, unlocked below.
                    let hr = com_call!(buffer, 3, fn(*mut *mut u8, *mut U32, *mut U32) -> Hr, &mut bytes_ptr, &mut max, &mut len);
                    if hr >= 0 && !bytes_ptr.is_null() {
                        // SAFETY: the buffer locked len bytes at bytes_ptr.
                        let bytes = unsafe { std::slice::from_raw_parts(bytes_ptr, len as usize) }.to_vec();
                        // SAFETY: unlock the buffer once.
                        let _: Hr = com_call!(buffer, 4, fn() -> Hr);
                        data = Some(SampleData { timestamp: sample_time, bytes, pitch: 0 });
                    }
                    // SAFETY: buffer is owned here.
                    unsafe { release(buffer) };
                }
                // SAFETY: sample is owned here.
                unsafe { release(sample) };
            }
            Ok(ReadSample { stream_index: actual, flags, timestamp, sample: data })
        }
    }

    impl Drop for ComSourceReader {
        fn drop(&mut self) {
            // SAFETY: release the reader once, then the process-wide Media Foundation and COM counts this host took.
            unsafe {
                release(self.reader);
                let _ = MFShutdown();
                if self.co_initialized {
                    CoUninitialize();
                }
            }
        }
    }

    /// Opens a file through Media Foundation and wraps it in the decoder.
    pub fn open_com(path: &str) -> Option<MfReader> {
        // SAFETY: COM and Media Foundation are initialized here, on the calling (UI) thread, and released with the
        // reader; every pointer is checked before use.
        unsafe {
            let hr = CoInitializeEx(ptr::null_mut(), 0);
            let co_initialized = hr >= 0;
            if !co_initialized && hr != RPC_E_CHANGED_MODE {
                return None;
            }
            if MFStartup(MF_VERSION, MFSTARTUP_LITE) < 0 {
                if co_initialized {
                    CoUninitialize();
                }
                return None;
            }
            let mut attributes: *mut c_void = ptr::null_mut();
            if MFCreateAttributes(&mut attributes, 2) < 0 {
                let _ = MFShutdown();
                if co_initialized {
                    CoUninitialize();
                }
                return None;
            }
            attr_set_u32(attributes, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            let url = wide(path);
            let mut reader: *mut c_void = ptr::null_mut();
            let hr = MFCreateSourceReaderFromURL(url.as_ptr(), attributes, &mut reader);
            release(attributes);
            if hr < 0 || reader.is_null() {
                let _ = MFShutdown();
                if co_initialized {
                    CoUninitialize();
                }
                return None;
            }
            MfReader::open(Box::new(ComSourceReader { reader, co_initialized }))
        }
    }
}

#[cfg(windows)]
pub use com::{open_com, ComSourceReader};
