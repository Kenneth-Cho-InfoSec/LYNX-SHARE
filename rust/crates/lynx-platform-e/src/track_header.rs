//! Port of `src/core/TrackHeaderLayout.h` (round 190ss): which controls a linked Playlist track
//! header shows (M, S, record arm, volume, pan, the I/O column) and what a wider or taller header
//! does with its room. No JUCE; the header widget's drawing stays in the host.
//!
//! Tests from `tests/Custom190ssTests.inc` (`custom190ss_track_header_elements_and_room`).

use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Mute,
    Solo,
    Arm,
    Volume,
    Pan,
    Io,
}

pub const ELEMENT_COUNT: usize = 6;

const ELEMENTS: [Element; ELEMENT_COUNT] =
    [Element::Mute, Element::Solo, Element::Arm, Element::Volume, Element::Pan, Element::Io];

const IDS: [&str; ELEMENT_COUNT] = ["mute", "solo", "arm", "volume", "pan", "io"];
const NAMES: [&str; ELEMENT_COUNT] = [
    "Mute",
    "Solo",
    "Record arm and input (audio tracks)",
    "Volume",
    "Pan",
    "I/O: input, output and sends (where the header has the room)",
];

pub fn element_id(e: Element) -> &'static str {
    IDS[e as usize]
}

pub fn element_name(e: Element) -> &'static str {
    NAMES[e as usize]
}

fn element_from_id(id: &str) -> Option<Element> {
    ELEMENTS.iter().copied().find(|&e| element_id(e) == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub shown: [bool; ELEMENT_COUNT],
    /// The volume as a small knob beside the pan knob on the first row, else the fader under it.
    pub volume_knob: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self { shown: [true; ELEMENT_COUNT], volume_knob: false }
    }
}

impl Layout {
    pub fn is_shown(&self, e: Element) -> bool {
        self.shown[e as usize]
    }

    pub fn set_shown(&mut self, e: Element, on: bool) {
        self.shown[e as usize] = on;
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `hide=io,pan;volume=knob` (empty for the default).
    pub fn to_string(&self) -> String {
        let mut hidden = String::new();
        for (i, e) in ELEMENTS.iter().enumerate() {
            if !self.shown[i] {
                if !hidden.is_empty() {
                    hidden.push(',');
                }
                hidden.push_str(element_id(*e));
            }
        }
        let mut s = String::new();
        if !hidden.is_empty() {
            s = format!("hide={hidden}");
        }
        if self.volume_knob {
            if !s.is_empty() {
                s.push(';');
            }
            s.push_str("volume=knob");
        }
        s
    }

    pub fn from_string(text: &str) -> Self {
        let mut l = Self::default();
        for part in text.split(';') {
            if let Some(list) = part.strip_prefix("hide=") {
                for id in list.split(',') {
                    if let Some(e) = element_from_id(id) {
                        l.shown[e as usize] = false;
                    }
                }
            } else if part == "volume=knob" {
                l.volume_knob = true;
            }
        }
        l
    }
}

/// The C++ `current()` global: one layout for the app. Rust has no `Layout&`, so callers take the
/// guard (or use the snapshot / setter).
pub fn current() -> MutexGuard<'static, Layout> {
    static CURRENT: OnceLock<Mutex<Layout>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(Layout::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn current_snapshot() -> Layout {
    *current()
}

pub fn set_current(l: Layout) {
    *current() = l;
}

// --- the room -----------------------------------------------------------------------------------

/// REAPER's TCP fader stops growing; a longer bar gains nothing (issue #300).
pub const FADER_MAX: i32 = 150;
/// The I/O column's least width ("Out: Master" in the caption font, with its margins).
pub const IO_MIN: i32 = 96;
pub const IO_MAX: i32 = 220;
/// The linked headers' small knobs (the pan knob's size).
pub const KNOB: i32 = 14;

/// The second row of a linked header, from x `left` to x `right` (left of the inserts column and
/// the selection strip): the fader, the pan knob 6 px after it, then (when shown and there is room)
/// the I/O column 10 px after the knob.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Body {
    /// 0: no fader (hidden, or the knob).
    pub fader_x: i32,
    pub fader_width: i32,
    /// -1: no pan knob on this row.
    pub pan_x: i32,
    /// 0: no I/O column.
    pub io_x: i32,
    pub io_width: i32,
}

pub fn body(l: &Layout, left: i32, right: i32) -> Body {
    body_capped(l, left, right, FADER_MAX)
}

pub fn body_capped(l: &Layout, left: i32, right: i32, cap: i32) -> Body {
    let mut b = Body { pan_x: -1, ..Default::default() };
    let room = right - left;
    let mut x = left;
    let fader = l.is_shown(Element::Volume) && !l.volume_knob;
    let pan = l.is_shown(Element::Pan) && !l.volume_knob; // (with the knob, volume and pan sit on the first row)
    let tail = if pan { 6 + KNOB + 6 } else { 6 }; // what follows the fader (the pan knob and its gaps)
    if fader {
        b.fader_x = x;
        // today's bar: the whole room left of the knob; now never past FADER_MAX
        b.fader_width = 20.max(cap.min(room - tail));
        x += b.fader_width;
    }
    if pan {
        b.pan_x = x + 6;
        x = b.pan_x + KNOB;
    }
    if l.is_shown(Element::Io) {
        let io_x = if fader || pan { x + 10 } else { x };
        let width = IO_MAX.min(right - 4 - io_x);
        if width >= IO_MIN {
            b.io_x = io_x;
            b.io_width = width;
        }
    }
    b
}

/// The I/O column's rows for a track of `rows` text rows of room: the input (audio tracks), the
/// output, then the sends, as many as fit. `more`: the last row says "+N more".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IoRows {
    pub input: bool,
    pub sends: i32,
    pub more: bool,
}

pub fn io_rows(rows: i32, has_input: bool, send_count: i32) -> IoRows {
    let mut r = IoRows::default();
    if rows <= 0 {
        return r;
    }
    let mut left = rows - 1; // (the output's row)
    if has_input && left > 0 {
        r.input = true;
        left -= 1;
    }
    if send_count <= left {
        r.sends = send_count;
    } else {
        r.sends = 0.max(left - 1);
        r.more = true;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom190ss_track_header_elements_and_room() {
        let mut l = Layout::default();
        assert!(l.is_default() && l.to_string().is_empty() && Layout::from_string("") == l);
        l.set_shown(Element::Io, false);
        l.set_shown(Element::Solo, false);
        l.volume_knob = true;
        assert_eq!(l.to_string(), "hide=solo,io;volume=knob");
        assert_eq!(Layout::from_string(&l.to_string()), l);
        assert!(Layout::from_string("hide=bogus,pan;volume=fader").is_shown(Element::Mute));
        assert!(!Layout::from_string("hide=bogus,pan").is_shown(Element::Pan));

        // the linked header's own width (152 px, inserts column 104): the bar as before 0.1.33
        let d = Layout::default();
        let mut b = body(&d, 11, 152 - 9);
        assert_eq!(b.fader_x, 11);
        assert_eq!(b.fader_width, 143 - 11 - 26);
        assert_eq!(b.pan_x, 11 + b.fader_width + 6);
        assert_eq!(b.io_width, 0);
        // a header made 300 px wider: the fader stops at 150, the room shows the I/O column
        b = body(&d, 11, 443);
        assert_eq!(b.fader_width, FADER_MAX);
        assert!(b.io_width >= IO_MIN);
        assert_eq!(b.io_x, b.pan_x + KNOB + 10);
        assert!(b.io_x + b.io_width <= 443 - 4);
        // ... unless the extra is off (the cap at the whole room, no I/O): as before
        let mut no_io = d;
        no_io.set_shown(Element::Io, false);
        b = body_capped(&no_io, 11, 443, 1 << 20);
        assert_eq!(b.fader_width, 443 - 11 - 26);
        assert_eq!(b.io_width, 0);
        // with the knob, the second row holds only the I/O column
        let k = Layout { volume_knob: true, ..Default::default() };
        b = body(&k, 11, 443);
        assert_eq!(b.fader_width, 0);
        assert!(b.pan_x < 0);
        assert_eq!(b.io_x, 11);
        assert_eq!(b.io_width, IO_MAX);
        // no volume: the pan knob first
        let mut nv = Layout::default();
        nv.set_shown(Element::Volume, false);
        b = body(&nv, 11, 143);
        assert_eq!(b.fader_width, 0);
        assert_eq!(b.pan_x, 17);

        // the I/O rows: input (audio tracks), output, sends; "+N more" when they don't fit
        let r = io_rows(1, true, 3);
        assert!(!r.input && r.sends == 0 && r.more);
        let r = io_rows(5, true, 2);
        assert!(r.input && r.sends == 2 && !r.more);
        let r = io_rows(3, false, 5);
        assert!(!r.input && r.sends == 1 && r.more);
    }

    #[test]
    fn current_round_trips() {
        let saved = current_snapshot();
        let mut l = Layout::default();
        l.set_shown(Element::Arm, false);
        set_current(l);
        assert_eq!(current_snapshot(), l);
        set_current(saved);
    }
}
