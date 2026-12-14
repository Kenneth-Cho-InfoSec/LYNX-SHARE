//! Port of `src/engine/GeneratorCatalog.{h,cpp}`: the shared generator list for menus and control
//! clients. FL's menu order, folders and sections are ported exactly; the factories that build a
//! `ChannelDef` for FL's engines / VFX / soundfont live in their own crates and enter through
//! [`NativeSource`] / [`PluginSource`] (the C++ calls them directly). Hosted-plugin entries are
//! sorted case-insensitively by name, as in the C++.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::Song;

/// One menu entry (`generators::Entry`).
pub struct Entry {
    pub key: String,
    pub label: String,
    pub detail: String,
    pub folder: i32, // 0 LYNX, 1 FL engines, 2 VFX, 3 scanned hosted plugins
    pub section: i32,
    pub kind: InstrumentKind,
    pub available: bool,
    pub unavailable_reason: String,
    pub format: String,
    pub manufacturer: String,
    /// Builds the channel (`make` in the C++; `None` = the factory declined).
    pub make: Box<dyn Fn(&Song) -> Option<ChannelDef>>,
}

/// FL's own instrument engines (`natives::instrumentEngines`) and VFX kinds (`vfx::allKinds`).
pub trait NativeSource {
    fn fl_engines(&self) -> Vec<(String, InstrumentKind, bool)>; // (name, kind, available)
    fn vfx_kinds(&self) -> Vec<String>; // FL names
    fn make_native(&self, kind: &InstrumentKind, name: &str) -> Option<ChannelDef>;
    fn make_vfx(&self, name: &str) -> Option<ChannelDef>;
    fn make_soundfont(&self) -> Option<ChannelDef>;
}

/// The scanned plugin list (`PluginHost::getKnownPlugins`): instruments only are offered.
pub trait PluginSource {
    fn plugins(&self) -> Vec<ScannedPlugin>;
}

#[derive(Clone, Debug, Default)]
pub struct ScannedPlugin {
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub format: String,
    pub is_instrument: bool,
}

fn plain(name: &str, kind: InstrumentKind) -> Box<dyn Fn(&Song) -> Option<ChannelDef>> {
    let name = name.to_string();
    Box::new(move |_song| Some(ChannelDef { name: name.clone(), instrument: kind, ..Default::default() }))
}

/// The next MIDI Out channel: FL gives each new one the next channel, skipping drum channel 10
/// (index 9). Ported formula from the C++.
pub fn next_midi_out_channel(existing_midi_outs: usize) -> i32 {
    let c = (existing_midi_outs % 15) as i32;
    if c >= 9 { c + 1 } else { c }
}

/// `generators::entries(engine, withUnavailable)`.
pub fn entries(song: &Song, natives: &'static dyn NativeSource, plugins: &dyn PluginSource, with_unavailable: bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    macro_rules! add {
        ($key:expr, $label:expr, $detail:expr, $folder:expr, $section:expr, $kind:expr, $make:expr) => {{
            out.push(Entry {
                key: format!("lynx:gen:{}", $key),
                label: $label.to_string(),
                detail: $detail.to_string(),
                folder: $folder,
                section: $section,
                kind: $kind,
                available: true,
                unavailable_reason: String::new(),
                format: String::new(),
                manufacturer: String::new(),
                make: $make,
            });
        }};
    }

    // the first block, FL's menu order (Kick … Synth)
    for (name, kind) in [("Kick", InstrumentKind::Kick), ("Snare", InstrumentKind::Snare), ("Hat", InstrumentKind::Hat), ("Clap", InstrumentKind::Clap), ("Synth", InstrumentKind::Synth)] {
        add!(name.to_string(), name, "built-in", 0, 0, kind, plain(name, kind));
    }

    // built-in controllers and tools: no sound of their own
    add!("Envelope Controller".to_string(), "Envelope Controller", "built-in", 0, 1, InstrumentKind::Controller, plain("Envelope Controller", InstrumentKind::Controller));
    add!("Keyboard Controller".to_string(), "Keyboard Controller", "built-in", 0, 1, InstrumentKind::Controller, plain("Keyboard Controller", InstrumentKind::Controller));
    add!("MIDI Out".to_string(), "MIDI Out", "built-in", 0, 1, InstrumentKind::MidiOut, Box::new(|s: &Song| {
        let count = s.channels.iter().filter(|c| c.instrument == InstrumentKind::MidiOut).count();
        let mut c = ChannelDef { name: "MIDI Out".into(), instrument: InstrumentKind::MidiOut, ..Default::default() };
        let mut st = lynx_core::midiout::State::new();
        st.channel = next_midi_out_channel(count);
        c.plugin_state = lynx_core::cowvector::CowVector::from_vec(lynx_core::midiout::write(&st));
        Some(c)
    }));
    add!("Layer".to_string(), "Layer", "built-in", 0, 1, InstrumentKind::Layer, plain("Layer", InstrumentKind::Layer));
    add!("Dashboard".to_string(), "Dashboard", "built-in", 0, 1, InstrumentKind::Dashboard, Box::new(|_s| {
        let mut c = ChannelDef { name: "Dashboard".into(), instrument: InstrumentKind::Dashboard, ..Default::default() };
        c.patcher.surface = lynx_core::song::controlsurface::starter_controls();
        Some(c)
    }));
    add!("Voltage Controller".to_string(), "Voltage Controller", "built-in", 0, 1, InstrumentKind::Voltage, Box::new(|_s| {
        let mut c = ChannelDef { name: "Voltage Controller".into(), instrument: InstrumentKind::Voltage, ..Default::default() };
        c.plugin_state = lynx_core::cowvector::CowVector::from_vec(lynx_core::song::voltage::write(&lynx_core::song::voltage::Settings::default()));
        Some(c)
    }));
    add!("Fruity Dance".to_string(), "Fruity Dance", "built-in", 0, 1, InstrumentKind::Fruitydance, plain("Fruity Dance", InstrumentKind::Fruitydance));
    add!("Fruity Video Player".to_string(), "Fruity Video Player", "built-in", 0, 1, InstrumentKind::Videoplayer, plain("Fruity Video Player", InstrumentKind::Videoplayer));
    add!("Patcher".to_string(), "Patcher", "built-in", 0, 2, InstrumentKind::Patcher, plain("Patcher", InstrumentKind::Patcher));
    add!("Instrument Rack".to_string(), "Instrument Rack", "built-in", 0, 2, InstrumentKind::Patcher, plain("Instrument Rack", InstrumentKind::Patcher));
    add!("Drum Rack".to_string(), "Drum Rack", "built-in", 0, 2, InstrumentKind::Patcher, plain("Drum Rack", InstrumentKind::Patcher));
    add!("MIDI Effect Rack".to_string(), "MIDI Effect Rack", "built-in", 0, 2, InstrumentKind::Patcher, plain("MIDI Effect Rack", InstrumentKind::Patcher));
    {
        let make = {
            let natives: &dyn NativeSource = natives;
            move |_s: &Song| natives.make_soundfont()
        };
        add!("LYNX Soundfont".to_string(), "LYNX Soundfont", "built-in", 0, 2, InstrumentKind::Soundfont, Box::new(make));
    }

    // FL's own instrument engines
    for (name, kind, available) in natives.fl_engines() {
        if available || with_unavailable {
            let maker_name = name.clone();
            let make = {
                let natives: &dyn NativeSource = natives;
                move |_s: &Song| natives.make_native(&kind, &maker_name)
            };
            add!(name.clone(), &name, "built-in FL engine", 1, 1, kind, Box::new(make));
            let e = out.last_mut().unwrap();
            e.available = available;
            if !available {
                e.unavailable_reason = "Requires a usable FL Studio installation and preset".into();
            }
            e.folder = 1;
        }
    }

    // FL's VFX note processors
    for name in natives.vfx_kinds() {
        let maker_name = name.clone();
        let make = {
            let natives: &dyn NativeSource = natives;
            move |_s: &Song| natives.make_vfx(&maker_name)
        };
        add!(name.clone(), &name, "built-in", 2, 1, InstrumentKind::Vfx, Box::new(make));
    }

    // scanned hosted plugins, instruments only, sorted by name ignoring case
    let mut types = plugins.plugins();
    types.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for t in types.into_iter().filter(|t| t.is_instrument) {
        let detail = format!("{} · {}", t.manufacturer, t.format);
        let (id, name, format, manufacturer) = (t.id.clone(), t.name.clone(), t.format.clone(), t.manufacturer.clone());
        let make = Box::new(move |_s: &Song| {
            let mut c = ChannelDef { name: name.clone(), instrument: InstrumentKind::Plugin, ..Default::default() };
            c.plugin.id = id.clone();
            c.plugin.name = name.clone();
            Some(c)
        });
        out.push(Entry {
            key: t.id,
            label: t.name,
            detail,
            folder: 3,
            section: 1,
            kind: InstrumentKind::Plugin,
            available: true,
            unavailable_reason: String::new(),
            format,
            manufacturer,
            make,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Natives;
    impl NativeSource for Natives {
        fn fl_engines(&self) -> Vec<(String, InstrumentKind, bool)> {
            vec![("Fruity Keys".into(), InstrumentKind::Flkeys, true), ("Sytrus".into(), InstrumentKind::Sytrus, false)]
        }
        fn vfx_kinds(&self) -> Vec<String> {
            vec!["VFX Key Mapper".into()]
        }
        fn make_native(&self, kind: &InstrumentKind, name: &str) -> Option<ChannelDef> {
            Some(ChannelDef { name: name.into(), instrument: *kind, ..Default::default() })
        }
        fn make_vfx(&self, name: &str) -> Option<ChannelDef> {
            Some(ChannelDef { name: name.into(), instrument: InstrumentKind::Vfx, ..Default::default() })
        }
        fn make_soundfont(&self) -> Option<ChannelDef> {
            Some(ChannelDef { name: "LYNX Soundfont".into(), instrument: InstrumentKind::Soundfont, ..Default::default() })
        }
    }
    struct Plugins;
    impl PluginSource for Plugins {
        fn plugins(&self) -> Vec<ScannedPlugin> {
            vec![
                ScannedPlugin { id: "VST3|b|Zebra".into(), name: "zebra".into(), manufacturer: "u-he".into(), format: "VST3".into(), is_instrument: true },
                ScannedPlugin { id: "VST3|a|EQ".into(), name: "Alpha EQ".into(), manufacturer: "X".into(), format: "VST3".into(), is_instrument: false },
                ScannedPlugin { id: "CLAP|c|Vital".into(), name: "Vital".into(), manufacturer: "Vital Audio".into(), format: "CLAP".into(), is_instrument: true },
            ]
        }
    }

    #[test]
    fn menu_order_folders_and_midi_out_channels() {
        let song = Song::default();
        let es = entries(&song, &Natives, &Plugins, false);
        let labels: Vec<&str> = es.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(&labels[..5], &["Kick", "Snare", "Hat", "Clap", "Synth"]);
        assert!(es.iter().take(5).all(|e| e.folder == 0 && e.section == 0));
        assert!(!labels.contains(&"Sytrus")); // unavailable without the flag
        let with = entries(&song, &Natives, &Plugins, true);
        let sytrus = with.iter().find(|e| e.label == "Sytrus").unwrap();
        assert!(!sytrus.available && sytrus.folder == 1);
        assert!(sytrus.unavailable_reason.contains("FL Studio"));
        // hosted instruments sorted by name; the EQ (effect) is out
        let tail: Vec<&str> = es.iter().filter(|e| e.folder == 3).map(|e| e.label.as_str()).collect();
        assert_eq!(tail, ["Vital", "zebra"]);
        assert_eq!(es.iter().find(|e| e.label == "Vital").unwrap().detail, "Vital Audio · CLAP");
        assert!(es.iter().any(|e| e.label == "VFX Key Mapper" && e.folder == 2));
        // MIDI Out channel formula: skip index 9 (drum channel 10), wrap at 15
        assert_eq!(next_midi_out_channel(0), 0);
        assert_eq!(next_midi_out_channel(9), 10);
        assert_eq!(next_midi_out_channel(14), 15);
        assert_eq!(next_midi_out_channel(15), 0);
        let midi = es.iter().find(|e| e.label == "MIDI Out").unwrap();
        let c = (midi.make)(&song).unwrap();
        assert_eq!(c.instrument, InstrumentKind::MidiOut);
        // factories build channels
        let kick = (es[0].make)(&song).unwrap();
        assert_eq!((kick.name.as_str(), kick.instrument), ("Kick", InstrumentKind::Kick));
        let vital = es.iter().find(|e| e.label == "Vital").unwrap();
        let vc = (vital.make)(&song).unwrap();
        assert_eq!(vc.plugin.id, "CLAP|c|Vital");
    }
}
