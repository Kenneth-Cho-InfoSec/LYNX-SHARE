//! The small engine-state helpers `DrumControls` / `DrumBanks` need. The engines themselves live in
//! `lynx-dsp-f`; these are the state layouts this crate reads and writes, kept here so the UI crate does not
//! depend on the whole DSP crate.

pub const DRUM_SYNTH_PATCHES: usize = 120;
pub const DRUM_SYNTH_PATCH_PARAMS: usize = 38;
pub const DRUM_SYNTH_PARAM_COUNT: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS + 2;
pub const DRUM_SYNTH_EDITOR_KEY_INDEX: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS;

fn i32_at(d: &[u8], o: usize) -> i32 {
    if o + 4 > d.len() {
        return 0;
    }
    i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn f32_at(d: &[u8], o: usize) -> f32 {
    if o + 4 > d.len() {
        return f32::NAN;
    }
    f32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

// ---- Fruit Kick ----

pub fn fruit_kick_state_usable(state: &[u8]) -> bool {
    let v = i32_at(state, 0);
    (v == 0 || v == 1) && state.len() >= 4 + 6 * 4
}

pub fn fruit_kick_param(state: &[u8], index: i32) -> i32 {
    if fruit_kick_state_usable(state) && (0..6).contains(&index) {
        i32_at(state, 4 + 4 * index as usize)
    } else {
        0
    }
}

pub fn fruit_kick_set_param(state: &mut [u8], index: i32, value: i32) -> bool {
    if !fruit_kick_state_usable(state) || !(0..6).contains(&index) {
        return false;
    }
    let at = 4 + 4 * index as usize;
    state[at..at + 4].copy_from_slice(&value.to_le_bytes());
    true
}

// ---- Drumaxx ----

const DRUMAXX_PARAMS: i64 = 720;

fn drumaxx_has_name(state: &[u8]) -> bool {
    state.len() >= 12 && &state[..4] == b"SSLF" && (u32::from_le_bytes(state[4..8].try_into().unwrap()) as i64) - 4 > 0x100
}

pub fn drumaxx_state_usable(state: &[u8]) -> bool {
    state.len() >= 12 && &state[..4] == b"SSLF" && u32::from_le_bytes(state[4..8].try_into().unwrap()) > 0 && 8 + u32::from_le_bytes(state[4..8].try_into().unwrap()) as usize <= state.len()
}

fn drumaxx_offset(state: &[u8], index: i64) -> i64 {
    if index < 0 || index >= DRUMAXX_PARAMS || !drumaxx_state_usable(state) || !drumaxx_has_name(state) {
        return -1;
    }
    8 + 4 + 0x100 + 4 * index
}

pub fn drumaxx_param(state: &[u8], index: i64) -> f32 {
    let o = drumaxx_offset(state, index);
    if o < 0 { f32::NAN } else { f32_at(state, o as usize) }
}

pub fn drumaxx_set_param(state: &mut [u8], index: i64, value: f32) {
    let o = drumaxx_offset(state, index);
    if o >= 0 {
        state[o as usize..o as usize + 4].copy_from_slice(&value.to_le_bytes());
    }
}

// ---- BassDrum ----

pub fn bass_drum_state_usable(state: &[u8]) -> bool {
    state.len() >= 0x50C + 23 * 4 && &state[..4] == b"SSLF"
}

pub fn bass_drum_param_offset(state: &[u8], index: i64) -> i64 {
    if bass_drum_state_usable(state) && (0..23).contains(&index) { 0x50C + 4 * index } else { -1 }
}

// ---- DrumSynth Live ----

/// Key → patch slot: keys 48…71 → slots 0…23, keys < 48 → key + 24, keys 72…119 → same; −1 = no patch.
pub fn drum_synth_key_to_slot(key: i32) -> i32 {
    let s = if (48..=71).contains(&key) {
        key - 48
    } else if key < 48 {
        key + 24
    } else {
        key
    };
    if (0..DRUM_SYNTH_PATCHES as i32).contains(&s) { s } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drum_synth_keys() {
        assert_eq!(drum_synth_key_to_slot(48), 0);
        assert_eq!(drum_synth_key_to_slot(60), 12);
        assert_eq!(drum_synth_key_to_slot(71), 23);
        assert_eq!(drum_synth_key_to_slot(36), 60);
        assert_eq!(drum_synth_key_to_slot(72), 72);
        assert_eq!(drum_synth_key_to_slot(119), 119);
        assert_eq!(drum_synth_key_to_slot(120), -1);
    }

    #[test]
    fn fruit_kick_state() {
        let mut s = vec![0u8; 28];
        assert!(fruit_kick_state_usable(&s));
        assert!(fruit_kick_set_param(&mut s, 2, 77));
        assert_eq!(fruit_kick_param(&s, 2), 77);
        assert!(!fruit_kick_set_param(&mut s, 6, 1));
        s[0] = 2;
        assert!(!fruit_kick_state_usable(&s));
    }

    #[test]
    fn drumaxx_state() {
        let mut s = b"SSLF".to_vec();
        let size = 4 + 0x100 + 4 * DRUMAXX_PARAMS as usize;
        s.extend_from_slice(&(size as u32).to_le_bytes());
        s.extend_from_slice(&[0u8; 4 + 0x100 + 4 * DRUMAXX_PARAMS as usize]);
        assert!(drumaxx_state_usable(&s));
        drumaxx_set_param(&mut s, 4, 36.0);
        assert_eq!(drumaxx_param(&s, 4), 36.0);
        assert!(drumaxx_param(&s, 720).is_nan());
    }
}
