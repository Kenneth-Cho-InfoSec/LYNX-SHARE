//! The shared generator list and factories for menus and control clients. Port of
//! `src/engine/GeneratorCatalog.{h,cpp}`'s data: the built-in generators (FL's menu order),
//! FL's own instrument engines, the VFX note processors and the scanned hosted plugins.
//! Labels are English data here; UI callers translate them. No UI components or plugin scanning.
//!
//! Boundary: what the C++ factories pull in from the app — the plugin host's scanned list
//! (supplied here as `PluginType`s), FL Studio preset files for the FL engines, the state
//! writers of the Envelope/Keyboard controllers, Fruity Dance/Video and the rack builders —
//! is the caller's. `make` builds the channel with its name and kind (and the state writers
//! that live in `lynx-core`: Dashboard surface, Voltage Controller, MIDI Out's channel).

use lynx_core::cowvector::CowVector;
use lynx_core::song::controlsurface::starter_controls;
use lynx_core::song::voltage;
use lynx_core::song::{ChannelDef, InstrumentKind};

/// A scanned hosted plugin type (the C++ `PluginDescription`s the host reports).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginType {
    /// The plugin's identifier string on this computer.
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub format: String,
    pub is_instrument: bool,
}

/// One entry of the generator list.
pub struct Entry {
    pub key: String,
    pub label: String,
    pub detail: String,
    /// 0 LYNX, 1 FL engines, 2 VFX, 3 scanned hosted plugins.
    pub folder: i32,
    pub make: Box<dyn Fn() -> Option<ChannelDef>>,
    pub section: i32,
    pub kind: InstrumentKind,
    pub available: bool,
    pub unavailable_reason: String,
    pub format: String,
    pub manufacturer: String,
}

impl Entry {
    fn new(key: String, label: String, detail: String, folder: i32, section: i32, kind: InstrumentKind, make: impl Fn() -> Option<ChannelDef> + 'static) -> Self {
        Self {
            key,
            label,
            detail,
            folder,
            make: Box::new(make),
            section,
            kind,
            available: true,
            unavailable_reason: String::new(),
            format: String::new(),
            manufacturer: String::new(),
        }
    }
}

fn channel(name: &str, kind: InstrumentKind) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = name.to_string();
    c.instrument = kind;
    c
}

/// FL's own instrument engines, in menu order: (name, kind, needs FL Studio).
/// From `core/NativeEngines.cpp`'s `instrumentEngines()` (the `own` engines play from LYNX's
/// own defaults; FL Keys starts from the user's FL preset).
pub const FL_ENGINES: &[(&str, InstrumentKind, bool)] = &[
    ("3x Osc", InstrumentKind::Threeosc, false),
    ("Sytrus", InstrumentKind::Sytrus, false),
    ("Harmor", InstrumentKind::Harmor, false),
    ("Harmless", InstrumentKind::Harmless, false),
    ("GMS", InstrumentKind::Gms, false),
    ("Morphine", InstrumentKind::Morphine, false),
    ("Ogun", InstrumentKind::Ogun, false),
    ("Autogun", InstrumentKind::Autogun, false),
    ("Toxic Biohazard", InstrumentKind::Toxic, false),
    ("PoiZone", InstrumentKind::Poizone, false),
    ("Sakura", InstrumentKind::Sakura, false),
    ("Kepler", InstrumentKind::Kepler, false),
    ("Kepler Exo", InstrumentKind::KeplerExo, false),
    ("Transistor Bass", InstrumentKind::Transistorbass, false),
    ("BooBass", InstrumentKind::Boobass, false),
    ("SimSynth", InstrumentKind::Simsynth, false),

    ("MiniSynth", InstrumentKind::Minisynth, false),
    ("Pocket SuperSaw", InstrumentKind::PocketSuperSaw, false),
    ("Tetra", InstrumentKind::Tetra, false),
    ("Helix", InstrumentKind::Helix, false),
    ("Braid", InstrumentKind::Braid, false),
    ("LYNX Model", InstrumentKind::LynxModel, false),
    ("Fruity DX10", InstrumentKind::Dx10, false),
    ("Plucked!", InstrumentKind::Plucked, false),
    ("Sawer", InstrumentKind::Sawer, false),
    ("BeepMap", InstrumentKind::Beepmap, false),
    ("FL Keys", InstrumentKind::Flkeys, true),
    ("FL Slayer", InstrumentKind::Slayer, false),
    ("Fruity Granulizer", InstrumentKind::Granulizer, false),
    ("Wave Traveller", InstrumentKind::Wavetraveller, false),
    ("Fruity Slicer", InstrumentKind::Fruityslicer, false),
    ("Slicex", InstrumentKind::Slicex, false),
    ("Drumaxx", InstrumentKind::Drumaxx, false),
    ("Fruity DrumSynth Live", InstrumentKind::Drumsynth, false),
    ("Drumpad", InstrumentKind::Drumpad, false),
    ("FPC", InstrumentKind::Fpc, false),
    ("DirectWave", InstrumentKind::Directwave, false),
    ("Fruit Kick", InstrumentKind::Fruitkick, false),
    ("BassDrum", InstrumentKind::Bassdrum, false),
];

/// FL's VFX note processors, in `vfx::allKinds` order (core/Vfx.h's `flName`).
pub const VFX_NAMES: &[&str] = &[
    "VFX Color Mapper",
    "VFX Envelope",
    "VFX Key Mapper",
    "VFX Keyboard Splitter",
    "VFX Level Scaler",
    "VFX Script",
    "VFX Sequencer",
];

fn push(out: &mut Vec<Entry>, english: &str, label: &str, detail: &str, folder: i32, section: i32, kind: InstrumentKind, make: Box<dyn Fn() -> Option<ChannelDef>>) {
    out.push(Entry::new(format!("lynx:gen:{english}"), label.to_string(), detail.to_string(), folder, section, kind, make));
}

/// The shared generator list. `plugins` is the host's scanned list (instruments only are
/// listed, in name order); `fl_available` answers whether an FL engine can start from this
/// PC's FL Studio installation; `midi_out_count` is how many MIDI Outs the song already has
/// (FL gives each new one the next MIDI channel, skipping drum channel 10).
pub fn entries(plugins: &[PluginType], fl_available: &dyn Fn(InstrumentKind) -> bool, midi_out_count: i32, with_unavailable: bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    // a built-in whose channel is `kind` with the English name
    macro_rules! built_in {
        ($english:expr, $section:expr, $kind:expr) => {{
            let name = $english.to_string();
            let kind = $kind;
            push(&mut out, $english, $english, "built-in", 0, $section, kind, Box::new(move || Some(channel(&name, kind))));
        }};
    }

    // the first block, FL's menu order (Kick ... Synth)
    built_in!("Kick", 0, InstrumentKind::Kick);
    built_in!("Snare", 0, InstrumentKind::Snare);
    built_in!("Hat", 0, InstrumentKind::Hat);
    built_in!("Clap", 0, InstrumentKind::Clap);
    built_in!("Synth", 0, InstrumentKind::Synth);

    // built-in controllers and tools (no sound of their own)
    built_in!("Envelope Controller", 1, InstrumentKind::Controller);
    built_in!("Keyboard Controller", 1, InstrumentKind::Controller);
    {
        let count = midi_out_count;
        push(&mut out, "MIDI Out", "MIDI Out", "built-in", 0, 1, InstrumentKind::MidiOut, Box::new(move || {
            let mut c = channel("MIDI Out", InstrumentKind::MidiOut);
            let settings = lynx_core::midicontrols::MidiOutSettings {
                channel: if count % 15 >= 9 { count % 15 + 1 } else { count % 15 },
                ..Default::default()
            };
            c.plugin_state = CowVector::from_vec(lynx_core::midicontrols::write_midi_out(&[], &settings));
            Some(c)
        }));
    }
    built_in!("Layer", 1, InstrumentKind::Layer);
    push(&mut out, "Dashboard", "Dashboard", "built-in", 0, 1, InstrumentKind::Dashboard, Box::new(|| {
        let mut c = channel("Dashboard", InstrumentKind::Dashboard);
        c.patcher.surface = starter_controls();
        Some(c)
    }));
    push(&mut out, "Voltage Controller", "Voltage Controller", "built-in", 0, 1, InstrumentKind::Voltage, Box::new(|| {
        let mut c = channel("Voltage Controller", InstrumentKind::Voltage);
        c.plugin_state = CowVector::from_vec(voltage::write(&voltage::Settings::default()));
        Some(c)
    }));
    built_in!("Fruity Dance", 1, InstrumentKind::Fruitydance);
    built_in!("Fruity Video Player", 1, InstrumentKind::Videoplayer);
    built_in!("Patcher", 2, InstrumentKind::Patcher);
    built_in!("Instrument Rack", 2, InstrumentKind::Patcher);
    built_in!("Drum Rack", 2, InstrumentKind::Patcher);
    built_in!("MIDI Effect Rack", 2, InstrumentKind::Patcher);
    built_in!("LYNX Soundfont", 2, InstrumentKind::Soundfont);

    // FL's own instrument engines
    for (name, kind, needs_fl) in FL_ENGINES {
        let available = !*needs_fl || fl_available(*kind);
        if available || with_unavailable {
            let name = name.to_string();
            let kind = *kind;
            let mut entry = Entry::new(format!("lynx:gen:{name}"), name.clone(), "built-in FL engine".to_string(), 1, 1, kind, move || Some(channel(&name, kind)));
            entry.available = available;
            if !available {
                entry.unavailable_reason = "Requires a usable FL Studio installation and preset".to_string();
            }
            out.push(entry);
        }
    }

    // FL's VFX note processors
    for name in VFX_NAMES {
        let name = name.to_string();
        push(&mut out, &name.clone(), &name.clone(), "built-in", 2, 1, InstrumentKind::Vfx, Box::new(move || Some(channel(&name, InstrumentKind::Vfx))));
    }

    // the scanned hosted plugins (instruments, in name order)
    let mut types: Vec<&PluginType> = plugins.iter().filter(|t| t.is_instrument).collect();
    types.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for t in types {
        let (id, name, manufacturer, format) = (t.id.clone(), t.name.clone(), t.manufacturer.clone(), t.format.clone());
        let mut entry = Entry::new(
            id.clone(),
            name.clone(),
            format!("{manufacturer} \u{b7} {format}"),
            3,
            1,
            InstrumentKind::Plugin,
            move || {
                let mut c = channel(&name, InstrumentKind::Plugin);
                c.plugin.id = id.clone();
                c.plugin.name = name.clone();
                Some(c)
            },
        );
        entry.format = format;
        entry.manufacturer = manufacturer;
        out.push(entry);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, instrument: bool) -> PluginType {
        PluginType { id: format!("VST3-{name}"), name: name.to_string(), manufacturer: "Acme".to_string(), format: "VST3".to_string(), is_instrument: instrument }
    }

    #[test]
    fn builtins_come_first_in_fl_order() {
        let list = entries(&[], &|_| true, 0, false);
        let names: Vec<&str> = list.iter().map(|e| e.label.as_str()).take(5).collect();
        assert_eq!(names, ["Kick", "Snare", "Hat", "Clap", "Synth"]);
        assert!(list.iter().all(|e| e.section == 0 || e.section == 1 || e.section == 2));
        assert!(list.iter().take(5).all(|e| e.folder == 0 && e.section == 0));
        let kick = (list[0].make)().unwrap();
        assert_eq!((kick.name.as_str(), kick.instrument), ("Kick", InstrumentKind::Kick));
        assert_eq!(list[0].key, "lynx:gen:Kick");
    }

    #[test]
    fn midi_out_takes_the_next_channel_skipping_ten() {
        for (count, want) in [(0, 0), (8, 8), (9, 10), (10, 11), (14, 15), (15, 0)] {
            let list = entries(&[], &|_| true, count, false);
            let entry = list.iter().find(|e| e.label == "MIDI Out").unwrap();
            let c = (entry.make)().unwrap();
            let parsed = lynx_core::midicontrols::parse_midi_out(c.plugin_state.vec());
            assert_eq!(parsed.channel, want, "count {count}");
        }
    }

    #[test]
    fn dashboard_and_voltage_start_from_their_defaults() {
        let list = entries(&[], &|_| true, 0, false);
        let dash = (list.iter().find(|e| e.label == "Dashboard").unwrap().make)().unwrap();
        assert_eq!(dash.patcher.surface.len(), 2);
        let voltage_c = (list.iter().find(|e| e.label == "Voltage Controller").unwrap().make)().unwrap();
        assert!(!voltage_c.plugin_state.is_empty());
        assert_eq!(voltage::parse(voltage_c.plugin_state.vec()).unwrap().params[0], 32768);
    }

    #[test]
    fn fl_engines_respect_availability() {
        // FL Keys needs FL Studio: hidden without it unless asked, flagged when shown
        let list = entries(&[], &|_| false, 0, false);
        assert!(!list.iter().any(|e| e.label == "FL Keys"));
        assert!(list.iter().any(|e| e.label == "3x Osc" && e.folder == 1 && e.available));

        let list = entries(&[], &|_| false, 0, true);
        let flkeys = list.iter().find(|e| e.label == "FL Keys").unwrap();
        assert!(!flkeys.available);
        assert!(flkeys.unavailable_reason.contains("FL Studio"));
        assert_eq!(flkeys.detail, "built-in FL engine");

        // VFX entries are folder 2, kind Vfx
        let vfx: Vec<_> = list.iter().filter(|e| e.folder == 2).collect();
        assert_eq!(vfx.len(), VFX_NAMES.len());
        assert!(vfx.iter().all(|e| e.kind == InstrumentKind::Vfx));
        assert_eq!((vfx[0].make)().unwrap().name, "VFX Color Mapper");
    }

    #[test]
    fn hosted_plugins_are_sorted_instruments_only() {
        let plugins = vec![plugin("zeta", true), plugin("Alpha", true), plugin("FX Only", false)];
        let list = entries(&plugins, &|_| true, 0, false);
        let hosted: Vec<&str> = list.iter().filter(|e| e.folder == 3).map(|e| e.label.as_str()).collect();
        assert_eq!(hosted, ["Alpha", "zeta"]);
        let alpha = list.iter().find(|e| e.label == "Alpha").unwrap();
        assert_eq!(alpha.format, "VST3");
        assert_eq!(alpha.manufacturer, "Acme");
        assert!(alpha.detail.contains("Acme"));
        let c = (alpha.make)().unwrap();
        assert_eq!((c.instrument, c.plugin.id.as_str(), c.plugin.name.as_str()), (InstrumentKind::Plugin, "VST3-Alpha", "Alpha"));
    }
}
