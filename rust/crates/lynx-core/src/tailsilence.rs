//! Round qafix190kq (QA-6): when an export's tail ("Leave remainder") counts as silent. A block is
//! quiet when its peak stays under `silence`, or when every channel holds one value within
//! `silence` over it: a DC offset is no sound. Port of `core/TailSilence.h`.

pub fn quiet_block(channels: &[&[f32]], n: usize, silence: f32) -> bool {
    if n == 0 || channels.is_empty() {
        return true;
    }
    let mut peak = 0.0f32;
    let mut flat = true;
    for x in channels {
        let x = &x[..n];
        let mut lo = x[0];
        let mut hi = x[0];
        for &v in &x[1..] {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        peak = peak.max((-lo).max(hi));
        flat = flat && hi - lo < silence;
    }
    peak < silence || flat
}

#[cfg(test)]
mod tests {
    use super::*;

    // qafix190kq_tail_counts_dc_as_silence
    #[test]
    fn tail_counts_dc_as_silence() {
        const SILENCE: f32 = 3.0e-5;
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        // Never Out's tail: -0.000225 / -0.000170 held (-73 dBFS of DC)
        l.fill(-0.000225);
        r.fill(-0.000170);
        assert!(quiet_block(&[&l, &r], 512, SILENCE));
        // digital silence, and noise under the level
        l.fill(0.0);
        r.fill(0.0);
        assert!(quiet_block(&[&l, &r], 512, SILENCE));
        // a quiet tone (a reverb tail at -70 dBFS) is sound
        for i in 0..512 {
            l[i] = 3.0e-4 * (0.05 * i as f32).sin();
            r[i] = l[i];
        }
        assert!(!quiet_block(&[&l, &r], 512, SILENCE));
        // the same tone riding on DC is sound too
        for v in &mut l {
            *v += 0.01;
        }
        assert!(!quiet_block(&[&l, &r], 512, SILENCE));
        // DC on one side, a tone on the other: sound
        l.fill(0.01);
        assert!(!quiet_block(&[&l, &r], 512, SILENCE));
        assert!(quiet_block(&[&l, &r], 0, SILENCE));
    }
}
