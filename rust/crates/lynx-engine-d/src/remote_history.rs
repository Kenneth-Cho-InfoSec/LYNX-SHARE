//! Hosted-state mirroring for remote history capture. Port of `src/engine/RemoteHistory.h`.

use lynx_core::song::{ChannelDef, EffectKind, EffectSlot, InstrumentKind, PatcherDoc, Song};

fn mirror_channel(captured: &ChannelDef, published: &mut ChannelDef) {
    if captured.instance.id != published.instance.id || captured.instrument != published.instrument {
        return;
    }
    if captured.instrument == InstrumentKind::Plugin && captured.plugin.id == published.plugin.id {
        published.plugin.state = captured.plugin.state.clone();
    }
    if captured.instrument == InstrumentKind::Patcher {
        mirror_graph(&captured.patcher, &mut published.patcher);
    }
}

fn mirror_effect(captured: &EffectSlot, published: &mut EffectSlot) {
    if captured.instance.id != published.instance.id || captured.kind != published.kind {
        return;
    }
    if captured.kind == EffectKind::Plugin && captured.plugin.id == published.plugin.id {
        published.plugin.state = captured.plugin.state.clone();
    }
    if captured.kind == EffectKind::Patcher {
        mirror_graph(&captured.patcher, &mut published.patcher);
    }
}

fn mirror_graph(captured: &PatcherDoc, published: &mut PatcherDoc) {
    for i in 0..captured.nodes.size().min(published.nodes.size()) {
        if captured.nodes[i].generator == published.nodes[i].generator {
            if captured.nodes[i].generator {
                mirror_channel(&captured.nodes[i].channel, &mut published.nodes[i].channel);
            } else {
                mirror_effect(&captured.nodes[i].effect, &mut published.nodes[i].effect);
            }
        }
    }
}

/// Copies only saved hosted-state bytes from a capture into the published shape. The published
/// shape can hold stand-in projections and extra stem channels; its reuse identities are left
/// alone.
pub fn mirror_captured_hosted_states(captured: &Song, published: &mut Song) {
    for i in 0..captured.channels.size().min(published.channels.size()) {
        mirror_channel(&captured.channels[i], &mut published.channels[i]);
    }
    for t in 0..captured.mixer.size().min(published.mixer.size()) {
        for i in 0..captured.mixer[t].effects.size().min(published.mixer[t].effects.size()) {
            mirror_effect(&captured.mixer[t].effects[i], &mut published.mixer[t].effects[i]);
        }
    }
}

/// An undo/redo entry whose device hash fences a hosted state.
pub trait RestoredEntry {
    fn remote(&self) -> bool;
    fn device_hash(&self) -> u64;
    fn set_device_hash(&mut self, hash: u64);
}

/// Called only after a remote-owned restore and its live-state capture both succeeded. A vendor
/// may normalize its saved bytes while restoring them; the inverse step expects that actual
/// state. An adjacent owned step adopts it only if its fence described exactly the saved target
/// that was restored; a different fence records an intervening device change and still refuses
/// undo/redo.
pub fn accept_restored_state<E: RestoredEntry>(
    inverse: &mut E,
    adjacent: Option<&mut E>,
    saved_target_hash: u64,
    restored_hash: u64,
) {
    inverse.set_device_hash(restored_hash);
    if let Some(adjacent) = adjacent {
        if adjacent.remote() && adjacent.device_hash() == saved_target_hash {
            adjacent.set_device_hash(restored_hash);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Entry {
        remote: bool,
        hash: u64,
    }

    impl RestoredEntry for Entry {
        fn remote(&self) -> bool {
            self.remote
        }
        fn device_hash(&self) -> u64 {
            self.hash
        }
        fn set_device_hash(&mut self, hash: u64) {
            self.hash = hash;
        }
    }

    #[test]
    fn restored_state_follows_only_the_matching_fence() {
        let mut inverse = Entry { remote: true, hash: 1 };
        let mut same = Entry { remote: true, hash: 7 };
        accept_restored_state(&mut inverse, Some(&mut same), 7, 9);
        assert_eq!((inverse.hash, same.hash), (9, 9));

        let mut inverse = Entry { remote: true, hash: 1 };
        let mut other = Entry { remote: true, hash: 8 };
        accept_restored_state(&mut inverse, Some(&mut other), 7, 9);
        assert_eq!((inverse.hash, other.hash), (9, 8), "a different fence must refuse undo/redo");

        let mut inverse = Entry { remote: false, hash: 1 };
        let mut adjacent = Entry { remote: true, hash: 7 };
        accept_restored_state(&mut inverse, Some(&mut adjacent), 7, 9);
        assert_eq!(adjacent.hash, 9);
    }

    #[test]
    fn mirrors_only_matching_hosted_states() {
        let mut captured = Song::default();
        let mut published = Song::default();
        captured.channels.resize(2, ChannelDef::default());
        published.channels.resize(2, ChannelDef::default());
        for i in 0..2 {
            captured.channels[i].instrument = InstrumentKind::Plugin;
            published.channels[i].instrument = InstrumentKind::Plugin;
            captured.channels[i].plugin.id = "synth".into();
            published.channels[i].plugin.id = "synth".into();
            captured.channels[i].instance.id = 5;
            published.channels[i].instance.id = 5;
        }
        captured.channels[0].plugin.state = "captured".into();
        published.channels[0].plugin.state = "old".into();
        captured.channels[1].plugin.state = "other".into();
        published.channels[1].plugin.state = "keep".into();
        published.channels[1].instance.id = 6; // a different reuse identity
        mirror_captured_hosted_states(&captured, &mut published);
        assert_eq!(published.channels[0].plugin.state.str(), "captured");
        assert_eq!(published.channels[1].plugin.state.str(), "keep");
    }
}
