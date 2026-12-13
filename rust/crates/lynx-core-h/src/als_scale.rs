//! The project key as Live's scale in .als XML: pure snippet functions, the part of
//! `mt190o_live_scales_and_the_project_key_in_als` that belongs to this crate. Port of
//! `writeLiveScale` (`core/AlsExport.cpp`) and `liveScaleOf` (`core/AlsImport.cpp`).
//!
//! Live 12 writes, beside the set's `InKey` (per MIDI clip: `IsInKey`):
//! `<ScaleInformation><Root Value="2" /><Name Value="22" /></ScaleInformation>` — Root 0 = C … 11,
//! Name = the index into Live's scale chooser ([`crate::live_scales`]). Live 11 holds clip scales
//! only, as `<RootNote Value="2" /><Name Value="Bhairav" />` (the name as text). A project with no
//! key, or a scale Live has none like, is written with Scale Mode off: the flag element alone,
//! `Value="false"`, and no `ScaleInformation`.
//!
//! The full ALS reader/writer stays in `lynx-formats`; it only has to splice these snippets into
//! the LiveSet / MidiClip elements it already builds (see PORTING.md).

use crate::live_scales::{index_for, index_of_name, key_for, scales, Key};

/// `writeLiveScale`: the `ScaleInformation` + flag pair for `key` under flag element `member`
/// (`"InKey"` for the set, `"IsInKey"` for a clip). `live11`: RootNote + the scale's name as text,
/// else Root + the chooser index. No key / no such Live scale: only `<member Value="false" />`.
pub fn write_live_scale(key: Option<Key>, member: &str, live11: bool) -> String {
    let index = key.and_then(|k| {
        let i = index_for(&k);
        if i >= 0 { Some((k, i)) } else { None }
    });
    match index {
        None => format!("<{member} Value=\"false\" />"),
        Some((k, i)) => {
            let info = if live11 {
                format!(
                    "<ScaleInformation><RootNote Value=\"{}\" /><Name Value=\"{}\" /></ScaleInformation>",
                    k.root,
                    scales()[i as usize].name
                )
            } else {
                format!(
                    "<ScaleInformation><Root Value=\"{}\" /><Name Value=\"{}\" /></ScaleInformation>",
                    k.root, i
                )
            };
            format!("{info}<{member} Value=\"true\" />")
        }
    }
}

/// The `Value` attribute of the first `<tag …>` element in `xml` ("" when the element has none).
fn value_of(xml: &str, tag: &str) -> Option<String> {
    let needle = format!("<{tag}");
    let start = xml.find(&needle)? + needle.len();
    let rest = &xml[start..];
    // the tag must end here (space, `>` or `/`), so `Root` does not match `RootNote`
    match rest.chars().next() {
        Some(' ') | Some('>') | Some('/') | None => {}
        _ => return value_of(&xml[start..], tag),
    }
    let v = rest.find("Value=\"")?;
    let after = &rest[v + "Value=\"".len()..];
    let end = after.find('"')?;
    Some(after[..end].to_string())
}

/// `liveScaleOf`: a set's or clip's `ScaleInformation` as a project key; None when there is none,
/// or FL's list has no scale with the same degrees. Root falls back to RootNote, then 0; a purely
/// numeric Name is the Live 12 index, any other text the Live 11 name.
pub fn live_scale_of(xml: &str) -> Option<Key> {
    let start = xml.find("<ScaleInformation")?;
    let block = &xml[start..];
    let block = match block.find("</ScaleInformation>") {
        Some(end) => &block[..end],
        None => block,
    };
    let name = value_of(block, "Name").unwrap_or_default();
    let numeric = !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit());
    let index = if numeric {
        name.parse::<i32>().ok()? // (an overflowing index is no scale either way)
    } else {
        index_of_name(&name)
    };
    let root_text = value_of(block, "Root").or_else(|| value_of(block, "RootNote"));
    let root = root_text.and_then(|t| t.parse::<f64>().ok()).map(|n| n as i32).unwrap_or(0);
    key_for(root, index)
}

/// Whether the flag element `member` (`InKey` / `IsInKey`) in `xml` is switched on.
pub fn scale_mode_on(xml: &str, member: &str) -> bool {
    let needle = format!("<{member}");
    let Some(start) = xml.find(&needle) else { return false };
    let rest = &xml[start + needle.len()..];
    match rest.chars().next() {
        Some(' ') | Some('>') | Some('/') | None => {}
        _ => return false,
    }
    let end = rest.find(|c| c == '>' ).map(|e| &rest[..e]).unwrap_or(rest);
    end.contains("Value=\"true\"")
}
