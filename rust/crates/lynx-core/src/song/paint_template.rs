//! Round 190he (issue #175): in FL's Playlist a click with the Pencil or the Brush on a clip already
//! in the Playlist makes THAT clip what the tools paint next, as it is. Port of
//! `core/PaintTemplate.h`.

use super::clip::{Clip, ClipKind};

// What a clicked clip leaves as the template: the clip itself, without what belongs to that one
// placed clip (its place, its mute switch, its identity, its clip-launch slot, the crossfades the
// Playlist works out from its neighbours).
pub fn from_clicked(clicked: &Clip) -> Clip {
    let mut t = clicked.clone();
    t.track = 0;
    t.start = 0;
    t.muted = false;
    t.uid = 0;
    t.grid_slot = -1;
    t.crossfade_in = 0;
    t.crossfade_out = 0;
    t
}

// Whether the template still stands for what the tools paint: the same kind of clip with the same
// source (a pattern clip: the current pattern; an audio clip: its channel; an automation clip: its
// automation).
pub fn matches(t: &Clip, kind: ClipKind, index: i32, current_pattern: i32) -> bool {
    if t.kind != kind {
        return false;
    }
    match kind {
        ClipKind::Pattern => t.pattern == current_pattern,
        ClipKind::Audio => t.channel == index,
        ClipKind::Automation => t.automation == index,
    }
}

// The clip painted at `track` / `start` from the template.
pub fn paint(t: &Clip, track: i32, start: i64) -> Clip {
    let mut c = t.clone();
    c.track = track;
    c.start = start.max(0);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    // u190he_pick_a_clicked_clip_paints_as_it_is
    #[test]
    fn a_clicked_clip_paints_as_it_is() {
        let clicked = Clip {
            kind: ClipKind::Audio,
            channel: 3,
            track: 5,
            start: 7680,
            length: 1234, // trimmed
            offset: 480,  // starts later in the sample
            stretch: 1.5, // time-stretched
            pitch: -2.0,
            gain: 0.5,
            fade_in: 96,
            reversed: true,
            muted: true, // (belongs to that placed clip)
            uid: 77,
            grid_slot: 2,
            crossfade_in: 30,
            ..Default::default()
        };
        let t = from_clicked(&clicked);
        let painted = paint(&t, 1, 960);
        assert!(painted.track == 1 && painted.start == 960);
        assert!(painted.kind == ClipKind::Audio && painted.channel == 3);
        assert!(painted.length == 1234 && painted.offset == 480 && painted.stretch == 1.5 && painted.pitch == -2.0);
        assert!(painted.gain == 0.5 && painted.fade_in == 96 && painted.reversed);
        assert!(!painted.muted && painted.uid == 0 && painted.grid_slot == -1 && painted.crossfade_in == 0);
        assert_eq!(paint(&t, 0, -50).start, 0);
    }

    // u190he_pick_the_template_stands_while_its_source_is_what_the_tools_paint
    #[test]
    fn the_template_stands_while_its_source_is_what_the_tools_paint() {
        let pat = Clip { kind: ClipKind::Pattern, pattern: 4, ..Default::default() };
        assert!(matches(&pat, ClipKind::Pattern, -1, 4));
        assert!(!matches(&pat, ClipKind::Pattern, -1, 2)); // another pattern chosen: its plain clip
        let audio = Clip { kind: ClipKind::Audio, channel: 6, ..Default::default() };
        assert!(matches(&audio, ClipKind::Audio, 6, 0));
        assert!(!matches(&audio, ClipKind::Audio, 7, 0));
        assert!(!matches(&audio, ClipKind::Automation, 6, 0));
        let autom = Clip { kind: ClipKind::Automation, automation: 2, ..Default::default() };
        assert!(matches(&autom, ClipKind::Automation, 2, 0) && !matches(&autom, ClipKind::Automation, 1, 0));
    }
}
