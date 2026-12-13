//! Port of `src/ui/DragSongWatch.h`: an editor's drag keeps indices into the song; a song change it did not make is
//! "foreign", and the drag then checks its IDs instead of writing through moved indices.

/// The watch: the song stamp at the editor's last own move, and whether it is armed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragSongWatch {
    pub stamp: u64,
    pub armed: bool,
}

impl DragSongWatch {
    pub fn arm(&mut self, stamp: u64) {
        self.stamp = stamp;
        self.armed = true;
    }

    pub fn mark(&mut self, stamp: u64) {
        if self.armed {
            self.stamp = stamp;
        }
    }

    pub fn disarm(&mut self) {
        self.armed = false;
    }

    /// The song changed since the editor's own last move.
    pub fn foreign(&self, stamp: u64) -> bool {
        self.armed && stamp != self.stamp
    }

    /// Marks the watch when the handler returns (its own writes are not foreign), whatever path it returns by.
    pub fn mark_on_exit<'a>(&'a mut self, stamp: u64, arm_first: bool) -> MarkOnExit<'a> {
        MarkOnExit { watch: self, stamp, arm_first }
    }
}

pub struct MarkOnExit<'a> {
    watch: &'a mut DragSongWatch,
    stamp: u64,
    arm_first: bool,
}

impl Drop for MarkOnExit<'_> {
    fn drop(&mut self) {
        if self.arm_first {
            self.watch.arm(self.stamp);
        } else {
            self.watch.mark(self.stamp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_until_marked() {
        let mut w = DragSongWatch::default();
        assert!(!w.foreign(1)); // not armed
        w.arm(10);
        assert!(w.armed && !w.foreign(10));
        assert!(w.foreign(11));
        w.mark(11);
        assert!(!w.foreign(11));
        w.disarm();
        assert!(!w.foreign(12));
    }

    #[test]
    fn marks_on_every_exit() {
        let mut w = DragSongWatch::default();
        {
            let _keep = w.mark_on_exit(7, true);
        }
        assert!(w.armed && w.stamp == 7);
        {
            let _keep = w.mark_on_exit(9, false);
        }
        assert_eq!(w.stamp, 9);
        w.disarm();
        {
            let _keep = w.mark_on_exit(12, false);
        }
        assert_eq!(w.stamp, 9); // a disarmed watch does not mark
    }
}
