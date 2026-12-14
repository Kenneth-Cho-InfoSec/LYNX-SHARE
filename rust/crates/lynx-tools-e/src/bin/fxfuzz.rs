// fxfuzz: crash fuzzer for LYNX's built-in effects.
//
// Builds every effect the registry can make and drives it hard: every parameter swept across its range (both
// extremes, random values, every parameter random at once), several sample rates and block sizes, the editors'
// read-outs, and loud / silent / denormal / DC input. Reports non-finite output (NaN / inf).
//
// Usage: fxfuzz [--seed n] [--rounds n] [--no-kinds] [--dir <folder with .flp / .fst>]... [--only <kind index>]
//               [--verbose] [--low-rates] [--replay <kind> <rate> "[i]=v ..."]
// Exit code: 0 = clean, 1 = non-finite output found.
//
// Port of tools/fxfuzz.cpp.

use std::io::Write;

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core_d::fl_effects;
use lynx_dsp::effects::{Effect, EffectParams, MAX_EFFECT_PARAMS};
use lynx_effect_registry::{format_effect_param, format_effect_param_with_context, peq};
use lynx_pluginmodel::pluginlayout as plugui;
use lynx_tools_e::effect_registry::{available_kinds, make_effect, make_effect_slot};

const SIZES: [usize; 16] = [1, 2, 7, 32, 64, 100, 128, 255, 256, 441, 480, 511, 512, 513, 1024, 2048];

// --- std::mt19937 (the C++ rng) -------------------------------------------------------------------------------------

struct Rng {
    mt: [u32; 624],
    index: usize,
}

impl Rng {
    fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1812433253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Self { mt, index: 624 }
    }

    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
                self.mt[i] = self.mt[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `std::uniform_real_distribution<float>(0, 1)` with mt19937 (libstdc++): the draw rounded to float, / 2^32.
    fn uni(&mut self) -> f32 {
        (self.next_u32() as f32) / 4_294_967_296.0
    }
}

// --- the editor helpers (core/FlEffects.h) --------------------------------------------------------------------------

/// `formatEffectParam`: the control's text (C++ `core/Effects.cpp`), ported in `lynx-effect-registry`.
fn format_param(kind: EffectKind, param: i32, value: f32, bpm: f64, params: Option<&EffectParams>) -> String {
    let index = param.max(0) as usize;
    match params {
        Some(ctx) => format_effect_param_with_context(kind, index, value, bpm, ctx.as_slice()),
        None => format_effect_param(kind, index, value, bpm),
    }
}

// --- the fuzzer -----------------------------------------------------------------------------------------------------

struct Fuzz {
    rng: Rng,
    rounds: i32,
    verbose: bool,
    low_rates: bool,
    non_finite: i32,
    slots_tested: i32,
}

impl Fuzz {
    fn fill_input(&mut self, l: &mut [f32], r: &mut [f32], mode: i32, phase: &mut f64) {
        for i in 0..l.len() {
            let v = match mode {
                0 => self.rng.uni() * 2.0 - 1.0,
                1 => {
                    let v = phase.sin() as f32;
                    *phase += 0.0571;
                    v
                }
                2 => 0.0,
                3 => 1e-39,
                4 => (self.rng.uni() * 2.0 - 1.0) * 30.0,
                5 => 1.0,
                _ => {
                    if i == 0 {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
            l[i] = v;
            r[i] = if mode == 1 { -v } else { v * 0.7 };
        }
    }

    fn run(
        &mut self,
        fx: &mut dyn Effect,
        params: &EffectParams,
        blocks: i32,
        max_block: usize,
        what: &str,
        name: &str,
    ) -> bool {
        let mut l = vec![0.0f32; 8192];
        let mut r = vec![0.0f32; 8192];
        let sc = vec![0.0f32; 8192];
        let mut phase = 0.0f64;
        let mode = (self.rng.next_u32() % 7) as i32;
        let mut bad = false;
        for b in 0..blocks {
            let n = SIZES[(self.rng.next_u32() as usize) % SIZES.len()].min(max_block);
            self.fill_input(&mut l[..n], &mut r[..n], mode, &mut phase);
            fx.set_song_position(b as f64 * 96.0);
            fx.set_playing(b % 5 != 4);
            if b % 3 == 0 {
                fx.set_sidechain(None, None);
            } else {
                fx.set_sidechain(Some(&sc[..n]), Some(&sc[..n]));
            }
            fx.process(&mut l[..n], &mut r[..n], n, params, 60.0 + (b % 4) as f64 * 60.0);
            for i in 0..n {
                if !l[i].is_finite() || !r[i].is_finite() {
                    bad = true;
                    break;
                }
            }
            if bad {
                break;
            }
        }
        if bad {
            self.non_finite += 1;
            println!("NONFINITE {name} [{what}] (input mode {mode})");
            if self.verbose {
                print!("  params:");
                for (i, v) in params.iter().enumerate() {
                    if *v != 0.0 {
                        print!(" [{i}]={v:.9}");
                    }
                }
                println!();
            }
        }
        !bad
    }

    fn fuzz_slot(&mut self, slot: &EffectSlot, name: &str) {
        let kind = slot.kind;
        self.slots_tested += 1;
        let np = (plugui::param_count(kind).max(0) as usize).min(MAX_EFFECT_PARAMS);

        // editor read-outs
        for p in 0..plugui::param_count(kind) + 2 {
            for v in [0.0, 1e-7, 0.25, 0.5, 0.9999999, 1.0, self.rng.uni()] {
                let _ = format_effect_param_with_context(kind, p as usize, v, 120.0, &[]);
                let _ = format_effect_param_with_context(kind, p as usize, v, 120.0, &slot.params);
                let _ = plugui::param_name(kind, p);
                if plugui::state_index(kind, p) >= 0 {
                    let _ = plugui::state_value01(kind, p, slot.state.as_slice());
                    let _ = plugui::state_raw(kind, p, v);
                }
            }
        }
        if kind == EffectKind::ParametricEq {
            for b in 0..peq::BANDS {
                let _ = peq::order_text(&slot.params, b);
                let _ = peq::width_text(&slot.params, b);
            }
        }

        let layout = plugui::layout_for(kind);
        for item in &layout.items {
            let _ = plugui::option_labels(item);
            for page in -1..4 {
                let _ = plugui::is_shown(kind, item, page, &slot.params, Some(slot.state.as_slice()));
            }
        }
        // the state-table writer is not ported (no stateparams table in this crate's dependency set)

        for sr in [44100.0, 48000.0, 96000.0, 192000.0, 22050.0] {
            if sr < 44100.0 && !self.low_rates {
                continue;
            }
            let Ok(mut fx) = make_effect(slot) else { continue };
            fx.prepare(sr);
            self.run(&mut *fx, &slot.params, 6, 2048, "as loaded", name);

            if kind == EffectKind::ParametricEq {
                for hz in [1.0, 20.0, 1000.0, sr * 0.49, sr * 0.5, sr] {
                    let _ = peq::response_db(&slot.params, sr, hz);
                }
            }

            // every parameter alone at its extremes and at random values (what dragging a knob does)
            for p in 0..np {
                for v in [0.0, 1.0, self.rng.uni(), 1e-6, 0.999999] {
                    let mut params = slot.params;
                    params[p] = v;
                    let what = format!(
                        "sr {sr:.0}, param {p} ({}) = {v}",
                        plugui::param_name(kind, p as i32)
                    );
                    if !self.run(&mut *fx, &params, 3, 2048, &what, name) {
                        break;
                    }
                    if kind == EffectKind::ParametricEq {
                        let _ = peq::response_db(&params, sr, 1000.0);
                    }
                    let _ = format_effect_param_with_context(kind, p as usize, v, 120.0, &[]);
                }
            }

            // everything random at once, and all at 0 / all at 1, also with a fresh effect from those params
            for k in 0..self.rounds {
                let mut params = slot.params;
                let fixed = if k == 0 {
                    0.0
                } else if k == 1 {
                    1.0
                } else {
                    -1.0
                };
                for p in 0..np {
                    params[p] = if fixed >= 0.0 {
                        fixed
                    } else if self.rng.next_u32() % 4 == 0 {
                        (self.rng.next_u32() % 2) as f32
                    } else {
                        self.rng.uni()
                    };
                }
                let what = format!(
                    "sr {sr:.0}, all params {}",
                    if k == 0 { "0" } else if k == 1 { "1" } else { "random" }
                );
                self.run(&mut *fx, &params, 4, 2048, &what, name);
                let mut copy = slot.clone();
                copy.params = params;
                if let Ok(mut fresh) = make_effect(&copy) {
                    fresh.prepare(sr);
                    self.run(&mut *fresh, &params, 3, 2048, &what, name);
                }
                if kind == EffectKind::ParametricEq {
                    for b in 0..peq::BANDS {
                        let _ = peq::order_text(&params, b);
                        let _ = peq::width_text(&params, b);
                        let _ = peq::response_db(&params, sr, 20.0 + 1000.0 * b as f64);
                    }
                }
            }

            // automated plugin parameters
            for p in 0..np + 2 {
                fx.set_parameter(p, self.rng.uni());
            }
            let label = format!("sr {sr:.0}, setParameter");
            self.run(&mut *fx, &slot.params, 2, 2048, &label, name);
            fx.reset();
            let label = format!("sr {sr:.0}, after reset");
            self.run(&mut *fx, &slot.params, 2, 2048, &label, name);
        }
    }
}

// --- .fst / .flp sources ---------------------------------------------------------------------------------------------

/// `effectFromFlPreset`: a preset has the channel format, with the plug-in name (0xC9) and state (0xD5).
fn effect_from_fl_preset(bytes: &[u8], bpm: f64) -> Option<EffectSlot> {
    let project = lynx_formats::flp::parse_project(bytes, true).ok()?;
    let ch = project.channels.first()?;
    if ch.plugin_state.is_empty() {
        return None;
    }
    let name = fl_effects::canonical_fl_effect_name(&ch.plugin_name);
    fl_effects::effect_from_fl(&name, &ch.plugin_state, bpm)
}

fn read_file(path: &std::path::Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

fn fuzz_dir(fuzz: &mut Fuzz, dir: &std::path::Path) {
    let mut presets = 0;
    let mut projects = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let bytes = read_file(&path);
            if ext == "fst" {
                if let Some(slot) = effect_from_fl_preset(&bytes, 120.0) {
                    presets += 1;
                    fuzz.fuzz_slot(&slot, &path.to_string_lossy());
                }
            } else if ext == "flp" {
                let Ok(project) = lynx_formats::flp::parse_project(&bytes, false) else { continue };
                let (song, _) =
                    lynx_formats::flp_import::import_flp(&project, &lynx_formats::flp_import::FlpImportOptions::default());
                projects += 1;
                for (t, track) in song.mixer_inserts.iter().enumerate() {
                    for (s, e) in track.effects.iter().enumerate() {
                        let Some(slot) = fl_effects::effect_from_fl(&e.name, &e.state, 120.0) else { continue };
                        if slot.kind != EffectKind::Plugin {
                            fuzz.fuzz_slot(&slot, &format!("{} insert {t} slot {s}", path.to_string_lossy()));
                        }
                    }
                }
            }
        }
    }
    println!("  {}: {presets} effect presets, {projects} projects", dir.to_string_lossy());
}

// --- main -----------------------------------------------------------------------------------------------------------

fn effect_name(kind: EffectKind) -> String {
    match kind {
        EffectKind::StereoShaper => "Fruity Stereo Shaper".into(),
        EffectKind::StereoEnhancer => "Fruity Stereo Enhancer".into(),
        EffectKind::TransientProcessor => "Transient Processor".into(),
        EffectKind::Spreader => "Spreader".into(),
        EffectKind::FlPhaseInverter => "Fruity Phase Inverter".into(),
        EffectKind::FlCenter => "Fruity Center".into(),
        EffectKind::FlBassBoost => "Fruity Bass Boost".into(),
        EffectKind::Fl7BandEq => "Fruity 7 Band EQ".into(),
        EffectKind::FlDelay1 => "Fruity Delay".into(),
        EffectKind::Emphasizer => "Emphasizer".into(),
        EffectKind::FruityChorus => "Fruity Chorus".into(),
        EffectKind::HyperChorus => "Hyper Chorus".into(),
        EffectKind::VintageChorus => "Vintage Chorus".into(),
        EffectKind::VoiceShift => "Voice Shift".into(),
        EffectKind::QuellDenoiser => "Quell Denoiser".into(),
        EffectKind::GeminiDoubler => "Gemini Doubler".into(),
        EffectKind::ApexLimiter => "Apex Limiter".into(),
        EffectKind::Aether => "Aether".into(),
        EffectKind::GlowLeveler => "Glow Leveler".into(),
        EffectKind::Equo => "EQUO".into(),
        k => format!("{k:?}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dirs: Vec<String> = Vec::new();
    let mut kinds = true;
    let mut only = -1i32;
    let mut seed = 111u32;
    let mut rounds = 6i32;
    let mut verbose = false;
    let mut low_rates = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--seed" if i + 1 < args.len() => {
                i += 1;
                seed = lynx_tools_e::bench::atoi(&args[i]) as u32;
            }
            "--rounds" if i + 1 < args.len() => {
                i += 1;
                rounds = lynx_tools_e::bench::atoi(&args[i]);
            }
            "--dir" if i + 1 < args.len() => {
                i += 1;
                dirs.push(args[i].clone());
            }
            "--no-kinds" => kinds = false,
            "--verbose" => verbose = true,
            "--low-rates" => low_rates = true,
            "--only" if i + 1 < args.len() => {
                i += 1;
                only = lynx_tools_e::bench::atoi(&args[i]);
            }
            _ => {}
        }
        i += 1;
    }

    let mut fuzz = Fuzz { rng: Rng::new(seed), rounds, verbose, low_rates, non_finite: 0, slots_tested: 0 };

    // --replay <kind> <sr> "[i]=v ...": a fresh instance of that kind with those parameters, every input mode
    for i in 0..args.len() {
        if args[i] != "--replay" || i + 3 >= args.len() {
            continue;
        }
        let kind = lynx_tools_e::bench::atoi(&args[i + 1]);
        let sr = lynx_tools_e::bench::atof(&args[i + 2]);
        let Some(kind) = available_kinds().into_iter().find(|k| *k as usize == kind.max(0) as usize) else {
            eprintln!("replay: kind {kind} unavailable (see blocked.md)");
            std::process::exit(0);
        };
        let mut slot = make_effect_slot(kind);
        for token in args[i + 3].split_whitespace() {
            if let Some((idx, v)) = token.split_once("=") {
                let idx = idx.trim_matches(['[', ']']).parse::<usize>().unwrap_or(0);
                if idx < slot.params.len() {
                    slot.params[idx] = lynx_tools_e::bench::atof(v) as f32;
                }
            }
        }
        for _ in 0..20 {
            if let Ok(mut fx) = make_effect(&slot) {
                fx.prepare(sr);
                fuzz.run(&mut *fx, &slot.params, 6, 2048, "replay", "replay");
            }
        }
        println!("replay: {} of 20 non-finite", fuzz.non_finite);
        std::process::exit(0);
    }

    if kinds {
        let kinds = available_kinds();
        if only >= 0 && !kinds.iter().any(|k| *k as usize == only as usize) {
            eprintln!("kind {only}: unavailable (see blocked.md)");
        }
        for kind in kinds {
            let k = kind as usize;
            if only >= 0 && k != only as usize {
                continue;
            }
            println!("kind {k} {}", effect_name(kind));
            let _ = std::io::stdout().flush();
            let slot = make_effect_slot(kind);
            fuzz.fuzz_slot(&slot, &effect_name(kind));
        }
    }

    for d in &dirs {
        fuzz_dir(&mut fuzz, std::path::Path::new(d));
    }

    println!("fxfuzz: {} slots, {} with non-finite output", fuzz.slots_tested, fuzz.non_finite);
    std::process::exit(if fuzz.non_finite == 0 { 0 } else { 1 });
}
