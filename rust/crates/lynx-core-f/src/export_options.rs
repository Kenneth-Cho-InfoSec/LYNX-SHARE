//! Port of `src/core/ExportOptions.h` / `.cpp`: the Export window's choices and the parts of
//! exporting that are plain logic (formats, settings text, size estimates, rate conversion,
//! tail handling, presets and stem names). The engine-side render is not part of this crate.

use std::collections::BTreeMap;

use lynx_core::song::meter::{Meter, PPQ};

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
            name_template: "$project".to_string(),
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

fn format_from_i32(v: i32) -> Format {
    match v {
        1 => Format::Mp3,
        2 => Format::Ogg,
        3 => Format::Flac,
        4 => Format::Aiff,
        5 => Format::Aac,
        _ => Format::Wav,
    }
}

fn tail_from_i32(v: i32) -> TailMode {
    match v {
        0 => TailMode::Cut,
        2 => TailMode::Wrap,
        _ => TailMode::Leave,
    }
}

fn range_from_i32(v: i32) -> Range {
    match v {
        1 => Range::Pattern,
        2 => Range::Selection,
        _ => Range::Song,
    }
}

fn stems_from_i32(v: i32) -> Stems {
    match v {
        1 => Stems::MixerTracks,
        2 => Stems::Channels,
        3 => Stems::ChannelsDry,
        _ => Stems::None,
    }
}

fn dither_from_i32(v: i32) -> DitherMode {
    match v {
        0 => DitherMode::None,
        1 => DitherMode::Tpdf,
        _ => DitherMode::Shaped,
    }
}

fn channels_from_i32(v: i32) -> Channels {
    match v {
        1 => Channels::MonoMerged,
        2 => Channels::MonoLeft,
        3 => Channels::MonoRight,
        4 => Channels::HardwareOutputs,
        _ => Channels::Stereo,
    }
}

pub fn file_bits(o: &Options) -> i32 {
    match o.format {
        Format::Wav => o.wav_bits,
        Format::Flac => o.flac_bits,
        Format::Aiff => o.aiff_bits,
        Format::Mp3 | Format::Ogg | Format::Aac => 16,
    }
}

pub fn uses_dither(o: &Options) -> bool {
    if o.dither == DitherMode::None {
        return false;
    }
    if o.format == Format::Wav {
        return o.wav_bits == 16 || o.wav_bits == 24;
    }
    o.format == Format::Flac || o.format == Format::Aiff
}

pub fn mp3_sample_rate(rate: f64) -> f64 {
    if rate == 32000.0 || rate == 44100.0 || rate == 48000.0 {
        return rate;
    }
    if rate % 11025.0 == 0.0 { 44100.0 } else { 48000.0 }
}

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

/// One halving: keep the band up to `pass`, remove everything from `stop` before it folds down.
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
        h[j as usize] = if j == 0 {
            2.0 * cutoff
        } else {
            arg.sin() / (std::f64::consts::PI * j as f64)
        } * window;
        sum += if j == 0 { h[0] } else { 2.0 * h[j as usize] };
    }
    for v in &mut h {
        *v /= sum;
    }

    let n = x.len() as i64;
    let at = |i: i64| if i >= 0 && i < n { x[i as usize] as f64 } else { 0.0 };
    let mut out = vec![0.0f32; ((n + 1) / 2) as usize];
    for (m, slot) in out.iter_mut().enumerate() {
        let c = 2 * m as i64;
        let mut acc = h[0] * at(c);
        if c - half as i64 >= 0 && c + (half as i64) < n {
            let base = c as usize;
            for j in 1..=half as usize {
                acc += h[j] * (x[base - j] as f64 + x[base + j] as f64);
            }
        } else {
            for j in 1..=half as usize {
                acc += h[j] * (at(c - j as i64) + at(c + j as i64));
            }
        }
        *slot = acc as f32;
    }
    out
}

/// Lowers the rate of `x` by `factor` (a power of two) in halving stages.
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

pub fn length_in_bars(seconds: f64, bpm: f64, meter: Meter) -> f64 {
    if seconds <= 0.0 || bpm <= 0.0 {
        0.0
    } else {
        seconds * bpm / 60.0 / (meter.bar() as f64 / PPQ as f64)
    }
}

pub fn estimated_bytes(o: &Options, seconds: f64) -> i64 {
    if seconds <= 0.0 {
        return 0;
    }
    let channels = if o.channels == Channels::Stereo || o.channels == Channels::HardwareOutputs { 2.0 } else { 1.0 };
    let mut total = 0i64;
    for f in ALL_FORMATS {
        if f != o.format && (o.more_formats & (1 << f as u32)) == 0 {
            continue;
        }
        total += match f {
            Format::Wav => (seconds * o.sample_rate * channels * (o.wav_bits as f64 / 8.0)) as i64 + 44,
            Format::Flac => (seconds * o.sample_rate * channels * (o.flac_bits as f64 / 8.0) * 0.6) as i64,
            Format::Mp3 => (seconds * o.mp3_kbps as f64 * 1000.0 / 8.0) as i64,
            Format::Ogg => (seconds * o.ogg_kbps as f64 * 1000.0 / 8.0) as i64,
            Format::Aiff => (seconds * o.sample_rate * channels * (o.aiff_bits as f64 / 8.0)) as i64 + 54,
            Format::Aac => (seconds * o.aac_kbps as f64 * 1000.0 / 8.0) as i64,
        };
    }
    total
}

pub fn formats_of(o: &Options) -> Vec<Format> {
    let mut out = vec![o.format];
    for f in ALL_FORMATS {
        if f != o.format && (o.more_formats & (1 << f as u32)) != 0 {
            out.push(f);
        }
    }
    out
}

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
        if (o.more_formats & (1 << f as u32)) != 0 {
            mask |= fl_format_bit(f);
        }
    }
    mask
}

pub fn with_fl_last_exported(mut o: Options, mut mask: u32) -> Options {
    if mask < 8 || mask > 0x3FF {
        mask = 8;
    }
    let mut chosen: Vec<Format> = Vec::new();
    for f in ALL_FORMATS {
        if fl_format_bit(f) != 0 && (mask & fl_format_bit(f)) != 0 {
            chosen.push(f);
        }
    }
    if chosen.is_empty() {
        chosen.push(Format::Wav);
    }
    o.format = chosen[0];
    o.more_formats = 0;
    for f in &chosen[1..] {
        o.more_formats |= 1 << *f as u32;
    }
    o
}

pub fn with_single_format(mut o: Options, f: Format) -> Options {
    o.format = f;
    o.more_formats = 0;
    o
}

fn nearest_i32(list: &[i32], value: i32) -> i32 {
    let mut best = list[0];
    for &v in list {
        if ((v - value) as f64).abs() < ((best - value) as f64).abs() {
            best = v;
        }
    }
    best
}

fn nearest_f64(list: &[f64], value: f64) -> f64 {
    let mut best = list[0];
    for &v in list {
        if (v - value).abs() < (best - value).abs() {
            best = v;
        }
    }
    best
}

pub fn clamped(mut o: Options) -> Options {
    let d = Options::default();
    o.name_template.retain(|c| c != '\n' && c != '\r');
    if o.name_template.trim_matches(' ').is_empty() {
        o.name_template = d.name_template.clone();
    }
    if o.wav_bits != 16 && o.wav_bits != 24 && o.wav_bits != 32 {
        o.wav_bits = d.wav_bits;
    }
    if o.flac_bits != 16 && o.flac_bits != 24 {
        o.flac_bits = d.flac_bits;
    }
    if o.aiff_bits != 16 && o.aiff_bits != 24 {
        o.aiff_bits = d.aiff_bits;
    }
    o.flac_level = o.flac_level.clamp(0, 8);
    o.mp3_kbps = nearest_i32(mp3_bitrates(), o.mp3_kbps);
    o.ogg_kbps = nearest_i32(ogg_bitrates(), o.ogg_kbps);
    o.aac_kbps = nearest_i32(aac_bitrates(), o.aac_kbps);
    o.sample_rate = nearest_f64(sample_rates(), o.sample_rate);
    if !(o.max_tail_seconds >= 0.0) {
        o.max_tail_seconds = d.max_tail_seconds;
    }
    o.max_tail_seconds = o.max_tail_seconds.min(60.0);
    o.loops = o.loops.clamp(1, 16);
    o.more_formats &= ALL_FORMATS_MASK & !(1 << o.format as u32);
    if !(o.master_lufs >= -30.0 && o.master_lufs <= -5.0) {
        o.master_lufs = d.master_lufs;
    }
    o
}

fn parse_key_values(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

// std::stoi reads [ws] [sign] digits and stops at the first non-digit; on overflow it throws
// (the C++ catches and uses the fallback). Shrinking an over-long digit run to a shorter prefix
// that parses would be wrong: stoi("2147483648") throws, it does not read 214748364.
fn parse_int_prefix(text: &str) -> Option<i32> {
    let t = text.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    // > 10 digits (sign excluded, leading zeros aside) cannot fit i32; parse in i64 to be exact.
    t[..i].parse::<i64>().ok().and_then(|v| i32::try_from(v).ok())
}

// std::stod: [ws] [sign] (digits [.digits] | . digits) [e[sign]digits], or inf / nan; on overflow
// or underflow to zero it throws (fallback), it does not shrink the token. An exponent without
// digits is not consumed ("1e" is 1). Hex floats ("0x10") are not handled: the token stops at 'x'.
fn parse_double_prefix(text: &str) -> Option<f64> {
    let t = text.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let neg = i > 0 && b[i - 1] == b'-';
    let rest = &t[i..];
    let lower = rest.to_ascii_lowercase();
    if lower.starts_with("inf") {
        return Some(if neg { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    if lower.starts_with("nan") {
        return Some(f64::NAN);
    }
    let mut mantissa_digits = 0usize;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        mantissa_digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            mantissa_digits += 1;
        }
    }
    if mantissa_digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let v: f64 = t[..i].parse().ok()?;
    if v.is_infinite() {
        return None; // ERANGE overflow: std::stod throws
    }
    let mantissa = t[..i].split(['e', 'E']).next().unwrap_or("");
    if v == 0.0 && mantissa.bytes().any(|c| (b'1'..=b'9').contains(&c)) {
        return None; // ERANGE underflow to zero: std::stod throws
    }
    Some(v)
}

fn to_int(kv: &BTreeMap<String, String>, key: &str, fallback: i32) -> i32 {
    kv.get(key).and_then(|v| parse_int_prefix(v)).unwrap_or(fallback)
}

fn to_double(kv: &BTreeMap<String, String>, key: &str, fallback: f64) -> f64 {
    kv.get(key).and_then(|v| parse_double_prefix(v)).unwrap_or(fallback)
}

pub fn to_text(o: &Options) -> String {
    let b = |v: bool| if v { 1 } else { 0 };
    format!(
        "format={}\nwavBits={}\nflacBits={}\nflacLevel={}\nmp3Kbps={}\noggKbps={}\naiffBits={}\naacKbps={}\nsampleRate={}\ndither={}\ntail={}\nmaxTail={}\nrange={}\nloops={}\nstems={}\nstemsMaster={}\nstemsCurrent={}\nnormalize={}\nmasterEffects={}\ninsertEffects={}\ntrimPdc={}\nhqAllPlugins={}\npluginWarmUp={}\nshowWhenDone={}\ndisableMaxPolyphony={}\nmoreFormats={}\nchannels={}\nsaveTempo={}\nloopMarkers={}\nplaylistMarkers={}\nmasterLufs={}\nsections={}\nsongSections={}\nnameTemplate={}\n",
        o.format as i32,
        o.wav_bits,
        o.flac_bits,
        o.flac_level,
        o.mp3_kbps,
        o.ogg_kbps,
        o.aiff_bits,
        o.aac_kbps,
        o.sample_rate as i32,
        o.dither as i32,
        o.tail as i32,
        o.max_tail_seconds,
        o.range as i32,
        o.loops,
        o.stems as i32,
        b(o.stems_include_master),
        b(o.stems_include_current),
        b(o.normalize),
        b(o.master_effects),
        b(o.insert_effects),
        b(o.trim_pdc),
        b(o.hq_all_plugins),
        b(o.plugin_warm_up),
        b(o.show_when_done),
        b(o.disable_max_polyphony),
        o.more_formats,
        o.channels as i32,
        b(o.save_tempo),
        b(o.loop_markers),
        b(o.playlist_markers),
        o.master_lufs,
        b(o.sections),
        b(o.song_sections),
        o.name_template,
    )
}

pub fn from_text(text: &str) -> Options {
    let kv = parse_key_values(text);
    let d = Options::default();
    let mut o = Options {
        format: format_from_i32(to_int(&kv, "format", d.format as i32)),
        wav_bits: to_int(&kv, "wavBits", d.wav_bits),
        flac_bits: to_int(&kv, "flacBits", d.flac_bits),
        flac_level: to_int(&kv, "flacLevel", d.flac_level),
        mp3_kbps: to_int(&kv, "mp3Kbps", d.mp3_kbps),
        ogg_kbps: to_int(&kv, "oggKbps", d.ogg_kbps),
        aiff_bits: to_int(&kv, "aiffBits", d.aiff_bits),
        aac_kbps: to_int(&kv, "aacKbps", d.aac_kbps),
        sample_rate: to_double(&kv, "sampleRate", d.sample_rate),
        dither: dither_from_i32(to_int(&kv, "dither", d.dither as i32)),
        tail: tail_from_i32(to_int(&kv, "tail", d.tail as i32)),
        max_tail_seconds: to_double(&kv, "maxTail", d.max_tail_seconds),
        range: range_from_i32(to_int(&kv, "range", d.range as i32)),
        loops: to_int(&kv, "loops", d.loops),
        stems: stems_from_i32(to_int(&kv, "stems", d.stems as i32)),
        stems_include_master: to_int(&kv, "stemsMaster", d.stems_include_master as i32) != 0,
        stems_include_current: to_int(&kv, "stemsCurrent", d.stems_include_current as i32) != 0,
        normalize: to_int(&kv, "normalize", d.normalize as i32) != 0,
        master_effects: to_int(&kv, "masterEffects", d.master_effects as i32) != 0,
        insert_effects: to_int(&kv, "insertEffects", d.insert_effects as i32) != 0,
        trim_pdc: to_int(&kv, "trimPdc", d.trim_pdc as i32) != 0,
        hq_all_plugins: to_int(&kv, "hqAllPlugins", d.hq_all_plugins as i32) != 0,
        plugin_warm_up: to_int(&kv, "pluginWarmUp", d.plugin_warm_up as i32) != 0,
        show_when_done: to_int(&kv, "showWhenDone", d.show_when_done as i32) != 0,
        disable_max_polyphony: to_int(&kv, "disableMaxPolyphony", d.disable_max_polyphony as i32) != 0,
        more_formats: to_int(&kv, "moreFormats", 0).clamp(0, ALL_FORMATS_MASK as i32) as u32,
        channels: channels_from_i32(to_int(&kv, "channels", d.channels as i32)),
        save_tempo: to_int(&kv, "saveTempo", d.save_tempo as i32) != 0,
        loop_markers: to_int(&kv, "loopMarkers", d.loop_markers as i32) != 0,
        playlist_markers: to_int(&kv, "playlistMarkers", d.playlist_markers as i32) != 0,
        master_lufs: to_double(&kv, "masterLufs", d.master_lufs),
        sections: to_int(&kv, "sections", d.sections as i32) != 0,
        song_sections: to_int(&kv, "songSections", d.song_sections as i32) != 0,
        ..d
    };
    if let Some(v) = kv.get("nameTemplate") {
        if !v.is_empty() {
            o.name_template = v.clone();
        }
    }
    clamped(o)
}

/// "<base> - <number> <name><ext>" with characters that are illegal in file names replaced.
pub fn stem_file_name(base: &str, number: i32, name: &str, ext: &str) -> String {
    if crate::export_naming::has_stem_wildcard(base) {
        let mut c = crate::export_naming::Context::new();
        c.track = if name.is_empty() { format!("Insert {number}") } else { name.to_string() };
        return crate::export_naming::sanitise(&crate::export_naming::substitute(base, &c, 1, &[])) + ext;
    }
    let mut clean: String = name
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    format!("{base} - {number}{}{ext}", if clean.is_empty() { String::new() } else { format!(" {clean}") })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub options: Options,
}

pub fn clean_preset_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let trim = |t: &mut String| {
        *t = t.trim_matches(' ').to_string();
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
        let mut cut = 60;
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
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
            text.push('[');
            text.push_str(&name);
            text.push_str("]\n");
            text.push_str(&to_text(&p.options));
            text.push('\n');
        }
    }
    text
}

pub fn presets_from_text(text: &str) -> Vec<Preset> {
    let mut out = Vec::new();
    let mut name = String::new();
    let mut block = String::new();
    let flush = |out: &mut Vec<Preset>, name: &mut String, block: &mut String| {
        if !name.is_empty() {
            *out = with_preset(std::mem::take(out), Preset { name: std::mem::take(name), options: from_text(block) });
        }
        block.clear();
    };
    let mut at = 0;
    let bytes = text.as_bytes();
    while at <= bytes.len() {
        let end = text[at..].find('\n').map(|p| at + p).unwrap_or(bytes.len());
        let mut line = &text[at..end];
        at = end + 1;
        if let Some(stripped) = line.strip_suffix('\r') {
            line = stripped;
        }
        if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
            flush(&mut out, &mut name, &mut block);
            name = clean_preset_name(&line[1..line.len() - 1]);
        } else if !name.is_empty() {
            block.push_str(line);
            block.push('\n');
        }
    }
    flush(&mut out, &mut name, &mut block);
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
        let la = a.name.to_ascii_lowercase();
        let lb = b.name.to_ascii_lowercase();
        la.cmp(&lb).then_with(|| a.name.cmp(&b.name))
    });
    presets
}

pub fn without_preset(mut presets: Vec<Preset>, name: &str) -> Vec<Preset> {
    let wanted = clean_preset_name(name).to_ascii_lowercase();
    presets.retain(|p| p.name.to_ascii_lowercase() != wanted);
    presets
}

pub fn with_preset_renamed(presets: Vec<Preset>, from: &str, to: &str) -> Vec<Preset> {
    let name = clean_preset_name(to);
    let wanted = clean_preset_name(from).to_ascii_lowercase();
    let Some(index) = presets.iter().position(|p| p.name.to_ascii_lowercase() == wanted) else {
        return presets;
    };
    if name.is_empty() {
        return presets;
    }
    let mut renamed = presets[index].clone();
    renamed.name = name;
    let mut rest = presets;
    rest.remove(index);
    with_preset(rest, renamed)
}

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
    let mut file = String::new();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix("file=") {
            file = rest.to_string();
            break;
        }
    }
    let mut options = from_text(text);
    options.master = false;
    LastExport { options, file }
}

fn legal_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    clean.trim_start_matches(' ').to_string()
}

pub fn same_as_last_file(last: &LastExport, project_name: &str) -> String {
    let name = legal_name(project_name);
    if last.file.is_empty() || name.is_empty() {
        return String::new();
    }
    let Some(slash) = last.file.rfind(['/', '\\']) else {
        return String::new();
    };
    format!("{}{}{}", &last.file[..=slash], name, extension(last.options.format))
}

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
    // C++ resize() both channels: a shorter right pads with silence, truncate() would not.
    left.resize(loop_frames as usize, 0.0);
    right.resize(loop_frames as usize, 0.0);
}

pub fn normalize_gain(peak: f32) -> f32 {
    if peak > 1.0e-9 { 1.0 / peak } else { 1.0 }
}

pub fn to_channels(left: &mut [f32], right: &[f32], mode: Channels) {
    match mode {
        Channels::MonoMerged => {
            for i in 0..left.len() {
                left[i] = 0.5 * (left[i] + right[i]);
            }
        }
        Channels::MonoRight => {
            for i in 0..left.len() {
                left[i] = right[i];
            }
        }
        Channels::Stereo | Channels::HardwareOutputs | Channels::MonoLeft => {}
    }
}

pub fn channel_count(mode: Channels) -> i32 {
    if mode == Channels::Stereo || mode == Channels::HardwareOutputs { 2 } else { 1 }
}

pub fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as i64;
    let h = total / 3600;
    let m = (total / 60) % 60;
    let s = total % 60;
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: f64, n: usize, amplitude: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32)
            .collect()
    }

    fn level_rms(x: &[f32], from: usize, to: usize) -> f64 {
        let sum: f64 = x[from..to].iter().map(|v| (*v as f64) * (*v as f64)).sum();
        (sum / (to - from).max(1) as f64).sqrt()
    }

    // Port of tests/Export190kaTests.inc.
    #[test]
    fn export190ka_formats_names_extensions_and_order() {
        assert_eq!(FORMAT_COUNT, 6);
        assert_eq!(Format::Aiff as i32, 4);
        assert_eq!(Format::Aac as i32, 5);
        assert_eq!(extension(Format::Aiff), ".aif");
        assert_eq!(extension(Format::Aac), ".m4a");
        assert_eq!(extension(Format::Wav), ".wav");
        assert_eq!(extension(Format::Flac), ".flac");
        assert_eq!(format_name(Format::Aiff), "AIFF");
        assert_eq!(format_name(Format::Aac), "M4A");
        assert_eq!(format_name(Format::Wav), "WAV");
        assert_eq!(format_name(Format::Ogg), "OGG");
        assert_eq!(aac_bitrates(), &[96, 128, 160, 192]);

        let mut o = Options::default();
        o.format = Format::Aac;
        o.more_formats = (1 << Format::Aiff as i32) | (1 << Format::Wav as i32) | (1 << Format::Flac as i32);
        let f = formats_of(&o);
        assert_eq!(f, vec![Format::Aac, Format::Wav, Format::Flac, Format::Aiff]);
        let mut selff = o.clone();
        selff.more_formats |= 1 << Format::Aac as i32;
        assert_eq!(clamped(selff.clone()).more_formats, o.more_formats);
        selff.more_formats = 0xFF;
        assert_eq!(clamped(selff).more_formats, 0x1F);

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
        assert_eq!((back.wav_bits, back.flac_bits, back.flac_level, back.mp3_kbps), (16, 16, 7, 192));
        assert_eq!(back.more_formats, 7);
        assert_eq!((back.aiff_bits, back.aac_kbps), (24, 192));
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
        let mut last = LastExport { options: o, file: "/music/exports/Song.m4a".into() };
        assert_eq!(last_export_from_text(&last_export_to_text(&last)), last);
        assert!(same_as_last_file(&last, "Other").contains("Other.m4a"));
        last.options.format = Format::Aiff;
        assert!(same_as_last_file(&last, "Other").contains("Other.aif"));
    }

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
        let mut both = m;
        both.more_formats = 1 << Format::Aiff as i32;
        o.channels = Channels::Stereo;
        o.aiff_bits = 24;
        o.sample_rate = 44100.0;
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

    #[test]
    fn export190ka_aac_rates() {
        assert_eq!((aac_decimation(44100.0), aac_sample_rate(44100.0)), (1, 44100.0));
        assert_eq!((aac_decimation(48000.0), aac_sample_rate(48000.0)), (1, 48000.0));
        assert_eq!((aac_decimation(88200.0), aac_sample_rate(88200.0)), (2, 44100.0));
        assert_eq!((aac_decimation(96000.0), aac_sample_rate(96000.0)), (2, 48000.0));
        assert_eq!((aac_decimation(176400.0), aac_sample_rate(176400.0)), (4, 44100.0));
        assert_eq!((aac_decimation(192000.0), aac_sample_rate(192000.0)), (4, 48000.0));
        assert_eq!(aac_decimation(22050.0), 0);
        assert_eq!(aac_sample_rate(32000.0), 0.0);
    }

    #[test]
    fn export190ka_decimate_keeps_the_band_and_its_timing() {
        let input = sine(1000.0, 96000.0, 96000, 0.5);
        let out = decimate(&input, 96000.0, 2);
        let want = sine(1000.0, 48000.0, 48000, 0.5);
        assert_eq!(out.len(), 48000);
        let mut worst = 0.0f64;
        for i in 2000..46000 {
            worst = worst.max((out[i] as f64 - want[i] as f64).abs());
        }
        assert!(worst < 2.0e-5, "worst {worst}");

        let input = sine(440.0, 192000.0, 192001, 0.5);
        let out = decimate(&input, 192000.0, 4);
        let want = sine(440.0, 48000.0, 48001, 0.5);
        assert_eq!(out.len(), 48001);
        let mut worst = 0.0f64;
        for i in 2000..46000 {
            worst = worst.max((out[i] as f64 - want[i] as f64).abs());
        }
        assert!(worst < 2.0e-5, "worst {worst}");

        let input = sine(19000.0, 88200.0, 88200, 0.5);
        let out = decimate(&input, 88200.0, 2);
        let level = level_rms(&out, 4000, 40000) / level_rms(&input, 8000, 80000);
        assert!((20.0 * level.log10()).abs() < 0.05);

        let a = decimate(&sine(30000.0, 96000.0, 96000, 0.5), 96000.0, 2);
        let b = decimate(&sine(80000.0, 192000.0, 192000, 0.5), 192000.0, 4);
        let b2 = decimate(&sine(60000.0, 192000.0, 192000, 0.5), 192000.0, 4);
        let c = decimate(&sine(23000.0, 88200.0, 88200, 0.5), 88200.0, 2);
        assert!(20.0 * (level_rms(&a, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&b, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&b2, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&c, 4000, 40000) / 0.3536).log10() < -85.0);

        let x = vec![0.1f32, -0.2, 0.3];
        assert_eq!(decimate(&x, 48000.0, 1), x);
        assert_eq!(decimate(&x, 48000.0, 3), x);
        assert!(decimate(&[], 96000.0, 2).is_empty());
    }

    // Port of tests/Issues190ngTests.inc (the template kept with the choices and the stem name).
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
        assert_eq!(stem_file_name("MySong_$track", 3, "Kick: 808", ".wav"), "MySong_Kick_ 808.wav");
        assert_eq!(stem_file_name("MySong", 3, "Kick", ".wav"), "MySong - 3 Kick.wav");
    }

    #[test]
    fn settings_read_number_prefixes_like_stoi_and_stod() {
        // std::stoi("2x") is 2 and std::stod(" 12.5 dB") is 12.5; a strict Rust parse would fall back.
        assert_eq!(from_text("loops=2x\n").loops, 2);
        assert_eq!(from_text("sampleRate=48000 Hz\n").sample_rate, 48000.0);
        assert_eq!(from_text("maxTail=0.5s\n").max_tail_seconds, 0.5);
        // Overflow throws in stoi/stod (fallback), it does not shrink to a shorter prefix.
        assert_eq!(from_text("loops=2147483648\n").loops, 1);
        assert_eq!(from_text("loops=9999999999999999999\n").loops, 1);
        assert_eq!(from_text("maxTail=1e999\n").max_tail_seconds, 12.0);
        assert_eq!(from_text("maxTail=1e-999\n").max_tail_seconds, 12.0);
        assert_eq!(from_text("maxTail=0e-999\n").max_tail_seconds, 0.0);
        assert_eq!(from_text("maxTail=1e\n").max_tail_seconds, 1.0);
        assert_eq!(from_text("loops=+3\n").loops, 3);
        assert_eq!(from_text("loops=-2\n").loops, 1); // parses -2, then clamped to 1
    }

    #[test]
    fn apply_tail_pads_a_shorter_right_channel() {
        // C++ resize() pads right to loopFrames; truncate() would leave it short.
        let mut left = vec![1.0, 2.0, 3.0, 4.0];
        let mut right = vec![10.0];
        apply_tail(&mut left, &mut right, 2, TailMode::Cut);
        assert_eq!(left, vec![1.0, 2.0]);
        assert_eq!(right, vec![10.0, 0.0]);
    }

    #[test]
    fn presets_posts_and_tail() {
        assert_eq!(clean_preset_name(" [Mix] "), "Mix");
        let p = Preset { name: "B".into(), options: Options::default() };
        let mut list = with_preset(Vec::new(), p.clone());
        list = with_preset(list, Preset { name: "a".into(), options: Options::default() });
        assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["a", "B"]);
        list = with_preset_renamed(list, "a", "C");
        assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["B", "C"]);
        assert!(without_preset(list, "b").iter().all(|p| p.name != "B"));

        let mut left = vec![1.0, 2.0, 3.0, 4.0];
        let mut right = vec![10.0, 20.0, 30.0, 40.0];
        apply_tail(&mut left, &mut right, 2, TailMode::Wrap);
        assert_eq!(left, vec![4.0, 6.0]);
        assert_eq!(right, vec![40.0, 60.0]);
        assert_eq!(normalize_gain(0.5), 2.0);
        assert_eq!(normalize_gain(0.0), 1.0);
        assert_eq!(format_duration(59.4), "0:59");
        assert_eq!(format_duration(3661.0), "1:01:01");
        assert_eq!(length_in_bars(60.0, 120.0, Meter::new(4, 4)), 30.0);
    }
}
