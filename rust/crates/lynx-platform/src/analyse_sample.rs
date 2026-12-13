//! The Analyse sample panel's pure logic: where a link goes (a direct file or an Internet Archive item), the saved
//! file's name following what was downloaded, the tempo / key / length / loudness texts, the half / double tempo
//! buttons and the panel's size. Port of the JUCE-free logic of `src/ui/AnalyseSample.cpp`; the download, the audio
//! analysis and the widgets are host glue. The link and file helpers are [`crate::sample_analysis`].

use crate::sample_analysis as sa;
use crate::value_math;

pub const PANEL_WIDTH: i32 = 560;
pub const PANEL_HEIGHT: i32 = 470;
/// A drag out of the waveform starts after this many pixels.
pub const DRAG_OUT_PIXELS: i32 = 4;

/// The Internet Archive's address (a check points it at a local server).
pub fn archive_base(override_base: &str) -> String {
    if override_base.is_empty() {
        "https://archive.org".to_string()
    } else {
        override_base.trim_end_matches('/').to_string()
    }
}

/// A file of an Internet Archive item's metadata JSON (as the panel reads it).
pub fn archive_files(metadata: &[(&str, &str, &str, i64)]) -> Vec<sa::ArchiveFile> {
    metadata
        .iter()
        .filter(|(name, _, _, _)| !name.is_empty())
        .map(|(name, format, source, size)| sa::ArchiveFile {
            name: name.to_string(),
            format: format.to_string(),
            source: source.to_string(),
            size: *size,
        })
        .collect()
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchPlan {
    /// Nothing to do: the message to show.
    Error(FetchError),
    /// A direct link to an audio file.
    Direct(String),
    /// An Internet Archive item: read its metadata, then pick a file.
    Archive { identifier: String, metadata_url: String, base: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    Offline,
    NotALink,
    Unsupported,
}

impl FetchError {
    pub fn text(self) -> &'static str {
        match self {
            FetchError::Offline => "LYNX SHARE is in offline mode (LYNX_OFFLINE or --offline), so nothing is downloaded.",
            FetchError::NotALink => "That is not a web link (it should start with https://).",
            FetchError::Unsupported => {
                "LYNX only fetches direct links to audio files (.wav, .mp3, .flac, .ogg, .m4a) and Internet Archive items. Download it with your browser instead: LYNX lists it under Recent downloads."
            }
        }
    }
}

/// The plan for a link (an Internet Archive link that names a file is a direct link).
pub fn fetch_plan(url: &str, offline: bool, archive_base_override: &str) -> FetchPlan {
    if offline {
        return FetchPlan::Error(FetchError::Offline);
    }
    let text = url.trim();
    let kind = sa::classify_link(text);
    match kind {
        sa::LinkKind::None => FetchPlan::Error(FetchError::NotALink),
        sa::LinkKind::Unsupported => FetchPlan::Error(FetchError::Unsupported),
        sa::LinkKind::ArchiveItem => {
            let identifier = sa::archive_identifier(text);
            let base = archive_base(archive_base_override);
            FetchPlan::Archive {
                identifier: identifier.clone(),
                metadata_url: format!("{}/metadata/{}", base, url_escape(&identifier)),
                base,
            }
        }
        _ => FetchPlan::Direct(text.to_string()),
    }
}

fn url_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let c = b as char;
        if b.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// The chosen Internet Archive file and its download URL (the first audio file when none was chosen).
pub fn archive_pick(files: &[sa::ArchiveFile], identifier: &str, base: &str, choice: Option<usize>) -> Option<(sa::ArchiveFile, String)> {
    let audio = sa::archive_audio_files(files);
    if audio.is_empty() {
        return None;
    }
    let pick = choice.unwrap_or(0).min(audio.len() - 1);
    let file = audio[pick].clone();
    let url = sa::archive_download_url(identifier, &file.name, base);
    Some((file, url))
}

/// A legal file name (the characters file systems refuse become '_').
pub fn legal_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32 { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() { "download".to_string() } else { cleaned }
}

fn extension(name: &str) -> String {
    match name.rfind('.') {
        Some(at) => name[at + 1..].to_ascii_lowercase(),
        None => String::new(),
    }
}

fn base_name(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) => &name[..at],
        None => name,
    }
}

/// The saved name follows what the file is (a link without an extension, or a wrong one).
pub fn final_name(name: &str, signature: &str, is_sample_extension: impl Fn(&str) -> bool) -> String {
    let name = legal_name(name);
    let ext = extension(&name);
    let agrees = ext == signature
        || (signature == "aiff" && ext == "aif")
        || (signature == "ogg" && (ext == "oga" || ext == "opus"))
        || (signature == "m4a" && ext == "aac")
        || (signature == "aac" && ext == "m4a");
    if !agrees || !is_sample_extension(&ext) {
        format!("{}.{}", base_name(&name), signature)
    } else {
        name
    }
}

/// A name no file in the folder has yet: "name.ext", "name (2).ext"...
pub fn unique_name(base: &str, ext: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("{}{}", base, ext);
    if !taken(&first) {
        return first;
    }
    for n in 2.. {
        let candidate = format!("{} ({}){}", base, n, ext);
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

pub fn key_text(root: &str, minor: bool) -> String {
    format!("{} {}", root, if minor { "minor" } else { "major" })
}

/// The tempo text: a whole number when the detector is that close, else one decimal.
pub fn bpm_text(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 { format!("{}", bpm.round() as i64) } else { format!("{:.1}", bpm) }
}

/// "m:ss".
pub fn time_text(seconds: f64) -> String {
    let s = seconds.round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// "−inf dB" or one decimal with the unit.
pub fn db_text(db: f64, unit: &str) -> String {
    if db <= -119.0 { format!("-inf {unit}") } else { format!("{db:.1} {unit}") }
}

/// The half / double tempo buttons.
pub fn half(bpm: f64) -> f64 {
    value_math::half_tempo(bpm)
}

pub fn double(bpm: f64) -> f64 {
    value_math::double_tempo(bpm)
}

/// Which of the sample's tempo and key "Use in project" applies.
pub fn use_targets(tempo_ticked: bool, key_ticked: bool) -> (bool, bool) {
    (tempo_ticked, key_ticked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_gets_its_plan() {
        assert_eq!(fetch_plan("https://x/a.wav", false, ""), FetchPlan::Direct("https://x/a.wav".into()));
        assert_eq!(fetch_plan("  https://x/a.wav  ", false, ""), FetchPlan::Direct("https://x/a.wav".into()));
        assert_eq!(fetch_plan("https://x/a.wav", true, ""), FetchPlan::Error(FetchError::Offline));
        assert_eq!(fetch_plan("not a link", false, ""), FetchPlan::Error(FetchError::NotALink));
        assert!(matches!(fetch_plan("https://example.com/page", false, ""), FetchPlan::Error(FetchError::Unsupported)));
        let plan = fetch_plan("https://archive.org/details/SomeItem", false, "http://localhost:8080/");
        match plan {
            FetchPlan::Archive { identifier, metadata_url, base } => {
                assert_eq!(identifier, "SomeItem");
                assert_eq!(metadata_url, "http://localhost:8080/metadata/SomeItem");
                assert_eq!(base, "http://localhost:8080");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(archive_base(""), "https://archive.org");
        assert_eq!(archive_base("http://x/"), "http://x");
        assert_eq!(FetchError::Offline.text(), "LYNX SHARE is in offline mode (LYNX_OFFLINE or --offline), so nothing is downloaded.");
    }

    #[test]
    fn archive_files_and_the_pick() {
        let metadata = [("a.wav", "WAVE", "original", 100), ("", "x", "", 0), ("b.mp3", "MP3", "derivative", 50)];
        let files = archive_files(&metadata);
        assert_eq!(files.len(), 2);
        let (file, url) = archive_pick(&files, "id", "https://archive.org", None).unwrap();
        assert_eq!(file.name, "a.wav");
        assert_eq!(url, "https://archive.org/download/id/a.wav");
        let (file, _) = archive_pick(&files, "id", "https://archive.org", Some(1)).unwrap();
        assert_eq!(file.name, "b.mp3");
        assert!(archive_pick(&[], "id", "https://archive.org", None).is_none());
    }

    #[test]
    fn the_saved_name_follows_the_signature() {
        let known = |e: &str| matches!(e, "wav" | "mp3" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aif");
        assert_eq!(final_name("take.wav", "wav", known), "take.wav");
        assert_eq!(final_name("take", "wav", known), "take.wav");
        assert_eq!(final_name("take.mp3", "wav", known), "take.wav");
        assert_eq!(final_name("take.aif", "aiff", known), "take.aif");
        assert_eq!(final_name("take.oga", "ogg", known), "take.oga");
        assert_eq!(final_name("take.aac", "m4a", known), "take.aac");
        assert_eq!(final_name("take.xyz", "wav", known), "take.wav");
        assert_eq!(final_name("", "wav", known), "download.wav");
        assert_eq!(legal_name("a/b:c*d?.wav"), "a_b_c_d_.wav");
        assert_eq!(legal_name("   "), "download");
        let taken = |n: &str| n == "a.wav" || n == "a (2).wav";
        assert_eq!(unique_name("a", ".wav", taken), "a (3).wav");
        assert_eq!(unique_name("b", ".wav", taken), "b.wav");
    }

    #[test]
    fn the_value_texts() {
        assert_eq!(bpm_text(120.0), "120");
        assert_eq!(bpm_text(120.04), "120");
        assert_eq!(bpm_text(120.2), "120.2");
        assert_eq!(time_text(59.6), "1:00");
        assert_eq!(time_text(61.0), "1:01");
        assert_eq!(time_text(5.0), "0:05");
        assert_eq!(db_text(-120.0, "dB"), "-inf dB");
        assert_eq!(db_text(-6.25, "dB"), "-6.2 dB");
        assert_eq!(key_text("C", false), "C major");
        assert_eq!(key_text("A", true), "A minor");
        assert_eq!(half(120.0), 60.0);
        assert_eq!(double(120.0), 240.0);
        assert_eq!(use_targets(true, false), (true, false));
        assert_eq!((PANEL_WIDTH, PANEL_HEIGHT, DRAG_OUT_PIXELS), (560, 470, 4));
    }
}
