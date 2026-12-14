//! Port of `core/PluginMonitor.{h,cpp}` (`lynx::perfmon`): the sources of a song, the
//! smoothed/peak/average load per instrument and effect slot from the rack's accumulated
//! busy counters, the longest-call and spike counters, and FL's search + sort.

use std::collections::BTreeMap;

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::meter::MAX_MIXER_TRACKS;
use lynx_core::song::mixer::{EffectKind, MAX_EFFECT_SLOTS};
use lynx_core::song::Song;

pub const CHANNEL_KEYS: i32 = 1024;
pub const fn effect_key(track: i32, slot: i32) -> i32 {
    CHANNEL_KEYS + track * MAX_EFFECT_SLOTS as i32 + slot
}
pub const KEY_COUNT: usize = CHANNEL_KEYS as usize + MAX_MIXER_TRACKS as usize * MAX_EFFECT_SLOTS;

/// Something that is timed: a channel's instrument or an effect slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub key: i32,
    pub name: String,
    pub where_: String,
    pub plugin: bool,
    pub channel: i32,
    pub track: i32,
    pub slot: i32,
}

/// Every instrument and effect slot of the song. `instrument_name` names a built-in
/// instrument (default: the channel's name); `effect_name` names a built-in effect kind.
pub fn sources(
    song: &Song,
    instrument_name: Option<&dyn Fn(&lynx_core::song::channel::ChannelDef) -> String>,
    effect_name: &dyn Fn(EffectKind) -> String,
) -> Vec<Source> {
    let mut out = Vec::new();
    for (c, ch) in song.channels.iter().enumerate().take(CHANNEL_KEYS as usize) {
        let plugin = ch.instrument == InstrumentKind::Plugin;
        let name = if plugin && !ch.plugin.name.is_empty() {
            ch.plugin.name.clone()
        } else if let Some(f) = instrument_name {
            f(ch)
        } else {
            ch.name.clone()
        };
        out.push(Source {
            key: c as i32,
            name,
            where_: format!("Channel {}: {}", c + 1, ch.name),
            plugin,
            channel: c as i32,
            track: -1,
            slot: -1,
        });
    }
    for (t, track) in song.mixer.iter().enumerate().take(MAX_MIXER_TRACKS as usize) {
        let track_name = if t == 0 {
            "Master".to_owned()
        } else if track.name.is_empty() {
            format!("Insert {t}")
        } else {
            format!("Insert {t} ({})", track.name)
        };
        for (s, slot) in track.effects.iter().enumerate().take(MAX_EFFECT_SLOTS) {
            let is_plugin = slot.kind == EffectKind::Plugin;
            let name = if is_plugin && !slot.plugin.name.is_empty() {
                slot.plugin.name.clone()
            } else {
                effect_name(slot.kind)
            };
            out.push(Source {
                key: effect_key(t as i32, s as i32),
                name,
                where_: format!("{track_name} › slot {}", s + 1),
                plugin: is_plugin,
                channel: -1,
                track: t as i32,
                slot: s as i32,
            });
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub source: Source,
    pub current: f64,
    pub average: f64,
    pub peak: f64,
    pub longest_ms: f64,
    pub spikes: u64,
}

/// The per-call counters kept beside the busy time: `longest_ns[key]` the longest call since
/// the last update (taken by the caller), `spikes[key]` calls over half their audio, counted up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallStats {
    pub longest_ns: Vec<u32>,
    pub spikes: Vec<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Current,
    Average,
    Peak,
    Name,
    Longest,
    Spikes,
}

#[derive(Clone, Debug)]
struct Stat {
    source: Source,
    last_busy: u64,
    total_busy: u64,
    current: f64,
    peak: f64,
    longest_ns: u64,
    last_spikes: u64,
    spikes: u64,
    fresh: bool,
}

impl Default for Stat {
    fn default() -> Self {
        Self {
            source: Source::default(),
            last_busy: 0,
            total_busy: 0,
            current: 0.0,
            peak: 0.0,
            longest_ns: 0,
            last_spikes: 0,
            spikes: 0,
            fresh: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Monitor {
    stats: BTreeMap<i32, Stat>,
    last_audio: u64,
    last_wall: u64,
    total_audio: u64,
    started: bool,
    rack: f64,
    rack_max: f64,
}

impl Monitor {
    pub fn rack_current(&self) -> f64 {
        self.rack
    }
    pub fn rack_peak(&self) -> f64 {
        self.rack_max
    }

    pub fn reset(&mut self) {
        for s in self.stats.values_mut() {
            s.total_busy = 0;
            s.peak = 0.0;
            s.longest_ns = 0;
            s.spikes = 0;
        }
        self.total_audio = 0;
        self.rack_max = 0.0;
    }

    /// `busy[key]`, `audio_ns` and `wall_ns` are the rack's ever-growing counters; the first
    /// call only takes the starting point.
    pub fn update(&mut self, list: &[Source], busy: &[u64], audio_ns: u64, wall_ns: u64, calls: Option<&CallStats>) {
        let d_audio = if self.started && audio_ns >= self.last_audio { audio_ns - self.last_audio } else { 0 };
        let d_wall = if self.started && wall_ns >= self.last_wall { wall_ns - self.last_wall } else { 0 };
        self.last_audio = audio_ns;
        self.last_wall = wall_ns;

        let mut next: BTreeMap<i32, Stat> = BTreeMap::new();
        for source in list {
            let mut s = self
                .stats
                .get(&source.key)
                .filter(|old| old.source.name == source.name)
                .cloned()
                .unwrap_or_default();
            s.source = source.clone();
            let now = if source.key >= 0 && (source.key as usize) < busy.len() {
                busy[source.key as usize]
            } else {
                0
            };
            let at = source.key.max(0) as usize;
            let longest = calls.and_then(|c| c.longest_ns.get(at)).copied().unwrap_or(0) as u64;
            let spikes_now = calls.and_then(|c| c.spikes.get(at)).copied().unwrap_or(0);
            if s.fresh || !self.started || now < s.last_busy {
                s.fresh = false;
                s.last_busy = now;
                s.last_spikes = spikes_now;
                next.insert(source.key, s);
                continue;
            }
            if let Some(c) = calls {
                let _ = c;
                s.longest_ns = s.longest_ns.max(longest);
                if spikes_now >= s.last_spikes {
                    s.spikes += spikes_now - s.last_spikes;
                }
                s.last_spikes = spikes_now;
            }
            let d_busy = now - s.last_busy;
            s.last_busy = now;
            if d_audio > 0 {
                let load = 100.0 * d_busy as f64 / d_audio as f64;
                s.current = 0.5 * s.current + 0.5 * load;
                s.peak = s.peak.max(load);
                s.total_busy += d_busy;
            }
            next.insert(source.key, s);
        }
        self.stats = next;

        if d_audio > 0 {
            self.total_audio += d_audio;
            let load = 100.0 * d_wall as f64 / d_audio as f64;
            self.rack = 0.5 * self.rack + 0.5 * load;
            self.rack_max = self.rack_max.max(load);
        }
        self.started = true;
    }

    /// Rows matching every word of `find` (name or place, any case), sorted (highest first; name: A→Z).
    pub fn rows(&self, find: &str, sort: SortBy) -> Vec<Row> {
        let words: Vec<String> = find.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut out: Vec<Row> = self
            .stats
            .values()
            .filter(|s| {
                let text = format!("{} {}", s.source.name, s.source.where_).to_lowercase();
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .map(|s| Row {
                source: s.source.clone(),
                current: s.current,
                average: if self.total_audio > 0 {
                    100.0 * s.total_busy as f64 / self.total_audio as f64
                } else {
                    0.0
                },
                peak: s.peak,
                longest_ms: s.longest_ns as f64 * 1.0e-6,
                spikes: s.spikes,
            })
            .collect();
        out.sort_by(|a, b| match sort {
            SortBy::Average => b.average.total_cmp(&a.average),
            SortBy::Peak => b.peak.total_cmp(&a.peak),
            SortBy::Name => a.source.name.to_lowercase().cmp(&b.source.name.to_lowercase()),
            SortBy::Longest => b.longest_ms.total_cmp(&a.longest_ms),
            SortBy::Spikes => b.spikes.cmp(&a.spikes).then_with(|| b.longest_ms.total_cmp(&a.longest_ms)),
            SortBy::Current => b.current.total_cmp(&a.current),
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::mixer::{EffectSlot, MixerTrack};

    // The song model's vectors start empty; the C++ Song has fixed channel/track/slot arrays.
    fn sized_song(channels: usize, tracks: usize, slots: usize) -> Song {
        let mut song = Song::default();
        song.channels.resize(channels, ChannelDef::default());
        song.mixer.resize(tracks, MixerTrack::default());
        for t in 0..tracks {
            song.mixer[t].effects.resize(slots, EffectSlot::default());
        }
        song
    }

    fn src(key: i32, name: &str, plugin: bool) -> Source {
        Source { key, name: name.into(), where_: format!("at {key}"), plugin, channel: key, track: -1, slot: -1 }
    }

    #[test]
    fn first_update_only_takes_the_starting_point() {
        let mut m = Monitor::default();
        let list = vec![src(0, "Kick", false), src(1, "Serum", true)];
        m.update(&list, &[1_000, 2_000], 10_000, 10_000, None);
        let rows = m.rows("", SortBy::Current);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.current == 0.0 && r.average == 0.0));
        assert_eq!(m.rack_current(), 0.0);
    }

    #[test]
    fn loads_smooth_peak_and_average_over_audio_time() {
        let mut m = Monitor::default();
        let list = vec![src(0, "Kick", false), src(1, "Serum", true)];
        m.update(&list, &[0, 0], 0, 0, None);
        // 100 ms of audio; key0 busy 10 ms (10%), key1 busy 50 ms (50%); wall 20 ms (20%)
        m.update(&list, &[10_000_000, 50_000_000], 100_000_000, 20_000_000, None);
        let rows = m.rows("", SortBy::Current);
        assert_eq!(rows[0].source.name, "Serum"); // highest current first
        assert_eq!(rows[0].current, 25.0); // smoothed: 0.5*0 + 0.5*50
        assert_eq!(rows[0].peak, 50.0);
        assert_eq!(rows[0].average, 50.0);
        assert_eq!(rows[1].current, 5.0);
        assert_eq!(m.rack_current(), 10.0);
        assert_eq!(m.rack_peak(), 20.0);
        // a second identical interval: current converges halfway again
        m.update(&list, &[20_000_000, 100_000_000], 200_000_000, 40_000_000, None);
        let rows = m.rows("serum", SortBy::Name);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].current, 37.5);
        assert_eq!(rows[0].average, 50.0);
    }

    #[test]
    fn longest_and_spikes_accumulate_and_reset() {
        let mut m = Monitor::default();
        let list = vec![src(0, "Kick", false)];
        m.update(&list, &[0], 0, 0, None);
        let calls = CallStats { longest_ns: vec![2_500_000], spikes: vec![3] };
        m.update(&list, &[1_000], 100_000, 100_000, Some(&calls));
        // a later update with a shorter longest call keeps the max; spikes counted up by delta
        let calls = CallStats { longest_ns: vec![100], spikes: vec![5] };
        m.update(&list, &[2_000], 200_000, 200_000, Some(&calls));
        let rows = m.rows("", SortBy::Longest);
        assert_eq!(rows[0].longest_ms, 2.5);
        assert_eq!(rows[0].spikes, 5);
        m.reset();
        let rows = m.rows("", SortBy::Current);
        assert_eq!(rows[0].longest_ms, 0.0);
        assert_eq!(rows[0].spikes, 0);
        assert_eq!(rows[0].average, 0.0);
        assert_eq!(rows[0].peak, 0.0);
        assert_eq!(m.rack_peak(), 0.0);
    }

    #[test]
    fn renamed_or_replaced_sources_lose_history_and_find_matches_words() {
        let mut m = Monitor::default();
        m.update(&[src(0, "Old", false)], &[0], 0, 0, None);
        m.update(&[src(0, "Old", false)], &[10], 100, 100, None);
        // renamed in place: history starts again (first call only takes the point)
        m.update(&[src(0, "New", false)], &[20], 200, 200, None);
        let rows = m.rows("at 0", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].average, 0.0);
        assert!(m.rows("missing word", SortBy::Current).is_empty());
        assert_eq!(m.rows("", SortBy::Name)[0].source.name, "New");
    }

    #[test]
    fn sources_from_a_song() {
        let mut song = sized_song(3, 2, 1);
        song.channels[0].name = "Kick ch".into();
        song.channels[0].plugin.name = "Serum".into();
        song.channels[0].instrument = InstrumentKind::Plugin;
        song.mixer[0].effects[0].kind = EffectKind::Plugin;
        song.mixer[0].effects[0].plugin.name = "LimiterFX".into();
        song.mixer[1].name = "Vox".into();
        song.mixer[1].effects[0].kind = EffectKind::Compressor;
        let list = sources(&song, None, &|k| format!("{k:?}"));
        assert_eq!(list[0].name, "Serum");
        assert_eq!(list[0].where_, "Channel 1: Kick ch");
        assert!(list[0].plugin);
        let master = list.iter().find(|s| s.track == 0).unwrap();
        assert_eq!(master.name, "LimiterFX");
        assert_eq!(master.key, effect_key(0, 0));
        assert_eq!(master.where_, "Master › slot 1");
        let vox = list.iter().find(|s| s.track == 1).unwrap();
        assert_eq!(vox.name, "Compressor");
        assert_eq!(vox.where_, "Insert 1 (Vox) › slot 1");
        assert!(!vox.plugin);
        assert_eq!(KEY_COUNT, CHANNEL_KEYS as usize + MAX_MIXER_TRACKS as usize * MAX_EFFECT_SLOTS);
    }

    // tests/Perf190ofTests.inc: perf190of_monitor_longest_and_spikes
    #[test]
    fn perf190of_monitor_longest_and_spikes() {
        let mut song = sized_song(3, 1, 1);
        song.channels[2].instrument = InstrumentKind::Plugin;
        song.channels[2].plugin.name = "Heavy Synth".into();
        let list = sources(&song, None, &|k| format!("{k:?}"));
        let mut m = Monitor::default();
        let mut busy = vec![0u64; KEY_COUNT];
        let mut calls = CallStats {
            longest_ns: vec![0u32; KEY_COUNT],
            spikes: vec![0u64; KEY_COUNT],
        };
        calls.spikes[2] = 7; // counted before the monitor opened: not shown
        m.update(&list, &busy, 0, 0, Some(&calls));
        busy[2] = 30_000_000;
        calls.longest_ns[2] = 4_500_000;
        calls.spikes[2] = 9; // two more spikes
        calls.longest_ns[0] = 200_000;
        m.update(&list, &busy, 100_000_000, 40_000_000, Some(&calls));
        let rows = m.rows("", SortBy::Spikes);
        assert!(!rows.is_empty());
        assert_eq!(rows[0].source.channel, 2);
        assert_eq!(rows[0].spikes, 2);
        assert!((rows[0].longest_ms - 4.5).abs() < 1e-9);

        // the longest call stays the highest since the reset; spikes add up
        calls.longest_ns[2] = 1_000_000;
        calls.spikes[2] = 10;
        m.update(&list, &busy, 200_000_000, 80_000_000, Some(&calls));
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 3);
        assert!((rows[0].longest_ms - 4.5).abs() < 1e-9);
        let rows = m.rows("", SortBy::Longest);
        assert_eq!(rows[0].source.channel, 2);
        assert_eq!(rows[1].source.channel, 0);
        assert!((rows[1].longest_ms - 0.2).abs() < 1e-9);

        // reset: both start again from the next update
        m.reset();
        calls.longest_ns[2] = 2_000_000;
        calls.spikes[2] = 11;
        m.update(&list, &busy, 300_000_000, 90_000_000, Some(&calls));
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 1);
        assert!((rows[0].longest_ms - 2.0).abs() < 1e-9);

        // an update without the call counters (older callers) keeps them
        m.update(&list, &busy, 400_000_000, 90_000_000, None);
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 1);
        assert!((rows[0].longest_ms - 2.0).abs() < 1e-9);
    }

    // tests/DialogsTests84.inc: perfmon_sources_loads_and_find
    #[test]
    fn perfmon_sources_loads_and_find() {
        use lynx_core::song::channel::PluginRef;

        let mut song = Song::default();
        song.channels.resize(5, ChannelDef::default());
        song.channels[0].name = "Kick".into();
        song.channels[4].instrument = InstrumentKind::Plugin;
        song.channels[4].plugin.name = "Serum".into();
        song.mixer.resize(4, MixerTrack::default());
        song.mixer[0].effects.push(EffectSlot {
            kind: EffectKind::Plugin,
            plugin: PluginRef { name: "Limiter".into(), ..Default::default() },
            ..Default::default()
        });
        song.mixer[3].effects.push(EffectSlot {
            kind: EffectKind::Plugin,
            plugin: PluginRef { name: "Pro-Q".into(), ..Default::default() },
            ..Default::default()
        });
        let list = sources(&song, Some(&|c| format!("Built-in {}", c.name)), &|k| format!("{k:?}"));
        assert_eq!(list.len(), 5 + 2); // + the Master limiter and Pro-Q
        assert_eq!((list[0].name.as_str(), list[0].channel, list[0].plugin), ("Built-in Kick", 0, false));
        assert_eq!((list[4].name.as_str(), list[4].plugin), ("Serum", true));
        let proq = list.last().unwrap();
        assert_eq!((proq.name.as_str(), proq.track, proq.slot), ("Pro-Q", 3, 0));
        assert_eq!(proq.key, effect_key(3, 0));
        assert!(proq.plugin);

        let mut m = Monitor::default();
        let mut busy = vec![0u64; KEY_COUNT];
        m.update(&list, &busy, 0, 0, None); // starting point
        busy[4] = 50_000_000; // Serum: 50 ms for 100 ms of audio = 50 %
        busy[effect_key(3, 0) as usize] = 10_000_000;
        m.update(&list, &busy, 100_000_000, 70_000_000, None);
        let rows = m.rows("", SortBy::Current);
        assert_eq!(rows.len(), list.len());
        assert_eq!(rows[0].source.name, "Serum");
        assert!((rows[0].current - 25.0).abs() < 1e-9);
        assert!((rows[0].peak - 50.0).abs() < 1e-9);
        assert!((rows[0].average - 50.0).abs() < 1e-9);
        assert!((m.rack_peak() - 70.0).abs() < 1e-9);

        busy[4] += 50_000_000;
        m.update(&list, &busy, 200_000_000, 140_000_000, None);
        let rows = m.rows("serum", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert!((rows[0].current - 37.5).abs() < 1e-9);
        assert!((rows[0].average - 50.0).abs() < 1e-9);
        assert_eq!(m.rows("insert 3 pro", SortBy::Current).len(), 1);
        assert!(m.rows("nothing like this", SortBy::Current).is_empty());

        m.reset();
        busy[4] += 10_000_000;
        m.update(&list, &busy, 300_000_000, 150_000_000, None);
        let rows = m.rows("serum", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert!((rows[0].peak - 10.0).abs() < 1e-9);
        assert!((rows[0].average - 10.0).abs() < 1e-9);

        // something else in the same slot starts with a fresh history
        let mut other = list.clone();
        other[4].name = "Vital".into();
        busy[4] += 90_000_000;
        m.update(&other, &busy, 400_000_000, 160_000_000, None);
        let rows = m.rows("vital", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].peak, rows[0].current), (0.0, 0.0));
        let sorted = m.rows("", SortBy::Name);
        assert!(sorted.first().unwrap().source.name < sorted.last().unwrap().source.name);
    }

    #[test]
    fn new_source_after_start_takes_baseline_first() {
        let mut m = Monitor::default();
        m.update(&[src(0, "Kick", false)], &[0], 0, 0, None);
        m.update(&[src(0, "Kick", false)], &[10], 100, 100, None);
        // A newly added source at key 1 with pre-existing busy=50 must take 50 as its baseline.
        m.update(&[src(0, "Kick", false), src(1, "New", true)], &[20, 50], 200, 200, None);
        let rows = m.rows("New", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].current, 0.0);
        assert_eq!(rows[0].average, 0.0);
    }
}
