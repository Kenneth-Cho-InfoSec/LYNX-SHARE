//! The first-start audio check's logic, without JUCE (the window is host glue).
//!
//! Port of `src/core/AudioCheck.h` / `.cpp`: the setup wizard's audio step and Help › "Test audio output…" play a
//! test tone with a meter; when the user hears nothing, the check says what the meter saw and offers other devices
//! and drivers to try, best first.

/// Above this peak (−40 dBFS) the tone reached the device: the sound goes out, just not where the user listens.
pub const REACHED_PEAK: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No output device is open.
    NoDevice,
    /// The tone never reached the device (its callbacks don't run, or the output is silent).
    NotReached,
    /// It reached the device but nobody heard it: speakers elsewhere, muted, volume down.
    ReachedNotHeard,
    Works,
}

/// `heard`: the user's answer; `peak`: the highest output level the meter saw while the tone played (0…1).
pub fn verdict(device_open: bool, peak: f32, heard: bool) -> Verdict {
    if !device_open {
        return Verdict::NoDevice;
    }
    if heard {
        return Verdict::Works;
    }
    if peak >= REACHED_PEAK { Verdict::ReachedNotHeard } else { Verdict::NotReached }
}

/// A driver type and a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub r#type: String,
    pub name: String,
}

impl Choice {
    pub fn new(r#type: &str, name: &str) -> Self {
        Self { r#type: r#type.to_string(), name: name.to_string() }
    }
}

// lower = tried first
fn rank(os: &str, r#type: &str) -> i32 {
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
    order.iter().position(|t| *t == r#type).map_or(order.len() as i32, |i| i as i32)
}

/// What to try after "I heard nothing", best first, at most `max_count`, never the current device: other devices of
/// the current driver type first, then the first device of each other type in the order that most often just works
/// on that system. Types with no device are skipped. `available`: each type with its devices, default first.
pub fn alternatives(
    os: &str,
    current: &Choice,
    available: &[(String, Vec<String>)],
    max_count: usize,
) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    fn add(out: &mut Vec<Choice>, current: &Choice, max: usize, c: Choice) {
        if out.len() < max && c != *current && !c.name.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    // the current type's other devices (at most two, so other drivers still get a place)
    let mut same = 0;
    for (r#type, names) in available {
        if *r#type == current.r#type {
            for n in names {
                let c = Choice::new(r#type, n);
                if same < 2 && c != *current {
                    add(&mut out, current, max_count, c);
                    same += 1;
                }
            }
        }
    }
    // then each other type's first (default) device, in the system's order
    let mut others: Vec<&(String, Vec<String>)> =
        available.iter().filter(|t| t.0 != current.r#type && !t.1.is_empty()).collect();
    others.sort_by_key(|t| rank(os, &t.0));
    for (r#type, names) in others {
        add(&mut out, current, max_count, Choice::new(r#type, &names[0]));
    }
    // room left: more of the current type
    for (r#type, names) in available {
        if *r#type == current.r#type {
            for n in names {
                add(&mut out, current, max_count, Choice::new(r#type, n));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_follows_the_device_the_meter_and_the_answer() {
        assert_eq!(verdict(false, 0.5, true), Verdict::NoDevice);
        assert_eq!(verdict(true, 0.0, true), Verdict::Works);
        assert_eq!(verdict(true, 0.5, false), Verdict::ReachedNotHeard);
        assert_eq!(verdict(true, 0.005, false), Verdict::NotReached);
        assert_eq!(verdict(true, REACHED_PEAK, false), Verdict::ReachedNotHeard);
    }

    fn available() -> Vec<(String, Vec<String>)> {
        vec![
            ("ASIO".into(), vec!["FL Studio ASIO".into()]),
            ("Windows Audio".into(), vec!["Speakers".into(), "Headphones".into(), "USB".into()]),
            ("DirectSound".into(), vec!["Primary Sound Driver".into()]),
            ("Empty Type".into(), vec![]),
        ]
    }

    #[test]
    fn alternatives_put_the_current_type_first_then_the_system_order() {
        let current = Choice::new("Windows Audio", "Speakers");
        let list = alternatives("windows", &current, &available(), 4);
        // at most two of the current type's others, then DirectSound before ASIO
        assert_eq!(
            list,
            vec![
                Choice::new("Windows Audio", "Headphones"),
                Choice::new("Windows Audio", "USB"),
                Choice::new("DirectSound", "Primary Sound Driver"),
                Choice::new("ASIO", "FL Studio ASIO"),
            ]
        );
        // no room for others: only the current type
        let one = alternatives("windows", &current, &available(), 1);
        assert_eq!(one, vec![Choice::new("Windows Audio", "Headphones")]);
        // never the current device; a type with no device is skipped
        assert!(alternatives("windows", &current, &available(), 20).iter().all(|c| *c != current));
        assert!(alternatives("windows", &current, &available(), 20).iter().all(|c| c.r#type != "Empty Type"));
    }

    #[test]
    fn the_system_order_differs_per_os() {
        let current = Choice::new("CoreAudio", "Built-in");
        let list = alternatives("macos", &current, &available(), 4);
        // CoreAudio has no other device here: everything else, macos order gives no preference beyond the list
        assert_eq!(list.len(), 3);
        let current = Choice::new("PipeWire", "Default");
        let list = alternatives("linux", &current, &available(), 4);
        // none of these types is in the linux order: the listed order stays
        assert_eq!(list[0], Choice::new("ASIO", "FL Studio ASIO"));
        assert!(list.contains(&Choice::new("Windows Audio", "Speakers")));
    }
}
