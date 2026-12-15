//! Port of `src/core/TransientNav.h`: Tab-to-transient navigation across audio clips and frames.

use lynx_core::song::Song;
use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::PPQ;

use crate::warp;

/// The beats of the file at `seconds`: the channel's warp markers when warped, else the file at `bpm`.
/// (Port of `grooveaudio::contentBeat` from `src/core/GrooveAudio.h`.)
pub fn content_beat(s: &SamplerSettings, seconds: f64, bpm: f64) -> f64 {
    if s.keep_pitch && s.warp.len() >= 2 {
        return warp::beat_at(&s.warp, seconds) - warp::beat_at(&s.warp, 0.0);
    }
    seconds * bpm.max(1.0) / 60.0
}

/// The song ticks of `clip`'s attacks (`attack_seconds` in file seconds) inside its playing portion, in order.
/// A clip that plays backwards has none.
pub fn clip_stops(song: &Song, clip: &Clip, attack_seconds: &[f64]) -> Vec<i64> {
    let mut out = Vec::new();
    if clip.kind != ClipKind::Audio
        || clip.channel < 0
        || clip.channel as usize >= song.channels.len()
        || clip.length <= 0
        || clip.reversed
    {
        return out;
    }
    let s = &song.channels[clip.channel as usize].sampler;
    if s.reverse {
        return out;
    }
    let stretch = clip.stretch.clamp(0.01, 100.0);
    for &t in attack_seconds {
        let tick = (content_beat(s, t, song.bpm) * (PPQ as f64) * stretch
            - (clip.offset as f64 + clip.offset_fraction as f64))
            .round() as i64;
        if tick < 0 || tick >= clip.length {
            continue;
        }
        out.push(clip.start + tick);
    }
    out
}

/// Every stop of `clips` (indices into `song.playlist`): their attacks, or the edges of a clip that has none.
/// Sorted and deduplicated.
pub fn stops(
    song: &Song,
    clips: &[i32],
    mut attacks_of: impl FnMut(i32) -> Vec<f64>,
) -> Vec<i64> {
    let mut out = Vec::new();
    for &i in clips {
        if i < 0 || i as usize >= song.playlist.len() {
            continue;
        }
        let c = &song.playlist[i as usize];
        if c.kind != ClipKind::Audio {
            continue;
        }
        let mut ticks = clip_stops(song, c, &attacks_of(i));
        if ticks.is_empty() {
            ticks.push(c.start);
            ticks.push(c.start + c.length);
        }
        out.extend(ticks);
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The next stop after `from` (`direction > 0`) or the one before it (`direction <= 0`); `None` when none exists.
pub fn step(sorted: &[i64], from: i64, direction: i32) -> Option<i64> {
    if direction > 0 {
        let idx = sorted.partition_point(|&x| x <= from);
        sorted.get(idx).copied()
    } else {
        let idx = sorted.partition_point(|&x| x < from);
        if idx == 0 { None } else { Some(sorted[idx - 1]) }
    }
}

/// A time selection `[from, to)` (`empty` when `to <= from`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

impl Range {
    pub const fn empty(self) -> bool {
        self.to <= self.from
    }
}

/// `Shift` + transient move: with no selection, from `position` to the next/previous stop; with one,
/// its end moves to the next stop after it (or its start to the stop before it). Unchanged when none exists.
pub fn extend(mut selection: Range, position: i64, sorted: &[i64], direction: i32) -> Range {
    if selection.empty() {
        let Some(t) = step(sorted, position, direction) else {
            return selection;
        };
        return if direction > 0 {
            Range { from: position, to: t }
        } else {
            Range { from: t, to: position }
        };
    }
    if direction > 0 {
        if let Some(t) = step(sorted, selection.to, 1) {
            selection.to = t;
        }
        return selection;
    }
    if let Some(t) = step(sorted, selection.from, -1) {
        selection.from = t;
    }
    selection
}

/// Frame stops for the audio editor: `attacks`, or if empty, `fallback` (markers/regions/file ends).
/// Sorted and deduplicated.
pub fn frame_stops(attacks: Vec<i64>, fallback: Vec<i64>) -> Vec<i64> {
    let mut out = if attacks.is_empty() { fallback } else { attacks };
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::{ChannelDef, InstrumentKind};

    // tests/Research190onTests.inc
    #[test]
    fn research190on_p8_tab_to_transient_visits_a_drum_loops_hits() {
        let first = 0.05;
        let period = 0.25;
        let attacks: Vec<f64> = (0..8).map(|h| first + h as f64 * period).collect();
        let mut song = Song::default();
        song.bpm = 120.0;
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::AudioClip;
        song.channels.push(ch);
        let mut c = Clip::default();
        c.kind = ClipKind::Audio;
        c.channel = 0;
        c.start = 4 * PPQ; // bar 2
        c.length = 4 * PPQ;
        song.playlist.push(c.clone());

        let s = stops(&song, &[0], |_| attacks.clone());
        assert_eq!(s.len(), 8);

        // 8 presses from the clip's start visit the 8 hits in order, each within 1 ms
        let ticks_per_second = song.bpm / 60.0 * PPQ as f64;
        let mut position = c.start;
        for k in 0..8 {
            let next = step(&s, position, 1).expect("expected next stop");
            let seconds = (next - c.start) as f64 / ticks_per_second;
            assert!((seconds - (first + k as f64 * period)).abs() <= 0.001);
            position = next;
        }
        assert_eq!(step(&s, position, 1), None); // nothing after the last

        // and back
        assert_eq!(step(&s, position, -1), Some(s[6]));
        assert_eq!(step(&s, s[0], -1), None);

        // Shift: the time selection grows to the next / previous stop
        let mut sel = extend(Range::default(), s[2], &s, 1);
        assert_eq!(sel, Range { from: s[2], to: s[3] });
        sel = extend(sel, s[2], &s, 1);
        assert_eq!(sel, Range { from: s[2], to: s[4] });
        sel = extend(sel, s[2], &s, -1);
        assert_eq!(sel, Range { from: s[1], to: s[4] });
        assert_eq!(extend(Range { from: s[0], to: s[7] }, 0, &s, 1), Range { from: s[0], to: s[7] });
        assert_eq!(extend(Range::default(), s[3], &s, -1), Range { from: s[2], to: s[3] });

        // a clip whose playing part starts after two hits (offset) only has the six later ones, shifted
        song.playlist[0].offset = (0.5 * ticks_per_second).round() as i64;
        let later = clip_stops(&song, &song.playlist[0], &attacks);
        assert_eq!(later.len(), 6);

        // a clip with no attack stops at its edges; a reversed one has no attacks
        let edges = stops(&song, &[0], |_| Vec::new());
        assert_eq!(edges, vec![c.start, c.start + c.length]);
        song.playlist[0].reversed = true;
        assert!(clip_stops(&song, &song.playlist[0], &attacks).is_empty());

        // the audio editor's frames: attacks, else markers and ends
        assert_eq!(frame_stops(vec![30, 10, 30], vec![0, 100]), vec![10, 30]);
        assert_eq!(frame_stops(vec![], vec![100, 0, 50]), vec![0, 50, 100]);
    }

    // GrooveAudio.h contentBeat: the warp path only with keepPitch and two markers, and bpm clamped to 1.
    #[test]
    fn content_beat_edges() {
        use lynx_core::song::values::WarpPoint;
        let mut s = SamplerSettings::default();
        assert_eq!(content_beat(&s, 2.0, 120.0), 4.0);
        assert_eq!(content_beat(&s, 2.0, -5.0), 2.0 / 60.0); // bpm < 1 counts as 1
        s.keep_pitch = true;
        s.warp = vec![
            WarpPoint { seconds: 0.0, beats: 0.0 },
            WarpPoint { seconds: 1.0, beats: 2.0 },
        ];
        assert_eq!(content_beat(&s, 0.5, 120.0), 1.0); // warped: half a second is one beat
        s.warp.truncate(1);
        assert_eq!(content_beat(&s, 1.0, 60.0), 1.0); // one marker: the file at bpm
    }

    // clipStops' guards and its tick window (tick < 0 and tick >= length dropped), plus stretch.
    #[test]
    fn clip_stops_edges() {
        let mut song = Song::default();
        song.bpm = 120.0;
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::AudioClip;
        song.channels.push(ch);
        let mut c = Clip::default();
        c.kind = ClipKind::Audio;
        c.channel = 0;
        c.start = 100;
        c.length = 10;
        song.playlist.push(c.clone());
        // ticks are seconds * 2 * PPQ at 120 bpm
        let at = |tick: f64| tick / (2.0 * PPQ as f64);

        assert_eq!(clip_stops(&song, &song.playlist[0], &[at(3.0), at(10.0), at(9.4)]), vec![103, 109]);
        assert_eq!(clip_stops(&song, &song.playlist[0], &[at(-1.0)]), Vec::<i64>::new());
        // an offset moves the window: the first attacks fall before the clip
        song.playlist[0].offset = 5;
        assert_eq!(clip_stops(&song, &song.playlist[0], &[at(3.0), at(9.0)]), vec![104]);
        // stretch scales the tick, clamped to 0.01..100
        song.playlist[0].offset = 0;
        song.playlist[0].length = 10_000;
        song.playlist[0].stretch = 2.0;
        assert_eq!(clip_stops(&song, &song.playlist[0], &[at(3.0)]), vec![106]);
        song.playlist[0].stretch = 0.0; // clamped to 0.01
        assert_eq!(clip_stops(&song, &song.playlist[0], &[at(3.0)]), vec![100]);

        // non-audio, missing channel, empty length, a reversed clip and a reversed sampler have none
        let mut bad = song.playlist[0].clone();
        bad.kind = ClipKind::Pattern;
        assert!(clip_stops(&song, &bad, &[0.0]).is_empty());
        bad = song.playlist[0].clone();
        bad.channel = 9;
        assert!(clip_stops(&song, &bad, &[0.0]).is_empty());
        bad = song.playlist[0].clone();
        bad.length = 0;
        assert!(clip_stops(&song, &bad, &[0.0]).is_empty());
        bad = song.playlist[0].clone();
        bad.reversed = true;
        assert!(clip_stops(&song, &bad, &[0.0]).is_empty());
        song.channels[0].sampler.reverse = true;
        assert!(clip_stops(&song, &song.playlist[0], &[0.0]).is_empty());
    }

    // step's duplicate / direction-0 rules, extend's no-stop cases and Range::empty.
    #[test]
    fn step_and_extend_edges() {
        let s = [10, 20, 20, 30];
        assert_eq!(step(&[], 0, 1), None);
        assert_eq!(step(&s, 9, 1), Some(10));
        assert_eq!(step(&s, 10, 1), Some(20));
        assert_eq!(step(&s, 20, 1), Some(30)); // after every equal value
        assert_eq!(step(&s, 30, 1), None);
        assert_eq!(step(&s, 10, -1), None);
        assert_eq!(step(&s, 11, -1), Some(10));
        assert_eq!(step(&s, 20, -1), Some(10)); // before every equal value
        assert_eq!(step(&s, 20, 0), Some(10)); // direction 0 goes back
        assert_eq!(step(&s, 0, 0), None);

        let none = Range::default();
        assert_eq!(extend(none, 0, &[], 1), none);
        assert_eq!(extend(Range { from: 5, to: 5 }, 30, &s, 1), Range { from: 5, to: 5 });
        assert_eq!(extend(Range { from: 10, to: 20 }, 0, &s, 1), Range { from: 10, to: 30 });
        assert_eq!(extend(Range { from: 10, to: 20 }, 0, &s, -1), Range { from: 10, to: 20 });
        assert_eq!(extend(Range { from: 10, to: 20 }, 0, &s, 0), Range { from: 10, to: 20 });

        assert!(Range { from: 5, to: 5 }.empty());
        assert!(Range { from: 6, to: 5 }.empty());
        assert!(!Range { from: 4, to: 5 }.empty());
    }
}
