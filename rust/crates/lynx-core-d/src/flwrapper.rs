//! State of FL's "Fruity Wrapper" (third-party VST2/VST3/CLAP plugins) inside the .flp.
//! Port of `src/core/FlWrapper.cpp`. Format described in docs/analise/REA_rodada5.md.

use lynx_core::song::channel::{ForeignPlugin, ForeignPluginFormat, PluginRef};
use lynx_core::song::values::PluginOutputRoute;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn u32(&mut self) -> u32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&self.data[self.pos..self.pos + 4]);
        self.pos += 4;
        u32::from_le_bytes(b)
    }

    fn u64(&mut self) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.data[self.pos..self.pos + 8]);
        self.pos += 8;
        u64::from_le_bytes(b)
    }
}

fn u32_at(d: &[u8], offset: usize) -> u32 {
    if offset + 4 <= d.len() {
        u32::from_le_bytes([d[offset], d[offset + 1], d[offset + 2], d[offset + 3]])
    } else {
        0
    }
}

fn i32_at(d: &[u8], offset: usize) -> i32 {
    u32_at(d, offset) as i32
}

// unterminated text: UTF-8 from version 9 on; before that, ANSI (Windows-1252 ~ Latin-1 in ASCII)
fn text(p: &[u8], utf8: bool) -> String {
    let mut s = String::new();
    for &c in p {
        if c == 0 {
            break;
        }
        if utf8 || c < 0x80 {
            s.push(c as char);
        } else {
            // Latin-1 -> UTF-8 (approximates 1252 outside 0x80..0x9F)
            s.push(char::from_u32(c as u32).unwrap_or('\u{FFFD}'));
        }
    }
    s
}

// walks {u32 id, u64 size, data}; stops at a truncated record
fn for_each_record(r: &mut Reader, mut f: impl FnMut(u32, &[u8])) {
    while r.remaining() >= 12 {
        let id = r.u32();
        let size = r.u64() as usize;
        if size > r.remaining() {
            return;
        }
        let p = &r.data[r.pos..r.pos + size];
        f(id, p);
        r.pos += size;
    }
}

pub fn parse_fl_wrapper(blob: &[u8], out: &mut ForeignPlugin) -> bool {
    if blob.len() < 4 {
        return false;
    }
    let mut r = Reader::new(blob);
    let version = r.u32();
    if !(5..=12).contains(&version) {
        return false;
    }
    let utf8 = version >= 9;
    let mut plugin_type: u32 = 0xFFFF_FFFF;
    *out = ForeignPlugin::default();
    out.wrapper_version = version;

    for_each_record(&mut r, |id, p| match id {
        0x32 => {
            if p.len() >= 4 {
                plugin_type = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            }
        }
        0x33 => {
            if p.len() >= 4 {
                out.vst2_id = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            }
        }
        0x34 => {
            if p.len() >= 16 {
                out.class_id.copy_from_slice(&p[..16]);
                out.has_class_id = out.class_id.iter().any(|&b| b != 0);
            }
        }
        0x3A => out.clap_id = text(p, utf8),
        0x36 => out.name = text(p, utf8),
        0x37 => out.path = text(p, utf8),
        0x35 => out.state = p.to_vec(),
        0x01 => {
            // MIDI input and output ports (REA_rodada16 §1.2)
            if p.len() >= 8 {
                out.midi_in_port = i32_at(p, 0);
                out.midi_out_port = i32_at(p, 4);
            }
            if p.len() >= 12 {
                // "Send pitch bend range (semitones)" value (round 151)
                out.bend_range = i32_at(p, 8);
            }
        }
        0x02 => {
            // wrapper options (REA round 134)
            if p.len() >= 17 {
                out.wrapper_flags = u32_at(p, 9);
                out.fixed_options = u32_at(p, 13);
                out.has_wrapper_options = true;
                if p.len() >= 25 {
                    out.wrapper_flags2 = u32_at(p, 21);
                    out.has_wrapper_flags2 = true;
                }
            }
        }
        0x1F | 0x20 => {
            // Processing › Connections, round 188d [DATA]: 12 bytes per input / output
            let list = if id == 0x1F { &mut out.input_routes } else { &mut out.output_routes };
            list.clear();
            let mut k = 0;
            while k + 12 <= p.len() && list.len() < 256 {
                let offset = i32_at(p, k).clamp(-999, 999);
                let active = if u32_at(p, k + 4) != 0 { 1 } else { 0 };
                list.push(PluginOutputRoute { offset, active });
                k += 12;
            }
            out.has_routes = true;
        }
        _ => {}
    });

    match plugin_type {
        0 | 4 => out.format = ForeignPluginFormat::Vst2,
        7 | 8 => out.format = ForeignPluginFormat::Vst3,
        11 | 12 => out.format = ForeignPluginFormat::Clap,
        0xFFFF_FFFF => return false, // without the type record the plugin cannot be found
        _ => out.format = ForeignPluginFormat::Other, // DirectX, AU, native FL
    }
    true
}

pub fn apply_fl_wrapper_options(w: &ForeignPlugin, r: &mut PluginRef) {
    if w.has_routes {
        r.outputs = w.output_routes.clone();
        r.inputs = w.input_routes.clone();
        trim_output_routes(&mut r.outputs);
        trim_output_routes(&mut r.inputs);
    }
    if !w.has_wrapper_options || (w.wrapper_flags & 0x40_0000) != 0 {
        return;
    }
    if w.wrapper_version >= 10 {
        r.process_inactive = (w.wrapper_flags & 0x8) != 0;
    }
    r.fixed_buffers = (w.wrapper_flags & 0x2) != 0;
    r.notify_render = (w.wrapper_flags & 0x4) != 0;
    r.max_size_buffers = r.fixed_buffers && (w.fixed_options & 0x1) != 0;
    if w.wrapper_version >= 7 {
        r.threaded = (w.wrapper_flags & 0x1000) != 0;
    }
    if w.wrapper_version >= 8 {
        r.separate_process = (w.wrapper_flags & 0x4_0000) != 0;
    }
    if w.wrapper_version >= 10 {
        r.allow_smart_disable = (w.wrapper_flags & 0x2000_0000) != 0;
    }
    r.host_max_buffer = r.fixed_buffers && (w.fixed_options & 0x2) != 0;
    if w.wrapper_version >= 10 {
        r.send_bend_range = (w.wrapper_flags & 0x1) != 0;
        r.release_velocity = (w.wrapper_flags & 0x20) == 0;
        r.send_loop_position = (w.wrapper_flags & 0x800) != 0;
        r.mod_x_aftertouch = (w.wrapper_flags & 0x2_0000) != 0;
        r.reset_on_flush = (w.wrapper_flags & 0x200_0000) == 0;
        r.host_keys_first = (w.wrapper_flags & 0x100_0000) != 0;
        r.dpi_aware = (w.wrapper_flags & 0x400_0000) != 0;
        r.scale_editor_dimensions = (w.wrapper_flags & 0x4000_0000) != 0;
        if w.has_wrapper_flags2 {
            r.all_notes_off_on_stop = (w.wrapper_flags2 & 0x1000) == 0;
            r.allow_host_keys = (w.wrapper_flags2 & 0x800) != 0;
        }
    }
    if (1..=48).contains(&w.bend_range) {
        r.bend_range = w.bend_range;
    }
}

pub fn split_fl_vst3_state(state: &[u8], component: &mut Vec<u8>, controller: &mut Vec<u8>) -> bool {
    component.clear();
    controller.clear();
    if state.len() < 4 || u32_at(state, 0) > 1 {
        return false;
    }
    let mut r = Reader { data: state, pos: 4 };
    for_each_record(&mut r, |id, p| {
        if id == 3 {
            *component = p.to_vec();
        } else if id == 2 {
            *controller = p.to_vec();
        }
    });
    !component.is_empty() || !controller.is_empty()
}

pub fn fl_vst3_param_slots(state: &[u8]) -> Vec<i32> {
    let mut slots = Vec::new();
    if state.len() < 4 || u32_at(state, 0) > 1 {
        return slots;
    }
    let mut r = Reader { data: state, pos: 4 };
    for_each_record(&mut r, |id, p| {
        if id != 4 || p.len() < 4 {
            return;
        }
        let count = u32_at(p, 0) as usize;
        if count > (p.len() - 4) / 4 {
            return;
        }
        slots = (0..count).map(|k| i32_at(p, 4 + k * 4)).collect();
    });
    slots
}

pub fn fl_vst3_slot_positions(saved_slots: &[i32], param_ids: &[u32]) -> Vec<i32> {
    let mut positions = vec![-1i32; saved_slots.len()];
    let mut has_slot = vec![false; param_ids.len()];
    for (slot, &saved) in saved_slots.iter().enumerate() {
        if saved == -1 {
            continue;
        }
        for (i, &id) in param_ids.iter().enumerate() {
            if id == saved as u32 && !has_slot[i] {
                positions[slot] = i as i32;
                has_slot[i] = true;
                break;
            }
        }
    }
    for (i, &used) in has_slot.iter().enumerate() {
        if !used {
            positions.push(i as i32);
        }
    }
    positions
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlVst2State {
    pub version: i32,
    pub flags: u8,
    pub current_program: i32,
    pub chunk: Vec<u8>,
    pub params: Vec<f32>,
    pub program_names: Vec<String>,
}

impl Default for FlVst2State {
    fn default() -> Self {
        Self { version: -9, flags: 0, current_program: 0, chunk: Vec::new(), params: Vec::new(), program_names: Vec::new() }
    }
}

impl FlVst2State {
    pub fn all_programs(&self) -> bool {
        (self.flags & 1) != 0
    }

    // FL applies the chunk as a single program only for version −6 states saved without "all programs"
    pub fn chunk_is_program(&self) -> bool {
        self.version == -6 && !self.all_programs()
    }
}

pub fn parse_fl_vst2_state(state: &[u8], out: &mut FlVst2State) -> bool {
    *out = FlVst2State { version: -9, ..Default::default() };
    let mut pos = 0usize;
    let mut ok = true;
    macro_rules! take {
        ($dst:expr, $n:expr) => {{
            let n: usize = $n;
            if !ok || pos + n > state.len() {
                ok = false;
            } else {
                $dst.copy_from_slice(&state[pos..pos + n]);
                pos += n;
            }
        }};
    }
    let i32v = |ok: &mut bool, pos: &mut usize| -> i32 {
        if !*ok || *pos + 4 > state.len() {
            *ok = false;
            return 0;
        }
        let v = i32_at(state, *pos);
        *pos += 4;
        v
    };
    let size = |ok: &mut bool, pos: &mut usize| -> i64 {
        let marker = i32v(ok, pos);
        if marker != -2 {
            return marker as i64;
        }
        if !*ok || *pos + 8 > state.len() {
            *ok = false;
            return 0;
        }
        let v = i64::from_le_bytes(state[*pos..*pos + 8].try_into().unwrap());
        *pos += 8;
        v
    };

    let v = i32v(&mut ok, &mut pos);
    if !ok || v >= 0 || v < -9 {
        return false; // ≥ 0 (and the 123456 marker): older layouts, not decoded
    }
    out.version = v;

    let mut chunk_size: i64 = -3; // FL's "not read yet"
    if v <= -6 {
        let mut b = [0u8; 1];
        take!(b, 1);
        out.flags = b[0];
    }
    if v <= -5 {
        chunk_size = size(&mut ok, &mut pos);
    }
    if v == -7 && chunk_size == 0 {
        i32v(&mut ok, &mut pos); // an extra count only this version writes
    }
    if v <= -6 {
        out.current_program = i32v(&mut ok, &mut pos);
    }
    if v == -5 || v == -4 {
        out.current_program = i32v(&mut ok, &mut pos);
    }
    if v >= -4 {
        chunk_size = size(&mut ok, &mut pos);
    }
    if !ok || chunk_size > (state.len() - pos) as i64 {
        return false;
    }
    if chunk_size > 0 {
        out.chunk = state[pos..pos + chunk_size as usize].to_vec();
        pos += chunk_size as usize;
    }

    // raw parameters: read only when there is no chunk (or for version −2)
    if v == -2 || (v <= -5 && (chunk_size == 0 || chunk_size == -1)) {
        let n = i32v(&mut ok, &mut pos);
        if !ok || n < 0 || (n as usize) > (state.len() - pos) / 4 {
            return false;
        }
        out.params.clear();
        for _ in 0..n {
            out.params.push(f32::from_bits(u32_at(state, pos)));
            pos += 4;
        }
    }

    // program names (optional at the end)
    if ok && pos + 4 <= state.len() {
        let m = i32_at(state, pos);
        pos += 4;
        let names = if m <= 0 { 0 } else if v <= -6 { 1 } else { m };
        for _ in 0..names {
            if pos + 25 > state.len() {
                break;
            }
            out.program_names.push(text(&state[pos..pos + 25], false));
            pos += 25;
        }
    }
    ok
}

pub fn write_fl_vst2_state(s: &FlVst2State) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(-9i32).to_le_bytes());
    out.push(s.flags);
    out.extend_from_slice(&(-2i32).to_le_bytes());
    out.extend_from_slice(&(s.chunk.len() as i64).to_le_bytes());
    out.extend_from_slice(&s.current_program.to_le_bytes());
    if !s.chunk.is_empty() {
        out.extend_from_slice(&s.chunk); // FL writes nothing after the chunk
        return out;
    }
    out.extend_from_slice(&(s.params.len() as i32).to_le_bytes());
    for &p in &s.params {
        out.extend_from_slice(&p.to_bits().to_le_bytes());
    }
    out.extend_from_slice(&(if s.program_names.is_empty() { 0i32 } else { 1i32 }).to_le_bytes());
    if let Some(name) = s.program_names.first() {
        let mut bytes = [0u8; 25];
        let n = name.len().min(24);
        bytes[..n].copy_from_slice(&name.as_bytes()[..n]);
        out.extend_from_slice(&bytes);
    }
    out
}

pub struct WrapperOption {
    pub section: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub get: fn(&PluginRef) -> bool,
    pub set: fn(&mut PluginRef, bool),
    pub recreates: bool,
    pub needs_fixed: bool,
}

pub fn wrapper_options() -> &'static [WrapperOption] {
    // in FL's order (Fruity Wrapper's settings form, REA round 149)
    static OPTIONS: &[WrapperOption] = &[
        WrapperOption { section: "Processing", label: "Notify about rendering mode", hint: "Let the plugin know when rendering to an audio file", get: |r| r.notify_render, set: |r, v| r.notify_render = v, recreates: false, needs_fixed: false },
        WrapperOption { section: "Processing", label: "Allow threaded processing", hint: "Allow the plugin to be multi-threaded (off: always on the audio thread)", get: |r| r.threaded, set: |r, v| r.threaded = v, recreates: false, needs_fixed: false },
        WrapperOption { section: "Processing", label: "Make bridged", hint: "Load the plugin in a separate process (bridged)", get: |r| r.separate_process, set: |r, v| r.separate_process = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "Processing", label: "Allow smart disable", hint: "Allow smart disable for the plugin (off: it is always processed)", get: |r| r.allow_smart_disable, set: |r, v| r.allow_smart_disable = v, recreates: false, needs_fixed: false },
        WrapperOption { section: "Processing", label: "Process inactive inputs and outputs", hint: "Process inputs and outputs marked as inactive", get: |r| r.process_inactive, set: |r, v| r.process_inactive = v, recreates: false, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "Send note release velocity", hint: "Send release velocity in note off messages", get: |r| r.release_velocity, set: |r, v| r.release_velocity = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "Send pitch bend range (semitones)", hint: "Send a pitch bend range MIDI RPN", get: |r| r.send_bend_range, set: |r, v| r.send_bend_range = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "Send MOD X as polyphonic aftertouch", hint: "Send each note's Modulation X as polyphonic aftertouch", get: |r| r.mod_x_aftertouch, set: |r, v| r.mod_x_aftertouch = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "MPE", hint: "MIDI Polyphonic Expression: each note on its own MIDI channel with its fine pitch, Mod X (timbre) and Mod Y (pressure)", get: |r| r.mpe, set: |r, v| r.mpe = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "Send All Notes Off when playback stops", hint: "Off: only the notes still held get their note off", get: |r| r.all_notes_off_on_stop, set: |r, v| r.all_notes_off_on_stop = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "MIDI", label: "Record notes from the plugin window", hint: "While recording, the notes the plugin plays from its own window (pads or keys clicked in it) are recorded on its channel", get: |r| r.record_own_notes, set: |r, v| r.record_own_notes = v, recreates: false, needs_fixed: false },
        WrapperOption { section: "Compatibility", label: "Reset plugin when LYNX resets", hint: "Reset the plugin before an export and on panic (clears its tails and held notes)", get: |r| r.reset_on_flush, set: |r, v| r.reset_on_flush = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "Compatibility", label: "Send loop position", hint: "Let the plugin know about loop start and end points", get: |r| r.send_loop_position, set: |r, v| r.send_loop_position = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "Compatibility", label: "Use fixed size buffers", hint: "Constant 2 ms blocks, for plugins that need equal buffers (adds latency)", get: |r| r.fixed_buffers, set: |r, v| r.fixed_buffers = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "Compatibility", label: "Process maximum size buffers", hint: "With fixed size buffers: the whole device buffer instead of 2 ms blocks", get: |r| r.max_size_buffers, set: |r, v| r.max_size_buffers = v, recreates: true, needs_fixed: true },
        WrapperOption { section: "Compatibility", label: "Use maximum buffer size from host", hint: "With fixed size buffers: prepare the plugin for the host's largest block", get: |r| r.host_max_buffer, set: |r, v| r.host_max_buffer = v, recreates: true, needs_fixed: true },
        WrapperOption { section: "GUI", label: "DPI aware (requires reloading the plugin)", hint: "For plugins that appear too big or small", get: |r| r.dpi_aware, set: |r, v| r.dpi_aware = v, recreates: true, needs_fixed: false },
        WrapperOption { section: "GUI", label: "Scale editor dimensions", hint: "Scale dimensions of plugins that appear cut-off on a high resolution screen", get: |r| r.scale_editor_dimensions, set: |r, v| r.scale_editor_dimensions = v, recreates: true, needs_fixed: false },
    ];
    OPTIONS
}

pub fn trim_output_routes(routes: &mut Vec<PluginOutputRoute>) {
    while routes.last() == Some(&PluginOutputRoute::default()) {
        routes.pop();
    }
}

pub fn auto_map_outputs(routes: &mut Vec<PluginOutputRoute>, count: i32) {
    if count <= 0 {
        return;
    }
    if routes.len() < count as usize {
        routes.resize(count as usize, PluginOutputRoute::default());
    }
    let first = routes[0].offset;
    for k in 0..count as usize {
        routes[k].offset = (first + k as i32).clamp(-999, 999);
    }
    trim_output_routes(routes);
}

pub fn reset_output_offsets(routes: &mut Vec<PluginOutputRoute>, count: i32) {
    for k in 0..(count.max(0) as usize).min(routes.len()) {
        routes[k].offset = 0;
    }
    trim_output_routes(routes);
}

pub fn output_target_track(channel_track: i32, route: &PluginOutputRoute, plugin_default: bool) -> i32 {
    if route.is_active(plugin_default) {
        channel_track + route.offset
    } else {
        -1
    }
}

pub fn foreign_from_fl_preset(file_bytes: &[u8], out: &mut ForeignPlugin) -> bool {
    // a channel or effect preset holds one plugin record: its name (0xC9) and state (0xD5), as a channel
    let Ok(project) = lynx_formats::flp::parse_project(file_bytes, true) else {
        return false;
    };
    let Some(channel) = project.channels.first() else {
        return false;
    };
    if channel.plugin_name != "Fruity Wrapper" {
        return false;
    }
    parse_fl_wrapper(&channel.plugin_state, out) && !out.name.is_empty()
}

pub const FL_DETACHED_FLAG: i32 = 0x4;

pub fn fl_detached(record_flags: i32) -> bool {
    record_flags >= 0 && (record_flags & FL_DETACHED_FLAG) != 0
}

pub fn with_fl_detached(record_flags: i32, detached: bool) -> i32 {
    if detached {
        record_flags | FL_DETACHED_FLAG
    } else {
        record_flags & !FL_DETACHED_FLAG
    }
}

pub const FL_TRIAL_SAVED_FLAG: i32 = 0x80;

pub fn fl_trial_saved(record_flags: i32) -> bool {
    record_flags >= 0 && (record_flags & FL_TRIAL_SAVED_FLAG) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u32, data: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&id.to_le_bytes());
        v.extend_from_slice(&(data.len() as u64).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    fn wrapper(version: u32, plugin_type: u32, records: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut v = version.to_le_bytes().to_vec();
        v.extend_from_slice(&record(0x32, &plugin_type.to_le_bytes()));
        for (id, data) in records {
            v.extend_from_slice(&record(*id, data));
        }
        v
    }

    #[test]
    fn parses_vst3_wrapper() {
        let mut class = [0u8; 16];
        class[0] = 0xAB;
        let blob = wrapper(
            12,
            8,
            &[
                (0x36, b"Serum\0".to_vec()),
                (0x37, b"C:\\Plugins\\Serum.vst3\0".to_vec()),
                (0x34, class.to_vec()),
                (0x35, vec![1, 2, 3]),
            ],
        );
        let mut out = ForeignPlugin::default();
        assert!(parse_fl_wrapper(&blob, &mut out));
        assert_eq!(out.format, ForeignPluginFormat::Vst3);
        assert_eq!(out.name, "Serum");
        assert_eq!(out.path, "C:\\Plugins\\Serum.vst3");
        assert!(out.has_class_id);
        assert_eq!(out.class_id[0], 0xAB);
        assert_eq!(out.state, vec![1, 2, 3]);
        assert_eq!(out.wrapper_version, 12);
    }

    #[test]
    fn rejects_unknown_version_and_missing_type() {
        let mut out = ForeignPlugin::default();
        assert!(!parse_fl_wrapper(&[1, 0, 0, 0], &mut out));
        let blob = wrapper(12, 0xFFFF_FFFF, &[]);
        assert!(!parse_fl_wrapper(&blob, &mut out));
    }

    #[test]
    fn wrapper_options_apply() {
        let mut w = ForeignPlugin::default();
        w.wrapper_version = 12;
        w.has_wrapper_options = true;
        w.wrapper_flags = 0x2 | 0x4 | 0x1;
        w.fixed_options = 0x1;
        let mut r = PluginRef::default();
        apply_fl_wrapper_options(&w, &mut r);
        assert!(r.fixed_buffers);
        assert!(r.max_size_buffers);
        assert!(r.notify_render);
        assert!(r.send_bend_range);
        // defaults flag 0x400000 leaves everything alone
        w.wrapper_flags = 0x400000;
        let mut r2 = PluginRef::default();
        let before = r2.fixed_buffers;
        apply_fl_wrapper_options(&w, &mut r2);
        assert_eq!(r2.fixed_buffers, before);
    }

    #[test]
    fn vst3_state_split_and_slots() {
        let mut state = 1u32.to_le_bytes().to_vec();
        state.extend_from_slice(&record(3, &[9, 8]));
        state.extend_from_slice(&record(2, &[7]));
        state.extend_from_slice(&record(4, &{
            let mut v = 2u32.to_le_bytes().to_vec();
            v.extend_from_slice(&5i32.to_le_bytes());
            v.extend_from_slice(&(-1i32).to_le_bytes());
            v
        }));
        let (mut comp, mut ctrl) = (Vec::new(), Vec::new());
        assert!(split_fl_vst3_state(&state, &mut comp, &mut ctrl));
        assert_eq!(comp, vec![9, 8]);
        assert_eq!(ctrl, vec![7]);
        assert_eq!(fl_vst3_param_slots(&state), vec![5, -1]);
        assert_eq!(fl_vst3_slot_positions(&[5, -1], &[5, 6]), vec![0, -1, 1]);
    }

    #[test]
    fn vst2_roundtrip() {
        let state = FlVst2State {
            version: -9,
            flags: 0,
            current_program: 2,
            chunk: Vec::new(),
            params: vec![0.25, 0.5],
            program_names: vec!["Init".into()],
        };
        let bytes = write_fl_vst2_state(&state);
        let mut back = FlVst2State::default();
        assert!(parse_fl_vst2_state(&bytes, &mut back));
        assert_eq!(back.version, -9);
        assert_eq!(back.current_program, 2);
        assert_eq!(back.params, vec![0.25, 0.5]);
        assert_eq!(back.program_names, vec!["Init"]);
    }

    #[test]
    fn vst2_chunk_roundtrip() {
        let state = FlVst2State { chunk: vec![1, 2, 3, 4], ..Default::default() };
        let bytes = write_fl_vst2_state(&state);
        let mut back = FlVst2State::default();
        assert!(parse_fl_vst2_state(&bytes, &mut back));
        assert_eq!(back.chunk, vec![1, 2, 3, 4]);
        assert!(back.params.is_empty());
    }

    #[test]
    fn output_routes() {
        let mut routes = vec![PluginOutputRoute { offset: 3, active: 1 }];
        auto_map_outputs(&mut routes, 3);
        assert_eq!(routes.iter().map(|r| r.offset).collect::<Vec<_>>(), vec![3, 4, 5]);
        assert_eq!(output_target_track(10, &routes[1], true), 14);
        reset_output_offsets(&mut routes, 2);
        assert_eq!(routes[0].offset, 0);
        assert_eq!(routes[1].offset, 0);
        assert_eq!(routes[2].offset, 5); // beyond `count`: untouched
        // a trailing default route is trimmed
        routes.push(PluginOutputRoute::default());
        trim_output_routes(&mut routes);
        assert_eq!(routes.len(), 3);
    }

    #[test]
    fn detached_and_trial_flags() {
        assert!(!fl_detached(-1));
        assert!(fl_detached(FL_DETACHED_FLAG));
        assert_eq!(with_fl_detached(0, true), FL_DETACHED_FLAG);
        assert_eq!(with_fl_detached(FL_DETACHED_FLAG, false), 0);
        assert!(fl_trial_saved(FL_TRIAL_SAVED_FLAG));
    }

    // Derived from FlWrapper.cpp: VST2 version/size/count checks and VST3 slot matching.
    #[test]
    fn wrapper_state_edges() {
        let mut out = FlVst2State::default();
        let good = write_fl_vst2_state(&FlVst2State::default());
        assert!(parse_fl_vst2_state(&good, &mut out));
        for version in [0i32, 1, 123456, -10] {
            let mut b = good.clone();
            b[0..4].copy_from_slice(&version.to_le_bytes());
            assert!(!parse_fl_vst2_state(&b, &mut out), "version {version}");
        }
        assert!(!parse_fl_vst2_state(&good[..2], &mut out));
        let chunked = write_fl_vst2_state(&FlVst2State { chunk: vec![1, 2, 3], ..Default::default() });
        assert!(!parse_fl_vst2_state(&chunked[..chunked.len() - 1], &mut out)); // chunk past the end
        let mut b = good.clone();
        b[21..25].copy_from_slice(&(-1i32).to_le_bytes()); // parameter count
        assert!(!parse_fl_vst2_state(&b, &mut out));
        b[21..25].copy_from_slice(&1000i32.to_le_bytes());
        assert!(!parse_fl_vst2_state(&b, &mut out));

        assert_eq!(fl_vst3_slot_positions(&[5, 5], &[5]), vec![0, -1]); // one slot per parameter
        assert_eq!(fl_vst3_slot_positions(&[], &[3, 4]), vec![0, 1]);
        let (mut component, mut controller) = (vec![9], vec![9]);
        assert!(!split_fl_vst3_state(&1u32.to_le_bytes(), &mut component, &mut controller));
        assert!(component.is_empty() && controller.is_empty());
    }
}
