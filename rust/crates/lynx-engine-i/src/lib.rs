//! Engine-side facade for the video/media batch.
//!
//! The canonical ports live in `lynx-core-j` (`VideoPlayer`, `VideoMedia` and its decoders,
//! `VideoTracks`, `VideoPlayerView`, `DialogueAlign`, `TempoMap`, the ADR record cycle); this
//! crate re-exports them instead of keeping its earlier draft copies. The one `src/engine`
//! file in this batch, `MediaPack`, is likewise already ported in `lynx-engine-host` and is
//! re-exported from there. See `PORTING.md`.

// Lets the unit tests below import the crate by its own name, as consumers do.
extern crate self as lynx_engine_i;

pub use lynx_core_j::{adr_cycle, tempo_map, video_media, video_media_os, video_player_view, video_tracks};
// dialogue_align / video_player are this crate's shim modules over lynx-core-j's.
pub mod dialogue_align;
pub mod dvs;
pub mod preview_tempo;
pub mod scratcher;
pub mod smart_tempo;
pub mod tempo_dialog;
pub mod tempo_markers;
pub mod video_player;

/// `src/engine/MediaPack.{h,cpp}` (already ported in `lynx-engine-host`).
pub use lynx_engine_host::media_pack;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_player_state_round_trips_through_the_reexport() {
        let mut s = video_player::Settings::default();
        s.path = "/gone/cut.mp4".into();
        s.volume = 90;
        s.looping = true;
        let back = video_player::read_or_default(&video_player::write(&s));
        assert_eq!(back, s);
        // draft-era aliases still point at the canonical values
        assert_eq!(video_player::td::hms, video_player::time_display::HMS);
        assert_eq!(video_player::td::smpte5994drop, video_player::time_display::SMPTE5994DROP);
        let map = video_player::TempoMap::default();
        assert!((map.seconds(map.ticks(3.0)) - 3.0).abs() < 1e-9);
        assert_eq!(tempo_map::TempoMap::default().seconds(0.0), 0.0);
    }

    #[test]
    fn dialogue_align_reexport_aligns_identical_signals() {
        let sr = 8000.0;
        let x: Vec<f32> = (0..(sr * 0.5) as usize).map(|i| ((2.0 * std::f64::consts::PI * 220.0 * i as f64 / sr).sin() * 0.5) as f32).collect();
        let map = dialogue_align::align(&x, &x, sr, &dialogue_align::Options::default());
        assert!(!map.is_empty());
        assert!(map.points.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1));
        assert_eq!(dialogue_align::warp(&x, sr, &map, x.len()).len(), x.len());
    }

    // The exact import shapes the workspace's consumers use (grep `lynx_engine_i::`):
    // - lynx-ui-o/src/missing_files.rs: `use lynx_engine_i::video_player;` then
    //   `video_player::{read, write, read_or_default}`, `video_player::Settings::default()`,
    //   and the `.path` / `.volume` fields.
    // - lynx-ui-p/src/adr_cycle.rs: `use lynx_engine_i::dialogue_align::{self, Map, Options};`
    //   then `dialogue_align::{align, warp}`, `Options::default()`, and `Map` as a field type.
    #[test]
    fn downstream_paths_compile_and_run() {
        use lynx_engine_i::dialogue_align::{self as dialogue_align, Map, Options};
        use lynx_engine_i::video_player;

        // lynx-ui-o shape: find the video in the state, relink it, keep the rest
        assert!(video_player::read(&[]).is_none());
        let mut vs = video_player::Settings::default();
        vs.path = "/gone/cut.mp4".into();
        vs.volume = 90;
        let mut back = video_player::read(&video_player::write(&vs)).expect("written state reads back");
        assert_eq!((back.path.as_str(), back.volume), ("/gone/cut.mp4", 90));
        back.path = "/here/cut.mp4".into();
        let after = video_player::read_or_default(&video_player::write(&back));
        assert_eq!((after.path.as_str(), after.volume), ("/here/cut.mp4", 90));

        // lynx-ui-p shape: align a take to a guide, warp it along the map
        let sr = 16000.0;
        let x: Vec<f32> = (0..(sr * 0.5) as usize).map(|i| ((2.0 * std::f64::consts::PI * 220.0 * i as f64 / sr).sin() * 0.5) as f32).collect();
        let map: Map = dialogue_align::align(&x, &x, sr, &Options::default());
        assert!(!map.is_empty());
        assert_eq!(dialogue_align::warp(&x, sr, &map, 123).len(), 123);
    }

    #[test]
    fn media_pack_reexport_reads_a_wav_layout() {
        // minimal 16-bit PCM wav header + a few frames (layout needs no minimum size)
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&36u32.to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&44100u32.to_le_bytes());
        w.extend_from_slice(&(44100u32 * 2 * 2).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&8u32.to_le_bytes());
        w.extend_from_slice(&[0u8; 8]);
        let layout = media_pack::layout_of(&w).expect("pcm wav layout");
        assert_eq!((layout.channels, layout.bits, layout.data_size, layout.data_start), (2, 16, 8, 44));
        assert!(!media_pack::is_pack(&w));
        assert!(media_pack::is_pack(media_pack::MAGIC));
    }
}
