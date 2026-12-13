//! The tracker player: order/pattern flow, row/tick timing, effects,
//! envelopes and per-channel playback state. Ported from `src/player.c`,
//! `src/read_event.c` and `src/effects.c`.

use std::collections::HashSet;

use crate::mixer::{Interp, VoiceFilter, filter_coeffs, mix_channel, to_i16};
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
    filt_cutoff: i32,
    filt_res: i32,
    filt_env: i32,
    filt_can_disable: bool,
    filt: VoiceFilter,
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
            cvol: 64.0, surround: false, filt_cutoff: 255, filt_res: 0, filt_env: 256,
            filt_can_disable: false, filt: VoiceFilter::default(), ac: (0.0, 0.0), ac_pending: false,
            fade_fast: false, nna_override: None, dct_key: 0, dct_ins: 0,
            venv_pause: false, penv_pause: false, fenv_pause: false, macro_active: 0,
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
        };
        for c in 0..chn {
            p.channels[c].pan = p.m.chan_pan[c] as f64;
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
        let ch = &mut self.channels[c];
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
                0x8 => ch.pan = (((fxp & 15) * 17) as f64).min(255.0),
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
                0x8 => ch.pan = ((fxp & 15) * 17) as f64,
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
            // X pan
            24 => ch.pan = fxp as f64,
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
        let pan_value = if pei.flg & ENV_ON == 0 { 32.0 } else { pan_value };
        let frq_value = if fei.flg & ENV_ON == 0 { 32.0 } else { frq_value };
        let ch = &mut self.channels[c];
        ch.fadeout = fadeout;
        ch.env_pos = env_pos;
        ch.env_value = env_value;
        ch.env_pos_pan = pan_pos;
        ch.env_pan = pan_value;
        ch.env_pos_frq = frq_pos;
        ch.env_frq = frq_value;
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
        let inst_vol = self.m.instruments.get(ch.ins).map(|i| i.vol).unwrap_or(64) as f64;
        let gv = if self.m.gvolbase > 0 { self.gvol / self.m.gvolbase as f64 } else { 1.0 };
        let trem = ch.trem_delta;
        let gate = if ch.tremor_on { 1.0 } else { 0.0 };
        let v = ((ch.svol + trem).clamp(0.0, 64.0) / 64.0)
            * (ch.vol / 64.0)
            * (ch.cvol / 64.0)
            * (inst_vol / 64.0)
            * gv
            * (self.mix as f64 / 100.0)
            * (ch.env_value / 64.0)
            * (ch.fadeout / 65536.0)
            * gate;
        let p = (ch.pan + ch.panb_delta + (ch.env_pan - 32.0) * 4.0).clamp(0.0, 255.0) - 128.0;
        let left = (v * (128.0 - p) / 128.0) as f32 * 0.5;
        let right = (v * (128.0 + p) / 128.0) as f32 * 0.5;
        let mut pos = ch.pos;
        let mut dir = ch.dir;
        let mut ac = ch.ac;
        let ac_in = if ch.ac_pending { ac } else { (0.0, 0.0) };
        let mut filt = ch.filt;
        let use_filt = ch.filt_cutoff < 255 || ch.filt_res > 0;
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
