// bankaudit: renders preset-bank candidates with the real engines and prints level / length /
// spectrum figures (tools/bankaudit.cpp).
// Usage: bankaudit <presets.txt> [wavdir]
//
// Port of tools/bankaudit.cpp on the bankaudit pure-logic module: presets parsing, note
// scheduling, figures, report lines and the WAV dump keep the C++ operation order. Kinds with
// an `Instrument` port render through it (fruitkick, drumaxx, drumsynth); kinds whose engine
// has no port yet (plucked, drumpad, sakura) are reported unavailable on stderr and counted
// bad, as fxrender reports --ff unavailable.

use std::io::Write;

use lynx_core::song::channel::InstrumentKind;
use lynx_dsp_f::drum_synth_live::DrumSynthInstrument;
use lynx_dsp_f::drumaxx::DrumaxxInstrument;
use lynx_dsp_f::fruit_kick::FruitKickInstrument;
use lynx_engine::rack_render::channel_gain;
use lynx_instruments::instrument::Instrument;
use lynx_pluginmodel::bankstates::channel_for;
use lynx_tools_e::bankaudit::{
    analyse, cannot_build_line, events_in_block, parse_notes, parse_presets, render_length_frames,
    report_line, wav_file_name, wav_trimmed_len, write_wav16, NoteEvent, PresetEntry,
};

const RATE: i32 = 48000;
const BLOCK: usize = 256;

/// The instrument for a built channel, where one is ported.
fn make_instrument(kind: InstrumentKind) -> Option<Box<dyn Instrument>> {
    match kind {
        InstrumentKind::Fruitkick => Some(Box::new(FruitKickInstrument::new())),
        InstrumentKind::Drumaxx => Some(Box::new(DrumaxxInstrument::new())),
        InstrumentKind::Drumsynth => Some(Box::new(DrumSynthInstrument::default())),
        _ => None,
    }
}

/// Renders one preset exactly as the C++ loop does: note events at block boundaries, the
/// channel gain on both sides, blocks of 256.
fn render(entry: &PresetEntry, inst: &mut dyn Instrument, gain: f32) -> (Vec<f32>, Vec<f32>) {
    let notes = parse_notes(&entry.notes_text);
    let total = render_length_frames(&notes, RATE);
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let mut pos = 0usize;
    while pos < total {
        let t0 = pos as f64 / RATE as f64;
        let t1 = (pos + BLOCK) as f64 / RATE as f64;
        for ev in events_in_block(&notes, t0, t1) {
            match ev {
                NoteEvent::On { key, vel } => inst.note_on(key, vel),
                NoteEvent::Off { key } => inst.note_off(key),
            }
        }
        let n = BLOCK.min(total - pos);
        inst.render(&mut l[pos..pos + n], &mut r[pos..pos + n], n, gain, gain);
        pos += BLOCK;
    }
    (l, r)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: bankaudit presets.txt [wavdir]");
        std::process::exit(2);
    }
    let wav_dir = args.get(1).cloned().unwrap_or_default();
    let text = std::fs::read_to_string(&args[0]).unwrap_or_default();
    let mut bad = 0;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for entry in parse_presets(&text) {
        let Some(def) = channel_for(&entry.kind, &entry.values, "") else {
            let _ = write!(out, "{}", cannot_build_line(&entry.name));
            bad += 1;
            continue;
        };
        let Some(mut inst) = make_instrument(def.instrument) else {
            eprintln!("{}: no render engine for this kind in this crate", entry.kind);
            bad += 1;
            continue;
        };
        inst.configure(&def, 120.0);
        inst.prepare(RATE as f64);
        let gain = channel_gain(def.volume);
        let (l, r) = render(&entry, inst.as_mut(), gain);
        let stats = analyse(&l, &r, RATE);
        let _ = write!(out, "{}", report_line(&entry.category, &entry.name, &stats, RATE));
        let _ = out.flush();
        if stats.problem {
            bad += 1;
        }
        if !wav_dir.is_empty() {
            let kept = wav_trimmed_len(l.len(), stats.last, RATE);
            let path = format!("{}/{}", wav_dir, wav_file_name(&entry.kind, &entry.name));
            let _ = std::fs::write(path, write_wav16(&l[..kept], &r[..kept], RATE));
        }
    }
    std::process::exit(if bad > 0 { 1 } else { 0 });
}
