//! The VFX processors of `core/Vfx.cpp`: Key Mapper, Color Mapper, Level Scaler, Keyboard Splitter and Envelope,
//! plus the voice table they share and FL's factory-style presets. The settings themselves (FL's state bytes) live in
//! `vfx.rs`; the Sequencer is `vfx_sequencer.rs`.

use crate::vfx::{
    default_color_mapper, default_envelope, default_key_mapper, default_keyboard_splitter, default_level_scaler,
    level_scale, parse_color_mapper, parse_envelope, parse_key_mapper, parse_keyboard_splitter, parse_level_scaler,
    splitter_gain, ColorMapperSettings, EnvelopeSettings, Event, EventList, EventType, KeyMapperSettings,
    KeyboardSplitterSettings, Kind, LevelScalerSettings, MapCurve, Monitor, MonitorItem, Processor, Prop,
    Transport, Voice,
};
use lynx_instruments::controller::{
    controller_lfo_rate, controller_lfo_start_phase, controller_lfo_wave, controller_value_basic,
    controller_voice_finished, controller_with_knobs, ControllerArticulator,
};

// ---------------------------------------------------------------------------------------------------------------
// Settings handoff (VfxDetail.h's Handoff): the UI publishes, the audio thread swaps in at the next block.

struct Handoff<T> {
    active: Box<T>,
    pending: Option<Box<T>>,
}

impl<T> Handoff<T> {
    fn new(value: T) -> Self {
        Self { active: Box::new(value), pending: None }
    }

    fn from_boxed(value: Box<T>) -> Self {
        Self { active: value, pending: None }
    }

    fn publish(&mut self, value: T) {
        self.pending = Some(Box::new(value));
    }

    fn publish_boxed(&mut self, value: Box<T>) {
        self.pending = Some(value);
    }

    fn take(&mut self) -> bool {
        match self.pending.take() {
            Some(value) => {
                self.active = value;
                true
            }
            None => false,
        }
    }

    fn get(&self) -> &T {
        &self.active
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The voices each processor sent out for each input voice (Vfx.cpp VoiceTable)

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    input: i32, // input id
    id: i32,     // output voice id
    output: i32,
    voice: Voice,
    slide: f32, // Key Mapper's pitch slide: cents still to go (0 = none)
}

struct VoiceTable {
    entries: Vec<Entry>,
    next_id: i32,
}

impl VoiceTable {
    fn new() -> Self {
        Self { entries: Vec::with_capacity(512), next_id: 1 }
    }

    fn count(&self) -> usize {
        self.entries.len()
    }

    fn add(&mut self, input: i32, output: i32, voice: Voice) -> Option<i32> {
        if self.entries.len() >= 512 {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        if self.next_id > 1 << 30 {
            self.next_id = 1;
        }
        self.entries.push(Entry { input, id, output, voice, slide: 0.0 });
        Some(id)
    }

    /// sends the "off" of every voice of `input` (all with input < 0)
    fn release(&mut self, input: i32, offset: i32, release_velocity: f32, out: &mut EventList) {
        let mut kept = Vec::with_capacity(self.entries.len());
        for e in self.entries.drain(..) {
            if input >= 0 && e.input != input {
                kept.push(e);
                continue;
            }
            let mut off = Event::default();
            off.typ = EventType::Off;
            off.offset = offset;
            off.output = e.output;
            off.id = e.id;
            off.voice = e.voice;
            off.voice.release = release_velocity;
            out.add(off);
        }
        self.entries = kept;
    }
}

fn on_event(offset: i32, output: i32, id: i32, v: &Voice) -> Event {
    Event { typ: EventType::On, offset, output, id, voice: *v, ..Event::default() }
}

fn prop_event(offset: i32, id: i32, voice: &Voice, prop: Prop, value: f32) -> Event {
    Event { typ: EventType::Prop, offset, id, voice: *voice, prop, value, ..Event::default() }
}

fn off_event(offset: i32, id: i32, voice: &Voice, release: f32) -> Event {
    let mut voice = *voice;
    voice.release = release;
    Event { typ: EventType::Off, offset, id, voice, ..Event::default() }
}

fn xorshift(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Key Mapper

pub struct KeyMapper {
    settings: Handoff<KeyMapperSettings>,
    voices: VoiceTable,
    cycle: [i32; 12],
    seed: u32,
    monitor: Monitor,
}

impl KeyMapper {
    pub fn new(s: KeyMapperSettings) -> Self {
        Self { settings: Handoff::new(s), voices: VoiceTable::new(), cycle: [0; 12], seed: 0x9e3779b9, monitor: Monitor::default() }
    }

    fn current(&mut self) -> KeyMapperSettings {
        self.settings.take();
        self.settings.get().clone()
    }

    fn mapped(
        &mut self,
        e: &Event,
        s: &KeyMapperSettings,
        octave_start: i32,
        value: i32,
        gain: f32,
        out: &mut EventList,
    ) {
        let mut v = e.voice;
        v.key = octave_start + value + s.offset;
        if !(0..=127).contains(&v.key) {
            return;
        }
        v.velocity *= gain;
        // with a pitch slide the new note starts at the played pitch and glides to its own
        let slide = if s.slide > 0 { (e.voice.key - v.key) as f32 * 100.0 } else { 0.0 };
        self.send(e, v, slide, out);
    }

    fn send(&mut self, input: &Event, mut v: Voice, slide: f32, out: &mut EventList) {
        let cents = v.cents;
        v.cents += slide;
        if let Some(id) = self.voices.add(input.id, 0, v) {
            out.add(on_event(input.offset, 0, id, &v));
            let entry = self.voices.entries.last_mut().unwrap();
            entry.slide = slide;
            entry.voice.cents = cents;
        }
    }

    // one block of a voice's slide: `keep` of the way left stays (a prop event with its pitch)
    fn slide_step(e: &mut Entry, keep: f32, out: &mut EventList) {
        if e.slide == 0.0 {
            return;
        }
        e.slide *= keep;
        if e.slide.abs() < 0.5 {
            e.slide = 0.0;
        }
        out.add(prop_event(0, e.id, &e.voice, Prop::Pitch, e.voice.cents + e.slide));
    }
}

impl Processor for KeyMapper {
    fn kind(&self) -> Kind {
        Kind::KeyMapper
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        match parse_key_mapper(fl) {
            Some(s) => {
                self.settings.publish(s);
                true
            }
            None => false,
        }
    }

    fn busy(&self) -> bool {
        self.voices.count() > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        self.voices.release(-1, 0, 0.5, out);
        self.cycle = [0; 12]; // (FL: a flush starts the cycles again)
    }

    fn process(&mut self, input: &[Event], n: usize, transport: &Transport, out: &mut EventList) {
        let s = self.current();
        // the slides under way move on (FL: the voice's pitch covers 99 % of the way in `slide` / 192 beats)
        let keep = if s.slide > 0 {
            let beats = n as f64 * transport.bpm / (60.0 * transport.sample_rate.max(1.0));
            (0.01f64).powf(beats * 192.0 / s.slide as f64) as f32
        } else {
            0.0
        };
        for i in 0..self.voices.count() {
            Self::slide_step(&mut self.voices.entries[i], keep, out);
        }

        for e in input {
            match e.typ {
                EventType::Off => {
                    self.voices.release(e.id, e.offset, e.voice.release, out);
                    continue;
                }
                EventType::On => {}
                _ => continue,
            }
            if !s.enabled {
                let v = e.voice;
                self.send(e, v, 0.0, out);
                continue;
            }
            // FL: the row of the input's pitch class counted from the base key; its values are semitones from the
            // start of that octave (on the base key); the offset transposes what comes out
            let k = 0.max(e.voice.key - s.base_key + 12);
            let row_index = (k % 12) as usize;
            let octave_start = e.voice.key - row_index as i32;
            let row = &s.rows[row_index];
            let size = row.len() as i32;
            if size == 0 {
                continue; // (the note is muted)
            }
            match s.multimode {
                1 => {
                    // all, gain-compensated (1 / sqrt n)
                    let gain = 1.0 / (size as f32).sqrt();
                    for &value in row {
                        self.mapped(e, &s, octave_start, value, gain, out);
                    }
                }
                2 => {
                    // one of them at random
                    let at = (xorshift(&mut self.seed) % size as u32) as usize;
                    let value = row[at];
                    self.mapped(e, &s, octave_start, value, 1.0, out);
                }
                3 => {
                    // the next one in the row's order (the first first)
                    let at = ((self.cycle[row_index] % size) + size) % size;
                    self.cycle[row_index] = at + 1;
                    let value = row[at as usize];
                    self.mapped(e, &s, octave_start, value, 1.0, out);
                }
                4 => {
                    // backwards (the last first)
                    let c = (((self.cycle[row_index] + size - 1) % size) + size) % size;
                    self.cycle[row_index] = c;
                    let value = row[c as usize];
                    self.mapped(e, &s, octave_start, value, 1.0, out);
                }
                _ => {
                    for &value in row {
                        self.mapped(e, &s, octave_start, value, 1.0, out);
                    }
                }
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Color Mapper

pub struct ColorMapper {
    settings: Handoff<ColorMapperSettings>,
    voices: VoiceTable,
    monitor: Monitor,
}

impl ColorMapper {
    pub fn new(s: ColorMapperSettings) -> Self {
        Self { settings: Handoff::new(s), voices: VoiceTable::new(), monitor: Monitor::default() }
    }
}

impl Processor for ColorMapper {
    fn kind(&self) -> Kind {
        Kind::ColorMapper
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        match parse_color_mapper(fl) {
            Some(s) => {
                self.settings.publish(s);
                true
            }
            None => false,
        }
    }

    fn busy(&self) -> bool {
        self.voices.count() > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        self.voices.release(-1, 0, 0.5, out);
    }

    fn process(&mut self, input: &[Event], _n: usize, _transport: &Transport, out: &mut EventList) {
        self.settings.take();
        let s = self.settings.get().clone();
        for e in input {
            match e.typ {
                EventType::Off => {
                    self.voices.release(e.id, e.offset, e.voice.release, out);
                    continue;
                }
                EventType::On => {}
                _ => continue,
            }
            let c = (e.voice.colour & 15) as usize;
            let mut v = e.voice;
            v.colour = s.colour[c];
            let port = s.port[c];
            if let Some(id) = self.voices.add(e.id, port, v) {
                out.add(on_event(e.offset, port, id, &v));
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Level Scaler

pub struct LevelScaler {
    settings: Handoff<LevelScalerSettings>,
    live: LevelScalerSettings, // (the audio thread's copy: automation moves it)
    voices: Vec<ScalerVoice>,
    count: usize,
    next_id: i32,
    dirty: bool,
    seed: u32,
    monitor: Monitor,
}

#[derive(Clone, Copy)]
struct ScalerVoice {
    input: i32,
    id: i32,
    source: Voice,
    sent: Voice,
    random: [f64; 6],
}

impl LevelScaler {
    pub fn new(s: LevelScalerSettings) -> Self {
        Self {
            settings: Handoff::new(s.clone()),
            live: s,
            voices: vec![ScalerVoice { input: -1, id: 0, source: Voice::default(), sent: Voice::default(), random: [0.0; 6] }; 256],
            count: 0,
            next_id: 1,
            dirty: false,
            seed: 0x2545f491,
            monitor: Monitor::default(),
        }
    }

    fn random(&mut self) -> f64 {
        (xorshift(&mut self.seed) >> 8) as f64 / 16777216.0
    }

    // the voice through the curves (FL's order: pan, Mod X, Mod Y, fine pitch, velocity)
    fn scaled(live: &LevelScalerSettings, v: &ScalerVoice, shown: bool, monitor: &mut Monitor) -> Voice {
        let mut out = v.source;
        let mut through = |tab: i32, x: f64, lo: f64, hi: f64| {
            let y = level_scale(live, tab, x, lo, hi, v.random[tab as usize]);
            if shown {
                Self::show(monitor, tab, (x - lo) / (hi - lo), (y - lo) / (hi - lo));
            }
            y
        };
        out.pan = through(LevelScalerSettings::PAN, v.source.pan as f64, -1.0, 1.0) as f32;
        out.mod_x = (through(LevelScalerSettings::MOD_X, v.source.mod_x as f64 * 2.0 - 1.0, -1.0, 1.0) * 0.5 + 0.5) as f32;
        out.mod_y = (through(LevelScalerSettings::MOD_Y, v.source.mod_y as f64 * 2.0 - 1.0, -1.0, 1.0) * 0.5 + 0.5) as f32;
        out.cents = (through(LevelScalerSettings::FINE_PITCH, v.source.cents as f64 / 1200.0, -1.0, 1.0) * 1200.0) as f32;
        out.velocity = through(LevelScalerSettings::VELOCITY, v.source.velocity as f64, 0.0, 1.0) as f32;
        out
    }

    fn update(live: &LevelScalerSettings, v: &mut ScalerVoice, offset: i32, out: &mut EventList, monitor: &mut Monitor) {
        let now = Self::scaled(live, v, false, monitor);
        let sent = v.sent;
        let id = v.id;
        let mut send = |prop: Prop, before: f32, after: f32| {
            if (after - before).abs() < 1e-5 {
                return;
            }
            out.add(prop_event(offset, id, &sent, prop, after));
        };
        send(Prop::Velocity, sent.velocity, now.velocity);
        send(Prop::Pitch, sent.cents, now.cents);
        send(Prop::Pan, sent.pan, now.pan);
        send(Prop::ModX, sent.mod_x, now.mod_x);
        send(Prop::ModY, sent.mod_y, now.mod_y);
        v.sent = now;
    }

    // the editor's "event persistence" display: what came in and what went out (0..1 on the tab's range)
    fn show(monitor: &mut Monitor, tab: i32, x: f64, y: f64) {
        if monitor.watching {
            monitor.push(MonitorItem { kind: tab as u8, input: x as f32, output: y as f32 });
        }
    }

    fn off_event(v: &ScalerVoice, offset: i32, release: f32) -> Event {
        off_event(offset, v.id, &v.sent, release)
    }

    fn parameter_range(field: i32) -> (i32, i32) {
        match field {
            0 => (0, 8192),
            1 => (-16384, 16384),
            2 => (-8192, 8192),
            3 => (-8192, 8192),
            4 => (0, 16384),
            _ => (0, 2),
        }
    }
}

impl Processor for LevelScaler {
    fn kind(&self) -> Kind {
        Kind::LevelScaler
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        match parse_level_scaler(fl) {
            Some(s) => {
                self.settings.publish(s);
                true
            }
            None => false,
        }
    }

    fn busy(&self) -> bool {
        self.count > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        for i in 0..self.count {
            let release = self.voices[i].sent.release;
            let e = Self::off_event(&self.voices[i], 0, release);
            out.add(e);
        }
        self.count = 0;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if !(0..36).contains(&index) || !value.is_finite() {
            return;
        }
        // FL's FromMIDI: min + round (v · (max − min))
        let f = index % 6;
        let (lo, hi) = Self::parameter_range(f);
        let v = lo + (value.clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round() as i32;
        if self.live.p[index as usize] != v {
            self.live.p[index as usize] = v;
            self.dirty = true;
        }
    }

    fn process(&mut self, input: &[Event], _n: usize, _transport: &Transport, out: &mut EventList) {
        if self.settings.take() {
            self.live = self.settings.get().clone();
            self.dirty = true;
        }
        if self.dirty {
            // (the curves moved: the held voices follow)
            self.dirty = false;
            for i in 0..self.count {
                let v = &mut self.voices[i];
                Self::update(&self.live, v, 0, out, &mut self.monitor);
            }
        }
        for e in input {
            match e.typ {
                EventType::On => {
                    if self.count >= self.voices.len() {
                        continue;
                    }
                    let randoms: [f64; 6] = std::array::from_fn(|_| self.random());
                    let v = &mut self.voices[self.count];
                    v.input = e.id;
                    v.id = self.next_id;
                    self.next_id += 1;
                    if self.next_id > 1 << 30 {
                        self.next_id = 1;
                    }
                    v.source = e.voice;
                    v.random = randoms;
                    v.sent = Self::scaled(&self.live, v, true, &mut self.monitor);
                    out.add(on_event(e.offset, 0, v.id, &v.sent));
                    self.count += 1;
                }
                EventType::Off => {
                    let mut k = 0;
                    while k < self.count {
                        if self.voices[k].input != e.id {
                            k += 1;
                            continue;
                        }
                        let x = e.voice.release as f64;
                        let rnd = self.random();
                        let r = level_scale(&self.live, LevelScalerSettings::RELEASE, x, 0.0, 1.0, rnd) as f32;
                        Self::show(&mut self.monitor, LevelScalerSettings::RELEASE, x, r as f64);
                        out.add(Self::off_event(&self.voices[k], e.offset, r));
                        self.voices[k] = self.voices[self.count - 1];
                        self.count -= 1;
                    }
                }
                EventType::Prop => {
                    // (a VFX before it moves the voice: the curves follow)
                    for k in 0..self.count {
                        if self.voices[k].input != e.id {
                            continue;
                        }
                        match e.prop {
                            Prop::Velocity => self.voices[k].source.velocity = e.value,
                            Prop::Pitch => self.voices[k].source.cents = e.value,
                            Prop::Pan => self.voices[k].source.pan = e.value,
                            Prop::ModX => self.voices[k].source.mod_x = e.value,
                            Prop::ModY => self.voices[k].source.mod_y = e.value,
                        }
                        let v = &mut self.voices[k];
                        Self::update(&self.live, v, e.offset, out, &mut self.monitor);
                    }
                }
                EventType::Program => {}
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Keyboard Splitter

pub struct KeyboardSplitter {
    settings: Handoff<KeyboardSplitterSettings>,
    voices: VoiceTable,
    seed: u32,
    monitor: Monitor,
}

impl KeyboardSplitter {
    pub fn new(s: KeyboardSplitterSettings) -> Self {
        Self { settings: Handoff::new(s), voices: VoiceTable::new(), seed: 0x12bd6aa, monitor: Monitor::default() }
    }

    fn random(&mut self) -> f64 {
        (xorshift(&mut self.seed) >> 8) as f64 / 16777216.0
    }

    fn velocity_to_volume(v: f64) -> f64 {
        (11.0f64.powf(1.28 * v) - 1.0) / 10.0
    }

    fn volume_to_velocity(vol: f64) -> f64 {
        ((10.0 * vol + 1.0).ln() / 11.0f64.ln() / 1.28).clamp(0.0, 1.0)
    }
}

impl Processor for KeyboardSplitter {
    fn kind(&self) -> Kind {
        Kind::KeyboardSplitter
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        match parse_keyboard_splitter(fl) {
            Some(s) => {
                self.settings.publish(s);
                true
            }
            None => false,
        }
    }

    fn busy(&self) -> bool {
        self.voices.count() > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        self.voices.release(-1, 0, 0.5, out);
    }

    fn process(&mut self, input: &[Event], _n: usize, _transport: &Transport, out: &mut EventList) {
        self.settings.take();
        let s = self.settings.get().clone();
        for e in input {
            match e.typ {
                EventType::Off => {
                    self.voices.release(e.id, e.offset, e.voice.release, out);
                    continue;
                }
                EventType::On => {}
                _ => continue,
            }
            if self.monitor.mapping {
                // (Manual mapping: the editor takes the note)
                self.monitor.push(MonitorItem { kind: 0, input: e.voice.key as f32, output: e.voice.velocity });
                continue;
            }
            let x = (e.voice.key as f64 + e.voice.cents as f64 / 100.0) / 132.0;
            let velocity = (e.voice.velocity as f64).min(1.0);
            let mut w = [0.0f64; 16];
            let mut any_random = false;
            for z in 0..16 {
                let zone = &s.zones[z];
                if !zone.active() {
                    continue;
                }
                w[z] = splitter_gain(zone.keyboard.at(x));
                any_random = any_random || zone.random;
            }
            if any_random {
                // one weighted pick among the random zones, which then plays at full level
                let mut total = 0.0;
                for z in 0..16 {
                    if s.zones[z].random && s.zones[z].active() {
                        total += w[z];
                    }
                }
                let r = self.random() * total;
                let mut chosen = -1i32;
                let mut acc = 0.0;
                for z in 0..16 {
                    if s.zones[z].random && s.zones[z].active() && w[z] > 0.0 {
                        if acc <= r {
                            chosen = z as i32;
                        }
                        acc += w[z];
                        w[z] = 0.0;
                    }
                }
                // the winner plays at full level; when no random zone has the key, FL's pick stays on zone 1, which
                // then plays (if it is active) whatever its own map says (round 165c)
                w[chosen.max(0) as usize] = if s.zones[0].active() || chosen > 0 { 1.0 } else { 0.0 };
            }
            let volume_in = Self::velocity_to_volume(velocity);
            for z in 0..16 {
                if w[z] <= 0.0 {
                    continue;
                }
                let level = w[z] * splitter_gain(s.zones[z].velocity.at(velocity));
                if level <= 1e-5 {
                    continue;
                }
                let mut v = e.voice;
                v.velocity = Self::volume_to_velocity(if s.zones[z].absolute { level } else { volume_in * level }) as f32;
                v.key = e.voice.key + s.zones[z].transpose;
                if !(0..=127).contains(&v.key) {
                    continue;
                }
                if let Some(id) = self.voices.add(e.id, z as i32, v) {
                    out.add(on_event(e.offset, z as i32, id, &v));
                }
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Envelope

struct RuntimePart {
    env_on: bool,
    lfo_on: bool,
    env_tempo: bool,
    lfo_tempo: bool,
    base: f32,
    env: f32,
    lfo: f32,
    offset: f32,
    envelope: ControllerArticulator,
    amplitude: ControllerArticulator,
    wave: ControllerArticulator, // (levels 0…1 with base 0: their curves' values)
    rate: f64,
    start_phase: f64, // LFO: cycles per unit, phase at the trigger
    env_loop: i32,
    amp_loop: i32, // FL's loop point (start loop; the sustain point ends it)
}

impl Default for RuntimePart {
    fn default() -> Self {
        Self {
            env_on: false,
            lfo_on: false,
            env_tempo: false,
            lfo_tempo: false,
            base: 0.5,
            env: 0.0,
            lfo: 0.0,
            offset: 0.5,
            envelope: ControllerArticulator::default(),
            amplitude: ControllerArticulator::default(),
            wave: ControllerArticulator::default(),
            rate: 1.0,
            start_phase: 0.0,
            env_loop: -1,
            amp_loop: -1,
        }
    }
}

struct RuntimeArticulator {
    colour: i32,
    low: i32,
    high: i32,
    parts: [RuntimePart; 5],
}

impl Default for RuntimeArticulator {
    fn default() -> Self {
        Self { colour: 0, low: 0, high: 132, parts: std::array::from_fn(|_| RuntimePart::default()) }
    }
}

struct EnvelopeRuntime {
    enabled: bool,
    articulators: Vec<RuntimeArticulator>,
}

impl EnvelopeRuntime {
    // (big: on the heap, never on a stack)
    fn from(s: &EnvelopeSettings) -> Box<EnvelopeRuntime> {
        let mut articulators = Vec::with_capacity(16);
        for g in 0..16 {
            let a = &s.articulators[g];
            let mut r = RuntimeArticulator { colour: a.colour, low: a.low, high: a.high, ..RuntimeArticulator::default() };
            for t in 0..5 {
                let p = &a.parts[t];
                let q = &mut r.parts[t];
                q.env_on = p.env_on() && !p.envelope.points.is_empty();
                q.lfo_on = p.lfo_on();
                q.env_tempo = (p.envelope.footer[0] & 1) != 0;
                q.lfo_tempo = (p.lfo_amp.footer[0] & 1) != 0;
                q.base = p.base;
                q.env = p.env;
                q.lfo = p.lfo;
                q.offset = if t as i32 == EnvelopeSettings::VELOCITY { 0.0 } else { 0.5 };
                to_articulator(&p.envelope, &mut q.envelope, Some(&mut q.env_loop));
                q.envelope.adsr = p.adsr;
                q.envelope = controller_with_knobs(&q.envelope);
                for c in [&mut q.envelope, &mut q.amplitude] {
                    c.base = 0.0;
                    c.env_level = 1.0;
                    c.bipolar = false;
                    c.env_on = true;
                }
                to_articulator(&p.lfo_amp, &mut q.amplitude, Some(&mut q.amp_loop));
                q.wave.lfo_speed = p.speed;
                q.wave.lfo_tension = p.tension;
                q.wave.lfo_skew = p.skew;
                q.wave.lfo_pulse_width = p.pulse_width;
                q.wave.lfo_phase = p.phase;
                q.rate = controller_lfo_rate(&q.wave);
                q.start_phase = controller_lfo_start_phase(&q.wave);
            }
            articulators.push(r);
        }
        Box::new(EnvelopeRuntime { enabled: s.enabled, articulators })
    }
}

// An FL curve as the Envelope Controller's: accumulated points, LYNX's tension sign on the segment starting at a
// point, a hold as a step
fn to_articulator(m: &MapCurve, a: &mut ControllerArticulator, mut loop_point: Option<&mut i32>) {
    a.count = 0;
    a.sustain = -1;
    a.decay_point = -1;
    if let Some(lp) = loop_point.as_deref_mut() {
        *lp = -1;
    }
    let sustain = m.footer[4];
    let decay = m.footer[2];
    let loop_index = m.footer[3];
    for (i, p) in m.points.iter().enumerate() {
        if a.count as usize >= a.time.len() {
            break;
        }
        if i > 0 {
            if p.curve == 2 && p.x > m.points[i - 1].x && a.count + 1 < a.time.len() as i32 {
                let c = a.count as usize;
                a.time[c] = p.x as f32;
                a.level[c] = a.level[c - 1];
                a.tension[c] = 0.0;
                a.count += 1;
            } else if p.curve <= 1 {
                let c = (a.count - 1) as usize;
                a.tension[c] = (-p.tension).clamp(-1.0, 1.0);
            }
        }
        if i as i32 == sustain {
            a.sustain = a.count;
        }
        if i as i32 == decay {
            a.decay_point = a.count;
        }
        if i as i32 == loop_index {
            if let Some(lp) = loop_point.as_deref_mut() {
                *lp = a.count;
            }
        }
        let c = a.count as usize;
        a.time[c] = p.x as f32;
        a.level[c] = p.y.clamp(0.0, 1.0) as f32;
        a.tension[c] = 0.0;
        a.count += 1;
    }
}

// FL's envelope loop: while the key is held, the time between the loop point and the sustain point repeats (the
// sustain point ends the loop); the release then goes on from the sustain point as before
fn envelope_loop_time(a: &ControllerArticulator, loop_index: i32, t: f64, since_release: f64) -> f64 {
    if loop_index < 0 || a.sustain <= loop_index || a.sustain >= a.count || since_release >= 0.0 {
        return t;
    }
    let start = a.time[loop_index as usize] as f64;
    let end = a.time[a.sustain as usize] as f64;
    if end - start <= 1e-9 || t < end {
        return t;
    }
    start + (t - start) % (end - start)
}

pub struct Envelope {
    settings: Handoff<EnvelopeRuntime>,
    voices: Vec<EnvelopeVoice>,
    count: usize,
    next_id: i32,
    monitor: Monitor,
}

#[derive(Clone, Copy)]
struct EnvelopeVoice {
    input: i32,
    id: i32,
    source: Voice,
    sent: Voice,
    matched: u16,
    released: bool,
    seconds: f64,
    beats: f64,
    release_seconds: f64,
    release_beats: f64,
}

impl Default for EnvelopeVoice {
    fn default() -> Self {
        Self {
            input: -1,
            id: 0,
            source: Voice::default(),
            sent: Voice::default(),
            matched: 0,
            released: false,
            seconds: 0.0,
            beats: 0.0,
            release_seconds: 0.0,
            release_beats: 0.0,
        }
    }
}

impl Envelope {
    pub fn new(s: &EnvelopeSettings) -> Self {
        Self {
            settings: Handoff::from_boxed(EnvelopeRuntime::from(s)),
            voices: vec![EnvelopeVoice::default(); 256],
            count: 0,
            next_id: 1,
            monitor: Monitor::default(),
        }
    }

    fn off_event(v: &EnvelopeVoice, offset: i32) -> Event {
        off_event(offset, v.id, &v.sent, v.source.release)
    }

    // the voice's levels now (FL's per-voice apply); with `out`, prop events for what changed
    fn apply(rt: &EnvelopeRuntime, v: &mut EnvelopeVoice, offset: i32, mut out: Option<&mut EventList>) {
        let mut now = v.source;
        if rt.enabled && v.matched != 0 {
            let source_volume = (11.0f64.powf(1.28 * v.source.velocity as f64) - 1.0) / 10.0;
            let mut volume = source_volume;
            let mut cents = v.source.cents as f64;
            let mut pan = v.source.pan as f64;
            let mut mod_x = v.source.mod_x as f64 * 2.0 - 1.0;
            let mut mod_y = v.source.mod_y as f64 * 2.0 - 1.0;
            for g in (0..16).rev() {
                // (FL: the last articulator first)
                if v.matched & (1u16 << g) == 0 {
                    continue;
                }
                for t in (0..5).rev() {
                    let p = &rt.articulators[g].parts[t];
                    if !p.env_on && !p.lfo_on {
                        continue;
                    }
                    let env_release =
                        if !v.released { -1.0 } else if p.env_tempo { v.release_beats } else { v.release_seconds };
                    let env_time = envelope_loop_time(
                        &p.envelope,
                        p.env_loop,
                        if p.env_tempo { v.beats } else { v.seconds },
                        env_release,
                    );
                    let e =
                        if p.env_on { controller_value_basic(&p.envelope, env_time, env_release) - p.offset } else { 0.0 };
                    let mut l = 0.0f64;
                    if p.lfo_on {
                        let lfo_time = if p.lfo_tempo { v.beats } else { v.seconds };
                        let lfo_release =
                            if !v.released { -1.0 } else if p.lfo_tempo { v.release_beats } else { v.release_seconds };
                        let amp = controller_value_basic(
                            &p.amplitude,
                            envelope_loop_time(&p.amplitude, p.amp_loop, lfo_time, lfo_release),
                            lfo_release,
                        ) as f64
                            - 0.5;
                        l = amp * controller_lfo_wave(&p.wave, p.start_phase + p.rate * lfo_time) as f64;
                    }
                    if t as i32 == EnvelopeSettings::VELOCITY {
                        let mut m = p.base as f64;
                        if p.env_on {
                            m = if p.env >= 0.0 {
                                p.base as f64 + 2.0 * p.env as f64 * e as f64
                            } else {
                                (1.0 - p.base as f64) + 2.0 * p.env.abs() as f64 * (1.0 - e as f64)
                            };
                        }
                        if p.lfo_on {
                            m *= 2.0 * p.lfo as f64 * l;
                        }
                        volume = (volume * m).clamp(0.0, 4.0);
                        continue;
                    }
                    let mut d = p.base as f64 - 0.5;
                    if p.env_on {
                        d += 2.0 * p.env as f64 * e as f64;
                    }
                    if p.lfo_on {
                        d += 2.0 * p.lfo as f64 * l;
                    }
                    if t as i32 == EnvelopeSettings::PITCH {
                        cents += d * 4800.0;
                    } else if t as i32 == EnvelopeSettings::PAN {
                        pan = (pan + d).clamp(-1.0, 1.0);
                    } else if t as i32 == EnvelopeSettings::MOD_X {
                        mod_x = (mod_x + d).clamp(-2.0, 2.0);
                    } else {
                        mod_y = (mod_y + d).clamp(-2.0, 2.0);
                    }
                }
            }
            if volume != source_volume {
                now.velocity =
                    ((10.0 * volume + 1.0).ln() / 11.0f64.ln() / 1.28).clamp(0.0, 1.0) as f32;
            }
            // (FL: Init.Pitch 0…12000)
            now.cents =
                cents.clamp(-(v.source.key as f64) * 100.0, 12000.0 - v.source.key as f64 * 100.0) as f32;
            now.pan = pan as f32;
            now.mod_x = (mod_x * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
            now.mod_y = (mod_y * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
        }
        if let Some(out) = out.as_deref_mut() {
            let sent = v.sent;
            let id = v.id;
            let mut send = |prop: Prop, before: f32, after: f32| {
                if (after - before).abs() < 1e-4 {
                    return;
                }
                out.add(prop_event(offset, id, &sent, prop, after));
            };
            send(Prop::Velocity, sent.velocity, now.velocity);
            send(Prop::Pitch, sent.cents, now.cents);
            send(Prop::Pan, sent.pan, now.pan);
            send(Prop::ModX, sent.mod_x, now.mod_x);
            send(Prop::ModY, sent.mod_y, now.mod_y);
        }
        now.key = v.source.key;
        v.sent = now;
    }

    fn finished(rt: &EnvelopeRuntime, v: &EnvelopeVoice) -> bool {
        if !rt.enabled || v.matched == 0 {
            return true;
        }
        for g in 0..16 {
            if v.matched & (1u16 << g) == 0 {
                continue;
            }
            for p in &rt.articulators[g].parts {
                if p.env_on
                    && !controller_voice_finished(
                        &p.envelope,
                        if p.env_tempo { v.beats } else { v.seconds },
                        if p.env_tempo { v.release_beats } else { v.release_seconds },
                    )
                {
                    return false;
                }
                if p.lfo_on
                    && !controller_voice_finished(
                        &p.amplitude,
                        if p.lfo_tempo { v.beats } else { v.seconds },
                        if p.lfo_tempo { v.release_beats } else { v.release_seconds },
                    )
                {
                    return false;
                }
            }
        }
        true
    }
}

impl Processor for Envelope {
    fn kind(&self) -> Kind {
        Kind::Envelope
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        match parse_envelope(fl) {
            Some(s) => {
                self.settings.publish_boxed(EnvelopeRuntime::from(&s));
                true
            }
            None => false,
        }
    }

    fn busy(&self) -> bool {
        self.count > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        for i in 0..self.count {
            if !self.voices[i].released {
                out.add(Self::off_event(&self.voices[i], 0));
            }
        }
        self.count = 0;
    }

    fn process(&mut self, input: &[Event], samples: usize, transport: &Transport, out: &mut EventList) {
        self.settings.take();
        let rt = self.settings.get();
        let seconds = samples as f64 / transport.sample_rate.max(1.0);
        let beats = seconds * transport.bpm / 60.0;
        // the voices sounding move on (and send what changed)
        for i in 0..self.count {
            let v = &mut self.voices[i];
            v.seconds += seconds;
            v.beats += beats;
            if v.released {
                v.release_seconds += seconds;
                v.release_beats += beats;
            }
            Self::apply(rt, v, 0, Some(out));
        }
        // the finished ones go (their output was released and their envelopes have ended, or 30 s after the release)
        let mut kept = 0;
        for i in 0..self.count {
            let v = self.voices[i];
            if v.released && (v.release_seconds > 30.0 || Self::finished(rt, &v)) {
                continue;
            }
            self.voices[kept] = v;
            kept += 1;
        }
        self.count = kept;

        for e in input {
            match e.typ {
                EventType::On => {
                    let mut v = EnvelopeVoice { input: e.id, id: self.next_id, source: e.voice, sent: e.voice, ..EnvelopeVoice::default() };
                    self.next_id += 1;
                    if self.next_id > 1 << 30 {
                        self.next_id = 1;
                    }
                    for g in 0..16 {
                        let a = &rt.articulators[g];
                        let key = e.voice.key + 1;
                        if a.colour == e.voice.colour && key >= a.low && key <= a.high {
                            v.matched |= 1u16 << g;
                        }
                    }
                    let mut playing = v;
                    Self::apply(rt, &mut playing, e.offset, None);
                    out.add(on_event(e.offset, 0, playing.id, &playing.sent));
                    if self.count < self.voices.len() {
                        self.voices[self.count] = playing;
                        self.count += 1;
                    }
                }
                EventType::Off => {
                    for k in 0..self.count {
                        let v = &mut self.voices[k];
                        if v.input == e.id && !v.released {
                            v.released = true;
                            v.source.release = e.voice.release;
                            out.add(Self::off_event(v, e.offset));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// A pass-through (a plugin whose behaviour is not in this crate)

pub struct ThroughProcessor {
    kind: Kind,
    voices: VoiceTable,
    monitor: Monitor,
}

impl ThroughProcessor {
    pub fn new(kind: Kind) -> Self {
        Self { kind, voices: VoiceTable::new(), monitor: Monitor::default() }
    }
}

impl Processor for ThroughProcessor {
    fn kind(&self) -> Kind {
        self.kind
    }

    fn configure(&mut self, _fl: &[u8]) -> bool {
        true
    }

    fn busy(&self) -> bool {
        self.voices.count() > 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        self.voices.release(-1, 0, 0.5, out);
    }

    fn process(&mut self, input: &[Event], _n: usize, _transport: &Transport, out: &mut EventList) {
        for e in input {
            match e.typ {
                EventType::On => {
                    if let Some(id) = self.voices.add(e.id, 0, e.voice) {
                        out.add(on_event(e.offset, 0, id, &e.voice));
                    }
                }
                EventType::Off => self.voices.release(e.id, e.offset, e.voice.release, out),
                _ => {}
            }
        }
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The factory (Vfx.cpp makeProcessor)

pub fn make_processor(kind: Kind, fl: &[u8]) -> Box<dyn Processor> {
    match kind {
        Kind::KeyMapper => Box::new(KeyMapper::new(parse_key_mapper(fl).unwrap_or_else(default_key_mapper))),
        Kind::ColorMapper => Box::new(ColorMapper::new(parse_color_mapper(fl).unwrap_or_else(default_color_mapper))),
        Kind::LevelScaler => Box::new(LevelScaler::new(parse_level_scaler(fl).unwrap_or_else(default_level_scaler))),
        Kind::KeyboardSplitter => Box::new(KeyboardSplitter::new(
            parse_keyboard_splitter(fl).unwrap_or_else(default_keyboard_splitter),
        )),
        Kind::Envelope => Box::new(Envelope::new(&parse_envelope(fl).unwrap_or_else(default_envelope))),
        Kind::Sequencer => Box::new(crate::vfx_sequencer::make_sequencer(fl)),
        // The VFX Script runtime (VfxScript.cpp) is outside this crate: the notes pass as they are.
        Kind::Script => Box::new(ThroughProcessor::new(Kind::Script)),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests (from tests/Vfx164Tests.inc and tests/Vfx165cTests.inc)

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::{
        begin_manual_mapping, built_in_presets, default_key_mapper, default_level_scaler, default_state, end_manual_mapping, fl_name,
        kind_of, kind_of_fl_name, make_channel, manual_map_key, output_count, output_name, outputs_shown, parse_key_mapper,
        parse_keyboard_splitter, parse_level_scaler, read_state, state_from_fl_preset, write_color_mapper,
        write_envelope, write_key_mapper, write_keyboard_splitter, write_level_scaler, write_state, ALL_KINDS,
        MapPoint, SplitterMapping, State, Zone,
    };

    fn hex(h: &str) -> Vec<u8> {
        let bytes = h.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i + 1 < bytes.len() {
            let pair = std::str::from_utf8(&bytes[i..i + 2]).unwrap();
            out.push(u8::from_str_radix(pair, 16).unwrap());
            i += 2;
        }
        out
    }

    fn on(key: i32, offset: i32, colour: i32, velocity: f32) -> Event {
        let mut e = Event { typ: EventType::On, offset, ..Event::default() };
        e.voice.key = key;
        e.voice.velocity = velocity;
        e.voice.colour = colour;
        e.id = crate::vfx::input_id(key, colour);
        e
    }

    fn off(key: i32, offset: i32, colour: i32) -> Event {
        let mut e = on(key, offset, colour, 0.0);
        e.typ = EventType::Off;
        e
    }

    fn run(p: &mut dyn Processor, input: Vec<Event>, n: usize) -> Vec<Event> {
        let mut out = EventList::new();
        let t = Transport::default();
        p.process(&input, n, &t, &mut out);
        out.sort_by_offset();
        out.as_slice().to_vec()
    }

    fn near(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    const KEY_MAPPER_DEFAULT: &str = "020000000100000000000000000000000000000000000000010000000000010000000100010000000200010000000300010000000400010000000500010000000600010000000700010000000800010000000900010000000a00010000000b00";
    const KEY_MAPPER_OCTAVE_UP: &str = "0200000001000000000000000000000000000000000000000200000000000c000200000001000d000200000002000e000200000003000f00020000000400100002000000050011000200000006001200020000000700130002000000080014000200000009001500020000000a001600020000000b001700";
    const KEY_MAPPER_MAJOR: &str = "020000000100000000000000000000000000000000000000010000000000010000000000010000000200010000000200010000000400010000000500010000000500010000000700010000000700010000000900010000000900010000000b00";
    const COLOR_MAPPER_DEFAULT: &str = "00000000000000000100000002000000030000000400000005000000060000000700000008000000090000000a0000000b0000000c0000000d0000000e0000000f000000000000000100000002000000030000000400000005000000060000000700000008000000090000000a0000000b0000000c0000000d0000000e0000000f000000";

    #[test]
    fn vfx_names_and_state_round_trip() {
        for k in ALL_KINDS {
            assert_eq!(kind_of_fl_name(fl_name(k)), Some(k));
            let s = State { kind: k, port: 7, fl: vec![1, 2, 3], tag: 0 };
            let back = read_state(&write_state(&s)).unwrap();
            assert_eq!(back.kind, k);
            assert_eq!(back.port, 7);
            assert_eq!(back.fl, s.fl);
        }
        assert_eq!(kind_of_fl_name("vfx key mapper"), Some(Kind::KeyMapper));
        assert_eq!(kind_of_fl_name("Fruity Delay 3"), None);
        assert!(read_state(&[1, 2, 3, 4, 5]).is_none());
    }

    #[test]
    fn vfx_key_mapper_reads_fl_presets_and_writes_them_back() {
        for h in [KEY_MAPPER_DEFAULT, KEY_MAPPER_OCTAVE_UP, KEY_MAPPER_MAJOR] {
            let fl = hex(h);
            let s = parse_key_mapper(&fl).unwrap();
            assert_eq!(write_key_mapper(&s), fl); // (byte for byte)
        }
        let up = parse_key_mapper(&hex(KEY_MAPPER_OCTAVE_UP)).unwrap();
        assert_eq!(up.rows[3], vec![3, 15]);
        assert_eq!(write_key_mapper(&default_key_mapper()), hex(KEY_MAPPER_DEFAULT));
    }

    #[test]
    fn vfx_key_mapper_maps_and_releases_what_it_played() {
        let mut p = make_processor(Kind::KeyMapper, &hex(KEY_MAPPER_OCTAVE_UP));
        let out = run(&mut *p, vec![on(62, 10, 0, 0.8)], 512);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].voice.key, 62);
        assert_eq!(out[1].voice.key, 74);
        assert_eq!(out[0].offset, 10);
        assert!(p.busy());
        // the settings change while the note is held: its "off" still ends exactly what it started
        assert!(p.configure(&hex(KEY_MAPPER_DEFAULT)));
        let out = run(&mut *p, vec![off(62, 3, 0)], 512);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].typ, EventType::Off);
        assert_eq!(out[1].typ, EventType::Off);
        let mut keys = [out[0].voice.key, out[1].voice.key];
        keys.sort();
        assert_eq!(keys, [62, 74]);
        assert!(!p.busy());
        // C major: C# plays C
        let mut major = make_processor(Kind::KeyMapper, &hex(KEY_MAPPER_MAJOR));
        let out = run(&mut *major, vec![on(61, 0, 0, 0.8)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].voice.key, 60);
    }

    #[test]
    fn vfx_color_mapper_sends_each_colour_to_its_voice_port() {
        let s = crate::vfx::parse_color_mapper(&hex(COLOR_MAPPER_DEFAULT)).unwrap();
        assert_eq!(s, crate::vfx::default_color_mapper());
        assert_eq!(write_color_mapper(&crate::vfx::default_color_mapper()), hex(COLOR_MAPPER_DEFAULT));
        let mut changed = crate::vfx::default_color_mapper();
        changed.port[5] = 1;
        changed.colour[5] = 0;
        let mut p = make_processor(Kind::ColorMapper, &write_color_mapper(&changed));
        let out = run(&mut *p, vec![on(60, 0, 2, 0.8), on(64, 0, 5, 0.8)], 512);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].output, 2);
        assert_eq!(out[0].voice.colour, 2);
        assert_eq!(out[1].output, 1);
        assert_eq!(out[1].voice.colour, 0);
    }

    #[test]
    fn vfx_key_mapper_follows_fl_base_key_offset_and_cycles() {
        let mut minor = default_key_mapper();
        // FL's Chords / Minor preset rows
        let rows: [&[i32]; 12] = [
            &[0, 3, 7],
            &[0, 3, 5],
            &[2, 5, 8],
            &[3, 7, 8],
            &[3, 7, 10],
            &[5, 8, 12],
            &[5, 8, 10],
            &[7, 10, 14],
            &[8, 12, 14],
            &[8, 12, 15],
            &[10, 14, 15],
            &[10, 14, 17],
        ];
        for r in 0..12 {
            minor.rows[r] = rows[r].to_vec();
        }
        let keys = |out: &[Event]| {
            let mut k: Vec<i32> = out.iter().filter(|e| e.typ == EventType::On).map(|e| e.voice.key).collect();
            k.sort();
            k
        };
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&minor));
        assert_eq!(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512)), vec![60, 63, 67]);
        assert_eq!(keys(&run(&mut *p, vec![on(63, 0, 0, 0.8)], 512)), vec![63, 67, 68]);
        assert_eq!(keys(&run(&mut *p, vec![on(71, 0, 0, 0.8)], 512)), vec![70, 74, 77]);
        // base key D: 62 plays row 0 from D, 60 is row 10 of the octave starting on 50
        minor.base_key = 2;
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&minor));
        assert_eq!(keys(&run(&mut *p, vec![on(62, 0, 0, 0.8)], 512)), vec![62, 65, 69]);
        assert_eq!(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512)), vec![60, 64, 65]);
        // the offset transposes what comes out (it does not pick another row)
        let mut identity = default_key_mapper();
        identity.offset = -12;
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&identity));
        assert_eq!(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512)), vec![48]);
        // cycle up / down follow the row's own order
        let mut cyc = default_key_mapper();
        cyc.rows[0] = vec![7, 0, 3];
        cyc.multimode = 3;
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&cyc));
        let mut seq = Vec::new();
        for _ in 0..4 {
            seq.push(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512))[0]);
            run(&mut *p, vec![off(60, 0, 0)], 512);
        }
        assert_eq!(seq, vec![67, 60, 63, 67]);
        cyc.multimode = 4;
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&cyc));
        seq.clear();
        for _ in 0..4 {
            seq.push(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512))[0]);
            run(&mut *p, vec![off(60, 0, 0)], 512);
        }
        assert_eq!(seq, vec![63, 60, 67, 63]);
        // an empty row mutes the note
        let mut muted = default_key_mapper();
        muted.rows[7].clear();
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&muted));
        assert!(run(&mut *p, vec![on(67, 0, 0, 0.8)], 512).is_empty());
        assert!(!p.busy());
    }

    #[test]
    fn vfx_key_mapper_pitch_slide_glides_to_the_new_note() {
        let mut down = default_key_mapper();
        for r in 0..12 {
            down.rows[r] = vec![r as i32 - 12];
        }
        down.slide = 144; // FL's "Slide down": 3 steps
        let mut p = make_processor(Kind::KeyMapper, &write_key_mapper(&down));
        let mut out = EventList::new();
        let mut t = Transport::default();
        t.sample_rate = 48000.0;
        t.bpm = 120.0; // a step = 0.125 s = 6000 samples; 3 steps = 18000
        let input = vec![on(60, 0, 0, 0.8)];
        p.process(&input, 1000, &t, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].voice.key, 48);
        assert!((out[0].voice.cents - 1200.0).abs() < 0.01);
        let mut last = 1200.0f32;
        let mut steps = 0;
        let mut b = 1;
        while b * 1000 <= 18000 {
            out.clear();
            p.process(&[], 1000, &t, &mut out);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].typ, EventType::Prop);
            assert_eq!(out[0].prop, Prop::Pitch);
            assert!(out[0].value < last);
            last = out[0].value;
            steps += 1;
            b += 1;
        }
        assert_eq!(steps, 18);
        assert!(last < 1200.0 * 0.02); // ~99 % of the way after 3 steps
    }

    #[test]
    fn vfx_level_scaler_curves_match_fl() {
        use LevelScalerSettings as L;
        let mut s = default_level_scaler();
        let fl = write_level_scaler(&s);
        assert_eq!(fl.len(), 173);
        assert_eq!(parse_level_scaler(&fl), Some(s.clone()));
        assert_eq!(level_scale(&s, L::VELOCITY, 0.3, 0.0, 1.0, 0.5), 0.3); // identity
        s.set(L::VELOCITY, L::MULTIPLY, 6842); // AutoBeat Lite
        assert!(near(level_scale(&s, L::VELOCITY, 0.78125, 0.0, 1.0, 0.0), 0.652504, 1e-4));
        s = default_level_scaler();
        s.set(L::VELOCITY, L::TENSION, 8192);
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 0.0), 0.989073, 1e-4));
        s.set(L::VELOCITY, L::TENSION, -8192);
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 0.0), 0.010927, 1e-4));
        s = default_level_scaler();
        s.set(L::FINE_PITCH, L::MULTIPLY, 4096);
        assert!(near(level_scale(&s, L::FINE_PITCH, 0.5, -1.0, 1.0, 0.0) * 1200.0, 300.0, 0.01));
        assert!(near(level_scale(&s, L::FINE_PITCH, -1.0, -1.0, 1.0, 0.0) * 1200.0, -600.0, 0.01));
        s = default_level_scaler();
        s.set(L::PAN, L::OFFSET, 4096);
        assert!(near(level_scale(&s, L::PAN, 0.0, -1.0, 1.0, 0.0), 1.0, 1e-4));
        assert!(near(level_scale(&s, L::PAN, -1.0, -1.0, 1.0, 0.0), 0.0, 1e-4));
        s = default_level_scaler();
        s.set(L::MOD_X, L::MULTIPLY, -8192);
        assert!(near(level_scale(&s, L::MOD_X, 0.4, -1.0, 1.0, 0.0), -0.4, 1e-4));
        // humanize: spread around the value, subtract below, add above
        s = default_level_scaler();
        s.set(L::VELOCITY, L::HUMANIZE, 8192);
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 0.0), 0.25, 1e-4));
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 1.0), 0.75, 1e-4));
        s.set(L::VELOCITY, L::HUMANIZE_MODE, 0);
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 1.0), 0.5, 1e-4));
        s.set(L::VELOCITY, L::HUMANIZE_MODE, 2);
        assert!(near(level_scale(&s, L::VELOCITY, 0.5, 0.0, 1.0, 0.0), 0.5, 1e-4));
        // the processor: a fixed velocity
        let mut fixed = default_level_scaler();
        fixed.set(L::VELOCITY, L::MULTIPLY, 0);
        fixed.set(L::VELOCITY, L::OFFSET, 4096);
        let mut p = make_processor(Kind::LevelScaler, &write_level_scaler(&fixed));
        let out = run(&mut *p, vec![on(60, 0, 0, 0.9), on(64, 0, 0, 0.2)], 512);
        assert_eq!(out.len(), 2);
        assert!(near(out[0].voice.velocity as f64, 0.5, 1e-4));
        assert!(near(out[1].voice.velocity as f64, 0.5, 1e-4));
        assert_eq!(out[0].voice.key, 60);
    }

    #[test]
    fn vfx_keyboard_splitter_zones() {
        let keys = |out: &[Event]| {
            let mut k: Vec<(i32, i32)> =
                out.iter().filter(|e| e.typ == EventType::On).map(|e| (e.output, e.voice.key)).collect();
            k.sort();
            k
        };
        let def = default_keyboard_splitter();
        assert_eq!(parse_keyboard_splitter(&write_keyboard_splitter(&def)), Some(def.clone()));
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&def));
        let out = run(&mut *p, vec![on(60, 0, 0, 0.78125)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].output, 0);
        assert_eq!(out[0].voice.key, 60);
        assert!((out[0].voice.velocity - 0.78125).abs() < 1e-4);
        // FL's "3 zone split transposed"
        let mut split = KeyboardSplitterSettings::default();
        let zone = |from: f64, to: f64| {
            let mut m = MapCurve::default();
            m.points.push(MapPoint { x: 0.0, y: 0.0, ..MapPoint::default() });
            m.points.push(MapPoint { x: from / 132.0, y: 0.0, ..MapPoint::default() });
            m.points.push(MapPoint { x: from / 132.0, y: 1.0, ..MapPoint::default() });
            m.points.push(MapPoint { x: (to + 1.0) / 132.0, y: 1.0, ..MapPoint::default() });
            m.points.push(MapPoint { x: (to + 1.0) / 132.0, y: 0.0, ..MapPoint::default() });
            m.points.push(MapPoint { x: 1.0, y: 0.0, ..MapPoint::default() });
            m
        };
        split.zones[0].keyboard = zone(0.0, 47.0);
        split.zones[0].transpose = 36;
        split.zones[1].keyboard = zone(48.0, 83.0);
        split.zones[2].keyboard = zone(84.0, 131.0);
        split.zones[2].transpose = -36;
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&split));
        assert_eq!(keys(&run(&mut *p, vec![on(40, 0, 0, 0.8)], 512)), vec![(0, 76)]);
        assert_eq!(keys(&run(&mut *p, vec![on(60, 0, 0, 0.8)], 512)), vec![(1, 60)]);
        assert_eq!(keys(&run(&mut *p, vec![on(90, 0, 0, 0.8)], 512)), vec![(2, 54)]);
        let out = run(&mut *p, vec![off(40, 0, 0)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].typ, EventType::Off);
        assert_eq!(out[0].voice.key, 76);
        assert_eq!(out[0].output, 0);
        // Velocity / Limited (absolute): v 1 → map 0.75 → velocity 0.75 / 1.28
        let mut limited = default_keyboard_splitter();
        limited.zones[0].velocity.points = vec![
            MapPoint { x: 0.0, y: 0.0, ..MapPoint::default() },
            MapPoint { x: 0.75, y: 0.75, ..MapPoint::default() },
            MapPoint { x: 1.0, y: 0.75, ..MapPoint::default() },
        ];
        limited.zones[0].absolute = true;
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&limited));
        let out = run(&mut *p, vec![on(60, 0, 0, 1.0), on(62, 0, 0, 0.4)], 512);
        assert_eq!(out.len(), 2);
        assert!((out[0].voice.velocity - 0.5859).abs() < 1e-3);
        assert!((out[1].voice.velocity - 0.3125).abs() < 1e-3);
        // random zones: each note on exactly one of them
        let mut rnd = KeyboardSplitterSettings::default();
        rnd.zones[0].keyboard = MapCurve::flat(1.0);
        rnd.zones[1].keyboard = MapCurve::flat(1.0);
        rnd.zones[0].random = true;
        rnd.zones[1].random = true;
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&rnd));
        let mut counts = [0; 2];
        for _ in 0..200 {
            let out = run(&mut *p, vec![on(60, 0, 0, 0.8), off(60, 1, 0)], 512);
            assert_eq!(out.len(), 2);
            counts[out[0].output.clamp(0, 1) as usize] += 1;
        }
        assert!(counts[0] > 50 && counts[1] > 50);
    }

    #[test]
    fn vfx_envelope_moves_the_notes_it_matches() {
        use EnvelopeSettings as E;
        let def = default_envelope();
        let again = parse_envelope(&write_envelope(&def)).unwrap();
        assert_eq!(again, def);
        let mut p = make_processor(Kind::Envelope, &write_envelope(&def));
        let mut out = EventList::new();
        let mut t = Transport::default();
        t.sample_rate = 48000.0;
        // colour 0: the volume envelope starts silent; colour 3 passes untouched
        let input = vec![on(60, 0, 0, 0.78125), on(64, 0, 3, 0.5)];
        p.process(&input, 480, &t, &mut out);
        out.sort_by_offset();
        assert_eq!(out.len(), 2);
        assert!(out[0].voice.velocity < 0.01);
        assert!((out[1].voice.velocity - 0.5).abs() < 1e-5);
        // 0.75 s in: the peak (volume × 2)
        let mut peak = 0.0f32;
        for _ in 0..75 {
            out.clear();
            p.process(&[], 480, &t, &mut out);
            for k in 0..out.len() {
                if out[k].typ == EventType::Prop && out[k].prop == Prop::Velocity {
                    peak = peak.max(out[k].value);
                }
            }
        }
        let twice = ((10.0f64 * 2.0 + 1.0).ln() / 11.0f64.ln() / 1.28) as f32; // velocity of volume × 2
        assert!((peak - twice).abs() < 0.02);
        assert!(p.busy());
        // pitch: articulator 1's pitch envelope flat at the top, 100 %: +48 semitones
        let mut up = default_envelope();
        let pitch = &mut up.articulators[0].parts[E::PITCH as usize];
        pitch.env = 1.0;
        pitch.envelope.points = vec![
            MapPoint { x: 0.0, y: 1.0, ..MapPoint::default() },
            MapPoint { x: 1.0, y: 1.0, ..MapPoint::default() },
        ];
        pitch.envelope.footer[1] = -1;
        up.articulators[0].parts[E::VELOCITY as usize].envelope.footer[1] = 0; // (no volume envelope)
        up.articulators[0].low = 61; // keys 60…71 only
        up.articulators[0].high = 72;
        let mut p = make_processor(Kind::Envelope, &write_envelope(&up));
        let res = run(&mut *p, vec![on(60, 0, 0, 0.8), on(72, 0, 0, 0.8)], 512);
        assert_eq!(res.len(), 2);
        assert!((res[0].voice.cents - 4800.0).abs() < 0.5);
        assert_eq!(res[1].voice.cents, 0.0);
        // the plugin off: everything passes
        up.enabled = false;
        let mut p = make_processor(Kind::Envelope, &write_envelope(&up));
        let off = run(&mut *p, vec![on(60, 0, 0, 0.8)], 512);
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].voice.cents, 0.0);
    }

    fn velocities(p: &mut dyn Processor, blocks: usize, n: usize, t: Transport, first: Vec<Event>) -> Vec<f32> {
        let mut out = Vec::new();
        let mut v = -1.0f32;
        for b in 0..blocks {
            let mut o = EventList::new();
            if b == 0 {
                p.process(&first, n, &t, &mut o);
            } else {
                p.process(&[], n, &t, &mut o);
            }
            for k in 0..o.len() {
                if o[k].typ == EventType::On {
                    v = o[k].voice.velocity;
                } else if o[k].typ == EventType::Prop && o[k].prop == Prop::Velocity {
                    v = o[k].value;
                }
            }
            out.push(v);
        }
        out
    }

    #[test]
    fn vfx165c_level_scaler_moves_held_notes() {
        use LevelScalerSettings as L;
        let mut p = make_processor(Kind::LevelScaler, &write_level_scaler(&default_level_scaler()));
        let out = run(&mut *p, vec![on(60, 0, 0, 0.9)], 512);
        assert_eq!(out.len(), 1);
        assert!((out[0].voice.velocity - 0.9).abs() < 1e-5);
        let id = out[0].id;
        assert!(p.busy());
        // an automation of "Velocity - Multiplier" (0.5 → 0) and "Velocity - Offset" (0.75 → +4096): the held note follows
        p.set_parameter(L::VELOCITY * 6 + L::MULTIPLY, 0.5);
        p.set_parameter(L::VELOCITY * 6 + L::OFFSET, 0.75);
        let out = run(&mut *p, Vec::new(), 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].typ, EventType::Prop);
        assert_eq!(out[0].prop, Prop::Velocity);
        assert_eq!(out[0].id, id);
        assert!((out[0].value - 0.5).abs() < 1e-4);
        assert!(run(&mut *p, Vec::new(), 512).is_empty()); // (nothing moved: nothing sent)
        // a VFX before it moves the voice's pan: the pan curve (identity) passes it on
        let mut pan = Event::default();
        pan.typ = EventType::Prop;
        pan.id = crate::vfx::input_id(60, 0);
        pan.prop = Prop::Pan;
        pan.value = -0.5;
        let out = run(&mut *p, vec![pan], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].prop, Prop::Pan);
        assert!((out[0].value + 0.5).abs() < 1e-5);
        // the release goes out on the voice it sent
        let out = run(&mut *p, vec![off(60, 0, 0)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].typ, EventType::Off);
        assert_eq!(out[0].id, id);
        assert!(!p.busy());
        // a new state (the editor) also moves the held notes
        let mut p = make_processor(Kind::LevelScaler, &write_level_scaler(&default_level_scaler()));
        run(&mut *p, vec![on(62, 0, 0, 0.4)], 512);
        let mut fixed = default_level_scaler();
        fixed.set(L::VELOCITY, L::MULTIPLY, 0);
        fixed.set(L::VELOCITY, L::OFFSET, 2048);
        assert!(p.configure(&write_level_scaler(&fixed)));
        let out = run(&mut *p, Vec::new(), 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].prop, Prop::Velocity);
        assert!((out[0].value - 0.25).abs() < 1e-4);
    }

    #[test]
    fn vfx165c_level_scaler_shows_its_events() {
        use LevelScalerSettings as L;
        let mut s = default_level_scaler();
        s.set(L::VELOCITY, L::MULTIPLY, 4096); // half the slope
        let mut p = make_processor(Kind::LevelScaler, &write_level_scaler(&s));
        run(&mut *p, vec![on(60, 0, 0, 0.8)], 512);
        assert_eq!(p.monitor().pop(16).len(), 0); // (no editor watching: nothing kept)
        p.monitor().watching = true;
        run(&mut *p, vec![on(64, 0, 0, 0.8)], 512);
        let items = p.monitor().pop(16);
        assert_eq!(items.len(), 5); // pan, Mod X, Mod Y, fine pitch, velocity
        let mut velocity = false;
        for it in &items {
            if it.kind == L::VELOCITY as u8 {
                velocity = (it.input - 0.8).abs() < 1e-5 && (it.output - 0.4).abs() < 1e-4;
            }
        }
        assert!(velocity);
        run(&mut *p, vec![off(64, 0, 0)], 512);
        let items = p.monitor().pop(16);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, L::RELEASE as u8);
    }

    #[test]
    fn vfx165c_envelope_loops_between_its_loop_and_sustain_points() {
        use EnvelopeSettings as E;
        // FL's "Pumping": a tempo envelope (0,0) → (½ beat, 1) → (1 beat, 0 as a step), loop start 0, sustain 2
        let mut s = default_envelope();
        let part = &mut s.articulators[0].parts[E::VELOCITY as usize];
        part.envelope.points.clear();
        let a = MapPoint::default();
        let b = MapPoint { x: 0.5, y: 1.0, ..MapPoint::default() };
        let c = MapPoint { x: 1.0, curve: 2, ..MapPoint::default() };
        part.envelope.points = vec![a, b, c];
        part.envelope.footer = [1, 1, 0, 0, 2];
        let mut t = Transport::default();
        t.sample_rate = 48000.0;
        t.bpm = 120.0; // 1 beat = 24000 samples
        let mut p = make_processor(Kind::Envelope, &write_envelope(&s));
        let v = velocities(&mut *p, 120, 600, t, vec![on(60, 0, 0, 0.78125)]); // 3 beats in 1/40 beat blocks
        // a quarter beat in and a beat later: the same level (it loops); just before each beat the top, just after it the ramp from 0
        assert!((v[10] - v[50]).abs() < 0.02 && (v[10] - v[90]).abs() < 0.02 && v[10] > 0.2);
        assert!(v[35] > 0.7 && v[75] > 0.7 && v[115] > 0.7);
        assert!(v[41] < 0.3 && v[81] < 0.3 && v[41] < v[39] - 0.5); // (the step back to 0, then the ramp again)
        // the release: from the sustain point on (its level 0 here), the loop ends
        let mut o = EventList::new();
        let offs = vec![off(60, 0, 0)];
        p.process(&offs, 600, &t, &mut o);
        let mut released = false;
        for _ in 0..400 {
            if !p.busy() {
                break;
            }
            o.clear();
            p.process(&[], 600, &t, &mut o);
            for k in 0..o.len() {
                released = released || o[k].typ == EventType::Off;
            }
        }
        assert!(released || !p.busy());
    }

    #[test]
    fn vfx165c_keyboard_splitter_falls_back_on_zone_1() {
        // zone 1: an ordinary zone for the low keys; zone 2: random, on the high keys only
        let mut s = KeyboardSplitterSettings::default();
        s.zones[0].keyboard.points = vec![
            MapPoint { x: 0.0, y: 1.0, ..MapPoint::default() },
            MapPoint { x: 59.0 / 132.0, y: 1.0, ..MapPoint::default() },
            MapPoint { x: 60.0 / 132.0, y: 0.0, ..MapPoint::default() },
        ];
        s.zones[1].keyboard.points = vec![
            MapPoint { x: 71.0 / 132.0, y: 0.0, ..MapPoint::default() },
            MapPoint { x: 72.0 / 132.0, y: 1.0, ..MapPoint::default() },
        ];
        s.zones[1].random = true;
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&s));
        // key 80: zone 2 wins; key 64: no random zone has it, FL plays zone 1 (at full level, though its map is 0 there)
        let out = run(&mut *p, vec![on(80, 0, 0, 0.8)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].output, 1);
        let out = run(&mut *p, vec![on(64, 0, 0, 0.5)], 512);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].output, 0);
        assert!((out[0].voice.velocity - 0.5).abs() < 1e-4);
        // zone 1 off: nothing
        s.zones[0] = Zone::default();
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&s));
        assert!(run(&mut *p, vec![on(64, 0, 0, 0.8)], 512).is_empty());
    }

    #[test]
    fn vfx165c_keyboard_splitter_manual_mapping() {
        // FL's test: from Default, press 48, 60, 72 and release → zone 1 = 0…47, 2 = 48…59, 3 = 60…71, 4 = 72…131
        let mut s = default_keyboard_splitter();
        let mut m = SplitterMapping::default();
        begin_manual_mapping(&mut m);
        assert!(manual_map_key(&mut s, &mut m, 48));
        assert!(manual_map_key(&mut s, &mut m, 60));
        assert!(!manual_map_key(&mut s, &mut m, 55)); // (keys must rise)
        assert!(manual_map_key(&mut s, &mut m, 72));
        end_manual_mapping(&mut s, &mut m);
        assert!(!m.on);
        let zone_of = |s: &KeyboardSplitterSettings, key: i32| {
            let mut found = -1;
            let mut count = 0;
            for z in 0..16 {
                if s.zones[z].keyboard.at(key as f64 / 132.0) > 0.999 {
                    found = z as i32;
                    count += 1;
                }
            }
            if count == 1 { found } else { -1 }
        };
        assert_eq!(zone_of(&s, 0), 0);
        assert_eq!(zone_of(&s, 47), 0);
        assert_eq!(zone_of(&s, 48), 1);
        assert_eq!(zone_of(&s, 59), 1);
        assert_eq!(zone_of(&s, 60), 2);
        assert_eq!(zone_of(&s, 71), 2);
        assert_eq!(zone_of(&s, 72), 3);
        assert_eq!(zone_of(&s, 131), 3);
        assert_eq!(zone_of(&s, 127), 3);
        assert!(!s.zones[4].active());
        // the processor plays the new map; while an editor maps, the notes are taken (and shown), not played
        let mut p = make_processor(Kind::KeyboardSplitter, &write_keyboard_splitter(&s));
        let out = run(&mut *p, vec![on(50, 0, 0, 0.8), on(100, 0, 0, 0.8)], 512);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].output, 1);
        assert_eq!(out[1].output, 3);
        p.monitor().mapping = true;
        assert!(run(&mut *p, vec![on(40, 0, 0, 0.8)], 512).is_empty());
        let items = p.monitor().pop(4);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].input, 40.0);
        // fifteen keys: sixteen zones, the mapping ends by itself
        let mut s = default_keyboard_splitter();
        begin_manual_mapping(&mut m);
        for k in 0..15 {
            manual_map_key(&mut s, &mut m, 40 + 3 * k);
        }
        assert!(!m.on);
        assert!(s.zones[15].active());
        assert!(s.zones[15].keyboard.at(1.0) > 0.999);
        assert!(s.zones[15].keyboard.at(80.0 / 132.0) < 1e-9);
    }

    #[test]
    fn vfx_node_helpers_and_presets() {
        use lynx_core::song::ChannelDef;
        for k in ALL_KINDS {
            assert!(!default_state(k).is_empty());
        }
        let mut c = ChannelDef::default();
        make_channel(&mut c, Kind::KeyMapper);
        assert_eq!(c.name, "VFX Key Mapper");
        assert_eq!(kind_of(&c), Some(Kind::KeyMapper));
        assert_eq!(output_count(Kind::ColorMapper), 16);
        assert_eq!(outputs_shown(Kind::ColorMapper), 4);
        assert_eq!(output_count(Kind::Envelope), 1);
        assert_eq!(output_name(Kind::KeyboardSplitter, 2), "Zone 3");
        let presets = built_in_presets(Kind::KeyMapper);
        assert!(presets.iter().any(|p| p.folder == "Scales" && p.name == "Major"));
        assert!(presets.iter().any(|p| p.folder == "Harmony" && p.name == "Power chord"));
        for p in &presets {
            assert!(parse_key_mapper(&p.fl).is_some());
        }
        let levels = built_in_presets(Kind::LevelScaler);
        assert!(levels.iter().any(|p| p.name == "Humanize (subtle)"));
        for p in &levels {
            assert!(parse_level_scaler(&p.fl).is_some());
        }
        assert!(built_in_presets(Kind::Envelope).is_empty());
        assert!(state_from_fl_preset(b"not a project", Kind::KeyMapper).is_none());
    }
}
