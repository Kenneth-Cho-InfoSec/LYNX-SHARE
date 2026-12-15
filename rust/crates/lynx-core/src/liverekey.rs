//! Round 190on (owner decision, ONLINE.md 3.5 of round 190oh): the host removes a guest from a
//! live session. By default the session gets a new invite code for NEW joins: same room, new
//! secret, so a new relay room token and a new session key; the guests still connected are not
//! asked anything. "Keep the same code" skips this. The kick request's body carries the new
//! relay token only when the code changes.
//!
//! Port of `core/LiveRekey.h` (header-only in the C++). The invite/secret generation itself
//! (`livecrypto::Invite` / `newSecret`, OS randomness plus the crypto derivation) lives in
//! lynx-engine-d's `live_crypto`; this crate holds the pure rotation loop over a documented
//! local view of the invite, with the caller's secret source injected, and `kickBody` verbatim.

/// The invite code's two halves (the local view of `livecrypto::Invite` this module needs):
/// the relay room (10 characters a-z 2-7) and the secret (16 characters a-z 2-7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invite {
    pub room: String,
    pub secret: String,
}

/// The next invite: the same relay room, a new secret. Draws from `new_secret` (the C++
/// `livecrypto::newSecret()`) until the secret differs from the current one, at most 8 times,
/// exactly as the C++ loop; if every draw repeats, the current secret comes back unchanged.
pub fn rotated_with<F: FnMut() -> String>(now: &Invite, mut new_secret: F) -> Invite {
    let mut next = now.clone();
    let mut tries = 0;
    while tries < 8 && next.secret == now.secret {
        next.secret = new_secret();
        tries += 1;
    }
    next
}

/// The kick request's body: `{"peer":n,"ban":true,"token":"..."}` (the token only when the
/// code changes). A negative peer is clamped to 0, as in the C++. No JSON escaping, as in
/// the C++: the token is the relay's own hex token.
pub fn kick_body(relay_peer: i32, ban: bool, new_relay_token: &str) -> String {
    let mut out = format!("{{\"peer\":{},\"ban\":{}", if relay_peer < 0 { 0 } else { relay_peer }, if ban { "true" } else { "false" });
    if !new_relay_token.is_empty() {
        out += ",\"token\":\"";
        out += new_relay_token;
        out += "\"";
    }
    out += "}";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // research190on_online_remove_guest_new_code_for_new_joins (Research190onTests.inc, the
    // LiveRekey half; the crypto half is covered in lynx-engine-d's live_crypto tests)
    #[test]
    fn rotated_keeps_the_room_and_changes_the_secret() {
        let now = Invite { room: "abcdefghij".to_string(), secret: "0123456789abcdef".to_string() };
        let mut draws = 0;
        let mut secrets = vec!["0123456789abcdef".to_string(), "fedcba9876543210".to_string()].into_iter();
        let next = rotated_with(&now, || {
            draws += 1;
            secrets.next().unwrap_or_else(|| "fedcba9876543210".to_string())
        });
        assert_eq!(next.room, now.room);
        assert_ne!(next.secret, now.secret);
        assert_eq!(next.secret, "fedcba9876543210");
        assert_eq!(draws, 2); // the first draw repeated the old secret, so it drew again
    }

    #[test]
    fn rotated_gives_up_after_eight_repeats() {
        let now = Invite { room: "abcdefghij".to_string(), secret: "same".to_string() };
        let mut draws = 0;
        let next = rotated_with(&now, || {
            draws += 1;
            "same".to_string()
        });
        assert_eq!(draws, 8);
        assert_eq!(next, now);
    }

    #[test]
    fn kick_body_matches_the_cpp_bodies() {
        // a token stands in for the new relay token the C++ test derives from the rotated invite
        assert_eq!(kick_body(2, true, "abc123token"), "{\"peer\":2,\"ban\":true,\"token\":\"abc123token\"}");
        assert_eq!(kick_body(3, true, ""), "{\"peer\":3,\"ban\":true}");
        assert_eq!(kick_body(-1, false, ""), "{\"peer\":0,\"ban\":false}");
        assert_eq!(kick_body(0, false, "t"), "{\"peer\":0,\"ban\":false,\"token\":\"t\"}");
        assert_eq!(kick_body(-42, true, ""), "{\"peer\":0,\"ban\":true}");
    }
}
