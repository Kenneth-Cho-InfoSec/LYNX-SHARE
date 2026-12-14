//! The laws of FL's Sampler page (Channel settings › Sampler). Port of `core/SamplerPage.h`.
//!
//! The page's controls apply these to the channel's [`SamplerSettings`]; the JUCE widgets and their
//! drawing stay with the host. [`crate::render::RenderHost`] is where a host plugs its final draw calls.

use crate::copy_name;
use lynx_core::song::channel::{ChannelDef, SamplerSettings};
use lynx_core::song::values::StretchMethod;
use lynx_core::song::Song;

// ---- Time stretching -------------------------------------------------------------------------------------------

/// MUL's factor: 2^(v / 10000) (FL's StretchMulWheel, -20000…20000).
pub fn mul_factor(mul: i32) -> f64 {
    2f64.powf(mul.clamp(-20000, 20000) as f64 / 10000.0)
}

/// MUL's value text: the factor in percent with two decimals ("105.70%").
pub fn mul_text(mul: i32) -> String {
    format!("{:.2}%", mul_factor(mul) * 100.0)
}

/// The TIME knob (beats): the length without MUL's factor.
pub fn stretch_time(s: &SamplerSettings) -> f32 {
    if s.stretch_beats <= 0.0 { 0.0 } else { (s.stretch_beats as f64 / mul_factor(s.stretch_mul)) as f32 }
}

/// TIME turned: the sample lasts `time_beats` × MUL's factor (0 = no stretch length).
pub fn set_stretch_time(s: &mut SamplerSettings, time_beats: f32) {
    s.stretch_beats = if time_beats <= 0.0 { 0.0 } else { (time_beats as f64 * mul_factor(s.stretch_mul)).min(4096.0) as f32 };
}

/// MUL turned: TIME stays, the length follows the factor; without a TIME, the sample's own length
/// (`sample_beats`) times the factor.
pub fn set_stretch_mul(s: &mut SamplerSettings, mul: i32, sample_beats: f64) {
    let mul = mul.clamp(-20000, 20000);
    let time = stretch_time(s);
    s.stretch_mul = mul;
    if time > 0.0 {
        set_stretch_time(s, time);
    } else if mul != 0 && sample_beats > 0.0 {
        s.stretch_beats = (sample_beats * mul_factor(mul)).min(4096.0) as f32;
    }
}

/// The Mode list: FL's list as LYNX has it (Resample and LYNX's own engines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeItem {
    pub name: &'static str,
    pub header: bool,
    pub keep_pitch: bool,
    pub method: StretchMethod,
}

pub const MODE_ITEMS: [ModeItem; 11] = [
    ModeItem { name: "Realtime", header: true, keep_pitch: false, method: StretchMethod::General },
    ModeItem { name: "Resample", header: false, keep_pitch: false, method: StretchMethod::General },
    ModeItem { name: "Stretch engine", header: true, keep_pitch: true, method: StretchMethod::General },
    ModeItem { name: "General", header: false, keep_pitch: true, method: StretchMethod::General },
    ModeItem { name: "Drums / transients", header: false, keep_pitch: true, method: StretchMethod::Transients },
    ModeItem { name: "Vocal / mono", header: false, keep_pitch: true, method: StretchMethod::Mono },
    ModeItem { name: "Warp (Ableton-style)", header: true, keep_pitch: true, method: StretchMethod::General },
    ModeItem { name: "Beats", header: false, keep_pitch: true, method: StretchMethod::Beats },
    ModeItem { name: "Tones", header: false, keep_pitch: true, method: StretchMethod::Tones },
    ModeItem { name: "Texture", header: false, keep_pitch: true, method: StretchMethod::Texture },
    ModeItem { name: "Complex", header: false, keep_pitch: true, method: StretchMethod::Complex },
];

pub const MODE_ITEM_COUNT: usize = MODE_ITEMS.len();

/// The list entry a channel shows (never a header).
pub fn mode_index(s: &SamplerSettings) -> i32 {
    if !s.keep_pitch {
        return 1;
    }
    for (i, item) in MODE_ITEMS.iter().enumerate() {
        if !item.header && item.keep_pitch && item.method == s.stretch_method {
            return i as i32;
        }
    }
    3
}

/// A pick in the Mode list.
pub fn select_mode(s: &mut SamplerSettings, index: i32) {
    if index < 0 || index as usize >= MODE_ITEM_COUNT {
        return;
    }
    let item = MODE_ITEMS[index as usize];
    if item.header {
        return;
    }
    s.keep_pitch = item.keep_pitch;
    if s.keep_pitch {
        s.stretch_method = item.method;
    }
}

/// FL switches the mode when the PITCH wheel is let go; while dragged (`released` false) the channel stays
/// in Resample.
pub fn release_stretch_pitch(s: &mut SamplerSettings) {
    if !s.keep_pitch && s.fl_stretch_pitch != 0 {
        s.keep_pitch = true;
        s.stretch_method = StretchMethod::General;
        s.fl_stretch_mode = 5;
    }
}

/// The PITCH knob: the channel's pitch moves with FL's stretch pitch, within ±24 st.
pub fn turn_stretch_pitch(s: &mut SamplerSettings, cents: i32, released: bool) {
    let cents = cents.clamp(-1200, 1200);
    let before = s.pitch;
    s.pitch = (s.pitch + (cents - s.fl_stretch_pitch) as f32 / 100.0).clamp(-24.0, 24.0);
    s.fl_stretch_pitch += ((s.pitch - before) * 100.0).round() as i32;
    if released && cents != 0 {
        release_stretch_pitch(s);
    }
}

// ---- Precomputed effects: SMP START and LENGTH ---------------------------------------------------------------

/// LENGTH (FL's SmpEndWheel, 0…16384, default 16384): the played part of what follows SMP START.
pub fn length_of(s: &SamplerSettings) -> f32 {
    let start = s.region_start.min(s.region_end).clamp(0.0, 1.0);
    if start >= 1.0 {
        return 1.0;
    }
    ((s.region_end.clamp(start, 1.0) - start) / (1.0 - start)).clamp(0.0, 1.0)
}

pub fn set_length(s: &mut SamplerSettings, length: f32) {
    let start = s.region_start.min(s.region_end).clamp(0.0, 1.0);
    s.region_start = start;
    s.region_end = (start + length.clamp(0.0, 1.0) * (1.0 - start)).clamp(start, 1.0);
}

/// SMP START moves the start; LENGTH is kept (FL's stored end is relative).
pub fn set_smp_start(s: &mut SamplerSettings, start: f32) {
    let length = length_of(s);
    s.region_start = start.clamp(0.0, 1.0);
    s.region_end = s.region_start;
    set_length(s, length);
}

// ---- Playback: loop START / END -------------------------------------------------------------------------------

/// The loop a channel shows: its own points, or the file's loop (inclusive frames; −1 = none).
pub fn shown_loop(s: &SamplerSettings, file_loop_start: i64, file_loop_end: i64) -> (i64, i64) {
    if s.has_loop_override() {
        return (s.loop_start, s.loop_end);
    }
    if file_loop_start >= 0 && file_loop_end > file_loop_start {
        return (file_loop_start, file_loop_end - 1);
    }
    (-1, -1)
}

/// START set to `frame` (of `frames`): clamped to the sample; an END before it (or none) moves to
/// START + 1. With `keep_length` (FL: Shift held) the whole loop moves, its length kept.
pub fn set_loop_start(s: &mut SamplerSettings, frame: i64, frames: i64, file_loop_start: i64, file_loop_end: i64, keep_length: bool) {
    let last = (frames - 1).max(0);
    let (mut a, mut b) = shown_loop(s, file_loop_start, file_loop_end);
    let frame = frame.clamp(0, last);
    if keep_length && a >= 0 && b > a {
        let mut d = frame - a;
        if b + d > last {
            d -= b + d - last;
        }
        a = (a + d).clamp(0, last);
        b = (b + d).clamp(0, last);
    } else {
        a = frame;
        if b < a {
            b = (a + 1).min(last);
        }
    }
    s.loop_start = a;
    s.loop_end = b;
}

/// END set to `frame`: never before START. With `keep_length` the loop moves as with START.
pub fn set_loop_end(s: &mut SamplerSettings, frame: i64, frames: i64, file_loop_start: i64, file_loop_end: i64, keep_length: bool) {
    let last = (frames - 1).max(0);
    let (mut a, mut b) = shown_loop(s, file_loop_start, file_loop_end);
    let frame = frame.clamp(0, last);
    if a < 0 {
        a = 0;
    }
    if keep_length && b > a {
        let mut d = frame - b;
        if a + d < 0 {
            d -= a + d;
        }
        a = (a + d).clamp(0, last);
        b = (b + d).clamp(0, last);
    } else {
        b = a.max(frame);
    }
    s.loop_start = a;
    s.loop_end = b;
}

// ---- Precomputed effects: CROSSFADE ---------------------------------------------------------------------------

/// CROSSFADE above 0 switches "Use loop points" on; on a sample with no loop it also loops the whole
/// sample (START 0, END the sample's end).
pub fn turn_crossfade(s: &mut SamplerSettings, value: i32, frames: i64, file_loop_start: i64, file_loop_end: i64) {
    let before = s.precompute.crossfade;
    s.precompute.crossfade = value.clamp(0, 2048);
    if s.precompute.crossfade <= 0 {
        return;
    }
    s.use_loop_points = true;
    let file_loop = file_loop_start >= 0 && file_loop_end > file_loop_start;
    if before <= 0 && frames > 1 && !s.has_loop_override() && !file_loop {
        s.loop_start = 0;
        s.loop_end = frames - 1;
    }
}

// ---- Content / Declicking mode --------------------------------------------------------------------------------

/// FL's DeclickModeSelect items, in FL's order.
pub const DECLICK_MODE_NAMES: [&str; 6] = [
    "Out only (no bleeding)",
    "Transient (no bleeding)",
    "Transient (bleeding)",
    "Generic (bleeding)",
    "Smooth (bleeding)",
    "Crossfade (bleeding)",
];

/// The cut release of each mode, ms (FL's declicker table).
pub const DECLICK_RELEASE_MS: [f64; 6] = [10.0, 10.0, 20.0, 20.0, 100.0, 200.0];

/// FL's Content flags as the .flp 0x8F word.
pub fn content_flags(s: &SamplerSettings) -> i32 {
    (s.resample_on_load as i32)
        | (s.load_regions as i32) << 1
        | (s.load_slice_markers as i32) << 2
        | (s.use_loop_points as i32) << 3
        | (s.keep_on_disk as i32) << 8
}

pub fn set_content_flags(s: &mut SamplerSettings, flags: i32) {
    s.resample_on_load = flags & 1 != 0;
    s.load_regions = flags & 2 != 0;
    s.load_slice_markers = flags & 4 != 0;
    s.use_loop_points = flags & 8 != 0;
    s.keep_on_disk = flags & 0x100 != 0;
}

/// "Resample" is enabled only for a sample that does not already play at the project's rate.
pub fn resample_available(has_sample: bool, sample_rate: f64, project_rate: f64) -> bool {
    has_sample && sample_rate > 0.0 && project_rate > 0.0 && (sample_rate - project_rate).abs() > 0.5
}

pub fn load_regions_available(has_sample: bool, has_regions: bool) -> bool {
    has_sample && has_regions
}

pub fn load_slice_markers_available(has_sample: bool, has_slice_markers: bool) -> bool {
    has_sample && has_slice_markers
}

/// The number in the waveform's bottom-right box: the bit depth, 32 once precomputed. 0 = no box.
pub fn bit_depth_shown(file_bits: i32, precomputed: bool) -> i32 {
    if precomputed { 32 } else { file_bits.max(0) }
}

/// FL's hint over the waveform: "44100Hz, 16Bit int stereo, 0:263, in RAM".
pub fn sample_summary(sample_rate: f64, bits: i32, float_data: bool, stereo: bool, seconds: f64, on_disk: bool) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as i64;
    format!(
        "{}Hz, {}Bit {} {}, {}:{:03}, {}",
        sample_rate.round() as i64,
        bits.max(0),
        if float_data { "float" } else { "int" },
        if stereo { "stereo" } else { "mono" },
        ms / 1000,
        ms % 1000,
        if on_disk { "on disk" } else { "in RAM" }
    )
}

/// The waveform's right-click menu, in FL's order. `text` None = a separator line; `have` = whether
/// LYNX performs it (the page shows only those and keeps FL's lines between the groups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaveMenuEntry {
    pub text: Option<&'static str>,
    pub have: bool,
    pub shortcut: &'static str,
}

const fn item(text: &'static str) -> WaveMenuEntry {
    WaveMenuEntry { text: Some(text), have: true, shortcut: "" }
}
const fn item_key(text: &'static str, shortcut: &'static str) -> WaveMenuEntry {
    WaveMenuEntry { text: Some(text), have: true, shortcut }
}
const fn no(text: &'static str) -> WaveMenuEntry {
    WaveMenuEntry { text: Some(text), have: false, shortcut: "" }
}
const fn line() -> WaveMenuEntry {
    WaveMenuEntry { text: None, have: true, shortcut: "" }
}

pub fn wave_menu() -> Vec<WaveMenuEntry> {
    vec![
        item("Reload"),
        item("Save as..."),
        item("Locate file"),
        item_key("Copy audio to clipboard", "Ctrl+C"),
        item_key("Paste audio from clipboard", "Ctrl+V"),
        line(),
        item_key("Edit in audio editor", "Ctrl+E"),
        item("Edit in pitch corrector"),
        item("Edit in time warper"),
        line(),
        item("Open in new sampler channel"),
        item("Open in new Fruity Granulizer channel"),
        item("Open in new Fruity Slicer channel"),
        no("Open in new Fruity Slicer 2 channel"),
        item("Open in new Slicex channel"),
        line(),
        item("Detect tempo"),
        item("Get properties"),
        line(),
        item("Spectrum view"),
        item("Multichannel waveform view"),
    ]
}

/// The two global view switches (kept with the UI settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaveViews {
    pub spectrum: bool,
    pub multichannel: bool,
}

/// "Open in new ... channel" names the new channel after the sample, " #n" when that name is taken.
pub fn open_in_new_channel_name(song: &Song, sample_name: &str) -> String {
    let taken = |name: &str| song.channels.iter().any(|c| c.name == name);
    if !taken(sample_name) { sample_name.to_owned() } else { copy_name::next(sample_name, taken) }
}

/// Remove sample: FL clears the sample and renames the channel "Sampler".
pub fn remove_sample(d: &mut ChannelDef) {
    d.sample_path.clear();
    d.zones.clear();
    d.sampler.slices.clear();
    d.sampler.loop_start = -1;
    d.sampler.loop_end = -1;
    d.name = "Sampler".into();
}

/// FL greys "Keep on disk" while a loop plays (a streamed sample can't loop).
pub fn keep_on_disk_available(s: &SamplerSettings, sample_has_loop: bool) -> bool {
    !(s.use_loop_points && (sample_has_loop || s.has_loop_override()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sampler() -> SamplerSettings {
        SamplerSettings::default()
    }

    #[test]
    fn mul_factor_and_text() {
        assert_eq!(mul_factor(0), 1.0);
        assert!((mul_factor(10000) - 2.0).abs() < 1e-9);
        assert!((mul_factor(-10000) - 0.5).abs() < 1e-9);
        assert_eq!(mul_factor(30000), mul_factor(20000)); // clamped
        assert_eq!(mul_text(0), "100.00%");
        assert_eq!(mul_text(1000), "107.18%");
        // FlFix190eyTests.inc (SMP-5)
        assert_eq!(mul_text(800), "105.70%");
        assert_eq!(mul_text(1600), "111.73%");
        assert_eq!(mul_text(-1600), "89.50%");
        assert_eq!(mul_text(10000), "200.00%");
    }

    #[test]
    fn stretch_time_and_mul_round_trip() {
        let mut s = sampler();
        set_stretch_mul(&mut s, 10000, 0.0); // ×2, no time, no sample length: no length
        assert_eq!(s.stretch_beats, 0.0);
        set_stretch_time(&mut s, 4.0); // TIME 4 beats at ×2 = 8 stored
        assert!((s.stretch_beats - 8.0).abs() < 1e-5);
        assert!((stretch_time(&s) - 4.0).abs() < 1e-5);
        set_stretch_mul(&mut s, 0, 0.0); // TIME kept, MUL back to 1
        assert_eq!(s.stretch_mul, 0);
        assert!((stretch_time(&s) - 4.0).abs() < 1e-5);
        assert!((s.stretch_beats - 4.0).abs() < 1e-5);
        s.stretch_beats = 0.0;
        set_stretch_mul(&mut s, 10000, 3.0); // no TIME: the sample's length × 2
        assert!((s.stretch_beats - 6.0).abs() < 1e-5);
    }

    #[test]
    fn stretch_pitch_moves_the_channel_pitch_and_releases_to_general() {
        let mut s = sampler();
        s.keep_pitch = false;
        turn_stretch_pitch(&mut s, 100, false); // +1 st while dragged: stays Resample
        assert!((s.pitch - 1.0).abs() < 1e-5);
        assert!(!s.keep_pitch);
        turn_stretch_pitch(&mut s, 100, true); // released: switches to General
        assert!(s.keep_pitch);
        assert_eq!(s.stretch_method, StretchMethod::General);
        assert_eq!(s.fl_stretch_mode, 5);
        s.pitch = 23.9;
        turn_stretch_pitch(&mut s, 1200, false); // clamped to +24 st
        assert!((s.pitch - 24.0).abs() < 1e-4);

        // Pitch190udTests.inc: the drag shows the pitch, the release switches the mode
        let mut d = sampler();
        turn_stretch_pitch(&mut d, 300, false);
        assert!(!d.keep_pitch && d.fl_stretch_pitch == 300);
        assert!((d.pitch - 3.0).abs() < 1e-5);
        turn_stretch_pitch(&mut d, 500, false);
        assert!(!d.keep_pitch && d.fl_stretch_pitch == 500);
        assert!((d.pitch - 5.0).abs() < 1e-5);
        turn_stretch_pitch(&mut d, 500, true); // releaseStretchPitch
        assert!(d.keep_pitch && d.stretch_method == StretchMethod::General && d.fl_stretch_mode == 5);
        let mut back = sampler();
        turn_stretch_pitch(&mut back, 200, false);
        turn_stretch_pitch(&mut back, 0, false);
        turn_stretch_pitch(&mut back, 0, true); // back at 0: the mode stays
        assert!(!back.keep_pitch);
        let mut notch = sampler();
        turn_stretch_pitch(&mut notch, 100, true); // a notch: at once
        assert!(notch.keep_pitch);
    }

    #[test]
    fn length_is_relative_to_the_start() {
        let mut s = sampler();
        s.region_start = 0.25;
        s.region_end = 0.5;
        assert!((length_of(&s) - 1.0 / 3.0).abs() < 1e-5);
        set_length(&mut s, 0.5); // half of what follows 0.25
        assert!((s.region_end - 0.625).abs() < 1e-6);
        set_smp_start(&mut s, 0.5); // start moves, length kept
        assert!((s.region_start - 0.5).abs() < 1e-6);
        assert!((length_of(&s) - 0.5).abs() < 1e-6);
        s.region_start = 1.0;
        s.region_end = 1.0;
        assert_eq!(length_of(&s), 1.0);
    }

    #[test]
    fn loop_points_clamp_and_move_together() {
        let mut s = sampler();
        set_loop_start(&mut s, 10, 100, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (10, 11)); // END followed START
        set_loop_end(&mut s, 50, 100, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (10, 50));
        // Shift: the whole loop moves, kept inside the sample
        set_loop_start(&mut s, 20, 100, -1, -1, true);
        assert_eq!((s.loop_start, s.loop_end), (20, 60));
        set_loop_start(&mut s, 90, 100, -1, -1, true); // the end would pass the sample: the move shrinks
        assert_eq!((s.loop_start, s.loop_end), (59, 99));
        set_loop_end(&mut s, 0, 100, -1, -1, true);
        assert_eq!((s.loop_start, s.loop_end), (0, 40));
        // END is never before START
        let mut t = sampler();
        set_loop_start(&mut t, 10, 100, -1, -1, false);
        set_loop_end(&mut t, 5, 100, -1, -1, false);
        assert_eq!(t.loop_end, 10);
    }

    #[test]
    fn shown_loop_prefers_the_channel_override() {
        let mut s = sampler();
        assert_eq!(shown_loop(&s, 10, 20), (10, 19)); // the file's loop is exclusive at the end
        assert_eq!(shown_loop(&s, -1, -1), (-1, -1));
        s.loop_start = 3;
        s.loop_end = 7;
        assert_eq!(shown_loop(&s, 10, 20), (3, 7));
    }

    #[test]
    fn crossfade_switches_loop_points_on() {
        let mut s = sampler();
        s.loop_start = 5;
        s.loop_end = 6;
        turn_crossfade(&mut s, 500, 1000, -1, -1);
        assert_eq!(s.precompute.crossfade, 500);
        assert!(s.use_loop_points);
        assert_eq!((s.loop_start, s.loop_end), (5, 6)); // an override stays
        let mut fresh = sampler();
        turn_crossfade(&mut fresh, 500, 1000, -1, -1);
        assert_eq!((fresh.loop_start, fresh.loop_end), (0, 999));
        turn_crossfade(&mut fresh, 0, 1000, -1, -1);
        assert_eq!(fresh.precompute.crossfade, 0);
        turn_crossfade(&mut fresh, 3000, 1000, -1, -1);
        assert_eq!(fresh.precompute.crossfade, 2048);

        // FlFix190eyTests.inc (SMP-4): a loopless sample loops all of it, once
        let mut all = sampler();
        all.use_loop_points = false;
        turn_crossfade(&mut all, 300, 44100, -1, -1);
        assert!(all.use_loop_points && all.precompute.crossfade == 300);
        assert_eq!((all.loop_start, all.loop_end), (0, 44099));
        all.loop_end = 20000;
        turn_crossfade(&mut all, 500, 44100, -1, -1); // keeps the loop as it is now
        assert_eq!((all.loop_start, all.loop_end), (0, 20000));
        turn_crossfade(&mut all, 0, 44100, -1, -1); // back to 0: the switch and the loop stay
        assert!(all.use_loop_points && all.precompute.crossfade == 0 && all.loop_end == 20000);
        // the file's own loop: no loop knob points are made
        let mut file = sampler();
        turn_crossfade(&mut file, 300, 44100, 1000, 5000);
        assert!(file.use_loop_points && !file.has_loop_override());
        // loop knob points already set: kept
        let mut knob = sampler();
        knob.loop_start = 100;
        knob.loop_end = 900;
        turn_crossfade(&mut knob, 300, 44100, -1, -1);
        assert_eq!((knob.loop_start, knob.loop_end), (100, 900));
    }

    #[test]
    fn content_flags_round_trip() {
        let mut s = sampler();
        s.resample_on_load = true;
        s.load_slice_markers = true;
        s.use_loop_points = true;
        s.keep_on_disk = true;
        let flags = content_flags(&s);
        assert_eq!(flags, 1 | 2 | 4 | 8 | 0x100); // load regions is on by default
        let mut t = sampler();
        set_content_flags(&mut t, flags);
        assert_eq!(t.resample_on_load, s.resample_on_load);
        assert_eq!(t.load_slice_markers, s.load_slice_markers);
        assert_eq!(t.use_loop_points, s.use_loop_points);
        assert_eq!(t.keep_on_disk, s.keep_on_disk);
        assert!(t.load_regions);
    }

    #[test]
    fn availability_and_display_helpers() {
        // FlFix190eyTests.inc (SMP-1, SMP-2)
        assert!(!resample_available(true, 44100.0, 44100.0));
        assert!(resample_available(true, 48000.0, 44100.0));
        assert!(resample_available(true, 44100.0, 48000.0));
        assert!(!resample_available(false, 48000.0, 44100.0));
        assert!(!load_regions_available(false, true));
        assert!(!load_slice_markers_available(false, true));
        assert!(!resample_available(false, 44100.0, 44100.0));
        assert!(!resample_available(true, 44100.0, 44100.0));
        assert!(load_regions_available(true, true));
        assert!(!load_regions_available(true, false));
        assert!(!load_slice_markers_available(true, false));
        assert!(load_slice_markers_available(true, true));
        assert_eq!(bit_depth_shown(16, false), 16);
        assert_eq!(bit_depth_shown(24, false), 24);
        assert_eq!(bit_depth_shown(16, true), 32);
        assert_eq!(bit_depth_shown(0, false), 0);
        assert_eq!(bit_depth_shown(-3, false), 0);
        assert_eq!(sample_summary(44100.0, 16, false, true, 0.263, false), "44100Hz, 16Bit int stereo, 0:263, in RAM");
        assert_eq!(sample_summary(48000.0, 32, true, false, 51.0634, true), "48000Hz, 32Bit float mono, 51:063, on disk");
        assert_eq!(sample_summary(48000.0, 32, true, false, 1.5, true), "48000Hz, 32Bit float mono, 1:500, on disk");
        assert!(keep_on_disk_available(&sampler(), false));
        let mut s = sampler();
        s.use_loop_points = true;
        assert!(!keep_on_disk_available(&s, true));
        assert!(keep_on_disk_available(&s, false));
    }

    #[test]
    fn mode_list_is_never_a_header() {
        let mut s = sampler();
        assert_eq!(mode_index(&s), 1); // Resample
        s.keep_pitch = true;
        s.stretch_method = StretchMethod::Mono;
        assert_eq!(mode_index(&s), 5);
        select_mode(&mut s, 0); // a header: no change
        assert!(s.keep_pitch);
        select_mode(&mut s, 1); // Resample
        assert!(!s.keep_pitch);
        select_mode(&mut s, 99);
        assert!(!s.keep_pitch);
        select_mode(&mut s, 7); // Beats
        assert!(s.keep_pitch);
        assert_eq!(s.stretch_method, StretchMethod::Beats);
        s.stretch_method = StretchMethod::Complex;
        assert_eq!(mode_index(&s), 10);
    }

    #[test]
    fn new_channel_names_follow_the_sample() {
        let mut song = Song::default();
        song.channels.clear();
        assert_eq!(open_in_new_channel_name(&song, "Basic 808 Clap"), "Basic 808 Clap");
        let mut c = ChannelDef { name: "Basic 808 Clap".into(), ..Default::default() };
        song.channels.push(c.clone());
        assert_eq!(open_in_new_channel_name(&song, "Kick"), "Kick");
        assert_eq!(open_in_new_channel_name(&song, "Basic 808 Clap"), "Basic 808 Clap #2");
        c.name = "Basic 808 Clap #2".into();
        song.channels.push(c);
        assert_eq!(open_in_new_channel_name(&song, "Basic 808 Clap"), "Basic 808 Clap #3");
    }

    #[test]
    fn remove_sample_clears_it_and_renames() {
        let mut d = ChannelDef::default();
        d.name = "Kick".into();
        d.sample_path = "/x.wav".into();
        d.zones.push(Default::default());
        d.sampler.slices = vec![0.5];
        d.sampler.loop_start = 4;
        d.sampler.loop_end = 9;
        d.sampler.use_loop_points = false;
        remove_sample(&mut d);
        assert_eq!(d.name, "Sampler");
        assert!(d.sample_path.is_empty() && d.zones.is_empty() && d.sampler.slices.is_empty());
        assert_eq!((d.sampler.loop_start, d.sampler.loop_end), (-1, -1));
        assert!(!d.sampler.use_loop_points); // FL keeps the mode and loop switch
    }

    // ---- tests/Sampler190dhTests.inc ---------------------------------------------------------------------------

    #[test]
    fn sampler190dh_loop_knobs() {
        let mut s = sampler();
        assert_eq!(shown_loop(&s, -1, -1), (-1, -1));
        assert_eq!(shown_loop(&s, 100, 201), (100, 200)); // the file's end is exclusive
        set_loop_start(&mut s, 300, 1000, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (300, 301));
        set_loop_end(&mut s, 800, 1000, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (300, 800));
        set_loop_end(&mut s, 100, 1000, -1, -1, false);
        assert_eq!(s.loop_end, 300);
        set_loop_end(&mut s, 800, 1000, -1, -1, false);
        set_loop_start(&mut s, 900, 1000, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (900, 901));
        set_loop_start(&mut s, 5000, 1000, -1, -1, false);
        assert_eq!((s.loop_start, s.loop_end), (999, 999));
        // Shift: the loop moves, its length kept, inside the sample
        s.loop_start = 200;
        s.loop_end = 400;
        set_loop_start(&mut s, 700, 1000, -1, -1, true);
        assert_eq!((s.loop_start, s.loop_end), (700, 900));
        set_loop_end(&mut s, 1500, 1000, -1, -1, true);
        assert_eq!((s.loop_start, s.loop_end), (799, 999));
        // from the file's loop: the first turn copies it, then edits it
        let mut f = sampler();
        set_loop_end(&mut f, 500, 1000, 100, 201, false);
        assert_eq!((f.loop_start, f.loop_end), (100, 500));
    }

    #[test]
    fn sampler190dh_time_stretching_values() {
        let mut s = sampler();
        assert_eq!(stretch_time(&s), 0.0);
        set_stretch_time(&mut s, 4.0);
        assert_eq!(s.stretch_beats, 4.0);
        assert_eq!(stretch_time(&s), 4.0);
        set_stretch_mul(&mut s, 10000, 0.0); // ×2
        assert!((s.stretch_beats - 8.0).abs() < 1e-5);
        assert!((stretch_time(&s) - 4.0).abs() < 1e-5);
        assert_eq!(s.stretch_mul, 10000);
        set_stretch_mul(&mut s, -20000, 0.0); // ×0.25
        assert!((s.stretch_beats - 1.0).abs() < 1e-5);
        set_stretch_time(&mut s, 8.0);
        assert!((s.stretch_beats - 2.0).abs() < 1e-5);
        set_stretch_mul(&mut s, 99999, 0.0);
        assert_eq!(s.stretch_mul, 20000);
        // MUL without a TIME: the sample's own length times the factor
        let mut m = sampler();
        set_stretch_mul(&mut m, 10000, 3.0);
        assert!((m.stretch_beats - 6.0).abs() < 1e-5);
        set_stretch_time(&mut m, 0.0);
        assert_eq!(m.stretch_beats, 0.0);

        // PITCH: FL's stretch pitch inside the channel's pitch
        let mut p = sampler();
        p.pitch = 2.0;
        turn_stretch_pitch(&mut p, 300, true);
        assert_eq!(p.fl_stretch_pitch, 300);
        assert!((p.pitch - 5.0).abs() < 1e-5);
        assert!(p.keep_pitch && p.fl_stretch_mode == 5 && p.stretch_method == StretchMethod::General);
        turn_stretch_pitch(&mut p, -1500, true);
        assert_eq!(p.fl_stretch_pitch, -1200);
        assert!((p.pitch - (-10.0)).abs() < 1e-4);
        let mut z = sampler();
        turn_stretch_pitch(&mut z, 0, true); // back at 0 in Resample: the mode stays
        assert!(!z.keep_pitch);
        z.keep_pitch = true;
        z.stretch_method = StretchMethod::Mono;
        turn_stretch_pitch(&mut z, 100, true);
        assert_eq!(z.stretch_method, StretchMethod::Mono);
        assert_eq!(z.fl_stretch_mode, 0); // a stretch mode is kept

        // the Mode list: every non-header entry shows itself
        assert_eq!(MODE_ITEMS[mode_index(&sampler()) as usize].name, "Resample");
        let mut k = sampler();
        for i in 0..MODE_ITEM_COUNT as i32 {
            select_mode(&mut k, i);
            if !MODE_ITEMS[i as usize].header {
                assert_eq!(mode_index(&k), i);
            }
        }
        select_mode(&mut k, 1);
        assert!(!k.keep_pitch);
    }

    #[test]
    fn sampler190dh_content_flags() {
        let mut d = sampler();
        assert_eq!(content_flags(&d), 2 | 8); // load regions + use loop points
        d.use_loop_points = false;
        assert_eq!(content_flags(&d), 2);
        set_content_flags(&mut d, 0x10B);
        assert!(d.keep_on_disk && d.resample_on_load && d.load_regions && d.use_loop_points && !d.load_slice_markers);
        let k = sampler();
        assert!(keep_on_disk_available(&k, false) && !keep_on_disk_available(&k, true));
        let mut k = k;
        k.use_loop_points = false;
        assert!(keep_on_disk_available(&k, true));
    }

    #[test]
    fn sampler190dh_smp_start_and_length() {
        let mut s = sampler();
        assert_eq!(length_of(&s), 1.0);
        set_length(&mut s, 0.5);
        assert_eq!(s.region_start, 0.0);
        assert!((s.region_end - 0.5).abs() < 1e-6);
        set_smp_start(&mut s, 0.5);
        assert!((s.region_start - 0.5).abs() < 1e-6);
        assert!((s.region_end - 0.75).abs() < 1e-6);
        assert!((length_of(&s) - 0.5).abs() < 1e-6);
        set_smp_start(&mut s, 1.0);
        assert_eq!(s.region_end, 1.0);
        assert_eq!(length_of(&s), 1.0);
    }

    #[test]
    fn wave_menu_keeps_fl_s_order_and_drops_dead_items() {
        let menu = wave_menu();
        // FlFix190eyTests.inc / FlFacts190gwTests.inc: FL's menu top to bottom (SMP-7), separators as "-"
        let fl = [
            "Reload", "Save as...", "Locate file", "Copy audio to clipboard", "Paste audio from clipboard", "-",
            "Edit in audio editor", "Edit in pitch corrector", "Edit in time warper", "-",
            "Open in new sampler channel", "Open in new Fruity Granulizer channel", "Open in new Fruity Slicer channel",
            "Open in new Fruity Slicer 2 channel", "Open in new Slicex channel", "-", "Detect tempo", "Get properties", "-",
            "Spectrum view", "Multichannel waveform view",
        ];
        let texts: Vec<&str> = menu.iter().map(|e| e.text.unwrap_or("-")).collect();
        assert_eq!(texts, fl);
        // what LYNX performs (the rest is left out of the menu, no dead stubs)
        let have = [
            "Reload", "Save as...", "Locate file", "Copy audio to clipboard", "Paste audio from clipboard",
            "Edit in audio editor", "Edit in pitch corrector", "Edit in time warper", "Open in new sampler channel",
            "Open in new Fruity Granulizer channel", "Open in new Fruity Slicer channel", "Open in new Slicex channel",
            "Detect tempo", "Get properties", "Spectrum view", "Multichannel waveform view",
        ];
        let shown: Vec<&str> = menu.iter().filter(|e| e.have).filter_map(|e| e.text).collect();
        assert_eq!(shown, have);
        assert!(!shown.contains(&"Open in new Fruity Slicer 2 channel"));
        assert_eq!(menu.iter().filter(|e| e.text.is_none()).count(), 4);
        assert_eq!(menu.iter().find(|e| e.text == Some("Copy audio to clipboard")).unwrap().shortcut, "Ctrl+C");
        assert_eq!(menu.iter().find(|e| e.text == Some("Edit in audio editor")).unwrap().shortcut, "Ctrl+E");
        // both view switches are global and off by default (FlFacts190gw)
        let views = WaveViews::default();
        assert!(!views.spectrum && !views.multichannel);
    }

    #[test]
    fn declick_mode_names_are_fls_in_order() {
        // Sampler190dhTests.inc: FL's DeclickModeSelect, six items in FL's order
        assert_eq!(
            DECLICK_MODE_NAMES,
            [
                "Out only (no bleeding)",
                "Transient (no bleeding)",
                "Transient (bleeding)",
                "Generic (bleeding)",
                "Smooth (bleeding)",
                "Crossfade (bleeding)"
            ]
        );
        assert_eq!(DECLICK_RELEASE_MS, [10.0, 10.0, 20.0, 20.0, 100.0, 200.0]);
    }
}
