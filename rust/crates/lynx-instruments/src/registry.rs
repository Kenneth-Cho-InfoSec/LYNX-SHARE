//! The instrument factory / registry (`makeInstrument`, `makeZonedSampler`).
//!
//! The DSP engines themselves are not in this crate: they register a factory
//! here (for example the LYNX Model engine of `lynx-physmod`), or an engine is
//! left as a documented trait ([`crate::instrument::Instrument`]) boundary.
//! The framework-level instruments (MIDI Out and Layer, which make no sound of
//! their own) are built in.

use std::sync::{Arc, Mutex, OnceLock};

use lynx_core::song::InstrumentKind;

use crate::instrument::{Instrument, NoteIdentity};
use crate::sample::{LoadedZone, SampleData};

/// A factory: an engine's instrument, or None when it cannot be built.
pub type Factory = fn(Option<Arc<SampleData>>) -> Option<Box<dyn Instrument>>;
/// A multi-sample sampler factory.
pub type ZonedSamplerFactory = fn(Vec<LoadedZone>) -> Option<Box<dyn Instrument>>;

fn factories() -> &'static Mutex<Vec<(InstrumentKind, Factory)>> {
    static FACTORIES: OnceLock<Mutex<Vec<(InstrumentKind, Factory)>>> = OnceLock::new();
    FACTORIES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Registers (or, with None, removes) an engine's factory.
pub fn register_instrument(kind: InstrumentKind, factory: Option<Factory>) {
    let mut list = factories().lock().unwrap();
    list.retain(|(k, _)| *k != kind);
    if let Some(f) = factory {
        list.push((kind, f));
    }
}

/// Kinds this crate builds itself (the C++ `makeInstrument` dispatch for them).
fn is_builtin(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Kick
            | InstrumentKind::Snare
            | InstrumentKind::Hat
            | InstrumentKind::Clap
            | InstrumentKind::Synth
            | InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Controller
            | InstrumentKind::Fruityslicer
            | InstrumentKind::MidiOut
            | InstrumentKind::Layer
    )
}

pub fn has_instrument(kind: InstrumentKind) -> bool {
    is_builtin(kind) || factories().lock().unwrap().iter().any(|(k, _)| *k == kind)
}

/// `makeInstrument`: a registered engine factory wins; else the built-in
/// instruments of this crate (drums, synth, sampler/audio-clip, controller,
/// Fruity Slicer = the sampler, MIDI Out/Layer). None: an engine crate must
/// register a factory for that kind.
pub fn make_instrument(kind: InstrumentKind, sample: Option<Arc<SampleData>>) -> Option<Box<dyn Instrument>> {
    if let Some((_, f)) = factories().lock().unwrap().iter().find(|(k, _)| *k == kind) {
        return f(sample);
    }
    match kind {
        InstrumentKind::Kick | InstrumentKind::Snare | InstrumentKind::Hat | InstrumentKind::Clap => {
            Some(Box::new(crate::drum::DrumInstrument::new(kind)))
        }
        InstrumentKind::Synth => Some(Box::new(crate::synth::SynthInstrument::new())),
        InstrumentKind::Sampler => Some(Box::new(crate::sampler::SamplerInstrument::new(sample, false))),
        InstrumentKind::Fruityslicer => {
            Some(Box::new(crate::sampler::SamplerInstrument::with_slicer(sample, true)))
        }
        InstrumentKind::AudioClip => Some(Box::new(crate::sampler::SamplerInstrument::new(sample, true))),
        InstrumentKind::Controller => Some(Box::new(crate::controller::ControllerInstrument::new())),
        InstrumentKind::MidiOut | InstrumentKind::Layer => Some(Box::new(MidiOutInstrument::new())),
        _ => None,
    }
}

fn zoned_factory() -> &'static Mutex<Option<ZonedSamplerFactory>> {
    static F: OnceLock<Mutex<Option<ZonedSamplerFactory>>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(None))
}

/// Registers (or clears) the multi-sample sampler factory.
pub fn register_zoned_sampler(factory: Option<ZonedSamplerFactory>) {
    *zoned_factory().lock().unwrap() = factory;
}

/// `makeZonedSampler`: the registered factory if any, else the built-in
/// multi-sample `SamplerInstrument`.
pub fn make_zoned_sampler(zones: Vec<LoadedZone>) -> Option<Box<dyn Instrument>> {
    if let Some(f) = *zoned_factory().lock().unwrap() {
        return f(zones);
    }
    let mut s = crate::sampler::SamplerInstrument::new(None, false);
    s.set_zones(zones);
    Some(Box::new(s))
}

/// The C++ `MidiOutInstrument`: it makes no sound itself (its notes are routed
/// to the plugins on its port by the renderer). A Layer's notes go to its
/// children, so it uses the same silent instrument.
#[derive(Clone, Copy, Debug, Default)]
pub struct MidiOutInstrument {
    identity: NoteIdentity,
}

impl MidiOutInstrument {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Instrument for MidiOutInstrument {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn note_on(&mut self, _key: i32, _velocity: f32) {}
    fn note_off(&mut self, _key: i32) {}
    fn all_notes_off(&mut self) {}
    fn render(&mut self, _left: &mut [f32], _right: &mut [f32], _n: usize, _gain_left: f32, _gain_right: f32) {}
    fn idle(&self) -> bool {
        true
    }
    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}
