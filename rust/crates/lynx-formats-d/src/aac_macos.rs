//! M4A export on macOS: AudioToolbox's ExtAudioFile writes an MPEG-4 audio file (kAudioFileM4AType)
//! through Apple's AAC encoder (kAudioFormatMPEG4AAC, AAC-LC). Port of `src/engine/AacEncoderMac.cpp`.
//! Plain C API, no Objective-C; linked with AudioToolbox and CoreFoundation.
#![allow(dead_code)]

use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use super::Prepared;

type OSStatus = i32;
type CFIndex = isize;
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFURLRef = *const c_void;
type ExtAudioFileRef = *mut c_void;
type AudioConverterRef = *mut c_void;
type UInt32 = u32;
type Float64 = f64;
type UInt8 = u8;

const NO_ERR: OSStatus = 0;

const fn fourcc(s: &[u8; 4]) -> UInt32 {
    u32::from_be_bytes(*s)
}

const K_AUDIO_FILE_M4A_TYPE: UInt32 = fourcc(b"m4af");
const K_AUDIO_FORMAT_MPEG4_AAC: UInt32 = fourcc(b"aac ");
const K_AUDIO_FORMAT_LINEAR_PCM: UInt32 = fourcc(b"lpcm");
const K_AUDIO_FORMAT_PROPERTY_ENCODERS: UInt32 = fourcc(b"enca");
const K_EXT_AUDIO_FILE_PROPERTY_CLIENT_DATA_FORMAT: UInt32 = fourcc(b"cfmt");
const K_EXT_AUDIO_FILE_PROPERTY_AUDIO_CONVERTER: UInt32 = fourcc(b"acnv");
const K_EXT_AUDIO_FILE_PROPERTY_CONVERTER_CONFIG: UInt32 = fourcc(b"ccon");
const K_AUDIO_CONVERTER_ENCODE_BIT_RATE: UInt32 = fourcc(b"brat");
const K_AUDIO_FORMAT_FLAG_IS_FLOAT: UInt32 = 1;
const K_AUDIO_FORMAT_FLAG_IS_PACKED: UInt32 = 8;
const K_AUDIO_FILE_FLAGS_ERASE_FILE: UInt32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    sample_rate: Float64,
    format_id: UInt32,
    format_flags: UInt32,
    bytes_per_packet: UInt32,
    frames_per_packet: UInt32,
    bytes_per_frame: UInt32,
    channels_per_frame: UInt32,
    bits_per_channel: UInt32,
    reserved: UInt32,
}

#[repr(C)]
struct AudioBuffer {
    number_channels: UInt32,
    data_byte_size: UInt32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    number_buffers: UInt32,
    buffers: [AudioBuffer; 1],
}

#[cfg_attr(target_os = "macos", link(name = "AudioToolbox", kind = "framework"))]
unsafe extern "C" {
    fn AudioFormatGetPropertyInfo(
        property_id: UInt32,
        specifier_size: UInt32,
        specifier: *const c_void,
        property_data_size: *mut UInt32,
    ) -> OSStatus;
    fn ExtAudioFileCreateWithURL(
        url: CFURLRef,
        file_type: UInt32,
        stream_description: *const AudioStreamBasicDescription,
        channel_layout: *const c_void,
        flags: UInt32,
        out: *mut ExtAudioFileRef,
    ) -> OSStatus;
    fn ExtAudioFileSetProperty(file: ExtAudioFileRef, property_id: UInt32, size: UInt32, data: *const c_void) -> OSStatus;
    fn ExtAudioFileGetProperty(file: ExtAudioFileRef, property_id: UInt32, size: *mut UInt32, data: *mut c_void) -> OSStatus;
    fn ExtAudioFileWrite(file: ExtAudioFileRef, frames: UInt32, list: *mut AudioBufferList) -> OSStatus;
    fn ExtAudioFileDispose(file: ExtAudioFileRef) -> OSStatus;
    fn AudioConverterSetProperty(
        converter: AudioConverterRef,
        property_id: UInt32,
        size: UInt32,
        data: *const c_void,
    ) -> OSStatus;
}

#[cfg_attr(target_os = "macos", link(name = "CoreFoundation", kind = "framework"))]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CFAllocatorRef,
        buffer: *const UInt8,
        length: CFIndex,
        is_directory: UInt8,
    ) -> CFURLRef;
    fn CFRelease(value: CFTypeRef);
}

fn failed(what: &str, status: OSStatus) -> String {
    format!("M4A export: {what} failed (OSStatus {status})")
}

fn find_encoder() -> bool {
    let format = K_AUDIO_FORMAT_MPEG4_AAC;
    let mut size: UInt32 = 0;
    // SAFETY: the property info call only reads the 4-byte format tag and writes the size.
    unsafe {
        AudioFormatGetPropertyInfo(K_AUDIO_FORMAT_PROPERTY_ENCODERS, 4, &format as *const _ as *const c_void, &mut size) == NO_ERR
            && size > 0
    }
}

pub fn available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(find_encoder)
}

pub fn unavailable_reason() -> String {
    "M4A (AAC) export needs macOS' AAC encoder, which was not found".to_string()
}

pub fn encode(path: &Path, prepared: &Prepared) -> Result<(), String> {
    let channels = prepared.channels as UInt32;
    let sample_rate = prepared.sample_rate as Float64;
    let frames = prepared.frames;
    let bytes = path.as_os_str().as_bytes();
    let url = unsafe {
        // SAFETY: `bytes` is a valid path for the call; the returned URL is released at the end.
        CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), bytes.len() as CFIndex, 0)
    };
    if url.is_null() {
        return Err("M4A export: bad file name".into());
    }

    let file_format = AudioStreamBasicDescription {
        sample_rate,
        format_id: K_AUDIO_FORMAT_MPEG4_AAC,
        channels_per_frame: channels,
        frames_per_packet: 1024,
        ..AudioStreamBasicDescription::default()
    };
    let mut file: ExtAudioFileRef = std::ptr::null_mut();
    // SAFETY: a valid URL and format description; the file handle is disposed below.
    let status = unsafe {
        ExtAudioFileCreateWithURL(
            url,
            K_AUDIO_FILE_M4A_TYPE,
            &file_format,
            std::ptr::null(),
            K_AUDIO_FILE_FLAGS_ERASE_FILE,
            &mut file,
        )
    };
    // SAFETY: the URL from CFURLCreateFromFileSystemRepresentation is owned here.
    unsafe { CFRelease(url) };
    if status != NO_ERR || file.is_null() {
        return Err(failed("creating the file", status));
    }

    // what LYNX hands over: interleaved 32-bit float (the converter makes AAC of it)
    let client = AudioStreamBasicDescription {
        sample_rate,
        format_id: K_AUDIO_FORMAT_LINEAR_PCM,
        format_flags: K_AUDIO_FORMAT_FLAG_IS_FLOAT | K_AUDIO_FORMAT_FLAG_IS_PACKED,
        bits_per_channel: 32,
        channels_per_frame: channels,
        frames_per_packet: 1,
        bytes_per_frame: 4 * channels,
        bytes_per_packet: 4 * channels,
        ..AudioStreamBasicDescription::default()
    };
    // SAFETY: the file handle is valid and the description is the documented client format.
    let mut status = unsafe {
        ExtAudioFileSetProperty(
            file,
            K_EXT_AUDIO_FILE_PROPERTY_CLIENT_DATA_FORMAT,
            std::mem::size_of::<AudioStreamBasicDescription>() as UInt32,
            &client as *const _ as *const c_void,
        )
    };
    if status == NO_ERR {
        // the bitrate is the converter's; ExtAudioFile picks the change up when its configuration is reset
        let mut converter: AudioConverterRef = std::ptr::null_mut();
        let mut size = std::mem::size_of::<AudioConverterRef>() as UInt32;
        // SAFETY: valid file handle, converter out-pointer and size.
        if unsafe { ExtAudioFileGetProperty(file, K_EXT_AUDIO_FILE_PROPERTY_AUDIO_CONVERTER, &mut size, &mut converter as *mut _ as *mut c_void) }
            == NO_ERR
            && !converter.is_null()
        {
            let bitrate = prepared.kbps * 1000;
            // SAFETY: the converter came from ExtAudioFile; the property takes a UInt32.
            unsafe {
                AudioConverterSetProperty(converter, K_AUDIO_CONVERTER_ENCODE_BIT_RATE, 4, &bitrate as *const _ as *const c_void);
            }
            let config: CFTypeRef = std::ptr::null();
            // SAFETY: the documented way to make the converter reread its settings.
            unsafe {
                ExtAudioFileSetProperty(file, K_EXT_AUDIO_FILE_PROPERTY_CONVERTER_CONFIG, std::mem::size_of::<CFTypeRef>() as UInt32, &config as *const _ as *const c_void);
            }
        }
    }
    if status != NO_ERR {
        // SAFETY: the handle from ExtAudioFileCreateWithURL is owned here.
        unsafe { ExtAudioFileDispose(file) };
        return Err(failed("the encoder's input format", status));
    }

    const BLOCK: usize = 8192;
    let mut interleaved = vec![0.0f32; BLOCK * prepared.channels];
    let mut done = 0usize;
    while done < frames && status == NO_ERR {
        let n = BLOCK.min(frames - done);
        for i in 0..n {
            for c in 0..prepared.channels {
                let v = if c == 0 { prepared.left[done + i] } else { prepared.right[done + i] };
                interleaved[i * prepared.channels + c] = v.clamp(-1.0, 1.0);
            }
        }
        let mut list = AudioBufferList {
            number_buffers: 1,
            buffers: [AudioBuffer {
                number_channels: channels,
                data_byte_size: (n * 4 * prepared.channels) as UInt32,
                data: interleaved.as_mut_ptr() as *mut c_void,
            }],
        };
        // SAFETY: the buffer list points at `n` frames of interleaved floats.
        status = unsafe { ExtAudioFileWrite(file, n as UInt32, &mut list) };
        done += n;
    }
    // SAFETY: the handle from ExtAudioFileCreateWithURL is owned here and disposed once.
    let closed = unsafe { ExtAudioFileDispose(file) };
    if status != NO_ERR || closed != NO_ERR {
        return Err(failed(
            if status != NO_ERR { "encoding (ExtAudioFileWrite)" } else { "finishing the file" },
            if status != NO_ERR { status } else { closed },
        ));
    }
    Ok(())
}
