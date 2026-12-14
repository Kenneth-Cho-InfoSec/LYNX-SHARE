//! Port of the pure-logic half of `src/core/HardwareOutput.h`: the output menu choices, their
//! names, the routing maths (`addToOutput`) and issue #289's `hardwareExportLayout` (the file of
//! Export > Channels > "Hardware outputs"). The per-device buses drained by the realtime callback
//! (the `HardwareOutput` struct) are ported in `lynx-dsp` (`effects::HardwareOutput`); the
//! renderer that feeds them is engine-side.

use lynx_core::song::project::{OutputMode, OUTPUT_DEFAULT, OUTPUT_NONE};
use lynx_core::song::song::Song;

/// One choice of the output menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputTarget {
    pub channel: i32, // first device output channel (0-based)
    pub mode: OutputMode,
    pub name: String, // "Out 1 - Out 2", "Out 3"
}

/// The choices for a device whose output channels are called `channel_names`: the stereo pairs
/// (1-2, 3-4, ...) first, then every channel alone (mono, sum), like `inputSources()` lists inputs.
pub fn output_targets(channel_names: &[&str]) -> Vec<OutputTarget> {
    let count = channel_names.len() as i32;
    let mut out = Vec::new();
    let mut c = 0;
    while c + 1 < count {
        out.push(OutputTarget {
            channel: c,
            mode: OutputMode::Stereo,
            name: format!("{} - {}", channel_names[c as usize], channel_names[(c + 1) as usize]),
        });
        c += 2;
    }
    for (c, name) in channel_names.iter().enumerate() {
        out.push(OutputTarget { channel: c as i32, mode: OutputMode::MonoSum, name: (*name).to_string() });
    }
    out
}

/// Device channels a target uses: { first, count } (count 0 = none).
pub fn output_channels_of(channel: i32, mode: OutputMode) -> (i32, i32) {
    if channel < 0 {
        return (0, 0);
    }
    (channel, if mode == OutputMode::Stereo { 2 } else { 1 })
}

/// Whether the device (with `device_channels` output channels) has every channel of the target.
pub fn output_available(channel: i32, mode: OutputMode, device_channels: i32) -> bool {
    let (first, count) = output_channels_of(channel, mode);
    count > 0 && first + count <= device_channels
}

/// The target's name, in English ("(none)", "Out 3 (mono, L)", "Out 7 - Out 8 (missing)"). Channels
/// the device doesn't have are numbered from 1 and marked missing. `is_master`: `OUTPUT_DEFAULT`
/// is then the first pair.
pub fn output_target_name(channel: i32, mode: OutputMode, channel_names: &[&str], is_master: bool) -> String {
    let (mut channel, mut mode) = (channel, mode);
    if channel == OUTPUT_DEFAULT && is_master {
        channel = 0;
        mode = OutputMode::Stereo;
    }
    if channel < 0 {
        return "(none)".to_string();
    }
    let name_of = |c: i32| -> String {
        if c >= 0 && (c as usize) < channel_names.len() {
            channel_names[c as usize].to_string()
        } else {
            format!("Out {}", c + 1)
        }
    };
    let mut name = if mode == OutputMode::Stereo {
        format!("{} - {}", name_of(channel), name_of(channel + 1))
    } else {
        name_of(channel)
    };
    match mode {
        OutputMode::MonoSum => name += " (mono)",
        OutputMode::MonoLeft => name += " (mono, L)",
        OutputMode::MonoRight => name += " (mono, R)",
        OutputMode::Stereo => {}
    }
    if !output_available(channel, mode, channel_names.len() as i32) {
        name += " (missing)";
    }
    name
}

/// Adds a stereo signal into its target: `a` = the target's first channel, `b` = the second
/// (stereo only; `None` for mono). Mono sum = (L+R)/2, so a centred source keeps its level on the
/// single output. The C++ takes raw pointers and returns early on null; here a slice shorter than
/// `n` (including an empty one standing in for null) does the same.
pub fn add_to_output(left: &[f32], right: &[f32], mode: OutputMode, a: &mut [f32], b: Option<&mut [f32]>, n: usize) {
    if a.len() < n || left.len() < n || right.len() < n {
        return;
    }
    match mode {
        OutputMode::Stereo => {
            for i in 0..n {
                a[i] += left[i];
            }
            if let Some(b) = b {
                if b.len() >= n {
                    for i in 0..n {
                        b[i] += right[i];
                    }
                }
            }
        }
        OutputMode::MonoSum => {
            for i in 0..n {
                a[i] += 0.5 * (left[i] + right[i]);
            }
        }
        OutputMode::MonoLeft => {
            for i in 0..n {
                a[i] += left[i];
            }
        }
        OutputMode::MonoRight => {
            for i in 0..n {
                a[i] += right[i];
            }
        }
    }
}

/// Issue #289 (round 190sw): the file of Export > Channels > "Hardware outputs": channel k is
/// device output k + 1 as the song's targets fill it. The Master goes to its own target (the first
/// pair by default; none: it is left out), every insert with a target to its channels; the file
/// has at least two channels and ends at the highest one used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareExportLayout {
    pub channels: i32,
    pub master_first: i32, // -1: the Master is not in the file
    pub master_mode: OutputMode,
}

impl Default for HardwareExportLayout {
    fn default() -> Self {
        Self { channels: 2, master_first: 0, master_mode: OutputMode::Stereo }
    }
}

pub fn hardware_export_layout(song: &Song, max_channels: i32) -> HardwareExportLayout {
    let mut l = HardwareExportLayout::default();
    let mut top = |channel: i32, mode: OutputMode, l: &mut HardwareExportLayout| {
        let (first, count) = output_channels_of(channel, mode);
        if count > 0 {
            l.channels = l.channels.max(first + count);
        }
    };
    if !song.mixer.is_empty() {
        let m = &song.mixer[0];
        if m.output_channel == OUTPUT_NONE {
            l.master_first = -1;
        } else if m.output_channel >= 0 {
            l.master_first = m.output_channel;
            l.master_mode = m.output_mode;
        }
        if l.master_first >= 0 {
            top(l.master_first, l.master_mode, &mut l);
        }
    }
    for t in 1..song.mixer.size() {
        let m = &song.mixer[t];
        if m.output_channel >= 0 {
            top(m.output_channel, m.output_mode, &mut l);
        }
    }
    l.channels = l.channels.min(max_channels);
    if l.master_first >= 0 {
        let (first, count) = output_channels_of(l.master_first, l.master_mode);
        if first + count > l.channels {
            l.master_first = -1;
        }
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_options::{channel_count, estimated_bytes, stem_file_name, Channels, Options, ALL_FORMATS};
    use crate::test_support::Rng;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::mixer::MixerTrack;
    use lynx_core::song::song::Song;

    const MODES: [OutputMode; 4] = [OutputMode::Stereo, OutputMode::MonoSum, OutputMode::MonoLeft, OutputMode::MonoRight];

    // HwOut156Tests.inc `hwout_targets_pairs_then_monos`
    #[test]
    fn hwout_targets_pairs_then_monos() {
        let four = output_targets(&["Out 1", "Out 2", "Out 3", "Out 4"]);
        assert_eq!(four.len(), 6);
        assert_eq!((four[0].channel, four[0].mode, four[0].name.as_str()), (0, OutputMode::Stereo, "Out 1 - Out 2"));
        assert_eq!((four[1].channel, four[1].mode), (2, OutputMode::Stereo));
        assert_eq!((four[2].channel, four[2].mode, four[2].name.as_str()), (0, OutputMode::MonoSum, "Out 1"));
        assert_eq!(four[5].channel, 3);
        let odd = output_targets(&["L", "R", "Aux"]);
        assert_eq!(odd.len(), 4);
        assert_eq!(odd[3].name, "Aux");
        assert!(output_targets(&[]).is_empty());

        let names = ["Out 1", "Out 2", "Out 3", "Out 4"];
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::Stereo, &names, true), "Out 1 - Out 2");
        assert_eq!(output_target_name(OUTPUT_DEFAULT, OutputMode::Stereo, &names, false), "(none)");
        assert_eq!(output_target_name(2, OutputMode::MonoSum, &names, false), "Out 3 (mono)");
        assert_eq!(output_target_name(3, OutputMode::MonoRight, &names, false), "Out 4 (mono, R)");
        assert_eq!(output_target_name(3, OutputMode::Stereo, &names, false), "Out 4 - Out 5 (missing)");
        assert_eq!(output_target_name(6, OutputMode::MonoLeft, &names, false), "Out 7 (mono, L) (missing)");
        assert!(output_available(2, OutputMode::Stereo, 4) && !output_available(3, OutputMode::Stereo, 4));
        assert!(!output_available(-1, OutputMode::MonoSum, 4));

        // defaults: Master = first pair, inserts = none (through the Master only)
        let t = MixerTrack::default();
        assert_eq!(t.output_channel, OUTPUT_DEFAULT);
        assert_eq!(t.output_mode, OutputMode::Stereo);
    }

    // HwOut156Tests.inc `hwout_routing_math` (the RackRenderer half needs the engine)
    #[test]
    fn hwout_routing_math() {
        let l = [0.5f32, 1.0];
        let r = [-0.5f32, 0.25];
        let mut a = [0.0f32; 2];
        let mut b = [0.0f32; 2];
        add_to_output(&l, &r, OutputMode::Stereo, &mut a, Some(&mut b), 2);
        assert_eq!((a, b), ([0.5, 1.0], [-0.5, 0.25]));

        a = [0.0; 2];
        add_to_output(&l, &r, OutputMode::MonoSum, &mut a, None, 2);
        assert_eq!(a[0], 0.0);
        assert!((a[1] - 0.625).abs() < 1e-7);

        a = [0.0; 2];
        add_to_output(&l, &r, OutputMode::MonoLeft, &mut a, None, 2);
        assert_eq!(a, [0.5, 1.0]);
        add_to_output(&l, &r, OutputMode::MonoRight, &mut a, None, 2); // adds, never overwrites
        assert_eq!(a[0], 0.0);
        assert_eq!(a[1], 1.25);

        // a centred mono source keeps its level on a mono-sum output
        let mut m = [0.0f32; 1];
        add_to_output(&[0.3], &[0.3], OutputMode::MonoSum, &mut m, None, 1);
        assert!((m[0] - 0.3).abs() < 1e-7);

        // null in the C++ (empty slices here): nothing to add, no crash
        add_to_output(&[], &r, OutputMode::Stereo, &mut a, Some(&mut b), 2);
        add_to_output(&l, &r, OutputMode::Stereo, &mut [], None, 2);
        assert_eq!(a[1], 1.25);
    }

    // Batch292Tests190sw.inc `issue289_190sw_the_hardware_outputs_files_channels`
    #[test]
    fn issue289_hardware_outputs_files_channels() {
        let mut s = Song::make_default();
        s.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(6));
        // nothing targeted: the Master's pair
        let mut l = hardware_export_layout(&s, 64);
        assert_eq!((l.channels, l.master_first, l.master_mode), (2, 0, OutputMode::Stereo));
        // a 5.1 bed: inserts 1..6 on outputs 1..6, mono
        for t in 1..=6usize {
            s.mixer.edit()[t].output_channel = t as i32 - 1;
            s.mixer.edit()[t].output_mode = OutputMode::MonoSum;
        }
        l = hardware_export_layout(&s, 64);
        assert_eq!((l.channels, l.master_first), (6, 0));
        // the Master on 7-8: 8 channels; the Master off: left out
        s.mixer.edit()[0].output_channel = 6;
        l = hardware_export_layout(&s, 64);
        assert_eq!((l.channels, l.master_first), (8, 6));
        s.mixer.edit()[0].output_channel = OUTPUT_NONE;
        l = hardware_export_layout(&s, 64);
        assert_eq!((l.channels, l.master_first), (6, -1));
        // a stereo target on 9-10, capped at 8 channels: the file stops at 8
        s.mixer.edit()[3].output_channel = 8;
        s.mixer.edit()[3].output_mode = OutputMode::Stereo;
        assert_eq!(hardware_export_layout(&s, 64).channels, 10);
        assert_eq!(hardware_export_layout(&s, 8).channels, 8);
        assert_eq!(crate::export_options::channel_count(crate::export_options::Channels::HardwareOutputs), 2);
        // an empty mixer keeps the default layout
        let empty = Song::default();
        let l = hardware_export_layout(&empty, 64);
        assert_eq!((l.channels, l.master_first), (2, 0));
        // a Master whose pair is capped away drops out of the file
        let mut s2 = Song::make_default();
        s2.mixer.edit()[0].output_channel = 6;
        let l = hardware_export_layout(&s2, 4);
        assert_eq!((l.channels, l.master_first), (4, -1));
    }

    fn random_hw_song(r: &mut Rng) -> Song {
        let mut song = Song::default();
        if r.yes(10) {
            return song; // empty mixer
        }
        let inserts = r.below(9) as i32;
        song.mixer = CowVector::from_vec(Song::default_mixer(inserts));
        for t in 0..song.mixer.size() {
            // mostly -2/-1/0..13, sometimes a far-out channel
            let ch = if r.yes(5) { r.range(20, 80) } else { r.range(-2, 13) };
            song.mixer.edit()[t].output_channel = ch;
            song.mixer.edit()[t].output_mode = r.pick(&MODES);
        }
        song
    }

    // Independent oracle for the C++ law (HardwareOutput.h:128-156), computed straight from the song.
    fn layout_oracle(song: &Song, max_channels: i32) -> (i32, i32, OutputMode) {
        let mut channels = 2;
        let (mut master_first, mut master_mode) = (0, OutputMode::Stereo);
        if !song.mixer.is_empty() {
            let m = &song.mixer[0];
            if m.output_channel == OUTPUT_NONE {
                master_first = -1;
            } else if m.output_channel >= 0 {
                master_first = m.output_channel;
                master_mode = m.output_mode;
            }
            if master_first >= 0 {
                let (f, c) = output_channels_of(master_first, master_mode);
                channels = channels.max(f + c);
            }
        }
        for t in 1..song.mixer.size() {
            let m = &song.mixer[t];
            if m.output_channel >= 0 {
                let (f, c) = output_channels_of(m.output_channel, m.output_mode);
                channels = channels.max(f + c);
            }
        }
        channels = channels.min(max_channels);
        if master_first >= 0 {
            let (f, c) = output_channels_of(master_first, master_mode);
            if f + c > channels {
                master_first = -1;
            }
        }
        (channels, master_first, master_mode)
    }

    #[test]
    fn properties_hardware_export_layout_invariants() {
        for seed in [1u64, 7, 0x5EED, 99] {
            let mut r = Rng::new(seed);
            for _ in 0..60 {
                let song = random_hw_song(&mut r);
                let maxc = r.range(1, 80);
                let l = hardware_export_layout(&song, maxc);
                assert_eq!((l.channels, l.master_first, l.master_mode), layout_oracle(&song, maxc), "seed {seed}");
                assert!(l.channels <= maxc);
                assert!(l.channels >= 1);
                if l.master_first >= 0 {
                    let (f, c) = output_channels_of(l.master_first, l.master_mode);
                    assert!(f + c <= l.channels, "seed {seed}: master end {} > channels {}", f + c, l.channels);
                }
                // a larger cap never shrinks the file nor drops an included Master
                let big = maxc + r.range(0, 40);
                let l2 = hardware_export_layout(&song, big);
                assert!(l2.channels >= l.channels, "seed {seed}");
                if l.master_first >= 0 {
                    assert_eq!((l2.master_first, l2.master_mode), (l.master_first, l.master_mode), "seed {seed}");
                }
                // insert order does not matter
                if song.mixer.size() > 2 {
                    let mut shuffled = song.clone();
                    let n = shuffled.mixer.size();
                    for _ in 0..8 {
                        let a = r.range(1, n as i32 - 1) as usize;
                        let b = r.range(1, n as i32 - 1) as usize;
                        shuffled.mixer.edit().swap(a, b);
                    }
                    assert_eq!(hardware_export_layout(&shuffled, maxc), l, "seed {seed}");
                }
                // with no insert targeted, only the Master's own footprint remains
                if !song.mixer.is_empty() {
                    let mut bare = song.clone();
                    for t in 1..bare.mixer.size() {
                        bare.mixer.edit()[t].output_channel = OUTPUT_NONE;
                    }
                    assert_eq!(hardware_export_layout(&bare, maxc), {
                        let mut want = hardware_export_layout(&bare, maxc);
                        want.channels = layout_oracle(&bare, maxc).0;
                        want
                    });
                    let (want_ch, want_first, _) = layout_oracle(&bare, maxc);
                    assert_eq!((hardware_export_layout(&bare, maxc).channels, hardware_export_layout(&bare, maxc).master_first), (want_ch, want_first));
                }
            }
        }
        // an empty mixer always gives the default two-channel layout, at any cap >= 2
        let empty = Song::default();
        for maxc in [2, 4, 64] {
            assert_eq!(hardware_export_layout(&empty, maxc), HardwareExportLayout::default());
        }
    }

    #[test]
    fn properties_add_to_output_routing_invariants() {
        let mut r = Rng::new(0xA11CE);
        for _ in 0..80 {
            let n = r.below(18) as usize;
            let len = n + 3;
            let l: Vec<f32> = (0..len).map(|_| (r.unit() * 2.0 - 1.0) as f32).collect();
            let rr: Vec<f32> = (0..len).map(|_| (r.unit() * 2.0 - 1.0) as f32).collect();
            let a0: Vec<f32> = (0..len).map(|_| (r.unit() * 2.0 - 1.0) as f32).collect();
            let b0: Vec<f32> = (0..len).map(|_| (r.unit() * 2.0 - 1.0) as f32).collect();
            for mode in MODES {
                for with_b in [true, false] {
                    let (mut a, mut b) = (a0.clone(), b0.clone());
                    match (mode, with_b) {
                        (OutputMode::Stereo, true) => add_to_output(&l, &rr, mode, &mut a, Some(&mut b), n),
                        _ => add_to_output(&l, &rr, mode, &mut a, None, n),
                    }
                    for i in 0..len {
                        let want_a = if i >= n {
                            a0[i]
                        } else {
                            a0[i]
                                + match mode {
                                    OutputMode::Stereo | OutputMode::MonoLeft => l[i],
                                    OutputMode::MonoRight => rr[i],
                                    OutputMode::MonoSum => 0.5 * (l[i] + rr[i]),
                                }
                        };
                        assert!((a[i] - want_a).abs() < 1e-6, "{mode:?} i={i}");
                        let want_b = if mode == OutputMode::Stereo && with_b && i < n { b0[i] + rr[i] } else { b0[i] };
                        assert!((b[i] - want_b).abs() < 1e-6, "{mode:?} b i={i}");
                    }
                }
            }
            // a centred source keeps its level on a mono-sum output, and two adds add twice
            let mut a = a0.clone();
            add_to_output(&l, &l, OutputMode::MonoSum, &mut a, None, n);
            for i in 0..n {
                assert!((a[i] - (a0[i] + l[i])).abs() < 1e-6);
            }
            let mut twice = a0.clone();
            add_to_output(&l, &rr, OutputMode::MonoSum, &mut twice, None, n);
            add_to_output(&l, &rr, OutputMode::MonoSum, &mut twice, None, n);
            for i in 0..n {
                assert!((twice[i] - (a0[i] + (l[i] + rr[i]))).abs() < 1e-6);
            }
            // n past the buffers (the C++ null case): nothing changes
            let mut a = a0.clone();
            add_to_output(&l, &rr, OutputMode::Stereo, &mut a, None, len + 1);
            assert_eq!(a, a0);
            // n = 0: nothing changes
            let mut a = a0.clone();
            add_to_output(&l, &rr, OutputMode::MonoSum, &mut a, None, 0);
            assert_eq!(a, a0);
        }
    }

    #[test]
    fn properties_output_targets_and_names_invariants() {
        let mut r = Rng::new(0xB17E5);
        for _ in 0..60 {
            let count = r.below(11) as usize;
            let names: Vec<String> = (0..count).map(|c| format!("Ch{}", c + 1)).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let targets = output_targets(&refs);
            assert_eq!(targets.len(), count / 2 + count, "count {count}");
            for (i, t) in targets.iter().enumerate() {
                assert!(t.channel >= 0 && (t.channel as usize) < count);
                if i < count / 2 {
                    assert_eq!(t.mode, OutputMode::Stereo);
                    assert_eq!(t.channel, 2 * i as i32);
                    assert_eq!(t.name, format!("{} - {}", names[t.channel as usize], names[t.channel as usize + 1]));
                } else {
                    assert_eq!(t.mode, OutputMode::MonoSum);
                    assert_eq!(t.channel, (i - count / 2) as i32);
                    assert_eq!(t.name, names[t.channel as usize]);
                }
                // every listed target is available on this device, and its name follows the suffix law
                assert!(output_available(t.channel, t.mode, count as i32));
                let named = output_target_name(t.channel, t.mode, &refs, false);
                let want = if t.mode == OutputMode::Stereo { t.name.clone() } else { format!("{} (mono)", t.name) };
                assert_eq!(named, want);
            }
            for _ in 0..10 {
                let ch = r.range(-3, count as i32 + 3);
                let mode = r.pick(&MODES);
                let is_master = r.yes(50);
                // availability is monotone in the device size, and always false with no device
                assert!(!output_available(ch, mode, 0));
                for d in 0..count as i32 + 4 {
                    if output_available(ch, mode, d) {
                        assert!(output_available(ch, mode, d + 1), "ch {ch} {mode:?} d {d}");
                    }
                }
                let name = output_target_name(ch, mode, &refs, is_master);
                let (ech, emode) = if ch == OUTPUT_DEFAULT && is_master {
                    (0, OutputMode::Stereo)
                } else {
                    (ch, mode)
                };
                if ech < 0 {
                    assert_eq!(name, "(none)");
                    continue;
                }
                assert_eq!(name.ends_with(" (missing)"), !output_available(ech, emode, count as i32), "{name}");
                match emode {
                    OutputMode::MonoSum => assert!(name.contains(" (mono)"), "{name}"),
                    OutputMode::MonoLeft => assert!(name.contains(" (mono, L)"), "{name}"),
                    OutputMode::MonoRight => assert!(name.contains(" (mono, R)"), "{name}"),
                    OutputMode::Stereo => assert!(!name.contains("(mono"), "{name}"),
                }
                assert!(name.starts_with(&format!("Ch{}", ech + 1)) || name.starts_with("Out "), "{name}");
            }
        }
    }

    #[test]
    fn properties_hardware_outputs_file_estimate_and_naming() {
        // the hardware-outputs file is multi-channel: channelCount reports the at-least-2 floor
        assert_eq!(channel_count(Channels::HardwareOutputs), 2);
        assert_eq!(channel_count(Channels::Stereo), 2);
        for m in [Channels::MonoMerged, Channels::MonoLeft, Channels::MonoRight] {
            assert_eq!(channel_count(m), 1);
        }
        let mut r = Rng::new(0xF11E);
        for _ in 0..60 {
            let mut o = Options::default();
            o.format = r.pick(&ALL_FORMATS);
            o.more_formats = r.below(64);
            o.sample_rate = [44100.0, 48000.0, 96000.0][r.below(3) as usize];
            o.wav_bits = r.pick(&[16, 24, 32]);
            o.flac_bits = r.pick(&[16, 24]);
            o.aiff_bits = r.pick(&[16, 24]);
            let secs = r.unit() * 600.0 + 0.001;
            let (mut stereo, mut hw) = (o.clone(), o.clone());
            stereo.channels = Channels::Stereo;
            hw.channels = Channels::HardwareOutputs;
            // at least 2 channels: the size estimate is the stereo one, whatever the layout's width
            assert_eq!(estimated_bytes(&stereo, secs), estimated_bytes(&hw, secs), "seed opts {o:?}");
            assert_eq!(estimated_bytes(&hw, 0.0), 0);
            assert!(estimated_bytes(&hw, secs) >= 0);
            // a longer render never estimates smaller
            assert!(estimated_bytes(&hw, secs * 2.0) >= estimated_bytes(&hw, secs));
            // one file: the base name, the number, the sanitised stem name, the extension
            let raw: Vec<char> = "ab<>:\\/|?*\" c." .chars().collect();
            let stem: String = (0..r.below(10)).map(|_| raw[r.below(raw.len() as u32) as usize]).collect();
            let ext = r.pick(&[".wav", ".flac", ".aif"]);
            let number = r.range(1, 999);
            let file = stem_file_name("Song", number, &stem, ext);
            assert!(file.ends_with(ext), "{file}");
            assert!(file.contains(&format!(" - {number}")), "{file}");
            let tail = file.split(&format!(" - {number}")).nth(1).unwrap().trim_end_matches(ext);
            assert!(!tail.chars().any(|c| "<>:\"/\\|?*".contains(c) || (c as u32) < 32), "{file}");
        }
    }
}
