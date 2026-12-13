//! Port of the plugin-instance reuse decisions of `RackState::build` in `src/core/RackRenderer.cpp` (rounds 168s and
//! 190az, issue #32): a running plugin instance stays with its channel / effect slot across a rebuild when it is the
//! same item, and a different item that merely sits where it was keeps it only when the song saved the same settings.
//!
//! `RackState` itself (the instruments, effects, routing and task graph) is the engine's: it needs the DSP
//! instruments and effects, which live in their own crates. What is pure is here, against `lynx-core`'s Song model
//! (`ChannelDef`, `EffectSlot`, `PluginRef`, `InstanceTag`):
//! - [`match_by_instance`]: which previous item each item was, by instance tag;
//! - [`same_plugin_processing`]: the wrapper processing options that make a hosted plugin be created again;
//! - [`same_hosted_plugin`]: the running instance's settings rule (the song only holds what was saved);
//! - [`channel_plugin_reuse`] / [`slot_plugin_reuse`]: the `kind == plugin` branch of the build.
//!
//! The `RackState::build` callers, the instrument / effect factories and the audio thread stay the engine's.

use lynx_core::song::{ChannelDef, EffectSlot, PluginRef};

/// An item with a runtime identity (the C++ `instance.id`).
pub trait InstanceTagged {
    fn instance_id(&self) -> u64;
}

impl InstanceTagged for ChannelDef {
    fn instance_id(&self) -> u64 {
        self.instance.id
    }
}

impl InstanceTagged for EffectSlot {
    fn instance_id(&self) -> u64 {
        self.instance.id
    }
}

/// An item that hosts a plugin (its `PluginRef` and its saved plugin state).
pub trait HostedItem: InstanceTagged {
    fn plugin(&self) -> &PluginRef;
}

impl HostedItem for ChannelDef {
    fn plugin(&self) -> &PluginRef {
        &self.plugin
    }
}

impl HostedItem for EffectSlot {
    fn plugin(&self) -> &PluginRef {
        &self.plugin
    }
}

/// `matchByInstance`: for each item of `now`, the index of the item of `before` it was (its instance tag), or the
/// same position when the item that was there is gone from `now`; -1 = a new item. Each old item goes to one new item
/// only (a copy that kept the tag gets a new instance). Only indexes below `usable` are considered.
pub fn match_by_instance<T: InstanceTagged>(now: &[T], before: Option<&[T]>, usable: usize) -> Vec<i64> {
    let mut origin = vec![-1i64; now.len()];
    let Some(before) = before else {
        return origin;
    };
    let usable = usable.min(before.len());
    let mut was_at: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for (k, item) in before.iter().take(usable).enumerate() {
        was_at.entry(item.instance_id()).or_insert(k);
    }
    let mut still_there: std::collections::BTreeMap<u64, i32> = std::collections::BTreeMap::new();
    for item in now {
        *still_there.entry(item.instance_id()).or_insert(0) += 1;
    }
    let mut taken = vec![false; usable];

    for (i, item) in now.iter().enumerate() {
        if let Some(&k) = was_at.get(&item.instance_id()) {
            if !taken[k] {
                origin[i] = k as i64;
                taken[k] = true;
            }
        }
    }

    for i in 0..now.len().min(usable) {
        if origin[i] < 0 && !taken[i] && !still_there.contains_key(&before[i].instance_id()) {
            origin[i] = i as i64;
            taken[i] = true;
        }
    }
    origin
}

/// `samePluginProcessing`: a hosted plugin is created again when its processing options change (they are fixed at
/// creation), or the options it gets at creation.
pub fn same_plugin_processing(a: &PluginRef, b: &PluginRef) -> bool {
    a.fixed_buffers == b.fixed_buffers
        && a.separate_process == b.separate_process
        && a.max_size_buffers == b.max_size_buffers
        && a.host_max_buffer == b.host_max_buffer
        && a.bit_size == b.bit_size
        && a.release_velocity == b.release_velocity
        && a.send_bend_range == b.send_bend_range
        && a.bend_range == b.bend_range
        && a.mod_x_aftertouch == b.mod_x_aftertouch
        && a.all_notes_off_on_stop == b.all_notes_off_on_stop
        && a.reset_on_flush == b.reset_on_flush
        && a.send_loop_position == b.send_loop_position
        && a.mpe == b.mpe
        && a.dpi_aware == b.dpi_aware
}

/// `sameHostedPlugin`: a hosted plugin's settings live in its running instance, so an item keeps its instance when it
/// is the same item (instance tag) *or* the song saved the same plugin state for it. A channel / slot that merely sits
/// where another one was (another project opened over this one, a session joined, a channel replaced) must not keep
/// the first project's settings.
pub fn same_hosted_plugin<T: HostedItem>(before: &T, now: &T) -> bool {
    before.instance_id() == now.instance_id() || before.plugin().state == now.plugin().state
}

/// Whether a hosted plugin is created again whatever its settings (the engine's live / export / crash-reload rules).
pub fn rebuilds(rebuild: impl Fn(&PluginRef) -> bool, plugin: &PluginRef) -> bool {
    rebuild(plugin)
}

/// The plugin branch's verdict for one item: keep the running instance, or create one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginReuse {
    Keep,
    Create,
}

/// The channel's `kind == plugin` reuse condition: the same plugin, sample rate and processing options, no forced
/// rebuild, the same running instance (or the same saved state), and the same ARA link (into / out of an ARA plugin
/// is another instrument).
pub fn channel_plugin_reuse(
    previous: &ChannelDef,
    now: &ChannelDef,
    previous_sample_rate: f64,
    sample_rate: f64,
    rebuild: impl Fn(&PluginRef) -> bool,
) -> PluginReuse {
    let keep = previous.plugin.id == now.plugin.id
        && previous.ara == now.ara
        && previous_sample_rate == sample_rate
        && same_plugin_processing(&previous.plugin, &now.plugin)
        && !rebuilds(rebuild, &now.plugin)
        && same_hosted_plugin(previous, now);
    if keep {
        PluginReuse::Keep
    } else {
        PluginReuse::Create
    }
}

/// The effect slot's `kind == plugin` reuse condition (the same, without an ARA link: a slot's ARA mode is part of
/// its processing options in the caller).
pub fn slot_plugin_reuse(
    previous: &EffectSlot,
    now: &EffectSlot,
    previous_sample_rate: f64,
    sample_rate: f64,
    rebuild: impl Fn(&PluginRef) -> bool,
) -> PluginReuse {
    let keep = previous.plugin.id == now.plugin.id
        && previous_sample_rate == sample_rate
        && same_plugin_processing(&previous.plugin, &now.plugin)
        && !rebuilds(rebuild, &now.plugin)
        && same_hosted_plugin(previous, now);
    if keep {
        PluginReuse::Keep
    } else {
        PluginReuse::Create
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{EffectKind, InstrumentKind, Song};

    #[derive(Clone)]
    struct Item(u64);

    impl InstanceTagged for Item {
        fn instance_id(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn items_match_their_previous_selves_by_instance_tag() {
        let before = [Item(10), Item(11), Item(12)];
        // reordered: each finds its tag
        let now = [Item(12), Item(10), Item(11)];
        assert_eq!(match_by_instance(&now, Some(&before), 3), vec![2, 0, 1]);
        // a new item in front shifts the others
        let now = [Item(99), Item(10), Item(11)];
        assert_eq!(match_by_instance(&now, Some(&before), 3), vec![-1, 0, 1]);
        // a duplicated tag goes to the first only: the copy is a new item
        let now = [Item(10), Item(10)];
        assert_eq!(match_by_instance(&now, Some(&[Item(10)]), 1), vec![0, -1]);
        // the old item at this position is gone: the position is reused (the old behaviour)
        let before = [Item(10)];
        let now = [Item(20)];
        assert_eq!(match_by_instance(&now, Some(&before), 1), vec![0]);
        // but not when the old one is still there later
        let before = [Item(10), Item(20)];
        let now = [Item(20), Item(30)];
        assert_eq!(match_by_instance(&now, Some(&before), 2), vec![1, -1]);
        // no previous build: everything is new; `usable` bounds the old items
        assert_eq!(match_by_instance(&[Item(1)], None, 0), vec![-1]);
        assert_eq!(match_by_instance(&[Item(1), Item(2)], Some(&[Item(1), Item(2)]), 1), vec![0, -1]);
    }

    fn plugin() -> PluginRef {
        PluginRef::default()
    }

    #[test]
    fn processing_options_that_change_recreate_the_plugin() {
        let a = plugin();
        assert!(same_plugin_processing(&a, &a));
        for change in [
            |p: &mut PluginRef| p.fixed_buffers = true,
            |p: &mut PluginRef| p.separate_process = true,
            |p: &mut PluginRef| p.max_size_buffers = true,
            |p: &mut PluginRef| p.host_max_buffer = true,
            |p: &mut PluginRef| p.bit_size = 64,
            |p: &mut PluginRef| p.release_velocity = false,
            |p: &mut PluginRef| p.send_bend_range = true,
            |p: &mut PluginRef| p.bend_range = 2,
            |p: &mut PluginRef| p.mod_x_aftertouch = true,
            |p: &mut PluginRef| p.all_notes_off_on_stop = false,
            |p: &mut PluginRef| p.reset_on_flush = false,
            |p: &mut PluginRef| p.send_loop_position = false,
            |p: &mut PluginRef| p.mpe = true,
            |p: &mut PluginRef| p.dpi_aware = false,
        ] {
            let mut b = a.clone();
            change(&mut b);
            assert!(!same_plugin_processing(&a, &b));
        }
        // a setting that does not change at creation keeps it
        let mut b = a.clone();
        b.threaded = false;
        b.latency_override_ms = 3.0;
        assert!(same_plugin_processing(&a, &b));
    }

    #[test]
    fn a_running_instance_is_kept_for_its_own_item_or_the_same_saved_state() {
        let mut before = ChannelDef::default();
        before.plugin.state = "gain 0.1".into();
        let mut now = before.clone();
        // the same instance (an undo, a moved item): kept whatever the song now says
        now.plugin.state = "gain 0.4".into();
        assert!(same_hosted_plugin(&before, &now));
        // another instance with the same saved settings: kept
        now.instance.renew();
        now.plugin.state = "gain 0.1".into();
        assert!(same_hosted_plugin(&before, &now));
        // another instance and other settings: created again (round 190az)
        now.plugin.state = "gain 0.4".into();
        assert!(!same_hosted_plugin(&before, &now));
    }

    #[test]
    fn the_channel_and_slot_branches_decide_keep_or_create() {
        let previous = ChannelDef::default();
        let mut now = previous.clone();
        now.instance.renew(); // the song's copy is a new channel
        now.plugin.state = previous.plugin.state.clone();
        assert_eq!(channel_plugin_reuse(&previous, &now, 48000.0, 48000.0, |_| false), PluginReuse::Keep);
        // other sample rate, forced rebuild, other ARA link or other settings: a new instance
        assert_eq!(channel_plugin_reuse(&previous, &now, 44100.0, 48000.0, |_| false), PluginReuse::Create);
        assert_eq!(channel_plugin_reuse(&previous, &now, 48000.0, 48000.0, |_| true), PluginReuse::Create);
        let mut other_state = now.clone();
        other_state.plugin.state = "other".into();
        other_state.instance.renew();
        assert_eq!(channel_plugin_reuse(&previous, &other_state, 48000.0, 48000.0, |_| false), PluginReuse::Create);
        let mut ara = now.clone();
        ara.ara.plugin_id = "VST3-Melodyne".into();
        assert_eq!(channel_plugin_reuse(&previous, &ara, 48000.0, 48000.0, |_| false), PluginReuse::Create);

        let slot = EffectSlot::default();
        let mut slot_now = slot.clone();
        slot_now.instance.renew();
        assert_eq!(slot_plugin_reuse(&slot, &slot_now, 48000.0, 48000.0, |_| false), PluginReuse::Keep);
        assert_eq!(slot_plugin_reuse(&slot, &slot_now, 48000.0, 44100.0, |_| false), PluginReuse::Create);
    }

    // ---- a fake RackState: the verdicts of one build against the previous one ------------------------------------

    #[derive(Clone, Default)]
    struct FakeRackState {
        song: Song,
        sample_rate: f64,
        channel_units: Vec<String>,
        effect_units: Vec<Vec<String>>,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct FakeRackBuild {
        channel_verdicts: Vec<PluginReuse>,
        slot_verdicts: Vec<Vec<PluginReuse>>,
        channel_units: Vec<String>,
        effect_units: Vec<Vec<String>>,
    }

    impl FakeRackState {
        fn build(
            previous: Option<&FakeRackState>,
            song: Song,
            sample_rate: f64,
            rebuild: impl Fn(&PluginRef) -> bool + Copy,
        ) -> (FakeRackState, FakeRackBuild) {
            let mut out = FakeRackState { song: song.clone(), sample_rate, ..FakeRackState::default() };
            let mut build = FakeRackBuild::default();

            let before = previous.map(|p| p.song.channels.vec());
            let origin = match_by_instance(song.channels.vec(), before, previous.map_or(0, |p| p.channel_units.len()));
            for (i, channel) in song.channels.iter().enumerate() {
                let mut verdict = PluginReuse::Create;
                let mut unit = format!("new-channel-{i}");
                if let Some(previous) = previous {
                    if origin[i] >= 0 {
                        let p = origin[i] as usize;
                        if p < previous.song.channels.size() && p < previous.channel_units.len() {
                            verdict = channel_plugin_reuse(
                                &previous.song.channels.vec()[p],
                                channel,
                                previous.sample_rate,
                                sample_rate,
                                rebuild,
                            );
                            if verdict == PluginReuse::Keep {
                                unit = previous.channel_units[p].clone();
                            }
                        }
                    }
                }
                build.channel_verdicts.push(verdict);
                out.channel_units.push(unit);
            }
            build.channel_units = out.channel_units.clone();

            for (t, track) in song.mixer.iter().enumerate() {
                let previous_track = previous.and_then(|p| p.song.mixer.vec().get(t));
                let previous_units = previous.and_then(|p| p.effect_units.get(t));
                let origin = match_by_instance(
                    track.effects.vec(),
                    previous_track.map(|m| m.effects.vec()),
                    previous_units.map_or(0, |u| u.len()),
                );
                let mut units = Vec::new();
                let mut verdicts = Vec::new();
                for (i, slot) in track.effects.iter().enumerate() {
                    let mut verdict = PluginReuse::Create;
                    let mut unit = format!("new-slot-{t}-{i}");
                    if let (Some(previous), Some(previous_track), Some(previous_units)) =
                        (previous, previous_track, previous_units)
                    {
                        if origin[i] >= 0 {
                            let p = origin[i] as usize;
                            if p < previous_track.effects.vec().len() && p < previous_units.len() {
                                verdict = slot_plugin_reuse(
                                    &previous_track.effects.vec()[p],
                                    slot,
                                    previous.sample_rate,
                                    sample_rate,
                                    rebuild,
                                );
                                if verdict == PluginReuse::Keep {
                                    unit = previous_units[p].clone();
                                }
                            }
                        }
                    }
                    verdicts.push(verdict);
                    units.push(unit);
                }
                build.slot_verdicts.push(verdicts);
                out.effect_units.push(units);
            }
            build.effect_units = out.effect_units.clone();
            (out, build)
        }
    }

    fn plugin_song(channels: &[(u64, &str)], slots: &[(u64, &str)]) -> Song {
        let mut song = Song::default();
        song.channels.edit().clear();
        for (tag, saved) in channels {
            let mut c = ChannelDef { instrument: InstrumentKind::Plugin, ..ChannelDef::default() };
            c.instance.id = *tag;
            c.plugin.id = "VST-Test".to_owned();
            c.plugin.state = (*saved).into();
            song.channels.push(c);
        }
        song.mixer.resize(1, Default::default());
        song.mixer.edit()[0].effects.clear();
        for (tag, saved) in slots {
            let mut e = EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() };
            e.instance.id = *tag;
            e.plugin.id = "VST-Test".to_owned();
            e.plugin.state = (*saved).into();
            song.mixer.edit()[0].effects.push(e);
        }
        song
    }

    #[test]
    fn a_fake_rack_state_keeps_running_plugins_by_instance_and_settings() {
        let no_rebuild = |_: &PluginRef| false;

        // first build: nothing runs yet
        let (first, build) = FakeRackState::build(None, plugin_song(&[(1, "gain 0.1"), (2, "gain 0.2")], &[(10, "wet 0.1")]), 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Create, PluginReuse::Create]);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Create]]);

        // the same project read again: new instance tags, the same saved settings -> the running plugins are kept
        let (second, build) = FakeRackState::build(
            Some(&first),
            plugin_song(&[(101, "gain 0.1"), (102, "gain 0.2")], &[(110, "wet 0.1")]),
            48000.0,
            no_rebuild,
        );
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Keep, PluginReuse::Keep]);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Keep]]);
        assert_eq!(build.channel_units, first.channel_units);
        assert_eq!(build.effect_units, first.effect_units);

        // channels reordered in the song: each keeps its own plugin (by instance tag)
        let reordered_song = plugin_song(&[(102, "gain 0.2"), (101, "gain 0.1")], &[(110, "wet 0.1")]);
        let (third, build) = FakeRackState::build(Some(&second), reordered_song, 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Keep, PluginReuse::Keep]);
        assert_eq!(build.channel_units[0], second.channel_units[1]);
        assert_eq!(build.channel_units[1], second.channel_units[0]);

        // one channel saved other settings with a new instance: only it is created again
        let (_, build) = FakeRackState::build(
            Some(&third),
            plugin_song(&[(201, "gain 0.9"), (101, "gain 0.1")], &[(110, "wet 0.1")]),
            48000.0,
            no_rebuild,
        );
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Create, PluginReuse::Keep]);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Keep]]);

        // another sample rate, an ARA link, or a forced rebuild: created again
        assert_eq!(
            FakeRackState::build(Some(&third), third.song.clone(), 44100.0, no_rebuild).1.channel_verdicts,
            vec![PluginReuse::Create, PluginReuse::Create]
        );
        let mut ara_song = third.song.clone();
        ara_song.channels.edit()[0].ara.plugin_id = "VST3-Melodyne".to_owned();
        assert_eq!(FakeRackState::build(Some(&third), ara_song, 48000.0, no_rebuild).1.channel_verdicts[0], PluginReuse::Create);
        assert_eq!(
            FakeRackState::build(Some(&third), third.song.clone(), 48000.0, |p| p.id == "VST-Test").1.channel_verdicts,
            vec![PluginReuse::Create, PluginReuse::Create]
        );
    }
}
