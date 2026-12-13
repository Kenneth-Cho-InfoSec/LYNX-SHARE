//! Port of the pure helpers of `src/core/SampleAnalysis.{h,cpp}`: unfinished downloads, the recent audio listing, XDG's
//! Downloads folder, link classification, Internet Archive names and URLs, download file names and audio signatures.
//! The audio analysis itself (tempo, key, waveform) is the DSP's.

/// A file of a listing (the C++ `sampleanalysis::FileInfo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    pub path: String,
    /// without the folder
    pub name: String,
    /// bytes
    pub size: i64,
    /// ms since 1970
    pub modified: i64,
}

/// One file of an Internet Archive item ("files": name, format, source, size).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveFile {
    pub name: String,
    pub format: String,
    pub source: String,
    pub size: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkKind {
    #[default]
    None,
    DirectAudio,
    ArchiveItem,
    Unsupported,
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn extension_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot != 0 => &name[dot + 1..],
        _ => "",
    }
}

/// A browser's or downloader's file that is not finished yet (".part", ".crdownload"...), or a hidden file.
pub fn is_unfinished(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.starts_with('~') {
        return true;
    }
    let n = lower(name);
    if [".part", ".crdownload", ".download", ".tmp", ".partial", ".opdownload", ".!ut", ".aria2"].iter().any(|t| n.ends_with(t)) {
        return true;
    }
    n.contains(".part-frag")
}

/// The audio files of a Downloads listing, newest first: audio by `is_audio_extension`, finished, not empty, modified
/// within `max_age_days` of `now_ms` (0: any age); at most `max_count`.
pub fn recent_audio(listing: Vec<FileInfo>, now_ms: i64, max_age_days: i32, max_count: usize, is_audio_extension: impl Fn(&str) -> bool) -> Vec<FileInfo> {
    let oldest = if max_age_days > 0 { now_ms - max_age_days as i64 * 86_400_000 } else { i64::MIN };
    let mut out: Vec<FileInfo> = listing
        .into_iter()
        .filter(|f| {
            let ext = extension_of(&f.name);
            !is_unfinished(&f.name) && !ext.is_empty() && is_audio_extension(ext) && f.size > 0 && f.modified >= oldest
        })
        .collect();
    out.sort_by(|a, b| if a.modified != b.modified { b.modified.cmp(&a.modified) } else { a.name.cmp(&b.name) });
    out.truncate(max_count);
    out
}

/// Linux: the Downloads folder XDG's user-dirs.dirs names, with $HOME expanded; "" when it doesn't say.
pub fn xdg_download_dir(text: &str, home: &str) -> String {
    let mut found = String::new();
    for line in text.split('\n') {
        let line = line.trim_start_matches([' ', '\t']);
        if !line.starts_with("XDG_DOWNLOAD_DIR") {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let mut value = line[eq + 1..].trim_end_matches(['\r', ' ', '\t']).to_owned();
        if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            value = value[1..value.len() - 1].to_owned();
        }
        if let Some(rest) = value.strip_prefix("$HOME") {
            value = format!("{home}{rest}");
        } else if let Some(rest) = value.strip_prefix("${HOME}") {
            value = format!("{home}{rest}");
        }
        if value.is_empty() || !value.starts_with('/') || value == home || value == format!("{home}/") {
            continue;
        }
        while value.len() > 1 && value.ends_with('/') {
            value.pop();
        }
        found = value;
    }
    found
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct UrlParts {
    scheme: String,
    host: String,
    path: String,
}

fn split_url(url: &str) -> UrlParts {
    let s = url.trim();
    let Some(colon) = s.find("://") else { return UrlParts::default() };
    let scheme = lower(&s[..colon]);
    let rest = &s[colon + 3..];
    let slash = rest.find(['/', '?', '#']);
    let mut host = slash.map(|i| &rest[..i]).unwrap_or(rest);
    if let Some(at) = host.rfind('@') {
        host = &host[at + 1..];
    }
    if let Some(port) = host.find(':') {
        host = &host[..port];
    }
    let path = match slash {
        Some(i) if rest.as_bytes()[i] == b'/' => {
            let p = &rest[i..];
            match p.find(['?', '#']) {
                Some(q) => p[..q].to_owned(),
                None => p.to_owned(),
            }
        }
        _ => String::new(),
    };
    UrlParts { scheme, host: lower(host), path }
}

fn hex_value(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        _ => -1,
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && hex_value(b[i + 1]) >= 0 && hex_value(b[i + 2]) >= 0 {
            out.push((hex_value(b[i + 1]) * 16 + hex_value(b[i + 2])) as u8);
            i += 3;
        } else if b[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_archive_host(host: &str) -> bool {
    host == "archive.org" || host == "www.archive.org"
}

const LINK_AUDIO_EXTENSIONS: [&str; 10] = ["wav", "mp3", "flac", "ogg", "oga", "m4a", "aif", "aiff", "opus", "wv"];

fn parts_after(path: &str, word: &str) -> Vec<String> {
    let lead = format!("/{word}/");
    if !path.starts_with(&lead) {
        return Vec::new();
    }
    path[lead.len()..].split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

/// What a web link names: not a link, a direct audio file, an Internet Archive item, or a page LYNX does not fetch.
pub fn classify_link(url: &str) -> LinkKind {
    let p = split_url(url);
    if (p.scheme != "http" && p.scheme != "https") || p.host.is_empty() {
        return LinkKind::None;
    }
    if is_archive_host(&p.host) && !archive_identifier(url).is_empty() {
        return if archive_file_in_link(url).is_empty() { LinkKind::ArchiveItem } else { LinkKind::DirectAudio };
    }
    let last = p.path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let ext = lower(extension_of(&percent_decode(&p.path[last..])));
    if LINK_AUDIO_EXTENSIONS.contains(&ext.as_str()) { LinkKind::DirectAudio } else { LinkKind::Unsupported }
}

/// The Internet Archive item's identifier in archive.org/details/<id> or /download/<id> ("" if none).
pub fn archive_identifier(url: &str) -> String {
    let p = split_url(url);
    if !is_archive_host(&p.host) {
        return String::new();
    }
    for word in ["details", "download"] {
        let parts = parts_after(&p.path, word);
        if let Some(first) = parts.first() {
            let id = percent_decode(first);
            let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_');
            return if ok { id } else { String::new() };
        }
    }
    String::new()
}

/// The direct file of an archive.org/download/<id>/<file> link ("" when the link names only the item).
pub fn archive_file_in_link(url: &str) -> String {
    let p = split_url(url);
    if !is_archive_host(&p.host) {
        return String::new();
    }
    let parts = parts_after(&p.path, "download");
    if parts.len() < 2 {
        return String::new();
    }
    let name = parts[1..].iter().map(|s| percent_decode(s)).collect::<Vec<_>>().join("/");
    if LINK_AUDIO_EXTENSIONS.contains(&lower(extension_of(&name)).as_str()) { name } else { String::new() }
}

fn archive_rank(name: &str) -> i32 {
    match lower(extension_of(name)).as_str() {
        "flac" | "wav" | "aif" | "aiff" => 0,
        "mp3" => 1,
        "ogg" | "oga" | "opus" | "m4a" => 2,
        _ => -1,
    }
}

fn stem(name: &str) -> &str {
    name.rfind('.').map(|d| &name[..d]).unwrap_or(name)
}

/// The item's audio files in the order the panel offers them: originals first, lossless before lossy, then by name;
/// derivatives of a listed original are dropped.
pub fn archive_audio_files(files: &[ArchiveFile]) -> Vec<ArchiveFile> {
    let mut out: Vec<ArchiveFile> = files
        .iter()
        .filter(|f| archive_rank(&f.name) >= 0 && !f.name.contains("../") && !f.name.starts_with('/'))
        .cloned()
        .collect();
    let originals: Vec<String> = out.iter().filter(|f| f.source != "derivative").map(|f| stem(&f.name).to_owned()).collect();
    out.retain(|f| !(f.source == "derivative" && originals.iter().any(|o| o == stem(&f.name))));
    out.sort_by(|a, b| {
        let (oa, ob) = (a.source == "derivative", b.source == "derivative");
        oa.cmp(&ob).then(archive_rank(&a.name).cmp(&archive_rank(&b.name))).then(a.name.cmp(&b.name))
    });
    out
}

/// https://archive.org/download/<id>/<name> with the name's path parts percent-encoded.
pub fn archive_download_url(identifier: &str, name: &str, base: &str) -> String {
    let mut encoded = String::new();
    for b in name.bytes() {
        let c = b as char;
        if b.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '/') {
            encoded.push(c);
        } else {
            encoded += &format!("%{b:02X}");
        }
    }
    format!("{base}/download/{identifier}/{encoded}")
}

/// The file name a download is saved as: the link's last path part, percent-decoded, without characters file systems
/// refuse, at most 120 characters; "download.<ext>" when nothing is left.
pub fn file_name_for_link(url: &str) -> String {
    file_name_for_link_with(url, "wav")
}

/// [`file_name_for_link`] with another extension when the link names none.
pub fn file_name_for_link_with(url: &str, fallback_ext: &str) -> String {
    let p = split_url(url);
    let last = p.path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let name = percent_decode(&p.path[last..]);
    let mut clean: String = name
        .chars()
        .map(|c| if (c as u32) < 32 || "<>:\"/\\\\|?*".contains(c) { '_' } else { c })
        .collect();
    while clean.starts_with('.') || clean.starts_with(' ') {
        clean.remove(0);
    }
    while clean.ends_with('.') || clean.ends_with(' ') {
        clean.pop();
    }
    if clean.len() > 120 {
        let ext = extension_of(&clean).to_owned();
        let mut cut = clean[..120 - if ext.is_empty() { 0 } else { ext.len() + 1 }].to_owned();
        // not in the middle of a UTF-8 character
        while cut.as_bytes().last().is_some_and(|b| b & 0xC0 == 0x80) {
            cut.pop();
        }
        if cut.as_bytes().last().is_some_and(|b| b & 0x80 != 0) {
            cut.pop();
        }
        let ext_part = if ext.is_empty() { String::new() } else { format!(".{ext}") };
        clean = cut + &ext_part;
    }
    if clean.is_empty() || extension_of(&clean).is_empty() {
        clean = format!("{}.{}", if clean.is_empty() { "download" } else { &clean }, fallback_ext);
    }
    clean
}

/// What the first bytes of a file say it is: "wav", "aiff", "flac", "ogg", "mp3", "m4a", "wv", "aac", or "" (not audio).
pub fn audio_signature(b: &[u8]) -> &'static str {
    let at = |offset: usize, text: &[u8]| offset + text.len() <= b.len() && &b[offset..offset + text.len()] == text;
    if (at(0, b"RIFF") || at(0, b"RF64") || at(0, b"BW64")) && at(8, b"WAVE") {
        return "wav";
    }
    if at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")) {
        return "aiff";
    }
    if at(0, b"fLaC") {
        return "flac";
    }
    if at(0, b"OggS") {
        return "ogg";
    }
    if at(0, b"wvpk") {
        return "wv";
    }
    if at(4, b"ftyp") {
        return "m4a";
    }
    if at(0, b"ID3") {
        return "mp3";
    }
    if b.len() >= 2 && b[0] == 0xFF && (b[1] & 0xE0) == 0xE0 && (b[1] & 0x06) != 0 {
        return "mp3";
    }
    if b.len() >= 2 && b[0] == 0xFF && (b[1] & 0xF6) == 0xF0 {
        return "aac";
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/AnalyseSample190vjTests.inc
    #[test]
    fn analyse190vj_recent_files_and_downloads_folder() {
        let now = 1_700_000_000_000i64;
        let listing = vec![
            FileInfo { path: "/d/new.wav".into(), name: "new.wav".into(), size: 5000, modified: now },
            FileInfo { path: "/d/beat.mp3".into(), name: "beat.mp3".into(), size: 5000, modified: now - 40_000 },
            FileInfo { path: "/d/old.wav".into(), name: "old.wav".into(), size: 5000, modified: now - 40 * 86_400_000 },
            FileInfo { path: "/d/x.part".into(), name: "x.part".into(), size: 5000, modified: now },
            FileInfo { path: "/d/empty.wav".into(), name: "empty.wav".into(), size: 0, modified: now },
            FileInfo { path: "/d/noext".into(), name: "noext".into(), size: 5000, modified: now },
            FileInfo { path: "/d/.hidden.wav".into(), name: ".hidden.wav".into(), size: 5000, modified: now },
            FileInfo { path: "/d/Loop.OGG".into(), name: "Loop.OGG".into(), size: 5000, modified: now - 30_000 },
        ];
        let audio_ext = |e: &str| matches!(e.to_ascii_lowercase().as_str(), "wav" | "mp3" | "ogg");
        let recent = recent_audio(listing.clone(), now, 30, 10, audio_ext);
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].name, "new.wav");
        assert_eq!(recent[1].name, "Loop.OGG");
        assert_eq!(recent[2].name, "beat.mp3");
        assert_eq!(recent_audio(listing.clone(), now, 0, 10, audio_ext).len(), 4); // (any age)
        assert_eq!(recent_audio(listing, now, 30, 1, audio_ext).len(), 1);
        assert!(is_unfinished("x.part") && is_unfinished("y.tmp") && is_unfinished("z.wav.download") && !is_unfinished("song.wav"));

        let dirs = "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Baixados\"\n";
        assert_eq!(xdg_download_dir(dirs, "/home/u"), "/home/u/Baixados");
        assert_eq!(xdg_download_dir("XDG_DOWNLOAD_DIR=\"/data/dl/\"\n", "/home/u"), "/data/dl");
        assert_eq!(xdg_download_dir("XDG_DOWNLOAD_DIR=\"$HOME/\"\n", "/home/u"), ""); // (the home folder itself: none)
        assert_eq!(xdg_download_dir("XDG_MUSIC_DIR=\"$HOME/Music\"\n", "/home/u"), "");
    }

    #[test]
    fn analyse190vj_links() {
        use LinkKind::*;
        assert_eq!(classify_link("https://example.com/beats/My%20Beat.wav"), DirectAudio);
        assert_eq!(classify_link("http://127.0.0.1:8765/a.mp3?x=1#y"), DirectAudio);
        assert_eq!(classify_link("https://cdn.example.org/x/track.FLAC"), DirectAudio);
        assert_eq!(classify_link("https://example.com/beat.m4a"), DirectAudio);
        assert_eq!(classify_link("https://example.com/page.html"), Unsupported);
        assert_eq!(classify_link("https://example.com/watch?v=abc"), Unsupported);
        assert_eq!(classify_link("ftp://example.com/a.wav"), None);
        assert_eq!(classify_link("just text"), None);
        assert_eq!(classify_link("https://archive.org/details/some-item_01"), ArchiveItem);
        assert_eq!(classify_link("https://archive.org/details/some-item_01/track.mp3"), ArchiveItem); // (a page in the item)
        assert_eq!(classify_link("https://archive.org/download/some-item_01/disc%201/track%2001.flac"), DirectAudio);
        assert_eq!(archive_identifier("https://www.archive.org/details/abc.def-1?tab=about"), "abc.def-1");
        assert_eq!(archive_identifier("https://archive.org/search?q=x"), "");
        assert_eq!(archive_identifier("https://example.com/details/abc"), "");
        assert_eq!(archive_file_in_link("https://archive.org/download/item/disc%201/track%2001.flac"), "disc 1/track 01.flac");
        assert_eq!(archive_download_url("item", "disc 1/track 01.flac", "https://archive.org"), "https://archive.org/download/item/disc%201/track%2001.flac");

        let files = vec![
            ArchiveFile { name: "a.mp3".into(), format: "VBR MP3".into(), source: "derivative".into(), size: 10 },
            ArchiveFile { name: "a.flac".into(), format: "Flac".into(), source: "original".into(), size: 30 },
            ArchiveFile { name: "b.ogg".into(), format: "Ogg Vorbis".into(), source: "derivative".into(), size: 5 },
            ArchiveFile { name: "cover.jpg".into(), format: "JPEG".into(), source: "original".into(), size: 1 },
            ArchiveFile { name: "c.wav".into(), format: "WAVE".into(), source: "original".into(), size: 50 },
            ArchiveFile { name: "../evil.wav".into(), format: "WAVE".into(), source: "original".into(), size: 1 },
        ];
        let audio = archive_audio_files(&files);
        assert_eq!(audio.len(), 3);
        assert_eq!(audio[0].name, "a.flac");
        assert_eq!(audio[1].name, "c.wav");
        assert_eq!(audio[2].name, "b.ogg");

        assert_eq!(file_name_for_link("https://x.org/My%20Beat%3F.wav?dl=1"), "My Beat_.wav");
        assert_eq!(file_name_for_link("https://x.org/"), "download.wav");
        assert_eq!(file_name_for_link_with("https://x.org/get", "mp3"), "get.mp3");
        assert!(file_name_for_link(&format!("https://x.org/{}.flac", "a".repeat(300))).len() <= 120);

        assert_eq!(audio_signature(b"RIFF\0\0\0\0WAVE"), "wav");
        assert_eq!(audio_signature(b"ID3\x04"), "mp3");
        assert_eq!(audio_signature(&[0xFF, 0xFB, 0x90]), "mp3");
        assert_eq!(audio_signature(b"fLaC"), "flac");
        assert_eq!(audio_signature(b"\0\0\0\x20ftypM4A"), "m4a");
        assert_eq!(audio_signature(b"<!DOCTYPE"), "");
        assert_eq!(audio_signature(b"RIF"), "");
    }
}
