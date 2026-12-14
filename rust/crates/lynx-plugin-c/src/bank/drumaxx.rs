//! Port of `src/core/DrumBanks.cpp`'s Drumaxx kits and the Drumaxx part of `src/core/BankStates.cpp`: a preset is
//! pads of 41 values (key, volume, pan, then Drumpad's 38 voice values), written as a DMS4 kit state (256-byte kit
//! name, 720 parameters, 16 empty patterns, pad names, cut groups, output buses). The engine is `lynx-dsp-f`'s
//! `drumaxx`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_f::drumaxx;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

/// One pad record: key, volume, pan and 38 voice values (`DrumaxxPad` in `BankStates.h`).
const PAD_VALUES: usize = 41;
const VOICE_VALUES: usize = 38;
const PAD_COUNT: usize = 16;
const PAD_PARAMS: usize = 44;
const PARAM_COUNT: usize = drumaxx::PARAM_COUNT;


/// `Acoustic Mesh`: 8 pads.
const ACOUSTIC_MESH: &[f32] = &[
    // key 36
    36.0f32, 0.68f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.05f32, 0.0f32, 0.86f32, 0.55f32, 0.2f32, 0.5f32, 0.5f32, 0.68f32, 0.02f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.45f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 38
    38.0f32, 0.56f32, 0.52f32, 0.0f32, 0.0f32, 0.88f32, 0.3f32, 0.85f32, 0.0f32, 0.7f32, 0.7f32, 0.6f32, 0.5f32, 0.6f32, 0.2f32, 0.55f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.6f32, 0.65f32, 0.5f32, 0.0f32, 0.3f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 42
    42.0f32, 0.4f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.5f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.01f32, 1.0f32, 0.6f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.18f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 44
    44.0f32, 0.36f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.75f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.01f32, 1.0f32, 0.62f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 43
    43.0f32, 0.56f32, 0.4f32, 0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.1f32, 0.0f32, 0.88f32, 0.6f32, 0.3f32, 0.5f32, 0.5f32, 0.42f32, 0.04f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.45f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 45
    45.0f32, 0.52f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.1f32, 0.0f32, 0.86f32, 0.65f32, 0.3f32, 0.5f32, 0.5f32, 0.28f32, 0.04f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.4f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 37
    37.0f32, 0.44f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.15f32, 0.3f32, 0.0f32, 0.55f32, 0.85f32, 0.7f32, 0.5f32, 0.5f32, 0.07f32, 0.1f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 49
    49.0f32, 0.4f32, 0.45f32, 0.0f32, 0.0f32, 0.88f32, 0.1f32, 0.05f32, 0.0f32, 0.7f32, 0.9f32, 0.5f32, 0.5f32, 0.5f32, 0.05f32, 0.02f32, 0.3f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.2f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
];

/// `Hand Percussion`: 8 pads.
const HAND_PERCUSSION: &[f32] = &[
    // key 43
    43.0f32, 0.6f32, 0.4f32, 0.0f32, 0.0f32, 0.88f32, 0.35f32, 0.15f32, 0.0f32, 0.9f32, 0.7f32, 0.45f32, 0.3f32, 0.5f32, 0.2f32, 0.05f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 45
    45.0f32, 0.56f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.3f32, 0.12f32, 0.0f32, 0.86f32, 0.75f32, 0.5f32, 0.3f32, 0.5f32, 0.12f32, 0.05f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.35f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 38
    38.0f32, 0.56f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.05f32, 0.0f32, 0.95f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.16f32, 0.02f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.85f32, 0.5f32, 0.62f32, 0.5f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.6f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 37
    37.0f32, 0.44f32, 0.45f32, 0.0f32, 0.0f32, 0.88f32, 0.1f32, 0.05f32, 0.0f32, 0.7f32, 0.9f32, 0.5f32, 0.5f32, 0.5f32, 0.05f32, 0.02f32, 0.3f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.2f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 44
    44.0f32, 0.4f32, 0.55f32, 0.0f32, 0.0f32, 0.88f32, 0.25f32, 0.0f32, 0.0f32, 0.92f32, 1.0f32, 0.15f32, 0.5f32, 0.5f32, 0.07f32, 0.03f32, 0.35f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.62f32, 0.9f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.35f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 42
    42.0f32, 0.32f32, 0.65f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.5f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.01f32, 1.0f32, 0.6f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.18f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 36
    36.0f32, 0.6f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.5f32, 0.02f32, 0.0f32, 0.9f32, 0.45f32, 0.1f32, 0.5f32, 0.5f32, 0.82f32, 0.03f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.85f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 49
    49.0f32, 0.36f32, 0.4f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 0.2f32, 0.0f32, 0.93f32, 0.9f32, 0.9f32, 0.5f32, 0.8f32, 0.09f32, 0.35f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
];

/// `Industrial`: 8 pads.
const INDUSTRIAL: &[f32] = &[
    // key 36
    36.0f32, 0.68f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.5f32, 0.02f32, 0.0f32, 0.9f32, 0.45f32, 0.1f32, 0.5f32, 0.5f32, 0.82f32, 0.03f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.85f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 38
    38.0f32, 0.48f32, 0.45f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 0.2f32, 0.0f32, 0.93f32, 0.9f32, 0.9f32, 0.5f32, 0.8f32, 0.09f32, 0.35f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 43
    43.0f32, 0.56f32, 0.55f32, 0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.3f32, 0.0f32, 0.85f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.55f32, 0.08f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.55f32, 0.4f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 42
    42.0f32, 0.4f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.5f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.01f32, 1.0f32, 0.6f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.18f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 45
    45.0f32, 0.48f32, 0.4f32, 0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.0f32, 0.0f32, 0.92f32, 0.6f32, 0.5f32, 0.5f32, 0.5f32, 0.3f32, 0.02f32, 0.0f32, 0.5f32, 0.75f32, 0.35f32, 0.8f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 37
    37.0f32, 0.44f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.15f32, 0.3f32, 0.0f32, 0.55f32, 0.85f32, 0.7f32, 0.5f32, 0.5f32, 0.07f32, 0.1f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 44
    44.0f32, 0.36f32, 0.6f32, 0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.75f32, 0.95f32, 0.5f32, 0.5f32, 0.5f32, 0.01f32, 1.0f32, 0.62f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    // key 49
    49.0f32, 0.4f32, 0.5f32, 0.0f32, 0.0f32, 0.88f32, 0.25f32, 0.0f32, 0.0f32, 0.92f32, 1.0f32, 0.15f32, 0.5f32, 0.5f32, 0.07f32, 0.03f32, 0.35f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.62f32, 0.9f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.35f32, 0.5f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
];

fn put32(s: &mut Vec<u8>, v: u32) {
    s.extend_from_slice(&v.to_le_bytes());
}

/// `lynx::bankstates::drumaxxState` with the bank defaults (master 0.38, limiter on, drive 0.3, no EQ).
fn drumaxx_state(kit_name: &str, values: &[f32]) -> Vec<u8> {
    let mut p = vec![0.0f32; PARAM_COUNT];
    let pads = values.len() / PAD_VALUES;
    for k in 0..PAD_COUNT {
        let pad = &mut p[k * PAD_PARAMS..(k + 1) * PAD_PARAMS];
        pad[1] = 0.5; // pan centre
        pad[4] = 0.0; // key: an unused pad is on key 0, as in FL's Default Kit
        if k >= pads {
            continue;
        }
        let v = &values[k * PAD_VALUES..(k + 1) * PAD_VALUES];
        pad[0] = v[1]; // volume
        pad[1] = v[2]; // pan
        pad[4] = v[0]; // key
        pad[5..5 + VOICE_VALUES].copy_from_slice(&v[3..]);
    }
    p[0x2c1] = 0.38; // master level
    p[0x2c3] = 0.0; // EQ off (no bands)
    for b in 0..8 {
        p[0x2c4 + b] = 0.5; // 0 dB
    }
    p[0x2cc] = 1.0; // limiter on
    p[0x2cd] = 0.3; // limiter drive
    p[0x2ce] = 0.5;

    let mut body = Vec::new();
    body.extend_from_slice(b"4SMD"); // tag DMS4 (little-endian 0x444d5334)
    let mut name = [0u8; 256];
    let kit = kit_name.as_bytes();
    let len = kit.len().min(255);
    name[..len].copy_from_slice(&kit[..len]);
    body.extend_from_slice(&name);
    for v in p {
        body.extend_from_slice(&v.to_le_bytes());
    }
    for _ in 0..PAD_COUNT {
        // empty patterns: 0x400 steps, length 16, trigger key 100
        let mut pattern = [0u8; 0x402];
        pattern[0x400] = 16;
        pattern[0x401] = 100;
        body.extend_from_slice(&pattern);
    }
    body.resize(body.len() + 0x800, 0); // pad names (the kits name none)
    body.resize(body.len() + PAD_COUNT, 0); // cut groups
    body.resize(body.len() + PAD_COUNT, 0); // output buses (varint 0 each)

    let mut s = b"SSLF".to_vec();
    put32(&mut s, body.len() as u32);
    s.extend_from_slice(&body);
    s
}

fn make(name: &str, values: &[f32]) -> BankPreset {
    let state = drumaxx_state(name, values);
    let params = ParamTable::from_pairs((0..PARAM_COUNT as i64).map(|i| (i as i32, drumaxx::param(&state, i))));
    BankPreset::new(name, "Kit", vec!["kit".to_owned(), "physical".to_owned()], params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
    })
}

/// `lynx::banks::drumaxxBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Acoustic Mesh", ACOUSTIC_MESH),
        make("Hand Percussion", HAND_PERCUSSION),
        make("Industrial", INDUSTRIAL),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Drumaxx's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Drumaxx, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 3);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Drumaxx, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            assert!(drumaxx::state_usable(state), "{}", preset.name);
            assert_eq!(drumaxx::kit_name(state), preset.name);
            assert_eq!(preset.params.len(), PARAM_COUNT);
            for (index, value) in preset.params.iter() {
                assert_eq!(drumaxx::param(state, index as i64), value, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty());
        }
    }

    #[test]
    fn a_known_preset_keeps_the_cpp_values() {
        let bank = bank();
        let mesh = bank.iter().find(|p| p.name == "Acoustic Mesh").unwrap();
        assert_eq!(mesh.category, "Kit");
        assert_eq!(mesh.tags, vec!["kit".to_owned(), "physical".to_owned()]);
        let mut channel = ChannelDef::default();
        mesh.apply(&mut channel);
        let state = channel.plugin_state.vec();
        let keys: Vec<f32> = (0..8).map(|k| drumaxx::param(state, (k * PAD_PARAMS + 4) as i64)).collect();
        assert_eq!(keys, vec![36.0, 38.0, 42.0, 44.0, 43.0, 45.0, 37.0, 49.0]);
        assert_eq!(drumaxx::param(state, 0), 0.68);
        assert_eq!(drumaxx::param(state, 0x2c1), 0.38);
        assert_eq!(drumaxx::param(state, 0x2cc), 1.0);
        assert_eq!(drumaxx::param(state, 0x2cd), 0.3);
        assert_eq!(drumaxx::pad_name(state, 0), "");
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), names.len());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Drumaxx));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Drumaxx, "Drumaxx").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Drumaxx);
        assert!(drumaxx::state_usable(default.plugin_state.vec()));
    }
}
