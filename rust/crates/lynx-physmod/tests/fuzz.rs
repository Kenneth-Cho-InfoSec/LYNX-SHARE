//! Fuzz-style damage tests: random truncations, byte flips and bad counts of
//! the LPM table and the LYNX Model `.fst` payload must be refused (or, for a
//! flip that only changes a value, still parse to a consistent object) and must
//! never panic.

use lynx_physmod::{fl_preset, lynx_model as lm, tables};

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
}

#[test]
fn lpm_parser_survives_damage() {
    let good = &tables::marimba::LPM_MARIMBA;
    assert!(lm::parse_table(good, None).is_some());
    // every built-in table: parses whole, every proper truncation refused with a reason,
    // and header counts that point past the end (or to zero) refused
    for (ti, good) in tables::BUILT_IN.iter().enumerate() {
        assert!(lm::parse_table(good, None).is_some(), "table {ti} parses");
        for cut in 0..good.len() {
            let mut err = String::new();
            assert!(lm::parse_table(&good[..cut], Some(&mut err)).is_none(), "table {ti} truncated at {cut}");
            assert!(!err.is_empty());
        }
        for (at, value) in [(8usize, 0xFFFFu16), (10, 0xFFFF), (8, 0), (10, 0)] {
            let mut d = good.to_vec();
            d[at..at + 2].copy_from_slice(&value.to_le_bytes());
            assert!(lm::parse_table(&d, None).is_none(), "table {ti} count at {at} = {value}");
        }
        // bad magic / version and trailing garbage: refused or consistent, never a panic
        let mut d = good.to_vec();
        d[..4].copy_from_slice(b"LPM2");
        assert!(lm::parse_table(&d, None).is_none());
        let mut d = good.to_vec();
        d.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        assert!(lm::parse_table(&d, None).is_none(), "table {ti} trailing garbage");
    }
    // random byte flips (marimba and kalimba: free-free beam and tine, different onset
    // flavours): never panic; a table that still parses is consistent
    let mut rng = Rng(0x1234_5678);
    for good in [tables::BUILT_IN[0], tables::BUILT_IN[5]] {
    for _ in 0..500 {
        let mut d = good.to_vec();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(d.len());
            d[at] ^= 1 << rng.below(8);
        }
        if let Some(t) = lm::parse_table(&d, None) {
            assert_eq!(t.bytes, d.len());
            assert!(!t.anchors.is_empty());
            for a in &t.anchors {
                assert!(a.first as usize + a.count as usize <= t.modes.len());
                assert!(a.contact > 0.0);
            }
            for m in &t.modes {
                assert!(m.ratio > 0.0 && m.ratio.is_finite());
                assert!(m.t60 > 0.0);
            }
        }
    }
    }
    // pure noise with the magic in front
    for _ in 0..200 {
        let n = 40 + rng.below(200);
        let mut d = vec![0u8; n];
        for b in &mut d {
            *b = rng.next() as u8;
        }
        d[0..4].copy_from_slice(b"LPM1");
        let _ = lm::parse_table(&d, None);
    }
}

#[test]
fn fst_payload_survives_damage() {
    let params = lm::preset(lm::model::VIBRAPHONE);
    let good = fl_preset::encode_model_state(&params);
    assert_eq!(fl_preset::decode_model_state(&good).unwrap(), params);
    // every proper truncation is an error
    for cut in 0..good.len() {
        assert!(fl_preset::decode_model_state(&good[..cut]).is_none(), "truncated at {cut}");
    }
    // bad counts (zero, more than the state size, and a count that disagrees with the length)
    for count in [0u16, 12, 1000, 0xFFFF] {
        let mut d = good.clone();
        d[10..12].copy_from_slice(&count.to_le_bytes());
        assert!(fl_preset::decode_model_state(&d).is_none());
    }
    // random byte flips: never panic, and a payload that still decodes is bounded
    let mut rng = Rng(0x9e37_79b9);
    for _ in 0..500 {
        let mut d = good.clone();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(d.len());
            d[at] ^= 1 << rng.below(8);
        }
        if let Some(v) = fl_preset::decode_model_state(&d) {
            assert!(!v.is_empty() && v.len() <= lm::STATE_SIZE);
            assert_eq!(d.len(), 12 + 4 * v.len());
        }
    }
    // random bytes as a payload and as a whole .fst: no panic
    for _ in 0..300 {
        let n = rng.below(120);
        let mut d = vec![0u8; n];
        for b in &mut d {
            *b = rng.next() as u8;
        }
        let _ = fl_preset::decode_model_state(&d);
        let _ = fl_preset::channel_from_fst(&d);
    }
    // a whole .fst: truncations never panic (the formats parser tolerates a cut
    // trailing chunk, so a cut may still parse -- but then the channel it yields
    // must carry a full-size parameter state), and byte flips likewise
    let fst = fl_preset::fst_bytes(&params, "Fuzz");
    assert!(fl_preset::channel_from_fst(&fst).is_some());
    // sampled cuts (the written .fst is tens of KB: every cut would be 58k parses)
    let cuts = (0..fst.len())
        .step_by(193)
        .chain(0..64)
        .chain(fst.len() - 64..fst.len());
    for cut in cuts {
        if let Some(ch) = fl_preset::channel_from_fst(&fst[..cut]) {
            assert_eq!(ch.model_params.len(), lm::STATE_SIZE, "fst truncated at {cut}");
        }
    }
    for _ in 0..300 {
        let mut d = fst.clone();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(d.len());
            d[at] ^= 1 << rng.below(8);
        }
        if let Some(ch) = fl_preset::channel_from_fst(&d) {
            assert_eq!(ch.model_params.len(), lm::STATE_SIZE);
        }
    }
    // the plugin-state paths (direct, Fruity Wrapper record, SSLF prefix):
    // every truncation of each, bad SSLF sizes, and byte flips -- no panic;
    // anything that still decodes is bounded by the state size
    let mut sslf = b"SSLF".to_vec();
    sslf.extend_from_slice(&(good.len() as u32).to_le_bytes());
    sslf.extend_from_slice(&good);
    let wrapped = wrapper_blob(&good);
    for state in [good.as_slice(), sslf.as_slice(), wrapped.as_slice()] {
        assert!(fl_preset::model_params_from_plugin_state(state).is_some());
        for cut in 0..state.len() {
            let _ = fl_preset::model_params_from_plugin_state(&state[..cut]);
        }
        for _ in 0..80 {
            let mut d = state.to_vec();
            for _ in 0..1 + rng.below(3) {
                let at = rng.below(d.len());
                d[at] ^= 1 << rng.below(8);
            }
            if let Some(v) = fl_preset::model_params_from_plugin_state(&d) {
                assert!(!v.is_empty() && v.len() <= lm::STATE_SIZE);
            }
        }
    }
    // SSLF sizes that disagree with the actual blob are refused
    for size in [0u32, 1, good.len() as u32 - 1, good.len() as u32 + 1, u32::MAX] {
        let mut d = sslf.clone();
        d[4..8].copy_from_slice(&size.to_le_bytes());
        assert!(fl_preset::model_params_from_plugin_state(&d).is_none(), "SSLF size {size}");
    }
}

fn wrapper_blob(state: &[u8]) -> Vec<u8> {
    fn record(b: &mut Vec<u8>, id: u32, data: &[u8]) {
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&(data.len() as u64).to_le_bytes());
        b.extend_from_slice(data);
    }
    let mut b = Vec::new();
    b.extend_from_slice(&9u32.to_le_bytes()); // wrapper version (text is UTF-8 from 9)
    record(&mut b, 0x32, &0u32.to_le_bytes()); // plugin type: VST2
    record(&mut b, 0x36, b"LYNX Model");
    record(&mut b, 0x37, b"lynx_model.dll");
    record(&mut b, 0x35, state); // the plugin's saved state
    b
}
