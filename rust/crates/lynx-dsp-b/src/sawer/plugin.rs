//! Sawer's FL wrapper (CFLWrapper): note slots with Final levels, per-note tables, slide notes, chunking.
//! Port of `class Plugin` in `src/core/Sawer.cpp` (after PoiZone's).

use super::engine::{Engine, CHUNK_MAX, VOICE_COUNT};
use super::{i32_, state_header, PARAM_COUNT, TABLE_SIZE};
use crate::host_slide::HostSlide;

#[derive(Clone)]
pub struct Slot {
    pub on: bool,
    pub fvol: f64,
    pub fpan: f64,
    pub pitch_cents: f64,
    pub slide: HostSlide,
}

impl Default for Slot {
    fn default() -> Self {
        Self { on: false, fvol: 1.0, fpan: 0.0, pitch_cents: 0.0, slide: HostSlide::default() }
    }
}

fn law_a(pan: f64, vol: f64, l: &mut f32, r: &mut f32) {
    let t = (1.0 + pan.clamp(-1.0, 1.0)) * 0.78539816339744831;
    *l = (vol * t.cos()) as f32;
    *r = (vol * t.sin()) as f32;
}

pub fn vel_from_init_vol(iv: f64) -> i32 {
    let x = iv as f32 * 10.0 + 1.0;
    let v = ((x as f64).ln() as f32 * 0.328458726) * 127.0;
    i32_(v as f64).clamp(0, 127)
}

pub struct Plugin {
    pub eng: Engine,
    pub slots: [Slot; 128],
    pub pan_law: bool,
}

impl Default for Plugin {
    fn default() -> Self {
        Self { eng: Engine::new(), slots: std::array::from_fn(|_| Slot::default()), pan_law: true }
    }
}

impl Plugin {
    pub fn default_param(i: i32) -> f32 {
        match i {
            0 | 1 | 6 | 7 | 0x12 | 0x27 | 0x30 | 0x40 | 0x42 | 0x43 | 0x44 | 0x45 | 0x48 | 0x4e | 0x4f | 0x50 | 0x51 | 0x52
            | 0x53 => 0.5,
            3 | 4 | 0x11 | 0x21 | 0x22 | 0x23 | 0x2a | 0x3f | 0x4a => 1.0,
            0xf | 0x31 | 0x3d => 0.25,
            0x32 | 0x34 | 0x3c => 0.300000012,
            0x35 => 0.200000003,
            0x36 => 0.699999988,
            0x38 => 0.600000024,
            0x3a | 0x3b => 0.400000006,
            0x4b => 8.0,
            0x4c => 2.0,
            _ => 0.0,
        }
    }

    pub fn construct(&mut self) {
        self.eng.set_param(75, (24.0f64 * 0.25 - 1.0) as f32);
        for i in 0..PARAM_COUNT as i32 {
            let v = Self::default_param(i);
            self.eng.set_param(i, v);
        }
        self.eng.set_rate(44100.0);
    }

    pub fn load_state(&mut self, s: &[u8]) {
        if !state_header(s) {
            return;
        }
        for i in 0..PARAM_COUNT {
            let v = super::f32_from(&s[12 + 4 * i..]);
            self.eng.set_param(i as i32, v);
        }
        for i in 0x4e..0x60i32 {
            let v = self.eng.p[i as usize];
            self.eng.apply(i, v);
        }
    }

    pub fn init(&mut self, state: &[u8], table: &[f32], fs: f64, max_poly: i32) {
        self.eng.set_table(table);
        self.construct();
        self.load_state(state);
        if i32_(self.eng.fs) != i32_(fs) {
            self.eng.set_rate(fs);
        }
        self.eng.npoly = if max_poly == 0 {
            self.eng.max_voices
        } else {
            max_poly.min(self.eng.max_voices)
        };
        let _ = TABLE_SIZE;
    }

    pub fn follow_pitch(&mut self, now: f32) {
        for h in self.slots.iter_mut() {
            if h.on {
                h.slide.follow(now);
                if h.slide.jump != 0.0 {
                    h.slide.advance(0.0);
                }
            }
        }
    }

    pub fn note_on(&mut self, key: i32, init_vol: f64, fvol: f64, fpan: f64, pitch_cents: f64) {
        let key = key.clamp(0, 127);
        if self.slots[key as usize].on {
            self.eng.note_off(key);
        }
        self.slots[key as usize] = Slot { on: true, fvol, fpan, pitch_cents, slide: HostSlide::default() };
        let vel = vel_from_init_vol(init_vol);
        self.eng.note_on(key, vel);
    }

    pub fn slide(&mut self, to: f64, samples: f32) {
        for i in 0..128usize {
            if self.slots[i].on && self.eng.vel_tab[i] != 0.0 {
                let target = (to - (100.0 * i as f64 - 6000.0 + self.slots[i].pitch_cents)) as f32;
                self.slots[i].slide.start(target, samples);
            }
        }
    }

    pub fn note_off(&mut self, key: i32) {
        if key >= 0 && key < 128 && self.slots[key as usize].on {
            self.eng.note_off(key);
        }
    }

    pub fn set_levels(&mut self, key: i32, fvol: f64, fpan: f64) {
        if key >= 0 && key < 128 && self.slots[key as usize].on {
            self.slots[key as usize].fvol = fvol;
            self.slots[key as usize].fpan = fpan;
        }
    }

    pub fn tables(&mut self) {
        let mut cl = 0.0f32;
        let mut cr = 0.0f32;
        let mut cp = 0.0f32;
        let mut first = true;
        for i in 0..128usize {
            if self.slots[i].on {
                let s = &self.slots[i];
                if self.pan_law {
                    law_a(s.fpan, s.fvol, &mut cl, &mut cr);
                } else {
                    cl = s.fvol as f32;
                    cr = cl;
                }
                let fp = if s.slide.cents != 0.0 {
                    (100.0 * i as f64 - 6000.0 + s.pitch_cents + s.slide.cents as f64) as f32
                } else {
                    (100.0 * i as f64 - 6000.0 + s.pitch_cents) as f32
                };
                cp = (fp as f64 * 0.01 - i as f64 + 60.0) as f32;
                if first {
                    for j in 0..i {
                        self.eng.host_tl[j] = cl;
                        self.eng.host_tr[j] = cr;
                        self.eng.host_t[j] = cp;
                    }
                    first = false;
                }
            }
            self.eng.host_tl[i] = cl;
            self.eng.host_tr[i] = cr;
            self.eng.host_t[i] = cp;
        }
    }

    pub fn idle(&self) -> bool {
        if self.eng.any_active() || !self.eng.arp_stopped {
            return false;
        }
        if !self.eng.fx_idle && (self.eng.chorus.on || self.eng.phaser.on || self.eng.delay.on || self.eng.reverb_on) {
            return false;
        }
        !self.slots.iter().any(|s| s.on)
    }

    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize, song_beats: f64) {
        for s in self.slots.iter_mut() {
            if s.slide.moving() {
                let nn = n as f32;
                s.slide.advance_first(nn);
            }
        }
        self.tables();
        let mut tpos = song_beats;
        self.eng.playing = song_beats >= 0.0;
        let mut l = [0.0f32; CHUNK_MAX];
        let mut r = [0.0f32; CHUNK_MAX];
        let mut c0 = 0usize;
        while c0 < n {
            let cn = CHUNK_MAX.min(n - c0);
            if self.eng.playing {
                self.eng.songpos = tpos;
            }
            self.eng.process(&mut l[..cn], &mut r[..cn], cn);
            if self.eng.playing {
                tpos = tpos + self.eng.tempo * 0.016666666666666666 * cn as f64 * (1.0 / self.eng.fs);
            }
            for i in 0..cn {
                out_l[c0 + i] += l[i];
                out_r[c0 + i] += r[i];
            }
            c0 += CHUNK_MAX;
        }
        for key in 0..128usize {
            if self.slots[key].on && self.eng.vel_tab[key] == 0.0 {
                let mut sounding = false;
                for j in 0..VOICE_COUNT {
                    if self.eng.voices[j].note == key as i32 {
                        sounding = true;
                        break;
                    }
                }
                if !sounding {
                    self.slots[key].on = false;
                }
            }
        }
    }
}
