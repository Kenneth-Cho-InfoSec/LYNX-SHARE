//! M4A export on Windows: Media Foundation's Sink Writer with the MPEG-4 file sink and Microsoft's AAC
//! encoder MFT. Port of `src/engine/AacEncoderWindows.cpp`.
//!
//! The encoder takes 16-bit PCM, mono or stereo, at 44.1 or 48 kHz and writes AAC-LC at
//! 96 / 128 / 160 / 192 kbps. Media Foundation is COM, so the interfaces are called through their
//! vtables (the method indices are the Windows SDK's declaration order); the GUIDs are the SDK's
//! values, written out here so no import library for them is needed.
#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::OnceLock;

use super::Prepared;

type Hr = i32;

fn succeeded(hr: Hr) -> bool {
    hr >= 0
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self { data1, data2, data3, data4 }
    }
}

const MF_VERSION: u32 = (2 << 16) | 0x70;
const MFSTARTUP_LITE: u32 = 1;
const COINIT_MULTITHREADED: u32 = 0;
const RPC_E_CHANGED_MODE: Hr = 0x8001_0106u32 as i32;
const MFT_ENUM_FLAG: u32 = 0x1 | 0x2 | 0x10 | 0x40; // SYNC | ASYNC | LOCAL | SORTANDFILTER

const MF_MEDIA_TYPE_AUDIO: Guid = Guid::new(0x7364_7561, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
const MF_AUDIO_FORMAT_AAC: Guid = Guid::new(0x0000_1610, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
const MF_AUDIO_FORMAT_PCM: Guid = Guid::new(0x0000_0001, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
const MF_MT_MAJOR_TYPE: Guid = Guid::new(0x48EB_A18E, 0xF8C9, 0x4687, [0xBF, 0x11, 0x0A, 0x74, 0xC9, 0xF9, 0x6A, 0x8F]);
const MF_MT_SUBTYPE: Guid = Guid::new(0xF7E3_4C9A, 0x42E8, 0x4714, [0xB7, 0x4B, 0xCB, 0x29, 0xD7, 0x2C, 0x35, 0xE5]);
const MF_MT_AUDIO_BITS_PER_SAMPLE: Guid = Guid::new(0xF2DE_B57F, 0x40FA, 0x4764, [0xAA, 0x33, 0xED, 0x4F, 0x2D, 0x1F, 0xF6, 0x69]);
const MF_MT_AUDIO_SAMPLES_PER_SECOND: Guid = Guid::new(0x5FAE_EAE7, 0x0290, 0x4C31, [0x9E, 0x8A, 0xC5, 0x34, 0xF6, 0x8D, 0x9D, 0xBA]);
const MF_MT_AUDIO_NUM_CHANNELS: Guid = Guid::new(0x37E4_8BF5, 0x645E, 0x4C5B, [0x89, 0xDE, 0xAD, 0xA9, 0xE2, 0x9B, 0x69, 0x6A]);
const MF_MT_AUDIO_AVG_BYTES_PER_SECOND: Guid = Guid::new(0x1AAB_75C8, 0xCFEF, 0x451C, [0xAB, 0x95, 0xAC, 0x03, 0x4B, 0x8E, 0x17, 0x31]);
const MF_MT_AUDIO_BLOCK_ALIGNMENT: Guid = Guid::new(0x322D_E230, 0x9EEB, 0x43BD, [0xAB, 0x7A, 0xFF, 0x41, 0x22, 0x51, 0x54, 0x1D]);
const MF_MT_AAC_PAYLOAD_TYPE: Guid = Guid::new(0xBFBA_BE79, 0x7434, 0x4D1C, [0x94, 0xF0, 0x72, 0xA3, 0xB9, 0xE1, 0x71, 0x88]);
const MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION: Guid =
    Guid::new(0x7632_F0E6, 0x9538, 0x4D61, [0xAC, 0xDA, 0xEA, 0x29, 0xC8, 0xC1, 0x44, 0x56]);
const MF_TRANSCODE_CONTAINERTYPE: Guid = Guid::new(0x150F_F23F, 0x4ABC, 0x478B, [0xAC, 0x4F, 0xE1, 0x91, 0x6F, 0xBA, 0x1C, 0xCA]);
const MF_TRANSCODE_CONTAINER_MPEG4: Guid = Guid::new(0xDC6C_D05D, 0xB9D0, 0x40EF, [0xBD, 0x35, 0xFA, 0x62, 0x2C, 0x1A, 0xB2, 0x8A]);
const MF_SINK_WRITER_DISABLE_THROTTLING: Guid = Guid::new(0x08B8_45D8, 0x2B74, 0x4AFE, [0x9D, 0x53, 0xBE, 0x16, 0xD2, 0xD5, 0xAE, 0x4F]);
const MFT_CATEGORY_AUDIO_ENCODER: Guid = Guid::new(0x91C6_4BD0, 0xF91E, 0x4D8C, [0x92, 0x76, 0xDB, 0x24, 0x82, 0x79, 0xD9, 0x75]);

#[repr(C)]
struct MftRegisterTypeInfo {
    major: Guid,
    sub: Guid,
}

#[link(name = "mfplat")]
unsafe extern "system" {
    fn MFStartup(version: u32, flags: u32) -> Hr;
    fn MFCreateAttributes(attributes: *mut *mut c_void, initial_size: u32) -> Hr;
    fn MFCreateMediaType(media_type: *mut *mut c_void) -> Hr;
    fn MFCreateMemoryBuffer(max_length: u32, buffer: *mut *mut c_void) -> Hr;
    fn MFCreateSample(sample: *mut *mut c_void) -> Hr;
    fn MFTEnumEx(
        category: *const Guid,
        flags: u32,
        input_type: *const MftRegisterTypeInfo,
        output_type: *const MftRegisterTypeInfo,
        activates: *mut *mut *mut c_void,
        count: *mut u32,
    ) -> Hr;
}

#[link(name = "mfreadwrite")]
unsafe extern "system" {
    fn MFCreateSinkWriterFromURL(
        url: *const u16,
        byte_stream: *mut c_void,
        attributes: *mut c_void,
        writer: *mut *mut c_void,
    ) -> Hr;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> Hr;
    fn CoTaskMemFree(ptr: *mut c_void);
}

// ------------------------------------------------------------------------------------- COM through vtables

type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;

/// A COM interface pointer, released on drop.
struct Com(*mut c_void);

impl Com {
    fn new() -> Self {
        Com(std::ptr::null_mut())
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }

    /// The out-pointer for a create call, after releasing whatever was held.
    fn put(&mut self) -> *mut *mut c_void {
        self.release();
        &mut self.0
    }

    fn release(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a live COM interface starts with its vtable pointer; Release is slot 2.
            let release: ReleaseFn = unsafe { method(self.0, 2) };
            // SAFETY: the interface was created by Media Foundation.
            unsafe { release(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        self.release();
    }
}

/// The `index`-th vtable entry of a COM object as a function pointer.
///
/// # Safety
/// `object` must be a live COM interface and `index` a method of its interface with type `T`.
unsafe fn method<T>(object: *mut c_void, index: usize) -> T {
    unsafe {
        let vtbl = *(object as *const *const usize);
        std::mem::transmute_copy(&*vtbl.add(index))
    }
}

type SetGuidFn = unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> Hr;
type SetU32Fn = unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> Hr;

fn failed(what: &str, hr: Hr) -> String {
    format!("M4A export: {what} failed (0x{:08X})", hr as u32)
}

fn set_guid(object: &Com, key: &Guid, value: &Guid, what: &str) -> Result<(), String> {
    // SAFETY: an IMFAttributes / IMFMediaType; SetGUID is slot 24.
    let set: SetGuidFn = unsafe { method(object.ptr(), 24) };
    // SAFETY: valid interface, key and value.
    let hr = unsafe { set(object.ptr(), key, value) };
    if succeeded(hr) { Ok(()) } else { Err(failed(what, hr)) }
}

fn set_u32(object: &Com, key: &Guid, value: u32, what: &str) -> Result<(), String> {
    // SAFETY: an IMFAttributes / IMFMediaType; SetUINT32 is slot 21.
    let set: SetU32Fn = unsafe { method(object.ptr(), 21) };
    // SAFETY: valid interface and key.
    let hr = unsafe { set(object.ptr(), key, value) };
    if succeeded(hr) { Ok(()) } else { Err(failed(what, hr)) }
}

fn start_media_foundation() -> bool {
    // SAFETY: COM on this thread (once) and Media Foundation once per process.
    let com = unsafe {
        let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
        succeeded(hr) || hr == RPC_E_CHANGED_MODE
    };
    static MF: OnceLock<bool> = OnceLock::new();
    let mf = *MF.get_or_init(|| unsafe { succeeded(MFStartup(MF_VERSION, MFSTARTUP_LITE)) });
    com && mf
}

fn find_encoder() -> bool {
    if !start_media_foundation() {
        return false;
    }
    let output = MftRegisterTypeInfo { major: MF_MEDIA_TYPE_AUDIO, sub: MF_AUDIO_FORMAT_AAC };
    let mut activates: *mut *mut c_void = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: the type info is valid; the returned activates are released below.
    let hr = unsafe { MFTEnumEx(&MFT_CATEGORY_AUDIO_ENCODER, MFT_ENUM_FLAG, std::ptr::null(), &output, &mut activates, &mut count) };
    if !activates.is_null() {
        for i in 0..count as usize {
            // SAFETY: the array holds `count` interfaces.
            let object = unsafe { *activates.add(i) };
            if !object.is_null() {
                // SAFETY: a live COM interface; Release is slot 2.
                let release: ReleaseFn = unsafe { method(object, 2) };
                // SAFETY: it came from MFTEnumEx.
                unsafe { release(object) };
            }
        }
        // SAFETY: the array was allocated by MFTEnumEx with CoTaskMemAlloc.
        unsafe { CoTaskMemFree(activates as *mut c_void) };
    }
    succeeded(hr) && count > 0
}

pub fn available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(find_encoder)
}

pub fn unavailable_reason() -> String {
    "M4A (AAC) export needs Windows' AAC encoder (Media Foundation), which this Windows does not have (an \"N\" edition needs the Media Feature Pack)"
        .to_string()
}

fn wide(path: &std::path::Path) -> Vec<u16> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }
    #[cfg(not(windows))]
    {
        // only so the module type-checks on other hosts; never called there
        path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect()
    }
}

pub fn encode(path: &std::path::Path, prepared: &Prepared) -> Result<(), String> {
    if !available() {
        return Err(unavailable_reason());
    }
    let channels = prepared.channels as u32;
    let sample_rate = prepared.sample_rate;

    let mut attributes = Com::new();
    // SAFETY: a fresh out-pointer and the attribute count.
    let mut hr = unsafe { MFCreateAttributes(attributes.put(), 2) };
    if !succeeded(hr) {
        return Err(failed("MFCreateAttributes", hr));
    }
    set_guid(&attributes, &MF_TRANSCODE_CONTAINERTYPE, &MF_TRANSCODE_CONTAINER_MPEG4, "the container type")?;
    set_u32(&attributes, &MF_SINK_WRITER_DISABLE_THROTTLING, 1, "the throttling")?;

    let wide = wide(path);
    let mut writer = Com::new();
    // SAFETY: a NUL-terminated path and a valid attribute store.
    hr = unsafe { MFCreateSinkWriterFromURL(wide.as_ptr(), std::ptr::null_mut(), attributes.ptr(), writer.put()) };
    if !succeeded(hr) {
        return Err(failed("creating the file", hr));
    }

    let mut out = Com::new();
    // SAFETY: out is a fresh out-pointer.
    hr = unsafe { MFCreateMediaType(out.put()) };
    if !succeeded(hr) {
        return Err(failed("MFCreateMediaType", hr));
    }
    set_guid(&out, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_AUDIO, "the output type")?;
    set_guid(&out, &MF_MT_SUBTYPE, &MF_AUDIO_FORMAT_AAC, "the output type")?;
    set_u32(&out, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16, "the output type")?;
    set_u32(&out, &MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate, "the output type")?;
    set_u32(&out, &MF_MT_AUDIO_NUM_CHANNELS, channels, "the output type")?;
    set_u32(&out, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, prepared.kbps * 125, "the output type")?;
    set_u32(&out, &MF_MT_AAC_PAYLOAD_TYPE, 0, "the output type")?; // raw AAC (the MPEG-4 sink writes the AudioSpecificConfig)
    set_u32(&out, &MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29, "the output type")?; // AAC Profile, level 2

    type AddStreamFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> Hr;
    // SAFETY: an IMFSinkWriter; AddStream is slot 3.
    let add_stream: AddStreamFn = unsafe { method(writer.ptr(), 3) };
    let mut stream = 0u32;
    // SAFETY: valid writer and media type.
    hr = unsafe { add_stream(writer.ptr(), out.ptr(), &mut stream) };
    if !succeeded(hr) {
        return Err(failed("the AAC stream (AddStream)", hr));
    }

    let mut input = Com::new();
    // SAFETY: input is a fresh out-pointer.
    hr = unsafe { MFCreateMediaType(input.put()) };
    if !succeeded(hr) {
        return Err(failed("MFCreateMediaType", hr));
    }
    let block_align = 2 * channels;
    set_guid(&input, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_AUDIO, "the input type")?;
    set_guid(&input, &MF_MT_SUBTYPE, &MF_AUDIO_FORMAT_PCM, "the input type")?;
    set_u32(&input, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16, "the input type")?;
    set_u32(&input, &MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate, "the input type")?;
    set_u32(&input, &MF_MT_AUDIO_NUM_CHANNELS, channels, "the input type")?;
    set_u32(&input, &MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align, "the input type")?;
    set_u32(&input, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, block_align * sample_rate, "the input type")?;

    type SetInputMediaTypeFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> Hr;
    // SAFETY: an IMFSinkWriter; SetInputMediaType is slot 4.
    let set_input: SetInputMediaTypeFn = unsafe { method(writer.ptr(), 4) };
    // SAFETY: valid writer, stream index and media type.
    hr = unsafe { set_input(writer.ptr(), stream, input.ptr(), std::ptr::null_mut()) };
    if !succeeded(hr) {
        return Err(failed("the encoder's input (SetInputMediaType)", hr));
    }

    type BeginWritingFn = unsafe extern "system" fn(*mut c_void) -> Hr;
    // SAFETY: an IMFSinkWriter; BeginWriting is slot 5.
    let begin: BeginWritingFn = unsafe { method(writer.ptr(), 5) };
    // SAFETY: the streams are configured.
    hr = unsafe { begin(writer.ptr()) };
    if !succeeded(hr) {
        return Err(failed("BeginWriting", hr));
    }

    type LockFn = unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> Hr;
    type UnlockFn = unsafe extern "system" fn(*mut c_void) -> Hr;
    type SetCurrentLengthFn = unsafe extern "system" fn(*mut c_void, u32) -> Hr;
    type SetSampleTimeFn = unsafe extern "system" fn(*mut c_void, i64) -> Hr;
    type AddBufferFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hr;
    type WriteSampleFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> Hr;
    type FinalizeFn = unsafe extern "system" fn(*mut c_void) -> Hr;

    const BLOCK: usize = 8192;
    let mut done = 0usize;
    while done < prepared.frames {
        let n = BLOCK.min(prepared.frames - done);
        let mut buffer = Com::new();
        // SAFETY: a fresh out-pointer and the byte length.
        hr = unsafe { MFCreateMemoryBuffer((n as u32) * block_align, buffer.put()) };
        if !succeeded(hr) {
            return Err(failed("MFCreateMemoryBuffer", hr));
        }
        let mut bytes: *mut u8 = std::ptr::null_mut();
        // SAFETY: an IMFMediaBuffer; Lock is slot 3.
        let lock: LockFn = unsafe { method(buffer.ptr(), 3) };
        // SAFETY: valid buffer.
        hr = unsafe { lock(buffer.ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut()) };
        if !succeeded(hr) {
            return Err(failed("locking a buffer", hr));
        }
        for i in 0..n {
            for c in 0..channels as usize {
                let v = if c == 0 { prepared.left[done + i] } else { prepared.right[done + i] };
                let pcm = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                // SAFETY: the buffer holds n * block_align bytes.
                unsafe {
                    let at = bytes.add((i * channels as usize + c) * 2) as *mut i16;
                    at.write_unaligned(pcm);
                }
            }
        }
        // SAFETY: an IMFMediaBuffer; Unlock is slot 4.
        let unlock: UnlockFn = unsafe { method(buffer.ptr(), 4) };
        // SAFETY: locked above.
        unsafe { unlock(buffer.ptr()) };
        // SAFETY: an IMFMediaBuffer; SetCurrentLength is slot 6.
        let set_length: SetCurrentLengthFn = unsafe { method(buffer.ptr(), 6) };
        // SAFETY: the bytes that were written.
        unsafe { set_length(buffer.ptr(), (n as u32) * block_align) };

        let mut sample = Com::new();
        // SAFETY: a fresh out-pointer.
        hr = unsafe { MFCreateSample(sample.put()) };
        if !succeeded(hr) {
            return Err(failed("MFCreateSample", hr));
        }
        // SAFETY: an IMFSample; AddBuffer is slot 42.
        let add_buffer: AddBufferFn = unsafe { method(sample.ptr(), 42) };
        // SAFETY: valid sample and buffer.
        unsafe { add_buffer(sample.ptr(), buffer.ptr()) };

        let start = (done as i64) * 10_000_000 / sample_rate as i64;
        let end = ((done + n) as i64) * 10_000_000 / sample_rate as i64;
        // SAFETY: an IMFSample; SetSampleTime is slot 36, SetSampleDuration slot 38.
        let set_time: SetSampleTimeFn = unsafe { method(sample.ptr(), 36) };
        let set_duration: SetSampleTimeFn = unsafe { method(sample.ptr(), 38) };
        // SAFETY: valid sample.
        unsafe {
            set_time(sample.ptr(), start);
            set_duration(sample.ptr(), end - start);
        }

        // SAFETY: an IMFSinkWriter; WriteSample is slot 6.
        let write: WriteSampleFn = unsafe { method(writer.ptr(), 6) };
        // SAFETY: valid writer, stream index and sample.
        hr = unsafe { write(writer.ptr(), stream, sample.ptr()) };
        if !succeeded(hr) {
            return Err(failed("encoding (WriteSample)", hr));
        }
        done += n;
    }

    // SAFETY: an IMFSinkWriter; Finalize is slot 11.
    let finalize: FinalizeFn = unsafe { method(writer.ptr(), 11) };
    // SAFETY: everything was written.
    hr = unsafe { finalize(writer.ptr()) };
    if !succeeded(hr) {
        return Err(failed("finishing the file (Finalize)", hr));
    }
    Ok(())
}
