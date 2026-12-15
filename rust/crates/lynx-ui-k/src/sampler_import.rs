//! The sampler importer itself (`src/core/SamplerImport.cpp`): .dwp / .dwb DirectWave programs and banks,
//! .gig GigaStudio instruments, .nki Kontakt instruments and .sf2 / .sf3 SoundFont presets, read as neutral
//! `Program`s and handed on as DirectWave channels (`ChannelDef`), the same entry an .flp's DirectWave
//! channel takes.
//!
//! The pure parsers (the DirectWave state reader/writer, the GigaStudio / Kontakt / SoundFont readers, the NCW
//! probe and the WAV probing/writing) are already ported in `lynx-core-g` (`samplerimport`, `gigfile`,
//! `kontaktfile`, `soundfont_program`, `directwave`); duplicating them here would drift from those. This module
//! is the UI crate's half of `SamplerImport`: it adapts this crate's host-side [`Access`](crate::sampler_import_ui::Access)
//! (the disk access JUCE provides in `SamplerImportUi.cpp`, plus the FL path `roots` the host fills in) to
//! `lynx-core-g`'s `Access` trait, converts the report to the one `sampler_import_ui::report_text` displays, and
//! mirrors the C++ `msimport` free functions so the Browser / drop / double-click glue has one call. The JUCE
//! menu and dialog stay with the host; protected (encrypted) Kontakt libraries are refused, never decrypted.

use lynx_core::song::channel::ChannelDef;
use lynx_core_g::samplerimport as core;

use crate::sampler_import_ui::{Access, Report};

/// The neutral program model the readers produce (re-exported so callers need not reach into `lynx-core-g`).
pub use core::{FlPathRoots, Group, Program, Zone};

/// The formats opened on a double click / a drop: a DirectWave channel.
pub fn handles(extension: &str) -> bool {
    crate::sampler_import_ui::handles(extension)
}

/// `handles` and the formats that open as a DirectWave program on request only (.sf2 / .sf3).
pub fn opens_as_program(extension: &str) -> bool {
    crate::sampler_import_ui::opens_as_program(extension)
}

/// `access` seen through `lynx-core-g`'s `Access` trait: every operation forwards to the host closures.
struct Bridge<'a>(&'a Access);

impl Bridge<'_> {
    /// On a POSIX host (`separator == '/'`) FL's backslashes in a saved path are folder separators.
    fn posix(&self, path: &str) -> String {
        if self.0.separator == '/' {
            path.replace('\\', "/")
        } else {
            path.to_string()
        }
    }
}

impl core::Access for Bridge<'_> {
    fn exists(&self, path: &str) -> bool {
        (self.0.exists)(&self.posix(path))
    }
    fn read(&self, path: &str, limit: usize) -> Vec<u8> {
        (self.0.read)(&self.posix(path), limit)
    }
    fn read_at(&self, path: &str, offset: u64, count: usize) -> Vec<u8> {
        (self.0.read_at)(&self.posix(path), offset, count)
    }
    fn size(&self, path: &str) -> u64 {
        (self.0.size)(&self.posix(path))
    }
    fn save_wav(&self, wav: &[u8], name: &str) -> String {
        (self.0.save_wav)(wav, name)
    }
    fn find_below(&self, folder: &str, file_name: &str) -> String {
        (self.0.find_below)(&self.posix(folder), file_name)
    }
    fn separator(&self) -> char {
        self.0.separator
    }
    fn roots(&self) -> FlPathRoots {
        self.0.roots.clone()
    }
}

fn to_core(r: &Report) -> core::Report {
    core::Report {
        format: r.format.clone(),
        name: r.name.clone(),
        instruments: r.instruments,
        instrument: r.instrument,
        zones: r.zones,
        missing_samples: r.missing_samples,
        skipped: r.skipped.clone(),
        error: r.error.clone(),
    }
}

fn from_core(r: &core::Report, dst: &mut Report) {
    dst.format = r.format.clone();
    dst.name = r.name.clone();
    dst.instruments = r.instruments;
    dst.instrument = r.instrument;
    dst.zones = r.zones;
    dst.missing_samples = r.missing_samples;
    dst.skipped = r.skipped.clone();
    dst.error = r.error.clone();
}

/// A DirectWave state (version 38) holding `program` as its only program: FL's record of a new zone for every
/// field the program does not set, the zones' paths as given.
pub fn build_state(program: &Program) -> Vec<u8> {
    core::build_state(program)
}

/// The state inside a DirectWave program / bank file ("DwPr" / "DwBk", versions 36…38), its short chunks
/// completed the way DirectWave reads them; `None` when it is not one.
pub fn state_of_file(file: &[u8]) -> Option<Vec<u8>> {
    core::state_of_file(file)
}

/// Where DirectWave looks for a zone's sample when its saved path does not exist: the path with FL's variables,
/// then "<program file without extension>/<file name>", then the program's folder, the saved path's own folder
/// inside it and below it, then DirectWave's library (%ILSharedData%\DirectWave). "" = not found.
pub fn find_zone_sample(saved_path: &str, program_file: &str, access: &Access) -> String {
    // Ported here rather than delegated: `lynx-core-g`'s copy resolves FL variables by substitution anywhere in
    // the path, while the C++ `resolveFlPath` (FlpImport.cpp) handles a leading variable only, joins the rest
    // across the separator, and turns FL's backslashes into '/' under a POSIX root. The laws below are the C++
    // ones `findZoneSample`/`resolveFlPath` state; the .dwp import path inside `lynx-core-g` reaches the same
    // files through `Bridge` (which normalises separators on a POSIX host).
    if saved_path.is_empty() {
        return String::new();
    }
    let exists = |p: &str| !p.is_empty() && (access.exists)(p);
    let mut saved = saved_path.to_string();
    if saved.len() >= 13 && saved[..13].eq_ignore_ascii_case("%userprofile%") && !access.roots.home.is_empty() {
        saved = format!("{}{}", access.roots.home, &saved[13..]);
    }
    let resolved = resolve_fl_path(&saved, &access.roots);
    if exists(&resolved) {
        return resolved;
    }
    if exists(saved_path) {
        return saved_path.to_string();
    }
    let name = file_name_of(saved_path);
    if name.is_empty() || program_file.is_empty() {
        return String::new();
    }
    // (FL's names were written for a case-insensitive file system: on POSIX ones the spelling on disk is looked up)
    let found = |p: &str| -> String {
        if exists(p) {
            return p.to_string();
        }
        if access.separator == '/' {
            let q = core::existing_path_ignoring_case(p);
            if q != p && exists(&q) {
                return q;
            }
        }
        String::new()
    };
    fn without_extension(path: &str) -> String {
        let file_start = path.rfind(['\\', '/']).map(|i| i + 1).unwrap_or(0);
        match path[file_start..].rfind('.') {
            Some(d) => path[..file_start + d].to_string(),
            None => path.to_string(),
        }
    }
    fn folder_of(path: &str) -> String {
        match path.rfind(['\\', '/']) {
            Some(i) => path[..i].to_string(),
            None => String::new(),
        }
    }
    fn join(folder: &str, name: &str, separator: char) -> String {
        if folder.is_empty() {
            return name.to_string();
        }
        match folder.chars().last() {
            Some('\\') | Some('/') => format!("{folder}{name}"),
            _ => format!("{folder}{separator}{name}"),
        }
    }
    // 2. DirectWave's own fallback: the folder named after the program file, next to it
    let p = found(&join(&without_extension(program_file), &name, access.separator));
    if !p.is_empty() {
        return p;
    }
    // 3. the program's folder, the saved path's own folder inside it, then below it
    let folder = folder_of(program_file);
    let p = found(&join(&folder, &name, access.separator));
    if !p.is_empty() {
        return p;
    }
    let saved_folder = file_name_of(&folder_of(saved_path));
    if !saved_folder.is_empty() {
        let p = found(&join(&join(&folder, &saved_folder, access.separator), &name, access.separator));
        if !p.is_empty() {
            return p;
        }
    }
    let p = (access.find_below)(&folder, &name);
    if exists(&p) {
        return p;
    }
    // 4. DirectWave's content library, searched for the name
    if !access.roots.shared_data.is_empty() {
        let dir = join(&access.roots.shared_data, "DirectWave", access.separator);
        let dir = dir.trim_end_matches(['\\', '/']);
        let p = (access.find_below)(dir, &name);
        if exists(&p) {
            return p;
        }
    }
    String::new()
}

/// `resolveFlPath` (core/FlpImport.cpp): a leading FL path variable replaced by its root (an empty root resolves
/// to nothing), the remainder joined across the separator between root and rest; under a POSIX root FL's
/// backslashes become '/' and the spelling on disk is looked up. Anywhere else (or no variable) unchanged.
pub fn resolve_fl_path(fl_path: &str, roots: &FlPathRoots) -> String {
    let variables: [(&str, &str); 5] = [
        ("%FLStudioFactoryData%", &roots.factory_data),
        ("%FLStudioUserData%", &roots.user_data),
        ("%FLStudioData%", &roots.data),
        ("%FLStudioDownloadsData%", &roots.downloads_data),
        ("%ILSharedData%", &roots.shared_data),
    ];
    for (variable, root) in variables {
        if let Some(rest) = fl_path.strip_prefix(variable) {
            if root.is_empty() {
                return String::new();
            }
            let is_sep = |c: char| c == '\\' || c == '/';
            let mut rest = rest.to_string();
            match (rest.chars().next(), root.chars().last()) {
                (Some(c), Some(last)) if !is_sep(c) && !is_sep(last) => rest.insert(0, '\\'),
                (Some(c), Some(last)) if is_sep(c) && is_sep(last) => {
                    rest.remove(0);
                }
                _ => {}
            }
            let mut path = format!("{root}{rest}");
            if root.starts_with('/') {
                path = path.replace('\\', "/");
                path = core::existing_path_ignoring_case(&path);
            }
            return path;
        }
    }
    // %USERPROFILE% is not an FL variable here; `find_zone_sample` replaces it from the home root first.
    fl_path.to_string()
}

/// The instruments of a file with several (.gig / .sf2); one entry for the other formats; empty = unreadable.
pub fn instrument_names(path: &str, access: &Access) -> Vec<String> {
    core::instrument_names(path, &Bridge(access))
}

/// The program of a .gig / .sf2 / .sf3 / .nki file (instrument / preset `instrument`), its audio not stored yet.
pub fn read_program(path: &str, access: &Access, report: &mut Report, instrument: i32) -> Option<Program> {
    let mut core_report = to_core(report);
    let out = core::read_program(path, &Bridge(access), &mut core_report, instrument);
    from_core(&core_report, report);
    out
}

/// The zones' audio stored through `access.save_wav`, the zones without audio dropped; false (+ `report.error`)
/// when none is left.
pub fn store_samples(program: &mut Program, access: &Access, report: &mut Report) -> bool {
    let mut core_report = to_core(report);
    let ok = core::store_samples(program, &Bridge(access), &mut core_report);
    from_core(&core_report, report);
    ok
}

/// A program as a one-program DirectWave state (`store_samples`, then `build_state`): the DirectWave editor's
/// "Open program".
pub fn program_state(program: Program, access: &Access, report: &mut Report) -> Option<Vec<u8>> {
    let mut core_report = to_core(report);
    let out = core::program_state(program, &Bridge(access), &mut core_report);
    from_core(&core_report, report);
    out
}

/// A neutral program as a channel: the zones' audio stored through `access.save_wav`, then the DirectWave import.
pub fn import_program(program: Program, access: &Access, report: &mut Report) -> Option<ChannelDef> {
    let mut core_report = to_core(report);
    let out = core::import_program(program, &Bridge(access), &mut core_report);
    from_core(&core_report, report);
    out
}

/// Opens `path` as a DirectWave channel (instrument `instrument` of a .gig / preset of a .sf2); `None` +
/// `report.error` when it can't.
pub fn import_file(path: &str, access: &Access, report: &mut Report, instrument: i32) -> Option<ChannelDef> {
    let mut core_report = to_core(report);
    let out = core::import_file(path, &Bridge(access), &mut core_report, instrument);
    from_core(&core_report, report);
    out
}

/// A 16- / 24-bit PCM or 32-bit float WAV of interleaved frames (`bits` 8, 16, 24, 32 = PCM, -32 = float), with
/// the loop / unity-note `smpl` chunk when asked. Empty for out-of-range format parameters.
pub fn wav_file(
    data: &[u8],
    channels: i32,
    bits: i32,
    rate: f64,
    loop_start: i64,
    loop_end: i64,
    root: i32,
) -> Vec<u8> {
    core::wav_file(data, channels, bits, rate, loop_start, loop_end, root)
}

/// The extension of a path's file name, lower case, without the dot.
pub fn extension_of(path: &str) -> String {
    core::extension_of(path)
}

/// The file name of a path (after the last '\' or '/').
pub fn file_name_of(path: &str) -> String {
    core::file_name_of(path)
}

/// How a Kontakt file is recognised (which era / wrapper), without decoding it.
pub fn kontakt_kind(bytes: &[u8]) -> lynx_core_g::kontaktfile::Kind {
    lynx_core_g::kontaktfile::detect(bytes)
}

/// Whether a Kontakt file belongs to a protected (encrypted) library: recognised and refused, never decrypted.
pub fn kontakt_protected(bytes: &[u8]) -> bool {
    lynx_core_g::kontaktfile::protected_container(bytes)
}

/// GigaStudio's time code: seconds = 1.000000008813822^code.
pub fn gig_time_of(code: i32) -> f64 {
    lynx_core_g::gigfile::time_of(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use lynx_core::song::channel::InstrumentKind;

    // An in-memory disk, the C++ tests' `Disk` (tests/Formats190iiTests.inc).
    #[derive(Default)]
    struct Disk {
        files: RefCell<HashMap<String, Vec<u8>>>,
        saved: RefCell<i32>,
    }

    fn access(disk: &Rc<Disk>) -> Access {
        let d = disk.clone();
        let read_disk = disk.clone();
        let at_disk = disk.clone();
        let size_disk = disk.clone();
        let save_disk = disk.clone();
        Access {
            exists: Box::new(move |p| d.files.borrow().contains_key(p)),
            read: Box::new(move |p, limit| {
                read_disk
                    .files
                    .borrow()
                    .get(p)
                    .map(|v| v[..v.len().min(limit)].to_vec())
                    .unwrap_or_default()
            }),
            read_at: Box::new(move |p, at, n| {
                let files = at_disk.files.borrow();
                match files.get(p) {
                    Some(v) if (at as usize).checked_add(n).is_some_and(|end| end <= v.len()) => {
                        v[at as usize..at as usize + n].to_vec()
                    }
                    _ => Vec::new(),
                }
            }),
            size: Box::new(move |p| size_disk.files.borrow().get(p).map_or(0, |v| v.len() as u64)),
            save_wav: Box::new(move |wav, name| {
                let mut saved = save_disk.saved.borrow_mut();
                *saved += 1;
                let p = format!("/cache/{name}-{}.wav", *saved);
                save_disk.files.borrow_mut().insert(p.clone(), wav.to_vec());
                p
            }),
            find_below: {
                let d = disk.clone();
                Box::new(move |folder, name| {
                    let candidate = format!("{folder}/deep/{name}");
                    if d.files.borrow().contains_key(&candidate) {
                        candidate
                    } else {
                        String::new()
                    }
                })
            },
            separator: '/',
            roots: FlPathRoots {
                data: "/fl/Data".into(),
                shared_data: "/docs/Image-Line/".into(),
                ..Default::default()
            },
        }
    }

    fn put(disk: &Rc<Disk>, path: &str, bytes: Vec<u8>) {
        disk.files.borrow_mut().insert(path.to_string(), bytes);
    }

    // DirectWave chunk: u32 id, u64 size, body.
    fn dw_chunk(id: u32, body: &[u8]) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(&id.to_le_bytes());
        o.extend_from_slice(&(body.len() as u64).to_le_bytes());
        o.extend_from_slice(body);
        o
    }

    /// A version-36 program file: one zone, a 36-byte sample format record (the C++ `legacyDwp`).
    fn legacy_dwp(sample_path: &str, root: u8, lo: u8, hi: u8, loop_mode: u32, loop_a: u32, loop_b: u32) -> Vec<u8> {
        let mut header = vec![root, lo, hi, 0, 127, 0, 0, 204, 0];
        header.extend_from_slice(&1.0f32.to_le_bytes());
        header.extend_from_slice(&0.5f32.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&512u32.to_le_bytes());
        let mut format = Vec::new();
        format.extend_from_slice(&1000u64.to_le_bytes());
        format.extend_from_slice(&1u32.to_le_bytes());
        format.extend_from_slice(&16u32.to_le_bytes());
        format.extend_from_slice(&44100.0f32.to_le_bytes());
        format.extend_from_slice(&loop_mode.to_le_bytes());
        format.extend_from_slice(&loop_a.to_le_bytes());
        format.extend_from_slice(&loop_b.to_le_bytes());
        format.extend_from_slice(&0u32.to_le_bytes());
        let mut zone = Vec::new();
        zone.extend_from_slice(&dw_chunk(0x1F4, &header));
        zone.extend_from_slice(&dw_chunk(0x1F5, b"z"));
        zone.extend_from_slice(&dw_chunk(0x1F6, sample_path.as_bytes()));
        zone.extend_from_slice(&dw_chunk(0x1F7, &format));
        zone.extend_from_slice(&dw_chunk(4, &[]));
        let mut p64 = Vec::new();
        p64.extend_from_slice(&0u32.to_le_bytes());
        p64.push(0);
        p64.push(0);
        p64.extend_from_slice(&1.0f32.to_le_bytes());
        p64.extend_from_slice(&0.0f32.to_le_bytes());
        p64.extend_from_slice(&[0u8; 20]);
        let mut prog = Vec::new();
        prog.extend_from_slice(&dw_chunk(0x64, &p64));
        prog.extend_from_slice(&dw_chunk(0x66, b"Piano"));
        prog.extend_from_slice(&dw_chunk(3, &zone));
        prog.extend_from_slice(&dw_chunk(2, &[]));
        let mut f = b"DwPr".to_vec();
        f.extend_from_slice(&36u32.to_le_bytes());
        f.extend_from_slice(&dw_chunk(6, &[0u8; 16]));
        f.extend_from_slice(&dw_chunk(1, &prog));
        f
    }

    fn tiny_wav(frames: usize) -> Vec<u8> {
        let pcm: Vec<u8> = (0..frames).flat_map(|i| (((i * 37) % 2000) as i32 - 1000).to_le_bytes()).collect();
        wav_file(&pcm, 1, 16, 44100.0, -1, -1, -1)
    }

    #[test]
    fn the_state_builder_round_trips() {
        // tests/Formats190iiTests.inc formats190ii_state_round_trips
        let mut a = Zone::default();
        a.path = "/s/a.wav".into();
        a.root = 48;
        a.low_key = 36;
        a.high_key = 59;
        a.high_vel = 63;
        a.fine = 130;
        a.gain_db = -6.0;
        a.pan = -0.5;
        a.loop_mode = 2;
        a.loop_start = 100;
        a.loop_end = 900;
        a.frames = 1000;
        a.exclusive_group = 3;
        a.alt_group = 7;
        a.attack = 0.5;
        a.decay = 1.0;
        a.sustain = 0.25;
        a.release = 2.0;
        a.key_track = 0;
        let mut b = Zone::default();
        b.path = "/s/b.wav".into();
        b.root = 60;
        b.low_key = 60;
        b.high_key = 200;
        b.low_vel = 90;
        b.high_vel = 10;
        b.gain_db = 6.0;
        let prog = Program {
            name: "Round trip".into(),
            zones: vec![a, b],
            groups: vec![Group { index: 7, mode: 1 }],
        };
        let state = build_state(&prog);
        let st = lynx_core_g::directwave::parse_state(&state).unwrap();
        let played = lynx_core_g::directwave::played_program(&st).unwrap();
        assert_eq!((played.name.as_str(), played.zones.len()), ("Round trip", 2));
        let z = &played.zones[0];
        assert_eq!((z.root, z.low_key, z.high_key, z.low_vel, z.high_vel), (48, 36, 59, 0, 63));
        assert_eq!((z.coarse, z.fine, z.key_track), (1, 30, 0)); // 130 cents = 1 semitone + 30
        assert!((z.gain - 0.501187).abs() < 1e-4 && (z.pan - 0.25).abs() < 1e-6);
        assert_eq!((z.loop_mode, z.loop_a, z.loop_b, z.frames, z.bits), (2, 100, 900, 1000, 16));
        assert_eq!((z.exclusive_group, z.alt_group), (3, 7));
        assert_eq!(played.groups[7].mode, 1);
        assert_eq!(played.groups[1].mode, 0);
        assert_eq!(z.path, "/s/a.wav");
        let seconds = |v: f32| 10.0 * (v as f64).powi(4) + 0.001;
        assert!((seconds(z.amp[0]) - 0.5).abs() < 1e-4);
        assert!((seconds(z.amp[1]) - 1.0).abs() < 1e-4);
        assert!((seconds(z.amp[3]) - 2.0).abs() < 1e-4);
        assert!((z.amp[2] * z.amp[2] - 0.25).abs() < 1e-5);
        assert_eq!((z.mods[0].src, z.mods[0].dst), (2, 2));
        assert_eq!(z.mods[0].amount, 1.0);
        assert_eq!(z.filter[0].typ, 0);
        let y = &played.zones[1];
        assert_eq!((y.high_key, y.low_vel, y.high_vel), (127, 90, 90)); // clamped: no inverted ranges
        assert_eq!(y.gain, 1.0); // gain stops at 0 dB
        assert!((y.amp[1] - 0.5).abs() < 1e-6 && y.amp[2] == 1.0 && (y.amp[3] - 0.25).abs() < 1e-6);
        // re-wrapping the state as a .dwp body parses again; junk does not
        let mut file = b"DwPr".to_vec();
        file.extend_from_slice(&38u32.to_le_bytes());
        file.extend_from_slice(&state[4..]);
        assert!(state_of_file(&file).is_some());
        assert!(state_of_file(b"junk").is_none());
    }

    #[test]
    fn dwp_v36_record_is_completed() {
        // tests/Formats190iiTests.inc formats190ii_dwp_v36_format_record_completed
        let file = legacy_dwp("%FLStudioData%\\Patches\\Packs\\Piano\\Piano 2\\a.wav", 45, 44, 46, 2, 300, 800);
        let state = state_of_file(&file).unwrap();
        let st = lynx_core_g::directwave::parse_state(&state).unwrap();
        let played = lynx_core_g::directwave::played_program(&st).unwrap();
        let z = &played.zones[0];
        // the 36-byte record reads partly: bit depth 32, but the loop survives
        assert_eq!((z.loop_mode, z.loop_a, z.loop_b, z.frames, z.bits, z.root), (2, 300, 800, 1000, 32, 45));
        let mut bank = file.clone();
        bank[..4].copy_from_slice(b"DwBk");
        assert!(state_of_file(&bank).is_some());
        let mut bad = file.clone();
        bad[4] = 39; // unknown version
        assert!(state_of_file(&bad).is_none());
        // a chunk claiming more than the file holds is refused; truncated tails never panic
        for n in 0..file.len() {
            let _ = state_of_file(&file[..n]);
        }
    }

    #[test]
    fn zone_samples_are_found_like_directwave() {
        // tests/Formats190iiTests.inc formats190ii_dwp_samples_found_like_directwave
        let disk = Rc::new(Disk::default());
        let a = access(&disk);
        let dwp = "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/Piano 2.dwp";
        put(&disk, "/fl/Data/Patches/x.wav", vec![]);
        assert_eq!(find_zone_sample("%FLStudioData%\\Patches\\x.wav", dwp, &a), "/fl/Data/Patches/x.wav");
        put(&disk, "/docs/Image-Line/DirectWave/n.wav", vec![]);
        assert_eq!(
            find_zone_sample("%ILSharedData%\\DirectWave\\n.wav", dwp, &a),
            "/docs/Image-Line/DirectWave/n.wav"
        );
        // the folder named after the program file (DirectWave's own fallback)
        put(&disk, "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/Piano 2/Gz_A0ogg.wav", vec![]);
        assert_eq!(
            find_zone_sample("%FLStudioData%\\Patches\\Packs\\Piano\\Piano 2\\Gz_A0ogg.wav", dwp, &a),
            "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/Piano 2/Gz_A0ogg.wav"
        );
        // next to the program, then below it
        put(&disk, "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/kick.wav", vec![]);
        assert_eq!(
            find_zone_sample("D:\\old\\kick.wav", dwp, &a),
            "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/kick.wav"
        );
        put(&disk, "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/deep/snare.wav", vec![]);
        assert_eq!(
            find_zone_sample("D:\\old\\snare.wav", dwp, &a),
            "/fl/Data/Patches/Packs/Legacy/Instruments/Piano/deep/snare.wav"
        );
        assert_eq!(find_zone_sample("D:\\old\\none.wav", dwp, &a), "");
        assert_eq!(find_zone_sample("", dwp, &a), "");
        assert_eq!(find_zone_sample("D:\\old\\none.wav", "", &a), "");
    }

    #[test]
    fn dwp_imports_as_a_directwave_channel() {
        // tests/Formats190iiTests.inc formats190ii_dwp_imports_as_directwave_channel
        let disk = Rc::new(Disk::default());
        let dwp = "/packs/Piano 2.dwp";
        put(
            &disk,
            dwp,
            legacy_dwp("%FLStudioData%\\Patches\\Packs\\Piano\\Piano 2\\a.wav", 45, 44, 46, 2, 300, 800),
        );
        put(&disk, "/packs/Piano 2/a.wav", tiny_wav(1000));
        let a = access(&disk);
        let mut r = Report::default();
        let c = import_file(dwp, &a, &mut r, 0).unwrap();
        assert!(r.error.is_empty());
        assert_eq!(c.instrument, InstrumentKind::Directwave);
        assert_eq!(c.zones.len(), 1);
        assert_eq!(c.zones[0].path, "/packs/Piano 2/a.wav");
        assert_eq!((c.name.as_str(), r.zones, r.missing_samples), ("Piano", 1, 0));
        assert!(r.skipped.is_empty());
        assert_eq!(r.format, "DirectWave program");
        // a missing sample is reported; all missing: no channel
        disk.files.borrow_mut().remove("/packs/Piano 2/a.wav");
        let mut r2 = Report::default();
        assert!(import_file(dwp, &a, &mut r2, 0).is_none() && !r2.error.is_empty());
        // a bank reports its own format; unreadable files say so
        let mut bank = legacy_dwp("x.wav", 60, 0, 127, 2, 1, 2);
        bank[..4].copy_from_slice(b"DwBk");
        put(&disk, "/b.dwb", bank);
        let mut r3 = Report::default();
        assert!(import_file("/b.dwb", &a, &mut r3, 0).is_none());
        assert_eq!(r3.format, "DirectWave bank");
        let mut r4 = Report::default();
        assert!(import_file("/gone.dwp", &a, &mut r4, 0).is_none());
        assert_eq!(r4.error, "The file could not be read.");
    }

    #[test]
    fn wav_file_laws() {
        // the C++ wavFile edges, as in tests/Formats190sxTests.inc's probing uses
        let w = wav_file(&[], 1, 16, 44100.0, -1, -1, -1);
        assert_eq!(w.len(), 44);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 0);
        for (ch, bits, rate) in [(0, 16, 44100.0), (9, 16, 44100.0), (1, 0, 44100.0), (1, 40, 44100.0), (1, 16, 999.0), (1, 16, 768_001.0)] {
            assert!(wav_file(&[0; 8], ch, bits, rate, -1, -1, -1).is_empty(), "{ch} {bits} {rate}");
        }
        // 8-bit odd payload: padded even, data size keeps the odd length
        let w = wav_file(&[1, 2, 3], 1, 8, 44100.0, -1, -1, -1);
        assert_eq!(w.len(), 44 + 3 + 1);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 3);
        assert_eq!(w[47], 0);
        // the smpl chunk: root only, then a loop (end inclusive)
        let w = wav_file(&[0; 2], 1, 16, 44100.0, -1, -1, 200);
        assert_eq!(&w[36..40], b"smpl");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 36);
        assert_eq!(u32::from_le_bytes(w[56..60].try_into().unwrap()), 127);
        let w = wav_file(&[0; 2], 1, 16, 44100.0, 10, 50, 60);
        assert_eq!(u32::from_le_bytes(w[88..92].try_into().unwrap()), 10);
        assert_eq!(u32::from_le_bytes(w[92..96].try_into().unwrap()), 49);
        // float tag
        let w = wav_file(&[0; 4], 1, -32, 48000.0, -1, -1, -1);
        assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 3);
    }

    #[test]
    fn store_samples_probes_and_stores() {
        let disk = Rc::new(Disk::default());
        // a zone naming a WAV on disk gets its format probed (frames/channels/bits/rate)
        put(&disk, "/s/x.wav", wav_file(&[0; 20], 2, 16, 48000.0, -1, -1, -1));
        let a = access(&disk);
        let mut prog = Program {
            name: "P".into(),
            zones: vec![Zone { path: "/s/x.wav".into(), ..Default::default() }],
            groups: vec![],
        };
        let mut rep = Report::default();
        assert!(store_samples(&mut prog, &a, &mut rep));
        assert_eq!((prog.zones[0].frames, prog.zones[0].channels, prog.zones[0].bits), (5, 2, 16));
        assert_eq!(prog.zones[0].rate, 48000.0);
        assert_eq!(rep.name, "P");
        // embedded audio is stored through save_wav and cleared; a failed save names the skip
        let mut prog = Program {
            name: "P".into(),
            zones: vec![Zone { wav: wav_file(&[0u8; 200], 1, 16, 44100.0, -1, -1, -1), frames: 100, ..Default::default() }],
            groups: vec![],
        };
        let mut rep = Report::default();
        assert!(store_samples(&mut prog, &a, &mut rep));
        assert!(prog.zones[0].path.starts_with("/cache/"));
        assert!(prog.zones[0].wav.is_empty());
        assert_eq!(*disk.saved.borrow(), 1);
        // nothing playable left: error set, false
        let mut empty = Program::default();
        let mut rep = Report::default();
        assert!(!store_samples(&mut empty, &a, &mut rep));
        assert_eq!(rep.error, "The instrument has no zone LYNX SHARE can play.");
        // program_state stores then builds; import_program round-trips back to a channel
        let mut z = Zone::default();
        z.path = "/s/x.wav".into();
        z.frames = 5;
        let prog = Program { name: "P".into(), zones: vec![z.clone()], groups: vec![] };
        let mut rep = Report::default();
        let state = program_state(prog.clone(), &a, &mut rep).unwrap();
        assert_eq!(rep.zones, 1);
        let st = lynx_core_g::directwave::parse_state(&state).unwrap();
        assert_eq!(lynx_core_g::directwave::played_program(&st).unwrap().zones.len(), 1);
        let mut rep = Report::default();
        let c = import_program(prog, &a, &mut rep).unwrap();
        assert_eq!((c.name.as_str(), c.zones.len(), c.zones[0].path.as_str()), ("P", 1, "/s/x.wav"));
    }

    #[test]
    fn gig_dispatch_names_and_import() {
        // tests/Formats190iiTests.inc (testGig): names listed, the chosen instrument imported, bad choices refused
        let disk = Rc::new(Disk::default());
        put(&disk, "/lib/keys.gig", gig_file());
        let a = access(&disk);
        assert_eq!(instrument_names("/lib/keys.gig", &a), vec!["Grand".to_string()]);
        let mut r = Report::default();
        let prog = read_program("/lib/keys.gig", &a, &mut r, 0).unwrap();
        assert_eq!(r.format, "GigaStudio");
        assert_eq!(prog.name, "Grand");
        assert_eq!(prog.zones.len(), 1);
        let z = &prog.zones[0];
        assert_eq!((z.root, z.fine, z.frames, z.loop_mode, z.loop_start, z.loop_end), (60, 5, 100, 2, 10, 60));
        assert!((z.sustain - 0.8).abs() < 1e-9);
        let mut r = Report::default();
        let c = import_file("/lib/keys.gig", &a, &mut r, 0).unwrap();
        assert_eq!(c.instrument, InstrumentKind::Directwave);
        assert_eq!((r.instruments, r.name.as_str(), r.zones), (1, "Grand", 1));
        assert!((*disk.saved.borrow()) >= 1); // the pool wave was written out as a WAV
        let mut r2 = Report::default();
        assert!(import_file("/lib/keys.gig", &a, &mut r2, 1).is_none() && !r2.error.is_empty());
        let mut r3 = Report::default();
        assert!(import_file("/lib/keys.gig", &a, &mut r3, 5).is_none());
        // GigaStudio time codes (formats190ii_gig_time_codes)
        assert!((gig_time_of(0) - 1.0).abs() < 1e-12);
        assert!((gig_time_of(-26_247_1091) - 0.0989).abs() < 1e-3);
        // malformed .gig never panics and refuses cleanly
        put(&disk, "/bad.gig", b"not a gig at all".to_vec());
        let mut r4 = Report::default();
        assert!(import_file("/bad.gig", &a, &mut r4, 0).is_none() && !r4.error.is_empty());
        assert!(instrument_names("/bad.gig", &a).is_empty());
    }

    #[test]
    fn sf2_dispatch_names_presets_and_imports() {
        // tests/Formats190sxTests.inc: preset names are "bank:program name", each preset imports on its own
        use lynx_core_g::soundfont_program::{make_test_font, TestPreset};
        let disk = Rc::new(Disk::default());
        let font = make_test_font(
            &[
                TestPreset { name: "Lab Keys".into(), bank: 0, program: 0, ..Default::default() },
                TestPreset { name: "Upper".into(), bank: 1, program: 5, ..Default::default() },
            ],
            1,
            44100,
        );
        put(&disk, "/sf/Lab.sf2", font);
        let a = access(&disk);
        assert_eq!(instrument_names("/sf/Lab.sf2", &a), vec!["000:000 Lab Keys".to_string(), "001:005 Upper".to_string()]);
        assert!(opens_as_program("SF2") && !handles("sf2"));
        let mut r = Report::default();
        let c = import_file("/sf/Lab.sf2", &a, &mut r, 0).unwrap();
        assert_eq!(c.instrument, InstrumentKind::Directwave);
        assert_eq!(r.instruments, 2);
        assert!(!c.zones.is_empty());
        let mut r2 = Report::default();
        let c2 = import_file("/sf/Lab.sf2", &a, &mut r2, 1).unwrap();
        assert_eq!(r2.instrument, 1);
        assert!(!c2.zones.is_empty());
        // an out-of-range preset index clamps to the last preset (SoundFontProgram.cpp's std::clamp)
        let mut r3 = Report::default();
        let clamped = import_file("/sf/Lab.sf2", &a, &mut r3, 5).unwrap();
        assert_eq!(r3.instrument, 1);
        assert!(!clamped.zones.is_empty());
        // read_program + program_state: the DirectWave editor's "Open program" path
        let mut r4 = Report::default();
        let prog = read_program("/sf/Lab.sf2", &a, &mut r4, 0).unwrap();
        let state = program_state(prog, &a, &mut r4).unwrap();
        let st = lynx_core_g::directwave::parse_state(&state).unwrap();
        assert!(!lynx_core_g::directwave::played_program(&st).unwrap().zones.is_empty());
        // a bad font refuses cleanly
        put(&disk, "/sf/bad.sf2", b"RIFF....WAVEjunk".to_vec());
        let mut r5 = Report::default();
        assert!(import_file("/sf/bad.sf2", &a, &mut r5, 0).is_none() && !r5.error.is_empty());
        assert!(instrument_names("/sf/bad.sf2", &a).is_empty());
    }

    #[test]
    fn kontakt_detection_and_protected_refusal() {
        // tests/Formats190iiTests.inc formats190ii_kontakt_detected_never_decrypted
        use lynx_core_g::kontaktfile::Kind;
        let mut k1 = Vec::new();
        k1.extend_from_slice(&0x5EE5_6EB3u32.to_le_bytes());
        k1.extend_from_slice(&[0u8; 40]);
        assert_eq!(kontakt_kind(&k1), Kind::Kontakt1);
        let mut k2 = Vec::new();
        k2.extend_from_slice(&0x1290_A87Fu32.to_le_bytes());
        k2.extend_from_slice(&0x1000u32.to_le_bytes());
        k2.extend_from_slice(&0x100u16.to_le_bytes());
        k2.extend_from_slice(&[0u8; 40]);
        assert_eq!(kontakt_kind(&k2), Kind::Kontakt2);
        // an NI container whose item holds an Encryption Item (type 116) is protected; type 109 is open
        let locked = container(116);
        let open = container(109);
        assert_eq!(kontakt_kind(&locked), Kind::Container);
        assert!(kontakt_protected(&locked));
        assert!(!kontakt_protected(&open));
        let disk = Rc::new(Disk::default());
        put(&disk, "/k/lib.nki", locked);
        let a = access(&disk);
        let mut r = Report::default();
        assert!(import_file("/k/lib.nki", &a, &mut r, 0).is_none());
        assert!(r.error.contains("protected"), "{}", r.error);
        assert_eq!(r.format, "Kontakt");
        assert!(handles("NKI") && handles("gig") && handles("dwp") && !handles("wav"));
        // an unrecognized .nki is refused with the reader's error, never a panic
        put(&disk, "/k/junk.nki", b"junkjunkjunkjunk".to_vec());
        let mut r2 = Report::default();
        assert!(import_file("/k/junk.nki", &a, &mut r2, 0).is_none() && !r2.error.is_empty());
        // other extensions are not sampler instruments at all
        let mut r3 = Report::default();
        assert!(read_program("/x.wav", &a, &mut r3, 0).is_none());
        assert!(r3.error.contains("not a sampler instrument"), "{}", r3.error);
    }

    #[test]
    fn path_helpers_and_malformed_inputs() {
        assert_eq!(extension_of("A/B.WAV"), "wav");
        assert_eq!(extension_of("a.b/c"), "");
        assert_eq!(extension_of(".hidden"), "hidden");
        assert_eq!(file_name_of("a/b\\c.wav"), "c.wav");
        assert_eq!(file_name_of("c.wav"), "c.wav");
        assert_eq!(instrument_names("noext", &access(&Rc::new(Disk::default()))), vec!["noext".to_string()]);
        // mutated .dwp / .gig bytes never panic (formats190ii_malformed_files_do_not_crash, sampled)
        let disk = Rc::new(Disk::default());
        let gig = gig_file();
        let dwp = legacy_dwp("x.wav", 60, 0, 127, 2, 1, 2);
        let mut seed: u32 = 190;
        let mut lcg = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        for _ in 0..200 {
            let mut mutate = |v: &[u8]| {
                let mut v = v.to_vec();
                if lcg() % 3 == 0 && !v.is_empty() {
                    v.truncate((lcg() as usize) % v.len());
                } else if !v.is_empty() {
                    for _ in 0..1 + (lcg() % 8) {
                        let at = (lcg() as usize) % v.len();
                        v[at] = lcg() as u8;
                    }
                }
                v
            };
            put(&disk, "/f.gig", mutate(&gig));
            put(&disk, "/f.dwp", mutate(&dwp));
            let a = access(&disk);
            let mut r1 = Report::default();
            let _ = import_file("/f.gig", &a, &mut r1, 0);
            let _ = instrument_names("/f.gig", &a);
            let mut r2 = Report::default();
            let _ = import_file("/f.dwp", &a, &mut r2, 0);
            for p in disk.files.borrow().keys().filter(|p| p.starts_with("/cache/")).cloned().collect::<Vec<_>>() {
                assert!(disk.files.borrow()[&p].len() < 64 * 1024);
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ fixtures

    /// An NI container item holding a chunk of the given type (the C++ test's `container`).
    fn container(item_type: u32) -> Vec<u8> {
        fn put_u32(out: &mut Vec<u8>, v: u32) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn put_u64(out: &mut Vec<u8>, v: u64) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // terminator after the item
        let mut term = Vec::new();
        put_u64(&mut term, 20);
        term.extend_from_slice(b"hsin");
        put_u32(&mut term, 1);
        put_u32(&mut term, 1);
        let mut chunk = Vec::new();
        put_u64(&mut chunk, 20 + term.len() as u64);
        chunk.extend_from_slice(b"hsin");
        put_u32(&mut chunk, item_type);
        put_u32(&mut chunk, 1);
        chunk.extend_from_slice(&term);
        let mut body = Vec::new();
        put_u32(&mut body, 1);
        body.extend_from_slice(b"hsin");
        put_u32(&mut body, 1);
        put_u32(&mut body, 0);
        body.extend_from_slice(&[0u8; 16]);
        body.extend_from_slice(&chunk);
        put_u32(&mut body, 1);
        put_u32(&mut body, 0); // version, no children
        let mut item = Vec::new();
        put_u64(&mut item, 8 + body.len() as u64);
        item.extend_from_slice(&body);
        item
    }

    fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(id);
        o.extend_from_slice(&(body.len() as u32).to_le_bytes());
        o.extend_from_slice(body);
        if body.len() & 1 == 1 {
            o.push(0);
        }
        o
    }

    fn riff_list(id: &[u8; 4], typ: &[u8; 4], kids: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(typ);
        for k in kids {
            body.extend_from_slice(k);
        }
        riff_chunk(id, &body)
    }

    fn gig_wsmp(unity: u16, fine: i16, gain: i32, loop_start: i32, loop_len: u32) -> Vec<u8> {
        let mut o = Vec::new();
        let header: u32 = if loop_start >= 0 { 36 } else { 20 };
        o.extend_from_slice(&header.to_le_bytes());
        o.extend_from_slice(&unity.to_le_bytes());
        o.extend_from_slice(&fine.to_le_bytes());
        o.extend_from_slice(&gain.to_le_bytes());
        o.extend_from_slice(&0u32.to_le_bytes());
        o.extend_from_slice(&if loop_start >= 0 { 1u32 } else { 0 }.to_le_bytes());
        if loop_start >= 0 {
            o.extend_from_slice(&16u32.to_le_bytes());
            o.extend_from_slice(&0u32.to_le_bytes());
            while o.len() < header as usize + 8 {
                o.push(0);
            }
            o.extend_from_slice(&loop_start.to_le_bytes());
            o.extend_from_slice(&loop_len.to_le_bytes());
        }
        riff_chunk(b"wsmp", &o)
    }

    fn gig_ewa(sustain: u16) -> Vec<u8> {
        let mut b = vec![0u8; 148];
        let put32 = |b: &mut Vec<u8>, at: usize, v: i32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put32(&mut b, 0, 148);
        b[38] = sustain as u8;
        b[39] = (sustain >> 8) as u8;
        put32(&mut b, 80, 0x7FFF_FFFF);
        b[109] = 63;
        riff_chunk(b"3ewa", &b)
    }

    /// One wave (100 mono frames), one region, one instrument "Grand" — the synthetic .gig of
    /// tests/Formats190iiTests.inc reduced to its first region, as in `lynx-core-g`'s gigfile tests.
    fn gig_file() -> Vec<u8> {
        let pcm: Vec<u8> = (0..100i16).flat_map(|i| (i * 37 % 2000 - 1000).to_le_bytes()).collect();
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&88200u32.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        let wave = riff_list(b"LIST", b"wave", &[riff_chunk(b"fmt ", &fmt), riff_chunk(b"data", &pcm)]);
        let wvpl = riff_list(b"LIST", b"wvpl", &[wave]);
        let dr = riff_list(b"LIST", b"3ewl", &[gig_wsmp(60, 5, 0, 10, 50), gig_ewa(800)]);
        let prg = riff_list(b"LIST", b"3prg", &[dr]);
        let mut lnk = Vec::new();
        lnk.extend_from_slice(&1u32.to_le_bytes());
        lnk.extend_from_slice(&[0u8; 40]); // (the gig-2 table offset 44, as in the core-g fixture)
        lnk.extend_from_slice(&0u32.to_le_bytes());
        let rgn = riff_list(b"LIST", b"rgn2", &[riff_chunk(b"rgnh", &[0, 0, 127, 0, 0, 0, 127, 0, 0, 0, 0, 0]), riff_chunk(b"3lnk", &lnk), prg]);
        let lrgn = riff_list(b"LIST", b"lrgn", &[rgn]);
        let mut info_body = b"Grand".to_vec();
        info_body.push(0);
        let ins = riff_list(
            b"LIST",
            b"ins ",
            &[riff_list(b"LIST", b"INFO", &[riff_chunk(b"INAM", &info_body)]), lrgn],
        );
        let lins = riff_list(b"LIST", b"lins", &[ins]);
        let vers = riff_chunk(b"vers", &[0, 0, 2, 0, 0, 0, 0, 0]);
        let ptbl = riff_chunk(b"ptbl", &[8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        let mut top = Vec::new();
        top.extend_from_slice(b"RIFF");
        top.extend_from_slice(&0u32.to_le_bytes());
        top.extend_from_slice(b"DLS ");
        top.extend_from_slice(&vers);
        top.extend_from_slice(&ptbl);
        top.extend_from_slice(&lins);
        top.extend_from_slice(&wvpl);
        let total = (top.len() - 8) as u32;
        top[4..8].copy_from_slice(&total.to_le_bytes());
        top
    }
}
