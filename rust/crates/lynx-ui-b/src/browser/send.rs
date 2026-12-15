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

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Browser190izTests.inc: browser190iz_send_to_selected_channel_or_focused_plugin
    #[test]
    fn browser190iz_send_to_selected_channel_or_focused_plugin() {
        use Action as A;
        use Channel as C;
        use Item as I;
        assert_eq!(decide(I::Sample, C::PlaysSample, false), A::SampleIntoSelected);
        assert_eq!(decide(I::Sample, C::Plugin, true), A::SampleNewChannel); // as Enter: a new Sampler channel
        assert_eq!(decide(I::Sample, C::None, false), A::SampleNewChannel);
        assert_eq!(decide(I::SoundFont, C::SoundFont, false), A::FontIntoSelected);
        assert_eq!(decide(I::SoundFont, C::PlaysSample, false), A::FontNewChannel);
        // a plugin preset goes to the focused plugin window, else to the selected channel's plugin
        assert_eq!(decide(I::PluginPreset, C::Other, true), A::PresetToFocusedPlugin);
        assert_eq!(decide(I::PluginPreset, C::Plugin, false), A::PresetToFocusedPlugin);
        assert_eq!(decide(I::PluginPreset, C::PlaysSample, false), A::None);
        assert_eq!(decide(I::GeneratorPreset, C::None, false), A::GeneratorPresetChannel);
        // FL's Enter on a generator: it replaces the selected channel
        assert_eq!(decide(I::Generator, C::PlaysSample, false), A::ReplaceSelected);
        assert_eq!(decide(I::Generator, C::None, false), A::NewChannel);
        assert_eq!(decide(I::Effect, C::None, true), A::EffectToInsert);
        assert_eq!(decide(I::Other, C::PlaysSample, true), A::None);
    }

    // Edge cases from the C++ switch: focus only changes a plugin preset's send, and every
    // item has a defined action for every channel.
    #[test]
    fn send_matrix_edges() {
        use Action as A;
        use Channel as C;
        use Item as I;
        let channels = [C::None, C::PlaysSample, C::SoundFont, C::Plugin, C::Other];
        for selected in channels {
            for focused in [false, true] {
                assert_eq!(decide(I::Sample, selected, focused), if selected == C::PlaysSample { A::SampleIntoSelected } else { A::SampleNewChannel });
                assert_eq!(decide(I::SoundFont, selected, focused), if selected == C::SoundFont { A::FontIntoSelected } else { A::FontNewChannel });
                assert_eq!(
                    decide(I::PluginPreset, selected, focused),
                    if focused || selected == C::Plugin { A::PresetToFocusedPlugin } else { A::None }
                );
                assert_eq!(decide(I::GeneratorPreset, selected, focused), A::GeneratorPresetChannel);
                assert_eq!(decide(I::Generator, selected, focused), if selected == C::None { A::NewChannel } else { A::ReplaceSelected });
                assert_eq!(decide(I::Effect, selected, focused), A::EffectToInsert);
                assert_eq!(decide(I::Other, selected, focused), A::None);
            }
        }
    }

    // tests/Browser190izTests.inc: browser190iz_preview_plays_five_seconds_unless_full
    #[test]
    fn browser190iz_preview_plays_five_seconds_unless_full() {
        let range = |frames, rate, frac, full| range_default(frames, rate, frac, full);
        // a 12 s file at 48 kHz: 5 s from the start, capped (faded)
        let mut r = range(12 * 48000, 48000.0, 0.0, false);
        assert!(r.start == 0 && r.end == 5 * 48000 && r.capped);
        // full: to the end
        r = range(12 * 48000, 48000.0, 0.0, true);
        assert!(r.end == 12 * 48000 && !r.capped);
        // a 3 s one-shot plays whole
        r = range(3 * 44100, 44100.0, 0.0, false);
        assert!(r.end == 3 * 44100 && !r.capped);
        // Shift+Click at the middle: 5 s from there; near the end: to the end
        r = range(12 * 48000, 48000.0, 0.5, false);
        assert!(r.start == 6 * 48000 && r.end == 11 * 48000 && r.capped);
        r = range(12 * 48000, 48000.0, 0.9, false);
        assert!(r.end == 12 * 48000 && !r.capped);
        // out-of-range fractions and empty files
        assert_eq!(range(100, 48000.0, 2.0, false).start, 99);
        assert_eq!(range(100, 48000.0, -1.0, false).start, 0);
        assert_eq!(range(0, 48000.0, 0.0, false).end, 0);
        // the fade-out: 10 ms
        assert_eq!(fade_samples(48000.0), 480);
        assert_eq!(fade_gain(1000.0, 480), 1.0);
        assert_eq!(fade_gain(240.0, 480), 0.5);
        assert_eq!(fade_gain(-1.0, 480), 0.0);
    }

    // Edges from the C++ arithmetic: a one-frame file, the exact 5 s boundary (strict `<`),
    // a zero / negative rate or length (no cap), and the default-length wrapper.
    #[test]
    fn preview_range_edges() {
        let range = |frames, rate, frac, full| range_default(frames, rate, frac, full);
        assert_eq!(range(1, 48000.0, 0.0, false), Range { start: 0, end: 1, capped: false });
        // start + limit == frames: the file ends exactly there, so it is not capped
        let frames = 5 * 48000;
        assert_eq!(range(frames, 48000.0, 0.0, false), Range { start: 0, end: frames, capped: false });
        // one frame past: capped at 5 s
        assert_eq!(range(frames + 1, 48000.0, 0.0, false), Range { start: 0, end: frames, capped: true });
        // no rate or no length: the whole file, never capped
        assert_eq!(range(1000, 0.0, 0.25, false), Range { start: 250, end: 1000, capped: false });
        assert_eq!(range(1000, 48000.0, 0.25, false), Range { start: 250, end: 1000, capped: false });
        assert_eq!(range(1000, 48000.0, 0.25, false), range_default(1000, 48000.0, 0.25, false));
        // the fade never becomes zero samples, and rounds down
        assert_eq!(fade_samples(0.0), 1);
        assert_eq!(fade_samples(44100.0), 441);
        assert_eq!(fade_gain(0.0, 441), 0.0);
        assert_eq!(fade_gain(440.5, 441), (440.5f64 / 441.0) as f32);
    }
}
