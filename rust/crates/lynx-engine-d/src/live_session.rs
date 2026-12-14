//! Live-session model. Port of `src/core/LiveSession.{h,cpp}`: the protocol constants, the
//! version gates, the entity `Key`, permissions, the kept-local list, the canonical
//! diff/apply over songs whose list indices differ, the host `Authority`, every peer's
//! `Replica`, per-user undo, media budgets, chat cleaning, host-transport following and the
//! live stand-in predicates (`unplayable` / `to_render`).
//!
//! Boundary: none for the pure model. The network transport lives in `live_link` and the
//! session manager's wiring (engine, crypto, relay) is `live_sessions`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use lynx_core::song::meter::{MAX_MIXER_TRACKS, PPQ};
use lynx_core::song::patternblocks;
use lynx_core::song::project::session::HOST_TAG;
use lynx_core::song::session_ids::{from_hex, make, normalize as normalize_uids, refs, tag_of, to_hex, COUNTER_MASK};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::project::{Arrangement, PlayMode};
use lynx_core::song::{clipops, AutomationTargetKind, ChannelDef, ClipKind, MixerTrack, Song};

/// Compares two LYNX version strings; < 0: a older, 0: same, > 0: a newer. The same
/// dotted-number comparison as `lynx-core-f`'s project safety (kept here so this crate does not
/// depend on that crate's moving parts).
fn compare_versions(a: &str, b: &str) -> i32 {
    fn numbers(v: &str) -> Vec<i64> {
        let mut parts = Vec::new();
        let mut n: i64 = 0;
        let mut in_number = false;
        for c in v.chars() {
            if c.is_ascii_digit() {
                n = (n * 10 + c.to_digit(10).unwrap() as i64).min(1_000_000_000);
                in_number = true;
            } else if c == '.' && in_number {
                parts.push(n);
                n = 0;
                in_number = false;
            } else {
                break;
            }
        }
        if in_number {
            parts.push(n);
        }
        parts
    }
    let x = numbers(a);
    let y = numbers(b);
    for i in 0..x.len().max(y.len()) {
        let p = x.get(i).copied().unwrap_or(0);
        let q = y.get(i).copied().unwrap_or(0);
        if p != q {
            return if p < q { -1 } else { 1 };
        }
    }
    0
}

/// The live-session protocol version.
pub const PROTOCOL_VERSION: i32 = 4;
/// The first release whose guests take the host's tempo and project settings.
pub const SETTINGS_SYNC_SINCE: &str = "0.1.32";
/// The first release that shares the Mixer's per-insert effects switch, pinned tracks and notes.
pub const INSERT_ITEMS_SINCE: &str = "0.1.33";
/// The first release with the native effect Diptych.
pub const DIPTYCH_SINCE: &str = "0.1.34";
/// Every release that put something into a shared session the release before cannot hold.
pub const ITEM_BOUNDARIES: [&str; 2] = [INSERT_ITEMS_SINCE, DIPTYCH_SINCE];
/// How many commits the host keeps to replay to someone who reconnects.
pub const REPLAY_LIMIT: usize = 4096;

/// A guest of a release before `SETTINGS_SYNC_SINCE` keeps its own settings.
pub fn keeps_own_settings(guest_version: &str, host_version: &str) -> bool {
    !guest_version.is_empty() && guest_version != host_version && compare_versions(guest_version, SETTINGS_SYNC_SINCE) < 0
}

/// `other` is a release before `since` and `own` is `since` or later.
pub fn misses_since(other_version: &str, own_version: &str, since: &str) -> bool {
    !other_version.is_empty()
        && other_version != own_version
        && compare_versions(other_version, since) < 0
        && compare_versions(own_version, since) >= 0
}

pub fn misses_insert_items(other_version: &str, own_version: &str) -> bool {
    misses_since(other_version, own_version, INSERT_ITEMS_SINCE)
}

pub fn misses_live_items(other_version: &str, own_version: &str) -> bool {
    ITEM_BOUNDARIES.iter().any(|since| misses_since(other_version, own_version, since))
}

pub fn misses_diptych(other_version: &str, own_version: &str) -> bool {
    misses_since(other_version, own_version, DIPTYCH_SINCE)
}

/// The `savedBy` stamp at the head of a .lynx JSON text, or "" when there is none.
pub fn saved_by_of(json: &str) -> String {
    let Some(key) = json.find("\"savedBy\"") else {
        return String::new();
    };
    let bytes = json.as_bytes();
    let mut i = key + 9;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b':') {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'"' {
        return String::new();
    }
    i += 1;
    let Some(end) = json[i..].find('"').map(|at| at + i) else {
        return String::new();
    };
    if end == i || end - i > 32 {
        return String::new();
    }
    let version = &json[i..end];
    if !version.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') {
        return String::new();
    }
    version.to_owned()
}

/// What an entity is: the unit that is compared, owned and conflict-checked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    #[default]
    Globals,
    Session,
    Links,
    Order,
    Arrangement,
    Channel,
    Pattern,
    Notes,
    Automation,
    Clip,
    Insert,
    Row,
}

/// An entity: its kind and up to two identifiers (uids, or list indices).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub kind: Kind,
    pub a: u64,
    pub b: u64,
}

impl Key {
    pub fn new(kind: Kind, a: u64, b: u64) -> Self {
        Self { kind, a, b }
    }

    /// The wire form: "g", "c:0000010000000003", "n:<pattern>:<channel>", "m:12", "r:3"...
    pub fn to_wire(self) -> String {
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
        let bytes = s.as_bytes();
        if bytes.len() < 3 || bytes[1] != b':' {
            return None;
        }
        let rest = &s[2..];
        let hex = |h: &str| {
            let v = from_hex(h);
            (v != 0).then_some(v)
        };
        let number = |n: &str| -> Option<u64> {
            if n.is_empty() || n.len() > 6 || !n.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            n.parse::<u64>().ok()
        };
        match bytes[0] {
            b'A' => hex(rest).map(|v| Key::new(Kind::Arrangement, v, 0)),
            b'c' => hex(rest).map(|v| Key::new(Kind::Channel, v, 0)),
            b'p' => hex(rest).map(|v| Key::new(Kind::Pattern, v, 0)),
            b'a' => hex(rest).map(|v| Key::new(Kind::Automation, v, 0)),
            b'k' => hex(rest).map(|v| Key::new(Kind::Clip, v, 0)),
            b'm' => number(rest).filter(|v| *v < MAX_MIXER_TRACKS as u64).map(|v| Key::new(Kind::Insert, v, 0)),
            b'r' => number(rest).filter(|v| *v < 100_000).map(|v| Key::new(Kind::Row, v, 0)),
            b'n' => {
                let colon = rest.find(':')?;
                match (hex(&rest[..colon]), hex(&rest[colon + 1..])) {
                    (Some(p), Some(c)) => Some(Key::new(Kind::Notes, p, c)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// What changed between two states: `changed` keys take their value from `carrier`,
/// `removed` keys are deleted.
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

/// Whether participant `tag` may change (or create / delete) `key`, judged on the state `song`,
/// with `proposed` the song the change comes from. The host may change everything.
pub fn may_edit(tag: u32, perms: &Permissions, key: Key, song: &Song, _proposed: &Song) -> bool {
    if tag == HOST_TAG {
        return true;
    }
    if perms.listener {
        return false;
    }
    if perms.edit_everything {
        return key.kind != Kind::Session;
    }
    if perms.settings && (key.kind == Kind::Globals || key.kind == Kind::Arrangement) {
        return true;
    }
    let me = song.session.find(tag);
    match key.kind {
        Kind::Globals | Kind::Session | Kind::Links | Kind::Order | Kind::Arrangement => false,
        Kind::Channel | Kind::Pattern | Kind::Automation | Kind::Clip => tag_of(key.a) == tag,
        Kind::Notes => tag_of(key.b) == tag,
        Kind::Insert => key.a != 0 && me.is_some_and(|p| p.owns_insert(key.a as i32)),
        Kind::Row => me.is_some_and(|p| p.owns_row(key.a as i32)),
    }
}

/// Who owns an entity: the uid's participant tag, or the participant who owns an insert / row.
pub fn owner_of(key: Key, song: &Song) -> u32 {    match key.kind {
        Kind::Channel | Kind::Pattern | Kind::Automation | Kind::Clip => tag_of(key.a),
        Kind::Notes => tag_of(key.b),
        Kind::Insert => song
            .session
            .participants
            .iter()
            .find(|p| p.tag != HOST_TAG && p.owns_insert(key.a as i32))
            .map(|p| p.tag)
            .unwrap_or(HOST_TAG),
        Kind::Row => song
            .session
            .participants
            .iter()
            .find(|p| p.tag != HOST_TAG && p.owns_row(key.a as i32))
            .map(|p| p.tag)
            .unwrap_or(HOST_TAG),
        _ => HOST_TAG,
    }
}

/// What a participant may edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    /// The host's "Edit everything".
    pub edit_everything: bool,
    /// No edits at all.
    pub listener: bool,
    /// "Tempo & project settings": the globals and the arrangements' markers.
    pub settings: bool,
}

/// Song-level things an Online Session does not share yet; each copy keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptLocal {
    Vcas,
    MainVolume,
    Modulators,
    ClipGrid,
    Grooves,
    MixSnapshots,
    MasterLook,
}

pub const KEPT_LOCAL_COUNT: usize = 7;

pub const KEPT_LOCAL_ALL: [KeptLocal; KEPT_LOCAL_COUNT] = [
    KeptLocal::Vcas,
    KeptLocal::MainVolume,
    KeptLocal::Modulators,
    KeptLocal::ClipGrid,
    KeptLocal::Grooves,
    KeptLocal::MixSnapshots,
    KeptLocal::MasterLook,
];

/// The item's name as the UI shows it (an English translation key).
pub fn kept_local_name(item: KeptLocal) -> &'static str {
    match item {
        KeptLocal::Vcas => "VCA",
        KeptLocal::MainVolume => "Main volume",
        KeptLocal::Modulators => "Modulators",
        KeptLocal::ClipGrid => "Clip grid",
        KeptLocal::Grooves => "Grooves",
        KeptLocal::MixSnapshots => "Mix snapshots (LYNX)",
        KeptLocal::MasterLook => "Master looks",
    }
}

/// A proposal: the proposer's own sequence number, the revision they had confirmed, and the patch.
#[derive(Clone, Debug, Default)]
pub struct Proposal {
    pub seq: u32,
    pub base_rev: u64,
    pub patch: Patch,
}

/// What the host broadcasts for one accepted proposal.
#[derive(Clone, Debug, Default)]
pub struct Commit {
    /// The host revision this commit makes.
    pub rev: u64,
    /// Whose proposal it is (participant tag).
    pub origin: u32,
    /// The proposal's seq (0: none).
    pub seq: u32,
    /// What changed (may be empty: everything was rejected).
    pub patch: Patch,
    /// The proposal's keys that were not accepted (only meaningful for the origin).
    pub rejected: Vec<Key>,
    /// Why, for the hint bar ("owned" / "conflict").
    pub reason: String,
}

/// Who changed an entity last (the conflict check).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub rev: u64,
    pub origin: u32,
}

/// How a patch changes a song. `SongPatchApplier` is this module's own `apply_patch`.
pub trait PatchApplier {
    fn apply(&self, song: &mut Song, patch: &Patch);
}

/// The serialiser's round trip (the engine: the .lynx JSON; tests: identity or a rounding
/// fake). A patch is applied everywhere only in the form every peer receives, so all copies
/// stay bit-identical.
pub type Codec = Arc<dyn Fn(&Patch) -> Patch + Send + Sync>;

fn identity_codec(patch: &Patch) -> Patch {
    patch.clone()
}

/// The host's authority: the confirmed state, its revision, the commit log and who changed what.
pub struct Authority {
    state: Song,
    rev: u64,
    start_revision: u64,
    epoch_id: u64,
    permissions: BTreeMap<u32, Permissions>,
    last_change: BTreeMap<Key, Change>,
    log: VecDeque<Commit>,
    codec: Option<Codec>,
}

impl Authority {
    /// `initial` at `start_rev`; `epoch` is this run of the host (revisions are only comparable
    /// within one epoch).
    pub fn new(initial: Song, start_rev: u64, epoch: u64) -> Self {
        Self {
            state: initial,
            rev: start_rev,
            start_revision: start_rev,
            epoch_id: epoch,
            permissions: BTreeMap::new(),
            last_change: BTreeMap::new(),
            log: VecDeque::new(),
            codec: None,
        }
    }

    /// As `new`, with the serialiser round trip every peer receives (identity when `None`).
    pub fn with_codec(initial: Song, start_rev: u64, epoch: u64, codec: Option<Codec>) -> Self {
        let mut authority = Self::new(initial, start_rev, epoch);
        authority.codec = codec;
        authority
    }

    pub fn epoch(&self) -> u64 {
        self.epoch_id
    }

    pub fn confirmed(&self) -> &Song {
        &self.state
    }

    pub fn revision(&self) -> u64 {
        self.rev
    }

    pub fn set_permissions(&mut self, tag: u32, permissions: Permissions) {
        self.permissions.insert(tag, permissions);
    }

    pub fn permissions_of(&self, tag: u32) -> Permissions {
        self.permissions.get(&tag).copied().unwrap_or_default()
    }

    /// The commits after revision `from`, oldest first; `None` when they are no longer all kept
    /// or `from` is not one of ours (that peer needs a fresh snapshot).
    pub fn since(&self, from: u64) -> Option<Vec<Commit>> {
        if from > self.rev {
            return None; // a revision we never made: this host restarted behind the peer
        }
        let mut out = Vec::new();
        if from == self.rev {
            return Some(out);
        }
        if self.log.is_empty() || self.log.front().unwrap().rev > from + 1 {
            return None;
        }
        for c in &self.log {
            if c.rev > from {
                out.push(c.clone());
            }
        }
        Some(out)
    }

    /// The same for a peer that comes back from another epoch (always a snapshot).
    pub fn since_epoch(&self, from: u64, from_epoch: u64) -> Option<Vec<Commit>> {
        if from_epoch != self.epoch_id {
            return None;
        }
        self.since(from)
    }

    /// Whether a peer at (`from_epoch`, `rev`) saw commits this host no longer has.
    pub fn lost_commits_of(&self, from_epoch: u64, rev: u64) -> bool {
        from_epoch != self.epoch_id && rev > self.start_revision
    }

    pub fn changes(&self) -> &BTreeMap<Key, Change> {
        &self.last_change
    }

    pub fn restore_changes(&mut self, changes: BTreeMap<Key, Change>) {
        self.last_change = changes;
    }

    /// Applies one already-judged patch through `codec` (the form every peer receives), records
    /// the commit and returns it. An empty patch makes no commit (its `rev` is the current one).
    pub fn commit_patch<F, A>(&mut self, origin: u32, seq: u32, patch: Patch, codec: F, applier: &A) -> Commit
    where
        F: Fn(&Patch) -> Patch,
        A: PatchApplier,
    {
        self.commit_inner(origin, seq, patch, &codec, applier)
    }

    fn commit_inner<A>(&mut self, origin: u32, seq: u32, patch: Patch, codec: &dyn Fn(&Patch) -> Patch, applier: &A) -> Commit
    where
        A: PatchApplier,
    {
        let mut c = Commit { rev: self.rev, origin, seq, ..Commit::default() };
        if !patch.empty() {
            c.patch = codec(&patch);
            applier.apply(&mut self.state, &c.patch);
            self.rev += 1;
            c.rev = self.rev;
            for k in c.patch.keys() {
                self.last_change.insert(k, Change { rev: self.rev, origin });
            }
            self.log.push_back(c.clone());
            if self.log.len() > REPLAY_LIMIT {
                self.log.pop_front();
            }
        }
        c
    }

    fn commit_own(&mut self, origin: u32, seq: u32, patch: Patch) -> Commit {
        let codec = self.codec.clone();
        match &codec {
            Some(c) => self.commit_inner(origin, seq, patch, c.as_ref(), &SongPatchApplier),
            None => self.commit_inner(origin, seq, patch, &identity_codec, &SongPatchApplier),
        }
    }

    /// Orders one proposal: checks permissions and conflicts per entity, applies what passes,
    /// runs the normalisations every edit runs (pattern lengths move their clips, uids are
    /// normalised) and returns the commit to broadcast (rev + 1 when anything changed).
    /// Ripples (an entity changed as a consequence of an allowed edit, the same way here) are
    /// accepted.
    pub fn propose(&mut self, origin: u32, proposal: &Proposal) -> Commit {
        let p = &proposal.patch;
        let perm = self.permissions_of(origin);
        let mut allowed: BTreeSet<Key> = BTreeSet::new();
        let mut not_owned: BTreeSet<Key> = BTreeSet::new();
        let mut conflicts: BTreeSet<Key> = BTreeSet::new();
        for k in p.keys() {
            if k.kind == Kind::Order && origin != HOST_TAG && !perm.edit_everything {
                continue; // (a guest's new things go at the end; reordering is the host's — not an error)
            }
            if !may_edit(origin, &perm, k, &self.state, &p.carrier) {
                not_owned.insert(k);
                continue;
            }
            match self.last_change.get(&k) {
                Some(change) if change.rev > proposal.base_rev && change.origin != origin => {
                    conflicts.insert(k);
                }
                _ => {
                    allowed.insert(k);
                }
            }
        }
        let mut r = self.state.clone();
        let lengths = r.pattern_lengths();
        apply_patch(&mut r, p, &|k| allowed.contains(&k));
        lynx_core::song::follow_pattern_lengths(&lengths, &mut r);
        normalize_uids(&mut r);

        let mut rejected: Vec<Key> = conflicts.iter().copied().collect();
        if !not_owned.is_empty() {
            let ur = canon(&r);
            let uc = canon(&p.carrier);
            for k in &not_owned {
                if !same_key(&ur, &uc, *k) {
                    // (a ripple of an allowed edit that came out the same here is fine)
                    rejected.push(*k);
                }
            }
        }
        let patch = diff(&self.state, &r, None);
        let has_conflicts = !conflicts.is_empty();
        let mut commit = self.commit_own(origin, proposal.seq, patch);
        commit.reason = if rejected.is_empty() {
            String::new()
        } else if has_conflicts {
            "conflict".to_string()
        } else {
            "owned".to_string()
        };
        commit.rejected = rejected;
        commit
    }

    /// The host changes the participants (join, leave, colours): a commit like any other.
    pub fn set_participants(&mut self, participants: Vec<lynx_core::song::project::SessionParticipant>) -> Commit {
        let mut r = self.state.clone();
        r.session.participants = participants;
        let only: BTreeSet<Key> = [Key::new(Kind::Session, 0, 0)].into_iter().collect();
        let patch = diff(&self.state, &r, Some(&only));
        self.commit_own(HOST_TAG, 0, patch)
    }
}

// --- the "uid space": canonical form, diff and apply --------------------------------------------------------------
//
// A copy of a song whose index references hold a code of the referenced entity's uid instead of
// its index, with every clip in its arrangement and the local view neutralised. Two computers'
// copies of the same entity are then equal as values, whatever the order of their lists.
// code = tag << 24 | counter (tag 1..=126, counter < 2^24): always >= 2^24, so it never looks
// like an index.

const CODE_SHIFT: u32 = 24;
const CODE_LIMIT: i32 = 1 << CODE_SHIFT;

fn code_of(uid: u64) -> i32 {
    let tag = tag_of(uid);
    let counter = uid & COUNTER_MASK;
    if tag == 0 || tag > 126 || counter >= CODE_LIMIT as u64 {
        return -1;
    }
    ((tag << CODE_SHIFT) | counter as u32) as i32
}

fn uid_of_code(code: i32) -> u64 {
    if code < CODE_LIMIT {
        0
    } else {
        make((code >> CODE_SHIFT) as u32, (code & (CODE_LIMIT - 1)) as u64)
    }
}

fn is_code(v: i32) -> bool {
    v >= CODE_LIMIT
}

fn note_less(a: &lynx_core::song::Note, b: &lynx_core::song::Note) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let f = |x: f32, y: f32| x.partial_cmp(&y).unwrap_or(Ordering::Equal);
    a.channel
        .cmp(&b.channel)
        .then(a.start.cmp(&b.start))
        .then(a.key.cmp(&b.key))
        .then(a.length.cmp(&b.length))
        .then(f(a.velocity, b.velocity))
        .then(f(a.pan, b.pan))
        .then(f(a.fine_pitch, b.fine_pitch))
        .then(a.muted.cmp(&b.muted))
        .then(a.slide.cmp(&b.slide))
        .then(a.porta.cmp(&b.porta))
        .then(f(a.release, b.release))
        .then(f(a.mod_x, b.mod_x))
        .then(f(a.mod_y, b.mod_y))
        .then(a.colour.cmp(&b.colour))
        .then(a.group.cmp(&b.group))
        .then(f(a.chance, b.chance))
        .then(f(a.velocity_range, b.velocity_range))
        .then(a.chance_group.cmp(&b.chance_group))
        .then(a.chance_one.cmp(&b.chance_one))
        .then(a.repeat.cmp(&b.repeat))
        .then(a.ratchets.cmp(&b.ratchets))
        .then(f(a.ratchet_velocity, b.ratchet_velocity))
        .then(a.condition.cmp(&b.condition))
        .then(a.cycle.cmp(&b.cycle))
        .then(a.cycle_mask.cmp(&b.cycle_mask))
}

/// A song in uid space, with its entity indices by uid.
struct Canon {
    s: Song,
    channel: BTreeMap<u64, usize>,
    pattern: BTreeMap<u64, usize>,
    automation: BTreeMap<u64, usize>,
    arrangement: BTreeMap<u64, usize>,
    clip: BTreeMap<u64, (usize, usize)>,
}

impl Canon {
    fn index(&mut self) {
        self.channel.clear();
        self.pattern.clear();
        self.automation.clear();
        self.arrangement.clear();
        self.clip.clear();
        for i in 0..self.s.channels.size() {
            self.channel.entry(self.s.channels[i].uid).or_insert(i);
        }
        for (i, p) in self.s.patterns.iter().enumerate() {
            self.pattern.entry(p.uid).or_insert(i);
        }
        for i in 0..self.s.automations.size() {
            self.automation.entry(self.s.automations[i].uid).or_insert(i);
        }
        for (a, arr) in self.s.arrangements.iter().enumerate() {
            self.arrangement.entry(arr.uid).or_insert(a);
            for (c, clip) in arr.clips.iter().enumerate() {
                self.clip.entry(clip.uid).or_insert((a, c));
            }
        }
    }

    fn find_channel(&self, uid: u64) -> Option<&ChannelDef> {
        self.channel.get(&uid).map(|&i| &self.s.channels[i])
    }

    fn find_pattern(&self, uid: u64) -> Option<&Pattern> {
        self.pattern.get(&uid).map(|&i| &self.s.patterns[i])
    }

    fn find_automation(&self, uid: u64) -> Option<&lynx_core::song::Automation> {
        self.automation.get(&uid).map(|&i| &self.s.automations[i])
    }

    fn find_arrangement(&self, uid: u64) -> Option<&Arrangement> {
        self.arrangement.get(&uid).map(|&i| &self.s.arrangements[i])
    }

    fn find_clip(&self, uid: u64) -> Option<(&lynx_core::song::Clip, u64)> {
        let &(a, c) = self.clip.get(&uid)?;
        Some((&self.s.arrangements[a].clips[c], self.s.arrangements[a].uid))
    }
}

fn canon(song: &Song) -> Canon {
    let mut s = song.clone();
    let channel_codes: Vec<i32> = s.channels.iter().map(|c| code_of(c.uid)).collect();
    let pattern_codes: Vec<i32> = s.patterns.iter().map(|p| code_of(p.uid)).collect();
    let automation_codes: Vec<i32> = s.automations.iter().map(|a| code_of(a.uid)).collect();
    let map_idx = |table: &[i32], i: &mut i32| {
        *i = if *i >= 0 && (*i as usize) < table.len() { table[*i as usize] } else { -1 };
    };
    refs::for_each_channel_ref(&mut s, |i| map_idx(&channel_codes, i));
    refs::for_each_pattern_ref(&mut s, |i| map_idx(&pattern_codes, i));
    refs::for_each_automation_ref(&mut s, |i| map_idx(&automation_codes, i));

    // every clip in its arrangement (the current one's live in Song::playlist)
    if s.arrangements.is_empty() {
        s.arrangements.push(Arrangement::default());
    }
    let current = (s.current_arrangement.clamp(0, s.arrangements.len() as i32 - 1)) as usize;
    s.arrangements[current].clips = std::mem::take(&mut s.playlist);
    s.arrangements[current].blocks = std::mem::take(&mut s.blocks);

    // the local view and derived data
    s.current_pattern = 0;
    s.current_arrangement = -1;
    s.mode = PlayMode::Pattern;
    s.loop_start = 0;
    s.loop_end = 0;
    s.info.work_seconds = 0.0;
    s.info.created = 0.0;
    s.next_uid = 0;
    s.session.me = 0;
    for a in &mut s.arrangements {
        a.loop_start = 0;
        a.loop_end = 0;
        for c in a.clips.edit() {
            c.crossfade_in = 0;
            c.crossfade_out = 0;
        }
    }
    for t in &mut s.playlist_tracks {
        t.height = 0;
        t.collapsed = false;
    }
    for t in s.mixer.edit() {
        t.fl_input = -1;
    }
    for p in &mut s.patterns {
        p.notes.edit().sort_by(note_less);
    }
    let mut u = Canon { s, channel: BTreeMap::new(), pattern: BTreeMap::new(), automation: BTreeMap::new(), arrangement: BTreeMap::new(), clip: BTreeMap::new() };
    u.index();
    u
}

/// Back to index space. Dangling references (to an entity this copy does not have) are dropped
/// the way `Song::remove_channel` & co. drop them.
fn decode(mut u: Canon) -> Song {
    let s = &mut u.s;
    let mut channel_at: BTreeMap<i32, usize> = BTreeMap::new();
    for i in 0..s.channels.size() {
        channel_at.entry(code_of(s.channels[i].uid)).or_insert(i);
    }
    let mut pattern_at: BTreeMap<i32, usize> = BTreeMap::new();
    for (i, p) in s.patterns.iter().enumerate() {
        pattern_at.entry(code_of(p.uid)).or_insert(i);
    }
    let mut automation_at: BTreeMap<i32, usize> = BTreeMap::new();
    for i in 0..s.automations.size() {
        automation_at.entry(code_of(s.automations[i].uid)).or_insert(i);
    }
    let has = |at: &BTreeMap<i32, usize>, code: i32| is_code(code) && at.contains_key(&code);

    for p in &mut s.patterns {
        p.notes.edit().retain(|n| has(&channel_at, n.channel));
        p.channel_loops.retain(|l| has(&channel_at, l.channel));
    }
    for a in &mut s.arrangements {
        a.clips.edit().retain(|c| match c.kind {
            ClipKind::Pattern => has(&pattern_at, c.pattern),
            ClipKind::Audio => has(&channel_at, c.channel),
            ClipKind::Automation => has(&automation_at, c.automation),
        });
    }
    s.for_each_target(|t| {
        if refs::targets_channel(t) && !has(&channel_at, t.index) {
            t.kind = AutomationTargetKind::None;
        }
    });
    for t in &mut s.playlist_tracks {
        if t.channel >= 0 && !has(&channel_at, t.channel) {
            t.channel = -1;
            if t.mode == PlaylistTrackMode::Instrument {
                t.mode = PlaylistTrackMode::Unassigned;
                t.mixer_track = -1;
            }
        }
    }
    for a in s.automations.edit() {
        if a.source.channel >= 0 && !has(&channel_at, a.source.channel) {
            a.source.channel = -1;
            a.target.kind = AutomationTargetKind::None;
        }
    }
    for c in s.channels.edit() {
        c.layer.children.retain(|k| has(&channel_at, *k));
        if c.loop_starter_pattern >= 0 && !has(&pattern_at, c.loop_starter_pattern) {
            c.loop_starter_pattern = -1;
        }
    }
    s.remove_dead_midi_links();

    // the clips of arrangement 0 back into the playlist, then codes -> indices
    s.current_arrangement = 0;
    if !s.arrangements.is_empty() {
        s.playlist = std::mem::take(&mut s.arrangements[0].clips);
        s.blocks = std::mem::take(&mut s.arrangements[0].blocks);
    }
    let unmap = |at: &BTreeMap<i32, usize>, i: &mut i32| {
        if is_code(*i) {
            *i = at.get(i).map(|&x| x as i32).unwrap_or(-1);
        }
    };
    refs::for_each_channel_ref(s, |i| unmap(&channel_at, i));
    refs::for_each_pattern_ref(s, |i| unmap(&pattern_at, i));
    refs::for_each_automation_ref(s, |i| unmap(&automation_at, i));
    let count = s.patterns.len() as i32;
    s.for_each_block_list(|list| patternblocks::normalize(list, count));
    s.current_pattern = 0;
    for p in &mut s.patterns {
        p.sort_notes();
    }
    clipops::update_crossfades_song(s);
    std::mem::take(s)
}

fn same_globals(a: &Song, b: &Song) -> bool {
    a.bpm == b.bpm
        && a.beats_per_bar == b.beats_per_bar
        && a.beat_unit == b.beat_unit
        && a.swing == b.swing
        && a.channel_groups == b.channel_groups
        && a.master_pitch == b.master_pitch
        && a.info == b.info
        && a.project_id == b.project_id
        && a.performance_mode == b.performance_mode
        && a.substitutes_bypassed == b.substitutes_bypassed
        && a.clean_mixer == b.clean_mixer
        && a.auto_crossfades == b.auto_crossfades
        && a.link_tracks_to_mixer == b.link_tracks_to_mixer
        && a.comp_crossfade_ms == b.comp_crossfade_ms
        && a.play_truncated_notes == b.play_truncated_notes
        && a.mute_runs_effects == b.mute_runs_effects
        && a.slide_note_props == b.slide_note_props
        && a.export_markers == b.export_markers
        && a.pattern_clip_takeover == b.pattern_clip_takeover
        && a.muted_inserts_skip == b.muted_inserts_skip
        && a.fast_declick == b.fast_declick
        && a.pan_triangular == b.pan_triangular
        && a.fl_plugin_levels == b.fl_plugin_levels
        && a.fl_trial_saved == b.fl_trial_saved
        && a.auto_pdc == b.auto_pdc
        && a.compensate_automations == b.compensate_automations
        && a.compensate_mixer_levels == b.compensate_mixer_levels
        && a.time_signature_mode == b.time_signature_mode
        && a.scale_highlight == b.scale_highlight
        && a.data_folder == b.data_folder
        && a.pattern_blocks_on == b.pattern_blocks_on
}

fn copy_globals(from: &Song, to: &mut Song) {
    to.bpm = from.bpm;
    to.beats_per_bar = from.beats_per_bar;
    to.beat_unit = from.beat_unit;
    to.swing = from.swing;
    to.channel_groups = from.channel_groups.clone();
    to.master_pitch = from.master_pitch;
    let (work, created) = (to.info.work_seconds, to.info.created);
    to.info = from.info.clone();
    to.info.work_seconds = work;
    to.info.created = if created > 0.0 { created } else { from.info.created };
    to.project_id = from.project_id.clone();
    to.performance_mode = from.performance_mode;
    to.substitutes_bypassed = from.substitutes_bypassed;
    to.clean_mixer = from.clean_mixer;
    to.auto_crossfades = from.auto_crossfades;
    to.link_tracks_to_mixer = from.link_tracks_to_mixer;
    to.comp_crossfade_ms = from.comp_crossfade_ms;
    to.play_truncated_notes = from.play_truncated_notes;
    to.mute_runs_effects = from.mute_runs_effects;
    to.slide_note_props = from.slide_note_props;
    to.export_markers = from.export_markers;
    to.pattern_clip_takeover = from.pattern_clip_takeover;
    to.muted_inserts_skip = from.muted_inserts_skip;
    to.fast_declick = from.fast_declick;
    to.pan_triangular = from.pan_triangular;
    to.fl_plugin_levels = from.fl_plugin_levels;
    to.fl_trial_saved = from.fl_trial_saved;
    to.auto_pdc = from.auto_pdc;
    to.compensate_automations = from.compensate_automations;
    to.compensate_mixer_levels = from.compensate_mixer_levels;
    to.time_signature_mode = from.time_signature_mode;
    to.scale_highlight = from.scale_highlight;
    to.data_folder = from.data_folder.clone();
    to.pattern_blocks_on = from.pattern_blocks_on;
}

fn header_of_pattern(p: &Pattern) -> Pattern {
    let mut h = p.clone();
    h.notes.clear();
    h
}

fn header_of_arrangement(a: &Arrangement) -> Arrangement {
    let mut h = a.clone();
    h.clips.clear();
    h
}

fn same_key(a: &Canon, b: &Canon, k: Key) -> bool {
    match k.kind {
        Kind::Globals => same_globals(&a.s, &b.s),
        Kind::Session => a.s.session.participants == b.s.session.participants,
        Kind::Links => a.s.midi_links == b.s.midi_links && a.s.initial_values == b.s.initial_values,
        Kind::Order => {
            let uids = |s: &Song| -> Vec<u64> {
                let mut out: Vec<u64> = s.channels.iter().map(|c| c.uid).collect();
                out.extend(s.patterns.iter().map(|p| p.uid));
                out.extend(s.automations.iter().map(|x| x.uid));
                out.extend(s.arrangements.iter().map(|x| x.uid));
                out
            };
            // compared per list, as in the C++ (uid sequences, list by list)
            let seq = |s: &Song| {
                (
                    s.channels.iter().map(|c| c.uid).collect::<Vec<_>>(),
                    s.patterns.iter().map(|p| p.uid).collect::<Vec<_>>(),
                    s.automations.iter().map(|x| x.uid).collect::<Vec<_>>(),
                    s.arrangements.iter().map(|x| x.uid).collect::<Vec<_>>(),
                )
            };
            let _ = uids;
            seq(&a.s) == seq(&b.s)
        }
        Kind::Arrangement => match (a.find_arrangement(k.a), b.find_arrangement(k.a)) {
            (None, None) => true,
            (Some(x), Some(y)) => header_of_arrangement(x) == header_of_arrangement(y),
            _ => false,
        },
        Kind::Channel => match (a.find_channel(k.a), b.find_channel(k.a)) {
            (None, None) => true,
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        Kind::Pattern => match (a.find_pattern(k.a), b.find_pattern(k.a)) {
            (None, None) => true,
            (Some(x), Some(y)) => header_of_pattern(x) == header_of_pattern(y),
            _ => false,
        },
        Kind::Notes => {
            let code = code_of(k.b);
            let slice = |u: &Canon| -> Vec<lynx_core::song::Note> {
                u.find_pattern(k.a)
                    .map(|p| p.notes.iter().filter(|n| n.channel == code).cloned().collect())
                    .unwrap_or_default()
            };
            slice(a) == slice(b)
        }
        Kind::Automation => match (a.find_automation(k.a), b.find_automation(k.a)) {
            (None, None) => true,
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        Kind::Clip => match (a.find_clip(k.a), b.find_clip(k.a)) {
            (None, None) => true,
            (Some((x, ax)), Some((y, ay))) => ax == ay && x == y,
            _ => false,
        },
        Kind::Insert => {
            let i = k.a as usize;
            match (a.s.mixer.get(i), b.s.mixer.get(i)) {
                (None, None) => true,
                (Some(x), Some(y)) => x == y,
                _ => false,
            }
        }
        Kind::Row => {
            let i = k.a as usize;
            match (a.s.playlist_tracks.get(i), b.s.playlist_tracks.get(i)) {
                (None, None) => true,
                (Some(x), Some(y)) => x == y,
                _ => false,
            }
        }
    }
}

fn present(u: &Canon, k: Key) -> bool {
    match k.kind {
        Kind::Globals | Kind::Session | Kind::Links | Kind::Order => true,
        Kind::Arrangement => u.find_arrangement(k.a).is_some(),
        Kind::Channel => u.find_channel(k.a).is_some(),
        Kind::Pattern => u.find_pattern(k.a).is_some(),
        Kind::Notes => {
            let code = code_of(k.b);
            u.find_pattern(k.a).is_some_and(|p| p.notes.iter().any(|n| n.channel == code))
        }
        Kind::Automation => u.find_automation(k.a).is_some(),
        Kind::Clip => u.find_clip(k.a).is_some(),
        Kind::Insert => (k.a as usize) < u.s.mixer.size(),
        Kind::Row => (k.a as usize) < u.s.playlist_tracks.len(),
    }
}

fn keys_of_canon(u: &Canon) -> BTreeSet<Key> {
    let s = &u.s;
    let mut keys: BTreeSet<Key> = [Key::new(Kind::Globals, 0, 0), Key::new(Kind::Session, 0, 0), Key::new(Kind::Links, 0, 0), Key::new(Kind::Order, 0, 0)].into_iter().collect();
    for a in &s.arrangements {
        keys.insert(Key::new(Kind::Arrangement, a.uid, 0));
        for c in a.clips.iter() {
            keys.insert(Key::new(Kind::Clip, c.uid, 0));
        }
    }
    for c in s.channels.iter() {
        keys.insert(Key::new(Kind::Channel, c.uid, 0));
    }
    for p in &s.patterns {
        keys.insert(Key::new(Kind::Pattern, p.uid, 0));
        let mut last = -2;
        for n in p.notes.iter() {
            if n.channel != last {
                last = n.channel;
                if is_code(n.channel) {
                    keys.insert(Key::new(Kind::Notes, p.uid, uid_of_code(n.channel)));
                }
            }
        }
    }
    for a in s.automations.iter() {
        keys.insert(Key::new(Kind::Automation, a.uid, 0));
    }
    for i in 0..s.mixer.size() {
        keys.insert(Key::new(Kind::Insert, i as u64, 0));
    }
    for i in 0..s.playlist_tracks.len() {
        keys.insert(Key::new(Kind::Row, i as u64, 0));
    }
    keys
}

/// Every key present in the song.
pub fn keys_of(song: &Song) -> BTreeSet<Key> {
    keys_of_canon(&canon(song))
}

/// Whether the entity `key` is the same in both songs (absent in both = same).
pub fn same(a: &Song, b: &Song, key: Key) -> bool {
    same_key(&canon(a), &canon(b), key)
}

/// Whether two songs hold the same entities (the local view aside).
pub fn same_song(a: &Song, b: &Song) -> bool {
    diff(a, b, None).empty()
}

/// The patch that turns `from` into `to` (with `only`, restricted to those keys).
pub fn diff(from: &Song, to: &Song, only: Option<&BTreeSet<Key>>) -> Patch {
    let ua = canon(from);
    let mut ub = canon(to);
    let keys: BTreeSet<Key> = match only {
        Some(only) => only.clone(),
        None => keys_of_canon(&ua).union(&keys_of_canon(&ub)).copied().collect(),
    };
    let mut patch = Patch::default();
    let mut changed: BTreeSet<Key> = BTreeSet::new();
    for k in &keys {
        if !same_key(&ua, &ub, *k) {
            if present(&ub, *k) {
                patch.changed.push(*k);
                changed.insert(*k);
            } else {
                patch.removed.push(*k);
            }
        }
    }
    if patch.empty() {
        return patch;
    }

    // the carrier: `to` with only the changed entities (and id-only stubs of what they refer to)
    let is_changed = |kind: Kind, a: u64, b: u64| changed.contains(&Key::new(kind, a, b));
    let order_changed = is_changed(Kind::Order, 0, 0);
    let mut keep_channel: BTreeSet<u64> = BTreeSet::new();
    let mut keep_pattern: BTreeSet<u64> = BTreeSet::new();
    let mut keep_automation: BTreeSet<u64> = BTreeSet::new();
    let c = &mut ub.s;
    for ch in c.channels.edit() {
        if is_changed(Kind::Channel, ch.uid, 0) {
            keep_channel.insert(ch.uid);
        } else {
            let mut stub = ChannelDef::default();
            stub.uid = ch.uid;
            *ch = stub;
        }
    }
    for p in &mut c.patterns {
        let header = is_changed(Kind::Pattern, p.uid, 0);
        if header {
            keep_pattern.insert(p.uid);
        }
        let notes: Vec<_> = p.notes.iter().filter(|n| is_changed(Kind::Notes, p.uid, uid_of_code(n.channel))).cloned().collect();
        if !notes.is_empty() {
            keep_pattern.insert(p.uid);
        }
        if !header {
            let mut stub = Pattern::default();
            stub.uid = p.uid;
            *p = stub;
        }
        p.notes = notes.into();
    }
    for a in c.automations.edit() {
        if is_changed(Kind::Automation, a.uid, 0) {
            keep_automation.insert(a.uid);
        } else {
            let mut stub = lynx_core::song::Automation::default();
            stub.uid = a.uid;
            *a = stub;
        }
    }
    for a in &mut c.arrangements {
        let clips: Vec<_> = a.clips.iter().filter(|k| is_changed(Kind::Clip, k.uid, 0)).cloned().collect();
        a.clips = clips.into();
        if !is_changed(Kind::Arrangement, a.uid, 0) {
            let mut stub = Arrangement::default();
            stub.uid = a.uid;
            stub.clips = std::mem::take(&mut a.clips);
            *a = stub;
        }
    }
    for i in 0..c.mixer.size() {
        if !is_changed(Kind::Insert, i as u64, 0) {
            c.mixer[i] = MixerTrack::default();
        }
    }
    for i in 0..c.playlist_tracks.len() {
        if !is_changed(Kind::Row, i as u64, 0) {
            c.playlist_tracks[i] = Default::default();
        }
    }
    if !is_changed(Kind::Session, 0, 0) {
        c.session.participants.clear();
    }
    if !is_changed(Kind::Links, 0, 0) {
        c.midi_links.clear();
        c.initial_values.clear();
    }

    // what the kept content refers to keeps its stub; the other stubs go (all stay when the order changed)
    if !order_changed {
        refs::for_each_channel_ref(c, |i| {
            if is_code(*i) {
                keep_channel.insert(uid_of_code(*i));
            }
        });
        refs::for_each_pattern_ref(c, |i| {
            if is_code(*i) {
                keep_pattern.insert(uid_of_code(*i));
            }
        });
        refs::for_each_automation_ref(c, |i| {
            if is_code(*i) {
                keep_automation.insert(uid_of_code(*i));
            }
        });
        c.channels.edit().retain(|e| keep_channel.contains(&e.uid));
        c.patterns.retain(|e| keep_pattern.contains(&e.uid));
        c.automations.edit().retain(|e| keep_automation.contains(&e.uid));
        // arrangements: those with a changed header or changed clips (at least one stays: a song always has one)
        let mut kept: Vec<Arrangement> = Vec::new();
        let front = c.arrangements.first().cloned();
        for a in std::mem::take(&mut c.arrangements) {
            if is_changed(Kind::Arrangement, a.uid, 0) || !a.clips.is_empty() {
                kept.push(a);
            }
        }
        if kept.is_empty() {
            kept.push(front.unwrap_or_default());
        }
        c.arrangements = kept;
    }
    patch.carrier = decode(ub);
    patch
}

fn kind_rank(k: Kind) -> i32 {
    // creations first (what the others refer to), the order last
    match k {
        Kind::Arrangement => 0,
        Kind::Channel => 1,
        Kind::Pattern => 2,
        Kind::Automation => 3,
        Kind::Order => 9,
        _ => 5,
    }
}

/// The instance tags (runtime identity: the running plugin / voices) and this computer's plugin
/// ids stay with the entity when another computer's copy of it is put in place.
fn keep_local_identity_channel(incoming: &mut ChannelDef, old: &ChannelDef) {
    incoming.instance = old.instance.clone();
    if incoming.plugin.id != old.plugin.id && !old.plugin.id.is_empty() && incoming.plugin.name == old.plugin.name {
        incoming.plugin.id = old.plugin.id.clone();
    }
}

fn keep_local_identity_mixer(incoming: &mut MixerTrack, old: &MixerTrack) {
    let n = incoming.effects.size().min(old.effects.size());
    for i in 0..n {
        let (e, o) = (&mut incoming.effects[i], &old.effects[i]);
        e.instance = o.instance.clone();
        if e.plugin.id != o.plugin.id && !o.plugin.id.is_empty() && e.plugin.name == o.plugin.name {
            e.plugin.id = o.plugin.id.clone();
        }
    }
}

fn reorder_by<T>(list: &mut Vec<T>, order: &[u64], uid: impl Fn(&T) -> u64) {
    let rank: BTreeMap<u64, usize> = order.iter().enumerate().map(|(i, u)| (*u, i)).collect();
    let missing = order.len();
    list.sort_by(|a, b| rank.get(&uid(a)).copied().unwrap_or(missing).cmp(&rank.get(&uid(b)).copied().unwrap_or(missing)));
}

/// Applies `patch` (only the keys `filter` accepts) to `target`, keeping its local view.
pub fn apply_patch(target: &mut Song, patch: &Patch, filter: &dyn Fn(Key) -> bool) {
    let mut changed: Vec<Key> = patch.changed.iter().copied().filter(|k| filter(*k)).collect();
    let removed: Vec<Key> = patch.removed.iter().copied().filter(|k| filter(*k)).collect();
    if changed.is_empty() && removed.is_empty() {
        return;
    }
    let view = target.clone();
    let mut t = target.clone();

    // deletions of channels, patterns, automations, arrangements: the Song functions, so the
    // ripples are a local edit's
    {
        let mut channels: Vec<i32> = Vec::new();
        let mut patterns: Vec<i32> = Vec::new();
        let mut automations: Vec<i32> = Vec::new();
        let mut arrangements: Vec<i32> = Vec::new();
        let idx_of = |uid: u64, list: &[u64]| list.iter().position(|u| *u == uid).map(|i| i as i32);
        let channel_uids: Vec<u64> = t.channels.iter().map(|c| c.uid).collect();
        let pattern_uids: Vec<u64> = t.patterns.iter().map(|p| p.uid).collect();
        let automation_uids: Vec<u64> = t.automations.iter().map(|a| a.uid).collect();
        let arrangement_uids: Vec<u64> = t.arrangements.iter().map(|a| a.uid).collect();
        for k in &removed {
            match k.kind {
                Kind::Channel => {
                    if let Some(i) = idx_of(k.a, &channel_uids) { channels.push(i); }
                }
                Kind::Pattern => {
                    if let Some(i) = idx_of(k.a, &pattern_uids) { patterns.push(i); }
                }
                Kind::Automation => {
                    if let Some(i) = idx_of(k.a, &automation_uids) { automations.push(i); }
                }
                Kind::Arrangement => {
                    if let Some(i) = idx_of(k.a, &arrangement_uids) { arrangements.push(i); }
                }
                _ => {}
            }
        }
        let descending = |v: &mut Vec<i32>| v.sort_by(|a, b| b.cmp(a));
        descending(&mut channels);
        descending(&mut patterns);
        descending(&mut automations);
        descending(&mut arrangements);
        for i in channels { t.remove_channel(i); }
        for i in patterns { t.remove_pattern(i); }
        for i in automations { t.remove_automation(i); }
        for i in arrangements { t.remove_arrangement(i); }
    }

    let mut ut = canon(&t);
    let up = canon(&patch.carrier);
    changed.sort_by_key(|k| kind_rank(k.kind));
    for k in &changed {
        match k.kind {
            Kind::Globals => copy_globals(&up.s, &mut ut.s),
            Kind::Session => ut.s.session.participants = up.s.session.participants.clone(),
            Kind::Links => {
                ut.s.midi_links = up.s.midi_links.clone();
                ut.s.initial_values = up.s.initial_values.clone();
            }
            Kind::Order => {
                let order: Vec<u64> = up.s.channels.iter().map(|c| c.uid).collect();
                reorder_by(ut.s.channels.edit(), &order, |c: &ChannelDef| c.uid);
                let order: Vec<u64> = up.s.patterns.iter().map(|p| p.uid).collect();
                reorder_by(&mut ut.s.patterns, &order, |p: &Pattern| p.uid);
                let order: Vec<u64> = up.s.automations.iter().map(|a| a.uid).collect();
                reorder_by(ut.s.automations.edit(), &order, |a| a.uid);
                let order: Vec<u64> = up.s.arrangements.iter().map(|a| a.uid).collect();
                reorder_by(&mut ut.s.arrangements, &order, |a: &Arrangement| a.uid);
            }
            Kind::Arrangement => {
                let Some(src) = up.find_arrangement(k.a) else { continue };
                let header = header_of_arrangement(src);
                match ut.arrangement.get(&k.a).copied() {
                    Some(at) => {
                        let clips = std::mem::take(&mut ut.s.arrangements[at].clips);
                        ut.s.arrangements[at] = header;
                        ut.s.arrangements[at].clips = clips;
                    }
                    None => {
                        ut.s.arrangements.push(header);
                        let at = ut.s.arrangements.len() - 1;
                        ut.arrangement.insert(k.a, at);
                    }
                }
            }
            Kind::Channel => {
                let Some(src) = up.find_channel(k.a) else { continue };
                match ut.channel.get(&k.a).copied() {
                    Some(at) => {
                        let mut incoming = src.clone();
                        let old = ut.s.channels[at].clone();
                        keep_local_identity_channel(&mut incoming, &old);
                        ut.s.channels[at] = incoming;
                    }
                    None => {
                        ut.s.channels.push(src.clone());
                        let at = ut.s.channels.size() - 1;
                        ut.channel.insert(k.a, at);
                    }
                }
            }
            Kind::Pattern => {
                let Some(src) = up.find_pattern(k.a) else { continue };
                let header = header_of_pattern(src);
                match ut.pattern.get(&k.a).copied() {
                    Some(at) => {
                        let notes = std::mem::take(&mut ut.s.patterns[at].notes);
                        ut.s.patterns[at] = header;
                        ut.s.patterns[at].notes = notes;
                    }
                    None => {
                        ut.s.patterns.push(header);
                        let at = ut.s.patterns.len() - 1;
                        ut.pattern.insert(k.a, at);
                    }
                }
            }
            Kind::Automation => {
                let Some(src) = up.find_automation(k.a) else { continue };
                match ut.automation.get(&k.a).copied() {
                    Some(at) => ut.s.automations[at] = src.clone(),
                    None => {
                        ut.s.automations.push(src.clone());
                        let at = ut.s.automations.size() - 1;
                        ut.automation.insert(k.a, at);
                    }
                }
            }
            Kind::Notes => {
                let (Some(src), Some(&at)) = (up.find_pattern(k.a), ut.pattern.get(&k.a)) else { continue };
                let code = code_of(k.b);
                let fresh: Vec<_> = src.notes.iter().filter(|n| n.channel == code).cloned().collect();
                let notes = ut.s.patterns[at].notes.edit();
                notes.retain(|n| n.channel != code);
                notes.extend(fresh);
            }
            Kind::Clip => {} // (below, all together)
            Kind::Insert => {
                let i = k.a as usize;
                if i >= up.s.mixer.size() {
                    continue;
                }
                if i >= ut.s.mixer.size() {
                    ut.s.mixer.resize(i + 1, MixerTrack::default());
                }
                let mut incoming = up.s.mixer[i].clone();
                let old = ut.s.mixer[i].clone();
                keep_local_identity_mixer(&mut incoming, &old);
                ut.s.mixer[i] = incoming;
            }
            Kind::Row => {
                let i = k.a as usize;
                if i >= up.s.playlist_tracks.len() {
                    continue;
                }
                if i >= ut.s.playlist_tracks.len() {
                    ut.s.playlist_tracks.resize(i + 1, Default::default());
                }
                ut.s.playlist_tracks[i] = up.s.playlist_tracks[i].clone();
            }
        }
    }
    // the clips: the changed and removed ones leave their arrangement in one pass, the changed
    // ones come back in theirs
    {
        let mut moving: BTreeSet<u64> = BTreeSet::new();
        for k in changed.iter().chain(&removed) {
            if k.kind == Kind::Clip {
                moving.insert(k.a);
            }
        }
        if !moving.is_empty() {
            for a in &mut ut.s.arrangements {
                a.clips.edit().retain(|c| !moving.contains(&c.uid));
            }
            for k in &changed {
                if k.kind != Kind::Clip {
                    continue;
                }
                if let Some((clip, arrangement_uid)) = up.find_clip(k.a) {
                    let clip = clip.clone();
                    if let Some(&at) = ut.arrangement.get(&arrangement_uid) {
                        ut.s.arrangements[at].clips.edit().push(clip);
                    }
                }
            }
        }
    }
    // the other deletions (slices, positional slots: a trailing one shrinks the list, one in the middle resets)
    let mut inserts: Vec<usize> = Vec::new();
    let mut rows: Vec<usize> = Vec::new();
    for k in &removed {
        match k.kind {
            Kind::Notes => {
                if let Some(&at) = ut.pattern.get(&k.a) {
                    let code = code_of(k.b);
                    ut.s.patterns[at].notes.edit().retain(|n| n.channel != code);
                }
            }
            Kind::Insert => inserts.push(k.a as usize),
            Kind::Row => rows.push(k.a as usize),
            _ => {}
        }
    }
    inserts.sort_by(|a, b| b.cmp(a));
    for i in inserts {
        if i + 1 == ut.s.mixer.size() {
            ut.s.mixer.pop();
        } else if i < ut.s.mixer.size() {
            ut.s.mixer[i] = MixerTrack::default();
        }
    }
    rows.sort_by(|a, b| b.cmp(a));
    for i in rows {
        if i + 1 == ut.s.playlist_tracks.len() {
            ut.s.playlist_tracks.pop();
        } else if i < ut.s.playlist_tracks.len() {
            ut.s.playlist_tracks[i] = Default::default();
        }
    }

    let mut result = decode(ut);
    copy_local_view(&view, &mut result);
    *target = result;
}

/// Applies the whole patch.
pub fn apply(target: &mut Song, patch: &Patch) {
    apply_patch(target, patch, &|_| true);
}

/// A `PatchApplier` over `apply_patch` (the form the host commits through).
pub struct SongPatchApplier;

impl PatchApplier for SongPatchApplier {
    fn apply(&self, song: &mut Song, patch: &Patch) {
        apply_patch(song, patch, &|_| true);
    }
}

/// The song's local view, copied from `from` onto `to` (what `apply_patch` keeps).
pub fn copy_local_view(from: &Song, to: &mut Song) {
    copy_kept_local(from, to);
    if !from.arrangements.is_empty() && !to.arrangements.is_empty() {
        let cur = from.current_arrangement.clamp(0, from.arrangements.len() as i32 - 1) as usize;
        let uid = from.arrangements[cur].uid;
        if let Some(i) = to.arrangements.iter().position(|a| a.uid == uid) {
            to.select_arrangement(i as i32);
        }
    }
    to.loop_start = from.loop_start;
    to.loop_end = from.loop_end;
    for i in 0..to.arrangements.len().min(from.arrangements.len()) {
        if to.arrangements[i].uid == from.arrangements[i].uid {
            to.arrangements[i].loop_start = from.arrangements[i].loop_start;
            to.arrangements[i].loop_end = from.arrangements[i].loop_end;
        }
    }
    to.current_pattern = 0;
    if from.current_pattern >= 0 && (from.current_pattern as usize) < from.patterns.len() {
        let uid = from.patterns[from.current_pattern as usize].uid;
        if let Some(i) = to.patterns.iter().position(|p| p.uid == uid) {
            to.current_pattern = i as i32;
        }
    }
    to.mode = from.mode;
    for i in 0..to.playlist_tracks.len().min(from.playlist_tracks.len()) {
        to.playlist_tracks[i].height = from.playlist_tracks[i].height;
        to.playlist_tracks[i].collapsed = from.playlist_tracks[i].collapsed;
    }
    for i in 0..to.mixer.size().min(from.mixer.size()) {
        to.mixer[i].fl_input = from.mixer[i].fl_input;
    }
    to.info.work_seconds = from.info.work_seconds;
    to.info.created = from.info.created;
    to.next_uid = to.next_uid.max(from.next_uid);
    to.session.me = from.session.me;
}

/// The kept-local things (not shared yet: each copy keeps its own), copied from `from` to `to`.
pub fn copy_kept_local(from: &Song, to: &mut Song) {
    to.vcas = from.vcas.clone();
    to.main_volume = from.main_volume;
    to.modulators = from.modulators.clone();
    to.clip_grid = from.clip_grid.clone();
    to.grooves = from.grooves.clone();
    to.mix_snapshots = from.mix_snapshots.clone();
    to.mix_snapshot_current = from.mix_snapshot_current;
    to.mix_snapshot_previous = from.mix_snapshot_previous;
    to.master_look = from.master_look.clone();
}

/// The kept-local things that differ between `a` and `b`.
pub fn kept_local_changes(a: &Song, b: &Song) -> Vec<KeptLocal> {
    let mut out = Vec::new();
    if a.vcas != b.vcas { out.push(KeptLocal::Vcas); }
    if a.main_volume != b.main_volume { out.push(KeptLocal::MainVolume); }
    if a.modulators != b.modulators { out.push(KeptLocal::Modulators); }
    if a.clip_grid != b.clip_grid { out.push(KeptLocal::ClipGrid); }
    if a.grooves != b.grooves { out.push(KeptLocal::Grooves); }
    if a.mix_snapshots != b.mix_snapshots || a.mix_snapshot_current != b.mix_snapshot_current || a.mix_snapshot_previous != b.mix_snapshot_previous {
        out.push(KeptLocal::MixSnapshots);
    }
    if a.master_look != b.master_look { out.push(KeptLocal::MasterLook); }
    out
}

/// For the hint bar: "Pattern 3", "Insert 12", "Kick". `translate` maps each English template
/// (None: English).
pub fn describe(key: Key, song: &Song, translate: Option<&dyn Fn(&str) -> String>) -> String {
    let t = |english: &str| -> String { translate.map(|f| f(english)).unwrap_or_else(|| english.to_string()) };
    let fill = |text: String, args: &[String]| -> String {
        let mut out = text;
        for (n, arg) in args.iter().enumerate() {
            out = out.replace(&format!("{{{n}}}"), arg);
        }
        out
    };
    let pattern_name = |uid: u64| -> String {
        for (i, p) in song.patterns.iter().enumerate() {
            if p.uid == uid {
                return if p.name.is_empty() { fill(t("Pattern {0}"), &[format!("{}", i + 1)]) } else { p.name.clone() };
            }
        }
        t("a pattern")
    };
    let channel_name = |uid: u64| -> String {
        for (i, c) in song.channels.iter().enumerate() {
            if c.uid == uid {
                return if c.name.is_empty() { fill(t("Channel {0}"), &[format!("{}", i + 1)]) } else { c.name.clone() };
            }
        }
        t("a channel")
    };
    match key.kind {
        Kind::Globals => t("Tempo & project settings"),
        Kind::Session => t("Participants"),
        Kind::Links => t("MIDI links"),
        Kind::Order => t("Item order"),
        Kind::Arrangement => t("Arrangement"),
        Kind::Channel => channel_name(key.a),
        Kind::Pattern => pattern_name(key.a),
        Kind::Notes => fill(t("{0} in {1}"), &[channel_name(key.b), pattern_name(key.a)]),
        Kind::Automation => t("Automation"),
        Kind::Clip => t("Playlist clip"),
        Kind::Insert => {
            if key.a == 0 {
                t("Master")
            } else {
                fill(t("Insert {0}"), &[format!("{}", key.a)])
            }
        }
        Kind::Row => fill(t("Track {0}"), &[format!("{}", key.a + 1)]),
    }
}

// --- every peer's replica -------------------------------------------------------------------------------------------

/// One peer's replica: confirmed state C (host revision r) + its own unconfirmed edits = the
/// working song W (the engine's).
pub struct Replica {
    state: Song,
    applied: Song,
    last_sent: Song,
    rev: u64,
    applied_rev: u64,
    tag: u32,
    seq: u32,
    codec: Option<Codec>,
    inflight: BTreeMap<u32, Patch>,
    inflight_base: BTreeMap<u32, u64>,
    resend_base: Option<u64>,
    acks: Vec<(u32, Commit)>,
    /// The host epoch the confirmed state belongs to (`Authority::epoch`).
    pub epoch: u64,
}

/// What a commit did to the working song.
#[derive(Clone, Debug, Default)]
pub struct ReplicaUpdate {
    /// The new working song, when it changed.
    pub working: Option<Song>,
    /// Own edits the host did not accept (they were undone here).
    pub rejected: Vec<Key>,
    pub reason: String,
    /// A revision is missing: ask for a fresh snapshot.
    pub gap: bool,
}

impl Replica {
    /// `snapshot` at host revision `rev`; `me` = this participant's tag.
    pub fn new(snapshot: Song, rev: u64, me: u32) -> Self {
        Self::with_codec(snapshot, rev, me, None)
    }

    pub fn with_codec(mut snapshot: Song, rev: u64, me: u32, codec: Option<Codec>) -> Self {
        snapshot.session.me = me;
        Self {
            applied: snapshot.clone(),
            last_sent: snapshot.clone(),
            state: snapshot,
            rev,
            applied_rev: rev,
            tag: me,
            seq: 0,
            codec,
            inflight: BTreeMap::new(),
            inflight_base: BTreeMap::new(),
            resend_base: None,
            acks: Vec::new(),
            epoch: 0,
        }
    }

    pub fn me(&self) -> u32 {
        self.tag
    }

    pub fn revision(&self) -> u64 {
        self.rev
    }

    pub fn confirmed(&self) -> &Song {
        &self.state
    }

    pub fn pending(&self) -> usize {
        self.inflight.len()
    }

    /// Commits received but not yet put into the working song (while this peer records).
    pub fn waiting(&self) -> usize {
        self.rev.saturating_sub(self.applied_rev) as usize
    }

    /// The confirmed state the working song was last rebased on (a restarted guest's journal).
    pub fn base(&self) -> &Song {
        &self.applied
    }

    pub fn base_revision(&self) -> u64 {
        self.applied_rev
    }

    pub fn sequence(&self) -> u32 {
        self.seq
    }

    /// The local edits not sent yet, as a proposal (`None` when nothing changed since the last one).
    pub fn poll(&mut self, working: &Song) -> Option<Proposal> {
        let d = diff(&self.last_sent, working, None);
        if d.empty() {
            return None;
        }
        self.seq += 1;
        let base_rev = match self.resend_base {
            Some(b) => b.min(self.applied_rev),
            None => self.applied_rev,
        };
        self.resend_base = None;
        let proposal = Proposal { seq: self.seq, base_rev, patch: d };
        self.inflight.insert(proposal.seq, proposal.patch.clone());
        self.inflight_base.insert(proposal.seq, proposal.base_rev);
        self.last_sent = working.clone();
        let _ = &self.codec;
        Some(proposal)
    }

    /// Reconnect: the edits sent but never confirmed (lost with the connection) are proposed
    /// again at the next poll, with the oldest base they had.
    pub fn resend(&mut self) {
        if self.inflight.is_empty() {
            return;
        }
        let mut base = self.applied_rev;
        for b in self.inflight_base.values() {
            base = base.min(*b);
        }
        self.inflight.clear();
        self.inflight_base.clear();
        self.last_sent = self.applied.clone();
        self.resend_base = Some(base);
    }

    /// A guest's own restart: `first_seq` above every seq the earlier run used, so an answer to
    /// one of its proposals is never taken for an answer to a new one. Everything the working
    /// song has on top of the base goes out again.
    pub fn restored(&mut self, first_seq: u32) {
        self.seq = self.seq.max(first_seq);
        self.inflight.clear();
        self.inflight_base.clear();
        self.acks.clear();
        self.last_sent = self.applied.clone();
        self.resend_base = Some(self.applied_rev);
    }

    /// Reconnect with a fresh snapshot (`host_lost`: the host restarted behind this peer).
    pub fn resume(&mut self, mut snapshot: Song, rev: u64, working: &Song) -> Song {
        let host_lost = rev < self.rev;
        self.resume_with(&mut snapshot, rev, working, host_lost)
    }

    pub fn resume_with(&mut self, snapshot: &mut Song, rev: u64, working: &Song, host_lost: bool) -> Song {
        snapshot.session.me = self.tag;
        let mut base = self.applied_rev;
        for b in self.inflight_base.values() {
            base = base.min(*b);
        }
        let mut mine: BTreeSet<Key> = diff(&self.applied, working, None).keys().into_iter().collect();
        if host_lost {
            for k in diff(snapshot, &self.applied, None).keys() {
                if owner_of(k, &self.applied) == self.tag && self.tag != HOST_TAG {
                    mine.insert(k);
                }
            }
        }
        mine.retain(|k| k.kind != Kind::Session && (k.kind != Kind::Order || self.tag == HOST_TAG));
        let own = diff(snapshot, working, Some(&mine));
        let mut x = snapshot.clone();
        copy_local_view(working, &mut x);
        apply_patch(&mut x, &own, &|_| true);
        self.state = snapshot.clone();
        self.applied = snapshot.clone();
        self.last_sent = snapshot.clone();
        copy_local_view(working, &mut self.last_sent);
        self.rev = rev;
        self.applied_rev = rev;
        self.inflight.clear();
        self.inflight_base.clear();
        self.acks.clear();
        self.resend_base = Some(if host_lost { rev } else { base.min(rev) });
        x
    }

    /// A commit from the host. With `hold` (recording / playing a take), the working song is
    /// left as it is until `release` (the confirmed state still moves on).
    pub fn on_commit(&mut self, commit: &Commit, working: &Song, hold: bool) -> ReplicaUpdate {
        let mut u = ReplicaUpdate::default();
        if !commit.patch.empty() {
            if commit.rev != self.rev + 1 {
                u.gap = commit.rev > self.rev + 1;
                return u; // (an old one: already applied)
            }
            let mut state = self.state.clone();
            apply_patch(&mut state, &commit.patch, &|_| true);
            self.state = state;
            self.rev = commit.rev;
        }
        if commit.origin == self.tag && commit.seq != 0 {
            self.acks.push((commit.seq, commit.clone()));
        }
        if hold {
            return u;
        }
        self.rebase(working)
    }

    /// Puts the commits held back so far into the working song.
    pub fn release(&mut self, working: &Song) -> ReplicaUpdate {
        self.rebase(working)
    }

    fn rebase(&mut self, working: &Song) -> ReplicaUpdate {
        let mut u = ReplicaUpdate::default();
        // own proposals the host answered: where the working song still holds what was sent, the
        // confirmed value replaces it (the host's rounding, or the old value of a rejected entity)
        let mut adopt_w: BTreeSet<Key> = BTreeSet::new();
        let mut adopt_sent: BTreeSet<Key> = BTreeSet::new();
        if !self.acks.is_empty() {
            let uw = canon(working);
            let us = canon(&self.last_sent);
            for (s, c) in &self.acks {
                let Some(sent) = self.inflight.get(s) else { continue };
                let uc = canon(&sent.carrier);
                for k in sent.keys() {
                    if same_key(&uw, &uc, k) {
                        adopt_w.insert(k);
                    }
                    if same_key(&us, &uc, k) {
                        adopt_sent.insert(k);
                    }
                }
                for k in &c.rejected {
                    if adopt_w.contains(k) {
                        u.rejected.push(*k);
                    }
                }
                if !c.rejected.is_empty() {
                    u.reason = c.reason.clone();
                }
            }
        }
        let tag = self.tag;
        let move_song = |w: &Song, adopt: &BTreeSet<Key>| -> Song {
            let mut x = self.state.clone();
            copy_local_view(w, &mut x);
            let d = diff(&self.applied, w, None);
            // (the order of the lists is the host's: a guest's new things go at the end)
            apply_patch(&mut x, &d, &|k| !adopt.contains(&k) && (k.kind != Kind::Order || tag == HOST_TAG));
            x
        };
        let new_working = move_song(working, &adopt_w);
        let new_sent = move_song(&self.last_sent.clone(), &adopt_sent);
        for (s, _) in &self.acks {
            self.inflight.remove(s);
            self.inflight_base.remove(s);
        }
        self.acks.clear();
        self.last_sent = new_sent;
        self.applied = self.state.clone();
        self.applied_rev = self.rev;
        if !diff(working, &new_working, None).empty() {
            u.working = Some(new_working);
        }
        u
    }
}

// --- undo per user ----------------------------------------------------------------------------------------------------

/// Undo one local step: each entity the step changed (between `before` and `after`) goes back to
/// its `before` state when it still is as the step left it; entities someone else changed since
/// are kept and reported in `skipped`. Redo is the same call with before and after swapped.
pub fn selective_revert(current: &Song, before: &Song, after: &Song) -> (Song, Vec<Key>) {
    let back = diff(after, before, None);
    let uc = canon(current);
    let ua = canon(after);
    let mut allowed: BTreeSet<Key> = BTreeSet::new();
    let mut skipped = Vec::new();
    for k in back.keys() {
        if same_key(&uc, &ua, k) {
            allowed.insert(k);
        } else {
            skipped.push(k);
        }
    }
    let mut x = current.clone();
    apply_patch(&mut x, &back, &|k| allowed.contains(&k));
    (x, skipped)
}

// --- media limits -----------------------------------------------------------------------------------------------------

/// What one guest may send into a session before the host is asked.
pub const GUEST_MEDIA_BYTES: i64 = 1 << 30;
/// What one session may move through the relay in all.
pub const SESSION_MEDIA_BYTES: i64 = 8 << 30;

/// The host's count of the session's media (kept in its journal).
#[derive(Clone, Debug)]
pub struct MediaBudget {
    pub guest_limit: i64,
    pub session_limit: i64,
    /// Media bytes the host sent and received so far.
    pub session: i64,
    /// By guest: what the host received from them.
    pub used: BTreeMap<u32, i64>,
    /// By guest: their own limit, once the host raised it.
    pub raised: BTreeMap<u32, i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaVerdict {
    Ok,
    /// That guest has sent its share: the host is asked whether to raise it.
    GuestLimit,
    /// The session as a whole is at its limit.
    SessionLimit,
}

impl Default for MediaBudget {
    fn default() -> Self {
        Self { guest_limit: GUEST_MEDIA_BYTES, session_limit: SESSION_MEDIA_BYTES, session: 0, used: BTreeMap::new(), raised: BTreeMap::new() }
    }
}

impl MediaBudget {
    pub fn limit_of(&self, tag: u32) -> i64 {
        match self.raised.get(&tag) {
            Some(r) => self.guest_limit.max(*r),
            None => self.guest_limit,
        }
    }

    pub fn used_by(&self, tag: u32) -> i64 {
        self.used.get(&tag).copied().unwrap_or(0)
    }

    /// A file of `bytes` that guest `tag` starts sending to the host.
    pub fn admit(&self, tag: u32, bytes: i64) -> MediaVerdict {
        let bytes = bytes.max(0);
        if self.session + bytes > self.session_limit {
            return MediaVerdict::SessionLimit;
        }
        if tag > HOST_TAG && self.used_by(tag) + bytes > self.limit_of(tag) {
            return MediaVerdict::GuestLimit;
        }
        MediaVerdict::Ok
    }

    /// A file of `bytes` the host is about to send (or pass on) to a guest.
    pub fn admit_out(&self, bytes: i64) -> MediaVerdict {
        if self.session + bytes.max(0) > self.session_limit {
            MediaVerdict::SessionLimit
        } else {
            MediaVerdict::Ok
        }
    }

    pub fn received(&mut self, tag: u32, bytes: i64) {
        let bytes = bytes.max(0);
        self.session += bytes;
        if tag > HOST_TAG {
            *self.used.entry(tag).or_insert(0) += bytes;
        }
    }

    pub fn sent(&mut self, bytes: i64) {
        self.session += bytes.max(0);
    }

    /// The host said yes: that guest's limit doubles until `bytes` more fit (never above the session's).
    pub fn raise(&mut self, tag: u32, bytes: i64) {
        let mut limit = self.limit_of(tag);
        let need = self.used_by(tag) + bytes.max(0);
        while limit < need && limit < self.session_limit {
            limit *= 2;
        }
        if limit == self.limit_of(tag) && limit < self.session_limit {
            limit *= 2;
        }
        let capped = limit.min(self.session_limit);
        self.raised.insert(tag, capped);
    }
}

/// "1.5 GB", "320 MB" (for the messages; binary units, the way file managers on Windows show them).
pub fn media_size(bytes: i64) -> String {
    let mb = bytes.max(0) as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        let gb = mb / 1024.0;
        if gb == gb.floor() {
            format!("{:.0} GB", gb)
        } else {
            format!("{gb:.1} GB")
        }
    } else {
        format!("{} MB", (mb.max(1.0)).round() as i64)
    }
}

// --- session chat -------------------------------------------------------------------------------------------------------

pub const CHAT_MAX_BYTES: usize = 600;
pub const CHAT_KEEP: usize = 300;

/// The text as it is sent / shown: control characters out (a line break stays), spaces
/// trimmed, at most `CHAT_MAX_BYTES` (never cutting a UTF-8 sequence); empty = nothing to send.
pub fn clean_chat(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(CHAT_MAX_BYTES));
    for c in text.chars() {
        if c == '\r' || c == '\u{7f}' {
            continue;
        } else if (c as u32) < 0x20 && c != '\n' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    let trimmed = out.trim_matches(|c| c == ' ' || c == '\n' || c == '\t');
    if trimmed.len() > CHAT_MAX_BYTES {
        let mut cut = CHAT_MAX_BYTES;
        while cut > 0 && !trimmed.is_char_boundary(cut) {
            cut -= 1;
        }
        trimmed[..cut].to_string()
    } else {
        trimmed.to_string()
    }
}

// --- follow the host's transport ----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostTransport {
    pub playing: bool,
    pub song_mode: bool,
    /// The host's playhead when it sent this.
    pub ticks: f64,
    pub bpm: f64,
    /// This computer's clock when it arrived.
    pub at_ms: f64,
}

impl Default for HostTransport {
    fn default() -> Self {
        Self { playing: false, song_mode: true, ticks: 0.0, bpm: 120.0, at_ms: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowType {
    None,
    /// Seek to `ticks` and play.
    Play,
    Stop,
    /// Playing already: jump to `ticks`.
    Seek,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowAction {
    pub kind: FollowType,
    pub ticks: f64,
    pub song_mode: bool,
}

impl Default for FollowAction {
    fn default() -> Self {
        Self { kind: FollowType::None, ticks: 0.0, song_mode: true }
    }
}

/// Where the host's playhead is now (it moves on at its tempo while playing).
pub fn host_ticks_at(host: &HostTransport, now_ms: f64) -> f64 {
    if !host.playing {
        return host.ticks;
    }
    let elapsed = (now_ms - host.at_ms).max(0.0);
    host.ticks + elapsed * host.bpm * PPQ as f64 / 60000.0
}

/// What this computer does to follow: start / stop with the host, and jump when it is more
/// than `tolerance_ticks` (one beat by default) away from where the host's playhead is now.
pub fn follow(host: &HostTransport, now_ms: f64, playing: bool, song_mode: bool, ticks: f64, tolerance_ticks: f64) -> FollowAction {
    let mut a = FollowAction { song_mode: host.song_mode, ticks: host_ticks_at(host, now_ms), ..FollowAction::default() };
    if !host.playing {
        a.kind = if playing { FollowType::Stop } else { FollowType::None };
        return a;
    }
    if !playing || song_mode != host.song_mode {
        a.kind = FollowType::Play;
    } else if (ticks - a.ticks).abs() > tolerance_ticks {
        a.kind = FollowType::Seek;
    }
    a
}

pub fn follow_default(host: &HostTransport, now_ms: f64, playing: bool, song_mode: bool, ticks: f64) -> FollowAction {
    follow(host, now_ms, playing, song_mode, ticks, PPQ as f64)
}

// --- live stand-ins (the pure predicates) -------------------------------------------------------------------------------

fn doc_uses_plugin(doc: &lynx_core::song::PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        if n.generator {
            channel_uses_plugin(&n.channel)
        } else {
            slot_uses_plugin(&n.effect)
        }
    })
}

fn add_ref<'a>(r: &'a lynx_core::song::PluginRef, out: &mut Vec<&'a lynx_core::song::PluginRef>) {
    if r.id.is_empty() && r.name.is_empty() {
        return;
    }
    if out.iter().any(|x| x.id == r.id && x.name == r.name) {
        return;
    }
    out.push(r);
}

fn slot_plugins<'a>(slot: &'a lynx_core::song::EffectSlot, out: &mut Vec<&'a lynx_core::song::PluginRef>) {
    if slot.kind == lynx_core::song::EffectKind::Plugin {
        add_ref(&slot.plugin, out);
    }
    for b in &slot.branches {
        for s in &b.chain {
            slot_plugins(s, out);
        }
    }
    doc_plugins(&slot.patcher, out);
}

fn doc_plugins<'a>(doc: &'a lynx_core::song::PatcherDoc, out: &mut Vec<&'a lynx_core::song::PluginRef>) {
    for n in doc.nodes.iter() {
        if n.generator {
            plugins_of_channel(&n.channel, out);
        } else {
            slot_plugins(&n.effect, out);
        }
    }
}

/// Whether an effect slot uses a third-party plugin (directly, in a branch, or in a Patcher).
pub fn slot_uses_plugin(slot: &lynx_core::song::EffectSlot) -> bool {
    if slot.kind == lynx_core::song::EffectKind::Plugin && !slot.plugin.id.is_empty() {
        return true;
    }
    slot.branches.iter().any(|b| b.chain.iter().any(slot_uses_plugin)) || doc_uses_plugin(&slot.patcher)
}

/// Whether a channel uses a third-party plugin.
pub fn channel_uses_plugin(c: &ChannelDef) -> bool {
    if c.instrument == lynx_core::song::InstrumentKind::Plugin {
        return !c.plugin.id.is_empty();
    }
    c.instrument == lynx_core::song::InstrumentKind::Patcher && doc_uses_plugin(&c.patcher)
}

/// Whether an insert uses a third-party plugin in any slot.
pub fn insert_uses_plugin(t: &MixerTrack) -> bool {
    t.effects.iter().any(slot_uses_plugin)
}

/// The third-party plugins a channel uses (each once, by id and name).
pub fn plugins_of_channel<'a>(c: &'a ChannelDef, out: &mut Vec<&'a lynx_core::song::PluginRef>) {
    if c.instrument == lynx_core::song::InstrumentKind::Plugin {
        add_ref(&c.plugin, out);
    }
    if c.instrument == lynx_core::song::InstrumentKind::Patcher {
        doc_plugins(&c.patcher, out);
    }
}

/// The third-party plugins an insert uses (each once, by id and name).
pub fn plugins_of_mixer<'a>(t: &'a MixerTrack, out: &mut Vec<&'a lynx_core::song::PluginRef>) {
    for s in t.effects.iter() {
        slot_plugins(s, out);
    }
}

/// The channels (`Kind::Channel`) and inserts (`Kind::Insert`, index >= 1) of `song` that this
/// computer cannot play (`missing` says a plugin is not installed here).
pub fn unplayable(song: &Song, missing: &dyn Fn(&lynx_core::song::PluginRef) -> bool) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for c in song.channels.iter() {
        let mut refs = Vec::new();
        plugins_of_channel(c, &mut refs);
        if c.uid != 0 && refs.iter().any(|r| missing(r)) {
            out.insert(Key::new(Kind::Channel, c.uid, 0));
        }
    }
    for t in 1..song.mixer.size() {
        let mut refs = Vec::new();
        plugins_of_mixer(&song.mixer[t], &mut refs);
        if refs.iter().any(|r| missing(r)) {
            out.insert(Key::new(Kind::Insert, t as u64, 0));
        }
    }
    out
}

/// Of the parts someone needs (`needed`), the ones participant `me` renders: his own, all of
/// whose plugins are here.
pub fn to_render(song: &Song, needed: &BTreeSet<Key>, me: u32, missing: &dyn Fn(&lynx_core::song::PluginRef) -> bool) -> Vec<Key> {
    let mut out = Vec::new();
    let here = unplayable(song, missing);
    for k in needed {
        if here.contains(k) || owner_of(*k, song) != me {
            continue; // (not all of its plugins are here, or it is someone else's to render)
        }
        match k.kind {
            Kind::Channel => {
                if song.channels.iter().any(|c| c.uid == k.a) {
                    out.push(*k);
                }
            }
            Kind::Insert => {
                if k.a > 0 && (k.a as usize) < song.mixer.size() && insert_uses_plugin(&song.mixer[k.a as usize]) {
                    out.push(*k);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_are_bounded() {
        let uid = 0x0000_0100_0000_0003u64;
        for key in [
            Key::new(Kind::Globals, 0, 0),
            Key::new(Kind::Session, 0, 0),
            Key::new(Kind::Links, 0, 0),
            Key::new(Kind::Order, 0, 0),
            Key::new(Kind::Arrangement, uid, 0),
            Key::new(Kind::Channel, uid, 0),
            Key::new(Kind::Pattern, uid, 0),
            Key::new(Kind::Notes, uid, 9),
            Key::new(Kind::Automation, uid, 0),
            Key::new(Kind::Clip, uid, 0),
            Key::new(Kind::Insert, 500, 0),
            Key::new(Kind::Row, 99_999, 0),
        ] {
            assert_eq!(Key::from_wire(&key.to_wire()), Some(key), "{}", key.to_wire());
        }
        assert_eq!(Key::new(Kind::Channel, uid, 0).to_wire(), "c:0000010000000003");
        for bad in ["", "x", "c", "c:", "c:0000000000000000", "m:501", "r:100000", "r:1234567", "n:1", "c:zz"] {
            assert_eq!(Key::from_wire(bad), None, "{bad:?}");
        }
        assert_eq!(Key::from_wire("m:500"), Some(Key::new(Kind::Insert, 500, 0)));
    }

    #[test]
    fn version_gates() {
        // tests/Sweep190rjTests.inc: keepsOwnSettings
        assert!(!keeps_own_settings("", "0.1.34"));
        assert!(!keeps_own_settings("0.1.34", "0.1.34"));
        assert!(keeps_own_settings("0.1.31", "0.1.34"));
        assert!(!keeps_own_settings("0.1.32", "0.1.34"));
        assert!(keeps_own_settings("0.1.31.2", "0.1.32"));
        assert!(keeps_own_settings("0.1.30", "0.1.32.1"));
        assert!(!keeps_own_settings("0.1.32.1", "0.1.32"));
        assert!(!keeps_own_settings("0.2.0", "0.1.32"));
        assert!(!keeps_own_settings("0.1.31.2", "0.1.31.2"));

        assert!(misses_since("0.1.32", "0.1.34", "0.1.33"));
        assert!(!misses_since("0.1.33", "0.1.34", "0.1.33"), "equal version never misses");
        assert!(!misses_since("0.1.34", "0.1.33", "0.1.33"), "the newer side does not miss");
        assert!(misses_insert_items("0.1.32", "0.1.34"));
        assert!(misses_diptych("0.1.33", "0.1.34"));
        assert!(misses_live_items("0.1.32", "0.1.34"));
        assert!(!misses_live_items("0.1.34", "0.1.34"));
    }

    #[test]
    fn media_budget_counts_guests_and_the_session() {
        // tests/Live190ahTests.inc: live190ah_media_budget
        let mb: i64 = 1 << 20;
        let mut b = MediaBudget::default();
        assert_eq!(b.guest_limit, GUEST_MEDIA_BYTES);
        assert_eq!(b.session_limit, SESSION_MEDIA_BYTES);
        assert!(GUEST_MEDIA_BYTES < SESSION_MEDIA_BYTES);
        b.guest_limit = 100 * mb;
        b.session_limit = 400 * mb;
        use MediaVerdict as V;

        // a guest's files count against that guest's limit and the session's; the host's only against the session's
        assert_eq!(b.admit(2, 60 * mb), V::Ok);
        b.received(2, 60 * mb);
        assert_eq!((b.used_by(2), b.session, b.used_by(3)), (60 * mb, 60 * mb, 0));
        assert_eq!(b.admit(2, 41 * mb), V::GuestLimit);
        assert_eq!(b.admit(2, 40 * mb), V::Ok);
        assert_eq!(b.admit(3, 100 * mb), V::Ok);
        assert_eq!(b.admit(3, 101 * mb), V::GuestLimit);
        assert_eq!(b.admit(HOST_TAG, 300 * mb), V::Ok);
        assert_eq!(b.admit_out(340 * mb), V::Ok);
        assert_eq!(b.admit_out(341 * mb), V::SessionLimit);
        b.sent(200 * mb);
        assert_eq!((b.session, b.used_by(2)), (260 * mb, 60 * mb));

        // the host raises one guest's limit: it doubles until the file fits; the others keep theirs
        b.raise(2, 90 * mb);
        assert_eq!((b.limit_of(2), b.limit_of(3)), (200 * mb, 100 * mb));
        assert_eq!(b.admit(2, 90 * mb), V::Ok);
        b.raise(2, 0);
        assert_eq!(b.limit_of(2), 400 * mb);
        b.raise(2, 10000 * mb); // (never above the session's)
        assert_eq!(b.limit_of(2), 400 * mb);

        // the session's limit wins over a raised guest's
        b.received(2, 100 * mb);
        assert_eq!(b.session, 360 * mb);
        assert_eq!(b.admit(2, 41 * mb), V::SessionLimit);
        assert_eq!(b.admit(3, 41 * mb), V::SessionLimit);
        assert_eq!(b.admit(3, 40 * mb), V::Ok);

        // nonsense sizes count as nothing
        b.received(3, -5);
        b.sent(-5);
        assert_eq!(b.session, 360 * mb);
        assert_eq!(b.admit(3, -1), V::Ok);

        assert_eq!(media_size(GUEST_MEDIA_BYTES), "1 GB");
        assert_eq!(media_size(SESSION_MEDIA_BYTES), "8 GB");
        assert_eq!(media_size(1536 * mb), "1.5 GB");
        assert_eq!(media_size(320 * mb), "320 MB");
        assert_eq!(media_size(10), "1 MB");
        assert_eq!(media_size(-1), "1 MB");
    }

    #[test]
    fn saved_by_is_validated() {
        assert_eq!(saved_by_of(r#"{"savedBy" : "0.1.34","bpm":120}"#), "0.1.34");
        assert_eq!(saved_by_of(r#"{"savedBy":"0.1.34-beta"}"#), "0.1.34-beta");
        assert_eq!(saved_by_of(r#"{"bpm":120}"#), "");
        assert_eq!(saved_by_of(r#"{"savedBy": 34}"#), "");
        assert_eq!(saved_by_of(r#"{"savedBy":""}"#), "");
        assert_eq!(saved_by_of(&format!(r#"{{"savedBy":"{}"}}"#, "1".repeat(33))), "");
        assert_eq!(saved_by_of(r#"{"savedBy":"0/1"}"#), "");
        // tests/GuestNote190uyTests.inc: the project stamp
        assert_eq!(saved_by_of(r#"{"savedBy": "0.1.32 <b>"}"#), "");
        assert_eq!(saved_by_of(r#"{"savedBy": "0.1.32"#), "");
        assert_eq!(saved_by_of(&format!(r#"{{"savedBy":"{}"}}"#, "0".repeat(34))), "");
        assert_eq!(saved_by_of(""), "");
    }

    #[test]
    fn permissions_follow_uid_tags_and_reservations() {
        use lynx_core::song::project::SessionParticipant;
        use lynx_core::song::session_ids::make;
        let mut song = Song::default();
        song.session.me = HOST_TAG;
        song.session.participants.push(SessionParticipant {
            tag: 2,
            insert_first: 10,
            insert_count: 3,
            row_first: 4,
            row_count: 2,
            ..Default::default()
        });
        let proposed = song.clone();
        let guest = Permissions::default();
        let mine = Key::new(Kind::Channel, make(2, 7), 0);

        assert!(may_edit(2, &guest, mine, &song, &proposed), "a guest edits what its uid tag made");
        assert!(!may_edit(3, &guest, mine, &song, &proposed));
        assert!(may_edit(HOST_TAG, &guest, Key::new(Kind::Session, 0, 0), &song, &proposed), "the host edits everything");
        assert!(!may_edit(2, &Permissions { listener: true, ..Default::default() }, mine, &song, &proposed));
        assert!(may_edit(2, &Permissions { settings: true, ..Default::default() }, Key::new(Kind::Globals, 0, 0), &song, &proposed));
        assert!(!may_edit(2, &guest, Key::new(Kind::Globals, 0, 0), &song, &proposed));
        assert!(may_edit(2, &guest, Key::new(Kind::Insert, 11, 0), &song, &proposed));
        assert!(!may_edit(2, &guest, Key::new(Kind::Insert, 13, 0), &song, &proposed));
        assert!(may_edit(2, &guest, Key::new(Kind::Row, 5, 0), &song, &proposed));
        assert!(!may_edit(2, &guest, Key::new(Kind::Row, 6, 0), &song, &proposed));

        assert_eq!(owner_of(Key::new(Kind::Insert, 11, 0), &song), 2);
        assert_eq!(owner_of(Key::new(Kind::Insert, 13, 0), &song), HOST_TAG);
        assert_eq!(owner_of(Key::new(Kind::Channel, make(3, 1), 0), &song), 3);
        assert_eq!(owner_of(Key::new(Kind::Notes, 5, make(2, 9)), &song), 2);
        assert_eq!(owner_of(Key::new(Kind::Globals, 0, 0), &song), HOST_TAG);
    }

    struct TempoApplier;

    impl PatchApplier for TempoApplier {
        fn apply(&self, song: &mut Song, patch: &Patch) {
            song.bpm = patch.carrier.bpm;
        }
    }

    #[test]
    fn authority_counts_revisions_and_replays_commits() {
        let mut authority = Authority::new(Song::default(), 5, 9);
        assert_eq!(authority.revision(), 5);
        assert_eq!(authority.epoch(), 9);
        authority.set_permissions(2, Permissions { settings: true, ..Default::default() });
        assert!(authority.permissions_of(2).settings);
        assert_eq!(authority.permissions_of(3), Permissions::default());

        let key = Key::new(Kind::Globals, 0, 0);
        let mut carrier = Song::default();
        carrier.bpm = 140.0;
        let patch = Patch { changed: vec![key], removed: vec![], carrier };
        let commit = authority.commit_patch(2, 1, patch, |p| p.clone(), &TempoApplier);
        assert_eq!(commit.rev, 6);
        assert_eq!(authority.revision(), 6);
        assert_eq!(authority.confirmed().bpm, 140.0);
        assert_eq!(authority.changes()[&key], Change { rev: 6, origin: 2 });

        assert_eq!(authority.since(5).unwrap().len(), 1);
        assert!(authority.since(6).unwrap().is_empty());
        assert!(authority.since(7).is_none(), "a revision we never made");
        assert!(authority.since_epoch(5, 8).is_none(), "another epoch needs a snapshot");
        assert_eq!(authority.since_epoch(5, 9).unwrap().len(), 1);
        assert!(authority.lost_commits_of(8, 6));
        assert!(!authority.lost_commits_of(9, 6));

        // an empty patch changes nothing and adds no commit
        let empty = authority.commit_patch(2, 2, Patch::default(), |p| p.clone(), &TempoApplier);
        assert_eq!(empty.rev, 6);
        assert_eq!(authority.revision(), 6);

        // the log can replay from a later revision only if nothing was dropped in between
        authority.commit_patch(2, 3, Patch { changed: vec![key], removed: vec![], carrier: { let mut s = Song::default(); s.bpm = 150.0; s } }, |p| p.clone(), &TempoApplier);
        assert_eq!(authority.since(6).unwrap().len(), 1);
        assert_eq!(authority.since(5).unwrap().len(), 2);
    }

    // --- diff / apply / propose / replica, from tests/Live169bTests.inc + Live169jTests.inc ---

    use lynx_core::song::project::SessionParticipant;
    use lynx_core::song::{ChannelDef, Clip, InstrumentKind, Note};

    fn publish(s: &mut Song) {
        lynx_core::song::session_ids::normalize(s);
    }

    fn same(a: &Song, b: &Song) -> bool {
        diff(a, b, None).empty()
    }

    /// tests/Live169bTests.inc: live169bSong()
    fn live_song() -> Song {
        let mut s = Song::make_default();
        s.channels.edit().clear();
        s.patterns.clear();
        s.playlist.edit().clear();
        for (i, name) in ["Kick", "Snare", "Bass"].iter().enumerate() {
            let mut c = ChannelDef::default();
            c.name = (*name).to_string();
            c.instrument = InstrumentKind::Synth;
            c.mixer_track = i as i32 + 1;
            s.channels.push(c);
        }
        for name in ["Beat", "Fill"] {
            s.patterns.push(Pattern { name: name.to_string(), ..Pattern::default() });
        }
        for i in 0..4 {
            let mut n = Note::default();
            n.channel = i % 3;
            n.start = i as i64 * 240;
            n.key = 36 + i;
            s.patterns[0].notes.push(n);
        }
        s.playlist.push(Clip { pattern: 0, track: 0, length: 3840, ..Clip::default() });
        s.playlist.push(Clip { pattern: 1, track: 0, start: 3840, length: 3840, ..Clip::default() });
        publish(&mut s);
        s
    }

    /// parts::invite, reduced to what these tests need: explicit reserved ranges.
    fn invite(s: &mut Song, name: &str, tag: u32, insert_first: i32, row_first: i32) {
        if s.session.find(HOST_TAG).is_none() {
            s.session.participants.insert(
                0,
                SessionParticipant { tag: HOST_TAG, name: "Host".into(), ..SessionParticipant::default() },
            );
        }
        s.session.participants.push(SessionParticipant {
            tag,
            name: name.into(),
            insert_first,
            insert_count: 3,
            row_first,
            row_count: 2,
            ..SessionParticipant::default()
        });
    }

    fn channel_index(s: &Song, uid: u64) -> Option<usize> {
        s.channels.iter().position(|c| c.uid == uid)
    }

    fn new_channel(name: &str) -> ChannelDef {
        ChannelDef { name: name.into(), ..ChannelDef::default() }
    }

    // tests/Live169bTests.inc: live169b_diff_apply_round_trip
    #[test]
    fn diff_apply_round_trip() {
        let a = live_song();
        let mut b = a.clone();
        b.bpm = 141.0;
        b.channels.edit()[1].volume = 0.3;
        b.channels.push(b.channels[0].clone()); // a duplicate: normalize renames it
        b.channels.edit().last_mut().unwrap().name = "Kick 2".into();
        b.patterns[0].notes.edit()[1].key = 70;
        b.patterns[1].name = "Fill B".into();
        b.patterns.push(Pattern { name: "New".into(), ..Pattern::default() });
        b.patterns[2].notes.push(Note { channel: 3, start: 960, ..Note::default() });
        b.playlist.push(Clip { pattern: 2, track: 2, start: 7680, length: 3840, ..Clip::default() });
        b.mixer.edit()[3].volume = 0.5;
        b.mixer.edit()[3].name = "Bass bus".into();
        b.playlist_tracks.resize(3, Default::default());
        b.playlist_tracks[2].name = "Drums".into();
        publish(&mut b);

        let patch = diff(&a, &b, None);
        assert!(!patch.empty());
        let mut x = a.clone();
        apply(&mut x, &patch);
        assert!(same(&x, &b));
        assert_eq!(x.channels.size(), 4);
        assert_eq!(x.channels[3].name, "Kick 2");
        assert_eq!(x.patterns.len(), 3);
        assert_eq!(x.playlist.size(), 3);
        assert_eq!(x.playlist[2].pattern, 2);
        assert_eq!(x.patterns[2].notes.size(), 1);
        assert_eq!(x.patterns[2].notes[0].channel, 3);
        assert_eq!(x.bpm, 141.0);
        assert_eq!(x.mixer[3].name, "Bass bus");
        assert_eq!(x.playlist_tracks[2].name, "Drums");
        assert!(diff(&x, &b, None).empty() && diff(&b, &x, None).empty());

        // deletions go through Song::remove_channel (its notes and audio clips go with it)
        let mut d = b.clone();
        d.remove_channel(0);
        publish(&mut d);
        let mut y = b.clone();
        apply(&mut y, &diff(&b, &d, None));
        assert!(same(&y, &d));
        assert_eq!(y.channels.size(), 3);
        assert_eq!(y.channels[0].name, "Snare");
        for p in &y.patterns {
            for n in p.notes.iter() {
                let at = n.channel as usize;
                assert!(at < y.channels.size() && y.channels[at].name != "Kick");
            }
        }

        // the carrier of a one-note change is small: the channel stub and the pattern, nothing else
        let mut e = b.clone();
        e.patterns[0].notes.edit()[0].velocity = 0.25;
        let small = diff(&b, &e, None);
        assert_eq!(small.changed.len(), 1);
        assert!(small.removed.is_empty());
        assert_eq!(small.changed[0].kind, Kind::Notes);
        assert_eq!(small.carrier.channels.size(), 1);
        assert_eq!(small.carrier.patterns.len(), 1);
        assert!(small.carrier.playlist.is_empty(), "no clips ride along");

        for k in patch.keys() {
            assert_eq!(Key::from_wire(&k.to_wire()), Some(k));
        }
    }

    // tests/Live169bTests.inc: live169b_patch_applies_by_uid_not_index
    #[test]
    fn patch_applies_by_uid_not_index() {
        let host = live_song();
        let mut guest = host.clone();
        guest.session.me = 2;
        guest.channels.edit().insert(0, new_channel("Guest synth"));
        for p in &mut guest.patterns {
            for n in p.notes.edit() {
                n.channel += 1;
            }
        }
        publish(&mut guest);

        let mut edited = host.clone();
        edited.patterns[0].notes.push(Note { channel: 2, start: 1920, key: 50, ..Note::default() });
        edited.channels.edit()[2].pan = -0.5;
        apply(&mut guest, &diff(&host, &edited, None));
        let bass = channel_index(&guest, host.channels[2].uid);
        assert_eq!(bass, Some(3));
        assert_eq!(guest.channels[3].pan, -0.5);
        assert_eq!(guest.channels[0].name, "Guest synth");
        assert!(
            guest.patterns[0].notes.iter().any(|n| n.channel == 3 && n.key == 50),
            "the host's Bass note landed on the guest's Bass (index 3)"
        );

        // the local view stays: the current pattern by uid, the play mode
        let mut view = host.clone();
        view.current_pattern = 1;
        view.mode = PlayMode::Song;
        let mut moved = host.clone();
        moved.patterns.insert(0, Pattern { name: "Intro".into(), ..Pattern::default() });
        for c in moved.playlist.edit() {
            c.pattern += 1;
        }
        publish(&mut moved);
        apply(&mut view, &diff(&host, &moved, None));
        assert_eq!(view.mode, PlayMode::Song);
        assert_eq!(view.patterns[view.current_pattern as usize].name, "Fill");
    }

    // tests/Live169bTests.inc: live169b_authority_permissions_and_ripples
    #[test]
    fn authority_permissions_and_ripples() {
        let mut song = live_song();
        invite(&mut song, "Ana", 2, 10, 4);
        let (ana_insert, ana_row) = (10, 4);
        let mut authority = Authority::new(song.clone(), 0, 1);
        let mut guest = Replica::new(song.clone(), 0, 2);

        // Ana's own channel, notes, insert and row: accepted
        let mut w = guest.confirmed().clone();
        let mut c = new_channel("Ana's keys");
        c.mixer_track = ana_insert;
        w.channels.push(c);
        publish(&mut w);
        let ana_channel = w.channels.size() as i32 - 1;
        assert_eq!(tag_of(w.channels.back().unwrap().uid), 2);
        w.patterns[1].notes.push(Note { channel: ana_channel, key: 64, ..Note::default() });
        if (w.mixer.size() as i32) <= ana_insert {
            w.mixer.resize(ana_insert as usize + 1, Default::default());
        }
        w.mixer.edit()[ana_insert as usize].name = "Ana".into();
        w.playlist_tracks.resize(ana_row as usize + 1, Default::default());
        w.playlist_tracks[ana_row as usize].name = "Ana's row".into();
        // ... and two things that are not hers: the host's Kick and the tempo
        w.channels.edit()[0].volume = 0.1;
        w.bpm = 99.0;

        let prop = guest.poll(&w).expect("her edits go out");
        let commit = authority.propose(2, &prop);
        assert_eq!(commit.rev, 1);
        assert_eq!(commit.rejected.len(), 2);
        assert_eq!(commit.reason, "owned");
        let host_side = authority.confirmed();
        assert_eq!(host_side.bpm, song.bpm);
        assert_eq!(host_side.channels[0].volume, song.channels[0].volume);
        assert_eq!(host_side.channels.size(), 4);
        assert_eq!(host_side.channels[3].name, "Ana's keys");
        assert_eq!(host_side.mixer[ana_insert as usize].name, "Ana");
        assert!(host_side.playlist_tracks.len() > ana_row as usize);
        assert_eq!(host_side.playlist_tracks[ana_row as usize].name, "Ana's row");

        // Ana's copy: her edits stay, the two others are undone and reported
        let u = guest.on_commit(&commit, &w, false);
        assert!(u.working.is_some());
        assert_eq!(u.rejected.len(), 2);
        w = u.working.unwrap();
        assert_eq!(w.bpm, song.bpm);
        assert_eq!(w.channels[0].volume, song.channels[0].volume);
        assert_eq!(w.channels[3].name, "Ana's keys");
        assert!(same(&w, authority.confirmed()));
        assert!(guest.poll(&w).is_none());
        assert_eq!(guest.pending(), 0);

        // a ripple: Ana deletes her channel; its notes go with it (her slice), and nothing is rejected
        let mut w2 = w.clone();
        w2.remove_channel(3);
        publish(&mut w2);
        let commit2 = authority.propose(2, &guest.poll(&w2).expect("the deletion goes out"));
        assert!(commit2.rejected.is_empty());
        assert_eq!(authority.confirmed().channels.size(), 3);
        let u2 = guest.on_commit(&commit2, &w2, false);
        assert!(u2.working.is_none() || same(u2.working.as_ref().unwrap(), &w2));

        // listeners edit nothing; "Edit everything" edits the host's things (not the participant list)
        let everything = Permissions { edit_everything: true, ..Default::default() };
        let kick = Key::new(Kind::Channel, song.channels[0].uid, 0);
        assert!(!may_edit(2, &Permissions::default(), kick, &song, &song));
        assert!(may_edit(2, &everything, kick, &song, &song));
        let listener = Permissions { listener: true, ..Default::default() };
        assert!(!may_edit(2, &listener, Key::new(Kind::Channel, make(2, 5), 0), &song, &song));
        assert!(!may_edit(2, &everything, Key::new(Kind::Session, 0, 0), &song, &song));
        assert!(may_edit(HOST_TAG, &Permissions::default(), Key::new(Kind::Session, 0, 0), &song, &song));
        assert_eq!(owner_of(Key::new(Kind::Insert, ana_insert as u64, 0), authority.confirmed()), 2);
        assert_eq!(owner_of(Key::new(Kind::Insert, 1, 0), authority.confirmed()), 1);
    }

    // tests/Live169bTests.inc: live169b_conflicts_the_earlier_edit_wins
    #[test]
    fn conflicts_the_earlier_edit_wins() {
        let mut song = live_song();
        invite(&mut song, "Ana", 2, 10, 4);
        invite(&mut song, "Pedro", 3, 13, 6);
        let mut authority = Authority::new(song.clone(), 0, 1);
        let everything = Permissions { edit_everything: true, ..Default::default() };
        authority.set_permissions(2, everything);
        authority.set_permissions(3, everything);
        let mut ana = Replica::new(song.clone(), 0, 2);
        let mut pedro = Replica::new(song.clone(), 0, 3);
        let mut wa = ana.confirmed().clone();
        let mut wp = pedro.confirmed().clone();
        wa.patterns[0].name = "Ana's name".into();
        wp.patterns[0].name = "Pedro's name".into();
        wp.patterns[1].name = "Pedro's fill".into(); // (not in conflict: stays)
        let pa = ana.poll(&wa).unwrap();
        let pp = pedro.poll(&wp).unwrap();
        let ca = authority.propose(2, &pa);
        let cp = authority.propose(3, &pp); // made on revision 0, after Ana's commit 1 changed that pattern
        assert!(ca.rejected.is_empty());
        assert_eq!(cp.rejected.len(), 1);
        assert_eq!(cp.reason, "conflict");
        assert_eq!(authority.confirmed().patterns[0].name, "Ana's name");
        assert_eq!(authority.confirmed().patterns[1].name, "Pedro's fill");

        // both replicas end where the host is
        for commit in [&ca, &cp] {
            if let Some(u) = ana.on_commit(commit, &wa, false).working {
                wa = u;
            }
        }
        let mut pedro_rejected = Vec::new();
        for commit in [&ca, &cp] {
            let u = pedro.on_commit(commit, &wp, false);
            pedro_rejected = u.rejected.clone();
            if let Some(nw) = u.working {
                wp = nw;
            }
        }
        assert_eq!(pedro_rejected.len(), 1);
        assert!(same(&wa, authority.confirmed()));
        assert!(same(&wp, authority.confirmed()));
        assert_eq!(wp.patterns[0].name, "Ana's name");
    }

    // tests/Live169jTests.inc: live169j_replay_log_since
    #[test]
    fn replay_log_since() {
        let song = live_song();
        let mut a = Authority::new(song.clone(), 0, 7);
        assert_eq!(a.since(0).unwrap().len(), 0);
        assert!(a.since(1).is_none(), "a revision this host never made");
        let mut w = song.clone();
        for i in 0..10 {
            w.bpm = 100.0 + i as f64;
            let p = Proposal {
                seq: i + 1,
                base_rev: a.revision(),
                patch: diff(a.confirmed(), &w, None),
            };
            a.propose(HOST_TAG, &p);
        }
        assert_eq!(a.revision(), 10);
        let from4 = a.since(4).unwrap();
        assert_eq!(from4.len(), 6);
        assert_eq!(from4.first().unwrap().rev, 5);
        assert_eq!(from4.last().unwrap().rev, 10);

        // an empty commit (everything refused) is not a revision and is not kept
        let mut other = a.confirmed().clone();
        other.bpm = 50.0;
        let refused = Proposal { seq: 1, base_rev: a.revision(), patch: diff(a.confirmed(), &other, None) };
        let c = a.propose(2, &refused);
        assert!(c.patch.empty() && !c.rejected.is_empty());
        assert_eq!(a.revision(), 10);
        assert_eq!(a.since(9).unwrap().len(), 1);

        // only the last REPLAY_LIMIT are kept: older peers get a snapshot
        for i in 0..REPLAY_LIMIT + 5 {
            w.bpm = 60.0 + i as f64;
            let p = Proposal {
                seq: (i as u32) + 20,
                base_rev: a.revision(),
                patch: diff(a.confirmed(), &w, None),
            };
            a.propose(HOST_TAG, &p);
        }
        assert!(a.since(4).is_none());
        assert!(a.since(a.revision() - REPLAY_LIMIT as u64).is_some());
        assert!(a.since(a.revision() - REPLAY_LIMIT as u64 - 1).is_none());

        // a host restarted at revision 30 goes on from there
        let again = Authority::new(a.confirmed().clone(), 30, 7);
        assert_eq!(again.revision(), 30);
        assert!(again.since(30).unwrap().is_empty());
        assert!(again.since(29).is_none());
    }

    /// One settle round for the replica tests: everybody polls first (on the revision they
    /// have), then the host orders the proposals and every commit is delivered to every
    /// replica. True when any proposal was made.
    fn settle_round(authority: &mut Authority, replicas: &mut [Replica], workings: &mut [Song]) -> bool {
        let mut proposals: Vec<(u32, Proposal)> = Vec::new();
        for (i, r) in replicas.iter_mut().enumerate() {
            if let Some(p) = r.poll(&workings[i].clone()) {
                proposals.push((r.me(), p));
            }
        }
        let any = !proposals.is_empty();
        for (origin, p) in &proposals {
            let commit = authority.propose(*origin, p);
            for (i, r) in replicas.iter_mut().enumerate() {
                let u = r.on_commit(&commit, &workings[i].clone(), false);
                if let Some(nw) = u.working {
                    workings[i] = nw;
                }
            }
        }
        any
    }

    fn settle(authority: &mut Authority, replicas: &mut [Replica], workings: &mut [Song]) {
        for _ in 0..20 {
            if !settle_round(authority, replicas, workings) {
                break;
            }
        }
    }

    // tests/Live169bTests.inc: replicas converge (deterministic script instead of the random net)
    #[test]
    fn replicas_converge_on_concurrent_edits() {
        let mut song = live_song();
        invite(&mut song, "Ana", 2, 10, 4);
        invite(&mut song, "Pedro", 3, 13, 6);
        let mut authority = Authority::new(song.clone(), 0, 1);
        let mut replicas = vec![
            Replica::new(song.clone(), 0, HOST_TAG),
            Replica::new(song.clone(), 0, 2),
            Replica::new(song.clone(), 0, 3),
        ];
        let mut workings: Vec<Song> = replicas.iter().map(|r| r.confirmed().clone()).collect();

        // host renames his pattern and the tempo; Ana adds her channel and a note on it;
        // Pedro adds a pattern of his own and tries the host's tempo (refused)
        workings[0].bpm = 150.0;
        workings[0].patterns[0].name = "Host pattern".into();
        workings[1].channels.push(new_channel("Ana's keys"));
        publish(&mut workings[1]);
        let ana_ch = workings[1].channels.size() as i32 - 1;
        workings[1].patterns[1].notes.push(Note { channel: ana_ch, key: 64, ..Note::default() });
        workings[2].patterns.push(Pattern { name: "Pedro band".into(), ..Pattern::default() });
        workings[2].bpm = 99.0;
        publish(&mut workings[2]);
        settle(&mut authority, &mut replicas, &mut workings);

        // then Pedro renames the host's second pattern (refused: not his) while Ana
        // edits her own channel's volume (accepted)
        workings[2].patterns[1].name = "Pedro's fill".into();
        let ana_at = channel_index(&workings[1], workings[1].channels.back().unwrap().uid).unwrap();
        workings[1].channels.edit()[ana_at].volume = 0.42;
        settle(&mut authority, &mut replicas, &mut workings);

        let truth = authority.confirmed().clone();
        assert_eq!(truth.bpm, 150.0);
        assert_eq!(truth.patterns[0].name, "Host pattern");
        assert_eq!(truth.patterns[1].name, "Fill", "Pedro's rename of the host's pattern was refused");
        assert!(truth.channels.iter().any(|c| c.name == "Ana's keys" && c.volume == 0.42));
        assert!(truth.patterns.iter().any(|p| p.name == "Pedro band"));
        for (r, w) in replicas.iter().zip(&workings) {
            assert!(same(w, &truth), "every working copy converged");
            assert!(same(r.confirmed(), &truth));
            assert_eq!(r.pending(), 0);
            assert_eq!(r.revision(), authority.revision());
        }
        assert!(authority.revision() >= 2, "edits actually committed");
    }

    // tests/Live169bTests.inc: live169b_codec_rounding_is_adopted
    #[test]
    fn codec_rounding_is_adopted() {
        let song = live_song();
        let rounding: Codec = std::sync::Arc::new(|p: &Patch| {
            let mut q = p.clone();
            for c in q.carrier.channels.edit() {
                c.volume = (c.volume * 1000.0).round() / 1000.0;
            }
            q
        });
        let mut authority = Authority::with_codec(song.clone(), 0, 1, Some(rounding.clone()));
        let mut guest = Replica::with_codec(song.clone(), 0, 2, Some(rounding.clone()));
        let mut w = guest.confirmed().clone();
        w.channels.push(ChannelDef { name: "Ana".into(), volume: 0.123456, ..ChannelDef::default() });
        publish(&mut w);
        let prop = guest.poll(&w).unwrap();
        let prop = Proposal { patch: rounding(&prop.patch), ..prop };
        let commit = authority.propose(2, &prop);
        let rounded = (0.123456f32 * 1000.0).round() / 1000.0;
        let ana = channel_index(authority.confirmed(), w.channels.back().unwrap().uid).unwrap();
        assert_eq!(authority.confirmed().channels[ana].volume, rounded);
        let u = guest.on_commit(&commit, &w, false);
        if let Some(nw) = u.working {
            w = nw;
        }
        assert_eq!(w.channels.back().unwrap().volume, rounded, "the sender adopts the rounded value");
        assert!(guest.poll(&w).is_none(), "and does not re-send its unrounded one");
        assert!(same(authority.confirmed(), &w));
    }

    // tests/Live169bTests.inc: live169b_commits_wait_while_recording
    #[test]
    fn commits_wait_while_recording() {
        let song = live_song();
        let mut authority = Authority::new(song.clone(), 0, 1);
        let mut host = Replica::new(song.clone(), 0, HOST_TAG);
        let mut guest = Replica::new(song.clone(), 0, 2);
        let mut host_w = host.confirmed().clone();
        let mut w = guest.confirmed().clone();
        let before = w.clone();

        host_w.bpm = 150.0;
        host_w.patterns[0].name = "Verse".into();
        publish(&mut host_w);
        let commit = authority.propose(HOST_TAG, &host.poll(&host_w).unwrap());
        let _ = host.on_commit(&commit, &host_w, false);
        // Ana records: commits wait, her working song does not change under her
        let u = guest.on_commit(&commit, &w, true);
        assert!(u.working.is_none());
        assert_eq!(guest.waiting(), 1);
        assert!(same(&w, &before));

        // her own edit during the take still goes out (and its answer waits too)
        w.channels.push(ChannelDef::default());
        publish(&mut w);
        let own = guest.poll(&w).unwrap();
        let own_commit = authority.propose(2, &own);
        assert_eq!(authority.confirmed().channels.size(), 4);
        let u = guest.on_commit(&own_commit, &w, true);
        assert!(u.working.is_none());
        assert_eq!(guest.pending(), 1);

        // a gap is reported, not applied
        let mut future = own_commit.clone();
        future.rev = guest.revision() + 5;
        future.patch = diff(authority.confirmed(), &before, None);
        let u = guest.on_commit(&future, &w, false);
        assert!(u.gap && u.working.is_none());

        let u = guest.release(&w);
        assert!(u.working.is_some());
        w = u.working.unwrap();
        assert_eq!(w.bpm, 150.0);
        assert_eq!(w.patterns[0].name, "Verse");
        assert_eq!(w.channels.size(), 4);
        assert_eq!(guest.waiting(), 0);
        assert_eq!(guest.pending(), 0);
        assert!(same(&w, authority.confirmed()));
    }

    // tests/Live169bTests.inc: live169b_undo_per_user (the selectiveRevert part)
    #[test]
    fn undo_per_user() {
        let host_song = live_song();
        let before = host_song.clone();
        let mut after = host_song.clone();
        after.patterns[0].notes.push(Note { channel: 0, start: 1920, ..Note::default() });
        after.patterns[1].name = "Host's fill".into();
        publish(&mut after);

        // Ana's channel and note are on the host's copy too (she settled earlier)
        let mut current = after.clone();
        let mut ana_ch = new_channel("Ana's pad");
        ana_ch.uid = make(2, 500);
        current.channels.push(ana_ch);
        let ana_at = current.channels.size() as i32 - 1;
        current.patterns[0].notes.push(Note { channel: ana_at, start: 480, ..Note::default() });
        publish(&mut current);
        let ana_notes = |s: &Song| {
            let ch = channel_index(s, make(2, 500)).unwrap() as i32;
            s.patterns[0].notes.iter().filter(|n| n.channel == ch).count()
        };
        assert_eq!(ana_notes(&current), 1);

        // the host undoes his step: his note and his name go, Ana's note stays
        let (undone, skipped) = selective_revert(&current, &before, &after);
        assert!(skipped.is_empty());
        assert_eq!(undone.patterns[1].name, before.patterns[1].name);
        assert_eq!(ana_notes(&undone), 1);
        assert!(!undone.patterns[0].notes.iter().any(|n| n.channel == 0 && n.start == 1920));

        // redo puts them back
        let (redone, skipped) = selective_revert(&undone, &after, &before);
        assert!(skipped.is_empty());
        assert_eq!(redone.patterns[1].name, "Host's fill");
        assert!(same(&redone, &current) || redone.patterns[0].notes.iter().any(|n| n.channel == 0 && n.start == 1920));

        // an entity someone else changed since is kept, and named
        let mut other = after.clone();
        other.patterns[1].name = "Changed by someone".into();
        let (r, skipped) = selective_revert(&other, &before, &after);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].kind, Kind::Pattern);
        assert_eq!(r.patterns[1].name, "Changed by someone");
    }

    // tests/Live169jTests.inc: resume by replay/snapshot and resend (pure Replica parts)
    #[test]
    fn resend_and_resume_keep_pending_edits() {
        let mut song = live_song();
        invite(&mut song, "Ana", 2, 10, 4);
        let mut authority = Authority::new(song.clone(), 0, 1);
        let mut guest = Replica::new(song.clone(), 0, 2);
        let mut w = guest.confirmed().clone();

        // her proposal is lost with the connection: resend proposes it again on the old base
        w.patterns.push(Pattern { name: "Ana A".into(), ..Pattern::default() });
        publish(&mut w);
        let first = guest.poll(&w).unwrap();
        assert_eq!(guest.pending(), 1);
        guest.resend();
        assert_eq!(guest.pending(), 0);
        let resent = guest.poll(&w).expect("unconfirmed edits go out again");
        assert_eq!(resent.base_rev, first.base_rev);
        assert!(resent.seq > first.seq);
        let commit = authority.propose(2, &resent);
        let u = guest.on_commit(&commit, &w, false);
        if let Some(nw) = u.working {
            w = nw;
        }

        // back after an absence with a snapshot: her offline pattern rides on top of it
        w.patterns.push(Pattern { name: "Ana offline".into(), ..Pattern::default() });
        publish(&mut w);
        let mut host_w = authority.confirmed().clone();
        host_w.bpm = 133.0;
        let host_commit = authority.propose(HOST_TAG, &Proposal {
            seq: 1,
            base_rev: authority.revision(),
            patch: diff(authority.confirmed(), &host_w, None),
        });
        assert_eq!(host_commit.rev, authority.revision());
        let mut snapshot = authority.confirmed().clone();
        let x = guest.resume_with(&mut snapshot, authority.revision(), &w, false);
        assert_eq!(guest.revision(), authority.revision());
        assert!(x.patterns.iter().any(|p| p.name == "Ana offline"));
        assert_eq!(x.bpm, 133.0);
        w = x;
        let prop = guest.poll(&w).expect("the offline edit goes out again after the snapshot");
        let commit = authority.propose(2, &prop);
        let u = guest.on_commit(&commit, &w, false);
        if let Some(nw) = u.working {
            w = nw;
        }
        assert!(authority.confirmed().patterns.iter().any(|p| p.name == "Ana offline"));
        assert!(same(&w, authority.confirmed()));
        assert_eq!(guest.pending(), 0);

        // the host restarted behind her: her own area comes back from her copy
        let mut applied = live_song();
        invite(&mut applied, "Ana", 2, 10, 4);
        applied.patterns.push(Pattern { name: "Ana lost".into(), ..Pattern::default() });
        applied.session.me = 2;
        publish(&mut applied);
        let mut guest2 = Replica::new(applied.clone(), 5, 2);
        let mut w2 = applied.clone();
        w2.patterns.push(Pattern { name: "Ana new".into(), ..Pattern::default() });
        publish(&mut w2);
        let mut snapshot = live_song();
        invite(&mut snapshot, "Ana", 2, 10, 4);
        let x = guest2.resume_with(&mut snapshot, 3, &w2, true);
        assert_eq!(guest2.revision(), 3);
        assert!(x.patterns.iter().any(|p| p.name == "Ana lost"), "her confirmed area survives the host restart");
        assert!(x.patterns.iter().any(|p| p.name == "Ana new"));
    }

    #[test]
    fn set_participants_is_a_session_commit() {
        let mut song = live_song();
        invite(&mut song, "Ana", 2, 10, 4);
        let mut authority = Authority::new(song.clone(), 0, 1);
        let people = vec![
            SessionParticipant { tag: HOST_TAG, name: "Host".into(), ..SessionParticipant::default() },
            SessionParticipant { tag: 2, name: "Ana".into(), insert_first: 10, insert_count: 3, row_first: 4, row_count: 2, ..SessionParticipant::default() },
            SessionParticipant { tag: 3, name: "Pedro".into(), insert_first: 13, insert_count: 3, row_first: 6, row_count: 2, ..SessionParticipant::default() },
        ];
        let commit = authority.set_participants(people.clone());
        assert_eq!(commit.origin, HOST_TAG);
        assert_eq!(commit.rev, 1);
        assert_eq!(commit.patch.changed, vec![Key::new(Kind::Session, 0, 0)]);
        assert_eq!(authority.confirmed().session.participants, people);
        // no change in the roster: no new revision
        let again = authority.set_participants(people);
        assert_eq!(again.rev, 1);
        assert_eq!(authority.revision(), 1);
    }
}
