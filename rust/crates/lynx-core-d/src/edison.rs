//! FL Edison (pure part): record-mode gate, parameters and saved-state parser.
//! Port of the pure logic of `src/core/EdisonFx.h/.cpp`. The audio Processor and Session stay in the DSP crates.

pub const PARAM_RECORD_MODE: usize = 0;
pub const PARAM_APPEND: usize = 1;
pub const PARAM_MUTE_INPUT: usize = 2;
pub const PARAM_SLAVE: usize = 3;
pub const PARAM_LOOP_PLAY: usize = 4;
pub const PARAM_MAX_TIME: usize = 5;
pub const PARAM_NOISE_THRESHOLD: usize = 6;
pub const PARAM_IGNORE_OWN_SELECTION: usize = 7;
pub const PARAM_COUNT: usize = 8;

pub const MODE_COUNT: usize = 4;
pub const MAX_TIME_COUNT: usize = 7;
pub const MAX_MINUTES: [i64; MAX_TIME_COUNT] = [0, 1, 3, 5, 10, 30, 60]; // 0 = forever
pub const DEFAULT_NOISE_THRESHOLD: f32 = 0.02;
pub const HOLD_SECONDS: f64 = 1.0;
pub const PRE_ROLL_SECONDS: f64 = 0.1;

/// FL's fresh-slot parameters (on input, append on, 30 min, threshold 0.02).
pub const DEFAULT_PARAMS: [f32; PARAM_COUNT] = [
    1.0 / 3.0,
    1.0,
    0.0,
    0.0,
    0.0,
    5.0 / 6.0,
    DEFAULT_NOISE_THRESHOLD,
    0.0,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    Now = 0,
    #[default]
    OnInput = 1,
    Input = 2,
    OnPlay = 3,
}

impl Mode {
    pub fn from_raw(v: i32) -> Self {
        match v.clamp(0, 3) {
            0 => Mode::Now,
            1 => Mode::OnInput,
            2 => Mode::Input,
            _ => Mode::OnPlay,
        }
    }
    pub fn value(self) -> f32 {
        self as i32 as f32 / 3.0
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Now => "Now",
            Mode::OnInput => "On input",
            Mode::Input => "Input",
            Mode::OnPlay => "On play",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Mode::Now => "Recording starts at once",
            Mode::OnInput => "Recording starts with the first sound above the threshold",
            Mode::Input => "Records only while there is sound above the threshold",
            Mode::OnPlay => "Records only while the song is playing",
        }
    }
}

pub fn mode_of(params: &[f32]) -> Mode {
    let v = params.get(PARAM_RECORD_MODE).copied().unwrap_or(0.0);
    Mode::from_raw((v * 3.0).round() as i32)
}

pub fn mode_value(m: Mode) -> f32 {
    m.value()
}

pub fn max_time_index_of(params: &[f32]) -> i32 {
    let v = params.get(PARAM_MAX_TIME).copied().unwrap_or(0.0);
    ((v * 6.0).round() as i32).clamp(0, 6)
}

pub fn max_frames_of(params: &[f32], sample_rate: f64) -> i64 {
    (MAX_MINUTES[max_time_index_of(params) as usize] as f64 * 60.0 * sample_rate).round() as i64
}

/// The mixer "Open audio editor and record" preset: on play, 5 min, append off, slave on.
pub fn set_open_and_record(params: &mut [f32]) {
    if params.len() > PARAM_MAX_TIME {
        params[PARAM_RECORD_MODE] = mode_value(Mode::OnPlay);
        params[PARAM_MAX_TIME] = 3.0 / 6.0;
        params[PARAM_APPEND] = 0.0;
        params[PARAM_SLAVE] = 1.0;
    }
}

pub fn param_text(param: usize, value: f32) -> String {
    match param {
        PARAM_RECORD_MODE => mode_of(&[value]).name().to_string(),
        PARAM_MAX_TIME => {
            let minutes = MAX_MINUTES[max_time_index_of(&{
                let mut p = [0.0f32; PARAM_COUNT];
                p[PARAM_MAX_TIME] = value;
                p
            }) as usize];
            if minutes == 0 {
                "Forever".to_string()
            } else {
                format!("{minutes} min")
            }
        }
        PARAM_NOISE_THRESHOLD => {
            if value <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", 20.0 * (value as f64).log10())
            }
        }
        PARAM_APPEND | PARAM_MUTE_INPUT | PARAM_SLAVE | PARAM_LOOP_PLAY | PARAM_IGNORE_OWN_SELECTION => {
            if value >= 0.5 {
                "on".to_string()
            } else {
                "off".to_string()
            }
        }
        _ => String::new(),
    }
}

// --- the record-mode gate ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Off,
    Waiting,
    Recording,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub write: bool,
    pub pre_roll: bool,
    pub jump_marker: bool,
}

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
                    self.hold = self.hold_length;
                } else if self.current == Mode::Input {
                    self.hold = (self.hold - frames).max(0);
                }
                d.write = self.hold > 0;
                d.pre_roll = d.write && before <= 0;
            }
            Mode::OnPlay => {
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
}

// --- FL's saved state ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct FlState {
    pub version: i32,
    pub mode: Mode,
    pub new_project: bool, // = Append off
    pub loop_play: bool,
    pub mute_input: bool,
    pub no_auto_scroll: bool,
    pub max_time: i32, // index into MAX_MINUTES; FL_LAYOUT default 5 (30 min)
    pub slave: bool,
    pub ignore_host_selection: bool,
    pub ignore_own_selection: bool,
    pub noise_threshold: f32,
    pub wav_offset: usize,
    pub wav_size: usize,
}

impl Default for FlState {
    fn default() -> Self {
        Self {
            version: 0,
            mode: Mode::OnInput,
            new_project: false,
            loop_play: false,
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

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

pub fn parse_fl_state(state: &[u8]) -> Option<FlState> {
    if state.len() < 4 + 8 + 4 {
        return None;
    }
    let mut s = FlState::default();
    let mut version = u32_at(state, 0);
    if version >= 0xd0004 {
        return None; // newer than the layout read here
    }
    if version > 0xffff {
        version >>= 16;
    }
    s.version = version as i32;

    let mut p = 4 + if s.version < 5 { 8 } else { 12 };
    let size: u64;
    if s.version < 13 {
        if p + 4 > state.len() {
            return None;
        }
        size = u32_at(state, p) as u64;
        p += 4;
    } else {
        if p + 8 > state.len() {
            return None;
        }
        size = u64::from_le_bytes(state[p..p + 8].try_into().unwrap());
        p += 8;
    }
    if size > (state.len() - p) as u64 {
        return None;
    }
    if size >= 12 && &state[p..p + 4] == b"RIFF" {
        s.wav_offset = p;
        s.wav_size = size as usize;
    }
    p += size as usize;

    // the sample's name, then selection / view / noise threshold: read when the name is one zero byte
    if s.version >= 7 && p + 1 + 36 <= state.len() && state[p] == 0 {
        let threshold = f32::from_le_bytes(state[p + 1 + 32..p + 1 + 36].try_into().unwrap());
        if threshold.is_finite() && (0.0..=1.0).contains(&threshold) {
            s.noise_threshold = threshold;
        }
    }

    // the switches are the last bytes: 20 since version 6, 12 before (8 in version 1)
    let tail = if s.version < 2 {
        8
    } else if s.version < 6 {
        12
    } else {
        20
    };
    if state.len() < p + tail {
        return Some(s);
    }
    let t = state.len() - tail;
    s.mode = Mode::from_raw(u32_at(state, t) as i32);
    s.new_project = state[t + 4] != 0;
    s.loop_play = state[t + 5] != 0;
    s.mute_input = state[t + 6] != 0;
    s.no_auto_scroll = state[t + 7] != 0;
    if tail >= 12 {
        let mut index = u32_at(state, t + 8) as i32;
        if s.version < 11 {
            // minutes then: the last choice at least that long, scanning down from the longest
            let minutes = index;
            index = MAX_TIME_COUNT as i32 - 1;
            for i in (0..MAX_TIME_COUNT as i32).rev() {
                if minutes <= MAX_MINUTES[i as usize] as i32 {
                    index = i;
                }
            }
        }
        s.max_time = index.clamp(0, 6);
    }
    if tail >= 20 {
        s.slave = state[t + 16] != 0;
        s.ignore_host_selection = state[t + 17] != 0;
        s.ignore_own_selection = state[t + 18] != 0;
    }
    Some(s)
}

pub fn to_params(s: &FlState, params: &mut [f32]) {
    if params.len() < PARAM_COUNT {
        return;
    }
    params[PARAM_RECORD_MODE] = mode_value(s.mode);
    params[PARAM_APPEND] = if s.new_project { 0.0 } else { 1.0 };
    params[PARAM_MUTE_INPUT] = if s.mute_input { 1.0 } else { 0.0 };
    params[PARAM_SLAVE] = if s.slave { 1.0 } else { 0.0 };
    params[PARAM_LOOP_PLAY] = if s.loop_play { 1.0 } else { 0.0 };
    params[PARAM_MAX_TIME] = s.max_time as f32 / 6.0;
    params[PARAM_NOISE_THRESHOLD] = s.noise_threshold;
    params[PARAM_IGNORE_OWN_SELECTION] = if s.ignore_own_selection { 1.0 } else { 0.0 };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fl_effects::make_effect_slot;
    use lynx_core::song::mixer::EffectKind;

    // The flState() builder of tests/Edison190cdTests.inc (version 13, empty-name layout).
    fn fl_state(
        wav: &[u8],
        mode: u32,
        new_project: bool,
        loop_play: bool,
        mute: bool,
        max_time: u32,
        slave: bool,
        ignore_own: bool,
        threshold: f32,
    ) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(0x000d0003u32.to_le_bytes());
        b.extend(std::iter::repeat(0u8).take(12));
        b.extend((wav.len() as u32).to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend_from_slice(wav);
        b.push(0);
        for v in [-1.0f64, -1.0, 0.0, 1.0] {
            b.extend(v.to_le_bytes());
        }
        b.extend(threshold.to_le_bytes());
        b.extend(std::iter::repeat(0u8).take(40));
        b.extend(mode.to_le_bytes());
        b.push(new_project as u8);
        b.push(loop_play as u8);
        b.push(mute as u8);
        b.push(0);
        b.extend(max_time.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.push(slave as u8);
        b.push(0);
        b.push(ignore_own as u8);
        b.push(0);
        b
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_the_plugin_is_a_slot_kind_with_fl_defaults)
    #[test]
    fn plugin_defaults() {
        let p = DEFAULT_PARAMS;
        assert_eq!(mode_of(&p), Mode::OnInput);
        assert!(p[PARAM_APPEND] >= 0.5);
        assert!(p[PARAM_MUTE_INPUT] < 0.5);
        assert!(p[PARAM_SLAVE] < 0.5);
        assert_eq!(max_time_index_of(&p), 5);
        assert_eq!(MAX_MINUTES[5], 30);
        assert!((p[PARAM_NOISE_THRESHOLD] - 0.02).abs() < 1.0e-6);
        assert_eq!(max_frames_of(&p, 48000.0), 30 * 60 * 48000);
        let mut forever = p;
        forever[PARAM_MAX_TIME] = 0.0;
        assert_eq!(max_frames_of(&forever, 48000.0), 0);
        assert_eq!(Mode::Now.name(), "Now");
        assert_eq!(Mode::OnInput.name(), "On input");
        assert_eq!(Mode::Input.name(), "Input");
        assert_eq!(Mode::OnPlay.name(), "On play");
        for m in 0..4 {
            let mode = Mode::from_raw(m);
            let mut q = p;
            q[PARAM_RECORD_MODE] = mode_value(mode);
            assert_eq!(mode_of(&q), mode);
        }
        assert_eq!(param_text(PARAM_MAX_TIME, p[PARAM_MAX_TIME]), "30 min");
        assert_eq!(param_text(PARAM_MAX_TIME, 0.0), "Forever");
        assert_eq!(param_text(PARAM_NOISE_THRESHOLD, 0.0), "-inf dB");
        assert_eq!(param_text(PARAM_RECORD_MODE, mode_value(Mode::OnPlay)), "On play");
        assert_eq!(param_text(PARAM_APPEND, 1.0), "on");
        assert_eq!(param_text(PARAM_APPEND, 0.0), "off");
    }

    // Derived from tests/Edison190cdTests.inc (edison190ct_open_and_record_preset_and_fresh_defaults)
    #[test]
    fn open_and_record_preset() {
        let fresh = DEFAULT_PARAMS;
        let mut armed = fresh;
        set_open_and_record(&mut armed);
        assert_eq!(mode_of(&armed), Mode::OnPlay);
        assert_eq!(max_time_index_of(&armed), 3);
        assert_eq!(MAX_MINUTES[3], 5);
        assert!(armed[PARAM_APPEND] < 0.5 && armed[PARAM_SLAVE] >= 0.5);
        for i in [PARAM_MUTE_INPUT, PARAM_LOOP_PLAY, PARAM_NOISE_THRESHOLD, PARAM_IGNORE_OWN_SELECTION] {
            assert_eq!(armed[i], fresh[i]);
        }
        let mut old = fresh;
        old[PARAM_MAX_TIME] = 3.0 / 6.0;
        assert_eq!(max_time_index_of(&old), 3);
        assert_eq!(FlState::default().max_time, 5);
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_gate_now_writes_every_block)
    #[test]
    fn gate_now_writes_every_block() {
        let mut g = Gate::default();
        g.prepare(44100.0);
        assert_eq!(g.phase(), Phase::Off);
        assert!(!g.block(1.0, 512, true, false, 0.02).write);
        g.arm(Mode::Now);
        assert_eq!(g.phase(), Phase::Recording);
        for _ in 0..4 {
            let d = g.block(0.0, 512, false, false, 0.02);
            assert!(d.write && !d.pre_roll && !d.jump_marker);
        }
        g.disarm();
        assert_eq!(g.phase(), Phase::Off);
        assert!(!g.block(1.0, 512, true, false, 0.02).write);
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_gate_on_input_starts_with_the_first_sound_and_never_stops)
    #[test]
    fn gate_on_input_never_stops() {
        let mut g = Gate::default();
        g.prepare(44100.0);
        assert_eq!(g.hold_frames(), 44100);
        assert_eq!(g.pre_roll_frames(), 4410);
        g.arm(Mode::OnInput);
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(0.01, 512, true, false, 0.02).write);
        assert!(!g.block(0.02, 512, true, false, 0.02).write); // at the threshold: not above
        assert_eq!(g.phase(), Phase::Waiting);
        let first = g.block(0.5, 512, false, false, 0.02);
        assert!(first.write && first.pre_roll);
        assert_eq!(g.phase(), Phase::Recording);
        for _ in 0..2000 {
            let d = g.block(0.0, 512, false, false, 0.02);
            assert!(d.write && !d.pre_roll);
        }
        assert_eq!(g.phase(), Phase::Recording);
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_gate_input_pauses_after_the_hold_and_resumes_with_pre_roll)
    #[test]
    fn gate_input_hold_and_resume() {
        let mut g = Gate::default();
        g.prepare(48000.0);
        assert_eq!(g.hold_frames(), 48000);
        g.arm(Mode::Input);
        assert!(!g.block(0.0, 480, false, false, 0.02).write);
        let d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && d.pre_roll);
        let d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && !d.pre_roll);
        let written: i32 = (0..100).map(|_| g.block(0.0, 480, false, false, 0.02).write as i32).sum();
        assert_eq!(written, 99); // 1 s hold = 100 blocks; the 100th runs out
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(0.0, 480, false, false, 0.02).write);
        let d = g.block(0.3, 480, false, false, 0.02);
        assert!(d.write && d.pre_roll);
        for _ in 0..50 {
            g.block(0.0, 480, false, false, 0.02);
        }
        g.block(0.3, 480, false, false, 0.02); // refreshes the hold
        let written: i32 = (0..100).map(|_| g.block(0.0, 480, false, false, 0.02).write as i32).sum();
        assert_eq!(written, 99);
        assert!(!g.block(0.3, 480, false, false, 0.5).write);
        assert!(g.block(0.6, 480, false, false, 0.5).write);
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_gate_on_play_follows_the_transport_and_marks_song_jumps)
    #[test]
    fn gate_on_play_jumps() {
        let mut g = Gate::default();
        g.prepare(44100.0);
        g.arm(Mode::OnPlay);
        assert_eq!(g.phase(), Phase::Waiting);
        assert!(!g.block(1.0, 512, false, false, 0.02).write); // loud but stopped
        let d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && d.jump_marker && !d.pre_roll);
        assert_eq!(g.phase(), Phase::Recording);
        let d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && !d.jump_marker);
        let d = g.block(0.0, 512, true, true, 0.02);
        assert!(d.write && d.jump_marker);
        let d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && !d.jump_marker);
        assert!(!g.block(0.0, 512, false, false, 0.02).write);
        assert_eq!(g.phase(), Phase::Waiting);
        let d = g.block(0.0, 512, true, false, 0.02);
        assert!(d.write && d.jump_marker);
    }

    // Derived from tests/Edison190cdTests.inc (edison190cd_fl_state_keeps_the_slot_as_the_plugin_with_settings_and_audio)
    #[test]
    fn fl_state_and_slot_conversion() {
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
        let state = fl_state(&wav, 3, true, true, true, 5, true, true, 0.05);
        let parsed = parse_fl_state(&state).expect("parse FL state");
        assert_eq!(parsed.version, 13);
        assert_eq!(parsed.mode, Mode::OnPlay);
        assert!(parsed.new_project && parsed.loop_play && parsed.mute_input && parsed.slave && parsed.ignore_own_selection);
        assert_eq!(parsed.max_time, 5);
        assert!((parsed.noise_threshold - 0.05).abs() < 1.0e-7);
        assert_eq!(parsed.wav_size, wav.len());
        assert_eq!(&state[parsed.wav_offset..parsed.wav_offset + 4], b"RIFF");

        let slot = crate::fl_effects::effect_from_fl("Edison", &state, 140.0).expect("slot");
        assert_eq!(slot.kind, EffectKind::Edison);
        assert_eq!(mode_of(&slot.params), Mode::OnPlay);
        assert!(slot.params[PARAM_APPEND] < 0.5);
        assert!(slot.params[PARAM_LOOP_PLAY] >= 0.5);
        assert!(slot.params[PARAM_MUTE_INPUT] >= 0.5);
        assert!(slot.params[PARAM_SLAVE] >= 0.5);
        assert!(slot.params[PARAM_IGNORE_OWN_SELECTION] >= 0.5);
        assert_eq!(max_time_index_of(&slot.params), 5);
        assert!((slot.params[PARAM_NOISE_THRESHOLD] - 0.05).abs() < 1.0e-7);
        assert_eq!(slot.state.as_slice(), state.as_slice());

        // FL's defaults as FL saves an empty plugin: On input, append on, 30 min, threshold 0.02
        let fresh_state = fl_state(&[], 1, false, false, false, 5, false, false, 0.02);
        let fresh = crate::fl_effects::effect_from_fl("Edison", &fresh_state, 140.0).expect("fresh slot");
        let mut expected = [0.0f32; PARAM_COUNT];
        to_params(&parse_fl_state(&fresh_state).unwrap(), &mut expected);
        assert_eq!(&fresh.params[..PARAM_COUNT], &expected[..]);

        // garbage still yields the Edison slot; the parser refuses it
        assert!(parse_fl_state(&[]).is_none());
        let broken = crate::fl_effects::effect_from_fl("Edison", &[1, 2, 3], 140.0).expect("broken slot");
        assert_eq!(broken.kind, EffectKind::Edison);
        let cut = crate::fl_effects::effect_from_fl("Edison", &state[..40], 140.0).expect("cut slot");
        assert_eq!(cut.kind, EffectKind::Edison);
        let plain = make_effect_slot(EffectKind::Edison);
        assert_eq!(plain.kind, EffectKind::Edison);
    }

    // Edge case from the C++ parser (EdisonFx.cpp): pre-11 states stored minutes, not an index.
    #[test]
    fn old_version_minutes_become_index() {
        // version 5: p = 4+12, u32 size, tail 12 (version < 6) with minutes at t+8
        let mut b = Vec::new();
        b.extend(5u32.to_le_bytes());
        b.extend(std::iter::repeat(0u8).take(12));
        b.extend(0u32.to_le_bytes()); // size 0
        b.extend(std::iter::repeat(0u8).take(4)); // between WAV and tail
        b.extend(1u32.to_le_bytes()); // mode
        b.push(0);
        b.push(0);
        b.push(0);
        b.push(0);
        b.extend(4u32.to_le_bytes()); // 4 minutes -> smallest choice >= 4 is index 3 (5 min)
        let parsed = parse_fl_state(&b).expect("old state");
        assert_eq!(parsed.version, 5);
        assert_eq!(parsed.mode, Mode::OnInput);
        assert_eq!(parsed.max_time, 3);
        assert_eq!(parsed.wav_size, 0);
    }
}
