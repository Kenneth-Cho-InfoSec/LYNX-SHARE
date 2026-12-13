//! Port of `src/ui/SlotCopyDrag.h`: the payload of a dragged mixer effect and the drag itself (issue #370).
//!
//! Two sources start the drag: FL's "Save preset as..." menu item, and the LYNX extra "mixer.slotDragCopy" (a slot's
//! name dragged out of the Effects panel). The drag follows the mouse with a timer while it runs; the drop targets
//! implement [`Target`] and [`drop_at`] does the copy for all of them. The engine's live plugin state and the JUCE
//! ghost window are the host's.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::Song;
use lynx_platform::window_places::Rect;

use crate::geom::contains;

use crate::slot_copy::Mode;

/// The dragged effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Payload {
    /// The dragged effect (insert, effect index).
    pub track: i32,
    pub slot: i32,
    /// Its running identity (the drop finds it again if the chain changed meanwhile).
    pub instance: u64,
    pub mode: Mode,
    /// What the hint bar says is dragged.
    pub name: String,
    /// FL's "Save mixer track state as..." dragged: the whole track goes onto the track it is dropped on.
    pub whole_track: bool,
}

/// The payload of effect `slot` of insert `track` (None: no such effect). `kind_name` is the effect catalog's name
/// (`effectInfo (kind).name`) for the effects that are neither titled nor plugins.
pub fn payload_for(
    song: &Song,
    track: i32,
    slot: i32,
    mode: Mode,
    kind_name: impl FnOnce(EffectKind) -> String,
) -> Option<Payload> {
    let fx = song.mixer.get(track as usize)?.effects.get(slot as usize)?;
    let name = if !fx.title.is_empty() {
        fx.title.clone()
    } else if fx.kind == EffectKind::Plugin {
        fx.plugin.name.clone()
    } else {
        kind_name(fx.kind)
    };
    Some(Payload { track, slot, instance: fx.instance.id, mode, name, whole_track: false })
}

/// The payload of the whole mixer track `track` (None: no such track): FL's "Save mixer track state as..." drag.
pub fn track_payload_for(song: &Song, track: i32, master_label: &str) -> Option<Payload> {
    let mt = song.mixer.get(track as usize)?;
    let name = if !mt.name.is_empty() {
        mt.name.clone()
    } else if track == 0 {
        master_label.to_string()
    } else {
        format!("Insert {track}")
    };
    Some(Payload { track, slot: -1, instance: 0, mode: Mode::Exact, name, whole_track: true })
}

/// The effect a payload names, found again by its running identity when the chain changed during the drag (-1: gone).
pub fn source_index(song: &Song, p: &Payload) -> i32 {
    if p.track < 0 || p.track as usize >= song.mixer.size() {
        return -1;
    }
    let fx = &song.mixer[p.track as usize].effects;
    if p.slot >= 0 && (p.slot as usize) < fx.size() && fx[p.slot as usize].instance.id == p.instance {
        return p.slot;
    }
    (0..fx.size()).find(|&i| fx[i].instance.id == p.instance).map(|i| i as i32).unwrap_or(-1)
}

/// A component that takes a dragged effect.
pub trait Target {
    /// The insert a drop at `local` lands on and the row (-1: the insert's first free slot); insert -1: nothing here.
    fn slot_drop_at(&self, local: (i32, i32)) -> (i32, i32);
    /// Runs the drop (then the target's own follow-up: select the insert, open the copy's window).
    fn slot_dropped(&mut self, payload: &Payload, local: (i32, i32));
}

/// Drops `payload` at `local` on a target: true when a target took it.
pub fn drop_at(target: Option<&mut dyn Target>, payload: &Payload, local: (i32, i32)) -> bool {
    let Some(t) = target else { return false };
    if t.slot_drop_at(local).0 < 0 {
        return false;
    }
    t.slot_dropped(payload, local);
    true
}

/// FL's draggable "Save preset as..." menu item, as data: the text and its shortcut, whether a click works and
/// whether a drag of it starts the copy drag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub text: String,
    pub shortcut: String,
    pub clickable: bool,
    pub draggable: bool,
}

impl MenuItem {
    pub fn enabled(&self) -> bool {
        self.clickable || self.draggable
    }
}

/// FL's draggable menu item: `text` may carry its key after a tab; a click runs `on_click` when `clickable`, a drag
/// copies the payload when there is one.
pub fn menu_item(text: &str, clickable: bool, has_payload: bool) -> MenuItem {
    let (text, shortcut) = match text.split_once('\t') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (text.to_string(), String::new()),
    };
    MenuItem { text, shortcut, clickable, draggable: has_payload }
}

/// The menu item's drag: it starts only after 5 px from the press, once.
#[derive(Clone, Debug, Default)]
pub struct DragItem {
    pub started: bool,
    pub payload: Option<Payload>,
}

impl DragItem {
    /// The payload when this drag just started (distance from the press >= 5), else None.
    pub fn drag(&mut self, distance: i32) -> Option<&Payload> {
        if self.started || self.payload.is_none() || distance < 5 {
            return None;
        }
        self.started = true;
        self.payload.as_ref()
    }
}

/// One frame of the drag's timer.
#[derive(Clone, Debug, PartialEq)]
pub enum DragTick {
    /// The ghost follows the mouse.
    Following,
    /// Escape: the drag is over.
    Cancelled,
    /// The button came up: drop the payload here.
    Dropped(Payload, (i32, i32)),
}

/// The drag in progress.
#[derive(Clone, Debug, Default)]
pub struct Drag {
    pub payload: Option<Payload>,
    /// The ghost's offset from the mouse.
    pub grab_offset: (i32, i32),
    /// Whether the ghost window shows (the checks turn it off).
    pub ghost: bool,
}

impl Drag {
    pub fn begin(payload: Payload, grab_offset: (i32, i32)) -> Self {
        Self { payload: Some(payload), grab_offset, ghost: true }
    }

    pub fn active(&self) -> bool {
        self.payload.is_some()
    }

    pub fn cancel(&mut self) {
        self.payload = None;
    }

    /// One frame: Escape cancels, a released button drops where the mouse is, else the ghost follows.
    pub fn tick(&mut self, escape_down: bool, button_down: bool, mouse: (i32, i32)) -> DragTick {
        if escape_down {
            self.cancel();
            return DragTick::Cancelled;
        }
        if !button_down {
            let Some(payload) = self.payload.take() else { return DragTick::Cancelled };
            return DragTick::Dropped(payload, mouse);
        }
        DragTick::Following
    }
}

static SLOT_DRAG_COPY: AtomicBool = AtomicBool::new(true);

/// The LYNX extra "mixer.slotDragCopy" (Settings › LYNX extras; on by default): a slot's name dragged out of the
/// Effects panel copies the effect with the slot's exact state.
pub fn slot_drag_copy() -> bool {
    SLOT_DRAG_COPY.load(Ordering::Relaxed)
}

pub fn set_slot_drag_copy(on: bool) {
    SLOT_DRAG_COPY.store(on, Ordering::Relaxed);
}

// --- the drop's engine calls --------------------------------------------------------------------------

use crate::slot_copy::{self, Result};
use lynx_platform::track_inserts;

/// The undo step a drop makes (FL's History names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UndoName {
    #[default]
    None,
    /// "insert effect plugin"
    EffectAdd,
    /// "replace effect plugin"
    EffectReplace,
    /// "load mixer state"
    InsertState,
    /// "effect tweak" (`Action::effectTweak`): a parameter edit of one slot.
    EffectTweak,
}

/// What `apply` decided and did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApplyOutcome {
    pub result: Result,
    pub undo: UndoName,
    /// A notice posted to the user (a frozen track).
    pub notice: Option<String>,
    /// The error box's text (a full insert).
    pub error: Option<String>,
}

/// What `apply` needs of the engine (the host's `AudioEngine`): the song, a plugin's live state, the frozen
/// inserts and the two edits, each one undo step.
pub trait CopyEngine {
    fn song(&self) -> &Song;
    /// The effect's running state (a hosted plugin's chunk too).
    fn live_effect_slot(&self, track: i32, slot: i32) -> Option<EffectSlot>;
    /// The track frozen with its effects: the frozen channel's name.
    fn frozen_insert(&self, track: i32) -> Option<String>;
    /// Puts a copy of `source` on `to_track` as one undo step named `undo`; the row on the target, -1 when nothing
    /// changed.
    fn copy_effect(&mut self, source: &EffectSlot, from_track: i32, from_index: i32, to_track: i32, row: i32, mode: Mode, undo: UndoName) -> Result;
    /// FL's "load mixer state": the whole track's state onto `to` (one undo step); false when it could not.
    fn load_mixer_track_state(&mut self, from: i32, to: i32) -> bool;
}

/// The frozen-track notice: "{channel} is frozen with its effects: Unfreeze the track to edit them".
pub fn frozen_notice(channel: &str) -> String {
    format!("{channel} is frozen with its effects: Unfreeze the track to edit them")
}

/// FL's full-insert error box: "There are no available effect slots on the mixer track."
pub const NO_FREE_SLOT_ERROR: &str = "There are no available effect slots on the mixer track.";

/// The drop: `slotcopy` onto insert `to_track`, row `row` (-1: the first free one), with the effect's running
/// state. It is always a copy; a full insert changes nothing; a frozen one is refused.
pub fn apply(payload: &Payload, to_track: i32, row: i32, engine: &mut dyn CopyEngine) -> ApplyOutcome {
    let mut outcome = ApplyOutcome::default();
    let tracks = engine.song().mixer.size() as i32;
    if payload.whole_track {
        if payload.track < 0 || payload.track >= tracks || to_track < 0 || to_track >= tracks {
            return outcome;
        }
        if let Some(channel) = engine.frozen_insert(to_track) {
            outcome.notice = Some(frozen_notice(&channel));
            return outcome;
        }
        outcome.undo = UndoName::InsertState;
        if engine.load_mixer_track_state(payload.track, to_track) {
            outcome.result.index = 0;
        }
        return outcome;
    }
    let from = source_index(engine.song(), payload);
    if from < 0 || to_track < 0 || to_track >= tracks {
        return outcome;
    }
    // the effect with its running plugin's state now
    let Some(live) = engine.live_effect_slot(payload.track, from) else { return outcome };
    if let Some(channel) = engine.frozen_insert(to_track) {
        outcome.notice = Some(frozen_notice(&channel));
        return outcome;
    }
    let there = if row >= 0 {
        track_inserts::effect_at_row(engine.song().mixer[to_track as usize].effects.as_slice(), row)
    } else {
        -1
    };
    let target_slots = engine.song().mixer[to_track as usize].effects.size();
    if there < 0
        && slot_copy::first_free_row(engine.song(), to_track) < 0
        && (row < 0 || target_slots >= lynx_core::song::mixer::MAX_EFFECT_SLOTS)
    {
        outcome.result.full = true;
        outcome.error = Some(NO_FREE_SLOT_ERROR.to_string());
        return outcome;
    }
    if there >= 0 && to_track == payload.track && there == from {
        return outcome; // onto itself: nothing to do
    }
    outcome.undo = if there >= 0 { UndoName::EffectReplace } else { UndoName::EffectAdd };
    outcome.result = engine.copy_effect(&live, payload.track, from, to_track, row, payload.mode, outcome.undo);
    outcome
}

// --- the target under the mouse -----------------------------------------------------------------------

/// A component tree, as `targetAt` / `targetIn` walk it: the deepest component under a point, then up through the
/// parents to the first drop target.
pub trait TargetTree {
    type Id: Clone + Eq;

    /// The deepest component under `point` in `root` (JUCE's `getComponentAt`).
    fn hit_at(&self, root: Self::Id, point: (i32, i32)) -> Option<Self::Id>;
    /// The drop target a component is, if any.
    fn target_at(&self, component: Self::Id) -> Option<i32>;
    fn parent(&self, component: Self::Id) -> Option<Self::Id>;
    /// `point` (in `from`'s coordinates) in `component`'s.
    fn local_point(&self, component: Self::Id, from: Self::Id, point: (i32, i32)) -> (i32, i32);
}

/// The first target from the component under the point up through its parents, with the point in its coordinates.
pub fn target_in<T: TargetTree>(tree: &T, root: T::Id, point: (i32, i32)) -> Option<(i32, (i32, i32))> {
    let mut c = tree.hit_at(root.clone(), point)?;
    loop {
        if let Some(target) = tree.target_at(c.clone()) {
            return Some((target, tree.local_point(c, root, point)));
        }
        c = tree.parent(c)?;
    }
}

// --- the host's engine, and the real CopyEngine over it ------------------------------------------------

/// What the host's `AudioEngine` offers a drop (the real engine implements it; the tests use a fake).
pub trait AudioEngine {
    fn song(&self) -> &Song;
    /// One undo step named `undo` that edits the song.
    fn edit_song_structural(&mut self, undo: UndoName, edit: &mut dyn FnMut(&mut Song));
    /// The effect's running state (a hosted plugin's chunk too), None when it is gone.
    fn live_effect_slot(&self, track: i32, slot: i32) -> Option<EffectSlot>;
    /// The track frozen with its effects: the frozen channel's name.
    fn frozen_insert(&self, track: i32) -> Option<String>;
    /// FL's "load mixer state": the whole track's state onto `to` (one undo step); false when it could not.
    fn load_mixer_track_state(&mut self, from: i32, to: i32) -> bool;
    /// A notice in the hint bar, shown for `timeout_ms`.
    fn post_notice(&mut self, text: &str, timeout_ms: i32);
    /// FL's message box.
    fn show_message_box(&mut self, message: &MessageBox);

    /// Writes `(param, value)` changes into one slot's parameters as one undo step, exactly as the host's
    /// `setParams` does: out-of-range indices are skipped and values clamped to 0..1. The default
    /// implementation is the one undo step; a host may override it.
    fn edit_effect_params(&mut self, track: i32, slot: i32, changes: &[(i32, f32)]) {
        let changes: Vec<(i32, f32)> = changes.to_vec();
        self.edit_song_structural(UndoName::EffectTweak, &mut |song| {
            if track < 0 || slot < 0 {
                return;
            }
            let Some(fx) = song.mixer.edit().get_mut(track as usize).and_then(|t| t.effects.edit().get_mut(slot as usize)) else { return };
            for &(param, value) in &changes {
                if param >= 0 && (param as usize) < fx.params.len() {
                    fx.params[param as usize] = value.clamp(0.0, 1.0);
                }
            }
        });
    }

    /// Edits one slot's saved state bytes as one undo step (the vocoder's band levels live there).
    fn edit_effect_state(&mut self, track: i32, slot: i32, edit: &mut dyn FnMut(&mut Vec<u8>)) {
        self.edit_song_structural(UndoName::EffectTweak, &mut |song| {
            if track < 0 || slot < 0 {
                return;
            }
            let Some(fx) = song.mixer.edit().get_mut(track as usize).and_then(|t| t.effects.edit().get_mut(slot as usize)) else { return };
            edit(fx.state.edit());
        });
    }
}

/// The real [`CopyEngine`]: the host's [`AudioEngine`].
pub struct EngineCopy<'a> {
    pub engine: &'a mut dyn AudioEngine,
}

impl<'a> EngineCopy<'a> {
    pub fn new(engine: &'a mut dyn AudioEngine) -> Self {
        Self { engine }
    }
}

impl CopyEngine for EngineCopy<'_> {
    fn song(&self) -> &Song {
        self.engine.song()
    }

    fn live_effect_slot(&self, track: i32, slot: i32) -> Option<EffectSlot> {
        self.engine.live_effect_slot(track, slot)
    }

    fn frozen_insert(&self, track: i32) -> Option<String> {
        self.engine.frozen_insert(track)
    }

    fn copy_effect(&mut self, source: &EffectSlot, from_track: i32, from_index: i32, to_track: i32, row: i32, mode: Mode, undo: UndoName) -> Result {
        let mut result = Result::default();
        self.engine.edit_song_structural(undo, &mut |song| {
            result = slot_copy::put(song, source, from_track, from_index, to_track, row, mode);
        });
        result
    }

    fn load_mixer_track_state(&mut self, from: i32, to: i32) -> bool {
        self.engine.load_mixer_track_state(from, to)
    }
}

/// Runs a drop on the host's engine, telling the user what `apply` decided (a notice, the error box).
pub fn apply_on(payload: &Payload, to_track: i32, row: i32, engine: &mut dyn AudioEngine) -> ApplyOutcome {
    let outcome = apply(payload, to_track, row, &mut EngineCopy::new(engine));
    if let Some(notice) = &outcome.notice {
        engine.post_notice(notice, 3000);
    }
    if let Some(error) = &outcome.error {
        engine.show_message_box(&MessageBox::error(error));
    }
    outcome
}

// --- FL's message box ----------------------------------------------------------------------------------

/// A message box the host shows: its title, text, buttons, icon and optional "Remember my choice".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageBox {
    pub title: String,
    pub text: String,
    pub buttons: Vec<String>,
    pub warning: bool,
    pub remember: bool,
}

impl MessageBox {
    /// FL's full-insert error: "Error | There are no available effect slots on the mixer track." [OK]
    pub fn error(text: &str) -> Self {
        Self { title: "Error".into(), text: text.into(), buttons: vec!["OK".into()], warning: true, remember: false }
    }

    /// FL 2026's slot menu "Delete...": "Confirm | The selected plugin is about to be deleted." with Ok / Cancel
    /// and "Remember my choice".
    pub fn confirm_delete() -> Self {
        Self {
            title: "Confirm".into(),
            text: "The selected plugin is about to be deleted.".into(),
            buttons: vec!["OK".into(), "Cancel".into()],
            warning: true,
            remember: true,
        }
    }

    /// The button pressed (1 = the first, the default action).
    pub fn default_button(&self) -> i32 {
        if self.buttons.is_empty() { 0 } else { 1 }
    }

    /// The answer to `button` (1 = the first): accepted only for the default button, and a checked
    /// "Remember my choice" is remembered only then (FL's `askDeleteSlot`: Cancel is never remembered).
    pub fn answer(&self, button: i32, remember_checked: bool) -> MessageAnswer {
        let accepted = button == self.default_button() && button != 0;
        MessageAnswer { accepted, remember_choice: accepted && self.remember && remember_checked }
    }
}

/// What the user answered to a [`MessageBox`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageAnswer {
    pub accepted: bool,
    /// Remember the choice so the box is skipped next time (`should_ask` false from now on).
    pub remember_choice: bool,
}

/// Whether a box is shown: a remembered OK skips it ("Manage messages" shows it again).
pub fn should_ask(remembered: bool) -> bool {
    !remembered
}

// --- the hint bar and the ghost window -----------------------------------------------------------------

/// The hint bar's state: the posted hint and when it was posted; a hint with a timeout goes after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HintBar {
    pub hint: Option<HintData>,
    pub posted_at_ms: i64,
}

impl HintBar {
    /// A new hint replaces the old one (FL's hint bar).
    pub fn post(&mut self, hint: HintData, now_ms: i64) {
        self.hint = Some(hint);
        self.posted_at_ms = now_ms;
    }

    pub fn clear(&mut self) {
        self.hint = None;
    }

    /// The text showing at `now_ms` (empty when nothing is).
    pub fn text_at(&self, now_ms: i64) -> &str {
        match &self.hint {
            Some(h) if h.timeout_ms <= 0 || now_ms - self.posted_at_ms < h.timeout_ms as i64 => &h.text,
            _ => "",
        }
    }

    /// Drops the hint once its timeout has passed; true when one was showing and is now gone.
    pub fn expire(&mut self, now_ms: i64) -> bool {
        let expired = self.hint.as_ref().is_some_and(|h| h.timeout_ms > 0 && now_ms - self.posted_at_ms >= h.timeout_ms as i64);
        if expired {
            self.clear();
        }
        expired
    }

    /// Posts `drag`'s hint ("Dragging …"), if a drag is running; true when one was posted.
    pub fn show_drag(&mut self, drag: &Drag, timeout_ms: i32, now_ms: i64) -> bool {
        match drag.hint(timeout_ms) {
            Some(hint) => {
                self.post(hint, now_ms);
                true
            }
            None => false,
        }
    }
}

/// The ghost window's widget state: shown while a drag runs (with a picture), moved with the mouse,
/// hidden when the drag ends. The host creates the window from this state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GhostWindow {
    pub ghost: Ghost,
    pub shown: bool,
}

impl GhostWindow {
    /// Starts (or moves) the ghost for `drag` at the mouse; returns the state to apply.
    pub fn follow(&mut self, drag: &Drag, mouse: (i32, i32), image_size: Option<(i32, i32)>) -> Ghost {
        self.ghost = drag.ghost(mouse, image_size);
        self.shown = self.ghost.state.visible;
        self.ghost
    }

    /// The drag is over: hide the ghost (the window itself is the host's to destroy).
    pub fn end(&mut self) {
        self.shown = false;
        self.ghost.state.visible = false;
    }
}

/// The ghost window that follows the mouse: the dragged item's picture at 75 % opacity, on top, a temporary
/// window, never hit by the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ghost {
    pub state: GhostState,
    pub opacity: f32,
    pub always_on_top: bool,
    pub temporary: bool,
    pub ignores_mouse: bool,
}

impl Drag {
    /// The ghost window under the mouse (`image_size`: the dragged picture's size).
    pub fn ghost(&self, mouse: (i32, i32), image_size: Option<(i32, i32)>) -> Ghost {
        Ghost {
            state: self.follow(mouse, image_size),
            opacity: 0.75,
            always_on_top: true,
            temporary: true,
            ignores_mouse: true,
        }
    }
}

/// A component of a real window tree: its bounds in its parent's coordinates, its children in painting order, and
/// the drop target id it is.
#[derive(Clone, Debug, Default)]
pub struct Component {
    pub bounds: Rect,
    pub children: Vec<Component>,
    pub target: Option<i32>,
}

/// The tree of a window, for the target search under the mouse.
#[derive(Clone, Debug, Default)]
pub struct ComponentTree {
    pub root: Component,
}

impl ComponentTree {
    /// The component at a path from the root.
    pub fn node(&self, id: &[usize]) -> Option<&Component> {
        let mut node = &self.root;
        for &i in id {
            node = node.children.get(i)?;
        }
        Some(node)
    }

    /// The component's top-left in the root's coordinates (each bounds is in its parent's).
    pub fn origin(&self, id: &[usize]) -> (i32, i32) {
        let (mut x, mut y) = (0, 0);
        let mut node = &self.root;
        for &i in id {
            node = &node.children[i];
            x += node.bounds.x;
            y += node.bounds.y;
        }
        (x, y)
    }

    /// The component's bounds in the root's coordinates.
    pub fn bounds(&self, id: &[usize]) -> Rect {
        let (x, y) = self.origin(id);
        let node = self.node(id).unwrap();
        Rect::new(x, y, node.bounds.w, node.bounds.h)
    }

    /// The drop target under a point in the root's coordinates, with the point in its own.
    pub fn target_at_point(&self, point: (i32, i32)) -> Option<(i32, (i32, i32))> {
        target_in(self, Vec::new(), point)
    }
}

impl TargetTree for ComponentTree {
    type Id = Vec<usize>;

    /// The deepest child under the point, the last child first (JUCE paints them in order).
    fn hit_at(&self, root: Self::Id, point: (i32, i32)) -> Option<Self::Id> {
        if !contains(self.bounds(&root), point.0, point.1) {
            return None;
        }
        let mut id = root;
        loop {
            let node = self.node(&id)?;
            let here = self.origin(&id);
            let mut next = None;
            for (i, child) in node.children.iter().enumerate().rev() {
                let abs = Rect::new(here.0 + child.bounds.x, here.1 + child.bounds.y, child.bounds.w, child.bounds.h);
                if contains(abs, point.0, point.1) {
                    next = Some(i);
                    break;
                }
            }
            match next {
                Some(i) => id.push(i),
                None => return Some(id),
            }
        }
    }

    fn target_at(&self, component: Self::Id) -> Option<i32> {
        self.node(&component).and_then(|n| n.target)
    }

    fn parent(&self, mut component: Self::Id) -> Option<Self::Id> {
        if component.is_empty() {
            return None;
        }
        component.pop();
        Some(component)
    }

    fn local_point(&self, component: Self::Id, from: Self::Id, point: (i32, i32)) -> (i32, i32) {
        let a = self.origin(&component);
        let b = self.origin(&from);
        (point.0 + b.0 - a.0, point.1 + b.1 - a.1)
    }
}

// --- the ghost and the hint bar -----------------------------------------------------------------------

/// The drag's ghost window: where it is (the mouse minus the grab offset) and whether it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GhostState {
    pub visible: bool,
    pub position: (i32, i32),
    pub size: (i32, i32),
}

/// A hint for the hint bar: its text and how long it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintData {
    pub text: String,
    pub timeout_ms: i32,
}

impl Drag {
    /// The ghost under the mouse, kept at the grab offset (`image_size`: the ghost picture's size, None without one).
    pub fn follow(&self, mouse: (i32, i32), image_size: Option<(i32, i32)>) -> GhostState {
        let size = image_size.unwrap_or((0, 0));
        GhostState {
            visible: self.active() && self.ghost && image_size.is_some(),
            position: (mouse.0 - self.grab_offset.0, mouse.1 - self.grab_offset.1),
            size,
        }
    }

    /// The hint bar's text while dragging ("Dragging <name>"), shown for `timeout_ms`.
    pub fn hint(&self, timeout_ms: i32) -> Option<HintData> {
        self.payload.as_ref().map(|p| HintData { text: format!("Dragging {}", p.name), timeout_ms })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::contains;
    use lynx_core::song::mixer::EffectSlot;
    use lynx_platform::window_places::Rect;

    fn song() -> Song {
        Song::make_default()
    }

    fn slot(kind: EffectKind, title: &str) -> EffectSlot {
        EffectSlot { kind, title: title.into(), ..Default::default() }
    }

    #[test]
    fn a_payload_names_the_effect() {
        let mut s = song();
        s.mixer[1].effects.edit().push(slot(EffectKind::Delay, "My Delay"));
        let p = payload_for(&s, 1, 0, Mode::FlPreset, |k| format!("{k:?}")).unwrap();
        assert_eq!(p.name, "My Delay");
        assert_eq!(p.track, 1);
        assert_eq!(p.slot, 0);
        assert_eq!(p.mode, Mode::FlPreset);
        assert_eq!(p.instance, s.mixer[1].effects[0].instance.id);
        // a plugin without a title goes by its plugin name, a built-in by the catalog's
        let mut vst = slot(EffectKind::Plugin, "");
        vst.plugin.name = "Supermassive".into();
        s.mixer[1].effects.edit().push(vst);
        assert_eq!(payload_for(&s, 1, 1, Mode::Exact, |k| format!("{k:?}")).unwrap().name, "Supermassive");
        s.mixer[1].effects.edit().push(slot(EffectKind::Eq, ""));
        assert_eq!(payload_for(&s, 1, 2, Mode::Exact, |_| "Fruity Parametric EQ 2".into()).unwrap().name, "Fruity Parametric EQ 2");
        assert!(payload_for(&s, 1, 9, Mode::Exact, |_| String::new()).is_none());
        assert!(payload_for(&s, 99, 0, Mode::Exact, |_| String::new()).is_none());
    }

    #[test]
    fn a_whole_track_payload() {
        let mut s = song();
        assert_eq!(track_payload_for(&s, 0, "Master").unwrap().name, "Master");
        assert_eq!(track_payload_for(&s, 3, "Master").unwrap().name, "Insert 3");
        s.mixer[3].name = "Drums".into();
        let p = track_payload_for(&s, 3, "Master").unwrap();
        assert_eq!(p.name, "Drums");
        assert!(p.whole_track);
        assert!(track_payload_for(&s, 99, "Master").is_none());
    }

    #[test]
    fn the_source_is_found_again_by_slot_or_identity() {
        let mut s = song();
        s.mixer[2].effects.edit().push(slot(EffectKind::Eq, "a"));
        s.mixer[2].effects.edit().push(slot(EffectKind::Compressor, "b"));
        let p = payload_for(&s, 2, 1, Mode::Exact, |_| String::new()).unwrap();
        assert_eq!(source_index(&s, &p), 1);
        // the chain changed: the effect moved to slot 0
        s.mixer[2].effects.edit().swap(0, 1);
        assert_eq!(source_index(&s, &p), 0);
        // it is gone
        s.mixer[2].effects.edit().clear();
        assert_eq!(source_index(&s, &p), -1);
        let mut bad = p.clone();
        bad.track = 99;
        assert_eq!(source_index(&s, &bad), -1);
    }

    #[test]
    fn a_menu_item_carries_its_key_and_is_enabled_by_either() {
        let m = menu_item("Save preset as...\tF4", false, true);
        assert_eq!(m.text, "Save preset as...");
        assert_eq!(m.shortcut, "F4");
        assert!(m.enabled());
        let m = menu_item("Plain", true, false);
        assert_eq!(m.shortcut, "");
        assert!(m.enabled());
        let m = menu_item("Dead", false, false);
        assert!(!m.enabled());
    }

    #[test]
    fn the_item_drag_starts_after_five_pixels_once() {
        let mut item = DragItem { started: false, payload: Some(Payload::default()) };
        assert!(item.drag(4).is_none());
        assert!(item.drag(5).is_some());
        assert!(item.drag(50).is_none()); // already started
        let mut none = DragItem::default();
        assert!(none.drag(50).is_none()); // nothing to drag
    }

    #[test]
    fn the_drag_timer_follows_cancels_or_drops() {
        let payload = Payload { name: "Delay".into(), ..Default::default() };
        let mut d = Drag::begin(payload.clone(), (3, 4));
        assert!(d.active());
        assert_eq!(d.tick(false, true, (10, 10)), DragTick::Following);
        assert_eq!(d.tick(false, false, (20, 30)), DragTick::Dropped(payload, (20, 30)));
        assert!(!d.active()); // the drop ends it
        let mut d = Drag::begin(Payload::default(), (0, 0));
        assert_eq!(d.tick(true, true, (0, 0)), DragTick::Cancelled);
        assert!(!d.active());
        // a tick with no drag in progress
        assert_eq!(Drag::default().tick(false, false, (0, 0)), DragTick::Cancelled);
    }

    struct FakeTarget {
        insert: i32,
        dropped: Vec<(Payload, (i32, i32))>,
    }

    impl Target for FakeTarget {
        fn slot_drop_at(&self, _local: (i32, i32)) -> (i32, i32) {
            (self.insert, -1)
        }
        fn slot_dropped(&mut self, payload: &Payload, local: (i32, i32)) {
            self.dropped.push((payload.clone(), local));
        }
    }

    #[test]
    fn a_drop_reaches_the_target() {
        let payload = Payload { track: 1, slot: 0, ..Default::default() };
        let mut t = FakeTarget { insert: -1, dropped: Vec::new() };
        assert!(!drop_at(Some(&mut t), &payload, (5, 5))); // nothing there
        assert!(t.dropped.is_empty());
        t.insert = 2;
        assert!(drop_at(Some(&mut t), &payload, (5, 5)));
        assert_eq!(t.dropped, vec![(payload, (5, 5))]);
        assert!(!drop_at(None, &Payload::default(), (0, 0)));
    }

    #[test]
    fn the_lynx_extra_is_on_by_default() {
        let was = slot_drag_copy();
        assert!(was);
        set_slot_drag_copy(false);
        assert!(!slot_drag_copy());
        set_slot_drag_copy(was);
    }

    struct FakeEngine {
        song: Song,
        frozen: Option<String>,
        /// The plugin's live state, when it differs from the song's slot.
        live: Option<EffectSlot>,
        copies: Vec<(i32, i32, i32, i32, Mode)>,
        undos: Vec<UndoName>,
        loaded: Vec<(i32, i32)>,
        fail_load: bool,
    }

    impl FakeEngine {
        fn new() -> Self {
            let mut song = Song::make_default();
            song.mixer = Song::default_mixer(4).into();
            song.mixer[1].effects.edit().push(EffectSlot { kind: EffectKind::Delay, ..Default::default() });
            Self { song, frozen: None, live: None, copies: Vec::new(), undos: Vec::new(), loaded: Vec::new(), fail_load: false }
        }
    }

    impl CopyEngine for FakeEngine {
        fn song(&self) -> &Song {
            &self.song
        }
        fn live_effect_slot(&self, track: i32, slot: i32) -> Option<EffectSlot> {
            self.live.clone().or_else(|| self.song.mixer[track as usize].effects.get(slot as usize).cloned())
        }
        fn frozen_insert(&self, _track: i32) -> Option<String> {
            self.frozen.clone()
        }
        fn copy_effect(&mut self, source: &EffectSlot, from_track: i32, from_index: i32, to_track: i32, row: i32, mode: Mode, undo: UndoName) -> Result {
            self.copies.push((from_track, from_index, to_track, row, mode));
            self.undos.push(undo);
            slot_copy::put(&mut self.song, source, from_track, from_index, to_track, row, mode)
        }
        fn load_mixer_track_state(&mut self, from: i32, to: i32) -> bool {
            self.loaded.push((from, to));
            !self.fail_load
        }
    }

    fn payload(e: &FakeEngine) -> Payload {
        payload_for(&e.song, 1, 0, Mode::FlPreset, |_| "Delay".into()).unwrap()
    }

    #[test]
    fn a_drop_copies_and_names_its_undo_step() {
        let mut e = FakeEngine::new();
        let p = payload(&e);
        let out = apply(&p, 2, -1, &mut e);
        assert_eq!(out.undo, UndoName::EffectAdd);
        assert_eq!(out.result.index, 0);
        assert!(out.notice.is_none() && out.error.is_none());
        assert_eq!(e.copies, vec![(1, 0, 2, -1, Mode::FlPreset)]);
        assert_eq!(e.song.mixer[2].effects.size(), 1);
    }

    #[test]
    fn replacing_a_slot_names_the_replace_step() {
        let mut e = FakeEngine::new();
        e.song.mixer[2].effects.edit().push(EffectSlot { kind: EffectKind::Reverb, row: 3, ..Default::default() });
        let p = payload(&e);
        let out = apply(&p, 2, 3, &mut e);
        assert_eq!(out.undo, UndoName::EffectReplace);
        assert!(out.result.replaced);
    }

    #[test]
    fn onto_itself_changes_nothing() {
        let mut e = FakeEngine::new();
        let p = payload(&e);
        let out = apply(&p, 1, 0, &mut e);
        assert_eq!(out.undo, UndoName::None);
        assert_eq!(out.result, Result::default());
        assert!(e.copies.is_empty());
    }

    #[test]
    fn a_full_insert_is_fls_error_box() {
        let mut e = FakeEngine::new();
        for row in 0..crate::effects_panel::FL_EFFECT_SLOTS {
            e.song.mixer[2].effects.edit().push(EffectSlot { kind: EffectKind::Eq, row, ..Default::default() });
        }
        let p = payload(&e);
        let out = apply(&p, 2, -1, &mut e);
        assert!(out.result.full);
        assert_eq!(out.error.as_deref(), Some(NO_FREE_SLOT_ERROR));
        assert_eq!(out.undo, UndoName::None);
        assert!(e.copies.is_empty());
    }

    #[test]
    fn a_frozen_insert_is_refused_with_a_notice() {
        let mut e = FakeEngine::new();
        e.frozen = Some("Bass".into());
        let p = payload(&e);
        let out = apply(&p, 2, -1, &mut e);
        assert_eq!(out.notice.as_deref(), Some("Bass is frozen with its effects: Unfreeze the track to edit them"));
        assert!(out.result.index == -1);
        assert!(e.copies.is_empty());
    }

    #[test]
    fn a_source_gone_during_the_drag_copies_nothing() {
        let mut e = FakeEngine::new();
        let mut p = payload(&e);
        p.instance = 999_999; // not there any more
        let out = apply(&p, 2, -1, &mut e);
        assert_eq!(out, ApplyOutcome::default());
        assert!(e.copies.is_empty());
    }

    #[test]
    fn the_live_plugin_state_is_what_travels() {
        let mut e = FakeEngine::new();
        let mut live = e.song.mixer[1].effects[0].clone();
        live.title = "Live title".into();
        live.mix = 0.25;
        e.live = Some(live);
        let p = payload(&e);
        apply(&p, 2, -1, &mut e);
        assert_eq!(e.song.mixer[2].effects[0].title, "Live title");
    }

    #[test]
    fn a_whole_track_loads_mixer_state() {
        let mut e = FakeEngine::new();
        e.song.mixer[1].name = "Drums".into();
        let p = track_payload_for(&e.song, 1, "Master").unwrap();
        let out = apply(&p, 3, -1, &mut e);
        assert_eq!(out.undo, UndoName::InsertState);
        assert_eq!(out.result.index, 0);
        assert_eq!(e.loaded, vec![(1, 3)]);
        // a frozen target is refused, a failed load changes nothing
        e.frozen = Some("Bass".into());
        assert!(apply(&p, 3, -1, &mut e).notice.is_some());
        e.frozen = None;
        e.fail_load = true;
        let out = apply(&p, 3, -1, &mut e);
        assert_eq!(out.undo, UndoName::InsertState);
        assert_eq!(out.result.index, -1);
    }

    // A fake component tree: nodes with bounds and an optional target id.
    struct Node {
        bounds: Rect,
        target: Option<i32>,
        parent: Option<usize>,
        children: Vec<usize>,
    }

    struct FakeTree {
        nodes: Vec<Node>,
    }

    impl FakeTree {
        fn leaf(&self, at: usize, point: (i32, i32)) -> Option<usize> {
            let n = &self.nodes[at];
            for &c in n.children.iter().rev() {
                if contains(self.nodes[c].bounds, point.0, point.1) {
                    return self.leaf(c, point);
                }
            }
            Some(at)
        }
    }

    impl TargetTree for FakeTree {
        type Id = usize;
        fn hit_at(&self, root: Self::Id, point: (i32, i32)) -> Option<Self::Id> {
            contains(self.nodes[root].bounds, point.0, point.1).then(|| self.leaf(root, point)).flatten()
        }
        fn target_at(&self, component: Self::Id) -> Option<i32> {
            self.nodes[component].target
        }
        fn parent(&self, component: Self::Id) -> Option<Self::Id> {
            self.nodes[component].parent
        }
        fn local_point(&self, component: Self::Id, from: Self::Id, point: (i32, i32)) -> (i32, i32) {
            let a = self.nodes[component].bounds;
            let b = self.nodes[from].bounds;
            (point.0 + b.x - a.x, point.1 + b.y - a.y)
        }
    }

    fn tree() -> FakeTree {
        // 0 root (0,0,300,300) · 1 strip (10,10,100,100) target 7 · 2 slot inside it (20,20,20,20) no target
        FakeTree {
            nodes: vec![
                Node { bounds: Rect::new(0, 0, 300, 300), target: None, parent: None, children: vec![1] },
                Node { bounds: Rect::new(10, 10, 100, 100), target: Some(7), parent: Some(0), children: vec![2] },
                Node { bounds: Rect::new(20, 20, 20, 20), target: None, parent: Some(1), children: vec![] },
            ],
        }
    }

    #[test]
    fn the_target_is_found_up_the_component_tree() {
        let t = tree();
        // a point in the slot: the slot has no target, its parent strip does, in the strip's coordinates
        assert_eq!(target_in(&t, 0, (25, 25)), Some((7, (15, 15))));
        // a point in the strip outside the slot
        assert_eq!(target_in(&t, 0, (100, 100)), Some((7, (90, 90))));
        // outside the strip: the root has no target
        assert_eq!(target_in(&t, 0, (200, 200)), None);
        // outside the root: no component
        assert_eq!(target_in(&t, 0, (500, 500)), None);
    }

    #[test]
    fn the_ghost_follows_the_mouse_at_the_grab_offset() {
        let d = Drag::begin(Payload { name: "Delay".into(), ..Payload::default() }, (3, 4));
        let ghost = d.follow((100, 200), Some((40, 20)));
        assert_eq!(ghost, GhostState { visible: true, position: (97, 196), size: (40, 20) });
        // no picture, or the checks' ghost off: hidden
        assert!(!d.follow((0, 0), None).visible);
        let mut quiet = d.clone();
        quiet.ghost = false;
        assert!(!quiet.follow((0, 0), Some((10, 10))).visible);
        assert!(!Drag::default().follow((0, 0), Some((10, 10))).visible);
    }

    #[test]
    fn the_hint_bar_text_while_dragging() {
        let d = Drag::begin(Payload { name: "Fruity Soft Clipper.fst".into(), ..Payload::default() }, (0, 0));
        assert_eq!(d.hint(400), Some(HintData { text: "Dragging Fruity Soft Clipper.fst".into(), timeout_ms: 400 }));
        assert_eq!(Drag::default().hint(400), None);
    }


    #[test]
    fn a_component_tree_finds_the_target_under_the_mouse() {
        // root 300x300: a strip at (10,10) 100x100 (target 7) holding a slot at (20,20) 20x20, and a plain box right of it
        let tree = ComponentTree {
            root: Component {
                bounds: Rect::new(0, 0, 300, 300),
                children: vec![
                    Component {
                        bounds: Rect::new(10, 10, 100, 100),
                        children: vec![Component { bounds: Rect::new(20, 20, 20, 20), ..Default::default() }],
                        target: Some(7),
                    },
                    Component { bounds: Rect::new(150, 10, 100, 100), ..Default::default() },
                ],
                target: None,
            },
        };
        assert_eq!(tree.target_at_point((25, 25)), Some((7, (15, 15)))); // the slot's parent, the strip
        assert_eq!(tree.target_at_point((100, 100)), Some((7, (90, 90))));
        assert_eq!(tree.target_at_point((200, 50)), None); // the plain box, no target up to the root
        assert_eq!(tree.target_at_point((500, 500)), None); // no component at all
        // the hit test is the deepest child, the last painted first (bounds are in the parent's
        // coordinates, so the slot sits at absolute (30,30)..(50,50) and (25,25) is the strip itself)
        assert_eq!(tree.hit_at(Vec::new(), (25, 25)), Some(vec![0]));
        assert_eq!(tree.hit_at(Vec::new(), (35, 35)), Some(vec![0, 0]));
        assert_eq!(tree.hit_at(Vec::new(), (200, 50)), Some(vec![1]));
        assert_eq!(tree.hit_at(Vec::new(), (500, 500)), None);
        assert_eq!(tree.parent(vec![0, 0]), Some(vec![0]));
        assert_eq!(tree.parent(Vec::new()), None);
    }

    #[test]
    fn overlapping_children_take_the_one_painted_last() {
        let tree = ComponentTree {
            root: Component {
                bounds: Rect::new(0, 0, 100, 100),
                children: vec![
                    Component { bounds: Rect::new(0, 0, 50, 50), target: Some(1), ..Default::default() },
                    Component { bounds: Rect::new(0, 0, 50, 50), target: Some(2), ..Default::default() },
                ],
                target: None,
            },
        };
        assert_eq!(tree.target_at_point((10, 10)), Some((2, (10, 10))));
        assert_eq!(tree.target_at_point((60, 60)), None);
    }

    // The host's engine, faked: it records the undo steps, notices and boxes.
    #[derive(Default)]
    struct FakeAudioEngine {
        song: Option<Song>,
        frozen: Option<String>,
        notices: Vec<(String, i32)>,
        boxes: Vec<MessageBox>,
        undos: Vec<UndoName>,
        loaded: Vec<(i32, i32)>,
    }

    impl FakeAudioEngine {
        fn new() -> Self {
            let mut e = Self::default();
            let mut song = Song::make_default();
            song.mixer = Song::default_mixer(4).into();
            song.mixer[1].effects.edit().push(EffectSlot { kind: EffectKind::Delay, ..Default::default() });
            e.song = Some(song);
            e
        }
    }

    impl AudioEngine for FakeAudioEngine {
        fn song(&self) -> &Song {
            self.song.as_ref().unwrap()
        }
        fn edit_song_structural(&mut self, undo: UndoName, edit: &mut dyn FnMut(&mut Song)) {
            self.undos.push(undo);
            edit(self.song.as_mut().unwrap());
        }
        fn live_effect_slot(&self, track: i32, slot: i32) -> Option<EffectSlot> {
            self.song().mixer[track as usize].effects.get(slot as usize).cloned()
        }
        fn frozen_insert(&self, _track: i32) -> Option<String> {
            self.frozen.clone()
        }
        fn load_mixer_track_state(&mut self, from: i32, to: i32) -> bool {
            self.loaded.push((from, to));
            true
        }
        fn post_notice(&mut self, text: &str, timeout_ms: i32) {
            self.notices.push((text.to_string(), timeout_ms));
        }
        fn show_message_box(&mut self, message: &MessageBox) {
            self.boxes.push(message.clone());
        }
    }

    #[test]
    fn the_real_copy_engine_edits_the_hosts_song() {
        let mut host = FakeAudioEngine::new();
        let payload = {
            let song = host.song();
            payload_for(song, 1, 0, Mode::FlPreset, |_| "Delay".into()).unwrap()
        };
        let out = apply_on(&payload, 2, -1, &mut host);
        assert_eq!(out.undo, UndoName::EffectAdd);
        assert_eq!(host.undos, vec![UndoName::EffectAdd]);
        assert_eq!(host.song().mixer[2].effects.size(), 1);
        assert!(host.notices.is_empty() && host.boxes.is_empty());
    }

    #[test]
    fn the_real_copy_engine_shows_the_frozen_notice_and_the_error_box() {
        let mut host = FakeAudioEngine::new();
        host.frozen = Some("Bass".into());
        let payload = {
            let song = host.song();
            payload_for(song, 1, 0, Mode::FlPreset, |_| "Delay".into()).unwrap()
        };
        apply_on(&payload, 2, -1, &mut host);
        assert_eq!(host.notices, vec![("Bass is frozen with its effects: Unfreeze the track to edit them".to_string(), 3000)]);
        assert!(host.undos.is_empty());
        // a full insert: FL's error box
        host.frozen = None;
        for row in 0..crate::effects_panel::FL_EFFECT_SLOTS {
            host.song.as_mut().unwrap().mixer[2].effects.edit().push(EffectSlot { kind: EffectKind::Eq, row, ..Default::default() });
        }
        apply_on(&payload, 2, -1, &mut host);
        assert_eq!(host.boxes, vec![MessageBox::error(NO_FREE_SLOT_ERROR)]);
        assert_eq!(host.boxes[0].title, "Error");
        assert_eq!(host.boxes[0].buttons, vec!["OK".to_string()]);
    }

    #[test]
    fn the_message_boxes() {
        let error = MessageBox::error(NO_FREE_SLOT_ERROR);
        assert!(error.warning && !error.remember);
        assert_eq!(error.default_button(), 1);
        let confirm = MessageBox::confirm_delete();
        assert_eq!(confirm.title, "Confirm");
        assert_eq!(confirm.buttons, vec!["OK".to_string(), "Cancel".to_string()]);
        assert!(confirm.remember);
        assert!(should_ask(false));
        assert!(!should_ask(true));
    }

    #[test]
    fn the_hint_bar_shows_a_hint_until_its_timeout() {
        let mut bar = HintBar::default();
        assert_eq!(bar.text_at(0), "");
        bar.post(HintData { text: "Dragging Delay".into(), timeout_ms: 400 }, 1000);
        assert_eq!(bar.text_at(1000), "Dragging Delay");
        assert_eq!(bar.text_at(1399), "Dragging Delay");
        assert_eq!(bar.text_at(1400), "");
        // a hint without a timeout stays; a new hint replaces the old
        bar.post(HintData { text: "Stays".into(), timeout_ms: 0 }, 2000);
        assert_eq!(bar.text_at(999_999), "Stays");
        bar.post(HintData { text: "New".into(), timeout_ms: 400 }, 3000);
        assert_eq!(bar.text_at(3000), "New");
        bar.clear();
        assert_eq!(bar.text_at(3000), "");
    }

    #[test]
    fn a_drop_found_through_the_component_tree_copies_on_the_real_engine() {
        // the whole chain: mouse -> ComponentTree (TargetTree) -> target id -> apply_on (EngineCopy)
        let strip = |x, target| Component {
            bounds: Rect::new(x, 10, 100, 100),
            children: vec![Component { bounds: Rect::new(20, 20, 20, 20), ..Default::default() }],
            target,
        };
        let tree = ComponentTree {
            root: Component {
                bounds: Rect::new(0, 0, 300, 300),
                children: vec![strip(10, Some(2)), strip(150, Some(3))],
                target: None,
            },
        };
        let mut host = FakeAudioEngine::new();
        let payload = {
            let song = host.song();
            payload_for(song, 1, 0, Mode::FlPreset, |_| "Delay".into()).unwrap()
        };
        // (35,35) is in strip 2's slot child: the walk climbs to the strip, local (25,25)
        let (to_track, local) = tree.target_at_point((35, 35)).unwrap();
        assert_eq!((to_track, local), (2, (25, 25)));
        apply_on(&payload, to_track, -1, &mut host);
        assert_eq!(host.undos, vec![UndoName::EffectAdd]);
        assert_eq!(host.song().mixer[2].effects.size(), 1);
        assert_eq!(host.song().mixer[3].effects.size(), 0);
    }

    #[test]
    fn the_hint_bar_expires_and_posts_a_drag() {
        let mut bar = HintBar::default();
        let drag = Drag::begin(Payload { name: "Delay".into(), ..Default::default() }, (0, 0));
        assert!(bar.show_drag(&drag, 400, 1000));
        assert_eq!(bar.text_at(1000), "Dragging Delay");
        assert!(!bar.expire(1399));
        assert!(bar.expire(1400));
        assert_eq!(bar.text_at(1400), "");
        assert!(!bar.show_drag(&Drag::default(), 400, 2000)); // no drag: nothing posted
        bar.post(HintData { text: "Stays".into(), timeout_ms: 0 }, 2000);
        assert!(!bar.expire(999_999)); // no timeout: never expires
    }

    #[test]
    fn the_ghost_window_shows_moves_and_hides() {
        let drag = Drag::begin(Payload { name: "Delay".into(), ..Default::default() }, (5, 6));
        let mut window = GhostWindow::default();
        assert!(!window.shown);
        let ghost = window.follow(&drag, (100, 200), Some((30, 10)));
        assert!(window.shown && ghost.state.visible);
        assert_eq!(ghost.state.position, (95, 194));
        window.follow(&drag, (110, 200), None); // no picture: hidden again
        assert!(!window.shown);
        window.follow(&drag, (110, 200), Some((30, 10)));
        assert!(window.shown);
        window.end();
        assert!(!window.shown && !window.ghost.state.visible);
        // an inactive drag never shows it
        window.follow(&Drag::default(), (0, 0), Some((30, 10)));
        assert!(!window.shown);
    }

    #[test]
    fn the_message_box_answer_remembers_only_an_accepted_choice() {
        let confirm = MessageBox::confirm_delete();
        assert_eq!(confirm.answer(1, true), MessageAnswer { accepted: true, remember_choice: true });
        assert_eq!(confirm.answer(1, false), MessageAnswer { accepted: true, remember_choice: false });
        assert_eq!(confirm.answer(2, true), MessageAnswer::default()); // Cancel: never remembered
        assert_eq!(confirm.answer(0, true), MessageAnswer::default());
        // a box without "remember" never remembers, even when accepted
        assert!(!MessageBox::error("x").answer(1, true).remember_choice);
    }

    #[test]
    fn the_ghost_window_state() {
        let drag = Drag::begin(Payload { name: "Delay".into(), ..Payload::default() }, (5, 6));
        let ghost = drag.ghost((100, 200), Some((30, 10)));
        assert_eq!(ghost.state.position, (95, 194));
        assert_eq!(ghost.state.size, (30, 10));
        assert!(ghost.state.visible);
        assert_eq!(ghost.opacity, 0.75);
        assert!(ghost.always_on_top && ghost.temporary && ghost.ignores_mouse);
        assert!(!drag.ghost((0, 0), None).state.visible);
    }

}
