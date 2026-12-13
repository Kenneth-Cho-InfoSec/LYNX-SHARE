//! Sawer's engine: parameter laws (§3.3), voice allocation (§3.2), per-voice control (§3.4), the global LFO
//! (§3.6), the 6x voice renderers (§3.4.6-8) and the decimator / DC guard / FX order (§3.7, §3.9).
//! Port of `class Engine` and `struct Voice` in `src/core/Sawer.cpp`.

use super::fx::{fmax64, fmin64, Chorus, DcFilter, Delay, Phaser, Reverb};
use super::{clampf, fl, i32_, i32f, lcg, lcg_b, maxss, minss, powf32, u01, PARAM_COUNT, TABLE_SIZE};

pub const VOICE_COUNT: usize = 24;
pub const CHUNK_MAX: usize = 64;

#[derive(Clone, Copy)]
pub struct Voice {
    pub note: i32,
    pub uni_i: i32,
    pub uni_n: i32,
    pub drift: f32,
    pub vel: f32,
    pub x28: f32,
    pub grate: f32,
    pub gpos: f32,
    pub released: bool,
    pub counter: u32,
    pub rate: f32,
    pub rel_t: f64,
    pub t: f64,
    pub ph1: u32,
    pub inc1: u32,
    pub ph2: u32,
    pub inc2: u32,
    pub ph3: u32,
    pub inc3: u32,
    pub sub_ofs: u32,
    pub g_l: f32,
    pub g_r: f32,
    pub tg_l: f32,
    pub tg_r: f32,
    pub s1: f32,
    pub s2: f32,
    pub s3: f32,
    pub y: f32,
    pub yp: f32,
    pub fb: f32,
    pub cut: f32,
    pub cut_t: f32,
    pub res: f32,
    pub a_a: f32,
    pub a_d: f32,
    pub a_r: f32,
    pub a_s: f32,
    pub a_t: f32,
    pub a_c: f32,
    pub a_k: f32,
    pub f_a: f32,
    pub f_d: f32,
    pub f_r: f32,
    pub f_s: f32,
    pub f_t: f32,
    pub f_c: f32,
    pub f_k: f32,
    pub f_amt: f32,
    pub dr: f32,
    pub dr_s: f32,
    pub dr_cnt: i32,
    pub noise: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: -1,
            uni_i: 0,
            uni_n: 1,
            drift: 0.0,
            vel: 0.0,
            x28: 0.0,
            grate: 0.0,
            gpos: 0.0,
            released: false,
            counter: 0,
            rate: 44100.0,
            rel_t: -1.0,
            t: 0.0,
            ph1: 0,
            inc1: 0,
            ph2: 0,
            inc2: 0,
            ph3: 0,
            inc3: 0,
            sub_ofs: 0,
            g_l: 0.0,
            g_r: 0.0,
            tg_l: 0.0,
            tg_r: 0.0,
            s1: 0.0,
            s2: 0.0,
            s3: 0.0,
            y: 0.0,
            yp: 0.0,
            fb: 0.0,
            cut: 0.0,
            cut_t: 0.0,
            res: 0.0,
            a_a: 0.0,
            a_d: 0.0,
            a_r: 0.0,
            a_s: 0.0,
            a_t: 0.0,
            a_c: 0.0,
            a_k: 0.0,
            f_a: 0.0,
            f_d: 0.0,
            f_r: 0.0,
            f_s: 0.0,
            f_t: 0.0,
            f_c: 0.0,
            f_k: 0.0,
            f_amt: 0.0,
            dr: 0.0,
            dr_s: 0.0,
            dr_cnt: 0,
            noise: 0.0,
        }
    }
}

pub struct Engine {
    pub rng1: u32,
    pub rng2: u32,
    pub voices: [Voice; VOICE_COUNT + 1],
    pub list: [i32; VOICE_COUNT + 3],
    pub list_count: i32,
    pub fs: f64,
    pub tempo: f64,
    pub host_tl: [f32; 128],
    pub host_tr: [f32; 128],
    pub host_t: [f32; 128],
    pub saw: Vec<f32>,
    pub sq: Vec<f32>,
    pub pitch_ofs: f32,
    pub glide_t: f32,
    pub vel_curve: f32,
    pub pb_range: f32,
    pub drift_amt: f32,
    pub uni_detune: f32,
    pub uni_pan: f32,
    pub gain: f32,
    pub cc7: f32,
    pub cc10: f32,
    pub mpan: f32,
    pub pb: f32,
    pub sustain: f32,
    pub glide_mode: i32,
    pub poly: i32,
    pub max_voices: i32,
    pub npoly: i32,
    pub unison: i32,
    pub last_note: i32,
    pub octaver: bool,
    pub mono: bool,
    pub counter: u32,
    pub held: [i32; 128],
    pub vel_tab: [f32; 128],
    pub mg_l: f32,
    pub mg_r: f32,
    pub last_vel: f32,
    pub p: [f32; PARAM_COUNT],
    pub transp: f32,
    pub fine: f32,
    pub uni_shift: f32,
    pub a_att: f32,
    pub a_dec: f32,
    pub a_sus: f32,
    pub a_rel: f32,
    pub f_att: f32,
    pub f_dec: f32,
    pub f_sus: f32,
    pub f_rel: f32,
    pub f_amt: f32,
    pub sub_ph: f32,
    pub sub_harm: f32,
    pub sub_lvl: f32,
    pub sub_det: f32,
    pub sub_inv: f32,
    pub sync_frq: f32,
    pub noise_lvl: f32,
    pub cut_p: f32,
    pub res_p: f32,
    pub key_trk: f32,
    pub vel_trk: f32,
    pub f_mode: i32,
    pub eg_dest: i32,
    pub lfo_dest: i32,
    pub lfo_shape: i32,
    pub sub_retrig: bool,
    pub sub_square: bool,
    pub sync_on: bool,
    pub uni_retrig: bool,
    pub mix_w: [f32; 4],
    pub mix_t: [f32; 4],
    pub sub_mix: f32,
    pub lfo_ph: f64,
    pub lfo_speed: f64,
    pub lfo_sh: f32,
    pub lfo_val: f32,
    pub lfo_div: f32,
    pub lfo_amt: f32,
    pub lfo_att: f32,
    pub lfo_rel: f32,
    pub lfo_inv: bool,
    pub lfo_retrig: bool,
    pub lfo_sync: bool,
    pub mod_amt: [f32; 6],
    pub mod_dst: [i32; 6],
    pub mod_src: [i32; 6],
    pub chunk: i32,
    pub max_cut: f32,
    pub dec: [f32; 3],
    pub dst_l: [f32; 4],
    pub dst_r: [f32; 4],
    pub step_cnt: i32,
    pub dc: DcFilter,
    pub buf_l: [f32; CHUNK_MAX * 6],
    pub buf_r: [f32; CHUNK_MAX * 6],
    pub chorus: Chorus,
    pub phaser: Phaser,
    pub delay: Delay,
    pub reverb: Reverb,
    pub reverb_on: bool,
    pub fx_silent: i32,
    pub fx_idle: bool,
    pub playing: bool,
    pub songpos: f64,
    pub arp_on: bool,
    pub arp_stopped: bool,
    pub arp_toggle: bool,
    pub arp_pending: bool,
    pub arp_mode: i32,
    pub arp_range: i32,
    pub arp_count: i32,
    pub arp_idx: i32,
    pub arp_dir: i32,
    pub arp_div: f64,
    pub arp_swing: f64,
    pub arp_phase: f64,
    pub arp_cur: [i32; 8],
    pub arp_note: [i32; 128],
    pub arp_vel: [f32; 128],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            rng1: 2545672,
            rng2: 2222,
            voices: [Voice::default(); VOICE_COUNT + 1],
            list: [0; VOICE_COUNT + 3],
            list_count: 0,
            fs: 44100.0,
            tempo: 120.0,
            host_tl: [0.0; 128],
            host_tr: [0.0; 128],
            host_t: [0.0; 128],
            saw: vec![0.0f32; TABLE_SIZE],
            sq: vec![0.0f32; TABLE_SIZE],
            pitch_ofs: 0.0,
            glide_t: 1e-4,
            vel_curve: 1.0,
            pb_range: 0.0,
            drift_amt: 0.0,
            uni_detune: 0.1,
            uni_pan: 0.0,
            gain: 1.0,
            cc7: 1.0,
            cc10: 0.5,
            mpan: 0.5,
            pb: 0.0,
            sustain: 0.0,
            glide_mode: 0,
            poly: 0,
            max_voices: VOICE_COUNT as i32,
            npoly: 0,
            unison: 1,
            last_note: -1,
            octaver: false,
            mono: false,
            counter: 0,
            held: [0; 128],
            vel_tab: [0.0; 128],
            mg_l: 0.0,
            mg_r: 0.0,
            last_vel: 0.0,
            p: [0.0; PARAM_COUNT],
            transp: -12.0,
            fine: 0.0,
            uni_shift: 0.0,
            a_att: 0.0,
            a_dec: 0.0,
            a_sus: 0.0,
            a_rel: 0.0,
            f_att: 0.0,
            f_dec: 0.0,
            f_sus: 0.0,
            f_rel: 0.0,
            f_amt: 0.0,
            sub_ph: 0.0,
            sub_harm: 0.25,
            sub_lvl: 0.0,
            sub_det: 0.0,
            sub_inv: 1.0,
            sync_frq: 0.0,
            noise_lvl: 0.0,
            cut_p: 0.0,
            res_p: 0.0,
            key_trk: 0.0,
            vel_trk: 0.0,
            f_mode: 0,
            eg_dest: 0,
            lfo_dest: 0,
            lfo_shape: 0,
            sub_retrig: false,
            sub_square: false,
            sync_on: false,
            uni_retrig: false,
            mix_w: [0.0; 4],
            mix_t: [0.0; 4],
            sub_mix: 0.0,
            lfo_ph: 0.0,
            lfo_speed: 0.0,
            lfo_sh: 0.0,
            lfo_val: 0.0,
            lfo_div: 1.0,
            lfo_amt: 0.0,
            lfo_att: 0.0,
            lfo_rel: 0.0,
            lfo_inv: false,
            lfo_retrig: false,
            lfo_sync: false,
            mod_amt: [0.0; 6],
            mod_dst: [-1; 6],
            mod_src: [0; 6],
            chunk: 46,
            max_cut: 0.0,
            dec: [0.0; 3],
            dst_l: [0.0; 4],
            dst_r: [0.0; 4],
            step_cnt: 0,
            dc: DcFilter::default(),
            buf_l: [0.0; CHUNK_MAX * 6],
            buf_r: [0.0; CHUNK_MAX * 6],
            chorus: Chorus::default(),
            phaser: Phaser::default(),
            delay: Delay::default(),
            reverb: Reverb::new(),
            reverb_on: false,
            fx_silent: 0,
            fx_idle: false,
            playing: false,
            songpos: 0.0,
            arp_on: false,
            arp_stopped: true,
            arp_toggle: false,
            arp_pending: true,
            arp_mode: 0,
            arp_range: 1,
            arp_count: 0,
            arp_idx: -2,
            arp_dir: 1,
            arp_div: 1.0,
            arp_swing: 0.0,
            arp_phase: 0.0,
            arp_cur: [0; 8],
            arp_note: [0; 128],
            arp_vel: [0.0; 128],
        };
        e.arp_note = [-1; 128];
        e.arp_vel = [1.0; 128];
        e.arp_reset();
        e
    }

    pub fn set_table(&mut self, t: &[f32]) {
        if t.len() != TABLE_SIZE {
            return;
        }
        self.saw.copy_from_slice(t);
        for k in 0..TABLE_SIZE {
            self.sq[k] = self.saw[k] - self.saw[(k + 0x1000) & 0x1fff];
        }
    }

    pub fn time_curve_d(v: f32) -> f64 {
        let mut d = v as f64;
        d = d * d * d * d * 50.0 * d;
        if d <= 0.00101 {
            0.00101
        } else {
            d
        }
    }
    pub fn time_curve(v: f32) -> f32 {
        Self::time_curve_d(v) as f32
    }
    pub fn sel(v: f32, lo: i32, hi: i32) -> i32 {
        let i = i32f(((hi - lo) as f32) * v + lo as f32);
        i.clamp(lo, hi)
    }
    pub fn retune(&mut self) {
        self.pitch_ofs = (self.fine + self.transp) + self.uni_shift;
    }

    pub fn modulated(&self, i: i32, v_in: f32) -> f32 {
        let mut v = v_in;
        for s in 0..6 {
            if self.mod_src[s] == 0 || self.mod_dst[s] != i {
                continue;
            }
            let src = if self.mod_src[s] == 1 { self.last_vel } else { 0.0 };
            v = if s == 0 {
                src * self.mod_amt[s] + v
            } else {
                v + src * self.mod_amt[s]
            };
        }
        clampf(v, 0.0, 1.0)
    }

    pub fn set_param(&mut self, i: i32, raw: f32) {
        if i >= 0 && (i as usize) < PARAM_COUNT {
            self.p[i as usize] = raw;
        }
        self.apply(i, raw);
    }
    pub fn apply(&mut self, i: i32, raw: f32) {
        let v = if i < 73 { self.modulated(i, raw) } else { raw };
        match i {
            0 => self.gain = powf32(10.0, v * 2.4000001 - 0.90000004),
            1 => self.mpan = clampf(v, 0.0, 1.0),
            2 => self.a_att = Self::time_curve(v),
            3 => self.a_dec = Self::time_curve(v),
            4 => self.a_sus = v,
            5 => self.a_rel = (Self::time_curve_d(v) * 0.35 + 0.02) as f32,
            6 => {
                self.transp = Self::sel(v, -24, 24) as f32 - 12.0;
                self.pitch_ofs = (self.transp + self.fine) + self.uni_shift;
            }
            7 => {
                self.fine = (v + v) - 1.0;
                self.pitch_ofs = (self.fine + self.transp) + self.uni_shift;
            }
            8 => self.set_mono(v != 0.0),
            9 | 10 => {
                let (a, b) = (self.p[9], self.p[10]);
                self.glide_mode = if a == 0.0 {
                    if b == 0.0 {
                        1
                    } else {
                        0
                    }
                } else if b == 0.0 {
                    3
                } else {
                    2
                };
            }
            11 => {
                let g = (v * v) * v;
                self.glide_t = if (g as f64) < 0.0001 { 9.99999975e-05 } else { g };
            }
            12 => self.octaver = v != 0.0,
            13 => self.uni_retrig = v != 0.0,
            14 | 15 => {
                if i == 14 {
                    const U: [i32; 4] = [1, 2, 4, 8];
                    self.unison = U[Self::sel(v, 0, 3) as usize].min(8);
                } else {
                    self.uni_detune = v * 0.5;
                }
                self.uni_shift = self.p[15] * -0.25;
                if !(self.p[14] >= 0.25) {
                    self.uni_shift = 0.0;
                }
                self.retune();
            }
            16 => self.uni_pan = clampf(v, 0.0, 1.0),
            17 => self.sub_ph = v,
            18 => {
                const H: [f32; 9] = [0.25, 0.333333343, 0.5, 0.666666687, 1.0, 1.5, 2.0, 3.0, 4.0];
                let k = i32f(v * 8.0);
                self.sub_harm = H[k.clamp(0, 8) as usize];
            }
            19 => self.sub_lvl = v * v,
            20 => self.sub_det = v * v,
            21 => self.sub_retrig = v != 0.0,
            22 => self.sub_inv = if v != 0.0 { -1.0 } else { 1.0 },
            23 => self.sub_square = v != 0.0,
            24 => self.sync_frq = v * 4.0,
            25 => self.sync_on = v != 0.0,
            26 => self.noise_lvl = v,
            27 => self.cut_p = v,
            28 => self.res_p = v,
            29 => self.key_trk = v,
            30 => self.vel_trk = v,
            31 => {
                self.f_mode = Self::sel(v, 0, 3);
                for t in self.mix_t.iter_mut() {
                    *t = 9.99999997e-07;
                }
                self.mix_t[self.f_mode as usize] = if self.f_mode == 3 { 0.600000024 } else { 1.0 };
            }
            32 => self.f_att = Self::time_curve(v),
            33 => self.f_dec = Self::time_curve(v),
            34 => self.f_sus = v * v,
            35 => self.f_rel = Self::time_curve(v),
            36 => self.f_amt = v,
            37 => self.eg_dest = Self::sel(v, 0, 3),
            38 => self.lfo_shape = Self::sel(v, 0, 3),
            39 => {
                const D: [f32; 10] = [1.0, 2.0, 3.0, 4.0, 8.0, 12.0, 16.0, 32.0, 64.0, 128.0];
                self.lfo_speed = (((v * v) * (v * 10.0)) as f64) as f64;
                self.lfo_div = D[Self::sel(v, 0, 9).clamp(0, 9) as usize];
            }
            40 => self.lfo_sync = v != 0.0,
            41 => self.lfo_att = (v * v) * (v * 20.0) + 0.00999999978,
            42 => self.lfo_rel = (v * v) * (v * 20.0) + 0.00999999978,
            43 => self.lfo_retrig = v != 0.0,
            44 => self.lfo_inv = v != 0.0,
            45 => self.lfo_amt = v,
            46 => self.lfo_dest = i32f(v * 6.0).clamp(0, 6),
            47 => self.chorus.on = v != 0.0,
            48 => self.chorus.set_depth(v),
            49 => self.chorus.set_rate_param(v),
            50 => self.chorus.set_wet(v),
            51 => self.phaser.on = v != 0.0,
            52 => self.phaser.centre = v,
            53 => self.phaser.rate = v,
            54 => self.phaser.depth = v,
            55 => self.phaser.fb = v,
            56 => self.phaser.mix = v,
            57 => {
                self.delay.reset();
                self.delay.on = v != 0.0;
            }
            58 => self.delay.set_time(0, v),
            59 => self.delay.set_time(1, v),
            60 => self.delay.set_fb(v),
            61 => self.delay.set_mod(v),
            62 => self.delay.set_hpf(v),
            63 => self.delay.set_lpf(v),
            64 => self.delay.set_wet(v),
            65 => {
                let on = v != 0.0;
                if self.reverb_on != on {
                    self.reverb_on = on;
                    self.reverb.reset();
                }
            }
            66 => self.reverb.set_param(8, (((v * v) * v) as f64 * 0.59999999999999998) as f32),
            67 => self.reverb.set_param(2, (v * v) * v),
            68 => self.reverb.set_param(9, (1.0f32 - v).abs()),
            69 => self.reverb.set_param(12, v * 0.999000013 + 0.00100000005),
            70 => self.set_arp(v != 0.0),
            71 => {
                self.arp_mode = i32_((v * 3.0) as f64 + 0.00030000000000000003).clamp(0, 3);
            }
            72 => {
                self.arp_range = i32_((v * 3.0) as f64 + 0.00030000000000000003).clamp(0, 3) + 1;
            }
            74 => {
                const D: [f64; 7] = [0.5, 1.0, 2.0, 3.0, 4.0, 8.0, 16.0];
                let k = i32f(v);
                if k >= 0 && k <= 6 {
                    self.arp_div = D[k as usize].max(0.25);
                }
            }
            75 => {
                let p = i32f((v + 1.0) * 4.0);
                self.poly = if p < 1 || self.max_voices < p {
                    self.max_voices
                } else {
                    p
                };
            }
            76 => self.pb_range = i32f(v) as f32,
            _ => {
                if (0x4e..=0x53).contains(&i) {
                    let x = (v + v) - 1.0;
                    let mut s = x * x;
                    if x < 0.0 {
                        s = -s;
                    }
                    self.mod_amt[(i - 0x4e) as usize] = s;
                } else if (0x54..=0x59).contains(&i) {
                    self.mod_dst[(i - 0x54) as usize] = i32f(v) as i16 as i32;
                } else if (0x5a..=0x5f).contains(&i) {
                    self.mod_src[(i - 0x5a) as usize] = i32f(v) as i16 as i32;
                }
            }
        }
    }

    pub fn all_notes_off_raw(&mut self) {
        let sus = self.sustain;
        self.sustain = 0.0;
        for k in 0..128 {
            self.note_off_raw(k as i32);
        }
        self.sustain = sus;
    }
    pub fn set_mono(&mut self, m: bool) {
        if self.mono != m {
            self.all_notes_off_raw();
            self.mono = m;
        }
    }
    pub fn set_arp(&mut self, on: bool) {
        if self.arp_on != on {
            self.all_notes_off_raw();
            self.arp_on = on;
        }
    }

    pub fn reset_voice(&mut self, vi: usize) {
        // rng1 draws are engine-global, in the C++ order (ph1, ph2 gets the second draw, ph3 the third)
        self.rng1 = lcg_b(self.rng1);
        let ph1 = self.rng1 & 0xffffff;
        self.rng1 = lcg_b(self.rng1);
        let ph2 = self.rng1 & 0xffffff;
        self.rng1 = lcg_b(self.rng1);
        let ph3 = self.rng1 & 0xffffff;
        let v = &mut self.voices[vi];
        v.note = -1;
        v.dr_cnt = 0;
        v.t = 0.0;
        v.s1 = 0.0;
        v.s2 = 0.0;
        v.s3 = 0.0;
        v.y = 0.0;
        v.yp = 0.0;
        v.fb = 0.0;
        v.cut = 0.0;
        v.cut_t = 0.0;
        v.ph1 = ph1;
        v.res = 0.0;
        v.a_t = 0.0;
        v.a_c = 0.0;
        v.a_k = 0.0;
        v.f_t = 0.0;
        v.f_c = 0.0;
        v.f_k = 0.0;
        v.g_l = 0.0;
        v.g_r = 0.0;
        v.tg_l = 0.0;
        v.tg_r = 0.0;
        v.ph2 = ph2;
        v.inc1 = 0;
        v.inc2 = 0;
        v.inc3 = 0;
        v.ph3 = ph3;
    }
    pub fn start_voice(&mut self, vi: usize) {
        if self.lfo_retrig {
            self.lfo_ph = 0.0;
        }
        let (a_att, a_dec, a_sus, f_att, f_dec, f_sus) = (self.a_att, self.a_dec, self.a_sus, self.f_att, self.f_dec, self.f_sus);
        let (uni_retrig, sub_retrig, sub_harm) = (self.uni_retrig, self.sub_retrig, self.sub_harm);
        let v = &mut self.voices[vi];
        v.t = 0.0;
        v.rel_t = -1.0;
        v.a_a = if a_att < 0.001 { 0.001 } else { a_att };
        v.a_d = if a_dec < 0.001 { 0.001 } else { a_dec };
        v.a_s = a_sus;
        v.f_a = if f_att < 0.001 { 0.001 } else { f_att };
        v.f_d = if f_dec < 0.001 { 0.001 } else { f_dec };
        v.f_s = f_sus;
        if uni_retrig {
            v.ph3 = 0;
            v.ph1 = 0;
        }
        if sub_retrig {
            v.ph2 = ((v.ph1 as f32) * sub_harm) as i64 as u32;
        }
        v.f_c = 0.0;
    }
    pub fn release_voice(&mut self, vi: usize) {
        let (a_rel, f_rel) = (self.a_rel, self.f_rel);
        let v = &mut self.voices[vi];
        v.a_r = if (a_rel as f64) < 0.01 { 0.00999999978 } else { a_rel };
        v.f_r = if (f_rel as f64) < 0.01 { 0.00999999978 } else { f_rel };
        v.rel_t = 0.0;
        v.released = true;
    }
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        self.all_notes_off_raw();
        for j in 0..VOICE_COUNT {
            self.voices[j].rate = r as f32;
            self.reset_voice(j);
            self.reset_voice(j);
            self.voices[j].gpos = 48.0;
        }
        self.mg_l = self.master_gain(false);
        self.mg_r = self.master_gain(true);
        self.last_note = -1;
        self.arp_reset();
        if !self.arp_stopped {
            self.arp_stopped = true;
            self.arp_all_notes_off();
            self.arp_reset();
        }
        self.dc.set(4.0, 1.0, r as f32);
        self.chunk = 2 - (r * -0.001) as i32;
        self.max_cut = ((121026.0 / r) as f32) * 0.166666672;
        let w = 16755.160819145562 / r;
        let sn = w.sin();
        let cs = w.cos();
        self.dec[0] = fl(((1.0 - cs) / (sn * 0.125 + 2.0)) as f32);
        let inv = 1.0 / (sn + 8.0);
        self.dec[2] = fl(((8.0 - sn) * inv) as f32);
        self.dec[1] = fl(((cs * -16.0) * inv) as f32);
        self.chorus.set_rate(r);
        self.phaser.fs = r;
        self.delay.set_rate(r);
        self.reverb.allocate(r);
        self.reverb.dirty = true;
        self.reverb.set_param(5, 1.0);
        for k in 0..4 {
            self.mix_w[k] = self.mix_t[k];
        }
        self.lfo_ph = 0.0;
        self.dst_l = [0.0; 4];
        self.dst_r = [0.0; 4];
        self.dc.reset();
        self.chorus.reset();
        self.phaser.reset();
        self.delay.reset();
        self.reverb.reset();
    }

    pub fn master_gain(&self, right: bool) -> f32 {
        let mut g = (self.gain * self.cc7) * 0.5;
        let f = clampf((((self.cc10 - 0.5) + self.cc10) - 0.5) + (self.mpan + self.mpan), 0.0, 2.0);
        if g <= 0.0 {
            return 0.0;
        }
        if !right {
            if 1.0 < f {
                return g * (2.0 - f);
            }
        } else if f < 1.0 {
            g = g * f;
        }
        g
    }

    pub fn alloc_limit(&self) -> i32 {
        if self.npoly < self.poly {
            self.npoly
        } else {
            self.poly
        }
    }

    pub fn note_on(&mut self, note: i32, vel7: i32) {
        let v = vel7 as f32 * 0.007874015718698502;
        self.vel_tab[note as usize] = v;
        if vel7 == 0 {
            self.note_off_raw(note);
            return;
        }
        self.last_vel = v;
        for s in 0..6 {
            if self.mod_src[s] != 0 && self.mod_dst[s] >= 0 {
                let dst = self.mod_dst[s];
                let pv = self.p[dst.min(PARAM_COUNT as i32 - 1) as usize];
                self.apply(dst, pv);
            }
        }
        self.held[note as usize] = i32f(v * 127.0);
        if self.arp_on {
            self.arp_event();
            return;
        }
        self.voice_event(note, v);
    }
    pub fn note_off(&mut self, note: i32) {
        self.vel_tab[note as usize] = 0.0;
        self.note_off_raw(note);
    }
    pub fn note_off_raw(&mut self, note: i32) {
        if self.sustain != 0.0 {
            return;
        }
        self.held[note as usize] = 0;
        if self.arp_on {
            self.arp_event();
            return;
        }
        self.voice_event(note, 0.0);
    }
    pub fn voice_event(&mut self, note: i32, vel: f32) {
        self.held[note as usize] = i32f(vel * 127.0);
        if self.poly == 0 {
            return;
        }
        if self.mono {
            self.mono_event(note, vel);
        } else {
            self.poly_event(note, vel);
        }
    }
    pub fn drift_draw(&mut self) -> f32 {
        self.rng2 = lcg(self.rng2);
        u01(self.rng2) - 1.0
    }

    fn poly_event(&mut self, note: i32, vel: f32) {
        if vel == 0.0 {
            for j in 0..VOICE_COUNT {
                if self.voices[j].note == note {
                    self.voices[j].released = true;
                    self.release_voice(j);
                }
            }
            return;
        }
        let r = self.drift_draw();
        let mut frm = note;
        if (self.last_note as f32 as f64) >= 0.0 {
            frm = self.last_note;
        }
        let mut from = frm as f32;
        if self.glide_mode == 1 || self.glide_mode == 3 {
            from = note as f32;
            let mut best = -1i32;
            let mut bd = 0x80i32;
            for k in 0..128i32 {
                if self.held[k as usize] != 0 && k != note && (note - k).abs() < bd {
                    bd = (note - k).abs();
                    best = k;
                }
            }
            if best >= 0 {
                from = best as f32;
            }
        }
        let lim = self.alloc_limit();
        for u in 0..self.unison {
            let mut chosen: Option<usize> = None;
            let mut old_held = 0usize;
            let mut old_rel = 0usize;
            let mut j = 0usize;
            while (j as i32) < lim && j < VOICE_COUNT {
                let v = &self.voices[j];
                if v.note < 0 {
                    chosen = Some(j);
                    break;
                }
                if !v.released {
                    if v.counter < self.voices[old_held].counter {
                        old_held = j;
                    }
                } else if v.counter < self.voices[old_rel].counter {
                    old_rel = j;
                }
                j += 1;
            }
            let ci = match chosen {
                Some(c) => c,
                None => {
                    if self.voices[old_rel].released {
                        old_rel
                    } else {
                        old_held
                    }
                }
            };
            let counter = self.counter;
            self.counter += 1;
            {
                let v = &mut self.voices[ci];
                v.counter = counter;
                v.note = note;
                v.uni_i = u;
                v.uni_n = self.unison;
                v.drift = (r + r) * self.drift_amt;
                v.vel = powf32(vel, self.vel_curve);
                v.gpos = from;
                v.released = false;
                if (self.glide_t as f64) < 0.001 {
                    v.gpos = note as f32;
                }
                if self.glide_mode == 0 || self.glide_mode == 1 {
                    v.grate = (12.0 / (self.fs * self.glide_t as f64)) as f32;
                } else {
                    v.grate = (((note as f32 - v.gpos).abs()) as f64 / (self.fs * self.glide_t as f64)) as f32;
                }
            }
            self.start_voice(ci);
        }
        self.last_note = note;
    }

    fn mono_event(&mut self, note: i32, vel: f32) {
        if vel == 0.0 {
            let mut best = -1i32;
            let mut bd = 0x80i32;
            for k in 0..128i32 {
                if self.held[k as usize] != 0 && (note - k).abs() < bd {
                    bd = (note - k).abs();
                    best = k;
                }
            }
            for j in 0..VOICE_COUNT {
                if self.voices[j].note != note {
                    continue;
                }
                if best >= 0 {
                    let counter = self.counter;
                    self.counter += 1;
                    let v = &mut self.voices[j];
                    v.counter = counter;
                    v.note = best;
                    v.grate = (12.0 / (self.fs * self.glide_t as f64)) as f32;
                    self.last_note = best;
                } else {
                    self.voices[j].released = true;
                    self.release_voice(j);
                }
            }
            return;
        }
        let r = self.drift_draw();
        let mut frm = note;
        if (self.last_note as f32 as f64) >= 0.0 {
            frm = self.last_note;
        }
        let mut from = frm as f32;
        if (self.glide_mode == 1 || self.glide_mode == 3) && (self.voices[0].note < 0 || self.voices[0].released) {
            from = note as f32;
        }
        for u in 0..self.unison as usize {
            let was_off = self.voices[u].note < 0 || self.voices[u].released;
            let counter = self.counter;
            self.counter += 1;
            {
                let v = &mut self.voices[u];
                v.counter = counter;
                v.note = note;
                v.drift = (r + r) * self.drift_amt;
                v.released = false;
                v.uni_i = u as i32;
                v.uni_n = self.unison;
                if self.glide_mode == 0 || self.glide_mode == 1 {
                    v.grate = (12.0 / (self.fs * self.glide_t as f64)) as f32;
                } else {
                    v.grate = (((note as f32 - v.gpos).abs()) as f64 / (self.fs * self.glide_t as f64)) as f32;
                }
                if was_off {
                    v.vel = powf32(vel, self.vel_curve);
                    v.gpos = from;
                    if (self.glide_t as f64) < 0.001 {
                        v.gpos = note as f32;
                    }
                }
            }
            if was_off {
                self.start_voice(u);
            }
        }
        self.last_note = note;
    }

    pub fn arp_reset(&mut self) {
        self.arp_phase = 0.0;
        self.arp_toggle = false;
        self.arp_pending = true;
        self.arp_idx = -2;
        self.arp_dir = 1;
        self.arp_cur = [-1; 8];
    }
    pub fn arp_all_notes_off(&mut self) {
        for idx in 0..8 {
            let c = self.arp_cur[idx];
            if c >= 0 {
                self.voice_event(c, 0.0);
                self.arp_cur[idx] = -1;
            }
        }
    }
    pub fn arp_event(&mut self) {
        let mut keys = [0i32; 128];
        let mut n = 0usize;
        for k in 0..128 {
            if self.vel_tab[k] != 0.0 {
                keys[n] = k as i32;
                n += 1;
            }
        }
        if n == 0 {
            if !self.arp_stopped {
                self.arp_stopped = true;
                self.arp_all_notes_off();
                self.arp_reset();
            }
            return;
        }
        if self.arp_stopped {
            self.arp_stopped = false;
            self.arp_all_notes_off();
            self.arp_reset();
        }
        for i in 0..n {
            for o in 0..self.arp_range as usize {
                let idx = (i + o * n).clamp(0, 127);
                self.arp_note[idx] = keys[i] + 12 * o as i32;
                self.arp_vel[idx] = self.vel_tab[keys[i] as usize];
            }
        }
        self.arp_count = (self.arp_range as usize * n).clamp(1, 128) as i32;
    }
    pub fn arp_tick(&mut self, n: i32) {
        if self.arp_stopped {
            return;
        }
        if self.arp_pending {
            self.arp_pending = false;
            let c = self.arp_count;
            match self.arp_mode {
                0 => {
                    if c <= self.arp_idx || self.arp_idx < 0 {
                        self.arp_idx = 0;
                    }
                }
                1 => {
                    if self.arp_idx < 0 {
                        self.arp_idx = c - 1;
                    }
                }
                2 => {
                    let mut i1 = self.arp_idx;
                    if i1 < -1 {
                        self.arp_idx = 0;
                        self.arp_dir = 1;
                        i1 = 0;
                    } else if i1 < 0 {
                        i1 = 1;
                        self.arp_idx = 1;
                        self.arp_dir = 1;
                    }
                    let i2 = c - 1;
                    if i2 < i1 {
                        i1 = c - 2;
                        self.arp_dir = 0;
                        self.arp_idx = i1;
                    }
                    if i1 < 0 {
                        self.arp_idx = 0;
                        i1 = 0;
                    }
                    if i2 < i1 {
                        self.arp_idx = i2;
                    }
                }
                _ => {
                    self.rng2 = lcg(self.rng2);
                    let mut i = i32_((u01(self.rng2) * c as f32) as f64);
                    self.arp_idx = i;
                    if i < 0 {
                        self.arp_idx = 0;
                        i = 0;
                    }
                    if c <= i {
                        self.arp_idx = c - 1;
                    }
                }
            }
            let mut note = -1i32;
            let mut vl = 1.0f32;
            if self.arp_idx >= 0 && self.arp_idx < 128 {
                note = self.arp_note[self.arp_idx as usize];
                vl = self.arp_vel[self.arp_idx as usize];
            }
            for j in 0..8 {
                let nn = if j == 0 { note.min(0x7f) } else { -1 };
                if self.arp_cur[j] >= 0 {
                    let cur = self.arp_cur[j];
                    self.voice_event(cur, 0.0);
                }
                self.arp_cur[j] = nn;
                if nn >= 0 {
                    self.voice_event(nn, vl * 1.0);
                }
            }
            if self.arp_mode == 0 {
                self.arp_idx += 1;
            } else if self.arp_mode == 1 {
                self.arp_idx -= 1;
            } else if self.arp_mode == 2 {
                self.arp_idx = if self.arp_dir != 0 {
                    self.arp_idx + 1
                } else {
                    self.arp_idx - 1
                };
            }
        }
        let per = if !self.arp_toggle {
            self.arp_swing + 1.0
        } else {
            1.0 - self.arp_swing
        };
        let mut ph = (n as f64) * (((0.066666666666666666 / self.arp_div) * self.tempo) / self.fs) + self.arp_phase;
        self.arp_phase = ph;
        if per <= ph {
            let mut t = self.arp_toggle;
            while per <= ph {
                t = !t;
                ph = ph - per;
            }
            self.arp_phase = ph;
            self.arp_pending = true;
            self.arp_toggle = t;
        }
    }
    pub fn pitch(&self, v: &Voice) -> f32 {
        let oct = if self.octaver && (v.uni_i & 1) != 0 { 12.0 } else { 0.0 };
        let mut spread = 0.0f32;
        if v.uni_n > 1 {
            spread = (((v.uni_i as f32) * self.uni_detune) / ((v.uni_n - 1) as f32)) - self.uni_detune * 0.5;
        }
        let mut t = self.pitch_ofs + v.gpos;
        t = t + (spread + self.host_t[(v.note & 0x7f) as usize]);
        t = t + oct;
        t = t + v.drift;
        t = t + self.pb_range * self.pb;
        t = t + v.x28;
        t
    }
    pub fn freq(&self, v: &Voice) -> f32 {
        let p = (self.pitch(v) - 57.0) * 0.0833333358f32;
        ((2.0f64).powf(p as f64) * 220.0) as f32
    }
    pub fn pan_gain(&self, v: &Voice, right: bool) -> f32 {
        let mut f = 0.0f32;
        if v.uni_n > 1 {
            f = v.uni_i as f32 / (v.uni_n - 1) as f32;
            f = (f + f) - 1.0;
        }
        f = f * self.uni_pan;
        if right {
            (clampf(1.0 - f, 0.0, 1.0) * self.host_tr[(v.note & 0x7f) as usize]) * 0.5
        } else {
            (clampf(f + 1.0, 0.0, 1.0) * self.host_tl[(v.note & 0x7f) as usize]) * 0.5
        }
    }
    pub fn glide(v: &mut Voice, n: i32) {
        let mut g = v.gpos;
        let t = v.note as f32;
        if g < t {
            g = ((n as f32) * v.grate) + g;
            v.gpos = g;
            if t < g {
                v.gpos = t;
                return;
            }
        }
        if g <= t {
            return;
        }
        g = g - (n as f32) * v.grate;
        v.gpos = g;
        if t <= g {
            return;
        }
        v.gpos = t;
    }

    pub fn control(&mut self, vi: usize, n: i32) {
        Self::glide(&mut self.voices[vi], n);
        let (lfo_att_d, lfo_rel_d, lfo_amt, lfo_dest, lfo_val, eg_dest, f_amt_m, noise_lvl, sub_ph, sync_on, sync_frq, sub_det, sub_harm, cut_p, res_p, key_trk, vel_trk) = (
            self.lfo_att as f64,
            self.lfo_rel as f64,
            self.lfo_amt,
            self.lfo_dest,
            self.lfo_val,
            self.eg_dest,
            self.f_amt,
            self.noise_lvl,
            self.sub_ph,
            self.sync_on,
            self.sync_frq,
            self.sub_det,
            self.sub_harm,
            self.cut_p,
            self.res_p,
            self.key_trk,
            self.vel_trk,
        );
        let fs6 = (self.fs as f32) * 6.0;
        // snapshot reads that need &self (pitch/gains are unchanged by the rest of control)
        let vc = self.voices[vi];
        let gl0 = self.pan_gain(&vc, false);
        let gr0 = self.pan_gain(&vc, true);
        let pitch0 = self.pitch(&vc);
        let freq0 = self.freq(&vc);
        let new_f_amt = if eg_dest == 0 {
            ((f_amt_m * 320.0) * f_amt_m) * (f_amt_m * f_amt_m)
        } else {
            0.0
        };
        self.f_amt = new_f_amt;
        let v = &mut self.voices[vi];
        let mut lfo = minss((v.t / lfo_att_d) as f32, 1.0) * lfo_val;
        if v.rel_t >= 0.0 {
            lfo = lfo * (1.0 - minss((v.rel_t / lfo_rel_d) as f32, 1.0));
        }
        let amt = lfo_amt;
        let la = lfo * amt;
        let mut cut_lfo = 0.0f32;
        let mut x8;
        if lfo_dest == 0 {
            x8 = la * amt;
            cut_lfo = x8 + x8;
        } else {
            x8 = amt * la;
        }
        self.rng1 = lcg(self.rng1);
        let rng1 = self.rng1;
        if v.dr_cnt == 0 {
            let mut u = rng1 as f32 * 2.32830644e-10f32;
            u = u + u;
            v.dr = (u - 1.0) * 0.00999999978f32;
            v.dr_cnt = 1;
        } else {
            let c = v.dr_cnt + 1;
            v.dr_cnt = if c > 0x400 { 0 } else { c };
        }
        let prev = if v.t == 0.0 { 0.0 } else { v.dr_s };
        let sm = ((v.dr - prev) as f64 * 0.0001 + prev as f64) as f32;
        v.dr_s = sm;
        let env = v.f_c;
        let mut gl = gl0;
        let mut gr = gr0;
        v.tg_l = gl;
        v.tg_r = gr;
        let mut x6 = lfo * 0.5;
        if lfo_dest == 5 {
            let g = powf32(10.0, -((x6 + 0.5) * amt));
            gr = gr * g;
            gl = gl * g;
            v.tg_r = gr;
            v.tg_l = gl;
        }
        if lfo_dest == 6 {
            x6 = x6 * amt;
            v.tg_l = (0.5 - x6) * gl;
            v.tg_r = (x6 + 0.5) * gr;
        }
        let mut nz = noise_lvl;
        if lfo_dest == 4 {
            nz = nz + x8;
        }
        nz = minss(maxss(nz, 0.0), 1.0);
        v.noise = (nz * nz) * 0.699999988f32;
        let mut sp = sub_ph;
        if eg_dest == 2 {
            sp = sp + f_amt_m * env;
        }
        if lfo_dest == 2 {
            sp = sp + la;
        }
        sp = minss(maxss(sp, 0.0), 1.0);
        v.sub_ofs = ((sp as f64 * 8371830.285 + 16777.215) as i64) as u32;
        let mut so = 0.0f64;
        if sync_on {
            so = sync_frq as f64;
            if eg_dest == 1 {
                so = fmin64(fmax64(so + (f_amt_m * env) as f64 * 4.0, 0.0), 4.0);
            }
            if lfo_dest == 1 {
                so = fmin64(fmax64(so + ((amt * amt) * lfo) as f64 * 4.0, 0.0), 4.0);
            }
        }
        let mut f = (freq0 as f64) * (2.0f64).powf(sm as f64 + so);
        if eg_dest == 3 {
            f = f * (powf32(2.0, ((i32f(f_amt_m * 24.0) as f32) * v.f_c) * 0.0833333358f32) as f64);
        }
        if lfo_dest == 3 {
            x8 = (x8 * amt) * amt;
            f = f * (powf32(2.0, x8) as f64);
        }
        let r_inv = 1.0 / (fs6 as f64);
        v.inc1 = ((fmin64(fmax64(r_inv * f, 0.0), 0.49)) * 16777215.0) as i64 as u32;
        v.inc2 = ((fmin64(fmax64((((sub_det * 3.0) as f64) + (sub_harm as f64) * f) * r_inv, 0.0), 0.49)) * 16777215.0) as i64 as u32;
        if sync_on {
            v.inc3 = ((fmin64(fmax64(((2.0f64).powf(-so) * f) * r_inv, 0.0), 0.49)) * 16777215.0) as i64 as u32;
        } else {
            v.ph3 = 0;
            v.inc3 = 0;
        }
        let kt = (((pitch0 - 36.0) * key_trk) * 0.0833333358f32) as f64;
        let base = (cut_p as f64) * 9.3000000000000007 + 5.0;
        let vt = (((v.vel * 8.0 - 4.0) * vel_trk) + cut_lfo) + v.dr_s;
        let c = (2.0f64).powf(kt + base + vt as f64) as f32;
        v.cut_t = ((0.33333333333333331 / (fs6 as f64)) * ((c * 6.0) as f64)) as f32;
        if v.t == 0.0 {
            v.cut = v.cut_t;
        }
        let mut rr = (res_p as f64 * 3.9900000000000002) as f32;
        if (rr as f64) > 3.9900000000000002 {
            rr = 3.98999977f32;
        }
        v.res = rr;
        v.f_amt = new_f_amt;
        let dt = (n as f64) * 2.2675736961451248e-05;
        let vr = v.rate as f64;
        if v.rel_t > -1.0 {
            let rel = v.a_r as f64;
            if v.rel_t > rel {
                v.tg_l = 0.0;
                v.tg_r = 0.0;
                if v.rel_t > rel + 0.10000000000000001 {
                    drop(v);
                    self.reset_voice(vi);
                    self.reset_voice(vi);
                    return;
                }
            }
            v.rel_t = v.rel_t + dt;
            v.a_t = 0.0;
            v.a_k = (8.8200000000000003 / (rel * vr)) as f32;
        } else {
            let tt;
            if (v.a_a as f64) > v.t {
                v.a_t = v.vel * 5.0;
                tt = (v.a_a as f64) * 39.441975;
            } else {
                v.a_t = v.vel * v.a_s;
                tt = v.a_d as f64;
            }
            v.a_k = (8.8200000000000003 / (tt * vr)) as f32;
        }
        if 1.00000001e-07f32 > v.a_t {
            v.a_t = 1.00000001e-07f32;
        }
        if v.rel_t > -1.0 {
            v.f_t = 0.0;
            if v.rel_t > (v.f_r as f64) {
                v.f_k = 0.0;
                return;
            }
            v.f_k = (8.8200000000000003 / ((v.f_r as f64) * vr)) as f32;
        } else {
            let tt;
            if (v.f_a as f64) > v.t {
                v.f_t = 5.0;
                tt = (v.f_a as f64) * 39.441975;
            } else {
                v.f_t = v.f_s;
                tt = v.f_d as f64;
            }
            v.f_k = (8.8200000000000003 / (tt * vr)) as f32;
        }
        if 1.00000001e-07f32 > v.f_t {
            v.f_t = 1.00000001e-07f32;
        }
        v.t = dt + v.t;
    }

    pub fn lfo_step(&mut self, n: i32) {
        let p = self.lfo_ph;
        self.lfo_val = 0.0;
        if self.lfo_shape == 0 {
            let x = (p + p) as f32;
            let y = if 1.0 < x { 2.0 - x } else { x };
            self.lfo_val = (y + y) - 1.0;
        } else if self.lfo_shape == 1 {
            self.lfo_val = ((p + p) - 1.0) as f32;
        } else if self.lfo_shape == 2 {
            self.lfo_val = if p >= 0.5 { -1.0 } else { 1.0 };
        } else if self.lfo_shape == 3 {
            self.lfo_val = self.lfo_sh;
        }
        let inc = if !self.lfo_sync {
            (1.0 / self.fs) * self.lfo_speed
        } else {
            (self.tempo * (0.066666666666666666 / self.lfo_div as f64)) / self.fs
        };
        let np = inc * (n as f64) + self.lfo_ph;
        self.lfo_ph = np;
        if np > 1.0 {
            self.lfo_ph = np - 1.0;
            let mut u = self.rng1 as f32 * 2.32830644e-10f32;
            u = u + u;
            self.lfo_sh = u - 1.0;
        }
        if self.lfo_inv {
            self.lfo_val = -self.lfo_val;
        }
    }
    fn stage4(s1: &mut f32, s2: &mut f32, s3: &mut f32, y: &mut f32, g: f32, inp: f32) {
        *s1 = *s1 + (inp - *s1) * g;
        *s2 = *s2 + (*s1 - *s2) * g;
        *s3 = *s3 + (*s2 - *s3) * g;
        *y = *y + (*s3 - *y) * g;
        let mut m = if *y > 0.0 { *y } else { 0.0 };
        m = m * m;
        m = m * m;
        *y = *y / (m * 5.0 + 1.0);
    }

    pub fn render4(&mut self, vs: [usize; 4], out_l: &mut [f32], out_r: &mut [f32], n6: usize, first: bool) {
        self.sub_mix = self.sub_inv * self.sub_lvl;
        let sub_mix = self.sub_mix;
        let mut s1 = [0.0f32; 4];
        let mut s2 = [0.0f32; 4];
        let mut s3 = [0.0f32; 4];
        let mut y = [0.0f32; 4];
        let mut yp = [0.0f32; 4];
        let mut fbm = [0.0f32; 4];
        let mut g = [0.0f32; 4];
        let mut fenv = [0.0f32; 4];
        let mut cut = [0.0f32; 4];
        let mut aenv = [0.0f32; 4];
        let mut gl = [0.0f32; 4];
        let mut gr = [0.0f32; 4];
        let mut res = [0.0f32; 4];
        let mut fe0 = [0.0f32; 4];
        let mut nl = [0.0f32; 4];
        let mut f_t = [0.0f32; 4];
        let mut f_k = [0.0f32; 4];
        let mut a_t = [0.0f32; 4];
        let mut a_k = [0.0f32; 4];
        let mut cut_t = [0.0f32; 4];
        let mut tg_l = [0.0f32; 4];
        let mut tg_r = [0.0f32; 4];
        let mut p1 = [0u32; 4];
        let mut p2 = [0u32; 4];
        let mut p3 = [0u32; 4];
        let mut i1 = [0u32; 4];
        let mut i2 = [0u32; 4];
        let mut i3 = [0u32; 4];
        let mut ofs = [0u32; 4];
        for l in 0..4 {
            let v = &self.voices[vs[l]];
            s1[l] = v.s1;
            s2[l] = v.s2;
            s3[l] = v.s3;
            y[l] = v.y;
            yp[l] = v.yp;
            fbm[l] = v.fb;
            fenv[l] = v.f_c;
            cut[l] = v.cut;
            aenv[l] = v.a_c;
            gl[l] = v.g_l;
            gr[l] = v.g_r;
            res[l] = v.res;
            fe0[l] = v.f_amt;
            nl[l] = v.noise;
            f_t[l] = v.f_t;
            f_k[l] = v.f_k;
            a_t[l] = v.a_t;
            a_k[l] = v.a_k;
            cut_t[l] = v.cut_t;
            tg_l[l] = v.tg_l;
            tg_r[l] = v.tg_r;
            p1[l] = v.ph1;
            p2[l] = v.ph2;
            p3[l] = v.ph3;
            i1[l] = v.inc1;
            i2[l] = v.inc2;
            i3[l] = v.inc3;
            ofs[l] = v.sub_ofs;
        }
        let k = (176.40000837855041 / self.fs) as f32;
        let mc = self.max_cut;
        for l in 0..4 {
            g[l] = ((fe0[l] * fenv[l]) + 1.0) * cut[l];
            if mc < g[l] {
                g[l] = mc;
            }
        }
        let (mut u, mut fm, mut nz) = ([0.0f32; 4], [0.0f32; 4], [0.0f32; 4]);
        {
            let mut draw4 = |rng1: &mut u32, u: &mut [f32; 4], fm: &mut [f32; 4], nz: &mut [f32; 4]| {
                for l in 0..4 {
                    u[l] = u01(*rng1) - 0.5;
                    *rng1 = lcg(*rng1);
                }
                for l in 0..4 {
                    fm[l] = 0.0599999987f32 * u[l];
                    nz[l] = u[l] * nl[l];
                }
            };
            draw4(&mut self.rng1, &mut u, &mut fm, &mut nz);
        }
        let mut w = self.mix_w;
        let sub_square = self.sub_square;
        for i in 0..n6 {
            if self.step_cnt == 0 {
                for q in 0..4 {
                    w[q] = self.mix_w[q];
                    self.mix_w[q] = (self.mix_t[q] - self.mix_w[q]) * k + self.mix_w[q];
                }
                {
                    let mut draw4 = |rng1: &mut u32, u: &mut [f32; 4], fm: &mut [f32; 4], nz: &mut [f32; 4]| {
                        for l in 0..4 {
                            u[l] = u01(*rng1) - 0.5;
                            *rng1 = lcg(*rng1);
                        }
                        for l in 0..4 {
                            fm[l] = 0.0599999987f32 * u[l];
                            nz[l] = u[l] * nl[l];
                        }
                    };
                    draw4(&mut self.rng1, &mut u, &mut fm, &mut nz);
                }
                for l in 0..4 {
                    g[l] = ((fe0[l] * fenv[l]) + 1.0) * cut[l];
                    if mc < g[l] {
                        g[l] = mc;
                    }
                    cut[l] = cut[l] + (cut_t[l] - cut[l]) * k;
                    fenv[l] = fenv[l] + (f_t[l] - fenv[l]) * f_k[l];
                    if fenv[l] > 1.0 {
                        fenv[l] = 1.0;
                    }
                    aenv[l] = aenv[l] + (a_t[l] - aenv[l]) * a_k[l];
                    if aenv[l] > 1.0 {
                        aenv[l] = 1.0;
                    }
                    gl[l] = gl[l] + (tg_l[l] - gl[l]) * k;
                    gr[l] = gr[l] + (tg_r[l] - gr[l]) * k;
                }
                self.step_cnt = 1;
            } else {
                self.step_cnt += 1;
                if self.step_cnt == 6 {
                    self.step_cnt = 0;
                }
            }
            let mut out_l_sum = 0.0f32;
            let mut out_r_sum = 0.0f32;
            let mut ol = [0.0f32; 4];
            let mut orr = [0.0f32; 4];
            for l in 0..4 {
                let st: &[f32] = if sub_square { &self.sq } else { &self.saw };
                let sub = st[(((p2[l] + ofs[l]) >> 11) & 0x1fff) as usize];
                let mut osc = sub * sub_mix + self.saw[((p1[l] >> 11) & 0x1fff) as usize];
                let s_new = p3[l] + i3[l];
                let ov = s_new & 0xff000000u32;
                p3[l] = if ov == 0 { s_new } else { 0 };
                let a = (if ov == 0 { p1[l] } else { 0 }) + i1[l];
                p1[l] = if (a & 0xff000000u32) == 0 { a } else { 0 };
                let b = (if ov == 0 { p2[l] } else { 0 }) + i2[l];
                p2[l] = if (b & 0xff000000u32) == 0 { b } else { 0 };
                let mut x = (((osc * fm[l]) + osc) + -0.349999994f32 + nz[l]) * aenv[l];
                let gg = g[l];
                let qq = res[l];
                Self::stage4(&mut s1[l], &mut s2[l], &mut s3[l], &mut y[l], gg, x - fbm[l] * qq);
                let y1 = y[l];
                Self::stage4(&mut s1[l], &mut s2[l], &mut s3[l], &mut y[l], gg, x - ((yp[l] + y1) * 0.5) * qq);
                let y2 = y[l];
                x = x - ((y1 + y2) * 0.5) * qq;
                Self::stage4(&mut s1[l], &mut s2[l], &mut s3[l], &mut y[l], gg, x);
                yp[l] = y[l];
                fbm[l] = (y2 + y[l]) * 0.5;
                let mut o = y[l] * w[0] + s2[l] * w[1];
                o = o + (y[l] - s3[l]) * w[2];
                o = o + (x - y[l]) * w[3];
                ol[l] = o * gl[l];
                orr[l] = o * gr[l];
                let _ = &mut osc;
            }
            out_l_sum = ((ol[1] + ol[0]) + ol[2]) + ol[3];
            out_r_sum = ((orr[1] + orr[0]) + orr[2]) + orr[3];
            if first {
                out_l[i] = out_l_sum;
                out_r[i] = out_r_sum;
            } else {
                out_l[i] = out_l_sum + out_l[i];
                out_r[i] = out_r_sum + out_r[i];
            }
        }
        for l in 0..4 {
            let v = &mut self.voices[vs[l]];
            v.s1 = s1[l];
            v.s2 = s2[l];
            v.s3 = s3[l];
            v.y = y[l];
            v.yp = yp[l];
            v.fb = fbm[l];
            v.f_c = fenv[l];
            v.cut = cut[l];
            v.a_c = aenv[l];
            v.g_l = gl[l];
            v.g_r = gr[l];
            v.ph1 = p1[l];
            v.ph2 = p2[l];
            v.ph3 = p3[l];
        }
    }

    pub fn build_list(&mut self) {
        let (mut a, mut b, mut c) = ([0i32; VOICE_COUNT], [0i32; VOICE_COUNT], [0i32; VOICE_COUNT]);
        let (mut na, mut nb, mut nc) = (0usize, 0usize, 0usize);
        let lim = self.alloc_limit();
        for j in 0..VOICE_COUNT {
            if self.voices[j].note < 0 {
                c[nc] = j as i32;
                nc += 1;
            } else if (na as i32) < lim {
                a[na] = j as i32;
                na += 1;
            } else {
                b[nb] = j as i32;
                nb += 1;
            }
        }
        let mut k = 0usize;
        for j in 0..na {
            self.list[k] = a[j];
            k += 1;
        }
        for j in 0..nb {
            self.list[k] = b[j];
            k += 1;
        }
        for j in 0..nc {
            self.list[k] = c[j];
            k += 1;
        }
        while k < self.list.len() {
            self.list[k] = VOICE_COUNT as i32;
            k += 1;
        }
        self.list_count = na as i32;
    }

    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        self.lfo_step(n as i32);
        self.build_list();
        for x in out_l[..n].iter_mut() {
            *x = 0.0;
        }
        for x in out_r[..n].iter_mut() {
            *x = 0.0;
        }
        if self.list_count <= 0 {
            self.step_cnt = 0;
        } else {
            let mut first = true;
            let mut rem = self.list_count;
            let mut k = 0usize;
            while rem > 0 {
                if rem == 1 {
                    let vi = self.list[k] as usize;
                    let mut off = 0usize;
                    let mut left = n as i32;
                    while left > 0 {
                        let m = self.chunk.min(left);
                        left -= m;
                        self.control(vi, m);
                        let mut bl = self.buf_l;
                        let mut br = self.buf_r;
                        self.render_one(vi, &mut bl[off..off + m as usize * 6], &mut br[off..off + m as usize * 6], m as usize * 6, first);
                        self.buf_l = bl;
                        self.buf_r = br;
                        off += m as usize * 6;
                    }
                    break;
                }
                let g4 = [
                    self.list[k] as usize,
                    self.list[k + 1] as usize,
                    self.list[k + 2] as usize,
                    self.list[k + 3] as usize,
                ];
                let mut off = 0usize;
                let mut left = n as i32;
                while left > 0 {
                    let m = self.chunk.min(left);
                    left -= m;
                    for &vi in g4.iter() {
                        if self.voices[vi].note >= 0 {
                            self.control(vi, m);
                        }
                    }
                    let mut bl = self.buf_l;
                    let mut br = self.buf_r;
                    self.render4(g4, &mut bl[off..off + m as usize * 6], &mut br[off..off + m as usize * 6], m as usize * 6, first);
                    self.buf_l = bl;
                    self.buf_r = br;
                    off += m as usize * 6;
                }
                first = false;
                rem -= 4;
                k += 4;
            }
            self.decimate(out_l, out_r, n);
        }
        for i in 0..n {
            out_l[i] = self.dc.tick(out_l[i]);
            out_r[i] = self.dc.tick(out_r[i]);
        }
        self.delay.tempo = self.tempo;
        let (tl, tr) = (self.delay.t_l, self.delay.t_r);
        self.delay.set_time(0, tl);
        self.delay.set_time(1, tr);
        self.effects(out_l, out_r, n);
        if self.arp_on {
            self.arp_tick(n as i32);
        }
        let tl = self.master_gain(false);
        let tr = self.master_gain(true);
        let kk = 0.00499999989f32;
        for i in 0..n {
            out_l[i] = self.mg_l * out_l[i];
            out_r[i] = out_r[i] * self.mg_r;
            self.mg_l = ((tl - self.mg_l) * kk) + self.mg_l;
            self.mg_r = ((tr - self.mg_r) * kk) + self.mg_r;
        }
    }
    fn stage1(s1: &mut f32, s2: &mut f32, s3: &mut f32, y: &mut f32, g: f32, inp: f32) {
        *s1 = *s1 + (inp - *s1) * g;
        *s2 = *s2 + (*s1 - *s2) * g;
        *s3 = *s3 + (*s2 - *s3) * g;
        let t4 = (*s3 - *y) * g + *y;
        let mut m = maxss(t4, 0.0);
        m = m * m;
        m = m * m;
        *y = t4 / (m * 5.0 + 1.0);
    }

    pub fn render_one(&mut self, vi: usize, out_l: &mut [f32], out_r: &mut [f32], n6: usize, first: bool) {
        self.sub_mix = self.sub_inv * self.sub_lvl;
        let sub_mix = self.sub_mix;
        let (mut s1, mut s2, mut s3, mut y, mut yp, mut fbm);
        let (mut p1, mut p2, mut p3);
        let (i1, i2, i3, ofs);
        let (mut fenv, mut cut, mut aenv, mut gl, mut gr);
        let (fe0, nl, res);
        {
            let v = &self.voices[vi];
            s1 = v.s1;
            s2 = v.s2;
            s3 = v.s3;
            y = v.y;
            yp = v.yp;
            fbm = v.fb;
            p1 = v.ph1;
            p2 = v.ph2;
            p3 = v.ph3;
            i1 = v.inc1;
            i2 = v.inc2;
            i3 = v.inc3;
            ofs = v.sub_ofs;
            fenv = v.f_c;
            cut = v.cut;
            aenv = v.a_c;
            gl = v.g_l;
            gr = v.g_r;
            fe0 = v.f_amt;
            nl = v.noise;
            res = v.res;
        }
        let k = 176.400009f32 / (self.fs as f32);
        let mut g = minss(((fe0 * fenv) + 1.0) * cut, self.max_cut);
        let mut nz = (u01(self.rng1) - 0.5) * nl;
        self.rng1 = lcg(self.rng1);
        let mut fm = 0.0f32;
        let sub_square = self.sub_square;
        let (cut_t, f_t, f_k, a_t, a_k, tg_l, tg_r) = {
            let v = &self.voices[vi];
            (v.cut_t, v.f_t, v.f_k, v.a_t, v.a_k, v.tg_l, v.tg_r)
        };
        for i in 0..n6 {
            if self.step_cnt == 0 {
                for q in 0..4 {
                    self.mix_w[q] = (self.mix_t[q] - self.mix_w[q]) * k + self.mix_w[q];
                }
                g = minss(((fe0 * fenv) + 1.0) * cut, self.max_cut);
                let u = u01(self.rng1) - 0.5;
                self.rng1 = lcg(self.rng1);
                fm = u * 0.0599999987f32;
                nz = u * nl;
                cut = cut + (cut_t - cut) * k;
                fenv = minss((f_t - fenv) * f_k + fenv, 1.0);
                aenv = minss((a_t - aenv) * a_k + aenv, 1.0);
                gr = gr + (tg_r - gr) * k;
                gl = gl + (tg_l - gl) * k;
                self.step_cnt = 1;
            } else {
                self.step_cnt += 1;
                if self.step_cnt == 6 {
                    self.step_cnt = 0;
                }
            }
            let st: &[f32] = if sub_square { &self.sq } else { &self.saw };
            let mut osc = st[(((p2 + ofs) >> 11) & 0x1fff) as usize] * sub_mix;
            let s_new = p3 + i3;
            let ov = s_new & 0xff000000u32;
            p3 = if ov == 0 { s_new } else { 0 };
            osc = osc + self.saw[((p1 >> 11) & 0x1fff) as usize];
            {
                let a = (if ov == 0 { p1 } else { 0 }) + i1;
                p1 = if (a & 0xff000000u32) == 0 { a } else { 0 };
                let b = (if ov == 0 { p2 } else { 0 }) + i2;
                p2 = if (b & 0xff000000u32) == 0 { b } else { 0 };
            }
            osc = osc * (fm + 1.0);
            let mut x = (((osc as f64 - 0.34999999999999998) as f32) + nz) * aenv;
            Self::stage1(&mut s1, &mut s2, &mut s3, &mut y, g, x - fbm * res);
            let h1 = y * 0.5;
            Self::stage1(&mut s1, &mut s2, &mut s3, &mut y, g, x - ((yp * 0.5) + h1) * res);
            let h2 = y * 0.5;
            x = x - (h1 + h2) * res;
            Self::stage1(&mut s1, &mut s2, &mut s3, &mut y, g, x);
            yp = y;
            fbm = y * 0.5 + h2;
            let mut o = (x - y) * self.mix_w[3];
            o = o + (y - s3) * self.mix_w[2];
            o = o + (y * self.mix_w[0] + s2 * self.mix_w[1]);
            let lo = o * gl;
            let ro = o * gr;
            if first {
                out_l[i] = lo;
                out_r[i] = ro;
            } else {
                out_l[i] = lo + out_l[i];
                out_r[i] = ro + out_r[i];
            }
        }
        let v = &mut self.voices[vi];
        v.s1 = s1;
        v.s2 = s2;
        v.s3 = s3;
        v.g_l = gl;
        v.g_r = gr;
        v.a_c = aenv;
        v.f_c = fenv;
        v.cut = cut;
        v.y = y;
        v.yp = yp;
        v.fb = fbm;
        v.ph1 = p1;
        v.ph2 = p2;
        v.ph3 = p3;
    }

    pub fn decimate(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let b0 = self.dec[0];
        let a1 = self.dec[1];
        let a2 = self.dec[2];
        for ch in 0..2 {
            let (mut x2, mut x1, mut y2, mut y1);
            if ch == 0 {
                let st = self.dst_l;
                x2 = st[0];
                x1 = st[1];
                y2 = st[2];
                y1 = st[3];
                let buf = self.buf_l;
                for i in 0..n {
                    for j in 0..6 {
                        let x = buf[i * 6 + j];
                        let yv = (((x1 + x1) + (x + x2)) * b0 - y1 * a1) - y2 * a2;
                        x2 = x1;
                        x1 = x;
                        y2 = y1;
                        y1 = yv;
                    }
                    out_l[i] = y1;
                }
                self.dst_l = [x2, x1, y2, y1];
            } else {
                let st = self.dst_r;
                x2 = st[0];
                x1 = st[1];
                y2 = st[2];
                y1 = st[3];
                let buf = self.buf_r;
                for i in 0..n {
                    for j in 0..6 {
                        let x = buf[i * 6 + j];
                        let yv = (((x1 + x1) + (x + x2)) * b0 - y1 * a1) - y2 * a2;
                        x2 = x1;
                        x1 = x;
                        y2 = y1;
                        y1 = yv;
                    }
                    out_r[i] = y1;
                }
                self.dst_r = [x2, x1, y2, y1];
            }
        }
    }

    pub fn effects(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if ((self.fs + self.fs) as i32) < self.fx_silent {
            if !self.fx_idle {
                self.chorus.reset();
                self.phaser.reset();
                self.delay.reset();
                self.reverb.reset();
            }
            self.fx_idle = true;
        } else if !self.fx_idle {
            self.chorus.run(l, r, n);
            self.phaser.run(l, r, n);
            self.delay.run(l, r, n);
            if self.reverb_on {
                self.reverb.process(l, r, n);
            }
        }
        for i in 0..n {
            if l[i].abs() > 9.99999975e-06f32 || r[i].abs() > 9.99999975e-06f32 {
                self.fx_silent = 0;
                self.fx_idle = false;
            } else {
                self.fx_silent += 1;
            }
        }
    }

    pub fn any_active(&self) -> bool {
        for j in 0..VOICE_COUNT {
            if self.voices[j].note >= 0 {
                return true;
            }
        }
        false
    }
}
