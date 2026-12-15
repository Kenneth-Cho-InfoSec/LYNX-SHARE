//! Pure decisions of the export self-tests: `src/engine/Export397Test.cpp`, `src/engine/ExportParityTest.cpp` and
//! `src/engine/RenderAgainTest.cpp`. The engines, devices, files and logs stay the app's.

use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::note::Note;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;

/// How long the 397 test's vocal is (its measured window is inside it).
pub const EXPORT397_SECONDS: f64 = 6.0;

/// One recorded stereo render (the C++ `Audio` of the parity and render-again tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    pub fn rms(&self) -> f64 {
        let mut sum = 0.0f64;
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            sum += (*l as f64) * (*l as f64) + (r as f64) * (r as f64);
        }
        if self.left.is_empty() { 0.0 } else { (sum / (2.0 * self.left.len() as f64)).sqrt() }
    }

    pub fn audible(&self) -> bool {
        self.rms() > 1.0e-3
    }

    /// The largest difference to `other` (their lengths must match; 1e9 when they do not).
    pub fn diff(&self, other: &Audio) -> f64 {
        if other.left.len() != self.left.len() {
            return 1.0e9;
        }
        let mut d = 0.0f64;
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            let ol = other.left[i];
            let or = other.right.get(i).copied().unwrap_or(0.0);
            d = d.max((*l - ol).abs().max((r - or).abs()) as f64);
        }
        d
    }

    pub fn describe(&self) -> String {
        format!("{} frames, RMS {:.5}", self.left.len(), self.rms())
    }

    /// The largest difference over the first `n` samples (the parity test).
    pub fn max_diff(&self, other: &Audio, n: usize) -> f32 {
        let mut d = 0.0f32;
        for i in 0..n.min(self.left.len()).min(other.left.len()) {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            let or = other.right.get(i).copied().unwrap_or(0.0);
            d = d.max((self.left[i] - other.left[i]).abs()).max((r - or).abs());
        }
        d
    }

    /// The first sample above `level` (the C++ default is 1e-4), or −1.
    pub fn first_sound(&self, level: f32) -> i32 {
        for (i, l) in self.left.iter().enumerate() {
            let r = self.right.get(i).copied().unwrap_or(0.0);
            if l.abs() > level || r.abs() > level {
                return i as i32;
            }
        }
        -1
    }
}

/// A gain as the UI prints it: one decimal and "dBFS", never below −200.
pub fn db_text(gain: f32) -> String {
    let db = if gain > 0.0 { (20.0 * gain.log10()).max(-200.0) } else { -200.0 };
    format!("{db:.1} dBFS")
}

/// Where two renders part: the first 10 ms window above −90 dBFS, or "never apart".
/// Port of `where` in `ExportParityTest.cpp`.
pub fn where_apart(a: &Audio, b: &Audio) -> String {
    let n = a.left.len().min(b.left.len());
    let mut w = 0;
    while w < n {
        let mut m = 0.0f32;
        for i in w..(n.min(w + 480)) {
            let ar = a.right.get(i).copied().unwrap_or(0.0);
            let br = b.right.get(i).copied().unwrap_or(0.0);
            m = m.max((a.left[i] - b.left[i]).abs()).max((ar - br).abs());
        }
        if m >= 3.16e-5 {
            return format!("first apart at {:.2} s ({})", w as f64 / 48000.0, db_text(m));
        }
        w += 480;
    }
    "never apart".to_owned()
}

/// The playback file the parity test keeps: "playback-<block>[-raced].wav".
pub fn parity_file_name(block: i32, raced: bool) -> String {
    format!("playback-{block}{}.wav", if raced { "-raced" } else { "" })
}

/// `LYNX_EXPORTPARITY_KEEP` is used only when it is an absolute path.
pub fn parity_keep_folder(keep: &str) -> Option<&str> {
    let p = std::path::Path::new(keep);
    if p.is_absolute() { Some(keep) } else { None }
}

/// `LYNX_EXPORTPARITY_RENDERAHEAD=1`: render ahead from the first block (the diagnosis switch).
pub fn parity_render_ahead_requested(value: Option<&str>) -> bool {
    value == Some("1")
}

/// The measured part of the 397 test: from 0.1 s to 0.4 s before the clip's end (playback goes on past the song's end).
pub fn export397_window(rate: f64) -> (usize, usize) {
    ((0.1 * rate) as usize, ((EXPORT397_SECONDS - 0.4) * rate) as usize)
}

/// A check title as a file-name tag (the C++ replaces " /()'." by underscores).
pub fn export397_tag(title: &str) -> String {
    title.chars().map(|c| if " /()'.".contains(c) { '_' } else { c }).collect()
}

/// The 397 test's regression checks: always the three, and with `full` the other block sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Export397Case {
    pub title: &'static str,
    pub rate: f64,
    pub block: i32,
}

pub fn export397_cases(full: bool) -> Vec<Export397Case> {
    let mut out = vec![
        Export397Case { title: "the chain on the Master", rate: 48000.0, block: 512 },
        Export397Case { title: "the chain on the Master", rate: 44100.0, block: 512 },
        Export397Case { title: "the chain on insert 1", rate: 48000.0, block: 512 },
    ];
    if full {
        out.push(Export397Case { title: "the chain on the Master", rate: 48000.0, block: 441 });
        out.push(Export397Case { title: "the chain on the Master", rate: 48000.0, block: 128 });
        out.push(Export397Case { title: "the chain on the Master", rate: 44100.0, block: 1024 });
    }
    out
}

/// The null depth the 397 test accepts: below −90 dB (deeper is better).
pub fn export397_depth_passes(depth_db: f64) -> bool {
    depth_db <= -90.0
}

/// The 397 test's final line: "OK", or "ERROR " with the errors joined by "; ".
pub fn export397_result(errors: &[String]) -> String {
    if errors.is_empty() { "OK".to_owned() } else { format!("ERROR {}", errors.join("; ")) }
}

/// The default song (Pattern mode) of the render-again test; `exact` drops the Clap and the Hat (their noise goes on
/// from one play to the next) and adds a synth line, so every render is the same bit for bit.
pub fn render_again_test_song(exact: bool) -> Song {
    let mut s = Song::make_default();
    if exact {
        let notes = s.patterns[0].notes.edit();
        notes.retain(|n| n.channel != 1 && n.channel != 2);
        for k in 0..4 {
            notes.push(Note {
                channel: 4,
                start: k * PPQ,
                length: PPQ / 2,
                key: 60 + 3 * k as i32,
                ..Default::default()
            });
        }
    }
    s
}

/// ... in Song mode: its pattern twice on track 1.
pub fn render_again_song_mode_song(exact: bool) -> Song {
    let mut s = render_again_test_song(exact);
    s.playlist.clear();
    for bar in 0..2 {
        s.playlist.push(Clip { pattern: 0, track: 0, start: bar * 4 * PPQ, length: 4 * PPQ, ..Default::default() });
    }
    s.mode = PlayMode::Song;
    s
}

/// The render-again condition: the second render must be audible and equal the first bit for bit. Returns the
/// problem line (what the C++ adds to its problems), or None.
pub fn render_again_problem(what: &str, first: &Audio, again: &Audio) -> Option<String> {
    let d = first.diff(again);
    if !first.audible() || !again.audible() || d > 0.0 {
        return Some(format!(
            "{what} (first {}, again {}, max diff {d:.9})",
            first.describe(),
            again.describe()
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_measures_match_the_cpp() {
        let a = Audio { left: vec![0.5, -0.25, 0.0], right: vec![0.5, 0.25, 0.0] };
        let expected = (((0.25 + 0.25) + (0.0625 + 0.0625)) / 6.0f64).sqrt();
        assert!((a.rms() - expected).abs() < 1e-12);
        assert!(a.audible());
        assert!(!Audio::default().audible());
        assert_eq!(a.first_sound(1.0e-4), 0);
        assert_eq!(Audio { left: vec![0.0, 0.0, 0.2], right: vec![0.0, 0.0, 0.0] }.first_sound(1.0e-4), 2);
        assert_eq!(Audio::default().first_sound(1.0e-4), -1);
        assert_eq!(a.max_diff(&Audio { left: vec![0.25, -0.25, 0.0], right: vec![0.5, 0.0, 0.0] }, 3), 0.25);
        assert_eq!(a.diff(&a), 0.0);
        assert_eq!(a.diff(&Audio::default()), 1.0e9); // lengths differ
        assert_eq!(a.describe(), "3 frames, RMS 0.32275");
    }

    #[test]
    fn where_two_renders_part() {
        let a = Audio { left: vec![0.0; 1000], right: vec![0.0; 1000] };
        assert_eq!(where_apart(&a, &a), "never apart");
        let mut b = a.clone();
        b.left[960] = 0.01; // the third window
        assert_eq!(where_apart(&a, &b), "first apart at 0.02 s (-40.0 dBFS)");
        assert_eq!(db_text(0.0), "-200.0 dBFS");
        assert_eq!(db_text(1.0), "0.0 dBFS");
    }

    #[test]
    fn parity_file_names_and_switches() {
        assert_eq!(parity_file_name(441, false), "playback-441.wav");
        assert_eq!(parity_file_name(512, true), "playback-512-raced.wav");
        assert_eq!(parity_keep_folder("/tmp/keep"), Some("/tmp/keep"));
        assert_eq!(parity_keep_folder("relative/keep"), None);
        assert!(parity_render_ahead_requested(Some("1")));
        assert!(!parity_render_ahead_requested(Some("0")) && !parity_render_ahead_requested(None));
    }

    #[test]
    fn export397_window_tags_cases_and_result() {
        // (5.6 is not exact in binary: the C++ truncates the same way)
        assert_eq!(export397_window(44100.0), (4410, 246959));
        assert_eq!(export397_window(48000.0), (4800, 268800));
        assert_eq!(export397_tag("the chain on the Master / 48 kHz (HQ)"), "the_chain_on_the_Master___48_kHz__HQ_");
        assert_eq!(export397_tag("plain"), "plain");
        let base = export397_cases(false);
        assert_eq!(base.len(), 3);
        assert_eq!(base[2].title, "the chain on insert 1");
        let all = export397_cases(true);
        assert_eq!(all.len(), 6);
        assert_eq!((all[3].rate, all[3].block), (48000.0, 441));
        assert_eq!((all[5].rate, all[5].block), (44100.0, 1024));
        assert!(export397_depth_passes(-90.0) && export397_depth_passes(-120.0));
        assert!(!export397_depth_passes(-89.9));
        assert_eq!(export397_result(&[]), "OK");
        assert_eq!(export397_result(&["a".into(), "b".into()]), "ERROR a; b");
    }

    #[test]
    fn render_again_songs_and_condition() {
        let plain = render_again_test_song(false);
        assert_eq!(plain.mode, PlayMode::Pattern);
        let exact = render_again_test_song(true);
        assert!(exact.patterns[0].notes.iter().all(|n| n.channel != 1 && n.channel != 2));
        let synth: Vec<&Note> = exact.patterns[0].notes.iter().filter(|n| n.channel == 4).collect();
        assert_eq!(synth.len(), 4);
        assert_eq!(synth.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 63, 66, 69]);
        assert_eq!(synth[2].start, 2 * PPQ);
        assert_eq!(synth[0].length, PPQ / 2);

        let song = render_again_song_mode_song(true);
        assert_eq!(song.mode, PlayMode::Song);
        assert_eq!(song.playlist.len(), 2);
        assert_eq!((song.playlist[1].start, song.playlist[1].length), (4 * PPQ, 4 * PPQ));

        let first = Audio { left: vec![0.5, 0.25], right: vec![0.5, 0.25] };
        assert_eq!(render_again_problem("export twice", &first, &first), None);
        let silent = Audio::default();
        assert!(render_again_problem("export twice", &first, &silent).unwrap().contains("again 0 frames"));
        let mut changed = first.clone();
        changed.left[1] = 0.5; // exactly 0.25 more
        assert!(render_again_problem("export twice", &first, &changed).unwrap().contains("max diff 0.25"));
    }
}
