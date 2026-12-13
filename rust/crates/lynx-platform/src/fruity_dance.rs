//! Port of the pure sheet / key / animation state of `src/core/FruityDance.{h,cpp}`: FL's sprite-sheet names and
//! layout, its move keys, and the `SheetAnimator` that decides which frame a dancer shows. Drawing the dancer is the
//! host; the pose maths is not ported here.

pub const SHEET_COLUMNS: i32 = 8;
pub const MAX_MOVES: i32 = 128;
pub const FIRST_MOVE_KEY: i32 = 59; // B4: Freestyle; C5 … A5: the moves
pub const FIRST_MIRROR_KEY: i32 = 48; // C4: Freestyle mirrored; down to D#3
pub const HIDE_KEY: i32 = 53;
pub const SHOW_KEY: i32 = 54;

/// LYNX's own moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Freestyle,
    Waiting,
    Stepping,
    Jumping,
    Zombie,
    Waving,
    Hula,
    Windmill,
    Flail,
    Spin,
    Held,
}

pub const MOVE_COUNT: usize = 11;

impl Move {
    pub const ALL: [Move; MOVE_COUNT] = [
        Move::Freestyle,
        Move::Waiting,
        Move::Stepping,
        Move::Jumping,
        Move::Zombie,
        Move::Waving,
        Move::Hula,
        Move::Windmill,
        Move::Flail,
        Move::Spin,
        Move::Held,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Move::Freestyle => "Freestyle",
            Move::Waiting => "Waiting",
            Move::Stepping => "Stepping",
            Move::Jumping => "Jumping",
            Move::Zombie => "Zombie",
            Move::Waving => "Waving",
            Move::Hula => "Hula",
            Move::Windmill => "Windmill",
            Move::Flail => "Flailing",
            Move::Spin => "Spinning",
            Move::Held => "Pose",
        }
    }

    pub fn from_index(index: i32) -> Move {
        *Self::ALL.get(index.clamp(0, MOVE_COUNT as i32 - 1) as usize).unwrap_or(&Move::Freestyle)
    }
}

fn valid_utf8(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

/// Bytes that are not UTF-8 are read as Latin-1 (as the C++ `toUtf8`).
fn to_utf8(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// The names file's lines: CR, LF or both end a line, the last needs no ending, a UTF-8 mark is skipped. Empty lines
/// count (each line is a row).
pub fn sheet_names(text: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut at = if text.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
    while at < text.len() {
        let end = text[at..].iter().position(|c| *c == b'\r' || *c == b'\n').map(|p| at + p).unwrap_or(text.len());
        lines.push(to_utf8(&text[at..end]));
        at = end;
        if at < text.len() {
            at += if text[at] == b'\r' && at + 1 < text.len() && text[at + 1] == b'\n' { 2 } else { 1 };
        }
    }
    lines
}

/// FL's own ten names, when a sheet has no names file.
pub fn default_sheet_names() -> Vec<String> {
    ["Waiting", "Stepping", "Jumping", "Zombie", "Waving", "Hula", "Windmill", "Zitabata", "Dervish", "Held"].iter().map(|s| s.to_string()).collect()
}

/// "C:/a/Dancer.png" -> "C:/a/Dancer.txt" (FL replaces the extension).
pub fn sheet_names_path(picture_path: &str) -> String {
    let slash = picture_path.rfind(['/', '\\']);
    let dot = picture_path.rfind('.');
    match dot {
        None => format!("{picture_path}.txt"),
        Some(d) if slash.is_some_and(|s| d < s) => format!("{picture_path}.txt"),
        Some(d) => format!("{}.txt", &picture_path[..d]),
    }
}

/// The sheet's frame grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetLayout {
    pub rows: i32,
    pub frame_width: i32,
    pub frame_height: i32,
    /// false: FL's "Bitmap size is incorrect."
    pub valid: bool,
}

impl Default for SheetLayout {
    fn default() -> Self {
        Self { rows: 1, frame_width: 0, frame_height: 0, valid: false }
    }
}

/// FL's rule: the frame is width / 8 by height / rows (whole pixels), and the picture must be a whole number of frames
/// each way.
pub fn sheet_layout(width: i32, height: i32, name_lines: i32) -> SheetLayout {
    let rows = name_lines.clamp(1, MAX_MOVES);
    let mut l = SheetLayout { rows, ..SheetLayout::default() };
    if width < SHEET_COLUMNS || height < rows {
        return l;
    }
    l.frame_width = width / SHEET_COLUMNS;
    l.frame_height = height / rows;
    l.valid = width % l.frame_width == 0 && height % l.frame_height == 0;
    l
}

/// With a sheet of `rows` rows the move value 0 is Freestyle and value v shows row v - 1; there are `rows` values.
pub fn sheet_move_count(rows: i32) -> i32 {
    rows.clamp(1, MAX_MOVES)
}

pub fn sheet_held_row(rows: i32) -> i32 {
    rows.max(1) - 1
}

/// The move list as FL shows it: "Freestyle", then the names without the last one.
pub fn sheet_move_names(names: &[String]) -> Vec<String> {
    let mut moves = vec!["Freestyle".to_owned()];
    for n in &names[..names.len().saturating_sub(1)] {
        moves.push(n.clone());
    }
    moves
}

/// One key of the sheet's moves in the key help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetKey {
    pub key: i32,
    pub name: String,
}

pub fn sheet_keys(names: &[String]) -> Vec<SheetKey> {
    sheet_move_names(names)
        .into_iter()
        .enumerate()
        .take_while(|(m, _)| FIRST_MOVE_KEY + *m as i32 <= 127)
        .map(|(m, name)| SheetKey { key: FIRST_MOVE_KEY + m as i32, name })
        .collect()
}

pub fn sheet_held_name(names: &[String]) -> String {
    names.last().cloned().unwrap_or_default()
}

/// What a note does (FL's key map).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyAction {
    pub kind: KeyActionKind,
    pub move_index: i32,
    pub mirrored: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyActionKind {
    #[default]
    None,
    Move,
    Hide,
    Show,
}

pub fn action_for_key(key: i32) -> KeyAction {
    action_for_key_moves(key, MOVE_COUNT as i32)
}

pub fn action_for_key_moves(key: i32, moves: i32) -> KeyAction {
    let moves = moves.clamp(1, MAX_MOVES);
    let mut a = KeyAction::default();
    if key == HIDE_KEY {
        a.kind = KeyActionKind::Hide;
    } else if key == SHOW_KEY {
        a.kind = KeyActionKind::Show;
    } else if (FIRST_MOVE_KEY..FIRST_MOVE_KEY + moves).contains(&key) && key <= 127 {
        a.kind = KeyActionKind::Move;
        a.move_index = key - FIRST_MOVE_KEY;
    } else if key <= FIRST_MIRROR_KEY && key > FIRST_MIRROR_KEY - moves && key >= 0 {
        a.kind = KeyActionKind::Move;
        a.move_index = FIRST_MIRROR_KEY - key;
        a.mirrored = true;
    }
    a
}

/// A dancer's settings (the sheet / animation fields of the C++ `dance::Settings`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub move_index: i32,
    pub mirrored: bool,
    pub visible: bool,
    pub scale: f32,
    pub speed: f32,
    pub x: i32,
    pub y: i32,
    pub colour: u32,
    pub blend: f32,
    pub sheet: String,
    pub sync: bool,
    pub solid: bool,
    pub keep_in_front: bool,
    pub on_desktop: bool,
    pub reflect: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            move_index: Move::Stepping as i32,
            mirrored: false,
            visible: true,
            scale: 1.0,
            speed: 1.0,
            x: 412,
            y: 500,
            colour: 0xffff3048,
            blend: 0.25,
            sheet: String::new(),
            sync: true,
            solid: true,
            keep_in_front: true,
            on_desktop: true,
            reflect: 0.25,
        }
    }
}

/// What to draw at a moment: a frame, and the next one over it at `mix`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SheetFrame {
    pub row: i32,
    pub column: i32,
    pub next_row: i32,
    pub next_column: i32,
    pub mix: f32,
    pub mirrored: bool,
}

fn mix_bits(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

/// FL's animation of a sheet: one cycle = the row's 8 frames.
#[derive(Clone, Debug)]
pub struct SheetAnimator {
    random: u32,
    last_phase: f64,
    shown_row: i32,
    freestyle_row: i32,
    drawn_for: i32,
    shown_mirrored: bool,
}

impl SheetAnimator {
    pub fn new(seed: u32) -> Self {
        Self { random: if seed != 0 { seed } else { 1 }, last_phase: 2.0, shown_row: 0, freestyle_row: 0, drawn_for: -1, shown_mirrored: false }
    }

    pub fn row(&self) -> i32 {
        self.shown_row
    }

    fn draw(&mut self, rows: i32) {
        self.random = mix_bits(self.random.wrapping_add(0x9e3779b9));
        self.freestyle_row = if rows >= 3 { 1 + (self.random % (rows - 2) as u32) as i32 } else { 0 };
        self.drawn_for = rows;
    }

    fn row_for(&self, rows: i32, mv: i32, playing: bool) -> i32 {
        if !playing {
            return 0;
        }
        let mv = mv.clamp(0, rows - 1);
        if mv == 0 { self.freestyle_row } else { mv - 1 }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn advance(&mut self, cycles: f64, rows: i32, mv: i32, mirrored: bool, playing: bool, blend: f32, held: bool, sync: bool) -> SheetFrame {
        let rows = rows.clamp(1, MAX_MOVES);
        if self.drawn_for != rows {
            self.draw(rows);
        }
        let cycles = if cycles.is_finite() { cycles } else { 0.0 };
        let phase = cycles - cycles.floor();
        if phase <= self.last_phase {
            self.shown_row = self.row_for(rows, mv, playing);
            self.shown_mirrored = mirrored;
            self.draw(rows);
        } else if !sync && mv.clamp(0, rows - 1) != 0 {
            self.shown_row = self.row_for(rows, mv, playing);
            self.shown_mirrored = mirrored;
        }
        self.last_phase = phase;

        let steps = phase * SHEET_COLUMNS as f64;
        let column = (steps.floor() as i32).clamp(0, SHEET_COLUMNS - 1);
        let within = (steps - steps.floor()) as f32;
        let row = if held { sheet_held_row(rows) } else { self.shown_row.clamp(0, rows - 1) };
        let b = if held { 0.7 } else { blend.clamp(0.0, 1.0) };
        let mut f = SheetFrame {
            row,
            column,
            next_row: row,
            next_column: (column + 1) % SHEET_COLUMNS,
            mix: 0.0,
            mirrored: !held && self.shown_mirrored,
        };
        if b > 0.0 && within >= 1.0 - b {
            f.mix = (((within - 1.0 + b) * 255.0 / b).round() / 255.0).clamp(0.0, 1.0);
            if f.next_column == 0 && !held {
                f.next_row = self.row_for(rows, mv, playing).clamp(0, rows - 1);
            }
        }
        if f.mix <= 0.0 {
            f.next_row = f.row;
            f.next_column = f.column;
        }
        f
    }
}

/// The frame a dancer with a sheet shows.
pub fn dance_frame(animator: &mut SheetAnimator, cycles: f64, rows: i32, settings: &Settings, playing: bool, held: bool) -> SheetFrame {
    animator.advance(cycles, rows, settings.move_index, settings.mirrored, playing, settings.blend, held, settings.sync)
}

/// Freestyle: the move of cycle `n` (never Waiting or Held).
pub fn freestyle_move(cycle_index: i64, seed: u32) -> Move {
    let h = mix_bits(((cycle_index / 2) as u32).wrapping_mul(2654435761) ^ seed);
    let span = (Move::Spin as i32 - Move::Stepping as i32 + 1) as u32;
    Move::from_index(Move::Stepping as i32 + (h % span) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // tests/Dance190baTests.inc: dance190ba_sheet_names_layout_and_keys
    #[test]
    fn dance190ba_sheet_names_layout_and_keys() {
        // the names file: one name per line, CR LF / LF / CR, no ending needed on the last line
        let fl = sheet_names(b"Waiting\r\nStepping\r\nJumping\r\nZombie\r\nWaving\r\nHula\r\nWindmill\r\nZitabata\r\nDervish\r\nHeld");
        assert_eq!(fl.len(), 10);
        assert_eq!(fl, default_sheet_names());
        assert_eq!(sheet_names(b"Count"), vec!["Count"]);
        assert_eq!(sheet_names(b"a\nb\n").len(), 2);
        assert_eq!(sheet_names(b"a\rb").len(), 2);
        let empty = sheet_names(b"a\n\nb");
        assert_eq!(empty.len(), 3);
        assert_eq!(empty[1], "");
        assert!(sheet_names(b"").is_empty());
        assert_eq!(sheet_names(b"\xef\xbb\xbfIdle\nRun")[0], "Idle");
        assert_eq!(sheet_names(b"Dan\xe7a")[0], "Dan\u{e7}a"); // (Latin-1 bytes)
        assert_eq!(sheet_names("Dan\u{e7}a".as_bytes())[0], "Dan\u{e7}a");

        assert_eq!(sheet_names_path("C:\\Sprites\\BF.png"), "C:\\Sprites\\BF.txt");
        assert_eq!(sheet_names_path("/home/a.b/dancer"), "/home/a.b/dancer.txt");
        assert_eq!(sheet_names_path("/home/a/my.dancer.PNG"), "/home/a/my.dancer.txt");

        let l = sheet_layout(1760, 2560, 10);
        assert!(l.valid && l.rows == 10 && l.frame_width == 220 && l.frame_height == 256);
        let l = sheet_layout(800, 100, 1);
        assert!(l.valid && l.rows == 1 && l.frame_width == 100 && l.frame_height == 100);
        let l = sheet_layout(800, 100, 0);
        assert!(l.valid && l.rows == 1 && l.frame_height == 100);
        assert!(!sheet_layout(1763, 2560, 10).valid);
        assert!(!sheet_layout(1760, 2565, 10).valid);
        assert!(!sheet_layout(4, 100, 1).valid && !sheet_layout(800, 3, 10).valid);
        assert!(sheet_layout(9, 4, 1).valid && sheet_layout(9, 4, 1).frame_width == 1);

        let moves = sheet_move_names(&fl);
        assert_eq!(moves.len(), 10);
        assert_eq!(moves[0], "Freestyle");
        assert_eq!(moves[1], "Waiting");
        assert_eq!(moves[9], "Dervish");
        assert_eq!((sheet_move_count(10), sheet_held_row(10)), (10, 9));
        let one = vec!["Count".to_owned()];
        assert_eq!(sheet_move_names(&one).len(), 1);
        assert_eq!((sheet_move_count(1), sheet_held_row(1)), (1, 0));
        assert_eq!(sheet_move_names(&[]).len(), 1);
        assert_eq!((sheet_move_count(0), sheet_held_row(0)), (1, 0));
        let keys = sheet_keys(&fl);
        assert_eq!(keys[0], SheetKey { key: 59, name: "Freestyle".into() });
        assert_eq!(keys.last().unwrap().name, "Dervish");
        assert_eq!(sheet_held_name(&fl), "Held");
        assert_eq!(sheet_held_name(&[]), "");

        for rows in [1, 3, 10, 40, 128] {
            let n = sheet_move_count(rows);
            assert_eq!(action_for_key_moves(59, n).kind, KeyActionKind::Move);
            assert_eq!(action_for_key_moves(59, n).move_index, 0);
            assert!(action_for_key_moves(48, n).mirrored);
            assert_eq!(action_for_key_moves(HIDE_KEY, n).kind, KeyActionKind::Hide);
            assert_eq!(action_for_key_moves(SHOW_KEY, n).kind, KeyActionKind::Show);
            for key in 0..128 {
                let a = action_for_key_moves(key, n);
                if a.kind == KeyActionKind::Move {
                    assert!(a.move_index >= 0 && a.move_index < n);
                    assert_eq!(a.move_index, if a.mirrored { 48 - key } else { key - 59 });
                }
            }
            let top = (59 + n - 1).min(127);
            assert_eq!(action_for_key_moves(top, n).move_index, top - 59);
            assert!(top == 127 || action_for_key_moves(top + 1, n).kind == KeyActionKind::None);
            let low = (48 - (n - 1)).max(0);
            assert_eq!(action_for_key_moves(low, n).move_index, 48 - low);
            assert!(action_for_key_moves(low, n).mirrored);
            assert!(low == 0 || action_for_key_moves(low - 1, n).kind == KeyActionKind::None);
        }
        for key in 0..128 {
            assert_eq!(action_for_key(key).kind, action_for_key_moves(key, MOVE_COUNT as i32).kind);
            assert_eq!(action_for_key(key).move_index, action_for_key_moves(key, MOVE_COUNT as i32).move_index);
        }
    }

    // tests/Dance190baTests.inc: dance190ba_sheet_animator
    #[test]
    fn dance190ba_sheet_animator() {
        // a set move: its row, the 8 frames in order, no blending below 1 - blend of a frame
        let mut a = SheetAnimator::new(7);
        for k in 0..8 {
            let f = a.advance(k as f64 / 8.0 + 0.01, 10, 3, false, true, 0.25, false, true);
            assert_eq!(f.row, 2);
            assert_eq!(f.column, k);
            assert_eq!(f.mix, 0.0);
            assert!(!f.mirrored);
            assert_eq!((f.next_row, f.next_column), (f.row, f.column));
        }
        // a change waits for the cycle's start
        let mut a = SheetAnimator::new(7);
        assert_eq!(a.advance(0.1, 10, 3, false, true, 0.25, false, true).row, 2);
        assert_eq!(a.advance(0.5, 10, 6, true, true, 0.25, false, true).row, 2);
        assert!(!a.advance(0.6, 10, 6, true, true, 0.25, false, true).mirrored);
        let last = a.advance(7.9 / 8.0, 10, 6, true, true, 0.25, false, true);
        assert_eq!(last.row, 2);
        assert_eq!(last.column, 7);
        assert_eq!((last.next_row, last.next_column), (5, 0));
        assert!(last.mix > 0.0 && !last.mirrored);
        // not playing: the first row whatever the move
        let mut a = SheetAnimator::new(3);
        assert_eq!(a.advance(0.2, 10, 4, false, false, 0.25, false, true).row, 0);
        assert_eq!(a.advance(1.2, 10, 0, false, false, 0.25, false, true).row, 0);
        assert_eq!(a.advance(2.1, 10, 4, false, true, 0.25, false, true).row, 3);
        // Freestyle: a row from the second to the one before the last, drawn again each cycle
        for rows in [3, 4, 10, 30] {
            let mut a = SheetAnimator::new(rows as u32 * 31 + 5);
            let mut seen = HashSet::new();
            for cycle in 0..400 {
                let f = a.advance(cycle as f64 + 0.05, rows, 0, false, true, 0.25, false, true);
                assert!(f.row >= 1 && f.row <= rows - 2);
                seen.insert(f.row);
                assert_eq!(a.advance(cycle as f64 + 0.5, rows, 0, false, true, 0.25, false, true).row, f.row);
            }
            assert_eq!(seen.len(), (rows - 2) as usize);
        }
        for rows in [1, 2] {
            let mut a = SheetAnimator::new(9);
            for cycle in 0..20 {
                assert_eq!(a.advance(cycle as f64 + 0.3, rows, 0, false, true, 0.25, false, true).row, 0);
            }
            assert_eq!(a.advance(30.3, rows, 1, false, true, 0.25, false, true).row, 0);
        }
        // held with the mouse: the last row, unmirrored, blend 0.7
        let mut a = SheetAnimator::new(5);
        a.advance(0.1, 10, 3, true, true, 0.25, false, true);
        let f = a.advance(0.2, 10, 3, true, true, 0.25, true, true);
        assert_eq!(f.row, 9);
        assert!(!f.mirrored);
        let f = a.advance((3.0 + 0.66) / 8.0, 10, 3, true, true, 0.25, true, true);
        assert_eq!(f.row, 9);
        assert_eq!(f.column, 3);
        assert_eq!((f.next_row, f.next_column), (9, 4));
        assert!((f.mix - 131.0 / 255.0).abs() < 1.0e-6);
        // the same seed gives the same dance; odd clocks do no harm
        let mut a = SheetAnimator::new(11);
        let mut b = SheetAnimator::new(11);
        for k in 0..300 {
            assert_eq!(a.advance(k as f64 * 0.137, 12, 0, false, true, 0.25, false, true), b.advance(k as f64 * 0.137, 12, 0, false, true, 0.25, false, true));
        }
        let mut c = SheetAnimator::new(1);
        for t in [-3.25, f64::NAN, 1.0e12, -0.0] {
            let f = c.advance(t, 5, 2, false, true, 0.25, false, true);
            assert!(f.row >= 0 && f.row < 5 && f.column >= 0 && f.column < 8 && f.next_column >= 0 && f.next_column < 8);
            assert!(f.mix >= 0.0 && f.mix <= 1.0);
        }
        let f = c.advance(0.5, 500, 2, false, true, 0.25, false, true);
        assert!(f.row < 128);
        // Freestyle never picks Waiting or Pose
        for i in 0..200 {
            let m = freestyle_move(i, 3);
            assert!(m != Move::Waiting && m != Move::Held);
        }
        // the frame follows the settings
        let mut a = SheetAnimator::new(2);
        let settings = Settings { move_index: 4, mirrored: true, ..Settings::default() };
        assert_eq!(dance_frame(&mut a, 0.1, 10, &settings, true, false).row, 3);
    }
}
