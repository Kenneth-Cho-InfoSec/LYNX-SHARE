//! Port of `src/ui/ImageCaches.h`: the static image caches register how to empty themselves, and a plugin empties all of
//! them when its last instance closes (before the DLL unloads, where releasing a graphics device could hang).

use std::sync::{Mutex, OnceLock};

type Clear = Box<dyn Fn() + Send + Sync>;

fn clears() -> &'static Mutex<Vec<Clear>> {
    static CLEARS: OnceLock<Mutex<Vec<Clear>>> = OnceLock::new();
    CLEARS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Registers a cache's clear function; true, so a cache can register from its static initialiser.
pub fn register_image_cache(clear: impl Fn() + Send + Sync + 'static) -> bool {
    clears().lock().unwrap().push(Box::new(clear));
    true
}

/// Empties every registered cache (message thread).
pub fn clear_image_caches() {
    for clear in clears().lock().unwrap().iter() {
        clear();
    }
}

/// How many caches are registered (tests).
pub fn registered() -> usize {
    clears().lock().unwrap().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn registering_and_clearing() {
        let count = Arc::new(AtomicUsize::new(0));
        let before = registered();
        {
            let count = count.clone();
            assert!(register_image_cache(move || {
                count.fetch_add(1, Ordering::SeqCst);
            }));
        }
        assert_eq!(registered(), before + 1);
        clear_image_caches();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        clear_image_caches();
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}
