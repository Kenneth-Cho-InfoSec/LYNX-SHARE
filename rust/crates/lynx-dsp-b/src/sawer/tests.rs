//! Sawer tests: state/parameter helpers plus golden vectors captured from the C++ engine.

use super::*;

#[test]
fn default_state_is_usable_and_has_constructor_values() {
    let s = default_state();
    assert!(state_usable(&s));
    assert_eq!(param(&s, 0), Some(0.5));
    assert_eq!(param(&s, 3), Some(1.0));
    assert_eq!(param(&s, 0x4b), Some(8.0)); // polyphony
    assert_eq!(param(&s, 0x4c), Some(2.0));
    assert_eq!(param(&s, 5), Some(0.0));
    assert_eq!(param(&s, -1), None);
    assert_eq!(param(&s, 96), None);
    assert_eq!(param_offset(&s, 0), 12);
    assert_eq!(param_offset(&s, 95), 12 + 4 * 95);
    let mut bad = s.clone();
    bad[8] = b'X';
    assert!(!state_usable(&bad));
}

#[test]
fn params_table_matches_panel() {
    let t = sawer_params();
    assert_eq!(t.len(), 94);
    assert_eq!(find_engine_param(t, 75).unwrap().name, "Polyphony");
    assert_eq!(find_engine_param(t, 84).unwrap().name, "Mod 1 destination");
    assert_eq!(find_engine_param(t, 84).unwrap().low, -1.0);
    assert!(find_engine_param(t, 73).is_none());
    assert!(t.windows(2).all(|w| w[0].index < w[1].index));
    assert_eq!(find_engine_param(t, 75).unwrap().raw(1.0), 5.0);
}

#[test]
fn read_table_round_trip_and_rejects_short() {
    let dir = std::env::temp_dir().join("lynx-sawer-test-table.bin");
    let mut bytes = Vec::new();
    for i in 0..TABLE_SIZE {
        bytes.extend_from_slice(&((i as f32) * 0.001).to_le_bytes());
    }
    std::fs::write(&dir, &bytes).unwrap();
    let t = read_table(dir.to_str().unwrap());
    assert_eq!(t.len(), TABLE_SIZE);
    assert_eq!(t[100], 100.0f32 * 0.001);
    std::fs::write(&dir, [0u8; 100]).unwrap();
    assert!(read_table(dir.to_str().unwrap()).is_empty());
    let _ = std::fs::remove_file(&dir);
}
