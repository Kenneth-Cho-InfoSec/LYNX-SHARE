//! Pattern creation, cloning and metadata edits staged on a copy of the Song.
//! Port of `src/engine/RemotePatternEdits.h`.

use lynx_core::song::rackops::{self, patternclone};
use lynx_core::song::song::Song;

pub const MAX_LENGTH: i64 = 1_000_000_000;
/// The lengths LYNX's pattern length box can set: 0 = automatic, else whole bars.
pub const MAX_BARS: i64 = 999;
pub const MAX_PATTERNS: usize = 100_000;

#[derive(Clone, Debug)]
pub struct Result_ {
    pub song: Song,
    pub index: i32,
}

fn fail(message: &str) -> Result<(), String> {
    Err(message.to_owned())
}

/// RackOps shifts clips and Pattern Blocks; Loop Starter ownership is the remaining reference.
fn shift_loop_starter_patterns(song: &mut Song, index: i32) {
    for channel in song.channels.edit() {
        if channel.loop_starter_pattern >= index {
            channel.loop_starter_pattern += 1;
        }
    }
}

fn validate_name(name: Option<&str>) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if name.is_empty()
        || name.bytes().all(|c| c <= 32)
        || name.bytes().any(|c| c < 32 || c == 127)
    {
        return fail("name must contain visible text without control characters");
    }
    Ok(())
}

fn validate_length(song: &Song, length: i64) -> Result<(), String> {
    let bar = song.bar_ticks();
    if length < 0 || length > MAX_BARS * bar || length % bar != 0 {
        return fail("lengthTicks must be 0 (automatic) or a whole number of bars of the song's meter, 1..999 bars");
    }
    Ok(())
}

pub fn validate_create(song: &Song, index: i32, name: Option<&str>, length: i64) -> Result<(), String> {
    if song.patterns.len() >= MAX_PATTERNS || index < 0 || index > song.patterns.len() as i32 {
        return fail("index must be an insertion position below the pattern limit");
    }
    validate_name(name)?;
    validate_length(song, length)
}

pub fn validate_clone(song: &Song, index: i32, name: Option<&str>) -> Result<(), String> {
    if song.patterns.len() >= MAX_PATTERNS || index < 0 || index >= song.patterns.len() as i32 {
        return fail("index must identify an existing pattern below the pattern limit");
    }
    validate_name(name)
}

pub fn metadata_changed(
    song: &Song,
    index: i32,
    name: Option<&str>,
    length: Option<i64>,
) -> Result<bool, String> {
    if index < 0 || index >= song.patterns.len() as i32 {
        return Err("index must identify an existing pattern".to_owned());
    }
    if name.is_none() && length.is_none() {
        return Err("Supply name or lengthTicks".to_owned());
    }
    validate_name(name)?;
    let pattern = &song.patterns[index as usize];
    if let Some(length) = length {
        if length != pattern.set_length() {
            validate_length(song, length)?;
            if length > 0 {
                for note in pattern.notes.iter() {
                    if note.start < 0
                        || note.length < 0
                        || note.start > length
                        || note.length > length - note.start
                    {
                        return Err("lengthTicks would truncate an existing note; use automatic length or retain its full end".to_owned());
                    }
                }
            }
        }
    }
    Ok(name.is_some_and(|n| n != pattern.name)
        || length.is_some_and(|l| l != pattern.set_length() || pattern.draft_length))
}

/// Stage after the engine has captured live hosted state, never from an older model.
pub fn create(song: &Song, at: Option<i32>, name: Option<&str>, length: i64) -> Result<Result_, String> {
    let index = at.unwrap_or(song.patterns.len() as i32);
    validate_create(song, index, name, length)?;
    let mut next = song.clone();
    let inserted = rackops::insert_pattern(&mut next, index, name.unwrap_or(&rackops::new_pattern_name(song)));
    shift_loop_starter_patterns(&mut next, inserted);
    next.patterns[inserted as usize].length_ticks = length;
    Ok(Result_ { song: next, index: inserted })
}

pub fn clone(song: &Song, index: i32, name: Option<&str>) -> Result<Result_, String> {
    validate_clone(song, index, name)?;
    let mut next = song.clone();
    let added = rackops::clone_pattern(&mut next, index, patternclone::keep_names());
    shift_loop_starter_patterns(&mut next, added);
    if let Some(name) = name {
        next.patterns[added as usize].name = name.to_owned();
    }
    // Publication assigns a fresh id; the source keeps its identity.
    next.patterns[added as usize].uid = 0;
    Ok(Result_ { song: next, index: added })
}

pub fn set(
    song: &Song,
    index: i32,
    name: Option<&str>,
    length: Option<i64>,
) -> Result<Result_, String> {
    metadata_changed(song, index, name, length)?;
    let mut next = song.clone();
    let pattern = &mut next.patterns[index as usize];
    if let Some(name) = name {
        pattern.name = name.to_owned();
    }
    if let Some(length) = length {
        pattern.length_ticks = length;
        pattern.draft_length = false;
    }
    Ok(Result_ { song: next, index })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::session_ids;

    fn fixture() -> Song {
        let mut song = Song::default();
        song.channels.edit().resize(2, Default::default());
        song.patterns.resize(2, Default::default());
        song.patterns[0].name = "Lead".into();
        song.patterns[0].length_ticks = 1920;
        song.patterns[0].notes.push(lynx_core::song::note::Note { start: 120, length: 840, channel: 1, ..Default::default() });
        song.patterns[1].name = "Pattern 1".into();
        song.current_pattern = 1;
        let mut clip = Clip::default();
        clip.pattern = 0;
        clip.length = 1920;
        song.playlist.push(clip.clone());
        clip.pattern = 1;
        clip.start = 1920;
        song.playlist.push(clip);
        song.blocks = vec![
            lynx_core::song::project::PatternBlock { pattern: 0, start: 0, muted: false },
            lynx_core::song::project::PatternBlock { pattern: 1, start: 1920, muted: false },
        ];
        song.arrangements.push(Default::default());
        song.arrangements.push(Default::default());
        song.arrangements[1].name = "Other".into();
        song.arrangements[1].clips.push(song.playlist[1].clone());
        song.arrangements[1].blocks.push(lynx_core::song::project::PatternBlock { pattern: 1, start: 0, muted: false });
        session_ids::normalize(&mut song);
        song
    }

    // tests/RemotePatternEditsTests.cpp: createAndClone
    #[test]
    fn create_and_clone() {
        let original = fixture();
        let created = create(&original, Some(0), Some("New"), 3840).unwrap();
        assert_eq!(created.index, 0);
        assert_eq!(created.song.current_pattern, 0);
        assert_eq!(created.song.patterns.len(), 3);
        assert_eq!(created.song.patterns[0].name, "New");
        assert_eq!(created.song.patterns[0].length_ticks, 3840);
        assert!(created.song.patterns[0].notes.is_empty());
        assert_eq!(created.song.patterns[1], original.patterns[0]);
        assert_eq!(created.song.patterns[2], original.patterns[1]);
        assert_eq!(created.song.playlist[0].pattern, 1);
        assert_eq!(created.song.playlist[1].pattern, 2);
        assert_eq!(created.song.arrangements[1].clips[0].pattern, 2);
        assert_eq!(created.song.blocks[0].pattern, 1);
        assert_eq!(created.song.blocks[1].pattern, 2);

        let appended = create(&original, None, None, 0).unwrap();
        assert_eq!(appended.index, 2);
        assert_eq!(appended.song.patterns[2].name, "Pattern 2");
        assert_eq!(appended.song.patterns[2].length_ticks, 0);
        assert_eq!(appended.song.playlist, original.playlist);
        assert_eq!(appended.song.blocks, original.blocks);

        let cloned = clone(&original, 0, None).unwrap();
        assert_eq!(cloned.index, 1);
        assert_eq!(cloned.song.current_pattern, 1);
        assert_eq!(cloned.song.patterns.len(), 3);
        let mut expected = original.patterns[0].clone();
        expected.name = "Lead #2".into();
        expected.uid = 0;
        assert_eq!(cloned.song.patterns[1], expected);
        assert_eq!(cloned.song.patterns[0], original.patterns[0]);
        assert_eq!(cloned.song.patterns[2], original.patterns[1]);
        assert_eq!(cloned.song.playlist[0], original.playlist[0]);
        assert_eq!(cloned.song.playlist[1].pattern, 2);

        let named = clone(&original, 1, Some("Verse")).unwrap();
        assert_eq!(named.index, 2);
        assert_eq!(named.song.patterns[2].name, "Verse");
        assert_eq!(original.patterns.len(), 2);
    }

    // tests/RemotePatternEditsTests.cpp: loopStarterReferences
    #[test]
    fn loop_starter_references() {
        let mut original = fixture();
        original.patterns.resize(4, Default::default());
        original.channels.edit().resize(5, Default::default());
        for i in 0..4 {
            original.channels[i].loop_starter_pattern = i as i32;
        }
        original.channels[4].loop_starter_pattern = -1;
        let mut expected = original.channels.vec().to_vec();
        for slot in expected.iter_mut().take(4).skip(1) {
            slot.loop_starter_pattern += 1;
        }
        assert_eq!(create(&original, Some(1), None, 0).unwrap().song.channels.vec(), expected.as_slice());
        assert_eq!(clone(&original, 0, None).unwrap().song.channels.vec(), expected.as_slice());
        assert_eq!(create(&original, None, None, 0).unwrap().song.channels.vec(), original.channels.vec());
        assert_eq!(clone(&original, 3, None).unwrap().song.channels.vec(), original.channels.vec());
    }

    // tests/RemotePatternEditsTests.cpp: metadataAndValidation
    #[test]
    fn metadata_and_validation() {
        let original = fixture();
        assert!(!metadata_changed(&original, 0, Some("Lead"), Some(1920)).unwrap());
        let renamed = set(&original, 0, Some("Verse"), None).unwrap();
        let mut expected = original.patterns[0].clone();
        expected.name = "Verse".into();
        assert_eq!(renamed.song.patterns[0], expected);
        assert_eq!(renamed.song.current_pattern, original.current_pattern);
        assert_eq!(set(&original, 0, None, Some(0)).unwrap().song.patterns[0].length_ticks, 0);
        assert_eq!(set(&original, 0, None, Some(999 * 3840)).unwrap().song.patterns[0].length_ticks, 999 * 3840);

        for ticks in [960, 5760, 3841, 1000 * 3840] {
            assert!(set(&original, 0, None, Some(ticks)).is_err(), "{ticks}");
        }
        assert!(create(&original, None, None, 1920).is_err());
        let mut compound = original.clone();
        compound.beats_per_bar = 6;
        compound.beat_unit = 8;
        assert_eq!(set(&compound, 0, None, Some(2880)).unwrap().song.patterns[0].length_ticks, 2880);
        assert!(set(&compound, 0, None, Some(3840)).is_err());

        let mut long_note = original.clone();
        long_note.patterns[0].notes.edit()[0].length = 4000;
        assert!(set(&long_note, 0, None, Some(3840)).is_err());
        assert_eq!(set(&long_note, 0, None, Some(2 * 3840)).unwrap().song.patterns[0].length_ticks, 7680);

        assert!(create(&original, Some(-1), None, 0).is_err());
        assert!(create(&original, Some(3), None, 0).is_err());
        assert!(create(&original, None, Some(""), 0).is_err());
        assert!(create(&original, None, Some("Bad\nname"), 0).is_err());
        assert!(create(&original, None, Some(" "), 0).is_err());
        assert!(create(&original, None, None, -1).is_err());
        assert!(create(&original, None, None, MAX_LENGTH + 1).is_err());
        assert!(clone(&original, -1, None).is_err());
        assert!(clone(&original, 2, None).is_err());
        assert!(set(&original, 0, None, None).is_err());
        assert!(set(&original, 0, None, Some(959)).is_err());
        assert!(set(&original, 0, Some("Rejected rename"), Some(959)).is_err());
        assert!(set(&original, 2, Some("Missing"), None).is_err());
        assert_eq!(original.patterns[0].name, "Lead");
        assert_eq!(original.patterns[0].length_ticks, 1920);
        let _ = PlayMode::Song;
    }
}
