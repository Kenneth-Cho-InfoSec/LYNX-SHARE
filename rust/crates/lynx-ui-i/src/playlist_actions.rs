//! The Playlist's key actions and their default chords, as data (`KeyMap.cpp`'s Playlist entries). The key map
//! itself is not ported in this workspace yet, so this is the registration table a key-map port can load.
//! Tests from `tests/PlaylistKeys190agTests.inc` and `tests/PlaylistView190soTests.inc`.

use lynx_platform::keys::{key, Chord, ALT, CTRL, SHIFT};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistAction {
    pub id: &'static str,
    pub defaults: Vec<Chord>,
}

fn action(id: &'static str, defaults: Vec<Chord>) -> PlaylistAction {
    PlaylistAction { id, defaults }
}

/// Every Playlist action, with FL's default chords where it has one.
pub fn playlist_actions() -> Vec<PlaylistAction> {
    let c = |k: i32, mods: u8| Chord::new(k, mods);
    let mut out = vec![
        action("playlist.shiftLeft", vec![c(key::LEFT, SHIFT)]),
        action("playlist.shiftRight", vec![c(key::RIGHT, SHIFT)]),
        action("playlist.shiftUp", vec![c(key::UP, SHIFT)]),
        action("playlist.shiftDown", vec![c(key::DOWN, SHIFT)]),
        action("playlist.nudgeLeft", vec![c(key::LEFT, ALT), c(key::LEFT, ALT | SHIFT)]),
        action("playlist.nudgeRight", vec![c(key::RIGHT, ALT), c(key::RIGHT, ALT | SHIFT)]),
        action("playlist.timePrevious", vec![c(key::LEFT, CTRL)]),
        action("playlist.timeNext", vec![c(key::RIGHT, CTRL)]),
        action("playlist.zoom1", vec![c('1' as i32, 0), c('1' as i32, SHIFT)]),
        action("playlist.zoom2", vec![c('2' as i32, 0), c('2' as i32, SHIFT)]),
        action("playlist.zoom3", vec![c('3' as i32, 0), c('3' as i32, SHIFT)]),
        action("playlist.zoomAll", vec![c('4' as i32, 0), c('4' as i32, SHIFT)]),
        action("playlist.zoomSelection", vec![c('5' as i32, 0), c('5' as i32, SHIFT)]),
        action("playlist.pitchClipsDown", vec![c('7' as i32, 0), c('7' as i32, SHIFT)]),
        action("playlist.pitchClipsUp", vec![c('8' as i32, 0), c('8' as i32, SHIFT)]),
        action("playlist.reverseClips", vec![c('9' as i32, 0), c('9' as i32, SHIFT), c('9' as i32, CTRL | SHIFT), c('9' as i32, CTRL | ALT)]),
        action("playlist.pitchClipsDownIncremental", vec![c('7' as i32, CTRL), c('7' as i32, CTRL | SHIFT), c('7' as i32, CTRL | ALT)]),
        action("playlist.pitchClipsUpIncremental", vec![c('8' as i32, CTRL), c('8' as i32, CTRL | SHIFT), c('8' as i32, CTRL | ALT)]),
        action("playlist.mergePatternClips", vec![c('G' as i32, CTRL)]),
        action("playlist.mergeSimilarClips", vec![c('G' as i32, CTRL | SHIFT)]),
        action("playlist.mergeAutomationClips", vec![c('G' as i32, CTRL | ALT)]),
        action("playlist.cloneTracks", vec![c('B' as i32, CTRL | SHIFT)]),
        action("playlist.makeUnique", vec![c('V' as i32, CTRL | SHIFT)]),
        action("playlist.zoomPerformance", vec![c('6' as i32, SHIFT)]),
        action("playlist.stretchMode", vec![c('M' as i32, SHIFT)]),
        action("playlist.leftResizing", vec![c(key::HOME, CTRL | ALT)]),
        action("playlist.sliceInsertSpace", vec![c(key::INSERT, CTRL | ALT)]),
        action("playlist.deselect", vec![c('D' as i32, CTRL)]),
        action("playlist.selectBySource", vec![c('C' as i32, SHIFT)]),
        action("playlist.invertSelection", vec![c('I' as i32, SHIFT)]),
    ];
    // the nine marker jumps have no default key (the plain digits stay FL's)
    for n in 1..=9 {
        out.push(action(
            match n {
                1 => "playlist.jumpMarker1",
                2 => "playlist.jumpMarker2",
                3 => "playlist.jumpMarker3",
                4 => "playlist.jumpMarker4",
                5 => "playlist.jumpMarker5",
                6 => "playlist.jumpMarker6",
                7 => "playlist.jumpMarker7",
                8 => "playlist.jumpMarker8",
                _ => "playlist.jumpMarker9",
            },
            Vec::new(),
        ));
    }
    out
}

/// The action with `id`, if any.
pub fn find_action(id: &str) -> Option<PlaylistAction> {
    playlist_actions().into_iter().find(|a| a.id == id)
}

/// The action a chord does (first match), if any.
pub fn action_for(chord: Chord) -> Option<&'static str> {
    let actions = playlist_actions();
    actions.iter().find(|a| a.defaults.contains(&chord)).map(|a| a.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_are_fls() {
        let both = ALT | SHIFT;
        assert_eq!(action_for(Chord::new(key::LEFT, SHIFT)), Some("playlist.shiftLeft"));
        assert_eq!(action_for(Chord::new(key::RIGHT, SHIFT)), Some("playlist.shiftRight"));
        assert_eq!(action_for(Chord::new(key::UP, SHIFT)), Some("playlist.shiftUp"));
        assert_eq!(action_for(Chord::new(key::DOWN, SHIFT)), Some("playlist.shiftDown"));
        assert_eq!(action_for(Chord::new(key::LEFT, ALT)), Some("playlist.nudgeLeft"));
        assert_eq!(action_for(Chord::new(key::RIGHT, ALT)), Some("playlist.nudgeRight"));
        assert_eq!(action_for(Chord::new(key::LEFT, both)), Some("playlist.nudgeLeft"));
        assert_eq!(action_for(Chord::new(key::RIGHT, both)), Some("playlist.nudgeRight"));
        assert_eq!(action_for(Chord::new(key::LEFT, CTRL)), Some("playlist.timePrevious"));
        assert_eq!(action_for(Chord::new(key::LEFT, 0)), None);
        assert_ne!(action_for(Chord::new(key::UP, ALT)), Some("playlist.nudgeLeft"));
    }

    #[test]
    fn digits_and_marker_actions() {
        for (k, id) in [
            ('1', "playlist.zoom1"),
            ('2', "playlist.zoom2"),
            ('3', "playlist.zoom3"),
            ('4', "playlist.zoomAll"),
            ('5', "playlist.zoomSelection"),
        ] {
            assert_eq!(action_for(Chord::new(k as i32, 0)), Some(id));
            assert_eq!(action_for(Chord::new(k as i32, SHIFT)), Some(id));
        }
        assert_eq!(action_for(Chord::new('6' as i32, 0)), None);
        assert_eq!(action_for(Chord::new('7' as i32, 0)), Some("playlist.pitchClipsDown"));
        assert_eq!(action_for(Chord::new('8' as i32, 0)), Some("playlist.pitchClipsUp"));
        assert_eq!(action_for(Chord::new('9' as i32, 0)), Some("playlist.reverseClips"));
        assert_eq!(action_for(Chord::new('7' as i32, CTRL)), Some("playlist.pitchClipsDownIncremental"));
        assert_eq!(action_for(Chord::new('8' as i32, CTRL | SHIFT)), Some("playlist.pitchClipsUpIncremental"));
        for n in 1..=9 {
            let a = find_action(&format!("playlist.jumpMarker{n}")).unwrap();
            assert!(a.defaults.is_empty());
        }
    }

    #[test]
    fn track_tools_and_ids_are_unique() {
        assert_eq!(action_for(Chord::new('G' as i32, CTRL)), Some("playlist.mergePatternClips"));
        assert_eq!(action_for(Chord::new('G' as i32, CTRL | SHIFT)), Some("playlist.mergeSimilarClips"));
        assert_eq!(action_for(Chord::new('G' as i32, CTRL | ALT)), Some("playlist.mergeAutomationClips"));
        assert_eq!(action_for(Chord::new('B' as i32, CTRL | SHIFT)), Some("playlist.cloneTracks"));
        assert_eq!(action_for(Chord::new('V' as i32, CTRL | SHIFT)), Some("playlist.makeUnique"));
        assert_eq!(action_for(Chord::new('6' as i32, SHIFT)), Some("playlist.zoomPerformance"));
        assert_eq!(action_for(Chord::new('M' as i32, SHIFT)), Some("playlist.stretchMode"));
        assert_eq!(action_for(Chord::new(key::HOME, CTRL | ALT)), Some("playlist.leftResizing"));
        let actions = playlist_actions();
        let mut ids: Vec<&str> = actions.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), actions.len());
    }
}
