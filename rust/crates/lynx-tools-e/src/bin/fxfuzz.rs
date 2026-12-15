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
use lynx_pluginmodel::effectstate::{state_params, state_read, state_with};
use lynx_pluginmodel::pluginlayout::{self as plugui, state_text_in_state};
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

        // controls kept in the slot's state (EQUO bands, Delay Bank banks, Convolver knobs, Maximus bands...)
        let table = state_params(kind);
        if !table.is_empty() {
            let plain = plugui::param_count(kind) - table.len() as i32;
            let Ok(mut fx) = make_effect(slot) else { return };
            fx.prepare(48000.0);
            let mut state = slot.state.as_slice().to_vec();
            for k in 0..self.rounds * 4 {
                for (i, p) in table.iter().enumerate() {
                    let param = plain + i as i32;
                    let choice = (self.rng.next_u32() % 3) as i32;
                    let raw = if choice == 0 {
                        p.minimum
                    } else if choice == 1 {
                        p.maximum
                    } else {
                        p.minimum
                            + (self.rng.next_u32() % (p.maximum - p.minimum + 1).max(1) as u32) as i32
                    };
                    if self.rng.next_u32() % 3 == 0 || k == 0 {
                        if let Some(next) = state_with(kind, param, &state, raw) {
                            state = next;
                            let _ = state_read(kind, param, &state);
                            let _ = state_text_in_state(kind, param, &state, raw);
                        }
                    }
                }
                let mut copy = slot.clone();
                copy.state = lynx_core::cowvector::CowVector::from_vec(state.clone());
                if !fx.accept_state(&state) {
                    if let Ok(fresh) = make_effect(&copy) {
                        fx = fresh;
                        fx.prepare(48000.0);
                    }
                }
                self.run(&mut *fx, &slot.params, 3, 2048, "state controls (48 kHz)", name);
            }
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

/// The C++ `--replay` parser: repeated `std::sscanf (s, " [%d]=%f%n", &index, &value, &used)`.
/// A literal space in the format matches any amount of whitespace (including none), and the
/// next conversion starts right after the previous one, so `[0]=1[1]=2` reads both.
fn parse_replay_params(s: &str) -> Vec<(i32, f32)> {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'[' {
            break;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let digits = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits {
            break;
        }
        let index: i32 = s[start..i].parse().unwrap_or(0);
        if i >= b.len() || b[i] != b']' {
            break;
        }
        i += 1;
        if i >= b.len() || b[i] != b'=' {
            break;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        // %f: the longest prefix strtof accepts (sign, digits, exponent, inf / nan)
        let rest = &s[i..];
        let mut end = rest.len();
        let mut value = None;
        while end > 0 {
            if let Ok(v) = rest[..end].parse::<f32>() {
                value = Some(v);
                break;
            }
            end = rest[..end].char_indices().next_back().map(|(k, _)| k).unwrap_or(0);
        }
        let Some(value) = value else { break };
        i += end;
        out.push((index, value));
    }
    out
}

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
        for (index, value) in parse_replay_params(&args[i + 3]) {
            if index >= 0 && (index as usize) < slot.params.len() {
                slot.params[index as usize] = value;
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

// The state-table checks of tests/PanelsTests105.inc, on the tables the state-controls loop drives.
#[cfg(test)]
mod tests {
    use super::*;
    use lynx_dsp::fruity_delay_bank as fldbank;

    fn index(kind: EffectKind, name: &str) -> i32 {
        state_params(kind).iter().position(|p| p.name == name).unwrap() as i32
    }

    #[test]
    fn state_params_delay_bank_round_trip() {
        let kind = EffectKind::FruityDelayBank;
        let table = state_params(kind);
        assert_eq!(table.len(), 8 * 27 + 2);
        let mut st = fldbank::default_state();
        st.bank[0].sync = true; // the C++ test's default bank is synced ("synced: one beat")
        let state = fldbank::serialise(&st);
        let time = index(kind, "B1 Time");
        assert_eq!(time, 8);
        let plain = plugui::param_count(kind) - table.len() as i32;
        assert_eq!(state_read(kind, plain + time, &state), Some(fldbank::default_state().p[12]));
        let edited = state_with(kind, plain + time, &state, 960).unwrap();
        assert_eq!(fldbank::parse(&edited).unwrap().p[12], 960);
        let clamped = state_with(kind, plain + time, &state, 99999).unwrap();
        assert_eq!(fldbank::parse(&clamped).unwrap().p[12], 7680); // clamped
        assert_eq!(state_text_in_state(kind, plain + time, &edited, 1920), Some("4.00 steps".into())); // synced: one beat
        let mode = index(kind, "B2 Mode");
        assert_eq!(mode, 27 + 16 + 5);
        let with_mode = state_with(kind, plain + mode, &state, 3).unwrap();
        assert_eq!(fldbank::parse(&with_mode).unwrap().bank[1].mode, 3);
        assert_eq!(state_text_in_state(kind, plain + mode, &state, 3), Some("Ping-pong".into()));
        assert_eq!(state_text_in_state(kind, plain + index(kind, "Solo"), &state, -1), Some("None".into()));
        assert_eq!(state_text_in_state(kind, plain + index(kind, "B1 Input pan"), &state, -64), Some("50% left".into()));
        assert_eq!(state_text_in_state(kind, plain + index(kind, "B1 Filter 1 gain"), &state, 128), Some("+0.0 dB".into()));
        // editor indices: the four globals first, then the state controls
        assert_eq!(plugui::param_index(kind, "Feedback"), 3);
        assert_eq!(plugui::param_index(kind, "B1 Time"), 4 + 8);
        assert_eq!(plugui::state_index(kind, 3), -1);
        assert_eq!(plugui::state_index(kind, 12), 8);
        assert!((plugui::state_value01(kind, 12, &edited) - 960.0 / 7680.0).abs() < 1e-6);
        assert_eq!(plugui::state_raw(kind, 12, 0.25), 1920);
    }

    #[test]
    fn state_params_band_tables() {
        // Multiband Delay: bank·48 + target·16 + band
        let mbd = state_params(EffectKind::MultibandDelay);
        assert_eq!(mbd.len(), 8 * 48 + 2);
        assert_eq!(index(EffectKind::MultibandDelay, "Bank 3 volume 6"), 2 * 48 + 1 * 16 + 5);

        // EQUO: (bank·31 + band)·3 + target, thousandths of FL's 0…2 cells
        let equo = state_params(EffectKind::Equo);
        assert_eq!(equo.len(), 9 * 31 * 3);
        assert_eq!(index(EffectKind::Equo, "Master pan 1"), (8 * 31) * 3 + 1);
        let equo_plain = plugui::param_count(EffectKind::Equo) - equo.len() as i32;
        assert_eq!(state_read(EffectKind::Equo, equo_plain, &[1, 2, 3]), None); // not an EQUO state

        // Convolver: the knobs of the FL state inside the slot blob
        let conv = state_params(EffectKind::Convolver);
        assert_eq!(conv.len(), 5);
        let conv_plain = plugui::param_count(EffectKind::Convolver) - conv.len() as i32;
        assert_eq!(state_text_in_state(EffectKind::Convolver, conv_plain + 2, &[], 1000), Some("2.00x".into()));
        assert_eq!(state_text_in_state(EffectKind::Convolver, conv_plain, &[], 0), Some("0.0 ms".into()));

        // Maximus keeps its 59 controls at their old indices
        assert_eq!(plugui::param_index(EffectKind::Maximus, "Master release"), 7 + 13 * 3 + 9);
    }

    // --- CrashFuzzTests111.inc ---

    fn finite(x: &[f32]) -> bool {
        x.iter().all(|v| v.is_finite())
    }

    /// `fuzz111::drive`: `blocks` blocks of noise through the effect; false = non-finite output.
    fn drive(fx: &mut dyn Effect, params: &EffectParams, rng: &mut Rng, blocks: i32) -> bool {
        const SIZES: [usize; 7] = [1, 7, 64, 255, 512, 513, 2048];
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        for _ in 0..blocks {
            let n = SIZES[(rng.next_u32() as usize) % 7];
            for i in 0..n {
                l[i] = rng.uni() * 2.0 - 1.0;
                r[i] = -0.5 * l[i];
            }
            fx.process(&mut l[..n], &mut r[..n], n, params, 128.0);
            if !finite(&l[..n]) || !finite(&r[..n]) {
                return false;
            }
        }
        true
    }

    #[test]
    fn fuzz_every_effect_survives_extreme_parameters() {
        let mut rng = Rng::new(111);
        let mut checked = 0;
        for kind in available_kinds() {
            let slot = make_effect_slot(kind);
            let count = lynx_effect_registry::param_count(kind);
            for rate in [44100.0, 48000.0, 96000.0] {
                let Ok(mut fx) = make_effect(&slot) else { continue };
                fx.prepare(rate);
                let mut ok = drive(&mut *fx, &slot.params, &mut rng, 2);
                for p in 0..count {
                    if !ok {
                        break;
                    }
                    for v in [0.0f32, 1.0] {
                        let mut params = slot.params;
                        params[p as usize] = v;
                        ok = drive(&mut *fx, &params, &mut rng, 1);
                        let _ = format_effect_param(kind, p as usize, v, 120.0);
                    }
                }
                for round in 0..3 {
                    if !ok {
                        break;
                    }
                    let mut params = slot.params;
                    for p in 0..count {
                        params[p as usize] = if round == 0 {
                            0.0
                        } else if round == 1 {
                            1.0
                        } else {
                            rng.uni()
                        };
                    }
                    ok = drive(&mut *fx, &params, &mut rng, 2);
                }
                assert!(ok, "non-finite: {kind:?} at {rate:.0} Hz");
                checked += 1;
            }
        }
        assert!(checked > 0);
    }

    #[test]
    fn fuzz_parametric_eq_steep_shelf_stays_finite() {
        // a shelf band with a high gain and the Q knob near its top made the cookbook's square root
        // negative: NaN coefficients, a silent / broken insert and a NaN curve in the editor
        let slot = make_effect_slot(EffectKind::ParametricEq);
        for ty in [peq::BandType::LowShelf, peq::BandType::HighShelf] {
            for db in [-18.0, 18.0] {
                for q_knob in [0.6f32, 0.8, 1.0] {
                    let mut p = slot.params;
                    p[peq::param(0, 0)] = peq::type_value(ty);
                    p[peq::param(0, 2)] = peq::gain_value(db);
                    p[peq::param(0, 3)] = q_knob;
                    for hz in [20.0, 1000.0, 20000.0] {
                        let v = peq::response_db(&p, 48000.0, hz)
                            .unwrap_or_else(|| peq::response_db_lynx(&p, 48000.0, hz));
                        assert!(v.is_finite(), "{ty:?} {db} dB Q {q_knob} at {hz} Hz: {v}");
                    }
                    if let Ok(mut fx) = make_effect(&slot) {
                        fx.prepare(48000.0);
                        let mut rng = Rng::new(7);
                        assert!(drive(&mut *fx, &p, &mut rng, 4));
                    } // (the EQ engine is not in this crate's registry: the response and Biquad checks still run)
                }
            }
        }
        let mut b = lynx_dsp::biquad::Biquad::default();
        b.shelf(48000.0, 1000.0, 18.0, false, 4.0);
        assert!(b.b0.is_finite() && b.a1.is_finite() && b.a2.is_finite() && b.a2.abs() < 1.0);
        b.shelf(48000.0, 1000.0, 6.0, true, 1.0); // the usual range: S = 1 at 6 dB is the cookbook value
        let a = 10.0f64.powf(6.0 / 40.0);
        let w = 2.0 * std::f64::consts::PI * 1000.0 / 48000.0;
        let alpha = w.sin() / 2.0 * 2.0f64.sqrt();
        let a0 = (a + 1.0) - (a - 1.0) * w.cos() + 2.0 * a.sqrt() * alpha;
        assert!((b.a2 - ((a + 1.0) - (a - 1.0) * w.cos() - 2.0 * a.sqrt() * alpha) / a0).abs() < 1e-12);
    }

    #[test]
    fn fuzz_effects_at_unusual_rates_do_not_crash() {
        // Multiband Delay wrote past its crossover mask below 44.1 kHz; Fruity Vocoder's band top
        // overflowed an int above 107 kHz. Run every available kind at the same odd rates.
        let mut rng = Rng::new(3);
        for kind in available_kinds() {
            for rate in [22050.0, 32000.0, 176400.0, 192000.0] {
                let slot = make_effect_slot(kind);
                let Ok(mut fx) = make_effect(&slot) else { continue };
                fx.prepare(rate);
                assert!(drive(&mut *fx, &slot.params, &mut rng, 3), "{kind:?} at {rate:.0} Hz");
            }
        }
    }

    #[test]
    fn replay_params_follow_the_sscanf_format() {
        assert_eq!(parse_replay_params("[0]=1[1]=2"), vec![(0, 1.0), (1, 2.0)]);
        assert_eq!(parse_replay_params(" [0]=1.5\t[3]=-2e1"), vec![(0, 1.5), (3, -20.0)]);
        assert_eq!(parse_replay_params("junk [0]=1"), vec![]); // '[' must be next
        assert_eq!(parse_replay_params("[x]=1"), vec![]); // %d fails
        assert_eq!(parse_replay_params("[0]=abc"), vec![]); // %f fails
        assert_eq!(parse_replay_params("[0]=1.5x [1]=2"), vec![(0, 1.5)]); // stops at the 'x'
        let special = parse_replay_params("[0]=inf [1]=nan");
        assert_eq!(special.len(), 2);
        assert_eq!(special[0], (0, f32::INFINITY));
        assert_eq!(special[1].0, 1);
        assert!(special[1].1.is_nan());
        assert_eq!(parse_replay_params(""), vec![]);
    }

    #[test]
    fn replay_params_sscanf_edges() {
        // %d takes a sign and %f skips leading whitespace; '[' and ']' may be spaced out
        assert_eq!(parse_replay_params("[+1]=2"), vec![(1, 2.0)]);
        assert_eq!(parse_replay_params("[ 2]= .5"), vec![(2, 0.5)]);
        assert_eq!(parse_replay_params("[2 ]=1"), vec![]); // ']' is literal: no space allowed before it
        assert_eq!(parse_replay_params("[0]=1\t[1]=2"), vec![(0, 1.0), (1, 2.0)]);
        assert_eq!(parse_replay_params("[0]=+inf"), vec![(0, f32::INFINITY)]);
        let nan = parse_replay_params("[0]=nan");
        assert_eq!(nan.len(), 1);
        assert_eq!(nan[0].0, 0);
        assert!(nan[0].1.is_nan());

        // a trailing exponent letter or dot belongs to the next token: strtof stops before it
        assert_eq!(parse_replay_params("[0]=1e"), vec![(0, 1.0)]);
        assert_eq!(parse_replay_params("[0]=1.2.3"), vec![(0, 1.2)]);
        // the '=' is literal in the format: no space may sit between ']' and '='
        assert_eq!(parse_replay_params("[0] = 1"), vec![]);
        // a later malformed token keeps the earlier conversions
        assert_eq!(parse_replay_params("[0]=1 [1]"), vec![(0, 1.0)]);
        assert_eq!(parse_replay_params("[0]=1[1]="), vec![(0, 1.0)]);
        assert_eq!(parse_replay_params("[0]=1,[1]=2"), vec![(0, 1.0)]);
        assert_eq!(parse_replay_params("[0]=--1"), vec![]);
        assert_eq!(parse_replay_params("[2147483647]=1"), vec![(i32::MAX, 1.0)]);
    }
}
