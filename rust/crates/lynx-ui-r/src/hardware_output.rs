//! Hardware output targets of the mixer. Port of `src/core/HardwareOutput.h`
//! (REA round 156; issue #289, round 190sw: the hardware outputs export).
//!
//! FL's "Audio output target" sends an insert straight to device outputs besides its routing to the
//! Master; LYNX lists every output channel alone too (mono: the sum `(L+R)/2`, the left side only or
//! the right side only), which FL cannot do. The realtime path (the renderer adding into the
//! per-device-channel buses, the callback draining them) is pure logic here; the device itself is
//! host glue.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use lynx_core::song::project::{OutputMode, OUTPUT_DEFAULT, OUTPUT_NONE};
use lynx_core::song::{MixerTrack, Song};

/// One choice of the output menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputTarget {
    /// First device output channel (0-based).
    pub channel: i32,
    pub mode: OutputMode,
    /// "Out 1 - Out 2", "Out 3"
    pub name: String,
}

/// The choices for a device whose output channels are called `channel_names`: the stereo pairs
/// (1-2, 3-4, ...) first, then every channel alone (mono, sum), like the input sources list inputs.
pub fn output_targets(channel_names: &[String]) -> Vec<OutputTarget> {
    let mut out = Vec::new();
    let count = channel_names.len() as i32;

    let mut c = 0;
    while c + 1 < count {
        out.push(OutputTarget {
            channel: c,
            mode: OutputMode::Stereo,
            name: format!("{} - {}", channel_names[c as usize], channel_names[(c + 1) as usize]),
        });
        c += 2;
    }

    for c in 0..count {
        out.push(OutputTarget {
            channel: c,
            mode: OutputMode::MonoSum,
            name: channel_names[c as usize].clone(),
        });
    }

    out
}

/// Device channels a target uses: `{ first, count }` (count 0 = none).
pub fn output_channels_of(channel: i32, mode: OutputMode) -> (i32, i32) {
    if channel < 0 {
        return (0, 0);
    }
    (channel, if mode == OutputMode::Stereo { 2 } else { 1 })
}

/// Whether the device (with `device_channels` output channels) has every channel of the target.
pub fn output_available(channel: i32, mode: OutputMode, device_channels: i32) -> bool {
    let (first, count) = output_channels_of(channel, mode);
    count > 0 && first + count <= device_channels
}

/// The target's name, in English ("(none)", "Out 3 (mono, L)", "Out 7 - Out 8 (missing)"). Channels
/// the device doesn't have are numbered from 1 and marked missing. `is_master`: `OUTPUT_DEFAULT` is
/// then the first pair.
pub fn output_target_name(
    channel: i32,
    mode: OutputMode,
    channel_names: &[String],
    is_master: bool,
) -> String {
    let (mut channel, mode) = (channel, mode);
    if channel == OUTPUT_DEFAULT && is_master {
        channel = 0;
        return finish_name(channel, OutputMode::Stereo, channel_names);
    }
    if channel < 0 {
        return "(none)".to_string();
    }
    finish_name(channel, mode, channel_names)
}

fn finish_name(channel: i32, mode: OutputMode, channel_names: &[String]) -> String {
    let name_of = |c: i32| -> String {
        if c >= 0 && (c as usize) < channel_names.len() {
            channel_names[c as usize].clone()
        } else {
            format!("Out {}", c + 1)
        }
    };

    let mut name = if mode == OutputMode::Stereo {
        format!("{} - {}", name_of(channel), name_of(channel + 1))
    } else {
        name_of(channel)
    };

    match mode {
        OutputMode::MonoSum => name += " (mono)",
        OutputMode::MonoLeft => name += " (mono, L)",
        OutputMode::MonoRight => name += " (mono, R)",
        OutputMode::Stereo => {}
    }

    if !output_available(channel, mode, channel_names.len() as i32) {
        name += " (missing)";
    }

    name
}

/// Adds a stereo signal into its target: `a` = the target's first channel, `b` = the second (stereo
/// only; may be `None` for mono). Mono sum = `(L+R)/2`, so a centred source keeps its level on the
/// single output. Any of `left` / `right` / `a` missing: nothing to add, no crash (as in the C++).
pub fn add_to_output(
    left: Option<&[f32]>,
    right: Option<&[f32]>,
    mode: OutputMode,
    a: Option<&mut [f32]>,
    b: Option<&mut [f32]>,
    n: usize,
) {
    let (Some(left), Some(right), Some(a)) = (left, right, a) else {
        return;
    };
    match mode {
        OutputMode::Stereo => {
            for i in 0..n.min(left.len()).min(a.len()) {
                a[i] += left[i];
            }
            if let Some(b) = b {
                for i in 0..n.min(right.len()).min(b.len()) {
                    b[i] += right[i];
                }
            }
        }
        OutputMode::MonoSum => {
            for i in 0..n.min(left.len()).min(right.len()).min(a.len()) {
                a[i] += 0.5 * (left[i] + right[i]);
            }
        }
        OutputMode::MonoLeft => {
            for i in 0..n.min(left.len()).min(a.len()) {
                a[i] += left[i];
            }
        }
        OutputMode::MonoRight => {
            for i in 0..n.min(right.len()).min(a.len()) {
                a[i] += right[i];
            }
        }
    }
}

/// Issue #289 (round 190sw): the file of Export > Channels > "Hardware outputs": channel k is device
/// output k + 1 as the song's targets fill it. The Master goes to its own target (the first pair by
/// default; none: it is left out), every insert with a target to its channels; the file has at least
/// two channels and ends at the highest one used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareExportLayout {
    pub channels: i32,
    /// -1: the Master is not in the file.
    pub master_first: i32,
    pub master_mode: OutputMode,
}

impl Default for HardwareExportLayout {
    fn default() -> Self {
        Self { channels: 2, master_first: 0, master_mode: OutputMode::Stereo }
    }
}

pub fn hardware_export_layout(song: &Song) -> HardwareExportLayout {
    hardware_export_layout_with_max(song, 64)
}

pub fn hardware_export_layout_with_max(song: &Song, max_channels: i32) -> HardwareExportLayout {
    let mut l = HardwareExportLayout::default();
    let mut top = |l: &mut HardwareExportLayout, channel: i32, mode: OutputMode| {
        let (first, count) = output_channels_of(channel, mode);
        if count > 0 {
            l.channels = l.channels.max(first + count);
        }
    };
    if let Some(m) = song.mixer.as_slice().first() {
        if m.output_channel == OUTPUT_NONE {
            l.master_first = -1;
        } else if m.output_channel >= 0 {
            l.master_first = m.output_channel;
            l.master_mode = m.output_mode;
        }
        if l.master_first >= 0 {
            let (master_first, master_mode) = (l.master_first, l.master_mode);
            top(&mut l, master_first, master_mode);
        }
    }
    for t in song.mixer.iter().skip(1) {
        if t.output_channel >= 0 {
            top(&mut l, t.output_channel, t.output_mode);
        }
    }
    l.channels = l.channels.min(max_channels);
    if l.master_first >= 0 {
        let (first, count) = output_channels_of(l.master_first, l.master_mode);
        if first + count > l.channels {
            l.master_first = -1;
        }
    }
    l
}

/// Per-device-output-channel buses filled by the renderer (inserts with a target) and drained by the
/// callback. Nothing here allocates after construction.
pub struct HardwareOutput {
    buffers: Vec<f32>, // planar, MAX_CHANNELS x CAPACITY
    dirty: u64,
    active: AtomicBool,
    cue_gain: AtomicU32,
}

impl HardwareOutput {
    pub const MAX_CHANNELS: i32 = 64;
    /// Samples per callback piece (larger device blocks: outputs skipped).
    pub const CAPACITY: i32 = 8192;

    pub fn new() -> Self {
        Self {
            buffers: vec![0.0; (Self::MAX_CHANNELS * Self::CAPACITY) as usize],
            dirty: 0,
            active: AtomicBool::new(false),
            cue_gain: AtomicU32::new(1.0f32.to_bits()),
        }
    }

    /// Set by the engine: true only while a device plays live (not during an export).
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Relaxed);
    }

    /// The Cue Volume as a gain, for the cued tracks' routes to the Cue Out (set by the engine).
    pub fn cue_gain(&self) -> f32 {
        f32::from_bits(self.cue_gain.load(Ordering::Relaxed))
    }

    pub fn set_cue_gain(&self, gain: f32) {
        self.cue_gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// Renderer: adds into channel `c` at `offset` within the current callback piece.
    pub fn bus(&mut self, c: i32, offset: i32, n: i32) -> Option<&mut [f32]> {
        if c < 0 || c >= Self::MAX_CHANNELS || offset < 0 || offset + n > Self::CAPACITY {
            return None;
        }
        self.dirty |= 1u64 << c;
        let start = (c * Self::CAPACITY + offset) as usize;
        Some(&mut self.buffers[start..start + n as usize])
    }

    /// Callback: adds the buses into the device outputs (`slot_of[c]` = callback index of device
    /// channel c, -1 = closed: that channel's sound is dropped) and clears them. `outputs` already
    /// point at this piece.
    pub fn drain_into<F: Fn(i32) -> i32>(&mut self, outputs: &mut [&mut [f32]], slot_of: F, n: i32) {
        if self.dirty == 0 {
            return;
        }
        let n = n.min(Self::CAPACITY).max(0) as usize;

        for c in 0..Self::MAX_CHANNELS {
            if self.dirty & (1u64 << c) == 0 {
                continue;
            }
            let start = (c * Self::CAPACITY) as usize;
            let slot = slot_of(c);
            if slot >= 0 && (slot as usize) < outputs.len() {
                let out = &mut outputs[slot as usize][..];
                let data = &self.buffers[start..start + Self::CAPACITY as usize];
                for i in 0..n.min(out.len()) {
                    out[i] += data[i];
                }
            }
            // the whole bus: a piece may have been written past n
            self.buffers[start..start + Self::CAPACITY as usize].fill(0.0);
        }

        self.dirty = 0;
    }

    /// Issue #289 (round 190sw, the hardware outputs export): what channel `c` holds from the start
    /// of the piece (`None` when nothing was written into it since the last clear).
    pub fn written(&self, c: i32) -> Option<&[f32]> {
        if c >= 0 && c < Self::MAX_CHANNELS && self.dirty & (1u64 << c) != 0 {
            let start = (c * Self::CAPACITY) as usize;
            Some(&self.buffers[start..start + Self::CAPACITY as usize])
        } else {
            None
        }
    }

    /// Drops whatever was written (an export ran, the device changed).
    pub fn clear(&mut self) {
        if self.dirty != 0 {
            self.buffers.fill(0.0);
        }
        self.dirty = 0;
    }
}

impl Default for HardwareOutput {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;

    fn names() -> Vec<String> {
        ["Out 1", "Out 2", "Out 3", "Out 4"].iter().map(|s| s.to_string()).collect()
    }

    // tests/HwOut156Tests.inc: hwout_targets_pairs_then_monos
    #[test]
    fn hwout_targets_pairs_then_monos() {
        let four = output_targets(&names());
        assert_eq!(four.len(), 6);
        assert_eq!(four[0].channel, 0);
        assert_eq!(four[0].mode, OutputMode::Stereo);
        assert_eq!(four[0].name, "Out 1 - Out 2");
        assert_eq!(four[1].channel, 2);
        assert_eq!(four[1].mode, OutputMode::Stereo);
        assert_eq!(four[2].channel, 0);
        assert_eq!(four[2].mode, OutputMode::MonoSum);
        assert_eq!(four[2].name, "Out 1");
        assert_eq!(four[5].channel, 3);
        let odd = output_targets(&["L".to_string(), "R".to_string(), "Aux".to_string()]);
        assert_eq!(odd.len(), 4);
        assert_eq!(odd[3].name, "Aux");
        assert!(output_targets(&[]).is_empty());

        // names; a channel the device doesn't have is "(missing)"
        let names = names();
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::Stereo, &names, true), "Out 1 - Out 2");
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::Stereo, &names, false), "(none)");
        assert_eq!(output_target_name(2, OutputMode::MonoSum, &names, false), "Out 3 (mono)");
        assert_eq!(output_target_name(3, OutputMode::MonoRight, &names, false), "Out 4 (mono, R)");
        assert_eq!(output_target_name(3, OutputMode::Stereo, &names, false), "Out 4 - Out 5 (missing)"); // pair 4-5: no 5
        assert_eq!(output_target_name(6, OutputMode::MonoLeft, &names, false), "Out 7 (mono, L) (missing)");
        assert!(output_available(2, OutputMode::Stereo, 4) && !output_available(3, OutputMode::Stereo, 4));
        assert!(!output_available(-1, OutputMode::MonoSum, 4));
        // channel counts: a negative channel has none, mono one, stereo two
        assert_eq!(output_channels_of(-1, OutputMode::MonoSum), (0, 0));
        assert_eq!(output_channels_of(2, OutputMode::MonoSum), (2, 1));
        assert_eq!(output_channels_of(2, OutputMode::Stereo), (2, 2));

        // defaults: Master = first pair, inserts = none (through the Master only)
        let t = MixerTrack::default();
        assert_eq!(t.output_channel, OUTPUT_DEFAULT);
        assert_eq!(t.output_mode, OutputMode::Stereo);
    }

    // tests/HwOut156Tests.inc: hwout_routing_math
    #[test]
    fn hwout_routing_math() {
        let l = [0.5f32, 1.0];
        let r = [-0.5f32, 0.25];
        let mut a = [0.0f32; 2];
        let mut b = [0.0f32; 2];

        add_to_output(Some(&l), Some(&r), OutputMode::Stereo, Some(&mut a), Some(&mut b), 2);
        assert_eq!(a, [0.5, 1.0]);
        assert_eq!(b, [-0.5, 0.25]);

        a.fill(0.0);
        add_to_output(Some(&l), Some(&r), OutputMode::MonoSum, Some(&mut a), None, 2);
        assert_eq!(a[0], 0.0);
        assert!((a[1] - 0.625).abs() < 1e-7); // (L+R)/2

        a.fill(0.0);
        add_to_output(Some(&l), Some(&r), OutputMode::MonoLeft, Some(&mut a), None, 2);
        assert_eq!(a, [0.5, 1.0]);
        add_to_output(Some(&l), Some(&r), OutputMode::MonoRight, Some(&mut a), None, 2); // adds, never overwrites
        assert_eq!(a[0], 0.0 + 0.0);
        assert_eq!(a[1], 1.25);

        // a centred mono source keeps its level on a mono-sum output
        let c = [0.3f32];
        let mut m = [0.0f32; 1];
        add_to_output(Some(&c), Some(&c), OutputMode::MonoSum, Some(&mut m), None, 1);
        assert!((m[0] - 0.3).abs() < 1e-7);

        add_to_output(None, Some(&r), OutputMode::Stereo, Some(&mut a), Some(&mut b), 2); // nothing to add: no crash
        add_to_output(Some(&l), Some(&r), OutputMode::Stereo, None, None, 2);
        add_to_output(Some(&l), None, OutputMode::Stereo, Some(&mut a), Some(&mut b), 2);
        assert_eq!(a[1], 1.25);
    }

    // tests/HwOut156Tests.inc (hwout_renderer_feeds_buses_and_master, bus half) +
    // tests/HwInsert164Tests.inc (drainInto in the loop device) + issue #289's `written`
    #[test]
    fn hwout_buses_drain_written_and_clear() {
        let mut hw = HardwareOutput::default();
        assert!(!hw.is_active()); // (no device playing live yet)
        assert_eq!(hw.cue_gain(), 1.0);
        hw.set_cue_gain(0.5);
        assert_eq!(hw.cue_gain(), 0.5);

        // a target past the buses is ignored, not a crash
        assert!(hw.bus(64, 0, 1).is_none());
        assert!(hw.bus(0, HardwareOutput::CAPACITY, 1).is_none());
        assert!(hw.bus(-1, 0, 1).is_none());
        assert!(hw.bus(0, -1, 1).is_none());
        assert!(hw.written(0).is_none());

        hw.set_active(true);
        assert!(hw.is_active());
        {
            let bus = hw.bus(2, 0, 4).expect("channel 2 bus");
            bus[0] = 0.25;
            bus[1] = -0.5;
            bus[2] = 0.75;
        }
        {
            let bus = hw.bus(4, 0, 4).expect("channel 4 bus");
            bus[0] = 1.0;
        }
        // written: what the export reads, from the start of the piece
        let w = hw.written(2).expect("channel 2 written");
        assert_eq!(w[0], 0.25);
        assert_eq!(w[1], -0.5);
        assert!(hw.written(3).is_none());
        assert!(hw.written(64).is_none());
        assert!(hw.written(-1).is_none());

        // drain: device channels 0..4 open, Out 6 (channel 5) not open; channel 4 -> slot 4
        let mut o0 = vec![0.0f32; 4];
        let mut o1 = vec![0.0f32; 4];
        let mut o2 = vec![0.0f32; 4];
        let mut o4 = vec![0.0f32; 4];
        {
            let mut outs: Vec<&mut [f32]> = vec![&mut o0, &mut o1, &mut o2, &mut o4];
            hw.drain_into(&mut outs, |c| if c < 4 { c } else if c == 4 { 3 } else { -1 }, 4);
        }
        assert_eq!(o2[0], 0.25); // channel 2's bus into the third output
        assert_eq!(o2[2], 0.75);
        assert_eq!(o4[0], 1.0);
        assert_eq!(o0[0], 0.0);
        // the buses were cleared: a second drain adds nothing, written is gone
        assert!(hw.written(2).is_none());
        {
            let mut outs: Vec<&mut [f32]> = vec![&mut o0, &mut o1, &mut o2, &mut o4];
            hw.drain_into(&mut outs, |c| c, 4);
        }
        assert_eq!(o2[0], 0.25);

        // clear drops whatever was written
        hw.bus(1, 0, 2).expect("channel 1 bus")[0] = 0.9;
        assert!(hw.written(1).is_some());
        hw.clear();
        assert!(hw.written(1).is_none());
        let mut o1b = vec![0.0f32; 2];
        let mut outs1: Vec<&mut [f32]> = vec![&mut o1b];
        hw.drain_into(&mut outs1, |_| 0, 2);
        assert_eq!(o1b[0], 0.0);

        // a closed slot drops the channel's sound (and still clears the bus)
        hw.bus(0, 0, 2).expect("channel 0 bus")[0] = 0.9;
        let mut o0b = vec![0.0f32; 2];
        let mut outs0: Vec<&mut [f32]> = vec![&mut o0b];
        hw.drain_into(&mut outs0, |_| -1, 2);
        assert_eq!(o0b[0], 0.0);
        assert!(hw.written(0).is_none());
    }

    // tests/Batch292Tests190sw.inc: issue289_190sw_the_hardware_outputs_files_channels
    #[test]
    fn issue289_190sw_the_hardware_outputs_files_channels() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(6));
        // nothing targeted: the Master's pair
        let mut l = hardware_export_layout(&s);
        assert_eq!(l.channels, 2);
        assert_eq!(l.master_first, 0);
        assert_eq!(l.master_mode, OutputMode::Stereo);
        // a 5.1 bed: inserts 1..6 on outputs 1..6, mono
        for t in 1..=6usize {
            s.mixer.edit()[t].output_channel = t as i32 - 1;
            s.mixer.edit()[t].output_mode = OutputMode::MonoSum;
        }
        l = hardware_export_layout(&s);
        assert_eq!(l.channels, 6);
        assert_eq!(l.master_first, 0);
        // the Master on 7-8: 8 channels; the Master off: left out
        s.mixer.edit()[0].output_channel = 6;
        l = hardware_export_layout(&s);
        assert_eq!(l.channels, 8);
        assert_eq!(l.master_first, 6);
        s.mixer.edit()[0].output_channel = OUTPUT_NONE;
        l = hardware_export_layout(&s);
        assert_eq!(l.channels, 6);
        assert_eq!(l.master_first, -1);
        // a stereo target on 9-10, capped at 8 channels: the file stops at 8
        s.mixer.edit()[3].output_channel = 8;
        s.mixer.edit()[3].output_mode = OutputMode::Stereo;
        assert_eq!(hardware_export_layout(&s).channels, 10);
        assert_eq!(hardware_export_layout_with_max(&s, 8).channels, 8);
        // the C++ check also asserts exportopts::channelCount(HardwareOutputs) == 2;
        // that helper lives with core/ExportOptions.h, not here.
        let _ = l;
    }

    #[test]
    fn issue289_190sw_master_past_the_cap_is_left_out() {
        // the cap cuts the Master's own pair off the end of the file: masterFirst = -1
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(2));
        s.mixer.edit()[0].output_channel = 8; // output 9: past the cap
        s.mixer.edit()[1].output_channel = 9; // output 10
        let l = hardware_export_layout_with_max(&s, 8);
        assert_eq!(l.channels, 8);
        assert_eq!(l.master_first, -1);
        // an empty mixer keeps the defaults (Master first pair, 2 channels)
        let empty = Song::default();
        let l = hardware_export_layout(&empty);
        assert_eq!((l.channels, l.master_first), (2, 0));
    }
}
