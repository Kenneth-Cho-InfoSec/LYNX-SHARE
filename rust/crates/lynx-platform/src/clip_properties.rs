//! The Clip properties window's pure logic: finding the edited clip again after the list moved, the panel's height,
//! the form fields as a `clipprops::Props`, and the group edits (mute / gain over the selection). Port of the JUCE-free
//! logic of `src/ui/ClipProperties.cpp`; the widgets are host glue. The model and its commands are
//! `lynx_core::song::playlistops::clipprops`.

use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::Meter;
use lynx_core::song::playlistops::clipprops::{self, MuteChange, Props};
use lynx_core::song::Song;

/// The same slot and source (the C++ `sameClip`: what identifies a clip while the list is sorted).
pub fn same_clip(a: &Clip, b: &Clip) -> bool {
    a.kind == b.kind
        && a.pattern == b.pattern
        && a.channel == b.channel
        && a.automation == b.automation
        && a.track == b.track
        && a.start == b.start
        && a.length == b.length
        && a.offset == b.offset
}

/// The clip's index now: the remembered one when it still holds it, else the first clip that is the same.
pub fn locate(song: &Song, index: i32, current: &Clip) -> i32 {
    let list = song.playlist.as_slice();
    if index >= 0 && (index as usize) < list.len() && same_clip(&list[index as usize], current) {
        return index;
    }
    for (i, c) in list.iter().enumerate() {
        if same_clip(c, current) {
            return i as i32;
        }
    }
    // moved or resized in the Playlist: the same slot still holding a clip of the same source
    if index >= 0 && (index as usize) < list.len() {
        let c = &list[index as usize];
        if c.kind == current.kind && c.pattern == current.pattern && c.channel == current.channel && c.automation == current.automation {
            return index;
        }
    }
    -1
}

/// The window's height: margins and buttons, 30 per section title and 32 per row.
pub fn panel_height(is_audio: bool, multi_selection: bool) -> i32 {
    let mut h = 24 + 30 + 14 + 2 * 30 + 6 * 32;
    if is_audio {
        h += 30 + 6 * 32 + 28;
    }
    if multi_selection {
        h += 30 + 2 * 32;
    }
    h
}

pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 0.0 { -24.0 } else { 20.0 * gain.log10() }
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -24.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

/// What the window's controls hold (the widgets' values as one value).
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: String,
    pub colour: u32,
    pub source: i32,
    pub track: i32,
    pub start: String,
    pub length: String,
    pub offset: String,
    pub muted: bool,
    /// The gain slider in dB.
    pub gain_db: f64,
    /// The pan slider in percent.
    pub pan_percent: f64,
    pub pitch: f64,
    /// Fades in beats.
    pub fade_in_beats: f64,
    pub fade_out_beats: f64,
    /// The stretch slider in beats.
    pub stretch_beats: f64,
    /// The stretch value the window last showed (an unmoved slider keeps the exact value Fit to tempo set).
    pub shown_stretch: f64,
    pub keep_pitch: bool,
}

impl Form {
    /// The form filled from a clip's properties (the C++ `load`; the sliders' units are converted back).
    pub fn from_props(props: &Props, meter: Meter) -> Self {
        Self {
            name: props.name.clone(),
            colour: props.colour,
            source: props.source,
            track: props.track,
            start: clipprops::format_position(props.start, meter),
            length: clipprops::format_length(props.length, meter),
            offset: clipprops::format_length(props.offset, meter),
            muted: props.muted,
            gain_db: gain_to_db(props.gain) as f64,
            pan_percent: props.pan as f64 * 100.0,
            pitch: props.pitch as f64,
            fade_in_beats: props.fade_in as f64 / lynx_core::song::meter::PPQ as f64,
            fade_out_beats: props.fade_out as f64 / lynx_core::song::meter::PPQ as f64,
            stretch_beats: props.stretch_beats as f64,
            shown_stretch: props.stretch_beats as f64,
            keep_pitch: props.keep_pitch,
        }
    }

    /// The properties the form now describes: valid text is taken, text that does not parse keeps the old value,
    /// and an unmoved stretch keeps the exact value Fit to tempo set.
    pub fn to_props(&self, props: &Props, meter: Meter) -> Props {
        let mut p = props.clone();
        p.name = self.name.trim().to_string();
        p.colour = self.colour;
        p.source = self.source;
        p.track = self.track;
        let t = clipprops::parse_position(&self.start, meter);
        if t >= 0 {
            p.start = t;
        }
        let t = clipprops::parse_length(&self.length, meter);
        if t > 0 {
            p.length = t;
        }
        let t = clipprops::parse_length(&self.offset, meter);
        if t >= 0 {
            p.offset = t;
        }
        p.muted = self.muted;
        p.gain = db_to_gain(self.gain_db as f32);
        p.pan = (self.pan_percent / 100.0) as f32;
        p.pitch = self.pitch as f32;
        p.fade_in = (self.fade_in_beats * lynx_core::song::meter::PPQ as f64).round() as i64;
        p.fade_out = (self.fade_out_beats * lynx_core::song::meter::PPQ as f64).round() as i64;
        if self.stretch_beats != self.shown_stretch {
            p.stretch_beats = self.stretch_beats as f32;
        }
        p.keep_pitch = self.keep_pitch;
        p
    }
}

/// The group rows' choices: mute mode and gain mode (0 = don't change, 1 = set to, 2 = change by).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroupEdit {
    pub mute: MuteChange,
    pub gain_mode: i32,
    pub gain_db: f32,
}

/// Applies the group rows to the selected clips.
pub fn apply_group(song: &mut Song, selection: &[i32], edit: GroupEdit) {
    clipprops::change_mute(song, selection, edit.mute);
    if edit.gain_mode == 1 {
        clipprops::change_gain(song, selection, db_to_gain(edit.gain_db), false);
    } else if edit.gain_mode == 2 {
        clipprops::change_gain(song, selection, db_to_gain(edit.gain_db), true);
    }
}

/// The source list's row for a clip kind (the combo box's items).
pub fn sources(song: &Song, kind: ClipKind) -> Vec<(i32, String)> {
    clipprops::sources_for(song, kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;

    fn song_with_clip() -> Song {
        let mut song = Song::default();
        song.patterns.resize(2, Default::default());
        song.patterns[0].name = "A".into();
        song.patterns[1].name = "B".into();
        let mut c = Clip::default();
        c.kind = ClipKind::Pattern;
        c.pattern = 0;
        c.start = 0;
        c.length = 4 * PPQ;
        song.playlist.push(c);
        song
    }

    #[test]
    fn locate_follows_the_clip_after_a_sort() {
        let mut song = song_with_clip();
        let current = song.playlist[0].clone();
        assert_eq!(locate(&song, 0, &current), 0);
        // another clip lands in front of it
        song.playlist.insert(0, Clip { start: 8 * PPQ, ..current.clone() });
        assert_eq!(locate(&song, 0, &current), 1);
        // gone
        song.playlist.clear();
        assert_eq!(locate(&song, 0, &current), -1);
    }

    #[test]
    fn height_grows_with_audio_and_multi_selection() {
        assert_eq!(panel_height(false, false), 24 + 30 + 14 + 60 + 192);
        assert_eq!(panel_height(true, false) - panel_height(false, false), 30 + 192 + 28);
        assert_eq!(panel_height(false, true) - panel_height(false, false), 30 + 64);
    }

    #[test]
    fn form_round_trip_and_bad_text() {
        let song = song_with_clip();
        let meter = song.meter();
        let mut props = Props::default();
        assert!(clipprops::read(&song, 0, &mut props));
        let form = Form::from_props(&props, meter);
        assert_eq!(form.to_props(&props, meter), props);
        let bad = Form { start: "nonsense".into(), length: "0:0:0".into(), ..Form::from_props(&props, meter) };
        let out = bad.to_props(&props, meter);
        assert_eq!(out.start, props.start); // unparsed: kept
        assert_eq!(out.length, props.length); // zero length: kept
        let moved = Form { start: "2:1:000".into(), gain_db: 6.0, pan_percent: -50.0, ..Form::from_props(&props, meter) };
        let out = moved.to_props(&props, meter);
        assert_eq!(out.start, meter.bar() + 0);
        assert!(out.gain > 1.9 && out.gain < 2.0);
        assert_eq!(out.pan, -0.5);
    }

    #[test]
    fn stretch_only_changes_when_moved() {
        let meter = Meter::default();
        let props = Props { stretch_beats: 7.25, ..Props::default() };
        let form = Form::from_props(&props, meter);
        assert_eq!(form.to_props(&props, Meter::default()).stretch_beats, 7.25);
        let moved = Form { stretch_beats: 8.0, ..form };
        assert_eq!(moved.to_props(&props, Meter::default()).stretch_beats, 8.0);
    }

    #[test]
    fn group_edit_sets_and_changes_gain() {
        let mut song = song_with_clip();
        song.playlist[0].kind = ClipKind::Audio;
        song.playlist[0].gain = 1.0;
        song.playlist.push(Clip { kind: ClipKind::Audio, gain: 2.0, ..song.playlist[0].clone() });
        apply_group(&mut song, &[0, 1], GroupEdit { mute: MuteChange::MuteAll, gain_mode: 1, gain_db: 0.0 });
        assert!(song.playlist[0].muted && song.playlist[1].muted);
        assert!((song.playlist[0].gain - 1.0).abs() < 1.0e-6 && (song.playlist[1].gain - 1.0).abs() < 1.0e-6);
        apply_group(&mut song, &[0, 1], GroupEdit { mute: MuteChange::Flip, gain_mode: 2, gain_db: 6.0 });
        assert!(!song.playlist[0].muted);
        assert!((song.playlist[0].gain - db_to_gain(6.0)).abs() < 1.0e-5);
    }

    #[test]
    fn source_rows_and_gain_text() {
        let song = song_with_clip();
        let rows = sources(&song, ClipKind::Pattern);
        assert_eq!(rows, vec![(0, "A".to_string()), (1, "B".to_string())]);
        assert_eq!(gain_to_db(1.0), 0.0);
        assert_eq!(gain_to_db(0.0), -24.0);
        assert_eq!(db_to_gain(-24.0), 0.0);
    }
}
