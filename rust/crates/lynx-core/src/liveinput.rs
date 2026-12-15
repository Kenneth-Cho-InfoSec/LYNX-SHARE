//! External audio input through the mixer (REA_rodada88): the sources an insert can take its
//! input from, when the input is monitored, and the recording taps' buffer logic. Port of the
//! pure-logic half of `core/LiveInput.h`.
//!
//! Boundary: the C++ `LiveInput` holder itself (raw channel pointers valid for one render call,
// the shared atomics, and the `MeterBank` from `core/Meters.h`) is engine-side sharing between
//! the audio callback, the renderer and the UI; it stays there (the engine already applies
//! `input_monitored`). What is ported here is every decision that needs no device: the input
//! source lists and names, FL's `.flp` input index, the "switch to External input only?"
//! question, the monitor modes and saved key, the arm click, an insert's device channels, and
//! the taps' sample-copy rules over plain buffers.

use crate::song::mixer::{InputMonitor, MixerTrack, RecordSource};

/// One choice of an insert's "Audio input source": a stereo pair of device input channels, or
/// one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSource {
    /// First device input channel (0-based); -1 = none.
    pub channel: i32,
    pub stereo: bool,
    /// "In 1 - In 2" style, from the device's channel names.
    pub name: String,
}

impl Default for InputSource {
    fn default() -> Self {
        Self { channel: -1, stereo: false, name: String::new() }
    }
}

/// The choices for a device whose input channels are called `channel_names` (in device order):
/// the stereo pairs (1-2, 3-4, ...) first, then every channel alone, as FL lists them. A
/// single-channel device gives one mono entry.
pub fn input_sources(channel_names: &[&str]) -> Vec<InputSource> {
    let count = channel_names.len() as i32;
    let mut out = Vec::new();
    let mut c = 0;
    while c + 1 < count {
        out.push(InputSource {
            channel: c,
            stereo: true,
            name: format!("{} - {}", channel_names[c as usize], channel_names[(c + 1) as usize]),
        });
        c += 2;
    }
    for c in 0..count {
        out.push(InputSource { channel: c, stereo: false, name: channel_names[c as usize].to_string() });
    }
    out
}

/// The name of an insert's input (empty when it has none). A channel the device doesn't have
/// (another device is open now) still gets a name, numbered from 1.
pub fn input_source_name(channel: i32, stereo: bool, channel_names: &[&str]) -> String {
    if channel < 0 {
        return String::new();
    }
    let name_of = |c: i32| -> String {
        if (c as usize) < channel_names.len() {
            channel_names[c as usize].to_string()
        } else {
            format!("In {}", c + 1)
        }
    };
    if stereo {
        format!("{} - {}", name_of(channel), name_of(channel + 1))
    } else {
        name_of(channel)
    }
}

/// An FL project's insert input (.flp 0x9A) on a device with `device_channels` inputs. FL
/// numbers the entries of its own input list, which is `input_sources`' order (REA round 157c
/// [FL]: on a two-input device 0 = "In 1 - In 2", 1 = "In 1", 2 = "In 2"): the stereo pairs
/// first, then every channel alone. An index past this device's list (FL had a device with more
/// inputs) gives the first channel alone, the usual microphone input. -1 for none.
pub fn fl_input_source(fl_index: i32, device_channels: i32) -> InputSource {
    if fl_index < 0 {
        return InputSource::default();
    }
    let n = if device_channels > 0 { device_channels } else { 2 };
    let pairs = n / 2;
    if fl_index < pairs {
        InputSource { channel: 2 * fl_index, stereo: true, name: String::new() }
    } else if fl_index - pairs < n {
        InputSource { channel: fl_index - pairs, stereo: false, name: String::new() }
    } else {
        InputSource { channel: 0, stereo: false, name: String::new() }
    }
}

/// Issue #152: FL asks when an external input is chosen on an insert that records anything else
/// than "External input only". The Master has no record arm.
pub fn asks_external_input_only(track: i32, channel: i32, source: RecordSource) -> bool {
    track > 0 && channel >= 0 && source != RecordSource::ExternalInput
}

/// Live check 190ew ISS152-1: FL asks only when the insert goes from no input to an input;
/// changing one input for another does not ask.
pub fn asks_external_input_only_on_change(track: i32, channel_before: i32, channel_now: i32, source: RecordSource) -> bool {
    channel_before < 0 && asks_external_input_only(track, channel_now, source)
}

/// Whether an insert hears its external input now.
pub fn input_monitored(mode: InputMonitor, armed: bool, playing: bool, recording: bool) -> bool {
    match mode {
        InputMonitor::Off => false,
        InputMonitor::WhenArmed => armed,
        InputMonitor::Automatic => armed && (recording || !playing),
        InputMonitor::On => true,
    }
}

/// The .lynx key "monitor" of an insert (round 190ev): written only when the mode is not "Auto",
/// so a project without the key opens as it was saved.
pub fn monitor_key_written(mode: InputMonitor) -> bool {
    mode != InputMonitor::Automatic
}

/// The monitor mode of a stored key (clamped to the C++ enum's range); no key = Automatic.
pub fn monitor_from_key(stored: i32, present: bool) -> InputMonitor {
    if !present {
        return InputMonitor::Automatic;
    }
    match stored.clamp(0, 3) {
        0 => InputMonitor::Off,
        1 => InputMonitor::WhenArmed,
        2 => InputMonitor::Automatic,
        _ => InputMonitor::On,
    }
}

/// What a left-click on an insert's arm switch (the Mixer's, or an audio track's record button
/// in the Playlist) does: it arms at once, with or without an audio input source; a second
/// click disarms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmClick {
    None,
    Arm,
    Disarm,
}

pub fn arm_click(track: i32, armed: bool) -> ArmClick {
    if track < 0 {
        return ArmClick::None;
    }
    if armed { ArmClick::Disarm } else { ArmClick::Arm }
}

/// Device input channels an insert's source uses: { first, count } (count 0 = none or not
/// available).
pub fn input_channels_of(track: &MixerTrack, device_channels: i32) -> (i32, i32) {
    if track.input_channel < 0 || track.input_channel >= device_channels {
        return (0, 0);
    }
    let count = if track.input_stereo && track.input_channel + 1 < device_channels { 2 } else { 1 };
    (track.input_channel, count)
}

/// A recording tap's buffers (round 168x): while a take records insert `track` at `point`
/// (RecordSource), the renderer copies the insert's signal at that point into `data` (sample i
/// of the block at index i). The buffers are allocated once and never resized; a block past
/// `TAP_CAPACITY` frames is lost to silence. Capacity in frames per callback block.
pub const TAP_CAPACITY: usize = 16384;
/// How many taps a `LiveInput` holds.
pub const MAX_TAPS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Tap {
    pub track: i32,
    pub point: i32,
    pub data: Vec<f32>,
}

impl Default for Tap {
    fn default() -> Self {
        Self { track: -1, point: 0, data: vec![0.0; 2 * TAP_CAPACITY] }
    }
}

impl Tap {
    pub fn new() -> Self {
        Self::default()
    }

    fn matches(&self, t: i32, point: RecordSource) -> bool {
        self.track == t && self.point == record_source_to_int(point)
    }

    /// Insert t's signal at `point`, samples [offset, offset + n) of the callback block.
    /// `l`/`r` are the block's channel slices starting at `offset`.
    pub fn tap(&mut self, t: i32, point: RecordSource, l: &[f32], r: &[f32], offset: i32, n: i32) {
        if !self.matches(t, point) || offset < 0 || n < 0 || offset + n > TAP_CAPACITY as i32 {
            return;
        }
        let (o, n) = (offset as usize, n as usize);
        if l.len() < n || r.len() < n {
            return;
        }
        let (left, right) = self.data.split_at_mut(TAP_CAPACITY);
        left[o..o + n].copy_from_slice(&l[..n]);
        right[o..o + n].copy_from_slice(&r[..n]);
    }

    /// The destination slot of the tap of insert t at `point`, samples [offset, offset + n) of
    /// the callback block (None: not tapped, or past the buffers).
    pub fn tap_destination(&self, t: i32, point: RecordSource, offset: i32, n: i32) -> Option<usize> {
        if !self.matches(t, point) || offset < 0 || n < 0 || offset + n > TAP_CAPACITY as i32 {
            return None;
        }
        Some(offset as usize)
    }
}

fn record_source_to_int(source: RecordSource) -> i32 {
    source as i32
}

/// Whether insert t is tapped at all among `taps` (and at which points, as a bit set of
/// RecordSource values).
pub fn tapped_points(taps: &[Tap], t: i32) -> u32 {
    let mut bits = 0u32;
    for tap in taps {
        if tap.track == t && tap.point >= 0 {
            bits |= 1u32 << tap.point;
        }
    }
    bits
}

/// Copy a block into every matching tap (the renderer's tap loop): taps whose (track, point)
/// match take samples [offset, offset + n) of `l`/`r`.
pub fn tap_block(taps: &mut [Tap], t: i32, point: RecordSource, l: &[f32], r: &[f32], offset: i32, n: i32) {
    for tap in taps.iter_mut() {
        tap.tap(t, point, l, r, offset, n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // input_sources_pairs_then_monos (tests/InputTests.inc, round 88)
    #[test]
    fn input_sources_pairs_then_monos() {
        let four = input_sources(&["In 1", "In 2", "In 3", "In 4"]);
        assert_eq!(four.len(), 6);
        assert_eq!((four[0].channel, four[0].stereo, four[0].name.as_str()), (0, true, "In 1 - In 2"));
        assert_eq!((four[1].channel, four[1].stereo, four[1].name.as_str()), (2, true, "In 3 - In 4"));
        assert_eq!((four[2].channel, four[2].stereo, four[2].name.as_str()), (0, false, "In 1"));
        assert_eq!((four[5].channel, four[5].stereo), (3, false));

        let odd = input_sources(&["L", "R", "Mic"]); // the last channel has no pair
        assert_eq!(odd.len(), 4);
        assert_eq!(odd[0].name, "L - R");
        assert_eq!(odd[3].name, "Mic");
        let mono = input_sources(&["Microphone"]);
        assert_eq!(mono.len(), 1);
        assert_eq!((mono[0].channel, mono[0].stereo), (0, false));
        assert!(input_sources(&[]).is_empty());

        assert_eq!(input_source_name(-1, true, &["a", "b"]), "");
        assert_eq!(input_source_name(0, true, &["a", "b"]), "a - b");
        assert_eq!(input_source_name(1, false, &["a", "b"]), "b");
        assert_eq!(input_source_name(4, true, &["a", "b"]), "In 5 - In 6"); // a channel the open device doesn't have
        assert_eq!(input_source_name(4, false, &["a", "b"]), "In 5");
    }

    // flp_insert_input_imported_round157c (tests/Tune157Tests.inc)
    #[test]
    fn fl_input_source_follows_fls_list() {
        let is = |s: &InputSource, channel: i32, stereo: bool| s.channel == channel && s.stereo == stereo;
        // FL's list on a two-input device: 0 = "In 1 - In 2", 1 = "In 1", 2 = "In 2"
        assert!(is(&fl_input_source(0, 2), 0, true));
        assert!(is(&fl_input_source(1, 2), 0, false));
        assert!(is(&fl_input_source(2, 2), 1, false));
        // eight inputs: four pairs, then the channels alone
        assert!(is(&fl_input_source(3, 8), 6, true));
        assert!(is(&fl_input_source(4, 8), 0, false));
        assert!(is(&fl_input_source(11, 8), 7, false));
        // past this device's list: the first channel alone; none stays none
        assert!(is(&fl_input_source(4, 2), 0, false));
        assert_eq!(fl_input_source(-1, 2).channel, -1);
        assert!(is(&fl_input_source(0, 0), 0, true)); // no device channels named: a 2-input list
    }

    // input_monitor_modes (tests/InputTests.inc)
    #[test]
    fn input_monitor_modes_and_channels() {
        use InputMonitor::*;
        assert!(!input_monitored(Off, true, false, true));
        assert!(input_monitored(On, false, true, false));
        assert!(input_monitored(WhenArmed, true, true, false) && !input_monitored(WhenArmed, false, false, true));
        // auto: armed and (recording or stopped); playback without recording plays the take, not the input
        assert!(input_monitored(Automatic, true, false, false));
        assert!(input_monitored(Automatic, true, true, true));
        assert!(!input_monitored(Automatic, true, true, false));
        assert!(!input_monitored(Automatic, false, false, false));
        assert_eq!(MixerTrack::default().monitor, WhenArmed);
        assert_eq!(MixerTrack::default().input_channel, -1); // FL's default (round 190ev)

        let mut t = MixerTrack::default();
        t.input_channel = 1;
        t.input_stereo = true;
        assert_eq!(input_channels_of(&t, 4), (1, 2));
        assert_eq!(input_channels_of(&t, 2), (1, 1)); // the pair's second channel isn't there: mono
        assert_eq!(input_channels_of(&t, 1).1, 0);
        t.input_stereo = false;
        assert_eq!(input_channels_of(&t, 4), (1, 1));
        t.input_channel = -1;
        assert_eq!(input_channels_of(&t, 4), (0, 0));
    }

    #[test]
    fn monitor_key_round_trips_like_the_cpp() {
        assert!(!monitor_key_written(InputMonitor::Automatic)); // no key = "Auto"
        assert!(monitor_key_written(InputMonitor::Off));
        assert!(monitor_key_written(InputMonitor::WhenArmed));
        assert!(monitor_key_written(InputMonitor::On));
        assert_eq!(monitor_from_key(0, false), InputMonitor::Automatic);
        assert_eq!(monitor_from_key(0, true), InputMonitor::Off);
        assert_eq!(monitor_from_key(1, true), InputMonitor::WhenArmed);
        assert_eq!(monitor_from_key(2, true), InputMonitor::Automatic);
        assert_eq!(monitor_from_key(3, true), InputMonitor::On);
        assert_eq!(monitor_from_key(99, true), InputMonitor::On); // clamped to the enum's range
        assert_eq!(monitor_from_key(-5, true), InputMonitor::Off);
    }

    // iss152_choosing_an_input_asks_for_external_input_only (tests/Iss152Tests.inc)
    #[test]
    fn choosing_an_input_asks_for_external_input_only() {
        use RecordSource::*;
        assert!(asks_external_input_only(2, 0, PostEq));
        assert!(asks_external_input_only(2, 3, ExternalAndMixer));
        assert!(asks_external_input_only(2, 0, PostTrack));
        assert!(!asks_external_input_only(2, 0, ExternalInput)); // already
        assert!(!asks_external_input_only(2, -1, PostEq)); // "(none)"
        assert!(!asks_external_input_only(0, 0, PostEq)); // the Master: no record arm
        // but only on the change from no input to an input (live check 190ew)
        assert!(asks_external_input_only_on_change(2, -1, 0, PostEq));
        assert!(!asks_external_input_only_on_change(2, 0, 3, PostEq));
        assert!(!asks_external_input_only_on_change(2, -1, -1, PostEq));
    }

    // issue11d_arm_click_arms_at_once_like_fl (tests/Issue11cTests.inc; MixFx190toTests.inc round 190to)
    #[test]
    fn arm_click_arms_at_once_like_fl() {
        assert_eq!(arm_click(1, false), ArmClick::Arm); // insert without (or with) an input: armed at once
        assert_eq!(arm_click(1, true), ArmClick::Disarm);
        assert_eq!(arm_click(126, false), ArmClick::Arm);
        assert_eq!(arm_click(0, false), ArmClick::Arm); // the Master has its arm too
        assert_eq!(arm_click(-1, true), ArmClick::None);
        assert_eq!(arm_click(-1, false), ArmClick::None);
    }

    #[test]
    fn taps_copy_only_matching_blocks_within_capacity() {
        let mut taps: Vec<Tap> = (0..MAX_TAPS).map(|_| Tap::default()).collect();
        taps[0].track = 2;
        taps[0].point = record_source_to_int(RecordSource::PostEq);
        taps[1].track = 2;
        taps[1].point = record_source_to_int(RecordSource::PostTrack);
        taps[2].track = 3;
        taps[2].point = record_source_to_int(RecordSource::PostEq);

        let l = [0.25f32; 4];
        let r = [-0.5f32; 4];
        tap_block(&mut taps, 2, RecordSource::PostEq, &l, &r, 10, 4);
        assert_eq!(&taps[0].data[10..14], &l);
        assert_eq!(&taps[0].data[TAP_CAPACITY + 10..TAP_CAPACITY + 14], &r);
        assert!(taps[2].data.iter().all(|&x| x == 0.0)); // another insert: untouched

        assert_eq!(tapped_points(&taps, 2), (1 << 3) | (1 << 5)); // PostEq (3) and PostTrack (5)
        assert_eq!(tapped_points(&taps, 9), 0);

        // a block past the buffer capacity is lost (the C++ guard), and non-matching taps refuse
        tap_block(&mut taps, 2, RecordSource::PostEq, &l, &r, TAP_CAPACITY as i32 - 2, 4);
        assert_eq!(taps[0].data[TAP_CAPACITY - 2], 0.0);
        assert_eq!(taps[0].tap_destination(2, RecordSource::PostEq, TAP_CAPACITY as i32 - 2, 4), None);
        assert_eq!(taps[0].tap_destination(2, RecordSource::PostEq, 10, 4), Some(10));
        assert_eq!(taps[0].tap_destination(3, RecordSource::PostEq, 10, 4), None);

        // a default tap's track is -1, so the loop over taps matches a query for -1 at its
        // default point 0 (the C++ LiveInput guards this with tapCount == 0 instead)
        assert_eq!(tapped_points(&[Tap::default()], -1), 1 << 0);
        assert_eq!(tapped_points(&[Tap::default()], 2), 0);
    }
}
