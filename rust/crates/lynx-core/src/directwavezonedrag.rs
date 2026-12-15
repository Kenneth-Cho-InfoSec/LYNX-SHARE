//! DirectWave's key / velocity zone map gestures, as FL's ZoneEditor does them (live check 190iw Q2, round 190jd):
//! - a drag on the box (its edges included) moves the whole zone: keys left/right, the velocity range up/down (same size);
//!   the root stays, unless Alt (or Ctrl+Alt) is held, then it moves with the keys; Ctrl alone is a plain drag;
//! - only two corner squares resize: the upper-left one sets L-Key + L-Vel, the lower-right one H-Key + H-Vel.
//! Velocity 0 is at the top of the map, so "upper" = the low velocity.
//!
//! Port of `core/DirectWaveZoneDrag.h`. Boundary: the full DirectWave `Zone` lives in `core/DirectWave.h`, which
//! lynx-core does not have; this module carries the five key/velocity fields the drag law touches, with the C++
//! defaults (`root = 60, lowKey = 0, highKey = 127, lowVel = 0, highVel = 127`).

/// The zone-range fields of DirectWave's `Zone` that a zone-map drag reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    pub root_key: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub low_velocity: i32,
    pub high_velocity: i32,
}

impl Default for Zone {
    fn default() -> Self {
        // the C++ defaults: root 60, keys 0..127, velocities 0..127
        Self { root_key: 60, low_key: 0, high_key: 127, low_velocity: 0, high_velocity: 127 }
    }
}

impl Zone {
    pub fn new(root_key: i32, low_key: i32, high_key: i32, low_velocity: i32, high_velocity: i32) -> Self {
        Self { root_key, low_key, high_key, low_velocity, high_velocity }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneHandle {
    /// The box and its edges: moves the zone.
    Body,
    /// The upper-left square: low key + low velocity.
    LowCorner,
    /// The lower-right square: high key + high velocity.
    HighCorner,
}

/// `before` is the zone at mouse-down; `dk` / `dv` the drag in keys / velocity steps; `alt` = Alt (or Ctrl+Alt) held.
pub fn drag_zone(before: &Zone, handle: ZoneHandle, dk: i32, dv: i32, alt: bool) -> Zone {
    let mut z = *before;
    match handle {
        ZoneHandle::Body => {
            let k = dk.clamp(-before.low_key, 127 - before.high_key);
            let v = dv.clamp(-before.low_velocity, 127 - before.high_velocity);
            z.low_key += k;
            z.high_key += k;
            z.low_velocity += v;
            z.high_velocity += v;
            if alt {
                z.root_key = (before.root_key + k).clamp(0, 127);
            }
        }
        ZoneHandle::LowCorner => {
            z.low_key = (before.low_key + dk).clamp(0, before.high_key);
            z.low_velocity = (before.low_velocity + dv).clamp(0, before.high_velocity);
        }
        ZoneHandle::HighCorner => {
            z.high_key = (before.high_key + dk).clamp(before.low_key, 127);
            z.high_velocity = (before.high_velocity + dv).clamp(before.low_velocity, 127);
        }
    }
    z
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_zone() -> Zone {
        Zone { low_key: 40, high_key: 45, root_key: 42, low_velocity: 30, high_velocity: 80 }
    }

    // livefix190jd_directwave_zone_drag_as_fl (tests/Livefix190jdATests.inc, round 190jd)
    #[test]
    fn drag_matches_fls_zone_editor() {
        let z = test_zone();
        // a plain (or Ctrl) drag moves the keys only: 40–45 → 44–49, root 42 kept
        let a = drag_zone(&z, ZoneHandle::Body, 4, 0, false);
        assert_eq!((a.low_key, a.high_key, a.root_key, a.low_velocity, a.high_velocity), (44, 49, 42, 30, 80));
        // Alt (and Ctrl+Alt) moves the root with the keys: −4 keys, root 42 → 38
        let b = drag_zone(&z, ZoneHandle::Body, -4, 0, true);
        assert_eq!((b.low_key, b.high_key, b.root_key), (36, 41, 38));
        // up / down moves the velocity range, keeping its size: 30–80 → 52–102
        let c = drag_zone(&z, ZoneHandle::Body, 0, 22, false);
        assert_eq!((c.low_velocity, c.high_velocity, c.low_key, c.high_key), (52, 102, 40, 45));
        // ... and stops at the ends without changing the size
        let d = drag_zone(&z, ZoneHandle::Body, 200, 200, true);
        assert_eq!((d.high_key, d.low_key, d.high_velocity, d.low_velocity, d.root_key), (127, 122, 127, 77, 124));
        // the lower-right square sets H-Key + H-Vel (45 → 48, 127 → 80 in FL's take)
        let e = Zone { high_velocity: 127, ..z };
        let f = drag_zone(&e, ZoneHandle::HighCorner, 3, -47, false);
        assert_eq!((f.high_key, f.high_velocity, f.low_key, f.low_velocity, f.root_key), (48, 80, 40, 30, 42));
        // the upper-left square sets L-Key + L-Vel (40 → 38, 0 → 30)
        let g = Zone { low_velocity: 0, ..z };
        let h = drag_zone(&g, ZoneHandle::LowCorner, -2, 30, false);
        assert_eq!((h.low_key, h.low_velocity, h.high_key, h.high_velocity), (38, 30, 45, 80));
        // a corner never crosses the other one
        let i = drag_zone(&z, ZoneHandle::LowCorner, 50, 90, false);
        assert_eq!((i.low_key, i.low_velocity), (45, 80));
    }

    #[test]
    fn drag_edges_from_the_same_clamps() {
        let z = test_zone();
        // a body drag past the low end stops both keys together, and the root (Alt) with them
        let a = drag_zone(&z, ZoneHandle::Body, -100, -100, true);
        assert_eq!((a.low_key, a.high_key, a.low_velocity, a.high_velocity, a.root_key), (0, 5, 0, 50, 2));
        // the high corner stops at its own other end as well as at 127
        let b = drag_zone(&z, ZoneHandle::HighCorner, -50, -100, false);
        assert_eq!((b.high_key, b.high_velocity, b.low_key, b.low_velocity), (40, 30, 40, 30));
        let c = drag_zone(&z, ZoneHandle::HighCorner, 500, 500, false);
        assert_eq!((c.high_key, c.high_velocity), (127, 127));
        // corners ignore Alt: the root never moves off a corner drag
        let d = drag_zone(&z, ZoneHandle::LowCorner, 1, 1, true);
        assert_eq!(d.root_key, 42);
        // the C++ Zone defaults this view starts from; a full-range zone cannot move at all
        assert_eq!(Zone::default(), Zone::new(60, 0, 127, 0, 127));
        assert_eq!(drag_zone(&Zone::default(), ZoneHandle::Body, 10, 10, true), Zone::default());
    }
}
