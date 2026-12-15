//! Smart Tempo: the project's tempo follows a free recording.
//! Port of `core/SmartTempo.h`.
//!
//! The beat tracker is LYNX's own (Ellis 2007 dynamic programming over
//! `TempoDetect`'s onset curve, as `AutoWarp` does, run twice: a loose pass for
//! the local tempo, then a tight one that follows it; each beat moved onto the
//! attack under it, `TimeStretch`'s detector). The analysis writes tempo markers,
//! one per bar, glide off, and leaves the clip unwarped.

use lynx_core::song::automation::AutomationTargetKind;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::song::Song;
use lynx_core::song::tempomap;
use lynx_engine::time_stretch::detect_attacks;
use lynx_engine_g::tempo_detect;

use crate::tempo_markers::{self, Mark, PPQ};

// --- the analysis ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub beats_per_bar: i32,  // pulses per bar (the meter's numerator where the clip starts)
    pub downbeat_shift: i32,  // the bars start this many beats after the first beat
    pub tempo_factor: f64,   // 0.5 / 2: the detector's pulse taken at half / double speed
}

impl Default for Options {
    fn default() -> Self {
        Self { beats_per_bar: 4, downbeat_shift: 0, tempo_factor: 1.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub beats: Vec<f64>, // seconds in the analysed audio, increasing
    pub bars: Vec<f64>,  // seconds of the downbeats (every beatsPerBar-th beat from the first downbeat)
    pub bpm: f64,       // the detector's overall tempo (after tempoFactor)
}

impl Analysis {
    pub fn ok(&self) -> bool {
        self.bars.len() >= 2
    }
}

pub mod detail {
    //! Ellis' dynamic programming beat tracker (shared by both passes).

    /// `curve`: frames of `hop` seconds; `tau(i)`: the beat period in frames at
    /// frame `i`; `tightness` penalises a beat interval away from it. Returns
    /// the beats, in frames.
    pub fn track<F: Fn(i64) -> f64>(curve: &[f32], tau: F, tightness: f64) -> Vec<i64> {
        let n = curve.len() as i64;
        let mut score = vec![0.0f64; curve.len()];
        let mut from = vec![-1i64; curve.len()];
        let mut norm = 0.0f64;
        for &v in curve {
            norm = norm.max(v as f64);
        }
        norm = if norm > 0.0 { 1.0 / norm } else { 1.0 };
        for i in 0..n {
            let t = tau(i).max(2.0);
            let mut best = 0.0f64;
            let mut arg = -1i64;
            let j0 = i - (1.6 * t).ceil() as i64;
            let j1 = i - (0.6 * t).floor() as i64;
            for j in j0..=j1 {
                if j < 0 {
                    continue;
                }
                let lg = ((i - j) as f64 / t).ln();
                let v = score[j as usize] - tightness * lg * lg;
                if arg < 0 || v > best {
                    best = v;
                    arg = j;
                }
            }
            score[i as usize] = curve[i as usize] as f64 * norm + if arg >= 0 { best } else { 0.0 };
            from[i as usize] = arg;
        }
        let mut beats = Vec::new();
        if n == 0 {
            return beats;
        }
        let mut end = n - 1;
        let start = (n - tau(n - 1).ceil() as i64).max(0);
        for i in start..n {
            if score[i as usize] > score[end as usize] {
                end = i;
            }
        }
        let mut i = end;
        while i >= 0 {
            beats.push(i);
            i = from[i as usize];
        }
        beats.reverse();
        beats
    }
}

/// The beats and bars of mono audio. Short or pulseless audio: an `Analysis`
/// without bars.
pub fn analyse(mono: &[f32], frames: usize, sample_rate: f64, o: &Options) -> Analysis {
    let mut a = Analysis::default();
    let frames = frames.min(mono.len());
    if mono.is_empty() || frames < 16 || !(sample_rate > 0.0) {
        return a;
    }
    let mut d = tempo_detect::Options::default();
    d.snap_to_length = false;
    let detected = tempo_detect::detect(mono, None, frames, sample_rate, d);
    if !(detected.bpm > 0.0) {
        return a;
    }
    a.bpm = detected.bpm * o.tempo_factor.clamp(0.25, 4.0);
    let hop = (0.005 * sample_rate).round().max(16.0) / sample_rate;
    let curve = tempo_detect::onset_curve(mono, None, frames, sample_rate, hop);
    if curve.len() < 8 {
        return a;
    }
    let tau0 = 60.0 / detected.bpm / hop; // (the detector's own pulse: half / double are taken from its beats below)

    // pass 1: the overall tempo, loosely (a tempo that drifts by a fifth still tracks)
    let loose = detail::track(&curve, |_| tau0, 8.0);
    // the local beat period: the median of the nine intervals around each beat of
    // pass 1, between them interpolated
    let mut at = Vec::new();
    let mut period = Vec::new();
    for k in 1..loose.len() {
        let mut win = Vec::new();
        let lo = if k > 4 { k - 4 } else { 1 };
        let hi = (loose.len() - 1).min(k + 4);
        for j in lo..=hi {
            win.push((loose[j] - loose[j - 1]) as f64);
        }
        let mid = win.len() / 2;
        win.select_nth_unstable_by(mid, |x, y| x.partial_cmp(y).unwrap());
        let m = win[mid];
        // (a beat the loose pass skipped or doubled shows as an interval near 2x
        // or 0.5x: the overall period instead)
        at.push(0.5 * (loose[k] + loose[k - 1]) as f64);
        period.push(if m > 1.5 * tau0 || m < 0.66 * tau0 { tau0 } else { m });
    }
    let tau_at = |i: i64| -> f64 {
        if at.is_empty() {
            return tau0;
        }
        if i as f64 <= at[0] {
            return period[0];
        }
        if i as f64 >= *at.last().unwrap() {
            return *period.last().unwrap();
        }
        let k = at.partition_point(|&x| x <= i as f64);
        let f = (i as f64 - at[k - 1]) / (at[k] - at[k - 1]).max(1.0);
        period[k - 1] + f * (period[k] - period[k - 1])
    };
    // pass 2: tight, following the local tempo
    let tight = detail::track(&curve, tau_at, 100.0);

    // each beat onto the attack within a sixth of its beat (the onset curve's peaks are broad)
    let attacks = detect_attacks(&mono[..frames], sample_rate, 6.0);
    let attack_seconds: Vec<f64> = attacks.iter().map(|&x| x as f64 / sample_rate).collect();
    // (the C++ keeps this peak for later use; nothing reads it yet)
    let mut peak = 0.0f64;
    for &v in &mono[..frames] {
        peak = peak.max((v as f64).abs());
    }
    let _ = peak;
    // the first and last sound (beats the tracker put in leading or trailing silence go)
    let mut first = 0.0;
    let mut last = frames as f64 / sample_rate;
    if let (Some(&f), Some(&l)) = (attack_seconds.first(), attack_seconds.last()) {
        first = f;
        last = l;
    }
    let mut next = 0usize;
    for &b in &tight {
        let local = tau_at(b) * hop;
        let mut t = b as f64 * hop;
        if t < first - 0.5 * local || t > last + 0.5 * local {
            continue;
        }
        while next < attack_seconds.len() && attack_seconds[next] < t - local / 6.0 {
            next += 1;
        }
        let mut best_d = local / 6.0;
        let mut k = next;
        while k < attack_seconds.len() && attack_seconds[k] <= t + local / 6.0 {
            if (attack_seconds[k] - t).abs() < best_d {
                best_d = (attack_seconds[k] - t).abs();
                t = attack_seconds[k];
            }
            k += 1;
        }
        if a.beats.last().map_or(true, |&last_beat| t > last_beat + 0.3 * local) {
            a.beats.push(t);
        }
    }
    // half / double: every other beat, or a beat between each two
    if o.tempo_factor < 0.75 && a.beats.len() > 2 {
        a.beats = a.beats.iter().step_by(2).copied().collect();
    } else if o.tempo_factor > 1.5 && a.beats.len() > 1 {
        let mut twice = Vec::new();
        for k in 0..a.beats.len() - 1 {
            twice.push(a.beats[k]);
            twice.push(0.5 * (a.beats[k] + a.beats[k + 1]));
        }
        twice.push(*a.beats.last().unwrap());
        a.beats = twice;
    }
    let per = o.beats_per_bar.max(1) as usize;
    let mut k = o.downbeat_shift.max(0) as usize;
    while k < a.beats.len() {
        a.bars.push(a.beats[k]);
        k += per;
    }
    a
}

// --- the tempo map of the markers ---------------------------------------------------------

/// The project's tempo as the tempo markers set it: a start tempo, then each
/// marker's (held, or ramped into: glide). Smart Tempo works on it only when
/// nothing else moves the tempo (`blocked_by`).
#[derive(Clone, Debug)]
pub struct Map {
    pub start_bpm: f64,
    pub marks: Vec<Mark>, // sorted by tick
}

impl Default for Map {
    fn default() -> Self {
        Self { start_bpm: 120.0, marks: Vec::new() }
    }
}

impl Map {
    pub fn of(song: &Song) -> Self {
        Self { start_bpm: tempo_markers::start_tempo(song), marks: tempo_markers::list(song) }
    }

    /// seconds from tick 0 to `tick`
    pub fn seconds(&self, tick: f64) -> f64 {
        let mut s = 0.0;
        let mut at = 0.0;
        let mut bpm = self.start_bpm;
        for m in &self.marks {
            if at >= tick {
                break;
            }
            let t = m.tick as f64;
            let to = t.min(tick);
            if to > at {
                s += segment(at, to, t, bpm, m);
            }
            at = at.max(t.min(tick));
            if t <= tick {
                bpm = m.bpm;
            }
        }
        if tick > at {
            s += (tick - at) / PPQ as f64 * 60.0 / bpm;
        }
        s
    }

    /// the tick at `secs` seconds from tick 0 (bisection: the map is monotonic)
    pub fn tick_at(&self, secs: f64) -> f64 {
        let mut lo = 0.0;
        let mut hi = PPQ as f64;
        while self.seconds(hi) < secs && hi < 1.0e12 {
            hi *= 2.0;
        }
        for _ in 0..64 {
            let mid = 0.5 * (lo + hi);
            if self.seconds(mid) < secs {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }
}

/// the seconds of `[a, b)` inside the segment that ends at marker `m` (at tick
/// `end`), from tempo `bpm`
fn segment(a: f64, b: f64, end: f64, bpm: f64, m: &Mark) -> f64 {
    if !m.glide {
        return (b - a) / PPQ as f64 * 60.0 / bpm;
    }
    // a straight ramp in BPM over the segment: ∫ dt / bpm(t), bpm linear in ticks
    let len = (end - a).max(1.0);
    let (b0, b1) = (bpm, m.bpm);
    let f = (b - a) / len;
    let bb = b0 + (b1 - b0) * f;
    let sec = |ticks: f64| ticks / PPQ as f64 * 60.0;
    if (b1 - b0).abs() < 1.0e-9 {
        return sec(b - a) / b0;
    }
    sec(len) / (b1 - b0) * (bb / b0).ln()
}

/// Whether something other than the tempo markers moves the tempo (a tempo
/// automation clip of its own, pattern Tempo events): Smart Tempo then writes
/// nothing (the preview says so).
pub fn blocked_by(song: &Song) -> bool {
    if tempomap::has_tempo_events(song) {
        return true;
    }
    let markers = tempo_markers::automation_index(song);
    for c in song.playlist.as_slice() {
        if c.kind == ClipKind::Automation
            && c.automation >= 0
            && (c.automation as usize) < song.automations.len()
            && c.automation != markers
            && song.automations[c.automation as usize].target.kind == AutomationTargetKind::Tempo
        {
            return true;
        }
    }
    false
}

// --- the plan: what "follow this clip" writes --------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub ok: bool,
    pub clip_start: i64,
    pub clip_length: i64, // the clip's new place (moved by at most half a bar) and length
    pub first_bar: i64,  // the bar line the first downbeat lands on
    pub marks: Vec<Mark>, // one per bar (the last tempo then holds)
    pub raw_bpm: Vec<f64>, // the bars' tempos before smoothing (the preview's graph)
    pub max_error_ms: f64, // the farthest a bar line ends from its downbeat (0 without smoothing)
    pub unwarp: bool,    // the clip's channel was stretched to the tempo: it plays unstretched
}

/// The seconds the clip's offset skips in its file (the scheduler's rule:
/// offset ticks at the project tempo).
pub fn offset_seconds(song: &Song, clip: &Clip) -> f64 {
    (clip.offset as f64 + clip.offset_fraction as f64) * 60.0 / (song.bpm.max(1.0) * PPQ as f64)
}

/// Weighted moving average of the bar tempos over `radius` bars on each side
/// (triangular weights).
pub fn smoothed(bpm: &[f64], radius: i32) -> Vec<f64> {
    if radius <= 0 {
        return bpm.to_vec();
    }
    let mut out = vec![0.0; bpm.len()];
    for i in 0..bpm.len() {
        let mut sum = 0.0;
        let mut w = 0.0;
        let lo = i.saturating_sub(radius as usize);
        let hi = (i + radius as usize).min(bpm.len() - 1);
        for j in lo..=hi {
            let k = (radius + 1 - (i as i32 - j as i32).abs()) as f64;
            sum += k * bpm[j];
            w += k;
        }
        out[i] = sum / w;
    }
    out
}

/// What following clip `clip_index` writes: `bars` = the downbeats in seconds of
/// the clip's FILE (`Analysis::bars`), `file_seconds` = the file's length;
/// `smooth` 0..1 (0: every bar line on its downbeat; 1: tempos averaged over
/// four bars each side).
pub fn plan(song: &Song, clip_index: i32, bars: &[f64], file_seconds: f64, smooth: f64) -> Plan {
    let mut p = Plan::default();
    if clip_index < 0 || clip_index as usize >= song.playlist.len() || bars.len() < 2 || blocked_by(song) {
        return p;
    }
    let clip = &song.playlist[clip_index as usize];
    if clip.kind != ClipKind::Audio || clip.channel < 0 || clip.channel as usize >= song.channels.len() {
        return p;
    }
    p.unwarp = song.channels[clip.channel as usize].sampler.stretch_beats > 0.0
        || (clip.stretch - 1.0).abs() > 1.0e-9;
    let map = Map::of(song);
    let off = offset_seconds(song, clip);
    // the downbeats after the clip's start, in seconds from it
    let rel: Vec<f64> = bars.iter().copied().filter(|&b| b - off >= 0.0).map(|b| b - off).collect();
    if rel.len() < 2 {
        return p;
    }
    let clip_seconds = map.seconds(clip.start as f64);
    let d0 = clip_seconds + rel[0]; // where the first downbeat sounds now
    // the bar line nearest to it (the clip moves by at most half a bar; never before the song's start)
    let mut best = -1i64;
    let mut best_d = 1.0e300;
    let mut t = song.bar_at((clip.start - 1).max(0)).tick;
    loop {
        let ts = map.seconds(t as f64);
        if ts - rel[0] >= 0.0 && (ts - d0).abs() < best_d {
            best_d = (ts - d0).abs();
            best = t;
        }
        if ts > d0 + 1.0e-9 && best >= 0 {
            break;
        }
        let len = song.bar_at(t).length.max(1);
        t += len;
        if t > clip.start + 64 * PPQ * 16 {
            break;
        }
    }
    if best < 0 {
        return p;
    }
    p.first_bar = best;
    p.clip_start = (map.tick_at(map.seconds(best as f64) - rel[0]).round() as i64).max(0);

    // a tempo per bar: the bar's quarter notes over the time between its downbeat and the next one
    let mut bar_ticks = vec![best];
    let mut quarters;
    for k in 0..rel.len() - 1 {
        let len = song.bar_at(*bar_ticks.last().unwrap()).length.max(1);
        quarters = len as f64 / PPQ as f64;
        p.raw_bpm.push(
            (60.0 * quarters / (rel[k + 1] - rel[k]).max(1.0e-6))
                .clamp(tempo_markers::MIN_TEMPO_BPM, tempo_markers::MAX_TEMPO_BPM),
        );
        bar_ticks.push(*bar_ticks.last().unwrap() + len);
    }
    let bpm = smoothed(&p.raw_bpm, (smooth.clamp(0.0, 1.0) * 4.0).round() as i32);
    for (k, &t) in bpm.iter().enumerate() {
        p.marks.push(Mark { tick: bar_ticks[k], bpm: t, glide: false });
    }

    // the new map: the markers before the first bar line stay, the rest are replaced
    let mut next = Map { start_bpm: map.start_bpm, marks: Vec::new() };
    for m in &map.marks {
        if m.tick < best {
            next.marks.push(*m);
        }
    }
    next.marks.extend(p.marks.iter().copied());
    // how far the bar lines end from their downbeats (smoothing)
    let start = next.seconds(p.clip_start as f64);
    for k in 0..bar_ticks.len().min(rel.len()) {
        p.max_error_ms =
            p.max_error_ms.max(1000.0 * (next.seconds(bar_ticks[k] as f64) - start - rel[k]).abs());
    }
    // the clip lasts what it played before (unwarped: no longer than its file from the offset)
    let mut played_seconds = map.seconds(clip.end() as f64) - clip_seconds;
    if p.unwarp || file_seconds > 0.0 {
        played_seconds = played_seconds.min((file_seconds - off).max(0.0));
    }
    if p.unwarp {
        played_seconds = (file_seconds - off).max(0.0);
    }
    p.clip_length = (next.tick_at(start + played_seconds).round() as i64 - p.clip_start).max(1);
    p.ok = !p.marks.is_empty();
    p
}

/// Writes the plan (inside `AudioEngine::edit_song`: one undo step): the tempo
/// markers from its first bar line on are replaced by its own, the clip takes
/// its place and length and plays unwarped. False when the song changed under
/// the plan.
pub fn apply(song: &mut Song, clip_index: i32, p: &Plan) -> bool {
    if !p.ok || clip_index < 0 || clip_index as usize >= song.playlist.len() || song.playlist[clip_index as usize].kind != ClipKind::Audio {
        return false;
    }
    // the old markers from the first bar line on go (the last one would take the
    // automation with it: those go after)
    let mut i = tempo_markers::list(song).len() as i32 - 1;
    while i >= 0 {
        if tempo_markers::list(song)[i as usize].tick >= p.first_bar {
            tempo_markers::remove(song, i);
        }
        i -= 1;
    }
    for m in &p.marks {
        tempo_markers::add(song, m.tick, m.bpm, false);
    }
    let clip = &mut song.playlist[clip_index as usize];
    clip.start = p.clip_start;
    clip.length = p.clip_length;
    clip.stretch = 1.0;
    if p.unwarp && clip.channel >= 0 && (clip.channel as usize) < song.channels.len() {
        let s = &mut song.channels[clip.channel as usize].sampler;
        s.stretch_beats = 0.0;
        s.warp.clear();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{Automation, AutomationPoint, AutomationTarget};
    use lynx_core::song::channel::ChannelDef;

    const BAR: i64 = 4 * PPQ;

    // tests/ChordLane190pfTests.inc: Smart Tempo's test recording: clicks on beats
    // that speed up from `from` to `to` BPM over `bars` bars, a louder click on each
    // downbeat, after 0.3 s of silence; mono 44.1 kHz. `downbeats` gets the true
    // downbeats (seconds).
    fn accelerando(rate: f64, downbeats: &mut Vec<f64>, from: f64, to: f64, bars: i32) -> Vec<f32> {
        let beats = bars * 4 + 1;
        let mut at = Vec::new();
        let mut t = 0.3;
        for n in 0..beats {
            at.push(t);
            let bpm = from + (to - from) * n as f64 / (beats - 1) as f64;
            t += 60.0 / bpm;
        }
        let mut out = vec![0.0f32; ((t + 1.0) * rate) as usize];
        let mut noise: u32 = 12345;
        for n in 0..beats {
            let down = n % 4 == 0;
            if down {
                downbeats.push(at[n as usize]);
            }
            let start = (at[n as usize] * rate).round() as usize;
            let count = (0.04 * rate) as usize;
            for i in 0..count {
                if start + i >= out.len() {
                    break;
                }
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let env = (-(i as f64) / (0.008 * rate)).exp();
                let tone = (2.0 * std::f64::consts::PI * (if down { 1500.0 } else { 1000.0 }) * i as f64 / rate).sin();
                let hiss = ((noise >> 8) as f64 / 8388608.0 - 1.0) * 0.3;
                out[start + i] += ((if down { 0.9 } else { 0.5 }) * env * (tone + hiss)) as f32;
            }
        }
        out
    }

    // tests/ChordLane190pfTests.inc: smarttempo190pf_accelerando_bars_and_plan
    #[test]
    fn accelerando_bars_and_plan() {
        let rate = 44100.0;
        let mut truth = Vec::new();
        let audio = accelerando(rate, &mut truth, 100.0, 120.0, 16);
        let o = Options { beats_per_bar: 4, ..Default::default() };
        let a = analyse(&audio, audio.len(), rate, &o);
        assert!(a.ok() && a.bars.len() == truth.len());
        let mut worst = 0.0f64;
        for k in 0..a.bars.len().min(truth.len()) {
            worst = worst.max((a.bars[k] - truth[k]).abs());
        }
        assert!(worst < 0.010, "worst bar error {worst}");

        // the song: 110 BPM, the recording's clip at bar 3 (offset 0) on an audio channel
        let mut song = Song::default();
        song.bpm = 110.0;
        song.channels.push(ChannelDef::default());
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.start = 2 * BAR;
        let seconds = audio.len() as f64 / rate;
        clip.length = (seconds * 110.0 / 60.0 * PPQ as f64).round() as i64;
        song.playlist.push(clip);
        let sampler_before = song.channels[0].sampler.clone();

        let p = plan(&song, 0, &a.bars, seconds, 0.0);
        assert!(p.ok && p.marks.len() == a.bars.len() - 1 && p.first_bar == 2 * BAR);
        assert!(p.max_error_ms < 0.5, "error {} ms", p.max_error_ms);
        // the bar tempos: within 0.5 BPM of the true tempo of each bar
        let mut worst_bpm = 0.0f64;
        for k in 0..truth.len().saturating_sub(1).min(p.raw_bpm.len()) {
            worst_bpm = worst_bpm.max((p.raw_bpm[k] - 240.0 / (truth[k + 1] - truth[k])).abs());
        }
        assert!(worst_bpm < 0.5, "worst bpm {worst_bpm}");
        assert!(p.raw_bpm[0] > 99.0 && p.raw_bpm[0] < 103.0 && *p.raw_bpm.last().unwrap() > 117.0 && *p.raw_bpm.last().unwrap() < 121.0);

        let mut after = song.clone();
        assert!(apply(&mut after, 0, &p));
        // the clip moved back by its 0.3 s lead-in so its first downbeat sits on bar 3
        let map = Map::of(&after);
        let clip_at = map.seconds(after.playlist[0].start as f64);
        assert!(after.playlist[0].start < 2 * BAR && (map.seconds((2 * BAR) as f64) - clip_at - truth[0]).abs() < 0.001);
        // every bar line within 10 ms of its downbeat
        let mut worst_line = 0.0f64;
        for k in 0..truth.len() {
            worst_line = worst_line.max((map.seconds((2 * BAR + k as i64 * BAR) as f64) - clip_at - truth[k]).abs());
        }
        assert!(worst_line < 0.010, "worst line {worst_line}");
        assert_eq!(tempo_markers::list(&after).len(), p.marks.len());
        assert!(!tempo_markers::list(&after)[0].glide);
        // the clip's audio plays as before (file start, pitch, stretch; no warp), to its end
        assert_eq!(after.playlist[0].stretch, 1.0);
        assert_eq!(after.channels[0].sampler.stretch_beats, 0.0);
        assert_eq!(after.channels[0].sampler, sampler_before);
        assert!((map.seconds(after.playlist[0].end() as f64) - clip_at - seconds).abs() < 0.01);

        // smoothing averages the tempos: the bar lines drift, the preview says how far
        let smooth = plan(&song, 0, &a.bars, seconds, 1.0);
        assert!(smooth.ok && smooth.max_error_ms > 0.5 && smooth.marks.len() == p.marks.len());

        // another tempo automation moves the tempo: nothing is written
        let mut blocked = song.clone();
        let mut t = Automation::default();
        t.target = AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 };
        t.points.push(AutomationPoint { tick: 0, value: 0.2, tension: 0.0, mode: 0 });
        blocked.automations.push(t);
        let mut tc = Clip::default();
        tc.kind = ClipKind::Automation;
        tc.automation = 0;
        tc.track = 3;
        tc.length = BAR;
        blocked.playlist.push(tc);
        assert!(blocked_by(&blocked) && !plan(&blocked, 0, &a.bars, seconds, 0.0).ok);
    }

    // tests/ChordLane190pfTests.inc: smarttempo190pf_half_double_shift_and_map
    #[test]
    fn half_double_shift_and_map() {
        let rate = 44100.0;
        let mut truth = Vec::new();
        let audio = accelerando(rate, &mut truth, 110.0, 110.0, 8);
        let o = Options::default();
        let plain = analyse(&audio, audio.len(), rate, &o);
        assert_eq!(plain.bars.len(), 9);
        let shifted = analyse(&audio, audio.len(), rate, &Options { downbeat_shift: 1, ..o });
        assert_eq!(shifted.bars.len(), 8);
        assert!((shifted.bars[0] - plain.beats[1]).abs() < 1.0e-9);
        let twice = analyse(&audio, audio.len(), rate, &Options { tempo_factor: 2.0, ..o });
        assert_eq!(twice.beats.len(), 2 * plain.beats.len() - 1);
        assert_eq!(twice.bars.len(), 17);

        // the marker map: hold and glide segments, and its inverse
        let m = Map {
            start_bpm: 120.0,
            marks: vec![Mark { tick: BAR, bpm: 60.0, glide: false }, Mark { tick: 2 * BAR, bpm: 120.0, glide: true }],
        };
        assert!((m.seconds(BAR as f64) - 2.0).abs() < 1.0e-9);
        // (half the ramp: 60 -> 90)
        assert!((m.seconds(1.5 * BAR as f64) - (2.0 + 4.0 * 1.5f64.ln())).abs() < 1.0e-6);
        // (ramp 60 -> 120)
        assert!((m.seconds((2 * BAR) as f64) - (2.0 + 4.0 * 60.0 / 60.0 * 2.0f64.ln())).abs() < 1.0e-6);
        assert!((m.tick_at(m.seconds(12345.0)) - 12345.0).abs() < 0.01);
    }

    // SmartTempo.h edges: the map's hold / equal-tempo glide / beyond-the-last-marker
    // segments and its inverse, the smoothing's triangular weights at the borders,
    // the offset's scheduler rule and the analysis' refusals.
    #[test]
    fn map_smoothing_offset_and_analysis_edges() {
        // no markers: the start tempo rules the whole map, and tick_at is its inverse
        let empty = Map::default();
        assert_eq!(empty.start_bpm, 120.0);
        assert!((empty.seconds(BAR as f64) - 2.0).abs() < 1.0e-12);
        assert_eq!(empty.seconds(0.0), 0.0);
        assert!(empty.tick_at(0.0).abs() < 1.0e-6);
        assert!((empty.tick_at(2.0) - BAR as f64).abs() < 1.0e-6);

        // a hold marker, a glide whose two tempos are equal (a hold), then past the last one
        let m = Map {
            start_bpm: 120.0,
            marks: vec![
                Mark { tick: BAR, bpm: 60.0, glide: false },
                Mark { tick: 2 * BAR, bpm: 120.0, glide: true },
            ],
        };
        assert!((m.seconds(0.5 * BAR as f64) - 1.0).abs() < 1.0e-12); // 120 BPM: half a bar = 2 s / 2
        assert!((m.seconds(BAR as f64) - 2.0).abs() < 1.0e-12); // the hold starts at the marker
        assert!((m.seconds((3 * BAR) as f64) - (4.0 + 4.0 * 2.0f64.ln())).abs() < 1.0e-12); // the ramp, then 120
        let flat = Map {
            start_bpm: 90.0,
            marks: vec![Mark { tick: BAR, bpm: 90.0, glide: true }],
        };
        assert!((flat.seconds((2 * BAR) as f64) - 16.0 / 3.0).abs() < 1.0e-12); // b1 == b0: held
        for tick in [1i64, 480, BAR, 1500, 3 * BAR] {
            assert!((m.tick_at(m.seconds(tick as f64)) - tick as f64).abs() < 0.01, "{tick}");
        }

        // smoothing: triangular weights, clamped at the ends
        assert_eq!(smoothed(&[10.0, 20.0, 30.0], 0), vec![10.0, 20.0, 30.0]);
        assert_eq!(smoothed(&[10.0, 20.0, 30.0], -1), vec![10.0, 20.0, 30.0]);
        let s = smoothed(&[10.0, 20.0, 30.0], 1);
        assert!((s[0] - 40.0 / 3.0).abs() < 1.0e-12 && (s[1] - 20.0).abs() < 1.0e-12 && (s[2] - 80.0 / 3.0).abs() < 1.0e-12);

        // the offset skips offset ticks at the project tempo (1 BPM floors at 1)
        let mut song = Song::default();
        song.bpm = 120.0;
        let mut clip = Clip::default();
        clip.offset = PPQ;
        clip.offset_fraction = 0.5;
        assert!((offset_seconds(&song, &clip) - (PPQ as f64 + 0.5) * 0.5 / PPQ as f64).abs() < 1.0e-12);
        song.bpm = 0.0;
        assert!((offset_seconds(&song, &clip) - (PPQ as f64 + 0.5) * 60.0 / PPQ as f64).abs() < 1.0e-12);

        // the analysis refuses empty / too short / no-rate audio and needs two bars to be ok
        let o = Options::default();
        assert!(!analyse(&[], 0, 44100.0, &o).ok());
        assert!(!analyse(&[0.0; 8], 8, 44100.0, &o).ok());
        assert!(!analyse(&[0.0; 64], 64, 0.0, &o).ok());
        let mut a = Analysis { beats: vec![0.0], bars: vec![0.0], bpm: 120.0 };
        assert!(!a.ok());
        a.bars.push(1.0);
        assert!(a.ok());
    }

    // SmartTempo.h plan / apply guards: a bad clip, fewer than two downbeats, a non-audio
    // clip or a missing channel plans nothing; apply writes only an ok plan onto an audio
    // clip, takes the clip's place and unwraps a stretched one.
    #[test]
    fn plan_and_apply_refuse_what_they_cannot_write() {
        let bars = [0.0, 1.0, 2.0];
        let mut song = Song::default();
        song.bpm = 120.0;
        assert!(!plan(&song, 0, &bars, 4.0, 0.0).ok); // no clip 0
        assert!(!plan(&song, -1, &bars, 4.0, 0.0).ok);

        song.channels.push(ChannelDef::default());
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.length = 2 * BAR;
        song.playlist.push(clip);
        assert!(!plan(&song, 0, &[1.0], 4.0, 0.0).ok); // fewer than two downbeats
        let mut late = song.clone();
        late.playlist[0].offset = 10 * BAR; // the downbeats all precede the clip's offset
        assert!(!plan(&late, 0, &bars, 4.0, 0.0).ok);
        assert!(!plan(&song, 1, &bars, 4.0, 0.0).ok); // no clip 1

        let mut bad_channel = song.clone();
        bad_channel.playlist[0].channel = 9;
        assert!(!plan(&bad_channel, 0, &bars, 4.0, 0.0).ok);

        let mut not_audio = song.clone();
        not_audio.playlist[0].kind = ClipKind::Automation;
        assert!(!plan(&not_audio, 0, &bars, 4.0, 0.0).ok);

        // a stretched clip plans as unwarped and apply resets its stretch and warp
        let mut stretched = song.clone();
        stretched.playlist[0].stretch = 1.5;
        stretched.channels[0].sampler.stretch_beats = 4.0;
        let p = plan(&stretched, 0, &bars, 4.0, 0.0);
        assert!(p.ok && p.unwarp);
        assert!(apply(&mut stretched, 0, &p));
        assert_eq!(stretched.playlist[0].stretch, 1.0);
        assert_eq!(stretched.channels[0].sampler.stretch_beats, 0.0);

        // apply refuses a bad plan and a bad clip
        assert!(!apply(&mut song, 0, &Plan::default()));
        assert!(!apply(&mut song, -1, &p));
        assert!(!apply(&mut song, 1, &p));
        let mut not_audio = song.clone();
        not_audio.playlist[0].kind = ClipKind::Automation;
        assert!(!apply(&mut not_audio, 0, &p));
    }
}
