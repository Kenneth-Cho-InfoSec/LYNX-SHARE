//! The editors' shared state: the global grid (with the per-editor "Follow global" choice and the
//! default note length) and Follow's pause rules. Port of the JUCE-free logic of
//! `src/ui/EditorTools.{h,cpp}` (`grid::` + `EditorGlobals`) and of `core/FollowPause.h`
//! (`followpause::State`, embedded here as `EditorTools`' pause state); the tool strip, snap boxes
//! and overview bar are JUCE widgets, and `sendChangeMessage` / `onOptionsChanged` are represented
//! by the `change_messages` / `save_requests` counters a host drains.

use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};

/// The global grid selector (`grid::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Free (whole ticks).
    None,
    /// "Line": follows the lines the editor is drawing at its zoom.
    Screen,
    /// "Events": the nearest note / clip edge (and ghost notes); otherwise the lines.
    Nearest,
    /// A fixed fraction of a step or beat.
    Ticks,
    /// Whole bars.
    Bar,
}

/// One grid choice (`grid::Option`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Option {
    pub kind: Kind,
    /// For `Kind::Ticks`.
    pub ticks: i64,
    pub name: &'static str,
}

pub const OPTIONS: [Option; 12] = [
    Option { kind: Kind::None, ticks: 1, name: "No snap" },
    Option { kind: Kind::Screen, ticks: 0, name: "Line (follows zoom)" },
    Option { kind: Kind::Nearest, ticks: 0, name: "Events (edges)" },
    Option { kind: Kind::Ticks, ticks: TICKS_PER_STEP / 6, name: "1/6 step" },
    Option { kind: Kind::Ticks, ticks: TICKS_PER_STEP / 4, name: "1/4 step" },
    Option { kind: Kind::Ticks, ticks: TICKS_PER_STEP / 3, name: "1/3 step" },
    Option { kind: Kind::Ticks, ticks: TICKS_PER_STEP / 2, name: "1/2 step" },
    Option { kind: Kind::Ticks, ticks: TICKS_PER_STEP, name: "Step" },
    Option { kind: Kind::Ticks, ticks: PPQ / 3, name: "1/3 beat" },
    Option { kind: Kind::Ticks, ticks: PPQ / 2, name: "1/2 beat" },
    Option { kind: Kind::Ticks, ticks: PPQ, name: "Beat" },
    Option { kind: Kind::Bar, ticks: 0, name: "Bar" },
];

pub const NONE_OPTION: usize = 0;
pub const SCREEN_OPTION: usize = 1;
/// Editor combo: id 1 = "Follow global", id i + 2 = options()[i]. Global combo: id i + 1.
pub const FOLLOW_ID: i32 = 1;

fn clamp_index(index: i64) -> usize {
    index.clamp(0, OPTIONS.len() as i64 - 1) as usize
}

/// `grid::resolve`: the option an editor combo stands for (resolving "Follow global"), clamped.
pub fn resolve_editor_index(selected_id: i32, global_index: i64) -> usize {
    let index = if selected_id <= FOLLOW_ID { global_index } else { i64::from(selected_id - 2) };
    clamp_index(index)
}

/// `grid::mainText`: "Main: Line" - the toolbar snap's entry that follows, by its current name
/// (the part before " (").
pub fn main_text(global_index: i64) -> String {
    let name = OPTIONS[clamp_index(global_index)].name;
    let short = name.split(" (").next().unwrap_or(name);
    format!("Main: {short}")
}

/// `grid::describe`: what an option does, in one sentence (the hint bar shows it).
pub fn describe(option: &Option) -> String {
    match option.kind {
        Kind::None => "free: notes and clips move by single ticks".to_string(),
        Kind::Screen => "snaps to the grid lines drawn at this zoom (zoom in for a finer grid)".to_string(),
        Kind::Nearest => "snaps to the nearest start or end of another note or clip (ghost notes too); elsewhere to the lines".to_string(),
        Kind::Bar => "snaps to whole bars".to_string(),
        Kind::Ticks => format!("a fixed grid of {}", option.name),
    }
}

/// A view Follow can page (`followpause::View` / `EditorGlobals::FollowView`, same order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowView {
    Playlist = 0,
    PianoRoll = 1,
    ChannelRack = 2,
    AudioEditor = 3,
}

impl FollowView {
    pub fn index(self) -> i32 {
        self as i32
    }
}

/// Follow's pause (round 190im/190kp, `followpause::State`): a pause only counts where pausing is
/// on; a layout switch lifts every pause, and scrolls it causes pause nothing for a grace period.
#[derive(Clone, Debug)]
pub struct FollowState {
    pub paused: [bool; 4],
    pub last_playing: bool,
    pub layout_changed_ms: f64,
}

pub const LAYOUT_GRACE_MS: f64 = 750.0;

impl Default for FollowState {
    fn default() -> Self {
        Self { paused: [false; 4], last_playing: false, layout_changed_ms: -1.0e12 }
    }
}

fn view_ok(view: i32) -> bool {
    (0..4).contains(&view)
}

impl FollowState {
    /// An edit by hand (or a scroll seen outside a layout switch).
    pub fn pause(&mut self, view: i32, pausing: bool, following: bool) {
        if pausing && following && view_ok(view) {
            self.paused[view as usize] = true;
        }
    }

    /// A sideways scroll a view saw between two frames, `now_ms` on any steady millisecond clock.
    pub fn pause_for_scroll(&mut self, view: i32, pausing: bool, following: bool, now_ms: f64) {
        if now_ms - self.layout_changed_ms >= LAYOUT_GRACE_MS {
            self.pause(view, pausing, following);
        }
    }

    pub fn is_paused(&self, view: i32, pausing: bool) -> bool {
        pausing && view_ok(view) && self.paused[view as usize]
    }

    pub fn follows(&self, view: i32, following: bool, pausing: bool) -> bool {
        following && !self.is_paused(view, pausing)
    }

    pub fn resume(&mut self, view: i32) {
        if view_ok(view) {
            self.paused[view as usize] = false;
        }
    }

    /// Each view's frame step tells the transport's state: a play or a stop lifts every pause.
    pub fn note_transport(&mut self, playing: bool) {
        if playing != self.last_playing {
            self.paused = [false; 4];
        }
        self.last_playing = playing;
    }

    /// The layout style changed (not a scroll by hand): every pause is lifted.
    pub fn layout_changed(&mut self, now_ms: f64) {
        self.paused = [false; 4];
        self.layout_changed_ms = now_ms;
    }
}

/// State the editors share with the main window's toolbar (`EditorGlobals`).
#[derive(Clone, Debug)]
pub struct EditorGlobals {
    grid_option: usize,
    last_grid_option: usize,
    default_note_length: i64,
    follow_playlist: bool,
    follow_piano_roll: bool,
    follow_rack: bool,
    follow_audio_editor: bool,
    continuous_scroll_playlist: bool,
    follow_state: FollowState,
    /// `sendChangeMessage` calls so far (the C++ broadcaster).
    pub change_messages: u32,
    /// `onOptionsChanged` calls so far (the main window saves ui-options.txt on it).
    pub save_requests: u32,
    /// Whether the main window has bound its save handler yet.
    pub save_handler_set: bool,

    /// While the typing piano owns the letter keys, the editors' single-key shortcuts are off.
    pub typing_piano: bool,
    /// "Remember seek time": Stop goes back to `seek_mark` (ticks; -1 = none) or where playback
    /// started. `seek_mark_serial` counts the clicks, so the transport sees a click made playing.
    pub remember_seek: bool,
    pub seek_mark: i64,
    pub seek_mark_song_mode: bool,
    pub seek_mark_serial: u32,
    /// FL's Playlist STRETCH switch (Shift+M).
    pub stretch_on_resize: bool,
    /// "Create variants when stretching audio clips" (on by default).
    pub create_variants: bool,
    /// FL's "Allow resizing from left" (on by default).
    pub left_resizing: bool,
    /// "Nudge clips with mouse wheel" (on by default).
    pub wheel_nudging: bool,
    /// "Create new clips with manual fades" (off by default).
    pub manual_fades: bool,
    /// "Snap fade handles" (off by default).
    pub snap_fade_handles: bool,
    /// "Automation follows clips": -1 = as the layout, 0 / 1 = set by hand.
    pub automation_follows_clips: i32,
    /// The window's workflow is the Clip-launch workflow.
    pub clip_launch_workflow: bool,
    /// "Magic lasso" (circling clips selects them; off by default).
    pub magic_lasso: bool,
    /// The Piano roll's own magic-lasso switch (off by default).
    pub piano_roll_magic_lasso: bool,
    /// Follow pauses on a scroll or an edit by hand: -1 = as the layout, 0 / 1 = set by hand.
    pub follow_pauses_on_edit: i32,
}

impl Default for EditorGlobals {
    fn default() -> Self {
        Self {
            grid_option: SCREEN_OPTION,
            last_grid_option: SCREEN_OPTION,
            default_note_length: 0,
            follow_playlist: true,
            follow_piano_roll: true,
            follow_rack: true,
            follow_audio_editor: true,
            continuous_scroll_playlist: false,
            follow_state: FollowState::default(),
            change_messages: 0,
            save_requests: 0,
            save_handler_set: false,
            typing_piano: true,
            remember_seek: true,
            seek_mark: -1,
            seek_mark_song_mode: true,
            seek_mark_serial: 0,
            stretch_on_resize: false,
            create_variants: true,
            left_resizing: true,
            wheel_nudging: true,
            manual_fades: false,
            snap_fade_handles: false,
            automation_follows_clips: -1,
            clip_launch_workflow: false,
            magic_lasso: false,
            piano_roll_magic_lasso: false,
            follow_pauses_on_edit: -1,
        }
    }
}

impl EditorGlobals {
    pub fn get_grid_option(&self) -> usize {
        self.grid_option
    }

    /// Clamped to the options; leaving a non-"none" grid remembers it for the toggle.
    pub fn set_grid_option(&mut self, option: i64) {
        let option = clamp_index(option);
        if option != self.grid_option {
            if self.grid_option != NONE_OPTION {
                self.last_grid_option = self.grid_option;
            }
            self.grid_option = option;
            self.change_messages += 1;
        }
    }

    /// Backspace: between the last grid and "No snap". Returns the hint-bar text.
    pub fn toggle_grid(&mut self) -> String {
        let target = if self.grid_option == NONE_OPTION { self.last_grid_option } else { NONE_OPTION };
        self.set_grid_option(target as i64);
        if self.grid_option == NONE_OPTION {
            "Snap off: notes and clips move freely. [Backspace] turns snap back on".to_string()
        } else {
            format!("Snap on: {}. [Backspace] turns it off", OPTIONS[self.grid_option].name)
        }
    }

    /// Length of new notes in ticks; 0 = the length of the last note clicked or resized.
    pub fn get_default_note_length(&self) -> i64 {
        self.default_note_length
    }

    pub fn set_default_note_length(&mut self, ticks: i64) {
        if ticks != self.default_note_length {
            self.default_note_length = ticks.max(0);
            self.change_messages += 1;
        }
    }

    pub fn mark_seek(&mut self, tick: i64, song_mode: bool) {
        self.seek_mark = tick;
        self.seek_mark_song_mode = song_mode;
        self.seek_mark_serial = self.seek_mark_serial.wrapping_add(1);
    }

    pub fn is_following(&self, piano_roll: bool) -> bool {
        if piano_roll { self.follow_piano_roll } else { self.follow_playlist }
    }

    pub fn is_following_view(&self, view: FollowView) -> bool {
        match view {
            FollowView::ChannelRack => self.follow_rack,
            FollowView::AudioEditor => self.follow_audio_editor,
            FollowView::PianoRoll => self.follow_piano_roll,
            FollowView::Playlist => self.follow_playlist,
        }
    }

    fn follow_flag(&mut self, view: FollowView) -> &mut bool {
        match view {
            FollowView::ChannelRack => &mut self.follow_rack,
            FollowView::AudioEditor => &mut self.follow_audio_editor,
            FollowView::PianoRoll => &mut self.follow_piano_roll,
            FollowView::Playlist => &mut self.follow_playlist,
        }
    }

    /// A Follow click while paused resumes it (and stays on when turning off from on).
    pub fn set_following_view(&mut self, view: FollowView, on: bool, save: bool) {
        if self.is_follow_paused(view) {
            self.resume_follow(view);
            if !on && self.is_following_view(view) {
                self.change_messages += 1;
                return;
            }
        }
        let flag = self.follow_flag(view);
        if *flag != on {
            *flag = on;
            self.change_messages += 1;
            if save && self.save_handler_set {
                self.save_requests += 1;
            }
        }
    }

    pub fn set_following(&mut self, piano_roll: bool, on: bool, save: bool) {
        let view = if piano_roll { FollowView::PianoRoll } else { FollowView::Playlist };
        self.set_following_view(view, on, save);
    }

    pub fn is_continuous_scroll(&self) -> bool {
        self.continuous_scroll_playlist
    }

    /// Save fires even when the value did not change (as in the C++).
    pub fn set_continuous_scroll(&mut self, on: bool, save: bool) {
        self.continuous_scroll_playlist = on;
        if save && self.save_handler_set {
            self.save_requests += 1;
        }
    }

    pub fn follow_pausing(&self) -> bool {
        if self.follow_pauses_on_edit < 0 { self.clip_launch_workflow } else { self.follow_pauses_on_edit != 0 }
    }

    pub fn pause_follow(&mut self, view: FollowView) {
        let (pausing, following) = (self.follow_pausing(), self.is_following_view(view));
        self.follow_state.pause(view.index(), pausing, following);
    }

    pub fn pause_follow_for_scroll(&mut self, view: FollowView, now_ms: f64) {
        let (pausing, following) = (self.follow_pausing(), self.is_following_view(view));
        self.follow_state.pause_for_scroll(view.index(), pausing, following, now_ms);
    }

    pub fn is_follow_paused(&self, view: FollowView) -> bool {
        self.follow_state.is_paused(view.index(), self.follow_pausing())
    }

    /// Follow is on for the view and not paused now.
    pub fn follows_now(&self, view: FollowView) -> bool {
        self.follow_state.follows(view.index(), self.is_following_view(view), self.follow_pausing())
    }

    /// The song changed during a gesture or a key of the view (an edit by hand).
    pub fn pause_follow_if_edited(&mut self, view: FollowView, before: u64, after: u64) {
        if before != after {
            self.pause_follow(view);
        }
    }

    pub fn resume_follow(&mut self, view: FollowView) {
        self.follow_state.resume(view.index());
    }

    pub fn note_transport(&mut self, playing: bool) {
        self.follow_state.note_transport(playing);
    }

    pub fn follow_layout_changed(&mut self, now_ms: f64) {
        self.follow_state.layout_changed(now_ms);
    }

    pub fn follow_state(&self) -> &FollowState {
        &self.follow_state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_counts_only_where_pausing_is_on() {
        // qa190kp_pause_counts_only_where_pausing_is_on (Qa190kpTests.inc)
        let (pl, pr) = (FollowView::Playlist.index(), FollowView::PianoRoll.index());
        let mut s = FollowState::default();
        s.note_transport(true);
        s.pause_for_scroll(pl, true, true, 10000.0);
        assert!(s.is_paused(pl, true));
        assert!(!s.follows(pl, true, true));
        // the same pause, read where pausing is off: Follow goes on
        assert!(!s.is_paused(pl, false));
        assert!(s.follows(pl, true, false));
        // nothing pauses where pausing is off, nor a view whose Follow is off
        let mut t = FollowState::default();
        t.pause(pr, false, true);
        t.pause(pr, true, false);
        assert!(!t.paused[pr as usize]);
    }

    #[test]
    fn layout_switch_lifts_pauses_and_its_scrolls_pause_nothing() {
        // qa190kp_layout_switch_lifts_pauses_and_its_scrolls_pause_nothing
        let pl = FollowView::Playlist.index();
        let mut s = FollowState::default();
        s.note_transport(true);
        s.pause(pl, true, true);
        s.pause(FollowView::PianoRoll.index(), true, true);
        s.layout_changed(5000.0);
        assert!(!s.paused[pl as usize] && !s.paused[FollowView::PianoRoll.index() as usize]);
        s.pause_for_scroll(pl, true, true, 5000.0 + LAYOUT_GRACE_MS - 1.0);
        assert!(!s.is_paused(pl, true));
        s.pause_for_scroll(pl, true, true, 5000.0 + LAYOUT_GRACE_MS + 1.0);
        assert!(s.is_paused(pl, true));
    }

    #[test]
    fn play_or_stop_lifts_pauses_and_a_click_resumes() {
        // qa190kp_play_or_stop_lifts_pauses_and_a_click_resumes
        let ae = FollowView::AudioEditor.index();
        let cr = FollowView::ChannelRack.index();
        let mut s = FollowState::default();
        s.note_transport(true);
        s.pause(ae, true, true);
        s.note_transport(true); // still playing: kept
        assert!(s.is_paused(ae, true));
        s.note_transport(false); // a stop lifts it
        assert!(!s.is_paused(ae, true));
        s.pause(cr, true, true);
        s.resume(cr);
        assert!(!s.is_paused(cr, true));
        s.resume(-1); // (out of range: ignored)
        s.pause(99, true, true);
        assert!(!s.is_paused(99, true));
    }

    #[test]
    fn grid_options_are_fls_twelve() {
        // EditorTools.cpp grid::options()
        let expected: [(Kind, i64, &str); 12] = [
            (Kind::None, 1, "No snap"),
            (Kind::Screen, 0, "Line (follows zoom)"),
            (Kind::Nearest, 0, "Events (edges)"),
            (Kind::Ticks, 40, "1/6 step"),   // 240 / 6
            (Kind::Ticks, 60, "1/4 step"),   // 240 / 4
            (Kind::Ticks, 80, "1/3 step"),   // 240 / 3
            (Kind::Ticks, 120, "1/2 step"),  // 240 / 2
            (Kind::Ticks, 240, "Step"),
            (Kind::Ticks, 320, "1/3 beat"),  // 960 / 3
            (Kind::Ticks, 480, "1/2 beat"),  // 960 / 2
            (Kind::Ticks, 960, "Beat"),
            (Kind::Bar, 0, "Bar"),
        ];
        assert_eq!(OPTIONS.len(), expected.len());
        for (o, e) in OPTIONS.iter().zip(expected) {
            assert_eq!((o.kind, o.ticks, o.name), e);
        }
        assert_eq!(NONE_OPTION, 0);
        assert_eq!(SCREEN_OPTION, 1);
    }

    #[test]
    fn resolve_and_main_text_and_describe() {
        // grid::resolve (editor combo id <= followId follows the global) and grid::mainText/describe
        assert_eq!(resolve_editor_index(FOLLOW_ID, 4), 4);
        assert_eq!(resolve_editor_index(0, 4), 4);
        assert_eq!(resolve_editor_index(2, 4), 0);
        assert_eq!(resolve_editor_index(8, 4), 6);
        assert_eq!(resolve_editor_index(13, 4), 11);
        assert_eq!(resolve_editor_index(99, 4), 11); // clamped (jlimit)
        assert_eq!(resolve_editor_index(FOLLOW_ID, 99), 11);
        assert_eq!(main_text(0), "Main: No snap");
        assert_eq!(main_text(1), "Main: Line");
        assert_eq!(main_text(2), "Main: Events");
        assert_eq!(main_text(7), "Main: Step");
        assert_eq!(main_text(11), "Main: Bar");
        assert_eq!(main_text(-5), "Main: No snap"); // clamped
        assert_eq!(describe(&OPTIONS[0]), "free: notes and clips move by single ticks");
        assert_eq!(describe(&OPTIONS[1]), "snaps to the grid lines drawn at this zoom (zoom in for a finer grid)");
        assert_eq!(describe(&OPTIONS[2]), "snaps to the nearest start or end of another note or clip (ghost notes too); elsewhere to the lines");
        assert_eq!(describe(&OPTIONS[11]), "snaps to whole bars");
        assert_eq!(describe(&OPTIONS[3]), "a fixed grid of 1/6 step");
    }

    #[test]
    fn grid_toggle_remembers_the_last_grid() {
        // EditorGlobals::setGridOption/toggleGrid (Backspace)
        let mut g = EditorGlobals::default();
        assert_eq!(g.get_grid_option(), SCREEN_OPTION);
        g.set_grid_option(6); // 1/2 step
        assert_eq!(g.toggle_grid(), "Snap off: notes and clips move freely. [Backspace] turns snap back on");
        assert_eq!(g.get_grid_option(), NONE_OPTION);
        assert_eq!(g.toggle_grid(), "Snap on: 1/2 step. [Backspace] turns it off");
        assert_eq!(g.get_grid_option(), 6);
        g.set_grid_option(99); // clamped to Bar
        assert_eq!(g.get_grid_option(), 11);
        let changes = g.change_messages;
        g.set_grid_option(11); // unchanged: no message
        assert_eq!(g.change_messages, changes);
        g.set_grid_option(-2); // clamped to No snap; last := Bar
        assert_eq!(g.get_grid_option(), NONE_OPTION);
        assert_eq!(g.toggle_grid(), "Snap on: Bar. [Backspace] turns it off");
    }

    #[test]
    fn default_note_length_clamps_only_on_change() {
        // EditorGlobals::setDefaultNoteLength: if (ticks != current) { current = max (0, ticks); ... }
        let mut g = EditorGlobals::default();
        assert_eq!(g.get_default_note_length(), 0);
        g.set_default_note_length(240);
        assert_eq!(g.get_default_note_length(), 240);
        let changes = g.change_messages;
        g.set_default_note_length(240);
        assert_eq!(g.change_messages, changes);
        g.set_default_note_length(-5);
        assert_eq!(g.get_default_note_length(), 0);
        let changes = g.change_messages;
        g.set_default_note_length(-5); // != 0: sends again, value stays 0 (the C++ quirk)
        assert_eq!(g.get_default_note_length(), 0);
        assert_eq!(g.change_messages, changes + 1);
    }

    #[test]
    fn follow_click_while_paused_resumes_and_stays_on() {
        // EditorGlobals::setFollowing (round 190im R15): a Follow click while paused resumes it
        let mut g = EditorGlobals::default();
        g.clip_launch_workflow = true; // pausing on (follow_pauses_on_edit = -1)
        g.pause_follow(FollowView::Playlist);
        assert!(g.is_follow_paused(FollowView::Playlist));
        assert!(!g.follows_now(FollowView::Playlist));
        let changes = g.change_messages;
        g.set_following(false, false, true); // "off" click: resumes, stays on, change sent, no save
        assert!(g.is_following(false));
        assert!(!g.is_follow_paused(FollowView::Playlist));
        assert!(g.follows_now(FollowView::Playlist));
        assert_eq!(g.change_messages, changes + 1);
        assert_eq!(g.save_requests, 0);
        // in the Pattern layout (pausing off) the same pause reads as following again
        g.clip_launch_workflow = false;
        g.pause_follow(FollowView::Playlist); // pausing off: nothing pauses
        assert!(!g.is_follow_paused(FollowView::Playlist));
    }

    #[test]
    fn follow_flags_save_and_continuous_scroll() {
        let mut g = EditorGlobals::default();
        assert!(g.is_following_view(FollowView::Playlist) && g.is_following_view(FollowView::PianoRoll));
        assert!(g.is_following_view(FollowView::ChannelRack) && g.is_following_view(FollowView::AudioEditor));
        g.set_following(true, false, true); // no save handler bound yet: no save request
        assert!(!g.is_following(true));
        assert_eq!(g.save_requests, 0);
        g.save_handler_set = true;
        let changes = g.change_messages;
        g.set_following(true, false, true); // unchanged: no message, no save
        assert_eq!((g.change_messages, g.save_requests), (changes, 0));
        g.set_following_view(FollowView::ChannelRack, false, true);
        assert!(!g.is_following_view(FollowView::ChannelRack));
        assert_eq!(g.save_requests, 1);
        g.set_following_view(FollowView::ChannelRack, true, false); // save = false: no request
        assert_eq!(g.save_requests, 1);
        // continuous scroll: the save fires even when the value did not change
        g.set_continuous_scroll(false, true);
        assert_eq!(g.save_requests, 2);
        assert!(!g.is_continuous_scroll());
        g.set_continuous_scroll(true, true);
        assert!(g.is_continuous_scroll());
        assert_eq!(g.save_requests, 3);
    }

    #[test]
    fn edited_and_transport_and_seek() {
        let mut g = EditorGlobals::default();
        // defaults of the saved switches (EditorTools.h)
        assert!(g.remember_seek && g.create_variants && g.left_resizing && g.wheel_nudging && g.typing_piano);
        assert!(!g.stretch_on_resize && !g.manual_fades && !g.snap_fade_handles && !g.magic_lasso);
        assert_eq!(g.automation_follows_clips, -1);
        assert_eq!(g.follow_pauses_on_edit, -1);
        assert_eq!((g.seek_mark, g.seek_mark_song_mode, g.seek_mark_serial), (-1, true, 0));
        g.mark_seek(1920, false);
        assert_eq!((g.seek_mark, g.seek_mark_song_mode, g.seek_mark_serial), (1920, false, 1));
        g.mark_seek(960, true);
        assert_eq!(g.seek_mark_serial, 2);
        // pauseFollowIfEdited: only a changed serial pauses (pausing on via the layout)
        g.clip_launch_workflow = true;
        g.pause_follow_if_edited(FollowView::PianoRoll, 7, 7);
        assert!(!g.is_follow_paused(FollowView::PianoRoll));
        g.pause_follow_if_edited(FollowView::PianoRoll, 7, 8);
        assert!(g.is_follow_paused(FollowView::PianoRoll));
        // a stop lifts it; a layout switch lifts it and its scrolls pause nothing for 750 ms
        g.note_transport(true);
        g.note_transport(false);
        assert!(!g.is_follow_paused(FollowView::PianoRoll));
        g.pause_follow(FollowView::ChannelRack);
        g.follow_layout_changed(5000.0);
        assert!(!g.follow_state().paused[FollowView::ChannelRack.index() as usize]);
        g.pause_follow_for_scroll(FollowView::ChannelRack, 5000.0 + LAYOUT_GRACE_MS - 1.0);
        assert!(!g.is_follow_paused(FollowView::ChannelRack));
        g.pause_follow_for_scroll(FollowView::ChannelRack, 5000.0 + LAYOUT_GRACE_MS + 1.0);
        assert!(g.is_follow_paused(FollowView::ChannelRack));
        // followPausesOnEdit set by hand wins over the layout
        g.follow_pauses_on_edit = 0;
        assert!(!g.follow_pausing() && !g.is_follow_paused(FollowView::ChannelRack));
        g.follow_pauses_on_edit = 1;
        assert!(g.follow_pausing());
    }
}
