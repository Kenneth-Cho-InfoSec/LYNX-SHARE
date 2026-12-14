//! FL Studio's Settings options that LYNX honours (round 190bx).
//!
//! Port of `src/core/FlSettings.h`. App-wide, as in FL: kept in `ui-options.txt`, not in a project.
//! Each default is FL's. The values are atomics: the audio thread reads some of them.
//!
//! Audio › Mixer `interpolation`: "Resampling quality" (IPBox): the sampler channels' interpolation.
//! Audio › CPU `multithread_generators`, `multithread_mixer`, `smart_disable`,
//! `smart_disable_new_plugins`. Audio › Output `auto_close_device`, `safe_overloads`.
//! General › Misc `restore_state_after_solo`, `auto_name_channels`.
//! General › Adv. `read_sample_tempo`. General › Undo `history_newest_first`,
//! `history_on_undo`, `undo_knob_tweaks`.

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

// FL's interpolation index (core/FlResampler.h): 1 linear, 2 Hermite, 3…9 sinc with 16, 24, 32, 64,
// 128, 256, 512 points.
pub const INTERPOLATION_MIN: i32 = 1;
pub const INTERPOLATION_MAX: i32 = 9;
pub const INTERPOLATION_DEFAULT: i32 = 4;
// From this index on FL warns that the method is heavy in real time (its Settings handler: item
// index above 4).
pub const INTERPOLATION_HEAVY_FROM: i32 = 6;

pub fn clamp_interpolation(index: i32) -> i32 {
    if !(INTERPOLATION_MIN..=INTERPOLATION_MAX).contains(&index) {
        INTERPOLATION_DEFAULT
    } else {
        index
    }
}

/// The number of points of an interpolation index (2 linear, 6 Hermite, then the sinc sizes).
pub fn interpolation_points(index: i32) -> i32 {
    const POINTS: [i32; 9] = [2, 6, 16, 24, 32, 64, 128, 256, 512];
    POINTS[(clamp_interpolation(index) - 1) as usize]
}

// --- General › Hints and warnings › "Project data size warning" (round 190mr, DF-147) ---
// FL's drop-down: the size in MB above which saving a project warns, or 0 = "Don't warn me".
pub const PROJECT_SIZE_CHOICES: [i32; 7] = [50, 100, 250, 500, 1024, 1536, 0];
pub const PROJECT_SIZE_DEFAULT: i32 = 100;

pub fn clamp_project_size_warning(mb: i32) -> i32 {
    if PROJECT_SIZE_CHOICES.contains(&mb) {
        mb
    } else {
        PROJECT_SIZE_DEFAULT
    }
}

/// True when a project file of `bytes` should warn under the option `limit_mb`.
pub fn project_too_big(bytes: i64, limit_mb: i32) -> bool {
    limit_mb > 0 && bytes > limit_mb as i64 * 1024 * 1024
}

/// The app-wide options, each an atomic as in the C++ (the audio thread reads some of them).
pub struct Options {
    pub interpolation: AtomicI32,
    pub multithread_generators: AtomicBool,
    pub multithread_mixer: AtomicBool,
    pub smart_disable: AtomicBool,
    /// LYNX extra (round 190ok, off): new hosted-instrument channels get FL's generator
    /// "Smart disable" on.
    pub smart_disable_new_plugins: AtomicBool,
    pub auto_close_device: AtomicBool,
    /// Round 190ok (core/OverloadGuard.h).
    pub safe_overloads: AtomicBool,
    pub restore_state_after_solo: AtomicBool,
    pub auto_name_channels: AtomicBool,
    pub read_sample_tempo: AtomicBool,
    pub history_newest_first: AtomicBool,
    pub history_on_undo: AtomicBool,
    /// Round 190mv (DF-134).
    pub undo_knob_tweaks: AtomicBool,
    pub project_size_warn_mb: AtomicI32,
    pub click_hold: AtomicBool,
    pub both_buttons_steps: AtomicBool,
    pub project_window_layout: AtomicBool,
}

impl Options {
    pub const fn new() -> Self {
        Self {
            interpolation: AtomicI32::new(INTERPOLATION_DEFAULT),
            multithread_generators: AtomicBool::new(true),
            multithread_mixer: AtomicBool::new(true),
            smart_disable: AtomicBool::new(true),
            smart_disable_new_plugins: AtomicBool::new(false),
            auto_close_device: AtomicBool::new(false),
            safe_overloads: AtomicBool::new(true),
            restore_state_after_solo: AtomicBool::new(false),
            auto_name_channels: AtomicBool::new(true),
            read_sample_tempo: AtomicBool::new(true),
            history_newest_first: AtomicBool::new(false),
            history_on_undo: AtomicBool::new(false),
            undo_knob_tweaks: AtomicBool::new(true),
            project_size_warn_mb: AtomicI32::new(PROJECT_SIZE_DEFAULT),
            click_hold: AtomicBool::new(false),
            both_buttons_steps: AtomicBool::new(false),
            project_window_layout: AtomicBool::new(true),
        }
    }

}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

static OPTIONS: Options = Options::new();

pub fn options() -> &'static Options {
    &OPTIONS
}

/// FL's defaults again (the tests; a fresh profile).
pub fn reset() {
    let o = options();
    o.interpolation.store(INTERPOLATION_DEFAULT, Ordering::SeqCst);
    o.multithread_generators.store(true, Ordering::SeqCst);
    o.multithread_mixer.store(true, Ordering::SeqCst);
    o.smart_disable.store(true, Ordering::SeqCst);
    o.smart_disable_new_plugins.store(false, Ordering::SeqCst);
    o.auto_close_device.store(false, Ordering::SeqCst);
    o.safe_overloads.store(true, Ordering::SeqCst);
    o.restore_state_after_solo.store(false, Ordering::SeqCst);
    o.auto_name_channels.store(true, Ordering::SeqCst);
    o.read_sample_tempo.store(true, Ordering::SeqCst);
    o.history_newest_first.store(false, Ordering::SeqCst);
    o.history_on_undo.store(false, Ordering::SeqCst);
    o.undo_knob_tweaks.store(true, Ordering::SeqCst);
    o.project_size_warn_mb.store(PROJECT_SIZE_DEFAULT, Ordering::SeqCst);
    o.click_hold.store(false, Ordering::SeqCst);
    o.both_buttons_steps.store(false, Ordering::SeqCst);
    o.project_window_layout.store(true, Ordering::SeqCst);
}

// --- ui-options.txt ---
// One "key=value" line of the options file: true when the key is one of these options (the value is
// then applied; anything unreadable keeps FL's default).
pub fn parse(key: &str, value: &str) -> bool {
    let o = options();
    let on = value == "1";
    let off = value == "0";
    let flag = |target: &AtomicBool, fallback: bool| {
        target.store(if on {
            true
        } else if off {
            false
        } else {
            fallback
        }, Ordering::SeqCst);
        true
    };
    match key {
        "flInterpolation" => {
            let mut n = 0i32;
            for c in value.chars() {
                if !c.is_ascii_digit() || n > 99 {
                    n = 0;
                    break;
                }
                n = n * 10 + (c as u8 - b'0') as i32;
            }
            o.interpolation.store(clamp_interpolation(n), Ordering::SeqCst);
            true
        }
        "flMultithreadGenerators" => flag(&o.multithread_generators, true),
        "flMultithreadMixer" => flag(&o.multithread_mixer, true),
        "flSmartDisable" => flag(&o.smart_disable, true),
        "smartDisableNewPlugins" => flag(&o.smart_disable_new_plugins, false),
        "flAutoCloseDevice" => flag(&o.auto_close_device, false),
        "flSafeOverloads" => flag(&o.safe_overloads, true),
        "flRestoreStateAfterSolo" => flag(&o.restore_state_after_solo, false),
        "flAutoNameChannels" => flag(&o.auto_name_channels, true),
        "flReadSampleTempo" => flag(&o.read_sample_tempo, true),
        "flHistoryNewestFirst" => flag(&o.history_newest_first, false),
        "flHistoryOnUndo" => flag(&o.history_on_undo, false),
        "flUndoKnobTweaks" => flag(&o.undo_knob_tweaks, true),
        "flClickHold" => flag(&o.click_hold, false),
        "flBothButtonsSteps" => flag(&o.both_buttons_steps, false),
        "projectWindowLayout" => flag(&o.project_window_layout, true),
        "flProjectSizeWarnMb" => {
            let mut n = 0i32;
            for c in value.chars() {
                if !c.is_ascii_digit() || n > 99999 {
                    return true; // (unreadable: FL's default stays)
                }
                n = n * 10 + (c as u8 - b'0') as i32;
            }
            o.project_size_warn_mb.store(clamp_project_size_warning(n), Ordering::SeqCst);
            true
        }
        _ => false,
    }
}

/// One line of `ui-options.txt` split as the app splits it: around the first `=`, key and value
/// trimmed (CRLF included). A line without `=` is a key with an empty value.
pub fn split_line(line: &str) -> (&str, &str) {
    match line.split_once('=') {
        Some((key, value)) => (key.trim(), value.trim()),
        None => (line.trim(), ""),
    }
}

/// Applies every line of a `ui-options.txt` text in order, so a duplicate key's last line wins.
/// Returns how many lines were one of these options. Blank, unknown and malformed lines are
/// skipped; an unreadable value keeps FL's default (as `parse` does).
pub fn parse_text(text: &str) -> usize {
    let mut applied = 0;
    for line in text.lines() {
        let (key, value) = split_line(line);
        if !key.is_empty() && parse(key, value) {
            applied += 1;
        }
    }
    applied
}

/// Reads and applies `path`. A missing or unreadable file leaves the options as they are,
/// as an empty `ui-options.txt` does in the app.
///
/// The bytes are decoded as UTF-8 with the invalid ones replaced, as JUCE's
/// `File::loadFileAsString` does: a file with one bad byte still applies its good lines.
pub fn load(path: impl AsRef<Path>) -> usize {
    match std::fs::read(path) {
        Ok(bytes) => parse_text(&String::from_utf8_lossy(&bytes)),
        Err(_) => 0,
    }
}

/// The lines for the options file, each starting with "\n" (appended to the other options).
pub fn serialise() -> String {
    let o = options();
    let flag = |key: &str, on: bool| format!("\n{key}={}", if on { "1" } else { "0" });
    let mut s = format!("\nflInterpolation={}", o.interpolation.load(Ordering::SeqCst));
    s.push_str(&flag("flMultithreadGenerators", o.multithread_generators.load(Ordering::SeqCst)));
    s.push_str(&flag("flMultithreadMixer", o.multithread_mixer.load(Ordering::SeqCst)));
    s.push_str(&flag("flSmartDisable", o.smart_disable.load(Ordering::SeqCst)));
    s.push_str(&flag("smartDisableNewPlugins", o.smart_disable_new_plugins.load(Ordering::SeqCst)));
    s.push_str(&flag("flAutoCloseDevice", o.auto_close_device.load(Ordering::SeqCst)));
    s.push_str(&flag("flSafeOverloads", o.safe_overloads.load(Ordering::SeqCst)));
    s.push_str(&flag("flRestoreStateAfterSolo", o.restore_state_after_solo.load(Ordering::SeqCst)));
    s.push_str(&flag("flAutoNameChannels", o.auto_name_channels.load(Ordering::SeqCst)));
    s.push_str(&flag("flReadSampleTempo", o.read_sample_tempo.load(Ordering::SeqCst)));
    s.push_str(&flag("flHistoryNewestFirst", o.history_newest_first.load(Ordering::SeqCst)));
    s.push_str(&flag("flHistoryOnUndo", o.history_on_undo.load(Ordering::SeqCst)));
    s.push_str(&flag("flUndoKnobTweaks", o.undo_knob_tweaks.load(Ordering::SeqCst)));
    s.push_str(&format!("\nflProjectSizeWarnMb={}", o.project_size_warn_mb.load(Ordering::SeqCst)));
    s.push_str(&flag("flClickHold", o.click_hold.load(Ordering::SeqCst)));
    s.push_str(&flag("flBothButtonsSteps", o.both_buttons_steps.load(Ordering::SeqCst)));
    s.push_str(&flag("projectWindowLayout", o.project_window_layout.load(Ordering::SeqCst)));
    s
}

static SAVE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The user's words for a failed write (the same fixed texts as `engine/SafeWrite.h`).
fn write_error(err: &std::io::Error) -> String {
    let text = err.to_string();
    let lower = text.to_lowercase();
    if lower.contains("no space")
        || lower.contains("not enough space")
        || lower.contains("disk full")
        || lower.contains("disk is full")
        || lower.contains("too large")
        || lower.contains("quota")
        || matches!(err.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge | ErrorKind::WriteZero)
    {
        return "the disk is full".to_string();
    }
    if lower.contains("permission")
        || lower.contains("access is denied")
        || lower.contains("read-only")
        || lower.contains("read only")
        || matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
    {
        return "the folder can't be written to".to_string();
    }
    if text.is_empty() { "the file could not be written".to_string() } else { text }
}

/// Writes every option to `path` as `ui-options.txt` lines, the way the app saves the file: a
/// temporary file beside it, flushed to the disk, then moved over it, so a failure leaves the
/// old file untouched. A missing folder is made. `Err` is the reason in the user's words.
pub fn save(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() {
        std::fs::create_dir_all(parent).map_err(|_| "the folder can't be written to".to_string())?;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("ui-options.txt");
    let mut temp = None;
    for _ in 0..100 {
        let n = SAVE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.{}.{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => {
                temp = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(write_error(&e)),
        }
    }
    let Some((temp_path, mut file)) = temp else {
        return Err("the folder can't be written to".to_string());
    };
    // the app's replaceWithText default: CRLF line endings
    let text = serialise().replace('\n', "\r\n");
    let result = (|| {
        file.write_all(text.as_bytes()).map_err(|e| write_error(&e))?;
        file.flush().map_err(|e| write_error(&e))?;
        file.sync_all().map_err(|e| write_error(&e))?;
        match file.metadata() {
            Ok(meta) if meta.len() == text.len() as u64 => Ok(()),
            Ok(_) => Err("the disk is full".to_string()),
            Err(e) => Err(write_error(&e)),
        }
    })();
    drop(file);
    if let Err(why) = result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(why);
    }
    if std::fs::rename(&temp_path, path).is_err() {
        let _ = std::fs::remove_file(&temp_path);
        return Err("the file could not be replaced (in use by another program, or the folder can't be written to)".to_string());
    }
    Ok(())
}

// --- Audio › Output › "Auto close" ---
// FL frees the audio device for other programs. LYNX lets go of it while it is not the program in
// front and has no use for it (nothing playing, recording, exporting or armed), and opens it again
// when it comes back to the front or needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceUse {
    pub foreground: bool,
    /// Playing, recording, counting in, bouncing, measuring, an input armed.
    pub busy: bool,
}

impl DeviceUse {
    pub const fn new() -> Self {
        Self { foreground: true, busy: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAction {
    None,
    Close,
    Reopen,
}

/// What to do now. `closed_by_us`: the device is closed because of this option (a device the user
/// closed, or one that failed, is never reopened from here).
pub fn auto_close_action(option: bool, use_: DeviceUse, device_open: bool, closed_by_us: bool) -> DeviceAction {
    if closed_by_us {
        return if !device_open && (use_.foreground || use_.busy || !option) {
            DeviceAction::Reopen
        } else {
            DeviceAction::None
        };
    }
    if option && device_open && !use_.foreground && !use_.busy {
        DeviceAction::Close
    } else {
        DeviceAction::None
    }
}

// --- General › Misc › "Restore previous state after solo" ---
// What a solo remembers: the mute state of every row (channels or Playlist tracks) from before the
// solo, and which row was soloed. Runtime only, never saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoloMemory {
    /// `[row]` before the solo.
    pub muted: Vec<bool>,
    /// The soloed row (−1: nothing remembered).
    pub row: i32,
}

impl SoloMemory {
    pub const fn new() -> Self {
        Self { muted: Vec::new(), row: -1 }
    }

    pub fn clear(&mut self) {
        self.muted.clear();
        self.row = -1;
    }

    pub fn valid(&self, solo_row: i32, rows: usize) -> bool {
        self.row == solo_row && self.row >= 0 && self.muted.len() == rows
    }
}

impl Default for SoloMemory {
    fn default() -> Self {
        Self::new()
    }
}

static CHANNEL_SOLO: Mutex<SoloMemory> = Mutex::new(SoloMemory::new());
static TRACK_SOLO: Mutex<SoloMemory> = Mutex::new(SoloMemory::new());

fn lock(memory: &'static Mutex<SoloMemory>) -> MutexGuard<'static, SoloMemory> {
    memory.lock().unwrap_or_else(|e| e.into_inner())
}

/// The Channel rack's solo memory (UI thread only).
pub fn channel_solo_memory() -> MutexGuard<'static, SoloMemory> {
    lock(&CHANNEL_SOLO)
}

/// The Playlist's solo memory (UI thread only).
pub fn track_solo_memory() -> MutexGuard<'static, SoloMemory> {
    lock(&TRACK_SOLO)
}

/// Forgets both, as when another project loads.
pub fn forget_solos() {
    channel_solo_memory().clear();
    track_solo_memory().clear();
}

// --- General › Advanced › "Read sample tempo information" ---
/// The beat count a sample file carries (its ACID chunk), as the rest of LYNX sees it: 0 = none,
/// which is also the answer while the option is off.
pub fn sample_tempo_beats(stored_beats: f32) -> f32 {
    if options().read_sample_tempo.load(Ordering::Relaxed) {
        stored_beats
    } else {
        0.0
    }
}

// --- General › Undo history › "Show recent changes at the top" ---
/// The history step shown on a list row, and back (`count` steps; oldest first unless
/// `newest_first`).
pub fn history_step_for_row(row: i32, count: i32, newest_first: bool) -> i32 {
    if newest_first {
        count - 1 - row
    } else {
        row
    }
}

pub fn history_row_for_step(step: i32, count: i32, newest_first: bool) -> i32 {
    if newest_first {
        count - 1 - step
    } else {
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    // The options and the solo memories are process-wide: the tests take turns.
    static TEST_LOCK: StdMutex<()> = StdMutex::new(());

    fn guard() -> StdMutexGuard<'static, ()> {
        let g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        forget_solos();
        g
    }

    use std::sync::MutexGuard as StdMutexGuard;

    // tests/Settings190bxTests.inc: settings190bx_options_file
    #[test]
    fn settings190bx_options_file() {
        let _g = guard();
        let o = options();
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 4);
        assert!(o.multithread_generators.load(Ordering::SeqCst));
        assert!(o.multithread_mixer.load(Ordering::SeqCst));
        assert!(o.smart_disable.load(Ordering::SeqCst));
        assert!(!o.auto_close_device.load(Ordering::SeqCst));
        assert!(!o.restore_state_after_solo.load(Ordering::SeqCst));
        assert!(o.auto_name_channels.load(Ordering::SeqCst));
        assert!(o.read_sample_tempo.load(Ordering::SeqCst));
        assert!(!o.history_newest_first.load(Ordering::SeqCst));
        assert_eq!(interpolation_points(1), 2);
        assert_eq!(interpolation_points(2), 6);
        assert_eq!(interpolation_points(4), 24);
        assert_eq!(interpolation_points(9), 512);
        assert_eq!(interpolation_points(INTERPOLATION_HEAVY_FROM), 64);

        // every option round-trips through its line of ui-options.txt
        o.interpolation.store(7, Ordering::SeqCst);
        o.multithread_generators.store(false, Ordering::SeqCst);
        o.multithread_mixer.store(false, Ordering::SeqCst);
        o.smart_disable.store(false, Ordering::SeqCst);
        o.auto_close_device.store(true, Ordering::SeqCst);
        o.restore_state_after_solo.store(true, Ordering::SeqCst);
        o.auto_name_channels.store(false, Ordering::SeqCst);
        o.read_sample_tempo.store(false, Ordering::SeqCst);
        o.history_newest_first.store(true, Ordering::SeqCst);
        let text = serialise();
        reset();
        let mut at = 0;
        let mut lines = 0;
        while at < text.len() {
            let end = text[at + 1..].find('\n').map_or(text.len(), |p| at + 1 + p);
            let line = &text[at + 1..end];
            let (key, value) = line.split_once('=').expect("every line is key=value");
            assert!(parse(key, value), "unknown key {key}");
            lines += 1;
            at = end;
        }
        // round 190mr adds history on undo, data size warning, click-and-hold, both buttons,
        // layout with project; 190mv undo knob tweaks; 190ok safe overloads, smart disable for
        // new instrument plugins.
        assert_eq!(lines, 9 + 5 + 1 + 1 + 1);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 7);
        assert!(!o.multithread_generators.load(Ordering::SeqCst));
        assert!(!o.multithread_mixer.load(Ordering::SeqCst));
        assert!(!o.smart_disable.load(Ordering::SeqCst));
        assert!(o.auto_close_device.load(Ordering::SeqCst));
        assert!(o.restore_state_after_solo.load(Ordering::SeqCst));
        assert!(!o.auto_name_channels.load(Ordering::SeqCst));
        assert!(!o.read_sample_tempo.load(Ordering::SeqCst));
        assert!(o.history_newest_first.load(Ordering::SeqCst));
    }

    // tests/Settings190bxTests.inc: the unreadable-value half of settings190bx_options_file
    #[test]
    fn settings190bx_unreadable_values_keep_fl_defaults() {
        let _g = guard();
        assert!(!parse("metronomeTrack", "3"));
        assert!(!parse("flInterpolationX", "3"));
        assert!(parse("flInterpolation", "0"));
        assert_eq!(options().interpolation.load(Ordering::SeqCst), 4);
        assert!(parse("flInterpolation", "12"));
        assert_eq!(options().interpolation.load(Ordering::SeqCst), 4);
        assert!(parse("flInterpolation", "abc"));
        assert_eq!(options().interpolation.load(Ordering::SeqCst), 4);
        assert!(parse("flInterpolation", "9"));
        assert_eq!(options().interpolation.load(Ordering::SeqCst), 9);
        assert!(parse("flSmartDisable", "?"));
        assert!(options().smart_disable.load(Ordering::SeqCst));
        assert!(parse("flAutoCloseDevice", ""));
        assert!(!options().auto_close_device.load(Ordering::SeqCst));
    }

    // tests/Settings190bxTests.inc: settings190bx_auto_close_device
    #[test]
    fn settings190bx_auto_close_device() {
        let front = DeviceUse::new();
        let back = DeviceUse { foreground: false, ..DeviceUse::new() };
        let back_busy = DeviceUse { foreground: false, busy: true };
        // off (FL's default): nothing ever
        assert_eq!(auto_close_action(false, back, true, false), DeviceAction::None);
        // on: the device closes only in the background, and only when nothing needs it
        assert_eq!(auto_close_action(true, front, true, false), DeviceAction::None);
        assert_eq!(auto_close_action(true, back, true, false), DeviceAction::Close);
        assert_eq!(auto_close_action(true, back_busy, true, false), DeviceAction::None);
        // closed by the option: stays closed in the background, opens again in front, when needed,
        // or when the option goes off
        assert_eq!(auto_close_action(true, back, false, true), DeviceAction::None);
        assert_eq!(auto_close_action(true, front, false, true), DeviceAction::Reopen);
        assert_eq!(auto_close_action(true, back_busy, false, true), DeviceAction::Reopen);
        assert_eq!(auto_close_action(false, back, false, true), DeviceAction::Reopen);
        // a device that is closed for another reason (none chosen, a failure) is never opened here
        assert_eq!(auto_close_action(true, front, false, false), DeviceAction::None);
        assert_eq!(auto_close_action(true, back, false, false), DeviceAction::None);
        // opened again by something else meanwhile: nothing to reopen
        assert_eq!(auto_close_action(true, front, true, true), DeviceAction::None);
    }

    // tests/Settings190bxTests.inc: settings190bx_read_sample_tempo_information (the option itself)
    #[test]
    fn settings190bx_read_sample_tempo_information() {
        let _g = guard();
        assert_eq!(sample_tempo_beats(8.0), 8.0);
        assert_eq!(sample_tempo_beats(0.0), 0.0);
        options().read_sample_tempo.store(false, Ordering::SeqCst);
        assert_eq!(sample_tempo_beats(8.0), 0.0);
    }

    // tests/Settings190bxTests.inc: settings190bx_history_newest_first
    #[test]
    fn settings190bx_history_newest_first() {
        for row in 0..5 {
            assert_eq!(history_step_for_row(row, 5, false), row);
            assert_eq!(history_row_for_step(row, 5, false), row);
            assert_eq!(history_step_for_row(row, 5, true), 4 - row);
            assert_eq!(history_row_for_step(history_step_for_row(row, 5, true), 5, true), row);
        }
    }

    // tests/Details190mrTests.inc: details190mr_fl_options
    #[test]
    fn details190mr_fl_options() {
        let _g = guard();
        let o = options();
        assert!(!o.history_on_undo.load(Ordering::SeqCst));
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 100);
        assert!(o.project_window_layout.load(Ordering::SeqCst));
        assert!(!o.click_hold.load(Ordering::SeqCst));
        assert!(!o.both_buttons_steps.load(Ordering::SeqCst));
        assert!(parse("flHistoryOnUndo", "1") && o.history_on_undo.load(Ordering::SeqCst));
        assert!(parse("flClickHold", "1") && o.click_hold.load(Ordering::SeqCst));
        assert!(parse("flBothButtonsSteps", "1") && o.both_buttons_steps.load(Ordering::SeqCst));
        assert!(parse("projectWindowLayout", "0") && !o.project_window_layout.load(Ordering::SeqCst));
        assert!(parse("flProjectSizeWarnMb", "250") && o.project_size_warn_mb.load(Ordering::SeqCst) == 250);
        // not a choice: FL's default
        assert!(parse("flProjectSizeWarnMb", "251") && o.project_size_warn_mb.load(Ordering::SeqCst) == 100);
        // "Don't warn me"
        assert!(parse("flProjectSizeWarnMb", "0") && o.project_size_warn_mb.load(Ordering::SeqCst) == 0);
        // unreadable: kept
        o.project_size_warn_mb.store(500, Ordering::SeqCst);
        assert!(parse("flProjectSizeWarnMb", "x9") && o.project_size_warn_mb.load(Ordering::SeqCst) == 500);
        let text = serialise();
        assert!(text.contains("\nflHistoryOnUndo=1"));
        assert!(text.contains("\nflClickHold=1"));
        assert!(text.contains("\nflBothButtonsSteps=1"));
        assert!(text.contains("\nprojectWindowLayout=0"));
        assert!(text.contains("\nflProjectSizeWarnMb=500"));
        assert!(!project_too_big(600 * 1024 * 1024, 0));
        assert!(!project_too_big(50 * 1024 * 1024, 50));
        assert!(project_too_big(50 * 1024 * 1024 + 1, 50));
        reset();
        assert!(!o.click_hold.load(Ordering::SeqCst));
        assert!(!o.history_on_undo.load(Ordering::SeqCst));
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 100);
    }

    // tests/Settings190bxTests.inc: the memory parts of settings190bx_restore_previous_state_after_solo
    #[test]
    fn settings190bx_solo_memory_is_valid_only_for_its_row_and_size() {
        let _g = guard();
        let mut m = SoloMemory::new();
        assert!(!m.valid(2, 5));
        m.muted = vec![true; 5];
        m.row = 2;
        assert!(m.valid(2, 5));
        assert!(!m.valid(3, 5));
        assert!(!m.valid(2, 4));
        assert!(!m.valid(-1, 5));
        m.clear();
        assert_eq!(m.row, -1);
        assert!(m.muted.is_empty());

        // the app's two memories are forgotten when another project loads
        channel_solo_memory().row = 1;
        track_solo_memory().row = 2;
        forget_solos();
        assert_eq!(channel_solo_memory().row, -1);
        assert_eq!(track_solo_memory().row, -1);
    }

    #[test]
    fn ui_options_lines_split_like_the_app() {
        assert_eq!(split_line("  flClickHold = 1  "), ("flClickHold", "1"));
        assert_eq!(split_line("key=a=b"), ("key", "a=b"));
        assert_eq!(split_line("junk"), ("junk", ""));
        assert_eq!(split_line("=1"), ("", "1"));
        assert_eq!(split_line("flClickHold=1\r"), ("flClickHold", "1"));
        assert_eq!(split_line("\r"), ("", ""));
        assert_eq!(split_line(""), ("", ""));
    }

    #[test]
    fn ui_options_text_reads_crlf_and_keeps_the_last_duplicate() {
        let _g = guard();
        let o = options();
        let text = "\r\nflInterpolation=7\r\njunk without a value\r\nflSmartDisable=0\r\nflInterpolation=9\r\n";
        assert_eq!(parse_text(text), 3);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 9);
        assert!(!o.smart_disable.load(Ordering::SeqCst));
        // a duplicate flag: the last line is the value
        assert_eq!(parse_text("flAutoCloseDevice=1\nflAutoCloseDevice=0\n"), 2);
        assert!(!o.auto_close_device.load(Ordering::SeqCst));
        // an unknown key is not one of the options
        assert_eq!(parse_text("metronomeTrack=3\n"), 0);
    }

    #[test]
    fn ui_options_malformed_values_follow_fl() {
        let _g = guard();
        let o = options();
        // empty values: a flag takes its default, a number is read as 0 (so the size warning
        // becomes "Don't warn me", as in FL)
        assert_eq!(parse_text("flSmartDisable=\nflAutoCloseDevice=\nflInterpolation=\nflProjectSizeWarnMb=\n"), 4);
        assert!(o.smart_disable.load(Ordering::SeqCst));
        assert!(!o.auto_close_device.load(Ordering::SeqCst));
        assert_eq!(o.interpolation.load(Ordering::SeqCst), INTERPOLATION_DEFAULT);
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 0);
        // out of range: FL's default
        assert_eq!(parse_text("flInterpolation=12\nflProjectSizeWarnMb=251\n"), 2);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), INTERPOLATION_DEFAULT);
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), PROJECT_SIZE_DEFAULT);
        // a malformed number (a second '=', letters, a sign) keeps the size warning as it was
        o.project_size_warn_mb.store(250, Ordering::SeqCst);
        assert_eq!(parse_text("flProjectSizeWarnMb=x9\nflProjectSizeWarnMb=-1\n"), 2);
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 250);
        // the interpolation's unreadable value is FL's default instead
        o.interpolation.store(8, Ordering::SeqCst);
        assert_eq!(parse_text("flInterpolation==7\n"), 1);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), INTERPOLATION_DEFAULT);
    }

    #[test]
    fn ui_options_missing_file_leaves_the_defaults() {
        let _g = guard();
        let missing = std::env::temp_dir().join(format!("lynx-ui-options-missing-{}", std::process::id()));
        let _ = std::fs::remove_file(&missing);
        assert_eq!(load(&missing), 0);
        assert!(!missing.exists());
        let o = options();
        assert_eq!(o.interpolation.load(Ordering::SeqCst), INTERPOLATION_DEFAULT);
        assert!(o.smart_disable.load(Ordering::SeqCst));
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), PROJECT_SIZE_DEFAULT);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-ui-options-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ui_options_non_utf8_file_still_applies_its_good_lines() {
        let _g = guard();
        let dir = temp_dir("non-utf8");
        let path = dir.join("ui-options.txt");
        // one junk line with raw bytes between two good ones: the app reads the file as a UTF-8
        // string with the bad bytes replaced, so the good lines still count
        let mut bytes = b"flInterpolation=7\nflSmartDisable=0\n".to_vec();
        bytes.extend_from_slice(&[0xFF, 0xFE, b'=', b'x', b'\n']);
        bytes.extend_from_slice(b"flAutoCloseDevice=1\n");
        std::fs::write(&path, &bytes).unwrap();
        let o = options();
        assert_eq!(load(&path), 3);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 7);
        assert!(!o.smart_disable.load(Ordering::SeqCst));
        assert!(o.auto_close_device.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_options_save_makes_the_folder_and_round_trips() {
        let _g = guard();
        let dir = temp_dir("save");
        let path = dir.join("new").join("profile").join("ui-options.txt");
        let o = options();
        o.interpolation.store(6, Ordering::SeqCst);
        o.smart_disable.store(false, Ordering::SeqCst);
        o.project_size_warn_mb.store(250, Ordering::SeqCst);
        o.click_hold.store(true, Ordering::SeqCst);
        save(&path).unwrap();
        assert!(path.is_file());
        // the app writes the settings file with CRLF line endings
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(2).any(|w| w == b"\r\n"));
        reset();
        assert_eq!(load(&path), 17);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 6);
        assert!(!o.smart_disable.load(Ordering::SeqCst));
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 250);
        assert!(o.click_hold.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_options_save_replaces_the_file_and_leaves_no_temporary() {
        let _g = guard();
        let dir = temp_dir("replace");
        let path = dir.join("ui-options.txt");
        std::fs::write(&path, b"old").unwrap();
        save(&path).unwrap();
        assert_ne!(std::fs::read(&path).unwrap(), b"old");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["ui-options.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_options_save_into_an_unwritable_folder_reports_it() {
        let _g = guard();
        let dir = temp_dir("unwritable");
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let path = blocker.join("ui-options.txt");
        assert_eq!(save(&path).unwrap_err(), "the folder can't be written to");
        assert!(!path.exists());
        assert_eq!(std::fs::read(&blocker).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn serialise_round_trips_every_option() {
        let _g = guard();
        let o = options();
        o.interpolation.store(8, Ordering::SeqCst);
        o.multithread_generators.store(false, Ordering::SeqCst);
        o.multithread_mixer.store(false, Ordering::SeqCst);
        o.smart_disable.store(false, Ordering::SeqCst);
        o.smart_disable_new_plugins.store(true, Ordering::SeqCst);
        o.auto_close_device.store(true, Ordering::SeqCst);
        o.safe_overloads.store(false, Ordering::SeqCst);
        o.restore_state_after_solo.store(true, Ordering::SeqCst);
        o.auto_name_channels.store(false, Ordering::SeqCst);
        o.read_sample_tempo.store(false, Ordering::SeqCst);
        o.history_newest_first.store(true, Ordering::SeqCst);
        o.history_on_undo.store(true, Ordering::SeqCst);
        o.undo_knob_tweaks.store(false, Ordering::SeqCst);
        o.project_size_warn_mb.store(1536, Ordering::SeqCst);
        o.click_hold.store(true, Ordering::SeqCst);
        o.both_buttons_steps.store(true, Ordering::SeqCst);
        o.project_window_layout.store(false, Ordering::SeqCst);
        let text = serialise();
        reset();
        assert_eq!(parse_text(&text), 17);
        assert_eq!(o.interpolation.load(Ordering::SeqCst), 8);
        assert!(!o.multithread_generators.load(Ordering::SeqCst));
        assert!(!o.multithread_mixer.load(Ordering::SeqCst));
        assert!(!o.smart_disable.load(Ordering::SeqCst));
        assert!(o.smart_disable_new_plugins.load(Ordering::SeqCst));
        assert!(o.auto_close_device.load(Ordering::SeqCst));
        assert!(!o.safe_overloads.load(Ordering::SeqCst));
        assert!(o.restore_state_after_solo.load(Ordering::SeqCst));
        assert!(!o.auto_name_channels.load(Ordering::SeqCst));
        assert!(!o.read_sample_tempo.load(Ordering::SeqCst));
        assert!(o.history_newest_first.load(Ordering::SeqCst));
        assert!(o.history_on_undo.load(Ordering::SeqCst));
        assert!(!o.undo_knob_tweaks.load(Ordering::SeqCst));
        assert_eq!(o.project_size_warn_mb.load(Ordering::SeqCst), 1536);
        assert!(o.click_hold.load(Ordering::SeqCst));
        assert!(o.both_buttons_steps.load(Ordering::SeqCst));
        assert!(!o.project_window_layout.load(Ordering::SeqCst));
        // writing again gives the same text: the file is stable
        assert_eq!(serialise(), text);
    }

    #[test]
    fn project_size_choices_and_interpolation_clamps() {
        for c in PROJECT_SIZE_CHOICES {
            assert_eq!(clamp_project_size_warning(c), c);
        }
        assert_eq!(clamp_project_size_warning(251), PROJECT_SIZE_DEFAULT);
        assert_eq!(clamp_interpolation(0), INTERPOLATION_DEFAULT);
        assert_eq!(clamp_interpolation(10), INTERPOLATION_DEFAULT);
        assert_eq!(clamp_interpolation(1), 1);
        assert_eq!(clamp_interpolation(9), 9);
        // FL's points for every index (core/FlResampler.h)
        let points = [2, 6, 16, 24, 32, 64, 128, 256, 512];
        for (i, want) in (1..=9).zip(points) {
            assert_eq!(clamp_interpolation(i), i);
            assert_eq!(interpolation_points(i), want, "index {i}");
        }
    }
}
