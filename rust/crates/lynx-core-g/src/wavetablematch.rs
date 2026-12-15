//! Live's wavetable names → the closest LYNX (Helix) table. Port of the name-matching model of
//! `core/WavetableTables.cpp` (`matchLiveTable` / `liveTableFor`, data in `core/WavetableMatch.inc`).
//!
//! Only names are mapped: no table data of another product is used. The table registry and the wavetable engine stay
//! in a dsp crate (see `PORTING.md`); this module is the pure name model.

// Live table name → LYNX table (round 190ja; written by /mnt/e/lynx-work/wavetable190ja/ana/match.py: Live's rendered
// output of each table at positions 0 / 0.5 / 1 against every LYNX table's partials, mean band difference; a table of
// the same category wins ties by 1 dB). Only names: no table data of Live's is used. REA_rodada190ja §4.

const PAIRS: &[(&str, &str)] = &[
("5th Brutal", "Analog Square"),
("Basic Shapes", "Shapes"),
("Beating 1", "Octave Saws"),
("Beating 2", "Pink Noise"),
("Beating 3", "Octave Saws"),
("Beating 4", "Pink Noise"),
("Beating 5", "Pink Noise"),
("FM Feedback", "Closing Saw"),
("FM Fold", "Resonant Saw"),
("FM Harmonics", "Acid Square"),
("Galactica", "Bowed"),
("Harmonic Series", "Odd Ladder"),
("No Primes", "Highpass Saw"),
("Primes", "Highpass Saw"),
("Pulse Dual", "Stepped Saw"),
("Pulse PW", "Saw Width"),
("Quad Saw", "Saw Width"),
("Saw Dual 1", "Octave Saws"),
("Saw Dual 2", "Octave Saws"),
("Saw Dual 3", "Saw Width"),
("Saw Harmonics", "Saw Width"),
("Saw PW Bass", "Saw Width"),
("Saw PW Detune", "Octave Saws"),
("Sub 1", "Lowpass Saw"),
("Sub 2", "Feedback FM"),
("Sub 3", "Resonant Saw"),
("Sync Additive", "Twin Saw"),
("Sync Digital", "Saw Width"),
("White Noise", "White Noise"),
("Amber", "Struck String"),
("Aureolin", "Octave Saws"),
("Beige", "Moss"),
("Charcoal", "Square Stack"),
("Cobalt", "Saw Pulse Mix"),
("Copper", "Octave Saws"),
("Graphite", "White Noise"),
("Olive", "Moss"),
("Pearl", "Pink Noise"),
("Ruby", "Ember"),
("Rust", "Comb Sweep"),
("Sapphire", "Moss"),
("Slate", "Stepped Saw"),
("Squash", "FM Ratio Two"),
("Violet", "Closing Resonance"),
("Bit Ring", "Pink Noise"),
("Bitkart", "Struck String"),
("Bitten Filter", "Brown Noise"),
("Bitten Sync", "Saw Width"),
("Dubstep Organ", "Closing Resonance"),
("Kicked", "Twin Formants"),
("Menace", "Phase Steps"),
("Noise Manipulator", "Pink Noise"),
("Octa Phase", "Saw Width"),
("Plastic Shimmer", "Lowpass Saw"),
("Ring Mod", "Phase Steps"),
("Ripped Sync", "Highpass Saw"),
("Transformations", "Closing Resonance"),
("Verbed", "Twin Formants"),
("Void", "Formant Sweep"),
("Xmod Drive", "Pink Noise"),
("Brutal Metal", "Pink Noise"),
("Clipped Sweep", "Pink Noise"),
("DP Fold", "Bowed"),
("Freak", "Analog Saw"),
("JN60 Bitter", "Pink Noise"),
("Malice", "Pink Noise"),
("Phased", "Bowed"),
("Westcost Fold", "Pink Noise"),
("Wow", "Saw Width"),
("Acid Pulse", "Closing Saw"),
("Acid Saw", "Closing Resonance"),
("Bit Sweep", "Comb Sweep"),
("Dark Throaty", "Closing Resonance"),
("Frequency FM", "Analog Saw"),
("JUP Sweep", "Closing Resonance"),
("Modern Sweep 1", "Closing Resonance"),
("Modern Sweep 2", "Octave Saws"),
("Nasal", "Comb Sweep"),
("Super Phased", "Comb Sweep"),
("Sweep 1", "Closing Resonance"),
("Sweep 2", "Closing Resonance"),
("Sweep 3", "Closing Resonance"),
("Sweep 4", "Moss"),
("AEIOU", "Twin Formants"),
("AhOhOoh", "Closing Resonance"),
("Aligned Form", "Highpass Saw"),
("Crispy Form", "Formant Sweep"),
("Digital Ah", "Breathy Vowels"),
("FOF", "Twin Formants"),
("Gremlin", "Pink Noise"),
("Harsh Vowel", "White Noise"),
("Real Voice", "Bowed"),
("Riser", "White Noise"),
("Sparkle Form", "Pink Noise"),
("Stepped Vowels", "Beat Pair"),
("Tuvan", "Moss"),
("Unaligned Form", "Breathy Vowels"),
("VOSM", "Breathy Vowels"),
("Voice Harmonics", "Plucked"),
("Yahie", "White Noise"),
("Biharmonic Steps", "Ring"),
("Buzz Bell", "Moss"),
("Crispy Sines", "Struck String"),
("Crystal Shifter", "Highpass Saw"),
("Shrinking Saws", "Brown Noise"),
("Sines 1", "Sine Steps"),
("Sines 2", "Harmonic Blocks"),
("Sines 3", "Ah Oh Oo"),
("Sines 4", "Spectral Sweep"),
("Sines 5", "Sine Steps"),
("Sines Bunch", "Bright Noise"),
("Spectral 1", "Harmonic Ladder"),
("Spectral 2", "Sine Steps"),
("Spectral 3", "Sine Steps"),
("Squarrely", "Saw Width"),
("Strong Seventh", "Closing Saw"),
("Synced Sines", "Ring"),
("Transistor Saw", "Octave Saws"),
("Transistor Square", "Octave Saws"),
("Vocal Sines", "Beat Pair"),
("Afrobeat", "Beat Pair"),
("Beauty Vox", "Formant Sweep"),
("Bell", "Highpass Saw"),
("Digi Piano", "Beat Pair"),
("Finger Off", "Fold Saw"),
("Harmonica", "Struck String"),
("Jazz Buzz", "Closing Resonance"),
("Marimba", "Vowels High"),
("Nylon Bass", "Vowels High"),
("Nylon Guitar", "Beat Pair"),
("Oboe", "Drawbars"),
("Organ", "Moss"),
("Piano", "Breathy Vowels"),
("Sarod", "Moss"),
("Sitar", "Closing Resonance"),
("Strings 1", "Brass"),
("Strings 2", "Struck String"),
("Strings 3", "Beat Pair"),
("Trombone", "Drawbars"),
("Applause", "Pink Noise"),
("Bad Bits", "Pink Noise"),
("Bitter", "Pink Noise"),
("Broken Filter", "Crackle"),
("Brown Noise", "Beat Pair"),
("Crash", "Pink Noise"),
("Dizzy", "Closing Resonance"),
("Formula 1", "Bowed"),
("HP Noise", "Crackle"),
("Helicopter", "Twin Formants"),
("Junk 1", "Bowed"),
("Junk 2", "Brown Noise"),
("Modulated Kodiak", "Pink Noise"),
("Pink Noise", "Pink Noise"),
("Pouring Rain", "Pink Noise"),
("Radio 1", "Pink Noise"),
("Radio 2", "Pink Noise"),
("Redux Noise", "Pink Noise"),
("Swepdustry", "White Noise"),
("Swept Noise", "White Noise"),
("Vintage Noise", "White Noise"),
("Vinyl Dirt Constant", "White Noise"),
("Vinyl Dirt Soft", "Crackle"),
("Echoes", "Shrinking Saw"),
("Harmonics 1", "Acid Square"),
("Harmonics 2", "Odd Sines"),
("Harmonics 3", "Struck String"),
("Harmonics 4", "Formant Sweep"),
("Percusive Organ", "Shrinking Saw"),
("Polated", "Bandpass Saw"),
("Resonant 1", "Formant Sweep"),
("Resonant 2", "Formant Sweep"),
("Robotic", "Cross Mod"),
("Sweep Pulse", "Lowpass Square"),
("Sweep Random", "Formant Sweep"),
("Sweep Saw 1", "Phase Bend"),
("Sweep Saw 2", "Phase Bend"),
("Wind Synth", "Twin Formants"),
("BS Sync", "Bowed"),
("Brds Dual Saw", "Analog Saw"),
("JN6 Double Saws", "Bowed"),
("JUN Square Stack", "Moss"),
("JUP Double Pulse", "Detuned Pair"),
("JUP SawPulse", "Analog Saw"),
("JX10 Sync", "Analog Saw"),
("Logue Saw Dist", "Analog Saw"),
("Logue Saw", "Analog Saw"),
("MG Memo", "Analog Saw"),
("Minifilter", "Moss"),
("Miniwaves", "Struck String"),
("OB6 Shapes", "Saw Pulse Mix"),
("Sloppy Saw", "Plucked"),
("Sloppy Square", "Clip"),
("Sub3 Shapes", "Resonant Saw"),
("Sys8 Comb", "Comb Sweep"),
];
/// The result of matching a Live table name: the LYNX table's name and the hint the UI shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableMatch {
    pub table: &'static str,
    pub hint: String,
}

/// The LYNX table for each Live table name (the browser's categories), by the table registry's order.
pub fn live_table_for(lynx_name: &str) -> &'static str {
    for p in PAIRS {
        if p.1 == lynx_name {
            return p.0;
        }
    }
    "Basic Shapes"
}

/// The closest LYNX table for a Live table name; names not in the list fall back on keywords.
pub fn match_live_table(live_name: &str) -> TableMatch {
    for p in PAIRS {
        if p.0 == live_name {
            return TableMatch {
                table: p.1,
                hint: format!("Live's \"{}\" -> LYNX table \"{}\" (LYNX's own table; its frames differ)", p.0, p.1),
            };
        }
    }
    let has = |k: &str| live_name.contains(k);
    let mut pick = "Shapes";
    if has("Noise") || has("Rain") || has("Vinyl") || has("Junk") {
        pick = "Pink Noise";
    } else if has("Sync") {
        pick = "Sync Sweep";
    } else if has("FM") {
        pick = "FM Sweep";
    } else if has("Fold") {
        pick = "Fold";
    } else if has("Vowel") || has("Form") || has("Vox") || has("Voice") {
        pick = "Vowels";
    } else if has("Sine") {
        pick = "Sine Steps";
    } else if has("Pulse") || has("Square") {
        pick = "Pulse Width";
    } else if has("Saw") {
        pick = "Analog Saw";
    } else if has("Harmonic") {
        pick = "Harmonic Ladder";
    } else if has("Sweep") {
        pick = "Lowpass Saw";
    }
    if live_name.is_empty() {
        return TableMatch { table: "Shapes", hint: String::new() };
    }
    TableMatch {
        table: pick,
        hint: format!("Live's \"{live_name}\" -> LYNX table \"{pick}\" (by name; LYNX's own table, it sounds different)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_and_fall_back() {
        assert_eq!(PAIRS.len(), 194);
        let m = match_live_table("5th Brutal");
        assert_eq!(m.table, "Analog Square");
        assert!(m.hint.contains("5th Brutal"));
        // a LYNX table's first Live name is found back
        assert_eq!(live_table_for("Analog Square"), "5th Brutal");
        assert_eq!(live_table_for("no such table"), "Basic Shapes");
        // unknown names fall back on keywords
        assert_eq!(match_live_table("Crazy Sync Thing").table, "Sync Sweep");
        assert_eq!(match_live_table("Vowel Pad").table, "Vowels");
        assert_eq!(match_live_table("Square Wave").table, "Pulse Width");
        assert_eq!(match_live_table("").table, "Shapes");
        assert!(match_live_table("").hint.is_empty());
    }

    #[test]
    fn every_pair_round_trips() {
        // The C++ walks `pairs` in order for both directions.
        for p in PAIRS {
            assert_eq!(match_live_table(p.0).table, p.1, "{}", p.0);
        }
        for p in PAIRS {
            let first = PAIRS.iter().find(|q| q.1 == p.1).unwrap().0;
            assert_eq!(live_table_for(p.1), first, "{}", p.1);
        }
    }

    #[test]
    fn repeated_lynx_names_take_the_first_live_name() {
        // "Pink Noise" appears many times; the C++ returns the first pair in table order.
        assert_eq!(live_table_for("Pink Noise"), "Beating 2");
        assert_eq!(live_table_for("Saw Width"), "Pulse PW");
        assert_eq!(live_table_for("Octave Saws"), "Beating 1");
    }

    #[test]
    fn hints_match_the_cpp_text() {
        let m = match_live_table("5th Brutal");
        assert_eq!(m.hint, "Live's \"5th Brutal\" -> LYNX table \"Analog Square\" (LYNX's own table; its frames differ)");
        let m = match_live_table("Crazy Sync Thing");
        assert_eq!(m.table, "Sync Sweep");
        assert_eq!(m.hint, "Live's \"Crazy Sync Thing\" -> LYNX table \"Sync Sweep\" (by name; LYNX's own table, it sounds different)");
    }

    #[test]
    fn keyword_order_follows_the_cpp_chain() {
        // Each branch is an `else if`: the earlier keyword wins.
        assert_eq!(match_live_table("Noise Sync FM Fold").table, "Pink Noise");
        assert_eq!(match_live_table("Sync FM Fold").table, "Sync Sweep");
        assert_eq!(match_live_table("FM Fold Vowel").table, "FM Sweep");
        assert_eq!(match_live_table("Fold Vowel Sine").table, "Fold");
        assert_eq!(match_live_table("Vowel Sine Pulse").table, "Vowels");
        assert_eq!(match_live_table("Sine Pulse Saw").table, "Sine Steps");
        assert_eq!(match_live_table("Pulse Saw Harmonic").table, "Pulse Width");
        assert_eq!(match_live_table("Saw Harmonic Sweep").table, "Analog Saw");
        assert_eq!(match_live_table("Harmonic Sweep").table, "Harmonic Ladder");
        assert_eq!(match_live_table("Sweep").table, "Lowpass Saw");
        // "Rain", "Vinyl" and "Junk" are noise words too.
        assert_eq!(match_live_table("Rain").table, "Pink Noise");
        assert_eq!(match_live_table("Vinyl").table, "Pink Noise");
        assert_eq!(match_live_table("Junk").table, "Pink Noise");
        // "Form", "Vox" and "Voice" are vowel words.
        assert_eq!(match_live_table("Form").table, "Vowels");
        assert_eq!(match_live_table("Vox").table, "Vowels");
        assert_eq!(match_live_table("Voice").table, "Vowels");
    }

    #[test]
    fn matching_is_case_sensitive_and_defaults_to_shapes() {
        // The C++ uses std::string::find: no case folding.
        assert_eq!(match_live_table("noise").table, "Shapes");
        assert_eq!(match_live_table("saw").table, "Shapes");
        let m = match_live_table("Mystery");
        assert_eq!(m.table, "Shapes");
        assert_eq!(m.hint, "Live's \"Mystery\" -> LYNX table \"Shapes\" (by name; LYNX's own table, it sounds different)");
    }
}
