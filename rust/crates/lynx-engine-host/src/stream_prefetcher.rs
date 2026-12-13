//! Port of `src/engine/StreamPrefetcher.{h,cpp}`: reads ahead from disk the part of mapped samples
//! that will play in the next few seconds, so the audio thread almost never waits for the disk.
//!
//! The thread loop is [`StreamPrefetcher::run_once`] (the caller owns the thread); reading a sample is
//! behind [`PrefetchableSample`] and finding the loaded sample behind [`SampleLookup`]. The C++'s
//! `juce::Thread` and lock are the caller's.

use std::sync::Arc;

use lynx_core::song::clip::ClipKind;
use lynx_core::song::meter::PPQ;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;

/// A mapped sample (the long ones held by the SampleLibrary).
pub trait PrefetchableSample: Send + Sync {
    fn is_mapped(&self) -> bool;
    /// Reads ahead the sample's part between two positions (seconds in the sample).
    fn prefetch(&self, from_seconds: f64, to_seconds: f64);
}

/// The SampleLibrary's loaded samples by path.
pub trait SampleLookup {
    fn find_loaded(&mut self, path: &str) -> Option<Arc<dyn PrefetchableSample>>;
}

#[derive(Clone)]
struct Entry {
    sample: Arc<dyn PrefetchableSample>,
    start: f64,
    end: f64, // ticks in the song
    offset_seconds: f64,
}

/// Reads ahead for the clips of the current song.
pub struct StreamPrefetcher {
    entries: Vec<Entry>,
    song_length: f64,
    bpm: f64,
    song_mode: bool,
}

impl Default for StreamPrefetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamPrefetcher {
    pub const LOOKAHEAD_SECONDS: f64 = 4.0;

    pub fn new() -> Self {
        Self { entries: Vec::new(), song_length: 1.0, bpm: 120.0, song_mode: false }
    }

    /// UI thread: audio clips of the current song that use mapped samples.
    pub fn update(&mut self, song: &Song, samples: &mut dyn SampleLookup) {
        let mut next = Vec::new();
        let seconds_per_tick = 60.0 / (song.bpm.max(1.0) * PPQ as f64);
        for c in song.playlist.iter() {
            if c.kind != ClipKind::Audio || c.channel < 0 || c.channel as usize >= song.channels.size() {
                continue;
            }
            // only what the rack already holds: a streamed file is held by its channel; never decode here
            let path = &song.channels.get(c.channel as usize).unwrap().sample_path;
            let Some(sample) = samples.find_loaded(path) else { continue };
            if sample.is_mapped() {
                next.push(Entry {
                    sample,
                    start: c.start as f64,
                    end: c.end() as f64,
                    offset_seconds: c.offset as f64 * seconds_per_tick,
                });
            }
        }
        self.entries = next;
        self.song_length = song.song_length().max(1) as f64;
        self.bpm = song.bpm;
        self.song_mode = song.mode == PlayMode::Song;
    }

    /// The thread loop body: prefetches what plays in the next seconds from `position_ticks`.
    pub fn run_once(&self, position_ticks: f64) {
        if !self.song_mode || self.entries.is_empty() {
            return;
        }
        let ticks_per_second = (self.bpm.max(1.0) * PPQ as f64) / 60.0;
        let now = position_ticks.max(0.0) % self.song_length;
        let ahead = now + Self::LOOKAHEAD_SECONDS * ticks_per_second;
        for e in &self.entries {
            // part of the clip between now and a few seconds from now (the song may wrap around)
            for base in [0.0, self.song_length] {
                let from = (e.start + base).max(now);
                let to = (e.end + base).min(ahead);
                if from < to {
                    e.sample.prefetch(
                        e.offset_seconds + (from - e.start - base) / ticks_per_second,
                        e.offset_seconds + (to - e.start - base) / ticks_per_second,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Sample {
        mapped: bool,
        reads: Mutex<Vec<(f64, f64)>>,
    }

    impl PrefetchableSample for Sample {
        fn is_mapped(&self) -> bool {
            self.mapped
        }
        fn prefetch(&self, from: f64, to: f64) {
            self.reads.lock().unwrap().push((from, to));
        }
    }

    struct Library(Vec<(String, Arc<Sample>)>);
    impl SampleLookup for Library {
        fn find_loaded(&mut self, path: &str) -> Option<Arc<dyn PrefetchableSample>> {
            self.0
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, s)| s.clone() as Arc<dyn PrefetchableSample>)
        }
    }

    #[test]
    fn reads_ahead_only_mapped_audio_clips() {
        let mapped = Arc::new(Sample { mapped: true, ..Default::default() });
        let unmapped = Arc::new(Sample::default());
        let mut lib = Library(vec![("mapped.wav".into(), mapped.clone()), ("plain.wav".into(), unmapped.clone())]);
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        song.bpm = 120.0;
        song.channels.push(lynx_core::song::channel::ChannelDef { sample_path: "mapped.wav".into(), ..Default::default() });
        song.channels.push(lynx_core::song::channel::ChannelDef { sample_path: "plain.wav".into(), ..Default::default() });
        let mut clip = lynx_core::song::clip::Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 960 * 8, ..Default::default() };
        clip.track = 0;
        song.playlist.push(clip.clone());
        clip.channel = 1;
        song.playlist.push(clip);

        let mut p = StreamPrefetcher::new();
        p.update(&song, &mut lib);
        p.run_once(0.0);
        let reads = mapped.reads.lock().unwrap();
        assert_eq!(reads.len(), 1);
        let (from, to) = reads[0];
        assert!(from <= 0.0);
        // 4 s at 120 bpm = 8 beats = 7680 ticks
        assert!((to - 4.0).abs() < 1e-9, "{to}");
        assert!(unmapped.reads.lock().unwrap().is_empty());
    }

    #[test]
    fn nothing_is_read_in_pattern_mode() {
        let mapped = Arc::new(Sample { mapped: true, ..Default::default() });
        let mut lib = Library(vec![("m.wav".into(), mapped.clone())]);
        let mut song = Song::default();
        song.channels.push(lynx_core::song::channel::ChannelDef { sample_path: "m.wav".into(), ..Default::default() });
        song.playlist.push(lynx_core::song::clip::Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 9600, ..Default::default() });
        let mut p = StreamPrefetcher::new();
        p.update(&song, &mut lib);
        p.run_once(0.0);
        assert!(mapped.reads.lock().unwrap().is_empty());
    }
}
