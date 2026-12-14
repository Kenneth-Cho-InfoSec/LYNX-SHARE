//! Port of `src/core/BeepMapBank.cpp`: LYNX's own BeepMap bank (21 presets). Each preset draws a small picture
//! (harmonics or log-scale notes) and encodes it into BeepMap's saved state: version 0, 15 `i32` settings, and a
//! 24-bit bottom-up BMP stream.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

struct Picture {
    w: usize,
    h: usize,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Picture {
    fn new(w: usize, h: usize) -> Self {
        let n = w * h;
        Self { w, h, left: vec![0.0; n], right: vec![0.0; n] }
    }

    fn set_stereo(&mut self, x: isize, y: isize, l: f32, r: f32) {
        if x < 0 || y < 0 || (x as usize) >= self.w || (y as usize) >= self.h {
            return;
        }
        let at = (y as usize) * self.w + (x as usize);
        self.left[at] = self.left[at].max(l.clamp(0.0, 1.0));
        self.right[at] = self.right[at].max(r.clamp(0.0, 1.0));
    }

    fn set(&mut self, x: isize, y: isize, level: f32) {
        self.set_stereo(x, y, level, level);
    }
}

struct Beep {
    frequency: i32,
    length: i32,
    scale: i32,
    blue: bool,
    grainy: bool,
    loop_on: bool,
    widen: bool,
    peak: f32,
}

impl Default for Beep {
    fn default() -> Self {
        Self {
            frequency: 7200,
            length: 2048,
            scale: 2,
            blue: false,
            grainy: false,
            loop_on: true,
            widen: false,
            peak: 0.55,
        }
    }
}

impl Beep {
    fn state(&self, p: &Picture) -> Vec<u8> {
        let root_h = (p.h as f64).sqrt();
        let mut pix = vec![0u8; p.w * p.h * 2];
        for x in 0..p.w {
            let mut sum_l = 0.0f64;
            let mut sum_r = 0.0f64;
            for y in 0..p.h {
                let at = y * p.w + x;
                sum_l += p.left[at] as f64;
                sum_r += p.right[at] as f64;
            }
            let most = sum_l.max(sum_r);
            let gain = if most <= 0.0 { 1.0 } else { (self.peak as f64 * root_h / most).min(1.0) };
            for y in 0..p.h {
                let at = y * p.w + x;
                pix[2 * at] = ((p.left[at] as f64 * gain).clamp(0.0, 1.0) * 255.0).round() as u8;
                pix[2 * at + 1] = ((p.right[at] as f64 * gain).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        let stride = (p.w * 3 + 3) / 4 * 4;
        let image_bytes = stride * p.h;
        let mut bmp = vec![0u8; 54 + image_bytes];
        bmp[0] = b'B';
        bmp[1] = b'M';
        let file_len = bmp.len() as u32;
        bmp[2..6].copy_from_slice(&file_len.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(p.w as u32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(p.h as u32).to_le_bytes());
        bmp[26] = 1;
        bmp[28] = 24;
        bmp[34..38].copy_from_slice(&(image_bytes as u32).to_le_bytes());
        for y in 0..p.h {
            let row_start = 54 + stride * (p.h - 1 - y);
            for x in 0..p.w {
                let at = y * p.w + x;
                bmp[row_start + 3 * x] = 0;
                bmp[row_start + 3 * x + 1] = pix[2 * at + 1];
                bmp[row_start + 3 * x + 2] = pix[2 * at];
            }
        }
        let settings: [i32; 15] = [
            self.frequency,
            self.length,
            self.scale,
            self.blue as i32,
            self.grainy as i32,
            self.loop_on as i32,
            self.widen as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            (p.h as i32).max(3),
        ];
        let mut s = Vec::with_capacity(68 + bmp.len());
        s.extend_from_slice(&0i32.to_le_bytes());
        for v in settings {
            s.extend_from_slice(&v.to_le_bytes());
        }
        s.extend_from_slice(&(bmp.len() as i32).to_le_bytes());
        s.extend_from_slice(&bmp);
        s
    }
}

/// The 15 `i32` settings of a saved BeepMap state, when the header and BMP length check out.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < 68 {
        return None;
    }
    let version = i32::from_le_bytes(state[0..4].try_into().ok()?);
    if version != 0 {
        return None;
    }
    let bmp_len = i32::from_le_bytes(state[64..68].try_into().ok()?);
    if bmp_len < 54 || state.len() != 68 + bmp_len as usize || &state[68..70] != b"BM" {
        return None;
    }
    Some(ParamTable::from_pairs((0..15).map(|i| {
        let v = i32::from_le_bytes(state[4 + 4 * i..8 + 4 * i].try_into().unwrap());
        (i as i32, v as f32)
    })))
}

fn make(name: &str, category: &str, tags: &[&str], build: impl FnOnce() -> Vec<u8>) -> BankPreset {
    let state = build();
    let params = table_of_state(&state).unwrap_or_default();
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
    })
}

const ORGAN_ROWS: isize = 32;
const DRAWBAR_HARMONIC: [isize; 9] = [2, 6, 4, 8, 12, 16, 20, 24, 32];

fn drawbar_level(d: i32) -> f32 {
    if d <= 0 {
        0.0
    } else {
        10.0f32.powf(-3.0 * (8 - d) as f32 / 20.0)
    }
}

fn harmonic_row(n: isize, h: isize) -> isize {
    h - n
}

fn organ(drawbars: &str, attack_length: i32, widen: bool, peak: f32) -> Vec<u8> {
    let mut p = Picture::new(1, ORGAN_ROWS as usize);
    for (i, b) in drawbars.bytes().take(9).enumerate() {
        p.set(0, harmonic_row(DRAWBAR_HARMONIC[i], ORGAN_ROWS), drawbar_level((b - b'0') as i32));
    }
    let b = Beep { scale: 2, frequency: 9600, length: attack_length, widen, peak, ..Beep::default() };
    b.state(&p)
}

fn note_harmonic_row(k: isize, h: isize) -> isize {
    h - 4 * k
}

fn waveform(odd_only: bool, rolloff: i32) -> Vec<u8> {
    let h = 64isize;
    let mut p = Picture::new(1, h as usize);
    let mut k = 1;
    while 4 * k <= h {
        if !odd_only || k % 2 == 1 {
            p.set(0, note_harmonic_row(k, h), 1.0 / k as f32);
        }
        k += 1;
    }
    let b = Beep { scale: 2, frequency: rolloff, length: 600, ..Beep::default() };
    b.state(&p)
}

struct Partial {
    harmonic: isize,
    level: f32,
    decay: f32,
}

fn struck(h: usize, partials: &[Partial], columns: usize, length: i32, widen: bool, rolloff: i32) -> Vec<u8> {
    let mut p = Picture::new(columns, h);
    for x in 0..columns {
        for q in partials {
            let lv = q.level * q.decay.powf(x as f32);
            let lean = 0.12 * (x as f32) / (columns as f32) * if q.harmonic % 2 == 0 { 1.0 } else { -1.0 };
            p.set_stereo(x as isize, harmonic_row(q.harmonic, h as isize), lv * (1.0 - lean), lv * (1.0 + lean));
        }
    }
    let b = Beep { scale: 2, frequency: rolloff, length, loop_on: false, widen, ..Beep::default() };
    b.state(&p)
}

const NOTE_ROWS: isize = 25;

fn semitone_row(semitones: isize) -> isize {
    (NOTE_ROWS - 1) / 2 - semitones
}

fn notes(length: i32, loop_on: bool) -> Beep {
    Beep { scale: 0, frequency: (NOTE_ROWS as i32 - 1) * 100, length, loop_on, ..Beep::default() }
}

fn sequence(steps: &[&[isize]], length: i32, loop_on: bool, widen: bool, fade: f32, doubled: bool) -> Vec<u8> {
    let mut p = Picture::new(steps.len(), NOTE_ROWS as usize);
    for (x, step) in steps.iter().enumerate() {
        let lv = fade.powf(x as f32);
        for &n in *step {
            p.set(x as isize, semitone_row(n), lv);
            if doubled && n - 12 >= -12 {
                p.set(x as isize, semitone_row(n - 12), 0.45 * lv);
            }
        }
    }
    let mut b = notes(length, loop_on);
    b.widen = widen;
    b.state(&p)
}

/// `lynx::banks::beepMapBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Jazz Drawbars", "Organ", &["drawbar", "jazz"], || organ("888000000", 300, false, 0.55)),
        make("Gospel Full", "Organ", &["drawbar", "full"], || organ("888800000", 300, false, 0.55)),
        make("Stops Out", "Organ", &["drawbar", "bright"], || organ("888888888", 300, false, 0.55)),
        make("Soft Flute Stop", "Organ", &["drawbar", "soft"], || organ("008400000", 1279, false, 0.55)),
        make("Reed Organ", "Organ", &["drawbar", "reed"], || organ("806000088", 600, true, 0.4)),
        make("Click Organ", "Organ", &["drawbar", "percussion"], || {
            let mut p = Picture::new(48, ORGAN_ROWS as usize);
            for x in 0..48isize {
                for i in 0..3 {
                    p.set(x, harmonic_row(DRAWBAR_HARMONIC[i], ORGAN_ROWS), drawbar_level(8));
                }
                p.set(x, harmonic_row(12, ORGAN_ROWS), 0.9 * 0.45f32.powf(x as f32));
            }
            Beep { scale: 2, frequency: 9600, length: 4096, loop_on: false, ..Beep::default() }.state(&p)
        }),
        make("Additive Saw", "Lead", &["saw", "additive"], || waveform(false, 7200)),
        make("Additive Square", "Lead", &["square", "hollow"], || waveform(true, 6000)),
        make("Sub Bass", "Bass", &["sub", "sine"], || {
            let mut p = Picture::new(1, ORGAN_ROWS as usize);
            p.set(0, harmonic_row(2, ORGAN_ROWS), 1.0);
            p.set(0, harmonic_row(4, ORGAN_ROWS), 0.35);
            p.set(0, harmonic_row(6, ORGAN_ROWS), 0.12);
            Beep { scale: 2, frequency: 4800, length: 200, ..Beep::default() }.state(&p)
        }),
        make("Pluck Bass", "Bass", &["pluck", "decay"], || {
            let q: Vec<Partial> = (1..=8)
                .map(|k| Partial { harmonic: 2 * k, level: 1.0 / k as f32, decay: 0.86f32.powf(k as f32) })
                .collect();
            struck(ORGAN_ROWS as usize, &q, 24, 1279, false, 9600)
        }),
        make("Music Box", "Keys", &["bell", "tine"], || {
            struck(
                64,
                &[
                    Partial { harmonic: 4, level: 1.0, decay: 0.93 },
                    Partial { harmonic: 16, level: 0.45, decay: 0.85 },
                    Partial { harmonic: 40, level: 0.25, decay: 0.75 },
                    Partial { harmonic: 8, level: 0.2, decay: 0.9 },
                ],
                40,
                1279,
                false,
                9600,
            )
        }),
        make("Tubular Bell", "Keys", &["bell", "long"], || {
            struck(
                64,
                &[
                    Partial { harmonic: 2, level: 0.5, decay: 0.95 },
                    Partial { harmonic: 4, level: 1.0, decay: 0.93 },
                    Partial { harmonic: 5, level: 0.45, decay: 0.9 },
                    Partial { harmonic: 6, level: 0.5, decay: 0.91 },
                    Partial { harmonic: 10, level: 0.35, decay: 0.86 },
                    Partial { harmonic: 11, level: 0.3, decay: 0.85 },
                    Partial { harmonic: 17, level: 0.25, decay: 0.8 },
                    Partial { harmonic: 27, level: 0.2, decay: 0.75 },
                ],
                40,
                3340,
                true,
                9600,
            )
        }),
        make("Glass Keys", "Keys", &["glass", "electric"], || {
            struck(
                64,
                &[
                    Partial { harmonic: 4, level: 1.0, decay: 0.92 },
                    Partial { harmonic: 8, level: 0.3, decay: 0.9 },
                    Partial { harmonic: 28, level: 0.35, decay: 0.7 },
                    Partial { harmonic: 56, level: 0.2, decay: 0.6 },
                ],
                32,
                2048,
                true,
                8400,
            )
        }),
        make("Breathing Pad", "Pad", &["morph", "slow"], || {
            let (h, w) = (64usize, 16usize);
            let mut p = Picture::new(w, h);
            for x in 0..w {
                let t = 0.5 - 0.5 * (6.2831853f32 * x as f32 / w as f32).cos();
                for k in 1..=8isize {
                    let base = 1.0 / k as f32;
                    let odd = if k % 2 == 1 { 1.0 } else { t };
                    p.set_stereo(x as isize, note_harmonic_row(k, h as isize), base * odd * (1.0 - 0.3 * t), base * odd);
                }
                p.set(x as isize, harmonic_row(2, h as isize), 0.5);
            }
            Beep { scale: 2, frequency: 7200, length: 4096, widen: true, ..Beep::default() }.state(&p)
        }),
        make("Beating Choir", "Pad", &["chorus", "detuned"], || {
            let mut p = Picture::new(1, 7);
            for y in 0..7isize {
                let (l, r) = if y == 3 { (1.0, 1.0) } else { (0.75 - 0.05 * y as f32, 0.45 + 0.05 * y as f32) };
                p.set_stereo(0, y, l, r);
            }
            Beep { scale: 0, frequency: 36, length: 4096, widen: true, ..Beep::default() }.state(&p)
        }),
        make("Major Arp", "Arp", &["arpeggio", "major"], || {
            sequence(&[&[0], &[4], &[7], &[12], &[7], &[4]], 4096, true, false, 1.0, true)
        }),
        make("Minor Arp", "Arp", &["arpeggio", "minor"], || {
            sequence(&[&[0], &[3], &[7], &[10], &[12], &[10], &[7], &[3]], 3600, true, true, 1.0, true)
        }),
        make("Minor Stab", "Chord", &["chord", "stab", "minor"], || {
            let chord: &[isize] = &[0, 3, 7, 12];
            let steps = vec![chord; 10];
            sequence(&steps, 2048, false, true, 0.7, true)
        }),
        make("Seventh Pad", "Chord", &["chord", "pad", "major 7"], || {
            sequence(&[&[-12, 0, 4, 7, 11]], 4096, true, true, 1.0, false)
        }),
        make("Rising Sweep", "FX", &["sweep", "riser"], || {
            let w = 48usize;
            let mut p = Picture::new(w, NOTE_ROWS as usize);
            for x in 0..w as isize {
                let y = NOTE_ROWS - 1 - (x * (NOTE_ROWS - 1)) / (w as isize - 1);
                p.set(x, y, 1.0);
                p.set(x, (y + 1).min(NOTE_ROWS - 1), 0.4);
            }
            let mut b = notes(2048, false);
            b.frequency = 4800;
            b.widen = true;
            b.state(&p)
        }),
        make("Grain Sparkle", "FX", &["grainy", "random"], || {
            let (w, h) = (32usize, 49usize);
            let mut p = Picture::new(w, h);
            let mut seed = 0x1234567u32;
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed
            };
            for x in 0..w as isize {
                for _ in 0..3 {
                    let y = ((next() >> 8) % h as u32) as isize;
                    let pan = ((next() >> 8) % 1000) as f32 / 1000.0;
                    p.set_stereo(x, y, 1.0 - 0.6 * pan, 0.4 + 0.6 * pan);
                }
            }
            Beep { scale: 0, frequency: 4800, length: 2600, grainy: true, widen: true, ..Beep::default() }.state(&p)
        }),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers BeepMap's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Beepmap, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 21);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Beepmap, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read = table_of_state(channel.plugin_state.vec()).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
        }
    }

    #[test]
    fn a_bad_state_has_no_table() {
        assert!(table_of_state(&[]).is_none());
        assert!(table_of_state(&[0u8; 68]).is_none());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Beepmap));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Beepmap, "BeepMap").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Beepmap);
        assert!(!default.plugin_state.is_empty());
    }
}
