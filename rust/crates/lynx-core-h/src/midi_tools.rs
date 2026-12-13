//! Ableton Live 12's MIDI Transformations. Port of `core/MidiTools.{h,cpp}`.
//!
//! Each tool takes the selected notes and returns what replaces them, so a panel can
//! preview from the untouched originals every time a control moves. `grid` is the
//! editor's grid in ticks; random parts draw from `seed`, so a preview and its Apply
//! give the same notes.

use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;

use crate::note_tools;

pub type Notes = Vec<Note>;

pub const PPQ: i64 = lynx_core::song::meter::PPQ;
pub const TICKS_PER_STEP: i64 = lynx_core::song::meter::TICKS_PER_STEP;

// splitmix32: small, seeded, the same on every platform
struct Rng {
    state: u32,
}

impl Rng {
    fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15) }
    }
    fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9E37_79B9);
        let mut z = self.state;
        z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
        z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
        z ^ (z >> 16)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 8) as f64 / 16_777_216.0 // 0..1
    }
    fn below(&mut self, n: i32) -> i32 {
        if n <= 1 { 0 } else { (self.next() % n as u32) as i32 }
    }
}

fn sort_by_time(notes: &mut [Note]) {
    notes.sort_by(|a, b| (a.start, a.key).cmp(&(b.start, b.key)));
}

fn scaled_velocity(velocity: f32, factor: f32) -> f32 {
    (velocity * factor).clamp(1.0 / 127.0, 1.0)
}

fn grid_share(share: f64, grid: i64) -> i64 {
    (share * grid.max(1) as f64).round() as i64
}

// The notes grouped by start time (and channel), each group low key first, groups in time order: Live's "chords".
pub fn chords(notes: Notes) -> Vec<Notes> {
    let mut groups: std::collections::BTreeMap<(i64, i32), Notes> = std::collections::BTreeMap::new();
    for n in notes {
        groups.entry((n.start, n.channel)).or_default().push(n);
    }
    groups
        .into_values()
        .map(|mut group| {
            group.sort_by(|a, b| a.key.cmp(&b.key));
            group
        })
        .collect()
}

// --- Span -------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct SpanOptions {
    pub mode: i32, // MODE_TENUTO by default
    pub offset: f32,
    pub variation: f32,
    pub seed: u32,
}

impl SpanOptions {
    pub const MODE_LEGATO: i32 = 0;
    pub const MODE_TENUTO: i32 = 1;
    pub const MODE_STACCATO: i32 = 2;
}

impl Default for SpanOptions {
    fn default() -> Self {
        Self { mode: Self::MODE_TENUTO, offset: 0.0, variation: 0.0, seed: 1 }
    }
}

// Legato: every note ends where the next later note starts (the last ones keep their length).
// Staccato: every note gets half the smallest distance between two start times. Tenuto: lengths stay.
pub fn span(mut notes: Notes, o: &SpanOptions, grid: i64) -> Notes {
    sort_by_time(&mut notes);
    let mut starts: Vec<i64> = Vec::new();
    for n in &notes {
        if starts.last() != Some(&n.start) {
            starts.push(n.start);
        }
    }
    let mut smallest = 0i64;
    for i in 1..starts.len() {
        let d = starts[i] - starts[i - 1];
        smallest = if smallest == 0 { d } else { smallest.min(d) };
    }

    let mut rng = Rng::new(o.seed);
    for n in &mut notes {
        if o.mode == SpanOptions::MODE_LEGATO {
            let i = starts.partition_point(|&s| s <= n.start);
            if i < starts.len() {
                n.length = starts[i] - n.start;
            }
        } else if o.mode == SpanOptions::MODE_STACCATO && smallest > 0 {
            n.length = smallest / 2;
        }
        n.length += grid_share((o.offset as f64).clamp(-1.0, 1.0), grid);
        if o.variation != 0.0 {
            n.length += grid_share(
                (o.variation as f64).clamp(-1.0, 1.0).abs() * 0.5 * (2.0 * rng.unit() - 1.0),
                grid,
            );
        }
        n.length = n.length.max(1);
    }
    notes
}

// --- Strum ------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct StrumOptions {
    pub low: f32,
    pub high: f32,
    pub tension: f32,
}

pub fn strum_curve(position: f64, tension: f64) -> f64 {
    let u = position.clamp(0.0, 1.0);
    let t = tension.clamp(-1.0, 1.0);
    if t == 0.0 || u <= 0.0 || u >= 1.0 {
        return u;
    }
    if t < 0.0 {
        return 1.0 - strum_curve(1.0 - u, -t);
    }
    // control points: (1/4, 1/4) and (3/4, 3/4) pulled towards (0, 1) by t
    let k = 1.0 - t;
    let (x1, y1, x2, y2) = (0.25 * k, 1.0 - 0.75 * k, 0.75 * k, 1.0 - 0.25 * k);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..60 {
        let s = 0.5 * (lo + hi);
        let x = 3.0 * s * (1.0 - s) * (1.0 - s) * x1 + 3.0 * s * s * (1.0 - s) * x2 + s * s * s;
        if x < u { lo = s } else { hi = s }
    }
    let s = 0.5 * (lo + hi);
    3.0 * s * (1.0 - s) * (1.0 - s) * y1 + 3.0 * s * s * (1.0 - s) * y2 + s * s * s
}

pub fn strum(notes: Notes, o: &StrumOptions, grid: i64) -> Notes {
    let low = (o.low as f64).clamp(-1.0, 1.0);
    let high = (o.high as f64).clamp(-1.0, 1.0);
    let mut out = Notes::new();
    for chord in chords(notes) {
        let count = chord.len() as i32;
        for i in 0..count {
            let mut n = chord[i as usize].clone();
            if count > 1 {
                // position 0 = the chord's highest note … 1 = its lowest; each side's curve starts at the note that stays
                let position = (count - 1 - i) as f64 / (count - 1) as f64;
                let share = low * strum_curve(position, o.tension as f64) + high * strum_curve(1.0 - position, o.tension as f64);
                n.start = (n.start + grid_share(share, grid)).max(0);
            }
            out.push(n);
        }
    }
    sort_by_time(&mut out);
    out
}

// --- Ornament ---------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct OrnamentOptions {
    pub flam: bool,
    pub flam_position: f32,
    pub flam_velocity: f32,
    pub grace: bool,
    pub grace_pitch: i32,
    pub grace_position: f32,
    pub grace_velocity: f32,
    pub grace_chance: f32,
    pub grace_amount: i32,
    pub scale_root: i32,
    pub scale: i32,
}

impl OrnamentOptions {
    pub const LOW: i32 = -1;
    pub const SAME: i32 = 0;
    pub const HIGH: i32 = 1;
}

impl Default for OrnamentOptions {
    fn default() -> Self {
        Self {
            flam: true,
            flam_position: -0.2,
            flam_velocity: 0.5,
            grace: false,
            grace_pitch: Self::SAME,
            grace_position: -0.2,
            grace_velocity: 0.5,
            grace_chance: 1.0,
            grace_amount: 3,
            scale_root: 0,
            scale: 0,
        }
    }
}

pub fn ornament(notes: Notes, o: &OrnamentOptions, grid: i64) -> Notes {
    let mut out = Notes::new();
    for n in notes {
        let original = n.clone();
        let mut taken = 0i64; // what positive ornaments take from the note's start

        let add = |position: f32, velocity: f32, count: i32, pitch: i32, chance: f32, out: &mut Notes, taken: &mut i64| {
            let total = grid_share((position.clamp(-1.0, 1.0)) as f64, grid).abs();
            let count = count.clamp(1, 64);
            if total < count as i64 {
                return;
            }
            let before = position < 0.0;
            if before && original.start - total < 0 {
                return; // Live keeps these at negative times
            }
            if !before && total >= original.length {
                return;
            }
            let from = if before { original.start - total } else { original.start };
            for k in 0..count {
                let mut g = original.clone();
                g.start = from + total * k as i64 / count as i64;
                g.length = (from + total * (k as i64 + 1) / count as i64 - g.start).max(1);
                if pitch != OrnamentOptions::SAME && k % 2 == 0 {
                    // [LIVE] High, 3 notes: above, same, above
                    g.key = if o.scale > 0 {
                        note_tools::step_on_scale(original.key, pitch, o.scale_root, o.scale)
                    } else {
                        (original.key + pitch).clamp(0, 127)
                    };
                }
                g.velocity = scaled_velocity(original.velocity, velocity);
                g.release = (original.release * velocity).clamp(0.0, 1.0); // [LIVE] OffVelocity 64 → 32 at 50 %
                g.chance = (original.chance * chance).clamp(0.0, 1.0);
                g.slide = false;
                g.porta = false;
                out.push(g);
            }
            if !before {
                *taken = (*taken).max(total);
            }
        };

        if o.flam {
            add(o.flam_position, o.flam_velocity, 1, OrnamentOptions::SAME, 1.0, &mut out, &mut taken);
        }
        if o.grace {
            add(o.grace_position, o.grace_velocity, o.grace_amount, o.grace_pitch, o.grace_chance, &mut out, &mut taken);
        }

        let mut n = n;
        n.start += taken;
        n.length -= taken;
        out.push(n);
    }
    sort_by_time(&mut out);
    out
}

// --- Recombine --------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct RecombineOptions {
    pub dimension: i32,
    pub shuffle: bool,
    pub mirror: bool,
    pub rotate: i32,
    pub rotate_on_grid: bool,
    pub seed: u32,
}

impl RecombineOptions {
    pub const POSITION: i32 = 0;
    pub const PITCH: i32 = 1;
    pub const DURATION: i32 = 2;
    pub const VELOCITY: i32 = 3;
}

impl Default for RecombineOptions {
    fn default() -> Self {
        Self { dimension: Self::POSITION, shuffle: false, mirror: false, rotate: 0, rotate_on_grid: false, seed: 1 }
    }
}

pub fn recombine(mut notes: Notes, o: &RecombineOptions, grid: i64) -> Notes {
    sort_by_time(&mut notes);
    if notes.is_empty() {
        return notes;
    }

    if o.dimension == RecombineOptions::POSITION && o.rotate_on_grid && !o.shuffle && !o.mirror {
        let grid = grid.max(1);
        let mut from = notes[0].start;
        let mut to = notes[0].start;
        for n in &notes {
            to = to.max(n.start + n.length);
        }
        from -= from % grid;
        to += (grid - to % grid) % grid;
        let length = grid.max(to - from);
        for n in &mut notes {
            n.start = from + (((n.start - from + o.rotate as i64 * grid) % length) + length) % length;
        }
        sort_by_time(&mut notes);
        return notes;
    }

    // the units whose values change places: chords for Position, single notes otherwise
    let mut units: Vec<Vec<usize>> = Vec::new();
    for i in 0..notes.len() {
        if o.dimension == RecombineOptions::POSITION
            && !units.is_empty()
            && notes[units.last().unwrap()[0]].start == notes[i].start
        {
            units.last_mut().unwrap().push(i);
        } else {
            units.push(vec![i]);
        }
    }
    let count = units.len() as i32;
    let mut order: Vec<i32> = (0..count).collect();
    if o.shuffle {
        let mut rng = Rng::new(o.seed);
        for i in (1..count).rev() {
            order.swap(i as usize, rng.below(i + 1) as usize);
        }
    }
    if o.mirror {
        order.reverse();
    }
    if o.rotate != 0 && count > 0 {
        let k = ((o.rotate % count) + count) % count;
        order.rotate_left(k as usize);
    }

    let source = notes.clone();
    for i in 0..count as usize {
        let from = source[units[order[i] as usize][0]].clone();
        for &index in &units[i] {
            let n = &mut notes[index];
            match o.dimension {
                RecombineOptions::PITCH => n.key = from.key,
                RecombineOptions::DURATION => n.length = from.length,
                RecombineOptions::VELOCITY => n.velocity = from.velocity,
                _ => n.start = from.start,
            }
        }
    }
    sort_by_time(&mut notes);
    notes
}

// --- Arpeggiate -------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ArpeggiateOptions {
    pub style: i32,
    pub distance: i32,
    pub steps: i32,
    pub rate: i64,
    pub gate: f32,
    pub seed: u32,
}

impl ArpeggiateOptions {
    pub const UP: i32 = 0;
    pub const DOWN: i32 = 1;
    pub const UP_DOWN: i32 = 2;
    pub const DOWN_UP: i32 = 3;
    pub const UP_AND_DOWN: i32 = 4;
    pub const DOWN_AND_UP: i32 = 5;
    pub const CONVERGE: i32 = 6;
    pub const DIVERGE: i32 = 7;
    pub const CON_AND_DIVERGE: i32 = 8;
    pub const PINKY_UP: i32 = 9;
    pub const PINKY_UP_DOWN: i32 = 10;
    pub const THUMB_UP: i32 = 11;
    pub const THUMB_UP_DOWN: i32 = 12;
    pub const PLAY_ORDER: i32 = 13;
    pub const CHORD_TRIGGER: i32 = 14;
    pub const RANDOM: i32 = 15;
    pub const RANDOM_OTHER: i32 = 16;
    pub const RANDOM_ONCE: i32 = 17;
    pub const STYLE_COUNT: i32 = 18;
}

impl Default for ArpeggiateOptions {
    fn default() -> Self {
        Self { style: Self::UP, distance: 12, steps: 2, rate: PPQ / 8, gate: 1.0, seed: 1 }
    }
}

pub fn arpeggiate_style_name(style: i32) -> &'static str {
    const NAMES: [&str; 18] = [
        "Up", "Down", "UpDown", "DownUp", "Up & Down", "Down & Up", "Converge", "Diverge", "Con & Diverge", "Pinky Up",
        "Pinky UpDown", "Thumb Up", "Thumb UpDown", "Play Order", "Chord Trigger", "Random", "Random Other", "Random Once",
    ];
    NAMES.get(style.max(0) as usize).copied().unwrap_or("")
}

// One pass of the style over the held notes (`held` low key first), as indices into it.
fn style_pass(style: i32, count: i32, play_order: &[i32]) -> Vec<i32> {
    use ArpeggiateOptions as A;
    let up: Vec<i32> = (0..count).collect();
    let mut down = up.clone();
    down.reverse();
    let inner = |v: &[i32]| if v.len() > 2 { v[1..v.len() - 1].to_vec() } else { Vec::new() };
    let join = |mut a: Vec<i32>, b: &[i32]| {
        a.extend_from_slice(b);
        a
    };
    let mut converge = Vec::new();
    let mut lo = 0;
    let mut hi = count - 1;
    while lo <= hi {
        converge.push(lo);
        if hi != lo {
            converge.push(hi);
        }
        lo += 1;
        hi -= 1;
    }
    // [LIVE round 190aa] Diverge: the middle first, then outwards, the lower note of each pair first (60 64 67 → 64 60 67)
    let mut diverge = Vec::new();
    let mut lo = (count - 1) / 2;
    let mut hi = count / 2;
    while lo >= 0 {
        diverge.push(lo);
        if hi != lo {
            diverge.push(hi);
        }
        lo -= 1;
        hi += 1;
    }
    let mut converge_back = converge.clone(); // Con & Diverge's way back [LIVE: 60 67 64 67]
    converge_back.reverse();
    let alternate = |pinky: bool| {
        // every note but the pinky / thumb, each followed by it
        let mut v = Vec::new();
        let start = if pinky { 0 } else { 1 };
        let end = if pinky { count - 1 } else { count };
        let mut i = start;
        while i < end {
            if !pinky {
                v.push(0);
            }
            v.push(i);
            if pinky {
                v.push(count - 1);
            }
            i += 1;
        }
        if v.is_empty() {
            v.push(0);
        }
        v
    };
    let there_and_back = |mut v: Vec<i32>| {
        // pairs out, then the pairs back without the two ends
        let pairs = v.len() as i32 / 2;
        for p in (1..=pairs - 2).rev() {
            v.push(v[(2 * p) as usize]);
            v.push(v[(2 * p + 1) as usize]);
        }
        v
    };

    match style {
        A::DOWN => down,
        A::UP_DOWN => join(up, &inner(&down)),
        A::DOWN_UP => join(down, &inner(&up)),
        A::UP_AND_DOWN => join(up, &down),
        A::DOWN_AND_UP => join(down, &up),
        A::CONVERGE => converge,
        A::DIVERGE => diverge,
        A::CON_AND_DIVERGE => join(converge, &inner(&converge_back)),
        A::PINKY_UP => alternate(true),
        A::PINKY_UP_DOWN => there_and_back(alternate(true)),
        A::THUMB_UP => alternate(false),
        A::THUMB_UP_DOWN => there_and_back(alternate(false)),
        A::PLAY_ORDER => play_order.to_vec(),
        _ => up,
    }
}

pub fn arpeggiate(mut notes: Notes, o: &ArpeggiateOptions) -> Notes {
    sort_by_time(&mut notes);
    let rate = o.rate.max(1);
    let length = ((rate as f64 * (o.gate as f64).clamp(0.01, 2.0)).round() as i64).max(1);
    let passes = o.steps.clamp(0, 8) + 1;
    let mut rng = Rng::new(o.seed);
    let mut out = Notes::new();
    let mut random_order: Vec<i32> = Vec::new();
    let mut before: Vec<i32> = Vec::new();
    let mut next = 0usize; // first note not yet started
    let mut time = 0i64;
    let mut step = 0i32;

    loop {
        let mut held: Vec<i32> = Vec::new(); // indices into notes, low key first
        for i in 0..notes.len() {
            if notes[i].start > time {
                break;
            }
            if time < notes[i].start + notes[i].length {
                held.push(i as i32);
            }
        }
        while next < notes.len() && notes[next].start <= time {
            next += 1;
        }

        if held.is_empty() {
            if next >= notes.len() {
                break;
            }
            time = notes[next].start; // nothing sounding: the clock restarts at the next note
            continue;
        }
        // [LIVE round 190aa] the pattern starts again whenever the held notes change (a key added or released)
        if held != before {
            step = 0;
            random_order.clear();
        }
        before = held.clone();

        let order = held.clone(); // by start, then key: the order "played"
        held.sort_by(|&a, &b| notes[a as usize].key.cmp(&notes[b as usize].key));
        let count = held.len() as i32;
        let mut play_order: Vec<i32> = Vec::new();
        for index in order {
            play_order.push(held.iter().position(|&x| x == index).unwrap() as i32);
        }

        let emit = |held_index: i32, pass: i32, out: &mut Notes| {
            let mut n = notes[held[held_index as usize] as usize].clone();
            n.key += pass * o.distance;
            if !(0..=127).contains(&n.key) {
                return;
            }
            n.start = time;
            n.length = length;
            n.slide = false;
            n.porta = false;
            out.push(n);
        };

        if o.style == ArpeggiateOptions::CHORD_TRIGGER {
            for i in 0..count {
                emit(i, step % passes, &mut out);
            }
        } else if o.style == ArpeggiateOptions::RANDOM {
            // [LIVE round 190aa] any note of any pass
            let pick = rng.below(count * passes);
            emit(pick % count, pick / count, &mut out);
        } else if o.style == ArpeggiateOptions::RANDOM_OTHER || o.style == ArpeggiateOptions::RANDOM_ONCE {
            let position = step % count;
            if random_order.len() as i32 != count
                || (position == 0 && step > 0 && o.style == ArpeggiateOptions::RANDOM_OTHER)
            {
                random_order = (0..count).collect();
                for i in (1..count).rev() {
                    random_order.swap(i as usize, rng.below(i + 1) as usize);
                }
            }
            emit(random_order[position as usize], (step / count) % passes, &mut out);
        } else {
            let pass = style_pass(o.style, count, &play_order);
            let size = pass.len() as i32;
            emit(pass[(step % size) as usize], (step / size) % passes, &mut out);
        }

        step += 1;
        time += rate;
    }
    sort_by_time(&mut out);
    out
}

// --- Connect ----------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ConnectOptions {
    pub spread: i32,
    pub density: f32,
    pub rate: i64,
    pub tie: f32,
    pub seed: u32,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self { spread: 0, density: 1.0, rate: 0, tie: 0.0, seed: 1 }
    }
}

pub fn connect(notes: Notes, o: &ConnectOptions, grid: i64) -> Notes {
    let rate = if o.rate > 0 { o.rate } else { grid }.max(1);
    let mut rng = Rng::new(o.seed);
    let mut out = Notes::new();
    let groups = chords(notes);
    let mut sounding = 0i64; // where the notes so far end
    for c in 0..groups.len() {
        for n in &groups[c] {
            out.push(n.clone());
            sounding = sounding.max(n.start + n.length);
        }
        if c + 1 >= groups.len() {
            break;
        }
        let from = &groups[c];
        let to = &groups[c + 1];
        let end = to[0].start;
        if sounding >= end {
            continue;
        }

        let slots = ((end - sounding + rate - 1) / rate) as i32;
        let at = |a: &Note, b: &Note, k: i32, key: i32| {
            // step k's note on the line a → b
            let share = (k + 1) as f64 / (slots + 1) as f64;
            let mut n = a.clone();
            n.start = sounding + k as i64 * rate;
            n.length = rate.min(end - n.start);
            n.key = key;
            n.velocity = (a.velocity + (b.velocity - a.velocity) * share as f32).clamp(1.0 / 127.0, 1.0);
            n.slide = false;
            n.porta = false;
            n
        };
        let pitch = |a: &Note, b: &Note, k: i32| {
            let share = (k + 1) as f64 / (slots + 1) as f64;
            (a.key as f64 + (b.key - a.key) as f64 * share + 0.5).floor() as i32 // [LIVE] 70.5 → 71
        };
        for k in 0..slots {
            if o.density < 1.0 && rng.unit() >= (o.density.max(0.0)) as f64 {
                continue;
            }
            let offset = if o.spread > 0 { rng.below(2 * o.spread + 1) - o.spread } else { 0 };
            let tied = o.tie > 0.0 && rng.unit() < o.tie as f64;
            let last = if tied { slots - 1 } else { k };
            let mut keys: Vec<i32> = Vec::new();
            for v in 0..from.len() {
                let target = &to[v.min(to.len() - 1)];
                let key = (pitch(&from[v], target, last) + offset).clamp(0, 127);
                if keys.contains(&key) {
                    continue; // [LIVE] one note per pitch and time
                }
                keys.push(key);
                let mut n = at(&from[v], target, k, key);
                if tied {
                    // [LIVE round 190aa] until the next chord, the pitch of the last step it covers
                    n.length = end - n.start;
                }
                out.push(n);
            }
            if tied {
                break;
            }
        }
    }
    sort_by_time(&mut out);
    out
}

// --- Chop -------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ChopOptions {
    pub parts: i32,
    pub gaps: i32,
    pub custom: bool,
    pub pattern: u16,
    pub emphasis: u16,
    pub stretch: i32,
    pub variation: f32,
    pub seed: u32,
}

impl Default for ChopOptions {
    fn default() -> Self {
        Self { parts: 4, gaps: 0, custom: false, pattern: 0xFFFF, emphasis: 0, stretch: 2, variation: 0.0, seed: 1 }
    }
}

// The pattern Gaps makes, as `pattern` bits (for the panel's row).
pub fn chop_pattern(parts: i32, gaps: i32) -> u16 {
    let mut bits = 0u16;
    for i in 0..parts.min(16) {
        let gap = if gaps > 0 {
            i % (gaps + 1) == gaps
        } else {
            gaps < 0 && i % (1 - gaps) != 0
        };
        if !gap {
            bits |= 1u16 << i;
        }
    }
    bits
}

// Does part `part` play? (the pattern from Gaps, or the hand-made one)
pub fn chop_plays(o: &ChopOptions, part: i32) -> bool {
    let parts = o.parts.clamp(2, 64);
    let bits = if o.custom { o.pattern } else { chop_pattern(parts, o.gaps) };
    (bits >> part.rem_euclid(parts.min(16))) & 1 != 0 // [MAN] 16 toggles at most, repeated
}

pub fn chop(notes: Notes, o: &ChopOptions) -> Notes {
    let parts = o.parts.clamp(2, 64);
    let cells = parts.min(16);
    // each part's share: 1, `stretch` when emphasised [LIVE], times the variation's random factor [LIVE at 50 %]
    let mut weight = vec![0.0f64; parts as usize];
    let mut edge = vec![0.0f64; parts as usize + 1];
    let mut rng = Rng::new(o.seed);
    let variation = (o.variation as f64).clamp(0.0, 1.0);
    for i in 0..parts {
        let mut w = if (o.emphasis >> (i % cells)) & 1 != 0 { o.stretch.clamp(2, 8) as f64 } else { 1.0 };
        if variation > 0.0 {
            w *= 1.0 + variation * (2.0 * rng.unit() - 1.0);
        }
        weight[i as usize] = w.max(1.0e-3);
        edge[i as usize + 1] = edge[i as usize] + weight[i as usize];
    }
    let mut out = Notes::new();
    for source in notes {
        if source.length < parts as i64 {
            out.push(source);
            continue;
        }
        let at = |i: i32| source.start + (source.length as f64 * edge[i as usize] / edge[parts as usize]).round() as i64;
        for i in 0..parts {
            if !chop_plays(o, i) {
                continue;
            }
            let mut n = source.clone();
            n.start = at(i);
            n.length = (at(i + 1) - n.start).max(1);
            if i > 0 {
                n.slide = false;
                n.porta = false;
            }
            out.push(n);
        }
    }
    sort_by_time(&mut out);
    out
}

// --- Time Warp --------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Breakpoint {
    pub on: bool,
    pub time: f64,  // 0..1 of the range
    pub speed: f64, // x0.25 .. x4: > 1 the notes come closer together there
}

#[derive(Clone, Debug)]
pub struct TimeWarpOptions {
    pub points: [Breakpoint; 3],
    pub quantize: bool,
    pub fit: bool,
    pub include_end: bool,
    pub range_start: i64,
    pub range_end: i64,
}

impl Default for TimeWarpOptions {
    fn default() -> Self {
        Self {
            points: [
                Breakpoint { on: true, time: 0.0, speed: 1.0 },
                Breakpoint { on: false, time: 0.5, speed: 1.0 },
                Breakpoint { on: true, time: 1.0, speed: 1.0 },
            ],
            quantize: false,
            fit: true,
            include_end: true,
            range_start: 0,
            range_end: 0,
        }
    }
}

// integral of a piecewise linear rate between knots (x, rate), flat beyond the ends, from a to b (a <= b)
fn integrate_rate(knots: &[(f64, f64)], a: f64, b: f64) -> f64 {
    if b <= a {
        return 0.0;
    }
    let rate_at = |x: f64| {
        if x <= knots[0].0 {
            return knots[0].1;
        }
        for i in 1..knots.len() {
            if x <= knots[i].0 {
                let (x0, r0) = knots[i - 1];
                let (x1, r1) = knots[i];
                return if x1 > x0 { r0 + (r1 - r0) * (x - x0) / (x1 - x0) } else { r1 };
            }
        }
        knots[knots.len() - 1].1
    };
    let mut cuts = vec![a];
    for k in knots {
        if k.0 > a && k.0 < b {
            cuts.push(k.0);
        }
    }
    cuts.push(b);
    let mut sum = 0.0;
    for i in 1..cuts.len() {
        // linear on each piece: the trapezoid is exact
        sum += 0.5 * (rate_at(cuts[i - 1]) + rate_at(cuts[i])) * (cuts[i] - cuts[i - 1]);
    }
    sum
}

// The span the breakpoints refer to for these notes (the range given, else the whole bars they touch).
pub fn time_warp_range(notes: &Notes, o: &TimeWarpOptions) -> (i64, i64) {
    if o.range_end > o.range_start {
        return (o.range_start, o.range_end);
    }
    let bar = PPQ * 4;
    if notes.is_empty() {
        return (0, bar);
    }
    let mut first = notes[0].start;
    let mut last = first;
    for n in notes {
        first = first.min(n.start);
        last = last.max(n.start + n.length);
    }
    let from = first / bar * bar;
    (from, (from + bar).max((last + bar - 1) / bar * bar))
}

pub fn time_warp(mut notes: Notes, o: &TimeWarpOptions, grid: i64) -> Notes {
    if notes.is_empty() {
        return notes;
    }
    sort_by_time(&mut notes);
    let first = notes[0].start;
    let mut last = first;
    for n in &notes {
        last = last.max(n.start + n.length);
    }
    let (from, to) = time_warp_range(&notes, o);
    let mut knots: Vec<(f64, f64)> = Vec::new();
    for p in &o.points {
        if p.on {
            knots.push((from as f64 + p.time.clamp(0.0, 1.0) * (to - from) as f64, 1.0 / p.speed.clamp(0.01, 100.0)));
        }
    }
    if knots.is_empty() {
        return notes;
    }
    knots.sort_by(|a, b| a.partial_cmp(b).unwrap());

    let whole = integrate_rate(&knots, first as f64, last as f64);
    let scale = if o.fit && whole > 0.0 { (last - first) as f64 / whole } else { 1.0 };
    let warp = |t: i64| first + (scale * integrate_rate(&knots, first as f64, t as f64)).round() as i64;
    for n in &mut notes {
        let start = warp(n.start);
        if o.include_end {
            n.length = (warp(n.start + n.length) - start).max(1);
        }
        n.start = start;
        if o.quantize && grid > 0 {
            n.start = ((n.start + grid / 2) / grid * grid).max(0);
        }
    }
    sort_by_time(&mut notes);
    notes
}

// --- Velocity Shaper --------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub curve: f32,
}

#[derive(Clone, Debug)]
pub struct VelocityShaperOptions {
    pub points: Vec<Point>,
    pub minimum: i32,
    pub maximum: i32,
    pub loops: i32,
    pub rotate: i32,
    pub division: i32,
}

impl VelocityShaperOptions {
    pub const SIXTEENTH: i32 = 0;
    pub const EIGHTH: i32 = 1;
    pub const GRID: i32 = 2;
}

impl Default for VelocityShaperOptions {
    fn default() -> Self {
        Self {
            // [LIVE, fitted on 96 measured notes] the default
            points: vec![
                Point { x: 0.0, y: 0.0, curve: 0.0 },
                Point { x: 0.0, y: 1.0, curve: 2.825 },
                Point { x: 0.503, y: 0.0, curve: 0.0 },
                Point { x: 1.0, y: 0.0, curve: 0.0 },
            ],
            minimum: 1,
            maximum: 127,
            loops: 1,
            rotate: 0,
            division: Self::SIXTEENTH,
        }
    }
}

// The envelope's value 0..1 at `x` (0..1 of a cycle).
pub fn velocity_shape(o: &VelocityShaperOptions, x: f64) -> f64 {
    let p = &o.points;
    if p.is_empty() {
        return 1.0;
    }
    let x = x.clamp(0.0, 1.0);
    let mut i = 0usize;
    while i + 1 < p.len() && p[i + 1].x <= x {
        // the last point at or before x (of points at one x, the later)
        i += 1;
    }
    if i + 1 >= p.len() || x < p[i].x {
        return (if x < p[i].x { p[0].y } else { p[p.len() - 1].y }).clamp(0.0, 1.0);
    }
    let (a, b) = (p[i], p[i + 1]);
    let u = (x - a.x) / (b.x - a.x);
    let c = a.curve as f64;
    let bend = if c.abs() < 1.0e-6 { u } else { (1.0 - (-c * u).exp()) / (1.0 - (-c).exp()) };
    (a.y + (b.y - a.y) * bend).clamp(0.0, 1.0)
}

pub fn velocity_shaper(mut notes: Notes, o: &VelocityShaperOptions, grid: i64) -> Notes {
    if notes.is_empty() {
        return notes;
    }
    let mut first = notes[0].start;
    let mut last = first + notes[0].length;
    for n in &notes {
        first = first.min(n.start);
        last = last.max(n.start + n.length);
    }
    let span = (last - first).max(1) as f64;
    let division = if o.division == VelocityShaperOptions::EIGHTH {
        PPQ / 2
    } else if o.division == VelocityShaperOptions::GRID {
        grid.max(1)
    } else {
        PPQ / 4
    };
    let low = o.minimum.clamp(1, 127);
    let high = o.maximum.clamp(1, 127);
    for n in &mut notes {
        let mut x = ((n.start - first - o.rotate as i64 * division) as f64 / span) * o.loops.max(1) as f64;
        x -= x.floor();
        let v = (low as f64 + (high - low) as f64 * velocity_shape(o, x) + 1.0e-9).floor(); // [LIVE] rounds down
        n.velocity = v.clamp(1.0, 127.0) as f32 / 127.0;
    }
    notes
}

// --- Quantize ---------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct QuantizeOptions {
    pub step: i64,
    pub triplets: bool,
    pub straight_too: bool,
    pub start: bool,
    pub end: bool,
    pub amount: f32,
}

impl Default for QuantizeOptions {
    fn default() -> Self {
        Self { step: 0, triplets: false, straight_too: false, start: true, end: false, amount: 1.0 }
    }
}

pub fn quantize(mut notes: Notes, o: &QuantizeOptions, grid: i64) -> Notes {
    let straight = if o.step > 0 { o.step } else { grid };
    let step = if o.triplets { straight * 2 / 3 } else { straight };
    if step <= 0 {
        return notes;
    }
    let amount = (o.amount as f64).clamp(0.0, 1.0);
    let nearest = |t: i64, s: i64| (t + s / 2) / s * s; // (times are never negative)
    let towards = |t: i64| {
        let mut line = nearest(t, step);
        if o.triplets && o.straight_too {
            // [LIVE round 190aa] "1/8 + 1/8T": the nearer of both kinds of line
            let other = nearest(t, straight);
            if (other - t).abs() < (line - t).abs() {
                line = other;
            }
        }
        t + ((line - t) as f64 * amount).round() as i64
    };
    for n in &mut notes {
        let mut end = n.start + n.length;
        if o.start {
            let moved = towards(n.start).max(0);
            end += moved - n.start;
            n.start = moved;
        }
        if o.end {
            end = towards(end);
        }
        n.length = (end - n.start).max(1);
    }
    notes
}

// --- on a pattern -----------------------------------------------------------------------------

// The notes at `indices`, in pattern order.
pub fn notes_at(pattern: &Pattern, indices: &[i32]) -> Notes {
    let mut sorted = indices.to_vec();
    sorted.sort();
    sorted.dedup();
    let mut out = Notes::new();
    for i in sorted {
        if i >= 0 && (i as usize) < pattern.notes.size() {
            out.push(pattern.notes.as_slice()[i as usize].clone());
        }
    }
    out
}

// Replaces the notes at `indices` by `result` (a tool's output for exactly those notes) and returns
// the new notes' indices after sorting, for the selection.
pub fn replace_notes(pattern: &mut Pattern, indices: &[i32], result: &Notes) -> Vec<i32> {
    let mut doomed = indices.to_vec();
    doomed.sort();
    doomed.dedup();
    for &i in doomed.iter().rev() {
        if i >= 0 && (i as usize) < pattern.notes.size() {
            pattern.notes.erase(i as usize);
        }
    }
    for n in result {
        let mut n = n.clone();
        n.start = n.start.max(0);
        n.length = n.length.max(1);
        pattern.notes.push(n);
    }
    pattern.sort_notes();

    // the new notes' places after the sort: each result note takes the first equal note not yet taken
    let mut selection = Vec::new();
    let mut taken = vec![false; pattern.notes.size()];
    for n in result {
        let mut n = n.clone();
        n.start = n.start.max(0);
        n.length = n.length.max(1);
        for i in 0..pattern.notes.size() {
            if !taken[i] && pattern.notes.as_slice()[i] == n {
                taken[i] = true;
                selection.push(i as i32);
                break;
            }
        }
    }
    selection.sort();
    selection
}
