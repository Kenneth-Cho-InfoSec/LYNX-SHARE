//! Round 190he (issue #152): the size of the windows LYNX draws for a plugin. FL's 100 % is the
//! plugin's own design size; LYNX opens at FL's size × 1.25 ("Host"). Port of
//! `core/EditorScale.h`.

pub const DEFAULT_PERCENT: i32 = 125; // LYNX's size (FL × 1.25), FL's "Host"; a channel's editorScale 0 means this
pub const MIN_PERCENT: i32 = 40;
pub const MAX_PERCENT: i32 = 400;
pub const MENU_PERCENTS: [i32; 9] = [100, 125, 150, 175, 200, 250, 300, 350, 400]; // FL's items

// The stored value (0 = Host, LYNX's default) as a percentage of FL's size.
pub const fn percent_of(stored: i32) -> i32 {
    if stored <= 0 {
        DEFAULT_PERCENT
    } else if stored < MIN_PERCENT {
        MIN_PERCENT
    } else if stored > MAX_PERCENT {
        MAX_PERCENT
    } else {
        stored
    }
}

// What to store for a chosen percentage (Host is stored as 0, so old projects and untouched
// windows write nothing).
pub const fn stored_for(percent: i32) -> i32 {
    if percent < MIN_PERCENT {
        MIN_PERCENT
    } else if percent > MAX_PERCENT {
        MAX_PERCENT
    } else {
        percent
    }
}

// The factor the window's content is drawn at, against its default size.
pub fn factor_of(stored: i32) -> f64 {
    percent_of(stored) as f64 / DEFAULT_PERCENT as f64
}

// The percentage a window dragged to `width` shows, for content whose default width is
// `default_width`.
pub fn percent_for_width(width: i32, default_width: i32) -> i32 {
    if default_width <= 0 {
        return DEFAULT_PERCENT;
    }
    let p = (width as f64 * DEFAULT_PERCENT as f64 / default_width as f64).round() as i32;
    p.clamp(MIN_PERCENT, MAX_PERCENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    // u190he_scaling_offers_fl_sizes_and_lynx_default_stays_125
    #[test]
    fn scaling_offers_fl_sizes_and_lynx_default_stays_125() {
        // FL's PluginScalingMenu: 100 % … 400 %; LYNX opens at FL's size × 1.25
        assert!(MENU_PERCENTS[0] == 100 && *MENU_PERCENTS.last().unwrap() == 400);
        assert_eq!(percent_of(0), 125); // FL's "Host" (stored 0: nothing written in the project)
        assert_eq!(stored_for(125), 125); // (125 % chosen by hand is not Host: FL ticks one or the other)
        assert_eq!(stored_for(100), 100);
        assert_eq!(percent_of(100), 100);
        // FL's 100 % is smaller than LYNX's default: the window can be made smaller
        assert!(factor_of(100) < 1.0 && (factor_of(100) - 0.8).abs() < 1e-9);
        assert!((factor_of(0) - 1.0).abs() < 1e-9);
        assert!((factor_of(250) - 2.0).abs() < 1e-9);
        // out of range values (a hand-edited project) are held in range
        assert!(percent_of(9000) == MAX_PERCENT && percent_of(5) == MIN_PERCENT);
        assert_eq!(stored_for(-3), MIN_PERCENT);
    }

    // u190he_dragging_the_edge_gives_the_matching_percentage
    #[test]
    fn dragging_the_edge_gives_the_matching_percentage() {
        assert_eq!(percent_for_width(800, 800), 125); // unchanged
        assert_eq!(percent_for_width(640, 800), 100); // FL's own size
        assert_eq!(percent_for_width(1600, 800), 250);
        assert_eq!(percent_for_width(10, 800), MIN_PERCENT);
        assert_eq!(percent_for_width(100000, 800), MAX_PERCENT);
        assert_eq!(percent_for_width(500, 0), DEFAULT_PERCENT); // (no page yet)
    }
}
