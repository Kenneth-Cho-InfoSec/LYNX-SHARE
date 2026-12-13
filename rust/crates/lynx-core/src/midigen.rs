//! The settings of Ableton Live 12's MIDI Tools *generators* as LYNX keeps them: one struct per
//! generator with Live's defaults. Pure data. Port of `src/core/MidiGenerateOptions.h` and the
//! matching parts of `MidiGenerate.cpp`.

pub const NOTE_VALUE_COUNT: usize = 13;

// Song.h's ticks per quarter note (the minimal local view of Song this module needs).
const PPQ: i64 = 960;

pub fn note_value_name(index: i32) -> &'static str {
    const NAMES: [&str; NOTE_VALUE_COUNT] = [
        "1/64T", "1/64", "1/32T", "1/32", "1/16T", "1/16", "1/8T", "1/8", "1/4T", "1/4", "1/2T", "1/2", "1/1",
    ];
    NAMES[index.clamp(0, NOTE_VALUE_COUNT as i32 - 1) as usize]
}

pub fn note_value_ticks(index: i32) -> i64 {
    let index = index.clamp(0, NOTE_VALUE_COUNT as i32 - 1);
    if index as usize == NOTE_VALUE_COUNT - 1 {
        return 4 * PPQ;
    }
    let straight = PPQ * 4 / (64 >> (index / 2)); // 1/64, 1/32 ... 1/2
    if index % 2 == 0 {
        straight * 2 / 3 // the triplet of a value is two thirds of it
    } else {
        straight
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RhythmOptions {
    pub pitch: i32,
    pub steps: i32,
    pub pattern: i32,
    pub density: i32,
    pub step_duration: i32,
    pub split: f32,
    pub shift: i32,
    pub velocity: i32,
    pub accent: i32,
    pub period: i32,
    pub offset: i32,
    pub repetitions: i32,
}

impl Default for RhythmOptions {
    fn default() -> Self {
        Self {
            pitch: 36,
            steps: 8,
            pattern: 14,
            density: 4,
            step_duration: 7,
            split: 0.0,
            shift: 0,
            velocity: 100,
            accent: 127,
            period: 4,
            offset: 0,
            repetitions: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeedOptions {
    pub density: f32,
    pub min_pitch: i32,
    pub max_pitch: i32,
    pub min_duration: f32,
    pub max_duration: f32,
    pub min_velocity: i32,
    pub max_velocity: i32,
    pub voices: i32,
}

impl Default for SeedOptions {
    fn default() -> Self {
        Self {
            density: 0.5,
            min_pitch: 60,
            max_pitch: 84,
            min_duration: -6.0,
            max_duration: -3.0,
            min_velocity: 30,
            max_velocity: 100,
            voices: 4,
        }
    }
}

pub const SHAPE_LEVEL_COUNT: usize = 21;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ShapePreset {
    Custom = 0,
    Flat = 1,
    Up = 2,
    Down = 3,
    ArcUp = 4,
    ArcDown = 5,
    BounceUp = 6,
    BounceDown = 7,
}
pub const SHAPE_PRESET_COUNT: i32 = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct ShapeOptions {
    pub levels: [f32; SHAPE_LEVEL_COUNT],
    pub preset: i32,
    pub rate: i32,
    pub tie: f32,
    pub density: f32,
    pub min_pitch: i32,
    pub max_pitch: i32,
    pub jitter: f32,
    pub velocity: i32,
}

impl ShapeOptions {
    pub fn new() -> Self {
        Self {
            levels: shape_preset(ShapePreset::Up as i32),
            preset: ShapePreset::Up as i32,
            rate: 0,
            tie: 0.0,
            density: 1.0,
            min_pitch: 60,
            max_pitch: 84,
            jitter: 0.0,
            velocity: 100,
        }
    }
}

impl Default for ShapeOptions {
    fn default() -> Self {
        Self::new()
    }
}

// The 21 levels of a preset (custom: all 0.5).
pub fn shape_preset(preset: i32) -> [f32; SHAPE_LEVEL_COUNT] {
    let mut l = [0.0f32; SHAPE_LEVEL_COUNT];
    let bounce_down = |x: f64| (1.0 - x) * (2.5 * std::f64::consts::PI * x).cos().abs(); // a dropped ball
    for (i, out) in l.iter_mut().enumerate() {
        let x = i as f64 / (SHAPE_LEVEL_COUNT - 1) as f64;
        let y = match preset {
            2 => x,                     // up
            3 => 1.0 - x,               // down
            4 => (std::f64::consts::PI * x).sin(), // arc up
            5 => 1.0 - (std::f64::consts::PI * x).sin(), // arc down
            6 => bounce_down(1.0 - x),   // bounce up
            7 => bounce_down(x),        // bounce down
            _ => 0.5,                   // flat, custom
        };
        *out = (y * 1000.0).round().clamp(0.0, 1000.0) as f32 / 1000.0;
    }
    l
}

pub fn shape_preset_name(preset: i32) -> &'static str {
    match preset {
        0 => "Custom",
        1 => "Flat",
        2 => "Up",
        3 => "Down",
        4 => "Arc Up",
        5 => "Arc Down",
        6 => "Bounce Up",
        7 => "Bounce Down",
        _ => "",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackChord {
    pub root_degree: i32,
    pub octave: i32,
    pub root_pitch: i32,
    pub inversion: i32,
    pub rule: i32,
    pub duration: f32,
    pub offset: f32,
}

impl Default for StackChord {
    fn default() -> Self {
        Self { root_degree: 0, octave: 3, root_pitch: 60, inversion: 0, rule: 0, duration: 1.0, offset: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StacksOptions {
    pub sequence: Vec<StackChord>,
    pub selected: i32,
    pub bank_file: String,
}

impl Default for StacksOptions {
    fn default() -> Self {
        Self { sequence: vec![StackChord::default()], selected: 0, bank_file: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EuclidOptions {
    pub steps: i32,
    pub density: i32,
    pub rotation: i32,
    pub division: i32,
    pub pitch: i32,
    pub velocity: i32,
}

impl Default for EuclidOptions {
    fn default() -> Self {
        Self { steps: 16, density: 8, rotation: 0, division: 5, pitch: 36, velocity: 100 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Tool {
    Rhythm = 0,
    Seed = 1,
    Shape = 2,
    Stacks = 3,
    Euclidean = 4,
}
pub const TOOL_COUNT: i32 = 5;

// Every generator's settings: Song::midiGenerate.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub tool: i32,
    pub rhythm_options: RhythmOptions,
    pub seed_options: SeedOptions,
    pub shape_options: ShapeOptions,
    pub stacks_options: StacksOptions,
    pub euclid_options: EuclidOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tool: Tool::Rhythm as i32,
            rhythm_options: RhythmOptions::default(),
            seed_options: SeedOptions::default(),
            shape_options: ShapeOptions::default(),
            stacks_options: StacksOptions::default(),
            euclid_options: EuclidOptions::default(),
        }
    }
}

impl Settings {
    pub fn is_default(&self) -> bool {
        *self == Settings::default()
    }
}

pub fn tool_name(tool: i32) -> &'static str {
    match tool {
        0 => "Rhythm",
        1 => "Seed",
        2 => "Shape",
        3 => "Stacks",
        4 => "Euclidean",
        _ => "",
    }
}

// C's "%.9g"
fn format_g9(v: f64) -> String {
    format_g(v, 9)
}

fn format_g(v: f64, p: i32) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if !v.is_finite() {
        return if v.is_nan() { "nan".to_string() } else if v > 0.0 { "inf".to_string() } else { "-inf".to_string() };
    }
    let exp = v.abs().log10().floor() as i32;
    if exp < -4 || exp >= p {
        let mantissa = v / 10f64.powi(exp);
        let mut m = format!("{:.*}", (p - 1) as usize, mantissa);
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        let decimals = (p - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, v);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    }
}

// C strtod's longest valid prefix: (value, bytes used).
fn strtod_prefix(s: &str) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    for end in 1..=s.len() {
        if !s.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = s[..end].parse::<f64>() {
            best = Some((v, end));
        }
    }
    best
}

fn strtod(s: &str) -> f64 {
    strtod_prefix(s).map(|(v, _)| v).unwrap_or(0.0)
}

pub fn encode(s: &Settings) -> String {
    let mut o = String::new();
    let num = |v: f64| format_g9(v);
    let mut line = |key: &str, value: String| {
        o += key;
        o.push('=');
        o += &value;
        o.push('\n');
    };
    let i = |v: i32| v.to_string();
    line("tool", i(s.tool));
    let r = &s.rhythm_options;
    line("rhythm.pitch", i(r.pitch));
    line("rhythm.steps", i(r.steps));
    line("rhythm.pattern", i(r.pattern));
    line("rhythm.density", i(r.density));
    line("rhythm.stepDuration", i(r.step_duration));
    line("rhythm.split", num(r.split as f64));
    line("rhythm.shift", i(r.shift));
    line("rhythm.velocity", i(r.velocity));
    line("rhythm.accent", i(r.accent));
    line("rhythm.period", i(r.period));
    line("rhythm.offset", i(r.offset));
    line("rhythm.repetitions", i(r.repetitions));
    let e = &s.seed_options;
    line("seed.density", num(e.density as f64));
    line("seed.minPitch", i(e.min_pitch));
    line("seed.maxPitch", i(e.max_pitch));
    line("seed.minDuration", num(e.min_duration as f64));
    line("seed.maxDuration", num(e.max_duration as f64));
    line("seed.minVelocity", i(e.min_velocity));
    line("seed.maxVelocity", i(e.max_velocity));
    line("seed.voices", i(e.voices));
    let h = &s.shape_options;
    let mut levels = String::new();
    for l in h.levels {
        if !levels.is_empty() {
            levels.push(',');
        }
        levels += &num(l as f64);
    }
    line("shape.levels", levels);
    line("shape.preset", i(h.preset));
    line("shape.rate", i(h.rate));
    line("shape.tie", num(h.tie as f64));
    line("shape.density", num(h.density as f64));
    line("shape.minPitch", i(h.min_pitch));
    line("shape.maxPitch", i(h.max_pitch));
    line("shape.jitter", num(h.jitter as f64));
    line("shape.velocity", i(h.velocity));
    for c in &s.stacks_options.sequence {
        line(
            "stacks.chord",
            format!(
                "{},{},{},{},{},{},{}",
                i(c.root_degree),
                i(c.octave),
                i(c.root_pitch),
                i(c.inversion),
                i(c.rule),
                num(c.duration as f64),
                num(c.offset as f64)
            ),
        );
    }
    line("stacks.selected", i(s.stacks_options.selected));
    if !s.stacks_options.bank_file.is_empty() {
        line("stacks.bank", s.stacks_options.bank_file.clone());
    }
    let u = &s.euclid_options;
    line("euclid.steps", i(u.steps));
    line("euclid.density", i(u.density));
    line("euclid.rotation", i(u.rotation));
    line("euclid.division", i(u.division));
    line("euclid.pitch", i(u.pitch));
    line("euclid.velocity", i(u.velocity));
    o
}

pub fn decode(text: &str) -> Settings {
    let mut s = Settings::default();
    let mut chords: Vec<StackChord> = Vec::new();
    for row in text.split('\n') {
        let row = row.strip_suffix('\r').unwrap_or(row);
        let Some(eq) = row.find('=') else { continue };
        let key = &row[..eq];
        let value = &row[eq + 1..];
        let n = strtod(value);
        let clamp_to = |lo: f64, hi: f64| n.clamp(lo, hi);
        let whole = |lo: i32, hi: i32| (clamp_to(lo as f64, hi as f64)).round() as i32;
        let r = &mut s.rhythm_options;
        let e = &mut s.seed_options;
        let h = &mut s.shape_options;
        let u = &mut s.euclid_options;
        match key {
            "tool" => s.tool = whole(0, TOOL_COUNT - 1),
            "rhythm.pitch" => r.pitch = whole(0, 127),
            "rhythm.steps" => r.steps = whole(1, 32),
            "rhythm.pattern" => r.pattern = whole(0, i32::MAX),
            "rhythm.density" => r.density = whole(0, 32),
            "rhythm.stepDuration" => r.step_duration = whole(0, NOTE_VALUE_COUNT as i32 - 1),
            "rhythm.split" => r.split = clamp_to(0.0, 1.0) as f32,
            "rhythm.shift" => r.shift = whole(-32, 32),
            "rhythm.velocity" => r.velocity = whole(1, 127),
            "rhythm.accent" => r.accent = whole(1, 127),
            "rhythm.period" => r.period = whole(0, 32),
            "rhythm.offset" => r.offset = whole(-32, 32),
            "rhythm.repetitions" => r.repetitions = whole(1, 8),
            "seed.density" => e.density = clamp_to(0.0, 1.0) as f32,
            "seed.minPitch" => e.min_pitch = whole(0, 127),
            "seed.maxPitch" => e.max_pitch = whole(0, 127),
            "seed.minDuration" => e.min_duration = clamp_to(-8.0, 2.0) as f32,
            "seed.maxDuration" => e.max_duration = clamp_to(-8.0, 2.0) as f32,
            "seed.minVelocity" => e.min_velocity = whole(1, 127),
            "seed.maxVelocity" => e.max_velocity = whole(1, 127),
            "seed.voices" => e.voices = whole(1, 8),
            "shape.levels" => {
                let mut k = 0;
                let mut p = value;
                while !p.is_empty() && k < h.levels.len() {
                    let Some((v, used)) = strtod_prefix(p) else { break };
                    h.levels[k] = v.clamp(0.0, 1.0) as f32;
                    k += 1;
                    p = if p[used..].starts_with(',') { &p[used + 1..] } else { &p[used..] };
                }
            }
            "shape.preset" => h.preset = whole(0, SHAPE_PRESET_COUNT - 1),
            "shape.rate" => h.rate = whole(0, NOTE_VALUE_COUNT as i32),
            "shape.tie" => h.tie = clamp_to(0.0, 1.0) as f32,
            "shape.density" => h.density = clamp_to(0.0, 1.0) as f32,
            "shape.minPitch" => h.min_pitch = whole(0, 127),
            "shape.maxPitch" => h.max_pitch = whole(0, 127),
            "shape.jitter" => h.jitter = clamp_to(0.0, 1.0) as f32,
            "shape.velocity" => h.velocity = whole(1, 127),
            "stacks.chord" if chords.len() < 64 => {
                let mut v = [0.0f64; 7];
                let mut k = 0;
                let mut p = value;
                while !p.is_empty() && k < 7 {
                    let Some((value, used)) = strtod_prefix(p) else { break };
                    v[k] = value;
                    k += 1;
                    p = if p[used..].starts_with(',') { &p[used + 1..] } else { &p[used..] };
                }
                if k == 7 {
                    chords.push(StackChord {
                        root_degree: (v[0].round() as i64).clamp(-48, 48) as i32,
                        octave: (v[1].round() as i64).clamp(-2, 8) as i32,
                        root_pitch: (v[2].round() as i64).clamp(0, 127) as i32,
                        inversion: (v[3].round() as i64).clamp(-6, 6) as i32,
                        rule: (v[4].round() as i64).clamp(0, 15) as i32,
                        duration: v[5].clamp(0.0625, 64.0) as f32,
                        offset: v[6].clamp(-64.0, 64.0) as f32,
                    });
                }
            }
            "stacks.selected" => s.stacks_options.selected = whole(0, 63),
            "stacks.bank" => s.stacks_options.bank_file = value.to_string(),
            "euclid.steps" => u.steps = whole(1, 32),
            "euclid.density" => u.density = whole(0, 32),
            "euclid.rotation" => u.rotation = whole(-32, 32),
            "euclid.division" => u.division = whole(0, NOTE_VALUE_COUNT as i32 - 1),
            "euclid.pitch" => u.pitch = whole(0, 127),
            "euclid.velocity" => u.velocity = whole(1, 127),
            _ => {}
        }
    }
    if !chords.is_empty() {
        s.stacks_options.sequence = chords;
    }
    s.stacks_options.selected = s.stacks_options.selected.clamp(0, s.stacks_options.sequence.len() as i32 - 1);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_values_step_shortest_first() {
        assert_eq!(note_value_name(0), "1/64T");
        assert_eq!(note_value_name(7), "1/8");
        assert_eq!(note_value_name(12), "1/1");
        assert_eq!(note_value_name(-3), "1/64T");
        assert_eq!(note_value_name(99), "1/1");
        assert_eq!(note_value_ticks(1), PPQ * 4 / 64); // 1/64
        assert_eq!(note_value_ticks(7), PPQ / 2); // 1/8 = half a quarter
        assert_eq!(note_value_ticks(0), (PPQ * 4 / 64) * 2 / 3); // 1/64 triplet
        assert_eq!(note_value_ticks(12), 4 * PPQ); // 1/1
    }

    #[test]
    fn shape_presets_are_quantised_to_thousandths() {
        let up = shape_preset(ShapePreset::Up as i32);
        assert_eq!(up[0], 0.0);
        assert_eq!(up[SHAPE_LEVEL_COUNT - 1], 1.0);
        assert_eq!(up[10], 0.5);
        let flat = shape_preset(ShapePreset::Flat as i32);
        assert!(flat.iter().all(|&v| v == 0.5));
        let down = shape_preset(ShapePreset::Down as i32);
        assert_eq!(down[0], 1.0);
        assert_eq!(down[SHAPE_LEVEL_COUNT - 1], 0.0);
        assert_eq!(ShapeOptions::default().levels, up);
        assert_eq!(shape_preset_name(2), "Up");
        assert_eq!(shape_preset_name(7), "Bounce Down");
        assert_eq!(shape_preset_name(99), "");
        assert_eq!(tool_name(0), "Rhythm");
        assert_eq!(tool_name(4), "Euclidean");
        assert_eq!(tool_name(9), "");
    }

    #[test]
    fn settings_text_round_trips() {
        let mut s = Settings::default();
        assert!(s.is_default());
        s.tool = Tool::Stacks as i32;
        s.rhythm_options.split = 0.25;
        s.rhythm_options.shift = -3;
        s.seed_options.density = 0.125;
        s.seed_options.min_duration = -4.5;
        s.shape_options.levels = shape_preset(ShapePreset::ArcUp as i32);
        s.shape_options.preset = ShapePreset::ArcUp as i32;
        s.shape_options.jitter = 0.5;
        s.stacks_options.sequence = vec![
            StackChord { root_degree: 2, octave: 4, root_pitch: 62, inversion: -1, rule: 3, duration: 2.0, offset: -0.5 },
            StackChord::default(),
        ];
        s.stacks_options.selected = 1;
        s.stacks_options.bank_file = "my bank.stacks".into();
        s.euclid_options.steps = 7;
        assert!(!s.is_default());
        let text = encode(&s);
        let back = decode(&text);
        assert_eq!(back, s);
        // unknown keys are skipped, missing ones keep their defaults
        let partial = decode("rhythm.steps=12\nnonsense=4\nrhythm.split=2\n");
        assert_eq!(partial.rhythm_options.steps, 12);
        assert_eq!(partial.rhythm_options.split, 1.0);
        assert_eq!(partial.seed_options, SeedOptions::default());
        // a chord line needs all seven numbers
        let bad = decode("stacks.chord=1,2,3\n");
        assert_eq!(bad.stacks_options.sequence, vec![StackChord::default()]);
        // the selected chord stays in the sequence
        let clamped = decode("stacks.chord=0,3,60,0,0,1,0\nstacks.selected=9\n");
        assert_eq!(clamped.stacks_options.selected, 0);
    }
}
