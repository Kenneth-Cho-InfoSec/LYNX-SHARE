//! The laws of FL's Sampler page (Channel settings › Sampler) that the page's controls apply, kept apart from the UI
//! so they can be tested. Port of `core/SamplerPage.h`.
//!
//! FL facts: FLEngine_x64.dll handlers of TChanForm (headless Ghidra, read-only; notes in
//! /mnt/e/lynx-work/sampler190dh/FL-FACTS.md), form resource TPluginForm.SmpSheet (rea190bc dfm dump), REA rounds 3,
//! 167h and 181b.

use lynx_core::song::{ChannelDef, SamplerSettings, Song, StretchMethod};

// ---- Time stretching ----

/// MUL's factor: 2^(v / 10000) (FL's StretchMulWheel, -20000…20000; REA round 3 §5.1).
pub fn mul_factor(mul: i32) -> f64 {
    2.0f64.powf(mul.clamp(-20000, 20000) as f64 / 10000.0)
}

/// MUL's value text (live check 190ew SMP-5: FL's hint reads "Time stretch (multiplicator): 105.70%"): the factor in
/// percent with two decimals.
pub fn mul_text(mul: i32) -> String {
    format!("{:.2}%", mul_factor(mul) * 100.0)
}

/// The TIME knob (beats): the length without MUL's factor (`SamplerSettings::stretch_beats` is TIME × factor).
pub fn stretch_time(s: &SamplerSettings) -> f32 {
    if s.stretch_beats <= 0.0 { 0.0 } else { (s.stretch_beats as f64 / mul_factor(s.stretch_mul)) as f32 }
}

/// TIME turned: the sample lasts time × MUL's factor (0 = no stretch length).
pub fn set_stretch_time(s: &mut SamplerSettings, time_beats: f32) {
    s.stretch_beats = if time_beats <= 0.0 { 0.0 } else { (time_beats as f64 * mul_factor(s.stretch_mul)).min(4096.0) as f32 };
}

/// MUL turned: TIME stays, the length follows the factor. Without a TIME FL stretches the sample itself by the factor
/// (REA round 3 §5.1); LYNX's length is in beats, so that is the sample's own length at the project tempo
/// (`sampleBeats`, as the .flp import does it) times the factor. MUL back at 0 with no TIME: no length.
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

/// The Mode list. FL 2026 lists Realtime (Resample, Stretch, Stretch Pro), Elastique (e3 generic, e3 mono), Special
/// (Slice stretch, Slice map) and Legacy (Auto, e2 ×4) (REA round 181b, runtime shot). LYNX has none of those engines:
/// as in Tools › "Switch audio clip channels to" (round 181b, the user's decision) the list holds FL's Resample and
/// LYNX's own engines. An FL project's mode is kept (`fl_stretch_mode`) and goes back to the .flp while it maps to the
/// engine shown.
pub struct ModeItem {
    pub name: &'static str,
    /// a section caption
    pub header: bool,
    /// false: Resample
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
pub const MODE_ITEM_COUNT: i32 = MODE_ITEMS.len() as i32;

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

pub fn select_mode(s: &mut SamplerSettings, index: i32) {
    if index < 0 || index >= MODE_ITEM_COUNT {
        return;
    }
    let item = &MODE_ITEMS[index as usize];
    if item.header {
        return;
    }
    s.keep_pitch = item.keep_pitch;
    if s.keep_pitch {
        s.stretch_method = item.method;
    }
}

/// Time stretching › PITCH (FL's PitchShiftWheel, cents -1200…1200, default 0): FL's stretch pitch, kept in
/// `fl_stretch_pitch`. `SamplerSettings::pitch` holds the channel's whole pitch (the header's PITCH knob) with that
/// part in it, as the .flp import adds it, so a turn moves both by the same step. FL (StretchTimeWheelRelease
/// 0xf67130 for the PITCH wheel): in Resample mode a PITCH away from 0 switches the mode to Auto (FL mode 5) — LYNX's
/// General engine, FL's Auto on the way back to a .flp.
///
/// Round 190ud (issue #375): FL switches the mode when the wheel is let go (StretchTimeWheelRelease); while the knob
/// is dragged (`released` false) the channel stays in Resample, so a sounding note follows the pitch at once like the
/// header's PITCH knob (the mode switch builds the channel's instrument again, which ends its sounding notes). A
/// wheel notch, a typed value or a reset switches at once, as before.
pub fn release_stretch_pitch(s: &mut SamplerSettings) {
    if !s.keep_pitch && s.fl_stretch_pitch != 0 {
        s.keep_pitch = true;
        s.stretch_method = StretchMethod::General;
        s.fl_stretch_mode = 5;
    }
}

pub fn turn_stretch_pitch(s: &mut SamplerSettings, cents: i32, released: bool) {
    let cents = cents.clamp(-1200, 1200);
    let before = s.pitch;
    s.pitch = (s.pitch + (cents - s.fl_stretch_pitch) as f32 / 100.0).clamp(-24.0, 24.0);
    s.fl_stretch_pitch += ((s.pitch - before) * 100.0).round() as i32; // (what the ±24 st clamp let through)
    if released && cents != 0 {
        release_stretch_pitch(s);
    }
}

// ---- Precomputed effects: SMP START and LENGTH ----

/// LENGTH (FL's SmpEndWheel, 0…16384, default 16384): the played part of what follows SMP START (REA round 167h §2).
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

/// SMP START (FL's SmpStartWheel, 0…16384) moves the start; FL keeps LENGTH (its stored end is relative).
pub fn set_smp_start(s: &mut SamplerSettings, start: f32) {
    let length = length_of(s);
    s.region_start = start.clamp(0.0, 1.0);
    s.region_end = s.region_start;
    set_length(s, length);
}

// ---- Playback: loop START / END (FL's LoopStartWheel 0xf71a20 → FUN_01007150, LoopEndWheel 0xf71b50 → FUN_010074b0) ----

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

/// START set to `frame` (of `frames`): clamped to the sample; an END before it (or none) moves to START + 1. With
/// `keep_length` (FL: Shift held) the whole loop moves, its length kept, inside the sample.
pub fn set_loop_start(
    s: &mut SamplerSettings,
    frame: i64,
    frames: i64,
    file_loop_start: i64,
    file_loop_end: i64,
    keep_length: bool,
) {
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

/// END set to `frame`: never before START (FL: max(START, value)). With `keep_length` the loop moves as with START.
pub fn set_loop_end(
    s: &mut SamplerSettings,
    frame: i64,
    frames: i64,
    file_loop_start: i64,
    file_loop_end: i64,
    keep_length: bool,
) {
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

// ---- Precomputed effects: CROSSFADE (FL's FXAttackWheelChange 0xf66590) ----

/// CROSSFADE above 0 switches "Use loop points" on when it is off. Live check 190ew SMP-4: on a sample with no loop
/// (no loop knob points, no loop in the file) FL also sets END to the sample's end, START staying at 0, so the whole
/// sample loops (`frames` = the sample's length, 0 = unknown: no loop is made; the file's loop as `file_loop_start` /
/// `file_loop_end`, end exclusive, −1 = none).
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

// ---- Content / Declicking mode ----

/// FL's DeclickModeSelect items (form TPluginForm, in FL's order; .flp 0xD7 byte 0x53).
pub const DECLICK_MODE_NAMES: [&str; 6] = [
    "Out only (no bleeding)",
    "Transient (no bleeding)",
    "Transient (bleeding)",
    "Generic (bleeding)",
    "Smooth (bleeding)",
    "Crossfade (bleeding)",
];

/// The cut release of each mode, ms (FL's declicker table FUN_012c6ae0, REA round 167h §3; the sampler voice's
/// startCut).
pub const DECLICK_RELEASE_MS: [f64; 6] = [10.0, 10.0, 20.0, 20.0, 100.0, 200.0];

/// FL's Content flags as the .flp 0x8F word: bit 0 Resample, 1 Load regions, 2 Load ACID markers, 3 Use loop points,
/// 8 Keep on disk.
pub fn content_flags(s: &SamplerSettings) -> i32 {
    (s.resample_on_load as i32)
        | ((s.load_regions as i32) << 1)
        | ((s.load_slice_markers as i32) << 2)
        | ((s.use_loop_points as i32) << 3)
        | ((s.keep_on_disk as i32) << 8)
}

pub fn set_content_flags(s: &mut SamplerSettings, flags: i32) {
    s.resample_on_load = (flags & 1) != 0;
    s.load_regions = (flags & 2) != 0;
    s.load_slice_markers = (flags & 4) != 0;
    s.use_loop_points = (flags & 8) != 0;
    s.keep_on_disk = (flags & 0x100) != 0;
}

/// Live check 190ew SMP-1 / SMP-2: FL greys the whole Content box while no sample is loaded; "Resample" when the
/// sample already plays at the project's rate (enabled for a 48 kHz sample in a 44.1 kHz project, greyed for 44.1 kHz
/// ones); "Load regions" / "Load slice markers" when the file has no regions / no ACID slice markers.
pub fn resample_available(has_sample: bool, sample_rate: f64, project_rate: f64) -> bool {
    has_sample && sample_rate > 0.0 && project_rate > 0.0 && (sample_rate - project_rate).abs() > 0.5
}

pub fn load_regions_available(has_sample: bool, has_regions: bool) -> bool {
    has_sample && has_regions
}

pub fn load_slice_markers_available(has_sample: bool, has_slice_markers: bool) -> bool {
    has_sample && has_slice_markers
}

/// The number in the waveform's bottom-right box (live check 190ew SMP-7b): the sample's bit depth, "16" for a 16-bit
/// wav and "32" once FL has precomputed it (a crossfade or Normalize, any of the precomputed effects). 0 = no box.
pub fn bit_depth_shown(file_bits: i32, precomputed: bool) -> i32 {
    if precomputed {
        return 32;
    }
    file_bits.max(0)
}

/// FL's hint over the waveform (live check 190ew SMP-7): "44100Hz, 16Bit int stereo, 0:263, in RAM" — the rate, the
/// format, the length as seconds:milliseconds and where the sample is kept.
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

/// Remove sample (live check 190ew CTL-4): FL clears the sample and renames the channel "Sampler" without asking.
pub fn remove_sample(d: &mut ChannelDef) {
    d.sample_path.clear();
    d.zones.clear();
    d.sampler.slices.clear();
    d.sampler.loop_start = -1;
    d.sampler.loop_end = -1;
    d.name = "Sampler".to_string();
}

// ---- the waveform's menu and view switches (UI data) ----

/// One line of the waveform's right-click menu. `text` None = a separator line.
pub struct WaveMenuEntry {
    pub text: Option<&'static str>,
    /// whether LYNX performs it (the page shows only those, no dead stubs)
    pub have: bool,
    pub shortcut: &'static str,
}

/// The waveform's right-click menu (live check 190ew SMP-7, FL 2026 shot), in FL's order. `have` = whether LYNX
/// performs it; the page shows only those (no dead stubs) and keeps FL's lines between the groups. (The ones LYNX
/// leaves out are not marked for translation: they are never shown.)
pub fn wave_menu() -> Vec<WaveMenuEntry> {
    let e = |text, have: bool, shortcut| WaveMenuEntry { text: Some(text), have, shortcut };
    let line = || WaveMenuEntry { text: None, have: true, shortcut: "" };
    vec![
        e("Reload", true, ""),
        e("Save as...", true, ""),
        e("Locate file", true, ""),
        e("Copy audio to clipboard", true, "Ctrl+C"),
        e("Paste audio from clipboard", true, "Ctrl+V"),
        line(),
        e("Edit in audio editor", true, "Ctrl+E"),
        // round 190gw: FL's Newtone / Newtime with the sample (live check 190gu B3: on the Master); LYNX's own
        e("Edit in pitch corrector", true, ""),
        e("Edit in time warper", true, ""),
        line(),
        e("Open in new sampler channel", true, ""),
        e("Open in new Fruity Granulizer channel", true, ""),
        // round 190gk: Fruity Slicer / Slicex load it as their editors' Load does (REA 190fl: SBONewMenuClick
        // 0x11f8330, Tag 1 Fruity Slicer, 3 Slicex); LYNX has no Slicer 2
        e("Open in new Fruity Slicer channel", true, ""),
        e("Open in new Fruity Slicer 2 channel", false, ""),
        e("Open in new Slicex channel", true, ""),
        line(),
        e("Detect tempo", true, ""),
        // (round 190gk: the system's file properties, Windows only; REA 0x11f22a0)
        e("Get properties", true, ""),
        line(),
        // round 190gw (live check 190gu B3): FL's two global view switches (AutoCheck items; a faded tick = off).
        e("Spectrum view", true, ""),
        e("Multichannel waveform view", true, ""),
    ]
}

/// The two view switches (global, kept in LYNX's UI settings as FL keeps them in its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaveViews {
    pub spectrum: bool,
    pub multichannel: bool,
}

pub fn wave_views() -> &'static std::sync::Mutex<WaveViews> {
    static VIEWS: std::sync::OnceLock<std::sync::Mutex<WaveViews>> = std::sync::OnceLock::new();
    VIEWS.get_or_init(|| std::sync::Mutex::new(WaveViews::default()))
}

/// "Open in new ... channel" names the new channel after the sample (live check 190gu B3: FL's "Basic 808 Clap #2",
/// "#3" next to the Sampler channel "Basic 808 Clap"), not after the plugin: the sample's name, or with " #n"
/// (n = 2, 3...) the first one no channel has yet.
pub fn open_in_new_channel_name(song: &Song, sample_name: &str) -> String {
    let taken = |name: &str| song.channels.iter().any(|c| c.name == name);
    if !taken(sample_name) {
        return sample_name.to_string();
    }
    next_copy_name(sample_name, taken)
}

// `core/CopyName.h`'s `next`: the same port exists in `lynx-ui-h` but that crate does not export it.
fn next_copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (number, base) = copy_number(name);
    let mut n = number.max(1) + 1;
    loop {
        let made = format!("{base} #{n}");
        if !taken(&made) {
            return made;
        }
        n += 1;
    }
}

/// The number after the last " #" of `name` (2 or more digits allowed), or 0 when the name has no such ending.
fn copy_number(name: &str) -> (i32, &str) {
    let Some(hash) = name.rfind(" #") else { return (0, name) };
    if hash == 0 {
        return (0, name);
    }
    let digits = &name[hash + 2..];
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return (0, name);
    }
    let Ok(n) = digits.parse::<i32>() else { return (0, name) };
    if n < 1 {
        return (0, name);
    }
    (n, &name[..hash])
}

/// FL greys "Keep on disk" while a loop plays (FL's FUN_00f5d2c0: Use loop points on and a loop in the sample): a
/// streamed sample can't loop.
pub fn keep_on_disk_available(s: &SamplerSettings, sample_has_loop: bool) -> bool {
    !(s.use_loop_points && (sample_has_loop || s.has_loop_override()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> SamplerSettings {
        SamplerSettings::default()
    }

    #[test]
    fn stretch_laws_and_modes() {
        assert_eq!(mul_factor(0), 1.0);
        assert_eq!(mul_factor(10000), 2.0);
        assert_eq!(mul_factor(-10000), 0.5);
        assert_eq!(mul_factor(20001), 4.0);
        assert_eq!(mul_factor(-20001), 0.25);
        assert_eq!(mul_text(0), "100.00%");
        assert_eq!(mul_text(10000), "200.00%");

        let mut s = settings();
        assert_eq!(stretch_time(&s), 0.0);
        set_stretch_time(&mut s, 2.0);
        assert_eq!(s.stretch_beats, 2.0);
        s.stretch_mul = 10000;
        set_stretch_time(&mut s, 2.0);
        assert_eq!(s.stretch_beats, 4.0);
        assert!((stretch_time(&s) - 2.0).abs() < 1e-6);
        // no TIME: the sample's own length times the factor
        s.stretch_beats = 0.0; s.stretch_mul = 0;
        set_stretch_mul(&mut s, 10000, 3.0);
        assert_eq!(s.stretch_beats, 6.0);
        // MUL back: TIME stays, so the length follows the factor
        set_stretch_mul(&mut s, 0, 3.0);
        assert_eq!(s.stretch_beats, 3.0);
        s.stretch_beats = 0.0;
        set_stretch_mul(&mut s, 0, 3.0);
        assert_eq!(s.stretch_beats, 0.0);
        s.stretch_mul = 20000;
        set_stretch_time(&mut s, 4096.0);
        assert_eq!(s.stretch_beats, 4096.0);

        // the mode list: headers and out-of-range entries do nothing
        let mut s = settings();
        assert_eq!(mode_index(&s), 1); // Resample
        s.keep_pitch = true; s.stretch_method = StretchMethod::General;
        assert_eq!(mode_index(&s), 3);
        s.stretch_method = StretchMethod::Beats;
        assert_eq!(mode_index(&s), 7);
        let before = s.clone();
        select_mode(&mut s, 0);
        select_mode(&mut s, 99);
        select_mode(&mut s, -1);
        assert_eq!(s, before);
        select_mode(&mut s, 1); // Resample: the method is kept
        assert!(!s.keep_pitch);
        assert_eq!(s.stretch_method, StretchMethod::Beats);
        s.keep_pitch = true;
        select_mode(&mut s, 4);
        assert_eq!(s.stretch_method, StretchMethod::Transients);
    }

    #[test]
    fn length_and_crossfade_laws() {
        let mut s = settings();
        assert_eq!(length_of(&s), 1.0);
        s.region_start = 0.25; s.region_end = 0.75;
        assert!((length_of(&s) - 2.0 / 3.0).abs() < 1e-6);
        s.region_start = 0.8; s.region_end = 0.2;
        assert_eq!(length_of(&s), 0.0);
        s.region_start = 1.0; s.region_end = 1.0;
        assert_eq!(length_of(&s), 1.0);
        s.region_start = 0.25; s.region_end = 0.75;
        set_length(&mut s, 0.5);
        assert!((length_of(&s) - 0.5).abs() < 1e-6);
        assert!((s.region_end - 0.625).abs() < 1e-6);
        set_length(&mut s, 2.0);
        assert_eq!(s.region_end, 1.0);
        set_length(&mut s, -1.0);
        assert_eq!(s.region_end, s.region_start);
        // SMP START keeps the relative LENGTH
        s.region_start = 0.25; s.region_end = 0.75;
        let length = length_of(&s);
        set_smp_start(&mut s, 0.5);
        assert_eq!(s.region_start, 0.5);
        assert!((length_of(&s) - length).abs() < 1e-6);

        // CROSSFADE
        let mut s = settings();
        s.use_loop_points = false;
        turn_crossfade(&mut s, 0, 100, -1, -1);
        assert_eq!(s.precompute.crossfade, 0);
        assert!(!s.use_loop_points);
        turn_crossfade(&mut s, 3000, 100, -1, -1);
        assert_eq!(s.precompute.crossfade, 2048);
        assert!(s.use_loop_points);
        assert_eq!((s.loop_start, s.loop_end), (0, 99));
        let mut s = settings();
        s.use_loop_points = false;
        turn_crossfade(&mut s, 1, 100, 10, 20); // a file loop: no loop is made
        assert!(s.use_loop_points);
        assert_eq!((s.loop_start, s.loop_end), (-1, -1));
        let mut s = settings();
        s.use_loop_points = false;
        turn_crossfade(&mut s, 1, 0, -1, -1); // unknown length
        assert_eq!((s.loop_start, s.loop_end), (-1, -1));
    }

    #[test]
    fn content_summary_and_channel_names() {
        let mut s = settings();
        s.resample_on_load = true; s.load_regions = false; s.load_slice_markers = true;
        s.use_loop_points = false; s.keep_on_disk = true;
        assert_eq!(content_flags(&s), 1 | 4 | 0x100);
        let mut t = settings();
        set_content_flags(&mut t, 0xFFFF);
        assert!(t.resample_on_load && t.load_regions && t.load_slice_markers && t.use_loop_points && t.keep_on_disk);
        set_content_flags(&mut t, 0);
        assert!(!t.resample_on_load && !t.load_regions && !t.load_slice_markers && !t.use_loop_points && !t.keep_on_disk);

        assert!(!resample_available(false, 48000.0, 44100.0));
        assert!(resample_available(true, 48000.0, 44100.0));
        assert!(!resample_available(true, 44100.0, 44100.0));
        assert!(!resample_available(true, 44100.4, 44100.0));
        assert!(resample_available(true, 44100.6, 44100.0));
        assert!(!resample_available(true, 0.0, 44100.0));
        assert!(!resample_available(true, 48000.0, 0.0));
        assert!(load_regions_available(true, true) && !load_regions_available(true, false));
        assert!(load_slice_markers_available(true, true) && !load_slice_markers_available(false, true));
        assert_eq!(bit_depth_shown(16, false), 16);
        assert_eq!(bit_depth_shown(16, true), 32);
        assert_eq!(bit_depth_shown(-3, false), 0);
        assert_eq!(bit_depth_shown(24, false), 24);

        assert_eq!(sample_summary(44100.4, 16, false, true, 0.9995, false), "44100Hz, 16Bit int stereo, 1:000, in RAM");
        assert_eq!(sample_summary(48000.0, 24, true, false, -1.0, true), "48000Hz, 24Bit float mono, 0:000, on disk");

        let mut d = ChannelDef::default();
        d.sample_path = "/s.wav".into();
        d.zones = vec![lynx_core::song::SampleZone::default()];
        d.sampler.slices = vec![1.0];
        d.sampler.loop_start = 1; d.sampler.loop_end = 2;
        d.name = "X".into();
        remove_sample(&mut d);
        assert!(d.sample_path.is_empty() && d.zones.is_empty() && d.sampler.slices.is_empty());
        assert_eq!((d.sampler.loop_start, d.sampler.loop_end, d.name.as_str()), (-1, -1, "Sampler"));

        let mut song = Song::default();
        assert_eq!(open_in_new_channel_name(&song, "Kick.wav"), "Kick.wav");
        song.channels.push(ChannelDef { name: "Kick.wav".into(), ..Default::default() });
        assert_eq!(open_in_new_channel_name(&song, "Kick.wav"), "Kick.wav #2");
        song.channels.push(ChannelDef { name: "Kick.wav #2".into(), ..Default::default() });
        assert_eq!(open_in_new_channel_name(&song, "Kick.wav"), "Kick.wav #3");
        song.channels.push(ChannelDef { name: "Snare #9".into(), ..Default::default() });
        assert_eq!(open_in_new_channel_name(&song, "Snare #9"), "Snare #10");
        song.channels.push(ChannelDef { name: "X #0".into(), ..Default::default() });
        assert_eq!(open_in_new_channel_name(&song, "X #0"), "X #0 #2");

        let mut s = settings();
        // use_loop_points defaults on: a loop in the sample greys it, none does not
        assert!(!keep_on_disk_available(&s, true));
        assert!(keep_on_disk_available(&s, false));
        s.loop_start = 0; s.loop_end = 1;
        assert!(!keep_on_disk_available(&s, false)); // the knob's own loop
        s.use_loop_points = false;
        assert!(keep_on_disk_available(&s, true));
    }

    #[test]
    fn loop_knobs() {
        let mut s = settings();
        assert_eq!(shown_loop(&s, -1, -1), (-1, -1));
        assert_eq!(shown_loop(&s, 100, 201), (100, 200)); // (the file's end is exclusive)
        set_loop_start(&mut s, 300, 1000, -1, -1, false);
        assert!((s.loop_start, s.loop_end) == (300, 301));
        set_loop_end(&mut s, 800, 1000, -1, -1, false);
        assert!((s.loop_start, s.loop_end) == (300, 800));
        set_loop_end(&mut s, 100, 1000, -1, -1, false);
        assert_eq!(s.loop_end, 300);
        set_loop_end(&mut s, 800, 1000, -1, -1, false);
        set_loop_start(&mut s, 900, 1000, -1, -1, false);
        assert!((s.loop_start, s.loop_end) == (900, 901));
        set_loop_start(&mut s, 5000, 1000, -1, -1, false);
        assert!((s.loop_start, s.loop_end) == (999, 999));
        // Shift: the loop moves, its length kept, inside the sample
        s.loop_start = 200;
        s.loop_end = 400;
        set_loop_start(&mut s, 700, 1000, -1, -1, true);
        assert!((s.loop_start, s.loop_end) == (700, 900));
        set_loop_end(&mut s, 1500, 1000, -1, -1, true);
        assert!((s.loop_start, s.loop_end) == (799, 999));
        // from the file's loop: the first turn copies it, then edits it
        let mut f = settings();
        set_loop_end(&mut f, 500, 1000, 100, 201, false);
        assert!((f.loop_start, f.loop_end) == (100, 500));
    }

    #[test]
    fn declicking_modes() {
        let fl = [
            "Out only (no bleeding)",
            "Transient (no bleeding)",
            "Transient (bleeding)",
            "Generic (bleeding)",
            "Smooth (bleeding)",
            "Crossfade (bleeding)",
        ];
        assert_eq!(DECLICK_MODE_NAMES.len(), fl.len());
        for (i, name) in fl.iter().enumerate() {
            assert_eq!(fl[i], *name);
            assert_eq!(DECLICK_MODE_NAMES[i], *name);
        }
        assert_eq!(DECLICK_RELEASE_MS, [10.0, 10.0, 20.0, 20.0, 100.0, 200.0]);
    }

    #[test]
    fn time_stretching_values() {
        let mut s = settings();
        assert_eq!(stretch_time(&s), 0.0);
        set_stretch_time(&mut s, 4.0);
        assert!(s.stretch_beats == 4.0 && stretch_time(&s) == 4.0);
        set_stretch_mul(&mut s, 10000, 0.0); // ×2
        assert!((s.stretch_beats - 8.0).abs() < 1e-5 && (stretch_time(&s) - 4.0).abs() < 1e-5 && s.stretch_mul == 10000);
        set_stretch_mul(&mut s, -20000, 0.0); // ×0.25
        assert!((s.stretch_beats - 1.0).abs() < 1e-5);
        set_stretch_time(&mut s, 8.0);
        assert!((s.stretch_beats - 2.0).abs() < 1e-5);
        set_stretch_mul(&mut s, 99999, 0.0);
        assert_eq!(s.stretch_mul, 20000);
        // MUL without a TIME: the sample's own length (at the project tempo) times the factor
        let mut m = settings();
        set_stretch_mul(&mut m, 10000, 3.0);
        assert!((m.stretch_beats - 6.0).abs() < 1e-5);
        set_stretch_time(&mut m, 0.0);
        assert_eq!(m.stretch_beats, 0.0);

        // PITCH: FL's stretch pitch inside the channel's pitch
        let mut p = settings();
        p.pitch = 2.0; // (the header's PITCH)
        turn_stretch_pitch(&mut p, 300, true);
        assert!(p.fl_stretch_pitch == 300 && (p.pitch - 5.0).abs() < 1e-5);
        assert!(p.keep_pitch && p.fl_stretch_mode == 5 && p.stretch_method == StretchMethod::General); // (Resample → Auto)
        turn_stretch_pitch(&mut p, -1500, true);
        assert!(p.fl_stretch_pitch == -1200 && (p.pitch - (-10.0)).abs() < 1e-4);
        let mut z = settings();
        turn_stretch_pitch(&mut z, 0, true); // (back at 0 in Resample: the mode stays)
        assert!(!z.keep_pitch);
        z.keep_pitch = true;
        z.stretch_method = StretchMethod::Mono;
        turn_stretch_pitch(&mut z, 100, true);
        assert!(z.stretch_method == StretchMethod::Mono && z.fl_stretch_mode == 0); // (a stretch mode is kept)

        // the Mode list
        assert_eq!(MODE_ITEMS[mode_index(&settings()) as usize].name, "Resample");
        let mut k = settings();
        for i in 0..MODE_ITEM_COUNT {
            select_mode(&mut k, i);
            if !MODE_ITEMS[i as usize].header {
                assert_eq!(mode_index(&k), i);
            }
        }
        select_mode(&mut k, 1);
        assert!(!k.keep_pitch);
    }

    #[test]
    fn content_flags_and_keep_on_disk() {
        let mut d = settings();
        assert_eq!(content_flags(&d), 2 | 8);
        d.use_loop_points = false;
        assert_eq!(content_flags(&d), 2);
        set_content_flags(&mut d, 0x10B);
        assert!(d.keep_on_disk && d.resample_on_load && d.load_regions && d.use_loop_points && !d.load_slice_markers);
        // FL greys Keep on disk while a loop plays
        let mut k = settings();
        assert!(keep_on_disk_available(&k, false) && !keep_on_disk_available(&k, true));
        k.use_loop_points = false;
        assert!(keep_on_disk_available(&k, true));
    }

    #[test]
    fn smp_start_and_length() {
        let mut s = settings();
        assert_eq!(length_of(&s), 1.0);
        set_length(&mut s, 0.5);
        assert!(s.region_start == 0.0 && (s.region_end - 0.5).abs() < 1e-6);
        set_smp_start(&mut s, 0.5);
        assert!((s.region_start - 0.5).abs() < 1e-6 && (s.region_end - 0.75).abs() < 1e-6 && (length_of(&s) - 0.5).abs() < 1e-6);
        set_smp_start(&mut s, 1.0);
        assert!(s.region_end == 1.0 && length_of(&s) == 1.0);
    }

    #[test]
    fn crossfade_switches_use_loop_points_on() {
        let mut x = settings();
        x.use_loop_points = false;
        turn_crossfade(&mut x, 0, 0, -1, -1);
        assert!(!x.use_loop_points);
        turn_crossfade(&mut x, 300, 0, -1, -1);
        assert!(x.use_loop_points && x.precompute.crossfade == 300);
        // on a sample with no loop the whole sample loops
        let mut y = settings();
        y.use_loop_points = false;
        turn_crossfade(&mut y, 128, 1000, -1, -1);
        assert!((y.loop_start, y.loop_end) == (0, 999));
    }

    #[test]
    fn summary_text_and_bit_depth() {
        assert_eq!(sample_summary(44100.0, 16, false, true, 0.263, false), "44100Hz, 16Bit int stereo, 0:263, in RAM");
        assert_eq!(bit_depth_shown(16, false), 16);
        assert_eq!(bit_depth_shown(16, true), 32);
        assert_eq!(bit_depth_shown(-1, false), 0);
        assert_eq!(mul_text(10000), "200.00%");
    }

    #[test]
    fn menu_has_fl_groups_and_no_dead_entries() {
        let menu = wave_menu();
        assert!(menu.iter().any(|e| e.text.is_none())); // separator lines
        assert!(menu.iter().any(|e| e.text == Some("Reload") && e.have));
        assert!(menu.iter().any(|e| e.text == Some("Open in new Fruity Slicer 2 channel") && !e.have));
        // the only entry LYNX does not perform is FL's Slicer 2
        assert!(menu.iter().filter(|e| e.text.is_some() && !e.have).all(|e| e.text == Some("Open in new Fruity Slicer 2 channel")));
    }

    #[test]
    fn view_switches_are_global() {
        let views = wave_views();
        views.lock().unwrap().spectrum = true;
        assert!(wave_views().lock().unwrap().spectrum);
        wave_views().lock().unwrap().spectrum = false;
    }

    #[test]
    fn wave_menu_exact_order_and_have_flags() {
        let menu = wave_menu();
        let texts: Vec<Option<&str>> = menu.iter().map(|e| e.text).collect();
        assert_eq!(texts, vec![
            Some("Reload"), Some("Save as..."), Some("Locate file"),
            Some("Copy audio to clipboard"), Some("Paste audio from clipboard"), None,
            Some("Edit in audio editor"), Some("Edit in pitch corrector"), Some("Edit in time warper"), None,
            Some("Open in new sampler channel"), Some("Open in new Fruity Granulizer channel"),
            Some("Open in new Fruity Slicer channel"), Some("Open in new Fruity Slicer 2 channel"),
            Some("Open in new Slicex channel"), None,
            Some("Detect tempo"), Some("Get properties"), None,
            Some("Spectrum view"), Some("Multichannel waveform view"),
        ]);
        assert_eq!(menu.iter().filter(|e| e.text.is_none()).count(), 4);
        let shortcut = |t: &str| menu.iter().find(|e| e.text == Some(t)).unwrap().shortcut;
        assert_eq!((shortcut("Copy audio to clipboard"), shortcut("Paste audio from clipboard"), shortcut("Edit in audio editor")),
                   ("Ctrl+C", "Ctrl+V", "Ctrl+E"));
        assert!(menu.iter().filter(|e| e.text.is_some() && e.shortcut.is_empty()).count() > 0);
    }

    #[test]
    fn new_channel_names_follow_the_sample() {
        let mut song = Song::make_default();
        song.channels.clear();
        let mut c = ChannelDef::default();
        c.name = "Kick".to_string();
        song.channels.push(c);
        assert_eq!(open_in_new_channel_name(&song, "Snare"), "Snare");
        assert_eq!(open_in_new_channel_name(&song, "Kick"), "Kick #2");
        let mut c2 = ChannelDef::default();
        c2.name = "Kick #2".to_string();
        song.channels.push(c2);
        assert_eq!(open_in_new_channel_name(&song, "Kick"), "Kick #3");
    }

    #[test]
    fn pitch_release_and_copy_number_edges() {
        // release switches Resample to Auto only when the pitch is away from 0
        let mut s = settings();
        release_stretch_pitch(&mut s);
        assert!(!s.keep_pitch);
        s.fl_stretch_pitch = 100;
        release_stretch_pitch(&mut s);
        assert!(s.keep_pitch && s.stretch_method == StretchMethod::General && s.fl_stretch_mode == 5);
        // already in a stretch mode: kept
        let mut s = settings();
        s.keep_pitch = true;
        s.stretch_method = StretchMethod::Mono;
        s.fl_stretch_pitch = 100;
        release_stretch_pitch(&mut s);
        assert!(s.keep_pitch && s.stretch_method == StretchMethod::Mono && s.fl_stretch_mode == 0);
        // while the wheel is dragged the mode stays; letting go switches
        let mut s = settings();
        turn_stretch_pitch(&mut s, 300, false);
        assert!(!s.keep_pitch);
        assert_eq!(s.fl_stretch_pitch, 300);
        assert!((s.pitch - 3.0).abs() < 1e-6);
        turn_stretch_pitch(&mut s, 300, true);
        assert!(s.keep_pitch && s.fl_stretch_mode == 5);
        // the channel's ±24 st clamp limits what the stretch pitch takes
        let mut s = settings();
        s.pitch = 23.9;
        turn_stretch_pitch(&mut s, 1200, false);
        assert_eq!(s.pitch, 24.0);
        assert!(s.fl_stretch_pitch > 0 && s.fl_stretch_pitch <= 10);

        // "#n" suffixes: only 1..6 digits after " #" count
        let mut song = Song::default();
        song.channels.clear();
        for name in ["X #0", "X #1234567", "X #12a", "X#5", "Y #2", "Y #3"] {
            song.channels.push(ChannelDef { name: name.into(), ..Default::default() });
        }
        assert_eq!(open_in_new_channel_name(&song, "X #0"), "X #0 #2");
        assert_eq!(open_in_new_channel_name(&song, "X #1234567"), "X #1234567 #2");
        assert_eq!(open_in_new_channel_name(&song, "X #12a"), "X #12a #2");
        assert_eq!(open_in_new_channel_name(&song, "X#5"), "X#5 #2");
        assert_eq!(open_in_new_channel_name(&song, "Y #2"), "Y #4");

        // the two view switches are independent
        let views = wave_views();
        views.lock().unwrap().multichannel = true;
        assert!(wave_views().lock().unwrap().multichannel);
        views.lock().unwrap().multichannel = false;
    }

    #[test]
    fn remove_sample_clears_and_renames() {
        let mut d = ChannelDef::default();
        d.name = "Piano".to_string();
        d.sample_path = "/x.wav".to_string();
        d.sampler.loop_start = 10;
        d.sampler.loop_end = 20;
        d.sampler.slices = vec![0.5];
        remove_sample(&mut d);
        assert!(d.sample_path.is_empty() && d.zones.is_empty() && d.sampler.slices.is_empty());
        assert!(d.sampler.loop_start == -1 && d.sampler.loop_end == -1 && d.name == "Sampler");
    }
}
