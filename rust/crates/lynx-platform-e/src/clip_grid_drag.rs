//! Port of the drag-description helpers of `src/ui/ClipGridComponent.cpp`: a clip dragged out of a
//! Clip-launch grid slot or out of the Playlist, and whether the slot / Playlist row still holds the
//! clip that was dragged (its uid). The JUCE component and its painting stay in the host.
//!
//! The `juce::var` description is just its string in Rust. `String::getIntValue` /
//! `getHexValue64` are reproduced (leading whitespace and sign, digits until the first other char,
//! 0 when there is none) so the accepted descriptions stay the same.

use lynx_core::song::Song;

pub const GRID_DRAG_DESCRIPTION: &str = "lynx-grid-clip";
pub const PLAYLIST_DRAG_DESCRIPTION: &str = "lynx-playlist-clip";

fn juce_int_value(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let start = i;
    let mut v = 0i64;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((b[i] - b'0') as i64);
        i += 1;
    }
    if i == start { 0 } else { (sign * v) as i32 }
}

fn juce_hex_value64(s: &str) -> u64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
        i += 2;
    }
    let mut v = 0u64;
    while i < b.len() && b[i].is_ascii_hexdigit() {
        v = v.wrapping_mul(16).wrapping_add((b[i] as char).to_digit(16).unwrap() as u64);
        i += 1;
    }
    v
}

/// A clip dragged out of a grid slot: `(track, scene)` when `description` is one.
pub fn clip_grid_drag(description: &str) -> Option<(i32, i32)> {
    if !description.starts_with(&format!("{GRID_DRAG_DESCRIPTION}|")) {
        return None;
    }
    let parts: Vec<&str> = description.split('|').collect();
    if parts.len() != 3 && parts.len() != 4 {
        // (round 190rw: a 4th part, the clip's uid)
        return None;
    }
    let track = juce_int_value(parts[1]);
    let scene = juce_int_value(parts[2]);
    (track >= 0 && scene >= 0).then_some((track, scene))
}

/// Round 190rw (Q1): the grid slot of the description still holds the clip dragged (by uid; true
/// without one).
pub fn clip_grid_drag_holds(song: &Song, description: &str) -> bool {
    let Some((track, scene)) = clip_grid_drag(description) else {
        return false;
    };
    let parts: Vec<&str> = description.split('|').collect();
    let uid = if parts.len() == 4 { juce_hex_value64(parts[3]) } else { 0 };
    if uid == 0 {
        return true;
    }
    let now = lynx_core::song::sessionops::copy_of(song, track, scene);
    now.is_some_and(|now| now.clip.uid == uid)
}

/// A Playlist clip dragged out of the Playlist: its drag description.
pub fn playlist_clip_drag_description(index: i32, uid: u64) -> String {
    let mut s = format!("{PLAYLIST_DRAG_DESCRIPTION}|{index}");
    if uid != 0 {
        s.push_str(&format!("|{uid:x}"));
    }
    s
}

/// The Playlist clip index of a drag description.
pub fn playlist_clip_drag(description: &str) -> Option<i32> {
    if !description.starts_with(&format!("{PLAYLIST_DRAG_DESCRIPTION}|")) {
        return None;
    }
    let rest = &description[description.find('|')? + 1..];
    let index = juce_int_value(rest);
    (index >= 0).then_some(index)
}

/// Round 190rw (Q1): the Playlist clip at the description's index is still the one dragged (by uid;
/// true without one).
pub fn playlist_clip_drag_holds(song: &Song, description: &str) -> bool {
    let Some(index) = playlist_clip_drag(description) else {
        return false;
    };
    let parts: Vec<&str> = description.split('|').collect();
    let uid = if parts.len() >= 3 { juce_hex_value64(parts[2]) } else { 0 };
    if index as usize >= song.playlist.size() {
        return false;
    }
    uid == 0 || song.playlist[index as usize].uid == uid
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Clip;

    #[test]
    fn grid_drag_descriptions() {
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4"), Some((3, 4)));
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4|abcdef"), Some((3, 4)));
        assert_eq!(clip_grid_drag("lynx-grid-clip|-1|4"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|-2"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|3"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4|5|6"), None);
        assert_eq!(clip_grid_drag("other|3|4"), None);
        // JUCE's getIntValue: no digits is 0
        assert_eq!(clip_grid_drag("lynx-grid-clip|abc|def"), Some((0, 0)));
        assert_eq!(clip_grid_drag("lynx-grid-clip| 7x|8"), Some((7, 8)));
        assert_eq!(clip_grid_drag("lynx-grid-clip|0x10|2"), Some((0, 2))); // stops at the 'x'
        assert_eq!(clip_grid_drag("lynx-grid-clip|+3|-0"), Some((3, 0)));
    }

    #[test]
    fn grid_drag_holds() {
        let mut song = Song::default();
        let mut clip = Clip::default();
        clip.uid = 0xabc;
        clip.length = 4 * lynx_core::song::meter::PPQ;
        lynx_core::song::cliplauncher::set_clip(&mut song, 0, 0, clip);
        assert!(clip_grid_drag_holds(&song, "lynx-grid-clip|0|0"));
        assert!(clip_grid_drag_holds(&song, "lynx-grid-clip|0|0|abc"));
        assert!(clip_grid_drag_holds(&song, "lynx-grid-clip|0|0|0xabc")); // getHexValue64 takes the 0x
        assert!(!clip_grid_drag_holds(&song, "lynx-grid-clip|0|0|def"));
        assert!(!clip_grid_drag_holds(&song, "lynx-grid-clip|1|0|abc"));
        assert!(!clip_grid_drag_holds(&song, "lynx-grid-clip|1|0|1f")); // `src/Q1a190rwCheck.inc`
        assert!(!clip_grid_drag_holds(&song, "other|0|0|abc"));
    }

    #[test]
    fn playlist_drag_descriptions() {        assert_eq!(playlist_clip_drag_description(5, 0), "lynx-playlist-clip|5");
        assert_eq!(playlist_clip_drag_description(5, 0xabc), "lynx-playlist-clip|5|abc");
        assert_eq!(playlist_clip_drag_description(1, 0x1f), "lynx-playlist-clip|1|1f");
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|5"), Some(5));
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|5|abc"), Some(5));
        assert_eq!(playlist_clip_drag("lynx-playlist-clip| 7x"), Some(7));
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|-1"), None);
        assert_eq!(playlist_clip_drag("lynx-grid-clip|5"), None);

        let mut song = Song::default();
        let mut a = Clip::default();
        a.uid = 0xabc;
        song.playlist.push(a);
        assert!(playlist_clip_drag_holds(&song, "lynx-playlist-clip|0"));
        assert!(playlist_clip_drag_holds(&song, "lynx-playlist-clip|0|abc"));
        assert!(playlist_clip_drag_holds(&song, "lynx-playlist-clip|0|0xabc"));
        assert!(!playlist_clip_drag_holds(&song, "lynx-playlist-clip|0|def"));
        assert!(!playlist_clip_drag_holds(&song, "lynx-playlist-clip|1|abc"));
        assert!(!playlist_clip_drag_holds(&song, "lynx-playlist-clip|-1|abc"));
    }
}
