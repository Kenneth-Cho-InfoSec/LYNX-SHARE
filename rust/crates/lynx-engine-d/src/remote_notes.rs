//! The note codec shared by `pattern.notes` and `pattern.replace_notes`. Port of
//! `src/engine/RemoteNotes.h`.

use lynx_core::notecurves::{NoteCurveLane, NoteCurves, NoteCurvesRef, MAX_PITCH_CENTS, MAX_POINTS, NOTE_CURVE_LANE_COUNT};
use lynx_core::song::noteconditions;
use lynx_core::song::Note;

use crate::json::Json;

const FIELDS: [&str; 20] = [
    "start", "length", "channel", "key", "velocity", "pan", "muted", "finePitch", "slide", "porta", "release",
    "modX", "modY", "colour", "group", "chance", "velocityRange", "chanceGroup", "chanceOne", "expression",
];
const CURVE_LANES: [&str; 3] = ["pitch", "timbre", "pressure"];
const MAX_TICK: i64 = 1_000_000_000;

fn lane(i: usize) -> NoteCurveLane {
    match i {
        0 => NoteCurveLane::Pitch,
        1 => NoteCurveLane::Timbre,
        _ => NoteCurveLane::Pressure,
    }
}

fn invalid(why: &str) -> String {
    why.to_owned()
}

fn number(value: &Json, field: &str, low: f64, high: f64) -> Result<f64, String> {
    let input = value.get(field).ok_or_else(|| invalid(&format!("{field} must be a number")))?;
    let result = match input {
        Json::Number(n) => *n,
        _ => return Err(invalid(&format!("{field} must be a number"))),
    };
    if !result.is_finite() || result < low || result > high {
        return Err(invalid(&format!("{field} is outside its allowed range")));
    }
    Ok(result)
}

fn integer(value: &Json, field: &str, low: i64, high: i64) -> Result<i64, String> {
    let result = number(value, field, low as f64, high as f64)?;
    if result.floor() != result {
        return Err(invalid(&format!("{field} must be an integer")));
    }
    Ok(result as i64)
}

fn boolean(value: &Json, field: &str) -> Result<bool, String> {
    match value.get(field) {
        Some(Json::Bool(b)) => Ok(*b),
        _ => Err(invalid(&format!("{field} must be true or false"))),
    }
}

fn curves_value(n: &Note) -> Json {
    let mut result = Json::object();
    for i in 0..NOTE_CURVE_LANE_COUNT {
        let points = n
            .curves
            .lane(lane(i))
            .iter()
            .map(|q| Json::Array(vec![Json::Number(q.tick as f64), Json::Number(q.value as f64)]))
            .collect();
        result.set(CURVE_LANES[i], Json::Array(points));
    }
    result
}

fn curves_from(value: &Json) -> Result<NoteCurvesRef, String> {
    let input = value.get("expression").ok_or_else(|| invalid("expression must be an object"))?;
    let object = input.as_object().ok_or_else(|| invalid("expression must be an object"))?;
    if object.len() != CURVE_LANES.len() {
        return Err(invalid("expression must contain exactly pitch, timbre and pressure"));
    }
    let mut curves = NoteCurves::default();
    for i in 0..NOTE_CURVE_LANE_COUNT {
        let name = CURVE_LANES[i];
        if !input.has(name) {
            return Err(invalid(&format!("expression must include {name}")));
        }
        let points = input.get(name).and_then(Json::as_array).ok_or_else(|| invalid(&format!("expression.{name} must be an array")))?;
        if points.len() > MAX_POINTS {
            return Err(invalid(&format!("expression.{name} has too many points")));
        }
        let pitch = i == 0;
        let low = if pitch { -(MAX_PITCH_CENTS as f64) } else { 0.0 };
        let high = if pitch { MAX_PITCH_CENTS as f64 } else { 1.0 };
        let mut previous = -1.0f64;
        for point in points {
            let pair = point.as_array().filter(|p| p.len() == 2).ok_or_else(|| invalid(&format!("expression.{name} points must be [tick, value]")))?;
            for item in pair {
                if !item.is_number() {
                    return Err(invalid(&format!("expression.{name} points must be numbers")));
                }
            }
            let tick = pair[0].as_f64().unwrap();
            let v = pair[1].as_f64().unwrap();
            if !tick.is_finite() || tick < 0.0 || tick > MAX_TICK as f64 {
                return Err(invalid(&format!("expression.{name} tick is outside its allowed range")));
            }
            if tick <= previous {
                return Err(invalid(&format!("expression.{name} ticks must increase")));
            }
            if !v.is_finite() || v < low || v > high {
                return Err(invalid(&format!("expression.{name} value is outside its allowed range")));
            }
            previous = tick;
            curves.lanes[i].push(lynx_core::notecurves::NoteCurvePoint { tick: tick as f32, value: v as f32 });
        }
    }
    let mut result = NoteCurvesRef::new();
    result.set(curves);
    Ok(result)
}

/// The note as a JSON object (every expression field, so an unchanged read/write cannot reset
/// one to its model default).
pub fn to_value(n: &Note) -> Json {
    let mut result = Json::object();
    let values: [(&str, Json); 20] = [
        ("start", Json::Number(n.start as f64)),
        ("length", Json::Number(n.length as f64)),
        ("channel", Json::Number(n.channel as f64)),
        ("key", Json::Number(n.key as f64)),
        ("velocity", Json::Number(n.velocity as f64)),
        ("pan", Json::Number(n.pan as f64)),
        ("muted", Json::Bool(n.muted)),
        ("finePitch", Json::Number(n.fine_pitch as f64)),
        ("slide", Json::Bool(n.slide)),
        ("porta", Json::Bool(n.porta)),
        ("release", Json::Number(n.release as f64)),
        ("modX", Json::Number(n.mod_x as f64)),
        ("modY", Json::Number(n.mod_y as f64)),
        ("colour", Json::Number(n.colour as f64)),
        ("group", Json::Number(n.group as f64)),
        ("chance", Json::Number(n.chance as f64)),
        ("velocityRange", Json::Number(n.velocity_range as f64)),
        ("chanceGroup", Json::Number(n.chance_group as f64)),
        ("chanceOne", Json::Bool(n.chance_one)),
        ("expression", curves_value(n)),
    ];
    for (name, value) in values {
        result.set(name, value);
    }
    result.set("repeat", Json::Number(n.repeat as f64));
    if n.ratchets != 0 || n.ratchet_velocity != 0.0 {
        result.set("ratchets", Json::Number(n.ratchets as f64));
        result.set("ratchetVelocity", Json::Number(n.ratchet_velocity as f64));
    }
    if n.has_condition() || n.cycle_mask != 0 {
        result.set("condition", Json::Number(n.condition as f64));
        result.set("cycle", Json::Number(n.cycle as f64));
        result.set("cycleMask", Json::Number(n.cycle_mask as f64));
    }
    result
}

/// A complete replacement note. `channels` is the number of channels it may refer to.
pub fn from_value(value: &Json, channels: usize) -> Result<Note, String> {
    let object = value.as_object().ok_or_else(|| invalid("Every note must be an object"))?;
    for field in FIELDS {
        if !value.has(field) {
            return Err(invalid(&format!("Every replacement note must include {field}; read the complete notes first")));
        }
    }
    // "repeat" (FL's note repeat) is optional: older clients may leave it out.
    let with_repeat = value.has("repeat");
    let mut optional = usize::from(with_repeat);
    for field in ["ratchets", "ratchetVelocity", "condition", "cycle", "cycleMask"] {
        optional += usize::from(value.has(field));
    }
    if object.len() != FIELDS.len() + optional {
        return Err(invalid("Replacement note contains an unsupported field"));
    }
    if channels == 0 {
        return Err(invalid("Cannot add a note without a channel"));
    }
    let mut n = Note::default();
    n.start = integer(value, "start", 0, MAX_TICK)?;
    n.length = integer(value, "length", 1, MAX_TICK)?;
    if n.start > MAX_TICK - n.length {
        return Err(invalid("Note end is outside its allowed range"));
    }
    n.channel = integer(value, "channel", 0, channels as i64 - 1)? as i32;
    n.key = integer(value, "key", 0, 127)? as i32;
    n.velocity = number(value, "velocity", 0.0, 1.0)? as f32;
    n.pan = number(value, "pan", -1.0, 1.0)? as f32;
    n.muted = boolean(value, "muted")?;
    n.fine_pitch = number(value, "finePitch", -120.0, 120.0)? as f32;
    n.slide = boolean(value, "slide")?;
    n.porta = boolean(value, "porta")?;
    n.release = number(value, "release", 0.0, 1.0)? as f32;
    n.mod_x = number(value, "modX", 0.0, 1.0)? as f32;
    n.mod_y = number(value, "modY", 0.0, 1.0)? as f32;
    n.colour = integer(value, "colour", 0, 15)? as i32;
    n.group = integer(value, "group", 0, i32::MAX as i64)? as i32;
    n.chance = number(value, "chance", 0.0, 1.0)? as f32;
    n.velocity_range = number(value, "velocityRange", -1.0, 1.0)? as f32;
    n.chance_group = integer(value, "chanceGroup", 0, i32::MAX as i64)? as i32;
    n.chance_one = boolean(value, "chanceOne")?;
    n.curves = curves_from(value)?;
    if with_repeat {
        n.repeat = integer(value, "repeat", 0, 14)? as i32;
    }
    if value.has("ratchets") {
        n.ratchets = integer(value, "ratchets", 0, 8)? as i32;
    }
    if value.has("ratchetVelocity") {
        n.ratchet_velocity = number(value, "ratchetVelocity", -1.0, 1.0)? as f32;
    }
    if value.has("condition") {
        n.condition = integer(value, "condition", 0, noteconditions::COUNT as i64 - 1)? as u8;
    }
    if value.has("cycle") {
        n.cycle = integer(value, "cycle", 0, 16)? as u8;
    }
    if value.has("cycleMask") {
        n.cycle_mask = integer(value, "cycleMask", 0, 65535)? as u16;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::notecurves::NoteCurvePoint;

    fn refuses<T>(result: Result<T, String>) {
        assert!(result.is_err(), "invalid note was accepted");
    }

    // tests/RemoteNotesTests.inc: remoteNotesRoundtrip
    #[test]
    fn note_roundtrip() {
        let mut expressive = Note::default();
        expressive.muted = true;
        expressive.slide = true;
        expressive.porta = true;
        expressive.colour = 13;
        expressive.group = 23;
        let mut inactive_chance = expressive.clone();
        inactive_chance.chance = 1.0;
        inactive_chance.velocity_range = 0.0;
        inactive_chance.chance_group = 0;
        inactive_chance.chance_one = true;
        let mut tiny = expressive.clone();
        tiny.velocity = f32::from_bits(1); // denorm_min
        tiny.pan = -1.23456788e-20;
        tiny.chance = 1.23456788e-12;
        tiny.velocity_range = -1.23456788e-12;
        let mut curved = expressive.clone();
        {
            let mut c = NoteCurves::default();
            c.lanes[0] = vec![
                NoteCurvePoint { tick: 0.0, value: -50.0 },
                NoteCurvePoint { tick: 120.5, value: 1200.0 },
                NoteCurvePoint { tick: 480.0, value: -4800.0 },
            ];
            c.lanes[1] = vec![NoteCurvePoint { tick: 10.0, value: 0.25 }];
            c.lanes[2] = vec![NoteCurvePoint { tick: 0.0, value: 0.0 }, NoteCurvePoint { tick: 240.0, value: 1.0 }];
            curved.curves.set(c);
        }
        let mut repeated = expressive.clone();
        repeated.repeat = 12;

        for note in [expressive.clone(), inactive_chance, tiny, Note::default(), curved.clone(), repeated.clone()] {
            let value = to_value(&note);
            assert_eq!(value.as_object().unwrap().len(), 21, "Note read omitted an expression field");
            assert_eq!(from_value(&value, 1).unwrap(), note, "Note codec changed native expression values");
            // the socket writer's precision, not only an in-memory value
            let wire = Json::from_text(&value.to_text()).unwrap();
            assert_eq!(from_value(&wire, 1).unwrap(), note, "Note read/replace JSON roundtrip lost expression data");
        }

        let complete = to_value(&expressive);
        for field in [
            "start", "length", "channel", "key", "velocity", "pan", "muted", "finePitch", "slide", "porta", "release",
            "modX", "modY", "colour", "group", "chance", "velocityRange", "chanceGroup", "chanceOne", "expression",
        ] {
            let mut missing = complete.clone();
            missing.remove(field);
            refuses(from_value(&missing, 1));
        }
        {
            let mut older = to_value(&repeated);
            older.remove("repeat");
            assert_eq!(from_value(&older, 1).unwrap().repeat, 0);
            let mut too_fast = to_value(&repeated);
            too_fast.set("repeat", Json::Number(15.0));
            refuses(from_value(&too_fast, 1));
        }
        let mut unknown = complete.clone();
        unknown.set("futureExpression", Json::Number(1.0));
        refuses(from_value(&unknown, 1));
        refuses(from_value(&complete, 0));
        refuses(from_value(&Json::Array(Vec::new()), 1));

        let rejects = |field: &str, value: Json| {
            let mut invalid = complete.clone();
            invalid.set(field, value);
            refuses(from_value(&invalid, 1));
        };
        for field in ["chance", "velocityRange"] {
            rejects(field, Json::String("0.5".into()));
            rejects(field, Json::Bool(false));
            rejects(field, Json::Number(f64::NAN));
            rejects(field, Json::Number(f64::INFINITY));
            rejects(field, Json::Number(f64::NEG_INFINITY));
        }
        {
            let curves = |lane: &str, points: Json| {
                let mut e = to_value(&curved).get("expression").unwrap().clone();
                e.set(lane, points);
                e
            };
            let pair = |t: f64, v: f64| Json::Array(vec![Json::Number(t), Json::Number(v)]);
            rejects("expression", Json::Number(1.0));
            rejects("expression", Json::Array(Vec::new()));
            rejects("expression", curves("pitch", Json::String("0".into())));
            rejects("expression", curves("pitch", Json::Array(vec![pair(0.0, 4800.5)])));
            rejects("expression", curves("timbre", Json::Array(vec![pair(0.0, 1.5)])));
            rejects("expression", curves("pressure", Json::Array(vec![pair(-1.0, 0.5)])));
            rejects("expression", curves("pressure", Json::Array(vec![pair(10.0, 0.5), pair(10.0, 0.6)])));
            rejects("expression", curves("pressure", Json::Array(vec![Json::Array(vec![Json::Number(1.0)])])));
            let mut extra_lane = to_value(&curved).get("expression").unwrap().clone();
            extra_lane.set("slide", Json::Array(Vec::new()));
            rejects("expression", extra_lane);
            let mut no_lane = to_value(&curved).get("expression").unwrap().clone();
            no_lane.remove("timbre");
            rejects("expression", no_lane);
            let parsed = from_value(&to_value(&curved), 1).unwrap();
            assert_eq!(parsed.curves, curved.curves);
            assert_eq!(parsed.curves.lane(NoteCurveLane::Pitch).len(), 3);
        }
        rejects("chance", Json::Number(-0.001));
        rejects("chance", Json::Number(1.001));
        rejects("velocityRange", Json::Number(-1.001));
        rejects("velocityRange", Json::Number(1.001));
        rejects("chanceGroup", Json::Number(-1.0));
        rejects("chanceGroup", Json::Number(1.5));
        rejects("chanceGroup", Json::String("7".into()));
        rejects("chanceGroup", Json::Bool(true));
        rejects("chanceGroup", Json::Number(i32::MAX as f64 + 1.0));
        rejects("chanceOne", Json::Number(1.0));
        rejects("chanceOne", Json::String("true".into()));
        rejects("length", Json::Number(0.0));
        rejects("start", Json::Number(1_000_000_000.0));
        rejects("channel", Json::Number(1.0));

        for probability in [0.0f32, 1.0] {
            for range in [-1.0f32, 1.0] {
                for group in [0i32, i32::MAX] {
                    for one in [false, true] {
                        let mut edge = complete.clone();
                        edge.set("chance", Json::Number(probability as f64));
                        edge.set("velocityRange", Json::Number(range as f64));
                        edge.set("chanceGroup", Json::Number(group as f64));
                        edge.set("chanceOne", Json::Bool(one));
                        let parsed = from_value(&edge, 1).unwrap();
                        assert_eq!(
                            (parsed.chance, parsed.velocity_range, parsed.chance_group, parsed.chance_one),
                            (probability, range, group, one),
                            "note probability/range/group boundary was not retained"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn optional_condition_fields_round_trip() {
        let mut n = Note::default();
        n.ratchets = 3;
        n.ratchet_velocity = -0.5;
        n.condition = 2;
        n.cycle = 4;
        n.cycle_mask = 0b1010;
        let value = to_value(&n);
        assert_eq!(value.as_object().unwrap().len(), 26);
        assert_eq!(from_value(&value, 2).unwrap(), n);
    }
}
