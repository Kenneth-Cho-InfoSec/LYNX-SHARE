//! Port of the pure-logic surface of `src/core/Slayer.{h,cpp}` (FL Slayer):
//! the saved-state reader (record 0xD5: int version, 28 parameter integers at
//! version 0, 29 at version 1 with the mod wheel), the front-end control
//! maxima (parameter `i` is sent to the engine as `value / max`), and the
//! host-level laws of REA_rodada79 §2 — MIDI velocity from `Init.Vol`, the
//! ProcessEvent 4 pitch bend, the ProcessEvent 2 integer pan, FL's
//! ComputeLRVol pan law (`flvp::panLaw`, x87 path) behind the front-end's
//! output gains, and the key from `Final.Pitch`.
//!
//! Not ported: the engine render and `slayerDllUsable`. They need the 15
//! recorded pick excitations and the chord/glide tables read at run time
//! from the user's own analysed `Slayer_Engine.dll` (SHA-256 checked); see
//! `PORTING.md`. The DLL's x87 (64-bit, truncating) arithmetic is likewise
//! the engine's, not reproduced here.

/// Number of parameters in a version-1 state (version 0 stores the first 28).
pub const PARAM_COUNT: usize = 29;

/// The front-end's control maxima (`paramMax`): parameter `i` goes to the
/// engine as `value / max`.
pub const PARAM_MAX: [i32; PARAM_COUNT] = [
    6, 2, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 3, 65535, 65535, 65535, 65535,
    65535, 65535, 3, 15, 65535, 65535, 65535, 5, 65535, 1, 1, 127,
];

/// The front-end's control maximum of parameter `index` (1 out of range).
pub fn slayer_param_max(index: i32) -> i32 {
    if (0..PARAM_COUNT as i32).contains(&index) {
        PARAM_MAX[index as usize]
    } else {
        1
    }
}

/// Parse a saved state (C++ `parseState`): int version (0: 28 parameters
/// follow, 1: 29), then the parameter integers. Version 0's parameter 28
/// (the mod wheel) reads 0. `None` when unusable.
pub fn parse_state(state: &[u8]) -> Option<[i32; PARAM_COUNT]> {
    if state.len() < 4 {
        return None;
    }
    let version = i32::from_le_bytes([state[0], state[1], state[2], state[3]]);
    let count = match version {
        0 => 28,
        1 => 29,
        _ => 0,
    };
    if count == 0 || state.len() < 4 + 4 * count {
        return None;
    }
    let mut out = [0i32; PARAM_COUNT];
    for (i, slot) in out.iter_mut().take(count).enumerate() {
        let o = 4 + 4 * i;
        *slot = i32::from_le_bytes([state[o], state[o + 1], state[o + 2], state[o + 3]]);
    }
    Some(out)
}

/// True for an FL Slayer state the engine can read (C++ `slayerStateUsable`).
pub fn slayer_state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

/// The 29 parameters of a state as integers; empty if unusable
/// (C++ `slayerStateParams`).
pub fn slayer_state_params(state: &[u8]) -> Vec<i32> {
    match parse_state(state) {
        Some(p) => p.to_vec(),
        None => Vec::new(),
    }
}

/// MIDI velocity from `Init.Vol` as the front-end computes it (TriggerVoice):
/// `Round(ln(10·v + 1)/ln(21.551182)·127)`, ≤ 127. The inner `10·v + 1` and
/// the ratio are float32, as in the C++.
pub fn midi_velocity(init_vol: f64) -> i32 {
    let r = ((init_vol as f32 * 10.0 + 1.0) as f64).ln()
        / ((20.55118179321289f32 + 1.0f32) as f64).ln();
    let v = (r as f32 * 127.0) as f64;
    let v = v.round_ties_even();
    v.min(127.0) as i32
}

/// Key from `Final.Pitch` (cents relative to C5 = key 60, with 6000 added by
/// the front-end): `Round(pitch·0.01)` clamped 0…127.
pub fn key_from_pitch(final_pitch_plus6000: f32) -> i32 {
    let mut f = final_pitch_plus6000 * 0.009999999776482582f32;
    if f <= 0.0 {
        f = 0.0;
    }
    let k = (f as f64).round_ties_even() as i64;
    k.clamp(0, 127) as i32
}

/// ProcessEvent 4 (MIDI pitch, cents) → the pitch bend the front-end sends:
/// `MulDiv(cents, 8192, 1200) + 8192` (64-bit multiply, truncating divide),
/// 0 below 1, at most 0x3fff (REA_rodada79 §2.2).
pub fn pitch_bend(cents: i32) -> i32 {
    let mut v = (cents as i64) * 8192 / 1200 + 0x2000;
    if v < 1 {
        v = 0;
    }
    (v.min(0x3fff)) as i32
}

/// FL's channel pan as ProcessEvent 2 sends it: `(pan − 6400)/100` truncated,
/// clamped to −64…64 (LYNX keeps the channel pan as `(pan − 6400)/6400`).
pub fn midi_pan(pan: f64) -> i32 {
    let p = (pan * 6400.0).round() as i64; // llround: half away from zero
    (p / 100).clamp(-64, 64) as i32
}

/// FL's ComputeLRVol pan law (`flvp::panLaw`, the x87 path): `t = (1 + pan)·π/4`
/// in extended precision; above π/4 the FPU reduces the argument with its
/// 66-bit π, so cos t = sin(P/2 − t) with P = round(π·2^64)/2^64 (hence pan 1
/// gives a left gain of 6.1230318e-17·vol, not 0). Evaluated in f64 here,
/// which keeps every f32 result of the C++ law at these points.
pub fn pan_law(pan: f32, vol: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    let quarter: f64 = 0.7853981633974483;
    let t = (1.0 + pan as f64) * quarter;
    let (c, s) = if t > quarter {
        let hi = (0xC90FDAA22168C234u64 as f64) * f64::powi(2.0, -63);
        let lo = 3.0 * f64::powi(2.0, -65);
        let r = (hi - t) + lo;
        (r.sin(), r.cos())
    } else {
        (t.cos(), t.sin())
    };
    ((c * vol as f64) as f32, (s * vol as f64) as f32)
}

/// The front-end's output gains: host ComputeLRVol of the MIDI pan and of
/// twice the channel gain ProcessEvent 3 carries.
pub fn host_gains(pan: i32, channel_gain: f32) -> (f32, f32) {
    pan_law(pan as f32 * 0.015625, channel_gain * 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(version: i32, params: &[i32]) -> Vec<u8> {
        let mut st = Vec::new();
        st.extend_from_slice(&version.to_le_bytes());
        for p in params {
            st.extend_from_slice(&p.to_le_bytes());
        }
        st
    }

    #[test]
    fn state_reader_matches_cpp_tests() {
        // tests.cpp slayer_state: version 0 (28 params), version 1 (29, mod wheel 77)
        let mut v0 = vec![0i32; 28];
        v0[24] = 5;
        let mut v1 = vec![0i32; 29];
        v1[28] = 77;
        let (s0, s1) = (state(0, &v0), state(1, &v1));
        assert!(slayer_state_usable(&s0) && slayer_state_usable(&s1));
        assert!(!slayer_state_usable(&s0[..s0.len() - 1]));
        assert!(!slayer_state_usable(&state(2, &v1)));
        assert!(!slayer_state_usable(&[1, 2, 3]));
        assert!(!slayer_state_usable(&[]));
        let p0 = slayer_state_params(&s0);
        let p1 = slayer_state_params(&s1);
        assert_eq!(p0.len(), 29);
        assert_eq!(p0[24], 5);
        assert_eq!(p0[28], 0); // version 0 has no mod-wheel parameter
        assert_eq!(p1.len(), 29);
        assert_eq!(p1[28], 77);
        assert!(slayer_state_params(&state(2, &v1)).is_empty());
        // negative parameter integers round-trip
        let mut vn = vec![0i32; 28];
        vn[3] = -12345;
        assert_eq!(slayer_state_params(&state(0, &vn))[3], -12345);
    }

    #[test]
    fn param_maxima_match_cpp_tests() {
        // tests.cpp slayer_state
        assert_eq!(slayer_param_max(0), 6);
        assert_eq!(slayer_param_max(20), 15);
        assert_eq!(slayer_param_max(24), 5);
        assert_eq!(slayer_param_max(28), 127);
        assert_eq!(slayer_param_max(3), 65535);
        assert_eq!(slayer_param_max(1), 2);
        assert_eq!(slayer_param_max(12), 3);
        assert_eq!(slayer_param_max(19), 3);
        assert_eq!(slayer_param_max(26), 1);
        assert_eq!(slayer_param_max(29), 1);
        assert_eq!(slayer_param_max(-1), 1);
    }

    #[test]
    fn midi_velocity_matches_cpp_tests() {
        // tests.cpp slayer_state (0 → 0 note-off, full velocity → 127) and slayer_engine (vel 102)
        assert_eq!(midi_velocity(0.0), 0);
        assert_eq!(midi_velocity(1.0), 99);
        assert_eq!(midi_velocity(2.0), 126);
        assert_eq!(midi_velocity((11f64.powf(1.28) - 1.0) / 10.0), 127);
        let init_vol = (11f64.powf(1.28 * 0.8) - 1.0) / 10.0;
        assert_eq!(midi_velocity(init_vol), 102);
        assert_eq!(midi_velocity(100.0), 127); // clamped
    }

    #[test]
    fn host_levels_match_cpp_tests() {
        // tests.cpp slayer_host_levels_and_automation (REA_rodada79), pure-law cases
        assert_eq!(pitch_bend(0), 8192);
        assert_eq!(pitch_bend(100), 8874);
        assert_eq!(pitch_bend(-100), 7510);
        assert_eq!(pitch_bend(1200), 0x3fff);
        assert_eq!(pitch_bend(-1200), 0);
        assert_eq!(pitch_bend(-1199), 7);
        assert_eq!(pitch_bend(5000), 0x3fff);
        assert_eq!(midi_pan(0.0), 0);
        assert_eq!(midi_pan(1.0), 64);
        assert_eq!(midi_pan(-1.0), -64);
        assert_eq!(midi_pan(-0.5), -32);
        assert_eq!(midi_pan(99.0 / 6400.0), 0);
        assert_eq!(midi_pan(-199.0 / 6400.0), -1);
        assert_eq!(midi_pan(2.0), 64);
        // tests.cpp slayer_engine: atan2-derived channel pan → MIDI pan −26
        let pan = (0.25f64).atan2(0.5) * (4.0 / std::f64::consts::PI) - 1.0;
        assert_eq!(midi_pan(pan), -26);
        // hostGains: the front-end's own start values (volume 1 after the ×2, centre)
        let (l0, r0) = host_gains(0, 0.5);
        let (l1, r1) = host_gains(64, 1.0);
        assert_eq!(l0, 0.70710677f32);
        assert_eq!(r0, 0.70710677f32);
        assert!(l1.abs() < 1e-15f32, "{l1}");
        assert_eq!(r1, 2.0);
        // pan law extremes: hard left keeps the right at the x87 residual scale
        let (gl, gr) = pan_law(-1.0, 1.0);
        assert_eq!(gl, 1.0);
        assert_eq!(gr, 0.0);
    }

    #[test]
    fn key_from_pitch_matches_cpp_law() {
        assert_eq!(key_from_pitch(6000.0), 60); // C5
        assert_eq!(key_from_pitch(0.0), 0);
        assert_eq!(key_from_pitch(-500.0), 0); // clamped below
        assert_eq!(key_from_pitch(12700.0), 127);
        assert_eq!(key_from_pitch(99999.0), 127); // clamped above
        assert_eq!(key_from_pitch(6050.0), 60); // f32 factor is slightly below 0.01f: 60.49999… rounds down
    }
}
