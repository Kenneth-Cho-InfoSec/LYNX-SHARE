//! The first-start audio check's logic. Port of `core/AudioCheck.{h,cpp}`.
//!
//! The setup wizard's audio step and Help › "Test audio output..." play a test tone with a meter; when the user
//! hears nothing, the check says what the meter saw and offers other devices and drivers to try, best first.

/// Above this peak (−40 dBFS) the tone reached the device: the sound goes out, just not where the user listens.
pub const REACHED_PEAK: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// no output device is open
    NoDevice,
    /// the tone never reached the device (its callbacks don't run, or the output is silent)
    NotReached,
    /// it reached the device but nobody heard it: speakers elsewhere, muted, volume down
    ReachedNotHeard,
    Works,
}

/// `heard`: the user's answer ("I heard it" / "I heard nothing"); `peak`: the highest output level the meter saw
/// while the tone played (0..1).
pub fn verdict(device_open: bool, peak: f32, heard: bool) -> Verdict {
    if !device_open {
        return Verdict::NoDevice;
    }
    if heard {
        return Verdict::Works;
    }
    if peak >= REACHED_PEAK { Verdict::ReachedNotHeard } else { Verdict::NotReached }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// driver type ("Windows Audio", "ASIO", "ALSA"...) and device
    pub driver_type: String,
    pub name: String,
}

impl Choice {
    pub fn new(driver_type: impl Into<String>, name: impl Into<String>) -> Self {
        Self { driver_type: driver_type.into(), name: name.into() }
    }
}

/// lower = tried first
fn rank(os: &str, driver_type: &str) -> usize {
    const WINDOWS_ORDER: &[&str] = &[
        "Windows Audio",
        "DirectSound",
        "ASIO",
        "Windows Audio (Exclusive Mode)",
        "Windows Audio (Low Latency Mode)",
    ];
    const LINUX_ORDER: &[&str] = &["PipeWire", "ALSA", "JACK"];
    const MACOS_ORDER: &[&str] = &["CoreAudio"];
    let order = if os == "windows" {
        WINDOWS_ORDER
    } else if os == "linux" {
        LINUX_ORDER
    } else {
        MACOS_ORDER
    };
    order.iter().position(|t| *t == driver_type).unwrap_or(order.len())
}

/// What to try after "I heard nothing", best first, at most `max_count`, never the current device: other devices of the
/// current driver type first (a headset or an interface beside the speakers), then the first device of each other
/// type in the order that most often just works on that system ("windows": Windows Audio, DirectSound, then ASIO,
/// then the exclusive / low-latency Windows Audio modes; "linux": PipeWire, ALSA, JACK; "macos": CoreAudio). Types
/// with no device are skipped. `available`: each type with its devices, as the system lists them (default first).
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
    for (driver_type, names) in available {
        if driver_type == &current.driver_type {
            for n in names {
                if same < 2 && Choice::new(driver_type.clone(), n.clone()) != *current {
                    add(Choice::new(driver_type.clone(), n.clone()));
                    same += 1;
                }
            }
        }
    }
    // then each other type's first (default) device, in the system's order
    let mut others: Vec<&(String, Vec<String>)> =
        available.iter().filter(|t| t.0 != current.driver_type && !t.1.is_empty()).collect();
    others.sort_by_key(|t| rank(os, &t.0));
    for (driver_type, names) in others {
        add(Choice::new(driver_type.clone(), names[0].clone()));
    }
    // room left: more of the current type
    for (driver_type, names) in available {
        if driver_type == &current.driver_type {
            for n in names {
                add(Choice::new(driver_type.clone(), n.clone()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_reads_the_meter_and_the_answer() {
        assert_eq!(verdict(false, 1.0, true), Verdict::NoDevice);
        assert_eq!(verdict(true, 0.0, true), Verdict::Works);
        assert_eq!(verdict(true, REACHED_PEAK, false), Verdict::ReachedNotHeard);
        assert_eq!(verdict(true, REACHED_PEAK - 0.001, false), Verdict::NotReached);
    }

    fn available() -> Vec<(String, Vec<String>)> {
        vec![
            ("Windows Audio".into(), vec!["Speakers".into(), "Headset".into(), "Interface".into()]),
            ("ASIO".into(), vec!["ASIO4ALL".into()]),
            ("DirectSound".into(), vec!["Primary".into()]),
            ("Windows Audio (Exclusive Mode)".into(), vec![]),
        ]
    }

    #[test]
    fn alternatives_try_the_current_driver_first_then_the_best_others() {
        let current = Choice::new("Windows Audio", "Speakers");
        let out = alternatives("windows", &current, &available(), 4);
        // two of the current type, then DirectSound before ASIO (the Windows order), never the current device
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], Choice::new("Windows Audio", "Headset"));
        assert_eq!(out[1], Choice::new("Windows Audio", "Interface"));
        assert_eq!(out[2], Choice::new("DirectSound", "Primary"));
        assert_eq!(out[3], Choice::new("ASIO", "ASIO4ALL"));
        assert!(!out.contains(&current));
    }

    #[test]
    fn alternatives_skip_empty_types_and_honour_the_limit() {
        let current = Choice::new("ASIO", "ASIO4ALL");
        let out = alternatives("windows", &current, &available(), 2);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], Choice::new("Windows Audio", "Speakers"));
        assert_eq!(out[1], Choice::new("DirectSound", "Primary"));
        // a mac lists CoreAudio first
        let mac = alternatives("macos", &Choice::new("CoreAudio", "Built-in"), &[("CoreAudio".into(), vec!["Built-in".into(), "USB".into()])], 4);
        assert_eq!(mac, vec![Choice::new("CoreAudio", "USB")]);
    }
}
