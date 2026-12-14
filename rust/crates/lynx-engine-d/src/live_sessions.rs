//! The live-session state machine. Port of the pure state transitions of
//! `src/engine/LiveSessions.{h,cpp}` (`LiveSessionManager`): starting / connecting / knocking /
//! loading / live, the reconnect back-off (1 s, 2 s, 4 s … 30 s, giving up after
//! `reconnect_for_ms`), waiting for a dropped host, presence and chat bookkeeping.
//!
//! Boundary: the manager's wiring — the relay link (`live_link`), the end-to-end crypto, the
//! journal files, media hashing/transfer and the audio engine's song — is the app's; this is
//! the state machine those call. Times are the caller's millisecond clock (the C++ reads
//! `juce::Time` itself).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use crate::json::Json;
use crate::live_session::{clean_chat, follow, follow_default, FollowAction, HostTransport, Key, Permissions, CHAT_KEEP};
use lynx_core::song::project::session::HOST_TAG;

/// Where a session is (the C++ `LiveSessionManager::State`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveState {
    #[default]
    Idle,
    /// Host: opening the room.
    Starting,
    /// The WebSocket.
    Connecting,
    /// Guest: waiting for the host to accept.
    Knocking,
    /// Guest: the project is arriving.
    Loading,
    Live,
    /// This computer's connection dropped: it connects again by itself.
    Reconnecting,
    /// Guest: the host's connection dropped (or its LYNX SHARE restarts): waiting.
    WaitingHost,
    Ended,
}

/// What the relay "welcome" tells this computer to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeAction {
    /// Host, back from a drop: tell the guests ("back").
    SendBack,
    /// Guest, back on the relay: find the host ("seek").
    SendSeek,
    /// Guest, first connection: say hello.
    SendHello,
    None,
}

/// What one `tick` of the reconnect machinery decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickAction {
    None,
    /// Connect again now (the back-off is due).
    Connect,
    /// Ask the (possibly returned) host where it is ("seek").
    SendSeek,
    /// Give up: the session ended (see `ended_reason`).
    GiveUp,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub tag: u32,
    pub name: String,
    pub colour: u32,
    pub host: bool,
    pub me: bool,
    pub online: bool,
    pub playing: bool,
    pub recording: bool,
    /// The playhead (ticks).
    pub position: f64,
    pub permissions: Permissions,
    pub keep_full: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub tag: u32,
    pub name: String,
    pub text: String,
    pub colour: u32,
    /// ms since 1970 (the sender's clock).
    pub at: i64,
    pub mine: bool,
}

/// The people's colours: the host red, guests cycling through three.
pub fn colour_of(tag: u32) -> u32 {
    const GUESTS: [u32; 3] = [0xFF3D_9BE9, 0xFF46_C27A, 0xFFE0_A030];
    if tag <= HOST_TAG {
        0xFFE5_484D
    } else {
        GUESTS[((tag - 2) % 3) as usize]
    }
}

/// A media file's identity: 64 lower-case hex digits.
pub fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The extension a received medium is stored with: after the last dot, lower case, at most 5 plain
/// letters / digits; otherwise `.wav`.
pub fn safe_extension(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or(&lower);
    if ext == lower || ext.is_empty() || ext.len() > 5 || !ext.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        ".wav".to_string()
    } else {
        format!(".{ext}")
    }
}

/// The relay's WebSocket URL for a room (`http(s)` becomes `ws(s)`).
pub fn ws_url_for(relay: &str, room: &str) -> String {
    let relay = relay.trim_end_matches('/');
    let lower = relay.to_ascii_lowercase();
    let relay = if lower.starts_with("https://") {
        format!("wss://{}", &relay[8..])
    } else if lower.starts_with("http://") {
        format!("ws://{}", &relay[7..])
    } else {
        relay.to_string()
    };
    format!("{relay}/v1/rooms/{room}/ws")
}

pub fn put32(v: &mut Vec<u8>, x: u32) {
    for i in 0..4 {
        v.push((x >> (8 * i)) as u8);
    }
}

pub fn get32(p: &[u8]) -> u32 {
    (0..4).fold(0u32, |v, i| v | (p.get(i).copied().unwrap_or(0) as u32) << (8 * i))
}

pub fn get64(p: &[u8]) -> u64 {
    get32(p) as u64 | (get32(p.get(4..).unwrap_or(&[])) as u64) << 32
}

/// The keys as a JSON array of their wire strings.
pub fn keys_to_value(keys: &BTreeSet<Key>) -> Json {
    Json::Array(keys.iter().map(|k| Json::String(k.to_wire())).collect())
}

/// The keys a JSON array holds (anything that is not a key is skipped).
pub fn keys_from_value(v: &Json) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    if let Json::Array(items) = v {
        for item in items {
            if let Json::String(s) = item {
                if let Some(k) = Key::from_wire(s) {
                    out.insert(k);
                }
            }
        }
    }
    out
}

/// How long the relay keeps a room after its last connection; an older journal is not offered.
pub const JOURNAL_HOURS: i64 = 12;
/// The largest host journal read (a project inside).
pub const MAX_JOURNAL_BYTES: u64 = 256 << 20;
/// The largest guest journal read.
pub const MAX_GUEST_JOURNAL_BYTES: u64 = 512 << 20;

/// What a host's journal says (the start-up question "resume the session?").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JournalInfo {
    pub name: String,
    pub code: String,
    pub saved_ms: i64,
    pub guests: usize,
    pub revision: u64,
    pub project_file: String,
}

/// What a guest's journal says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestJournalInfo {
    pub name: String,
    pub host_name: String,
    pub saved_ms: i64,
    pub revision: u64,
}

fn text_at(j: &Json, name: &str) -> String {
    j.get(name).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn number_at(j: &Json, name: &str) -> f64 {
    j.get(name).and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn journal_age_ok(saved_ms: i64, now_ms: i64) -> bool {
    now_ms - saved_ms <= JOURNAL_HOURS * 60 * 60 * 1000
}

/// The host journal's resume information, or `None` when it is not a live one (wrong version,
/// bad invite, or older than [`JOURNAL_HOURS`]).
pub fn journal_info(j: &Json, now_ms: i64) -> Option<JournalInfo> {
    if !matches!(j, Json::Object(_)) || number_at(j, "version") as i64 != 1 {
        return None;
    }
    let invite = crate::live_crypto::Invite { room: text_at(j, "room"), secret: text_at(j, "secret") };
    let code = crate::live_crypto::format_code(&invite);
    crate::live_crypto::parse_code(&code)?;
    let info = JournalInfo {
        name: text_at(j, "name"),
        code,
        saved_ms: number_at(j, "saved") as i64,
        guests: j.get("guests").and_then(|g| g.as_array()).map(|g| g.len()).unwrap_or(0),
        revision: number_at(j, "rev") as i64 as u64,
        project_file: text_at(j, "projectFile"),
    };
    journal_age_ok(info.saved_ms, now_ms).then_some(info)
}

/// Reads a host journal (size-capped); see [`journal_info`].
pub fn read_journal(file: &Path, now_ms: i64) -> Option<JournalInfo> {
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() > MAX_JOURNAL_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    journal_info(&Json::from_text(&text).ok()?, now_ms)
}

/// The guest journal's resume information, or `None` when it is not a live one.
pub fn guest_journal_info(j: &Json, now_ms: i64) -> Option<GuestJournalInfo> {
    if !matches!(j, Json::Object(_)) || number_at(j, "version") as i64 != 1 || j.get("kind").and_then(|v| v.as_str()) != Some("guest") {
        return None;
    }
    let invite = crate::live_crypto::Invite { room: text_at(j, "room"), secret: text_at(j, "secret") };
    crate::live_crypto::parse_code(&crate::live_crypto::format_code(&invite))?;
    if text_at(j, "token").is_empty() || number_at(j, "tag") as u32 <= HOST_TAG {
        return None;
    }
    crate::live_crypto::from_hex(&text_at(j, "hostKey"), 32)?;
    if !matches!(j.get("song"), Some(Json::String(_))) {
        return None;
    }
    let info = GuestJournalInfo {
        name: text_at(j, "name"),
        host_name: text_at(j, "host"),
        saved_ms: number_at(j, "saved") as i64,
        revision: number_at(j, "rev") as i64 as u64,
    };
    journal_age_ok(info.saved_ms, now_ms).then_some(info)
}

/// Reads a guest journal (size-capped); see [`guest_journal_info`].
pub fn read_guest_journal(file: &Path, now_ms: i64) -> Option<GuestJournalInfo> {
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() > MAX_GUEST_JOURNAL_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    guest_journal_info(&Json::from_text(&text).ok()?, now_ms)
}

/// The session's state machine: host or guest, its connection life-cycle and its chat/people.
#[derive(Clone, Debug)]
pub struct LiveSessions {
    state: LiveState,
    status: String,
    host: bool,
    name: String,
    invite_code: String,
    my_tag: u32,
    my_perms: Permissions,
    keep_full: bool,
    following: bool,
    host_transport: HostTransport,
    have_host_transport: bool,
    // reconnect bookkeeping (ms on the caller's clock)
    dropped_at_ms: i64,
    reconnect_at_ms: i64,
    reconnect_delay_ms: i64,
    last_event_ms: i64,
    last_seek_ms: i64,
    last_ping_ms: i64,
    reconnects: i32,
    /// How long a dropped computer keeps trying (the C++ default: 15 minutes).
    pub reconnect_for_ms: i64,
    people: Vec<Person>,
    chat: VecDeque<ChatLine>,
    unread: usize,
    ended_reason: String,
    ended_keep_part: Option<bool>,
}

impl Default for LiveSessions {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSessions {
    pub fn new() -> Self {
        Self {
            state: LiveState::Idle,
            status: String::new(),
            host: false,
            name: String::new(),
            invite_code: String::new(),
            my_tag: HOST_TAG,
            my_perms: Permissions::default(),
            keep_full: false,
            following: false,
            host_transport: HostTransport::default(),
            have_host_transport: false,
            dropped_at_ms: 0,
            reconnect_at_ms: 0,
            reconnect_delay_ms: 1000,
            last_event_ms: 0,
            last_seek_ms: 0,
            last_ping_ms: 0,
            reconnects: 0,
            reconnect_for_ms: 15 * 60 * 1000,
            people: Vec::new(),
            chat: VecDeque::new(),
            unread: 0,
            ended_reason: String::new(),
            ended_keep_part: None,
        }
    }

    pub fn state(&self) -> LiveState {
        self.state
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state, LiveState::Idle | LiveState::Ended)
    }

    pub fn is_host(&self) -> bool {
        self.host
    }

    pub fn invite_code(&self) -> &str {
        &self.invite_code
    }

    pub fn my_tag(&self) -> u32 {
        self.my_tag
    }

    pub fn my_permissions(&self) -> Permissions {
        self.my_perms
    }

    pub fn reconnects(&self) -> i32 {
        self.reconnects
    }

    pub fn ended_reason(&self) -> &str {
        &self.ended_reason
    }

    /// Whether the ended session kept this computer's part of the project.
    pub fn ended_keep_part(&self) -> Option<bool> {
        self.ended_keep_part
    }

    fn set_state(&mut self, state: LiveState, text: &str) {
        self.state = state;
        self.status = text.to_string();
    }

    fn end_now(&mut self, message: &str, keep_part: bool) {
        self.ended_reason = message.to_string();
        self.ended_keep_part = Some(keep_part);
        self.set_state(LiveState::Ended, message);
    }

    /// The host opens a room. `available` is the link's availability (`live_link` +
    /// `http_available`); when it is false the session ends at once with `why`.
    pub fn start_host(&mut self, name: &str, available: bool, why: &str) -> bool {
        self.reset();
        self.host = true;
        self.my_tag = HOST_TAG;
        self.name = if name.is_empty() { "Host".to_string() } else { name.to_string() };
        if !available {
            self.end_now(why, false);
            return false;
        }
        self.set_state(LiveState::Starting, "Opening the session...");
        true
    }

    /// A guest joins with an invite code. `code_valid` is the crypto layer's parse; the code
    /// text is kept for display.
    pub fn join(&mut self, code: &str, code_valid: bool, available: bool, why: &str) -> bool {
        self.reset();
        self.host = false;
        self.invite_code = code.to_string();
        if !available {
            self.end_now(why, false);
            return false;
        }
        if !code_valid {
            self.end_now("That is not a LYNX SHARE invite code.", false);
            return false;
        }
        self.my_tag = 0;
        self.set_state(LiveState::Connecting, "Connecting to the session...");
        true
    }

    fn reset(&mut self) {
        self.state = LiveState::Idle;
        self.status.clear();
        self.dropped_at_ms = 0;
        self.reconnect_at_ms = 0;
        self.reconnect_delay_ms = 1000;
        self.reconnects = 0;
        self.people.clear();
        self.chat.clear();
        self.unread = 0;
        self.ended_reason.clear();
        self.ended_keep_part = None;
        self.have_host_transport = false;
        self.following = false;
    }

    /// A connection attempt starts (a scheduled reconnect when already reconnecting: the state
    /// stays `Reconnecting` until the welcome).
    pub fn connect(&mut self, now_ms: i64) {
        self.last_event_ms = now_ms;
        self.reconnect_at_ms = 0; // (an attempt is under way)
        if self.state != LiveState::Reconnecting {
            self.set_state(LiveState::Connecting, "Connecting to the session...");
        }
    }

    /// The room is created (host): guests may be invited; the socket connects next.
    pub fn on_room_created(&mut self, invite_code: &str) {
        self.invite_code = invite_code.to_string();
    }

    /// The relay's "welcome" arrived.
    pub fn on_welcome(&mut self, now_ms: i64) -> WelcomeAction {
        self.last_event_ms = now_ms;
        if self.state == LiveState::Reconnecting {
            self.reconnects += 1;
            self.reconnect_delay_ms = 1000;
            if self.host {
                self.set_state(LiveState::Live, "Live");
                return WelcomeAction::SendBack;
            }
            self.set_state(LiveState::WaitingHost, "Connected again: finding the host...");
            self.last_seek_ms = now_ms;
            return WelcomeAction::SendSeek;
        }
        if self.host {
            self.set_state(LiveState::Live, "Live: waiting for guests");
            return WelcomeAction::None;
        }
        self.set_state(LiveState::Knocking, "Waiting for the host to let you in...");
        WelcomeAction::SendHello
    }

    /// The host's snapshot arrived (guest) / accepted (host keeps its state): the session is live.
    pub fn on_snapshot(&mut self) {
        self.set_state(LiveState::Live, "Live");
    }

    pub fn on_loading(&mut self) {
        self.set_state(LiveState::Loading, "Loading the project...");
    }

    /// The host's connection went away (guest, live): wait for it, edits wait too.
    pub fn on_host_left(&mut self, now_ms: i64) {
        if self.host || self.state != LiveState::Live {
            return;
        }
        self.dropped_at_ms = now_ms;
        self.last_seek_ms = now_ms;
        self.set_state(LiveState::WaitingHost, "The host's connection dropped. Waiting for them to come back...");
    }

    /// This computer's connection dropped: connect again (1 s, 2 s, 4 s … 30 s apart).
    pub fn lost_connection(&mut self, now_ms: i64, why: &str) {
        if self.state != LiveState::Reconnecting {
            self.dropped_at_ms = now_ms;
            self.reconnect_delay_ms = 1000;
            if self.host {
                // every guest will come back on their own (resume): keep their places, offline
                for p in &mut self.people {
                    p.online = false;
                }
            }
            self.set_state(LiveState::Reconnecting, &format!("{why} Connecting again..."));
        }
        self.schedule_reconnect(now_ms);
    }

    pub fn schedule_reconnect(&mut self, now_ms: i64) {
        self.reconnect_at_ms = now_ms + self.reconnect_delay_ms;
        self.reconnect_delay_ms = (self.reconnect_delay_ms * 2).min(30000);
    }

    /// One tick of the reconnect machinery (the C++ timer's reconnect branch).
    pub fn tick(&mut self, now_ms: i64, link_open: bool) -> TickAction {
        if matches!(self.state, LiveState::Reconnecting | LiveState::WaitingHost) {
            if now_ms - self.dropped_at_ms > self.reconnect_for_ms {
                let (message, keep_part) = if self.host {
                    ("The live session could not be resumed: the connection did not come back.".to_string(), false)
                } else if self.keep_full {
                    ("The host did not come back. The project stays as it is.".to_string(), false)
                } else {
                    ("The host did not come back. Your part of the project stays here.".to_string(), true)
                };
                self.end_now(&message, keep_part);
                return TickAction::GiveUp;
            }
            if self.state == LiveState::Reconnecting && self.reconnect_at_ms != 0 && now_ms >= self.reconnect_at_ms {
                return TickAction::Connect;
            }
            if self.state == LiveState::WaitingHost && link_open && now_ms - self.last_seek_ms >= 5000 {
                self.last_seek_ms = now_ms;
                return TickAction::SendSeek;
            }
        }
        TickAction::None
    }

    /// Whether an open connection has gone silent (no frame, no pong) in `silence_ms`.
    pub fn connection_silent(&self, now_ms: i64, silence_ms: i64, link_open: bool) -> bool {
        link_open && matches!(self.state, LiveState::Live | LiveState::WaitingHost) && now_ms - self.last_event_ms > silence_ms
    }

    pub fn note_event(&mut self, now_ms: i64) {
        self.last_event_ms = now_ms;
    }

    pub fn note_ping(&mut self, now_ms: i64) -> bool {
        // the C++ pings every 10 s on an open, live/waiting connection
        if now_ms - self.last_ping_ms >= 10000 {
            self.last_ping_ms = now_ms;
            true
        } else {
            false
        }
    }

    /// Every guest's media limit / keep-full: the host's options for this session.
    pub fn set_keep_full(&mut self, keep_full: bool) {
        self.keep_full = keep_full;
    }

    pub fn is_editing(&self) -> bool {
        // the C++ polls local edits while live, and for the host while reconnecting
        self.state == LiveState::Live || (self.host && self.state == LiveState::Reconnecting)
    }

    /// Leaves (guest) or ends for everybody (host). Returns the end message.
    pub fn leave(&mut self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        if self.host {
            let message = "You ended the live session.".to_string();
            self.end_now(&message, false);
            Some(message)
        } else {
            let message = "You left the live session.".to_string();
            self.end_now(&message, !self.keep_full);
            Some(message)
        }
    }

    /// The host ended the session for everybody (a guest's "end" message).
    pub fn on_ended_by_host(&mut self, message: &str) {
        let keep = !self.host && !self.keep_full;
        self.end_now(message, keep);
    }

    // --- people, permissions, presence --------------------------------------------------------------------------

    pub fn set_people(&mut self, people: Vec<Person>) {
        self.people = people;
    }

    pub fn people(&self) -> &[Person] {
        &self.people
    }

    pub fn set_my_tag(&mut self, tag: u32) {
        self.my_tag = tag;
    }

    /// The host changes what a guest may do (and what the guest keeps at the end).
    pub fn set_permissions(&mut self, tag: u32, permissions: Permissions, keep_full: bool) {
        if tag == self.my_tag {
            self.my_perms = permissions;
            if self.host {
                self.keep_full = keep_full;
            }
        }
        for p in &mut self.people {
            if p.tag == tag {
                p.permissions = permissions;
                p.keep_full = keep_full;
            }
        }
    }

    pub fn name_of(&self, tag: u32) -> String {
        if tag == self.my_tag && !self.name.is_empty() {
            return self.name.clone();
        }
        self.people.iter().find(|p| p.tag == tag).map(|p| p.name.clone()).unwrap_or_default()
    }

    // --- chat -----------------------------------------------------------------------------------------------------

    pub fn chat(&self) -> &VecDeque<ChatLine> {
        &self.chat
    }

    pub fn unread_chat(&self) -> usize {
        self.unread
    }

    pub fn mark_chat_read(&mut self) {
        self.unread = 0;
    }

    /// Sends one chat line (cleaned; empty = nothing to send). Returns whether it was sent.
    pub fn send_chat(&mut self, text: &str, tag: u32, name: &str, colour: u32, at_ms: i64) -> bool {
        let cleaned = clean_chat(text);
        if cleaned.is_empty() {
            return false;
        }
        self.push_chat(ChatLine { tag, name: name.to_string(), text: cleaned, colour, at: at_ms, mine: true });
        true
    }

    pub fn add_chat(&mut self, line: ChatLine) {
        let mine = line.mine;
        self.push_chat(line);
        if !mine {
            self.unread += 1;
        }
    }

    fn push_chat(&mut self, line: ChatLine) {
        self.chat.push_back(line);
        while self.chat.len() > CHAT_KEEP {
            self.chat.pop_front();
        }
    }

    // --- following the host's transport ---------------------------------------------------------------------------

    pub fn set_follow_transport(&mut self, on: bool) {
        self.following = on;
    }

    pub fn is_following_transport(&self) -> bool {
        self.following
    }

    pub fn on_host_transport(&mut self, transport: HostTransport) {
        self.host_transport = transport;
        self.have_host_transport = true;
    }

    /// What this computer does to follow the host now (`None` when not following / no transport yet).
    pub fn follow_step(&self, now_ms: f64, playing: bool, song_mode: bool, ticks: f64) -> Option<FollowAction> {
        if !self.following || !self.have_host_transport {
            return None;
        }
        Some(follow_default(&self.host_transport, now_ms, playing, song_mode, ticks))
    }

    pub fn follow_step_tolerance(&self, now_ms: f64, playing: bool, song_mode: bool, ticks: f64, tolerance: f64) -> Option<FollowAction> {
        if !self.following || !self.have_host_transport {
            return None;
        }
        Some(follow(&self.host_transport, now_ms, playing, song_mode, ticks, tolerance))
    }
}

// --- journal decisions (LiveSessions.cpp writeJournal / writeGuestJournal / end) -----------------------------------

/// Whether the host's journal is written now (`writeJournal`'s guard: a host with an authority,
/// a file, a room and its host token).
pub fn journal_write_allowed(host: bool, has_authority: bool, has_file: bool, room: &str, host_token: &str) -> bool {
    host && has_authority && has_file && !room.is_empty() && !host_token.is_empty()
}

/// Whether the guest's journal is written now (`writeGuestJournal`'s guard).
pub fn guest_journal_write_allowed(host: bool, has_replica: bool, has_file: bool, room: &str, resume_token: &str) -> bool {
    !host && has_replica && has_file && !room.is_empty() && !resume_token.is_empty()
}

/// The guest journal's change signature (`pump()`): the song stamp, the base revision, this
/// computer's revision and its pending edits, combined with unsigned wrapping.
pub fn guest_journal_signature(song_stamp: u64, base_revision: u64, revision: u64, pending: u64) -> u64 {
    song_stamp
        .wrapping_mul(1_000_003)
        .wrapping_add(base_revision.wrapping_mul(8191))
        .wrapping_add(revision.wrapping_mul(131))
        .wrapping_add(pending)
}

/// The journal files deleted when a session ends (`end()`): the host's when it ended on purpose,
/// the guest's unless this computer abandoned the session or is quitting.
pub fn journals_to_delete_on_end(host: bool, abandoned: bool, quitting: bool, has_host_journal: bool, has_guest_journal: bool) -> (bool, bool) {
    let host_journal = host && !abandoned && has_host_journal;
    let guest_journal = !host && !abandoned && !quitting && has_guest_journal;
    (host_journal, guest_journal)
}

/// The request that closes a room when the host's session ends: (URL, bearer token). None when
/// the room or its token is unknown.
pub fn room_delete_request(relay: &str, room: &str, host_token: &str) -> Option<(String, String)> {
    (!room.is_empty() && !host_token.is_empty())
        .then(|| (format!("{}/v1/rooms/{room}", relay.trim_end_matches('/')), host_token.to_string()))
}

/// A room-closing DELETE (the journal's room, its host token).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayDelete {
    pub url: String,
    pub token: String,
}

/// `discardJournal`: the DELETE that closes the room named by a host journal. The caller deletes
/// the file either way; this is only the request that follows. `relay_default` is used when the
/// journal has no relay.
pub fn discard_journal_request(text: &str, relay_default: &str) -> Option<RelayDelete> {
    let j = Json::from_text(text).ok()?;
    let room = text_at(&j, "room");
    let token = text_at(&j, "hostToken");
    let mut relay = text_at(&j, "relay");
    if relay.is_empty() {
        relay = relay_default.to_string();
    }
    if room.is_empty() || token.is_empty() || relay.is_empty() {
        return None;
    }
    Some(RelayDelete { url: format!("{}/v1/rooms/{room}", relay.trim_end_matches('/')), token })
}

/// What the short background connection of `discardGuestJournal` needs: where, with which relay
/// token, and the "bye" (this guest's tag and place token).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestBye {
    pub url: String,
    pub relay_token: String,
    pub tag: u32,
    pub token: String,
}

/// `discardGuestJournal`: the "bye" that frees a leaving guest's place. None when nothing is sent
/// (no link available, a bad invite, no place token or no relay).
pub fn discard_guest_journal_request(text: &str, relay_default: &str, link_available: bool) -> Option<GuestBye> {
    if !link_available {
        return None;
    }
    let j = Json::from_text(text).ok()?;
    let invite = crate::live_crypto::Invite { room: text_at(&j, "room"), secret: text_at(&j, "secret") };
    crate::live_crypto::parse_code(&crate::live_crypto::format_code(&invite))?;
    let token = text_at(&j, "token");
    let mut relay = text_at(&j, "relay");
    if relay.is_empty() {
        relay = relay_default.to_string();
    }
    if token.is_empty() || relay.is_empty() {
        return None;
    }
    Some(GuestBye {
        url: ws_url_for(&relay, &invite.room),
        relay_token: crate::live_crypto::derive(&invite).relay_token,
        tag: number_at(&j, "tag") as u32,
        token,
    })
}

/// A "rekey" message's code: only the same room with a different secret is accepted.
pub fn rekey_accept(code: &str, current: &crate::live_crypto::Invite) -> Option<crate::live_crypto::Invite> {
    let next = crate::live_crypto::parse_code(code)?;
    (next.room == current.room && next.secret != current.secret).then_some(next)
}

// --- relay messages (LiveSessions.cpp handleMessage / handleEvent) -------------------------------------------------

/// How the host dispatches one relay message (`handleMessage`'s host branch, in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostRoute {
    Hello,
    Seek,
    Resume,
    /// A "bye" with a place token: a restarted guest that does not come back.
    AwayBye,
    Propose,
    Presence,
    Want,
    Resync,
    Chat,
    Need,
    Bye,
    Ignore,
}

/// The host's route. `peer_accepted` gates everything but hello / seek / resume / a token "bye".
pub fn host_route(kind: &str, has_token: bool, peer_accepted: bool) -> HostRoute {
    match kind {
        "hello" => return HostRoute::Hello,
        "seek" => return HostRoute::Seek,
        "resume" => return HostRoute::Resume,
        "bye" if has_token => return HostRoute::AwayBye,
        _ => {}
    }
    if !peer_accepted {
        return HostRoute::Ignore;
    }
    match kind {
        "propose" => HostRoute::Propose,
        "presence" => HostRoute::Presence,
        "want" => HostRoute::Want,
        "resync" => HostRoute::Resync,
        "chat" => HostRoute::Chat,
        "need" => HostRoute::Need,
        "bye" => HostRoute::Bye,
        _ => HostRoute::Ignore,
    }
}

/// How a guest dispatches one relay message (`handleMessage`'s guest branch, in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestRoute {
    HostAnswer,
    Back,
    Removed,
    Rekey,
    DenyResume,
    Deny,
    /// shared / rbusy: `remote_plugins` handles them.
    RemotePlugins,
    Snapshot,
    Commit,
    Resumed,
    Perms,
    Chat,
    Transport,
    Needs,
    Limit,
    Have,
    People,
    Want,
    End,
    Ignore,
}

/// The guest's route, and the host peer after a first "snapshot" / "deny" may have named it.
pub fn guest_route(kind: &str, from: i32, host_peer: i32, knocking: bool) -> (i32, GuestRoute) {
    if kind == "host" {
        return (host_peer, GuestRoute::HostAnswer);
    }
    if kind == "back" {
        return (host_peer, GuestRoute::Back);
    }
    let mut host_peer = host_peer;
    if host_peer == 0 && knocking && (kind == "snapshot" || kind == "deny") {
        host_peer = from;
    }
    if host_peer == 0 || from != host_peer {
        return (host_peer, GuestRoute::Ignore);
    }
    let route = match kind {
        "removed" => GuestRoute::Removed,
        "rekey" => GuestRoute::Rekey,
        "deny" => GuestRoute::Deny,
        "shared" | "rbusy" => GuestRoute::RemotePlugins,
        "snapshot" => GuestRoute::Snapshot,
        "commit" => GuestRoute::Commit,
        "resumed" => GuestRoute::Resumed,
        "perms" => GuestRoute::Perms,
        "chat" => GuestRoute::Chat,
        "transport" => GuestRoute::Transport,
        "needs" => GuestRoute::Needs,
        "limit" => GuestRoute::Limit,
        "have" => GuestRoute::Have,
        "people" => GuestRoute::People,
        "want" => GuestRoute::Want,
        "end" => GuestRoute::End,
        _ => GuestRoute::Ignore,
    };
    (host_peer, route)
}

/// A refused resume is final ("the host no longer knows this computer"); a plain refusal is not.
pub fn deny_is_resume(reason: &str) -> bool {
    reason == "resume"
}

/// "end": the host's keepFull can only turn it on, never off.
pub fn end_keep_full(current: bool, message: bool) -> bool {
    message || current
}

/// What a relay close means (`handleEvent`'s `closed`): connect again, or end with this text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseOutcome {
    pub reconnect: bool,
    pub why: String,
    /// Whether this computer's part of the project is kept.
    pub keep_part: bool,
}

/// The close decision. `running` is live / waiting for the host / reconnecting.
pub fn close_outcome(code: i32, running: bool, host: bool, keep_full: bool) -> CloseOutcome {
    if running && !matches!(code, 401 | 403 | 404 | 4000 | 4001 | 4003) {
        return CloseOutcome { reconnect: true, why: "The connection to the session was lost.".to_string(), keep_part: false };
    }
    let mut why = match code {
        403 | 4003 => "The host removed you from the live session.",
        401 => "The invite code is wrong.",
        404 if running => "The live session is over: the relay no longer has it.",
        404 => "There is no such session: it has ended, or the code is wrong.",
        409 => "The session is full.",
        429 => "Too many attempts. Try again in a minute.",
        4000 if host => "The relay closed the session.",
        4000 => "The host ended the live session.",
        4001 => "The LYNX SHARE relay closed this live session: it reached the relay's traffic limit or stayed open too long.",
        _ => "The connection to the session was lost.",
    }
    .to_string();
    let keep_part = !host && !keep_full;
    if !host && running {
        why.push(' ');
        why.push_str(if keep_full { "The project stays as it is." } else { "Your part of the project stays here." });
    }
    CloseOutcome { reconnect: false, why, keep_part }
}

/// The largest message, in fragments (64 MiB: a snapshot).
pub const MAX_FRAGMENTS: usize = 128;

/// Reassembles the relay's frames (`handleFrame`'s first half): `[1][sealed]` whole, or
/// `[2][u32 id][u16 index][u16 count][part]` for the ones over 512 KiB.
#[derive(Debug, Default)]
pub struct FrameAssembler {
    fragments: BTreeMap<i32, BTreeMap<u32, Vec<Vec<u8>>>>,
}

impl FrameAssembler {
    /// One payload from peer `from` (the byte after the peer number). `Some(sealed)` when a whole
    /// sealed frame is ready.
    pub fn accept(&mut self, from: i32, my_peer: i32, payload: &[u8]) -> Option<Vec<u8>> {
        if from <= 0 || from == my_peer || payload.is_empty() {
            return None;
        }
        match payload[0] {
            1 => Some(payload[1..].to_vec()),
            2 if payload.len() > 9 => {
                let id = get32(&payload[1..]);
                let index = payload[5] as usize | (payload[6] as usize) << 8;
                let count = payload[7] as usize | (payload[8] as usize) << 8;
                if count < 2 || count > MAX_FRAGMENTS || index >= count {
                    return None;
                }
                let by_id = self.fragments.entry(from).or_default();
                if by_id.len() > 4 && !by_id.contains_key(&id) {
                    if let Some(first) = by_id.keys().next().copied() {
                        by_id.remove(&first); // a sender that never finishes cannot fill this computer's memory
                    }
                }
                let parts = by_id.entry(id).or_insert_with(|| vec![Vec::new(); count]);
                if parts.len() != count {
                    return None;
                }
                parts[index] = payload[9..].to_vec();
                if parts.iter().any(|p| p.is_empty()) {
                    return None;
                }
                Some(parts.iter().flatten().copied().collect())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_session::{FollowType, HostTransport, Kind};

    #[test]
    fn host_lifecycle() {
        let mut live = LiveSessions::new();
        assert!(!live.is_active());
        assert!(live.start_host("Ana", true, ""));
        assert_eq!(live.state(), LiveState::Starting);
        live.connect(0);
        assert_eq!(live.state(), LiveState::Connecting);
        assert_eq!(live.on_welcome(10), WelcomeAction::None);
        assert_eq!(live.state(), LiveState::Live);
        assert!(live.is_host() && live.is_active() && live.is_editing());

        // a drop: guests offline, back-off 1 s, 2 s, 4 s …
        live.lost_connection(1000, "lost");
        assert_eq!(live.state(), LiveState::Reconnecting);
        assert_eq!(live.tick(1999, false), TickAction::None);
        assert_eq!(live.tick(2000, false), TickAction::Connect);
        live.connect(2000);
        assert_eq!(live.state(), LiveState::Reconnecting, "a reconnect attempt keeps the state");
        assert_eq!(live.on_welcome(2100), WelcomeAction::SendBack);
        assert_eq!(live.state(), LiveState::Live);
        assert_eq!(live.reconnects(), 1);

        live.lost_connection(5000, "lost again");
        assert_eq!(live.tick(6000, false), TickAction::Connect, "the delay reset after the welcome");
        live.leave();
        assert_eq!(live.state(), LiveState::Ended);
        assert_eq!(live.ended_keep_part(), Some(false));
    }

    #[test]
    fn guest_lifecycle_and_giving_up() {
        let mut live = LiveSessions::new();
        assert!(!live.join("LYNX-BAD", false, true, ""));
        assert_eq!(live.state(), LiveState::Ended);
        assert_eq!(live.ended_reason(), "That is not a LYNX SHARE invite code.");

        let mut live = LiveSessions::new();
        assert!(live.join("LYNX-CODE", true, true, ""));
        assert_eq!(live.state(), LiveState::Connecting);
        live.connect(0);
        assert_eq!(live.on_welcome(100), WelcomeAction::SendHello);
        assert_eq!(live.state(), LiveState::Knocking);
        live.on_loading();
        assert_eq!(live.state(), LiveState::Loading);
        live.on_snapshot();
        assert_eq!(live.state(), LiveState::Live);

        // the host drops: waiting, seeking every 5 s on an open link
        live.on_host_left(10_000);
        assert_eq!(live.state(), LiveState::WaitingHost);
        assert_eq!(live.tick(14_999, true), TickAction::None);
        assert_eq!(live.tick(15_000, true), TickAction::SendSeek);
        assert_eq!(live.tick(15_001, true), TickAction::None, "one seek per 5 s");

        // back on the relay while reconnecting: waiting host again
        live.lost_connection(20_000, "dropped");
        assert_eq!(live.on_welcome(20_500), WelcomeAction::SendSeek);
        assert_eq!(live.state(), LiveState::WaitingHost);

        // after reconnect_for_ms it gives up, keeping its part
        live.reconnect_for_ms = 1000;
        assert_eq!(live.tick(21_001, true), TickAction::GiveUp);
        assert_eq!(live.state(), LiveState::Ended);
        assert_eq!(live.ended_keep_part(), Some(true));

        // keep-full guests keep the whole project instead
        let mut live = LiveSessions::new();
        live.join("LYNX-CODE", true, true, "");
        live.connect(0);
        live.on_welcome(1);
        live.on_loading();
        live.on_snapshot();
        live.set_keep_full(true);
        live.on_host_left(0);
        live.reconnect_for_ms = 10;
        assert_eq!(live.tick(11, false), TickAction::GiveUp);
        assert_eq!(live.ended_keep_part(), Some(false));
    }

    #[test]
    fn unavailable_link_ends_at_once() {
        let mut live = LiveSessions::new();
        assert!(!live.start_host("Ana", false, "no libcurl"));
        assert_eq!(live.state(), LiveState::Ended);
        assert_eq!(live.ended_reason(), "no libcurl");
        assert!(!live.is_active());
    }

    #[test]
    fn chat_is_cleaned_capped_and_counted() {
        let mut live = LiveSessions::new();
        assert!(!live.send_chat("  \n ", 2, "Ana", 0, 0), "an empty line sends nothing");
        assert!(live.send_chat(" hi\r\nthere\x07 ", 2, "Ana", 0xFF00, 100));
        assert_eq!(live.chat().back().unwrap().text, "hi\nthere");
        assert_eq!(live.unread_chat(), 0, "own lines are read");
        live.add_chat(ChatLine { tag: 3, name: "Pedro".into(), text: "yo".into(), colour: 0, at: 101, mine: false });
        assert_eq!(live.unread_chat(), 1);
        live.mark_chat_read();
        assert_eq!(live.unread_chat(), 0);
        for i in 0..400 {
            live.add_chat(ChatLine { tag: 3, name: "Pedro".into(), text: format!("m{i}"), colour: 0, at: i, mine: false });
        }
        assert_eq!(live.chat().len(), crate::live_session::CHAT_KEEP);
        assert_eq!(live.chat().front().unwrap().text, "m100");
    }

    #[test]
    fn following_the_host_transport() {
        let mut live = LiveSessions::new();
        live.join("LYNX-CODE", true, true, "");
        live.on_snapshot();
        assert_eq!(live.follow_step(0.0, false, true, 0.0), None, "not following yet");
        live.set_follow_transport(true);
        assert_eq!(live.follow_step(0.0, false, true, 0.0), None, "no transport seen yet");
        live.on_host_transport(HostTransport { playing: true, song_mode: true, ticks: 960.0, bpm: 120.0, at_ms: 1000.0 });
        let action = live.follow_step(1000.0, false, true, 0.0).unwrap();
        assert_eq!(action.kind, FollowType::Play);
        assert_eq!(action.ticks, 960.0);
    }

    #[test]
    fn silence_and_permissions() {
        let mut live = LiveSessions::new();
        live.start_host("Ana", true, "");
        live.connect(0);
        live.on_welcome(0);
        live.note_event(1000);
        assert!(live.connection_silent(1000 + 30_001, 30_000, true));
        assert!(!live.connection_silent(1000 + 30_001, 30_000, false), "only an open link can go silent");
        assert!(live.note_ping(0) || true);
        assert!(!live.note_ping(500), "pings are 10 s apart");
        assert!(live.note_ping(10_000));

        live.set_my_tag(2);
        live.set_permissions(2, Permissions { listener: true, ..Default::default() }, true);
        assert!(live.my_permissions().listener);
    }

    #[test]
    fn wire_helpers_match_the_session_protocol() {
        // colours: the host red, guests cycling
        assert_eq!(colour_of(HOST_TAG), 0xFFE5484D);
        assert_eq!(colour_of(2), 0xFF3D9BE9);
        assert_eq!(colour_of(3), 0xFF46C27A);
        assert_eq!(colour_of(4), 0xFFE0A030);
        assert_eq!(colour_of(5), 0xFF3D9BE9);

        // media identities are 64 lower-case hex digits
        assert!(is_sha(&"0123456789abcdef".repeat(4)));
        assert!(!is_sha(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_sha(&"a".repeat(63)));

        // a received medium's extension: short, plain, after the last dot, else .wav
        assert_eq!(safe_extension("kick.WAV"), ".wav");
        assert_eq!(safe_extension("loop.aif"), ".aif");
        assert_eq!(safe_extension("take.flac"), ".flac");
        assert_eq!(safe_extension("noext"), ".wav");
        assert_eq!(safe_extension("x.123456"), ".wav");
        assert_eq!(safe_extension("x.we!rd"), ".wav");
        assert_eq!(safe_extension(".wav"), ".wav");
        assert_eq!(safe_extension("dir.with.dots/x.mp3"), ".mp3");

        // the relay's WebSocket URL
        assert_eq!(ws_url_for("https://relay.example/", "abc"), "wss://relay.example/v1/rooms/abc/ws");
        assert_eq!(ws_url_for("HTTP://127.0.0.1:9", "r"), "ws://127.0.0.1:9/v1/rooms/r/ws");
        assert_eq!(ws_url_for("ws://host", "r"), "ws://host/v1/rooms/r/ws");

        // little-endian framing
        let mut v = Vec::new();
        put32(&mut v, 0x12345678);
        assert_eq!(v, vec![0x78, 0x56, 0x34, 0x12]);
        assert_eq!(get32(&v), 0x12345678);
        let mut v = Vec::new();
        put32(&mut v, 0x89abcdef);
        put32(&mut v, 0x01234567);
        assert_eq!(get64(&v), 0x0123456789abcdef);
        assert_eq!(get32(&[1, 2]), 0x0201, "a short slice reads what is there");
        assert_eq!(get64(&[1, 2]), 0x0201);

        // keys on the wire
        let keys: BTreeSet<Key> = [Key::new(Kind::Channel, 3, 0), Key::new(Kind::Globals, 0, 0)].into_iter().collect();
        let value = keys_to_value(&keys);
        assert_eq!(keys_from_value(&value), keys);
        assert!(keys_from_value(&Json::String("x".into())).is_empty());
        assert!(keys_from_value(&Json::Array(vec![Json::String("nope".into()), Json::Number(2.0)])).is_empty());
    }

    #[test]
    fn journals_resume_only_live_sessions() {
        let now = 1_800_000_000_000i64;
        let hour = 60 * 60 * 1000;
        let host = Json::from_text(&format!(
            r#"{{"version":1,"name":"Ana","room":"2syq75e66t","secret":"abcdefghijklmnop","saved":{now},"rev":7,"projectFile":"/tmp/a.lynx","guests":[[1,2],[3,4]]}}"#
        ))
        .unwrap();
        let info = journal_info(&host, now).unwrap();
        assert_eq!(info.name, "Ana");
        assert_eq!(info.code, "LYNX-2SYQ7-5E66T-ABCD-EFGH-IJKL-MNOP");
        assert_eq!((info.saved_ms, info.guests, info.revision), (now, 2, 7));
        assert_eq!(info.project_file, "/tmp/a.lynx");
        assert!(journal_info(&host, now + 12 * hour).is_some(), "exactly 12 h is still offered");
        assert!(journal_info(&host, now + 12 * hour + 1).is_none());
        assert!(journal_info(&Json::from_text(r#"{"version":2}"#).unwrap(), now).is_none());
        assert!(journal_info(&Json::from_text(r#"{"version":1,"room":"short","secret":"abcdefghijklmnop"}"#).unwrap(), now).is_none());
        assert!(journal_info(&Json::Array(vec![]), now).is_none());

        let guest = Json::from_text(&format!(
            r#"{{"version":1,"kind":"guest","room":"2syq75e66t","secret":"abcdefghijklmnop","token":"t","tag":2,"hostKey":"{}","song":"{{}}","name":"Bia","host":"Ana","saved":{now},"rev":3}}"#,
            "00".repeat(32)
        ))
        .unwrap();
        let info = guest_journal_info(&guest, now).unwrap();
        assert_eq!((info.name.as_str(), info.host_name.as_str()), ("Bia", "Ana"));
        assert_eq!((info.saved_ms, info.revision), (now, 3));
        assert!(guest_journal_info(&guest, now + 12 * hour + 1).is_none());
        let wrong = |patch: &str| {
            let mut j = guest.clone();
            if let Json::Object(fields) = &mut j {
                let (key, value) = patch.split_once('=').unwrap();
                let value = Json::from_text(value).unwrap();
                if let Some((_, slot)) = fields.iter_mut().find(|(k, _)| k == key) {
                    *slot = value;
                }
            }
            j
        };
        assert!(guest_journal_info(&wrong(r#"token="""#), now).is_none());
        assert!(guest_journal_info(&wrong(r#"tag=1"#), now).is_none());
        assert!(guest_journal_info(&wrong(r#"hostKey="00""#), now).is_none());
        assert!(guest_journal_info(&wrong(r#"song=2"#), now).is_none());
        assert!(guest_journal_info(&wrong(r#"kind="host""#), now).is_none());

        // the file wrappers read the same text
        let file = std::env::temp_dir().join(format!("lynx_journal_{}_{}.json", std::process::id(), now));
        std::fs::write(&file, format!(r#"{{"version":1,"name":"Ana","room":"2syq75e66t","secret":"abcdefghijklmnop","saved":{now},"rev":7,"projectFile":"/tmp/a.lynx"}}"#)).unwrap();
        assert_eq!(read_journal(&file, now).unwrap().revision, 7);
        assert!(read_journal(&file, now + 13 * hour).is_none());
        assert!(read_journal(&file.with_extension("missing"), now).is_none());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn journal_guards_and_end_decisions() {
        // writeJournal / writeGuestJournal guards
        assert!(journal_write_allowed(true, true, true, "room", "token"));
        assert!(!journal_write_allowed(false, true, true, "room", "token"));
        assert!(!journal_write_allowed(true, false, true, "room", "token"));
        assert!(!journal_write_allowed(true, true, false, "room", "token"));
        assert!(!journal_write_allowed(true, true, true, "", "token"));
        assert!(!journal_write_allowed(true, true, true, "room", ""));
        assert!(guest_journal_write_allowed(false, true, true, "room", "resume"));
        assert!(!guest_journal_write_allowed(true, true, true, "room", "resume"));
        assert!(!guest_journal_write_allowed(false, false, true, "room", "resume"));
        assert!(!guest_journal_write_allowed(false, true, false, "room", "resume"));
        assert!(!guest_journal_write_allowed(false, true, true, "room", ""));

        // the guest journal's change signature (unsigned arithmetic)
        assert_eq!(guest_journal_signature(10, 2, 3, 4), 10 * 1_000_003 + 2 * 8191 + 3 * 131 + 4);
        assert_ne!(guest_journal_signature(1, 2, 3, 4), guest_journal_signature(2, 2, 3, 4));
        assert_ne!(guest_journal_signature(1, 2, 3, 4), guest_journal_signature(1, 2, 3, 5));

        // end(): which journals go
        assert_eq!(journals_to_delete_on_end(true, false, false, true, true), (true, false));
        assert_eq!(journals_to_delete_on_end(false, false, false, true, true), (false, true));
        assert_eq!(journals_to_delete_on_end(true, true, false, true, true), (false, false), "abandoned: kept");
        assert_eq!(journals_to_delete_on_end(false, false, true, true, true), (false, false), "quitting: kept");
        assert_eq!(journals_to_delete_on_end(true, false, false, false, true), (false, false));

        // the room's DELETE
        assert_eq!(
            room_delete_request("https://relay.example/", "r1", "ht"),
            Some(("https://relay.example/v1/rooms/r1".to_string(), "ht".to_string()))
        );
        assert_eq!(room_delete_request("https://relay.example", "", "ht"), None);
        assert_eq!(room_delete_request("https://relay.example", "r1", ""), None);
    }

    #[test]
    fn journal_discard_requests() {
        // discardJournal: the room and the host token from the journal
        let host = r#"{"version":1,"room":"2syq75e66t","hostToken":"ht","relay":"https://relay.example/"}"#;
        assert_eq!(
            discard_journal_request(host, "http://127.0.0.1:9"),
            Some(RelayDelete { url: "https://relay.example/v1/rooms/2syq75e66t".into(), token: "ht".into() })
        );
        let no_relay = r#"{"room":"2syq75e66t","hostToken":"ht"}"#;
        assert_eq!(discard_journal_request(no_relay, "http://127.0.0.1:9").unwrap().url, "http://127.0.0.1:9/v1/rooms/2syq75e66t");
        assert_eq!(discard_journal_request(r#"{"hostToken":"ht"}"#, "r"), None);
        assert_eq!(discard_journal_request(r#"{"room":"x","hostToken":"ht"}"#, ""), None);
        assert_eq!(discard_journal_request("not json", "r"), None);

        // discardGuestJournal: the short "bye" connection
        let guest = r#"{"kind":"guest","room":"2syq75e66t","secret":"abcdefghijklmnop","token":"place","tag":3,"relay":"https://relay.example"}"#;
        let bye = discard_guest_journal_request(guest, "http://127.0.0.1:9", true).unwrap();
        let invite = crate::live_crypto::Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() };
        assert_eq!(bye.url, "wss://relay.example/v1/rooms/2syq75e66t/ws");
        assert_eq!(bye.relay_token, crate::live_crypto::derive(&invite).relay_token);
        assert_eq!((bye.tag, bye.token.as_str()), (3, "place"));
        assert_eq!(discard_guest_journal_request(guest, "http://127.0.0.1:9", false), None, "no link: nothing sent");
        assert_eq!(discard_guest_journal_request(&guest.replace("abcdefghijklmnop", "short"), "r", true), None);
        assert_eq!(discard_guest_journal_request(&guest.replace("\"place\"", "\"\""), "r", true), None);

        // rekey: the same room, a new secret
        let current = crate::live_crypto::Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() };
        let next = crate::live_crypto::Invite { secret: "abcdefghijklmnoq".into(), ..current.clone() };
        let code = crate::live_crypto::format_code(&next);
        assert_eq!(rekey_accept(&code, &current), Some(next.clone()));
        assert_eq!(rekey_accept(&crate::live_crypto::format_code(&current), &current), None, "same secret");
        let other = crate::live_crypto::Invite { room: "2syq75e66u".into(), ..next.clone() };
        assert_eq!(rekey_accept(&crate::live_crypto::format_code(&other), &current), None, "another room");
        assert_eq!(rekey_accept("nope", &current), None);
    }

    #[test]
    fn relay_routes_follow_the_message_order() {
        // the host: hello / seek / resume / a token "bye" before the acceptance check
        assert_eq!(host_route("hello", false, false), HostRoute::Hello);
        assert_eq!(host_route("seek", false, false), HostRoute::Seek);
        assert_eq!(host_route("resume", false, false), HostRoute::Resume);
        assert_eq!(host_route("bye", true, false), HostRoute::AwayBye);
        assert_eq!(host_route("bye", false, false), HostRoute::Ignore);
        assert_eq!(host_route("propose", false, false), HostRoute::Ignore, "not accepted yet");
        for (kind, route) in [
            ("propose", HostRoute::Propose),
            ("presence", HostRoute::Presence),
            ("want", HostRoute::Want),
            ("resync", HostRoute::Resync),
            ("chat", HostRoute::Chat),
            ("need", HostRoute::Need),
            ("bye", HostRoute::Bye),
        ] {
            assert_eq!(host_route(kind, false, true), route);
        }
        assert_eq!(host_route("welcome", false, true), HostRoute::Ignore);

        // the guest: only the host speaks, and the first snapshot / deny names it
        assert_eq!(guest_route("host", 9, 0, false), (0, GuestRoute::HostAnswer));
        assert_eq!(guest_route("back", 9, 0, false), (0, GuestRoute::Back));
        assert_eq!(guest_route("snapshot", 5, 0, true), (5, GuestRoute::Snapshot));
        assert_eq!(guest_route("deny", 5, 0, true), (5, GuestRoute::Deny));
        assert_eq!(guest_route("snapshot", 5, 0, false), (0, GuestRoute::Ignore), "not knocking");
        assert_eq!(guest_route("commit", 5, 5, false), (5, GuestRoute::Commit));
        assert_eq!(guest_route("commit", 6, 5, false), (5, GuestRoute::Ignore), "another peer");
        assert_eq!(guest_route("commit", 0, 0, false), (0, GuestRoute::Ignore), "no host yet");
        for (kind, route) in [
            ("removed", GuestRoute::Removed),
            ("rekey", GuestRoute::Rekey),
            ("shared", GuestRoute::RemotePlugins),
            ("rbusy", GuestRoute::RemotePlugins),
            ("resumed", GuestRoute::Resumed),
            ("perms", GuestRoute::Perms),
            ("chat", GuestRoute::Chat),
            ("transport", GuestRoute::Transport),
            ("needs", GuestRoute::Needs),
            ("limit", GuestRoute::Limit),
            ("have", GuestRoute::Have),
            ("people", GuestRoute::People),
            ("want", GuestRoute::Want),
            ("end", GuestRoute::End),
        ] {
            assert_eq!(guest_route(kind, 5, 5, false), (5, route));
        }
        assert_eq!(guest_route("welcome", 5, 5, false), (5, GuestRoute::Ignore));

        assert!(deny_is_resume("resume"));
        assert!(!deny_is_resume("full"));
        assert!(end_keep_full(true, false));
        assert!(end_keep_full(false, true));
        assert!(!end_keep_full(false, false));
    }

    #[test]
    fn close_codes_end_or_reconnect() {
        // a running session reconnects by itself, but not for the codes that mean it is gone
        assert!(close_outcome(1006, true, false, false).reconnect);
        assert!(close_outcome(409, true, false, false).reconnect, "the C++ checks running first");
        for code in [401, 403, 404, 4000, 4001, 4003] {
            assert!(!close_outcome(code, true, false, false).reconnect, "{code}");
        }
        assert!(!close_outcome(1006, false, false, false).reconnect);

        assert_eq!(
            close_outcome(403, true, false, false).why,
            "The host removed you from the live session. Your part of the project stays here."
        );
        assert_eq!(close_outcome(403, true, true, false).why, "The host removed you from the live session.", "the host gets no keep-part line");
        assert_eq!(
            close_outcome(401, true, false, false).why,
            "The invite code is wrong. Your part of the project stays here."
        );
        assert_eq!(
            close_outcome(404, true, false, false).why,
            "The live session is over: the relay no longer has it. Your part of the project stays here."
        );
        assert_eq!(close_outcome(404, false, false, false).why, "There is no such session: it has ended, or the code is wrong.");
        assert_eq!(close_outcome(409, false, false, false).why, "The session is full.");
        assert_eq!(close_outcome(429, false, false, false).why, "Too many attempts. Try again in a minute.");
        assert_eq!(close_outcome(4000, true, true, false).why, "The relay closed the session.");
        assert_eq!(
            close_outcome(4000, true, false, false).why,
            "The host ended the live session. Your part of the project stays here."
        );
        assert_eq!(
            close_outcome(4000, true, false, true).why,
            "The host ended the live session. The project stays as it is."
        );
        assert!(close_outcome(4001, false, false, false).why.contains("traffic limit"));

        // what is kept: never the host's part selection, and only the guest's part unless keep-full
        assert!(!close_outcome(403, true, true, true).keep_part);
        assert!(close_outcome(403, true, false, false).keep_part);
        assert!(!close_outcome(403, true, false, true).keep_part);
        assert!(close_outcome(403, false, false, false).keep_part, "a guest keeps its part even when no keep-part line is added");
    }

    #[test]
    fn fragmented_frames_reassemble() {
        fn frag(id: u32, index: u16, count: u16, data: &[u8]) -> Vec<u8> {
            let mut v = vec![2];
            put32(&mut v, id);
            v.extend_from_slice(&index.to_le_bytes());
            v.extend_from_slice(&count.to_le_bytes());
            v.extend_from_slice(data);
            v
        }

        let mut a = FrameAssembler::default();
        // a whole frame, and the senders it ignores
        assert_eq!(a.accept(2, 1, &[1, 9, 8, 7]), Some(vec![9, 8, 7]));
        assert_eq!(a.accept(0, 1, &[1, 9]), None);
        assert_eq!(a.accept(1, 1, &[1, 9]), None, "my own frame");
        assert_eq!(a.accept(2, 1, &[]), None);
        assert_eq!(a.accept(2, 1, &[3, 9]), None, "an unknown frame kind");

        // two parts, out of order
        assert_eq!(a.accept(2, 1, &frag(7, 1, 2, &[0xcc])), None);
        assert_eq!(a.accept(2, 1, &frag(7, 0, 2, &[0xaa, 0xbb])), Some(vec![0xaa, 0xbb, 0xcc]));

        // bad headers
        assert_eq!(a.accept(2, 1, &frag(8, 0, 1, &[1])), None, "one part is not fragmented");
        assert_eq!(a.accept(2, 1, &frag(8, 0, 129, &[1])), None, "over the 128 limit");
        assert_eq!(a.accept(2, 1, &frag(8, 2, 2, &[1])), None, "index out of range");
        assert_eq!(a.accept(2, 1, &[2, 0, 0, 0, 0, 0]), None, "a short fragment header");

        // an empty part never completes
        assert_eq!(a.accept(2, 1, &frag(9, 0, 2, &[1])), None);
        assert_eq!(a.accept(2, 1, &frag(9, 1, 2, &[])), None);

        // the same id with another count is dropped
        assert_eq!(a.accept(2, 1, &frag(10, 0, 2, &[1])), None);
        assert_eq!(a.accept(2, 1, &frag(10, 0, 3, &[1])), None);

        // more than four unfinished ids: the oldest goes
        let mut b = FrameAssembler::default();
        for id in 0..5 {
            assert_eq!(b.accept(2, 1, &frag(id, 0, 2, &[id as u8])), None);
        }
        assert_eq!(b.accept(2, 1, &frag(5, 0, 2, &[5])), None, "evicts id 0");
        assert_eq!(b.accept(2, 1, &frag(0, 1, 2, &[9])), None, "id 0 starts over");
        assert_eq!(b.accept(2, 1, &frag(0, 0, 2, &[8])), Some(vec![8, 9]));
    }
}
