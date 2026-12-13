//! The platform video decoders. The OS calls live here; the models they feed are in
//! [`crate::video_media`]:
//!
//! - Windows: Media Foundation through the raw COM vtables (no `windows` crate in the
//!   workspace), documented `unsafe`.
//! - macOS: the AVFoundation boundary through the ObjC runtime (documented `unsafe`); the
//!   AVAssetReader frame / audio outputs are the host's side of that boundary.
//!
//! On other systems nothing is compiled: the system decoder does not exist there (ffmpeg is the
//! fallback), and [`crate::video_media::native_backend_name`] says so.

#[cfg(windows)]
pub mod windows {
    //! Media Foundation source reader: raw COM vtable calls.
    //!
    //! Every COM call here is `unsafe` because the pointers come from the OS: the vtables are
    //! `#[repr(C)]` structs whose field order is the interface's method order (the vtable layout
    //! is the ABI), and each object is released exactly once.

    use std::ffi::c_void;
    use std::ptr;
    use std::sync::Arc;

    use crate::video_media::{AudioTrack, Frame, Info, Reader, SystemDecoder};

    type Ptr = *mut c_void;
    type Hr = i32;
    const S_OK: Hr = 0;

    const MF_VERSION: u32 = 0x0002_0070; // (MF_SDK_VERSION 2 << 16) | MF_API_VERSION
    const COINIT_MULTITHREADED: u32 = 0;
    const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
    const MF_SOURCE_READER_FIRST_AUDIO_STREAM: u32 = 0xFFFF_FFFD;
    const MF_SOURCE_READER_MEDIASOURCE: u32 = 0xFFFF_FFFF;
    const MF_SOURCE_READERF_ENDOFSTREAM: u32 = 1;
    const VT_I8: u16 = 20;

    #[repr(C)]
    #[derive(Clone, Copy)]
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
    const MF_MT_FRAME_SIZE: Guid = guid(0x1652c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
    const MF_MT_FRAME_RATE: Guid = guid(0xc459a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
    const MF_MT_AUDIO_NUM_CHANNELS: Guid = guid(0x37e48bf5, 0x645e, 0x4c5b, [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a]);
    const MF_MT_AUDIO_SAMPLES_PER_SECOND: Guid = guid(0x5faeeae7, 0x0290, 0x4c31, [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba]);
    const MF_MT_AUDIO_BITS_PER_SAMPLE: Guid = guid(0xf2deb57f, 0x40fa, 0x4764, [0xaa, 0x33, 0xed, 0x4f, 0x2d, 0x1f, 0xf7, 0x69]);
    const MF_PD_DURATION: Guid = guid(0x6c990d33, 0xbb8e, 0x477a, [0x85, 0x98, 0x0d, 0x5d, 0x96, 0xfc, 0xdb, 0x8b]);
    const MFMediaType_Video: Guid = guid(0x73646976, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
    const MFMediaType_Audio: Guid = guid(0x73647561, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
    const MFVideoFormat_RGB32: Guid = guid(0x0000_0016, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
    const MFAudioFormat_PCM: Guid = guid(0x0000_0001, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);

    #[link(name = "mfplat")]
    extern "system" {
        fn MFStartup(version: u32, flags: u32) -> Hr;
        fn MFShutdown() -> Hr;
        fn MFCreateMediaType(out: *mut Ptr) -> Hr;
    }

    #[link(name = "mfreadwrite")]
    extern "system" {
        fn MFCreateSourceReaderFromURL(url: *const u16, attributes: Ptr, reader: *mut Ptr) -> Hr;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: Ptr, coinit: u32) -> Hr;
        fn CoUninitialize();
    }

    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved: [u16; 3],
        data: [u64; 2],
    }

    impl PropVariant {
        fn empty() -> Self {
            Self { vt: 0, reserved: [0; 3], data: [0; 2] }
        }
        fn i8(v: i64) -> Self {
            Self { vt: VT_I8, reserved: [0; 3], data: [v as u64, 0] }
        }
        fn as_u64(&self) -> u64 {
            self.data[0]
        }
    }

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface: unsafe extern "system" fn(Ptr, *const Guid, *mut Ptr) -> Hr,
        add_ref: unsafe extern "system" fn(Ptr) -> u32,
        release: unsafe extern "system" fn(Ptr) -> u32,
    }

    #[repr(C)]
    struct IMFSourceReaderVtbl {
        base: IUnknownVtbl,
        get_stream_selection: Ptr,
        set_stream_selection: Ptr,
        get_native_media_type: unsafe extern "system" fn(Ptr, u32, u32, *mut Ptr) -> Hr,
        get_current_media_type: Ptr,
        set_current_media_type: unsafe extern "system" fn(Ptr, u32, *mut u32, Ptr) -> Hr,
        set_current_position: unsafe extern "system" fn(Ptr, *const Guid, *const PropVariant) -> Hr,
        read_sample: unsafe extern "system" fn(Ptr, u32, u32, *mut u32, *mut u32, *mut i64, *mut Ptr) -> Hr,
        flush: Ptr,
        get_service_for_stream: Ptr,
        get_presentation_attribute: unsafe extern "system" fn(Ptr, u32, *const Guid, *mut PropVariant) -> Hr,
    }

    // IMFAttributes' vtable: the methods after IUnknown, in mfobjects.h order.
    #[repr(C)]
    struct IMFAttributesVtbl {
        base: IUnknownVtbl,
        get_item: Ptr,
        get_item_type: Ptr,
        compare_item: Ptr,
        compare: Ptr,
        get_uint32: Ptr,
        get_uint64: unsafe extern "system" fn(Ptr, *const Guid, *mut u64) -> Hr,
        get_double: Ptr,
        get_guid: Ptr,
        get_string_length: Ptr,
        get_string: Ptr,
        get_allocated_string: Ptr,
        get_blob_size: Ptr,
        get_allocated_blob: Ptr,
        get_unknown: Ptr,
        set_item: Ptr,
        delete_item: Ptr,
        delete_all_items: Ptr,
        set_uint32: unsafe extern "system" fn(Ptr, *const Guid, u32) -> Hr,
        set_uint64: Ptr,
        set_double: Ptr,
        set_guid: unsafe extern "system" fn(Ptr, *const Guid, *const Guid) -> Hr,
        set_string: Ptr,
        set_blob: Ptr,
        set_unknown: Ptr,
        lock_store: Ptr,
        unlock_store: Ptr,
        get_count: Ptr,
        get_item_by_index: Ptr,
        copy_all_items: Ptr,
    }

    #[repr(C)]
    struct IMFSampleVtbl {
        base: IMFAttributesVtbl,
        get_sample_flags: Ptr,
        set_sample_flags: Ptr,
        get_sample_time: Ptr,
        set_sample_time: Ptr,
        get_sample_duration: Ptr,
        set_sample_duration: Ptr,
        get_buffer_count: Ptr,
        get_buffer_by_index: Ptr,
        convert_to_contiguous_buffer: unsafe extern "system" fn(Ptr, *mut Ptr) -> Hr,
        add_buffer: Ptr,
        remove_buffer_by_index: Ptr,
        remove_all_buffers: Ptr,
        get_total_length: Ptr,
        copy_to_buffer: Ptr,
    }

    #[repr(C)]
    struct IMFMediaBufferVtbl {
        base: IUnknownVtbl,
        lock: unsafe extern "system" fn(Ptr, *mut *mut u8, *mut u32, *mut u32) -> Hr,
        unlock: unsafe extern "system" fn(Ptr) -> Hr,
        get_current_length: Ptr,
        set_current_length: Ptr,
        get_max_length: Ptr,
    }

    /// The COM object's vtable.
    ///
    /// SAFETY: `obj` is a live COM interface pointer.
    unsafe fn vtbl<'a, T>(obj: Ptr) -> &'a T {
        &**(obj as *const *const T)
    }

    /// SAFETY: `obj` is a live COM interface pointer, released once.
    unsafe fn release(obj: Ptr) {
        if !obj.is_null() {
            let v = vtbl::<IUnknownVtbl>(obj);
            (v.release)(obj);
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn make_type(major: &Guid, subtype: &Guid) -> Option<Ptr> {
        let mut t: Ptr = ptr::null_mut();
        if MFCreateMediaType(&mut t) != S_OK {
            return None;
        }
        let attrs = vtbl::<IMFAttributesVtbl>(t);
        if (attrs.set_guid)(t, &MF_MT_MAJOR_TYPE, major) != S_OK || (attrs.set_guid)(t, &MF_MT_SUBTYPE, subtype) != S_OK {
            release(t);
            return None;
        }
        Some(t)
    }

    /// The system's Media Foundation reader.
    pub struct MediaFoundation {
        reader: Ptr,
        info: Info,
    }

    impl MediaFoundation {
        pub fn open(path: &str) -> Option<Self> {
            // SAFETY: COM is initialised on this thread, every interface is released, and the
            // vtables are the ones the OS returned.
            unsafe {
                let _ = CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED);
                if MFStartup(MF_VERSION, 0) != S_OK {
                    return None;
                }
                let mut reader: Ptr = ptr::null_mut();
                let url = wide(path);
                if MFCreateSourceReaderFromURL(url.as_ptr(), ptr::null_mut(), &mut reader) != S_OK {
                    let _ = MFShutdown();
                    return None;
                }
                let v = vtbl::<IMFSourceReaderVtbl>(reader);
                let mut info = Info::default();
                // ask the video stream for RGB32
                if let Some(t) = make_type(&MFMediaType_Video, &MFVideoFormat_RGB32) {
                    (v.set_current_media_type)(reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM, ptr::null_mut(), t);
                    release(t);
                }
                let mut var = PropVariant::empty();
                if (v.get_presentation_attribute)(reader, MF_SOURCE_READER_MEDIASOURCE, &MF_PD_DURATION, &mut var) == S_OK {
                    info.duration = var.as_u64() as f64 / 10_000_000.0;
                }
                let mut native: Ptr = ptr::null_mut();
                if (v.get_native_media_type)(reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &mut native) == S_OK {
                    let attrs = vtbl::<IMFAttributesVtbl>(native);
                    let mut size = 0u64;
                    if (attrs.get_uint64)(native, &MF_MT_FRAME_SIZE, &mut size) == S_OK {
                        info.width = (size >> 32) as i32;
                        info.height = size as i32;
                    }
                    let mut rate = 0u64;
                    if (attrs.get_uint64)(native, &MF_MT_FRAME_RATE, &mut rate) == S_OK && rate as u32 > 0 {
                        info.fps = (rate >> 32) as f64 / (rate as u32) as f64;
                    }
                    info.has_video = info.width > 0 && info.height > 0;
                    release(native);
                }
                let mut audio: Ptr = ptr::null_mut();
                if (v.get_native_media_type)(reader, MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, &mut audio) == S_OK {
                    info.has_audio = true;
                    release(audio);
                }
                Some(Self { reader, info })
            }
        }

        /// The file's sound track as 16-bit stereo PCM at `rate`.
        pub fn decode_audio(path: &str, rate: f64) -> Option<Arc<AudioTrack>> {
            // SAFETY: as `open`; the second reader is released before returning.
            unsafe {
                let _ = CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED);
                if MFStartup(MF_VERSION, 0) != S_OK {
                    return None;
                }
                let mut reader: Ptr = ptr::null_mut();
                let url = wide(path);
                if MFCreateSourceReaderFromURL(url.as_ptr(), ptr::null_mut(), &mut reader) != S_OK {
                    let _ = MFShutdown();
                    return None;
                }
                let mut samples: Vec<i16> = Vec::new();
                let mut ok = false;
                if let Some(t) = make_type(&MFMediaType_Audio, &MFAudioFormat_PCM) {
                    let attrs = vtbl::<IMFAttributesVtbl>(t);
                    (attrs.set_uint32)(t, &MF_MT_AUDIO_NUM_CHANNELS, 2);
                    (attrs.set_uint32)(t, &MF_MT_AUDIO_SAMPLES_PER_SECOND, rate as u32);
                    (attrs.set_uint32)(t, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
                    let v = vtbl::<IMFSourceReaderVtbl>(reader);
                    ok = (v.set_current_media_type)(reader, MF_SOURCE_READER_FIRST_AUDIO_STREAM, ptr::null_mut(), t) == S_OK;
                    release(t);
                }
                if ok {
                    let mut bytes: Vec<u8> = Vec::new();
                    loop {
                        let mut actual = 0u32;
                        let mut flags = 0u32;
                        let mut ts = 0i64;
                        let mut sample: Ptr = ptr::null_mut();
                        let v = vtbl::<IMFSourceReaderVtbl>(reader);
                        if (v.read_sample)(reader, MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, &mut actual, &mut flags, &mut ts, &mut sample) != S_OK {
                            break;
                        }
                        if flags & MF_SOURCE_READERF_ENDOFSTREAM != 0 {
                            release(sample);
                            break;
                        }
                        if sample.is_null() {
                            continue;
                        }
                        let sv = vtbl::<IMFSampleVtbl>(sample);
                        let mut buffer: Ptr = ptr::null_mut();
                        if (sv.convert_to_contiguous_buffer)(sample, &mut buffer) == S_OK {
                            let bv = vtbl::<IMFMediaBufferVtbl>(buffer);
                            let mut data: *mut u8 = ptr::null_mut();
                            let mut max = 0u32;
                            let mut len = 0u32;
                            if (bv.lock)(buffer, &mut data, &mut max, &mut len) == S_OK {
                                bytes.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
                                let _ = (bv.unlock)(buffer);
                            }
                            release(buffer);
                        }
                        release(sample);
                    }
                    samples = bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
                }
                release(reader);
                let _ = MFShutdown();
                if samples.is_empty() {
                    None
                } else {
                    Some(Arc::new(AudioTrack { rate, samples }))
                }
            }
        }
    }

    impl Reader for MediaFoundation {
        fn info(&self) -> Info {
            self.info
        }

        fn seek(&mut self, seconds: f64) -> bool {
            // SAFETY: the reader is live and the position is a plain 100 ns value.
            unsafe {
                let var = PropVariant::i8((seconds.max(0.0) * 10_000_000.0) as i64);
                let v = vtbl::<IMFSourceReaderVtbl>(self.reader);
                (v.set_current_position)(self.reader, &GUID_NULL, &var) == S_OK
            }
        }

        fn next(&mut self) -> Option<Frame> {
            // SAFETY: every sample and buffer is released on every path.
            unsafe {
                loop {
                    let mut actual = 0u32;
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Ptr = ptr::null_mut();
                    let v = vtbl::<IMFSourceReaderVtbl>(self.reader);
                    if (v.read_sample)(self.reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &mut actual, &mut flags, &mut ts, &mut sample) != S_OK {
                        return None;
                    }
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM != 0 {
                        release(sample);
                        return None;
                    }
                    if sample.is_null() {
                        continue;
                    }
                    let sv = vtbl::<IMFSampleVtbl>(sample);
                    let mut buffer: Ptr = ptr::null_mut();
                    if (sv.convert_to_contiguous_buffer)(sample, &mut buffer) != S_OK {
                        release(sample);
                        continue;
                    }
                    let bv = vtbl::<IMFMediaBufferVtbl>(buffer);
                    let mut data: *mut u8 = ptr::null_mut();
                    let mut max = 0u32;
                    let mut len = 0u32;
                    if (bv.lock)(buffer, &mut data, &mut max, &mut len) == S_OK {
                        let (w, h) = (self.info.width, self.info.height);
                        let n = ((w.max(0) * h.max(0) * 4) as usize).min(len as usize);
                        let mut bgra = vec![0u8; n];
                        ptr::copy_nonoverlapping(data, bgra.as_mut_ptr(), n);
                        for px in bgra.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                        let _ = (bv.unlock)(buffer);
                        release(buffer);
                        release(sample);
                        return Some(Frame { bgra, width: w, height: h, time: ts as f64 / 10_000_000.0 });
                    }
                    release(buffer);
                    release(sample);
                }
            }
        }
    }

    impl SystemDecoder for MediaFoundation {
        fn backend_name(&self) -> &'static str {
            "Media Foundation"
        }
        fn decode_audio(&self, path: &str, rate: f64) -> Option<Arc<AudioTrack>> {
            MediaFoundation::decode_audio(path, rate)
        }
    }

    impl Drop for MediaFoundation {
        fn drop(&mut self) {
            // SAFETY: the reader is released once; the COM apartment stays for the thread.
            unsafe {
                release(self.reader);
                let _ = MFShutdown();
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub mod macos {
    //! The AVFoundation boundary: ObjC runtime calls plus the AVAssetReader outputs
    //! (`src/ui/VideoMediaMac.mm`): BGRA frames from the video output, 16-bit stereo PCM from the
    //! audio-mix output. AVAssetReader cannot seek — a seek starts a new reader at that time.
    //! Every call is `unsafe`: the objects are owned references (retained / alloc-init) released
    //! once in `Drop`, and sample buffers are CF-released after each frame.

    use std::ffi::{c_char, c_void, CString};
    use std::ptr;
    use std::sync::Arc;

    use crate::video_media::{AudioTrack, Frame, Info, Reader, SystemDecoder};

    type Ptr = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CmTime {
        value: i64,
        timescale: i32,
        flags: u32,
        epoch: i64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CgSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CmTimeRange {
        start: CmTime,
        duration: CmTime,
    }

    #[link(name = "CoreMedia", kind = "framework")]
    extern "C" {
        fn CMTimeGetSeconds(time: CmTime) -> f64;
        fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CmTime;
        fn CMTimeRangeMake(start: CmTime, duration: CmTime) -> CmTimeRange;
        fn CMSampleBufferGetImageBuffer(sample: Ptr) -> Ptr;
        fn CMSampleBufferGetPresentationTimeStamp(sample: Ptr) -> CmTime;
        fn CMSampleBufferGetDataBuffer(sample: Ptr) -> Ptr;
        fn CMBlockBufferGetDataLength(block: Ptr) -> usize;
        fn CMBlockBufferCopyDataBytes(block: Ptr, offset: usize, length: usize, dest: *mut c_void) -> i32;
        static kCMTimePositiveInfinity: CmTime;
    }

    #[link(name = "CoreVideo", kind = "framework")]
    extern "C" {
        fn CVPixelBufferLockBaseAddress(image: Ptr, flags: u64) -> i32;
        fn CVPixelBufferUnlockBaseAddress(image: Ptr, flags: u64) -> i32;
        fn CVPixelBufferGetWidth(image: Ptr) -> usize;
        fn CVPixelBufferGetHeight(image: Ptr) -> usize;
        fn CVPixelBufferGetBytesPerRow(image: Ptr) -> usize;
        fn CVPixelBufferGetBaseAddress(image: Ptr) -> *const u8;
        static kCVPixelBufferPixelFormatTypeKey: Ptr;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(obj: Ptr);
    }

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVFormatIDKey: Ptr;
        static AVSampleRateKey: Ptr;
        static AVNumberOfChannelsKey: Ptr;
        static AVLinearPCMBitDepthKey: Ptr;
        static AVLinearPCMIsFloatKey: Ptr;
        static AVLinearPCMIsBigEndianKey: Ptr;
        static AVLinearPCMIsNonInterleaved: Ptr;
    }

    const CV_PIXEL_BUFFER_LOCK_READ_ONLY: u64 = 1;
    const PIXEL_FORMAT_32BGRA: u32 = 0x4247_5241; // 'BGRA'
    const AUDIO_FORMAT_LINEAR_PCM: u32 = 0x6c70_636d; // 'lpcm'
    const READER_STATUS_READING: usize = 2;

    extern "C" {
        fn objc_getClass(name: *const c_char) -> Ptr;
        fn sel_registerName(name: *const c_char) -> Ptr;
        fn objc_msgSend();
        #[cfg(target_arch = "x86_64")]
        fn objc_msgSend_stret();
    }

    fn class(name: &str) -> Ptr {
        let c = CString::new(name).unwrap();
        // SAFETY: a valid NUL-terminated class name.
        unsafe { objc_getClass(c.as_ptr()) }
    }

    fn sel(name: &str) -> Ptr {
        let c = CString::new(name).unwrap();
        // SAFETY: a valid NUL-terminated selector name.
        unsafe { sel_registerName(c.as_ptr()) }
    }

    // SAFETY: `obj` is a live ObjC object and the selector takes / returns these types.
    unsafe fn msg0(obj: Ptr, name: &str) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend);
        f(obj, sel(name))
    }
    unsafe fn msg1(obj: Ptr, name: &str, a: Ptr) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend);
        f(obj, sel(name), a)
    }
    unsafe fn msg2(obj: Ptr, name: &str, a: Ptr, b: Ptr) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend);
        f(obj, sel(name), a, b)
    }
    unsafe fn msg_index(obj: Ptr, name: &str, i: usize) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr = std::mem::transmute(objc_msgSend);
        f(obj, sel(name), i)
    }
    unsafe fn msg_usize(obj: Ptr, name: &str) -> usize {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> usize = std::mem::transmute(objc_msgSend);
        f(obj, sel(name))
    }
    unsafe fn msg_float(obj: Ptr, name: &str) -> f32 {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> f32 = std::mem::transmute(objc_msgSend);
        f(obj, sel(name))
    }
    unsafe fn msg_size(obj: Ptr, name: &str) -> CgSize {
        #[cfg(target_arch = "x86_64")]
        {
            let mut out = CgSize::default();
            let f: unsafe extern "C" fn(*mut CgSize, Ptr, Ptr) = std::mem::transmute(objc_msgSend_stret);
            f(&mut out, obj, sel(name));
            out
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> CgSize = std::mem::transmute(objc_msgSend);
            f(obj, sel(name))
        }
    }
    unsafe fn msg_time(obj: Ptr, name: &str) -> CmTime {
        #[cfg(target_arch = "x86_64")]
        {
            let mut out = CmTime::default();
            let f: unsafe extern "C" fn(*mut CmTime, Ptr, Ptr) = std::mem::transmute(objc_msgSend_stret);
            f(&mut out, obj, sel(name));
            out
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> CmTime = std::mem::transmute(objc_msgSend);
            f(obj, sel(name))
        }
    }
    unsafe fn ns_string(s: &str) -> Ptr {
        let c = CString::new(s).unwrap();
        let f: unsafe extern "C" fn(Ptr, Ptr, *const c_char) -> Ptr = std::mem::transmute(objc_msgSend);
        f(class("NSString"), sel("stringWithUTF8String:"), c.as_ptr())
    }
    unsafe fn msg_bool0(obj: Ptr, name: &str) -> bool {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> bool = std::mem::transmute(objc_msgSend);
        f(obj, sel(name))
    }
    unsafe fn msg1_bool(obj: Ptr, name: &str, a: Ptr) -> bool {
        let f: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> bool = std::mem::transmute(objc_msgSend);
        f(obj, sel(name), a)
    }
    unsafe fn msg_set_bool(obj: Ptr, name: &str, a: bool) {
        let f: unsafe extern "C" fn(Ptr, Ptr, bool) = std::mem::transmute(objc_msgSend);
        f(obj, sel(name), a)
    }
    unsafe fn number_int(v: i32) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, i32) -> Ptr = std::mem::transmute(objc_msgSend);
        f(class("NSNumber"), sel("numberWithInt:"), v)
    }
    unsafe fn number_u32(v: u32) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, u32) -> Ptr = std::mem::transmute(objc_msgSend);
        f(class("NSNumber"), sel("numberWithUnsignedInt:"), v)
    }
    unsafe fn number_f64(v: f64) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, f64) -> Ptr = std::mem::transmute(objc_msgSend);
        f(class("NSNumber"), sel("numberWithDouble:"), v)
    }
    unsafe fn number_bool(v: bool) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, bool) -> Ptr = std::mem::transmute(objc_msgSend);
        f(class("NSNumber"), sel("numberWithBool:"), v)
    }
    /// An owned NSMutableDictionary with `pairs` set.
    unsafe fn dict(pairs: &[(Ptr, Ptr)]) -> Ptr {
        let d = msg0(class("NSMutableDictionary"), "dictionary");
        for &(k, v) in pairs {
            msg2(d, "setObject:forKey:", v, k);
        }
        d
    }
    /// `setTimeRange:` takes a CMTimeRange by value: on x86_64 a 48-byte struct goes on the
    /// stack, on arm64 by invisible reference — the two forms of the same send.
    unsafe fn set_time_range(obj: Ptr, range: CmTimeRange) {
        #[cfg(target_arch = "x86_64")]
        {
            let f: unsafe extern "C" fn(Ptr, Ptr, CmTimeRange) = std::mem::transmute(objc_msgSend);
            f(obj, sel("setTimeRange:"), range);
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let f: unsafe extern "C" fn(Ptr, Ptr, *const CmTimeRange) = std::mem::transmute(objc_msgSend);
            f(obj, sel("setTimeRange:"), &range);
        }
    }
    unsafe fn retain(obj: Ptr) -> Ptr {
        if obj.is_null() {
            return obj;
        }
        msg0(obj, "retain")
    }
    unsafe fn release(obj: Ptr) {
        if !obj.is_null() {
            msg0(obj, "release");
        }
    }
    /// `[[AVAssetReader alloc] initWithAsset:asset error:NULL]` (owned).
    unsafe fn new_reader(asset: Ptr) -> Ptr {
        let alloc = msg0(class("AVAssetReader"), "alloc");
        let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, *mut Ptr) -> Ptr = std::mem::transmute(objc_msgSend);
        f(alloc, sel("initWithAsset:error:"), asset, ptr::null_mut())
    }
    /// The asset for a path that exists (retained), with the precise-duration option.
    unsafe fn asset_for(path: &str) -> Ptr {
        if !std::path::Path::new(path).exists() {
            return ptr::null_mut();
        }
        let url = msg1(class("NSURL"), "fileURLWithPath:", ns_string(path));
        if url.is_null() {
            return ptr::null_mut();
        }
        let yes = number_bool(true);
        let options = dict(&[(ns_string("AVURLAssetPreferPreciseDurationAndTimingKey"), yes)]);
        retain(msg2(class("AVURLAsset"), "URLAssetWithURL:options:", url, options))
    }

    pub struct AVFoundation;

    impl AVFoundation {
        pub fn backend_name() -> &'static str {
            "AVFoundation"
        }

        /// The asset's metadata: duration, the first video track's size and rate, audio presence.
        /// SAFETY: the AVFoundation objects stay alive in the caller's autorelease pool.
        pub fn asset_info(path: &str) -> Option<Info> {
            unsafe {
                let ns = ns_string(path);
                if ns.is_null() {
                    return None;
                }
                let url = msg1(class("NSURL"), "fileURLWithPath:", ns);
                let asset = msg2(class("AVURLAsset"), "URLAssetWithURL:options:", url, ptr::null_mut());
                if asset.is_null() {
                    return None;
                }
                let mut info = Info::default();
                info.duration = CMTimeGetSeconds(msg_time(asset, "duration")).max(0.0);
                let videos = msg1(asset, "tracksWithMediaType:", ns_string("vide"));
                if !videos.is_null() && msg_usize(videos, "count") > 0 {
                    let track = msg_index(videos, "objectAtIndex:", 0);
                    let size = msg_size(track, "naturalSize");
                    info.width = size.width as i32;
                    info.height = size.height as i32;
                    info.fps = msg_float(track, "nominalFrameRate") as f64;
                    info.has_video = info.width > 0 && info.height > 0;
                }
                let audios = msg1(asset, "tracksWithMediaType:", ns_string("soun"));
                info.has_audio = !audios.is_null() && msg_usize(audios, "count") > 0;
                Some(info)
            }
        }
    }

    /// The AVAssetReader video reader (`AvReader` in VideoMediaMac.mm): a new reader per seek.
    pub struct AvReader {
        asset: Ptr,
        track: Ptr,
        reader: Ptr,
        output: Ptr,
        inf: Info,
    }

    impl AvReader {
        pub fn open(path: &str) -> Option<Self> {
            // SAFETY: every ObjC object here is retained or alloc-init'ed and released once in
            // `close` / `Drop`; the caller's autorelease pool covers the borrowed temporaries.
            unsafe {
                let asset = asset_for(path);
                if asset.is_null() {
                    return None;
                }
                let mut me = Self { asset, track: ptr::null_mut(), reader: ptr::null_mut(), output: ptr::null_mut(), inf: Info::default() };
                let d = CMTimeGetSeconds(msg_time(asset, "duration"));
                me.inf.duration = if d.is_finite() { d } else { 0.0 };
                let audios = msg1(asset, "tracksWithMediaType:", ns_string("soun"));
                me.inf.has_audio = !audios.is_null() && msg_usize(audios, "count") > 0;
                let videos = msg1(asset, "tracksWithMediaType:", ns_string("vide"));
                if videos.is_null() || msg_usize(videos, "count") == 0 {
                    if me.inf.has_audio {
                        return Some(me);
                    }
                    me.close();
                    return None;
                }
                me.track = retain(msg_index(videos, "objectAtIndex:", 0));
                let size = msg_size(me.track, "naturalSize");
                me.inf.width = size.width.abs().round() as i32;
                me.inf.height = size.height.abs().round() as i32;
                let fps = msg_float(me.track, "nominalFrameRate") as f64;
                me.inf.fps = if fps > 0.0 { fps } else { 30.0 };
                me.inf.has_video = me.inf.width > 0 && me.inf.height > 0 && me.start_reader(0.0);
                if me.inf.has_video || me.inf.has_audio {
                    Some(me)
                } else {
                    me.close();
                    None
                }
            }
        }

        /// The file's sound track as interleaved stereo 16-bit PCM at `rate` (`decodeNativeAudio`).
        pub fn decode_audio(path: &str, rate: f64) -> Option<Arc<AudioTrack>> {
            // SAFETY: the reader is alloc-init'ed and released before returning; the output is
            // autoreleased (the reader retains it while reading).
            unsafe {
                let asset = asset_for(path);
                if asset.is_null() {
                    return None;
                }
                let finish = |reader: Ptr, out: Option<Arc<AudioTrack>>| {
                    release(reader);
                    release(asset);
                    out
                };
                let audios = msg1(asset, "tracksWithMediaType:", ns_string("soun"));
                if audios.is_null() || msg_usize(audios, "count") == 0 {
                    release(asset);
                    return None;
                }
                let reader = new_reader(asset);
                if reader.is_null() {
                    release(asset);
                    return None;
                }
                let settings = dict(&[
                    (AVFormatIDKey, number_u32(AUDIO_FORMAT_LINEAR_PCM)),
                    (AVSampleRateKey, number_f64(rate)),
                    (AVNumberOfChannelsKey, number_int(2)),
                    (AVLinearPCMBitDepthKey, number_int(16)),
                    (AVLinearPCMIsFloatKey, number_bool(false)),
                    (AVLinearPCMIsBigEndianKey, number_bool(false)),
                    (AVLinearPCMIsNonInterleaved, number_bool(false)),
                ]);
                let output = msg2(
                    class("AVAssetReaderAudioMixOutput"),
                    "assetReaderAudioMixOutputWithAudioTracks:audioSettings:",
                    audios,
                    settings,
                );
                if output.is_null() || !msg1_bool(reader, "canAddOutput:", output) {
                    return finish(reader, None);
                }
                msg1(reader, "addOutput:", output);
                if !msg_bool0(reader, "startReading") {
                    return finish(reader, None);
                }
                let mut samples: Vec<i16> = Vec::new();
                loop {
                    let sample = msg0(output, "copyNextSampleBuffer");
                    if sample.is_null() {
                        break;
                    }
                    let block = CMSampleBufferGetDataBuffer(sample);
                    if !block.is_null() {
                        let length = CMBlockBufferGetDataLength(block);
                        let at = samples.len();
                        samples.resize(at + length / 2, 0);
                        CMBlockBufferCopyDataBytes(
                            block,
                            0,
                            (length / 2) * 2,
                            samples.as_mut_ptr().add(at) as *mut c_void,
                        );
                    }
                    CFRelease(sample);
                }
                if samples.len() % 2 != 0 {
                    samples.pop();
                }
                if samples.is_empty() {
                    finish(reader, None)
                } else {
                    finish(reader, Some(Arc::new(AudioTrack { rate, samples })))
                }
            }
        }

        fn start_reader(&mut self, seconds: f64) -> bool {
            // SAFETY: the reader and output are alloc-init'ed (owned) and released in close_reader.
            unsafe {
                self.close_reader();
                self.reader = new_reader(self.asset);
                if self.reader.is_null() {
                    return false;
                }
                let settings = dict(&[(kCVPixelBufferPixelFormatTypeKey, number_u32(PIXEL_FORMAT_32BGRA))]);
                let alloc = msg0(class("AVAssetReaderTrackOutput"), "alloc");
                let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend);
                let output = f(alloc, sel("initWithTrack:outputSettings:"), self.track, settings);
                if output.is_null() {
                    self.close_reader();
                    return false;
                }
                self.output = output;
                let _ = msg_set_bool(self.output, "setAlwaysCopiesSampleData:", false);
                if !msg1_bool(self.reader, "canAddOutput:", self.output) {
                    self.close_reader();
                    return false;
                }
                msg1(self.reader, "addOutput:", self.output);
                let from = CMTimeMakeWithSeconds(seconds.max(0.0), 600);
                let range = CMTimeRangeMake(from, kCMTimePositiveInfinity);
                set_time_range(self.reader, range);
                msg_bool0(self.reader, "startReading")
            }
        }

        fn close_reader(&mut self) {
            // SAFETY: each pointer is released once and nulled.
            unsafe {
                if !self.reader.is_null() {
                    msg0(self.reader, "cancelReading");
                    release(self.reader);
                    self.reader = ptr::null_mut();
                }
                release(self.output);
                self.output = ptr::null_mut();
            }
        }

        fn close(&mut self) {
            self.close_reader();
            // SAFETY: as `close_reader`.
            unsafe {
                release(self.track);
                self.track = ptr::null_mut();
                release(self.asset);
                self.asset = ptr::null_mut();
            }
        }
    }

    impl Reader for AvReader {
        fn info(&self) -> Info {
            self.inf
        }

        fn seek(&mut self, seconds: f64) -> bool {
            if !self.inf.has_video {
                return false;
            }
            self.start_reader(seconds)
        }

        fn next(&mut self) -> Option<Frame> {
            if self.output.is_null() {
                return None;
            }
            // SAFETY: every sample buffer is CF-released on every path; the pixel buffer is
            // locked read-only while its rows are copied out.
            unsafe {
                for _ in 0..64 {
                    if msg_usize(self.reader, "status") != READER_STATUS_READING {
                        return None;
                    }
                    let sample = msg0(self.output, "copyNextSampleBuffer");
                    if sample.is_null() {
                        return None;
                    }
                    let image = CMSampleBufferGetImageBuffer(sample);
                    if image.is_null() {
                        CFRelease(sample);
                        continue;
                    }
                    let time = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
                    CVPixelBufferLockBaseAddress(image, CV_PIXEL_BUFFER_LOCK_READ_ONLY);
                    let w = CVPixelBufferGetWidth(image) as i32;
                    let h = CVPixelBufferGetHeight(image) as i32;
                    let pitch = CVPixelBufferGetBytesPerRow(image);
                    let base = CVPixelBufferGetBaseAddress(image);
                    let mut bgra = vec![0u8; (w.max(0) * h.max(0) * 4) as usize];
                    if !base.is_null() {
                        for y in 0..h.max(0) as usize {
                            ptr::copy_nonoverlapping(
                                base.add(y * pitch),
                                bgra.as_mut_ptr().add(y * w.max(0) as usize * 4),
                                (w.max(0) as usize * 4).min(pitch),
                            );
                        }
                    }
                    CVPixelBufferUnlockBaseAddress(image, CV_PIXEL_BUFFER_LOCK_READ_ONLY);
                    CFRelease(sample);
                    if base.is_null() {
                        continue;
                    }
                    return Some(Frame { bgra, width: w, height: h, time });
                }
                None
            }
        }
    }

    impl SystemDecoder for AvReader {
        fn backend_name(&self) -> &'static str {
            "AVFoundation"
        }
        fn decode_audio(&self, path: &str, rate: f64) -> Option<Arc<AudioTrack>> {
            AvReader::decode_audio(path, rate)
        }
    }

    impl crate::video_media::AVFoundationDecoder for AvReader {}

    impl Drop for AvReader {
        fn drop(&mut self) {
            self.close();
        }
    }
}
