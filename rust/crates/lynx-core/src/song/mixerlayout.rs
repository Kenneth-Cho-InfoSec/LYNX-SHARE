//! FL Studio's "Mixer layout" choices (issue #52, REA round 168h): the drop-down in the Mixer's title bar.
//! Port of `core/MixerLayout.h`.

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

pub const LAYOUT_COUNT: i32 = 8;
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
        (self as i32) <= 2
    }

    pub fn is_alt(self) -> bool {
        matches!(self, Layout::CompactAlt | Layout::WideAlt)
    }

    // a separator follows this item in the drop-down (FL: after Compact alt and Wide alt)
    pub fn separator_after(self) -> bool {
        self.is_alt()
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Layout::Compact,
            1 => Layout::Compact2,
            2 => Layout::CompactAlt,
            3 => Layout::Wide,
            4 => Layout::Wide2,
            5 => Layout::Wide3,
            6 => Layout::WideAlt,
            7 => Layout::ExtraLarge,
            _ => DEFAULT_LAYOUT,
        }
    }

    pub fn parse(text: &str) -> Self {
        if text.is_empty() || !text.bytes().all(|b| b == b' ' || b.is_ascii_digit()) {
            return DEFAULT_LAYOUT;
        }
        let trimmed = text.trim();
        match trimmed.parse::<i32>() {
            Ok(n) => Self::from_index(n),
            Err(_) => DEFAULT_LAYOUT,
        }
    }
}

fn round_half_even(v: f64) -> i32 {
    // Rust's round_ties_even matches nearbyint with default rounding mode.
    v.round_ties_even() as i32
}

// FL's strip width in pixels at UI scale `scale` (1 = 100 %), FUN_01280570.
pub fn fl_strip_width(l: Layout, scale: f32) -> i32 {
    let m = l as i32;
    let wide3_or_xl = m == 5 || m == 7;
    let scale = scale as f64;
    let base = (round_half_even((20.0 + if wide3_or_xl { 2.0 } else { 0.0 }) * scale - 0.4999999701976776) + 1) & !1;
    if l.is_compact() {
        return base + if m == 1 { 2 } else { 0 };
    }
    let extra = 1
        + if m == 3 || m == 6 { 1 } else { 0 }
        + if wide3_or_xl { 1 } else { 0 }
        + if m == 7 { 8 } else { 0 };
    base * 2 + round_half_even(extra as f64 * scale - 0.4999999701976776) * 2
}

// How LYNX draws a layout (LYNX skin on FL's widths).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        name_low: l.is_alt(),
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
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_names_and_flags() {
        assert_eq!(Layout::Wide.name(), "Wide");
        assert!(Layout::Compact.is_compact());
        assert!(!Layout::Wide.is_compact());
        assert!(Layout::CompactAlt.is_alt());
        assert!(Layout::WideAlt.separator_after());
        assert!(!Layout::Wide.separator_after());
        assert_eq!(Layout::from_index(3), Layout::Wide);
        assert_eq!(Layout::from_index(99), Layout::Wide);
        assert_eq!(Layout::parse("5"), Layout::Wide3);
        assert_eq!(Layout::parse(""), Layout::Wide);
        assert_eq!(Layout::parse("abc"), Layout::Wide);
    }

    // FL's strip widths at 100 % (FUN_01280570, doc comment in MixerLayout.h).
    #[test]
    fn fl_strip_widths_at_100_percent() {
        assert_eq!(fl_strip_width(Layout::Compact, 1.0), 20);
        assert_eq!(fl_strip_width(Layout::Compact2, 1.0), 22);
        assert_eq!(fl_strip_width(Layout::CompactAlt, 1.0), 20);
        assert_eq!(fl_strip_width(Layout::Wide, 1.0), 44);
        assert_eq!(fl_strip_width(Layout::Wide2, 1.0), 42);
        assert_eq!(fl_strip_width(Layout::Wide3, 1.0), 48);
        assert_eq!(fl_strip_width(Layout::WideAlt, 1.0), 44);
        assert_eq!(fl_strip_width(Layout::ExtraLarge, 1.0), 64);
    }

    #[test]
    fn spec_reflects_layout() {
        let w = spec_of(Layout::Wide);
        assert_eq!(w.strip_width, 44);
        assert!(w.stereo_knob);
        assert!(w.db_readout);
        assert!(!w.name_low);
        let a = spec_of(Layout::WideAlt);
        assert!(a.name_low);
        let c = spec_of(Layout::Compact);
        assert!(!c.stereo_knob);
        assert!(!c.db_readout);
        assert_eq!(c.meter_width, 3);
        let xl = spec_of(Layout::ExtraLarge);
        assert!(!xl.vertical_name);
        assert!(!xl.stacked_knobs);
    }
}
