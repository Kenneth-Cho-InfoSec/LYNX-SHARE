//! In-app update check, the logic without JUCE. Port of `src/core/UpdateCheck.cpp`.
//!
//! - the GitHub releases list parsed into releases, drafts skipped, prereleases included;
//! - semantic-version comparison of a release tag with the running version;
//! - the build flavour LYNX runs as, the update method and the release asset it uses;
//! - the release's SHA256SUMS.txt line, and a streaming SHA-256;
//! - the release notes (Markdown) as readable lines;
//! - the settings file (updates.txt) and going back to the previous version.

use std::collections::BTreeMap;
use std::fmt::Write as _;

// --- versions -----------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub major: i32,
    pub minor: i32,
    pub patch: i32,
    /// a fourth number ("0.1.28.1", a hotfix of 0.1.28); 0 when absent
    pub revision: i32,
    /// "alpha", "1" for "-alpha.1"; empty for a release
    pub pre: Vec<String>,
    pub valid: bool,
}

impl Version {
    /// "0.1.21-alpha"; "0.1.28.1-alpha" (the fourth number only when it is not 0).
    pub fn text(&self) -> String {
        let mut s = format!("{}.{}.{}", self.major, self.minor, self.patch);
        if self.revision != 0 {
            let _ = write!(s, ".{}", self.revision);
        }
        for (i, p) in self.pre.iter().enumerate() {
            s.push(if i == 0 { '-' } else { '.' });
            s.push_str(p);
        }
        s
    }
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn ends_with_ci(s: &str, end: &str) -> bool {
    s.len() >= end.len() && lower(&s[s.len() - end.len()..]) == lower(end)
}

/// "v0.1.21-alpha", "0.1.21", "0.1" (patch 0), "0.1.28.1", "V1.2.3-rc.1+build.5" (build metadata ignored).
pub fn parse_version(input: &str) -> Version {
    let mut v = Version::default();
    let mut s = trim(input).to_string();
    if s.starts_with('v') || s.starts_with('V') {
        s.remove(0);
    }
    if let Some(plus) = s.find('+') {
        s.truncate(plus);
    }
    let mut core = s.clone();
    let mut pre = String::new();
    if let Some(dash) = s.find('-') {
        core = s[..dash].to_string();
        pre = s[dash + 1..].to_string();
        if pre.is_empty() {
            return v;
        }
    }
    let numbers: Vec<&str> = core.split('.').collect();
    if numbers.len() < 2 || numbers.len() > 4 {
        return v;
    }
    let mut values = [0i32; 4];
    for (i, n) in numbers.iter().enumerate() {
        if !all_digits(n) || n.len() > 6 {
            return v;
        }
        values[i] = n.parse().unwrap_or(0);
    }
    if !pre.is_empty() {
        for id in pre.split('.') {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return v;
            }
            v.pre.push(id.to_string());
        }
    }
    v.major = values[0];
    v.minor = values[1];
    v.patch = values[2];
    v.revision = values[3];
    v.valid = true;
    v
}

/// <0, 0, >0 like strcmp: the numbers first, then semver 2.0 prerelease precedence.
///
/// A version WITHOUT a prerelease equals every prerelease of the same numbers (the running build
/// is its release tag).
pub fn compare(a: &Version, b: &Version) -> i32 {
    for (x, y) in [(a.major, b.major), (a.minor, b.minor), (a.patch, b.patch), (a.revision, b.revision)] {
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    if a.pre.is_empty() || b.pre.is_empty() {
        return 0;
    }
    for (x, y) in a.pre.iter().zip(b.pre.iter()) {
        let nx = all_digits(x);
        let ny = all_digits(y);
        if nx && ny {
            let vx: i64 = x.parse().unwrap_or(i64::MAX);
            let vy: i64 = y.parse().unwrap_or(i64::MAX);
            if vx != vy {
                return if vx < vy { -1 } else { 1 };
            }
        } else if nx != ny {
            return if nx { -1 } else { 1 };
        } else if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    match a.pre.len().cmp(&b.pre.len()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    }
}

/// The release tag of a build: "v" + its version + "-" + the release stage.
pub fn release_tag(version: &str, stage: &str) -> String {
    let v = trim(version);
    if stage.is_empty() { format!("v{v}") } else { format!("v{v}-{stage}") }
}

// --- a small JSON reader (enough for GitHub's answers) ------------------------------------------

#[derive(Clone, Debug, Default)]
enum Json {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(m) => m.get(key),
            _ => None,
        }
    }
    fn str(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Json::Str(s)) => s,
            _ => "",
        }
    }
    fn boolean(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Json::Bool(true)))
    }
    fn num(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Json::Number(n)) => *n,
            _ => 0.0,
        }
    }
}

struct Reader {
    text: Vec<char>,
    at: usize,
    problem: String,
}

impl Reader {
    fn new(s: &str) -> Self {
        Reader { text: s.chars().collect(), at: 0, problem: String::new() }
    }

    fn parse(&mut self, out: &mut Json, error: &mut String) -> bool {
        self.skip();
        if !self.value(out, 0) {
            *error = if self.problem.is_empty() { "not JSON".to_string() } else { self.problem.clone() };
            return false;
        }
        self.skip();
        if self.at != self.text.len() {
            *error = "text after the JSON value".to_string();
            return false;
        }
        true
    }

    fn skip(&mut self) {
        while self.at < self.text.len() && matches!(self.text[self.at], ' ' | '\t' | '\n' | '\r') {
            self.at += 1;
        }
    }

    fn fail(&mut self, what: &str) -> bool {
        if self.problem.is_empty() {
            self.problem = format!("{what} at {}", self.at);
        }
        false
    }

    fn literal(&mut self, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        if self.text.len() < self.at + w.len() || self.text[self.at..self.at + w.len()] != w[..] {
            return self.fail("unknown word");
        }
        self.at += w.len();
        true
    }

    fn hex4(&mut self) -> Option<u32> {
        if self.at + 4 > self.text.len() {
            self.fail("short \\u escape");
            return None;
        }
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.text[self.at];
            self.at += 1;
            v <<= 4;
            match c {
                '0'..='9' => v |= c as u32 - '0' as u32,
                'a'..='f' => v |= c as u32 - 'a' as u32 + 10,
                'A'..='F' => v |= c as u32 - 'A' as u32 + 10,
                _ => {
                    self.fail("bad \\u escape");
                    return None;
                }
            }
        }
        Some(v)
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1; // "
        let mut out = String::new();
        while self.at < self.text.len() {
            let c = self.text[self.at];
            self.at += 1;
            if c == '"' {
                return Some(out);
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            if self.at >= self.text.len() {
                break;
            }
            let e = self.text[self.at];
            self.at += 1;
            match e {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let mut cp = self.hex4()?;
                    if (0xD800..=0xDBFF).contains(&cp)
                        && self.at + 6 <= self.text.len()
                        && self.text[self.at] == '\\'
                        && self.text[self.at + 1] == 'u'
                    {
                        self.at += 2;
                        let low = self.hex4()?;
                        if (0xDC00..=0xDFFF).contains(&low) {
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                        } else {
                            cp = 0xFFFD;
                        }
                    } else if (0xD800..=0xDFFF).contains(&cp) {
                        cp = 0xFFFD;
                    }
                    out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                }
                _ => {
                    self.fail("bad escape");
                    return None;
                }
            }
        }
        self.fail("unterminated string");
        None
    }

    fn value(&mut self, out: &mut Json, depth: i32) -> bool {
        if depth > 64 {
            return self.fail("nested too deep");
        }
        if self.at >= self.text.len() {
            return self.fail("unexpected end");
        }
        let c = self.text[self.at];
        if c == '{' {
            *out = Json::Object(BTreeMap::new());
            self.at += 1;
            self.skip();
            if self.at < self.text.len() && self.text[self.at] == '}' {
                self.at += 1;
                return true;
            }
            loop {
                self.skip();
                if self.at >= self.text.len() || self.text[self.at] != '"' {
                    return self.fail("expected a key");
                }
                let Some(key) = self.string() else { return false };
                self.skip();
                if self.at >= self.text.len() || self.text[self.at] != ':' {
                    return self.fail("expected ':'");
                }
                self.at += 1;
                self.skip();
                let mut member = Json::default();
                if !self.value(&mut member, depth + 1) {
                    return false;
                }
                if let Json::Object(m) = out {
                    m.insert(key, member);
                }
                self.skip();
                if self.at < self.text.len() && self.text[self.at] == ',' {
                    self.at += 1;
                    continue;
                }
                if self.at < self.text.len() && self.text[self.at] == '}' {
                    self.at += 1;
                    return true;
                }
                return self.fail("expected ',' or '}'");
            }
        }
        if c == '[' {
            let mut items = Vec::new();
            self.at += 1;
            self.skip();
            if self.at < self.text.len() && self.text[self.at] == ']' {
                self.at += 1;
                *out = Json::Array(items);
                return true;
            }
            loop {
                self.skip();
                let mut item = Json::default();
                if !self.value(&mut item, depth + 1) {
                    return false;
                }
                items.push(item);
                self.skip();
                if self.at < self.text.len() && self.text[self.at] == ',' {
                    self.at += 1;
                    continue;
                }
                if self.at < self.text.len() && self.text[self.at] == ']' {
                    self.at += 1;
                    *out = Json::Array(items);
                    return true;
                }
                return self.fail("expected ',' or ']'");
            }
        }
        if c == '"' {
            match self.string() {
                Some(s) => {
                    *out = Json::Str(s);
                    true
                }
                None => false,
            }
        } else if c == 't' || c == 'f' {
            *out = Json::Bool(c == 't');
            self.literal(if c == 't' { "true" } else { "false" })
        } else if c == 'n' {
            self.literal("null")
        } else if c == '-' || c.is_ascii_digit() {
            let start = self.at;
            while self.at < self.text.len()
                && (self.text[self.at].is_ascii_digit()
                    || matches!(self.text[self.at], '-' | '+' | '.' | 'e' | 'E'))
            {
                self.at += 1;
            }
            let n: String = self.text[start..self.at].iter().collect();
            *out = Json::Number(n.parse().unwrap_or(0.0));
            true
        } else {
            self.fail("unexpected character")
        }
    }
}

// --- releases -----------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asset {
    pub name: String,
    /// browser_download_url
    pub url: String,
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub body: String,
    pub page: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
    pub version: Version,
}

fn to_release(j: &Json) -> Release {
    let mut r = Release {
        tag: j.str("tag_name").to_string(),
        name: j.str("name").to_string(),
        body: j.str("body").to_string(),
        page: j.str("html_url").to_string(),
        draft: j.boolean("draft"),
        prerelease: j.boolean("prerelease"),
        version: parse_version(j.str("tag_name")),
        assets: Vec::new(),
    };
    if let Some(Json::Array(items)) = j.get("assets") {
        for a in items {
            if matches!(a, Json::Object(_)) {
                let asset = Asset {
                    name: a.str("name").to_string(),
                    url: a.str("browser_download_url").to_string(),
                    size: a.num("size") as i64,
                };
                if !asset.name.is_empty() && !asset.url.is_empty() {
                    r.assets.push(asset);
                }
            }
        }
    }
    r
}

/// The GitHub API's answer for /releases (an array) or /releases/<id> (one object).
pub fn parse_releases(json: &str) -> Vec<Release> {
    let mut error = String::new();
    parse_releases_with_error(json, &mut error)
}

/// As [`parse_releases`], with the reason when the text is not that JSON.
pub fn parse_releases_with_error(json: &str, error: &mut String) -> Vec<Release> {
    let mut root = Json::default();
    let mut problem = String::new();
    if !Reader::new(json).parse(&mut root, &mut problem) {
        *error = problem;
        return Vec::new();
    }
    let mut list: Vec<&Json> = Vec::new();
    match &root {
        Json::Array(items) => list.extend(items.iter()),
        Json::Object(_) => {
            if root.get("tag_name").is_none() {
                let message = root.str("message");
                *error = if message.is_empty() { "no releases in the answer".to_string() } else { message.to_string() };
                return Vec::new();
            }
            list.push(&root);
        }
        _ => {
            *error = "no releases in the answer".to_string();
            return Vec::new();
        }
    }
    let mut releases = Vec::new();
    for item in list {
        if matches!(item, Json::Object(_)) {
            let r = to_release(item);
            if r.version.valid {
                releases.push(r);
            }
        }
    }
    releases
}

/// The newest non-draft release newer than `running`, or -1.
pub fn newest_index(releases: &[Release], running: &Version) -> i32 {
    let mut best = -1i32;
    for (i, r) in releases.iter().enumerate() {
        if r.draft || !r.version.valid || compare(&r.version, running) <= 0 {
            continue;
        }
        if best < 0 || compare(&r.version, &releases[best as usize].version) > 0 {
            best = i as i32;
        }
    }
    best
}

// --- build flavours -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavour {
    WindowsInstaller,
    WindowsPortable,
    Store,
    Macos,
    LinuxAppImage,
    LinuxTarball,
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub os: String,
    pub packaged: bool,
    pub uninstaller_beside_exe: bool,
    pub app_image_path: String,
    /// LYNX_UPDATE_FLAVOUR (tests): a flavourId() name wins over the facts
    pub forced: String,
}

pub fn flavour_id(f: Flavour) -> &'static str {
    match f {
        Flavour::WindowsInstaller => "installer",
        Flavour::WindowsPortable => "portable",
        Flavour::Store => "store",
        Flavour::Macos => "macos",
        Flavour::LinuxAppImage => "appimage",
        Flavour::LinuxTarball => "tarball",
        Flavour::Unknown => "unknown",
    }
}

pub fn flavour_from_id(id: &str) -> Flavour {
    for f in [
        Flavour::WindowsInstaller,
        Flavour::WindowsPortable,
        Flavour::Store,
        Flavour::Macos,
        Flavour::LinuxAppImage,
        Flavour::LinuxTarball,
    ] {
        if lower(trim(id)) == flavour_id(f) {
            return f;
        }
    }
    Flavour::Unknown
}

pub fn detect_flavour(facts: &Facts) -> Flavour {
    let forced = flavour_from_id(&facts.forced);
    if forced != Flavour::Unknown {
        return forced;
    }
    match facts.os.as_str() {
        "windows" => {
            if facts.packaged {
                Flavour::Store
            } else if facts.uninstaller_beside_exe {
                Flavour::WindowsInstaller
            } else {
                Flavour::WindowsPortable
            }
        }
        "macos" => Flavour::Macos,
        "linux" => {
            if facts.app_image_path.is_empty() {
                Flavour::LinuxTarball
            } else {
                Flavour::LinuxAppImage
            }
        }
        _ => Flavour::Unknown,
    }
}

/// Whether that build looks for updates at all (the Store build never does).
pub fn checks_for_updates(f: Flavour) -> bool {
    !matches!(f, Flavour::Store | Flavour::Unknown)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    RunInstaller,
    DownloadAndReveal,
    OpenPage,
    AppImageUpdate,
    None,
}

pub fn method_for(f: Flavour) -> Method {
    match f {
        Flavour::WindowsInstaller => Method::RunInstaller,
        Flavour::WindowsPortable | Flavour::Macos => Method::DownloadAndReveal,
        Flavour::LinuxAppImage => Method::AppImageUpdate,
        Flavour::LinuxTarball => Method::OpenPage,
        Flavour::Store | Flavour::Unknown => Method::None,
    }
}

pub const fn build_linux_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }
}

/// The asset a flavour uses (index into `assets`), or -1.
pub fn asset_for(f: Flavour, assets: &[Asset], linux_arch: &str) -> i32 {
    let arch = if linux_arch.is_empty() { "x86_64" } else { linux_arch };
    let suffix = match f {
        Flavour::WindowsInstaller => "-setup-x64.exe".to_string(),
        Flavour::WindowsPortable => "-windows-x64.zip".to_string(),
        Flavour::Macos => ".dmg".to_string(),
        Flavour::LinuxAppImage => format!("-{arch}.AppImage"),
        Flavour::LinuxTarball => format!("-linux-{arch}.tar.gz"),
        Flavour::Store | Flavour::Unknown => return -1,
    };
    for (i, a) in assets.iter().enumerate() {
        if ends_with_ci(&a.name, &suffix) && lower(&a.name).starts_with("lynx") {
            return i as i32;
        }
    }
    -1
}

/// "SHA256SUMS.txt", or -1.
pub fn checksums_asset(assets: &[Asset]) -> i32 {
    for (i, a) in assets.iter().enumerate() {
        if lower(&a.name) == "sha256sums.txt" {
            return i as i32;
        }
    }
    -1
}

// --- checksums ----------------------------------------------------------------------------------

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The lower-case SHA-256 hex of `file_name` in a `sha256sum` listing, else "".
pub fn checksum_for(sums_text: &str, file_name: &str) -> String {
    for line in sums_text.lines() {
        let line = trim(line);
        let Some(space) = line.find([' ', '\t']) else { continue };
        let hash = &line[..space];
        let mut name = trim(&line[space..]);
        if let Some(rest) = name.strip_prefix('*') {
            name = rest;
        }
        if let Some(rest) = name.strip_prefix("./") {
            name = rest;
        }
        if name == file_name && is_hex64(hash) {
            return lower(hash);
        }
    }
    String::new()
}

/// SHA-256 over data read in chunks; same result as a one-shot hash.
#[derive(Clone)]
pub struct Sha256Stream {
    h: [u32; 8],
    pending: [u8; 64],
    pending_size: usize,
    total: u64,
}

impl Default for Sha256Stream {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256Stream {
    pub fn new() -> Self {
        Sha256Stream {
            h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            pending: [0; 64],
            pending_size: 0,
            total: 0,
        }
    }

    fn block(&mut self, p: &[u8]) {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
            0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
            0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
            0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
            0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
            0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
            0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let rotr = |x: u32, n: u32| x.rotate_right(n);
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = (p[4 * i] as u32) << 24
                | (p[4 * i + 1] as u32) << 16
                | (p[4 * i + 2] as u32) << 8
                | p[4 * i + 3] as u32;
        }
        for i in 16..64 {
            let s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3);
            let s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = self.h;
        for i in 0..64 {
            let t1 = hh
                .wrapping_add(rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let t2 = (rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)).wrapping_add((a & b) ^ (a & c) ^ (b & c));
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in self.h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }

    pub fn add(&mut self, data: &[u8]) {
        let mut p = data;
        self.total = self.total.wrapping_add(p.len() as u64);
        while !p.is_empty() {
            if self.pending_size == 0 && p.len() >= 64 {
                self.block(&p[..64]);
                p = &p[64..];
                continue;
            }
            let n = p.len().min(64 - self.pending_size);
            self.pending[self.pending_size..self.pending_size + n].copy_from_slice(&p[..n]);
            self.pending_size += n;
            p = &p[n..];
            if self.pending_size == 64 {
                let block = self.pending;
                self.block(&block);
                self.pending_size = 0;
            }
        }
    }

    /// Lower-case hex; the object is spent afterwards.
    pub fn finish(&mut self) -> String {
        let bits = self.total.wrapping_mul(8);
        self.add(&[0x80]);
        while self.pending_size != 56 {
            self.add(&[0]);
        }
        let length = bits.to_be_bytes();
        self.add(&length);
        let mut out = String::with_capacity(64);
        for v in self.h {
            let _ = write!(out, "{v:08x}");
        }
        out
    }
}

/// `actual` (any case) equals `expected` and both are 64 hex digits.
pub fn checksum_matches(expected: &str, actual: &str) -> bool {
    is_hex64(expected) && is_hex64(actual) && lower(expected) == lower(actual)
}

// --- release notes ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Heading,
    Bullet,
    Text,
    Blank,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteLine {
    pub kind: NoteKind,
    /// heading: 1..6; bullet: the nesting depth (0 = top)
    pub level: i32,
    /// without the Markdown marks: links keep their text, images, HTML tags and ** ` go
    pub text: String,
}

fn split_char(s: &str, by: char) -> Vec<&str> {
    s.split(by).collect()
}

/// Inline Markdown to text: ![alt](url) goes, [text](url) keeps the text, <tags> go, ** __ ` go, \* escapes.
fn inline_text(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut drop = vec![false; b.len()];
    for mark in ['*', '_'] {
        let mut i = 0;
        while i < b.len() {
            let doubled = (i + 1 < b.len() && b[i + 1] == mark) || (i > 0 && b[i - 1] == mark);
            if b[i] != mark || doubled || (i > 0 && b[i - 1] == '\\') || i + 1 >= b.len() || b[i + 1].is_whitespace() {
                i += 1;
                continue;
            }
            if mark == '_' && i > 0 && b[i - 1].is_ascii_alphanumeric() {
                i += 1;
                continue;
            }
            let mut j = i + 2;
            let mut found = false;
            while j < b.len() {
                if b[j] == mark
                    && !b[j - 1].is_whitespace()
                    && b[j - 1] != '\\'
                    && !(j + 1 < b.len() && b[j + 1] == mark)
                    && (mark == '*' || j + 1 >= b.len() || !b[j + 1].is_ascii_alphanumeric())
                {
                    drop[i] = true;
                    drop[j] = true;
                    i = j;
                    found = true;
                    break;
                }
                j += 1;
            }
            let _ = found;
            i += 1;
        }
    }
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if drop[i] {
            i += 1;
            continue;
        }
        let c = b[i];
        if c == '\\' && i + 1 < b.len() && b[i + 1].is_ascii_punctuation() {
            out.push(b[i + 1]);
            i += 2;
            continue;
        }
        if c == '!' && i + 1 < b.len() && b[i + 1] == '[' {
            if let Some(close) = find_seq(&b, "](", i + 2) {
                if let Some(end) = find_char(&b, ')', close + 2) {
                    i = end + 1;
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some(close) = find_seq(&b, "](", i + 1) {
                if let Some(end) = find_char(&b, ')', close + 2) {
                    if !b[i..end].contains(&'\n') {
                        let inner: String = b[i + 1..close].iter().collect();
                        out.push_str(&inline_text(&inner));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if c == '<' {
            if let Some(end) = find_char(&b, '>', i + 1) {
                if end > i + 1 && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == '/' || b[i + 1] == '!') {
                    let inner: String = b[i + 1..end].iter().collect();
                    if inner.starts_with("http") {
                        out.push_str(&inner);
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        if (c == '*' || c == '_') && i + 1 < b.len() && b[i + 1] == c {
            i += 2;
            continue;
        }
        if c == '`' {
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn find_char(b: &[char], c: char, from: usize) -> Option<usize> {
    (from..b.len()).find(|&i| b[i] == c)
}

fn find_seq(b: &[char], seq: &str, from: usize) -> Option<usize> {
    let s: Vec<char> = seq.chars().collect();
    if s.is_empty() || b.len() < s.len() {
        return None;
    }
    (from..=b.len() - s.len()).find(|&i| b[i..i + s.len()] == s[..])
}

/// Markdown as readable lines (headings, bullets, paragraphs; at most one blank line in a row; code
/// fences kept as plain text).
pub fn release_notes(markdown: &str) -> Vec<NoteLine> {
    let mut lines: Vec<NoteLine> = Vec::new();
    let push = |mut line: NoteLine, lines: &mut Vec<NoteLine>| {
        if line.kind == NoteKind::Text && trim(&line.text).is_empty() {
            line.kind = NoteKind::Blank;
        }
        if line.kind == NoteKind::Blank && (lines.is_empty() || lines.last().map(|l| l.kind) == Some(NoteKind::Blank)) {
            return;
        }
        lines.push(line);
    };
    let mut fence = false;
    let mut paragraph = false;
    let mut bullet = false;
    for raw in markdown.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let join_paragraph = paragraph;
        let join_bullet = bullet;
        paragraph = false;
        bullet = false;
        let t = trim(raw);
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            push(NoteLine { kind: NoteKind::Text, level: 0, text: raw.to_string() }, &mut lines);
            continue;
        }
        if t.is_empty() {
            push(NoteLine { kind: NoteKind::Blank, level: 0, text: String::new() }, &mut lines);
            continue;
        }
        if t == "---" || t == "***" || t == "___" || (t.chars().all(|c| "-| :".contains(c)) && t.contains('-')) {
            push(NoteLine { kind: NoteKind::Blank, level: 0, text: String::new() }, &mut lines);
            continue;
        }
        if t.starts_with('#') {
            let level = t.chars().take_while(|&c| c == '#').count().min(6) as i32;
            let mut text = trim(&inline_text(&t[level as usize..])).to_string();
            while text.ends_with('#') {
                text.pop();
            }
            push(NoteLine { kind: NoteKind::Blank, level: 0, text: String::new() }, &mut lines);
            push(NoteLine { kind: NoteKind::Heading, level, text: trim(&text).to_string() }, &mut lines);
            continue;
        }
        let indent = raw.find(|c| c != ' ' && c != '\t').unwrap_or(raw.len());
        let tb = t.as_bytes();
        if matches!(tb[0], b'-' | b'*' | b'+') && t.len() > 1 && tb[1] == b' ' {
            push(
                NoteLine {
                    kind: NoteKind::Bullet,
                    level: (indent / 2).min(3) as i32,
                    text: trim(&inline_text(&t[2..])).to_string(),
                },
                &mut lines,
            );
            bullet = true;
            continue;
        }
        if let Some(dot) = t.find(". ") {
            if dot <= 3 && all_digits(&t[..dot]) {
                push(
                    NoteLine { kind: NoteKind::Bullet, level: (indent / 2).min(3) as i32, text: trim(&inline_text(t)).to_string() },
                    &mut lines,
                );
                bullet = true;
                continue;
            }
        }
        let mut text = t;
        if text.starts_with('>') {
            text = trim(&text[1..]);
            if text.is_empty() || (text.len() > 3 && text.starts_with("[!") && text.ends_with(']')) {
                continue;
            }
        }
        if text.starts_with('|') && text.ends_with('|') && text.len() >= 2 {
            let mut row = String::new();
            for cell in split_char(&text[1..text.len() - 1], '|') {
                if !row.is_empty() {
                    row.push_str("  \u{B7}  ");
                }
                row.push_str(trim(&inline_text(cell)));
            }
            push(NoteLine { kind: NoteKind::Text, level: 0, text: row }, &mut lines);
            continue;
        }
        if join_paragraph && !lines.is_empty() {
            lines.last_mut().unwrap().text.push(' ');
            lines.last_mut().unwrap().text.push_str(&inline_text(text));
            paragraph = raw.len() < 2 || !raw.ends_with("  ");
            continue;
        }
        if join_bullet && !lines.is_empty() && indent >= 2 {
            lines.last_mut().unwrap().text.push(' ');
            lines.last_mut().unwrap().text.push_str(&inline_text(text));
            bullet = true;
            continue;
        }
        push(NoteLine { kind: NoteKind::Text, level: 0, text: inline_text(text) }, &mut lines);
        let _ = &mut paragraph;
        paragraph = raw.len() < 2 || !raw.ends_with("  ");
    }
    while lines.last().map(|l| l.kind) == Some(NoteKind::Blank) {
        lines.pop();
    }
    if lines.first().map(|l| l.kind) == Some(NoteKind::Blank) {
        lines.remove(0);
    }
    lines
}

/// The notes as plain text ("• " bullets).
pub fn release_notes_text(lines: &[NoteLine]) -> String {
    let mut out = String::new();
    for l in lines {
        match l.kind {
            NoteKind::Heading | NoteKind::Text => out.push_str(&l.text),
            NoteKind::Bullet => {
                out.push_str(&"    ".repeat(l.level.max(0) as usize));
                out.push_str("\u{2022} ");
                out.push_str(&l.text);
            }
            NoteKind::Blank => {}
        }
        out.push('\n');
    }
    out
}

// --- settings (updates.txt in the settings folder) ----------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub automatic: bool,
    /// the version the user skipped (✕ on the bar): that one and older stay quiet
    pub skipped: String,
    /// when the release list was last fetched (the cache's age)
    pub last_check_ms: i64,
    /// the version LYNX SHARE ran before its last update
    pub previous: String,
}

impl Settings {
    pub fn new() -> Self {
        Settings { automatic: true, ..Default::default() }
    }
}

pub fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::new();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        let value = trim(&line[eq + 1..]);
        match key {
            "automatic" => s.automatic = !matches!(value, "0" | "false" | "no" | "off"),
            "skipped" => s.skipped = if parse_version(value).valid { value.to_string() } else { String::new() },
            "lastCheck" => s.last_check_ms = if all_digits(value) { value.parse().unwrap_or(0) } else { 0 },
            "previous" => s.previous = if parse_version(value).valid { value.to_string() } else { String::new() },
            _ => {}
        }
    }
    s
}

pub fn format_settings(s: &Settings) -> String {
    let mut out = format!("automatic={}\n", if s.automatic { 1 } else { 0 });
    if !s.skipped.is_empty() {
        let _ = writeln!(out, "skipped={}", s.skipped);
    }
    if s.last_check_ms > 0 {
        let _ = writeln!(out, "lastCheck={}", s.last_check_ms);
    }
    if !s.previous.is_empty() {
        let _ = writeln!(out, "previous={}", s.previous);
    }
    out
}

/// Whether the bar shows `release`: a manual check always, an automatic one unless that version (or a
/// newer one) was skipped.
pub fn should_show(release: &Release, settings: &Settings, manual: bool) -> bool {
    if manual {
        return true;
    }
    let skipped = parse_version(&settings.skipped);
    !(skipped.valid && compare(&release.version, &skipped) <= 0)
}

// --- going back ---------------------------------------------------------------------------------

/// The release Help › "Go back to <version>..." installs, or -1.
pub fn rollback_index(releases: &[Release], running: &Version, previous: &str) -> i32 {
    let wanted = parse_version(previous);
    let mut newest_older = -1i32;
    for (i, r) in releases.iter().enumerate() {
        if r.draft || !r.version.valid || !running.valid || compare(&r.version, running) >= 0 {
            continue;
        }
        if wanted.valid && compare(&r.version, &wanted) == 0 {
            return i as i32;
        }
        if newest_older < 0 || compare(&r.version, &releases[newest_older as usize].version) > 0 {
            newest_older = i as i32;
        }
    }
    newest_older
}

/// The settings after an update from `from` was applied: `from` becomes the previous version.
pub fn after_update(mut settings: Settings, from: &Version) -> Settings {
    if from.valid {
        settings.previous = from.text();
    }
    settings
}

/// Only the skip of [`after_rollback`] (an already skipped newer version stays).
pub fn skip_left(mut settings: Settings, left: &Version) -> Settings {
    let skipped = parse_version(&settings.skipped);
    if left.valid && (!skipped.valid || compare(left, &skipped) > 0) {
        settings.skipped = left.text();
    }
    settings
}

/// The settings after going back from `left`: `left` is skipped and the recorded previous used up.
pub fn after_rollback(settings: Settings, left: &Version) -> Settings {
    let mut settings = skip_left(settings, left);
    settings.previous.clear();
    settings
}

// --- installing.txt -----------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct InstallingNote {
    pub version: String,
    pub from: String,
    pub rollback: bool,
}

pub fn format_installing(note: &InstallingNote) -> String {
    let mut out = String::new();
    if !note.from.is_empty() {
        let _ = writeln!(out, "from={}", note.from);
    }
    let _ = writeln!(out, "rollback={}", if note.rollback { 1 } else { 0 });
    // (last: 0.1.27 reads everything after the first "version=" as the version)
    let _ = writeln!(out, "version={}", note.version);
    out
}

pub fn parse_installing(text: &str) -> InstallingNote {
    let mut note = InstallingNote::default();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        let value = trim(&line[eq + 1..]);
        match key {
            "version" if note.version.is_empty() => note.version = value.to_string(),
            "from" => note.from = value.to_string(),
            "rollback" => note.rollback = value == "1",
            _ => {}
        }
    }
    note
}

// --- the AppImage's note ------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct AppImageNote {
    pub version: String,
    pub from: String,
    pub old_copy: String,
    pub rollback: bool,
}

pub fn format_app_image_note(note: &AppImageNote) -> String {
    format!(
        "version={}\nfrom={}\nrollback={}\nold={}\n",
        note.version,
        note.from,
        if note.rollback { 1 } else { 0 },
        note.old_copy
    )
}

pub fn parse_app_image_note(text: &str) -> AppImageNote {
    let mut note = AppImageNote::default();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        let value = line[eq + 1..].strip_suffix('\r').unwrap_or(&line[eq + 1..]);
        match key {
            "version" => note.version = trim(value).to_string(),
            "from" => note.from = trim(value).to_string(),
            "rollback" => note.rollback = trim(value) == "1",
            "old" => note.old_copy = value.to_string(), // (a path: its spaces are kept)
            _ => {}
        }
    }
    note
}

/// What a start does with the note: show the bar, keep it, else drop it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppImageNoteUse {
    Show,
    Keep,
    Drop,
}

pub fn app_image_note_use(note: &AppImageNote, running: &Version) -> AppImageNoteUse {
    let version = parse_version(&note.version);
    let from = parse_version(&note.from);
    if !version.valid || !running.valid {
        return AppImageNoteUse::Drop;
    }
    if compare(running, &version) == 0 {
        return AppImageNoteUse::Show;
    }
    if from.valid && compare(running, &from) == 0 {
        return AppImageNoteUse::Keep;
    }
    AppImageNoteUse::Drop
}

/// The old copy an AppImage update leaves.
pub fn app_image_old_copy(by_tool: bool, current: &str, downloaded: &str) -> String {
    if current.is_empty() {
        return String::new();
    }
    if by_tool {
        return format!("{current}.zs-old");
    }
    if downloaded == current { String::new() } else { current.to_string() }
}

// --- leftovers of a newer version ---------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct InstallEntry {
    pub name: &'static str,
    /// the first version whose installer writes it
    pub since: &'static str,
}

pub fn install_entries() -> &'static [InstallEntry] {
    &[
        InstallEntry { name: "licenses", since: "0.1.30" },
        InstallEntry { name: "installed-files.txt", since: "0.1.31" },
    ]
}

/// The entries a version older than them doesn't install (empty when `installed` is not valid).
pub fn entries_newer_than(installed: &Version) -> Vec<String> {
    let mut out = Vec::new();
    if !installed.valid {
        return out;
    }
    for e in install_entries() {
        if compare(installed, &parse_version(e.since)) < 0 {
            out.push(e.name.to_string());
        }
    }
    out
}

/// An automatic check reuses the cached release list for this long.
pub const CACHE_LIFETIME_MS: i64 = 3 * 60 * 60 * 1000;

pub fn cache_fresh(last_check_ms: i64, now_ms: i64) -> bool {
    last_check_ms > 0 && now_ms >= last_check_ms && now_ms - last_check_ms < CACHE_LIFETIME_MS
}

pub const RELEASES_URL: &str = "https://api.github.com/repos/Ka1-S/LYNX-SHARE/releases?per_page=10";
pub const RELEASES_PAGE: &str = "https://github.com/Ka1-S/LYNX-SHARE/releases";

#[cfg(test)]
mod tests {
    use super::*;

    const UPDATE_FIXTURE: &str = r####"[
  {"url":"x","html_url":"https://github.com/Ka1-S/LYNX-SHARE/releases/tag/v0.1.23-alpha","tag_name":"v0.1.23-alpha",
   "name":"LYNX SHARE 0.1.23-alpha","draft":true,"prerelease":true,"body":"draft","assets":[]},
  {"html_url":"https://github.com/Ka1-S/LYNX-SHARE/releases/tag/v0.1.22-alpha","tag_name":"v0.1.22-alpha",
   "name":"LYNX SHARE 0.1.22-alpha","draft":false,"prerelease":true,"id":12345678,"author":{"login":"Ka1-S","id":1},
   "body":"## New\r\n- **Update** button — see [the docs](https://x/y)\r\n- Café 🌶\r\n\r\n## Fixes\r\n* `crash` fixed\r\n",
   "assets":[
     {"name":"LYNX-0.1.22-alpha-linux-x86_64.tar.gz","size":40000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-linux-x86_64.tar.gz"},
     {"name":"LYNX-0.1.22-alpha-macos-universal.dmg","size":50000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-macos-universal.dmg"},
     {"name":"LYNX-0.1.22-alpha-setup-x64.exe","size":30000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-setup-x64.exe"},
     {"name":"LYNX-0.1.22-alpha-store.msix","size":30000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-store.msix"},
     {"name":"LYNX-0.1.22-alpha-windows-x64.zip","size":30000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-windows-x64.zip"},
     {"name":"LYNX-0.1.22-alpha-x86_64.AppImage","size":60000000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-x86_64.AppImage"},
     {"name":"LYNX-0.1.22-alpha-x86_64.AppImage.zsync","size":200000,"browser_download_url":"https://github.com/d/LYNX-0.1.22-alpha-x86_64.AppImage.zsync"},
     {"name":"LYNX.exe","size":90000000,"browser_download_url":"https://github.com/d/LYNX.exe"},
     {"name":"SHA256SUMS.txt","size":900,"browser_download_url":"https://github.com/d/SHA256SUMS.txt"}]},
  {"html_url":"h","tag_name":"nightly","name":"not a version","draft":false,"prerelease":true,"body":"","assets":[]},
  {"html_url":"https://github.com/Ka1-S/LYNX-SHARE/releases/tag/v0.1.21-alpha","tag_name":"v0.1.21-alpha","name":"LYNX SHARE 0.1.21-alpha",
   "draft":false,"prerelease":true,"body":null,"assets":[]},
  {"html_url":"h","tag_name":"v0.1.20-alpha","draft":false,"prerelease":true,"body":"old","assets":[], "reactions":{"+1":3}, "x":[1,2.5e3,-4,true,false,null]}
]"####;

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut s = Sha256Stream::new();
        s.add(bytes);
        s.finish()
    }

    #[test]
    fn update166b_versions_compare_like_semver() {
        let v = parse_version("v0.1.21-alpha");
        assert!(v.valid && v.major == 0 && v.minor == 1 && v.patch == 21 && v.pre == vec!["alpha"]);
        assert_eq!(v.text(), "0.1.21-alpha");
        assert!(parse_version("0.1").valid && parse_version("0.1").patch == 0);
        assert!(parse_version(" V1.2.3-rc.1+build.5 ").valid && parse_version("V1.2.3-rc.1+build.5").pre.len() == 2);
        for bad in ["", "nightly", "v1", "1.2.3.4.5", "1.x.3", "1.2.3-", "1.2.3-a..b", "1.2.3-ä"] {
            assert!(!parse_version(bad).valid, "{bad}");
        }
        let lt = |a: &str, b: &str| compare(&parse_version(a), &parse_version(b)) < 0 && compare(&parse_version(b), &parse_version(a)) > 0;
        assert!(lt("0.1.20", "0.1.21-alpha"));
        assert_eq!(compare(&parse_version("0.1.20-alpha"), &parse_version("0.1.20")), 0);
        assert!(lt("0.1.9", "0.1.10"));
        assert!(lt("0.9.99", "1.0.0"));
        assert!(lt("1.0.0-alpha", "1.0.0-alpha.1"));
        assert!(lt("1.0.0-alpha.1", "1.0.0-alpha.beta"));
        assert!(lt("1.0.0-alpha.beta", "1.0.0-beta"));
        assert!(lt("1.0.0-beta.2", "1.0.0-beta.11"));
        assert_eq!(compare(&parse_version("1.0.0-rc.1"), &parse_version("1.0.0")), 0);
        assert_eq!(compare(&parse_version("v0.1.20"), &parse_version("0.1.20+build7")), 0);
    }

    #[test]
    fn update166b_parses_the_release_list_and_picks_the_newest() {
        let mut error = String::new();
        let releases = parse_releases_with_error(UPDATE_FIXTURE, &mut error);
        assert!(error.is_empty(), "{error}");
        assert_eq!(releases.len(), 4);
        assert!(releases[0].draft && releases[0].version.text() == "0.1.23-alpha");
        let r = &releases[1];
        assert_eq!(r.tag, "v0.1.22-alpha");
        assert_eq!(r.name, "LYNX SHARE 0.1.22-alpha");
        assert!(r.prerelease && !r.draft);
        assert_eq!(r.page, "https://github.com/Ka1-S/LYNX-SHARE/releases/tag/v0.1.22-alpha");
        assert_eq!(r.assets.len(), 9);
        assert_eq!(r.assets[2].size, 30000000);
        assert_eq!(r.assets[2].url, "https://github.com/d/LYNX-0.1.22-alpha-setup-x64.exe");
        assert!(r.body.contains('\u{2014}'));
        assert!(r.body.contains("Café 🌶"));
        assert!(releases[2].body.is_empty());
        assert_eq!(newest_index(&releases, &parse_version("0.1.20")), 1);
        assert_eq!(newest_index(&releases, &parse_version("0.1.21")), 1);
        assert_eq!(newest_index(&releases, &parse_version("0.1.22")), -1);
        assert_eq!(newest_index(&releases, &parse_version("0.2.0")), -1);

        let one = parse_releases(r#"{"tag_name":"v1.0.0","draft":false,"assets":[{"name":"a","browser_download_url":"u"}]}"#);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].assets.len(), 1);
        error.clear();
        assert!(parse_releases_with_error(r#"{"message":"API rate limit exceeded for 1.2.3.4."}"#, &mut error).is_empty());
        assert!(error.contains("rate limit"));
        for bad in ["", "<html>", "[{\"tag_name\":\"v1.0.0\"", "[1,]", "{\"a\" 1}", "\"unterminated"] {
            error.clear();
            assert!(parse_releases_with_error(bad, &mut error).is_empty() && !error.is_empty(), "{bad}");
        }
        let deep = "[".repeat(200);
        assert!(parse_releases(&deep).is_empty());
    }

    #[test]
    fn update166b_flavour_detection_and_method() {
        let mut f = Facts { os: "windows".into(), ..Default::default() };
        assert_eq!(detect_flavour(&f), Flavour::WindowsPortable);
        f.uninstaller_beside_exe = true;
        assert_eq!(detect_flavour(&f), Flavour::WindowsInstaller);
        f.packaged = true;
        assert_eq!(detect_flavour(&f), Flavour::Store);
        assert!(!checks_for_updates(Flavour::Store) && method_for(Flavour::Store) == Method::None);
        f = Facts { os: "macos".into(), ..Default::default() };
        assert_eq!(detect_flavour(&f), Flavour::Macos);
        f.os = "linux".into();
        assert_eq!(detect_flavour(&f), Flavour::LinuxTarball);
        f.app_image_path = "/home/u/LYNX-0.1.20-alpha-x86_64.AppImage".into();
        assert_eq!(detect_flavour(&f), Flavour::LinuxAppImage);
        f.forced = "Portable".into();
        assert_eq!(detect_flavour(&f), Flavour::WindowsPortable);
        f.forced = "nonsense".into();
        assert_eq!(detect_flavour(&f), Flavour::LinuxAppImage);
        let f = Facts::default();
        assert_eq!(detect_flavour(&f), Flavour::Unknown);
        assert!(!checks_for_updates(Flavour::Unknown));
        assert_eq!(method_for(Flavour::WindowsInstaller), Method::RunInstaller);
        assert_eq!(method_for(Flavour::WindowsPortable), Method::DownloadAndReveal);
        assert_eq!(method_for(Flavour::Macos), Method::DownloadAndReveal);
        assert_eq!(method_for(Flavour::LinuxAppImage), Method::AppImageUpdate);
        assert_eq!(method_for(Flavour::LinuxTarball), Method::OpenPage);
        for fl in [
            Flavour::WindowsInstaller,
            Flavour::WindowsPortable,
            Flavour::Store,
            Flavour::Macos,
            Flavour::LinuxAppImage,
            Flavour::LinuxTarball,
        ] {
            assert_eq!(flavour_from_id(flavour_id(fl)), fl);
        }
    }

    #[test]
    fn update166b_asset_choice_per_flavour() {
        let releases = parse_releases(UPDATE_FIXTURE);
        assert_eq!(releases.len(), 4);
        let assets = &releases[1].assets;
        let name = |f: Flavour| {
            let i = asset_for(f, assets, "x86_64");
            if i < 0 { "-".to_string() } else { assets[i as usize].name.clone() }
        };
        assert_eq!(name(Flavour::WindowsInstaller), "LYNX-0.1.22-alpha-setup-x64.exe");
        assert_eq!(name(Flavour::WindowsPortable), "LYNX-0.1.22-alpha-windows-x64.zip");
        assert_eq!(name(Flavour::Macos), "LYNX-0.1.22-alpha-macos-universal.dmg");
        assert_eq!(name(Flavour::LinuxAppImage), "LYNX-0.1.22-alpha-x86_64.AppImage");
        assert_eq!(name(Flavour::LinuxTarball), "LYNX-0.1.22-alpha-linux-x86_64.tar.gz");
        assert_eq!(name(Flavour::Store), "-");
        assert_eq!(checksums_asset(assets), 8);
        assert_eq!(asset_for(Flavour::WindowsInstaller, &releases[2].assets, "x86_64"), -1);
        assert_eq!(checksums_asset(&releases[2].assets), -1);
    }

    // tests/PluginExport180bTests.inc: pluginexport188b_plugin_downloads_are_never_taken_for_the_app
    #[test]
    fn pluginexport188b_plugin_downloads_are_never_taken_for_the_app() {
        let assets: Vec<Asset> = [
            "LYNX-Plugins-0.1.26-win-x64.zip",
            "LYNX-Plugins-0.1.26-win-x64.7z",
            "LYNX-Plugins-0.1.26-linux-x86_64.tar.xz",
            "LYNX-Plugins-0.1.26-macos-universal.tar.xz",
            "LYNX-Plugins-0.1.26-SHA256SUMS.txt",
        ]
        .iter()
        .map(|name| Asset { name: name.to_string(), url: format!("https://example.invalid/{name}"), size: 1 })
        .collect();
        for f in [
            Flavour::WindowsInstaller,
            Flavour::WindowsPortable,
            Flavour::Macos,
            Flavour::LinuxAppImage,
            Flavour::LinuxTarball,
        ] {
            for arch in ["x86_64", "aarch64"] {
                assert_eq!(asset_for(f, &assets, arch), -1, "{f:?} {arch}");
            }
        }
        assert_eq!(checksums_asset(&assets), -1);
    }

    #[test]
    fn arm64_190oy_linux_packages_per_architecture() {
        let names = [
            "LYNX-0.1.31-alpha-x86_64.AppImage",
            "LYNX-0.1.31-alpha-x86_64.AppImage.zsync",
            "LYNX-0.1.31-alpha-linux-x86_64.tar.gz",
            "LYNX-0.1.31-alpha-aarch64.AppImage",
            "LYNX-0.1.31-alpha-aarch64.AppImage.zsync",
            "LYNX-0.1.31-alpha-linux-aarch64.tar.gz",
            "LYNX-Plugins-0.1.31-alpha-linux-aarch64.tar.xz",
            "SHA256SUMS.txt",
        ];
        let assets: Vec<Asset> = names
            .iter()
            .map(|n| Asset { name: n.to_string(), url: format!("https://example.invalid/{n}"), size: 1 })
            .collect();
        let name = |f: Flavour, arch: &str| {
            let i = asset_for(f, &assets, arch);
            if i < 0 { "-".to_string() } else { assets[i as usize].name.clone() }
        };
        assert_eq!(name(Flavour::LinuxAppImage, "aarch64"), "LYNX-0.1.31-alpha-aarch64.AppImage");
        assert_eq!(name(Flavour::LinuxTarball, "aarch64"), "LYNX-0.1.31-alpha-linux-aarch64.tar.gz");
        assert_eq!(name(Flavour::LinuxAppImage, "x86_64"), "LYNX-0.1.31-alpha-x86_64.AppImage");
        assert_eq!(name(Flavour::LinuxTarball, "x86_64"), "LYNX-0.1.31-alpha-linux-x86_64.tar.gz");
        let x86_only = &assets[..3];
        assert_eq!(asset_for(Flavour::LinuxAppImage, x86_only, "aarch64"), -1);
        assert_eq!(asset_for(Flavour::LinuxTarball, x86_only, "aarch64"), -1);
        assert_eq!(build_linux_arch(), if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" });
        assert_eq!(asset_for(Flavour::LinuxAppImage, &assets, build_linux_arch()), asset_for(Flavour::LinuxAppImage, &assets, ""));
    }

    #[test]
    fn update166b_checksum_verification() {
        let data = b"LYNX SHARE setup";
        let actual = sha256_hex(data);
        let upper = actual.to_ascii_uppercase();
        let sums = format!(
            "{}  LYNX-0.1.22-alpha-windows-x64.zip\n{}  LYNX-0.1.22-alpha-setup-x64.exe\r\n{} *LYNX.exe\nnot a line\n{}  short.txt\n",
            "a".repeat(64),
            upper,
            "b".repeat(64),
            "c".repeat(63)
        );
        let expected = checksum_for(&sums, "LYNX-0.1.22-alpha-setup-x64.exe");
        assert_eq!(expected, actual);
        assert!(checksum_matches(&expected, &actual) && checksum_matches(&expected, &upper));
        assert_eq!(checksum_for(&sums, "LYNX.exe"), "b".repeat(64));
        assert!(checksum_for(&sums, "short.txt").is_empty());
        assert!(checksum_for(&sums, "missing.exe").is_empty());
        assert!(checksum_for(&sums, "LYNX").is_empty());
        assert!(!checksum_matches(&expected, &sha256_hex(b"LYNX SHARE setuP")));
        let bytes: Vec<u8> = (0..300).map(|i| (i * 37 + 11) as u8).collect();
        for n in [0usize, 1, 55, 56, 63, 64, 65, 119, 120, 128, 300] {
            let mut s1 = Sha256Stream::new();
            let mut at = 0;
            while at < n {
                let end = (at + 7).min(n);
                s1.add(&bytes[at..end]);
                at = end;
            }
            assert_eq!(s1.finish(), sha256_hex(&bytes[..n]), "n={n}");
        }
        let mut abc = Sha256Stream::new();
        abc.add(b"abc");
        assert_eq!(abc.finish(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(!checksum_matches("", ""));
        assert!(!checksum_matches(&"g".repeat(64), &"g".repeat(64)));
    }

    #[test]
    fn update166b_skip_version_and_settings() {
        let s = parse_settings("automatic=0\nskipped=0.1.22-alpha\nlastCheck=1761900000000\njunk\n");
        assert!(!s.automatic && s.skipped == "0.1.22-alpha" && s.last_check_ms == 1761900000000);
        let again = parse_settings(&format_settings(&s));
        assert_eq!((again.automatic, &again.skipped, again.last_check_ms), (s.automatic, &s.skipped, s.last_check_ms));
        let d = parse_settings("");
        assert!(d.automatic && d.skipped.is_empty() && d.last_check_ms == 0);
        assert!(parse_settings("skipped=nonsense\nlastCheck=-5").skipped.is_empty());
        assert_eq!(parse_settings("lastCheck=x").last_check_ms, 0);

        let mut r = Release { version: parse_version("v0.1.22-alpha"), ..Default::default() };
        let mut skip = Settings::new();
        skip.skipped = "0.1.22-alpha".into();
        assert!(!should_show(&r, &skip, false));
        assert!(should_show(&r, &skip, true));
        r.version = parse_version("v0.1.23-alpha");
        assert!(should_show(&r, &skip, false));
        skip.skipped = "0.1.24".into();
        assert!(!should_show(&r, &skip, false));
        assert!(should_show(&r, &Settings::new(), false));
        assert!(cache_fresh(1000, 1000 + CACHE_LIFETIME_MS - 1));
        assert!(!cache_fresh(1000, 1000 + CACHE_LIFETIME_MS));
        assert!(!cache_fresh(0, 5));
        assert!(!cache_fresh(5000, 10));
    }

    #[test]
    fn update166b_release_notes_as_text() {
        let lines = release_notes(
            "# LYNX SHARE 0.1.22\r\n\r\nThe **update**\nbutton: see [the docs](https://x).\n\n\n\
             ## New\n- A `bar` ![shot](a.png)\n  continues here\n  - nested <b>bold</b>\n1. first\n\n\
             | Item | Where |\n|---|:---:|\n| Bar | Main window |\n\n---\n```\ncode **stays**\n```\n> quote <https://lynx-share.com>\n\\*not bold\\*\n",
        );
        use NoteKind::*;
        let want: Vec<(NoteKind, &str)> = vec![
            (Heading, "LYNX SHARE 0.1.22"),
            (Blank, ""),
            (Text, "The update button: see the docs."),
            (Blank, ""),
            (Heading, "New"),
            (Bullet, "A bar continues here"),
            (Bullet, "nested bold"),
            (Bullet, "1. first"),
            (Blank, ""),
            (Text, "Item  \u{B7}  Where"),
            (Blank, ""),
            (Text, "Bar  \u{B7}  Main window"),
            (Blank, ""),
            (Text, "code **stays**"),
            (Text, "quote https://lynx-share.com *not bold*"),
        ];
        assert_eq!(lines.len(), want.len(), "{lines:?}");
        for (l, (k, t)) in lines.iter().zip(&want) {
            assert_eq!(l.kind, *k);
            assert_eq!(l.text, *t);
        }
        assert!(lines.len() > 6 && lines[4].level == 2 && lines[6].level == 1);
        let text = release_notes_text(&lines);
        assert!(text.contains("\u{2022} A bar"));
        assert!(text.contains("    \u{2022} nested"));

        let em = release_notes("*Update* installs it, _really_; snake_case_name, 2 * 3 = 6, **bold**");
        assert_eq!(em.len(), 1);
        assert_eq!(em[0].text, "Update installs it, really; snake_case_name, 2 * 3 = 6, bold");
        assert!(release_notes("").is_empty() && release_notes("\n\n\n").is_empty());
        let alert = release_notes("Intro\n> [!IMPORTANT]\n> Still an alpha.\n>\n> More.");
        assert_eq!(alert.len(), 3);
        assert_eq!((alert[0].text.as_str(), alert[1].text.as_str(), alert[2].text.as_str()), ("Intro", "Still an alpha.", "More."));
        assert!(release_notes(">").is_empty() && release_notes("> [!NOTE]").is_empty());
        let logo = release_notes("<p align=\"center\"><img src=\"x.png\" width=\"96\"></p>\n\n**LYNX SHARE 0.1.20 alpha**: text");
        assert_eq!(logo.len(), 1);
        assert_eq!(logo[0].text, "LYNX SHARE 0.1.20 alpha: text");
    }

    // tests/GoBack190hlTests.inc
    const RELEASES_HL: &str = r#"[
  {"tag_name":"v0.1.30-alpha","draft":true,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.29-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.28.1-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.28-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.27-alpha","draft":false,"prerelease":true,"assets":[]}
]"#;

    #[test]
    fn goback190hl_a_the_running_build_equals_its_release_tag() {
        let cmp = |a: &str, b: &str| compare(&parse_version(a), &parse_version(b));
        assert_eq!(cmp("0.1.28", "0.1.28-alpha"), 0);
        assert_eq!(cmp("0.1.28-alpha", "0.1.28"), 0);
        assert!(cmp("0.1.27-alpha", "0.1.28") < 0 && cmp("0.1.28", "0.1.27-alpha") > 0);
        assert!(cmp("0.1.29-alpha", "0.1.28") > 0 && cmp("0.1.28", "0.1.29-alpha") < 0);
        assert!(cmp("0.1.27-alpha", "0.1.29-alpha") < 0);
        assert!(cmp("0.1.28-alpha", "0.1.28-beta") < 0 && cmp("0.1.28-alpha.2", "0.1.28-alpha.10") < 0);
        let hot = parse_version("v0.1.28.1-alpha");
        assert!(hot.valid && hot.revision == 1 && hot.text() == "0.1.28.1-alpha");
        assert_eq!(parse_version("0.1.28.1").text(), "0.1.28.1");
        assert_eq!(parse_version("0.1.28.0").text(), "0.1.28");
        assert_eq!(cmp("0.1.28.0", "0.1.28"), 0);
        assert!(cmp("0.1.28.1", "0.1.28-alpha") > 0 && cmp("0.1.28.1", "0.1.28") > 0 && cmp("0.1.28.1", "0.1.28.1-alpha") == 0);
        assert!(cmp("0.1.28.1-alpha", "0.1.29-alpha") < 0 && cmp("0.1.28.2", "0.1.28.10") < 0);

        let releases = parse_releases(RELEASES_HL);
        assert_eq!(releases.len(), 5);
        let at = |i: i32| if i >= 0 { releases[i as usize].version.text() } else { "none".to_string() };
        let at_in = |list: &[Release], i: i32| if i >= 0 { list[i as usize].version.text() } else { "none".to_string() };
        assert_eq!(at(newest_index(&releases, &parse_version("0.1.29"))), "none");
        assert_eq!(at(newest_index(&releases, &parse_version("0.1.28.1"))), "0.1.29-alpha");
        assert_eq!(at(newest_index(&releases, &parse_version("0.1.28"))), "0.1.29-alpha");
        assert_eq!(at(newest_index(&releases, &parse_version("0.1.27"))), "0.1.29-alpha");
        let up_to_0128 = &releases[2..];
        assert_eq!(at_in(up_to_0128, newest_index(up_to_0128, &parse_version("0.1.28"))), "0.1.28.1-alpha");
        assert!(newest_index(up_to_0128, &parse_version("0.1.28.1")) < 0);
        let up_to_0128only = &releases[3..];
        assert!(newest_index(up_to_0128only, &parse_version("0.1.28")) < 0);
        assert_eq!(at_in(up_to_0128only, rollback_index(up_to_0128only, &parse_version("0.1.28"), "")), "0.1.27-alpha");
        assert_eq!(at_in(up_to_0128only, rollback_index(up_to_0128only, &parse_version("0.1.28"), "0.1.27")), "0.1.27-alpha");
        assert_eq!(at_in(up_to_0128only, rollback_index(up_to_0128only, &parse_version("0.1.28"), "0.1.28-alpha")), "0.1.27-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.29"), "")), "0.1.28.1-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.29"), "0.1.28")), "0.1.28-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.28.1"), "0.1.28")), "0.1.28-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.28.1"), "")), "0.1.28-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.28.1"), "0.1.27")), "0.1.27-alpha");
        assert_eq!(at(rollback_index(&releases, &parse_version("0.1.28.1"), "0.1.29-alpha")), "0.1.28-alpha");
        assert!(rollback_index(&releases, &parse_version("0.1.27"), "") < 0);

        let mut s = Settings::new();
        s = after_rollback(s, &parse_version("0.1.28"));
        let mut r = Release { version: parse_version("v0.1.28-alpha"), ..Default::default() };
        assert!(!should_show(&r, &s, false) && should_show(&r, &s, true));
        r.version = parse_version("v0.1.28.1-alpha");
        assert!(should_show(&r, &s, false));
        let mut tagged = Settings::new();
        tagged.skipped = "0.1.28-alpha".into();
        assert_eq!(skip_left(tagged, &parse_version("0.1.28")).skipped, "0.1.28-alpha");
    }

    #[test]
    fn goback190hl_b_installing_txt_reads_right_in_0127_0128_and_now() {
        let note = InstallingNote { version: "0.1.27-alpha".into(), from: "0.1.29".into(), rollback: true };
        let text = format_installing(&note);
        assert!(text.len() >= 21 && text.ends_with("version=0.1.27-alpha\n"));
        // 0.1.27 reads everything after the first "version="
        let version_as_read_0127 = |installing: &str| -> String {
            match installing.find("version=") {
                Some(at) => installing[at + 8..].trim().to_string(),
                None => String::new(),
            }
        };
        assert_eq!(version_as_read_0127(&text), "0.1.27-alpha");
        assert!(parse_version(&version_as_read_0127(&text)).valid);
        let old190gh = "version=0.1.27-alpha\nfrom=0.1.28\nrollback=1\n";
        assert!(!parse_version(&version_as_read_0127(old190gh)).valid);
        // 0.1.28's reader (round 190gh): line by line, the keys at the line start
        let as_read_0128 = |installing: &str| -> InstallingNote {
            let mut note = InstallingNote::default();
            for line in installing.split('\n') {
                let value = line.split_once('=').map_or("", |(_, v)| v);
                if line.starts_with("version=") && note.version.is_empty() {
                    note.version = value.to_string();
                }
                if line.starts_with("from=") {
                    note.from = value.to_string();
                }
                if line.starts_with("rollback=") {
                    note.rollback = value == "1";
                }
            }
            note
        };
        let by0128 = as_read_0128(&text);
        assert!(by0128.version == "0.1.27-alpha" && by0128.from == "0.1.29" && by0128.rollback);
        let now = parse_installing(&text);
        assert!(now.version == "0.1.27-alpha" && now.from == "0.1.29" && now.rollback);
        let legacy = parse_installing(old190gh);
        assert!(legacy.version == "0.1.27-alpha" && legacy.from == "0.1.28" && legacy.rollback);
        let plain = parse_installing("version=0.1.28-alpha\n");
        assert!(plain.version == "0.1.28-alpha" && plain.from.is_empty() && !plain.rollback);
        assert_eq!(parse_installing("version= 0.1.28-alpha \r\nfrom=0.1.27\r\nrollback=0\r\n").from, "0.1.27");
        // an update (not going back) from an unknown version: still readable by 0.1.27
        let up = InstallingNote { version: "0.1.29-alpha".into(), ..InstallingNote::default() };
        let up_text = format_installing(&up);
        assert_eq!(version_as_read_0127(&up_text), "0.1.29-alpha");
        assert!(!parse_installing(&up_text).rollback && parse_installing(&up_text).from.is_empty());
    }

    // tests/GoBack190hlTests.inc: goback190hl_c_the_skip_is_in_the_settings_older_versions_read
    #[test]
    fn goback190hl_c_the_skip_is_in_the_settings_older_versions_read() {
        let s = Settings { previous: "0.1.28".into(), last_check_ms: 1763200000000, ..Settings::new() };
        // before the installer of the older version runs: only the skip, the previous stays until the restart
        let before = skip_left(s.clone(), &parse_version("0.1.29"));
        assert!(before.skipped == "0.1.29" && before.previous == "0.1.28" && before.last_check_ms == s.last_check_ms);
        let text = format_settings(&before);
        assert!(text.contains("\nskipped=0.1.29\n"));
        // what 0.1.27 does with it: parse, hide v0.1.29-alpha automatically, offer it manually
        let read = parse_settings(&text);
        let mut next = Release { version: parse_version("v0.1.29-alpha"), ..Default::default() };
        assert!(read.skipped == "0.1.29" && !should_show(&next, &read, false) && should_show(&next, &read, true));
        next.version = parse_version("v0.1.30-alpha");
        assert!(should_show(&next, &read, false));
        // after the restart a version that knows going back clears the previous; the skip stays
        let after = after_rollback(before, &parse_version("0.1.29"));
        assert!(after.skipped == "0.1.29" && after.previous.is_empty());
        // an already skipped newer version stays; a version that is no version changes nothing
        let later = Settings { skipped: "0.1.31-alpha".into(), ..Settings::new() };
        assert_eq!(skip_left(later, &parse_version("0.1.29")).skipped, "0.1.31-alpha");
        assert!(skip_left(s, &Version::default()).skipped.is_empty());
        // a hotfix with four numbers is skipped as written
        assert_eq!(skip_left(Settings::new(), &parse_version("0.1.28.1")).skipped, "0.1.28.1");
        assert_eq!(parse_settings("skipped=0.1.28.1\n").skipped, "0.1.28.1");
    }

    // tests/Beta190vrTests.inc
    #[test]
    fn beta190vr_versions_order_across_the_stage_change() {
        let cmp = |a: &str, b: &str| compare(&parse_version(a), &parse_version(b));
        let beta = parse_version("v0.1.34-beta");
        assert!(beta.valid && beta.patch == 34 && beta.pre == vec!["beta"] && beta.text() == "0.1.34-beta");
        assert!(cmp("0.1.33-alpha", "0.1.34-beta") < 0 && cmp("0.1.34-beta", "0.1.33-alpha") > 0);
        assert!(cmp("0.1.33", "0.1.34-beta") < 0 && cmp("0.1.34-beta", "0.1.33") > 0);
        assert!(cmp("0.1.34-beta", "0.1.35-beta") < 0 && cmp("0.1.35-beta", "0.1.34-beta") > 0);
        assert!(cmp("0.1.34", "0.1.35-beta") < 0 && cmp("0.1.34-beta", "0.1.35-alpha") < 0);
        assert!(cmp("0.1.31.2-alpha", "0.1.34-beta") < 0 && cmp("0.1.34.1-beta", "0.1.34-beta") > 0);
        assert!(cmp("0.1.34.1-beta", "0.1.35-beta") < 0 && cmp("0.1.33.9-alpha", "0.1.34") < 0);
        assert_eq!(cmp("0.1.34", "0.1.34-beta"), 0);
        assert_eq!(cmp("0.1.34-beta", "0.1.34"), 0);
        assert!(cmp("0.1.34-alpha", "0.1.34-beta") < 0 && cmp("0.1.34-beta", "0.1.34-beta.2") < 0);
        assert_eq!(release_tag("0.1.34", "beta"), "v0.1.34-beta");
        assert_eq!(release_tag("0.1.33", "alpha"), "v0.1.33-alpha");
        assert_eq!(release_tag(" 0.1.34.1 ", "beta"), "v0.1.34.1-beta");
        assert_eq!(release_tag("1.0.0", ""), "v1.0.0");
        assert_eq!(compare(&parse_version(&release_tag("0.1.34", "beta")), &parse_version("0.1.34")), 0);
    }

    const RELEASES_VR: &str = r#"[
  {"tag_name":"v0.1.35-beta","draft":true,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.34-beta","draft":false,"prerelease":true,"assets":[
     {"name":"LYNX-0.1.34-beta-aarch64.AppImage","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-aarch64.AppImage"},
     {"name":"LYNX-0.1.34-beta-aarch64.AppImage.zsync","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-aarch64.AppImage.zsync"},
     {"name":"LYNX-0.1.34-beta-linux-aarch64.tar.gz","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-linux-aarch64.tar.gz"},
     {"name":"LYNX-0.1.34-beta-linux-x86_64.tar.gz","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-linux-x86_64.tar.gz"},
     {"name":"LYNX-0.1.34-beta-macos-universal.dmg","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-macos-universal.dmg"},
     {"name":"LYNX-0.1.34-beta-setup-x64.exe","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-setup-x64.exe"},
     {"name":"LYNX-0.1.34-beta-store.msix","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-store.msix"},
     {"name":"LYNX-0.1.34-beta-windows-x64.zip","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-windows-x64.zip"},
     {"name":"LYNX-0.1.34-beta-x86_64.AppImage","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-x86_64.AppImage"},
     {"name":"LYNX-0.1.34-beta-x86_64.AppImage.zsync","size":1,"browser_download_url":"https://d/LYNX-0.1.34-beta-x86_64.AppImage.zsync"},
     {"name":"LYNX-Plugins-0.1.34-beta-win-x64.7z","size":1,"browser_download_url":"https://d/LYNX-Plugins-0.1.34-beta-win-x64.7z"},
     {"name":"SHA256SUMS.txt","size":1,"browser_download_url":"https://d/SHA256SUMS.txt"}]},
  {"tag_name":"v0.1.33-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.32-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.31.2-alpha","draft":false,"prerelease":true,"assets":[]},
  {"tag_name":"v0.1.31-alpha","draft":false,"prerelease":true,"assets":[]}
]"#;

    #[test]
    fn beta190vr_update_check_offers_the_beta_and_goes_back_to_the_alpha() {
        let releases = parse_releases(RELEASES_VR);
        assert_eq!(releases.len(), 6);
        let at = |list: &[Release], i: i32| if i >= 0 { list[i as usize].version.text() } else { "none".to_string() };
        for running in ["0.1.33", "0.1.33-alpha", "0.1.32", "0.1.31.2", "0.1.27"] {
            assert_eq!(at(&releases, newest_index(&releases, &parse_version(running))), "0.1.34-beta");
        }
        assert!(newest_index(&releases, &parse_version("0.1.34")) < 0);
        let mut later = releases.clone();
        later[0].draft = false;
        assert_eq!(at(&later, newest_index(&later, &parse_version("0.1.34"))), "0.1.35-beta");
        assert_eq!(at(&later, newest_index(&later, &parse_version("0.1.33"))), "0.1.35-beta");
        assert!(newest_index(&later, &parse_version("0.1.35")) < 0);
        for previous in ["", "0.1.33", "0.1.33-alpha", "v0.1.33-alpha"] {
            assert_eq!(at(&releases, rollback_index(&releases, &parse_version("0.1.34"), previous)), "0.1.33-alpha");
        }
        assert_eq!(at(&releases, rollback_index(&releases, &parse_version("0.1.34"), "0.1.32")), "0.1.32-alpha");
        assert_eq!(at(&later, rollback_index(&later, &parse_version("0.1.35"), "")), "0.1.34-beta");
        assert_eq!(at(&later, rollback_index(&later, &parse_version("0.1.35"), "0.1.34")), "0.1.34-beta");
        let recorded = after_update(Settings::new(), &parse_version("0.1.33"));
        assert_eq!(recorded.previous, "0.1.33");
        assert_eq!(at(&releases, rollback_index(&releases, &parse_version("0.1.34"), &recorded.previous)), "0.1.33-alpha");

        let mut s = Settings::new();
        s.skipped = "0.1.33-alpha".into();
        assert!(should_show(&releases[1], &s, false));
        s.skipped = "0.1.34-beta".into();
        assert!(!should_show(&releases[1], &s, false) && should_show(&releases[1], &s, true));
        s.skipped = "0.1.34".into();
        assert!(!should_show(&releases[1], &s, false));
        assert!(should_show(&later[0], &s, false));
        let left = after_rollback(Settings::new(), &parse_version("0.1.34"));
        assert!(left.skipped == "0.1.34" && left.previous.is_empty());
        assert!(!should_show(&releases[1], &parse_settings(&format_settings(&left)), false));
    }

    #[test]
    fn beta190vr_every_flavour_finds_its_beta_file() {
        let releases = parse_releases(RELEASES_VR);
        assert_eq!(releases.len(), 6);
        let assets = &releases[1].assets;
        let name = |f: Flavour, arch: &str| {
            let i = asset_for(f, assets, arch);
            if i >= 0 { assets[i as usize].name.clone() } else { "none".to_string() }
        };
        assert_eq!(name(Flavour::WindowsInstaller, "x86_64"), "LYNX-0.1.34-beta-setup-x64.exe");
        assert_eq!(name(Flavour::WindowsPortable, "x86_64"), "LYNX-0.1.34-beta-windows-x64.zip");
        assert_eq!(name(Flavour::Macos, "x86_64"), "LYNX-0.1.34-beta-macos-universal.dmg");
        assert_eq!(name(Flavour::LinuxAppImage, "x86_64"), "LYNX-0.1.34-beta-x86_64.AppImage");
        assert_eq!(name(Flavour::LinuxAppImage, "aarch64"), "LYNX-0.1.34-beta-aarch64.AppImage");
        assert_eq!(name(Flavour::LinuxTarball, "x86_64"), "LYNX-0.1.34-beta-linux-x86_64.tar.gz");
        assert_eq!(name(Flavour::LinuxTarball, "aarch64"), "LYNX-0.1.34-beta-linux-aarch64.tar.gz");
        assert!(checksums_asset(assets) >= 0 && assets[checksums_asset(assets) as usize].name == "SHA256SUMS.txt");
        assert!(!checks_for_updates(Flavour::Store) && method_for(Flavour::WindowsInstaller) == Method::RunInstaller);

        let note = AppImageNote {
            version: "0.1.34-beta".into(),
            from: "0.1.33".into(),
            old_copy: "/home/u/Apps/LYNX-0.1.33-alpha-x86_64.AppImage".into(),
            rollback: false,
        };
        let back = parse_app_image_note(&format_app_image_note(&note));
        assert!(back.version == note.version && back.from == note.from && back.old_copy == note.old_copy);
        assert_eq!(app_image_note_use(&back, &parse_version("0.1.34")), AppImageNoteUse::Show);
        assert_eq!(app_image_note_use(&back, &parse_version("0.1.33")), AppImageNoteUse::Keep);
        assert_eq!(
            app_image_old_copy(false, "/a/LYNX-0.1.33-alpha-x86_64.AppImage", "/a/LYNX-0.1.34-beta-x86_64.AppImage"),
            "/a/LYNX-0.1.33-alpha-x86_64.AppImage"
        );
        let inst = InstallingNote { version: "0.1.34-beta".into(), from: "0.1.33".into(), rollback: false };
        let read = parse_installing(&format_installing(&inst));
        assert!(read.version == "0.1.34-beta" && read.from == "0.1.33" && !read.rollback);
        assert_eq!(entries_newer_than(&parse_version("0.1.33-alpha")), entries_newer_than(&parse_version("0.1.33")));
        assert_eq!(entries_newer_than(&parse_version("0.1.34-beta")), entries_newer_than(&parse_version("0.1.34")));
    }

    // tests/Small190ghTests.inc (B2)
    #[test]
    fn small190gh_rollback_picks_the_recorded_previous_version_else_the_newest_older_one() {
        let releases = parse_releases(UPDATE_FIXTURE);
        assert_eq!(releases.len(), 4);
        let version_at = |i: i32| if i >= 0 { releases[i as usize].version.text() } else { "none".to_string() };
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.22-alpha"), "0.1.20-alpha")), "0.1.20-alpha");
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.22-alpha"), "")), "0.1.21-alpha");
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.22-alpha"), "junk")), "0.1.21-alpha");
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.22-alpha"), "0.1.19-alpha")), "0.1.21-alpha");
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.21-alpha"), "0.1.22-alpha")), "0.1.20-alpha");
        assert_eq!(version_at(rollback_index(&releases, &parse_version("0.1.24"), "0.1.23-alpha")), "0.1.22-alpha");
        assert_eq!(rollback_index(&releases, &parse_version("0.1.20-alpha"), ""), -1);
        assert_eq!(rollback_index(&releases, &Version::default(), "0.1.20-alpha"), -1);
        assert_eq!(rollback_index(&[], &parse_version("0.1.22-alpha"), "0.1.20-alpha"), -1);
    }

    #[test]
    fn small190gh_rollback_settings_round_trip_and_skip_the_left_version() {
        let mut s = Settings { automatic: false, last_check_ms: 1761900000000, ..Settings::new() };
        s = after_update(s, &parse_version("0.1.27"));
        assert_eq!(s.previous, "0.1.27");
        let back = parse_settings(&format_settings(&s));
        assert!(back.previous == "0.1.27" && !back.automatic && back.last_check_ms == 1761900000000);
        assert!(parse_settings("previous=nonsense\n").previous.is_empty());
        assert!(parse_settings("").previous.is_empty());
        assert!(!format_settings(&Settings::new()).contains("previous"));
        assert_eq!(after_update(s.clone(), &Version::default()).previous, "0.1.27");

        let after = after_rollback(s, &parse_version("0.1.28"));
        assert!(after.skipped == "0.1.28" && after.previous.is_empty() && !after.automatic);
        let mut r = Release { version: parse_version("0.1.28"), ..Default::default() };
        assert!(!should_show(&r, &after, false) && should_show(&r, &after, true));
        r.version = parse_version("0.1.29");
        assert!(should_show(&r, &after, false));
        let later = Settings { skipped: "0.1.30".into(), ..Settings::new() };
        assert_eq!(after_rollback(later, &parse_version("0.1.28")).skipped, "0.1.30");
    }

    // tests/Leftovers190nrTests.inc
    #[test]
    fn leftovers190nr_entries_newer_than_the_version_installed() {
        let names = |v: &str| entries_newer_than(&parse_version(v)).join(",");
        assert_eq!(names("0.1.29-alpha"), "licenses,installed-files.txt");
        assert_eq!(names("0.1.28.1-alpha"), "licenses,installed-files.txt");
        assert_eq!(names("0.1.30-alpha"), "installed-files.txt");
        assert_eq!(names("0.1.30"), "installed-files.txt");
        assert_eq!(names("0.1.31-alpha"), "");
        assert_eq!(names("0.1.31"), "");
        assert_eq!(names("0.1.32-alpha"), "");
        assert_eq!(names(""), "");
        assert_eq!(names("garbage"), "");
        for e in install_entries() {
            let n = e.name;
            assert!(!n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\', ':']));
            assert!(parse_version(e.since).valid);
            assert!(n != "LYNX.exe" && n != "Uninstall.exe");
        }
    }

    // tests/SmallBugs190srTests.inc (the AppImage note)
    #[test]
    fn smallbugs190sr_appimage_note_and_old_copy() {
        let note = AppImageNote {
            version: "0.1.34-alpha".into(),
            from: "0.1.33".into(),
            old_copy: "/home/u/My Apps/LYNX-0.1.33-alpha-x86_64.AppImage".into(),
            rollback: false,
        };
        let back = parse_app_image_note(&format_app_image_note(&note));
        assert!(back.version == note.version && back.from == note.from && back.old_copy == note.old_copy && !back.rollback);
        assert_eq!(parse_app_image_note("version=0.1.30\r\nrollback=1\r\nold=/x/y.AppImage\r\n").old_copy, "/x/y.AppImage");
        assert!(parse_app_image_note("version=0.1.30\nrollback=1\n").rollback);
        assert_eq!(app_image_note_use(&note, &parse_version("0.1.34")), AppImageNoteUse::Show);
        assert_eq!(app_image_note_use(&note, &parse_version("0.1.34-alpha")), AppImageNoteUse::Show);
        assert_eq!(app_image_note_use(&note, &parse_version("0.1.33")), AppImageNoteUse::Keep);
        assert_eq!(app_image_note_use(&note, &parse_version("0.1.35")), AppImageNoteUse::Drop);
        assert_eq!(app_image_note_use(&note, &parse_version("0.1.32")), AppImageNoteUse::Drop);
        assert_eq!(app_image_note_use(&AppImageNote::default(), &parse_version("0.1.34")), AppImageNoteUse::Drop);
        let back2 = AppImageNote { version: "0.1.32-alpha".into(), from: "0.1.33".into(), rollback: true, ..Default::default() };
        assert_eq!(app_image_note_use(&back2, &parse_version("0.1.32")), AppImageNoteUse::Show);
        assert!(parse_app_image_note(&format_app_image_note(&back2)).rollback);
        assert_eq!(app_image_old_copy(true, "/a/LYNX.AppImage", ""), "/a/LYNX.AppImage.zs-old");
        assert_eq!(
            app_image_old_copy(false, "/a/LYNX-0.1.33-alpha-x86_64.AppImage", "/a/LYNX-0.1.34-alpha-x86_64.AppImage"),
            "/a/LYNX-0.1.33-alpha-x86_64.AppImage"
        );
        assert!(app_image_old_copy(false, "/a/x.AppImage", "/a/x.AppImage").is_empty());
        assert!(app_image_old_copy(true, "", "").is_empty() && app_image_old_copy(false, "", "/d/x.AppImage").is_empty());
    }
}
