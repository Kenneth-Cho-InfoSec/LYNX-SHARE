//! Auto-warp (round 175a, warp markers M2): the warp markers that lock a sample to the song's beat.
//! Port of the name-reading helper of `core/AutoWarp.{h,cpp}`; `analyse` needs the sampler's
//! `SampleData` (another crate).

// A tempo written in a file name ("Break Scatty 174 bpm", "loop_128BPM", "90bpm groove"): 40…300,
// else 0.
pub fn bpm_in_name(name: &str) -> f64 {
    let s: Vec<u8> = name.bytes().map(|c| c.to_ascii_lowercase()).collect();
    let mut search = 0usize;
    while let Some(rel) = s[search..].windows(3).position(|w| w == b"bpm") {
        let at = search + rel;
        // the number right before "bpm" (a space, '_' or '-' allowed between)
        let mut end = at;
        while end > 0 && matches!(s[end - 1], b' ' | b'_' | b'-') {
            end -= 1;
        }
        let mut begin = end;
        while begin > 0 && (s[begin - 1].is_ascii_digit() || s[begin - 1] == b'.') {
            begin -= 1;
        }
        if begin != end {
            let bpm: f64 = std::str::from_utf8(&s[begin..end]).unwrap_or("").parse().unwrap_or(0.0);
            if (40.0..=300.0).contains(&bpm) {
                return bpm;
            }
        }
        search = at + 3;
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    // als175a_auto_warp_tempo_in_names
    #[test]
    fn tempo_in_names() {
        assert_eq!(bpm_in_name("Clapping Flamenco 120 bpm.aif"), 120.0);
        assert_eq!(bpm_in_name("loop_128BPM.wav"), 128.0);
        assert_eq!(bpm_in_name("Break-87.5-bpm"), 87.5);
        assert_eq!(bpm_in_name("90bpm groove"), 90.0);
        assert_eq!(bpm_in_name("Vocal Demo Lead Takes.aif"), 0.0);
        assert_eq!(bpm_in_name("bpm only"), 0.0);
        assert_eq!(bpm_in_name("take 2 bpm"), 0.0); // out of range
    }
}
