//! Pure decisions of the export self-tests: `src/engine/Export397Test.cpp`, `src/engine/ExportParityTest.cpp` and
//! `src/engine/RenderAgainTest.cpp`. The engines, devices, files and logs stay the app's.

use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::note::Note;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;

use crate::export_options::{DitherMode, Format as FileFormat, Options, TailMode};

/// The parity test device's sample rate (`ParityDevice::rate` in `ExportParityTest.cpp`).
pub const PARITY_DEVICE_RATE: f64 = 48000.0;

/// The export parity test's options (`parityOptions`): float WAV at the device rate, the tail left, and playback
/// quality throughout (no HQ-for-all switch, no polyphony lift, no plugin warm-up — as the real-time bounce).
pub fn parity_options() -> Options {
    let mut o = Options::default();
    o.format = FileFormat::Wav;
    o.wav_bits = 32; // float: no dither, no rounding
    o.sample_rate = PARITY_DEVICE_RATE;
    o.tail = TailMode::Leave;
    o.hq_all_plugins = false;
    o.disable_max_polyphony = false;
    o.plugin_warm_up = false;
    o
}

/// The render-again test's export options (`exportOptions` in `RenderAgainTest.cpp`): float WAV, no dither,
/// 48 kHz, a two-second tail at most.
pub fn render_again_options() -> Options {
    let mut o = Options::default();
    o.format = FileFormat::Wav;
    o.wav_bits = 32;
    o.dither = DitherMode::None;
    o.sample_rate = PARITY_DEVICE_RATE;
    o.max_tail_seconds = 2.0;
    o
}

/// How long the 397 test's vocal is (its measured window is inside it).
pub const EXPORT397_SECONDS: f64 = 6.0;

/// One recorded stereo render (the C++ `Audio` of the parity and render-again tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    pub fn rms(&self) -> f64 {
        let mut sum = 0.0f64;
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            sum += (*l as f64) * (*l as f64) + (r as f64) * (r as f64);
        }
        if self.left.is_empty() { 0.0 } else { (sum / (2.0 * self.left.len() as f64)).sqrt() }
    }

    pub fn audible(&self) -> bool {
        self.rms() > 1.0e-3
    }

    /// The largest difference to `other` (their lengths must match; 1e9 when they do not).
    pub fn diff(&self, other: &Audio) -> f64 {
        if other.left.len() != self.left.len() {
            return 1.0e9;
        }
        let mut d = 0.0f64;
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            let ol = other.left[i];
            let or = other.right.get(i).copied().unwrap_or(0.0);
            d = d.max((*l - ol).abs().max((r - or).abs()) as f64);
        }
        d
    }

    pub fn describe(&self) -> String {
        format!("{} frames, RMS {:.5}", self.left.len(), self.rms())
    }

    /// The largest difference over the first `n` samples (the parity test).
    pub fn max_diff(&self, other: &Audio, n: usize) -> f32 {
        let mut d = 0.0f32;
        for i in 0..n.min(self.left.len()).min(other.left.len()) {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            let or = other.right.get(i).copied().unwrap_or(0.0);
            d = d.max((self.left[i] - other.left[i]).abs()).max((r - or).abs());
        }
        d
    }

    /// The first sample above `level` (the C++ default is 1e-4), or −1.
    pub fn first_sound(&self, level: f32) -> i32 {
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            if l.abs() > level || r.abs() > level {
                return i as i32;
            }
        }
        -1
    }
}

/// A gain as the UI prints it: one decimal and "dBFS", never below −200.
pub fn db_text(gain: f32) -> String {
    let db = if gain > 0.0 { (20.0 * gain.log10()).max(-200.0) } else { -200.0 };
    format!("{db:.1} dBFS")
}

/// Where two renders part: the first 10 ms window above −90 dBFS, or "never apart".
/// Port of `where` in `ExportParityTest.cpp`.
pub fn where_apart(a: &Audio, b: &Audio) -> String {
    let n = a.left.len().min(b.left.len());
    let mut w = 0;
    while w < n {
        let mut m = 0.0f32;
        for i in w..(n.min(w + 480)) {
            let ar = a.right.get(i).copied().unwrap_or(0.0);
            let br = b.right.get(i).copied().unwrap_or(0.0);
            m = m.max((a.left[i] - b.left[i]).abs()).max((ar - br).abs());
        }
        if m >= 3.16e-5 {
            return format!("first apart at {:.2} s ({})", w as f64 / 48000.0, db_text(m));
        }
        w += 480;
    }
    "never apart".to_owned()
}

/// The playback file the parity test keeps: "playback-<block>[-raced].wav".
pub fn parity_file_name(block: i32, raced: bool) -> String {
    format!("playback-{block}{}.wav", if raced { "-raced" } else { "" })
}

/// `LYNX_EXPORTPARITY_KEEP` is used only when it is an absolute path.
pub fn parity_keep_folder(keep: &str) -> Option<&str> {
    let p = std::path::Path::new(keep);
    if p.is_absolute() { Some(keep) } else { None }
}

/// The 397 test's keep folder (`LYNX_190UZ_KEEP` in `keepWav`): used only when it is an absolute path.
pub fn export397_keep_folder(keep: &str) -> Option<&str> {
    parity_keep_folder(keep)
}

/// `LYNX_EXPORTPARITY_NOAUTO=1`: the parity song drops its automation (and its last Playlist clip, the automation
/// clip round 190hn's check appends) before both renders.
pub fn parity_no_auto(value: Option<&str>) -> bool {
    value == Some("1")
}

/// A JUCE `String::getDoubleValue` (the `at` lambda of the parity stress points): the leading numeric prefix of
/// the text (after leading whitespace), or 0 when there is none.
fn juce_double_value(text: &str) -> f64 {
    let bytes = text.trim_start().as_bytes();
    let mut end = 0usize;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        end = 1;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    while end < bytes.len() {
        match bytes[end] {
            b'0'..=b'9' => seen_digit = true,
            b'.' if !seen_dot => seen_dot = true,
            _ => break,
        }
        end += 1;
    }
    if !seen_digit {
        return 0.0;
    }
    if matches!(bytes.get(end), Some(b'e') | Some(b'E')) {
        let mut exp_end = end + 1;
        if matches!(bytes.get(exp_end), Some(b'+') | Some(b'-')) {
            exp_end += 1;
        }
        let digits_from = exp_end;
        while matches!(bytes.get(exp_end), Some(b'0'..=b'9')) {
            exp_end += 1;
        }
        if exp_end > digits_from {
            end = exp_end;
        }
    }
    text.trim_start()[..end].parse::<f64>().unwrap_or(0.0)
}

/// An `LYNX_EXPORTPARITY_*` seconds switch (`at`): the environment value when set and non-empty, else `fallback`.
pub fn parity_env_seconds(value: Option<&str>, fallback: f64) -> f64 {
    match value {
        Some(v) if !v.is_empty() => juce_double_value(v),
        _ => fallback,
    }
}

/// `LYNX_EXPORTPARITY_ENGAGE_AT` (default 3.5 s): `Some` when the render-ahead stress point is on (≥ 0).
pub fn parity_engage_at(value: Option<&str>) -> Option<f64> {
    let s = parity_env_seconds(value, 3.5);
    if s >= 0.0 { Some(s) } else { None }
}

/// `LYNX_EXPORTPARITY_RELEASE_AT` (default 2.0 s): `Some` when the release stress point is on (≥ 0).
pub fn parity_release_at(value: Option<&str>) -> Option<f64> {
    let s = parity_env_seconds(value, 2.0);
    if s >= 0.0 { Some(s) } else { None }
}

/// The parity test's diagnosis switches on its song (the `LYNX_EXPORTPARITY_CHANNELS="0,2"` and
/// `LYNX_EXPORTPARITY_NOAUTO=1` handling of `exportParitySelfTest`): with a channels list, every unlisted channel
/// is muted; with NOAUTO, the automations and the Playlist's last clip go.
pub fn apply_parity_diagnosis_switches(song: &mut Song, channels_env: Option<&str>, no_auto_env: Option<&str>) {
    if let Some(only) = channels_env.filter(|v| !v.is_empty()) {
        let listed: Vec<&str> = only.split(',').collect();
        let count = song.channels.len();
        for c in 0..count {
            song.channels.edit()[c].muted = !listed.contains(&c.to_string().as_str());
        }
    }
    if parity_no_auto(no_auto_env) {
        song.automations.clear();
        song.playlist.edit().pop();
    }
}

/// `LYNX_EXPORTPARITY_RENDERAHEAD=1`: render ahead from the first block (the diagnosis switch).
pub fn parity_render_ahead_requested(value: Option<&str>) -> bool {
    value == Some("1")
}

/// The measured part of the 397 test: from 0.1 s to 0.4 s before the clip's end (playback goes on past the song's end).
pub fn export397_window(rate: f64) -> (usize, usize) {
    ((0.1 * rate) as usize, ((EXPORT397_SECONDS - 0.4) * rate) as usize)
}

/// A check title as a file-name tag (the C++ replaces " /()'." by underscores).
pub fn export397_tag(title: &str) -> String {
    title.chars().map(|c| if " /()'.".contains(c) { '_' } else { c }).collect()
}

/// The 397 test's regression checks: always the three, and with `full` the other block sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Export397Case {
    pub title: &'static str,
    pub rate: f64,
    pub block: i32,
}

pub fn export397_cases(full: bool) -> Vec<Export397Case> {
    let mut out = vec![
        Export397Case { title: "the chain on the Master", rate: 48000.0, block: 512 },
        Export397Case { title: "the chain on the Master", rate: 44100.0, block: 512 },
        Export397Case { title: "the chain on insert 1", rate: 48000.0, block: 512 },
    ];
    if full {
        out.push(Export397Case { title: "the chain on the Master", rate: 48000.0, block: 441 });
        out.push(Export397Case { title: "the chain on the Master", rate: 48000.0, block: 128 });
        out.push(Export397Case { title: "the chain on the Master", rate: 44100.0, block: 1024 });
    }
    out
}

/// The 397 report's octave band centres (Hz): 31.5 Hz … 16 kHz.
pub const EXPORT397_BAND_CENTRES: [f64; 10] =
    [31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

/// One measured render (the C++ `Measure`): the mid's octave-band powers and the mid/side, RMS and peak levels, in dB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Export397Measure {
    pub band: [f64; 10],
    pub rms_db: f64,
    pub peak_db: f64,
    pub side_mid_db: f64,
}

/// A power as decibels (`dbOf`): 10·log10, floored at 1e-20 (so silence reads −200 dB).
pub fn db_of_power(power: f64) -> f64 {
    10.0 * power.max(1.0e-20).log10()
}

/// The magnitudes of the 4096-point forward DFT of `x` (the JUCE `FFT` the C++ measure uses is unscaled).
fn fft_magnitudes(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    let mut re: Vec<f64> = x.to_vec();
    let mut im = vec![0.0f64; n];
    // bit-reversed order
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cwr, mut cwi) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (re[b] * cwr - im[b] * cwi, re[b] * cwi + im[b] * cwr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
                let (nwr, nwi) = (cwr * wr - cwi * wi, cwr * wi + cwi * wr);
                cwr = nwr;
                cwi = nwi;
            }
        }
        len <<= 1;
    }
    (0..=n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).collect()
}

/// The 397 test's measure of `a` over `[from, to)` at `rate` (the C++ `Stereo` carries its own rate; the Rust
/// `Audio` does not, so it is a parameter here): a Welch power spectrum of the mid over 4096-point Hann frames
/// (hop 2048), summed into octave bands, plus the side/mid energy ratio, RMS and peak (all in dB). Port of
/// `measure` in `Export397Test.cpp`.
pub fn export397_measure(a: &Audio, rate: f64, from: usize, to: usize) -> Export397Measure {
    let to = to.min(a.left.len());
    let mut m = Export397Measure::default();
    const SIZE: usize = 4096;
    let mut power = vec![0.0f64; SIZE / 2 + 1];
    let mut frames = 0i32;
    let mut s = from;
    while s + SIZE <= to {
        let mut buf = vec![0.0f64; SIZE];
        for i in 0..SIZE {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / SIZE as f64).cos();
            let l = a.left[s + i] as f64;
            let r = a.right.get(s + i).copied().unwrap_or(0.0) as f64;
            buf[i] = w * 0.5 * (l + r);
        }
        for (k, mag) in fft_magnitudes(&buf).into_iter().enumerate() {
            power[k] += mag * mag;
        }
        frames += 1;
        s += SIZE / 2;
    }
    let sqrt2 = std::f64::consts::SQRT_2;
    for (b, centre) in EXPORT397_BAND_CENTRES.iter().enumerate() {
        let mut p = 0.0f64;
        for k in 1..=SIZE / 2 {
            let hz = k as f64 * rate / SIZE as f64;
            if hz >= centre / sqrt2 && hz < centre * sqrt2 {
                p += power[k];
            }
        }
        m.band[b] = db_of_power(p / frames.max(1) as f64);
    }
    let (mut mid, mut side, mut sum, mut peak) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for i in from..to {
        let l = a.left[i] as f64;
        let r = a.right.get(i).copied().unwrap_or(0.0) as f64;
        let mid_i = 0.5 * (l + r);
        let side_i = 0.5 * (l - r);
        mid += mid_i * mid_i;
        side += side_i * side_i;
        sum += 0.5 * (l * l + r * r);
        peak = peak.max(l.abs()).max(r.abs());
    }
    m.side_mid_db = db_of_power(side) - db_of_power(mid);
    m.rms_db = db_of_power(sum / (to.saturating_sub(from)).max(1) as f64);
    m.peak_db = 20.0 * peak.max(1.0e-10).log10();
    m
}

/// The lag of `b` against `a` (`b[i + lag] ~ a[i]`) by cross-correlation of the mid, within ±`max_lag` (every third
/// sample). Port of `bestLag` in `Export397Test.cpp` — including its short-signal behaviour: when the overlap range
/// is empty every correlation is 0, so the first candidate, −`max_lag`, stands.
pub fn best_lag(a: &Audio, b: &Audio, max_lag: i32) -> i32 {
    if max_lag < 0 {
        return 0;
    }
    let n = a.left.len().min(b.left.len());
    let max = max_lag as usize;
    let from = max;
    let to = if n > max * 2 { n - max } else { 0 };
    let (mut best, mut lag) = (-1.0e300f64, 0i32);
    for k in -max_lag..=max_lag {
        let mut c = 0.0f64;
        let mut i = from;
        while i < to {
            let j = (i as i64 + k as i64) as usize;
            let ar = a.right.get(i).copied().unwrap_or(0.0);
            let br = b.right.get(j).copied().unwrap_or(0.0);
            c += (a.left[i] as f64 + ar as f64) * (b.left[j] as f64 + br as f64);
            i += 3;
        }
        if c > best {
            best = c;
            lag = k;
        }
    }
    lag
}

/// The null depth of `b` against `a` (dB of the difference's energy under `a`'s), `b` shifted by `lag`, over
/// `[from, to)`. Port of `nullDepth` in `Export397Test.cpp`.
pub fn null_depth(a: &Audio, b: &Audio, lag: i32, from: usize, to: usize) -> f64 {
    let (mut e, mut d) = (0.0f64, 0.0f64);
    for i in from..to {
        let j = i as i64 + lag as i64;
        if j < 0 || j as usize >= b.left.len() || i >= a.left.len() {
            continue;
        }
        let j = j as usize;
        let dl = a.left[i] as f64 - b.left[j] as f64;
        let dr = a.right.get(i).copied().unwrap_or(0.0) as f64 - b.right.get(j).copied().unwrap_or(0.0) as f64;
        e += a.left[i] as f64 * a.left[i] as f64 + (a.right.get(i).copied().unwrap_or(0.0) as f64).powi(2);
        d += dl * dl + dr * dr;
    }
    db_of_power(d) - db_of_power(e)
}

/// One report row: the name padded to 34, the ten bands (1 decimal, width 7; against `reference` when given), then
/// RMS and side/mid (2 decimals), and the peak when there is no reference. Port of `row` in `Export397Test.cpp`
/// (callers trim it there; this keeps the C++ padding).
pub fn export397_row(name: &str, m: &Export397Measure, reference: Option<&Export397Measure>) -> String {
    let mut t = format!("{name:<34}");
    for b in 0..10 {
        let v = match reference {
            Some(r) => m.band[b] - r.band[b],
            None => m.band[b],
        };
        t.push_str(&format!("{v:>7.1}"));
    }
    let rms = match reference {
        Some(r) => m.rms_db - r.rms_db,
        None => m.rms_db,
    };
    let sm = match reference {
        Some(r) => m.side_mid_db - r.side_mid_db,
        None => m.side_mid_db,
    };
    t.push_str(&format!("  rms {rms:.2}  S/M {sm:.2}"));
    if reference.is_none() {
        t.push_str(&format!("  peak {:.2}", m.peak_db));
    }
    t
}

/// The report's header row: "octave band (Hz)" padded to 34, then each band centre ("16k" from 1 kHz up) in width 7.
/// Port of `header` in `Export397Test.cpp`.
pub fn export397_header() -> String {
    let mut t = format!("{:<34}", "octave band (Hz)");
    for c in EXPORT397_BAND_CENTRES {
        let label = if c >= 1000.0 { format!("{}k", (c / 1000.0) as i32) } else { format!("{}", c as i32) };
        t.push_str(&format!("{label:>7}"));
    }
    t
}

/// The null depth the 397 test accepts: below −90 dB (deeper is better).
pub fn export397_depth_passes(depth_db: f64) -> bool {
    depth_db <= -90.0
}

/// Playback aligned to the reference export (the `aligned` lambda of `export397SelfTest`): drop the coarse offset
/// (the difference of the first sounds, at the 397 test's 1e-3 level — the device's first callbacks come before
/// the start), then fine-tune by [`best_lag`] within ±32 samples, never below zero.
pub fn export397_aligned(played: &Audio, reference: &Audio) -> Audio {
    let coarse = (played.first_sound(1.0e-3) - reference.first_sound(1.0e-3)).max(0) as usize;
    let shifted = Audio {
        left: played.left.iter().skip(coarse.min(played.left.len())).copied().collect(),
        right: played.right.iter().skip(coarse.min(played.right.len())).copied().collect(),
    };
    let lag = (coarse as i32 + best_lag(reference, &shifted, 32)).max(0) as usize;
    Audio {
        left: played.left.iter().skip(lag.min(played.left.len())).copied().collect(),
        right: played.right.iter().skip(lag.min(played.right.len())).copied().collect(),
    }
}

/// The 397 test's final line: "OK", or "ERROR " with the errors joined by "; ".
pub fn export397_result(errors: &[String]) -> String {
    if errors.is_empty() { "OK".to_owned() } else { format!("ERROR {}", errors.join("; ")) }
}

/// The default song (Pattern mode) of the render-again test; `exact` drops the Clap and the Hat (their noise goes on
/// from one play to the next) and adds a synth line, so every render is the same bit for bit.
pub fn render_again_test_song(exact: bool) -> Song {
    let mut s = Song::make_default();
    if exact {
        let notes = s.patterns[0].notes.edit();
        notes.retain(|n| n.channel != 1 && n.channel != 2);
        for k in 0..4 {
            notes.push(Note {
                channel: 4,
                start: k * PPQ,
                length: PPQ / 2,
                key: 60 + 3 * k as i32,
                ..Default::default()
            });
        }
    }
    s
}

/// ... in Song mode: its pattern twice on track 1.
pub fn render_again_song_mode_song(exact: bool) -> Song {
    let mut s = render_again_test_song(exact);
    s.playlist.clear();
    for bar in 0..2 {
        s.playlist.push(Clip { pattern: 0, track: 0, start: bar * 4 * PPQ, length: 4 * PPQ, ..Default::default() });
    }
    s.mode = PlayMode::Song;
    s
}

/// The render-again condition: the second render must be audible and equal the first bit for bit. Returns the
/// problem line (what the C++ adds to its problems), or None.
pub fn render_again_problem(what: &str, first: &Audio, again: &Audio) -> Option<String> {
    let d = first.diff(again);
    if !first.audible() || !again.audible() || d > 0.0 {
        return Some(format!(
            "{what} (first {}, again {}, max diff {d:.9})",
            first.describe(),
            again.describe()
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_measures_match_the_cpp() {
        let a = Audio { left: vec![0.5, -0.25, 0.0], right: vec![0.5, 0.25, 0.0] };
        let expected = (((0.25 + 0.25) + (0.0625 + 0.0625)) / 6.0f64).sqrt();
        assert!((a.rms() - expected).abs() < 1e-12);
        assert!(a.audible());
        assert!(!Audio::default().audible());
        assert_eq!(a.first_sound(1.0e-4), 0);
        assert_eq!(Audio { left: vec![0.0, 0.0, 0.2], right: vec![0.0, 0.0, 0.0] }.first_sound(1.0e-4), 2);
        assert_eq!(Audio::default().first_sound(1.0e-4), -1);
        assert_eq!(a.max_diff(&Audio { left: vec![0.25, -0.25, 0.0], right: vec![0.5, 0.0, 0.0] }, 3), 0.25);
        assert_eq!(a.diff(&a), 0.0);
        assert_eq!(a.diff(&Audio::default()), 1.0e9); // lengths differ
        assert_eq!(a.describe(), "3 frames, RMS 0.32275");
    }

    #[test]
    fn where_two_renders_part() {
        let a = Audio { left: vec![0.0; 1000], right: vec![0.0; 1000] };
        assert_eq!(where_apart(&a, &a), "never apart");
        let mut b = a.clone();
        b.left[960] = 0.01; // the third window
        assert_eq!(where_apart(&a, &b), "first apart at 0.02 s (-40.0 dBFS)");
        assert_eq!(db_text(0.0), "-200.0 dBFS");
        assert_eq!(db_text(1.0), "0.0 dBFS");
    }

    #[test]
    fn parity_file_names_and_switches() {
        assert_eq!(parity_file_name(441, false), "playback-441.wav");
        assert_eq!(parity_file_name(512, true), "playback-512-raced.wav");
        assert_eq!(parity_keep_folder("/tmp/keep"), Some("/tmp/keep"));
        assert_eq!(parity_keep_folder("relative/keep"), None);
        assert!(parity_render_ahead_requested(Some("1")));
        assert!(!parity_render_ahead_requested(Some("0")) && !parity_render_ahead_requested(None));
    }

    #[test]
    fn export397_window_tags_cases_and_result() {
        // (5.6 is not exact in binary: the C++ truncates the same way)
        assert_eq!(export397_window(44100.0), (4410, 246959));
        assert_eq!(export397_window(48000.0), (4800, 268800));
        assert_eq!(export397_tag("the chain on the Master / 48 kHz (HQ)"), "the_chain_on_the_Master___48_kHz__HQ_");
        assert_eq!(export397_tag("plain"), "plain");
        let base = export397_cases(false);
        assert_eq!(base.len(), 3);
        assert_eq!(base[2].title, "the chain on insert 1");
        let all = export397_cases(true);
        assert_eq!(all.len(), 6);
        assert_eq!((all[3].rate, all[3].block), (48000.0, 441));
        assert_eq!((all[5].rate, all[5].block), (44100.0, 1024));
        assert!(export397_depth_passes(-90.0) && export397_depth_passes(-120.0));
        assert!(!export397_depth_passes(-89.9));
        assert_eq!(export397_result(&[]), "OK");
        assert_eq!(export397_result(&["a".into(), "b".into()]), "ERROR a; b");
    }

    #[test]
    fn parity_diagnosis_switches_match_the_cpp() {
        assert_eq!(export397_keep_folder("/tmp/keep"), Some("/tmp/keep"));
        assert_eq!(export397_keep_folder("relative"), None);
        assert!(parity_no_auto(Some("1")));
        assert!(!parity_no_auto(Some("0")) && !parity_no_auto(None));

        // JUCE getDoubleValue: leading numeric prefix, 0 when there is none; the env fallback when unset/empty
        assert_eq!(parity_env_seconds(Some("3.5"), 9.0), 3.5);
        assert_eq!(parity_env_seconds(Some("abc"), 9.0), 0.0);
        assert_eq!(parity_env_seconds(Some("2.5s"), 9.0), 2.5);
        assert_eq!(parity_env_seconds(Some(" 4 "), 9.0), 4.0);
        assert_eq!(parity_env_seconds(Some("-1.25e1x"), 9.0), -12.5);
        assert_eq!(parity_env_seconds(Some(""), 9.0), 9.0);
        assert_eq!(parity_env_seconds(None, 9.0), 9.0);
        assert_eq!(parity_engage_at(None), Some(3.5));
        assert_eq!(parity_release_at(None), Some(2.0));
        assert_eq!(parity_engage_at(Some("0")), Some(0.0));
        assert_eq!(parity_release_at(Some("-1")), None);
        assert_eq!(parity_engage_at(Some("abc")), Some(0.0)); // a set but unparsable value is 0, which is ≥ 0: on

        let mut song = Song::make_default();
        let count = song.channels.len();
        apply_parity_diagnosis_switches(&mut song, Some("0,2"), None);
        for c in 0..count {
            assert_eq!(song.channels[c].muted, c != 0 && c != 2);
        }
        // no list, no NOAUTO: untouched
        apply_parity_diagnosis_switches(&mut song, None, Some("1"));
        let mut song = render_again_song_mode_song(true);
        assert_eq!(song.playlist.len(), 2);
        song.automations.push(lynx_core::song::automation::Automation::default());
        apply_parity_diagnosis_switches(&mut song, Some(""), Some("1"));
        assert_eq!(song.playlist.len(), 1);
        assert!(song.automations.is_empty());
        // NOAUTO off: the clip and the automations stay
        let mut song = render_again_song_mode_song(true);
        song.automations.push(lynx_core::song::automation::Automation::default());
        apply_parity_diagnosis_switches(&mut song, None, Some("0"));
        assert_eq!(song.playlist.len(), 2);
        assert_eq!(song.automations.len(), 1);
    }

    #[test]
    fn parity_and_render_again_options_match_the_cpp() {
        let o = parity_options();
        assert_eq!(o.format, FileFormat::Wav);
        assert_eq!(o.wav_bits, 32);
        assert_eq!(o.sample_rate, PARITY_DEVICE_RATE);
        assert_eq!(o.tail, TailMode::Leave);
        assert!(!o.hq_all_plugins && !o.disable_max_polyphony && !o.plugin_warm_up);
        assert!(Options::default().plugin_warm_up); // the defaults the parity options switch off

        let o = render_again_options();
        assert_eq!(o.format, FileFormat::Wav);
        assert_eq!(o.wav_bits, 32);
        assert_eq!(o.dither, DitherMode::None);
        assert_eq!(o.sample_rate, 48000.0);
        assert_eq!(o.max_tail_seconds, 2.0);
    }

    #[test]
    fn render_again_songs_and_condition() {
        let plain = render_again_test_song(false);
        assert_eq!(plain.mode, PlayMode::Pattern);
        let exact = render_again_test_song(true);
        assert!(exact.patterns[0].notes.iter().all(|n| n.channel != 1 && n.channel != 2));
        let synth: Vec<&Note> = exact.patterns[0].notes.iter().filter(|n| n.channel == 4).collect();
        assert_eq!(synth.len(), 4);
        assert_eq!(synth.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 63, 66, 69]);
        assert_eq!(synth[2].start, 2 * PPQ);
        assert_eq!(synth[0].length, PPQ / 2);

        let song = render_again_song_mode_song(true);
        assert_eq!(song.mode, PlayMode::Song);
        assert_eq!(song.playlist.len(), 2);
        assert_eq!((song.playlist[1].start, song.playlist[1].length), (4 * PPQ, 4 * PPQ));

        let first = Audio { left: vec![0.5, 0.25], right: vec![0.5, 0.25] };
        assert_eq!(render_again_problem("export twice", &first, &first), None);
        let silent = Audio::default();
        assert!(render_again_problem("export twice", &first, &silent).unwrap().contains("again 0 frames"));
        let mut changed = first.clone();
        changed.left[1] = 0.5; // exactly 0.25 more
        assert!(render_again_problem("export twice", &first, &changed).unwrap().contains("max diff 0.25"));
    }

    fn wiggly(n: usize) -> Audio {
        // a deterministic, correlation-friendly signal (no RNG: the lag search must find the exact shift)
        let mut a = Audio { left: vec![0.0; n], right: vec![0.0; n] };
        for i in 0..n {
            let t = i as f64;
            a.left[i] = (0.4 * (2.0 * std::f64::consts::PI * t / 37.0).sin()
                + 0.3 * (2.0 * std::f64::consts::PI * t / 11.0 + 1.0).sin()
                + 0.002 * ((i * 2654435761usize) % 1000) as f64) as f32;
            a.right[i] = 0.8 * a.left[i];
        }
        a
    }

    #[test]
    fn best_lag_and_null_depth_match_the_cpp() {
        assert_eq!(db_of_power(0.0), -200.0);
        assert_eq!(db_of_power(1.0e-25), -200.0);
        assert!((db_of_power(100.0) - 20.0).abs() < 1e-12);

        let a = wiggly(2000);
        // b delayed by 3 samples: b[i + 3] ~ a[i]
        let mut b = Audio { left: vec![0.0; 2000], right: vec![0.0; 2000] };
        for i in 0..1997 {
            b.left[i + 3] = a.left[i];
            b.right[i + 3] = a.right[i];
        }
        assert_eq!(best_lag(&a, &b, 32), 3);
        assert_eq!(best_lag(&a, &a, 32), 0);
        // an empty overlap range: every correlation is 0, so the first candidate (−max) stands (the C++ behaviour)
        assert_eq!(best_lag(&wiggly(10), &wiggly(10), 32), -32);

        // identical renders null to the −200 dB floor under their own energy
        let e: f64 = a.left.iter().chain(a.right.iter()).map(|x| (*x as f64) * (*x as f64)).sum();
        let expected = -200.0 - db_of_power(e);
        assert!((null_depth(&a, &a, 0, 0, 2000) - expected).abs() < 1e-9);
        // un-shifted by the found lag, the delayed copy nulls almost perfectly; without it, it does not
        assert!(null_depth(&a, &b, 3, 100, 1900) < -60.0);
        assert!(null_depth(&a, &b, 0, 100, 1900) > -20.0);
        assert!(export397_depth_passes(null_depth(&a, &b, 3, 100, 1900)));
    }

    #[test]
    fn export397_measure_of_silence_and_a_tone() {
        let silence = Audio { left: vec![0.0; 16384], right: vec![0.0; 16384] };
        let m = export397_measure(&silence, 48000.0, 0, 16384);
        assert!(m.band.iter().all(|b| *b == -200.0));
        assert_eq!(m.rms_db, -200.0);
        assert_eq!(m.peak_db, -200.0);
        assert_eq!(m.side_mid_db, 0.0); // dbOf(0) − dbOf(0)

        // a tone exactly on bin 86 (1007.8 Hz at 48 kHz), 0.5 peak on both channels
        let rate = 48000.0;
        let hz = 86.0 * rate / 4096.0;
        let mut tone = Audio { left: vec![0.0; 16384], right: vec![0.0; 16384] };
        for i in 0..16384 {
            let v = (0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32;
            tone.left[i] = v;
            tone.right[i] = v;
        }
        let m = export397_measure(&tone, rate, 0, 16384);
        // the sampled peak is within a phase step of 0.5 (the tone sits halfway between two samples at worst)
        assert!((m.peak_db - 20.0 * 0.5f64.log10()).abs() < 0.05);
        // RMS of a sine is peak/√2 on the summed channels: the C++ sum averages ½(L²+R²), giving −9.03 dB
        assert!((m.rms_db - db_of_power(0.125)).abs() < 0.02);
        assert!(m.side_mid_db < -150.0); // no side content at all
        // the 1 kHz band (index 5) dominates; the 31.5 Hz band is leakage only, far below
        let (best, _) = m.band.iter().enumerate().max_by(|x, y| x.1.partial_cmp(y.1).unwrap()).unwrap();
        assert_eq!(best, 5);
        assert!(m.band[5] > m.band[0] + 50.0);
        // a window shorter than one frame: bands at the floor, levels still measured
        let short = export397_measure(&tone, rate, 0, 1000);
        assert!(short.band.iter().all(|b| *b == -200.0));
        assert!(short.rms_db > -20.0);
    }

    #[test]
    fn export397_aligned_drops_the_coarse_and_fine_offsets() {
        // a periodic base whose first sound is at 100; playback is it delayed by 257 samples (357 first sound)
        let n = 2000;
        let mut base = Audio { left: vec![0.0; n], right: vec![0.0; n] };
        for i in 100..n {
            base.left[i] = ((i % 97) as f32 - 48.0) / 48.0;
            base.right[i] = 0.5 * base.left[i];
        }
        let mut played = Audio { left: vec![0.0; n], right: vec![0.0; n] };
        for i in 257..n {
            played.left[i] = base.left[i - 257];
            played.right[i] = base.right[i - 257];
        }
        let aligned = export397_aligned(&played, &base);
        // the aligned playback is the same signal, dropped by the 257-sample delay (and so 257 shorter)
        assert_eq!(aligned.left.len(), n - 257);
        assert_eq!(aligned.left, base.left[..n - 257]);
        assert_eq!(aligned.right, base.right[..n - 257]);
        // already aligned: unchanged
        assert_eq!(export397_aligned(&base, &base).left, base.left);
        // both silent: first sounds are both −1, the coarse offset is 0, and the lag search finds nothing
        assert_eq!(export397_aligned(&Audio::default(), &Audio::default()), Audio::default());
    }

    #[test]
    fn export397_row_and_header_match_the_cpp_layout() {
        let m = Export397Measure {
            band: [0.0, 1.0, -2.0, 3.5, -4.5, 5.0, -6.0, 7.0, -8.0, 9.0],
            rms_db: -12.5,
            peak_db: -3.25,
            side_mid_db: -40.0,
        };
        // name padded right to 34 ("playback" is 8 chars, then 26 spaces)
        let row = export397_row("playback", &m, None);
        let expected = format!(
            "playback{}    0.0    1.0   -2.0    3.5   -4.5    5.0   -6.0    7.0   -8.0    9.0  rms -12.50  S/M -40.00  peak -3.25",
            " ".repeat(26)
        );
        assert_eq!(row, expected);

        let reference = Export397Measure { band: [1.0; 10], rms_db: -10.0, peak_db: 0.0, side_mid_db: -42.0 };
        let against = export397_row("export vs playback", &m, Some(&reference));
        assert!(against.starts_with("export vs playback"));
        assert!(against.contains("rms -2.50  S/M 2.00"));
        assert!(!against.contains("peak")); // the peak is only printed against no reference

        let header = export397_header();
        let fields = ["     31", "     63", "    125", "    250", "    500", "     1k", "     2k", "     4k", "     8k", "    16k"];
        assert!(fields.iter().all(|f| f.len() == 7));
        let expected_header = format!("octave band (Hz){}", " ".repeat(18)) + &fields.concat();
        assert_eq!(header.len(), 34 + 70);
        assert_eq!(header, expected_header);
    }
}
