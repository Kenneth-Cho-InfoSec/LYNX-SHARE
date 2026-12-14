use lynx_core::song::mixer::EffectKind;
use lynx_effect_registry::*;
#[test]
fn probe() {
    let mut neg0 = 0;
    for kind in all_kinds() {
        for i in 0..param_count(kind) {
            let a = format_effect_param(kind, i, -0.0, 120.0);
            let b = format_effect_param(kind, i, 0.0, 120.0);
            if a != b { neg0 += 1; if neg0 <= 8 { println!("NEG0 {kind:?} [{i}] {a:?} != {b:?}"); } }
        }
    }
    println!("neg0 mismatches: {neg0}");
    for bpm in [f64::MIN_POSITIVE, 1e-300, 1e-9, 1e308, f64::MAX, 0.001] {
        for i in 0..param_count(EffectKind::PocketAutoduck) {
            let t = format_effect_param(EffectKind::PocketAutoduck, i, 0.5, bpm);
            println!("bpm {bpm:e} autoduck[{i}] = {t:?}");
        }
    }
    println!("from_name eq: {:?} EQspace: {:?} spaceEQ: {:?}", effect_from_name("eq"), effect_from_name("EQ "), effect_from_name(" EQ"));
    println!("param_from eq low: {:?}", param_from_name(EffectKind::Eq, "low"));
    for kind in [EffectKind::Eq, EffectKind::FruityPhaser] {
        println!("{kind:?} MAX: def={:?} min={:?} max={:?} step={:?} unit={:?} range={:?} hidden_name={:?} hidden_idx={:?} is_hidden={}",
            param_default(kind, usize::MAX), param_min(kind, usize::MAX), param_max(kind, usize::MAX),
            param_step(kind, usize::MAX), param_unit(kind, usize::MAX), param_range(kind, usize::MAX),
            hidden_param_name(kind, usize::MAX), hidden_param_index(kind, ""), is_hidden_param(kind, usize::MAX));
    }
    // subnormal / near-boundary values vs clamp
    for v in [-f32::MIN_POSITIVE, f32::MIN_POSITIVE, -1e-45, 1e-45] {
        let t = format_effect_param(EffectKind::PocketGate, 0, v, 120.0);
        println!("v {v:e} gate0 = {t:?}");
    }
}
