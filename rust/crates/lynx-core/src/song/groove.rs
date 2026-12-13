//! The groove pool: timing and accent templates. Port of `src/core/Groove.{h,cpp}`.

use std::sync::OnceLock;

use lynx_formats::xml;

use super::clip::{Clip, ClipKind};
use super::notechance;
use super::pattern::Pattern;
use super::project::{ClipGrid, Groove, GrooveBase, GroovePoint, GroovePool};
use super::song::Song;
use super::meter::PPQ;

pub const MAX_AMOUNT: f32 = 1.3;

pub fn base_ticks(base: GrooveBase) -> i64 {
    match base {
        GrooveBase::Quarter => PPQ as i64,
        GrooveBase::Eighth => PPQ as i64 / 2,
        GrooveBase::EighthTriplet => PPQ as i64 / 3,
        GrooveBase::Sixteenth => PPQ as i64 / 4,
        GrooveBase::SixteenthTriplet => PPQ as i64 / 6,
        GrooveBase::ThirtySecond => PPQ as i64 / 8,
    }
}

pub fn base_name(base: GrooveBase) -> &'static str {
    match base {
        GrooveBase::Quarter => "1/4",
        GrooveBase::Eighth => "1/8",
        GrooveBase::EighthTriplet => "1/8T",
        GrooveBase::Sixteenth => "1/16",
        GrooveBase::SixteenthTriplet => "1/16T",
        GrooveBase::ThirtySecond => "1/32",
    }
}

// ---- the pool ----------------------------------------------------------------------

pub fn find(pool: &GroovePool, id: u32) -> Option<&Groove> {
    if id == 0 {
        return None;
    }
    pool.grooves.iter().find(|g| g.id == id)
}

pub fn find_mut(pool: &mut GroovePool, id: u32) -> Option<&mut Groove> {
    if id == 0 {
        return None;
    }
    pool.grooves.iter_mut().find(|g| g.id == id)
}

fn tidy(g: &mut Groove) {
    g.base = match g.base {
        GrooveBase::Quarter => GrooveBase::Quarter,
        GrooveBase::Eighth => GrooveBase::Eighth,
        GrooveBase::EighthTriplet => GrooveBase::EighthTriplet,
        GrooveBase::Sixteenth => GrooveBase::Sixteenth,
        GrooveBase::SixteenthTriplet => GrooveBase::SixteenthTriplet,
        GrooveBase::ThirtySecond => GrooveBase::ThirtySecond,
    };
    g.quantize = g.quantize.clamp(0.0, 1.0);
    g.timing = g.timing.clamp(0.0, 1.0);
    g.random = g.random.clamp(0.0, 1.0);
    g.velocity = g.velocity.clamp(-1.0, 1.0);
    g.length = g.length.max(base_ticks(g.base));
    for p in &mut g.points {
        p.tick = p.tick.clamp(0, g.length - 1);
        p.velocity = p.velocity.clamp(0.0, 1.0);
    }
    g.points.sort_by_key(|p| p.tick);
}

pub fn add(pool: &mut GroovePool, mut groove: Groove) -> u32 {
    let mut id = 1;
    for g in &pool.grooves {
        id = id.max(g.id + 1);
    }
    groove.id = id;
    tidy(&mut groove);
    pool.grooves.push(groove);
    id
}

pub fn remove(song: &mut Song, id: u32) -> bool {
    let Some(at) = song.grooves.grooves.iter().position(|g| g.id == id) else {
        return false;
    };
    if id == 0 {
        return false;
    }
    song.grooves.grooves.remove(at);
    if let Some(grid) = &mut song.clip_grid {
        for s in &mut grid.slots {
            if s.groove == id {
                s.groove = 0;
            }
        }
    }
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.groove == id {
                c.groove = 0;
            }
        }
    });
    true
}

// The local part of ClipLauncher's slot lookup.
fn clip_index_at(grid: &ClipGrid, track: i32, scene: i32) -> i32 {
    for (i, c) in grid.clips.iter().enumerate() {
        if c.track == track
            && c.length <= 0
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
        {
            return i as i32;
        }
    }
    -1
}

pub fn clip_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<&Clip> {
    let i = clip_index_at(grid, track, scene);
    if i >= 0 { grid.clips.get(i as usize) } else { None }
}

pub fn settings_at(grid: &mut ClipGrid, track: i32, scene: i32) -> Option<&mut super::project::ClipGridSlot> {
    let i = clip_index_at(grid, track, scene);
    if i < 0 {
        return None;
    }
    let slot = grid.clips[i as usize].grid_slot;
    if slot < 0 { None } else { grid.slots.get_mut(slot as usize) }
}

pub fn users(song: &Song, id: u32) -> i32 {
    let mut n = 0;
    if id != 0 {
        if let Some(grid) = &song.clip_grid {
            for c in &grid.clips {
                if c.length > 0
                    && c.grid_slot >= 0
                    && (c.grid_slot as usize) < grid.slots.len()
                    && grid.slots[c.grid_slot as usize].groove == id
                {
                    n += 1;
                }
            }
        }
        let mut count = |clips: &[Clip]| {
            for c in clips {
                if c.grid_slot < 0 && c.groove == id && c.kind == ClipKind::Pattern && c.length > 0 {
                    n += 1;
                }
            }
        };
        count(song.playlist.as_slice());
        for (i, a) in song.arrangements.iter().enumerate() {
            if i as i32 != song.current_arrangement {
                count(a.clips.as_slice());
            }
        }
    }
    n
}

pub fn of_clip<'a>(song: &'a Song, clip: &Clip) -> Option<&'a Groove> {
    if song.grooves.grooves.is_empty() {
        return None;
    }
    if clip.grid_slot < 0 {
        return if clip.kind == ClipKind::Pattern { find(&song.grooves, clip.groove) } else { None };
    }
    let grid = song.clip_grid.as_ref()?;
    if (clip.grid_slot as usize) >= grid.slots.len() {
        return None;
    }
    find(&song.grooves, grid.slots[clip.grid_slot as usize].groove)
}

pub fn set_clip_groove(song: &mut Song, track: i32, scene: i32, id: u32) -> bool {
    if song.clip_grid.is_none() || (id != 0 && find(&song.grooves, id).is_none()) {
        return false;
    }
    let Some(grid) = &mut song.clip_grid else {
        return false;
    };
    let Some(slot) = settings_at(grid, track, scene) else {
        return false;
    };
    slot.groove = id;
    true
}

pub fn set_playlist_clip_groove(song: &mut Song, clips: &[i32], id: u32) -> bool {
    if id != 0 && find(&song.grooves, id).is_none() {
        return false;
    }
    let mut any = false;
    for &i in clips {
        if i >= 0 && (i as usize) < song.playlist.size() && song.playlist[i as usize].kind == ClipKind::Pattern {
            song.playlist.edit()[i as usize].groove = id;
            any = true;
        }
    }
    any
}

// ---- the maths ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Played {
    pub start: i64,
    pub velocity: f32,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    found: bool,
    offset: f64,
    accent: f32,
}

fn slot_at(g: &Groove, grid: i64) -> Slot {
    let mut out = Slot { accent: 1.0, ..Default::default() };
    if g.points.is_empty() {
        return out;
    }
    let half = base_ticks(g.base) as f64 / 2.0;
    let length = g.length as f64;
    let mut best = half + 1.0;
    let mut consider = |p: &GroovePoint, shift: f64, out: &mut Slot, best: &mut f64| {
        let d = p.tick as f64 + shift - grid as f64;
        if d > -half && d <= half && d.abs() < *best {
            *best = d.abs();
            *out = Slot { found: true, offset: d, accent: p.velocity };
        }
    };
    let it = g.points.partition_point(|p| p.tick < grid);
    for p in &g.points[it..] {
        if p.tick as f64 - grid as f64 > half {
            break;
        }
        consider(p, 0.0, &mut out, &mut best);
    }
    for p in g.points[..it].iter().rev() {
        if grid as f64 - p.tick as f64 >= half {
            break;
        }
        consider(p, 0.0, &mut out, &mut best);
    }
    if (grid as f64) < half {
        for p in g.points.iter().rev() {
            if length - p.tick as f64 >= half {
                break;
            }
            consider(p, -length, &mut out, &mut best);
        }
    }
    if length - grid as f64 <= half {
        for p in &g.points {
            if p.tick as f64 > half {
                break;
            }
            consider(p, length, &mut out, &mut best);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Range {
    low: f32,
    high: f32,
}

fn accent_range(g: &Groove) -> Range {
    let mut r = Range { low: 1.0, high: 0.0 };
    for p in &g.points {
        r.low = r.low.min(p.velocity);
        r.high = r.high.max(p.velocity);
    }
    if g.points.is_empty() || r.high <= 0.0 {
        return Range { low: 1.0, high: 1.0 };
    }
    r
}

fn random_span(base: i64) -> f64 {
    base as f64 / 4.0
}

pub fn apply(g: &Groove, amount: f32, start: i64, velocity: f32, bits: u32) -> Played {
    let base = base_ticks(g.base) as f64;
    let scale = amount.clamp(0.0, MAX_AMOUNT) as f64;
    let mut at = start as f64;

    let nearest = (at / base + 0.5).floor() * base;
    at += (nearest - at) * g.quantize as f64;

    let grid = ((at / base + 0.5).floor() * base).round() as i64;
    let length = g.length.max(1);
    let slot = slot_at(g, ((grid % length) + length) % length);
    if slot.found {
        at += slot.offset * g.timing as f64 * scale;
    }

    if g.random > 0.0 && scale > 0.0 {
        at += (bits as f64 / 4294967296.0 * 2.0 - 1.0) * random_span(base_ticks(g.base)) * g.random as f64 * scale;
    }

    let mut out = Played { start: (at.round() as i64).max(0), velocity };

    if slot.found && g.velocity != 0.0 && scale > 0.0 {
        let range = accent_range(g);
        let level = slot.accent as f64 / range.high as f64;
        let mirrored = (range.low as f64 + range.high as f64 - slot.accent as f64) / range.high as f64;
        let a = (g.velocity.abs() as f64 * scale).min(1.0);
        let factor = 1.0 + a * ((if g.velocity > 0.0 { level } else { mirrored }) - 1.0);
        out.velocity = ((velocity as f64 * factor) as f32).clamp(1.0 / 127.0, 1.0);
    }
    out
}

pub fn max_shift(g: &Groove, amount: f32) -> i64 {
    let base = base_ticks(g.base) as f64;
    let scale = amount.clamp(0.0, MAX_AMOUNT) as f64;
    (base / 2.0 * g.quantize as f64
        + base / 2.0 * g.timing as f64 * scale
        + random_span(base_ticks(g.base)) * g.random as f64 * scale)
        .ceil() as i64
        + 1
}

pub fn random_bits(seed: u32, note_index: usize, pass: i64) -> u32 {
    (notechance::mix(notechance::context(seed, 0x67726F6F7665 + note_index as u64, pass)) >> 32) as u32
}

// ---- commit ------------------------------------------------------------------------

fn write_through(song: &mut Song, clip: &mut Clip, groove: &Groove) {
    let mut pattern = clip.pattern;
    let mut uses = 0;
    let mut count = |clips: &[Clip]| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern == pattern && c.length > 0 {
                uses += 1;
            }
        }
    };
    count(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            count(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        count(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                count(&version.clips);
            }
        }
    }
    if uses > 1 {
        let mut copy = song.patterns[pattern as usize].clone();
        copy.uid = 0;
        song.patterns.push(copy);
        pattern = song.patterns.len() as i32 - 1;
        clip.pattern = pattern;
    }
    let amount = song.grooves.amount;
    let seed = song.chance_seed;
    let notes = &mut song.patterns[pattern as usize];
    for (i, n) in notes.notes.edit().iter_mut().enumerate() {
        let played = apply(groove, amount, n.start, n.velocity, random_bits(seed, i, 0));
        n.start = played.start;
        n.velocity = played.velocity;
    }
    notes.sort_notes();
}

pub fn commit(song: &mut Song, track: i32, scene: i32) -> bool {
    let Some(grid) = &song.clip_grid else {
        return false;
    };
    let Some(clip) = clip_at(grid, track, scene) else {
        return false;
    };
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || clip.pattern as usize >= song.patterns.len() {
        return false;
    }
    let Some(g) = of_clip(song, clip) else {
        return false;
    };
    let groove = g.clone();
    let mut clip = clip.clone();
    write_through(song, &mut clip, &groove);
    if let Some(grid) = &mut song.clip_grid {
        if let Some(i) = (0..grid.clips.len()).find(|&i| {
            grid.clips[i].track == track && grid.clips[i].length <= 0 && grid.slots.get(grid.clips[i].grid_slot.max(0) as usize).map(|s| s.scene == scene).unwrap_or(false)
        }) {
            grid.clips[i] = clip;
        }
        if let Some(slot) = settings_at(grid, track, scene) {
            slot.groove = 0;
        }
    }
    true
}

pub fn commit_playlist_clip(song: &mut Song, index: usize) -> bool {
    if index >= song.playlist.size() {
        return false;
    }
    let mut clip = song.playlist[index].clone();
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || clip.pattern as usize >= song.patterns.len() {
        return false;
    }
    let Some(g) = of_clip(song, &clip) else {
        return false;
    };
    let groove = g.clone();
    write_through(song, &mut clip, &groove);
    clip.groove = 0;
    song.playlist.edit()[index] = clip;
    true
}

pub fn extract(pattern: &Pattern, length: i64, base: GrooveBase, name: &str) -> Groove {
    let mut g = Groove { name: name.to_string(), base, ..Default::default() };
    let step = base_ticks(base);
    g.length = step.max((length + step - 1) / step * step);
    let slots = (g.length / step) as usize;
    let mut loudest: Vec<Option<usize>> = vec![None; slots];
    for (i, n) in pattern.notes.iter().enumerate() {
        if n.muted || n.start < 0 {
            continue;
        }
        let slot = (((n.start + step / 2) / step) % slots as i64) as usize;
        if n.start >= g.length + step / 2 {
            continue;
        }
        if loudest[slot].map(|k| n.velocity > pattern.notes[k].velocity).unwrap_or(true) {
            loudest[slot] = Some(i);
        }
    }
    for (s, found) in loudest.iter().enumerate() {
        if let Some(k) = found {
            let n = &pattern.notes[*k];
            let mut tick = n.start;
            if s == 0 && tick > g.length / 2 {
                tick -= g.length;
            }
            g.points.push(GroovePoint { tick: ((tick % g.length) + g.length) % g.length, velocity: n.velocity });
        }
    }
    tidy(&mut g);
    g
}

pub fn extract_from_clip(song: &Song, clip: &Clip, base: GrooveBase, name: &str) -> Groove {
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || clip.pattern as usize >= song.patterns.len() || clip.length <= 0 {
        return Groove { name: name.to_string(), base, ..Default::default() };
    }
    let mut window = Pattern::default();
    for mut n in song.patterns[clip.pattern as usize].notes.iter().cloned() {
        if n.start >= clip.offset && n.start < clip.offset + clip.length {
            n.start -= clip.offset;
            window.notes.push(n);
        }
    }
    extract(&window, clip.length, base, name)
}

// ---- LYNX's own grooves -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct BankEntry {
    pub folder: &'static str,
    pub groove: Groove,
}

fn named(name: &str, base: GrooveBase, length: i64) -> Groove {
    Groove { name: name.to_string(), base, length, ..Default::default() }
}

fn swing(what: &str, base: GrooveBase, percent: i32) -> Groove {
    let step = base_ticks(base);
    let mut g = named(&format!("Swing {what} {percent}"), base, 4 * PPQ as i64);
    let mut t = 0;
    let mut i = 0;
    while t < g.length {
        let tick = if i % 2 == 0 { t } else { t - step + (2.0 * step as f64 * percent as f64 / 100.0).round() as i64 };
        g.points.push(GroovePoint { tick, velocity: 1.0 });
        t += step;
        i += 1;
    }
    g
}

fn shaped<F: Fn(i32) -> (i32, f32)>(name: &str, base: GrooveBase, length: i64, shape: F) -> Groove {
    let step = base_ticks(base);
    let mut g = named(name, base, length);
    let mut t = 0;
    let mut i = 0;
    while t < length {
        let (offset, velocity) = shape(i);
        g.points.push(GroovePoint { tick: ((t + offset as i64) % length + length) % length, velocity });
        t += step;
        i += 1;
    }
    g
}

fn loose(i: i32, ticks: i32, depth: f32) -> (i32, f32) {
    let h = notechance::mix(0x4C594E58 + i as u64 * 7919);
    let offset = ((notechance::unit(h) * 2.0 - 1.0) * ticks as f64).round() as i32;
    let accent = 1.0 - depth * notechance::unit(notechance::mix(h)) as f32;
    (if i % 4 == 0 { offset / 3 } else { offset }, accent)
}

fn make_bank() -> Vec<BankEntry> {
    let mut bank = Vec::new();
    let bar = 4 * PPQ as i64;
    for percent in [54, 58, 62, 66, 70, 75] {
        bank.push(BankEntry { folder: "Swing", groove: swing("8ths", GrooveBase::Eighth, percent) });
    }
    for percent in [54, 58, 62, 66, 70, 75] {
        bank.push(BankEntry { folder: "Swing", groove: swing("16ths", GrooveBase::Sixteenth, percent) });
    }
    for percent in [54, 58, 62, 66, 70, 75] {
        bank.push(BankEntry { folder: "Swing", groove: swing("32nds", GrooveBase::ThirtySecond, percent) });
    }
    for what in ["8ths", "16ths", "32nds"] {
        for &percent in classic_swing_steps() {
            let base = if what.starts_with('8') {
                GrooveBase::Eighth
            } else if what.starts_with('1') {
                GrooveBase::Sixteenth
            } else {
                GrooveBase::ThirtySecond
            };
            let mut g = swing(what, base, percent);
            g.name += " %";
            g.quantize = 1.0;
            bank.push(BankEntry { folder: "Classic swing", groove: g });
        }
    }
    bank.push(BankEntry { folder: "Feel", groove: shaped("Laid back 16ths", GrooveBase::Sixteenth, bar, |i| (if i % 2 == 1 { 26 } else if i % 4 == 2 { 12 } else { 0 }, if i % 4 == 0 { 1.0 } else { 0.82 })) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Pushed 16ths", GrooveBase::Sixteenth, bar, |i| (if i % 2 == 1 { -22 } else if i % 4 == 2 { -10 } else { 0 }, if i % 4 == 0 { 1.0 } else { 0.85 })) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Late backbeat", GrooveBase::Quarter, bar, |i| (if i % 2 == 1 { 34 } else { 0 }, if i % 2 == 1 { 1.0 } else { 0.9 })) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Early backbeat", GrooveBase::Quarter, bar, |i| (if i % 2 == 1 { -28 } else { 0 }, if i % 2 == 1 { 1.0 } else { 0.9 })) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Loose 8ths", GrooveBase::Eighth, 2 * bar, |i| loose(i, 30, 0.25)) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Loose 16ths", GrooveBase::Sixteenth, 2 * bar, |i| loose(i + 100, 22, 0.3)) });
    bank.push(BankEntry { folder: "Feel", groove: shaped("Wobbly 16ths", GrooveBase::Sixteenth, 2 * bar, |i| loose(i + 500, 48, 0.4)) });

    let mut accent = |name: &str, base: GrooveBase, length: i64, shape: &dyn Fn(i32) -> f32, bank: &mut Vec<BankEntry>| {
        let mut g = shaped(name, base, length, |i| (0, shape(i)));
        g.velocity = 1.0;
        bank.push(BankEntry { folder: "Accent", groove: g });
    };
    accent("Accent beats", GrooveBase::Sixteenth, bar, &|i| if i % 4 == 0 { 1.0 } else { 0.6 }, &mut bank);
    accent("Accent off-beats", GrooveBase::Eighth, bar, &|i| if i % 2 == 1 { 1.0 } else { 0.6 }, &mut bank);
    accent("Accent two and four", GrooveBase::Quarter, bar, &|i| if i % 2 == 1 { 1.0 } else { 0.7 }, &mut bank);
    accent("Accent one", GrooveBase::Quarter, bar, &|i| if i == 0 { 1.0 } else { 0.72 }, &mut bank);
    accent("Rolling 16ths", GrooveBase::Sixteenth, bar, &|i| 0.7 + 0.3 * ((i % 4) as f64 * 1.5707963267948966).cos() as f32, &mut bank);
    accent("Rise over one bar", GrooveBase::Sixteenth, bar, &|i| (0.4 + 0.6 * i as f64 / 15.0) as f32, &mut bank);
    accent("Fall over one bar", GrooveBase::Sixteenth, bar, &|i| (1.0 - 0.6 * i as f64 / 15.0) as f32, &mut bank);
    accent("Rise over four bars", GrooveBase::Eighth, 4 * bar, &|i| (0.35 + 0.65 * i as f64 / 31.0) as f32, &mut bank);

    for base in [GrooveBase::Quarter, GrooveBase::Eighth, GrooveBase::EighthTriplet, GrooveBase::Sixteenth, GrooveBase::SixteenthTriplet, GrooveBase::ThirtySecond] {
        let mut g = shaped("", base, bar, |_| (0, 1.0));
        g.name = format!("Straight {}", base_name(base));
        g.quantize = 1.0;
        g.timing = 0.0;
        bank.push(BankEntry { folder: "Utility", groove: g });
    }
    for e in &mut bank {
        tidy(&mut e.groove);
    }
    bank
}

pub fn classic_swing_steps() -> &'static [i32] {
    &[50, 54, 58, 62, 63, 66, 67, 71, 75]
}

pub fn factory_bank() -> &'static [BankEntry] {
    static BANK: OnceLock<Vec<BankEntry>> = OnceLock::new();
    BANK.get_or_init(make_bank)
}

// ---- a groove file of the user's ---------------------------------------------------

fn parse_attr_number(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}

fn groove_base_of(v: i32) -> GrooveBase {
    match v {
        0 => GrooveBase::Quarter,
        1 => GrooveBase::Eighth,
        2 => GrooveBase::EighthTriplet,
        3 => GrooveBase::Sixteenth,
        4 => GrooveBase::SixteenthTriplet,
        _ => GrooveBase::ThirtySecond,
    }
}

pub fn parse_agr(text: &str, out: &mut Groove, error: Option<&mut String>) -> bool {
    let mut doc = xml::Document::default();
    if let Err(e) = doc.parse(text.to_string()) {
        if let Some(error) = error {
            *error = format!("not XML: {e}");
        }
        return false;
    }
    let Some(root) = doc.root() else {
        if let Some(error) = error {
            *error = "not XML".to_string();
        }
        return false;
    };
    let node = if root.name() == "Groove" { Some(root) } else { root.find("Groove") };
    let Some(node) = node else {
        if let Some(error) = error {
            *error = "no groove in the file".to_string();
        }
        return false;
    };
    from_groove_element(&node, out, error)
}

pub fn from_groove_element(node: &xml::Element, out: &mut Groove, error: Option<&mut String>) -> bool {
    let mut fail = |why: &str, error: Option<&mut String>| {
        if let Some(error) = error {
            *error = why.to_string();
        }
        false
    };
    let Some(clip) = node.path("Clip/Value/MidiClip") else {
        return fail("the groove has no template", error);
    };

    let mut g = Groove {
        name: node.value("Name", ""),
        base: groove_base_of((node.number("Grid", 3.0) as i32).clamp(0, GrooveBase::ThirtySecond as i32)),
        quantize: (node.number("QuantizationAmount", 0.0) / 100.0) as f32,
        timing: (node.number("TimingAmount", 100.0) / 100.0) as f32,
        random: (node.number("RandomAmount", 0.0) / 100.0) as f32,
        velocity: (node.number("VelocityAmount", 0.0) / 100.0) as f32,
        ..Default::default()
    };

    let from = clip.number("Loop/LoopStart", 0.0);
    let mut to = clip.number("Loop/LoopEnd", 0.0);
    if to <= from {
        to = from + 4.0;
    }
    g.length = 1i64.max(((to - from) * PPQ as f64).round() as i64);
    for key_track in clip.path("Notes/KeyTracks").map(|e| e.children("KeyTrack")).unwrap_or_default() {
        let Some(notes) = key_track.path("Notes") else { continue };
        for n in notes.children("MidiNoteEvent") {
            if n.has_attr("IsEnabled") && n.attr("IsEnabled") == "false" {
                continue;
            }
            let time = parse_attr_number(&n.attr("Time")) - from;
            let tick = (time * PPQ as f64).round() as i64;
            if tick < 0 || tick >= g.length {
                continue;
            }
            g.points.push(GroovePoint { tick, velocity: (parse_attr_number(&n.attr("Velocity")) / 127.0).clamp(0.0, 1.0) as f32 });
        }
    }
    if g.points.is_empty() {
        return fail("the groove's template has no notes", error);
    }
    tidy(&mut g);
    // several notes in one Base slot (a chord in the template): the loudest speaks for the slot
    let step = base_ticks(g.base);
    let mut kept: Vec<GroovePoint> = Vec::new();
    for p in &g.points {
        let slot = (p.tick + step / 2) / step;
        if let Some(last) = kept.last_mut() {
            if (last.tick + step / 2) / step == slot {
                if p.velocity > last.velocity {
                    *last = *p;
                }
                continue;
            }
        }
        kept.push(*p);
    }
    g.points = kept;
    *out = g;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_grid_moves_nothing() {
        let g = Groove { base: GrooveBase::Sixteenth, length: PPQ as i64, timing: 0.0, ..Default::default() };
        assert_eq!(apply(&g, 1.0, 0, 0.8, 0), Played { start: 0, velocity: 0.8 });
        assert_eq!(apply(&g, 1.0, 120, 0.8, 0), Played { start: 120, velocity: 0.8 });
        assert_eq!(max_shift(&g, 1.0), 1);
    }

    #[test]
    fn swing_delays_the_second_note() {
        let g = factory_bank().iter().find(|e| e.groove.name == "Swing 8ths 66").unwrap().groove.clone();
        let step = base_ticks(GrooveBase::Eighth);
        let played = apply(&g, 1.0, step, 1.0, 0);
        assert!(played.start > step);
        // the first note of the pair stays on the grid
        assert_eq!(apply(&g, 1.0, 0, 1.0, 0).start, 0);
        // amount 0 moves nothing
        assert_eq!(apply(&g, 0.0, step, 1.0, 0).start, step);
    }

    #[test]
    fn accents_change_velocity() {
        let g = factory_bank().iter().find(|e| e.groove.name == "Accent one").unwrap().groove.clone();
        let first = apply(&g, 1.0, 0, 0.8, 0);
        let second = apply(&g, 1.0, PPQ as i64, 0.8, 0);
        assert!(first.velocity > second.velocity);
        // a negative amount mirrors them
        let g = Groove { velocity: -1.0, ..g };
        assert!(apply(&g, 1.0, 0, 0.8, 0).velocity < apply(&g, 1.0, PPQ as i64, 0.8, 0).velocity);
    }

    #[test]
    fn pool_add_and_remove_follows_clips() {
        let mut song = Song::default();
        let id = add(&mut song.grooves, Groove { length: PPQ as i64, ..Default::default() });
        assert_eq!(id, 1);
        assert!(find(&song.grooves, id).is_some());
        song.playlist.push(Clip { kind: ClipKind::Pattern, groove: id, length: 10, ..Default::default() });
        assert_eq!(users(&song, id), 1);
        assert!(remove(&mut song, id));
        assert_eq!(song.playlist[0].groove, 0);
        assert!(!remove(&mut song, id));
    }

    #[test]
    fn a_groove_is_extracted_from_notes() {
        let mut p = Pattern::default();
        p.notes.push(super::super::note::Note { start: 0, velocity: 0.9, ..Default::default() });
        p.notes.push(super::super::note::Note { start: 10, velocity: 0.3, ..Default::default() });
        p.notes.push(super::super::note::Note { start: PPQ as i64 / 4, velocity: 0.5, ..Default::default() });
        let g = extract(&p, 4 * PPQ as i64, GrooveBase::Sixteenth, "x");
        assert_eq!(g.name, "x");
        assert_eq!(g.length, 4 * PPQ as i64);
        assert_eq!(g.points[0], GroovePoint { tick: 0, velocity: 0.9 });
        assert_eq!(g.points[1], GroovePoint { tick: PPQ as i64 / 4, velocity: 0.5 });
    }

    #[test]
    fn the_factory_bank_is_tidy() {
        let bank = factory_bank();
        assert!(bank.len() > 40);
        assert!(bank.iter().any(|e| e.folder == "Classic swing"));
        for e in bank {
            assert!(e.groove.length >= base_ticks(e.groove.base));
            assert!(e.groove.points.windows(2).all(|w| w[0].tick <= w[1].tick));
            assert!(e.groove.points.iter().all(|p| p.tick >= 0 && p.tick < e.groove.length));
        }
        assert_eq!(classic_swing_steps(), &[50, 54, 58, 62, 63, 66, 67, 71, 75]);
    }

    #[test]
    fn random_bits_are_stateless() {
        assert_eq!(random_bits(1, 2, 3), random_bits(1, 2, 3));
        assert_ne!(random_bits(1, 2, 3), random_bits(1, 2, 4));
    }

    #[test]
    fn a_groove_file_is_read() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5">
  <Groove>
    <Name Value="My &amp; groove" />
    <Clip><Value><MidiClip Id="0" Time="0">
      <Loop><LoopStart Value="0" /><LoopEnd Value="2" /></Loop>
      <Notes><KeyTracks>
        <KeyTrack Id="0"><Notes>
          <MidiNoteEvent Time="0" Duration="0.25" Velocity="127" IsEnabled="true" />
          <MidiNoteEvent Time="0.3125" Duration="0.25" Velocity="64" IsEnabled="true" />
          <MidiNoteEvent Time="1" Duration="0.25" Velocity="100" IsEnabled="true" />
          <MidiNoteEvent Time="1.5" Duration="0.25" Velocity="90" IsEnabled="false" />
          <MidiNoteEvent Time="2.5" Duration="0.25" Velocity="90" IsEnabled="true" />
        </Notes></KeyTrack>
        <KeyTrack Id="1"><Notes>
          <MidiNoteEvent Time="1.01" Duration="0.25" Velocity="20" IsEnabled="true" />
        </Notes></KeyTrack>
      </KeyTracks></Notes>
    </MidiClip></Value></Clip>
    <Grid Value="3" />
    <QuantizationAmount Value="25" />
    <TimingAmount Value="80" />
    <RandomAmount Value="10" />
    <VelocityAmount Value="-50" />
  </Groove>
</Ableton>"#;
        let mut read = Groove::default();
        let mut error = String::new();
        assert!(parse_agr(text, &mut read, Some(&mut error)));
        assert_eq!(read.name, "My & groove");
        assert_eq!(read.base, GrooveBase::Sixteenth);
        assert_eq!(read.length, 2 * PPQ);
        assert!((read.quantize - 0.25).abs() < 1e-6);
        assert!((read.timing - 0.8).abs() < 1e-6);
        assert!((read.random - 0.1).abs() < 1e-6);
        assert!((read.velocity + 0.5).abs() < 1e-6);
        assert_eq!(read.points.len(), 3); // the disabled, past-the-loop and quieter shared-slot notes are out
        assert_eq!(read.points[0].tick, 0);
        assert_eq!(read.points[0].velocity, 1.0);
        assert_eq!(read.points[1].tick, 300);
        assert!((read.points[1].velocity - 64.0 / 127.0).abs() < 1e-6);
        assert_eq!(read.points[2].tick, 960);
        assert!((read.points[2].velocity - 100.0 / 127.0).abs() < 1e-6);

        let mut none = Groove::default();
        assert!(!parse_agr("not xml at all <", &mut none, Some(&mut error)));
        assert!(!parse_agr("<Ableton><LiveSet/></Ableton>", &mut none, Some(&mut error)));
        assert!(!parse_agr("<Ableton><Groove><Name Value=\"x\"/></Groove></Ableton>", &mut none, Some(&mut error)));
        assert!(!error.is_empty());
    }

    #[test]
    fn commit_writes_the_groove_into_the_pattern() {
        let mut song = Song::default();
        song.patterns.push(Pattern { notes: crate::cowvector::CowVector::from_vec(vec![super::super::note::Note { start: base_ticks(GrooveBase::Eighth), ..Default::default() }]), ..Default::default() });
        let id = add(&mut song.grooves, factory_bank().iter().find(|e| e.groove.name == "Swing 8ths 66").unwrap().groove.clone());
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, length: 10, groove: id, ..Default::default() });
        assert!(commit_playlist_clip(&mut song, 0));
        assert!(song.patterns[0].notes[0].start > base_ticks(GrooveBase::Eighth));
        assert_eq!(song.playlist[0].groove, 0);
        assert!(!commit_playlist_clip(&mut song, 0));
    }
}
