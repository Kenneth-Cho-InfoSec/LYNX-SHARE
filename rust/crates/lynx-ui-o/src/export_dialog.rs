//! Non-drawing decisions of `src/ui/ExportDialog.cpp`: which formats the window offers (AAC only where the system has an
//! encoder), the format / bit depth the name template sees, the naming context the file name resolves from, the folder
//! the export goes to, when the file dialog is skipped, the folders a name with "/" makes, the video's origin and which
//! controls the window shows or enables. Rendering, encoding, the window and its widgets stay with the host.

use lynx_core_f::export_naming::{self, has_folders};
use lynx_core_f::export_options::{
    Format, LastExport, Options, Preset, Range, Stems, clamped, clean_preset_name, extension, format_name,
    same_as_last_file, with_preset, with_preset_renamed, with_single_format, without_preset,
};
use lynx_core_f::quick_render::Result as ConsolidationResult;
use lynx_platform::audio_clipboard::nonexistent_child;
use std::path::{Path, PathBuf};

use crate::file_names::legal_name;
use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerTrack, PatcherDoc};
use lynx_core::song::{ChannelDef, InstrumentKind, PluginRef, Song};

/// How many formats are offered: the six with an AAC encoder, else up to AIFF.
pub fn offered_formats(aac_available: bool) -> i32 {
    if aac_available { 6 } else { 5 }
}

/// The format's index in the list (0 WAV ... 5 M4A).
pub fn format_index(format: Format) -> i32 {
    format as i32
}

/// The format names offered on this system (M4A only when an AAC encoder is available).
pub fn offered_format_names(aac_available: bool) -> Vec<&'static str> {
    const ALL: [Format; 6] = [Format::Wav, Format::Mp3, Format::Ogg, Format::Flac, Format::Aiff, Format::Aac];
    ALL[..offered_formats(aac_available) as usize]
        .iter()
        .map(|&f| format_name(f))
        .collect()
}

/// After the offered list changed: a format no longer offered falls back to WAV, and the "also export" bits above the
/// offered formats are dropped.
pub fn clamp_format_choice(format: Format, more_formats: u32, offered: i32) -> (Format, u32) {
    let format = if format_index(format) >= offered { Format::Wav } else { format };
    (format, more_formats & ((1u32 << offered) - 1))
}

/// `o` without the formats this system cannot write (M4A without an AAC encoder: WAV instead, and no M4A "also"),
/// clamped to valid ranges.
pub fn with_offered_formats(mut o: Options, aac_available: bool) -> Options {
    let (format, more_formats) = clamp_format_choice(o.format, o.more_formats, offered_formats(aac_available));
    o.format = format;
    o.more_formats = more_formats;
    clamped(o)
}

/// A preset's (or the last export's) choices fitted to what the window can take now: `master` cleared, time selection
/// falls back to the whole song when there is no selection, and unsupported formats are dropped.
pub fn fitted_options(mut o: Options, has_selection: bool, aac_available: bool) -> Options {
    o.master = false;
    if o.range == Range::Selection && !has_selection {
        o.range = Range::Song;
    }
    with_offered_formats(o, aac_available)
}

/// The choices a render to an audio clip starts from: `base` (the last clip-render settings or export settings) with
/// what FL's FormShow sets each time.
pub fn clip_render_options(mut o: Options, pattern: bool) -> Options {
    o = with_single_format(o, Format::Wav);
    o.stems = Stems::None;
    o.stems_include_master = false;
    o.loops = 1;
    o.range = if pattern { Range::Pattern } else { Range::Selection };
    o.insert_effects = true;
    o.trim_pdc = true;
    o.save_tempo = false;
    o.show_when_done = false;
    o
}

/// Options for `--demo file.export` (`exportAudioNow`): validates `format`, clamps to a single format, clears stems and
/// sections, and picks Song vs Pattern range.
pub fn export_audio_now_options(
    base: Options,
    format: i32,
    aac_available: bool,
    play_mode_song: bool,
    has_song_content: bool,
) -> Result<Options, &'static str> {
    let fmt = match format {
        0 => Format::Wav,
        1 => Format::Mp3,
        2 => Format::Ogg,
        3 => Format::Flac,
        4 => Format::Aiff,
        5 if aac_available => Format::Aac,
        _ => return Err("That format cannot be written on this system"),
    };
    let mut o = with_single_format(with_offered_formats(base, aac_available), fmt);
    o.stems = Stems::None;
    o.sections = false;
    o.song_sections = false;
    o.range = if play_mode_song && has_song_content { Range::Song } else { Range::Pattern };
    o.show_when_done = false;
    Ok(o)
}

/// Where "Same as last time" writes: the last export's folder, this project's name, and the last format, when that
/// folder still exists.
pub fn same_as_last_target(last: &LastExport, project_name: &str, dir_exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = same_as_last_file(last, project_name);
    if path.is_empty() {
        return None;
    }
    let file = PathBuf::from(path);
    if file.parent().is_some_and(dir_exists) {
        Some(file)
    } else {
        None
    }
}

/// The bit depth box's index for the format (WAV 16 / 24 / 32; FLAC and AIFF 16 / 24).
pub fn depth_index(format: Format, wav_bits: i32, flac_bits: i32, aiff_bits: i32) -> usize {
    match format {
        Format::Flac => usize::from(flac_bits != 16),
        Format::Aiff => usize::from(aiff_bits != 16),
        _ => {
            if wav_bits == 16 {
                0
            } else if wav_bits == 24 {
                1
            } else {
                2
            }
        }
    }
}

/// The "$bitdepth" value of the name template.
pub fn bit_depth_text(
    format: Format,
    wav_bits: i32,
    flac_bits: i32,
    aiff_bits: i32,
    mp3_kbps: i32,
    ogg_kbps: i32,
    aac_kbps: i32,
) -> String {
    match format {
        Format::Wav => format!("{wav_bits}bit"),
        Format::Flac => format!("{flac_bits}bit"),
        Format::Aiff => format!("{aiff_bits}bit"),
        Format::Mp3 => format!("{mp3_kbps}kbps"),
        Format::Ogg => format!("{ogg_kbps}kbps"),
        Format::Aac => format!("{aac_kbps}kbps"),
    }
}

/// The nearest tail length of the box (3, 6, 12, 30 s).
pub fn tail_index(max_tail_seconds: f64) -> usize {
    const TAILS: [f64; 4] = [3.0, 6.0, 12.0, 30.0];
    let mut best = 0;
    for i in 0..4 {
        if (TAILS[i] - max_tail_seconds).abs() < (TAILS[best] - max_tail_seconds).abs() {
            best = i;
        }
    }
    best
}

/// The index of `value` in a combo's list, else 0.
pub fn index_of(list: &[i32], value: i32) -> usize {
    list.iter().position(|v| *v == value).unwrap_or(0)
}

/// What the file name's wildcards resolve from in one export (the panel's fields, as data).
pub struct NamingInputs<'a> {
    pub project: &'a str,
    /// The mixer track render's name, when exporting tracks.
    pub recording_stem: &'a str,
    pub only_tracks: bool,
    /// year, month (1-12), day, hour, minute, second.
    pub now: (i32, i32, i32, i32, i32, i32),
    pub bpm: f64,
    /// "A minor"; empty when no key is set.
    pub key: &'a str,
    pub sample_rate: i32,
    pub format: Format,
    pub wav_bits: i32,
    pub flac_bits: i32,
    pub aiff_bits: i32,
    pub mp3_kbps: i32,
    pub ogg_kbps: i32,
    pub aac_kbps: i32,
    /// The current pattern's name; empty when none.
    pub current_pattern: &'a str,
    pub name_template: &'a str,
    /// Stems: "$track" stays for each stem's file.
    pub stems: bool,
    /// The folder the export goes to ($take looks there).
    pub folder: &'a Path,
}

/// The naming context of the panel: the project (a track render's stem name), the time, tempo, key, rate, bit depth,
/// format and current pattern.
pub fn naming_context(i: &NamingInputs) -> export_naming::Context {
    let mut c = export_naming::Context::new();
    c.project = if i.only_tracks && !i.recording_stem.is_empty() { i.recording_stem } else { i.project }.to_owned();
    (c.year, c.month, c.day, c.hour, c.minute, c.second) = (i.now.0, i.now.1, i.now.2, i.now.3, i.now.4, i.now.5);
    c.bpm = i.bpm;
    c.key = i.key.to_owned();
    c.sample_rate = i.sample_rate;
    c.bit_depth = bit_depth_text(i.format, i.wav_bits, i.flac_bits, i.aiff_bits, i.mp3_kbps, i.ogg_kbps, i.aac_kbps);
    c.format = format_name(i.format).to_owned();
    if !i.current_pattern.is_empty() {
        c.pattern = i.current_pattern.to_owned();
    }
    c
}

/// $take: a file of that resolved name (with the format's extension) already in `folder`.
pub fn with_folder_exists(c: &mut export_naming::Context, folder: &Path, extension: &str) {
    let folder = folder.to_path_buf();
    let extension = extension.to_owned();
    c.exists = Some(Box::new(move |name: &str| folder.join(format!("{name}{extension}")).exists()));
}

/// The name the template gives (without extension), folders included; with stems, "$track" stays.
pub fn resolved_name(i: &NamingInputs) -> String {
    let mut c = naming_context(i);
    with_folder_exists(&mut c, i.folder, extension(i.format));
    export_naming::resolve(i.name_template, &c, i.stems)
}

/// The folder the export goes to and the file dialog opens in: a track render's folder (or the recordings folder),
/// else the last export folder, else the suggested one, else the user's music folder.
pub fn export_folder(
    only_tracks: bool,
    track_folder: Option<&Path>,
    recording_folder: &Path,
    last_folder: &Path,
    suggested_folder: &Path,
    music_folder: &Path,
) -> PathBuf {
    if only_tracks {
        if let Some(f) = track_folder.filter(|f| f.is_dir()) {
            return f.to_path_buf();
        }
        return recording_folder.to_path_buf();
    }
    if last_folder.is_dir() {
        last_folder.to_path_buf()
    } else if suggested_folder.is_dir() {
        suggested_folder.to_path_buf()
    } else {
        music_folder.to_path_buf()
    }
}

/// Whether Export writes without the file dialog: a track render, or a name with a folder part, or the LYNX extra
/// "Export to the File name's folder without asking" with the folder there.
pub fn writes_without_dialog(only_tracks: bool, naming: bool, name_template: &str, no_dialog_extra: bool, folder_is_dir: bool) -> bool {
    if only_tracks {
        return true;
    }
    naming && (has_folders(name_template) || (no_dialog_extra && folder_is_dir))
}

/// The folders between `file`'s folder and `base` that are not there yet, innermost first (the C++ `missing` list).
pub fn folders_to_make(file: &Path, base: &Path, is_dir: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut missing = Vec::new();
    let mut dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    while dir != base && dir.starts_with(base) {
        if !is_dir(&dir) {
            missing.push(dir.clone());
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => break,
        }
    }
    missing
}

/// Makes the missing folders of `file` under `base`, outermost first; returns the ones made (in that order).
pub fn make_folders_for(file: &Path, base: &Path) -> Vec<PathBuf> {
    let mut missing = folders_to_make(file, base, Path::is_dir);
    missing.reverse();
    let mut made = Vec::new();
    for dir in missing {
        if std::fs::create_dir(&dir).is_ok() {
            made.push(dir);
        }
    }
    made
}

/// FL's default render folder (`renderFolder`): LYNX renders into `Music/LYNX/Renders`. The C++ creates it;
/// the host does that here (this is the path it creates).
pub fn render_folder(music_folder: &Path) -> PathBuf {
    music_folder.join("LYNX").join("Renders")
}

/// `uniqueWav`: a WAV in `folder` under `name`'s legal file name that does not exist yet (`name.wav`,
/// else `name1.wav`, `name2.wav`... as JUCE's `getNonexistentChildFile` numbers them).
pub fn unique_wav(folder: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    nonexistent_child(folder, &legal_name(name), ".wav", exists)
}

/// `liveRenderFile`: the next free WAV for `name` in the folder beside the freeze folder (`<freeze>/../<folder>/`,
/// as Live keeps them in `Samples/Processed/<folder>`). The C++ creates that folder; the host does that here.
pub fn live_render_file(freeze_folder: &Path, folder: &str, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let dir = match freeze_folder.parent() {
        Some(parent) => parent.join(folder),
        None => PathBuf::from(folder),
    };
    unique_wav(&dir, name, exists)
}

/// The file one playlist track of "Export all playlist tracks" renders to: `uniqueWav` of its name, and when an
/// earlier track of this export already took that file, `uniqueWav` of `"<name> (2)"`, `"<name> (3)"`... (two
/// tracks of the same name get two files). `taken` is what this export has claimed so far.
pub fn track_export_file(folder: &Path, file_name: &str, taken: &[PathBuf], exists: impl Fn(&Path) -> bool) -> PathBuf {
    let mut file = unique_wav(folder, file_name, &exists);
    let mut k = 2;
    while taken.contains(&file) {
        file = unique_wav(folder, &format!("{file_name} ({k})"), &exists);
        k += 1;
    }
    file
}

/// FL's message of a consolidation that cannot run (`explain`): the dialog title and text, or none where the C++
/// stays silent (a successful plan).
pub fn consolidation_refusal(result: ConsolidationResult) -> Option<(&'static str, &'static str)> {
    match result {
        ConsolidationResult::Empty => Some((
            "Track is empty",
            "This track doesn't produce audio (or is completely muted). There is nothing to consolidate.",
        )),
        ConsolidationResult::NothingSelected => Some((
            "Nothing selected",
            "There is no unmuted playlist selection to consolidate.",
        )),
        ConsolidationResult::TempoEvents => Some((
            "Can't consolidate",
            "One of the selected pattern clips contain tempo events and cannot be consolidated.",
        )),
        ConsolidationResult::Ok | ConsolidationResult::NoFreeTrack => None,
    }
}

// --- freeze refusals (`whyNoFreeze` / `freezeRefusal` in ExportDialog.cpp, over core/StandIns' plugin walk) -------

fn add_ref<'a>(plugin: &'a PluginRef, out: &mut Vec<&'a PluginRef>) {
    // standins::addRef: an empty plugin is no plugin; the same (id, name) once
    if plugin.id.is_empty() && plugin.name.is_empty() {
        return;
    }
    if !out.iter().any(|r| r.id == plugin.id && r.name == plugin.name) {
        out.push(plugin);
    }
}

fn slot_plugin_refs<'a>(slot: &'a EffectSlot, out: &mut Vec<&'a PluginRef>) {
    if slot.kind == EffectKind::Plugin {
        add_ref(&slot.plugin, out);
    }
    for branch in &slot.branches {
        for child in &branch.chain {
            slot_plugin_refs(child, out);
        }
    }
    doc_plugin_refs(&slot.patcher, out);
}

fn doc_plugin_refs<'a>(doc: &'a PatcherDoc, out: &mut Vec<&'a PluginRef>) {
    for node in doc.nodes.iter() {
        if node.generator {
            channel_plugin_refs_into(&node.channel, out);
        } else {
            slot_plugin_refs(&node.effect, out);
        }
    }
}

fn channel_plugin_refs_into<'a>(channel: &'a ChannelDef, out: &mut Vec<&'a PluginRef>) {
    if channel.instrument == InstrumentKind::Plugin {
        add_ref(&channel.plugin, out);
    }
    if channel.instrument == InstrumentKind::Patcher {
        doc_plugin_refs(&channel.patcher, out);
    }
}

/// `standins::pluginsOf (ChannelDef)`: the plugins a channel plays through (its own, or a Patcher's graph),
/// each (id, name) once, in walk order.
pub fn channel_plugin_refs<'a>(channel: &'a ChannelDef) -> Vec<&'a PluginRef> {
    let mut out = Vec::new();
    channel_plugin_refs_into(channel, &mut out);
    out
}

/// `standins::pluginsOf (MixerTrack)`: the plugins an insert's effects use, each (id, name) once, in walk order
/// (branch chains and Patcher graphs included).
pub fn insert_plugin_refs<'a>(track: &'a MixerTrack) -> Vec<&'a PluginRef> {
    let mut out = Vec::new();
    for slot in track.effects.iter() {
        slot_plugin_refs(slot, &mut out);
    }
    out
}

/// `ExportDialog.cpp whyNoFreeze`'s decision, with the StandIns verdict (`why_not`: `freeze::whyNot` /
/// `whyNotTrack`'s translated text, or none) and the host's installed check passed in: that verdict first,
/// else the first plugin (the channel's, then for a track freeze its insert's effects) that is not installed.
pub fn freeze_refusal(
    why_not: Option<&str>,
    refs: &[&PluginRef],
    is_installed: impl Fn(&PluginRef) -> bool,
    tr: impl Fn(&str, &[&str]) -> String,
) -> String {
    if let Some(why) = why_not {
        return tr(why, &[]);
    }
    for plugin in refs {
        if !is_installed(plugin) {
            return tr("The plugin {0} is not installed on this PC: there is nothing to render.", &[&plugin.name]);
        }
    }
    String::new()
}

/// `whyNoFreeze (engine, channel, track)` as data: the channel's plugins, plus (for a track freeze on an
/// insert) that insert's effects, de-duplicated across both, checked best-first by [`freeze_refusal`].
/// An out-of-range channel (or insert) contributes nothing, where the C++ indexes unchecked.
pub fn freeze_refusal_for_song(
    song: &Song,
    channel: i32,
    track: bool,
    track_insert: i32,
    why_not: Option<&str>,
    is_installed: impl Fn(&PluginRef) -> bool,
    tr: impl Fn(&str, &[&str]) -> String,
) -> String {
    let mut refs: Vec<&PluginRef> = Vec::new();
    if channel >= 0 {
        if let Some(c) = song.channels.get(channel as usize) {
            channel_plugin_refs_into(c, &mut refs);
        }
    }
    if track && track_insert > 0 {
        if let Some(t) = song.mixer.get(track_insert as usize) {
            for slot in t.effects.iter() {
                slot_plugin_refs(slot, &mut refs);
            }
        }
    }
    freeze_refusal(why_not, &refs, is_installed, tr)
}

/// `ExportDialog.cpp trackName`: the channel's name, or "" out of range.
pub fn freeze_channel_name(song: &Song, channel: i32) -> &str {
    if channel < 0 {
        return "";
    }
    song.channels.get(channel as usize).map(|c| c.name.as_str()).unwrap_or("")
}

/// The refusal alert's title (`freezeTrack` / `freezeChannel`): "Can't freeze {0}" with the channel's name,
/// else "Can't freeze this track" / "Can't freeze this channel".
pub fn freeze_refusal_title(name: &str, track: bool, tr: impl Fn(&str, &[&str]) -> String) -> String {
    if !name.is_empty() {
        tr("Can't freeze {0}", &[name])
    } else if track {
        tr("Can't freeze this track", &[])
    } else {
        tr("Can't freeze this channel", &[])
    }
}

/// `ExportDialog.cpp freezeIsCurrent`'s decision: frozen, a track freeze still holding (or a plain freeze),
/// its audio present and not out of date. Out of range or not frozen: never current.
pub fn freeze_is_current(
    song: &Song,
    channel: i32,
    track_freeze_holds: impl Fn(&Song, i32) -> bool,
    frozen_audio_missing: impl Fn(i32) -> bool,
    freeze_out_of_date: impl Fn(i32) -> bool,
) -> bool {
    if channel < 0 {
        return false;
    }
    let Some(c) = song.channels.get(channel as usize) else { return false };
    if !c.freeze.on() {
        return false;
    }
    (c.freeze.insert == 0 || track_freeze_holds(song, channel))
        && !frozen_audio_missing(channel)
        && !freeze_out_of_date(channel)
}

/// Where the video written with the mix starts: the loop start (in seconds) for a time-selection export of a looping
/// song, else 0.
pub fn video_origin(selection_range: bool, has_loop: bool, loop_start_seconds: f64) -> f64 {
    if selection_range && has_loop { loop_start_seconds } else { 0.0 }
}

// --- the window's layout ------------------------------------------------------------------------------------------

/// "Also save" and its format ticks in a column: the caption beside the ticks or on its own line, the ticks in one row
/// or two (each tick needs its box and its name).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlsoLayout {
    pub own_line: bool,
    pub rows: i32,
    /// The width the ticks take in a row beside the caption.
    pub ticks: i32,
}

/// `ExportPanel::alsoLayout`: up to four formats keep the ticks' old 54 px each and put the caption beside them unless
/// it is squeezed; more formats measure each tick from its name (the box and its gap) and wrap to two rows.
/// `label_column` is `theme::label_column_width` for the caption, `format_name_widths` the offered formats' name widths.
pub fn also_layout(width: i32, count: i32, label_column: i32, format_name_widths: &[i32]) -> AlsoLayout {
    let mut l = AlsoLayout { rows: 1, ..Default::default() };
    if count <= 4 {
        l.ticks = count * 54;
        l.own_line = label_column > (width - l.ticks) * 11 / 10; // a slight squeeze is fine
        return l;
    }
    l.own_line = true;
    let widest = format_name_widths.iter().take(count.max(0) as usize).copied().max().unwrap_or(0);
    let each = widest + 24; // the tick box and its gap (the 54 px a tick always had for "FLAC")
    l.rows = if each * count <= width { 1 } else { 2 };
    l.ticks = width;
    l
}

/// `ExportPanel::presetRowHeight`.
pub const PRESET_ROW_HEIGHT: i32 = 26 + 14;
/// `ExportPanel::namingHeight` (the file name row).
pub const NAMING_HEIGHT: i32 = 6 + 26 + 2 + 18 + 4;
/// The width the two columns are laid out in (`columnsHeight`'s `alsoLayout` call).
pub const COLUMNS_WIDTH: i32 = (620 - 32 - 24) / 2;

/// The mix column's height: its rows, plus the realtime row when it is shown (`ExportPanel::mixHeight`).
pub fn mix_height(realtime_visible: bool) -> i32 {
    26 + 4 + 4 * 24 + 3 * 2 + if realtime_visible { 26 } else { 0 }
}

/// The taller of the two columns, as `resized()` lays them out (`ExportPanel::columnsHeight`).
pub fn columns_height(sections_visible: bool, song_sections_visible: bool, has_only_tracks: bool, also: &AlsoLayout) -> i32 {
    const ROW_HEIGHT: i32 = 26;
    const GAP: i32 = 7;
    let left = 26 + 8 + 5 * (ROW_HEIGHT + GAP) + 22
        + if sections_visible { 24 } else { 0 }
        + if song_sections_visible { 24 } else { 0 }
        + if has_only_tracks { 0 } else { GAP + ROW_HEIGHT + GAP };
    let right = 26 + 8 + 28 + 4
        + if also.own_line { 18 } else { 0 }
        + also.rows * 22
        + (also.rows - 1) * 2
        + GAP
        + 5 * (ROW_HEIGHT + GAP);
    left.max(right)
}

/// The window's wanted height (`ExportPanel::wantedHeight`).
pub fn wanted_height(
    additions: bool,
    naming: bool,
    realtime_visible: bool,
    sections_visible: bool,
    song_sections_visible: bool,
    has_only_tracks: bool,
    also: &AlsoLayout,
) -> i32 {
    12 + if additions { PRESET_ROW_HEIGHT } else { 0 }
        + columns_height(sections_visible, song_sections_visible, has_only_tracks, also)
        + 6
        + if naming { NAMING_HEIGHT } else { 0 }
        + mix_height(realtime_visible)
        + 8
        + 32
        + 12
}

// --- the progress and done texts ----------------------------------------------------------------------------------

/// `ExportThread`'s window title: a realtime render says so.
pub fn export_thread_title(realtime: bool) -> &'static str {
    if realtime { "Exporting in real time..." } else { "Exporting audio..." }
}

/// `StemsThread`'s window title: sections when the song exports sections and no stems are asked.
pub fn stems_window_title(sectioned: bool, stems_none: bool) -> &'static str {
    if sectioned && stems_none { "Exporting sections..." } else { "Exporting stems..." }
}

/// `StemsThread::threadComplete`'s title.
pub fn stems_done_title(sectioned: bool) -> &'static str {
    if sectioned { "Sections exported" } else { "Stems exported" }
}

/// "<n> file(s) in <folder>", as the stems' done box, hint and alert say it.
pub fn files_done_text(files: i32, folder: &str, tr: impl Fn(&str, &[&str]) -> String) -> String {
    let files = files.to_string();
    tr("{0} file(s) in {1}", &[&files, folder])
}

fn peak_line(decibels: f32, tr: &dyn Fn(&str, &[&str]) -> String) -> String {
    tr("Peak: {0} dBFS", &[&format!("{decibels:.1}")])
}

/// The peak line of a done export, one decimal.
pub fn peak_text(decibels: f32, tr: impl Fn(&str, &[&str]) -> String) -> String {
    peak_line(decibels, &tr)
}

/// The done box's text: the file's path, the peak, the info line and the notice after a blank line.
pub fn done_box_text(path: &str, decibels: f32, info: &str, notice: &str, tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut text = format!("{path}\n\n{}", peak_line(decibels, &tr));
    if !info.is_empty() {
        text.push('\n');
        text.push_str(info);
    }
    if !notice.is_empty() {
        text.push_str("\n\n");
        text.push_str(notice);
    }
    text
}

/// The hint bar's line: "Export complete: <path>", then the info after two spaces.
pub fn done_hint_text(path: &str, info: &str, tr: impl Fn(&str, &[&str]) -> String) -> String {
    let mut text = format!("{}: {path}", tr("Export complete", &[]));
    if !info.is_empty() {
        text.push_str("  ");
        text.push_str(info);
    }
    text
}

// --- the window's controls ----------------------------------------------------------------------------------------

/// The panel's state, as data: what the refresh reads to show or enable its controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelState {
    pub realtime: bool,
    pub master_mode: bool,
    pub stems: Stems,
    pub range_song: bool,
    pub section_list_empty: bool,
    pub lane_empty: bool,
    /// A clip render (its own song).
    pub clip: bool,
    pub only_tracks: bool,
    pub format: Format,
    pub more_formats: u32,
    pub wav_bits: i32,
    pub additions: bool,
    pub current_track_positive: bool,
    pub tail_cut: bool,
    /// The song is cut at its Playlist markers (exportsSections).
    pub sectioned: bool,
    /// The Sections lane toggle is shown (round 190ol).
    pub song_sections_shown: bool,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            realtime: false,
            master_mode: false,
            stems: Stems::None,
            range_song: true,
            section_list_empty: true,
            lane_empty: true,
            clip: false,
            only_tracks: false,
            format: Format::Wav,
            more_formats: 0,
            wav_bits: 24,
            additions: false,
            current_track_positive: false,
            tail_cut: false,
            sectioned: false,
            song_sections_shown: false,
        }
    }
}

/// What the panel's `refresh()` shows and enables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelControls {
    /// The 32-bit float depth item (WAV only).
    pub depth3_enabled: bool,
    pub tail_length_enabled: bool,
    pub sections_enabled: bool,
    pub song_sections_enabled: bool,
    pub loops_enabled: bool,
    pub rate_enabled: bool,
    pub stems_box_enabled: bool,
    pub stems_master_enabled: bool,
    pub stems_current_enabled: bool,
    pub normalize_enabled: bool,
    pub dither_enabled: bool,
    /// The time-selection range item.
    pub range_selection_enabled: bool,
    /// The "also export" toggles: true when enabled (index != the format and no clip).
    pub also_enabled: [bool; 6],
    /// Tempo / loop markers / Playlist markers (WAV only).
    pub wav_markers_enabled: bool,
    pub depth_visible: bool,
    pub bitrate_visible: bool,
    pub mp3_box_visible: bool,
    pub ogg_box_visible: bool,
    pub aac_box_visible: bool,
    pub flac_level_visible: bool,
}

/// The panel's visibility and enabled rules.
pub fn panel_controls(s: &PanelState) -> PanelControls {
    let f = s.format;
    let dither_available = (f == Format::Wav && s.wav_bits != 32) || f == Format::Flac || f == Format::Aiff;
    let wav = f == Format::Wav || (s.more_formats & (1u32 << format_index(Format::Wav))) != 0;
    let mut also_enabled = [false; 6];
    for (i, on) in also_enabled.iter_mut().enumerate() {
        *on = i as i32 != format_index(f) && !s.clip;
    }
    PanelControls {
        depth3_enabled: f == Format::Wav,
        tail_length_enabled: !s.tail_cut,
        sections_enabled: s.additions && !s.realtime && s.range_song && !s.section_list_empty,
        song_sections_enabled: !s.realtime && s.range_song && !s.lane_empty,
        loops_enabled: !s.realtime && !s.clip && !s.sectioned,
        rate_enabled: !s.realtime,
        stems_box_enabled: !s.realtime && !s.only_tracks && !s.clip,
        stems_master_enabled: !s.realtime && s.stems != Stems::None && !s.clip,
        stems_current_enabled: !s.realtime && s.stems == Stems::MixerTracks && !s.clip && s.current_track_positive,
        normalize_enabled: !s.master_mode,
        dither_enabled: dither_available,
        range_selection_enabled: !s.realtime,
        also_enabled,
        wav_markers_enabled: wav,
        depth_visible: matches!(f, Format::Wav | Format::Flac | Format::Aiff),
        bitrate_visible: matches!(f, Format::Mp3 | Format::Ogg | Format::Aac),
        mp3_box_visible: f == Format::Mp3,
        ogg_box_visible: f == Format::Ogg,
        aac_box_visible: f == Format::Aac,
        flac_level_visible: f == Format::Flac,
    }
}

// --- presets row (round 190ap, issue #355 / round 190td) ---------------------------------------------------------

/// Enabled/visible state of the preset row's buttons and the "modified" mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresetControls {
    pub delete_enabled: bool,
    pub rename_enabled: bool,
    pub update_enabled: bool,
    pub modified_mark_visible: bool,
    pub same_as_last_enabled: bool,
}

/// State of the export dialog's named presets and the currently chosen preset.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetState {
    pub presets: Vec<Preset>,
    pub chosen_index: Option<usize>,
    pub options: Options,
    pub additions: bool,
}

impl PresetState {
    /// Creates a preset state and selects `chosen_name` if present.
    pub fn new(presets: Vec<Preset>, chosen_name: Option<&str>, options: Options, additions: bool) -> Self {
        let chosen_index = chosen_name.and_then(|name| presets.iter().position(|p| p.name == name));
        Self {
            presets,
            chosen_index,
            options,
            additions,
        }
    }

    pub fn chosen_preset(&self) -> Option<&Preset> {
        self.chosen_index.and_then(|i| self.presets.get(i))
    }

    pub fn chosen_name(&self) -> Option<&str> {
        self.chosen_preset().map(|p| p.name.as_str())
    }

    pub fn select_by_name(&mut self, name: &str) {
        self.chosen_index = self.presets.iter().position(|p| p.name == name);
    }

    /// Loads the chosen preset's options (fitted to current song selection and offered formats).
    pub fn apply_preset(&mut self, has_selection: bool, aac_available: bool) -> bool {
        let Some(p) = self.chosen_preset() else {
            return false;
        };
        self.options = fitted_options(p.options.clone(), has_selection, aac_available);
        true
    }

    /// True when a preset is chosen and the window's choices differ from what it sets.
    pub fn preset_modified(&self, has_selection: bool, aac_available: bool) -> bool {
        self.chosen_preset()
            .is_some_and(|p| fitted_options(p.options.clone(), has_selection, aac_available) != self.options)
    }

    pub fn controls(&self, has_selection: bool, aac_available: bool, same_as_last_available: bool) -> PresetControls {
        let has_chosen = self.chosen_preset().is_some();
        let modified = self.preset_modified(has_selection, aac_available);
        PresetControls {
            delete_enabled: has_chosen,
            rename_enabled: has_chosen,
            update_enabled: modified,
            modified_mark_visible: self.additions && modified,
            same_as_last_enabled: same_as_last_available,
        }
    }

    /// Saves the current options under `typed_name` (cleaned; replaces any existing preset with that name).
    pub fn save_preset(&mut self, typed_name: &str) -> bool {
        let name = clean_preset_name(typed_name);
        if name.is_empty() {
            return false;
        }
        self.presets = with_preset(
            std::mem::take(&mut self.presets),
            Preset {
                name: name.clone(),
                options: self.options.clone(),
            },
        );
        self.select_by_name(&name);
        true
    }

    /// Overwrites the chosen preset with the current options.
    pub fn update_preset(&mut self) -> bool {
        let Some(name) = self.chosen_preset().map(|p| p.name.clone()) else {
            return false;
        };
        self.presets = with_preset(
            std::mem::take(&mut self.presets),
            Preset {
                name: name.clone(),
                options: self.options.clone(),
            },
        );
        self.select_by_name(&name);
        true
    }

    /// Renames the chosen preset to `typed_name`, keeping the window's current choices intact (modified or not).
    pub fn rename_preset(&mut self, typed_name: &str) -> bool {
        let Some(old) = self.chosen_preset().map(|p| p.name.clone()) else {
            return false;
        };
        let name = clean_preset_name(typed_name);
        if name.is_empty() {
            return false;
        }
        self.presets = with_preset_renamed(std::mem::take(&mut self.presets), &old, &name);
        self.select_by_name(&name);
        true
    }

    /// Deletes the chosen preset and clears the selection.
    pub fn delete_preset(&mut self) -> bool {
        let Some(name) = self.chosen_preset().map(|p| p.name.clone()) else {
            return false;
        };
        self.presets = without_preset(std::mem::take(&mut self.presets), &name);
        self.chosen_index = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(template: &str, args: &[&str]) -> String {
        let mut out = template.to_string();
        for (i, a) in args.iter().enumerate() {
            out = out.replace(&format!("{{{i}}}"), a);
        }
        out
    }

    #[test]
    fn formats_offered() {
        assert_eq!(offered_formats(true), 6);
        assert_eq!(offered_formats(false), 5);
        assert_eq!(clamp_format_choice(Format::Aac, 0b111111, 5), (Format::Wav, 0b011111));
        assert_eq!(clamp_format_choice(Format::Aac, 0b111111, 6), (Format::Aac, 0b111111));
        assert_eq!(clamp_format_choice(Format::Ogg, 0b101, 6), (Format::Ogg, 0b101));
        assert_eq!(format_index(Format::Aiff), 4);
        assert_eq!(extension(Format::Aac), ".m4a");
        assert_eq!(format_name(Format::Ogg), "OGG");
    }

    #[test]
    fn depth_and_name_values() {
        assert_eq!(depth_index(Format::Wav, 16, 24, 24), 0);
        assert_eq!(depth_index(Format::Wav, 24, 24, 24), 1);
        assert_eq!(depth_index(Format::Wav, 32, 24, 24), 2);
        assert_eq!(depth_index(Format::Flac, 32, 16, 32), 0);
        assert_eq!(depth_index(Format::Flac, 32, 24, 32), 1);
        assert_eq!(depth_index(Format::Aiff, 32, 32, 24), 1);
        assert_eq!(bit_depth_text(Format::Wav, 24, 0, 0, 320, 0, 0), "24bit");
        assert_eq!(bit_depth_text(Format::Mp3, 0, 0, 0, 320, 0, 0), "320kbps");
        assert_eq!(bit_depth_text(Format::Aac, 0, 0, 0, 0, 0, 192), "192kbps");
        // the nearest tail length
        assert_eq!(tail_index(3.0), 0);
        assert_eq!(tail_index(5.0), 1);
        assert_eq!(tail_index(100.0), 3);
        assert_eq!(index_of(&[96, 128, 160, 192], 160), 2);
        assert_eq!(index_of(&[96, 128], 7), 0);
    }

    #[test]
    fn naming_context_fields() {
        let i = NamingInputs {
            project: "MySong",
            recording_stem: "Kick",
            only_tracks: false,
            now: (2026, 11, 9, 7, 5, 3),
            bpm: 128.0,
            key: "A minor",
            sample_rate: 48000,
            format: Format::Wav,
            wav_bits: 24,
            flac_bits: 16,
            aiff_bits: 24,
            mp3_kbps: 320,
            ogg_kbps: 192,
            aac_kbps: 256,
            current_pattern: "Verse",
            name_template: "$project_$year-$month-$day_$track",
            stems: false,
            folder: Path::new("/nonexistent"),
        };
        let c = naming_context(&i);
        assert_eq!(c.project, "MySong");
        assert_eq!((c.year, c.month, c.day, c.hour, c.minute, c.second), (2026, 11, 9, 7, 5, 3));
        assert_eq!((c.bpm, c.key.as_str(), c.sample_rate), (128.0, "A minor", 48000));
        assert_eq!((c.bit_depth.as_str(), c.format.as_str()), ("24bit", "WAV"));
        assert_eq!(c.pattern, "Verse");
        assert_eq!(resolved_name(&i), "MySong_2026-11-09_Master");
        let track_render = NamingInputs { only_tracks: true, stems: true, ..i };
        assert_eq!(resolved_name(&track_render), "Kick_2026-11-09_$track");
        // no current pattern: left empty (the C++ checks the index)
        let none = NamingInputs { current_pattern: "", ..track_render };
        assert_eq!(naming_context(&none).pattern, "");
        // $take looks in the folder
        let dir = std::env::temp_dir().join(format!("lynx-ui-o-take-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Take1.wav"), b"x").unwrap();
        let take = NamingInputs { name_template: "Take$take", folder: &dir, ..none };
        assert_eq!(resolved_name(&take), "Take2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_and_dialog_decision() {
        let base = PathBuf::from("/music/mix");
        let is_dir = |p: &Path| p == Path::new("/music/mix");
        let file = base.join("BOUNCE/Mixes/song.wav");
        assert_eq!(folders_to_make(&file, &base, is_dir), vec![base.join("BOUNCE/Mixes"), base.join("BOUNCE")]);
        // nothing outside the base is made
        assert!(folders_to_make(Path::new("/other/x/song.wav"), &base, |_| false).is_empty());

        assert!(writes_without_dialog(true, true, "$project", false, false));
        assert!(writes_without_dialog(false, true, "BOUNCE/$project", false, false));
        assert!(!writes_without_dialog(false, true, "$project", false, true));
        assert!(writes_without_dialog(false, true, "$project", true, true));
        assert!(!writes_without_dialog(false, false, "BOUNCE/$project", true, true));

        let rec = Path::new("/rec");
        let last = Path::new("/last");
        let sug = Path::new("/sug");
        let music = Path::new("/music");
        // /last and /sug do not exist on the test machine
        assert_eq!(export_folder(true, None, rec, last, sug, music), rec.to_path_buf());
        assert_eq!(export_folder(true, Some(Path::new("/tmp")), rec, last, sug, music), PathBuf::from("/tmp"));
        assert_eq!(export_folder(false, None, rec, Path::new("/tmp"), sug, music), PathBuf::from("/tmp"));
        assert_eq!(export_folder(false, None, rec, last, sug, music), music.to_path_buf());

        assert_eq!(video_origin(true, true, 12.5), 12.5);
        assert_eq!(video_origin(false, true, 12.5), 0.0);
        assert_eq!(video_origin(true, false, 12.5), 0.0);
    }

    #[test]
    fn make_folders_creates_under_base() {
        let base = std::env::temp_dir().join(format!("lynx-ui-o-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("a/b/c.wav");
        let made = make_folders_for(&file, &base);
        assert_eq!(made, vec![base.join("a"), base.join("a/b")]);
        assert!(base.join("a/b").is_dir());
        assert!(make_folders_for(&file, &base).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn panel_control_rules() {
        let mut s = PanelState::default();
        let c = panel_controls(&s);
        assert!(c.depth3_enabled); // WAV
        assert!(c.depth_visible && !c.bitrate_visible);
        assert!(c.mp3_box_visible == false && c.flac_level_visible == false);
        assert!(!c.stems_master_enabled && !c.stems_current_enabled);
        assert!(!c.sections_enabled && !c.song_sections_enabled);
        assert!(c.loops_enabled && c.rate_enabled && c.stems_box_enabled && c.normalize_enabled);
        assert!(c.dither_enabled); // 24-bit WAV
        assert!(c.also_enabled[1] && !c.also_enabled[0]);

        s.format = Format::Mp3;
        let c = panel_controls(&s);
        assert!(!c.depth_visible && c.bitrate_visible && c.mp3_box_visible && !c.ogg_box_visible);
        assert!(!c.dither_enabled && !c.depth3_enabled);
        assert!(!c.wav_markers_enabled);

        s.stems = Stems::MixerTracks;
        s.current_track_positive = true;
        let c = panel_controls(&s);
        assert!(c.stems_master_enabled && c.stems_current_enabled);
        s.realtime = true;
        let c = panel_controls(&s);
        assert!(!c.stems_master_enabled && !c.stems_current_enabled && !c.stems_box_enabled);
        assert!(!c.rate_enabled && !c.loops_enabled && !c.range_selection_enabled);
        s.realtime = false;
        s.additions = true;
        s.section_list_empty = false;
        s.lane_empty = false;
        let c = panel_controls(&s);
        assert!(c.sections_enabled && c.song_sections_enabled);
        s.clip = true;
        assert!(!panel_controls(&s).stems_master_enabled);
    }

    #[test]
    fn offered_and_fitted_and_clip_options() {
        assert_eq!(offered_format_names(false), vec!["WAV", "MP3", "OGG", "FLAC", "AIFF"]);
        assert_eq!(offered_format_names(true), vec!["WAV", "MP3", "OGG", "FLAC", "AIFF", "M4A"]);

        let mut o = Options {
            format: Format::Aac,
            more_formats: 0b100010,
            master: true,
            range: Range::Selection,
            ..Options::default()
        };
        o = fitted_options(o, false, false);
        assert_eq!(o.format, Format::Wav);
        assert_eq!(o.more_formats, 0b000010);
        assert!(!o.master);
        assert_eq!(o.range, Range::Song);

        let clip = clip_render_options(
            Options {
                format: Format::Mp3,
                more_formats: 0b111,
                stems: Stems::MixerTracks,
                stems_include_master: true,
                loops: 4,
                insert_effects: false,
                trim_pdc: false,
                save_tempo: true,
                show_when_done: true,
                ..Options::default()
            },
            true,
        );
        assert_eq!(clip.format, Format::Wav);
        assert_eq!(clip.more_formats, 0);
        assert_eq!(clip.stems, Stems::None);
        assert!(!clip.stems_include_master);
        assert_eq!(clip.loops, 1);
        assert_eq!(clip.range, Range::Pattern);
        assert!(clip.insert_effects && clip.trim_pdc);
        assert!(!clip.save_tempo && !clip.show_when_done);

        assert!(export_audio_now_options(Options::default(), 5, false, true, true).is_err());
        let now = export_audio_now_options(Options::default(), 1, false, true, false).unwrap();
        assert_eq!(now.format, Format::Mp3);
        assert_eq!(now.range, Range::Pattern);
        assert!(!now.show_when_done);
    }

    #[test]
    fn export_presets_355_and_last_target() {
        // Mirrors ExportDialog.cpp's exportPresets355Check (issue #355 / round 190td)
        let mut stems_opts = Options::default();
        stems_opts.stems = Stems::MixerTracks;
        let mut demo_opts = Options::default();
        demo_opts.format = Format::Mp3;
        let presets = with_preset(
            with_preset(Vec::new(), Preset { name: "Stems for mixing".into(), options: stems_opts.clone() }),
            Preset { name: "MP3 demo".into(), options: demo_opts },
        );
        let mut state = PresetState::new(presets, Some("Stems for mixing"), Options::default(), true);
        assert!(state.apply_preset(false, false));
        assert_eq!(state.chosen_name(), Some("Stems for mixing"));
        let c = state.controls(false, false, false);
        assert!(!c.modified_mark_visible && !c.update_enabled && c.delete_enabled && c.rename_enabled);

        state.options.normalize = !stems_opts.normalize;
        assert_eq!(state.chosen_name(), Some("Stems for mixing"));
        let c = state.controls(false, false, false);
        assert!(c.modified_mark_visible && c.update_enabled);

        assert!(state.update_preset());
        let updated = state.presets.iter().find(|p| p.name == "Stems for mixing").unwrap();
        assert_eq!(updated.options.normalize, !stems_opts.normalize);
        assert_eq!(state.presets.len(), 2);
        let c = state.controls(false, false, false);
        assert!(!c.modified_mark_visible && !c.update_enabled);

        assert!(state.rename_preset("  Stems (final)  "));
        assert!(state.presets.iter().any(|p| p.name == "Stems (final)" && p.options.normalize == !stems_opts.normalize));
        assert!(state.presets.iter().all(|p| p.name != "Stems for mixing"));
        assert_eq!(state.chosen_name(), Some("Stems (final)"));

        // Rename keeps modified choices intact
        state.options.normalize = stems_opts.normalize;
        assert!(state.preset_modified(false, false));
        assert!(state.rename_preset("Stems v2"));
        assert_eq!(state.options.normalize, stems_opts.normalize);
        assert!(state.preset_modified(false, false));

        assert!(state.save_preset("New preset"));
        assert_eq!(state.chosen_name(), Some("New preset"));
        assert_eq!(state.presets.len(), 3);
        assert!(state.delete_preset());
        assert_eq!(state.chosen_name(), None);
        assert_eq!(state.presets.len(), 2);

        let last = LastExport {
            options: Options::default(),
            file: "/exports/old.wav".into(),
        };
        assert_eq!(
            same_as_last_target(&last, "My Song", |p| p == Path::new("/exports")),
            Some(PathBuf::from("/exports/My Song.wav"))
        );
        assert_eq!(same_as_last_target(&last, "My Song", |_| false), None);
    }

    // ExportDialog.cpp `alsoLayout` (the "Also save" ticks)
    #[test]
    fn also_save_ticks_wrap_by_width() {
        // four formats: 54 px each, the caption beside them unless it would be squeezed
        let l = also_layout(282, 4, 100, &[30, 30, 30, 30]);
        assert_eq!(l, AlsoLayout { own_line: true, rows: 1, ticks: 216 }); // (282 - 216) * 11/10 = 72 < 100
        assert!(!also_layout(400, 4, 100, &[30, 30, 30, 30]).own_line); // (400 - 216) * 11/10 = 202 > 100
        // more formats: the caption on its own line; each tick is its name + 24
        let widths = [24, 30, 32, 34, 32, 36]; // WAV, MP3, OGG, FLAC, AIFF, M4A
        let l = also_layout(400, 6, 100, &widths);
        assert!(l.own_line);
        assert_eq!((l.rows, l.ticks), (1, 400)); // (36 + 24) * 6 = 360 <= 400
        let l = also_layout(300, 6, 100, &widths);
        assert_eq!((l.rows, l.ticks), (2, 300)); // 360 > 300
        // nothing offered: no ticks, the caption fits
        assert_eq!(also_layout(200, 0, 100, &[]), AlsoLayout { own_line: false, rows: 1, ticks: 0 });
    }

    // ExportDialog.cpp `mixHeight`, `columnsHeight` and `wantedHeight`
    #[test]
    fn the_window_height_adds_its_rows() {
        assert_eq!(mix_height(false), 132);
        assert_eq!(mix_height(true), 158); // the realtime row

        let beside = also_layout(COLUMNS_WIDTH, 4, 50, &[]); // the caption beside the ticks
        let own = also_layout(COLUMNS_WIDTH, 4, 100, &[]); // on its own line
        assert!(!beside.own_line && own.own_line);

        // the right column is the taller one here
        assert_eq!(columns_height(false, false, false, &own), 278);
        // the left column grows with the sections rows and the tracks row
        assert_eq!(columns_height(true, true, false, &own), 309);
        assert_eq!(columns_height(false, false, false, &beside), 261);
        assert_eq!(columns_height(true, true, true, &beside), 269);

        assert_eq!(wanted_height(false, false, false, false, false, false, &own), 480);
        // every optional row: presets (+40), the file name (+56), realtime (+26)
        assert_eq!(wanted_height(true, true, true, false, false, false, &own), 602);
        assert_eq!(PRESET_ROW_HEIGHT, 40);
        assert_eq!(NAMING_HEIGHT, 56);
    }

    // ExportDialog.cpp `ExportThread` and `StemsThread`: their titles and done texts
    #[test]
    fn the_progress_and_done_texts() {
        assert_eq!(export_thread_title(false), "Exporting audio...");
        assert_eq!(export_thread_title(true), "Exporting in real time...");

        assert_eq!(stems_window_title(true, true), "Exporting sections...");
        assert_eq!(stems_window_title(true, false), "Exporting stems..."); // stems were asked
        assert_eq!(stems_window_title(false, true), "Exporting stems...");
        assert_eq!(stems_done_title(true), "Sections exported");
        assert_eq!(stems_done_title(false), "Stems exported");

        assert_eq!(files_done_text(3, "/x", tr), "3 file(s) in /x");
        assert_eq!(files_done_text(0, "/x", tr), "0 file(s) in /x");

        assert_eq!(peak_text(-6.02, tr), "Peak: -6.0 dBFS");
        assert_eq!(peak_text(0.0, tr), "Peak: 0.0 dBFS");

        assert_eq!(done_box_text("a.wav", 0.0, "", "", tr), "a.wav\n\nPeak: 0.0 dBFS");
        assert_eq!(done_box_text("a.wav", 0.0, "info", "", tr), "a.wav\n\nPeak: 0.0 dBFS\ninfo");
        assert_eq!(done_box_text("a.wav", 0.0, "info", "notice", tr), "a.wav\n\nPeak: 0.0 dBFS\ninfo\n\nnotice");
        assert_eq!(done_box_text("a.wav", 0.0, "", "notice", tr), "a.wav\n\nPeak: 0.0 dBFS\n\nnotice");

        assert_eq!(done_hint_text("a.wav", "", tr), "Export complete: a.wav");
        assert_eq!(done_hint_text("a.wav", "info", tr), "Export complete: a.wav  info");
    }

    // ExportDialog.cpp `renderFolder`, `uniqueWav`, `liveRenderFile`, `explain` and the taken-file loop of
    // `exportAllPlaylistTracks`
    #[test]
    fn renders_take_the_next_free_wav_name() {
        assert_eq!(render_folder(Path::new("/music")), PathBuf::from("/music/LYNX/Renders"));

        let free = |_: &Path| false;
        assert_eq!(unique_wav(Path::new("/r"), "Kick", free), PathBuf::from("/r/Kick.wav"));
        // the name is legalised first (JUCE `createLegalFileName`)
        assert_eq!(unique_wav(Path::new("/r"), "a/b:c", free), PathBuf::from("/r/a_b_c.wav"));
        // taken on disk: JUCE numbers the suffix (no separator)
        let taken = |p: &Path| p == Path::new("/r/Kick.wav") || p == Path::new("/r/Kick1.wav");
        assert_eq!(unique_wav(Path::new("/r"), "Kick", taken), PathBuf::from("/r/Kick2.wav"));

        // beside the freeze folder, in its `folder` subfolder
        assert_eq!(
            live_render_file(Path::new("/p/Samples/Processed/Frozen"), "Bounces", "Loop", free),
            PathBuf::from("/p/Samples/Processed/Bounces/Loop.wav")
        );

        // two tracks of the same name in one export: the second gets " (2)"
        let first = track_export_file(Path::new("/r"), "Track", &[], free);
        assert_eq!(first, PathBuf::from("/r/Track.wav"));
        let second = track_export_file(Path::new("/r"), "Track", std::slice::from_ref(&first), free);
        assert_eq!(second, PathBuf::from("/r/Track (2).wav"));
        let third = track_export_file(Path::new("/r"), "Track", &[first.clone(), second.clone()], free);
        assert_eq!(third, PathBuf::from("/r/Track (3).wav"));
        // a merely taken " (2)" name still skips ahead when it is claimed too
        assert_eq!(
            track_export_file(Path::new("/r"), "Track", &[second], free),
            PathBuf::from("/r/Track.wav")
        );
    }

    // ExportDialog.cpp `whyNoFreeze` / `freezeRefusal` / `freezeIsCurrent` over StandIns' plugin walk
    #[test]
    fn freeze_refusals_name_the_first_missing_plugin() {
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::mixer::{EffectBranch, MixerTrack, PatchNode};
        fn plugin(id: &str, name: &str) -> PluginRef {
            let mut r = PluginRef::default();
            r.id = id.into();
            r.name = name.into();
            r
        }
        fn slot(p: PluginRef) -> EffectSlot {
            let mut s = EffectSlot::default();
            s.kind = EffectKind::Plugin;
            s.plugin = p;
            s
        }
        let mut song = Song::default();
        let mut ch = ChannelDef::default();
        ch.name = "Pad".into();
        ch.instrument = InstrumentKind::Plugin;
        ch.plugin = plugin("VST3-pad", "PadSynth");
        song.channels.push(ch);
        // a Patcher channel: a generator plugin node and an effect node, an empty plugin skipped
        let mut inner = ChannelDef::default();
        inner.instrument = InstrumentKind::Plugin;
        inner.plugin = plugin("VST3-gen", "GenSynth");
        let mut rack = ChannelDef::default();
        rack.name = "Rack".into();
        rack.instrument = InstrumentKind::Patcher;
        rack.patcher.nodes = CowVector::from_vec(vec![
            PatchNode { generator: true, channel: inner, ..Default::default() },
            PatchNode { effect: slot(plugin("VST3-fx", "RackVerb")), ..Default::default() },
            PatchNode { effect: slot(PluginRef::default()), ..Default::default() },
        ]);
        song.channels.push(rack);
        song.mixer = CowVector::from_vec(vec![MixerTrack::default(), MixerTrack::default()]);
        let mut branchy = slot(plugin("VST3-pad", "PadSynth")); // same (id, name) as the channel's: de-duplicated
        branchy.branches.push(EffectBranch { chain: vec![slot(plugin("VST3-ins", "InsDelay"))], gain: 1.0 });
        song.mixer.edit()[1].effects.push(branchy);

        fn names<'a>(refs: &[&'a PluginRef]) -> Vec<&'a str> {
            refs.iter().map(|r| r.name.as_str()).collect()
        }
        assert_eq!(names(&channel_plugin_refs(&song.channels[0])), vec!["PadSynth"]);
        assert_eq!(names(&channel_plugin_refs(&song.channels[1])), vec!["GenSynth", "RackVerb"]);
        assert_eq!(names(&insert_plugin_refs(&song.mixer[1])), vec!["PadSynth", "InsDelay"]);
        assert!(channel_plugin_refs(&ChannelDef::default()).is_empty());

        let installed = |r: &PluginRef| r.name != "InsDelay";
        // a plain freeze never looks at the insert; a track freeze does (the channel's own plugin is installed)
        assert_eq!(freeze_refusal_for_song(&song, 0, false, 1, None, installed, tr), "");
        assert_eq!(
            freeze_refusal_for_song(&song, 0, true, 1, None, installed, tr),
            "The plugin InsDelay is not installed on this PC: there is nothing to render."
        );
        // the StandIns verdict wins over the installed check, translated as a template
        assert_eq!(
            freeze_refusal_for_song(&song, 0, true, 1, Some("It is playing in a clip"), installed, tr),
            "It is playing in a clip"
        );
        // insert 0 (the master) and an out-of-range insert/channel add no plugins
        assert_eq!(freeze_refusal_for_song(&song, 0, true, 0, None, installed, tr), "");
        assert_eq!(freeze_refusal_for_song(&song, 9, true, 9, None, installed, tr), "");
        assert_eq!(freeze_refusal_for_song(&song, -1, false, 0, None, |_| false, tr), "");
    }

    #[test]
    fn freeze_titles_and_currency() {
        use lynx_core::song::values::StandIn;
        let mut song = Song::default();
        let mut ch = ChannelDef::default();
        ch.name = "Pad".into();
        song.channels.push(ch);
        song.channels.push(ChannelDef::default());

        assert_eq!(freeze_channel_name(&song, 0), "Pad");
        assert_eq!(freeze_channel_name(&song, 1), "");
        assert_eq!(freeze_channel_name(&song, 2), "");
        assert_eq!(freeze_channel_name(&song, -1), "");
        assert_eq!(freeze_refusal_title("Pad", false, tr), "Can't freeze Pad");
        assert_eq!(freeze_refusal_title("", true, tr), "Can't freeze this track");
        assert_eq!(freeze_refusal_title("", false, tr), "Can't freeze this channel");

        // not frozen: never current, whatever the predicates say
        assert!(!freeze_is_current(&song, 0, |_, _| true, |_| false, |_| false));
        song.channels[0].freeze.stems.push(StandIn::default());
        // a plain freeze (insert 0): missing audio or out-of-date each spoil it
        assert!(freeze_is_current(&song, 0, |_, _| false, |_| false, |_| false));
        assert!(!freeze_is_current(&song, 0, |_, _| true, |_| true, |_| false));
        assert!(!freeze_is_current(&song, 0, |_, _| true, |_| false, |_| true));
        // a track freeze must still hold
        song.channels[0].freeze.insert = 2;
        assert!(!freeze_is_current(&song, 0, |_, _| false, |_| false, |_| false));
        assert!(freeze_is_current(&song, 0, |_, c| c == 0, |_| false, |_| false));
        assert!(!freeze_is_current(&song, -1, |_, _| true, |_| false, |_| false));
        assert!(!freeze_is_current(&song, 5, |_, _| true, |_| false, |_| false));
    }

    #[test]
    fn consolidation_refusals_say_what_fl_says() {
        assert_eq!(consolidation_refusal(ConsolidationResult::Ok), None);
        assert_eq!(consolidation_refusal(ConsolidationResult::NoFreeTrack), None);
        assert_eq!(
            consolidation_refusal(ConsolidationResult::Empty),
            Some((
                "Track is empty",
                "This track doesn't produce audio (or is completely muted). There is nothing to consolidate.",
            ))
        );
        assert_eq!(
            consolidation_refusal(ConsolidationResult::NothingSelected),
            Some(("Nothing selected", "There is no unmuted playlist selection to consolidate."))
        );
        assert_eq!(
            consolidation_refusal(ConsolidationResult::TempoEvents),
            Some((
                "Can't consolidate",
                "One of the selected pattern clips contain tempo events and cannot be consolidated.",
            ))
        );
    }
}
