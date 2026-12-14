//! The kick request of a removed guest. Port of the pure part of `src/core/LiveRekey.h`.
//!
//! Boundary: the relay request itself is `live_sessions`' transport (the URL and body are built
//! here; `discard_journal_request` and friends in `live_sessions` do the same for the journal).

use crate::live_crypto::{new_secret, Invite};

/// The next invite: the same relay room, a new secret (at most 8 draws; the old secret is never
/// returned when the random source differs).
pub fn rotated(now: &Invite) -> Invite {
    let mut next = now.clone();
    for _ in 0..8 {
        if next.secret != now.secret {
            break;
        }
        next.secret = new_secret();
    }
    next
}

/// The relay's kick URL for a room (`relay` without its trailing slash).
pub fn kick_url(relay: &str, room: &str) -> String {
    format!("{}/v1/rooms/{room}/kick", relay.trim_end_matches('/'))
}

/// The kick request's body: `{"peer":n,"ban":true,"token":"..."}` (the token only when the code
/// changes).
pub fn kick_body(relay_peer: i32, ban: bool, new_relay_token: &str) -> String {
    let mut out = format!("{{\"peer\":{},\"ban\":{}", relay_peer.max(0), ban);
    if !new_relay_token.is_empty() {
        out.push_str(",\"token\":\"");
        out.push_str(new_relay_token);
        out.push('"');
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_crypto::{derive, format_code, parse_code};

    #[test]
    fn kick_bodies_match_the_relay_request() {
        // tests/Research190onTests.inc: research190on_rekey_and_kick
        assert_eq!(kick_body(2, true, "abc123"), "{\"peer\":2,\"ban\":true,\"token\":\"abc123\"}");
        assert_eq!(kick_body(3, true, ""), "{\"peer\":3,\"ban\":true}");
        assert_eq!(kick_body(-1, false, ""), "{\"peer\":0,\"ban\":false}");
        assert_eq!(kick_url("https://relay.example/", "r1"), "https://relay.example/v1/rooms/r1/kick");
        assert_eq!(kick_url("http://127.0.0.1:9", "r1"), "http://127.0.0.1:9/v1/rooms/r1/kick");
    }

    #[test]
    fn a_rotated_invite_keeps_the_room_and_changes_the_keys() {
        // tests/Research190onTests.inc: research190on_online_remove_guest_new_code_for_new_joins
        let now = Invite { room: "abcdefghij".into(), secret: new_secret() };
        let next = rotated(&now);
        assert_eq!(next.room, now.room);
        assert_ne!(next.secret, now.secret);
        assert!(parse_code(&format_code(&next)).is_some());
        let old = derive(&now);
        let new = derive(&next);
        assert_ne!(old.relay_token, new.relay_token);
        assert_ne!(old.key, new.key);
        // the relay takes the new token (43..128 url-safe characters; this one is hex)
        assert!((43..=128).contains(&new.relay_token.len()));
        assert!(new.relay_token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(kick_body(2, true, &new.relay_token), format!("{{\"peer\":2,\"ban\":true,\"token\":\"{}\"}}", new.relay_token));
    }
}
