//! The Online Sessions boundary.
//!
//! `RemotePlugins` is part of the Online Sessions feature, but the session stack itself
//! (`core/LiveSession`, `core/StandIns`, `core/SessionParts`) is much larger than this crate
//! and is not all in `lynx-core` yet. This module fixes the boundary:
//!
//! * the data that crosses it: [`Kind`], [`Key`] and [`Patch`] (LiveSession's wire model);
//! * [`LiveSession`]: who owns a part and which parts are unplayable here (LiveSession);
//! * [`StandIns`]: the plugin references of a channel / mixer insert (StandIns);
//! * [`SessionParts`]: the media parts a session carries (SessionParts, used by the tests).
//!
//! [`SongLiveSession`] and [`SongStandIns`] are real implementations over [`Song`] for the
//! parts `lynx-core` already models; the tests supply fakes for the rest.

use std::collections::BTreeSet;

use lynx_core::song::channel::PluginRef;
use lynx_core::song::meter::MAX_MIXER_TRACKS;
use lynx_core::song::project::session;
use lynx_core::song::session_ids::{from_hex, tag_of, to_hex};
use lynx_core::song::{ChannelDef, MixerTrack, Song};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum Kind {
    #[default]
    Globals = 1, // tempo, time signature, swing, master pitch, project switches, info, channel groups
    Session,     // the participants (names, colours, reserved ranges)
    Links,       // MIDI links and initial values
    Order,       // the order of the channels, patterns, automations and arrangements
    Arrangement, // an arrangement's name, loop and markers (a = uid)
    Channel,     // a = uid
    Pattern,     // a pattern's header: everything but its notes (a = uid)
    Notes,       // the notes of channel b in pattern a
    Automation,  // a = uid
    Clip,        // a = uid (the arrangement it is in is part of it)
    Insert,      // a = mixer index (0 = Master)
    Row,         // a = Playlist row
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Key {
    pub kind: Kind,
    pub a: u64,
    pub b: u64,
}

impl Key {
    pub const fn new(kind: Kind, a: u64, b: u64) -> Self {
        Self { kind, a, b }
    }

    // The wire form: "c:0000010000000003" …
    pub fn to_wire(&self) -> String {
        match self.kind {
            Kind::Globals => "g".into(),
            Kind::Session => "s".into(),
            Kind::Links => "l".into(),
            Kind::Order => "o".into(),
            Kind::Arrangement => format!("A:{}", to_hex(self.a)),
            Kind::Channel => format!("c:{}", to_hex(self.a)),
            Kind::Pattern => format!("p:{}", to_hex(self.a)),
            Kind::Notes => format!("n:{}:{}", to_hex(self.a), to_hex(self.b)),
            Kind::Automation => format!("a:{}", to_hex(self.a)),
            Kind::Clip => format!("k:{}", to_hex(self.a)),
            Kind::Insert => format!("m:{}", self.a),
            Kind::Row => format!("r:{}", self.a),
        }
    }

    pub fn from_wire(s: &str) -> Option<Key> {
        match s {
            "g" => return Some(Key::new(Kind::Globals, 0, 0)),
            "s" => return Some(Key::new(Kind::Session, 0, 0)),
            "l" => return Some(Key::new(Kind::Links, 0, 0)),
            "o" => return Some(Key::new(Kind::Order, 0, 0)),
            _ => {}
        }
        if s.len() < 3 || s.as_bytes()[1] != b':' {
            return None;
        }
        let rest = &s[2..];
        let hex = |h: &str| {
            let v = from_hex(h);
            if v == 0 { None } else { Some(v) }
        };
        let number = |n: &str| -> Option<u64> {
            if n.is_empty() || n.len() > 6 || !n.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            n.parse().ok()
        };
        match s.as_bytes()[0] {
            b'A' => hex(rest).map(|v| Key::new(Kind::Arrangement, v, 0)),
            b'c' => hex(rest).map(|v| Key::new(Kind::Channel, v, 0)),
            b'p' => hex(rest).map(|v| Key::new(Kind::Pattern, v, 0)),
            b'a' => hex(rest).map(|v| Key::new(Kind::Automation, v, 0)),
            b'k' => hex(rest).map(|v| Key::new(Kind::Clip, v, 0)),
            b'm' => number(rest).filter(|&v| v < MAX_MIXER_TRACKS as u64).map(|v| Key::new(Kind::Insert, v, 0)),
            b'r' => number(rest).filter(|&v| v < 100_000).map(|v| Key::new(Kind::Row, v, 0)),
            b'n' => {
                let colon = rest.find(':')?;
                let p = hex(&rest[..colon])?;
                let c = hex(&rest[colon + 1..])?;
                Some(Key::new(Kind::Notes, p, c))
            }
            _ => None,
        }
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_wire())
    }
}

// What changed between two states: `changed` keys take their value from `carrier`, `removed` keys are deleted.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub changed: Vec<Key>,
    pub removed: Vec<Key>,
    pub carrier: Song,
}

impl Patch {
    pub fn empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }
    pub fn keys(&self) -> Vec<Key> {
        let mut out = self.changed.clone();
        out.extend(self.removed.iter().copied());
        out
    }
}

// The session's view of a song: who owns a part, and which parts cannot play here.
pub trait LiveSession {
    fn owner_of(&self, key: &Key, song: &Song) -> u32;
    fn unplayable(&self, song: &Song, missing: &dyn Fn(&PluginRef) -> bool) -> BTreeSet<Key>;
}

// The plugin references a channel / mixer insert holds.
pub trait StandIns {
    fn plugins_of_channel<'a>(&self, c: &'a ChannelDef, out: &mut Vec<&'a PluginRef>);
    fn plugins_of_insert<'a>(&self, t: &'a MixerTrack, out: &mut Vec<&'a PluginRef>);
}

// A session's media parts (SessionParts): what travels as media.
pub trait SessionParts {
    fn media_bytes(&self) -> i64;
    fn has_media(&self, id: &str) -> bool;
}

// --- real implementations over the Song model ------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct SongLiveSession;

impl LiveSession for SongLiveSession {
    fn owner_of(&self, key: &Key, song: &Song) -> u32 {
        match key.kind {
            Kind::Channel | Kind::Pattern | Kind::Automation | Kind::Clip => tag_of(key.a),
            Kind::Notes => tag_of(key.b),
            Kind::Insert => {
                for p in &song.session.participants {
                    if p.tag != session::HOST_TAG && p.owns_insert(key.a as i32) {
                        return p.tag;
                    }
                }
                session::HOST_TAG
            }
            Kind::Row => {
                for p in &song.session.participants {
                    if p.tag != session::HOST_TAG && p.owns_row(key.a as i32) {
                        return p.tag;
                    }
                }
                session::HOST_TAG
            }
            _ => session::HOST_TAG,
        }
    }

    fn unplayable(&self, song: &Song, missing: &dyn Fn(&PluginRef) -> bool) -> BTreeSet<Key> {
        let stand_ins = SongStandIns;
        let mut out = BTreeSet::new();
        let any_missing = |refs: &[&PluginRef]| refs.iter().any(|r| missing(r));
        for c in song.channels.as_slice() {
            let mut refs = Vec::new();
            stand_ins.plugins_of_channel(c, &mut refs);
            if c.uid != 0 && any_missing(&refs) {
                out.insert(Key::new(Kind::Channel, c.uid, 0));
            }
        }
        for t in 1..song.mixer.size() {
            let mut refs = Vec::new();
            stand_ins.plugins_of_insert(&song.mixer.as_slice()[t], &mut refs);
            if any_missing(&refs) {
                out.insert(Key::new(Kind::Insert, t as u64, 0));
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SongStandIns;

fn add_ref<'a>(r: &'a PluginRef, out: &mut Vec<&'a PluginRef>) {
    if r.id.is_empty() && r.name.is_empty() {
        return;
    }
    if out.iter().any(|o| o.id == r.id && o.name == r.name) {
        return;
    }
    out.push(r);
}

fn doc_plugins<'a>(doc: &'a lynx_core::song::mixer::PatcherDoc, out: &mut Vec<&'a PluginRef>) {
    for node in doc.nodes.as_slice() {
        if node.generator {
            channel_plugins(&node.channel, out);
        } else {
            slot_plugins(&node.effect, out);
        }
    }
}

fn slot_plugins<'a>(slot: &'a lynx_core::song::mixer::EffectSlot, out: &mut Vec<&'a PluginRef>) {
    if slot.kind == lynx_core::song::mixer::EffectKind::Plugin {
        add_ref(&slot.plugin, out);
    }
    for b in &slot.branches {
        for s in &b.chain {
            slot_plugins(s, out);
        }
    }
    doc_plugins(&slot.patcher, out);
}

fn channel_plugins<'a>(c: &'a ChannelDef, out: &mut Vec<&'a PluginRef>) {
    if c.instrument == lynx_core::song::channel::InstrumentKind::Plugin {
        add_ref(&c.plugin, out);
    }
    if c.instrument == lynx_core::song::channel::InstrumentKind::Patcher {
        doc_plugins(&c.patcher, out);
    }
}

impl StandIns for SongStandIns {
    fn plugins_of_channel<'a>(&self, c: &'a ChannelDef, out: &mut Vec<&'a PluginRef>) {
        channel_plugins(c, out);
    }
    fn plugins_of_insert<'a>(&self, t: &'a MixerTrack, out: &mut Vec<&'a PluginRef>) {
        for s in t.effects.as_slice() {
            slot_plugins(s, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::mixer::{EffectBranch, EffectKind, EffectSlot, PatchNode};
    use lynx_core::song::project::SessionParticipant;
    use lynx_core::song::session_ids::make as make_uid;

    #[test]
    fn keys_survive_their_wire_form() {
        let keys = [
            Key::new(Kind::Globals, 0, 0),
            Key::new(Kind::Session, 0, 0),
            Key::new(Kind::Links, 0, 0),
            Key::new(Kind::Order, 0, 0),
            Key::new(Kind::Arrangement, make_uid(1, 7), 0),
            Key::new(Kind::Channel, make_uid(2, 3), 0),
            Key::new(Kind::Pattern, make_uid(2, 4), 0),
            Key::new(Kind::Notes, make_uid(2, 4), make_uid(2, 3)),
            Key::new(Kind::Automation, make_uid(3, 9), 0),
            Key::new(Kind::Clip, make_uid(1, 12), 0),
            Key::new(Kind::Insert, 5, 0),
            Key::new(Kind::Row, 42, 0),
        ];
        for k in keys {
            assert_eq!(Key::from_wire(&k.to_wire()), Some(k));
        }
        assert_eq!(Key::from_wire("n:12"), None);
        assert_eq!(Key::from_wire("m:99999999"), None);
        assert_eq!(Key::from_wire("r:100000"), None);
        assert_eq!(Key::from_wire("x:1"), None);
        assert_eq!(Key::from_wire(""), None);
    }

    #[test]
    fn song_live_session_owner_of() {
        let mut song = Song::default();
        let mut ana = SessionParticipant::default();
        ana.tag = 2;
        ana.insert_first = 10;
        ana.insert_count = 4;
        ana.row_first = 20;
        ana.row_count = 5;
        song.session.participants.push(ana);

        let sess = SongLiveSession;
        assert_eq!(sess.owner_of(&Key::new(Kind::Globals, 0, 0), &song), session::HOST_TAG);
        assert_eq!(sess.owner_of(&Key::new(Kind::Channel, make_uid(2, 1), 0), &song), 2);
        assert_eq!(sess.owner_of(&Key::new(Kind::Notes, make_uid(1, 1), make_uid(2, 1)), &song), 2);
        assert_eq!(sess.owner_of(&Key::new(Kind::Insert, 10, 0), &song), 2);
        assert_eq!(sess.owner_of(&Key::new(Kind::Insert, 1, 0), &song), session::HOST_TAG);
        assert_eq!(sess.owner_of(&Key::new(Kind::Row, 24, 0), &song), 2);
        assert_eq!(sess.owner_of(&Key::new(Kind::Row, 25, 0), &song), session::HOST_TAG);
    }

    #[test]
    fn song_live_session_unplayable_and_stand_ins() {
        let mut song = Song::default();
        let mut c = ChannelDef::default();
        c.uid = make_uid(2, 1);
        c.instrument = InstrumentKind::Plugin;
        c.plugin.id = "vst3:serum".into();
        c.plugin.name = "Serum".into();
        song.channels.push(c);

        let mut p_chan = ChannelDef::default();
        p_chan.uid = make_uid(2, 2);
        p_chan.instrument = InstrumentKind::Patcher;
        let mut gen_node = PatchNode::default();
        gen_node.generator = true;
        gen_node.channel.instrument = InstrumentKind::Plugin;
        gen_node.channel.plugin.id = "vst3:serum".into();
        gen_node.channel.plugin.name = "Serum".into();
        p_chan.patcher.nodes.push(gen_node);
        song.channels.push(p_chan);

        song.mixer.resize(6, MixerTrack::default());
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::Plugin;
        slot.plugin.id = "vst3:valhalla".into();
        slot.plugin.name = "Valhalla".into();
        let mut branch_slot = EffectSlot::default();
        branch_slot.kind = EffectKind::Plugin;
        branch_slot.plugin.id = "vst3:valhalla".into();
        branch_slot.plugin.name = "Valhalla".into();
        slot.branches.push(EffectBranch { chain: vec![branch_slot], ..Default::default() });
        song.mixer[5].effects.push(slot);

        let mut refs = Vec::new();
        SongStandIns.plugins_of_insert(&song.mixer.as_slice()[5], &mut refs);
        assert_eq!(refs.len(), 1); // deduplicated across branches

        let sess = SongLiveSession;
        let ch1 = Key::new(Kind::Channel, make_uid(2, 1), 0);
        let ch2 = Key::new(Kind::Channel, make_uid(2, 2), 0);
        let ins5 = Key::new(Kind::Insert, 5, 0);

        let host_needs = sess.unplayable(&song, &|_| true);
        assert_eq!(host_needs, BTreeSet::from([ch1, ch2, ins5]));
        assert!(sess.unplayable(&song, &|_| false).is_empty());
        assert_eq!(
            sess.unplayable(&song, &|r| r.name != "Serum"),
            BTreeSet::from([ins5])
        );
    }
}

