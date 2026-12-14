//! Harmless LYNX front-end (the `HarmlessInstrument` half of `src/core/Harmless.cpp`):
//! the `Instrument` glue over [`Engine`], the UI→audio `Mailbox`, the rack rebuild
//! decision, the automation parameter table, the shared live-parameter queue and the
//! note identity/ownership the engine's `find_held` uses.
//!
//! The C++ derives from the `core/Instruments.h` framework. This crate has no rack or
//! `ChannelDef`, so `configure` takes the `ChannelDef` fields it reads as plain
//! arguments, and the trait methods are inherent methods with the same behaviour.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::harmless::{harmless_default_model_params, HARMLESS_COMBO_INDEX, HARMLESS_COMP_INDEX, HARMLESS_PARAM_COUNT};
use crate::harmless_engine::Engine;
use crate::harmless_fx::{make_maximus_preset, MaximusPreset};
use crate::host_slide::LiveChannelPitch;

/// LYNX's ticks per quarter note (`core/Song.h`), used by `set_song_position`.
pub const PPQ: f64 = 960.0;

// ---------------------------------------------------------------------------------------------------------------
// Automatable parameters (`core/EngineParams.h`, `harmlessEngineParams()` in `ModelParamsSynths.cpp`)

/// One automatable engine parameter: a 0…1 clip value maps to `[low, high]` in the
/// engine's raw units. Every Harmless control is stepped (whole FL integers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineParam {
    pub index: i32,
    pub low: f32,
    pub high: f32,
}

impl EngineParam {
    /// The raw state value of a 0…1 automation value (stepped: rounded half away from zero).
    pub fn raw(&self, value: f32) -> f32 {
        let v = value.clamp(0.0, 1.0);
        let r = self.low + v * (self.high - self.low);
        (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32
    }
}

const fn ep(index: i32, low: f32, high: f32) -> EngineParam {
    EngineParam { index, low, high }
}

/// `harmlessEngineParams()`, sorted by index (raw FL integers: every control stores
/// whole numbers).
pub const HARMLESS_ENGINE_PARAMS: &[EngineParam] = &[
    ep(0, -1000.0, 1000.0),
    ep(1, 0.0, 1024.0),
    ep(2, 0.0, 2048.0),
    ep(3, 0.0, 2048.0),
    ep(4, 0.0, 2048.0),
    ep(5, -1024.0, 1024.0),
    ep(6, -1024.0, 1024.0),
    ep(7, -1024.0, 1024.0),
    ep(8, -1024.0, 1024.0),
    ep(9, -1024.0, 1024.0),
    ep(10, -1024.0, 1024.0),
    ep(11, 0.0, 1000.0),
    ep(12, 0.0, 1000.0),
    ep(13, 0.0, 1000.0),
    ep(14, 0.0, 1000.0),
    ep(15, 0.0, 1000.0),
    ep(16, 0.0, 1000.0),
    ep(17, 0.0, 1000.0),
    ep(18, 0.0, 1000.0),
    ep(19, 0.0, 1000.0),
    ep(20, 0.0, 1000.0),
    ep(21, 0.0, 1000.0),
    ep(22, 0.0, 1000.0),
    ep(23, 0.0, 1000.0),
    ep(24, -1000.0, 1000.0),
    ep(25, 0.0, 1000.0),
    ep(26, 0.0, 1000.0),
    ep(27, 0.0, 1000.0),
    ep(28, 0.0, 1000.0),
    ep(29, 0.0, 1.0),
    ep(30, 0.0, 1.0),
    ep(31, 0.0, 1000.0),
    ep(32, 0.0, 1.0),
    ep(33, 0.0, 1.0),
    ep(34, 0.0, 1.0),
    ep(35, 0.0, 1.0),
    ep(36, 0.0, 2000.0),
    ep(37, 0.0, 1.0),
    ep(38, -2400.0, 2400.0),
    ep(39, -2400.0, 2400.0),
    ep(40, -1000.0, 1000.0),
    ep(41, 0.0, 1000.0),
    ep(42, -1000.0, 1000.0),
    ep(43, 0.0, 1.0),
    ep(44, 0.0, 1.0),
    ep(45, -1000.0, 1000.0),
    ep(46, 0.0, 1.0),
    ep(47, 0.0, 1.0),
    ep(48, 0.0, 1000.0),
    ep(49, 0.0, 1000.0),
    ep(50, -1000.0, 1000.0),
    ep(51, -1000.0, 1000.0),
    ep(52, -1000.0, 1000.0),
    ep(53, 0.0, 1.0),
    ep(54, 0.0, 8192.0),
    ep(55, 0.0, 1.0),
    ep(56, 0.0, 1000.0),
    ep(57, -2000.0, 2000.0),
    ep(58, -1000.0, 1000.0),
    ep(59, 0.0, 1000.0),
    ep(60, 0.0, 1.0),
    ep(61, -2400.0, 2400.0),
    ep(62, 0.0, 2048.0),
    ep(63, 0.0, 1.0),
    ep(64, 0.0, 1.0),
    ep(65, 1.0, 9.0),
    ep(66, 0.0, 128.0),
    ep(67, 0.0, 256.0),
    ep(68, 0.0, 128.0),
    ep(69, 0.0, 128.0),
    ep(70, 0.0, 2.0),
    ep(71, 0.0, 1000.0),
    ep(72, 0.0, 1.0),
    ep(73, 0.0, 10000.0),
    ep(74, -1000.0, 1000.0),
    ep(75, 0.0, 999.0),
    ep(76, -1000.0, 1000.0),
    ep(77, -8000.0, 8000.0),
    ep(78, -2000.0, 2000.0),
    ep(79, 0.0, 1000.0),
    ep(80, 0.0, 1000.0),
    ep(81, -1000.0, 1000.0),
    ep(82, 0.0, 1.0),
    ep(83, 0.0, 1024.0),
    ep(84, 0.0, 4.0),
    ep(85, 0.0, 3.0),
    ep(86, 0.0, 13.0),
    ep(87, 0.0, 1.0),
    ep(88, 0.0, 1000.0),
    ep(89, -8000.0, 8000.0),
    ep(90, 0.0, 9.0),
    ep(91, 0.0, 1000.0),
    ep(92, 0.0, 3.0),
    ep(93, 0.0, 1000.0),
    ep(94, 0.0, 900.0),
    ep(95, 0.0, 384.0),
    ep(96, 0.0, 6.0),
    ep(97, 0.0, 1000.0),
    ep(98, 0.0, 1000.0),
    ep(99, 0.0, 1.0),
    ep(100, 0.0, 16.0),
    ep(101, 0.0, 8.0),
    ep(102, 0.0, 9.0),
    ep(103, 0.0, 4.0),
    ep(104, 0.0, 11.0),
    ep(105, 0.0, 1.0),
    ep(106, 0.0, 1.0),
];

/// The parameter of `index` in a table sorted by index (`findEngineParam`).
pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    let (mut lo, mut hi) = (0usize, table.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if table[mid].index < index {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    table.get(lo).filter(|p| p.index == index)
}

// ---------------------------------------------------------------------------------------------------------------
// Settings handed from configure() (UI thread) to the audio thread without blocking

/// `Mailbox<T>`: one producer overwrites the pending value, one consumer takes it once.
/// The C++ spins on an atomic flag around a non-atomic payload; the mutex is only ever
/// held while that flag is set, so `read` still never blocks.
pub struct Mailbox<T> {
    busy: AtomicBool,
    pending: Mutex<Option<T>>,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self { busy: AtomicBool::new(false), pending: Mutex::new(None) }
    }
}

impl<T> Mailbox<T> {
    pub fn write(&self, value: T) {
        while self
            .busy
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
        self.busy.store(false, Ordering::Release);
    }

    /// The newest value, or `None` when nothing fresh arrived (or the other side is busy).
    pub fn read(&self) -> Option<T> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return None;
        }
        let value = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.busy.store(false, Ordering::Release);
        value
    }
}

/// `LiveParamQueue` (`core/EngineParams.h`): parameter changes from the UI thread to
/// the audio thread without rebuilding the engine. `push` fails when full; the caller
/// then rebuilds instead. Single producer, single consumer.
pub struct LiveParamQueue {
    items: VecDeque<(i32, f32)>,
}

impl Default for LiveParamQueue {
    fn default() -> Self {
        Self { items: VecDeque::with_capacity(Self::CAPACITY) }
    }
}

impl LiveParamQueue {
    /// The C++ ring's size; one slot stays free to tell full from empty.
    pub const CAPACITY: usize = 1024;

    pub fn push(&mut self, index: i32, value: f32) -> bool {
        if self.items.len() >= Self::CAPACITY - 1 {
            return false;
        }
        self.items.push_back((index, value));
        true
    }

    pub fn space(&self) -> usize {
        Self::CAPACITY - 1 - self.items.len()
    }

    pub fn drain(&mut self, mut apply: impl FnMut(i32, f32)) {
        while let Some((index, value)) = self.items.pop_front() {
            apply(index, value);
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// One configure() message. `raw` is the full `modelParams` prefix.
#[derive(Clone, Debug)]
pub struct Settings {
    pub raw: Vec<f32>,
    pub comp: Option<Arc<MaximusPreset>>,
    pub bpm: f64,
    pub pitch_cents: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { raw: harmless_default_model_params(), comp: None, bpm: 120.0, pitch_cents: 0.0 }
    }
}

/// FL's Harmless with an untouched preset (`defaultSettings()`).
pub fn default_settings() -> Settings {
    Settings::default()
}

fn same_preset(a: &Option<Arc<MaximusPreset>>, b: &Option<Arc<MaximusPreset>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

/// The rack's inputs: the nine effect knobs, the compressor type and the tempo.
pub fn rack_inputs_of(raw: &[f32], bpm: f64) -> [f32; 11] {
    let mut now = [0.0f32; 11];
    for i in 0..9 {
        now[i] = raw[90 + i];
    }
    now[9] = raw[HARMLESS_COMBO_INDEX + 3];
    now[10] = bpm as f32;
    now
}

/// `!rackBuilt || rackNow != rackInputs || settings.comp != rackComp || rate != rackRate`.
#[allow(clippy::too_many_arguments)]
pub fn rack_needs_rebuild(
    rack_built: bool,
    now: &[f32; 11],
    inputs: &[f32; 11],
    comp: &Option<Arc<MaximusPreset>>,
    rack_comp: &Option<Arc<MaximusPreset>>,
    rate: f64,
    rack_rate: f64,
) -> bool {
    !rack_built || now != inputs || !same_preset(comp, rack_comp) || rate != rack_rate
}

/// The note-id state of the C++ `Instrument` base (`onNoteId` / `offNoteId`).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoteIdentity {
    on_note_id: u32,
    off_note_id: u32,
}

impl NoteIdentity {
    pub fn set_next_note_id(&mut self, id: u32) {
        self.on_note_id = id;
    }
    pub fn set_next_note_off_id(&mut self, id: u32) {
        self.off_note_id = id;
    }
    pub fn starting_note_id(&self) -> u32 {
        self.on_note_id
    }
    pub fn ending_note_id(&self) -> u32 {
        self.off_note_id
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The instrument

pub struct HarmlessInstrument {
    engine: Engine,
    settings: Settings,
    mailbox: Mailbox<Settings>,
    comp_state: Vec<u8>,
    comp_preset: Option<Arc<MaximusPreset>>,
    dirty: bool,
    rack_built: bool,
    rack_inputs: [f32; 11],
    rack_comp: Option<Arc<MaximusPreset>>,
    rack_rate: f64,
    rate: f64,
    channel_vol: f64,
    channel_pan: f64,
    song_ticks: f64,
    since_ticks: i64,
    next_pan: f32,
    next_cents: f32,
    next_mod_x: f32,
    next_mod_y: f32,
    note_modulation: bool,
    live: LiveChannelPitch,
    identity: NoteIdentity,
}

impl Default for HarmlessInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl HarmlessInstrument {
    pub fn new() -> Self {
        let settings = default_settings();
        let mut engine = Engine::new();
        engine.p.build(&settings.raw, 44100.0, 0, settings.bpm);
        Self {
            engine,
            settings,
            mailbox: Mailbox::default(),
            comp_state: Vec::new(),
            comp_preset: None,
            dirty: false,
            rack_built: false,
            rack_inputs: [0.0; 11],
            rack_comp: None,
            rack_rate: 0.0,
            rate: 44100.0,
            channel_vol: 1.0,
            channel_pan: 0.0,
            song_ticks: -1.0,
            since_ticks: 0,
            next_pan: 0.0,
            next_cents: 0.0,
            next_mod_x: 0.5,
            next_mod_y: 0.5,
            note_modulation: false,
            live: LiveChannelPitch::default(),
            identity: NoteIdentity::default(),
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        if let Some(s) = self.mailbox.read() {
            self.settings = s;
        }
        self.rate = sample_rate;
        self.rack_built = false;
        self.rebuild();
        self.engine.reset();
        self.song_ticks = -1.0;
    }

    /// `ChannelDef` fields the C++ reads: `modelParams`, the project tempo, the
    /// sampler pitch (semitones) and the engine revision.
    pub fn configure(&mut self, model_params: &[f32], bpm: f64, pitch: f32, engine_rev: i32) {
        let mut s = default_settings();
        if model_params.len() >= HARMLESS_PARAM_COUNT {
            for (i, v) in s.raw.iter_mut().enumerate() {
                *v = if model_params[i].is_finite() { model_params[i] } else { 0.0 };
            }
        }
        s.bpm = if bpm > 0.0 { bpm } else { 120.0 };
        s.pitch_cents = pitch * 100.0;
        self.note_modulation = engine_rev >= 6;
        if model_params.len() > HARMLESS_COMP_INDEX {
            let count = model_params[HARMLESS_COMP_INDEX].max(0.0) as usize;
            if count > 0 && model_params.len() >= HARMLESS_COMP_INDEX + 1 + count {
                let state: Vec<u8> = model_params[HARMLESS_COMP_INDEX + 1..HARMLESS_COMP_INDEX + 1 + count]
                    .iter()
                    .map(|&v| v.clamp(0.0, 255.0) as u8)
                    .collect();
                // the same state keeps its preset (built again per edit cost 13 ms per channel)
                if self.comp_preset.is_none() || state != self.comp_state {
                    self.comp_preset = make_maximus_preset(&state);
                    self.comp_state = state;
                }
                s.comp = self.comp_preset.clone();
            }
        }
        self.mailbox.write(s);
    }

    pub fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    pub fn set_next_note_modulation(&mut self, mod_x: f32, mod_y: f32) {
        self.next_mod_x = mod_x;
        self.next_mod_y = mod_y;
    }

    pub fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
        self.engine.follow_pitch(self.live.now());
    }

    pub fn follows_channel_porta(&self) -> bool {
        true
    }

    pub fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        self.take();
        let to = 100.0 * key.clamp(0, 127) as f64 - 6000.0
            + self.settings.pitch_cents as f64
            + cents as f64;
        self.engine.slide_to(to, samples);
    }

    /// FL's slide notes move Final.Vol (prop 0) / Final.Pan (prop 2) of the sounding notes.
    pub fn voice_property(&mut self, key: i32, prop: i32, value: f32) {
        if !value.is_finite() || (prop != 0 && prop != 2) {
            return;
        }
        self.take();
        if prop == 0 {
            let vel = (value as f64).clamp(0.0, 1.0);
            let vol = if self.engine.p.p[37] > 0 {
                ((11.0f64).powf(1.28 * vel) - 1.0) / 10.0
            } else {
                1.0
            };
            self.engine.set_note_levels(key, vol, f64::NAN);
        } else {
            self.engine.set_note_levels(key, -1.0, (value as f64).clamp(-1.0, 1.0));
        }
    }

    pub fn note_on(&mut self, key: i32, velocity: f32) {
        self.take();
        if self.dirty {
            self.rebuild();
        }
        let vel = (velocity as f64).clamp(0.0, 1.0);
        // VEL → volume (p37): Final.Vol = chan.Vol·Init.Vol when on, chan.Vol when off
        let vol_factor = if self.engine.p.p[37] > 0 {
            ((11.0f64).powf(1.28 * vel) - 1.0) / 10.0
        } else {
            1.0
        };
        if self.note_modulation {
            self.engine.next_fcut = self.next_mod_x.clamp(0.0, 1.0) as f64 * 2.0 - 1.0;
            self.engine.next_fres = self.next_mod_y.clamp(0.0, 1.0) as f64 * 2.0 - 1.0;
        }
        self.next_mod_x = 0.5;
        self.next_mod_y = 0.5;
        let index = self.engine.note_on(
            key,
            vel,
            vol_factor,
            self.channel_vol,
            self.next_pan as f64,
            self.channel_pan,
            self.settings.pitch_cents as f64 + self.next_cents as f64,
        );
        self.engine.anchor_note(index, self.live.reference(self.settings.pitch_cents));
        self.engine.set_lynx_note(index, self.identity.starting_note_id());
        self.engine.next_fcut = 0.0;
        self.engine.next_fres = 0.0;
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    pub fn note_off(&mut self, key: i32) {
        self.take();
        // the note's own: a note off ends only the note that took the key
        if let Some(i) = self.engine.find_held(key, self.identity.ending_note_id()) {
            self.engine.note_off(i);
        }
    }

    pub fn all_notes_off(&mut self) {
        self.engine.all_notes_off();
    }

    /// A new channel builds its rack here (UI thread), not at its first note.
    pub fn settle_new(&mut self) {
        self.take();
    }

    pub fn idle(&self) -> bool {
        self.engine.idle() && self.engine.rack_quiet()
    }

    pub fn set_song_position(&mut self, ticks: f64) {
        let ticks_per_sample = PPQ * self.settings.bpm / (60.0 * self.rate);
        let expected = self.song_ticks + self.since_ticks as f64 * ticks_per_sample;
        if self.song_ticks >= 0.0 && ticks != self.song_ticks && (ticks - expected).abs() > 1.0 {
            let n_pos = (ticks / ticks_per_sample).floor();
            self.engine.jump_song_phases(n_pos);
        }
        self.song_ticks = ticks;
        self.since_ticks = 0;
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        self.take();
        if self.dirty {
            self.rebuild();
        }
        let vol = (((gl as f64) * (gl as f64) + (gr as f64) * (gr as f64)) * 0.5).sqrt();
        self.channel_vol = vol;
        self.channel_pan = if vol > 0.0 {
            (gr as f64).atan2(gl as f64) * (4.0 / std::f64::consts::PI) - 1.0
        } else {
            0.0
        };
        self.since_ticks += n as i64;
        if n == 0 {
            return;
        }
        if self.engine.idle() && self.engine.rack_quiet() {
            // nothing sounds: only the plugin-wide phases and counters run (the rack's included)
            let mut done = 0;
            while done < n {
                let m = Engine::MAX_HOST_BLOCK.min(n - done);
                self.engine.advance_idle(m);
                done += m;
            }
            self.engine.sync_tremolo();
            return;
        }
        let mut done = 0;
        while done < n {
            let m = Engine::MAX_HOST_BLOCK.min(n - done);
            self.engine.render(
                &mut left[done..done + m],
                &mut right[done..done + m],
                m,
                self.channel_vol,
                self.channel_pan,
            );
            done += m;
        }
    }

    /// Automation of a parameter: the clip's 0…1 over the editor control's range; the
    /// patch is rebuilt once per block, the voices keep playing.
    pub fn set_parameter(&mut self, index: i32, value: f32) {
        self.take();
        let Some(p) = find_engine_param(HARMLESS_ENGINE_PARAMS, index) else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        let raw = p.raw(value).round();
        let at = index as usize;
        if at < self.settings.raw.len() && self.settings.raw[at] != raw {
            self.settings.raw[at] = raw;
            self.dirty = true;
        }
    }

    // -----------------------------------------------------------------------------------------------------------

    fn take(&mut self) {
        if let Some(incoming) = self.mailbox.read() {
            let changed = incoming.raw != self.settings.raw
                || incoming.bpm != self.settings.bpm
                || !same_preset(&incoming.comp, &self.settings.comp);
            self.settings = incoming;
            if changed || self.dirty {
                self.rebuild();
            }
        }
    }

    /// The rack's effects are rebuilt (their tails cut) only when one of their own
    /// settings changed.
    fn rebuild(&mut self) {
        self.dirty = false;
        let quality = self.settings.raw[HARMLESS_COMBO_INDEX + 6].round() as i32;
        self.engine.p.build(&self.settings.raw, self.rate, quality, self.settings.bpm);
        let now = rack_inputs_of(&self.settings.raw, self.settings.bpm);
        if rack_needs_rebuild(
            self.rack_built,
            &now,
            &self.rack_inputs,
            &self.settings.comp,
            &self.rack_comp,
            self.rate,
            self.rack_rate,
        ) {
            self.engine.prepare_rack(self.settings.bpm, self.settings.comp.clone());
            self.rack_inputs = now;
            self.rack_comp = self.settings.comp.clone();
            self.rack_rate = self.rate;
            self.rack_built = true;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmless::harmless_default_model_params;

    fn instrument() -> HarmlessInstrument {
        let mut inst = HarmlessInstrument::new();
        inst.prepare(44100.0);
        inst
    }

    #[test]
    fn default_settings_are_fls_untouched_patch() {
        let s = default_settings();
        assert_eq!(s.raw, harmless_default_model_params());
        assert_eq!(s.raw.len(), HARMLESS_PARAM_COUNT);
        assert_eq!(s.bpm, 120.0);
        assert_eq!(s.pitch_cents, 0.0);
        assert!(s.comp.is_none());
        assert_eq!(s.raw[27], 1000.0);
        assert_eq!(s.raw[54], 8192.0);
        assert_eq!(s.raw[65], 1.0);
    }

    #[test]
    fn mailbox_keeps_only_the_newest_value() {
        let m: Mailbox<i32> = Mailbox::default();
        assert_eq!(m.read(), None);
        m.write(1);
        m.write(2); // the unread 1 is overwritten, as in the C++
        assert_eq!(m.read(), Some(2));
        assert_eq!(m.read(), None); // fresh is cleared by the first read
        m.write(3);
        assert_eq!(m.read(), Some(3));
    }

    #[test]
    fn live_param_queue_is_fifo_with_one_slot_free() {
        let mut q = LiveParamQueue::default();
        assert_eq!(q.space(), LiveParamQueue::CAPACITY - 1);
        assert!(q.push(5, 0.5));
        assert!(q.push(7, -1.5));
        assert_eq!(q.space(), LiveParamQueue::CAPACITY - 3);
        let mut got = Vec::new();
        q.drain(|i, v| got.push((i, v)));
        assert_eq!(got, vec![(5, 0.5), (7, -1.5)]);
        assert_eq!(q.space(), LiveParamQueue::CAPACITY - 1);
        for i in 0..(LiveParamQueue::CAPACITY as i32 - 1) {
            assert!(q.push(i, i as f32));
        }
        assert!(!q.push(1, 2.0)); // full: the caller rebuilds instead
        q.clear();
        assert_eq!(q.space(), LiveParamQueue::CAPACITY - 1);
        let mut n = 0;
        q.drain(|_, _| n += 1);
        assert_eq!(n, 0);
    }

    #[test]
    fn engine_parameter_table_is_sorted_and_maps_to_fl_ranges() {
        assert_eq!(HARMLESS_ENGINE_PARAMS.len(), 107);
        for w in HARMLESS_ENGINE_PARAMS.windows(2) {
            assert!(w[0].index < w[1].index);
        }
        let p = find_engine_param(HARMLESS_ENGINE_PARAMS, 54).unwrap();
        assert_eq!((p.low, p.high), (0.0, 8192.0));
        assert_eq!(p.raw(0.0), 0.0);
        assert_eq!(p.raw(1.0), 8192.0);
        assert_eq!(p.raw(0.5), 4096.0);
        assert_eq!(find_engine_param(HARMLESS_ENGINE_PARAMS, 65).unwrap().raw(0.5), 5.0);
        assert_eq!(find_engine_param(HARMLESS_ENGINE_PARAMS, 0).unwrap().raw(1.0), 1000.0);
        assert_eq!(find_engine_param(HARMLESS_ENGINE_PARAMS, 89).unwrap().raw(1.0), 8000.0);
        assert_eq!(find_engine_param(HARMLESS_ENGINE_PARAMS, 100).unwrap().raw(1.0), 16.0);
        assert_eq!(find_engine_param(HARMLESS_ENGINE_PARAMS, 104).unwrap().raw(1.0), 11.0);
        assert!(find_engine_param(HARMLESS_ENGINE_PARAMS, 107).is_none());
        assert!(find_engine_param(HARMLESS_ENGINE_PARAMS, 500).is_none());
    }

    #[test]
    fn configure_queues_settings_until_the_audio_thread_takes_them() {
        let mut inst = instrument();
        let mut raw = harmless_default_model_params();
        raw[54] = 1234.0;
        raw[90] = 3.0;
        inst.configure(&raw, 140.0, 1.0, 6);
        assert!(inst.note_modulation);
        // nothing applied yet: configure only writes the mailbox
        assert_eq!(inst.settings.bpm, 120.0);
        assert_eq!(inst.engine.p.p[54], 8192);
        inst.settle_new();
        assert_eq!(inst.settings.bpm, 140.0);
        assert_eq!(inst.settings.pitch_cents, 100.0);
        assert_eq!(inst.engine.p.p[54], 1234);
        assert_eq!(inst.engine.p.p[90], 3);
        // a second take with nothing in the mailbox changes nothing
        inst.settle_new();
        assert_eq!(inst.engine.p.p[54], 1234);
    }

    #[test]
    fn configure_sanitises_the_state_and_falls_back_to_120_bpm() {
        let mut inst = instrument();
        let mut raw = harmless_default_model_params();
        raw[0] = f32::NAN;
        raw[1] = f32::INFINITY;
        inst.configure(&raw, 0.0, 0.0, 5);
        inst.settle_new();
        assert_eq!(inst.settings.raw[0], 0.0);
        assert_eq!(inst.settings.raw[1], 0.0);
        assert_eq!(inst.settings.bpm, 120.0);
        assert!(!inst.note_modulation); // revision 5: no note Mod X/Y
    }

    #[test]
    fn rack_rebuild_only_on_its_own_inputs() {
        let mut raw = vec![0.0f32; HARMLESS_PARAM_COUNT];
        raw[90] = 3.0;
        raw[91] = 400.0;
        raw[95] = 48.0;
        raw[97] = 700.0;
        raw[HARMLESS_COMBO_INDEX + 3] = 2.0;
        let a = rack_inputs_of(&raw, 120.0);
        assert_eq!(&a[..9], &[3.0f32, 400.0, 0.0, 0.0, 0.0, 48.0, 0.0, 700.0, 0.0][..]);
        assert_eq!(a[9], 2.0);
        assert_eq!(a[10], 120.0);
        assert!(rack_needs_rebuild(false, &a, &[0.0; 11], &None, &None, 44100.0, 0.0));
        assert!(!rack_needs_rebuild(true, &a, &a, &None, &None, 44100.0, 44100.0));
        // a parameter the rack does not read leaves its inputs identical
        raw[54] = 4321.0;
        assert_eq!(rack_inputs_of(&raw, 120.0), a);
        // an effect knob, the compressor type, the tempo or the rate do rebuild
        raw[90] = 4.0;
        assert!(rack_needs_rebuild(true, &rack_inputs_of(&raw, 120.0), &a, &None, &None, 44100.0, 44100.0));
        assert!(rack_needs_rebuild(true, &a, &a, &None, &None, 44100.0, 48000.0));
        let p1 = Arc::new(MaximusPreset::default());
        assert!(!rack_needs_rebuild(true, &a, &a, &Some(p1.clone()), &Some(p1.clone()), 44100.0, 44100.0));
        let p2 = Arc::new(MaximusPreset::default());
        assert!(rack_needs_rebuild(true, &a, &a, &Some(p1), &Some(p2), 44100.0, 44100.0));
    }

    #[test]
    fn automation_marks_dirty_and_the_next_block_rebuilds_the_patch() {
        let mut inst = instrument();
        inst.set_parameter(54, 0.25);
        assert!(inst.dirty);
        assert_eq!(inst.settings.raw[54], 2048.0);
        inst.render(&mut [], &mut [], 0, 1.0, 1.0);
        assert!(!inst.dirty);
        assert_eq!(inst.engine.p.p[54], 2048);
        // an unknown index or a non-finite value changes nothing
        inst.set_parameter(500, 1.0);
        assert!(!inst.dirty);
        inst.set_parameter(54, f32::NAN);
        assert!(!inst.dirty);
    }

    #[test]
    fn render_recovers_fl_channel_volume_and_pan() {
        let mut inst = instrument();
        inst.render(&mut [], &mut [], 0, 1.0, 0.0);
        assert!((inst.channel_vol - 0.5f64.sqrt()).abs() < 1e-12);
        assert!((inst.channel_pan + 1.0).abs() < 1e-12);
        inst.render(&mut [], &mut [], 0, 0.5, 0.5);
        assert!((inst.channel_vol - 0.5).abs() < 1e-12);
        assert!(inst.channel_pan.abs() < 1e-12);
        inst.render(&mut [], &mut [], 0, 0.0, 0.0);
        assert_eq!(inst.channel_vol, 0.0);
        assert_eq!(inst.channel_pan, 0.0);
    }

    #[test]
    fn note_off_ends_only_the_note_that_owns_the_key() {
        let mut inst = instrument();
        assert!(inst.idle());
        inst.identity.set_next_note_id(7);
        inst.note_on(60, 1.0);
        assert!(!inst.idle());
        assert!(inst.engine.find_held(60, 7).is_some());
        assert!(inst.engine.find_held(60, 8).is_none());
        inst.identity.set_next_note_off_id(8);
        inst.note_off(60); // another note's end: the key keeps sounding
        assert!(inst.engine.find_held(60, 0).is_some());
        inst.identity.set_next_note_off_id(7);
        inst.note_off(60);
        assert!(inst.engine.find_held(60, 0).is_none());
    }

    #[test]
    fn song_position_jumps_the_global_phases_only_on_a_discontinuity() {
        let mut inst = instrument();
        {
            let (lfo, ph) = inst.engine.globals_mut();
            *lfo = 0.25;
            *ph = 1.5;
        }
        inst.set_song_position(960.0); // first position: no jump
        {
            let (lfo, ph) = inst.engine.globals_mut();
            assert_eq!((*lfo, *ph), (0.25, 1.5));
        }
        let tps = PPQ * 120.0 / (60.0 * 44100.0);
        inst.set_song_position(960.0 + 10.0 * tps); // continuous playback: no jump
        {
            let (lfo, ph) = inst.engine.globals_mut();
            assert_eq!((*lfo, *ph), (0.25, 1.5));
        }
        inst.set_song_position(0.0); // a jump back to the start: both phases zero
        let (lfo, ph) = inst.engine.globals_mut();
        assert_eq!((*lfo, *ph), (0.0, 0.0));
    }

    #[test]
    fn idle_render_runs_the_plugin_clock() {
        let mut inst = instrument();
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        inst.render(&mut l, &mut r, 64, 1.0, 1.0);
        assert!(l.iter().all(|&x| x == 0.0) && r.iter().all(|&x| x == 0.0));
        assert_eq!(inst.since_ticks, 64);
    }
}
