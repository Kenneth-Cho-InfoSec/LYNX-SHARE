//! Port of `src/core/BrowserSend.h`: FL's "Send to selected channel or focused plugin"
//! decision and preview-length helpers. Pure logic, no JUCE. Tests from
//! `tests/Browser190izTests.inc`.

/// What a Browser item is to the send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Sample,
    SoundFont,
    PluginPreset,
    GeneratorPreset,
    Generator,
    Effect,
    Other,
}

/// The selected channel, as the send sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    None,
    PlaysSample,
    SoundFont,
    Plugin,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    SampleIntoSelected,
    SampleNewChannel,
    FontIntoSelected,
    FontNewChannel,
    PresetToFocusedPlugin,
    GeneratorPresetChannel,
    ReplaceSelected,
    NewChannel,
    EffectToInsert,
}

/// FL manual browser.htm: "Send to selected channel or focused plugins - Content will be sent to the selected
/// Channel or Plugin as noted"; "Enter: Replaces the channel with the selected item".
/// `focused_plugin`: a plugin window was the last one focused.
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

/// FL's preview length (5 s default).
pub const DEFAULT_SECONDS: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// first frame
    pub start: i64,
    /// one past the last frame played
    pub end: i64,
    /// ends before the file does (a short fade-out there, no click)
    pub capped: bool,
}

impl Default for Range {
    fn default() -> Self {
        Self { start: 0, end: 0, capped: false }
    }
}

/// The part of a file of `frames` frames at `sample_rate` a preview plays.
pub fn range(frames: i64, sample_rate: f64, start_fraction: f64, full: bool, seconds: f64) -> Range {
    let mut r = Range::default();
    if frames <= 0 {
        return r;
    }
    let clamped = start_fraction.clamp(0.0, 1.0);
    r.start = ((frames - 1) as f64).min((frames as f64) * clamped) as i64;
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

pub fn range_default(frames: i64, sample_rate: f64, start_fraction: f64, full: bool) -> Range {
    range(frames, sample_rate, start_fraction, full, DEFAULT_SECONDS)
}

/// The fade-out at a capped end, in device samples (10 ms).
pub fn fade_samples(device_rate: f64) -> i32 {
    ((device_rate * 0.01) as i32).max(1)
}

pub fn fade_gain(left: f64, fade: i32) -> f32 {
    if left >= fade as f64 {
        1.0
    } else {
        (left / fade as f64).max(0.0) as f32
    }
}
