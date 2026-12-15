//! FL's Theme › Options › "Audio and automation clips use note colors" (round 190od, issue #239):
//! with the option on, a new audio clip channel or automation clip that has no colour takes a
//! random one of the theme's 16 note colours. Port of `core/NewClipColours.h`.

use std::sync::{Mutex, OnceLock};

use crate::song::channel::InstrumentKind;
use crate::song::song::Song;

pub const COUNT: usize = 16;

#[derive(Debug)]
pub struct State {
    pub on: bool,
    pub colours: [u32; COUNT],
    random: u32,
}

impl Default for State {
    fn default() -> Self {
        Self { on: false, colours: [0; COUNT], random: 190 }
    }
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

// std::minstd_rand: the 48271 / 2147483647 linear congruential engine.
fn next_random(x: &mut u32) -> u32 {
    *x = ((*x as u64 * 48271) % 2147483647) as u32;
    *x
}

pub fn set(on: bool, colours: [u32; COUNT]) {
    let mut s = state().lock().unwrap();
    s.on = on;
    s.colours = colours;
}

pub fn pick() -> u32 {
    let mut s = state().lock().unwrap();
    let r = next_random(&mut s.random);
    s.colours[r as usize % COUNT] | 0xff00_0000
}

// After an edit: the audio clip channels at or past `channels_before` and the automation clips at
// or past `automations_before` that have no colour take a note colour. Returns how many were
// coloured.
pub fn colour_new(song: &mut Song, channels_before: usize, automations_before: usize) -> i32 {
    if !state().lock().unwrap().on {
        return 0;
    }
    let mut coloured = 0;
    for c in channels_before..song.channels.size() {
        let ch = &mut song.channels.edit()[c];
        if ch.instrument == InstrumentKind::AudioClip && ch.colour == 0 {
            ch.colour = pick();
            coloured += 1;
        }
    }
    for a in automations_before..song.automations.size() {
        let au = &mut song.automations.edit()[a];
        if au.colour == 0 {
            au.colour = pick();
            coloured += 1;
        }
    }
    coloured
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::Automation;
    use crate::song::channel::ChannelDef;

    // issues190od_new_clips_use_note_colours
    #[test]
    fn new_clips_use_note_colours() {
        let mut notes = [0u32; COUNT];
        for (i, n) in notes.iter_mut().enumerate() {
            *n = 0xff10_0000 + i as u32;
        }
        let mut song = Song::make_default();
        let (channels, automations) = (song.channels.size(), song.automations.size());
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() });
        song.channels.push(ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() });
        song.automations.push(Automation::default());
        set(false, notes);
        assert!(colour_new(&mut song, channels, automations) == 0 && song.channels[channels].colour == 0);
        set(true, notes);
        assert_eq!(colour_new(&mut song, channels, automations), 2);
        let is_note = |c: u32| notes.contains(&c);
        assert!(is_note(song.channels[channels].colour));
        assert_eq!(song.channels[channels + 1].colour, 0);
        assert!(is_note(song.automations[automations].colour));
        // a colour already there stays; what was there before the edit stays
        song.channels.edit()[channels].colour = 0xff12_3456;
        assert!(colour_new(&mut song, channels, automations + 1) == 0 && song.channels[channels].colour == 0xff12_3456);
        set(false, notes);
    }
}
