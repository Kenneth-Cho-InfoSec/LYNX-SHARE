//! Port of the time and take helpers of `src/ui/AdrWindow.cpp`: song time to ticks, timecode text, clip lookup and
//! the take resampling.
//!
//! The panel, the recording and the widgets are the host's; the ADR session model (cues, takes, comping) is
//! `lynx-core::adr` and the timecode is `lynx-core::videotime`.

use lynx_core::song::Song;
use lynx_core::song::video::videotrack;
use lynx_core::videotime;

/// A song time in ticks (negative times count as 0).
pub fn ticks_at(song: &Song, seconds: f64) -> i64 {
    videotrack::ticks_for_seconds(song, seconds.max(0.0)).round() as i64
}

/// A song time as the video's timecode text.
pub fn timecode(song: &Song, seconds: f64) -> String {
    videotime::format_seconds(videotrack::timecode_of(&song.video, seconds), &song.video.rate)
}

/// Timecode text back to a song time.
pub fn parse_timecode(song: &Song, text: &str) -> Option<f64> {
    videotime::parse_seconds(text, &song.video.rate).map(|t| videotrack::song_of(&song.video, t))
}

/// The playlist clip with this uid, or -1 (uid 0: none).
pub fn clip_index_of(song: &Song, uid: u64) -> i32 {
    if uid == 0 {
        return -1;
    }
    song.playlist
        .iter()
        .position(|c| c.uid == uid)
        .map(|i| i as i32)
        .unwrap_or(-1)
}

/// A take's audio resampled from `from` to `to` (linear interpolation; unchanged when the rates are equal).
pub fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if (from - to).abs() < 1e-6 || x.is_empty() {
        return x.to_vec();
    }
    let n = (x.len() as f64 * to / from).floor() as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * from / to;
            let k = pos as usize;
            let f = (pos - k as f64) as f32;
            let a = x[k.min(x.len() - 1)];
            let b = x[(k + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_time_and_timecode() {
        let song = Song::make_default();
        assert_eq!(ticks_at(&song, -5.0), 0);
        assert!(ticks_at(&song, 1.0) > 0);
        assert!(ticks_at(&song, 2.0) > ticks_at(&song, 1.0));
        let text = timecode(&song, 2.0);
        assert!(!text.is_empty());
        let back = parse_timecode(&song, &text).unwrap();
        assert!((back - 2.0).abs() <= 1.0 / song.video.rate.fps());
        assert_eq!(parse_timecode(&song, "not a time"), None);
    }

    #[test]
    fn clips_by_uid() {
        let mut song = Song::make_default();
        song.playlist = lynx_core::cowvector::CowVector::from_vec(vec![
            lynx_core::song::Clip { uid: 11, ..Default::default() },
            lynx_core::song::Clip { uid: 22, ..Default::default() },
        ]);
        assert_eq!(clip_index_of(&song, 22), 1);
        assert_eq!(clip_index_of(&song, 33), -1);
        assert_eq!(clip_index_of(&song, 0), -1);
    }

    #[test]
    fn resampling() {
        assert_eq!(resample(&[], 48000.0, 44100.0), Vec::<f32>::new());
        let same = resample(&[0.1, 0.2], 48000.0, 48000.0);
        assert_eq!(same, vec![0.1, 0.2]);
        let down = resample(&[0.0, 1.0, 0.0, 1.0], 48000.0, 24000.0);
        assert_eq!(down.len(), 2);
        assert_eq!(down[0], 0.0);
        assert_eq!(down[1], 0.0);
        let up = resample(&[0.0, 1.0], 24000.0, 48000.0);
        assert_eq!(up, vec![0.0, 0.5, 1.0, 1.0]);
    }
}
