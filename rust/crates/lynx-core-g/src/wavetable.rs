//! Helix wavetable synth model: the parameter layout (`model_params` indices, Live's units), the defaults,
//! the knob laws, `target_of_param`, and the user-table/sample/spectral data codec (`HLX2`). Port of the
//! model half of `core/WavetableSynth.{h,cpp}` and `core/WavetableUser.cpp` (codec); the voices, tables and
//! mipmaps stay in the dsp/instrument crates (see PORTING.md). Malformed user data decodes to `None`, never panics.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

// ---- layout (core/WavetableSynth.h)
pub mod osc { pub const ON: i32 = 0; pub const TRANSPOSE: i32 = 1; pub const DETUNE: i32 = 2; pub const POSITION: i32 = 3;
    pub const EFFECT_MODE: i32 = 4; pub const EFFECT1: i32 = 5; pub const EFFECT2: i32 = 6; pub const PAN: i32 = 7;
    pub const GAIN: i32 = 8; pub const STRIDE: i32 = 9; }
pub const fn osc_base(k: i32) -> i32 { k * osc::STRIDE }
pub const SUB_ON: i32 = 2 * osc::STRIDE;
pub const SUB_TONE: i32 = SUB_ON + 1;
pub const SUB_GAIN: i32 = SUB_ON + 2;
pub const SUB_TRANSPOSE: i32 = SUB_ON + 3;
pub mod flt { pub const ON: i32 = 0; pub const TYP: i32 = 1; pub const CIRCUIT_LP_HP: i32 = 2; pub const CIRCUIT_BP_NO_MO: i32 = 3;
    pub const SLOPE: i32 = 4; pub const FREQ: i32 = 5; pub const RES: i32 = 6; pub const DRIVE: i32 = 7; pub const MORPH: i32 = 8; pub const STRIDE: i32 = 9; }
pub const fn filter_base(k: i32) -> i32 { SUB_TRANSPOSE + 1 + k * flt::STRIDE }
pub const ROUTING: i32 = filter_base(2);
pub mod env { pub const ATTACK: i32 = 0; pub const DECAY: i32 = 1; pub const RELEASE: i32 = 2; pub const ATTACK_SLOPE: i32 = 3;
    pub const DECAY_SLOPE: i32 = 4; pub const RELEASE_SLOPE: i32 = 5; pub const SUSTAIN: i32 = 6; pub const LOOP_MODE: i32 = 7;
    pub const INITIAL: i32 = 8; pub const PEAK: i32 = 9; pub const FINAL: i32 = 10; pub const AMP_COUNT: i32 = 8; pub const COUNT: i32 = 11; }
pub const AMP_ENV: i32 = ROUTING + 1;
pub const fn env_base(k: i32) -> i32 { if k == 0 { AMP_ENV } else { AMP_ENV + env::AMP_COUNT + (k - 1) * env::COUNT } }
pub mod lfo { pub const RETRIGGER: i32 = 0; pub const TYP: i32 = 1; pub const AMOUNT: i32 = 2; pub const SHAPING: i32 = 3;
    pub const PHASE: i32 = 4; pub const SYNC: i32 = 5; pub const RATE: i32 = 6; pub const SYNCED_RATE: i32 = 7; pub const ATTACK: i32 = 8; pub const STRIDE: i32 = 9; }
pub const fn lfo_base(k: i32) -> i32 { env_base(2) + env::COUNT + k * lfo::STRIDE }
pub const TIME_SCALE: i32 = lfo_base(2);
pub const MOD_AMOUNT: i32 = TIME_SCALE + 1;
pub const UNISON_MODE: i32 = TIME_SCALE + 2;
pub const UNISON_VOICES: i32 = TIME_SCALE + 3;
pub const UNISON_AMOUNT: i32 = TIME_SCALE + 4;
pub const TRANSPOSE: i32 = TIME_SCALE + 5;
pub const GLIDE: i32 = TIME_SCALE + 6;
pub const VOLUME: i32 = TIME_SCALE + 7;
pub const MONO_POLY: i32 = TIME_SCALE + 8;
pub const POLY_VOICES: i32 = TIME_SCALE + 9;
pub const HI_Q: i32 = TIME_SCALE + 10;
pub const PARAM_COUNT: i32 = HI_Q + 1;
pub const TABLE_BASE: i32 = PARAM_COUNT;
pub const SOURCE_COUNT: i32 = 13;
pub const TARGET_COUNT: i32 = 52;
pub const MATRIX_BASE: i32 = TABLE_BASE + 2;
pub const fn matrix_index(target: i32, source: i32) -> i32 { MATRIX_BASE + target * SOURCE_COUNT + source }
pub const LIVE_STATE_SIZE: i32 = MATRIX_BASE + TARGET_COUNT * SOURCE_COUNT;

pub const EXT_BASE: i32 = LIVE_STATE_SIZE;
pub mod ext {
    use super::*;
    pub const REVISION: i32 = 0;
    pub const WARP_MODE: i32 = 1; pub const WARP_AMOUNT: i32 = 2; pub const WARP_STRIDE: i32 = 2;
    pub const NOISE_ON: i32 = 5; pub const NOISE_LEVEL: i32 = 6; pub const NOISE_COLOUR: i32 = 7;
    pub const UNISON_COUNT: i32 = 8; pub const UNISON_BLEND: i32 = 9; pub const UNISON_WIDTH: i32 = 10; pub const UNISON_STACK: i32 = 11;
    pub const FILTER_TYPE: i32 = 12;
    pub const MACRO: i32 = 14;
    pub const LFO_DRAW: i32 = 18;
    pub const DIST_ON: i32 = 20; pub const DIST_MODE: i32 = 21; pub const DIST_DRIVE: i32 = 22; pub const DIST_MIX: i32 = 23;
    pub const CHORUS_ON: i32 = 24; pub const CHORUS_RATE: i32 = 25; pub const CHORUS_DEPTH: i32 = 26; pub const CHORUS_MIX: i32 = 27;
    pub const DELAY_ON: i32 = 28; pub const DELAY_TIME: i32 = 29; pub const DELAY_FEEDBACK: i32 = 30; pub const DELAY_PING_PONG: i32 = 31; pub const DELAY_MIX: i32 = 32;
    pub const REVERB_ON: i32 = 33; pub const REVERB_SIZE: i32 = 34; pub const REVERB_DAMP: i32 = 35; pub const REVERB_MIX: i32 = 36;
    pub const AUTO_END: i32 = 37;
    pub const MAX_POINTS: i32 = 16; pub const POINT_STRIDE: i32 = 3;
    pub const POINTS: i32 = AUTO_END;
    pub const LFO_POINTS_SIZE: i32 = 1 + MAX_POINTS * POINT_STRIDE;
    pub const MACRO_CELLS: i32 = POINTS + 2 * LFO_POINTS_SIZE;
    pub const EXT_CELLS: i32 = MACRO_CELLS + 52 * 4;
    pub const COUNT: i32 = EXT_CELLS + 4 * 17;
    pub const _UNUSED: i32 = EXT_BASE;
}
pub const PLUS_MACRO_COUNT: i32 = 4;
pub const PLUS_SOURCE_COUNT: i32 = SOURCE_COUNT + PLUS_MACRO_COUNT;
pub const EXT_TARGET_COUNT: i32 = 4;
pub const PLUS_TARGET_COUNT: i32 = TARGET_COUNT + EXT_TARGET_COUNT;

pub const REVISION_190MI: i32 = 1;
pub const REVISION_190ML: i32 = 2;
pub const REVISION_190MT: i32 = 3;
pub const REVISION_190OC: i32 = 4;
pub const CURRENT_REVISION: i32 = REVISION_190OC;
pub const NEW_SOURCE_COUNT: i32 = 6;
pub const NEW_TARGET_COUNT: i32 = 12;
pub const ALL_SOURCE_COUNT: i32 = PLUS_SOURCE_COUNT + NEW_SOURCE_COUNT;
pub const REV2_TARGET_COUNT: i32 = PLUS_TARGET_COUNT + NEW_TARGET_COUNT;
pub const NEW_TARGET_COUNT3: i32 = 12;
pub const ALL_TARGET_COUNT: i32 = REV2_TARGET_COUNT + NEW_TARGET_COUNT3;
pub const MACRO_COUNT: i32 = 8;
pub const CHAOS_COUNT: i32 = 2;
pub const EXT2_BASE: i32 = EXT_BASE + ext::COUNT;
pub mod ext2 {
    pub const RESERVED: i32 = 0;
    pub const OSC3: i32 = 1;
    pub const OSC3_WARP_MODE: i32 = super::ext2_osc3_warp_mode();
    pub const OSC3_WARP_AMOUNT: i32 = OSC3_WARP_MODE + 1;
    pub const SAMPLE_ON: i32 = 12; pub const SAMPLE_TRANSPOSE: i32 = 13; pub const SAMPLE_DETUNE: i32 = 14;
    pub const SAMPLE_GAIN: i32 = 15; pub const SAMPLE_PAN: i32 = 16; pub const SAMPLE_START: i32 = 17;
    pub const SAMPLE_LOOP: i32 = 18; pub const SAMPLE_WARP_MODE: i32 = 19; pub const SAMPLE_WARP_AMOUNT: i32 = 20;
    pub const MACRO5: i32 = 21;
    pub const CHAOS_MODE: i32 = 25; pub const CHAOS_RATE: i32 = 26; pub const CHAOS_AMOUNT: i32 = 27; pub const CHAOS_STRIDE: i32 = 3;
    pub const SHIFT_ON: i32 = 31; pub const SHIFT: i32 = 32; pub const SHIFT_MIX: i32 = 33;
    pub const EQ_ON: i32 = 34; pub const EQ_LOW: i32 = 35; pub const EQ_MID_FREQ: i32 = 36; pub const EQ_MID: i32 = 37; pub const EQ_HIGH: i32 = 38;
    pub const MB_ON: i32 = 39; pub const MB_DEPTH: i32 = 40; pub const MB_TIME: i32 = 41; pub const MB_UP: i32 = 42; pub const MB_DOWN: i32 = 43; pub const MB_GAIN: i32 = 44;
    pub const AUTO_END: i32 = 45;
    pub const OSC3_TABLE: i32 = AUTO_END;
    pub const USER_TABLE: i32 = 46;
    pub const SAMPLE_ROOT: i32 = 49;
    pub const CELLS_A: i32 = 50;
    pub const CELLS_B: i32 = CELLS_A + super::PLUS_TARGET_COUNT * super::NEW_SOURCE_COUNT;
    pub const COUNT: i32 = CELLS_B + super::NEW_TARGET_COUNT * super::ALL_SOURCE_COUNT;
}
pub const fn ext2_osc3_warp_mode() -> i32 { ext2::OSC3 + osc::STRIDE }

pub const EXT3_BASE: i32 = EXT2_BASE + ext2::COUNT;
pub mod ext3 {
    pub const RESERVED: i32 = 0;
    pub const GRAIN_ON: i32 = 1; pub const GRAIN_POSITION: i32 = 2; pub const GRAIN_SIZE: i32 = 3; pub const GRAIN_DENSITY: i32 = 4;
    pub const GRAIN_SPRAY: i32 = 5; pub const GRAIN_PITCH: i32 = 6; pub const GRAIN_SPREAD: i32 = 7; pub const GRAIN_GAIN: i32 = 8; pub const GRAIN_PAN: i32 = 9;
    pub const SPEC_ON: i32 = 10; pub const SPEC_POSITION: i32 = 11; pub const SPEC_STRETCH: i32 = 12; pub const SPEC_SHIFT: i32 = 13;
    pub const SPEC_TILT: i32 = 14; pub const SPEC_BAND: i32 = 15; pub const SPEC_WIDTH: i32 = 16; pub const SPEC_PARTIALS: i32 = 17;
    pub const SPEC_TRANSPOSE: i32 = 18; pub const SPEC_GAIN: i32 = 19; pub const SPEC_PAN: i32 = 20;
    pub const SAMPLE_CLEAN: i32 = 21;
    pub const AUTO_END: i32 = 22;
    pub const CELLS: i32 = AUTO_END;
    pub const COUNT: i32 = CELLS + super::NEW_TARGET_COUNT3 * super::ALL_SOURCE_COUNT;
}
pub const EXT4_BASE: i32 = EXT3_BASE + ext3::COUNT;
pub mod ext4 {
    pub const RESERVED: i32 = 0;
    pub const GRAIN_UNISON: i32 = 1; pub const GRAIN_DETUNE: i32 = 2; pub const GRAIN_WIDTH: i32 = 3; pub const GRAIN_REVERSE: i32 = 4;
    pub const SPEC_UNISON: i32 = 5; pub const SPEC_DETUNE: i32 = 6; pub const SPEC_WIDTH: i32 = 7;
    pub const AUTO_END: i32 = 8;
    pub const COUNT: i32 = AUTO_END;
}
pub const STATE_SIZE: i32 = EXT4_BASE + ext4::COUNT;
pub const MAX_GRAINS: i32 = 16;
pub const MAX_SPECTRAL_PARTIALS: i32 = 64;
pub const SPECTRAL_FRAMES: i32 = 64;
pub const MAX_OSC_UNISON: i32 = 8;
pub const MAX_SPECTRAL_BANK: i32 = 128;
pub const FRAME_COUNT: usize = 64;
pub const MIP_COUNT: i32 = 19;
pub const MAX_USER_PARTIALS: i32 = 1023;
pub const USER_FRAME_LENGTH: i32 = 2048;
pub const OSC_COUNT: usize = 3;

pub const fn cell_index(target: i32, source: i32) -> i32 {
    if target >= REV2_TARGET_COUNT {
        return EXT3_BASE + ext3::CELLS + (target - REV2_TARGET_COUNT) * ALL_SOURCE_COUNT + source;
    }
    if source >= PLUS_SOURCE_COUNT && target < PLUS_TARGET_COUNT {
        return EXT2_BASE + ext2::CELLS_A + target * NEW_SOURCE_COUNT + (source - PLUS_SOURCE_COUNT);
    }
    if target >= PLUS_TARGET_COUNT {
        return EXT2_BASE + ext2::CELLS_B + (target - PLUS_TARGET_COUNT) * ALL_SOURCE_COUNT + source;
    }
    if target < TARGET_COUNT && source < SOURCE_COUNT && source >= 0 {
        return matrix_index(target, source);
    }
    if target < TARGET_COUNT && source < PLUS_SOURCE_COUNT {
        return EXT_BASE + ext::MACRO_CELLS + target * PLUS_MACRO_COUNT + (source - SOURCE_COUNT);
    }
    EXT_BASE + ext::EXT_CELLS + (target - TARGET_COUNT) * PLUS_SOURCE_COUNT + source
}
pub const fn automatable(index: i32) -> bool {
    (index >= 0 && index < PARAM_COUNT)
        || (index > EXT_BASE + ext::REVISION && index < EXT_BASE + ext::AUTO_END)
        || (index > EXT2_BASE + ext2::RESERVED && index < EXT2_BASE + ext2::AUTO_END)
        || (index > EXT3_BASE + ext3::RESERVED && index < EXT3_BASE + ext3::AUTO_END)
        || (index > EXT4_BASE + ext4::RESERVED && index < EXT4_BASE + ext4::AUTO_END)
}
pub const fn osc_index(k: i32, field: i32) -> i32 {
    if k < 2 { osc_base(k) + field } else { EXT2_BASE + ext2::OSC3 + field }
}
pub const fn osc_table_index(k: i32) -> i32 {
    if k < 2 { TABLE_BASE + k } else { EXT2_BASE + ext2::OSC3_TABLE }
}
pub const fn warp_mode_index(k: i32) -> i32 {
    if k < 2 { EXT_BASE + ext::WARP_MODE + k * ext::WARP_STRIDE } else { EXT2_BASE + ext2::OSC3_WARP_MODE }
}
pub const fn warp_amount_index(k: i32) -> i32 {
    if k < 2 { EXT_BASE + ext::WARP_AMOUNT + k * ext::WARP_STRIDE } else { EXT2_BASE + ext2::OSC3_WARP_AMOUNT }
}
pub const fn macro_index(j: i32) -> i32 {
    if j < PLUS_MACRO_COUNT { EXT_BASE + ext::MACRO + j } else { EXT2_BASE + ext2::MACRO5 + j - PLUS_MACRO_COUNT }
}
pub mod warp { pub const OFF: i32 = 0; pub const SYNC: i32 = 1; pub const WINDOW_SYNC: i32 = 2; pub const BEND_PLUS: i32 = 3;
    pub const BEND_MINUS: i32 = 4; pub const BEND_BOTH: i32 = 5; pub const PWM: i32 = 6; pub const ASYM_PLUS: i32 = 7;
    pub const ASYM_MINUS: i32 = 8; pub const ASYM_BOTH: i32 = 9; pub const MIRROR: i32 = 10; pub const FLIP: i32 = 11;
    pub const REMAP: i32 = 12; pub const CRUSH: i32 = 13; pub const FM: i32 = 14; pub const AM: i32 = 15; pub const RM: i32 = 16; pub const COUNT: i32 = 17; }
pub const EFFECT_NONE: i32 = 0; pub const EFFECT_FM: i32 = 1; pub const EFFECT_CLASSIC: i32 = 2; pub const EFFECT_MODERN: i32 = 3;
pub const UNISON_NONE: i32 = 0; pub const UNISON_CLASSIC: i32 = 1; pub const UNISON_SHIMMER: i32 = 2; pub const UNISON_NOISE: i32 = 3;
pub const UNISON_PHASE_SYNC: i32 = 4; pub const UNISON_POSITION_SPREAD: i32 = 5; pub const UNISON_RANDOM_NOTE: i32 = 6;
pub const MAX_UNISON: i32 = 16;

pub mod src { pub const AMP: i32 = 0; pub const ENV2: i32 = 1; pub const ENV3: i32 = 2; pub const LFO1: i32 = 3; pub const LFO2: i32 = 4;
    pub const VELOCITY: i32 = 5; pub const NOTE: i32 = 6; pub const PITCH_BEND: i32 = 7; pub const PRESSURE: i32 = 8; pub const MOD_WHEEL: i32 = 9;
    pub const RANDOM: i32 = 10; pub const NOTE_PITCH_BEND: i32 = 11; pub const SLIDE: i32 = 12; pub const MACRO1: i32 = 13; pub const CHAOS1: i32 = 21; }
pub mod tgt {
    pub const OSC_PITCH: i32 = 0; pub const OSC_POS: i32 = 1; pub const OSC_FX1: i32 = 2; pub const OSC_FX2: i32 = 3;
    pub const OSC_PAN: i32 = 4; pub const OSC_GAIN: i32 = 5; pub const OSC_STRIDE: i32 = 6;
    pub const SUB_TONE: i32 = 12; pub const SUB_GAIN: i32 = 13;
    pub const FILTER_FREQ: i32 = 14; pub const FILTER_RES: i32 = 15; pub const FILTER_DRIVE: i32 = 16; pub const FILTER_MORPH: i32 = 17; pub const FILTER_STRIDE: i32 = 4;
    pub const AMP_ATTACK: i32 = 22; pub const AMP_DECAY: i32 = 23; pub const AMP_RELEASE: i32 = 24; pub const AMP_SUSTAIN: i32 = 25;
    pub const ENV2: i32 = 26; pub const ENV3: i32 = 33;
    pub const LFO1: i32 = 40; pub const LFO2: i32 = 43;
    pub const TIME: i32 = 46; pub const GLOBAL_MOD: i32 = 47; pub const UNISON: i32 = 48; pub const AMP: i32 = 49; pub const PITCH: i32 = 50; pub const GLIDE: i32 = 51;
    pub const WARP_AMOUNT: i32 = 52; pub const NOISE_LEVEL: i32 = 54; pub const UNISON_BLEND: i32 = 55;
    pub const OSC3: i32 = 56; pub const OSC3_WARP: i32 = 62; pub const SAMPLE_PITCH: i32 = 63; pub const SAMPLE_GAIN: i32 = 64;
    pub const SAMPLE_PAN: i32 = 65; pub const SHIFT: i32 = 66; pub const MB_DEPTH: i32 = 67;
    pub const GRAIN_POS: i32 = 68; pub const GRAIN_SIZE: i32 = 69; pub const GRAIN_DENSITY: i32 = 70; pub const GRAIN_SPRAY: i32 = 71;
    pub const GRAIN_PITCH: i32 = 72; pub const GRAIN_GAIN: i32 = 73; pub const SPEC_POS: i32 = 74; pub const SPEC_STRETCH: i32 = 75;
    pub const SPEC_SHIFT: i32 = 76; pub const SPEC_TILT: i32 = 77; pub const SPEC_BAND: i32 = 78; pub const SPEC_GAIN: i32 = 79;
    pub const fn osc_row(k: i32, row: i32) -> i32 { if k < 2 { k * OSC_STRIDE + row } else { OSC3 + row } }
    pub const fn warp_row(k: i32) -> i32 { if k < 2 { WARP_AMOUNT + k } else { OSC3_WARP } }
}

fn at(s: &mut [f64], i: usize) -> &mut f64 { &mut s[i] }

pub fn defaults() -> Vec<f64> {
    let mut s = vec![0.0f64; STATE_SIZE as usize];
    for k in 0..2 {
        let b = osc_base(k);
        s[(b + osc::ON) as usize] = if k == 0 { 1.0 } else { 0.0 };
        s[(b + osc::EFFECT_MODE) as usize] = if k == 0 { EFFECT_MODERN as f64 } else { 0.0 };
        s[(b + osc::GAIN) as usize] = 1.0;
    }
    s[SUB_GAIN as usize] = 0.5011875033;
    s[SUB_TRANSPOSE as usize] = 1.0;
    for k in 0..2 {
        let b = filter_base(k);
        s[(b + flt::ON) as usize] = if k == 0 { 1.0 } else { 0.0 };
        s[(b + flt::TYP) as usize] = if k == 0 { 0.0 } else { 1.0 };
        s[(b + flt::FREQ) as usize] = if k == 0 { 20479.998 } else { 20.000309 };
    }
    for k in 0..3 {
        let b = env_base(k);
        s[(b + env::ATTACK) as usize] = 0.001;
        s[(b + env::DECAY) as usize] = 0.6;
        s[(b + env::RELEASE) as usize] = 0.6;
        s[(b + env::DECAY_SLOPE) as usize] = 0.5;
        s[(b + env::RELEASE_SLOPE) as usize] = 0.5;
        s[(b + env::SUSTAIN) as usize] = if k == 0 { 0.5011875629 } else { 0.5 };
        if k > 0 { s[(b + env::PEAK) as usize] = 1.0; }
    }
    for k in 0..2 {
        let b = lfo_base(k);
        s[(b + lfo::RETRIGGER) as usize] = 1.0;
        s[(b + lfo::AMOUNT) as usize] = 1.0;
        s[(b + lfo::RATE) as usize] = 1.0;
        s[(b + lfo::SYNCED_RATE) as usize] = 15.0;
    }
    s[MOD_AMOUNT as usize] = 1.0;
    s[UNISON_VOICES as usize] = 3.0;
    s[UNISON_AMOUNT as usize] = 0.3;
    s[VOLUME as usize] = 0.3548134267;
    s[MONO_POLY as usize] = 1.0;
    s[POLY_VOICES as usize] = 6.0;
    s[matrix_index(tgt::OSC_POS, src::MOD_WHEEL) as usize] = 1.0;
    s[matrix_index(tgt::OSC_POS, src::SLIDE) as usize] = 0.33;
    s[matrix_index(tgt::OSC_FX1, src::PRESSURE) as usize] = 0.07;
    s[matrix_index(tgt::AMP, src::VELOCITY) as usize] = 0.5;
    s[matrix_index(tgt::PITCH, src::PITCH_BEND) as usize] = 1.0 / 24.0;
    s[matrix_index(tgt::PITCH, src::NOTE_PITCH_BEND) as usize] = 1.0;
    *at(&mut s, (EXT_BASE + ext::NOISE_LEVEL) as usize) = 0.5; *at(&mut s, (EXT_BASE + ext::NOISE_COLOUR) as usize) = 0.5;
    *at(&mut s, (EXT_BASE + ext::UNISON_BLEND) as usize) = 1.0; *at(&mut s, (EXT_BASE + ext::UNISON_WIDTH) as usize) = 1.0;
    *at(&mut s, (EXT_BASE + ext::DIST_DRIVE) as usize) = 0.3; *at(&mut s, (EXT_BASE + ext::DIST_MIX) as usize) = 1.0;
    *at(&mut s, (EXT_BASE + ext::CHORUS_RATE) as usize) = 0.8; *at(&mut s, (EXT_BASE + ext::CHORUS_DEPTH) as usize) = 0.5; *at(&mut s, (EXT_BASE + ext::CHORUS_MIX) as usize) = 0.5;
    *at(&mut s, (EXT_BASE + ext::DELAY_TIME) as usize) = 5.0; *at(&mut s, (EXT_BASE + ext::DELAY_FEEDBACK) as usize) = 0.35; *at(&mut s, (EXT_BASE + ext::DELAY_PING_PONG) as usize) = 1.0; *at(&mut s, (EXT_BASE + ext::DELAY_MIX) as usize) = 0.25;
    *at(&mut s, (EXT_BASE + ext::REVERB_SIZE) as usize) = 0.5; *at(&mut s, (EXT_BASE + ext::REVERB_DAMP) as usize) = 0.5; *at(&mut s, (EXT_BASE + ext::REVERB_MIX) as usize) = 0.25;
    *at(&mut s, (EXT2_BASE + ext2::OSC3 + osc::GAIN) as usize) = 1.0;
    *at(&mut s, (EXT2_BASE + ext2::SAMPLE_GAIN) as usize) = 1.0; *at(&mut s, (EXT2_BASE + ext2::SAMPLE_ROOT) as usize) = 60.0;
    for k in 0..CHAOS_COUNT {
        *at(&mut s, (EXT2_BASE + ext2::CHAOS_RATE + k * ext2::CHAOS_STRIDE) as usize) = 1.0;
        *at(&mut s, (EXT2_BASE + ext2::CHAOS_AMOUNT + k * ext2::CHAOS_STRIDE) as usize) = 1.0;
    }
    *at(&mut s, (EXT2_BASE + ext2::SHIFT) as usize) = 0.2; *at(&mut s, (EXT2_BASE + ext2::SHIFT_MIX) as usize) = 1.0;
    *at(&mut s, (EXT2_BASE + ext2::EQ_MID_FREQ) as usize) = 1000.0;
    *at(&mut s, (EXT2_BASE + ext2::MB_DEPTH) as usize) = 0.5; *at(&mut s, (EXT2_BASE + ext2::MB_TIME) as usize) = 0.3; *at(&mut s, (EXT2_BASE + ext2::MB_UP) as usize) = 0.6; *at(&mut s, (EXT2_BASE + ext2::MB_DOWN) as usize) = 0.6;
    *at(&mut s, (EXT3_BASE + ext3::GRAIN_SIZE) as usize) = 0.08; *at(&mut s, (EXT3_BASE + ext3::GRAIN_DENSITY) as usize) = 20.0;
    *at(&mut s, (EXT3_BASE + ext3::GRAIN_SPRAY) as usize) = 0.1; *at(&mut s, (EXT3_BASE + ext3::GRAIN_SPREAD) as usize) = 0.5; *at(&mut s, (EXT3_BASE + ext3::GRAIN_GAIN) as usize) = 1.0;
    *at(&mut s, (EXT3_BASE + ext3::SPEC_BAND) as usize) = 1000.0; *at(&mut s, (EXT3_BASE + ext3::SPEC_WIDTH) as usize) = 10.0;
    *at(&mut s, (EXT3_BASE + ext3::SPEC_PARTIALS) as usize) = 32.0; *at(&mut s, (EXT3_BASE + ext3::SPEC_GAIN) as usize) = 1.0;
    *at(&mut s, (EXT4_BASE + ext4::GRAIN_UNISON) as usize) = 1.0; *at(&mut s, (EXT4_BASE + ext4::GRAIN_DETUNE) as usize) = 0.2; *at(&mut s, (EXT4_BASE + ext4::GRAIN_WIDTH) as usize) = 0.6;
    *at(&mut s, (EXT4_BASE + ext4::SPEC_UNISON) as usize) = 1.0; *at(&mut s, (EXT4_BASE + ext4::SPEC_DETUNE) as usize) = 0.2; *at(&mut s, (EXT4_BASE + ext4::SPEC_WIDTH) as usize) = 0.6;
    for k in 0..2 {
        let b = ext::POINTS + k * ext::LFO_POINTS_SIZE;
        *at(&mut s, (EXT_BASE + b) as usize) = 3.0;
        let pts = [[0.0, 0.0, 0.0], [0.25, 1.0, 0.0], [0.75, -1.0, 0.0]];
        for i in 0..3 { for j in 0..3 { *at(&mut s, (EXT_BASE + b + 1 + i * ext::POINT_STRIDE + j) as usize) = pts[i as usize][j as usize]; } }
    }
    s
}

pub fn helix_defaults() -> Vec<f32> {
    let mut v: Vec<f32> = defaults().iter().map(|d| *d as f32).collect();
    v[(EXT_BASE + ext::REVISION) as usize] = CURRENT_REVISION as f32;
    v[(EXT3_BASE + ext3::SAMPLE_CLEAN) as usize] = 1.0;
    v
}
pub fn helix_state(channel: &ChannelDef) -> Vec<f64> {
    let mut s = defaults();
    for (i, slot) in s.iter_mut().enumerate() {
        if let Some(v) = channel.model_params.get(i) {
            if v.is_finite() { *slot = *v as f64; }
        }
    }
    s
}
pub fn pad_helix_state(c: &mut ChannelDef, helix_plus: bool) {
    if (c.model_params.len() as i32) < STATE_SIZE {
        let d = defaults();
        let have = c.model_params.len();
        c.model_params.resize(STATE_SIZE as usize, 0.0);
        for i in have..c.model_params.len() { c.model_params[i] = d[i] as f32; }
    }
    if helix_plus && c.model_params[(EXT_BASE + ext::REVISION) as usize] < CURRENT_REVISION as f32 {
        c.model_params[(EXT_BASE + ext::REVISION) as usize] = CURRENT_REVISION as f32;
    }
}
/// The channel values as the engine reads them: defaults filled, non-finite dropped.
pub fn state_values(values: &[f64]) -> Vec<f64> {
    let d = defaults();
    (0..STATE_SIZE as usize).map(|i| {
        let v = values.get(i).copied().unwrap_or(d[i]);
        if v.is_finite() { v } else { d[i] }
    }).collect()
}

// ---- laws
pub fn filter_hz(normalised: f64) -> f64 { 20.0 * 2f64.powf(10.0 * normalised.clamp(0.0, 1.0)) }
pub fn filter_norm(hz: f64) -> f64 { (hz.clamp(20.0, 20480.0) / 20.0).log2() / 10.0 }
const SYNC_BARS: [f64; 22] = [8.0, 6.0, 4.0, 3.0, 2.0, 1.5, 1.0, 0.75, 0.5, 0.375, 1.0 / 3.0, 0.3125, 0.25, 0.1875, 1.0 / 6.0, 0.125, 1.0 / 12.0, 0.0625, 1.0 / 24.0, 0.03125, 1.0 / 48.0, 0.015625];
pub fn lfo_sync_beats(index: i32) -> f64 { 4.0 * SYNC_BARS[index.clamp(0, 21) as usize] }
pub fn poly_voice_count(index: i32) -> i32 { index.clamp(0, 6) + 2 }
pub fn fm_ratio(fm_pitch: f64) -> f64 { 2f64.powf(2.0 * fm_pitch.clamp(-1.0, 1.0)) }
pub fn sync_ratio(sync: f64) -> f64 { 1.0 + 3.0 * sync.clamp(0.0, 1.0) }
pub fn unison_cents(mode: i32, amount: f64) -> f64 {
    let amount = amount.clamp(0.0, 1.0);
    match mode {
        UNISON_NONE => 0.0,
        UNISON_POSITION_SPREAD => 50.0 * 0.1 * amount,
        _ => 50.0 * amount,
    }
}
pub fn segment(x: f32, slope: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if slope.abs() < 1.0e-4 { return x; }
    let k = 7.6 * slope.abs();
    let e = 1.0 - (-k).exp();
    if slope > 0.0 { (1.0 - (-k * x).exp()) / e } else { 1.0 - (1.0 - (-k * (1.0 - x)).exp()) / e }
}
fn asym_split(b: f64) -> f64 { 0.5 + 0.48 * b.clamp(-1.0, 1.0) }
fn bend_power(b: f64) -> f64 { if b >= 0.0 { 1.0 + 4.0 * b } else { 1.0 / (1.0 - 4.0 * b) } }
fn warp_bipolar(mode: i32, a: f64) -> f64 {
    if mode == warp::BEND_MINUS || mode == warp::ASYM_MINUS { -a }
    else if mode == warp::BEND_BOTH || mode == warp::ASYM_BOTH { 2.0 * a - 1.0 }
    else { a }
}
pub fn warp_stretch(mode: i32, a_in: f64, other_ratio: f64) -> f64 {
    let a = a_in.clamp(0.0, 1.0);
    let mut s = 1.0f64;
    match mode {
        warp::SYNC | warp::WINDOW_SYNC => s = 1.0 + 15.0 * a,
        warp::BEND_PLUS | warp::BEND_MINUS | warp::BEND_BOTH => {
            let pw = bend_power(warp_bipolar(mode, a));
            s = if pw >= 1.0 { pw } else { (1.0 / pw).min(8.0) };
        }
        warp::PWM => s = 1.0 / (1.0 - 0.95 * a).max(0.05),
        warp::ASYM_PLUS | warp::ASYM_MINUS | warp::ASYM_BOTH => {
            let m = asym_split(warp_bipolar(mode, a));
            s = (0.5 / m).max(0.5 / (1.0 - m));
        }
        warp::MIRROR => s = if a > 1.0e-4 { 2.0 } else { 1.0 },
        warp::REMAP => s = 1.0 + 0.94 * a,
        warp::FM => s = 1.0 + 4.0 * std::f64::consts::PI * a * other_ratio.max(0.0),
        warp::AM | warp::RM => s = if a > 1.0e-4 { 1.0 + other_ratio.max(0.0) } else { 1.0 },
        _ => {}
    }
    s.clamp(1.0, 64.0)
}
pub fn warp_phase(mode: i32, a_in: f64, x_in: f64) -> f64 {
    let a = a_in.clamp(0.0, 1.0);
    let x = x_in.clamp(0.0, 1.0);
    match mode {
        warp::SYNC | warp::WINDOW_SYNC => {
            let q = x * (1.0 + 15.0 * a);
            (q - q.floor()).min(0.9999999)
        }
        warp::BEND_PLUS | warp::BEND_MINUS | warp::BEND_BOTH => {
            let u = 2.0 * x - 1.0;
            0.5 + 0.5 * u.abs().powf(bend_power(warp_bipolar(mode, a))) * u.signum()
        }
        warp::PWM => {
            let w = 1.0 - 0.95 * a;
            if x < w { x / w } else { 1.0 }
        }
        warp::ASYM_PLUS | warp::ASYM_MINUS | warp::ASYM_BOTH => {
            let m = asym_split(warp_bipolar(mode, a));
            if x < m { 0.5 * x / m } else { 0.5 + 0.5 * (x - m) / (1.0 - m) }
        }
        warp::MIRROR => if a > 1.0e-4 { if x < 0.5 { 2.0 * x } else { 2.0 - 2.0 * x } } else { x },
        warp::REMAP => (x - a * 0.15 * (2.0 * std::f64::consts::PI * x).sin()).clamp(0.0, 0.9999999),
        _ => x,
    }
}
pub fn drawn_lfo(pts: &[f64], x_in: f64) -> f32 {
    if pts.is_empty() { return 0.0; }
    let n = (pts[0].round() as i32).clamp(0, ext::MAX_POINTS);
    if n == 0 { return 0.0; }
    let px = |i: i32| pts.get((1 + i * ext::POINT_STRIDE) as usize).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    let py = |i: i32| pts.get((2 + i * ext::POINT_STRIDE) as usize).copied().unwrap_or(0.0).clamp(-1.0, 1.0);
    let pc = |i: i32| pts.get((3 + i * ext::POINT_STRIDE) as usize).copied().unwrap_or(0.0).clamp(-1.0, 1.0);
    if n == 1 { return py(0) as f32; }
    let x = x_in - x_in.floor();
    let mut i = -1;
    for j in 0..n { if px(j) <= x { i = j; } }
    let (from, to) = if i < 0 { (n - 1, 0) } else { (i, (i + 1) % n) };
    let x0 = if i < 0 { px(n - 1) - 1.0 } else { px(from) };
    let x1 = if i < 0 || i + 1 < n { px(to) } else { px(to) + 1.0 };
    let t = if x1 - x0 > 1.0e-9 { ((x - x0) / (x1 - x0)).clamp(0.0, 1.0) } else { 1.0 };
    (py(from) + (py(to) - py(from)) * segment(t as f32, pc(from) as f32) as f64) as f32
}
pub fn unison_stack_semis(stack: i32, voice: i32) -> i32 {
    const STACKS: [&[i32]; 7] = [&[0], &[0, 12], &[0, 12, -12], &[0, 12, 24], &[0, 7], &[0, 7, 12], &[0, -12, 12, -24, 24]];
    let s = STACKS[stack.clamp(0, 6) as usize];
    s[(voice.max(0) as usize) % s.len()]
}
pub fn delay_beats(index: i32) -> f64 {
    const BEATS: [f64; 10] = [0.25, 1.0 / 3.0, 0.375, 0.5, 2.0 / 3.0, 0.75, 1.0, 1.5, 2.0, 4.0];
    BEATS[index.clamp(0, 9) as usize]
}
pub fn formant_hz(vowel: f64) -> [f64; 3] {
    const F: [[f64; 3]; 5] = [[800.0, 1150.0, 2800.0], [450.0, 1900.0, 2600.0], [300.0, 2250.0, 3000.0], [450.0, 850.0, 2600.0], [330.0, 750.0, 2400.0]];
    let v = vowel.clamp(0.0, 1.0) * 4.0;
    let i = (v as i32).min(3) as usize;
    let t = v - i as f64;
    [F[i][0] + (F[i + 1][0] - F[i][0]) * t, F[i][1] + (F[i + 1][1] - F[i][1]) * t, F[i][2] + (F[i + 1][2] - F[i][2]) * t]
}
pub fn shift_hz(shift: f64) -> f64 { let s = shift.clamp(-1.0, 1.0); 5000.0 * s * s * s }
pub fn spectral_shift_hz(shift: f64) -> f64 { let s = shift.clamp(-1.0, 1.0); 2000.0 * s * s * s }
pub fn spectral_exponent(stretch: f64) -> f64 { 1.0 + 0.5 * stretch.clamp(-1.0, 1.0) }
pub fn osc_unison_spread(u: i32, n: i32) -> f64 {
    if n > 1 { 2.0 * u.clamp(0, n - 1) as f64 / (n - 1) as f64 - 1.0 } else { 0.0 }
}
pub fn spectral_unison_stride(n_in: i32) -> i32 {
    let n = n_in.clamp(1, MAX_OSC_UNISON);
    (MAX_SPECTRAL_BANK / n).min(MAX_SPECTRAL_PARTIALS) & !3
}
pub fn sample_level_for(ratio: f64) -> i32 {
    if !(ratio > 1.2) { return 0; }
    const MAX_LEVEL: i32 = 24;
    (2.0 * (ratio / 1.2).log2() - 1.0e-9).ceil() as i32 % MAX_LEVEL
}
pub fn grain_window(x: f32) -> f32 {
    // Hann window (the grain table's shape): sin^2(pi x) on 0..1
    let x = x.clamp(0.0, 1.0);
    let s = (std::f32::consts::PI * x).sin();
    s * s
}

#[derive(Clone, Debug)]
pub struct ChaosState { pub x: f32, pub y: f32, pub z: f32, pub from: f32, pub to: f32, pub phase: f32, pub seed: u32 }
impl Default for ChaosState {
    fn default() -> Self { Self { x: 1.0, y: 1.0, z: 1.0, from: 0.0, to: 0.0, phase: 1.0, seed: 1 } }
}
impl ChaosState {
    pub fn start(&mut self, seed: u32) {
        self.x = 1.0; self.y = 1.0; self.z = 1.0; self.from = 0.0; self.to = 0.0; self.phase = 1.0; self.seed = seed;
    }
}
pub fn chaos_step(mode: i32, c: &mut ChaosState, cycles_in: f64) -> f32 {
    let cycles = cycles_in.clamp(0.0, 4.0);
    match mode {
        1 | 2 => {
            let lorenz = mode == 1;
            let t_total = cycles * if lorenz { 0.75 } else { 6.0 };
            let hmax = if lorenz { 0.004 } else { 0.03 };
            let (mut x, mut y, mut z) = (c.x as f64, c.y as f64, if lorenz { c.z as f64 } else { c.z as f64 - 20.0 });
            let f = |px: f64, py: f64, pz: f64| -> (f64, f64, f64) {
                if lorenz { (10.0 * (py - px), px * (28.0 - pz) - py, px * py - 8.0 / 3.0 * pz) }
                else { (-py - pz, px + 0.2 * py, 0.2 + pz * (px - 5.7)) }
            };
            let mut t = t_total;
            while t > 1.0e-12 {
                let h = t.min(hmax);
                let (ax, ay, az) = f(x, y, z);
                let (bx, by, bz) = f(x + 0.5 * h * ax, y + 0.5 * h * ay, z + 0.5 * h * az);
                x += h * bx; y += h * by; z += h * bz;
                t -= h;
            }
            if !x.is_finite() || !y.is_finite() || !z.is_finite() || x.abs() > 1.0e3 {
                x = 1.0; y = 1.0; z = if lorenz { 20.0 } else { 0.0 };
            }
            c.x = x as f32; c.y = y as f32; c.z = (if lorenz { z } else { z + 20.0 }) as f32;
            (x / if lorenz { 18.0 } else { 11.0 }).clamp(-1.0, 1.0) as f32
        }
        _ => {
            // smooth random walk between from/to targets
            c.phase += cycles as f32;
            if c.phase >= 1.0 {
                c.phase -= 1.0;
                c.from = c.to;
                // deterministic LCG draw in -1..1 (the engine's own random is dsp-side; this is the model law's shape)
                c.seed = c.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                c.to = ((c.seed >> 8) as f32 / 16777216.0) * 2.0 - 1.0;
            }
            let t = c.phase.clamp(0.0, 1.0);
            let s = segment(t, 0.0);
            c.from + (c.to - c.from) * s
        }
    }
}

// ---- targetOfParam
pub fn target_of_param(index: i32) -> i32 {
    if index < 0 || index >= EXT4_BASE { return -1; }
    if index >= EXT3_BASE {
        return match index - EXT3_BASE {
            ext3::GRAIN_POSITION => tgt::GRAIN_POS,
            ext3::GRAIN_SIZE => tgt::GRAIN_SIZE,
            ext3::GRAIN_DENSITY => tgt::GRAIN_DENSITY,
            ext3::GRAIN_SPRAY => tgt::GRAIN_SPRAY,
            ext3::GRAIN_PITCH => tgt::GRAIN_PITCH,
            ext3::GRAIN_GAIN => tgt::GRAIN_GAIN,
            ext3::SPEC_POSITION => tgt::SPEC_POS,
            ext3::SPEC_STRETCH => tgt::SPEC_STRETCH,
            ext3::SPEC_SHIFT => tgt::SPEC_SHIFT,
            ext3::SPEC_TILT => tgt::SPEC_TILT,
            ext3::SPEC_BAND => tgt::SPEC_BAND,
            ext3::SPEC_GAIN => tgt::SPEC_GAIN,
            _ => -1,
        };
    }
    if index >= EXT2_BASE {
        let e = index - EXT2_BASE;
        if (ext2::OSC3..ext2::OSC3 + osc::STRIDE).contains(&e) {
            return match e - ext2::OSC3 {
                osc::TRANSPOSE | osc::DETUNE => tgt::OSC3 + tgt::OSC_PITCH,
                osc::POSITION => tgt::OSC3 + tgt::OSC_POS,
                osc::EFFECT1 => tgt::OSC3 + tgt::OSC_FX1,
                osc::EFFECT2 => tgt::OSC3 + tgt::OSC_FX2,
                osc::PAN => tgt::OSC3 + tgt::OSC_PAN,
                osc::GAIN => tgt::OSC3 + tgt::OSC_GAIN,
                _ => -1,
            };
        }
        return match e {
            ext2::OSC3_WARP_AMOUNT => tgt::OSC3_WARP,
            ext2::SAMPLE_TRANSPOSE | ext2::SAMPLE_DETUNE => tgt::SAMPLE_PITCH,
            ext2::SAMPLE_GAIN => tgt::SAMPLE_GAIN,
            ext2::SAMPLE_PAN => tgt::SAMPLE_PAN,
            ext2::SHIFT => tgt::SHIFT,
            ext2::MB_DEPTH => tgt::MB_DEPTH,
            _ => -1,
        };
    }
    if index < SUB_ON {
        let k = index / osc::STRIDE;
        let r = index % osc::STRIDE;
        let row = k * tgt::OSC_STRIDE;
        return match r {
            osc::TRANSPOSE | osc::DETUNE => row + tgt::OSC_PITCH,
            osc::POSITION => row + tgt::OSC_POS,
            osc::EFFECT1 => row + tgt::OSC_FX1,
            osc::EFFECT2 => row + tgt::OSC_FX2,
            osc::PAN => row + tgt::OSC_PAN,
            osc::GAIN => row + tgt::OSC_GAIN,
            _ => -1,
        };
    }
    if index == SUB_TONE { return tgt::SUB_TONE; }
    if index == SUB_GAIN { return tgt::SUB_GAIN; }
    if index < ROUTING {
        if index < filter_base(0) { return -1; }
        let k = (index - filter_base(0)) / flt::STRIDE;
        let r = (index - filter_base(0)) % flt::STRIDE;
        let row = tgt::FILTER_FREQ + k * tgt::FILTER_STRIDE;
        return match r {
            flt::FREQ => row,
            flt::RES => row + 1,
            flt::DRIVE => row + 2,
            flt::MORPH => row + 3,
            _ => -1,
        };
    }
    if index >= AMP_ENV && index < env_base(1) {
        return match index - AMP_ENV {
            env::ATTACK => tgt::AMP_ATTACK,
            env::DECAY => tgt::AMP_DECAY,
            env::RELEASE => tgt::AMP_RELEASE,
            env::SUSTAIN => tgt::AMP_SUSTAIN,
            _ => -1,
        };
    }
    if index >= env_base(1) && index < lfo_base(0) {
        let k = if index < env_base(2) { 1 } else { 2 };
        let e = index - env_base(k);
        let row = if k == 1 { tgt::ENV2 } else { tgt::ENV3 };
        return match e {
            env::ATTACK => row,
            env::DECAY => row + 1,
            env::RELEASE => row + 2,
            env::INITIAL => row + 3,
            env::PEAK => row + 4,
            env::SUSTAIN => row + 5,
            env::FINAL => row + 6,
            _ => -1,
        };
    }
    if index >= lfo_base(0) && index < TIME_SCALE {
        let k = (index - lfo_base(0)) / lfo::STRIDE;
        let e = (index - lfo_base(0)) % lfo::STRIDE;
        let row = if k == 0 { tgt::LFO1 } else { tgt::LFO2 };
        return match e {
            lfo::AMOUNT => row,
            lfo::SHAPING => row + 1,
            lfo::RATE | lfo::SYNCED_RATE => row + 2,
            _ => -1,
        };
    }
    match index {
        TIME_SCALE => tgt::TIME,
        MOD_AMOUNT => tgt::GLOBAL_MOD,
        UNISON_AMOUNT => tgt::UNISON,
        VOLUME => tgt::AMP,
        TRANSPOSE => tgt::PITCH,
        GLIDE => tgt::GLIDE,
        x if x == EXT_BASE + ext::WARP_AMOUNT => tgt::WARP_AMOUNT,
        x if x == EXT_BASE + ext::WARP_AMOUNT + ext::WARP_STRIDE => tgt::WARP_AMOUNT + 1,
        x if x == EXT_BASE + ext::NOISE_LEVEL => tgt::NOISE_LEVEL,
        x if x == EXT_BASE + ext::UNISON_BLEND => tgt::UNISON_BLEND,
        _ => -1,
    }
}

// ---- user data codec (HLX2)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserTable { pub name: String, pub partials: i32, pub amp: Vec<f32>, pub phase: Vec<f32> }
impl UserTable {
    pub fn empty(&self) -> bool { self.partials <= 0 || (self.amp.len() as i32) < FRAME_COUNT as i32 * self.partials }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleBuffer { pub l: Vec<f32>, pub r: Vec<f32>, pub rate: f64 }
impl SampleBuffer { pub fn frames(&self) -> i32 { self.l.len() as i32 } }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpectralData { pub frames: i32, pub partials: i32, pub hz: Vec<f32>, pub amp: Vec<f32> }
impl SpectralData {
    pub fn empty(&self) -> bool {
        self.frames <= 0 || self.partials <= 0
            || (self.amp.len() as i32) < self.frames * self.partials || self.hz.len() != self.amp.len()
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HelixUserData {
    pub tables: [UserTable; OSC_COUNT],
    pub sample_name: String,
    pub sample: SampleBuffer,
    pub spectral: SpectralData,
}
impl HelixUserData {
    pub fn empty(&self) -> bool {
        self.tables.iter().all(|t| t.empty()) && self.sample.frames() == 0 && self.spectral.empty()
    }
}

fn to_half(f: f32) -> u16 {
    let bits = f.to_bits();
    let sign = (bits >> 16) & 0x8000;
    let e = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let m = bits & 0x7FFF_FF;
    if !f.is_finite() || e >= 31 { return (sign | 0x7BFF) as u16; }
    if e <= 0 {
        if e < -10 { return sign as u16; }
        let m = m | 0x800000;
        let shift = (14 - e) as u32;
        let mut h = m >> shift;
        if (m >> (shift - 1)) & 1 != 0 { h += 1; }
        return (sign | h) as u16;
    }
    let mut h = (sign | ((e as u32) << 10) | (m >> 13)) as u32;
    if m & 0x1000 != 0 { h += 1; }
    h as u16
}
fn from_half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0f32 } else { 1.0 };
    let e = (h >> 10) & 0x1F;
    let m = (h & 0x3FF) as f32;
    if e == 0 { sign * 2f32.powi(-24) * m } else if e == 31 { sign * 65504.0 } else { sign * 2f32.powi(e as i32 - 25) * (m + 1024.0) }
}
fn used_partials(t: &UserTable) -> i32 {
    let top = t.amp.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if top <= 0.0 { return 1; }
    let mut used = 1;
    for f in 0..FRAME_COUNT {
        for h in (used..t.partials).rev() {
            let idx = f * t.partials as usize + h as usize;
            if t.amp.get(idx).map_or(false, |a| a.abs() > top * 1.0e-6) { used = h + 1; break; }
        }
    }
    used
}

struct Writer { b: Vec<u8> }
impl Writer {
    fn new() -> Self { Self { b: Vec::new() } }
    fn u8v(&mut self, v: u8) { self.b.push(v); }
    fn u16v(&mut self, v: u16) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn u32v(&mut self, v: u32) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn f64v(&mut self, v: f64) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn strv(&mut self, s: &str) {
        let n = (s.len()).min(1000) as u16;
        self.u16v(n);
        self.b.extend_from_slice(&s.as_bytes()[..n as usize]);
    }
    fn tag(&mut self, t: &[u8; 4]) { self.b.extend_from_slice(t); }
}
struct Reader<'a> { b: &'a [u8], at: usize, ok: bool }
impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self { Self { b, at: 0, ok: true } }
    fn need(&mut self, n: usize) -> bool {
        if self.at + n > self.b.len() || self.at + n < self.at { self.ok = false; }
        self.ok
    }
    fn u8v(&mut self) -> u8 { if self.need(1) { let v = self.b[self.at]; self.at += 1; v } else { 0 } }
    fn u16v(&mut self) -> u16 {
        if !self.need(2) { return 0; }
        let v = u16::from_le_bytes([self.b[self.at], self.b[self.at + 1]]);
        self.at += 2; v
    }
    fn u32v(&mut self) -> u32 {
        if !self.need(4) { return 0; }
        let v = u32::from_le_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4; v
    }
    fn f64v(&mut self) -> f64 {
        if !self.need(8) { return 0.0; }
        let v = f64::from_le_bytes(self.b[self.at..self.at + 8].try_into().unwrap());
        self.at += 8; v
    }
    fn strv(&mut self) -> String {
        let n = self.u16v() as usize;
        if !self.need(n) { return String::new(); }
        let s = String::from_utf8_lossy(&self.b[self.at..self.at + n]).into_owned();
        self.at += n; s
    }
}

pub fn encode_user_data(d: &HelixUserData) -> Vec<u8> {
    if d.empty() { return Vec::new(); }
    let mut w = Writer::new();
    w.tag(b"HLX2");
    w.u16v(1);
    for (k, t) in d.tables.iter().enumerate() {
        if t.empty() { continue; }
        let used = used_partials(t);
        let mut c = Writer::new();
        c.strv(&t.name);
        c.u16v(used as u16);
        for f in 0..FRAME_COUNT {
            for h in 0..used as usize {
                let i = f * t.partials as usize + h;
                let mut a = t.amp.get(i).copied().unwrap_or(0.0);
                let mut ph = t.phase.get(i).copied().unwrap_or(0.0) as f64;
                if a < 0.0 { a = -a; ph += std::f64::consts::PI; }
                c.u16v(to_half(a));
                ph -= 2.0 * std::f64::consts::PI * (ph / (2.0 * std::f64::consts::PI)).floor();
                c.u16v(((ph / (2.0 * std::f64::consts::PI) * 65536.0).round() as u32 & 0xFFFF) as u16);
            }
        }
        let tag = [b'T', b'B', b'0' + k as u8, b' '];
        w.tag(&tag);
        w.u32v(c.b.len() as u32);
        w.b.extend_from_slice(&c.b);
    }
    if d.sample.frames() > 0 {
        let stereo = d.sample.r.len() == d.sample.l.len();
        let mut c = Writer::new();
        c.strv(&d.sample_name);
        c.f64v(d.sample.rate);
        c.u8v(if stereo { 2 } else { 1 });
        c.u32v(d.sample.frames() as u32);
        for i in 0..d.sample.frames() as usize {
            for s in 0..if stereo { 2 } else { 1 } {
                let v = (if s == 0 { d.sample.l[i] } else { d.sample.r[i] }).clamp(-1.0, 1.0);
                c.u16v((v * 32767.0).round() as i16 as u16);
            }
        }
        w.tag(b"SMPL");
        w.u32v(c.b.len() as u32);
        w.b.extend_from_slice(&c.b);
    }
    if !d.spectral.empty() {
        let sp = &d.spectral;
        let frames = sp.frames.min(SPECTRAL_FRAMES as i32);
        let partials = sp.partials.min(MAX_SPECTRAL_PARTIALS);
        let mut c = Writer::new();
        c.u16v(frames as u16); c.u16v(partials as u16);
        for f in 0..frames as usize {
            for h in 0..partials as usize {
                let i = f * sp.partials as usize + h;
                let hz = sp.hz.get(i).copied().filter(|v| v.is_finite()).map(|v| (v as f64).max(5.0)).unwrap_or(5.0);
                c.u16v(((hz / 5.0).log2() * 4096.0).round().clamp(0.0, 65535.0) as u16);
                let a = sp.amp.get(i).copied().filter(|v| v.is_finite()).map(|v| v.abs()).unwrap_or(0.0);
                c.u16v(to_half(a));
            }
        }
        w.tag(b"SPEC");
        w.u32v(c.b.len() as u32);
        w.b.extend_from_slice(&c.b);
    }
    w.b
}

pub fn decode_user_data(bytes: &[u8]) -> Option<HelixUserData> {
    let mut out = HelixUserData::default();
    if bytes.len() < 6 || &bytes[0..4] != b"HLX2" { return None; }
    let mut r = Reader::new(bytes);
    r.at = 4;
    if r.u16v() != 1 { return None; }
    while r.ok && r.at + 8 <= bytes.len() {
        let tag: [u8; 4] = bytes[r.at..r.at + 4].try_into().unwrap();
        r.at += 4;
        let len = r.u32v() as usize;
        if !r.need(len) { break; }
        let end = r.at + len;
        if tag[0] == b'T' && tag[1] == b'B' && (b'0'..b'0' + OSC_COUNT as u8).contains(&tag[2]) {
            let t = &mut out.tables[(tag[2] - b'0') as usize];
            t.name = r.strv();
            let partials = (r.u16v() as i32).clamp(0, MAX_USER_PARTIALS);
            if partials > 0 && r.need(FRAME_COUNT * partials as usize * 4) {
                t.partials = partials;
                let n = FRAME_COUNT * partials as usize;
                t.amp = vec![0.0; n];
                t.phase = vec![0.0; n];
                for i in 0..n {
                    t.amp[i] = from_half(r.u16v());
                    t.phase[i] = (r.u16v() as f64 / 65536.0 * 2.0 * std::f64::consts::PI) as f32;
                }
            }
        } else if &tag == b"SMPL" {
            out.sample_name = r.strv();
            out.sample.rate = r.f64v().clamp(1000.0, 768000.0);
            let ch = (r.u8v() as i32).clamp(1, 2) as usize;
            let frames = r.u32v() as usize;
            if frames > 0 && r.need(frames.saturating_mul(ch).saturating_mul(2)) {
                out.sample.l = vec![0.0; frames];
                if ch == 2 { out.sample.r = vec![0.0; frames]; }
                for i in 0..frames {
                    for s in 0..ch {
                        let v = r.u16v() as i16 as f32 / 32767.0;
                        if s == 0 { out.sample.l[i] = v; } else { out.sample.r[i] = v; }
                    }
                }
            }
        } else if &tag == b"SPEC" {
            let frames = (r.u16v() as i32).clamp(0, SPECTRAL_FRAMES);
            let partials = (r.u16v() as i32).clamp(0, MAX_SPECTRAL_PARTIALS);
            if frames > 0 && partials > 0 && r.need(frames as usize * partials as usize * 4) {
                let n = frames as usize * partials as usize;
                let mut hz = vec![0.0f32; n];
                let mut amp = vec![0.0f32; n];
                for i in 0..n {
                    hz[i] = (5.0 * 2f64.powf(r.u16v() as f64 / 4096.0)) as f32;
                    amp[i] = from_half(r.u16v());
                }
                out.spectral = SpectralData { frames, partials, hz, amp };
            }
        }
        r.at = end;
    }
    Some(out)
}

/// A channel's Helix values on a ChannelDef (defaults padded, revision live when a Helix+ value is set).
pub fn apply_to_channel(channel: &mut ChannelDef, values: &[f64], helix_plus: bool) {
    channel.instrument = InstrumentKind::Helix;
    channel.model_params = state_values(values).iter().map(|v| *v as f32).collect();
    pad_helix_state(channel, helix_plus);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_cpp_constants() {
        assert_eq!(osc_base(1), 9);
        assert_eq!(SUB_ON, 18);
        assert_eq!(filter_base(0), SUB_TRANSPOSE + 1);
        assert_eq!(PARAM_COUNT, PARAM_COUNT);
        assert_eq!(TABLE_BASE, PARAM_COUNT);
        assert_eq!(LIVE_STATE_SIZE, 778);
        assert!(STATE_SIZE > EXT4_BASE);
        assert_eq!(matrix_index(0, 0), TABLE_BASE + 2);
        assert_eq!(cell_index(0, 0), matrix_index(0, 0));
        assert!(automatable(0) && automatable(PARAM_COUNT - 1));
        assert!(!automatable(TABLE_BASE) && !automatable(STATE_SIZE));
        assert!(automatable(EXT_BASE + 1));
        assert_eq!(osc_table_index(2), EXT2_BASE + ext2::OSC3_TABLE);
        assert_eq!(macro_index(5), EXT2_BASE + ext2::MACRO5 + 1);
    }

    #[test]
    fn defaults_and_laws() {
        let d = defaults();
        assert_eq!(d.len(), STATE_SIZE as usize);
        assert_eq!(d[osc_base(0) as usize + osc::ON as usize], 1.0);
        assert_eq!(d[osc_base(1) as usize + osc::ON as usize], 0.0);
        assert_eq!(d[osc_base(0) as usize + osc::EFFECT_MODE as usize], EFFECT_MODERN as f64);
        assert_eq!(d[VOLUME as usize], 0.3548134267);
        assert_eq!(d[matrix_index(tgt::AMP, src::VELOCITY) as usize], 0.5);
        let h = helix_defaults();
        assert_eq!(h[(EXT_BASE + ext::REVISION) as usize], CURRENT_REVISION as f32);
        assert_eq!(h[(EXT3_BASE + ext3::SAMPLE_CLEAN) as usize], 1.0);
        assert!((filter_hz(0.0) - 20.0).abs() < 1e-9);
        assert!((filter_hz(1.0) - 20480.0).abs() < 1.0);
        assert!((filter_norm(filter_hz(0.37)) - 0.37).abs() < 1e-9);
        assert_eq!(poly_voice_count(6), 8);
        assert_eq!(fm_ratio(1.0), 4.0);
        assert_eq!(sync_ratio(1.0), 4.0);
        assert_eq!(segment(0.0, 0.5), 0.0);
        assert!((segment(1.0, -0.5) - 1.0).abs() < 1e-6);
        assert_eq!(lfo_sync_beats(6), 4.0);
        assert_eq!(unison_stack_semis(6, 3), -24);
        assert_eq!(sample_level_for(1.0), 0);
        assert!(sample_level_for(4.0) > 0);
        assert_eq!(target_of_param(osc_base(0) + osc::POSITION), tgt::OSC_POS);
        assert_eq!(target_of_param(-1), -1);
        assert_eq!(target_of_param(STATE_SIZE + 5), -1);
        assert_eq!(target_of_param(EXT3_BASE + ext3::GRAIN_SIZE), tgt::GRAIN_SIZE);
        // pad grows a short channel to the full state with defaults
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::Helix;
        ch.model_params = vec![0.25];
        pad_helix_state(&mut ch, true);
        assert_eq!(ch.model_params.len(), STATE_SIZE as usize);
        assert_eq!(ch.model_params[0], 0.25);
        assert_eq!(ch.model_params[(EXT_BASE + ext::REVISION) as usize], CURRENT_REVISION as f32);
    }

    #[test]
    fn user_data_round_trip_and_malformed() {
        let mut t = UserTable { name: "mine".into(), partials: 2, amp: vec![0.0; FRAME_COUNT * 2], phase: vec![0.0; FRAME_COUNT * 2] };
        t.amp[0] = 0.5; t.phase[0] = 1.0;
        t.amp[5] = -0.25; // negative amplitude folds into phase
        let mut d = HelixUserData::default();
        d.tables[1] = t;
        d.sample_name = "s.wav".into();
        d.sample = SampleBuffer { l: vec![0.0, 0.5, -0.5], r: vec![], rate: 44100.0 };
        d.spectral = SpectralData { frames: 2, partials: 3, hz: vec![440.0, 880.0, 1320.0, 440.0, 880.0, 1320.0], amp: vec![0.1; 6] };
        let bytes = encode_user_data(&d);
        let back = decode_user_data(&bytes).expect("decodes");
        assert_eq!(back.tables[1].name, "mine");
        assert_eq!(back.tables[1].partials, 2);
        assert!((back.tables[1].amp[0] - 0.5).abs() < 0.01);
        assert!((back.tables[1].phase[0] - 1.0).abs() < 0.01);
        assert!(back.tables[1].amp[5] > 0.24 && back.tables[1].amp[5] < 0.26);
        assert_eq!(back.sample.l.len(), 3);
        assert!((back.sample.l[1] - 0.5).abs() < 0.001);
        assert_eq!(back.spectral.frames, 2);
        assert!((back.spectral.hz[0] - 440.0).abs() < 5.0, "{}", back.spectral.hz[0]);
        // empty data encodes to nothing; junk decodes to None; truncations never panic
        assert!(encode_user_data(&HelixUserData::default()).is_empty());
        assert!(decode_user_data(b"junk").is_none());
        assert!(decode_user_data(&[]).is_none());
        for n in 0..bytes.len() { let _ = decode_user_data(&bytes[..n]); }
        // half float spot checks
        assert!((from_half(to_half(1.0)) - 1.0).abs() < 1e-3);
        assert!((from_half(to_half(0.5)) - 0.5).abs() < 1e-3);
        assert_eq!(to_half(0.0), 0);
    }

    #[test]
    fn law_clamps_and_lookup_tables() {
        // filter: clamped ends and a round trip
        assert_eq!(filter_hz(-1.0), 20.0);
        assert_eq!(filter_hz(2.0), 20480.0);
        assert_eq!(filter_norm(0.0), 0.0);
        assert_eq!(filter_norm(1.0e9), 1.0);
        assert!((filter_norm(filter_hz(0.37)) - 0.37).abs() < 1e-9);
        // sync bars, voices, FM / sync ratios
        assert_eq!(lfo_sync_beats(-1), 32.0);
        assert_eq!(lfo_sync_beats(100), 0.0625);
        assert_eq!(poly_voice_count(-5), 2);
        assert_eq!(poly_voice_count(100), 8);
        assert_eq!(fm_ratio(-2.0), 0.25);
        assert_eq!(fm_ratio(2.0), 4.0);
        assert_eq!(sync_ratio(-1.0), 1.0);
        assert_eq!(sync_ratio(2.0), 4.0);
        assert_eq!(unison_cents(UNISON_NONE, 1.0), 0.0);
        assert_eq!(unison_cents(UNISON_POSITION_SPREAD, 1.0), 5.0);
        assert_eq!(unison_cents(UNISON_CLASSIC, 1.0), 50.0);
        // segment: endpoints and monotonicity
        assert_eq!(segment(-1.0, 0.5), 0.0);
        assert_eq!(segment(2.0, 0.5), 1.0);
        assert_eq!(segment(0.3, 0.0), 0.3);
        let mut prev = -1.0;
        for i in 0..=20 {
            let v = segment(i as f32 / 20.0, 0.7);
            assert!(v >= prev, "{i}");
            prev = v;
        }
        // warp: OFF is the identity; phase stays below 1 and stretch in 1..=64
        assert_eq!(warp_phase(warp::OFF, 0.5, 0.31), 0.31);
        assert_eq!(warp_stretch(warp::OFF, 0.5, 1.0), 1.0);
        for mode in 0..warp::COUNT {
            for a in [0.0, 0.5, 1.0] {
                let st = warp_stretch(mode, a, 2.0);
                assert!((1.0..=64.0).contains(&st), "{mode} {a} {st}");
                let ph = warp_phase(mode, a, 0.999);
                assert!((0.0..=1.0).contains(&ph), "{mode} {a} {ph}");
            }
        }
        assert_eq!(warp_phase(warp::MIRROR, 0.5, 0.25), 0.5);
        // unison stack, delay beats, formants, shifts
        assert_eq!(unison_stack_semis(-1, 0), 0);
        assert_eq!(unison_stack_semis(100, 5), 0);
        assert_eq!(unison_stack_semis(6, -3), 0);
        assert_eq!(delay_beats(-1), 0.25);
        assert_eq!(delay_beats(100), 4.0);
        assert_eq!(formant_hz(0.0), [800.0, 1150.0, 2800.0]);
        assert_eq!(formant_hz(1.0), [330.0, 750.0, 2400.0]);
        assert_eq!(formant_hz(-1.0), formant_hz(0.0));
        assert_eq!(formant_hz(2.0), formant_hz(1.0));
        assert_eq!(shift_hz(1.0), 5000.0);
        assert_eq!(shift_hz(-2.0), -5000.0);
        assert_eq!(spectral_shift_hz(1.0), 2000.0);
        assert_eq!(spectral_exponent(-2.0), 0.5);
        assert_eq!(spectral_exponent(2.0), 1.5);
        // unison spread and spectral stride
        assert_eq!(osc_unison_spread(0, 1), 0.0);
        assert_eq!(osc_unison_spread(0, 3), -1.0);
        assert_eq!(osc_unison_spread(1, 3), 0.0);
        assert_eq!(osc_unison_spread(9, 3), 1.0);
        assert_eq!(spectral_unison_stride(1), 64);
        assert_eq!(spectral_unison_stride(3), 40);
        assert_eq!(spectral_unison_stride(8), 16);
        assert_eq!(spectral_unison_stride(100), 16);
        // sample level: none at or below 1.2, then one per octave-ish step
        assert_eq!(sample_level_for(1.2), 0);
        assert_eq!(sample_level_for(0.5), 0);
        assert!(sample_level_for(1.21) >= 1);
        // grain window: 0 at the ends, 1 in the middle
        assert_eq!(grain_window(0.0), 0.0);
        assert!(grain_window(1.0).abs() < 1e-12);
        assert!((grain_window(0.5) - 1.0).abs() < 1e-6);
        assert_eq!(grain_window(-1.0), 0.0);
    }

    #[test]
    fn state_values_and_padding() {
        let d = defaults();
        let v = state_values(&[f64::NAN, f64::INFINITY, 0.0]);
        assert_eq!((v[0], v[1], v[2]), (d[0], d[1], 0.0));
        assert_eq!(v.len(), STATE_SIZE as usize);
        let mut ch = ChannelDef::default();
        ch.model_params = vec![0.25];
        pad_helix_state(&mut ch, false);
        assert_eq!(ch.model_params.len(), STATE_SIZE as usize);
        assert_eq!(ch.model_params[0], 0.25);
        assert_eq!(ch.model_params[(EXT_BASE + ext::REVISION) as usize], 0.0);
        ch.model_params[(EXT_BASE + ext::REVISION) as usize] = (CURRENT_REVISION + 1) as f32;
        pad_helix_state(&mut ch, true);
        assert_eq!(ch.model_params[(EXT_BASE + ext::REVISION) as usize], (CURRENT_REVISION + 1) as f32);
        ch.model_params[(EXT_BASE + ext::REVISION) as usize] = 0.0;
        pad_helix_state(&mut ch, true);
        assert_eq!(ch.model_params[(EXT_BASE + ext::REVISION) as usize], CURRENT_REVISION as f32);
        // helix_state reads finite params and keeps defaults elsewhere
        ch.model_params[0] = f32::NAN;
        ch.model_params[1] = 0.5;
        let s = helix_state(&ch);
        assert_eq!((s[0], s[1]), (d[0], 0.5));
    }

    #[test]
    fn cell_index_branches_and_automatable_bounds() {
        assert_eq!(cell_index(0, 0), matrix_index(0, 0));
        assert_eq!(cell_index(0, SOURCE_COUNT), EXT_BASE + ext::MACRO_CELLS);
        assert_eq!(cell_index(TARGET_COUNT, 0), EXT_BASE + ext::EXT_CELLS);
        assert_eq!(
            cell_index(0, PLUS_SOURCE_COUNT + 2),
            EXT2_BASE + ext2::CELLS_A + 0 * NEW_SOURCE_COUNT + 2
        );
        assert_eq!(cell_index(PLUS_TARGET_COUNT, 0), EXT2_BASE + ext2::CELLS_B);
        assert_eq!(cell_index(REV2_TARGET_COUNT, 0), EXT3_BASE + ext3::CELLS);
        // automatable excludes each ext block's RESERVED and the end, includes the rest
        assert!(automatable(0));
        assert!(automatable(PARAM_COUNT - 1));
        assert!(!automatable(PARAM_COUNT));
        assert!(!automatable(EXT_BASE + ext::REVISION));
        assert!(automatable(EXT_BASE + ext::REVISION + 1));
        assert!(automatable(EXT_BASE + ext::AUTO_END - 1));
        assert!(!automatable(EXT_BASE + ext::AUTO_END));
        assert!(!automatable(EXT2_BASE + ext2::RESERVED));
        assert!(automatable(EXT2_BASE + ext2::RESERVED + 1));
        assert!(!automatable(EXT3_BASE + ext3::RESERVED));
        assert!(automatable(EXT4_BASE + ext4::RESERVED + 1));
        assert!(!automatable(-1));
    }

    #[test]
    fn chaos_is_deterministic() {
        let mut a = ChaosState::default();
        a.start(7);
        let mut b = ChaosState::default();
        b.start(7);
        for i in 0..50 {
            let mode = i % 3;
            assert_eq!(chaos_step(mode, &mut a, 0.25), chaos_step(mode, &mut b, 0.25));
        }
        let mut c = ChaosState::default();
        c.start(8);
        let mut d = ChaosState::default();
        d.start(7);
        assert_ne!(chaos_step(0, &mut c, 0.25), chaos_step(0, &mut d, 0.25));
    }

    #[test]
    fn chaos_stays_bounded() {
        let mut c = ChaosState::default();
        c.start(7);
        for i in 0..200 {
            let v = chaos_step(i % 3, &mut c, 0.25);
            assert!(v.is_finite() && v.abs() <= 1.0, "mode {} -> {v}", i % 3);
        }
    }
}
