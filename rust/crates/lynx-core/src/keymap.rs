//! The digit-action slice of `core/KeyMap.{h,cpp}`: the Playlist's plain digits (1-5 zoom, 6
//! nothing, 7 / 8 pitch the selected audio clips, 9 reverses them; Ctrl makes the pitch
//! incremental), the marker jumps, the Channel rack's mute digit and the recent-project digit,
//! with `find`, `findBeforePiano` and the Piano typing layout's digit keys. The remapping, JSON
//! and platform-default parts of the KeyMap are not part of this slice.

pub const NONE: u8 = 0;
pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: i32,
    pub mods: u8,
}

impl Chord {
    pub const fn new(key: i32, mods: u8) -> Self {
        Self { key, mods }
    }

    // A plain character key (letter, digit, punctuation); Space is not one.
    pub fn is_printable(&self) -> bool {
        self.key > ' ' as i32 && self.key < 0x7f
    }

    pub fn is_valid(&self) -> bool {
        self.key != 0
    }
}

// Where a binding applies. Global bindings work everywhere; the others only while that panel has
// focus (and win over a global binding of the same chord).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Global,
    ChannelRack,
    PianoRoll,
    Playlist,
    Mixer,
    Browser,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub context: Context,
    pub defaults: &'static [Chord],
    pub while_piano: bool, // a plain printable key that keeps working while the typing piano is on
    pub before_piano: bool, // the focused panel takes the key before the typing piano plays it
}

const fn c(key: i32, mods: u8) -> Chord {
    Chord::new(key, mods)
}

// The entries of makeActions() this slice ports (KeyMap.cpp).
pub static ACTIONS: &[Action] = &[
    Action { id: "file.recent7", context: Context::Global, defaults: &[c('7' as i32, ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.zoom1", context: Context::Playlist, defaults: &[c('1' as i32, SHIFT), c('1' as i32, NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoom2", context: Context::Playlist, defaults: &[c('2' as i32, SHIFT), c('2' as i32, NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoom3", context: Context::Playlist, defaults: &[c('3' as i32, SHIFT), c('3' as i32, NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoomAll", context: Context::Playlist, defaults: &[c('4' as i32, SHIFT), c('4' as i32, NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoomSelection", context: Context::Playlist, defaults: &[c('5' as i32, SHIFT), c('5' as i32, NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.pitchClipsDown", context: Context::Playlist, defaults: &[c('7' as i32, NONE), c('7' as i32, SHIFT)], while_piano: true, before_piano: true },
    Action { id: "playlist.pitchClipsUp", context: Context::Playlist, defaults: &[c('8' as i32, NONE), c('8' as i32, SHIFT)], while_piano: true, before_piano: true },
    Action {
        id: "playlist.reverseClips",
        context: Context::Playlist,
        defaults: &[c('9' as i32, NONE), c('9' as i32, SHIFT), c('9' as i32, CTRL), c('9' as i32, CTRL | SHIFT), c('9' as i32, CTRL | ALT)],
        while_piano: true,
        before_piano: true,
    },
    Action { id: "playlist.pitchClipsDownIncremental", context: Context::Playlist, defaults: &[c('7' as i32, CTRL), c('7' as i32, CTRL | SHIFT), c('7' as i32, CTRL | ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.pitchClipsUpIncremental", context: Context::Playlist, defaults: &[c('8' as i32, CTRL), c('8' as i32, CTRL | SHIFT), c('8' as i32, CTRL | ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker1", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker2", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker3", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker4", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker5", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker6", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker7", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker8", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker9", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.mute7", context: Context::ChannelRack, defaults: &[c('7' as i32, NONE)], while_piano: false, before_piano: false },
];

pub fn find_action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

// The remappable key map. This slice keeps every action at its defaults.
#[derive(Clone, Debug)]
pub struct KeyMap {
    chords: Vec<Vec<Chord>>,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyMap {
    pub fn new() -> Self {
        Self { chords: ACTIONS.iter().map(|a| a.defaults.to_vec()).collect() }
    }

    pub fn chords(&self, action_id: &str) -> Vec<Chord> {
        ACTIONS.iter().position(|a| a.id == action_id).map(|i| self.chords[i].clone()).unwrap_or_default()
    }

    // Pairs of actions bound to the same chord in the same context.
    pub fn conflicts(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for a in 0..ACTIONS.len() {
            for b in a + 1..ACTIONS.len() {
                if ACTIONS[a].context != ACTIONS[b].context {
                    continue;
                }
                if self.chords[a].iter().any(|c| self.chords[b].contains(c)) {
                    out.push((ACTIONS[a].id.to_string(), ACTIONS[b].id.to_string()));
                }
            }
        }
        out
    }

    // True when the chord plays a note (piano on, unmodified, mapped key).
    pub fn plays_note(chord: &Chord, typing_piano: bool) -> bool {
        typing_piano
            && (chord.mods & (CTRL | ALT | SHIFT)) == 0
            && typing_piano_note(chord.key, DEFAULT_OCTAVE, 0) >= 0
    }

    // The focused panel's action marked beforePiano that has `chord` ("" = none).
    pub fn find_before_piano(&self, chord: &Chord, focus: Context) -> String {
        if focus == Context::Global {
            return String::new();
        }
        for (i, a) in ACTIONS.iter().enumerate() {
            if a.before_piano && a.context == focus && self.chords[i].contains(chord) {
                return a.id.to_string();
            }
        }
        String::new()
    }

    // The action triggered by `chord` with `focus` focused; "" for none. `typing_piano`: the
    // piano is on.
    pub fn find(&self, chord: &Chord, focus: Context, typing_piano: bool) -> String {
        if !chord.is_valid() {
            return String::new();
        }
        if typing_piano {
            let first = self.find_before_piano(chord, focus);
            if !first.is_empty() {
                return first;
            }
        }
        if Self::plays_note(chord, typing_piano) {
            return String::new();
        }
        let plain_printable = chord.is_printable() && (chord.mods & (CTRL | ALT)) == 0;
        let mut global_match: Option<&str> = None;
        for (i, a) in ACTIONS.iter().enumerate() {
            if a.context != Context::Global && a.context != focus {
                continue;
            }
            if !self.chords[i].contains(chord) {
                continue;
            }
            if typing_piano && plain_printable && !a.while_piano {
                continue;
            }
            if a.context == focus && focus != Context::Global {
                return a.id.to_string(); // the focused panel wins
            }
            if global_match.is_none() {
                global_match = Some(a.id);
            }
        }
        global_match.unwrap_or("").to_string()
    }
}

// ---- typing piano ----------------------------------------------------------------

pub const DEFAULT_OCTAVE: i32 = 4;
pub const MIN_OCTAVE: i32 = 2;
pub const MAX_OCTAVE: i32 = 6;

pub const fn clamp_octave(o: i32) -> i32 {
    if o < MIN_OCTAVE {
        MIN_OCTAVE
    } else if o > MAX_OCTAVE {
        MAX_OCTAVE
    } else {
        o
    }
}

pub const fn clamp_root(r: i32) -> i32 {
    if r < 0 {
        0
    } else if r > 11 {
        11
    } else {
        r
    }
}

// MIDI note of a key in the two-row typing piano (Z row, then Q row an octave up), or -1.
pub fn typing_piano_note(key: i32, octave: i32, root: i32) -> i32 {
    let base = 12 * clamp_octave(octave) + clamp_root(root); // octave 4 -> 48
    let c = if ('a' as i32..='z' as i32).contains(&key) { key - 'a' as i32 + 'A' as i32 } else { key };
    for (i, &k) in b"ZSXDCVGBHNJM".iter().enumerate() {
        if k as i32 == c {
            let n = base + i as i32;
            return if (0..=127).contains(&n) { n } else { -1 };
        }
    }
    for (i, &k) in b"Q2W3ER5T6Y7UI9O0P".iter().enumerate() {
        if k as i32 == c {
            let n = base + 12 + i as i32;
            return if (0..=127).contains(&n) { n } else { -1 };
        }
    }
    -1
}

// FL's "Layout Piano": the only layout this slice ports. Its digits 1 4 8 are LOCK (the piano
// takes the key: no note, no shortcut), the rest of the two rows play notes.
pub const PIANO_LAYOUT: i32 = 0;

pub fn piano_layout() -> i32 {
    PIANO_LAYOUT
}

// What a plain key (no Ctrl / Alt / Shift) does in a layout while the typing keyboard is on.
// `taken`: the piano has the key (a note, or FL's LOCK); not taken = FL's FREE, the key stays a
// shortcut. `notes`: the notes at octave 4, root C, moved by `octave` and `root`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypingKey {
    pub notes: Vec<i32>,
    pub taken: bool,
}

pub fn typing_piano_key(key: i32, octave: i32, root: i32, layout: i32) -> TypingKey {
    let mut out = TypingKey::default();
    if layout != PIANO_LAYOUT {
        return out;
    }
    let k = if ('a' as i32..='z' as i32).contains(&key) { key - 'a' as i32 + 'A' as i32 } else { key };
    let k8 = u8::try_from(k).unwrap_or(0);
    if b"148-FK'".contains(&k8) {
        out.taken = true; // LOCK: no note, no shortcut
        return out;
    }
    if b"ZSXDCVGBHNJM".contains(&k8) || b"Q2W3ER5T6Y7UI9O0P".contains(&k8) {
        out.taken = true;
        let n = typing_piano_note(k, octave, root);
        if n >= 0 {
            out.notes.push(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // playlistview190so_fl_playlist_digits_zoom_and_clip_keys
    #[test]
    fn fl_playlist_digits_zoom_and_clip_keys() {
        let map = KeyMap::new();
        assert!(map.conflicts().is_empty());
        let key = |k: char, mods: u8| Chord::new(k as i32, mods);
        // FL 2026 (typing keyboard off): 1-5 zoom as Shift+1-5 do; 6 nothing
        assert_eq!(map.find(&key('1', NONE), Context::Playlist, false), "playlist.zoom1");
        assert_eq!(map.find(&key('1', SHIFT), Context::Playlist, false), "playlist.zoom1");
        assert_eq!(map.find(&key('2', NONE), Context::Playlist, false), "playlist.zoom2");
        assert_eq!(map.find(&key('3', NONE), Context::Playlist, false), "playlist.zoom3");
        assert_eq!(map.find(&key('4', NONE), Context::Playlist, false), "playlist.zoomAll");
        assert_eq!(map.find(&key('5', NONE), Context::Playlist, false), "playlist.zoomSelection");
        assert!(map.find(&key('6', NONE), Context::Playlist, false).is_empty());
        // with the typing keyboard on the digits are the piano's
        let piano = piano_layout();
        for k in ['1', '2', '3', '4', '5'] {
            assert!(typing_piano_key(k as i32, DEFAULT_OCTAVE, 0, piano).taken);
        }
        assert!(map.find(&key('2', NONE), Context::Playlist, true).is_empty());
        // 7 / 8 / 9 with any modifier, before the typing keyboard; Ctrl = incremental; Alt alone stays FL's recent projects
        for typing in [false, true] {
            assert_eq!(map.find(&key('7', NONE), Context::Playlist, typing), "playlist.pitchClipsDown");
            assert_eq!(map.find(&key('8', NONE), Context::Playlist, typing), "playlist.pitchClipsUp");
            assert_eq!(map.find(&key('9', NONE), Context::Playlist, typing), "playlist.reverseClips");
            assert_eq!(map.find(&key('7', SHIFT), Context::Playlist, typing), "playlist.pitchClipsDown");
            assert_eq!(map.find(&key('7', CTRL), Context::Playlist, typing), "playlist.pitchClipsDownIncremental");
            assert_eq!(map.find(&key('8', CTRL | SHIFT), Context::Playlist, typing), "playlist.pitchClipsUpIncremental");
            assert_eq!(map.find(&key('8', CTRL | ALT), Context::Playlist, typing), "playlist.pitchClipsUpIncremental");
            assert_eq!(map.find(&key('9', CTRL | SHIFT), Context::Playlist, typing), "playlist.reverseClips");
            assert_eq!(map.find(&key('9', CTRL | ALT), Context::Playlist, typing), "playlist.reverseClips");
        }
        assert_eq!(map.find(&key('7', ALT), Context::Playlist, false), "file.recent7");
        assert_eq!(map.find_before_piano(&key('7', NONE), Context::Playlist), "playlist.pitchClipsDown");
        assert!(map.find_before_piano(&key('7', NONE), Context::PianoRoll).is_empty());
        assert_eq!(map.find(&key('7', NONE), Context::ChannelRack, false), "rack.mute7"); // (the rack keeps its own)
        // the nine marker actions exist, with no default key
        for n in 1..=9 {
            let a = find_action(&format!("playlist.jumpMarker{n}")).unwrap();
            assert!(a.defaults.is_empty());
            assert_eq!(a.context, Context::Playlist);
        }
    }
}
