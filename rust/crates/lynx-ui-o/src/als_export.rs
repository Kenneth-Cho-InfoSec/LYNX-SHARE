//! Non-drawing logic of `src/ui/AlsExportDialog.cpp`: the lossless FLAC depth choice for samples other apps cannot
//! read, the set's folder / file names, where a converted sample goes and the report's body. Writing the WAV / FLAC,
//! the file choosers and the report window stay with the host.

use crate::file_names;
use lynx_platform::audio_clipboard::nonexistent_child;
use std::path::{Path, PathBuf};

/// `losslessFlacOf`'s depth: the smallest of FLAC's 16 / 24 bits whose grid holds every value exactly, under full scale
/// (FLAC has no room for an over). `planes` are the channels, `frames` the samples each has; None when the audio cannot
/// go in a FLAC at all (no channel, too many, no frame, a bad rate, or values on no 16 / 24-bit grid).
pub fn flac_bits(planes: &[&[f32]], frames: usize, sample_rate: f64) -> Option<i32> {
    if planes.is_empty() || planes.len() > 2 || frames == 0 || frames > i32::MAX as usize || sample_rate <= 0.0 {
        return None;
    }
    if planes.iter().any(|p| p.len() < frames) {
        return None;
    }
    // the smallest depth whose grid holds every value exactly, under full scale
    let on_grid = |scale: f64| {
        for plane in planes {
            for &x in &plane[..frames] {
                let v = x as f64 * scale;
                if v != v.floor() || v < -scale || v >= scale {
                    return false;
                }
            }
        }
        true
    };
    if on_grid(32768.0) {
        Some(16)
    } else if on_grid(8388608.0) {
        Some(24)
    } else {
        None
    }
}

/// `writeAlsProject`'s name stem: the project's legal name, or "LYNX SHARE".
pub fn project_stem(name: &str) -> String {
    file_names::legal_name(if name.is_empty() { "LYNX SHARE" } else { name })
}

/// The set's folder: the chosen one when its name already ends with " Project" (any case), else
/// "<stem> Project" inside it (Live keeps a set only inside its project folder).
pub fn project_folder(folder: &Path, stem: &str) -> PathBuf {
    let ends = folder
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(" project"));
    if ends { folder.to_path_buf() } else { folder.join(format!("{stem} Project")) }
}

/// The samples folder inside the set's folder.
pub fn samples_folder(project: &Path) -> PathBuf {
    project.join("Samples").join("Imported")
}

/// The .als file the set is written as.
pub fn als_file(project: &Path, stem: &str) -> PathBuf {
    project.join(format!("{stem}.als"))
}

/// Where a sample Live cannot read goes as a WAV: "<name>.wav", else a free "<name>N.wav".
pub fn wav_copy_target(samples: &Path, source_file_name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    nonexistent_child(samples, file_names::without_extension(source_file_name), ".wav", exists)
}

/// `losslessFlacOf`'s integer sample: 32-bit left-justified, rounded. An over is refused before it.
pub fn flac_sample_int(sample: f32) -> i32 {
    ((sample as f64) * 2_147_483_648.0).round() as i32
}

/// Where a sample Live can read is copied: its own name, else a free "<stem>N<ext>" when a file of
/// that name with another size is there. `size_of` gives an existing file's size.
pub fn copy_target(samples: &Path, source_file_name: &str, source_size: i64, size_of: impl Fn(&Path) -> Option<i64>) -> PathBuf {
    let target = samples.join(source_file_name);
    match size_of(&target) {
        Some(size) if size != source_size => nonexistent_child(
            samples,
            file_names::without_extension(source_file_name),
            file_names::extension_with_dot(source_file_name),
            |p| size_of(p).is_some(),
        ),
        _ => target,
    }
}

/// `AlsReportPanel`'s body: the export's notes, or that everything went over.
pub fn report_body(text: &str, tr: impl Fn(&str, &[&str]) -> String) -> String {
    if text.is_empty() { tr("Everything went over to the Live set.", &[]) } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(template: &str, args: &[&str]) -> String {
        let mut out = template.to_string();
        for (i, a) in args.iter().enumerate() {
            out = out.replace(&format!("{{{i}}}"), a);
        }
        out
    }

    // src/Q6Check190sa.inc (the FLAC part): 16- and 24-bit audio go in losslessly, a decoder's floats and an over do not
    #[test]
    fn q6190sa_flac_depth_is_the_smallest_exact_grid() {
        let a16: Vec<f32> = (0..4000).map(|i| ((i % 100) as f32 - 50.0) / 32768.0).collect();
        assert_eq!(flac_bits(&[&a16], a16.len(), 44100.0), Some(16));

        // on the 24-bit grid, not on the 16-bit one (257 / 2^23)
        let a24: Vec<f32> = vec![257.0 / 8388608.0; 100];
        assert_eq!(flac_bits(&[&a24], a24.len(), 44100.0), Some(24));

        // a decoder's floats (a Vorbis decode): on no integer grid
        let off: Vec<f32> = (0..4000).map(|i| (0.01 * i as f64).sin() as f32 * 0.9).collect();
        assert_eq!(flac_bits(&[&off], off.len(), 44100.0), None);

        // full scale +1.0 is an over for FLAC; -1.0 is its lowest value
        let mut full = a16.clone();
        full[10] = 1.0;
        assert_eq!(flac_bits(&[&full], full.len(), 44100.0), None);
        let lowest = vec![-1.0f32; 8];
        assert_eq!(flac_bits(&[&lowest], lowest.len(), 44100.0), Some(16));

        // stereo: every channel must be exact
        let right = vec![0.5f32; a16.len()];
        assert_eq!(flac_bits(&[&a16, &right], a16.len(), 48000.0), Some(16));
        assert_eq!(flac_bits(&[&a16, &off], a16.len(), 48000.0), None);

        // nothing FLAC can take
        assert_eq!(flac_bits(&[], 10, 44100.0), None);
        assert_eq!(flac_bits(&[&a16, &a16, &a16], 10, 44100.0), None);
        assert_eq!(flac_bits(&[&a16], 0, 44100.0), None);
        assert_eq!(flac_bits(&[&a16], a16.len(), 0.0), None);
        assert_eq!(flac_bits(&[&a16], a16.len() + 1, 44100.0), None); // (more frames than the plane holds)
    }

    #[test]
    fn only_the_frames_given_are_checked() {
        // the C++ loops to `frames`: a value after them does not matter
        let mut plane = vec![0.25f32; 4];
        plane.push(1.0); // (an over, past the 4 frames)
        assert_eq!(flac_bits(&[&plane], 4, 44100.0), Some(16));

        // a negative 24-bit value
        let n24 = vec![-257.0f32 / 8388608.0; 8];
        assert_eq!(flac_bits(&[&n24], n24.len(), 44100.0), Some(24));

        // values FLAC's integer grid can never hold: NaN, an infinity
        let nan = vec![f32::NAN; 4];
        assert_eq!(flac_bits(&[&nan], nan.len(), 44100.0), None);
        let inf = vec![f32::INFINITY; 4];
        assert_eq!(flac_bits(&[&inf], inf.len(), 44100.0), None);

        // stereo: one exact channel and one on no grid is refused
        let good = vec![0.25f32; 4];
        let bad = vec![0.1f32; 4];
        assert_eq!(flac_bits(&[&good, &bad], 4, 44100.0), None);
        assert_eq!(flac_bits(&[&bad, &good], 4, 44100.0), None);
    }

    // AlsExportDialog.cpp `writeAlsProject`: the set's folder and file names
    #[test]
    fn a_live_set_lives_in_its_project_folder() {
        assert_eq!(project_stem("Song"), "Song");
        assert_eq!(project_stem(""), "LYNX SHARE");
        assert_eq!(project_stem("a/b"), "a_b");

        let exports = Path::new("/x/Exports");
        assert_eq!(project_folder(exports, "Song"), Path::new("/x/Exports/Song Project"));
        // a folder already named "<something> Project" is the project folder itself (any case)
        let project = Path::new("/x/Song Project");
        assert_eq!(project_folder(project, "Song"), project);
        assert_eq!(project_folder(Path::new("/x/Song PROJECT"), "Song"), Path::new("/x/Song PROJECT"));

        assert_eq!(samples_folder(project), Path::new("/x/Song Project/Samples/Imported"));
        assert_eq!(als_file(project, "Song"), Path::new("/x/Song Project/Song.als"));
    }

    // AlsExportDialog.cpp `writeAlsProject` (the WAV target) and `AlsReportPanel`
    #[test]
    fn a_converted_sample_gets_a_free_wav_name() {
        let samples = Path::new("/p/Samples/Imported");
        let taken = ["/p/Samples/Imported/kick.wav", "/p/Samples/Imported/kick1.wav"];
        let exists = |p: &Path| taken.iter().any(|t| Path::new(t) == p);
        assert_eq!(wav_copy_target(samples, "kick.wv", exists), Path::new("/p/Samples/Imported/kick2.wav"));
        assert_eq!(wav_copy_target(samples, "snare.wv", exists), Path::new("/p/Samples/Imported/snare.wav"));
        // the extension of the source goes, the name stays
        assert_eq!(wav_copy_target(samples, "a.b.ogg", |_| false), Path::new("/p/Samples/Imported/a.b.wav"));

        assert_eq!(report_body("", tr), "Everything went over to the Live set.");
        assert_eq!(report_body("2 samples left where they are", tr), "2 samples left where they are");
    }

    // AlsExportDialog.cpp `writeAlsProject`: the plain copy's target
    #[test]
    fn a_sample_copy_keeps_its_name_unless_a_other_file_has_it() {
        let samples = Path::new("/p/Samples/Imported");
        let sizes = |p: &Path| match p.to_str().unwrap() {
            "/p/Samples/Imported/kick.wav" => Some(100),
            "/p/Samples/Imported/kick1.wav" => Some(5),
            "/p/Samples/Imported/snare.wav" => Some(200),
            _ => None,
        };
        // the same file is already there: kept
        assert_eq!(copy_target(samples, "kick.wav", 100, sizes), Path::new("/p/Samples/Imported/kick.wav"));
        // another file of that name: the next free number
        assert_eq!(copy_target(samples, "kick.wav", 101, sizes), Path::new("/p/Samples/Imported/kick2.wav"));
        assert_eq!(copy_target(samples, "snare.wav", 1, sizes), Path::new("/p/Samples/Imported/snare1.wav"));
        // nothing there: its own name
        assert_eq!(copy_target(samples, "hat.wav", 10, sizes), Path::new("/p/Samples/Imported/hat.wav"));
    }

    // AlsExportDialog.cpp `losslessFlacOf`: the integer samples
    #[test]
    fn flac_samples_are_32_bit_left_justified() {
        assert_eq!(flac_sample_int(0.0), 0);
        assert_eq!(flac_sample_int(0.5), 1_073_741_824);
        assert_eq!(flac_sample_int(-0.5), -1_073_741_824);
        assert_eq!(flac_sample_int(-1.0), i32::MIN); // FLAC's lowest value
        assert_eq!(flac_sample_int(1.0 / 32768.0), 65536); // a 16-bit step
        assert_eq!(flac_sample_int(1.0 / 8388608.0), 256); // a 24-bit step
    }
}
