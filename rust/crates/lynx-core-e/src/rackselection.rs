//! FL's Channel rack menu items on the selected channels. Port of `core/RackSelection190ta.h`
//! (round 190ta): colour gradient / all, mute / unmute, swing mix, and the mixer tracks the
//! selected channels are routed to.

use lynx_core::song::Song;

pub fn valid(s: &Song, c: i32) -> bool {
    c >= 0 && (c as usize) < s.channels.size()
}

// Gradient...: the selected channels in rack order from `from` to `to`.
pub fn gradient(s: &mut Song, mut channels: Vec<i32>, from: u32, to: u32) {
    channels.sort_unstable();
    channels.dedup();
    channels.retain(|&c| valid(s, c));
    let n = channels.len() as i32;
    for (k, &c) in channels.iter().enumerate() {
        s.channels.edit()[c as usize].colour = crate::mixerops::gradient_colour_step(from, to, k as i32, n);
    }
}

// All...: one colour for every selected channel (0 = the theme's).
pub fn colour_all(s: &mut Song, channels: &[i32], colour: u32) {
    for &c in channels {
        if valid(s, c) {
            s.channels.edit()[c as usize].colour = colour;
        }
    }
}

pub fn set_muted(s: &mut Song, channels: &[i32], muted: bool) {
    for &c in channels {
        if valid(s, c) {
            s.channels.edit()[c as usize].muted = muted;
        }
    }
}

pub fn set_swing_mix(s: &mut Song, channels: &[i32], mix: f32) {
    for &c in channels {
        if valid(s, c) {
            s.channels.edit()[c as usize].swing_mix = mix.clamp(0.0, 1.0);
        }
    }
}

// The mixer tracks the selected channels are routed to (each once, in track order; the Master too
// when a channel goes there).
pub fn mixer_tracks_of(s: &Song, channels: &[i32]) -> Vec<i32> {
    let mut tracks = Vec::new();
    for &c in channels {
        if valid(s, c) {
            let t = s.channels[c as usize].mixer_track;
            if t >= 0 && (t as usize) < s.mixer.size() {
                tracks.push(t);
            }
        }
    }
    tracks.sort_unstable();
    tracks.dedup();
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rea033_190taTests.inc: rea190ta_rack_selection_items
    #[test]
    fn rea190ta_rack_selection_items() {
        let mut s = Song::make_default();
        while s.channels.size() < 4 {
            let first = s.channels[0].clone();
            s.channels.push(first);
        }
        while s.mixer.size() < 8 {
            let last = s.mixer[s.mixer.size() - 1].clone();
            s.mixer.push(last);
        }
        for c in 0..4usize {
            s.channels.edit()[c].mixer_track = if c == 3 { 0 } else { 6 - c as i32 }; // 6, 5, 4, Master
        }
        set_muted(&mut s, &[1, 3, 9], true);
        assert!(!s.channels[0].muted && s.channels[1].muted && !s.channels[2].muted && s.channels[3].muted);
        set_swing_mix(&mut s, &[0, 2], 1.5);
        assert_eq!(s.channels[0].swing_mix, 1.0);
        assert_eq!(s.channels[2].swing_mix, 1.0);
        set_swing_mix(&mut s, &[0], 0.5);
        assert_eq!(s.channels[0].swing_mix, 0.5);
        colour_all(&mut s, &[0, 1], 0xff112233);
        assert!(s.channels[0].colour == 0xff112233 && s.channels[1].colour == 0xff112233);
        assert_ne!(s.channels[2].colour, 0xff112233);
        // gradient: rack order whatever the selection's order; the ends are the two colours
        gradient(&mut s, vec![2, 0, 1], 0xff000000, 0xffffffff);
        assert_eq!(s.channels[0].colour, crate::mixerops::gradient_colour_step(0xff000000, 0xffffffff, 0, 3));
        assert_eq!(s.channels[2].colour, crate::mixerops::gradient_colour_step(0xff000000, 0xffffffff, 2, 3));
        // the mixer tracks of the selected channels: each once, sorted, the Master too
        assert_eq!(mixer_tracks_of(&s, &[3, 0, 1]), vec![0, 5, 6]);
        assert!(mixer_tracks_of(&s, &[]).is_empty());
    }
}
