//! LYNX Video Player: FL's saved state, the clock that turns the song position into the video's
//! time, ffmpeg's report, and the instrument that plays the video's sound track.
//! Port of `src/core/VideoPlayer.h` / `.cpp`. Decoding is behind [`AudioProvider`].

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use lynx_core::song::{
    automation::{Automation, AutomationTargetKind},
    clip::{Clip, ClipKind},
    project::PlayMode,
    song::Song,
    ChannelDef,
};

use crate::tempo_map::TempoMap;

pub const UNITS_PER_SECOND: i64 = 10_000_000; // FL's times (100 ns)

// FL's time display modes (the menu's tags).
pub mod time_display {
    pub const HMS: i32 = 0;
    pub const SMPTE23976: i32 = 1;
    pub const SMPTE24: i32 = 2;
    pub const SMPTE25: i32 = 3;
    pub const SMPTE2997DROP: i32 = 4;
    pub const SMPTE30: i32 = 5;
    pub const SMPTEAUTO: i32 = 6;
    pub const SMPTE2997: i32 = 7;
    pub const SMPTE48: i32 = 8;
    pub const SMPTE50: i32 = 9;
    pub const SMPTE5994DROP: i32 = 10;
    pub const SMPTE5994: i32 = 11;
    pub const SMPTE60: i32 = 12;
    pub const SMPTE72: i32 = 13;
    pub const SMPTE120: i32 = 14;
}

pub const TIME_DISPLAY_COUNT: i32 = 15;

// English (the UI translates "Hours:Minutes:Seconds:Ms").
pub fn time_display_name(mode: i32) -> &'static str {
    use time_display::*;
    match mode {
        SMPTE23976 => "SMPTE (23.976 fps NONDROP)",
        SMPTE24 => "SMPTE (24 fps NONDROP)",
        SMPTE25 => "SMPTE (25 fps NONDROP)",
        SMPTE2997DROP => "SMPTE (29.97 fps DROP)",
        SMPTE30 => "SMPTE (30 fps NONDROP)",
        SMPTEAUTO => "SMPTE (Auto)",
        SMPTE2997 => "SMPTE (29.97 fps NONDROP)",
        SMPTE48 => "SMPTE (48fps NONDROP)", // (FL's captions: no space before fps for 48 and 50)
        SMPTE50 => "SMPTE (50fps NONDROP)",
        SMPTE5994DROP => "SMPTE (59.94 fps DROP)",
        SMPTE5994 => "SMPTE (59.94 fps NONDROP)",
        SMPTE60 => "SMPTE (60 fps NONDROP)",
        SMPTE72 => "SMPTE (72 fps NONDROP)",
        SMPTE120 => "SMPTE (120 fps NONDROP)",
        _ => "Hours:Minutes:Seconds:Ms",
    }
}

// Frames per second of a SMPTE mode (0 for H:M:S:Ms; the video's own rate for Auto).
pub fn time_display_fps(mode: i32, video_fps: f64) -> f64 {
    use time_display::*;
    match mode {
        SMPTE23976 => 23.976,
        SMPTE24 => 24.0,
        SMPTE25 => 25.0,
        SMPTE2997DROP | SMPTE2997 => 29.97,
        SMPTE30 => 30.0,
        SMPTEAUTO => {
            if video_fps > 0.0 {
                video_fps
            } else {
                0.0
            }
        }
        SMPTE48 => 48.0,
        SMPTE50 => 50.0,
        SMPTE5994DROP | SMPTE5994 => 59.94,
        SMPTE60 => 60.0,
        SMPTE72 => 72.0,
        SMPTE120 => 120.0,
        _ => 0.0,
    }
}

pub fn time_display_drops(mode: i32) -> bool {
    mode == time_display::SMPTE2997DROP || mode == time_display::SMPTE5994DROP
}

// FL's "0:00:00:000" (H:MM:SS:mmm) or "H:MM:SS:FF" (SMPTE; ";" before the frames when dropping).
pub fn format_time(seconds: f64, mode: i32, video_fps: f64) -> String {
    let negative = seconds < 0.0;
    let t = seconds.abs();
    let fps = time_display_fps(mode, video_fps);
    let nominal = fps.round() as i64;
    let sign = if negative { "-" } else { "" };
    // A rate under half a frame per second rounds to no frames: show milliseconds instead of
    // dividing by zero (the C++ divides).
    if fps <= 0.0 || nominal < 1 {
        // FL: whole milliseconds of the 100 ns time
        let ms = (t * 1000.0 + 1e-6).floor() as i64;
        return format!(
            "{}{}:{:02}:{:02}:{:03}",
            sign,
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        );
    }
    let drops = time_display_drops(mode);
    let mut frame = (t * fps + 1e-6).floor() as i64;
    if drops {
        // drop-frame: frame numbers 0 and 1 (2 and 3 at 59.94) are skipped every minute except every tenth
        let dropped = if nominal == 60 { 4 } else { 2 };
        let per_ten = nominal * 600 - dropped * 9;
        let per_minute = nominal * 60 - dropped;
        let tens = frame / per_ten;
        let rest = frame % per_ten;
        frame += dropped * 9 * tens;
        if rest > dropped {
            frame += dropped * ((rest - dropped) / per_minute);
        }
    }
    let ff = frame % nominal;
    let total = frame / nominal;
    format!(
        "{}{}:{:02}:{:02}{}{:02}",
        sign,
        total / 3600,
        total / 60 % 60,
        total % 60,
        if drops { ';' } else { ':' },
        ff
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub path: String, // the video (UTF-8)
    pub looping: bool,
    pub keep_aspect: bool,
    pub transport: i32, // FL's own player when not slaved: 0 stopped, 1 playing, 2 playing start…end, 3 paused
    pub enable_audio: bool,
    pub ignore_tempo: bool,
    pub slave: bool, // Slave playback to host: the song position drives the video
    pub dock: bool,  // Dock control panel
    pub time_display: i32,
    pub volume: i32, // 0…127
    pub mute: bool,
    pub play: bool, // the Play parameter (when not slaved)
    pub width: i32,
    pub height: i32,        // FL's video window size (kept for FL)
    pub start: i64,
    pub end: i64,          // 100 ns; end 0 = the video's end
    pub delay: i64,        // LYNX: the song time where the video starts (100 ns)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            path: String::new(),
            looping: false,
            keep_aspect: true,
            transport: 0,
            enable_audio: true,
            ignore_tempo: false,
            slave: true,
            dock: false,
            time_display: time_display::HMS,
            volume: 100,
            mute: false,
            play: false,
            width: 375,
            height: 0,
            start: 0,
            end: 0,
            delay: 0,
        }
    }
}

const LYNX_TAG: [u8; 8] = [b'L', b'Y', b'N', b'X', b'v', b'p', b'1', 0];

// UTF-16 → UTF-8 (the path), keeping surrogate pairs like the C++ port.
fn utf8(w: &[u16]) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < w.len() {
        let mut c = w[i] as u32;
        if (0xd800..0xdc00).contains(&c)
            && i + 1 < w.len()
            && (0xdc00..0xe000).contains(&(w[i + 1] as u32))
        {
            c = 0x10000 + ((c - 0xd800) << 10) + (w[i + 1] as u32 - 0xdc00);
            i += 1;
        }
        i += 1;
        if c < 0x80 {
            out.push(c as u8);
        } else if c < 0x800 {
            out.push((0xc0 | (c >> 6)) as u8);
            out.push((0x80 | (c & 0x3f)) as u8);
        } else if c < 0x10000 {
            out.push((0xe0 | (c >> 12)) as u8);
            out.push((0x80 | ((c >> 6) & 0x3f)) as u8);
            out.push((0x80 | (c & 0x3f)) as u8);
        } else {
            out.push((0xf0 | (c >> 18)) as u8);
            out.push((0x80 | ((c >> 12) & 0x3f)) as u8);
            out.push((0x80 | ((c >> 6) & 0x3f)) as u8);
            out.push((0x80 | (c & 0x3f)) as u8);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// UTF-8 → UTF-16 (the path).
fn utf16(s: &str) -> Vec<u16> {
    let b = s.as_bytes();
    let mut w = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c0 = b[i];
        let mut c = c0 as u32;
        let more;
        if c0 >= 0xf0 {
            c = (c0 & 0x07) as u32;
            more = 3;
        } else if c0 >= 0xe0 {
            c = (c0 & 0x0f) as u32;
            more = 2;
        } else if c0 >= 0xc0 {
            c = (c0 & 0x1f) as u32;
            more = 1;
        } else {
            more = 0;
        }
        i += 1;
        for _ in 0..more {
            if i >= b.len() {
                break;
            }
            c = (c << 6) | (b[i] & 0x3f) as u32;
            i += 1;
        }
        if c >= 0x10000 {
            c -= 0x10000;
            w.push((0xd800 + (c >> 10)) as u16);
            w.push((0xdc00 + (c & 0x3ff)) as u16);
        } else {
            w.push(c as u16);
        }
    }
    w
}

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, p: 0, ok: true }
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut v = [0u8; N];
        if self.p + N > self.b.len() {
            self.ok = false;
            return v;
        }
        v.copy_from_slice(&self.b[self.p..self.p + N]);
        self.p += N;
        v
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.take())
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
}

// FL's version-3 state + LYNX's tail.
pub fn write(s: &Settings) -> Vec<u8> {
    let mut out = Vec::new();
    put_i32(&mut out, 3);
    let mut flags = 0u32;
    if s.looping {
        flags |= 1;
    }
    if s.keep_aspect {
        flags |= 2;
    }
    flags |= ((s.transport.clamp(0, 3) & 3) as u32) << 2;
    if s.enable_audio {
        flags |= 0x10;
    }
    if s.ignore_tempo {
        flags |= 0x40;
    }
    if s.slave {
        flags |= 0x80;
    }
    if s.dock {
        flags |= 0x100;
    }
    put_u32(&mut out, flags);
    put_i32(&mut out, s.time_display.clamp(0, TIME_DISPLAY_COUNT - 1));
    put_i32(&mut out, 3);
    put_i32(&mut out, s.volume.clamp(0, 127));
    put_i32(&mut out, if s.mute { 1 } else { 0 });
    put_i32(&mut out, if s.play { 1 } else { 0 });
    let w = utf16(&s.path);
    if w.len() < 0xff {
        out.push(w.len() as u8);
    } else {
        out.push(0xff);
        put_u32(&mut out, w.len() as u32);
    }
    for c in w {
        put_u16(&mut out, c);
    }
    put_i32(&mut out, s.width);
    put_i32(&mut out, s.height);
    if !s.path.is_empty() {
        put_i64(&mut out, s.start);
        put_i64(&mut out, s.end);
    }
    out.extend_from_slice(&LYNX_TAG);
    put_i64(&mut out, s.delay);
    out
}

// None: not a Video Player state.
pub fn read(state: &[u8]) -> Option<Settings> {
    let mut r = Reader::new(state);
    let version = r.i32();
    if !r.ok || !(1..=3).contains(&version) {
        return None;
    }
    let mut s = Settings::default();
    let flags = r.u32();
    if version > 2 {
        s.time_display = r.i32().clamp(0, TIME_DISPLAY_COUNT - 1);
    }
    let mut count = 2;
    if version > 2 {
        count = r.i32();
    }
    if !r.ok || !(0..=16).contains(&count) {
        return None;
    }
    for i in 0..count {
        let v = r.i32();
        if i == 0 {
            s.volume = v.clamp(0, 127);
        }
        if i == 1 {
            s.mute = v != 0;
        }
        if i == 2 {
            s.play = v != 0;
        }
    }
    // the path: version 3 UTF-16 (byte length, 0xFF + int when longer); before, an ANSI string with the same lengths
    let mut length = r.u8() as u32;
    if length == 0xff {
        length = r.u32();
    }
    if !r.ok || length > 32768 {
        return None;
    }
    if version > 2 {
        let mut w = Vec::with_capacity(length as usize);
        for _ in 0..length {
            w.push(r.u16());
        }
        s.path = utf8(&w);
    } else {
        for _ in 0..length {
            s.path.push(r.u8() as char);
        }
    }
    if !r.ok {
        return None;
    }
    if !s.path.is_empty() || version > 1 {
        s.width = r.i32();
        s.height = r.i32();
    }
    if !s.path.is_empty() {
        s.start = r.i64().max(0);
        s.end = r.i64().max(0);
    }
    if !r.ok {
        return None;
    }
    s.looping = (flags & 1) != 0;
    s.keep_aspect = (flags & 2) != 0;
    s.transport = ((flags >> 2) & 3) as i32;
    s.enable_audio = (flags & 0x30) != 0;
    s.ignore_tempo = (flags & 0x40) != 0;
    s.slave = version < 3 || (flags & 0x80) != 0;
    s.dock = (flags & 0x100) != 0;
    if r.p + 16 <= state.len() && state[r.p..r.p + 8] == LYNX_TAG {
        r.p += 8;
        s.delay = r.i64();
    }
    Some(s)
}

pub fn read_or_default(state: &[u8]) -> Settings {
    read(state).unwrap_or_default()
}

// What the video looks like (ffmpeg's report).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub duration: f64, // seconds
    pub fps: f64,
    pub width: i32,
    pub height: i32,
    pub has_video: bool,
    pub has_audio: bool,
}

// C atof: leading whitespace, optional sign, digits with a fraction.
fn atof_prefix(s: &str) -> f64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    s[start..i].trim().parse().unwrap_or(0.0)
}

// C sscanf "%d:%d:%lf".
fn parse_hms(s: &str) -> Option<(i32, i32, f64)> {
    let b = s.as_bytes();
    let mut i = 0;
    let parse_int = |i: &mut usize| -> Option<i32> {
        let mut v = 0i64;
        let mut any = false;
        while *i < b.len() && b[*i].is_ascii_digit() {
            v = v * 10 + (b[*i] - b'0') as i64;
            *i += 1;
            any = true;
        }
        any.then_some(v as i32)
    };
    let h = parse_int(&mut i)?;
    if i >= b.len() || b[i] != b':' {
        return None;
    }
    i += 1;
    let m = parse_int(&mut i)?;
    if i >= b.len() || b[i] != b':' {
        return None;
    }
    i += 1;
    let sec = atof_prefix(&s[i..]);
    Some((h, m, sec))
}

// Parses ffmpeg's "-i" report (stderr): Duration, the first video stream's size and rate, an audio stream.
pub fn parse_ffmpeg_report(report: &str) -> Info {
    let mut info = Info::default();
    if let Some(d) = report.find("Duration: ") {
        if let Some((h, m, sec)) = parse_hms(&report[d + 10..]) {
            info.duration = h as f64 * 3600.0 + m as f64 * 60.0 + sec;
        }
    }
    let mut at = 0;
    while let Some(found) = report[at..].find("Stream #") {
        let start = at + found;
        let line_end = report[start..].find('\n').map(|n| start + n);
        let line = &report[start..line_end.unwrap_or(report.len())];
        at = line_end.unwrap_or(report.len());
        if line.contains("Audio:") {
            info.has_audio = true;
        }
        if !line.contains("Video:") || info.has_video {
            continue;
        }
        if line.contains("attached pic") {
            continue;
        }
        // "…, 1920x1080 [SAR 1:1 DAR 16:9], …, 29.97 fps, …" (the size: the first "<digits>x<digits>")
        let b = line.as_bytes();
        for i in 0..b.len().saturating_sub(2) {
            if !(b'1'..=b'9').contains(&b[i]) || (i > 0 && b[i - 1].is_ascii_alphanumeric()) {
                continue;
            }
            let rest = &line[i..];
            let digits = |s: &str| -> Option<(i32, usize)> {
                let n = s.bytes().take_while(|c| c.is_ascii_digit()).count();
                if n == 0 {
                    None
                } else {
                    Some((s[..n].parse().ok()?, n))
                }
            };
            if let Some((w, nw)) = digits(rest) {
                let after = &rest[nw..];
                if let Some(after_x) = after.strip_prefix('x') {
                    if let Some((h, nh)) = digits(after_x) {
                        if w > 0 && h > 0 && nw + 1 + nh > 2 {
                            info.width = w;
                            info.height = h;
                            break;
                        }
                    }
                }
            }
        }
        for key in [" fps", " tbr"] {
            if let Some(f) = line.find(key) {
                if info.fps <= 0.0 {
                    if let Some(b) = line[..f].rfind(' ') {
                        info.fps = atof_prefix(&line[b + 1..]);
                    }
                }
            }
        }
        info.has_video = info.width > 0;
    }
    info
}

// The video's time at a song position, FL's clock: the song's real time, then the delay, the start
// time, and the end / looping.
pub struct Clock;

impl Clock {
    // video_seconds for a song time (s) given as seconds since the song's start; < 0 before the delay
    pub fn video_time(song_seconds: f64, s: &Settings, duration: f64) -> f64 {
        let delay = s.delay as f64 / UNITS_PER_SECOND as f64;
        let mut t = song_seconds - delay;
        if t < 0.0 {
            return t;
        }
        let start = s.start as f64 / UNITS_PER_SECOND as f64;
        let mut end = if s.end > 0 { s.end as f64 / UNITS_PER_SECOND as f64 } else { duration };
        if duration > 0.0 {
            end = end.min(duration);
        }
        t += start;
        if end > start && t >= end {
            if s.looping {
                t = start + (t - start) % (end - start);
            } else {
                t = end;
            }
        }
        t
    }
}

// The decoded sound track (interleaved stereo int16 at `rate`), shared between the UI and the audio thread.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioTrack {
    pub rate: f64,
    pub samples: Vec<i16>, // L R L R …
}

impl AudioTrack {
    pub fn frames(&self) -> i64 {
        self.samples.len() as i64 / 2
    }
}

// The UI gives the instrument its sound track by path (the video player view decodes it with
// ffmpeg; `wait` while exporting). None: not decoded (yet), no audio, or no ffmpeg.
pub trait AudioProvider: Send + Sync {
    fn provide(&self, path: &str, wait: bool) -> Option<Arc<AudioTrack>>;
}

static PROVIDER: Mutex<Option<Arc<dyn AudioProvider>>> = Mutex::new(None);

pub fn set_audio_provider(provider: Option<Arc<dyn AudioProvider>>) {
    *PROVIDER.lock().unwrap() = provider;
}

fn provide(path: &str, wait: bool) -> Option<Arc<AudioTrack>> {
    let p = PROVIDER.lock().unwrap().clone();
    p.and_then(|p| p.provide(path, wait))
}

// The published tempo map: the audio thread reads `current`; replaced maps stay alive while readers
// hold them (Arc).
struct TempoSlot {
    bpm: f64,
    mode: PlayMode,
    tempos: Vec<Automation>,
    tempo_clips: Vec<Clip>,
}

impl Default for TempoSlot {
    fn default() -> Self {
        Self { bpm: -1.0, mode: PlayMode::Pattern, tempos: Vec::new(), tempo_clips: Vec::new() }
    }
}

static TEMPO_SLOT: OnceLock<Mutex<TempoSlot>> = OnceLock::new();
static TEMPO_CURRENT: OnceLock<Mutex<Option<Arc<TempoMap>>>> = OnceLock::new();

fn tempo_slot() -> &'static Mutex<TempoSlot> {
    TEMPO_SLOT.get_or_init(|| Mutex::new(TempoSlot::default()))
}
fn tempo_current() -> &'static Mutex<Option<Arc<TempoMap>>> {
    TEMPO_CURRENT.get_or_init(|| Mutex::new(None))
}

// The song's tempo map for the instruments' clock (UI thread, at every song publish; cheap when the
// tempo did not change). Without tempo automation the instruments use the song's tempo.
pub fn publish_tempo(song: &Song) {
    let mut tempos = Vec::new();
    let mut clips = Vec::new();
    for i in 0..song.automations.size() {
        if song.automations[i].target.kind == AutomationTargetKind::Tempo {
            tempos.push(song.automations[i].clone());
            for c in song.playlist.iter() {
                if c.kind == ClipKind::Automation && c.automation == i as i32 {
                    clips.push(c.clone());
                }
            }
        }
    }
    let mut slot = tempo_slot().lock().unwrap();
    if slot.bpm == song.bpm && slot.mode == song.mode && slot.tempos == tempos && slot.tempo_clips == clips {
        return;
    }
    slot.bpm = song.bpm;
    slot.mode = song.mode;
    slot.tempos = tempos;
    slot.tempo_clips = clips;
    let fresh = if !slot.tempos.is_empty() && song.mode == PlayMode::Song {
        let mut end = 0;
        for c in song.playlist.iter() {
            end = end.max(c.end());
        }
        Some(Arc::new(TempoMap::new(song, song.seconds_for_ticks(end) + 600.0)))
    } else {
        None
    };
    *tempo_current().lock().unwrap() = fresh;
}

// The player's own transport (not slaved): play from `seconds`, pause, stop (UI thread).
pub trait Player {
    // the video's time the audio thread is at (seconds; < 0 before the delay) and whether it moves
    fn current_time(&self) -> f64;
    fn running(&self) -> bool;
    fn own_play(&self, seconds: f64);
    fn own_pause(&self);
    fn own_stop(&self);
}

// An f64 atomic (there is no std::sync::atomic::AtomicF64).
#[derive(Default)]
struct AtomicF64(AtomicU64);

impl AtomicF64 {
    fn new(v: f64) -> Self {
        Self(AtomicU64::new(v.to_bits()))
    }
    fn load(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn store(&self, v: f64) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

#[derive(Default)]
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

// Audio-thread mutable state.
#[derive(Default)]
struct AudioState {
    last_ticks: f64,
    last_tps: f64,
    song_seconds: f64,
    own_seconds: f64,
    last_block: i32,
}

// The instrument: no notes; plays the sound track at the video's time while the song plays (or while
// its own transport plays when not slaved). Its clock is published for the video window.
pub struct VideoInstrument {
    rate: f64,
    song_bpm: AtomicF64,
    looping: AtomicBool,
    enable_audio: AtomicBool,
    ignore_tempo: AtomicBool,
    slave: AtomicBool,
    gain: AtomicF32,
    delay: AtomicF64,
    start: AtomicF64,
    end: AtomicF64,
    audio: Mutex<Option<Arc<AudioTrack>>>,
    track: Option<Arc<AudioTrack>>,
    path: String,
    offline_rendering: bool,
    state: Mutex<AudioState>,
    song_running: AtomicBool,
    own_running: AtomicBool,
    own_request: AtomicBool,
    is_running: AtomicBool,
    own_target: AtomicF64,
    now: AtomicF64,
    wheel: AtomicF32,
    identity: lynx_instruments::NoteIdentity,
}

impl Default for VideoInstrument {
    fn default() -> Self {
        Self {
            rate: 44100.0,
            song_bpm: AtomicF64::new(130.0),
            looping: AtomicBool::new(false),
            enable_audio: AtomicBool::new(true),
            ignore_tempo: AtomicBool::new(false),
            slave: AtomicBool::new(true),
            gain: AtomicF32::new(1.0),
            delay: AtomicF64::new(0.0),
            start: AtomicF64::new(0.0),
            end: AtomicF64::new(0.0),
            audio: Mutex::new(None),
            track: None,
            path: String::new(),
            offline_rendering: false,
            state: Mutex::new(AudioState { last_ticks: -1.0, ..Default::default() }),
            song_running: AtomicBool::new(false),
            own_running: AtomicBool::new(false),
            own_request: AtomicBool::new(false),
            is_running: AtomicBool::new(false),
            own_target: AtomicF64::new(0.0),
            now: AtomicF64::new(0.0),
            wheel: AtomicF32::new(0.0),
            identity: lynx_instruments::NoteIdentity::default(),
        }
    }
}

impl VideoInstrument {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
    }

    // (the host is exporting: decode without waiting for the UI)
    pub fn set_offline_rendering(&mut self, offline: bool) {
        self.offline_rendering = offline;
    }

    pub fn note_on(&self, _note: i32, _velocity: f32) {}
    pub fn note_off(&self, _note: i32) {}
    pub fn all_notes_off(&self) {}
    pub fn transport_stopped(&self) {
        self.song_running.store(false, Ordering::Relaxed);
    }
    pub fn panic(&self) {
        self.own_stop();
    }

    // UI thread
    pub fn configure(&mut self, def: &ChannelDef, bpm: f64) {
        let s = read_or_default(def.plugin_state.as_slice());
        self.looping.store(s.looping, Ordering::Relaxed);
        self.enable_audio.store(s.enable_audio, Ordering::Relaxed);
        self.ignore_tempo.store(s.ignore_tempo, Ordering::Relaxed);
        self.slave.store(s.slave, Ordering::Relaxed);
        self.gain.store(if s.mute { 0.0 } else { s.volume as f32 / 100.0 });
        self.delay.store(s.delay as f64 / UNITS_PER_SECOND as f64);
        self.start.store(s.start as f64 / UNITS_PER_SECOND as f64);
        self.end.store(s.end as f64 / UNITS_PER_SECOND as f64);
        if bpm > 0.0 {
            self.song_bpm.store(bpm);
        }
        if s.path != self.path || (self.track.is_none() && !s.path.is_empty()) {
            self.path = s.path;
            let fresh = if self.path.is_empty() || !s.enable_audio {
                None
            } else {
                provide(&self.path, self.offline_rendering)
            };
            let changed = match (&fresh, &self.track) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            if changed {
                self.track = fresh;
                *self.audio.lock().unwrap() = self.track.clone();
            }
        } else if s.enable_audio && self.track.is_none() && !self.path.is_empty() {
            self.track = provide(&self.path, self.offline_rendering);
            *self.audio.lock().unwrap() = self.track.clone();
        }
    }

    pub fn set_song_position(&self, ticks: f64) {
        let bpm = self.song_bpm.load();
        let beat_seconds = ticks / lynx_core::song::meter::PPQ as f64 * 60.0 / bpm;
        let moved = {
            let mut st = self.state.lock().unwrap();
            let moved = st.last_ticks >= 0.0 && ticks != st.last_ticks;
            if moved && st.last_block > 0 {
                st.last_tps = (ticks - st.last_ticks) / st.last_block as f64;
            }
            st.last_ticks = ticks;
            moved
        };
        // FL's clock: the song's real time, tempo changes included
        let song_seconds = match tempo_current().lock().unwrap().clone() {
            Some(map) => map.seconds(ticks),
            None => beat_seconds,
        };
        self.state.lock().unwrap().song_seconds = song_seconds;
        self.song_running.store(moved, Ordering::Relaxed);
    }

    pub fn idle(&self) -> bool {
        if self.audio.lock().unwrap().is_none()
            || !self.enable_audio.load(Ordering::Relaxed)
            || self.gain.load() <= 0.0
        {
            return true;
        }
        if self.slave.load(Ordering::Relaxed) {
            !self.song_running.load(Ordering::Relaxed)
        } else {
            !self.own_running.load(Ordering::Relaxed)
        }
    }

    pub fn render(&self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        let slaved = self.slave.load(Ordering::Relaxed);
        let mut st = self.state.lock().unwrap();
        st.last_block = n as i32;
        if !slaved && self.own_request.load(Ordering::Acquire) {
            st.own_seconds = self.own_target.load();
            self.own_request.store(false, Ordering::Release);
        }
        let running = if slaved {
            self.song_running.load(Ordering::Relaxed)
        } else {
            self.own_running.load(Ordering::Relaxed)
        };
        let s = Settings {
            looping: self.looping.load(Ordering::Relaxed),
            delay: (self.delay.load() * UNITS_PER_SECOND as f64).round() as i64,
            start: (self.start.load() * UNITS_PER_SECOND as f64).round() as i64,
            end: (self.end.load() * UNITS_PER_SECOND as f64).round() as i64,
            ..Default::default()
        };
        let audio = self.audio.lock().unwrap().clone();
        let duration = match &audio {
            Some(a) if a.rate > 0.0 => a.frames() as f64 / a.rate,
            _ => 0.0,
        };
        let base = if slaved { st.song_seconds } else { st.own_seconds };
        let t0 = if slaved { Clock::video_time(base, &s, duration) } else { base };
        self.now.store(t0);
        self.is_running.store(running, Ordering::Relaxed);
        if !slaved && running {
            st.own_seconds += n as f64 / self.rate;
        }
        drop(st);
        let Some(a) = audio else { return };
        if !running || !self.enable_audio.load(Ordering::Relaxed) {
            return;
        }
        let g = self.gain.load();
        if g <= 0.0 {
            return;
        }
        let frames = a.frames();
        let data = &a.samples;
        // per sample: the clock moves in real time inside the block (the looping / end applies at each sample)
        for i in 0..n.min(left.len()).min(right.len()) {
            let song_t = base + i as f64 / self.rate;
            let t = if slaved { Clock::video_time(song_t, &s, duration) } else { song_t };
            if t < 0.0 || (!s.looping && s.end <= 0 && t >= duration) {
                continue;
            }
            let pos = t * a.rate;
            let k = pos as i64;
            if k < 0 || k + 1 >= frames {
                continue;
            }
            let f = pos - k as f64;
            let l = data[(k * 2) as usize] as f32
                + f as f32 * (data[(k * 2 + 2) as usize] as f32 - data[(k * 2) as usize] as f32);
            let r = data[(k * 2 + 1) as usize] as f32
                + f as f32 * (data[(k * 2 + 3) as usize] as f32 - data[(k * 2 + 1) as usize] as f32);
            left[i] += l * (g * gain_left / 32768.0);
            right[i] += r * (g * gain_right / 32768.0);
        }
    }
}

impl Player for VideoInstrument {
    fn current_time(&self) -> f64 {
        self.now.load()
    }
    fn running(&self) -> bool {
        self.is_running.load(Ordering::Relaxed)
    }
    fn own_play(&self, seconds: f64) {
        self.own_target.store(seconds);
        self.own_request.store(true, Ordering::Release);
        self.own_running.store(true, Ordering::Relaxed);
    }
    fn own_pause(&self) {
        self.own_running.store(false, Ordering::Relaxed);
    }
    fn own_stop(&self) {
        self.own_running.store(false, Ordering::Relaxed);
        self.own_target.store(self.start.load());
        self.own_request.store(true, Ordering::Release);
    }
}

pub fn make_instrument() -> Box<VideoInstrument> {
    Box::new(VideoInstrument::new())
}

pub fn player_of(instrument: &VideoInstrument) -> &dyn Player {
    instrument
}

// The instrument framework's own types (`core/Instruments.h`, ported in lynx-instruments):
// the sampler hooks below take these, so a host driving instruments through either interface
// passes the same `ShifterStock`, shaper, live input and hardware output.
pub use lynx_instruments::{
    HardwareMidi, HardwareOutput, LiveInput, MidiOutNote, OwnNote, ShifterStock, VoiceShaper,
};

/// The host-side calls of `core/Instruments.h`'s `Instrument` the video player takes part in (the
/// rest of that interface has no meaning for it). The engine drives an instrument through this;
/// `Player` is the clock / own transport the video window reads.
pub trait InstrumentHost: Player {
    fn prepare(&mut self, sample_rate: f64);
    fn note_on(&mut self, _key: i32, _velocity: f32) {}
    /// Starts the note already `start_seconds` in (only meaningful for samples; others ignore it).
    fn note_on_at(&mut self, key: i32, velocity: f32, _start_seconds: f64) {
        self.note_on(key, velocity);
    }
    fn note_off(&mut self, _key: i32) {}
    fn all_notes_off(&mut self) {}
    /// A cut group's "cut": the sound stops.
    fn cut(&mut self) {
        self.all_notes_off();
    }
    /// FL's Options › Project › "Fast declick for cut groups".
    fn set_fast_declick(&mut self, _fast: bool) {}
    /// The project's panning law.
    fn set_pan_triangular(&mut self, _triangular: bool) {}
    /// A hosted plugin sends its notes' velocities as FL's wrapper does.
    fn set_fl_wrapper_velocity(&mut self, _on: bool) {}
    fn note_on_midi(&mut self, key: i32, velocity: f32, _midi_channel: i32) {
        self.note_on(key, velocity);
    }
    fn note_off_midi(&mut self, key: i32, _midi_channel: i32) {
        self.note_off(key);
    }
    fn note_on_port(&mut self, _port: i32, key: i32, velocity: f32, midi_channel: i32) {
        self.note_on_midi(key, velocity, midi_channel);
    }
    fn note_off_port(&mut self, _port: i32, key: i32, midi_channel: i32) {
        self.note_off_midi(key, midi_channel);
    }
    /// A short MIDI message (program change, bank select…) for the next block.
    fn midi_message(&mut self, _bytes: &[u8]) {}
    /// A pitch wheel, already scaled by the channel's pitch range.
    fn pitch_bend(&mut self, _semitones: f32) {}
    /// The wheel the rack adds to this channel's pitch (cents).
    fn wheel_cents(&self) -> f32 {
        0.0
    }
    /// The channel's pitch as it stands now, in cents.
    fn set_live_pitch(&mut self, _cents: f32) {}
    /// The same, split: the PITCH knob and fine tune + main pitch.
    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.set_live_pitch(knob + rest);
    }
    /// A controller (CC 0…127, `value` 0..1) played live.
    fn control_change(&mut self, _cc: i32, _value: f32) {}
    /// UI thread: allocate the per-voice pitch shifters of a stretched sampler.
    fn prepare_key_shift(&mut self, _sample_rate: f64) {}
    /// The most seconds one note's voice can sound (+inf for a loop or a held pad).
    fn longest_voice_seconds(&self) -> f64 {
        f64::INFINITY
    }
    /// How many pitch shifters the instrument holds now.
    fn pitch_shifters_held(&self) -> i32 {
        0
    }
    /// The channel's pan (−1..1) and linear volume behind the next render.
    fn set_channel_levels(&mut self, _pan: f32, _volume: f32) {}
    // The automation / parameter side.
    fn set_parameter(&mut self, _index: i32, _value: f32) {}
    fn takes_timed_parameters(&self) -> bool {
        false
    }
    fn set_parameter_at(&mut self, _index: i32, _value: f32, _offset: i32) {}
    fn parameter_value(&self, _index: i32) -> f32 {
        -1.0
    }
    fn latency_samples(&self) -> i32 {
        0
    }
    fn slide_to(&mut self, _key: i32, _cents: f32, _samples: f32) {}
    fn follows_channel_porta(&self) -> bool {
        false
    }
    fn follows_slides(&self) -> bool {
        self.follows_channel_porta()
    }
    fn play_position(&self) -> f32 {
        -1.0
    }
    fn set_next_note_expression(&mut self, _pan: f32, _cents: f32, _porta: bool) {}
    /// False when the instrument does not scale its voices (the caller then scales the velocity).
    fn set_next_note_gain(&mut self, _gain: f32) -> bool {
        false
    }
    fn set_next_note_modulation(&mut self, _mod_x: f32, _mod_y: f32) {}
    fn set_next_note_release(&mut self, _velocity: f32) {}
    fn set_next_note_fine_pitch(&mut self, _cents: f32) {}
    /// Playback started.
    fn transport_started(&mut self) {}
    /// FL's "Reset plugins on transport".
    fn transport_reset(&mut self) {
        self.panic();
    }
    fn settle_new(&mut self) {}
    fn control_output(&self, _output: i32) -> f32 {
        0.0
    }
    fn control_sent(&self, _output: i32) -> bool {
        true
    }
    fn selected_program(&self) -> i32 {
        -1
    }
    fn set_song_tempo(&mut self, _bpm: f64) {}
    fn set_tempo_ratio(&mut self, _ratio: f64, _moves: bool) {}
    fn set_stopped_sleep(&mut self, _on: bool) {}
    /// The sampler's voice shaper (the video player has no voices).
    fn set_voice_shaper(&mut self, _shaper: Option<&mut dyn VoiceShaper>) {}
    fn take_midi_output(&mut self, _out: &mut [MidiOutNote]) -> usize {
        0
    }
    fn take_midi_messages(&mut self, _out: &mut [u32]) -> usize {
        0
    }
    fn set_hardware_midi(&mut self, _on: bool) {}
    fn take_hardware_midi(&mut self, _out: &mut [HardwareMidi]) -> usize {
        0
    }
    fn set_record_own_notes(&mut self, _on: bool) {}
    fn take_own_notes(&mut self, _out: &mut [OwnNote]) -> usize {
        0
    }
    fn set_note_source(&mut self, _source: i32) {}
    fn begin_chunk(&mut self, _n: i32) {}
    /// UI thread: the rack's stock of pitch shifters for a stretched sampler's voices
    /// (`Instrument::useShifterStock` in lynx-instruments; the video player has none).
    fn use_shifter_stock(&mut self, _stock: Option<Arc<dyn ShifterStock>>, _make_now: i32) {}
    /// The live input / hardware outputs of this render (`Instrument::setHardwareIo` in
    /// lynx-instruments; the video player reads neither).
    fn set_hardware_io(&mut self, _input: Option<&LiveInput<'_>>, _output: Option<&mut HardwareOutput>, _offset: i32) {}
    /// UI thread.
    fn configure(&mut self, def: &ChannelDef, bpm: f64);
    fn set_song_position(&self, ticks: f64);
    fn idle(&self) -> bool;
    /// Adds into `left` / `right`.
    fn render(&self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32);
    fn transport_stopped(&self);
    fn panic(&self);
}

impl InstrumentHost for VideoInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        VideoInstrument::prepare(self, sample_rate);
    }
    fn configure(&mut self, def: &ChannelDef, bpm: f64) {
        VideoInstrument::configure(self, def, bpm);
    }
    fn set_song_position(&self, ticks: f64) {
        VideoInstrument::set_song_position(self, ticks);
    }
    fn idle(&self) -> bool {
        VideoInstrument::idle(self)
    }
    fn render(&self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        VideoInstrument::render(self, left, right, n, gain_left, gain_right);
    }
    fn transport_stopped(&self) {
        VideoInstrument::transport_stopped(self);
    }
    fn panic(&self) {
        VideoInstrument::panic(self);
    }
    fn pitch_bend(&mut self, semitones: f32) {
        self.wheel.store(if semitones.is_finite() { semitones * 100.0 } else { 0.0 });
    }
    fn wheel_cents(&self) -> f32 {
        self.wheel.load()
    }
}

/// The same instrument through the ported framework interface (`lynx-instruments`): the engine
/// can hold it wherever an `Instrument` belongs. The sampler hooks (`use_shifter_stock`,
/// `set_voice_shaper`, `set_hardware_io`) keep their framework defaults — the video player has
/// no voices, shifters or live hardware I/O; the wheel state is the one piece of shared state.
impl lynx_instruments::Instrument for VideoInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        VideoInstrument::prepare(self, sample_rate);
    }
    fn note_on(&mut self, _key: i32, _velocity: f32) {}
    fn note_off(&mut self, _key: i32) {}
    fn all_notes_off(&mut self) {}
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        VideoInstrument::render(self, left, right, n, gain_left, gain_right);
    }
    fn note_identity(&self) -> &lynx_instruments::NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut lynx_instruments::NoteIdentity {
        &mut self.identity
    }
    fn pitch_bend(&mut self, semitones: f32) {
        let cents = if semitones.is_finite() { semitones * 100.0 } else { 0.0 };
        self.wheel.store(cents);
        self.identity.wheel = cents;
    }
    fn wheel_cents(&self) -> f32 {
        self.wheel.load()
    }
    fn configure(&mut self, def: &ChannelDef, bpm: f64) {
        VideoInstrument::configure(self, def, bpm);
    }
    fn set_song_position(&mut self, ticks: f64) {
        VideoInstrument::set_song_position(self, ticks);
    }
    fn idle(&self) -> bool {
        VideoInstrument::idle(self)
    }
    fn transport_stopped(&mut self) {
        VideoInstrument::transport_stopped(self);
    }
    fn panic(&mut self) {
        VideoInstrument::panic(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::{channel::InstrumentKind, meter::PPQ};

    #[test]
    fn fl_state_round_trip() {
        use time_display::*;
        // FL 2026's Default.fst (0xD5 payload, 37 bytes): version 3, flags 0x92, time display 0, 3 params (100, 0, 0),
        // no path, the window size 375 x 0
        let fl: Vec<u8> = vec![
            0x03, 0, 0, 0, 0x92, 0, 0, 0, 0, 0, 0, 0, 0x03, 0, 0, 0, 0x64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x77,
            0x01, 0, 0, 0, 0, 0, 0,
        ];
        let s = read(&fl).expect("FL state");
        assert!(s.keep_aspect && s.enable_audio && s.slave && !s.looping && !s.ignore_tempo && !s.dock && s.transport == 0);
        assert!(s.volume == 100 && !s.mute && !s.play && s.path.is_empty() && s.width == 375 && s.height == 0);
        assert!(s.time_display == HMS && s.delay == 0);
        // written back: FL's bytes, then LYNX's tail
        let back = write(&s);
        assert_eq!(back.len(), fl.len() + 16);
        assert_eq!(&back[..fl.len()], &fl[..]);
        assert_eq!(read(&back), Some(s));
        // a defaulted Settings is FL's default
        assert_eq!(Settings::default(), read(&fl).unwrap());

        // a path (UTF-16, with a non-ASCII letter), times, every flag
        let v = Settings {
            path: "C:\\Users\\kauan\\Vídeos\\clip.mp4".to_string(),
            looping: true,
            keep_aspect: false,
            transport: 2,
            enable_audio: false,
            ignore_tempo: true,
            slave: false,
            dock: true,
            time_display: SMPTE5994DROP,
            volume: 127,
            mute: true,
            play: true,
            width: 640,
            height: 360,
            start: 12345678,
            end: 98765432,
            delay: UNITS_PER_SECOND * 3,
        };
        let bytes = write(&v);
        assert_eq!(read(&bytes), Some(v));
        // the path's length byte and characters as FL writes them
        assert_eq!(bytes[28], 30);
        assert_eq!(bytes[29], b'C');
        assert_eq!(bytes[30], 0);
        assert_eq!(bytes[29 + 2 * 16], 0xed);
        assert_eq!(bytes[30 + 2 * 16], 0);
        let flags = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(flags, 1 | 8 | 0x40 | 0x100);
        // older states: the audio switch in bits 4|5, slaved by default before version 3
        let mut old = fl.clone();
        old[0] = 2;
        old[4] = 0x20;
        assert!(read(&old).is_none() || read(&old).unwrap().enable_audio);
        assert!(read(&[9, 0, 0, 0]).is_none() && read(&[]).is_none());
    }

    #[test]
    fn fl_state_read_edges() {
        // the version and param-count gates, and truncation
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[0, 0, 0, 0]), None); // version 0
        assert_eq!(read(&[4, 0, 0, 0]), None); // version 4
        let mut b = 3i32.to_le_bytes().to_vec();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes()); // time display
        b.extend_from_slice(&17i32.to_le_bytes()); // count: too many
        assert_eq!(read(&b), None);
        b[12..16].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(read(&b), None);
        b[12..16].copy_from_slice(&3i32.to_le_bytes()); // three params promised, none there
        assert_eq!(read(&b), None);

        let v3 = |time_display: i32, count: i32, params: &[i32], path: &str, width: i32, height: i32, start: i64, end: i64, delay: Option<i64>| {
            let mut b = Vec::new();
            b.extend_from_slice(&3i32.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes()); // flags
            b.extend_from_slice(&time_display.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes());
            for &v in params {
                b.extend_from_slice(&v.to_le_bytes());
            }
            let w: Vec<u16> = path.encode_utf16().collect();
            if w.len() < 0xff {
                b.push(w.len() as u8);
            } else {
                b.push(0xff);
                b.extend_from_slice(&(w.len() as u32).to_le_bytes());
            }
            for c in w {
                b.extend_from_slice(&c.to_le_bytes());
            }
            b.extend_from_slice(&width.to_le_bytes());
            b.extend_from_slice(&height.to_le_bytes());
            if !path.is_empty() {
                b.extend_from_slice(&start.to_le_bytes());
                b.extend_from_slice(&end.to_le_bytes());
            }
            b.extend_from_slice(b"LYNXvp1\0");
            b.extend_from_slice(&delay.unwrap_or(0).to_le_bytes());
            b
        };

        // the time display and volume clamps; mute / play are any non-zero
        let s = read(&v3(99, 3, &[999, 7, -1], "", 10, 20, 0, 0, None)).expect("clamped state");
        assert_eq!(s.time_display, TIME_DISPLAY_COUNT - 1);
        assert_eq!((s.volume, s.mute, s.play), (127, true, true));
        let s = read(&v3(-3, 1, &[-5], "", 0, 0, 0, 0, None)).expect("clamped low");
        assert_eq!((s.time_display, s.volume), (0, 0));

        // a long path: the 0xFF length and its u32, read back; negative times clamp at 0
        let long = "x".repeat(300);
        let s = read(&v3(0, 3, &[100, 0, 0], &long, 1, 2, -5, -7, Some(42))).expect("long path");
        assert_eq!(s.path, long);
        assert_eq!((s.start, s.end, s.delay), (0, 0, 42));
        let bytes = write(&s);
        assert_eq!(bytes[28], 0xff);
        assert_eq!(u32::from_le_bytes(bytes[29..33].try_into().unwrap()), 300);
        assert_eq!(read(&bytes), Some(s));

        // a path longer than the reader allows
        let mut b = 3i32.to_le_bytes().to_vec();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes()); // no params
        b.push(0xff);
        b.extend_from_slice(&32769u32.to_le_bytes());
        assert_eq!(read(&b), None);

        // version 1: no time display, two params, an ANSI path, no size while the path is empty
        let mut b = 1i32.to_le_bytes().to_vec();
        b.extend_from_slice(&0x10u32.to_le_bytes()); // enable audio
        b.extend_from_slice(&50i32.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes());
        b.push(0); // an empty ANSI path
        b.extend_from_slice(b"LYNXvp1\0");
        b.extend_from_slice(&7i64.to_le_bytes());
        let s = read(&b).expect("a version 1 state");
        assert_eq!((s.volume, s.mute, s.path.as_str()), (50, true, ""));
        assert!(s.enable_audio && s.slave); // slaved by default before version 3
        assert_eq!((s.width, s.height, s.delay), (375, 0, 7)); // the size keeps its default

        // version 2: an ANSI path, then the size and the times
        let mut b = 2i32.to_le_bytes().to_vec();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&11i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&[2, b'h', b'i']);
        b.extend_from_slice(&640i32.to_le_bytes());
        b.extend_from_slice(&480i32.to_le_bytes());
        b.extend_from_slice(&9i64.to_le_bytes());
        b.extend_from_slice(&10i64.to_le_bytes());
        let s = read(&b).expect("a version 2 state");
        assert_eq!((s.path.as_str(), s.width, s.height, s.start, s.end), ("hi", 640, 480, 9, 10));
        assert!(s.slave && s.delay == 0);

        // trailing bytes are ignored; the tag's delay needs its whole 8 bytes
        let mut b = v3(0, 0, &[], "", 0, 0, 0, 0, None);
        let s = read(&b).expect("a bare state");
        b.extend_from_slice(&[9; 64]);
        assert_eq!(read(&b), Some(s));
        let mut b = v3(0, 0, &[], "", 0, 0, 0, 0, None);
        b.truncate(b.len() - 4); // the tag, but only half the delay
        assert_eq!(read(&b).map(|s| s.delay), Some(0));
    }

    #[test]
    fn time_display_formats() {
        use time_display::*;
        assert_eq!(format_time(0.0, HMS, 0.0), "0:00:00:000");
        assert_eq!(format_time(3723.456, HMS, 0.0), "1:02:03:456");
        assert_eq!(format_time(-1.25, HMS, 0.0), "-0:00:01:250");
        assert_eq!(format_time(1.52, SMPTE25, 0.0), "0:00:01:13");
        assert_eq!(format_time(59.99, SMPTE30, 0.0), "0:00:59:29");
        // drop frame: 29.97 skips frames 0 and 1 at each minute but the tenth
        assert_eq!(format_time(1800.0 / 29.97, SMPTE2997DROP, 0.0), "0:01:00;02");
        assert_eq!(format_time(17982.0 / 29.97, SMPTE2997DROP, 0.0), "0:10:00;00");
        assert_eq!(format_time(1800.0 / 29.97, SMPTE2997, 0.0), "0:01:00:00");
        assert_eq!(format_time(2.0, SMPTEAUTO, 24.0), "0:00:02:00");
        assert_eq!(format_time(2.5, SMPTEAUTO, 24.0), "0:00:02:12");
        assert_eq!(time_display_fps(SMPTE23976, 0.0), 23.976);
        assert!(time_display_drops(SMPTE5994DROP) && !time_display_drops(SMPTE5994));
    }

    #[test]
    fn time_display_adversarial_rates() {
        use time_display::*;
        // a rate under half a frame per second rounds to 0 fps: milliseconds, never a division by zero
        assert_eq!(format_time(1.0, SMPTEAUTO, 0.4), "0:00:01:000");
        assert_eq!(format_time(-1.0, SMPTEAUTO, 0.4), "-0:00:01:000");
        assert_eq!(format_time(1.0, SMPTEAUTO, f64::NAN), "0:00:01:000");
        // extreme rates and times do not overflow
        assert!(format_time(0.0, SMPTEAUTO, f64::INFINITY).starts_with("0:00:00"));
        assert_eq!(format_time(0.0, SMPTE2997DROP, 0.0), "0:00:00;00");
        assert_eq!(format_time(1.0, SMPTE30, f64::INFINITY), "0:00:01:00");
        let huge = format_time(1e18, SMPTE30, 0.0);
        assert!(huge.starts_with('0') || huge.contains(':'), "{huge}");
        // non-finite seconds do not panic
        assert_eq!(format_time(f64::NAN, HMS, 0.0), "0:00:00:000");
        assert!(format_time(f64::INFINITY, HMS, 0.0).starts_with("2562047"));
        assert_eq!(format_time(-0.0001, HMS, 0.0), "-0:00:00:000");
    }

    #[test]
    fn clock_and_ffmpeg_report() {
        let mut s = Settings {
            delay: UNITS_PER_SECOND,     // starts when the song reaches 1 s
            start: 2 * UNITS_PER_SECOND, // from the video's 2 s
            end: 5 * UNITS_PER_SECOND,   // to 5 s
            ..Default::default()
        };
        assert!(Clock::video_time(0.5, &s, 10.0) < 0.0);
        assert!((Clock::video_time(1.0, &s, 10.0) - 2.0).abs() < 1e-9);
        assert!((Clock::video_time(3.5, &s, 10.0) - 4.5).abs() < 1e-9);
        assert!((Clock::video_time(9.0, &s, 10.0) - 5.0).abs() < 1e-9); // holds the end
        s.looping = true;
        assert!((Clock::video_time(5.0, &s, 10.0) - 3.0).abs() < 1e-9); // 4 s in = one 3-s pass + 1 s
        s.end = 0; // to the video's end
        s.looping = false;
        assert!((Clock::video_time(20.0, &s, 10.0) - 10.0).abs() < 1e-9);

        let report = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':\n  Duration: 00:01:02.50, start: 0.000000, bitrate: 1205 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 1280x720 [SAR 1:1 DAR 16:9], 1072 kb/s, 29.97 fps, 29.97 tbr, 30k tbn (default)\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s (default)\n";
        let info = parse_ffmpeg_report(report);
        assert!(info.has_video && info.has_audio && info.width == 1280 && info.height == 720);
        assert!((info.fps - 29.97).abs() < 1e-9 && (info.duration - 62.5).abs() < 1e-9);
        let none = parse_ffmpeg_report("Input #0, wav, from 'a.wav':\n  Duration: 00:00:03.00, bitrate: 1411 kb/s\n  Stream #0:0: Audio: pcm_s16le, 44100 Hz\n");
        assert!(!none.has_video && none.has_audio);
    }

    struct TestProvider(Arc<AudioTrack>);

    impl AudioProvider for TestProvider {
        fn provide(&self, path: &str, _wait: bool) -> Option<Arc<AudioTrack>> {
            (path == "clip.mp4").then(|| self.0.clone())
        }
    }

    // A host drives the instrument through the Instrument interface, as the engine does.
    struct FakeHost {
        inst: Box<dyn InstrumentHost>,
        l: Vec<f32>,
        r: Vec<f32>,
    }

    impl FakeHost {
        fn new(inst: Box<dyn InstrumentHost>) -> Self {
            Self { inst, l: Vec::new(), r: Vec::new() }
        }
        fn block(&mut self, ticks: f64, n: usize) {
            self.inst.set_song_position(ticks);
            self.l = vec![0.0; n];
            self.r = vec![0.0; n];
            self.inst.render(&mut self.l, &mut self.r, n, 1.0, 1.0);
        }
        fn clear(&mut self) {
            self.l.fill(0.0);
            self.r.fill(0.0);
        }
    }

    #[test]
    fn instrument_plays_the_track() {
        use InstrumentKind::*;
        // a 2-s ramp-like sound track at 48 kHz (left = sample index, right = minus it)
        let mut track = AudioTrack { rate: 48000.0, samples: Vec::new() };
        for i in 0..96000 {
            track.samples.push((i % 30000) as i16);
            track.samples.push(-((i % 30000) as i16));
        }
        let track = Arc::new(track);
        set_audio_provider(Some(Arc::new(TestProvider(track))));
        let mut host = FakeHost::new(make_instrument());
        assert_eq!(host.inst.current_time(), 0.0);
        let mut def = ChannelDef { instrument: Videoplayer, ..Default::default() };
        let mut s = Settings { path: "clip.mp4".to_string(), delay: UNITS_PER_SECOND / 2, ..Default::default() };
        def.plugin_state = CowVector::from_vec(write(&s));
        let bpm = 120.0;
        let rate = 48000.0;
        host.inst.prepare(rate);
        host.inst.configure(&def, bpm);
        // stopped: silent
        host.block(0.0, 480);
        assert!(host.l.iter().all(|&x| x == 0.0));
        // play from the song's 1.0 s: the video is at 0.5 s → frame 24000
        let ticks_per_sample = bpm * PPQ as f64 / (60.0 * rate);
        let mut at = 1.0 * bpm / 60.0 * PPQ as f64;
        host.block(at - 480.0 * ticks_per_sample, 480); // (the block before: it moves)
        host.clear();
        host.block(at, 480);
        assert!((host.l[0] * 32768.0 - 24000.0).abs() < 1.5 && (host.l[100] * 32768.0 - 24100.0).abs() < 1.5);
        assert!((host.r[100] + host.l[100]).abs() < 1e-6);
        // volume 50 %
        s.volume = 50;
        def.plugin_state = CowVector::from_vec(write(&s));
        host.inst.configure(&def, bpm);
        at += 480.0 * ticks_per_sample;
        host.block(at, 480);
        assert!((host.l[0] * 32768.0 - 24480.0 * 0.5).abs() < 1.5);
        s.mute = true;
        def.plugin_state = CowVector::from_vec(write(&s));
        host.inst.configure(&def, bpm);
        assert!(host.inst.idle());
        // the host stopped: the instrument is idle
        s.mute = false;
        def.plugin_state = CowVector::from_vec(write(&s));
        host.inst.configure(&def, bpm);
        host.inst.transport_stopped();
        assert!(host.inst.idle());
        // before the delay: silence
        host.inst.set_song_position(0.0);
        host.block(480.0 * ticks_per_sample, 480);
        assert!(host.l.iter().all(|&x| x == 0.0));
        // the host's panic stops the player's own transport
        s.slave = false;
        def.plugin_state = CowVector::from_vec(write(&s));
        host.inst.configure(&def, bpm);
        host.inst.own_play(1.0);
        host.block(0.0, 64);
        assert!(host.inst.running());
        host.inst.panic();
        host.block(0.0, 64);
        assert!(!host.inst.running());
        set_audio_provider(None);
    }

    #[test]
    fn host_interface_subset() {
        let mut host = FakeHost::new(make_instrument());
        host.inst.prepare(48000.0);
        host.inst.note_on(60, 0.8);
        host.inst.note_on_at(61, 0.8, 0.5);
        host.inst.note_off(60);
        host.inst.all_notes_off();
        host.inst.cut();
        host.inst.set_fast_declick(true);
        host.inst.set_pan_triangular(true);
        host.inst.set_fl_wrapper_velocity(true);
        host.inst.note_on_midi(62, 0.5, 3);
        host.inst.note_off_midi(62, 3);
        host.inst.note_on_port(0, 63, 0.5, 4);
        host.inst.note_off_port(0, 63, 4);
        host.inst.midi_message(&[0xb0, 1, 2]);
        // the base instrument's wheel state
        host.inst.pitch_bend(2.0);
        assert_eq!(host.inst.wheel_cents(), 200.0);
        host.inst.pitch_bend(f32::NAN);
        assert_eq!(host.inst.wheel_cents(), 0.0);
        host.inst.set_live_pitch(10.0);
        host.inst.set_channel_pitch_now(1.0, 2.0);
        host.inst.control_change(1, 0.5);
        host.inst.prepare_key_shift(48000.0);
        assert!(host.inst.longest_voice_seconds().is_infinite());
        assert_eq!(host.inst.pitch_shifters_held(), 0);
        host.inst.set_channel_levels(0.0, 1.0);
        // the parameter / state hooks
        host.inst.set_parameter(0, 0.5);
        assert!(!host.inst.takes_timed_parameters());
        host.inst.set_parameter_at(0, 0.5, 1);
        assert_eq!(host.inst.parameter_value(0), -1.0);
        assert_eq!(host.inst.latency_samples(), 0);
        host.inst.slide_to(60, 10.0, 100.0);
        assert!(!host.inst.follows_channel_porta() && !host.inst.follows_slides());
        assert_eq!(host.inst.play_position(), -1.0);
        host.inst.set_next_note_expression(0.0, 0.0, false);
        assert!(!host.inst.set_next_note_gain(0.5));
        host.inst.set_next_note_modulation(0.5, 0.5);
        host.inst.set_next_note_release(0.5);
        host.inst.set_next_note_fine_pitch(1.0);
        host.inst.transport_started();
        host.inst.settle_new();
        assert_eq!(host.inst.control_output(0), 0.0);
        assert!(host.inst.control_sent(0));
        assert_eq!(host.inst.selected_program(), -1);
        host.inst.set_song_tempo(120.0);
        host.inst.set_tempo_ratio(1.0, false);
        host.inst.set_stopped_sleep(true);
        assert_eq!(host.inst.take_midi_output(&mut []), 0);
        assert_eq!(host.inst.take_midi_messages(&mut []), 0);
        host.inst.set_hardware_midi(true);
        assert_eq!(host.inst.take_hardware_midi(&mut []), 0);
        host.inst.set_record_own_notes(true);
        assert_eq!(host.inst.take_own_notes(&mut []), 0);
        host.inst.set_note_source(0);
        host.inst.begin_chunk(64);
        // the sampler-only shaper hook exists (the video player ignores it)
        struct FakeShaper;
        impl VoiceShaper for FakeShaper {
            fn voice_started(&mut self, _voice: usize) {}
            fn voice_released(&mut self, _voice: usize) {}
            fn voice_gains(&mut self, _voice: usize) -> Option<(f32, f32)> {
                Some((1.0, 1.0))
            }
        }
        let mut shaper = FakeShaper;
        host.inst.set_voice_shaper(Some(&mut shaper));
        host.inst.set_voice_shaper(None);
        host.inst.transport_reset();
        // the state still configures and renders
        let mut def = ChannelDef::default();
        def.plugin_state = CowVector::from_vec(write(&Settings::default()));
        host.inst.configure(&def, 120.0);
        host.block(0.0, 64);
        assert_eq!(host.l.len(), 64);
    }

    #[test]
    fn the_framework_interface_carries_the_sampler_hooks() {
        use lynx_instruments::Instrument as _;

        struct Stock;
        impl ShifterStock for Stock {}
        let mut inst: Box<dyn lynx_instruments::Instrument> = Box::new(VideoInstrument::new());
        inst.prepare(48000.0);
        // the sampler-only hooks of the framework: accepted, no meaning for the video player
        inst.use_shifter_stock(Some(Arc::new(Stock)), 3);
        inst.use_shifter_stock(None, 0);
        assert_eq!(inst.pitch_shifters_held(), 0);
        let input = LiveInput::default();
        let mut output = HardwareOutput::new();
        inst.set_hardware_io(Some(&input), Some(&mut output), 0);
        inst.set_hardware_io(None, None, 0);
        struct Shaper;
        impl VoiceShaper for Shaper {
            fn voice_started(&mut self, _voice: usize) {}
            fn voice_released(&mut self, _voice: usize) {}
            fn voice_gains(&mut self, _voice: usize) -> Option<(f32, f32)> {
                Some((0.5, 0.5))
            }
        }
        inst.set_voice_shaper(Some(&mut Shaper));
        // the wheel is one state behind both interfaces
        inst.pitch_bend(1.5);
        assert_eq!(inst.wheel_cents(), 150.0);
        assert_eq!(inst.note_identity().wheel, 150.0);
        // and through the host interface the same stock / IO calls land on the defaults
        let mut host: Box<dyn InstrumentHost> = make_instrument();
        host.use_shifter_stock(Some(Arc::new(Stock)), 1);
        host.set_hardware_io(Some(&input), Some(&mut output), 0);
        assert_eq!(host.wheel_cents(), 0.0);
        host.pitch_bend(2.0);
        assert_eq!(host.wheel_cents(), 200.0);
        // notes stay no-ops and the instrument renders silence with no track
        inst.note_on(60, 0.8);
        inst.note_off(60);
        let (mut l, mut r) = ([0.0f32; 4], [0.0f32; 4]);
        inst.render(&mut l, &mut r, 4, 1.0, 1.0);
        assert!(l.iter().all(|&x| x == 0.0) && r.iter().all(|&x| x == 0.0));
    }

    // Video174dTests.inc: video174d_player_clock_follows_the_tempo
    #[test]
    fn player_clock_follows_the_tempo() {
        use lynx_core::song::{
            automation::{Automation, AutomationPoint, AutomationTargetKind, value_from_tempo},
            clip::{Clip, ClipKind},
            project::PlayMode,
            Song,
        };

        // FL's Video Player clock is the song's real time: 120 BPM for 4 bars, then 60 BPM.
        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.mode = PlayMode::Song;
        let bar = (PPQ * 4) as i64;
        let mut tempo = Automation::default();
        tempo.target.kind = AutomationTargetKind::Tempo;
        tempo.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: value_from_tempo(120.0), tension: 0.0, mode: 0 },
            AutomationPoint { tick: bar * 4 - 1, value: value_from_tempo(120.0), tension: 0.0, mode: 0 },
            AutomationPoint { tick: bar * 4, value: value_from_tempo(60.0), tension: 0.0, mode: 0 },
            AutomationPoint { tick: bar * 8, value: value_from_tempo(60.0), tension: 0.0, mode: 0 },
        ]);
        song.automations.push(tempo);
        let mut at = Clip::default();
        at.kind = ClipKind::Automation;
        at.automation = 0;
        at.start = 0;
        at.length = bar * 8;
        song.playlist.push(at);
        publish_tempo(&song);

        let mut inst = make_instrument();
        let mut def = ChannelDef { instrument: InstrumentKind::Videoplayer, ..Default::default() };
        def.plugin_state = CowVector::from_vec(write(&Settings::default()));
        inst.prepare(48000.0);
        inst.configure(&def, song.bpm);
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        let time_at = |inst: &VideoInstrument, l: &mut [f32], r: &mut [f32], ticks: i64| -> f64 {
            inst.set_song_position(ticks as f64);
            inst.render(l, r, 64, 1.0, 1.0);
            player_of(inst).current_time()
        };
        assert!((time_at(&inst, &mut l, &mut r, bar * 2) - 4.0).abs() < 1e-3); // 8 beats at 120
        assert!((time_at(&inst, &mut l, &mut r, bar * 5) - song.seconds_for_ticks(bar * 5)).abs() < 1e-3);
        assert!((time_at(&inst, &mut l, &mut r, bar * 5) - 12.0).abs() < 0.05); // 8 s + 4 beats at 60 (not 10 s)
        // no tempo automation: the song's tempo
        publish_tempo(&Song::default());
        inst.configure(&def, 120.0);
        assert!((time_at(&inst, &mut l, &mut r, bar * 5) - 10.0).abs() < 1e-3);
    }
}
