//! First-run onboarding: the five "Where are you coming from?" choices (their layout and starter), what to do at
//! start-up, the "Next: 3 things to try" items and when they tick, the empty-state hints, the contextual tips and their
//! gate, and the kept state (onboarding.txt). Port of `src/core/Onboarding.h`; the cards and their widgets are host
//! glue. The Simple-track facts the items read come from [`SimpleTracks`] (the app's Simple workflow is the host).

use lynx_core::layoutstyle::Style;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    None,
    Mobile,
    Fl,
    Live,
    Timeline,
    Newcomer,
}

pub const CHOICE_COUNT: i32 = 5;

pub fn choice_at(index: i32) -> Choice {
    match index {
        0 => Choice::Mobile,
        1 => Choice::Fl,
        2 => Choice::Live,
        3 => Choice::Timeline,
        4 => Choice::Newcomer,
        _ => Choice::None,
    }
}

pub fn choice_id(c: Choice) -> &'static str {
    match c {
        Choice::Mobile => "mobile",
        Choice::Fl => "fl",
        Choice::Live => "live",
        Choice::Timeline => "timeline",
        Choice::Newcomer => "new",
        Choice::None => "",
    }
}

pub fn choice_from_id(id: &str) -> Choice {
    for i in 0..CHOICE_COUNT {
        let c = choice_at(i);
        if id == choice_id(c) {
            return c;
        }
    }
    Choice::None
}

pub fn choice_title(c: Choice) -> &'static str {
    match c {
        Choice::Mobile => "BandLab, FL Studio Mobile or GarageBand",
        Choice::Fl => "FL Studio",
        Choice::Live => "Ableton Live or Bitwig",
        Choice::Timeline => "Logic, Cubase, Reaper, Pro Tools or Studio One",
        Choice::Newcomer => "I'm new to making music",
        Choice::None => "",
    }
}

pub fn choice_text(c: Choice) -> &'static str {
    match c {
        Choice::Mobile => "A mobile or simple app. Simple layout: tracks, loops, a drum machine and quick recording.",
        Choice::Fl => "Pattern layout: Channel Rack, Piano roll, Playlist and Mixer, with FL's shortcuts. Your .flp projects open.",
        Choice::Live => "Clip-launch layout: a clip grid with scenes beside the arrangement. Your .als sets open.",
        Choice::Timeline => "Simple layout with the Mixer at hand: one track per instrument on a timeline.",
        Choice::Newcomer => "Simple layout and a short first-song tour (about five minutes).",
        Choice::None => "",
    }
}

/// The layout a choice opens; no choice keeps the Pattern layout (LYNX's default).
pub fn layout_for(c: Choice) -> Style {
    match c {
        Choice::Mobile | Choice::Timeline | Choice::Newcomer => Style::Simple,
        Choice::Live => Style::ClipLaunch,
        _ => Style::Pattern,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Starter {
    #[default]
    None,
    StarterBeat,
    NewTrackCard,
    Tour,
}

pub fn starter_for(c: Choice) -> Starter {
    match c {
        Choice::Mobile => Starter::StarterBeat,
        Choice::Timeline => Starter::NewTrackCard,
        Choice::Newcomer => Starter::Tour,
        _ => Starter::None,
    }
}

pub fn shows_mixer(c: Choice) -> bool {
    c == Choice::Timeline
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartAction {
    #[default]
    None,
    WelcomeCard,
    SetupWizard,
}

/// What start-up does: `setup_done` (setup-done.txt exists), `had_profile` (UI settings already there on an upgrade),
/// `welcome_pending` (the card was shown and not answered).
pub fn start_action(setup_done: bool, had_profile: bool, welcome_pending: bool) -> StartAction {
    if setup_done {
        return StartAction::None;
    }
    if welcome_pending {
        return StartAction::WelcomeCard;
    }
    if had_profile { StartAction::SetupWizard } else { StartAction::WelcomeCard }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Play,
    AddLoop,
    RecordVoice,
    Steps,
    OpenFlp,
    Plugins,
    SlotClip,
    LaunchScene,
    OpenAls,
    InstrumentTrack,
    RecordAudio,
    OpenMixer,
}

pub const ITEM_COUNT: usize = 12;

pub fn next3(c: Choice) -> Vec<Item> {
    use Item::*;
    match c {
        Choice::Mobile => vec![Play, AddLoop, RecordVoice],
        Choice::Fl => vec![Steps, OpenFlp, Plugins],
        Choice::Live => vec![SlotClip, LaunchScene, OpenAls],
        Choice::Timeline => vec![InstrumentTrack, RecordAudio, OpenMixer],
        _ => Vec::new(),
    }
}

/// The group a window without a remembered choice uses (Help › Getting started): its layout's.
pub fn choice_for_layout(s: Style) -> Choice {
    match s {
        Style::Simple => Choice::Mobile,
        Style::ClipLaunch => Choice::Live,
        Style::Pattern => Choice::Fl,
    }
}

pub fn item_id(i: Item) -> &'static str {
    use Item::*;
    match i {
        Play => "play",
        AddLoop => "addLoop",
        RecordVoice => "recordVoice",
        Steps => "steps",
        OpenFlp => "openFlp",
        Plugins => "plugins",
        SlotClip => "slotClip",
        LaunchScene => "launchScene",
        OpenAls => "openAls",
        InstrumentTrack => "instrumentTrack",
        RecordAudio => "recordAudio",
        OpenMixer => "openMixer",
    }
}

pub fn item_text(i: Item) -> &'static str {
    use Item::*;
    match i {
        Play => "Press Space to hear the starter beat",
        AddLoop => "Add a loop: drag one onto the timeline",
        RecordVoice => "Record your voice on a new Voice track",
        Steps => "Click steps in the Channel Rack to make a beat",
        OpenFlp => "Open one of your .flp projects",
        Plugins => "Find your plugins (VST, CLAP)",
        SlotClip => "Drag a loop into a slot of the clip grid",
        LaunchScene => "Launch a clip or a scene",
        OpenAls => "Open one of your .als sets",
        InstrumentTrack => "Add an instrument track and play it with the computer keys",
        RecordAudio => "Record audio on a Voice or Guitar track",
        OpenMixer => "Open the Mixer (F9)",
    }
}

/// The item's button, which does the first click for the user.
pub fn item_action(i: Item) -> Option<&'static str> {
    use Item::*;
    match i {
        Play => Some("Play"),
        AddLoop => Some("Open Loops"),
        RecordVoice | RecordAudio => Some("+ Voice track"),
        Steps => Some("Channel Rack"),
        OpenFlp | OpenAls => Some("Open..."),
        Plugins => Some("Plugin folders..."),
        SlotClip => Some("Browse loops"),
        LaunchScene => None,
        InstrumentTrack => Some("+ Instrument"),
        OpenMixer => Some("Mixer"),
    }
}

pub fn next3_subtitle(c: Choice) -> &'static str {
    match c {
        Choice::Mobile => "Your starter beat is ready in the Simple layout.",
        Choice::Fl => "Works like FL Studio. LYNX's additions: Options › LYNX extras.",
        Choice::Live => "The Clip-launch layout: clips and scenes beside the arrangement.",
        Choice::Timeline => "One track per instrument, with the Mixer at hand.",
        _ => "",
    }
}

/// What the window knows beyond the song (sticky: once seen, an item stays ticked).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub played: bool,
    pub mixer_shown: bool,
    pub scene_launched: bool,
    pub opened_flp: bool,
    pub opened_als: bool,
    pub plugins: i32,
}

/// A Simple track's kind (the app's Simple workflow knows it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimpleTrackKind {
    Audio,
    Instrument,
    Sampler,
    Other,
}

/// The Simple workflow's track facts (the host answers; a fake in tests).
pub trait SimpleTracks {
    fn kind_of(&self, track: i32) -> SimpleTrackKind;
    fn insert_of(&self, track: i32) -> i32;
    fn is_empty_song(&self) -> bool;
}

impl SimpleTracks for () {
    fn kind_of(&self, _track: i32) -> SimpleTrackKind {
        SimpleTrackKind::Other
    }
    fn insert_of(&self, _track: i32) -> i32 {
        -1
    }
    fn is_empty_song(&self) -> bool {
        false
    }
}

pub fn has_audio_clip(song: &Song) -> bool {
    song.playlist.as_slice().iter().any(|c| c.kind == ClipKind::Audio)
}

/// An audio clip on a Simple audio track that records an input.
pub fn has_recorded_track(song: &Song, simple: &dyn SimpleTracks) -> bool {
    for c in song.playlist.as_slice() {
        if c.kind == ClipKind::Audio && simple.kind_of(c.track) == SimpleTrackKind::Audio {
            let insert = simple.insert_of(c.track);
            if insert >= 0 && (insert as usize) < song.mixer.size() && song.mixer.as_slice()[insert as usize].input_channel >= 0 {
                return true;
            }
        }
    }
    false
}

pub fn any_pattern_has_notes(song: &Song) -> bool {
    song.patterns.iter().any(|p| !p.notes.is_empty())
}

pub fn has_instrument_track(song: &Song, simple: &dyn SimpleTracks) -> bool {
    for t in 0..song.playlist_tracks.len() as i32 {
        let k = simple.kind_of(t);
        if k == SimpleTrackKind::Instrument || k == SimpleTrackKind::Sampler {
            return true;
        }
    }
    false
}

pub fn grid_has_clip(song: &Song) -> bool {
    song.clip_grid.as_ref().map(|g| !g.clips.is_empty()).unwrap_or(false)
}

pub fn satisfied(i: Item, song: &Song, ctx: Context, simple: &dyn SimpleTracks) -> bool {
    use Item::*;
    match i {
        Play => ctx.played,
        AddLoop => has_audio_clip(song) || grid_has_clip(song),
        RecordVoice | RecordAudio => has_recorded_track(song, simple),
        Steps => any_pattern_has_notes(song),
        OpenFlp => ctx.opened_flp,
        Plugins => ctx.plugins > 0,
        SlotClip => grid_has_clip(song),
        LaunchScene => ctx.scene_launched,
        OpenAls => ctx.opened_als,
        InstrumentTrack => has_instrument_track(song, simple),
        OpenMixer => ctx.mixer_shown,
    }
}

/// No clip in any arrangement (the clip grid's own clips do not count).
pub fn playlist_empty(song: &Song) -> bool {
    if !song.playlist.is_empty() {
        return false;
    }
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement && !a.clips.is_empty() {
            return false;
        }
    }
    true
}

pub fn clip_grid_empty(song: &Song) -> bool {
    !grid_has_clip(song)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmptyHint {
    #[default]
    None,
    Playlist,
    ClipGrid,
    Simple,
}

/// The hint an empty view shows (`simple_card_showing`: the Simple layout already shows its own card).
pub fn empty_hint_for(style: Style, song: &Song, simple_card_showing: bool, hints_on: bool, simple: &dyn SimpleTracks) -> EmptyHint {
    if !hints_on {
        return EmptyHint::None;
    }
    match style {
        Style::Pattern => {
            if playlist_empty(song) { EmptyHint::Playlist } else { EmptyHint::None }
        }
        Style::ClipLaunch => {
            if clip_grid_empty(song) && playlist_empty(song) { EmptyHint::ClipGrid } else { EmptyHint::None }
        }
        Style::Simple => {
            if !simple_card_showing && simple.is_empty_song() { EmptyHint::Simple } else { EmptyHint::None }
        }
    }
}

pub fn empty_title(h: EmptyHint) -> &'static str {
    match h {
        EmptyHint::Playlist => "Your song is built here",
        EmptyHint::ClipGrid => "Launch clips from this grid",
        EmptyHint::Simple => "Drag a loop here",
        EmptyHint::None => "",
    }
}

pub fn empty_text(h: EmptyHint) -> &'static str {
    match h {
        EmptyHint::Playlist => "Click in the Playlist to place the pattern you're editing, or drag a loop, audio or MIDI file in from the Browser.",
        EmptyHint::ClipGrid => "Drag a loop or a sample from the Browser into any slot. Double-click an empty slot for a new MIDI clip. The play button at the end of a row launches the whole scene.",
        EmptyHint::Simple => "Drop a loop, an audio or a MIDI file on the timeline, or add a track: drums, an instrument or your voice.",
        EmptyHint::None => "",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    SongModeEmpty,
    RecordNoInput,
    MixerRouting,
    PianoRoll,
    Tracker,
    DeviceView,
    AutomationLanes,
}

pub const TIP_COUNT: usize = 7;

pub fn is_window_tip(t: Tip) -> bool {
    t as i32 >= Tip::MixerRouting as i32
}

pub fn tip_id(t: Tip) -> &'static str {
    match t {
        Tip::SongModeEmpty => "songModeEmpty",
        Tip::RecordNoInput => "recordNoInput",
        Tip::MixerRouting => "mixerRouting",
        Tip::PianoRoll => "pianoRoll",
        Tip::Tracker => "tracker",
        Tip::DeviceView => "deviceView",
        Tip::AutomationLanes => "automationLanes",
    }
}

pub fn tip_title(t: Tip) -> &'static str {
    match t {
        Tip::SongModeEmpty => "Nothing to play in Song mode yet",
        Tip::RecordNoInput => "No input to record from yet",
        Tip::MixerRouting => "Tip: how sound reaches the Mixer",
        Tip::PianoRoll => "Tip: drawing notes",
        Tip::Tracker => "Tip: typing notes in the Tracker",
        Tip::DeviceView => "Tip: a track's devices",
        Tip::AutomationLanes => "Tip: automation lanes",
    }
}

pub fn tip_text(t: Tip) -> &'static str {
    match t {
        Tip::SongModeEmpty => "Song mode plays the Playlist, and it's empty. Switch to Pattern to hear the pattern you're editing, or place it in the Playlist.",
        Tip::RecordNoInput => "To record your voice or an instrument, choose an input in the audio settings and arm a track. Notes from the computer keys or a MIDI keyboard record without one.",
        Tip::MixerRouting => "Each channel plays into the insert in its box in the Channel rack; Playlist tracks only hold clips. To send an insert into another, select it, then click the arrow at the bottom of the other one. Right-click the arrow for a sidechain.",
        Tip::PianoRoll => "Click to draw a note and right-click to delete it. The lane at the bottom sets each note's velocity.",
        Tip::Tracker => "Turn Edit on and type notes with the typing keyboard's two rows. 1 ends a note; the hint bar names the field under the cursor.",
        Tip::DeviceView => "The selected track's instrument and effects, in the order the sound goes through them. Drop an effect from the Browser onto the row to add it.",
        Tip::AutomationLanes => "Each lane under a track draws one control's automation. Click to add a point, drag to move it, right-click for its menu.",
    }
}

pub fn tip_action(t: Tip) -> &'static str {
    match t {
        Tip::SongModeEmpty => "Switch to Pattern",
        Tip::RecordNoInput => "Audio settings...",
        _ => "How to use this...",
    }
}

/// Play pressed in Song mode, in the Pattern layout, with nothing in the Playlist.
pub fn song_mode_empty_signal(song_mode: bool, song: &Song, style: Style) -> bool {
    song_mode && style == Style::Pattern && playlist_empty(song)
}

/// Record pressed to record audio with no input to record from: no input channels, or nothing armed.
pub fn record_no_input_signal(record_audio: bool, record_notes: bool, simple_layout: bool, input_channels: i32, any_armed: bool) -> bool {
    if !record_audio || (record_notes && !simple_layout) {
        return false;
    }
    input_channels <= 0 || !any_armed
}

/// What is kept (onboarding.txt in the settings folder).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The welcome card's answer ("" = none yet; "skip" = skipped).
    pub choice: String,
    /// The card was shown and not answered yet.
    pub pending: bool,
    /// × on the Next-3 card.
    pub next3_hidden: bool,
    /// Next-3 items seen done (a bit per item).
    pub ticked: u32,
    /// "No more tips".
    pub tips_off: bool,
    /// Tips retired with "Got it" (a bit per tip).
    pub tips_seen: u32,
    /// Help › "Show tips and hints" unticked.
    pub hints_off: bool,
}

pub fn serialize(s: &State) -> String {
    format!(
        "choice={}\npending={}\nnext3Hidden={}\nticked={}\ntipsOff={}\ntipsSeen={}\nhintsOff={}\n",
        s.choice,
        s.pending as i32,
        s.next3_hidden as i32,
        s.ticked,
        s.tips_off as i32,
        s.tips_seen,
        s.hints_off as i32
    )
}

pub fn parse(text: &str) -> State {
    let mut s = State::default();
    for raw in text.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let Some(eq) = line.find('=') else {
            continue;
        };
        let name = &line[..eq];
        let value = &line[eq + 1..];
        if name == "choice" {
            if value == "skip" || choice_from_id(value) != Choice::None {
                s.choice = value.to_string();
            }
            continue;
        }
        let Ok(v) = value.parse::<i64>() else {
            continue;
        };
        match name {
            "pending" => s.pending = v != 0,
            "next3Hidden" => s.next3_hidden = v != 0,
            "ticked" => s.ticked = (v as u32) & ((1 << ITEM_COUNT) - 1),
            "tipsOff" => s.tips_off = v != 0,
            "tipsSeen" => s.tips_seen = (v as u32) & ((1 << TIP_COUNT) - 1),
            "hintsOff" => s.hints_off = v != 0,
            _ => {}
        }
    }
    s
}

pub fn chosen(s: &State) -> Choice {
    choice_from_id(&s.choice)
}

/// The welcome card was answered: a choice, or Skip / × / Esc.
pub fn answer(s: &mut State, c: Choice) {
    s.choice = if c == Choice::None { "skip".to_string() } else { choice_id(c).to_string() };
    s.pending = false;
    s.next3_hidden = false;
}

/// Ticks the Next-3 items from the song and the window (sticky), and says whether all are done.
pub fn tick(s: &mut State, c: Choice, song: &Song, ctx: Context, simple: &dyn SimpleTracks) -> bool {
    let items = next3(c);
    let mut all = !items.is_empty();
    for i in items {
        if satisfied(i, song, ctx, simple) {
            s.ticked |= 1 << (i as u32);
        }
        all = all && (s.ticked & (1 << (i as u32))) != 0;
    }
    all
}

pub fn ticked(s: &State, i: Item) -> bool {
    (s.ticked & (1 << (i as u32))) != 0
}

/// At most one tip per session, never one retired, none after "No more tips" or with the hints off.
#[derive(Clone, Copy, Debug, Default)]
pub struct TipGate {
    shown_this_session: bool,
}

impl TipGate {
    pub fn can_show(&self, t: Tip, s: &State) -> bool {
        !self.shown_this_session && !s.tips_off && !s.hints_off && (s.tips_seen & (1 << (t as u32))) == 0
    }

    pub fn shown(&mut self) {
        self.shown_this_session = true;
    }

    /// A window tip shows the first time its window opens (once ever: retired as it shows), with no other tip on screen.
    pub fn can_show_window_tip(t: Tip, s: &State, other_tip_shown: bool) -> bool {
        is_window_tip(t) && !other_tip_shown && !s.tips_off && !s.hints_off && (s.tips_seen & (1 << (t as u32))) == 0
    }

    pub fn shown_for_check(&self) -> bool {
        self.shown_this_session
    }

    pub fn got_it(s: &mut State, t: Tip) {
        s.tips_seen |= 1 << (t as u32);
    }

    pub fn no_more_tips(s: &mut State) {
        s.tips_off = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;

    #[derive(Default)]
    struct Tracks {
        kinds: std::collections::BTreeMap<i32, SimpleTrackKind>,
        inserts: std::collections::BTreeMap<i32, i32>,
        empty: bool,
    }
    impl SimpleTracks for Tracks {
        fn kind_of(&self, track: i32) -> SimpleTrackKind {
            self.kinds.get(&track).copied().unwrap_or(SimpleTrackKind::Other)
        }
        fn insert_of(&self, track: i32) -> i32 {
            self.inserts.get(&track).copied().unwrap_or(-1)
        }
        fn is_empty_song(&self) -> bool {
            self.empty
        }
    }

    fn empty() -> Song {
        let mut s = Song::default();
        s.mixer.resize(2, Default::default());
        s
    }

    fn audio_clip(track: i32) -> Clip {
        Clip { kind: ClipKind::Audio, track, length: 4 * 960, ..Clip::default() }
    }

    #[test]
    fn a_fresh_profile_shows_the_card_and_an_upgrade_does_not() {
        assert_eq!(start_action(false, false, false), StartAction::WelcomeCard);
        assert_eq!(start_action(true, true, false), StartAction::None);
        assert_eq!(start_action(true, false, false), StartAction::None);
        assert_eq!(start_action(true, true, true), StartAction::None);
        assert_eq!(start_action(false, true, false), StartAction::SetupWizard);
        assert_eq!(start_action(false, true, true), StartAction::WelcomeCard);
    }

    #[test]
    fn each_choice_has_its_layout_starter_and_next3() {
        assert_eq!(CHOICE_COUNT, 5);
        assert_eq!(layout_for(Choice::Mobile), Style::Simple);
        assert_eq!(layout_for(Choice::Fl), Style::Pattern);
        assert_eq!(layout_for(Choice::Live), Style::ClipLaunch);
        assert_eq!(layout_for(Choice::Timeline), Style::Simple);
        assert_eq!(layout_for(Choice::Newcomer), Style::Simple);
        assert_eq!(starter_for(Choice::Mobile), Starter::StarterBeat);
        assert_eq!(starter_for(Choice::Fl), Starter::None);
        assert_eq!(starter_for(Choice::Timeline), Starter::NewTrackCard);
        assert_eq!(starter_for(Choice::Newcomer), Starter::Tour);
        assert!(shows_mixer(Choice::Timeline));
        for c in [Choice::Mobile, Choice::Fl, Choice::Live, Choice::Newcomer] {
            assert!(!shows_mixer(c));
        }
        for i in 0..CHOICE_COUNT {
            let c = choice_at(i);
            assert_eq!(choice_from_id(choice_id(c)), c);
            assert!(choice_title(c).len() > 3 && choice_text(c).len() > 20);
            assert_eq!(next3(c).len(), if c == Choice::Newcomer { 0 } else { 3 });
        }
        assert_eq!(next3(Choice::Mobile), vec![Item::Play, Item::AddLoop, Item::RecordVoice]);
        assert_eq!(choice_at(5), Choice::None);
        assert_eq!(choice_at(-1), Choice::None);
        assert_eq!(choice_from_id("nonsense"), Choice::None);
        assert_eq!(choice_for_layout(Style::Simple), Choice::Mobile);
    }

    #[test]
    fn skip_keeps_the_pattern_layout() {
        assert_eq!(layout_for(Choice::None), Style::Pattern);
        assert_eq!(starter_for(Choice::None), Starter::None);
        assert!(!shows_mixer(Choice::None));
        assert!(next3(Choice::None).is_empty());
        let mut s = State { pending: true, ..State::default() };
        answer(&mut s, Choice::None);
        assert_eq!(s.choice, "skip");
        assert!(!s.pending);
        assert_eq!(chosen(&s), Choice::None);
        assert_eq!(start_action(true, true, s.pending), StartAction::None);
        answer(&mut s, Choice::Live);
        assert_eq!(s.choice, "live");
        assert_eq!(chosen(&s), Choice::Live);
    }

    #[test]
    fn next3_items_tick_from_the_song_and_stay_ticked() {
        let mut song = empty();
        let simple = Tracks::default();
        let mut ctx = Context::default();
        let mut s = State::default();
        assert!(!tick(&mut s, Choice::Mobile, &song, ctx, &simple));
        assert_eq!(s.ticked, 0);
        ctx.played = true;
        assert!(!tick(&mut s, Choice::Mobile, &song, ctx, &simple));
        assert!(ticked(&s, Item::Play));
        ctx.played = false;
        tick(&mut s, Choice::Mobile, &song, ctx, &simple);
        assert!(ticked(&s, Item::Play)); // sticky
        // a voice track with a take on it: the loop item (any audio clip) and the voice item
        let tracks = Tracks {
            kinds: [(0, SimpleTrackKind::Audio)].into(),
            inserts: [(0, 1)].into(),
            empty: false,
        };
        song.mixer.edit()[1].input_channel = 0; // the voice track's insert records an input
        song.playlist.push(audio_clip(0));
        assert!(has_recorded_track(&song, &tracks));
        assert!(tick(&mut s, Choice::Mobile, &song, ctx, &tracks));
        assert!(ticked(&s, Item::AddLoop) && ticked(&s, Item::RecordVoice));
        // fl: steps from the pattern's notes, .flp opened, plugins found
        let mut f = State::default();
        let mut fl = empty();
        assert!(!tick(&mut f, Choice::Fl, &fl, Context::default(), &simple));
        fl.patterns.resize(1, Default::default());
        fl.patterns[0].notes.push(Default::default());
        tick(&mut f, Choice::Fl, &fl, Context::default(), &simple);
        assert!(ticked(&f, Item::Steps));
        assert!(tick(&mut f, Choice::Fl, &fl, Context { opened_flp: true, plugins: 12, ..Context::default() }, &simple));
        // live: a clip in a slot, a launch, an .als
        let mut l = State::default();
        let mut live = empty();
        assert!(!satisfied(Item::SlotClip, &live, Context::default(), &simple));
        live.clip_grid = Some(Default::default());
        assert!(!satisfied(Item::SlotClip, &live, Context::default(), &simple));
        live.clip_grid.as_mut().unwrap().clips.push(audio_clip(0));
        assert!(satisfied(Item::SlotClip, &live, Context::default(), &simple));
        assert!(tick(&mut l, Choice::Live, &live, Context { scene_launched: true, opened_als: true, ..Context::default() }, &simple));
        // timeline: an instrument track, a recorded take, the Mixer shown
        let mut t = State::default();
        let tl = Tracks { kinds: [(0, SimpleTrackKind::Instrument)].into(), empty: false, ..Tracks::default() };
        let mut tl_song = empty();
        tl_song.playlist_tracks.resize(1, Default::default());
        tick(&mut t, Choice::Timeline, &tl_song, Context::default(), &tl);
        assert!(ticked(&t, Item::InstrumentTrack));
        assert!(!ticked(&t, Item::RecordAudio));
        tick(&mut t, Choice::Timeline, &tl_song, Context { mixer_shown: true, ..Context::default() }, &tl);
        assert!(ticked(&t, Item::OpenMixer));
        // the newcomer has no Next-3 card
        assert!(!tick(&mut State::default(), Choice::Newcomer, &empty(), Context::default(), &tl));
    }

    #[test]
    fn empty_state_hints() {
        let mut song = empty();
        let simple = Tracks { empty: true, ..Tracks::default() };
        assert!(playlist_empty(&song));
        assert_eq!(empty_hint_for(Style::Pattern, &song, false, true, &simple), EmptyHint::Playlist);
        assert_eq!(empty_hint_for(Style::ClipLaunch, &song, false, true, &simple), EmptyHint::ClipGrid);
        assert_eq!(empty_hint_for(Style::Simple, &song, false, true, &simple), EmptyHint::Simple);
        assert_eq!(empty_hint_for(Style::Simple, &song, true, true, &simple), EmptyHint::None);
        for style in [Style::Pattern, Style::ClipLaunch, Style::Simple] {
            assert_eq!(empty_hint_for(style, &song, false, false, &simple), EmptyHint::None);
        }
        song.playlist.push(Clip { kind: ClipKind::Pattern, length: 4 * 960, ..Clip::default() });
        assert!(!playlist_empty(&song));
        assert_eq!(empty_hint_for(Style::Pattern, &song, false, true, &simple), EmptyHint::None);
        // a clip in another arrangement only also counts
        let mut other = empty();
        other.add_arrangement("Arrangement 2", false);
        other.select_arrangement(0);
        assert!(playlist_empty(&other));
        other.arrangements[1].clips.push(Clip::default());
        assert!(!playlist_empty(&other));
        // a slot with a clip: the grid's hint goes
        let mut grid = empty();
        grid.clip_grid = Some(Default::default());
        assert_eq!(empty_hint_for(Style::ClipLaunch, &grid, false, true, &simple), EmptyHint::ClipGrid);
        grid.clip_grid.as_mut().unwrap().clips.push(audio_clip(0));
        assert_eq!(empty_hint_for(Style::ClipLaunch, &grid, false, true, &simple), EmptyHint::None);
        for h in [EmptyHint::Playlist, EmptyHint::ClipGrid, EmptyHint::Simple] {
            assert!(empty_title(h).len() > 5 && empty_text(h).len() > 20);
        }
    }

    #[test]
    fn one_tip_per_session_only_on_a_signal() {
        let song = empty();
        assert!(song_mode_empty_signal(true, &song, Style::Pattern));
        assert!(!song_mode_empty_signal(false, &song, Style::Pattern));
        assert!(!song_mode_empty_signal(true, &song, Style::Simple));
        let mut full = song.clone();
        full.playlist.push(Clip { kind: ClipKind::Pattern, length: 960, ..Clip::default() });
        assert!(!song_mode_empty_signal(true, &full, Style::Pattern));
        assert!(record_no_input_signal(true, false, false, 0, false));
        assert!(record_no_input_signal(true, false, false, 2, false));
        assert!(!record_no_input_signal(true, false, false, 2, true));
        assert!(!record_no_input_signal(true, true, false, 0, false));
        assert!(record_no_input_signal(true, true, true, 0, true));
        assert!(!record_no_input_signal(false, true, true, 0, false));

        let mut s = State::default();
        let mut gate = TipGate::default();
        assert!(gate.can_show(Tip::SongModeEmpty, &s));
        gate.shown();
        assert!(!gate.can_show(Tip::SongModeEmpty, &s));
        assert!(!gate.can_show(Tip::RecordNoInput, &s));
        TipGate::got_it(&mut s, Tip::SongModeEmpty);
        let next = TipGate::default();
        assert!(!next.can_show(Tip::SongModeEmpty, &s));
        assert!(next.can_show(Tip::RecordNoInput, &s));
        TipGate::no_more_tips(&mut s);
        assert!(!TipGate::default().can_show(Tip::RecordNoInput, &s));
        assert!(!TipGate::default().can_show(Tip::SongModeEmpty, &State { hints_off: true, ..State::default() }));
        // a window tip shows once, with no other tip on screen
        let mut w = State::default();
        assert!(TipGate::can_show_window_tip(Tip::MixerRouting, &w, false));
        assert!(!TipGate::can_show_window_tip(Tip::MixerRouting, &w, true));
        assert!(!TipGate::can_show_window_tip(Tip::SongModeEmpty, &w, false));
        TipGate::got_it(&mut w, Tip::MixerRouting);
        assert!(!TipGate::can_show_window_tip(Tip::MixerRouting, &w, false));
    }

    #[test]
    fn state_round_trips_and_ignores_junk() {
        let mut s = State::default();
        assert_eq!(parse(&serialize(&s)), s);
        s.choice = "timeline".into();
        s.pending = true;
        s.next3_hidden = true;
        s.ticked = (1 << Item::Play as u32) | (1 << Item::OpenMixer as u32);
        s.tips_off = true;
        s.tips_seen = 2;
        s.hints_off = true;
        assert_eq!(parse(&serialize(&s)), s);
        let junk = parse("choice=../../etc\npending=x\nticked=999999999999\ntipsSeen=-1\r\nnothing\n=\n");
        assert!(junk.choice.is_empty());
        assert!(!junk.pending);
        assert!(junk.ticked < (1 << ITEM_COUNT));
        assert!(junk.tips_seen < (1 << TIP_COUNT));
        assert_eq!(parse("choice=skip\n").choice, "skip");
        assert_eq!(parse("choice=fl\n").choice, "fl");
    }
}
