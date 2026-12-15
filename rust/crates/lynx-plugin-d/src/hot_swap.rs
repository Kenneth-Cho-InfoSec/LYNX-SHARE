//! Hot-swap: the link between the Browser and a device. Port of the pure part of
//! `src/core/HotSwap.h`: what the link targets, whether it still exists, what a file can be
//! for it, and the Browser session that follows Undo. The swaps themselves are not here.

use lynx_core::layoutstyle::Style;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::mixer::{EffectSlot, MAX_EFFECT_PARAMS};
use lynx_core::song::song::Song;
use lynx_core::song::{mixerops, playlistops, rackops};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Effect,
    Channel,
}

/// What the Browser is linked to. The running instance keeps the link valid across a
/// reorder of the chain or the Channel Rack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub instance: u64,
}

impl Target {
    pub fn active(&self) -> bool {
        self.kind != Kind::None && self.instance != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectPlace {
    pub track: i32,
    pub slot: i32,
}

impl EffectPlace {
    pub fn found(&self) -> bool {
        self.track >= 0 && self.slot >= 0
    }
}

pub fn find_effect(song: &Song, instance: u64) -> EffectPlace {
    if instance != 0 {
        for t in 0..song.mixer.size() {
            for s in 0..song.mixer[t].effects.size() {
                if song.mixer[t].effects[s].instance.id == instance {
                    return EffectPlace { track: t as i32, slot: s as i32 };
                }
            }
        }
    }
    EffectPlace { track: -1, slot: -1 }
}

pub fn find_channel(song: &Song, instance: u64) -> i32 {
    if instance != 0 {
        for c in 0..song.channels.size() {
            if song.channels[c].instance.id == instance {
                return c as i32;
            }
        }
    }
    -1
}

pub fn target_of_effect(song: &Song, track: i32, slot: i32) -> Target {
    if track < 0
        || track as usize >= song.mixer.size()
        || slot < 0
        || slot as usize >= song.mixer[track as usize].effects.size()
    {
        return Target::default();
    }
    Target { kind: Kind::Effect, instance: song.mixer[track as usize].effects[slot as usize].instance.id }
}

pub fn target_of_channel(song: &Song, channel: i32) -> Target {
    if channel < 0 || channel as usize >= song.channels.size() {
        return Target::default();
    }
    Target { kind: Kind::Channel, instance: song.channels[channel as usize].instance.id }
}

/// The linked device still exists (it was not deleted, the project was not replaced).
pub fn exists(song: &Song, target: &Target) -> bool {
    match target.kind {
        Kind::Effect => find_effect(song, target.instance).found(),
        Kind::Channel => find_channel(song, target.instance) >= 0,
        Kind::None => false,
    }
}

/// A channel whose sound is a sample file: hot-swap offers samples for it.
pub fn plays_sample(c: &ChannelDef) -> bool {
    matches!(
        c.instrument,
        InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Kick
            | InstrumentKind::Snare
            | InstrumentKind::Hat
            | InstrumentKind::Clap
            | InstrumentKind::Granulizer
            | InstrumentKind::Wavetraveller
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Candidate {
    #[default]
    None,
    Effect,
    Generator,
    EffectPreset,
    SynthPreset,
    Sample,
}

/// The lower-case extension including its dot, or empty when the name has none after the
/// last path separator.
pub fn lower_extension(file_name: &str) -> String {
    let dot = file_name.rfind('.');
    let slash = file_name.rfind(['/', '\\']);
    match dot {
        Some(dot) if slash.is_none_or(|slash| dot > slash) => file_name[dot..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// What a file can be for the linked device (by its extension; the content decides when
/// it is loaded).
pub fn candidate_for(song: &Song, target: &Target, file_name: &str) -> Candidate {
    let ext = lower_extension(file_name);
    if target.kind == Kind::Effect {
        return if find_effect(song, target.instance).found() && (ext == ".fst" || ext == ".lynxpreset") {
            Candidate::EffectPreset
        } else {
            Candidate::None
        };
    }
    if target.kind == Kind::Channel {
        let channel = find_channel(song, target.instance);
        if channel < 0 {
            return Candidate::None;
        }
        if ext == ".fst" || ext == ".gmsynth" {
            return Candidate::SynthPreset;
        }
        if lynx_core::samplefiles::is_sample_extension(&ext)
            && plays_sample(&song.channels[channel as usize])
        {
            return Candidate::Sample;
        }
    }
    Candidate::None
}

/// The default hot-swap key (Q) acts only in the Clip-launch layout; a key the user bound
/// himself works in every layout.
pub fn key_acts_in_layout(style: Style, default_keys: bool) -> bool {
    style == Style::ClipLaunch || !default_keys
}

/// The Browser's side of the link: what it is linked to and what it showed before, put
/// back when the mode ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub target: Target,
    pub earlier: Vec<Target>, // devices this link replaced, oldest first
    pub previous_tab: i32,
    pub previous_search: String,
    pub swaps: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restore {
    pub tab: i32,
    pub search: String,
}

impl Session {
    pub fn active(&self) -> bool {
        self.target.active()
    }

    /// Re-linking while active keeps what the Browser showed before the first link.
    pub fn begin(&mut self, target: Target, tab: i32, search: String) {
        if !self.active() {
            self.previous_tab = tab;
            self.previous_search = search;
        }
        self.target = target;
        self.earlier.clear();
        self.swaps = 0;
    }

    /// A swap put a new device in the linked one's place.
    pub fn retarget(&mut self, target: Target) {
        if !target.active() {
            return;
        }
        if self.target.active() && self.target != target {
            self.earlier.push(self.target);
        }
        self.target = target;
        self.swaps += 1;
    }

    /// A preset or a sample loaded: the device stays.
    pub fn loaded(&mut self) {
        self.swaps += 1;
    }

    /// Ends the mode; returns what the Browser goes back to.
    pub fn end(&mut self) -> Restore {
        let restore = Restore { tab: self.previous_tab, search: std::mem::take(&mut self.previous_search) };
        *self = Self::default();
        restore
    }

    /// The song changed. The linked device is still there: nothing to do. It is gone but a
    /// device this link replaced is back (Undo of a swap): the link moves to that one.
    /// Neither: false, and the caller ends the mode.
    pub fn still_valid(&mut self, song: &Song) -> bool {
        if !self.active() || exists(song, &self.target) {
            return true;
        }
        for i in (0..self.earlier.len()).rev() {
            if exists(song, &self.earlier[i]) {
                self.target = self.earlier[i];
                self.earlier.truncate(i);
                return true;
            }
        }
        false
    }
}

/// Another device into the linked slot. The slot's place in the chain and in the mixer
/// rows, its Mix and its sidechain sources stay; the new device keeps its own on / off
/// state. Returns the link to it (default: the slot is gone).
pub fn swap_effect(song: &mut Song, target: Target, mut fresh: EffectSlot) -> Target {
    let at = find_effect(song, target.instance);
    if target.kind != Kind::Effect || !at.found() {
        return Target::default();
    }
    let slot = &mut song.mixer.edit()[at.track as usize].effects.edit()[at.slot as usize];
    fresh.row = slot.row;
    fresh.mix = slot.mix;
    fresh.smart_disable = slot.smart_disable;
    if mixerops::accepts_sidechain(fresh.kind) {
        fresh.sidechain = slot.sidechain;
        fresh.sidechain2 = slot.sidechain2;
    }
    let instance = fresh.instance.id;
    *slot = fresh;
    Target { kind: Kind::Effect, instance }
}

/// A preset of the same effect into the linked slot: its settings change and the device
/// is on; the instance, and so the link, stays. False when the slot is gone or holds
/// another kind of effect.
pub fn swap_effect_preset(
    song: &mut Song,
    target: Target,
    kind: lynx_core::song::mixer::EffectKind,
    params: &[f32; MAX_EFFECT_PARAMS],
    state: Option<&[u8]>,
    preset_name: &str,
) -> bool {
    let at = find_effect(song, target.instance);
    if target.kind != Kind::Effect || !at.found() {
        return false;
    }
    let slot = &mut song.mixer.edit()[at.track as usize].effects.edit()[at.slot as usize];
    if slot.kind != kind {
        return false;
    }
    slot.params = *params;
    if let Some(state) = state {
        slot.state.assign(state.to_vec());
    }
    slot.preset_name = preset_name.to_owned();
    slot.enabled = true;
    true
}

/// A hosted plugin's own preset file loaded into the linked slot: the device is on.
pub fn preset_loaded_into(song: &mut Song, target: Target) -> bool {
    let at = find_effect(song, target.instance);
    if target.kind != Kind::Effect || !at.found() {
        return false;
    }
    song.mixer.edit()[at.track as usize].effects.edit()[at.slot as usize].enabled = true;
    true
}

/// Another instrument into the linked channel (the place, notes, insert, levels and
/// colour stay). Returns the link to it.
pub fn swap_instrument(song: &mut Song, target: Target, fresh: ChannelDef) -> Target {
    let channel = find_channel(song, target.instance);
    if target.kind != Kind::Channel || channel < 0 || !rackops::replace_generator(song, channel, fresh) {
        return Target::default();
    }
    Target { kind: Kind::Channel, instance: song.channels[channel as usize].instance.id }
}

/// Another sample into the linked channel: the channel and the link stay.
pub fn swap_sample(song: &mut Song, target: Target, path: &str, name: &str) -> bool {
    let channel = find_channel(song, target.instance);
    if target.kind != Kind::Channel
        || channel < 0
        || !plays_sample(&song.channels[channel as usize])
    {
        return false;
    }
    playlistops::audioclips::load_sample_into(&mut song.channels.edit()[channel as usize], path, name, true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::EffectSlot;

    fn song() -> Song {
        let mut song = Song::default();
        song.mixer.edit().resize(2, Default::default());
        song.mixer.edit()[1].effects.push(EffectSlot::default());
        song.mixer.edit()[1].effects.push(EffectSlot::default());
        song.channels.edit().push(ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() });
        song.channels.edit().push(ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() });
        song
    }

    // tests/LiveBrowser190ceTests.inc: the target lookups and existence.
    #[test]
    fn targets_follow_running_instances() {
        let song = song();
        let eq = song.mixer[1].effects[0].instance.id;
        let target = target_of_effect(&song, 1, 1);
        assert!(target.active());
        assert_eq!(target.kind, Kind::Effect);
        assert!(exists(&song, &target));
        assert!(!target_of_effect(&song, 1, 2).active());
        assert!(!target_of_effect(&song, 9, 0).active());
        assert!(!exists(&song, &Target::default()));
        assert_eq!(find_effect(&song, 0), EffectPlace { track: -1, slot: -1 });

        let channel = target_of_channel(&song, 0);
        assert_eq!(channel.kind, Kind::Channel);
        assert_eq!(find_channel(&song, channel.instance), 0);
        assert_eq!(find_channel(&song, 0), -1);
        assert!(!target_of_channel(&song, 9).active());
        assert_eq!(find_effect(&song, eq).slot, 0);
    }

    // tests/LiveBrowser190ceTests.inc: the candidates by file type.
    #[test]
    fn candidates_by_file_type() {
        let song = song();
        let effect = target_of_effect(&song, 1, 0);
        let synth = target_of_channel(&song, 0);
        let sampler = target_of_channel(&song, 1);
        assert_eq!(candidate_for(&song, &effect, "Big Hall.FST"), Candidate::EffectPreset);
        assert_eq!(candidate_for(&song, &effect, "/p/My EQ.lynxpreset"), Candidate::EffectPreset);
        assert_eq!(candidate_for(&song, &effect, "kick.wav"), Candidate::None);
        assert_eq!(candidate_for(&song, &synth, "Lead.fst"), Candidate::SynthPreset);
        assert_eq!(candidate_for(&song, &synth, "x.gmsynth"), Candidate::SynthPreset);
        assert_eq!(candidate_for(&song, &synth, "kick.wav"), Candidate::None);
        assert_eq!(candidate_for(&song, &sampler, "C:\\s\\Kick.WAV"), Candidate::Sample);
        assert_eq!(candidate_for(&song, &sampler, "a.flac"), Candidate::Sample);
        assert_eq!(candidate_for(&song, &sampler, "song.lynx"), Candidate::None);
        assert_eq!(candidate_for(&song, &sampler, "noext"), Candidate::None);
        assert_eq!(candidate_for(&song, &sampler, "/folder.wav/noext"), Candidate::None);
        assert_eq!(candidate_for(&song, &Target::default(), "kick.wav"), Candidate::None);
        let gone = Target { kind: Kind::Effect, instance: 123456789 };
        assert_eq!(candidate_for(&song, &gone, "a.fst"), Candidate::None);
    }

    // tests/LiveBrowser190ceTests.inc: the session restores the Browser and follows Undo.
    #[test]
    fn session_restores_the_browser_and_follows_undo() {
        let mut song = song();
        let mut session = Session::default();
        assert!(!session.active());
        assert!(session.still_valid(&song));
        let first = target_of_effect(&song, 1, 1);
        session.begin(first, 2, "kick".into());
        assert!(session.active());
        assert_eq!(session.target, first);
        assert_eq!(session.swaps, 0);

        let second = target_of_effect(&song, 1, 0);
        session.retarget(second);
        session.loaded();
        assert_eq!(session.swaps, 2);
        assert_eq!(session.earlier, vec![first]);
        assert!(session.still_valid(&song));

        // the second device is deleted: the link returns to the one it replaced
        song.mixer.edit()[1].effects.erase(0);
        assert!(session.still_valid(&song));
        assert_eq!(session.target, first);
        assert!(session.earlier.is_empty());

        // re-linking keeps what the Browser showed before the first link
        session.begin(target_of_channel(&song, 1), 0, String::new());
        assert_eq!(session.previous_tab, 2);
        assert_eq!(session.previous_search, "kick");
        assert!(session.earlier.is_empty());
        assert_eq!(session.swaps, 0);
        session.loaded();
        assert_eq!(session.swaps, 1);

        song.channels.edit().pop();
        assert!(!session.still_valid(&song));
        let restore = session.end();
        assert_eq!(restore, Restore { tab: 2, search: "kick".into() });
        assert!(!session.active());
        assert_eq!(session.swaps, 0);
        assert!(session.still_valid(&song));
    }

    #[test]
    fn default_hot_swap_key_follows_the_layout() {
        assert!(key_acts_in_layout(Style::ClipLaunch, true));
        assert!(!key_acts_in_layout(Style::Pattern, true));
        assert!(!key_acts_in_layout(Style::Simple, true));
        assert!(key_acts_in_layout(Style::Pattern, false));
    }

    fn link_song() -> Song {
        use lynx_core::song::mixer::EffectKind;
        let mut song = Song::default();
        song.mixer.edit().resize(2, Default::default());
        let mut eq = EffectSlot { kind: EffectKind::Eq, row: 0, mix: 1.0, ..Default::default() };
        eq.instance.renew();
        let mut comp = EffectSlot { kind: EffectKind::Compressor, enabled: false, row: 3, mix: 0.5, sidechain: 2, ..Default::default() };
        comp.instance.renew();
        song.mixer.edit()[1].effects.push(eq);
        song.mixer.edit()[1].effects.push(comp);
        song.channels.edit().push(ChannelDef {
            instrument: InstrumentKind::Synth,
            mixer_track: 1,
            volume: 0.5,
            pan: -0.25,
            ..Default::default()
        });
        song.channels.edit().push(ChannelDef {
            name: "Kick".into(),
            instrument: InstrumentKind::Sampler,
            mixer_track: 2,
            ..Default::default()
        });
        song.patterns.resize(1, Default::default());
        song.patterns[0].notes.push(lynx_core::song::note::Note { channel: 0, ..Default::default() });
        song
    }

    // tests/LiveBrowser190ceTests.inc: swapEffect keeps the place and Mix, takes the new
    // device's on / off state, and the old link dies.
    #[test]
    fn swap_effect_keeps_place_and_mix() {
        use lynx_core::song::mixer::EffectKind;
        let mut song = link_song();
        let target = target_of_effect(&song, 1, 1);
        let eq_instance = song.mixer[1].effects[0].instance.id;
        let mut fresh = EffectSlot { kind: EffectKind::Reverb, enabled: true, ..Default::default() };
        fresh.instance.renew();
        let fresh_instance = fresh.instance.id;
        let now = swap_effect(&mut song, target, fresh);
        assert!(now.active());
        assert_eq!(now.instance, fresh_instance);
        assert_ne!(now.instance, target.instance);
        {
            let slot = &song.mixer[1].effects[1];
            assert_eq!(slot.kind, EffectKind::Reverb);
            assert_eq!(slot.row, 3);
            assert_eq!(slot.mix, 0.5);
            assert!(slot.enabled);
            let keeps = mixerops::accepts_sidechain(EffectKind::Reverb);
            assert_eq!(slot.sidechain, if keeps { 2 } else { -1 });
        }
        assert_eq!(song.mixer[1].effects.size(), 2);
        assert_eq!(song.mixer[1].effects[0].kind, EffectKind::Eq);
        assert_eq!(song.mixer[1].effects[0].instance.id, eq_instance);
        assert!(!exists(&song, &target));
        assert!(exists(&song, &now));
        assert!(!swap_effect(&mut song, target, EffectSlot { kind: EffectKind::Delay, ..Default::default() }).active());
        assert_eq!(song.mixer[1].effects[1].kind, EffectKind::Reverb);
    }

    // tests/LiveBrowser190ceTests.inc: a preset changes the settings, keeps the instance
    // and turns a device on.
    #[test]
    fn preset_changes_only_the_settings() {
        use lynx_core::song::mixer::EffectKind;
        let mut song = link_song();
        let target = target_of_effect(&song, 1, 0);
        let mut params = [0.0f32; MAX_EFFECT_PARAMS];
        params[0] = 0.25;
        params[1] = 0.75;
        let state = [1u8, 2, 3];
        assert!(!swap_effect_preset(&mut song, target, EffectKind::Reverb, &params, None, "Hall"));
        assert!(song.mixer[1].effects[0].preset_name.is_empty());
        assert!(swap_effect_preset(&mut song, target, EffectKind::Eq, &params, Some(&state), "Bright"));
        {
            let slot = &song.mixer[1].effects[0];
            assert_eq!(slot.kind, EffectKind::Eq);
            assert_eq!(slot.params[0], 0.25);
            assert_eq!(slot.params[1], 0.75);
            assert_eq!(slot.state.as_slice(), &state);
            assert_eq!(slot.preset_name, "Bright");
            assert_eq!(slot.instance.id, target.instance);
        }
        assert!(exists(&song, &target));
        let channel_target = target_of_channel(&song, 0);
        assert!(!swap_effect_preset(&mut song, channel_target, EffectKind::Eq, &params, None, "x"));

        let off = target_of_effect(&song, 1, 1);
        assert!(!song.mixer[1].effects[1].enabled);
        assert!(swap_effect_preset(&mut song, off, EffectKind::Compressor, &params, None, "Glue"));
        assert!(song.mixer[1].effects[1].enabled);
        assert_eq!(song.mixer[1].effects[1].mix, 0.5);
        assert_eq!(song.mixer[1].effects[1].row, 3);
        song.mixer[1].effects.edit()[1].enabled = false;
        assert!(preset_loaded_into(&mut song, off));
        assert!(song.mixer[1].effects[1].enabled);
        let channel_target = target_of_channel(&song, 0);
        assert!(!preset_loaded_into(&mut song, channel_target));
    }

    // tests/LiveBrowser190ceTests.inc: an instrument swap keeps the channel's place,
    // notes and levels; a sample goes only into a channel that plays one.
    #[test]
    fn instrument_and_sample_swaps() {
        let mut song = link_song();
        let target = target_of_channel(&song, 0);
        let fresh = ChannelDef {
            name: "Bass".into(),
            instrument: InstrumentKind::Sampler,
            sample_path: "/samples/bass.wav".into(),
            ..Default::default()
        };
        let now = swap_instrument(&mut song, target, fresh);
        assert!(now.active());
        assert_eq!(find_channel(&song, now.instance), 0);
        {
            let channel = &song.channels[0];
            assert_eq!(channel.name, "Bass");
            assert_eq!(channel.instrument, InstrumentKind::Sampler);
            assert_eq!(channel.sample_path, "/samples/bass.wav");
            assert_eq!(channel.mixer_track, 1);
            assert_eq!(channel.volume, 0.5);
            assert_eq!(channel.pan, -0.25);
        }
        assert_eq!(song.channels.size(), 2);
        assert_eq!(song.channels[1].name, "Kick");
        assert_eq!(song.patterns[0].notes.size(), 1);
        assert_eq!(song.patterns[0].notes[0].channel, 0);
        let effect_target = target_of_effect(&song, 1, 0);
        assert!(!swap_instrument(&mut song, effect_target, ChannelDef::default()).active());

        let kick = target_of_channel(&song, 1);
        let kick_instance = song.channels[1].instance.id;
        assert!(plays_sample(&song.channels[1]));
        assert!(swap_sample(&mut song, kick, "/samples/snare.wav", "snare"));
        assert_eq!(song.channels[1].sample_path, "/samples/snare.wav");
        assert_eq!(song.channels[1].instance.id, kick_instance);
        assert_eq!(song.channels[1].mixer_track, 2);

        let mut synth = link_song();
        assert!(!plays_sample(&synth.channels[0]));
        let synth_target = target_of_channel(&synth, 0);
        assert!(!swap_sample(&mut synth, synth_target, "/samples/snare.wav", "snare"));
        assert_eq!(synth.channels[0].instrument, InstrumentKind::Synth);
    }
}
