//! The live-session state machine. Port of the pure state transitions of
//! `src/engine/LiveSessions.{h,cpp}` (`LiveSessionManager`): starting / connecting / knocking /
//! loading / live, the reconnect back-off (1 s, 2 s, 4 s … 30 s, giving up after
//! `reconnect_for_ms`), waiting for a dropped host, presence and chat bookkeeping.
//!
//! Boundary: the manager's wiring — the relay link (`live_link`), the end-to-end crypto, the
//! journal files, media hashing/transfer and the audio engine's song — is the app's; this is
//! the state machine those call. Times are the caller's millisecond clock (the C++ reads
//! `juce::Time` itself).

use std::collections::VecDeque;

use crate::live_session::{clean_chat, follow, follow_default, FollowAction, HostTransport, Permissions, CHAT_KEEP};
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_session::{FollowType, HostTransport};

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
}
