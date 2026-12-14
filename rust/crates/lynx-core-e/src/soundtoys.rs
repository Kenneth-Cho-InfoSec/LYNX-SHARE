//! Soundtoys state translators (the C++ `PluginSubstitutes.cpp` Soundtoys sections):
//! the round-135 and round-136 known-state tables and the round-190kv factory-preset
//! tables. A Soundtoys state is text (`WIDGET = …; PRESET =<encoded>;`); the payload is
//! never decoded, only hashed.

use lynx_core::song::mixer::{EffectKind, EffectSlot, MAX_EFFECT_PARAMS};
use lynx_effect_registry as registry;

use crate::plugin_substitutes::{soundtoys_fingerprint, soundtoys_preset_hash, soundtoys_state_hash, soundtoys_widget};

#[path = "soundtoys_tables.rs"]
mod tables;
use tables::*;

/// A round-135 known state: the FNV-1a hash of the preset payload and the LYNX
/// (parameter, value) pairs read back from the official plug-in. (C++ `KnownState`)
pub struct KnownState {
    pub hash: u64,
    pub values: &'static [(usize, f32)],
}

/// A round-136 Decapitator state: style, drive, punish, low cut, thump, tone, high cut,
/// steep, mix, output. (C++ `DecapitatorState`)
pub struct DecapitatorState {
    pub hash: u64,
    pub v: [f32; 10],
    pub slots: i32,
}

/// A round-136 Little AlterBoy state: pitch, formant, drive, mix, shift mode, formant link.
pub struct AlterBoyState {
    pub hash: u64,
    pub v: [f32; 6],
    pub slots: i32,
}

/// A round-136 PanMan state (Auto-pan parameters 7 … 18).
pub struct PanManState {
    pub hash: u64,
    pub v: [f32; 12],
    pub slots: i32,
}

/// A round-136 EchoBoy state: tape voicing, Note L, loop gain per period, mix.
pub struct EchoBoyState {
    pub hash: u64,
    pub voicing: i32,
    pub note: f32,
    pub loop_gain: f32,
    pub mix: f32,
    pub slots: i32,
}

/// One mapped factory-preset value. (C++ `FactoryParam`)
pub struct FactoryParam {
    pub index: u16,
    pub value: f32,
}

/// A factory preset: fingerprint and a run of its table's parameter list. (C++ `FactoryState`)
pub struct FactoryState {
    pub fingerprint: u64,
    pub first: u16,
    pub count: u16,
}

/// A Soundtoys plug-in's factory-preset table. (C++ `FactoryTable`)
pub struct FactoryTable {
    pub widget: &'static str,
    pub kind: EffectKind,
    pub states: &'static [FactoryState],
    pub params: &'static [FactoryParam],
}

/// A Little AlterBoy factory preset (handled by the LYNX Tune mapping, not a parameter run).
pub struct AlterBoyFactory {
    pub fingerprint: u64,
    pub v: [f32; 6],
}

// Parameter indices of the effects the translators target. They are the C++ enums'
// values; the Rust effect registry keeps the same order. Only the ones used are here.
mod p {
    pub const EMBER_VOICING: usize = 72;
    pub const EMBER_CLASSIC_STYLE: usize = 73;
    // classic style … classic output are 73 … 82, in the order the Decapitator state stores them
    pub const ECHO_TAPE_VOICING: usize = 74;
    pub const ECHO_SYNC_L: usize = 2;
    pub const ECHO_SYNC_R: usize = 5;
    pub const ECHO_NOTE_L: usize = 3;
    pub const ECHO_NOTE_R: usize = 6;
    pub const ECHO_FEEDBACK: usize = 11;
    pub const ECHO_MIX: usize = 0;
    pub const ECHO_OUTPUT: usize = 29;
    pub const AUTO_PAN_COUNT: usize = 16;

    pub const TUNE_SCALE: usize = 1;
    pub const TUNE_RETUNE: usize = 2;
    pub const TUNE_HUMANIZE: usize = 3;
    pub const TUNE_FORMANT_PRESERVE: usize = 4;
    pub const TUNE_FORMANT_SHIFT: usize = 5;
    pub const TUNE_TRANSPOSE: usize = 6;
    pub const TUNE_MIX: usize = 11;
    pub const TUNE_NOTE_C: usize = 13;
    pub const TUNE_FLEX_TUNE: usize = 25;
    pub const TUNE_BYPASS_C: usize = 27;
    pub const TUNE_DRIVE_STAGE: usize = 55;
    pub const TUNE_DRIVE: usize = 56;
    pub const TUNE_WIDE_FORMANT: usize = 57;
    pub const TUNE_OUTPUT_TRIM: usize = 58;
}

/// How many known Soundtoys states the round-135 tables hold. (C++ `knownSoundtoysStates`)
pub fn known_soundtoys_states() -> usize {
    ST135_ALTER_BOY_STATES.len() + ST135_DECAPITATOR_STATES.len() + ST135_PAN_MAN_STATES.len()
}

fn translate_known(table: &[KnownState], kind: EffectKind, state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != kind {
        return 0;
    }
    let Some(h) = soundtoys_state_hash(state) else { return 0 };
    for k in table {
        if k.hash == h {
            for &(param, value) in k.values {
                if param < MAX_EFFECT_PARAMS {
                    slot.params[param] = value;
                }
            }
            return k.values.len() as i32;
        }
    }
    0
}

/// Round-135 Voice Shift known states. (C++ `translateAlterBoy`, maybe unused)
pub fn translate_soundtoys_alter_boy_135(state: &[u8], slot: &mut EffectSlot) -> i32 {
    translate_known(ST135_ALTER_BOY_STATES, EffectKind::VoiceShift, state, slot)
}

/// Round-135 Ember known states. (C++ `translateDecapitator`, maybe unused)
pub fn translate_soundtoys_decapitator_135(state: &[u8], slot: &mut EffectSlot) -> i32 {
    translate_known(ST135_DECAPITATOR_STATES, EffectKind::Ember, state, slot)
}

/// Round-135 Auto-pan known states. (C++ `translatePanMan`, maybe unused)
pub fn translate_soundtoys_pan_man_135(state: &[u8], slot: &mut EffectSlot) -> i32 {
    translate_known(ST135_PAN_MAN_STATES, EffectKind::AutoPan, state, slot)
}

/// The fingerprints of a plug-in's factory presets, in table order. (C++ `factoryFingerprintsOf`)
pub fn factory_fingerprints(widget: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for t in FACTORY_TABLES {
        if widget == t.widget {
            out.extend(t.states.iter().map(|s| s.fingerprint));
        }
    }
    if widget == "Little AlterBoy" {
        out.extend(ALTER_BOY_FACTORY.iter().map(|s| s.fingerprint));
    }
    out
}

/// A factory preset of the state's plug-in: the LYNX effect's new-instance values with
/// the preset's mapped values on top. 0 = not a factory preset (the slot is unchanged).
/// (C++ `applyFactoryPreset`)
pub fn apply_factory_preset(widget: &str, fingerprint: u64, slot: &mut EffectSlot) -> i32 {
    if fingerprint == 0 {
        return 0;
    }
    for t in FACTORY_TABLES {
        if widget != t.widget || slot.kind != t.kind {
            continue;
        }
        let Ok(pos) = t.states.binary_search_by(|s| s.fingerprint.cmp(&fingerprint)) else {
            return 0;
        };
        let hit = &t.states[pos];
        let fresh = registry::make_effect_slot(slot.kind);
        for i in 0..MAX_EFFECT_PARAMS {
            slot.params[i] = fresh.params[i];
        }
        for i in 0..hit.count as usize {
            let param = &t.params[hit.first as usize + i];
            if (param.index as usize) < MAX_EFFECT_PARAMS {
                slot.params[param.index as usize] = param.value;
            }
        }
        slot.mix = 1.0;
        return hit.count as i32;
    }
    0
}

/// Little AlterBoy's normalised pitch, formant, drive, mix, shift mode and formant link
/// on LYNX Tune (round 136). (C++ `applyAlterBoy`)
pub fn apply_alter_boy(v: &[f32; 6], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::LynxTune {
        return 0;
    }
    let pitch = -12.0 + 24.0 * v[0];
    let formant = -12.0 + 24.0 * v[1];
    let mode = ((v[4] * 2.0).round() as i32).clamp(0, 2); // transpose, quantize, robot
    let params = &mut slot.params;
    params[p::TUNE_SCALE] = 0.0; // chromatic
    params[p::TUNE_RETUNE] = 0.0;
    params[p::TUNE_HUMANIZE] = 0.0;
    params[p::TUNE_FLEX_TUNE] = 0.0;
    for k in 0..12 {
        params[p::TUNE_NOTE_C + k] = 1.0;
        params[p::TUNE_BYPASS_C + k] = if mode == 0 { 1.0 } else { 0.0 }; // Transpose: no correction
    }
    params[p::TUNE_TRANSPOSE] = ((pitch.round() as i32).clamp(-12, 12) + 12) as f32 / 24.0;
    let wide = formant.abs() > 7.0;
    params[p::TUNE_WIDE_FORMANT] = if wide { 1.0 } else { 0.0 };
    params[p::TUNE_FORMANT_SHIFT] = (formant / if wide { 24.0 } else { 14.0 } + 0.5).clamp(0.0, 1.0);
    params[p::TUNE_FORMANT_PRESERVE] = if v[5] >= 0.5 { 0.0 } else { 1.0 };
    params[p::TUNE_DRIVE_STAGE] = 1.0;
    params[p::TUNE_DRIVE] = v[2];
    params[p::TUNE_MIX] = v[3];
    params[p::TUNE_OUTPUT_TRIM] = 0.5;
    slot.mix = 1.0;
    8
}

/// The factory-preset entry for a widget and fingerprint, including Little AlterBoy.
/// (C++ `applyFactoryPresetOf`)
pub fn apply_soundtoys_factory_preset(widget: &str, fingerprint: u64, slot: &mut EffectSlot) -> i32 {
    if widget == "Little AlterBoy" {
        if slot.kind != EffectKind::LynxTune {
            return 0;
        }
        for st in ALTER_BOY_FACTORY {
            if st.fingerprint == fingerprint {
                return apply_alter_boy(&st.v, slot);
            }
        }
        return 0;
    }
    apply_factory_preset(widget, fingerprint, slot)
}

/// The factory fingerprint of a state. (C++ `soundtoysFactoryFingerprint`)
pub fn soundtoys_factory_fingerprint(state: &[u8]) -> u64 {
    soundtoys_fingerprint(state)
}

/// The factory fingerprints of a widget. (C++ `soundtoysFactoryFingerprints`)
pub fn soundtoys_factory_fingerprints(widget: &str) -> Vec<u64> {
    factory_fingerprints(widget)
}

/// Translates a state by its widget's factory-preset table. (C++ `translateSoundtoysFactory`)
pub fn translate_soundtoys_factory(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let widget = soundtoys_widget(state);
    if widget.is_empty() {
        return 0;
    }
    apply_factory_preset(&widget, soundtoys_fingerprint(state), slot)
}

/// Decapitator's round-136 known states, then its factory presets. (C++ `translateSoundtoysDecapitator`)
pub fn translate_soundtoys_decapitator(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::Ember {
        return 0;
    }
    let h = soundtoys_preset_hash(state);
    for st in ST136_DECAPITATOR_STATES {
        if st.hash != h {
            continue;
        }
        const ORDER: [usize; 10] = [73, 74, 75, 76, 77, 78, 79, 80, 81, 82];
        slot.params[p::EMBER_VOICING] = 1.0;
        for (i, &index) in ORDER.iter().enumerate() {
            slot.params[index] = st.v[i];
        }
        slot.mix = 1.0;
        return 10;
    }
    translate_soundtoys_factory(state, slot)
}

/// PanMan's round-136 rhythm states. (C++ `translateSoundtoysPanMan`)
pub fn translate_soundtoys_pan_man(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::AutoPan {
        return 0;
    }
    let h = soundtoys_preset_hash(state);
    for st in ST136_PAN_MAN_STATES {
        if st.hash != h {
            continue;
        }
        for i in 0..12 {
            slot.params[p::AUTO_PAN_COUNT + i] = st.v[i]; // round 136's Rhythm voicing params
        }
        slot.mix = 1.0;
        return 12;
    }
    0
}

/// Little AlterBoy's round-136 known states, then its factory presets. (C++ `translateSoundtoysAlterBoy`)
pub fn translate_soundtoys_alter_boy(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::LynxTune {
        return 0;
    }
    let h = soundtoys_preset_hash(state);
    for st in ST136_ALTER_BOY_STATES {
        if st.hash == h {
            return apply_alter_boy(&st.v, slot);
        }
    }
    if soundtoys_widget(state) == "Little AlterBoy" {
        let fp = soundtoys_fingerprint(state);
        if fp != 0 {
            for st in ALTER_BOY_FACTORY {
                if st.fingerprint == fp {
                    return apply_alter_boy(&st.v, slot);
                }
            }
        }
    }
    0
}

/// EchoBoy's round-136 known states, then the factory presets. (C++ `translateSoundtoysEchoBoy`)
pub fn translate_soundtoys_echo_boy(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::Echoform {
        return 0;
    }
    let h = soundtoys_preset_hash(state);
    for st in ST136_ECHO_BOY_STATES {
        if st.hash != h {
            continue;
        }
        let params = &mut slot.params;
        params[p::ECHO_TAPE_VOICING] = st.voicing.clamp(0, 3) as f32 / 3.0;
        params[p::ECHO_SYNC_L] = 0.625; // a note at the project tempo
        params[p::ECHO_SYNC_R] = 0.625;
        params[p::ECHO_NOTE_L] = st.note;
        params[p::ECHO_NOTE_R] = st.note;
        params[p::ECHO_FEEDBACK] = st.loop_gain / 2.0; // feedbackGain = 2 v
        params[p::ECHO_MIX] = st.mix;
        params[p::ECHO_OUTPUT] = 0.5;
        slot.mix = 1.0;
        return 6;
    }
    translate_soundtoys_factory(state, slot) // EchoBoy's and EchoBoy Jr's factory presets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(widget: &str, payload: &str) -> Vec<u8> {
        format!("WIDGET = {widget};\rVERSION = 4;\rSAVED_BY_VERSION = 5.5.5;\rBUILDNUM = 19885;\rPRESET ={payload};\r").into_bytes()
    }

    fn payload(n: usize, mut seed: u32) -> String {
        let mut out = String::with_capacity(n);
        for _ in 0..n {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            out.push((0x30 + ((seed >> 20) & 63)) as u8 as char);
        }
        out
    }

    fn kind_for(name: &str) -> EffectKind {
        match name {
            "EchoBoy" | "EchoBoy Jr" | "PrimalTap" | "Little PrimalTap" => EffectKind::Echoform,
            "Decapitator" => EffectKind::Ember,
            "Little AlterBoy" => EffectKind::LynxTune,
            _ => EffectKind::AutoPan,
        }
    }

    fn translate(name: &str, st: &[u8], slot: &mut EffectSlot) -> i32 {
        match name {
            "EchoBoy" | "EchoBoy Jr" | "PrimalTap" | "Little PrimalTap" => translate_soundtoys_echo_boy(st, slot),
            "Decapitator" => translate_soundtoys_decapitator(st, slot),
            "Little AlterBoy" => translate_soundtoys_alter_boy(st, slot),
            _ => translate_soundtoys_pan_man(st, slot),
        }
    }

    // tests/Parity135sTests.inc: soundtoys_known_states_round135s (the count)
    #[test]
    fn soundtoys_known_states_round135s() {
        assert_eq!(known_soundtoys_states(), 17);
    }

    // tests/Stoys190kvTests.inc: stoys190kv_factory_tables_cover_the_installed_presets
    #[test]
    fn stoys190kv_factory_tables_cover_the_installed_presets() {
        let least: &[(&str, usize)] = &[
            ("EchoBoy", 300),
            ("EchoBoy Jr", 50),
            ("PrimalTap", 50),
            ("Little PrimalTap", 25),
            ("Decapitator", 40),
            ("Little AlterBoy", 10),
        ];
        for &(widget, n) in least {
            let f = soundtoys_factory_fingerprints(widget);
            assert!(f.len() >= n, "{widget}: {}", f.len());
            if widget != "Little AlterBoy" {
                for i in 1..f.len() {
                    assert!(f[i - 1] < f[i], "{widget} not sorted at {i}");
                }
            }
        }
        assert!(soundtoys_factory_fingerprints("PanMan").is_empty()); // its patterns are not in the parameter list
    }

    // tests/Stoys190kvTests.inc: stoys190kv_a_factory_preset_plays_its_own_settings
    #[test]
    fn stoys190kv_a_factory_preset_plays_its_own_settings() {
        for widget in ["EchoBoy", "EchoBoy Jr", "PrimalTap", "Little PrimalTap"] {
            let mut checked = 0;
            for fp in soundtoys_factory_fingerprints(widget) {
                let mut slot = registry::make_effect_slot(EffectKind::Echoform);
                let n = apply_soundtoys_factory_preset(widget, fp, &mut slot);
                assert!(n >= 8 && slot.mix == 1.0, "{widget} {fp:#x} n={n}");
                assert_eq!(slot.params[108], 1.0); // a new instance's voicings (the value maps' lab)
                for i in 0..108 {
                    assert!((0.0..=1.0).contains(&slot.params[i]), "{widget} param {i}");
                }
                checked += 1;
                if checked == 40 {
                    break;
                }
            }
            assert!(checked > 0);
        }
        for fp in soundtoys_factory_fingerprints("Decapitator") {
            let mut slot = registry::make_effect_slot(EffectKind::Ember);
            assert_eq!(apply_soundtoys_factory_preset("Decapitator", fp, &mut slot), 12);
            assert_eq!(slot.params[p::EMBER_VOICING], 1.0);
            assert_eq!(slot.mix, 1.0);
            let mut echo = registry::make_effect_slot(EffectKind::Echoform);
            let before = echo.params;
            assert_eq!(apply_soundtoys_factory_preset("Decapitator", fp, &mut echo), 0);
            assert_eq!(echo.params, before);
            assert_eq!(apply_soundtoys_factory_preset("EchoBoy", fp, &mut slot), 0);
        }
        for fp in soundtoys_factory_fingerprints("Little AlterBoy") {
            let mut slot = registry::make_effect_slot(EffectKind::LynxTune);
            assert_eq!(apply_soundtoys_factory_preset("Little AlterBoy", fp, &mut slot), 8);
            assert_eq!(slot.mix, 1.0);
        }
        let mut slot = registry::make_effect_slot(EffectKind::Echoform);
        assert_eq!(apply_soundtoys_factory_preset("EchoBoy", 0x1234567890abcdef, &mut slot), 0);
    }

    // tests/Stoys190kvTests.inc: stoys190kv_any_other_state_keeps_the_previous_translation_bit_for_bit
    #[test]
    fn stoys190kv_any_other_state_keeps_the_previous_translation_bit_for_bit() {
        for name in ["EchoBoy", "EchoBoy Jr", "PrimalTap", "Little PrimalTap", "Decapitator", "Little AlterBoy", "PanMan"] {
            for seed in 1..=4u32 {
                let st = state(name, &payload(600 + 100 * seed as usize, seed));
                let mut slot = registry::make_effect_slot(kind_for(name));
                let before = slot.params;
                let n = translate(name, &st, &mut slot);
                assert_eq!(n, 0, "{name} seed {seed}");
                assert_eq!(slot.params, before, "{name} seed {seed}");
            }
        }
    }
}
