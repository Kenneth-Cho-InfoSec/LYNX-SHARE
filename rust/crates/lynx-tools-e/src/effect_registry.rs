//! The `makeEffectSlot` / `makeEffect` registry of `src/core/Effects.{h,cpp}`, over the effect engines that are
//! ported. A kind without an engine reports why instead of crashing (see `blocked.md`).
//!
//! The C++ factory also builds effects from FL presets (`effectFromFlPreset`); the registry only maps kinds to
//! engines, so a preset import is handled by the caller when the named engine is registered.

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_dsp::aether::Air;
use lynx_dsp::apex_limiter::ApexLimiterEffect;
use lynx_dsp::effects::Effect;
use lynx_dsp::glow;
use lynx_dsp_c::stereo_fx::{
    SpreaderEffect, StereoEnhancerEffect, StereoShaperEffect, TransientProcessorEffect,
};
use lynx_dsp_e::voice_shift::Shifter;
use lynx_dsp_e::voice_tools::gemini::Gemini;
use lynx_dsp_e::voice_tools::quell::Quell;
use lynx_fx::chorus_fx::fruitychorusfx::FruityChorusEffect;
use lynx_fx::chorus_fx::hyperchorusfx::HyperChorusEffect;
use lynx_fx::chorus_fx::vintagechorusfx::VintageChorusEffect;
use lynx_fx::emphasizer_fx::EmphasizerEffect;
use lynx_fx::equo_fx::EquoEffect;
use lynx_fx::fl_legacy_fx::{
    BassBoostEffect, CenterEffect, Delay1Effect, Eq7Effect, PhaseInverterEffect,
};

type Factory = fn(&EffectSlot) -> Option<Box<dyn Effect>>;

static FACTORIES: &[(EffectKind, Factory)] = &[
    (EffectKind::StereoShaper, |_| Some(Box::new(StereoShaperEffect::new()))),
    (EffectKind::StereoEnhancer, |_| Some(Box::new(StereoEnhancerEffect::new()))),
    (EffectKind::TransientProcessor, |_| Some(Box::new(TransientProcessorEffect::new()))),
    (EffectKind::Spreader, |_| Some(Box::new(SpreaderEffect::new()))),
    (EffectKind::FlPhaseInverter, |_| Some(Box::new(PhaseInverterEffect))),
    (EffectKind::FlCenter, |_| Some(Box::new(CenterEffect::default()))),
    (EffectKind::FlBassBoost, |_| Some(Box::new(BassBoostEffect::default()))),
    (EffectKind::Fl7BandEq, |_| Some(Box::new(Eq7Effect::default()))),
    (EffectKind::FlDelay1, |_| Some(Box::new(Delay1Effect::default()))),
    (EffectKind::Emphasizer, |_| Some(Box::new(EmphasizerEffect::default()))),
    (EffectKind::FruityChorus, |_| Some(Box::new(FruityChorusEffect::default()))),
    (EffectKind::HyperChorus, |_| Some(Box::new(HyperChorusEffect::new(0)))),
    (EffectKind::VintageChorus, |_| Some(Box::new(VintageChorusEffect::new(0)))),
    (EffectKind::VoiceShift, |_| Some(Box::new(Shifter::new()))),
    (EffectKind::QuellDenoiser, |_| Some(Box::new(Quell::new(Default::default())))),
    (EffectKind::GeminiDoubler, |_| Some(Box::new(Gemini::new()))),
    (EffectKind::ApexLimiter, |_| Some(Box::new(ApexLimiterEffect::new()))),
    (EffectKind::Aether, |_| Some(Box::new(Air::new()))),
    (EffectKind::GlowLeveler, |_| Some(glow::make())),
    (EffectKind::Equo, |slot| Some(Box::new(EquoEffect::new(slot.state.as_slice())))),
];

/// A kind's default slot (`makeEffectSlot`).
pub fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    lynx_core_d::fl_effects::make_effect_slot(kind)
}

/// True when `make_effect` can build this kind.
pub fn is_available(kind: EffectKind) -> bool {
    FACTORIES.iter().any(|(k, _)| *k == kind)
}

/// The kinds with an engine, in enum order.
pub fn available_kinds() -> Vec<EffectKind> {
    let mut v: Vec<EffectKind> = FACTORIES.iter().map(|(k, _)| *k).collect();
    v.sort_by_key(|k| *k as usize);
    v
}

/// Why a kind has no engine here.
pub fn unavailable_reason(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Plugin => "hosted plug-in: the app's plug-in host is not a dependency of this crate",
        _ => "the effect engine is not ported in this crate's dependency set (see blocked.md)",
    }
}

/// `makeEffect`: a fresh engine for the slot, or the reason there is none.
pub fn make_effect(slot: &EffectSlot) -> Result<Box<dyn Effect>, &'static str> {
    for (kind, factory) in FACTORIES {
        if *kind == slot.kind {
            return factory(slot).ok_or("the effect engine could not be built from this slot");
        }
    }
    Err(unavailable_reason(slot.kind))
}
