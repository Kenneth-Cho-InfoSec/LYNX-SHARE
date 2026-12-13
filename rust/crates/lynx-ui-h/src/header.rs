//! The channel window's header strip (ON, PAN, VOL, PITCH, RANGE, TRACK) and an effect window's ON / MIX
//! LEVEL. Port of the logic of `ChannelHeaderControls` and `EffectHeaderControls` in
//! `src/ui/ChannelSettings.cpp`; the knobs and LEDs are drawn by the host.

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::meter::MAX_MIXER_TRACKS;
use lynx_core::song::Song;

pub const CHANNEL_HEADER_WIDTH: i32 = 232;
pub const EFFECT_HEADER_WIDTH: i32 = 82;

/// The header's knobs, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderKnob {
    Pan,
    Volume,
    Pitch,
    Range,
    Track,
}

pub const HEADER_KNOBS: [HeaderKnob; 5] = [HeaderKnob::Pan, HeaderKnob::Volume, HeaderKnob::Pitch, HeaderKnob::Range, HeaderKnob::Track];

/// A knob's range, default and text law.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobSpec {
    pub id: HeaderKnob,
    pub caption: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

/// PAN, VOL, PITCH, RANGE and TRACK of the header (PITCH's range follows the channel's Range).
pub fn header_specs(d: &ChannelDef) -> [KnobSpec; 5] {
    let range = d.misc.pitch_range.max(1) as f64;
    [
        KnobSpec { id: HeaderKnob::Pan, caption: "Pan", min: -1.0, max: 1.0, default: 0.0 },
        KnobSpec { id: HeaderKnob::Volume, caption: "Vol", min: 0.0, max: 1.0, default: 0.78 },
        KnobSpec { id: HeaderKnob::Pitch, caption: "Pitch", min: -range, max: range, default: 0.0 },
        KnobSpec { id: HeaderKnob::Range, caption: "Range", min: 0.0, max: 48.0, default: 2.0 },
        KnobSpec { id: HeaderKnob::Track, caption: "Track", min: 0.0, max: (MAX_MIXER_TRACKS - 1) as f64, default: 0.0 },
    ]
}

/// PITCH's text: cents.
pub fn pitch_text(v: f64) -> String {
    format!("{} cents", (v * 100.0).round() as i32)
}

/// The channel's pitch, clamped to ±24 st when set.
pub fn set_channel_pitch(d: &mut ChannelDef, v: f64) {
    d.sampler.pitch = v.clamp(-24.0, 24.0) as f32;
}

/// The Range knob: 0…48, and the PITCH knob follows it.
pub fn set_pitch_range(d: &mut ChannelDef, v: f64) {
    d.misc.pitch_range = (v.round() as i32).clamp(0, 48);
}

/// The Track knob's text: "Master", the number, or "number · insert name".
pub fn track_text(song: &Song, track: i32) -> String {
    if track == 0 {
        return "Master".into();
    }
    let own = if track >= 0 && (track as usize) < song.mixer.size() { song.mixer[track as usize].name.trim().to_owned() } else { String::new() };
    if own.is_empty() || own == format!("Insert {track}") { track.to_string() } else { format!("{track} · {own}") }
}

/// Where the header's controls sit, from the right edge (FL's places).
pub fn header_layout(width: i32) -> (i32, [(i32, i32); 5]) {
    let xs = [width - 197, width - 162, width - 128, width - 92, width - 52];
    let ws = [34, 34, 34, 32, 46];
    let cells: [(i32, i32); 5] = std::array::from_fn(|i| (xs[i], ws[i]));
    (width - 229, cells)
}

/// The effect header's MIX LEVEL: the slot's mix, clamped 0…1.
pub fn set_effect_mix(song: &mut Song, track: i32, slot: i32, v: f64) {
    if track < 0 || track as usize >= song.mixer.size() || slot < 0 || slot as usize >= song.mixer[track as usize].effects.size() {
        return;
    }
    song.mixer[track as usize].effects[slot as usize].mix = v.clamp(0.0, 1.0) as f32;
}

/// The ON LED of an effect: the slot's enabled flag (off when there is no slot).
pub fn effect_on(song: &Song, track: i32, slot: i32) -> bool {
    if track < 0 || track as usize >= song.mixer.size() || slot < 0 {
        return false;
    }
    song.mixer[track as usize].effects.get(slot as usize).map(|s| s.enabled).unwrap_or(false)
}

/// ON's click toggles the slot's enabled flag.
pub fn toggle_effect_on(song: &mut Song, track: i32, slot: i32) {
    if track < 0 || track as usize >= song.mixer.size() || slot < 0 || slot as usize >= song.mixer[track as usize].effects.size() {
        return;
    }
    let s = &mut song.mixer[track as usize].effects[slot as usize];
    s.enabled = !s.enabled;
}

/// The channel's mute toggle (ON LED).
pub fn toggle_channel_on(d: &mut ChannelDef) {
    d.muted = !d.muted;
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::MixerTrack;

    #[test]
    fn header_specs_follow_the_pitch_range() {
        let mut d = ChannelDef::default();
        d.misc.pitch_range = 12;
        let specs = header_specs(&d);
        assert_eq!(specs[2].min, -12.0);
        assert_eq!(specs[2].max, 12.0);
        assert_eq!(specs[1].default, 0.78);
        assert_eq!(specs[4].max, (MAX_MIXER_TRACKS - 1) as f64);
        d.misc.pitch_range = 0;
        assert_eq!(header_specs(&d)[2].max, 1.0);
    }

    #[test]
    fn pitch_and_range_writes_clamp() {
        let mut d = ChannelDef::default();
        set_channel_pitch(&mut d, 99.0);
        assert_eq!(d.sampler.pitch, 24.0);
        set_channel_pitch(&mut d, -3.5);
        assert_eq!(d.sampler.pitch, -3.5);
        set_pitch_range(&mut d, 99.0);
        assert_eq!(d.misc.pitch_range, 48);
        set_pitch_range(&mut d, -4.0);
        assert_eq!(d.misc.pitch_range, 0);
        assert_eq!(pitch_text(1.5), "150 cents");
    }

    #[test]
    fn track_text_names_the_insert() {
        let mut song = Song::default();
        assert_eq!(track_text(&song, 0), "Master");
        song.mixer.push(MixerTrack::default()); // Master
        song.mixer.push(MixerTrack { name: "Drums".into(), ..Default::default() });
        song.mixer.push(MixerTrack { name: "Insert 2".into(), ..Default::default() });
        assert_eq!(track_text(&song, 1), "1 · Drums");
        assert_eq!(track_text(&song, 2), "2");
        assert_eq!(track_text(&song, 9), "9");
    }

    #[test]
    fn header_layout_is_fl_s_places() {
        let (on, cells) = header_layout(232);
        assert_eq!(on, 3);
        assert_eq!(cells[0], (35, 34));
        assert_eq!(cells[3], (140, 32));
        assert_eq!(cells[4], (180, 46));
        // RANGE never overlaps PITCH (round 190oj)
        assert!(cells[3].0 >= cells[2].0 + cells[2].1);
    }

    #[test]
    fn effect_on_and_mix() {
        let mut song = Song::default();
        song.mixer.push(MixerTrack::default());
        song.mixer[0].effects.push(Default::default());
        song.mixer[0].effects[0].enabled = false;
        assert!(!effect_on(&song, 0, 0));
        toggle_effect_on(&mut song, 0, 0);
        assert!(effect_on(&song, 0, 0));
        set_effect_mix(&mut song, 0, 0, 2.0);
        assert_eq!(song.mixer[0].effects[0].mix, 1.0);
        set_effect_mix(&mut song, 0, 0, -1.0);
        assert_eq!(song.mixer[0].effects[0].mix, 0.0);
        set_effect_mix(&mut song, 9, 0, 0.5); // no such track: nothing
        assert!(!effect_on(&song, 0, 4));
    }

    #[test]
    fn channel_on_led_mutes() {
        let mut d = ChannelDef::default();
        toggle_channel_on(&mut d);
        assert!(d.muted);
        toggle_channel_on(&mut d);
        assert!(!d.muted);
    }
}
