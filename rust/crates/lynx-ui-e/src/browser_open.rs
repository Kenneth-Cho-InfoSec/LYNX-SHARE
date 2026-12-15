//! Port of the double-click / selection decisions of `src/ui/BrowserComponent.cpp`:
//! `openFile` (what a double click does with a file, in branch order) and `fileSelected`
//! (what selecting a file previews). The preset readers, the engine calls and the strip
//! stay in the host; everything they would have answered comes in as [`OpenInputs`] /
//! [`SelectInputs`] data.

use crate::browser_rows::{has_extension, is_audio};
use crate::browser_status::preview_wanted;

/// What `openFile` decided to do with the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenAction {
    /// A user preset of one of LYNX's generators: a new channel with it (`genpresetui`).
    GeneratorPreset,
    /// A hosted plugin's preset, into the plugin it belongs to (`pluginpresetui`).
    PluginPreset,
    /// A SoundFont / SFZ: load it (the host warns when it cannot be read).
    SoundFont,
    /// A sampler instrument file: a new DirectWave channel.
    SamplerInstrument,
    /// FL's `.speech`: the Speech properties first, then a new channel with the file it returns.
    SpeechThenSample,
    /// An audio file: a new sample channel.
    AudioSample,
    /// An FL mixer preset / LYNX mixer track state: onto the selected mixer tracks.
    MixerPreset,
    /// An FL preset of a third-party plugin: into that plugin.
    FlPluginPreset,
    /// A preset of a generator LYNX plays natively: that generator with the preset loaded.
    NativeSynthPreset,
    /// A preset an LYNX synth converts: a new channel with the built-in synth.
    BuiltinSynthPreset,
    /// A `.fst` / `.gmsynth` no synth could be read from: the host names the readable synths.
    UnsupportedSynthPreset,
    /// A project / MIDI / tracker module: open it as a project.
    OpenProject,
    /// Nothing (unreadable preset data, or no kind the Browser opens).
    Nothing,
}

/// What the host's preset readers / callbacks answered for `openFile`.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenInputs {
    /// `genpresetui::isPresetFile`.
    pub is_generator_preset_file: bool,
    /// `pluginpresetui::isPresetFile`.
    pub is_plugin_preset_file: bool,
    /// For a `.lynxpreset`: `pluginpresetui::readLynxPreset(file).has_value()`.
    pub lynx_preset_reads: bool,
    /// `isSamplerInstrumentFile`.
    pub is_sampler_instrument_file: bool,
    /// An `onOpenMixerPreset` callback is set.
    pub has_mixer_preset_handler: bool,
    /// That callback took the file (`onOpenMixerPreset (file)` returned true).
    pub mixer_preset_takes_file: bool,
    /// `pluginpresetui::isFlPresetOfPlugin`.
    pub is_fl_preset_of_plugin: bool,
    /// `natives::channelFromAnyPreset` found a native generator for the preset.
    pub native_preset_found: bool,
    /// The `.fst` bytes: `None` = the file could not be read as data (silent return),
    /// `Some(false)` = read but no synth decoded, `Some(true)` = a synth decoded.
    pub fl_preset_synth: Option<bool>,
    /// An `onOpenProject` callback is set.
    pub has_project_handler: bool,
}

const SOUNDFONT_EXTENSIONS: &[&str] = &["sf2", "sf3", "sfz"];
const MIXER_PRESET_EXTENSIONS: &[&str] = &["fst", "lynxtrack"];
const FL_PRESET_EXTENSIONS: &[&str] = &["fst", "gmsynth"];
const PROJECT_EXTENSIONS: &[&str] =
    &["lynx", "flp", "als", "flm", "mid", "midi", "mod", "xm", "s3m", "it", "mmp", "mmpz"];

/// `BrowserComponent::openFile`, in the C++ branch order.
pub fn open_file(file_name: &str, input: &OpenInputs) -> OpenAction {
    if input.is_generator_preset_file {
        return OpenAction::GeneratorPreset;
    }
    if input.is_plugin_preset_file
        && (!has_extension(file_name, &["lynxpreset"]) || input.lynx_preset_reads)
    {
        return OpenAction::PluginPreset;
    }
    if has_extension(file_name, SOUNDFONT_EXTENSIONS) {
        return OpenAction::SoundFont;
    }
    if input.is_sampler_instrument_file {
        return OpenAction::SamplerInstrument;
    }
    let audio = is_audio(file_name);
    if audio && has_extension(file_name, &["speech"]) {
        return OpenAction::SpeechThenSample;
    }
    if audio {
        return OpenAction::AudioSample;
    }
    // FL's mixer preset or LYNX's mixer track state, onto the selected mixer tracks — only
    // when the callback is set and takes the file; otherwise a `.fst` falls through to the
    // synth-preset branch below.
    if has_extension(file_name, MIXER_PRESET_EXTENSIONS)
        && input.has_mixer_preset_handler
        && input.mixer_preset_takes_file
    {
        return OpenAction::MixerPreset;
    }
    if has_extension(file_name, FL_PRESET_EXTENSIONS) {
        if input.is_fl_preset_of_plugin {
            return OpenAction::FlPluginPreset;
        }
        if input.native_preset_found {
            return OpenAction::NativeSynthPreset;
        }
        return match input.fl_preset_synth {
            None => OpenAction::Nothing, // the data could not be read: a silent return
            Some(true) => OpenAction::BuiltinSynthPreset,
            Some(false) => OpenAction::UnsupportedSynthPreset,
        };
    }
    if has_extension(file_name, PROJECT_EXTENSIONS) && input.has_project_handler {
        return OpenAction::OpenProject;
    }
    OpenAction::Nothing
}

/// What `fileSelected` decided to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectAction {
    /// A MIDI file plays on the selected channel (the sample preview stops first).
    MidiPreview,
    /// A MIDI file is only shown on the strip (no preview asked, missing, or MIDI preview off).
    MidiStripOnly,
    /// The first preset of a SoundFont previews.
    SoundFontPreset,
    /// An audio file previews in the engine (and becomes the previewed file).
    AudioPreview,
    /// An audio file is shown on the strip without playing.
    StripOnly,
    /// Nothing happens (a non-audio file, or a SoundFont with no readable first preset).
    Nothing,
}

/// The decision `fileSelected` reached, with its side conditions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub action: SelectAction,
    /// `stopMidiPreview` runs before the branch: a preview was asked or the file is MIDI.
    pub stops_midi_preview: bool,
}

/// What the host answered for `fileSelected`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectInputs {
    /// The `preview` argument (asked for: a click that previews, Shift+Click, Play...).
    pub preview_asked: bool,
    /// `BrowserComponent::autoPreview`.
    pub auto_preview: bool,
    /// `forcePreview` (Live's Shift+Enter / → preview even with the automatic preview off).
    pub force_preview: bool,
    /// The file exists on disk.
    pub exists: bool,
    /// `midipreview::enabled()` (the extra's switch).
    pub midi_preview_enabled: bool,
    /// `firstSoundFontPreset` found a bank/program in the SoundFont.
    pub soundfont_preset_found: bool,
}

/// `BrowserComponent::fileSelected`'s routing, in the C++ order. `is_audio` is the file test
/// itself (`isAudio`), handed in so a SoundFont that is also audio would fall through exactly
/// as the C++ falls through.
pub fn file_selected(file_name: &str, audio: bool, input: &SelectInputs) -> Selection {
    let preview = preview_wanted(input.preview_asked, input.auto_preview, input.force_preview);
    let midi = has_extension(file_name, &["mid", "midi"]);
    let stops = preview || midi;
    if midi {
        let action = if preview && input.exists && input.midi_preview_enabled {
            SelectAction::MidiPreview
        } else {
            SelectAction::MidiStripOnly
        };
        return Selection { action, stops_midi_preview: stops };
    }
    if preview && has_extension(file_name, SOUNDFONT_EXTENSIONS) && input.exists {
        // the C++ returns here whether or not a first preset was found (no fall-through to audio)
        let action = if input.soundfont_preset_found {
            SelectAction::SoundFontPreset
        } else {
            SelectAction::Nothing
        };
        return Selection { action, stops_midi_preview: stops };
    }
    if !audio {
        return Selection { action: SelectAction::Nothing, stops_midi_preview: stops };
    }
    let action = if preview && input.exists {
        SelectAction::AudioPreview
    } else {
        SelectAction::StripOnly
    };
    Selection { action, stops_midi_preview: stops }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> OpenInputs {
        OpenInputs::default()
    }

    // BrowserComponent::openFile (branch order, gate by gate)
    #[test]
    fn browser_open_file_decision_order() {
        // a generator preset wins over everything, whatever the extension
        let i = OpenInputs { is_generator_preset_file: true, is_plugin_preset_file: true, ..base() };
        assert_eq!(open_file("x.fst", &i), OpenAction::GeneratorPreset);

        // a plugin preset: a `.lynxpreset` only when it reads
        let i = OpenInputs { is_plugin_preset_file: true, ..base() };
        assert_eq!(open_file("x.lynxpreset", &i), OpenAction::Nothing);
        assert_eq!(
            open_file("x.lynxpreset", &OpenInputs { lynx_preset_reads: true, ..i }),
            OpenAction::PluginPreset
        );
        assert_eq!(open_file("x.vstpreset", &i), OpenAction::PluginPreset);

        assert_eq!(open_file("kit.sf2", &base()), OpenAction::SoundFont);
        assert_eq!(open_file("kit.SFZ", &base()), OpenAction::SoundFont);
        let i = OpenInputs { is_sampler_instrument_file: true, ..base() };
        assert_eq!(open_file("inst.gig", &i), OpenAction::SamplerInstrument);

        assert_eq!(open_file("line.speech", &base()), OpenAction::SpeechThenSample);
        assert_eq!(open_file("kick.wav", &base()), OpenAction::AudioSample);
    }

    #[test]
    fn browser_open_file_presets_and_projects() {
        // the mixer handler set and taking it wins over the synth-preset reading of a `.fst`
        let took = OpenInputs { has_mixer_preset_handler: true, mixer_preset_takes_file: true, fl_preset_synth: Some(true), ..base() };
        assert_eq!(open_file("track.fst", &took), OpenAction::MixerPreset);
        // handler set but refusing: falls through to the preset branch
        let refused = OpenInputs { mixer_preset_takes_file: false, ..took };
        assert_eq!(open_file("track.fst", &refused), OpenAction::BuiltinSynthPreset);
        // no handler at all: the same fall-through
        let none = OpenInputs { has_mixer_preset_handler: false, mixer_preset_takes_file: true, fl_preset_synth: Some(true), ..base() };
        assert_eq!(open_file("track.fst", &none), OpenAction::BuiltinSynthPreset);
        assert_eq!(open_file("track.lynxtrack", &none), OpenAction::Nothing); // not a preset branch file

        // the `.fst`/`.gmsynth` branch: plugin preset, then native, then the decoded synth
        let i = OpenInputs { is_fl_preset_of_plugin: true, native_preset_found: true, ..base() };
        assert_eq!(open_file("p.fst", &i), OpenAction::FlPluginPreset);
        let i = OpenInputs { native_preset_found: true, fl_preset_synth: Some(true), ..base() };
        assert_eq!(open_file("p.gmsynth", &i), OpenAction::NativeSynthPreset);
        let i = OpenInputs { fl_preset_synth: None, ..base() };
        assert_eq!(open_file("p.fst", &i), OpenAction::Nothing);
        let i = OpenInputs { fl_preset_synth: Some(false), ..base() };
        assert_eq!(open_file("p.fst", &i), OpenAction::UnsupportedSynthPreset);

        // projects last, and only with a handler
        assert_eq!(open_file("song.flp", &base()), OpenAction::Nothing);
        let i = OpenInputs { has_project_handler: true, ..base() };
        assert_eq!(open_file("song.flp", &i), OpenAction::OpenProject);
        assert_eq!(open_file("tune.xm", &i), OpenAction::OpenProject);
        assert_eq!(open_file("notes.txt", &i), OpenAction::Nothing);
    }

    fn sel() -> SelectInputs {
        SelectInputs { preview_asked: true, auto_preview: true, exists: true, midi_preview_enabled: true, ..Default::default() }
    }

    // BrowserComponent::fileSelected
    #[test]
    fn browser_file_selected_routing() {
        // MIDI: previewed only when asked (after auto/force), present and enabled
        assert_eq!(file_selected("a.mid", false, &sel()).action, SelectAction::MidiPreview);
        let off = SelectInputs { midi_preview_enabled: false, ..sel() };
        let r = file_selected("a.mid", false, &off);
        assert_eq!(r.action, SelectAction::MidiStripOnly);
        assert!(r.stops_midi_preview); // a MIDI file always stops the MIDI preview first
        let missing = SelectInputs { exists: false, ..sel() };
        assert_eq!(file_selected("a.MIDI", false, &missing).action, SelectAction::MidiStripOnly);
        let unasked = SelectInputs { preview_asked: false, ..sel() };
        // automatic preview off and nothing forced: shown only, MIDI preview still stopped
        let quiet = SelectInputs { auto_preview: false, ..unasked };
        let r = file_selected("a.mid", false, &quiet);
        assert_eq!(r.action, SelectAction::MidiStripOnly);
        assert!(r.stops_midi_preview);
        // forced (Shift+Enter sets forcePreview and asks) previews even with automatic preview off
        let forced = SelectInputs { preview_asked: true, force_preview: true, ..quiet };
        assert_eq!(file_selected("a.mid", false, &forced).action, SelectAction::MidiPreview);

        // SoundFont: only its first preset previews; none found and not audio is nothing
        let sf = SelectInputs { soundfont_preset_found: true, ..sel() };
        assert_eq!(file_selected("k.sf2", false, &sf).action, SelectAction::SoundFontPreset);
        let sf_none = SelectInputs { soundfont_preset_found: false, ..sel() };
        assert_eq!(file_selected("k.sf2", false, &sf_none).action, SelectAction::Nothing);
        // no preset found: the C++ returns inside the SoundFont branch, never falling through to audio
        assert_eq!(file_selected("k.sf2", true, &sf_none).action, SelectAction::Nothing);

        // audio: previews when asked and present, else strip only; no preview, no MIDI stop
        assert_eq!(file_selected("k.wav", true, &sel()).action, SelectAction::AudioPreview);
        let r = file_selected("k.wav", true, &SelectInputs { exists: false, ..sel() });
        assert_eq!(r.action, SelectAction::StripOnly);
        let r = file_selected("k.wav", true, &quiet);
        assert_eq!(r.action, SelectAction::StripOnly);
        assert!(!r.stops_midi_preview);
        // a non-audio, non-MIDI, non-SoundFont file: nothing
        assert_eq!(file_selected("r.fst", false, &sel()).action, SelectAction::Nothing);
    }
}
