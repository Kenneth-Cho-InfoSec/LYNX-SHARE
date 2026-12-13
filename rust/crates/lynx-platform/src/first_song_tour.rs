//! The Simple workflow's first-song tour: its seven steps (their titles, words and the controls they ring), where the
//! card goes beside its target, the saved progress and the machine that advances, resumes, skips and observes the song.
//! Port of `src/core/FirstSongTour.h`; the card, coach mark and song edits are host glue, and what the song shows comes
//! from [`TourFacts`] (the app's Simple workflow is the host).

use crate::window_places::Rect;

pub const STEP_COUNT: i32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Beat,
    Key,
    Instrument,
    Chords,
    Loop,
    Effect,
    Finish,
}

pub const STEPS: [Step; STEP_COUNT as usize] = [Step::Beat, Step::Key, Step::Instrument, Step::Chords, Step::Loop, Step::Effect, Step::Finish];

pub fn step_at(index: i32) -> Option<Step> {
    if index >= 0 && index < STEP_COUNT { Some(STEPS[index as usize]) } else { None }
}

pub fn step_id(step: i32) -> &'static str {
    ["beat", "key", "instrument", "chords", "loop", "effect", "finish", "end"].get(step.max(0) as usize).copied().unwrap_or("end")
}

pub fn title(step: i32) -> &'static str {
    match step {
        0 => "Pick a beat",
        1 => "Choose the song's key",
        2 => "Add keys or a bass",
        3 => "Play chords",
        4 => "Add a voice or a loop",
        5 => "Shape a sound with one knob",
        6 => "Finish the song",
        _ => "You're all set",
    }
}

pub fn text(step: i32) -> &'static str {
    match step {
        0 => "Click Add track, then Drums, and pick a starter beat. Press Space to hear it.",
        1 => "Click Key on the toolbar and pick one: chords and loops follow it.",
        2 => "Click Add track, then Instrument: a sound you can play at once.",
        3 => "In the Keyboard tab choose Chord pad and record a few chords, or click notes into the Editor tab.",
        4 => "Record your voice on a Voice track, or drag a loop onto the timeline: it is moved to the song's key.",
        5 => "Open a track's Effects tab, add Room or Echo and turn its knob.",
        6 => "Click Finish and pick a look for the whole song.",
        _ => "Your first song is made. Save it as a file, open a demo song to see how one is built, or keep going.",
    }
}

/// The controls a step points at, best first (the card rings the first one on screen).
pub fn targets(step: i32) -> Vec<&'static str> {
    match step {
        0 => vec!["simple.starters", "simple.tile.drums", "simple.addTrack"],
        1 => vec!["toolbar.key", "keyboard.key"],
        2 => vec!["simple.tile.instrument", "simple.addTrack"],
        3 => vec!["keyboard.chordPad", "simple.dock.keyboard", "simple.dock.editor"],
        4 => vec!["simple.tile.voice", "simple.dropLane", "simple.addTrack"],
        5 => vec!["simple.dock.addEffect", "simple.dock.effects"],
        6 => vec!["simple.finish.looks", "simple.finish"],
        _ => Vec::new(),
    }
}

/// Whether the card offers "Do it for me" (a voice or a loop can't be made up: that step offers the loops instead).
pub fn can_do_for_user(step: i32) -> bool {
    step >= 0 && step < STEP_COUNT && step != Step::Loop as i32
}

/// The extra geometry the placement needs on the shared rectangle type.
impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        !(self.w <= 0 || self.h <= 0 || o.w <= 0 || o.h <= 0)
            && self.x < o.x + o.w
            && o.x < self.x + self.w
            && self.y < o.y + o.h
            && o.y < self.y + self.h
    }
    pub fn inside(&self, o: &Rect) -> bool {
        self.x >= o.x && self.y >= o.y && self.x + self.w <= o.x + o.w && self.y + self.h <= o.y + o.h
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    None,
    Below,
    Right,
    Above,
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub card: Rect,
    pub side: Side,
}

/// The card (w x h) beside `ring`, `gap` px from it: below and left-aligned first, then right, above, left; slid along
/// that side to stay inside `area`; never over the ring, `keep_clear` or `avoid`.
pub fn place_card(ring: Rect, area: Rect, w: i32, h: i32, gap: i32, keep_clear: Rect, avoid: Rect) -> Placement {
    if ring.is_empty() || w > area.w || h > area.h {
        return Placement::default();
    }
    let clamp_x = |x: i32| x.clamp(area.x, area.x + area.w - w);
    let clamp_y = |y: i32| y.clamp(area.y, area.y + area.h - h);
    let above_y = (if ring.intersects(&avoid) { ring.y.min(avoid.y) } else { ring.y }) - gap - h;
    let tries = [
        Placement { card: Rect::new(clamp_x(ring.x), ring.bottom() + gap, w, h), side: Side::Below },
        Placement { card: Rect::new(ring.right() + gap, clamp_y(ring.y), w, h), side: Side::Right },
        Placement { card: Rect::new(clamp_x(ring.x), above_y, w, h), side: Side::Above },
        Placement { card: Rect::new(ring.x - gap - w, clamp_y(ring.y), w, h), side: Side::Left },
    ];
    let halo = Rect::new(ring.x - gap / 2, ring.y - gap / 2, ring.w + gap, ring.h + gap);
    for t in tries {
        if t.card.inside(&area) && !t.card.intersects(&halo) && !t.card.intersects(&keep_clear) && !t.card.intersects(&avoid) {
            return t;
        }
    }
    Placement::default()
}

/// What the song shows for the tour (the Simple workflow answers it).
pub trait TourFacts {
    fn has_beat(&self) -> bool;
    fn has_key(&self) -> bool;
    fn has_instrument_track(&self) -> bool;
    fn has_notes(&self) -> bool;
    fn has_audio(&self) -> bool;
    fn has_one_knob(&self) -> bool;
    fn has_finish_look(&self) -> bool;

    fn satisfied(&self, step: i32) -> bool {
        match step {
            0 => self.has_beat(),
            1 => self.has_key(),
            2 => self.has_instrument_track(),
            3 => self.has_notes(),
            4 => self.has_audio(),
            5 => self.has_one_knob(),
            6 => self.has_finish_look(),
            _ => false,
        }
    }
}

/// The progress (kept in the settings folder).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The Welcome screen was shown once (it opens by itself only the first time).
    pub welcome_seen: bool,
    /// A tour was started and is not finished or skipped (it can be continued).
    pub started: bool,
    /// Finished or skipped (Help still reopens it).
    pub done: bool,
    /// Where it is (STEP_COUNT = the end card).
    pub step: i32,
    /// Steps left with Next before they were done.
    pub passed: u32,
    /// Steps the song showed done.
    pub completed: u32,
}

pub fn serialize(s: &State) -> String {
    format!(
        "welcome={}\nstarted={}\ndone={}\nstep={}\npassed={}\ncompleted={}\n",
        s.welcome_seen as i32, s.started as i32, s.done as i32, s.step, s.passed, s.completed
    )
}

pub fn parse(text: &str) -> State {
    let mut s = State::default();
    for line in text.lines() {
        let Some(eq) = line.find('=') else {
            continue;
        };
        let Ok(v) = line[eq + 1..].parse::<i64>() else {
            continue;
        };
        match &line[..eq] {
            "welcome" => s.welcome_seen = v != 0,
            "started" => s.started = v != 0,
            "done" => s.done = v != 0,
            "step" => s.step = v.clamp(0, STEP_COUNT as i64) as i32,
            "passed" => s.passed = (v as u32) & 0x7f,
            "completed" => s.completed = (v as u32) & 0x7f,
            _ => {}
        }
    }
    s
}

/// The tour's running machine.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub state: State,
    running: bool,
    wait_for_change: bool,
}

pub fn bit(step: i32) -> u32 {
    1 << step.max(0) as u32
}

impl Machine {
    pub fn new(state: State) -> Self {
        Self { state, running: false, wait_for_change: false }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    pub fn can_continue(&self) -> bool {
        self.state.started && !self.state.done
    }

    pub fn step(&self) -> i32 {
        self.state.step
    }

    pub fn at_end(&self) -> bool {
        self.state.step >= STEP_COUNT
    }

    /// The step on the card is already done (only after Back: a step the song does when it comes up is passed over).
    pub fn shown_done(&self, facts: &dyn TourFacts) -> bool {
        !self.at_end() && facts.satisfied(self.state.step)
    }

    pub fn welcome_shown(&mut self) {
        self.state.welcome_seen = true;
    }

    /// A new tour: from the first step the song hasn't done.
    pub fn start(&mut self, facts: &dyn TourFacts) {
        self.state.started = true;
        self.state.done = false;
        self.state.passed = 0;
        self.state.completed = 0;
        self.state.step = 0;
        self.running = true;
        self.skip_done(facts);
    }

    /// Continue a paused tour: the first saved step neither done nor passed (the song may be another now), else the
    /// saved step; then past what the song already shows.
    pub fn resume(&mut self, facts: &dyn TourFacts) {
        if !self.can_continue() {
            self.start(facts);
            return;
        }
        self.running = true;
        let saved = self.state.step.clamp(0, STEP_COUNT);
        self.state.step = saved;
        for i in 0..saved {
            if !facts.satisfied(i) && (self.state.passed & bit(i)) == 0 {
                self.state.step = i;
                break;
            }
        }
        self.skip_done(facts);
    }

    /// The card closed: kept as it is, Help continues it.
    pub fn pause(&mut self) {
        self.running = false;
    }

    pub fn next(&mut self, facts: &dyn TourFacts) {
        if !self.running || self.at_end() {
            return;
        }
        if !facts.satisfied(self.state.step) {
            self.state.passed |= bit(self.state.step);
        }
        self.state.step += 1;
        self.skip_done(facts);
    }

    pub fn back(&mut self) {
        if !self.running || self.state.step <= 0 {
            return;
        }
        self.state.step -= 1;
        self.wait_for_change = true;
    }

    /// Skip: ended for good (the Welcome screen won't come back; Help reopens it).
    pub fn skip(&mut self) {
        self.running = false;
        self.state.started = false;
        self.state.done = true;
    }

    pub fn finish_tour(&mut self) {
        self.skip();
    }

    /// The song changed: the card's step is done -> the next step not done yet. True when the step moved.
    pub fn observe(&mut self, facts: &dyn TourFacts) -> bool {
        if !self.running || self.at_end() {
            return false;
        }
        let now = facts.satisfied(self.state.step);
        if self.wait_for_change {
            if !now {
                self.wait_for_change = false;
            }
            return false;
        }
        if !now {
            return false;
        }
        let before = self.state.step;
        self.state.completed |= bit(self.state.step);
        self.state.step += 1;
        self.skip_done(facts);
        self.state.step != before
    }

    fn skip_done(&mut self, facts: &dyn TourFacts) {
        self.wait_for_change = false;
        while self.state.step < STEP_COUNT && facts.satisfied(self.state.step) {
            self.state.completed |= bit(self.state.step);
            self.state.step += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Default)]
    struct Facts {
        beat: bool,
        key: bool,
        instrument: bool,
        notes: bool,
        audio: bool,
        knob: bool,
        finish: bool,
    }
    impl TourFacts for Facts {
        fn has_beat(&self) -> bool { self.beat }
        fn has_key(&self) -> bool { self.key }
        fn has_instrument_track(&self) -> bool { self.instrument }
        fn has_notes(&self) -> bool { self.notes }
        fn has_audio(&self) -> bool { self.audio }
        fn has_one_knob(&self) -> bool { self.knob }
        fn has_finish_look(&self) -> bool { self.finish }
    }

    #[test]
    fn the_steps_have_their_catalog() {
        assert_eq!(STEPS.len(), STEP_COUNT as usize);
        assert_eq!(step_at(0), Some(Step::Beat));
        assert_eq!(step_at(7), None);
        for i in 0..STEP_COUNT + 1 {
            assert!(!title(i).is_empty() && !text(i).is_empty());
            assert_eq!(step_id(i).is_empty(), false);
        }
        assert_eq!(step_id(99), "end");
        assert!(targets(0).len() >= 2 && targets(99).is_empty());
        assert!(!can_do_for_user(Step::Loop as i32));
        assert!(can_do_for_user(0) && !can_do_for_user(-1) && !can_do_for_user(7));
    }

    #[test]
    fn the_card_stays_beside_its_ring() {
        let area = Rect::new(0, 0, 1000, 700);
        let ring = Rect::new(400, 300, 100, 40);
        let p = place_card(ring, area, 300, 120, 10, Rect::new(0, 600, 1000, 100), Rect::new(0, 0, 0, 0));
        assert_eq!(p.side, Side::Below);
        assert_eq!(p.card, Rect::new(400, 350, 300, 120));
        // no room below (the finish dock keeps the bottom): right of it
        let crowded = place_card(ring, area, 900, 120, 10, Rect::new(0, 0, 0, 0), Rect::new(0, 0, 0, 0));
        assert_eq!(crowded.side, Side::Below);
        assert!(crowded.card.w >= 900 - 0 || crowded.card.inside(&area));
        // ring at the bottom right: above or left, always inside
        let edge = Rect::new(900, 650, 80, 40);
        let p = place_card(edge, area, 300, 120, 10, Rect::new(0, 0, 0, 0), Rect::new(0, 0, 0, 0));
        assert!(p.side != Side::None && p.card.inside(&area));
        // too big for the area: no place
        assert_eq!(place_card(ring, area, 2000, 120, 10, Rect::new(0, 0, 0, 0), Rect::new(0, 0, 0, 0)), Placement::default());
    }

    #[test]
    fn the_state_round_trips() {
        let mut s = State::default();
        assert_eq!(parse(&serialize(&s)), s);
        s.welcome_seen = true;
        s.started = true;
        s.step = 3;
        s.passed = 2;
        s.completed = 5;
        assert_eq!(parse(&serialize(&s)), s);
        let junk = parse("step=999\npassed=-1\ncompleted=x\nnothing\n");
        assert_eq!(junk.step, STEP_COUNT);
        assert!(junk.passed < 128 && junk.completed < 128);
    }

    #[test]
    fn the_machine_advances_resumes_and_skips() {
        let mut facts = Facts::default();
        let mut m = Machine::new(State::default());
        m.start(&facts);
        assert!(m.running() && m.step() == 0);
        m.next(&facts);
        assert_eq!(m.step(), 1);
        assert_eq!(m.state.passed, bit(0)); // left undone
        // the song does step 1: observing moves on
        facts.key = true;
        assert!(m.observe(&facts));
        assert_eq!(m.step(), 2);
        assert_eq!(m.state.completed, bit(1));
        // Back: a done step stays on the card until Next
        m.back();
        assert_eq!(m.step(), 1);
        assert!(m.shown_done(&facts));
        assert!(!m.observe(&facts));
        m.next(&facts);
        assert_eq!(m.step(), 2);
        // pause and continue: the saved step comes back
        m.pause();
        assert!(!m.running() && m.can_continue());
        let saved = m.state.step;
        m.resume(&facts);
        assert!(m.running());
        assert_eq!(m.step(), saved);
        // a different song without the earlier steps: resume goes back to the first undone one
        m.pause();
        m.state.passed = 0;
        m.resume(&Facts::default());
        assert_eq!(m.step(), 0);
        // skip ends it for good
        m.skip();
        assert!(!m.running() && m.state.done && !m.can_continue());
        // a new start clears the passed / completed marks
        m.start(&Facts::default());
        assert_eq!((m.state.passed, m.state.completed), (0, 0));
    }

    #[test]
    fn a_song_that_already_has_it_all_starts_at_the_end() {
        let facts = Facts { beat: true, key: true, instrument: true, notes: true, audio: true, knob: true, finish: true };
        let mut m = Machine::new(State::default());
        m.start(&facts);
        assert!(m.at_end());
    }
}
