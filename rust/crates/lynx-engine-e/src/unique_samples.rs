//! Port of `src/engine/UniqueSamples.h`: FL's "Make unique as sample" (Playlist › Edit and the
//! audio clip menu). What each audio clip plays is written as `"<sample> - Part_<n>.wav"` (an
//! earlier `" - Part_"` suffix dropped first; one file per clip, also for clips that play the
//! same), then the clip plays a new audio clip channel with that file.
//!
//! The plan is made and applied on the message thread; the render works on its own copy of the
//! song. A cancelled render leaves nothing behind.
//!
//! Boundaries: [`ClipRenderer`] is the C++ `renderClipAudio` (the rack renderer), and
//! [`PartWriter`] is JUCE's `WavAudioFormat` writer; [`WavPartWriter`] is a real 32-bit float
//! writer. Stored paths go through `lynx_platform::paths::local_file` (the C++'s `platform::localFile`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lynx_core::song::playlistops::unique_channel_name;
use lynx_core::song::{Clip, ClipKind, Song, clipenv, clipops};

/// What a clip renders to (the C++ `ClipAudio`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: f64,
}

/// The C++ `renderClipAudio (song, clip, rate, factories)`: a clip of `song` rendered at `rate`.
/// `None` when it cannot render (out of range, not an audio clip, a missing sample).
pub trait ClipRenderer {
    fn render_clip(&self, song: &Song, clip: usize, rate: f64) -> Option<ClipAudio>;
}

/// Where a part's audio goes (the C++ `writeWav`, through the checked writer).
pub trait PartWriter {
    fn write(&self, audio: &ClipAudio, file: &Path) -> bool;
}

/// One clip to make unique: the clip as planned, its channel's sample, and its target file.
#[derive(Clone, Debug)]
pub struct Part {
    pub clip: i32,
    /// The clip as planned (`apply` skips a clip that is another one by then).
    pub was: Clip,
    /// Its channel's sample.
    pub source: PathBuf,
    /// Where it goes (empty: the next free `"<sample> - Part_<n>.wav"` in `folder`).
    pub file: PathBuf,
    pub folder: PathBuf,
    pub written: bool,
}

/// The render's own copy of the song, its rate, and the parts.
#[derive(Clone, Debug)]
pub struct Plan {
    pub song: Song,
    pub rate: f64,
    pub parts: Vec<Part>,
}

impl Default for Plan {
    fn default() -> Self {
        Self { song: Song::default(), rate: 44100.0, parts: Vec::new() }
    }
}

/// The stored project path as a local one: on Windows as it is; elsewhere FL's backslashes become
/// `/`, a relative path is no file, and the letter case is matched against the disk.
fn local_file(stored: &str) -> PathBuf {
    lynx_platform::paths::local_file(stored)
}

/// The project's data folder for this clip's file, else the sample's own folder. Only folders
/// that exist on this computer: an imported project's `"C:\Users\...\"` is no place on Linux or
/// macOS, nor is `"/Users/..."` on Windows.
pub fn folder_for(data_folder: &Path, source: &Path) -> PathBuf {
    if !data_folder.as_os_str().is_empty() && data_folder.is_dir() {
        let samples = data_folder.join("Samples");
        if samples.is_dir() || std::fs::create_dir_all(&samples).is_ok() {
            return samples;
        }
    }
    source.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The sample's name with an earlier `" - Part_<n>"` dropped.
pub fn base_name(source: &Path) -> String {
    let mut base = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(at) = base.rfind(" - Part_") {
        if at > 0 {
            base.truncate(at);
        }
    }
    base
}

/// The first free `"<base> - Part_<n>.wav"` in `folder`; `n` keeps the next number to try.
pub fn next_free(folder: &Path, base: &str, n: &mut i32) -> PathBuf {
    loop {
        let out = folder.join(format!("{base} - Part_{n}.wav"));
        if !out.exists() {
            return out;
        }
        *n += 1;
    }
}

/// The plan for `clips` (indices into the Playlist): every one that is an audio clip with a
/// channel and a sample file. `plan.song` is the song when there is a part, else the default.
pub fn make_plan(song: &Song, rate: f64, clips: &[i32]) -> Plan {
    let mut plan = Plan { rate, ..Plan::default() };
    let data_folder = local_file(&song.data_folder);
    for &i in clips {
        if i < 0 || i as usize >= song.playlist.len() {
            continue;
        }
        let c = &song.playlist[i as usize];
        if c.kind != ClipKind::Audio || c.channel < 0 || c.channel as usize >= song.channels.len() {
            continue;
        }
        let source = local_file(&song.channels[c.channel as usize].sample_path);
        if source.as_os_str().is_empty() {
            continue;
        }
        let folder = folder_for(&data_folder, &source);
        plan.parts.push(Part { clip: i, was: c.clone(), source, file: PathBuf::new(), folder, written: false });
    }
    if !plan.parts.is_empty() {
        plan.song = song.clone();
    }
    plan
}

/// The clip fields that decide whether two clips play the same thing (floats by bit pattern, so
/// the key can be a map key).
type SameKey = (i32, i64, u32, i64, u32, u64, bool);

fn same_key(c: &Clip) -> SameKey {
    (c.channel, c.offset, c.offset_fraction.to_bits(), c.length, c.pitch.to_bits(), c.stretch.to_bits(), c.reversed)
}

/// Renders and writes every part; `progress (0..1)` after each clip, and false = cancelled: every
/// file made is deleted and nothing is left to apply. A part that cannot be rendered or written
/// is left out. Returns false only when cancelled.
pub fn render(plan: &mut Plan, progress: &mut dyn FnMut(f64) -> bool, renderer: &dyn ClipRenderer, writer: &dyn PartWriter) -> bool {
    let mut made: Vec<PathBuf> = Vec::new();
    let mut next: HashMap<String, i32> = HashMap::new();
    let mut same: HashMap<SameKey, PathBuf> = HashMap::new();
    let count = plan.parts.len();
    for i in 0..count {
        if !progress(i as f64 / count as f64) {
            for f in &made {
                let _ = std::fs::remove_file(f);
            }
            for part in &mut plan.parts {
                part.written = false;
            }
            return false;
        }
        let p = &mut plan.parts[i];
        if p.file.as_os_str().is_empty() {
            let base = base_name(&p.source);
            let key = format!("{}\n{base}", p.folder.display());
            let n = next.entry(key).or_insert(1);
            p.file = next_free(&p.folder, &base, n);
        }
        let key = same_key(&p.was);
        let existed = p.file.exists();
        if let Some(earlier) = same.get(&key) {
            p.written = std::fs::copy(earlier, &p.file).is_ok();
        } else {
            let audio = renderer.render_clip(&plan.song, p.clip as usize, plan.rate);
            p.written = match audio {
                Some(a) if !a.left.is_empty() => (!existed || std::fs::remove_file(&p.file).is_ok()) && writer.write(&a, &p.file),
                _ => false,
            };
            if p.written {
                same.insert(key, p.file.clone());
            }
        }
        if p.written && !existed {
            made.push(p.file.clone());
        }
    }
    progress(1.0);
    true
}

/// One edit of the song: call it inside one edit. Returns how many clips changed.
pub fn apply(song: &mut Song, plan: &Plan) -> i32 {
    let mut changed = 0;
    for p in &plan.parts {
        if !p.written || p.clip < 0 || p.clip as usize >= song.playlist.len() {
            continue;
        }
        let i = p.clip as usize;
        {
            let clip = &song.playlist[i];
            if clip.kind != ClipKind::Audio
                || clip.channel != p.was.channel
                || clip.start != p.was.start
                || clip.track != p.was.track
                || clip.channel < 0
                || clip.channel as usize >= song.channels.len()
            {
                continue;
            }
        }
        let mut clip = song.playlist[i].clone();
        let mut copy = song.channels[clip.channel as usize].clone();
        copy.sample_path = p.file.to_string_lossy().into_owned();
        let stem = p.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        copy.name = unique_channel_name(song, &stem);
        song.channels.push(copy);
        let shift = -((clip.offset as f64) + (clip.offset_fraction as f64));
        clipenv::shift(song, &mut clip, shift);
        clipops::reset_rendered_clip(&mut clip, song.channels.len() as i32 - 1);
        song.playlist[i] = clip;
        changed += 1;
    }
    changed
}

/// 32-bit float PCM WAV, as JUCE's `WavAudioFormat` writes it: mono when the two sides are the
/// same, stereo otherwise.
pub struct WavPartWriter;

impl PartWriter for WavPartWriter {
    fn write(&self, audio: &ClipAudio, file: &Path) -> bool {
        use std::io::Write;
        let stereo = audio.left != audio.right;
        let channels: u16 = if stereo { 2 } else { 1 };
        let frames = audio.left.len().min(if stereo { audio.right.len() } else { audio.left.len() });
        let rate = audio.sample_rate.round() as u32;
        let block = channels as u32 * 4;
        let data = (frames as u32) * block;
        let Ok(mut f) = std::fs::File::create(file) else { return false };
        let mut head = Vec::with_capacity(44);
        head.extend_from_slice(b"RIFF");
        head.extend_from_slice(&(36 + data).to_le_bytes());
        head.extend_from_slice(b"WAVEfmt ");
        head.extend_from_slice(&16u32.to_le_bytes());
        head.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        head.extend_from_slice(&channels.to_le_bytes());
        head.extend_from_slice(&rate.to_le_bytes());
        head.extend_from_slice(&(rate * block).to_le_bytes());
        head.extend_from_slice(&(block as u16).to_le_bytes());
        head.extend_from_slice(&32u16.to_le_bytes());
        head.extend_from_slice(b"data");
        head.extend_from_slice(&data.to_le_bytes());
        if f.write_all(&head).is_err() {
            return false;
        }
        for i in 0..frames {
            if f.write_all(&audio.left[i].to_le_bytes()).is_err() {
                return false;
            }
            if stereo && f.write_all(&audio.right[i].to_le_bytes()).is_err() {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use lynx_core::song::automation::AutomationPoint;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::links::ClipEnvelope;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lynx-engine-e-unique-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn audio(left: &[f32], right: &[f32]) -> ClipAudio {
        ClipAudio { left: left.to_vec(), right: right.to_vec(), sample_rate: 44100.0 }
    }

    struct CountingRenderer {
        audio: Option<ClipAudio>,
        calls: RefCell<Vec<usize>>,
    }
    impl ClipRenderer for CountingRenderer {
        fn render_clip(&self, _song: &Song, clip: usize, _rate: f64) -> Option<ClipAudio> {
            self.calls.borrow_mut().push(clip);
            self.audio.clone()
        }
    }

    struct MarkerWriter {
        writes: RefCell<Vec<PathBuf>>,
    }
    impl PartWriter for MarkerWriter {
        fn write(&self, _audio: &ClipAudio, file: &Path) -> bool {
            self.writes.borrow_mut().push(file.to_path_buf());
            fs::write(file, b"audio").is_ok()
        }
    }

    fn song_with(source: &str) -> Song {
        let mut song = Song::default();
        let mut ch = ChannelDef::default();
        ch.sample_path = source.to_string();
        song.channels.push(ch);
        song
    }

    fn audio_clip(channel: i32) -> Clip {
        Clip { kind: ClipKind::Audio, channel, start: 0, length: 96, ..Clip::default() }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_stored_path_finds_the_file_whatever_its_letter_case() {
        let dir = temp("case");
        let real = dir.join("Samples").join("Kick.WAV");
        fs::create_dir_all(real.parent().unwrap()).unwrap();
        fs::write(&real, b"audio").unwrap();
        // FL stores Windows paths: backslashes and another letter case
        let stored = format!("{}\\samples\\kick.wav", dir.display());
        assert_eq!(local_file(&stored), real);
        // a path that is not there stays as written
        let missing = dir.join("Nope.wav");
        assert_eq!(local_file(&missing.to_string_lossy()), missing);
        // a relative path is no file
        assert!(local_file("samples\\kick.wav").as_os_str().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn part_names_drop_an_earlier_part_suffix() {
        assert_eq!(base_name(Path::new("/m/kick.wav")), "kick");
        assert_eq!(base_name(Path::new("/m/kick - Part_3.wav")), "kick");
        assert_eq!(base_name(Path::new("/m/snare - Part_12.flac")), "snare");
        // the suffix at the very start is not one
        assert_eq!(base_name(Path::new("/m/ - Part_1.wav")), " - Part_1");
        assert_eq!(base_name(Path::new("/m/no ext")), "no ext");
    }

    #[test]
    fn next_free_skips_files_that_are_there() {
        let dir = temp("next");
        fs::write(dir.join("kick - Part_1.wav"), b"").unwrap();
        fs::write(dir.join("kick - Part_2.wav"), b"").unwrap();
        let mut n = 1;
        assert_eq!(next_free(&dir, "kick", &mut n), dir.join("kick - Part_3.wav"));
        assert_eq!(n, 3);
        // the found one now exists (it was written): the next call goes on
        fs::write(dir.join("kick - Part_3.wav"), b"").unwrap();
        assert_eq!(next_free(&dir, "kick", &mut n), dir.join("kick - Part_4.wav"));
        assert_eq!(n, 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_project_samples_folder_wins_when_it_exists() {
        let dir = temp("folder");
        let source = dir.join("source").join("kick.wav");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        // no data folder: the sample's own
        assert_eq!(folder_for(Path::new(""), &source), dir.join("source"));
        // a data folder: its Samples child, made when missing
        let data = dir.join("project");
        fs::create_dir_all(&data).unwrap();
        assert_eq!(folder_for(&data, &source), data.join("Samples"));
        assert!(data.join("Samples").is_dir());
        // a data folder that is no folder here: the sample's own
        assert_eq!(folder_for(&dir.join("missing"), &source), dir.join("source"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_plan_keeps_only_audio_clips_with_a_channel_and_a_file() {
        let mut song = song_with("/m/tone.wav");
        song.playlist.push(audio_clip(0)); // 0: kept
        song.playlist.push(Clip { kind: ClipKind::Pattern, ..Clip::default() }); // 1: not audio
        song.playlist.push(audio_clip(-1)); // 2: no channel
        song.playlist.push(audio_clip(5)); // 3: channel out of range
        song.playlist.push(audio_clip(0)); // 4: kept
        let mut empty = ChannelDef::default();
        empty.sample_path.clear();
        song.channels.push(empty);
        song.playlist.push(audio_clip(1)); // 5: no sample file
        let plan = make_plan(&song, 48000.0, &[0, 1, 2, 3, 4, 5, 99, -2]);
        assert_eq!(plan.rate, 48000.0);
        assert_eq!(plan.parts.iter().map(|p| p.clip).collect::<Vec<_>>(), vec![0, 4]);
        assert!(plan.parts.iter().all(|p| p.source == Path::new("/m/tone.wav") && !p.written && p.file.as_os_str().is_empty()));
        // the render's song copy is the song
        assert_eq!(plan.song.playlist.len(), song.playlist.len());
        // nothing to do: the render's song is the default one
        let none = make_plan(&song, 44100.0, &[1, 2]);
        assert!(none.parts.is_empty());
        assert!(none.song.channels.is_empty());
    }

    #[test]
    fn the_render_names_parts_and_copies_a_clip_that_plays_what_an_earlier_one_plays() {
        let dir = temp("render");
        let mut song = song_with("/m/tone.wav");
        let mut a = audio_clip(0);
        a.offset = 10;
        song.playlist.push(a.clone()); // 0
        let mut b = a.clone();
        b.start = 500; // same sound (the key leaves the position out): copied
        song.playlist.push(b); // 1
        song.playlist.push(audio_clip(0)); // 2: another sound (offset 0)
        let mut plan = make_plan(&song, 44100.0, &[0, 1, 2]);
        for p in &mut plan.parts {
            p.folder = dir.clone(); // keep the test's files together
        }
        let renderer = CountingRenderer { audio: Some(audio(&[0.5, -0.5], &[0.25, -0.25])), calls: RefCell::new(Vec::new()) };
        let writer = MarkerWriter { writes: RefCell::new(Vec::new()) };
        assert!(render(&mut plan, &mut |_| true, &renderer, &writer));
        assert!(plan.parts.iter().all(|p| p.written));
        assert_eq!(plan.parts[0].file, dir.join("tone - Part_1.wav"));
        assert_eq!(plan.parts[1].file, dir.join("tone - Part_2.wav"));
        assert_eq!(plan.parts[2].file, dir.join("tone - Part_3.wav"));
        // the duplicate was copied, not rendered again
        assert_eq!(*renderer.calls.borrow(), vec![0, 2]);
        assert_eq!(writer.writes.borrow().len(), 2);
        // every part's file is there, the copy with the same bytes
        let first = fs::read(&plan.parts[0].file).unwrap();
        assert_eq!(fs::read(&plan.parts[1].file).unwrap(), first);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_the_user_chose_to_replace_is_replaced_and_kept_on_cancel() {
        let dir = temp("replace");
        let mut song = song_with("/m/tone.wav");
        let mut a = audio_clip(0);
        a.offset = 10;
        song.playlist.push(a);
        song.playlist.push(audio_clip(0)); // another sound
        let target = dir.join("chosen.wav");
        fs::write(&target, b"old").unwrap();
        let mut plan = make_plan(&song, 44100.0, &[0, 1]);
        plan.parts[0].file = target.clone();
        plan.parts[1].folder = dir.clone();
        let renderer = CountingRenderer { audio: Some(audio(&[1.0], &[1.0])), calls: RefCell::new(Vec::new()) };
        let writer = MarkerWriter { writes: RefCell::new(Vec::new()) };
        // the second clip cancels: the replaced file is not one the render made, so it stays
        let mut calls = 0;
        assert!(!render(&mut plan, &mut |_| {
            calls += 1;
            calls == 1
        }, &renderer, &writer));
        assert_eq!(fs::read(&target).unwrap(), b"audio");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        // a full render replaces it again
        assert!(render(&mut plan, &mut |_| true, &renderer, &writer));
        assert_eq!(fs::read(&target).unwrap(), b"audio");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_render_leaves_nothing_behind() {
        let dir = temp("cancel");
        let mut song = song_with("/m/tone.wav");
        song.playlist.push(audio_clip(0));
        song.playlist.push(audio_clip(0));
        let mut plan = make_plan(&song, 44100.0, &[0, 1]);
        for p in &mut plan.parts {
            p.folder = dir.clone();
        }
        let renderer = CountingRenderer { audio: Some(audio(&[1.0], &[1.0])), calls: RefCell::new(Vec::new()) };
        let writer = MarkerWriter { writes: RefCell::new(Vec::new()) };
        let mut calls = 0;
        let done = render(&mut plan, &mut |_| {
            calls += 1;
            calls == 1 // the first clip, then cancel
        }, &renderer, &writer);
        assert!(!done);
        assert!(plan.parts.iter().all(|p| !p.written));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_part_that_cannot_render_is_left_out() {
        let dir = temp("fail");
        let mut song = song_with("/m/tone.wav");
        song.playlist.push(audio_clip(0));
        let mut plan = make_plan(&song, 44100.0, &[0]);
        plan.parts[0].folder = dir.clone();
        let renderer = CountingRenderer { audio: None, calls: RefCell::new(Vec::new()) };
        let writer = MarkerWriter { writes: RefCell::new(Vec::new()) };
        assert!(render(&mut plan, &mut |_| true, &renderer, &writer));
        assert!(!plan.parts[0].written);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_puts_the_part_on_a_new_channel_and_resets_the_clip() {
        let mut song = song_with("/m/tone.wav");
        song.channels[0].name = "tone".to_string();
        let mut c = audio_clip(0);
        c.start = 100;
        c.track = 2;
        c.offset = 10;
        c.offset_fraction = 0.5;
        c.pitch = 3.0;
        c.stretch = 2.0;
        c.reversed = true;
        c.envelope = 0;
        song.playlist.push(c.clone());
        song.clip_envelopes.push(ClipEnvelope {
            volume: vec![AutomationPoint { tick: 100, value: 1.0, ..AutomationPoint::default() }],
            pan: Vec::new(),
            shown: 0,
        });
        let mut plan = make_plan(&song, 44100.0, &[0]);
        plan.parts[0].written = true;
        plan.parts[0].file = PathBuf::from("/out/tone - Part_1.wav");
        assert_eq!(apply(&mut song, &plan), 1);
        assert_eq!(song.channels.len(), 2);
        assert_eq!(song.channels[1].sample_path, "/out/tone - Part_1.wav");
        assert_eq!(song.channels[1].name, "tone - Part_1");
        let clip = &song.playlist[0];
        assert_eq!(clip.channel, 1);
        assert_eq!((clip.offset, clip.offset_fraction), (0, 0.0));
        assert_eq!((clip.pitch, clip.stretch, clip.reversed), (0.0, 1.0, false));
        // the envelope stayed on its audio: shifted by the clip's old start offset
        assert_eq!(song.clip_envelopes[0].volume[0].tick, 100 - 10); // (offset 10 + 0.5 rounds to 10)
    }

    #[test]
    fn apply_skips_a_part_that_is_not_written_or_whose_clip_changed() {
        let mut song = song_with("/m/tone.wav");
        song.playlist.push(audio_clip(0));
        let mut plan = make_plan(&song, 44100.0, &[0]);
        plan.parts[0].file = PathBuf::from("/out/tone - Part_1.wav");
        // not written
        assert_eq!(apply(&mut song, &plan), 0);
        // written, but the clip moved since the plan
        plan.parts[0].written = true;
        song.playlist[0].start = 42;
        assert_eq!(apply(&mut song, &plan), 0);
        assert_eq!(song.channels.len(), 1);
    }
}
