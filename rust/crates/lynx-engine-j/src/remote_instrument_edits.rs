//! Channel creation and generator replacement staged on a copy of the Song.
//! Port of `src/engine/RemoteInstrumentEdits.h`.

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::rackops;
use lynx_core::song::song::Song;

#[derive(Clone, Debug)]
pub struct Result_ {
    pub song: Song,
    pub channel_index: i32,
}

pub fn create(
    song: &Song,
    mut generator: ChannelDef,
    at: Option<i32>,
    mixer: Option<i32>,
) -> Result<Result_, String> {
    let count = song.channels.size() as i32;
    let index = at.unwrap_or(count);
    if count >= 100_000 || index < 0 || index > count {
        return Err("channelIndex must be an insertion position in the current Channel Rack".into());
    }
    if let Some(mixer) = mixer {
        if mixer < 0 || mixer as usize >= song.mixer.size() {
            return Err("mixerIndex must identify an existing mixer insert".into());
        }
    }
    let mut next = song.clone();
    generator.mixer_track = mixer.unwrap_or_else(|| next.claim_free_insert());
    rackops::insert_channel(&mut next, index, generator);
    Ok(Result_ { song: next, channel_index: index })
}

pub fn replace(song: &Song, index: i32, mut generator: ChannelDef) -> Result<Result_, String> {
    if index < 0 || index as usize >= song.channels.size() {
        return Err("channelIndex must identify an existing channel".into());
    }
    let previous = &song.channels[index as usize];
    // These are channel preferences/identity, not the generator's own state.
    generator.uid = previous.uid;
    generator.max_polyphony = previous.max_polyphony;
    generator.arp = previous.arp.clone();
    generator.cut_group = previous.cut_group;
    generator.cut_by = previous.cut_by;
    generator.misc = previous.misc.clone();
    generator.key_labels = previous.key_labels.clone();
    generator.ghost_hidden = previous.ghost_hidden;
    generator.solo_lock = previous.solo_lock;
    generator.zipped = previous.zipped;
    generator.key_low = previous.key_low;
    generator.key_high = previous.key_high;
    generator.receive_from = previous.receive_from.clone();
    generator.receive_midi_channel = previous.receive_midi_channel;
    generator.icon = previous.icon;
    generator.loop_starter_pattern = previous.loop_starter_pattern;
    generator.loop_starter_slot = previous.loop_starter_slot.clone();
    generator.loop_starter_category = previous.loop_starter_category.clone();
    generator.loop_starter_locked = previous.loop_starter_locked;
    let mut next = song.clone();
    rackops::replace_generator(&mut next, index, generator);
    Ok(Result_ { song: next, channel_index: index })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::clip::{Clip, ClipKind};

    fn fixture() -> Song {
        let mut song = Song::default();
        song.channels.edit().resize(3, Default::default());
        song.channels[0].instrument = InstrumentKind::Layer;
        song.channels[0].layer.children = vec![1, 2];
        let channel = &mut song.channels.edit()[1];
        channel.name = "Lead".into();
        channel.instrument = InstrumentKind::Plugin;
        channel.plugin.id = "existing synth".into();
        channel.plugin.state.assign("existing state");
        channel.uid = 1234;
        channel.mixer_track = 2;
        channel.volume = 0.23;
        channel.pan = -0.4;
        channel.muted = true;
        channel.group = 4;
        channel.swing_mix = 0.13;
        channel.colour = 0xff112233;
        channel.max_polyphony = 4;
        channel.cut_group = 2;
        channel.cut_by = 3;
        channel.key_labels.insert(60, "C custom".into());
        channel.ghost_hidden = true;
        channel.solo_lock = true;
        channel.key_low = 30;
        channel.key_high = 90;
        channel.receive_from = "Controller".into();
        channel.receive_midi_channel = 3;
        channel.icon = 42;
        song.channels[2].instrument = InstrumentKind::AudioClip;
        song.mixer.edit().resize(4, Default::default());
        song.patterns.resize(1, Default::default());
        let mut note = lynx_core::song::note::Note { channel: 1, velocity: 0.44, ..Default::default() };
        note.slide = true;
        note.mod_x = 0.21;
        song.patterns[0].notes.push(note);
        song.patterns[0].channel_loops.push(lynx_core::song::pattern::ChannelLoop { channel: 1, setting: 8 });
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 2;
        clip.length = 960;
        song.playlist.push(clip.clone());
        song.arrangements.push(Default::default());
        song.arrangements.push(Default::default());
        song.arrangements[1].clips.push(clip);
        song
    }

    // tests/RemoteInstrumentEditsTests.cpp: instrumentEdits, the automation and pattern-event
    // references the insertion remaps.
    #[test]
    fn insert_remaps_automation_and_pattern_events() {
        use lynx_core::song::automation::{
            Automation, AutomationLiveSource, AutomationTarget, PatternEvent, PatternEvents,
        };

        let mut original = fixture();
        original.automations.push(Automation {
            target: AutomationTarget { kind: lynx_core::song::automation::AutomationTargetKind::ChannelVolume, index: 1, ..Default::default() },
            source: AutomationLiveSource { channel: 1, ..Default::default() },
            ..Default::default()
        });
        original.patterns[0].events.push(PatternEvents {
            target: AutomationTarget { kind: lynx_core::song::automation::AutomationTargetKind::ChannelVolume, index: 1, ..Default::default() },
            events: vec![PatternEvent { tick: 0, value: 0.25 }],
        });
        let generator = ChannelDef { instrument: InstrumentKind::Snare, name: "New Snare".into(), ..Default::default() };
        let inserted = create(&original, generator, Some(1), Some(3)).unwrap();
        assert_eq!(inserted.song.automations[0].target.index, 2);
        assert_eq!(inserted.song.automations[0].source.channel, 2);
        assert_eq!(inserted.song.patterns[0].events[0].target.index, 2);
        assert_eq!(inserted.song.patterns[0].events[0].events, original.patterns[0].events[0].events);
    }

    // tests/RemoteInstrumentEditsTests.cpp: instrumentEdits
    #[test]
    fn instrument_edits() {
        let original = fixture();
        let mut generator = ChannelDef::default();
        generator.instrument = InstrumentKind::Snare;
        generator.name = "New Snare".into();
        let inserted = create(&original, generator.clone(), Some(1), Some(3)).unwrap();
        let song = &inserted.song;
        assert_eq!(inserted.channel_index, 1);
        assert_eq!(song.channels.size(), 4);
        assert_eq!(song.channels[1].mixer_track, 3);
        assert_eq!(song.channels[1].instrument, InstrumentKind::Snare);
        assert_eq!(song.channels[2], original.channels[1]);
        assert_eq!(song.channels[2].instance.id, original.channels[1].instance.id);
        assert_eq!(song.patterns[0].notes[0].channel, 2);
        assert_eq!(song.patterns[0].channel_loops[0].channel, 2);
        assert_eq!(song.channels[0].layer.children, vec![2, 3]);
        assert_eq!(song.playlist[0].channel, 3);
        assert_eq!(song.arrangements[1].clips[0].channel, 3);
        assert_eq!(original.channels.size(), 3);
        assert_eq!(original.patterns[0].notes[0].channel, 1);

        let appended = create(&original, generator.clone(), None, None).unwrap();
        assert_eq!(appended.channel_index, 3);
        assert_eq!(appended.song.channels.size(), 4);
        assert_ne!(appended.song.channels.vec().last().unwrap().mixer_track, 2);

        let replaced = replace(&original, 1, generator.clone()).unwrap();
        let mut expected = original.channels[1].clone();
        expected.instrument = generator.instrument;
        expected.name = generator.name.clone();
        expected.plugin = generator.plugin.clone();
        assert_eq!(replaced.song.channels[1], expected);
        assert_ne!(replaced.song.channels[1].instance.id, original.channels[1].instance.id);
        assert_eq!(replaced.song.patterns, original.patterns);

        assert!(create(&original, generator.clone(), Some(-1), None).is_err());
        assert!(create(&original, generator.clone(), Some(4), None).is_err());
        assert!(create(&original, generator.clone(), Some(1), Some(4)).is_err());
        assert!(replace(&original, 3, generator.clone()).is_err());
        assert!(replace(&original, -1, generator).is_err());
        assert_eq!(original.channels[1].plugin.state.str(), "existing state");
    }
}
