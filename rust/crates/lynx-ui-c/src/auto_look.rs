//! Port of `src/core/AutoLook.h` and `src/ui/AutoLookEditor.cpp`: the name rules that colour and icon Playlist tracks,
//! mixer tracks and channels (matching, following a rename, applying to the project, the settings text), and the
//! editor's row model, rule edits and layout. The widgets are host glue over [`Paint`].

use crate::render::{Paint, Rect};
use crate::track_icons::{fl_index_of, Icon};
use lynx_core::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Match {
    #[default]
    Contains,
    StartsWith,
    Is,
}

pub const MATCHES: [Match; 3] = [Match::Contains, Match::StartsWith, Match::Is];

pub const PLAYLIST_TRACKS: i32 = 1;
pub const MIXER_TRACKS: i32 = 2;
pub const CHANNELS: i32 = 4;
pub const EVERYTHING: i32 = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// what the name is compared with (case does not matter; spaces at the ends dropped)
    pub text: String,
    pub match_: Match,
    /// 0xFFRRGGBB; 0 = the rule leaves the colour alone
    pub colour: u32,
    /// FL's icon index; -1 = leaves the icon alone, 0 = no icon
    pub icon: i32,
    /// Target bits
    pub targets: i32,
}

impl Default for Rule {
    fn default() -> Self {
        Self { text: String::new(), match_: Match::Contains, colour: 0, icon: -1, targets: EVERYTHING }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub on: bool,
    pub list: Vec<Rule>,
}

impl Rules {
    pub fn active(&self) -> bool {
        self.on && !self.list.is_empty()
    }
}

pub fn folded(s: &str) -> String {
    s.trim_matches([' ', '\t']).to_ascii_lowercase()
}

pub fn matches(rule: &Rule, name: &str) -> bool {
    let text = folded(&rule.text);
    let n = folded(name);
    if text.is_empty() || n.is_empty() {
        return false;
    }
    match rule.match_ {
        Match::Is => n == text,
        Match::StartsWith => n.starts_with(&text),
        Match::Contains => n.contains(&text),
    }
}

/// The first rule for `target` that matches `name` (the list's order decides).
pub fn find<'a>(rules: &'a Rules, name: &str, target: i32) -> Option<&'a Rule> {
    rules.list.iter().find(|r| (r.targets & target) != 0 && matches(r, name))
}

/// What the rules apply to: the names before an edit.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub tracks: Vec<String>,
    pub mixer: Vec<String>,
    pub channels: Vec<String>,
    pub taken: bool,
}

pub fn names(song: &Song, rules: &Rules) -> Names {
    let mut n = Names::default();
    if !rules.active() {
        return n;
    }
    n.taken = true;
    n.tracks = song.playlist_tracks.iter().map(|t| t.name.clone()).collect();
    n.mixer = song.mixer.iter().map(|m| m.name.clone()).collect();
    n.channels = song.channels.iter().map(|c| c.name.clone()).collect();
    n
}

trait LookItem {
    fn name(&self) -> &str;
    fn colour(&self) -> u32;
    fn set_colour(&mut self, c: u32);
    fn icon(&self) -> i32;
    fn set_icon(&mut self, i: i32);
}

macro_rules! look_item {
    ($t:ty) => {
        impl LookItem for $t {
            fn name(&self) -> &str {
                &self.name
            }
            fn colour(&self) -> u32 {
                self.colour
            }
            fn set_colour(&mut self, c: u32) {
                self.colour = c;
            }
            fn icon(&self) -> i32 {
                self.icon
            }
            fn set_icon(&mut self, i: i32) {
                self.icon = i;
            }
        }
    };
}
look_item!(lynx_core::song::playlist::PlaylistTrack);
look_item!(lynx_core::song::mixer::MixerTrack);
look_item!(lynx_core::song::channel::ChannelDef);

fn give(item: &mut impl LookItem, rule: &Rule) -> bool {
    let mut changed = false;
    if rule.colour != 0 && item.colour() != rule.colour {
        item.set_colour(rule.colour);
        changed = true;
    }
    if rule.icon >= 0 && item.icon() != rule.icon {
        item.set_icon(rule.icon);
        changed = true;
    }
    changed
}

fn follow_items<T: LookItem>(items: &mut [T], before: &[String], rules: &Rules, target: i32, first: usize) -> i32 {
    let mut changed = 0;
    for k in first..items.len() {
        let name = items[k].name().to_string();
        if name.is_empty() || (k < before.len() && before[k] == name) {
            continue;
        }
        let now = items.iter().filter(|i| i.name() == name).count();
        let was = before.iter().filter(|b| **b == name).count();
        if now <= was {
            continue;
        }
        if let Some(rule) = find(rules, &name, target) {
            let rule = rule.clone();
            if give(&mut items[k], &rule) {
                changed += 1;
            }
        }
    }
    changed
}

/// After an edit: every item whose name the edit gave it takes the colour and icon of the first matching rule.
pub fn follow(song: &mut Song, before: &Names, rules: &Rules) -> i32 {
    if !before.taken || !rules.active() {
        return 0;
    }
    let mut changed = follow_items(&mut song.playlist_tracks, &before.tracks, rules, PLAYLIST_TRACKS, 0);
    changed += follow_items(song.mixer.edit(), &before.mixer, rules, MIXER_TRACKS, 1); // not the Master
    changed += follow_items(song.channels.edit(), &before.channels, rules, CHANNELS, 0);
    changed
}

/// "Apply to this project": every named item that a rule matches takes its colour and icon.
pub fn apply_all(song: &mut Song, rules: &Rules) -> i32 {
    if rules.list.is_empty() {
        return 0;
    }
    let mut changed = 0;
    for t in &mut song.playlist_tracks {
        if let Some(rule) = find(rules, &t.name, PLAYLIST_TRACKS).cloned() {
            if give(t, &rule) {
                changed += 1;
            }
        }
    }
    for m in song.mixer.edit().iter_mut().skip(1) {
        if let Some(rule) = find(rules, &m.name, MIXER_TRACKS).cloned() {
            if give(m, &rule) {
                changed += 1;
            }
        }
    }
    for c in song.channels.edit().iter_mut() {
        if let Some(rule) = find(rules, &c.name, CHANNELS).cloned() {
            if give(c, &rule) {
                changed += 1;
            }
        }
    }
    changed
}

/// The rules as text (the settings file).
pub fn to_text(rules: &Rules) -> String {
    let mut out = format!("lynx-auto-look 1\non {}\n", i32::from(rules.on));
    for r in &rules.list {
        let colour = if r.colour != 0 { format!("{:08X}", r.colour) } else { "-".into() };
        let icon = if r.icon >= 0 { r.icon.to_string() } else { "-".into() };
        out.push_str(&format!("{} {} {} {} {}\n", r.match_ as i32, colour, icon, r.targets, r.text));
    }
    out
}

pub fn from_text(text: &str) -> Rules {
    let mut rules = Rules::default();
    let mut lines = text.lines();
    match lines.next() {
        Some(first) if first.starts_with("lynx-auto-look") => {}
        _ => return rules,
    }
    for line in lines {
        if let Some(rest) = line.strip_prefix("on ") {
            rules.on = rest.starts_with('1');
            continue;
        }
        let mut fields = line.splitn(5, ' ');
        let (Some(match_), Some(colour), Some(icon), Some(targets)) = (fields.next(), fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let Ok(match_) = match_.parse::<i32>() else { continue };
        let Ok(targets) = targets.parse::<i32>() else { continue };
        let r = Rule {
            match_: match match_.clamp(0, 2) {
                1 => Match::StartsWith,
                2 => Match::Is,
                _ => Match::Contains,
            },
            colour: if colour == "-" { 0 } else { u32::from_str_radix(colour, 16).unwrap_or(0) },
            icon: if icon == "-" { -1 } else { icon.parse::<i32>().unwrap_or(0).max(0) },
            targets: targets.clamp(1, EVERYTHING),
            text: fields.next().unwrap_or("").to_string(),
        };
        if !folded(&r.text).is_empty() {
            rules.list.push(r);
        }
    }
    rules
}

/// The targets' words ("Everything", or "Tracks, Mixer, Channels").
pub fn targets_text(targets: i32) -> String {
    if targets == EVERYTHING {
        return "Everything".into();
    }
    let mut parts = Vec::new();
    if targets & PLAYLIST_TRACKS != 0 {
        parts.push("Tracks");
    }
    if targets & MIXER_TRACKS != 0 {
        parts.push("Mixer");
    }
    if targets & CHANNELS != 0 {
        parts.push("Channels");
    }
    parts.join(", ")
}

pub fn match_name(m: Match) -> &'static str {
    match m {
        Match::Contains => "Name contains",
        Match::StartsWith => "Name starts with",
        Match::Is => "Name is",
    }
}

// --- the editor -------------------------------------------------------------------------------------------------------

pub const ROW_HEIGHT: i32 = 30;
pub const GAP: i32 = 6;
pub const NOTE_INDENT: i32 = 27;

#[derive(Clone, Copy, Debug, Default)]
pub struct RowLayout {
    pub row: Rect,
    pub match_box: Rect,
    pub text: Rect,
    pub colour: Rect,
    pub icon: Rect,
    pub targets: Rect,
    pub move_up: Rect,
    pub move_down: Rect,
    pub remove: Rect,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub enable: Rect,
    pub note: Rect,
    pub rows_follow: bool,
    pub add: Rect,
    pub apply: Rect,
    pub status: Rect,
}

/// The editor's model: the rules it edits, the rows it lays out and the status line.
#[derive(Clone, Debug, Default)]
pub struct AutoLookEditor {
    pub rules: Rules,
    pub rows: Vec<RowLayout>,
    pub status: String,
}

impl AutoLookEditor {
    pub fn new(rules: Rules) -> Self {
        Self { rules, rows: Vec::new(), status: String::new() }
    }

    pub fn row_count(&self) -> usize {
        self.rules.list.len()
    }

    /// `Add rule`: a new rule with LYNX's own defaults, and the switch on.
    pub fn add_rule(&mut self) {
        self.rules.list.push(Rule {
            text: "Kick".into(),
            colour: 0xff3a6fd8,
            icon: fl_index_of(Icon::Kick),
            ..Rule::default()
        });
        self.rules.on = true;
    }

    /// Moves a rule up (-1) or down (+1); the first matching rule wins, so the order matters. Returns the new index.
    pub fn move_rule(&mut self, index: i32, by: i32) -> Option<i32> {
        let to = index + by;
        if index < 0 || to < 0 || index as usize >= self.rules.list.len() || to as usize >= self.rules.list.len() {
            return None;
        }
        self.rules.list.swap(index as usize, to as usize);
        Some(to)
    }

    pub fn remove_rule(&mut self, index: i32) -> bool {
        if index < 0 || index as usize >= self.rules.list.len() {
            return false;
        }
        self.rules.list.remove(index as usize);
        true
    }

    pub fn set_text(&mut self, index: i32, text: &str) {
        if let Some(r) = usize::try_from(index).ok().and_then(|i| self.rules.list.get_mut(i)) {
            r.text = text.into();
        }
    }

    pub fn set_match(&mut self, index: i32, m: Match) {
        if let Some(r) = usize::try_from(index).ok().and_then(|i| self.rules.list.get_mut(i)) {
            r.match_ = m;
        }
    }

    pub fn set_colour(&mut self, index: i32, colour: u32) {
        if let Some(r) = usize::try_from(index).ok().and_then(|i| self.rules.list.get_mut(i)) {
            r.colour = colour;
        }
    }

    pub fn set_icon(&mut self, index: i32, icon: i32) {
        if let Some(r) = usize::try_from(index).ok().and_then(|i| self.rules.list.get_mut(i)) {
            r.icon = icon;
        }
    }

    /// The targets menu: flips one bit, never leaving none set.
    pub fn toggle_target(&mut self, index: i32, bit: i32) {
        if let Some(r) = usize::try_from(index).ok().and_then(|i| self.rules.list.get_mut(i)) {
            let next = r.targets ^ bit;
            if next != 0 {
                r.targets = next;
            }
        }
    }

    /// "Apply to this project": one pass over the song, reporting how many items changed.
    pub fn apply_to(&mut self, song: &mut Song) -> i32 {
        let changed = apply_all(song, &self.rules);
        self.status = if changed == 1 { "1 item changed".into() } else { format!("{changed} items changed") };
        changed
    }

    /// The note wraps at this width: 2 lines at least, 15 px each.
    pub fn note_height(&self, width: i32, lines: i32) -> i32 {
        let _ = width;
        4 + 15 * lines.max(2)
    }

    pub fn height_for(&self, width: i32, note_lines: i32) -> i32 {
        26 + self.note_height(width, note_lines) + self.rules.list.len() as i32 * (ROW_HEIGHT + GAP) + 30 + 4
    }

    /// `resized()`: the switch, the note, one row per rule and the buttons. `rows_follow` is true when the row count
    /// changed (the page lays itself out again).
    pub fn resize(&mut self, width: i32, height: i32, note_lines: i32) -> Layout {
        let rows_follow = self.rows.len() != self.rules.list.len();
        let mut r = Rect::new(0, 0, width, height);
        let mut l = Layout { rows_follow, ..Layout::default() };
        l.enable = r.remove_from_top(26);
        l.note = r.remove_from_top(self.note_height(width, note_lines));
        l.note.x += NOTE_INDENT;
        l.note.w = (l.note.w - NOTE_INDENT).max(0);
        self.rows.clear();
        for _ in 0..self.rules.list.len() {
            let mut line = r.remove_from_top(ROW_HEIGHT);
            r.remove_from_top(GAP);
            let mut row = RowLayout { row: line, ..RowLayout::default() };
            row.match_box = line.remove_from_left(150);
            line.remove_from_left(6);
            row.remove = line.remove_from_right(ROW_HEIGHT);
            line.remove_from_right(4);
            row.move_down = line.remove_from_right(22);
            line.remove_from_right(2);
            row.move_up = line.remove_from_right(22);
            line.remove_from_right(6);
            row.targets = line.remove_from_right(130);
            line.remove_from_right(6);
            row.icon = line.remove_from_right(ROW_HEIGHT);
            line.remove_from_right(4);
            row.colour = line.remove_from_right(ROW_HEIGHT);
            line.remove_from_right(6);
            row.text = line;
            self.rows.push(row);
        }
        let mut buttons = r.remove_from_top(30);
        l.add = buttons.remove_from_left(120);
        buttons.remove_from_left(8);
        l.apply = buttons.remove_from_left(180);
        buttons.remove_from_left(10);
        l.status = buttons;
        l
    }

    /// The row's swatch: a colour, or the icon button (icon 0: "None").
    pub fn row_colour(&self, index: usize) -> u32 {
        self.rules.list.get(index).map_or(0, |r| r.colour)
    }

    pub fn row_icon(&self, index: usize) -> i32 {
        self.rules.list.get(index).map_or(-1, |r| r.icon)
    }

    pub fn can_move_up(&self, index: usize) -> bool {
        index > 0
    }

    pub fn can_move_down(&self, index: usize) -> bool {
        index + 1 < self.rules.list.len()
    }

    /// `paintButton` of a rule's colour swatch: the colour, or a dashed outline for none.
    pub fn paint_swatch(&self, index: usize, r: Rect, p: &mut impl Paint, bg3: u32, border_strong: u32, text_disabled: u32) {
        let inner = r.reduced(2, 2);
        p.fill_rounded_rect(inner, 3.0, bg3);
        match self.row_colour(index) {
            0 => {
                p.stroke_rounded_rect(r.reduced(4, 4), 2.0, text_disabled);
            }
            c => p.fill_rounded_rect(r.reduced(4, 4), 2.0, c),
        }
        p.stroke_rounded_rect(inner, 3.0, border_strong);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::playlist::PlaylistTrack;

    fn rules() -> Rules {
        Rules {
            on: true,
            list: vec![
                Rule { text: "kick".into(), match_: Match::Contains, colour: 0xff3a6fd8, icon: 7, targets: EVERYTHING },
                Rule { text: "REC".into(), match_: Match::StartsWith, colour: 0, icon: 33, targets: EVERYTHING },
                Rule { text: "Bass".into(), match_: Match::Is, colour: 0xffc04040, icon: -1, targets: CHANNELS },
            ],
        }
    }

    #[test]
    fn matching_folds_case_and_spaces() {
        let r = rules();
        assert!(matches(&r.list[0], "  Big KICK 2 "));
        assert!(!matches(&r.list[0], "Kic"));
        assert!(matches(&r.list[1], "rec vox"));
        assert!(!matches(&r.list[1], "Vox REC"));
        assert!(matches(&r.list[2], "bass"));
        assert!(!matches(&r.list[2], "Bass 2"));
        assert!(!matches(&Rule::default(), "anything"), "an empty text matches nothing");
    }

    #[test]
    fn follow_colours_only_new_names() {
        let rules = rules();
        let mut song = Song::make_default();
        song.playlist_tracks.resize(6, PlaylistTrack::default());
        let before = names(&song, &rules);
        song.playlist_tracks[2].name = "Kick".into();
        song.mixer[4].name = "REC 1".into();
        assert_eq!(follow(&mut song, &before, &rules), 2);
        assert_eq!(song.playlist_tracks[2].colour, 0xff3a6fd8);
        assert_eq!(song.playlist_tracks[2].icon, 7);
        assert_eq!(song.mixer[4].icon, 33);
        assert_eq!(song.mixer[4].colour, 0);

        // the user's own colour afterwards stays; a track inserted above shifts names without renaming
        song.playlist_tracks[2].colour = 0xff20a050;
        let before = names(&song, &rules);
        song.playlist_tracks.insert(0, PlaylistTrack::default());
        assert_eq!(follow(&mut song, &before, &rules), 0);
        assert_eq!(song.playlist_tracks[3].colour, 0xff20a050);

        // a channel rule does not touch a track of that name
        let before = names(&song, &rules);
        song.channels.resize(2, ChannelDef::default());
        song.channels[1].name = "Bass".into();
        song.playlist_tracks[4].name = "Bass".into();
        follow(&mut song, &before, &rules);
        assert_eq!(song.channels[1].colour, 0xffc04040);
        assert_eq!(song.playlist_tracks[4].colour, 0);

        // rules off
        let off = Rules { on: false, ..rules.clone() };
        let before = names(&song, &off);
        song.playlist_tracks[5].name = "Kick 2".into();
        assert_eq!(follow(&mut song, &before, &off), 0);
        assert_eq!(song.playlist_tracks[5].colour, 0);
    }

    #[test]
    fn apply_all_matches_everything_once() {
        let rules = rules();
        let mut song = Song::make_default();
        song.playlist_tracks.resize(2, PlaylistTrack::default());
        song.playlist_tracks[1].name = "Kick 2".into();
        assert!(apply_all(&mut song, &rules) >= 1);
        assert_eq!(song.playlist_tracks[1].colour, 0xff3a6fd8);
        // the Master is never a mixer target
        song.mixer[0].name = "Kick".into();
        let master_colour = song.mixer[0].colour;
        apply_all(&mut song, &rules);
        assert_eq!(song.mixer[0].colour, master_colour);
    }

    #[test]
    fn settings_text_round_trips() {
        let rules = rules();
        assert_eq!(from_text(&to_text(&rules)), rules);
        assert!(from_text("not a rules file").list.is_empty());
        let odd = "lynx-auto-look 1\non 1\n7 0F00 - 99  Weird  Name \n";
        let r = from_text(odd);
        assert_eq!(r.list[0].match_, Match::Is, "out of range clamps to the last");
        assert_eq!(r.list[0].colour, 0x0f00);
        assert_eq!(r.list[0].icon, -1);
        assert_eq!(r.list[0].targets, EVERYTHING);
        assert_eq!(r.list[0].text, " Weird  Name ");
    }

    #[test]
    fn editor_add_move_remove() {
        let mut e = AutoLookEditor::new(Rules::default());
        e.add_rule();
        assert!(e.rules.on);
        assert_eq!(e.rules.list[0].text, "Kick");
        assert_eq!(e.rules.list[0].icon, fl_index_of(Icon::Kick));
        e.add_rule();
        assert_eq!(e.move_rule(0, 1), Some(1));
        assert_eq!(e.move_rule(0, -1), None, "already first");
        assert_eq!(e.move_rule(1, 1), None, "already last");
        assert!(e.remove_rule(0));
        assert!(!e.remove_rule(9));
        assert_eq!(e.row_count(), 1);
    }

    #[test]
    fn editor_rule_fields_and_targets() {
        let mut e = AutoLookEditor::new(rules());
        e.set_text(0, "snare");
        e.set_match(0, Match::Is);
        e.set_colour(0, 0xff00ff00);
        e.set_icon(0, 4);
        assert_eq!(e.rules.list[0].text, "snare");
        assert_eq!(e.rules.list[0].match_, Match::Is);
        assert_eq!(e.rules.list[0].colour, 0xff00ff00);
        assert_eq!(e.rules.list[0].icon, 4);
        e.toggle_target(0, CHANNELS);
        assert_eq!(e.rules.list[0].targets, EVERYTHING & !CHANNELS);
        e.toggle_target(2, CHANNELS);
        assert_eq!(e.rules.list[2].targets, CHANNELS, "one bit stays: the last cannot be turned off");
    }

    #[test]
    fn targets_text_names_the_bits() {
        assert_eq!(targets_text(EVERYTHING), "Everything");
        assert_eq!(targets_text(PLAYLIST_TRACKS | MIXER_TRACKS), "Tracks, Mixer");
        assert_eq!(targets_text(CHANNELS), "Channels");
        assert_eq!(targets_text(0), "");
    }

    #[test]
    fn layout_stacks_rows_and_buttons() {
        let mut e = AutoLookEditor::new(rules());
        let l = e.resize(600, 300, 2);
        assert!(l.rows_follow);
        assert_eq!(l.enable, Rect::new(0, 0, 600, 26));
        assert_eq!(l.note.x, NOTE_INDENT);
        assert_eq!(e.rows.len(), 3);
        assert_eq!(e.rows[0].match_box.w, 150);
        assert_eq!(e.rows[0].remove.w, ROW_HEIGHT);
        assert!(e.rows[0].row.y > l.note.y);
        assert!(e.rows[1].row.y > e.rows[0].row.y);
        assert!(l.add.x == 0 && l.apply.x == 128);
        assert_eq!(e.height_for(600, 2), 26 + e.note_height(600, 2) + 3 * (ROW_HEIGHT + GAP) + 34);
        assert!(!e.resize(600, 300, 2).rows_follow, "the row count did not change");
        assert!(e.can_move_up(1) && !e.can_move_up(0));
        assert!(e.can_move_down(1) && !e.can_move_down(2));
    }

    #[test]
    fn note_height_is_two_lines_at_least() {
        let e = AutoLookEditor::default();
        assert_eq!(e.note_height(600, 1), 4 + 30);
        assert_eq!(e.note_height(600, 4), 4 + 60);
    }

    #[test]
    fn applying_reports_the_count() {
        let mut r = rules();
        r.list.truncate(1);
        r.list[0].targets = PLAYLIST_TRACKS;
        let mut e = AutoLookEditor::new(r);
        let mut song = Song::make_default();
        song.playlist_tracks.resize(1, PlaylistTrack::default());
        song.playlist_tracks[0].name = "Kick".into();
        assert_eq!(e.apply_to(&mut song), 1);
        assert_eq!(e.status, "1 item changed");
        e.apply_to(&mut song);
        assert_eq!(e.status, "0 items changed");
    }

    #[test]
    fn swatch_paints_headless() {
        let e = AutoLookEditor::new(rules());
        e.paint_swatch(0, Rect::new(0, 0, 30, 30), &mut NullPaint, 0xff222222, 0xff444444, 0xff777777);
        e.paint_swatch(1, Rect::new(0, 0, 30, 30), &mut NullPaint, 0xff222222, 0xff444444, 0xff777777);
    }
}
