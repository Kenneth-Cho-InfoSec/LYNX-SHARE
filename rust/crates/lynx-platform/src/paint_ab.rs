//! Port of the switches of `src/ui/PaintAB.h`: LYNX_PAINT_SAVINGS, LYNX_PAINT_CACHE and LYNX_PAINT_TILES, unset or
//! anything but "0" meaning on (the caches are the default; the variables are diagnostics).

use std::sync::OnceLock;

fn from_env(var: &str) -> bool {
    std::env::var_os(var).is_none_or(|v| v != "0")
}

/// The views paint and repaint with round 190ge's savings.
pub fn paint_savings() -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| from_env("LYNX_PAINT_SAVINGS"))
}

/// The paint caches are on.
pub fn paint_cache() -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| from_env("LYNX_PAINT_CACHE"))
}

/// The shape tiles are on (only with the caches).
pub fn paint_tiles() -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| paint_cache() && from_env("LYNX_PAINT_TILES"))
}

/// The value of LYNX_PAINT_SAVINGS as text.
pub fn paint_savings_of(value: Option<&str>) -> bool {
    value != Some("0")
}

pub fn paint_cache_of(value: Option<&str>) -> bool {
    value != Some("0")
}

pub fn paint_tiles_of(cache: bool, value: Option<&str>) -> bool {
    cache && value != Some("0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches() {
        assert!(paint_savings_of(None) && paint_savings_of(Some("1")) && !paint_savings_of(Some("0")));
        assert!(paint_cache_of(None) && !paint_cache_of(Some("0")));
        assert!(paint_tiles_of(true, None) && paint_tiles_of(true, Some("1")) && !paint_tiles_of(true, Some("0")));
        assert!(!paint_tiles_of(false, None));
        // the process-wide reads agree with each other
        assert_eq!(paint_tiles(), paint_cache() && paint_tiles_of(true, std::env::var("LYNX_PAINT_TILES").ok().as_deref()));
        let _ = (paint_savings(), paint_cache());
    }
}
