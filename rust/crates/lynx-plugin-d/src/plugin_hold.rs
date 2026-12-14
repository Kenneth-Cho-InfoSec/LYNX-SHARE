//! Port of `src/core/PluginHold.h` (round 190ap): "Open without third-party plugins" — a project that will not
//! open, or crashes while it loads, opens with every hosted plugin switched off. The rule that makes saving in
//! this state safe: a slot's settings are only ever replaced by what a live plugin instance hands out, and a
//! switched-off slot has no instance, so the project file written in this state carries the same settings it was
//! opened with. Nothing is added to the project: which plugins are off is this session's knowledge only.

use std::collections::BTreeSet;

use lynx_core::song::{ChannelDef, EffectKind, InstrumentKind, PatcherDoc, PluginRef, Song};

/// Which plugins are off: all of them while `active`, except the ones switched back on (by plugin, so every slot
/// of that plugin comes back together).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub active: bool,
    pub released: BTreeSet<String>, // plugin ids (PluginRef::id) switched back on
}

impl State {
    pub fn start(&mut self) {
        self.active = true;
        self.released.clear();
    }
    pub fn end(&mut self) {
        self.active = false;
        self.released.clear();
    }
    pub fn release(&mut self, id: &str) {
        if self.active && !id.is_empty() {
            self.released.insert(id.to_string());
        }
    }
    pub fn holds(&self, id: &str) -> bool {
        self.active && !id.is_empty() && !self.released.contains(id)
    }
}

/// One hosted plugin of a song, with every place that uses it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Use {
    pub id: String,
    pub name: String,
    pub instruments: i32,
    pub effects: i32, // slots (those inside Patchers included)
    pub off: bool,
    pub used_by: Vec<String>, // "Channel: Lead", "Insert 3: Vocals", "Patcher in …" (once each, in project order)
}

fn each_in_patcher(doc: &PatcherDoc, owner: &str, f: &mut dyn FnMut(&PluginRef, bool, &str)) {
    for node in doc.nodes.iter() {
        if node.generator {
            if node.channel.instrument == InstrumentKind::Plugin && !node.channel.plugin.id.is_empty() {
                f(&node.channel.plugin, true, owner);
            }
            if node.channel.instrument == InstrumentKind::Patcher {
                each_in_patcher(&node.channel.patcher, owner, f);
            }
        } else {
            if node.effect.kind == EffectKind::Plugin && !node.effect.plugin.id.is_empty() {
                f(&node.effect.plugin, false, owner);
            }
            if node.effect.kind == EffectKind::Patcher {
                each_in_patcher(&node.effect.patcher, owner, f);
            }
        }
    }
}

fn patcher_uses(doc: &PatcherDoc, id: &str) -> bool {
    let mut found = false;
    each_in_patcher(doc, "", &mut |r, _, _| found = found || id.is_empty() || r.id == id);
    found
}

/// Every hosted plugin slot of the song: `f(ref, is_instrument, owner)`. Channels, insert effect slots, and the
/// nodes of Patchers (nested ones too).
pub fn each_plugin(song: &Song, f: &mut dyn FnMut(&PluginRef, bool, &str)) {
    for c in song.channels.iter() {
        let owner = format!("Channel: {}", c.name);
        if c.instrument == InstrumentKind::Plugin && !c.plugin.id.is_empty() {
            f(&c.plugin, true, &owner);
        }
        if c.instrument == InstrumentKind::Patcher {
            each_in_patcher(&c.patcher, &format!("{owner} (Patcher)"), f);
        }
    }
    for (t, track) in song.mixer.iter().enumerate() {
        // "Insert 3: Vocals"; an insert that still has its default name is just "Insert 3"
        let base = if t == 0 { "Master".to_string() } else { format!("Insert {t}") };
        let owner = if track.name.is_empty() || track.name == base {
            base.clone()
        } else {
            format!("{base}: {}", track.name)
        };
        for fx in track.effects.iter() {
            if fx.kind == EffectKind::Plugin && !fx.plugin.id.is_empty() {
                f(&fx.plugin, false, &owner);
            }
            if fx.kind == EffectKind::Patcher {
                each_in_patcher(&fx.patcher, &format!("{owner} (Patcher)"), f);
            }
        }
    }
}

/// The song's hosted plugins, one entry per plugin, in the order they first appear.
pub fn uses(song: &Song, state: &State) -> Vec<Use> {
    let mut out: Vec<Use> = Vec::new();
    each_plugin(song, &mut |r, instrument, owner| {
        if !out.iter().any(|u| u.id == r.id) {
            out.push(Use {
                id: r.id.clone(),
                name: r.name.clone(),
                instruments: 0,
                effects: 0,
                off: state.holds(&r.id),
                used_by: Vec::new(),
            });
        }
        let u = out.iter_mut().find(|u| u.id == r.id).unwrap();
        if instrument {
            u.instruments += 1;
        } else {
            u.effects += 1;
        }
        if !u.used_by.iter().any(|o| o == owner) {
            u.used_by.push(owner.to_string());
        }
    });
    out
}

pub fn count_off(song: &Song, state: &State) -> i32 {
    uses(song, state).iter().filter(|u| u.off).count() as i32
}

fn channel_off(c: &ChannelDef, state: &State) -> bool {
    let mut off = c.instrument == InstrumentKind::Plugin && state.holds(&c.plugin.id);
    if c.instrument == InstrumentKind::Patcher {
        each_in_patcher(&c.patcher, "", &mut |r, _, _| off = off || state.holds(&r.id));
    }
    off
}

/// The channels whose own plugin (or a plugin inside their Patcher) is off.
pub fn channels_off(song: &Song, state: &State) -> Vec<i32> {
    if !state.active {
        return Vec::new();
    }
    song.channels.iter().enumerate().filter(|(_, c)| channel_off(c, state)).map(|(i, _)| i as i32).collect()
}

/// The inserts with such an effect slot.
pub fn inserts_off(song: &Song, state: &State) -> Vec<i32> {
    if !state.active {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (t, track) in song.mixer.iter().enumerate() {
        let mut off = false;
        for fx in track.effects.iter() {
            off = off || (fx.kind == EffectKind::Plugin && state.holds(&fx.plugin.id));
            if fx.kind == EffectKind::Patcher {
                each_in_patcher(&fx.patcher, "", &mut |r, _, _| off = off || state.holds(&r.id));
            }
        }
        if off {
            out.push(t as i32);
        }
    }
    out
}

/// Switching a plugin back on: the engine therefore builds the rack once with the rebuild hook answering true for
/// the plugin `id` ("" = every hosted plugin). This is how many slots that is (a Patcher that holds one counts
/// once: it is built anew as a whole).
pub fn slots_of(song: &Song, id: &str) -> i32 {
    let matches = |r: &PluginRef| !r.id.is_empty() && (id.is_empty() || r.id == id);
    let mut n = 0;
    for c in song.channels.iter() {
        n += ((c.instrument == InstrumentKind::Plugin && matches(&c.plugin))
            || (c.instrument == InstrumentKind::Patcher && patcher_uses(&c.patcher, id))) as i32;
    }
    for track in song.mixer.iter() {
        for fx in track.effects.iter() {
            n += ((fx.kind == EffectKind::Plugin && matches(&fx.plugin))
                || (fx.kind == EffectKind::Patcher && patcher_uses(&fx.patcher, id))) as i32;
        }
    }
    n
}

/// Every hosted plugin's settings in the song, in project order: what must be identical before and after a save
/// made while plugins are off ("<owner>|<id>|<name>|<state>").
pub fn plugin_states(song: &Song) -> Vec<String> {
    let mut out = Vec::new();
    each_plugin(song, &mut |r, _, owner| {
        out.push(format!("{}|{}|{}|{}", owner, r.id, r.name, r.state.str()));
    });
    // (LYNX substitutes keep the original plugin's reference for when it is installed: its settings count too)
    for track in song.mixer.iter() {
        for fx in track.effects.iter() {
            if fx.is_substitute() {
                out.push(format!(
                    "substitute|{}|{}|{}",
                    fx.substitute_for.id,
                    fx.substitute_for.name,
                    fx.substitute_for.state.str()
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{EffectSlot, PatchNode};

    fn plugin_ref(id: &str, name: &str, state: &str) -> PluginRef {
        let mut r = PluginRef::default();
        r.id = id.to_string();
        r.name = name.to_string();
        r.state.assign(state);
        r
    }

    // tests/PluginsOff190apTests.inc: the song of pluginsoff190ap::song()
    fn song() -> Song {
        let mut s = Song::make_default();
        while s.channels.size() < 4 {
            let mut c = s.channels.front().unwrap().clone();
            s.channels.edit().push(c.clone());
            c.instance.renew();
            let last = s.channels.size() - 1;
            s.channels.edit()[last] = c;
        }
        while s.mixer.size() < 4 {
            let t = s.mixer.front().unwrap().clone();
            s.mixer.edit().push(t);
        }
        s.channels.edit()[0].name = "Lead".to_string();
        s.channels.edit()[0].instrument = InstrumentKind::Plugin;
        s.channels.edit()[0].plugin = plugin_ref("synthA", "Synth A", "state-lead");
        s.channels.edit()[1].name = "Pad".to_string();
        s.channels.edit()[1].instrument = InstrumentKind::Plugin;
        s.channels.edit()[1].plugin = plugin_ref("synthA", "Synth A", "state-pad");
        s.channels.edit()[2].name = "Bass".to_string();
        s.channels.edit()[2].instrument = InstrumentKind::Plugin;
        s.channels.edit()[2].plugin = plugin_ref("synthB", "Synth B", "state-bass");

        let mut fx = EffectSlot::default();
        fx.kind = EffectKind::Plugin;
        fx.plugin = plugin_ref("verb", "Verb", "state-verb");
        s.mixer.edit()[1].name = "Vocals".to_string();
        s.mixer.edit()[1].effects.push(fx.clone());
        fx.plugin = plugin_ref("comp", "Comp", "state-comp");
        fx.instance.renew();
        s.mixer.edit()[0].effects.push(fx);

        let mut patcher = EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
        let mut generator = PatchNode::default();
        generator.generator = true;
        generator.channel.instrument = InstrumentKind::Plugin;
        generator.channel.plugin = plugin_ref("synthA", "Synth A", "state-in-patcher");
        let mut effect = PatchNode::default();
        effect.effect.kind = EffectKind::Plugin;
        effect.effect.plugin = plugin_ref("delay", "Delay", "state-delay");
        patcher.patcher.nodes.edit().push(generator);
        patcher.patcher.nodes.edit().push(effect);
        s.mixer.edit()[2].effects.push(patcher);

        let mut substitute = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        substitute.substitute_for = plugin_ref("limiter", "Limiter", "state-limiter");
        s.mixer.edit()[3].effects.push(substitute);
        s
    }

    // tests/PluginsOff190apTests.inc: pluginsoff190ap_state_holds_all_until_released
    #[test]
    fn state_holds_all_until_released() {
        let mut hold = State::default();
        assert!(!hold.holds("synthA"));
        hold.release("synthA"); // (ignored while the mode is not on)
        hold.start();
        assert!(hold.holds("synthA") && hold.holds("verb") && !hold.holds(""));
        hold.release("synthA");
        hold.release("");
        assert!(!hold.holds("synthA") && hold.holds("verb") && hold.active);
        hold.start(); // a new open: everything off again
        assert!(hold.holds("synthA"));
        hold.end();
        assert!(!hold.holds("synthA") && !hold.holds("verb") && hold.released.is_empty());
    }

    // tests/PluginsOff190apTests.inc: pluginsoff190ap_lists_every_hosted_plugin_once
    #[test]
    fn lists_every_hosted_plugin_once() {
        let song = song();
        let mut hold = State::default();
        hold.start();
        let list = uses(&song, &hold);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].id, "synthA");
        assert_eq!(list[0].instruments, 3);
        assert_eq!(list[0].effects, 0);
        assert!(list[0].off);
        assert_eq!(list[0].used_by.len(), 3);
        assert_eq!(list[0].used_by[0], "Channel: Lead");
        assert_eq!(list[0].used_by[1], "Channel: Pad");
        assert!(list[0].used_by[2].starts_with("Insert 2") && list[0].used_by[2].contains("(Patcher)"));
        assert_eq!(list[1].id, "synthB");
        assert_eq!(list[1].instruments, 1);
        assert_eq!(list[2].id, "comp");
        assert_eq!(list[2].effects, 1);
        assert!(list[2].used_by[0].starts_with("Master"));
        assert_eq!(list[3].id, "verb");
        assert_eq!(list[3].used_by[0], "Insert 1: Vocals");
        assert_eq!(list[4].id, "delay");
        assert_eq!(list[4].effects, 1);
        assert_eq!(count_off(&song, &hold), 5);
        hold.release("synthA");
        assert_eq!(count_off(&song, &hold), 4);
        assert!(!uses(&song, &hold)[0].off && uses(&song, &hold)[1].off);
        assert_eq!(count_off(&song, &State::default()), 0);

        let mut all = State::default();
        all.start();
        assert_eq!(channels_off(&song, &all), vec![0, 1, 2]);
        assert_eq!(inserts_off(&song, &all), vec![0, 1, 2]);
        assert_eq!(channels_off(&song, &hold), vec![2]);
        assert_eq!(inserts_off(&song, &hold), vec![0, 1, 2]);
        hold.release("delay");
        assert_eq!(inserts_off(&song, &hold), vec![0, 1]);
        assert!(channels_off(&song, &State::default()).is_empty());

        let states = plugin_states(&song);
        assert_eq!(states.len(), 8);
        assert_eq!(states.iter().filter(|s| s.contains("|state-")).count(), 8);
        assert!(states.iter().any(|s| s == "substitute|limiter|Limiter|state-limiter"));
    }

    // tests/PluginsOff190apTests.inc: the slotsOf checks of pluginsoff190ap_rack_never_asks_for_a_plugin_that_is_off
    #[test]
    fn slots_of_counts_a_patcher_once() {
        let song = song();
        assert_eq!(slots_of(&song, "synthA"), 3); // 2 channels + the Patcher
        assert_eq!(slots_of(&song, ""), 6); // 3 channels, 2 insert effects, the Patcher
        assert_eq!(slots_of(&song, "nope"), 0);
        assert_eq!(slots_of(&song, "delay"), 1);
    }
}
