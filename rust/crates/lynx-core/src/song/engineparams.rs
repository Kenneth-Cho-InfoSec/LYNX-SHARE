//! The automatable parameters of an engine that keeps its knobs inside the plugin's saved state.
//! Port of `core/EngineParams.h`.

// One parameter: the engine's own index, name and raw range.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineParam {
    pub index: i32,   // the engine's own parameter number
    pub name: String, // unique within the engine, English
    pub low: f32,
    pub high: f32,
    pub stepped: bool, // whole numbers only
    // a 0…1 parameter the engine reads in whole units, trunc((unitHigh − unitLow)·x + unitLow) clamped
    pub unit_low: i32,
    pub unit_high: i32,
    pub unit_text: Option<fn(i32) -> String>, // the unit's text (None = the number)
}

impl Default for EngineParam {
    fn default() -> Self {
        Self { index: 0, name: String::new(), low: 0.0, high: 1.0, stepped: false, unit_low: 0, unit_high: 0, unit_text: None }
    }
}

impl EngineParam {
    pub fn has_units(&self) -> bool {
        self.unit_high > self.unit_low
    }

    pub fn unit_of(&self, raw: f32) -> i32 {
        let v = (self.unit_high - self.unit_low) as f32 * raw + self.unit_low as f32;
        let u = if v.is_nan() {
            self.unit_low
        } else if v >= 2147483647.0 {
            self.unit_high
        } else if v <= -2147483647.0 {
            self.unit_low
        } else {
            v as i32
        };
        u.clamp(self.unit_low, self.unit_high)
    }

    // The raw value whose unit is `unit` (the middle of its interval, so truncation lands on it).
    pub fn raw_of_unit(&self, unit: i32) -> f32 {
        let unit = unit.clamp(self.unit_low, self.unit_high);
        let target = unit as f64 + if unit >= 0 { 0.5 } else { -0.5 };
        let x = ((target - self.unit_low as f64) / (self.unit_high - self.unit_low) as f64) as f32;
        if x <= 0.0 {
            0.0
        } else if x >= 1.0 {
            1.0
        } else {
            x
        }
    }

    pub fn unit_string(&self, unit: i32) -> String {
        match self.unit_text {
            Some(f) => f(unit),
            None => unit.to_string(),
        }
    }

    pub fn normalised(&self, raw: f32) -> f32 {
        if self.high > self.low {
            if raw <= self.low {
                0.0
            } else if raw >= self.high {
                1.0
            } else {
                (raw - self.low) / (self.high - self.low)
            }
        } else {
            0.0
        }
    }

    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 {
            0.0
        } else if value01 >= 1.0 {
            1.0
        } else {
            value01
        };
        let r = self.low + v * (self.high - self.low);
        if self.stepped {
            (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32
        } else {
            r
        }
    }
}

// The parameter of `index` in a table sorted by index.
pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    let at = table.partition_point(|p| p.index < index);
    table.get(at).filter(|p| p.index == index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_mapping_and_units() {
        let p = EngineParam { index: 3, name: "Osc 1 attack".into(), low: 0.0, high: 10.0, ..Default::default() };
        assert_eq!(p.normalised(0.0), 0.0);
        assert_eq!(p.normalised(5.0), 0.5);
        assert_eq!(p.normalised(10.0), 1.0);
        assert_eq!(p.normalised(20.0), 1.0);
        assert_eq!(p.raw(0.5), 5.0);
        assert_eq!(p.raw(-1.0), 0.0);
        // a stepped parameter rounds half away from zero
        let stepped = EngineParam { low: 0.0, high: 10.0, stepped: true, ..Default::default() };
        assert_eq!(stepped.raw(0.15), 2.0); // (1.5 → 2)
        assert_eq!(stepped.raw(0.14), 1.0);
        // units
        let u = EngineParam { unit_low: 1, unit_high: 4, ..Default::default() };
        assert!(u.has_units());
        assert_eq!(u.unit_of(0.0), 1);
        assert_eq!(u.unit_of(1.0), 4);
        assert_eq!(u.unit_of(0.5), 2); // (2.5 truncated)
        assert_eq!(u.unit_string(2), "2");
        let texted = EngineParam { unit_low: 0, unit_high: 1, unit_text: Some(|u| if u == 0 { "off".into() } else { "on".into() }), ..Default::default() };
        assert_eq!(texted.unit_string(1), "on");
        assert_eq!(EngineParam::default().raw_of_unit(5), 1.0);
    }

    #[test]
    fn the_table_is_searched_by_index() {
        let table = vec![
            EngineParam { index: 1, name: "a".into(), ..Default::default() },
            EngineParam { index: 4, name: "b".into(), ..Default::default() },
            EngineParam { index: 9, name: "c".into(), ..Default::default() },
        ];
        assert_eq!(find_engine_param(&table, 4).unwrap().name, "b");
        assert!(find_engine_param(&table, 0).is_none());
        assert!(find_engine_param(&table, 5).is_none());
        assert!(find_engine_param(&table, 10).is_none());
    }
}
