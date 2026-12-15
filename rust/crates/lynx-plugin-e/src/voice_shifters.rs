//! Port of the shifter planning of `RackState::build` in `src/core/RackRenderer.cpp` (round 190gn, A1): which
//! keep-pitch channels need voice pitch shifters, and how many fresh ones the rack's stock keeps ready.
//!
//! The instruments, their `longestVoiceSeconds`, `pitchShiftersHeld`, the `ShifterStock` itself and the audio thread
//! stay the engine's. What is pure is here:
//! - [`shifts`]: a channel whose voices can be transposed (a sampler or audio clip that keeps its pitch, or one with a
//!   pitched clip);
//! - [`shifter_kind`]: the stock kind of a stretch method (its analysis block: 100 / 80 ms);
//! - [`plan_shifter_reserve`]: the build's reserve per kind - a running instrument reserves what the song wants
//!   beyond what it holds, a fresh one is given its need directly - and the stock's target (`liveReserve` plus the
//!   reserve of every kind in use, 0 for the rest).

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::song::Song;
use lynx_core::song::values::StretchMethod;

use crate::voices::clip_shift_wanted;

/// `ShifterStock::kinds`: by the method's analysis block.
pub const SHIFTER_KINDS: usize = 2;
/// `ShifterStock::liveReserve`: a chord a keyboard plays beyond the song.
pub const LIVE_RESERVE: i32 = 4;

/// `ShifterStock::kindOf`: transients and beats analyse 80 ms (kind 1), every other method 100 ms (kind 0).
pub fn shifter_kind(method: StretchMethod) -> usize {
    match method {
        StretchMethod::Transients | StretchMethod::Beats => 1,
        _ => 0,
    }
}

/// Whether channel `c`'s voices can be transposed: a sampler or audio clip that keeps its pitch, or an audio clip
/// with a pitched clip (FL 2026's keys 7/8). No such channel, false.
pub fn shifts(song: &Song, c: usize) -> bool {
    if c >= song.channels.size() {
        return false;
    }
    let channel = &song.channels[c];
    (channel.instrument == InstrumentKind::Sampler || channel.instrument == InstrumentKind::AudioClip)
        && (channel.sampler.keep_pitch || clip_shift_wanted(song, c))
}

/// One kept-pitch channel as the build's shifter plan sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShifterChannelUse {
    pub kind: usize,
    /// `voicesAtOnce (song, plan, i, instrument->longestVoiceSeconds())`
    pub need: i32,
    /// `instrument->pitchShiftersHeld()`
    pub held: i32,
    /// A newly built instrument: it is given `need` shifters now instead of reserving them.
    pub fresh: bool,
}

/// The build's shifter plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShifterReserve {
    /// What running instruments want beyond what they hold, per kind.
    pub reserve: [i32; SHIFTER_KINDS],
    /// `stock.setReserve (k, used[k] ? liveReserve + reserve[k] : 0)`.
    pub set: [i32; SHIFTER_KINDS],
}

/// The reserve of each kind and the stock's target, from the channels the build plans.
pub fn plan_shifter_reserve(uses: &[ShifterChannelUse]) -> ShifterReserve {
    let mut reserve = [0i32; SHIFTER_KINDS];
    let mut used = [false; SHIFTER_KINDS];
    for use_ in uses {
        if use_.kind >= SHIFTER_KINDS {
            continue;
        }
        if !use_.fresh {
            reserve[use_.kind] += (use_.need - use_.held).max(0);
        }
        used[use_.kind] = true;
    }
    let mut set = [0i32; SHIFTER_KINDS];
    for k in 0..SHIFTER_KINDS {
        set[k] = if used[k] { LIVE_RESERVE + reserve[k] } else { 0 };
    }
    ShifterReserve { reserve, set }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::{Clip, ClipKind};
    use lynx_core::song::values::StretchMethod;
    use lynx_core::song::Song;

    #[test]
    fn the_kind_follows_the_analysis_block_of_the_method() {
        // tests/Ram190gnTests.inc: two kinds, by the method's analysis block (100 / 80 ms)
        for method in [
            StretchMethod::General,
            StretchMethod::Mono,
            StretchMethod::Tones,
            StretchMethod::Texture,
            StretchMethod::Complex,
        ] {
            assert_eq!(shifter_kind(method), 0);
        }
        assert_eq!(shifter_kind(StretchMethod::Transients), 1);
        assert_eq!(shifter_kind(StretchMethod::Beats), 1);
    }

    #[test]
    fn a_keep_pitch_channel_or_a_pitched_clip_shifts() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::Sampler, ..ChannelDef::default() });
        assert!(!shifts(&song, 0)); // resamples: no shifter
        song.channels.edit()[0].sampler.keep_pitch = true;
        assert!(shifts(&song, 0));
        // a synth never shifts, even with keep pitch set
        song.channels.edit()[0].instrument = InstrumentKind::Synth;
        assert!(!shifts(&song, 0));
        // an audio clip channel with a pitched clip shifts without keep pitch
        song.channels.edit()[0].instrument = InstrumentKind::AudioClip;
        song.channels.edit()[0].sampler.keep_pitch = false;
        assert!(!shifts(&song, 0));
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, pitch: 2.0, ..Clip::default() });
        assert!(shifts(&song, 0));
        assert!(!shifts(&song, 1)); // no such channel
    }

    fn use_(kind: usize, need: i32, held: i32, fresh: bool) -> ShifterChannelUse {
        ShifterChannelUse { kind, need, held, fresh }
    }

    #[test]
    fn a_running_instrument_reserves_what_it_does_not_hold() {
        let plan = plan_shifter_reserve(&[use_(0, 5, 2, false)]);
        assert_eq!(plan.reserve, [3, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE + 3, 0]);
        // it already holds enough (or more): nothing to reserve, the live chord still is
        let plan = plan_shifter_reserve(&[use_(0, 2, 5, false)]);
        assert_eq!(plan.reserve, [0, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE, 0]);
    }

    #[test]
    fn a_fresh_instrument_is_given_its_need_and_reserves_nothing() {
        // tests/Ram190gnTests.inc: the fresh one takes `need` from the plan, the stock keeps the live reserve
        let plan = plan_shifter_reserve(&[use_(0, 3, 0, true)]);
        assert_eq!(plan.reserve, [0, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE, 0]);
    }

    #[test]
    fn kinds_are_reserved_separately_and_only_the_used_ones() {
        let plan = plan_shifter_reserve(&[use_(0, 2, 0, false), use_(1, 4, 1, false), use_(0, 3, 1, false)]);
        assert_eq!(plan.reserve, [4, 3]);
        assert_eq!(plan.set, [LIVE_RESERVE + 4, LIVE_RESERVE + 3]);
        // no channel: neither kind is kept
        let plan = plan_shifter_reserve(&[]);
        assert_eq!(plan.reserve, [0, 0]);
        assert_eq!(plan.set, [0, 0]);
        // only kind 1
        let plan = plan_shifter_reserve(&[use_(1, 1, 0, false)]);
        assert_eq!(plan.set, [0, LIVE_RESERVE + 1]);
    }

    #[test]
    fn a_channel_without_notes_keeps_only_the_live_reserve() {
        // tests/Ram190gnTests.inc: nothing in the song -> the stock's target is liveReserve
        let plan = plan_shifter_reserve(&[use_(0, 0, 0, false)]);
        assert_eq!(plan.set[0], LIVE_RESERVE);
        // and the three keyboard voices taken from it leave liveReserve - 3 ready
        let taken = 3;
        assert_eq!(plan.set[0] - taken, LIVE_RESERVE - taken);
    }

    #[test]
    fn a_fresh_channel_marks_its_kind_used_beside_a_running_one() {
        // the fresh one reserves nothing, but its kind still keeps the live chord
        let plan = plan_shifter_reserve(&[use_(0, 3, 0, true), use_(0, 5, 2, false)]);
        assert_eq!(plan.reserve, [3, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE + 3, 0]);
        let plan = plan_shifter_reserve(&[use_(1, 3, 0, true)]);
        assert_eq!(plan.reserve, [0, 0]);
        assert_eq!(plan.set, [0, LIVE_RESERVE]);
    }

    #[test]
    fn a_deficit_never_goes_below_zero() {
        // max(0, need - held): holding more than the song wants adds nothing...
        let plan = plan_shifter_reserve(&[use_(0, 1, 9, false)]);
        assert_eq!(plan.reserve, [0, 0]);
        // ...and a channel that needs less than nothing is no deficit either
        let plan = plan_shifter_reserve(&[use_(0, -2, 0, false)]);
        assert_eq!(plan.reserve, [0, 0]);
        // a held count below zero is a deficit like any other
        let plan = plan_shifter_reserve(&[use_(0, 1, -3, false)]);
        assert_eq!(plan.reserve, [4, 0]);
    }

    #[test]
    fn a_pitched_clip_of_another_channel_does_not_shift() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..ChannelDef::default() });
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..ChannelDef::default() });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 1, pitch: 2.0, ..Clip::default() });
        assert!(!shifts(&song, 0));
        assert!(shifts(&song, 1));
        // an unpitched clip shifts nothing, and keep pitch wins over the clip
        song.playlist[0].pitch = 0.0;
        assert!(!shifts(&song, 1));
        song.channels.edit()[1].sampler.keep_pitch = true;
        assert!(shifts(&song, 1));
    }

    #[test]
    fn a_sampler_does_not_take_the_clip_pitch_route() {
        // clipShiftWanted needs an audio clip channel: a sampler's pitched clip is not it
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::Sampler, ..ChannelDef::default() });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, pitch: 2.0, ..Clip::default() });
        assert!(!shifts(&song, 0));
        song.channels.edit()[0].sampler.keep_pitch = true;
        assert!(shifts(&song, 0));
    }

    #[test]
    fn keep_pitch_and_the_clip_route_are_separate_reasons() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..ChannelDef::default() });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, pitch: 2.0, ..Clip::default() });
        assert!(shifts(&song, 0) && clip_shift_wanted(&song, 0));
        // keep pitch alone still shifts, but the clip route is off
        song.channels.edit()[0].sampler.keep_pitch = true;
        assert!(shifts(&song, 0) && !clip_shift_wanted(&song, 0));
        // a pattern clip's pitch is not the clip route (only an audio clip's is)
        song.channels.edit()[0].sampler.keep_pitch = false;
        song.playlist[0].kind = ClipKind::Pattern;
        assert!(!clip_shift_wanted(&song, 0) && !shifts(&song, 0));
    }

    #[test]
    fn a_fresh_channel_never_reserves_whatever_it_holds() {
        // the fresh branch gives it `need` now and skips the reserve, held or not
        let plan = plan_shifter_reserve(&[use_(0, 5, 2, true), use_(0, 3, 0, true)]);
        assert_eq!(plan.reserve, [0, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE, 0]);
        // a running one next to them still reserves its own deficit
        let plan = plan_shifter_reserve(&[use_(0, 5, 2, true), use_(0, 4, 1, false)]);
        assert_eq!(plan.reserve, [3, 0]);
        assert_eq!(plan.set, [LIVE_RESERVE + 3, 0]);
    }
}
