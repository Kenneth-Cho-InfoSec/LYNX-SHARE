//! PoiZone's FL wrapper (CFLWrapper): note slots with their Final levels, per-note tables, chunking, slot
//! removal. Port of `class Plugin` in `src/core/PoiZone.cpp`.

use super::engine::{Engine, CHUNK_MAX};
use super::i32_;
use crate::host_slide::HostSlide;

#[derive(Clone)]
pub struct Slot {
    pub on: bool,
    pub fvol: f64,
    pub fpan: f64,
    pub pitch_cents: f64,
    pub released: bool,
    pub slide: HostSlide, // a slide note moving Final.Pitch (issue #14)
}

impl Default for Slot {
    fn default() -> Self {
        Self { on: false, fvol: 1.0, fpan: 0.0, pitch_cents: 0.0, released: false, slide: HostSlide::default() }
    }
}

fn law_a(pan: f64, vol: f64, l: &mut f32, r: &mut f32) {
    let t = (1.0 + pan.clamp(-1.0, 1.0)) * 0.78539816339744831;
    *l = (vol * t.cos()) as f32;
    *r = (vol * t.sin()) as f32;
}

pub struct Plugin {
    pub eng: Engine,
    pub fx_quiet: i64, // samples since the output last went over -120 dB (or a voice played)
    pub slots: [Slot; 128],
    pub sliding: bool,
    pub pan_law: bool,
    pub last_levels_vol: f64,
}

impl Default for Plugin {
    fn default() -> Self {
        Self {
            eng: Engine::new(),
            fx_quiet: 0,
            slots: std::array::from_fn(|_| Slot::default()),
            sliding: false,
            pan_law: true,
            last_levels_vol: -1.0,
        }
    }
}

impl Plugin {
    // the plugin is created at 44 100 Hz, the state is loaded, then the host's rate (§1.1)
    pub fn init(&mut self, state: &[u8], fs: f64, max_poly: i32) {
        self.eng.construct();
        self.eng.load_state(state);
        if i32_(self.eng.fs) != i32_(fs) {
            self.eng.set_rate(fs);
        }
        self.eng.npoly = if max_poly == 0 { self.eng.max_voices } else { max_poly };
    }

    pub fn note_on(&mut self, key: i32, init_vol: f64, fvol: f64, fpan: f64, pitch_cents: f64) {
        let key = key.clamp(0, 127);
        if self.slots[key as usize].on {
            self.eng.note_off(key);
        }
        self.slots[key as usize] =
            Slot { on: true, fvol, fpan, pitch_cents, released: false, slide: HostSlide::default() };
        let vel = super::vel_from_init_vol(init_vol);
        self.eng.note_on(key, vel);
    }
    pub fn note_off(&mut self, key: i32) {
        if key >= 0 && key < 128 && self.slots[key as usize].on {
            self.slots[key as usize].released = true;
            self.eng.note_off(key);
        }
    }
    // a slide note: every held, unreleased key glides to `to_cents` over `samples`
    pub fn slide_to(&mut self, to_cents: f64, samples: f32) {
        for i in 0..128 {
            if self.slots[i].on && !self.slots[i].released {
                let target = (to_cents - (100.0 * i as f64 - 6000.0 + self.slots[i].pitch_cents)) as f32;
                self.slots[i].slide.start(target, samples);
                self.sliding = true;
            }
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
                let fp = (100.0 * i as f64 - 6000.0
                    + if s.slide.cents != 0.0 { s.pitch_cents + s.slide.cents as f64 } else { s.pitch_cents })
                    as f32;
                cp = (fp as f64 * 0.01 - i as f64 + 60.0) as f32;
                if first {
                    for j in 0..i {
                        self.eng.host_tl[j] = cl;
                        self.eng.host_tr[j] = cr;
                        self.eng.host_t[j] = cp;
                        self.eng.host_fc[j] = 0.0;
                        self.eng.host_fr[j] = 0.0;
                    }
                    first = false;
                }
            }
            self.eng.host_tl[i] = cl;
            self.eng.host_tr[i] = cr;
            self.eng.host_t[i] = cp;
            self.eng.host_fc[i] = 0.0;
            self.eng.host_fr[i] = 0.0;
        }
    }

    pub fn idle(&self) -> bool {
        if self.eng.any_active() || !self.eng.arp_stopped {
            return false;
        }
        if (self.eng.delay.on || self.eng.chorus.on) && self.fx_quiet < (self.eng.fs * 2.0) as i64 + CHUNK_MAX as i64
        {
            return false;
        }
        !self.slots.iter().any(|s| s.on)
    }

    // one Gen_Render of n samples; song_beats >= 0 while the transport plays
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize, song_beats: f64) {
        self.tables();
        let mut tpos = song_beats;
        self.eng.playing = song_beats >= 0.0;
        let mut l = [0.0f32; CHUNK_MAX];
        let mut r = [0.0f32; CHUNK_MAX];
        let mut c0 = 0;
        while c0 < n {
            let cn = CHUNK_MAX.min(n - c0);
            if self.eng.playing {
                self.eng.songpos = tpos;
            }
            self.eng.process(&mut l[..cn], &mut r[..cn], cn);
            if self.eng.playing {
                tpos = tpos + self.eng.tempo * 0.016666666666666666 * cn as f64 * (1.0 / self.eng.fs);
            }
            let mut peak = 0.0f32;
            for i in 0..cn {
                out_l[c0 + i] += l[i];
                out_r[c0 + i] += r[i];
                peak = crate::host_slide::fmax(peak, crate::host_slide::fmax(l[i].abs(), r[i].abs()));
            }
            self.fx_quiet = if peak > 1.0e-6 || self.eng.any_active() { 0 } else { self.fx_quiet + cn as i64 };
            if self.sliding {
                // (issue #14) the slide moves the pitch table chunk by chunk
                self.sliding = false;
                for h in &mut self.slots {
                    if h.slide.moving() {
                        h.slide.advance(cn as f32);
                        self.sliding = self.sliding || h.slide.moving();
                    }
                }
                self.tables();
            }
            c0 += CHUNK_MAX;
        }
        // FUN_1800048d0: slots whose note ended and is no longer held
        for key in 0..128usize {
            if self.slots[key].on && self.eng.vel_tab[key] == 0.0 {
                let mut sounding = false;
                for j in 0..super::engine::VOICE_COUNT {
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
