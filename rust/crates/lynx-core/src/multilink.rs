//! FL's "Multilink to controllers" (Options › Switches, Ctrl+J; FL manual "Automation & Recording › linking",
//! FLEngine OptionsToggleMultiLinkAction; round 177b-4): while it is on, every control the user moves is queued in
//! that order; then the controllers moved on the hardware link to them in the same order, one controller (CC and
//! MIDI channel) per target. The session ends by itself when there are as many controllers as targets.
//!
//! Port of `core/Multilink.h` (header-only in the C++)."""

use crate::song::automation::{AutomationTarget, AutomationTargetKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub cc: i32,
    pub channel: i32,
    pub target: AutomationTarget,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MultilinkSession {
    pub targets: Vec<AutomationTarget>, // in the order they were moved
    pub used: Vec<(i32, i32)>,           // (cc, channel) already linked in this session
    pub linked: i32,
    pub collecting: bool, // false after the switch's "Link to controller" / "Override global links"
    pub global: bool,     // "Override global links": the links go to the settings, for every project
}

impl MultilinkSession {
    pub fn new() -> Self {
        Self {
            collecting: true,
            ..Self::default()
        }
    }

    /// A moved control: queued once (moving it again keeps its place).
    pub fn add(&mut self, t: AutomationTarget) -> bool {
        if !self.collecting || t.kind == AutomationTargetKind::None || self.targets.contains(&t) {
            return false;
        }
        self.targets.push(t);
        true
    }

    /// A controller message: the next target, the first time this controller moves; nothing otherwise.
    pub fn controller(&mut self, cc: i32, channel: i32) -> Option<Link> {
        if self.linked >= self.targets.len() as i32 {
            return None;
        }
        let key = (cc, channel);
        if self.used.contains(&key) {
            return None;
        }
        self.used.push(key);
        let target = self.targets[self.linked as usize];
        self.linked += 1;
        Some(Link { cc, channel, target })
    }

    pub fn complete(&self) -> bool {
        !self.targets.is_empty() && self.linked >= self.targets.len() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::AutomationTargetKind as K;

    fn target(kind: K, index: i32) -> AutomationTarget {
        AutomationTarget {
            kind,
            index,
            slot: 0,
            param: 0,
        }
    }

    // multilink177b_links_in_the_order_moved (Multilink177bTests.inc, the MultilinkSession half)
    #[test]
    fn links_in_the_order_moved() {
        let mut m = MultilinkSession::new();
        let a = target(K::MixerVolume, 1);
        let b = target(K::MixerPan, 2);
        let c = target(K::Tempo, 0);
        assert!(m.controller(10, 0).is_none()); // nothing queued: a controller links nothing
        assert!(m.add(a) && m.add(b));
        assert!(!m.add(a)); // moved again: keeps its place
        assert!(m.add(c));
        assert!(!m.add(AutomationTarget::default())); // (no target)
        assert_eq!(m.targets.len(), 3);
        assert!(!m.complete());

        let first = m.controller(21, 0).unwrap();
        assert_eq!((first.target, first.cc, first.channel), (a, 21, 0));
        assert!(m.controller(21, 0).is_none()); // the same knob turning on: no new link
        let second = m.controller(21, 1).unwrap(); // the same CC on another channel is another controller
        assert_eq!((second.target, second.channel), (b, 1));
        assert!(!m.complete());
        let third = m.controller(7, 0).unwrap();
        assert_eq!(third.target, c);
        assert!(m.complete());
        assert!(m.controller(8, 0).is_none()); // all linked
    }

    // multilink177b_switch_menu_and_toolbar (Multilink177bTests.inc, the MultilinkSession half;
    // the toolbar-layout half lives with the toolbar layout port)
    #[test]
    fn switch_menu_stops_collecting() {
        // the switch's "Link to controller" / "Override global links": no more controls are queued, the controllers link
        let mut m = MultilinkSession::new();
        let a = target(K::MixerVolume, 1);
        assert!(m.add(a));
        m.collecting = false;
        assert!(!m.add(target(K::MixerPan, 1)));
        let link = m.controller(30, 2).unwrap();
        assert_eq!(link.target, a);
        assert!(m.complete());

        // a fresh session starts collecting, not global, nothing linked
        let fresh = MultilinkSession::new();
        assert!(fresh.collecting && !fresh.global && fresh.linked == 0 && !fresh.complete());
    }
}
