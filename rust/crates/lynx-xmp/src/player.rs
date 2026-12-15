//! The tracker player: order/pattern flow, row/tick timing, effects,
//! envelopes and per-channel playback state. Ported from `src/player.c`,
//! `src/read_event.c` and `src/effects.c`.

use std::collections::HashSet;

use crate::mixer::{Interp, VoiceFilter, filter_active, filter_coeffs, mix_channel, to_i16};
use crate::module::*;
use crate::period::{note_to_period, period_to_step};

pub const KEY_OFF: u8 = 0x81;
pub const KEY_CUT: u8 = 0x82;
pub const KEY_FADE: u8 = 0x83;

#[derive(Clone, Debug)]
struct Channel {
    on: bool,
    key_on: bool,
    smp: Option<usize>,
    ins: usize,
    note: f64,
    period: f64,
    target: f64,
    pos: f64,
    dir: f64,
    step: f64,
    vol: f64,       // channel volume 0..64
    svol: f64,      // sample default volume 0..64
    pan: f64,       // 0..255
    fadeout: f64,   // 0..65536
    env_pos: f64,
    env_value: f64, // 0..64
    env_sus: bool,
    env_pos_pan: f64,
    env_pan: f64,
    env_pos_frq: f64,
    env_frq: f64,
    vib_pos: f64,
    vib_speed: f64,
    vib_depth: f64,
    vib_wave: u8,
    vib_delta: f64,
    trem_pos: f64,
    trem_speed: f64,
    trem_depth: f64,
    trem_wave: u8,
    trem_delta: f64,
    panb_pos: f64,
    panb_speed: f64,
    panb_depth: f64,
    panb_wave: u8,
    panb_delta: f64,
    porta_speed: f64,
    mem: [u8; 256],
    vol_mem: u8,
    porta_mem: u8,
    offset_mem: u8,
    cut_tick: i32,
    delay_tick: i32,
    pending: Option<(u8, Option<usize>)>,
    retrig: u8,
    retrig_count: u8,
    tremor_on: bool,
    loop_row: usize,
    loop_count: usize,
    // effect of the current row
    fxt: u8,
    fxp: u8,
    // note used for the mixer (arpeggio)
    mix_arp: f64,
    old_left: f32,
    old_right: f32,
    cvol: f64, // channel/track volume (IT M/N), 0..64, independent of vol
    surround: bool,
    rpv: i32, // IT random pan variation, applied as +rpv*4 in process_pan
    rvv: i32, // IT random volume variation 0..100, applied as *(100-rvv)/100
    gvl: i32, // sub-instrument global volume (IT INSVOL factor, from sample)
    filt_cutoff: i32,
    filt_res: i32,
    filt_env: i32,
    filt_can_disable: bool,
    filt: VoiceFilter,
    // Virtual-voice filter state (mixer.c vi->filter.cutoff/resonance):
    // updated only when process_frequency installs new coefficients.
    filt_virt_cutoff: i32,
    filt_virt_res: i32,
    ac: (f32, f32),
    ac_pending: bool,
    fade_fast: bool,
    nna_override: Option<i32>,
    dct_key: u8,
    dct_ins: usize,
    venv_pause: bool,
    penv_pause: bool,
    fenv_pause: bool,
    macro_active: u8,
    // IT MIDI macro state (player.c `struct midi_macro`): Zxx sets val,
    // /xx slides val toward target; execution happens in update_channel.
    macro_val: f32,
    macro_target: f32,
    macro_slide: f32,
    macro_exec: bool, // TEST(MIDI_MACRO) for this row (Zxx or /xx seen)
    macro_finalvol: i32, // previous frame's finalvol, for macro 'u'
    macro_notepan: i32, // previous frame's notepan, for macro 'x'
    info_finalpan: i32, // previous frame's final pan + 0x80, for macro 'y'
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            on: false, key_on: false, smp: None, ins: 0, note: 0.0, period: 0.0, target: 0.0,
            pos: 0.0, dir: 1.0, step: 0.0, vol: 64.0, svol: 64.0, pan: 128.0, fadeout: 65536.0,
            env_pos: 0.0, env_value: 64.0, env_sus: true, env_pos_pan: 0.0, env_pan: 32.0, env_pos_frq: 0.0, env_frq: 0.0, vib_pos: 0.0, vib_speed: 0.0,
            vib_depth: 0.0, vib_wave: 0, vib_delta: 0.0, trem_pos: 0.0, trem_speed: 0.0, trem_depth: 0.0,
            trem_wave: 0, trem_delta: 0.0, panb_pos: 0.0, panb_speed: 0.0, panb_depth: 0.0, panb_wave: 0, panb_delta: 0.0, porta_speed: 0.0, mem: [0; 256], vol_mem: 0,
            porta_mem: 0, offset_mem: 0, cut_tick: -1, delay_tick: -1,
            pending: None, retrig: 0, retrig_count: 0, tremor_on: true,
            loop_row: 0, loop_count: 0, fxt: 0, fxp: 0, mix_arp: 0.0, old_left: 0.0, old_right: 0.0,
            cvol: 64.0, surround: false, rpv: 0, rvv: 0, gvl: 64, filt_cutoff: 255, filt_res: 0, filt_env: 256,
            // Virtual voice starts bypassed (cutoff 0xff, res 0); C calloc
            // would give 0, but the first process_frequency install on a
            // fresh IT note (can_disable) sets the real coefficients
            // before any mixing, and bypass avoids applying zero coeffs.
            filt_can_disable: false, filt: VoiceFilter::default(), filt_virt_cutoff: 255, filt_virt_res: 0, ac: (0.0, 0.0), ac_pending: false,
            fade_fast: false, nna_override: None, dct_key: 0, dct_ins: 0,
            venv_pause: false, penv_pause: false, fenv_pause: false, macro_active: 0,
            macro_val: 0.0, macro_target: 0.0, macro_slide: 0.0, macro_exec: false,
            macro_finalvol: 0, macro_notepan: 128, info_finalpan: 128,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FrameInfo {
    pub pos: usize,
    pub row: usize,
    pub frame: usize,
    pub speed: usize,
    pub bpm: usize,
    pub loop_count: i32,
    pub buffer: Vec<i16>,
    pub buffer_size: usize,
    pub total_time: f64,
}

pub struct Player {
    pub m: Module,
    pub rate: i32,
    pub interp: Interp,
    pub mix: i32,
    pub pos: usize,
    pub row: usize,
    pub tick: usize,
    pub speed: usize,
    pub bpm: usize,
    pub gvol: f64,
    pub loop_count: i32,
    channels: Vec<Channel>,
    visited: HashSet<usize>,
    jump: Option<usize>,
    break_row: Option<usize>,
    row_loop_jump: bool,
    pattern_delay: usize,
    pattern_delay_left: usize,
    buffer: Vec<i16>,
    pub total_time: f64,
    pub ended: bool,
    /// XMP_FORMAT_MONO output: pan deviation forced to 0 (C process_pan).
    pub mono: bool,
    /// Global player volume 0..200 (C `p->master_vol`, XMP_PLAYER_VOLUME).
    pub master_vol: i32,
    /// Per-channel volume 0..100 (C `p->channel_vol[]`, xmp_channel_vol),
    /// reset to 100 at every start (C xmp_start_player init).
    pub channel_vol: [i32; MAX_CHANNELS],
    /// Amplification 0..3 (C `s->amplify`, XMP_PLAYER_AMP), reset to the
    /// default 1 at every start (C mixer init).
    pub amp: i32,
    rng_state: u32,
}

impl Player {
    pub fn new(m: Module, rate: i32, interp: Interp, mix: i32) -> Self {
        let chn = m.chn;
        let gvol = m.gvol as f64;
        let mut p = Self {
            speed: m.spd.max(1) as usize,
            bpm: m.bpm.max(1) as usize,
            gvol,
            pos: 0,
            row: 0,
            tick: 0,
            channels: vec![Channel::default(); chn],
            visited: HashSet::new(),
            jump: None,
            break_row: None,
            row_loop_jump: false,
            pattern_delay: 0,
            pattern_delay_left: 0,
            buffer: Vec::new(),
            total_time: 0.0,
            ended: false,
            m,
            rate,
            interp,
            mix,
            loop_count: 0,
            mono: false,
            master_vol: 100,
            channel_vol: [100; MAX_CHANNELS],
            amp: 1,
            rng_state: rng_seed(),
        };
        // C libxmp_init_random (rng.c): time seed, then three discarded draws.
        for _ in 0..3 {
            p.get_random(0);
        }
        for c in 0..chn {
            p.channels[c].pan = p.m.chan_pan[c] as f64;
            // C init (player.c:730): mastervol (track volume) from the loader
            // channel volume; Rust cvol is the same variable (IT M/N effects).
            p.channels[c].cvol = p.m.chan_vol[c] as f64;
            // C init: channel surround flag from the loader (player.c:757).
            p.channels[c].surround = p.m.chan_surround[c];
        }
        p.visited.insert(0);
        p
    }

    fn rows(&self) -> usize {
        let pat = self.m.ord.get(self.pos).copied().unwrap_or(0);
        self.m.patterns.get(pat).map(|p| p.rows).unwrap_or(64).max(1)
    }

    fn pattern(&self) -> usize {
        self.m.ord.get(self.pos).copied().unwrap_or(0)
    }

    fn tick_samples(&self) -> usize {
        ((self.rate as f64 * 2.5 / self.bpm as f64) as usize).max(1)
    }

    fn mix_period(&self, period: f64) -> f64 {
        match self.m.period_mode {
            PeriodMode::Amiga => period,
            PeriodMode::Linear => {
                let d = 240.0 - period / 16.0;
                13696.0 / 2f64.powf(d / 12.0)
            }
        }
    }


    fn select_sample(&mut self, c: usize, note: u8) -> Option<usize> {
        let ch = &self.channels[c];
        let inst = self.m.instruments.get(ch.ins)?;
        let key = match self.m.format {
            Format::Xm => (note as i32 - 13).max(0) as usize,
            _ => note.saturating_sub(1) as usize,
        }
        .min(MAX_KEYS - 1);
        let local = inst.map[key];
        if local < 0 {
            return None;
        }
        inst.samples.get(local as usize).copied()
    }

    /// C `libxmp_get_random` (rng.c): one xorshift32 step, `(range * state) >> 32`.
    fn get_random(&mut self, range: u32) -> i32 {
        self.rng_state = rng_step(self.rng_state);
        ((range as u64 * self.rng_state as u64) >> 32) as i32
    }

    fn trigger(&mut self, c: usize, note: u8, ins_change: bool) {
        let d = (note as f64) - 1.0;
        let smp = if ins_change || self.channels[c].smp.is_none() {
            self.select_sample(c, note)
        } else {
            self.channels[c].smp
        };
        let Some(smp) = smp else { return };
        let period = note_to_period(self.m.period_mode, d, 0.0);
        let svol = self.m.samples[smp].vol as f64;
        // C set_effect_defaults (read_event.c:128): xc->gvl = sub->gvl.
        let gvl = self.m.samples[smp].gvl;
        // C read_event (IT), in order: volume swing draw from the rv byte
        // (`get_random(rv+1)`, 0..100), then pan swing from rp (0..64) as
        // `get_random(rp+1) - rp/2`.
        let (rvv, rpv) = if self.m.format == Format::It {
            let packed = self.m.instruments.get(self.channels[c].ins).map(|i| i.rvv).unwrap_or(0);
            let rv = (packed & 0xff).clamp(0, 100);
            let vol_draw = if rv > 0 { self.get_random(rv as u32 + 1) } else { 0 };
            let rp = ((packed >> 8) & 0xff).clamp(0, 64);
            let pan_draw = if rp > 0 { self.get_random(rp as u32 + 1) - rp / 2 } else { 0 };
            (vol_draw, pan_draw)
        } else {
            (0, 0)
        };
        // C set_effect_defaults (read_event.c): IT sub-instrument initial
        // filter cutoff/resonance, when the 0x80 set-flag is present, are
        // doubled into the channel filter; the filter envelope resets to
        // 0x100 and a fresh (non-toneporta) note may disable the filter.
        let (ifc, ifr) = if self.m.format == Format::It {
            self.m.instruments.get(self.channels[c].ins).map(|i| (i.ifc, i.ifr)).unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        let ch = &mut self.channels[c];
        if self.m.format == Format::It {
            if ifc & 0x80 != 0 {
                ch.filt_cutoff = (ifc - 0x80) * 2;
            }
            ch.filt_env = 0x100;
            if ifr & 0x80 != 0 {
                ch.filt_res = (ifr - 0x80) * 2;
            }
            ch.filt_can_disable = true;
        }
        ch.gvl = gvl;
        ch.rvv = rvv;
        ch.rpv = rpv;
        ch.smp = Some(smp);
        ch.note = d;
        ch.period = period;
        ch.target = period;
        ch.on = true;
        ch.key_on = true;
        ch.pos = 0.0;
        ch.dir = 1.0;
        ch.fadeout = 65536.0;
        ch.env_pos = 0.0;
        ch.env_value = 64.0;
        ch.env_sus = true;
        ch.svol = svol;
        ch.cut_tick = -1;
        ch.delay_tick = -1;
    }

    fn key_off(&mut self, c: usize) {
        self.channels[c].key_on = false;
        self.channels[c].env_sus = false;
    }

    fn key_cut(&mut self, c: usize) {
        self.channels[c].on = false;
        self.channels[c].key_on = false;
    }

    pub fn process_row(&mut self) {
        let pat = self.pattern();
        let row = self.row;
        let chn = self.channels.len();
        for c in 0..chn {
            // C read_event clears per-row channel flags (xc->flags = 0),
            // including MIDI_MACRO, before the row's effects are read.
            self.channels[c].macro_exec = false;
            self.channels[c].mix_arp = 0.0;
            self.channels[c].vib_delta = 0.0;
            self.channels[c].trem_delta = 0.0;
            self.channels[c].panb_delta = 0.0;
            self.channels[c].retrig = 0;
            self.channels[c].tremor_on = true;
            let e = self.m.event(pat, c, row);
            let mut ins_change = false;
            if e.ins > 0 {
                let i = (e.ins as usize - 1).min(self.m.instruments.len().saturating_sub(1));
                self.channels[c].ins = i;
                ins_change = true;
            }
            // volume column (XM/IT semantics)
            if e.vol > 0 {
                self.apply_vol_column(c, e.vol);
            }
            // note
            if e.note != 0 {
                if e.note <= 120 {
                    let delay = if e.fxt == 0x0e && e.fxp >> 4 == 0xd { (e.fxp & 15) as i32 } else if self.is_it_special(e.fxt, e.fxp, 0xd) { (e.fxp & 15) as i32 } else { 0 };
                    if delay > 0 {
                        self.channels[c].pending = Some((e.note, if ins_change { Some(self.channels[c].ins) } else { None }));
                        self.channels[c].delay_tick = delay;
                    } else {
                        self.trigger(c, e.note, ins_change);
                    }
                } else if e.note == KEY_OFF {
                    self.key_off(c);
                } else if e.note == KEY_CUT {
                    self.key_cut(c);
                } else {
                    self.key_off(c);
                    self.channels[c].fadeout = 0.0;
                }
            } else if ins_change && self.channels[c].on {
                // instrument change without note: keep the note, swap the sample
                let n = (self.channels[c].note + 1.0) as u8;
                if let Some(s) = self.select_sample(c, n) {
                    self.channels[c].smp = Some(s);
                    self.channels[c].svol = self.m.samples[s].vol as f64;
                }
            }
            // effect
            let fxt = e.fxt;
            let mut fxp = e.fxp;
            if fxp == 0 && fxt != 0 {
                fxp = self.channels[c].mem[fxt as usize];
            } else if fxp != 0 {
                self.channels[c].mem[fxt as usize] = fxp;
            }
            self.channels[c].fxt = fxt;
            self.channels[c].fxp = fxp;
            self.effect_tick0(c, fxt, fxp);
        }
    }

    fn is_it_special(&self, fxt: u8, fxp: u8, sub: u8) -> bool {
        matches!(self.m.format, Format::It | Format::S3m) && (fxt == 19 || fxt == 255) && (fxp >> 4) == sub
    }

    fn apply_vol_column(&mut self, c: usize, v: u8) {
        let ch = &mut self.channels[c];
        match self.m.format {
            Format::Xm => match v {
                0x10..=0x50 => ch.vol = (v - 0x10) as f64,
                0x60..=0x6f => {
                    let d = (v & 15) as f64;
                    ch.vol = (ch.vol - d).max(0.0);
                }
                0x70..=0x7f => {
                    let d = (v & 15) as f64;
                    ch.vol = (ch.vol + d).min(64.0);
                }
                0x80..=0x8f => ch.vol = (ch.vol - (v & 15) as f64).max(0.0),
                0x90..=0x9f => ch.vol = (ch.vol + (v & 15) as f64).min(64.0),
                0xa0..=0xaf => ch.vib_speed = (v & 15) as f64,
                0xb0..=0xbf => ch.vib_depth = (v & 15) as f64,
                0xc0..=0xcf => ch.pan = ((v & 15) as f64) * 17.0,
                0xd0..=0xdf => ch.pan = (ch.pan - (v & 15) as f64 * 4.0).max(0.0),
                0xe0..=0xef => ch.pan = (ch.pan + (v & 15) as f64 * 4.0).min(255.0),
                0xf0..=0xff => ch.porta_speed = (v & 15) as f64,
                _ => {}
            },
            _ => {
                if v <= 64 {
                    ch.vol = v as f64;
                }
            }
        }
    }

    fn effect_tick0(&mut self, c: usize, fxt: u8, fxp: u8) {
        match self.m.format {
            Format::Mod | Format::Xm => self.mod_effect0(c, fxt, fxp),
            Format::S3m | Format::It => self.stm_effect0(c, fxt, fxp),
        }
    }

    fn mod_effect0(&mut self, c: usize, fxt: u8, fxp: u8) {
        let ch = &mut self.channels[c];
        match fxt {
            0x03 => {
                ch.porta_speed = fxp as f64;
            }
            0x04 => {
                if fxp >> 4 != 0 {
                    ch.vib_speed = (fxp >> 4) as f64;
                }
                if fxp & 15 != 0 {
                    ch.vib_depth = (fxp & 15) as f64;
                }
            }
            0x07 => {
                if fxp >> 4 != 0 {
                    ch.trem_speed = (fxp >> 4) as f64;
                }
                if fxp & 15 != 0 {
                    ch.trem_depth = (fxp & 15) as f64;
                }
            }
            0x08 => {
                if self.m.format == Format::Mod {
                    ch.pan = fxp as f64;
                }
            }
            0x09 => {
                if fxp != 0 {
                    ch.offset_mem = fxp;
                }
                let len = ch.smp.and_then(|s| self.m.samples.get(s)).map(|s| s.len).unwrap_or(0);
                ch.pos = (ch.offset_mem as usize * 256).min(len) as f64;
            }
            0x0a => {
                if fxp != 0 {
                    ch.vol_mem = fxp;
                }
            }
            0x0b => {
                self.jump = Some(fxp as usize);
                self.break_row = Some(0);
            }
            0x0c => {
                ch.vol = fxp.min(64) as f64;
            }
            0x0d => {
                let brk = ((fxp >> 4) * 10 + (fxp & 15)) as usize;
                self.break_row = Some(brk);
            }
            0x0e => match fxp >> 4 {
                0x6 => {
                    if fxp & 15 == 0 {
                        ch.loop_row = self.row;
                    } else if ch.loop_count == 0 {
                        ch.loop_count = (fxp & 15) as usize;
                        self.break_row = Some(ch.loop_row);
                        self.row_loop_jump = true;
                        self.jump = Some(self.pos);
                    } else {
                        ch.loop_count -= 1;
                        if ch.loop_count > 0 {
                            self.break_row = Some(ch.loop_row);
                            self.row_loop_jump = true;
                            self.jump = Some(self.pos);
                        }
                    }
                }
                0x8 => {
                    // XM E8x set pan (C FX_SETPAN): clears surround and rpv.
                    ch.pan = (((fxp & 15) * 17) as f64).min(255.0);
                    ch.surround = false;
                    ch.rpv = 0;
                }
                0x9 => ch.retrig = fxp & 15,
                0xa => ch.vol = (ch.vol + (fxp & 15) as f64).min(64.0),
                0xb => ch.vol = (ch.vol - (fxp & 15) as f64).max(0.0),
                0xc => ch.cut_tick = (fxp & 15) as i32,
                0xd => {}
                0xe => self.pattern_delay = (fxp & 15) as usize,
                0xf => {
                    if self.tick == 0 {
                        ch.retrig_count = 0;
                    }
                }
                _ => {}
            },
            0x0f => {
                if fxp == 0 {
                    // do nothing
                } else if fxp < 0x20 {
                    self.speed = fxp.max(1) as usize;
                } else {
                    self.bpm = fxp.max(1) as usize;
                }
            }
            0x10..=0x22 if self.m.format == Format::Xm => match fxt {
                0x10 => self.gvol = (self.gvol + (fxp >> 4) as f64 - (fxp & 15) as f64).clamp(0.0, 64.0),
                0x11 => self.gvol = (fxp as f64).min(64.0),
                0x14 => ch.vol = (ch.vol - (fxp >> 4) as f64).max(0.0), // Kxx key off handled below
                0x19 => ch.pan = (ch.pan + (fxp >> 4) as f64 - (fxp & 15) as f64).clamp(0.0, 255.0),
                0x1b => ch.retrig = fxp & 15,
                0x1d => ch.pan = (ch.pan + (fxp >> 4) as f64).min(255.0),
                _ => {}
            },
            _ => {}
        }
    }

    fn stm_effect0(&mut self, c: usize, fxt: u8, fxp: u8) {
        // IT '/' smooth macro (FX_MACROSMOOTH, effects.c): only while the
        // current macro value is still a parameterized (SFx) value (<0x80).
        if fxt == b'/' {
            if self.m.format == Format::It && self.speed > 0 && self.channels[c].macro_val < 0x80 {
                let ch = &mut self.channels[c];
                ch.macro_exec = true;
                ch.macro_target = fxp as f32;
                let speed = self.speed as f32;
                ch.macro_slide = (fxp as f32 - ch.macro_val) / speed;
            }
            return;
        }
        let ch = &mut self.channels[c];
        let letter = match fxt {
            1..=26 => fxt,
            255 => 19,
            _ => 0,
        };
        match letter {
            // A speed
            1 => {
                self.speed = (fxp & 0x1f).max(1) as usize;
            }
            // B jump
            2 => {
                self.jump = Some(fxp as usize);
                self.break_row = Some(0);
            }
            // C break
            3 => {
                self.break_row = Some(fxp as usize);
            }
            // D volume slide (memory)
            4 => {
                if fxp != 0 {
                    ch.vol_mem = fxp;
                }
            }
            // E porta down, F porta up
            5 | 6 => {
                if fxp != 0 {
                    ch.porta_mem = fxp;
                }
            }
            // G tone porta
            7 => {
                if fxp != 0 {
                    ch.porta_speed = fxp as f64;
                }
            }
            // H vibrato
            8 => {
                if fxp >> 4 != 0 {
                    ch.vib_speed = (fxp >> 4) as f64;
                }
                if fxp & 15 != 0 {
                    ch.vib_depth = (fxp & 15) as f64;
                }
            }
            // L tone porta + volume slide
            12 => {
                if fxp != 0 {
                    ch.vol_mem = fxp;
                }
            }
            // M channel volume, N channel volume slide
            13 => ch.cvol = fxp.min(64) as f64,
            14 => {
                if fxp != 0 {
                    ch.vol_mem = fxp;
                }
            }
            // O sample offset
            15 => {
                if fxp != 0 {
                    ch.offset_mem = fxp;
                }
                let len = ch.smp.and_then(|s| self.m.samples.get(s)).map(|s| s.len).unwrap_or(0);
                ch.pos = (ch.offset_mem as usize * 256).min(len) as f64;
            }
            // Q retrig
            17 => {
                ch.retrig = fxp & 15;
            }
            // Zxx fixed/parameterized macro (FX_MACRO, effects.c)
            26 => {
                if self.m.format == Format::It {
                    ch.macro_exec = true;
                    ch.macro_val = fxp as f32;
                    ch.macro_slide = 0.0;
                }
            }
            // Y panbrello
            25 => {
                if fxp >> 4 != 0 {
                    ch.panb_speed = (fxp >> 4) as f64;
                }
                if fxp & 15 != 0 {
                    ch.panb_depth = (fxp & 15) as f64;
                }
            }
            // R tremolo
            18 => {
                if fxp >> 4 != 0 {
                    ch.trem_speed = (fxp >> 4) as f64;
                }
                if fxp & 15 != 0 {
                    ch.trem_depth = (fxp & 15) as f64;
                }
            }
            // S special
            19 => match fxp >> 4 {
                0x3 => ch.vib_wave = fxp & 15,
                0x4 => ch.trem_wave = fxp & 15,
                // S8x set pan (C FX_SETPAN): also clears surround and rpv.
                0x8 => {
                    ch.pan = ((fxp & 15) * 17) as f64;
                    ch.surround = false;
                    ch.rpv = 0;
                }
                // S9x surround (C it_load: only l=0/1 reach FX_SURROUND).
                0x9 => match fxp & 15 {
                    0 => ch.surround = false,
                    1 => ch.surround = true,
                    _ => {}
                },
                0xb => {
                    if fxp & 15 == 0 {
                        ch.loop_row = self.row;
                    } else if ch.loop_count == 0 {
                        ch.loop_count = (fxp & 15) as usize;
                        self.break_row = Some(ch.loop_row);
                        self.row_loop_jump = true;
                        self.jump = Some(self.pos);
                    } else {
                        ch.loop_count -= 1;
                        if ch.loop_count > 0 {
                            self.break_row = Some(ch.loop_row);
                            self.row_loop_jump = true;
                            self.jump = Some(self.pos);
                        }
                    }
                }
                0xc => ch.cut_tick = (fxp & 15) as i32,
                0xd => {}
                0xe => self.pattern_delay = (fxp & 15) as usize,
                // SFx set active parameterized macro (FX_MACRO_SET)
                0xf => {
                    if self.m.format == Format::It {
                        ch.macro_active = fxp & 15;
                    }
                }
                _ => {}
            },
            // T tempo
            20 => {
                if fxp >= 0x20 {
                    self.bpm = fxp as usize;
                }
            }
            // V global volume
            22 => self.gvol = (fxp.min(64)) as f64,
            // X pan (C FX_SETPAN; S3M XA4 is surround per s3m_load.c — there
            // FX_SURROUND sets surround only, leaving pan and rpv alone).
            24 => {
                if self.m.format == Format::S3m && fxp == 0xa4 {
                    ch.surround = true;
                } else {
                    ch.pan = fxp as f64;
                    ch.surround = false;
                    ch.rpv = 0;
                }
            }
            _ => {}
        }
    }

    fn update_channel(&mut self, c: usize) {
        let tick = self.tick;
        let fxt = self.channels[c].fxt;
        let fxp = self.channels[c].fxp;
        // delayed note
        if self.channels[c].delay_tick >= 0 && tick as i32 == self.channels[c].delay_tick {
            if let Some((n, ins)) = self.channels[c].pending.take() {
                self.trigger(c, n, ins.is_some());
            }
            self.channels[c].delay_tick = -1;
        }
        // C play_channel: IT MIDI macros update before process_frequency,
        // regardless of the current voice state, so the filter install in
        // update_filter below sees this frame's macro effect.
        self.update_midi_macro(c);
        // retrigger
        let rt = self.channels[c].retrig as usize;
        if rt > 0 && tick > 0 && tick % rt == 0 {
            let n = (self.channels[c].note + 1.0) as u8;
            if self.channels[c].on {
                self.trigger(c, n, false);
            }
        }
        // note cut
        if self.channels[c].cut_tick >= 0 && tick as i32 == self.channels[c].cut_tick {
            self.channels[c].on = false;
            self.channels[c].cut_tick = -1;
        }

        match self.m.format {
            Format::Mod | Format::Xm => self.mod_effect_tick(c, fxt, fxp, tick),
            Format::S3m | Format::It => self.stm_effect_tick(c, fxt, fxp, tick),
        }

        self.update_envelope(c);
        self.update_filter(c);
        self.update_macro_state(c);

        // compute mixer step
        let Some(s) = self.channels[c].smp else { return };
        let smp = &self.m.samples[s];
        let pitch_env = if self.m.instruments.get(self.channels[c].ins).map(|i| i.fei.flg & ENV_FLT == 0).unwrap_or(false) { self.channels[c].env_frq / 100.0 } else { 0.0 };
        let per = self.mix_period(self.channels[c].period + self.channels[c].vib_delta)
            * 2f64.powf(-(self.channels[c].mix_arp + pitch_env) / 12.0);
        self.channels[c].step = period_to_step(smp.c5spd as f64, per.max(0.25), self.rate as f64);
        if self.channels[c].step <= 0.0 || !self.channels[c].step.is_finite() {
            self.channels[c].on = false;
        }
    }

    fn mod_effect_tick(&mut self, c: usize, fxt: u8, fxp: u8, tick: usize) {
        let ch = &mut self.channels[c];
        match fxt {
            0 => {
                if fxp != 0 && tick > 0 {
                    let vals = [0u8, fxp >> 4, fxp & 15];
                    ch.mix_arp = vals[(tick % 3) as usize] as f64;
                }
            }
            1 => ch.period -= fxp as f64,
            2 => ch.period += fxp as f64,
            3 => {
                if ch.period < ch.target {
                    ch.period = (ch.period + ch.porta_speed).min(ch.target);
                } else if ch.period > ch.target {
                    ch.period = (ch.period - ch.porta_speed).max(ch.target);
                }
            }
            4 => {
                ch.vib_pos += ch.vib_speed / 64.0;
                ch.vib_delta = wave(ch.vib_wave, ch.vib_pos) * ch.vib_depth;
            }
            5 | 6 => {
                if fxt == 5 {
                    if ch.period < ch.target {
                        ch.period = (ch.period + ch.porta_speed).min(ch.target);
                    } else if ch.period > ch.target {
                        ch.period = (ch.period - ch.porta_speed).max(ch.target);
                    }
                } else {
                    ch.vib_pos += ch.vib_speed / 64.0;
                    ch.vib_delta = wave(ch.vib_wave, ch.vib_pos) * ch.vib_depth;
                }
                vol_slide(ch, if fxp == 0 { ch.vol_mem } else { fxp });
            }
            7 => {
                ch.trem_pos += ch.trem_speed / 64.0;
                ch.trem_delta = wave(ch.trem_wave, ch.trem_pos) * ch.trem_depth;
            }
            0xa => vol_slide(ch, if fxp == 0 { ch.vol_mem } else { fxp }),
            0x1e => {
                if fxp != 0 {
                    let x = (fxp >> 4) as usize + 1;
                    let y = (fxp & 15) as usize + 1;
                    ch.tremor_on = tick % (x + y) < x;
                }
            }
            _ => {}
        }
    }

    fn stm_effect_tick(&mut self, c: usize, fxt: u8, fxp: u8, tick: usize) {
        if tick == 0 {
            if fxt == 10 {
                // J arpeggio
            }
            return;
        }
        let letter = match fxt {
            1..=26 => fxt,
            255 => 19,
            _ => 0,
        };
        let ch = &mut self.channels[c];
        match letter {
            4 => vol_slide(ch, if fxp == 0 { ch.vol_mem } else { fxp }),
            5 => ch.period += fxp as f64 * 4.0,
            6 => ch.period -= fxp as f64 * 4.0,
            7 => {
                if ch.period < ch.target {
                    ch.period = (ch.period + ch.porta_speed.min(4.0)).min(ch.target);
                } else if ch.period > ch.target {
                    ch.period = (ch.period - ch.porta_speed.min(4.0)).max(ch.target);
                }
            }
            8 => {
                ch.vib_pos += ch.vib_speed / 64.0;
                ch.period += wave(ch.vib_wave, ch.vib_pos) * ch.vib_depth;
            }
            10 => {
                let vals = [0u8, fxp >> 4, fxp & 15];
                ch.mix_arp = vals[(tick % 3) as usize] as f64;
            }
            14 => {
                let p = if fxp == 0 { ch.vol_mem } else { fxp };
                ch.cvol = (ch.cvol + (p >> 4) as f64 - (p & 15) as f64).clamp(0.0, 64.0);
            }
            23 => {
                let p = if fxp == 0 { ch.vol_mem } else { fxp };
                self.gvol = (self.gvol + (p >> 4) as f64 - (p & 15) as f64).clamp(0.0, 64.0);
            }
            9 => {
                if fxp != 0 {
                    let x = (fxp >> 4) as usize + 1;
                    let y = (fxp & 15) as usize + 1;
                    ch.tremor_on = tick % (x + y) < x;
                }
            }
            11 => vol_slide(ch, if fxp == 0 { ch.vol_mem } else { fxp }),
            12 => {
                if ch.period < ch.target {
                    ch.period = (ch.period + ch.porta_speed.min(4.0)).min(ch.target);
                } else if ch.period > ch.target {
                    ch.period = (ch.period - ch.porta_speed.min(4.0)).max(ch.target);
                }
                vol_slide(ch, if fxp == 0 { ch.vol_mem } else { fxp });
            }
            18 => {
                ch.trem_pos += ch.trem_speed / 64.0;
                ch.trem_delta = wave(ch.trem_wave, ch.trem_pos) * ch.trem_depth;
            }
            25 => {
                ch.panb_pos += ch.panb_speed / 64.0;
                ch.panb_delta = wave(ch.panb_wave, ch.panb_pos) * ch.panb_depth;
            }
            _ => {}
        }
    }

    fn update_envelope(&mut self, c: usize) {
        let key_on = self.channels[c].key_on;
        let fade = self.channels[c].fadeout;
        let rls = self.m.instruments.get(self.channels[c].ins).map(|i| i.rls).unwrap_or(0) as f64;
        let env = self.m.instruments.get(self.channels[c].ins).map(|i| i.aei).unwrap_or_default();
        let pei = self.m.instruments.get(self.channels[c].ins).map(|i| i.pei).unwrap_or_default();
        let fei = self.m.instruments.get(self.channels[c].ins).map(|i| i.fei).unwrap_or_default();

        let fadeout = if !key_on && fade > 0.0 { (fade - rls.max(1.0)).max(0.0) } else { fade };
        let (env_pos, env_value) = step_env(&env, self.channels[c].env_pos, key_on);
        let (pan_pos, pan_value) = step_env(&pei, self.channels[c].env_pos_pan, key_on);
        let (frq_pos, frq_value) = step_env(&fei, self.channels[c].env_pos_frq, key_on);
        // C get_envelope defaults (player.c): volume 64, pan 32, frequency 0,
        // returned when the envelope is off or has no points. step_env yields
        // 64 in both cases, which is only right for the volume envelope.
        let pan_value = if pei.flg & ENV_ON == 0 || pei.npt == 0 { 32.0 } else { pan_value };
        let frq_value = if fei.flg & ENV_ON == 0 || fei.npt == 0 { 0.0 } else { frq_value };
        let ch = &mut self.channels[c];
        ch.fadeout = fadeout;
        ch.env_pos = env_pos;
        ch.env_value = env_value;
        ch.env_pos_pan = pan_pos;
        ch.env_pan = pan_value;
        ch.env_pos_frq = frq_pos;
        ch.env_frq = frq_value;
    }

    /// C process_frequency filter section (player.c, IT only via
    /// QUIRK_FILTER): a filter-type frequency envelope scales the cutoff
    /// (`cutoff * envelope >> 8`, envelope values >= 0xfe are ignored so
    /// the last value sticks), and new coefficients are installed only
    /// when `cutoff < 0xfe || resonance > 0 || can_disable` — the last
    /// clause lets a fresh note turn the filter off at cutoff 127/res 0
    /// (OpenMPT filter-reset.it), after which can_disable clears.
    fn update_filter(&mut self, c: usize) {
        if self.m.format != Format::It {
            return;
        }
        let fei = self.m.instruments.get(self.channels[c].ins).map(|i| i.fei).unwrap_or_default();
        // C gates on `f_idx >= 0`; Rust tracks no envelope index, so an
        // enabled, point-bearing filter envelope is the available proxy.
        let is_filter_env = fei.flg & ENV_FLT != 0 && fei.flg & ENV_ON != 0 && fei.npt > 0;
        let rate = self.rate;
        let (cutoff, res) = {
            let ch = &mut self.channels[c];
            if is_filter_env {
                let frq_envelope = ch.env_frq as i32;
                if frq_envelope < 0xfe {
                    ch.filt_env = frq_envelope;
                }
            }
            let mut cutoff = if is_filter_env {
                ch.filt_cutoff * ch.filt_env >> 8
            } else {
                ch.filt_cutoff
            };
            if cutoff > 0xff {
                cutoff = 0xff;
            }
            (cutoff, ch.filt_res)
        };
        let ch = &mut self.channels[c];
        if cutoff < 0xfe || res > 0 || ch.filt_can_disable {
            let (a0, b0, b1) = filter_coeffs(rate, cutoff, res);
            ch.filt.a0 = a0;
            ch.filt.b0 = b0;
            ch.filt.b1 = b1;
            ch.filt_virt_cutoff = cutoff;
            ch.filt_virt_res = res;
            ch.filt_can_disable = false;
        }
    }

    pub fn play_frame(&mut self) -> i32 {
        if self.tick == 0 {
            self.jump = None;
            self.break_row = None;
            self.pattern_delay = 0;
            self.process_row();
        }
        if self.pattern_delay > self.pattern_delay_left {
            self.pattern_delay_left = self.pattern_delay;
        }
        let n = self.tick_samples();
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        let chn = self.channels.len();
        for c in 0..chn {
            self.update_channel(c);
            self.mix_channel_out(c, &mut l, &mut r);
        }
        let mut buf = Vec::new();
        to_i16(&l, &r, &mut buf);
        self.buffer = buf;
        self.total_time += n as f64 / self.rate as f64;

        self.tick += 1;
        if self.tick >= self.speed * (self.pattern_delay_left + 1) {
            self.tick = 0;
            self.pattern_delay_left = 0;
            self.next_row();
        }
        0
    }

    fn mix_channel_out(&mut self, c: usize, l: &mut [f32], r: &mut [f32]) {
        let ch = &self.channels[c];
        if !ch.on {
            return;
        }
        let Some(si) = ch.smp else { return };
        let Some(smp) = self.m.samples.get(si) else { return };
        let inst_vol = self.m.instruments.get(ch.ins).map(|i| i.vol).unwrap_or(64);
        let gv = if self.m.gvolbase > 0 { self.gvol / self.m.gvolbase as f64 } else { 1.0 };
        let trem = ch.trem_delta;
        let gate = if ch.tremor_on { 1.0 } else { 0.0 };
        let v = ((ch.svol + trem).clamp(0.0, 64.0) / 64.0)
            * (ch.vol / 64.0)
            * (ch.cvol / 64.0)
            * ins_vol_factor(inst_vol, ch.gvl, self.m.format == Format::It)
            * gv
            * (self.master_vol as f64 / 100.0)
            * (self.channel_vol[c] as f64 / 100.0)
            * amp_factor(self.amp)
            * vol_swing_factor(ch.rvv, self.m.format == Format::It)
            * (ch.env_value / 64.0)
            * (ch.fadeout / 65536.0)
            * gate;
        // C process_pan (player.c): finalpan is clamped to 0..255, then the
        // deviation from centre is scaled by mix/100 — mix never touches volume.
        let raw_pan = final_pan_raw(ch.pan, ch.panb_delta, ch.env_pan, ch.rpv, self.m.format == Format::It);
        let (left, right) = pan_gains(v, raw_pan, self.mix, ch.surround, self.mono);
        let mut pos = ch.pos;
        let mut dir = ch.dir;
        let mut ac = ch.ac;
        let ac_in = if ch.ac_pending { ac } else { (0.0, 0.0) };
        let mut filt = ch.filt;
        // C: QUIRK_FILTER is IT-only (QUIRKS_IT); the mixer then bypasses
        // the filter when the virtual voice's cutoff >= 0xfe, res == 0.
        let use_filt = self.m.format == Format::It && filter_active(ch.filt_virt_cutoff, ch.filt_virt_res);
        let filt_opt = if use_filt { Some(&mut filt) } else { None };
        mix_channel(smp, &mut pos, ch.step, &mut dir, left, right, ch.old_left, ch.old_right, l, r, self.interp, filt_opt, ac_in, &mut ac);
        self.channels[c].pos = pos;
        self.channels[c].dir = dir;
        self.channels[c].old_left = left;
        self.channels[c].old_right = right;
        self.channels[c].ac = ac;
        self.channels[c].ac_pending = false;
        if use_filt { self.channels[c].filt = filt; }
        if pos >= smp.len as f64 && smp.flg & SMP_LOOP == 0 {
            self.channels[c].on = false;
        }
    }

    fn next_row(&mut self) {
        let rows = self.rows();
        if let Some(j) = self.jump.take() {
            let brk = self.break_row.take().unwrap_or(0);
            if j < self.m.len {
                if self.visited.contains(&j) && !self.row_loop_jump {
                    self.loop_count += 1;
                }
                self.row_loop_jump = false;
                self.visited.insert(j);
                self.pos = j;
                self.row = brk;
                return;
            }
        }
        if let Some(brk) = self.break_row.take() {
            self.pos += 1;
            self.row = brk;
        } else {
            self.row += 1;
        }
        if self.row >= rows {
            self.row = 0;
            self.pos += 1;
        }
        if self.pos >= self.m.len {
            self.loop_count += 1;
            self.pos = self.m.rst.min(self.m.len.saturating_sub(1));
            self.row = 0;
        }
        let pat = self.pattern();
        if self.m.patterns.get(pat).is_none() {
            self.loop_count += 1;
            self.pos = 0;
            self.row = 0;
        }
    }

    pub fn frame_info(&self) -> FrameInfo {
        FrameInfo {
            pos: self.pos,
            row: self.row,
            frame: self.tick,
            speed: self.speed,
            bpm: self.bpm,
            loop_count: self.loop_count,
            buffer: self.buffer.clone(),
            buffer_size: self.buffer.len() * 2,
            total_time: self.total_time,
        }
    }

    pub fn seek(&mut self, pos: usize) {
        self.pos = pos.min(self.m.len.saturating_sub(1));
        self.row = 0;
        self.tick = 0;
        self.visited.clear();
        self.visited.insert(self.pos);
        for c in &mut self.channels {
            *c = Channel::default();
        }
    }
}

fn step_env(e: &Envelope, pos: f64, key_on: bool) -> (f64, f64) {
    if e.flg & ENV_ON == 0 || e.npt == 0 {
        return (pos, 64.0);
    }
    if key_on && e.flg & ENV_SUS != 0 {
        let sus = e.sus.min(e.npt - 1);
        if pos as i16 == e.data[sus].0 {
            return (pos, e.data[sus].1 as f64);
        }
    }
    let mut p = pos + 1.0;
    if e.flg & ENV_LOOP != 0 && e.lpe > e.lps && p >= e.data[e.lpe.min(e.npt - 1)].0 as f64 {
        p = e.data[e.lps.min(e.npt - 1)].0 as f64;
    }
    (p, env_at(e, p))
}

fn vol_slide(ch: &mut Channel, p: u8) {
    let up = (p >> 4) as f64;
    let down = (p & 15) as f64;
    ch.vol = (ch.vol + up - down).clamp(0.0, 64.0);
}

fn wave(w: u8, pos: f64) -> f64 {
    let p = pos.rem_euclid(1.0);
    match w & 3 {
        0 => (p * std::f64::consts::TAU).sin(),
        1 => {
            // ramp down
            1.0 - 2.0 * p
        }
        2 => {
            // square
            if p < 0.5 { 1.0 } else { -1.0 }
        }
        _ => {
            // random-ish deterministic
            let x = (pos * 1000.0) as u64;
            ((x.wrapping_mul(1103515245).wrapping_add(12345) >> 16) & 0x7fff) as f64 / 16384.0 - 1.0
        }
    }
}

/// C downmix amplification (mixer.c downmix_int_16bit): shift is
/// DOWNMIX_SHIFT-amp, so each amp step doubles the output relative to the
/// amp=1 default the *0.25 pan compression was derived against.
fn amp_factor(amp: i32) -> f64 {
    (2.0f64).powi(amp - 1)
}

/// C process_volume INSVOL factor (player.c:1103), IT only (QUIRK_INSVOL,
/// set solely by it_load.c): `(finalvol * instrument->vol * xc->gvl) >> 12`.
/// Other formats skip it entirely (load_helpers then forces vol/gvl to
/// volbase, which would be a no-op factor anyway).
fn ins_vol_factor(inst_vol: i32, gvl: i32, is_it: bool) -> f64 {
    if is_it {
        inst_vol as f64 * gvl as f64 / 4096.0
    } else {
        1.0
    }
}

/// C process_volume (player.c), IT only:
/// `finalvol = volume * (100 - rvv) / 100` before tremolo.
fn vol_swing_factor(rvv: i32, is_it: bool) -> f64 {
    if is_it {
        (100 - rvv) as f64 / 100.0
    } else {
        1.0
    }
}

/// C `libxmp_random_step_xorshift32` (rng.c).
fn rng_step(mut state: u32) -> u32 {
    if state == 0 {
        state = 1;
    }
    state ^= state << 13;
    state ^= state >> 17;
    state << 5
}

/// C `libxmp_init_random` seed: `time(NULL)` seconds.
fn rng_seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(1)
}

/// C process_pan tail (player.c): clamp the absolute pan to 0..255, then
/// scale its deviation from centre (0x80) by mix/100.
fn final_pan_deviation(raw_pan: f64, mix: i32) -> f64 {
    (raw_pan.clamp(0.0, 255.0) - 128.0) * mix as f64 / 100.0
}

/// C process_pan raw sum (player.c): channel pan + panbrello + pan-envelope
/// term, plus `rpv * 4` for IT modules only (before the 0..255 clamp).
fn final_pan_raw(pan: f64, panb_delta: f64, env_pan: f64, rpv: i32, is_it: bool) -> f64 {
    pan + panb_delta
        + pan_env_term(env_pan, pan)
        + if is_it { rpv as f64 * 4.0 } else { 0.0 }
}

/// Per-channel gains from C process_pan + the mixer pan law.
///
/// Gain chain at defaults: finalvol=1024, vol_l = vol*(0x80-pan) passed as
/// vol_l>>8 into smix, downmix shifts >>11 (DOWNMIX_SHIFT-amp, amp=1), i.e.
/// per-channel (128∓pan)/512 of the i16 sample; v is the same product of
/// ratios, so the pan factor is (128∓dev)/128 * 0.25. Surround (PAN_SURROUND,
/// mixer.c): vol_l = vol*0x80, vol_r = -vol*0x80 → ±v*0.25. Mono output
/// (XMP_FORMAT_MONO): deviation forced to 0, equal gains.
fn pan_gains(v: f64, raw_pan: f64, mix: i32, surround: bool, mono: bool) -> (f32, f32) {
    if surround {
        let g = (v * 0.25) as f32;
        return (g, -g);
    }
    let dev = if mono { 0.0 } else { final_pan_deviation(raw_pan, mix) };
    (
        ((v * (128.0 - dev) / 128.0) * 0.25) as f32,
        ((v * (128.0 + dev) / 128.0) * 0.25) as f32,
    )
}

/// C process_pan envelope term (player.c):
/// `(pan_envelope - 32) * (128 - abs(pan.val - 128)) / 32` — the envelope's
/// leverage is full (×4) at centre pan and vanishes at hard left/right.
/// Takes the absolute channel pan (`pan.val`, 0..255), not the final pan.
fn pan_env_term(env_pan: f64, pan: f64) -> f64 {
    (env_pan - 32.0) * (128.0 - (pan - 128.0).abs()) / 32.0
}

fn env_at(e: &Envelope, pos: f64) -> f64 {
    if e.npt == 0 {
        return 64.0;
    }
    let x = pos as i16;
    let mut prev = e.data[0];
    for i in 0..e.npt {
        let cur = e.data[i];
        if cur.0 as f64 >= pos {
            if i == 0 || cur.0 == prev.0 {
                return cur.1 as f64;
            }
            let t = (pos - prev.0 as f64) / (cur.0 - prev.0) as f64;
            return prev.1 as f64 + (cur.1 - prev.1) as f64 * t;
        }
        prev = cur;
    }
    let _ = x;
    e.data[e.npt - 1].1 as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_with(ins: Instrument) -> Player {
        let mut m = Module::default();
        m.chn = 1;
        m.instruments = vec![ins];
        Player::new(m, 44100, Interp::Linear, 100)
    }

    fn envelope(flg: u32, points: &[(i16, i16)]) -> Envelope {
        let mut e = Envelope::default();
        e.flg = flg;
        e.npt = points.len();
        for (i, p) in points.iter().enumerate() {
            e.data[i] = *p;
        }
        e
    }

    /// C `get_envelope(env, x, def)` (player.c:90) defaults: volume 64,
    /// pan 32, frequency 0 — returned when the envelope is off or point-less.
    /// The frequency default matters: 32 here would pitch every note up by
    /// 32/100 semitones (the pitch envelope feeds `frq_envelope * 128` into a
    /// 12800-per-octave bend, player.c process_frequency).
    #[test]
    fn envelope_defaults_match_c_get_envelope() {
        // Off envelopes (all flags clear, no points — the MOD case).
        let p = player_with(Instrument::default());
        let mut p = p;
        p.update_envelope(0);
        assert_eq!(p.channels[0].env_value, 64.0);
        assert_eq!(p.channels[0].env_pan, 32.0);
        assert_eq!(p.channels[0].env_frq, 0.0);

        // On but point-less: same defaults (C: `env->npt <= 0` returns def).
        let mut ins = Instrument::default();
        ins.aei.flg = ENV_ON;
        ins.pei.flg = ENV_ON;
        ins.fei.flg = ENV_ON;
        let mut p = player_with(ins);
        p.update_envelope(0);
        assert_eq!(p.channels[0].env_value, 64.0);
        assert_eq!(p.channels[0].env_pan, 32.0);
        assert_eq!(p.channels[0].env_frq, 0.0);
    }

    /// C process_pan (player.c): `finalpan = (finalpan - 0x80) * mix / 100`
    /// after clamping to 0..255. Mix scales pan deviation only, never volume.
    #[test]
    fn mix_scales_pan_deviation_only() {
        assert_eq!(final_pan_deviation(128.0, 100), 0.0);
        assert_eq!(final_pan_deviation(255.0, 100), 127.0);
        assert_eq!(final_pan_deviation(0.0, 100), -128.0);
        assert_eq!(final_pan_deviation(255.0, 0), 0.0);
        assert_eq!(final_pan_deviation(255.0, 50), 63.5);
        assert_eq!(final_pan_deviation(0.0, 50), -64.0);
        // Clamp happens before scaling, as in C.
        assert_eq!(final_pan_deviation(300.0, 50), 63.5);
        assert_eq!(final_pan_deviation(-10.0, 50), -64.0);
    }

    /// C process_pan (player.c): `(pan_envelope - 32) * (128 - abs(pan.val - 128)) / 32`
    /// — envelope leverage ×4 at centre pan, vanishing at the extremes.
    #[test]
    fn pan_env_term_scales_with_channel_pan() {
        // Centre pan: full leverage, matching the old constant ×4.
        assert_eq!(pan_env_term(64.0, 128.0), 128.0);
        assert_eq!(pan_env_term(0.0, 128.0), -128.0);
        assert_eq!(pan_env_term(32.0, 128.0), 0.0);
        // Hard left: no leverage. Hard right (255): (128-127)/32 of the deviation.
        assert_eq!(pan_env_term(64.0, 0.0), 0.0);
        assert_eq!(pan_env_term(64.0, 255.0), 1.0);
        // Quarter positions halve the leverage.
        assert_eq!(pan_env_term(48.0, 192.0), 32.0);
        assert_eq!(pan_env_term(48.0, 64.0), 32.0);
        assert_eq!(pan_env_term(16.0, 192.0), -32.0);
    }

    /// C process_pan (player.c): IT adds `rpv * 4` before clamping.
    #[test]
    fn final_pan_raw_adds_rpv_for_it_only() {
        // Centre pan, env neutral (32): raw = pan + panb + 0 + rpv*4 (IT only).
        assert_eq!(final_pan_raw(128.0, 0.0, 32.0, 10, true), 168.0);
        assert_eq!(final_pan_raw(128.0, 0.0, 32.0, -32, true), 0.0);
        assert_eq!(final_pan_raw(128.0, 0.0, 32.0, 10, false), 128.0);
        assert_eq!(final_pan_raw(128.0, 0.0, 32.0, 0, true), 128.0);
    }

    /// C pan law (player.c process_pan + mixer.c PAN_SURROUND): surround
    /// ignores pan/mix/mono and negates the right gain; mono forces the
    /// deviation to 0 (equal gains); normal pan scales the deviation by mix.
    #[test]
    fn pan_gains_surround_mono_and_normal() {
        let v = 1.0;
        // Surround: ±v/4 regardless of raw pan, mix, or mono.
        assert_eq!(pan_gains(v, 255.0, 100, true, false), (0.25, -0.25));
        assert_eq!(pan_gains(v, 255.0, 0, true, true), (0.25, -0.25));
        // Mono: deviation 0 → equal centre gains.
        assert_eq!(pan_gains(v, 255.0, 100, false, true), (0.25, 0.25));
        assert_eq!(pan_gains(v, 0.0, 100, false, true), (0.25, 0.25));
        // Normal: hard right (deviation 127 at mix 100), hard left (-128).
        let (l, r) = pan_gains(v, 255.0, 100, false, false);
        assert!((l - 0.001953125).abs() < 1e-9 && (r - 0.498046875).abs() < 1e-9, "{l} {r}");
        let (l, r) = pan_gains(v, 128.0, 100, false, false);
        assert_eq!((l, r), (0.25, 0.25));
        // Mix 0 centres any pan.
        assert_eq!(pan_gains(v, 255.0, 0, false, false), (0.25, 0.25));
    }

    /// C rng.c: xorshift32 step (`s^=s<<13; s^=s>>17; s<<=5`, 0 treated as 1)
    /// and `(range * state) >> 32` draws.
    #[test]
    fn rng_step_matches_c_xorshift32() {
        assert_eq!(rng_step(1), 262_176);
        assert_eq!(rng_step(0), 262_176);
        let mut p = player_with(Instrument::default());
        p.rng_state = 123_456_789;
        for _ in 0..1000 {
            let d = p.get_random(65);
            assert!((0..65).contains(&d), "draw {d}");
        }
        assert_eq!(p.get_random(0), 0);
    }

    /// C process_volume (player.c), IT only: `volume * (100 - rvv) / 100`.
    #[test]
    fn vol_swing_factor_matches_c() {
        assert_eq!(vol_swing_factor(0, true), 1.0);
        assert_eq!(vol_swing_factor(25, true), 0.75);
        assert_eq!(vol_swing_factor(100, true), 0.0);
        assert_eq!(vol_swing_factor(25, false), 1.0);
        assert_eq!(vol_swing_factor(100, false), 1.0);
    }

    /// C read_event (IT): trigger draws volume swing `get_random(rv+1)` then
    /// pan swing `get_random(rp+1) - rp/2`; non-IT formats draw nothing.
    #[test]
    fn trigger_draws_it_volume_and_pan_swing() {
        let build = |format: Format| {
            let mut m = Module::default();
            m.format = format;
            m.chn = 1;
            let mut smp = Sample::default();
            smp.len = 128;
            smp.vol = 64;
            smp.data = vec![0; 128];
            m.samples = vec![smp];
            let mut ins = Instrument::default();
            ins.samples = vec![0];
            ins.map = [0; MAX_KEYS];
            ins.rvv = (32 << 8) | 50; // rp=32, rv=50
            m.instruments = vec![ins];
            let mut p = Player::new(m, 44100, Interp::Linear, 100);
            p.rng_state = 12345;
            p
        };

        let mut p = build(Format::It);
        p.trigger(0, 49, true);
        let (rvv1, rpv1) = (p.channels[0].rvv, p.channels[0].rpv);
        assert!((0..=50).contains(&rvv1), "rvv {rvv1}");
        assert!((-16..=16).contains(&rpv1), "rpv {rpv1}");

        // Same seed, same draws (C rng.c sequence).
        p.rng_state = 12345;
        p.trigger(0, 49, true);
        assert_eq!((p.channels[0].rvv, p.channels[0].rpv), (rvv1, rpv1));

        // Non-IT: no draws, both stay 0.
        let mut p = build(Format::Mod);
        p.trigger(0, 49, true);
        assert_eq!((p.channels[0].rvv, p.channels[0].rpv), (0, 0));
    }

    /// C downmix (mixer.c): shift DOWNMIX_SHIFT-amp, each step doubles output
    /// relative to the amp=1 default.
    #[test]
    fn amp_factor_doubles_per_step() {
        assert_eq!(amp_factor(0), 0.5);
        assert_eq!(amp_factor(1), 1.0);
        assert_eq!(amp_factor(2), 2.0);
        assert_eq!(amp_factor(3), 4.0);
        // Default at construction (C DEFAULT_AMPLIFY, mixer init at start).
        let p = Player::new(Module::default(), 44100, Interp::Linear, 100);
        assert_eq!(p.amp, 1);
    }

    /// C process_volume INSVOL (player.c:1103, QUIRK_INSVOL is IT-only):
    /// `(finalvol * instrument->vol * gvl) >> 12`; other formats skip it.
    #[test]
    fn ins_vol_factor_matches_c() {
        assert_eq!(ins_vol_factor(64, 64, true), 1.0);
        assert_eq!(ins_vol_factor(32, 64, true), 0.5);
        assert_eq!(ins_vol_factor(64, 32, true), 0.5);
        assert_eq!(ins_vol_factor(32, 32, true), 0.25);
        assert_eq!(ins_vol_factor(0, 64, true), 0.0);
        assert_eq!(ins_vol_factor(32, 32, false), 1.0);
        assert_eq!(ins_vol_factor(0, 0, false), 1.0);
    }

    /// C set_effect_defaults (read_event.c:128): trigger copies the sample's
    /// gvl into the channel.
    #[test]
    fn trigger_copies_sample_gvl() {
        let mut m = Module::default();
        m.format = Format::It;
        m.chn = 1;
        let mut smp = Sample::default();
        smp.len = 128;
        smp.vol = 64;
        smp.gvl = 48;
        smp.data = vec![0; 128];
        m.samples = vec![smp];
        let mut ins = Instrument::default();
        ins.samples = vec![0];
        ins.map = [0; MAX_KEYS];
        m.instruments = vec![ins];
        let mut p = Player::new(m, 44100, Interp::Linear, 100);
        p.trigger(0, 49, true);
        assert_eq!(p.channels[0].gvl, 48);
    }

    /// C init (player.c:757): channel surround comes from the loader flag.
    #[test]
    fn player_init_copies_channel_surround() {
        let mut m = Module::default();
        m.chn = 2;
        m.chan_surround[1] = true;
        let p = Player::new(m, 44100, Interp::Linear, 100);
        assert!(!p.channels[0].surround);
        assert!(p.channels[1].surround);
        assert!(!p.mono);
    }

    /// C init (player.c:730): mastervol starts at the loader channel volume;
    /// master_vol (XMP_PLAYER_VOLUME) defaults to 100 (player.c:1976).
    #[test]
    fn player_init_copies_channel_volume() {
        let mut m = Module::default();
        m.chn = 2;
        m.chan_vol[0] = 32;
        let p = Player::new(m, 44100, Interp::Linear, 100);
        assert_eq!(p.channels[0].cvol, 32.0);
        assert_eq!(p.channels[1].cvol, 64.0);
        assert_eq!(p.master_vol, 100);
    }

    #[test]
    fn active_envelopes_still_step() {
        let mut ins = Instrument::default();
        ins.fei = envelope(ENV_ON, &[(0, 0), (10, 100)]);
        ins.pei = envelope(ENV_ON, &[(0, 32), (10, 42)]);
        ins.aei = envelope(ENV_ON, &[(0, 64), (10, 54)]);
        let mut p = player_with(ins);
        p.update_envelope(0);
        // One tick in: pos advances to 1 and values interpolate (C update_envelope).
        assert_eq!(p.channels[0].env_pos_frq, 1.0);
        assert_eq!(p.channels[0].env_frq, 10.0);
        assert_eq!(p.channels[0].env_pan, 33.0);
        assert_eq!(p.channels[0].env_value, 63.0);
    }
}
