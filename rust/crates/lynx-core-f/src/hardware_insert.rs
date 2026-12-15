//! Port of `src/core/HardwareInsert.h`: the parameter indices, the dB / channel /
//! round-trip encodings, `paramText`, the measured-for setup kept in the slot's state,
//! the song walk that finds every hardware insert (mixer slots and Patchers, nested ones
//! too), and the `HardwareInsertFx` effect itself ([`HardwareInsertFx`]: the dry delay
//! line, the send into the device-output buses, the return from the device inputs, and
//! the latency ping).
//!
//! The effect's block IO arrives with each `process` call (the C++ stores raw pointers
//! through `setHardwareIo`, handed in by the renderer before every block; safe Rust
//! passes the same `LiveInput` / `HardwareOutput` views from `lynx-dsp` per block
//! instead). Driving it from the live renderer stays engine-side. The ping it needs is
//! `core/TakeRecording.h`'s `LatencyPing`, ported privately below: its canonical home
//! (`lynx-engine`'s `take_recording`) is downstream of this crate, so it cannot be a
//! dependency here.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::mixer::{EffectKind, EffectSlot, PatcherDoc};
use lynx_core::song::project::OutputMode;
use lynx_core::song::song::Song;
use lynx_dsp::effects::{HardwareOutput, LiveInput};

use crate::hardware_output::output_channels_of;

/// Parameter indices (`HardwareInsert.h` `enum Param`).
pub const SEND: usize = 0; // send gain, ±24 dB (0.5 = 0 dB)
pub const RETURN_GAIN: usize = 1; // return gain, ±24 dB
pub const DRY_WET: usize = 2; // 0 = dry only, 1 = return only (default: 1, a plain insert)
pub const INVERT: usize = 3; // return phase invert (0 / 1)
pub const OUTPUT: usize = 4; // device output channel: (channel + 1) / 128, 0 = none
pub const OUTPUT_MONO: usize = 5; // 0 = stereo pair, 1 = mono (L+R)/2 on one channel
pub const INPUT: usize = 6; // device input channel: (channel + 1) / 128, 0 = none
pub const INPUT_STEREO: usize = 7; // 1 = stereo pair, 0 = one channel (to both sides)
pub const ROUND_TRIP: usize = 8; // samples / 65536 (set by the ping, editable)
pub const PING: usize = 9; // momentary: any change of the value starts a ping
pub const COUNT: usize = 10;

pub const MAX_CHANNEL: i32 = 126;
pub const MAX_ROUND_TRIP: i32 = 65535;

/// Meter outputs (`controlOutput` indices).
pub const SEND_PEAK: usize = 2; // the "iometer" display's pair (send, return)
pub const RETURN_PEAK: usize = 3;
pub const PING_STATE: usize = 4; // 0 idle, 0.25 running, 0.5 done ok; failed: 0.625 no signal, 0.75 clicks missing, 0.875 unstable
pub const PING_SAMPLES: usize = 5; // last ping result / 65536
pub const PING_SERIAL: usize = 6; // finished pings / 1024 (the editor applies a new result once)
pub const STATUS: usize = 7; // flags / 16: 1 offline, 2 output channel not open, 4 input channel not open

fn at(params: &[f32], index: usize) -> f32 {
    params.get(index).copied().unwrap_or(0.0)
}

/// C++ `lround`: round half away from zero (Rust's `f32::round` is exactly that).
fn lround(v: f32) -> i32 {
    v.round() as i32
}

pub fn db_of(v: f32) -> f32 {
    -24.0 + 48.0 * v.clamp(0.0, 1.0)
}

pub fn gain_of(v: f32) -> f32 {
    10.0f32.powf(db_of(v) / 20.0)
}

pub fn db_value(db: f32) -> f32 {
    ((db + 24.0) / 48.0).clamp(0.0, 1.0)
}

pub fn channel_of(v: f32) -> i32 {
    lround(v * 128.0).clamp(0, MAX_CHANNEL + 1) - 1
}

pub fn channel_value(channel: i32) -> f32 {
    if channel < 0 {
        0.0
    } else {
        (channel.min(MAX_CHANNEL) + 1) as f32 / 128.0
    }
}

pub fn round_trip_of(v: f32) -> i32 {
    lround(v * 65536.0).clamp(0, MAX_ROUND_TRIP)
}

pub fn round_trip_value(samples: i32) -> f32 {
    samples.clamp(0, MAX_ROUND_TRIP) as f32 / 65536.0
}

/// Routed both ways (an output and an input chosen).
pub fn is_routed(params: &[f32]) -> bool {
    channel_of(at(params, OUTPUT)) >= 0 && channel_of(at(params, INPUT)) >= 0
}

/// The latency the effect reports before its first block: the slot's encoded round trip
/// (`HardwareInsertFx`'s constructor seeds it from the initial params).
pub fn latency_of(params: &[f32]) -> i32 {
    round_trip_of(at(params, ROUND_TRIP))
}

const SETUP_PREFIX: &[u8] = b"setup=";

/// The device setup its round trip was measured for, kept in the slot's state (empty:
/// not known, e.g. a 0.1.19 project). Another setup has another round trip.
pub fn measured_setup(slot: &EffectSlot) -> String {
    let state = slot.state.as_slice();
    match state.strip_prefix(SETUP_PREFIX) {
        Some(rest) => String::from_utf8_lossy(rest).into_owned(),
        None => String::new(),
    }
}

pub fn set_measured_setup(slot: &mut EffectSlot, key: &str) {
    let mut text = Vec::with_capacity(SETUP_PREFIX.len() + key.len());
    text.extend_from_slice(SETUP_PREFIX);
    text.extend_from_slice(key.as_bytes());
    slot.state = CowVector::from_vec(text);
}

pub fn output_mode_of(params: &[f32]) -> OutputMode {
    if at(params, OUTPUT_MONO) >= 0.5 {
        OutputMode::MonoSum
    } else {
        OutputMode::Stereo
    }
}

/// `paramText`: the editor's text for one parameter value (the ping param, and any
/// index outside `0..COUNT`, has no text).
pub fn param_text(param: i32, v: f32) -> String {
    match param {
        x if x == SEND as i32 || x == RETURN_GAIN as i32 => format!("{:+.1} dB", db_of(v)),
        x if x == DRY_WET as i32 => format!("{}%", lround(v * 100.0)),
        x if x == INVERT as i32 => {
            if v >= 0.5 {
                "Inverted".to_string()
            } else {
                "Normal".to_string()
            }
        }
        x if x == OUTPUT as i32 || x == INPUT as i32 => {
            let c = channel_of(v);
            if c >= 0 {
                format!("{} {}", if x == OUTPUT as i32 { "Out" } else { "In" }, c + 1)
            } else {
                "None".to_string()
            }
        }
        x if x == OUTPUT_MONO as i32 => {
            if v >= 0.5 {
                "Mono".to_string()
            } else {
                "Stereo".to_string()
            }
        }
        x if x == INPUT_STEREO as i32 => {
            if v >= 0.5 {
                "Stereo".to_string()
            } else {
                "Mono".to_string()
            }
        }
        x if x == ROUND_TRIP as i32 => format!("{} smp", round_trip_of(v)),
        _ => String::new(),
    }
}

/// Every hardware insert slot of a Patcher doc: effect nodes directly, and those inside
/// nested Patchers (a Patcher effect node, or a generator node whose channel is a
/// Patcher instrument — which carries no slot of its own, so `active` passes through).
pub fn for_each_hardware_insert_in_doc(doc: &PatcherDoc, active: bool, f: &mut dyn FnMut(&EffectSlot, bool)) {
    for n in doc.nodes.iter() {
        if n.generator {
            if n.channel.instrument == InstrumentKind::Patcher {
                for_each_hardware_insert_in_doc(&n.channel.patcher, active, f);
            }
            continue;
        }
        if n.effect.kind == EffectKind::HardwareInsert {
            f(&n.effect, active && n.effect.enabled);
        } else if n.effect.kind == EffectKind::Patcher {
            for_each_hardware_insert_in_doc(&n.effect.patcher, active && n.effect.enabled, f);
        }
    }
}

/// Every hardware insert slot of the song: the mixer's (on = the slot enabled and the
/// insert's effects switch on), and those inside Channel Rack Patcher instruments.
pub fn for_each_hardware_insert(song: &Song, f: &mut dyn FnMut(&EffectSlot, bool)) {
    for t in song.mixer.iter() {
        for fx in t.effects.iter() {
            let on = fx.enabled && t.effects_on;
            if fx.kind == EffectKind::HardwareInsert {
                f(fx, on);
            } else if fx.kind == EffectKind::Patcher {
                for_each_hardware_insert_in_doc(&fx.patcher, on, f);
            }
        }
    }
    for c in song.channels.iter() {
        if c.instrument == InstrumentKind::Patcher {
            for_each_hardware_insert_in_doc(&c.patcher, true, f);
        }
    }
}

/// The song's hardware inserts that are on.
pub fn count_active(song: &Song) -> i32 {
    let mut n = 0;
    for_each_hardware_insert(song, &mut |_, active| {
        n += if active { 1 } else { 0 };
    });
    n
}

/// Whether any hardware insert (on or off — the C++ walk ignores `active` here)
/// returns from a device input.
pub fn returns_from_input(song: &Song) -> bool {
    let mut any = false;
    for_each_hardware_insert(song, &mut |fx, _| {
        any = any || channel_of(at(&fx.params, INPUT)) >= 0;
    });
    any
}

// --- the latency ping (`core/TakeRecording.h` `LatencyPing`) ----------------------------------
//
// Writes a click every `period` samples on the outputs and finds it again on one input.
// The C++ `process` adds the click into an array of output pointers; here the click goes
// to a sink `(sample index, value)` instead, because the two device buses of one
// `HardwareOutput` cannot be borrowed at once in safe Rust (the sink writes them one
// after the other, which is all the click addition needs). Everything else — the noise
// floor of the first period, the per-click windows, the median result — is the C++ law.

const CLICK_SHAPE: [f32; 5] = [0.25, 0.75, 1.0, 0.75, 0.25]; // its peak (index 2) is the click's time
const CLICK_PEAK: i64 = 2;
const MAX_CLICKS: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
struct PingResult {
    ok: bool,
    samples: i32, // median round trip
    spread: i32,  // max - min of the clicks found
    found: i32,
    sent: i32,
    peak: f32, // level the clicks came back at (0..1)
    noise: f32, // input level between clicks
    problem: String,
}

struct LatencyPing {
    running: AtomicBool,
    clicks: i32,
    period: i32,
    level: f32,
    position: i64,
    sent: i32,
    last_click: i64, // output sample of the click being listened for
    best: f32,
    best_at: i64,
    delays: [i32; MAX_CLICKS],
    peaks: [f32; MAX_CLICKS],
    found: i32,
    noise_sum: f64,
    noise_count: i64,
}

impl Default for LatencyPing {
    fn default() -> Self {
        Self {
            running: AtomicBool::new(false),
            clicks: 8,
            period: 12000,
            level: 0.5,
            position: 0,
            sent: 0,
            last_click: -1,
            best: 0.0,
            best_at: -1,
            delays: [0; MAX_CLICKS],
            peaks: [0.0; MAX_CLICKS],
            found: 0,
            noise_sum: 0.0,
            noise_count: 0,
        }
    }
}

impl LatencyPing {
    /// `clicks` clicks, one every `period` samples (the first after one period), at `level`.
    fn start(&mut self, num_clicks: i32, click_period: i32, click_level: f32) {
        self.running.store(false, Ordering::Relaxed);
        self.clicks = num_clicks.clamp(1, MAX_CLICKS as i32);
        self.period = click_period.max(256);
        self.level = click_level.clamp(0.01, 1.0);
        self.position = 0;
        self.sent = 0;
        self.last_click = -1;
        self.best = 0.0;
        self.best_at = -1;
        self.found = 0;
        self.noise_sum = 0.0;
        self.noise_count = 0;
        self.running.store(true, Ordering::Release);
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Audio thread: `input` = the input listened to (may be missing), the click is
    /// handed to `sink` (sample index within the block, click value) as it is written.
    fn process(&mut self, input: Option<&[f32]>, n: usize, sink: &mut dyn FnMut(usize, f32)) {
        if !self.is_running() {
            return;
        }
        for i in 0..n {
            let at = self.position + i as i64;
            let x = input.and_then(|d| d.get(i)).copied().unwrap_or(0.0).abs();

            // the first period: the input's noise floor
            if at < self.period as i64 {
                self.noise_sum += x as f64 * x as f64;
                self.noise_count += 1;
            }

            // listening for the last click: its loudest sample
            if self.last_click >= 0 && x > self.best {
                self.best = x;
                self.best_at = at;
            }

            if at > 0 && at % self.period as i64 == 0 {
                // the window of the previous click closes
                if self.last_click >= 0 {
                    let noise = if self.noise_count > 0 {
                        (self.noise_sum / self.noise_count as f64).sqrt() as f32
                    } else {
                        0.0
                    };
                    if self.best > 0.002f32.max(8.0 * noise) && (self.found as usize) < MAX_CLICKS {
                        self.delays[self.found as usize] = (self.best_at - (self.last_click + CLICK_PEAK)) as i32;
                        self.peaks[self.found as usize] = self.best;
                        self.found += 1;
                    }
                    self.last_click = -1;
                    self.best = 0.0;
                    self.best_at = -1;
                }
                if self.sent < self.clicks {
                    self.last_click = at;
                    self.sent += 1;
                } else {
                    self.running.store(false, Ordering::Release);
                    self.position = at;
                    return;
                }
            }

            // the click itself (it may continue into the next block)
            if self.last_click >= 0 && at - self.last_click < CLICK_SHAPE.len() as i64 {
                sink(i, self.level * CLICK_SHAPE[(at - self.last_click) as usize]);
            }
        }
        self.position += n as i64;
    }

    /// After `is_running()` turned false.
    fn result(&self) -> PingResult {
        let mut r = PingResult {
            sent: self.sent,
            found: self.found,
            noise: if self.noise_count > 0 { (self.noise_sum / self.noise_count as f64).sqrt() as f32 } else { 0.0 },
            ..Default::default()
        };
        if self.found == 0 {
            r.problem = "no signal".to_string();
            return r;
        }
        let mut d: Vec<i32> = self.delays[..self.found as usize].to_vec();
        d.sort_unstable();
        r.samples = d[d.len() / 2];
        r.spread = d[d.len() - 1] - d[0];
        let mut pk: Vec<f32> = self.peaks[..self.found as usize].to_vec();
        pk.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        r.peak = pk[pk.len() / 2];
        if self.found < (3.max(self.sent * 3 / 4)) {
            r.problem = "clicks missing".to_string();
        } else if r.spread > 4 {
            r.problem = "unstable".to_string();
        } else if r.samples < 0 {
            r.problem = "no signal".to_string();
        }
        r.ok = r.problem.is_empty();
        r
    }
}

// --- the effect (`HardwareInsert.h` `HardwareInsertFx`) ---------------------------------------

/// One block's device IO, as the renderer hands it in (the C++ `setHardwareIo`): the
/// device's input of this piece, the output buses, and where this chunk starts within
/// the callback piece.
pub type HardwareIo<'a> = (&'a LiveInput<'a>, &'a mut HardwareOutput, usize);

/// The hardware-insert effect: sends the insert's signal at its place in the chain out
/// to chosen device outputs, reads it back from the chosen device inputs, delays its own
/// dry signal by the round trip so dry and return line up, and reports the round trip as
/// its latency. Offline (no device IO handed in) the dry signal passes at that latency.
pub struct HardwareInsertFx {
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    write: usize,
    sample_rate: f64,
    latency: AtomicI32, // read by the UI thread
    last_ping: f32,
    start_ping: bool,
    pinging: bool,
    serial: i32,
    pinger: LatencyPing,
    meters: [f32; 8],
}

impl HardwareInsertFx {
    /// Seeded from the slot's initial params (its round trip is the reported latency
    /// before the first block, and its ping value is the one a change is measured from).
    pub fn new(initial: Option<&[f32]>) -> Self {
        let mut fx = Self {
            dry_l: vec![0.0; MAX_ROUND_TRIP as usize + 1],
            dry_r: vec![0.0; MAX_ROUND_TRIP as usize + 1],
            write: 0,
            sample_rate: 48000.0,
            latency: AtomicI32::new(0),
            last_ping: -1.0,
            start_ping: false,
            pinging: false,
            serial: 0,
            pinger: LatencyPing::default(),
            meters: [0.0; 8],
        };
        if let Some(p) = initial {
            fx.latency.store(round_trip_of(at(p, ROUND_TRIP)), Ordering::Relaxed);
            fx.last_ping = at(p, PING);
        }
        fx
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sample_rate = if rate > 0.0 { rate } else { 48000.0 };
        self.reset();
    }

    pub fn reset(&mut self) {
        self.dry_l.fill(0.0);
        self.dry_r.fill(0.0);
        self.write = 0;
    }

    /// The round trip this block reports (PDC delays every other path by as much).
    pub fn latency_samples(&self) -> i32 {
        self.latency.load(Ordering::Relaxed)
    }

    pub fn control_output(&self, o: i32) -> f32 {
        if o >= 0 && (o as usize) < self.meters.len() {
            self.meters[o as usize]
        } else {
            0.0
        }
    }

    /// One block in place (`left`/`right` are the block, of the same length). `io` is
    /// the device IO the renderer hands in for this block (None on an export).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], params: &[f32], mut io: Option<HardwareIo<'_>>) {
        let n = left.len().min(right.len());
        let delay = round_trip_of(at(params, ROUND_TRIP));
        self.latency.store(delay, Ordering::Relaxed);

        // the ping button (a momentary value: any change)
        let ping_value = at(params, PING);
        if ping_value != self.last_ping {
            if self.last_ping >= 0.0 {
                self.start_ping = true;
            }
            self.last_ping = ping_value;
        }

        let out_channel = channel_of(at(params, OUTPUT));
        let mode = output_mode_of(params);
        let in_channel = channel_of(at(params, INPUT));
        let in_stereo = at(params, INPUT_STEREO) >= 0.5;

        // the caller hands the IO in per block (the C++ stores it through setHardwareIo)
        let (live_in, mut hw_out, io_offset) = match io {
            Some((input, output, offset)) => (Some(input), Some(output), offset),
            None => (None, None, 0usize),
        };
        let live = hw_out.as_ref().is_some_and(|hw| hw.active.load(Ordering::Relaxed));

        let channel_slice = |c: i32| -> Option<&[f32]> {
            live_in?.channel(c)?.get(io_offset..io_offset + n)
        };
        let ret_l = if live && in_channel >= 0 { channel_slice(in_channel) } else { None };
        let ret_r = if live && in_channel >= 0 {
            if in_stereo { channel_slice(in_channel + 1) } else { ret_l }
        } else {
            None
        };

        let (first, count) = output_channels_of(out_channel, mode);
        // fetching the bus marks its channel dirty, exactly as the C++ pointer fetch does
        let bus_a_ok = live
            && count > 0
            && hw_out.as_mut().is_some_and(|hw| (**hw).bus(first, io_offset, n).is_some());
        let io_ok = bus_a_ok && ret_l.is_some() && ret_r.is_some();

        let mut flags = 0i32;
        if !live {
            flags |= 1;
        } else {
            if !bus_a_ok && out_channel >= 0 {
                flags |= 2;
            }
            if (ret_l.is_none() || ret_r.is_none()) && in_channel >= 0 {
                flags |= 4;
            }
        }

        // the ping: only its clicks go out on the send (the signal is held back
        // meanwhile), listened for on the return
        if self.start_ping && live && bus_a_ok && ret_l.is_some() {
            self.pinger.start(8, ((self.sample_rate / 4.0) as i32).max(4096), 0.5);
            self.pinging = true;
            self.start_ping = false;
            self.meters[PING_STATE] = 0.25;
        } else if self.start_ping && !live {
            self.start_ping = false; // (pressed during an export / without a device: nothing to measure)
        }

        let send_gain = gain_of(at(params, SEND));
        let mut ret_gain = gain_of(at(params, RETURN_GAIN));
        if at(params, INVERT) >= 0.5 {
            ret_gain = -ret_gain;
        }
        let wet = at(params, DRY_WET).clamp(0.0, 1.0);

        // the send (before this block's output replaces the buffers)
        let mut send_peak_now = 0.0f32;
        if self.pinging {
            let mut hw = hw_out;
            let mut sink = |i: usize, v: f32| {
                if let Some(hw) = hw.as_mut() {
                    if let Some(b) = (**hw).bus(first, io_offset + i, 1) {
                        b[0] += v;
                    }
                    if count > 1 {
                        if let Some(b) = (**hw).bus(first + 1, io_offset + i, 1) {
                            b[0] += v;
                        }
                    }
                }
            };
            self.pinger.process(ret_l, n, &mut sink);
            drop(sink);
            if !self.pinger.is_running() {
                self.pinging = false;
                let r = self.pinger.result();
                self.meters[PING_STATE] = if r.ok {
                    0.5
                } else if r.problem == "no signal" {
                    0.625
                } else if r.problem == "clicks missing" {
                    0.75
                } else {
                    0.875
                };
                self.meters[PING_SAMPLES] = round_trip_value(r.samples);
                self.serial += 1;
                self.meters[PING_SERIAL] = (self.serial % 1024) as f32 / 1024.0;
            }
        } else if bus_a_ok {
            for i in 0..n {
                send_peak_now = send_peak_now.max(left[i].abs()).max(right[i].abs());
            }
            // The two buses are written one after the other (the C++ holds both
            // pointers); the law per channel is `addToOutput`'s (or its send-gain
            // form, which scales into the bus without touching the chain's buffers).
            let scaled = send_gain != 1.0;
            if let Some(hw) = hw_out.as_mut() {
                let hw = &mut **hw;
                if let Some(b) = hw.bus(first, io_offset, n) {
                    for i in 0..n {
                        b[i] += match (mode, scaled) {
                            (OutputMode::Stereo, true) => left[i] * send_gain,
                            (OutputMode::Stereo, false) => left[i],
                            (OutputMode::MonoLeft, false) => left[i],
                            (OutputMode::MonoRight, false) => right[i],
                            _ => 0.5 * (left[i] + right[i]) * if scaled { send_gain } else { 1.0 },
                        };
                    }
                }
                if mode == OutputMode::Stereo && count > 1 {
                    if let Some(b) = hw.bus(first + 1, io_offset, n) {
                        for i in 0..n {
                            b[i] += if scaled { right[i] * send_gain } else { right[i] };
                        }
                    }
                }
            }
            send_peak_now *= send_gain;
        }

        // dry delayed by the round trip; out = dry * (1 - wet) + return * wet
        let size = self.dry_l.len() as i32;
        let mut return_peak_now = 0.0f32;
        for i in 0..n {
            self.dry_l[self.write] = left[i];
            self.dry_r[self.write] = right[i];
            let mut read = self.write as i32 - delay;
            if read < 0 {
                read += size;
            }
            let (dl, dr) = (self.dry_l[read as usize], self.dry_r[read as usize]);
            self.write += 1;
            if self.write as i32 == size {
                self.write = 0;
            }

            if io_ok && !self.pinging {
                let rl = ret_l.unwrap()[i] * ret_gain;
                let rr = ret_r.unwrap()[i] * ret_gain;
                return_peak_now = return_peak_now.max(rl.abs()).max(rr.abs());
                left[i] = dl + (rl - dl) * wet;
                right[i] = dr + (rr - dr) * wet;
            } else if live && !self.pinging && out_channel >= 0 && in_channel >= 0 {
                // routed but a channel is not open: the return is silent (heard as a
                // drop, shown in the editor)
                left[i] = dl * (1.0 - wet);
                right[i] = dr * (1.0 - wet);
            } else {
                // offline (export), no routing chosen, or pinging: the dry signal at
                // the insert's latency
                left[i] = dl;
                right[i] = dr;
            }
        }

        // peak meters with a 300 ms fall: the editor reads them 30 times a second, a
        // short peak between two reads still shows
        let fall = (-(n as f64) / (0.3 * self.sample_rate)).exp() as f32;
        self.meters[SEND_PEAK] = send_peak_now.max(self.meters[SEND_PEAK] * fall);
        self.meters[RETURN_PEAK] = return_peak_now.max(self.meters[RETURN_PEAK] * fall);
        self.meters[STATUS] = flags as f32 / 16.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Rng;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::mixer::{EffectKind, PatchNode};
    use lynx_core::song::song::Song;

    fn fresh_slot() -> EffectSlot {
        lynx_core_d::fl_effects::make_effect_slot(EffectKind::HardwareInsert)
    }

    fn hw_slot() -> EffectSlot {
        let mut s = fresh_slot();
        s.params[ROUND_TRIP] = round_trip_value(777);
        s
    }

    // HwInsert164Tests.inc `hw164_params_and_defaults` (pure-logic half: the effect's
    // latency before the first block is `latency_of`; `makeEffect` itself is engine-side)
    #[test]
    fn hw164_params_and_defaults() {
        let slot = fresh_slot();
        assert_eq!(lynx_core_d::effectinfo::effect_info(EffectKind::HardwareInsert).params.len(), COUNT);
        assert_eq!(channel_of(slot.params[OUTPUT]), -1);
        assert_eq!(channel_of(slot.params[INPUT]), -1); // nothing routed at first
        assert!(db_of(slot.params[SEND]).abs() < 1e-6);
        assert!(db_of(slot.params[RETURN_GAIN]).abs() < 1e-6);
        for c in -1..=MAX_CHANNEL {
            assert_eq!(channel_of(channel_value(c)), c, "channel {c}");
        }
        for s in [0, 1, 64, 371, 4096, 65535] {
            assert_eq!(round_trip_of(round_trip_value(s)), s, "samples {s}");
        }
        // `formatEffectParam (hardwareInsert, ...)` goes through this same text
        assert_eq!(param_text(OUTPUT as i32, channel_value(2)), "Out 3");
        assert_eq!(param_text(SEND as i32, db_value(-6.0)), "-6.0 dB");
        assert_eq!(param_text(ROUND_TRIP as i32, round_trip_value(512)), "512 smp");
        assert_eq!(latency_of(&hw_slot().params), 777);

        let mut song = Song::make_default();
        assert_eq!(count_active(&song), 0);
        assert!(!returns_from_input(&song));
        song.mixer.edit()[1].effects.edit().push(hw_slot());
        assert_eq!(count_active(&song), 1);
        assert!(!returns_from_input(&song));
        song.mixer.edit()[1].effects.edit()[0].params[INPUT] = channel_value(0);
        assert!(returns_from_input(&song));
        song.mixer.edit()[1].effects.edit()[0].enabled = false;
        assert_eq!(count_active(&song), 0);
        // ...but the C++ `returnsFromInput` walk ignores `active`: a disabled insert
        // with an input still counts there
        assert!(returns_from_input(&song));
    }

    #[test]
    fn param_text_every_branch() {
        assert_eq!(param_text(SEND as i32, db_value(6.0)), "+6.0 dB");
        assert_eq!(param_text(RETURN_GAIN as i32, db_value(-24.0)), "-24.0 dB");
        assert_eq!(param_text(RETURN_GAIN as i32, db_value(24.0)), "+24.0 dB");
        assert_eq!(param_text(SEND as i32, 1.5), "+24.0 dB"); // clamped like dbOf
        assert_eq!(param_text(SEND as i32, -0.5), "-24.0 dB");
        assert_eq!(param_text(DRY_WET as i32, 0.0), "0%");
        assert_eq!(param_text(DRY_WET as i32, 1.0), "100%");
        assert_eq!(param_text(DRY_WET as i32, 0.5), "50%");
        assert_eq!(param_text(DRY_WET as i32, 0.125), "13%"); // lround: half away from zero
        assert_eq!(param_text(INVERT as i32, 0.5), "Inverted");
        assert_eq!(param_text(INVERT as i32, 0.49), "Normal");
        assert_eq!(param_text(OUTPUT as i32, channel_value(0)), "Out 1");
        assert_eq!(param_text(OUTPUT as i32, 0.0), "None");
        assert_eq!(param_text(INPUT as i32, channel_value(126)), "In 127");
        assert_eq!(param_text(INPUT as i32, 0.0), "None");
        assert_eq!(param_text(OUTPUT_MONO as i32, 0.5), "Mono");
        assert_eq!(param_text(OUTPUT_MONO as i32, 0.0), "Stereo");
        assert_eq!(param_text(INPUT_STEREO as i32, 0.5), "Stereo");
        assert_eq!(param_text(INPUT_STEREO as i32, 0.0), "Mono");
        assert_eq!(param_text(ROUND_TRIP as i32, 0.0), "0 smp");
        assert_eq!(param_text(ROUND_TRIP as i32, round_trip_value(65535)), "65535 smp");
        assert_eq!(param_text(PING as i32, 1.0), ""); // the momentary param has no text
        assert_eq!(param_text(COUNT as i32, 1.0), "");
        assert_eq!(param_text(-1, 1.0), "");
        assert_eq!(param_text(999, 1.0), "");
    }

    #[test]
    fn encodings_clamp_and_round_like_cpp() {
        assert_eq!(db_of(-1.0), -24.0);
        assert_eq!(db_of(2.0), 24.0);
        assert_eq!(db_of(0.5), 0.0);
        assert_eq!(db_value(-100.0), 0.0);
        assert_eq!(db_value(100.0), 1.0);
        assert_eq!(gain_of(db_value(0.0)), 1.0);
        assert!((gain_of(db_value(-6.0)) - 0.5011872f32).abs() < 1e-6, "{}", gain_of(db_value(-6.0)));
        assert!((gain_of(db_value(6.0)) - 1.9952622f32).abs() < 1e-6, "{}", gain_of(db_value(6.0)));
        // -6 dB out and +6 dB back is transparent (HwInsert164Tests.inc gain staging)
        let round = 0.3f32 * gain_of(db_value(-6.0)) * gain_of(db_value(6.0));
        assert!((round - 0.3).abs() < 0.001);

        assert_eq!(channel_of(0.0), -1);
        assert_eq!(channel_of(-3.0), -1);
        assert_eq!(channel_of(1.0), MAX_CHANNEL); // clamped at 127, minus one
        assert_eq!(channel_of(9.0), MAX_CHANNEL);
        assert_eq!(channel_value(-5), 0.0);
        assert_eq!(channel_value(999), channel_value(MAX_CHANNEL));
        assert_eq!(channel_of(0.5 / 128.0), 0); // lround(0.5) = 1 (half away), minus 1
        assert_eq!(channel_of(1.5 / 128.0), 1);

        assert_eq!(round_trip_of(0.0), 0);
        assert_eq!(round_trip_of(-1.0), 0);
        assert_eq!(round_trip_of(2.0), MAX_ROUND_TRIP);
        assert_eq!(round_trip_value(-10), 0.0);
        assert_eq!(round_trip_value(70_000), round_trip_value(MAX_ROUND_TRIP));
        assert_eq!(round_trip_of(0.5 / 65536.0), 1);
    }

    #[test]
    fn routing_and_mode_read_the_params() {
        let mut p = [0.0f32; COUNT];
        assert!(!is_routed(&p));
        assert_eq!(output_mode_of(&p), OutputMode::Stereo);
        p[OUTPUT] = channel_value(2);
        assert!(!is_routed(&p)); // output only
        p[INPUT] = channel_value(0);
        assert!(is_routed(&p));
        p[OUTPUT_MONO] = 0.5;
        assert_eq!(output_mode_of(&p), OutputMode::MonoSum);
        // an empty/short slice reads as the C++ zero value: not routed, stereo
        assert!(!is_routed(&[]));
        assert_eq!(output_mode_of(&[]), OutputMode::Stereo);
        assert_eq!(latency_of(&[]), 0);
    }

    #[test]
    fn measured_setup_round_trips_in_the_state() {
        let mut slot = fresh_slot();
        assert_eq!(measured_setup(&slot), "");
        set_measured_setup(&mut slot, "alsa:hw:0,48000,512");
        assert_eq!(measured_setup(&slot), "alsa:hw:0,48000,512");
        assert_eq!(slot.state.as_slice(), b"setup=alsa:hw:0,48000,512");
        // a second set replaces, never appends
        set_measured_setup(&mut slot, "coreaudio:1");
        assert_eq!(measured_setup(&slot), "coreaudio:1");
        set_measured_setup(&mut slot, "");
        assert_eq!(measured_setup(&slot), "");
        // state without the prefix is not a setup (e.g. an older project's payload)
        slot.state = CowVector::from_vec(b"preset-bytes".to_vec());
        assert_eq!(measured_setup(&slot), "");
        slot.state = CowVector::from_vec(b"setup".to_vec());
        assert_eq!(measured_setup(&slot), "");
        slot.state = CowVector::from_vec(b"setup=".to_vec());
        assert_eq!(measured_setup(&slot), "");
    }

    fn patcher_node(slot: EffectSlot) -> PatchNode {
        PatchNode { effect: slot, ..Default::default() }
    }

    fn patcher_with(nodes: Vec<PatchNode>) -> EffectSlot {
        let mut s = EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
        s.patcher.nodes = CowVector::from_vec(nodes);
        s
    }

    #[test]
    fn song_walk_finds_nested_patchers_and_their_active_flags() {
        let mut song = Song::make_default();
        // mixer insert 1: a patcher holding an on HW insert (with an input), an off one,
        // and a nested patcher holding a third one
        let mut on_hw = hw_slot();
        on_hw.params[INPUT] = channel_value(3);
        let mut off_hw = hw_slot();
        off_hw.enabled = false;
        let nested = patcher_with(vec![patcher_node(hw_slot())]);
        song.mixer.edit()[1].effects.edit().push(patcher_with(vec![
            patcher_node(on_hw),
            patcher_node(off_hw),
            patcher_node(nested),
        ]));
        // insert 2: the insert's effects switch off => its HW insert is not active
        song.mixer.edit()[2].effects.edit().push(hw_slot());
        song.mixer.edit()[2].effects_on = false;
        // a Channel Rack Patcher channel holding a fourth one, via a generator node
        let mut gen_node = PatchNode { generator: true, ..Default::default() };
        gen_node.channel = ChannelDef { instrument: InstrumentKind::Patcher, ..Default::default() };
        gen_node.channel.patcher.nodes = CowVector::from_vec(vec![patcher_node(hw_slot())]);
        let mut ch = ChannelDef { instrument: InstrumentKind::Patcher, ..Default::default() };
        ch.patcher.nodes = CowVector::from_vec(vec![gen_node]);
        song.channels.edit().push(ch);

        let mut flags = Vec::new();
        for_each_hardware_insert(&song, &mut |_, active| flags.push(active));
        assert_eq!(flags, [true, false, true, false, true], "mixer patcher, effects-off insert, rack patcher");
        assert_eq!(count_active(&song), 3);
        assert!(returns_from_input(&song)); // the nested input channel 3

        // a disabled patcher slot silences everything inside it (but returnsFromInput still sees raw routing)
        song.mixer.edit()[1].effects.edit()[0].enabled = false;
        let mut flags = Vec::new();
        for_each_hardware_insert(&song, &mut |_, active| flags.push(active));
        assert_eq!(flags, [false, false, false, false, true]);
        assert_eq!(count_active(&song), 1);
        assert!(returns_from_input(&song));

        // a non-patcher generator node is skipped, patcher or not
        let mut plain_gen = PatchNode { generator: true, ..Default::default() };
        plain_gen.channel.patcher.nodes = CowVector::from_vec(vec![patcher_node(hw_slot())]);
        let mut doc = PatcherDoc::default();
        doc.nodes = CowVector::from_vec(vec![plain_gen]);
        let mut seen = 0;
        for_each_hardware_insert_in_doc(&doc, true, &mut |_, _| seen += 1);
        assert_eq!(seen, 0);
    }

    #[test]
    fn properties_encodings_round_trip() {
        let mut r = Rng::new(0x164D);
        for _ in 0..200 {
            let c = r.range(-3, MAX_CHANNEL + 3);
            assert_eq!(channel_of(channel_value(c)), c.clamp(-1, MAX_CHANNEL), "channel {c}");
            let s = r.range(-10, MAX_ROUND_TRIP + 10);
            assert_eq!(round_trip_of(round_trip_value(s)), s.clamp(0, MAX_ROUND_TRIP), "samples {s}");
            let db = r.unit() as f32 * 96.0 - 48.0;
            let clamped = db.clamp(-24.0, 24.0);
            assert!((db_of(db_value(db)) - clamped).abs() < 1e-3, "db {db}");
            assert!((gain_of(db_value(db)) - 10f32.powf(clamped / 20.0)).abs() < 1e-5, "db {db}");
            // param text for a channel always names that channel (+1, as in the C++)
            let ch = r.range(0, MAX_CHANNEL);
            assert_eq!(param_text(OUTPUT as i32, channel_value(ch)), format!("Out {}", ch + 1));
            assert_eq!(param_text(INPUT as i32, channel_value(ch)), format!("In {}", ch + 1));
        }
    }

    // --- the effect itself (HwInsert164Tests.inc, the cases past the pure half) --------------

    // A device with a cable from output channels [2, 3] to input channels [0, 1]: what
    // leaves in the output stream at sample t comes back in the input stream at
    // t + roundTrip (the callback hands out input it already has: roundTrip >= block).
    struct LoopDevice {
        round_trip: i32,
        out_a: Vec<f32>,
        out_b: Vec<f32>,
        bus: lynx_dsp::effects::HardwareOutput,
    }

    impl LoopDevice {
        fn new(round_trip: i32) -> Self {
            Self { round_trip, out_a: Vec::new(), out_b: Vec::new(), bus: lynx_dsp::effects::HardwareOutput::new() }
        }

        fn returned(out: &[f32], round_trip: i32, t: i64) -> f32 {
            let from = t - round_trip as i64;
            if from >= 0 && (from as usize) < out.len() { out[from as usize] } else { 0.0 }
        }

        // one callback of `l`/`r` samples processed in chunks of `chunk` by `fx` (as the
        // renderer does), then drained into the device's output stream
        fn callback(&mut self, fx: &mut HardwareInsertFx, p: &[f32], l: &mut [f32], r: &mut [f32], chunk: usize) {
            let n = l.len();
            let at = self.out_a.len() as i64;
            let in_a: Vec<f32> = (0..n).map(|i| Self::returned(&self.out_a, self.round_trip, at + i as i64)).collect();
            let in_b: Vec<f32> = (0..n).map(|i| Self::returned(&self.out_b, self.round_trip, at + i as i64)).collect();
            let mut channels = [None; lynx_dsp::effects::MAX_LIVE_CHANNELS];
            channels[0] = Some(in_a.as_slice());
            channels[1] = Some(in_b.as_slice());
            let input = LiveInput { channels, num_channels: 2 };
            self.bus.active.store(true, Ordering::Relaxed);
            let mut done = 0;
            while done < n {
                let m = chunk.min(n - done);
                fx.process(&mut l[done..done + m], &mut r[done..done + m], p, Some((&input, &mut self.bus, done)));
                done += m;
            }
            // drain: device channels 0..3, all open
            let (mut o0, mut o1, mut o2, mut o3) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
            let mut outs: [&mut [f32]; 4] = [&mut o0, &mut o1, &mut o2, &mut o3];
            self.bus.drain_into(&mut outs, 4, |c| if c < 4 { c } else { -1 }, n);
            self.out_a.extend_from_slice(&o2);
            self.out_b.extend_from_slice(&o3);
        }
    }

    fn routed_params(round_trip: i32) -> Vec<f32> {
        let mut p = fresh_slot().params.clone();
        p[OUTPUT] = channel_value(2);
        p[INPUT] = channel_value(0);
        p[INPUT_STEREO] = 1.0;
        p[ROUND_TRIP] = round_trip_value(round_trip);
        p.to_vec()
    }

    #[test]
    fn hw164_fx_constructor_latency_and_controls() {
        // the constructor seeds the reported latency from the initial params
        let p = routed_params(777);
        let fx = HardwareInsertFx::new(Some(&p));
        assert_eq!(fx.latency_samples(), 777);
        assert_eq!(HardwareInsertFx::new(None).latency_samples(), 0);
        // controlOutput reads the meter array, 0 outside it
        assert_eq!(fx.control_output(-1), 0.0);
        assert_eq!(fx.control_output(0), 0.0);
        assert_eq!(fx.control_output(8), 0.0);
        assert_eq!(fx.control_output(99), 0.0);
        // prepare with a non-positive rate falls back to 48 kHz (the meter fall uses it)
        let mut fx = HardwareInsertFx::new(None);
        fx.prepare(0.0);
        let mut l = vec![0.5f32; 128];
        let mut r = vec![0.5f32; 128];
        let p = routed_params(0);
        fx.process(&mut l, &mut r, &p, None);
        assert_eq!(fx.control_output(SEND_PEAK as i32), 0.0); // offline: nothing is sent
    }

    // HwInsert164Tests.inc `hw164_return_lines_up_with_the_dry_path`
    #[test]
    fn hw164_return_lines_up_with_the_dry_path() {
        // through the cable at its exact round trip, the wet signal is the dry signal
        // delayed by the reported latency, for any block / chunk size; 50 % mix = the
        // same (both paths line up); phase inverted at 50 % = silence
        let mut rng = Rng::new(164);
        for &(round_trip, block, chunk) in &[(512i32, 512usize, 512usize), (371, 128, 64), (1000, 480, 128), (64, 64, 17)] {
            for mode in 0..3_i32 {
                // 100 % wet, 50 %, 50 % inverted
                let mut dev = LoopDevice::new(round_trip);
                let mut p = routed_params(round_trip);
                p[DRY_WET] = if mode == 0 { 1.0 } else { 0.5 };
                p[INVERT] = if mode == 2 { 1.0 } else { 0.0 };
                let mut fx = HardwareInsertFx::new(Some(&p));
                fx.prepare(48000.0);
                let (mut in_l, mut in_r, mut out_l, mut out_r) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                for _ in 0..40 {
                    let mut l: Vec<f32> = (0..block).map(|_| (rng.unit() * 2.0 - 1.0) as f32 * 0.5).collect();
                    let mut r: Vec<f32> = (0..block).map(|_| (rng.unit() * 2.0 - 1.0) as f32 * 0.5).collect();
                    in_l.extend_from_slice(&l);
                    in_r.extend_from_slice(&r);
                    dev.callback(&mut fx, &p, &mut l, &mut r, chunk);
                    out_l.extend_from_slice(&l);
                    out_r.extend_from_slice(&r);
                }
                assert_eq!(fx.latency_samples(), round_trip);
                let mut worst = 0.0f32;
                for t in round_trip as usize..out_l.len() {
                    let want_l = if mode == 2 { 0.0 } else { in_l[t - round_trip as usize] };
                    let want_r = if mode == 2 { 0.0 } else { in_r[t - round_trip as usize] };
                    worst = worst.max((out_l[t] - want_l).abs()).max((out_r[t] - want_r).abs());
                }
                assert!(worst <= 1e-6, "round trip {round_trip} block {block} chunk {chunk} mode {mode}: worst {worst}");
            }
        }
    }

    // HwInsert164Tests.inc `hw164_send_return_gains_and_mono`
    #[test]
    fn hw164_send_return_gains_and_mono() {
        let mut dev = LoopDevice::new(256);
        let mut p = routed_params(256);
        p[SEND] = db_value(-6.0);
        p[RETURN_GAIN] = db_value(6.0);
        p[OUTPUT_MONO] = 1.0; // one output: (L+R)/2
        p[INPUT_STEREO] = 0.0; // one input, to both sides
        let mut fx = HardwareInsertFx::new(Some(&p));
        fx.prepare(48000.0);
        let (mut out_l, mut out_r) = (Vec::new(), Vec::new());
        for _ in 0..8 {
            let mut l = vec![0.4f32; 256];
            let mut r = vec![0.2f32; 256];
            dev.callback(&mut fx, &p, &mut l, &mut r, 256);
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        // sent: 0.3 * 0.501 on Out 3 only; back on In 1 to both sides * 1.995 ~ 0.3
        let expected = 0.3f32 * gain_of(db_value(-6.0)) * gain_of(db_value(6.0));
        assert!((out_l[1000] - expected).abs() < 1e-5 && (out_r[1000] - expected).abs() < 1e-5);
        assert!((expected - 0.3).abs() < 0.001);
        assert_eq!(dev.out_b[1000], 0.0); // (nothing on the second output)
        assert!((fx.control_output(RETURN_PEAK as i32) - expected).abs() < 1e-5);
    }

    // HwInsert164Tests.inc `hw164_offline_passes_the_dry_signal_at_its_latency`
    #[test]
    fn hw164_offline_passes_the_dry_signal_at_its_latency() {
        // an export (no device output buses): the dry signal, delayed by the round trip,
        // so every other path stays aligned
        let p = routed_params(300);
        let mut fx = HardwareInsertFx::new(Some(&p));
        fx.prepare(48000.0);
        let (mut input, mut out) = (Vec::new(), Vec::new());
        for b in 0..10 {
            let mut l: Vec<f32> = (0..128).map(|i| (0.01 * (b * 128 + i) as f64).sin() as f32).collect();
            let mut r = l.clone();
            input.extend_from_slice(&l);
            fx.process(&mut l, &mut r, &p, None);
            out.extend_from_slice(&l);
        }
        for t in 300..out.len() {
            assert_eq!(out[t], input[t - 300]);
        }
        assert!((fx.control_output(STATUS as i32) * 16.0 - 1.0).abs() < 1e-6); // "offline"
    }

    // HwInsert164Tests.inc `hw164_ping_measures_its_own_path` (the cost case is a timing
    // print in the C++, not behavior, and is not ported)
    #[test]
    fn hw164_ping_measures_its_own_path() {
        // the Ping button (a momentary value) measures exactly the send -> return path,
        // while the track keeps playing
        for &(round_trip, block) in &[(371i32, 128usize), (1536, 512), (64, 64)] {
            let mut dev = LoopDevice::new(round_trip);
            let mut p = routed_params(0);
            let mut fx = HardwareInsertFx::new(Some(&p));
            fx.prepare(48000.0);
            let mut rng = Rng::new(7);
            let run = |dev: &mut LoopDevice, fx: &mut HardwareInsertFx, p: &[f32], rng: &mut Rng, blocks: usize| {
                for _ in 0..blocks {
                    // music under the ping (held back from the send meanwhile)
                    let mut l: Vec<f32> = (0..block).map(|_| (rng.unit() * 2.0 - 1.0) as f32 * 0.05).collect();
                    let mut r: Vec<f32> = (0..block).map(|_| (rng.unit() * 2.0 - 1.0) as f32 * 0.05).collect();
                    dev.callback(fx, p, &mut l, &mut r, block);
                }
            };
            run(&mut dev, &mut fx, &p, &mut rng, 4);
            assert_eq!(fx.control_output(PING_STATE as i32), 0.0);
            p[PING] = 1.0; // pressed
            run(&mut dev, &mut fx, &p, &mut rng, 2);
            assert!((fx.control_output(PING_STATE as i32) - 0.25).abs() < 1e-6);
            run(&mut dev, &mut fx, &p, &mut rng, (9 * 12000 / block) + 4); // 8 clicks a quarter second apart at 48 kHz
            assert!((fx.control_output(PING_STATE as i32) - 0.5).abs() < 1e-6, "round trip {round_trip}");
            assert_eq!(round_trip_of(fx.control_output(PING_SAMPLES as i32)), round_trip);
            assert!((fx.control_output(PING_SERIAL as i32) * 1024.0 - 1.0).abs() < 1e-6);
        }
        // nothing wired back: the ping fails with "no signal"
        let mut dev = LoopDevice::new(100000); // (never returns within the ping)
        let mut p = routed_params(0);
        let mut fx = HardwareInsertFx::new(Some(&p));
        fx.prepare(48000.0);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        dev.callback(&mut fx, &p, &mut l, &mut r, 256);
        p[PING] = 1.0;
        for _ in 0..450 {
            l.iter_mut().for_each(|v| *v = 0.0);
            r.iter_mut().for_each(|v| *v = 0.0);
            dev.callback(&mut fx, &p, &mut l, &mut r, 256);
        }
        assert!((fx.control_output(PING_STATE as i32) - 0.625).abs() < 1e-6);
    }
}
