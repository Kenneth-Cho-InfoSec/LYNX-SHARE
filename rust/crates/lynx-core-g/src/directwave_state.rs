//! DirectWave's saved state as an editable document (`core/DirectWaveState.{h,cpp}`) and
//! key/velocity zone map drag gestures (`core/DirectWaveZoneDrag.h`).
//!
//! The state (channel 0xD5 record, a `.dwb` bank after `"DwBk"`, a `.dwp` program after `"DwPr"`)
//! is a version word and a list of chunks (`u32 id, u64 size, body`); programs (`id == 1`) and
//! their zones (`id == 3`) hold chunks of their own. The document keeps every chunk as read, so
//! writing it back gives the same bytes; `set_program` rewrites only the fields that changed and
//! keeps every byte it does not know.

use crate::directwave::{
    LYNX_ZONE_RECORD, Lfo, ModSlot, Program, Zone, lynx_zone_record, parse_program,
    zone_record_size,
};
use crate::sfz;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneHandle {
    /// The box and its edges: moves the zone.
    Body,
    /// The upper-left square: low key + low velocity.
    LowCorner,
    /// The lower-right square: high key + high velocity.
    HighCorner,
}

/// Applies a zone map drag gesture (`dk` in keys, `dv` in velocity steps; `alt` = Alt or Ctrl+Alt held).
pub fn drag_zone(before: &Zone, handle: ZoneHandle, dk: i32, dv: i32, alt: bool) -> Zone {
    let mut z = before.clone();
    match handle {
        ZoneHandle::Body => {
            let k = dk.clamp(-before.low_key, 127 - before.high_key);
            let v = dv.clamp(-before.low_vel, 127 - before.high_vel);
            z.low_key += k;
            z.high_key += k;
            z.low_vel += v;
            z.high_vel += v;
            if alt {
                z.root = (before.root + k).clamp(0, 127);
            }
        }
        ZoneHandle::LowCorner => {
            z.low_key = (before.low_key + dk).clamp(0, before.high_key);
            z.low_vel = (before.low_vel + dv).clamp(0, before.high_vel);
        }
        ZoneHandle::HighCorner => {
            z.high_key = (before.high_key + dk).clamp(before.low_key, 127);
            z.high_vel = (before.high_vel + dv).clamp(before.low_vel, 127);
        }
    }
    z
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub id: u32,
    pub body: Vec<u8>,
    pub kids: Vec<Node>,
    pub container: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    /// FL 2026 writes 38; `fresh_doc()` uses 37 (matching FL's plugin database preset).
    pub version: u32,
    /// Flags (6), options (0x206), 16 MIDI slots (5), and the programs (1).
    pub top: Vec<Node>,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            version: 38,
            top: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyField {
    KeyTracking,
    FineTune,
    Ticks,
    Transpose,
    BeatSync,
    WaveSlice,
    MuteGroup,
    SampleRate,
    RootKey,
    LowKey,
    HighKey,
    LowVelocity,
    HighVelocity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    pub root: i32,
    pub fine: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub low_vel: i32,
    pub high_vel: i32,
    pub loop_mode: i32,
    pub loop_a: i32,
    pub loop_b: i32,
    pub has_inst: bool,
}

impl Default for WavInfo {
    fn default() -> Self {
        Self {
            root: -1,
            fine: 0,
            low_key: -1,
            high_key: -1,
            low_vel: -1,
            high_vel: -1,
            loop_mode: -1,
            loop_a: 0,
            loop_b: 0,
            has_inst: false,
        }
    }
}

// ---- byte helpers

fn get_u32(b: &[u8], at: usize) -> u32 {
    if at + 4 <= b.len() {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    } else {
        0
    }
}

fn get_i32(b: &[u8], at: usize) -> i32 {
    if at + 4 <= b.len() {
        i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    } else {
        0
    }
}

fn put_bytes(b: &mut Vec<u8>, at: usize, bytes: &[u8]) {
    if b.len() < at + bytes.len() {
        b.resize(at + bytes.len(), 0);
    }
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

fn put_u8(b: &mut Vec<u8>, at: usize, v: i32) {
    put_bytes(b, at, &[v as u8]);
}

fn put_i8(b: &mut Vec<u8>, at: usize, v: i32) {
    put_bytes(b, at, &[(v as i8) as u8]);
}

fn put_i16(b: &mut Vec<u8>, at: usize, v: i32) {
    put_bytes(b, at, &(v as i16).to_le_bytes());
}

fn put_u16(b: &mut Vec<u8>, at: usize, v: u16) {
    put_bytes(b, at, &v.to_le_bytes());
}

fn put_i32(b: &mut Vec<u8>, at: usize, v: i32) {
    put_bytes(b, at, &v.to_le_bytes());
}

fn put_u32(b: &mut Vec<u8>, at: usize, v: u32) {
    put_bytes(b, at, &v.to_le_bytes());
}

fn put_i64(b: &mut Vec<u8>, at: usize, v: i64) {
    put_bytes(b, at, &v.to_le_bytes());
}

fn put_f32(b: &mut Vec<u8>, at: usize, v: f32) {
    put_bytes(b, at, &v.to_le_bytes());
}

fn read_list(p: &[u8], depth: i32) -> Option<Vec<Node>> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < p.len() {
        if p.len() - o < 12 {
            return None;
        }
        let id = u32::from_le_bytes(p[o..o + 4].try_into().unwrap());
        let size = u64::from_le_bytes(p[o + 4..o + 12].try_into().unwrap());
        if size > (p.len() - o - 12) as u64 {
            return None;
        }
        let body = &p[o + 12..o + 12 + size as usize];
        let container = (depth == 0 && id == 1) || (depth == 1 && id == 3);
        let node = if container {
            Node {
                id,
                body: Vec::new(),
                kids: read_list(body, depth + 1)?,
                container: true,
            }
        } else {
            Node {
                id,
                body: body.to_vec(),
                kids: Vec::new(),
                container: false,
            }
        };
        out.push(node);
        o += 12 + size as usize;
    }
    Some(out)
}

fn write_node(node: &Node, out: &mut Vec<u8>) {
    let at = out.len();
    out.resize(at + 12, 0);
    out[at..at + 4].copy_from_slice(&node.id.to_le_bytes());
    if node.container {
        for k in &node.kids {
            write_node(k, out);
        }
    } else {
        out.extend_from_slice(&node.body);
    }
    let size = (out.len() - at - 12) as u64;
    out[at + 4..at + 12].copy_from_slice(&size.to_le_bytes());
}

fn body_of(container: &Node) -> Vec<u8> {
    let mut out = Vec::new();
    for k in &container.kids {
        write_node(k, &mut out);
    }
    out
}

fn leaf(id: u32, body: Vec<u8>) -> Node {
    Node {
        id,
        body,
        kids: Vec::new(),
        container: false,
    }
}

fn leaf_text(id: u32, s: &str) -> Node {
    leaf(id, s.as_bytes().to_vec())
}

fn kid_mut(c: &mut Node, id: u32, mut k: usize) -> Option<&mut Node> {
    for n in &mut c.kids {
        if n.id == id {
            if k == 0 {
                return Some(n);
            }
            k -= 1;
        }
    }
    None
}

fn set_text(c: &mut Node, id: u32, s: &str) {
    if let Some(n) = kid_mut(c, id, 0) {
        n.body = s.as_bytes().to_vec();
    }
}

fn write_lfo(b: &mut Vec<u8>, l: &Lfo) {
    put_u8(b, 0, l.typ as i32);
    put_u8(b, 1, l.sync as i32);
    put_f32(b, 4, l.rate);
    put_f32(b, 8, l.phase);
    put_f32(b, 12, l.fade);
    put_f32(b, 16, l.extra);
}

fn same_lfo(a: &Lfo, b: &Lfo) -> bool {
    a.typ == b.typ
        && a.sync == b.sync
        && a.rate == b.rate
        && a.phase == b.phase
        && a.fade == b.fade
        && a.extra == b.extra
}

fn patch_program(c: &mut Node, was: &Program, p: &Program) {
    if let Some(n) = kid_mut(c, 0x64, 0) {
        if p.voice_mode != was.voice_mode {
            put_u8(&mut n.body, 4, p.voice_mode);
        }
        if p.glide_legato_only != was.glide_legato_only {
            put_u8(&mut n.body, 5, if p.glide_legato_only { 1 } else { 0 });
        }
        if p.gain != was.gain {
            put_f32(&mut n.body, 6, p.gain);
        }
        if p.glide != was.glide {
            put_f32(&mut n.body, 10, p.glide);
        }
        if get_u32(&n.body, 14) != p.zones.len() as u32 {
            put_u32(&mut n.body, 14, p.zones.len() as u32);
        }
    }
    if p.name != was.name {
        set_text(c, 0x66, &p.name);
    }
    if p.file != was.file {
        set_text(c, 0x67, &p.file);
    }
    if let Some(n) = kid_mut(c, 0x68, 0) {
        if p.shape1 != was.shape1 {
            put_u8(&mut n.body, 0, if p.shape1 { 1 } else { 0 });
        }
        if p.shape2 != was.shape2 {
            put_u8(&mut n.body, 1, if p.shape2 { 1 } else { 0 });
        }
        if p.shape1_amount != was.shape1_amount {
            put_f32(&mut n.body, 2, p.shape1_amount);
        }
        if p.shape2_amount != was.shape2_amount {
            put_f32(&mut n.body, 6, p.shape2_amount);
        }
    }
    if let Some(n) = kid_mut(c, 0x69, 0) {
        if p.delay_on != was.delay_on {
            put_u8(&mut n.body, 0, if p.delay_on { 1 } else { 0 });
        }
        if p.delay_cross != was.delay_cross {
            put_u8(&mut n.body, 1, if p.delay_cross { 1 } else { 0 });
        }
        for i in 0..4 {
            if p.delay[i] != was.delay[i] {
                put_f32(&mut n.body, 2 + 4 * i, p.delay[i]);
            }
        }
    }
    if let Some(n) = kid_mut(c, 0x6A, 0) {
        if p.reverb_on != was.reverb_on {
            put_u8(&mut n.body, 0, if p.reverb_on { 1 } else { 0 });
        }
        for i in 0..4 {
            if p.reverb[i] != was.reverb[i] {
                put_f32(&mut n.body, 1 + 4 * i, p.reverb[i]);
            }
        }
    }
    if let Some(n) = kid_mut(c, 0x6B, 0) {
        if p.chorus_on != was.chorus_on {
            put_u8(&mut n.body, 0, if p.chorus_on { 1 } else { 0 });
        }
        for i in 0..4 {
            if p.chorus[i] != was.chorus[i] {
                put_f32(&mut n.body, 1 + 4 * i, p.chorus[i]);
            }
        }
    }
    for k in 0..2 {
        if !same_lfo(&p.lfo[k], &was.lfo[k]) {
            if let Some(n) = kid_mut(c, 0x6C, k) {
                write_lfo(&mut n.body, &p.lfo[k]);
            }
        }
    }
    for k in 0..4 {
        if p.mod_value[k] != was.mod_value[k] {
            if let Some(n) = kid_mut(c, 0x6D, k) {
                put_f32(&mut n.body, 0, p.mod_value[k]);
            }
        }
    }
    for n in &mut c.kids {
        if n.id == 0x6E && n.body.len() >= 13 {
            let i = get_i32(&n.body, 0);
            if !(1..=99).contains(&i) {
                continue;
            }
            let g = &p.groups[i as usize];
            let w = &was.groups[i as usize];
            if g.mode != w.mode {
                put_u8(&mut n.body, 4, g.mode);
            }
            if g.probability != w.probability {
                put_f32(&mut n.body, 5, g.probability);
            }
            if g.vel_tolerance != w.vel_tolerance {
                put_f32(&mut n.body, 9, g.vel_tolerance);
            }
        }
    }
}

fn patch_zone(c: &mut Node, was: &Zone, z: &Zone) {
    if let Some(n) = kid_mut(c, 0x1F4, 0) {
        let b = &mut n.body;
        if z.root != was.root {
            put_u8(b, 0, z.root);
        }
        if z.low_key != was.low_key {
            put_u8(b, 1, z.low_key);
        }
        if z.high_key != was.high_key {
            put_u8(b, 2, z.high_key);
        }
        if z.low_vel != was.low_vel {
            put_u8(b, 3, z.low_vel);
        }
        if z.high_vel != was.high_vel {
            put_u8(b, 4, z.high_vel);
        }
        if z.exclusive_group != was.exclusive_group {
            put_u8(b, 5, z.exclusive_group);
        }
        if z.output != was.output {
            put_u8(b, 6, z.output);
        }
        if z.parallel_filters != was.parallel_filters {
            put_u8(b, 8, if z.parallel_filters { 1 } else { 0 });
        }
        if z.gain != was.gain {
            put_f32(b, 9, z.gain);
        }
        if z.pan != was.pan {
            put_f32(b, 13, z.pan);
        }
        if z.alt_group != was.alt_group {
            put_i32(b, 17, z.alt_group);
        }
    }
    if z.name != was.name {
        set_text(c, 0x1F5, &z.name);
    }
    if z.path != was.path {
        set_text(c, 0x1F6, &z.path);
    }
    if let Some(n) = kid_mut(c, 0x1F7, 0) {
        let b = &mut n.body;
        if z.frames != was.frames {
            put_i64(b, 0, z.frames);
        }
        if z.channels != was.channels {
            put_i32(b, 8, z.channels);
        }
        if z.beats != was.beats {
            put_i32(b, 12, z.beats);
        }
        if z.rate != was.rate {
            put_f32(b, 16, z.rate);
        }
        if z.loop_mode != was.loop_mode {
            put_i32(b, 20, z.loop_mode);
        }
        if z.loop_a != was.loop_a {
            put_i32(b, 24, z.loop_a);
        }
        if z.loop_b != was.loop_b {
            put_i32(b, 28, z.loop_b);
        }
        if z.offset != was.offset {
            put_i32(b, 32, z.offset);
        }
        if z.bits != was.bits {
            put_i32(b, 36, z.bits);
        }
    }
    if let Some(n) = kid_mut(c, 0x1F8, 0) {
        if z.pitch != was.pitch {
            put_f32(&mut n.body, 0, z.pitch);
        }
        if z.coarse != was.coarse {
            put_i8(&mut n.body, 4, z.coarse);
        }
        if z.fine != was.fine {
            put_i8(&mut n.body, 5, z.fine);
        }
        if z.key_track != was.key_track {
            put_i16(&mut n.body, 6, z.key_track);
        }
    }
    if let Some(n) = kid_mut(c, 0x1F9, 0) {
        if z.stretch_mode != was.stretch_mode {
            put_u8(&mut n.body, 0, z.stretch_mode);
        }
        if z.stretch_sync != was.stretch_sync {
            put_u8(&mut n.body, 1, z.stretch_sync);
        }
        for i in 0..3 {
            if z.stretch[i] != was.stretch[i] {
                put_f32(&mut n.body, 2 + 4 * i, z.stretch[i]);
            }
        }
    }
    if let Some(n) = kid_mut(c, 0x1FA, 0) {
        for i in 0..4 {
            if z.sends[i] != was.sends[i] {
                put_f32(&mut n.body, 4 * i, z.sends[i]);
            }
        }
    }
    for k in 0..2 {
        if let Some(n) = kid_mut(c, 0x1FB, k) {
            let f = &z.filter[k];
            let w = &was.filter[k];
            if f.typ != w.typ {
                put_u8(&mut n.body, 0, f.typ as i32);
            }
            if f.cutoff != w.cutoff {
                put_f32(&mut n.body, 4, f.cutoff);
            }
            if f.res != w.res {
                put_f32(&mut n.body, 8, f.res);
            }
            if f.shape != w.shape {
                put_f32(&mut n.body, 12, f.shape);
            }
            if f.extra != w.extra {
                put_f32(&mut n.body, 16, f.extra);
            }
        }
    }
    if let Some(n) = kid_mut(c, 0x1FC, 0) {
        if z.sync_tempo != was.sync_tempo {
            put_u8(&mut n.body, 0, if z.sync_tempo { 1 } else { 0 });
        }
        if z.slice_keys != was.slice_keys {
            put_u8(&mut n.body, 1, if z.slice_keys { 1 } else { 0 });
        }
    }
    if let Some(n) = kid_mut(c, 0x1FD, 0) {
        for i in 0..4 {
            if z.amp[i] != was.amp[i] {
                put_f32(&mut n.body, 4 * i, z.amp[i]);
            }
        }
    }
    for k in 0..4 {
        if let Some(n) = kid_mut(c, 0x1FE + k as u32, 0) {
            if z.fx_on[k] != was.fx_on[k] {
                put_u8(&mut n.body, 0, z.fx_on[k] as i32);
            }
            if z.fx[k][0] != was.fx[k][0] {
                put_f32(&mut n.body, 1, z.fx[k][0]);
            }
            if z.fx[k][1] != was.fx[k][1] {
                put_f32(&mut n.body, 5, z.fx[k][1]);
            }
        }
    }
    for k in 0..2 {
        if let Some(n) = kid_mut(c, 0x202, k) {
            for i in 0..4 {
                if z.mod_env[k][i] != was.mod_env[k][i] {
                    put_f32(&mut n.body, 4 * i, z.mod_env[k][i]);
                }
            }
        }
    }
    for k in 0..2 {
        if !same_lfo(&z.lfo[k], &was.lfo[k]) {
            if let Some(n) = kid_mut(c, 0x203, k) {
                write_lfo(&mut n.body, &z.lfo[k]);
            }
        }
    }
    for k in 0..16 {
        if let Some(n) = kid_mut(c, 0x204, k) {
            let m = &z.mods[k];
            let w = &was.mods[k];
            if m.src != w.src {
                put_u16(&mut n.body, 0, m.src);
            }
            if m.dst != w.dst {
                put_u16(&mut n.body, 2, m.dst);
            }
            if m.amount != w.amount {
                put_f32(&mut n.body, 4, m.amount);
            }
        }
    }
    if z.lynx
        && (!was.lynx
            || z.trigger != was.trigger
            || z.switch_low != was.switch_low
            || z.switch_high != was.switch_high
            || z.switch_default != was.switch_default
            || z.release_decay != was.release_decay)
    {
        let rec = lynx_zone_record(z);
        if let Some(n) = kid_mut(c, LYNX_ZONE_RECORD, 0) {
            n.body = rec;
        } else {
            let pos = c
                .kids
                .iter()
                .position(|n| n.id == 4)
                .unwrap_or(c.kids.len());
            c.kids.insert(pos, leaf(LYNX_ZONE_RECORD, rec));
        }
    }
    if z.path != was.path || z.frames != was.frames || z.embedded.is_empty() {
        c.kids.retain(|n| n.id != 0x205 && n.id != 0x206);
    }
}

fn zone_node(z: &Zone) -> Node {
    let mut kids = Vec::new();
    let mut h = vec![0u8; 25];
    put_u8(&mut h, 0, z.root);
    put_u8(&mut h, 1, z.low_key);
    put_u8(&mut h, 2, z.high_key);
    put_u8(&mut h, 3, z.low_vel);
    put_u8(&mut h, 4, z.high_vel);
    put_u8(&mut h, 5, z.exclusive_group);
    put_u8(&mut h, 6, z.output);
    put_u8(&mut h, 8, if z.parallel_filters { 1 } else { 0 });
    put_f32(&mut h, 9, z.gain);
    put_f32(&mut h, 13, z.pan);
    put_i32(&mut h, 17, z.alt_group);
    put_i32(&mut h, 21, 512);
    kids.push(leaf(0x1F4, h));
    kids.push(leaf_text(0x1F5, &z.name));
    kids.push(leaf_text(0x1F6, &z.path));

    let mut f = vec![0u8; 40];
    put_i64(&mut f, 0, z.frames);
    put_i32(&mut f, 8, z.channels);
    put_i32(&mut f, 12, z.beats);
    put_f32(&mut f, 16, z.rate);
    put_i32(&mut f, 20, z.loop_mode);
    put_i32(&mut f, 24, z.loop_a);
    put_i32(&mut f, 28, z.loop_b);
    put_i32(&mut f, 32, z.offset);
    put_i32(&mut f, 36, z.bits);
    kids.push(leaf(0x1F7, f));

    let mut t = vec![0u8; 8];
    put_f32(&mut t, 0, z.pitch);
    put_i8(&mut t, 4, z.coarse);
    put_i8(&mut t, 5, z.fine);
    put_i16(&mut t, 6, z.key_track);
    kids.push(leaf(0x1F8, t));

    let mut s = vec![0u8; 14];
    put_u8(&mut s, 0, z.stretch_mode);
    put_u8(&mut s, 1, z.stretch_sync);
    for i in 0..3 {
        put_f32(&mut s, 2 + 4 * i, z.stretch[i]);
    }
    kids.push(leaf(0x1F9, s));

    let mut snd = vec![0u8; 48];
    for i in 0..4 {
        put_f32(&mut snd, 4 * i, z.sends[i]);
    }
    kids.push(leaf(0x1FA, snd));

    for k in 0..2 {
        let mut b = vec![0u8; 20];
        put_u8(&mut b, 0, z.filter[k].typ as i32);
        put_f32(&mut b, 4, z.filter[k].cutoff);
        put_f32(&mut b, 8, z.filter[k].res);
        put_f32(&mut b, 12, z.filter[k].shape);
        put_f32(&mut b, 16, z.filter[k].extra);
        kids.push(leaf(0x1FB, b));
    }

    kids.push(leaf(
        0x1FC,
        vec![
            if z.sync_tempo { 1 } else { 0 },
            if z.slice_keys { 1 } else { 0 },
        ],
    ));

    let mut amp = vec![0u8; 16];
    for i in 0..4 {
        put_f32(&mut amp, 4 * i, z.amp[i]);
    }
    kids.push(leaf(0x1FD, amp));

    for k in 0..4 {
        let mut b = vec![0u8; 9];
        put_u8(&mut b, 0, z.fx_on[k] as i32);
        put_f32(&mut b, 1, z.fx[k][0]);
        put_f32(&mut b, 5, z.fx[k][1]);
        kids.push(leaf(0x1FE + k as u32, b));
    }

    for k in 0..2 {
        let mut b = vec![0u8; 16];
        for i in 0..4 {
            put_f32(&mut b, 4 * i, z.mod_env[k][i]);
        }
        kids.push(leaf(0x202, b));
    }

    for k in 0..2 {
        let mut b = vec![0u8; 20];
        write_lfo(&mut b, &z.lfo[k]);
        kids.push(leaf(0x203, b));
    }

    for m in &z.mods {
        let mut b = vec![0u8; 8];
        put_u16(&mut b, 0, m.src);
        put_u16(&mut b, 2, m.dst);
        put_f32(&mut b, 4, m.amount);
        kids.push(leaf(0x204, b));
    }

    if !z.embedded.is_empty() {
        kids.push(leaf(0x205, z.embedded.clone()));
    }
    if z.lynx {
        kids.push(leaf(LYNX_ZONE_RECORD, lynx_zone_record(z)));
    }
    kids.push(leaf(4, Vec::new()));

    Node {
        id: 3,
        body: Vec::new(),
        kids,
        container: true,
    }
}

fn empty_program(index: i32) -> Node {
    let mut kids = Vec::new();
    let mut h = vec![0u8; 30];
    put_i32(&mut h, 0, index);
    put_f32(&mut h, 6, 1.0);
    kids.push(leaf(0x64, h));
    kids.push(leaf_text(0x66, "---"));
    kids.push(leaf_text(0x67, ""));
    kids.push(leaf(0x68, vec![0u8; 10]));

    let mut d = vec![0u8; 18];
    put_f32(&mut d, 2, 0.75);
    put_f32(&mut d, 6, 0.75);
    put_f32(&mut d, 10, 0.5);
    put_f32(&mut d, 14, 0.75);
    kids.push(leaf(0x69, d));

    let mut r = vec![0u8; 17];
    put_f32(&mut r, 1, 0.25);
    put_f32(&mut r, 5, 0.5);
    put_f32(&mut r, 9, 0.75);
    put_f32(&mut r, 13, 0.25);
    kids.push(leaf(0x6A, r));

    let mut ch = vec![0u8; 17];
    put_f32(&mut ch, 1, 0.25);
    put_f32(&mut ch, 5, 0.5);
    put_f32(&mut ch, 9, 0.25);
    kids.push(leaf(0x6B, ch));

    for _ in 0..2 {
        let mut l = vec![0u8; 20];
        put_f32(&mut l, 4, 0.1);
        put_f32(&mut l, 8, 1.0);
        kids.push(leaf(0x6C, l));
    }

    for _ in 0..4 {
        kids.push(leaf(0x6D, vec![0u8; 4]));
    }

    for g in 0..100 {
        let mut b = vec![0u8; 13];
        put_i32(&mut b, 0, g);
        put_f32(&mut b, 5, 1.0);
        kids.push(leaf(0x6E, b));
    }

    kids.push(leaf(2, Vec::new()));
    Node {
        id: 1,
        body: Vec::new(),
        kids,
        container: true,
    }
}

fn slot_node_mut(doc: &mut Doc, slot: i32) -> Option<&mut Node> {
    doc.top
        .iter_mut()
        .find(|n| n.id == 5 && n.body.len() >= 521 && get_i32(&n.body, 0) == slot)
}

fn program_node_mut(doc: &mut Doc, index: usize) -> Option<&mut Node> {
    doc.top
        .iter_mut()
        .filter(|n| n.container && n.id == 1)
        .nth(index)
}

pub fn read_doc(state: &[u8]) -> Option<Doc> {
    if state.len() < 4 {
        return None;
    }
    let version = u32::from_le_bytes(state[0..4].try_into().unwrap());
    if !(36..=38).contains(&version) {
        return None;
    }
    let top = read_list(&state[4..], 0)?;
    Some(Doc { version, top })
}

pub fn write_doc(doc: &Doc) -> Vec<u8> {
    let mut out = Vec::from(doc.version.to_le_bytes());
    for n in &doc.top {
        write_node(n, &mut out);
    }
    out
}

/// Gives every zone record shorter than LYNX reads its full size (zeros; sample format bit depth 32).
/// Returns how many records were completed.
pub fn complete_short_zone_records(doc: &mut Doc) -> i32 {
    let mut completed = 0;
    for program in &mut doc.top {
        if program.id == 1 && program.container {
            for zone in &mut program.kids {
                if zone.id == 3 && zone.container {
                    for record in &mut zone.kids {
                        let want = zone_record_size(record.id);
                        if !record.container && record.body.len() < want {
                            let had = record.body.len();
                            record.body.resize(want, 0);
                            if record.id == 0x1F7 && had <= 36 {
                                put_i32(&mut record.body, 36, 32);
                            }
                            completed += 1;
                        }
                    }
                }
            }
        }
    }
    completed
}

/// A new DirectWave's state: no flags, 16 MIDI slots on programs 0..15, 128 empty programs named `"---"`.
pub fn fresh_doc() -> Doc {
    let mut doc = Doc {
        version: 37,
        top: Vec::new(),
    };
    doc.top.push(leaf(6, vec![0u8; 16]));
    doc.top.push(leaf(0x206, vec![1, 0, 0, 0, 0]));
    for k in 0..16 {
        let mut b = vec![0u8; 628];
        put_i32(&mut b, 0, k);
        put_u8(&mut b, 4, 0x3C);
        put_u8(&mut b, 520, k);
        put_u8(&mut b, 532, 0xC8);
        put_f32(&mut b, 572, 100.0 / 127.0);
        put_f32(&mut b, 576, 0.5);
        put_f32(&mut b, 580, 1.0);
        doc.top.push(leaf(5, b));
    }
    for p in 0..128 {
        doc.top.push(empty_program(p));
    }
    doc
}

pub fn program_count(doc: &Doc) -> usize {
    doc.top
        .iter()
        .filter(|n| n.container && n.id == 1)
        .count()
}

pub fn program(doc: &Doc, index: usize) -> Program {
    let Some(node) = doc.top.iter().filter(|n| n.container && n.id == 1).nth(index) else {
        return Program::default();
    };
    let body = body_of(node);
    parse_program(&body)
}

/// Writes `edited` over program record `index`: changed fields only; zones by their `origin` (`-1`: new).
pub fn set_program(doc: &mut Doc, index: usize, edited: &Program) {
    let was = program(doc, index);
    let Some(c) = program_node_mut(doc, index) else {
        return;
    };

    let mut old_zones = Vec::new();
    let mut rest = Vec::new();
    for n in std::mem::take(&mut c.kids) {
        if n.container && n.id == 3 {
            old_zones.push(n);
        } else {
            rest.push(n);
        }
    }

    let mut zones = Vec::with_capacity(edited.zones.len());
    for z in &edited.zones {
        if z.origin >= 0 && (z.origin as usize) < old_zones.len() {
            let mut node = old_zones[z.origin as usize].clone();
            patch_zone(&mut node, &was.zones[z.origin as usize], z);
            zones.push(node);
        } else {
            zones.push(zone_node(z));
        }
    }

    let mut end: Option<Node> = None;
    for n in rest {
        if n.id == 2 && !n.container {
            end = Some(n);
            continue;
        }
        c.kids.push(n);
    }
    c.kids.extend(zones);
    c.kids.push(end.unwrap_or_else(|| leaf(2, Vec::new())));
    patch_program(c, &was, edited);
}

pub fn slot_program(doc: &Doc, slot: i32) -> i32 {
    for n in &doc.top {
        if n.id == 5 && n.body.len() >= 521 && get_i32(&n.body, 0) == slot {
            return n.body[520] as i32;
        }
    }
    if slot == 0 { 0 } else { -1 }
}

pub fn set_slot_program(doc: &mut Doc, slot: i32, program_index: i32) {
    if let Some(n) = slot_node_mut(doc, slot) {
        put_u8(&mut n.body, 520, program_index.clamp(0, 127));
    }
}

/// A zone as FL's editor makes it for a new sample ("Add sample(s)", a drop).
pub fn new_zone(
    path: &str,
    name: &str,
    frames: i64,
    channels: i32,
    rate: f32,
    bits: i32,
    root: i32,
    low_key: i32,
    high_key: i32,
) -> Zone {
    let mut z = Zone::default();
    z.root = root;
    z.low_key = low_key;
    z.high_key = high_key;
    z.low_vel = 0;
    z.high_vel = 127;
    z.exclusive_group = 0;
    z.output = 0;
    z.parallel_filters = false;
    z.gain = 1.0;
    z.pan = 0.5;
    z.alt_group = 0;
    z.frames = frames;
    z.channels = channels;
    z.rate = rate;
    z.bits = bits;
    z.loop_mode = 0;
    z.loop_a = 0;
    z.loop_b = 0;
    z.offset = 0;

    let rate_i = rate as i64;
    let halves = if rate_i > 0 {
        ((frames * 2) / rate_i) as i32
    } else {
        0
    };
    let mut beats = 1;
    if halves >= 2 {
        let mut lo = 1;
        for p in 1..31 {
            let hi = 1 << p;
            if halves == hi {
                beats = hi;
                break;
            }
            if lo < halves && halves < hi {
                beats = if halves - lo < hi - halves { lo } else { hi };
                break;
            }
            lo = hi;
        }
    }
    z.beats = if frames > 0 && rate > 0.0 {
        beats * 4
    } else {
        16
    };

    z.pitch = 0.5;
    z.coarse = 0;
    z.fine = 0;
    z.key_track = 100;
    z.stretch_mode = 0;
    z.stretch_sync = 0;
    z.stretch = [0.5, 0.5, 1.0];
    z.sends = [0.5, 0.5, 0.5, 1.0];
    let cutoff = 5.0 / 10.583_333;
    for f in &mut z.filter {
        f.typ = 0;
        f.cutoff = cutoff;
        f.res = 0.5;
        f.shape = 0.0;
        f.extra = 0.0;
    }
    z.sync_tempo = false;
    z.slice_keys = false;
    z.amp = [0.0, 0.5, 1.0, 0.25];
    z.fx_on = [0; 4];
    z.fx = [[0.0, 1.0], [0.0, 1.0], [0.0, 1.0], [0.5, 1.0]];
    z.mod_env = [[0.0, 0.5, 0.5, 0.25]; 2];
    z.lfo[0] = Lfo {
        typ: 0,
        sync: 0,
        rate: 0.1,
        phase: 1.0,
        fade: 0.0,
        extra: 0.0,
    };
    z.lfo[1] = Lfo {
        typ: 0,
        sync: 0,
        rate: 0.55,
        phase: 1.0,
        fade: 0.0,
        extra: 0.0,
    };
    z.mods = [ModSlot::default(); 16];
    z.mods[0] = ModSlot {
        src: 2,
        dst: 2,
        amount: 1.0,
    };
    z.mods[1] = ModSlot {
        src: 3,
        dst: 34,
        amount: 0.75,
    };
    z.mods[2] = ModSlot {
        src: 12,
        dst: 1,
        amount: 0.5,
    };
    z.path = path.to_string();
    z.name = name.to_string();
    z.origin = -1;
    z
}

pub fn write_program_file(doc: &Doc, index: usize) -> Vec<u8> {
    let mut out = Vec::from(*b"DwPr");
    out.extend_from_slice(&38u32.to_le_bytes());
    let flags = doc
        .top
        .iter()
        .find(|n| n.id == 6 && !n.container)
        .cloned()
        .unwrap_or_else(|| leaf(6, vec![0u8; 16]));
    write_node(&flags, &mut out);
    if let Some(p) = doc.top.iter().filter(|n| n.container && n.id == 1).nth(index) {
        write_node(p, &mut out);
    }
    out
}

pub fn read_program_file(file: &[u8]) -> Option<Program> {
    if file.len() < 8 || &file[..4] != b"DwPr" {
        return None;
    }
    let doc = read_doc(&file[4..])?;
    if program_count(&doc) < 1 {
        return None;
    }
    Some(program(&doc, 0))
}

pub fn load_program(doc: &mut Doc, index: usize, mut loaded: Program) {
    for z in &mut loaded.zones {
        z.origin = -1;
    }
    let Some(node) = program_node_mut(doc, index) else {
        return;
    };
    *node = empty_program(index as i32);
    set_program(doc, index, &loaded);
}

pub fn write_bank_file(doc: &Doc) -> Vec<u8> {
    let mut out = Vec::from(*b"DwBk");
    out.extend_from_slice(&write_doc(doc));
    out
}

pub fn read_bank_file(file: &[u8]) -> Option<Doc> {
    if file.len() < 8 || &file[..4] != b"DwBk" {
        return None;
    }
    read_doc(&file[4..])
}

/// "Automap zone(s)": each zone with a sample spans from its root to below the next higher root
/// (127 at the top); then the zones starting lowest reach down to key 0.
pub fn automap(zones: &mut [Zone], has_sample: &[bool]) {
    let n = zones.len();
    for i in 0..n {
        if i < has_sample.len() && !has_sample[i] {
            continue;
        }
        let root = zones[i].root;
        let mut high = 127;
        for j in 0..n {
            if j != i && zones[j].root > root && zones[j].root <= high {
                high = zones[j].root - 1;
            }
        }
        zones[i].low_key = root;
        zones[i].high_key = high;
    }
    if n == 0 {
        return;
    }
    let lowest = zones.iter().map(|z| z.low_key).min().unwrap_or(127);
    for z in zones {
        if z.low_key == lowest {
            z.low_key = 0;
        }
    }
}

/// "Remap zone(s) as drumkit": zone `i`'s root becomes `(60 + i) % 128`, then `automap`.
pub fn remap_as_drumkit(zones: &mut [Zone], has_sample: &[bool]) {
    for (i, z) in zones.iter_mut().enumerate() {
        z.root = ((60 + i) % 128) as i32;
    }
    automap(zones, has_sample);
}

/// "Copy to all zones" / "Copy to selected zones": copies one field of `zones[from]` into every
/// other unlocked (`output == 0`) target zone.
pub fn copy_to_zones(zones: &mut [Zone], from: usize, what: CopyField, targets: &[bool]) {
    if from >= zones.len() {
        return;
    }
    let s = zones[from].clone();
    for (i, z) in zones.iter_mut().enumerate() {
        if i == from || z.output != 0 || (i < targets.len() && !targets[i]) {
            continue;
        }
        match what {
            CopyField::KeyTracking => z.key_track = s.key_track,
            CopyField::FineTune => z.fine = s.fine,
            CopyField::Ticks => z.beats = s.beats,
            CopyField::Transpose => z.coarse = s.coarse,
            CopyField::BeatSync => z.sync_tempo = s.sync_tempo,
            CopyField::WaveSlice => z.slice_keys = s.slice_keys,
            CopyField::MuteGroup => z.exclusive_group = s.exclusive_group,
            CopyField::SampleRate => z.rate = s.rate,
            CopyField::RootKey => z.root = s.root,
            CopyField::LowKey => z.low_key = s.low_key,
            CopyField::HighKey => z.high_key = s.high_key,
            CopyField::LowVelocity => z.low_vel = s.low_vel,
            CopyField::HighVelocity => z.high_vel = s.high_vel,
        }
    }
}

pub fn read_wav_info(w: &[u8]) -> Option<WavInfo> {
    if w.len() < 12 || &w[..4] != b"RIFF" || &w[8..12] != b"WAVE" {
        return None;
    }
    let mut info = WavInfo::default();
    let mut any = false;
    let mut o = 12usize;
    while o + 8 <= w.len() {
        let sz = u32::from_le_bytes(w[o + 4..o + 8].try_into().unwrap()) as usize;
        let b = &w[o + 8..];
        let avail = sz.min(w.len() - o - 8);
        if &w[o..o + 4] == b"smpl" && avail >= 36 {
            let unity = get_i32(b, 12);
            let loops = get_i32(b, 28);
            info.root = unity;
            any = true;
            if loops > 0 && avail >= 36 + 24 {
                let start = get_i32(b, 36 + 8);
                let end = get_i32(b, 36 + 12);
                info.loop_mode = 2;
                info.loop_a = start;
                info.loop_b = end + 1;
            }
        } else if &w[o..o + 4] == b"inst" && avail >= 7 {
            info.root = b[0] as i32;
            info.fine = (b[1] as i8) as i32;
            info.low_key = b[3] as i32;
            info.high_key = b[4] as i32;
            info.low_vel = b[5] as i32;
            info.high_vel = b[6] as i32;
            info.has_inst = true;
            any = true;
        }
        let step = 8usize
            .saturating_add(sz)
            .saturating_add(sz & 1);
        if step == 0 {
            break;
        }
        o = match o.checked_add(step) {
            Some(next) => next,
            None => break,
        };
    }
    if !any {
        return Some(WavInfo::default());
    }
    Some(info)
}

/// The zone's name for a file: the path up to its last `'.'`, after its last `'\\'` or `'/'`,
/// truncated to at most 127 bytes.
pub fn zone_name_of(path: &str) -> String {
    let mut s = match path.rfind('.') {
        Some(dot) => &path[..dot],
        None => path,
    };
    if let Some(slash) = s.rfind(['\\', '/']) {
        s = &s[slash + 1..];
    }
    if s.len() <= 127 {
        return s.to_string();
    }
    let mut end = 127;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Converts parsed SFZ regions into a DirectWave `Program`.
pub fn program_from_sfz(
    parsed: &sfz::Parsed,
    folder: &str,
    resolve: Option<&dyn Fn(&str) -> String>,
) -> Program {
    let mut p = Program::default();
    let to_f = |v: &str, fallback: f32| -> f32 {
        if v.is_empty() {
            fallback
        } else {
            v.trim().parse::<f32>().unwrap_or(fallback)
        }
    };

    for r in &parsed.regions {
        let mut sample = r.get("sample", "");
        if sample.is_empty() || sample.starts_with('*') {
            continue;
        }
        sample = format!("{}{}", r.get("__default_path", ""), sample);
        sample = sample.replace('\\', "/");
        let is_abs = sample.starts_with('/')
            || (sample.len() > 1 && sample.as_bytes()[1] == b':');
        let joined = if folder.is_empty() || is_abs {
            sample
        } else {
            format!("{folder}/{sample}")
        };
        let path = match resolve {
            Some(f) => f(&joined),
            None => joined,
        };
        if path.is_empty() {
            continue;
        }

        let offset_notes = to_f(&r.get("__note_offset", ""), 0.0) as i32
            + 12 * (to_f(&r.get("__octave_offset", ""), 0.0) as i32);
        let note = |opcode: &str, fallback: i32| -> i32 {
            let v = r.get(opcode, "");
            let n = if v.is_empty() { -1 } else { sfz::note_number(&v) };
            if n < 0 { fallback } else { n + offset_notes }
        };

        let mut lo = note("lokey", 0);
        let mut hi = note("hikey", 127);
        let mut root = note("pitch_keycenter", 60);
        let k = note("key", -1);
        if k >= 0 {
            lo = k;
            hi = k;
            root = note("pitch_keycenter", k);
        }

        let mut z = new_zone(
            &path,
            &zone_name_of(&path),
            0,
            0,
            44100.0,
            32,
            root.clamp(0, 127),
            lo.clamp(0, 127),
            hi.clamp(0, 127),
        );
        z.low_vel = (to_f(&r.get("lovel", ""), 0.0) as i32).clamp(0, 127);
        z.high_vel = (to_f(&r.get("hivel", ""), 127.0) as i32).clamp(0, 127);
        if z.low_key > z.high_key || z.low_vel > z.high_vel {
            continue;
        }
        z.key_track = to_f(&r.get("pitch_keytrack", ""), 100.0) as i32;
        z.coarse = (to_f(&r.get("transpose", ""), 0.0) as i32).clamp(-127, 127);
        let tune_val = r.get("tune", "");
        let cents = if !tune_val.is_empty() {
            to_f(&tune_val, 0.0)
        } else {
            to_f(&r.get("pitch", ""), 0.0)
        };
        z.pitch = (0.5 + cents / 2400.0).clamp(0.0, 1.0);
        let db = to_f(&r.get("volume", ""), 0.0) + to_f(&r.get("gain", ""), 0.0);
        z.gain = (10.0f64.powf(db as f64 / 20.0).sqrt() as f32).clamp(0.0, 1.0);
        z.pan = (0.5 + to_f(&r.get("pan", ""), 0.0) / 200.0).clamp(0.0, 1.0);
        z.offset = (to_f(&r.get("offset", ""), 0.0) as i32).max(0);

        let mode = r.get("loop_mode", &r.get("loopmode", ""));
        z.loop_mode = match mode.as_str() {
            "one_shot" => 1,
            "loop_continuous" => 2,
            "loop_sustain" => 3,
            "no_loop" => 0,
            _ => -1,
        };
        let ls = r.get("loop_start", &r.get("loopstart", ""));
        let le = r.get("loop_end", &r.get("loopend", ""));
        if !ls.is_empty() && !le.is_empty() {
            z.loop_a = to_f(&ls, 0.0) as i32;
            z.loop_b = to_f(&le, 0.0) as i32 + 1;
            if z.loop_mode < 0 {
                z.loop_mode = 2;
            }
        }
        if r.get("trigger", "") == "release" {
            z.lynx = true;
            z.trigger = 1;
            z.loop_mode = 0;
        }
        let sw = note("sw_last", -1);
        if (0..=127).contains(&sw) {
            z.lynx = true;
            z.switch_low = sw;
            z.switch_high = sw;
            let d = note("sw_default", -1);
            z.switch_default = if (0..=127).contains(&d) { d } else { -1 };
        }
        p.zones.push(z);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::directwave::{parse_state, played_program};

    fn three_zones() -> Doc {
        let mut doc = fresh_doc();
        let mut p = program(&doc, 0);
        p.zones.push(new_zone("C:\\s\\a.wav", "a", 44100, 1, 44100.0, 16, 48, 0, 127));
        p.zones.push(new_zone("C:\\s\\b.wav", "b", 88200, 2, 44100.0, 16, 60, 0, 127));
        p.zones.push(new_zone("C:\\s\\c.wav", "c", 1000, 1, 48000.0, 32, 72, 0, 127));
        set_program(&mut doc, 0, &p);
        doc
    }

    #[test]
    fn directwave_doc_roundtrips_and_rejects_invalid_versions() {
        let made = write_doc(&three_zones());
        let again = read_doc(&made).expect("valid doc");
        assert_eq!(write_doc(&again), made);
        let mut doc = again;
        let p0 = program(&doc, 0);
        set_program(&mut doc, 0, &p0);
        assert_eq!(write_doc(&doc), made);

        assert!(read_doc(&[1, 2, 3]).is_none());
        assert!(read_doc(&[39, 0, 0, 0]).is_none());
    }

    #[test]
    fn directwave_fresh_state_has_128_programs_and_16_slots() {
        let doc = fresh_doc();
        assert_eq!(program_count(&doc), 128);
        let p5 = program(&doc, 5);
        assert_eq!(p5.name, "---");
        assert!(p5.zones.is_empty());
        assert_eq!(slot_program(&doc, 0), 0);
        assert_eq!(slot_program(&doc, 15), 15);
    }

    #[test]
    fn directwave_program_edits_rewrite_only_their_fields() {
        let mut doc = three_zones();
        let p = program(&doc, 0);
        assert_eq!(p.zones.len(), 3);
        let a = &p.zones[0];
        assert_eq!(a.name, "a");
        assert_eq!(a.path, "C:\\s\\a.wav");
        assert_eq!(a.root, 48);
        assert_eq!(a.high_vel, 127);
        assert_eq!(a.key_track, 100);
        assert_eq!(a.gain, 1.0);
        assert_eq!(a.pan, 0.5);
        assert_eq!(a.pitch, 0.5);
        assert_eq!(a.amp[1], 0.5);
        assert_eq!(a.amp[2], 1.0);
        assert_eq!(a.amp[3], 0.25);
        assert_eq!(a.sends[2], 0.5);
        assert_eq!(a.sends[3], 1.0);
        assert_eq!(a.filter[0].typ, 0);
        assert_eq!(a.filter[1].res, 0.5);
        assert_eq!(a.mods[0].src, 2);
        assert_eq!(a.mods[0].dst, 2);
        assert_eq!(a.mods[0].amount, 1.0);
        assert_eq!(a.mods[1].dst, 34);
        assert_eq!(a.mods[2].src, 12);
        assert_eq!(a.beats, 8);
        assert_eq!(p.zones[1].beats, 16);
        assert_eq!(p.zones[2].beats, 4);
        assert_eq!(a.origin, 0);
        assert_eq!(p.zones[2].origin, 2);

        let state = write_doc(&doc);
        let parsed = parse_state(&state).expect("parse_state");
        assert_eq!(parsed.programs.len(), 1);

        let mut q = p.clone();
        q.zones[1].root = 64;
        q.zones[1].name = "renamed".to_string();
        q.voice_mode = 1;
        q.name = "Test".to_string();
        set_program(&mut doc, 0, &q);
        let back = program(&doc, 0);
        assert_eq!(back.zones[1].root, 64);
        assert_eq!(back.zones[1].name, "renamed");
        assert_eq!(back.voice_mode, 1);
        assert_eq!(back.name, "Test");
        assert_eq!(back.zones[0].root, 48);
        assert_eq!(back.zones[2].root, 72);

        let mut r = back;
        r.zones.swap(0, 2);
        r.zones.pop();
        set_program(&mut doc, 0, &r);
        let after = program(&doc, 0);
        assert_eq!(after.zones.len(), 2);
        assert_eq!(after.zones[0].name, "c");
        assert_eq!(after.zones[1].name, "renamed");
        assert!(parse_state(&write_doc(&doc)).is_some());
    }

    #[test]
    fn directwave_zone_menu_actions_as_fl() {
        let p = program(&three_zones(), 0);
        let mut z = p.zones.clone();
        automap(&mut z, &[true, true, true]);
        assert_eq!((z[0].low_key, z[0].high_key), (0, 59));
        assert_eq!((z[1].low_key, z[1].high_key), (60, 71));
        assert_eq!((z[2].low_key, z[2].high_key), (72, 127));

        let mut z = p.zones.clone();
        z[1].root = 48;
        z[2].low_key = 5;
        z[2].high_key = 9;
        automap(&mut z, &[true, true, false]);
        assert_eq!((z[0].low_key, z[0].high_key), (48, 71));
        assert_eq!((z[1].low_key, z[1].high_key), (48, 71));
        assert_eq!((z[2].low_key, z[2].high_key), (0, 9));

        let mut z = p.zones.clone();
        remap_as_drumkit(&mut z, &[true, true, true]);
        assert_eq!((z[0].root, z[1].root, z[2].root), (60, 61, 62));
        assert_eq!((z[0].low_key, z[0].high_key), (0, 60));
        assert_eq!((z[1].low_key, z[1].high_key), (61, 61));
        assert_eq!((z[2].low_key, z[2].high_key), (62, 127));

        let mut z = p.zones.clone();
        z[0].key_track = 50;
        z[2].output = 1;
        copy_to_zones(&mut z, 0, CopyField::KeyTracking, &[]);
        assert_eq!(z[1].key_track, 50);
        assert_eq!(z[2].key_track, 100);
        z[2].output = 0;
        copy_to_zones(&mut z, 0, CopyField::RootKey, &[false, false, true]);
        assert_eq!(z[1].root, 60);
        assert_eq!(z[2].root, 48);

        assert_eq!(zone_name_of("C:\\Samples\\Piano C4.wav"), "Piano C4");
        assert_eq!(zone_name_of("/a/b.c/kick"), "b");
        assert_eq!(zone_name_of("x.y.wav"), "x.y");

        let mut wav = Vec::from(*b"RIFF\0\0\0\0WAVE");
        let mut smpl = vec![0u8; 60];
        smpl[12] = 62;
        smpl[28] = 1;
        smpl[44] = 100;
        smpl[48] = 200;
        wav.extend_from_slice(b"smpl");
        wav.extend_from_slice(&(smpl.len() as u32).to_le_bytes());
        wav.extend_from_slice(&smpl);
        let info = read_wav_info(&wav).expect("wav info");
        assert_eq!(info.root, 62);
        assert_eq!(info.loop_mode, 2);
        assert_eq!(info.loop_a, 100);
        assert_eq!(info.loop_b, 201);
    }

    #[test]
    fn directwave_program_and_bank_files() {
        let mut doc = three_zones();
        let dwp = write_program_file(&doc, 0);
        assert!(dwp.len() > 8 && &dwp[..4] == b"DwPr" && dwp[4] == 38);
        let loaded = read_program_file(&dwp).expect("read_program_file");
        assert_eq!(loaded.zones.len(), 3);
        assert_eq!(loaded.zones[1].name, "b");

        load_program(&mut doc, 7, loaded);
        let p7 = program(&doc, 7);
        assert_eq!(p7.index, 7);
        assert_eq!(p7.zones.len(), 3);
        assert_eq!(p7.zones[2].root, 72);
        assert_eq!(write_program_file(&doc, 7).len(), dwp.len());

        let dwb = write_bank_file(&doc);
        let bank = read_bank_file(&dwb).expect("read_bank_file");
        assert_eq!(write_doc(&bank), write_doc(&doc));
        assert!(read_program_file(&dwb).is_none());
        assert!(read_bank_file(&dwp).is_none());
    }

    #[test]
    fn directwave_slot_program_picks_the_played_program() {
        let mut doc = three_zones();
        let p = program(&doc, 0);
        let mut three = program(&doc, 3);
        three.zones.push(p.zones[0].clone());
        three.zones[0].origin = -1;
        three.zones[0].name = "three".to_string();
        set_program(&mut doc, 3, &three);

        let st = parse_state(&write_doc(&doc)).unwrap();
        assert_eq!(played_program(&st).unwrap().index, 0);

        set_slot_program(&mut doc, 0, 3);
        let st = parse_state(&write_doc(&doc)).unwrap();
        let played = played_program(&st).unwrap();
        assert_eq!(played.index, 3);
        assert_eq!(played.zones[0].name, "three");

        set_slot_program(&mut doc, 0, 9);
        let st = parse_state(&write_doc(&doc)).unwrap();
        assert_eq!(played_program(&st).unwrap().index, 0);
    }

    #[test]
    fn directwave_program_from_sfz() {
        let parsed = sfz::parse(
            "<control> default_path=s\\ \n\
             <group> lovel=1 hivel=100 loop_mode=loop_continuous\n\
             <region> sample=a.wav lokey=c3 hikey=b3 pitch_keycenter=c4 tune=-50 volume=-6 pan=50\n\
             <region> sample=b.wav key=72 loop_mode=one_shot transpose=2\n\
             <region> sample=missing.wav key=10\n",
            None,
        );
        let resolve = |path: &str| -> String {
            if path.contains("missing") {
                String::new()
            } else {
                path.to_string()
            }
        };
        let p = program_from_sfz(&parsed, "/k", Some(&resolve));
        assert_eq!(p.zones.len(), 2);
        let a = &p.zones[0];
        assert_eq!(a.path, "/k/s/a.wav");
        assert_eq!(a.name, "a");
        assert_eq!((a.low_key, a.high_key, a.root), (48, 59, 60));
        assert_eq!((a.low_vel, a.high_vel), (1, 100));
        assert!((a.pitch - (0.5 - 50.0 / 2400.0)).abs() < 1e-6);
        assert!((a.gain * a.gain - 0.501187).abs() < 1e-4);
        assert_eq!(a.pan, 0.75);
        assert_eq!(a.loop_mode, 2);

        let b = &p.zones[1];
        assert_eq!((b.low_key, b.high_key, b.root), (72, 72, 72));
        assert_eq!(b.coarse, 2);
        assert_eq!(b.loop_mode, 1);
    }

    #[test]
    fn directwave_new_zone_is_fl_new_zone_byte_for_byte() {
        let fl_hex = concat!(
            "030000008403000000000000f401000019000000000000003c007f007f000000000000803f0000003f0000000000020000f501000004000000000000",
            "00746f6e65f60100002300000000000000453a5c6c796e782d776f726b5c6477617665313930687a5c666c5c746f6e652e776176f701000028000000",
            "00000000b8ce000000000000010000000800000000442c470000000000000000000000000000000010000000f801000008000000000000000000003f",
            "00006400f90100000e0000000000000000000000003f0000003f0000803ffa01000030000000000000000000003f0000003f0000003f0000803f0000",
            "000000000000000000000000000000000000000000000000000000000000fb010000140000000000000000000000c8e3f13e0000003f000000000000",
            "0000fb010000140000000000000000000000c8e3f13e0000003f0000000000000000fc01000002000000000000000000fd0100001000000000000000",
            "000000000000003f0000803f0000803efe010000090000000000000000000000000000803fff010000090000000000000000000000000000803f0002",
            "0000090000000000000000000000000000803f010200000900000000000000000000003f0000803f020200001000000000000000000000000000003f",
            "0000003f0000803e020200001000000000000000000000000000003f0000003f0000803e03020000140000000000000000000000cdcccc3d0000803f",
            "000000000000000003020000140000000000000000000000cdcc0c3f0000803f0000000000000000040200000800000000000000020002000000803f",
            "040200000800000000000000030022000000403f0402000008000000000000000c0001000000003f040200000800000000000000000000000000003f",
            "040200000800000000000000000000000000003f040200000800000000000000000000000000003f040200000800000000000000000000000000003f",
            "040200000800000000000000000000000000003f040200000800000000000000000000000000003f040200000800000000000000000000000000003f",
            "040200000800000000000000000000000000003f040200000800000000000000000000000000003f040200000800000000000000000000000000003f",
            "040200000800000000000000000000000000003f040200000800000000000000000000000000003f040200000800000000000000000000000000003f",
            "040000000000000000000000",
        );
        let expected: Vec<u8> = (0..fl_hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&fl_hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(expected.len(), 912);

        let mut doc = fresh_doc();
        let mut p = program(&doc, 0);
        let path = "E:\\lynx-work\\dwave190hz\\fl\\tone.wav";
        p.zones.push(new_zone(path, &zone_name_of(path), 52920, 1, 44100.0, 16, 60, 0, 127));
        set_program(&mut doc, 0, &p);
        let state = write_doc(&doc);
        assert!(state.windows(expected.len()).any(|w| w == expected.as_slice()));
    }

    #[test]
    fn directwave_drag_zone_gestures() {
        let mut base = Zone::default();
        base.root = 60;
        base.low_key = 50;
        base.high_key = 70;
        base.low_vel = 20;
        base.high_vel = 100;

        let moved = drag_zone(&base, ZoneHandle::Body, 10, -5, false);
        assert_eq!((moved.low_key, moved.high_key, moved.low_vel, moved.high_vel, moved.root), (60, 80, 15, 95, 60));

        let moved_alt = drag_zone(&base, ZoneHandle::Body, 100, 100, true);
        assert_eq!((moved_alt.low_key, moved_alt.high_key, moved_alt.low_vel, moved_alt.high_vel, moved_alt.root), (107, 127, 47, 127, 117));

        let low = drag_zone(&base, ZoneHandle::LowCorner, 30, -30, false);
        assert_eq!((low.low_key, low.low_vel), (70, 0));

        let high = drag_zone(&base, ZoneHandle::HighCorner, -30, 50, false);
        assert_eq!((high.high_key, high.high_vel), (50, 127));
    }

    #[test]
    fn drag_zone_clamps_at_the_edges() {
        let base = Zone { root: 60, low_key: 50, high_key: 70, low_vel: 20, high_vel: 100, ..Default::default() };
        // the body stops at 0 / 127; Alt moves the root by what the keys could move
        let moved = drag_zone(&base, ZoneHandle::Body, -100, -100, false);
        assert_eq!((moved.low_key, moved.high_key, moved.low_vel, moved.high_vel, moved.root), (0, 20, 0, 80, 60));
        let moved = drag_zone(&base, ZoneHandle::Body, -100, 0, true);
        assert_eq!((moved.low_key, moved.high_key, moved.root), (0, 20, 10));
        let moved = drag_zone(&base, ZoneHandle::Body, 100, 100, true);
        assert_eq!((moved.low_key, moved.high_key, moved.low_vel, moved.high_vel, moved.root), (107, 127, 47, 127, 117));
        // a corner never crosses the other edge
        let low = drag_zone(&base, ZoneHandle::LowCorner, 100, 100, false);
        assert_eq!((low.low_key, low.low_vel), (70, 100));
        let high = drag_zone(&base, ZoneHandle::HighCorner, -100, -100, false);
        assert_eq!((high.high_key, high.high_vel), (50, 20));
    }

    #[test]
    fn wav_info_and_zone_names_edges() {
        assert!(read_wav_info(b"").is_none());
        assert!(read_wav_info(b"RIFF\0\0\0\0WAVX").is_none());
        let mut riff = b"RIFF\0\0\0\0WAVE".to_vec();
        // no smpl / inst chunk: the defaults
        assert_eq!(read_wav_info(&riff), Some(WavInfo::default()));
        // an inst chunk, after an odd-sized junk chunk
        riff.extend_from_slice(b"junk");
        riff.extend_from_slice(&3u32.to_le_bytes());
        riff.extend_from_slice(&[1, 2, 3, 0]); // odd size: one pad byte
        riff.extend_from_slice(b"inst");
        riff.extend_from_slice(&7u32.to_le_bytes());
        riff.extend_from_slice(&[60, 0xFB, 0, 10, 20, 30, 40]);
        let info = read_wav_info(&riff).expect("info");
        assert_eq!(
            (info.root, info.fine, info.low_key, info.high_key, info.low_vel, info.high_vel, info.has_inst),
            (60, -5, 10, 20, 30, 40, true)
        );
        // a smpl chunk without loops: the root only
        let mut w = b"RIFF\0\0\0\0WAVE".to_vec();
        let mut smpl = vec![0u8; 36];
        smpl[12] = 64;
        w.extend_from_slice(b"smpl");
        w.extend_from_slice(&36u32.to_le_bytes());
        w.extend_from_slice(&smpl);
        let info = read_wav_info(&w).expect("info");
        assert_eq!((info.root, info.loop_mode, info.loop_a, info.loop_b), (64, -1, 0, 0));

        // names: extension and folder, a dot in the folder, and a 127-byte UTF-8 cut
        assert_eq!(zone_name_of("C:\\a\\b.c\\kick"), "b");
        assert_eq!(zone_name_of(".hidden"), "");
        assert_eq!(zone_name_of("x.y.wav"), "x.y");
        assert_eq!(zone_name_of(&"a".repeat(127)).len(), 127);
        assert_eq!(zone_name_of(&"a".repeat(128)), "a".repeat(127));
        let mut utf8 = "a".repeat(126);
        utf8.push('é');
        assert_eq!(zone_name_of(&utf8), "a".repeat(126)); // the cut stays on a char boundary
    }

    #[test]
    fn short_zone_records_are_completed_once() {
        let record = |id: u32, body: Vec<u8>| Node { id, body, kids: Vec::new(), container: false };
        let zone = Node {
            id: 3, body: Vec::new(), container: true,
            kids: vec![
                record(0x1F7, vec![0u8; 36]),
                record(0x1F8, vec![1, 2]),
                record(0x1F8, vec![0u8; 8]),
                record(0x999, vec![1]),
                record(0x1F4, vec![0u8; 40]),
            ],
        };
        let mut doc = Doc { version: 38, top: vec![Node { id: 1, body: Vec::new(), kids: vec![zone], container: true }] };
        assert_eq!(complete_short_zone_records(&mut doc), 2);
        let recs = &doc.top[0].kids[0].kids;
        assert_eq!(recs[0].body.len(), 40);
        assert_eq!(recs[0].body[36..40], 32i32.to_le_bytes());
        assert_eq!(recs[1].body, vec![1, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(complete_short_zone_records(&mut doc), 0);
        // only program > zone > record is reached
        let mut doc = Doc { version: 38, top: vec![Node { id: 1, body: Vec::new(), kids: vec![record(0x1F8, vec![1])], container: true }] };
        assert_eq!(complete_short_zone_records(&mut doc), 0);
    }

    #[test]
    fn fresh_slots_and_missing_programs() {
        let mut doc = fresh_doc();
        assert_eq!((doc.version, program_count(&doc)), (37, 128));
        for k in 0..16 {
            assert_eq!(slot_program(&doc, k), k);
        }
        assert_eq!(slot_program(&doc, 16), -1);
        set_slot_program(&mut doc, 3, 200);
        assert_eq!(slot_program(&doc, 3), 127);
        set_slot_program(&mut doc, 3, -1);
        assert_eq!(slot_program(&doc, 3), 0);
        set_slot_program(&mut doc, 99, 5); // no such slot: nothing
        assert_eq!(slot_program(&doc, 99), -1);
        // no program at that index: the default, and an edit does nothing
        assert_eq!(program(&doc, 999), Program::default());
        let before = write_doc(&doc);
        set_program(&mut doc, 999, &Program::default());
        load_program(&mut doc, 999, Program::default());
        assert_eq!(write_doc(&doc), before);
        let empty = Doc::default();
        assert_eq!((slot_program(&empty, 0), slot_program(&empty, 1)), (0, -1));
    }

    #[test]
    fn new_zone_beats_from_the_rate() {
        let z = new_zone("p", "n", 1000, 2, 1000.0, 16, 60, 10, 20);
        assert_eq!((z.frames, z.channels, z.bits, z.root, z.low_key, z.high_key), (1000, 2, 16, 60, 10, 20));
        assert_eq!((z.low_vel, z.high_vel, z.pan, z.gain, z.origin), (0, 127, 0.5, 1.0, -1));
        assert_eq!(z.beats, 8); // two halves of a second -> 2 beats of 4
        assert_eq!(new_zone("", "", 2000, 1, 1000.0, 16, 60, 0, 127).beats, 16);
        assert_eq!(new_zone("", "", 3000, 1, 1000.0, 16, 60, 0, 127).beats, 32);
        assert_eq!(new_zone("", "", 1, 1, 1000.0, 16, 60, 0, 127).beats, 4);
        assert_eq!(new_zone("", "", 1000, 1, 0.0, 16, 60, 0, 127).beats, 16);
        assert_eq!(new_zone("", "", 0, 1, 1000.0, 16, 60, 0, 127).beats, 16);
    }

    #[test]
    fn empty_doc_files_and_missing_program() {
        let doc = Doc { version: 38, top: Vec::new() };
        let dwp = write_program_file(&doc, 0);
        assert_eq!(&dwp[..4], b"DwPr");
        assert_eq!(u32::from_le_bytes(dwp[4..8].try_into().unwrap()), 38);
        assert!(read_program_file(&dwp).is_none()); // no program in it
        let mut wrong = dwp.clone();
        wrong[0] = b'X';
        assert!(read_program_file(&wrong).is_none());
        assert!(read_program_file(&dwp[..7]).is_none());
        let dwb = write_bank_file(&doc);
        assert_eq!(&dwb[..4], b"DwBk");
        assert!(read_bank_file(&dwb).is_some());
        assert!(read_program_file(&dwb).is_none());
        assert!(read_bank_file(&dwp).is_none());
        // truncated state: either a partial document or none, never a panic
        let state = write_doc(&fresh_doc());
        for n in [0usize, 1, 4, 12, state.len() / 2, state.len() - 1] {
            let _ = read_doc(&state[..n]);
        }
    }

    #[test]
    fn copy_to_zones_targets_and_locks() {
        let mut source = Zone::default();
        source.fine = 9;
        let mut target = Zone::default();
        target.fine = 1;
        let locked = Zone { output: 1, fine: 2, ..Default::default() };
        let mut zones = vec![source, target, locked];
        // out of range: nothing
        copy_to_zones(&mut zones, 5, CopyField::FineTune, &[]);
        assert_eq!(zones[1].fine, 1);
        // a target list shorter than the zones: the rest are still copied, unless the zone is locked
        copy_to_zones(&mut zones, 0, CopyField::FineTune, &[false]);
        assert_eq!(zones[1].fine, 9);
        assert_eq!(zones[2].fine, 2);
        // an empty zone list is fine
        automap(&mut [], &[]);
    }
}
