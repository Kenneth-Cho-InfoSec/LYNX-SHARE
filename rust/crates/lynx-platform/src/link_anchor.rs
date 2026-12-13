//! Port of `src/plugin/LinkAnchor.cpp`: the link object that keeps the shared engine in every LYNX plugin binary.
//!
//! The C++ file holds one global `lynxPluginLinkAnchor` function pointer, initialized to
//! `plugexport::makeProcessorAt` and never changed. Because it is the binary's first object and references the engine,
//! the linker lays the engine out the same way in the CLAP, every VST3 and every LV2. Nothing calls it; dead-stripping
//! drops it again. In Rust the same object is [`LinkAnchor`], and [`install`] puts one in a process-wide slot that is
//! written once and lives to the end of the process (the C++ global's lifetime).

use std::ffi::c_void;
use std::sync::OnceLock;

/// The processor a catalog entry makes (opaque to this crate: the JUCE `AudioProcessor` in the C++).
pub type Processor = *mut c_void;

/// `makeProcessorAt`: a catalog index to its processor.
pub type Factory = fn(usize) -> Processor;

/// The link object: a factory and its identity. Copyable, as the C++ pointer is.
#[derive(Clone, Copy, Debug)]
pub struct LinkAnchor {
    factory: Factory,
}

impl LinkAnchor {
    pub const fn new(factory: Factory) -> Self {
        Self { factory }
    }

    /// The processor of catalog entry `index`.
    pub fn make(&self, index: usize) -> Processor {
        (self.factory)(index)
    }

    /// The anchor's identity (the factory's address, as the C++ global's pointer value).
    pub fn identity(&self) -> usize {
        self.factory as *const () as usize
    }

    /// Whether two anchors hold the same factory.
    pub fn same_as(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

static INSTALLED: OnceLock<LinkAnchor> = OnceLock::new();

/// Installs the process-wide anchor. Returns false when one is already there (the C++ global is initialized once).
/// The anchor lives for the rest of the process; it is never removed.
pub fn install(factory: Factory) -> bool {
    INSTALLED.set(LinkAnchor::new(factory)).is_ok()
}

/// The process-wide anchor, if one was installed.
pub fn installed() -> Option<LinkAnchor> {
    INSTALLED.get().copied()
}

/// The processor of catalog entry `index` through the installed anchor.
pub fn make_processor(index: usize) -> Option<Processor> {
    installed().map(|a| a.make(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(index: usize) -> Processor {
        (index + 1) as Processor
    }
    fn two(index: usize) -> Processor {
        (index + 2) as Processor
    }

    #[test]
    fn identity_creation_and_lookup() {
        let a = LinkAnchor::new(one);
        let b = LinkAnchor::new(one);
        let c = LinkAnchor::new(two);
        assert_eq!(a.make(3), 4 as Processor);
        assert!(a.same_as(&b));
        assert!(!a.same_as(&c));
        assert_eq!(a.identity(), b.identity());
        // the process-wide slot is written once
        assert!(install(one));
        assert!(!install(two));
        let found = installed().unwrap();
        assert!(found.same_as(&a));
        assert_eq!(make_processor(9), Some(10 as Processor));
    }
}
