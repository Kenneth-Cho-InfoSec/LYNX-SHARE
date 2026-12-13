//! Port of `src/plugin/ExportCatalog.h`: LYNX's own engines that are built as VST3 / CLAP / LV2 plugins for other
//! hosts, from the one table `src/plugin/plugins.def`. The table is read at build time (read-only) and parsed here;
//! the engine kinds are `lynx-core`'s `EffectKind` / `InstrumentKind`.
//!
//! `instrumentChannel` in the C++ asks `LynxBanks` for the engine's first bank preset. The bank data is not in this
//! crate: [`Entry`] gives the plugin's name and engine kind, and the engine's defaults are the boundary.

use lynx_core::song::{EffectKind, InstrumentKind};
use std::sync::OnceLock;

const PLUGINS_DEF: &str = include_str!("../../../../src/plugin/plugins.def");

/// One entry of the plugin table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the plugin's name in the host
    pub name: String,
    pub instrument: bool,
    /// when an effect
    pub effect: Option<EffectKind>,
    /// when an instrument
    pub synth: Option<InstrumentKind>,
    pub clap_id: String,
    pub vst3_code: u32,
    pub category: String,
    /// 0 = not compiled, 1 = the CLAP only, 2 = the CLAP and its own VST3
    pub built: u8,
}

impl Entry {
    pub fn is_built(&self) -> bool {
        self.built != 0
    }
}

fn effect_kind(name: &str) -> Option<EffectKind> {
    use EffectKind::*;
    Some(match name {
        "eq" => Eq,
        "facetEq" => FacetEq,
        "apexLimiter" => ApexLimiter,
        "crestCompressor" => CrestCompressor,
        "prismMultiband" => PrismMultiband,
        "sentryGate" => SentryGate,
        "glowLeveler" => GlowLeveler,
        "hushDeEsser" => HushDeEsser,
        "ridgeStrip" => RidgeStrip,
        "kilnChannel" => KilnChannel,
        "fretChannel" => FretChannel,
        "shellChannel" => ShellChannel,
        "aether" => Aether,
        "ember" => Ember,
        "atrium" => Atrium,
        "epochVerb" => EpochVerb,
        "foilPlate" => FoilPlate,
        "nebula" => Nebula,
        "halo" => Halo,
        "horizon" => Horizon,
        "echoform" => Echoform,
        "spiralEcho" => SpiralEcho,
        "latticeMod" => LatticeMod,
        "orbit" => Orbit,
        "lynxTune" => LynxTune,
        "voiceShift" => VoiceShift,
        "geminiDoubler" => GeminiDoubler,
        "quellDenoiser" => QuellDenoiser,
        "strikeShaper" => StrikeShaper,
        "anvilBus" => AnvilBus,
        "corrode" => Corrode,
        "soundboard" => Soundboard,
        "platter" => Platter,
        "timeprism" => Timeprism,
        "harmonia" => Harmonia,
        "diptych" => Diptych,
        _ => return None,
    })
}

fn instrument_kind(name: &str) -> Option<InstrumentKind> {
    use InstrumentKind::*;
    Some(match name {
        "dx10" => Dx10,
        "lynxModel" => LynxModel,
        "tetra" => Tetra,
        "helix" => Helix,
        "braid" => Braid,
        "threeosc" => Threeosc,
        "simsynth" => Simsynth,
        "harmless" => Harmless,
        "plucked" => Plucked,
        "wavetraveller" => Wavetraveller,
        _ => return None,
    })
}

/// Splits a macro call's arguments at commas outside quotes.
fn arguments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            ',' if !quoted => {
                out.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_owned());
    }
    out
}

fn unquote(text: &str) -> &str {
    text.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(text)
}

/// Parses the `LYNX_PLUGIN (...)` lines of the table.
pub fn parse_catalog(text: &str) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if !line.starts_with("LYNX_PLUGIN") {
            continue;
        }
        let open = line.find('(').ok_or_else(|| format!("line {}: no (", number + 1))?;
        let close = line.rfind(')').ok_or_else(|| format!("line {}: no )", number + 1))?;
        if close <= open {
            return Err(format!("line {}: empty call", number + 1));
        }
        let args = arguments(&line[open + 1..close]);
        if args.len() != 8 {
            return Err(format!("line {}: {} fields", number + 1, args.len()));
        }
        let instrument = match args[1].as_str() {
            "0" => false,
            "1" => true,
            other => return Err(format!("line {}: instrument {other}", number + 1)),
        };
        let effect = effect_kind(&args[2]);
        let synth = instrument_kind(&args[3]);
        if instrument && synth.is_none() {
            return Err(format!("line {}: unknown instrument {}", number + 1, args[3]));
        }
        if !instrument && effect.is_none() {
            return Err(format!("line {}: unknown effect {}", number + 1, args[2]));
        }
        let code = args[5].trim_start_matches("0x");
        let vst3_code = u32::from_str_radix(code, 16).map_err(|_| format!("line {}: VST3 code {}", number + 1, args[5]))?;
        let built: u8 = args[7].parse().map_err(|_| format!("line {}: built {}", number + 1, args[7]))?;
        if built > 2 {
            return Err(format!("line {}: built {built}", number + 1));
        }
        out.push(Entry {
            name: unquote(&args[0]).to_owned(),
            instrument,
            effect: (!instrument).then_some(effect).flatten(),
            synth: instrument.then_some(synth).flatten(),
            clap_id: unquote(&args[4]).to_owned(),
            vst3_code,
            category: unquote(&args[6]).to_owned(),
            built,
        });
    }
    Ok(out)
}

/// The table, parsed once.
pub fn catalog() -> Result<&'static [Entry], String> {
    static CATALOG: OnceLock<Result<Vec<Entry>, String>> = OnceLock::new();
    match CATALOG.get_or_init(|| parse_catalog(PLUGINS_DEF)) {
        Ok(entries) => Ok(entries),
        Err(error) => Err(error.clone()),
    }
}

/// The entry at `index` (the C++ `catalog[index]`).
pub fn entry_at(index: usize) -> Option<&'static Entry> {
    catalog().ok()?.get(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses_with_unique_ids_and_known_kinds() {
        let entries = catalog().expect("plugins.def parses");
        assert_eq!(entries.len(), 45);
        assert!(entries.iter().all(|e| e.name.starts_with("LYNX ") && e.clap_id.starts_with("com.ka1-s.lynx.")));
        assert!(entries.iter().all(|e| (e.instrument && e.synth.is_some() && e.effect.is_none()) || (!e.instrument && e.effect.is_some())));
        let mut ids: Vec<&str> = entries.iter().map(|e| e.clap_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), entries.len());
        let mut codes: Vec<u32> = entries.iter().map(|e| e.vst3_code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), entries.len());
        assert!(entries.iter().all(|e| e.built <= 2));
        assert!(entries.iter().any(|e| e.built == 2));
        assert!(entries.iter().any(|e| e.built == 0));
    }

    #[test]
    fn named_entries() {
        let entries = catalog().unwrap();
        let eq = entries.iter().find(|e| e.name == "LYNX Facet EQ").unwrap();
        assert!(!eq.instrument && eq.effect == Some(EffectKind::FacetEq) && eq.built == 2);
        let fm = entries.iter().find(|e| e.name == "LYNX FM10").unwrap();
        assert!(fm.instrument && fm.synth == Some(InstrumentKind::Dx10));
        let model = entries.iter().find(|e| e.name == "LYNX Model").unwrap();
        assert!(model.instrument && model.synth == Some(InstrumentKind::LynxModel));
        assert_eq!(entry_at(0).map(|e| e.name.as_str()), Some("LYNX Facet EQ"));
        assert!(entry_at(10_000).is_none());
    }

    #[test]
    fn a_bad_line_names_its_error() {
        assert!(parse_catalog("// nothing\n").unwrap().is_empty());
        assert!(parse_catalog("LYNX_PLUGIN (\"X\", 0, nope, dx10, \"id\", 0x1, \"Fx\", 1)").unwrap_err().contains("unknown effect"));
        assert!(parse_catalog("LYNX_PLUGIN (\"X\", 1, eq, nope, \"id\", 0x1, \"Fx\", 1)").unwrap_err().contains("unknown instrument"));
        assert!(parse_catalog("LYNX_PLUGIN (\"X\", 0, eq)").unwrap_err().contains("3 fields"));
        assert!(parse_catalog("LYNX_PLUGIN (\"X\", 0, eq, dx10, \"id\", zz, \"Fx\", 1)").unwrap_err().contains("VST3 code"));
        assert!(parse_catalog("LYNX_PLUGIN (\"X\", 0, eq, dx10, \"id\", 0x1, \"Fx\", 3)").unwrap_err().contains("built"));
        // a comma inside a quoted name does not split the field
        let one = parse_catalog("LYNX_PLUGIN (\"LYNX A, B\", 0, eq, dx10, \"id\", 0x1, \"Fx|EQ\", 1)").unwrap();
        assert_eq!(one[0].name, "LYNX A, B");
    }
}
