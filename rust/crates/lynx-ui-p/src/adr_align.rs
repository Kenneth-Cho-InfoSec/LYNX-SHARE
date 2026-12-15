//! Aligning a take to the guide: the choice of guide and take clips and their span, the install
//! plan, the job, the offline run and the 24-bit WAV it writes. Port of `AdrPanel::alignTake` /
//! `addTakeClip` / `writeWav` in `src/ui/AdrWindow.cpp` (the file and the worker thread are the
//! host).
//!
//! The alignment itself (`core/DialogueAlign`) is `lynx-engine-i`'s; `adr_cycle::align_take`
//! resamples and renders along its map.

use lynx_core::adr::{self, AdrCue, AdrTake};
use lynx_core::song::clip::ClipKind;
use lynx_core::song::video::videotrack;
use lynx_core::song::Song;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;

use crate::adr_cycle::{align_take, AlignResult};
// A 24-bit mono WAV of `mono` at `rate` (what the C++'s WavAudioFormat writer makes).
pub fn wav_24bit_mono(mono: &[f32], rate: f64) -> Vec<u8> {
    fn put32(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    fn put16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let data_len = mono.len() * 3;
    let rate = rate.round().max(1.0) as u32;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    put32(&mut out, (36 + data_len) as u32);
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    put32(&mut out, 16);
    put16(&mut out, 1); // PCM
    put16(&mut out, 1); // mono
    put32(&mut out, rate);
    put32(&mut out, rate * 3); // byte rate (block align × rate)
    put16(&mut out, 3); // block align
    put16(&mut out, 24);
    out.extend_from_slice(b"data");
    put32(&mut out, data_len as u32);
    for &v in mono {
        let s = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
        out.extend_from_slice(&s.to_le_bytes()[..3]);
    }
    out
}

// Reads a 24-bit mono WAV's samples back (for tests / the host).
pub fn read_wav_24bit_mono(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" || &bytes[36..40] != b"data" {
        return None;
    }
    let n = u32::from_le_bytes(bytes[40..44].try_into().ok()?) as usize / 3;
    if 44 + n * 3 > bytes.len() {
        return None; // the data length claims more than the file holds
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let p = 44 + i * 3;
        let v = (bytes[p] as i32) | ((bytes[p + 1] as i32) << 8) | ((bytes[p + 2] as i32) << 16);
        let v = if v & 0x80_0000 != 0 { v | !0xff_ffff } else { v };
        out.push(v as f32 / 8_388_607.0);
    }
    Some(out)
}

// One alignment to run: the audio already read from the guide and the take.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignJob {
    pub from: f64,
    pub to: f64,
    pub name: String,
    pub path: String,
    pub guide: Vec<f32>,
    pub guide_rate: f64,
    pub take: Vec<f32>,
    pub take_rate: f64,
    pub track: i32,
    pub channel: i32,
}

// The aligned take's name for a cue.
pub fn aligned_name(cue: &AdrCue) -> String {
    adr::take_name(cue, adr::next_take_number(cue)) + "-aligned"
}

/// The title of the dialog `alignTake` shows when it cannot run.
pub const ALIGN_TO_GUIDE_TITLE: &str = "Align to the guide";

/// The refusal `alignTake` shows for `error`: the C++ chooses the text on the guide insert alone
/// (`guideInsert < 1` asks for one first, otherwise it reports no guide clip over the cue). A missing
/// take clip therefore gets the no-guide text too, exactly as in the C++.
pub fn align_refusal_text(_error: AlignSourceError, guide_insert: i32) -> &'static str {
    if guide_insert < 1 {
        "Choose the guide's mixer insert first (the original dialogue)."
    } else {
        "No guide audio clip plays through the guide insert during this cue."
    }
}

/// Where an aligned take's WAV goes (`alignTake`): the project's recording folder, or the ADR cache folder
/// (`cacheFolder("adr")`) when that is not a directory. The C++ creates the folder; the host does that here.
pub fn aligned_wav_folder<'a>(recording_folder: &'a Path, recording_is_dir: bool, cache_folder: &'a Path) -> &'a Path {
    if recording_is_dir { recording_folder } else { cache_folder }
}

/// JUCE's `getNonexistentChildFile (base, ".wav", false)`: `base.wav`, else `base1.wav`, `base2.wav`...
/// (the name is not legalised here, as in `alignTake`).
pub fn nonexistent_wav(folder: &Path, base: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let mut candidate = folder.join(format!("{base}.wav"));
    let mut n = 1;
    while exists(&candidate) {
        candidate = folder.join(format!("{base}{n}.wav"));
        n += 1;
    }
    candidate
}

/// The WAV path of an aligned take: the next free `name.wav` in `aligned_wav_folder`.
pub fn aligned_wav_path(
    recording_folder: &Path,
    recording_is_dir: bool,
    cache_folder: &Path,
    name: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    nonexistent_wav(aligned_wav_folder(recording_folder, recording_is_dir, cache_folder), name, exists)
}

/// The status line after an alignment run: the file's name on success, the failure sentence otherwise
/// (the C++'s "Aligned: {0}" / "The alignment failed").
pub fn aligned_status_text(ok: bool, file: &Path) -> String {
    if ok {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.to_string_lossy().into_owned());
        format!("Aligned: {name}")
    } else {
        "The alignment failed".to_owned()
    }
}

// The job for aligning take `number` of `cue`, given its audio and the guide's.
#[allow(clippy::too_many_arguments)]
pub fn prepare_align(
    cue: &AdrCue,
    guide: Vec<f32>,
    guide_rate: f64,
    take: Vec<f32>,
    take_rate: f64,
    from: f64,
    to: f64,
    path: String,
    track: i32,
    channel: i32,
) -> Option<AlignJob> {
    if guide.is_empty() || take.is_empty() {
        return None;
    }
    Some(AlignJob { from, to, name: aligned_name(cue), path, guide, guide_rate, take, take_rate, track, channel })
}

// The guide clip playing through `guide_insert` over the cue: the C++ keeps the last match.
pub fn guide_clip_index(song: &Song, cue: &AdrCue, guide_insert: i32) -> Option<usize> {
    let mut found = None;
    for (i, clip) in song.playlist.iter().enumerate() {
        if clip.kind == ClipKind::Audio
            && clip.channel >= 0
            && (clip.channel as usize) < song.channels.size()
            && song.channels[clip.channel as usize].mixer_track == guide_insert
            && song.seconds_for_ticks(clip.start) < cue.out
            && song.seconds_for_ticks(clip.end()) > cue.r#in
        {
            found = Some(i);
        }
    }
    found
}

// The Playlist index of take `number`'s clip.
pub fn take_clip_index(song: &Song, cue: &AdrCue, number: i32) -> Option<usize> {
    let take = cue.takes.iter().find(|t| t.number == number)?;
    song.playlist.iter().position(|c| c.uid == take.clip)
}

// The span aligned: a little before and after the cue (the take may start or end early).
pub fn align_span(cue: &AdrCue) -> (f64, f64) {
    ((cue.r#in - 0.5).max(0.0), cue.out + 0.5)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignSourceError {
    NoGuideInsert,
    NoGuideClip,
    NoTakeClip,
}

// What `alignTake` picks before reading the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlignSource {
    pub guide_clip: usize,
    pub take_clip: usize,
    pub from: f64,
    pub to: f64,
}

pub fn align_source(song: &Song, cue: &AdrCue, take_number: i32, guide_insert: i32) -> Result<AlignSource, AlignSourceError> {
    if guide_insert < 1 {
        return Err(AlignSourceError::NoGuideInsert);
    }
    let guide_clip = guide_clip_index(song, cue, guide_insert).ok_or(AlignSourceError::NoGuideClip)?;
    let take_clip = take_clip_index(song, cue, take_number).ok_or(AlignSourceError::NoTakeClip)?;
    let (from, to) = align_span(cue);
    Ok(AlignSource { guide_clip, take_clip, from, to })
}

// What `addTakeClip` changes for an aligned take: a new channel and clip, the older takes muted,
// and the take added to the cue. `free_insert` is the engine's `claimFreeInsert`.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeInstall {
    pub take_number: i32,
    pub take_name: String,
    pub channel_name: String,
    pub sample_path: String,
    pub mixer_track: i32,
    pub clip_uid: u64,
    pub track: i32,
    pub start: i64,
    pub length: i64,
    pub muted_takes: Vec<u64>,
    pub aligned: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn take_install_plan(
    cue: &mut AdrCue,
    song: &Song,
    path: &str,
    from: f64,
    to: f64,
    name: &str,
    track: i32,
    like_channel: i32,
    aligned: bool,
    free_insert: i32,
    clip_uid: u64,
) -> TakeInstall {
    let mixer_track = if like_channel >= 0 && (like_channel as usize) < song.channels.size() {
        song.channels[like_channel as usize].mixer_track
    } else {
        free_insert
    };
    let start = videotrack::ticks_for_seconds(song, from.max(0.0)).round() as i64;
    let length = (videotrack::ticks_for_seconds(song, to.max(0.0)).round() as i64 - start).max(1);
    let muted_takes = cue.takes.iter().map(|t| t.clip).collect();
    let take_number = adr::next_take_number(cue);
    cue.takes.push(AdrTake { number: take_number, name: name.to_string(), clip: clip_uid, aligned, ..Default::default() });
    cue.selected = take_number;
    cue.comp.clear();
    TakeInstall {
        take_number,
        take_name: name.to_string(),
        channel_name: name.to_string(),
        sample_path: path.to_string(),
        mixer_track,
        clip_uid,
        track,
        start,
        length,
        muted_takes,
        aligned,
    }
}

// What the host does with a finished job.
pub trait AlignHost {
    fn write_file(&mut self, path: &str, data: &[u8]) -> bool;
    // adds the new take (aligned) from the WAV, on `track`, like `channel`
    fn install_take(&mut self, job: &AlignJob);
}

// Runs the job offline: align, warp, write the WAV, then install the take. False: no map or
// no write (the C++'s "The alignment failed").
pub fn run_align(job: &AlignJob, host: &mut dyn AlignHost) -> bool {
    let Some(AlignResult { warped, rate, .. }) = align_take(&job.guide, job.guide_rate, &job.take, job.take_rate, job.from, job.to)
    else {
        return false;
    };
    let bytes = wav_24bit_mono(&warped, rate);
    if !host.write_file(&job.path, &bytes) {
        return false;
    }
    host.install_take(job);
    true
}

// The beep WAV the ADR monitoring plays: 40 ms of the frequency at 48 kHz (adr::renderBeep),
// written as the take WAV is.
pub fn beep_wav(frequency: f64) -> Vec<u8> {
    let tone = adr::render_beep(48000.0, frequency, adr::BEEP_LENGTH);
    wav_24bit_mono(&tone, 48000.0)
}

// --- the worker thread ------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum AlignProgress {
    Started,
    Done { job: AlignJob, wav: Vec<u8> },
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AlignError {
    Cancelled,
    Failed(String),
}

// The alignment on its own thread: it computes the WAV; the caller polls the progress, cancels, and
// joins. The host's write and take installation happen on the caller's thread (with the WAV).
pub struct AlignWorker {
    handle: Option<JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<AlignProgress>,
    last: AlignProgress,
}

impl AlignWorker {
    // The real alignment (lynx-engine-i's DialogueAlign through `align_take`).
    pub fn spawn(job: AlignJob) -> Self {
        Self::spawn_with(job, |job, cancel| {
            if cancel.load(Ordering::Relaxed) {
                return Err(AlignError::Cancelled);
            }
            let Some(AlignResult { warped, rate, .. }) =
                align_take(&job.guide, job.guide_rate, &job.take, job.take_rate, job.from, job.to)
            else {
                return Err(AlignError::Failed("no alignment".into()));
            };
            if cancel.load(Ordering::Relaxed) {
                return Err(AlignError::Cancelled);
            }
            Ok(wav_24bit_mono(&warped, rate))
        })
    }

    // A job whose work is `compute` (the fake in tests, or another algorithm).
    pub fn spawn_with<F>(job: AlignJob, compute: F) -> Self
    where
        F: FnOnce(&AlignJob, &AtomicBool) -> Result<Vec<u8>, AlignError> + Send + 'static,
    {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(AlignProgress::Started);
        let flag = cancel.clone();
        let handle = std::thread::spawn(move || {
            let msg = match compute(&job, &flag) {
                Ok(wav) => {
                    if flag.load(Ordering::Relaxed) {
                        AlignProgress::Cancelled
                    } else {
                        AlignProgress::Done { job, wav }
                    }
                }
                Err(AlignError::Cancelled) => AlignProgress::Cancelled,
                Err(AlignError::Failed(e)) => AlignProgress::Failed(e),
            };
            let _ = tx.send(msg);
        });
        Self { handle: Some(handle), cancel, rx, last: AlignProgress::Started }
    }

    // The next progress message, if one arrived.
    pub fn poll(&mut self) -> Option<AlignProgress> {
        match self.rx.try_recv() {
            Ok(p) => {
                self.last = p.clone();
                Some(p)
            }
            Err(_) => None,
        }
    }

    pub fn last(&self) -> &AlignProgress {
        &self.last
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    // Waits for the thread and returns its last progress (Done, Failed or Cancelled).
    pub fn join(mut self) -> AlignProgress {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        while let Ok(p) = self.rx.try_recv() {
            self.last = p;
        }
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn the_wav_round_trips() {
        let mono = [0.0f32, 0.5, -0.5, 1.0, -1.0, 2.0];
        let w = wav_24bit_mono(&mono, 48000.0);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 48000);
        assert_eq!(u16::from_le_bytes(w[34..36].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, mono.len() * 3);
        let back = read_wav_24bit_mono(&w).unwrap();
        assert_eq!(back.len(), mono.len());
        assert!((back[1] - 0.5).abs() < 1e-4);
        assert!((back[2] + 0.5).abs() < 1e-4);
        assert!((back[5] - 1.0).abs() < 1e-4); // clamped
    }

    #[test]
    fn aligning_writes_and_installs() {
        // half a second of a 220 Hz tone as both the guide and the take
        let sr = 16000.0;
        let tone: Vec<f32> = (0..(0.5 * sr) as usize)
            .map(|i| (2.0 * PI * 220.0 * i as f64 / sr).sin() as f32 * 0.3)
            .collect();
        let cue = AdrCue { id: "A".into(), r#in: 0.0, out: 0.5, ..Default::default() };
        let job = prepare_align(&cue, tone.clone(), sr, tone, sr, 0.0, 0.5, "/tmp/A_T1-aligned.wav".into(), 2, 7).unwrap();
        assert_eq!(job.name, "A_T1-aligned");

        #[derive(Default)]
        struct Host {
            written: Option<(String, Vec<u8>)>,
            installed: Option<AlignJob>,
        }
        impl AlignHost for Host {
            fn write_file(&mut self, path: &str, data: &[u8]) -> bool {
                self.written = Some((path.into(), data.to_vec()));
                true
            }
            fn install_take(&mut self, job: &AlignJob) {
                self.installed = Some(job.clone());
            }
        }
        let mut host = Host::default();
        assert!(run_align(&job, &mut host));
        let (path, data) = host.written.unwrap();
        assert_eq!(path, "/tmp/A_T1-aligned.wav");
        let samples = read_wav_24bit_mono(&data).unwrap();
        assert_eq!(samples.len(), (0.5 * sr) as usize);
        assert!(samples.iter().any(|s| s.abs() > 0.1));
        assert_eq!(host.installed.unwrap().channel, 7);

        // no audio: no job
        assert!(prepare_align(&cue, vec![], sr, vec![1.0], sr, 0.0, 0.5, "x".into(), 0, 0).is_none());
    }

    #[test]
    fn the_beep_wav() {
        let w = beep_wav(1000.0);
        let samples = read_wav_24bit_mono(&w).unwrap();
        assert_eq!(samples.len(), (adr::BEEP_LENGTH * 48000.0).round() as usize); // 1920
        assert!(samples[0].abs() < 1e-6);
        assert!(samples[480 + 12].abs() > 0.2);
    }

    #[test]
    fn the_guide_and_take_clips_are_chosen() {
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::clip::{Clip, ClipKind};

        let mut song = Song::make_default();
        song.channels.push(ChannelDef { name: "guide".into(), mixer_track: 1, ..Default::default() });
        let guide = song.channels.size() as i32 - 1;
        song.channels.push(ChannelDef { name: "other".into(), mixer_track: 2, ..Default::default() });
        let other = song.channels.size() as i32 - 1;
        let clip = |song: &Song, channel: i32, start: f64, length: f64, kind: ClipKind, uid: u64| Clip {
            channel,
            kind,
            start: videotrack::ticks_for_seconds(song, start).round() as i64,
            length: videotrack::ticks_for_seconds(song, length).round() as i64,
            uid,
            ..Default::default()
        };
        // before, over, after, another insert, a non-audio clip and an invalid channel
        song.playlist.push(clip(&song, guide, 0.0, 1.0, ClipKind::Audio, 1)); // ends before the cue
        song.playlist.push(clip(&song, guide, 1.5, 1.0, ClipKind::Audio, 2)); // over it
        song.playlist.push(clip(&song, guide, 5.0, 1.0, ClipKind::Audio, 3)); // starts after it
        song.playlist.push(clip(&song, other, 1.5, 1.0, ClipKind::Audio, 4));
        song.playlist.push(clip(&song, guide, 1.5, 1.0, ClipKind::Pattern, 5));
        song.playlist.push(clip(&song, 99, 1.5, 1.0, ClipKind::Audio, 6));
        song.playlist.push(clip(&song, guide, 2.0, 1.0, ClipKind::Audio, 7)); // the last match wins
        let cue = AdrCue { id: "A".into(), r#in: 2.0, out: 4.0, ..Default::default() };
        assert_eq!(guide_clip_index(&song, &cue, 1), Some(6));
        assert_eq!(guide_clip_index(&song, &cue, 7), None);

        let mut c = cue.clone();
        c.takes.push(AdrTake { number: 1, clip: 2, ..Default::default() });
        c.takes.push(AdrTake { number: 2, clip: 99, ..Default::default() });
        assert_eq!(take_clip_index(&song, &c, 1), Some(1));
        assert_eq!(take_clip_index(&song, &c, 2), None); // no such clip
        assert_eq!(take_clip_index(&song, &c, 3), None); // no such take

        // the span goes half a second each way, never before 0
        assert_eq!(align_span(&cue), (1.5, 4.5));
        let early = AdrCue { r#in: 0.2, out: 1.0, ..Default::default() };
        assert_eq!(align_span(&early), (0.0, 1.5));

        // the whole choice, and why it can fail
        let src = align_source(&song, &c, 1, 1).unwrap();
        assert_eq!((src.guide_clip, src.take_clip, src.from, src.to), (6, 1, 1.5, 4.5));
        assert_eq!(align_source(&song, &c, 1, 0), Err(AlignSourceError::NoGuideInsert));
        assert!(align_source(&song, &c, 1, 2).is_ok()); // another insert's clip is a guide too
        assert_eq!(align_source(&song, &c, 1, 7), Err(AlignSourceError::NoGuideClip));
        assert_eq!(align_source(&song, &c, 3, 1), Err(AlignSourceError::NoTakeClip));
    }

    #[test]
    fn installing_an_aligned_take() {
        use lynx_core::song::channel::ChannelDef;

        let mut song = Song::make_default();
        song.channels.push(ChannelDef { name: "take 1".into(), mixer_track: 5, ..Default::default() });
        let like = song.channels.size() as i32 - 1;
        let mut cue = AdrCue { id: "A".into(), r#in: 2.0, out: 4.0, ..Default::default() };
        cue.takes.push(AdrTake { number: 1, clip: 10, ..Default::default() });
        cue.takes.push(AdrTake { number: 2, clip: 11, ..Default::default() });
        cue.selected = 1;
        cue.comp.push(lynx_core::adr::AdrCompPart { from: 2.0, to: 3.0, take: 1 });
        let plan = take_install_plan(&mut cue, &song, "/rec/A_T3-aligned.wav", 2.0, 4.0, "A_T3-aligned", 7, like, true, 99, 42);
        assert_eq!(plan.take_number, 3);
        assert_eq!(plan.take_name, "A_T3-aligned");
        assert_eq!(plan.mixer_track, 5); // the channel it was aligned from
        assert_eq!(plan.track, 7);
        assert_eq!(plan.clip_uid, 42);
        assert!(plan.aligned);
        assert_eq!(plan.muted_takes, vec![10, 11]);
        assert_eq!(plan.start, videotrack::ticks_for_seconds(&song, 2.0).round() as i64);
        assert_eq!(plan.length, (videotrack::ticks_for_seconds(&song, 4.0).round() as i64) - plan.start);
        assert_eq!(cue.selected, 3);
        assert!(cue.comp.is_empty());
        assert_eq!(cue.takes.len(), 3);

        // no channel to copy: a free insert; a degenerate span is one tick
        let plan = take_install_plan(&mut cue, &song, "/x.wav", 4.0, 4.0, "A_T4", 0, -1, false, 8, 43);
        assert_eq!(plan.mixer_track, 8);
        assert_eq!(plan.length, 1);
        assert_eq!(plan.muted_takes, vec![10, 11, 42]);
    }

    #[test]
    fn the_worker_finishes_and_cancels() {        let job = AlignJob {
            from: 0.0,
            to: 1.0,
            name: "A_T1-aligned".into(),
            path: "/tmp/a.wav".into(),
            guide: vec![],
            guide_rate: 16000.0,
            take: vec![],
            take_rate: 16000.0,
            track: 0,
            channel: 0,
        };
        // a fake job that returns a canned WAV
        let w = AlignWorker::spawn_with(job.clone(), |_, _| Ok(vec![1, 2, 3]));
        assert_eq!(w.last(), &AlignProgress::Started);
        match w.join() {
            AlignProgress::Done { wav, .. } => assert_eq!(wav, vec![1, 2, 3]),
            other => panic!("{other:?}"),
        }
        // a fake job that runs until it is cancelled
        let w = AlignWorker::spawn_with(job, |_, cancel| {
            while !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(AlignError::Cancelled)
        });
        w.cancel();
        assert_eq!(w.join(), AlignProgress::Cancelled);
        // a failed job
        let job = AlignJob {
            from: 0.0,
            to: 1.0,
            name: String::new(),
            path: String::new(),
            guide: vec![],
            guide_rate: 16000.0,
            take: vec![],
            take_rate: 16000.0,
            track: 0,
            channel: 0,
        };
        assert_eq!(AlignWorker::spawn_with(job, |_, _| Err(AlignError::Failed("no map".into()))).join(), AlignProgress::Failed("no map".into()));
    }

    #[test]
    fn the_wav_edges_and_the_reader_refusals() {
        // nothing to write: a bare 44-byte header
        let empty = wav_24bit_mono(&[], 48000.0);
        assert_eq!(empty.len(), 44);
        assert_eq!(u32::from_le_bytes(empty[40..44].try_into().unwrap()), 0);
        assert_eq!(read_wav_24bit_mono(&empty), Some(vec![]));
        // the rate is rounded and at least 1
        assert_eq!(u32::from_le_bytes(wav_24bit_mono(&[0.0], 48000.6)[24..28].try_into().unwrap()), 48001);
        assert_eq!(u32::from_le_bytes(wav_24bit_mono(&[0.0], 0.0)[24..28].try_into().unwrap()), 1);
        // samples clamp both ways
        let back = read_wav_24bit_mono(&wav_24bit_mono(&[-2.0, 2.0], 48000.0)).unwrap();
        assert!((back[0] + 1.0).abs() < 1e-6 && (back[1] - 1.0).abs() < 1e-6);
        // short, and every wrong header field
        let w = wav_24bit_mono(&[0.0], 48000.0);
        assert!(read_wav_24bit_mono(&w[..43]).is_none());
        for at in [0usize, 8, 36] {
            let mut bad = w.clone();
            bad[at] = b'X';
            assert!(read_wav_24bit_mono(&bad).is_none(), "header byte {at}");
        }
    }

    #[test]
    fn a_truncated_wav_is_refused_not_a_panic() {
        let w = wav_24bit_mono(&[0.0, 0.5], 48000.0);
        // one byte short: the header still claims the whole data
        assert_eq!(read_wav_24bit_mono(&w[..w.len() - 1]), None);
        // the data length field inflated by one sample
        let mut claims = w.clone();
        let n = u32::from_le_bytes(claims[40..44].try_into().unwrap()) + 3;
        claims[40..44].copy_from_slice(&n.to_le_bytes());
        assert_eq!(read_wav_24bit_mono(&claims), None);
        // the whole file still reads
        assert_eq!(read_wav_24bit_mono(&w).unwrap().len(), 2);
    }

    #[test]
    fn guide_clip_boundaries_and_prepare_edges() {
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::clip::{Clip, ClipKind};

        let mut song = Song::make_default();
        song.channels.push(ChannelDef { name: "guide".into(), mixer_track: 1, ..Default::default() });
        let guide = song.channels.size() as i32 - 1;
        let clip = |song: &Song, start: f64, length: f64, uid: u64| Clip {
            channel: guide,
            kind: ClipKind::Audio,
            start: videotrack::ticks_for_seconds(song, start).round() as i64,
            length: videotrack::ticks_for_seconds(song, length).round() as i64,
            uid,
            ..Default::default()
        };
        let cue = AdrCue { id: "A".into(), r#in: 2.0, out: 4.0, ..Default::default() };
        // a clip over the cue, then ones that only touch its edges: they do not match
        song.playlist.push(clip(&song, 2.0, 2.0, 1));
        song.playlist.push(clip(&song, 1.0, 1.0, 2)); // ends exactly at the in point
        song.playlist.push(clip(&song, 4.0, 1.0, 3)); // starts exactly at the out point
        assert_eq!(guide_clip_index(&song, &cue, 1), Some(0));

        // a take with no audio is no job, like a guide with none
        let sr = 16000.0;
        assert!(prepare_align(&cue, vec![1.0], sr, vec![], sr, 0.0, 1.0, "x".into(), 0, 0).is_none());
        assert!(prepare_align(&cue, vec![], sr, vec![1.0], sr, 0.0, 1.0, "x".into(), 0, 0).is_none());
        // a negative insert is no guide insert
        assert_eq!(align_source(&song, &cue, 1, -1), Err(AlignSourceError::NoGuideInsert));
    }

    #[test]
    fn a_cancelled_worker_drops_a_finished_result() {
        let job = AlignJob {
            from: 0.0,
            to: 1.0,
            name: String::new(),
            path: String::new(),
            guide: vec![],
            guide_rate: 16000.0,
            take: vec![],
            take_rate: 16000.0,
            track: 0,
            channel: 0,
        };
        // the work returns a WAV, but the cancel flag is set: the result is dropped
        let w = AlignWorker::spawn_with(job, |_, cancel| {
            while !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Ok(vec![9])
        });
        assert_eq!(w.last(), &AlignProgress::Started); // cancel() alone changes no progress
        w.cancel();
        assert_eq!(w.join(), AlignProgress::Cancelled);
    }

    // AdrWindow.cpp `alignTake`: the refusal dialog, the aligned WAV's folder and name, the status line
    #[test]
    fn align_take_refusal_folder_and_status() {
        assert_eq!(ALIGN_TO_GUIDE_TITLE, "Align to the guide");
        assert_eq!(
            align_refusal_text(AlignSourceError::NoGuideInsert, 0),
            "Choose the guide's mixer insert first (the original dialogue)."
        );
        assert_eq!(
            align_refusal_text(AlignSourceError::NoGuideClip, 3),
            "No guide audio clip plays through the guide insert during this cue."
        );
        // the C++ picks the text on the insert alone: a missing take clip gets the no-guide text too
        assert_eq!(
            align_refusal_text(AlignSourceError::NoTakeClip, 3),
            "No guide audio clip plays through the guide insert during this cue."
        );

        let rec = Path::new("/rec");
        let cache = Path::new("/cache/adr");
        assert_eq!(aligned_wav_folder(rec, true, cache), rec);
        assert_eq!(aligned_wav_folder(rec, false, cache), cache);

        let free = |_: &Path| false;
        assert_eq!(aligned_wav_path(rec, true, cache, "A_T1-aligned", free), PathBuf::from("/rec/A_T1-aligned.wav"));
        assert_eq!(aligned_wav_path(rec, false, cache, "A_T1-aligned", free), PathBuf::from("/cache/adr/A_T1-aligned.wav"));
        let taken = |p: &Path| p == Path::new("/rec/A_T1-aligned.wav") || p == Path::new("/rec/A_T1-aligned1.wav");
        assert_eq!(aligned_wav_path(rec, true, cache, "A_T1-aligned", taken), PathBuf::from("/rec/A_T1-aligned2.wav"));

        assert_eq!(aligned_status_text(true, Path::new("/rec/A_T1-aligned2.wav")), "Aligned: A_T1-aligned2.wav");
        assert_eq!(aligned_status_text(false, Path::new("/rec/A_T1-aligned2.wav")), "The alignment failed");
    }
}
