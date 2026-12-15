//! Property tests for the instrument renderers: bounded random parameters and
//! block sizes never panic, the output stays finite, the render stays inside
//! `n`, block splits agree, reset is idempotent and the mono/stereo laws hold.
//!
//! The generators are a small deterministic xorshift, so every failure
//! reproduces from its seed.

use crate::bass_drum::BassDrumInstrument;
use crate::drum_synth_live::{
    key_to_slot, DrumSynthInstrument, DRUM_SYNTH_PATCHES, DRUM_SYNTH_PATCH_PARAMS,
};
use crate::drumaxx::{set_param as drumaxx_set_param, DrumaxxInstrument, PARAM_COUNT as DRUMAXX_PARAMS};
use crate::file_provider::MemoryFiles;
use crate::fruit_kick::{set_param as fruit_kick_set_param, FruitKickInstrument};
use lynx_core::cowvector::CowVector;
use lynx_core::song::ChannelDef;
use lynx_instruments::Instrument;

/// Sentinel left in the guard region after `n`: a render that writes past `n`
/// trips the check. The first `n` samples start at zero, as the host hands
/// them over: `Instrument::render` adds into the buffers (a quiet or finished
/// voice leaves its samples untouched), so only the region past `n` can
/// carry a sentinel.
const GUARD: f32 = 12345.678;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// One instrument behind its public `Instrument` API.
trait Fixture: Sized {
    fn build(seed: u64) -> Self;
    fn param_count() -> i32;
    fn sound_key() -> i32;
    /// 1 when the channel gain is linear in the output, 2 when it is squared.
    fn gain_exponent() -> u32;
    /// True when one noise seed is shared by every voice, in render order
    /// (DrumSynth Live): the seed each voice sees depends on the chunk size
    /// while voices overlap, exactly as in the C++.
    fn shared_voice_seed() -> bool {
        false
    }
    fn set_param(&mut self, index: i32, value: f32);
    fn note_on(&mut self, key: i32, velocity: f32);
    fn expression(&mut self, pan: f32, cents: f32);
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32);
    fn reset(&mut self);
}

fn render_checked<F: Fixture>(f: &mut F, n: usize, gl: f32, gr: f32) -> (Vec<f32>, Vec<f32>) {
    let pad = 8;
    let mut l = vec![GUARD; n + pad];
    let mut r = vec![GUARD; n + pad];
    l[..n].fill(0.0);
    r[..n].fill(0.0);
    f.render(&mut l, &mut r, n, gl, gr);
    for (side, buf) in [("left", &l), ("right", &r)] {
        for &x in &buf[n..] {
            assert_eq!(x, GUARD, "{side} written past n = {n}");
        }
        for (i, &x) in buf[..n].iter().enumerate() {
            assert!(x.is_finite(), "{side}[{i}] = {x} is not finite (n = {n}, gains {gl}/{gr})");
        }
    }
    l.truncate(n);
    r.truncate(n);
    (l, r)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, &v| m.max(v.abs()))
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0f32, |m, (&x, &y)| m.max((x - y).abs()))
}

// ---- the four instrument fixtures ----

impl Fixture for FruitKickInstrument {
    fn build(seed: u64) -> Self {
        let mut s = vec![0u8; 28]; // version 0
        let raw = [0x8000_0000u32 as i32, 3600, 0x2000_0000, 0x2000_0000, 0, 0];
        for (i, v) in raw.iter().enumerate() {
            assert!(fruit_kick_set_param(&mut s, i as i32, *v));
        }
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(s);
        ch.engine_rev = 5;
        ch.max_polyphony = if seed % 2 == 0 { 1 } else { 4 };
        ch.sampler.pitch = 0.25;
        let mut f = FruitKickInstrument::new();
        f.configure(&ch, 140.0);
        f.prepare(44100.0);
        f
    }
    fn param_count() -> i32 {
        6
    }
    fn sound_key() -> i32 {
        60
    }
    fn gain_exponent() -> u32 {
        1
    }
    fn set_param(&mut self, index: i32, value: f32) {
        Instrument::set_parameter(self, index, value);
    }
    fn note_on(&mut self, key: i32, velocity: f32) {
        Instrument::note_on(self, key, velocity);
    }
    fn expression(&mut self, pan: f32, cents: f32) {
        Instrument::set_next_note_expression(self, pan, cents, false);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        Instrument::render(self, left, right, n, gl, gr);
    }
    fn reset(&mut self) {
        Instrument::transport_reset(self);
    }
}

impl Fixture for BassDrumInstrument {
    fn build(seed: u64) -> Self {
        let mut s = vec![0u8; 0x50C + 23 * 4];
        s[..4].copy_from_slice(b"SSLF");
        s[8..12].copy_from_slice(&0x4b696b31i32.to_le_bytes()); // "1kiK"
        for i in 0..23 {
            s[0x50C + 4 * i..0x50C + 4 * i + 4].copy_from_slice(&0.5f32.to_le_bytes());
        }
        let pcm: Vec<i16> = (0..1024)
            .map(|i| (((i as f64 / 1024.0) * std::f64::consts::TAU).sin() * 32767.0).round() as i16)
            .collect();
        let mut files = MemoryFiles::default();
        files.insert("/kit/sounddata", wav_bytes(&pcm));
        let mut f = BassDrumInstrument::new(Box::new(files));
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(s);
        ch.sample_path = "/kit".to_string();
        f.configure(&ch, 120.0 + seed as f64 % 40.0);
        f.prepare(48000.0);
        f
    }
    fn param_count() -> i32 {
        23
    }
    fn sound_key() -> i32 {
        60
    }
    fn gain_exponent() -> u32 {
        1
    }
    fn set_param(&mut self, index: i32, value: f32) {
        Instrument::set_parameter(self, index, value);
    }
    fn note_on(&mut self, key: i32, velocity: f32) {
        Instrument::note_on(self, key, velocity);
    }
    fn expression(&mut self, pan: f32, cents: f32) {
        Instrument::set_next_note_expression(self, pan, cents, false);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        Instrument::render(self, left, right, n, gl, gr);
    }
    fn reset(&mut self) {
        Instrument::transport_reset(self);
    }
}

fn drumaxx_state(seed: u64) -> Vec<u8> {
    let pad_count = 16usize;
    let size = 4 + 0x100 + 4 * DRUMAXX_PARAMS + pad_count * 0x402 + 0x800 + pad_count;
    let mut s = Vec::with_capacity(8 + size);
    s.extend_from_slice(b"SSLF");
    s.extend_from_slice(&(size as u32).to_le_bytes());
    s.extend_from_slice(&0x444d5333u32.to_le_bytes()); // DMS3
    s.extend_from_slice(&[0u8; 0x100]);
    for i in 0..DRUMAXX_PARAMS {
        s.extend_from_slice(&(i as f32).to_le_bytes());
    }
    s.resize(8 + size, 0);
    let mut rng = Rng::new(seed);
    // pads 1…15 get random settings on their own keys (the random-parameter stress)
    for pad in 1..pad_count {
        for j in 0..44 {
            drumaxx_set_param(&mut s, (44 * pad + j) as i64, rng.unit());
        }
        drumaxx_set_param(&mut s, (44 * pad + 2) as i64, 0.0); // not muted
        drumaxx_set_param(&mut s, (44 * pad + 3) as i64, 0.0); // not soloed
        drumaxx_set_param(&mut s, (44 * pad + 4) as i64, pad as f32); // not key 36
    }
    // pad 0: the known audible play settings on key 36, centred
    for j in 0..44 {
        drumaxx_set_param(&mut s, j as i64, 0.0);
    }
    for (j, v) in [
        (0, 0.5),
        (1, 0.5),
        (4, 36.0),
        (7, 0.5),
        (8, 0.5),
        (9, 0.5),
        (11, 0.5),
        (12, 0.5),
        (13, 0.5),
        (14, 0.5),
        (15, 0.5),
        (16, 0.5),
        (17, 0.5),
        (20, 0.5),
        (21, 0.5),
        (22, 0.5),
        // the MID/HIGH section at its neutral 0.5: left at 0 these are the
        // -16 dB / -18 dB extremes (and a fast-decaying mid envelope), which
        // attenuate the hit below audibility (peak ~3e-5)
        (23, 0.5),
        (24, 0.5),
        (25, 0.5),
        (26, 0.5),
        (27, 0.5),
        (28, 0.5),
        (29, 0.5),
        (30, 0.5),
        (31, 0.5),
    ] {
        drumaxx_set_param(&mut s, j as i64, v);
    }
    drumaxx_set_param(&mut s, 0x2c1, 0.5); // master level
    drumaxx_set_param(&mut s, 0x2c3, 0.0); // EQ off: no master nonlinearity
    drumaxx_set_param(&mut s, 0x2cc, 0.0); // limiter off
    s
}

impl Fixture for DrumaxxInstrument {
    fn build(seed: u64) -> Self {
        let mut f = DrumaxxInstrument::new();
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(drumaxx_state(seed));
        f.configure(&ch, 120.0);
        f.prepare(48000.0);
        f
    }
    fn param_count() -> i32 {
        DRUMAXX_PARAMS as i32
    }
    fn sound_key() -> i32 {
        36
    }
    fn gain_exponent() -> u32 {
        1
    }
    fn set_param(&mut self, index: i32, value: f32) {
        Instrument::set_parameter(self, index, value);
    }
    fn note_on(&mut self, key: i32, velocity: f32) {
        Instrument::note_on(self, key, velocity);
    }
    fn expression(&mut self, pan: f32, cents: f32) {
        Instrument::set_next_note_expression(self, pan, cents, false);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        Instrument::render(self, left, right, n, gl, gr);
    }
    fn reset(&mut self) {
        Instrument::transport_reset(self);
    }
}

fn drumsynth_channel(seed: u64) -> ChannelDef {
    let mut rng = Rng::new(seed ^ 0x5EED);
    let mut ch = ChannelDef::default();
    ch.sample_path = "lynxdata:drumsynth/1".to_string(); // LYNX's own waves
    let mut p = vec![0.0f32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
    for v in &mut p {
        *v = (rng.unit() * 127.0).round();
    }
    for slot in 0..DRUM_SYNTH_PATCHES {
        let base = slot * DRUM_SYNTH_PATCH_PARAMS;
        p[base + 15] = -1.0; // no recorded wave
        p[base + 34] = -1.0; // no morph target
        p[base + 1] = 0.0; // centred, for the channel laws
    }
    // a clearly audible patch on key 60 (slot 12)
    let base = key_to_slot(60) as usize * DRUM_SYNTH_PATCH_PARAMS;
    p[base] = 128.0; // level
    p[base + 4] = 128.0; // cutoff
    p[base + 7] = 100.0; // amp decay
    p[base + 8] = 100.0; // amp level
    p[base + 13] = 100.0;
    p[base + 24] = 0.0; // Mono
    p[base + 32] = 1.0; // noise band
    ch.model_params = p;
    ch
}

impl Fixture for DrumSynthInstrument {
    fn build(seed: u64) -> Self {
        let mut f = DrumSynthInstrument::new(Box::new(crate::file_provider::NoFiles));
        let ch = drumsynth_channel(seed);
        f.configure(&ch, 120.0);
        f.prepare(48000.0);
        f
    }
    fn param_count() -> i32 {
        (DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS) as i32
    }
    fn sound_key() -> i32 {
        60
    }
    fn gain_exponent() -> u32 {
        2
    }
    fn shared_voice_seed() -> bool {
        true
    }
    fn set_param(&mut self, index: i32, value: f32) {
        Instrument::set_parameter(self, index, value);
    }
    fn note_on(&mut self, key: i32, velocity: f32) {
        Instrument::note_on(self, key, velocity);
    }
    fn expression(&mut self, pan: f32, cents: f32) {
        Instrument::set_next_note_expression(self, pan, cents, false);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        Instrument::render(self, left, right, n, gl, gr);
    }
    fn reset(&mut self) {
        Instrument::transport_reset(self);
    }
}

fn wav_bytes(pcm: &[i16]) -> Vec<u8> {
    let mut o = Vec::new();
    let bytes = (pcm.len() * 2) as u32;
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + bytes).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&44100u32.to_le_bytes());
    o.extend_from_slice(&(44100u32 * 2).to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&bytes.to_le_bytes());
    for s in pcm {
        o.extend_from_slice(&s.to_le_bytes());
    }
    o
}

// ---- the properties ----

/// Random bounded parameters, keys, velocities, expressions, gains and block
/// sizes (0 included): no panic, finite output, nothing written past `n`.
fn random_parameters_never_panic<F: Fixture>(seed: u64, rounds: usize) {
    let mut rng = Rng::new(seed);
    for round in 0..rounds {
        let mut f = Box::new(F::build(rng.next()));
        for _ in 0..48 {
            let i = rng.below(F::param_count() as usize) as i32;
            f.set_param(i, rng.unit());
        }
        // the edges of the bounded range, and values outside it
        for &v in &[0.0, 1.0, -1.0, 2.0, f32::MIN_POSITIVE] {
            let i = rng.below(F::param_count() as usize) as i32;
            f.set_param(i, v);
        }
        f.expression(rng.range(-2.0, 2.0), rng.range(-4800.0, 4800.0));
        f.note_on(rng.range(-50.0, 180.0) as i32, rng.range(-0.5, 1.5));
        f.note_on(F::sound_key(), rng.unit());
        let total = 2048;
        let mut pos = 0;
        while pos < total {
            let n = rng.below(257).min(total - pos);
            let gl = rng.range(-1.0, 1.0);
            let gr = rng.range(-1.0, 1.0);
            render_checked(&mut *f, n, gl, gr);
            pos += n.max(1);
        }
        f.reset();
        let _ = round;
    }
}

fn schedule<F: Fixture>(
    seed: u64,
    block: usize,
    total: usize,
    events: &[(usize, i32, f32)],
) -> (Vec<f32>, Vec<f32>) {
    let mut f = Box::new(F::build(seed));
    let mut l = vec![0.0f32; total];
    let mut r = vec![0.0f32; total];
    let (mut pos, mut next) = (0usize, 0usize);
    while pos < total {
        while next < events.len() && events[next].0 == pos {
            f.note_on(events[next].1, events[next].2);
            next += 1;
        }
        let until = if next < events.len() { events[next].0 } else { total };
        let n = block.min(until - pos).min(total - pos);
        f.render(&mut l[pos..pos + n], &mut r[pos..pos + n], n, 1.0, 1.0);
        pos += n;
    }
    (l, r)
}

/// 64 / 128 / 512 sample splits render the same signal within tolerance.
/// A shared-seed instrument (DrumSynth Live) interleaves its voices' noise
/// by chunk, as the C++ does, so the split law is checked on one voice.
fn block_splits_agree<F: Fixture>(seed: u64) {
    let key = F::sound_key();
    let events: &[(usize, i32, f32)] = if F::shared_voice_seed() {
        &[(0usize, key, 0.9f32)]
    } else {
        &[(0usize, key, 0.9f32), (777, key + 2, 0.7), (1500, key, 0.5)]
    };
    let total = 4096;
    let (l512, r512) = schedule::<F>(seed, 512, total, &events);
    let p = peak(&l512).max(peak(&r512));
    assert!(p > 1e-4, "the block test needs sound, peak {p}");
    let tol = 1e-3 * p + 1e-6;
    for block in [64usize, 128] {
        let (l, r) = schedule::<F>(seed, block, total, &events);
        let d = max_diff(&l, &l512).max(max_diff(&r, &r512));
        assert!(d <= tol, "block {block} differs by {d} (peak {p}, tolerance {tol})");
    }
}

/// A second reset changes nothing a first reset did not.
fn reset_is_idempotent<F: Fixture>(seed: u64) {
    let mut a = Box::new(F::build(seed));
    let mut b = Box::new(F::build(seed));
    for f in [&mut a, &mut b] {
        f.note_on(F::sound_key(), 0.8);
        render_checked(&mut **f, 512, 1.0, 1.0);
    }
    a.reset();
    b.reset();
    b.reset();
    for _ in 0..4 {
        let (la, ra) = render_checked(&mut *a, 300, 1.0, 1.0);
        let (lb, rb) = render_checked(&mut *b, 300, 1.0, 1.0);
        assert_eq!(la, lb, "left after one reset differs from two");
        assert_eq!(ra, rb, "right after one reset differs from two");
    }
}

/// Equal gains give a symmetric pair; a hard pan silences the other side; a
/// zero gain is silent; and the equal-gain level follows the instrument's law.
fn channel_laws<F: Fixture>(seed: u64) {
    // long enough for Drumaxx's membrane model to ring up (its first 1024
    // samples peak near 2e-5; the block-split test sees the hit by 4096)
    let n = 8192;
    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (l, r) = render_checked(&mut *f, n, 1.0, 1.0);
    let p = peak(&l).max(peak(&r));
    assert!(p > 1e-4, "the channel test needs sound, peak {p}");
    let d = max_diff(&l, &r);
    assert!(d <= 1e-4 * p + 1e-6, "equal gains are not symmetric: {d} of {p}");

    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (l, r) = render_checked(&mut *f, n, 1.0, 0.0);
    assert!(peak(&l) > 1e-4, "hard left is silent");
    assert!(peak(&r) <= 1e-7, "hard left leaks right: {}", peak(&r));

    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (l, r) = render_checked(&mut *f, n, 0.0, 1.0);
    assert!(peak(&r) > 1e-4, "hard right is silent");
    assert!(peak(&l) <= 1e-7, "hard right leaks left: {}", peak(&l));

    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (l, r) = render_checked(&mut *f, n, 0.0, 0.0);
    assert_eq!(peak(&l), 0.0);
    assert_eq!(peak(&r), 0.0);

    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (full, _) = render_checked(&mut *f, n, 1.0, 1.0);
    let mut f = Box::new(F::build(seed));
    f.note_on(F::sound_key(), 0.9);
    let (half, _) = render_checked(&mut *f, n, 0.5, 0.5);
    let scale = 0.5f32.powi(F::gain_exponent() as i32);
    let i = (0..n).max_by(|&a, &b| full[a].abs().total_cmp(&full[b].abs())).unwrap();
    assert!(full[i].abs() > 0.01, "the gain test needs a loud sample, {}", full[i]);
    let want = full[i] * scale;
    assert!(
        (half[i] - want).abs() <= 1e-4 * want.abs() + 1e-6,
        "gain law: half = {}, want {want} (full {})",
        half[i],
        full[i]
    );
}

/// The drum instruments are large stack values; the default test-thread stack
/// is not enough with more than one alive, so each property runs here.
fn on_a_big_stack(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("the property thread")
        .join()
        .expect("the property");
}

macro_rules! properties {
    ($fixture:ty, $name:ident) => {
        mod $name {
            use super::*;

            #[test]
            fn random_parameters_never_panic() {
                on_a_big_stack(|| super::random_parameters_never_panic::<$fixture>(0x1234_5678_9abc_def0, 8));
            }

            #[test]
            fn block_splits_agree() {
                on_a_big_stack(|| super::block_splits_agree::<$fixture>(0x0f0f_0f0f_1234_5678));
            }

            #[test]
            fn reset_is_idempotent() {
                on_a_big_stack(|| super::reset_is_idempotent::<$fixture>(0xdead_beef_cafe_0001));
            }

            #[test]
            fn channel_laws() {
                on_a_big_stack(|| super::channel_laws::<$fixture>(0x5eed_0000_0000_0002));
            }
        }
    };
}

properties!(FruitKickInstrument, fruit_kick);
properties!(BassDrumInstrument, bass_drum);
properties!(DrumaxxInstrument, drumaxx);
properties!(DrumSynthInstrument, drum_synth_live);

#[test]
fn the_fixtures_cover_the_parameter_tables() {
    assert_eq!(<FruitKickInstrument as Fixture>::param_count(), 6);
    assert_eq!(<BassDrumInstrument as Fixture>::param_count(), 23);
    assert_eq!(<DrumaxxInstrument as Fixture>::param_count(), DRUMAXX_PARAMS as i32);
    assert_eq!(
        <DrumSynthInstrument as Fixture>::param_count() as usize,
        DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS
    );
}
