//! Tests for the remote-plugins port (`core/RemotePlugins.h`) with fakes for the Online
//! Sessions boundary (`LiveSession`, `StandIns`), from the pure cases of
//! `tests/Remote190aiTests.inc` plus the limits the header documents.

use std::collections::BTreeSet;

use lynx_core::song::channel::{ChannelDef, InstrumentKind, PluginRef};
use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerTrack};
use lynx_core::song::Song;
use lynx_core_h::online::{Key, Kind, LiveSession, Patch, StandIns};
use lynx_core_h::remote_plugins as rp;

fn song_with_plugins() -> Song {
    let mut s = Song::default();
    let mut c = ChannelDef::default();
    c.uid = 0x100;
    c.instrument = InstrumentKind::Plugin;
    c.plugin.id = "chan-plug".into();
    c.plugin.name = "Chan Plug".into();
    s.channels.push(c);

    let mut t = MixerTrack::default();
    let mut slot = EffectSlot::default();
    slot.kind = EffectKind::Plugin;
    slot.plugin.id = "fx-plug".into();
    slot.plugin.name = "FX Plug".into();
    t.effects.push(slot);
    s.mixer.push(t);
    s
}

struct FakeSession {
    owner: u32,
    unplayable: BTreeSet<Key>,
}

impl LiveSession for FakeSession {
    fn owner_of(&self, _key: &Key, _song: &Song) -> u32 {
        self.owner
    }
    fn unplayable(&self, _song: &Song, _missing: &dyn Fn(&PluginRef) -> bool) -> BTreeSet<Key> {
        self.unplayable.clone()
    }
}

struct FakeStandIns;

impl StandIns for FakeStandIns {
    fn plugins_of_channel<'a>(&self, c: &'a ChannelDef, out: &mut Vec<&'a PluginRef>) {
        if !c.plugin.id.is_empty() {
            out.push(&c.plugin);
        }
    }
    fn plugins_of_insert<'a>(&self, t: &'a MixerTrack, out: &mut Vec<&'a PluginRef>) {
        for s in t.effects.as_slice() {
            if !s.plugin.id.is_empty() {
                out.push(&s.plugin);
            }
        }
    }
}

fn session() -> FakeSession {
    FakeSession { owner: 1, unplayable: BTreeSet::new() }
}

#[test]
fn what_arrives_from_the_network_is_cut_to_the_limits() {
    let mut shared = rp::Shared {
        id: "x".repeat(600),
        name: "y".repeat(100),
        vendor: "v".into(),
        format: "f".repeat(20),
        instrument: true,
        params: vec![
            rp::Param { index: 1, name: "n".repeat(100), def: 2.0, steps: 1, step_names: vec!["a".into()], ..Default::default() },
            rp::Param { index: 1, name: "dup".into(), ..Default::default() },
            rp::Param { index: -1, ..Default::default() },
            rp::Param { index: 2, def: f32::NAN, steps: 3, step_names: vec!["a".into(), "b".into()], ..Default::default() },
        ],
    };
    rp::clean_shared(&mut shared);
    assert_eq!(shared.id.len(), 512);
    assert_eq!(shared.name.len(), rp::MAX_TEXT);
    assert_eq!(shared.format.len(), 16);
    assert_eq!(shared.params.len(), 2); // the duplicate and the negative index are gone
    assert_eq!(shared.params[0].index, 1);
    assert_eq!(shared.params[0].name.len(), rp::MAX_TEXT);
    assert_eq!(shared.params[0].def, 1.0);
    assert_eq!(shared.params[0].steps, 0); // fewer than 2 positions: continuous
    assert!(shared.params[0].step_names.is_empty()); // names did not match the steps
    assert_eq!(shared.params[1].def, 0.0); // NaN
    assert!(shared.params[1].step_names.is_empty()); // more steps than names

    let mut list = vec![shared.clone(), shared.clone(), rp::Shared::default()];
    rp::clean_shared_list(&mut list);
    assert_eq!(list.len(), 1); // the duplicate id and the empty id are gone
    assert!(rp::find(&list, &list[0].id).is_some() && rp::find(&list, "none").is_none());
}

#[test]
fn values_on_a_plugin_ref_stay_sorted_and_clean() {
    let mut r = PluginRef::default();
    assert!(rp::set_value(&mut r, 5, 0.5));
    assert!(rp::set_value(&mut r, 1, 2.0)); // clamped
    assert!(!rp::set_value(&mut r, 1, 1.0)); // nothing changed
    assert!(rp::set_value(&mut r, 1, 0.25));
    assert!(!rp::set_value(&mut r, -1, 0.5));
    assert_eq!(r.values, vec![(1, 0.25), (5, 0.5)]);
    assert_eq!(rp::value_of(&r, 5, -1.0), 0.5);
    assert_eq!(rp::value_of(&r, 9, -1.0), -1.0);

    r.values = vec![(2, 0.1), (2, 0.9), (-1, 0.5), (3, f32::NAN)];
    rp::clean_values(&mut r);
    assert_eq!(r.values, vec![(2, 0.9), (3, 0.0)]); // the last of an index wins
}

#[test]
fn a_guest_ref_carries_the_hosts_id_and_no_state() {
    let shared = rp::Shared { id: "host-plug".into(), name: "Host Plug".into(), ..Default::default() };
    let r = rp::make_ref(&shared, 7);
    assert_eq!(r.id, "host-plug");
    assert_eq!(r.name, "Host Plug");
    assert_eq!(r.played_by, 7);
    assert!(r.values.is_empty() && r.state.is_empty());
}

#[test]
fn refs_are_found_on_channels_and_inserts() {
    let mut song = song_with_plugins();
    let mut seen = Vec::new();
    rp::for_each_ref_const(&song, |r, place| seen.push((r.id.clone(), place)));
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].1, rp::Place { part: Key::new(Kind::Channel, 0x100, 0), slot: -1 });
    assert_eq!(seen[1].1, rp::Place { part: Key::new(Kind::Insert, 0, 0), slot: 0 });

    let channel_place = seen[0].1;
    let insert_place = seen[1].1;
    assert_eq!(rp::ref_at_const(&song, &channel_place).unwrap().id, "chan-plug");
    assert_eq!(rp::ref_at_const(&song, &insert_place).unwrap().id, "fx-plug");
    assert!(rp::ref_at_const(&song, &rp::Place { part: Key::new(Kind::Row, 99, 0), slot: 0 }).is_none());
    assert_eq!(rp::ref_at(&mut song, &insert_place).unwrap().id, "fx-plug");

    let s = session();
    assert!(rp::uses(&song, 0, &s).is_empty()); // nobody plays them yet
    rp::ref_at(&mut song, &channel_place).unwrap().played_by = 9;
    let used = rp::uses(&song, 9, &s);
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].owner, 1);
    assert_eq!(used[0].id, "chan-plug");
}

#[test]
fn a_guests_proposal_never_carries_a_state() {
    let mut carrier = song_with_plugins();
    let place = rp::Place { part: Key::new(Kind::Channel, 0x100, 0), slot: -1 };
    {
        let r = rp::ref_at(&mut carrier, &place).unwrap();
        r.played_by = 9;
        *r.state.edit() = "garbage".into();
        r.values = vec![(1, 0.5), (1, 0.9), (2, 1.5)];
    }
    rp::sanitize(&mut carrier, 1);
    let r = rp::ref_at_const(&carrier, &place).unwrap();
    assert_eq!(r.played_by, 1);
    assert!(r.state.is_empty());
    assert_eq!(r.values, vec![(1, 0.9), (2, 1.0)]);

    // an unhosted ref keeps nothing
    let mut plain = song_with_plugins();
    rp::ref_at(&mut plain, &place).unwrap().values = vec![(1, 0.5)];
    rp::sanitize(&mut plain, 1);
    assert!(rp::ref_at_const(&plain, &place).unwrap().values.is_empty());
}

#[test]
fn value_edits_counts_only_changed_hosted_parameters() {
    let place = rp::Place { part: Key::new(Kind::Channel, 0x100, 0), slot: -1 };
    let mut confirmed = song_with_plugins();
    rp::ref_at(&mut confirmed, &place).unwrap().values = vec![(1, 0.5)];
    let mut carrier = confirmed.clone();
    {
        let r = rp::ref_at(&mut carrier, &place).unwrap();
        r.played_by = 1;
        r.values = vec![(1, 0.7), (2, 0.2)];
    }
    let patch = Patch { changed: vec![place.part], removed: Vec::new(), carrier };
    // one value changed and one added
    assert_eq!(rp::value_edits(&confirmed, &patch), 2);

    // a part the patch does not list counts nothing
    let quiet = Patch { changed: Vec::new(), ..patch.clone() };
    assert_eq!(rp::value_edits(&confirmed, &quiet), 0);
}

#[test]
fn the_limiter_refills_over_time() {
    let mut l = rp::Limiter::new(10.0, 10.0);
    assert!(l.allow(1, 0.0, 10));
    assert!(!l.allow(1, 0.0, 1));
    assert!(l.allow(1, 1000.0, 10)); // a second refills the bucket
    assert!(l.allow(2, 0.0, 10)); // per guest
    assert!(l.allow(1, 1000.0, 0)); // nothing to count
}

#[test]
fn the_outbox_batches_writes_and_forgets_arrived_values() {
    let mut ob = rp::Outbox::new(200.0, 700.0, 5);
    let mut r = PluginRef::default();
    ob.set(1, 0.5, 0.0);
    assert_eq!(ob.showing(1), Some(0.5));
    assert_eq!(ob.showing(2), None);
    assert_eq!(ob.due(&r, 0.0), vec![(1, 0.5)]);
    assert!(ob.due(&r, 100.0).is_empty()); // too soon after the last write
    r.values = vec![(1, 0.5)];
    assert!(ob.due(&r, 2000.0).is_empty()); // arrived and not undone for a while: done
    assert!(ob.empty());
}

#[test]
fn a_participant_renders_only_shared_plugins_played_by_them() {
    let song = song_with_plugins();
    let key = Key::new(Kind::Channel, 0x100, 0);
    let needed: BTreeSet<Key> = [key].into_iter().collect();
    let s = FakeSession { owner: 1, unplayable: BTreeSet::new() };
    let stand_ins = FakeStandIns;
    let missing = |_: &PluginRef| false;
    let shared = |id: &str| id == "chan-plug";

    // not mine: nothing to render
    assert!(rp::to_render(&song, &needed, 0, &missing, &shared, &s, &stand_ins).is_empty());

    let mut played = song.clone();
    rp::ref_at(&mut played, &rp::Place { part: key, slot: -1 }).unwrap().played_by = 3;
    assert_eq!(rp::to_render(&played, &needed, 3, &missing, &shared, &s, &stand_ins), vec![key]);

    // a plugin not shared now, or the owner is me: no
    assert!(rp::to_render(&played, &needed, 3, &missing, &|_| false, &s, &stand_ins).is_empty());
    let mine = FakeSession { owner: 3, unplayable: BTreeSet::new() };
    assert!(rp::to_render(&played, &needed, 3, &missing, &shared, &mine, &stand_ins).is_empty());

    // a plugin missing here: the part is unplayable
    let blocked = FakeSession { owner: 1, unplayable: [key].into_iter().collect() };
    assert!(rp::to_render(&played, &needed, 3, &missing, &shared, &blocked, &stand_ins).is_empty());
}

#[test]
fn ending_the_session_clears_who_plays_and_the_values() {
    let mut song = song_with_plugins();
    let place = rp::Place { part: Key::new(Kind::Insert, 0, 0), slot: 0 };
    {
        let r = rp::ref_at(&mut song, &place).unwrap();
        r.played_by = 3;
        r.values = vec![(1, 0.5)];
    }
    rp::end_session(&mut song, true);
    let r = rp::ref_at_const(&song, &place).unwrap();
    assert_eq!(r.played_by, 0);
    assert!(r.values.is_empty());
}

#[test]
fn who_renders_live_stand_ins_with_song_session() {
    use lynx_core::song::project::SessionParticipant;
    use lynx_core::song::session_ids::make as make_uid;
    use lynx_core_h::online::{SongLiveSession, SongStandIns};

    let mut song = Song::default();
    let mut ana = SessionParticipant::default();
    ana.tag = 2;
    ana.insert_first = 4;
    ana.insert_count = 2;
    song.session.participants.push(ana);

    let mut c = ChannelDef::default();
    c.uid = make_uid(2, 1);
    c.instrument = InstrumentKind::Plugin;
    c.plugin.id = "vst3:serum".into();
    c.plugin.name = "Serum".into();
    c.plugin.played_by = 2;
    song.channels.push(c);

    song.mixer.resize(6, MixerTrack::default());
    let mut slot = EffectSlot::default();
    slot.kind = EffectKind::Plugin;
    slot.plugin.id = "vst3:valhalla".into();
    slot.plugin.name = "Valhalla".into();
    slot.plugin.played_by = 2;
    song.mixer[4].effects.push(slot);

    let sess = SongLiveSession;
    let stand_ins = SongStandIns;
    let lead_key = Key::new(Kind::Channel, make_uid(2, 1), 0);
    let insert_key = Key::new(Kind::Insert, 4, 0);

    let host_needs = sess.unplayable(&song, &|_| true);
    assert_eq!(host_needs, BTreeSet::from([lead_key, insert_key]));
    assert!(sess.unplayable(&song, &|_| false).is_empty());
    assert_eq!(
        sess.unplayable(&song, &|r| r.name != "Serum"),
        BTreeSet::from([insert_key])
    );

    // Ana (2) renders both; host (1) and Pedro (3) render nothing.
    assert_eq!(
        rp::to_render(&song, &host_needs, 2, &|_| false, &|_| true, &sess, &stand_ins).len(),
        2
    );
    assert!(rp::to_render(&song, &host_needs, 1, &|_| true, &|_| true, &sess, &stand_ins).is_empty());
    assert!(rp::to_render(&song, &host_needs, 3, &|r| r.name != "Serum", &|_| true, &sess, &stand_ins).is_empty());
    assert!(rp::to_render(&song, &BTreeSet::new(), 2, &|_| false, &|_| true, &sess, &stand_ins).is_empty());
}
