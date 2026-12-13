//! Port of `src/core/MidiSync.cpp`: MIDI clock / MTC master sync and external clock sync.
//!
//! FL Studio's Options › MIDI "Send master sync" (MIDI clock + Song Position Pointer, or MIDI Time Code at
//! 24 / 25 / 30 / 29.97 fps, drop or non-drop) to an output and "External clock sync" (LYNX follows an incoming MIDI
//! clock: tempo, Start / Continue / Stop, Song Position Pointer). Pure logic, no devices.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const TICKS_PER_QUARTER: f64 = 960.0;
const TICKS_PER_PULSE: f64 = TICKS_PER_QUARTER / 24.0; // 40
const TICKS_PER_SIXTEENTH: f64 = TICKS_PER_QUARTER / 4.0;

/// FL's "Synchronization type" list (the order of its combo box, without the separator).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncType {
    MidiClock,
    Mtc24,
    Mtc25,
    Mtc30Drop,
    Mtc30,
    Mtc2997Drop,
    Mtc2997,
}

pub const SYNC_TYPE_COUNT: usize = 7;

pub const ALL_SYNC_TYPES: [SyncType; SYNC_TYPE_COUNT] = [
    SyncType::MidiClock,
    SyncType::Mtc24,
    SyncType::Mtc25,
    SyncType::Mtc30Drop,
    SyncType::Mtc30,
    SyncType::Mtc2997Drop,
    SyncType::Mtc2997,
];

/// Stable name for the settings file ("clock", "mtc24", …).
pub fn sync_type_key(t: SyncType) -> &'static str {
    match t {
        SyncType::MidiClock => "clock",
        SyncType::Mtc24 => "mtc24",
        SyncType::Mtc25 => "mtc25",
        SyncType::Mtc30Drop => "mtc30drop",
        SyncType::Mtc30 => "mtc30",
        SyncType::Mtc2997Drop => "mtc2997drop",
        SyncType::Mtc2997 => "mtc2997",
    }
}

pub fn sync_type_from_key(key: &str) -> SyncType {
    ALL_SYNC_TYPES
        .into_iter()
        .find(|t| sync_type_key(*t) == key)
        .unwrap_or(SyncType::MidiClock)
}

/// English UI name, as FL's list.
pub fn sync_type_name(t: SyncType) -> &'static str {
    match t {
        SyncType::MidiClock => "MIDI clock",
        SyncType::Mtc24 => "MTC 24 fps",
        SyncType::Mtc25 => "MTC 25 fps",
        SyncType::Mtc30Drop => "MTC 30 fps (drop)",
        SyncType::Mtc30 => "MTC 30 fps (non-drop)",
        SyncType::Mtc2997Drop => "MTC 29.97 fps (drop)",
        SyncType::Mtc2997 => "MTC 29.97 fps (non-drop)",
    }
}

// --- MIDI Time Code -----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MtcRate {
    /// real frames per second (29.97 = 30000 / 1001)
    pub fps: f64,
    /// frames counted per second in the labels (30 for 29.97)
    pub nominal: i32,
    /// drop-frame numbering (labels 0 and 1 skipped each minute except every 10th)
    pub drop: bool,
    /// the rate bits in the hours byte: 0 = 24, 1 = 25, 2 = 30 drop, 3 = 30
    pub code: i32,
}

pub fn mtc_rate(t: SyncType) -> MtcRate {
    match t {
        SyncType::Mtc24 => MtcRate { fps: 24.0, nominal: 24, drop: false, code: 0 },
        SyncType::Mtc25 => MtcRate { fps: 25.0, nominal: 25, drop: false, code: 1 },
        SyncType::Mtc30Drop => MtcRate { fps: 30.0, nominal: 30, drop: true, code: 2 },
        SyncType::Mtc30 => MtcRate { fps: 30.0, nominal: 30, drop: false, code: 3 },
        SyncType::Mtc2997Drop => MtcRate { fps: 30000.0 / 1001.0, nominal: 30, drop: true, code: 2 },
        SyncType::Mtc2997 => MtcRate { fps: 30000.0 / 1001.0, nominal: 30, drop: false, code: 3 },
        SyncType::MidiClock => MtcRate { fps: 25.0, nominal: 25, drop: false, code: 1 },
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timecode {
    pub hours: i32,
    pub minutes: i32,
    pub seconds: i32,
    pub frames: i32,
}

/// The label of frame number `frame` (0 = 00:00:00:00), drop-frame numbering when the rate says so.
pub fn frame_to_timecode(mut frame: i64, rate: &MtcRate) -> Timecode {
    frame = frame.max(0);
    let n = rate.nominal as i64;
    if rate.drop {
        // 30-frame numbering with labels 0 and 1 dropped at each minute except every tenth: 17 982 frames per 10 min
        let per_ten = 10 * 60 * n - 9 * 2;
        let per_minute = 60 * n - 2;
        let tens = frame / per_ten;
        let rest = frame % per_ten;
        frame += 18 * tens + if rest > 1 { 2 * ((rest - 2) / per_minute) } else { 0 };
    }
    Timecode {
        frames: (frame % n) as i32,
        seconds: (frame / n % 60) as i32,
        minutes: (frame / (n * 60) % 60) as i32,
        hours: (frame / (n * 3600) % 24) as i32,
    }
}

/// The inverse (for tests and the receiver display).
pub fn timecode_to_frame(tc: &Timecode, rate: &MtcRate) -> i64 {
    let n = rate.nominal as i64;
    let mut frame = (tc.hours as i64 * 3600 + tc.minutes as i64 * 60 + tc.seconds as i64) * n + tc.frames as i64;
    if rate.drop {
        let minutes = tc.hours as i64 * 60 + tc.minutes as i64;
        frame -= 2 * (minutes - minutes / 10);
    }
    frame
}

/// Quarter-frame message piece 0…7 (the data byte after 0xF1) for timecode `tc`.
pub fn quarter_frame_data(tc: &Timecode, piece: i32, rate_code: i32) -> u8 {
    let value = match piece & 7 {
        0 => tc.frames & 0x0f,
        1 => (tc.frames >> 4) & 0x01,
        2 => tc.seconds & 0x0f,
        3 => (tc.seconds >> 4) & 0x03,
        4 => tc.minutes & 0x0f,
        5 => (tc.minutes >> 4) & 0x03,
        6 => tc.hours & 0x0f,
        7 => ((tc.hours >> 4) & 0x01) | ((rate_code & 3) << 1),
        _ => 0,
    };
    (((piece & 7) << 4) | value) as u8
}

/// The full-frame SysEx F0 7F 7F 01 01 hh mm ss ff F7 (10 bytes).
pub fn full_frame(tc: &Timecode, rate_code: i32, out: &mut [u8; 10]) {
    *out = [
        0xf0,
        0x7f,
        0x7f,
        0x01,
        0x01,
        (((rate_code & 3) << 5) | (tc.hours & 0x1f)) as u8,
        (tc.minutes & 0x3f) as u8,
        (tc.seconds & 0x3f) as u8,
        (tc.frames & 0x1f) as u8,
        0xf7,
    ];
}

// --- what the generator sends -------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Message {
    /// offset in the block it belongs to
    pub sample: i32,
    pub size: u8,
    pub bytes: [u8; 10],
}

#[derive(Clone, Debug)]
pub struct MessageList<const CAP: usize> {
    pub items: [Message; CAP],
    pub count: usize,
    pub overflow: bool,
}

impl<const CAP: usize> Default for MessageList<CAP> {
    fn default() -> Self {
        Self { items: [Message { sample: 0, size: 0, bytes: [0; 10] }; CAP], count: 0, overflow: false }
    }
}

impl<const CAP: usize> MessageList<CAP> {
    pub fn clear(&mut self) {
        self.count = 0;
        self.overflow = false;
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn add(&mut self, sample: i32, b: &[u8]) {
        if self.count >= CAP {
            self.overflow = true;
            return;
        }
        let m = &mut self.items[self.count];
        m.sample = sample;
        m.size = 0;
        for &v in b {
            m.bytes[m.size as usize] = v;
            m.size += 1;
        }
        self.count += 1;
    }
}

pub type BlockMessages = MessageList<512>;

/// One audio block as the transport plays it.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    /// position at the block's first sample (core ticks, 960 PPQ)
    pub start_ticks: f64,
    /// the tempo during the block
    pub ticks_per_sample: f64,
    pub sample_rate: f64,
    pub num_samples: i32,
    pub playing: bool,
    /// the position was moved before this block while playing (also detected: a block that doesn't start where the
    /// previous one ended)
    pub jumped: bool,
}

impl Default for Block {
    fn default() -> Self {
        Self { start_ticks: 0.0, ticks_per_sample: 0.0, sample_rate: 44100.0, num_samples: 0, playing: false, jumped: false }
    }
}

/// Song Position Pointer value (MIDI beats = 16th notes) for a tick position; rounded up to the next 16th so the
/// first clock after Continue falls exactly on it.
pub fn spp_for(ticks: f64) -> i32 {
    let sixteenths = (ticks.max(0.0) / TICKS_PER_SIXTEENTH - 1.0e-6).ceil();
    sixteenths.min(16383.0) as i32
}

/// Master sync generator for one output.
#[derive(Clone, Debug)]
pub struct Generator {
    sync_type: SyncType,
    was_playing: bool,
    next_pulse_ticks: f64,
    expected_ticks: f64,
    next_quarter: i64,
    mtc_seconds: f64,
}

impl Default for Generator {
    fn default() -> Self {
        Self {
            sync_type: SyncType::MidiClock,
            was_playing: false,
            next_pulse_ticks: 0.0,
            expected_ticks: 0.0,
            next_quarter: 0,
            mtc_seconds: 0.0,
        }
    }
}

impl Generator {
    pub fn set_type(&mut self, t: SyncType) {
        if t != self.sync_type {
            self.sync_type = t;
            self.reset();
        }
    }

    pub fn sync_type(&self) -> SyncType {
        self.sync_type
    }

    pub fn reset(&mut self) {
        self.was_playing = false;
        self.next_pulse_ticks = 0.0;
        self.expected_ticks = 0.0;
        self.next_quarter = 0;
        self.mtc_seconds = 0.0;
    }

    /// Appends this block's messages (sample offsets relative to the block). `song_seconds` = the song time of the
    /// block's first sample (MTC only).
    pub fn process(&mut self, block: &Block, song_seconds: f64, out: &mut BlockMessages) {
        if block.num_samples <= 0 {
            return;
        }
        // a jump the caller didn't flag: the block doesn't start where the last one ended
        let mut b = *block;
        b.jumped = block.jumped || (block.playing && self.was_playing && (block.start_ticks - self.expected_ticks).abs() > 0.5);
        if self.sync_type == SyncType::MidiClock {
            self.process_clock(&b, out);
        } else {
            self.process_mtc(&b, song_seconds, out);
        }
        self.expected_ticks = block.start_ticks + block.num_samples as f64 * block.ticks_per_sample;
    }

    fn process_clock(&mut self, block: &Block, out: &mut BlockMessages) {
        if !block.playing {
            if self.was_playing {
                out.add(0, &[0xfc]); // Stop
            }
            self.was_playing = false;
            return;
        }

        if !self.was_playing || block.jumped {
            if self.was_playing {
                out.add(0, &[0xfc]); // a jump while playing: stop, relocate, continue
            }
            if block.start_ticks < 0.5 {
                out.add(0, &[0xfa]); // Start (from the song's beginning)
                self.next_pulse_ticks = 0.0;
            } else {
                let spp = spp_for(block.start_ticks);
                out.add(0, &[0xf2, (spp & 0x7f) as u8, ((spp >> 7) & 0x7f) as u8]);
                out.add(0, &[0xfb]); // Continue: the first clock after it is at the SPP
                self.next_pulse_ticks = spp as f64 * TICKS_PER_SIXTEENTH;
            }
            self.was_playing = true;
        }

        if block.ticks_per_sample <= 0.0 {
            return;
        }
        let end = block.start_ticks + block.num_samples as f64 * block.ticks_per_sample;
        // (a pulse is due at the first sample whose position reaches it)
        while self.next_pulse_ticks < end - 1.0e-9 {
            let at = ((self.next_pulse_ticks - block.start_ticks) / block.ticks_per_sample - 1.0e-9).ceil();
            out.add((at as i32).clamp(0, block.num_samples - 1), &[0xf8]);
            self.next_pulse_ticks += TICKS_PER_PULSE;
            if out.overflow {
                break;
            }
        }
    }

    fn process_mtc(&mut self, block: &Block, song_seconds: f64, out: &mut BlockMessages) {
        if !block.playing {
            self.was_playing = false; // MTC: the quarter frames stop, the receiver stops with them
            return;
        }
        let rate = mtc_rate(self.sync_type);
        let quarter = 1.0 / (rate.fps * 4.0);

        if !self.was_playing || block.jumped {
            self.mtc_seconds = song_seconds.max(0.0);
            let frame = (self.mtc_seconds * rate.fps + 1.0e-9).floor() as i64;
            let mut m = Message { sample: 0, size: 10, bytes: [0; 10] };
            full_frame(&frame_to_timecode(frame, &rate), rate.code, &mut m.bytes);
            if out.count < CAP_512 {
                out.items[out.count] = m;
                out.count += 1;
            }
            // the quarter frames resume at the next even frame
            let mut first = (self.mtc_seconds * rate.fps - 1.0e-9).ceil() as i64;
            if first % 2 != 0 {
                first += 1;
            }
            self.next_quarter = first * 4;
            self.was_playing = true;
        }

        let block_seconds = block.num_samples as f64 / block.sample_rate;
        while self.next_quarter as f64 * quarter < self.mtc_seconds + block_seconds - 1.0e-12 {
            let at = ((self.next_quarter as f64 * quarter - self.mtc_seconds) * block.sample_rate - 1.0e-6).ceil();
            let piece = (self.next_quarter % 8) as i32;
            let tc = frame_to_timecode((self.next_quarter / 8) * 2, &rate);
            out.add((at as i32).clamp(0, block.num_samples - 1), &[0xf1, quarter_frame_data(&tc, piece, rate.code)]);
            self.next_quarter += 1;
            if out.overflow {
                break;
            }
        }
        self.mtc_seconds += block_seconds;
    }
}

const CAP_512: usize = 512;

// --- external clock in --------------------------------------------------------------------------------------------

fn store_f64(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

fn load_f64(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Relaxed))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Command {
    #[default]
    None,
    Start,
    Stop,
    Resume,
    Locate,
}

#[derive(Clone, Copy, Debug, Default)]
struct Pending {
    command: Command,
    ticks: f64,
}

/// Fed by the MIDI thread with each real-time / SPP message and its time stamp (seconds). Publishes a smoothed tempo
/// and a song position for the audio thread.
pub struct Receiver {
    // MIDI thread only
    times: [f64; Self::WINDOW + 1],
    time_count: usize,
    time_head: usize,
    change_votes: i32,
    shown_bpm: f64,
    armed: bool,
    /// the master's position (ticks) at the last pulse
    position_ticks: f64,
    spp_ticks: f64,

    tempo: AtomicU64,
    last_pulse: AtomicU64,
    last_pulse_ticks: AtomicU64,
    pulse_seconds: AtomicU64,
    is_running: AtomicBool,
    fast: AtomicBool,

    commands: [Pending; 64],
    command_head: usize,
    command_count: usize,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    pub const WINDOW: usize = 96; // pulses in the tempo estimate (four beats)
    pub const HYSTERESIS: f64 = 0.1; // BPM
    pub const MIN_BPM: f64 = 10.0;
    pub const MAX_BPM: f64 = 522.0; // FL's tempo range

    pub fn new() -> Self {
        Self {
            times: [0.0; Self::WINDOW + 1],
            time_count: 0,
            time_head: 0,
            change_votes: 0,
            shown_bpm: 0.0,
            armed: false,
            position_ticks: 0.0,
            spp_ticks: 0.0,
            tempo: AtomicU64::new(0.0f64.to_bits()),
            last_pulse: AtomicU64::new((-1.0f64).to_bits()),
            last_pulse_ticks: AtomicU64::new(0.0f64.to_bits()),
            pulse_seconds: AtomicU64::new(0.0f64.to_bits()),
            is_running: AtomicBool::new(false),
            fast: AtomicBool::new(false),
            commands: [Pending::default(); 64],
            command_head: 0,
            command_count: 0,
        }
    }

    /// Returns true if the message was a sync message (consumed).
    pub fn feed(&mut self, bytes: &[u8], seconds: f64) -> bool {
        if bytes.is_empty() {
            return false;
        }
        match bytes[0] {
            0xf8 => {
                self.pulse(seconds);
                true
            }
            0xfa => {
                // Start: from the beginning, on the next pulse
                self.spp_ticks = 0.0;
                self.armed = true;
                self.push_command(Command::Start, 0.0);
                true
            }
            0xfb => {
                // Continue: from the last Song Position Pointer, on the next pulse
                self.armed = true;
                self.push_command(Command::Resume, self.spp_ticks);
                true
            }
            0xfc => {
                self.armed = false;
                self.is_running.store(false, Ordering::Relaxed);
                store_f64(&self.last_pulse_ticks, self.position_ticks);
                self.spp_ticks = self.position_ticks; // a Continue without an SPP resumes where it stopped
                self.push_command(Command::Stop, self.position_ticks);
                true
            }
            0xf2 => {
                if bytes.len() < 3 {
                    return true;
                }
                self.spp_ticks = (((bytes[1] & 0x7f) as i32) | (((bytes[2] & 0x7f) as i32) << 7)) as f64 * TICKS_PER_SIXTEENTH;
                self.position_ticks = self.spp_ticks;
                store_f64(&self.last_pulse_ticks, self.position_ticks);
                self.push_command(Command::Locate, self.spp_ticks);
                true
            }
            _ => false,
        }
    }

    pub fn reset(&mut self) {
        self.time_count = 0;
        self.time_head = 0;
        self.change_votes = 0;
        self.shown_bpm = 0.0;
        self.armed = false;
        self.position_ticks = 0.0;
        self.spp_ticks = 0.0;
        store_f64(&self.tempo, 0.0);
        store_f64(&self.last_pulse, -1.0);
        store_f64(&self.last_pulse_ticks, 0.0);
        store_f64(&self.pulse_seconds, 0.0);
        self.is_running.store(false, Ordering::Relaxed);
        self.fast.store(false, Ordering::Relaxed);
    }

    fn push_command(&mut self, c: Command, ticks: f64) {
        if self.command_count >= self.commands.len() {
            return; // (the C++ queue drops it too)
        }
        let at = (self.command_head + self.command_count) % self.commands.len();
        self.commands[at] = Pending { command: c, ticks };
        self.command_count += 1;
    }

    pub fn pop_command(&mut self) -> Option<(Command, f64)> {
        if self.command_count == 0 {
            return None;
        }
        let p = self.commands[self.command_head];
        self.command_head = (self.command_head + 1) % self.commands.len();
        self.command_count -= 1;
        Some((p.command, p.ticks))
    }

    /// 0 = no clock yet
    pub fn bpm(&self) -> f64 {
        load_f64(&self.tempo)
    }

    pub fn running(&self) -> bool {
        self.is_running.load(Ordering::Relaxed)
    }

    /// A clock in the last 0.5 s.
    pub fn receiving(&self, now: f64) -> bool {
        let last = load_f64(&self.last_pulse);
        last >= 0.0 && now - last < 0.5
    }

    /// The song position (ticks) the master is at at time `seconds`, while running.
    pub fn ticks_at(&self, seconds: f64) -> f64 {
        let base = load_f64(&self.last_pulse_ticks);
        let last = load_f64(&self.last_pulse);
        let period = load_f64(&self.pulse_seconds);
        if !self.running() || last < 0.0 || period <= 0.0 {
            return base;
        }
        // (extrapolated up to 0.1 s past the last pulse, at least one pulse)
        base + TICKS_PER_PULSE * ((seconds - last) / period).clamp(0.0, (0.1 / period).max(1.0))
    }

    /// Over 522 BPM (FL: "Clock is too fast !")
    pub fn too_fast(&self) -> bool {
        self.fast.load(Ordering::Relaxed)
    }

    fn pulse(&mut self, seconds: f64) {
        // tempo: the last `window` + 1 pulse times in a ring, oldest first when fitted
        const SIZE: usize = Receiver::WINDOW + 1;
        self.times[self.time_head] = seconds;
        self.time_head = (self.time_head + 1) % SIZE;
        self.time_count = (self.time_count + 1).min(SIZE);

        let mut ordered = [0.0; SIZE];
        for i in 0..self.time_count {
            ordered[i] = self.times[(self.time_head + 2 * SIZE - self.time_count + i) % SIZE];
        }

        // a tempo change: the mean of the last 6 intervals is more than 4 % off the fitted period on two pulses
        // running. The fit then restarts from those 7 pulses.
        const RECENT: usize = 6;
        if self.time_count > RECENT + 4 {
            let fitted = fit_bpm(&ordered[..self.time_count - RECENT]);
            let mean = (ordered[self.time_count - 1] - ordered[self.time_count - 1 - RECENT]) / RECENT as f64;
            let period = if fitted > 0.0 { 60.0 / (fitted * 24.0) } else { 0.0 };
            self.change_votes = if period > 0.0 && (mean / period - 1.0).abs() > 0.04 {
                self.change_votes + 1
            } else {
                0
            };
            if self.change_votes >= 2 {
                for i in 0..=RECENT {
                    self.times[i] = ordered[self.time_count - 1 - RECENT + i];
                }
                self.time_count = RECENT + 1;
                self.time_head = self.time_count % SIZE;
                ordered[..self.time_count].copy_from_slice(&self.times[..self.time_count]);
                self.shown_bpm = 0.0;
                self.change_votes = 0;
            }
        }

        let estimate = fit_bpm(&ordered[..self.time_count]);
        if estimate > 0.0 {
            self.fast.store(estimate > Self::MAX_BPM, Ordering::Relaxed);
            // hysteresis: a steady clock with jitter shows one steady tempo; the period for the position follows the
            // estimate directly
            if self.shown_bpm <= 0.0 || (estimate - self.shown_bpm).abs() > Self::HYSTERESIS {
                self.shown_bpm = (estimate * 10.0).round() / 10.0;
            }
            store_f64(&self.tempo, self.shown_bpm.clamp(Self::MIN_BPM, Self::MAX_BPM));
            store_f64(&self.pulse_seconds, 60.0 / (estimate * 24.0));
        }

        if self.armed {
            self.armed = false;
            self.position_ticks = self.spp_ticks; // the first pulse after Start / Continue is at the song position
            self.is_running.store(true, Ordering::Relaxed);
        } else if self.running() {
            self.position_ticks += TICKS_PER_PULSE;
        }
        store_f64(&self.last_pulse_ticks, self.position_ticks);
        store_f64(&self.last_pulse, seconds);
    }
}

/// Tempo smoothing: a least-squares fit of the last pulse times, then hysteresis. Exposed for tests.
pub fn fit_bpm(t: &[f64]) -> f64 {
    let count = t.len();
    if count < 2 {
        return 0.0;
    }
    let mean_x = (count - 1) as f64 * 0.5;
    let mut mean_y = 0.0;
    for v in t {
        mean_y += v;
    }
    mean_y /= count as f64;
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    for (i, v) in t.iter().enumerate() {
        sxy += (i as f64 - mean_x) * (v - mean_y);
        sxx += (i as f64 - mean_x) * (i as f64 - mean_x);
    }
    let seconds_per_pulse = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    if seconds_per_pulse > 0.0 { 60.0 / (seconds_per_pulse * 24.0) } else { 0.0 }
}

/// FL's status text: "Receiving clock 120.0 BPM" / "No clock" (the UI translates the parts).
pub fn status_text(r: &Receiver, now: f64) -> String {
    if !r.receiving(now) || r.bpm() <= 0.0 {
        return "No clock".to_owned();
    }
    if r.too_fast() {
        return "Clock is too fast!".to_owned();
    }
    format!("Receiving clock {:.1} BPM{}", r.bpm(), if r.running() { ", playing" } else { "" })
}

/// What FL sends to an output with "Send all notes off" when the transport is set to a new position: CC 123 value 0
/// on the 16 channels, nothing else.
pub fn transport_notes_off(out: &mut [u8; 48]) {
    for ch in 0..16 {
        out[ch * 3] = (0xb0 + ch) as u8;
        out[ch * 3 + 1] = 123;
        out[ch * 3 + 2] = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs the generator over `blocks` blocks of `n` samples at `bpm`
    struct Run {
        sent: Vec<(i64, Message)>, // absolute sample, message
    }

    #[allow(clippy::too_many_arguments)]
    fn play(
        g: &mut Generator,
        run: &mut Run,
        ticks: &mut f64,
        sample: &mut i64,
        blocks: i32,
        n: i32,
        bpm: f64,
        rate: Option<f64>,
        playing: bool,
        jumped: bool,
    ) {
        let rate = rate.unwrap_or(48000.0);
        for b in 0..blocks {
            let block = Block {
                start_ticks: *ticks,
                ticks_per_sample: bpm * 960.0 / (60.0 * rate),
                sample_rate: rate,
                num_samples: n,
                playing,
                jumped: jumped && b == 0,
            };
            let mut out = BlockMessages::default();
            g.process(&block, *ticks / (block.ticks_per_sample * rate), &mut out);
            for m in &out.items[..out.count] {
                run.sent.push((*sample + m.sample as i64, *m));
            }
            if playing {
                *ticks += n as f64 * block.ticks_per_sample;
            }
            *sample += n as i64;
        }
    }

    fn count_status(r: &Run, status: u8) -> i32 {
        r.sent.iter().filter(|m| m.1.bytes[0] == status).count() as i32
    }

    #[test]
    fn clock_pulses_land_on_their_samples() {
        let mut g = Generator::default();
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 0.0;
        let mut sample = 0;
        // 120 BPM at 48 kHz: a pulse every 1000 samples; blocks of 333 split pulses everywhere
        play(&mut g, &mut run, &mut ticks, &mut sample, 300, 333, 120.0, None, true, false);
        assert!(!run.sent.is_empty() && run.sent[0].1.bytes[0] == 0xfa && run.sent[0].0 == 0);
        let pulses: Vec<i64> = run.sent.iter().filter(|m| m.1.bytes[0] == 0xf8).map(|m| m.0).collect();
        assert_eq!(pulses.len(), 100);
        for (i, p) in pulses.iter().enumerate() {
            assert_eq!(*p, i as i64 * 1000);
        }
        play(&mut g, &mut run, &mut ticks, &mut sample, 10, 333, 120.0, None, false, false);
        assert_eq!(count_status(&run, 0xfc), 1);
        assert_eq!(run.sent.last().unwrap().1.bytes[0], 0xfc);
    }

    #[test]
    fn clock_follows_tempo_changes() {
        let mut g = Generator::default();
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 0.0;
        let mut sample = 0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 48, 1000, 120.0, None, true, false);
        let before = count_status(&run, 0xf8);
        play(&mut g, &mut run, &mut ticks, &mut sample, 48, 1000, 60.0, None, true, false);
        assert_eq!(before, 48);
        assert_eq!(count_status(&run, 0xf8), 72);
        let pulses: Vec<i64> = run.sent.iter().filter(|m| m.1.bytes[0] == 0xf8).map(|m| m.0).collect();
        assert_eq!(pulses[48], 48000);
        assert_eq!(pulses[49], 50000);
        assert_eq!(*pulses.last().unwrap(), 94000);
    }

    #[test]
    fn spp_and_continue_on_start_elsewhere_and_jumps() {
        assert_eq!(spp_for(0.0), 0);
        assert_eq!(spp_for(240.0), 1);
        assert_eq!(spp_for(241.0), 2);
        assert_eq!(spp_for(3840.0), 16);
        let mut g = Generator::default();
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 3840.0 + 100.0; // bar 2 + a bit: SPP 17 (the next 16th), first pulse at tick 4080
        let mut sample = 0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 4, 1000, 120.0, None, true, false);
        assert_eq!(run.sent[0].1.bytes[0], 0xf2);
        assert_eq!(run.sent[0].1.bytes[1], 17);
        assert_eq!(run.sent[0].1.bytes[2], 0);
        assert_eq!(run.sent[1].1.bytes[0], 0xfb);
        assert_eq!(run.sent[2].1.bytes[0], 0xf8);
        // 140 ticks to the pulse at 1 tick / 25 samples
        assert_eq!(run.sent[2].0, 3500);
        // a jump while playing (the loop goes back to 0): Stop, Start, pulse at once
        run.sent.clear();
        ticks = 0.0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 1, 1000, 120.0, None, true, true);
        assert!(run.sent.len() >= 3);
        assert_eq!(run.sent[0].1.bytes[0], 0xfc);
        assert_eq!(run.sent[1].1.bytes[0], 0xfa);
        assert_eq!(run.sent[2].1.bytes[0], 0xf8);
        // a big SPP: 14 bits, LSB first
        run.sent.clear();
        ticks = 240.0 * 1000.0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 1, 10, 120.0, None, true, true);
        assert_eq!(run.sent[1].1.bytes[0], 0xf2);
        assert_eq!(run.sent[1].1.bytes[1], (1000 & 0x7f) as u8);
        assert_eq!(run.sent[1].1.bytes[2], (1000 >> 7) as u8);
    }

    #[test]
    fn loop_wrap_detected_without_a_flag() {
        let mut g = Generator::default();
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 0.0;
        let mut sample = 0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 4, 1000, 120.0, None, true, false);
        ticks = 0.0; // wrap to 0
        play(&mut g, &mut run, &mut ticks, &mut sample, 2, 1000, 120.0, None, true, false);
        assert_eq!(count_status(&run, 0xfa), 2);
        assert_eq!(count_status(&run, 0xfc), 1);
        let pulses: Vec<i64> = run.sent.iter().filter(|m| m.1.bytes[0] == 0xf8).map(|m| m.0).collect();
        assert_eq!(pulses.len(), 6);
        assert_eq!(pulses[4], 4000);
        assert_eq!(pulses[5], 5000);
        // a wrap to bar 2: SPP 16 + Continue
        ticks = 3840.0;
        run.sent.clear();
        play(&mut g, &mut run, &mut ticks, &mut sample, 1, 1000, 120.0, None, true, false);
        assert!(run.sent.len() >= 4);
        assert_eq!(run.sent[0].1.bytes[0], 0xfc);
        assert_eq!(run.sent[1].1.bytes[0], 0xf2);
        assert_eq!(run.sent[1].1.bytes[1], 16);
        assert_eq!(run.sent[2].1.bytes[0], 0xfb);
        assert_eq!(run.sent[3].1.bytes[0], 0xf8);
        assert_eq!(run.sent[3].0, sample - 1000);
    }

    #[test]
    fn mtc_timecode_labels_drop_frame() {
        let df = mtc_rate(SyncType::Mtc2997Drop);
        assert!(df.code == 2 && df.drop && df.nominal == 30);
        assert_eq!(frame_to_timecode(1799, &df), Timecode { hours: 0, minutes: 0, seconds: 59, frames: 29 });
        assert_eq!(frame_to_timecode(1800, &df), Timecode { hours: 0, minutes: 1, seconds: 0, frames: 2 });
        assert_eq!(frame_to_timecode(17982, &df), Timecode { hours: 0, minutes: 10, seconds: 0, frames: 0 });
        assert_eq!(frame_to_timecode(17981, &df), Timecode { hours: 0, minutes: 9, seconds: 59, frames: 29 });
        assert_eq!(frame_to_timecode(107892, &df), Timecode { hours: 1, minutes: 0, seconds: 0, frames: 0 });
        for f in [0i64, 1, 2, 1799, 1800, 1801, 3597, 3598, 17981, 17982, 17983, 107891, 107892, 500000] {
            assert_eq!(timecode_to_frame(&frame_to_timecode(f, &df), &df), f);
        }
        let nd = mtc_rate(SyncType::Mtc2997);
        assert!(nd.code == 3 && !nd.drop);
        assert_eq!(frame_to_timecode(1800, &nd), Timecode { hours: 0, minutes: 1, seconds: 0, frames: 0 });
        let f24 = mtc_rate(SyncType::Mtc24);
        let f25 = mtc_rate(SyncType::Mtc25);
        let f30 = mtc_rate(SyncType::Mtc30);
        let d30 = mtc_rate(SyncType::Mtc30Drop);
        assert!(f24.code == 0 && f25.code == 1 && f30.code == 3 && d30.code == 2 && d30.fps == 30.0);
        assert_eq!(frame_to_timecode(24 * 3661 + 5, &f24), Timecode { hours: 1, minutes: 1, seconds: 1, frames: 5 });
        assert_eq!(frame_to_timecode(25 * 59 + 24, &f25), Timecode { hours: 0, minutes: 0, seconds: 59, frames: 24 });
    }

    #[test]
    fn mtc_quarter_frames_and_full_frame() {
        let tc = Timecode { hours: 1, minutes: 23, seconds: 45, frames: 12 };
        let expect = [0x0c, 0x10, 0x2d, 0x32, 0x47, 0x51, 0x61, 0x72];
        for p in 0..8 {
            assert_eq!(quarter_frame_data(&tc, p, 1), expect[p as usize]);
        }
        let mut ff = [0u8; 10];
        full_frame(&tc, 1, &mut ff);
        assert_eq!(ff, [0xf0, 0x7f, 0x7f, 0x01, 0x01, 0x21, 23, 45, 12, 0xf7]);

        for t in 1..SYNC_TYPE_COUNT {
            let ty = ALL_SYNC_TYPES[t];
            let rate = mtc_rate(ty);
            let mut g = Generator::default();
            g.set_type(ty);
            let mut run = Run { sent: Vec::new() };
            let mut ticks = 0.0;
            let mut sample = 0;
            play(&mut g, &mut run, &mut ticks, &mut sample, 100, 480, 120.0, None, true, false);
            assert_eq!(run.sent[0].1.size, 10);
            assert_eq!(run.sent[0].1.bytes[5], (rate.code << 5) as u8);
            let qf: Vec<(i64, u8)> = run.sent.iter().filter(|m| m.1.bytes[0] == 0xf1).map(|m| (m.0, m.1.bytes[1])).collect();
            let expected = (rate.fps * 4.0 - 1.0e-9).ceil() as usize;
            assert_eq!(qf.len(), expected);
            for (i, (at, data)) in qf.iter().enumerate() {
                assert_eq!((data >> 4) as usize, i % 8);
                assert!((*at - (i as f64 * 48000.0 / (rate.fps * 4.0)).round() as i64).abs() <= 1);
            }
            assert_eq!(qf[8].1 & 0x0f, 2);
            assert_eq!(qf[9].1 & 0x0f, 0);
            assert_eq!((qf[7].1 & 0x06) >> 1, rate.code as u8);
        }

        // a locate at 10 s (25 fps): a full frame 00:00:10:00, then quarter frames from frame 250
        let mut g = Generator::default();
        g.set_type(SyncType::Mtc25);
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 10.0 * 2.0 * 960.0;
        let mut sample = 0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 10, 480, 120.0, None, true, false);
        assert_eq!(run.sent[0].1.size, 10);
        assert_eq!(run.sent[0].1.bytes[7], 10);
        assert_eq!(run.sent[0].1.bytes[8], 0);
        assert_eq!(run.sent[1].1.bytes[0], 0xf1);
        assert_eq!(run.sent[1].0, 0);
        assert_eq!(run.sent[1].1.bytes[1], (250 % 25) as u8);
        assert_eq!(run.sent[3].1.bytes[1], 0x20 | 10);
    }

    // a deterministic ±1 ms jitter (the C++ uses mt19937 + uniform_real_distribution)
    struct Jitter(u64);
    impl Jitter {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let u = ((self.0 >> 11) as f64) / ((1u64 << 53) as f64);
            -0.001 + 0.002 * u
        }
    }

    #[test]
    fn receiver_tempo_from_jittery_clock() {
        let mut random = Jitter(165);
        for bpm in [60.0, 98.5, 120.0, 174.0, 240.0] {
            let mut r = Receiver::new();
            let period = 60.0 / (bpm * 24.0);
            let mut shown = 0.0;
            let mut max_swing: f64 = 0.0;
            for i in 0..24 * 16 {
                r.feed(&[0xf8], 10.0 + i as f64 * period + random.next());
                if i >= 24 * 4 {
                    if shown > 0.0 {
                        max_swing = max_swing.max((r.bpm() - shown).abs());
                    }
                    shown = r.bpm();
                }
            }
            assert!((r.bpm() - bpm).abs() < 0.15 * bpm / 120.0 + 0.1, "{bpm}: {}", r.bpm());
            assert!(max_swing < 0.3, "{bpm}: {max_swing}");
            assert!(r.receiving(10.0 + 24.0 * 16.0 * period) && !r.receiving(20.0 + 24.0 * 16.0 * period));
        }
        // a tempo change is followed within a beat
        let mut r = Receiver::new();
        let mut t = 0.0;
        for _ in 0..96 {
            r.feed(&[0xf8], t);
            t += 60.0 / (120.0 * 24.0);
        }
        for _ in 0..24 {
            r.feed(&[0xf8], t);
            t += 60.0 / (90.0 * 24.0);
        }
        assert!((r.bpm() - 90.0).abs() < 0.2, "{}", r.bpm());
        // one late message does not restart the fit
        let mut q = Receiver::new();
        t = 0.0;
        for i in 0..96 {
            q.feed(&[0xf8], t + if i == 60 { 0.008 } else { 0.0 });
            t += 60.0 / (120.0 * 24.0);
        }
        assert!((q.bpm() - 120.0).abs() < 0.3, "{}", q.bpm());
        // a clock too fast for a tempo
        let mut f = Receiver::new();
        for i in 0..48 {
            f.feed(&[0xf8], i as f64 * 0.0001);
        }
        assert!(f.too_fast() && status_text(&f, 0.0047).contains("too fast"));
        assert_eq!(status_text(&Receiver::new(), 0.0), "No clock");
    }

    #[test]
    fn receiver_transport_commands_and_position() {
        let mut r = Receiver::new();
        let period = 60.0 / (120.0 * 24.0);
        // a clock while stopped: the tempo is known, the song does not move
        for i in 0..30 {
            r.feed(&[0xf8], i as f64 * period);
        }
        assert!(!r.running() && (r.bpm() - 120.0).abs() < 0.05 && r.pop_command().is_none());
        assert!(r.feed(&[0xfa], 30.0 * period - 0.001));
        let (c, ticks) = r.pop_command().unwrap();
        assert!(c == Command::Start && ticks == 0.0);
        assert!(!r.running()); // starts on the next pulse
        r.feed(&[0xf8], 30.0 * period);
        assert!(r.running() && r.ticks_at(30.0 * period) == 0.0);
        assert!((r.ticks_at(30.0 * period + period / 2.0) - 20.0).abs() < 1.0e-6);
        assert!((r.ticks_at(30.0 * period + 3.0 * period) - 120.0).abs() < 1.0e-6);
        assert!((r.ticks_at(30.0 * period + 5.0) - 40.0 * 0.1 / period).abs() < 1.0e-6);
        for i in 31..30 + 49 {
            r.feed(&[0xf8], i as f64 * period);
        }
        assert!((r.ticks_at(78.0 * period) - 48.0 * 40.0).abs() < 1.0e-6);
        r.feed(&[0xfc], 79.0 * period);
        let (c, _) = r.pop_command().unwrap();
        assert!(c == Command::Stop && !r.running());
        // SPP then Continue: playback resumes at bar 10 on the next pulse
        assert!(r.feed(&[0xf2, 0x10, 0x01], 80.0 * period));
        let (c, ticks) = r.pop_command().unwrap();
        assert!(c == Command::Locate && ticks == 144.0 * 240.0);
        r.feed(&[0xfb], 81.0 * period);
        let (c, ticks) = r.pop_command().unwrap();
        assert!(c == Command::Resume && ticks == 144.0 * 240.0);
        r.feed(&[0xf8], 82.0 * period);
        r.feed(&[0xf8], 83.0 * period);
        assert!(r.running() && r.ticks_at(83.0 * period) == 144.0 * 240.0 + 40.0);
        // other messages are not sync
        assert!(!r.feed(&[0x90, 60, 100], 0.0));
    }

    #[test]
    fn generator_feeds_receiver_loopback() {
        let mut g = Generator::default();
        let mut r = Receiver::new();
        let mut run = Run { sent: Vec::new() };
        let mut ticks = 0.0;
        let mut sample = 0;
        play(&mut g, &mut run, &mut ticks, &mut sample, 200, 256, 133.0, Some(44100.0), true, false);
        for (at, m) in &run.sent {
            r.feed(&m.bytes[..m.size as usize], *at as f64 / 44100.0);
        }
        assert!((r.bpm() - 133.0).abs() < 0.05);
        assert!(r.running());
        let now = sample as f64 / 44100.0;
        assert!((r.ticks_at(now) - ticks).abs() <= 40.0);
        assert_eq!(r.pop_command().unwrap().0, Command::Start);
    }

    #[test]
    fn settings_round_trip() {
        assert_eq!(sync_type_from_key("bogus"), SyncType::MidiClock);
        for (i, t) in ALL_SYNC_TYPES.into_iter().enumerate() {
            assert_eq!(sync_type_from_key(sync_type_key(t)), ALL_SYNC_TYPES[i]);
        }
    }

    #[test]
    fn notes_off_is_cc123_on_every_channel() {
        let mut out = [0u8; 48];
        transport_notes_off(&mut out);
        for ch in 0..16 {
            assert_eq!(out[ch * 3], 0xb0 + ch as u8);
            assert_eq!(out[ch * 3 + 1], 123);
            assert_eq!(out[ch * 3 + 2], 0);
        }
    }
}
