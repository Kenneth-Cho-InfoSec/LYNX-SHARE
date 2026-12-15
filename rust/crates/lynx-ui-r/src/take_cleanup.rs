//! Recording takes and recorded envelopes the picker and the Browser's
//! Current project list can delete. Port of `src/core/TakeCleanup.h`
//! (issue #191 point 6, round 190iu): one by one, and the unused ones at once.
//! Every delete is one undo step; files on disk stay.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::song::Song;

// The C++ `forEachClipList` (const): every clip list the song holds.
fn for_each_clip_list(song: &Song, mut f: impl FnMut(&[Clip])) {
    f(song.playlist.vec());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            f(a.clips.vec());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                f(&version.clips);
            }
        }
    }
}

/// An audio clip (a take) with its channel and every clip of it, in every
/// arrangement and the clip grid. False when `channel` is not an audio clip channel.
pub fn delete_audio_clip(song: &mut Song, channel: i32) -> bool {
    if channel < 0
        || channel as usize >= song.channels.size()
        || song.channels[channel as usize].instrument != InstrumentKind::AudioClip
    {
        return false;
    }
    song.remove_channel(channel);
    true
}

/// An automation (a recorded envelope) with its clips and its lane.
pub fn delete_automation(song: &mut Song, index: i32) -> bool {
    if index < 0 || index as usize >= song.automations.size() {
        return false;
    }
    song.remove_automation(index);
    true
}

/// How many clips (every arrangement and the clip grid) and lanes play automation `index`.
pub fn automation_uses(song: &Song, index: i32) -> i32 {
    let mut uses = 0;
    for_each_clip_list(song, |clips| {
        uses += clips.iter().filter(|c| c.kind == ClipKind::Automation && c.automation == index).count() as i32;
    });
    for t in &song.playlist_tracks {
        uses += t.lanes.iter().filter(|l| l.automation == index).count() as i32;
        for v in &t.versions {
            // a lane kept by a track version that is not active
            uses += v.lanes.iter().filter(|l| l.automation == index).count() as i32;
        }
    }
    uses
}

/// The automation clips nothing places: no clip, no lane. A live link (an
/// internal controller) plays without clips and is never "unused".
pub fn unused_automations(song: &Song) -> Vec<i32> {
    let mut out = Vec::new();
    for a in 0..song.automations.size() as i32 {
        if !song.automations[a as usize].is_live() && automation_uses(song, a) == 0 {
            out.push(a);
        }
    }
    out
}

pub fn delete_unused_automations(song: &mut Song) -> i32 {
    let mut list = unused_automations(song);
    list.sort_unstable_by(|a, b| b.cmp(a)); // from the last: the indices before stay valid
    for a in &list {
        song.remove_automation(*a);
    }
    list.len() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::Automation;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::meter::PPQ;

    // tests/Workflow190iuTests.inc: workflow190iu_take_cleanup_deletes_takes_and_envelopes
    #[test]
    fn take_cleanup_deletes_takes_and_envelopes() {
        let mut s = Song::make_default();
        s.playlist.edit().clear();
        // two takes (audio clip channels), one placed; two recorded envelopes, one placed
        let mut take = |name: &str| {
            let c = ChannelDef { name: name.to_string(), instrument: InstrumentKind::AudioClip, ..Default::default() };
            s.channels.push(c);
            s.channels.size() as i32 - 1
        };
        let t1 = take("Take 1");
        let t2 = take("Take 2");
        let a = Clip { kind: ClipKind::Audio, channel: t1, track: 0, length: PPQ, ..Default::default() };
        s.playlist.push(a);
        let e1 = Automation { name: "Env 1".into(), ..Default::default() };
        let e2 = Automation { name: "Env 2".into(), ..Default::default() };
        s.automations.push(e1);
        s.automations.push(e2);
        let c = Clip { kind: ClipKind::Automation, automation: 1, track: 1, length: PPQ, ..Default::default() };
        s.playlist.push(c);
        assert_eq!(automation_uses(&s, 1), 1);
        assert_eq!(automation_uses(&s, 0), 0);
        assert_eq!(unused_automations(&s), vec![0]);

        // deleting a placed take removes its clips with it; anything else is refused
        let mut deleted = s.clone();
        assert!(delete_audio_clip(&mut deleted, t1));
        assert_eq!(deleted.channels.size(), s.channels.size() - 1);
        assert!(!deleted.playlist.vec().iter().any(|k| k.kind == ClipKind::Audio));
        assert!(!delete_audio_clip(&mut deleted, -1));
        assert!(!delete_audio_clip(&mut deleted, 999));
        {
            let mut other = s.clone();
            other.channels[t1 as usize].instrument = InstrumentKind::Synth; // not a take
            assert!(!delete_audio_clip(&mut other, t1));
        }
        // deleting a placed envelope removes its clip; the clips of the later ones are renumbered
        let mut env = s.clone();
        assert!(delete_automation(&mut env, 0));
        assert_eq!(env.automations.size(), 1);
        assert_eq!(env.automations[0].name, "Env 2");
        assert!(env.playlist.vec().iter().any(|k| k.kind == ClipKind::Automation && k.automation == 0));
        assert!(delete_automation(&mut env, 0));
        assert_eq!(env.automations.size(), 0);
        assert!(!env.playlist.vec().iter().any(|k| k.kind == ClipKind::Automation));
        // the unused ones at once: the placed envelope stays
        let mut unused = s.clone();
        assert_eq!(delete_unused_automations(&mut unused), 1);
        assert_eq!(unused.automations.size(), 1);
        assert_eq!(unused.automations[0].name, "Env 2");
        assert_eq!(automation_uses(&unused, 0), 1);
        let _ = t2;
    }
}
