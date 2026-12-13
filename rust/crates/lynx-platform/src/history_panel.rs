//! Port of the list model of `src/ui/HistoryPanel.cpp`: the row of an undo step and back, for the setting "Show recent
//! changes at the top", and the list's current / future rows. The JUCE list box is the host.

/// The step a row shows.
pub fn step_of_row(row: i32, count: usize, newest_first: bool) -> i32 {
    if newest_first { count as i32 - 1 - row } else { row }
}

/// The row of a step.
pub fn row_of_step(step: i32, count: usize, newest_first: bool) -> i32 {
    if newest_first { count as i32 - 1 - step } else { step }
}

/// The panel's rows: the undo names, the current step and the display order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryList {
    pub labels: Vec<String>,
    pub position: i32,
    pub newest_first: bool,
}

impl HistoryList {
    pub fn new(labels: Vec<String>, position: i32, newest_first: bool) -> Self {
        Self { labels, position, newest_first }
    }

    pub fn len(&self) -> usize {
        self.labels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.labels.is_empty()
    }

    pub fn step_of_row(&self, row: i32) -> i32 {
        step_of_row(row, self.labels.len(), self.newest_first)
    }

    pub fn row_of_step(&self, step: i32) -> i32 {
        row_of_step(step, self.labels.len(), self.newest_first)
    }

    pub fn label(&self, step: i32) -> Option<&str> {
        self.labels.get(usize::try_from(step).ok()?).map(String::as_str)
    }

    pub fn is_current(&self, row: i32) -> bool {
        self.step_of_row(row) == self.position
    }

    pub fn is_future(&self, row: i32) -> bool {
        self.step_of_row(row) > self.position
    }

    /// The line under the title for the display order.
    pub fn note_text(&self) -> &'static str {
        if self.newest_first {
            "Click a step to go back (or forward) to it. Newest at the top."
        } else {
            "Click a step to go back (or forward) to it. Newest at the bottom."
        }
    }

    /// The newest step may have been extended by a drag: replace its name in place.
    pub fn extend_newest(&mut self, label: String) -> bool {
        if let Some(last) = self.labels.last_mut() {
            if *last != label {
                *last = label;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_steps_in_both_orders() {
        assert_eq!(step_of_row(0, 5, false), 0);
        assert_eq!(step_of_row(4, 5, false), 4);
        assert_eq!(step_of_row(0, 5, true), 4);
        assert_eq!(step_of_row(4, 5, true), 0);
        for count in 0..8usize {
            for newest in [false, true] {
                for i in 0..count as i32 {
                    assert_eq!(step_of_row(row_of_step(i, count, newest), count, newest), i);
                }
            }
        }
    }

    #[test]
    fn the_list_marks_current_and_future_rows() {
        let mut list = HistoryList::new(vec!["one".into(), "two".into(), "three".into()], 1, false);
        assert_eq!(list.row_of_step(1), 1);
        assert!(list.is_current(1) && !list.is_current(0));
        assert!(list.is_future(2) && !list.is_future(1));
        assert_eq!(list.label(0), Some("one"));
        assert_eq!(list.label(9), None);
        assert_eq!(list.note_text(), "Click a step to go back (or forward) to it. Newest at the bottom.");
        list.newest_first = true;
        assert_eq!(list.row_of_step(1), 1);
        assert_eq!(list.step_of_row(0), 2);
        assert!(list.is_current(1));
        assert!(!list.is_future(1));
        assert!(!list.is_future(2)); // row 2 is step 0, the oldest
        assert!(list.is_future(0)); // row 0 is step 2
        assert_eq!(list.note_text(), "Click a step to go back (or forward) to it. Newest at the top.");
        assert!(list.extend_newest("THREE".into()));
        assert!(!list.extend_newest("THREE".into()));
        assert_eq!(list.labels.last().unwrap(), "THREE");
    }
}
