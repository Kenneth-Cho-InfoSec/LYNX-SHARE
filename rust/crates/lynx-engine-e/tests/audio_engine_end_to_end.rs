//! End-to-end on the fake device: publish a song, run the callback, record a take and notes,
//! capture the session — the whole engine path with no audio hardware.

use std::path::{Path, PathBuf};

use lynx_core::song::mixer::MixerTrack;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{ChannelDef, ClipKind, InstrumentKind, Note, RecordSource, Song, PPQ};
use lynx_engine::recorder::{RecordedEvent, RecordMode};
use lynx_engine::take_recording::SampleFormat;

use lynx_engine_e::audio_device::{FakeBackend, FakeSpec};
use lynx_engine_e::audio_engine::{AudioEngine, AudioPlugin};
use lynx_engine_e::audio_logger::{LogSink, WavFileWriter};
use lynx_engine_e::sample_library::{MultiDecoder, SampleLibrary};

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("lynx-engine-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn write_tone_wav(path: &Path) {
    let left: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.05).sin() * 0.4).collect();
    let mut w = WavFileWriter::create(path, 48000.0).unwrap();
    assert!(w.write(&left, &left));
    w.finish();
}

/// A song: Master + insert 1 ("Vox", input 0), a sampler channel on insert 1 playing a held note
/// in pattern 1.
fn make_song(sample: &Path) -> Song {
    let mut song = Song::default();
    song.bpm = 120.0;
    song.mixer.push(MixerTrack::default()); // 0 Master
    let mut vox = MixerTrack::default();
    vox.name = "Vox".into();
    vox.input_channel = 0;
    vox.input_stereo = true;
    vox.record_source = RecordSource::ExternalInput;
    vox.monitor = lynx_core::song::InputMonitor::On;
    vox.to_master = true;
    vox.master_level = 1.0;
    song.mixer.push(vox); // 1
    song.channels.push(ChannelDef {
        name: "Sine".into(),
        instrument: InstrumentKind::Sampler,
        sample_path: sample.to_string_lossy().into_owned(),
        mixer_track: 1,
        volume: 1.0,
        ..Default::default()
    });
    let mut pattern = Pattern::default();
    pattern.length_ticks = 4 * PPQ;
    let mut note = Note::default();
    note.channel = 0;
    note.key = 60;
    note.start = 0;
    note.length = 4 * PPQ;
    note.velocity = 0.9;
    pattern.notes.push(note);
    song.patterns.push(pattern);
    song.current_pattern = 0;
    song.mode = PlayMode::Pattern;
    song
}

fn block(engine: &mut AudioEngine, in_l: &[f32], in_r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let n = in_l.len();
    let mut ol = vec![0.0f32; n];
    let mut orr = vec![0.0f32; n];
    let inputs: [&[f32]; 2] = [in_l, in_r];
    let mut outs: [&mut [f32]; 2] = [&mut ol, &mut orr];
    engine.audio_callback(&inputs, &mut outs);
    (ol, orr)
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |a, x| a.max(x.abs()))
}

fn engine_with(dir: &Path, mapped_disk: bool) -> AudioEngine {
    let sample = dir.join("sine.wav");
    write_tone_wav(&sample);
    let mut library = SampleLibrary::new(Box::new(MultiDecoder));
    if mapped_disk {
        library = library.with_disk_cache_config(dir.join("cache"), 0.0).with_decoder_id("e2e");
    }
    let mut engine = AudioEngine::new(library);
    let backend = FakeBackend { devices: vec![FakeSpec::new("PipeWire", "System default", 48000.0, 512, 2)] };
    engine.open_device(&backend, None, false).unwrap();
    engine.set_song(make_song(&sample), "");
    engine
}

#[test]
fn audio_engine_renders_the_published_song_and_applies_insert_plugins() {
    let dir = temp_dir("render");
    let render_peak = |with_plugin: bool| -> f32 {
        let mut engine = engine_with(&dir, false);
        if with_plugin {
            struct Gain2;
            impl AudioPlugin for Gain2 {
                fn name(&self) -> &str { "gain2" }
                fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
                    for v in l.iter_mut().chain(r.iter_mut()) {
                        *v *= 2.0;
                    }
                }
            }
            engine.register_insert_plugin(1, 0, Box::new(Gain2));
            // the slot also exists in the song, so a publish keeps the manual instance
            engine.song_mut().mixer[1].effects.push(lynx_core::song::EffectSlot::default());
            engine.publish_project();
        }
        engine.play();
        let silence = vec![0.0f32; 512];
        let mut p = 0.0f32;
        for _ in 0..4 {
            let (l, r) = block(&mut engine, &silence, &silence);
            p = p.max(peak(&l)).max(peak(&r));
        }
        p
    };
    let plain = render_peak(false);
    assert!(plain > 0.01, "the sampler note sounds: {plain}");
    let gained = render_peak(true);
    assert!(gained > plain * 1.8, "gain-2 insert plugin: {gained} vs plain {plain}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_engine_renders_from_the_mapped_disk_cache() {
    let dir = temp_dir("mapped");
    let mut engine = engine_with(&dir, true);
    engine.play();
    let silence = vec![0.0f32; 512];
    let (l, _) = block(&mut engine, &silence, &silence);
    assert!(peak(&l) > 0.01, "mapped playback sounds in the callback");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_engine_records_a_take_places_it_and_captures_the_session() {
    let dir = temp_dir("take");
    let mut engine = engine_with(&dir, false);
    engine.set_session_capture(0); // Master tap
    let take_path = dir.join("Vox_Take1.wav");
    engine.start_take(1, &take_path, SampleFormat::Pcm16).unwrap();
    engine.set_recording(true);
    engine.set_armed(1, true);
    engine.play();
    let input: Vec<f32> = (0..512).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
    for _ in 0..6 {
        let _ = block(&mut engine, &input, &input);
    }
    let result = engine.stop_take(1, false).expect("the take stops");
    assert!(result.frames >= 512 * 6 - 512, "frames recorded: {}", result.frames);
    assert!(!result.parts.is_empty());
    // the written WAV reads back with the recorded tone in it
    let mut channels = Vec::new();
    let mut rate = 0.0;
    assert!(lynx_engine::take_recording::read_wav(&take_path.to_string_lossy(), &mut channels, Some(&mut rate)));
    assert_eq!(rate, 48000.0);
    assert!(channels.iter().flatten().any(|v| v.abs() > 0.05));
    // and the clip is on the song, through a channel pointing at the take file
    assert!(engine.song().channels.iter().any(|c| c.sample_path == take_path.to_string_lossy().as_ref()));
    assert!(engine.song().playlist.iter().any(|c| c.kind == ClipKind::Audio));
    // the session tap captured the Master while playing
    let (l, r) = engine.drain_session_capture();
    assert!(!l.is_empty() && l.len() == r.len(), "session frames: {}", l.len());
    let session_path = dir.join("session.wav");
    engine.set_session_capture(0);
    let silence = vec![0.0f32; 512];
    engine.play();
    let _ = block(&mut engine, &silence, &silence);
    let frames = engine.write_session_capture(&session_path).unwrap();
    assert!(frames > 0 && session_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_engine_commits_recorded_notes_and_moves_the_playhead() {
    let dir = temp_dir("notes");
    let mut engine = engine_with(&dir, false);
    engine.set_recording(true);
    engine.start_note_recording(4 * PPQ);
    engine.note_recording_mode(RecordMode::Overdub);
    engine.record_note_event(&RecordedEvent { tick: 0.0, channel: 0, key: 72, velocity: 0.8, on: true, ..Default::default() });
    engine.record_note_event(&RecordedEvent { tick: (2 * PPQ) as f64, channel: 0, key: 72, velocity: 0.8, on: false, ..Default::default() });
    engine.stop_note_recording();
    let recorded: Vec<i32> = engine.song().patterns[0].notes.iter().filter(|n| n.key == 72).map(|n| n.key).collect();
    assert_eq!(recorded, vec![72], "the played note landed in the pattern");
    // count-in: playback waits, then starts; the playhead advances with blocks
    engine.start_with_count_in((PPQ) as f64);
    let silence = vec![0.0f32; 512];
    assert!(!engine.is_playing());
    for _ in 0..200 {
        let _ = block(&mut engine, &silence, &silence);
        if engine.is_playing() {
            break;
        }
    }
    assert!(engine.is_playing(), "the count-in ends into playback");
    let before = engine.position_ticks();
    let _ = block(&mut engine, &silence, &silence);
    assert!(engine.position_ticks() > before, "the playhead advances");
    let _ = std::fs::remove_dir_all(&dir);
}
