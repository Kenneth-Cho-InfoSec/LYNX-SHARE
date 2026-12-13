//! The Export window's choices and the plain logic of exporting. Port of the JUCE-free part of
//! `src/core/ExportOptions.{h,cpp}`.
//!
//! What is here: the formats and their settings, remembering them between sessions, presets, the size estimate,
//! the M4A decimation, tail handling, mono conversion and file naming. What is not: the parts that build the song to
//! render or walk the mixer (`makeRenderSong`, `stemTracks`, `planStemTap`, ...) live with the engine that renders
//! them; see PORTING.md.

use std::collections::BTreeMap;

use lynx_core::preferences::parse_key_values;
use lynx_core::song::meter::{Meter, PPQ};

use crate::export_naming;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Wav,
    Mp3,
    Ogg,
    Flac,
    Aiff,
    Aac,
}

pub const FORMAT_COUNT: usize = 6;

pub const ALL_FORMATS: [Format; FORMAT_COUNT] =
    [Format::Wav, Format::Mp3, Format::Ogg, Format::Flac, Format::Aiff, Format::Aac];
const ALL_FORMATS_MASK: u32 = (1 << FORMAT_COUNT) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TailMode {
    Cut,
    #[default]
    Leave,
    Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Range {
    #[default]
    Song,
    Pattern,
    Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Stems {
    #[default]
    None,
    MixerTracks,
    Channels,
    ChannelsDry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DitherMode {
    None,
    Tpdf,
    #[default]
    Shaped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Channels {
    #[default]
    Stereo,
    MonoMerged,
    MonoLeft,
    MonoRight,
    HardwareOutputs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub format: Format,
    pub wav_bits: i32,
    pub flac_bits: i32,
    pub flac_level: i32,
    pub mp3_kbps: i32,
    pub ogg_kbps: i32,
    pub aiff_bits: i32,
    pub aac_kbps: i32,
    pub sample_rate: f64,
    pub dither: DitherMode,
    pub tail: TailMode,
    pub max_tail_seconds: f64,
    pub range: Range,
    pub loops: i32,
    pub stems: Stems,
    pub stems_include_master: bool,
    pub stems_include_current: bool,
    pub current_source: i32,
    pub normalize: bool,
    pub master_effects: bool,
    pub insert_effects: bool,
    pub trim_pdc: bool,
    pub hq_all_plugins: bool,
    pub plugin_warm_up: bool,
    pub show_when_done: bool,
    pub disable_max_polyphony: bool,
    pub more_formats: u32,
    pub channels: Channels,
    pub save_tempo: bool,
    pub loop_markers: bool,
    pub playlist_markers: bool,
    pub master: bool,
    pub master_lufs: f64,
    pub sections: bool,
    pub song_sections: bool,
    pub name_template: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            format: Format::Wav,
            wav_bits: 24,
            flac_bits: 24,
            flac_level: 5,
            mp3_kbps: 320,
            ogg_kbps: 256,
            aiff_bits: 24,
            aac_kbps: 192,
            sample_rate: 44100.0,
            dither: DitherMode::Shaped,
            tail: TailMode::Leave,
            max_tail_seconds: 12.0,
            range: Range::Song,
            loops: 1,
            stems: Stems::None,
            stems_include_master: false,
            stems_include_current: false,
            current_source: -1,
            normalize: false,
            master_effects: true,
            insert_effects: true,
            trim_pdc: true,
            hq_all_plugins: true,
            plugin_warm_up: true,
            show_when_done: false,
            disable_max_polyphony: true,
            more_formats: 0,
            channels: Channels::Stereo,
            save_tempo: false,
            loop_markers: true,
            playlist_markers: true,
            master: false,
            master_lufs: -14.0,
            sections: false,
            song_sections: false,
            name_template: export_naming::DEFAULT_TEMPLATE.to_owned(),
        }
    }
}

pub fn mp3_bitrates() -> &'static [i32] {
    &[96, 128, 160, 192, 224, 256, 320]
}

pub fn ogg_bitrates() -> &'static [i32] {
    &[64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 500]
}

pub fn aac_bitrates() -> &'static [i32] {
    &[96, 128, 160, 192]
}

pub fn sample_rates() -> &'static [f64] {
    &[44100.0, 48000.0, 88200.0, 96000.0, 192000.0]
}

/// ".wav", ".mp3", ".ogg", ".flac", ".aif", ".m4a".
pub fn extension(format: Format) -> &'static str {
    match format {
        Format::Mp3 => ".mp3",
        Format::Ogg => ".ogg",
        Format::Flac => ".flac",
        Format::Aiff => ".aif",
        Format::Aac => ".m4a",
        Format::Wav => ".wav",
    }
}

/// The name the window shows: "WAV", "MP3", "OGG", "FLAC", "AIFF", "M4A".
pub fn format_name(format: Format) -> &'static str {
    match format {
        Format::Mp3 => "MP3",
        Format::Ogg => "OGG",
        Format::Flac => "FLAC",
        Format::Aiff => "AIFF",
        Format::Aac => "M4A",
        Format::Wav => "WAV",
    }
}

/// Every format the export writes, `format` first, then the others of `more_formats` in the window's order.
pub fn formats_of(o: &Options) -> Vec<Format> {
    let mut out = vec![o.format];
    for f in ALL_FORMATS {
        if f != o.format && (o.more_formats & (1u32 << f as i32)) != 0 {
            out.push(f);
        }
    }
    out
}

/// FL's LastExportedFormats bit for a format (AIFF has no box in FL: 0).
pub fn fl_format_bit(f: Format) -> u32 {
    match f {
        Format::Wav => 0x8,
        Format::Mp3 => 0x10,
        Format::Ogg => 0x20,
        Format::Flac => 0x40,
        Format::Aac => 0x200,
        Format::Aiff => 0,
    }
}

pub fn fl_last_exported_mask(o: &Options) -> u32 {
    let mut mask = fl_format_bit(o.format);
    for f in ALL_FORMATS {
        if (o.more_formats & (1u32 << f as i32)) != 0 {
            mask |= fl_format_bit(f);
        }
    }
    mask
}

pub fn with_fl_last_exported(mut o: Options, mask: u32) -> Options {
    let mask = if !(8..=0x3FF).contains(&mask) { 8 } else { mask };
    let mut chosen: Vec<Format> = ALL_FORMATS.into_iter().filter(|f| fl_format_bit(*f) != 0 && (mask & fl_format_bit(*f)) != 0).collect();
    if chosen.is_empty() {
        chosen.push(Format::Wav);
    }
    o.format = chosen[0];
    o.more_formats = 0;
    for f in &chosen[1..] {
        o.more_formats |= 1u32 << *f as i32;
    }
    o
}

pub fn with_single_format(mut o: Options, f: Format) -> Options {
    o.format = f;
    o.more_formats = 0;
    o
}

/// Bits per sample written to the file (32 = float WAV; the lossy formats report 16).
pub fn file_bits(o: &Options) -> i32 {
    match o.format {
        Format::Wav => o.wav_bits,
        Format::Flac => o.flac_bits,
        Format::Aiff => o.aiff_bits,
        _ => 16,
    }
}

/// Whether dither is applied: integer output of 16 or 24 bits with dither on.
pub fn uses_dither(o: &Options) -> bool {
    if o.dither == DitherMode::None {
        return false;
    }
    match o.format {
        Format::Wav => o.wav_bits == 16 || o.wav_bits == 24,
        Format::Flac | Format::Aiff => true,
        _ => false,
    }
}

/// MP3 is limited to MPEG-1 rates: higher project rates are encoded at 48 or 44.1 kHz.
pub fn mp3_sample_rate(rate: f64) -> f64 {
    if rate == 32000.0 || rate == 44100.0 || rate == 48000.0 {
        return rate;
    }
    if rate % 11025.0 == 0.0 { 44100.0 } else { 48000.0 }
}

/// The halving factor that brings `rate` to 44.1 or 48 kHz; 0 = not possible.
pub fn aac_decimation(rate: f64) -> i32 {
    let mut factor = 1;
    while factor <= 16 {
        if rate == 44100.0 * factor as f64 || rate == 48000.0 * factor as f64 {
            return factor;
        }
        factor *= 2;
    }
    0
}

pub fn aac_sample_rate(rate: f64) -> f64 {
    let factor = aac_decimation(rate);
    if factor > 0 { rate / factor as f64 } else { 0.0 }
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..64 {
        let t = x / (2.0 * k as f64);
        term *= t * t;
        sum += term;
        if term < sum * 1.0e-17 {
            break;
        }
    }
    sum
}

/// One halving stage: rate -> rate/2, keeping up to `pass` and removing everything from `stop` up first.
fn halve(x: &[f32], rate: f64, pass: f64, stop: f64) -> Vec<f32> {
    const ATTENUATION: f64 = 95.0;
    let beta = 0.1102 * (ATTENUATION - 8.7);
    let width = 2.0 * std::f64::consts::PI * (stop - pass) / rate;
    let mut taps = ((ATTENUATION - 7.95) / (2.285 * width)).ceil() as i32 + 1;
    taps |= 1;
    let half = taps / 2;
    let cutoff = (pass + stop) * 0.5 / rate;
    let mut h = vec![0.0f64; half as usize + 1];
    let mut sum = 0.0;
    for j in 0..=half {
        let t = j as f64 / half as f64;
        let window = bessel_i0(beta * (1.0 - t * t).max(0.0).sqrt()) / bessel_i0(beta);
        let arg = 2.0 * std::f64::consts::PI * cutoff * j as f64;
        h[j as usize] = if j == 0 { 2.0 * cutoff } else { arg.sin() / (std::f64::consts::PI * j as f64) } * window;
        sum += if j == 0 { h[0] } else { 2.0 * h[j as usize] };
    }
    for v in &mut h {
        *v /= sum;
    }

    let n = x.len() as i64;
    let at = |i: i64| if i >= 0 && i < n { x[i as usize] as f64 } else { 0.0 };
    let mut out = Vec::with_capacity(((n + 1) / 2) as usize);
    for m in 0..(n + 1) / 2 {
        let c = 2 * m;
        let mut acc = h[0] * at(c);
        for j in 1..=half as i64 {
            acc += h[j as usize] * (at(c - j) + at(c + j));
        }
        out.push(acc as f32);
    }
    out
}

/// Lowers the rate of `x` by `factor` (a power of two) in halving stages, keeping the input's timing.
pub fn decimate(x: &[f32], rate: f64, factor: i32) -> Vec<f32> {
    if factor <= 1 || (factor & (factor - 1)) != 0 || rate <= 0.0 {
        return x.to_vec();
    }
    let target = rate / factor as f64;
    let pass = 20000.0f64.min(0.45 * target);
    let mut y = x.to_vec();
    let mut r = rate;
    while r > target * 1.5 {
        let last = r * 0.5 <= target * 1.5;
        let stop = if last { target * 0.5 } else { r * 0.5 - target * 0.5 };
        y = halve(&y, r, pass, stop);
        r *= 0.5;
    }
    y
}

fn nearest<T: Copy + PartialOrd + Into<f64>>(list: &[T], value: T) -> T {
    let mut best = list[0];
    let v: f64 = value.into();
    for &candidate in list {
        let c: f64 = candidate.into();
        let b: f64 = best.into();
        if (c - v).abs() < (b - v).abs() {
            best = candidate;
        }
    }
    best
}

fn to_int(kv: &BTreeMap<String, String>, key: &str, fallback: i32) -> i32 {
    kv.get(key).and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(fallback)
}

fn to_double(kv: &BTreeMap<String, String>, key: &str, fallback: f64) -> f64 {
    kv.get(key).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(fallback)
}

fn to_bool(kv: &BTreeMap<String, String>, key: &str, fallback: bool) -> bool {
    to_int(kv, key, if fallback { 1 } else { 0 }) != 0
}

/// The options with every value in range (bad or unknown values fall back to the defaults).
pub fn clamped(mut o: Options) -> Options {
    let d = Options::default();
    o.name_template = o.name_template.replace('\n', "").replace('\r', "");
    if o.name_template.chars().all(|c| c == ' ') {
        o.name_template = d.name_template;
    }
    if !(0..FORMAT_COUNT as i32).contains(&(o.format as i32)) {
        o.format = d.format;
    }
    if ![16, 24, 32].contains(&o.wav_bits) {
        o.wav_bits = d.wav_bits;
    }
    if ![16, 24].contains(&o.flac_bits) {
        o.flac_bits = d.flac_bits;
    }
    if ![16, 24].contains(&o.aiff_bits) {
        o.aiff_bits = d.aiff_bits;
    }
    o.flac_level = o.flac_level.clamp(0, 8);
    o.mp3_kbps = nearest(mp3_bitrates(), o.mp3_kbps);
    o.ogg_kbps = nearest(ogg_bitrates(), o.ogg_kbps);
    o.aac_kbps = nearest(aac_bitrates(), o.aac_kbps);
    o.sample_rate = nearest(sample_rates(), o.sample_rate);
    if !(0..=2).contains(&(o.dither as i32)) {
        o.dither = d.dither;
    }
    if !(0..=2).contains(&(o.tail as i32)) {
        o.tail = d.tail;
    }
    if !(o.max_tail_seconds >= 0.0) {
        o.max_tail_seconds = d.max_tail_seconds;
    }
    o.max_tail_seconds = o.max_tail_seconds.min(60.0);
    if !(0..=2).contains(&(o.range as i32)) {
        o.range = d.range;
    }
    o.loops = o.loops.clamp(1, 16);
    if !(0..=Stems::ChannelsDry as i32).contains(&(o.stems as i32)) {
        o.stems = d.stems;
    }
    if !(0..=Channels::HardwareOutputs as i32).contains(&(o.channels as i32)) {
        o.channels = d.channels;
    }
    o.more_formats &= ALL_FORMATS_MASK & !(1u32 << o.format as i32);
    if !(o.master_lufs >= -30.0 && o.master_lufs <= -5.0) {
        o.master_lufs = d.master_lufs;
    }
    o
}

/// The music's length in bars.
pub fn length_in_bars(seconds: f64, bpm: f64, meter: Meter) -> f64 {
    if seconds <= 0.0 || bpm <= 0.0 { 0.0 } else { seconds * bpm / 60.0 / (meter.bar() as f64 / PPQ as f64) }
}

/// The file size the options give for `seconds` (every ticked format).
pub fn estimated_bytes(o: &Options, seconds: f64) -> i64 {
    if seconds <= 0.0 {
        return 0;
    }
    let channels = if o.channels == Channels::Stereo || o.channels == Channels::HardwareOutputs { 2.0 } else { 1.0 };
    let mut total = 0i64;
    for f in ALL_FORMATS {
        if f == o.format || (o.more_formats & (1u32 << f as i32)) != 0 {
            total += match f {
                Format::Wav => (seconds * o.sample_rate * channels * (o.wav_bits as f64 / 8.0)) as i64 + 44,
                Format::Flac => (seconds * o.sample_rate * channels * (o.flac_bits as f64 / 8.0) * 0.6) as i64,
                Format::Mp3 => (seconds * o.mp3_kbps as f64 * 1000.0 / 8.0) as i64,
                Format::Ogg => (seconds * o.ogg_kbps as f64 * 1000.0 / 8.0) as i64,
                Format::Aiff => (seconds * o.sample_rate * channels * (o.aiff_bits as f64 / 8.0)) as i64 + 54,
                Format::Aac => (seconds * o.aac_kbps as f64 * 1000.0 / 8.0) as i64,
            };
        }
    }
    total
}

/// The options as "key=value" lines.
pub fn to_text(o: &Options) -> String {
    let mut s = String::new();
    let mut push = |k: &str, v: String| {
        s.push_str(k);
        s.push('=');
        s.push_str(&v);
        s.push('\n');
    };
    push("format", (o.format as i32).to_string());
    push("wavBits", o.wav_bits.to_string());
    push("flacBits", o.flac_bits.to_string());
    push("flacLevel", o.flac_level.to_string());
    push("mp3Kbps", o.mp3_kbps.to_string());
    push("oggKbps", o.ogg_kbps.to_string());
    push("aiffBits", o.aiff_bits.to_string());
    push("aacKbps", o.aac_kbps.to_string());
    push("sampleRate", (o.sample_rate as i32).to_string());
    push("dither", (o.dither as i32).to_string());
    push("tail", (o.tail as i32).to_string());
    push("maxTail", format!("{}", o.max_tail_seconds));
    push("range", (o.range as i32).to_string());
    push("loops", o.loops.to_string());
    push("stems", (o.stems as i32).to_string());
    push("stemsMaster", if o.stems_include_master { "1" } else { "0" }.to_owned());
    push("stemsCurrent", if o.stems_include_current { "1" } else { "0" }.to_owned());
    push("normalize", if o.normalize { "1" } else { "0" }.to_owned());
    push("masterEffects", if o.master_effects { "1" } else { "0" }.to_owned());
    push("insertEffects", if o.insert_effects { "1" } else { "0" }.to_owned());
    push("trimPdc", if o.trim_pdc { "1" } else { "0" }.to_owned());
    push("hqAllPlugins", if o.hq_all_plugins { "1" } else { "0" }.to_owned());
    push("pluginWarmUp", if o.plugin_warm_up { "1" } else { "0" }.to_owned());
    push("showWhenDone", if o.show_when_done { "1" } else { "0" }.to_owned());
    push("disableMaxPolyphony", if o.disable_max_polyphony { "1" } else { "0" }.to_owned());
    push("moreFormats", o.more_formats.to_string());
    push("channels", (o.channels as i32).to_string());
    push("saveTempo", if o.save_tempo { "1" } else { "0" }.to_owned());
    push("loopMarkers", if o.loop_markers { "1" } else { "0" }.to_owned());
    push("playlistMarkers", if o.playlist_markers { "1" } else { "0" }.to_owned());
    push("masterLufs", format!("{}", o.master_lufs));
    push("sections", if o.sections { "1" } else { "0" }.to_owned());
    push("songSections", if o.song_sections { "1" } else { "0" }.to_owned());
    push("nameTemplate", o.name_template.clone());
    s
}

/// The options from "key=value" lines; unknown or bad values fall back to the defaults (clamped).
pub fn from_text(text: &str) -> Options {
    let kv = parse_key_values(text);
    let d = Options::default();
    let mut o = Options {
        format: match to_int(&kv, "format", d.format as i32) {
            1 => Format::Mp3,
            2 => Format::Ogg,
            3 => Format::Flac,
            4 => Format::Aiff,
            5 => Format::Aac,
            _ => Format::Wav,
        },
        wav_bits: to_int(&kv, "wavBits", d.wav_bits),
        flac_bits: to_int(&kv, "flacBits", d.flac_bits),
        flac_level: to_int(&kv, "flacLevel", d.flac_level),
        mp3_kbps: to_int(&kv, "mp3Kbps", d.mp3_kbps),
        ogg_kbps: to_int(&kv, "oggKbps", d.ogg_kbps),
        aiff_bits: to_int(&kv, "aiffBits", d.aiff_bits),
        aac_kbps: to_int(&kv, "aacKbps", d.aac_kbps),
        sample_rate: to_double(&kv, "sampleRate", d.sample_rate),
        dither: match to_int(&kv, "dither", d.dither as i32) {
            0 => DitherMode::None,
            1 => DitherMode::Tpdf,
            _ => DitherMode::Shaped,
        },
        tail: match to_int(&kv, "tail", d.tail as i32) {
            0 => TailMode::Cut,
            2 => TailMode::Wrap,
            _ => TailMode::Leave,
        },
        max_tail_seconds: to_double(&kv, "maxTail", d.max_tail_seconds),
        range: match to_int(&kv, "range", d.range as i32) {
            1 => Range::Pattern,
            2 => Range::Selection,
            _ => Range::Song,
        },
        loops: to_int(&kv, "loops", d.loops),
        stems: match to_int(&kv, "stems", d.stems as i32) {
            1 => Stems::MixerTracks,
            2 => Stems::Channels,
            3 => Stems::ChannelsDry,
            _ => Stems::None,
        },
        stems_include_master: to_bool(&kv, "stemsMaster", d.stems_include_master),
        stems_include_current: to_bool(&kv, "stemsCurrent", d.stems_include_current),
        normalize: to_bool(&kv, "normalize", d.normalize),
        master_effects: to_bool(&kv, "masterEffects", d.master_effects),
        insert_effects: to_bool(&kv, "insertEffects", d.insert_effects),
        trim_pdc: to_bool(&kv, "trimPdc", d.trim_pdc),
        hq_all_plugins: to_bool(&kv, "hqAllPlugins", d.hq_all_plugins),
        plugin_warm_up: to_bool(&kv, "pluginWarmUp", d.plugin_warm_up),
        show_when_done: to_bool(&kv, "showWhenDone", d.show_when_done),
        disable_max_polyphony: to_bool(&kv, "disableMaxPolyphony", d.disable_max_polyphony),
        more_formats: to_int(&kv, "moreFormats", 0).clamp(0, ALL_FORMATS_MASK as i32) as u32,
        channels: match to_int(&kv, "channels", d.channels as i32) {
            1 => Channels::MonoMerged,
            2 => Channels::MonoLeft,
            3 => Channels::MonoRight,
            4 => Channels::HardwareOutputs,
            _ => Channels::Stereo,
        },
        save_tempo: to_bool(&kv, "saveTempo", d.save_tempo),
        loop_markers: to_bool(&kv, "loopMarkers", d.loop_markers),
        playlist_markers: to_bool(&kv, "playlistMarkers", d.playlist_markers),
        master_lufs: to_double(&kv, "masterLufs", d.master_lufs),
        sections: to_bool(&kv, "sections", d.sections),
        song_sections: to_bool(&kv, "songSections", d.song_sections),
        ..d.clone()
    };
    if let Some(t) = kv.get("nameTemplate") {
        if !t.is_empty() {
            o.name_template = t.clone();
        }
    }
    clamped(o)
}

/// A name every file system takes (illegal characters become `_`, no trailing spaces or dots, no leading spaces).
pub fn legal_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    clean.trim_start_matches(' ').to_owned()
}

/// The stem file's name: "<base> - <number> <name><ext>", or the base's `$track` filled per stem.
pub fn stem_file_name(base: &str, number: i32, name: &str, ext: &str) -> String {
    if export_naming::has_stem_wildcard(base) {
        let c = export_naming::Context {
            track: if name.is_empty() { format!("Insert {number}") } else { name.to_owned() },
            ..Default::default()
        };
        return format!("{}{}", export_naming::sanitise(&export_naming::substitute(base, &c, 1, &[])), ext);
    }
    let clean = legal_name(name);
    format!("{base} - {number}{}{ext}", if clean.is_empty() { String::new() } else { format!(" {clean}") })
}

/// The options a section is rendered with: the selection range, once.
pub fn section_options(mut o: Options) -> Options {
    o.range = Range::Selection;
    o.loops = 1;
    o.sections = false;
    o.song_sections = false;
    o
}

/// "<base> - <NN> <name>" (no extension): the number is the section's place, two digits (three from 100).
pub fn section_base_name(base: &str, number: i32, count: i32, name: &str) -> String {
    let digits = if count >= 100 { format!("{number:03}") } else { format!("{number:02}") };
    let clean = legal_name(name);
    format!("{base} - {digits}{}", if clean.is_empty() { String::new() } else { format!(" {clean}") })
}

// --- presets ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub options: Options,
}

fn lower_ascii(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// A preset's name as it is kept: one line, no brackets at the ends, trimmed, at most 60 characters.
pub fn clean_preset_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let trim = |t: &mut String| {
        *t = t.trim_matches(' ').to_owned();
    };
    trim(&mut s);
    while s.starts_with('[') {
        s.remove(0);
    }
    while s.ends_with(']') {
        s.pop();
    }
    trim(&mut s);
    if s.len() > 60 {
        let cut = {
            let bytes = s.as_bytes();
            let mut cut = 60;
            while cut > 0 && (bytes[cut] & 0xC0) == 0x80 {
                cut -= 1;
            }
            cut
        };
        s.truncate(cut);
        trim(&mut s);
    }
    s
}

pub fn presets_to_text(presets: &[Preset]) -> String {
    let mut text = String::new();
    for p in presets {
        let name = clean_preset_name(&p.name);
        if !name.is_empty() {
            text.push_str(&format!("[{name}]\n{}\n", to_text(&p.options)));
        }
    }
    text
}

pub fn presets_from_text(text: &str) -> Vec<Preset> {
    let mut out = Vec::new();
    let mut name = String::new();
    let mut block = String::new();
    let flush = |name: &mut String, block: &mut String, out: &mut Vec<Preset>| {
        if !name.is_empty() {
            *out = with_preset(std::mem::take(out), Preset { name: std::mem::take(name), options: from_text(block) });
        }
        name.clear();
        block.clear();
    };
    let mut at = 0;
    while at <= text.len() {
        let end = text[at..].find('\n').map(|i| at + i).unwrap_or(text.len());
        let mut line = &text[at..end];
        at = end + 1;
        if line.ends_with('\r') {
            line = &line[..line.len() - 1];
        }
        if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
            flush(&mut name, &mut block, &mut out);
            name = clean_preset_name(&line[1..line.len() - 1]);
        } else if !name.is_empty() {
            block.push_str(line);
            block.push('\n');
        }
    }
    flush(&mut name, &mut block, &mut out);
    out
}

pub fn with_preset(mut presets: Vec<Preset>, mut preset: Preset) -> Vec<Preset> {
    preset.name = clean_preset_name(&preset.name);
    if preset.name.is_empty() {
        return presets;
    }
    preset.options.master = false;
    preset.options = clamped(preset.options);
    presets = without_preset(presets, &preset.name);
    presets.push(preset);
    presets.sort_by(|a, b| {
        let la = lower_ascii(&a.name);
        let lb = lower_ascii(&b.name);
        if la != lb { la.cmp(&lb) } else { a.name.cmp(&b.name) }
    });
    presets
}

pub fn without_preset(mut presets: Vec<Preset>, name: &str) -> Vec<Preset> {
    let wanted = lower_ascii(&clean_preset_name(name));
    presets.retain(|p| lower_ascii(&p.name) != wanted);
    presets
}

pub fn with_preset_renamed(presets: Vec<Preset>, from: &str, to: &str) -> Vec<Preset> {
    let name = clean_preset_name(to);
    let wanted = lower_ascii(&clean_preset_name(from));
    let Some(index) = presets.iter().position(|p| lower_ascii(&p.name) == wanted) else {
        return presets;
    };
    if name.is_empty() {
        return presets;
    }
    let mut renamed = presets[index].clone();
    renamed.name = name;
    let rest = presets.into_iter().enumerate().filter(|(i, _)| *i != index).map(|(_, p)| p).collect();
    with_preset(rest, renamed)
}

// --- "same as last time" ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct LastExport {
    pub options: Options,
    pub file: String,
}

pub fn last_export_to_text(last: &LastExport) -> String {
    let file: String = last.file.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    format!("file={file}\n{}", to_text(&last.options))
}

pub fn last_export_from_text(text: &str) -> LastExport {
    let mut last = LastExport { options: Options::default(), file: String::new() };
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix("file=") {
            last.file = rest.to_owned();
            break;
        }
    }
    last.options = from_text(text);
    last.options.master = false;
    last
}

/// The file the same export writes for a project named `project_name` now.
pub fn same_as_last_file(last: &LastExport, project_name: &str) -> String {
    let name = legal_name(project_name);
    if last.file.is_empty() || name.is_empty() {
        return String::new();
    }
    let Some(slash) = last.file.rfind(|c| c == '/' || c == '\\') else {
        return String::new();
    };
    format!("{}{}{}", &last.file[..=slash], name, extension(last.options.format))
}

// --- post-processing ------------------------------------------------------------------------------

/// Tail handling on the whole render: cut drops what follows `loop_frames`; wrap adds it back from the start then
/// cuts; leave does nothing.
pub fn apply_tail(left: &mut Vec<f32>, right: &mut Vec<f32>, loop_frames: i64, mode: TailMode) {
    let frames = left.len() as i64;
    if mode == TailMode::Leave || loop_frames <= 0 || frames <= loop_frames {
        if mode != TailMode::Leave && loop_frames > 0 && frames < loop_frames {
            left.resize(loop_frames as usize, 0.0);
            right.resize(loop_frames as usize, 0.0);
        }
        return;
    }
    if mode == TailMode::Wrap {
        for i in loop_frames..frames {
            let j = (i % loop_frames) as usize;
            left[j] += left[i as usize];
            if (i as usize) < right.len() {
                right[j] += right[i as usize];
            }
        }
    }
    left.truncate(loop_frames as usize);
    right.truncate(loop_frames as usize);
}

/// Gain that brings `peak` to full scale (1 when silent).
pub fn normalize_gain(peak: f32) -> f32 {
    if peak > 1.0e-9 { 1.0 / peak } else { 1.0 }
}

/// Mono choices: the result goes to `left` (right is left untouched for stereo).
pub fn to_channels(left: &mut [f32], right: &[f32], mode: Channels) {
    match mode {
        Channels::MonoMerged => {
            for i in 0..left.len().min(right.len()) {
                left[i] = 0.5 * (left[i] + right[i]);
            }
        }
        Channels::MonoRight => {
            for i in 0..left.len().min(right.len()) {
                left[i] = right[i];
            }
        }
        Channels::Stereo | Channels::HardwareOutputs | Channels::MonoLeft => {}
    }
}

pub fn channel_count(mode: Channels) -> i32 {
    if mode == Channels::Stereo || mode == Channels::HardwareOutputs { 2 } else { 1 }
}

/// "m:ss" (or "h:mm:ss") for the total time line.
pub fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as i64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_rms(x: &[f32], from: usize, to: usize) -> f64 {
        let sum: f64 = x[from..to].iter().map(|v| (*v as f64) * (*v as f64)).sum();
        (sum / (to - from).max(1) as f64).sqrt()
    }

    fn test_sine(hz: f64, rate: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32).collect()
    }

    // export190ka_formats_names_extensions_and_order
    #[test]
    fn export190ka_formats_names_extensions_and_order() {
        assert_eq!(FORMAT_COUNT, 6);
        assert_eq!(Format::Aiff as i32, 4);
        assert_eq!(Format::Aac as i32, 5);
        assert_eq!(extension(Format::Aiff), ".aif");
        assert_eq!(extension(Format::Aac), ".m4a");
        assert_eq!(extension(Format::Wav), ".wav");
        assert_eq!(format_name(Format::Aiff), "AIFF");
        assert_eq!(format_name(Format::Aac), "M4A");
        assert_eq!(aac_bitrates(), [96, 128, 160, 192].as_slice());

        let mut o = Options::default();
        o.format = Format::Aac;
        o.more_formats = (1 << Format::Aiff as i32) | (1 << Format::Wav as i32) | (1 << Format::Flac as i32);
        let f = formats_of(&o);
        assert_eq!(f, vec![Format::Aac, Format::Wav, Format::Flac, Format::Aiff]);
        let mut same = o.clone();
        same.more_formats |= 1 << Format::Aac as i32;
        assert_eq!(clamped(same).more_formats, o.more_formats);
        let mut mask = o.clone();
        mask.more_formats = 0xFF;
        assert_eq!(clamped(mask).more_formats, 0x1F);

        let mut a = Options::default();
        a.format = Format::Aiff;
        a.aiff_bits = 16;
        assert_eq!(file_bits(&a), 16);
        assert!(uses_dither(&a));
        a.aiff_bits = 24;
        assert_eq!(file_bits(&a), 24);
        assert!(uses_dither(&a));
        a.dither = DitherMode::None;
        assert!(!uses_dither(&a));
        let mut m = Options::default();
        m.format = Format::Aac;
        assert_eq!(file_bits(&m), 16);
        assert!(!uses_dither(&m));
    }

    // export190ka_settings_round_trip_and_old_files
    #[test]
    fn export190ka_settings_round_trip_and_old_files() {
        let mut o = Options::default();
        o.format = Format::Aiff;
        o.aiff_bits = 16;
        o.aac_kbps = 128;
        o.more_formats = (1 << Format::Aac as i32) | (1 << Format::Mp3 as i32);
        assert_eq!(from_text(&to_text(&o)), o);
        o.format = Format::Aac;
        o.more_formats = 1 << Format::Aiff as i32;
        assert_eq!(from_text(&to_text(&o)), o);

        let old = "format=3\nwavBits=16\nflacBits=16\nflacLevel=7\nmp3Kbps=192\noggKbps=160\nsampleRate=48000\nmoreFormats=7\n";
        let back = from_text(old);
        assert_eq!(back.format, Format::Flac);
        assert_eq!(back.wav_bits, 16);
        assert_eq!(back.flac_bits, 16);
        assert_eq!(back.flac_level, 7);
        assert_eq!(back.mp3_kbps, 192);
        assert_eq!(back.more_formats, 7);
        assert_eq!(back.aiff_bits, 24);
        assert_eq!(back.aac_kbps, 192);
        assert_eq!(from_text("format=1\nmoreFormats=15\n").more_formats, 13);

        let bad = from_text("format=6\naiffBits=32\naacKbps=150\nmoreFormats=999\n");
        assert_eq!(bad.format, Format::Wav);
        assert_eq!(bad.aiff_bits, 24);
        assert_eq!(bad.aac_kbps, 160);
        assert_eq!(bad.more_formats, 0x3E);
        assert_eq!(from_text("aacKbps=20\n").aac_kbps, 96);
        assert_eq!(from_text("aacKbps=320\n").aac_kbps, 192);
        assert_eq!(from_text("format=5\n").format, Format::Aac);

        let p = Preset { name: "M4A demo".into(), options: o.clone() };
        assert_eq!(presets_from_text(&presets_to_text(&[p.clone()])), vec![p]);
        let last = LastExport { options: o, file: "/music/exports/Song.m4a".into() };
        assert_eq!(last_export_from_text(&last_export_to_text(&last)), last);
        assert!(same_as_last_file(&last, "Other").contains("Other.m4a"));
        let mut aiff = last.clone();
        aiff.options.format = Format::Aiff;
        assert!(same_as_last_file(&aiff, "Other").contains("Other.aif"));
    }

    // export190ka_size_estimate_and_fl_mask
    #[test]
    fn export190ka_size_estimate_and_fl_mask() {
        let mut o = Options::default();
        o.sample_rate = 48000.0;
        o.format = Format::Aiff;
        o.aiff_bits = 24;
        assert_eq!(estimated_bytes(&o, 10.0), (10.0 * 48000.0 * 2.0 * 3.0) as i64 + 54);
        o.channels = Channels::MonoMerged;
        o.aiff_bits = 16;
        assert_eq!(estimated_bytes(&o, 10.0), (10.0 * 48000.0 * 2.0) as i64 + 54);
        let mut m = Options::default();
        m.format = Format::Aac;
        m.aac_kbps = 128;
        assert_eq!(estimated_bytes(&m, 60.0), 960000);
        let mut both = m.clone();
        both.more_formats = 1u32 << Format::Aiff as i32;
        assert_eq!(estimated_bytes(&both, 60.0), 960000 + (60.0 * 44100.0 * 2.0 * 3.0) as i64 + 54);

        assert_eq!(fl_format_bit(Format::Aac), 0x200);
        assert_eq!(fl_format_bit(Format::Aiff), 0);
        assert_eq!(fl_format_bit(Format::Flac), 0x40);
        let w = Options::default();
        assert_eq!(with_fl_last_exported(w.clone(), 0x200).format, Format::Aac);
        assert_eq!(with_fl_last_exported(w.clone(), 0x200).more_formats, 0);
        let wm = with_fl_last_exported(w.clone(), 0x8 | 0x200);
        assert_eq!(wm.format, Format::Wav);
        assert_eq!(wm.more_formats, 1 << Format::Aac as i32);
        assert_eq!(fl_last_exported_mask(&wm), 0x208);
        let mut aiff_too = w.clone();
        aiff_too.more_formats = 1 << Format::Aiff as i32;
        assert_eq!(fl_last_exported_mask(&aiff_too), 0x8);
        assert_eq!(with_fl_last_exported(w, 0x80).format, Format::Wav);
    }

    // export190ka_aac_rates
    #[test]
    fn export190ka_aac_rates() {
        assert_eq!(aac_decimation(44100.0), 1);
        assert_eq!(aac_sample_rate(44100.0), 44100.0);
        assert_eq!(aac_decimation(88200.0), 2);
        assert_eq!(aac_sample_rate(88200.0), 44100.0);
        assert_eq!(aac_decimation(176400.0), 4);
        assert_eq!(aac_decimation(192000.0), 4);
        assert_eq!(aac_sample_rate(192000.0), 48000.0);
        assert_eq!(aac_decimation(22050.0), 0);
        assert_eq!(aac_sample_rate(32000.0), 0.0);
    }

    // export190ka_decimate_keeps_the_band_and_its_timing
    #[test]
    fn export190ka_decimate_keeps_the_band_and_its_timing() {
        let input = test_sine(1000.0, 96000.0, 96000);
        let out = decimate(&input, 96000.0, 2);
        let want = test_sine(1000.0, 48000.0, 48000);
        assert_eq!(out.len(), 48000);
        let mut worst = 0.0f64;
        for i in 2000..46000 {
            worst = worst.max((out[i] - want[i]).abs() as f64);
        }
        assert!(worst < 2.0e-5, "worst {worst}");

        let input = test_sine(440.0, 192000.0, 192001);
        let out = decimate(&input, 192000.0, 4);
        let want = test_sine(440.0, 48000.0, 48001);
        assert_eq!(out.len(), 48001);
        let mut worst = 0.0f64;
        for i in 2000..46000 {
            worst = worst.max((out[i] - want[i]).abs() as f64);
        }
        assert!(worst < 2.0e-5, "worst {worst}");

        let input = test_sine(19000.0, 88200.0, 88200);
        let out = decimate(&input, 88200.0, 2);
        let level = level_rms(&out, 4000, 40000) / level_rms(&input, 8000, 80000);
        assert!((20.0 * level.log10()).abs() < 0.05);

        let check = |x: Vec<f32>, from: usize, to: usize| 20.0 * (level_rms(&x, from, to) / 0.3536).log10();
        assert!(check(decimate(&test_sine(30000.0, 96000.0, 96000), 96000.0, 2), 4000, 44000) < -85.0);
        assert!(check(decimate(&test_sine(80000.0, 192000.0, 192000), 192000.0, 4), 4000, 44000) < -85.0);
        assert!(check(decimate(&test_sine(60000.0, 192000.0, 192000), 192000.0, 4), 4000, 44000) < -85.0);
        assert!(check(decimate(&test_sine(23000.0, 88200.0, 88200), 88200.0, 2), 4000, 40000) < -85.0);

        let x = vec![0.1f32, -0.2, 0.3];
        assert_eq!(decimate(&x, 48000.0, 1), x);
        assert_eq!(decimate(&x, 48000.0, 3), x);
        assert!(decimate(&[], 96000.0, 2).is_empty());
    }

    // issues190ng_215_template_is_kept_with_the_choices
    #[test]
    fn issues190ng_215_template_is_kept_with_the_choices() {
        let mut o = Options::default();
        assert_eq!(o.name_template, "$project");
        o.name_template = "$project_$date=v2".into();
        let back = from_text(&to_text(&o));
        assert_eq!(back.name_template, "$project_$date=v2");
        assert_eq!(back, o);
        assert_eq!(from_text("format=0\n").name_template, "$project");
        let mut blank = Options::default();
        blank.name_template = "   ".into();
        assert_eq!(clamped(blank).name_template, "$project");
    }

    #[test]
    fn helpers() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(59.6), "1:00");
        assert_eq!(format_duration(61.0), "1:01");
        assert_eq!(format_duration(3600.0), "1:00:00");
        assert_eq!(length_in_bars(60.0, 120.0, Meter::default()), 30.0);
        assert_eq!(normalize_gain(0.5), 2.0);
        assert_eq!(normalize_gain(0.0), 1.0);
        assert_eq!(section_base_name("Song", 2, 10, "Verse"), "Song - 02 Verse");
        assert_eq!(section_base_name("Song", 2, 100, "Verse: A"), "Song - 002 Verse_ A");
        assert_eq!(stem_file_name("Song_$track", 3, "Kick: 808", ".wav"), "Song_Kick_ 808.wav");
        assert_eq!(stem_file_name("Song", 3, "Kick", ".wav"), "Song - 3 Kick.wav");
        let mut left = vec![1.0f32, 2.0, 3.0, 4.0];
        let mut right = vec![3.0f32, 4.0, 5.0, 6.0];
        apply_tail(&mut left, &mut right, 2, TailMode::Wrap);
        assert_eq!(left, vec![4.0, 6.0]);
        let mut left = vec![1.0f32, 2.0, 3.0];
        let mut right = vec![0.0f32; 3];
        to_channels(&mut left, &right, Channels::MonoMerged);
        assert_eq!(left, vec![0.5, 1.0, 1.5]);
        right = vec![5.0, 6.0, 7.0];
        to_channels(&mut left, &right, Channels::MonoRight);
        assert_eq!(left, vec![5.0, 6.0, 7.0]);
    }
}
