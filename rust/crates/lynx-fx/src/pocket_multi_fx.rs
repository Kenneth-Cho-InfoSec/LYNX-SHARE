//! The parameter texts of `src/core/PocketMultiFx.cpp` (Pocket MultiFX).
//!
//! The C++ dispatches on the parameter index inside `multiFxParamText`; this port
//! keeps the same indices and the same integer truncation of the dial values.

fn kind_name(kind: i32) -> &'static str {
    const NAMES: [&str; 8] = ["Delay", "Reverb", "LP Filter", "HP Filter", "Flanger", "Phaser", "Panner", "Vox"];
    NAMES[kind.clamp(0, 7) as usize]
}

fn kind(v: f32) -> i32 {
    ((v * 7.0) as i32).clamp(0, 7)
}

/// The axis names of a MultiFX kind (C++ `multiFxAxisName`): x = `false`, y = `true`.
pub fn axis_name(kind: i32, y_axis: bool) -> &'static str {
    const XS: [&str; 8] = ["Feedback", "Decay", "Frequency", "Frequency", "Frequency", "Frequency", "Panning", "Vowel"];
    const YS: [&str; 8] = ["Filter", "Filter", "Resonance", "Resonance", "Feedback", "Feedback", "Distance", "Size"];
    let k = kind.clamp(0, 7) as usize;
    if y_axis { YS[k] } else { XS[k] }
}

/// Pocket MultiFX's parameter text (C++ `multiFxParamText`).
pub fn param_text(param: i32, v: f32) -> String {
    match param {
        0 => kind_name(kind(v)).into(),
        3 => {
            const RATES: [&str; 10] = ["1/8", "1/4", "3/8", "1/2", "3/4", "beat", "2 beats", "bar", "2 bars", "4 bars"];
            RATES[((v * 9.0) as i32).clamp(0, 9) as usize].into()
        }
        5 => {
            const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];
            SHAPES[((v * 2.0) as i32).clamp(0, 2) as usize].into()
        }
        _ => format!("{}", (v * 100.0) as i32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // C++ oracle: lynx::pocket::multiFxParamText (PocketMultiFx.cpp, liblynx_core.a)
    #[test]
    fn oracle_texts() {
        for (p, v, want) in [
            (0, 0.0, "Delay"), (0, 0.25, "Reverb"), (0, 0.5, "HP Filter"), (0, 1.0, "Vox"),
            (1, 0.333332986, "33"), (1, 0.5, "50"), (1, 1.0, "100"),
            (3, 0.0, "1/8"), (3, 0.5, "3/4"), (3, 1.0, "4 bars"),
            (5, 0.0, "Sine"), (5, 0.5, "Saw"), (5, 1.0, "Square"),
            (7, 0.618034005, "61"),
        ] {
            assert_eq!(param_text(p, v), want, "param {p} at {v}");
        }
        assert_eq!(axis_name(0, false), "Feedback");
        assert_eq!(axis_name(0, true), "Filter");
        assert_eq!(axis_name(7, false), "Vowel");
        assert_eq!(axis_name(7, true), "Size");
        assert_eq!(axis_name(9, false), "Vowel");
    }
}
