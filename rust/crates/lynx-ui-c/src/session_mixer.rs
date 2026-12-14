//! Slice of `src/ui/SessionMixer.cpp` and `src/core/SessionMixer.h`: the layout model (return
//! tracks, Sends rows, sections' heights in the room there is, classic and Live's look, the height
//! the mixer asks from the clip grid, the View › Mixer Controls menu) and the strip model (volume
//! dB box, Track Activator, exclusive Solo/Cue and their outputs, Monitor buttons, Audio To, return
//! send knobs with Pre/Post, Track Delay). The strips' painting and the controls' drags stay host
//! glue; `strip_of` is still out (it needs `detailchain::forTrack`, not yet in lynx-core).

use lynx_core::song::meter::{MAX_MIXER_TRACKS, UNITY_FADER};
use lynx_core::song::mixer::{InputMonitor, MixerSend, MAX_TRACK_LATENCY_MS};
use lynx_core::song::project::{OutputMode, SessionCue, SessionMixerView, OUTPUT_DEFAULT};
use lynx_core::song::song::{fader_gain, fader_position, Song};

pub const MAX_SEND_ROWS: usize = 6;
pub const MAX_RETURNS: usize = 12;

pub const IO_HEIGHT: i32 = 112;
pub const SEND_ROW_HEIGHT: i32 = 26;
pub const TRACK_OPTIONS_HEIGHT: i32 = 40;
pub const VOLUME_HEIGHT: i32 = 120;
pub const CROSSFADE_HEIGHT: i32 = 24;

// Live's look: a 2 px top edge and a 6 px stripe under the sections; its own heights.
pub const LIVE_TOP: i32 = 2;
pub const LIVE_SEPARATOR: i32 = 2;
pub const LIVE_STRIPE: i32 = 6;
pub const LIVE_VOLUME_HEIGHT: i32 = 156;
pub const LIVE_CROSSFADE_HEIGHT: i32 = 21;
pub const LIVE_SENDS_BASE: i32 = 21;
pub const LIVE_SEND_PITCH: i32 = 17;

pub fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && (insert as usize) < song.mixer.size()
}

/// Live's return tracks: the inserts flagged `live_return`, in mixer order, at most 12.
pub fn returns_of(song: &Song) -> Vec<i32> {
    let mut out = Vec::new();
    for i in 1..song.mixer.size() as i32 {
        if out.len() >= MAX_RETURNS {
            break;
        }
        if song.mixer[i as usize].live_return {
            out.push(i);
        }
    }
    out
}

/// The Sends section's rows: with returns, one row per return (whatever the sends are); without
/// them every insert one of `inserts` sends to, ascending, at most `max_rows`.
pub fn send_rows(song: &Song, inserts: &[i32], max_rows: usize) -> Vec<i32> {
    let returns = returns_of(song);
    if !returns.is_empty() {
        return returns.into_iter().take(max_rows).collect();
    }
    let mut rows = Vec::new();
    for &i in inserts {
        if valid_insert(song, i) {
            for s in &song.mixer[i as usize].sends {
                if s.target > 0 && (s.target as usize) < song.mixer.size() {
                    rows.push(s.target);
                }
            }
        }
    }
    rows.sort_unstable();
    rows.dedup();
    rows.truncate(max_rows);
    rows
}

/// The sections' heights in px, top to bottom as Live stacks them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sections {
    pub io: i32,
    pub sends: i32,
    pub track_options: i32,
    pub volume: i32,
    pub crossfade: i32,
}

impl Sections {
    pub fn total(self) -> i32 {
        self.io + self.sends + self.track_options + self.volume + self.crossfade
    }

    fn drop_from_top(&mut self, available: i32) {
        for part in 0..5 {
            if self.total() <= available.max(0) {
                return;
            }
            match part {
                0 => self.io = 0,
                1 => self.sends = 0,
                2 => self.track_options = 0,
                3 => self.volume = 0,
                _ => self.crossfade = 0,
            }
        }
    }
}

/// The classic look's sections: In/Out, Sends, Track Options, Volume, Crossfader, each shown by the
/// view, dropped from the top while they do not fit in `available`.
pub fn section_heights(view: &SessionMixerView, send_row_count: i32, available: i32) -> Sections {
    let mut s = Sections::default();
    if !view.shown {
        return s;
    }
    s.volume = if view.volume { VOLUME_HEIGHT } else { 0 };
    s.crossfade = if view.crossfader { CROSSFADE_HEIGHT } else { 0 };
    s.track_options = if view.track_options { TRACK_OPTIONS_HEIGHT } else { 0 };
    s.sends = if view.sends && send_row_count > 0 { send_row_count * SEND_ROW_HEIGHT + 6 } else { 0 };
    s.io = if view.io { IO_HEIGHT } else { 0 };
    s.drop_from_top(available);
    s
}

/// Live's look: each shown section plus its 2 px separator, in the room left under the top edge and
/// the stripe.
pub fn live_sections(view: &SessionMixerView, send_row_count: i32, available: i32) -> Sections {
    let mut s = Sections::default();
    if !view.shown {
        return s;
    }
    let available = available - LIVE_TOP - LIVE_STRIPE;
    s.volume = if view.volume { LIVE_VOLUME_HEIGHT + LIVE_SEPARATOR } else { 0 };
    s.crossfade = if view.crossfader { LIVE_CROSSFADE_HEIGHT + LIVE_SEPARATOR } else { 0 };
    s.track_options = if view.track_options { TRACK_OPTIONS_HEIGHT + LIVE_SEPARATOR } else { 0 };
    s.sends = if view.sends && send_row_count > 0 { LIVE_SENDS_BASE + LIVE_SEND_PITCH * send_row_count + LIVE_SEPARATOR } else { 0 };
    s.io = if view.io { IO_HEIGHT + LIVE_SEPARATOR } else { 0 };
    s.drop_from_top(available);
    s
}

/// The frame Live's look draws around its sections (nothing when no section shows).
pub fn live_frame(s: Sections) -> i32 {
    if s.total() > 0 { LIVE_TOP + LIVE_STRIPE } else { 0 }
}

/// The height the mixer asks from the grid: its shown sections in at most `available` px.
pub fn wanted_height(song: &Song, send_row_count: i32, available: i32, live: bool) -> i32 {
    let none = SessionMixerView::default();
    let view = song.clip_grid.as_ref().map(|g| &g.mixer_view).unwrap_or(&none);
    if live {
        let s = live_sections(view, send_row_count, available);
        s.total() + live_frame(s)
    } else {
        section_heights(view, send_row_count, available).total()
    }
}

/// The return strips the grid shows: none while View › Mixer Controls › Return Tracks is off.
pub fn return_columns_for(song: &Song) -> i32 {
    match &song.clip_grid {
        Some(g) if !g.mixer_view.returns => 0,
        _ => returns_of(song).len() as i32,
    }
}

/// Whether the Volume section (with each track's Arm button) is on screen: the grid's status row
/// then shows no arm.
pub fn arms_shown(sections: Sections) -> bool {
    sections.volume > 0
}

// ---- the strip model (core/SessionMixer.h) ----
// `strip_of` stays out: it needs `detailchain::forTrack`, not yet in lynx-core.

/// The strip's volume box in dB ("-3.00"); silence is -inf (Live's reading, FL's fader law).
pub fn volume_db(position: f32) -> f64 {
    let gain = fader_gain(position);
    if gain <= 1.0e-6 {
        f64::NEG_INFINITY
    } else {
        20.0 * (gain as f64).log10()
    }
}

/// The fader position for a dB reading typed into the box.
pub fn position_for_db(db: f64) -> f32 {
    if !db.is_finite() || db <= -96.0 {
        return 0.0;
    }
    fader_position((10f64.powf(db / 20.0)) as f32)
}

/// The volume box text: "-inf" at the bottom, else dB with two decimals.
pub fn volume_text(position: f32) -> String {
    let db = volume_db(position);
    if !db.is_finite() || db < -95.0 {
        return "-inf".to_string();
    }
    format!("{:.2}", if db.abs() < 0.005 { 0.0 } else { db })
}

/// The Track Activator: on = the insert plays (LYNX's insert mute, off = muted).
pub fn is_active(song: &Song, insert: i32) -> bool {
    valid_insert(song, insert) && !song.mixer[insert as usize].muted
}

pub fn set_active(song: &mut Song, insert: i32, on: bool) {
    if valid_insert(song, insert) {
        song.mixer.edit()[insert as usize].muted = !on;
    }
}

#[derive(Clone, Copy)]
enum Switch {
    Solo,
    Cue,
}

fn switch_flag(t: &mut lynx_core::song::mixer::MixerTrack, which: Switch) -> &mut bool {
    match which {
        Switch::Solo => &mut t.solo,
        Switch::Cue => &mut t.cue,
    }
}

fn switch_value(t: &lynx_core::song::mixer::MixerTrack, which: Switch) -> bool {
    match which {
        Switch::Solo => t.solo,
        Switch::Cue => t.cue,
    }
}

fn press_switch(song: &mut Song, insert: i32, exclusive: bool, which: Switch) {
    if !valid_insert(song, insert) {
        return;
    }
    if !exclusive {
        let f = switch_flag(&mut song.mixer.edit()[insert as usize], which);
        *f = !*f;
        return;
    }
    let m = &song.mixer;
    let alone = switch_value(&m[insert as usize], which)
        && (1..m.size()).all(|i| i == insert as usize || !switch_value(&m[i], which));
    for (i, t) in song.mixer.edit().iter_mut().enumerate().skip(1) {
        *switch_flag(t, which) = !alone && i as i32 == insert;
    }
}

/// Live's default exclusive solo (a click solos this track alone; again clears it); Ctrl-click
/// (not exclusive) toggles one track.
pub fn solo(song: &mut Song, insert: i32, exclusive: bool) {
    press_switch(song, insert, exclusive, Switch::Solo);
}

/// A Cue switch pressed: as Solo (exclusive unless Ctrl / Cmd), on the cue flags.
pub fn cue(song: &mut Song, insert: i32, exclusive: bool) {
    press_switch(song, insert, exclusive, Switch::Cue);
}

// ---- Solo / Cue outputs (core/SessionMixer.h + core/HardwareOutput.h) ----

pub const HARDWARE_MAX_CHANNELS: i32 = 64;

/// Device channels a target uses: { first, count } (count 0 = none).
pub fn output_channels_of(channel: i32, mode: OutputMode) -> (i32, i32) {
    if channel < 0 {
        (0, 0)
    } else {
        (channel, if mode == OutputMode::Stereo { 2 } else { 1 })
    }
}

/// The Main track's Solo/Cue settings (the defaults when there is no clip grid).
pub fn cue_of(song: &Song) -> SessionCue {
    song.clip_grid.as_ref().map(|g| g.cue.clone()).unwrap_or_default()
}

/// The device channels of the Main Out (the Master's output; default = the first pair) and of the
/// Cue Out (default = the same as Main Out): { first, count }.
pub fn main_out_channels(song: &Song) -> (i32, i32) {
    if song.mixer.is_empty() || song.mixer[0].output_channel == OUTPUT_DEFAULT {
        (0, 2)
    } else {
        output_channels_of(song.mixer[0].output_channel, song.mixer[0].output_mode)
    }
}

pub fn cue_out_channels(song: &Song) -> (i32, i32) {
    let c = cue_of(song);
    if c.out == OUTPUT_DEFAULT {
        main_out_channels(song)
    } else {
        output_channels_of(c.out, c.out_mode)
    }
}

/// The Cue Out is an output of the device (`device_channels` outputs) sharing no channel with Main.
pub fn cue_output_separate(song: &Song, device_channels: i32) -> bool {
    let (c0, cn) = cue_out_channels(song);
    if cn <= 0 || c0 < 0 || c0 + cn > device_channels || c0 + cn > HARDWARE_MAX_CHANNELS {
        return false;
    }
    let (m0, mn) = main_out_channels(song);
    c0 + cn <= m0 || m0 + mn <= c0
}

/// Cue mode in effect: the switch on Cue and the Cue Out separate.
pub fn cue_active(song: &Song, device_channels: i32) -> bool {
    cue_of(song).cue_mode && cue_output_separate(song, device_channels)
}

/// The Cue Volume as a gain: Live's volume taper (the rack chain's: 0.85 = 0 dB, 1 = +6 dB, 0 = silence).
/// Ported locally from `core/Rack.cpp`'s `volumeGain` until lynx-core carries it.
pub fn cue_gain(position: f32) -> f32 {
    const TAPER_T: [f32; 7] = [0.0, 0.143, 0.22, 0.282, 0.329, 0.36, 0.4];
    const TAPER_DB: [f32; 7] = [-70.0, -42.0, -32.0, -25.69, -22.0, -20.0, -18.0];
    let v = position.clamp(0.0, 1.0);
    if v <= 0.0 {
        return 0.0;
    }
    let mut db = 0.0;
    if v >= 0.4 {
        db = 40.0 * (v - 0.85);
    } else {
        for i in 1..7 {
            if v <= TAPER_T[i] {
                let f = (v - TAPER_T[i - 1]) / (TAPER_T[i] - TAPER_T[i - 1]);
                db = TAPER_DB[i - 1] + (TAPER_DB[i] - TAPER_DB[i - 1]) * f;
                break;
            }
        }
    }
    (10f32).powf(db / 20.0)
}

/// The Cue Out / Main Out box text as Live writes it: "1/2" for a stereo pair, "1" for one channel.
pub fn output_box_text(channel: i32, mode: OutputMode) -> String {
    let (channel, mode) = if channel == OUTPUT_DEFAULT {
        (0, OutputMode::Stereo)
    } else {
        (channel, mode)
    };
    if channel < 0 {
        return "-".to_string();
    }
    if mode == OutputMode::Stereo {
        format!("{}/{}", channel + 1, channel + 2)
    } else {
        format!("{}", channel + 1)
    }
}

// ---- In/Out section ----

/// Live's three Monitor buttons. "When armed" has no button: it lights Auto (both follow the arm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Monitor {
    In,
    AutoMode,
    Off,
}

pub fn monitor_of(monitor: InputMonitor) -> Monitor {
    match monitor {
        InputMonitor::On => Monitor::In,
        InputMonitor::Off => Monitor::Off,
        _ => Monitor::AutoMode,
    }
}

pub fn input_monitor_of(monitor: Monitor) -> InputMonitor {
    match monitor {
        Monitor::In => InputMonitor::On,
        Monitor::AutoMode => InputMonitor::Automatic,
        Monitor::Off => InputMonitor::Off,
    }
}

/// The input's channel box: "1" for a mono input, "1/2" for a stereo pair (0-based); "" for none.
pub fn input_channel_text(channel: i32, stereo: bool) -> String {
    if channel < 0 {
        String::new()
    } else if stereo {
        format!("{}/{}", channel + 1, channel + 2)
    } else {
        format!("{}", channel + 1)
    }
}

/// Audio To: 0 = Main, > 0 = the insert it goes to instead (its first send while not to Master),
/// -1 = nowhere but its sends.
pub fn output_of(song: &Song, insert: i32) -> i32 {
    if !valid_insert(song, insert) {
        return 0;
    }
    let m = &song.mixer[insert as usize];
    if m.to_master {
        0
    } else if m.sends.is_empty() {
        -1
    } else {
        m.sends[0].target
    }
}

/// True when insert `to` already receives (through any chain of sends) the audio of `from`.
pub fn feeds(song: &Song, to: i32, from: i32) -> bool {
    if to == from {
        return true;
    }
    let mut todo = vec![to];
    let mut seen = vec![false; song.mixer.size()];
    while let Some(t) = todo.pop() {
        if t < 0 || t as usize >= song.mixer.size() || seen[t as usize] {
            continue;
        }
        seen[t as usize] = true;
        for s in &song.mixer[t as usize].sends {
            if s.target == from {
                return true;
            }
            todo.push(s.target);
        }
    }
    false
}

/// The destinations Audio To offers: Main, then every other insert that would not make a loop.
pub fn output_choices(song: &Song, insert: i32) -> Vec<i32> {
    let mut out = vec![0];
    if !valid_insert(song, insert) {
        return out;
    }
    for t in 1..song.mixer.size() as i32 {
        if t != insert && !feeds(song, t, insert) {
            out.push(t);
        }
    }
    out
}

/// Sets Audio To. Main: the insert goes to the Master again and its output route goes. Another
/// insert: it stops going to the Master and goes there at unity, as its first route (its other
/// sends stay). False when nothing changed (same place, out of range, or a loop).
pub fn set_output(song: &mut Song, insert: i32, to: i32) -> bool {
    if !valid_insert(song, insert) || to < 0 || to as usize >= song.mixer.size() || to == insert {
        return false;
    }
    let was = output_of(song, insert);
    if was == to || (to > 0 && feeds(song, to, insert)) {
        return false;
    }
    let m = &mut song.mixer.edit()[insert as usize];
    if was > 0 {
        m.sends.retain(|s| s.target != was);
    }
    if to == 0 {
        m.to_master = true;
        return true;
    }
    m.sends.retain(|s| s.target != to);
    m.sends.insert(0, MixerSend { target: to, level: 1.0, pre: false });
    m.to_master = false;
    true
}

// ---- Return tracks (round 190kc) ----

/// A return's letter ("A" for the first …), "" for an insert that is not a return.
pub fn return_letter(song: &Song, insert: i32) -> String {
    match returns_of(song).iter().position(|&r| r == insert) {
        Some(k) => ((b'A' + k as u8) as char).to_string(),
        None => String::new(),
    }
}

/// The name Live shows in the return's title bar: its letter, a space, its name ("A Reverb").
pub fn return_title(song: &Song, insert: i32) -> String {
    let letter = return_letter(song, insert);
    if !valid_insert(song, insert) {
        return String::new();
    }
    let name = &song.mixer[insert as usize].name;
    if letter.is_empty() {
        name.clone()
    } else {
        format!("{letter} {name}")
    }
}

/// A send knob of return `from` to return `to` is off until switched on; a return's send to itself
/// is never on. Tracks' send knobs are always on.
pub fn send_enabled(song: &Song, from: i32, to: i32) -> bool {
    if !valid_insert(song, from) || !song.mixer[from as usize].live_return {
        return true;
    }
    if from == to {
        return false;
    }
    song.mixer[from as usize].return_sends_on.contains(&to)
}

/// Switches a return's send on/off; switching off also drops the send. False when nothing changed.
pub fn set_send_enabled(song: &mut Song, from: i32, to: i32, enabled: bool) -> bool {
    if !valid_insert(song, from) || !valid_insert(song, to) || from == to || !song.mixer[from as usize].live_return {
        return false;
    }
    let on = &mut song.mixer.edit()[from as usize].return_sends_on;
    let had = on.contains(&to);
    if enabled == had {
        return false;
    }
    if enabled {
        on.push(to);
    } else {
        on.retain(|&x| x != to);
    }
    if !enabled {
        song.mixer.edit()[from as usize].sends.retain(|s| s.target != to);
    }
    true
}

/// Live's Pre / Post toggle of a return.
pub fn is_pre(song: &Song, return_insert: i32) -> bool {
    valid_insert(song, return_insert) && song.mixer[return_insert as usize].return_pre
}

/// Every send into the return follows, and new ones take it (`set_send_position`).
pub fn set_pre(song: &mut Song, return_insert: i32, pre: bool) {
    if !valid_insert(song, return_insert) {
        return;
    }
    song.mixer.edit()[return_insert as usize].return_pre = pre;
    for m in song.mixer.edit().iter_mut() {
        for send in m.sends.iter_mut() {
            if send.target == return_insert {
                send.pre = pre;
            }
        }
    }
}

/// Create › Insert Return Track: a new insert flagged as a return at the end, named `name`;
/// its insert (-1: the mixer is full or already has 12 returns).
pub fn insert_return(song: &mut Song, name: &str) -> i32 {
    if returns_of(song).len() as i32 >= MAX_RETURNS as i32 || song.mixer.size() as i32 >= MAX_MIXER_TRACKS {
        return -1;
    }
    if song.mixer.is_empty() {
        song.mixer = Song::default_mixer(0).into();
    }
    let mut m = lynx_core::song::mixer::MixerTrack::default();
    m.name = name.to_string();
    m.live_return = true;
    song.mixer.edit().push(m);
    song.mixer.size() as i32 - 1
}

// ---- Send knobs ----

/// A send knob's level as a fader position (0..1, FL's curve); -1 = no such send.
pub fn send_position(song: &Song, from: i32, to: i32) -> f32 {
    if !valid_insert(song, from) {
        return -1.0;
    }
    for s in &song.mixer[from as usize].sends {
        if s.target == to {
            return fader_position(s.level);
        }
    }
    -1.0
}

/// Turning a send knob: the send's level; a knob without a send makes one when turned up (unless
/// it would make a loop). True when the song changed.
pub fn set_send_position(song: &mut Song, from: i32, to: i32, position: f32) -> bool {
    if !valid_insert(song, from) || to <= 0 || to as usize >= song.mixer.size() || to == from {
        return false;
    }
    let position = position.clamp(0.0, 1.0);
    if !send_enabled(song, from, to) {
        return false;
    }
    if !song.mixer[from as usize].sends.iter().any(|s| s.target == to) {
        if position <= 0.0 || feeds(song, to, from) {
            return false;
        }
        let pre = song.mixer[to as usize].live_return && song.mixer[to as usize].return_pre;
        song.mixer.edit()[from as usize].sends.push(MixerSend { target: to, level: 0.0, pre });
    }
    let send = song.mixer.edit()[from as usize]
        .sends
        .iter_mut()
        .find(|s| s.target == to)
        .unwrap();
    send.level = fader_gain(position);
    true
}

// ---- Track Options ----

/// Track Delay: positive delays the track, negative plays it earlier. LYNX keeps FL's manual
/// latency, whose sign is the other way round.
pub fn track_delay_ms(song: &Song, insert: i32) -> f64 {
    if valid_insert(song, insert) {
        -(song.mixer[insert as usize].latency_ms as f64)
    } else {
        0.0
    }
}

pub fn set_track_delay_ms(song: &mut Song, insert: i32, ms: f64) {
    if valid_insert(song, insert) {
        song.mixer.edit()[insert as usize].latency_ms =
            -(ms.clamp(-(MAX_TRACK_LATENCY_MS as f64), MAX_TRACK_LATENCY_MS as f64) as f32);
    }
}

// ---- the mixer's View menu (SessionMixerComponent::addViewItems) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerField {
    Shown,
    Io,
    Sends,
    Volume,
    TrackOptions,
    Crossfader,
    Returns,
}

impl MixerField {
    pub fn get(self, view: &SessionMixerView) -> bool {
        match self {
            MixerField::Shown => view.shown,
            MixerField::Io => view.io,
            MixerField::Sends => view.sends,
            MixerField::Volume => view.volume,
            MixerField::TrackOptions => view.track_options,
            MixerField::Crossfader => view.crossfader,
            MixerField::Returns => view.returns,
        }
    }

    pub fn set(self, view: &mut SessionMixerView, value: bool) {
        match self {
            MixerField::Shown => view.shown = value,
            MixerField::Io => view.io = value,
            MixerField::Sends => view.sends = value,
            MixerField::Volume => view.volume = value,
            MixerField::TrackOptions => view.track_options = value,
            MixerField::Crossfader => view.crossfader = value,
            MixerField::Returns => view.returns = value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerMenuEntry {
    Header(&'static str),
    Separator,
    /// A section switch: pressing it sets the field to `!checked`.
    Toggle { label: &'static str, field: MixerField, checked: bool, enabled: bool },
    InsertReturnTrack { enabled: bool },
}

/// Live's View › Mixer and View › Mixer Controls items, in the C++ order: the sections are
/// enabled only while the mixer shows.
pub fn mixer_view_menu(view: &SessionMixerView, return_count: usize) -> Vec<MixerMenuEntry> {
    let shown = view.shown;
    vec![
        MixerMenuEntry::Toggle { label: "Show the mixer", field: MixerField::Shown, checked: shown, enabled: true },
        MixerMenuEntry::Header("Mixer controls"),
        MixerMenuEntry::Toggle { label: "In/Out", field: MixerField::Io, checked: view.io, enabled: shown },
        MixerMenuEntry::Toggle { label: "Sends", field: MixerField::Sends, checked: view.sends, enabled: shown },
        MixerMenuEntry::Toggle { label: "Volume", field: MixerField::Volume, checked: view.volume, enabled: shown },
        MixerMenuEntry::Toggle { label: "Track Options", field: MixerField::TrackOptions, checked: view.track_options, enabled: shown },
        MixerMenuEntry::Toggle { label: "Crossfader", field: MixerField::Crossfader, checked: view.crossfader, enabled: shown },
        MixerMenuEntry::Separator,
        MixerMenuEntry::Toggle { label: "Return Tracks", field: MixerField::Returns, checked: view.returns, enabled: shown },
        MixerMenuEntry::Separator,
        MixerMenuEntry::InsertReturnTrack { enabled: return_count < MAX_RETURNS },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::MixerSend;
    use lynx_core::song::project::ClipGrid;

    fn song_with_returns(n: usize) -> Song {
        let mut song = Song::default();
        let mut mixer = Song::default_mixer(16);
        for i in 0..n {
            mixer[i + 1].live_return = true;
        }
        song.mixer = mixer.into();
        song
    }

    #[test]
    fn returns_are_the_flagged_inserts_in_order() {
        // the C++ test cliplaunch190kc: returnsOf is Live's order, the Master never a return
        let s = song_with_returns(2);
        assert_eq!(returns_of(&s), vec![1, 2]);
        assert!(returns_of(&Song::default()).is_empty());
        let mut full = song_with_returns(MAX_RETURNS);
        full.mixer.edit()[13].live_return = true;
        assert_eq!(returns_of(&full).len(), MAX_RETURNS, "at most 12");
    }

    #[test]
    fn send_rows_follow_returns_or_the_strips_sends() {
        // the C++ test live190dr_send_rows_and_knobs
        let mut s = song_with_returns(0);
        s.mixer.edit()[2].sends = vec![MixerSend { target: 5, level: 0.5, pre: false }];
        assert_eq!(send_rows(&s, &[2, 3], 8), vec![5]);
        s.mixer.edit()[3].sends = vec![MixerSend { target: 4, level: 0.5, pre: false }];
        assert_eq!(send_rows(&s, &[2, 3], 8), vec![4, 5], "ascending, unique");
        assert_eq!(send_rows(&s, &[2, 3], 1), vec![4], "at most maxRows");
        // a return row per return, whatever the sends are
        let with_returns = song_with_returns(2);
        assert_eq!(send_rows(&with_returns, &[2, 3], 8), vec![1, 2]);
        assert_eq!(send_rows(&with_returns, &[2, 3], 1), vec![1]);
        // sends to out-of-range inserts are not rows
        s.mixer.edit()[2].sends.push(MixerSend { target: 99, level: 1.0, pre: false });
        assert!(!send_rows(&s, &[2], 8).contains(&99));
    }

    #[test]
    fn sections_follow_the_view_and_fit_the_room() {
        // the C++ test live190dr_sections_follow_the_view_and_fit_the_room
        let view = SessionMixerView::default();
        assert!(view.shown && view.io && view.sends && view.volume && !view.track_options);
        let h = section_heights(&view, 2, 1000);
        assert_eq!((h.io, h.sends, h.track_options, h.volume), (IO_HEIGHT, 2 * SEND_ROW_HEIGHT + 6, 0, VOLUME_HEIGHT));
        assert_eq!(section_heights(&view, 0, 1000).sends, 0, "no send anywhere: no Sends rows");
        let h = section_heights(&view, 2, VOLUME_HEIGHT + 10);
        assert_eq!((h.io, h.sends, h.volume), (0, 0, VOLUME_HEIGHT), "little room: In/Out and Sends give way first");
        assert_eq!(section_heights(&view, 2, 20).total(), 0);
        let mut off = view;
        off.shown = false;
        assert_eq!(section_heights(&off, 2, 1000).total(), 0);
        assert_eq!(ClipGrid::default().mixer_view, SessionMixerView::default(), "older projects: the defaults");
    }

    #[test]
    fn live_sections_keep_their_separators_and_frame() {
        let view = SessionMixerView::default();
        let h = live_sections(&view, 2, 1000);
        assert_eq!(h.io, IO_HEIGHT + LIVE_SEPARATOR);
        assert_eq!(h.sends, LIVE_SENDS_BASE + LIVE_SEND_PITCH * 2 + LIVE_SEPARATOR);
        assert_eq!(h.volume, LIVE_VOLUME_HEIGHT + LIVE_SEPARATOR);
        assert_eq!(live_frame(h), LIVE_TOP + LIVE_STRIPE);
        assert_eq!(live_frame(Sections::default()), 0, "no section: no frame");
        // the top edge and the stripe come off the room first
        let tight = live_sections(&view, 2, LIVE_TOP + LIVE_STRIPE + LIVE_VOLUME_HEIGHT + LIVE_SEPARATOR);
        assert_eq!((tight.io, tight.sends, tight.volume), (0, 0, LIVE_VOLUME_HEIGHT + LIVE_SEPARATOR));
        let mut off = view;
        off.shown = false;
        assert_eq!(live_sections(&off, 2, 1000), Sections::default());
    }

    #[test]
    fn wanted_height_reads_the_songs_view() {
        let mut s = Song::default();
        let available = 1000;
        let classic = section_heights(&SessionMixerView::default(), 2, available).total();
        assert_eq!(wanted_height(&s, 2, available, false), classic);
        let live = live_sections(&SessionMixerView::default(), 2, available);
        assert_eq!(wanted_height(&s, 2, available, true), live.total() + live_frame(live));
        let mut grid = ClipGrid::default();
        grid.mixer_view.volume = false;
        grid.mixer_view.crossfader = true;
        s.clip_grid = Some(grid);
        assert!(!arms_shown(section_heights(&s.clip_grid.as_ref().unwrap().mixer_view, 2, available)));
        assert!(arms_shown(section_heights(&SessionMixerView::default(), 2, available)));
    }

    #[test]
    fn return_columns_follow_the_view_switch() {
        let mut s = song_with_returns(3);
        assert_eq!(return_columns_for(&s), 3);
        let mut grid = ClipGrid::default();
        grid.mixer_view.returns = false;
        s.clip_grid = Some(grid);
        assert_eq!(return_columns_for(&s), 0, "Return Tracks off: no return strips");
        assert_eq!(returns_of(&s).len(), 3, "the returns themselves stay");
    }

    #[test]
    fn mixer_view_menu_has_lives_items_and_states() {
        let view = SessionMixerView::default();
        let menu = mixer_view_menu(&view, 0);
        assert_eq!(menu[0], MixerMenuEntry::Toggle { label: "Show the mixer", field: MixerField::Shown, checked: true, enabled: true });
        assert_eq!(menu[1], MixerMenuEntry::Header("Mixer controls"));
        let toggles = |m: &[MixerMenuEntry]| m.iter().filter_map(|e| match *e {
            MixerMenuEntry::Toggle { field, checked, enabled, .. } => Some((field, checked, enabled)),
            _ => None,
        }).collect::<Vec<_>>();
        let t = toggles(&menu);
        assert_eq!(t[1..5], [(MixerField::Io, true, true), (MixerField::Sends, true, true), (MixerField::Volume, true, true), (MixerField::TrackOptions, false, true)]);
        assert!(t.contains(&(MixerField::Crossfader, false, true)));
        assert!(t.contains(&(MixerField::Returns, true, true)));
        assert_eq!(menu.last(), Some(&MixerMenuEntry::InsertReturnTrack { enabled: true }));
        // Return Tracks off: no return strips
        let mut off = view.clone();
        off.returns = false;
        assert_eq!(return_columns_for(&{
            let mut s = song_with_returns(2);
            let mut g = ClipGrid::default();
            g.mixer_view = off;
            s.clip_grid = Some(g);
            s
        }), 0);
        // the mixer hidden: the sections grey out, Show the mixer still works
        let mut hidden = view.clone();
        hidden.shown = false;
        let h = toggles(&mixer_view_menu(&hidden, 0));
        assert_eq!(h[0], (MixerField::Shown, false, true));
        assert!(h[1..].iter().all(|&(_, _, enabled)| !enabled));
        assert_eq!(mixer_view_menu(&view, MAX_RETURNS).last(), Some(&MixerMenuEntry::InsertReturnTrack { enabled: false }));
    }

    // --- core/SessionMixer.h (LiveScr190drTests.inc, ClipLaunch190kcTests.inc, Rack190ncTests.inc) ---

    fn song6() -> Song {
        let mut s = Song::default();
        s.mixer = Song::default_mixer(5).into();
        s
    }

    #[test]
    fn volume_box_reads_in_db_like_the_reference() {
        // live190dr_volume_box_reads_in_db_like_the_reference
        assert_eq!(volume_text(UNITY_FADER), "0.00");
        assert_eq!(volume_text(0.0), "-inf");
        assert_eq!(volume_text(position_for_db(-3.0)), "-3.00");
        assert!((volume_db(position_for_db(-12.5)) - (-12.5)).abs() < 0.01);
        assert_eq!(position_for_db(f64::NEG_INFINITY), 0.0);
        assert!((volume_db(1.0) - 5.6).abs() < 0.1, "LYNX's fader top (+5.6 dB)");
    }

    #[test]
    fn activator_and_exclusive_solo() {
        // live190dr_activator_and_exclusive_solo
        let mut s = song6();
        assert!(is_active(&s, 2));
        set_active(&mut s, 2, false);
        assert!(!is_active(&s, 2) && s.mixer[2].muted);
        set_active(&mut s, 2, true);
        assert!(!s.mixer[2].muted);
        assert!(!is_active(&s, -1) && !is_active(&s, 0));
        solo(&mut s, 2, true);
        assert!(s.mixer[2].solo && !s.mixer[3].solo);
        solo(&mut s, 3, true);
        assert!(!s.mixer[2].solo && s.mixer[3].solo);
        solo(&mut s, 2, false);
        assert!(s.mixer[2].solo && s.mixer[3].solo);
        solo(&mut s, 2, false);
        assert!(!s.mixer[2].solo && s.mixer[3].solo);
        solo(&mut s, 3, true);
        assert!((1..s.mixer.size()).all(|i| !s.mixer[i].solo), "the only soloed track: clears");
    }

    #[test]
    fn monitor_buttons_and_input_box() {
        // live190dr_monitor_buttons_and_input_box
        use lynx_core::song::mixer::InputMonitor::*;
        assert_eq!(monitor_of(On), Monitor::In);
        assert_eq!(monitor_of(Off), Monitor::Off);
        assert_eq!(monitor_of(Automatic), Monitor::AutoMode);
        assert_eq!(monitor_of(WhenArmed), Monitor::AutoMode);
        assert_eq!(input_monitor_of(Monitor::In), On);
        assert_eq!(input_monitor_of(Monitor::AutoMode), Automatic);
        assert_eq!(input_monitor_of(Monitor::Off), Off);
        assert_eq!(input_channel_text(0, false), "1");
        assert_eq!(input_channel_text(0, true), "1/2");
        assert_eq!(input_channel_text(2, true), "3/4");
        assert!(input_channel_text(-1, true).is_empty());
    }

    #[test]
    fn audio_to_main_or_another_insert() {
        // live190dr_audio_to_main_or_another_insert
        let mut s = song6();
        s.mixer.edit()[2].sends = vec![MixerSend { target: 5, level: 0.5, pre: false }];
        assert_eq!(output_of(&s, 2), 0);
        assert!(set_output(&mut s, 2, 4));
        assert!(!s.mixer[2].to_master && output_of(&s, 2) == 4 && s.mixer[2].sends.len() == 2);
        assert_eq!(s.mixer[2].sends[0].target, 4);
        assert_eq!(s.mixer[2].sends[0].level, 1.0);
        assert_eq!(s.mixer[2].sends[1].target, 5);
        assert_eq!(s.mixer[2].sends[1].level, 0.5);
        assert!(!set_output(&mut s, 2, 4), "already there");
        assert!(!set_output(&mut s, 4, 2), "4 -> 2 would be a loop");
        assert!(!set_output(&mut s, 2, 2));
        let choices = output_choices(&s, 4);
        assert_eq!(choices[0], 0);
        assert!(!choices.contains(&2) && choices.contains(&3));
        assert!(set_output(&mut s, 2, 0));
        assert!(s.mixer[2].to_master && s.mixer[2].sends.len() == 1 && s.mixer[2].sends[0].target == 5);
        s.mixer.edit()[3].to_master = false;
        s.mixer.edit()[3].sends.clear();
        assert_eq!(output_of(&s, 3), -1, "sends only");
    }

    #[test]
    fn send_knobs_make_and_keep_sends() {
        // live190dr_send_rows_and_knobs
        let mut s = song6();
        assert!(send_position(&s, 2, 5) < 0.0);
        assert!(!set_send_position(&mut s, 2, 5, 0.0), "a knob at zero makes no send");
        assert!(set_send_position(&mut s, 2, 5, UNITY_FADER));
        assert_eq!(s.mixer[2].sends.len(), 1);
        assert!((s.mixer[2].sends[0].level - 1.0).abs() < 1.0e-4);
        assert!((send_position(&s, 2, 5) - UNITY_FADER).abs() < 1.0e-4);
        assert!(set_send_position(&mut s, 3, 4, 0.5));
        assert_eq!(send_rows(&s, &[2, 3], 8), vec![4, 5]);
        assert_eq!(send_rows(&s, &[2, 3], 1), vec![4]);
        assert!(set_send_position(&mut s, 2, 5, 0.0), "down to zero: the send stays, silent");
        assert_eq!(s.mixer[2].sends.len(), 1);
        assert_eq!(s.mixer[2].sends[0].level, 0.0);
        assert!(!set_send_position(&mut s, 5, 2, 0.6), "2 sends to 5: 5 -> 2 would loop");
        assert!(!set_send_position(&mut s, 2, 2, 0.6));
    }

    #[test]
    fn track_delay_is_the_manual_latency_with_the_reference_sign() {
        // live190dr_track_delay_is_the_manual_latency_with_the_reference_sign
        let mut s = song6();
        set_track_delay_ms(&mut s, 2, 12.5);
        assert_eq!(s.mixer[2].latency_ms, -12.5);
        assert_eq!(track_delay_ms(&s, 2), 12.5);
        set_track_delay_ms(&mut s, 2, -99999.0);
        assert_eq!(track_delay_ms(&s, 2), -(MAX_TRACK_LATENCY_MS as f64));
        assert_eq!(track_delay_ms(&s, -1), 0.0);
    }

    #[test]
    fn return_sends_pre_post_and_enable() {
        // cliplaunch190kc_return_sends_pre_post_and_enable
        let mut s = Song::make_default();
        s.mixer = Song::default_mixer(3).into();
        let a = insert_return(&mut s, "Reverb");
        let b = insert_return(&mut s, "Delay");
        assert!(a > 0 && b == a + 1);
        assert_eq!(return_title(&s, b), "B Delay");
        assert_eq!(return_title(&s, a), "A Reverb");
        assert!(return_letter(&s, 1).is_empty());
        assert!(set_send_position(&mut s, 1, a, 0.5));
        set_pre(&mut s, a, true);
        assert!(s.mixer[1].sends[0].pre);
        assert!(set_send_position(&mut s, 2, a, 0.6) && s.mixer[2].sends.last().unwrap().pre);
        set_pre(&mut s, a, false);
        assert!(!s.mixer[1].sends[0].pre && !s.mixer[2].sends.last().unwrap().pre);
        assert!(!is_pre(&s, a));
        assert!(!set_send_position(&mut s, a, b, 0.7) && s.mixer[a as usize].sends.is_empty());
        assert!(set_send_enabled(&mut s, a, b, true) && send_enabled(&s, a, b));
        assert!(set_send_position(&mut s, a, b, 0.7));
        assert_eq!(s.mixer[a as usize].sends.len(), 1);
        assert!(set_send_enabled(&mut s, a, b, false) && s.mixer[a as usize].sends.is_empty());
        assert!(!set_send_enabled(&mut s, a, a, true), "never into itself");
        assert!(!send_enabled(&s, a, a) && send_enabled(&s, 1, a), "tracks' knobs are always on");
    }

    #[test]
    fn cue_needs_a_separate_output_and_its_switches_behave_like_solo() {
        // rack190nc_cue_needs_a_separate_output + rack190nc_cue_switches
        let mut s = song6();
        s.clip_grid = Some(lynx_core::song::project::ClipGrid::default());
        let plain = Song::default();
        assert!(!cue_active(&plain, 8) && cue_of(&plain).out == OUTPUT_DEFAULT);
        assert!(!cue_output_separate(&s, 2) && !cue_output_separate(&s, 8), "Cue Out as Main");
        s.clip_grid.as_mut().unwrap().cue.cue_mode = true;
        assert!(!cue_active(&s, 8));
        s.clip_grid.as_mut().unwrap().cue.out = 0;
        s.clip_grid.as_mut().unwrap().cue.out_mode = OutputMode::MonoSum;
        assert!(!cue_output_separate(&s, 2), "Cue Out 1 (mono) shares Main's 1/2");
        s.clip_grid.as_mut().unwrap().cue.out = 2;
        s.clip_grid.as_mut().unwrap().cue.out_mode = OutputMode::Stereo;
        assert!(cue_output_separate(&s, 4) && !cue_output_separate(&s, 2) && !cue_output_separate(&s, 3));
        assert!(cue_active(&s, 4));
        s.clip_grid.as_mut().unwrap().cue.cue_mode = false;
        assert!(!cue_active(&s, 4));
        s.clip_grid.as_mut().unwrap().cue.cue_mode = true;
        s.mixer.edit()[0].output_channel = 2;
        s.mixer.edit()[0].output_mode = OutputMode::Stereo;
        assert!(!cue_output_separate(&s, 4), "Main moved to 3/4");
        s.clip_grid.as_mut().unwrap().cue.out = 0;
        s.clip_grid.as_mut().unwrap().cue.out_mode = OutputMode::MonoLeft;
        assert!(cue_output_separate(&s, 4));
        assert_eq!(main_out_channels(&s), (2, 2));
        assert_eq!(cue_out_channels(&s), (0, 1));
        assert_eq!(output_box_text(OUTPUT_DEFAULT, OutputMode::Stereo), "1/2");
        assert_eq!(output_box_text(2, OutputMode::MonoSum), "3");
        assert_eq!(output_box_text(2, OutputMode::Stereo), "3/4");
        assert_eq!(output_box_text(-1, OutputMode::Stereo), "-");
        assert!((cue_gain(0.85) - 1.0).abs() < 1.0e-4);
        assert!((20.0 * (cue_gain(1.0) as f64).log10() - 6.0).abs() < 0.05);
        assert_eq!(cue_gain(0.0), 0.0);
        assert!(cue_gain(0.5) < cue_gain(0.7));
        cue(&mut s, 1, true);
        assert!(s.mixer[1].cue && !s.mixer[2].cue);
        cue(&mut s, 2, true);
        assert!(!s.mixer[1].cue && s.mixer[2].cue);
        cue(&mut s, 4, false);
        assert!(s.mixer[2].cue && s.mixer[4].cue);
        cue(&mut s, 4, false);
        assert!(!s.mixer[4].cue);
        cue(&mut s, 2, true);
        assert!(!s.mixer[2].cue);
        s.mixer.edit()[3].solo = true;
        cue(&mut s, 0, true);
        cue(&mut s, 99, true);
        assert!(!s.mixer[0].cue && s.mixer[3].solo, "Main has no Cue switch; solos untouched");
    }

    #[test]
    fn mixer_fields_toggle_the_view() {
        let mut view = SessionMixerView::default();
        for f in [MixerField::Io, MixerField::Sends, MixerField::Volume, MixerField::TrackOptions, MixerField::Crossfader, MixerField::Returns] {
            let was = f.get(&view);
            f.set(&mut view, !was);
            assert_eq!(f.get(&view), !was);
            f.set(&mut view, was);
        }
    }
}
