//! Port of the in-window part of `src/ui/MidiClipboard.cpp`: the MIDI clipboard kept in the process. On Windows the C++
//! also puts the Standard MIDI File on the system clipboard; that branch is the OS's (OpenClipboard / CF_MIDI), and the
//! local block here stays its fallback.

/// The process's MIDI clipboard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiClipboard {
    local: Vec<u8>,
}

impl MidiClipboard {
    pub fn put(&mut self, smf: impl Into<Vec<u8>>) -> bool {
        self.local = smf.into();
        true
    }

    pub fn get(&self) -> Option<Vec<u8>> {
        (!self.local.is_empty()).then(|| self.local.clone())
    }

    pub fn has_midi(&self) -> bool {
        !self.local.is_empty()
    }

    pub fn len(&self) -> usize {
        self.local.len()
    }

    pub fn is_empty(&self) -> bool {
        self.local.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_clipboard() {
        let mut c = MidiClipboard::default();
        assert!(!c.has_midi());
        assert_eq!(c.get(), None);
        assert!(c.put(vec![1, 2, 3]));
        assert!(c.has_midi());
        assert_eq!(c.get(), Some(vec![1, 2, 3]));
        assert_eq!(c.len(), 3);
        assert!(c.put(Vec::new()));
        assert!(!c.has_midi());
        assert_eq!(c.get(), None);
        assert!(c.is_empty());
    }
}
