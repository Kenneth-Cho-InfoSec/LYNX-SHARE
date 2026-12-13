//! Channel states built from parameter values for LYNX's own preset banks of FL's
//! drum and physical-model engines.
//! Port of `src/core/BankStates.{h,cpp}`.

use lynx_core::song::{ChannelDef, InstrumentKind};

const SAKURA_PARAM_COUNT: usize = 146;
const DRUMPAD_PARAM_COUNT: usize = 38;
const DRUM_SYNTH_PATCHES: usize = 120;
const DRUM_SYNTH_PATCH_PARAMS: usize = 38;
const DRUM_SYNTH_PARAM_COUNT: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS + 2;
const DRUM_SYNTH_EDITOR_KEY_INDEX: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS;

/// A Drumaxx pad: its 38-value Drumpad-style voice and pad settings.
#[derive(Clone, Debug, PartialEq)]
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
        Self {
            name: String::new(),
            voice: Vec::new(),
            volume: 0.8,
            pan: 0.5,
            key: 36,
            mute: false,
        }
    }
}

/// A DrumSynth Live patch on a MIDI key (38 raw integers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrumSynthPatch {
    pub key: i32,
    pub values: Vec<i32>,
}

impl Default for DrumSynthPatch {
    fn default() -> Self {
        Self {
            key: 48,
            values: Vec::new(),
        }
    }
}

fn put32(s: &mut Vec<u8>, v: u32) {
    s.extend_from_slice(&v.to_le_bytes());
}

fn put_float(s: &mut Vec<u8>, v: f32) {
    put32(s, v.to_bits());
}

/// Maps a MIDI key to its DrumSynth Live patch slot (0..119), or `None` if out of range.
pub fn drum_synth_key_to_slot(key: i32) -> Option<usize> {
    let s = if (48..=71).contains(&key) {
        key - 48
    } else if key < 48 {
        key + 24
    } else {
        key
    };
    if s >= 0 && (s as usize) < DRUM_SYNTH_PATCHES {
        Some(s as usize)
    } else {
        None
    }
}

/// Builds a Fruit Kick version-0 state from 6 integer parameters.
pub fn fruit_kick_state(six_params: &[i32]) -> Vec<u8> {
    let mut s = Vec::with_capacity(28);
    put32(&mut s, 0);
    for i in 0..6 {
        let v = six_params.get(i).copied().unwrap_or(0) as u32;
        put32(&mut s, v);
    }
    s
}

/// Builds a Plucked! state from 5 integer parameters.
pub fn plucked_state(five_params: &[i32]) -> Vec<u8> {
    let mut s = Vec::with_capacity(20);
    for i in 0..5 {
        let v = five_params.get(i).copied().unwrap_or(0) as u32;
        put32(&mut s, v);
    }
    s
}

/// Builds a Drumaxx kit state (`"SSLF"` + size + `"4SMD"` DMS4 stream).
pub fn drumaxx_state(
    kit_name: &str,
    pads: &[DrumaxxPad],
    master: f32,
    limiter: bool,
    limiter_drive: f32,
    eq: &[f32],
) -> Vec<u8> {
    const PAD_COUNT: usize = 16;
    const PAD_PARAMS: usize = 44;
    const PARAM_COUNT: usize = 720;

    let mut params = vec![0.0f32; PARAM_COUNT];
    for k in 0..PAD_COUNT {
        let p = &mut params[k * PAD_PARAMS..(k + 1) * PAD_PARAMS];
        p[1] = 0.5;
        p[4] = 0.0;
        let Some(pad) = pads.get(k) else {
            continue;
        };
        p[0] = pad.volume;
        p[1] = pad.pan;
        p[2] = if pad.mute { 1.0 } else { 0.0 };
        p[4] = pad.key as f32;
        for (i, &val) in pad.voice.iter().take(38).enumerate() {
            p[5 + i] = val;
        }
    }
    params[0x2c1] = master;
    params[0x2c3] = if eq.is_empty() { 0.0 } else { 1.0 };
    for b in 0..8 {
        params[0x2c4 + b] = eq.get(b).copied().unwrap_or(0.5);
    }
    params[0x2cc] = if limiter { 1.0 } else { 0.0 };
    params[0x2cd] = limiter_drive;
    params[0x2ce] = 0.5;

    let mut body = Vec::new();
    body.extend_from_slice(b"4SMD");
    let mut name = [0u8; 256];
    let kit_bytes = kit_name.as_bytes();
    let copy_len = kit_bytes.len().min(255);
    name[..copy_len].copy_from_slice(&kit_bytes[..copy_len]);
    body.extend_from_slice(&name);
    for v in params {
        put_float(&mut body, v);
    }
    for _ in 0..PAD_COUNT {
        let mut pattern = vec![0u8; 0x402];
        pattern[0x400] = 16;
        pattern[0x401] = 100;
        body.extend_from_slice(&pattern);
    }
    let mut names = vec![0u8; 0x800];
    for (k, pad) in pads.iter().take(PAD_COUNT).enumerate() {
        let pb = pad.name.as_bytes();
        let len = pb.len().min(127);
        names[128 * k..128 * k + len].copy_from_slice(&pb[..len]);
    }
    body.extend_from_slice(&names);
    body.resize(body.len() + PAD_COUNT, 0);
    body.resize(body.len() + PAD_COUNT, 0);

    let mut s = Vec::with_capacity(8 + body.len());
    s.extend_from_slice(b"SSLF");
    put32(&mut s, body.len() as u32);
    s.extend_from_slice(&body);
    s
}

/// Builds Drumaxx kit state with default master/limiter/EQ settings (`0.38`, `true`, `0.3`, empty EQ).
pub fn drumaxx_state_default(kit_name: &str, pads: &[DrumaxxPad]) -> Vec<u8> {
    drumaxx_state(kit_name, pads, 0.38, true, 0.3, &[])
}

/// Builds DrumSynth Live `model_params` from a list of patches.
pub fn drum_synth_params(patches: &[DrumSynthPatch]) -> Vec<f32> {
    let mut m = vec![0.0f32; DRUM_SYNTH_PARAM_COUNT];
    for slot in 0..DRUM_SYNTH_PATCHES {
        let p = &mut m[DRUM_SYNTH_PATCH_PARAMS * slot..DRUM_SYNTH_PATCH_PARAMS * (slot + 1)];
        p[4] = 500.0;
        p[10] = 500.0;
        p[15] = -1.0;
        for &idx in &[5, 6, 7, 8, 9, 11, 12, 13, 14, 17, 19, 20, 21] {
            p[idx] = 64.0;
        }
        p[35] = 50.0;
        p[37] = 64.0;
    }

    let put = |m: &mut [f32], patch: &DrumSynthPatch, key: i32| {
        let Some(slot) = drum_synth_key_to_slot(key) else {
            return;
        };
        for (i, &val) in patch.values.iter().take(DRUM_SYNTH_PATCH_PARAMS).enumerate() {
            m[DRUM_SYNTH_PATCH_PARAMS * slot + i] = val as f32;
        }
    };

    for key in 0..DRUM_SYNTH_PATCHES as i32 {
        for patch in patches {
            if patch.key.rem_euclid(12) == key.rem_euclid(12) {
                put(&mut m, patch, key);
                break;
            }
        }
    }

    let mut editor_key = 60;
    for (idx, patch) in patches.iter().enumerate() {
        if drum_synth_key_to_slot(patch.key).is_none() {
            continue;
        }
        if idx == 0 {
            editor_key = patch.key;
        }
        put(&mut m, patch, patch.key);
    }

    m[DRUM_SYNTH_EDITOR_KEY_INDEX] = editor_key as f32;
    m[DRUM_SYNTH_EDITOR_KEY_INDEX + 1] = 4.0;
    m
}

/// Builds a `ChannelDef` for `kind` (`"fruitkick"`, `"plucked"`, `"drumpad"`, `"sakura"`,
/// `"drumaxx"`, `"drumsynth"`) from raw parameter values, or `None` if invalid.
pub fn channel_for(kind: &str, values: &[f32], name: &str) -> Option<ChannelDef> {
    let mut def = ChannelDef::default();
    let ints = || values.iter().map(|&x| x as i32).collect::<Vec<i32>>();
    match kind {
        "fruitkick" if values.len() >= 6 => {
            def.instrument = InstrumentKind::Fruitkick;
            def.set_plugin_state_bytes(&fruit_kick_state(&ints()));
        }
        "plucked" if values.len() >= 5 => {
            def.instrument = InstrumentKind::Plucked;
            def.set_plugin_state_bytes(&plucked_state(&ints()));
        }
        "drumpad" if values.len() >= DRUMPAD_PARAM_COUNT => {
            def.instrument = InstrumentKind::Drumpad;
            def.model_params = values[..DRUMPAD_PARAM_COUNT].to_vec();
        }
        "sakura" if values.len() >= 114 => {
            def.instrument = InstrumentKind::Sakura;
            def.model_params = vec![0.0; SAKURA_PARAM_COUNT];
            def.model_params[..114].copy_from_slice(&values[..114]);
        }
        "drumaxx" if !values.is_empty() && values.len().is_multiple_of(41) => {
            let mut pads = Vec::new();
            for chunk in values.chunks_exact(41).take(16) {
                pads.push(DrumaxxPad {
                    key: chunk[0] as i32,
                    volume: chunk[1],
                    pan: chunk[2],
                    voice: chunk[3..41].to_vec(),
                    ..Default::default()
                });
            }
            def.instrument = InstrumentKind::Drumaxx;
            let kit = if name.is_empty() { "LYNX" } else { name };
            def.set_plugin_state_bytes(&drumaxx_state_default(kit, &pads));
        }
        "drumsynth" if !values.is_empty() && values.len().is_multiple_of(39) => {
            let mut patches = Vec::new();
            for chunk in values.chunks_exact(39) {
                patches.push(DrumSynthPatch {
                    key: chunk[0] as i32,
                    values: chunk[1..39].iter().map(|&v| v.round() as i32).collect(),
                });
            }
            def.instrument = InstrumentKind::Drumsynth;
            def.model_params = drum_synth_params(&patches);
        }
        _ => return None,
    }
    Some(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_i32(bytes: &[u8], offset: usize) -> i32 {
        i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn read_f32(bytes: &[u8], offset: usize) -> f32 {
        f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    // tests/Design168pTests.inc: design168p_controls_read_and_write_their_storage
    #[test]
    fn design168p_bank_states_round_trip() {
        let kick = channel_for("fruitkick", &[100.0, -500.0, 70.0, 130.0, 20.0, 5.0], "").unwrap();
        assert_eq!(kick.instrument, InstrumentKind::Fruitkick);
        let ks = kick.plugin_state_bytes();
        assert_eq!(ks.len(), 28);
        assert_eq!(read_i32(ks, 0), 0);
        assert_eq!(read_i32(ks, 4), 100);
        assert_eq!(read_i32(ks, 8), -500);
        assert_eq!(read_i32(ks, 24), 5);

        let pluck = channel_for("plucked", &[200.0, 30.0, 1.0, 0.0, 1.0], "").unwrap();
        assert_eq!(pluck.instrument, InstrumentKind::Plucked);
        let ps = pluck.plugin_state_bytes();
        assert_eq!(ps.len(), 20);
        assert_eq!(read_i32(ps, 0), 200);
        assert_eq!(read_i32(ps, 4), 30);

        let mut pads = vec![DrumaxxPad::default(); 3];
        pads[2].voice = vec![0.25; 38];
        pads[2].voice[29] = 0.75;
        let maxx = drumaxx_state_default("LYNX test", &pads);
        assert_eq!(&maxx[..4], b"SSLF");
        assert_eq!(&maxx[8..12], b"4SMD");
        let kit_name_end = maxx[12..268].iter().position(|&b| b == 0).unwrap();
        assert_eq!(std::str::from_utf8(&maxx[12..12 + kit_name_end]).unwrap(), "LYNX test");
        let params_off = 12 + 256;
        let pad3_pitch = read_f32(&maxx, params_off + 4 * (2 * 44 + 5 + 29));
        let pad1_pitch = read_f32(&maxx, params_off + 4 * (5 + 29));
        let pad3_vol = read_f32(&maxx, params_off + 4 * (2 * 44));
        assert_eq!(pad3_pitch, 0.75);
        assert_eq!(pad1_pitch, 0.0);
        assert_eq!(pad3_vol, 0.8);

        let mut patches = vec![DrumSynthPatch::default(); 1];
        patches[0].key = 50;
        patches[0].values = vec![10; 38];
        let dsl = drum_synth_params(&patches);
        assert_eq!(dsl[DRUM_SYNTH_EDITOR_KEY_INDEX], 50.0);
        assert_eq!(dsl[DRUM_SYNTH_PATCH_PARAMS * drum_synth_key_to_slot(50).unwrap()], 10.0);
        assert_eq!(dsl[DRUM_SYNTH_PATCH_PARAMS * drum_synth_key_to_slot(51).unwrap()], 0.0);
    }

    // tests/Drumaxx169eTests.inc
    #[test]
    fn drumaxx169e_own_key_wins_over_octave_repeat() {
        let mut patches = vec![DrumSynthPatch::default(); 2];
        patches[0].key = 48;
        patches[0].values = vec![10; 38];
        patches[1].key = 60;
        patches[1].values = vec![20; 38];
        let m = drum_synth_params(&patches);
        let level = |key: i32| m[DRUM_SYNTH_PATCH_PARAMS * drum_synth_key_to_slot(key).unwrap()];
        assert_eq!(level(48), 10.0);
        assert_eq!(level(60), 20.0);
        assert_eq!(level(36), 10.0);
        assert_eq!(level(72), 10.0);
        assert_eq!(level(49), 0.0);
    }

    #[test]
    fn channel_for_drumpad_sakura_and_invalid() {
        let dp = channel_for("drumpad", &vec![0.5; DRUMPAD_PARAM_COUNT], "").unwrap();
        assert_eq!(dp.instrument, InstrumentKind::Drumpad);
        assert_eq!(dp.model_params.len(), DRUMPAD_PARAM_COUNT);

        let sk = channel_for("sakura", &vec![0.25; 114], "").unwrap();
        assert_eq!(sk.instrument, InstrumentKind::Sakura);
        assert_eq!(sk.model_params.len(), SAKURA_PARAM_COUNT);
        assert_eq!(sk.model_params[113], 0.25);
        assert_eq!(sk.model_params[114], 0.0);

        assert!(channel_for("fruitkick", &[1.0, 2.0], "").is_none());
        assert!(channel_for("unknown", &[1.0; 50], "").is_none());
    }
}
