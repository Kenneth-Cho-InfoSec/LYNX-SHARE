//! Pure mouse decisions for the Playlist's range/razor edit (`PlaylistRange190pa.inc`). The component owns the drag
//! state and the engine calls; this only decides which action a press/release means.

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

    #[test]
    fn mouse_up_decisions() {
        assert_eq!(mouse_up(true, false, true, 2, true), UpAction::ReplayPress);
        assert_eq!(mouse_up(true, false, true, 3, true), UpAction::CommitRange); // dragged far enough
        assert_eq!(mouse_up(true, false, false, 0, false), UpAction::CommitRange);
        assert_eq!(mouse_up(false, true, false, 10, false), UpAction::CommitMove);
        assert_eq!(mouse_up(false, false, false, 0, false), UpAction::None);
    }
}
