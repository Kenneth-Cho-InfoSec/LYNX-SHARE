//! Port of `src/core/MixerLayout.h`: FL's Mixer layout choices, their names and order, and the strip width formula.

/// FL's Mixer layouts, in the drop-down's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Compact,
    Compact2,
    CompactAlt,
    Wide,
    Wide2,
    Wide3,
    WideAlt,
    ExtraLarge,
}

pub const LAYOUTS: [Layout; 8] = [
    Layout::Compact,
    Layout::Compact2,
    Layout::CompactAlt,
    Layout::Wide,
    Layout::Wide2,
    Layout::Wide3,
    Layout::WideAlt,
    Layout::ExtraLarge,
];
pub const LAYOUT_COUNT: usize = 8;
pub const DEFAULT_LAYOUT: Layout = Layout::Wide;

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Compact => "Compact",
            Layout::Compact2 => "Compact 2",
            Layout::CompactAlt => "Compact alt",
            Layout::Wide => "Wide",
            Layout::Wide2 => "Wide 2",
            Layout::Wide3 => "Wide 3",
            Layout::WideAlt => "Wide alt",
            Layout::ExtraLarge => "Extra large",
        }
    }

    pub fn is_compact(self) -> bool {
        self as usize <= 2
    }

    pub fn is_alt(self) -> bool {
        matches!(self, Layout::CompactAlt | Layout::WideAlt)
    }

    /// A separator follows this item in the drop-down.
    pub fn separator_after(self) -> bool {
        self.is_alt()
    }

    /// FL's index (ui-options.txt "mixerLayout"); out of range -> Wide.
    pub fn from_index(index: i32) -> Layout {
        if (0..LAYOUT_COUNT as i32).contains(&index) { LAYOUTS[index as usize] } else { DEFAULT_LAYOUT }
    }

    /// The saved text; anything but digits and spaces -> Wide.
    pub fn parse(text: &str) -> Layout {
        if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || c == ' ') {
            return DEFAULT_LAYOUT;
        }
        Layout::from_index(text.trim().parse().unwrap_or(3))
    }
}

/// FL's strip width in px at UI scale `scale` (1 = 100 %), FUN_01280570. Delphi's Round is half to even.
pub fn fl_strip_width(l: Layout, scale: f32) -> i32 {
    let m = l as i32;
    let round = |v: f64| v.round_ties_even() as i32;
    let wide3_or_xl = m == 5 || m == 7;
    let base = (round((20 + if wide3_or_xl { 2 } else { 0 }) as f64 * scale as f64 - 0.4999999701976776) + 1) & !1;
    if l.is_compact() {
        return base + if m == 1 { 2 } else { 0 };
    }
    let extra = 1 + if m == 3 || m == 6 { 1 } else { 0 } + if wide3_or_xl { 1 } else { 0 } + if m == 7 { 8 } else { 0 };
    base * 2 + round(extra as f64 * scale as f64 - 0.4999999701976776) * 2
}

/// How LYNX draws a layout (LYNX skin on FL's widths).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub strip_width: i32,
    pub gap: i32,
    pub master_width: i32,
    pub vertical_name: bool,
    pub name_low: bool,
    pub stereo_knob: bool,
    pub stacked_knobs: bool,
    pub knob_size: i32,
    pub solo_button: bool,
    pub db_readout: bool,
    pub fx_badge: bool,
    pub meter_width: i32,
}

pub fn spec_of(l: Layout) -> Spec {
    let mut s = Spec {
        strip_width: fl_strip_width(l, 1.0),
        gap: 4,
        master_width: 72,
        vertical_name: true,
        name_low: false,
        stereo_knob: true,
        stacked_knobs: true,
        knob_size: 24,
        solo_button: true,
        db_readout: true,
        fx_badge: true,
        meter_width: 6,
    };
    match l {
        Layout::Compact | Layout::Compact2 | Layout::CompactAlt => {
            s.gap = 2;
            s.master_width = 48;
            s.stereo_knob = false;
            s.knob_size = if l == Layout::Compact2 { 18 } else { 16 };
            s.db_readout = false;
            s.fx_badge = false;
            s.meter_width = 3;
        }
        Layout::Wide | Layout::WideAlt | Layout::Wide2 | Layout::Wide3 => {
            s.master_width = s.strip_width + 28;
            s.knob_size = if l == Layout::Wide3 { 26 } else { 24 };
            s.meter_width = if l == Layout::Wide2 { 4 } else { 5 };
        }
        Layout::ExtraLarge => {
            s.master_width = s.strip_width + 28;
            s.vertical_name = false;
            s.stacked_knobs = false;
            s.knob_size = 26;
        }
    }
    s.name_low = l.is_alt();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Mixer168hTests.inc
    #[test]
    fn mixer168h_layouts() {
        // FL's drop-down (TFXForm.FXViewModeSelect): its items in order, FL's FXViewMode index = the position
        let names = ["Compact", "Compact 2", "Compact alt", "Wide", "Wide 2", "Wide 3", "Wide alt", "Extra large"];
        for (i, want) in names.iter().enumerate() {
            assert_eq!(LAYOUTS[i].name(), *want);
        }
        assert_eq!(DEFAULT_LAYOUT, Layout::Wide);
        assert!(Layout::Compact.is_compact() && Layout::CompactAlt.is_compact() && !Layout::Wide.is_compact());
        assert!(Layout::CompactAlt.is_alt() && Layout::WideAlt.is_alt() && !Layout::Wide3.is_alt());
        assert!(Layout::CompactAlt.separator_after() && Layout::WideAlt.separator_after() && !Layout::Wide3.separator_after());
        assert_eq!(Layout::from_index(-1), Layout::Wide);
        assert_eq!(Layout::from_index(0), Layout::Compact);
        assert_eq!(Layout::from_index(7), Layout::ExtraLarge);
        assert_eq!(Layout::from_index(8), Layout::Wide);
        assert_eq!(Layout::parse("3"), Layout::Wide);
        assert_eq!(Layout::parse("0"), Layout::Compact);
        assert_eq!(Layout::parse("7"), Layout::ExtraLarge);
        assert_eq!(Layout::parse(" 4 "), Layout::Wide2);
        assert_eq!(Layout::parse(" 7 "), Layout::ExtraLarge);
        assert_eq!(Layout::parse("8"), Layout::Wide);
        assert_eq!(Layout::parse("-1"), Layout::Wide);
        assert_eq!(Layout::parse("abc"), Layout::Wide);
        assert_eq!(Layout::parse(""), Layout::Wide);
        assert_eq!(Layout::parse("99"), Layout::Wide);
        let at100 = [20, 22, 20, 44, 42, 48, 44, 64];
        for (i, want) in at100.iter().enumerate() {
            assert_eq!(fl_strip_width(LAYOUTS[i], 1.0), *want, "{i}");
        }
        assert_eq!(fl_strip_width(Layout::Wide, 1.25), 56);
        assert_eq!(fl_strip_width(Layout::Compact, 1.25), 26);
        assert_eq!(fl_strip_width(Layout::ExtraLarge, 2.0), 128);
        for l in LAYOUTS {
            let s = spec_of(l);
            assert_eq!(s.strip_width, fl_strip_width(l, 1.0));
            assert_eq!(s.vertical_name, l != Layout::ExtraLarge);
            assert_eq!(s.name_low, l.is_alt());
            assert!(s.master_width > s.strip_width && s.strip_width - s.gap >= 18);
            assert!(s.knob_size <= s.strip_width - s.gap);
            assert!(2 * s.meter_width + 2 < s.strip_width - s.gap);
        }
        assert!(!spec_of(Layout::Compact).stereo_knob && !spec_of(Layout::Compact).db_readout && spec_of(Layout::Wide).stereo_knob);
        assert!(!spec_of(Layout::ExtraLarge).vertical_name && spec_of(Layout::ExtraLarge).stacked_knobs == false);
        assert_eq!(Layout::Wide.name(), "Wide");
    }
}
