//! FL's Control Surface and Dashboard panels: their controls and the values they publish.
//! Port of `core/ControlSurface.{h,cpp}` (the pure part; the effect / instrument factories are
//! engine-facing and the FL state parsers come with their own batch).

use super::mixer::{EffectSlot, MAX_EFFECT_PARAMS};
use super::values::{SurfaceControl, SurfaceControlKind, SurfaceMidi};

pub const MAX_OUTPUTS: i32 = 1024;
pub const MAX_SURFACE_OUTPUTS: i32 = MAX_EFFECT_PARAMS as i32;
pub fn max_outputs_of(control_surface: bool) -> i32 {
    if control_surface { MAX_SURFACE_OUTPUTS } else { MAX_OUTPUTS }
}

// The output index of control `index`'s first value (an XY pad has two: X, then Y).
pub fn first_output(controls: &[SurfaceControl], index: i32) -> i32 {
    let mut k = 0;
    for c in controls.iter().take(index.max(0) as usize) {
        k += c.outputs();
    }
    k
}

// The name of output k ("Knob 1", "XY 1 X").
pub fn output_name(controls: &[SurfaceControl], mut k: i32) -> String {
    for c in controls {
        if k < c.outputs() {
            return if c.kind == SurfaceControlKind::Xy {
                format!("{} {}", c.name, if k == 0 { "X" } else { "Y" })
            } else {
                c.name.clone()
            };
        }
        k -= c.outputs();
    }
    String::new()
}

// Sets a control's value(s) (0..1).
pub fn set_value(controls: &mut [SurfaceControl], index: i32, value: f32, value_y: f32) {
    if index < 0 || index as usize >= controls.len() {
        return;
    }
    let c = &mut controls[index as usize];
    c.value = value.clamp(0.0, 1.0);
    c.value_y = value_y.clamp(0.0, 1.0);
}

// The params of a Control Surface from its controls' values.
pub fn sync_params(slot: &mut EffectSlot) {
    let mut k = 0;
    for c in &slot.patcher.surface {
        if k < MAX_SURFACE_OUTPUTS {
            slot.params[k as usize] = c.value;
        }
        if c.kind == SurfaceControlKind::Xy && k + 1 < MAX_SURFACE_OUTPUTS {
            slot.params[(k + 1) as usize] = c.value_y;
        }
        k += c.outputs();
    }
}

pub fn set_slot_value(slot: &mut EffectSlot, index: i32, value: f32, value_y: f32) {
    set_value(&mut slot.patcher.surface, index, value, value_y);
    sync_params(slot);
}

// Adds / removes a control of a Control Surface slot, keeping the other controls' outputs in place.
pub fn add(slot: &mut EffectSlot, control: SurfaceControl) -> i32 {
    if first_output(&slot.patcher.surface, slot.patcher.surface.len() as i32) + control.outputs() > MAX_SURFACE_OUTPUTS {
        return -1;
    }
    slot.patcher.surface.push(control);
    sync_params(slot);
    slot.patcher.surface.len() as i32 - 1
}

pub fn remove(slot: &mut EffectSlot, index: i32) {
    if index < 0 || index as usize >= slot.patcher.surface.len() {
        return;
    }
    slot.patcher.surface.remove(index as usize);
    sync_params(slot);
}

// A new panel with a few controls to start from.
pub fn starter_controls() -> Vec<SurfaceControl> {
    let a = SurfaceControl { name: "Knob 1".into(), value: 0.5, x: 20.0, y: 20.0, ..Default::default() };
    let b = SurfaceControl { name: "Knob 2".into(), x: 90.0, ..a.clone() };
    vec![a, b]
}

// The raw value FL's Dashboard sends for a control's value 0..1 (its range low…high, rounded).
pub fn midi_value_of(c: &SurfaceControl, value: f32) -> i32 {
    let v = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    let raw = (c.midi_low as f64 + (c.midi_high - c.midi_low) as f64 * v as f64).round() as i32;
    raw.clamp(c.midi_low.min(c.midi_high), c.midi_low.max(c.midi_high))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiBytes {
    pub bytes: [u8; 3],
    pub size: u8,
}

fn midi_messages(c: &SurfaceControl, mut value: i32, channel: i32, out: &mut [MidiBytes; 6]) -> i32 {
    let mut n = 0usize;
    let mut put = |status: i32, d1: i32, d2: i32, size: i32, n: &mut usize| {
        out[*n] = MidiBytes { bytes: [status as u8, (d1 & 127) as u8, (d2 & 127) as u8], size: size as u8 };
        *n += 1;
    };
    let ch = channel & 15;
    let wide = c.midi_high > 127;
    value = value.max(0);
    match c.midi {
        SurfaceMidi::Cc => {
            if wide {
                // (FL sends both halves on the same CC)
                put(0xB0 | ch, c.midi_number, value >> 7, 3, &mut n);
                put(0xB0 | ch, c.midi_number, value, 3, &mut n);
            } else {
                put(0xB0 | ch, c.midi_number, value, 3, &mut n);
            }
        }
        SurfaceMidi::Rpn | SurfaceMidi::Nrpn => {
            let rpn = c.midi == SurfaceMidi::Rpn;
            put(0xB0 | ch, if rpn { 101 } else { 99 }, c.midi_number >> 7, 3, &mut n);
            put(0xB0 | ch, if rpn { 100 } else { 98 }, c.midi_number, 3, &mut n);
            if wide {
                put(0xB0 | ch, 6, value >> 7, 3, &mut n);
                put(0xB0 | ch, 38, value, 3, &mut n);
            } else {
                put(0xB0 | ch, 6, value, 3, &mut n);
            }
        }
        SurfaceMidi::Pressure => put(0xD0 | ch, value, 0, 2, &mut n),
        SurfaceMidi::Note => {
            if value == 0 {
                put(0x80 | ch, c.midi_number, 0, 3, &mut n);
            } else {
                put(0x90 | ch, c.midi_number, value, 3, &mut n);
            }
        }
        SurfaceMidi::None => {}
    }
    n as i32
}

// The MIDI messages control `c` sends for its value 0..1. Returns how many were written (≤ 6).
pub fn midi_of(c: &SurfaceControl, value: f32, channel: i32, out: &mut [MidiBytes; 6]) -> i32 {
    midi_messages(c, midi_value_of(c, value), channel, out)
}

// A Dashboard's MIDI side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DashboardMidi {
    pub channel: i32, // 0…15
    pub port: i32,    // 0…255
    pub program: i32, // the patch selector: 1…128 sends program − 1; 0 = none
    pub bank_msb: i32, // CC 0 before the program (-1 = none)
    pub bank_lsb: i32, // CC 32 (-1 = none)
}

// A Dashboard channel's settings from its state (the short one LYNX writes for a new one) or FL's defaults.
pub fn dashboard_midi(state: &[u8]) -> DashboardMidi {
    let mut s = DashboardMidi::default();
    let at = |o: usize| -> i32 {
        if o + 4 <= state.len() { i32::from_le_bytes([state[o], state[o + 1], state[o + 2], state[o + 3]]) } else { 0 }
    };
    if state.len() < 32 || at(0) != 2 {
        return s;
    }
    s.channel = at(4).clamp(0, 15);
    s.bank_msb = if (0..128).contains(&at(12)) { at(12) } else { -1 };
    s.bank_lsb = if (0..128).contains(&at(16)) { at(16) } else { -1 };
    s.port = at(24).clamp(0, 255);
    if at(28) >= 1 && state.len() >= 36 {
        s.program = at(32).clamp(0, 128);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_are_counted_in_order() {
        let controls = vec![
            SurfaceControl { name: "Knob 1".into(), ..Default::default() },
            SurfaceControl { kind: SurfaceControlKind::Xy, name: "XY 1".into(), ..Default::default() },
            SurfaceControl { name: "Knob 2".into(), ..Default::default() },
        ];
        assert_eq!(first_output(&controls, 0), 0);
        assert_eq!(first_output(&controls, 1), 1);
        assert_eq!(first_output(&controls, 2), 3);
        assert_eq!(first_output(&controls, 9), 4);
        assert_eq!(output_name(&controls, 0), "Knob 1");
        assert_eq!(output_name(&controls, 1), "XY 1 X");
        assert_eq!(output_name(&controls, 2), "XY 1 Y");
        assert_eq!(output_name(&controls, 3), "Knob 2");
        assert_eq!(output_name(&controls, 4), "");
    }

    #[test]
    fn a_control_surface_slot_publishes_its_values() {
        let mut slot = EffectSlot::default();
        let a = starter_controls();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].name, "Knob 1");
        assert_eq!(a[1].x, 90.0);
        assert_eq!(add(&mut slot, a[0].clone()), 0);
        let mut xy = a[1].clone();
        xy.kind = SurfaceControlKind::Xy;
        assert_eq!(add(&mut slot, xy), 1);
        set_slot_value(&mut slot, 0, 0.25, 0.0);
        assert_eq!(slot.params[0], 0.25);
        set_slot_value(&mut slot, 1, 0.0, 0.75);
        assert_eq!(slot.params[1], 0.0);
        assert_eq!(slot.params[2], 0.75); // (an XY pad's Y)
        set_value(&mut slot.patcher.surface, 1, 2.0, -1.0);
        assert_eq!((slot.patcher.surface[1].value, slot.patcher.surface[1].value_y), (1.0, 0.0));
        remove(&mut slot, 0);
        assert_eq!(slot.patcher.surface.len(), 1);
        sync_params(&mut slot);
        assert_eq!(slot.params[0], 1.0);
        // no room past the effect params
        let mut full = EffectSlot::default();
        for _ in 0..=MAX_SURFACE_OUTPUTS {
            full.patcher.surface.push(SurfaceControl::default());
        }
        assert_eq!(add(&mut full, SurfaceControl::default()), -1);
    }

    #[test]
    fn dashboard_midi_messages() {
        let cc = SurfaceControl { midi: SurfaceMidi::Cc, midi_number: 74, midi_low: 0, midi_high: 127, ..Default::default() };
        assert_eq!(midi_value_of(&cc, 0.5), 64);
        assert_eq!(midi_value_of(&cc, 2.0), 127);
        let mut out = [MidiBytes::default(); 6];
        assert_eq!(midi_of(&cc, 0.5, 2, &mut out), 1);
        assert_eq!(out[0], MidiBytes { bytes: [0xB2, 74, 64], size: 3 });
        // a 14-bit range sends both halves on the same CC
        let wide = SurfaceControl { midi: SurfaceMidi::Cc, midi_number: 1, midi_low: 0, midi_high: 16383, ..Default::default() };
        assert_eq!(midi_of(&wide, 1.0, 0, &mut out), 2);
        assert_eq!(out[0].bytes, [0xB0, 1, 127]);
        assert_eq!(out[1].bytes, [0xB0, 1, 127]);
        // RPN: parameter select then data entry
        let rpn = SurfaceControl { midi: SurfaceMidi::Rpn, midi_number: 300, midi_low: 0, midi_high: 127, ..Default::default() };
        assert_eq!(midi_of(&rpn, 0.0, 0, &mut out), 3);
        assert_eq!(out[0].bytes, [0xB0, 101, 2]);
        assert_eq!(out[1].bytes, [0xB0, 100, 44]);
        // note on / off, pressure
        let note = SurfaceControl { midi: SurfaceMidi::Note, midi_number: 60, midi_low: 0, midi_high: 127, ..Default::default() };
        assert_eq!(midi_of(&note, 0.0, 0, &mut out), 1);
        assert_eq!(out[0].bytes, [0x80, 60, 0]);
        assert_eq!(midi_of(&note, 1.0, 0, &mut out), 1);
        assert_eq!(out[0].bytes, [0x90, 60, 127]);
        let pressure = SurfaceControl { midi: SurfaceMidi::Pressure, midi_low: 0, midi_high: 127, ..Default::default() };
        assert_eq!(midi_of(&pressure, 0.5, 1, &mut out), 1);
        assert_eq!(out[0], MidiBytes { bytes: [0xD1, 64, 0], size: 2 });
        // a controller output sends nothing
        assert_eq!(midi_of(&SurfaceControl::default(), 0.5, 0, &mut out), 0);

        // the Dashboard state: version 2, channel, banks, port
        let mut state = vec![0u8; 36];
        state[0..4].copy_from_slice(&2i32.to_le_bytes());
        state[4..8].copy_from_slice(&9i32.to_le_bytes());
        state[12..16].copy_from_slice(&1i32.to_le_bytes());
        state[16..20].copy_from_slice(&200i32.to_le_bytes());
        state[24..28].copy_from_slice(&300i32.to_le_bytes());
        state[28..32].copy_from_slice(&1i32.to_le_bytes());
        state[32..36].copy_from_slice(&5i32.to_le_bytes());
        let d = dashboard_midi(&state);
        assert_eq!(d.channel, 9);
        assert_eq!(d.bank_msb, 1);
        assert_eq!(d.bank_lsb, -1);
        assert_eq!(d.port, 255);
        assert_eq!(d.program, 5);
        assert_eq!(dashboard_midi(&[]), DashboardMidi::default());
    }
}
