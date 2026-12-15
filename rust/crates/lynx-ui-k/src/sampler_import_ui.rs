//! Opening other samplers' instruments (.dwp / .dwb DirectWave programs and banks, .gig GigaStudio instruments, .nki
//! Kontakt instruments) from the Browser, a drop on the Channel Rack or a double click.
//!
//! Port of the non-JUCE logic of `src/ui/SamplerImportUi.cpp` and of the format checks it uses from
//! `src/core/SamplerImport.cpp`. The importer itself (`importFile`, the .gig / .sf2 / .nki readers) is not ported in
//! this crate; the file access it is given, the report text and the extension checks are. The Browser menu and the
//! dialog are host glue.

use std::path::Path;

use lynx_engine::time_stretch::SampleData;

/// Decodes audio file bytes by extension: WAV, AIFF, MP3, Ogg and WavPack through
/// `lynx_engine_e::sample_library` (the crate that owns LYNX's audio sample decoders), FLAC through `lynx_codecs`.
/// (`lynx-formats` owns the project file formats, not the audio codecs.)
pub fn decode_audio(path: &Path, bytes: &[u8]) -> Option<SampleData> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "flac" {
        let d = lynx_codecs::flac::decode_f32(bytes)?;
        let mut channels = d.data.into_iter();
        let left = channels.next()?;
        if left.is_empty() {
            return None;
        }
        let right = channels.next().unwrap_or_default();
        return Some(SampleData { sample_rate: d.sample_rate as f64, left, right, ..SampleData::default() });
    }
    lynx_engine_e::sample_library::decode_by_extension(path, bytes)
}

/// The formats opened on a double click / a drop (lower case, without the dot): a DirectWave channel.
pub fn handles(extension: &str) -> bool {
    matches!(extension.to_ascii_lowercase().as_str(), "dwp" | "dwb" | "gig" | "nki")
}

/// `handles` and the formats that open as a DirectWave program on request only (.sf2 / .sf3).
pub fn opens_as_program(extension: &str) -> bool {
    let e = extension.to_ascii_lowercase();
    handles(&e) || e == "sf2" || e == "sf3"
}

/// The file access the importer works through.
pub struct Access {
    /// A file exists.
    pub exists: Box<dyn Fn(&str) -> bool>,
    /// A file's first `min(size, limit)` bytes (empty: missing or unreadable).
    pub read: Box<dyn Fn(&str, usize) -> Vec<u8>>,
    /// `count` bytes at `offset` of a file; empty = unreadable.
    pub read_at: Box<dyn Fn(&str, u64, usize) -> Vec<u8>>,
    /// 0 = missing.
    pub size: Box<dyn Fn(&str) -> u64>,
    /// Stores audio that only exists inside the imported file as a WAV file; returns its path ("" = failed).
    pub save_wav: Box<dyn Fn(&[u8], &str) -> String>,
    /// A file named `file_name` somewhere below `folder` (a bounded search); "" = none.
    pub find_below: Box<dyn Fn(&str, &str) -> String>,
    /// This system's path separator.
    pub separator: char,
    /// FL's path variables (.dwp zone paths), as the C++ `Access::roots` (`flStudioAccess().roots` in the UI);
    /// the host fills these in, the disk access leaves them empty.
    pub roots: lynx_core_g::samplerimport::FlPathRoots,
}

/// What the import could not bring over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// "DirectWave program", "GigaStudio", …
    pub format: String,
    /// The program / instrument.
    pub name: String,
    /// In the file (.gig: several).
    pub instruments: i32,
    /// The one imported.
    pub instrument: i32,
    /// Zones of the LYNX channel.
    pub zones: i32,
    pub missing_samples: i32,
    /// What could not be brought over, in words (shown by the import dialog).
    pub skipped: Vec<String>,
    /// Why nothing was imported.
    pub error: String,
}

/// JUCE's default string hash (`DefaultHashFunctions::generateHash`): 31-based over the characters, modulo the limit.
pub fn generate_hash(key: &str, upper_limit: i64) -> i64 {
    let mut h: i64 = 0;
    for c in key.chars() {
        h = h.wrapping_mul(31).wrapping_add(c as u32 as i64);
    }
    h.rem_euclid(upper_limit)
}

/// A legal file name as JUCE's `File::createLegalFileName` makes it.
pub fn legal_file_name(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| if "\"*/:<>?\\|".contains(c) || (c as u32) < 32 { '_' } else { c })
        .collect();
    out.trim().to_string()
}

/// The audio inside an imported file goes to `<settings>/imported-samples/<file>/<name>-<hash>.wav` (kept by content).
pub fn save_wav(folder: &Path, wav: &[u8], name: &str) -> String {
    let _ = std::fs::create_dir_all(folder);
    let head = String::from_utf8_lossy(&wav[..wav.len().min(65536)]);
    let key = format!("{head}{}", wav.len());
    let hash = format!("{:x}", generate_hash(&key, 0x7FFFFFFF));
    let base = legal_file_name(name);
    let file = folder.join(format!("{}-{hash}.wav", &base[..base.len().min(80)]));
    if !file.exists() && std::fs::write(&file, wav).is_err() {
        return String::new();
    }
    file.to_string_lossy().into_owned()
}

/// A bounded, recursive search for a file name (case-insensitive) below a folder.
pub fn find_below(folder: &str, name: &str, max_entries: usize) -> String {
    if folder.is_empty() {
        return String::new();
    }
    let dir = Path::new(folder);
    if !dir.is_dir() {
        return String::new();
    }
    let wanted = name.to_lowercase();
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            if path.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == wanted) {
                return path.to_string_lossy().into_owned();
            }
            seen += 1;
            if seen > max_entries {
                return String::new();
            }
        }
    }
    String::new()
}

/// The import's file access for `source`: audio written under `<settings>/imported-samples/<file>`.
pub fn disk_access(source: &Path) -> Access {
    let folder = lynx_platform::paths::settings_folder()
        .join("imported-samples")
        .join(legal_file_name(&source.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned())));
    Access {
        exists: Box::new(|p| Path::new(p).is_absolute() && Path::new(p).is_file()),
        read: Box::new(|p, limit| {
            let Ok(data) = std::fs::read(p) else { return Vec::new() };
            data[..data.len().min(limit)].to_vec()
        }),
        read_at: Box::new(|p, at, n| {
            use std::io::{Read, Seek, SeekFrom};
            let Ok(mut f) = std::fs::File::open(p) else { return Vec::new() };
            if f.seek(SeekFrom::Start(at)).is_err() {
                return Vec::new();
            }
            let mut out = vec![0u8; n];
            match f.read_exact(&mut out) {
                Ok(()) => out,
                Err(_) => Vec::new(),
            }
        }),
        size: Box::new(|p| std::fs::metadata(p).map_or(0, |m| m.len())),
        save_wav: Box::new(move |wav, name| save_wav(&folder, wav, name)),
        find_below: Box::new(|folder, name| find_below(folder, name, 20000)),
        separator: std::path::MAIN_SEPARATOR,
        roots: lynx_core_g::samplerimport::FlPathRoots::default(),
    }
}

/// The import dialog's text (none when everything came over).
pub fn report_text(file_name: &str, r: &Report, imported: bool) -> Option<String> {
    if imported && r.skipped.is_empty() && r.missing_samples == 0 {
        return None;
    }
    let mut text = String::new();
    if !imported {
        text.push_str("Nothing was imported.\n\n");
        text.push_str(&r.error);
    } else {
        text.push_str(&format!("Imported as a DirectWave channel: {} ({} zones)", r.name, r.zones));
        if r.instruments > 1 {
            text.push_str(&format!("\nInstrument {} / {}", r.instrument + 1, r.instruments));
        }
        text.push_str("\n\nNot brought over:");
        for s in &r.skipped {
            text.push_str("\n- ");
            text.push_str(s);
        }
    }
    let _ = file_name;
    Some(text)
}

/// Whether a file with several instruments asks which one (the menu is host glue).
pub fn asks_which_instrument(names: &[String]) -> bool {
    names.len() > 1
}

/// The menu's entries for a file with several instruments (at most 500).
pub fn instrument_menu_items(names: &[String]) -> Vec<(i32, String)> {
    names.iter().take(500).enumerate().map(|(i, n)| (i as i32 + 1, n.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formats_it_opens() {
        for e in ["dwp", "DWB", "gig", "nki"] {
            assert!(handles(e));
            assert!(opens_as_program(e));
        }
        assert!(opens_as_program("sf2") && opens_as_program("SF3"));
        assert!(!handles("sf2"));
        assert!(!handles("wav") && !opens_as_program("wav"));
    }

    #[test]
    fn the_audio_inside_is_saved_by_content() {
        let dir = std::env::temp_dir().join(format!("lynx-sampler-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let wav = b"RIFF....WAVEfmt ".to_vec();
        let a = save_wav(&dir, &wav, "Kick:1");
        assert!(!a.is_empty());
        assert!(Path::new(&a).is_file());
        assert!(Path::new(&a).file_name().unwrap().to_string_lossy().starts_with("Kick_1-"));
        assert!(Path::new(&a).file_name().unwrap().to_string_lossy().ends_with(".wav"));
        // the same content and name: the same file; other content: another
        assert_eq!(save_wav(&dir, &wav, "Kick:1"), a);
        let b = save_wav(&dir, b"different", "Kick:1");
        assert_ne!(b, a);
        let _ = std::fs::remove_dir_all(&dir);
        // a legal name has none of the reserved characters
        assert_eq!(legal_file_name("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
    }

    #[test]
    fn finding_a_file_below_a_folder() {
        let dir = std::env::temp_dir().join(format!("lynx-find-below-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub/deeper")).unwrap();
        std::fs::write(dir.join("sub/deeper/Snare.WAV"), b"x").unwrap();
        let found = find_below(dir.to_str().unwrap(), "snare.wav", 20000);
        assert!(found.ends_with("Snare.WAV"));
        assert_eq!(find_below(dir.to_str().unwrap(), "Hat.wav", 20000), "");
        assert_eq!(find_below("", "Snare.WAV", 20000), "");
        // the search is bounded: with no room it stops at the first file
        assert_eq!(find_below(dir.to_str().unwrap(), "Other.wav", 0), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_report_text() {
        let mut r = Report { format: "DirectWave program".into(), name: "Piano".into(), zones: 3, ..Report::default() };
        assert_eq!(report_text("p.dwp", &r, true), None);
        r.skipped.push("sample left.wav".into());
        let text = report_text("p.dwp", &r, true).unwrap();
        assert!(text.contains("Imported as a DirectWave channel: Piano (3 zones)"));
        assert!(text.contains("\n- sample left.wav"));
        let failed = Report { error: "not a DirectWave program".into(), ..Report::default() };
        let text = report_text("p.dwp", &failed, false).unwrap();
        assert!(text.starts_with("Nothing was imported."));
        assert!(text.contains("not a DirectWave program"));
        // the instrument line only when there are several
        let mut multi = Report { name: "Grand".into(), instruments: 3, instrument: 1, zones: 1, ..Report::default() };
        multi.missing_samples = 1;
        assert!(report_text("g.gig", &multi, true).unwrap().contains("\nInstrument 2 / 3"));
        assert!(asks_which_instrument(&["a".into(), "b".into()]));
        assert!(!asks_which_instrument(&["a".into()]));
        assert_eq!(instrument_menu_items(&["a".into(), "b".into()]), vec![(1, "a".into()), (2, "b".into())]);
    }

    #[test]
    fn the_disk_access_reads_files() {
        let dir = std::env::temp_dir().join(format!("lynx-disk-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.bin");
        std::fs::write(&f, b"0123456789").unwrap();
        let path = f.to_str().unwrap();
        let a = disk_access(Path::new("source.dwp"));
        assert!((a.exists)(path));
        assert!(!(a.exists)("relative/path"));
        assert_eq!((a.size)(path), 10);
        assert_eq!((a.read)(path, 4), b"0123");
        assert_eq!((a.read_at)(path, 2, 3), b"234");
        assert!((a.read_at)(path, 8, 3).is_empty());
        assert_eq!(a.separator, std::path::MAIN_SEPARATOR);
        // the audio goes under imported-samples/<source>
        let saved = (a.save_wav)(b"RIFFdata", "name");
        assert!(saved.contains("imported-samples"));
        assert!(Path::new(&saved).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixture(rel: &str) -> &'static [u8] {
        // the decoders' own test fixtures, in the sibling codec crates
        match rel {
            "flac" => include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-codecs/tests/fixtures/flac_s16_l5.flac")),
            "mp3" => include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-codecs/tests/fixtures/cbr128_header.mp3")),
            "ogg" => include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-codecs-b/tests/data/tone.ogg")),
            "wv" => include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-codecs-c/tests/fixtures/stereo16.wv")),
            _ => &[],
        }
    }

    // A minimal AIFF: one 16-bit mono channel, big-endian samples, 44100 Hz.
    fn aiff(samples: &[i16]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"FORM");
        out.extend_from_slice(&(4u32 + 8 + 18 + 8 + 8 + samples.len() as u32 * 2).to_be_bytes());
        out.extend_from_slice(b"AIFF");
        out.extend_from_slice(b"COMM");
        out.extend_from_slice(&18u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes()); // channels
        out.extend_from_slice(&(samples.len() as u32).to_be_bytes()); // frames
        out.extend_from_slice(&16u16.to_be_bytes()); // bits
        out.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]); // 44100 Hz, 80-bit extended
        out.extend_from_slice(b"SSND");
        out.extend_from_slice(&(8u32 + samples.len() as u32 * 2).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // offset
        out.extend_from_slice(&0u32.to_be_bytes()); // block size
        for s in samples {
            out.extend_from_slice(&s.to_be_bytes());
        }
        out
    }

    #[test]
    fn decoding_audio_by_extension() {
        // WAV: what the audio editor writes reads back
        let mut doc = lynx_engine::audio_edit::Document::new();
        doc.audio = lynx_engine::audio_edit::silence(2, 48000.0, 10);
        doc.audio.channels[0][3] = 0.5;
        doc.audio.channels[1][4] = -0.25;
        let wav = lynx_engine::audio_edit::encode_wav(&doc, lynx_engine::audio_edit::WavFormat::Float32);
        let d = decode_audio(Path::new("take.wav"), &wav).unwrap();
        assert_eq!(d.sample_rate, 48000.0);
        assert_eq!(d.frames(), 10);
        assert_eq!((d.left[3], d.right[4]), (0.5, -0.25));
        // AIFF
        let d = decode_audio(Path::new("take.aiff"), &aiff(&[0, 16384, -16384])).unwrap();
        assert_eq!(d.sample_rate, 44100.0);
        assert_eq!(d.frames(), 3);
        assert!((d.left[1] - 0.5).abs() < 1e-3 && (d.left[2] + 0.5).abs() < 1e-3);
        // FLAC, MP3, Ogg, WavPack
        for (name, ext) in [("flac", "flac"), ("mp3", "mp3"), ("ogg", "ogg"), ("wv", "wv")] {
            let d = decode_audio(Path::new(&format!("x.{ext}")), fixture(name))
                .unwrap_or_else(|| panic!("{ext} decodes"));
            assert!(d.sample_rate > 0.0 && !d.left.is_empty(), "{ext}");
        }
        // not audio
        assert!(decode_audio(Path::new("x.txt"), b"hello").is_none());
        assert!(decode_audio(Path::new("x.wav"), b"not a wav").is_none());
    }
}
