//! The parts of a DAWproject archive that the model boundary of `lynx-formats` does not carry: the
//! launcher's scenes (the clip grid), audio warp markers, the plug-in state files under `plugins/`, and
//! the mapping of DAWproject's built-in devices to LYNX's effect kinds and parameters.
//!
//! This is an additive layer: `read` gathers the extras from an archive, `to_archive` writes them back
//! into a project XML (and the ZIP), so nothing is silently dropped on the way through.

use crate::dawproject_helpers::{lin_value, number_of};
use lynx_formats::xml::{Document, Element, escape};
use lynx_formats::zip::{self, NewEntry};
use std::collections::BTreeMap;

fn num(e: &Element, attr: &str, fallback: f64) -> f64 {
    if e.has_attr(attr) { number_of(&e.attr(attr), fallback) } else { fallback }
}

/// `#RRGGBB` as `0xFFRRGGBB`; anything else is 0.
pub fn colour_of(text: &str) -> u32 {
    if text.len() != 7 || !text.starts_with('#') {
        return 0;
    }
    let mut v = 0u32;
    for c in text[1..].chars() {
        let d = match c {
            '0'..='9' => c as u32 - '0' as u32,
            'a'..='f' => c as u32 - 'a' as u32 + 10,
            'A'..='F' => c as u32 - 'A' as u32 + 10,
            _ => return 0,
        };
        v = v * 16 + d;
    }
    0xFF00_0000 | v
}

fn colour_attr(argb: u32) -> String {
    format!("#{:06x}", argb & 0x00FF_FFFF)
}

/// A warp marker: where a beat of the clip lands in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpPoint {
    pub beats: f64,
    pub seconds: f64,
}

/// The warp markers of one audio clip.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpSet {
    pub clip_name: String,
    pub file_path: String,
    pub points: Vec<WarpPoint>,
}

/// A scene's follow action (LYNX's extension: DAWproject itself has none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneFollow {
    pub enabled: bool,
    pub time: f64, // beats
    pub linked: bool,
    pub iterations: i32,
    pub action_a: i32,
    pub action_b: i32,
    pub chance_a: f64,
    pub chance_b: f64,
    pub jump_a: i32,
    pub jump_b: i32,
}

/// A scene's clip slot.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneClip {
    pub name: String,
    pub time: f64,
    pub duration: f64,
    pub play_start: f64,
    pub loop_start: f64,
    pub loop_end: f64,
    pub colour: u32,
    pub content_time_unit: String,
    /// The clip has a loop region (`loopStart` and `loopEnd` were both given).
    pub looped: bool,
    /// Where `playStart` falls inside the loop, in ticks (the slot's Start marker).
    pub start_marker: i64,
}

/// One slot of a scene: the track it is on, its stop button and its clip.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSlot {
    pub track: String,
    pub has_stop: bool,
    pub clip: Option<SceneClip>,
}

/// A launcher scene (a column of the clip grid).
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub name: String,
    pub colour: u32,
    pub follow: Option<SceneFollow>,
    pub slots: Vec<SceneSlot>,
}

/// A VCA fader (LYNX's own: DAWproject has none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VcaFader {
    pub name: String,
    pub colour: u32,
    /// Fader position (1.0 = 0 dB).
    pub level: f64,
    pub muted: bool,
    /// Mixer inserts it controls.
    pub members: Vec<i32>,
    /// The VCA it follows, -1 = none.
    pub parent: i32,
}

/// One legacy Pattern Block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatternBlock {
    pub pattern: i32,
    pub start: i64,
    pub muted: bool,
}

/// An alternate arrangement's saved shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrangementInfo {
    pub name: String,
    pub loop_start: i64,
    pub loop_end: i64,
    pub pattern_blocks: Vec<PatternBlock>,
}

/// The Playlist's looped section.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongLoop {
    pub start: i64,
    pub end: i64,
    pub off: bool,
}

/// One point of the arrangement's tempo automation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TempoPoint {
    pub time: f64,
    pub bpm: f64,
    pub linear: bool,
}

/// One point of the arrangement's time-signature automation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignaturePoint {
    pub time: f64,
    pub numerator: i32,
    pub denominator: i32,
}

/// Everything the model boundary does not hold, gathered from one archive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DawProjectExtras {
    pub scenes: Vec<Scene>,
    pub warps: Vec<WarpSet>,
    /// Archive path (`plugins/…`) → the plug-in state file's bytes.
    pub plugin_states: BTreeMap<String, Vec<u8>>,
    pub vca_faders: Vec<VcaFader>,
    pub arrangements: Vec<ArrangementInfo>,
    pub current_arrangement: usize,
    pub pattern_blocks: Vec<PatternBlock>,
    pub song_loop: Option<SongLoop>,
    pub tempo_points: Vec<TempoPoint>,
    /// `beats` or `seconds` (the TempoAutomation's `timeUnit`).
    pub tempo_time_unit: String,
    pub signature_points: Vec<SignaturePoint>,
    /// `beats` or `seconds` (the TimeSignatureAutomation's `timeUnit`).
    pub signature_time_unit: String,
}

// ---------------------------------------------------------------------------
// reading

fn read_scenes(root: &Element<'_>, bpm: f64) -> Vec<Scene> {
    let Some(scenes) = root.child("Scenes") else { return Vec::new() };
    let mut out: Vec<Scene> = scenes
        .children("Scene")
        .iter()
        .map(|s| Scene { name: s.attr("name"), colour: colour_of(&s.attr("color")), follow: read_follow(&s), slots: Vec::new() })
        .collect();
    fn walk(e: &Element<'_>, track: &str, scene: i32, bpm: f64, out: &mut [Scene]) {
        for c in e.children("") {
            match c.name() {
                "Scene" => walk(&c, track, scene + 1, bpm, out),
                "Lanes" => {
                    let t = if c.has_attr("track") { c.attr("track") } else { track.to_string() };
                    walk(&c, &t, scene, bpm, out);
                }
                "ClipSlot" => {
                    let Some(entry) = out.get_mut(scene.max(0) as usize) else { continue };
                    let t = if c.has_attr("track") { c.attr("track") } else { track.to_string() };
                    let clip = c.child("Clip").map(|cl| {
                        let content_time_unit = cl.attr("contentTimeUnit");
                        let seconds = content_time_unit == "seconds";
                        let per_beat = if seconds { bpm / 60.0 } else { 1.0 };
                        let looped = cl.has_attr("loopStart") && cl.has_attr("loopEnd");
                        let ls = num(&cl, "loopStart", 0.0) * per_beat * 960.0;
                        let le = num(&cl, "loopEnd", 0.0) * per_beat * 960.0;
                        let start_marker = if looped && le > ls {
                            ((num(&cl, "playStart", 0.0) * per_beat * 960.0 - ls) as i64).clamp(0, (le - ls) as i64 - 1)
                        } else {
                            0
                        };
                        SceneClip {
                            name: cl.attr("name"),
                            time: num(&cl, "time", 0.0),
                            duration: num(&cl, "duration", 0.0),
                            play_start: num(&cl, "playStart", 0.0),
                            loop_start: num(&cl, "loopStart", 0.0),
                            loop_end: num(&cl, "loopEnd", 0.0),
                            colour: colour_of(&cl.attr("color")),
                            content_time_unit,
                            looped,
                            start_marker,
                        }
                    });
                    entry.slots.push(SceneSlot { track: t, has_stop: c.attr("hasStop") == "true", clip });
                }
                _ => walk(&c, track, scene, bpm, out),
            }
        }
    }
    walk(&scenes, "", -1, bpm.max(1.0), &mut out);
    out
}

/// The scene's follow action from LYNX's optional `<FollowAction>` extension element.
fn read_follow(e: &Element<'_>) -> Option<SceneFollow> {
    let f = e.child("FollowAction")?;
    Some(SceneFollow {
        enabled: f.attr("enabled") == "true",
        time: num(&f, "time", 0.0),
        linked: f.attr("linked") == "true",
        iterations: num(&f, "iterations", 0.0) as i32,
        action_a: num(&f, "actionA", 0.0) as i32,
        action_b: num(&f, "actionB", 0.0) as i32,
        chance_a: num(&f, "chanceA", 0.0),
        chance_b: num(&f, "chanceB", 0.0),
        jump_a: num(&f, "jumpA", 0.0) as i32,
        jump_b: num(&f, "jumpB", 0.0) as i32,
    })
}

fn read_warps(root: &Element<'_>, bpm: f64) -> Vec<WarpSet> {
    let mut out = Vec::new();
    fn walk(e: &Element<'_>, clip_name: &str, bpm: f64, out: &mut Vec<WarpSet>) {
        for c in e.children("") {
            let name = if c.name() == "Clip" && c.has_attr("name") { c.attr("name") } else { clip_name.to_string() };
            if c.name() == "Warps" {
                let content_seconds = c.attr("contentTimeUnit") != "beats";
                let time_seconds = c.attr("timeUnit") == "seconds";
                let file_path = c.child("Audio").and_then(|a| a.child("File")).map(|f| f.attr("path")).unwrap_or_default();
                let points = c
                    .children("Warp")
                    .iter()
                    .map(|w| {
                        let ct = num(w, "contentTime", 0.0);
                        let seconds = if content_seconds { ct } else { ct * 60.0 / bpm };
                        let t = num(w, "time", 0.0);
                        let beats = if time_seconds { t * bpm / 60.0 } else { t };
                        WarpPoint { beats, seconds }
                    })
                    .collect();
                out.push(WarpSet { clip_name: name.clone(), file_path, points });
                continue;
            }
            walk(&c, &name, bpm, out);
        }
    }
    walk(root, "", bpm.max(1.0), &mut out);
    out
}

fn read_plugin_states(reader: &zip::Reader<'_>) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for (i, entry) in reader.entries().iter().enumerate() {
        if entry.name.starts_with("plugins/") && !entry.is_directory() {
            if let Ok(bytes) = reader.extract(i, 512 << 20) {
                out.insert(entry.name.clone(), bytes);
            }
        }
    }
    out
}

fn read_block(b: &Element<'_>) -> PatternBlock {
    PatternBlock { pattern: num(b, "pattern", 0.0) as i32, start: num(b, "start", 0.0) as i64, muted: b.attr("muted") == "true" }
}

/// The arrangement's tempo and time-signature automation (the model keeps only markers).
fn read_arrangement_automation(root: &Element<'_>, out: &mut DawProjectExtras) {
    let Some(arr) = root.child("Arrangement") else { return };
    if let Some(ta) = arr.child("TempoAutomation") {
        out.tempo_time_unit = if ta.has_attr("timeUnit") { ta.attr("timeUnit") } else { "beats".into() };
        out.tempo_points = ta
            .children("RealPoint")
            .iter()
            .map(|p| TempoPoint { time: num(&p, "time", 0.0), bpm: num(&p, "value", 120.0), linear: p.attr("interpolation") == "linear" })
            .collect();
        out.tempo_points.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    }
    if let Some(tsa) = arr.child("TimeSignatureAutomation") {
        out.signature_time_unit = if tsa.has_attr("timeUnit") { tsa.attr("timeUnit") } else { "beats".into() };
        out.signature_points = tsa
            .children("TimeSignaturePoint")
            .iter()
            .map(|p| SignaturePoint {
                time: num(&p, "time", 0.0),
                numerator: num(&p, "numerator", 4.0) as i32,
                denominator: num(&p, "denominator", 4.0) as i32,
            })
            .collect();
    }
}

/// LYNX's own extension element: the data DAWproject has no place for (VCAs, arrangements, blocks, loop).
fn read_lynx_extras(root: &Element<'_>, out: &mut DawProjectExtras) {
    let Some(e) = root.child("LynxExtras") else { return };
    for v in e.children("Vca") {
        out.vca_faders.push(VcaFader {
            name: v.attr("name"),
            colour: colour_of(&v.attr("color")),
            level: num(&v, "level", 1.0),
            muted: v.attr("muted") == "true",
            members: v.children("Member").iter().map(|m| num(&m, "insert", 0.0) as i32).collect(),
            parent: num(&v, "parent", -1.0) as i32,
        });
    }
    for a in e.children("Arrangement") {
        out.arrangements.push(ArrangementInfo {
            name: a.attr("name"),
            loop_start: num(&a, "loopStart", 0.0) as i64,
            loop_end: num(&a, "loopEnd", 0.0) as i64,
            pattern_blocks: a.children("PatternBlock").iter().map(read_block).collect(),
        });
        if a.attr("current") == "true" {
            out.current_arrangement = out.arrangements.len() - 1;
        }
    }
    out.pattern_blocks = e.children("PatternBlock").iter().map(read_block).collect();
    if let Some(l) = e.child("SongLoop") {
        out.song_loop = Some(SongLoop { start: num(&l, "start", 0.0) as i64, end: num(&l, "end", 0.0) as i64, off: l.attr("off") == "true" });
    }
}

impl DawProjectExtras {
    /// Gathers the extras from a `.dawproject` archive.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let reader = zip::Reader::open(bytes).map_err(|e| format!("not a DAWproject file: {e}"))?;
        let project = reader.extract_name("project.xml", 512 << 20).map_err(|e| format!("no project.xml: {e}"))?;
        let text = String::from_utf8(project).map_err(|_| "project.xml is not UTF-8".to_string())?;
        let mut doc = Document::default();
        doc.parse(text).map_err(|e| format!("project.xml is not valid XML: {e}"))?;
        let root = doc.root().ok_or_else(|| "project.xml is empty".to_string())?;
        let bpm = root
            .child("Transport")
            .and_then(|t| t.child("Tempo"))
            .map(|t| num(&t, "value", 120.0))
            .unwrap_or(120.0);
        let mut extras = Self {
            scenes: read_scenes(&root, bpm),
            warps: read_warps(&root, bpm),
            plugin_states: read_plugin_states(&reader),
            ..Default::default()
        };
        read_lynx_extras(&root, &mut extras);
        read_arrangement_automation(&root, &mut extras);
        Ok(extras)
    }
}

// ---------------------------------------------------------------------------
// writing

fn scene_follow_xml(f: &SceneFollow) -> String {
    format!(
        "<FollowAction enabled=\"{}\" time=\"{}\" linked=\"{}\" iterations=\"{}\" actionA=\"{}\" actionB=\"{}\" chanceA=\"{}\" chanceB=\"{}\" jumpA=\"{}\" jumpB=\"{}\"/>",
        f.enabled, f.time, f.linked, f.iterations, f.action_a, f.action_b, f.chance_a, f.chance_b, f.jump_a, f.jump_b
    )
}

fn scenes_xml(scenes: &[Scene]) -> String {
    let mut out = String::from("<Scenes>\n");
    for s in scenes {
        out.push_str("<Scene name=\"");
        out.push_str(&escape(&s.name));
        out.push('"');
        if s.colour != 0 {
            out.push_str(&format!(" color=\"{}\"", colour_attr(s.colour)));
        }
        out.push('>');
        if let Some(f) = &s.follow {
            out.push_str(&scene_follow_xml(f));
        }
        out.push_str("<Lanes>\n");
        for slot in &s.slots {
            match &slot.clip {
                Some(c) => {
                    out.push_str(&format!(
                        "<ClipSlot track=\"{}\" hasStop=\"{}\"><Clip name=\"{}\" time=\"{}\" duration=\"{}\" playStart=\"{}\" loopStart=\"{}\" loopEnd=\"{}\"",
                        escape(&slot.track),
                        slot.has_stop,
                        escape(&c.name),
                        c.time,
                        c.duration,
                        c.play_start,
                        c.loop_start,
                        c.loop_end
                    ));
                    if c.colour != 0 {
                        out.push_str(&format!(" color=\"{}\"", colour_attr(c.colour)));
                    }
                    if !c.content_time_unit.is_empty() {
                        out.push_str(&format!(" contentTimeUnit=\"{}\"", escape(&c.content_time_unit)));
                    }
                    out.push_str("/></ClipSlot>\n");
                }
                None => out.push_str(&format!(
                    "<ClipSlot track=\"{}\" hasStop=\"{}\"/>\n",
                    escape(&slot.track),
                    slot.has_stop
                )),
            }
        }
        out.push_str("</Lanes></Scene>\n");
    }
    out.push_str("</Scenes>");
    out
}

fn warp_points_xml(set: &WarpSet) -> String {
    let mut out = String::new();
    for p in &set.points {
        out.push_str(&format!("<Warp time=\"{}\" contentTime=\"{}\"/>", p.beats, p.seconds));
    }
    out
}

/// Replaces `<tag>…</tag>` (or `<tag/>`) with `replacement`, or appends it before `</Project>`.
fn replace_or_append(xml: &str, tag: &str, replacement: &str) -> String {
    if let Some(start) = xml.find(&format!("<{tag}")) {
        let after = &xml[start..];
        let close = format!("</{tag}>");
        if let Some(rel) = after.find(&close) {
            let end = start + rel + close.len();
            return format!("{}{}{}", &xml[..start], replacement, &xml[end..]);
        }
        if let Some(gt) = after.find('>') {
            if after[..gt].ends_with('/') {
                let end = start + gt + 1;
                return format!("{}{}{}", &xml[..start], replacement, &xml[end..]);
            }
        }
    }
    match xml.rfind("</Project>") {
        Some(pos) => format!("{}{}{}", &xml[..pos], replacement, &xml[pos..]),
        None => format!("{xml}{replacement}"),
    }
}

/// Wraps the audio clip's `<Audio>…</Audio>` in a `<Warps>` with the markers.
fn insert_warps(xml: &str, set: &WarpSet) -> String {
    let anchor = format!("path=\"{}\"", escape(&set.file_path));
    let Some(p) = xml.find(&anchor) else { return xml.to_string() };
    let Some(audio_start) = xml[..p].rfind("<Audio") else { return xml.to_string() };
    let Some(close) = xml[p..].find("</Audio>") else { return xml.to_string() };
    let audio_end = p + close + "</Audio>".len();
    let audio = &xml[audio_start..audio_end];
    let warps = format!(
        "<Warps timeUnit=\"beats\" contentTimeUnit=\"seconds\">{audio}{}</Warps>",
        warp_points_xml(set)
    );
    format!("{}{}{}", &xml[..audio_start], warps, &xml[audio_end..])
}

fn block_xml(b: &PatternBlock) -> String {
    format!("<PatternBlock pattern=\"{}\" start=\"{}\" muted=\"{}\"/>", b.pattern, b.start, b.muted)
}

/// LYNX's extension element for the data DAWproject drops; `None` when there is nothing to keep.
fn lynx_extras_xml(x: &DawProjectExtras) -> Option<String> {
    if x.vca_faders.is_empty() && x.arrangements.is_empty() && x.pattern_blocks.is_empty() && x.song_loop.is_none() {
        return None;
    }
    let mut out = String::from("<LynxExtras>");
    for v in &x.vca_faders {
        out.push_str(&format!(
            "<Vca name=\"{}\" color=\"{}\" level=\"{}\" muted=\"{}\" parent=\"{}\">",
            escape(&v.name),
            colour_attr(v.colour),
            v.level,
            v.muted,
            v.parent
        ));
        for m in &v.members {
            out.push_str(&format!("<Member insert=\"{m}\"/>"));
        }
        out.push_str("</Vca>");
    }
    for (i, a) in x.arrangements.iter().enumerate() {
        out.push_str(&format!(
            "<Arrangement name=\"{}\" loopStart=\"{}\" loopEnd=\"{}\" current=\"{}\">",
            escape(&a.name),
            a.loop_start,
            a.loop_end,
            i == x.current_arrangement
        ));
        for b in &a.pattern_blocks {
            out.push_str(&block_xml(b));
        }
        out.push_str("</Arrangement>");
    }
    for b in &x.pattern_blocks {
        out.push_str(&block_xml(b));
    }
    if let Some(l) = &x.song_loop {
        out.push_str(&format!("<SongLoop start=\"{}\" end=\"{}\" off=\"{}\"/>", l.start, l.end, l.off));
    }
    out.push_str("</LynxExtras>");
    Some(out)
}

fn tempo_xml(x: &DawProjectExtras) -> String {
    let mut out = String::new();
    if !x.tempo_points.is_empty() {
        out.push_str(&format!("<TempoAutomation unit=\"bpm\" timeUnit=\"{}\">", escape(&x.tempo_time_unit)));
        for p in &x.tempo_points {
            out.push_str(&format!(
                "<RealPoint time=\"{}\" value=\"{}\"{}/>",
                p.time,
                p.bpm,
                if p.linear { " interpolation=\"linear\"" } else { "" }
            ));
        }
        out.push_str("</TempoAutomation>");
    }
    if !x.signature_points.is_empty() {
        out.push_str(&format!("<TimeSignatureAutomation timeUnit=\"{}\">", escape(&x.signature_time_unit)));
        for p in &x.signature_points {
            out.push_str(&format!(
                "<TimeSignaturePoint time=\"{}\" numerator=\"{}\" denominator=\"{}\"/>",
                p.time, p.numerator, p.denominator
            ));
        }
        out.push_str("</TimeSignatureAutomation>");
    }
    out
}

/// Removes the first `<tag>…</tag>` (or `<tag/>`).
fn remove_element(xml: &str, tag: &str) -> String {
    let Some(start) = xml.find(&format!("<{tag}")) else { return xml.to_string() };
    let after = &xml[start..];
    let close = format!("</{tag}>");
    if let Some(rel) = after.find(&close) {
        let end = start + rel + close.len();
        return format!("{}{}", &xml[..start], &xml[end..]);
    }
    if let Some(gt) = after.find('>') {
        if after[..gt].ends_with('/') {
            let end = start + gt + 1;
            return format!("{}{}", &xml[..start], &xml[end..]);
        }
    }
    xml.to_string()
}

/// Inserts `fragment` before the container's closing tag, opening an empty container if needed.
fn insert_into_element(xml: &str, container: &str, fragment: &str) -> String {
    if fragment.is_empty() {
        return xml.to_string();
    }
    let close = format!("</{container}>");
    if let Some(pos) = xml.rfind(&close) {
        return format!("{}{}{}", &xml[..pos], fragment, &xml[pos..]);
    }
    let open = format!("<{container}");
    if let Some(start) = xml.find(&open) {
        if let Some(gt) = xml[start..].find('>') {
            let end = start + gt + 1;
            if xml[start..end].trim_end_matches('>').trim_end().ends_with('/') {
                return format!("{}<{container}>{fragment}</{container}>{}", &xml[..start], &xml[end..]);
            }
        }
    }
    let block = format!("<{container}>{fragment}</{container}>");
    match xml.rfind("</Project>") {
        Some(pos) => format!("{}{}{}", &xml[..pos], block, &xml[pos..]),
        None => format!("{xml}{block}"),
    }
}

/// Injects the extras into a `project.xml` text (LYNX's extension data, warps, scenes, automation).
pub fn inject_extras(project_xml: &str, extras: &DawProjectExtras) -> String {
    let mut xml = project_xml.to_string();
    for set in &extras.warps {
        xml = insert_warps(&xml, set);
    }
    if !extras.scenes.is_empty() {
        xml = replace_or_append(&xml, "Scenes", &scenes_xml(&extras.scenes));
    }
    // before LynxExtras: its <Arrangement> elements are not the project's, so the tempo lookup
    // must not find one of those closing tags first
    let automation = tempo_xml(extras);
    if !automation.is_empty() {
        let stripped = remove_element(&remove_element(&xml, "TempoAutomation"), "TimeSignatureAutomation");
        xml = insert_into_element(&stripped, "Arrangement", &automation);
    }
    if let Some(lynx) = lynx_extras_xml(extras) {
        xml = replace_or_append(&xml, "LynxExtras", &lynx);
    }
    xml
}

impl DawProjectExtras {
    /// Injects the extras into a `project.xml` text (LYNX's extension data, warps, then scenes).
    pub fn inject(&self, project_xml: &str) -> String {
        inject_extras(project_xml, self)
    }

    /// Writes a complete archive: the given project and metadata XML with the extras injected, plus the
    /// plug-in state files.
    pub fn to_archive(&self, project_xml: &str, metadata_xml: &str) -> Vec<u8> {
        let mut entries = vec![
            NewEntry { name: "project.xml".into(), data: self.inject(project_xml).into_bytes() },
            NewEntry { name: "metadata.xml".into(), data: metadata_xml.as_bytes().to_vec() },
        ];
        for (path, bytes) in &self.plugin_states {
            entries.push(NewEntry { name: path.clone(), data: bytes.clone() });
        }
        zip::write(&entries).unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// device mapping

/// A DAWproject built-in device mapped to one of LYNX's effects and its named parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct MappedDevice {
    /// `lynx-formats`' effect kind name (`kind_name` of the effect's menu name).
    pub kind: &'static str,
    /// The source values under their own unit-bearing names (always kept, so nothing is lost).
    pub params: BTreeMap<String, f64>,
    /// The effect's parameter index → normalised 0..1 value, for the effects whose table is ported.
    pub normalized: BTreeMap<usize, f32>,
}

fn value(e: &Element<'_>, child: &str) -> Option<(f64, String)> {
    let c = e.child(child)?;
    c.has_attr("value").then(|| (num(&c, "value", 0.0), c.attr("unit")))
}

fn db_of(v: f64, unit: &str) -> f64 {
    if unit == "linear" {
        if v <= 0.0 { -200.0 } else { 20.0 * v.log10() }
    } else {
        v
    }
}

fn db(e: &Element<'_>, child: &str, fallback: f64) -> f64 {
    value(e, child).map(|(v, u)| db_of(v, &u)).unwrap_or(fallback)
}

fn ms(e: &Element<'_>, child: &str, fallback: f64) -> f64 {
    value(e, child).map(|(v, u)| if u == "seconds" || u.is_empty() { v * 1000.0 } else { v }).unwrap_or(fallback)
}

fn ratio(e: &Element<'_>, child: &str, fallback: f64) -> f64 {
    value(e, child)
        .map(|(v, u)| if u == "percent" { if v >= 99.999 { 1.0e9 } else { 100.0 / (100.0 - v) } } else { v })
        .unwrap_or(fallback)
}

/// Maps DAWproject's generic built-in devices (`Compressor`, `Limiter`, `NoiseGate`, `Equalizer`) to
/// LYNX's effects. The parameter names are the source units, so nothing is lost; `normalized` is
/// filled where the effect's parameter table is available in Rust (the Apex limiter).
pub fn map_builtin_device(d: &Element<'_>) -> Option<MappedDevice> {
    let mut params = BTreeMap::new();
    let mut normalized = BTreeMap::new();
    let kind = match d.name() {
        "Compressor" => {
            use crate::effect_laws::crest;
            let threshold = db(d, "Threshold", 0.0);
            let r = ratio(d, "Ratio", 4.0);
            let attack = ms(d, "Attack", 10.0);
            let release = ms(d, "Release", 100.0);
            let output = db(d, "OutputGain", 0.0);
            params.insert("input_gain_db".into(), db(d, "InputGain", 0.0));
            params.insert("threshold_db".into(), threshold);
            params.insert("ratio".into(), r);
            params.insert("attack_ms".into(), attack);
            params.insert("release_ms".into(), release);
            params.insert("output_gain_db".into(), output);
            normalized.insert(crest::STYLE, crest::style_value(0)); // Clean
            normalized.insert(crest::VOICING, 0.0);
            normalized.insert(crest::THRESHOLD, lin_value(threshold, -60.0, 0.0));
            normalized.insert(crest::RATIO, if r >= 1.0e6 { 1.0 } else { crest::ratio_value(r.clamp(1.0, 100.0)) });
            normalized.insert(crest::ATTACK, crest::attack_value(attack));
            normalized.insert(crest::RELEASE, crest::release_value(release));
            normalized.insert(crest::OUTPUT, lin_value(output, -36.0, 36.0));
            // C++ sets autoGain only when an AutoMakeup child is present.
            if let Some(am) = d.child("AutoMakeup") {
                let auto = am.attr("value") == "true" || am.attr("value") == "1";
                params.insert("auto_makeup".into(), if auto { 1.0 } else { 0.0 });
                normalized.insert(crest::AUTO_GAIN, if auto { 1.0 } else { 0.0 });
            }
            "crest_compressor"
        }
        "Limiter" => {
            use lynx_dsp::apex_limiter::{self as apex, param as p};
            let input = db(d, "InputGain", 0.0);
            let output = db(d, "OutputGain", 0.0);
            let threshold = db(d, "Threshold", 0.0);
            let release = ms(d, "Release", 100.0);
            params.insert("input_gain_db".into(), input);
            params.insert("output_gain_db".into(), output);
            params.insert("threshold_db".into(), threshold);
            params.insert("gain_db".into(), input + output);
            params.insert("ceiling_db".into(), threshold + output);
            params.insert("release_ms".into(), release);
            // Apex sets its own attack, but the source value is kept (C++ notes it approximated).
            if d.child("Attack").is_some() {
                params.insert("attack_ms".into(), ms(d, "Attack", 0.0));
            }
            normalized.insert(p::GAIN, lin_value(input + output, 0.0, 30.0));
            normalized.insert(p::CEILING, lin_value(threshold + output, -30.0, 0.0));
            normalized.insert(p::RELEASE, apex::release_value(release));
            normalized.insert(p::STYLE, 0.0);
            "apex_limiter"
        }
        "NoiseGate" => {
            use crate::effect_laws::sentry;
            let threshold = db(d, "Threshold", -40.0);
            let r = ratio(d, "Ratio", 1.0e9);
            let range = db(d, "Range", -100.0).abs();
            let attack = ms(d, "Attack", 1.0);
            let release = ms(d, "Release", 100.0);
            params.insert("threshold_db".into(), threshold);
            params.insert("ratio".into(), r);
            params.insert("range_db".into(), range);
            params.insert("attack_ms".into(), attack);
            params.insert("release_ms".into(), release);
            normalized.insert(sentry::STYLE, sentry::style_value(0)); // Classic
            normalized.insert(sentry::THRESHOLD, lin_value(threshold, -60.0, 0.0));
            normalized.insert(sentry::RATIO, if r >= 1.0e6 { 1.0 } else { crate::effect_laws::crest::ratio_value(r.clamp(1.0, 100.0)) });
            normalized.insert(sentry::RANGE, if range >= 99.95 { 1.0 } else { lin_value(range, 0.0, 100.0) });
            normalized.insert(sentry::ATTACK, sentry::attack_value(attack));
            normalized.insert(sentry::RELEASE, sentry::release_value(release));
            "sentry_gate"
        }
        "Equalizer" => {
            use crate::effect_laws::facet::{self, Eq8Mode, Shape};
            let mut used = 0usize;
            for (b, band) in d.children("Band").iter().enumerate() {
                let prefix = format!("band{b}");
                let hz = band.child("Freq").map(|f| num(&f, "value", 1000.0)).unwrap_or(1000.0);
                let gain = db(band, "Gain", 0.0);
                let q = band.child("Q").map(|q| num(&q, "value", 0.7071)).unwrap_or(0.7071).max(0.025);
                let order = num(&band, "order", 2.0) as i32;
                params.insert(format!("{prefix}_type"), match band.attr("type").as_str() {
                    "highPass" => 1.0,
                    "lowPass" => 2.0,
                    "lowShelf" => 3.0,
                    "highShelf" => 4.0,
                    "notch" => 5.0,
                    "bell" => 6.0,
                    "bandPass" => 7.0,
                    _ => 0.0,
                });
                params.insert(format!("{prefix}_freq_hz"), hz);
                params.insert(format!("{prefix}_gain_db"), gain);
                params.insert(format!("{prefix}_q"), q);
                params.insert(format!("{prefix}_order"), order as f64);
                // the bands that reach Facet: an unknown type is left out (as the C++ notes)
                let mapped = match band.attr("type").as_str() {
                    "highPass" => Some((Shape::LowCut, if order >= 6 { Eq8Mode::LowCut48 } else { Eq8Mode::LowCut12 }, if order >= 6 { 48 } else { 12 })),
                    "lowPass" => Some((Shape::HighCut, if order >= 6 { Eq8Mode::HighCut48 } else { Eq8Mode::HighCut12 }, if order >= 6 { 48 } else { 12 })),
                    "lowShelf" => Some((Shape::LowShelf, Eq8Mode::LowShelf, 12)),
                    "highShelf" => Some((Shape::HighShelf, Eq8Mode::HighShelf, 12)),
                    "notch" => Some((Shape::Notch, Eq8Mode::Notch, 12)),
                    "bell" => Some((Shape::Bell, Eq8Mode::Bell, 12)),
                    _ => None,
                };
                let Some((shape, mode, slope)) = mapped else { continue };
                if used >= facet::BANDS {
                    continue;
                }
                // C++ `flag(e, "value", true)`: absent value = on, else only "true"/"1" = on.
                let on = band.child("Enabled").map(|e| !e.has_attr("value") || e.attr("value") == "true" || e.attr("value") == "1").unwrap_or(true);
                normalized.insert(facet::param(used, 0), facet::shape_value(shape));
                normalized.insert(facet::param(used, 1), facet::hz_value(hz));
                normalized.insert(facet::param(used, 2), facet::gain_value(if shape.has_gain() { gain } else { 0.0 }));
                normalized.insert(facet::param(used, 3), facet::q_value(facet::facet_q(mode, q, 1.0)));
                normalized.insert(facet::param(used, 4), facet::slope_value(slope));
                normalized.insert(facet::POWER_PARAM0 + used, if on { 0.0 } else { 1.0 });
                normalized.insert(facet::PLACEMENT_PARAM0 + used, facet::placement_value(0));
                used += 1;
            }
            for k in used..facet::BANDS {
                normalized.insert(facet::POWER_PARAM0 + k, 1.0); // the bands not used: off
            }
            params.insert("input_gain_db".into(), db(d, "InputGain", 0.0));
            normalized.insert(facet::OUTPUT_PARAM, lin_value(db(d, "OutputGain", 0.0), -24.0, 24.0));
            "facet_eq"
        }
        _ => return None,
    };
    Some(MappedDevice { kind, params, normalized })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(xml: &str) -> Document {
        let mut d = Document::default();
        d.parse(xml.to_string()).unwrap();
        d
    }

    fn base_project(body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/><Arrangement>{body}</Arrangement></Project>"#
        )
    }

    fn archive(project: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let mut entries = vec![NewEntry { name: "project.xml".into(), data: project.as_bytes().to_vec() }];
        for (name, data) in extra {
            entries.push(NewEntry { name: name.to_string(), data: data.to_vec() });
        }
        zip::write(&entries).unwrap()
    }

    #[test]
    fn colour_text_and_hex_parse_match_cpp() {
        // colourOf: exactly "#rrggbb", no trim, no sign
        assert_eq!(colour_of("#a2eabf"), 0xFFA2EABF);
        assert_eq!(colour_of("#A2EABF"), 0xFFA2EABF);
        assert_eq!(colour_of("#000000"), 0xFF00_0000);
        for bad in ["", "#", "a2eabf", "#a2eab", "#a2eabfg", "#+2eabf", " #a2eabf", "#a2eabf ", "#é2eabf"] {
            assert_eq!(colour_of(bad), 0, "text {bad:?}");
        }
        // colourText: lowercase, alpha dropped
        assert_eq!(colour_attr(0xFFA2EABF), "#a2eabf");
        assert_eq!(colour_attr(0x123456), "#123456");
    }

    #[test]
    fn scenes_round_trip() {
        let xml = r##"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/>
            <Scenes>
              <Scene name="A" color="#0000ff"><Lanes>
                <ClipSlot track="syn" hasStop="true"><Clip name="Loop A" time="0" duration="2" playStart="1" loopStart="0" loopEnd="2"/></ClipSlot>
                <ClipSlot track="gtr" hasStop="false"/>
              </Lanes></Scene>
              <Scene name="B"><Lanes/></Scene>
            </Scenes></Project>"##;
        let extras = DawProjectExtras::read(&archive(xml, &[])).unwrap();
        assert_eq!(extras.scenes.len(), 2);
        assert_eq!(extras.scenes[0].name, "A");
        assert_eq!(extras.scenes[0].colour, 0xFF0000FF);
        assert_eq!(extras.scenes[0].slots.len(), 2);
        assert_eq!(extras.scenes[0].slots[0].track, "syn");
        assert!(extras.scenes[0].slots[0].has_stop);
        assert_eq!(extras.scenes[0].slots[0].clip.as_ref().unwrap().name, "Loop A");
        assert_eq!(extras.scenes[0].slots[1].clip, None);
        // written back into a project without scenes: it reads the same
        let plain = r#"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/></Project>"#;
        let again = DawProjectExtras::read(&extras.to_archive(plain, "<MetaData/>")).unwrap();
        assert_eq!(again.scenes, extras.scenes);
    }

    #[test]
    fn scene_follow_and_clip_details_round_trip() {
        let xml = r##"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/>
            <Scenes><Scene name="A" color="#ff0000">
              <FollowAction enabled="true" time="8" linked="true" iterations="3" actionA="2" actionB="4" chanceA="0.75" chanceB="0.25" jumpA="1" jumpB="2"/>
              <Lanes><ClipSlot track="t" hasStop="true">
                <Clip name="L" time="4" duration="6" playStart="1" loopStart="0" loopEnd="2" color="#00ff00" contentTimeUnit="beats"/>
              </ClipSlot></Lanes></Scene></Scenes></Project>"##;
        let extras = DawProjectExtras::read(&archive(xml, &[])).unwrap();
        let sc = &extras.scenes[0];
        let follow = sc.follow.as_ref().unwrap();
        assert!(follow.enabled && follow.linked);
        assert_eq!(follow.time, 8.0);
        assert_eq!(follow.iterations, 3);
        assert_eq!((follow.action_a, follow.action_b), (2, 4));
        assert_eq!((follow.chance_a, follow.chance_b), (0.75, 0.25));
        assert_eq!((follow.jump_a, follow.jump_b), (1, 2));
        let c = sc.slots[0].clip.as_ref().unwrap();
        assert!(c.looped);
        assert_eq!(c.colour, 0xFF00FF00);
        assert_eq!(c.content_time_unit, "beats");
        assert_eq!(c.start_marker, 960); // playStart 1 beat into a [0, 2) loop
        let plain = r#"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/></Project>"#;
        let again = DawProjectExtras::read(&extras.to_archive(plain, "")).unwrap();
        assert_eq!(again.scenes, extras.scenes);
    }

    #[test]
    fn arrangement_extras_round_trip() {
        let extras = DawProjectExtras {
            vca_faders: vec![VcaFader {
                name: "Drums".into(),
                colour: 0xFF112233,
                level: 0.7,
                muted: true,
                members: vec![1, 3],
                parent: -1,
            }],
            arrangements: vec![
                ArrangementInfo { name: "A".into(), loop_start: 0, loop_end: 3840, pattern_blocks: vec![PatternBlock { pattern: 1, start: 960, muted: false }] },
                ArrangementInfo { name: "B".into(), loop_start: 1920, loop_end: 7680, pattern_blocks: vec![] },
            ],
            current_arrangement: 1,
            pattern_blocks: vec![PatternBlock { pattern: 2, start: 1920, muted: true }],
            song_loop: Some(SongLoop { start: 0, end: 3840, off: true }),
            ..Default::default()
        };
        let plain = r#"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/></Project>"#;
        let again = DawProjectExtras::read(&extras.to_archive(plain, "")).unwrap();
        assert_eq!(again.vca_faders, extras.vca_faders);
        assert_eq!(again.arrangements, extras.arrangements);
        assert_eq!(again.current_arrangement, 1);
        assert_eq!(again.pattern_blocks, extras.pattern_blocks);
        assert_eq!(again.song_loop, extras.song_loop);
    }

    #[test]
    fn arrangement_extras_fuzz_round_trip() {
        // A deterministic LCG: random values (names with XML-special characters and non-ASCII included)
        // must survive inject -> read.
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                self.0
            }
            fn range(&mut self, lo: i64, hi: i64) -> i64 {
                if hi <= lo { lo } else { lo + (self.next() % (hi - lo) as u64) as i64 }
            }
            fn f(&mut self) -> f64 {
                self.range(-1_000_000, 1_000_000) as f64 / 1000.0
            }
            fn name(&mut self) -> String {
                const CHARS: [char; 14] = ['a', 'Z', '0', ' ', '&', '<', '>', '"', '\'', '/', 'é', '日', '\n', '-'];
                let n = self.range(0, 12) as usize;
                (0..n).map(|_| CHARS[self.range(0, CHARS.len() as i64) as usize]).collect()
            }
            fn block(&mut self) -> PatternBlock {
                PatternBlock { pattern: self.range(-2, 50) as i32, start: self.range(0, 1_000_000), muted: self.next() % 2 == 0 }
            }
        }
        let mut rng = Rng(0x1234_5678_9ABC_DEF0);
        let mut nonempty = false;
        for _ in 0..24 {
            let arrangements: Vec<ArrangementInfo> = (0..rng.range(0, 4))
                .map(|_| ArrangementInfo {
                    name: rng.name(),
                    loop_start: rng.range(0, 100_000),
                    loop_end: rng.range(0, 100_000),
                    pattern_blocks: (0..rng.range(0, 4)).map(|_| rng.block()).collect(),
                })
                .collect();
            let extras = DawProjectExtras {
                vca_faders: (0..rng.range(0, 4))
                    .map(|_| VcaFader {
                        name: rng.name(),
                        colour: 0xFF00_0000 | (rng.next() as u32 & 0x00FF_FFFF),
                        level: rng.f(),
                        muted: rng.next() % 2 == 0,
                        members: (0..rng.range(0, 4)).map(|_| rng.range(-1, 40) as i32).collect(),
                        parent: rng.range(-1, 4) as i32,
                    })
                    .collect(),
                current_arrangement: if arrangements.is_empty() { 0 } else { rng.range(0, arrangements.len() as i64) as usize },
                arrangements,
                pattern_blocks: (0..rng.range(0, 4)).map(|_| rng.block()).collect(),
                song_loop: (rng.next() % 2 == 0)
                    .then(|| SongLoop { start: rng.range(0, 50_000), end: rng.range(0, 50_000), off: rng.next() % 2 == 0 }),
                ..Default::default()
            };
            let plain = r#"<Project version="1.0"><Transport><Tempo value="120"/></Transport><Structure/></Project>"#;
            let again = DawProjectExtras::read(&extras.to_archive(plain, "")).unwrap();
            assert_eq!(again, extras);
            nonempty |= extras != DawProjectExtras::default();
        }
        assert!(nonempty, "the fixed seed must exercise some data");
    }

    #[test]
    fn tempo_and_signature_automation_round_trip() {
        let xml = base_project(
            r#"<TempoAutomation unit="bpm" timeUnit="seconds"><RealPoint time="0" value="120"/><RealPoint time="4" value="140" interpolation="linear"/></TempoAutomation>
               <TimeSignatureAutomation timeUnit="beats"><TimeSignaturePoint time="14" numerator="4" denominator="4"/></TimeSignatureAutomation>"#,
        );
        let extras = DawProjectExtras::read(&archive(&xml, &[])).unwrap();
        assert_eq!(extras.tempo_time_unit, "seconds");
        assert_eq!(extras.tempo_points.len(), 2);
        assert_eq!(extras.tempo_points[1], TempoPoint { time: 4.0, bpm: 140.0, linear: true });
        assert_eq!(extras.signature_time_unit, "beats");
        assert_eq!(extras.signature_points, vec![SignaturePoint { time: 14.0, numerator: 4, denominator: 4 }]);
        let again = DawProjectExtras::read(&extras.to_archive(&base_project(""), "")).unwrap();
        assert_eq!(again.tempo_points, extras.tempo_points);
        assert_eq!(again.tempo_time_unit, extras.tempo_time_unit);
        assert_eq!(again.signature_points, extras.signature_points);
        assert_eq!(again.signature_time_unit, extras.signature_time_unit);
    }

    #[test]
    fn warps_round_trip() {
        let clip = r#"<Lanes><Lanes track="gtr"><Clips>
              <Clip name="Guitar &amp; Take" time="1" duration="2">
                %s
              </Clip>
            </Clips></Lanes></Lanes>"#;
        let warps = r#"<Warps timeUnit="beats" contentTimeUnit="seconds"><Audio><File path="takes/g&amp;tr.wav"/></Audio>
                  <Warp time="0" contentTime="0"/><Warp time="8.00003433227539" contentTime="2.823541666666667"/>
                </Warps>"#;
        let xml = base_project(&clip.replace("%s", warps));
        let extras = DawProjectExtras::read(&archive(&xml, &[])).unwrap();
        assert_eq!(extras.warps.len(), 1);
        let w = &extras.warps[0];
        assert_eq!(w.clip_name, "Guitar & Take");
        assert_eq!(w.file_path, "takes/g&tr.wav");
        assert_eq!(w.points.len(), 2);
        assert_eq!(w.points[1], WarpPoint { beats: 8.00003433227539, seconds: 2.823541666666667 });
        let plain = base_project(&clip.replace("%s", r#"<Audio><File path="takes/g&amp;tr.wav"/></Audio>"#));
        let again = DawProjectExtras::read(&extras.to_archive(&plain, "")).unwrap();
        assert_eq!(again.warps, extras.warps);
    }

    #[test]
    fn plugin_state_files_round_trip() {
        let extras = DawProjectExtras {
            plugin_states: BTreeMap::from([
                ("plugins/a.fxp".to_string(), vec![1u8, 2, 3]),
                ("plugins/b.vstpreset".to_string(), vec![9u8, 8]),
            ]),
            ..Default::default()
        };
        let bytes = extras.to_archive(&base_project(""), "<MetaData/>");
        let back = DawProjectExtras::read(&bytes).unwrap();
        assert_eq!(back.plugin_states, extras.plugin_states);
    }

    #[test]
    fn scenes_replace_an_empty_element() {
        let extras = DawProjectExtras {
            scenes: vec![Scene { name: "A".into(), colour: 0xFF00FF00, follow: None, slots: vec![] }],
            ..Default::default()
        };
        let out = extras.inject("<Project><Scenes/></Project>");
        assert_eq!(out.matches("<Scenes>").count(), 1);
        assert!(!out.contains("<Scenes/>"));
        assert!(out.contains("color=\"#00ff00\""));
    }

    fn map_one(xml: &str, tag: &str) -> MappedDevice {
        let d = doc(xml);
        map_builtin_device(&d.root().unwrap().child(tag).unwrap()).unwrap()
    }

    #[test]
    fn compressor_device_mapping() {
        use crate::effect_laws::crest;
        let m = map_one(
            r#"<Project><Compressor deviceName="Comp">
                 <Threshold unit="decibel" value="-20"/><Ratio unit="linear" value="4"/>
                 <Attack unit="seconds" value="0.01"/><Release unit="seconds" value="0.2"/>
                 <OutputGain unit="decibel" value="3"/><AutoMakeup value="true"/>
               </Compressor></Project>"#,
            "Compressor",
        );
        assert_eq!(m.kind, "crest_compressor");
        assert_eq!(m.params["threshold_db"], -20.0);
        assert_eq!(m.params["ratio"], 4.0);
        assert!((m.params["attack_ms"] - 10.0).abs() < 1e-9);
        assert!((m.params["release_ms"] - 200.0).abs() < 1e-9);
        assert_eq!(m.params["output_gain_db"], 3.0);
        assert_eq!(m.params["auto_makeup"], 1.0);
        assert_eq!(m.normalized[&crest::STYLE], crest::style_value(0));
        assert_eq!(m.normalized[&crest::VOICING], 0.0);
        assert_eq!(m.normalized[&crest::THRESHOLD], (40.0f64 / 60.0) as f32);
        assert_eq!(m.normalized[&crest::RATIO], crest::ratio_value(4.0));
        assert_eq!(m.normalized[&crest::ATTACK], crest::attack_value(10.0));
        assert_eq!(m.normalized[&crest::RELEASE], crest::release_value(200.0));
        assert_eq!(m.normalized[&crest::OUTPUT], (3.0f64 / 72.0 + 0.5) as f32);
        assert_eq!(m.normalized[&crest::AUTO_GAIN], 1.0);
        assert_eq!(m.params["input_gain_db"], 0.0);
        // without an AutoMakeup child, C++ leaves autoGain at its default: no entry here either
        let bare = map_one(r#"<Project><Compressor><InputGain unit="decibel" value="6"/></Compressor></Project>"#, "Compressor");
        assert_eq!(bare.params["input_gain_db"], 6.0);
        assert!(!bare.normalized.contains_key(&crest::AUTO_GAIN));
        assert!(!bare.params.contains_key("auto_makeup"));
    }

    #[test]
    fn limiter_device_mapping() {
        use lynx_dsp::apex_limiter::{self as apex, param};
        let m = map_one(
            r#"<Project><Limiter><Threshold unit="linear" value="0.5"/><OutputGain unit="decibel" value="6"/><Attack unit="seconds" value="0.001"/></Limiter></Project>"#,
            "Limiter",
        );
        assert_eq!(m.params["input_gain_db"], 0.0);
        assert_eq!(m.params["output_gain_db"], 6.0);
        assert!((m.params["attack_ms"] - 1.0).abs() < 1e-9); // source kept; Apex sets its own attack
        assert_eq!(m.kind, "apex_limiter");
        assert!((m.params["ceiling_db"] - (20.0 * 0.5f64.log10() + 6.0)).abs() < 1e-9);
        assert!((m.params["gain_db"] - 6.0).abs() < 1e-9);
        // the Apex parameter table is ported, so the normalised values are filled too
        assert!((apex::gain_db(m.normalized[&param::GAIN]) - 6.0).abs() < 1e-4);
        assert!((apex::ceiling_db(m.normalized[&param::CEILING]) - (20.0 * 0.5f64.log10() + 6.0)).abs() < 1e-4);
        assert!(m.normalized.contains_key(&param::RELEASE));
    }

    #[test]
    fn gate_device_mapping() {
        use crate::effect_laws::sentry;
        // the gate's own laws (the attack / release are the .als device's)
        let m = map_one(
            r#"<Project><NoiseGate><Threshold unit="decibel" value="-40"/><Ratio unit="percent" value="99"/><Range unit="decibel" value="-100"/><Attack unit="seconds" value="1"/><Release unit="seconds" value="5"/></NoiseGate></Project>"#,
            "NoiseGate",
        );
        assert_eq!(m.kind, "sentry_gate");
        assert_eq!(m.normalized[&sentry::STYLE], sentry::style_value(0));
        assert_eq!(m.normalized[&sentry::THRESHOLD], (20.0f64 / 60.0) as f32);
        assert_eq!(m.normalized[&sentry::RATIO], crate::effect_laws::crest::ratio_value(100.0));
        assert_eq!(m.normalized[&sentry::ATTACK], 1.0);
        assert_eq!(m.normalized[&sentry::RELEASE], 1.0);
        assert_eq!(m.normalized[&sentry::RANGE], 1.0);
    }

    #[test]
    fn equalizer_device_mapping() {
        use crate::effect_laws::facet::{self, Eq8Mode, Shape};
        let m = map_one(
            r#"<Project><Equalizer><Band type="bell" order="2"><Freq unit="hertz" value="2500"/><Gain unit="decibel" value="-3"/><Q unit="linear" value="1.4"/></Band><Band type="highPass" order="8"><Freq unit="hertz" value="80"/></Band><Band type="bandPass"><Freq unit="hertz" value="500"/></Band></Equalizer></Project>"#,
            "Equalizer",
        );
        assert_eq!(m.kind, "facet_eq");
        assert_eq!(m.params["band0_type"], 6.0);
        assert_eq!(m.params["band0_freq_hz"], 2500.0);
        assert_eq!(m.params["band0_gain_db"], -3.0);
        assert_eq!(m.params["band0_q"], 1.4);
        assert_eq!(m.params["band0_order"], 2.0);
        assert_eq!(m.normalized[&facet::param(0, 0)], facet::shape_value(Shape::Bell));
        assert_eq!(m.normalized[&facet::param(0, 1)], facet::hz_value(2500.0));
        assert_eq!(m.normalized[&facet::param(0, 2)], facet::gain_value(-3.0));
        assert_eq!(m.normalized[&facet::param(0, 3)], facet::q_value(facet::facet_q(Eq8Mode::Bell, 1.4, 1.0)));
        assert_eq!(m.normalized[&facet::param(0, 4)], facet::slope_value(12));
        // the 48 dB cut, then bandPass left out (the third band does not reach Facet)
        assert_eq!(m.normalized[&facet::param(1, 0)], facet::shape_value(Shape::LowCut));
        assert_eq!(m.normalized[&facet::param(1, 4)], facet::slope_value(48));
        assert_eq!(m.normalized[&(facet::POWER_PARAM0 + 2)], 1.0);
        assert_eq!(m.normalized[&facet::OUTPUT_PARAM], 0.5); // 0 dB of a ±24 dB range
        assert_eq!(m.normalized[&(facet::PLACEMENT_PARAM0)], facet::placement_value(0));
        assert_eq!(m.params["input_gain_db"], 0.0);
        // a linear-unit gain converts like C++ `db()`, and Enabled follows `flag()`
        let lin = map_one(
            r#"<Project><Equalizer><Band type="bell"><Freq unit="hertz" value="1000"/><Gain unit="linear" value="2"/><Enabled value="false"/></Band></Equalizer></Project>"#,
            "Equalizer",
        );
        assert!((lin.params["band0_gain_db"] - 20.0 * 2.0f64.log10()).abs() < 1e-12);
        assert_eq!(lin.normalized[&(facet::POWER_PARAM0)], 1.0);
    }

    #[test]
    fn every_mapped_device_has_a_normalized_parameter() {
        // Every DAWproject built-in device the mapping knows must fill at least one normalized value.
        let samples = [
            ("Compressor", r#"<Project><Compressor/></Project>"#),
            ("Limiter", r#"<Project><Limiter/></Project>"#),
            ("NoiseGate", r#"<Project><NoiseGate/></Project>"#),
            ("Equalizer", r#"<Project><Equalizer/></Project>"#),
        ];
        for (tag, xml) in samples {
            let m = map_one(xml, tag);
            assert!(!m.normalized.is_empty(), "{tag} maps to {} with no normalized parameter", m.kind);
        }
        // anything else has no mapping at all
        let d = doc(r#"<Project><BuiltinDevice deviceName="Mystery"/></Project>"#);
        assert_eq!(map_builtin_device(&d.root().unwrap().child("BuiltinDevice").unwrap()), None);
    }
}
