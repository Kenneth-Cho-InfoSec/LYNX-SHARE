//! First-start audio check (`core/AudioCheck.{h,cpp}`): verdict from the test tone's meter and the
//! user's answer, and which other devices/drivers to try next. Pure logic, no OS.

/// Above this peak (-40 dBFS) the tone reached the device.
pub const REACHED_PEAK: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No output device is open.
    NoDevice,
    /// The tone never reached the device.
    NotReached,
    /// It reached the device but nobody heard it (wrong output / muted / volume down).
    ReachedNotHeard,
    /// Heard.
    Works,
}

/// `heard`: the user's answer; `peak`: highest output level seen while the tone played (0..1).
pub fn verdict(device_open: bool, peak: f32, heard: bool) -> Verdict {
    if !device_open {
        return Verdict::NoDevice;
    }
    if heard {
        return Verdict::Works;
    }
    if peak >= REACHED_PEAK {
        Verdict::ReachedNotHeard
    } else {
        Verdict::NotReached
    }
}

/// A device choice: driver type and device name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub device_type: String,
    pub name: String,
}

impl Choice {
    pub fn new(device_type: impl Into<String>, name: impl Into<String>) -> Self {
        Self { device_type: device_type.into(), name: name.into() }
    }
}

fn rank(os: &str, device_type: &str) -> usize {
    let order: &[&str] = match os {
        "windows" => &[
            "Windows Audio",
            "DirectSound",
            "ASIO",
            "Windows Audio (Exclusive Mode)",
            "Windows Audio (Low Latency Mode)",
        ],
        "linux" => &["PipeWire", "ALSA", "JACK"],
        _ => &["CoreAudio"],
    };
    order.iter().position(|&t| t == device_type).unwrap_or(order.len())
}

/// What to try after "I heard nothing", best first, at most `max_count`, never the current device.
/// `available`: each type with its devices, as the system lists them (default first).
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
    let mut same = 0usize;
    for (dtype, names) in available {
        if dtype == &current.device_type {
            for n in names {
                let c = Choice::new(dtype.clone(), n.clone());
                if same < 2 && c != *current {
                    add(c);
                    same += 1;
                }
            }
        }
    }

    // then each other type's first (default) device, in the system's order
    let mut others: Vec<(String, Vec<String>)> = available
        .iter()
        .filter(|(t, names)| t != &current.device_type && !names.is_empty())
        .cloned()
        .collect();
    others.sort_by_key(|(t, _)| rank(os, t)); // stable
    for (dtype, names) in &others {
        add(Choice::new(dtype.clone(), names[0].clone()));
    }

    // room left: more of the current type
    for (dtype, names) in available {
        if dtype == &current.device_type {
            for n in names {
                add(Choice::new(dtype.clone(), n.clone()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avail(items: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        items
            .iter()
            .map(|(t, names)| (t.to_string(), names.iter().map(|n| n.to_string()).collect()))
            .collect()
    }

    #[test]
    fn verdict_and_devices_to_try() {
        assert_eq!(verdict(false, 0.5, true), Verdict::NoDevice);
        assert_eq!(verdict(true, 0.3, true), Verdict::Works);
        assert_eq!(verdict(true, 0.0, true), Verdict::Works); // the user's ear wins
        assert_eq!(verdict(true, 0.3, false), Verdict::ReachedNotHeard);
        assert_eq!(verdict(true, 0.001, false), Verdict::NotReached);

        let windows = avail(&[
            ("Windows Audio", &["Speakers (Realtek)", "Headphones (USB)", "HDMI (NVIDIA)", "Monitor"]),
            ("Windows Audio (Exclusive Mode)", &["Speakers (Realtek)"]),
            ("DirectSound", &["Primary Sound Driver", "Speakers (Realtek)"]),
            ("ASIO", &["FL Studio ASIO", "ASIO4ALL v2"]),
            ("Windows Audio (Low Latency Mode)", &[]),
        ]);
        // on the ASIO driver nothing is heard: the other ASIO driver, then Windows Audio's default, DirectSound...
        let a = alternatives("windows", &Choice::new("ASIO", "FL Studio ASIO"), &windows, 4);
        assert_eq!(a.len(), 4);
        assert_eq!(a[0], Choice::new("ASIO", "ASIO4ALL v2"));
        assert_eq!(a[1], Choice::new("Windows Audio", "Speakers (Realtek)"));
        assert_eq!(a[2], Choice::new("DirectSound", "Primary Sound Driver"));
        assert_eq!(a[3], Choice::new("Windows Audio (Exclusive Mode)", "Speakers (Realtek)"));

        // on the speakers: headphones and HDMI first (two of same type), then other drivers
        let a = alternatives("windows", &Choice::new("Windows Audio", "Speakers (Realtek)"), &windows, 3);
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], Choice::new("Windows Audio", "Headphones (USB)"));
        assert_eq!(a[1], Choice::new("Windows Audio", "HDMI (NVIDIA)"));
        assert_eq!(a[2], Choice::new("DirectSound", "Primary Sound Driver"));

        // Linux: PipeWire before ALSA before JACK; current device never offered
        let linux = avail(&[
            ("JACK", &["system"]),
            ("ALSA", &["default", "hw:1"]),
            ("PipeWire", &["System default"]),
        ]);
        let a = alternatives("linux", &Choice::new("ALSA", "default"), &linux, 4);
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], Choice::new("ALSA", "hw:1"));
        assert_eq!(a[1], Choice::new("PipeWire", "System default"));
        assert_eq!(a[2], Choice::new("JACK", "system"));

        // nothing else to try
        assert!(alternatives(
            "macos",
            &Choice::new("CoreAudio", "Built-in Output"),
            &avail(&[("CoreAudio", &["Built-in Output"])]),
            4
        )
        .is_empty());

        // no device open: each driver's default device
        let a = alternatives("linux", &Choice::new("", ""), &linux, 4);
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], Choice::new("PipeWire", "System default"));
        assert_eq!(a[1], Choice::new("ALSA", "default"));
        assert_eq!(a[2], Choice::new("JACK", "system"));
    }
}
