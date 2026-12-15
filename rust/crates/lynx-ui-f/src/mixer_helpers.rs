//! Free helpers of `src/ui/MixerComponent.cpp`: the addable-effects list, the hardware-output label, track
//! latency text, the stereo-separation text, fader dB text, and the recording arm hint / notice texts.
//! Engine lookups (`natives::effectEngine`, the device's open channels, the PDC plan) arrive as plain values,
//! as everywhere in this crate; the menus and dialogs built from them stay with the host.

use lynx_core::meterscale::{self, Law as MeterLaw};
use lynx_core::song::meter::UNITY_FADER;
use lynx_core::song::mixer::{EffectKind, InputMonitor, MixerTrack, RecordSource, MAX_TRACK_LATENCY_MS};
use lynx_core::song::mixerops::{is_current_track, room_for_inserts};
use lynx_core::song::Song;
use lynx_core::song::pdc::manual_latency_samples;
use lynx_core::song::project::{OutputMode, OUTPUT_DEFAULT};
use lynx_platform::value_control::{fader_spec, ValueSpec};

use crate::mixer_component::gain_to_db;

// ---- the built-in effects offered in the slot menus, in menu order (`allEffects`, `addableEffects`) ----

pub const ALL_EFFECTS: &[EffectKind] = &[
    EffectKind::Eq,
    EffectKind::ParametricEq,
    EffectKind::FacetEq,
    EffectKind::Compressor,
    EffectKind::Limiter,
    EffectKind::ApexLimiter,
    EffectKind::Delay,
    EffectKind::Reverb,
    EffectKind::Chorus,
    EffectKind::Filter,
    EffectKind::Distortion,
    EffectKind::Utility,
    EffectKind::VolumeGate,
    EffectKind::PitchShift,
    EffectKind::FreqShift,
    EffectKind::Lofi,
    EffectKind::Effector,
    EffectKind::Crossover,
    EffectKind::FrequencySplitter,
    EffectKind::AutoPan,
    EffectKind::Vocoder,
    EffectKind::PitchCorrect,
    EffectKind::RidgeStrip,
    EffectKind::GlowLeveler,
    EffectKind::HushDeEsser,
    EffectKind::Aether,
    EffectKind::Ember,
    EffectKind::KilnChannel,
    EffectKind::FretChannel,
    EffectKind::ShellChannel,
    EffectKind::StrikeShaper,
    EffectKind::AnvilBus,
    EffectKind::Corrode,
    EffectKind::Soundboard,
    EffectKind::Platter,
    EffectKind::Timeprism,
    EffectKind::Harmonia,
    EffectKind::Diptych,
    EffectKind::LynxTune,
    EffectKind::EpochVerb,
    EffectKind::Atrium,
    EffectKind::FoilPlate,
    EffectKind::Nebula,
    EffectKind::Halo,
    EffectKind::Horizon,
    EffectKind::Echoform,
    EffectKind::SpiralEcho,
    EffectKind::Orbit,
    EffectKind::LatticeMod,
    EffectKind::CrestCompressor,
    EffectKind::PrismMultiband,
    EffectKind::SentryGate,
    EffectKind::QuellDenoiser,
    EffectKind::GeminiDoubler,
    EffectKind::VoiceShift,
    EffectKind::PocketDistortion,
    EffectKind::PocketLimiterClassic,
    EffectKind::PocketLimiter,
    EffectKind::PocketLeveller,
    EffectKind::PocketGate,
    EffectKind::PocketTranceDelay,
    EffectKind::PocketTapeDelay,
    EffectKind::PocketMultiFx,
    EffectKind::PocketAutoduck,
    EffectKind::PocketChorus,
    EffectKind::PocketSpacer,
    EffectKind::PocketStereoizer,
    EffectKind::PocketWowFlutter,
    EffectKind::PocketPhaser,
    EffectKind::PocketFlanger,
    EffectKind::PocketTremolo,
    EffectKind::PocketWaveshaper,
    EffectKind::PocketCompressor,
    EffectKind::PocketSpreader,
    EffectKind::PocketComb,
    EffectKind::PocketMultiband,
    EffectKind::PocketTapeStop,
    EffectKind::PocketEq,
    EffectKind::PocketGraphicEq,
    EffectKind::PocketFilter,
    EffectKind::PocketReverbClassic,
    EffectKind::PocketReverb2,
    EffectKind::PocketReverb,
    EffectKind::FormulaController,
    EffectKind::PeakController,
    EffectKind::XyController,
    EffectKind::XyzController,
    EffectKind::ControlSurface,
    EffectKind::Patcher,
    EffectKind::HardwareInsert,
    EffectKind::FruityLimiter,
    EffectKind::FruityCompressor,
    EffectKind::FruityWaveShaper,
    EffectKind::FruitySoftClipper,
    EffectKind::Reeverb2,
    EffectKind::Reeverb1,
    EffectKind::FruityDelay2,
    EffectKind::FruityDelay3,
    EffectKind::StereoShaper,
    EffectKind::StereoEnhancer,
    EffectKind::TransientProcessor,
    EffectKind::Spreader,
    EffectKind::FruityChorus,
    EffectKind::HyperChorus,
    EffectKind::VintageChorus,
    EffectKind::FruityPanOMatic,
    EffectKind::FruityBalance,
    EffectKind::FruityBloodOverdrive,
    EffectKind::FruitySend,
    EffectKind::FruityDelayBank,
    EffectKind::FruityMultiband,
    EffectKind::FruityFastDist,
    EffectKind::FruityFlangus,
    EffectKind::FruityFlanger,
    EffectKind::FruityPhaser,
    EffectKind::LuxeVerb,
    EffectKind::FruityFastLP,
    EffectKind::FruityFreeFilter,
    EffectKind::FruityFilter,
    EffectKind::Hardcore,
    EffectKind::MultibandDelay,
    EffectKind::Emphasizer,
    EffectKind::FlEmphasis,
    EffectKind::FlFrequencyShifter,
    EffectKind::FlLowLifter,
    EffectKind::FlPhaseInverter,
    EffectKind::FlCenter,
    EffectKind::FlBassBoost,
    EffectKind::Fl7BandEq,
    EffectKind::FlDelay1,
    EffectKind::WaveCandy,
    EffectKind::Visualizer,
    EffectKind::FruityMute2,
    EffectKind::BigClock,
    EffectKind::Tuner,
    EffectKind::HtmlNotebook,
    EffectKind::Scratcher,
    EffectKind::Transmitter,
    EffectKind::FlTransporter,
    EffectKind::Maximus,
    EffectKind::Vocodex,
    EffectKind::Equo,
    EffectKind::Distructor,
    EffectKind::LovePhilter,
    EffectKind::GrossBeat,
    EffectKind::Convolver,
    EffectKind::FlPitchShifter,
    EffectKind::VintagePhaser,
    EffectKind::Squeeze,
    EffectKind::RhythmGain,
    EffectKind::Newtone,
    EffectKind::Newtime,
    EffectKind::Edison,
];

pub fn addable_effects() -> &'static [EffectKind] {
    ALL_EFFECTS
}

/// One of FL Studio's own effects (by its FL name, even when LYNX made it); the outboard gear insert is LYNX's.
pub fn is_fl_effect(kind: EffectKind) -> bool {
    // allEffects lists LYNX's own effects first and FL's from the Formula Controller on.
    let first = ALL_EFFECTS.iter().position(|&k| k == EffectKind::FormulaController).unwrap();
    ALL_EFFECTS.iter().position(|&k| k == kind).is_some_and(|at| at >= first) && kind != EffectKind::HardwareInsert
}

/// What the host's native-engine lookup (`natives::effectEngine` + `flStudioAccess`) resolved for a kind:
/// `None` when the kind has no FL engine at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeEffectInfo {
    pub available: bool,
    pub beta: bool,
}

pub fn addable_effect_available(native: Option<&NativeEffectInfo>) -> bool {
    native.is_none_or(|n| n.available)
}

pub fn addable_effect_name(kind: EffectKind, name: &str, native: Option<&NativeEffectInfo>) -> String {
    // LYNX's own pitch / frequency effects sit next to FL's look-alikes in the lists: tell them apart.
    if matches!(kind, EffectKind::PitchShift | EffectKind::FreqShift | EffectKind::PitchCorrect) {
        return format!("{name} (LYNX SHARE)");
    }
    match native {
        Some(n) if !n.available => format!("{name} (requires FL Studio)"),
        Some(n) if n.beta => format!("{name} (beta)"),
        _ => name.to_string(),
    }
}

// ---- fader / stereo texts ----

/// Fader 0..1 -> dB, with 0.8 = 0 dB (as in FL).
pub fn fader_to_db(volume: f32) -> String {
    if volume <= 0.0001 {
        return "-\u{221e}".to_string();
    }
    let db = gain_to_db(lynx_core::song::song::fader_gain(volume), -100.0);
    format!("{}{:.1}", if db > 0.0 { "+" } else { "" }, db)
}

/// A send knob's contract (`sendSpec`): FL's fader curve (0 dB at 80 %, +5.6 dB at the top), 120 px sweeping it.
pub fn send_spec(name: &str) -> ValueSpec {
    let mut spec = fader_spec(name, UNITY_FADER as f64);
    spec.pixels_for_range = 120.0;
    spec
}

/// The theme's meter colours, as plain values: low, mid (yellow) and clip (red).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeterColours {
    pub low: u32,
    pub mid: u32,
    pub clip: u32,
}

/// A level's colour by the theme's meter thresholds (`meterZoneColour`): red from `red_db`, yellow from
/// `yellow_db`, else low; silence reads as -100 dB.
pub fn meter_zone_colour(gain: f32, yellow_db: f32, red_db: f32, colours: MeterColours) -> u32 {
    let db = gain_to_db(gain, -100.0);
    if db >= red_db {
        colours.clip
    } else if db >= yellow_db {
        colours.mid
    } else {
        colours.low
    }
}

/// Stereo separation: -1 = widest, 0 = normal, +1 = mono (`MixerTrack::stereo`).
pub fn stereo_text(v: f64) -> String {
    let percent = (v.abs() * 100.0).round() as i64;
    if percent == 0 {
        "Normal width".to_string()
    } else if v > 0.0 && percent >= 100 {
        "Mono".to_string()
    } else if v < 0.0 {
        format!("{percent}% wider")
    } else {
        format!("{percent}% narrower")
    }
}

pub fn stereo_from_text(t: &str) -> Option<f64> {
    let lower = t.trim().to_lowercase();
    if lower.starts_with("mono") {
        return Some(1.0);
    }
    if lower.starts_with('n') && !lower.bytes().any(|b| b.is_ascii_digit()) {
        return Some(0.0);
    }
    // JUCE `initialSectionContainingOnly`: the leading run of "+-0123456789.," only.
    let head: String = lower.chars().take_while(|c| "+-0123456789.,".contains(*c)).collect();
    let digits = head.replace(',', ".");
    if digits.is_empty() || digits.chars().all(|c| "+-.".contains(c)) {
        return None;
    }
    let mut v = digits.parse::<f64>().unwrap_or(0.0) / 100.0; // JUCE `getDoubleValue` reads 0 on garbage
    if lower.contains("wid") || lower.contains("larg") {
        // "50% wider" / "50% mais largo"
        v = -v.abs();
    }
    Some(v)
}

// ---- hardware output targets (`HardwareOutput.h` + `mixeroutput`) ----

/// Device channels a target uses: { first, count } (count 0 = none).
pub fn output_channels_of(channel: i32, mode: OutputMode) -> (i32, i32) {
    if channel < 0 {
        (0, 0)
    } else {
        (channel, if mode == OutputMode::Stereo { 2 } else { 1 })
    }
}

pub fn output_available(channel: i32, mode: OutputMode, device_channels: i32) -> bool {
    let (first, count) = output_channels_of(channel, mode);
    count > 0 && first + count <= device_channels
}

pub fn mode_suffix(mode: OutputMode) -> &'static str {
    match mode {
        OutputMode::Stereo => "",
        OutputMode::MonoSum => " (mono)",
        OutputMode::MonoLeft => " (mono, L)",
        OutputMode::MonoRight => " (mono, R)",
    }
}

fn output_name_of(names: &[String], c: i32) -> String {
    if c >= 0 && (c as usize) < names.len() {
        names[c as usize].clone()
    } else {
        format!("Out {}", c + 1)
    }
}

/// The target's name in English. Channels the device doesn't have are numbered from 1 and marked missing.
/// `is_master`: outputDefault is then the first pair.
pub fn output_target_name(mut channel: i32, mut mode: OutputMode, names: &[String], is_master: bool) -> String {
    if channel == OUTPUT_DEFAULT && is_master {
        channel = 0;
        mode = OutputMode::Stereo;
    }
    if channel < 0 {
        return "(none)".to_string();
    }
    let mut text = if mode == OutputMode::Stereo {
        format!("{} - {}", output_name_of(names, channel), output_name_of(names, channel + 1))
    } else {
        output_name_of(names, channel)
    };
    text += mode_suffix(mode);
    if !output_available(channel, mode, names.len() as i32) {
        text += " (missing)";
    }
    text
}

/// Whether the track has a target other than its default (Master: not the first pair).
pub fn output_is_custom(mixer: &[MixerTrack], track: i32) -> bool {
    if track < 0 || track as usize >= mixer.len() {
        return false;
    }
    let channel = mixer[track as usize].output_channel;
    track == 0 && channel != OUTPUT_DEFAULT || track != 0 && channel >= 0
}

/// `mixeroutput::label`: "(none)", "Out 1 - Out 2", "Out 3 (mono)", "... (missing)" — translated.
/// `compact`: the strip badge ("→ 3 m"). `channel_open` is the engine's `isOutputChannelOpen`.
pub fn output_label(
    mixer: &[MixerTrack],
    track: i32,
    names: &[String],
    channel_open: impl Fn(i32) -> bool,
    compact: bool,
) -> String {
    if track < 0 || track as usize >= mixer.len() {
        return String::new();
    }
    let mt = &mixer[track as usize];
    let (mut channel, mut mode) = (mt.output_channel, mt.output_mode);
    if track == 0 && channel == OUTPUT_DEFAULT {
        channel = 0;
        mode = OutputMode::Stereo;
    }
    if channel < 0 {
        return "(none)".to_string();
    }
    let missing = !output_available(channel, mode, names.len() as i32) || !channel_open(channel)
        || (mode == OutputMode::Stereo && !channel_open(channel + 1));
    if compact {
        let mut text = format!("\u{2192} {}", channel + 1);
        if mode == OutputMode::Stereo {
            text += &format!("-{}", channel + 2);
        } else {
            text += match mode {
                OutputMode::MonoLeft => " L",
                OutputMode::MonoRight => " R",
                _ => " m",
            };
        }
        return if missing { format!("{text} ?") } else { text };
    }
    let mut text = if mode == OutputMode::Stereo {
        format!("{} - {}", output_name_of(names, channel), output_name_of(names, channel + 1))
    } else {
        output_name_of(names, channel)
    };
    text += mode_suffix(mode);
    if missing {
        text += " (missing)";
    }
    text
}

// ---- track latency texts (FL's DelayMenu) ----

pub fn sample_rate_of(sample_rate: f64) -> f64 {
    sample_rate.max(1.0)
}

/// The track's latency in the PDC plan (`plan.out_lat`), in ms; 0 outside it.
pub fn track_latency_ms(out_lat: &[i32], t: i32, sample_rate: f64) -> f64 {
    if t >= 0 && (t as usize) < out_lat.len() {
        1000.0 * out_lat[t as usize] as f64 / sample_rate_of(sample_rate)
    } else {
        0.0
    }
}

/// The plan's latency without the manual part, in ms (the menu's "auto" figure; ~0 shown as 0).
pub fn auto_latency_ms(total_ms: f64, track: &MixerTrack, sample_rate: f64) -> f64 {
    let rate = sample_rate_of(sample_rate);
    let auto = total_ms - 1000.0 * manual_latency_samples(track, rate) as f64 / rate;
    if auto.abs() < 0.005 { 0.0 } else { auto }
}

/// FL's label: "(none)" or "<ms> ms / <samples> smp" of the manual latency.
pub fn manual_latency_text(track: &MixerTrack, sample_rate: f64) -> String {
    if track.latency_ms == 0.0 {
        return "(none)".to_string();
    }
    let samples = manual_latency_samples(track, sample_rate_of(sample_rate));
    format!(
        "{}{:.2} ms / {}{} smp",
        if track.latency_ms > 0.0 { "+" } else { "" },
        track.latency_ms,
        if samples > 0 { "+" } else { "" },
        samples
    )
}

/// The value clamped to FL's range, or `None` for a non-finite entry (`setTrackLatency`).
pub fn clamp_track_latency_ms(ms: f64) -> Option<f32> {
    if !ms.is_finite() {
        None
    } else {
        Some(ms.clamp(-MAX_TRACK_LATENCY_MS as f64, MAX_TRACK_LATENCY_MS as f64) as f32)
    }
}

pub const LATENCY_UNIT_LABELS: [&str; 3] = ["Latency (ms)", "Latency (samples)", "Latency (beats)"];

pub fn latency_unit_label(unit: i32) -> &'static str {
    LATENCY_UNIT_LABELS[unit.clamp(0, 2) as usize]
}

/// FL's input box: the manual latency in the chosen unit (0: ms, 1: samples, anything else: beats).
pub fn latency_value_in_unit(track: &MixerTrack, unit: i32, sample_rate: f64, bpm: f64) -> String {
    if unit == 0 {
        format!("{:.2}", track.latency_ms)
    } else if unit == 1 {
        format!("{}", manual_latency_samples(track, sample_rate_of(sample_rate)))
    } else {
        format!("{:.6}", track.latency_ms as f64 * bpm.max(1.0) / 60000.0)
    }
}

pub fn latency_ms_from_unit_value(v: f64, unit: i32, sample_rate: f64, bpm: f64) -> f64 {
    if unit == 0 {
        v
    } else if unit == 1 {
        v * 1000.0 / sample_rate_of(sample_rate)
    } else {
        v * 60000.0 / bpm.max(1.0)
    }
}

/// "Set from": this track's manual latency so its total becomes the source track's total.
/// `None` when that would go negative (the menu warns instead).
pub fn latency_from_ms(my_latency_ms: f64, source_total_ms: f64, my_total_ms: f64) -> Option<f64> {
    let manual = my_latency_ms + source_total_ms - my_total_ms;
    if manual < 0.0 { None } else { Some(manual) }
}

// ---- recording notices (`mixerinput`) ----

/// `AudioEngine::InputIssue`, as a documented view until that enum lands in a core crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputIssue {
    None,
    NoDevice,
    NoInputDevice,
    NoInputOpen,
    ArmedWithoutInput,
    InsertWithoutInput,
    SilentTake,
    Failed,
    LowDisk,
    RecordSafe,
    FramesLost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordingNotice {
    pub issue: InputIssue,
    pub track: i32,
    pub detail: String,
}

impl Default for RecordingNotice {
    fn default() -> Self {
        Self { issue: InputIssue::None, track: 0, detail: String::new() }
    }
}

pub fn issue_text(notice: &RecordingNotice) -> String {
    use InputIssue::*;
    match notice.issue {
        None => String::new(),
        NoDevice => "No audio device is open. Choose one in Settings > Audio.".to_string(),
        NoInputDevice => "No audio input device was found. Connect a microphone or an audio interface, then choose \
                          it as the input device in Settings > Audio."
            .to_string(),
        NoInputOpen => {
            "No audio input is open, so nothing can be recorded. Choose an input device in Settings > Audio.".to_string()
        }
        ArmedWithoutInput => "Please select an audio input first: the armed insert has none. Click the input box \
                              above the insert's effect slots in the Mixer."
            .to_string(),
        InsertWithoutInput => format!("Insert {} is armed but has no audio input, so it records nothing.", notice.track),
        SilentTake => "The recording is silent: the audio input sent nothing but silence. Check that the insert's \
                       input is the channel your microphone or instrument is plugged into (the input box above its \
                       effect slots), that the interface's input is not muted, and that LYNX SHARE may use the \
                       microphone (Windows: Settings > Privacy > Microphone; macOS: System Settings > Privacy & \
                       Security > Microphone)."
            .to_string(),
        Failed => format!("The audio input could not be used: {}", notice.detail),
        LowDisk => format!(
            "The recordings drive is almost full: about {} minute(s) of recording left. Free some space or choose \
             another project folder.",
            notice.detail
        ),
        RecordSafe => format!(
            "Insert {} is record safe, so it can't be armed. Click its input box and turn \"Record safe\" off first.",
            notice.track
        ),
        FramesLost => format!(
            "The disk could not keep up while recording: {} sample(s) became silence (the timing of the take was \
             kept). Record to a faster drive or close other programs that use the disk.",
            notice.detail
        ),
    }
}

pub fn about_the_device(issue: InputIssue) -> bool {
    matches!(issue, InputIssue::NoDevice | InputIssue::NoInputDevice | InputIssue::NoInputOpen | InputIssue::Failed)
}

/// The `explain` dialog as data: title, message and buttons. `None` for `InputIssue::None` (nothing is shown).
/// The "Audio settings..." button appears only when the issue is about the device and a handler is set.
pub fn recording_explanation(notice: &RecordingNotice, has_audio_settings_handler: bool) -> Option<(String, String, Vec<&'static str>)> {
    if notice.issue == InputIssue::None {
        return None;
    }
    let about_recording = matches!(notice.issue, InputIssue::LowDisk | InputIssue::RecordSafe | InputIssue::FramesLost | InputIssue::SilentTake);
    let buttons = if about_the_device(notice.issue) && has_audio_settings_handler {
        vec!["Audio settings...", "Close"]
    } else {
        vec!["OK"]
    };
    Some((
        if about_recording { "Recording" } else { "Audio input needed" }.to_string(),
        issue_text(notice),
        buttons,
    ))
}

const ARM_HINT_BASE: &str = "Record arm: Rec + Play records this insert into a Playlist clip  [RMB] record to a file";

fn record_source_name(source: RecordSource) -> &'static str {
    match source {
        RecordSource::ExternalInput => "External input only",
        RecordSource::ExternalAndMixer => "External and mixer input",
        RecordSource::PostEffects => "Post effects",
        RecordSource::PostEq => "Post EQ",
        RecordSource::PostLevel => "Post level and panning",
        RecordSource::PostTrack => "Post track",
    }
}

/// The arm switch's hint: FL's "Record to: <file>" when the insert has one, then "Recording: <where>", then the base.
pub fn arm_hint(mixer: &[MixerTrack], track: i32) -> String {
    if track < 0 || track as usize >= mixer.len() {
        return ARM_HINT_BASE.to_string();
    }
    let mt = &mixer[track as usize];
    let mut text = format!("Recording: {}", record_source_name(mt.record_source));
    if mt.record_dry_too && mt.record_source != RecordSource::ExternalInput {
        text += " + dry input";
    }
    text += &format!("  {ARM_HINT_BASE}");
    if mt.record_to.is_empty() {
        return text;
    }
    let file_name = mt.record_to.rsplit('/').next().unwrap_or(&mt.record_to);
    format!("Record to: {file_name}  {text}")
}

/// The first insert playing the Master's input device channel (`warnDoubleMonitoring`'s pick), with the name
/// the warning uses (the insert's own name, or "Insert N").
pub fn double_monitoring_insert(mixer: &[MixerTrack], track: i32) -> Option<(usize, String)> {
    if mixer.is_empty() || track < 0 || track as usize >= mixer.len() {
        return None;
    }
    let channels = |t: &MixerTrack| (t.input_channel, t.input_channel + if t.input_stereo { 1 } else { 0 });
    let overlaps = |a: &MixerTrack, b: &MixerTrack| {
        if a.input_channel < 0 || b.input_channel < 0 {
            return false;
        }
        let (a0, a1) = channels(a);
        let (b0, b1) = channels(b);
        a0 <= b1 && b0 <= a1
    };
    let master = &mixer[0];
    if master.input_channel < 0 || master.monitor == InputMonitor::Off {
        return None;
    }
    for t in 1..mixer.len() {
        if (track == 0 || t == track as usize) && overlaps(master, &mixer[t]) {
            let name = if mixer[t].name.is_empty() { format!("Insert {t}") } else { mixer[t].name.clone() };
            return Some((t, name));
        }
    }
    None
}

pub fn double_monitoring_message(name: &str) -> String {
    format!(
        "This audio input is the input of the Master and of {name}. The Master plays it straight away, without \
         {name}'s effects, so you hear the dry sound on top of the processed one (the effects seem to do nothing).\n\n\
         To hear it through {name}'s effects, take it off the Master."
    )
}

// ---- meter position (`meterPosition`, delegate to `core/MeterScale.h)'s current law) ----

/// FL's meter height 0..1 for a gain, under a given law (the C++ `meterPosition` with that law current).
pub fn meter_position_with_law(gain: f32, law: MeterLaw) -> f32 {
    meterscale::position(gain, law)
}

/// `meterPosition`: the law the mixer meters use now (the alternate option, else the layout's).
pub fn meter_position(gain: f32) -> f32 {
    meterscale::position(gain, meterscale::current())
}

// ---- looping routes (`explainLoopingRoutes`, round 190rx) ----

/// How many routes were refused as loops, and how many could change at all (`LoopCheck`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopCheck {
    pub refused: i32,
    pub asked: i32,
}

impl LoopCheck {
    pub fn nothing_to_do(&self) -> bool {
        self.refused > 0 && self.refused == self.asked
    }
}

/// The inserts' display name in the loop notice: "Insert N", with the track's own name in brackets when it
/// has a non-default one (the C++ `name` lambda of `explainLoopingRoutes`).
pub fn insert_display_name(mixer: &[MixerTrack], t: i32) -> String {
    let insert = format!("Insert {t}");
    if t < 0 || t as usize >= mixer.len() {
        return insert;
    }
    let own = mixer[t as usize].name.trim();
    if own.is_empty() || own == insert {
        insert
    } else {
        format!("{insert} ({own})")
    }
}

/// The loop notice's text and detail for the looping `(from, to)` routes (the first is the one named;
/// `notice.id = "mixer.routeLoop"` and the problem kind stay the host's). `None` when there are none.
pub fn loop_notice_texts(mixer: &[MixerTrack], loops: &[(i32, i32)]) -> Option<(String, String)> {
    let (f, t) = *loops.first()?;
    let text = format!(
        "{} can't be routed to {}: that would make a loop",
        insert_display_name(mixer, f),
        insert_display_name(mixer, t)
    );
    let mut detail = format!(
        "The sound of {} already reaches {}.",
        insert_display_name(mixer, t),
        insert_display_name(mixer, f)
    );
    if loops.len() > 1 {
        detail += &format!(" {} more route(s) would make a loop too.", loops.len() - 1);
    }
    Some((text, detail))
}

/// `explainLoopingRoutes` as data: `asked` counts the (from, to) pairs that are inserts, differ, and are not
/// already routed; `refused` is the host's `mixerops::loopingRoutes` length (that law lives in
/// `lynx-core-e`, which this crate does not depend on, so the pairs arrive as a plain value).
pub fn explain_looping_routes(song: &Song, from: &[i32], to: &[i32], loops: &[(i32, i32)]) -> LoopCheck {
    let count = song.mixer.size() as i32;
    let mut asked = 0;
    for &f in from {
        for &t in to {
            if f > 0 && f < count && t > 0 && t < count && f != t && !song.routes(f, t) {
                asked += 1;
            }
        }
    }
    LoopCheck { refused: loops.len() as i32, asked }
}

// ---- "+" after the selected track (`canAddTrackAfterSelected`, round 190vt) ----

/// Whether a blank insert can be added right after `selected`: not the Master or the Current track, and the
/// mixer is not full.
pub fn can_add_track_after_selected(song: &Song, selected: i32) -> bool {
    selected > 0
        && selected < song.mixer.size() as i32
        && !is_current_track(song, selected)
        && room_for_inserts(song) > 0
}

// ---- copy / paste mixer track states (round 190nz) ----

/// The states a copy captures: the tracks sorted, the out-of-range ones dropped (the C++ sorts first, then
/// keeps the in-range ones; it does not deduplicate).
pub fn copy_track_state_indices(mixer_len: i32, tracks: &mut [i32]) -> Vec<i32> {
    tracks.sort_unstable();
    tracks.iter().copied().filter(|&t| t >= 0 && t < mixer_len).collect()
}

/// Where pasted states land, as (target track, state index) pairs: one state goes to every target; several go
/// in order to the first target and the tracks after it, or to the selected targets when as many are selected
/// (`pasteTrackStates`; `targets` is sorted in place, out-of-range targets dropped as the edit skips them).
pub fn paste_track_assignments(state_count: usize, targets: &mut [i32], mixer_len: i32) -> Vec<(i32, usize)> {
    targets.sort_unstable();
    if state_count == 0 || targets.is_empty() {
        return Vec::new();
    }
    let n = if state_count == 1 { targets.len() } else { state_count };
    let mut out = Vec::new();
    for i in 0..n {
        let t = if state_count == 1 {
            targets[i]
        } else if targets.len() == state_count {
            targets[i]
        } else {
            targets[0] + i as i32
        };
        if t >= 0 && t < mixer_len {
            out.push((t, if state_count == 1 { 0 } else { i }));
        }
    }
    out
}

// ---- mixer presets (`mixerpresets::isMixerPreset`, round 167q) ----

/// LYNX's mixer track state extension (`ProjectFile::mixerTrackStateExtension`).
pub const MIXER_TRACK_STATE_EXTENSION: &str = ".lynxtrack";

/// Whether `file_name` is a mixer preset: a `.lynxtrack` state, or an `.fst` inside a "Mixer presets" folder
/// (any parent, case-insensitive), or `bytes_look_like_preset` (`flp::looksLikeMixerPreset` over the file's
/// bytes, the host's read). The C++ `isMixerPreset`.
pub fn is_mixer_preset(file_name: &str, parent_names: &[&str], bytes_look_like_preset: bool) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(MIXER_TRACK_STATE_EXTENSION) {
        return true;
    }
    if !lower.ends_with(".fst") {
        return false;
    }
    if parent_names.iter().any(|p| p.eq_ignore_ascii_case("Mixer presets")) {
        return true;
    }
    bytes_look_like_preset
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::song::fader_gain;

    fn track_with(channel: i32, mode: OutputMode) -> MixerTrack {
        MixerTrack { output_channel: channel, output_mode: mode, ..Default::default() }
    }

    #[test]
    fn the_addable_list_is_the_cpp_menu_order() {
        let list = addable_effects();
        assert_eq!(list.len(), 153);
        assert_eq!(list[0], EffectKind::Eq);
        assert_eq!(list[list.len() - 1], EffectKind::Edison);
        let mut deduped = list.to_vec();
        deduped.sort_by_key(|k| *k as i32);
        deduped.dedup();
        assert_eq!(deduped.len(), list.len(), "no duplicates");
        let at = |k: EffectKind| list.iter().position(|&x| x == k).unwrap();
        assert!(at(EffectKind::FormulaController) < at(EffectKind::HardwareInsert));
        assert!(at(EffectKind::HardwareInsert) < at(EffectKind::FruityLimiter));
        assert!(at(EffectKind::LynxTune) < at(EffectKind::FormulaController));
    }

    #[test]
    fn fl_effects_start_at_the_formula_controller_except_the_outboard_insert() {
        assert!(!is_fl_effect(EffectKind::Eq));
        assert!(!is_fl_effect(EffectKind::LynxTune));
        assert!(!is_fl_effect(EffectKind::PocketEq));
        assert!(is_fl_effect(EffectKind::FormulaController));
        assert!(is_fl_effect(EffectKind::FruityLimiter));
        assert!(is_fl_effect(EffectKind::Maximus));
        assert!(is_fl_effect(EffectKind::Edison));
        assert!(!is_fl_effect(EffectKind::HardwareInsert)); // LYNX's, sitting in FL's block
        assert!(!is_fl_effect(EffectKind::Plugin)); // not addable at all
        assert!(!is_fl_effect(EffectKind::Parallel));
    }

    #[test]
    fn addable_names_get_their_suffixes() {
        let unavail = NativeEffectInfo { available: false, beta: false };
        let beta = NativeEffectInfo { available: true, beta: true };
        let plain = NativeEffectInfo { available: true, beta: false };
        // LYNX's own pitch effects are tagged first, whatever the native state is.
        assert_eq!(addable_effect_name(EffectKind::PitchShift, "Pitch Shifter", Some(&unavail)), "Pitch Shifter (LYNX SHARE)");
        assert_eq!(addable_effect_name(EffectKind::PitchCorrect, "Pitcher", None), "Pitcher (LYNX SHARE)");
        assert_eq!(addable_effect_name(EffectKind::Maximus, "Maximus", Some(&unavail)), "Maximus (requires FL Studio)");
        assert_eq!(addable_effect_name(EffectKind::Maximus, "Maximus", Some(&beta)), "Maximus (beta)");
        assert_eq!(addable_effect_name(EffectKind::Maximus, "Maximus", Some(&plain)), "Maximus");
        assert_eq!(addable_effect_name(EffectKind::Compressor, "Compressor", None), "Compressor");
        assert!(!addable_effect_available(Some(&unavail)));
        assert!(addable_effect_available(Some(&beta)));
        assert!(addable_effect_available(None));
    }

    #[test]
    fn fader_db_text() {
        assert_eq!(fader_to_db(0.0), "-\u{221e}");
        assert_eq!(fader_to_db(0.0001), "-\u{221e}");
        assert_eq!(fader_to_db(-1.0), "-\u{221e}");
        assert_eq!(fader_to_db(0.8), "0.0"); // FL's unity spot
        assert!((fader_gain(0.8) - 1.0).abs() < 1e-6);
        assert_eq!(fader_to_db(1.0), "+5.6");
        assert_eq!(fader_to_db(0.4), "-12.7");
    }

    #[test]
    fn stereo_width_text_and_parse() {
        assert_eq!(stereo_text(0.0), "Normal width");
        assert_eq!(stereo_text(0.004), "Normal width");
        assert_eq!(stereo_text(-0.5), "50% wider");
        assert_eq!(stereo_text(0.37), "37% narrower");
        assert_eq!(stereo_text(1.0), "Mono");
        assert_eq!(stereo_text(-1.0), "100% wider");
        assert_eq!(stereo_from_text("mono"), Some(1.0));
        assert_eq!(stereo_from_text("MONO-ish"), Some(1.0));
        assert_eq!(stereo_from_text("normal"), Some(0.0));
        assert_eq!(stereo_from_text("n"), Some(0.0));
        assert_eq!(stereo_from_text("50% wider"), Some(-0.5));
        assert_eq!(stereo_from_text("25% narrower"), Some(0.25));
        assert_eq!(stereo_from_text("-30"), Some(-0.3));
        assert_eq!(stereo_from_text("40% mais largo"), Some(-0.4));
        assert_eq!(stereo_from_text("50,5"), Some(0.505));
        assert_eq!(stereo_from_text(""), None);
        assert_eq!(stereo_from_text("abc"), None);
        assert_eq!(stereo_from_text("+-."), None);
        assert_eq!(stereo_from_text("wide 50"), None); // the number must lead
    }

    #[test]
    fn output_targets_and_availability() {
        assert_eq!(output_channels_of(-1, OutputMode::Stereo), (0, 0));
        assert_eq!(output_channels_of(-2, OutputMode::MonoSum), (0, 0));
        assert_eq!(output_channels_of(2, OutputMode::Stereo), (2, 2));
        assert_eq!(output_channels_of(2, OutputMode::MonoLeft), (2, 1));
        assert!(output_available(2, OutputMode::Stereo, 4));
        assert!(!output_available(3, OutputMode::Stereo, 4));
        assert!(output_available(3, OutputMode::MonoSum, 4));
        assert!(!output_available(0, OutputMode::Stereo, 0));
        assert_eq!(mode_suffix(OutputMode::Stereo), "");
        assert_eq!(mode_suffix(OutputMode::MonoSum), " (mono)");
        assert_eq!(mode_suffix(OutputMode::MonoLeft), " (mono, L)");
        let names: Vec<String> = ["Out 1", "Out 2", "Out 3", "Out 4"].iter().map(|s| s.to_string()).collect();
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::MonoSum, &names, true), "Out 1 - Out 2");
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::MonoSum, &names, false), "(none)");
        assert_eq!(output_target_name(2, OutputMode::MonoSum, &names, false), "Out 3 (mono)");
        assert_eq!(output_target_name(6, OutputMode::Stereo, &names, false), "Out 7 - Out 8 (missing)");
        assert_eq!(output_target_name(-1, OutputMode::Stereo, &names, false), "(none)");
    }

    #[test]
    fn output_label_and_custom_flag() {
        let names: Vec<String> = ["Out 1", "Out 2", "Out 3", "Out 4"].iter().map(|s| s.to_string()).collect();
        let open_all = |_: i32| true;
        let mixer = vec![track_with(OUTPUT_DEFAULT, OutputMode::MonoSum), track_with(2, OutputMode::Stereo)];
        assert_eq!(output_label(&mixer, 0, &names, open_all, false), "Out 1 - Out 2"); // Master's default pair
        assert_eq!(output_label(&mixer, 0, &names, open_all, true), "\u{2192} 1-2");
        assert_eq!(output_label(&mixer, 1, &names, open_all, false), "Out 3 - Out 4");
        assert!(!output_is_custom(&mixer, 0));
        assert!(output_is_custom(&mixer, 1));
        assert!(!output_is_custom(&mixer, 9));
        assert_eq!(output_label(&mixer, 9, &names, open_all, false), "");

        let mixer = vec![track_with(4, OutputMode::Stereo), track_with(-1, OutputMode::Stereo), track_with(2, OutputMode::MonoLeft)];
        assert!(output_is_custom(&mixer, 0)); // a non-default Master target
        assert_eq!(output_label(&mixer, 1, &names, open_all, false), "(none)");
        assert_eq!(output_label(&mixer, 2, &names, open_all, true), "\u{2192} 3 L");
        // a closed second channel makes a stereo target missing, in both forms
        let open_first_only = |c: i32| c != 5;
        assert_eq!(output_label(&mixer, 0, &names, open_all, false), "Out 5 - Out 6 (missing)");
        assert_eq!(output_label(&mixer, 0, &names, open_first_only, true), "\u{2192} 5-6 ?");
        // mono sum badge gets " m"
        let mixer = vec![MixerTrack::default(), track_with(0, OutputMode::MonoSum)];
        assert_eq!(output_label(&mixer, 1, &names, open_all, true), "\u{2192} 1 m");
        assert_eq!(output_label(&mixer, 1, &names, open_all, false), "Out 1 (mono)");
    }

    #[test]
    fn latency_texts_and_conversions() {
        let mut t = MixerTrack { latency_ms: 10.0, ..Default::default() };
        assert_eq!(manual_latency_text(&t, 48000.0), "+10.00 ms / +480 smp");
        assert_eq!(manual_latency_text(&t, 0.0), "+10.00 ms / 0 smp"); // rate clamped to 1 Hz: 0 samples
        t.latency_ms = -2.5;
        assert_eq!(manual_latency_text(&t, 48000.0), "-2.50 ms / -120 smp");
        t.latency_ms = 0.0;
        assert_eq!(manual_latency_text(&t, 48000.0), "(none)");

        assert_eq!(track_latency_ms(&[480, 960], 1, 48000.0), 20.0);
        assert_eq!(track_latency_ms(&[480], 5, 48000.0), 0.0);
        assert_eq!(track_latency_ms(&[480], -1, 48000.0), 0.0);
        t.latency_ms = 10.0;
        assert_eq!(auto_latency_ms(30.0, &t, 48000.0), 20.0);
        assert_eq!(auto_latency_ms(10.0, &t, 48000.0), 0.0); // the <0.005 snap

        assert_eq!(clamp_track_latency_ms(99999.0), Some(5000.0));
        assert_eq!(clamp_track_latency_ms(-99999.0), Some(-5000.0));
        assert_eq!(clamp_track_latency_ms(f64::NAN), None);
        assert_eq!(clamp_track_latency_ms(f64::INFINITY), None);

        assert_eq!(latency_value_in_unit(&t, 0, 48000.0, 120.0), "10.00");
        assert_eq!(latency_value_in_unit(&t, 1, 48000.0, 120.0), "480");
        assert_eq!(latency_value_in_unit(&t, 2, 48000.0, 120.0), "0.020000");
        assert_eq!(latency_value_in_unit(&t, 7, 48000.0, 0.0), "0.000167"); // beats; bpm clamped to 1
        assert_eq!(latency_unit_label(0), "Latency (ms)");
        assert_eq!(latency_unit_label(9), "Latency (beats)");
        assert_eq!(latency_ms_from_unit_value(10.0, 0, 48000.0, 120.0), 10.0);
        assert_eq!(latency_ms_from_unit_value(480.0, 1, 48000.0, 120.0), 10.0);
        assert_eq!(latency_ms_from_unit_value(0.02, 2, 48000.0, 120.0), 10.0);
        assert_eq!(latency_from_ms(10.0, 30.0, 20.0), Some(20.0));
        assert_eq!(latency_from_ms(0.0, 5.0, 20.0), None); // would go negative: the menu warns
    }

    #[test]
    fn recording_notice_texts_and_the_explain_dialog() {
        let notice = |issue| RecordingNotice { issue, track: 3, detail: "7".to_string() };
        assert_eq!(issue_text(&notice(InputIssue::InsertWithoutInput)), "Insert 3 is armed but has no audio input, so it records nothing.");
        assert_eq!(issue_text(&notice(InputIssue::Failed)), "The audio input could not be used: 7");
        assert!(issue_text(&notice(InputIssue::LowDisk)).contains("about 7 minute(s)"));
        assert!(issue_text(&notice(InputIssue::RecordSafe)).contains("Insert 3 is record safe"));
        assert!(issue_text(&notice(InputIssue::FramesLost)).contains("7 sample(s) became silence"));
        assert_eq!(issue_text(&notice(InputIssue::None)), "");
        assert!(about_the_device(InputIssue::NoDevice));
        assert!(about_the_device(InputIssue::Failed));
        assert!(!about_the_device(InputIssue::SilentTake));
        assert!(!about_the_device(InputIssue::None));

        assert_eq!(recording_explanation(&notice(InputIssue::None), true), None);
        let (title, _, buttons) = recording_explanation(&notice(InputIssue::NoDevice), true).unwrap();
        assert_eq!(title, "Audio input needed");
        assert_eq!(buttons, vec!["Audio settings...", "Close"]);
        let (_, _, buttons) = recording_explanation(&notice(InputIssue::NoDevice), false).unwrap();
        assert_eq!(buttons, vec!["OK"]); // no handler set: plain OK even for a device issue
        let (title, _, buttons) = recording_explanation(&notice(InputIssue::LowDisk), true).unwrap();
        assert_eq!(title, "Recording");
        assert_eq!(buttons, vec!["OK"]);
    }

    #[test]
    fn arm_hint_names_the_point_file_and_dry_input() {
        let base = "Record arm: Rec + Play records this insert into a Playlist clip  [RMB] record to a file";
        assert_eq!(arm_hint(&[], 0), base);
        let mut mt = MixerTrack::default();
        assert_eq!(arm_hint(std::slice::from_ref(&mt), 0), format!("Recording: Post EQ  {base}"));
        mt.record_source = RecordSource::ExternalInput;
        mt.record_dry_too = true; // dry input is not added on External input only
        assert_eq!(arm_hint(std::slice::from_ref(&mt), 0), format!("Recording: External input only  {base}"));
        mt.record_source = RecordSource::PostEffects;
        mt.record_to = "/home/u/takes/song_2026-01-01_Insert 1.wav".to_string();
        assert_eq!(
            arm_hint(std::slice::from_ref(&mt), 0),
            format!("Record to: song_2026-01-01_Insert 1.wav  Recording: Post effects + dry input  {base}")
        );
        assert_eq!(arm_hint(std::slice::from_ref(&mt), 4), base); // out of range: the base text
    }

    #[test]
    fn double_monitoring_finds_the_first_insert_on_the_masters_input() {
        let input = |c: i32, name: &str| MixerTrack { input_channel: c, name: name.to_string(), ..Default::default() };
        let mixer = vec![input(0, "Master"), input(2, "Keys"), input(1, "")];
        assert_eq!(double_monitoring_insert(&mixer, 0), Some((2, "Insert 2".to_string())));
        assert_eq!(double_monitoring_insert(&mixer, 1), None); // Keys is on channel 2 only
        assert_eq!(double_monitoring_insert(&mixer, 2), Some((2, "Insert 2".to_string())));
        assert_eq!(double_monitoring_insert(&mixer, 9), None);
        let mut no_master_input = mixer.clone();
        no_master_input[0].input_channel = -1;
        assert_eq!(double_monitoring_insert(&no_master_input, 0), None);
        let mut master_off = mixer.clone();
        master_off[0].monitor = InputMonitor::Off;
        assert_eq!(double_monitoring_insert(&master_off, 0), None);
        assert!(double_monitoring_message("Keys").contains("without Keys's effects"));
    }

    #[test]
    fn a_send_knob_is_a_fader_with_a_120_px_sweep() {
        let spec = send_spec("Send 1");
        assert_eq!(spec.name, "Send 1");
        assert_eq!((spec.minimum, spec.maximum), (0.0, 1.0));
        assert_eq!(spec.default_value, UNITY_FADER as f64);
        assert_eq!(spec.pixels_for_range, 120.0);
        // FL's fader wheel law comes along: 1 % a notch in Pattern, Ctrl fine, the 0 dB stop
        assert_eq!(spec.fl_wheel_step, 1.0 / 125.0);
        assert_eq!(spec.fl_wheel_stop, Some(UNITY_FADER as f64));
        assert_eq!(spec.text(UNITY_FADER as f64), "0.0 dB");
    }

    #[test]
    fn a_meter_levels_colour_follows_the_themes_thresholds() {
        let colours = MeterColours { low: 1, mid: 2, clip: 3 };
        let db = |g: f32| 10f32.powf(g / 20.0);
        // at the thresholds: red first, then yellow (both inclusive)
        assert_eq!(meter_zone_colour(db(0.0), -6.0, 0.0, colours), 3);
        assert_eq!(meter_zone_colour(db(-6.0), -6.0, 0.0, colours), 2);
        assert_eq!(meter_zone_colour(db(-6.1), -6.0, 0.0, colours), 1);
        assert_eq!(meter_zone_colour(0.0, -6.0, 0.0, colours), 1); // silence: -100 dB
        // red is checked first even when the thresholds cross
        assert_eq!(meter_zone_colour(db(-6.0), 0.0, -10.0, colours), 3);
        // a gain above 1 clips too
        assert_eq!(meter_zone_colour(2.0, -6.0, 0.0, colours), 3);
    }

    #[test]
    fn meter_position_follows_each_law() {
        // from core/MeterScale.h via the fitted captures (Q1b / details190mf, details190lx):
        // Straight: 0 dB (gain 1) sits 60/66 up; FL normal / alternate laws as in lynx-core's tests.
        assert!((meter_position_with_law(1.0, MeterLaw::Straight) - 60.0 / 66.0).abs() < 1e-6);
        assert_eq!(meter_position_with_law(0.0, MeterLaw::FlNormal), 0.0);
        assert!((meter_position_with_law(1.0, MeterLaw::FlNormal) - 293.0 / 346.0).abs() < 0.004);
        assert!((meter_position_with_law(1.0, MeterLaw::FlAlternate) - 293.0 / 346.0).abs() < 0.004);
        // the current-law form agrees with whichever law is current
        assert_eq!(meter_position(1.0), meterscale::position(1.0, meterscale::current()));
    }

    #[test]
    fn loop_check_counts_asked_and_names_the_first_loop() {
        // Q1b190rxTests.inc q1b190rx_looping_routes (the loops themselves are lynx-core-e's; here the
        // asked count / notice of MixerComponent.cpp's explainLoopingRoutes over 2->4->5).
        let mut song = Song::default();
        // Song::default's mixer: Master + inserts; grow to 6 tracks (0..=5)
        while song.mixer.size() < 6 {
            let n = song.mixer.size();
            song.mixer.push(MixerTrack { name: format!("Insert {n}"), ..Default::default() });
        }
        song.set_route(2, 4, true, 1.0);
        let mixer: Vec<MixerTrack> = song.mixer.iter().cloned().collect();
        // already routed 2->4: not asked; 4->2 and 5->2 are
        let check = explain_looping_routes(&song, &[2, 4, 5], &[2], &[(4, 2)]);
        assert_eq!(check.asked, 2);
        assert_eq!(check.refused, 1);
        assert!(!check.nothing_to_do());
        let all = explain_looping_routes(&song, &[4], &[2], &[(4, 2), (4, 2)]);
        assert_eq!(all, LoopCheck { refused: 2, asked: 1 });
        assert!(!all.nothing_to_do());
        let one = explain_looping_routes(&song, &[4], &[2], &[(4, 2)]);
        assert!(one.nothing_to_do());
        assert_eq!(explain_looping_routes(&song, &[0, 4], &[0, 99], &[]), LoopCheck::default());
        // names: default insert, custom name (trimmed), out of range
        assert_eq!(insert_display_name(&mixer, 4), "Insert 4");
        let mut named = mixer.clone();
        named[3].name = "  Keys ".to_string();
        named[4].name = "Insert 4".to_string();
        assert_eq!(insert_display_name(&named, 3), "Insert 3 (Keys)");
        assert_eq!(insert_display_name(&named, 4), "Insert 4");
        let (text, detail) = loop_notice_texts(&named, &[(3, 4), (5, 4)]).unwrap();
        assert_eq!(text, "Insert 3 (Keys) can't be routed to Insert 4: that would make a loop");
        assert_eq!(detail, "The sound of Insert 4 already reaches Insert 3 (Keys). 1 more route(s) would make a loop too.");
        assert_eq!(loop_notice_texts(&named, &[]), None);
    }

    #[test]
    fn add_after_selected_needs_an_insert_that_is_not_current() {
        let mut song = Song::default();
        while song.mixer.size() < 4 {
            let n = song.mixer.size();
            song.mixer.push(MixerTrack { name: format!("Insert {n}"), ..Default::default() });
        }
        assert!(can_add_track_after_selected(&song, 1));
        assert!(!can_add_track_after_selected(&song, 0)); // the Master
        assert!(!can_add_track_after_selected(&song, 4)); // past the end
        assert!(!can_add_track_after_selected(&song, -1));
        let last = song.mixer.size() as i32 - 1;
        song.mixer.edit()[last as usize].current = true;
        assert!(!can_add_track_after_selected(&song, last)); // the Current track
    }

    #[test]
    fn paste_assignments_match_paste_track_states() {
        // copy: sorted, in-range only, duplicates kept
        let mut tracks = [5, 1, 99, 1, -2];
        assert_eq!(copy_track_state_indices(6, &mut tracks), vec![1, 1, 5]);
        // one state to every selected target (sorted)
        let mut targets = [3, 1];
        assert_eq!(paste_track_assignments(1, &mut targets, 6), vec![(1, 0), (3, 0)]);
        // as many states as targets: in order
        let mut targets = [4, 2];
        assert_eq!(paste_track_assignments(2, &mut targets, 6), vec![(2, 0), (4, 1)]);
        // more states than targets: from the first target onward, in range only
        let mut targets = [4];
        assert_eq!(paste_track_assignments(3, &mut targets, 6), vec![(4, 0), (5, 1)]);
        let mut targets = [5];
        assert_eq!(paste_track_assignments(3, &mut targets, 6), vec![(5, 0)]);
        // nothing to paste / nowhere to paste
        let mut targets = [1];
        assert!(paste_track_assignments(0, &mut targets, 6).is_empty());
        assert!(paste_track_assignments(1, &mut [], 6).is_empty());
    }

    #[test]
    fn a_preset_is_a_lynxtrack_an_fst_in_mixer_presets_or_preset_bytes() {
        assert!(is_mixer_preset("x.lynxtrack", &[], false));
        assert!(is_mixer_preset("X.LYNXTRACK", &[], false));
        assert!(!is_mixer_preset("x.fst", &[], false));
        assert!(is_mixer_preset("x.fst", &["Presets", "mixer presets"], false));
        assert!(is_mixer_preset("x.FST", &["Mixer Presets"], false));
        assert!(is_mixer_preset("x.fst", &[], true));
        assert!(!is_mixer_preset("x.wav", &["Mixer presets"], true));
        assert!(!is_mixer_preset("x.lynxtrack.fst", &[], false));
    }
}
