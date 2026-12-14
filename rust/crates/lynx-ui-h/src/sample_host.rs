//! The Sampler page's sample and preview state, behind two host traits.
//!
//! Port of the sample-facing logic of `SettingsPanel` in `src/ui/ChannelSettings.cpp` (the display
//! preview, the File row, the sample drop) and of `ProjectContents::pluginWindowTakesSample`.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::samplefiles;

/// What the page needs of a loaded sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleInfo {
    pub frames: i64,
    pub sample_rate: f64,
    pub bits_per_sample: i32,
    pub float_data: bool,
    pub channels: i32,
    /// The file's loop, end exclusive (−1 = none).
    pub loop_start: i64,
    pub loop_end: i64,
    pub marker_starts: Vec<i64>,
    pub slice_markers: i32,
    pub mapped: bool,
}

impl SampleInfo {
    pub fn is_stereo(&self) -> bool {
        self.channels > 1
    }
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / if self.sample_rate > 0.0 { self.sample_rate } else { 1.0 }
    }
    pub fn is_mapped(&self) -> bool {
        self.mapped
    }
    /// Whether the file has a loop the page can show.
    pub fn has_loop(&self) -> bool {
        self.loop_start >= 0 && self.loop_end > self.loop_start
    }
}

/// Loads a sample by path (the host's sample library).
pub trait SampleSource {
    fn load(&mut self, path: &str) -> Option<SampleInfo>;
}

/// Plays the preview note and reports the channel's playback position (the host's engine).
pub trait PreviewSink {
    fn send_live_note(&mut self, channel: i32, key: i32, velocity: f32, on: bool);
    /// The newest voice's place in the sample, 0…1; < 0 = none.
    fn play_position(&mut self, channel: i32) -> f32;
}

/// FL's default preview velocity (100 of 128).
pub const PREVIEW_VELOCITY: f32 = 100.0 / 128.0;
/// How many polls a note that never sounded gets before the preview ends (about 2 s at 30 Hz).
pub const PREVIEW_POLLS: i32 = 60;

/// The sample display's preview: click starts the channel's root note, a second click stops it, the locator
/// follows the voice and the preview ends with it.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewState {
    pub key: i32,
    pub seen: bool,
    pub frames: i32,
    pub shown_locator: f32,
}

impl Default for PreviewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewState {
    pub fn new() -> Self {
        Self { key: -1, seen: false, frames: 0, shown_locator: -1.0 }
    }

    pub fn active(&self) -> bool {
        self.key >= 0
    }

    /// A click on the display: starts or stops.
    pub fn click(&mut self, def: &ChannelDef, channel: i32, sink: &mut impl PreviewSink) {
        if channel < 0 {
            return;
        }
        if self.key >= 0 {
            self.stop(channel, sink);
            return;
        }
        self.key = def.misc.root_note.clamp(0, 127);
        self.seen = false;
        self.frames = 0;
        sink.send_live_note(channel, self.key, PREVIEW_VELOCITY, true);
    }

    pub fn stop(&mut self, channel: i32, sink: &mut impl PreviewSink) {
        if self.key >= 0 && channel >= 0 {
            sink.send_live_note(channel, self.key, 0.0, false);
        }
        self.key = -1;
        self.shown_locator = -1.0;
    }

    /// One tick: the locator follows the preview's voice (or the channel's newest voice while nothing is
    /// previewed), and the preview ends with it. Returns the locator shown.
    pub fn follow(&mut self, channel: i32, showing: bool, sink: &mut impl PreviewSink) -> f32 {
        if self.key < 0 {
            if channel >= 0 && showing {
                let at = sink.play_position(channel);
                if at != self.shown_locator {
                    self.shown_locator = at;
                }
            }
            return self.shown_locator;
        }
        let at = sink.play_position(channel);
        self.frames += 1;
        if at >= 0.0 {
            self.seen = true;
        }
        if (self.seen && at < 0.0) || (!self.seen && self.frames > PREVIEW_POLLS) {
            self.stop(channel, sink);
            return -1.0;
        }
        self.shown_locator = at;
        at
    }
}

/// The File row's state: the sample's name and path, and whether Locate / Remove can act.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileRow {
    pub name: String,
    pub path: String,
    pub locate_enabled: bool,
    pub remove_enabled: bool,
}

/// The last component of a path ('/' or '\\').
pub fn file_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

/// What a press on the File row's buttons does (C++ `pressFileRow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRowAction {
    /// Load: step the sample history back (−1) or forward (1).
    StepHistory(i32),
    Locate,
    Remove,
}

/// The File row's button 0…3 (Load back, Load forward, Locate, Remove); None past them.
pub fn file_row_action(button: i32) -> Option<FileRowAction> {
    match button {
        0 => Some(FileRowAction::StepHistory(-1)),
        1 => Some(FileRowAction::StepHistory(1)),
        2 => Some(FileRowAction::Locate),
        3 => Some(FileRowAction::Remove),
        _ => None,
    }
}

/// The File row of a channel: its sample, or its first zone's.
pub fn file_row(def: &ChannelDef) -> FileRow {
    let path = if def.sample_path.is_empty() && !def.zones.is_empty() { def.zones[0].path.clone() } else { def.sample_path.clone() };
    FileRow {
        name: file_name(&path).to_owned(),
        locate_enabled: !def.sample_path.is_empty(),
        remove_enabled: !def.sample_path.is_empty() || !def.zones.is_empty(),
        path,
    }
}

/// Whether a plugin window is a sample drop target: the Granulizer, Wave Traveller and Fruity Slicer take one
/// (the Sampler's waveform has its own target).
pub fn plugin_window_takes_sample(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Granulizer | InstrumentKind::Wavetraveller | InstrumentKind::Fruityslicer)
}

/// The extension of a path, without the dot.
pub fn extension_of(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) => &name[i + 1..],
        None => "",
    }
}

/// A sample dropped on a channel's window: true when the window takes it and the file is a sample (the
/// channel's sample path is set, its settings unchanged).
pub fn drop_sample(def: &mut ChannelDef, path: &str) -> bool {
    if !plugin_window_takes_sample(def.instrument) || !samplefiles::is_sample_extension(extension_of(path)) {
        return false;
    }
    def.sample_path = path.to_owned();
    true
}

/// Loading a sample into a channel window that takes one (`ModelPanel::loadGranulizerSample`):
/// the file must exist in the library or the load fails with FL's warning text and the channel
/// keeps its old sample; on success the channel's sample path is the file's.
pub fn load_granulizer_sample(def: &mut ChannelDef, source: &mut impl SampleSource, path: &str) -> Result<SampleInfo, String> {
    if !plugin_window_takes_sample(def.instrument) {
        return Err(format!("Could not read {}", file_name(path)));
    }
    match source.load(path) {
        Some(info) => {
            def.sample_path = path.to_owned();
            Ok(info)
        }
        None => Err(format!("Could not read {}", file_name(path))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Sink {
        notes: Vec<(i32, i32, bool)>,
        position: f32,
    }

    impl PreviewSink for Sink {
        fn send_live_note(&mut self, channel: i32, key: i32, _velocity: f32, on: bool) {
            self.notes.push((channel, key, on));
        }
        fn play_position(&mut self, _channel: i32) -> f32 {
            self.position
        }
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("/a/b/kick.wav"), "kick.wav");
        assert_eq!(file_name("C:\\samples\\snare.wav"), "snare.wav");
        assert_eq!(file_name("hat.wav"), "hat.wav");
        assert_eq!(file_name(""), "");
        assert_eq!(extension_of("/a/b/kick.WAV"), "WAV");
        assert_eq!(extension_of("noext"), "");
    }

    #[test]
    fn the_file_row_buttons_map_to_their_actions() {
        assert_eq!(file_row_action(0), Some(FileRowAction::StepHistory(-1))); // wheel up
        assert_eq!(file_row_action(1), Some(FileRowAction::StepHistory(1))); // wheel down
        assert_eq!(file_row_action(2), Some(FileRowAction::Locate));
        assert_eq!(file_row_action(3), Some(FileRowAction::Remove));
        assert_eq!(file_row_action(4), None);
        assert_eq!(file_row_action(-1), None);
    }

    #[test]
    fn file_row_reads_the_sample_or_the_first_zone() {
        let mut d = ChannelDef::default();
        let row = file_row(&d);
        assert!(row.name.is_empty() && row.path.is_empty());
        assert!(!row.locate_enabled && !row.remove_enabled);
        d.sample_path = "/x/kick.wav".into();
        let row = file_row(&d);
        assert_eq!(row.name, "kick.wav");
        assert!(row.locate_enabled && row.remove_enabled);
        d.sample_path.clear();
        d.zones.push(Default::default());
        d.zones[0].path = "/x/snare.wav".into();
        let row = file_row(&d);
        assert_eq!(row.name, "snare.wav");
        assert!(!row.locate_enabled);
        assert!(row.remove_enabled);
    }

    #[test]
    fn preview_clicks_start_and_stop() {
        let mut p = PreviewState::new();
        let mut sink = Sink::default();
        let d = ChannelDef { misc: lynx_core::song::channel::ChannelMisc { root_note: 64, ..Default::default() }, ..Default::default() };
        p.click(&d, 2, &mut sink);
        assert_eq!(p.key, 64);
        assert_eq!(sink.notes, vec![(2, 64, true)]);
        p.click(&d, 2, &mut sink);
        assert_eq!(p.key, -1);
        assert_eq!(sink.notes, vec![(2, 64, true), (2, 64, false)]);
        assert_eq!(p.shown_locator, -1.0);
    }

    #[test]
    fn preview_follows_the_voice_and_ends_with_it() {
        let mut p = PreviewState::new();
        let mut sink = Sink::default();
        let d = ChannelDef::default();
        p.click(&d, 0, &mut sink);
        sink.position = 0.25;
        assert_eq!(p.follow(0, true, &mut sink), 0.25);
        assert!(p.seen);
        sink.position = -1.0;
        assert_eq!(p.follow(0, true, &mut sink), -1.0);
        assert!(!p.active());
        // a note that never sounds ends after the polls
        let mut q = PreviewState::new();
        q.click(&d, 0, &mut sink);
        for _ in 0..PREVIEW_POLLS {
            q.follow(0, true, &mut sink);
        }
        assert!(q.active());
        q.follow(0, true, &mut sink);
        assert!(!q.active());
    }

    #[test]
    fn the_locator_also_follows_playback_without_a_preview() {
        let mut p = PreviewState::new();
        let mut sink = Sink { position: 0.5, ..Sink::default() };
        assert_eq!(p.follow(1, true, &mut sink), 0.5);
        sink.position = 0.75;
        assert_eq!(p.follow(1, true, &mut sink), 0.75);
        assert_eq!(p.follow(1, false, &mut sink), 0.75); // not showing: unchanged
        assert_eq!(p.key, -1);
    }

    #[test]
    fn the_drop_target_is_the_granulizer_group() {
        // tests/GranDrop165Tests.inc: the window's drop target
        assert!(plugin_window_takes_sample(InstrumentKind::Granulizer));
        assert!(!plugin_window_takes_sample(InstrumentKind::Sampler));
        assert!(!plugin_window_takes_sample(InstrumentKind::Harmor));
        for ext in ["wav", ".WAV", "aif", "aiff", "flac", "ogg", "mp3", "wv"] {
            assert!(samplefiles::is_sample_extension(ext), "{ext}");
        }
        assert!(!samplefiles::is_sample_extension("mid"));
        assert!(!samplefiles::is_sample_extension("flp"));
        assert!(!samplefiles::is_sample_extension("mp4"));
        let mut d = ChannelDef { instrument: InstrumentKind::Granulizer, ..Default::default() };
        assert!(drop_sample(&mut d, "/samples/kick.wav"));
        assert_eq!(d.sample_path, "/samples/kick.wav");
        assert!(!drop_sample(&mut d, "/samples/song.flp"));
        assert_eq!(d.sample_path, "/samples/kick.wav"); // unchanged
        let mut s = ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() };
        assert!(!drop_sample(&mut s, "/samples/kick.wav"));
        assert!(s.sample_path.is_empty());
    }

    #[test]
    fn loading_a_sample_sets_the_path_or_warns() {
        struct Lib(bool);
        impl SampleSource for Lib {
            fn load(&mut self, path: &str) -> Option<SampleInfo> {
                if self.0 {
                    Some(SampleInfo { frames: 10, sample_rate: 44100.0, ..Default::default() })
                } else {
                    let _ = path;
                    None
                }
            }
        }
        let mut d = ChannelDef { instrument: InstrumentKind::Granulizer, sample_path: "/old.wav".into(), ..Default::default() };
        assert!(load_granulizer_sample(&mut d, &mut Lib(true), "/x/kick.wav").is_ok());
        assert_eq!(d.sample_path, "/x/kick.wav");
        let err = load_granulizer_sample(&mut d, &mut Lib(false), "/x/bad.wav").unwrap_err();
        assert_eq!(err, "Could not read bad.wav");
        assert_eq!(d.sample_path, "/x/kick.wav"); // unchanged on failure
        let mut s = ChannelDef::default();
        assert!(load_granulizer_sample(&mut s, &mut Lib(true), "/x/k.wav").is_err());
        assert!(s.sample_path.is_empty());
    }

    #[test]
    fn sample_info_helpers() {
        let s = SampleInfo { frames: 44100, sample_rate: 44100.0, channels: 2, loop_start: 10, loop_end: 20, ..Default::default() };
        assert!(s.is_stereo());
        assert!((s.seconds() - 1.0).abs() < 1e-9);
        assert!(s.has_loop());
        assert_eq!(SampleInfo { loop_start: -1, loop_end: -1, ..s.clone() }.has_loop(), false);
        assert_eq!(SampleInfo { loop_start: 10, loop_end: 10, ..s.clone() }.has_loop(), false);
        assert_eq!(SampleInfo { loop_start: -1, loop_end: 10, ..s.clone() }.has_loop(), false);
        assert_eq!(SampleInfo { sample_rate: 0.0, frames: 10, ..Default::default() }.seconds(), 10.0);
        // one channel is mono, and the mapped flag passes through
        assert!(!SampleInfo { channels: 1, ..s.clone() }.is_stereo());
        assert!(!SampleInfo { mapped: false, ..s.clone() }.is_mapped());
        assert!(SampleInfo { mapped: true, ..s.clone() }.is_mapped());
    }
}
