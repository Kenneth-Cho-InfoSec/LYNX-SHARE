//! Pure logic of `src/ui/TrackerComponent.cpp`: the toolbar / grid constants, a channel's colour,
//! the digit count of a number, a field's hint name, the cell geometry (field positions, placeholder
//! texts, column and track widths) and hit testing. The JUCE widget, painting and engine edits stay
//! in the host.
//!
//! No `*.inc` file tests these helpers directly (the Tracker tests cover `core/TrackerGrid.{h,cpp}`,
//! already ported in `lynx-core`), so the tests below follow the numbers and branches in the source.

use lynx_core::notenames;
use lynx_core::song::trackergrid::{Field, FieldSlot};

pub const TOOLBAR_HEIGHT: i32 = 34;
pub const HINT_HEIGHT: i32 = 38;
pub const HEADER_HEIGHT: i32 = 42;
pub const SIDE_PANEL_WIDTH: i32 = 300;
pub const SCROLL_BAR_SIZE: i32 = 12;

/// A channel's colour when the song gives it none, by channel number.
pub const CHANNEL_PALETTE: [u32; 8] =
    [0xffe5_383b, 0xfff5_a742, 0xff4c_c9c0, 0xff6e_a8fe, 0xff9d_7cf0, 0xff3d_dc84, 0xffe8_6fb0, 0xffc5_c9d1];

/// The channel's own colour, else the palette entry for its number (`std::max(0, channel) % 8`).
pub fn channel_colour(channel: i32, own_colour: u32, channel_count: usize) -> u32 {
    if channel >= 0 && (channel as usize) < channel_count && own_colour != 0 {
        return own_colour;
    }
    CHANNEL_PALETTE[channel.max(0) as usize % CHANNEL_PALETTE.len()]
}

/// The digits `decimalDigits` counts: 1 for anything below 10 (negative values too).
pub fn decimal_digits(mut v: i64) -> i32 {
    let mut d = 1;
    while v >= 10 {
        v /= 10;
        d += 1;
    }
    d
}

/// The hint bar's text for a field.
pub fn field_name(f: Field) -> &'static str {
    match f {
        Field::Note => "Note",
        Field::Ins => "Ins",
        Field::Vol => "Vol",
        Field::Pan => "Pan",
        Field::Dly => "Dly",
        Field::FxLetter | Field::FxValue => "Fx",
    }
}

/// The row height for a font: its height plus 4 px, rounded up.
pub fn row_height(font_height: f32) -> i32 {
    (font_height + 4.0).ceil() as i32
}

/// The width of the row-number column: `ceil(cw * max(3, (hex ? 1 : 0) + digits(rows))) + 12`.
pub fn number_width(cw: f32, hex: bool, rows: i64) -> i32 {
    let digits = (hex as i32) + decimal_digits(rows.max(1));
    (cw * digits.max(3) as f32).ceil() as i32 + 12
}

/// The widest note name (in bytes, as the C++ `std::string::size`) plus one, at least 3.
pub fn note_chars() -> i32 {
    let mut chars = 3;
    for k in 0..12 {
        chars = chars.max(notenames::pitch_name_current(k).len() as i32 + 1);
    }
    chars
}

/// The instrument field's characters: 3 decimal, or in hex the digits of the channel count.
pub fn ins_chars(hex: bool, channel_count: usize) -> i32 {
    if !hex {
        return 3;
    }
    2.max(((channel_count as f64 + 1.0).ln() / 16.0f64.ln()).ceil() as i32)
}

/// The volume and pan fields' characters.
pub fn value_chars(hex: bool) -> i32 {
    if hex { 2 } else { 3 }
}

/// The delay field's characters.
pub fn dly_chars(hex: bool, delay_digits: i32, row_ticks: i64) -> i32 {
    if hex { delay_digits } else { 2.max(decimal_digits(row_ticks - 1)) }
}

/// The effect value's characters.
pub fn fx_chars(hex: bool, delay_digits: i32, row_ticks: i64) -> i32 {
    if hex { delay_digits } else { 3.max(decimal_digits(row_ticks - 1)) }
}

/// The characters of each field kind in a tracker column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharWidths {
    pub note: i32,
    pub ins: i32,
    pub value: i32,
    pub dly: i32,
    pub fx: i32,
}

impl CharWidths {
    pub fn for_layout(hex: bool, row_ticks: i64, delay_digits: i32, channel_count: usize) -> Self {
        Self {
            note: note_chars(),
            ins: ins_chars(hex, channel_count),
            value: value_chars(hex),
            dly: dly_chars(hex, delay_digits, row_ticks),
            fx: fx_chars(hex, delay_digits, row_ticks),
        }
    }

    pub fn of(self, f: Field) -> i32 {
        match f {
            Field::Note => self.note,
            Field::Ins => self.ins,
            Field::Dly => self.dly,
            Field::FxLetter => 1,
            Field::FxValue => self.fx,
            Field::Vol | Field::Pan => self.value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldGeom {
    pub field: Field,
    pub fx_slot: i32,
    pub x: i32,
    pub width: i32,
    pub chars: i32,
    /// In characters from the column's start.
    pub offset: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnGeom {
    pub x: i32,
    pub width: i32,
    pub fields: Vec<FieldGeom>,
    /// An empty cell and a sustained one drawn as one text each.
    pub empty_text: String,
    pub sustain_text: String,
    /// Per field: its dots / dashes.
    pub placeholders: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackGeom {
    pub x: i32,
    pub width: i32,
    pub columns: Vec<ColumnGeom>,
}

fn repeat(s: &str, n: i32) -> String {
    s.repeat(n.max(0) as usize)
}

/// One note column at `cx`: its fields, placeholder texts and width (`ceil(cw * offset)`).
pub fn column_geometry(cx: i32, fields: &[FieldSlot], cw: f32, widths: CharWidths) -> ColumnGeom {
    let mut cg = ColumnGeom {
        x: cx,
        width: 0,
        fields: Vec::new(),
        empty_text: String::new(),
        sustain_text: String::new(),
        placeholders: Vec::new(),
    };
    let mut offset = 0; // in characters
    for f in fields {
        let chars = widths.of(f.field);
        let fg = FieldGeom {
            field: f.field,
            fx_slot: f.fx_slot,
            chars,
            x: cx + (cw * offset as f32).round() as i32,
            offset,
            width: (cw * chars as f32).ceil() as i32,
        };
        let dots = repeat(if f.field == Field::Note { "-" } else { "." }, chars);
        cg.placeholders.push(dots.clone());
        cg.empty_text.push_str(&dots);
        if f.field == Field::Note {
            cg.sustain_text.push_str(&repeat(" ", chars));
        } else {
            cg.sustain_text.push_str(&dots);
        }
        // the fx letter sits right against its value; other fields have a space between them
        let gap = if f.field == Field::FxLetter { 0 } else { 1 };
        offset += chars + gap;
        if gap > 0 {
            cg.empty_text.push(' ');
            cg.sustain_text.push(' ');
        }
        cg.fields.push(fg);
    }
    cg.empty_text = cg.empty_text.trim_end().to_string();
    cg.sustain_text = cg.sustain_text.trim_end().to_string();
    cg.width = (cw * offset as f32).ceil() as i32;
    cg
}

/// A track at `x`: its note columns (`cx` starts 6 px in, each followed by one character width) and
/// its width, `max(content + 4, min(name + (group ? 70 : 0), 240))`.
pub fn track_geometry(
    x: i32,
    note_columns: i32,
    fields: &[FieldSlot],
    cw: f32,
    widths: CharWidths,
    name_width: i32,
    group: bool,
) -> TrackGeom {
    let mut tg = TrackGeom { x, width: 0, columns: Vec::new() };
    let mut cx = x + 6;
    for _ in 0..note_columns.max(0) {
        let cg = column_geometry(cx, fields, cw, widths);
        cx += cg.width + cw as i32;
        tg.columns.push(cg);
    }
    tg.width = (cx - x + 4).max((name_width + if group { 70 } else { 0 }).min(240));
    tg
}

/// The visible rows of a rows area, at least one.
pub fn visible_rows(rows_area_height: i32, row_height: i32) -> i32 {
    1.max(rows_area_height / 1.max(row_height))
}

/// A row's rectangle: `(x, y, w, h)` in the rows area's coordinates.
pub fn row_rect(area: (i32, i32, i32, i32), row: i64, first_row: i64, row_height: i32) -> (i32, i32, i32, i32) {
    (area.0, area.1 + (row - first_row) as i32 * row_height, area.2, row_height)
}

/// What a mouse position in the grid names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub header: bool,
    pub cell: bool,
    pub track: i32,
    pub column: i32,
    pub field: Field,
    pub fx_slot: i32,
    pub row: i64,
    pub mute: bool,
    pub solo: bool,
}

impl Default for Hit {
    fn default() -> Self {
        Self { header: false, cell: false, track: -1, column: 0, field: Field::Note, fx_slot: 0, row: -1, mute: false, solo: false }
    }
}

/// The grid's view state that `hitAt` reads.
#[derive(Clone, Copy, Debug)]
pub struct GridView {
    pub grid: (i32, i32, i32, i32),
    pub rows_y: i32,
    pub header_height: i32,
    pub scroll_x: i32,
    pub first_row: i64,
    pub row_height: i32,
}

fn contains(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

/// `TrackerComponent::Impl::hitAt`: the track under the mouse, its header's mute / solo buttons, or
/// the cell's row and nearest field.
pub fn hit_at(view: &GridView, geom: &[TrackGeom], px: i32, py: i32) -> Hit {
    let mut h = Hit::default();
    if !contains(view.grid, px, py) {
        return h;
    }
    let x = px - view.grid.0 + view.scroll_x;
    for (t, tg) in geom.iter().enumerate() {
        if x < tg.x || x >= tg.x + tg.width {
            continue;
        }
        h.track = t as i32;
        if py < view.grid.1 + view.header_height {
            h.header = true;
            let right = view.grid.0 + tg.x + tg.width - view.scroll_x;
            h.solo = py < view.grid.1 + 22 && px >= right - 20;
            h.mute = py < view.grid.1 + 22 && px >= right - 40 && px < right - 20;
            return h;
        }
        h.cell = true;
        h.row = view.first_row + (py - view.rows_y) as i64 / 1.max(view.row_height) as i64;
        // the nearest field
        let mut best = 1 << 30;
        for (c, col) in tg.columns.iter().enumerate() {
            for f in &col.fields {
                let d = if x < f.x {
                    f.x - x
                } else if x >= f.x + f.width {
                    x - (f.x + f.width) + 1
                } else {
                    0
                };
                if d < best {
                    best = d;
                    h.column = c as i32;
                    h.field = f.field;
                    h.fx_slot = f.fx_slot;
                }
            }
        }
        return h;
    }
    h
}

/// The chunk / paint-state hash mix of `TrackerComponent::Impl::mix`.
pub fn mix(mut h: u64, v: u64) -> u64 {
    h ^= v.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_add(h << 6).wrapping_add(h >> 2);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 29)
}

/// A float's bits as a `u64` (`bits`).
pub fn bits_of_f32(f: f32) -> u64 {
    f.to_bits() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(field: Field, fx_slot: i32) -> FieldSlot {
        FieldSlot { field, fx_slot }
    }

    #[test]
    fn constants_and_small_helpers() {
        assert_eq!((TOOLBAR_HEIGHT, HINT_HEIGHT, HEADER_HEIGHT, SIDE_PANEL_WIDTH, SCROLL_BAR_SIZE), (34, 38, 42, 300, 12));
        // decimalDigits: below ten one digit, negative values too
        for (v, d) in [(0, 1), (9, 1), (10, 2), (99, 2), (100, 3), (999, 3), (1000, 4), (-5, 1)] {
            assert_eq!(decimal_digits(v), d, "{v}");
        }
        assert_eq!(field_name(Field::Note), "Note");
        assert_eq!(field_name(Field::Ins), "Ins");
        assert_eq!(field_name(Field::Vol), "Vol");
        assert_eq!(field_name(Field::Pan), "Pan");
        assert_eq!(field_name(Field::Dly), "Dly");
        assert_eq!(field_name(Field::FxLetter), "Fx");
        assert_eq!(field_name(Field::FxValue), "Fx");
    }

    #[test]
    fn channel_colours() {
        assert_eq!(channel_colour(0, 0, 0), CHANNEL_PALETTE[0]);
        assert_eq!(channel_colour(1, 0, 1), CHANNEL_PALETTE[1]);
        assert_eq!(channel_colour(9, 0, 1), CHANNEL_PALETTE[1]); // wraps every 8
        assert_eq!(channel_colour(-3, 0, 1), CHANNEL_PALETTE[0]); // max(0, channel)
        assert_eq!(channel_colour(0, 0xff00_0000, 1), 0xff00_0000); // its own
        assert_eq!(channel_colour(1, 0xff00_0000, 1), CHANNEL_PALETTE[1]); // past the count: the palette
        assert_eq!(channel_colour(0, 0, 1), CHANNEL_PALETTE[0]);
    }

    #[test]
    fn widths() {
        // ceil(7 * max(3, digits)) + 12
        assert_eq!(number_width(7.0, false, 16), 33); // 3 chars
        assert_eq!(number_width(7.0, true, 16), 33); // 1 + 2 = 3
        assert_eq!(number_width(7.0, false, 1000), 40); // 4 chars: ceil(28) + 12
        assert_eq!(number_width(7.0, false, 0), 33); // max(1, rows)
        assert_eq!(ins_chars(false, 1000), 3);
        assert_eq!(ins_chars(true, 0), 2); // log(1) = 0
        assert_eq!(ins_chars(true, 255), 2); // log(256) / log(16) = 2
        assert_eq!(ins_chars(true, 256), 3);
        assert_eq!(value_chars(false), 3);
        assert_eq!(value_chars(true), 2);
        assert_eq!(dly_chars(false, 2, 240), 3); // digits(239) = 3
        assert_eq!(dly_chars(false, 2, 10), 2); // digits(9) = 1 -> 2
        assert_eq!(dly_chars(true, 4, 240), 4);
        assert_eq!(fx_chars(false, 2, 240), 3);
        assert_eq!(fx_chars(false, 2, 10), 3); // at least 3
        assert_eq!(fx_chars(true, 4, 240), 4);
        assert_eq!(row_height(13.0), 17);
        assert_eq!(row_height(13.2), 18);
        assert!(note_chars() >= 3);
    }

    #[test]
    fn column_texts_and_positions() {
        let widths = CharWidths { note: 3, ins: 3, value: 3, dly: 3, fx: 3 };
        let cg = column_geometry(10, &[slot(Field::Note, 0), slot(Field::Vol, 0)], 7.0, widths);
        assert_eq!(cg.x, 10);
        assert_eq!(
            cg.fields,
            vec![
                FieldGeom { field: Field::Note, fx_slot: 0, x: 10, width: 21, chars: 3, offset: 0 },
                FieldGeom { field: Field::Vol, fx_slot: 0, x: 38, width: 21, chars: 3, offset: 4 },
            ]
        );
        assert_eq!(cg.placeholders, vec!["---".to_string(), "...".to_string()]);
        assert_eq!(cg.empty_text, "--- ...");
        assert_eq!(cg.sustain_text, "    ..."); // a sustained note is blank
        assert_eq!(cg.width, 56); // 7 * (3 + 1 + 3 + 1)

        // the fx letter sits right against its value
        let cg = column_geometry(0, &[slot(Field::FxLetter, 1), slot(Field::FxValue, 1)], 7.0, widths);
        assert_eq!(cg.fields[0].offset, 0);
        assert_eq!(cg.fields[1].offset, 1);
        assert_eq!(cg.fields[1].x, 7);
        assert_eq!(cg.empty_text, "....");
        assert_eq!(cg.width, 35); // 7 * (1 + 3 + 1)
        assert_eq!(cg.fields[1].fx_slot, 1);
    }

    #[test]
    fn track_and_row_geometry() {
        let widths = CharWidths { note: 3, ins: 3, value: 3, dly: 3, fx: 3 };
        let fields = [slot(Field::Note, 0), slot(Field::Vol, 0)];
        // one column: cx = 40 + 6, column 56 wide, then a 7 px gap: content 69, + 4
        let tg = track_geometry(40, 1, &fields, 7.0, widths, 150, false);
        assert_eq!(tg.x, 40);
        assert_eq!(tg.columns.len(), 1);
        assert_eq!(tg.width, 150); // min(150, 240) beats the content
        let tg = track_geometry(40, 1, &fields, 7.0, widths, 150, true);
        assert_eq!(tg.width, 220);
        let tg = track_geometry(40, 1, &fields, 7.0, widths, 500, false);
        assert_eq!(tg.width, 240); // capped
        let tg = track_geometry(0, 3, &fields, 7.0, widths, 0, false);
        assert_eq!(tg.columns.len(), 3);
        assert_eq!(tg.columns[1].x, 56 + 7 + 6);

        assert_eq!(visible_rows(170, 17), 10);
        assert_eq!(visible_rows(10, 17), 1);
        assert_eq!(visible_rows(100, 0), 100); // max(1, rowHeight)
        assert_eq!(row_rect((0, 42, 100, 170), 3, 1, 17), (0, 42 + 34, 100, 17));
    }

    fn view() -> GridView {
        GridView { grid: (0, 0, 500, 300), rows_y: 42, header_height: 42, scroll_x: 0, first_row: 8, row_height: 17 }
    }

    fn sample_geom() -> Vec<TrackGeom> {
        let widths = CharWidths { note: 3, ins: 3, value: 3, dly: 3, fx: 3 };
        vec![
            track_geometry(40, 1, &[slot(Field::Note, 0), slot(Field::Vol, 0)], 7.0, widths, 150, false),
            track_geometry(190, 1, &[slot(Field::Note, 0), slot(Field::Dly, 0)], 7.0, widths, 150, false),
        ]
    }

    #[test]
    fn hit_testing() {
        let geom = sample_geom();
        // outside the grid
        assert_eq!(hit_at(&view(), &geom, 600, 10), Hit::default());
        // a track's header: solo then mute, at its right edge
        let right = 40 + geom[0].width;
        let h = hit_at(&view(), &geom, right - 5, 10);
        assert!(h.header && h.track == 0 && h.solo && !h.mute);
        let h = hit_at(&view(), &geom, right - 25, 10);
        assert!(h.header && h.track == 0 && !h.solo && h.mute);
        let h = hit_at(&view(), &geom, right - 45, 10);
        assert!(h.header && h.track == 0 && !h.solo && !h.mute);
        // below the header: the row and the nearest field
        let h = hit_at(&view(), &geom, 45, 42 + 3 * 17 + 5);
        assert!(h.cell && !h.header && h.track == 0 && h.row == 11 && h.column == 0);
        assert_eq!((h.field, h.fx_slot), (Field::Note, 0));
        let h = hit_at(&view(), &geom, 45 + 30, 42 + 17);
        assert_eq!((h.field, h.column), (Field::Vol, 0)); // nearer the second field
        // scrolled: the x is relative to the track's place
        let mut v = view();
        v.scroll_x = 40;
        let h = hit_at(&v, &geom, 10, 100);
        assert_eq!(h.track, 0);
        // the second track
        let h = hit_at(&view(), &geom, 200, 100);
        assert_eq!(h.track, 1);
    }

    #[test]
    fn hash_mix() {
        // deterministic, order-dependent
        let a = mix(mix(1469598103934665603, 1), 2);
        let b = mix(mix(1469598103934665603, 2), 1);
        assert_ne!(a, b);
        assert_eq!(a, mix(mix(1469598103934665603, 1), 2));
        assert_eq!(bits_of_f32(1.0), 0x3f80_0000);
        assert_eq!(bits_of_f32(-0.0), 0x8000_0000);
        assert_eq!(bits_of_f32(0.0), 0);
    }
}
