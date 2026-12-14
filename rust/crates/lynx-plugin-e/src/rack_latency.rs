//! Port of `RackState::currentLatencies` / `RackState::latenciesDiffer` from `src/core/RackRenderer.cpp` (round
//! 190of): the rack's latency list, in unit order, and the allocation-free check whether it still matches a known one.
//!
//! The units themselves (instruments and effect slots, their `latencySamples()`) are the engine's. What is pure is
//! here: a unit is described by its reported latency, whether it is a hosted plugin (whose wrapper setting can
//! replace the reported latency by hand), and whether low-latency recording bypassed it. The song's channel / mixer
//! order is the caller's.

use lynx_core::song::channel::PluginRef;

/// One unit of the rack as the latency list reads it.
#[derive(Clone, Copy, Debug)]
pub struct LatencyUnit<'a> {
    /// `latencySamples()` as the unit reports it.
    pub reported: i32,
    /// The channel's / slot's plugin when it is a hosted plugin: its wrapper settings win.
    pub plugin: Option<&'a PluginRef>,
    /// "Low latency while recording" bypassed the slot: nothing to compensate.
    pub bypassed: bool,
}

/// A hosted plugin's latency set by hand in its wrapper settings replaces what it reports (round 149); a negative
/// override means none.
pub fn manual_latency(plugin: &PluginRef, reported: i32, sample_rate: f64) -> i32 {
    if plugin.latency_override_ms >= 0.0 {
        (plugin.latency_override_ms as f64 * 0.001 * sample_rate).round() as i32
    } else {
        reported
    }
}

/// One unit's effective latency: a bypassed slot is 0, a hosted plugin's manual override wins.
pub fn unit_latency(unit: &LatencyUnit, sample_rate: f64) -> i32 {
    if unit.bypassed {
        return 0;
    }
    match unit.plugin {
        Some(plugin) => manual_latency(plugin, unit.reported, sample_rate),
        None => unit.reported,
    }
}

/// `RackState::currentLatencies`: every unit's latency, in order (instruments, then each insert's slots).
pub fn current_latencies(units: &[LatencyUnit], sample_rate: f64) -> Vec<i32> {
    units.iter().map(|unit| unit_latency(unit, sample_rate)).collect()
}

/// `RackState::latenciesDiffer`: whether the rack's latency list differs from `known`, without making the list.
/// Stops at the first difference; a known list that ends early or has entries left over also differs.
pub fn latencies_differ(units: &[LatencyUnit], sample_rate: f64, known: &[i32]) -> bool {
    let mut at = 0;
    let mut differ = false;
    for unit in units {
        let latency = unit_latency(unit, sample_rate);
        differ = at >= known.len() || known[at] != latency;
        at += 1;
        if differ {
            break;
        }
    }
    differ || at != known.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::PluginRef;

    fn plugin(override_ms: f32) -> PluginRef {
        PluginRef { latency_override_ms: override_ms, ..PluginRef::default() }
    }

    fn plain(reported: i32) -> LatencyUnit<'static> {
        LatencyUnit { reported, plugin: None, bypassed: false }
    }

    #[test]
    fn a_manual_override_replaces_the_reported_latency() {
        // tests/Perf190ofTests.inc: the list of the built state matches itself
        let p = plugin(10.0);
        assert_eq!(manual_latency(&p, 123, 44100.0), 441);
        assert_eq!(manual_latency(&p, 123, 48000.0), 480);
        // a fractional sample rounds to nearest
        let p = plugin(0.01);
        assert_eq!(manual_latency(&p, 0, 44100.0), 0);
        let p = plugin(0.05);
        assert_eq!(manual_latency(&p, 0, 44100.0), 2);
        // no override: what the plugin reports
        let p = plugin(-1.0);
        assert_eq!(manual_latency(&p, 123, 44100.0), 123);
    }

    #[test]
    fn a_bypassed_slot_has_no_latency_and_a_plain_unit_keeps_its_own() {
        let p = plugin(10.0);
        let bypassed = LatencyUnit { reported: 123, plugin: Some(&p), bypassed: true };
        assert_eq!(unit_latency(&bypassed, 44100.0), 0);
        assert_eq!(unit_latency(&plain(77), 44100.0), 77);
        let hosted = LatencyUnit { reported: 123, plugin: Some(&p), bypassed: false };
        assert_eq!(unit_latency(&hosted, 44100.0), 441);
    }

    #[test]
    fn the_latency_check_matches_the_cpp_test() {
        // tests/Perf190ofTests.inc: latencies_differ_without_making_the_list
        let units = vec![plain(5), plain(7), plain(11)];
        let list = current_latencies(&units, 44100.0);
        assert_eq!(list, vec![5, 7, 11]);
        assert!(!latencies_differ(&units, 44100.0, &list));

        // an entry changed
        let mut other = list.clone();
        *other.last_mut().unwrap() += 1;
        assert!(latencies_differ(&units, 44100.0, &other));

        // one entry short
        let mut other = list.clone();
        other.pop();
        assert!(latencies_differ(&units, 44100.0, &other));

        // one entry too many
        let mut other = list.clone();
        other.push(0);
        assert!(latencies_differ(&units, 44100.0, &other));

        // no known list at all: differs unless the rack has no units
        assert_eq!(latencies_differ(&units, 44100.0, &[]), !list.is_empty());
        assert!(!latencies_differ(&[], 44100.0, &[]));
    }

    #[test]
    fn the_check_stops_at_the_first_difference() {
        // an early difference hides nothing: a later entry cannot make it match again
        let units = vec![plain(1), plain(2), plain(3)];
        assert!(latencies_differ(&units, 44100.0, &[9, 2, 3]));
        assert!(!latencies_differ(&units, 44100.0, &[1, 2, 3]));
    }
}
