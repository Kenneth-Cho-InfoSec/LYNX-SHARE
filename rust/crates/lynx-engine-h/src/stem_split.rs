//! "Extract stems from sample" (issue #27) without JUCE: HT-Demucs over a whole file by overlapping segments, the
//! options and model tables, and the one undo step that puts the stems on new Playlist tracks.
//! Port of `src/core/StemSplit.h`.
//!
//! The model itself runs in the UI's stem extractor; here a graph is a closure (segment in, stems out).

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::noteedit;
use lynx_core::song::song::Song;

pub const SAMPLE_RATE: f64 = 44100.0;
/// The exported graph's fixed input (7.8 s).
pub const SEGMENT_FRAMES: i64 = 343980;
pub const OVERLAP_FRAMES: i64 = SEGMENT_FRAMES / 4;
pub const NUM_STEMS: usize = 4;
/// The graph's order ("other" = instruments).
pub const STEM_NAMES: [&str; NUM_STEMS] = ["drums", "bass", "instruments", "vocals"];
pub const MAX_STEMS: usize = 6;
pub const ALL_STEM_NAMES: [&str; MAX_STEMS] = ["drums", "bass", "instruments", "vocals", "guitar", "piano"];

// --- round 190jr (BUILD-LIST 14, B21): the Extract stems options ----------------------------------------------------

/// FL's "Extract stems from sample" form's model choice (LYNX-own: Standard = HT-Demucs (4 stems), 6 stems = HT-Demucs
/// 6s (adds guitar and piano), Fine-tuned = HT-Demucs ft (one pass per stem)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    #[default]
    Standard,
    SixStems,
    FineTuned,
}

/// FL's EndActionSelect, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhenDone {
    #[default]
    MuteClip,
    MuteTrack,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// guitar / piano only with `SixStems`
    pub stems: [bool; MAX_STEMS],
    pub model: Model,
    /// FL: "Limit separation to fewer CPU cores"
    pub limit_cpu: bool,
    /// FL: "Use this for troubleshooting" (LYNX: no graph optimisation, one thread)
    pub safe_mode: bool,
    pub when_done: WhenDone,
    /// FL: "Group the playlist tracks for the separated stems" (under the source's track)
    pub group_tracks: bool,
    /// FL: "Assign each stem to a different mixer track"
    pub new_inserts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stems: [true; MAX_STEMS],
            model: Model::Standard,
            limit_cpu: false,
            safe_mode: false,
            when_done: WhenDone::MuteClip,
            group_tracks: true,
            new_inserts: true,
        }
    }
}

/// One downloadable graph: pinned revision, size and hash (what the user agreed to is what runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFile {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: i64,
    /// stems the graph returns, in `ALL_STEM_NAMES` order
    pub outputs: i32,
}

static STANDARD: ModelFile = ModelFile {
    file: "htdemucs_fp16weights.onnx",
    url: "https://huggingface.co/adowu/htdemucs-onnx/resolve/e6b688a9a9f977e2efaba79d0f18b9b0cfc606ea/htdemucs_fp16weights.onnx",
    sha256: "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
    bytes: 165612636,
    outputs: 4,
};
static SIX: ModelFile = ModelFile {
    file: "htdemucs_6s_fp16weights.onnx",
    url: "https://huggingface.co/StemSplitio/htdemucs-6s-onnx/resolve/49df9b6989cf2150840ea65b0bef77a2e471b678/htdemucs_6s_fp16weights.onnx",
    sha256: "7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869",
    bytes: 136428532,
    outputs: 6,
};
static FINE: [ModelFile; NUM_STEMS] = [
    ModelFile {
        file: "htdemucs_ft_drums_fp16weights.onnx",
        url: "https://huggingface.co/StemSplitio/htdemucs-ft-onnx/resolve/8616370ed541bc183dbe15fb0d54d5f49918f47e/htdemucs_ft_drums_fp16weights.onnx",
        sha256: "047764dff888cfb87da917013377d4ec7a134f7419cbe486d9c339aa17975ddd",
        bytes: 165612636,
        outputs: 4,
    },
    ModelFile {
        file: "htdemucs_ft_bass_fp16weights.onnx",
        url: "https://huggingface.co/StemSplitio/htdemucs-ft-onnx/resolve/8616370ed541bc183dbe15fb0d54d5f49918f47e/htdemucs_ft_bass_fp16weights.onnx",
        sha256: "b533037176b14b2df31c92a5d5b3d5660d0811b9b360d3db761964768b079961",
        bytes: 165612636,
        outputs: 4,
    },
    ModelFile {
        file: "htdemucs_ft_other_fp16weights.onnx",
        url: "https://huggingface.co/StemSplitio/htdemucs-ft-onnx/resolve/8616370ed541bc183dbe15fb0d54d5f49918f47e/htdemucs_ft_other_fp16weights.onnx",
        sha256: "b739171a7057b3107bb0711c6222d4a619b41b13a8f04026431d30f32ad2bd71",
        bytes: 165612636,
        outputs: 4,
    },
    ModelFile {
        file: "htdemucs_ft_vocals_fp16weights.onnx",
        url: "https://huggingface.co/StemSplitio/htdemucs-ft-onnx/resolve/8616370ed541bc183dbe15fb0d54d5f49918f47e/htdemucs_ft_vocals_fp16weights.onnx",
        sha256: "0cbe651f535415c9d26a7bb614f7d322dd5a080fa0298f2e50f478030a994dce",
        bytes: 165612636,
        outputs: 4,
    },
];

pub fn model_file(model: Model, stem: i32) -> &'static ModelFile {
    match model {
        Model::SixStems => &SIX,
        Model::FineTuned => &FINE[stem.clamp(0, NUM_STEMS as i32 - 1) as usize],
        Model::Standard => &STANDARD,
    }
}

/// The stems a model can give (4 or 6).
pub fn stems_of(model: Model) -> usize {
    if model == Model::SixStems { MAX_STEMS } else { NUM_STEMS }
}

/// The ones the options ask for, in `ALL_STEM_NAMES` order.
pub fn wanted_stems(o: &Options) -> Vec<usize> {
    (0..stems_of(o.model)).filter(|s| o.stems[*s]).collect()
}

/// One separation pass of a run: the graph and the stems taken from it (the fine-tuned models: one pass per stem,
/// each keeping only its own stem; the others: one pass giving every wanted stem).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub model: &'static ModelFile,
    /// stem indices (allStemNames) taken from this graph's outputs
    pub take: Vec<usize>,
}

pub fn passes_for(o: &Options) -> Vec<Pass> {
    let wanted = wanted_stems(o);
    if wanted.is_empty() {
        return Vec::new();
    }
    if o.model == Model::FineTuned {
        wanted.into_iter().map(|s| Pass { model: model_file(Model::FineTuned, s as i32), take: vec![s] }).collect()
    } else {
        vec![Pass { model: model_file(o.model, 0), take: wanted }]
    }
}

/// The files a run needs and their total size (the download question).
/// `installed` says whether a graph is already on this PC.
pub fn download_bytes(passes: &[Pass], installed: Option<&dyn Fn(&ModelFile) -> bool>) -> i64 {
    let mut total = 0;
    let mut seen: Vec<&'static ModelFile> = Vec::new();
    for p in passes {
        if seen.iter().any(|m| std::ptr::eq(*m, p.model)) {
            continue;
        }
        seen.push(p.model);
        if installed.map_or(true, |f| !f(p.model)) {
            total += p.model.bytes;
        }
    }
    total
}

// Options as text for the settings file ("stems=111100 model=0 cpu=0 safe=0 done=0 group=1 inserts=1") and back
// (unknown or missing keys keep their defaults).
pub fn to_text(o: &Options) -> String {
    let stems: String = o.stems.iter().map(|b| if *b { '1' } else { '0' }).collect();
    format!(
        "stems={stems} model={} cpu={} safe={} done={} group={} inserts={}",
        o.model as i32,
        if o.limit_cpu { 1 } else { 0 },
        if o.safe_mode { 1 } else { 0 },
        o.when_done as i32,
        if o.group_tracks { 1 } else { 0 },
        if o.new_inserts { 1 } else { 0 }
    )
}

pub fn options_from_text(text: &str) -> Options {
    let mut o = Options::default();
    let mut at = 0usize;
    while at < text.len() {
        let end = text[at..].find(' ').map(|i| at + i).unwrap_or(text.len());
        let item = &text[at..end];
        at = end + 1;
        let Some(eq) = item.find('=') else { continue };
        if eq + 1 >= item.len() {
            continue;
        }
        let key = &item[..eq];
        let value = &item[eq + 1..];
        let on = value == "1";
        let digit = || -> Option<u8> {
            let b = value.as_bytes();
            if b.len() == 1 && (b'0'..=b'2').contains(&b[0]) { Some(b[0] - b'0') } else { None }
        };
        match key {
            "stems" => {
                for (i, c) in value.chars().enumerate().take(o.stems.len()) {
                    o.stems[i] = c == '1';
                }
            }
            "model" => {
                if let Some(d) = digit() {
                    o.model = [Model::Standard, Model::SixStems, Model::FineTuned][d as usize];
                }
            }
            "done" => {
                if let Some(d) = digit() {
                    o.when_done = [WhenDone::MuteClip, WhenDone::MuteTrack, WhenDone::Nothing][d as usize];
                }
            }
            "cpu" => o.limit_cpu = on,
            "safe" => o.safe_mode = on,
            "group" => o.group_tracks = on,
            "inserts" => o.new_inserts = on,
            _ => {}
        }
    }
    o
}

/// ONNX Runtime's worker threads (round 167x): the physical cores minus one, and never more than the logical CPUs
/// minus two, so the audio callback and the UI always keep a core while a playing project is being separated.
pub fn separation_threads(physical_cores: i32, logical_cpus: i32) -> i32 {
    (physical_cores - 1).clamp(1, (logical_cpus - 2).max(1))
}

/// FL's "Limit CPU usage" (round 190jr): half of [`separation_threads`], at least one; Safe mode runs on one thread.
/// (The C++ overload `separationThreads (physical, logical, options)`.)
pub fn separation_threads_with(physical_cores: i32, logical_cpus: i32, o: &Options) -> i32 {
    if o.safe_mode {
        return 1;
    }
    let all = separation_threads(physical_cores, logical_cpus);
    if o.limit_cpu { (all / 2).max(1) } else { all }
}

pub fn num_segments(frames: i64) -> i64 {
    let stride = SEGMENT_FRAMES - OVERLAP_FRAMES;
    if frames <= SEGMENT_FRAMES { 1 } else { 1 + (frames - SEGMENT_FRAMES + stride - 1) / stride }
}

/// `model` turns one segment, `in = [left N, right N]`, into `out = [stem 0 left N, stem 0 right N, stem 1 left N, ...]`
/// and returns false to stop (an error or Cancel). `progress` gets 0..1 after each segment. False when the model
/// stopped. `stems[s][channel]`: the separated channels (a graph with `outputs` stems).
pub fn separate_into(
    left: &[f32],
    right: &[f32],
    outputs: usize,
    mut model: impl FnMut(&[f32], &mut [f32]) -> bool,
    mut progress: Option<&mut dyn FnMut(f64)>,
    stems: &mut [[Vec<f32>; 2]],
) -> bool {
    let frames = left.len() as i64;
    let n = SEGMENT_FRAMES;
    let mut input = vec![0.0f32; 2 * n as usize];
    let mut output = vec![0.0f32; outputs * 2 * n as usize];
    let mut weight = vec![0.0f32; frames as usize];
    for s in 0..outputs {
        for channel in stems[s].iter_mut() {
            *channel = vec![0.0f32; frames as usize];
        }
    }

    let segments = num_segments(frames);
    for segment in 0..segments {
        let start = segment * (n - OVERLAP_FRAMES);
        let count = n.min(frames - start);
        input.fill(0.0); // (the last segment is padded with silence)
        let count_usize = count as usize;
        input[..count_usize].copy_from_slice(&left[start as usize..start as usize + count_usize]);
        input[n as usize..n as usize + count_usize].copy_from_slice(&right[start as usize..start as usize + count_usize]);
        if !model(&input, &mut output) {
            return false;
        }

        for i in 0..count {
            // a fade over the overlap that is never 0, so the first and last frames of the file keep their weight
            let w = ((i.min(n - 1 - i) as f64 + 1.0).min(OVERLAP_FRAMES as f64 + 1.0)) as f32 / (OVERLAP_FRAMES as f32 + 1.0);
            weight[(start + i) as usize] += w;
            for s in 0..outputs {
                for c in 0..2 {
                    stems[s][c][(start + i) as usize] += w * output[((s * 2 + c) as i64 * n + i) as usize];
                }
            }
        }
        if let Some(p) = progress.as_mut() {
            p((segment + 1) as f64 / segments as f64);
        }
    }

    for s in 0..outputs {
        for channel in stems[s].iter_mut() {
            for (i, v) in channel.iter_mut().enumerate() {
                *v /= weight[i];
            }
        }
    }
    true
}

/// The 4-stem separation (the C++ `separate`): `stems[s][channel]`.
pub fn separate(
    left: &[f32],
    right: &[f32],
    model: impl FnMut(&[f32], &mut [f32]) -> bool,
    progress: Option<&mut dyn FnMut(f64)>,
    stems: &mut [[Vec<f32>; 2]],
) -> bool {
    separate_into(left, right, NUM_STEMS, model, progress, stems)
}

// --- placing the stems ----------------------------------------------------------------------------------------------

/// One new audio channel and clip per stem, on new tracks right under the source clip and aligned with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StemFile {
    /// "drums", "vocals"... (the channel is "<source> - <name>")
    pub name: String,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// each stem on an insert of its own (else the source channel's insert)
    pub new_inserts: bool,
    /// the stems' tracks grouped under the source clip's track
    pub group_tracks: bool,
    pub when_done: WhenDone,
}

impl Default for Placement {
    fn default() -> Self {
        Self { new_inserts: true, group_tracks: false, when_done: WhenDone::Nothing }
    }
}

fn insert_track_at(song: &mut Song, track: i32) {
    // C++ `noteedit::insertTrack` first grows the headers to `track`; lynx-core's insertTrack clamps instead.
    // shortcut: local resize works around lynx-core's insertTrack clamp, remove it when that is fixed (forwarded to the owner).
    let track = track.max(0) as usize;
    if song.playlist_tracks.len() < track {
        song.playlist_tracks.resize(track, Default::default());
    }
    noteedit::insert_track(song, track as i32);
}

/// Round 190jr: the stems that were asked for, placed as the options say. False, with the song untouched, when
/// `clip_index` is no longer an audio clip of `source_path` or there is no stem.
pub fn add_stem_clips(song: &mut Song, clip_index: i32, source_path: &str, stems: &[StemFile], place: &Placement) -> bool {
    if clip_index < 0 || clip_index as usize >= song.playlist.len() || stems.is_empty() {
        return false;
    }
    let source = song.playlist[clip_index as usize].clone();
    if source.kind != ClipKind::Audio
        || source.channel < 0
        || source.channel as usize >= song.channels.size()
        || song.channels[source.channel as usize].sample_path != source_path
    {
        return false;
    }

    let source_channel = song.channels[source.channel as usize].clone();
    for (s, stem) in stems.iter().enumerate() {
        let track = source.track + 1 + s as i32;
        insert_track_at(song, track);
        if place.group_tracks && (track as usize) < song.playlist_tracks.len() {
            song.playlist_tracks[track as usize].grouped = true;
        }

        let mut channel: ChannelDef = source_channel.clone();
        channel.name = format!("{} - {}", source_channel.name, stem.name);
        channel.sample_path = stem.path.clone();
        if place.new_inserts {
            channel.mixer_track = song.claim_free_insert();
        }
        let channel_index = song.channels.size() as i32;
        song.channels.push(channel);

        let mut clip = source.clone();
        clip.channel = channel_index;
        clip.track = track;
        clip.uid = 0; // (a new clip: normalize gives it its own)
        song.playlist.push(clip);
    }
    if place.when_done == WhenDone::MuteClip {
        song.playlist[clip_index as usize].muted = true;
    } else if place.when_done == WhenDone::MuteTrack
        && source.track >= 0
        && (source.track as usize) < song.playlist_tracks.len()
    {
        song.playlist_tracks[source.track as usize].muted = true;
    }
    true
}

/// The 4-stem form of [`add_stem_clips`] (the C++ overload taking `std::array<std::string, numStems>`):
/// new inserts, no grouping, the source clip left alone.
pub fn add_stem_clips_named(song: &mut Song, clip_index: i32, source_path: &str, paths: &[String; NUM_STEMS]) -> bool {
    if clip_index < 0 || clip_index as usize >= song.playlist.len() {
        return false;
    }
    let source = song.playlist[clip_index as usize].clone();
    if source.kind != ClipKind::Audio
        || source.channel < 0
        || source.channel as usize >= song.channels.size()
        || song.channels[source.channel as usize].sample_path != source_path
    {
        return false;
    }

    let source_channel = song.channels[source.channel as usize].clone();
    for s in 0..NUM_STEMS {
        let track = source.track + 1 + s as i32;
        insert_track_at(song, track);

        let mut channel = source_channel.clone();
        channel.name = format!("{} - {}", source_channel.name, STEM_NAMES[s]);
        channel.sample_path = paths[s].clone();
        channel.mixer_track = song.claim_free_insert();
        let channel_index = song.channels.size() as i32;
        song.channels.push(channel);

        let mut clip = source.clone();
        clip.channel = channel_index;
        clip.track = track;
        song.playlist.push(clip);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::clip::Clip;

    const N: i64 = SEGMENT_FRAMES;

    #[test]
    fn overlap_add_rebuilds_the_signal() {
        for &frames in &[1i64, 1000, N, N + 1, N * 3 + 17] {
            let left: Vec<f32> = (0..frames).map(|i| (i as f64 * 0.01).sin() as f32).collect();
            let right: Vec<f32> = (0..frames).map(|i| (i as f64 * 0.003).cos() as f32).collect();
            // a fake model: stem s is the input times (s + 1)
            let mut calls = 0i64;
            let mut last = 0.0;
            let mut stems: [[Vec<f32>; 2]; NUM_STEMS] = Default::default();
            let ok = separate(
                &left,
                &right,
                |input, output| {
                    calls += 1;
                    for s in 0..NUM_STEMS {
                        for i in 0..2 * N as usize {
                            output[s * 2 * N as usize + i] = input[i] * (s + 1) as f32;
                        }
                    }
                    true
                },
                Some(&mut |p| last = p),
                &mut stems,
            );
            assert!(ok);
            assert_eq!(calls, num_segments(frames));
            assert_eq!(last, 1.0);
            for (s, stem) in stems.iter().enumerate() {
                assert_eq!(stem[0].len() as i64, frames);
                let mut worst = 0.0f64;
                for i in 0..frames as usize {
                    worst = worst.max((stem[0][i] - left[i] * (s + 1) as f32).abs() as f64);
                    worst = worst.max((stem[1][i] - right[i] * (s + 1) as f32).abs() as f64);
                }
                assert!(worst < 1.0e-3, "stem {s}: {worst}");
            }
        }
    }

    #[test]
    fn cancel_stops_at_the_segment() {
        let mono = vec![0.1f32; (N * 3) as usize];
        let mut calls = 0;
        let mut stems: [[Vec<f32>; 2]; NUM_STEMS] = Default::default();
        assert!(!separate(&mono, &mono, |_, _| { calls += 1; calls < 2 }, None, &mut stems));
        assert_eq!(calls, 2);
    }

    #[test]
    fn clips_are_aligned_on_new_tracks() {
        let mut song = Song::default();
        let mut channel = ChannelDef {
            name: "song".into(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/a/song.wav".into(),
            ..Default::default()
        };
        channel.sampler.stretch_beats = 16.0;
        song.channels.push(channel);

        let source = Clip {
            kind: ClipKind::Audio,
            channel: song.channels.size() as i32 - 1,
            track: 2,
            start: 960,
            length: 4800,
            offset: 96,
            gain: 0.5,
            ..Default::default()
        };
        song.playlist.push(source.clone());
        let mut below = source.clone();
        below.track = 3;
        song.playlist.push(below);

        let paths = ["/d.wav".to_string(), "/b.wav".to_string(), "/i.wav".to_string(), "/v.wav".to_string()];
        let before = song.clone();
        assert!(!add_stem_clips_named(&mut song, 5, "/a/song.wav", &paths)); // the clip is gone
        assert!(!add_stem_clips_named(&mut song, 0, "/other.wav", &paths)); // another file now
        assert_eq!(song.playlist.len(), before.playlist.len());
        assert_eq!(song.channels.size(), before.channels.size());

        assert!(add_stem_clips_named(&mut song, 0, "/a/song.wav", &paths));
        assert_eq!(song.playlist.len(), before.playlist.len() + 4);
        assert!(song.playlist[0].track == 2 && song.playlist[0].channel == source.channel); // the source stays
        assert_eq!(song.playlist[1].track, 7); // the clip below moved down
        for s in 0..4 {
            let clip = &song.playlist[before.playlist.len() + s];
            let stem = &song.channels[clip.channel as usize];
            assert_eq!(clip.track, 3 + s as i32);
            assert!(clip.start == 960 && clip.length == 4800 && clip.offset == 96 && clip.gain == 0.5);
            assert_eq!(stem.sample_path, paths[s]);
            assert_eq!(stem.sampler.stretch_beats, 16.0);
            assert_eq!(stem.instrument, InstrumentKind::AudioClip);
        }
        assert_eq!(song.channels[song.playlist.back().unwrap().channel as usize].name, "song - vocals");
    }

    #[test]
    fn threads_leave_cores_for_audio_167x() {
        assert_eq!(separation_threads(6, 12), 5); // physical − 1
        assert_eq!(separation_threads(8, 8), 6); // logical − 2 caps it without SMT
        assert_eq!(separation_threads(16, 32), 15);
        assert_eq!(separation_threads(2, 4), 1);
        assert_eq!(separation_threads(1, 1), 1); // never 0
        assert_eq!(separation_threads(0, 0), 1); // (unknown counts)
        assert_eq!(separation_threads(4, 2), 1);
    }

    #[test]
    fn stems190jr_passes_and_downloads() {
        let mut o = Options::default();
        // standard: one pass of the 4-stem graph, every stem; guitar / piano are ignored without the 6-stem model
        let mut passes = passes_for(&o);
        assert_eq!(passes.len(), 1);
        assert!(std::ptr::eq(passes[0].model, model_file(Model::Standard, 0)));
        assert_eq!(passes[0].take, vec![0, 1, 2, 3]);
        assert_eq!(passes[0].model.outputs, 4);
        assert_eq!(passes[0].model.bytes, 165612636);
        o.stems = [false, false, true, true, true, true];
        assert_eq!(passes_for(&o)[0].take, vec![2, 3]);
        // 6 stems: one pass, guitar and piano too
        o.model = Model::SixStems;
        passes = passes_for(&o);
        assert_eq!(passes.len(), 1);
        assert_eq!(passes[0].model.outputs, 6);
        assert_eq!(passes[0].take, vec![2, 3, 4, 5]);
        // fine-tuned: one pass per wanted stem, each graph giving its own stem
        o.model = Model::FineTuned;
        o.stems = [true, false, false, true, true, true];
        passes = passes_for(&o);
        assert_eq!(passes.len(), 2);
        assert_eq!(passes[0].take, vec![0]);
        assert_eq!(passes[1].take, vec![3]);
        assert_eq!(passes[0].model.file, "htdemucs_ft_drums_fp16weights.onnx");
        assert_eq!(passes[1].model.file, "htdemucs_ft_vocals_fp16weights.onnx");
        // nothing ticked: no pass
        o.stems = [false; MAX_STEMS];
        assert!(passes_for(&o).is_empty());
        // what is downloaded: each graph once, the installed ones not
        o.stems = [true, true, true, true, false, false];
        passes = passes_for(&o);
        assert_eq!(download_bytes(&passes, None), 4 * 165612636);
        assert_eq!(download_bytes(&passes, Some(&|m| m.file.contains("drums"))), 3 * 165612636);
        assert_eq!(download_bytes(&passes_for(&Options::default()), Some(&|_| true)), 0);
        // every pinned graph: a revision, a 64-hex hash, a size
        for m in [model_file(Model::Standard, 0), model_file(Model::SixStems, 0), model_file(Model::FineTuned, 0), model_file(Model::FineTuned, 3)] {
            assert!(m.url.contains("/resolve/"));
            assert_eq!(m.sha256.len(), 64);
            assert!(m.bytes > 100000000);
        }
    }

    #[test]
    fn stems190jr_options_text_and_threads() {
        let mut o = Options::default();
        assert_eq!(options_from_text(&to_text(&o)), o);
        o.stems = [true, false, true, false, true, false];
        o.model = Model::FineTuned;
        o.limit_cpu = true;
        o.safe_mode = true;
        o.when_done = WhenDone::Nothing;
        o.group_tracks = false;
        o.new_inserts = false;
        assert_eq!(to_text(&o), "stems=101010 model=2 cpu=1 safe=1 done=2 group=0 inserts=0");
        assert_eq!(options_from_text(&to_text(&o)), o);
        assert_eq!(options_from_text(""), Options::default());
        assert_eq!(options_from_text("model=9 done=x junk stems="), Options::default());
        // FL's defaults (the form's DFM): every stem ticked, group and new mixer tracks on, Limit CPU and Safe mode off
        let fresh = Options::default();
        assert!(fresh.stems[0] && fresh.stems[3] && fresh.group_tracks && fresh.new_inserts && !fresh.limit_cpu && !fresh.safe_mode);
        // Limit CPU usage: half the threads; Safe mode: one
        let limit = Options { limit_cpu: true, ..Options::default() };
        assert_eq!(separation_threads_with(6, 12, &Options::default()), 5);
        assert_eq!(separation_threads_with(6, 12, &limit), 2);
        assert_eq!(separation_threads_with(2, 4, &limit), 1);
        let safe = Options { safe_mode: true, ..Options::default() };
        assert_eq!(separation_threads_with(16, 32, &safe), 1);
    }

    #[test]
    fn stems190jr_six_outputs_and_placement() {
        // a fake 6-stem graph: stem s = input × (s + 1)
        let left = vec![0.25f32; (N + 5) as usize];
        let right = vec![-0.5f32; (N + 5) as usize];
        let mut stems: [[Vec<f32>; 2]; 6] = Default::default();
        assert!(separate_into(
            &left,
            &right,
            6,
            |input, output| {
                for s in 0..6 {
                    for i in 0..2 * N as usize {
                        output[s * 2 * N as usize + i] = input[i] * (s + 1) as f32;
                    }
                }
                true
            },
            None,
            &mut stems,
        ));
        assert_eq!(stems[5][0].len(), left.len());
        assert!((stems[5][0][100] - 1.5).abs() < 1e-4);
        assert!((stems[4][1][N as usize] + 2.5).abs() < 1e-4);

        // placement: only the stems given, grouped under the source's track, on the source's insert, the source clip muted
        let mut song = Song::make_default();
        let channel = ChannelDef {
            name: "song".into(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/a/song.wav".into(),
            mixer_track: 3,
            ..Default::default()
        };
        song.channels.push(channel);
        let source = Clip {
            kind: ClipKind::Audio,
            channel: song.channels.size() as i32 - 1,
            track: 1,
            length: 960,
            ..Default::default()
        };
        song.playlist.push(source);
        let place = Placement { new_inserts: false, group_tracks: true, when_done: WhenDone::MuteClip };
        assert!(!add_stem_clips(&mut song, 0, "/a/song.wav", &[], &place));
        let stems = [StemFile { name: "vocals".into(), path: "/v.wav".into() }, StemFile { name: "piano".into(), path: "/p.wav".into() }];
        assert!(add_stem_clips(&mut song, 0, "/a/song.wav", &stems, &place));
        assert_eq!(song.playlist.len(), 3);
        assert!(song.playlist[0].muted && !song.playlist_tracks[1].muted);
        assert!(song.playlist[1].track == 2 && song.playlist[2].track == 3);
        assert!(song.playlist_tracks[2].grouped && song.playlist_tracks[3].grouped);
        assert_eq!(song.channels[song.playlist[2].channel as usize].name, "song - piano");
        assert_eq!(song.channels[song.playlist[2].channel as usize].mixer_track, 3);

        // Mute source track; new inserts
        let mut other = song.clone();
        other.playlist.resize(1, Clip::default());
        other.playlist[0].muted = false;
        let track = Placement { new_inserts: true, group_tracks: false, when_done: WhenDone::MuteTrack };
        let drums = [StemFile { name: "drums".into(), path: "/d.wav".into() }];
        assert!(add_stem_clips(&mut other, 0, "/a/song.wav", &drums, &track));
        assert!(!other.playlist[0].muted);
        assert!(other.playlist_tracks[1].muted && !other.playlist_tracks[2].grouped);
        assert_ne!(other.channels[other.playlist[1].channel as usize].mixer_track, 3);
    }
}
