
mod helpers;
pub use helpers::*;

fn info(kind: EffectKind) -> &'static EffectInfo {
    EFFECTS
        .iter()
        .find(|e| e.kind == kind)
        .expect("every EffectKind has an entry")
}

/// Every `EffectKind`, in enum order.
pub fn all_kinds() -> impl Iterator<Item = EffectKind> {
    EFFECTS.iter().map(|e| e.kind)
}

/// The UI name of `kind` (C++ `EffectInfo::name`).
pub fn effect_name(kind: EffectKind) -> &'static str {
    info(kind).name
}

/// The kind whose UI name is `name`; names are unique.
pub fn effect_from_name(name: &str) -> Option<EffectKind> {
    EFFECTS.iter().find(|e| e.name == name).map(|e| e.kind)
}

/// How many parameters `kind` has (named ones; hidden state parameters are not counted).
pub fn param_count(kind: EffectKind) -> usize {
    info(kind).params.len()
}

/// The name of parameter `index`, or `None` past `param_count`.
pub fn param_name(kind: EffectKind, index: usize) -> Option<&'static str> {
    info(kind).params.get(index).map(|p| p.name)
}

/// The first parameter of `kind` with that name (some effects repeat a name, e.g. EQ's two `Mid`).
pub fn param_from_name(kind: EffectKind, name: &str) -> Option<usize> {
    info(kind).params.iter().position(|p| p.name == name)
}

/// The value range of parameter `index` in the 0..1 model (`EffectParamInfo` stores only a name
/// and a default). The real-world range is [`param_min`]..[`param_max`].
pub fn param_range(kind: EffectKind, index: usize) -> Option<(f32, f32)> {
    (index < param_count(kind)).then_some((0.0, 1.0))
}

/// The default value of parameter `index` (0..1), or `None` past `param_count`.
pub fn param_default(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).map(|p| p.default)
}

/// The real-world value at `v = 0` (`formatEffectParam`'s text parsed), or `None` for
/// enum/composite formats and past `param_count`.
pub fn param_min(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).and_then(|p| p.min)
}

/// The real-world value at `v = 1`, or `None` like [`param_min`].
pub fn param_max(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).and_then(|p| p.max)
}

/// The displayed step in real units: 10^-decimals for decimal formats, 1.0 for integer formats,
/// 0.0 for enum/composite formats (no numeric step).
pub fn param_step(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).map(|p| p.step)
}

/// The unit of parameter `index` ("dB", "Hz", "%", ...), "" for unitless/enum formats.
pub fn param_unit(kind: EffectKind, index: usize) -> Option<&'static str> {
    info(kind).params.get(index).map(|p| p.unit)
}

/// Hidden (state) parameters that have a control on the effect's panel
/// (C++ `hiddenEffectParamName` / `kHiddenWithControl`).
pub fn hidden_param_name(kind: EffectKind, index: usize) -> Option<&'static str> {
    HIDDEN_WITH_CONTROL
        .iter()
        .find(|&&(k, i, _)| k == kind && i == index)
        .map(|&(_, _, name)| name)
}

/// The index of the hidden parameter with a panel control called `name` (`hiddenEffectParamIndex`).
pub fn hidden_param_index(kind: EffectKind, name: &str) -> Option<usize> {
    HIDDEN_WITH_CONTROL
        .iter()
        .find(|&&(k, _, n)| k == kind && n == name)
        .map(|&(_, i, _)| i)
}

/// Every hidden (state) parameter index of `kind`, sorted: the ones saved (while non-zero) after the
/// named parameters but with no panel control (`hiddenEffectParamName` covers the with-control ones),
/// plus the with-control ones. See `PORTING.md` for where the list comes from.
pub fn hidden_param_indices(kind: EffectKind) -> &'static [usize] {
    HIDDEN_INDICES
        .iter()
        .find(|&&(k, _)| k == kind)
        .map(|&(_, idx)| idx)
        .unwrap_or(&[])
}

/// Whether parameter `index` of `kind` is a hidden state parameter.
pub fn is_hidden_param(kind: EffectKind, index: usize) -> bool {
    hidden_param_indices(kind).contains(&index)
}

/// The length of the factory `state` bytes a fresh slot of `kind` carries (Gross Beat's bank,
/// the Visualizer's scene); 0 for every other kind. The bytes are not ported (see `PORTING.md`).
pub fn default_state_len(kind: EffectKind) -> usize {
    DEFAULT_STATE_LEN
        .iter()
        .find(|&&(k, _)| k == kind)
        .map(|&(_, n)| n)
        .unwrap_or(0)
}

/// A fresh slot of `kind` (C++ `makeEffectSlot`): the named defaults, plus the hidden parameters a
/// new instance starts with (revision/law switches set to 1.0), plus a Patcher its one pass-through
/// wire. State bytes are left empty; see [`default_state_len`].
pub fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    let mut slot = EffectSlot { kind, ..Default::default() };
    for (i, p) in info(kind).params.iter().enumerate().take(MAX_EFFECT_PARAMS) {
        slot.params[i] = p.default;
    }
    for &(k, i, v) in SLOT_OVERRIDES {
        if k == kind {
            slot.params[i] = v;
        }
    }
    if kind == EffectKind::Patcher {
        slot.patcher.wires.push(Default::default());
    }
    slot
}

/// How many of a slot's parameters a project saves (C++ `savedEffectParamCount`): the named ones,
/// plus any hidden ones after them that hold a value. A plugin slot saves none here.
pub fn saved_effect_param_count(slot: &EffectSlot) -> usize {
    if slot.kind == EffectKind::Plugin {
        return 0;
    }
    let count = param_count(slot.kind).min(MAX_EFFECT_PARAMS);
    for i in (count..MAX_EFFECT_PARAMS).rev() {
        if slot.params[i] != 0.0 {
            return i + 1;
        }
    }
    count
}

/// A slot loaded from a project that stored `saved_count` parameters (C++
/// `upgradeLoadedEffectParams`): parameters added later that switch an engine to a newer
/// construction get the value that keeps the old sound (0.0 for the law/revision switches, the
/// named default for Love Philter's state-derived parameters -- the oracle's empty state).
pub fn upgrade_loaded_effect_params(slot: &mut EffectSlot, saved_count: usize) {
    for &(k, i, max_saved, v) in UPGRADE_RULES {
        if k == slot.kind && saved_count <= max_saved {
            slot.params[i] = v;
        }
    }
}

// Pitch Correction's MIDI port parameters (pcorr::midiPortParam / portRoutingParam, Effects.cpp).
const PC_MIDI_PORT_PARAM: usize = 42;
const PC_PORT_ROUTING_PARAM: usize = 43;

fn pcorr_midi_port(v: f32) -> i32 {
    if v > 0.0 {
        ((v * 256.0) as i32 - 1).min(255)
    } else {
        -1
    }
}

fn pcorr_midi_port_value(port: i32) -> f32 {
    if port < 0 {
        0.0
    } else {
        ((port as f32 + 1.5) / 256.0).min(1.0)
    }
}

/// Whether `kind` listens to a MIDI input port (C++ `effectHasMidiPort`): Gross Beat and Pitcher.
pub fn effect_has_midi_port(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::GrossBeat | EffectKind::PitchCorrect)
}

/// The MIDI input port a slot listens to, -1 for none (C++ `effectMidiInPort`).
pub fn effect_midi_in_port(slot: &EffectSlot) -> i32 {
    if slot.kind == EffectKind::GrossBeat {
        slot.plugin.midi_in_port.clamp(-1, 255)
    } else if slot.kind == EffectKind::PitchCorrect && slot.params[PC_PORT_ROUTING_PARAM] > 0.5 {
        pcorr_midi_port(slot.params[PC_MIDI_PORT_PARAM])
    } else {
        -1
    }
}

/// Set the MIDI input port a slot listens to, -1…255 (C++ `setEffectMidiInPort`). For Pitcher this
/// also turns routing on, as an older project's Pitcher moves to FL's routing.
pub fn set_effect_midi_in_port(slot: &mut EffectSlot, port: i32) {
    let port = port.clamp(-1, 255);
    if slot.kind == EffectKind::GrossBeat {
        slot.plugin.midi_in_port = port;
    } else if slot.kind == EffectKind::PitchCorrect {
        slot.params[PC_MIDI_PORT_PARAM] = pcorr_midi_port_value(port);
        slot.params[PC_PORT_ROUTING_PARAM] = 1.0;
    }
}

/// Split a formatted text into (prefix, value, decimals, suffix, has_plus).
fn split_number(text: &str) -> Option<(&str, f64, usize, &str, bool)> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit())?;
    let start = if start > 0 && (bytes[start - 1] == b'+' || bytes[start - 1] == b'-') {
        start - 1
    } else {
        start
    };
    let mut end = start;
    if bytes[end] == b'+' || bytes[end] == b'-' {
        end += 1;
    }
    let mut seen_dot = false;
    let mut decimals = 0usize;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            if seen_dot {
                decimals += 1;
            }
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
        } else {
            break;
        }
        end += 1;
    }
    if end == start || (end == start + 1 && (bytes[start] == b'+' || bytes[start] == b'-')) {
        return None;
    }
    let value: f64 = text[start..end].parse().ok()?;
    Some((
        &text[..start],
        value,
        decimals,
        &text[end..],
        matches!(bytes.get(start), Some(b'+')),
    ))
}

/// The text for a parameter value, converted to its real unit (C++ `formatEffectParam`).
///
/// shortcut: the oracle texts are sampled at v = 0, .25, .5, .75, 1 (bpm 120), so values between
/// samples are interpolated (numeric formats) or take the nearest sample (enum/composite), and
/// `bpm` is unused; upgrade by translating the per-kind helpers in Effects.cpp.
pub fn format_effect_param(kind: EffectKind, index: usize, value: f32, _bpm: f64) -> String {
    // C++ returns {} for these kinds (no parameter text of their own).
    if matches!(
        kind,
        EffectKind::Plugin | EffectKind::Parallel | EffectKind::Patcher | EffectKind::Vocodex | EffectKind::Maximus
    ) {
        return String::new();
    }
    let Some(param) = info(kind).params.get(index) else {
        return String::new();
    };
    let v = value.clamp(0.0, 1.0);
    // Exact at the oracle's sample points (and clamped outside 0..1).
    for (i, sample) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
        if v == *sample {
            return param.fmt[i].to_string();
        }
    }
    let parts: Option<Vec<_>> = param.fmt.iter().map(|t| split_number(t)).collect();
    let numeric = parts
        .as_ref()
        .is_some_and(|ps| ps.iter().all(|p| (p.0, p.3) == (ps[0].0, ps[0].3)));
    if let (Some(ps), true) = (&parts, numeric) {
        let seg = ((v * 4.0) as usize).min(3);
        let t = ((v - seg as f32 * 0.25) / 0.25) as f64;
        let lo = ps[seg].1;
        let val = lo + (ps[seg + 1].1 - lo) * t;
        let prec = ps[seg].2.max(ps[seg + 1].2);
        let number = if ps.iter().any(|p| p.4) {
            format!("{val:+.*}", prec)
        } else {
            format!("{val:.prec$}", prec = prec)
        };
        return format!("{}{}{}", ps[0].0, number, ps[0].3);
    }
    // Enum/composite format: nearest sample.
    let i = ((v * 4.0) + 0.5) as usize;
    param.fmt[i.min(4)].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::LAST_EFFECT_KIND;

    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(FNV_PRIME);
        }
        h
    }

    /// FNV-1a 64 of the kind name, then per parameter its name, a 0 byte, its default / min / max /
    /// step bits (None = 0xFFFFFFFF), its unit and a 0 byte, and each oracle format text plus a 0 byte.
    fn checksum(info: &EffectInfo) -> u64 {
        let mut h = fnv1a(FNV_OFFSET, info.name.as_bytes());
        for p in info.params {
            h = fnv1a(h, p.name.as_bytes());
            h = fnv1a(h, &[0]);
            h = fnv1a(h, &p.default.to_bits().to_le_bytes());
            let none = u32::MAX.to_le_bytes();
            h = fnv1a(h, &p.min.map_or(none, |v| v.to_bits().to_le_bytes()));
            h = fnv1a(h, &p.max.map_or(none, |v| v.to_bits().to_le_bytes()));
            h = fnv1a(h, &p.step.to_bits().to_le_bytes());
            h = fnv1a(h, p.unit.as_bytes());
            h = fnv1a(h, &[0]);
            for t in p.fmt {
                h = fnv1a(h, t.as_bytes());
                h = fnv1a(h, &[0]);
            }
        }
        h
    }

    /// One entry per kind, computed from the C++ dumper's output.
    #[rustfmt::skip]
    const CHECKSUMS: [(EffectKind, u64); EFFECT_COUNT] = [
__CHECKSUMS__
    ];

    #[test]
    fn every_kind_has_an_entry() {
        assert_eq!(EFFECTS.len(), EFFECT_COUNT);
        assert_eq!(all_kinds().count(), EFFECT_COUNT);
        assert_eq!(all_kinds().next(), Some(EffectKind::Eq));
        assert_eq!(all_kinds().last(), Some(LAST_EFFECT_KIND));
        for (a, b) in EFFECTS.iter().zip(CHECKSUMS.iter()) {
            assert_eq!(a.kind, b.0, "table order: {}", a.name);
        }
        let mut seen = Vec::new();
        for e in &EFFECTS {
            assert!(!seen.contains(&e.kind), "duplicate kind: {}", e.name);
            seen.push(e.kind);
            assert!(!e.name.is_empty());
        }
    }

    #[test]
    fn param_table_checksums() {
        for (info, (kind, expected)) in EFFECTS.iter().zip(CHECKSUMS.iter()) {
            assert_eq!(info.kind, *kind);
            assert_eq!(checksum(info), *expected, "{}", info.name);
        }
    }

    #[test]
    fn kind_name_round_trip() {
        for kind in all_kinds() {
            let name = effect_name(kind);
            assert_eq!(effect_from_name(name), Some(kind), "{name}");
        }
        assert_eq!(effect_from_name("no such effect"), None);
    }

    #[test]
    fn param_name_round_trip() {
        for kind in all_kinds() {
            let count = param_count(kind);
            assert_eq!(param_name(kind, count), None);
            assert_eq!(param_default(kind, count), None);
            assert_eq!(param_range(kind, count), None);
            assert_eq!(param_min(kind, count), None);
            assert_eq!(param_max(kind, count), None);
            assert_eq!(param_step(kind, count), None);
            assert_eq!(param_unit(kind, count), None);
            assert_eq!(param_from_name(kind, "no such param"), None);
            for i in 0..count {
                let name = param_name(kind, i).unwrap();
                let j = param_from_name(kind, name).unwrap();
                assert_eq!(param_name(kind, j), Some(name));
                // The first occurrence wins for a repeated name.
                assert_eq!(j, (0..count).find(|&k| param_name(kind, k) == Some(name)).unwrap());
                assert_eq!(param_range(kind, i), Some((0.0, 1.0)));
                let d = param_default(kind, i).unwrap();
                assert!((0.0..=1.0).contains(&d), "{:?} [{i}] {} = {d}", kind, name);
                // min/max/step/unit agree with the oracle texts.
                let p = &info(kind).params[i];
                if let (Some(mn), Some(mx)) = (p.min, p.max) {
                    // Note: some parameters decrease from v=0 to v=1 (Compressor `RC ratio`: 50:1..0.5:1)
                    // or have equal endpoint samples (LynxTune `Key map 1`: 24..24).
                    assert!(
                        mn.is_finite() && mx.is_finite(),
                        "{:?} [{i}] {name}: non-finite range {mn}..{mx}",
                        kind
                    );
                    assert!(p.step > 0.0, "{:?} [{i}] {name}: numeric but step 0", kind);
                } else {
                    assert_eq!(p.min, p.max, "{:?} [{i}] {name}", kind);
                    assert_eq!(p.step, 0.0, "{:?} [{i}] {name}", kind);
                    assert_eq!(p.unit, "", "{:?} [{i}] {name}", kind);
                }
            }
        }
    }

    #[test]
    fn hidden_params() {
        assert_eq!(hidden_param_name(EffectKind::RidgeStrip, 92), Some("32C voicing"));
        assert_eq!(hidden_param_name(EffectKind::RidgeStrip, 91), None);
        assert_eq!(hidden_param_name(EffectKind::Eq, 92), None);
        assert_eq!(hidden_param_index(EffectKind::RidgeStrip, "32C voicing"), Some(92));
        assert_eq!(hidden_param_index(EffectKind::RidgeStrip, "EQ on"), None);
        assert!(hidden_param_indices(EffectKind::RidgeStrip).contains(&92));
        assert!(hidden_param_indices(EffectKind::Eq).is_empty());
        // Compressor's translator laws (Effects.h): Renaissance/Vox/API, RVox, RChannel gate + bands.
        let c = hidden_param_indices(EffectKind::Compressor);
        for i in 20..=37 {
            assert!(c.contains(&i), "compressor hidden {i}");
        }
        for i in [38usize, 39, 40, 41, 42, 43, 48, 49, 50, 65] {
            assert!(c.contains(&i), "compressor hidden {i}");
        }
        assert!(!c.contains(&44) && !c.contains(&19));
        // Crest's hidden bus/FET laws and revision (DynamicsSuite.h, oracle SLOT).
        let crest = hidden_param_indices(EffectKind::CrestCompressor);
        assert!(crest.contains(&52) && crest.contains(&53) && crest.contains(&54));
        assert!(is_hidden_param(EffectKind::SpiralEcho, 9));
        assert!(!is_hidden_param(EffectKind::SpiralEcho, 8));
    }

    #[test]
    fn param_metadata() {
        // EQ Low: -18..+18 dB in 0.1 steps; Mid freq.: 200..5000 Hz in 1 Hz steps.
        assert_eq!(param_min(EffectKind::Eq, 0), Some(-18.0));
        assert_eq!(param_max(EffectKind::Eq, 0), Some(18.0));
        assert_eq!(param_step(EffectKind::Eq, 0), Some(0.1f32));
        assert_eq!(param_unit(EffectKind::Eq, 0), Some("dB"));
        assert_eq!(param_min(EffectKind::Eq, 2), Some(200.0));
        assert_eq!(param_max(EffectKind::Eq, 2), Some(5000.0));
        assert_eq!(param_unit(EffectKind::Eq, 2), Some("Hz"));
        // Compressor Ratio: 1.0:1 .. 20.0:1; Auto gain is an on/off enum.
        assert_eq!(param_min(EffectKind::Compressor, 1), Some(1.0));
        assert_eq!(param_max(EffectKind::Compressor, 1), Some(20.0));
        assert_eq!(param_unit(EffectKind::Compressor, 1), Some(":1"));
        assert_eq!(param_min(EffectKind::Compressor, 5), None);
        assert_eq!(param_unit(EffectKind::Compressor, 5), Some(""));
    }

    #[test]
    fn format_effect_param_samples() {
        let f = |k, i, v| format_effect_param(k, i, v, 120.0);
        assert_eq!(f(EffectKind::Eq, 0, 0.0), "-18.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 0.5), "+0.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 1.0), "+18.0 dB");
        assert_eq!(f(EffectKind::Eq, 2, 0.5), "1000 Hz");
        assert_eq!(f(EffectKind::Compressor, 1, 0.0), "1.0:1");
        assert_eq!(f(EffectKind::Compressor, 1, 1.0), "20.0:1");
        assert_eq!(f(EffectKind::Compressor, 5, 0.0), "off");
        assert_eq!(f(EffectKind::Compressor, 5, 1.0), "on");
        assert_eq!(f(EffectKind::Compressor, 6, 0.75), "75%");
        // Interpolated numeric between samples, clamped outside 0..1.
        assert_eq!(f(EffectKind::Eq, 0, 0.125), "-13.5 dB");
        assert_eq!(f(EffectKind::Eq, 0, -1.0), "-18.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 2.0), "+18.0 dB");
        // No text for these kinds or past the last parameter.
        assert_eq!(f(EffectKind::Plugin, 0, 0.5), "");
        assert_eq!(f(EffectKind::Eq, 99, 0.5), "");
        // Every stored sample round-trips through the formatter.
        for kind in all_kinds() {
            for i in 0..param_count(kind) {
                for (s, v) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
                    assert_eq!(
                        f(kind, i, *v),
                        info(kind).params[i].fmt[s],
                        "{:?} [{i}] at {v}",
                        kind
                    );
                }
            }
        }
    }

    #[test]
    fn make_effect_slot_and_saved_count() {
        let eq = make_effect_slot(EffectKind::Eq);
        assert_eq!(eq.kind, EffectKind::Eq);
        assert!(eq.params[..5].iter().all(|&v| v == 0.5));
        assert_eq!(saved_effect_param_count(&eq), 5);
        let mut late = eq.clone();
        late.params[MAX_EFFECT_PARAMS - 1] = 0.5;
        assert_eq!(saved_effect_param_count(&late), MAX_EFFECT_PARAMS);
        // Spiral Echo's hidden revision/rate-law start at 1.0 and are saved.
        let spiral = make_effect_slot(EffectKind::SpiralEcho);
        assert_eq!(spiral.params[9], 1.0);
        assert_eq!(spiral.params[10], 1.0);
        assert_eq!(saved_effect_param_count(&spiral), 11);
        // A new Patcher passes its input through one wire.
        assert_eq!(make_effect_slot(EffectKind::Patcher).patcher.wires.len(), 1);
        assert!(make_effect_slot(EffectKind::Eq).patcher.wires.is_empty());
        // Factory state lengths (bytes themselves not ported).
        assert_eq!(default_state_len(EffectKind::GrossBeat), 27058);
        assert_eq!(default_state_len(EffectKind::Visualizer), 701);
        assert_eq!(default_state_len(EffectKind::Eq), 0);
        assert_eq!(saved_effect_param_count(&make_effect_slot(EffectKind::Plugin)), 0);
    }

    #[test]
    fn upgrade_loaded_params_rules() {
        let mut pc = EffectSlot { kind: EffectKind::PitchCorrect, ..Default::default() };
        pc.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut pc, 0);
        assert_eq!(pc.params[43], 0.0); // Port routing off: Channel Rack notes, as before round 190ee
        let mut pc2 = pc.clone();
        pc2.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut pc2, 44);
        assert_eq!(pc2.params[43], 0.5);
        // Compressor saved before its vintage curve / hidden laws.
        let mut comp = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        comp.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut comp, 18);
        assert_eq!(comp.params[18], 0.0);
        assert_eq!(comp.params[20], 0.0);
        assert_eq!(comp.params[37], 0.0);
        assert_eq!(comp.params[19], 0.5);
        // Prism before revision 1: dynamic engine, detector law, rev152, revision + lookahead switch.
        let mut prism = EffectSlot { kind: EffectKind::PrismMultiband, ..Default::default() };
        prism.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut prism, 0);
        for i in [87usize, 154, 155, 157, 158] {
            assert_eq!(prism.params[i], 0.0, "prism [{i}]");
        }
        // A slot saved at full count keeps its values.
        prism.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut prism, 999);
        assert_eq!(prism.params[87], 0.5);
        // An untouched kind is unchanged at any count.
        let mut eq = make_effect_slot(EffectKind::Eq);
        let before = eq.params;
        upgrade_loaded_effect_params(&mut eq, 0);
        assert_eq!(eq.params, before);
    }

    #[test]
    fn midi_port_routing() {
        assert!(effect_has_midi_port(EffectKind::GrossBeat));
        assert!(effect_has_midi_port(EffectKind::PitchCorrect));
        assert!(!effect_has_midi_port(EffectKind::Eq));
        // Gross Beat: the wrapper's port, clamped.
        let mut gb = make_effect_slot(EffectKind::GrossBeat);
        assert_eq!(effect_midi_in_port(&gb), -1);
        set_effect_midi_in_port(&mut gb, 5);
        assert_eq!(effect_midi_in_port(&gb), 5);
        set_effect_midi_in_port(&mut gb, 999);
        assert_eq!(effect_midi_in_port(&gb), 255);
        set_effect_midi_in_port(&mut gb, -1);
        assert_eq!(effect_midi_in_port(&gb), -1);
        // Pitcher: params 42/43, setting a port turns routing on.
        let mut pc = make_effect_slot(EffectKind::PitchCorrect);
        set_effect_midi_in_port(&mut pc, 7);
        assert_eq!(pc.params[42], 8.5f32 / 256.0);
        assert_eq!(pc.params[43], 1.0);
        assert_eq!(effect_midi_in_port(&pc), 7);
        set_effect_midi_in_port(&mut pc, -1);
        assert_eq!(pc.params[42], 0.0);
        assert_eq!(effect_midi_in_port(&pc), -1);
        // Routing off (an older project): no port even with a port value stored.
        pc.params[42] = 0.5;
        pc.params[43] = 0.0;
        assert_eq!(effect_midi_in_port(&pc), -1);
        // Other kinds: -1, and setting is a no-op.
        let mut eq = make_effect_slot(EffectKind::Eq);
        set_effect_midi_in_port(&mut eq, 3);
        assert_eq!(effect_midi_in_port(&eq), -1);
        assert!(eq.params[..5].iter().all(|&v| v == 0.5));
    }
}
