//! What FL Studio's Playlist marker actions do to playback, compiled into a fixed table the
//! audio thread can follow, plus the marker commands. Port of `core/MarkerPlan.{h,cpp}`.

use super::marker::Marker;
use super::meter::{meter_unit, PPQ};
use super::song::Song;

pub const MAX_JUMPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum JumpKind {
    #[default]
    Jump, // the position goes to `to` (Marker loop, Marker skip)
    Pause, // playback stops at `at`; Play continues from there
    JumpThenPause, // a skip whose section ends on a pause lands there and stops
    Stop, // "!stop": playback stops and the UI does Stop
    Metronome, // "!metronome": switches the metronome (`to`: 0 off, 1 on, 2 the other way)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerJump {
    pub at: i64,
    pub kind: JumpKind,
    pub to: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkerPlan {
    pub jumps: [MarkerJump; MAX_JUMPS], // sorted by `at`
    pub count: usize,
    pub wrap_to: i64,  // where Song mode goes back to at the song's end (FL's "Loop" marker; else 0)
    pub start: i64,    // FL's "Start" marker (< 0 = none)
    pub song_end: i64,  // the song's end (> 0: overrides Song::song_length for the wrap)
}

impl Default for MarkerPlan {
    fn default() -> Self {
        Self { jumps: [MarkerJump::default(); MAX_JUMPS], count: 0, wrap_to: 0, start: -1, song_end: 0 }
    }
}

impl MarkerPlan {
    // The first jump in (from, to]: reached by playing from `from` to `to`.
    pub fn first_in(&self, from: f64, to: f64) -> Option<&MarkerJump> {
        for j in self.jumps.iter().take(self.count) {
            let at = j.at as f64;
            if at > from && at <= to {
                return Some(j);
            }
            if at > to {
                break;
            }
        }
        None
    }
}

// The position is a double that moves by n · ticksPerSample per block, so a point it must stop at
// is taken as reached within a rounding error.
pub const TRANSPORT_TICK_EPSILON: f64 = 1e-6;

pub fn transport_reached(position: f64, point: f64) -> bool {
    position >= point - TRANSPORT_TICK_EPSILON
}

// The samples to play from `position` until `point` (1 at least, `n` at most).
pub fn transport_samples_until(position: f64, point: f64, ticks_per_sample: f64, n: i32) -> i32 {
    if ticks_per_sample <= 0.0 || n <= 1 {
        return n.max(1);
    }
    let samples = ((point - position - TRANSPORT_TICK_EPSILON) / ticks_per_sample).ceil();
    if samples >= n as f64 { n } else { (samples as i32).max(1) }
}

// One step of the audio thread's transport: how many of `n` samples to play before a marker jump /
// pause or the user's quantized jump falls due, and what happens after them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerStep {
    pub samples: i32,
    pub jump: Option<MarkerJump>,
    pub user_jump: bool,
}

fn next_marker_tick(list: &[Marker], i: usize, song_end: i64) -> i64 {
    for m in &list[i + 1..] {
        if m.tick > list[i].tick {
            return m.tick;
        }
    }
    song_end
}

pub fn make_marker_plan(song: &Song, commands: bool) -> MarkerPlan {
    let mut plan = MarkerPlan::default();
    let list = song.markers_ref();
    let song_end = song.song_length();
    plan.song_end = song_end;
    let mut has_loop = false;

    for (i, m) in list.iter().enumerate() {
        let mut jump = MarkerJump { at: m.tick, ..Default::default() };

        match m.action {
            Marker::MARKER_LOOP => {
                // the section from this marker to the next one (or the song's end) repeats
                jump.at = next_marker_tick(list, i, song_end);
                jump.to = m.tick;
            }
            Marker::MARKER_SKIP => {
                // the section from this marker to the next one is skipped
                jump.to = next_marker_tick(list, i, song_end);
            }
            Marker::MARKER_PAUSE => {
                jump.kind = JumpKind::Pause;
                jump.to = m.tick;
            }
            Marker::SONG_LOOP => {
                plan.wrap_to = m.tick;
                has_loop = true;
                continue;
            }
            Marker::START => {
                if plan.start < 0 {
                    plan.start = m.tick;
                }
                continue;
            }
            Marker::NONE => {
                // a plain marker named "!command"
                let command = if commands && !m.is_signature() { markers::parse_command(song, &m.name) } else { markers::MarkerCommand::default() };
                match command.kind {
                    markers::CommandKind::None => continue,
                    markers::CommandKind::Jump => jump.to = command.to,
                    markers::CommandKind::Pause => {
                        jump.kind = JumpKind::Pause;
                        jump.to = m.tick;
                    }
                    markers::CommandKind::Stop => {
                        jump.kind = JumpKind::Stop;
                        jump.to = m.tick;
                    }
                    markers::CommandKind::Metronome => {
                        jump.kind = JumpKind::Metronome;
                        jump.to = command.value as i64;
                    }
                }
            }
            _ => continue,
        }

        if jump.kind == JumpKind::Jump && jump.to == jump.at {
            continue; // nowhere to go
        }
        if jump.at <= 0 && jump.kind != JumpKind::Jump {
            continue; // (a pause, stop or metronome switch at the very start would only fire when the song wraps)
        }
        if plan.count < MAX_JUMPS {
            plan.jumps[plan.count] = jump;
            plan.count += 1;
        }
    }

    // without a Loop marker the song starts over at the Start marker
    if !has_loop && plan.start > 0 {
        plan.wrap_to = plan.start;
    }

    plan.jumps[..plan.count].sort_by_key(|j| j.at);

    // A skip lands on the next marker; when that is a skip too, FL skips its section as well;
    // landing on a pause stops there. The chain is followed once, here.
    for i in 0..plan.count {
        if plan.jumps[i].kind != JumpKind::Jump || plan.jumps[i].to <= plan.jumps[i].at {
            continue; // (a marker loop jumps back to its own marker)
        }
        for _guard in 0..MAX_JUMPS {
            let to = plan.jumps[i].to;
            let mut next = None;
            for k in 0..plan.count {
                let o = plan.jumps[k];
                if o.at == to && (o.kind == JumpKind::Pause || (o.kind == JumpKind::Jump && o.to > o.at)) {
                    next = Some(k);
                    break;
                }
            }
            let Some(k) = next else { break };
            if plan.jumps[k].kind == JumpKind::Pause {
                plan.jumps[i].kind = JumpKind::JumpThenPause;
                break;
            }
            plan.jumps[i].to = plan.jumps[k].to;
        }
    }
    plan
}

pub fn marker_step(plan: &MarkerPlan, position: f64, n: i32, ticks_per_sample: f64, pending_at: f64) -> MarkerStep {
    let mut step = MarkerStep { samples: n, ..Default::default() };
    if n <= 0 || ticks_per_sample <= 0.0 {
        return step;
    }
    let end = position + n as f64 * ticks_per_sample;
    step.jump = plan.first_in(position, end).copied();
    if pending_at >= 0.0 && pending_at <= end && (step.jump.is_none() || pending_at <= step.jump.unwrap().at as f64) {
        // the user's jump comes first; a marker after it is reached from the new place
        step.jump = None;
        step.user_jump = true;
        step.samples = transport_samples_until(position, pending_at, ticks_per_sample, n);
    } else if let Some(jump) = step.jump {
        step.samples = transport_samples_until(position, jump.at as f64, ticks_per_sample, n);
    }
    step
}

pub mod markers {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    // LYNX extra (issue #304): REAPER-style command markers and =START / =END
    static COMMAND_MARKERS_ON: AtomicBool = AtomicBool::new(true);
    static RANGE_MARKERS_ON: AtomicBool = AtomicBool::new(true);
    pub fn command_markers_on() -> bool {
        COMMAND_MARKERS_ON.load(Ordering::Relaxed)
    }
    pub fn set_command_markers_on(on: bool) {
        COMMAND_MARKERS_ON.store(on, Ordering::Relaxed);
    }
    pub fn range_markers_on() -> bool {
        RANGE_MARKERS_ON.load(Ordering::Relaxed)
    }
    pub fn set_range_markers_on(on: bool) {
        RANGE_MARKERS_ON.store(on, Ordering::Relaxed);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum CommandKind {
        #[default]
        None,
        Stop,
        Pause,
        Jump,
        Metronome,
    }

    // What a marker named "!command" does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MarkerCommand {
        pub kind: CommandKind,
        pub to: i64,
        pub value: i32, // metronome: 0 off, 1 on, 2 the other way
    }

    impl Default for MarkerCommand {
        fn default() -> Self {
            Self { kind: CommandKind::None, to: 0, value: 2 }
        }
    }

    fn lower_trimmed(text: &str) -> String {
        text.trim_matches([' ', '\t']).to_lowercase()
    }

    fn words(text: &str) -> Vec<String> {
        text.split([' ', '\t', ';', ',']).filter(|w| !w.is_empty()).map(str::to_string).collect()
    }

    fn all_digits(w: &str) -> bool {
        !w.is_empty() && w.len() <= 6 && w.bytes().all(|c| c.is_ascii_digit())
    }

    // The tick where bar `number` (1 = the first) starts, following the time signature changes.
    fn bar_tick(song: &Song, number: i32) -> i64 {
        let mut tick = 0;
        for _bar in 1..number {
            let b = song.bar_at(tick);
            if b.length <= 0 {
                return -1;
            }
            tick = b.tick + b.length;
        }
        tick
    }

    // The command a marker's name holds.
    pub fn parse_command(song: &Song, name: &str) -> MarkerCommand {
        let mut c = MarkerCommand::default();
        let text = lower_trimmed(name);
        if !command_markers_on() || text.len() < 2 || !text.starts_with('!') {
            return c;
        }
        let w = words(&text[1..]);
        if w.is_empty() {
            return c;
        }
        let verb = w[0].as_str();
        if verb == "stop" || verb == "1016" {
            c.kind = CommandKind::Stop;
        } else if verb == "pause" || verb == "1008" {
            c.kind = CommandKind::Pause;
        } else if verb == "metronome" || verb == "click" || verb == "40364" {
            c.kind = CommandKind::Metronome;
            c.value = if w.len() > 1 && w[1] == "on" {
                1
            } else if w.len() > 1 && w[1] == "off" {
                0
            } else {
                2
            };
        } else if (verb == "goto" || verb == "jump") && w.len() > 1 {
            // a bar number, else a marker's name (the rest of the text, as typed)
            if all_digits(&w[1]) {
                let bar: i32 = w[1].parse().unwrap_or(0);
                let tick = if (1..=9999).contains(&bar) { bar_tick(song, bar) } else { -1 };
                if tick < 0 {
                    return MarkerCommand::default();
                }
                c.to = tick;
            } else {
                let start = text.find(&w[1]).map(|p| p).unwrap_or(0).max(1 + verb.len());
                let wanted = lower_trimmed(&text[start..]);
                let found = song.markers_ref().iter().find(|m| !m.is_signature() && lower_trimmed(&m.name) == wanted);
                match found {
                    Some(m) => c.to = m.tick,
                    None => return MarkerCommand::default(),
                }
            }
            c.kind = CommandKind::Jump;
        }
        c
    }

    fn named_marker(song: &Song, name: &str) -> i64 {
        if !range_markers_on() {
            return -1;
        }
        for m in song.markers_ref() {
            if !m.is_signature() && m.action == Marker::NONE && lower_trimmed(&m.name) == name {
                return m.tick;
            }
        }
        -1
    }

    pub fn range_marker_start(song: &Song) -> i64 {
        named_marker(song, "=start")
    }
    pub fn range_marker_end(song: &Song) -> i64 {
        named_marker(song, "=end")
    }

    // The command's short text for the marker's hint, "" for none.
    pub fn command_text(song: &Song, name: &str, arg: &mut String) -> String {
        arg.clear();
        let c = parse_command(song, name);
        match c.kind {
            CommandKind::Stop => return "Stop".to_string(),
            CommandKind::Pause => return "Pause".to_string(),
            CommandKind::Metronome => {
                return if c.value == 1 {
                    "Metronome on"
                } else if c.value == 0 {
                    "Metronome off"
                } else {
                    "Metronome on/off"
                }
                .to_string()
            }
            CommandKind::Jump => {
                let bar = song.bar_at(c.to);
                *arg = bar.number.to_string();
                return "Go to bar {0}".to_string();
            }
            CommandKind::None => {}
        }
        let lower = lower_trimmed(name);
        if lower == "=start" && range_marker_start(song) >= 0 {
            return "The song's export starts here".to_string();
        }
        if lower == "=end" && range_marker_end(song) >= 0 {
            return "The song's export ends here".to_string();
        }
        String::new()
    }

    // The tick where a jump asked at `position` happens (quantize: 0 Off, 1 Beats, 2 Bars, 3 2 bars, 4 4, 5 8).
    pub fn quantized_jump_tick(song: &Song, position: f64, quantize: i32) -> i64 {
        let at = position.max(0.0).floor() as i64;
        if quantize <= 0 {
            return at;
        }
        if quantize == 1 {
            return (at / PPQ as i64 + 1) * PPQ as i64;
        }
        let every = match quantize {
            2 => 1,
            3 => 2,
            4 => 4,
            _ => 8,
        };
        let mut bar = song.bar_at(at);
        let mut tick = bar.tick + bar.length;
        let mut number = bar.number + 1;
        for _guard in 0..64 {
            if (number - 1) % every == 0 {
                break;
            }
            bar = song.bar_at(tick);
            tick = bar.tick + bar.length;
            number = bar.number + 1;
        }
        tick
    }

    // Gives `marker` FL's action `action`.
    pub fn set_action(song: &Song, marker: &mut Marker, action: i32) {
        if action == Marker::TIME_SIGNATURE {
            if !marker.is_signature() {
                let bar = song.bar_at(marker.tick);
                marker.numerator = (bar.length / PPQ as i64).clamp(1, 32) as i32; // in quarter notes
                marker.denominator = 4;
            }
            marker.action = 0;
            return;
        }
        marker.numerator = 0;
        marker.denominator = 4;
        marker.action = action.clamp(0, Marker::KEY_SCALE);
    }

    fn has_marker_at(song: &Song, tick: i64) -> bool {
        song.markers_ref().iter().any(|m| m.tick == tick)
    }

    // Ctrl+T "Add auto": a plain marker at `tick` named "Auto", "Auto #2"...; its index.
    pub fn add_auto(song: &mut Song, tick: i64) -> i32 {
        let tick = tick.max(0);
        if let Some(i) = song.markers_ref().iter().position(|m| m.tick == tick) {
            return i as i32;
        }
        let mut n = 1;
        let name = loop {
            let name = if n == 1 { "Auto".to_string() } else { format!("Auto #{n}") };
            if !song.markers_ref().iter().any(|m| m.name == name) {
                break name;
            }
            n += 1;
        };
        song.add_marker(Marker { tick, name: name.clone(), ..Default::default() });
        song.markers_ref()
            .iter()
            .position(|m| m.tick == tick && m.name == name)
            .map(|i| i as i32)
            .unwrap_or(-1)
    }

    // Shift+T "Place loop": every song Loop marker goes; unless the old one was at `tick`, one is placed there.
    pub fn place_song_loop(song: &mut Song, tick: i64) {
        let tick = tick.max(0);
        let mut old = -1;
        song.markers().retain(|m| {
            if !m.is_signature() && m.action == Marker::SONG_LOOP {
                old = m.tick;
                false
            } else {
                true
            }
        });
        if old == tick {
            return;
        }
        song.add_marker(Marker { tick, action: Marker::SONG_LOOP, ..Default::default() });
    }

    // The time signature in force at `tick`.
    pub fn signature_at(song: &Song, tick: i64) -> (i32, i32) {
        let mut sig = (song.beats_per_bar.max(1), meter_unit(song.beat_unit));
        for m in song.markers_ref() {
            if m.is_signature() && m.tick <= tick {
                sig = (m.numerator, m.denominator);
            }
        }
        sig
    }

    // Shift+Alt+T "Add time signature change...".
    pub fn add_signature_change(song: &mut Song, from: i64, to: i64, numerator: i32, denominator: i32) {
        let from = from.max(0) / PPQ as i64 * PPQ as i64;
        let before = signature_at(song, from);
        let mut restore = false;
        let mut to = to;
        if to > 0 && to != song.song_length() {
            to = to / PPQ as i64 * PPQ as i64;
            restore = to > from && !song.markers_ref().iter().any(|m| m.is_signature() && m.tick == to);
        }
        let put = |song: &mut Song, at: i64, n: i32, d: i32| {
            song.add_marker(Marker {
                tick: at,
                name: format!("{n}/{d}"),
                numerator: n,
                denominator: d,
                ..Default::default()
            });
        };
        put(song, from, numerator.clamp(1, 32), denominator.clamp(1, 32));
        if restore {
            put(song, to, before.0, before.1);
        }
    }

    // "Add one every" N bars: plain markers on every N-th bar line of the time selection (else the whole song).
    pub fn add_every(song: &mut Song, bars: i32) {
        let bars = bars.max(1);
        let (from, to) = if song.has_loop() { (song.loop_start, song.loop_end) } else { (0, song.song_length()) };
        let list = song.bars_between(from, to);
        for b in list {
            if b.tick < from || (b.number - 1) % bars != 0 || has_marker_at(song, b.tick) {
                continue;
            }
            song.add_marker(Marker { tick: b.tick, name: b.number.to_string(), ..Default::default() });
        }
    }

    // "Add two...": a plain marker at each end of the time selection.
    pub fn add_pair(song: &mut Song, base: &str) -> i32 {
        if !song.has_loop() {
            return 0;
        }
        let name = |part: &str| if base.is_empty() { part.to_string() } else { format!("{base} - {part}") };
        let (start, end) = (song.loop_start, song.loop_end);
        song.add_marker(Marker { tick: start, name: name("start"), ..Default::default() });
        song.add_marker(Marker { tick: end, name: name("end"), ..Default::default() });
        2
    }

    // "Add jump to next bar": a Marker skip at `tick` and a plain marker one bar later.
    pub fn add_jump_to_next_bar(song: &mut Song, tick: i64) {
        let tick = tick.max(0);
        let length = song.bar_at(tick).length.max(1);
        song.add_marker(Marker { tick, action: Marker::MARKER_SKIP, ..Default::default() });
        if !has_marker_at(song, tick + length) {
            song.add_marker(Marker { tick: tick + length, ..Default::default() });
        }
    }

    // The sections around marker `index`: [a0, a1) then [a1, b1).
    fn content_sections(song: &Song, index: i32, direction: i32) -> Option<(i64, i64, i64)> {
        let list = song.markers_ref();
        if index < 0 || index as usize >= list.len() || direction == 0 {
            return None;
        }
        let end = song.song_length().max(list.last().unwrap().tick);
        let tick = list[index as usize].tick;
        let after = |t: i64| list.iter().find(|m| m.tick > t).map(|m| m.tick).unwrap_or(end);
        if direction > 0 {
            let (a0, a1) = (tick, after(tick));
            if a1 >= end {
                return None; // (no marker after this one)
            }
            Some((a0, a1, after(a1)))
        } else {
            if tick <= 0 {
                return None;
            }
            let a0 = list.iter().map(|m| m.tick).filter(|&t| t < tick).fold(0, i64::max);
            Some((a0, tick, after(tick)))
        }
        .filter(|&(a0, a1, b1)| a1 > a0 && b1 > a1)
    }

    pub fn can_move_content(song: &Song, index: i32, direction: i32) -> bool {
        content_sections(song, index, direction).is_some()
    }

    // FL's marker menu "Move content left / right".
    pub fn move_content(song: &mut Song, index: i32, direction: i32) -> bool {
        let Some((a0, a1, b1)) = content_sections(song, index, direction) else { return false };
        let (length_a, length_b) = (a1 - a0, b1 - a1);
        let moved = |t: i64| {
            if t >= a0 && t < a1 {
                t + length_b
            } else if t >= a1 && t < b1 {
                t - length_a
            } else {
                t
            }
        };
        for c in song.playlist.edit() {
            c.start = moved(c.start);
        }
        let list = song.markers().clone();
        song.markers().clear();
        for mut m in list {
            m.tick = moved(m.tick);
            song.add_marker(m);
        }
        true
    }

    // Time markers › "Delete": the markers in [loopStart, loopEnd) go, or every marker without a selection.
    pub fn delete_in_selection(song: &mut Song) -> i32 {
        let before = song.markers_ref().len();
        if song.has_loop() {
            let (from, to) = (song.loop_start, song.loop_end);
            song.markers().retain(|m| !(m.tick >= from && m.tick < to));
        } else {
            song.markers().clear();
        }
        (before - song.markers_ref().len()) as i32
    }

    // "Change to marker loop": the time selection becomes a Marker loop and a marker at its end; cleared.
    pub fn change_to_marker_loop(song: &mut Song) {
        if !song.has_loop() {
            return;
        }
        let (from, to) = (song.loop_start, song.loop_end);
        let mut started = false;
        for m in song.markers().iter_mut() {
            if m.tick == from && !m.is_signature() {
                m.action = Marker::MARKER_LOOP;
                started = true;
                break;
            }
        }
        if !started {
            song.add_marker(Marker { tick: from, action: Marker::MARKER_LOOP, ..Default::default() });
        }
        if !has_marker_at(song, to) {
            song.add_marker(Marker { tick: to, ..Default::default() });
        }
        song.loop_start = 0;
        song.loop_end = 0;
    }

    // FL's name of an action ("Marker loop"...), empty for none.
    pub fn action_name(action: i32) -> &'static str {
        match action {
            Marker::START => "Start",
            Marker::SONG_LOOP => "Loop",
            Marker::PATTERN_LENGTH => "Pattern length",
            Marker::MARKER_LOOP => "Marker loop",
            Marker::MARKER_SKIP => "Marker skip",
            Marker::MARKER_PAUSE => "Marker pause",
            Marker::BAR_OVERRIDE => "Bar override",
            Marker::TIME_SIGNATURE => "Time signature",
            Marker::PUNCH_IN => "Start recording",
            Marker::PUNCH_OUT => "Stop recording",
            Marker::LOOP_LENGTH => "Loop length",
            Marker::KEY_SCALE => "Key/Scale",
            _ => "",
        }
    }

    // The action's short tag on the ruler, "" for plain markers.
    pub fn action_tag(action: i32) -> &'static str {
        match action {
            Marker::START => "\u{25b6}",        // ▶
            Marker::SONG_LOOP => "\u{21ba}",     // ↺
            Marker::MARKER_LOOP => "\u{21b6}",   // ↶
            Marker::MARKER_SKIP => "\u{21b7}",   // ↷
            Marker::MARKER_PAUSE => "\u{2016}",  // ‖
            Marker::BAR_OVERRIDE => "\u{21e5}",  // ⇥
            Marker::PATTERN_LENGTH => "\u{2194}", // ↔
            Marker::KEY_SCALE => "\u{266f}",     // ♯
            Marker::PUNCH_IN | Marker::PUNCH_OUT => "\u{25cf}", // ●
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::markers::*;

    fn song_with_markers() -> Song {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        s.playlist.push(super::super::clip::Clip { length: 16 * bar, ..Default::default() });
        s.add_marker(Marker { tick: 4 * bar, action: Marker::MARKER_LOOP, ..Default::default() });
        s.add_marker(Marker { tick: 8 * bar, action: Marker::MARKER_PAUSE, ..Default::default() });
        s.add_marker(Marker { tick: 12 * bar, action: Marker::MARKER_SKIP, ..Default::default() });
        s.add_marker(Marker { tick: 16 * bar, ..Default::default() });
        s
    }

    #[test]
    fn the_plan_holds_the_jumps_and_chains_skips() {
        let s = song_with_markers();
        let bar = s.bar_ticks();
        let plan = make_marker_plan(&s, true);
        assert_eq!(plan.song_end, 16 * bar);
        assert_eq!(plan.count, 3);
        // the loop at 4 goes back to itself at 8; the pause at 8; the skip at 12 goes to 16
        assert_eq!(plan.jumps[0], MarkerJump { at: 8 * bar, kind: JumpKind::Jump, to: 4 * bar });
        assert_eq!(plan.jumps[1], MarkerJump { at: 8 * bar, kind: JumpKind::Pause, to: 8 * bar });
        assert_eq!(plan.jumps[2], MarkerJump { at: 12 * bar, kind: JumpKind::Jump, to: 16 * bar });
        // no loop marker at 0: the wrap is the Start marker or 0
        assert_eq!(plan.wrap_to, 0);
        // a skip landing on a pause stops there
        let mut s2 = Song::default();
        let bar = s2.bar_ticks();
        s2.playlist.push(super::super::clip::Clip { length: 8 * bar, ..Default::default() });
        s2.add_marker(Marker { tick: 2 * bar, action: Marker::MARKER_SKIP, ..Default::default() });
        s2.add_marker(Marker { tick: 4 * bar, action: Marker::MARKER_PAUSE, ..Default::default() });
        let plan = make_marker_plan(&s2, true);
        assert!(plan.jumps.iter().take(plan.count).any(|j| j.kind == JumpKind::JumpThenPause));
        // the step stops at the jump
        let step = marker_step(&plan, 4.0 * bar as f64 - 1.0, 1000, 1.0, -1.0);
        assert_eq!(step.jump.map(|j| j.at), Some(4 * bar));
        assert_eq!(step.samples, 1);
        // a user jump comes first
        let step = marker_step(&plan, 0.0, 1000, 1.0, 100.0);
        assert!(step.jump.is_none() && step.user_jump);
        assert_eq!(transport_samples_until(0.0, 100.0, 1.0, 1000), 100);
        assert!(transport_reached(99.9999999, 100.0));
        assert!(!transport_reached(99.99, 100.0));
    }

    #[test]
    fn command_markers_parse() {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        s.playlist.push(super::super::clip::Clip { length: 8 * bar, ..Default::default() });
        assert_eq!(parse_command(&s, "!stop").kind, CommandKind::Stop);
        assert_eq!(parse_command(&s, " !1016 ").kind, CommandKind::Stop);
        assert_eq!(parse_command(&s, "!pause").kind, CommandKind::Pause);
        assert_eq!(parse_command(&s, "!metronome").value, 2);
        assert_eq!(parse_command(&s, "!metronome off").value, 0);
        let jump = parse_command(&s, "!goto 3");
        assert_eq!(jump.kind, CommandKind::Jump);
        assert_eq!(jump.to, 2 * bar);
        assert_eq!(parse_command(&s, "!goto 9999").kind, CommandKind::Jump);
        assert_eq!(parse_command(&s, "!goto 10000").kind, CommandKind::None);
        assert_eq!(parse_command(&s, "nothing").kind, CommandKind::None);
        s.add_marker(Marker { tick: bar, name: "Here".into(), ..Default::default() });
        assert_eq!(parse_command(&s, "!goto here").to, bar);
        assert_eq!(parse_command(&s, "!goto missing").kind, CommandKind::None);
        let mut arg = String::new();
        assert_eq!(command_text(&s, "!goto 3", &mut arg), "Go to bar {0}");
        assert_eq!(arg, "3");
        assert_eq!(command_text(&s, "!stop", &mut arg), "Stop");
        assert_eq!(command_text(&s, "plain", &mut arg), "");
        // the extra can be switched off
        set_command_markers_on(false);
        assert_eq!(parse_command(&s, "!stop").kind, CommandKind::None);
        set_command_markers_on(true);
        s.add_marker(Marker { tick: 0, name: "=START".into(), ..Default::default() });
        s.add_marker(Marker { tick: 4 * bar, name: "=end".into(), ..Default::default() });
        assert_eq!(range_marker_start(&s), 0);
        assert_eq!(range_marker_end(&s), 4 * bar);
        assert_eq!(command_text(&s, "=start", &mut arg), "The song's export starts here");
        set_range_markers_on(false);
        assert_eq!(range_marker_start(&s), -1);
        set_range_markers_on(true);
    }

    #[test]
    fn marker_commands_edit_the_song() {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        s.playlist.push(super::super::clip::Clip { length: 8 * bar, ..Default::default() });
        assert_eq!(add_auto(&mut s, bar), 0);
        assert_eq!(s.markers_ref()[0].name, "Auto");
        assert_eq!(add_auto(&mut s, bar), 0); // (kept)
        assert_eq!(add_auto(&mut s, 2 * bar), 1);
        assert_eq!(s.markers_ref()[1].name, "Auto #2");
        // place loop: one Loop marker, the same key again takes it away
        place_song_loop(&mut s, bar);
        let loops: Vec<i64> = s.markers_ref().iter().filter(|m| m.action == Marker::SONG_LOOP).map(|m| m.tick).collect();
        assert_eq!(loops, vec![bar]);
        place_song_loop(&mut s, 3 * bar);
        let loops: Vec<i64> = s.markers_ref().iter().filter(|m| m.action == Marker::SONG_LOOP).map(|m| m.tick).collect();
        assert_eq!(loops, vec![3 * bar]);
        place_song_loop(&mut s, 3 * bar);
        assert!(!s.markers_ref().iter().any(|m| m.action == Marker::SONG_LOOP));
        // signatures
        let mut s = Song::default();
        s.beats_per_bar = 4;
        add_signature_change(&mut s, bar / 2, 0, 7, 8);
        assert_eq!(signature_at(&s, bar / 2), (7, 8));
        assert_eq!(s.markers_ref()[0].tick, bar / 2);
        // add every: one marker per N bars
        let mut s = Song::default();
        s.playlist.push(super::super::clip::Clip { length: 8 * bar, ..Default::default() });
        add_every(&mut s, 2);
        assert_eq!(s.markers_ref().len(), 4);
        assert_eq!(s.markers_ref()[1].name, "3");
        // pair and jump
        let mut s = Song::default();
        s.loop_start = bar;
        s.loop_end = 3 * bar;
        assert_eq!(add_pair(&mut s, "cut"), 2);
        assert_eq!(s.markers_ref()[0].name, "cut - start");
        add_jump_to_next_bar(&mut s, 0);
        assert!(s.markers_ref().iter().any(|m| m.action == Marker::MARKER_SKIP));
        // delete in selection
        let removed = delete_in_selection(&mut s);
        assert!(removed > 0);
        assert!(!s.markers_ref().iter().any(|m| m.tick >= bar && m.tick < 3 * bar));
        // change to marker loop
        let mut s = Song::default();
        s.loop_start = bar;
        s.loop_end = 2 * bar;
        change_to_marker_loop(&mut s);
        assert!(s.markers_ref().iter().any(|m| m.action == Marker::MARKER_LOOP));
        assert!(!s.has_loop());
        assert_eq!(action_name(Marker::MARKER_LOOP), "Marker loop");
        assert_eq!(action_tag(Marker::PUNCH_IN), "\u{25cf}");
        assert_eq!(action_name(123), "");
    }

    #[test]
    fn moving_content_swaps_two_sections() {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        s.playlist.push(super::super::clip::Clip { start: 0, length: bar, track: 0, ..Default::default() });
        s.playlist.push(super::super::clip::Clip { start: bar, length: bar, track: 1, ..Default::default() });
        s.add_marker(Marker { tick: 0, ..Default::default() });
        s.add_marker(Marker { tick: bar, ..Default::default() });
        s.add_marker(Marker { tick: 2 * bar, ..Default::default() });
        assert!(can_move_content(&s, 0, 1));
        assert!(move_content(&mut s, 0, 1));
        assert_eq!(s.playlist[0].start, bar); // (the second section moved left)
        assert_eq!(s.playlist[1].start, 0);
        assert!(!can_move_content(&s, 0, -1));
        // the action set
        let mut s = Song::default();
        let mut m = Marker { tick: 4 * bar, ..Default::default() };
        set_action(&s, &mut m, Marker::TIME_SIGNATURE);
        assert!(m.is_signature());
        set_action(&s, &mut m, Marker::MARKER_LOOP);
        assert!(!m.is_signature());
        assert_eq!(m.action, Marker::MARKER_LOOP);
        let _ = quantized_jump_tick(&s, 0.0, 0);
    }
}
