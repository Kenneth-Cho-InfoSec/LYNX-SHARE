//! Sawer front-end glue: the `Instrument` front-end of `class SawerInstrument` (`src/core/Sawer.cpp`).
//!
//! Written against the `lynx-instruments` trait method-for-method (`prepare`, `configure`, `note_on`,
//! `note_off`, `all_notes_off`, `render`, `idle`, `set_parameter`, `set_next_note_expression`,
//! `set_channel_pitch_now`, `slide_to`, `follows_channel_porta`, note identity via `starting_note_id` /
//! `ending_note_id`). It is an inherent impl, not `impl Instrument`, because `lynx-instruments` pulls in
//! `lynx-core`, which does not compile in this tree right now (unresolved `super::PlayMode` etc. in
//! `lynx-core` itself); adding the dep here would break this crate's build. The two substitutions that
//! follow from that: `configure` takes the `ChannelDef` fields it reads (`plugin_state`, `sample_path`,
//! `max_polyphony`, `sampler.pitch`) as plain arguments instead of `&ChannelDef`, and note identity /
//! key ownership are the small local copies below (same semantics as `lynx-instruments`'
//! `NoteIdentity` / `KeyOwners`). Once `lynx-core` builds again, this becomes a trait impl by moving
//! these methods under `impl Instrument for SawerInstrument` and restoring the `&ChannelDef` signature.
//!
//! The C++ atomic plugin swap is also dropped: hosts call `configure`/`prepare` on the audio thread,
//! so rebuilds apply directly, and a parameter-only state change goes straight to the playing engine
//! (the C++ queues it in a `LiveParamQueue` drained at the next `take()`; externally the order is the same).

use super::plugin::Plugin;
use super::{find_engine_param, read_table, sawer_params, state_header, TABLE_SIZE};
use crate::host_slide::LiveChannelPitch;

/// the note-id / pitch-wheel state (the C++ `Instrument` private fields)
#[derive(Clone, Copy, Debug, Default)]
pub struct NoteIdentity {
    pub wheel: f32,
    pub on_note_id: u32,
    pub off_note_id: u32,
}

/// one sounding note per key: a second note takes the key over, only its end ends the sound
#[derive(Clone, Copy, Debug)]
pub struct KeyOwners {
    owner: [u32; 128],
}

impl Default for KeyOwners {
    fn default() -> Self {
        Self { owner: [0; 128] }
    }
}

impl KeyOwners {
    pub fn start(&mut self, key: i32, id: u32) {
        if (0..128).contains(&key) {
            self.owner[key as usize] = id;
        }
    }
    pub fn ends(&self, key: i32, id: u32) -> bool {
        id == 0 || key < 0 || key >= 128 || self.owner[key as usize] == 0 || self.owner[key as usize] == id
    }
}

pub struct SawerInstrument {
    identity: NoteIdentity,
    owners: KeyOwners,
    plugin: Option<Plugin>,
    live: LiveChannelPitch,
    loaded_state: Vec<u8>,
    table: Vec<f32>,
    table_path: String,
    loaded_rate: f64,
    rate: f64,
    loaded_poly: i32,
    tempo: f64,
    pitch_cents: f32,
    channel_vol: f64,
    channel_pan: f64,
    note_pan: [f32; 128],
    next_pan: f32,
    next_cents: f32,
}

impl Default for SawerInstrument {
    fn default() -> Self {
        Self {
            identity: NoteIdentity::default(),
            owners: KeyOwners::default(),
            plugin: None,
            live: LiveChannelPitch::default(),
            loaded_state: Vec::new(),
            table: Vec::new(),
            table_path: String::new(),
            loaded_rate: 0.0,
            rate: 44100.0,
            loaded_poly: 0,
            tempo: 120.0,
            pitch_cents: 0.0,
            channel_vol: 1.0,
            channel_pan: 0.0,
            note_pan: [0.0; 128],
            next_pan: 0.0,
            next_cents: 0.0,
        }
    }
}

impl SawerInstrument {
    fn rebuild(&mut self, sr: f64) {
        self.loaded_rate = sr;
        if !state_header(&self.loaded_state) || self.table.len() != TABLE_SIZE {
            self.plugin = None;
            return;
        }
        let mut p = Plugin::default();
        p.eng.tempo = self.tempo;
        p.init(&self.loaded_state.clone(), &self.table.clone(), sr, self.loaded_poly);
        self.plugin = Some(p);
    }

    /// queues-to-engine: the parameters that differ between two states with the same header and size
    fn live_change(&mut self, before: &[u8], after: &[u8]) -> bool {
        if self.plugin.is_none() || before.len() != after.len() || !state_header(before) || !state_header(after) {
            return false;
        }
        if before[..12] != after[..12] {
            return false;
        }
        let n = super::PARAM_COUNT.min((after.len() - 12) / 4);
        let tail = 12 + 4 * n;
        if tail < after.len() && before[tail..] != after[tail..] {
            return false;
        }
        let changed: Vec<(i32, f32)> = (0..n)
            .filter(|&i| before[12 + 4 * i..16 + 4 * i] != after[12 + 4 * i..16 + 4 * i])
            .map(|i| (i as i32, super::f32_from(&after[12 + 4 * i..])))
            .collect();
        if let Some(pl) = self.plugin.as_mut() {
            for (i, v) in changed {
                pl.eng.set_param(i, v);
            }
        }
        true
    }
}

impl Instrument for SawerInstrument {
    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }

    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        if !self.loaded_state.is_empty() && sample_rate != self.loaded_rate {
            self.rebuild(sample_rate);
        }
    }

    fn configure(&mut self, channel: &ChannelDef, bpm: f64) {
        self.pitch_cents = channel.sampler.pitch * 100.0;
        self.tempo = if bpm > 0.0 { bpm } else { 120.0 };
        let mp = if channel.max_polyphony == 1 { 1 } else { 0 };
        let state: &[u8] = channel.plugin_state.as_slice();
        if state == self.loaded_state.as_slice()
            && self.loaded_rate == self.rate
            && mp == self.loaded_poly
            && channel.sample_path == self.table_path
        {
            return;
        }
        // only parameters changed: the playing engine takes them, the notes go on
        if channel.sample_path == self.table_path
            && mp == self.loaded_poly
            && self.loaded_rate == self.rate
            && self.live_change(&self.loaded_state.clone(), state)
        {
            self.loaded_state.copy_from_slice(state);
            return;
        }
        if channel.sample_path != self.table_path {
            self.table_path = channel.sample_path.clone();
            self.table = if self.table_path.is_empty() {
                Vec::new()
            } else {
                read_table(&self.table_path)
            };
        }
        self.loaded_state.clear();
        self.loaded_state.extend_from_slice(state);
        self.loaded_poly = mp;
        let sr = self.rate;
        self.rebuild(sr);
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
        if let Some(p) = self.plugin.as_mut() {
            let now = self.live.now();
            p.follow_pitch(now);
        }
    }

    fn follows_channel_porta(&self) -> bool {
        true
    }

    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        if let Some(p) = self.plugin.as_mut() {
            let to = 100.0 * (key.clamp(0, 127) - 60) as f64 + self.pitch_cents as f64 + cents as f64;
            p.slide(to, samples);
        }
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        if self.plugin.is_none() {
            return;
        }
        let vel = (velocity as f64).clamp(0.0, 1.0);
        let init_vol = ((11.0f64).powf(1.28 * vel) - 1.0) / 10.0;
        let k = key.clamp(0, 127);
        let id = self.starting_note_id();
        self.owners.start(k, id);
        self.note_pan[k as usize] = self.next_pan;
        let knob = self.pitch_cents;
        let fpan = ((self.next_pan + self.channel_pan as f32) as f64).clamp(-1.0, 1.0);
        let cents = knob as f64 + self.next_cents as f64;
        if let Some(p) = self.plugin.as_mut() {
            p.note_on(k, init_vol, self.channel_vol, fpan, cents);
            let r = self.live.reference(knob);
            p.slots[k as usize].slide.anchor(r, 1.0);
        }
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        if !self.owners.ends(key, self.ending_note_id()) {
            return;
        }
        if let Some(p) = self.plugin.as_mut() {
            p.note_off(key);
        }
    }

    fn all_notes_off(&mut self) {
        if let Some(p) = self.plugin.as_mut() {
            for k in 0..128 {
                p.note_off(k);
            }
        }
    }

    fn idle(&self) -> bool {
        match &self.plugin {
            None => true,
            Some(p) => p.idle(),
        }
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if let Some(p) = find_engine_param(sawer_params(), index) {
            if value.is_finite() {
                if let Some(pl) = self.plugin.as_mut() {
                    let raw = p.raw(value);
                    pl.eng.set_param(index, raw);
                }
            }
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        let Some(p) = self.plugin.as_mut() else {
            return;
        };
        p.eng.tempo = self.tempo;
        let vol = (((gl as f64) * (gl as f64) + (gr as f64) * (gr as f64)) * 0.5).sqrt();
        let mut pan = if vol > 0.0 {
            (gr as f64).atan2(gl as f64) * (4.0 / std::f64::consts::PI) - 1.0
        } else {
            0.0
        };
        if pan.abs() < 1e-9 {
            pan = 0.0;
        }
        if vol != self.channel_vol || pan != self.channel_pan {
            self.channel_vol = vol;
            self.channel_pan = pan;
            for k in 0..128usize {
                let fp = ((self.note_pan[k] as f64) + pan).clamp(-1.0, 1.0);
                p.set_levels(k as i32, vol, fp);
            }
        }
        if n == 0 {
            return;
        }
        p.render(left, right, n, -1.0);
    }
}
