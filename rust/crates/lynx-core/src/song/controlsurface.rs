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


// ---- FL state parsers --------------------------------------------------------------

fn read_i32(d: &[u8], o: usize) -> i32 {
    if o + 4 <= d.len() {
        i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
    } else {
        0
    }
}

fn read_f32(d: &[u8], o: usize) -> f32 {
    if o + 4 <= d.len() {
        f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
    } else {
        0.0
    }
}

fn put_i32(d: &mut [u8], o: usize, v: i32) {
    if o + 4 <= d.len() {
        d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
}

// Writes a Dashboard's MIDI settings into its state (FL's layout; a short state of LYNX's when it holds none).
pub fn write_dashboard_midi(d: &mut Vec<u8>, s: &DashboardMidi) {
    let version = read_i32(d, 0);
    let params = read_i32(d, 28);
    if version != 2 || params < 1 || d.len() < 36 {
        d.clear();
        d.resize(40, 0);
        put_i32(d, 0, 2);
        put_i32(d, 8, -1);
        put_i32(d, 28, 1);
    }
    put_i32(d, 4, s.channel.clamp(0, 15));
    put_i32(d, 12, if (0..128).contains(&s.bank_msb) { s.bank_msb } else { -1 });
    put_i32(d, 16, if (0..128).contains(&s.bank_lsb) { s.bank_lsb } else { -1 });
    put_i32(d, 24, s.port.clamp(0, 255));
    put_i32(d, 32, s.program.clamp(0, 128));
}

#[derive(Clone, Debug, Default, PartialEq)]
struct FlControl {
    type_: i32,
    name: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    outputs: Vec<(i32, f32)>, // (FL's output index, value)
}

fn read_u32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn read_u64(d: &[u8], o: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[o..o + 8]);
    u64::from_le_bytes(b)
}

fn walk_fl_controls(d: &[u8], mut pos: usize, end: usize, depth: i32, controls: &mut Vec<FlControl>, current: &mut FlControl) {
    while pos + 12 <= end {
        let id = read_u32(d, pos);
        let size = read_u64(d, pos + 4) as usize;
        if size > end - pos - 12 {
            return;
        }
        let body = pos + 12;
        let n = size;
        match id {
            0 if depth < 8 => walk_fl_controls(d, body, body + n, depth + 1, controls, current),
            0x834 if n >= 4 => {
                *current = FlControl::default();
                current.type_ = read_i32(d, body);
            }
            0x837 => {
                let mut utf8 = String::new();
                let mut k = 0;
                while k + 1 < n {
                    let c = u16::from_le_bytes([d[body + k], d[body + k + 1]]);
                    if c != 0 {
                        utf8.push(if c < 0x80 { c as u8 as char } else { '?' });
                    }
                    k += 2;
                }
                current.name = utf8;
            }
            0x838 if n >= 16 => {
                current.x = read_f32(d, body);
                current.y = read_f32(d, body + 4);
                current.w = read_f32(d, body + 8);
                current.h = read_f32(d, body + 12);
            }
            0x836 if n >= 12 => {
                let v = read_f32(d, body);
                let index = read_i32(d, body + 8);
                current.outputs.push((index, if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }));
            }
            0x835 => {
                if !current.outputs.is_empty() {
                    controls.push(current.clone());
                }
                *current = FlControl::default();
            }
            _ => {}
        }
        pos = body + n;
    }
}

fn read_fl_controls(d: &[u8]) -> Vec<FlControl> {
    let mut controls = Vec::new();
    let mut current = FlControl::default();
    if d.len() >= 16 {
        walk_fl_controls(d, 4, d.len(), 0, &mut controls, &mut current);
    }
    controls.sort_by_key(|c| c.outputs[0].0);
    controls
}

// FL's Control Surface state: the controls with their kind, name, place and value(s), in output order.
pub fn parse_fl_control_surface(state: &[u8]) -> Option<Vec<SurfaceControl>> {
    let fl = read_fl_controls(state);
    if fl.is_empty() {
        return None;
    }
    let mut controls: Vec<SurfaceControl> = Vec::new();
    let mut count: [i32; 5] = [0; 5];
    let mut min_x = 1.0e9f32;
    let mut min_y = 1.0e9f32;
    for c in &fl {
        min_x = min_x.min(c.x);
        min_y = min_y.min(c.y);
    }
    for c in &fl {
        let mut s = SurfaceControl::default();
        s.kind = if c.outputs.len() >= 2 {
            SurfaceControlKind::Xy
        } else if c.type_ == 2 {
            SurfaceControlKind::Slider
        } else if c.type_ == 3 {
            SurfaceControlKind::Button
        } else {
            SurfaceControlKind::Knob
        };
        if first_output(&controls, controls.len() as i32) + s.outputs() > MAX_SURFACE_OUTPUTS {
            break;
        }
        let names = ["Knob", "Slider", "Button", "Check box", "XY"];
        let kind_index = s.kind as usize;
        count[kind_index] += 1;
        let number = count[kind_index];
        s.name = if c.name.chars().any(|ch| ch != ' ') {
            c.name.clone()
        } else {
            format!("{} {}", names[kind_index], number)
        };
        s.value = c.outputs[0].1;
        s.value_y = if c.outputs.len() >= 2 { c.outputs[1].1 } else { 0.5 };
        s.x = 20.0 + ((c.x - min_x) / 10.0).round() * 10.0;
        s.y = 20.0 + ((c.y - min_y) / 10.0).round() * 10.0;
        if s.kind == SurfaceControlKind::Knob && c.w > 0.0 {
            s.size = (c.w / 56.0).clamp(0.5, 3.0);
        }
        controls.push(s);
    }
    if controls.is_empty() { None } else { Some(controls) }
}

// The LYNX output of FL's published output `flOutput`.
pub fn fl_output_to_lynx(state: &[u8], fl_output: i32) -> Option<i32> {
    let mut k = 0;
    for c in read_fl_controls(state) {
        let outputs = if c.outputs.len() >= 2 { 2 } else { 1 };
        for i in 0..outputs.min(c.outputs.len() as i32) {
            if c.outputs[i as usize].0 == fl_output {
                return if k + i < MAX_SURFACE_OUTPUTS { Some(k + i) } else { None };
            }
        }
        k += outputs;
    }
    None
}


// FL's Dashboard state: its records and the value controls of its skinned panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlDashboard {
    pub controls: Vec<SurfaceControl>, // the value controls, with FL's names and values
    pub fl_outputs: Vec<i32>,          // [LYNX output] FL's output number (-1: the record sends MIDI)
}

#[derive(Clone)]
struct Reader<'a> {
    d: &'a [u8],
    p: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, p: 0, ok: true }
    }
    fn need(&mut self, n: usize) -> bool {
        if !self.ok || n > self.d.len() - self.p.min(self.d.len()) {
            self.ok = false;
        }
        self.ok
    }
    fn i32(&mut self) -> i32 {
        let v = read_i32(self.d, self.p);
        if self.need(4) {
            self.p += 4;
        }
        v
    }
    fn f32(&mut self) -> f32 {
        let v = read_f32(self.d, self.p);
        if self.need(4) {
            self.p += 4;
        }
        v
    }
    fn u8(&mut self) -> u8 {
        if self.need(1) {
            let v = self.d[self.p];
            self.p += 1;
            v
        } else {
            0
        }
    }
    fn str(&mut self) -> String {
        let n = self.u8() as usize;
        let mut s = String::new();
        if self.need(n) {
            s = String::from_utf8_lossy(&self.d[self.p..self.p + n]).into_owned();
            self.p += n;
        }
        s
    }
    fn skip(&mut self, n: usize) {
        if self.need(n) {
            self.p += n;
        }
    }
}

#[derive(Clone, Debug, Default)]
struct DashControl {
    type_: i32,
    name: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Clone, Debug, Default)]
struct DashRecord {
    name: String,
    number: i32,
    type_: i32,
    low: i32,
    high: i32,
}

#[derive(Clone, Debug, Default)]
struct DashState {
    params: Vec<i32>,
    records: Vec<DashRecord>,
    values: Vec<DashControl>,
}

fn short_string(at: &[u8], room: usize) -> String {
    if at.is_empty() || room == 0 {
        return String::new();
    }
    let n = (at[0] as usize).min(room - 1);
    String::from_utf8_lossy(&at[1..1 + n]).into_owned()
}

fn read_dashboard(state: &[u8]) -> Option<DashState> {
    let mut r = Reader::new(state);
    let mut s = DashState::default();
    if r.i32() != 2 {
        return None;
    }
    r.skip(24);
    let n = r.i32();
    if !r.ok || !(0..=4096).contains(&n) {
        return None;
    }
    for _ in 0..n {
        s.params.push(r.i32());
    }
    let m = r.i32();
    if !r.ok || !(0..=4096).contains(&m) || !r.need(m as usize * 81) {
        return None;
    }
    for _ in 0..m {
        let at = r.p;
        let mut rec = DashRecord::default();
        rec.name = short_string(&state[at..], 48);
        rec.number = read_i32(state, at + 0x40);
        rec.type_ = read_i32(state, at + 0x44);
        rec.low = read_i32(state, at + 0x48);
        rec.high = read_i32(state, at + 0x4c);
        s.records.push(rec);
        r.p += 81;
    }
    let version = r.i32();
    r.i32();
    r.str();
    r.str();
    r.u8();
    r.u8();
    r.i32();
    r.skip(8);
    let blob = r.i32();
    if !r.ok || blob < 0 {
        return None;
    }
    r.skip(blob as usize);
    if version > 2 {
        r.str();
        r.str();
    }
    if version > 3 {
        let count = r.i32();
        if !r.ok || !(0..=4096).contains(&count) {
            return None;
        }
        for _ in 0..count {
            r.str();
        }
        r.i32();
    }
    r.skip(64);
    let controls = r.i32();
    if !r.ok || !(0..=4096).contains(&controls) {
        return None;
    }
    let mut i = 0;
    while i < controls && r.ok {
        let mut c = DashControl::default();
        c.type_ = r.u8() as i32;
        r.str();
        let length = r.i32();
        if !r.ok || length < 0 || !r.need(length as usize + 16) {
            return None;
        }
        let data = &state[r.p..r.p + length as usize];
        r.p += length as usize + 16;
        let mut dr = Reader::new(data);
        c.name = dr.str();
        dr.str();
        c.x = dr.i32();
        c.y = dr.i32();
        c.w = dr.i32();
        c.h = dr.i32();
        let holds_value = matches!(c.type_, 0 | 1 | 2 | 3 | 4 | 7);
        if holds_value {
            s.values.push(c);
        }
        i += 1;
    }
    if !r.ok { None } else { Some(s) }
}

pub fn parse_fl_dashboard(state: &[u8]) -> Option<FlDashboard> {
    let s = read_dashboard(state)?;
    let mut out = FlDashboard::default();
    let mut count: [i32; 5] = [0; 5];
    let mut placed: Vec<(SurfaceControl, DashControl)> = Vec::new();
    for (k, c) in s.values.iter().enumerate() {
        let mut sc = SurfaceControl::default();
        sc.kind = if c.type_ == 1 {
            SurfaceControlKind::Slider
        } else if c.type_ == 4 {
            SurfaceControlKind::CheckBox
        } else {
            SurfaceControlKind::Knob
        };
        if first_output(&out.controls, out.controls.len() as i32) + sc.outputs() > MAX_OUTPUTS {
            break;
        }
        let rec = s.records.get(k);
        let names = ["Knob", "Slider", "Button", "Check box", "XY"];
        let kind_index = sc.kind as usize;
        count[kind_index] += 1;
        let number = count[kind_index];
        sc.name = if rec.map(|r| r.name.chars().any(|ch| ch != ' ')).unwrap_or(false) {
            rec.unwrap().name.clone()
        } else if c.name.chars().any(|ch| ch != ' ') {
            c.name.clone()
        } else {
            format!("{} {}", names[kind_index], number)
        };
        if let Some(rec) = rec {
            if k + 1 < s.params.len() && rec.high != rec.low {
                sc.value = ((s.params[k + 1] - rec.low) as f32 / (rec.high - rec.low) as f32).clamp(0.0, 1.0);
            }
        }
        if sc.kind == SurfaceControlKind::Knob {
            sc.size = (c.w as f32 / 56.0).clamp(0.5, 3.0);
        } else if sc.kind == SurfaceControlKind::Slider {
            sc.size = (c.h as f32 / 140.0).clamp(0.5, 3.0);
        } else {
            sc.size = 0.5;
        }
        if let Some(rec) = rec {
            if rec.number >= 0 && matches!(rec.type_, 0 | 1 | 2 | 3 | 5) {
                sc.midi = match rec.type_ {
                    0 => SurfaceMidi::Cc,
                    1 => SurfaceMidi::Rpn,
                    2 => SurfaceMidi::Nrpn,
                    3 => SurfaceMidi::Pressure,
                    5 => SurfaceMidi::Note,
                    _ => SurfaceMidi::None,
                };
                sc.midi_number = rec.number & 0x3fff;
                sc.midi_low = rec.low.clamp(0, 16383);
                sc.midi_high = rec.high.clamp(0, 16383);
            }
        }
        out.fl_outputs.push(if rec.map(|r| r.type_ == 4 && r.number != -1).unwrap_or(false) {
            rec.unwrap().number & 0x3fffffff
        } else {
            -1
        });
        out.controls.push(sc.clone());
        placed.push((sc, c.clone()));
    }
    if out.controls.is_empty() {
        return Some(out);
    }
    let lynx_size = |c: &SurfaceControl| -> (f32, f32) {
        let sz = c.size.max(0.5);
        match c.kind {
            SurfaceControlKind::Slider => (40.0, 140.0 * sz),
            SurfaceControlKind::CheckBox => (110.0 * sz, 24.0),
            _ => (56.0 * sz, 56.0 * sz + 14.0),
        }
    };
    let mut scale = 1.0f32;
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    for (control, fl) in &placed {
        let (w, h) = lynx_size(control);
        scale = scale.max(w / fl.w.max(1) as f32).max(h / fl.h.max(1) as f32);
        min_x = min_x.min(fl.x);
        min_y = min_y.min(fl.y);
    }
    let scale = scale.min(3.0);
    for (i, (_, fl)) in placed.iter().enumerate() {
        out.controls[i].x = 20.0 + (((fl.x - min_x) as f32 * scale) / 10.0).round() * 10.0;
        out.controls[i].y = 20.0 + (((fl.y - min_y) as f32 * scale) / 10.0).round() * 10.0;
    }
    Some(out)
}

// The LYNX output (Dashboard channel) of FL's Dashboard output `flOutput`.
pub fn fl_dashboard_output_to_lynx(state: &[u8], fl_output: i32) -> Option<i32> {
    let d = parse_fl_dashboard(state)?;
    d.fl_outputs.iter().position(|&o| o == fl_output).map(|k| k as i32)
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

    fn chunk(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend_from_slice(&(body.len() as u64).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn control(kind: i32, name: &str, outputs: &[(f32, i32)]) -> Vec<u8> {
        let mut body = chunk(0x834, &kind.to_le_bytes());
        let mut name16 = Vec::new();
        for c in name.encode_utf16() {
            name16.extend_from_slice(&c.to_le_bytes());
        }
        body.extend(chunk(0x837, &name16));
        let mut rect = Vec::new();
        for v in [10.0f32, 20.0, 56.0, 40.0] {
            rect.extend_from_slice(&v.to_le_bytes());
        }
        body.extend(chunk(0x838, &rect));
        for &(value, index) in outputs {
            let mut o = value.to_le_bytes().to_vec();
            o.extend_from_slice(&0.0f32.to_le_bytes());
            o.extend_from_slice(&index.to_le_bytes());
            body.extend(chunk(0x836, &o));
        }
        body.extend(chunk(0x835, &[]));
        chunk(0, &body)
    }

    #[test]
    fn fl_control_surface_state_parses() {
        let mut state = vec![0u8; 4];
        state.extend(control(2, "Foo", &[(0.25, 7)]));
        let parsed = parse_fl_control_surface(&state).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].kind, SurfaceControlKind::Slider);
        assert_eq!(parsed[0].name, "Foo");
        assert_eq!(parsed[0].value, 0.25);
        assert_eq!(parsed[0].x, 20.0);
        assert_eq!(fl_output_to_lynx(&state, 7), Some(0));
        assert_eq!(fl_output_to_lynx(&state, 8), None);
        assert!(parse_fl_control_surface(&[]).is_none());

        let mut xy = vec![0u8; 4];
        xy.extend(control(0, "", &[(0.2, 0), (0.8, 1)]));
        let parsed = parse_fl_control_surface(&xy).unwrap();
        assert_eq!(parsed[0].kind, SurfaceControlKind::Xy);
        assert_eq!((parsed[0].value, parsed[0].value_y), (0.2, 0.8));
        assert_eq!(parsed[0].name, "XY 1");
        assert_eq!(fl_output_to_lynx(&xy, 1), Some(1));
    }

    #[test]
    fn dashboard_midi_state_round_trips() {
        let mut state = Vec::new();
        let settings = DashboardMidi { channel: 9, port: 3, program: 5, bank_msb: 1, bank_lsb: 2 };
        write_dashboard_midi(&mut state, &settings);
        assert_eq!(state.len(), 40);
        assert_eq!(dashboard_midi(&state), settings);
        // an existing FL state keeps its panel bytes
        let mut fl = vec![7u8; 100];
        put_i32(&mut fl, 0, 2);
        put_i32(&mut fl, 28, 1);
        write_dashboard_midi(&mut fl, &settings);
        assert_eq!(fl.len(), 100);
        assert_eq!(fl[40], 7);
        assert_eq!(dashboard_midi(&fl), settings);
    }

    fn push_i32(v: &mut Vec<u8>, x: i32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn push_str(v: &mut Vec<u8>, s: &str) {
        v.push(s.len() as u8);
        v.extend_from_slice(s.as_bytes());
    }

    #[test]
    fn fl_dashboard_state_parses() {
        let mut st = Vec::new();
        push_i32(&mut st, 2);
        st.extend_from_slice(&[0u8; 24]);
        push_i32(&mut st, 2); // parameters
        push_i32(&mut st, 0);
        push_i32(&mut st, 64);
        push_i32(&mut st, 1); // records
        let mut rec = vec![0u8; 81];
        rec[0] = 3;
        rec[1..4].copy_from_slice(b"Vol");
        rec[0x40..0x44].copy_from_slice(&4i32.to_le_bytes()); // FL output 4
        rec[0x44..0x48].copy_from_slice(&4i32.to_le_bytes()); // controller output
        rec[0x48..0x4c].copy_from_slice(&0i32.to_le_bytes());
        rec[0x4c..0x50].copy_from_slice(&127i32.to_le_bytes());
        st.extend_from_slice(&rec);
        // the panel
        push_i32(&mut st, 2); // version
        push_i32(&mut st, 0); // size
        push_str(&mut st, "panel");
        push_str(&mut st, "");
        st.push(0);
        st.push(0);
        push_i32(&mut st, 0xff000000u32 as i32);
        st.extend_from_slice(&[0u8; 8]);
        push_i32(&mut st, 0); // blob
        st.extend_from_slice(&[0u8; 64]);
        push_i32(&mut st, 1); // controls
        st.push(2); // a wheel: holds a value
        push_str(&mut st, "");
        let mut data = Vec::new();
        push_str(&mut data, "Wheel1");
        push_str(&mut data, "");
        for v in [10, 20, 40, 90] {
            push_i32(&mut data, v);
        }
        push_i32(&mut st, data.len() as i32);
        st.extend_from_slice(&data);
        st.extend_from_slice(&[0u8; 16]);

        let d = parse_fl_dashboard(&st).unwrap();
        assert_eq!(d.controls.len(), 1);
        assert_eq!(d.controls[0].kind, SurfaceControlKind::Knob);
        assert_eq!(d.controls[0].name, "Vol"); // the record's name
        assert!((d.controls[0].value - 64.0 / 127.0).abs() < 1e-5);
        assert_eq!(d.fl_outputs, vec![4]);
        assert_eq!(fl_dashboard_output_to_lynx(&st, 4), Some(0));
        assert_eq!(fl_dashboard_output_to_lynx(&st, 5), None);
        assert!(parse_fl_dashboard(&[1, 2, 3]).is_none());
    }
}
