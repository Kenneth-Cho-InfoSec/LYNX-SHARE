//! Port of `src/core/PluginMonitor.{h,cpp}`: the Plugin performance monitor's logic — what each instrument and
//! effect slot costs, as a share of the real time it had (100% = one core fully busy for that audio), from the
//! rack's own counters. The window that shows it lives in the UI crates.

use std::collections::BTreeMap;

use lynx_core::song::meter::MAX_MIXER_TRACKS;
use lynx_core::song::{ChannelDef, EffectKind, InstrumentKind, Song, MAX_EFFECT_SLOTS};

pub const CHANNEL_KEYS: i32 = 1024;
pub const fn effect_key(track: i32, slot: i32) -> i32 {
    CHANNEL_KEYS + track * MAX_EFFECT_SLOTS as i32 + slot
}
pub const KEY_COUNT: i32 = CHANNEL_KEYS + MAX_MIXER_TRACKS * MAX_EFFECT_SLOTS as i32;

/// Something that is timed: a channel's instrument or an effect slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub key: i32,
    pub name: String,  // the plugin / instrument / effect
    pub where_: String, // "Channel: Kick", "Insert 3 > slot 2"
    pub plugin: bool,  // a third-party plugin (VST3/CLAP)
    pub channel: i32,
    pub track: i32,
    pub slot: i32, // where it is (channel, or insert + slot); -1 = absent
}

/// Every instrument and effect slot of the song. `instrument_name` names a built-in instrument (default: the
/// channel's name); plugins show their own name.
pub fn sources(song: &Song) -> Vec<Source> {
    sources_named(song, &|c: &ChannelDef| c.name.clone())
}

pub fn sources_named(song: &Song, instrument_name: &dyn Fn(&ChannelDef) -> String) -> Vec<Source> {
    let mut out = Vec::new();
    for (c, ch) in song.channels.iter().enumerate() {
        if c as i32 >= CHANNEL_KEYS {
            break;
        }
        let plugin = ch.instrument == InstrumentKind::Plugin;
        let name = if plugin && !ch.plugin.name.is_empty() {
            ch.plugin.name.clone()
        } else {
            instrument_name(ch)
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

    for (t, track) in song.mixer.iter().enumerate() {
        if t as i32 >= MAX_MIXER_TRACKS {
            break;
        }
        let track_name = if t == 0 {
            "Master".to_string()
        } else if track.name.is_empty() {
            format!("Insert {t}")
        } else {
            format!("Insert {t} ({})", track.name)
        };
        for (s, slot) in track.effects.iter().enumerate() {
            if s >= MAX_EFFECT_SLOTS {
                break;
            }
            let is_plugin = slot.kind == EffectKind::Plugin;
            let name = if is_plugin && !slot.plugin.name.is_empty() {
                slot.plugin.name.clone()
            } else {
                lynx_effect_registry::effect_name(slot.kind).to_string()
            };
            out.push(Source {
                key: effect_key(t as i32, s as i32),
                name,
                where_: format!("{track_name} > slot {}", s + 1),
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
    pub current: f64, // % of real time, smoothed
    pub average: f64, // since the last reset
    pub peak: f64,    // highest `current` since the last reset
    pub longest_ms: f64,
    pub spikes: u64,
}

/// The per-call counters the rack keeps besides the busy time: `longest_ns[key]` the longest call since the last
/// update (taken), `spikes[key]` the calls over half their audio (counted up).
#[derive(Clone, Debug, Default)]
pub struct CallStats {
    pub longest_ns: Vec<u32>,
    pub spikes: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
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
    spikes: u64, // (round 190of)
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

/// The accumulator behind the monitor window: fed the rack's ever-growing counters, it smooths, peaks and
/// averages each source's share of real time.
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
    pub fn new() -> Self {
        Self::default()
    }

    /// `busy_ns[key]`, `audio_ns` and `wall_ns` are the rack's accumulated counters (ever-growing); the first
    /// call only takes the starting point.
    pub fn update(&mut self, list: &[Source], busy: &[u64], audio_ns: u64, wall_ns: u64, calls: Option<&CallStats>) {
        let d_audio = if self.started && audio_ns >= self.last_audio { audio_ns - self.last_audio } else { 0 };
        let d_wall = if self.started && wall_ns >= self.last_wall { wall_ns - self.last_wall } else { 0 };
        self.last_audio = audio_ns;
        self.last_wall = wall_ns;

        let mut next: BTreeMap<i32, Stat> = BTreeMap::new();
        for source in list {
            let mut s = match self.stats.get(&source.key) {
                // the same thing in the same place: keep its history
                Some(old) if old.source.name == source.name => old.clone(),
                _ => Stat::default(),
            };
            s.source = source.clone();

            let now = if source.key >= 0 && (source.key as usize) < busy.len() { busy[source.key as usize] } else { 0 };
            // round 190of: the longest call since the last update, and the spikes counted up since the start
            let at = source.key.max(0) as usize;
            let longest = calls.map_or(0, |c| c.longest_ns.get(at).copied().unwrap_or(0) as u64);
            let spikes_now = calls.map_or(0, |c| c.spikes.get(at).copied().unwrap_or(0));
            if s.fresh || !self.started || now < s.last_busy {
                s.fresh = false;
                s.last_busy = now;
                s.last_spikes = spikes_now;
                next.insert(source.key, s);
                continue;
            }
            if let Some(_) = calls {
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
                s.current = 0.5 * s.current + 0.5 * load; // light smoothing, still reacts within a second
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

    /// Averages and peaks start again from the next update.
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

    /// Rows matching every word of `find` (name or place, any case), sorted (highest first; name: A→Z).
    pub fn rows(&self, find: &str, sort: SortBy) -> Vec<Row> {
        let words: Vec<String> = find.to_lowercase().split_whitespace().map(|w| w.to_string()).collect();
        let mut out: Vec<Row> = Vec::new();
        for s in self.stats.values() {
            let text = format!("{} {}", s.source.name, s.source.where_).to_lowercase();
            if !words.iter().all(|w| text.contains(w.as_str())) {
                continue;
            }
            out.push(Row {
                source: s.source.clone(),
                current: s.current,
                peak: s.peak,
                average: if self.total_audio > 0 { 100.0 * s.total_busy as f64 / self.total_audio as f64 } else { 0.0 },
                longest_ms: s.longest_ns as f64 * 1.0e-6,
                spikes: s.spikes,
            });
        }
        out.sort_by(|a, b| {
            let ord = match sort {
                SortBy::Average => b.average.partial_cmp(&a.average).unwrap(),
                SortBy::Peak => b.peak.partial_cmp(&a.peak).unwrap(),
                SortBy::Name => a.source.name.to_lowercase().cmp(&b.source.name.to_lowercase()),
                SortBy::Longest => b.longest_ms.partial_cmp(&a.longest_ms).unwrap(),
                SortBy::Spikes => b.spikes.cmp(&a.spikes).then(b.longest_ms.partial_cmp(&a.longest_ms).unwrap()),
                SortBy::Current => b.current.partial_cmp(&a.current).unwrap(),
            };
            ord.then_with(|| a.source.key.cmp(&b.source.key))
        });
        out
    }

    /// The whole rack, % of real time.
    pub fn rack_current(&self) -> f64 {
        self.rack
    }
    pub fn rack_peak(&self) -> f64 {
        self.rack_max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    // tests/Perf190ofTests.inc: perf190of_monitor_longest_and_spikes
    #[test]
    fn longest_and_spikes_columns() {
        let mut song = Song::make_default();
        song.channels.edit()[2].instrument = InstrumentKind::Plugin;
        song.channels.edit()[2].plugin.name = "Heavy Synth".to_string();
        let list = sources(&song);
        assert_eq!(list[2].where_, "Channel 3: Hat");
        assert!(list[2].plugin);
        let master = list.iter().find(|s| s.track == 0).expect("a Master slot");
        assert_eq!(master.where_, "Master > slot 1");

        let mut m = Monitor::new();
        let mut busy = vec![0u64; KEY_COUNT as usize];
        let mut calls = CallStats { longest_ns: vec![0; KEY_COUNT as usize], spikes: vec![0; KEY_COUNT as usize] };
        calls.spikes[2] = 7; // (counted before the monitor opened: not shown)
        m.update(&list, &busy, 0, 0, Some(&calls)); // starting point
        busy[2] = 30_000_000;
        calls.longest_ns[2] = 4_500_000; // one call of 4.5 ms
        calls.spikes[2] = 9; // two more spikes
        calls.longest_ns[0] = 200_000;
        m.update(&list, &busy, 100_000_000, 40_000_000, Some(&calls));
        let rows = m.rows("", SortBy::Spikes);
        assert!(!rows.is_empty() && rows[0].source.channel == 2 && rows[0].spikes == 2 && approx(rows[0].longest_ms, 4.5));
        // the longest call stays the highest since the reset; spikes add up
        calls.longest_ns[2] = 1_000_000;
        calls.spikes[2] = 10;
        m.update(&list, &busy, 200_000_000, 80_000_000, Some(&calls));
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 3);
        assert!(approx(rows[0].longest_ms, 4.5));
        let rows = m.rows("", SortBy::Longest);
        assert_eq!(rows[0].source.channel, 2);
        assert_eq!(rows[1].source.channel, 0);
        assert!(approx(rows[1].longest_ms, 0.2));
        // reset: both start again from the next update
        m.reset();
        calls.longest_ns[2] = 2_000_000;
        calls.spikes[2] = 11;
        m.update(&list, &busy, 300_000_000, 90_000_000, Some(&calls));
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 1);
        assert!(approx(rows[0].longest_ms, 2.0));
        // an update without the call counters (older callers) keeps them
        m.update(&list, &busy, 400_000_000, 90_000_000, None);
        let rows = m.rows("heavy", SortBy::Current);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spikes, 1);
        assert!(approx(rows[0].longest_ms, 2.0));
    }

    #[test]
    fn loads_smooth_and_average() {
        let song = Song::make_default();
        let list = sources(&song);
        let mut m = Monitor::new();
        let mut busy = vec![0u64; KEY_COUNT as usize];
        m.update(&list, &busy, 0, 0, None);
        busy[0] = 50_000_000; // half of the audio time
        m.update(&list, &busy, 100_000_000, 200_000_000, None);
        let rows = m.rows("", SortBy::Current);
        let kick = rows.iter().find(|r| r.source.channel == 0).unwrap();
        assert!(approx(kick.current, 25.0), "{}", kick.current); // smoothed: half of 50 %
        assert!(approx(kick.peak, 50.0));
        assert!(approx(kick.average, 50.0));
        assert!(approx(m.rack_current(), 100.0)); // wall ran at twice the audio
        assert!(approx(m.rack_peak(), 200.0));
        // a renamed source starts fresh (its history is not kept)
        let mut renamed = list.clone();
        renamed[0].name = "Other".to_string();
        m.update(&renamed, &busy, 200_000_000, 300_000_000, None);
        let rows = m.rows("other", SortBy::Current);
        assert!(approx(rows[0].current, 0.0));
    }
}
