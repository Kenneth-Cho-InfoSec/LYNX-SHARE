//! Port of `src/core/BankStates.{h,cpp}` (round 168p): channel states built from parameter values for the banks of
//! FL's drum and physical-model engines — Fruit Kick's version-0 state, Plucked!'s five integers, Drumpad's and
//! Sakura's model parameters, Drumaxx's "SSLF" + DMS4 kit stream, DrumSynth Live's 120 patches — and `channelFor`,
//! the audit tool's kind-name dispatch over them. The per-bank `make` helpers in this crate inline the same encoders
//! for their presets; this module is the encoder set itself, as in the C++.

use lynx_core::cowvector::CowVector;
use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_f::drumaxx as drumaxx_engine;

use super::drum_synth::drum_synth_params;

/// `sakuraParamCount` (`core/PhysicalModels.h`): the "Skr1" state floats (0…113 are parameters).
pub const SAKURA_PARAM_COUNT: usize = 146;
/// `drumpadParamCount` (`core/PhysicalModels.h`).
pub const DRUMPAD_PARAM_COUNT: usize = 38;

const DRUMAXX_PAD_COUNT: usize = 16;
const DRUMAXX_PAD_PARAMS: usize = 44;

/// `lynx::bankstates::fruitKickState`: version 0, the six parameters, no envelope snapshot (missing values are 0).
pub fn fruit_kick_state(p: &[i32]) -> Vec<u8> {
    let mut s = Vec::with_capacity(4 + 4 * 6);
    s.extend_from_slice(&0i32.to_le_bytes()); // version 0
    for i in 0..6 {
        s.extend_from_slice(&p.get(i).copied().unwrap_or(0).to_le_bytes());
    }
    s
}

/// `lynx::bankstates::pluckedState`: the five integers, no version prefix (missing values are 0).
pub fn plucked_state(p: &[i32]) -> Vec<u8> {
    let mut s = Vec::with_capacity(4 * 5);
    for i in 0..5 {
        s.extend_from_slice(&p.get(i).copied().unwrap_or(0).to_le_bytes());
    }
    s
}

/// A Drumaxx pad (`DrumaxxPad` in `BankStates.h`): its Drumpad-style voice (38 values; Drumaxx keeps them at pad
/// offset 5…42) and the pad's own settings.
#[derive(Clone, Debug)]
pub struct DrumaxxPad {
    pub name: String,
    pub voice: Vec<f32>,
    pub volume: f32,
    pub pan: f32,
    pub key: i32,
    pub mute: bool,
}

impl Default for DrumaxxPad {
    fn default() -> Self {
        Self { name: String::new(), voice: Vec::new(), volume: 0.8, pan: 0.5, key: 36, mute: false }
    }
}

/// `lynx::bankstates::drumaxxState`: a DMS4 kit state (name, 720 parameters, 16 empty patterns with trigger key
/// 100, pad names, cut groups, output buses); unused pads stay silent (key 0, centred pan). `eq` empty = EQ off,
/// else the 8 band gains (missing bands 0.5 = 0 dB).
pub fn drumaxx_state(kit_name: &str, pads: &[DrumaxxPad], master: f32, limiter: bool, limiter_drive: f32, eq: &[f32]) -> Vec<u8> {
    let mut p = vec![0.0f32; drumaxx_engine::PARAM_COUNT];
    for k in 0..DRUMAXX_PAD_COUNT {
        let pad = &mut p[k * DRUMAXX_PAD_PARAMS..(k + 1) * DRUMAXX_PAD_PARAMS];
        pad[1] = 0.5; // pan centre
        pad[4] = 0.0; // key: an unused pad is on key 0, as in FL's Default Kit
        if k >= pads.len() {
            continue;
        }
        let src = &pads[k];
        pad[0] = src.volume;
        pad[1] = src.pan;
        pad[2] = if src.mute { 1.0 } else { 0.0 };
        pad[4] = src.key as f32;
        for (i, v) in src.voice.iter().take(38).enumerate() {
            pad[5 + i] = *v;
        }
    }
    p[0x2c1] = master;
    p[0x2c3] = if eq.is_empty() { 0.0 } else { 1.0 };
    for b in 0..8 {
        p[0x2c4 + b] = eq.get(b).copied().unwrap_or(0.5);
    }
    p[0x2cc] = if limiter { 1.0 } else { 0.0 };
    p[0x2cd] = limiter_drive;
    p[0x2ce] = 0.5;

    let mut body = Vec::new();
    body.extend_from_slice(b"4SMD"); // tag DMS4 (little-endian 0x444d5334)
    let mut name = [0u8; 256];
    let kit = kit_name.as_bytes();
    name[..kit.len().min(255)].copy_from_slice(&kit[..kit.len().min(255)]);
    body.extend_from_slice(&name);
    for v in &p {
        body.extend_from_slice(&v.to_le_bytes());
    }
    for _ in 0..DRUMAXX_PAD_COUNT {
        // empty patterns: 0x400 steps, length 16, trigger key 100
        let mut pattern = [0u8; 0x402];
        pattern[0x400] = 16;
        pattern[0x401] = 100;
        body.extend_from_slice(&pattern);
    }
    let mut names = [0u8; 0x800];
    for (k, pad) in pads.iter().take(DRUMAXX_PAD_COUNT).enumerate() {
        let n = pad.name.as_bytes();
        let len = n.len().min(127);
        names[128 * k..128 * k + len].copy_from_slice(&n[..len]);
    }
    body.extend_from_slice(&names);
    body.resize(body.len() + DRUMAXX_PAD_COUNT, 0); // cut groups
    body.resize(body.len() + DRUMAXX_PAD_COUNT, 0); // output buses (varint 0 each)

    let mut s = b"SSLF".to_vec();
    s.extend_from_slice(&(body.len() as u32).to_le_bytes());
    s.extend_from_slice(&body);
    s
}

/// `lynx::bankstates::channelFor`: a channel of `kind` ("fruitkick", "plucked", "drumpad", "sakura", "drumaxx",
/// "drumsynth") from a list of parameter values (the bank audit tool's text format); None for another kind or too
/// few values. Only the instrument's sound is set.
pub fn channel_for(kind: &str, v: &[f32], name: &str) -> Option<ChannelDef> {
    let mut def = ChannelDef::default();
    let ints = |v: &[f32]| -> Vec<i32> { v.iter().map(|&x| x as i32).collect() };
    match kind {
        "fruitkick" if v.len() >= 6 => {
            def.instrument = InstrumentKind::Fruitkick;
            def.plugin_state = CowVector::from_vec(fruit_kick_state(&ints(v)));
        }
        "plucked" if v.len() >= 5 => {
            def.instrument = InstrumentKind::Plucked;
            def.plugin_state = CowVector::from_vec(plucked_state(&ints(v)));
        }
        "drumpad" if v.len() >= DRUMPAD_PARAM_COUNT => {
            def.instrument = InstrumentKind::Drumpad;
            def.model_params = v[..DRUMPAD_PARAM_COUNT].to_vec();
        }
        "sakura" if v.len() >= 114 => {
            def.instrument = InstrumentKind::Sakura;
            def.model_params = vec![0.0; SAKURA_PARAM_COUNT];
            def.model_params[..114].copy_from_slice(&v[..114]);
        }
        "drumaxx" if !v.is_empty() && v.len() % 41 == 0 => {
            // per pad: key, volume, pan, the 38 voice values (Drumpad's)
            def.instrument = InstrumentKind::Drumaxx;
            let mut pads = Vec::new();
            let mut at = 0;
            while at + 41 <= v.len() && pads.len() < DRUMAXX_PAD_COUNT {
                pads.push(DrumaxxPad {
                    key: v[at] as i32,
                    volume: v[at + 1],
                    pan: v[at + 2],
                    voice: v[at + 3..at + 41].to_vec(),
                    ..DrumaxxPad::default()
                });
                at += 41;
            }
            def.plugin_state = CowVector::from_vec(drumaxx_state(
                if name.is_empty() { "LYNX" } else { name },
                &pads,
                0.38,
                true,
                0.3,
                &[],
            ));
        }
        "drumsynth" if !v.is_empty() && v.len() % 39 == 0 => {
            // per patch: key, the 38 patch integers
            def.instrument = InstrumentKind::Drumsynth;
            let mut patches = Vec::new();
            let mut at = 0;
            while at + 39 <= v.len() {
                let mut values = [0i32; 38];
                for (i, slot) in values.iter_mut().enumerate() {
                    // std::lround: half away from zero, as f32::round
                    *slot = v[at + 1 + i].round() as i32;
                }
                patches.push((v[at] as i32, values));
                at += 39;
            }
            def.model_params = drum_synth_params(&patches);
        }
        _ => return None,
    }
    Some(def)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_dsp_f::drum_synth_live::{key_to_slot, DRUM_SYNTH_EDITOR_KEY_INDEX, DRUM_SYNTH_PATCH_PARAMS};
    use lynx_dsp_f::fruit_kick;

    fn i32s(state: &[u8]) -> Vec<i32> {
        state.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect()
    }

    #[test]
    fn fruitkick_and_plucked_states_match_the_cpp_layout() {
        // tests/Design168pTests.inc:77-91 (channelFor + the engines' usable-state checks)
        let kick = channel_for("fruitkick", &[100.0, -500.0, 70.0, 130.0, 20.0, 5.0], "").unwrap();
        assert_eq!(kick.instrument, InstrumentKind::Fruitkick);
        let state = kick.plugin_state.vec();
        assert!(fruit_kick::state_usable(state));
        assert_eq!(fruit_kick::param(state, 1), -500);
        assert_eq!(i32s(state), vec![0, 100, -500, 70, 130, 20, 5]);

        let pluck = channel_for("plucked", &[200.0, 30.0, 1.0, 0.0, 1.0], "").unwrap();
        assert_eq!(pluck.instrument, InstrumentKind::Plucked);
        assert_eq!(i32s(pluck.plugin_state.vec()), vec![200, 30, 1, 0, 1]);

        // short lists pad with 0 in the state builders, but channelFor refuses them
        assert_eq!(i32s(&fruit_kick_state(&[7])), vec![0, 7, 0, 0, 0, 0, 0]);
        assert_eq!(i32s(&plucked_state(&[7, 8])), vec![7, 8, 0, 0, 0]);
        assert!(channel_for("fruitkick", &[1.0; 5], "").is_none());
        assert!(channel_for("plucked", &[1.0; 4], "").is_none());
    }

    #[test]
    fn drumaxx_state_carries_names_mute_and_the_master_section() {
        // tests/Design168pTests.inc:92-107
        let mut pads = vec![DrumaxxPad::default(), DrumaxxPad::default(), DrumaxxPad::default()];
        pads[2].voice = vec![0.25; 38];
        pads[2].voice[29] = 0.75; // pitch
        pads[2].name = "Third Pad".to_owned();
        pads[1].mute = true;
        let state = drumaxx_state("LYNX test", &pads, 0.38, true, 0.3, &[]);
        assert!(drumaxx_engine::state_usable(&state));
        assert_eq!(drumaxx_engine::kit_name(&state), "LYNX test");
        assert_eq!(drumaxx_engine::param(&state, (2 * 44 + 5 + 29) as i64), 0.75);
        assert_eq!(drumaxx_engine::param(&state, (5 + 29) as i64), 0.0);
        assert_eq!(drumaxx_engine::param(&state, (2 * 44) as i64), 0.8); // pad 3 volume (the C++ default)
        assert_eq!(drumaxx_engine::param(&state, (44 + 2) as i64), 1.0); // pad 2 muted
        assert_eq!(drumaxx_engine::pad_name(&state, 2), "Third Pad");
        assert_eq!(drumaxx_engine::param(&state, 0x2c1), 0.38);
        assert_eq!(drumaxx_engine::param(&state, 0x2c3), 0.0); // EQ off
        // EQ bands on: missing bands stay 0.5 (0 dB)
        let eq = drumaxx_state("K", &pads, 0.5, false, 0.0, &[0.25]);
        assert_eq!(drumaxx_engine::param(&eq, 0x2c3), 1.0);
        assert_eq!(drumaxx_engine::param(&eq, 0x2c4), 0.25);
        assert_eq!(drumaxx_engine::param(&eq, 0x2c5), 0.5);
        assert_eq!(drumaxx_engine::param(&eq, 0x2cc), 0.0); // limiter off
    }

    #[test]
    fn channel_for_dispatches_each_kind_and_refuses_the_rest() {
        // drumpad: exactly the 38 values, no plugin state
        let vals: Vec<f32> = (0..38).map(|i| i as f32).collect();
        let pad = channel_for("drumpad", &vals, "").unwrap();
        assert_eq!(pad.instrument, InstrumentKind::Drumpad);
        assert_eq!(pad.model_params, vals);
        assert!(pad.plugin_state.vec().is_empty());
        assert!(channel_for("drumpad", &vals[..37], "").is_none());

        // sakura: 114 values into 146 parameters, the rest zero
        let mut v = vec![0.5f32; 114];
        v[0] = 0.8325;
        let sak = channel_for("sakura", &v, "").unwrap();
        assert_eq!(sak.instrument, InstrumentKind::Sakura);
        assert_eq!(sak.model_params.len(), SAKURA_PARAM_COUNT);
        assert_eq!(sak.model_params[0], 0.8325);
        assert!(sak.model_params[114..].iter().all(|&x| x == 0.0));
        assert!(channel_for("sakura", &v[..113], "").is_none());

        // drumaxx: 41 values per pad, kit named after the channel (default "LYNX")
        let mut v = vec![0.0f32; 41];
        v[0] = 36.0; // key
        v[1] = 0.68; // volume
        v[2] = 0.5; // pan
        let kit = channel_for("drumaxx", &v, "").unwrap();
        assert_eq!(kit.instrument, InstrumentKind::Drumaxx);
        assert_eq!(drumaxx_engine::kit_name(kit.plugin_state.vec()), "LYNX");
        assert_eq!(drumaxx_engine::param(kit.plugin_state.vec(), 4), 36.0);
        assert_eq!(drumaxx_engine::param(kit.plugin_state.vec(), 0), 0.68);
        let kit = channel_for("drumaxx", &v, "Mine").unwrap();
        assert_eq!(drumaxx_engine::kit_name(kit.plugin_state.vec()), "Mine");
        assert!(channel_for("drumaxx", &v[..40], "").is_none());
        assert!(channel_for("drumaxx", &[], "").is_none());

        // drumsynth: 39 values per patch (key + 38 integers, rounded), editor key = first patch's key
        let mut v = vec![50.0f32];
        v.extend([10.4f32; 38]);
        let dsl = channel_for("drumsynth", &v, "").unwrap();
        assert_eq!(dsl.instrument, InstrumentKind::Drumsynth);
        assert_eq!(dsl.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX], 50.0);
        let at = |key: i32, i: usize| dsl.model_params[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(key) as usize + i];
        assert_eq!(at(50, 0), 10.0); // lround(10.4)
        assert_eq!(at(51, 0), 0.0); // a silent patch: level 0
        assert!(channel_for("drumsynth", &v[..38], "").is_none());

        assert!(channel_for("no-such-kind", &[0.0; 200], "").is_none());
        assert!(channel_for("", &[0.0; 200], "").is_none());
    }
}
