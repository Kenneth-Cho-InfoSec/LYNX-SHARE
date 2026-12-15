//! NCW (Kontakt compressed wave) header check — the slice `SamplerImport::probeFormat` needs. The full
//! NCW decoder lives in `lynx-formats-d`/`lynx-engine-host`; this crate only probes the header.

/// The header length `isNcw` requires in `core/Ncw.cpp` (`kHeader`).
pub const HEADER: usize = 120;

pub fn is_ncw(d: &[u8]) -> bool {
    const SIG: [u8; 8] = [0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00];
    d.len() >= HEADER && d[0..4] == SIG[0..4] && (d[4] == 0x31 || d[4] == 0x30) && d[5..8] == SIG[5..8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Vec<u8> {
        let mut h = vec![0u8; HEADER];
        h[..8].copy_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
        h
    }

    #[test]
    fn accepts_full_header() {
        assert!(is_ncw(&header()));
    }

    #[test]
    fn accepts_old_signature_byte() {
        // `d[4] == 0x30` is the other signature the C++ accepts.
        let mut h = header();
        h[4] = 0x30;
        assert!(is_ncw(&h));
    }

    #[test]
    fn rejects_short_header() {
        // The C++ requires `kHeader` (120) bytes, not only the 20 the fields need.
        let h = header();
        assert!(!is_ncw(&h[..HEADER - 1]));
        assert!(!is_ncw(&h[..20]));
    }

    #[test]
    fn rejects_wrong_signature() {
        for at in [0usize, 1, 2, 3, 5, 6, 7] {
            let mut h = header();
            h[at] ^= 0xFF;
            assert!(!is_ncw(&h), "byte {at}");
        }
        let mut h = header();
        h[4] = 0x32;
        assert!(!is_ncw(&h));
    }
}
