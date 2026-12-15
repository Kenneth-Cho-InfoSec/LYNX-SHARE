//! Port of the song-side rules of `src/ui/LoopStarterWindow.cpp`: the one-shot category names and list, which channels
//! a Loop Starter pattern has, which ones a dice / steps action touches, the recent-sample window, and the row set.
//!
//! The panel, its widgets and the sample library are the host's; the generation itself (`core/LoopStarter.h`) is a
//! core model of another crate. The channels and patterns are `lynx-core`'s real `Song` / `ChannelDef` / `Pattern`.

use lynx_core::song::{ChannelDef, InstrumentKind, Song};

/// The kit's one-shot categories in FL's order, after the genre's own.
pub const FALLBACK_CATEGORIES: [&str; 11] = [
    "kick", "snare", "clap", "closed hat", "open hat", "percussion", "shaker", "rim", "tom", "ride", "crash",
];

/// The shown name of a one-shot category (the category itself when it has no name).
pub fn category_label(category: &str) -> &str {
    match category {
        "kick" => "Kick",
        "sub kick" => "Sub kick",
        "snare" => "Snare",
        "ghost snare" => "Ghost snare",
        "clap" => "Clap",
        "rim" => "Rim",
        "closed hat" => "Closed hat",
        "open hat" => "Open hat",
        "extra hat" => "Extra hat",
        "ride" => "Ride",
        "crash" => "Crash",
        "cymbals" => "Cymbals",
        "percussion" => "Percussion",
        "shaker" => "Shaker",
        "tom" => "Tom",
        "hand drums" => "Hand drums",
        "cowbell" => "Cowbell",
        other => other,
    }
}

/// The one-shot categories offered for a channel: the genre's kit, then the rest of the usual ones.
pub fn categories_for(genre_kit: &[String]) -> Vec<String> {
    let mut out: Vec<String> = genre_kit.to_vec();
    for c in FALLBACK_CATEGORIES {
        if !out.iter().any(|x| x == c) {
            out.push(c.to_string());
        }
    }
    out
}

/// The genre of the pattern a channel belongs to (`""` when none).
pub fn genre_of(song: &Song, channel: i32) -> &str {
    let Some(c) = usize::try_from(channel).ok().and_then(|i| song.channels.vec().get(i)) else {
        return "";
    };
    let p = c.loop_starter_pattern;
    if p < 0 {
        return "";
    }
    song.patterns.get(p as usize).map(|p| p.loop_starter_genre.as_str()).unwrap_or("")
}

/// Sets a channel's sample: an empty path is the built-in drum of the category, else a sampler; the name is the
/// category's label.
pub fn apply_sample(channel: &mut ChannelDef, path: &str, category: &str, builtin_drum: InstrumentKind) {
    if path.is_empty() {
        channel.instrument = builtin_drum;
        channel.sample_path.clear();
    } else {
        channel.instrument = InstrumentKind::Sampler;
        channel.sample_path = path.to_string();
    }
    channel.name = category_label(category).to_string();
}

/// The pattern the channels of the loop belong to: the current pattern when it is a Loop Starter one, else -1.
pub fn current_loop_pattern(song: &Song) -> i32 {
    let p = song.current_pattern;
    if p >= 0 && song.patterns.get(p as usize).is_some_and(|p| !p.loop_starter_genre.is_empty()) {
        p
    } else {
        -1
    }
}

/// The channels of a Loop Starter pattern.
pub fn channels_here(song: &Song, pattern: i32) -> Vec<i32> {
    if pattern < 0 {
        return Vec::new();
    }
    song.channels
        .iter()
        .enumerate()
        .filter(|(_, c)| c.loop_starter_pattern == pattern)
        .map(|(i, _)| i as i32)
        .collect()
}

/// Which channels a "replace samples" / "generate steps" action touches: Loop Starter channels, and when several are
/// asked for, the locked ones keep their sample.
pub fn replace_candidates(song: &Song, requested: &[i32], several: bool) -> Vec<i32> {
    requested
        .iter()
        .copied()
        .filter(|&ch| {
            ch >= 0 && song.channels.vec().get(ch as usize).is_some_and(|c| {
                c.loop_starter_pattern >= 0 && !(several && c.loop_starter_locked)
            })
        })
        .collect()
}

/// A channel's recent samples: newest last, at most `block` of them, no repeats.
pub fn recent_push(recent: &mut Vec<String>, path: &str, block: usize) {
    if !path.is_empty() && !recent.iter().any(|p| p == path) {
        recent.push(path.to_string());
    }
    while recent.len() > block {
        recent.remove(0);
    }
}

/// One step-generation job: a channel and its pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Job {
    pub channel: i32,
    pub pattern: i32,
}

/// The channels whose steps can be generated (a channel with a real pattern).
pub fn generate_jobs(song: &Song, channels: &[i32]) -> Vec<Job> {
    channels
        .iter()
        .copied()
        .filter_map(|ch| {
            let c = song.channels.vec().get(ch as usize)?;
            (ch >= 0 && c.loop_starter_pattern >= 0 && (c.loop_starter_pattern as usize) < song.patterns.len())
                .then_some(Job { channel: ch, pattern: c.loop_starter_pattern })
        })
        .collect()
}

/// Whether a category can be set on a channel (it is a Loop Starter channel).
pub fn can_set_category(song: &Song, channel: i32) -> bool {
    channel >= 0 && song.channels.vec().get(channel as usize).is_some_and(|c| c.loop_starter_pattern >= 0)
}

/// The dice's channels: the selected ones among the loop's, else every channel of the loop.
pub fn dice_selection(here: &[i32], selected: &[i32]) -> Vec<i32> {
    let chosen: Vec<i32> = here.iter().copied().filter(|c| selected.contains(c)).collect();
    if chosen.is_empty() { here.to_vec() } else { chosen }
}

/// The selected genre id, or the default.
pub fn selected_genre(index: Option<usize>, ids: &[String], default: &str) -> String {
    index
        .and_then(|i| ids.get(i))
        .cloned()
        .unwrap_or_else(|| default.to_string())
}

/// The panel's ideal height for `rows` channel rows.
pub fn ideal_height(rows: usize) -> i32 {
    10 + 24 + 8 + 26 + 6 + 20 + 4 + rows.max(2) as i32 * 29 + 40
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loop_song() -> Song {
        let mut song = Song::make_default();
        song.patterns.push(lynx_core::song::pattern::Pattern { loop_starter_genre: "techno".into(), ..Default::default() });
        let p = (song.patterns.len() - 1) as i32;
        song.current_pattern = p;
        for (i, c) in song.channels.edit().iter_mut().enumerate() {
            c.loop_starter_pattern = if i < 2 { p } else { -1 };
            c.loop_starter_category = if i == 0 { "kick".into() } else { "snare".into() };
            c.loop_starter_locked = i == 1;
        }
        song
    }

    #[test]
    fn categories() {
        assert_eq!(category_label("kick"), "Kick");
        assert_eq!(category_label("weird"), "weird");
        let list = categories_for(&["kick".to_string(), "cowbell".to_string()]);
        assert_eq!(list[0], "kick");
        assert_eq!(list[1], "cowbell");
        assert_eq!(list.iter().filter(|c| *c == "kick").count(), 1);
        assert!(list.contains(&"snare".to_string()));
    }

    #[test]
    fn channels_and_patterns() {
        let song = loop_song();
        assert_eq!(genre_of(&song, 0), "techno");
        assert_eq!(genre_of(&song, 3), "");
        assert_eq!(genre_of(&song, -1), "");
        let p = current_loop_pattern(&song);
        assert_eq!(p, song.current_pattern);
        assert!(p >= 0);
        assert_eq!(channels_here(&song, p), vec![0, 1]);
        assert_eq!(channels_here(&song, -1), Vec::<i32>::new());
        // several asked: the locked one is left; one alone replaces it
        assert_eq!(replace_candidates(&song, &[0, 1, 2], true), vec![0]);
        assert_eq!(replace_candidates(&song, &[0, 1], false), vec![0, 1]);
        assert_eq!(replace_candidates(&song, &[-1, 99], false), Vec::<i32>::new());
        assert_eq!(generate_jobs(&song, &[0, 1, 2]).len(), 2);
        assert!(can_set_category(&song, 1));
        assert!(!can_set_category(&song, 2));
        assert_eq!(dice_selection(&[0, 1], &[1]), vec![1]);
        assert_eq!(dice_selection(&[0, 1], &[5]), vec![0, 1]);
    }

    #[test]
    fn samples_and_rows() {
        let mut c = ChannelDef::default();
        apply_sample(&mut c, "a.wav", "snare", InstrumentKind::Kick);
        assert_eq!(c.instrument, InstrumentKind::Sampler);
        assert_eq!(c.sample_path, "a.wav");
        assert_eq!(c.name, "Snare");
        apply_sample(&mut c, "", "kick", InstrumentKind::Kick);
        assert_eq!(c.instrument, InstrumentKind::Kick);
        assert!(c.sample_path.is_empty());
        assert_eq!(c.name, "Kick");

        let mut recent = vec!["a".to_string(), "b".to_string()];
        recent_push(&mut recent, "c", 2);
        assert_eq!(recent, vec!["b", "c"]);
        recent_push(&mut recent, "c", 2);
        assert_eq!(recent, vec!["b", "c"]);
        recent_push(&mut recent, "", 2);
        assert_eq!(recent, vec!["b", "c"]);

        assert_eq!(ideal_height(0), 138 + 2 * 29);
        assert_eq!(ideal_height(3), 138 + 3 * 29);
        assert_eq!(selected_genre(Some(1), &["a".into(), "b".into()], "a"), "b");
        assert_eq!(selected_genre(None, &[], "a"), "a");
    }

    /// `categoriesFor`: the genre's kit in its own order (repeats and all), then every fallback category not
    /// already there.
    #[test]
    fn the_genre_kit_comes_first_then_the_missing_fallbacks() {
        let kit = vec!["snare".to_string(), "cowbell".to_string(), "snare".to_string()];
        let list = categories_for(&kit);
        assert_eq!(&list[..kit.len()], &kit[..]);
        for c in FALLBACK_CATEGORIES {
            let wanted = kit.iter().filter(|k| k.as_str() == c).count() + usize::from(!kit.iter().any(|k| k == c));
            assert_eq!(list.iter().filter(|x| x.as_str() == c).count(), wanted, "{c}");
        }
        assert!(list.iter().all(|c| kit.contains(c) || FALLBACK_CATEGORIES.contains(&c.as_str())));
        for c in FALLBACK_CATEGORIES {
            assert!(!category_label(c).is_empty());
        }
        assert_eq!(category_label("mystery"), "mystery");
    }

    /// `recentPush`: at most `block` paths, no repeats, newest last, empty paths ignored.
    #[test]
    fn recent_samples_stay_bounded_unique_and_newest_last() {
        let mut recent = Vec::new();
        for p in ["a", "b", "a", "c", "d", "b"] {
            recent_push(&mut recent, p, 3);
            assert!(recent.len() <= 3);
            let mut sorted = recent.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(sorted.len(), recent.len());
        }
        assert_eq!(recent, vec!["b", "c", "d"]);
        recent_push(&mut recent, "", 3);
        assert_eq!(recent, vec!["b", "c", "d"]);
        recent_push(&mut recent, "e", 1);
        assert_eq!(recent, vec!["e"]);
        recent_push(&mut recent, "f", 0);
        assert!(recent.is_empty());
    }

    /// The selection rules: the dice takes the selected ones among the loop's, else all of them; a replace of
    /// several channels leaves the locked ones; a job needs a channel whose pattern exists.
    #[test]
    fn selections_stay_inside_the_loop_and_respect_locks() {
        let mut song = loop_song();
        let p = current_loop_pattern(&song);
        assert_eq!(dice_selection(&[0, 1], &[1, 9]), vec![1]);
        assert_eq!(dice_selection(&[0, 1], &[9]), vec![0, 1]);
        assert_eq!(dice_selection(&[], &[1]), Vec::<i32>::new());

        assert_eq!(replace_candidates(&song, &[1, 0], true), vec![0]);
        assert_eq!(replace_candidates(&song, &[1, 0], false), vec![1, 0]);
        // a channel of no loop, or none at all, is never touched
        song.channels.edit()[2].loop_starter_pattern = -1;
        assert_eq!(replace_candidates(&song, &[2, -1, 99], false), Vec::<i32>::new());

        assert_eq!(generate_jobs(&song, &[1, 0, 2]).len(), 2);
        song.channels.edit()[0].loop_starter_pattern = song.patterns.len() as i32;
        assert!(generate_jobs(&song, &[0]).is_empty());
        assert!(can_set_category(&song, 1) && !can_set_category(&song, 2));
        assert_eq!(channels_here(&song, p), vec![1]);
        assert!(channels_here(&song, -1).is_empty());
    }

    /// Lookups of a missing channel or pattern give nothing; the panel's height has a two-row floor.
    #[test]
    fn missing_channels_and_patterns_and_the_height_floor() {
        let mut song = loop_song();
        assert_eq!(genre_of(&song, -1), "");
        assert_eq!(genre_of(&song, 99), "");
        song.channels.edit()[0].loop_starter_pattern = 999;
        assert_eq!(genre_of(&song, 0), "");
        song.current_pattern = 999;
        assert_eq!(current_loop_pattern(&song), -1);
        song.current_pattern = 0;
        if song.patterns[0].loop_starter_genre.is_empty() {
            assert_eq!(current_loop_pattern(&song), -1);
        }

        assert_eq!(ideal_height(0), ideal_height(1));
        assert_eq!(ideal_height(1), ideal_height(2));
        assert_eq!(ideal_height(3), ideal_height(2) + 29);
        assert_eq!(selected_genre(Some(9), &["a".into()], "d"), "d");
    }
}
