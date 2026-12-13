//! NCW (Kontakt compressed wave) header check — the slice `SamplerImport::probeFormat` needs. The full
//! NCW decoder lives in `lynx-formats-d`/`lynx-engine-host`; this crate only probes the header.

pub fn is_ncw(d: &[u8]) -> bool {
    const SIG: [u8; 8] = [0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00];
    d.len() >= 20 && d[0..4] == SIG[0..4] && (d[4] == 0x31 || d[4] == 0x30) && d[5..8] == SIG[5..8]
}
