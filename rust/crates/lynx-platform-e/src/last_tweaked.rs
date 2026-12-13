//! The filter that turns a third-party plugin's own parameter changes into "the user moved this
//! control" (`core/LastTweaked.h`'s `ChangeFilter`). No JUCE.
//!
//! The `valueText` helper from the same header is not ported: it needs `formatEffectParam`
//! (`core/Effects.cpp`), which is not ported.

/// Collects a plugin's parameter changes made on the UI thread between two ticks of the plugin
/// window's timer and decides which one (if any) the user moved.
///
/// Exactly one parameter changed (a knob drag also changes only one), and it is not inside a
/// begin/end gesture (those already report themselves). Two or more parameters changing within the
/// same tick are a preset load / randomise / the plugin's own macro: ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeFilter {
    pending: Vec<i32>,
    held: Vec<i32>,
    pending_overflow: bool,
}

impl ChangeFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// A parameter changed (message thread).
    pub fn changed(&mut self, param: i32) {
        if !self.pending.contains(&param) {
            self.pending.push(param);
        }
        if self.pending.len() > 64 {
            // a burst this big between two ticks is never one knob
            self.pending.clear();
            self.pending_overflow = true;
        }
    }

    pub fn gesture(&mut self, param: i32, starting: bool) {
        if starting {
            if !self.held.contains(&param) {
                self.held.push(param);
            }
        } else {
            self.held.retain(|&p| p != param);
        }
    }

    /// The timer tick: the parameter to report as tweaked, or `None`. `user_active` = the plugin's
    /// window is the active window or under the mouse (otherwise the change came from automation, a
    /// link or the plugin itself).
    pub fn tick(&mut self, user_active: bool) -> Option<i32> {
        let mut moved = std::mem::take(&mut self.pending);
        moved.retain(|p| !self.held.contains(p));
        let overflow = std::mem::take(&mut self.pending_overflow);
        if !user_active || moved.len() != 1 || overflow {
            return None;
        }
        Some(moved[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `tests/Look162Tests.inc`: look162_plugin_change_filter
    #[test]
    fn plugin_change_filter() {
        let mut f = ChangeFilter::new();
        assert_eq!(f.tick(true), None); // nothing moved
        f.changed(7);
        f.changed(7);
        assert_eq!(f.tick(true), Some(7)); // one knob dragged
        assert_eq!(f.tick(true), None); // reported once
        f.changed(7);
        assert_eq!(f.tick(false), None); // window not active / not under the mouse: automation or a link moved it
        f.changed(1);
        f.changed(2);
        f.changed(3);
        assert_eq!(f.tick(true), None); // a preset load
        f.gesture(4, true);
        f.changed(4);
        assert_eq!(f.tick(true), None); // inside a gesture: the gesture already reported it
        f.gesture(4, false);
        f.changed(4);
        assert_eq!(f.tick(true), Some(4));
        for p in 0..100 {
            f.changed(p);
        }
        f.changed(9);
        assert_eq!(f.tick(true), None); // a burst
        f.changed(9);
        assert_eq!(f.tick(true), Some(9));
    }
}
