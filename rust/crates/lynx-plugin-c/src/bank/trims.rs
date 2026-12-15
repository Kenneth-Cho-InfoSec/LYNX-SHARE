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

    #[test]
    fn every_parsed_row_is_found_with_its_value() {
        // The C++ scans the included table in order and returns the first match.
        for (engine, preset, db) in rows() {
            let expected = rows().iter().find(|(e, p, _)| e == engine && p == preset).unwrap().2;
            assert_eq!(trim_db(engine, preset), expected, "{engine} / {preset}");
            assert!(expected.is_finite());
        }
    }

    #[test]
    fn lookup_is_exact_and_case_sensitive() {
        // strcmp: no case folding, no prefix match, no trimming of the query.
        assert_eq!(trim_db("morphine", "Sine to Saw"), 0.0);
        assert_eq!(trim_db("Morphine", "sine to saw"), 0.0);
        assert_eq!(trim_db("Morphine ", "Sine to Saw"), 0.0);
        assert_eq!(trim_db("Morphine", "Sine"), 0.0);
    }

    #[test]
    fn the_cpp_sentinel_lookup_is_zero() {
        // The table ends with { "", "", 0.0 }; a table row would win over it.
        assert_eq!(trim_db("", ""), 0.0);
        assert_eq!(trim_db("", "Sine to Saw"), 0.0);
    }
}
