//! The short export form, the export job's planning, the live-plugin hold and the stem plan.
//! Slice of `src/engine/Exporter.{h,cpp}`: `ExportSettings`, `ExportSettings::to_options`,
//! `export_extension`, `ExportJob`, `LiveExportHold`, `StemPass` and `planStemExport`.
//!
//! Boundary: C++ renders through the full `AudioEngine` (plugin hosting, device bounce). Here that engine is the
//! [`OfflineRenderer`] trait — the caller supplies the real engine; this module owns everything before and after a
//! render (which song/files, the hold's lend/claim rules, tail/channel/normalise post-processing, exact frames,
//! the one-pass stem decision). No production renderer is included: `lynx-engine` has no offline-render entry point
//! yet, so the app wires its engine to the trait when it lands one.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::meter::PPQ;
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::song::Song;

use crate::export_options::{
    DitherMode, Format as FileFormat, Options, Range, Stems, TailMode, apply_tail, clamped, extension as options_extension,
    formats_of, normalize_gain, section_base_name, section_options, stem_file_name, to_channels,
};
use crate::export_song::{
    current_stem_song, current_track, export_sections, exports_sections, includes_current_stem, make_channel_stem_song,
    make_render_song, make_section_song, stem_channels, stem_tracks_only,
};
use crate::stem_mixer::{StemMixer, StemTap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    Wav16,
    #[default]
    Wav24,
    Wav32Float,
    Flac24,
    Ogg,
}

/// The short form used by the command line, the self-test and "Render to audio".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportSettings {
    pub format: Format,
    pub sample_rate: f64,
    /// false = current pattern only
    pub whole_song: bool,
    /// maximum tail; stops earlier when the sound ends
    pub tail_seconds: f64,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self { format: Format::Wav24, sample_rate: 44100.0, whole_song: true, tail_seconds: 6.0 }
    }
}

impl ExportSettings {
    /// The full Export-window options this short form asks for.
    pub fn to_options(&self) -> Options {
        let mut o = Options::default();
        match self.format {
            Format::Wav16 => {
                o.format = FileFormat::Wav;
                o.wav_bits = 16;
            }
            Format::Wav24 => {
                o.format = FileFormat::Wav;
                o.wav_bits = 24;
            }
            Format::Wav32Float => {
                o.format = FileFormat::Wav;
                o.wav_bits = 32;
            }
            Format::Flac24 => {
                o.format = FileFormat::Flac;
                o.flac_bits = 24;
                o.flac_level = 0;
            }
            Format::Ogg => {
                o.format = FileFormat::Ogg;
                o.ogg_kbps = 256;
            }
        }
        // as LYNX always did: 16-bit WAV is dithered, everything else is not
        o.dither = if self.format == Format::Wav16 { DitherMode::Shaped } else { DitherMode::None };
        o.sample_rate = self.sample_rate;
        o.range = if self.whole_song { Range::Song } else { Range::Pattern };
        o.tail = TailMode::Leave;
        o.max_tail_seconds = self.tail_seconds;
        o
    }
}

/// File extension (with dot) for the format.
pub fn export_extension(format: Format) -> &'static str {
    match format {
        Format::Flac24 => ".flac",
        Format::Ogg => ".ogg",
        _ => ".wav",
    }
}

/// Whether every format the options ask for can be written on this machine: M4A needs a system AAC encoder
/// (`aac_available` / `aac_reason`; the encoder itself is the app's). Port of `formatsWritable`.
pub fn formats_writable(o: &Options, aac_available: bool, aac_reason: &str) -> Result<(), String> {
    for f in formats_of(o) {
        if f == FileFormat::Aac && !aac_available {
            return Err(aac_reason.to_owned());
        }
    }
    Ok(())
}

/// Whether an export may replace `target`: nothing there, or a file (a directory, or a file another program holds
/// open, no). Port of `canReplace` (round 162, issue #9).
pub fn can_replace(target: &std::path::Path) -> bool {
    match std::fs::metadata(target) {
        Err(_) => true,
        Ok(m) if m.is_dir() => false,
        Ok(_) => std::fs::OpenOptions::new().write(true).open(target).is_ok(),
    }
}

/// The message for a target another program holds open. Port of `inUseMessage` (the UI translates the English).
pub fn in_use_message(file_name: &str) -> String {
    format!(
        "\"{file_name}\" is in use by another program (a media player, or a preview). Close it, or export with another name."
    )
}

/// The index of `kbps` in the encoder's quality options (else the third from the end, at least 0).
/// Port of `oggQualityIndex` (`quality_options` = the options' integer values).
pub fn ogg_quality_index(quality_options: &[i32], kbps: i32) -> usize {
    if let Some(i) = quality_options.iter().position(|v| *v == kbps) {
        return i;
    }
    (quality_options.len() as i32 - 3).max(0) as usize
}

/// The tail's length in ticks for the render of `song`: the music's ticks (all loops) and one pass's.
pub fn tail_ticks_for(song: &Song, o: &Options) -> (i64, i64, i64) {
    let (_copy, music_ticks, loop_ticks) = make_render_song(song, o, 0);
    let seconds = tail_seconds_for(o);
    let tail = (seconds * song.tempo_at(music_ticks as f64) * PPQ as f64 / 60.0) as i64;
    (tail, music_ticks, loop_ticks)
}

/// The tail's seconds: none when the tail is cut.
pub fn tail_seconds_for(o: &Options) -> f64 {
    if o.tail == TailMode::Cut { 0.0 } else { o.max_tail_seconds }
}

/// Seconds the export of `song` lasts (the music, all loops; no tail).
pub fn export_music_seconds(song: &Song, options: &Options) -> f64 {
    let (copy, music_ticks, _loop_ticks) = make_render_song(song, options, 0);
    copy.seconds_for_ticks(music_ticks)
}

impl Options {
    /// The options of a real-time bounce through the audio device (it plays at `device_rate`).
    pub fn realtime(self, device_rate: f64) -> Options {
        let mut o = self;
        if device_rate > 0.0 {
            o.sample_rate = device_rate;
        }
        if o.range == Range::Pattern {
            o.range = Range::Song;
        }
        o.loops = 1;
        o.stems = Stems::None;
        o.master_effects = true;
        o.insert_effects = true;
        o.hq_all_plugins = false; // (the playback quality: what you hear)
        o.plugin_warm_up = false; // (the plugins are already running)
        o.disable_max_polyphony = false;
        o
    }
}

// --- the AudioEngine boundary ---------------------------------------------------------------

/// One offline render's samples (stereo; `right` may be empty for a mono render).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderedAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl RenderedAudio {
    pub fn peak(&self) -> f32 {
        self.left.iter().chain(self.right.iter()).fold(0.0f32, |m, v| m.max(v.abs()))
    }
    pub fn frames(&self) -> i64 {
        self.left.len() as i64
    }
}

/// One shared render with insert taps (the one-pass stem pass's input): the Master's own channels and, per
/// requested insert in order, that insert's tapped output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TappedAudio {
    pub master: RenderedAudio,
    /// taps[k] is the output of `tracks[k]` (None = the engine had no tap for it).
    pub tracks: Vec<i32>,
    pub taps: Vec<Option<RenderedAudio>>,
}

/// The documented AudioEngine boundary: what an export needs from the full engine and nothing else.
/// `progress(0..1)` returning false cancels; a cancelled or failed render is `Err` (the caller gets the reason,
/// and no samples). The engine renders `song` as given — [`ExportJob`] hands it the render song it built.
pub trait OfflineRenderer {
    fn render(
        &mut self,
        song: &Song,
        options: &Options,
        progress: &mut dyn FnMut(f64) -> bool,
    ) -> Result<RenderedAudio, String>;
    /// The same song once, with the outputs of `tracks` tapped (StemPass). Same contract as `render`.
    fn render_taps(
        &mut self,
        song: &Song,
        options: &Options,
        tracks: &[i32],
        progress: &mut dyn FnMut(f64) -> bool,
    ) -> Result<TappedAudio, String>;
}

/// What an [`ExportJob`] run wrote: one entry per output file (the render's samples post-processed once, shared),
/// plus the job's totals. Writing the samples to each file is the caller's (the file writer is the app's).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportOutcome {
    pub files: Vec<String>,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub peak: f32,
    pub written_frames: i64,
    pub music_seconds: f64,
}

/// The files of an export: `output`, then the same stem per extra format (`moreFormats`), in window order.
pub fn sibling_outputs(output: &str, options: &Options) -> Vec<String> {
    let (dir, stem) = match output.rfind(['/', '\\']) {
        Some(i) => (&output[..=i], &output[i + 1..]),
        None => ("", output),
    };
    let base = match stem.rfind('.') {
        Some(i) => &stem[..i],
        None => stem,
    };
    formats_of(options)
        .iter()
        .map(|f| format!("{dir}{base}{}", options_extension(*f)))
        .collect()
}

/// "Record <insert> to" of an insert (addStemItems): its absolute path, or "" when it has none.
fn record_to_file(song: &Song, t: i32) -> String {
    if t <= 0 || t >= song.mixer.size() as i32 {
        return String::new();
    }
    let p = &song.mixer[t as usize].record_to;
    if !p.is_empty() && (p.starts_with('/') || p.contains(":\\")) {
        p.clone()
    } else {
        String::new()
    }
}

fn with_extension(path: &str, ext: &str) -> String {
    match path.rfind('.') {
        Some(i) if !path[..i].contains(['/', '\\']) || i > path.rfind(['/', '\\']).unwrap_or(0) => {
            format!("{}{ext}", &path[..i])
        }
        _ => format!("{path}{ext}"),
    }
}

fn sibling_file(base: &str, name: &str) -> String {
    match base.rfind(['/', '\\']) {
        Some(i) => format!("{}{name}", &base[..=i]),
        None => name.to_owned(),
    }
}

fn base_name(base: &str) -> &str {
    let stem = match base.rfind(['/', '\\']) {
        Some(i) => &base[i + 1..],
        None => base,
    };
    match stem.rfind('.') {
        Some(i) => &stem[..i],
        None => stem,
    }
}

/// Whether the song hosts plugins (a plugin or Patcher channel, or such an effect): only then is a live hold useful.
/// Port of `songHostsPlugins`.
pub fn song_hosts_plugins(song: &Song) -> bool {
    if song.channels.iter().any(|c| c.instrument == InstrumentKind::Plugin || c.instrument == InstrumentKind::Patcher) {
        return true;
    }
    song.mixer.iter().any(|m| {
        m.effects.iter().any(|fx| fx.kind == EffectKind::Plugin || fx.kind == EffectKind::Patcher)
    })
}

// --- LiveExportHold ---------------------------------------------------------------------------

/// A live plugin instance the hold lent to an export (its state as it was, restored on release).
#[derive(Clone, Debug, PartialEq)]
pub struct LentUnit {
    pub key: String,
    pub sample_rate: f64,
    pub state: Vec<u8>,
}

/// Why a unit cannot be lent (the C++ hold makes its own instance instead).
#[derive(Clone, Debug, PartialEq)]
pub struct LendSpec {
    pub key: String,
    /// The plugin crashed (or will not run): never lent (Exporter.h: a crashed one).
    pub crashed: bool,
    /// Whether the plugin takes the export's sample rate.
    pub takes_rate: bool,
    /// A Patcher's rate when the Patcher hosts plugins: lent only at that rate.
    pub patcher_rate: Option<f64>,
}

/// The hold on the live engine (round 190jb): while open, playback is stopped and one job at a time may render
/// with the live engine's hosted-plugin instances. Planning state only — the lending itself is the engine's
/// (`setLiveUnits` in C++); this decides claim/lend/refuse and remembers what to restore.
pub struct LiveExportHold {
    lent: Vec<LentUnit>,
    claimed: bool,
    refusal: String,
    playback_stopped: bool,
}

impl LiveExportHold {
    /// `None` when the live engine cannot be held (recording, a real-time export, no live engine).
    pub fn open(can_hold: bool) -> Option<Self> {
        if can_hold {
            Some(Self { lent: Vec::new(), claimed: false, refusal: String::new(), playback_stopped: true })
        } else {
            None
        }
    }

    pub fn is_open(&self) -> bool {
        self.playback_stopped
    }
    pub fn lent_plugins(&self) -> usize {
        self.lent.len()
    }
    pub fn lent(&self) -> &[LentUnit] {
        &self.lent
    }
    pub fn last_refusal(&self) -> &str {
        &self.refusal
    }
    pub fn claimed(&self) -> bool {
        self.claimed
    }

    /// One job at a time renders with the lent units.
    pub fn claim(&mut self) -> bool {
        if self.claimed {
            return false;
        }
        self.claimed = true;
        true
    }
    pub fn unclaim(&mut self) {
        self.claimed = false;
    }

    /// Lend `spec`'s live instance at `sample_rate` (state kept for the restore), or refuse with the reason.
    pub fn lend(&mut self, spec: &LendSpec, sample_rate: f64, state: Vec<u8>) -> Option<LentUnit> {
        let refuse = |h: &mut Self, why: String| {
            h.refusal = why;
            None
        };
        if spec.crashed {
            return refuse(self, format!("{}: crashed", spec.key));
        }
        if !spec.takes_rate {
            return refuse(self, format!("{}: refuses {sample_rate} Hz", spec.key));
        }
        if let Some(r) = spec.patcher_rate {
            if r != sample_rate {
                return refuse(self, format!("{}: a Patcher at {r} Hz", spec.key));
            }
        }
        let unit = LentUnit { key: spec.key.clone(), sample_rate, state };
        self.lent.push(unit.clone());
        Some(unit)
    }

    /// The hold ends: every lent unit gets its rate and state back and playback resumes.
    /// Returns the units to restore, in lend order.
    pub fn release(&mut self) -> Vec<LentUnit> {
        self.playback_stopped = false;
        self.claimed = false;
        std::mem::take(&mut self.lent)
    }
}

// --- ExportJob --------------------------------------------------------------------------------

/// An export of one song to one output (one render, every ticked format from it).
///
/// Planning mirrors ExportJob: the constructor builds the render song (range, loops, tail placeholder, the
/// effects/polyphony switches) and the music length; `run` renders it through the [`OfflineRenderer`] boundary
/// and post-processes (channel choice, normalise, tail, exact frames) exactly once.
pub struct ExportJob {
    song: Song,
    options: Options,
    output: String,
    extra_data: bool,
    exact_frames: i64,
    pub notice: String,
    pub info: String,
    music_seconds: f64,
    peak: f32,
    written_frames: i64,
}

impl ExportJob {
    /// A real-time bounce's job is planned from the live song: same planning, `options.realtime`'s changes.
    pub fn new(song: Song, options: Options, output: String) -> Self {
        let options = clamped(options); // (the C++ ExportJob constructor clamps)
        let (render, music_ticks, _loop_ticks) = make_render_song(&song, &options, 0);
        let seconds = render.seconds_for_ticks(music_ticks);
        Self {
            song: render,
            options,
            output,
            extra_data: false,
            exact_frames: 0,
            notice: String::new(),
            info: String::new(),
            music_seconds: seconds,
            peak: 0.0,
            written_frames: 0,
        }
    }

    pub fn from_settings(song: &Song, settings: &ExportSettings, output: String) -> Self {
        Self::new(song.clone(), settings.to_options(), output)
    }

    /// The render song (what the engine is handed).
    pub fn song(&self) -> &Song {
        &self.song
    }
    pub fn options(&self) -> &Options {
        &self.options
    }
    pub fn output(&self) -> &str {
        &self.output
    }
    pub fn outputs(&self) -> Vec<String> {
        sibling_outputs(&self.output, &self.options)
    }
    pub fn music_seconds(&self) -> f64 {
        self.music_seconds
    }
    pub fn peak(&self) -> f32 {
        self.peak
    }
    pub fn written_frames(&self) -> i64 {
        self.written_frames
    }
    /// FL's WAV extra data on/off for this job's files (user exports on, LYNX's own renders off).
    pub fn set_extra_data(&mut self, on: bool) {
        self.extra_data = on;
    }
    pub fn extra_data(&self) -> bool {
        self.extra_data
    }
    /// Exactly `frames` samples in the file (music, then tail, padded with silence): the stem pass's length rule.
    pub fn set_exact_frames(&mut self, frames: i64) {
        self.exact_frames = frames;
    }
    pub fn exact_frames(&self) -> i64 {
        self.exact_frames
    }
    /// The music's frames at the options' rate (the tail cut/wrap point).
    pub fn loop_frames(&self) -> i64 {
        (self.music_seconds * self.options.sample_rate) as i64
    }

    /// Render once and post-process. On error/cancel nothing is produced (the caller deletes any partial file).
    pub fn run(
        &mut self,
        renderer: &mut dyn OfflineRenderer,
        progress: &mut dyn FnMut(f64) -> bool,
    ) -> Result<ExportOutcome, String> {
        let mut audio = renderer.render(&self.song, &self.options, progress)?;
        if audio.right.is_empty() {
            audio.right = vec![0.0; audio.left.len()];
        }
        let frames = audio.frames();
        to_channels(&mut audio.left, &audio.right.clone(), self.options.channels);
        if self.options.normalize {
            let g = normalize_gain(audio.peak());
            for v in audio.left.iter_mut().chain(audio.right.iter_mut()) {
                *v *= g;
            }
        }
        // the tail: cut/wrap at the music's end (leave keeps the render as it is)
        let loop_frames = if self.options.tail == TailMode::Leave { frames } else { self.loop_frames() };
        apply_tail(&mut audio.left, &mut audio.right, loop_frames, self.options.tail);
        if self.exact_frames > 0 {
            audio.left.resize(self.exact_frames as usize, 0.0);
            audio.right.resize(self.exact_frames as usize, 0.0);
        }
        let channel_count = crate::export_options::channel_count(self.options.channels);
        if channel_count == 1 {
            audio.right.clear();
        }
        self.peak = audio.peak();
        self.written_frames = audio.frames();
        Ok(ExportOutcome {
            files: self.outputs(),
            left: audio.left,
            right: audio.right,
            peak: self.peak,
            written_frames: self.written_frames,
            music_seconds: self.music_seconds,
        })
    }
}

// --- StemPlan / StemPass ----------------------------------------------------------------------

/// One render set of a stem export: a song with its options (the song, or one marker section of it).
#[derive(Clone, Debug)]
pub struct StemSet {
    pub song: Song,
    pub options: Options,
    /// Every file of the set has the mix's length (the tail left to ring; round 190gh).
    pub same_length: bool,
}

/// One file of a stem export, in write order.
#[derive(Clone, Debug)]
pub struct StemItem {
    pub name: String,
    pub file: String,
    pub set: usize,
    /// The set's insert whose stem this is; 0 = the set's song itself (the mix); −1 = a channel stem.
    pub track: i32,
    /// What this item's own render plays (the bounce / channel-stem / section song).
    pub song: Song,
    pub options: Options,
}

/// The files of an export with stems or sections, before any rendering (planStemExport).
#[derive(Clone, Debug, Default)]
pub struct StemPlan {
    pub sets: Vec<StemSet>,
    pub items: Vec<StemItem>,
    pub sectioned: bool,
}

fn add_stem_items(
    plan: &mut StemPlan,
    set: usize,
    from: &Song,
    o: &Options,
    base: &str,
    only_tracks: &[i32],
    prefix: &str,
) {
    let ext = options_extension(o.format);
    let base_name = base_name(base);
    // a "$track" name two inserts share gets "_2" (one file would overwrite the other; round 190ri)
    let file_for = |plan: &StemPlan, number: i32, name: &str| -> String {
        let mut f = sibling_file(base, &stem_file_name(base_name, number, name, ext));
        let mut n = 2;
        while plan.items.iter().any(|i| i.file == f) {
            f = sibling_file(base, &format!("{}_{n}{ext}", stem_file_name(base_name, number, name, "")));
            n += 1;
        }
        f
    };

    if o.stems_include_master {
        let file = if crate::export_naming::has_stem_wildcard(base_name) {
            file_for(plan, 0, "Master")
        } else {
            base.to_owned()
        };
        plan.items.push(StemItem {
            name: format!("{prefix}Master"),
            file,
            set,
            track: 0,
            song: from.clone(),
            options: o.clone(),
        });
    }

    if includes_current_stem(from, o) {
        let c = current_track(from);
        plan.items.push(StemItem {
            name: format!("{prefix}Current"),
            file: file_for(plan, c, &from.mixer[c as usize].name),
            set,
            track: -1,
            song: current_stem_song(from, o.current_source),
            options: o.clone(),
        });
    }

    if o.stems == Stems::Channels || o.stems == Stems::ChannelsDry {
        for c in stem_channels(from, o.range) {
            plan.items.push(StemItem {
                name: format!("{prefix}{}", from.channels[c as usize].name),
                file: file_for(plan, c + 1, &from.channels[c as usize].name),
                set,
                track: -1,
                song: make_channel_stem_song(from, c, o.stems == Stems::ChannelsDry),
                options: o.clone(),
            });
        }
    } else {
        for t in stem_tracks_only(from, only_tracks) {
            let recorded = if !only_tracks.is_empty() { record_to_file(from, t) } else { String::new() };
            let file = if !recorded.is_empty() {
                with_extension(&recorded, ext)
            } else {
                file_for(plan, t, &from.mixer[t as usize].name)
            };
            plan.items.push(StemItem {
                name: format!("{prefix}{}", from.mixer[t as usize].name),
                file,
                set,
                track: t,
                song: Song::make_bounce_song(from, t),
                options: o.clone(),
            });
        }
    }
}

/// The files an export with `options` writes (the Export window, "Render armed tracks", --stemexport), in order.
/// `only_tracks` empty = every insert with sound.
pub fn plan_stem_export(song: &Song, options: &Options, base: &str, only_tracks: &[i32]) -> StemPlan {
    let mut plan = StemPlan::default();
    if exports_sections(song, options) {
        plan.sectioned = true;
        let each = section_options(options.clone());
        let sections = export_sections(song, options);
        let count = sections.len() as i32;
        for (i, section) in sections.iter().enumerate() {
            let name = section_base_name(base_name(base), i as i32 + 1, count, &section.name);
            let file = sibling_file(base, &format!("{name}{}", options_extension(each.format)));
            let part = make_section_song(song, section);
            plan.sets.push(StemSet {
                same_length: each.stems != Stems::None && each.tail == TailMode::Leave,
                song: part.clone(),
                options: each.clone(),
            });
            let set = plan.sets.len() - 1;
            if each.stems == Stems::None {
                plan.items.push(StemItem {
                    name: section.name.clone(),
                    file,
                    set,
                    track: 0,
                    song: part,
                    options: each.clone(),
                });
            } else {
                add_stem_items(&mut plan, set, &part, &each, &file, only_tracks, &format!("{}: ", section.name));
            }
        }
        return plan;
    }
    plan.sets.push(StemSet { song: song.clone(), options: options.clone(), same_length: options.tail == TailMode::Leave });
    add_stem_items(&mut plan, 0, song, options, base, only_tracks, "");
    plan
}

/// One-pass stem pass decision for one target (StemPass::Result): made in the shared render, rendered alone, or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemResult {
    Separate,
    Written,
    Failed,
}

/// What a stem export run did. Port of `StemRunStats`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemRunStats {
    /// renders shared, files made by them, files rendered alone
    pub passes: i32,
    pub in_pass: i32,
    pub alone: i32,
    /// making the engines (plugins), and rendering + writing
    pub make_ms: f64,
    pub render_ms: f64,
    /// why files were rendered alone
    pub why: Vec<String>,
}

/// One target of a [`StemPass`]: an insert (its stem), or 0 = the song's own mix.
#[derive(Clone, Debug, PartialEq)]
pub struct StemTarget {
    pub track: i32,
    pub file: String,
}

/// The one-render stem pass (round 190gj): one engine plays the song once, every insert a stem needs is tapped,
/// and each file is made from what that stem's own render would put out ([`StemTap`] + [`StemMixer`]). A target
/// whose tap plan is not ok is left to its own render ([`StemResult::Separate`]).
pub struct StemPass {
    song: Song,
    options: Options,
    targets: Vec<StemTarget>,
    taps: Vec<StemTap>,
    pub same_length: bool,
    mix_length: i64,
    pub extra_data: bool,
    results: Vec<StemResult>,
    errors: Vec<String>,
    peaks: Vec<f32>,
    whys: Vec<String>,
}

impl StemPass {
    /// `taps[i]` plans target i (from the caller's PDC/audible planning, [`crate::stem_mixer`] consumes it).
    /// `mix_length` < 0 = unknown yet (learned from the render when `same_length`).
    pub fn new(song: Song, options: Options, targets: Vec<StemTarget>, taps: Vec<StemTap>, same_length: bool, mix_length: i64) -> Self {
        let n = targets.len();
        Self {
            song,
            options,
            targets,
            taps,
            same_length,
            mix_length,
            extra_data: false,
            results: vec![StemResult::Separate; n],
            errors: vec![String::new(); n],
            peaks: vec![0.0; n],
            whys: vec![String::new(); n],
        }
    }

    pub fn set_extra_data(&mut self, on: bool) {
        self.extra_data = on;
    }
    pub fn size(&self) -> usize {
        self.targets.len()
    }
    pub fn result(&self, i: usize) -> StemResult {
        self.results.get(i).copied().unwrap_or(StemResult::Failed)
    }
    pub fn error(&self, i: usize) -> &str {
        self.errors.get(i).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn why_separate(&self, i: usize) -> &str {
        self.whys.get(i).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn peak(&self, i: usize) -> f32 {
        self.peaks.get(i).copied().unwrap_or(0.0)
    }
    pub fn mix_length(&self) -> i64 {
        self.mix_length
    }
    /// Whether this pass's render is the song's own mix (no solos: a soloed song's shared render is not its mix).
    pub fn renders_the_mix(&self) -> bool {
        !self.song.mixer.iter().any(|t| t.solo)
    }
    pub fn outputs(&self) -> Vec<String> {
        self.targets.iter().map(|t| t.file.clone()).collect()
    }

    /// The one shared render. Written files' samples are returned per target (the caller writes them);
    /// `Err` = cancelled, or the render could not start.
    pub fn run(
        &mut self,
        renderer: &mut dyn OfflineRenderer,
        progress: &mut dyn FnMut(f64) -> bool,
    ) -> Result<Vec<Option<RenderedAudio>>, String> {
        // targets the tap plan cannot make exactly are rendered alone by the caller (before any render)
        let mut want: Vec<i32> = Vec::new();
        for (i, t) in self.targets.iter().enumerate() {
            let tap = self.taps.get(i);
            if t.track == 0 {
                if self.renders_the_mix() {
                    // the mix itself is a target of the shared render
                    continue;
                }
                self.whys[i] = "a solo in the shared render".to_owned();
                continue;
            }
            match tap {
                Some(tap) if tap.ok => {
                    if !want.contains(&t.track) {
                        want.push(t.track);
                    }
                }
                _ => {
                    self.whys[i] = tap.map(|t| t.why.clone()).unwrap_or_else(|| "no tap plan".to_owned());
                }
            }
        }
        let tapped = renderer.render_taps(&self.song, &self.options, &want, progress)?;
        if self.mix_length < 0 {
            self.mix_length = tapped.master.frames();
        }
        let mut out: Vec<Option<RenderedAudio>> = vec![None; self.targets.len()];
        for (i, t) in self.targets.iter().enumerate() {
            if t.track == 0 {
                if !self.renders_the_mix() {
                    continue;
                }
                let mut audio = tapped.master.clone();
                if self.same_length && self.mix_length > audio.frames() {
                    audio.left.resize(self.mix_length as usize, 0.0);
                    audio.right.resize(self.mix_length as usize, 0.0);
                }
                self.peaks[i] = audio.peak();
                self.results[i] = StemResult::Written;
                out[i] = Some(audio);
                continue;
            }
            let Some(tap) = self.taps.get(i).filter(|t| t.ok) else { continue };
            let mut mixer = StemMixer::new(tap.clone());
            let n = tapped.master.frames().max(0) as usize;
            let (mut ol, mut or) = (vec![0.0f32; n], vec![0.0f32; n]);
            let tap_l: Vec<Option<&[f32]>> = tap
                .inputs
                .iter()
                .map(|input| {
                    tapped
                        .tracks
                        .iter()
                        .position(|u| *u == input.track)
                        .and_then(|k| tapped.taps.get(k).and_then(|a| a.as_ref()))
                        .map(|a| a.left.as_slice())
                })
                .collect();
            let tap_r: Vec<Option<&[f32]>> = tap
                .inputs
                .iter()
                .map(|input| {
                    tapped
                        .tracks
                        .iter()
                        .position(|u| *u == input.track)
                        .and_then(|k| tapped.taps.get(k).and_then(|a| a.as_ref()))
                        .map(|a| a.right.as_slice())
                })
                .collect();
            mixer.mix(
                Some(&tapped.master.left),
                Some(&tapped.master.right),
                &tap_l,
                &tap_r,
                &mut ol,
                &mut or,
            );
            let mut audio = RenderedAudio { left: ol, right: or };
            // the stem render's PDC trim removes its latency (StemTap.latency)
            if tap.latency > 0 && (audio.frames() as usize) > tap.latency as usize {
                audio.left.drain(..tap.latency as usize);
                audio.right.drain(..tap.latency as usize);
            }
            if self.same_length && self.mix_length > audio.frames() {
                audio.left.resize(self.mix_length as usize, 0.0);
                audio.right.resize(self.mix_length as usize, 0.0);
            }
            self.peaks[i] = audio.peak();
            self.results[i] = StemResult::Written;
            out[i] = Some(audio);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::EffectSlot;

    #[test]
    fn formats_writable_needs_the_aac_encoder() {
        assert!(formats_writable(&Options::default(), false, "no AAC encoder").is_ok());
        let aac = Options { format: FileFormat::Aac, ..Options::default() };
        assert_eq!(formats_writable(&aac, false, "no AAC encoder"), Err("no AAC encoder".to_owned()));
        assert!(formats_writable(&aac, true, "no AAC encoder").is_ok());
        // a format asked for through "more formats" counts too
        let more = Options { more_formats: 1u32 << FileFormat::Aac as i32, ..Options::default() };
        assert!(formats_writable(&more, false, "x").is_err());
    }

    #[test]
    fn target_replacement_and_messages() {
        let dir = std::env::temp_dir();
        let missing = dir.join(format!("lynx-missing-{}.wav", std::process::id()));
        assert!(can_replace(&missing)); // nothing there
        assert!(!can_replace(&dir)); // a directory
        let file = dir.join(format!("lynx-can-replace-{}.wav", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        assert!(can_replace(&file));
        std::fs::remove_file(&file).ok();
        assert_eq!(
            in_use_message("Song.wav"),
            "\"Song.wav\" is in use by another program (a media player, or a preview). Close it, or export with another name."
        );
    }

    #[test]
    fn ogg_quality_index_follows_the_encoder_options() {
        let options = [64, 96, 128, 192, 256, 320];
        assert_eq!(ogg_quality_index(&options, 256), 4);
        assert_eq!(ogg_quality_index(&options, 100), 3); // third from the end
        assert_eq!(ogg_quality_index(&[128], 128), 0);
        assert_eq!(ogg_quality_index(&[128], 64), 0);
        assert_eq!(ogg_quality_index(&[], 256), 0);
    }

    #[test]
    fn song_hosts_plugins_scans_channels_and_effects() {
        let mut song = Song::make_default();
        assert!(!song_hosts_plugins(&song));
        song.channels.edit()[0].instrument = InstrumentKind::Plugin;
        assert!(song_hosts_plugins(&song));
        song.channels.edit()[0].instrument = InstrumentKind::Kick;
        assert!(!song_hosts_plugins(&song));
        song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::Patcher, ..EffectSlot::default() });
        assert!(song_hosts_plugins(&song));
        song.mixer.edit()[0].effects.clear();
        song.mixer.edit()[2].effects.push(EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() });
        assert!(song_hosts_plugins(&song));
    }

    #[test]
    fn export_job_clamps_its_options() {
        let o = Options { wav_bits: 7, loops: 99, ..Options::default() };
        let job = ExportJob::new(Song::make_default(), o, "/out/x.wav".into());
        assert_eq!(job.options().wav_bits, 24);
        assert_eq!(job.options().loops, 16);
        let stats = StemRunStats::default();
        assert_eq!((stats.passes, stats.in_pass, stats.alone), (0, 0, 0));
        assert!(stats.why.is_empty() && stats.make_ms == 0.0 && stats.render_ms == 0.0);
    }

    #[test]
    fn settings_to_options() {
        let s = ExportSettings { format: Format::Wav16, sample_rate: 48000.0, whole_song: false, tail_seconds: 2.5 };
        let o = s.to_options();
        assert_eq!(o.format, FileFormat::Wav);
        assert_eq!(o.wav_bits, 16);
        assert_eq!(o.dither, DitherMode::Shaped);
        assert_eq!(o.sample_rate, 48000.0);
        assert_eq!(o.range, Range::Pattern);
        assert_eq!(o.tail, TailMode::Leave);
        assert_eq!(o.max_tail_seconds, 2.5);

        let flac = ExportSettings { format: Format::Flac24, ..ExportSettings::default() }.to_options();
        assert_eq!(flac.format, FileFormat::Flac);
        assert_eq!(flac.flac_bits, 24);
        assert_eq!(flac.flac_level, 0);
        assert_eq!(flac.dither, DitherMode::None);
        assert_eq!(flac.range, Range::Song);

        let ogg = ExportSettings { format: Format::Ogg, ..ExportSettings::default() }.to_options();
        assert_eq!(ogg.format, FileFormat::Ogg);
        assert_eq!(ogg.ogg_kbps, 256);
        assert_eq!(ExportSettings { format: Format::Wav32Float, ..ExportSettings::default() }.to_options().wav_bits, 32);
    }

    #[test]
    fn tail_and_music_lengths() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        let o = Options::default();
        assert_eq!(tail_seconds_for(&o), 12.0);
        assert_eq!(tail_seconds_for(&Options { tail: TailMode::Cut, ..Options::default() }), 0.0);
        let (tail, music, lp) = tail_ticks_for(&song, &o);
        assert_eq!(music, lp);
        assert_eq!(tail, (12.0 * 120.0 * PPQ as f64 / 60.0) as i64);
        let cut = Options { tail: TailMode::Cut, ..Options::default() };
        assert_eq!(tail_ticks_for(&song, &cut).0, 0);
        let (copy, music_ticks, _) = make_render_song(&song, &o, 0);
        assert_eq!(export_music_seconds(&song, &o), copy.seconds_for_ticks(music_ticks));
    }

    #[test]
    fn realtime_options() {
        let mut o = Options::default();
        o.range = Range::Pattern;
        o.loops = 4;
        o.stems = Stems::MixerTracks;
        o.hq_all_plugins = true;
        o.plugin_warm_up = true;
        o.disable_max_polyphony = true;
        o.master_effects = false;
        o.insert_effects = false;
        let r = o.realtime(48000.0);
        assert_eq!(r.sample_rate, 48000.0);
        assert_eq!(r.range, Range::Song);
        assert_eq!(r.loops, 1);
        assert_eq!(r.stems, Stems::None);
        assert!(r.master_effects && r.insert_effects);
        assert!(!r.hq_all_plugins && !r.plugin_warm_up && !r.disable_max_polyphony);
        // a device rate of 0 keeps the project's rate
        let kept = Options { sample_rate: 44100.0, ..Options::default() };
        assert_eq!(kept.realtime(0.0).sample_rate, 44100.0);
    }

    #[test]
    fn extensions() {
        assert_eq!(export_extension(Format::Wav24), ".wav");
        assert_eq!(export_extension(Format::Wav16), ".wav");
        assert_eq!(export_extension(Format::Flac24), ".flac");
        assert_eq!(export_extension(Format::Ogg), ".ogg");
    }

    struct FakeRenderer {
        left: Vec<f32>,
        right: Vec<f32>,
        taps: Vec<(i32, Vec<f32>, Vec<f32>)>,
    }

    impl OfflineRenderer for FakeRenderer {
        fn render(
            &mut self,
            _song: &Song,
            _options: &Options,
            progress: &mut dyn FnMut(f64) -> bool,
        ) -> Result<RenderedAudio, String> {
            if !progress(1.0) {
                return Err("cancelled".into());
            }
            Ok(RenderedAudio { left: self.left.clone(), right: self.right.clone() })
        }
        fn render_taps(
            &mut self,
            _song: &Song,
            _options: &Options,
            tracks: &[i32],
            progress: &mut dyn FnMut(f64) -> bool,
        ) -> Result<TappedAudio, String> {
            if !progress(1.0) {
                return Err("cancelled".into());
            }
            Ok(TappedAudio {
                master: RenderedAudio { left: self.left.clone(), right: self.right.clone() },
                tracks: tracks.to_vec(),
                taps: tracks
                    .iter()
                    .map(|t| {
                        self.taps
                            .iter()
                            .find(|(u, _, _)| u == t)
                            .map(|(_, l, r)| RenderedAudio { left: l.clone(), right: r.clone() })
                    })
                    .collect(),
            })
        }
    }

    fn song_with_inserts() -> Song {
        let mut s = Song::make_default();
        // two channels on inserts 1 and 2 (the default song already has channels; just name the inserts)
        if s.mixer.size() > 2 {
            s.mixer.edit()[1].name = "Bass".into();
            s.mixer.edit()[2].name = "Bass".into();
        }
        s
    }

    #[test]
    fn export_job_outputs_and_post_processing() {
        let song = Song::make_default();
        let mut o = Options::default();
        o.more_formats = 1u32 << FileFormat::Mp3 as i32;
        o.tail = TailMode::Cut;
        let mut job = ExportJob::new(song, o, "/out/Song.wav".into());
        assert_eq!(job.outputs(), ["/out/Song.wav", "/out/Song.mp3"]);
        job.set_exact_frames(3);
        let mut r = FakeRenderer { left: vec![0.25, -0.5, 0.125, 0.0], right: vec![0.0; 4], taps: vec![] };
        let out = job.run(&mut r, &mut |_| true).unwrap();
        assert_eq!(out.files.len(), 2);
        assert_eq!(out.left, [0.25, -0.5, 0.125]);
        assert_eq!(out.written_frames, 3);
        assert_eq!(job.peak(), 0.5);
    }

    #[test]
    fn live_hold_claim_and_lend_rules() {
        assert!(LiveExportHold::open(false).is_none());
        let mut hold = LiveExportHold::open(true).unwrap();
        assert!(hold.is_open());
        assert!(hold.claim());
        assert!(!hold.claim());
        hold.unclaim();
        assert!(hold.claim());

        let crashed = LendSpec { key: "Bad".into(), crashed: true, takes_rate: true, patcher_rate: None };
        assert!(hold.lend(&crashed, 48000.0, vec![]).is_none());
        assert!(hold.last_refusal().contains("crashed"));
        let rate = LendSpec { key: "Slow".into(), crashed: false, takes_rate: false, patcher_rate: None };
        assert!(hold.lend(&rate, 48000.0, vec![]).is_none());
        assert!(hold.last_refusal().contains("48000"));
        let patcher = LendSpec { key: "Patch".into(), crashed: false, takes_rate: true, patcher_rate: Some(44100.0) };
        assert!(hold.lend(&patcher, 48000.0, vec![]).is_none());
        let ok = LendSpec { key: "Synth".into(), crashed: false, takes_rate: true, patcher_rate: None };
        assert!(hold.lend(&ok, 48000.0, vec![9]).is_some());
        assert_eq!(hold.lent_plugins(), 1);
        let restored = hold.release();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].state, [9]);
        assert!(!hold.is_open());
        assert_eq!(hold.lent_plugins(), 0);
    }

    #[test]
    fn stem_plan_mixer_tracks_and_dedup() {
        let song = song_with_inserts();
        let mut o = Options::default();
        o.stems = Stems::MixerTracks;
        o.stems_include_master = true;
        let plan = plan_stem_export(&song, &o, "/out/Song.wav", &[]);
        assert!(plan.sectioned == false);
        assert_eq!(plan.sets.len(), 1);
        assert!(plan.items.iter().any(|i| i.track == 0 && i.name == "Master"));
        let tracks: Vec<i32> = plan.items.iter().map(|i| i.track).collect();
        assert!(tracks.contains(&1) && tracks.contains(&2));
        // two inserts named "Bass": their files differ ("_2" on the second)
        let bass: Vec<&StemItem> = plan.items.iter().filter(|i| i.track > 0).collect();
        if bass.len() >= 2 {
            assert_ne!(bass[0].file, bass[1].file);
        }
        assert!(plan.sets[0].same_length); // tail Leave
        // only_tracks restricts to armed inserts
        let armed = plan_stem_export(&song, &o, "/out/Song.wav", &[2]);
        assert!(armed.items.iter().filter(|i| i.track > 0).all(|i| i.track == 2));
    }

    #[test]
    fn stem_pass_one_render_and_separate() {
        use crate::stem_mixer::{StemTap, StemTapInput};
        let mut song = Song::make_default();
        if song.mixer.size() > 2 {
            song.mixer.edit()[1].name = "One".into();
        }
        let mut o = Options::default();
        o.stems = Stems::MixerTracks;
        let targets = vec![
            StemTarget { track: 0, file: "/out/mix.wav".into() },
            StemTarget { track: 1, file: "/out/one.wav".into() },
            StemTarget { track: 2, file: "/out/two.wav".into() },
        ];
        let taps = vec![
            StemTap::default(),
            StemTap { ok: true, why: String::new(), inputs: vec![StemTapInput { track: 1, level: 1.0, delay: 0 }], latency: 0 },
            StemTap { ok: false, why: "a solo in the shared render".into(), inputs: vec![], latency: 0 },
        ];
        let mut pass = StemPass::new(song, o, targets, taps, true, -1);
        let mut r = FakeRenderer {
            left: vec![0.1, 0.2],
            right: vec![0.3, 0.4],
            taps: vec![(1, vec![1.0, 2.0], vec![3.0, 4.0])],
        };
        let outs = pass.run(&mut r, &mut |_| true).unwrap();
        assert_eq!(pass.result(0), StemResult::Written);
        assert_eq!(outs[0].as_ref().unwrap().left, [0.1, 0.2]);
        assert_eq!(pass.result(1), StemResult::Written);
        // master channels + the tapped input at its level
        assert_eq!(outs[1].as_ref().unwrap().left, [1.1, 2.2]);
        assert_eq!(pass.result(2), StemResult::Separate);
        assert!(pass.why_separate(2).contains("solo"));
        assert_eq!(pass.mix_length(), 2);
        assert_eq!(pass.result(99), StemResult::Failed);
    }

    #[test]
    fn current_stem_item() {
        let mut song = Song::make_default();
        if song.mixer.size() > 1 {
            song.mixer.edit()[1].current = true;
            song.mixer.edit()[1].name = "Keys".into();
        }
        let mut o = Options::default();
        o.stems = Stems::MixerTracks;
        o.stems_include_current = true;
        assert!(includes_current_stem(&song, &o));
        let plan = plan_stem_export(&song, &o, "/out/Song.wav", &[]);
        assert!(plan.items.iter().any(|i| i.name == "Current"), "{:?}", plan.items.iter().map(|i| &i.name).collect::<Vec<_>>());
    }
}
