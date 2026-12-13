//! Readers of a hosted plugin's saved state, for the substitute parameter maps. Port of the helpers
//! of `core/PluginSubstitutes.cpp`: FL's VST2 / JUCE XML attributes and Waves' RealWorld list.
//!
//! The VST2 state reader (`parseFlVst2State`) is in `lynx-core-d::flwrapper`; this module has the
//! XML and Waves text readers.

fn find_bytes(data: &[u8], what: &[u8], from: usize) -> Option<usize> {
    if what.is_empty() || data.len() < what.len() || from > data.len() - what.len() {
        return None;
    }
    (from..=data.len() - what.len()).find(|&i| &data[i..i + what.len()] == what)
}

pub fn xml_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        if c != '&' {
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let Some(end) = s[i..].find(';').map(|e| i + e) else {
            out.push('&');
            i += 1;
            continue;
        };
        let entity = &s[i + 1..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => out.push_str(&s[i..=end]),
        }
        i = end + 1;
    }
    out
}

fn trim_text(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

// The attributes of the first element after the XML declaration of a JUCE state (a "VC2!" block
// or a plain "<?xml").
pub fn juce_xml_state_attributes(state: &[u8]) -> Vec<(String, String)> {
    let mut attributes = Vec::new();
    let mut start = find_bytes(state, b"VC2!", 0);
    start = find_bytes(state, b"<?xml", start.unwrap_or(0));
    let Some(start) = start else { return attributes };
    // the first element after the declaration
    let mut i = start + 5;
    while i < state.len() && state[i] != b'>' {
        i += 1;
    }
    while i < state.len() && state[i] != b'<' {
        i += 1;
    }
    if i >= state.len() {
        return attributes;
    }
    let mut end = i;
    let mut quote = 0u8;
    while end < state.len() {
        let c = state[end];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            break;
        } else if c == 0 {
            return attributes;
        }
        end += 1;
    }
    let tag = String::from_utf8_lossy(&state[i + 1..end]);
    let t = tag.as_bytes();
    // skip the element name, then name="value" pairs
    let mut p = 0;
    while p < t.len() && !t[p].is_ascii_whitespace() && t[p] != b'/' {
        p += 1;
    }
    while p < t.len() {
        while p < t.len() && (t[p].is_ascii_whitespace() || t[p] == b'/') {
            p += 1;
        }
        let name_start = p;
        while p < t.len() && t[p] != b'=' && !t[p].is_ascii_whitespace() {
            p += 1;
        }
        let name = &tag[name_start..p];
        while p < t.len() && t[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= t.len() || t[p] != b'=' {
            break;
        }
        p += 1;
        while p < t.len() && t[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= t.len() || (t[p] != b'"' && t[p] != b'\'') {
            break;
        }
        let q = t[p];
        p += 1;
        let Some(close) = tag[p..].find(q as char) else { break };
        attributes.push((name.to_string(), xml_unescape(&tag[p..p + close])));
        p += close + 1;
    }
    attributes
}

// The WaveShell sub-plugin's <PluginName> in a Waves preset chunk.
pub fn waves_plugin_name(state: &[u8]) -> String {
    let Some(chunk) = find_bytes(state, b"<PresetChunkXMLTree", 0) else { return String::new() };
    let Some(a) = find_bytes(state, b"<PluginName>", chunk) else { return String::new() };
    let Some(b) = find_bytes(state, b"</PluginName>", a) else { return String::new() };
    xml_unescape(trim_text(&String::from_utf8_lossy(&state[a + 12..b])))
}

// The text of the active setup's <Parameters> block of a Waves preset chunk.
pub fn waves_parameters_text(state: &[u8]) -> String {
    let Some(start) = find_bytes(state, b"<PresetChunkXMLTree", 0) else { return String::new() };
    let xml = String::from_utf8_lossy(&state[start..]).into_owned();
    let mut setup = "SETUP_A";
    if let Some(a) = xml.find("<ActiveSetup>") {
        if let Some(b) = xml[a..].find("</ActiveSetup>") {
            setup = trim_text(&xml[a + 13..a + b]);
        }
    }
    let Some(data) = xml.find(&format!("<PresetData Setup=\"{setup}\"")) else { return String::new() };
    let Some(params) = xml[data..].find("<Parameters") else { return String::new() };
    let params = data + params;
    let Some(open) = xml[params..].find('>') else { return String::new() };
    let Some(close) = xml[params..].find("</Parameters>") else { return String::new() };
    if close < open {
        return String::new();
    }
    xml[params + open + 1..params + close].to_string()
}

// Waves' parameter values in their real-world units ("*" and non-numbers are NaN).
pub fn waves_real_world_params(state: &[u8]) -> Vec<f64> {
    let text = waves_parameters_text(state);
    let mut values = Vec::new();
    for token in text.split_whitespace() {
        if token == "*" {
            values.push(f64::NAN);
            continue;
        }
        values.push(token.parse::<f64>().unwrap_or(f64::NAN));
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_name_and_real_world_values() {
        let state = b"junk<PresetChunkXMLTree><ActiveSetup>SETUP_A</ActiveSetup>\
<PluginName>SSL &amp; Comp</PluginName>\
<PresetData Setup=\"SETUP_A\"><Parameters> 1.5 * abc 2 </Parameters></PresetData>";
        assert_eq!(waves_plugin_name(state), "SSL & Comp");
        let values = waves_real_world_params(state);
        assert_eq!(values.len(), 4);
        assert_eq!(values[0], 1.5);
        assert!(values[1].is_nan());
        assert!(values[2].is_nan());
        assert_eq!(values[3], 2.0);
        assert_eq!(waves_plugin_name(b"nothing"), "");
    }

    #[test]
    fn juce_xml_attributes() {
        let state = b"VC2!\0\0\0\0<?xml version=\"1.0\"?><Plugin Name=\"Pro-Q &amp; 3\" Version='2' on=\"1\"/>";
        let attrs = juce_xml_state_attributes(state);
        assert_eq!(
            attrs,
            vec![
                ("Name".to_string(), "Pro-Q & 3".to_string()),
                ("Version".to_string(), "2".to_string()),
                ("on".to_string(), "1".to_string()),
            ]
        );
        assert!(juce_xml_state_attributes(b"no xml here").is_empty());
    }
}
