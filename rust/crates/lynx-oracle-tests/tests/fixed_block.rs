//! Translation of `tests/FixedBlockTests118.inc`, against the public `FixedBlock` API.
//! Skipped: `underrun_count_prefers_the_driver` (RtStats is not ported).

use lynx_dsp::fixed_block::FixedBlock;

#[test]
fn fixed_block_calls_the_plugin_with_whole_blocks_only() {
    let mut fixed = FixedBlock::new(64, 2);
    let mut sizes = Vec::new();
    let mut l = vec![0.0f32; 1000];
    let mut r = vec![0.0f32; 1000];
    for i in 0..1000 {
        l[i] = (i + 1) as f32;
        r[i] = -(i as f32 + 1.0);
    }
    // the host's chunks: variable, some of one sample (LYNX splits at every event)
    let chunks = [1usize, 7, 64, 3, 200, 1, 1, 90, 633];
    let mut at = 0;
    for n in chunks {
        let mut io: [&mut [f32]; 2] = [&mut l[at..], &mut r[at..]];
        fixed.run(&mut io, n, true, |ch, _done| {
            sizes.push(ch[0].len());
            for c in ch.iter_mut() {
                for v in c.iter_mut() {
                    *v *= 2.0; // a "plugin": +6 dB
                }
            }
        });
        at += n;
    }
    assert_eq!(at, 1000);
    assert_eq!(sizes.len(), 1000 / 64);
    assert!(sizes.iter().all(|&s| s == 64));
    assert_eq!(fixed.latency(), 64);

    // output = processed input delayed by exactly one block; silence before it
    for i in 0..1000 {
        let want = if i < 64 { 0.0 } else { 2.0 * (i - 64 + 1) as f32 };
        assert_eq!(l[i], want, "left {i}");
        assert_eq!(r[i], -want, "right {i}");
    }
    assert_eq!(fixed.position(), 1000 % 64);
}

#[test]
fn fixed_block_instrument_mode_and_positions() {
    let mut fixed = FixedBlock::new(32, 2);
    let mut l = vec![5.0f32; 100];
    let mut r = vec![5.0f32; 100];
    let mut calls = 0;
    let mut positions = Vec::new();
    for at in (0..100).step_by(10) {
        positions.push(fixed.position()); // where a MIDI event arriving now lands in the block
        let mut io: [&mut [f32]; 2] = [&mut l[at..], &mut r[at..]];
        fixed.run(&mut io, 10, false, |ch, _done| {
            calls += 1;
            let silent = ch.iter().all(|c| c.iter().all(|&v| v == 0.0)); // no input for instruments
            assert!(silent);
            ch[0][0] = 1.0; // an "instrument": one click at the start of each block
        });
    }
    assert_eq!(calls, 3);
    assert_eq!(positions, vec![0, 10, 20, 30 % 32, 40 % 32, 50 % 32, 60 % 32, 70 % 32, 80 % 32, 90 % 32]);
    // clicks come out one block later: samples 32, 64, 96
    assert_eq!((l[0], l[31], l[32], l[33], l[64], l[96]), (0.0, 0.0, 1.0, 0.0, 1.0, 1.0));
    assert_eq!(r[32], 0.0);

    fixed.clear();
    assert_eq!(fixed.position(), 0);
}
