// fxrender: renders WAV files through one of LYNX's built-in effects, offline.
//
// Usage:
//   fxrender <effect name | kind index> [options] <in.wav> <out.wav> [<in.wav> <out.wav> ...]
//     --rate <hz>              sample rate the effect is prepared at (default: the input file's)
//     --block <n>              block size (default 512)
//     --set <i>=<v>            parameter i to the normalized value v
//     --text <i>=<value>       parameter i to the value whose text (formatEffectParam) matches
//     --songpos <samples>      the song position before each block
//     --ticks <ppq> [mode]     split blocks at song ticks (mode 0 floor, 1 round, 2 ceil)
//     --settle <s>             silence processed before each file (default 0.5 s)
//     --settlesong             with --songpos: song position runs through the settle too
//     --slotmix                apply the slot's dry / wet when mix < 0.999
//     --list                   print the parameters (index, name, value, text) and exit
//     --dump <file>            write the parameters ("index value" lines)
//
// Port of tools/fxrender.cpp.

use std::io::Write;
use std::path::Path;

use lynx_dsp::effects::MAX_EFFECT_PARAMS;
use lynx_effect_registry::{
    effect_name, format_effect_param, param_count, param_default, param_name,
};
use lynx_tools_e::bench::{atof, atoi};
use lynx_tools_e::effect_registry::{make_effect, make_effect_slot};
use lynx_tools_e::fxrender::{
    RenderOptions, read_wav, render_audio, resolve_effect_kind, value_for_text, write_wav,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "usage: fxrender <effect> [--rate hz] [--block n] [--set i=v] [--text i=value] [--list] in.wav out.wav ..."
        );
        std::process::exit(2);
    }

    let want = &args[1];
    // With --sub the <effect> argument is ignored and replaced by the substitute's effect.
    let has_sub = args[2..].iter().any(|a| a == "--sub");
    let Some(mut kind) = resolve_effect_kind(want).or_else(|| has_sub.then_some(lynx_core::song::mixer::EffectKind::Eq))
    else {
        eprintln!("unknown effect: {want}");
        std::process::exit(2);
    };

    let mut slot = make_effect_slot(kind);
    let mut opts = RenderOptions::default();
    let mut list = false;
    let mut dump = String::new();
    let mut files: Vec<String> = Vec::new();

    let mut i = 2usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--rate" && i + 1 < args.len() {
            i += 1;
            opts.rate = atof(&args[i]);
        } else if a == "--block" && i + 1 < args.len() {
            i += 1;
            opts.block = atoi(&args[i]).max(1) as usize;
        } else if a == "--songpos" && i + 1 < args.len() {
            i += 1;
            opts.song_pos = true;
            opts.song_offset = atof(&args[i]);
        } else if a == "--ticks" && i + 2 < args.len() {
            opts.tick_ppq = atof(&args[i + 1]);
            opts.tick_mode = atoi(&args[i + 2]);
            i += 2;
        } else if a == "--slotmix" {
            opts.slot_mix = true;
        } else if a == "--settlesong" {
            opts.settle_song = true;
        } else if a == "--settle" && i + 1 < args.len() {
            i += 1;
            opts.settle = atof(&args[i]);
        } else if a == "--list" {
            list = true;
        } else if a == "--dump" && i + 1 < args.len() {
            i += 1;
            dump = args[i].clone();
        } else if a == "--ff" && i + 2 < args.len() {
            eprintln!("--ff is unavailable: FabFilterStates is not a dependency of this crate");
            std::process::exit(2);
        } else if a == "--sub" && i + 2 < args.len() {
            let name = args[i + 1].clone();
            let state = std::fs::read(&args[i + 2]).unwrap_or_default();
            i += 2;
            let id = lynx_core_e::plugin_substitutes::PluginIdentity {
                format: lynx_core::song::ForeignPluginFormat::Vst3,
                name: name.clone(),
                state,
                ..Default::default()
            };
            let Some(entry) = lynx_core_e::plugin_substitutes::find_plugin_substitute(&id, false) else {
                eprintln!("no substitute for: {name}");
                std::process::exit(2);
            };
            let (sub_slot, n) = lynx_core_e::plugin_substitutes::make_substitute_slot(&entry, Some(&id));
            slot = sub_slot;
            kind = slot.kind;
            println!(
                "substitute {}, translated {n} parameters (state {} bytes)",
                effect_name(kind),
                id.state.len()
            );
        } else if (a == "--set" || a == "--text") && i + 1 < args.len() {
            i += 1;
            let s = &args[i];
            let Some(eq) = s.find('=') else {
                std::process::exit(2);
            };
            let p = atoi(&s[..eq]);
            if p < 0 || p as usize >= MAX_EFFECT_PARAMS {
                std::process::exit(2);
            }
            let pu = p as usize;
            let rhs = &s[eq + 1..];
            slot.params[pu] = if a == "--set" {
                atof(rhs) as f32
            } else {
                match value_for_text(kind, pu, rhs) {
                    Some(v) => v,
                    None => {
                        eprintln!("warning: no value of parameter {p} reads \"{rhs}\"");
                        0.0
                    }
                }
            };
        } else {
            files.push(args[i].clone());
        }
        i += 1;
    }

    let nparams = param_count(kind);
    if list {
        for p in 0..nparams {
            let name = param_name(kind, p).unwrap_or("");
            let text = format_effect_param(kind, p, slot.params[p], 120.0);
            println!("{p}\t{name}\t{:.6}\t{text}", slot.params[p]);
        }
        return;
    }

    if !dump.is_empty() {
        if let Ok(mut f) = std::fs::File::create(&dump) {
            for p in 0..nparams {
                let _ = writeln!(f, "{p} {}", slot.params[p]);
            }
        }
    }

    for p in 0..nparams {
        let def = param_default(kind, p).unwrap_or(0.0);
        if (slot.params[p] - def).abs() > 1e-6 {
            let name = param_name(kind, p).unwrap_or("");
            let text = format_effect_param(kind, p, slot.params[p], 120.0);
            println!("param {p} {name} = {:.6} ({text})", slot.params[p]);
        }
    }
    if slot.mix < 0.999 {
        println!(
            "slot mix {:.4}{}",
            slot.mix,
            if opts.slot_mix { "" } else { " (not applied: --slotmix)" }
        );
    }

    let mut f = 0usize;
    while f + 1 < files.len() {
        let Some(input) = read_wav(Path::new(&files[f])) else {
            eprintln!("cannot read {}", files[f]);
            std::process::exit(1);
        };
        let mut fx = match make_effect(&slot) {
            Ok(fx) => fx,
            Err(reason) => {
                eprintln!("cannot build {}: {reason}", effect_name(kind));
                std::process::exit(1);
            }
        };
        let (out, finite) = render_audio(fx.as_mut(), &slot, &input, &opts);
        if let Err(e) = write_wav(Path::new(&files[f + 1]), &out) {
            eprintln!("cannot write {}: {e}", files[f + 1]);
            std::process::exit(1);
        }
        println!(
            "processed {} samples -> {} latency={}{}",
            out.l.len(),
            files[f + 1],
            fx.latency_samples(),
            if finite { "" } else { " NON-FINITE" }
        );
        f += 2;
    }
}
