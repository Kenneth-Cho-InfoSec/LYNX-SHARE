//! Port of `src/core/BrowserSend.h`: FL's "Send to selected channel or focused plugin" and FL's preview
//! length (5 seconds unless "Full sample preview"). Used by `src/ui/BrowserComponent.h`; playing the
//! preview stays the engine's.

/// What a Browser item is to the send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// An audio file.
    Sample,
    /// .sf2 / .sf3 / .sfz.
    SoundFont,
    /// A hosted plugin's preset.
    PluginPreset,
    /// A preset of one of LYNX's generators, or an FL synth preset LYNX converts.
    GeneratorPreset,
    /// A Plugin database generator.
    Generator,
    /// A Plugin database effect.
    Effect,
    /// Projects, MIDI files, mixer presets: not something a channel takes.
    Other,
}

/// The selected channel, as the send sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    None,
    /// A Sampler (or the drum generators that become one, the Granulizer, Wave Traveller).
    PlaysSample,
    /// A LYNX Soundfont channel.
    SoundFont,
    /// A hosted plugin.
    Plugin,
    /// Any other generator.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The channel's sample is replaced.
    SampleIntoSelected,
    /// The selected channel can't take a sample: a new Sampler channel, as Enter does.
    SampleNewChannel,
    /// The SoundFont replaces the selected Soundfont channel's.
    FontIntoSelected,
    FontNewChannel,
    /// The focused plugin window's plugin (else the selected channel's plugin) loads the preset.
    PresetToFocusedPlugin,
    /// LYNX's generator presets open as they do on a double-click.
    GeneratorPresetChannel,
    /// A Plugin database generator replaces the selected channel's generator (FL's Enter).
    ReplaceSelected,
    /// ... or becomes a new channel when no channel is selected.
    NewChannel,
    /// A Plugin database effect: into the selected mixer insert.
    EffectToInsert,
}

/// FL manual browser.htm › File menu: "Send to selected channel or focused plugins"; › Actions:
/// "Enter: Replaces the channel with the selected item". `focused_plugin`: a plugin window was the last
/// one focused.
pub fn decide(item: Item, selected: Channel, focused_plugin: bool) -> Action {
    match item {
        Item::Sample => {
            if selected == Channel::PlaysSample {
                Action::SampleIntoSelected
            } else {
                Action::SampleNewChannel
            }
        }
        Item::SoundFont => {
            if selected == Channel::SoundFont {
                Action::FontIntoSelected
            } else {
                Action::FontNewChannel
            }
        }
        Item::PluginPreset => {
            if focused_plugin || selected == Channel::Plugin {
                Action::PresetToFocusedPlugin
            } else {
                Action::None
            }
        }
        Item::GeneratorPreset => Action::GeneratorPresetChannel,
        Item::Generator => {
            if selected == Channel::None {
                Action::NewChannel
            } else {
                Action::ReplaceSelected
            }
        }
        Item::Effect => Action::EffectToInsert,
        Item::Other => Action::None,
    }
}

// --- FL's preview length ----------------------------------------------------------------------
/// FL's preview length (manual browser.htm › Browser Menu): 5 seconds unless "Full sample preview".
pub const DEFAULT_SECONDS: f64 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    /// First frame.
    pub start: i64,
    /// One past the last frame played.
    pub end: i64,
    /// Ends before the file does (a short fade-out there, no click).
    pub capped: bool,
}

/// The part of a file of `frames` frames at `sample_rate` a preview plays: from `start_fraction` (0..1)
/// for `seconds` of the file's time, or to the end when `full` or the file is shorter.
pub fn range(frames: i64, sample_rate: f64, start_fraction: f64, full: bool, seconds: f64) -> Range {
    let mut r = Range::default();
    if frames <= 0 {
        return r;
    }
    let clamped = start_fraction.clamp(0.0, 1.0);
    r.start = (frames - 1).min((frames as f64 * clamped) as i64);
    r.end = frames;
    if !full && sample_rate > 0.0 && seconds > 0.0 {
        let limit = (seconds * sample_rate + 0.5) as i64;
        if r.start + limit < frames {
            r.end = r.start + limit;
            r.capped = true;
        }
    }
    r
}

/// The fade-out at a capped end, in device samples (10 ms).
pub fn fade_samples(device_rate: f64) -> i32 {
    ((device_rate * 0.01) as i32).max(1)
}

/// The gain of a sample `left` samples before the end.
pub fn fade_gain(left: f64, fade: i32) -> f32 {
    if left >= fade as f64 { 1.0 } else { (left / fade as f64).max(0.0) as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Browser190izTests.inc
    #[test]
    fn browser190iz_send_to_selected_channel_or_focused_plugin() {
        assert_eq!(decide(Item::Sample, Channel::PlaysSample, false), Action::SampleIntoSelected);
        assert_eq!(decide(Item::Sample, Channel::Plugin, true), Action::SampleNewChannel);
        assert_eq!(decide(Item::Sample, Channel::None, false), Action::SampleNewChannel);
        assert_eq!(decide(Item::SoundFont, Channel::SoundFont, false), Action::FontIntoSelected);
        assert_eq!(decide(Item::SoundFont, Channel::PlaysSample, false), Action::FontNewChannel);
        assert_eq!(decide(Item::PluginPreset, Channel::Other, true), Action::PresetToFocusedPlugin);
        assert_eq!(decide(Item::PluginPreset, Channel::Plugin, false), Action::PresetToFocusedPlugin);
        assert_eq!(decide(Item::PluginPreset, Channel::PlaysSample, false), Action::None);
        assert_eq!(decide(Item::GeneratorPreset, Channel::None, false), Action::GeneratorPresetChannel);
        assert_eq!(decide(Item::Generator, Channel::PlaysSample, false), Action::ReplaceSelected);
        assert_eq!(decide(Item::Generator, Channel::None, false), Action::NewChannel);
        assert_eq!(decide(Item::Effect, Channel::None, true), Action::EffectToInsert);
        assert_eq!(decide(Item::Other, Channel::PlaysSample, true), Action::None);
    }

    #[test]
    fn browser190iz_preview_plays_five_seconds_unless_full() {
        let mut r = range(12 * 48000, 48000.0, 0.0, false, DEFAULT_SECONDS);
        assert_eq!((r.start, r.end, r.capped), (0, 5 * 48000, true));
        r = range(12 * 48000, 48000.0, 0.0, true, DEFAULT_SECONDS);
        assert_eq!((r.end, r.capped), (12 * 48000, false));
        r = range(3 * 44100, 44100.0, 0.0, false, DEFAULT_SECONDS);
        assert_eq!((r.end, r.capped), (3 * 44100, false));
        r = range(12 * 48000, 48000.0, 0.5, false, DEFAULT_SECONDS);
        assert_eq!((r.start, r.end, r.capped), (6 * 48000, 11 * 48000, true));
        r = range(12 * 48000, 48000.0, 0.9, false, DEFAULT_SECONDS);
        assert_eq!((r.end, r.capped), (12 * 48000, false));
        assert_eq!(range(100, 48000.0, 2.0, false, DEFAULT_SECONDS).start, 99);
        assert_eq!(range(100, 48000.0, -1.0, false, DEFAULT_SECONDS).start, 0);
        assert_eq!(range(0, 48000.0, 0.0, false, DEFAULT_SECONDS).end, 0);
        assert_eq!(fade_samples(48000.0), 480);
        assert_eq!(fade_gain(1000.0, 480), 1.0);
        assert_eq!(fade_gain(240.0, 480), 0.5);
        assert_eq!(fade_gain(-1.0, 480), 0.0);
    }
}
