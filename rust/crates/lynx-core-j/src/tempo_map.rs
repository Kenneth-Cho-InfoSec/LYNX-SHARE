//! The tempo map for the video player's clock. Port of `videotrack::TempoMap` in
//! `src/core/VideoTrack.h` / `.cpp` (the rest of VideoTrack lives in `lynx_core::song::video`).

use lynx_core::song::{
    automation::AutomationTargetKind, meter::{PPQ, TICKS_PER_STEP}, project::PlayMode, tempomap, Song,
};

// Song ticks ↔ seconds with the song's tempo automation, tabulated in the same 1/16 steps as
// `Song::seconds_for_ticks` up to `max_seconds` (linear past it at the last tempo); constant tempo:
// no table.
#[derive(Clone, Debug)]
pub struct TempoMap {
    seconds_per_tick: f64,
    step_starts: Vec<f64>,
}

impl Default for TempoMap {
    fn default() -> Self {
        Self { seconds_per_tick: 60.0 / (130.0 * PPQ as f64), step_starts: Vec::new() }
    }
}

impl TempoMap {
    pub fn new(song: &Song, max_seconds: f64) -> Self {
        let mut map = TempoMap { seconds_per_tick: 60.0 / (song.bpm.max(1.0) * PPQ as f64), step_starts: Vec::new() };
        let has_tempo = song.mode == PlayMode::Song
            && song.automations.iter().any(|a| a.target.kind == AutomationTargetKind::Tempo);
        if !has_tempo {
            return map;
        }
        let step = TICKS_PER_STEP;
        let clips = tempomap::tempo_clips(song);
        let mut at = 0.0;
        map.step_starts.push(0.0);
        let mut t = 0i64;
        while at <= max_seconds && map.step_starts.len() < 4_000_000 {
            map.seconds_per_tick =
                60.0 / (tempomap::tempo_at_in(song, &clips, t as f64).max(1.0) * PPQ as f64);
            at += map.seconds_per_tick * step as f64;
            map.step_starts.push(at);
            t += step;
        }
        map
    }

    pub fn ticks(&self, s: f64) -> f64 {
        if s <= 0.0 {
            return 0.0;
        }
        if self.step_starts.len() < 2 {
            return s / self.seconds_per_tick;
        }
        let step = TICKS_PER_STEP as f64;
        if s >= *self.step_starts.last().unwrap() {
            return (self.step_starts.len() - 1) as f64 * step
                + (s - self.step_starts.last().unwrap()) / self.seconds_per_tick;
        }
        let k = self.step_starts.partition_point(|&x| x <= s) - 1;
        let span = self.step_starts[k + 1] - self.step_starts[k];
        ((k as f64) + if span > 0.0 { (s - self.step_starts[k]) / span } else { 0.0 }) * step
    }

    pub fn seconds(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if self.step_starts.len() < 2 {
            return t * self.seconds_per_tick;
        }
        let step = TICKS_PER_STEP as f64;
        let k = (t / step) as usize;
        if k + 1 >= self.step_starts.len() {
            return *self.step_starts.last().unwrap()
                + (t - (self.step_starts.len() - 1) as f64 * step) * self.seconds_per_tick;
        }
        self.step_starts[k]
            + (self.step_starts[k + 1] - self.step_starts[k]) * (t / step - k as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::{
        automation::{Automation, AutomationPoint}, clip::{Clip, ClipKind}, video::videotrack,
    };

    #[test]
    fn tempo_map_agrees_with_seconds_for_ticks() {
        let mut song = Song::make_default();
        song.bpm = 100.0;
        let flat = TempoMap::new(&song, 60.0);
        assert!((flat.ticks(3.0) - 5.0 * PPQ as f64).abs() < 1e-6);
        assert!((flat.seconds(5.0 * PPQ as f64) - 3.0).abs() < 1e-9);

        // with tempo automation: the map agrees with Song::seconds_for_ticks and inverts itself
        song.mode = PlayMode::Song;
        let mut a = Automation::default();
        a.target.kind = AutomationTargetKind::Tempo;
        a.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.2, ..Default::default() },
            AutomationPoint { tick: PPQ * 32, value: 0.8, ..Default::default() },
        ]);
        song.automations.push(a);
        let mut c = Clip::default();
        c.kind = ClipKind::Automation;
        c.automation = 0;
        c.start = 0;
        c.length = PPQ * 32;
        song.playlist.push(c);

        let map = TempoMap::new(&song, 120.0);
        for ticks in [0i64, PPQ * 3, PPQ * 17 + 5, PPQ * 40] {
            let s = song.seconds_for_ticks(ticks);
            assert!((map.seconds(ticks as f64) - s).abs() < 1e-6, "seconds at {ticks}");
            assert!((map.ticks(s) - ticks as f64).abs() < 1e-3, "ticks at {ticks}");
            assert!((videotrack::ticks_for_seconds(&song, s) - ticks as f64).abs() < 1e-3, "ticksForSeconds at {ticks}");
        }
    }

    #[test]
    fn tempo_map_edges() {
        // the default map: 130 bpm
        let d = TempoMap::default();
        let spt = 60.0 / (130.0 * PPQ as f64);
        assert!((d.ticks(2.0) - 2.0 / spt).abs() < 1e-9);
        assert!((d.seconds(2.0 * PPQ as f64) - 2.0 * PPQ as f64 * spt).abs() < 1e-9);
        assert_eq!((d.ticks(0.0), d.ticks(-1.0)), (0.0, 0.0));
        assert_eq!((d.seconds(0.0), d.seconds(-1.0)), (0.0, 0.0));

        // constant tempo: no table, and the bpm is clamped at 1
        let mut song = Song::make_default();
        song.bpm = 0.0;
        let m = TempoMap::new(&song, 10.0);
        assert!(m.step_starts.is_empty());
        assert!((m.ticks(60.0) - PPQ as f64).abs() < 1e-9);
        assert!((m.seconds(PPQ as f64) - 60.0).abs() < 1e-9);
        assert_eq!((m.ticks(-2.0), m.seconds(-2.0)), (0.0, 0.0));

        // with tempo automation: the table runs one step past max_seconds, then extrapolates
        let mut song = Song::make_default();
        song.bpm = 100.0;
        song.mode = PlayMode::Song;
        let mut a = Automation::default();
        a.target.kind = AutomationTargetKind::Tempo;
        a.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.2, ..Default::default() },
            AutomationPoint { tick: PPQ * 32, value: 0.8, ..Default::default() },
        ]);
        song.automations.push(a);
        let mut c = Clip::default();
        c.kind = ClipKind::Automation;
        c.automation = 0;
        c.start = 0;
        c.length = PPQ * 32;
        song.playlist.push(c);

        let max = 0.5;
        let m = TempoMap::new(&song, max);
        let step = TICKS_PER_STEP as f64;
        let n = m.step_starts.len();
        assert!(n >= 2);
        assert_eq!(m.step_starts[0], 0.0);
        assert!(m.step_starts.windows(2).all(|w| w[1] > w[0])); // increasing
        assert!(m.step_starts[n - 2] <= max && max < m.step_starts[n - 1]); // one step past max
        let last = m.step_starts[n - 1];
        // at the last step: the table's edge; past it: linear with the last tempo
        assert!((m.ticks(last) - (n - 1) as f64 * step).abs() < 1e-6);
        let spt = m.seconds_per_tick;
        assert!((m.ticks(last + 0.3) - ((n - 1) as f64 * step + 0.3 / spt)).abs() < 1e-6);
        assert!((m.seconds((n + 2) as f64 * step) - (last + 3.0 * step * spt)).abs() < 1e-6);
        // inside a step: the interpolated table
        let k = 3;
        let g = m.step_starts[k] + (m.step_starts[k + 1] - m.step_starts[k]) * 0.25;
        assert!((m.ticks(g) - (k as f64 + 0.25) * step).abs() < 1e-6);
        assert!((m.seconds((k as f64 + 0.25) * step) - g).abs() < 1e-6);
        // and the two invert each other over the table
        for i in 0..20 {
            let t = i as f64 / 19.0 * (n - 1) as f64 * step;
            let s = m.seconds(t);
            assert!((m.ticks(s) - t).abs() < 1e-3, "tick {t}");
        }
    }
}
