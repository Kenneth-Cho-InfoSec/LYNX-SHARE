//! Translation of `tests/ClipEnv190giTests.inc` against the public Clip-envelope API.
//! Translated: the gain law, the trim/split/own mapping, show/reset/save order and baking to automation.
//! Skipped: the render cases (RackRenderer), the FLP/ALS round trips (other modules) and the
//! Shift+drag stretch (PlaylistTrackOps is not ported here).

use lynx_core::cowvector::CowVector;
use lynx_core::song::automation::leveladjust;
use lynx_core::song::clip::split_clip;
use lynx_core::song::clipenv::{
    active, active_of, any_active, bake_to_automation, clip_tick, from_live, gain_at, gain_of, own, pan_of, reset,
    show, to_live, used_order, users, PAN_LANE, VOLUME_LANE,
};
use lynx_core::song::links::ClipEnvelope;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{AutomationPoint, ChannelDef, Clip, ClipKind, InstrumentKind, Song};

fn point(tick: i64, value: f32) -> AutomationPoint {
    AutomationPoint { tick, value, ..Default::default() }
}

// one audio clip channel playing a DC sample of 1.0 (4 s at 48 kHz) from tick 0 for 4 beats at 120 BPM (2 s)
fn dc_song() -> Song {
    let mut s = Song::default();
    s.bpm = 120.0;
    s.mode = PlayMode::Song;
    s.mixer = CowVector::from_vec(Song::default_mixer(1));
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::AudioClip;
    c.sample_path = "dc.wav".into();
    c.volume = 1.0;
    c.mixer_track = 1;
    s.channels.push(c);
    s.patterns.push(Default::default());
    s.playlist = CowVector::from_vec(vec![Clip { kind: ClipKind::Audio, channel: 0, length: lynx_core::song::meter::PPQ as i64 * 4, ..Default::default() }]);
    s
}

// a volume envelope from 1 (unity) at the clip's start down to 0.4 at its end, straight
fn ramp_song() -> Song {
    let mut s = dc_song();
    let ppq = lynx_core::song::meter::PPQ as i64;
    let e = ClipEnvelope { volume: vec![point(0, 1.0), point(ppq * 4, 0.4)], ..Default::default() };
    s.clip_envelopes.push(e);
    s.playlist.edit()[0].envelope = 0;
    s
}

#[test]
fn clipenv190gi_gain_law_is_fl_levels_adjustment() {
    assert_eq!(gain_of(1.0), 1.0);
    assert_eq!(gain_of(0.0), 0.0);
    let expected = (11.0f32.powf(0.5) - 1.0) / 10.0;
    assert!((gain_of(0.5) - expected).abs() < 1.0e-6);
    assert_eq!(pan_of(0.5), 0.0);
    assert_eq!(pan_of(0.0), -1.0);
    assert_eq!(pan_of(1.0), 1.0);
    assert_eq!(to_live(VOLUME_LANE, 0.0), -1.0);
    assert_eq!(to_live(VOLUME_LANE, 1.0), 1.0);
    assert_eq!(from_live(PAN_LANE, 0.0), 0.5); // (round 190gx: per lane, on Live's measured laws)
    let mut flat = ClipEnvelope {
        volume: vec![point(0, 1.0), point(10, 1.0)],
        pan: vec![point(0, 0.5)],
        ..Default::default()
    };
    assert!(!active(&flat));
    flat.pan[0].value = 0.3;
    assert!(active(&flat));
}

#[test]
fn clipenv190gi_envelope_stays_on_its_audio_when_trimmed_or_split() {
    let mut song = ramp_song();
    let ppq = lynx_core::song::meter::PPQ as i64;
    let e = song.clip_envelopes[0].clone();
    let at = gain_at(&e, clip_tick(&song.playlist[0], ppq as f64 * 3.0));
    // trim the start by a beat: the same song tick plays the same point of the envelope
    let mut trimmed = song.playlist[0].clone();
    trimmed.start += ppq;
    trimmed.offset += ppq;
    trimmed.length -= ppq;
    assert_eq!(gain_at(&e, clip_tick(&trimmed, ppq as f64 * 3.0)), at);
    // a split: both halves share the entry and keep the mapping; editing one gives it its own copy
    let mut head = song.playlist[0].clone();
    let rest = split_clip(&mut head, ppq * 2, 0);
    song.playlist.edit()[0] = head;
    song.playlist.push(rest);
    assert_eq!(song.playlist[1].envelope, 0);
    assert_eq!(users(&song, 0), 2);
    assert_eq!(gain_at(&song.clip_envelopes[0], clip_tick(&song.playlist[1], ppq as f64 * 3.0)), at);
    let mut second = song.playlist[1].clone();
    {
        let own_env = own(&mut song, &mut second);
        own_env.volume[1].value = 0.0;
    }
    song.playlist.edit()[1] = second;
    assert_eq!(song.playlist[1].envelope, 1);
    assert_eq!(song.playlist[0].envelope, 0);
    assert_eq!(song.clip_envelopes[0].volume[1].value, 0.4);
}

#[test]
fn clipenv190gi_show_reset_and_save_order() {
    let mut song = dc_song();
    let mut c = song.playlist[0].clone();
    show(&mut song, &mut c, PAN_LANE);
    song.playlist.edit()[0] = c.clone();
    assert_eq!(song.playlist[0].envelope, 0);
    assert_eq!(song.clip_envelopes[0].shown, PAN_LANE);
    assert_eq!(song.clip_envelopes[0].pan.len(), 2);
    assert_eq!(song.clip_envelopes[0].pan[0].value, 0.5);
    assert!(song.clip_envelopes[0].volume.is_empty());
    assert!(!active(&song.clip_envelopes[0])); // (a lane just shown changes nothing)
    song.clip_envelopes[0].pan[1].value = 1.0;
    reset(&mut song, &mut c, PAN_LANE);
    assert!(!active(&song.clip_envelopes[0]));
    assert_eq!(song.clip_envelopes[0].pan.len(), 2);
    show(&mut song, &mut c, 0);
    assert_eq!(song.clip_envelopes[0].shown, 0);
    // the save writes the used entries only, in the order of first use
    song.clip_envelopes.push(Default::default());
    song.clip_envelopes.push(Default::default());
    c.envelope = 2;
    song.playlist.edit()[0] = c;
    let mut count = 0;
    let remap = used_order(&song, Some(&mut count));
    assert_eq!(count, 1);
    assert_eq!(remap, vec![-1, -1, 0]);
    let none = dc_song();
    let mut count = 0;
    assert!(used_order(&none, Some(&mut count)).is_empty());
    assert_eq!(count, 0);
    assert!(!any_active(&none));
}

#[test]
fn clipenv190gi_flp_export_writes_fl_automate_clips_that_sound_the_same() {
    let ppq = lynx_core::song::meter::PPQ as i64;
    let mut song = ramp_song();
    song.clip_envelopes[0].pan = vec![point(0, 0.5), point(ppq * 4, 0.25)];
    let mut baked = song.clone();
    assert_eq!(bake_to_automation(&mut baked), 2);
    assert_eq!(baked.playlist[0].envelope, -1);
    assert_eq!(baked.automations.size(), 2);
    assert_eq!(baked.playlist.size(), 3);
    let vol = &baked.automations[0];
    assert_eq!(vol.target.kind, lynx_core::song::automation::AutomationTargetKind::ChannelAdjust);
    assert_eq!(vol.target.index, 0);
    assert_eq!(vol.target.param, leveladjust::VOLUME);
    assert_eq!(vol.points[0].tick, 0);
    assert!((vol.points[0].value - 0.5).abs() < 1.0e-6);
    assert!((vol.points[vol.points.size() - 2].value - 0.2).abs() < 1.0e-6);
    assert_eq!(vol.points[vol.points.size() - 1].value, 0.5); // (unity after the clip)
    assert_eq!(baked.automations[1].target.param, leveladjust::PAN);
    assert!((baked.automations[1].points[1].value - 0.25).abs() < 1.0e-6);
    assert_eq!(baked.playlist[1].kind, ClipKind::Automation);
    assert_eq!(baked.playlist[1].start, 0);
    assert_eq!(baked.playlist[1].length, ppq * 4);
    // the baked automation replaced the envelope everywhere
    assert!(active_of(&baked, &baked.playlist[0]).is_none());
}
