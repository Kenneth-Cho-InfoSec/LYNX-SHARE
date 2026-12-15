//! Pure mouse decisions for the Playlist's range/razor edit (`PlaylistRange190pa.inc`). The component owns the drag
//! state and the engine calls; this only decides which action a press/release means.
//!
//! [`RangeEdit`] is the rest of that state machine (the draw/move drags, the release commit and the range keys):
//! it owns the committed range, the draft shown while dragging and the range clipboard, and applies the core
//! `rangeedit` commands to a song handed to it. Painting, menus and the engine's edit/undo wrapper stay host glue.

/// Which tool is active (only the ones the range start cares about).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Other,
    Lasso,
    Pencil,
}

/// Inputs for a range mouse-down decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownInput {
    pub range_replaying: bool,
    pub edits_on: bool,
    pub in_grid: bool, // x >= headerWidth and point inside grid area
    pub left: bool,
    pub middle: bool,
    pub popup: bool, // platform popup modifier (right-click / context)
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub any_modifier: bool,
    pub clip_launch: bool,
    pub has_range: bool,
    pub hit_range: bool,
    pub tool: Tool,
    pub draw_mode: bool,
    pub click_count: i32,
    pub track_valid: bool,     // track under y is a real, visible row
    pub track_is_child: bool,  // projection child row
    pub on_lane: bool,         // laneAt(track) >= 0
    pub on_clip: bool,         // clipAt hit
}

/// What the range mouse-down should do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownAction {
    /// Not a range gesture; let the normal handler run.
    #[default]
    PassThrough,
    /// Start drawing a new range (Ctrl+Alt drag in Pattern, or plain drag in Clip-launch).
    StartRange { plain_press: bool },
    /// Open the range menu.
    OpenMenu,
    /// Start moving the existing range.
    StartMove,
    /// Clear the existing range, then let the normal handler run.
    ClearAndPassThrough,
}

/// Decide the range action for a mouse down (matches `rangeMouseDown`).
pub fn mouse_down(i: DownInput) -> DownAction {
    if i.range_replaying || !i.edits_on || !i.in_grid {
        return DownAction::PassThrough;
    }
    // Pattern layout extra: Ctrl+Alt+drag.
    if i.left && !i.clip_launch && i.ctrl && i.alt && !i.shift {
        return DownAction::StartRange { plain_press: false };
    }
    if i.has_range && !i.middle && i.hit_range {
        if i.popup {
            return DownAction::OpenMenu;
        }
        if i.left && !i.any_modifier {
            return DownAction::StartMove;
        }
    }
    // Clip-launch Arrangement: plain drag of Select/Pencil on empty space starts a time selection.
    if i.clip_launch
        && i.left
        && !i.any_modifier
        && i.click_count == 1
        && !i.draw_mode
        && matches!(i.tool, Tool::Lasso | Tool::Pencil)
        && i.track_valid
        && !i.track_is_child
        && !i.on_lane
        && !i.on_clip
    {
        return DownAction::StartRange { plain_press: true };
    }
    if i.has_range {
        return DownAction::ClearAndPassThrough;
    }
    DownAction::PassThrough
}

/// What a range mouse-up should do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpAction {
    /// A plain click (no drag): replay the original press/release as a normal click.
    ReplayPress,
    /// Commit the drawn range.
    CommitRange,
    /// Commit the moved range draft.
    CommitMove,
    /// Nothing to commit.
    #[default]
    None,
}

/// Decide the range action for a mouse up.
pub fn mouse_up(range_drag: bool, range_move: bool, plain_press: bool, drag_distance: i32, has_press: bool) -> UpAction {
    if range_drag && plain_press && drag_distance < 3 && has_press {
        return UpAction::ReplayPress;
    }
    if range_drag {
        return UpAction::CommitRange;
    }
    if range_move {
        return UpAction::CommitMove;
    }
    UpAction::None
}

/// Where a range paste lands (song tick, track top).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteTarget {
    pub at: i64,
    pub top: i32,
}

/// The paste target for a range command (matches `runRangeCommand` paste).
/// `range` is (from, top) when a range exists; otherwise Clip-launch uses the insert mark, else the song position.
pub fn paste_target(
    range: Option<(i64, i32)>,
    clip_launch: bool,
    insert_mark_track: i32,
    insert_mark_tick: i64,
    song_position_tick: i64,
    clipboard_top: i32,
) -> PasteTarget {
    if let Some((from, top)) = range {
        return PasteTarget { at: from, top };
    }
    if clip_launch && insert_mark_track >= 0 && insert_mark_tick >= 0 {
        return PasteTarget { at: insert_mark_tick, top: insert_mark_track };
    }
    PasteTarget { at: song_position_tick.max(0), top: clipboard_top }
}

/// Whether a range command needs an existing range (all except paste/deselect).
pub fn command_needs_range(cut: bool, copy: bool, clear: bool, duplicate: bool, split: bool, render: bool) -> bool {
    cut || copy || clear || duplicate || split || render
}

// ---- the drag / key state machine (`rangeMouseDrag/Up`, `rangeKeyPressed`, `rangeCommand`) ----

use lynx_core::song::project::TrackRange;
use lynx_core::song::rangeedit::{self, RangeClip};
use lynx_core::song::Song;
use lynx_platform::playlist_range::{self as pr, PlaylistGeometry};

/// Which range drag is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeDrag {
    #[default]
    None,
    Draw,
    Move,
}

/// What releasing a range drag did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RangeUpOutcome {
    None,
    /// A plain click in place: the host replays the original press/release as a normal click.
    ReplayPress,
    /// A drawn range was committed. The host posts the range hint when it is not empty.
    CommittedRange { range: TrackRange },
    /// A moved range was committed (or left alone, when the drag never moved it).
    CommittedMove { moved: bool, range: TrackRange },
}

/// Where a range paste lands when no range is selected (the host passes the song position already
/// snapped to a grid line, as the C++ does).
#[derive(Clone, Copy, Debug, Default)]
pub struct PasteContext {
    pub clip_launch: bool,
    pub insert_mark_track: i32,
    pub insert_mark_tick: i64,
    pub song_position_tick: i64,
}

/// What a range key / menu command did. `render_clips` is only set for Render (the host consolidates
/// those clips); `skipped_lanes` is the paste hint's count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeCommandOutcome {
    pub command: Option<pr::RangeCommand>,
    pub skipped_lanes: i32,
    pub split_cuts: i32,
    pub render_clips: Vec<i32>,
}

impl RangeCommandOutcome {
    pub fn handled(&self) -> bool {
        self.command.is_some()
    }
}

/// The range edit's whole state: the committed range (mirrored into the song by the host), the drag
/// draft and the clipboard (`rangeClipboard` / `rangeClipboardNewest` / `rangeClipboardTop`).
#[derive(Clone, Debug, Default)]
pub struct RangeEdit {
    pub range: TrackRange,
    pub draft: TrackRange,
    pub drag: RangeDrag,
    pub clipboard: RangeClip,
    pub clipboard_newest: bool,
    pub clipboard_top: i32,
    down: pr::Point,
    plain_press: bool,
    has_press: bool,
}

impl RangeEdit {
    pub fn new(range: TrackRange) -> Self {
        Self { range, ..Self::default() }
    }

    /// Begin (or decline) a drag from a [`mouse_down`] decision. Returns the action so the host can
    /// open the menu. A plain Clip-launch press clears the committed range and the clip selection
    /// (the host's), and remembers the press for a possible replay.
    pub fn begin(&mut self, action: DownAction, down: pr::Point) -> DownAction {
        match action {
            DownAction::StartRange { plain_press } => {
                self.drag = RangeDrag::Draw;
                self.plain_press = plain_press;
                self.has_press = plain_press;
                self.down = down;
                self.draft = TrackRange::default();
                if plain_press {
                    self.range = TrackRange::default();
                }
            }
            DownAction::StartMove => {
                self.drag = RangeDrag::Move;
                self.plain_press = false;
                self.has_press = false;
                self.down = down;
                self.draft = self.range.clone();
            }
            DownAction::ClearAndPassThrough => {
                self.range = TrackRange::default();
                self.draft = TrackRange::default();
            }
            DownAction::PassThrough | DownAction::OpenMenu => {}
        }
        action
    }

    /// One drag move: the draft the host paints (the drawn range, or the range where it would land).
    pub fn drag_update(&mut self, g: &dyn PlaylistGeometry, now: pr::Point) -> &TrackRange {
        match self.drag {
            RangeDrag::Draw => {
                self.draft = pr::range_at(g, self.down, now);
            }
            RangeDrag::Move => {
                let d = pr::drag_move(&self.range, self.down, now, g);
                self.draft = pr::moved_draft(&self.range, d);
            }
            RangeDrag::None => {}
        }
        &self.draft
    }

    /// Releasing the drag. A plain press released in place replays; a draw commits the range between
    /// the corners; a move applies `rangeedit::move_range` to the song when the drag actually moved.
    pub fn up(&mut self, song: &mut Song, g: &dyn PlaylistGeometry, now: pr::Point, distance: i32) -> RangeUpOutcome {
        let action = mouse_up(self.drag == RangeDrag::Draw, self.drag == RangeDrag::Move, self.plain_press, distance, self.has_press);
        self.plain_press = false;
        self.has_press = false;
        self.drag = RangeDrag::None;
        match action {
            UpAction::ReplayPress => {
                self.draft = TrackRange::default();
                RangeUpOutcome::ReplayPress
            }
            UpAction::CommitRange => {
                let r = pr::range_at(g, self.down, now);
                self.range = r.clone();
                self.draft = TrackRange::default();
                RangeUpOutcome::CommittedRange { range: r }
            }
            UpAction::CommitMove => {
                let d = pr::drag_move(&self.range, self.down, now, g);
                let moved = d.ticks != 0 || d.tracks != 0;
                if moved {
                    self.range = rangeedit::move_range(song, &self.range.clone(), d.ticks, d.tracks);
                }
                self.draft = TrackRange::default();
                RangeUpOutcome::CommittedMove { moved, range: self.range.clone() }
            }
            UpAction::None => {
                self.draft = TrackRange::default();
                RangeUpOutcome::None
            }
        }
    }

    pub fn cancel(&mut self) {
        self.drag = RangeDrag::None;
        self.draft = TrackRange::default();
        self.plain_press = false;
        self.has_press = false;
    }

    /// One range key press (Delete / Esc / Cmd+C,X,V,B,D,E; Cmd+V also pastes a fresh copy with no
    /// range). The command's song edit is applied here; the host only repaints.
    pub fn key(&mut self, song: &mut Song, mods: pr::Mods, key: pr::RangeKey, paste_ctx: PasteContext) -> RangeCommandOutcome {
        match pr::range_key_command(self.range.empty(), self.clipboard.empty(), self.clipboard_newest, mods, key) {
            Some(command) => self.run_command(song, command, paste_ctx),
            None => RangeCommandOutcome::default(),
        }
    }

    /// A range command (a key's, or a menu item's): applied to the song, with the outcome for the host.
    pub fn run_command(&mut self, song: &mut Song, command: pr::RangeCommand, paste_ctx: PasteContext) -> RangeCommandOutcome {
        let mut out = RangeCommandOutcome { command: Some(command), ..Default::default() };
        let r = self.range.clone();
        match command {
            pr::RangeCommand::Copy | pr::RangeCommand::Cut => {
                if r.empty() {
                    return out;
                }
                self.clipboard = rangeedit::copy_range(song, &r);
                self.clipboard_newest = true;
                self.clipboard_top = r.top();
                if command == pr::RangeCommand::Cut {
                    rangeedit::clear_range(song, &r);
                }
            }
            pr::RangeCommand::Clear => {
                if !r.empty() {
                    rangeedit::clear_range(song, &r);
                }
            }
            pr::RangeCommand::Paste => {
                if self.clipboard.empty() {
                    return out;
                }
                let target = paste_target(
                    if r.empty() { None } else { Some((r.from, r.top())) },
                    paste_ctx.clip_launch,
                    paste_ctx.insert_mark_track,
                    paste_ctx.insert_mark_tick,
                    paste_ctx.song_position_tick,
                    self.clipboard_top,
                );
                let mut skipped = 0;
                self.range = rangeedit::paste_range(song, target.at, target.top, &self.clipboard.clone(), Some(&mut skipped));
                out.skipped_lanes = skipped;
            }
            pr::RangeCommand::Duplicate => {
                if !r.empty() {
                    self.range = rangeedit::duplicate_range(song, &r);
                }
            }
            pr::RangeCommand::Split => {
                if !r.empty() {
                    out.split_cuts = rangeedit::split_at_range(song, &r);
                }
            }
            pr::RangeCommand::Render => {
                if !r.empty() {
                    out.render_clips = rangeedit::render_clips(song, &r);
                }
            }
            pr::RangeCommand::Deselect => {
                self.range = TrackRange::default();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> DownInput {
        DownInput { edits_on: true, in_grid: true, left: true, ..Default::default() }
    }

    #[test]
    fn ignores_when_not_editable_or_outside() {
        assert_eq!(mouse_down(DownInput { range_replaying: true, ..base() }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { edits_on: false, ..base() }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { in_grid: false, ..base() }), DownAction::PassThrough);
    }

    #[test]
    fn pattern_ctrl_alt_starts_range() {
        let i = DownInput { ctrl: true, alt: true, clip_launch: false, ..base() };
        assert_eq!(mouse_down(i), DownAction::StartRange { plain_press: false });
        // shift or clip-launch blocks it
        assert_eq!(mouse_down(DownInput { shift: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { clip_launch: true, ..i }), DownAction::PassThrough);
    }

    #[test]
    fn hit_existing_range_menu_or_move() {
        let i = DownInput { has_range: true, hit_range: true, ..base() };
        assert_eq!(mouse_down(DownInput { popup: true, ..i }), DownAction::OpenMenu);
        assert_eq!(mouse_down(i), DownAction::StartMove);
        // any modifier blocks move
        assert_eq!(mouse_down(DownInput { any_modifier: true, ..i }), DownAction::ClearAndPassThrough);
        // middle button blocks
        assert_eq!(mouse_down(DownInput { middle: true, left: false, ..i }), DownAction::ClearAndPassThrough);
    }

    #[test]
    fn clip_launch_plain_drag_starts_range() {
        let i = DownInput { clip_launch: true, click_count: 1, tool: Tool::Lasso, track_valid: true, ..base() };
        assert_eq!(mouse_down(i), DownAction::StartRange { plain_press: true });
        assert_eq!(mouse_down(DownInput { tool: Tool::Pencil, ..i }), DownAction::StartRange { plain_press: true });
        // blocked by draw mode, clip, lane, child, modifier, wrong tool, double click
        assert_eq!(mouse_down(DownInput { draw_mode: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { on_clip: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { on_lane: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { track_is_child: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { any_modifier: true, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { tool: Tool::Other, ..i }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { click_count: 2, ..i }), DownAction::PassThrough);
    }

    #[test]
    fn press_elsewhere_clears_range() {
        let i = DownInput { has_range: true, hit_range: false, ..base() };
        assert_eq!(mouse_down(i), DownAction::ClearAndPassThrough);
        assert_eq!(mouse_down(DownInput { has_range: false, ..i }), DownAction::PassThrough);
    }

    // -- the drag / key state machine, against tests/AutoModes190paTests.inc's range song --

    use lynx_core::cowvector::CowVector;
    use lynx_core::song::automation::{Automation, AutomationPoint};
    use lynx_core::song::clip::Clip;
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::pattern::Pattern;
    use lynx_platform::playlist_range::{Mods as KeyMods2, Point as GeoPoint, RangeKey};
    use lynx_platform::window_places::Rect;

    struct Fake;
    impl PlaylistGeometry for Fake {
        fn lane_at(&self, p: GeoPoint) -> pr::Lane {
            if p.y >= 50 && p.y < 70 {
                pr::Lane { track: 0, lane: 0 }
            } else {
                pr::Lane { track: -1, lane: -1 }
            }
        }
        fn track_at_y(&self, y: i32) -> i32 {
            ((y - 50) / 30).clamp(0, 4)
        }
        fn grid_area(&self) -> Rect {
            Rect::new(100, 50, 800, 400)
        }
        fn view_width(&self) -> i32 {
            1000
        }
        fn x_to_tick(&self, x: i32) -> f64 {
            (x - 100) as f64 * 10.0
        }
        fn tick_to_x(&self, tick: f64) -> f64 {
            100.0 + tick / 10.0
        }
        fn snap_line(&self, tick: f64) -> i64 {
            (tick / 40.0).round() as i64 * 40
        }
        fn lane_automation(&self, track: i32, lane: i32) -> i32 {
            if track == 0 && lane == 0 { 7 } else { -1 }
        }
        fn track_row(&self, track: i32) -> Rect {
            Rect::new(0, 50 + track * 30, 1000, 30)
        }
        fn lane_row(&self, _track: i32, _lane: i32) -> Rect {
            Rect::new(0, 50, 1000, 20)
        }
        fn height_of(&self, _track: i32) -> i32 {
            30
        }
        fn lane_block_height(&self, _track: i32) -> i32 {
            40
        }
        fn track_count(&self) -> i32 {
            5
        }
    }

    fn pt(p: (i32, i32)) -> GeoPoint {
        GeoPoint { x: p.0, y: p.1 }
    }

    // tracks 0..3, a 12-bar clip on each of 1 and 2, a ramp on track 1's lane (the C++ test's song)
    fn range_song() -> Song {
        let mut s = Song::default();
        s.patterns.resize(4, Pattern::default());
        s.playlist_tracks.resize(4, Default::default());
        let bar = s.bar_ticks();
        s.playlist.push(Clip { pattern: 0, track: 0, start: 0, length: 4 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 1, track: 1, start: 0, length: 12 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 2, track: 2, start: 0, length: 12 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 3, track: 3, start: 0, length: 4 * bar, ..Default::default() });
        s.automations.push(Automation {
            points: CowVector::from_vec(
                (0..=16).map(|i| AutomationPoint { tick: i as i64 * bar, value: i as f32 / 16.0, ..Default::default() }).collect(),
            ),
            ..Default::default()
        });
        s.playlist_tracks[1].lanes.push(AutomationLane { automation: 0, height: 0 });
        s
    }

    fn cmd() -> KeyMods2 {
        KeyMods2 { command: true, ..Default::default() }
    }

    #[test]
    fn draw_drag_commits_the_range_between_the_corners() {
        let mut song = range_song();
        let mut e = RangeEdit::default();
        e.begin(DownAction::StartRange { plain_press: false }, pt((200, 80)));
        let draft = e.drag_update(&Fake, pt((400, 140))).clone();
        assert_eq!((draft.from, draft.to), (1000, 3000));
        assert_eq!(draft.tracks, vec![1, 2, 3]);
        match e.up(&mut song, &Fake, pt((400, 140)), 10) {
            RangeUpOutcome::CommittedRange { range } => {
                assert_eq!((range.from, range.to), (1000, 3000));
                assert_eq!(e.range, range);
            }
            other => panic!("expected CommittedRange, got {other:?}"),
        }
        assert_eq!(e.drag, RangeDrag::None);
        assert!(e.draft.empty());
        assert_eq!(song.playlist.size(), 4); // drawing a range touches no clips
    }

    #[test]
    fn plain_press_replays_and_a_press_elsewhere_clears() {
        let mut song = range_song();
        let preset = TrackRange { from: 0, to: 100, tracks: vec![0], lane_automation: -1 };
        let mut e = RangeEdit::new(preset.clone());
        e.begin(DownAction::ClearAndPassThrough, pt((200, 80)));
        assert!(e.range.empty());
        e.begin(DownAction::StartRange { plain_press: true }, pt((200, 80)));
        assert!(e.range.empty()); // the plain press cleared it
        assert_eq!(e.up(&mut song, &Fake, pt((201, 81)), 2), RangeUpOutcome::ReplayPress);
        assert_eq!(e.drag, RangeDrag::None);
        // releasing far away commits instead of replaying
        e.begin(DownAction::StartRange { plain_press: true }, pt((200, 80)));
        assert!(matches!(e.up(&mut song, &Fake, pt((400, 140)), 50), RangeUpOutcome::CommittedRange { .. }));
    }

    #[test]
    fn move_drag_applies_the_move_to_the_song() {
        let mut song = range_song();
        let mut e = RangeEdit::new(TrackRange { from: 1000, to: 3000, tracks: vec![1, 2], lane_automation: -1 });
        e.begin(DownAction::StartMove, pt((200, 80)));
        let draft = e.drag_update(&Fake, pt((240, 110))).clone();
        assert_eq!((draft.from, draft.to), (1400, 3400));
        assert_eq!(draft.tracks, vec![2, 3]);
        assert_eq!(draft.lane_automation, -1); // (a one-lane range's mark is dropped on a track move: `moved_draft`)
        match e.up(&mut song, &Fake, pt((240, 110)), 10) {
            RangeUpOutcome::CommittedMove { moved: true, range } => {
                assert_eq!((range.from, range.to), (1400, 3400));
                assert_eq!(range.tracks, vec![2, 3]);
            }
            other => panic!("expected CommittedMove, got {other:?}"),
        }
        // the clips that were in the range now lie on the moved tracks, cut at the old edges
        assert!(song.playlist.iter().any(|c| c.track == 2 && c.start == 1400 && c.length == 2000));
        // a move that never moved changes nothing
        let mut song = range_song();
        let before = song.playlist.clone();
        e.begin(DownAction::StartMove, pt((200, 80)));
        assert_eq!(e.up(&mut song, &Fake, pt((200, 80)), 0), RangeUpOutcome::CommittedMove { moved: false, range: e.range.clone() });
        assert_eq!(song.playlist, before);
    }

    #[test]
    fn range_keys_copy_cut_delete_and_paste() {
        let ctx = PasteContext::default();
        // copy: the clipboard is set, the song untouched
        let mut song = range_song();
        let bar = song.bar_ticks();
        let r = lynx_core::song::rangeedit::from_corners(4 * bar, 8 * bar, 1, 2, -1);
        let mut e = RangeEdit::new(r.clone());
        let out = e.key(&mut song, cmd(), RangeKey::Letter('C'), ctx);
        assert_eq!(out.command, Some(pr::RangeCommand::Copy));
        assert_eq!((e.clipboard.length, e.clipboard_top), (4 * bar, 1));
        assert!(e.clipboard_newest);
        assert_eq!(song.playlist.size(), 4);

        // paste with no range: at the song position, the lane lands on its own track
        e.range = TrackRange::default();
        let out = e.key(&mut song, cmd(), RangeKey::Letter('V'), PasteContext { song_position_tick: 20 * bar, ..ctx });
        assert_eq!(out.command, Some(pr::RangeCommand::Paste));
        assert_eq!(out.skipped_lanes, 0);
        assert_eq!((e.range.from, e.range.to), (20 * bar, 24 * bar));
        assert!(song.playlist.iter().any(|c| c.track == 1 && c.start == 20 * bar));

        // paste one track lower (the insert mark): the lane stays out
        let mut song = range_song();
        let mut e = RangeEdit::new(r.clone());
        e.key(&mut song, cmd(), RangeKey::Letter('C'), ctx);
        e.range = TrackRange::default();
        let out = e.key(&mut song, cmd(), RangeKey::Letter('V'), PasteContext { clip_launch: true, insert_mark_track: 2, insert_mark_tick: 0, ..ctx });
        assert_eq!(out.skipped_lanes, 1);

        // cut: copy + delete what the range holds
        let mut song = range_song();
        let mut e = RangeEdit::new(r.clone());
        assert_eq!(e.key(&mut song, cmd(), RangeKey::Letter('X'), ctx).command, Some(pr::RangeCommand::Cut));
        assert!(!e.clipboard.empty());
        assert_eq!(song.playlist.iter().filter(|c| c.track == 1).count(), 2); // head and tail only

        // Delete (no modifiers) clears; with the range gone the keys stop working, except a fresh paste
        let mut song = range_song();
        let mut e = RangeEdit::new(r.clone());
        assert_eq!(e.key(&mut song, KeyMods2::default(), RangeKey::Delete, ctx).command, Some(pr::RangeCommand::Clear));
        assert_eq!(song.playlist.iter().filter(|c| c.track == 1).count(), 2);
        assert_eq!(e.key(&mut song, cmd(), RangeKey::Letter('C'), ctx).command, Some(pr::RangeCommand::Copy)); // copying the cleared range: still ours
        e.range = TrackRange::default();
        e.clipboard_newest = false;
        assert!(!e.key(&mut song, cmd(), RangeKey::Letter('V'), ctx).handled());
        // Escape deselects
        e.range = r.clone();
        assert_eq!(e.key(&mut song, KeyMods2::default(), RangeKey::Escape, ctx).command, Some(pr::RangeCommand::Deselect));
        assert!(e.range.empty());
    }

    #[test]
    fn range_commands_duplicate_split_render() {
        let ctx = PasteContext::default();
        let mut song = range_song();
        let bar = song.bar_ticks();
        let r = lynx_core::song::rangeedit::from_corners(4 * bar, 8 * bar, 1, 2, -1);
        // render: the two playing clips, nothing changed
        let mut e = RangeEdit::new(r.clone());
        let out = e.run_command(&mut song, pr::RangeCommand::Render, ctx);
        assert_eq!(out.render_clips.len(), 2);
        assert_eq!(song.playlist.size(), 4);
        // split at both edges on both tracks
        let out = e.run_command(&mut song, pr::RangeCommand::Split, ctx);
        assert_eq!(out.split_cuts, 4);
        assert_eq!(song.playlist.iter().filter(|c| c.track == 1).count(), 3);
        // duplicate: repeated right after itself, the range follows
        let mut song = range_song();
        let mut e = RangeEdit::new(r.clone());
        e.run_command(&mut song, pr::RangeCommand::Duplicate, ctx);
        assert_eq!((e.range.from, e.range.to), (8 * bar, 12 * bar));
        assert_eq!(e.range.tracks, vec![1, 2]);
        assert_eq!(song.playlist.iter().filter(|c| c.track == 1).count(), 2);
    }

    #[test]
    fn mouse_up_decisions() {
        assert_eq!(mouse_up(true, false, true, 2, true), UpAction::ReplayPress);
        assert_eq!(mouse_up(true, false, true, 3, true), UpAction::CommitRange); // dragged far enough
        assert_eq!(mouse_up(true, false, false, 0, false), UpAction::CommitRange);
        assert_eq!(mouse_up(false, true, false, 10, false), UpAction::CommitMove);
        assert_eq!(mouse_up(false, false, false, 0, false), UpAction::None);
    }
}
