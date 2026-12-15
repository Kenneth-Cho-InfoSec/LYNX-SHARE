//! Non-drawing logic of `src/ui/LoopStarterWindow.cpp` (and the small `core/LoopStarter` helpers it calls).
//!
//! Ported: the category names, the one-shot category list, the current Loop Starter pattern and its channels,
//! the sample a category gets, the recent-sample memory, the dice's channel choice, the locked-channel rule,
//! the window's height, the change key and the info line. Opening the window and laying out/painting its JUCE
//! controls are the host's; the sample library, the random source and the pattern generator stay behind
//! [`Config`] and the caller's closures.

use lynx_core::song::{ChannelDef, InstrumentKind, Song};
use lynx_platform::i18n::tr;

/// The words a channel's category gets (FL's names, translated).
pub fn category_label(category: &str) -> String {
    const NAMES: [(&str, &str); 17] = [
        ("kick", "Kick"),
        ("sub kick", "Sub kick"),
        ("snare", "Snare"),
        ("ghost snare", "Ghost snare"),
        ("clap", "Clap"),
        ("rim", "Rim"),
        ("closed hat", "Closed hat"),
        ("open hat", "Open hat"),
        ("extra hat", "Extra hat"),
        ("ride", "Ride"),
        ("crash", "Crash"),
        ("cymbals", "Cymbals"),
        ("percussion", "Percussion"),
        ("shaker", "Shaker"),
        ("tom", "Tom"),
        ("hand drums", "Hand drums"),
        ("cowbell", "Cowbell"),
    ];
    NAMES
        .iter()
        .find(|(id, _)| *id == category)
        .map_or_else(|| category.to_string(), |(_, label)| tr(label))
}

/// The part of a genre's configuration [`categories_for`] reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Genre {
    pub id: String,
    pub label: String,
    /// the kit's categories and their weights, in the genre's order
    pub kit: Vec<(String, f64)>,
}

/// The part of `loopstarter::Config` the window reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub default_genre: String,
    pub genres: Vec<Genre>,
}

impl Config {
    pub fn find(&self, id: &str) -> Option<&Genre> {
        self.genres.iter().find(|g| g.id == id)
    }
}

/// The one-shot categories offered for a channel: the genre's kit first, then the usual ones.
pub fn categories_for(config: &Config, genre_id: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(genre) = config.find(genre_id) {
        for (category, _) in &genre.kit {
            if !out.contains(category) {
                out.push(category.clone());
            }
        }
    }
    for category in [
        "kick",
        "snare",
        "clap",
        "closed hat",
        "open hat",
        "percussion",
        "shaker",
        "rim",
        "tom",
        "ride",
        "crash",
    ] {
        if !out.iter().any(|c| c == category) {
            out.push(category.to_string());
        }
    }
    out
}

/// The current pattern when it is a Loop Starter pattern, else -1.
pub fn current_loop_pattern(song: &Song) -> i32 {
    let p = song.current_pattern;
    if p >= 0 && (p as usize) < song.patterns.len() && !song.patterns[p as usize].loop_starter_genre.is_empty() {
        p
    } else {
        -1
    }
}

/// The Loop Starter channels of a pattern.
pub fn channels_here(song: &Song, pattern: i32) -> Vec<i32> {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return Vec::new();
    }
    song.channels
        .iter()
        .enumerate()
        .filter(|(_, c)| c.loop_starter_pattern == pattern)
        .map(|(i, _)| i as i32)
        .collect()
}

/// A channel's Loop Starter genre (empty when it has none).
pub fn genre_of(song: &Song, channel: i32) -> String {
    if channel < 0 || channel as usize >= song.channels.size() {
        return String::new();
    }
    let p = song.channels[channel as usize].loop_starter_pattern;
    if p >= 0 && (p as usize) < song.patterns.len() {
        song.patterns[p as usize].loop_starter_genre.clone()
    } else {
        String::new()
    }
}

/// The built-in drum of a category (when no sample is picked).
pub fn builtin_drum_for(category: &str) -> InstrumentKind {
    match category {
        "kick" | "sub kick" => InstrumentKind::Kick,
        "snare" | "ghost snare" | "rim" => InstrumentKind::Snare,
        "clap" => InstrumentKind::Clap,
        _ => InstrumentKind::Hat,
    }
}

/// Gives a channel a sample (or the built-in drum) and the category's name.
pub fn apply_sample(channel: &mut ChannelDef, path: &str) {
    if path.is_empty() {
        channel.instrument = builtin_drum_for(&channel.loop_starter_category);
        channel.sample_path.clear();
    } else {
        channel.instrument = InstrumentKind::Sampler;
        channel.sample_path = path.to_string();
    }
    channel.name = category_label(&channel.loop_starter_category);
}

/// Remembers a sample, dropping the oldest beyond the configured block count.
pub fn remember_recent(recent: &mut Vec<String>, sample: &str, block_count: i32) {
    if !sample.is_empty() && !recent.iter().any(|s| s == sample) {
        recent.push(sample.to_string());
    }
    while recent.len() > block_count.max(0) as usize {
        recent.remove(0);
    }
}

/// The channels the dice re-roll: the selected ones when some (but not all) are selected, else all;
/// a single channel still counts as "all" so its locked state is honoured.
pub fn dice_channels(here: &[i32], selected: &[i32]) -> Vec<i32> {
    let mut chans = here.to_vec();
    let selected: Vec<i32> = selected.iter().copied().filter(|c| here.contains(c)).collect();
    if selected.len() > 1 && selected.len() < chans.len() {
        chans = selected;
    }
    if chans.len() == 1 {
        chans.push(-1);
    }
    chans
}

/// The channels [`apply_sample`] may change: Loop Starter channels, skipping locked ones when replacing
/// samples in more than one channel.
pub fn replace_targets(song: &Song, channels: &[i32]) -> Vec<i32> {
    channels
        .iter()
        .copied()
        .filter(|&ch| ch >= 0 && (ch as usize) < song.channels.size())
        .filter(|&ch| song.channels[ch as usize].loop_starter_pattern >= 0)
        .filter(|&ch| channels.len() <= 1 || !song.channels[ch as usize].loop_starter_locked)
        .collect()
}

/// The window's height for its rows.
pub fn ideal_height(rows: usize) -> i32 {
    10 + 24 + 8 + 26 + 6 + 20 + 4 + rows.max(2) as i32 * 29 + 40
}

/// What the window shows, compared to know when it must be rebuilt.
pub fn shown_key(song: &Song, pattern: i32) -> Vec<String> {
    let mut out = Vec::new();
    for ch in channels_here(song, pattern) {
        let c = &song.channels[ch as usize];
        out.push(format!(
            "{}{}{}{}",
            ch,
            c.name,
            c.loop_starter_category,
            if c.loop_starter_locked { "1" } else { "0" }
        ));
    }
    out.push(if pattern >= 0 && (pattern as usize) < song.patterns.len() {
        song.patterns[pattern as usize].loop_starter_genre.clone()
    } else {
        "-".to_string()
    });
    out.push((song.bpm as i32).to_string());
    out
}

/// The line above the rows: the pattern's name and tempo, or that this is not a Loop Starter pattern.
pub fn info_text(song: &Song, pattern: i32) -> String {
    if pattern >= 0 && (pattern as usize) < song.patterns.len() {
        format!(
            "{}  \u{b7}  {} BPM",
            song.patterns[pattern as usize].name,
            song.bpm.round() as i32
        )
    } else {
        tr("The current pattern is not a Loop Starter pattern.")
    }
}

/// The name of the next Loop Starter pattern ("Loop Starter #N", the first number no pattern uses).
pub fn next_pattern_name(song: &Song) -> String {
    let mut n = 1;
    loop {
        let name = format!("Loop Starter #{n}");
        if !song.patterns.iter().any(|p| p.name == name) {
            return name;
        }
        n += 1;
    }
}

/// A channel's row title ("Kit 1  Snare").
pub fn row_name(channel: &ChannelDef) -> String {
    format!("{}  {}", channel.loop_starter_slot, channel.name)
}

/// The row's tooltip: the sample's path, or that it is a built-in drum.
pub fn row_tooltip(channel: &ChannelDef) -> String {
    if channel.sample_path.is_empty() {
        tr("LYNX's built-in drum")
    } else {
        channel.sample_path.clone()
    }
}

/// The index of `value` in a combo box's items.
pub fn item_index(items: &[String], value: &str) -> Option<usize> {
    items.iter().position(|i| i == value)
}

/// What a Loop Starter channel menu item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelMenuAction {
    ReplaceSample,
    GenerateSteps,
    SetLocked(bool),
    SetCategory(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelMenuItem {
    pub label: String,
    pub ticked: bool,
    pub action: ChannelMenuAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelMenuEntry {
    Header(String),
    Item(ChannelMenuItem),
}

/// The "Loop Starter ›" submenu of a Loop Starter channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelMenu {
    pub title: String,
    pub entries: Vec<ChannelMenuEntry>,
}

/// "Loop Starter ›" for a Loop Starter channel's right-click menu (`None` for other channels):
/// Sound (replace sample, generate steps, locked), then the one-shot categories.
pub fn channel_menu(song: &Song, channel: i32, config: &Config) -> Option<ChannelMenu> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return None;
    }
    let c = &song.channels[channel as usize];
    if c.loop_starter_pattern < 0 {
        return None;
    }
    let item = |label: String, ticked: bool, action: ChannelMenuAction| {
        ChannelMenuEntry::Item(ChannelMenuItem { label, ticked, action })
    };
    let mut entries = vec![
        ChannelMenuEntry::Header(tr("Sound")),
        item(tr("Replace sample"), false, ChannelMenuAction::ReplaceSample),
        item(tr("Generate steps"), false, ChannelMenuAction::GenerateSteps),
        item(tr("Locked"), c.loop_starter_locked, ChannelMenuAction::SetLocked(!c.loop_starter_locked)),
        ChannelMenuEntry::Header(tr("One-shot category")),
    ];
    for category in categories_for(config, &genre_of(song, channel)) {
        entries.push(item(
            category_label(&category),
            category == c.loop_starter_category,
            ChannelMenuAction::SetCategory(category),
        ));
    }
    Some(ChannelMenu { title: tr("Loop Starter"), entries })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::pattern::Pattern;

    fn song_with_channels(patterns: usize, channels: &[ChannelDef]) -> Song {
        let mut song = Song::default();
        song.patterns = (0..patterns).map(|i| Pattern { name: format!("P{i}"), ..Default::default() }).collect();
        song.channels = lynx_core::cowvector::CowVector::from_slice(channels);
        song
    }

    fn channel(pattern: i32, category: &str) -> ChannelDef {
        ChannelDef {
            loop_starter_pattern: pattern,
            loop_starter_category: category.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn category_names() {
        assert_eq!(category_label("sub kick"), "Sub kick");
        assert_eq!(category_label("hand drums"), "Hand drums");
        assert_eq!(category_label("weird"), "weird");
    }

    #[test]
    fn categories_start_with_the_genre_kit() {
        let config = Config {
            default_genre: "trap".into(),
            genres: vec![Genre {
                id: "trap".into(),
                label: "Trap".into(),
                kit: vec![("snare".into(), 2.0), ("kick".into(), 1.0), ("snare".into(), 1.0)],
            }],
        };
        let categories = categories_for(&config, "trap");
        assert_eq!(&categories[..2], ["snare", "kick"]);
        assert!(categories.contains(&"clap".to_string()));
        assert_eq!(categories.iter().filter(|c| *c == "snare").count(), 1);
    }

    #[test]
    fn the_current_pattern_must_be_a_loop_starter_pattern() {
        let mut song = song_with_channels(2, &[]);
        song.current_pattern = 0;
        assert_eq!(current_loop_pattern(&song), -1);
        song.patterns[1].loop_starter_genre = "trap".into();
        song.current_pattern = 1;
        assert_eq!(current_loop_pattern(&song), 1);
        song.current_pattern = 9;
        assert_eq!(current_loop_pattern(&song), -1);
    }

    #[test]
    fn channels_and_genre_follow_the_pattern() {
        let mut song = song_with_channels(2, &[channel(1, "kick"), channel(-1, "snare"), channel(1, "hat")]);
        song.patterns[1].loop_starter_genre = "trap".into();
        assert_eq!(channels_here(&song, 1), vec![0, 2]);
        assert_eq!(channels_here(&song, -1), Vec::<i32>::new());
        assert_eq!(genre_of(&song, 2), "trap");
        assert_eq!(genre_of(&song, 1), "");
        assert_eq!(genre_of(&song, 99), "");
    }

    #[test]
    fn a_sample_or_the_builtin_drum() {
        let mut c = channel(0, "rim");
        apply_sample(&mut c, "/s/rim.wav");
        assert_eq!(c.instrument, InstrumentKind::Sampler);
        assert_eq!(c.sample_path, "/s/rim.wav");
        assert_eq!(c.name, "Rim");
        apply_sample(&mut c, "");
        assert_eq!(c.instrument, InstrumentKind::Snare);
        assert_eq!(c.sample_path, "");
        assert_eq!(builtin_drum_for("clap"), InstrumentKind::Clap);
        assert_eq!(builtin_drum_for("open hat"), InstrumentKind::Hat);
    }

    #[test]
    fn recent_samples_keep_the_last_few() {
        let mut recent = vec!["a".to_string()];
        remember_recent(&mut recent, "b", 2);
        remember_recent(&mut recent, "a", 2);
        assert_eq!(recent, ["a", "b"]);
        remember_recent(&mut recent, "c", 2);
        assert_eq!(recent, ["b", "c"]);
        remember_recent(&mut recent, "", 2);
        assert_eq!(recent, ["b", "c"]);
    }

    #[test]
    fn the_dice_choice() {
        assert_eq!(dice_channels(&[1, 2, 3], &[]), vec![1, 2, 3]);
        assert_eq!(dice_channels(&[1, 2, 3], &[2, 3]), vec![2, 3]);
        assert_eq!(dice_channels(&[1, 2, 3], &[2]), vec![1, 2, 3]);
        assert_eq!(dice_channels(&[1, 2, 3], &[2, 3, 9]), vec![2, 3]);
        assert_eq!(dice_channels(&[1], &[]), vec![1, -1]);
        assert_eq!(dice_channels(&[1], &[1]), vec![1, -1]);
    }

    #[test]
    fn locked_channels_stay_when_replacing_many() {
        let mut locked = channel(0, "kick");
        locked.loop_starter_locked = true;
        let song = song_with_channels(1, &[channel(0, "kick"), locked, channel(-1, "hat")]);
        assert_eq!(replace_targets(&song, &[0, 1, 2]), vec![0]);
        assert_eq!(replace_targets(&song, &[1]), vec![1]);
    }

    #[test]
    fn height_info_and_change_key() {
        assert_eq!(ideal_height(0), ideal_height(2));
        assert!(ideal_height(3) > ideal_height(2));
        let mut song = song_with_channels(1, &[channel(0, "kick")]);
        song.bpm = 128.9;
        song.patterns[0].name = "Loop Starter #1".into();
        song.patterns[0].loop_starter_genre = "trap".into();
        assert_eq!(info_text(&song, 0), "Loop Starter #1  \u{b7}  129 BPM");
        assert_eq!(info_text(&song, -1), tr("The current pattern is not a Loop Starter pattern."));
        let key = shown_key(&song, 0);
        assert_eq!(key.last().unwrap(), "128");
        assert_eq!(key[key.len() - 2], "trap");
        song.channels.edit()[0].loop_starter_locked = true;
        assert_ne!(shown_key(&song, 0), key);
    }

    #[test]
    fn pattern_names_skip_used_numbers() {
        let mut song = song_with_channels(0, &[]);
        assert_eq!(next_pattern_name(&song), "Loop Starter #1");
        song.patterns.push(Pattern { name: "Loop Starter #1".into(), ..Default::default() });
        song.patterns.push(Pattern { name: "Loop Starter #3".into(), ..Default::default() });
        assert_eq!(next_pattern_name(&song), "Loop Starter #2");
    }

    #[test]
    fn rows_and_combo_boxes() {
        let mut c = channel(0, "kick");
        c.loop_starter_slot = "Kit 1".into();
        c.name = "Kick".into();
        assert_eq!(row_name(&c), "Kit 1  Kick");
        assert_eq!(row_tooltip(&c), tr("LYNX's built-in drum"));
        c.sample_path = "/s/kick.wav".into();
        assert_eq!(row_tooltip(&c), "/s/kick.wav");
        let items = vec!["Any".to_string(), "Minor".to_string()];
        assert_eq!(item_index(&items, "Minor"), Some(1));
        assert_eq!(item_index(&items, "Major"), None);
    }

    #[test]
    fn starter_edges() {
        // no configured genre: the usual one-shot categories, once each
        let categories = categories_for(&Config::default(), "none");
        assert_eq!(categories.len(), 11);
        assert_eq!(categories[0], "kick");
        assert!(categories.contains(&"crash".to_string()));

        // a memory of no blocks keeps nothing
        let mut recent = vec!["a".to_string()];
        remember_recent(&mut recent, "b", 0);
        assert!(recent.is_empty());
        remember_recent(&mut recent, "c", -1);
        assert!(recent.is_empty());

        // no channels, or every one selected: all of them
        assert!(dice_channels(&[], &[]).is_empty());
        assert_eq!(dice_channels(&[1, 2], &[1, 2]), vec![1, 2]);

        // a single channel keeps its lock; a locked channel is skipped only when replacing many
        let mut locked = channel(0, "kick");
        locked.loop_starter_locked = true;
        let song = song_with_channels(1, &[channel(0, "kick"), locked]);
        assert_eq!(replace_targets(&song, &[1]), vec![1]);
        assert_eq!(replace_targets(&song, &[0, 1]), vec![0]);
        assert_eq!(replace_targets(&song, &[0, 99, -1]), vec![0]);

        assert_eq!(ideal_height(0), ideal_height(2));
        assert!(ideal_height(10) > ideal_height(2));
        assert_eq!(item_index(&[], "x"), None);

        // the first free number, even below a used one
        let mut song = song_with_channels(0, &[]);
        song.patterns.push(Pattern { name: "Loop Starter #2".into(), ..Default::default() });
        assert_eq!(next_pattern_name(&song), "Loop Starter #1");

        // a genre the config does not know still lists the usual categories
        let mut song = song_with_channels(1, &[channel(0, "clap")]);
        song.patterns[0].loop_starter_genre = "unknown".into();
        let menu = channel_menu(&song, 0, &Config::default()).unwrap();
        let items = menu.entries.iter().filter(|e| matches!(e, ChannelMenuEntry::Item(_))).count();
        assert_eq!(items, 3 + 11);
        let ticked: Vec<&str> = menu
            .entries
            .iter()
            .filter_map(|e| match e {
                ChannelMenuEntry::Item(i) if i.ticked => Some(i.label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ticked, ["Clap"]);
    }

    #[test]
    fn lookup_bounds() {
        let mut song = song_with_channels(2, &[channel(2, "kick"), channel(0, "hat")]);
        song.bpm = 120.4;
        // a current pattern outside the song
        song.current_pattern = -1;
        assert_eq!(current_loop_pattern(&song), -1);
        song.current_pattern = 2;
        assert_eq!(current_loop_pattern(&song), -1);
        // a pattern index outside the song has no channels
        assert!(channels_here(&song, 2).is_empty());
        assert_eq!(channels_here(&song, 0), vec![1]);
        // a channel whose pattern is outside the song has no genre
        assert_eq!(genre_of(&song, 0), "");
        // the change key of an out-of-range pattern: no rows, "-" and the tempo
        let key = shown_key(&song, 2);
        assert_eq!(key[key.len() - 2], "-");
        assert_eq!(key[key.len() - 1], "120");
        assert_eq!(info_text(&song, 2), tr("The current pattern is not a Loop Starter pattern."));
        // rows below two take two rows' height; a value twice in a combo box is at its first index
        assert_eq!(ideal_height(1), ideal_height(2));
        assert_eq!(item_index(&["a".to_string(), "b".to_string(), "a".to_string()], "a"), Some(0));
    }

    #[test]
    fn sample_and_menu_edges() {
        // no category: no name, the built-in drum's default
        let mut c = channel(0, "");
        apply_sample(&mut c, "");
        assert_eq!((c.instrument, c.name.as_str()), (InstrumentKind::Hat, ""));
        // a channel whose pattern is outside the song still gets the menu, with the usual categories
        let mut song = song_with_channels(2, &[channel(2, "unknown")]);
        let menu = channel_menu(&song, 0, &Config::default()).unwrap();
        let items: Vec<&ChannelMenuItem> = menu
            .entries
            .iter()
            .filter_map(|e| match e {
                ChannelMenuEntry::Item(i) => Some(i),
                _ => None,
            })
            .collect();
        assert_eq!(items.len(), 3 + 11);
        // no one-shot category is ticked when the channel's category is not listed
        assert!(items
            .iter()
            .filter(|i| matches!(i.action, ChannelMenuAction::SetCategory(_)))
            .all(|i| !i.ticked));
        // an unlocked channel's item locks it
        assert_eq!(items[2].action, ChannelMenuAction::SetLocked(true));
        song.channels.edit()[0].loop_starter_locked = true;
        let items = channel_menu(&song, 0, &Config::default()).unwrap().entries;
        assert!(items.iter().any(|e| matches!(e, ChannelMenuEntry::Item(i) if i.action == ChannelMenuAction::SetLocked(false))));
    }

    #[test]
    fn the_channel_menu() {
        let config = Config {
            default_genre: "trap".into(),
            genres: vec![Genre {
                id: "trap".into(),
                label: "Trap".into(),
                kit: vec![("snare".into(), 2.0), ("kick".into(), 1.0)],
            }],
        };
        let mut song = song_with_channels(1, &[channel(0, "kick"), channel(-1, "hat"), channel(0, "snare")]);
        song.patterns[0].loop_starter_genre = "trap".into();
        song.channels.edit()[0].loop_starter_locked = true;
        let menu = channel_menu(&song, 0, &config).unwrap();
        assert_eq!(menu.title, "Loop Starter");
        assert_eq!(menu.entries[0], ChannelMenuEntry::Header("Sound".into()));
        assert_eq!(
            menu.entries[1],
            ChannelMenuEntry::Item(ChannelMenuItem {
                label: "Replace sample".into(),
                ticked: false,
                action: ChannelMenuAction::ReplaceSample,
            })
        );
        assert_eq!(
            menu.entries[2],
            ChannelMenuEntry::Item(ChannelMenuItem {
                label: "Generate steps".into(),
                ticked: false,
                action: ChannelMenuAction::GenerateSteps,
            })
        );
        assert_eq!(
            menu.entries[3],
            ChannelMenuEntry::Item(ChannelMenuItem {
                label: "Locked".into(),
                ticked: true,
                action: ChannelMenuAction::SetLocked(false),
            })
        );
        assert_eq!(menu.entries[4], ChannelMenuEntry::Header("One-shot category".into()));
        // the genre's kit first, every category listed, only the channel's own ticked
        assert_eq!(
            menu.entries[5],
            ChannelMenuEntry::Item(ChannelMenuItem {
                label: "Snare".into(),
                ticked: false,
                action: ChannelMenuAction::SetCategory("snare".into()),
            })
        );
        let ticked: Vec<&str> = menu
            .entries
            .iter()
            .filter_map(|e| match e {
                ChannelMenuEntry::Item(i) if i.ticked => Some(i.label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ticked, ["Locked", "Kick"]);
        // not a Loop Starter channel, or no such channel: no submenu
        assert!(channel_menu(&song, 1, &config).is_none());
        assert!(channel_menu(&song, 9, &config).is_none());
        assert!(channel_menu(&song, -1, &config).is_none());
    }
}
