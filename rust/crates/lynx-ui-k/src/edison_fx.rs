//! FL Studio's Edison as a mixer effect: its parameters, the record-mode state machine, the take's document and the
//! plugin's saved state.
//!
//! Port of the non-realtime parts of `src/core/EdisonFx.h` / `.cpp`. The audio-thread `Processor` (lock-free ring,
//! playback rendering, the session registry) is host glue in this crate and stays with the host.

use lynx_engine::audio_edit as ae;

// --- parameters ---

pub const RECORD_MODE: usize = 0;
/// On: a new take goes after the audio already there; off: it replaces it.
pub const APPEND: usize = 1;
/// On: the slot's input is not passed on.
pub const MUTE_INPUT: usize = 2;
/// "Slave playback to host": while the song plays, the content plays at the song time.
pub const SLAVE: usize = 3;
/// The editor's Loop switch.
pub const LOOP_PLAY: usize = 4;
/// Index / 6 into [`MAX_MINUTES`].
pub const MAX_TIME: usize = 5;
/// Linear peak the input must exceed (On input / Input).
pub const NOISE_THRESHOLD: usize = 6;
/// Slave: the content starts at its first frame, not at the selection.
pub const IGNORE_OWN_SELECTION: usize = 7;
pub const PARAM_COUNT: usize = 8;

/// The effect's parameters, all 0…1.
pub type Params = [f32; PARAM_COUNT];

/// The parameter names, in order.
pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
    "Record mode",
    "Append",
    "Mute input",
    "Slave playback to host",
    "Loop",
    "Maximum recording time",
    "Noise threshold",
    "Ignore own selection",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// "Start recording immediately".
    Now,
    /// "Start recording when input is detected".
    #[default]
    OnInput,
    /// "Record detected input": pauses when the input stops.
    Input,
    /// "Record when host is playing".
    OnPlay,
}

pub const MODE_COUNT: i32 = 4;
/// 0 = forever.
pub const MAX_MINUTES: [i32; 7] = [0, 1, 3, 5, 10, 30, 60];
pub const MAX_TIME_COUNT: i32 = 7;
pub const DEFAULT_NOISE_THRESHOLD: f32 = 0.02;
/// Input: how long the recording goes on after the last block above the threshold.
pub const HOLD_SECONDS: f64 = 1.0;
/// On input / Input: what is kept from before the input was heard.
pub const PRE_ROLL_SECONDS: f64 = 0.1;

/// The settings a fresh slot has: On input, Append on, Mute input off, Slave off, Loop off, 30 min, threshold 0.02,
/// Ignore own selection off.
pub fn defaults() -> Params {
    let mut p = [0.0f32; PARAM_COUNT];
    p[RECORD_MODE] = mode_value(Mode::OnInput);
    p[APPEND] = 1.0;
    p[MUTE_INPUT] = 0.0;
    p[SLAVE] = 0.0;
    p[LOOP_PLAY] = 0.0;
    p[MAX_TIME] = 5.0 / 6.0; // 30 min
    p[NOISE_THRESHOLD] = DEFAULT_NOISE_THRESHOLD;
    p[IGNORE_OWN_SELECTION] = 0.0;
    p
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Now => "Now",
        Mode::OnInput => "On input",
        Mode::Input => "Input",
        Mode::OnPlay => "On play",
    }
}

pub fn mode_hint(m: Mode) -> &'static str {
    match m {
        Mode::Now => "Recording starts at once",
        Mode::OnInput => "Recording starts with the first sound above the threshold",
        Mode::Input => "Records only while there is sound above the threshold",
        Mode::OnPlay => "Records only while the song is playing",
    }
}

pub fn mode_of(params: &Params) -> Mode {
    match ((params[RECORD_MODE] * 3.0).round() as i32).clamp(0, MODE_COUNT - 1) {
        0 => Mode::Now,
        1 => Mode::OnInput,
        2 => Mode::Input,
        _ => Mode::OnPlay,
    }
}

pub fn mode_value(m: Mode) -> f32 {
    m as i32 as f32 / 3.0
}

/// The settings FL gives the Edison that a mixer track's "Open audio editor and record" loads: On play, 5 min,
/// Append off, Slave on. A plain open and a fresh slot keep [`defaults`].
pub fn set_open_and_record(params: &mut Params) {
    params[RECORD_MODE] = mode_value(Mode::OnPlay);
    params[MAX_TIME] = 3.0 / (MAX_TIME_COUNT - 1) as f32; // 5 min
    params[APPEND] = 0.0;
    params[SLAVE] = 1.0;
}

pub fn max_time_index_of(params: &Params) -> i32 {
    ((params[MAX_TIME] * (MAX_TIME_COUNT - 1) as f32).round() as i32).clamp(0, MAX_TIME_COUNT - 1)
}

/// Frames a take may hold at `sample_rate` (0 = no limit).
pub fn max_frames_of(params: &Params, sample_rate: f64) -> i64 {
    (MAX_MINUTES[max_time_index_of(params) as usize] as f64 * 60.0 * sample_rate).round() as i64
}

/// The text of a parameter's value (empty for an unknown parameter).
pub fn param_text(param: usize, value: f32) -> String {
    let mut p = [0.0f32; PARAM_COUNT];
    match param {
        RECORD_MODE => {
            p[RECORD_MODE] = value;
            mode_name(mode_of(&p)).to_string()
        }
        MAX_TIME => {
            p[MAX_TIME] = value;
            let minutes = MAX_MINUTES[max_time_index_of(&p) as usize];
            if minutes == 0 { "Forever".to_string() } else { format!("{minutes} min") }
        }
        NOISE_THRESHOLD => {
            if value <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", 20.0 * (value as f64).log10())
            }
        }
        APPEND | MUTE_INPUT | SLAVE | LOOP_PLAY | IGNORE_OWN_SELECTION => {
            if value >= 0.5 { "on" } else { "off" }.to_string()
        }
        _ => String::new(),
    }
}

// --- the record-mode state machine ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Record is off.
    Off,
    /// Armed: waiting for the input (On input / Input) or for the song to play (On play).
    Waiting,
    /// Blocks are written to the take.
    Recording,
}

/// What one block does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Decision {
    /// This block goes to the take.
    pub write: bool,
    /// …after the pre-roll kept from the blocks before it.
    pub pre_roll: bool,
    /// A "Song jump" marker belongs at the start of this block.
    pub jump_marker: bool,
}

/// The record-mode state machine, block by block.
#[derive(Clone, Debug)]
pub struct Gate {
    current: Mode,
    state: Phase,
    hold: i32,
    hold_length: i32,
    pre_roll_length: i32,
    jump_pending: bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            current: Mode::OnInput,
            state: Phase::Off,
            hold: 0,
            hold_length: 44100,
            pre_roll_length: 4410,
            jump_pending: false,
        }
    }
}

impl Gate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.hold_length = ((sample_rate * HOLD_SECONDS).round() as i32).max(1);
        self.pre_roll_length = ((sample_rate * PRE_ROLL_SECONDS).round() as i32).max(1);
    }

    pub fn arm(&mut self, mode: Mode) {
        self.current = mode;
        self.hold = 0;
        self.jump_pending = false;
        self.state = if mode == Mode::Now { Phase::Recording } else { Phase::Waiting };
    }

    pub fn disarm(&mut self) {
        self.state = Phase::Off;
        self.hold = 0;
        self.jump_pending = false;
    }

    /// One block of the slot's input: its peak, its length, whether the song plays and whether its position jumped.
    pub fn block(&mut self, peak: f32, frames: i32, host_playing: bool, host_jumped: bool, threshold: f32) -> Decision {
        let mut d = Decision::default();
        if self.state == Phase::Off {
            return d;
        }
        match self.current {
            Mode::Now => d.write = true,
            Mode::OnInput | Mode::Input => {
                let before = self.hold;
                if peak > threshold {
                    self.hold = self.hold_length; // heard: the hold starts again
                } else if self.current == Mode::Input {
                    self.hold = (self.hold - frames).max(0); // only "Input" runs out
                }
                d.write = self.hold > 0;
                d.pre_roll = d.write && before <= 0;
            }
            Mode::OnPlay => {
                // FL writes a "Song jump" marker where each stretch of playback starts in the take and at every jump
                let starts = host_playing && self.state != Phase::Recording;
                if (host_jumped || starts) && host_playing {
                    self.jump_pending = true;
                }
                d.write = host_playing;
                if d.write && self.jump_pending {
                    d.jump_marker = true;
                    self.jump_pending = false;
                }
            }
        }
        self.state = if d.write { Phase::Recording } else { Phase::Waiting };
        d
    }

    pub fn phase(&self) -> Phase {
        self.state
    }
    pub fn mode(&self) -> Mode {
        self.current
    }
    pub fn hold_frames(&self) -> i32 {
        self.hold_length
    }
    pub fn pre_roll_frames(&self) -> i32 {
        self.pre_roll_length
    }
}

// --- the slot's document ---

/// `base` with a take: Append on → after the audio already there; off → the take alone (the title is kept).
/// `jumps`: take frames that get a "Song jump" marker.
pub fn with_take(base: &ae::Document, take: &ae::Audio, jumps: &[i64], append_take: bool) -> ae::Document {
    let mut d = ae::Document::new();
    let mut at = 0i64;
    let mut scale = 1.0;
    if append_take && !base.audio.empty() {
        d = base.clone();
        at = d.audio.frames();
        scale = base.audio.sample_rate / take.sample_rate.max(1.0);
        ae::insert(&mut d, at, take); // (converted to the document's format)
    } else {
        d.title = base.title.clone();
        d.audio = take.clone();
    }
    for j in jumps {
        let start = (at + (*j as f64 * scale).round() as i64).clamp(0, d.audio.frames());
        ae::add_marker(&mut d, start, "Song jump");
    }
    d
}

// --- FL's saved state (slot record 0xD5) ---

#[derive(Clone, Debug, PartialEq)]
pub struct FlState {
    pub version: i32,
    pub mode: Mode,
    /// = Append off.
    pub new_project: bool,
    pub loop_: bool,
    pub mute_input: bool,
    pub no_auto_scroll: bool,
    /// (only for states too old to hold it: FL's default, 30 min)
    pub max_time: i32,
    pub slave: bool,
    pub ignore_host_selection: bool,
    pub ignore_own_selection: bool,
    pub noise_threshold: f32,
    /// The RIFF/WAVE image of the sample inside the state.
    pub wav_offset: usize,
    pub wav_size: usize,
}

impl Default for FlState {
    fn default() -> Self {
        Self {
            version: 0,
            mode: Mode::OnInput,
            new_project: false,
            loop_: false,
            mute_input: false,
            no_auto_scroll: false,
            max_time: 5,
            slave: false,
            ignore_host_selection: false,
            ignore_own_selection: false,
            noise_threshold: DEFAULT_NOISE_THRESHOLD,
            wav_offset: 0,
            wav_size: 0,
        }
    }
}

pub fn parse_fl_state(state: &[u8]) -> Option<FlState> {
    let u32_at = |at: usize| -> u32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&state[at..at + 4]);
        u32::from_le_bytes(b)
    };
    if state.len() < 4 + 8 + 4 {
        return None;
    }
    let mut s = FlState::default();
    let mut version = u32_at(0);
    if version >= 0xd0004 {
        return None; // newer than the layout read here
    }
    if version > 0xffff {
        version >>= 16;
    }
    s.version = version as i32;

    let mut p = 4 + if version < 5 { 8 } else { 12 };
    let size: u64 = if version < 13 {
        if p + 4 > state.len() {
            return None;
        }
        let v = u32_at(p) as u64;
        p += 4;
        v
    } else {
        if p + 8 > state.len() {
            return None;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&state[p..p + 8]);
        p += 8;
        u64::from_le_bytes(b)
    };
    if size > (state.len() - p) as u64 {
        return None;
    }
    if size >= 12 && &state[p..p + 4] == b"RIFF" {
        s.wav_offset = p;
        s.wav_size = size as usize;
    }
    p += size as usize;

    // the sample's name, then selection (2 doubles), view (2 doubles) and the noise threshold: read when the name is
    // empty (one zero byte)
    if version >= 7 && p + 1 + 36 <= state.len() && state[p] == 0 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&state[p + 1 + 32..p + 1 + 36]);
        let threshold = f32::from_le_bytes(b);
        if threshold.is_finite() && (0.0..=1.0).contains(&threshold) {
            s.noise_threshold = threshold;
        }
    }

    // the switches are the last bytes of the state: 20 since version 6, 12 before (8 in version 1)
    let tail: usize = if version < 2 {
        8
    } else if version < 6 {
        12
    } else {
        20
    };
    if state.len() < p + tail {
        return Some(s);
    }
    let t = state.len() - tail;
    s.mode = match (u32_at(t) as i32).clamp(0, MODE_COUNT - 1) {
        0 => Mode::Now,
        1 => Mode::OnInput,
        2 => Mode::Input,
        _ => Mode::OnPlay,
    };
    s.new_project = state[t + 4] != 0;
    s.loop_ = state[t + 5] != 0;
    s.mute_input = state[t + 6] != 0;
    s.no_auto_scroll = state[t + 7] != 0;
    if tail >= 12 {
        let mut index = u32_at(t + 8) as i32;
        if version < 11 {
            // minutes then: the first choice that long
            let minutes = index;
            index = MAX_TIME_COUNT - 1;
            for i in (0..MAX_TIME_COUNT).rev() {
                if minutes <= MAX_MINUTES[i as usize] {
                    index = i;
                }
            }
        }
        s.max_time = index.clamp(0, MAX_TIME_COUNT - 1);
    }
    if tail >= 20 {
        s.slave = state[t + 16] != 0;
        s.ignore_host_selection = state[t + 17] != 0;
        s.ignore_own_selection = state[t + 18] != 0;
    }
    Some(s)
}

pub fn to_params(s: &FlState, params: &mut Params) {
    params[RECORD_MODE] = mode_value(s.mode);
    params[APPEND] = if s.new_project { 0.0 } else { 1.0 };
    params[MUTE_INPUT] = if s.mute_input { 1.0 } else { 0.0 };
    params[SLAVE] = if s.slave { 1.0 } else { 0.0 };
    params[LOOP_PLAY] = if s.loop_ { 1.0 } else { 0.0 };
    params[MAX_TIME] = s.max_time as f32 / (MAX_TIME_COUNT - 1) as f32;
    params[NOISE_THRESHOLD] = s.noise_threshold;
    params[IGNORE_OWN_SELECTION] = if s.ignore_own_selection { 1.0 } else { 0.0 };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: i64, rate: f64) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        d.audio.channels = vec![vec![0.0f32; frames as usize]; 2];
        for i in 0..frames as usize {
            d.audio.channels[0][i] = (i % 200) as f32 / 400.0;
            d.audio.channels[1][i] = -((i % 300) as f32) / 600.0;
        }
        d
    }

    fn put32(b: &mut Vec<u8>, v: u32) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_double(b: &mut Vec<u8>, v: f64) {
        b.extend_from_slice(&v.to_le_bytes());
    }

    // A state in the layout FL writes for the plugin: version, 12 bytes, 64-bit size + WAV image, an empty name,
    // selection / view / noise threshold, (envelopes), the 20 bytes of switches.
    fn fl_state(wav: &[u8], mode: u32, new_project: bool, loop_: bool, mute: bool, max_time: u32, slave: bool, ignore_own: bool, threshold: f32) -> Vec<u8> {
        let mut b = Vec::new();
        put32(&mut b, 0x000d0003);
        b.extend_from_slice(&[0u8; 12]);
        put32(&mut b, wav.len() as u32);
        put32(&mut b, 0);
        b.extend_from_slice(wav);
        b.push(0); // name
        put_double(&mut b, -1.0);
        put_double(&mut b, -1.0);
        put_double(&mut b, 0.0);
        put_double(&mut b, 1.0);
        b.extend_from_slice(&threshold.to_le_bytes());
        b.extend_from_slice(&[0u8; 40]); // (what lies between is not read)
        put32(&mut b, mode);
        b.push(new_project as u8);
        b.push(loop_ as u8);
        b.push(mute as u8);
        b.push(0);
        put32(&mut b, max_time);
        put32(&mut b, 0);
        b.push(slave as u8);
        b.push(0);
        b.push(ignore_own as u8);
        b.push(0);
        b
    }

    #[test]
    fn the_defaults_are_fls() {
        let p = defaults();
        assert_eq!(mode_of(&p), Mode::OnInput);
        assert!(p[APPEND] >= 0.5);
        assert!(p[MUTE_INPUT] < 0.5);
        assert!(p[SLAVE] < 0.5);
        assert_eq!(max_time_index_of(&p), 5);
        assert_eq!(MAX_MINUTES[5], 30);
        assert!((p[NOISE_THRESHOLD] - 0.02).abs() < 1e-6);
        assert_eq!(max_frames_of(&p, 48000.0), 30 * 60 * 48000);
        let mut forever = p;
        forever[MAX_TIME] = 0.0;
        assert_eq!(max_frames_of(&forever, 48000.0), 0);
        assert_eq!(mode_name(Mode::Now), "Now");
        assert_eq!(mode_name(Mode::OnInput), "On input");
        assert_eq!(mode_name(Mode::Input), "Input");
        assert_eq!(mode_name(Mode::OnPlay), "On play");
        for m in 0..MODE_COUNT {
            let mode = match m {
                0 => Mode::Now,
                1 => Mode::OnInput,
                2 => Mode::Input,
                _ => Mode::OnPlay,
            };
            let mut p = defaults();
            p[RECORD_MODE] = mode_value(mode);
            assert_eq!(mode_of(&p), mode);
        }
        assert_eq!(param_text(MAX_TIME, p[MAX_TIME]), "30 min");
    }

    #[test]
    fn open_and_record_preset() {
        let fresh = defaults();
        let mut armed = fresh;
        set_open_and_record(&mut armed);
        assert_eq!(mode_of(&armed), Mode::OnPlay);
        assert_eq!(max_time_index_of(&armed), 3);
        assert_eq!(MAX_MINUTES[3], 5);
        assert!(armed[APPEND] < 0.5 && armed[SLAVE] >= 0.5);
        assert_eq!(armed[MUTE_INPUT], fresh[MUTE_INPUT]);
        assert_eq!(armed[LOOP_PLAY], fresh[LOOP_PLAY]);
        assert_eq!(armed[NOISE_THRESHOLD], fresh[NOISE_THRESHOLD]);
        assert_eq!(armed[IGNORE_OWN_SELECTION], fresh[IGNORE_OWN_SELECTION]);
    }

    #[test]
    fn gate_now_writes_every_block() {
        let mut g = Gate::new();
        g.prepare(44100.0);
        assert_eq!(g.phase(), Phase::Off);
        assert!(!g.block(1.0, 512, true, false, 0.02).write); // not armed: nothing
        g.arm(Mode::Now);
        assert_eq!(g.phase(), Phase::Recording);
        for _ in 0..4 {
            let d = g.block(0.0, 512, false, false, 0.02); // silence, song stopped: still written
            assert!(d.write && !d.pre_roll && !d.jump_marker);
        }
        g.disarm();
        assert_eq!(g.phase(), Phase::Off);
        assert!(!g.block(1.0, 512, true, false, 0.02).write);
    }

    #[test]
    fn gate_on_input_starts_with_the_first_sound_and_never_stops() {
        let mut g = Gate::new();
        g.prepare(44100.0);
        assert_eq!(g.hold_frames(), 44100);
        assert_eq!(g.pre_roll_frames(), 4410);
        g.arm(Mode::OnInput);
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(0.01, 512, true, false, 0.02).write); // below the threshold
        assert!(!g.block(0.02, 512, true, false, 0.02).write); // at it: not above
        assert_eq!(g.phase(), Phase::Waiting);
        let first = g.block(0.5, 512, false, false, 0.02);
        assert!(first.write && first.pre_roll);
        assert_eq!(g.phase(), Phase::Recording);
        // minutes of silence later it still records (only "Input" runs out)
        for _ in 0..20000 {
            let d = g.block(0.0, 512, false, false, 0.02);
            assert!(d.write && !d.pre_roll);
        }
        assert_eq!(g.phase(), Phase::Recording);
    }

    #[test]
    fn gate_input_pauses_after_the_hold_and_resumes_with_pre_roll() {
        let mut g = Gate::new();
        g.prepare(48000.0);
        assert_eq!(g.hold_frames(), 48000);
        g.arm(Mode::Input);
        assert!(!g.block(0.0, 480, false, false, 0.02).write);
        let mut d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && d.pre_roll);
        d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && !d.pre_roll); // going on: no second pre-roll
        // silence: 1 s of hold = 100 blocks of 480; the 99 first are still written, the 100th is not
        let mut written = 0;
        for _ in 0..100 {
            if g.block(0.0, 480, false, false, 0.02).write {
                written += 1;
            }
        }
        assert_eq!(written, 99);
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(0.0, 480, false, false, 0.02).write);
        d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && d.pre_roll); // heard again: a new piece with its pre-roll
        // a sound inside the hold starts the hold again
        for _ in 0..50 {
            g.block(0.0, 480, false, false, 0.02);
        }
        g.block(0.3, 480, false, false, 0.02);
        let mut written = 0;
        for _ in 0..100 {
            if g.block(0.0, 480, false, false, 0.02).write {
                written += 1;
            }
        }
        assert_eq!(written, 99);
        // the threshold is the plugin's own
        assert!(!g.block(0.3, 480, false, false, 0.5).write);
        assert!(g.block(0.6, 480, false, false, 0.5).write);
    }

    #[test]
    fn gate_on_play_follows_the_transport_and_marks_song_jumps() {
        let mut g = Gate::new();
        g.prepare(44100.0);
        g.arm(Mode::OnPlay);
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(1.0, 512, false, false, 0.02).write); // loud but stopped
        let mut d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && d.jump_marker && !d.pre_roll); // silent but playing: FL marks where the take starts
        assert_eq!(g.phase(), Phase::Recording);
        d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && !d.jump_marker);
        d = g.block(0.0, 512, true, true, 0.02);
        assert!(d.write && d.jump_marker); // the song jumped
        d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && !d.jump_marker); // one marker per jump
        assert!(!g.block(0.0, 512, false, false, 0.02).write); // stop pauses
        assert_eq!(g.phase(), Phase::Waiting);
        d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && d.jump_marker); // the song starts again: a marker where it resumes
    }

    #[test]
    fn a_take_is_appended_or_replaces_the_audio() {
        let mut base = ramp(1000, 44100.0);
        base.title = "Take".into();
        ae::add_marker(&mut base, 100, "here");
        let mut take = ae::Audio::new();
        take.sample_rate = 44100.0;
        take.channels = vec![vec![0.5f32; 500]; 2];

        let appended = with_take(&base, &take, &[250], true);
        assert_eq!(appended.audio.frames(), 1500);
        assert_eq!(appended.audio.channels[0][999], base.audio.channels[0][999]);
        assert_eq!(appended.audio.channels[0][1000], 0.5);
        assert_eq!(appended.audio.channels[1][1499], 0.5);
        assert_eq!(appended.markers.len(), 2);
        assert_eq!((appended.markers[0].start, appended.markers[0].name.as_str()), (100, "here"));
        assert_eq!((appended.markers[1].start, appended.markers[1].name.as_str()), (1250, "Song jump"));
        assert_eq!(appended.title, "Take");

        let replaced = with_take(&base, &take, &[250], false);
        assert_eq!(replaced.audio.frames(), 500);
        assert_eq!(replaced.audio.channels[0][0], 0.5);
        assert_eq!(replaced.markers.len(), 1);
        assert_eq!(replaced.markers[0].start, 250);

        // nothing there yet: Append makes the take the audio
        let empty = ae::Document::new();
        let first = with_take(&empty, &take, &[], true);
        assert_eq!(first.audio.frames(), 500);
        assert_eq!(first.audio.sample_rate, 44100.0);
        assert!(first.markers.is_empty());

        // a take at another rate is converted to the audio's rate, its markers with it
        let mut half = take.clone();
        half.sample_rate = 22050.0;
        let mixed = with_take(&base, &half, &[250], true);
        assert_eq!(mixed.audio.sample_rate, 44100.0);
        assert!((mixed.audio.frames() - 2000).abs() <= 2);
        assert_eq!(mixed.markers.len(), 2);
        assert_eq!(mixed.markers[1].start, 1500);
    }

    #[test]
    fn fl_state_is_parsed_and_put_into_the_params() {
        // a minimal WAV image: the parser only looks for the RIFF tag at the start
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.resize(44, 0);
        let state = fl_state(&wav, 3, true, true, true, 5, true, true, 0.05);
        let parsed = parse_fl_state(&state).expect("a state");
        assert_eq!(parsed.version, 13);
        assert_eq!(parsed.mode, Mode::OnPlay);
        assert!(parsed.new_project && parsed.loop_ && parsed.mute_input && parsed.slave && parsed.ignore_own_selection);
        assert_eq!(parsed.max_time, 5);
        assert!((parsed.noise_threshold - 0.05).abs() < 1e-7);
        assert_eq!(parsed.wav_size, wav.len());

        let mut params = defaults();
        to_params(&parsed, &mut params);
        assert_eq!(mode_of(&params), Mode::OnPlay);
        assert!(params[APPEND] < 0.5);
        assert!(params[LOOP_PLAY] >= 0.5);
        assert!(params[MUTE_INPUT] >= 0.5);
        assert!(params[SLAVE] >= 0.5);
        assert!(params[IGNORE_OWN_SELECTION] >= 0.5);
        assert_eq!(max_time_index_of(&params), 5);
        assert!((params[NOISE_THRESHOLD] - 0.05).abs() < 1e-7);

        // FL's defaults: On input, Append on, 30 minutes
        let fresh = parse_fl_state(&fl_state(&[], 1, false, false, false, 5, false, false, 0.02)).expect("a state");
        let mut p = defaults();
        to_params(&fresh, &mut p);
        assert_eq!(p, defaults());

        // garbage is not a state
        assert!(parse_fl_state(&[]).is_none());
        assert!(parse_fl_state(&[1, 2, 3]).is_none());
        // a state cut inside its audio image is not read as one
        assert!(parse_fl_state(&state[..40]).is_none());
    }
}
