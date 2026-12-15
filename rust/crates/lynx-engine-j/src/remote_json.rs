//! Remote-control JSON limits and JSON Patch. Port of `src/engine/RemoteJsonLimits.h` and
//! `src/engine/RemoteJsonPatch.h`.

use crate::json::Json;

/// Canonical UTF-8 (no overlong forms, surrogates, code points above U+10FFFF, and no raw NUL).
/// JUCE's release parser can read overlong UTF-8 as ASCII quotes, escapes or brackets, so the
/// original bytes are checked before any syntax counting.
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
        let (extra, second_min, second_max) = if (0xc2..=0xdf).contains(&first) {
            (1usize, 0x80u8, 0xbfu8)
        } else if (0xe0..=0xef).contains(&first) {
            let mut lo = 0x80;
            let mut hi = 0xbf;
            if first == 0xe0 {
                lo = 0xa0; // no overlong encoding below U+0800
            }
            if first == 0xed {
                hi = 0x9f; // no UTF-16 surrogate code points
            }
            (2, lo, hi)
        } else if (0xf0..=0xf4).contains(&first) {
            let mut lo = 0x80;
            let mut hi = 0xbf;
            if first == 0xf0 {
                lo = 0x90; // no overlong encoding below U+10000
            }
            if first == 0xf4 {
                hi = 0x8f; // at most U+10FFFF
            }
            (3, lo, hi)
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

/// Whether `json` is canonical UTF-8 and nests no deeper than `limit`.
///
/// Run before a recursive JSON parser, including before authentication: the byte limit alone
/// does not bound parser stack usage.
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
            // JUCE also accepts single-quoted strings; a quote inside a string opened by the
            // other delimiter must not hide structural nesting.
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

fn invalid(message: &str) -> String {
    message.to_owned()
}

/// JSON equality. With `model_floats`, two decimal numbers within a small relative tolerance
/// are equal (native model floats are rounded by the project writer); integers stay exact.
pub fn equal(a: &Json, b: &Json, model_floats: bool) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => {
            if !x.is_finite() || !y.is_finite() {
                return false;
            }
            if !model_floats {
                return x == y;
            }
            (x - y).abs() <= 2.0e-7 * x.abs().max(y.abs()).max(1.0)
        }
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| equal(a, b, model_floats))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| y.iter().find(|(kk, _)| kk == k).is_some_and(|(_, vv)| equal(v, vv, model_floats)))
        }
        (Json::Null, Json::Null) => true,
        (Json::Bool(x), Json::Bool(y)) => x == y,
        (Json::String(x), Json::String(y)) => x == y,
        _ => false,
    }
}

fn bounds(value: &Json, depth: usize, nodes: &mut usize) -> Result<(), String> {
    if depth > 64 {
        return Err(invalid("Project JSON exceeds its depth or node limit"));
    }
    *nodes += 1;
    if *nodes > 4_000_000 {
        return Err(invalid("Project JSON exceeds its depth or node limit"));
    }
    match value {
        Json::Number(n) if !n.is_finite() => Err(invalid("Project numbers must be finite")),
        Json::Array(items) => {
            if items.len() > 1_000_000 {
                return Err(invalid("A project array exceeds its item limit"));
            }
            for child in items {
                bounds(child, depth + 1, nodes)?;
            }
            Ok(())
        }
        Json::Object(pairs) => {
            for (_, child) in pairs {
                bounds(child, depth + 1, nodes)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn pointer(value: &Json) -> Result<Vec<String>, String> {
    let path = match value {
        Json::String(s) => s,
        _ => return Err(invalid("Patch path must be a JSON Pointer string")),
    };
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if !path.starts_with('/') || path.len() > 4096 {
        return Err(invalid("Patch path must start with / and be at most 4096 characters"));
    }
    let bytes = path.as_bytes();
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut i = 1;
    while i <= bytes.len() {
        if i == bytes.len() || bytes[i] == b'/' {
            parts.push(std::mem::take(&mut part));
            if parts.len() > 64 {
                return Err(invalid("Patch path exceeds its depth limit"));
            }
        } else if bytes[i] == b'~' {
            i += 1;
            if i >= bytes.len() || (bytes[i] != b'0' && bytes[i] != b'1') {
                return Err(invalid("Invalid JSON Pointer escape"));
            }
            part.push(if bytes[i] == b'0' { '~' } else { '/' });
        } else {
            // The path is a valid UTF-8 string; copy whole characters.
            let ch = path[i..].chars().next().unwrap();
            part.push(ch);
            i += ch.len_utf8() - 1;
        }
        i += 1;
    }
    Ok(parts)
}

fn index(text: &str, size: usize, insertion: bool) -> Result<usize, String> {
    if insertion && text == "-" {
        return Ok(size);
    }
    if text.is_empty() || (text.len() > 1 && text.starts_with('0')) {
        return Err(invalid("Invalid JSON Pointer array index"));
    }
    let mut result: u64 = 0;
    for c in text.bytes() {
        if !c.is_ascii_digit() {
            return Err(invalid("Invalid JSON Pointer array index"));
        }
        result = result * 10 + (c - b'0') as u64;
        if result > i32::MAX as u64 {
            return Err(invalid("JSON Pointer array index is too large"));
        }
    }
    if result > size as u64 || (!insertion && result == size as u64) {
        return Err(invalid("JSON Pointer array index is out of range"));
    }
    Ok(result as usize)
}

fn member(value: &Json, key: &str) -> Result<Json, String> {
    match value {
        Json::Object(_) => value.get(key).cloned().ok_or_else(|| invalid("Patch path does not exist")),
        Json::Array(items) => {
            let i = index(key, items.len(), false)?;
            Ok(items[i].clone())
        }
        _ => Err(invalid("Patch path crosses a scalar value")),
    }
}

fn edit(value: &mut Json, parts: &[String], at: usize, operation: &str, replacement: &Json) -> Result<(), String> {
    if at == parts.len() {
        match operation {
            "test" => {
                if !equal(value, replacement, false) {
                    return Err(invalid("JSON Patch test failed"));
                }
            }
            "remove" => return Err(invalid("Removing the project root is not supported")),
            _ => *value = replacement.clone(),
        }
        return Ok(());
    }
    let key = &parts[at];
    match value {
        Json::Object(_) => {
            let last = at + 1 == parts.len();
            if last {
                if operation != "add" && !value.has(key) {
                    return Err(invalid("Patch path does not exist"));
                }
                match operation {
                    "test" => {
                        if !equal(value.get(key).unwrap(), replacement, false) {
                            return Err(invalid("JSON Patch test failed"));
                        }
                    }
                    "remove" => {
                        value.remove(key);
                    }
                    _ => value.set(key, replacement.clone()),
                }
            } else {
                let mut child = member(value, key)?;
                edit(&mut child, parts, at + 1, operation, replacement)?;
                value.set(key, child);
            }
        }
        Json::Array(items) => {
            let last = at + 1 == parts.len();
            let i = index(key, items.len(), last && operation == "add")?;
            if last {
                match operation {
                    "test" => {
                        if !equal(&items[i], replacement, false) {
                            return Err(invalid("JSON Patch test failed"));
                        }
                    }
                    "remove" => {
                        items.remove(i);
                    }
                    "add" => items.insert(i, replacement.clone()),
                    _ => items[i] = replacement.clone(),
                }
            } else {
                let mut child = items[i].clone();
                edit(&mut child, parts, at + 1, operation, replacement)?;
                items[i] = child;
            }
        }
        _ => return Err(invalid("Patch path crosses a scalar value")),
    }
    Ok(())
}

/// Applies a JSON Patch (RFC 6902 subset: test, add, replace, remove) to `source` and returns
/// the new document. `source` is never changed, even when a later operation fails.
pub fn apply(source: &Json, patch: &Json) -> Result<Json, String> {
    let operations = match patch {
        Json::Array(a) if !a.is_empty() && a.len() <= 128 => a,
        _ => return Err(invalid("patch must contain 1..128 operations")),
    };
    let mut result = source.clone();
    for operation in operations {
        let fields = match operation {
            Json::Object(o) => o,
            _ => return Err(invalid("Each patch operation must be an object with op and path")),
        };
        for (name, _) in fields {
            if name != "op" && name != "path" && name != "value" {
                return Err(invalid("Unknown JSON Patch field"));
            }
        }
        let op = operation.get("op").and_then(Json::as_str).ok_or_else(|| invalid("Each patch operation must be an object with op and path"))?;
        if !matches!(op, "test" | "add" | "replace" | "remove") {
            return Err(invalid("Supported JSON Patch operations are test, add, replace and remove"));
        }
        if (op != "remove") != operation.has("value") {
            return Err(invalid("Patch value is required except for remove"));
        }
        let path = operation.get("path").ok_or_else(|| invalid("Each patch operation must be an object with op and path"))?;
        let parts = pointer(path)?;
        let value = operation.get("value").cloned().unwrap_or(Json::Null);
        edit(&mut result, &parts, 0, op, &value)?;
    }
    let mut nodes = 0;
    bounds(&result, 0, &mut nodes)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> Json {
        Json::from_text(text).unwrap()
    }

    // tests/RemoteInstrumentEditsTests.cpp: jsonNesting
    #[test]
    fn nesting_limit() {
        assert!(within_nesting_limit(format!("{}0{}", "[".repeat(64), "]".repeat(64)).as_bytes(), 64));
        assert!(!within_nesting_limit(format!("{}0{}", "[".repeat(65), "]".repeat(65)).as_bytes(), 64));
        assert!(!within_nesting_limit("[".repeat(100000).as_bytes(), 8));
        assert!(!within_nesting_limit("[".repeat(100000).as_bytes(), 64));
        assert!(within_nesting_limit(format!("{}0{}", "[".repeat(8), "]".repeat(8)).as_bytes(), 8));
        assert!(!within_nesting_limit(format!("{}0{}", "[".repeat(9), "]".repeat(9)).as_bytes(), 8));
        let objects = "{\"x\":".repeat(65);
        assert!(!within_nesting_limit(format!("{objects}0{}", "}".repeat(65)).as_bytes(), 64));
        assert!(within_nesting_limit(format!("{{\"name\":\"{}\"}}", "[".repeat(1000)).as_bytes(), 64));
        assert!(within_nesting_limit(br#"{"escaped":"\"[[[[\\","x":[0]}"#, 2));
        assert!(!within_nesting_limit(br#"{"escaped":"\\","x":[[0]]}"#, 2));
        assert!(within_nesting_limit(b"{'name':'\"[[[[',\"x\":[0]}", 2));
        assert!(within_nesting_limit(br#"{'escaped':'\'[[[[',"x":[0]}"#, 2));
        for limit in [8usize, 64] {
            let deep = format!("{}0{}", "[".repeat(limit), "]".repeat(limit));
            assert!(!within_nesting_limit(format!("['\"',{deep}]").as_bytes(), limit));
            assert!(!within_nesting_limit(format!("{{\"x\":'\"',\"deep\":{deep}}}").as_bytes(), limit));
            assert!(!within_nesting_limit(format!("['\\'\"',{deep}]").as_bytes(), limit));
        }
    }

    // tests/RemoteInstrumentEditsTests.cpp: jsonUtf8
    #[test]
    fn canonical_utf8_gate() {
        let valid = ["\u{80}", "\u{7ff}", "\u{800}", "\u{d7ff}", "\u{e000}", "\u{ffff}", "\u{10000}", "\u{10ffff}", "音節🎵"];
        for text in valid {
            assert!(within_nesting_limit(format!("{{\"text\":\"{text}\",\"array\":[0]}}").as_bytes(), 2), "{text:?}");
        }
        let invalid: &[&[u8]] = &[
            &[0x80], &[0xbf], &[0xc0, 0x80], &[0xc1, 0x9b], &[0xc2], &[0xc2, 0x7f], &[0xc3, 0x20],
            &[0xe0, 0x9f, 0xbf], &[0xe1, 0x80], &[0xe1, 0x80, 0x7f], &[0xed, 0xa0, 0x80], &[0xed, 0xbf, 0xbf],
            &[0xf0, 0x8f, 0xbf, 0xbf], &[0xf0, 0x90, 0x80], &[0xf1, 0x80, 0x80, 0x7f], &[0xf4, 0x90, 0x80, 0x80],
            &[0xf5, 0x80, 0x80, 0x80], &[0xfe], &[0xff], &[0],
        ];
        for bytes in invalid {
            let mut input = b"{\"text\":\"".to_vec();
            input.extend_from_slice(bytes);
            input.extend_from_slice(b"\"}");
            assert!(!within_nesting_limit(&input, 64), "{bytes:?}");
        }
        assert!(within_nesting_limit(br#"{"nul":"\u0000","bracket":"\u005b"}"#, 1));
        for limit in [8usize, 64] {
            let mut attack = b"[".to_vec();
            for _ in 0..=limit {
                attack.extend_from_slice(&[0xc1, 0x9b]);
            }
            attack.push(b'0');
            for _ in 0..=limit {
                attack.extend_from_slice(&[0xc1, 0x9d]);
            }
            attack.push(b']');
            assert!(!within_nesting_limit(&attack, limit));
        }
    }

    // tests/RemoteProjectControlTests.cpp: patchSemantics
    #[test]
    fn patch_semantics() {
        let source = json(r#"{"a/b":{"~name":[1,2]},"x":1}"#);
        let result = apply(
            &source,
            &json(
                r#"[
                {"op":"test","path":"/x","value":1.0},
                {"op":"add","path":"/a~1b/~0name/1","value":3},
                {"op":"replace","path":"/x","value":4},
                {"op":"remove","path":"/a~1b/~0name/0"},
                {"op":"add","path":"/a~1b/~0name/-","value":5}
            ]"#,
            ),
        )
        .unwrap();
        assert!(equal(&result, &json(r#"{"a/b":{"~name":[3,2,5]},"x":4}"#), false), "ordering/escaping differs");
        assert!(equal(&source, &json(r#"{"a/b":{"~name":[1,2]},"x":1}"#), false), "patching mutated its source");

        let refuses = |patch: &str| {
            assert!(apply(&source, &json(patch)).is_err(), "{patch}");
        };
        refuses(r#"[{"op":"replace","path":"/x","value":3},{"op":"test","path":"/x","value":2}]"#);
        refuses(r#"[{"op":"test","path":"/x","value":1.00000001}]"#);
        refuses(r#"[{"op":"add","path":"/a~1b/~0name/01","value":0}]"#);
        refuses(r#"[{"op":"add","path":"/a~1b/~0name/4","value":0}]"#);
        refuses(r#"[{"op":"replace","path":"/bad~2path","value":0}]"#);
        refuses(r#"[{"op":"replace","path":"/missing","value":0}]"#);
        refuses(r#"[{"op":"move","path":"/x","value":0}]"#);
        refuses(r#"[{"op":"remove","path":"/x","value":0}]"#);
        refuses(r#"[{"op":"replace","path":"/x","value":0,"extra":1}]"#);
    }

    // RemoteJsonPatch.h: array inserts at an index and "-", object members, a root
    // replace and test, and the patch bounds.
    #[test]
    fn patch_root_array_and_bounds_edges() {
        let source = json(r#"{"list":[1,2,3],"o":{"a":1}}"#);
        let result = apply(
            &source,
            &json(
                r#"[
                {"op":"test","path":"/o","value":{"a":1}},
                {"op":"add","path":"/list/0","value":0},
                {"op":"add","path":"/list/-","value":4},
                {"op":"replace","path":"/o/a","value":2},
                {"op":"test","path":"/o","value":{"a":2}},
                {"op":"remove","path":"/list/1"}
            ]"#,
            ),
        )
        .unwrap();
        assert!(equal(&result, &json(r#"{"list":[0,2,3,4],"o":{"a":2}}"#), false));
        let root = apply(&source, &json(r#"[{"op":"test","path":"","value":{"list":[1,2,3],"o":{"a":1}}},
                                          {"op":"replace","path":"","value":{"root":1}}]"#)).unwrap();
        assert!(equal(&root, &json(r#"{"root":1}"#), false));

        let refuses = |patch: &str| assert!(apply(&source, &json(patch)).is_err(), "{patch}");
        refuses(r#"[]"#);
        refuses(r#"{}"#);
        refuses(r#"[{"op":"test","path":"/o","value":{"a":1,"b":2}}]"#);
        refuses(r#"[{"op":"add","path":"/o/a/b","value":1}]"#);
        refuses(r#"[{"op":"add","path":"/list/5","value":1}]"#);
        refuses(r#"[{"op":"add","path":"/list/01","value":1}]"#);
        let too_many = format!(r#"[{}]"#, vec![r#"{"op":"test","path":"/o","value":{"a":1}}"#; 129].join(","));
        refuses(&too_many);
    }
}
