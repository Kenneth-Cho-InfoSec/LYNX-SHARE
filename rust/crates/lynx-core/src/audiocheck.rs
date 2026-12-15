//! Round 190gh (B23): the first-start audio check's logic, without JUCE. The setup wizard's
//! audio step and Help › "Test audio output..." play a test tone with a meter; when the user
//! hears nothing, the check says what the meter saw and offers other devices and drivers to try,
//! best first. Port of `core/AudioCheck.h` and its `.cpp`.

// Above this peak (-40 dBFS) the tone reached the device: the sound goes out, just not where the
// user listens.
pub const REACHED_PEAK: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    NoDevice,        // no output device is open
    NotReached,      // the tone never reached the device (its callbacks don't run, or the output is silent)
    ReachedNotHeard, // it reached the device but nobody heard it: speakers elsewhere, muted, volume down
    Works,
}

// `heard`: the user's answer ("I heard it" / "I heard nothing"); `peak`: the highest output level
// the meter saw while the tone played (0..1).
pub fn verdict(device_open: bool, peak: f32, heard: bool) -> Verdict {
    if !device_open {
        return Verdict::NoDevice;
    }
    if heard {
        return Verdict::Works;
    }
    if peak >= REACHED_PEAK { Verdict::ReachedNotHeard } else { Verdict::NotReached }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub kind: String, // driver type ("Windows Audio", "ASIO", "ALSA"...)
    pub name: String,
}

fn rank(os: &str, kind: &str) -> usize {
    const WINDOWS: [&str; 5] = [
        "Windows Audio",
        "DirectSound",
        "ASIO",
        "Windows Audio (Exclusive Mode)",
        "Windows Audio (Low Latency Mode)",
    ];
    const LINUX: [&str; 3] = ["PipeWire", "ALSA", "JACK"];
    const MACOS: [&str; 1] = ["CoreAudio"];
    let order: &[&str] = match os {
        "windows" => &WINDOWS,
        "linux" => &LINUX,
        _ => &MACOS,
    };
    order.iter().position(|t| *t == kind).unwrap_or(order.len())
}

// What to try after "I heard nothing", best first, at most `max_count`, never the current device:
// other devices of the current driver type first, then the first device of each other type in
// the order that most often just works on that system. `available`: each type with its devices,
// as the system lists them (default first).
pub fn alternatives(
    os: &str,
    current: &Choice,
    available: &[(String, Vec<String>)],
    max_count: usize,
) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    let mut add = |c: Choice| {
        if out.len() < max_count && c != *current && !c.name.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    };
    // the current type's other devices (at most two, so other drivers still get a place)
    let mut same = 0;
    for (kind, names) in available {
        if *kind == current.kind {
            for n in names {
                let c = Choice { kind: kind.clone(), name: n.clone() };
                if same < 2 && c != *current {
                    add(c);
                    same += 1;
                }
            }
        }
    }
    // then each other type's first (default) device, in the system's order
    let mut others: Vec<&(String, Vec<String>)> = available.iter().filter(|t| t.0 != current.kind && !t.1.is_empty()).collect();
    others.sort_by_key(|a| rank(os, &a.0)); // (stable)
    for (kind, names) in others {
        add(Choice { kind: kind.clone(), name: names[0].clone() });
    }
    // room left: more of the current type
    for (kind, names) in available {
        if *kind == current.kind {
            for n in names {
                add(Choice { kind: kind.clone(), name: n.clone() });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(kind: &str, name: &str) -> Choice {
        Choice { kind: kind.to_string(), name: name.to_string() }
    }

    fn devices(list: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        list.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect()
    }

    // small190gh_audio_check_verdict_and_alternatives
    #[test]
    fn audio_check_verdict_and_alternatives() {
        assert_eq!(verdict(false, 0.5, true), Verdict::NoDevice);
        assert_eq!(verdict(true, 0.3, true), Verdict::Works);
        assert_eq!(verdict(true, 0.0, true), Verdict::Works); // (the user's ear wins)
        assert_eq!(verdict(true, 0.3, false), Verdict::ReachedNotHeard);
        assert_eq!(verdict(true, 0.001, false), Verdict::NotReached);

        let windows = devices(&[
            ("Windows Audio", &["Speakers (Realtek)", "Headphones (USB)", "HDMI (NVIDIA)", "Monitor"]),
            ("Windows Audio (Exclusive Mode)", &["Speakers (Realtek)"]),
            ("DirectSound", &["Primary Sound Driver", "Speakers (Realtek)"]),
            ("ASIO", &["FL Studio ASIO", "ASIO4ALL v2"]),
            ("Windows Audio (Low Latency Mode)", &[]),
        ]);
        // on the ASIO driver nothing is heard: the other ASIO driver, then Windows Audio's default, DirectSound...
        let mut a = alternatives("windows", &choice("ASIO", "FL Studio ASIO"), &windows, 4);
        assert_eq!(a.len(), 4);
        assert_eq!(a[0], choice("ASIO", "ASIO4ALL v2"));
        assert_eq!(a[1], choice("Windows Audio", "Speakers (Realtek)"));
        assert_eq!(a[2], choice("DirectSound", "Primary Sound Driver"));
        assert_eq!(a[3], choice("Windows Audio (Exclusive Mode)", "Speakers (Realtek)"));
        // on the speakers: the headphones and the HDMI output first (two of the same type), then other drivers
        a = alternatives("windows", &choice("Windows Audio", "Speakers (Realtek)"), &windows, 3);
        assert!(a.len() == 3 && a[0] == choice("Windows Audio", "Headphones (USB)") && a[1] == choice("Windows Audio", "HDMI (NVIDIA)"));
        assert_eq!(a[2], choice("DirectSound", "Primary Sound Driver"));
        // Linux: PipeWire before ALSA before JACK; the current device never offered
        let linux = devices(&[("JACK", &["system"]), ("ALSA", &["default", "hw:1"]), ("PipeWire", &["System default"])]);
        a = alternatives("linux", &choice("ALSA", "default"), &linux, 4);
        assert!(a.len() == 3 && a[0] == choice("ALSA", "hw:1") && a[1] == choice("PipeWire", "System default") && a[2] == choice("JACK", "system"));
        // nothing else to try
        assert!(alternatives("macos", &choice("CoreAudio", "Built-in Output"), &devices(&[("CoreAudio", &["Built-in Output"])]), 4).is_empty());
        // no device open: each driver's default device
        a = alternatives("linux", &Choice::default(), &linux, 4);
        assert!(a.len() == 3 && a[0] == choice("PipeWire", "System default") && a[1] == choice("ALSA", "default") && a[2] == choice("JACK", "system"));
    }
}
