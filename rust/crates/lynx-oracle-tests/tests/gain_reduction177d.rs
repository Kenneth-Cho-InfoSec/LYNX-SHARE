//! Translation of `pain177d_gain_reduction_meter_only_for_lynx_dynamics` from
//! `tests/Mixer177dTests.inc`, against the public `reports_gain_reduction` rule.

use lynx_core::song::mixer::EffectKind;
use lynx_core::song::mixerops::reports_gain_reduction;

#[test]
fn pain177d_gain_reduction_meter_only_for_lynx_dynamics() {
    for k in [
        EffectKind::Compressor,
        EffectKind::ApexLimiter,
        EffectKind::CrestCompressor,
        EffectKind::SentryGate,
        EffectKind::QuellDenoiser,
        EffectKind::RidgeStrip,
        EffectKind::GlowLeveler,
        EffectKind::HushDeEsser,
    ] {
        assert!(reports_gain_reduction(k), "{k:?}");
    }
    for k in [
        EffectKind::Eq,
        EffectKind::Reverb,
        EffectKind::Delay,
        EffectKind::Plugin,
        EffectKind::FruityCompressor,
    ] {
        assert!(!reports_gain_reduction(k), "{k:?}");
    }
}
