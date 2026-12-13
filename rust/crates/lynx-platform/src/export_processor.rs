//! Port of the portable logic of `src/plugin/ExportProcessor.cpp`: a hosted LYNX engine as a plugin processor. The
//! JUCE `AudioProcessor` (audio callback, editor, host parameter gestures) is the host side, behind
//! [`crate::plugin_host::AudioProcessorHost`]; what is independent of it lives here.
//!
//! The engine model is `lynx-core`'s `Song`: the entry's instrument or effect is matched against it, the side-chain
//! track is added, and a parameter's value is snapped to an engine's steps.

use crate::export_catalog::Entry;
use lynx_core::song::{EffectKind, InstrumentKind, MixerTrack, Song};

/// One host parameter: an engine parameter index, its order in the slot, and its 0..1 value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parameter {
    pub engine_index: i32,
    pub slot_order: i32,
    /// > 0: whole steps over 0..1
    pub steps: i32,
    pub initial: f32,
    pub value: f32,
}

impl Parameter {
    pub fn new(engine_index: i32, slot_order: i32, steps: i32, initial: f32) -> Self {
        Self { engine_index, slot_order, steps, initial, value: initial }
    }

    /// A stepped engine parameter takes only its steps.
    pub fn snapped(&self, v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if self.steps > 0 {
            (v * self.steps as f32).round() / self.steps as f32
        } else {
            v
        }
    }

    pub fn set_value(&mut self, v: f32) {
        self.value = self.snapped(v);
    }

    /// The host's step count (a plain parameter keeps JUCE's default).
    pub fn num_steps(&self) -> Option<i32> {
        (self.steps > 0).then_some(self.steps + 1)
    }

    pub fn is_discrete(&self) -> bool {
        self.steps > 0
    }
}

/// The side-chain bus as the host offers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideChain {
    #[default]
    Disabled,
    Mono,
    Stereo,
}

/// Whether a bus layout is supported: the main output is stereo; an instrument takes anything else; an effect needs a
/// stereo main input and a side-chain bus that is off, mono or stereo (round 188b).
pub fn buses_layout_supported(instrument: bool, main_output_stereo: bool, main_input_stereo: bool, side: SideChain) -> bool {
    if !main_output_stereo {
        return false;
    }
    if instrument {
        return true;
    }
    main_input_stereo && matches!(side, SideChain::Disabled | SideChain::Mono | SideChain::Stereo)
}

/// A hosted processor's tail: an instrument has none, an effect 10 s.
pub fn tail_length_seconds(instrument: bool) -> f64 {
    if instrument {
        0.0
    } else {
        10.0
    }
}

/// Only an instrument accepts MIDI; nothing produces it.
pub fn accepts_midi(instrument: bool) -> bool {
    instrument
}

/// Whether a loaded state belongs to this plugin (the C++ `matches`).
pub fn state_matches(song: &Song, instrument: bool, effect: Option<EffectKind>, synth: Option<InstrumentKind>) -> bool {
    if instrument {
        song.channels.size() == 1 && song.channels[0].instrument == synth.unwrap_or_default()
    } else {
        (song.mixer.size() == 2 || song.mixer.size() == 3)
            && song.mixer[1].effects.size() == 1
            && song.mixer[1].effects[0].kind == effect.unwrap_or_default()
    }
}

/// Whether a state can be loaded: there is data, it parsed, and it is this plugin's.
pub fn state_load_allowed(has_data: bool, parsed: bool, matches: bool) -> bool {
    has_data && parsed && matches
}

/// The side-chain track of an effect's song: the host's side-chain bus is its input and it goes nowhere else. States
/// saved before it existed (Master + Insert 1) get it on load.
pub fn add_side_track(song: &mut Song) {
    if song.mixer.size() != 2 {
        return;
    }
    let mixer = song.mixer.edit();
    mixer.resize(3, MixerTrack::default());
    mixer[2].name = "Sidechain".to_owned();
    mixer[2].effects.clear();
    mixer[2].to_master = false;
    if mixer[1].effects.size() > 0 && mixer[1].effects[0].sidechain < 0 {
        mixer[1].effects[0].sidechain = 2;
    }
}

/// The song a new plugin instance starts with: Master + Insert 1 (and the side-chain track for an effect), no demo
/// notes or playlist. The engine's channel defaults stand in for the C++ bank presets (`LynxBanks` is not in this crate).
pub fn make_song(entry: &Entry) -> Song {
    let mut song = Song::default();
    song.channels.clear();
    song.mixer.clear();
    song.mixer.push(MixerTrack { name: "Master".to_owned(), ..MixerTrack::default() });
    song.mixer.push(MixerTrack { name: "Insert 1".to_owned(), ..MixerTrack::default() });
    song.mixer[0].effects.clear();
    song.mixer[1].effects.clear();
    for pattern in &mut song.patterns {
        pattern.notes.clear();
    }
    song.playlist.clear();
    if entry.instrument {
        let mut channel = lynx_core::song::ChannelDef::default();
        channel.instrument = entry.synth.unwrap_or_default();
        channel.name = entry.name.clone();
        channel.mixer_track = 0;
        song.channels.push(channel);
    } else {
        let mut slot = lynx_core::song::EffectSlot { kind: entry.effect.unwrap_or_default(), ..Default::default() };
        slot.smart_disable = false; // a host decides when it is silent
        song.mixer[1].effects.push(slot);
        add_side_track(&mut song);
    }
    song
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_catalog::catalog;

    #[test]
    fn parameter_steps() {
        let mut p = Parameter::new(3, 0, 4, 0.0);
        assert_eq!(p.snapped(-1.0), 0.0);
        assert_eq!(p.snapped(2.0), 1.0);
        assert_eq!(p.snapped(0.3), 0.25);
        assert_eq!(p.snapped(0.4), 0.5);
        p.set_value(0.6);
        assert_eq!(p.value, 0.5);
        assert_eq!(p.num_steps(), Some(5));
        assert!(p.is_discrete());
        let plain = Parameter::new(0, 0, 0, 0.25);
        assert_eq!(plain.snapped(0.333), 0.333);
        assert_eq!(plain.num_steps(), None);
        assert!(!plain.is_discrete());
    }

    #[test]
    fn bus_layouts() {
        assert!(buses_layout_supported(true, true, false, SideChain::Disabled));
        assert!(!buses_layout_supported(true, false, true, SideChain::Stereo));
        assert!(buses_layout_supported(false, true, true, SideChain::Disabled));
        assert!(buses_layout_supported(false, true, true, SideChain::Mono));
        assert!(buses_layout_supported(false, true, true, SideChain::Stereo));
        assert!(!buses_layout_supported(false, true, false, SideChain::Stereo));
        assert_eq!(tail_length_seconds(true), 0.0);
        assert_eq!(tail_length_seconds(false), 10.0);
        assert!(accepts_midi(true) && !accepts_midi(false));
    }

    #[test]
    fn songs_match_and_get_their_side_track() {
        let entries = catalog().unwrap();
        let effect = entries.iter().find(|e| !e.instrument).unwrap();
        let instrument = entries.iter().find(|e| e.instrument).unwrap();
        let mut fx = make_song(effect);
        assert_eq!(fx.mixer.size(), 3);
        assert_eq!(fx.mixer[2].name, "Sidechain");
        assert!(!fx.mixer[2].to_master);
        assert_eq!(fx.mixer[1].effects[0].sidechain, 2);
        assert!(state_matches(&fx, false, effect.effect, effect.synth));
        assert!(state_load_allowed(true, true, true));
        assert!(!state_load_allowed(false, true, true));
        assert!(!state_load_allowed(true, false, true));
        assert!(!state_load_allowed(true, true, false));
        // an old state without the side track gets it, and an existing sidechain is kept
        fx.mixer.edit().pop();
        fx.mixer.edit()[1].effects.edit()[0].sidechain = -1;
        add_side_track(&mut fx);
        assert_eq!(fx.mixer.size(), 3);
        assert_eq!(fx.mixer[1].effects[0].sidechain, 2);
        add_side_track(&mut fx);
        assert_eq!(fx.mixer.size(), 3);
        let inst = make_song(instrument);
        assert_eq!(inst.channels.size(), 1);
        assert_eq!(inst.channels[0].instrument, instrument.synth.unwrap());
        assert_eq!(inst.channels[0].mixer_track, 0);
        assert_eq!(inst.mixer.size(), 2);
        assert!(state_matches(&inst, true, instrument.effect, instrument.synth));
        // the wrong engine is not this plugin's state
        assert!(!state_matches(&inst, false, effect.effect, effect.synth));
    }
}
