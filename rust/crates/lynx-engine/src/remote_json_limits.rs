//! Port of `src/engine/RemoteJsonLimits.h`: run before JUCE's recursive JSON parser, including
//! before authentication. The byte limit alone does not bound parser stack usage. Apart from
//! canonical UTF-8 and raw NUL rejection, syntax remains JUCE's job.

/// The default nesting limit of `withinNestingLimit`.
pub const DEFAULT_NESTING_LIMIT: usize = 64;

/// JUCE's release parser can interpret overlong UTF-8 as ASCII quotes, escapes or brackets.
/// Validate the original bytes before counting syntax.
pub fn canonical_utf8(text: &[u8]) -> bool {
    let mut i = 0;
    while i < text.len() {
        let first = text[i];
        if first == 0 {
            return false; // JUCE strings terminate here; JSON uses \u0000 instead.
        }
        if first < 0x80 {
            i += 1;
            continue;
        }
        let (extra, mut second_min, mut second_max) = if (0xc2..=0xdf).contains(&first) {
            (1, 0x80, 0xbf)
        } else if (0xe0..=0xef).contains(&first) {
            if first == 0xe0 {
                (2, 0xa0, 0xbf) // no overlong encoding below U+0800
            } else if first == 0xed {
                (2, 0x80, 0x9f) // no UTF-16 surrogate code points
            } else {
                (2, 0x80, 0xbf)
            }
        } else if (0xf0..=0xf4).contains(&first) {
            if first == 0xf0 {
                (3, 0x90, 0xbf) // no overlong encoding below U+10000
            } else if first == 0xf4 {
                (3, 0x80, 0x8f) // at most U+10FFFF
            } else {
                (3, 0x80, 0xbf)
            }
        } else {
            return false;
        };
        if text.len() - i <= extra {
            return false;
        }
        let second = text[i + 1];
        if second < second_min || second > second_max {
            return false;
        }
        // Keep the C++ locals from being flagged as unneeded `mut` on the common arms.
        second_min = second_min;
        second_max = second_max;
        for j in 2..=extra {
            let continuation = text[i + j];
            if !(0x80..=0xbf).contains(&continuation) {
                return false;
            }
        }
        i += extra + 1;
    }
    true
}

/// Whether `json` (original bytes, not necessarily UTF-8 `str`) is canonical UTF-8 and its
/// bracket nesting stays within `limit`. JUCE also accepts single-quoted strings, so a quote
/// inside a string opened by the other delimiter must not hide structural nesting.
pub fn within_nesting_limit(json: &[u8], limit: usize) -> bool {
    if !canonical_utf8(json) {
        return false;
    }
    let mut depth = 0usize;
    let mut quote = 0u8;
    let mut escaped = false;
    for &c in json {
        if quote != 0 {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'{' || c == b'[' {
            depth += 1;
            if depth > limit {
                return false;
            }
        } else if (c == b'}' || c == b']') && depth > 0 {
            depth -= 1;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn within(json: &[u8]) -> bool {
        within_nesting_limit(json, DEFAULT_NESTING_LIMIT)
    }

    // `jsonNesting` from tests/RemoteInstrumentEditsTests.cpp.
    #[test]
    fn nesting_limits_match_cpp() {
        let deep = |n: usize| -> Vec<u8> {
            let mut v = vec![b'['; n];
            v.push(b'0');
            v.extend(vec![b']'; n]);
            v
        };
        assert!(within(&deep(64)), "nesting boundary was rejected");
        assert!(!within(&deep(65)), "over-nested unauthenticated array was accepted");
        assert!(!within_nesting_limit(&vec![b'['; 100_000], 8), "pre-auth crash payload was accepted");
        assert!(!within(&vec![b'['; 100_000]), "authenticated crash payload was accepted");
        assert!(within_nesting_limit(&deep(8), 8), "handshake nesting boundary was rejected");
        assert!(!within_nesting_limit(&deep(9), 8), "over-nested handshake was accepted");
        let mut objects = Vec::new();
        for _ in 0..65 {
            objects.extend_from_slice(b"{\"x\":");
        }
        let mut object_text = objects.clone();
        object_text.push(b'0');
        object_text.extend(vec![b'}'; 65]);
        assert!(!within(&object_text), "over-nested objects were accepted");
        let mut string_data = br#"{"name":""#.to_vec();
        string_data.extend(vec![b'['; 1000]);
        string_data.extend_from_slice(br#"\"}"#);
        assert!(within(&string_data), "string data counted toward nesting");
        assert!(within_nesting_limit(br#"{"escaped":"\"[[[[\\","x":[0]}"#, 2), "escaped quote or slash corrupted nesting count");
        assert!(!within_nesting_limit(br#"{"escaped":"\\","x":[[0]]}"#, 2), "escaped slash hid actual nesting");
        assert!(within_nesting_limit(br#"{'name':'"[[[[',"x":[0]}"#, 2), "single-quoted string data counted toward nesting");
        assert!(within_nesting_limit(br#"{'escaped':'\'[[[[',"x":[0]}"#, 2), "escaped single quote corrupted nesting count");
        for limit in [8usize, 64] {
            let deep = deep(limit);
            let mut a = br#"['\"',"# .to_vec();
            a.extend_from_slice(&deep);
            a.push(b']');
            assert!(!within_nesting_limit(&a, limit), "single-quoted double quote hid actual nesting");
            let mut b = br#"{"x":'"',"deep":"#.to_vec();
            b.extend_from_slice(&deep);
            b.extend_from_slice(br#"}"#);
            assert!(!within_nesting_limit(&b, limit), "mixed-quote object hid actual nesting");
            let mut c = br#"['\'""#.to_vec();
            // The C++ case is "['\\'\"'," + deep + "]": a single-quoted escaped quote-hiding payload.
            let mut c = br#"['\'',"# .to_vec();
            c.extend_from_slice(&deep);
            c.push(b']');
            let _ = &mut a;
            assert!(!within_nesting_limit(&c, limit), "escaped single quote hid actual nesting");
        }
    }

    // `jsonUtf8` from tests/RemoteInstrumentEditsTests.cpp.
    #[test]
    fn canonical_utf8_edges_match_cpp() {
        let valid: [&[u8]; 9] = [
            b"\xc2\x80", b"\xdf\xbf", b"\xe0\xa0\x80", b"\xed\x9f\xbf", b"\xee\x80\x80",
            b"\xef\xbf\xbf", b"\xf0\x90\x80\x80", b"\xf4\x8f\xbf\xbf",
            b"\xe9\x9f\xb3\xe6\xa8\x82\xf0\x9f\x8e\xb5",
        ];
        for v in valid {
            let mut text = br#"{"text":""#.to_vec();
            text.extend_from_slice(v);
            text.extend_from_slice(br#"","array":[0]}"#);
            assert!(within_nesting_limit(&text, 2), "canonical Unicode JSON was rejected: {v:02x?}");
        }
        let invalid: [&[u8]; 20] = [
            b"\x80", b"\xbf", b"\xc0\x80", b"\xc1\x9b", b"\xc2", b"\xc2\x7f", b"\xc3\x20",
            b"\xe0\x9f\xbf", b"\xe1\x80", b"\xe1\x80\x7f", b"\xed\xa0\x80", b"\xed\xbf\xbf",
            b"\xf0\x8f\xbf\xbf", b"\xf0\x90\x80", b"\xf1\x80\x80\x7f", b"\xf4\x90\x80\x80",
            b"\xf5\x80\x80\x80", b"\xfe", b"\xff", b"\x00",
        ];
        for v in invalid {
            let mut text = br#"{"text":""#.to_vec();
            text.extend_from_slice(v);
            text.extend_from_slice(br#"\"}"#);
            assert!(!within(&text), "noncanonical UTF-8 or raw NUL reached the JSON parser: {v:02x?}");
        }
        assert!(within_nesting_limit(br#"{"nul":"\u0000","bracket":"\u005b"}"#, 1), "escaped Unicode syntax was rejected");
        for limit in [8usize, 64] {
            // JUCE 8.0.4 decodes these malformed two-byte sequences to recursive
            // array delimiters; a raw ASCII-only depth scan used to miss all of them.
            let mut attack = vec![b'['];
            for _ in 0..limit + 1 {
                attack.extend_from_slice(b"\xc1\x9b");
            }
            attack.push(b'0');
            for _ in 0..limit + 1 {
                attack.extend_from_slice(b"\xc1\x9d");
            }
            attack.push(b']');
            assert!(!within_nesting_limit(&attack, limit), "overlong UTF-8 delimiters bypassed the nesting guard");
        }
        // Unbalanced closers never drive the depth negative in the C++.
        assert!(within(b"0]]}"), "stray closers were rejected");
        assert!(!canonical_utf8(b"\xc2"), "truncated sequence accepted");
    }
}
