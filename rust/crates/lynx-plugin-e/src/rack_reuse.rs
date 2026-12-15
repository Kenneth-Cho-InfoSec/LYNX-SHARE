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

use lynx_core::song::{ChannelDef, EffectSlot, InstrumentKind, EffectKind, PatcherDoc, PluginRef};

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

/// `matchByInstance` plus the build's `freshInstances` set: a device the build was told to treat as new gets origin
/// -1 even when its instance tag matches (a remote reset asks for exactly those devices).
pub fn match_by_instance_with_fresh<T: InstanceTagged>(
    now: &[T],
    before: Option<&[T]>,
    usable: usize,
    fresh: impl Fn(u64) -> bool,
) -> Vec<i64> {
    let mut origin = match_by_instance(now, before, usable);
    for (i, item) in now.iter().enumerate() {
        if fresh(item.instance_id()) {
            origin[i] = -1;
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

/// `sameBranches`: whether two parallel / Patcher-style container slots have the same branches, children and links.
/// A container bakes its children in when it is built, so it can be reused only when all of that is unchanged
/// (REA round 87: rebuilding it on every edit restarted its children's tails and delay lines).
pub fn same_branches(a: &EffectSlot, b: &EffectSlot) -> bool {
    if a.branches.len() != b.branches.len() || a.links.len() != b.links.len() {
        return false;
    }
    for (x, y) in a.branches.iter().zip(&b.branches) {
        if x.gain != y.gain || x.chain.len() != y.chain.len() {
            return false;
        }
        for (cx, cy) in x.chain.iter().zip(&y.chain) {
            if !same_slot_setup(cx, cy) {
                return false;
            }
        }
    }
    for (x, y) in a.links.iter().zip(&b.links) {
        if x.branch != y.branch || x.source != y.source || x.target != y.target || x.param != y.param || x.curve != y.curve {
            return false;
        }
    }
    true
}

/// The fields a container child must keep to be reused: what its sound is made from, not its title, its smart-disable
/// switch or the rest of the editor's bookkeeping (`sameSlotSetup`).
pub fn same_slot_setup(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.kind == b.kind
        && a.enabled == b.enabled
        && a.params == b.params
        && a.mix == b.mix
        && a.plugin.id == b.plugin.id
        && a.sidechain == b.sidechain
        && a.sidechain2 == b.sidechain2
        && a.send_tracks == b.send_tracks
        && a.state == b.state
        && a.sample_path == b.sample_path
        && same_branches(a, b)
}

/// `sameContainer`: whether a parallel container slot can keep its built effect.
pub fn same_container(a: &EffectSlot, b: &EffectSlot) -> bool {
    same_branches(a, b)
}

/// `hostsPlugins`: whether a Patcher document holds a hosted plugin anywhere, nested Patchers included. A Patcher
/// that does is built from nothing when the sample rate changes: its hosted plugins were prepared for the old rate
/// (issue #134: out of tune, delays and envelopes off).
pub fn patcher_hosts_plugins(doc: &PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        if n.generator {
            n.channel.instrument == InstrumentKind::Plugin
                || (n.channel.instrument == InstrumentKind::Patcher && patcher_hosts_plugins(&n.channel.patcher))
        } else {
            n.effect.kind == EffectKind::Plugin
                || (n.effect.kind == EffectKind::Patcher && patcher_hosts_plugins(&n.effect.patcher))
        }
    })
}

/// `rebuildsInside`: whether a forced plugin rebuild (`RackState::Factories::rebuildPlugin`) touches a plugin in this
/// Patcher, nested ones included. The C++ first checks that the hook exists; a hook that answers false for every
/// plugin is the same.
pub fn patcher_rebuilds_inside(doc: &PatcherDoc, rebuild: &dyn Fn(&PluginRef) -> bool) -> bool {
    doc.nodes.iter().any(|n| {
        if n.generator {
            (n.channel.instrument == InstrumentKind::Plugin && rebuild(&n.channel.plugin))
                || (n.channel.instrument == InstrumentKind::Patcher && patcher_rebuilds_inside(&n.channel.patcher, rebuild))
        } else {
            (n.effect.kind == EffectKind::Plugin && rebuild(&n.effect.plugin))
                || (n.effect.kind == EffectKind::Patcher && patcher_rebuilds_inside(&n.effect.patcher, rebuild))
        }
    })
}

/// The plugin id that makes the next build create a hosted plugin again (`forgottenPluginId`, round 190ao): no
/// installed plugin has it.
pub const FORGOTTEN_PLUGIN_ID: &str = "\u{1}reload";

/// `forgetHostedPlugin (shape, channel)`: the next build creates this channel's plugin again, from the song's saved
/// state; false when the channel is not a hosted plugin. Only the shape is changed, never the song (no undo step).
pub fn forget_hosted_plugin_channel(channel: &mut ChannelDef) -> bool {
    if channel.instrument != InstrumentKind::Plugin {
        return false;
    }
    channel.plugin.id = FORGOTTEN_PLUGIN_ID.to_owned();
    true
}

/// `forgetHostedPlugin (shape, track, slot)`: the same for one mixer effect slot.
pub fn forget_hosted_plugin_slot(slot: &mut EffectSlot) -> bool {
    if slot.kind != EffectKind::Plugin {
        return false;
    }
    slot.plugin.id = FORGOTTEN_PLUGIN_ID.to_owned();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{EffectBranch, EffectKind, EffectLink, InstrumentKind, PatchNode, Song};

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
        // empty both sides, and usable past the end of `before` (clamped to its size)
        assert_eq!(match_by_instance::<Item>(&[], Some(&[]), 0), Vec::<i64>::new());
        assert_eq!(match_by_instance::<Item>(&[], Some(&[Item(1)]), 7), Vec::<i64>::new());
        assert_eq!(match_by_instance(&[Item(1)], Some(&[Item(1)]), 99), vec![0]);
        // a fresh tag also overrides a position-only match
        assert_eq!(match_by_instance(&[Item(20)], Some(&[Item(10)]), 1), vec![0]);
        assert_eq!(match_by_instance_with_fresh(&[Item(20)], Some(&[Item(10)]), 1, |id| id == 20), vec![-1]);
    }

    #[test]
    fn the_builds_fresh_instance_set_replaces_exactly_the_devices_it_names() {
        // tests/tests.cpp (remote_reset_replaces_only_requested_instances...): renewed tags with the same saved
        // bytes keep their running instance in an ordinary build; the fresh set replaces exactly those devices.
        let before = [Item(10), Item(11)];
        let now = [Item(10), Item(11)];
        assert_eq!(match_by_instance(&now, Some(&before), 2), vec![0, 1]);
        assert_eq!(match_by_instance_with_fresh(&now, Some(&before), 2, |id| id == 10), vec![-1, 1]);
        assert_eq!(match_by_instance_with_fresh(&now, Some(&before), 2, |id| id == 11), vec![0, -1]);
        assert_eq!(match_by_instance_with_fresh(&now, Some(&before), 2, |_| true), vec![-1, -1]);
        // the policy belongs to that build only: the next one matches by instance again
        assert_eq!(match_by_instance(&now, Some(&before), 2), vec![0, 1]);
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

    fn container(chain: Vec<EffectSlot>, gain: f32, links: Vec<EffectLink>) -> EffectSlot {
        EffectSlot {
            kind: EffectKind::Parallel,
            branches: vec![EffectBranch { chain, gain }],
            links,
            ..EffectSlot::default()
        }
    }

    #[test]
    fn a_container_is_reused_only_when_its_branches_children_and_links_are_the_same() {
        // RackRenderer sameContainer / sameBranches: the structure is what a built container bakes in
        let a = container(vec![EffectSlot::default()], 1.0, Vec::new());
        assert!(same_container(&a, &a.clone()));

        // another branch count, or another link count, is another structure
        let mut b = a.clone();
        b.branches.push(EffectBranch::default());
        assert!(!same_container(&a, &b));
        let mut b = a.clone();
        b.links.push(EffectLink::default());
        assert!(!same_container(&a, &b));

        // a branch's gain or chain length matters
        let mut b = a.clone();
        b.branches[0].gain = 0.5;
        assert!(!same_container(&a, &b));
        let mut b = a.clone();
        b.branches[0].chain.clear();
        assert!(!same_container(&a, &b));

        // a child is compared by sameSlotSetup: a changed parameter breaks reuse, its title does not
        let mut b = a.clone();
        b.branches[0].chain[0].params[0] = 1.0;
        assert!(!same_container(&a, &b));
        let mut b = a.clone();
        b.branches[0].chain[0].title = "renamed".into();
        b.branches[0].chain[0].smart_disable = false;
        assert!(same_container(&a, &b));

        // every link field is part of the structure
        let mut link = EffectLink::default();
        link.curve = vec![0.0, 1.0];
        let a = container(vec![], 1.0, vec![link.clone()]);
        for change in [
            |l: &mut EffectLink| l.branch = 1,
            |l: &mut EffectLink| l.source = 1,
            |l: &mut EffectLink| l.target = 1,
            |l: &mut EffectLink| l.param = 1,
            |l: &mut EffectLink| l.curve = vec![0.0, 0.5],
        ] {
            let mut b = a.clone();
            change(&mut b.links[0]);
            assert!(!same_container(&a, &b));
        }

        // nested containers compare recursively
        let inner = container(vec![EffectSlot::default()], 1.0, Vec::new());
        let outer = container(vec![inner], 1.0, Vec::new());
        assert!(same_container(&outer, &outer.clone()));
        let mut changed = outer.clone();
        changed.branches[0].chain[0].branches[0].chain[0].enabled = false;
        assert!(!same_container(&outer, &changed));
    }

    #[test]
    fn a_container_child_keeps_what_makes_its_sound_and_not_its_labels() {
        let a = EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() };
        assert!(same_slot_setup(&a, &a.clone()));
        for change in [
            |s: &mut EffectSlot| s.kind = EffectKind::Delay,
            |s: &mut EffectSlot| s.enabled = false,
            |s: &mut EffectSlot| s.params[0] = 1.0,
            |s: &mut EffectSlot| s.mix = 0.5,
            |s: &mut EffectSlot| s.plugin.id = "other".into(),
            |s: &mut EffectSlot| s.sidechain = 1,
            |s: &mut EffectSlot| s.sidechain2 = 1,
            |s: &mut EffectSlot| s.send_tracks = [1, 0],
            |s: &mut EffectSlot| s.state = lynx_core::cowvector::CowVector::from_vec(b"state".to_vec()),
            |s: &mut EffectSlot| s.sample_path = "a.wav".into(),
        ] {
            let mut b = a.clone();
            change(&mut b);
            assert!(!same_slot_setup(&a, &b));
        }
        // the hosted plugin's saved state is not this comparison's (only its id): a loaded preset keeps the child
        let mut b = a.clone();
        b.plugin.state = "other".into();
        b.plugin.name = "renamed".into();
        assert!(same_slot_setup(&a, &b));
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
            // a created plugin is a new runtime object: its unit is unique to this build
            static NEXT_BUILD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let serial = NEXT_BUILD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut out = FakeRackState { song: song.clone(), sample_rate, ..FakeRackState::default() };
            let mut build = FakeRackBuild::default();

            let before = previous.map(|p| p.song.channels.vec());
            let origin = match_by_instance(song.channels.vec(), before, previous.map_or(0, |p| p.channel_units.len()));
            for (i, channel) in song.channels.iter().enumerate() {
                let mut verdict = PluginReuse::Create;
                let mut unit = format!("new-channel-{i}-{serial}");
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
                    let mut unit = format!("new-slot-{t}-{i}-{serial}");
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

    // ---- a Patcher's hosted plugins (hostsPlugins / rebuildsInside) ---------------------------------------------

    fn patcher_with(nodes: Vec<PatchNode>) -> PatcherDoc {
        let mut doc = PatcherDoc::default();
        doc.nodes = lynx_core::cowvector::CowVector::from_vec(nodes);
        doc
    }

    fn generator(instrument: InstrumentKind) -> PatchNode {
        PatchNode { generator: true, channel: ChannelDef { instrument, ..ChannelDef::default() }, ..PatchNode::default() }
    }

    #[test]
    fn a_patcher_that_hosts_a_plugin_is_built_anew_at_a_new_sample_rate() {
        // tests/Rack183cTests.inc's plugin nodes: a plugin is hosted when it is a node, nested Patchers included
        assert!(!patcher_hosts_plugins(&PatcherDoc::default()));
        assert!(!patcher_hosts_plugins(&patcher_with(vec![generator(InstrumentKind::Sampler)])));
        let mut synth = generator(InstrumentKind::Plugin);
        synth.channel.plugin.id = "synthA".to_owned();
        assert!(patcher_hosts_plugins(&patcher_with(vec![synth])));
        let mut delay = PatchNode::default();
        delay.effect.kind = EffectKind::Plugin;
        assert!(patcher_hosts_plugins(&patcher_with(vec![delay])));
        // nested: a plugin in a Patcher inside a Patcher still counts
        let mut outer = generator(InstrumentKind::Patcher);
        outer.channel.patcher = patcher_with(vec![generator(InstrumentKind::Plugin)]);
        assert!(patcher_hosts_plugins(&patcher_with(vec![outer])));
        // a Patcher of LYNX's own units hosts none
        let mut own = generator(InstrumentKind::Patcher);
        own.channel.patcher = patcher_with(vec![generator(InstrumentKind::Sampler)]);
        assert!(!patcher_hosts_plugins(&patcher_with(vec![own])));
    }

    #[test]
    fn a_forced_rebuild_reaches_the_plugins_inside_a_patcher() {
        // tests/PluginsOff190apTests.inc: rebuildPlugin alone or inside a Patcher
        let mut synth = generator(InstrumentKind::Plugin);
        synth.channel.plugin.id = "synthA".to_owned();
        let mut delay = PatchNode::default();
        delay.effect.kind = EffectKind::Plugin;
        delay.effect.plugin.id = "delay".to_owned();
        let doc = patcher_with(vec![synth, delay]);
        assert!(patcher_rebuilds_inside(&doc, &|p| p.id == "synthA"));
        assert!(patcher_rebuilds_inside(&doc, &|p| p.id == "delay"));
        assert!(!patcher_rebuilds_inside(&doc, &|p| p.id == "verb"));
        // nested
        let mut outer = generator(InstrumentKind::Patcher);
        outer.channel.patcher = doc;
        assert!(patcher_rebuilds_inside(&patcher_with(vec![outer]), &|p| p.id == "delay"));
        // no hosted plugin in it: never, whatever the hook says
        assert!(!patcher_rebuilds_inside(&patcher_with(vec![generator(InstrumentKind::Sampler)]), &|_| true));
    }

    // ---- reloading a crashed plugin (forgetHostedPlugin, round 190ao) ------------------------------------------

    #[test]
    fn only_a_hosted_plugin_can_be_forgotten() {
        // tests/Reload190aoTests.inc: a channel or mixer slot that hosts a plugin, and nothing else
        let mut channel = ChannelDef { instrument: InstrumentKind::Plugin, ..ChannelDef::default() };
        assert!(forget_hosted_plugin_channel(&mut channel));
        assert_eq!(channel.plugin.id, FORGOTTEN_PLUGIN_ID);
        let mut builtin = ChannelDef { instrument: InstrumentKind::Sampler, ..ChannelDef::default() };
        builtin.plugin.id = "keep".to_owned();
        assert!(!forget_hosted_plugin_channel(&mut builtin));
        assert_eq!(builtin.plugin.id, "keep");

        let mut slot = EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() };
        assert!(forget_hosted_plugin_slot(&mut slot));
        assert_eq!(slot.plugin.id, FORGOTTEN_PLUGIN_ID);
        let mut delay = EffectSlot { kind: EffectKind::Delay, ..EffectSlot::default() };
        delay.plugin.id = "keep".to_owned();
        assert!(!forget_hosted_plugin_slot(&mut delay));
        assert_eq!(delay.plugin.id, "keep");
    }

    #[test]
    fn a_forgotten_plugin_is_created_once_and_then_kept_again() {
        // the shape the engine keeps: its song is edited, the song the user saves is not
        let song = plugin_song(&[(1, "gain 0.1"), (2, "gain 0.2")], &[(10, "wet 0.1")]);
        let no_rebuild = |_: &PluginRef| false;
        let (first, _) = FakeRackState::build(None, song.clone(), 48000.0, no_rebuild);

        let mut shape = first.clone();
        assert!(forget_hosted_plugin_channel(&mut shape.song.channels.edit()[0]));
        let (second, build) = FakeRackState::build(Some(&shape), song.clone(), 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Create, PluginReuse::Keep]);
        assert_ne!(build.channel_units[0], first.channel_units[0]);
        assert_eq!(build.channel_units[1], first.channel_units[1]);
        // the build carries the real plugin id again: asked once, done once
        assert_ne!(second.song.channels.vec()[0].plugin.id, FORGOTTEN_PLUGIN_ID);
        let (_, build) = FakeRackState::build(Some(&second), song.clone(), 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Keep, PluginReuse::Keep]);
        assert_eq!(build.channel_units[0], second.channel_units[0]);

        let mut shape = first.clone();
        assert!(forget_hosted_plugin_slot(&mut shape.song.mixer.edit()[0].effects[0]));
        let (_, build) = FakeRackState::build(Some(&shape), song, 48000.0, no_rebuild);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Create]]);
    }

    #[test]
    fn reloading_a_mixer_slot_plugin_keeps_the_others() {
        // tests/Reload190aoTests.inc: one slot reloads, its neighbours and every channel stay
        let song = plugin_song(&[(1, "gain 0.1")], &[(10, "wet 0.1"), (11, "wet 0.2"), (12, "wet 0.3")]);
        let no_rebuild = |_: &PluginRef| false;
        let (first, _) = FakeRackState::build(None, song.clone(), 48000.0, no_rebuild);

        let mut shape = first.clone();
        assert!(forget_hosted_plugin_slot(&mut shape.song.mixer.edit()[0].effects[1]));
        let (_, build) = FakeRackState::build(Some(&shape), song.clone(), 48000.0, no_rebuild);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Keep, PluginReuse::Create, PluginReuse::Keep]]);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Keep]);
        assert_eq!(build.effect_units[0][0], first.effect_units[0][0]);
        assert_ne!(build.effect_units[0][1], first.effect_units[0][1]);
        assert_eq!(build.effect_units[0][2], first.effect_units[0][2]);
        assert_eq!(build.channel_units, first.channel_units);
    }

    #[test]
    fn undo_after_a_reload_keeps_the_new_instance() {
        // tests/Reload190aoTests.inc: undo puts the earlier song back; same plugin and options, so the reloaded one stays
        let mut song = plugin_song(&[(1, "gain 0.1"), (2, "gain 0.2")], &[(10, "wet 0.1")]);
        let earlier = song.clone(); // the undo step taken before the crash
        song.channels.edit()[0].volume = 0.5;
        let no_rebuild = |_: &PluginRef| false;
        let (first, _) = FakeRackState::build(None, song.clone(), 48000.0, no_rebuild);

        let mut shape = first.clone();
        assert!(forget_hosted_plugin_channel(&mut shape.song.channels.edit()[0]));
        let (second, build) = FakeRackState::build(Some(&shape), song, 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Create, PluginReuse::Keep]);

        let (_, build) = FakeRackState::build(Some(&second), earlier, 48000.0, no_rebuild);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Keep, PluginReuse::Keep]);
        assert_eq!(build.channel_units[0], second.channel_units[0]);
    }

    #[test]
    fn a_reload_starts_from_the_songs_saved_state_and_edits_only_the_shape() {
        // the state captured since the instance was made (a save, a backup) is what the new instance starts from
        let mut song = plugin_song(&[(1, "gain 0.1")], &[(10, "wet 0.1")]);
        let (first, _) = FakeRackState::build(None, song.clone(), 48000.0, |_| false);
        song.channels.edit()[0].plugin.state = "captured".into();
        song.mixer.edit()[0].effects[0].plugin.state = "captured".into();

        let mut shape = first.clone();
        shape.song = song.clone(); // the engine's shape catches up with the song before the reload
        let saved = shape.song.clone();
        assert!(forget_hosted_plugin_channel(&mut shape.song.channels.edit()[0]));
        assert!(forget_hosted_plugin_slot(&mut shape.song.mixer.edit()[0].effects[0]));
        // only the id changes: the state the new instance starts from is still the song's
        assert_eq!(shape.song.channels.vec()[0].plugin.state, "captured");
        assert_eq!(shape.song.mixer.vec()[0].effects[0].plugin.state, "captured");
        assert_eq!(shape.song.channels.vec()[0].plugin.name, saved.channels.vec()[0].plugin.name);
        assert_eq!(song.channels.vec()[0].plugin.id, "VST-Test"); // the song itself is not edited

        let (_, build) = FakeRackState::build(Some(&shape), song, 48000.0, |_| false);
        assert_eq!(build.channel_verdicts, vec![PluginReuse::Create]);
        assert_eq!(build.slot_verdicts, vec![vec![PluginReuse::Create]]);
    }

    #[test]
    fn instance_matching_handles_duplicate_tags_and_a_zero_usable_count() {
        // two old items with one tag: only the first new one is that item, the second is new
        let before = [Item(10), Item(10)];
        let now = [Item(10), Item(10)];
        assert_eq!(match_by_instance(&now, Some(&before), 2), vec![0, -1]);
        // nothing usable: every item is new, even with a previous build
        assert_eq!(match_by_instance(&now, Some(&before), 0), vec![-1, -1]);
        // a shorter new list still finds its old items by tag
        let before = [Item(10), Item(11)];
        assert_eq!(match_by_instance(&[Item(11)], Some(&before), 2), vec![1]);
        // an old tag that is gone lets its position be reused; one still present does not
        assert_eq!(match_by_instance(&[Item(20)], Some(&[Item(10)]), 1), vec![0]);
        assert_eq!(match_by_instance(&[Item(20), Item(10)], Some(&[Item(10)]), 1), vec![-1, 0]);
    }

    #[test]
    fn processing_options_are_the_creation_options_only() {
        // the plugin id, saved state and name are compared by the caller (sameHostedPlugin / the id check)
        let a = plugin();
        let mut b = a.clone();
        b.id = "VST-Other".to_owned();
        b.state = "saved".into();
        b.name = "renamed".to_owned();
        b.threaded = false;
        b.latency_override_ms = 5.0;
        assert!(same_plugin_processing(&a, &b));
        // each creation option is compared both ways
        let mut c = a.clone();
        c.fixed_buffers = true;
        assert!(!same_plugin_processing(&a, &c));
        assert!(!same_plugin_processing(&c, &a));
    }

    #[test]
    fn a_slot_decides_keep_or_create_like_a_channel() {
        let previous = EffectSlot::default();
        let mut now = previous.clone();
        now.instance.renew();
        // another instance with the same saved state: kept
        assert_eq!(slot_plugin_reuse(&previous, &now, 48000.0, 48000.0, |_| false), PluginReuse::Keep);
        // another plugin id, a processing change or a forced rebuild: created
        let mut other = now.clone();
        other.plugin.id = "VST-Other".to_owned();
        assert_eq!(slot_plugin_reuse(&previous, &other, 48000.0, 48000.0, |_| false), PluginReuse::Create);
        let mut processing = now.clone();
        processing.plugin.fixed_buffers = true;
        assert_eq!(slot_plugin_reuse(&previous, &processing, 48000.0, 48000.0, |_| false), PluginReuse::Create);
        assert_eq!(slot_plugin_reuse(&previous, &now, 48000.0, 48000.0, |_| true), PluginReuse::Create);
        // another instance with other saved settings: created
        let mut changed = now.clone();
        changed.plugin.state = "other".into();
        assert_eq!(slot_plugin_reuse(&previous, &changed, 48000.0, 48000.0, |_| false), PluginReuse::Create);

        // a channel: a same-tag item with another plugin id is still created (the id is checked first)
        let mut channel = ChannelDef::default();
        let mut now = channel.clone();
        now.plugin.id = "VST-Other".to_owned();
        assert_eq!(channel_plugin_reuse(&channel, &now, 48000.0, 48000.0, |_| false), PluginReuse::Create);
        now.plugin.id = channel.plugin.id.clone();
        now.plugin.mpe = true;
        assert_eq!(channel_plugin_reuse(&channel, &now, 48000.0, 48000.0, |_| false), PluginReuse::Create);
        // another instance with the same settings: kept
        let mut now = channel.clone();
        now.instance.renew();
        assert_eq!(channel_plugin_reuse(&channel, &now, 48000.0, 48000.0, |_| false), PluginReuse::Keep);
    }

    #[test]
    fn forgetting_a_hosted_plugin_twice_keeps_the_placeholder() {
        let mut channel = ChannelDef { instrument: InstrumentKind::Plugin, ..ChannelDef::default() };
        assert!(forget_hosted_plugin_channel(&mut channel));
        assert_eq!(channel.plugin.id, FORGOTTEN_PLUGIN_ID);
        assert!(forget_hosted_plugin_channel(&mut channel));
        assert_eq!(channel.plugin.id, FORGOTTEN_PLUGIN_ID);
        // the saved state and name are untouched: the reload starts from the song's state
        channel.plugin.state = "saved".into();
        assert!(forget_hosted_plugin_channel(&mut channel));
        assert_eq!(channel.plugin.state, "saved");

        let mut slot = EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() };
        assert!(forget_hosted_plugin_slot(&mut slot));
        assert!(forget_hosted_plugin_slot(&mut slot));
        assert_eq!(slot.plugin.id, FORGOTTEN_PLUGIN_ID);
    }

    #[test]
    fn a_nested_effect_patcher_is_searched_like_a_generator_one() {
        // a plugin in a Patcher inside an effect Patcher: hosted, and reached by a forced rebuild
        let mut synth = generator(InstrumentKind::Plugin);
        synth.channel.plugin.id = "nested".to_owned();
        let inner = patcher_with(vec![synth]);
        let mut effect = PatchNode::default();
        effect.effect.kind = EffectKind::Patcher;
        effect.effect.patcher = inner;
        let outer = patcher_with(vec![effect]);
        assert!(patcher_hosts_plugins(&outer));
        assert!(patcher_rebuilds_inside(&outer, &|p| p.id == "nested"));
        assert!(!patcher_rebuilds_inside(&outer, &|p| p.id == "other"));

        // a Patcher of LYNX's own units hosts none, nested effect Patchers included
        let mut own = PatchNode::default();
        own.effect.kind = EffectKind::Patcher;
        own.effect.patcher = patcher_with(vec![generator(InstrumentKind::Sampler)]);
        assert!(!patcher_hosts_plugins(&patcher_with(vec![own])));
    }

    #[test]
    fn a_container_branch_with_an_extra_child_is_not_the_same() {
        let a = container(vec![EffectSlot::default()], 1.0, Vec::new());
        let mut b = a.clone();
        b.branches[0].chain.push(EffectSlot::default());
        assert!(!same_container(&a, &b));
        let mut b = a.clone();
        b.branches[0].chain[0].title = "renamed".to_owned();
        assert!(same_container(&a, &b));
    }
}
