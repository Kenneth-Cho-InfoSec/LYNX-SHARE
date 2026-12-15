//! LYNX's start-up sound, synthesised procedurally (no audio files): an airy whoosh that drops
//! onto a soft "pop", then a short plucked chime with a light stereo echo; and the export's
//! done-sound (issue #280). Port of `core/StartupSound.{h,cpp}`.

const TWO_PI: f64 = std::f64::consts::TAU;

// Seconds from the start of the sound to the landing "pop".
pub const IMPACT_TIME: f64 = 0.29;
pub const SOUND_LENGTH: f64 = 1.6;

// Peak level of the result (about -7 dBFS: present but not loud).
pub const PEAK_LEVEL: f32 = 0.45;

#[derive(Clone, Debug, Default)]
pub struct StereoSound {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: f64,
}

// Deterministic white noise in [-1, 1] (the same sound on every start).
struct Noise {
    state: u32,
}

impl Noise {
    fn new(state: u32) -> Self {
        Self { state }
    }

    fn next(&mut self) -> f32 {
        self.state = self.state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.state >> 8) as f64 / 8388608.0 - 1.0) as f32
    }
}

// Chamberlin state-variable filter (band-pass output).
#[derive(Default)]
struct BandPass {
    low: f64,
    band: f64,
}

impl BandPass {
    fn process(&mut self, x: f32, frequency: f64, q: f64, sample_rate: f64) -> f32 {
        let f = 2.0 * (std::f64::consts::PI * frequency.min(sample_rate * 0.2) / sample_rate).sin();
        self.low += f * self.band;
        let high = x as f64 - self.low - self.band / q;
        self.band += f * high;
        self.band as f32
    }
}

// One plucked string (Karplus-Strong with a fractional delay read) plus a sine "sheen".
fn add_pluck(
    left: &mut [f32],
    right: &mut [f32],
    sample_rate: f64,
    start: f64,
    frequency: f64,
    gain: f32,
    pan: f32,
    noise: &mut Noise,
) {
    let first = (start * sample_rate) as usize;
    let period = sample_rate / frequency;
    let size = period as usize + 4;
    let mut ring = vec![0.0f32; size];

    // excitation: a burst of low-passed noise one period long
    let mut smooth = 0.0f32;
    for r in &mut ring {
        smooth += 0.55 * (noise.next() - smooth);
        *r = smooth;
    }

    let pan_l = (0.5 * (1.0 - pan)).sqrt();
    let pan_r = (0.5 * (1.0 + pan)).sqrt();
    let decay = 0.001f64.powf(1.0 / (0.9 * frequency)); // about -60 dB after 0.9 s
    let mut write = 0usize;
    let mut previous = 0.0f32;

    for n in first..left.len() {
        // read `period` samples back (linear interpolation)
        let read_pos = write as f64 - period + size as f64;
        let i0 = read_pos as usize % size;
        let i1 = (i0 + 1) % size;
        let frac = (read_pos - read_pos.floor()) as f32;
        let delayed = ring[i0] + frac * (ring[i1] - ring[i0]);
        let out = (decay * 0.5 * (delayed + previous) as f64) as f32; // averaging = the string's damping
        previous = delayed;
        ring[write] = out;
        write = (write + 1) % size;

        let t = (n - first) as f64 / sample_rate;
        let sheen = (0.22 * (TWO_PI * frequency * t).sin() * (-t / 0.45).exp()
            + 0.05 * (TWO_PI * frequency * 2.76 * t).sin() * (-t / 0.12).exp()) as f32;
        let s = gain * (out + sheen);
        left[n] += s * pan_l;
        right[n] += s * pan_r;
    }
}

pub fn make_sound(sample_rate: f64) -> StereoSound {
    let frames = (SOUND_LENGTH * sample_rate) as usize;
    let mut sound = StereoSound { left: vec![0.0; frames], right: vec![0.0; frames], sample_rate };
    let mut noise = Noise::new(0x1a2b_3c4d);

    // 1. whoosh: band-passed noise sweeping up while it swells, cut short at the landing
    {
        let (mut band_l, mut band_r) = (BandPass::default(), BandPass::default());
        let mut noise_r = Noise::new(0x5eed_1234);
        for n in 0..frames {
            let t = n as f64 / sample_rate;
            let env = if t < IMPACT_TIME {
                (t / IMPACT_TIME).powf(2.2)
            } else {
                (-(t - IMPACT_TIME) / 0.035).exp()
            };
            if env < 1.0e-5 && t > IMPACT_TIME {
                break;
            }
            let centre = 350.0 * (3200.0f64 / 350.0).powf(1.0f64.min(t / IMPACT_TIME));
            sound.left[n] += (0.55 * env) as f32 * band_l.process(noise.next(), centre, 1.6, sample_rate);
            sound.right[n] += (0.55 * env) as f32 * band_r.process(noise_r.next(), centre * 1.08, 1.6, sample_rate);
        }
    }

    // 2. the landing: a short pitched-down thump with a soft click on top
    {
        let first = (IMPACT_TIME * sample_rate) as usize;
        let mut phase = 0.0f64;
        let mut click = 0.0f32;
        for n in first..frames {
            let t = (n - first) as f64 / sample_rate;
            if t > 0.3 {
                break;
            }
            let frequency = 70.0 + 170.0 * (-t / 0.018).exp();
            phase += TWO_PI * frequency / sample_rate;
            click += 0.35 * (noise.next() - click);
            let s = (0.9 * phase.sin() * (-t / 0.055).exp()) as f32 + click * (0.5 * (-t / 0.003).exp()) as f32;
            sound.left[n] += s;
            sound.right[n] += s;
        }
    }

    // 3. the chime: D, A and the D above, plucked one after another and spread across the stereo field
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, IMPACT_TIME + 0.012, 587.33, 0.55, -0.35, &mut noise);
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, IMPACT_TIME + 0.082, 880.00, 0.42, 0.35, &mut noise);
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, IMPACT_TIME + 0.152, 1174.66, 0.32, 0.0, &mut noise);

    // 4. a light ping-pong echo (darkened in its feedback)
    {
        let delay = (0.165 * sample_rate) as usize;
        let (mut echo_l, mut echo_r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
        let (mut tone_l, mut tone_r) = (0.0f32, 0.0f32);
        for n in delay..frames {
            tone_l += 0.45 * ((sound.right[n - delay] + 0.4 * echo_r[n - delay]) - tone_l);
            tone_r += 0.45 * ((sound.left[n - delay] + 0.4 * echo_l[n - delay]) - tone_r);
            echo_l[n] = tone_l;
            echo_r[n] = tone_r;
        }
        for n in 0..frames {
            sound.left[n] += 0.22 * echo_l[n];
            sound.right[n] += 0.22 * echo_r[n];
        }
    }

    // 5. fade out the tail and set the level
    let fade = (0.25 * sample_rate) as usize;
    for i in 0..fade.min(frames) {
        let g = i as f32 / fade as f32;
        sound.left[frames - 1 - i] *= g;
        sound.right[frames - 1 - i] *= g;
    }
    scale_to_peak(&mut sound.left, &mut sound.right);
    sound
}

pub fn make_done_sound(sample_rate: f64) -> StereoSound {
    let frames = (0.9 * sample_rate) as usize;
    let mut sound = StereoSound { left: vec![0.0; frames], right: vec![0.0; frames], sample_rate };
    let mut noise = Noise::new(0x0d0e_5eed);
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, 0.0, 587.33, 0.5, -0.3, &mut noise);
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, 0.06, 880.00, 0.42, 0.3, &mut noise);
    add_pluck(&mut sound.left, &mut sound.right, sample_rate, 0.12, 1174.66, 0.36, 0.0, &mut noise);
    let fade = (0.2 * sample_rate) as usize;
    for n in 0..frames {
        if n + fade >= frames {
            let g = (frames - 1 - n) as f32 / fade as f32;
            sound.left[n] *= g;
            sound.right[n] *= g;
        }
    }
    scale_to_peak(&mut sound.left, &mut sound.right);
    sound
}

fn scale_to_peak(left: &mut [f32], right: &mut [f32]) {
    let peak = left.iter().chain(right.iter()).fold(0.0f32, |p, &x| p.max(x.abs()));
    if peak > 0.0 {
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x *= PEAK_LEVEL / peak;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // issues190qr_280_done_sound
    #[test]
    fn done_sound() {
        let s = make_done_sound(48000.0);
        assert_eq!(s.left.len(), (0.9 * 48000.0) as usize);
        assert_eq!(s.right.len(), s.left.len());
        let peak = s.left.iter().chain(s.right.iter()).fold(0.0f32, |p, &x| p.max(x.abs()));
        assert!((peak - PEAK_LEVEL).abs() < 1.0e-4);
        assert!(s.left.last().unwrap().abs() < 1.0e-6 && s.right.last().unwrap().abs() < 1.0e-6); // (faded out: no click at its end)
        let again = make_done_sound(48000.0);
        assert_eq!(again.left, s.left); // (the same sound every time)
    }
}
