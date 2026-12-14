//! Port of the `.lynxtheme` JSON part of `src/ui/ThemeSettings.cpp`: reading and writing a theme.

use crate::theme_palette::{
    self, image_fit_from_id, image_fit_id, menu_style_from_id, menu_style_id, parse_hex, to_hex, Dot, MenuStyle, Spec, DOT_COUNT,
    GRID_INTENSITY_MAX, GRID_INTENSITY_MIN, METER_RED_MAX, METER_RED_MIN, METER_YELLOW_MAX, METER_YELLOW_MIN,
};

pub const FILE_EXTENSION: &str = ".lynxtheme";

/// A parsed JSON value (the subset the theme files use).
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    /// the members in file order (a JUCE DynamicObject keeps its order too)
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Json::Array(_))
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Json::String(_))
    }

    pub fn is_void(&self) -> bool {
        matches!(self, Json::Null)
    }

    pub fn as_str(&self) -> &str {
        match self {
            Json::String(s) => s,
            _ => "",
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Json::Number(n) => *n,
            Json::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Json::String(s) => s.trim().parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Json::Bool(b) => *b,
            Json::Number(n) => *n != 0.0,
            Json::String(s) => !s.is_empty(),
            _ => false,
        }
    }
}

pub fn to_json(spec: &Spec) -> String {
    let mut o: Vec<(String, Json)> = Vec::new();
    let mut set = |key: &str, value: Json| o.push((key.to_owned(), value));
    set("format", Json::String("LYNX theme".into()));
    set("version", Json::Number(1.0));
    set("name", Json::String(spec.name.clone()));
    set("accent", Json::String(to_hex(spec.accent)));
    set("background", Json::String(to_hex(spec.background)));
    set(
        "workspace",
        Json::String(if spec.workspace == 0 { "auto".into() } else { to_hex(spec.workspace) }),
    );
    set("image", Json::String(spec.image.clone()));
    set("fit", Json::String(image_fit_id(spec.fit).into()));
    set("imageOpacity", Json::Number(spec.image_opacity as f64));
    set("dim", Json::Number(spec.dim as f64));
    if !spec.startup_sound.is_empty() {
        set("startupSound", Json::String(spec.startup_sound.clone()));
    }
    for (key, value) in [
        ("hue", spec.hue),
        ("saturation", spec.saturation),
        ("brightness", spec.brightness),
        ("contrast", spec.contrast),
        ("textAdjust", spec.text),
    ] {
        if value != 0.0 {
            set(key, Json::Number(value as f64));
        }
    }
    if spec.has_dots() {
        let dots: Vec<(String, Json)> = (0..DOT_COUNT)
            .filter(|&i| spec.dots[i] != 0)
            .map(|i| (theme_palette::dot_id(dot_at(i)).to_owned(), Json::String(to_hex(spec.dots[i]))))
            .collect();
        set("dots", Json::Object(dots));
    }
    if spec.grid_intensity != 1.0 {
        set("gridIntensity", Json::Number(spec.grid_intensity as f64));
    }
    if spec.menu_style != MenuStyle::LynxDark {
        set("menuStyle", Json::String(menu_style_id(spec.menu_style).into()));
    }
    if spec.clips_use_note_colours {
        set("clipsUseNoteColors", Json::Bool(true));
    }
    if spec.soft {
        set("look", Json::String("soft".into()));
    }
    if spec.meter_zones {
        set("meterYellowDb", Json::Number(spec.meter_yellow_db as f64));
        set("meterRedDb", Json::Number(spec.meter_red_db as f64));
    }
    if !spec.tracks_from_accent {
        set("tracksFromAccent", Json::Bool(false));
    }
    write(&Json::Object(o))
}

fn dot_at(i: usize) -> Dot {
    match i {
        0 => Dot::Selection,
        1 => Dot::Highlight,
        2 => Dot::Mute,
        3 => Dot::Option,
        4 => Dot::Steps,
        5 => Dot::Meters,
        6 => Dot::Waves,
        7 => Dot::Text,
        _ => Dot::Tracks,
    }
}

pub fn from_json(json: &str) -> Option<Spec> {
    let v = parse(json)?;
    if !v.is_object() {
        return None;
    }
    let mut spec = Spec::default();
    // not a theme
    spec.accent = parse_hex(v.get("accent").map(|x| x.as_str()).unwrap_or(""))?;
    if let Some(argb) = parse_hex(v.get("background").map(|x| x.as_str()).unwrap_or("")) {
        spec.background = argb;
    }
    if let Some(argb) = parse_hex(v.get("workspace").map(|x| x.as_str()).unwrap_or("")) {
        spec.workspace = argb;
    }
    let name = v.get("name").map(|x| x.as_str()).unwrap_or("");
    if !name.is_empty() {
        spec.name = name.to_owned();
    }
    spec.image = v.get("image").map(|x| x.as_str()).unwrap_or("").to_owned();
    spec.fit = image_fit_from_id(v.get("fit").map(|x| x.as_str()).unwrap_or(""));
    if let Some(x) = v.get("imageOpacity").filter(|x| !x.is_void()) {
        spec.image_opacity = (x.as_f64() as f32).clamp(0.0, 1.0);
    }
    if let Some(x) = v.get("dim").filter(|x| !x.is_void()) {
        spec.dim = (x.as_f64() as f32).clamp(0.0, 1.0);
    }
    spec.startup_sound = v.get("startupSound").map(|x| x.as_str()).unwrap_or("").to_owned();
    let prop = |key: &str, fallback: f64| v.get(key).map(|x| x.as_f64()).unwrap_or(fallback);
    spec.hue = (prop("hue", 0.0) as f32).clamp(-180.0, 180.0);
    spec.saturation = (prop("saturation", 0.0) as f32).clamp(-1.0, 1.0);
    spec.brightness = (prop("brightness", 0.0) as f32).clamp(-1.0, 1.0);
    spec.contrast = (prop("contrast", 0.0) as f32).clamp(-1.0, 1.0);
    spec.text = (prop("textAdjust", 0.0) as f32).clamp(-1.0, 1.0);
    if let Some(dots) = v.get("dots").filter(|x| x.is_object()) {
        for i in 0..DOT_COUNT {
            if let Some(argb) = parse_hex(dots.get(theme_palette::dot_id(dot_at(i))).map(|x| x.as_str()).unwrap_or("")) {
                spec.dots[i] = argb | 0xff000000;
            }
        }
    }
    if let Some(x) = v.get("gridIntensity").filter(|x| !x.is_void()) {
        spec.grid_intensity = x.as_f64().clamp(GRID_INTENSITY_MIN, GRID_INTENSITY_MAX) as f32;
    }
    spec.menu_style = menu_style_from_id(v.get("menuStyle").map(|x| x.as_str()).unwrap_or(""));
    spec.clips_use_note_colours = v.get("clipsUseNoteColors").map(|x| x.as_bool()).unwrap_or(false);
    spec.soft = v.get("look").map(|x| x.as_str()) == Some("soft");
    if let (Some(yellow), Some(red)) = (
        v.get("meterYellowDb").filter(|x| !x.is_void()),
        v.get("meterRedDb").filter(|x| !x.is_void()),
    ) {
        spec.meter_zones = true;
        spec.meter_yellow_db = (yellow.as_f64() as f32).clamp(METER_YELLOW_MIN, METER_YELLOW_MAX);
        spec.meter_red_db =
            (red.as_f64() as f32).clamp(METER_RED_MIN.max(spec.meter_yellow_db + 1.0), METER_RED_MAX);
    }
    spec.tracks_from_accent = v.get("tracksFromAccent").map(|x| x.as_bool()).unwrap_or(true);
    Some(spec)
}

// --- a small JSON reader / writer ---------------------------------------------------------------------------------

pub fn parse(text: &str) -> Option<Json> {
    let mut p = Parser { b: text.as_bytes(), i: 0 };
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return None;
    }
    Some(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == c {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Option<Json> {
        self.ws();
        match *self.b.get(self.i)? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string().map(Json::String),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            _ => self.number(),
        }
    }

    fn literal(&mut self, word: &str, v: Json) -> Option<Json> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Some(v)
        } else {
            None
        }
    }

    fn object(&mut self) -> Option<Json> {
        self.i += 1; // {
        let mut members = Vec::new();
        if self.eat(b'}') {
            return Some(Json::Object(members));
        }
        loop {
            self.ws();
            let key = self.string()?;
            if !self.eat(b':') {
                return None;
            }
            let value = self.value()?;
            members.push((key, value));
            if self.eat(b'}') {
                return Some(Json::Object(members));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn array(&mut self) -> Option<Json> {
        self.i += 1; // [
        let mut items = Vec::new();
        if self.eat(b']') {
            return Some(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            if self.eat(b']') {
                return Some(Json::Array(items));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        self.ws();
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    out.push(match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let hex = self.b.get(self.i..self.i + 4)?;
                            self.i += 4;
                            let code = u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                            char::from_u32(code).unwrap_or('\u{FFFD}')
                        }
                        other => other as char,
                    });
                }
                _ => {
                    // copy the UTF-8 bytes as they are
                    let start = self.i - 1;
                    let mut end = self.i;
                    while end < self.b.len() && (self.b[end] & 0xC0) == 0x80 {
                        end += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.b[start..end]).ok()?);
                    self.i = end;
                }
            }
        }
        None
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        if matches!(self.b.get(self.i), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(self.b.get(self.i), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).ok()?;
        text.parse().ok().map(Json::Number)
    }
}

pub fn write(v: &Json) -> String {
    let mut out = String::new();
    write_into(v, &mut out);
    out
}

fn write_into(v: &Json, out: &mut String) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                out.push_str(&format!("{}", *n as i64));
            } else {
                out.push_str(&format!("{n}"));
            }
        }
        Json::String(s) => write_string(s, out),
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_into(item, out);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            for (i, (key, value)) in members.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_string(key, out);
                out.push_str(": ");
                write_into(value, out);
            }
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_spec_round_trip() {
        let spec = Spec::default();
        let text = to_json(&spec);
        assert!(text.contains("\"format\": \"LYNX theme\""));
        assert!(text.contains("\"workspace\": \"auto\""));
        assert!(!text.contains("dots"));
        assert_eq!(from_json(&text), Some(spec.clone()));
        assert!(spec.is_default_look());
    }

    #[test]
    fn custom_spec_round_trip() {
        let spec = Spec {
            name: "Mine".into(),
            accent: 0xff3d8bfd,
            background: 0xff12161d,
            workspace: 0xff102030,
            image: "sky.png".into(),
            fit: crate::theme_palette::ImageFit::Tile,
            image_opacity: 0.5,
            dim: 0.25,
            startup_sound: "start.wav".into(),
            hue: 20.0,
            saturation: -0.5,
            brightness: 0.3,
            contrast: 0.2,
            text: -0.1,
            dots: [0xff112233, 0, 0, 0, 0, 0, 0, 0, 0xff445566],
            grid_intensity: 1.3,
            menu_style: MenuStyle::FlClassic,
            clips_use_note_colours: true,
            meter_zones: true,
            meter_yellow_db: -10.0,
            meter_red_db: -2.0,
            tracks_from_accent: false,
            soft: true,
        };
        let text = to_json(&spec);
        let back = from_json(&text).unwrap();
        assert_eq!(back, spec);
    }

    #[test]
    fn malformed_and_missing_fields() {
        assert_eq!(from_json("not json"), None);
        assert_eq!(from_json("[]"), None);
        assert_eq!(from_json("{}"), None); // no accent: not a theme
        let s = from_json("{\"accent\":\"#fa0\"}").unwrap();
        assert_eq!(s.accent, 0xffffaa00);
        assert_eq!(s.background, theme_palette::DEFAULT_BACKGROUND);
        assert_eq!(s.image_opacity, 1.0);
        assert!(s.tracks_from_accent);
        // values are clamped
        let s = from_json("{\"accent\":\"#fa0\",\"hue\":999,\"imageOpacity\":3,\"gridIntensity\":9,\"meterYellowDb\":-6,\"meterRedDb\":-6}").unwrap();
        assert_eq!(s.hue, 180.0);
        assert_eq!(s.image_opacity, 1.0);
        assert_eq!(s.grid_intensity, 1.6);
        assert_eq!(s.meter_yellow_db, -6.0);
        assert_eq!(s.meter_red_db, -5.0); // at least 1 dB over yellow
        // a theme with no meter values keeps the meters' own
        assert!(!from_json("{\"accent\":\"#fa0\",\"meterYellowDb\":-6}").unwrap().meter_zones);
    }

    #[test]
    fn json_escapes() {
        let v = Json::Object(vec![
            ("a\nb".into(), Json::String("x\"y\\z".into())),
            ("n".into(), Json::Number(1.5)),
            ("i".into(), Json::Number(2.0)),
        ]);
        let text = write(&v);
        assert_eq!(parse(&text), Some(v));
        assert!(text.contains("\"a\\nb\""));
        assert!(text.contains("\"x\\\"y\\\\z\""));
        assert!(text.contains("\"i\": 2"));
        assert_eq!(parse("{\"u\":\"\\u00e9\"}"), Some(Json::Object(vec![("u".into(), Json::String("é".into()))])));
        assert_eq!(parse("[1, true, null, \"x\"]"), Some(Json::Array(vec![Json::Number(1.0), Json::Bool(true), Json::Null, Json::String("x".into())])));
        assert_eq!(parse("{\"a\":1,}"), None);
    }
}
