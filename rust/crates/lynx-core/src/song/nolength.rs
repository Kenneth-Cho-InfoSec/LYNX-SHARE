//! FL's notes of no length. Port of `src/core/NoLength.h`.

use super::channel::{ChannelDef, InstrumentKind};
use super::note::Note;
use super::stepslide;
use super::meter::TICKS_PER_STEP;

pub fn is(n: &Note) -> bool {
    n.held_step() || stepslide::is(n)
}

// FL's "Discard lengths" on one note; true when it changed.
pub fn make(n: &mut Note) -> bool {
    if is(n) {
        return false;
    }
    if n.slide {
        stepslide::make(n);
    } else {
        n.held = true;
        n.length = TICKS_PER_STEP;
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    UntilNextNote,
    NoOff,
    OneStep,
}

pub fn rule_for(c: Option<&ChannelDef>) -> Rule {
    let Some(c) = c else {
        return Rule::UntilNextNote;
    };
    if c.instrument == InstrumentKind::Layer {
        return Rule::OneStep;
    }
    if (c.instrument == InstrumentKind::Sampler || c.instrument == InstrumentKind::AudioClip)
        && c.fl_origin.empty()
        && !c.sampler.fl_velocity_law
    {
        return Rule::NoOff;
    }
    Rule::UntilNextNote
}

pub const PILL_WIDTH: f32 = stepslide::PILL_WIDTH;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_lengths() {
        let mut n = Note::default();
        assert!(!is(&n));
        assert!(make(&mut n));
        assert!(is(&n));
        assert_eq!(n.length, TICKS_PER_STEP);
        assert!(!make(&mut n));
        let mut slide = Note { slide: true, ..Default::default() };
        assert!(make(&mut slide));
        assert!(stepslide::is(&slide));
    }

    #[test]
    fn rule_follows_the_channel() {
        assert_eq!(rule_for(None), Rule::UntilNextNote);
        let layer = ChannelDef { instrument: InstrumentKind::Layer, ..Default::default() };
        assert_eq!(rule_for(Some(&layer)), Rule::OneStep);
        let sampler = ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() };
        assert_eq!(rule_for(Some(&sampler)), Rule::NoOff);
        let mut fl_sampler = sampler.clone();
        fl_sampler.sampler.fl_velocity_law = true;
        assert_eq!(rule_for(Some(&fl_sampler)), Rule::UntilNextNote);
        let audio = ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() };
        assert_eq!(rule_for(Some(&audio)), Rule::NoOff);
        let synth = ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() };
        assert_eq!(rule_for(Some(&synth)), Rule::UntilNextNote);
    }
}
