//! Port of `src/core/NewClipColours.h`: FL's Theme › Options › "Audio and automation clips
//! use note colors" (round 190od, issue #239).
//!
//! With the option on, a new audio clip channel or automation clip that has no colour takes
//! a random one of the theme's 16 note colours. The Theme settings page sets the switch and
//! the colours; `AudioEngine::editSong` colours what an edit added. No JUCE.

use std::sync::Mutex;

use lynx_core::song::Song;
use lynx_core::song::channel::InstrumentKind;

pub const COUNT: usize = 16;

/// The theme switch, the 16 note colours and the picker's random source: C++'s
/// `std::minstd_rand` (multiplier 48271, modulus 2^31 - 1), seeded 190.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub on: bool,
    pub colours: [u32; COUNT],
    random: u32,
}

impl State {
    pub const fn new() -> Self {
        Self {
            on: false,
            colours: [0; COUNT],
            random: 190,
        }
    }

    pub fn set(&mut self, on: bool, colours: [u32; COUNT]) {
        self.on = on;
        self.colours = colours;
    }

    fn next_random(&mut self) -> u32 {
        self.random = (self.random as u64 * 48271 % 2_147_483_647) as u32;
        self.random
    }

    pub fn pick(&mut self) -> u32 {
        let idx = (self.next_random() % COUNT as u32) as usize;
        self.colours[idx] | 0xff00_0000
    }

    /// After an edit: the audio clip channels at or past `channels_before` and the
    /// automation clips at or past `automations_before` that have no colour take a note
    /// colour. Returns how many were coloured.
    pub fn colour_new(&mut self, song: &mut Song, channels_before: usize, automations_before: usize) -> i32 {
        if !self.on {
            return 0;
        }
        let mut coloured = 0;
        for c in channels_before..song.channels.size() {
            if song.channels[c].instrument == InstrumentKind::AudioClip && song.channels[c].colour == 0 {
                song.channels[c].colour = self.pick();
                coloured += 1;
            }
        }
        for a in automations_before..song.automations.size() {
            if song.automations[a].colour == 0 {
                song.automations[a].colour = self.pick();
                coloured += 1;
            }
        }
        coloured
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

static STATE: Mutex<State> = Mutex::new(State::new()); // (the message thread: theme page and editSong)

pub fn set(on: bool, colours: [u32; COUNT]) {
    STATE.lock().unwrap().set(on, colours);
}

pub fn pick() -> u32 {
    STATE.lock().unwrap().pick()
}

/// The global-state form, as in the C++ (`colourNew`).
pub fn colour_new(song: &mut Song, channels_before: usize, automations_before: usize) -> i32 {
    STATE
        .lock()
        .unwrap()
        .colour_new(song, channels_before, automations_before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::automation::Automation;

    // tests/Issues190odTests.inc: issues190od_new_clips_use_note_colours
    #[test]
    fn issues190od_new_clips_use_note_colours() {
        let mut notes = [0u32; COUNT];
        for (i, n) in notes.iter_mut().enumerate() {
            *n = 0xff10_0000 + i as u32;
        }
        let mut song = Song::make_default();
        let channels = song.channels.size();
        let automations = song.automations.size();
        song.channels.push(ChannelDef {
            instrument: InstrumentKind::AudioClip,
            ..Default::default()
        });
        song.channels.push(ChannelDef {
            instrument: InstrumentKind::Synth,
            ..Default::default()
        });
        song.automations.push(Automation::default());
        set(false, notes);
        assert_eq!(colour_new(&mut song, channels, automations), 0);
        assert_eq!(song.channels[channels].colour, 0);
        set(true, notes);
        assert_eq!(colour_new(&mut song, channels, automations), 2);
        let is_note = |c: u32| notes.contains(&c);
        assert!(is_note(song.channels[channels].colour));
        assert_eq!(song.channels[channels + 1].colour, 0);
        assert!(is_note(song.automations[automations].colour));
        // a colour already there stays; what was there before the edit stays
        song.channels[channels].colour = 0xff12_3456;
        assert_eq!(colour_new(&mut song, channels, automations + 1), 0);
        assert_eq!(song.channels[channels].colour, 0xff12_3456);
        set(false, notes);

        // pick() forces the alpha byte, whatever the palette entry holds
        let mut st = State::new();
        st.set(true, [0x00_112233; COUNT]);
        assert_eq!(st.pick(), 0xff11_2233);
    }
}
