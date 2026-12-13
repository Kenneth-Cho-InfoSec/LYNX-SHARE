//! Port of `src/core/BankTrims.{h,inc}`: how much louder or quieter than its design a bank's preset is written, in
//! dB, so a bank's presets are about as loud. The table is the C++ include itself, parsed once.

use std::sync::OnceLock;

const ROWS: &str = include_str!("../../../../../src/core/BankTrims.inc");

fn rows() -> &'static Vec<(&'static str, &'static str, f64)> {
    static ROWS_PARSED: OnceLock<Vec<(&'static str, &'static str, f64)>> = OnceLock::new();
    ROWS_PARSED.get_or_init(|| {
        let mut out = Vec::new();
        for line in ROWS.lines() {
            let line = line.trim();
            let (Some(open), Some(close)) = (line.find('{'), line.rfind('}')) else { continue };
            if !line.starts_with('{') || close <= open {
                continue;
            }
            let fields: Vec<&str> = line[open + 1..close].split(',').collect();
            if fields.len() < 3 {
                continue;
            }
            let engine = fields[0].trim().trim_matches('"');
            let preset = fields[1].trim().trim_matches('"');
            let Ok(db) = fields[2].trim().parse::<f64>() else { continue };
            out.push((engine, preset, db));
        }
        out
    })
}

/// `lynx::banks::trimDb`: the trim of one preset, 0 dB when the table has none.
pub fn trim_db(engine: &str, preset: &str) -> f64 {
    rows().iter().find(|(e, p, _)| *e == engine && *p == preset).map_or(0.0, |(_, _, db)| *db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses_and_finds_a_row() {
        assert_eq!(rows().len(), 139);
        assert_eq!(trim_db("Morphine", "Sine to Saw"), -7.0);
        assert_eq!(trim_db("Morphine", "Reed Bass"), 17.0);
        assert_eq!(trim_db("Morphine", "no such preset"), 0.0);
        assert_eq!(trim_db("NoSuchEngine", "Sine to Saw"), 0.0);
    }
}
