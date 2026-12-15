//! Port of the voice analysis of `src/core/RackRenderer.cpp`: [`clip_shift_wanted`] (a resampling audio-clip
//! channel with a pitched clip needs the shifters), [`voice_plan`] (the song as the analysis reads it, once per
//! build) and [`voices_at_once`] (round 190gn: how many voices of a channel can sound at once, the bound for its
//! pitch shifters).
//!
//! `VoicePlan` and the two functions are pure song analysis: they read the `Song` model only. The instrument's
//! `longestVoiceSeconds`, the live keyboard reserve and the shifter stock itself stay the engine's.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::meter::PPQ;
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;
use lynx_core::song::{patternblocks, tempomap};

/// Whether an audio clip channel that resamples but has a clip of its own pitch (FL 2026's keys 7/8) needs the
/// shifters.
pub fn clip_shift_wanted(song: &Song, channel: usize) -> bool {
    if channel >= song.channels.size()
        || song.channels[channel].instrument != InstrumentKind::AudioClip
        || song.channels[channel].sampler.keep_pitch
    {
        return false;
    }
    song.playlist
        .iter()
        .any(|c| c.kind == ClipKind::Audio && c.channel == channel as i32 && c.pitch != 0.0)
}

/// Each pattern's notes by channel: `(channel, note index)`, sorted by channel.
pub fn notes_by_channel(patterns: &[Pattern]) -> Vec<Vec<(i32, u32)>> {
    let mut index = Vec::with_capacity(patterns.len());
    for pattern in patterns {
        let mut list: Vec<(i32, u32)> =
            pattern.notes.iter().enumerate().map(|(k, n)| (n.channel, k as u32)).collect();
        // the pairs are unique: skipping the sort of an already ordered list gives the same list
        if !list.windows(2).all(|w| w[0].0 <= w[1].0) {
            list.sort();
        }
        index.push(list);
    }
    index
}

/// The song as the voice analysis reads it (once per build): Pattern Blocks expanded into their clips, the fastest
/// tempo in ticks per second, and each pattern's notes by channel.
#[derive(Clone, Debug, Default)]
pub struct VoicePlan {
    /// `None`: the song itself.
    pub expanded: Option<Song>,
    /// At the fastest tempo; 0 = unknown (a pattern's own tempo lane).
    pub ticks_per_second: f64,
    /// The played song's patterns (the expanded song when Pattern Blocks are on), notes by channel.
    pub played_notes: Vec<Vec<(i32, u32)>>,
    /// The song's own patterns, notes by channel.
    pub song_notes: Vec<Vec<(i32, u32)>>,
}

pub fn voice_plan(song: &Song) -> VoicePlan {
    let mut plan = VoicePlan::default();
    if patternblocks::active(song) {
        let mut expanded = song.clone();
        patternblocks::expand_song(&mut expanded);
        plan.expanded = Some(expanded);
    }
    let mut bpm = song.bpm.max(1.0);
    if tempomap::active(song) {
        if song.mode != PlayMode::Song {
            return plan;
        }
        let length = PPQ.max(song.song_length()) as f64;
        let clips = tempomap::tempo_clips(song);
        let mut t = 0.0;
        while t <= length {
            bpm = bpm.max(tempomap::tempo_at_in(song, &clips, t));
            t += PPQ as f64 / 16.0;
        }
        bpm *= 1.01;
    }
    plan.ticks_per_second = bpm * PPQ as f64 / 60.0;
    plan.song_notes = notes_by_channel(&song.patterns);
    if let Some(expanded) = &plan.expanded {
        plan.played_notes = notes_by_channel(&expanded.patterns);
    }
    plan
}

/// Round 190gn: how many voices of channel `c` can sound at once, a bound for the pitch shifters it can use (at
/// most 8). Every note the song can play lasts at most `voice_seconds`, an audio clip of the channel at most its
/// length, and the intervals are counted with a quarter beat of slack each side at the fastest tempo. A channel
/// whose notes can come from elsewhere (an arpeggiator) or whose voices have no bound keeps all 8.
pub fn voices_at_once(song: &Song, plan: &VoicePlan, c: usize, voice_seconds: f64) -> i32 {
    const ALL: i32 = 8;
    if c >= song.channels.size()
        || !voice_seconds.is_finite()
        || song.channels[c].arp.enabled()
        || plan.ticks_per_second <= 0.0
    {
        return ALL;
    }
    let channel = &song.channels[c];
    let ticks_per_second = plan.ticks_per_second;
    // the channel's Time > Shift moves every note later
    let slack = PPQ as f64 / 4.0 + (channel.misc.shift_beats as f64 * PPQ as f64).max(0.0);
    let voice_ticks = voice_seconds * ticks_per_second;

    // VFX note processors send notes to other channels by port: not followed here, 8
    if song.channels.iter().any(|other| other.instrument == InstrumentKind::Vfx) {
        return ALL;
    }

    // the channels whose notes play this one: itself, and every Layer (in turn) that has it as a child
    let mut plays = vec![false; song.channels.size()];
    plays[c] = true;
    let mut grew = true;
    while grew {
        grew = false;
        for l in 0..song.channels.size() {
            if plays[l] || song.channels[l].instrument != InstrumentKind::Layer {
                continue;
            }
            for &child in &song.channels[l].layer.children {
                if child >= 0 && (child as usize) < plays.len() && plays[child as usize] {
                    if song.channels[l].arp.enabled() {
                        return ALL;
                    }
                    plays[l] = true;
                    grew = true;
                    break;
                }
            }
        }
    }
    let of_channel = |n: &Note| {
        n.channel >= 0 && (n.channel as usize) < plays.len() && plays[n.channel as usize] && !n.slide
    };
    let echo_settings = &channel.misc.echo;
    let echo = if echo_settings.enabled() {
        echo_settings.echoes.clamp(0, 64) * if echo_settings.fat { 2 } else { 1 }
    } else {
        0
    };
    let echo_ticks = echo_settings.time_beats as f64 * PPQ as f64;
    let fat = echo_settings.fat;

    let mut edges: Vec<(f64, i32)> = Vec::new(); // (tick, +1 start / -1 end) of one timeline
    let mut best = 0;

    let mut players = Vec::new();
    for (k, &playing) in plays.iter().enumerate() {
        if playing {
            players.push(k as i32);
        }
    }

    let played = plan.expanded.as_ref().unwrap_or(song);
    let played_notes = if plan.expanded.is_some() { &plan.played_notes } else { &plan.song_notes };

    // the song: pattern clips (with their repeats), audio clips of the channel
    for clip in played.playlist.iter() {
        if clip.kind == ClipKind::Audio
            && clip.channel >= 0
            && (clip.channel as usize) < plays.len()
            && plays[clip.channel as usize]
        {
            add_voice(&mut edges, clip.start as f64, clip.length as f64 + 0.3 * ticks_per_second, slack);
        }
        if clip.kind != ClipKind::Pattern
            || clip.pattern < 0
            || clip.pattern as usize >= played.patterns.len()
            || clip.length <= 0
        {
            continue;
        }
        let pattern = &played.patterns[clip.pattern as usize];
        let period = pattern.effective_length(played.meter()).max(1);
        let last_pass = (clip.offset + clip.length - 1) / period;
        let Some(by_channel) = played_notes.get(clip.pattern as usize) else { continue };
        for_notes(by_channel, pattern, &players, |n| {
            if !of_channel(n) {
                return;
            }
            for pass in 0..=last_pass {
                let at = n.start + pass * period;
                if pass > 0 && n.start >= period {
                    break;
                }
                if at >= clip.offset && at < clip.offset + clip.length {
                    add_note(
                        &mut edges,
                        (clip.start + at - clip.offset) as f64,
                        voice_ticks,
                        echo,
                        echo_ticks,
                        fat,
                        slack,
                    );
                }
            }
        });
    }
    count(&mut edges, &mut best);

    // pattern mode: each pattern on its own, looping
    for (p, pattern) in song.patterns.iter().enumerate() {
        let period = pattern.effective_length(song.meter()).max(1) as f64;
        let loops = (((voice_ticks + 2.0 * slack) / period).ceil() + 1.0).max(2.0);
        let mut any = false;
        if let Some(by_channel) = plan.song_notes.get(p) {
            for_notes(by_channel, pattern, &players, |n| {
                if of_channel(n) {
                    any = true;
                    // 8 loops are enough: a 9th loop runs only when voice_ticks + 2*slack > 7*period, which
                    // already makes the first 8 copies overlap at one tick (the cap this count feeds). Without
                    // the cap a huge voice length adds that many edges for a result already known to be 8.
                    let mut k = 0.0;
                    while k < loops.min(8.0) {
                        add_note(&mut edges, n.start as f64 + k * period, voice_ticks, echo, echo_ticks, fat, slack);
                        k += 1.0;
                    }
                }
            });
        }
        if any {
            count(&mut edges, &mut best);
        }
        if best >= ALL {
            break;
        }
    }

    // (not capped by the channel's Max polyphony: a note past it releases the oldest one, which still sounds)
    best.clamp(0, ALL)
}

fn add_voice(edges: &mut Vec<(f64, i32)>, start: f64, ticks: f64, slack: f64) {
    edges.push((start - slack, 1));
    edges.push((start + ticks + slack, -1));
}

fn add_note(
    edges: &mut Vec<(f64, i32)>,
    start: f64,
    voice_ticks: f64,
    echo: i32,
    echo_ticks: f64,
    fat: bool,
    slack: f64,
) {
    add_voice(edges, start, voice_ticks, slack);
    for k in 1..=echo {
        let at = if fat { (k + 1) / 2 } else { k };
        add_voice(edges, start + at as f64 * echo_ticks, voice_ticks, slack);
    }
}

fn count(edges: &mut Vec<(f64, i32)>, best: &mut i32) {
    // an end at the same tick as a start comes first
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut now = 0;
    for e in edges.iter() {
        now += e.1;
        *best = (*best).max(now);
    }
    edges.clear();
}

fn for_notes(
    by_channel: &[(i32, u32)],
    pattern: &Pattern,
    players: &[i32],
    mut f: impl FnMut(&Note),
) {
    for &ch in players {
        let from = by_channel.partition_point(|&(c, _)| c < ch);
        for &(c, index) in &by_channel[from..] {
            if c != ch {
                break;
            }
            f(&pattern.notes[index as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::automation::{
        tempo_from_value, Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvent,
        PatternEvents,
    };
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::project::PatternBlock;

    fn note(start: i64, channel: i32) -> Note {
        Note { start, channel, ..Note::default() }
    }

    fn note_song(notes: Vec<Note>, bpm: f64) -> Song {
        let mut song = Song::default();
        song.bpm = bpm;
        song.channels.push(ChannelDef::default());
        let mut pattern = Pattern::default();
        pattern.notes = CowVector::from_vec(notes);
        song.patterns.push(pattern);
        song
    }

    fn tempo_lane(events: Vec<(i64, f32)>) -> PatternEvents {
        PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            events: events.into_iter().map(|(tick, value)| PatternEvent { tick, value }).collect(),
        }
    }

    #[test]
    fn clip_shift_is_wanted_by_a_resampled_audio_clip_channel_with_a_pitched_clip() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..ChannelDef::default() });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, pitch: 2.0, ..Clip::default() });
        assert!(clip_shift_wanted(&song, 0));
        // a channel that keeps its pitch needs no shifter
        song.channels.edit()[0].sampler.keep_pitch = true;
        assert!(!clip_shift_wanted(&song, 0));
        song.channels.edit()[0].sampler.keep_pitch = false;
        // no pitched audio clip on this channel
        song.playlist.edit()[0].pitch = 0.0;
        assert!(!clip_shift_wanted(&song, 0));
        song.playlist.edit()[0].pitch = 1.0;
        song.playlist.edit()[0].channel = 1;
        assert!(!clip_shift_wanted(&song, 0));
        // no such channel, and not an audio clip channel
        assert!(!clip_shift_wanted(&song, 1));
        song.channels.edit()[0].instrument = InstrumentKind::Sampler;
        assert!(!clip_shift_wanted(&song, 0));
    }

    #[test]
    fn the_voice_plan_reads_the_fastest_tempo_and_the_patterns_notes() {
        let mut song = Song::default();
        song.bpm = 60.0;
        assert_eq!(voice_plan(&song).ticks_per_second, 960.0);
        // at least 1 BPM
        song.bpm = 0.0;
        assert_eq!(voice_plan(&song).ticks_per_second, 16.0);

        song.bpm = 60.0;
        song.patterns.push(Pattern {
            notes: CowVector::from_vec(vec![note(5, 3), note(1, 3)]),
            ..Pattern::default()
        });
        let plan = voice_plan(&song);
        assert_eq!(plan.song_notes, vec![vec![(3, 0), (3, 1)]]);
        assert!(plan.expanded.is_none());
        assert!(plan.played_notes.is_empty());
    }

    #[test]
    fn a_tempo_lane_without_a_song_position_leaves_the_tick_rate_unknown() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        song.patterns[0].events.push(tempo_lane(vec![(0, 1.0)]));
        assert!(tempomap::active(&song));
        assert_eq!(voice_plan(&song).ticks_per_second, 0.0);
    }

    #[test]
    fn a_song_mode_tempo_map_raises_the_tick_rate_to_its_fastest_tempo() {
        let mut song = Song::default();
        song.bpm = 60.0;
        song.mode = PlayMode::Song;
        song.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            points: CowVector::from_vec(vec![
                AutomationPoint { tick: 0, value: 0.25, ..Default::default() },
                AutomationPoint { tick: 960, value: 0.75, ..Default::default() },
            ]),
            ..Default::default()
        });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 960, ..Clip::default() });
        let plan = voice_plan(&song);
        let fastest = tempo_from_value(0.75).max(60.0) * 1.01;
        assert!((plan.ticks_per_second - fastest * 16.0).abs() < 1e-9);
    }

    #[test]
    fn pattern_blocks_expand_the_song_the_analysis_plays() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.pattern_blocks_on = true;
        song.blocks.push(PatternBlock { pattern: 0, start: 0, muted: false });
        let plan = voice_plan(&song);
        let expanded = plan.expanded.as_ref().unwrap();
        assert_eq!(plan.played_notes.len(), expanded.patterns.len());
        assert!(!expanded.playlist.is_empty());
    }

    #[test]
    fn overlapping_notes_bound_the_voices_and_the_stock_caps_them() {
        let song = note_song(vec![note(0, 0), note(480, 0)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        // far apart: no overlap
        let song = note_song(vec![note(0, 0), note(2000, 0)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
        // the most overlapping notes, capped at the shifter stock
        let song = note_song((0..9).map(|_| note(0, 0)).collect(), 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);
        // no notes: no voices
        let song = note_song(vec![], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 0);
    }

    #[test]
    fn a_voice_bound_is_all_eight_when_it_cannot_be_counted() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 1, 1.0), 8); // no such channel
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, f64::INFINITY), 8);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, f64::NAN), 8);
        song.channels.edit()[0].arp.direction = 1;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);

        // a VFX note processor can send notes to other channels: not followed
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.channels.push(ChannelDef { instrument: InstrumentKind::Vfx, ..ChannelDef::default() });
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);

        // no known tick rate
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        song.patterns[0].events.push(tempo_lane(vec![(0, 1.0)]));
        let plan = voice_plan(&song);
        assert_eq!(plan.ticks_per_second, 0.0);
        assert_eq!(voices_at_once(&song, &plan, 0, 1.0), 8);
    }

    #[test]
    fn a_layers_notes_play_its_children_and_an_arped_layer_is_all_eight() {
        let mut song = note_song(vec![note(0, 0), note(0, 1)], 60.0);
        song.channels.push(ChannelDef { instrument: InstrumentKind::Layer, ..ChannelDef::default() });
        song.channels.edit()[1].layer.children = vec![0];
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        // an arpeggiator on the Layer can make notes of its own
        song.channels.edit()[1].arp.direction = 1;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);
    }

    #[test]
    fn echo_repeats_add_voices() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.channels.edit()[0].misc.echo.feedback = 0.5;
        song.channels.edit()[0].misc.echo.echoes = 4;
        song.channels.edit()[0].misc.echo.time_beats = 0.25;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 5);
        // fat doubles every repeat (two taps each): capped
        song.channels.edit()[0].misc.echo.fat = true;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);
    }

    #[test]
    fn audio_clips_of_playing_channels_add_a_voice() {
        let mut song = note_song(vec![], 60.0);
        song.channels.edit()[0].instrument = InstrumentKind::AudioClip;
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 1000, ..Clip::default() });
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
        // another channel's clip is not this channel's
        song.playlist.edit()[0].channel = 1;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 0);
    }

    #[test]
    fn expanded_pattern_blocks_play_every_placed_note() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.patterns[0].length_ticks = 3840;
        song.pattern_blocks_on = true;
        for start in [0, 100, 200] {
            song.blocks.push(PatternBlock { pattern: 0, start, muted: false });
        }
        let plan = voice_plan(&song);
        assert!(plan.expanded.is_some());
        // the three placements overlap; the unexpanded pattern's own loop adds one
        assert_eq!(voices_at_once(&song, &plan, 0, 1.0), 3);
    }

    #[test]
    fn a_pattern_loops_on_its_own_when_the_song_counts_its_voices() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.patterns[0].length_ticks = 480;
        // a voice longer than the pattern: each loop overlaps the next
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 2.0), 5);
        // a short voice: the loop's voices just touch
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 0.1), 2);
    }

    #[test]
    fn muted_notes_count_and_sliding_notes_do_not() {
        let song =
            note_song(vec![Note { muted: true, ..note(0, 0) }, Note { muted: true, ..note(480, 0) }], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        let song =
            note_song(vec![Note { slide: true, ..note(0, 0) }, Note { slide: true, ..note(480, 0) }], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 0);
    }

    #[test]
    fn a_huge_voice_length_still_bounds_at_eight_without_looping_forever() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.patterns[0].length_ticks = 480;
        // the pattern-loop count would be ~1e12 without the cap; the first copies already overlap 8 ways
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0e12), 8);
        // a zero-length voice: the two notes' slack intervals just touch (an end sorts before a start): 1
        let song = note_song(vec![note(0, 0), note(480, 0)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 0.0), 1);
    }

    #[test]
    fn the_channels_time_shift_widens_the_slack() {
        let mut song = note_song(vec![note(0, 0), note(1441, 0)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
        song.channels.edit()[0].misc.shift_beats = 1.0;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        // a negative shift is clamped: it never narrows the quarter beat of slack
        song.channels.edit()[0].misc.shift_beats = -1.0;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
    }

    #[test]
    fn notes_by_channel_sorts_by_channel_and_keeps_the_note_index() {
        let mut pattern = Pattern::default();
        pattern.notes = CowVector::from_vec(vec![note(0, 2), note(0, 0), note(0, 2)]);
        assert_eq!(notes_by_channel(&[pattern]), vec![vec![(0, 1), (2, 0), (2, 2)]]);
        assert!(notes_by_channel(&[]).is_empty());
    }

    #[test]
    fn a_nested_layer_plays_its_child_and_an_unrelated_arped_layer_is_ignored() {
        let mut song = note_song(vec![note(0, 2), note(0, 2)], 60.0);
        for _ in 0..4 {
            song.channels.push(ChannelDef { instrument: InstrumentKind::Layer, ..ChannelDef::default() });
        }
        song.channels.edit()[1].layer.children = vec![0];
        song.channels.edit()[2].layer.children = vec![1]; // a layer of a layer
        song.channels.edit()[3].layer.children = vec![4]; // not on this channel's path
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        // an arpeggiator on a layer that does not play this channel changes nothing
        song.channels.edit()[3].arp.direction = 1;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 2);
        // on one that does: it can make notes of its own
        song.channels.edit()[1].arp.direction = 1;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 8);
    }

    #[test]
    fn echo_repeats_count_only_when_the_echo_is_on() {
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.channels.edit()[0].misc.echo.feedback = 0.5;
        song.channels.edit()[0].misc.echo.echoes = 4;
        song.channels.edit()[0].misc.echo.time_beats = 0.25;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 5);
        // no repeats asked: the echo is off
        song.channels.edit()[0].misc.echo.echoes = 0;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
        // no feedback: off too
        song.channels.edit()[0].misc.echo.echoes = 4;
        song.channels.edit()[0].misc.echo.feedback = 0.0;
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 1);
    }

    #[test]
    fn notes_of_channels_that_do_not_exist_are_ignored() {
        let song = note_song(vec![note(0, -1), note(0, 9)], 60.0);
        assert_eq!(voices_at_once(&song, &voice_plan(&song), 0, 1.0), 0);
    }

    #[test]
    fn a_pattern_blocks_plan_keeps_its_expansion_when_the_tempo_map_is_unknown() {
        // voice_plan expands the blocks first, then leaves the tick rate unknown for a Pattern-mode tempo map
        let mut song = note_song(vec![note(0, 0)], 60.0);
        song.pattern_blocks_on = true;
        song.blocks.push(PatternBlock { pattern: 0, start: 0, muted: false });
        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        song.patterns[0].events.push(tempo_lane(vec![(0, 1.0)]));
        let plan = voice_plan(&song);
        assert!(plan.expanded.is_some());
        assert_eq!(plan.ticks_per_second, 0.0);
    }
}
