//! The plugin sandbox's wire format (`engine/SandboxShared.h`): the fixed-size block shared by LYNX and the
//! child, the transport snapshot, and the parameter-change queue.
//!
//! Every field has a fixed size so a 64-bit LYNX and a 32-bit bridge share one layout. The block itself is
//! mapped through OS shared memory (`SandboxChannel` in the C++); that mapping is platform glue, but the
//! layout and the read / write helpers are portable and are ported here.

use std::sync::{Mutex, OnceLock};

pub const MAX_CHANNELS: usize = 32;
pub const MAX_FRAMES: usize = 4096; // PluginHost::maxBlockSize
pub const MAX_MIDI: usize = 1024;
pub const MAX_PARAMS: usize = 512;
pub const MAX_TIMED: usize = 512;
pub const MAGIC: u32 = 0x4C59_4E58; // "LYNX"

/// The diagnostics environment variable (`LYNX_SANDBOX_LOG=file` logs the steps, one file per process).
pub const TRACE_ENV: &str = "LYNX_SANDBOX_LOG";

/// `processTag()` in `SandboxShared.h`: one random tag per process, in `[0, 1_000_000)`, so the log
/// files of the parent and its children do not collide (`<path>.<tag>`).
pub fn process_tag() -> i32 {
    static TAG: OnceLock<i32> = OnceLock::new();
    *TAG.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos() as u64)
            .unwrap_or(0);
        // splitmix64 over the clock and pid: a process-unique-ish tag, as the system random gives.
        let mut state = nanos ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % 1_000_000) as i32
    })
}

/// The log file for `base` in this process (`path + "." + processTag()`).
pub fn trace_path_for(base: &str, tag: i32) -> String {
    format!("{base}.{tag}")
}

/// One log line (`<millisecond counter> <what>\n`).
pub fn trace_line(millisecond_counter: u64, what: &str) -> String {
    format!("{millisecond_counter} {what}\n")
}

/// Appends one trace line to `base`'s per-process file; false when `base` is empty or the write fails
/// (the C++ `appendText` reports nothing either).
pub fn trace_append_to(base: &str, tag: i32, millisecond_counter: u64, what: &str) -> bool {
    if base.is_empty() {
        return false;
    }
    use std::io::Write;
    let line = trace_line(millisecond_counter, what);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(trace_path_for(base, tag))
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .is_ok()
}

/// `trace()` in `SandboxShared.h`: when `LYNX_SANDBOX_LOG` names a file, appends a timestamped line to
/// this process's log; otherwise does nothing.
pub fn trace(what: &str) {
    let Ok(base) = std::env::var(TRACE_ENV) else { return };
    if base.is_empty() {
        return;
    }
    let counter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let _ = trace_append_to(&base, process_tag(), counter, what);
}

/// One MIDI event of a block (`SharedBlock::Midi`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Midi {
    pub offset: i32,
    pub size: u8,
    pub bytes: [u8; 3],
}

/// One parameter change (`SharedBlock::Param`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Param {
    pub index: i32,
    pub value: f32,
}

/// The host's play head for one block (`SharedBlock::Transport`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(8))]
pub struct Transport {
    pub bpm: f64,
    pub ppq: f64,
    pub bar_start: f64,
    pub loop_start: f64,
    pub loop_end: f64,
    pub samples: i64,
    pub numerator: i32,
    pub denominator: i32,
    pub flags: i32,
    pub spare: i32,
}

impl Transport {
    pub const VALID: i32 = 1;
    pub const PLAYING: i32 = 2;
    pub const LOOPING: i32 = 4;
    pub const RECORDING: i32 = 8;
    pub const HAS_PPQ: i32 = 16;
    pub const HAS_BAR: i32 = 32;
    pub const HAS_LOOP: i32 = 64;
    pub const HAS_SAMPLES: i32 = 128;
    pub const HAS_BPM: i32 = 256;
    pub const HAS_SIGNATURE: i32 = 512;
}

/// The portable part of JUCE's `AudioPlayHead::PositionInfo`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PositionInfo {
    pub is_playing: bool,
    pub is_looping: bool,
    pub is_recording: bool,
    pub bpm: Option<f64>,
    pub ppq: Option<f64>,
    pub bar_start: Option<f64>,
    pub loop_points: Option<(f64, f64)>,
    pub samples: Option<i64>,
    pub signature: Option<(i32, i32)>,
}

/// The parent writes a block's play head; the child's play head reads it back.
pub fn write_transport(transport: &mut Transport, position: Option<&PositionInfo>) {
    *transport = Transport::default();
    let Some(position) = position else { return };
    let mut flags =
        Transport::VALID | if position.is_playing { Transport::PLAYING } else { 0 } | if position.is_looping { Transport::LOOPING } else { 0 } | if position.is_recording { Transport::RECORDING } else { 0 };
    if let Some(v) = position.bpm {
        transport.bpm = v;
        flags |= Transport::HAS_BPM;
    }
    if let Some(v) = position.ppq {
        transport.ppq = v;
        flags |= Transport::HAS_PPQ;
    }
    if let Some(v) = position.bar_start {
        transport.bar_start = v;
        flags |= Transport::HAS_BAR;
    }
    if let Some((start, end)) = position.loop_points {
        transport.loop_start = start;
        transport.loop_end = end;
        flags |= Transport::HAS_LOOP;
    }
    if let Some(v) = position.samples {
        transport.samples = v;
        flags |= Transport::HAS_SAMPLES;
    }
    if let Some((numerator, denominator)) = position.signature {
        transport.numerator = numerator;
        transport.denominator = denominator;
        flags |= Transport::HAS_SIGNATURE;
    }
    transport.flags = flags;
}

/// Reads [`write_transport`]'s block; `None` when it carries no position.
pub fn read_transport(transport: &Transport) -> Option<PositionInfo> {
    if transport.flags & Transport::VALID == 0 {
        return None;
    }
    Some(PositionInfo {
        is_playing: transport.flags & Transport::PLAYING != 0,
        is_looping: transport.flags & Transport::LOOPING != 0,
        is_recording: transport.flags & Transport::RECORDING != 0,
        bpm: (transport.flags & Transport::HAS_BPM != 0).then_some(transport.bpm),
        ppq: (transport.flags & Transport::HAS_PPQ != 0).then_some(transport.ppq),
        bar_start: (transport.flags & Transport::HAS_BAR != 0).then_some(transport.bar_start),
        loop_points: (transport.flags & Transport::HAS_LOOP != 0).then_some((transport.loop_start, transport.loop_end)),
        samples: (transport.flags & Transport::HAS_SAMPLES != 0).then_some(transport.samples),
        signature: (transport.flags & Transport::HAS_SIGNATURE != 0).then_some((transport.numerator, transport.denominator)),
    })
}

/// The block both processes map (`SharedBlock`): input audio / MIDI / parameters, the transport and the
/// plugin's output for one block.
#[repr(C)]
pub struct SharedBlock {
    pub magic: u32,
    pub frames: i32,
    pub channels: i32,
    pub midi_count: i32,
    pub param_count: i32,
    pub param_out_count: i32,
    pub latency: i32,
    /// 1 real time, 2 offline, 0 unchanged (the worker re-prepares the plugin), plus a reset before the block.
    pub mode: i32,
    pub reset_first: i32,
    pub transport: Transport,
    pub midi: [Midi; MAX_MIDI],
    pub params: [Param; MAX_PARAMS],
    pub params_out: [Param; MAX_PARAMS],
    pub audio: [[f32; MAX_FRAMES]; MAX_CHANNELS],
    pub timed_count: i32,
    pub timed: [Param; MAX_TIMED],
    pub timed_offsets: [i32; MAX_TIMED],
    pub midi_out_count: i32,
    pub midi_out: [Midi; MAX_MIDI],
}

impl Default for SharedBlock {
    fn default() -> Self {
        Self {
            magic: 0,
            frames: 0,
            channels: 0,
            midi_count: 0,
            param_count: 0,
            param_out_count: 0,
            latency: 0,
            mode: 0,
            reset_first: 0,
            transport: Transport::default(),
            midi: [Midi::default(); MAX_MIDI],
            params: [Param::default(); MAX_PARAMS],
            params_out: [Param::default(); MAX_PARAMS],
            audio: [[0.0; MAX_FRAMES]; MAX_CHANNELS],
            timed_count: 0,
            timed: [Param::default(); MAX_TIMED],
            timed_offsets: [0; MAX_TIMED],
            midi_out_count: 0,
            midi_out: [Midi::default(); MAX_MIDI],
        }
    }
}

impl SharedBlock {
    /// A block with the magic set, as a channel's creator writes it.
    pub fn new() -> Self {
        Self { magic: MAGIC, ..Self::default() }
    }

    pub fn is_valid(&self) -> bool {
        self.magic == MAGIC
    }
}

/// Parameter-change queue with multiple producers (UI and audio thread) and one consumer.
pub struct ParamQueue {
    items: Mutex<Vec<Param>>,
}

impl Default for ParamQueue {
    fn default() -> Self {
        Self { items: Mutex::new(Vec::with_capacity(4096)) }
    }
}

impl ParamQueue {
    pub const CAPACITY: usize = 4096;

    /// Appends one change; a full queue drops it, as the fixed C++ array does.
    pub fn push(&self, index: i32, value: f32) {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        if items.len() < Self::CAPACITY {
            items.push(Param { index, value });
        }
    }

    /// Moves up to `out.len()` changes to `out`, oldest first; returns how many.
    pub fn drain(&self, out: &mut [Param]) -> usize {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let n = items.len().min(out.len());
        out[..n].copy_from_slice(&items[..n]);
        items.drain(..n);
        n
    }

    pub fn len(&self) -> usize {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_has_the_cpp_layout() {
        // SharedBlock layout static_asserts in SandboxShared.h
        assert_eq!(std::mem::offset_of!(SharedBlock, transport), 40);
        assert_eq!(std::mem::size_of::<Transport>(), 64);
        assert_eq!(std::mem::offset_of!(SharedBlock, midi), 104);
        assert_eq!(std::mem::size_of::<Midi>(), 8);
        assert_eq!(std::mem::size_of::<Param>(), 8);
        // 64-bit and 32-bit builds share this size (x86 MinGW aligns doubles to 8 as x64 does)
        assert_eq!(std::mem::size_of::<SharedBlock>(), 555_120);
        assert_eq!(std::mem::align_of::<SharedBlock>(), 8);
    }

    #[test]
    fn transport_round_trips_every_field() {
        let position = PositionInfo {
            is_playing: true,
            is_looping: true,
            is_recording: false,
            bpm: Some(137.0),
            ppq: Some(8.0),
            bar_start: Some(4.0),
            loop_points: Some((1.0, 9.0)),
            samples: Some(12345),
            signature: Some((3, 4)),
        };
        let mut t = Transport::default();
        write_transport(&mut t, Some(&position));
        assert_eq!(read_transport(&t), Some(position));
        assert_eq!(t.flags & Transport::VALID, Transport::VALID);
        // no position: all zero, nothing read back
        write_transport(&mut t, None);
        assert_eq!(t, Transport::default());
        assert_eq!(read_transport(&t), None);
    }

    #[test]
    fn transport_flags_only_carry_what_was_set() {
        let mut t = Transport::default();
        write_transport(&mut t, Some(&PositionInfo { is_playing: true, bpm: Some(120.0), ..Default::default() }));
        let read = read_transport(&t).unwrap();
        assert!(read.is_playing);
        assert_eq!(read.bpm, Some(120.0));
        assert_eq!(read.ppq, None);
        assert_eq!(read.signature, None);
        assert_eq!(t.flags & Transport::HAS_BPM, Transport::HAS_BPM);
        assert_eq!(t.flags & Transport::HAS_PPQ, 0);
    }

    #[test]
    fn param_queue_is_fifo_and_bounded() {
        let queue = ParamQueue::default();
        queue.push(1, 0.25);
        queue.push(2, 0.5);
        let mut out = [Param::default(); 8];
        assert_eq!(queue.drain(&mut out), 2);
        assert_eq!(out[0], Param { index: 1, value: 0.25 });
        assert_eq!(out[1], Param { index: 2, value: 0.5 });
        assert!(queue.is_empty());
        // a drain smaller than the queue keeps the rest, oldest first
        for i in 0..5 {
            queue.push(i, i as f32);
        }
        let mut two = [Param::default(); 2];
        assert_eq!(queue.drain(&mut two), 2);
        assert_eq!(two[1].index, 1);
        assert_eq!(queue.len(), 3);
        let mut rest = [Param::default(); 8];
        assert_eq!(queue.drain(&mut rest), 3);
        assert_eq!(rest[0].index, 2);
        // a full queue drops the newest
        let queue = ParamQueue::default();
        for i in 0..(ParamQueue::CAPACITY + 10) {
            queue.push(i as i32, 1.0);
        }
        assert_eq!(queue.len(), ParamQueue::CAPACITY);
        let mut first = [Param::default(); 1];
        queue.drain(&mut first);
        assert_eq!(first[0].index, 0);
    }

    #[test]
    fn trace_tags_one_file_per_process_and_appends_timestamped_lines() {
        // SandboxShared.h: processTag() is one tag a process, in [0, 1_000_000); trace() writes
        // "<millisecond counter> <what>\n" to "<path>.<tag>" (LYNX_SANDBOX_LOG).
        let tag = process_tag();
        assert!((0..1_000_000).contains(&tag));
        assert_eq!(process_tag(), tag);
        assert_eq!(trace_path_for("/tmp/lynx-sandbox", 42), "/tmp/lynx-sandbox.42");
        assert_eq!(trace_line(123, "parent: session"), "123 parent: session\n");

        let dir = std::env::temp_dir().join(format!("lynx-bridge-trace-{}-{}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("sandbox.log");
        let base = base.to_str().unwrap();
        let _ = std::fs::remove_file(trace_path_for(base, tag));
        assert!(trace_append_to(base, tag, 100, "parent: session"));
        assert!(trace_append_to(base, tag, 250, "child: message open slot 0"));
        assert_eq!(
            std::fs::read_to_string(trace_path_for(base, tag)).unwrap(),
            "100 parent: session\n250 child: message open slot 0\n"
        );
        assert!(!trace_append_to("", tag, 0, "nothing"));
        let _ = std::fs::remove_file(trace_path_for(base, tag));
        let _ = std::fs::remove_dir(&dir);

        trace("parent: session"); // no LYNX_SANDBOX_LOG in the test env: a no-op
    }

    #[test]
    fn a_new_block_has_the_magic() {
        // the block is 555 KB: give the test thread room for the temporaries a debug build makes
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let block = SharedBlock::new();
                assert!(block.is_valid());
                assert_eq!(block.audio[MAX_CHANNELS - 1][MAX_FRAMES - 1], 0.0);
                assert!(!SharedBlock::default().is_valid());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
