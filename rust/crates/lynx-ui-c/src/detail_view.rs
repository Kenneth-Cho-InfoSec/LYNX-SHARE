//! Slice of `src/ui/DetailView.cpp`: the dock height law, the Clip/Device page switch, the Clip
//! page's Notes/Envelopes/MPE tab precedence, and the device drag description. The views stay host glue.

pub const PREFERRED_HEIGHT: i32 = 228;
pub const MIN_HEIGHT: i32 = 140;
pub const EDGE_HEIGHT: i32 = 5;
pub const STRIP_HEIGHT: i32 = 22;

/// The height the owner gives the Detail View out of `available` px: the dock keeps at least half
/// for the grid and Playlist (and never below `MIN_HEIGHT` unless the space itself is smaller).
pub fn height_for(available: i32, preferred: i32) -> i32 {
    let lo = MIN_HEIGHT.min(available / 2);
    let hi = MIN_HEIGHT.max(available * 6 / 10);
    preferred.clamp(lo, hi)
}

/// Which page the Detail View shows (Shift+Tab switches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailPage {
    Clip,
    Devices,
}

impl DetailPage {
    pub fn toggled(self) -> DetailPage {
        match self {
            DetailPage::Clip => DetailPage::Devices,
            DetailPage::Devices => DetailPage::Clip,
        }
    }
}

/// The Clip page's tab for a pattern clip. Envelopes wins when both are set; otherwise MPE; else Notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipTab {
    Notes,
    Envelopes,
    Mpe,
}

pub fn clip_tab(envelopes: bool, mpe: bool) -> ClipTab {
    if envelopes {
        ClipTab::Envelopes
    } else if mpe {
        ClipTab::Mpe
    } else {
        ClipTab::Notes
    }
}

/// Setting the tabs: choosing MPE clears Envelopes; choosing Envelopes leaves the MPE flag but it
/// loses (the stored pair `(envelopes, mpe)` as `showTab` writes it).
pub fn clip_tab_settings(tab: ClipTab) -> (bool, bool) {
    match tab {
        ClipTab::Notes => (false, false),
        ClipTab::Envelopes => (true, false),
        ClipTab::Mpe => (false, true),
    }
}

pub const DEVICE_DRAG_TAG: &str = "lynx-device";

/// A device card's drag description: `lynx-device|insert|slot`.
pub fn device_drag_description(insert: i32, slot: i32) -> String {
    format!("{DEVICE_DRAG_TAG}|{insert}|{slot}")
}

/// Parses a device drag description into (insert, slot); both must be >= 0.
pub fn parse_device_drag(description: &str) -> Option<(i32, i32)> {
    let parts: Vec<&str> = description.split('|').collect();
    if parts.len() != 3 || parts[0] != DEVICE_DRAG_TAG {
        return None;
    }
    let insert = parts[1].parse::<i32>().ok()?;
    let slot = parts[2].parse::<i32>().ok()?;
    if insert < 0 || slot < 0 {
        return None;
    }
    Some((insert, slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_height_keeps_half_for_the_grid() {
        // preferred 228: clamped between min(140, avail/2) and max(140, 60% of avail)
        assert_eq!(height_for(1000, PREFERRED_HEIGHT), 228);
        assert_eq!(height_for(300, PREFERRED_HEIGHT), 180, "60% of 300");
        assert_eq!(height_for(240, PREFERRED_HEIGHT), 144, "60% of 240 (above the 140 floor)");
        assert_eq!(height_for(200, PREFERRED_HEIGHT), 140);
        assert_eq!(height_for(100, PREFERRED_HEIGHT), 140, "the 140 floor still wins below it (DetailView.cpp jlimit)");
        assert_eq!(height_for(1000, 900), 600, "a taller preference stops at 60%");
    }

    #[test]
    fn pages_and_clip_tabs() {
        assert_eq!(DetailPage::Clip.toggled(), DetailPage::Devices);
        assert_eq!(DetailPage::Devices.toggled().toggled(), DetailPage::Devices);
        assert_eq!(clip_tab(true, true), ClipTab::Envelopes, "envelopes wins over MPE");
        assert_eq!(clip_tab(false, true), ClipTab::Mpe);
        assert_eq!(clip_tab(false, false), ClipTab::Notes);
        assert_eq!(clip_tab(true, false), ClipTab::Envelopes);
        for tab in [ClipTab::Notes, ClipTab::Envelopes, ClipTab::Mpe] {
            let (e, m) = clip_tab_settings(tab);
            assert_eq!(clip_tab(e, m), tab);
        }
    }

    #[test]
    fn device_drag_round_trip() {
        assert_eq!(device_drag_description(3, 1), "lynx-device|3|1");
        assert_eq!(parse_device_drag("lynx-device|3|1"), Some((3, 1)));
        assert_eq!(parse_device_drag("lynx-device|3"), None);
        assert_eq!(parse_device_drag("lynx-device|-1|1"), None);
        assert_eq!(parse_device_drag("lynx-grid-clip|3|1"), None);
    }
}
