//! Port of the effect registry (`src/core/Effects.cpp` `effectInfo`) as data.
//!
//! Generated from the C++ oracle (`generator/effect_dump.cpp` linking `liblynx_core.a`);
//! see `PORTING.md` and `generator/gen_registry.py`.
//!
//! Parameter values are 0..1 in the model (`EffectParamInfo`); `min`/`max`/`step`/`unit` are the
//! real-world range derived from `formatEffectParam`'s texts (see the generator).

use lynx_core::song::mixer::EffectKind;
use lynx_core::song::mixer::EffectSlot;

/// The number of slot parameters (`maxEffectParams`).
pub const MAX_EFFECT_PARAMS: usize = 192;

/// One parameter of a built-in effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamInfo {
    pub name: &'static str,
    /// 0..1 default (`EffectParamInfo::defaultValue`).
    pub default: f32,
    /// Real-world value at 0 (`formatEffectParam`), `None` for enum/composite texts.
    pub min: Option<f32>,
    /// Real-world value at 1, `None` for enum/composite texts.
    pub max: Option<f32>,
    /// Displayed step in real units (10^-decimals, 1.0 for integer formats, 0.0 for enum/composite).
    pub step: f32,
    /// Unit suffix of the formatted text ("dB", "Hz", "%", ...), "" if none.
    pub unit: &'static str,
    /// `formatEffectParam` at v = 0, .25, .5, .75, 1 (bpm 120), the oracle's verbatim texts.
    pub fmt: [&'static str; 5],
}

/// The name and parameters of one `EffectKind`.
#[derive(Clone, Copy, Debug)]
pub struct EffectInfo {
    pub kind: EffectKind,
    pub name: &'static str,
    pub params: &'static [ParamInfo],
}

const fn p(name: &'static str, default: f32, min: Option<f32>, max: Option<f32>, step: f32,
           unit: &'static str, fmt: [&'static str; 5]) -> ParamInfo {
    ParamInfo { name, default, min, max, step, unit, fmt }
}

/// The number of `EffectKind` variants (through `lastEffectKind`).
pub const EFFECT_COUNT: usize = 156;

#[rustfmt::skip]
static EFFECTS: [EffectInfo; EFFECT_COUNT] = [
    EffectInfo { kind: EffectKind::Eq, name: "EQ", params: &[
        p("Low", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Mid freq.", 0.5f32, Some(200.0f32), Some(5000.0f32), 1.0f32, "Hz", ["200 Hz", "447 Hz", "1000 Hz", "2236 Hz", "5000 Hz"]),
        p("High", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Output", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Compressor, name: "Compressor", params: &[
        p("Threshold", 0.699999988f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Ratio", 0.157894731f32, Some(1.0f32), Some(20.0f32), 0.100000001f32, ":1", ["1.0:1", "5.8:1", "10.5:1", "15.2:1", "20.0:1"]),
        p("Attack", 0.670000017f32, Some(0.100000001f32), Some(100.0f32), 0.100000001f32, "ms", ["0.1 ms", "0.6 ms", "3.2 ms", "17.8 ms", "100.0 ms"]),
        p("Release", 0.540000021f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "32 ms", "100 ms", "316 ms", "1000 ms"]),
        p("Makeup", 0.0f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+6.0 dB", "+12.0 dB", "+18.0 dB", "+24.0 dB"]),
        p("Auto gain", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Trim", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["classic", "classic", "vintage program", "vintage program", "vintage program"]),
        p("Release mode", 0.0f32, None, None, 0.0f32, "", ["ARC", "ARC", "manual", "manual", "manual"]),
        p("Release curve", 0.0f32, None, None, 0.0f32, "", ["electro", "electro", "opto", "opto", "opto"]),
        p("Character", 0.0f32, None, None, 0.0f32, "", ["warm", "warm", "smooth", "smooth", "smooth"]),
        p("Limiter", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Ranges", 0.0f32, None, None, 0.0f32, "", ["LYNX", "LYNX", "RComp", "RComp", "RComp"]),
        p("RC ratio", 0.625f32, Some(50.0f32), Some(0.5f32), 0.00999999978f32, ":1", ["50.00:1", "10.46:1", "2.19:1", "0.79:1", "0.50:1"]),
        p("RC gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("RC attack", 0.5f32, Some(0.5f32), Some(500.0f32), 0.00999999978f32, "ms", ["0.50 ms", "2.81 ms", "15.8 ms", "88.9 ms", "500.0 ms"]),
        p("RC release", 0.5f32, Some(5.0f32), Some(5000.0f32), 0.100000001f32, "ms", ["5.0 ms", "28.1 ms", "158 ms", "889 ms", "5000 ms"]),
        p("Vintage curve", 1.0f32, None, None, 0.0f32, "", ["round 150", "round 150", "measured", "measured", "measured"]),
        p("Classic law", 0.0f32, None, None, 0.0f32, "", ["clean", "clean", "FET", "FET", "FET"]),
    ] },
    EffectInfo { kind: EffectKind::Delay, name: "Delay", params: &[
        p("Time", 0.300000012f32, None, None, 0.0f32, "", ["1/16 (125 ms)", "1/8 dot. (375 ms)", "1/4 dot. (750 ms)", "1/2 dot. (1500 ms)", "1 bar (2000 ms)"]),
        p("Feedback", 0.419999987f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mix", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Ping-pong", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Damping", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Reverb, name: "Reverb", params: &[
        p("Room", 0.600000024f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Damping", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mix", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["off", "70 Hz", "245 Hz", "857 Hz", "3000 Hz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["0.5 kHz", "1.3 kHz", "3.3 kHz", "8.5 kHz", "off"]),
        p("Predelay", 0.0f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
    ] },
    EffectInfo { kind: EffectKind::Plugin, name: "Plugin", params: &[
    ] },
    EffectInfo { kind: EffectKind::Limiter, name: "Limiter", params: &[
        p("Ceiling", 0.975000024f32, Some(-12.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-9.0 dB", "-6.0 dB", "-3.0 dB", "0.0 dB"]),
        p("Gain", 0.0f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+6.0 dB", "+12.0 dB", "+18.0 dB", "+24.0 dB"]),
        p("Release", 0.5f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "32 ms", "100 ms", "316 ms", "1000 ms"]),
    ] },
    EffectInfo { kind: EffectKind::Filter, name: "Filter", params: &[
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Low-pass", "Low-pass", "High-pass", "Band-pass", "Band-pass"]),
        p("Cutoff", 0.75f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "112 Hz", "632 Hz", "3557 Hz", "20000 Hz"]),
        p("Reso.", 0.200000003f32, Some(0.5f32), Some(12.0f32), 0.00999999978f32, "", ["Q 0.50", "Q 1.11", "Q 2.45", "Q 5.42", "Q 12.00"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Slope", 0.0f32, Some(12.0f32), Some(24.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "12 dB/oct", "24 dB/oct", "24 dB/oct", "24 dB/oct"]),
    ] },
    EffectInfo { kind: EffectKind::Distortion, name: "Distortion", params: &[
        p("Drive", 0.400000006f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("Tone", 0.699999988f32, Some(800.0f32), Some(20000.0f32), 1.0f32, "Hz", ["800 Hz", "1789 Hz", "4000 Hz", "8944 Hz", "20000 Hz"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Output", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Chorus, name: "Chorus", params: &[
        p("Rate", 0.449999988f32, Some(0.0500000007f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "0.16 Hz", "0.50 Hz", "1.58 Hz", "5.00 Hz"]),
        p("Depth", 0.400000006f32, Some(0.0f32), Some(8.0f32), 0.100000001f32, "ms", ["0.0 ms", "2.0 ms", "4.0 ms", "6.0 ms", "8.0 ms"]),
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::ParametricEq, name: "Parametric EQ", params: &[
        p("B1 type", 0.285714298f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B1 freq.", 0.200686663f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B1 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B2 type", 0.142857149f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B2 freq.", 0.333333343f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B2 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B3 type", 0.142857149f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B3 freq.", 0.465979993f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B3 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B4 type", 0.142857149f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B4 freq.", 0.592717111f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B4 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B5 type", 0.142857149f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B5 freq.", 0.725363731f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B5 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B6 type", 0.142857149f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B6 freq.", 0.825707078f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B6 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("B7 type", 0.428571433f32, None, None, 0.0f32, "", ["Off", "Low shelf", "Low cut", "High cut", "Notch"]),
        p("B7 freq.", 0.926050425f32, None, None, 0.0f32, "", ["20 Hz", "112 Hz", "632 Hz", "3.56 kHz", "20.00 kHz"]),
        p("B7 gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B7 Q", 0.44340539f32, Some(0.100000001f32), Some(18.0f32), 0.00999999978f32, "", ["Q 0.10", "Q 0.37", "Q 1.34", "Q 4.91", "Q 18.00"]),
        p("Output", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B2 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B3 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B4 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B5 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B6 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("B7 slope", 0.0f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "36 dB/oct", "36 dB/oct", "48 dB/oct"]),
    ] },
    EffectInfo { kind: EffectKind::Utility, name: "Utility", params: &[
        p("Gain", 0.5f32, None, None, 0.0f32, "", ["mute", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Balance", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "center", "50% R", "100% R"]),
        p("L -> L", 0.75f32, Some(-2.0f32), Some(2.0f32), 0.00999999978f32, "", ["-2.00", "-1.00", "0.00", "1.00", "2.00"]),
        p("R -> L", 0.5f32, Some(-2.0f32), Some(2.0f32), 0.00999999978f32, "", ["-2.00", "-1.00", "0.00", "1.00", "2.00"]),
        p("L -> R", 0.5f32, Some(-2.0f32), Some(2.0f32), 0.00999999978f32, "", ["-2.00", "-1.00", "0.00", "1.00", "2.00"]),
        p("R -> R", 0.75f32, Some(-2.0f32), Some(2.0f32), 0.00999999978f32, "", ["-2.00", "-1.00", "0.00", "1.00", "2.00"]),
    ] },
    EffectInfo { kind: EffectKind::VolumeGate, name: "Volume gate", params: &[
        p("Step 1", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 2", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 3", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 4", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 5", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 6", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 7", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 8", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 9", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 10", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 11", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 12", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 13", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 14", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 15", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 16", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 17", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 18", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 19", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 20", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 21", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 22", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 23", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 24", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 25", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 26", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 27", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 28", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 29", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 30", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 31", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Step 32", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Attack", 0.176499993f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.7 ms", "21.4 ms", "104.9 ms", "500.0 ms"]),
        p("Release", 0.5f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
    ] },
    EffectInfo { kind: EffectKind::PeakController, name: "Peak Controller", params: &[
        p("Base", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Amount", 0.849600017f32, Some(-200.0f32), Some(200.0f32), 1.0f32, "%", ["-200%", "-58%", "+0%", "+58%", "+200%"]),
        p("Tension", 0.5f32, Some(-128.0f32), Some(128.0f32), 1.0f32, "", ["-128", "-64", "+0", "+64", "+128"]),
        p("Decay", 0.495900005f32, Some(0.00999999978f32), Some(192.0f32), 0.00999999978f32, "/ beat", ["0.01 / beat", "0.23 / beat", "2.28 / beat", "20.99 / beat", "192.00 / beat"]),
        p("LFO base", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("LFO amount", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-29%", "+0%", "+29%", "+100%"]),
        p("LFO tension", 0.5f32, Some(-128.0f32), Some(128.0f32), 1.0f32, "", ["-128", "-64", "+0", "+64", "+128"]),
        p("LFO speed", 0.501255035f32, None, None, 0.0f32, "", ["0.03 beats", "0.60 beats", "3.96 beats", "5.7 bars", "32.0 bars"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Triangle", "Square", "Saw", "Random"]),
        p("LFO phase", 0.0f32, Some(0.0f32), Some(360.0f32), 1.0f32, "°", ["0°", "90°", "180°", "270°", "360°"]),
        p("Mute", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Ramp", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::PitchShift, name: "Pitch shift", params: &[
        p("Semitones", 0.5f32, Some(-24.0f32), Some(24.0f32), 1.0f32, "st", ["-24 st", "-12 st", "+0 st", "+12 st", "+24 st"]),
        p("Cents", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "ct", ["-100 ct", "-50 ct", "+0 ct", "+50 ct", "+100 ct"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Window", 0.400000006f32, Some(20.0f32), Some(120.0f32), 1.0f32, "ms", ["20 ms", "45 ms", "70 ms", "95 ms", "120 ms"]),
    ] },
    EffectInfo { kind: EffectKind::FreqShift, name: "Frequency shifter", params: &[
        p("Shift", 0.5f32, Some(-2000.0f32), Some(2000.0f32), 0.100000001f32, "Hz", ["-2000.0 Hz", "-500.0 Hz", "+0.0 Hz", "+500.0 Hz", "+2000.0 Hz"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Stereo", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Parallel, name: "Patcher (parallel)", params: &[
    ] },
    EffectInfo { kind: EffectKind::Lofi, name: "Lo-fi", params: &[
        p("Rate", 0.0f32, Some(44100.0f32), Some(342.0f32), 1.0f32, "Hz", ["44100 Hz", "14700 Hz", "2594 Hz", "802 Hz", "342 Hz"]),
        p("Bits", 0.0f32, Some(16.0f32), Some(5.0f32), 0.100000001f32, "bits", ["16.0 bits", "9.0 bits", "7.0 bits", "5.8 bits", "5.0 bits"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Effector, name: "Effector", params: &[
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Distort", "Phaser", "Reverb", "Trancer", "Ring"]),
        p("Bypass", 0.0f32, None, None, 0.0f32, "", ["off", "on", "on", "on", "on"]),
        p("Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod rate", 0.5f32, None, None, 0.0f32, "", ["1/8 (62 ms)", "3/8 (188 ms)", "3/4 (375 ms)", "2/1 (1000 ms)", "8/1 (4000 ms)"]),
        p("Tempo red.", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod X", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-25%", "+0%", "+25%", "+100%"]),
        p("Mod Y", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-25%", "+0%", "+25%", "+100%"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Saw", "Saw", "Square", "Square"]),
        p("Input", 1.0f32, Some(-160.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-160.0 dB", "-24.1 dB", "-12.0 dB", "-5.0 dB", "0.0 dB"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Crossover, name: "Crossover", params: &[
        p("High-pass", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("HP cutoff", 0.300000012f32, Some(30.0f32), Some(16000.0f32), 1.0f32, "Hz", ["30 Hz", "144 Hz", "693 Hz", "3329 Hz", "16000 Hz"]),
        p("HP slope", 0.428571433f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "36 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("Low-pass", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("LP cutoff", 0.699999988f32, Some(30.0f32), Some(16000.0f32), 1.0f32, "Hz", ["30 Hz", "144 Hz", "693 Hz", "3329 Hz", "16000 Hz"]),
        p("LP slope", 0.428571433f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "36 dB/oct", "48 dB/oct", "96 dB/oct"]),
    ] },
    EffectInfo { kind: EffectKind::RhythmGain, name: "Rhythmic envelope", params: &[
        p("Period", 0.015625f32, Some(0.0f32), Some(64.0f32), 1.0f32, "beats", ["0 beats", "16 beats", "32 beats", "48 beats", "64 beats"]),
        p("Points", 0.0f32, Some(0.0f32), Some(12.0f32), 1.0f32, "", ["0", "3", "6", "9", "12"]),
        p("P1 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P1 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P1 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P2 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P2 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P2 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P3 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P3 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P3 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P4 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P4 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P4 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P5 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P5 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P5 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P6 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P6 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P6 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P7 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P7 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P7 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P8 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P8 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P8 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P9 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P9 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P9 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P10 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P10 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P10 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P11 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P11 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P11 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P12 pos", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P12 level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("P12 tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control only", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::AutoPan, name: "Auto-pan", params: &[
        p("Period", 0.015625f32, Some(0.0f32), Some(64.0f32), 1.0f32, "beats", ["0 beats", "16 beats", "32 beats", "48 beats", "64 beats"]),
        p("Depth", 0.75f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Phase", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Control only", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("FL pan law", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tension", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Source", 0.0f32, None, None, 0.0f32, "", ["FL LFO", "LFO", "LFO", "Rhythm steps", "Rhythm steps"]),
        p("Rate", 0.465979993f32, None, None, 0.0f32, "", ["100.0 s", "17.8 s", "3.2 s", "1.78 Hz", "10.00 Hz"]),
        p("Direction", 0.0f32, None, None, 0.0f32, "", ["Back and forth", "Left to right", "Left to right", "Right to left", "Right to left"]),
        p("Smoothing", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Steps", 0.166666672f32, Some(2.0f32), Some(8.0f32), 1.0f32, "", ["2", "4", "5", "7", "8"]),
        p("Step note", 0.400000006f32, None, None, 0.0f32, "", ["1/1", "1/2", "1/8", "1/16", "1/32"]),
        p("Input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Analog", 0.0f32, None, None, 0.0f32, "", ["Digital", "Digital", "Analog", "Analog", "Analog"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Classic", "Rhythm", "Rhythm"]),
        p("Rhythm rate", 0.465900004f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "0.06 Hz", "0.32 Hz", "1.78 Hz", "10.00 Hz"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["Hz", "Hz", "Hz", "beats", "beats"]),
        p("Beats", 0.400000006f32, Some(0.0625f32), Some(64.0f32), 9.99999975e-05f32, "beats", ["0.0625 beats", "0.354 beats", "2 beats", "11.3 beats", "64 beats"]),
        p("Width", 0.857142866f32, Some(0.0f32), Some(210.0f32), 0.100000001f32, "deg", ["0.0 deg", "52.5 deg", "105.0 deg", "157.5 deg", "210.0 deg"]),
        p("Offset", 0.5f32, Some(-105.0f32), Some(105.0f32), 0.100000001f32, "deg", ["-105.0 deg", "-52.5 deg", "+0.0 deg", "+52.5 deg", "+105.0 deg"]),
        p("Rhythm smoothing", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pattern", 0.0f32, None, None, 0.0f32, "", ["left / right", "ramp", "ramp", "ramp right", "8 steps"]),
        p("Amount", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Start phase", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Rhythm analog", 0.5f32, None, None, 0.0f32, "", ["digital", "analog", "analog", "analog (hot)", "analog (hot)"]),
        p("Rhythm output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Rate mod", 0.5f32, Some(-3.0f32), Some(3.0f32), 0.00999999978f32, "oct", ["-3.00 oct", "-1.50 oct", "+0.00 oct", "+1.50 oct", "+3.00 oct"]),
        p("Offset mod", 0.5f32, Some(-180.0f32), Some(180.0f32), 1.0f32, "deg", ["-180 deg", "-90 deg", "+0 deg", "+90 deg", "+180 deg"]),
        p("Width mod", 0.5f32, Some(-180.0f32), Some(180.0f32), 1.0f32, "deg", ["-180 deg", "-90 deg", "+0 deg", "+90 deg", "+180 deg"]),
        p("Env threshold", 0.666666687f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Env range", 0.256410271f32, Some(1.0f32), Some(40.0f32), 0.100000001f32, "dB", ["1.0 dB", "10.8 dB", "20.5 dB", "30.2 dB", "40.0 dB"]),
        p("Feel", 0.5f32, Some(-0.25f32), Some(0.25f32), 0.00100000005f32, "", ["-0.250", "-0.125", "+0.000", "+0.125", "+0.250"]),
        p("Groove", 0.5f32, Some(-0.25f32), Some(0.25f32), 0.00100000005f32, "", ["-0.250", "-0.125", "+0.000", "+0.125", "+0.250"]),
        p("Beyond speakers", 1.0f32, None, None, 0.0f32, "", ["clip", "clip", "fold", "fold", "fold"]),
        p("Trigger", 0.0f32, None, None, 0.0f32, "", ["off (clock)", "ping-pong", "ping-pong", "random step", "random step"]),
        p("Trig threshold", 0.666666687f32, None, None, 0.0f32, "", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "off (manual only)"]),
        p("Divider", 0.0f32, Some(1.0f32), Some(12.0f32), 1.0f32, "", ["1", "4", "7", "9", "12"]),
        p("Trig filter", 0.0f32, None, None, 0.0f32, "", ["off", "high pass", "high pass", "low pass", "low pass"]),
        p("Trig freq", 0.5f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "112 Hz", "632 Hz", "3557 Hz", "20000 Hz"]),
        p("Manual trigger", 0.0f32, None, None, 0.0f32, "", ["Trigger", "Trigger", "Trigger", "Trigger", "Trigger"]),
        p("Random steps", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Vocoder, name: "Vocoder", params: &[
        p("Bands", 0.400000006f32, Some(4.0f32), Some(128.0f32), 1.0f32, "", ["4", "8", "32", "64", "128"]),
        p("Order", 0.5f32, Some(1.0f32), Some(3.0f32), 1.0f32, "", ["1", "2", "2", "3", "3"]),
        p("Listen", 1.0f32, None, None, 0.0f32, "", ["modulator", "carrier", "carrier", "mix", "mix"]),
        p("Swap L/R", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Min freq.", 0.0f32, Some(10.0f32), Some(16000.0f32), 1.0f32, "Hz", ["10 Hz", "357 Hz", "1457 Hz", "4944 Hz", "16000 Hz"]),
        p("Max freq.", 1.0f32, Some(10.0f32), Some(16000.0f32), 1.0f32, "Hz", ["10 Hz", "357 Hz", "1457 Hz", "4944 Hz", "16000 Hz"]),
        p("Scale", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Invert", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Formant", 0.5f32, Some(-1200.0f32), Some(1200.0f32), 1.0f32, "ct", ["-1200 ct", "-600 ct", "+0 ct", "+600 ct", "+1200 ct"]),
        p("Width", 0.230769232f32, Some(5.0f32), Some(200.0f32), 1.0f32, "%", ["5%", "54%", "102%", "151%", "200%"]),
        p("Attack", 0.0101010101f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "258 ms", "505 ms", "753 ms", "1000 ms"]),
        p("Release", 0.0909090936f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "258 ms", "505 ms", "753 ms", "1000 ms"]),
        p("Hold", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Modulator", 0.0f32, Some(0.0f32), Some(1.89999998f32), 0.00999999978f32, "", ["0.00", "0.11", "0.35", "0.85", "1.90"]),
        p("Carrier", 0.0f32, Some(0.0f32), Some(1.89999998f32), 0.00999999978f32, "", ["0.00", "0.11", "0.35", "0.85", "1.90"]),
        p("Wet", 0.800000012f32, Some(0.0f32), Some(1.89999998f32), 0.00999999978f32, "", ["0.00", "0.11", "0.35", "0.85", "1.90"]),
        p("Side inputs", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::PitchCorrect, name: "Pitch correction", params: &[
        p("Speed", 1.0f32, None, None, 0.0f32, "", ["340.2 ms", "143.6 ms", "42.6 ms", "5.4 ms", "instant"]),
        p("Fine", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "ct", ["-100 ct", "-50 ct", "+0 ct", "+50 ct", "+100 ct"]),
        p("Bypass all", 0.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("A freq.", 0.5f32, Some(415.299988f32), Some(466.200012f32), 0.100000001f32, "Hz", ["415.3 Hz", "427.5 Hz", "440.0 Hz", "452.9 Hz", "466.2 Hz"]),
        p("Range", 0.400000006f32, Some(220.0f32), Some(25.0f32), 1.0f32, "Hz min.", ["220 Hz min.", "170 Hz min.", "80 Hz min.", "55 Hz min.", "25 Hz min."]),
        p("C", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("C#", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("D", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("D#", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("E", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("F", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("F#", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("G", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("G#", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("A", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("A#", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("B", 1.0f32, None, None, 0.0f32, "", ["no", "no", "no", "yes", "yes"]),
        p("C off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("C# off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("D off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("D# off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("E off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("F off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("F# off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("G off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("G# off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("A off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("A# off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("B off", 0.0f32, None, None, 0.0f32, "", ["-", "-", "-", "bypassed", "bypassed"]),
        p("Formant", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Gender", 0.5f32, Some(0.5f32), Some(2.0f32), 0.00999999978f32, "", ["x0.50", "x0.71", "x1.00", "x1.41", "x2.00"]),
        p("Pitch ref.", 0.0f32, None, None, 0.0f32, "", ["left", "left", "independent", "independent", "right"]),
        p("Stereo", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Harmonize", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("MIDI", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Octaves", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Mix", 0.0f32, None, None, 0.0f32, "", ["replace", "replace", "replace", "mix", "mix"]),
        p("Vel", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Voice 1 pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Voice 2 pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Voice 3 pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Voice 4 pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("MIDI port", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Port routing", 1.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Squeeze, name: "Squeeze", params: &[
        p("Volume", 0.793749988f32, Some(0.0f32), Some(160.0f32), 1.0f32, "", ["0", "40", "80", "120", "160"]),
        p("Mix", 0.5f32, Some(0.0f32), Some(128.0f32), 1.0f32, "", ["0", "32", "64", "96", "128"]),
        p("Steps", 3.05175781e-05f32, Some(0.0f32), Some(32768.0f32), 1.0f32, "", ["0", "8192", "16384", "24576", "32768"]),
        p("Filter", 0.0f32, Some(0.0f32), Some(1.0f32), 1.0f32, "", ["0", "0", "1", "1", "1"]),
        p("Filter type", 0.0f32, Some(0.0f32), Some(4.0f32), 1.0f32, "", ["0", "1", "2", "3", "4"]),
        p("Resonance", 0.5f32, Some(0.0f32), Some(65536.0f32), 1.0f32, "", ["0", "16384", "32768", "49152", "65536"]),
        p("Cutoff", 0.5f32, Some(0.0f32), Some(65536.0f32), 1.0f32, "", ["0", "16384", "32768", "49152", "65536"]),
        p("Filter post", 0.0f32, Some(0.0f32), Some(1.0f32), 1.0f32, "", ["0", "0", "1", "1", "1"]),
        p("Relation", 0.0f32, Some(0.0f32), Some(3.0f32), 1.0f32, "", ["0", "1", "2", "2", "3"]),
        p("Impact", 0.0f32, Some(0.0f32), Some(44100.0f32), 1.0f32, "", ["0", "11025", "22050", "33075", "44100"]),
        p("Preserve", 0.170068026f32, Some(0.0f32), Some(44100.0f32), 1.0f32, "", ["0", "11025", "22050", "33075", "44100"]),
        p("Amount", 0.0f32, Some(0.0f32), Some(65536.0f32), 1.0f32, "", ["0", "16384", "32768", "49152", "65536"]),
    ] },
    EffectInfo { kind: EffectKind::VintagePhaser, name: "Vintage Phaser", params: &[
        p("Min freq.", 0.4375f32, Some(1.0f32), Some(20480.0f32), 1.0f32, "Hz", ["1 Hz", "14 Hz", "160 Hz", "1810 Hz", "20480 Hz"]),
        p("Max freq.", 0.775878906f32, Some(1.0f32), Some(20480.0f32), 1.0f32, "Hz", ["1 Hz", "14 Hz", "160 Hz", "1810 Hz", "20480 Hz"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Manual", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Manual freq.", 0.0f32, Some(1.0f32), Some(20480.0f32), 1.0f32, "Hz", ["1 Hz", "14 Hz", "160 Hz", "1810 Hz", "20480 Hz"]),
        p("HQ", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("LFO speed", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tempo sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Sine", 0.0f32, None, None, 0.0f32, "", ["triangle", "triangle", "sine", "sine", "sine"]),
        p("Tension", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Start phase", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("L/R phase", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Keep pitch", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Delay mix", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay stereo", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay time", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Delay fdbk", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay LP", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay HP", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Noise", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mono input", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Gate", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Colour gain", 0.0f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "dB", ["0.0 dB", "7.5 dB", "15.0 dB", "22.5 dB", "30.0 dB"]),
        p("Colour freq.", 0.0f32, Some(50.0f32), Some(650.0f32), 1.0f32, "Hz", ["50 Hz", "200 Hz", "350 Hz", "500 Hz", "650 Hz"]),
        p("Input HP", 0.0f32, Some(5.0f32), Some(200.0f32), 1.0f32, "Hz", ["5 Hz", "8 Hz", "29 Hz", "87 Hz", "200 Hz"]),
        p("Fdbk HP", 0.0f32, Some(5.0f32), Some(200.0f32), 1.0f32, "Hz", ["5 Hz", "8 Hz", "29 Hz", "87 Hz", "200 Hz"]),
        p("Rate 1", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Rate 2", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Depth scale", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pull-down", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Engine V2", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Drive", 0.0f32, Some(-15.0f32), Some(15.0f32), 0.100000001f32, "dB", ["-15.0 dB", "-7.5 dB", "+0.0 dB", "+7.5 dB", "+15.0 dB"]),
        p("Invert fdbk", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Vocodex, name: "Vocodex", params: &[
    ] },
    EffectInfo { kind: EffectKind::Maximus, name: "Maximus", params: &[
    ] },
    EffectInfo { kind: EffectKind::FruityLimiter, name: "Fruity Limiter", params: &[
        p("Gain", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-11.2 dB", "+0.0 dB", "+9.3 dB", "+18.1 dB"]),
        p("Saturation", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-16.0 dB", "-8.7 dB", "-3.9 dB", "+0.0 dB"]),
        p("Ceiling", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-8.7 dB", "+0.0 dB", "+6.4 dB", "+12.0 dB"]),
        p("Attack", 0.111500002f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
        p("Attack curve", 0.285714298f32, Some(1.0f32), Some(8.0f32), 1.0f32, "", ["1", "3", "5", "6", "8"]),
        p("Release", 0.5f32, Some(0.0f32), Some(2000.0f32), 0.100000001f32, "ms", ["0.0 ms", "14.9 ms", "85.5 ms", "419.6 ms", "2000.0 ms"]),
        p("Release curve", 0.285714298f32, Some(1.0f32), Some(8.0f32), 1.0f32, "", ["1", "3", "5", "6", "8"]),
        p("Sustain", 0.288199991f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
        p("Comp. threshold", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-19.6 dB", "-11.2 dB", "-5.2 dB", "+0.0 dB"]),
        p("Ratio", 0.5f32, None, None, 0.0f32, "", ["1:4.00", "1:1.37", "1:1.00", "3.3:1", "20.0:1"]),
        p("Knee", 0.5f32, Some(-100.0f32), Some(100.0f32), 0.100000001f32, "%", ["-100.0%", "-50.0%", "0.0%", "50.0%", "100.0%"]),
        p("Comp. attack", 0.0f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
        p("Comp. release", 0.666599989f32, Some(0.0f32), Some(2000.0f32), 0.100000001f32, "ms", ["0.0 ms", "14.9 ms", "85.5 ms", "419.6 ms", "2000.0 ms"]),
        p("Comp. curve", 0.0f32, Some(1.0f32), Some(8.0f32), 1.0f32, "", ["1", "3", "5", "6", "8"]),
        p("RMS window", 0.0649999976f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
        p("Gate gain", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-19.6 dB", "-11.2 dB", "-5.2 dB", "+0.0 dB"]),
        p("Gate threshold", 0.0f32, None, None, 0.0f32, "", ["-inf dB", "-19.6 dB", "-11.2 dB", "-5.2 dB", "+0.0 dB"]),
        p("Gate release", 0.41870001f32, Some(0.0f32), Some(2000.0f32), 0.100000001f32, "ms", ["0.0 ms", "14.9 ms", "85.5 ms", "419.6 ms", "2000.0 ms"]),
        p("Exact ceiling", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FruityCompressor, name: "Fruity Compressor", params: &[
        p("Threshold", 1.0f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "+0.0 dB"]),
        p("Ratio", 0.0202702694f32, Some(0.400000006f32), Some(30.0f32), 0.100000001f32, ":1", ["0.4:1", "7.8:1", "15.2:1", "22.6:1", "30.0:1"]),
        p("Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("Attack", 0.0375000015f32, Some(0.0f32), Some(400.0f32), 0.100000001f32, "ms", ["0.0 ms", "100.0 ms", "200.0 ms", "300.0 ms", "400.0 ms"]),
        p("Release", 0.049762439f32, Some(1.0f32), Some(4000.0f32), 1.0f32, "ms", ["1 ms", "1001 ms", "2001 ms", "3000 ms", "4000 ms"]),
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Hard", "Vintage", "Hard/R", "Medium/R", "Soft/R"]),
        p("Look-ahead", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FruityWaveShaper, name: "Fruity WaveShaper", params: &[
        p("Pre amp", 0.5f32, Some(-9.5f32), Some(7.4000001f32), 0.100000001f32, "dB", ["-9.5 dB", "-4.3 dB", "+0.0 dB", "+3.8 dB", "+7.4 dB"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Post gain", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "+0.0 dB"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["Off", "x2", "x4", "x8", "x16"]),
        p("HQ", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Smooth", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Center", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Unipolar", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FruitySoftClipper, name: "Fruity Soft Clipper", params: &[
        p("Threshold", 0.785714269f32, Some(-42.0999985f32), Some(-0.100000001f32), 0.100000001f32, "dB", ["-42.1 dB", "-11.8 dB", "-6.0 dB", "-2.5 dB", "-0.1 dB"]),
        p("Post", 0.800000012f32, None, None, 0.0f32, "", ["-inf dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "+5.6 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Reeverb2, name: "Reeverb 2", params: &[
        p("Low cut", 0.0187856425f32, None, None, 0.0f32, "", ["off", "764 Hz", "1510 Hz", "2255 Hz", "3000 Hz"]),
        p("High cut", 0.16203703f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "off"]),
        p("Predelay", 0.0f32, None, None, 0.0f32, "", ["0 ms / 0:00 beats", "250 ms / 2:00 beats", "500 ms / 4:00 beats", "750 ms / 6:00 beats", "1000 ms / 8:00 beats"]),
        p("Room size", 0.49494949f32, Some(1.0f32), Some(100.0f32), 1.0f32, "", ["1", "26", "51", "75", "100"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Decay", 0.0703517571f32, Some(0.100000001f32), Some(20.0f32), 0.100000001f32, "s", ["0.1 s", "5.1 s", "10.1 s", "15.0 s", "20.0 s"]),
        p("High damping", 0.16203703f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "off"]),
        p("Bass mult.", 0.285714298f32, Some(0.200000003f32), Some(3.0f32), 0.00999999978f32, "", ["x0.20", "x0.90", "x1.60", "x2.30", "x3.00"]),
        p("Crossover", 0.240506336f32, Some(25.0f32), Some(2000.0f32), 1.0f32, "Hz", ["25 Hz", "519 Hz", "1013 Hz", "1506 Hz", "2000 Hz"]),
        p("Stereo sep.", 0.5f32, Some(-64.0f32), Some(64.0f32), 1.0f32, "", ["-64", "-32", "0", "32", "64"]),
        p("Dry", 0.800000012f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("Early ref.", 0.400000006f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("Wet", 0.400000006f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("Mod speed", 0.333984375f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod depth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tempo predelay", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mid/side input", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Reeverb1, name: "Reeverb", params: &[
        p("Low cut", 0.0190734863f32, None, None, 0.0f32, "", ["off", "764 Hz", "1509 Hz", "2254 Hz", "3000 Hz"]),
        p("High cut", 0.164794922f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "off"]),
        p("Predelay", 0.0f32, Some(0.0f32), Some(250.0f32), 1.0f32, "ms", ["0 ms", "62 ms", "125 ms", "188 ms", "250 ms"]),
        p("Room size", 0.396728516f32, Some(1.0f32), Some(100.0f32), 1.0f32, "", ["1", "25", "50", "75", "100"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Color", 0.5f32, None, None, 0.0f32, "", ["Brighter", "Bright", "Flat", "Warm", "Warmer"]),
        p("Decay", 0.0717163086f32, Some(0.100000001f32), Some(20.0f32), 0.100000001f32, "s", ["0.1 s", "5.0 s", "10.0 s", "15.0 s", "20.0 s"]),
        p("High damping", 0.164794922f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "off"]),
        p("Dry", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Wet", 0.200195312f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityDelay2, name: "Fruity Delay 2", params: &[
        p("Input pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Input volume", 0.800000012f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "63%", "94%", "125%"]),
        p("Dry", 0.800000012f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "63%", "94%", "125%"]),
        p("Feedback", 0.503937006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Time", 0.186440676f32, None, None, 0.0f32, "", ["0:01", "4:01", "8:01", "12:00", "16:00"]),
        p("Stereo offset", 0.5f32, Some(-500.0f32), Some(500.0f32), 0.100000001f32, "ms", ["-500.0 ms", "-15.3 ms", "0.0 ms", "15.3 ms", "500.0 ms"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Normal", "Invert", "Invert", "Ping pong", "Ping pong"]),
        p("Cutoff", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityDelay3, name: "Fruity Delay 3", params: &[
        p("Send", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay type", 0.333333343f32, None, None, 0.0f32, "", ["Fake stereo", "True stereo", "Ping pong", "Ping pong", "Off"]),
        p("Tempo sync", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Keep pitch", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Time", 0.249022171f32, None, None, 0.0f32, "", ["0:01 (1 ms unsynced)", "4:01 (27 ms unsynced)", "8:01 (150 ms unsynced)", "12:00 (448 ms unsynced)", "16:00 (1000 ms unsynced)"]),
        p("Time R / pan", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Time smoothing", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Stereo spread", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod rate", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod amount", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Cutoff mod", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffusion", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffusion spread", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Saturation type", 1.0f32, None, None, 0.0f32, "", ["Limit", "Limit", "Saturate", "Saturate", "Saturate"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Filter mode", 0.0f32, None, None, 0.0f32, "", ["Low pass", "High pass", "Band pass", "Band pass", "Off"]),
        p("Cutoff", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Resonance", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Distortion", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Hardness", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Symmetry", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Rate reduce", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Bit reduce", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Colour", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Dry", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::StereoShaper, name: "Stereo Shaper", params: &[
        p("R > L", 0.5f32, Some(-400.0f32), Some(400.0f32), 1.0f32, "%", ["-400%", "-100%", "0%", "100%", "400%"]),
        p("Left", 0.75f32, Some(-400.0f32), Some(400.0f32), 1.0f32, "%", ["-400%", "-100%", "0%", "100%", "400%"]),
        p("Right", 0.75f32, Some(-400.0f32), Some(400.0f32), 1.0f32, "%", ["-400%", "-100%", "0%", "100%", "400%"]),
        p("L > R", 0.5f32, Some(-400.0f32), Some(400.0f32), 1.0f32, "%", ["-400%", "-100%", "0%", "100%", "400%"]),
        p("Delay", 0.5f32, None, None, 0.0f32, "", ["L 500.0 ms", "L 15.3 ms", "off", "R 15.3 ms", "R 500.0 ms"]),
        p("Phase", 0.5f32, None, None, 0.0f32, "", ["L 10 Hz", "L 317 Hz", "off", "R 317 Hz", "R 10 Hz"]),
        p("Effects post", 0.0f32, None, None, 0.0f32, "", ["pre", "pre", "post", "post", "post"]),
        p("Difference", 0.0f32, None, None, 0.0f32, "", ["output", "output", "difference", "difference", "difference"]),
    ] },
    EffectInfo { kind: EffectKind::StereoEnhancer, name: "Stereo Enhancer", params: &[
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "0% ", "50% R", "100% R"]),
        p("Volume", 0.800000012f32, Some(-180.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-180.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Separation", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Phase offset", 0.5f32, None, None, 0.0f32, "", ["L 500.0 ms", "L 15.3 ms", "off", "R 15.3 ms", "R 500.0 ms"]),
        p("Effects post", 1.0f32, None, None, 0.0f32, "", ["pre", "pre", "post", "post", "post"]),
        p("Invert", 0.0f32, None, None, 0.0f32, "", ["none", "invert L", "invert L", "invert R", "invert R"]),
    ] },
    EffectInfo { kind: EffectKind::TransientProcessor, name: "Transient Processor", params: &[
        p("Attack", 0.5f32, Some(-100.0f32), Some(100.0f32), 0.100000001f32, "%", ["-100.0%", "-50.0%", "0.0%", "50.0%", "100.0%"]),
        p("Drive", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Release", 0.5f32, Some(-100.0f32), Some(100.0f32), 0.100000001f32, "%", ["-100.0%", "-50.0%", "0.0%", "50.0%", "100.0%"]),
        p("Gain", 0.5f32, Some(-9.0f32), Some(9.0f32), 0.100000001f32, "dB", ["-9.0 dB", "-4.5 dB", "0.0 dB", "4.5 dB", "9.0 dB"]),
        p("Attack shape", 0.5f32, None, None, 0.0f32, "", ["Sharp", "Mid", "Mid", "Slow", "Slow"]),
        p("Release shape", 0.5f32, None, None, 0.0f32, "", ["Sharp", "Mid", "Mid", "Slow", "Slow"]),
        p("Split freq.", 0.5f32, Some(5.0f32), Some(1000.0f32), 0.100000001f32, "Hz", ["5.0 Hz", "67.2 Hz", "253.8 Hz", "564.7 Hz", "1000.0 Hz"]),
        p("Split balance", 0.5f32, None, None, 0.0f32, "", ["100% Dry/0% Wet", "100% Dry/50% Wet", "100% Dry/100% Wet", "50% Dry/100% Wet", "0% Dry/100% Wet"]),
        p("On", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Spreader, name: "Spreader", params: &[
        p("Width", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Separation", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Low bypass", 0.00999999978f32, Some(10.0f32), Some(10000.0f32), 1.0f32, "Hz", ["10 Hz", "250 Hz", "500 Hz", "5250 Hz", "10000 Hz"]),
        p("Mono bass", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Enable", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FruityChorus, name: "Fruity Chorus", params: &[
        p("Delay", 0.5f32, Some(0.0500000007f32), Some(30.0f32), 0.00999999978f32, "ms", ["0.05 ms", "7.54 ms", "15.03 ms", "22.51 ms", "30.00 ms"]),
        p("Depth", 0.449999988f32, Some(0.0f32), Some(20.4799995f32), 0.00999999978f32, "ms", ["0.00 ms", "5.12 ms", "10.24 ms", "15.36 ms", "20.48 ms"]),
        p("Stereo", 0.333007812f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("LFO 1 freq", 0.300000012f32, Some(0.0f32), Some(5.0f32), 0.00100000005f32, "Hz", ["0.000 Hz", "0.312 Hz", "1.250 Hz", "2.812 Hz", "5.000 Hz"]),
        p("LFO 2 freq", 0.5f32, Some(0.0f32), Some(5.0f32), 0.00100000005f32, "Hz", ["0.000 Hz", "0.312 Hz", "1.250 Hz", "2.812 Hz", "5.000 Hz"]),
        p("LFO 3 freq", 0.699999988f32, Some(0.0f32), Some(5.0f32), 0.00100000005f32, "Hz", ["0.000 Hz", "0.312 Hz", "1.250 Hz", "2.812 Hz", "5.000 Hz"]),
        p("LFO 1 wave", 0.0224609375f32, None, None, 0.0f32, "", ["parabola", "parabola", "sharp", "sine", "sharp sine"]),
        p("LFO 2 wave", 0.0f32, None, None, 0.0f32, "", ["parabola", "parabola", "sharp", "sine", "sharp sine"]),
        p("LFO 3 wave", 0.0f32, None, None, 0.0f32, "", ["parabola", "parabola", "sharp", "sine", "sharp sine"]),
        p("Cross type", 0.0f32, None, None, 0.0f32, "", ["high", "high", "low", "low", "low"]),
        p("Cross cutoff", 0.5f32, Some(8.0f32), Some(12544.0f32), 1.0f32, "Hz", ["8 Hz", "51 Hz", "320 Hz", "2004 Hz", "12544 Hz"]),
        p("Wet only", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::HyperChorus, name: "Hyper Chorus", params: &[
        p("Delay", 0.400000006f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("Mod rate", 0.400000006f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("Mod amount", 0.400000006f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("Movement", 0.300000012f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("Movement speed", 0.300000012f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
        p("ArachnaChor mode", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Low pass", 1.0f32, Some(714.0f32), Some(22000.0f32), 1.0f32, "Hz", ["714 Hz", "1682 Hz", "3963 Hz", "9338 Hz", "22000 Hz"]),
        p("High pass", 0.0f32, None, None, 0.0f32, "", ["off", "37 Hz", "114 Hz", "353 Hz", "1090 Hz"]),
        p("Dry/wet", 0.5f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% wet", ["0.0% wet", "25.0% wet", "50.0% wet", "75.0% wet", "100.0% wet"]),
        p("LFO phase difference", 0.100000001f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "", ["0.0", "25.0", "50.0", "75.0", "100.0"]),
    ] },
    EffectInfo { kind: EffectKind::VintageChorus, name: "Vintage Chorus", params: &[
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Chorus 1", "Chorus 2", "Chorus 2", "custom", "custom"]),
        p("Link Chorus 1&2", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("LFO speed", 0.19999674f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.00 Hz", "0.63 Hz", "2.50 Hz", "5.62 Hz", "10.00 Hz"]),
        p("LFO wave", 0.0f32, None, None, 0.0f32, "", ["triangle", "triangle", "sine", "sine", "sine"]),
        p("LFO L/R phase", 0.5f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Delay time 1", 0.00999999978f32, Some(0.200000003f32), Some(10.0f32), 0.00999999978f32, "ms", ["0.20 ms", "2.65 ms", "5.10 ms", "7.55 ms", "10.00 ms"]),
        p("Delay time 2", 0.5f32, Some(0.200000003f32), Some(10.0f32), 0.00999999978f32, "ms", ["0.20 ms", "2.65 ms", "5.10 ms", "7.55 ms", "10.00 ms"]),
        p("Wet/dry mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "% wet", ["0% wet", "25% wet", "50% wet", "75% wet", "100% wet"]),
        p("Mono input", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Wet polarity", 0.0f32, None, None, 0.0f32, "", ["normal", "normal", "inverted", "inverted", "inverted"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Wet HP freq", 0.5f32, Some(10.0f32), Some(170.0f32), 1.0f32, "Hz", ["10 Hz", "20 Hz", "50 Hz", "100 Hz", "170 Hz"]),
        p("Gain", 0.0f32, Some(0.0f32), Some(12.0f32), 0.100000001f32, "dB", ["0.0 dB", "3.0 dB", "6.0 dB", "9.0 dB", "12.0 dB"]),
        p("Hiss", 0.5f32, None, None, 0.0f32, "", ["off", "-77.5 dB", "-65.0 dB", "-52.5 dB", "-40.0 dB"]),
        p("Noise gate", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("LFO sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("LFO start phase", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
    ] },
    EffectInfo { kind: EffectKind::FruityPanOMatic, name: "Fruity PanOMatic", params: &[
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "Centre", "50% R", "100% R"]),
        p("Volume", 0.800000012f32, None, None, 0.0f32, "", ["-inf dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "+5.6 dB"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Triangle", "Triangle", "Square", "Square"]),
        p("LFO target", 0.0f32, None, None, 0.0f32, "", ["Off", "Pan", "Pan", "Volume", "Volume"]),
        p("LFO amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("LFO speed", 0.5f32, Some(3450.65991f32), Some(0.0500000007f32), 0.00999999978f32, "s", ["3450.66 s", "281.63 s", "21.33 s", "1.38 s", "0.05 s"]),
    ] },
    EffectInfo { kind: EffectKind::FruityBalance, name: "Fruity Balance", params: &[
        p("Balance", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "Centre", "50% R", "100% R"]),
        p("Volume", 0.800000012f32, None, None, 0.0f32, "", ["-inf dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "+5.6 dB"]),
    ] },
    EffectInfo { kind: EffectKind::FruityBloodOverdrive, name: "Fruity Blood Overdrive", params: &[
        p("Pre band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Color", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pre amp", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("x100", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Post filter", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Post gain", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::GrossBeat, name: "Gross Beat", params: &[
        p("Time slot", 0.0f32, Some(1.0f32), Some(36.0f32), 1.0f32, "", ["slot 1", "slot 10", "slot 19", "slot 27", "slot 36"]),
        p("Volume slot", 0.0f32, Some(1.0f32), Some(36.0f32), 1.0f32, "", ["slot 1", "slot 10", "slot 19", "slot 27", "slot 36"]),
        p("Time mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Volume mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Attack", 0.176499993f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.7 ms", "21.4 ms", "104.9 ms", "500.0 ms"]),
        p("Release", 0.5f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.5 ms", "42.8 ms", "209.8 ms", "1000.0 ms"]),
        p("Tension", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Hold", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Time offset (scratching)", 0.0f32, None, None, 0.0f32, "", ["on", "on", "on", "on", "off"]),
    ] },
    EffectInfo { kind: EffectKind::FruityDelayBank, name: "Fruity Delay Bank", params: &[
        p("Dry", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Output", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Input", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Feedback", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityMultiband, name: "Fruity Multiband Compressor", params: &[
        p("Output gain", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-7.7 dB", "+0.0 dB", "+5.2 dB", "+9.5 dB"]),
        p("Limiter", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Linear phase", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("High mode", 0.0f32, None, None, 0.0f32, "", ["compress", "off", "off", "bypass", "bypass"]),
        p("High crossover", 0.84984982f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "160 Hz", "1118 Hz", "5321 Hz", "20000 Hz"]),
        p("High gain", 0.333328247f32, None, None, 0.0f32, "", ["-inf dB", "-3.3 dB", "+5.2 dB", "+11.5 dB", "+16.9 dB"]),
        p("High threshold", 0.699996948f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("High ratio", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("High attack", 0.0990990996f32, Some(0.100000001f32), Some(100.099998f32), 0.100000001f32, "ms", ["0.1 ms", "25.1 ms", "50.1 ms", "75.0 ms", "100.1 ms"]),
        p("High release", 0.0909090936f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "258 ms", "505 ms", "752 ms", "1000 ms"]),
        p("High knee", 0.800003052f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mid mode", 0.0f32, None, None, 0.0f32, "", ["compress", "off", "off", "bypass", "bypass"]),
        p("Mid upper crossover", 0.84984982f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "160 Hz", "1118 Hz", "5321 Hz", "20000 Hz"]),
        p("Mid lower crossover", 0.32432431f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "160 Hz", "1118 Hz", "5321 Hz", "20000 Hz"]),
        p("Mid gain", 0.333328247f32, None, None, 0.0f32, "", ["-inf dB", "-3.3 dB", "+5.2 dB", "+11.5 dB", "+16.9 dB"]),
        p("Mid threshold", 0.745773315f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Mid ratio", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mid attack", 0.0990990996f32, Some(0.100000001f32), Some(100.099998f32), 0.100000001f32, "ms", ["0.1 ms", "25.1 ms", "50.1 ms", "75.0 ms", "100.1 ms"]),
        p("Mid release", 0.0909090936f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "258 ms", "505 ms", "752 ms", "1000 ms"]),
        p("Mid knee", 0.800003052f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low mode", 0.0f32, None, None, 0.0f32, "", ["compress", "off", "off", "bypass", "bypass"]),
        p("Low crossover", 0.32432431f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "160 Hz", "1118 Hz", "5321 Hz", "20000 Hz"]),
        p("Low gain", 0.333328247f32, None, None, 0.0f32, "", ["-inf dB", "-3.3 dB", "+5.2 dB", "+11.5 dB", "+16.9 dB"]),
        p("Low threshold", 0.699996948f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Low ratio", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low attack", 0.0990990996f32, Some(0.100000001f32), Some(100.099998f32), 0.100000001f32, "ms", ["0.1 ms", "25.1 ms", "50.1 ms", "75.0 ms", "100.1 ms"]),
        p("Low release", 0.0909090936f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "ms", ["10 ms", "258 ms", "505 ms", "752 ms", "1000 ms"]),
        p("Low knee", 0.800003052f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFastDist, name: "Fruity Fast Dist", params: &[
        p("Pre amp", 0.5f32, Some(-12.6999998f32), Some(11.0f32), 0.100000001f32, "dB", ["-12.7 dB", "-6.0 dB", "+0.0 dB", "+5.6 dB", "+11.0 dB"]),
        p("Threshold", 1.0f32, Some(1.0f32), Some(10.0f32), 1.0f32, "", ["1", "3", "6", "8", "10"]),
        p("Type", 0.0f32, None, None, 0.0f32, "", ["A", "A", "B", "B", "B"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Post gain", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "+0.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFlangus, name: "Fruity Flangus", params: &[
        p("Order", 0.375f32, Some(1.0f32), Some(9.0f32), 1.0f32, "", ["1", "3", "5", "7", "9"]),
        p("Depth", 0.5f32, Some(0.0f32), Some(24.7999992f32), 0.100000001f32, "ms", ["0.0 ms", "2.0 ms", "5.7 ms", "12.5 ms", "24.8 ms"]),
        p("Speed", 0.75f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay", 0.0625f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "ms", ["0.0 ms", "8.2 ms", "23.2 ms", "50.4 ms", "100.0 ms"]),
        p("Spread", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Cross", 0.375f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Dry", 0.875f32, None, None, 0.0f32, "", ["-+0.0 dB", "--12.7 dB", "-inf dB", "-12.7 dB", "+0.0 dB"]),
        p("Wet", 0.875f32, None, None, 0.0f32, "", ["-+0.0 dB", "--12.7 dB", "-inf dB", "-12.7 dB", "+0.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFlanger, name: "Fruity Flanger", params: &[
        p("Delay", 0.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "1.25 ms", "3.33 ms", "7.50 ms", "20.00 ms"]),
        p("Depth", 0.400000006f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "1.25 ms", "3.33 ms", "7.50 ms", "20.00 ms"]),
        p("Rate", 0.400000006f32, Some(0.0f32), Some(5.0f32), 0.00100000005f32, "Hz", ["0.000 Hz", "0.161 Hz", "0.455 Hz", "1.154 Hz", "5.000 Hz"]),
        p("Phase", 0.327777773f32, Some(0.0f32), Some(360.0f32), 1.0f32, "°", ["0°", "90°", "180°", "270°", "360°"]),
        p("Damp", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Shape", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Feed", 0.230000004f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Invert feed", 0.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Invert wet", 1.0f32, None, None, 0.0f32, "", ["off", "off", "off", "on", "on"]),
        p("Dry", 0.699999988f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Wet", 0.600000024f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Cross", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::LuxeVerb, name: "LuxeVerb", params: &[
        p("Input wet gain", 0.640952408f32, Some(-60.0f32), Some(15.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-22.5 dB", "-7.0 dB", "5.0 dB", "15.0 dB"]),
        p("Input high cut", 0.648847699f32, Some(40.0f32), Some(20000.0f32), 1.0f32, "Hz", ["40 Hz", "7961 Hz", "12614 Hz", "16517 Hz", "20000 Hz"]),
        p("Input low cut", 0.0f32, Some(20.0f32), Some(5000.0f32), 1.0f32, "Hz", ["20 Hz", "331 Hz", "1265 Hz", "2821 Hz", "5000 Hz"]),
        p("Reverb", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Decay", 0.650886059f32, Some(0.25f32), Some(20.0f32), 0.00999999978f32, "s", ["0.25 s", "0.87 s", "3.74 s", "9.87 s", "20.00 s"]),
        p("Pre-delay", 0.000199999995f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "31.2 ms", "125.0 ms", "281.2 ms", "500.0 ms"]),
        p("Pre-delay (sync)", 0.249022171f32, Some(0.0f32), Some(16.0f32), 0.00999999978f32, "/ 16", ["0.00 / 16", "4.01 / 16", "8.01 / 16", "11.99 / 16", "16.00 / 16"]),
        p("Brightness", 0.850000024f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Character", 0.5f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Size", 0.191919193f32, Some(1.0f32), Some(100.0f32), 1.0f32, "m", ["1 m", "26 m", "51 m", "75 m", "100 m"]),
        p("Mod frequency", 0.100000001f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "Hz", ["0.00 Hz", "0.25 Hz", "0.50 Hz", "0.75 Hz", "1.00 Hz"]),
        p("Mod amount", 0.100000001f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Freeze mode", 0.0f32, None, None, 0.0f32, "", ["normal", "freeze", "freeze", "sustain", "sustain"]),
        p("High quality", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feedback", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feedback pitch", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "st", ["-12.0 st", "-6.0 st", "+0.0 st", "+6.0 st", "+12.0 st"]),
        p("Feedback delay", 0.198396787f32, Some(1.0f32), Some(500.0f32), 0.100000001f32, "ms", ["1.0 ms", "125.8 ms", "250.5 ms", "375.3 ms", "500.0 ms"]),
        p("Feedback delay (sync)", 0.249022171f32, Some(0.0f32), Some(16.0f32), 0.00999999978f32, "/ 16", ["0.00 / 16", "4.01 / 16", "8.01 / 16", "11.99 / 16", "16.00 / 16"]),
        p("Feedback gain", 0.699999988f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Feedback high cut", 0.341164649f32, Some(20.0f32), Some(5000.0f32), 1.0f32, "Hz", ["20 Hz", "331 Hz", "1265 Hz", "2821 Hz", "5000 Hz"]),
        p("Feedback low cut", 0.0f32, Some(20.0f32), Some(5000.0f32), 1.0f32, "Hz", ["20 Hz", "331 Hz", "1265 Hz", "2821 Hz", "5000 Hz"]),
        p("Feedback reverb mix", 1.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Envelope scale", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "0.00", "0.50", "1.00"]),
        p("Envelope threshold", 0.333333343f32, Some(-60.0f32), Some(0.0f32), 0.00999999978f32, "dB", ["-60.00 dB", "-45.00 dB", "-30.00 dB", "-15.00 dB", "0.00 dB"]),
        p("Envelope attack", 0.0f32, Some(50.0f32), Some(1000.0f32), 1.0f32, "ms", ["50 ms", "288 ms", "525 ms", "763 ms", "1000 ms"]),
        p("Envelope decay", 0.368421048f32, Some(50.0f32), Some(1000.0f32), 1.0f32, "ms", ["50 ms", "288 ms", "525 ms", "763 ms", "1000 ms"]),
        p("Envelope offset", 0.5f32, Some(-0.5f32), Some(0.5f32), 0.00999999978f32, "", ["-0.50", "-0.25", "0.00", "0.25", "0.50"]),
        p("Envelope mode", 0.5f32, None, None, 0.0f32, "", ["env → off", "env → wet", "env → wet", "env → decay", "env → decay"]),
        p("Envelope sidechain", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Envelope low cut", 0.141919196f32, Some(20.0f32), Some(2000.0f32), 1.0f32, "Hz", ["20 Hz", "144 Hz", "515 Hz", "1134 Hz", "2000 Hz"]),
        p("Envelope smoothing", 0.0f32, Some(1.0f32), Some(100.0f32), 0.100000001f32, "ms", ["1.0 ms", "25.8 ms", "50.5 ms", "75.3 ms", "100.0 ms"]),
        p("Dry level", 0.640952408f32, Some(-60.0f32), Some(15.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-22.5 dB", "-7.0 dB", "5.0 dB", "15.0 dB"]),
        p("Wet level", 0.640952408f32, Some(-60.0f32), Some(15.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-22.5 dB", "-7.0 dB", "5.0 dB", "15.0 dB"]),
        p("Peak frequency", 0.771686733f32, Some(40.0f32), Some(10000.0f32), 1.0f32, "Hz", ["40 Hz", "662 Hz", "2530 Hz", "5642 Hz", "10000 Hz"]),
        p("Peak gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.00999999978f32, "", ["-18.00", "-9.00", "0.00", "9.00", "18.00"]),
        p("Peak Q", 0.368643224f32, Some(0.25f32), Some(5.0f32), 0.00999999978f32, "", ["0.25", "1.44", "2.63", "3.81", "5.00"]),
        p("Stereo width", 0.625f32, Some(0.0f32), Some(2.0f32), 0.00999999978f32, "", ["0.00", "0.50", "1.00", "1.50", "2.00"]),
        p("Limiter", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Pitch type", 0.0f32, None, None, 0.0f32, "", ["feedback", "feedback", "feed-forward", "feed-forward", "feed-forward"]),
        p("Feed-forward unpitched", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Feed-forward pitch 1", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "st", ["-24.0 st", "-12.0 st", "+0.0 st", "+12.0 st", "+24.0 st"]),
        p("Feed-forward pitch 2", 0.916666687f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "st", ["-24.0 st", "-12.0 st", "+0.0 st", "+12.0 st", "+24.0 st"]),
        p("Feed-forward amount 1", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Feed-forward amount 2", 0.0199999996f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Feed-forward delay 1", 0.198396787f32, Some(1.0f32), Some(500.0f32), 0.100000001f32, "ms", ["1.0 ms", "125.8 ms", "250.5 ms", "375.3 ms", "500.0 ms"]),
        p("Feed-forward delay 1 (sync)", 0.249022171f32, Some(0.0f32), Some(16.0f32), 0.00999999978f32, "/ 16", ["0.00 / 16", "4.01 / 16", "8.01 / 16", "11.99 / 16", "16.00 / 16"]),
        p("Feed-forward delay 2", 1.0f32, Some(1.0f32), Some(500.0f32), 0.100000001f32, "ms", ["1.0 ms", "125.8 ms", "250.5 ms", "375.2 ms", "500.0 ms"]),
        p("Feed-forward delay 2 (sync)", 0.249022171f32, Some(0.0f32), Some(16.0f32), 0.00999999978f32, "/ 16", ["0.00 / 16", "4.01 / 16", "8.01 / 16", "11.99 / 16", "16.00 / 16"]),
        p("Pre-delay sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feedback delay sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feed-forward delay 1 sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feed-forward delay 2 sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Space engine", 0.0f32, None, None, 0.0f32, "", ["LuxeVerb", "LuxeVerb", "Space", "Space", "Space"]),
        p("Space style", 0.0f32, None, None, 0.0f32, "", ["Modern", "Vintage", "Vintage", "Plate", "Plate"]),
        p("Space", 0.5f32, Some(0.300000012f32), Some(10.0f32), 0.00999999978f32, "s", ["0.30 s", "1.00 s", "2.50 s", "4.69 s", "10.00 s"]),
        p("Decay rate", 0.5f32, Some(25.0f32), Some(400.0f32), 1.0f32, "%", ["25%", "50%", "100%", "200%", "400%"]),
        p("Distance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Space brightness", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Space character", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Thickness", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Space width", 0.699999988f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Space pre-delay", 0.0f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "7.8 ms", "62 ms", "211 ms", "500 ms"]),
        p("Space mix", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low decay", 0.5f32, Some(0.25f32), Some(4.0f32), 0.00999999978f32, "", ["x0.25", "x0.50", "x1.00", "x2.00", "x4.00"]),
        p("Low decay freq.", 0.5f32, Some(20.0f32), Some(2000.0f32), 1.0f32, "Hz", ["20 Hz", "63 Hz", "200 Hz", "632 Hz", "2000 Hz"]),
        p("High decay", 0.5f32, Some(0.25f32), Some(4.0f32), 0.00999999978f32, "", ["x0.25", "x0.50", "x1.00", "x2.00", "x4.00"]),
        p("High decay freq.", 0.56370002f32, None, None, 0.0f32, "", ["500 Hz", "1.3 kHz", "3.2 kHz", "8.0 kHz", "20.0 kHz"]),
    ] },
    EffectInfo { kind: EffectKind::Convolver, name: "Fruity Convolver", params: &[
        p("Dry", 1.0f32, None, None, 0.0f32, "", ["-INFdB", "-21.7dB", "-12.7dB", "-6.0dB", "0.0dB"]),
        p("Wet", 1.0f32, None, None, 0.0f32, "", ["-INFdB", "-46.7dB", "-30.3dB", "-15.0dB", "0.0dB"]),
        p("Input separation", 0.5f32, None, None, 0.0f32, "", ["100% separated", "50% separated", "Original", "50% merged", "100% merged"]),
        p("Wet separation", 0.5f32, None, None, 0.0f32, "", ["100% separated", "50% separated", "Original", "50% merged", "100% merged"]),
    ] },
    EffectInfo { kind: EffectKind::Equo, name: "EQUO", params: &[
        p("Band shift", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "bands", ["-30.00 bands", "-15.00 bands", "+0.00 bands", "+15.00 bands", "+30.00 bands"]),
        p("Band mix", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Morph", 0.0f32, Some(1.0f32), Some(8.0f32), 0.00999999978f32, "", ["bank 1.00", "bank 2.75", "bank 4.50", "bank 6.25", "bank 8.00"]),
        p("Smoothness", 0.166015625f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Volume", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-12.7 dB", "+0.0 dB", "+11.0 dB", "+21.6 dB"]),
        p("Bandwidth", 0.166666672f32, Some(80.0f32), Some(500.0f32), 1.0f32, "%", ["80%", "185%", "290%", "395%", "500%"]),
        p("Oversample", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Add mode", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Send only", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FlPitchShifter, name: "Pitch Shifter", params: &[
        p("Pitch", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.00999999978f32, "st", ["-12.00 st", "-6.00 st", "+0.00 st", "+6.00 st", "+12.00 st"]),
        p("Formant", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.00999999978f32, "st", ["-12.00 st", "-6.00 st", "+0.00 st", "+6.00 st", "+12.00 st"]),
        p("Channel", 0.0f32, None, None, 0.0f32, "", ["left", "right", "right", "left + right", "left + right"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Duration", 0.5f32, Some(20.0f32), Some(150.0f32), 1.0f32, "ms", ["20 ms", "52 ms", "85 ms", "118 ms", "150 ms"]),
        p("Density", 0.25f32, Some(100.0f32), Some(500.0f32), 1.0f32, "%", ["100%", "200%", "300%", "400%", "500%"]),
        p("Jitter", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Random", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay", 1.0f32, Some(1.0f32), Some(1000.0f32), 1.0f32, "ms", ["1 ms", "251 ms", "501 ms", "750 ms", "1000 ms"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay mode", 0.0f32, None, None, 0.0f32, "", ["off", "post", "pre", "pre", "no shift"]),
        p("Formant correction", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pitch mode", 0.0f32, None, None, 0.0f32, "", ["relative", "C4", "C5", "C5", "C6"]),
        p("Granular", 0.0f32, None, None, 0.0f32, "", ["FFT", "FFT", "granular", "granular", "granular"]),
        p("Accurate detector", 0.0f32, None, None, 0.0f32, "", ["fast", "fast", "accurate", "accurate", "accurate"]),
        p("Tempo sync", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FrequencySplitter, name: "Frequency Splitter", params: &[
        p("Low/mid freq.", 0.302124023f32, Some(30.0f32), Some(16000.0f32), 0.100000001f32, "Hz", ["30.0 Hz", "144.2 Hz", "692.8 Hz", "3329.4 Hz", "16000.0 Hz"]),
        p("Mid/high freq.", 0.733413696f32, Some(30.0f32), Some(16000.0f32), 0.100000001f32, "Hz", ["30.0 Hz", "144.2 Hz", "692.8 Hz", "3329.4 Hz", "16000.0 Hz"]),
        p("Low/mid slope", 0.428571433f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "36 dB/oct", "72 dB/oct", "96 dB/oct"]),
        p("Mid/high slope", 0.428571433f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "36 dB/oct", "72 dB/oct", "96 dB/oct"]),
        p("FFT mode", 0.0f32, None, None, 0.0f32, "", ["Normal", "Normal", "Normal", "FFT", "FFT"]),
        p("3 bands", 1.0f32, Some(2.0f32), Some(3.0f32), 1.0f32, "", ["2", "2", "3", "3", "3"]),
        p("FFT quality", 0.400000006f32, None, None, 0.0f32, "", ["Lowest (512 samples)", "Low (1024 samples)", "Medium (2048 samples)", "Higher (8192 samples)", "Highest (16384 samples)"]),
        p("FFT fade", 0.699157715f32, Some(2.0f32), Some(200.0f32), 0.100000001f32, "ms", ["2.0 ms", "6.3 ms", "20.0 ms", "63.2 ms", "200.0 ms"]),
        p("Low send", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("Mid send", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("High send", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("Low level", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("Mid level", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("High level", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "13.0 dB", "18.0 dB"]),
        p("Low send mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mid send mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High send mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Low mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mid mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Low send solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mid send solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High send solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Low solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mid solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Out: low", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Out: mid", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Out: high", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFastLP, name: "Fruity Fast LP", params: &[
        p("Cutoff", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Resonance", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFreeFilter, name: "Fruity Free Filter", params: &[
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Low pass", "Band pass", "Notch", "Peaking", "High shelf"]),
        p("Frequency", 0.5f32, Some(10.0f32), Some(16000.0f32), 1.0f32, "Hz", ["10 Hz", "357 Hz", "1457 Hz", "4944 Hz", "16000 Hz"]),
        p("Q", 0.165039062f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Gain", 0.66015625f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Center", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FruityFilter, name: "Fruity Filter", params: &[
        p("Cutoff", 1.0f32, Some(0.0f32), Some(7350.0f32), 1.0f32, "Hz", ["0 Hz", "353 Hz", "1152 Hz", "2974 Hz", "7350 Hz"]),
        p("Resonance", 0.200195312f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low pass", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Band pass", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("High pass", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("x2", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Center", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::Hardcore, name: "Hardcore", params: &[
        p("Input level", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Output level", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("EQ on", 0.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("EQ band 1", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 2", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 3", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 4", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 5", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 6", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 7", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("EQ band 8", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-4.5 dB", "+0.0 dB", "+4.5 dB", "+18.0 dB"]),
        p("Cabinet", 0.0f32, None, None, 0.0f32, "", ["None", "Model E", "Model J", "Model O", "Model T"]),
        p("(unused 12)", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 knob 1", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 knob 2", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 knob 3", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 knob 4", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 knob 5", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 2 knob 1", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 2 knob 2", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 2 knob 3", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 2 knob 4", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 2 knob 5", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 3 knob 1", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 3 knob 2", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 3 knob 3", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 3 knob 4", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 3 knob 5", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 4 knob 1", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 4 knob 2", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 4 knob 3", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 4 knob 4", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 4 knob 5", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 5 knob 1", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 5 knob 2", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 5 knob 3", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 5 knob 4", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 5 knob 5", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("(unused 38)", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 on", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("Box 2 on", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("Box 3 on", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("Box 4 on", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("Box 5 on", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("(unused 44)", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Box 1 pedal", 0.0f32, None, None, 0.0f32, "", ["Empty", "Flanger", "Delay", "Equalizer", "Tubedrive"]),
        p("Box 2 pedal", 0.0f32, None, None, 0.0f32, "", ["Empty", "Flanger", "Delay", "Equalizer", "Tubedrive"]),
        p("Box 3 pedal", 0.0f32, None, None, 0.0f32, "", ["Empty", "Flanger", "Delay", "Equalizer", "Tubedrive"]),
        p("Box 4 pedal", 0.0f32, None, None, 0.0f32, "", ["Empty", "Flanger", "Delay", "Equalizer", "Tubedrive"]),
        p("Box 5 pedal", 0.0f32, None, None, 0.0f32, "", ["Empty", "Flanger", "Delay", "Equalizer", "Tubedrive"]),
    ] },
    EffectInfo { kind: EffectKind::Distructor, name: "Distructor", params: &[
        p("M1 In", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M1 Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("M1 Out", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M2 In", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M2 Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("M2 Out", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M3 In", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M3 Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("M3 Out", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M4 In", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("M4 Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("M4 Out", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "0.0 dB", "3.5 dB", "6.0 dB"]),
        p("Clipper", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::MultibandDelay, name: "Multiband Delay", params: &[
        p("Delay scale", 0.5f32, Some(-100.0f32), Some(100.0f32), 0.100000001f32, "%", ["-100.0%", "-50.0%", "+0.0%", "+50.0%", "+100.0%"]),
        p("Delay x0.1", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(95.0f32), 0.100000001f32, "%", ["0.0%", "23.8%", "47.5%", "71.2%", "95.0%"]),
        p("Smoothing", 0.25f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
        p("Filter mode", 0.0f32, None, None, 0.0f32, "", ["gentle", "steep", "steep", "linear phase", "linear phase"]),
        p("Keep pitch", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Morph", 0.0f32, Some(1.0f32), Some(8.0f32), 0.00999999978f32, "", ["bank 1.00", "bank 2.75", "bank 4.50", "bank 6.25", "bank 8.00"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "% wet", ["0% wet", "25% wet", "50% wet", "75% wet", "100% wet"]),
        p("Harmonic scale", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Weighting", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("High pass", 0.0f32, Some(10.0f32), Some(1000.0f32), 1.0f32, "Hz", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1000 Hz"]),
        p("Saturation", 0.0f32, None, None, 0.0f32, "", ["comp", "saturate", "saturate", "clip", "clip"]),
    ] },
    EffectInfo { kind: EffectKind::LovePhilter, name: "Fruity Love Philter", params: &[
        p("Master level", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Master LFO", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-23%", "0%", "23%", "100%"]),
        p("Follower level", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Follower attack", 0.25f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "100.0 ms", "325.0 ms", "1000.0 ms"]),
        p("Follower release", 0.5f32, Some(0.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "100.0 ms", "325.0 ms", "1000.0 ms"]),
        p("Pattern", 0.0f32, Some(1.0f32), Some(10.0f32), 1.0f32, "", ["pattern 1", "pattern 3", "pattern 6", "pattern 8", "pattern 10"]),
        p("Mod X", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod Y", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 1 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 2 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 2 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 3 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 3 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 4 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 4 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 5 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 5 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 6 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 6 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 7 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 7 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 8 cutoff", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 resonance", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 envelope amount", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "centred", "50% right", "100% right"]),
        p("Unit 8 volume", 0.800000012f32, Some(-120.0f32), Some(5.5999999f32), 0.100000001f32, "dB", ["-120.0 dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "5.6 dB"]),
        p("Unit 1 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 1 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 1 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 1 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 2 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 2 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 2 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 2 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 3 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 3 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 3 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 3 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 4 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 4 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 4 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 4 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 5 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 5 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 5 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 5 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 6 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 6 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 6 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 6 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 7 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 7 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 7 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 7 to next", 0.5f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
        p("Unit 8 low", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 band", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 high", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 shaper pre amp", 0.5f32, Some(50.0f32), Some(150.0f32), 1.0f32, "%", ["50%", "75%", "100%", "125%", "150%"]),
        p("Unit 8 shaper mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Unit 8 input", 0.899999976f32, None, None, 0.0f32, "", ["-5.6 dB", "--9.2 dB", "-inf dB", "-9.2 dB", "5.6 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Newtone, name: "Newtone", params: &[
        p("Slave to host playback", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::Newtime, name: "Newtime", params: &[
        p("Slave to host playback", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::FacetEq, name: "Facet EQ", params: &[
        p("1 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("1 Freq", 0.201019734f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("1 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("1 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("1 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("2 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("2 Freq", 0.310366303f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("2 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("2 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("2 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("3 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("3 Freq", 0.424811542f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("3 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("3 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("3 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("4 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("4 Freq", 0.530639529f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("4 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("4 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("4 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("5 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("5 Freq", 0.625831306f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("5 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("5 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("5 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("6 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("6 Freq", 0.731659293f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("6 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("6 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("6 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("7 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("7 Freq", 0.834911942f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("7 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("7 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("7 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("8 Shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("8 Freq", 0.913425505f32, None, None, 0.0f32, "", ["10.0 Hz", "74.0 Hz", "547.7 Hz", "4.05 kHz", "30.00 kHz"]),
        p("8 Gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("8 Q", 0.5f32, Some(0.0250000004f32), Some(40.0f32), 0.00100000005f32, "", ["0.025", "0.158", "1.000", "6.325", "40.000"]),
        p("8 Slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.00999999978f32, "dB", ["-24.00 dB", "-12.00 dB", "+0.00 dB", "+12.00 dB", "+24.00 dB"]),
        p("Gain Scale", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("1 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("2 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("3 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("4 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("5 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("6 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("7 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("8 Range", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.00999999978f32, "dB", ["-30.00 dB", "-15.00 dB", "+0.00 dB", "+15.00 dB", "+30.00 dB"]),
        p("1 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("2 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("3 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("4 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("5 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("6 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("7 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("8 Threshold", 0.75f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("Attack", 0.5f32, Some(0.25f32), Some(50.0f32), 0.00999999978f32, "ms", ["0.25 ms", "0.94 ms", "3.54 ms", "13.3 ms", "50.0 ms"]),
        p("Release", 0.5f32, None, None, 0.0f32, "", ["20 ms", "75 ms", "283 ms", "1.06 s", "4.00 s"]),
        p("Phase", 0.0f32, None, None, 0.0f32, "", ["Zero Latency", "Natural Phase", "Natural Phase", "Linear Phase", "Linear Phase"]),
        p("Solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Band 2", "Band 4", "Band 6", "Band 8"]),
        p("Detector", 0.0f32, None, None, 0.0f32, "", ["Input", "Input", "Sidechain", "Sidechain", "Sidechain"]),
        p("Analyzer", 1.0f32, None, None, 0.0f32, "", ["Off", "Pre", "Post", "Post", "Pre + Post"]),
        p("1 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("2 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("3 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("4 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("5 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("6 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("7 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("8 Bypass", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Off", "Off", "Off"]),
        p("1 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("2 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("3 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("4 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("5 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("6 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("7 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("8 Placement", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Left", "Right", "Mid", "Side"]),
        p("Auto Gain", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Invert", 0.0f32, None, None, 0.0f32, "", ["Normal", "Normal", "Inverted", "Inverted", "Inverted"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["L 100%", "L 50%", "Centre", "R 50%", "R 100%"]),
        p("Pan Mode", 0.0f32, None, None, 0.0f32, "", ["Left/Right", "Left/Right", "Mid/Side", "Mid/Side", "Mid/Side"]),
        p("Analyzer Range", 0.5f32, Some(60.0f32), Some(120.0f32), 1.0f32, "dB", ["60 dB", "90 dB", "90 dB", "120 dB", "120 dB"]),
        p("Analyzer Speed", 0.5f32, None, None, 0.0f32, "", ["Very slow", "Slow", "Medium", "Fast", "Very fast"]),
        p("Analyzer Tilt", 0.75f32, Some(0.0f32), Some(6.0f32), 0.100000001f32, "dB/oct", ["0.0 dB/oct", "1.5 dB/oct", "3.0 dB/oct", "4.5 dB/oct", "6.0 dB/oct"]),
        p("Display Range", 0.666666687f32, Some(3.0f32), Some(30.0f32), 1.0f32, "dB", ["3 dB", "6 dB", "12 dB", "12 dB", "30 dB"]),
        p("Character", 0.0f32, None, None, 0.0f32, "", ["Clean", "Subtle", "Subtle", "Warm", "Warm"]),
        p("Resolution", 0.25f32, None, None, 0.0f32, "", ["Low", "Medium", "High", "Very High", "Maximum"]),
        p("1 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("2 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("3 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("4 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("5 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("6 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("7 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("8 Spectral", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Spectral", "Spectral", "Spectral"]),
        p("1 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("2 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("3 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("4 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("5 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("6 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("7 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("8 Density", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("1 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("2 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("3 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("4 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("5 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("6 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("7 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("8 Spectral Tilt", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Listen", 0.0f32, None, None, 0.0f32, "", ["EQ", "Source", "Source", "Target", "Target"]),
        p("Target Level", 1.0f32, None, None, 0.0f32, "", ["As is", "As is", "Matched", "Matched", "Matched"]),
        p("Cut Q Law", 0.0f32, None, None, 0.0f32, "", ["Top section", "Top section", "All sections", "All sections", "All sections"]),
    ] },
    EffectInfo { kind: EffectKind::ApexLimiter, name: "Apex Limiter", params: &[
        p("Gain", 0.0f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+7.5 dB", "+15.0 dB", "+22.5 dB", "+30.0 dB"]),
        p("Ceiling", 0.99666667f32, Some(-30.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-22.5 dB", "-15.0 dB", "-7.5 dB", "0.0 dB"]),
        p("Lookahead", 0.200000003f32, Some(0.0f32), Some(5.0f32), 0.00999999978f32, "ms", ["0.00 ms", "1.25 ms", "2.50 ms", "3.75 ms", "5.00 ms"]),
        p("Release", 0.725363731f32, None, None, 0.0f32, "", ["1.0 ms", "5.6 ms", "31.6 ms", "178 ms", "1.00 s"]),
        p("Style", 0.0f32, None, None, 0.0f32, "", ["Clean", "Punch", "Dense", "Loud", "Safe"]),
        p("True Peak", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Link", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Attack", 0.0f32, None, None, 0.0f32, "", ["0 ms", "39 ms", "625 ms", "3.16 s", "10.00 s"]),
        p("Link release", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dither", 0.0f32, None, None, 0.0f32, "", ["Off", "16 bits", "20 bits", "22 bits", "24 bits"]),
        p("Noise shaping", 0.666666687f32, None, None, 0.0f32, "", ["None", "Basic", "Optimized", "Optimized", "Weighted"]),
        p("Unity gain", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Audition", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("DC filter", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Meter scale", 0.400000006f32, None, None, 0.0f32, "", ["-16 dB", "-32 dB", "K-12", "K-14", "K-20"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["Off", "2x", "4x", "4x", "8x"]),
        p("Peak meter", 1.0f32, None, None, 0.0f32, "", ["Sample peak", "Sample peak", "True peak", "True peak", "True peak"]),
        p("Display", 0.0f32, None, None, 0.0f32, "", ["Fast", "Slow", "Slow down", "Infinite", "Off"]),
        p("Loudness reset", 0.0f32, None, None, 0.0f32, "", ["Reset", "Reset", "Reset", "Reset", "Reset"]),
        p("Side chain", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Loudness meter", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Loudness target", 0.600000024f32, Some(-23.0f32), Some(-9.0f32), 1.0f32, "LUFS", ["-23 LUFS", "-18 LUFS", "-14 LUFS", "-11 LUFS", "-9 LUFS"]),
        p("Level threshold", 0.0f32, None, None, 0.0f32, "", ["Off", "-9.0 dB", "-18.0 dB", "-27.0 dB", "-36.0 dB"]),
        p("Level attack", 0.65140003f32, Some(0.100000001f32), Some(100.0f32), 0.00999999978f32, "ms", ["0.10 ms", "0.56 ms", "3.16 ms", "17.8 ms", "100.0 ms"]),
    ] },
    EffectInfo { kind: EffectKind::RidgeStrip, name: "Ridge Strip", params: &[
        p("Input", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("HPF", 0.0f32, None, None, 0.0f32, "", ["off", "35 Hz", "75 Hz", "162 Hz", "350 Hz"]),
        p("LPF", 0.0f32, None, None, 0.0f32, "", ["off", "13.37 kHz", "8.12 kHz", "4.94 kHz", "3.00 kHz"]),
        p("LF gain", 0.5f32, None, None, 0.0f32, "", ["-15.0 dB / -18.0", "-7.5 dB / -9.0", "+0.0 dB / +0.0", "+7.5 dB / +9.0", "+15.0 dB / +18.0"]),
        p("LF freq.", 0.400000006f32, Some(30.0f32), Some(450.0f32), 1.0f32, "Hz", ["30 Hz", "59 Hz", "116 Hz", "229 Hz", "450 Hz"]),
        p("LF bell", 0.0f32, None, None, 0.0f32, "", ["shelf", "shelf", "bell", "bell", "bell"]),
        p("LMF gain", 0.5f32, None, None, 0.0f32, "", ["-15.0 dB / -18.0", "-7.5 dB / -9.0", "+0.0 dB / +0.0", "+7.5 dB / +9.0", "+15.0 dB / +18.0"]),
        p("LMF freq.", 0.430000007f32, None, None, 0.0f32, "", ["200 Hz", "376 Hz", "707 Hz", "1.33 kHz", "2.50 kHz"]),
        p("LMF Q", 0.430000007f32, Some(0.5f32), Some(2.5f32), 0.00999999978f32, "", ["Q 0.50", "Q 0.75", "Q 1.12", "Q 1.67", "Q 2.50"]),
        p("HMF gain", 0.5f32, None, None, 0.0f32, "", ["-15.0 dB / -18.0", "-7.5 dB / -9.0", "+0.0 dB / +0.0", "+7.5 dB / +9.0", "+15.0 dB / +18.0"]),
        p("HMF freq.", 0.49000001f32, None, None, 0.0f32, "", ["600 Hz", "1.11 kHz", "2.05 kHz", "3.79 kHz", "7.00 kHz"]),
        p("HMF Q", 0.430000007f32, Some(0.5f32), Some(2.5f32), 0.00999999978f32, "", ["Q 0.50", "Q 0.75", "Q 1.12", "Q 1.67", "Q 2.50"]),
        p("HF gain", 0.5f32, None, None, 0.0f32, "", ["-15.0 dB / -18.0", "-7.5 dB / -9.0", "+0.0 dB / +0.0", "+7.5 dB / +9.0", "+15.0 dB / +18.0"]),
        p("HF freq.", 0.699999988f32, Some(1.5f32), Some(16.0f32), 0.00999999978f32, "kHz", ["1.50 kHz", "2.71 kHz", "4.90 kHz", "8.85 kHz", "16.00 kHz"]),
        p("HF bell", 0.0f32, None, None, 0.0f32, "", ["shelf", "shelf", "bell", "bell", "bell"]),
        p("EQ curve", 0.0f32, None, None, 0.0f32, "", ["brown", "brown", "black", "black", "black"]),
        p("EQ on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Ratio", 0.0f32, None, None, 0.0f32, "", ["1.0 : 1", "2.2 : 1", "5.8 : 1", "11.7 : 1", "inf : 1"]),
        p("Comp. threshold", 1.0f32, Some(-40.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-40.0 dB", "-30.0 dB", "-20.0 dB", "-10.0 dB", "0.0 dB"]),
        p("Comp. release", 0.289999992f32, Some(0.100000001f32), Some(4.0f32), 0.00999999978f32, "s", ["0.10 s", "0.25 s", "0.63 s", "1.59 s", "4.00 s"]),
        p("Fast attack", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Gate range", 0.0f32, None, None, 0.0f32, "", ["off", "15 dB", "30 dB", "45 dB", "60 dB"]),
        p("Gate threshold", 0.25f32, Some(-80.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-80.0 dB", "-60.0 dB", "-40.0 dB", "-20.0 dB", "0.0 dB"]),
        p("Gate release", 0.289999992f32, Some(0.100000001f32), Some(4.0f32), 0.00999999978f32, "s", ["0.10 s", "0.25 s", "0.63 s", "1.59 s", "4.00 s"]),
        p("Gate fast", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Expander", 0.0f32, None, None, 0.0f32, "", ["gate", "gate", "expander", "expander", "expander"]),
        p("Dynamics on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Order", 1.0f32, None, None, 0.0f32, "", ["EQ > dyn", "EQ > dyn", "dyn > EQ", "dyn > EQ", "dyn > EQ"]),
        p("Filters to SC", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Output", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("Phase", 0.0f32, None, None, 0.0f32, "", ["normal", "normal", "inverted", "inverted", "inverted"]),
        p("Comp. mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["classic", "classic", "E console", "E console", "E console"]),
        p("Filter split", 0.0f32, None, None, 0.0f32, "", ["with EQ", "with EQ", "split", "split", "split"]),
        p("Vocal strip", 0.0f32, None, None, 0.0f32, "", ["off", "off", "vocal strip", "vocal strip", "vocal strip"]),
        p("Vocal input", 0.75f32, Some(-36.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB"]),
        p("Vocal output", 0.75f32, Some(-36.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB"]),
        p("Process order", 0.0f32, None, None, 0.0f32, "", ["DsDpEqCo", "DpDsEqCo", "EqDsDpCo", "EqCoDpDs", "CoEqDpDs"]),
        p("De-esser", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("De-ess freq.", 0.672590971f32, Some(1.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["1.00 kHz", "2.11 kHz", "4.47 kHz", "9.46 kHz", "20.00 kHz"]),
        p("De-ess threshold", 0.5f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("De-ess split", 1.0f32, None, None, 0.0f32, "", ["broadband", "broadband", "split", "split", "split"]),
        p("De-ess lookahead", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("De-ess listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("De-ploser", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("De-plos freq.", 0.709402978f32, Some(20.0f32), Some(250.0f32), 1.0f32, "Hz", ["20 Hz", "38 Hz", "71 Hz", "133 Hz", "250 Hz"]),
        p("De-plos threshold", 0.5f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("De-plos split", 1.0f32, None, None, 0.0f32, "", ["broadband", "broadband", "split", "split", "split"]),
        p("De-plos lookahead", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("De-plos listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Vocal EQ", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Vocal HPF", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Vocal HPF freq.", 0.0f32, Some(30.0f32), Some(300.0f32), 1.0f32, "Hz", ["30 Hz", "53 Hz", "95 Hz", "169 Hz", "300 Hz"]),
        p("Notch", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Notch freq.", 0.0f32, None, None, 0.0f32, "", ["200 Hz", "532 Hz", "1.41 kHz", "3.76 kHz", "10.00 kHz"]),
        p("Notch gain", 0.75f32, Some(-36.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB"]),
        p("High band", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("High freq.", 0.0f32, Some(1.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["1.00 kHz", "2.11 kHz", "4.47 kHz", "9.46 kHz", "20.00 kHz"]),
        p("High gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Compander", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Expander threshold", 0.0f32, None, None, 0.0f32, "", ["off", "-72.0 dB", "-48.0 dB", "-24.0 dB", "0.0 dB"]),
        p("Compander threshold", 1.0f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("Compander ratio", 0.504899025f32, Some(1.0f32), Some(50.0f32), 0.100000001f32, ": 1", ["1.0 : 1", "1.6 : 1", "3.9 : 1", "13.2 : 1", "50.0 : 1"]),
        p("Compander attack", 0.0f32, Some(0.100000001f32), Some(100.0f32), 0.100000001f32, "ms", ["0.1 ms", "25.1 ms", "50.1 ms", "75.0 ms", "100.0 ms"]),
        p("Compander release", 0.0497619994f32, Some(0.0f32), Some(2000.0f32), 1.0f32, "ms", ["0 ms", "500 ms", "1000 ms", "1500 ms", "2000 ms"]),
        p("Make-up", 0.0f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+12.0 dB", "+24.0 dB", "+36.0 dB", "+48.0 dB"]),
        p("Soft knee", 0.0f32, None, None, 0.0f32, "", ["hard", "hard", "soft", "soft", "soft"]),
        p("Drive", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Auto make-up", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Analog", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("4K voicing", 0.0f32, None, None, 0.0f32, "", ["off", "off", "4K console", "4K console", "4K console"]),
        p("EQ colour", 0.0f32, None, None, 0.0f32, "", ["brown", "black", "black", "orange", "orange"]),
        p("Mic pre", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mic gain", 0.0f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.5 dB", "25.0 dB", "37.5 dB", "50.0 dB"]),
        p("Make-up offset", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("EQ to SC", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Modern voicing", 0.0f32, None, None, 0.0f32, "", ["off", "off", "modern console", "modern console", "modern console"]),
        p("Peak detect", 0.0f32, None, None, 0.0f32, "", ["RMS", "RMS", "peak", "peak", "peak"]),
        p("Gate hold", 0.0625f32, Some(0.0f32), Some(4.0f32), 0.00999999978f32, "s", ["0.00 s", "1.00 s", "2.00 s", "3.00 s", "4.00 s"]),
        p("Drive in", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Drive model", 0.0f32, None, None, 0.0f32, "", ["Saturate", "Console G", "Console N", "Tube", "Bass amp"]),
        p("Drive amount", 0.5f32, Some(0.0f32), Some(10.0f32), 0.100000001f32, "", ["0.0", "2.5", "5.0", "7.5", "10.0"]),
        p("Drive input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24 dB", "-12 dB", "+0.0 dB", "+12 dB", "+24 dB"]),
        p("Drive trim", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24 dB", "-12 dB", "+0.0 dB", "+12 dB", "+24 dB"]),
        p("Drive mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::GlowLeveler, name: "Glow Leveler", params: &[
        p("Peak reduction", 0.460000008f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Gain", 0.400000006f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+7.5 dB", "+15.0 dB", "+22.5 dB", "+30.0 dB"]),
        p("Limit", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "limit", "limit", "limit"]),
        p("Emphasis", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Trim", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Auto makeup", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Voicing", 1.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Opto law", 1.0f32, None, None, 0.0f32, "", ["round 123", "round 123", "measured", "measured", "measured"]),
        p("Analog", 0.0f32, None, None, 0.0f32, "", ["off", "50 Hz", "50 Hz", "60 Hz", "60 Hz"]),
        p("Opto release", 1.0f32, None, None, 0.0f32, "", ["round 123", "round 123", "measured", "measured", "measured"]),
        p("Makeup ref", 0.460000008f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("VU display", 0.0f32, None, None, 0.0f32, "", ["gain reduction", "input", "input", "output", "output"]),
        p("Opto memory", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("SC weighting", 0.0f32, None, None, 0.0f32, "", ["emphasis", "emphasis", "even", "even", "even"]),
    ] },
    EffectInfo { kind: EffectKind::HushDeEsser, name: "Hush De-esser", params: &[
        p("Frequency", 0.478599995f32, Some(2.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["2.00 kHz", "3.56 kHz", "6.32 kHz", "11.25 kHz", "20.00 kHz"]),
        p("Threshold", 0.5f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Range", 0.5f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["0.0 dB", "6.0 dB", "12.0 dB", "18.0 dB", "24.0 dB"]),
        p("Wideband", 0.0f32, None, None, 0.0f32, "", ["split", "split", "wideband", "wideband", "wideband"]),
        p("Band detector", 0.0f32, None, None, 0.0f32, "", ["high-pass", "high-pass", "band", "band", "band"]),
        p("Listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Lookahead", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Release", 0.560000002f32, Some(10.0f32), Some(250.0f32), 1.0f32, "ms", ["10 ms", "22 ms", "50 ms", "112 ms", "250 ms"]),
        p("Output", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["modern", "modern", "classic split", "classic split", "classic split"]),
        p("Allround", 0.0f32, None, None, 0.0f32, "", ["single vocal", "single vocal", "allround", "allround", "allround"]),
        p("Low-pass freq.", 1.0f32, None, None, 0.0f32, "", ["2.00 kHz", "3.56 kHz", "6.32 kHz", "11.25 kHz", "off"]),
        p("Lookahead time", 0.13333334f32, Some(0.0f32), Some(15.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.8 ms", "7.5 ms", "11.2 ms", "15.0 ms"]),
        p("Stereo link", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Link mid", 0.0f32, None, None, 0.0f32, "", ["stereo", "stereo", "mid", "mid", "mid"]),
        p("External SC", 0.0f32, None, None, 0.0f32, "", ["internal", "internal", "external", "external", "external"]),
        p("Input", 0.5f32, None, None, 0.0f32, "", ["-inf dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Display", 1.0f32, None, None, 0.0f32, "", ["hidden", "hidden", "shown", "shown", "shown"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["off", "2x", "4x", "4x", "8x"]),
        p("Vocal voicing", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Input pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "centre", "50% R", "100% R"]),
        p("Output pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "centre", "50% R", "100% R"]),
        p("Range law", 1.0f32, None, None, 0.0f32, "", ["round 165w", "round 165w", "extended", "extended", "extended"]),
        p("Link only", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Link only side", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("Air", 0.0f32, None, None, 0.0f32, "", ["off", "+3.0 dB", "+6.0 dB", "+9.0 dB", "+12.0 dB"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Aether, name: "Aether", params: &[
        p("Air", 0.0f32, Some(0.0f32), Some(15.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+3.8 dB", "+7.5 dB", "+11.2 dB", "+15.0 dB"]),
        p("Air freq.", 0.620000005f32, Some(5.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["5.00 kHz", "7.07 kHz", "10.00 kHz", "14.14 kHz", "20.00 kHz"]),
        p("Harmonics", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Exciter freq.", 0.560000002f32, Some(1.0f32), Some(12.0f32), 0.00999999978f32, "kHz", ["1.00 kHz", "1.86 kHz", "3.46 kHz", "6.45 kHz", "12.00 kHz"]),
        p("Character", 0.5f32, None, None, 0.0f32, "", ["even", "25% odd", "50% odd", "75% odd", "odd"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Output", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Dynamic", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mid air", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("High air", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Ember, name: "Ember Saturator", params: &[
        p("Drive", 0.0f32, None, None, 0.0f32, "", ["+0.0 dB (0.0)", "+9.0 dB (2.5)", "+18.0 dB (5.0)", "+27.0 dB (7.5)", "+36.0 dB (10.0)"]),
        p("Style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("Tone", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["off", "45 Hz", "100 Hz", "224 Hz", "500 Hz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["2.00 kHz", "3.56 kHz", "6.32 kHz", "11.25 kHz", "off"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Output", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Auto gain", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Oversampling", 0.5f32, Some(2.0f32), Some(8.0f32), 1.0f32, "x", ["2x", "4x", "4x", "8x", "8x"]),
        p("Bands", 0.0f32, None, None, 0.0f32, "", ["1 band", "2 bands", "3 bands", "3 bands", "4 bands"]),
        p("Crossover 1", 0.326599985f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 2", 0.657400012f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 3", 0.9375f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover slope", 0.5f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct", "48 dB/oct"]),
        p("B1 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B1 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("B2 drive", 0.0f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("B2 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B2 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("B3 drive", 0.0f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("B3 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B3 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("B4 drive", 0.0f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("B4 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B4 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("B1 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B1 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B1 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B1 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B1 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B1 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("B2 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B2 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B2 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B2 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B2 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B2 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("B3 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B3 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B3 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B3 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B3 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B3 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("B4 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B4 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B4 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B4 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B4 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B4 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("Punish", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Thump", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Steep", 0.0f32, None, None, 0.0f32, "", ["gentle", "gentle", "30 dB/oct", "30 dB/oct", "30 dB/oct"]),
        p("Voice", 0.0f32, None, None, 0.0f32, "", ["Off", "Tape pre", "Grit", "Triode", "Pentode"]),
        p("Wide cuts", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Low cut (wide)", 0.0f32, None, None, 0.0f32, "", ["off", "53 Hz", "141 Hz", "376 Hz", "1.00 kHz"]),
        p("High cut (wide)", 1.0f32, None, None, 0.0f32, "", ["1.00 kHz", "2.11 kHz", "4.47 kHz", "9.46 kHz", "off"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["Ember", "Ember", "Classic", "Classic", "Classic"]),
        p("Classic style", 0.0f32, None, None, 0.0f32, "", ["A", "E", "N", "T", "P"]),
        p("Classic drive", 0.0f32, Some(0.0f32), Some(10.0f32), 0.100000001f32, "", ["0.0", "2.5", "5.0", "7.5", "10.0"]),
        p("Classic punish", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Classic low cut", 0.0f32, None, None, 0.0f32, "", ["20 Hz", "53 Hz", "141 Hz", "376 Hz", "1.00 kHz"]),
        p("Classic thump", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Classic tone", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Classic high cut", 1.0f32, Some(1.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["1.00 kHz", "2.11 kHz", "4.47 kHz", "9.46 kHz", "20.00 kHz"]),
        p("Classic steep", 0.0f32, None, None, 0.0f32, "", ["gentle", "gentle", "steep", "steep", "steep"]),
        p("Classic mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Classic output", 1.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "+0.0 dB"]),
        p("Channel mode", 0.0f32, None, None, 0.0f32, "", ["Left/Right", "Left/Right", "Mid/Side", "Mid/Side", "Mid/Side"]),
        p("B1 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B2 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B3 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B4 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B1 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("B2 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("B3 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("B4 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("More bands", 0.0f32, None, None, 0.0f32, "", ["off", "5 bands", "5 bands", "6 bands", "6 bands"]),
        p("Crossover 4", 0.970000029f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 5", 0.99000001f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("B5 style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("B5 drive", 0.0f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("B5 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B5 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 style", 0.0f32, None, None, 0.0f32, "", ["tube", "tape", "transistor", "transistor", "fuzz"]),
        p("B6 drive", 0.0f32, Some(0.0f32), Some(36.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+9.0 dB", "+18.0 dB", "+27.0 dB", "+36.0 dB"]),
        p("B6 mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B6 level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B5 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B5 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B5 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B5 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B5 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("B6 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B6 state", 0.0f32, None, None, 0.0f32, "", ["normal", "solo", "solo", "mute", "mute"]),
        p("B6 bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 presence", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("B6 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B6 fb freq.", 0.699000001f32, None, None, 0.0f32, "", ["10 Hz", "32 Hz", "100 Hz", "316 Hz", "1.00 kHz"]),
        p("B6 dynamics", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("B5 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B6 drive pan", 0.5f32, None, None, 0.0f32, "", ["100% L/M", "50% L/M", "centre", "50% R/S", "100% R/S"]),
        p("B5 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("B6 pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("Input pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("Output pan", 0.5f32, None, None, 0.0f32, "", ["0.0 / -inf dB", "0.0 / -6.0 dB", "centre", "-6.0 / 0.0 dB", "-inf / 0.0 dB"]),
        p("B1 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("B2 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("B3 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("B4 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("B5 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("B6 character", 0.0f32, None, None, 0.0f32, "", ["Off", "Thick reel", "Edge amp", "Iron light", "Wreck"]),
        p("Slope 1", 0.0f32, None, None, 0.0f32, "", ["global", "6 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("Slope 2", 0.0f32, None, None, 0.0f32, "", ["global", "6 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("Slope 3", 0.0f32, None, None, 0.0f32, "", ["global", "6 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("Slope 4", 0.0f32, None, None, 0.0f32, "", ["global", "6 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("Slope 5", 0.0f32, None, None, 0.0f32, "", ["global", "6 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"]),
        p("Processing", 0.0f32, None, None, 0.0f32, "", ["Minimum phase", "Minimum phase", "Linear phase", "Linear phase", "Linear phase"]),
        p("LFO 1 rate", 0.247999996f32, Some(0.0199999996f32), Some(500.0f32), 0.00999999978f32, "Hz", ["0.02 Hz", "1.02 Hz", "3.52 Hz", "32.5 Hz", "500.0 Hz"]),
        p("LFO 1 shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Triangle", "Square", "Ease in", "Ease out"]),
        p("LFO 2 rate", 0.247999996f32, Some(0.0199999996f32), Some(500.0f32), 0.00999999978f32, "Hz", ["0.02 Hz", "1.02 Hz", "3.52 Hz", "32.5 Hz", "500.0 Hz"]),
        p("LFO 2 shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Triangle", "Square", "Ease in", "Ease out"]),
        p("Env attack", 0.0f32, Some(1.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["1.0 ms", "38.6 ms", "100.9 ms", "220.8 ms", "1000.0 ms"]),
        p("Env release", 0.0f32, None, None, 0.0f32, "", ["50 ms", "237 ms", "545 ms", "1.14 s", "5.00 s"]),
        p("Mod 1 source", 0.0f32, None, None, 0.0f32, "", ["Off", "LFO 1", "LFO 2", "LFO 2", "Envelope"]),
        p("Mod 1 target", 0.0f32, None, None, 0.0f32, "", ["None", "B4 drive", "B4 level", "B5 mix", "Crossover 5"]),
        p("Mod 1 amount", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00100000005f32, "", ["-1.000", "-0.160", "+0.000", "+0.160", "+1.000"]),
        p("Mod 2 source", 0.0f32, None, None, 0.0f32, "", ["Off", "LFO 1", "LFO 2", "LFO 2", "Envelope"]),
        p("Mod 2 target", 0.0f32, None, None, 0.0f32, "", ["None", "B4 drive", "B4 level", "B5 mix", "Crossover 5"]),
        p("Mod 2 amount", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00100000005f32, "", ["-1.000", "-0.160", "+0.000", "+0.160", "+1.000"]),
        p("Mod 3 source", 0.0f32, None, None, 0.0f32, "", ["Off", "LFO 1", "LFO 2", "LFO 2", "Envelope"]),
        p("Mod 3 target", 0.0f32, None, None, 0.0f32, "", ["None", "B4 drive", "B4 level", "B5 mix", "Crossover 5"]),
        p("Mod 3 amount", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00100000005f32, "", ["-1.000", "-0.160", "+0.000", "+0.160", "+1.000"]),
        p("Mod 4 source", 0.0f32, None, None, 0.0f32, "", ["Off", "LFO 1", "LFO 2", "LFO 2", "Envelope"]),
        p("Mod 4 target", 0.0f32, None, None, 0.0f32, "", ["None", "B4 drive", "B4 level", "B5 mix", "Crossover 5"]),
        p("Mod 4 amount", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00100000005f32, "", ["-1.000", "-0.160", "+0.000", "+0.160", "+1.000"]),
        p("Effect law", 1.0f32, None, None, 0.0f32, "", ["static", "static", "measured", "measured", "measured"]),
        p("Classic auto", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Classic law", 1.0f32, None, None, 0.0f32, "", ["round 136", "round 136", "measured", "measured", "measured"]),
        p("Classic hot law", 1.0f32, None, None, 0.0f32, "", ["round 187", "round 187", "measured", "measured", "measured"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
        p("Tape speed", 0.25f32, Some(30.0f32), Some(1.875f32), 0.00100000005f32, "ips", ["30 ips", "15 ips", "7.5 ips", "3.75 ips", "1.875 ips"]),
    ] },
    EffectInfo { kind: EffectKind::LynxTune, name: "LYNX Tune", params: &[
        p("Key", 0.0f32, None, None, 0.0f32, "", ["C", "D#", "F#", "G#", "B"]),
        p("Scale", 0.0769230798f32, None, None, 0.0f32, "", ["Chromatic", "Harmonic minor", "Blues", "Phrygian", "Custom"]),
        p("Retune", 0.223606795f32, Some(0.0f32), Some(400.0f32), 1.0f32, "ms", ["0 ms", "25 ms", "100 ms", "225 ms", "400 ms"]),
        p("Humanize", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Formant preserve", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Formant shift", 0.5f32, Some(-7.0f32), Some(7.0f32), 0.100000001f32, "st", ["-7.0 st", "-3.5 st", "+0.0 st", "+3.5 st", "+7.0 st"]),
        p("Transpose", 0.5f32, Some(-12.0f32), Some(12.0f32), 1.0f32, "st", ["-12 st", "-6 st", "+0 st", "+6 st", "+12 st"]),
        p("Reference", 0.5f32, Some(430.0f32), Some(450.0f32), 0.100000001f32, "Hz", ["430.0 Hz", "435.0 Hz", "440.0 Hz", "445.0 Hz", "450.0 Hz"]),
        p("Range", 0.333333343f32, None, None, 0.0f32, "", ["Soprano", "Alto / Tenor", "Low male", "Low male", "Instrument"]),
        p("Low latency", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("MIDI", 0.0f32, None, None, 0.0f32, "", ["Off", "Channel 32", "Channel 64", "Channel 96", "Channel 128"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tracking", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("C", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("C#", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("D", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("D#", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("E", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("F", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("F#", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("G", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("G#", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("A", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("A#", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("B", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Flex-Tune", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Natural vibrato", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("C bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("C# bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("D bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("D# bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("E bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("F bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("F# bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("G bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("G# bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("A bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("A# bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("B bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Ignore vibrato", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Vibrato shape", 0.0f32, None, None, 0.0f32, "", ["No vibrato", "Sine", "Square", "Square", "Sawtooth"]),
        p("Vibrato rate", 0.545454562f32, Some(0.100000001f32), Some(10.0f32), 0.100000001f32, "Hz", ["0.1 Hz", "2.6 Hz", "5.0 Hz", "7.5 Hz", "10.0 Hz"]),
        p("Vibrato depth", 0.180000007f32, Some(0.0f32), Some(100.0f32), 1.0f32, "c", ["0 c", "25 c", "50 c", "75 c", "100 c"]),
        p("Onset delay", 0.333333343f32, Some(0.0f32), Some(1500.0f32), 1.0f32, "ms", ["0 ms", "375 ms", "750 ms", "1125 ms", "1500 ms"]),
        p("Onset rate", 0.333333343f32, Some(0.0f32), Some(1500.0f32), 1.0f32, "ms", ["0 ms", "375 ms", "750 ms", "1125 ms", "1500 ms"]),
        p("More scales", 0.0f32, None, None, 0.0f32, "", ["Off", "Whole tone", "Whole tone", "Diminished", "Diminished"]),
        p("Learn MIDI", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Classic", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Speed link", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Speed", 0.149298593f32, Some(0.100000001f32), Some(800.0f32), 0.100000001f32, "ms", ["0.1 ms", "25 ms", "50 ms", "290 ms", "800 ms"]),
        p("Tolerance cents", 0.0f32, None, None, 0.0f32, "", ["Off", "10 c", "20 c", "30 c", "40 c"]),
        p("Tolerance time", 0.0f32, None, None, 0.0f32, "", ["Off", "75 ms", "150 ms", "225 ms", "300 ms"]),
        p("Keep vibrato", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Vibrato amount", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Correction", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Drive stage", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Drive", 0.0f32, Some(0.0f32), Some(10.0f32), 0.100000001f32, "", ["0.0", "2.5", "5.0", "7.5", "10.0"]),
        p("Wide formant", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("C dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("C# dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("D dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("D# dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("E dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("F dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("F# dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("G dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("G# dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("A dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("A# dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("B dir", 0.0f32, None, None, 0.0f32, "", ["Nearest", "Up", "Up", "Down", "Down"]),
        p("Range low", 0.0f32, None, None, 0.0f32, "", ["C-1", "G#1", "E4", "B6", "G9"]),
        p("Range high", 1.0f32, None, None, 0.0f32, "", ["C-1", "G#1", "E4", "B6", "G9"]),
        p("Receive", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Group octaves", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Key map 1", 0.0f32, Some(24.0f32), Some(24.0f32), 1.0f32, "-31", ["keys 24-31", "keys 24-31", "keys 24-31", "keys 24-31", "keys 24-31"]),
        p("Key map 2", 0.0f32, Some(32.0f32), Some(32.0f32), 1.0f32, "-39", ["keys 32-39", "keys 32-39", "keys 32-39", "keys 32-39", "keys 32-39"]),
        p("Key map 3", 0.0f32, Some(40.0f32), Some(40.0f32), 1.0f32, "-47", ["keys 40-47", "keys 40-47", "keys 40-47", "keys 40-47", "keys 40-47"]),
        p("Key map 4", 0.0f32, Some(48.0f32), Some(48.0f32), 1.0f32, "-55", ["keys 48-55", "keys 48-55", "keys 48-55", "keys 48-55", "keys 48-55"]),
        p("Key map 5", 0.0f32, Some(56.0f32), Some(56.0f32), 1.0f32, "-63", ["keys 56-63", "keys 56-63", "keys 56-63", "keys 56-63", "keys 56-63"]),
        p("Key map 6", 0.0f32, Some(64.0f32), Some(64.0f32), 1.0f32, "-71", ["keys 64-71", "keys 64-71", "keys 64-71", "keys 64-71", "keys 64-71"]),
        p("Key map 7", 0.0f32, Some(72.0f32), Some(72.0f32), 1.0f32, "-79", ["keys 72-79", "keys 72-79", "keys 72-79", "keys 72-79", "keys 72-79"]),
        p("Key map 8", 0.0f32, Some(80.0f32), Some(80.0f32), 1.0f32, "-87", ["keys 80-87", "keys 80-87", "keys 80-87", "keys 80-87", "keys 80-87"]),
        p("Key map 9", 0.0f32, Some(88.0f32), Some(88.0f32), 1.0f32, "-95", ["keys 88-95", "keys 88-95", "keys 88-95", "keys 88-95", "keys 88-95"]),
        p("Key map 10", 0.0f32, Some(96.0f32), Some(96.0f32), 1.0f32, "-103", ["keys 96-103", "keys 96-103", "keys 96-103", "keys 96-103", "keys 96-103"]),
        p("Key map 11", 0.0f32, Some(104.0f32), Some(104.0f32), 1.0f32, "-111", ["keys 104-111", "keys 104-111", "keys 104-111", "keys 104-111", "keys 104-111"]),
        p("Key map 12", 0.0f32, Some(112.0f32), Some(112.0f32), 1.0f32, "-119", ["keys 112-119", "keys 112-119", "keys 112-119", "keys 112-119", "keys 112-119"]),
        p("Reference tone", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Tone level", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Throat length", 0.5f32, Some(50.0f32), Some(180.0f32), 1.0f32, "%", ["50%", "71%", "100%", "134%", "180%"]),
        p("Vibrato amplitude", 0.0f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "", ["0.0", "7.5", "15.0", "22.5", "30.0"]),
        p("Vibrato formant", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Vibrato variation", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transpose in scale", 0.0f32, None, None, 0.0f32, "", ["Ignoring scale", "Ignoring scale", "In scale", "In scale", "In scale"]),
        p("Scale transpose", 0.5f32, Some(-7.0f32), Some(7.0f32), 1.0f32, "steps", ["-7 steps", "-3 steps", "+0 steps", "+4 steps", "+7 steps"]),
        p("Breathiness", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::FruityPhaser, name: "Fruity Phaser", params: &[
        p("Sweep freq.", 0.5f32, Some(0.0f32), Some(2.0f32), 0.00100000005f32, "Hz", ["0.000 Hz", "0.064 Hz", "0.238 Hz", "0.712 Hz", "2.000 Hz"]),
        p("Min depth", 0.100000001f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Max depth", 0.800000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Freq. range", 0.0f32, None, None, 0.0f32, "", ["small", "small", "small", "large", "large"]),
        p("Stereo", 0.5f32, Some(0.0f32), Some(180.0f32), 1.0f32, "°", ["0°", "45°", "90°", "135°", "180°"]),
        p("Stages", 0.318181813f32, Some(3.0f32), Some(23.0f32), 1.0f32, "", ["3", "7", "12", "18", "23"]),
        p("Feedback", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry-wet", 0.5f32, Some(100.0f32), Some(0.0f32), 1.0f32, "% wet", ["100% wet", "75% wet", "50% wet", "25% wet", "0% wet"]),
        p("Out gain", 0.800000012f32, None, None, 0.0f32, "", ["-inf dB", "-6.0 dB", "+0.0 dB", "+3.5 dB", "+6.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::EpochVerb, name: "Epoch Verb", params: &[
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Predelay", 0.25f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "20.0 ms", "100.0 ms", "256.4 ms", "500.0 ms"]),
        p("Decay", 0.420480013f32, Some(0.200000003f32), Some(70.0f32), 0.00999999978f32, "s", ["0.20 s", "0.86 s", "7.00 s", "26.8 s", "70.0 s"]),
        p("Size", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Attack", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Bass mult", 0.623039007f32, Some(0.25f32), Some(4.0f32), 0.00999999978f32, "X", ["0.25 X", "0.40 X", "1.00 X", "2.17 X", "4.00 X"]),
        p("Bass xover", 0.381065011f32, None, None, 0.0f32, "", ["100 Hz", "136 Hz", "700 Hz", "3.19 kHz", "10.00 kHz"]),
        p("High shelf", 0.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
        p("High freq", 0.5f32, None, None, 0.0f32, "", ["100 Hz", "1.85 kHz", "6.00 kHz", "12.11 kHz", "20.00 kHz"]),
        p("Early diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Late diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod rate", 0.245454997f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "2.58 Hz", "5.05 Hz", "7.53 Hz", "10.00 Hz"]),
        p("Mod depth", 0.379999995f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("High cut", 0.590538979f32, None, None, 0.0f32, "", ["100 Hz", "1.85 kHz", "6.00 kHz", "12.11 kHz", "20.00 kHz"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["10 Hz", "382 Hz", "755 Hz", "1.13 kHz", "1.50 kHz"]),
        p("Color", 0.0f32, None, None, 0.0f32, "", ["1970s", "1980s", "1980s", "Now", "Now"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Concert Hall", "Chorus Space", "Smooth Plate", "Drift Hall", "Vintage Hall"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Atrium, name: "Atrium", params: &[
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Predelay", 0.0199999996f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "125.0 ms", "250.0 ms", "375.0 ms", "500.0 ms"]),
        p("Decay", 0.5f32, Some(0.100000001f32), Some(100.0f32), 0.00999999978f32, "s", ["0.10 s", "0.14 s", "2.00 s", "19.4 s", "100.0 s"]),
        p("High cut", 0.530201018f32, None, None, 0.0f32, "", ["100 Hz", "3.83 kHz", "7.55 kHz", "11.28 kHz", "15.00 kHz"]),
        p("Early/late", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Late size", 0.5f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Late cross", 1.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Late mod rate", 0.0909089968f32, Some(0.0500000007f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "1.29 Hz", "2.52 Hz", "3.76 Hz", "5.00 Hz"]),
        p("Late mod depth", 0.5f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Bass mult", 0.333332986f32, Some(0.5f32), Some(2.0f32), 0.00999999978f32, "X", ["0.50 X", "0.88 X", "1.25 X", "1.62 X", "2.00 X"]),
        p("Bass xover", 0.0909089968f32, None, None, 0.0f32, "", ["100 Hz", "2.58 kHz", "5.05 kHz", "7.53 kHz", "10.00 kHz"]),
        p("High mult", 0.444444001f32, Some(0.100000001f32), Some(1.0f32), 0.00999999978f32, "X", ["0.10 X", "0.33 X", "0.55 X", "0.78 X", "1.00 X"]),
        p("High xover", 0.530201018f32, None, None, 0.0f32, "", ["100 Hz", "3.83 kHz", "7.55 kHz", "11.28 kHz", "15.00 kHz"]),
        p("Early size", 0.0290290006f32, None, None, 0.0f32, "", ["1.0 ms", "250.8 ms", "500.5 ms", "750.2 ms", "1.00 s"]),
        p("Early cross", 0.100000001f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Early mod rate", 0.0909089968f32, Some(0.0500000007f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "1.29 Hz", "2.52 Hz", "3.76 Hz", "5.00 Hz"]),
        p("Early mod depth", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Early send", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Large Room", "Large Chamber", "Dark Space", "Mirror Space", "Dense Room"]),
        p("Space", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["0 Hz", "250 Hz", "500 Hz", "750 Hz", "1.00 kHz"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::FoilPlate, name: "Foil Plate", params: &[
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Predelay", 0.0f32, Some(0.0f32), Some(500.0f32), 0.100000001f32, "ms", ["0.0 ms", "20.0 ms", "100.0 ms", "256.4 ms", "500.0 ms"]),
        p("Decay", 0.5f32, Some(0.5f32), Some(30.0f32), 0.00999999978f32, "s", ["0.50 s", "1.75 s", "3.00 s", "5.90 s", "30.0 s"]),
        p("Size", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Width", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Mod rate", 0.365345001f32, Some(0.0500000007f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "0.23 Hz", "1.00 Hz", "2.55 Hz", "5.00 Hz"]),
        p("Mod depth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low EQ freq", 0.343434006f32, None, None, 0.0f32, "", ["20 Hz", "515 Hz", "1.01 kHz", "1.50 kHz", "2.00 kHz"]),
        p("Low EQ gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("High EQ freq", 0.494949013f32, None, None, 0.0f32, "", ["200 Hz", "5.15 kHz", "10.10 kHz", "15.05 kHz", "20.00 kHz"]),
        p("High EQ gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Type", 0.0f32, None, None, 0.0f32, "", ["Silver", "Bronze", "Zinc", "Tungsten", "Lead"]),
        p("Infinite", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["off", "53 Hz", "141 Hz", "376 Hz", "1.00 kHz"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["off", "off", "measured", "measured", "measured"]),
        p("View", 0.0f32, None, None, 0.0f32, "", ["Full", "Full", "Plate", "Plate", "Plate"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Nebula, name: "Nebula", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["ms", "Note", "Dotted", "Dotted", "Triplet"]),
        p("Note", 0.333332986f32, None, None, 0.0f32, "", ["1/64", "1/16", "1/8", "1/2", "1/1"]),
        p("Delay", 0.5f32, None, None, 0.0f32, "", ["0.0 ms", "150.0 ms", "300.0 ms", "588.5 ms", "2.00 s"]),
        p("Warp", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Density", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["10 Hz", "508 Hz", "1.00 kHz", "1.50 kHz", "2.00 kHz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["200 Hz", "5.15 kHz", "10.10 kHz", "15.05 kHz", "20.00 kHz"]),
        p("Mod rate", 0.27383399f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "0.41 Hz", "2.00 Hz", "5.12 Hz", "10.00 Hz"]),
        p("Mod depth", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Ripple", "Vortex", "Mist", "Spark", "Beacon"]),
        p("Clear", 0.0f32, None, None, 0.0f32, "", ["Clear", "Clear", "Clear", "Clear", "Clear"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
    ] },
    EffectInfo { kind: EffectKind::Halo, name: "Halo", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Shift", 1.0f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "st", ["-12.0 st", "-6.0 st", "+0.0 st", "+6.0 st", "+12.0 st"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffusion", 0.919192016f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Size", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["off", "62 Hz", "125 Hz", "188 Hz", "250 Hz"]),
        p("High cut", 0.530201018f32, None, None, 0.0f32, "", ["100 Hz", "3.83 kHz", "7.55 kHz", "11.28 kHz", "15.00 kHz"]),
        p("Mod rate", 0.100000001f32, Some(0.0500000007f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "1.29 Hz", "2.52 Hz", "3.76 Hz", "5.00 Hz"]),
        p("Mod depth", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Reverb mode", 0.0f32, None, None, 0.0f32, "", ["Wide", "Small stereo", "Dense", "Big stereo", "Bright"]),
        p("Shift mode", 0.0f32, None, None, 0.0f32, "", ["Single", "Dual", "Single, bright", "Dual, bright", "No shift"]),
        p("Color", 0.0f32, None, None, 0.0f32, "", ["Bright", "Bright", "Dark", "Dark", "Dark"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Horizon, name: "Horizon", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Echo sync", 0.0f32, None, None, 0.0f32, "", ["ms", "Note", "Dotted", "Dotted", "Triplet"]),
        p("Echo note", 0.400000006f32, None, None, 0.0f32, "", ["1/64", "1/32", "1/8", "1/4", "1/2"]),
        p("Echo time", 0.150000006f32, None, None, 0.0f32, "", ["0.0 ms", "50.0 ms", "100.0 ms", "375.0 ms", "2.00 s"]),
        p("Echo feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Echo spread", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Echo drive", 0.125f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["0.0 dB", "6.0 dB", "12.0 dB", "18.0 dB", "24.0 dB"]),
        p("Echo detune", 0.56666702f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "ct", ["-30.0 ct", "-15.0 ct", "+0.0 ct", "+15.0 ct", "+30.0 ct"]),
        p("Echo level", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Routing", 0.0f32, None, None, 0.0f32, "", ["Echo > Reverb", "Echo > Reverb", "Reverb > Echo", "Reverb > Echo", "Reverb > Echo"]),
        p("Decay", 0.291667014f32, Some(0.200000003f32), Some(70.0f32), 0.00999999978f32, "s", ["0.20 s", "2.60 s", "5.00 s", "9.81 s", "70.0 s"]),
        p("Size", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Attack", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Early/late", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Density", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Reverb level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod rate", 0.132226005f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "0.41 Hz", "2.00 Hz", "5.12 Hz", "10.00 Hz"]),
        p("Mod depth", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low EQ freq", 0.25f32, None, None, 0.0f32, "", ["20 Hz", "100 Hz", "300 Hz", "603 Hz", "1.00 kHz"]),
        p("High EQ freq", 0.208196998f32, Some(1.0f32), Some(20.0f32), 0.00999999978f32, "kHz", ["1.00 kHz", "5.26 kHz", "10.00 kHz", "14.93 kHz", "20.00 kHz"]),
        p("Echo mode", 0.0909089968f32, None, None, 0.0f32, "", ["Clean", "Analog", "Reverse Up", "Reverse Up/Down", "Lo-fi"]),
        p("Reverb mode", 0.142857f32, None, None, 0.0f32, "", ["Room", "Plate", "Cathedral", "Space", "Gated"]),
        p("Color", 0.333332986f32, None, None, 0.0f32, "", ["Bright", "Neutral", "Dark", "Dark", "Studio"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Echoform, name: "Echoform", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Style", 0.100000001f32, None, None, 0.0f32, "", ["Single", "Ratio", "Quad", "Dual", "Ping-pong"]),
        p("Sync L", 0.25f32, None, None, 0.0f32, "", ["ms", "ms", "note", "dotted", "triplet"]),
        p("Note L", 0.449999988f32, None, None, 0.0f32, "", ["1/64", "1/16", "1/2", "2/1", "8/1"]),
        p("Time L", 0.300000012f32, None, None, 0.0f32, "", ["0.00 ms", "250.0 ms", "500.0 ms", "980.8 ms", "20.00 s"]),
        p("Sync R", 0.25f32, None, None, 0.0f32, "", ["ms", "ms", "note", "dotted", "triplet"]),
        p("Note R", 0.449999988f32, None, None, 0.0f32, "", ["1/64", "1/16", "1/2", "2/1", "8/1"]),
        p("Time R", 0.300000012f32, None, None, 0.0f32, "", ["0.00 ms", "250.0 ms", "500.0 ms", "980.8 ms", "20.00 s"]),
        p("Spread", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "ms", ["-20.0 ms", "-10.0 ms", "+0.0 ms", "+10.0 ms", "+20.0 ms"]),
        p("Spacing", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Ratio", 0.614141405f32, Some(1.0f32), Some(100.0f32), 0.100000001f32, "%", ["1.0%", "25.8%", "50.5%", "75.2%", "100.0%"]),
        p("Feedback", 0.349999994f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Width", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Drive", 0.0f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["0.0 dB", "6.0 dB", "12.0 dB", "18.0 dB", "24.0 dB"]),
        p("Age", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffusion", 0.0f32, None, None, 0.0f32, "", ["off", "25%", "50%", "75%", "100%"]),
        p("Diffusion size", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["10 Hz", "508 Hz", "1.00 kHz", "1.50 kHz", "2.00 kHz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["200 Hz", "5.15 kHz", "10.10 kHz", "15.05 kHz", "20.00 kHz"]),
        p("Mod rate", 0.273834109f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "0.41 Hz", "2.00 Hz", "5.12 Hz", "10.00 Hz"]),
        p("Mod depth", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Wow", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Flutter", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Shift", 0.5f32, Some(-1000.0f32), Some(1000.0f32), 0.100000001f32, "Hz", ["-1000.0 Hz", "-31.2 Hz", "+0.0 Hz", "+31.2 Hz", "+1000.0 Hz"]),
        p("Shift detune", 0.579999983f32, Some(-10.0f32), Some(10.0f32), 0.00999999978f32, "Hz", ["-10.00 Hz", "-1.77 Hz", "+0.00 Hz", "+1.77 Hz", "+10.00 Hz"]),
        p("Pitch", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.00999999978f32, "st", ["-24.00 st", "-12.00 st", "+0.00 st", "+12.00 st", "+24.00 st"]),
        p("Pitch detune", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "c", ["-100 c", "-50 c", "+0 c", "+50 c", "+100 c"]),
        p("Mode", 0.0416666679f32, None, None, 0.0f32, "", ["Tape", "Bucket brigade", "Clean", "Pitch", "Detune"]),
        p("Ducking", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Output", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Pairs", 0.0f32, None, None, 0.0f32, "", ["alternate", "alternate", "pairs", "pairs", "pairs"]),
        p("Phase L", 0.0f32, None, None, 0.0f32, "", ["normal", "normal", "inverted", "inverted", "inverted"]),
        p("Phase R", 0.0f32, None, None, 0.0f32, "", ["normal", "normal", "inverted", "inverted", "inverted"]),
        p("Hybrid", 0.0f32, None, None, 0.0f32, "", ["off", "clean", "clean", "analog", "analog"]),
        p("Tempo source", 0.0f32, None, None, 0.0f32, "", ["project", "project", "own BPM", "own BPM", "own BPM"]),
        p("BPM", 0.333333343f32, Some(30.0f32), Some(300.0f32), 0.100000001f32, "BPM", ["30.0 BPM", "97.5 BPM", "165.0 BPM", "232.5 BPM", "300.0 BPM"]),
        p("Start side", 0.0f32, None, None, 0.0f32, "", ["left", "left", "right", "right", "right"]),
        p("Filter link", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Tap A", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Tap B", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Tap C", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Tap D", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Swell", 0.0f32, None, None, 0.0f32, "", ["repeat", "repeat", "swell", "swell", "swell"]),
        p("Groove", 0.5f32, Some(-25.0f32), Some(25.0f32), 0.100000001f32, "%", ["-25.0%", "-12.5%", "+0.0%", "+12.5%", "+25.0%"]),
        p("Feel", 0.5f32, Some(-25.0f32), Some(25.0f32), 0.100000001f32, "%", ["-25.0%", "-12.5%", "+0.0%", "+12.5%", "+25.0%"]),
        p("Accent", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Prime numbers", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Cross feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Balance", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Freeze", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Rhythm", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Rhythm sync", 0.5f32, None, None, 0.0f32, "", ["ms", "ms", "note", "dotted", "triplet"]),
        p("Rhythm note", 0.349999994f32, None, None, 0.0f32, "", ["1/64", "1/16", "1/2", "2/1", "8/1"]),
        p("Rhythm time", 0.300000012f32, None, None, 0.0f32, "", ["0.00 ms", "250.0 ms", "500.0 ms", "980.8 ms", "20.00 s"]),
        p("Repeats", 0.466666669f32, Some(1.0f32), Some(16.0f32), 1.0f32, "", ["1", "5", "9", "12", "16"]),
        p("Decay", 0.0f32, Some(0.0f32), Some(40.0f32), 0.100000001f32, "dB", ["0.0 dB", "10.0 dB", "20.0 dB", "30.0 dB", "40.0 dB"]),
        p("Length", 0.142857149f32, None, None, 0.0f32, "", ["1 beat", "3 beats", "5 beats", "6 beats", "8 beats"]),
        p("Era", 0.0f32, None, None, 0.0f32, "", ["past", "present", "present", "future", "future"]),
        p("Tap 1", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 2", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 3", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 4", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 5", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 6", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 7", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 8", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 9", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 10", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 11", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 12", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 13", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 14", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap 15", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("LoFi", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Tape voicing", 0.0f32, None, None, 0.0f32, "", ["off", "ping-pong tape", "studio tape", "studio tape", "studio tape (hot)"]),
        p("Rhythm edit", 0.0f32, None, None, 0.0f32, "", ["even", "even", "free", "grid", "grid"]),
        p("Rhythm grid", 0.583333313f32, None, None, 0.0f32, "", ["1/2", "1/4", "1/16", "1/32", "1/64"]),
        p("Rhythm shape", 0.0f32, None, None, 0.0f32, "", ["decay", "reverse", "swell", "fade", "nonlin"]),
        p("Tap 1 time", 0.0625f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 2 time", 0.125f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 3 time", 0.1875f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 4 time", 0.25f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 5 time", 0.3125f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 6 time", 0.375f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 7 time", 0.4375f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 8 time", 0.5f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 9 time", 0.5625f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 10 time", 0.625f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 11 time", 0.6875f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 12 time", 0.75f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 13 time", 0.8125f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 14 time", 0.875f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Tap 15 time", 0.9375f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "% of the pattern", ["0.0% of the pattern", "25.0% of the pattern", "50.0% of the pattern", "75.0% of the pattern", "100.0% of the pattern"]),
        p("Input level", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("FB balance", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Diffusion post", 0.0f32, None, None, 0.0f32, "", ["loop", "loop", "post", "post", "post"]),
        p("Mod shape", 0.0f32, None, None, 0.0f32, "", ["sine", "triangle", "square", "saw", "random"]),
        p("Mod sync", 0.0f32, None, None, 0.0f32, "", ["free", "1/16", "1/4", "1 bar", "2 bars"]),
        p("Loop bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Loop mid", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Loop treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Echo voicing", 0.0f32, None, None, 0.0f32, "", ["off", "Compact BBD", "Pristine digital", "Thick", "Roomy"]),
        p("Saturation type", 0.0f32, None, None, 0.0f32, "", ["auto", "tape", "tube", "grit", "ceiling"]),
        p("Multiply", 0.0f32, Some(1.0f32), Some(8.0f32), 1.0f32, "x", ["1x", "2x", "4x", "4x", "8x"]),
        p("Voicing stereo", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
        p("L/R offset", 0.319999993f32, Some(0.0f32), Some(25.0f32), 0.100000001f32, "ms", ["0.0 ms", "6.2 ms", "12.5 ms", "18.8 ms", "25.0 ms"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
        p("Mod clock", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::SpiralEcho, name: "Spiral Echo", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Shift", 0.5f32, Some(-1000.0f32), Some(1000.0f32), 0.00999999978f32, "Hz", ["-1000.00 Hz", "-31.25 Hz", "+0.00 Hz", "+31.25 Hz", "+1000.00 Hz"]),
        p("Delay", 0.5f32, None, None, 0.0f32, "", ["0.01 ms", "10.0 ms", "100.0 ms", "384.6 ms", "1.00 s"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["off", "1/4", "1/16.", "1/32T", "2/1T"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0604026988f32, None, None, 0.0f32, "", ["20 Hz", "765 Hz", "1.51 kHz", "2.25 kHz", "3.00 kHz"]),
        p("High cut", 0.331103712f32, None, None, 0.0f32, "", ["50 Hz", "3.79 kHz", "7.53 kHz", "11.26 kHz", "15.00 kHz"]),
        p("Stereo", 1.0f32, None, None, 0.0f32, "", ["mono", "mono", "stereo", "stereo", "stereo"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Orbit, name: "Orbit", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Rate", 0.625999987f32, Some(-10.0f32), Some(10.0f32), 0.00999999978f32, "Hz", ["-10.00 Hz", "-0.99 Hz", "+0.00 Hz", "+0.99 Hz", "+10.00 Hz"]),
        p("Depth", 0.5f32, Some(0.0f32), Some(50.0f32), 0.00999999978f32, "ms", ["0.00 ms", "2.00 ms", "10.00 ms", "25.6 ms", "50.0 ms"]),
        p("Feedback", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Manual", 0.5f32, Some(-50.0f32), Some(50.0f32), 0.00999999978f32, "ms", ["-50.00 ms", "-3.12 ms", "+0.00 ms", "+3.12 ms", "+50.00 ms"]),
        p("Mode", 0.0909090936f32, None, None, 0.0f32, "", ["Rise", "Rise / fall", "Tri chorus", "Drift rise", "Symphonic"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::LatticeMod, name: "Lattice Mod", params: &[
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Depth", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Delay", 0.00999999978f32, None, None, 0.0f32, "", ["0.00 ms", "250.0 ms", "500.0 ms", "750.0 ms", "1.00 s"]),
        p("Feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Spread", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Slope", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Skew", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Random", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tap gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Diffusion", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffusion size", 0.0204082001f32, Some(10.0f32), Some(500.0f32), 0.100000001f32, "ms", ["10.0 ms", "132.5 ms", "255.0 ms", "377.5 ms", "500.0 ms"]),
        p("Diffusion rate", 0.0490490012f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "2.51 Hz", "5.00 Hz", "7.50 Hz", "10.00 Hz"]),
        p("Diffusion depth", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["10 Hz", "508 Hz", "1.00 kHz", "1.50 kHz", "2.00 kHz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["100 Hz", "5.08 kHz", "10.05 kHz", "15.03 kHz", "20.00 kHz"]),
        p("Crossover", 0.145728603f32, None, None, 0.0f32, "", ["10 Hz", "508 Hz", "1.00 kHz", "1.50 kHz", "2.00 kHz"]),
        p("Detune rate", 0.0490490012f32, Some(0.00999999978f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.01 Hz", "2.51 Hz", "5.00 Hz", "7.50 Hz", "10.00 Hz"]),
        p("Detune depth", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Vibrato rate", 0.298245609f32, Some(0.0500000007f32), Some(20.0f32), 0.00999999978f32, "Hz", ["0.05 Hz", "5.04 Hz", "10.03 Hz", "15.01 Hz", "20.00 Hz"]),
        p("Vibrato depth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Over-mod", 0.0f32, Some(1.0f32), Some(100.0f32), 0.100000001f32, "x", ["1.0x", "25.8x", "50.5x", "75.2x", "100.0x"]),
        p("Drive in", 0.375f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["0.0 dB", "6.0 dB", "12.0 dB", "18.0 dB", "24.0 dB"]),
        p("Drive out", 0.75f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
        p("Noise", 0.333333313f32, Some(-120.0f32), Some(-30.0f32), 0.100000001f32, "dB", ["-120.0 dB", "-97.5 dB", "-75.0 dB", "-52.5 dB", "-30.0 dB"]),
        p("Rotate", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Smoothing", 0.0990990996f32, None, None, 0.0f32, "", ["1.00 ms", "250.8 ms", "500.5 ms", "750.2 ms", "1.00 s"]),
        p("Colour", 0.0f32, None, None, 0.0f32, "", ["bright", "bright", "dark", "dark", "dark"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["off", "1/32", "1/16.", "1/4", "1/1"]),
        p("Taps", 0.0625f32, Some(1.0f32), Some(16.0f32), 1.0f32, "", ["1", "4", "16", "16", "16"]),
        p("Diffusion on", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Drive on", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Drive post", 1.0f32, None, None, 0.0f32, "", ["pre", "pre", "post", "post", "post"]),
        p("Half speed", 0.0f32, None, None, 0.0f32, "", ["1x", "1x", "1/2x", "1/2x", "1/2x"]),
        p("Input pan", 0.125f32, None, None, 0.0f32, "", ["stereo", "swapped", "mono left", "stereo", "stereo"]),
        p("Delay sync", 0.0f32, None, None, 0.0f32, "", ["free", "1/4", "1/16.", "1/1.", "1/1T"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::FruitySend, name: "Fruity Send", params: &[
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "Centre", "50% R", "100% R"]),
        p("Volume", 0.800000012f32, None, None, 0.0f32, "", ["-inf dB", "-19.0 dB", "-9.2 dB", "-1.4 dB", "+5.6 dB"]),
        p("Dry", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Send to", 0.0f32, None, None, 0.0f32, "", ["None", "Insert 125", "Insert 250", "Insert 375", "Insert 500"]),
    ] },
    EffectInfo { kind: EffectKind::CrestCompressor, name: "Crest Compressor", params: &[
        p("Style", 0.0f32, None, None, 0.0f32, "", ["Clean", "Upward", "Vari-mu", "Vocal", "Pumping"]),
        p("Threshold", 0.699999988f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("Knee", 0.0f32, Some(0.0f32), Some(72.0f32), 0.100000001f32, "dB", ["0.0 dB", "18.0 dB", "36.0 dB", "54.0 dB", "72.0 dB"]),
        p("Range", 1.0f32, Some(0.0f32), Some(60.0f32), 0.100000001f32, "dB", ["0.0 dB", "15.0 dB", "30.0 dB", "45.0 dB", "60.0 dB"]),
        p("Attack", 0.680000007f32, Some(0.00999999978f32), Some(250.0f32), 0.00999999978f32, "ms", ["0.01 ms", "0.07 ms", "1.12 ms", "16.7 ms", "250 ms"]),
        p("Release", 0.550000012f32, None, None, 0.0f32, "", ["10.0 ms", "39.8 ms", "158 ms", "629 ms", "2.50 s"]),
        p("Auto release", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Hold", 0.0f32, Some(0.0f32), Some(500.0f32), 0.00999999978f32, "ms", ["0.00 ms", "31.2 ms", "125 ms", "281 ms", "500 ms"]),
        p("Lookahead", 0.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("Max lookahead", 0.0f32, None, None, 0.0f32, "", ["off", "1.00 ms", "5.00 ms", "10.0 ms", "20.0 ms"]),
        p("Character", 0.0f32, None, None, 0.0f32, "", ["off", "warm", "crisp", "crisp", "bright"]),
        p("Character pre", 0.0f32, None, None, 0.0f32, "", ["post", "post", "pre", "pre", "pre"]),
        p("Drive", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("SC level", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("External SC", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Stereo link", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("SC listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("SC1 shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("SC1 freq.", 0.300000012f32, None, None, 0.0f32, "", ["10 Hz", "74 Hz", "548 Hz", "4.05 kHz", "30.00 kHz"]),
        p("SC1 gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("SC1 Q", 0.5f32, Some(0.0299999993f32), Some(40.0f32), 0.00999999978f32, "", ["Q 0.03", "Q 0.16", "Q 1.00", "Q 6.32", "Q 40.00"]),
        p("SC1 slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("SC2 shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("SC2 freq.", 0.574999988f32, None, None, 0.0f32, "", ["10 Hz", "74 Hz", "548 Hz", "4.05 kHz", "30.00 kHz"]),
        p("SC2 gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("SC2 Q", 0.5f32, Some(0.0299999993f32), Some(40.0f32), 0.00999999978f32, "", ["Q 0.03", "Q 0.16", "Q 1.00", "Q 6.32", "Q 40.00"]),
        p("SC2 slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("SC3 shape", 0.0f32, None, None, 0.0f32, "", ["Off", "Low Shelf", "Low Cut", "Notch", "Tilt Shelf"]),
        p("SC3 freq.", 0.800000012f32, None, None, 0.0f32, "", ["10 Hz", "74 Hz", "548 Hz", "4.05 kHz", "30.00 kHz"]),
        p("SC3 gain", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("SC3 Q", 0.5f32, Some(0.0299999993f32), Some(40.0f32), 0.00999999978f32, "", ["Q 0.03", "Q 0.16", "Q 1.00", "Q 6.32", "Q 40.00"]),
        p("SC3 slope", 0.125f32, Some(6.0f32), Some(96.0f32), 1.0f32, "dB/oct", ["6 dB/oct", "18 dB/oct", "30 dB/oct", "48 dB/oct", "96 dB/oct"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["off", "2x", "4x", "4x", "8x"]),
        p("Auto gain", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Input", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Output", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Dry", 0.0f32, None, None, 0.0f32, "", ["-inf dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Auto threshold", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Link mode", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Mid only", "Side only", "Mid > side", "Side > mid"]),
        p("Meter scale", 0.75f32, Some(9.0f32), Some(90.0f32), 1.0f32, "dB", ["9 dB", "18 dB", "36 dB", "72 dB", "90 dB"]),
        p("Input meter", 1.0f32, None, None, 0.0f32, "", ["hidden", "hidden", "shown", "shown", "shown"]),
        p("Wet pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("Dry pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("Trigger", 0.0f32, None, None, 0.0f32, "", ["Off", "Host sync", "Host sync", "MIDI", "MIDI"]),
        p("Trigger sync", 0.5f32, None, None, 0.0f32, "", ["1/1", "1/2", "1/4", "1/8", "1/16"]),
        p("Trigger rate", 0.5f32, Some(50.0f32), Some(200.0f32), 1.0f32, "%", ["50%", "71%", "100%", "141%", "200%"]),
        p("Trigger length", 0.100000001f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Trigger channel", 0.0f32, None, None, 0.0f32, "", ["Off", "Channel 32", "Channel 64", "Channel 96", "Channel 128"]),
        p("Voicing", 0.0f32, None, None, 0.0f32, "", ["None", "Smooth", "Op-El", "Op-El", "Mastering"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
    ] },
    EffectInfo { kind: EffectKind::PrismMultiband, name: "Prism Multiband", params: &[
        p("B1 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B1 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B1 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B1 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B1 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B1 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B1 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B1 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B1 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B1 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B2 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B2 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B2 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B2 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B2 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B2 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B2 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B2 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B2 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B2 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B3 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B3 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B3 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B3 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B3 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B3 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B3 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B3 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B3 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B3 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B4 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B4 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B4 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B4 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B4 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B4 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B4 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B4 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B4 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B4 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Crossover 1", 0.21671246f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 2", 0.548162639f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 3", 0.828259468f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Slope", 0.5f32, Some(12.0f32), Some(48.0f32), 1.0f32, "dB/oct", ["12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct", "48 dB/oct"]),
        p("Lookahead", 0.0f32, None, None, 0.0f32, "", ["off", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Input", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("Output", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("B1 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("B2 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("B3 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("B4 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("B5 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B5 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B5 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B5 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B5 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B5 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B5 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B5 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B5 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B5 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B6 threshold", 0.639999986f32, Some(-90.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-90.0 dB", "-45.0 dB", "-26.4 dB", "-12.1 dB", "-0.0 dB"]),
        p("B6 ratio", 0.600000024f32, None, None, 0.0f32, "", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "∞ : 1"]),
        p("B6 range", 0.300000012f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B6 expand", 0.0f32, None, None, 0.0f32, "", ["compress", "compress", "expand", "expand", "expand"]),
        p("B6 knee", 0.5f32, Some(0.0f32), Some(48.0f32), 0.100000001f32, "dB", ["0.0 dB", "12.0 dB", "24.0 dB", "36.0 dB", "48.0 dB"]),
        p("B6 attack", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B6 release", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("B6 level", 0.5f32, Some(-30.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-15.0 dB", "+0.0 dB", "+15.0 dB", "+30.0 dB"]),
        p("B6 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("B6 solo", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Crossover 4", 0.908114254f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("Crossover 5", 0.960713267f32, None, None, 0.0f32, "", ["30 Hz", "148 Hz", "735 Hz", "3.64 kHz", "18.00 kHz"]),
        p("B5 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("B6 lookahead", 1.0f32, Some(0.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["0.00 ms", "5.00 ms", "10.0 ms", "15.0 ms", "20.0 ms"]),
        p("Bands", 0.600000024f32, Some(1.0f32), Some(6.0f32), 1.0f32, "", ["1", "2", "4", "5", "6"]),
        p("B1 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("B2 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("B3 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("B4 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("B5 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("B6 pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("External SC", 0.0f32, None, None, 0.0f32, "", ["internal", "internal", "external", "external", "external"]),
        p("Processing", 0.5f32, None, None, 0.0f32, "", ["Linear Phase", "Dynamic Phase", "Dynamic Phase", "Minimum Phase", "Minimum Phase"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["Off", "2x", "2x", "4x", "4x"]),
        p("Pan mode", 0.0f32, None, None, 0.0f32, "", ["left / right", "left / right", "mid / side", "mid / side", "mid / side"]),
        p("Dynamic engine", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
        p("B1 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B2 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B3 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B4 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B5 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B6 link", 0.5f32, None, None, 0.0f32, "", ["0%", "50%", "100%", "100%, 50% only", "100%, 100% only"]),
        p("B1 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B2 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B3 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B4 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B5 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B6 link mode", 0.0f32, None, None, 0.0f32, "", ["mid", "mid", "side", "side", "side"]),
        p("B1 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B2 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B3 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B4 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B5 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B6 SC filter", 0.0f32, None, None, 0.0f32, "", ["band", "band", "free", "free", "free"]),
        p("B1 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B2 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B3 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B4 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B5 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B6 SC low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B1 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B2 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B3 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B4 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B5 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B6 SC high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("Crossover 1 slope", 0.0f32, None, None, 0.0f32, "", ["global", "12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct"]),
        p("Crossover 2 slope", 0.0f32, None, None, 0.0f32, "", ["global", "12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct"]),
        p("Crossover 3 slope", 0.0f32, None, None, 0.0f32, "", ["global", "12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct"]),
        p("Crossover 4 slope", 0.0f32, None, None, 0.0f32, "", ["global", "12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct"]),
        p("Crossover 5 slope", 0.0f32, None, None, 0.0f32, "", ["global", "12 dB/oct", "24 dB/oct", "24 dB/oct", "48 dB/oct"]),
        p("Band layout", 0.0f32, None, None, 0.0f32, "", ["split", "split", "free", "free", "free"]),
        p("B1 low", 0.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B2 low", 0.200686663f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B3 low", 0.507626235f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B4 low", 0.767009974f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B5 low", 0.840959609f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B6 low", 0.889668941f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B1 high", 0.200686663f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B2 high", 0.507626235f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B3 high", 0.767009974f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B4 high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B5 high", 0.889668941f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B6 high", 1.0f32, None, None, 0.0f32, "", ["30 Hz", "169 Hz", "949 Hz", "5.33 kHz", "30.00 kHz"]),
        p("B1 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B2 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B3 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B4 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B5 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B6 low slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B1 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B2 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B3 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B4 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B5 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B6 high slope", 0.5f32, Some(6.0f32), Some(48.0f32), 0.100000001f32, "dB/oct", ["6.0 dB/oct", "12.0 dB/oct", "24.0 dB/oct", "36.0 dB/oct", "48.0 dB/oct"]),
        p("B1 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("B2 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("B3 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("B4 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("B5 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("B6 SC input", 0.0f32, None, None, 0.0f32, "", ["global", "plug-in input", "plug-in input", "external", "external"]),
        p("Detector", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
        p("Revision", 1.0f32, Some(150.0f32), Some(152.0f32), 1.0f32, "", ["round 150", "round 150", "round 152", "round 152", "round 152"]),
        p("Audition", 0.0f32, None, None, 0.0f32, "", ["off", "Band 2", "Band 3", "Band 5", "Band 6"]),
    ] },
    EffectInfo { kind: EffectKind::SentryGate, name: "Sentry Gate", params: &[
        p("Style", 0.0f32, None, None, 0.0f32, "", ["Classic", "Clean", "Vocal", "Guitar", "Upward"]),
        p("Threshold", 0.5f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-45.0 dB", "-30.0 dB", "-15.0 dB", "0.0 dB"]),
        p("Ratio", 1.0f32, Some(1.0f32), Some(100.0f32), 0.00999999978f32, ": 1", ["1.00 : 1", "1.24 : 1", "2.72 : 1", "11.5 : 1", "100 : 1"]),
        p("Range", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "dB", ["0.0 dB", "25.0 dB", "50.0 dB", "75.0 dB", "100.0 dB"]),
        p("Attack", 0.100000001f32, None, None, 0.0f32, "", ["0.00 ms", "3.91 ms", "62.5 ms", "316 ms", "1.00 s"]),
        p("Release", 0.310000002f32, None, None, 0.0f32, "", ["0.00 ms", "78.1 ms", "625 ms", "2.11 s", "5.00 s"]),
        p("Hold", 0.280000001f32, Some(0.0f32), Some(250.0f32), 0.00999999978f32, "ms", ["0.00 ms", "15.6 ms", "62.5 ms", "141 ms", "250 ms"]),
        p("Knee", 0.0f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "dB", ["0.0 dB", "7.5 dB", "15.0 dB", "22.5 dB", "30.0 dB"]),
        p("Lookahead", 0.0f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "ms", ["0.00 ms", "2.50 ms", "5.00 ms", "7.50 ms", "10.0 ms"]),
        p("Lookahead on", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("High pass", 0.0f32, None, None, 0.0f32, "", ["off", "44 Hz", "387 Hz", "3.41 kHz", "30.00 kHz"]),
        p("Low pass", 1.0f32, None, None, 0.0f32, "", ["5 Hz", "44 Hz", "387 Hz", "3.41 kHz", "off"]),
        p("External SC", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("SC listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Up threshold", 0.800000012f32, Some(-30.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-22.5 dB", "-15.0 dB", "-7.5 dB", "0.0 dB"]),
        p("Up ratio", 0.25f32, Some(1.0f32), Some(3.0f32), 0.00999999978f32, ": 1", ["1.00 : 1", "1.50 : 1", "2.00 : 1", "2.50 : 1", "3.00 : 1"]),
        p("Dry", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Channel mode", 0.0f32, None, None, 0.0f32, "", ["Left/Right", "Left/Right", "Mid/Side", "Mid/Side", "Mid/Side"]),
        p("SC gain L", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("SC mix L", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("SC gain R", 0.5f32, Some(-36.0f32), Some(36.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-18.0 dB", "+0.0 dB", "+18.0 dB", "+36.0 dB"]),
        p("SC mix R", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "+0.00", "+0.50", "+1.00"]),
        p("Wet pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("Dry pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "C", "50% R", "100% R"]),
        p("Ducking", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Oversampling", 0.0f32, None, None, 0.0f32, "", ["off", "2x", "4x", "4x", "8x"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["classic", "classic", "measured", "measured", "measured"]),
        p("Trigger", 0.0f32, None, None, 0.0f32, "", ["level", "level", "transient", "transient", "transient"]),
        p("Sensitivity", 0.444444448f32, Some(1.0f32), Some(10.0f32), 0.100000001f32, "", ["1.0", "3.2", "5.5", "7.8", "10.0"]),
        p("Release shape", 0.5f32, None, None, 0.0f32, "", ["smooth", "mid", "mid", "sharp", "sharp"]),
    ] },
    EffectInfo { kind: EffectKind::QuellDenoiser, name: "Quell Denoiser", params: &[
        p("Amount", 0.300000012f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Listen", 0.0f32, None, None, 0.0f32, "", ["off", "off", "removed noise", "removed noise", "removed noise"]),
        p("Output", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Matched", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::GeminiDoubler, name: "Gemini Doubler", params: &[
        p("Output", 1.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
        p("Direct", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Direct gain", 1.0f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("Direct pan", 0.5f32, Some(-45.0f32), Some(45.0f32), 0.100000001f32, "°", ["-45.0°", "-22.5°", "+0.0°", "+22.5°", "+45.0°"]),
        p("Align", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Low shelf", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Low gain", 0.879999995f32, Some(-88.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-88.0 dB", "-63.0 dB", "-38.0 dB", "-13.0 dB", "+12.0 dB"]),
        p("Low freq", 0.256030023f32, None, None, 0.0f32, "", ["16 Hz", "97 Hz", "585 Hz", "3.53 kHz", "21.36 kHz"]),
        p("High shelf", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("High gain", 0.921000004f32, Some(-88.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-88.0 dB", "-63.0 dB", "-38.0 dB", "-13.0 dB", "+12.0 dB"]),
        p("High freq", 0.611701131f32, None, None, 0.0f32, "", ["16 Hz", "97 Hz", "585 Hz", "3.53 kHz", "21.36 kHz"]),
        p("Feedback cut", 0.0f32, None, None, 0.0f32, "", ["16 Hz", "97 Hz", "585 Hz", "3.53 kHz", "21.36 kHz"]),
        p("Range", 0.0f32, Some(80.0f32), Some(20.0f32), 1.0f32, "Hz", ["80 Hz", "80 Hz", "20 Hz", "20 Hz", "20 Hz"]),
        p("V1 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V1 gain", 0.875f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("V1 pan", 0.0f32, Some(-45.0f32), Some(45.0f32), 0.100000001f32, "°", ["-45.0°", "-22.5°", "+0.0°", "+22.5°", "+45.0°"]),
        p("V1 delay", 0.0939999968f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "50.0 ms", "75.0 ms", "100.0 ms"]),
        p("V1 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("V1 detune", 0.529999971f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "c", ["-100 c", "-50 c", "+0 c", "+50 c", "+100 c"]),
        p("V1 depth", 0.5f32, Some(-200.0f32), Some(200.0f32), 1.0f32, "c", ["-200 c", "-100 c", "+0 c", "+100 c", "+200 c"]),
        p("V1 rate", 0.27759999f32, Some(0.100000001f32), Some(400.0f32), 0.100000001f32, "", ["0.1", "0.8", "6.3", "50.3", "400.0"]),
        p("V1 octave", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V1 source", 0.166700006f32, None, None, 0.0f32, "", ["own side", "own side", "L + R", "L − R", "L − R"]),
        p("V2 on", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V2 gain", 0.875f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("V2 pan", 1.0f32, Some(-45.0f32), Some(45.0f32), 0.100000001f32, "°", ["-45.0°", "-22.5°", "+0.0°", "+22.5°", "+45.0°"]),
        p("V2 delay", 0.237000003f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "50.0 ms", "75.0 ms", "100.0 ms"]),
        p("V2 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("V2 detune", 0.469999999f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "c", ["-100 c", "-50 c", "+0 c", "+50 c", "+100 c"]),
        p("V2 depth", 0.5f32, Some(-200.0f32), Some(200.0f32), 1.0f32, "c", ["-200 c", "-100 c", "+0 c", "+100 c", "+200 c"]),
        p("V2 rate", 0.27759999f32, Some(0.100000001f32), Some(400.0f32), 0.100000001f32, "", ["0.1", "0.8", "6.3", "50.3", "400.0"]),
        p("V2 octave", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V2 source", 0.166700006f32, None, None, 0.0f32, "", ["own side", "own side", "L + R", "L − R", "L − R"]),
        p("V3 on", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V3 gain", 0.875f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("V3 pan", 0.0f32, Some(-45.0f32), Some(45.0f32), 0.100000001f32, "°", ["-45.0°", "-22.5°", "+0.0°", "+22.5°", "+45.0°"]),
        p("V3 delay", 0.140000001f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "50.0 ms", "75.0 ms", "100.0 ms"]),
        p("V3 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("V3 detune", 0.560000002f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "c", ["-100 c", "-50 c", "+0 c", "+50 c", "+100 c"]),
        p("V3 depth", 0.5f32, Some(-200.0f32), Some(200.0f32), 1.0f32, "c", ["-200 c", "-100 c", "+0 c", "+100 c", "+200 c"]),
        p("V3 rate", 0.27759999f32, Some(0.100000001f32), Some(400.0f32), 0.100000001f32, "", ["0.1", "0.8", "6.3", "50.3", "400.0"]),
        p("V3 octave", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V3 source", 0.166700006f32, None, None, 0.0f32, "", ["own side", "own side", "L + R", "L − R", "L − R"]),
        p("V4 on", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V4 gain", 0.875f32, Some(-48.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "0.0 dB"]),
        p("V4 pan", 1.0f32, Some(-45.0f32), Some(45.0f32), 0.100000001f32, "°", ["-45.0°", "-22.5°", "+0.0°", "+22.5°", "+45.0°"]),
        p("V4 delay", 0.300000012f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "ms", ["0.0 ms", "25.0 ms", "50.0 ms", "75.0 ms", "100.0 ms"]),
        p("V4 feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("V4 detune", 0.439999998f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "c", ["-100 c", "-50 c", "+0 c", "+50 c", "+100 c"]),
        p("V4 depth", 0.5f32, Some(-200.0f32), Some(200.0f32), 1.0f32, "c", ["-200 c", "-100 c", "+0 c", "+100 c", "+200 c"]),
        p("V4 rate", 0.27759999f32, Some(0.100000001f32), Some(400.0f32), 0.100000001f32, "", ["0.1", "0.8", "6.3", "50.3", "400.0"]),
        p("V4 octave", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("V4 source", 0.166700006f32, None, None, 0.0f32, "", ["own side", "own side", "L + R", "L − R", "L − R"]),
        p("Mod reset", 0.0f32, None, None, 0.0f32, "", ["reset", "reset", "reset", "reset", "reset"]),
        p("EQ law", 1.0f32, None, None, 0.0f32, "", ["round 124", "round 124", "measured", "measured", "measured"]),
        p("Head law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::FormulaController, name: "Formula Controller", params: &[
        p("a", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00100000005f32, "", ["0.000", "0.250", "0.500", "0.750", "1.000"]),
        p("b", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00100000005f32, "", ["0.000", "0.250", "0.500", "0.750", "1.000"]),
        p("c", 0.0f32, Some(0.0f32), Some(1.0f32), 0.00100000005f32, "", ["0.000", "0.250", "0.500", "0.750", "1.000"]),
    ] },
    EffectInfo { kind: EffectKind::Patcher, name: "Patcher", params: &[
    ] },
    EffectInfo { kind: EffectKind::VoiceShift, name: "Voice Shift", params: &[
        p("Pitch", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "st", ["-12.0 st", "-6.0 st", "+0.0 st", "+6.0 st", "+12.0 st"]),
        p("Formant", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "st", ["-12.0 st", "-6.0 st", "+0.0 st", "+6.0 st", "+12.0 st"]),
        p("Link", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Transpose", "Quantize", "Quantize", "Robot", "Robot"]),
        p("Drive", 0.0f32, Some(0.0f32), Some(10.0f32), 0.100000001f32, "", ["0.0", "2.5", "5.0", "7.5", "10.0"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("MIDI", 0.0f32, None, None, 0.0f32, "", ["Off", "Channel 32", "Channel 64", "Channel 96", "Channel 128"]),
        p("Law", 1.0f32, None, None, 0.0f32, "", ["Classic", "Classic", "Measured", "Measured", "Measured"]),
    ] },
    EffectInfo { kind: EffectKind::Emphasizer, name: "Emphasizer", params: &[
        p("Input gain", 0.0f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+6.0 dB", "+12.0 dB", "+18.0 dB", "+24.0 dB"]),
        p("Emphasis", 0.501299977f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Soft clipping", 0.0f32, None, None, 0.0f32, "", ["Hard", "Hard", "Soft", "Soft", "Soft"]),
        p("Level matching", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Output", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::FlFrequencyShifter, name: "Frequency Shifter", params: &[
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Type", 0.5f32, None, None, 0.0f32, "", ["Frequency shifter HQ", "Frequency shifter HQ", "Frequency shifter", "Ring modulator", "Ring modulator"]),
        p("Frequency", 1.0f32, Some(-20000.0f32), Some(20000.0f32), 0.100000001f32, "Hz (20 kHz range)", ["-20000.0 Hz (20 kHz range)", "-44.7 Hz (20 kHz range)", "0.0 Hz (20 kHz range)", "44.7 Hz (20 kHz range)", "20000.0 Hz (20 kHz range)"]),
        p("L/R phase offset", 0.0f32, Some(0.0f32), Some(90.0f32), 1.0f32, "°", ["0°", "22°", "45°", "68°", "90°"]),
        p("L shape", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("R shape", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Feedback", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Mono/stereo", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Range", 0.5f32, None, None, 0.0f32, "", ["20 kHz", "20 kHz", "200 Hz", "Tempo", "Tempo"]),
        p("Left phase offset", 0.5f32, Some(180.0f32), Some(180.0f32), 1.0f32, "°", ["180°", "270°", "0°", "90°", "180°"]),
    ] },
    EffectInfo { kind: EffectKind::FlLowLifter, name: "Low Lifter", params: &[
        p("On", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Dry/Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Low band gain", 0.499900013f32, Some(-120.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-120.0 dB", "-10.9 dB", "0.0 dB", "6.9 dB", "12.0 dB"]),
        p("Slope", 0.699299991f32, Some(-60.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-21.6 dB", "-12.0 dB", "-5.3 dB", "0.0 dB"]),
        p("Look-ahead", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Invert polarity", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Pre gain", 0.499799997f32, Some(0.0f32), Some(18.0f32), 0.100000001f32, "dB", ["0.0 dB", "4.5 dB", "9.0 dB", "13.5 dB", "18.0 dB"]),
        p("Diffuser mix", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Diffuser depth", 0.5f32, Some(-0.99000001f32), Some(0.99000001f32), 0.00999999978f32, "", ["-0.99", "-0.50", "0.00", "0.50", "0.99"]),
        p("High band gain", 1.0f32, Some(-120.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-120.0 dB", "-29.1 dB", "-15.5 dB", "-6.7 dB", "0.0 dB"]),
        p("Crossover", 0.89200002f32, Some(20.0f32), Some(120.0f32), 1.0f32, "Hz", ["20 Hz", "26 Hz", "45 Hz", "76 Hz", "120 Hz"]),
        p("Low cut", 0.0f32, Some(20.0f32), Some(120.0f32), 1.0f32, "Hz", ["20 Hz", "26 Hz", "45 Hz", "76 Hz", "120 Hz"]),
        p("Multiband", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High band", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Low band", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FlPhaseInverter, name: "Fruity Phase Inverter", params: &[
        p("Invert", 1.0f32, None, None, 0.0f32, "", ["None", "None", "Left", "Right", "Right"]),
    ] },
    EffectInfo { kind: EffectKind::FlCenter, name: "Fruity Center", params: &[
        p("On", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FlBassBoost, name: "Fruity Bass Boost", params: &[
        p("Frequency", 0.5f32, Some(20.0f32), Some(100.0f32), 1.0f32, "Hz", ["20 Hz", "40 Hz", "60 Hz", "80 Hz", "100 Hz"]),
        p("Amount", 0.75f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Fl7BandEq, name: "Fruity 7 Band EQ", params: &[
        p("63 Hz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("250 Hz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("500 Hz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("1.5 kHz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("3 kHz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("5 kHz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("8 kHz", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::FlDelay1, name: "Fruity Delay", params: &[
        p("Input", 0.330078125f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Cutoff", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tempo", 0.0f32, None, None, 0.0f32, "", ["Host", "115 BPM", "170 BPM", "225 BPM", "280 BPM"]),
        p("Time", 0.13333334f32, Some(1.0f32), Some(16.0f32), 1.0f32, "/16", ["1/16", "5/16", "9/16", "12/16", "16/16"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Normal", "Normal", "Inverted stereo", "Ping-pong", "Ping-pong"]),
    ] },
    EffectInfo { kind: EffectKind::WaveCandy, name: "Wave Candy", params: &[
        p("Mode", 0.400000006f32, None, None, 0.0f32, "", ["Auto", "Oscilloscope", "Spectrogram", "Peak meter", "Vectorscope"]),
        p("Gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Hold", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Scope window", 0.5f32, Some(2.0f32), Some(500.0f32), 1.0f32, "ms", ["2 ms", "8 ms", "32 ms", "126 ms", "500 ms"]),
        p("Separation", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sync", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Speed", 0.349999994f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Range", 0.5f32, Some(30.0f32), Some(120.0f32), 1.0f32, "dB", ["30 dB", "52 dB", "75 dB", "98 dB", "120 dB"]),
        p("Scale", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Weighting", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Resolution", 0.5f32, Some(1024.0f32), Some(16384.0f32), 1.0f32, "points", ["1024 points", "2048 points", "4096 points", "8192 points", "16384 points"]),
        p("Meter mode", 0.0f32, None, None, 0.0f32, "", ["Peak", "PPM", "RMS", "VU", "LUFS"]),
        p("Peak hold", 0.300000012f32, Some(0.0f32), Some(5.0f32), 0.100000001f32, "s", ["0.0 s", "1.2 s", "2.5 s", "3.8 s", "5.0 s"]),
        p("Decay", 0.5f32, Some(3.0f32), Some(60.0f32), 1.0f32, "dB/s", ["3 dB/s", "6 dB/s", "13 dB/s", "28 dB/s", "60 dB/s"]),
        p("Meter scale", 0.5f32, Some(-24.0f32), Some(-96.0f32), 1.0f32, "dB", ["-24 dB", "-42 dB", "-60 dB", "-78 dB", "-96 dB"]),
        p("Persistence", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Thickness", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Colour", 0.970000029f32, Some(0.0f32), Some(360.0f32), 1.0f32, "°", ["0°", "90°", "180°", "270°", "360°"]),
    ] },
    EffectInfo { kind: EffectKind::Visualizer, name: "Visualizer", params: &[
        p("Sensitivity", 0.5f32, Some(-18.0f32), Some(18.0f32), 1.0f32, "dB", ["-18 dB", "-9 dB", "+0 dB", "+9 dB", "+18 dB"]),
        p("Beat threshold", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Hue shift", 0.0f32, Some(0.0f32), Some(360.0f32), 1.0f32, "°", ["0°", "90°", "180°", "270°", "360°"]),
        p("Brightness", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Zoom", 0.5f32, Some(0.5f32), Some(1.5f32), 0.00999999978f32, "x", ["0.50x", "0.75x", "1.00x", "1.25x", "1.50x"]),
        p("Speed", 0.5f32, Some(0.25f32), Some(4.0f32), 0.00999999978f32, "x", ["0.25x", "0.50x", "1.00x", "2.00x", "4.00x"]),
    ] },
    EffectInfo { kind: EffectKind::XyController, name: "X-Y Controller", params: &[
        p("X level", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X tension", 0.5f32, Some(-128.0f32), Some(128.0f32), 1.0f32, "", ["-128", "-64", "+0", "+64", "+128"]),
        p("Y level", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y tension", 0.5f32, Some(-128.0f32), Some(128.0f32), 1.0f32, "", ["-128", "-64", "+0", "+64", "+128"]),
        p("Speed", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Acceleration", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::XyzController, name: "X-Y-Z Controller", params: &[
        p("X level", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X tension", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Y level", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Y tension", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Z level", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Z min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Z max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Z tension", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Speed", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Acceleration", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("X curve", 0.0f32, None, None, 0.0f32, "", ["Single curve", "Stairs", "Wave", "Half sine", "Double curve 3"]),
        p("Y curve", 0.0f32, None, None, 0.0f32, "", ["Single curve", "Stairs", "Wave", "Half sine", "Double curve 3"]),
        p("Z curve", 0.0f32, None, None, 0.0f32, "", ["Single curve", "Stairs", "Wave", "Half sine", "Double curve 3"]),
    ] },
    EffectInfo { kind: EffectKind::ControlSurface, name: "Control Surface", params: &[
        p("Control 1", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 2", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 3", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 4", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 5", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 6", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 7", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 8", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 9", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 10", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 11", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 12", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 13", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 14", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 15", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 16", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 17", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 18", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 19", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 20", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 21", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 22", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 23", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 24", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 25", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 26", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 27", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 28", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 29", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 30", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 31", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 32", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 33", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 34", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 35", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 36", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 37", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 38", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 39", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 40", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 41", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 42", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 43", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 44", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 45", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 46", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 47", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 48", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 49", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 50", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 51", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 52", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 53", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 54", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 55", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 56", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 57", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 58", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 59", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 60", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 61", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 62", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 63", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 64", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 65", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 66", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 67", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 68", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 69", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 70", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 71", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 72", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 73", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 74", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 75", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 76", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 77", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 78", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 79", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 80", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 81", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 82", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 83", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 84", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 85", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 86", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 87", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 88", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 89", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 90", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 91", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 92", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 93", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 94", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 95", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 96", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 97", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 98", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 99", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 100", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 101", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 102", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 103", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 104", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 105", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 106", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 107", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 108", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 109", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 110", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 111", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 112", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 113", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 114", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 115", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 116", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 117", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 118", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 119", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 120", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 121", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 122", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 123", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 124", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 125", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 126", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 127", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 128", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 129", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 130", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 131", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 132", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 133", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 134", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 135", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 136", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 137", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 138", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 139", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 140", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 141", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 142", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 143", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 144", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 145", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 146", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 147", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 148", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 149", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 150", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 151", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 152", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 153", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 154", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 155", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 156", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 157", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 158", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 159", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 160", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 161", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 162", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 163", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 164", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 165", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 166", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 167", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 168", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 169", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 170", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 171", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 172", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 173", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 174", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 175", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 176", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 177", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 178", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 179", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 180", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 181", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 182", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 183", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 184", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 185", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 186", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 187", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 188", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 189", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 190", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 191", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Control 192", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::HardwareInsert, name: "Hardware Insert", params: &[
        p("Send", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Return", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Dry/wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Invert", 0.0f32, None, None, 0.0f32, "", ["Normal", "Normal", "Inverted", "Inverted", "Inverted"]),
        p("Output", 0.0f32, None, None, 0.0f32, "", ["None", "Out 32", "Out 64", "Out 96", "Out 127"]),
        p("Output mono", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Stereo", "Mono", "Mono", "Mono"]),
        p("Input", 0.0f32, None, None, 0.0f32, "", ["None", "In 32", "In 64", "In 96", "In 127"]),
        p("Input stereo", 1.0f32, None, None, 0.0f32, "", ["Mono", "Mono", "Stereo", "Stereo", "Stereo"]),
        p("Round trip", 0.0f32, Some(0.0f32), Some(65535.0f32), 1.0f32, "smp", ["0 smp", "16384 smp", "32768 smp", "49152 smp", "65535 smp"]),
        p("Ping", 0.0f32, None, None, 0.0f32, "", ["", "", "", "", ""]),
    ] },
    EffectInfo { kind: EffectKind::FruityMute2, name: "Fruity Mute 2", params: &[
        p("Mute", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Channel", 0.333333343f32, None, None, 0.0f32, "", ["L", "L + R", "R", "R", "R"]),
    ] },
    EffectInfo { kind: EffectKind::BigClock, name: "Fruity Big Clock", params: &[
        p("Display", 0.0f32, None, None, 0.0f32, "", ["Bar:Beat:Tick", "Min:Sec:Hundredths", "Min:Sec:Hundredths", "Bar:Step:Tick", "Bar:Step:Tick"]),
    ] },
    EffectInfo { kind: EffectKind::Tuner, name: "Tuner", params: &[
        p("Reference", 0.5f32, Some(400.0f32), Some(480.0f32), 0.100000001f32, "Hz", ["400.0 Hz", "420.0 Hz", "440.0 Hz", "460.0 Hz", "480.0 Hz"]),
        p("Reactivity", 1.0f32, None, None, 0.0f32, "", ["Slow 100%", "Slow 50%", "Average", "Fast 50%", "Fast 100%"]),
        p("Bass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Visual", 1.0f32, None, None, 0.0f32, "", ["Basic", "Basic", "Dial", "Dial", "Dial"]),
    ] },
    EffectInfo { kind: EffectKind::HtmlNotebook, name: "Fruity HTML NoteBook", params: &[
    ] },
    EffectInfo { kind: EffectKind::Scratcher, name: "Fruity Scratcher", params: &[
        p("Wave position", 0.023f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Mute", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Off", "On", "On"]),
        p("Speed", 0.5f32, Some(0.0f32), Some(2.0f32), 0.00999999978f32, "x", ["0.00x", "0.50x", "1.00x", "1.50x", "2.00x"]),
        p("Acceleration", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% left", "50% left", "Centered", "50% right", "100% right"]),
        p("Volume", 0.78039217f32, None, None, 0.0f32, "", ["-inf dB", "-12.0 dB", "-6.0 dB", "-2.5 dB", "0.0 dB"]),
        p("Hold", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Off", "On", "On"]),
        p("Sensitivity", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transport", 0.5f32, None, None, 0.0f32, "", ["Backwards", "Backwards", "Stopped", "Forwards", "Forwards"]),
        p("Smooth 1", 0.5f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Smooth 2", 0.907999992f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Smooth 3", 0.999000013f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Smooth 4", 0.400000006f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0%", "25.0%", "50.0%", "75.0%", "100.0%"]),
        p("Rotations", 0.5f32, Some(-9.0f32), Some(9.0f32), 1.0f32, "", ["-9", "-5", "+0", "+5", "+9"]),
        p("Timecode type", 0.0f32, None, None, 0.0f32, "", ["Off", "Serato Mk2, Side B", "Traktor Skratch Mk1, Side A", "Traktor Skratch Mk2, Side A", "Timecode CD"]),
        p("RIAA preamp", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::Transmitter, name: "Transmitter", params: &[
        p("Sensitivity", 0.747500002f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Hold", 0.196799994f32, Some(1.0f32), Some(250.0f32), 0.100000001f32, "ms", ["1.0 ms", "63.2 ms", "125.5 ms", "187.8 ms", "250.0 ms"]),
        p("Release", 0.196799994f32, Some(1.0f32), Some(250.0f32), 0.100000001f32, "ms", ["1.0 ms", "63.2 ms", "125.5 ms", "187.8 ms", "250.0 ms"]),
        p("Transient level", 0.874300003f32, Some(-120.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-120.0 dB", "-26.7 dB", "-9.0 dB", "2.8 dB", "12.0 dB"]),
        p("Sustain level", 0.874300003f32, Some(-120.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-120.0 dB", "-26.7 dB", "-9.0 dB", "2.8 dB", "12.0 dB"]),
        p("Transient tilt", 0.5f32, Some(-6.0f32), Some(6.0f32), 0.100000001f32, "dB", ["-6.0 dB", "-3.0 dB", "0.0 dB", "3.0 dB", "6.0 dB"]),
        p("Sustain tilt", 0.5f32, Some(-6.0f32), Some(6.0f32), 0.100000001f32, "dB", ["-6.0 dB", "-3.0 dB", "0.0 dB", "3.0 dB", "6.0 dB"]),
        p("Transient diffusion mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transient diffusion depth", 0.911199987f32, Some(0.0f32), Some(99.0f32), 1.0f32, "%", ["0%", "25%", "50%", "74%", "99%"]),
        p("Transient diffusion delay", 0.0f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "s", ["0.10 s", "0.32 s", "1.00 s", "3.16 s", "10.00 s"]),
        p("Sustain diffusion mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain diffusion depth", 0.505100012f32, Some(0.0f32), Some(99.0f32), 1.0f32, "%", ["0%", "25%", "50%", "74%", "99%"]),
        p("Sustain diffusion delay", 0.5f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "s", ["0.10 s", "0.32 s", "1.00 s", "3.16 s", "10.00 s"]),
        p("Transient saturation mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transient saturation drive", 0.333299994f32, Some(0.0f32), Some(18.0f32), 0.100000001f32, "dB", ["0.0 dB", "4.5 dB", "9.0 dB", "13.5 dB", "18.0 dB"]),
        p("Transient saturation warmth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain saturation mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain saturation drive", 0.334199995f32, Some(0.0f32), Some(18.0f32), 0.100000001f32, "dB", ["0.0 dB", "4.5 dB", "9.0 dB", "13.5 dB", "18.0 dB"]),
        p("Sustain saturation warmth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transient bounce mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transient bounce amplitude curve", 0.532000005f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Transient bounce delay curve", 0.527499974f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Sustain bounce mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain bounce amplitude curve", 0.444299996f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Sustain bounce delay curve", 0.46419999f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Transient delay mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Transient delay time", 0.353100002f32, Some(0.00100000005f32), Some(2.0f32), 0.00100000005f32, "s", ["0.001 s", "0.126 s", "0.501 s", "1.125 s", "2.000 s"]),
        p("Transient delay synced time", 0.0143999998f32, None, None, 0.0f32, "", ["0:1", "4:1", "8:1", "12:0", "16:0"]),
        p("Transient delay feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain delay mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sustain delay time", 0.315600008f32, Some(0.00100000005f32), Some(2.0f32), 0.00100000005f32, "s", ["0.001 s", "0.126 s", "0.501 s", "1.125 s", "2.000 s"]),
        p("Sustain delay synced time", 0.0240000002f32, None, None, 0.0f32, "", ["0:1", "4:1", "8:1", "12:0", "16:0"]),
        p("Sustain delay feedback", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Lookahead", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Stereo link", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mode", 0.5f32, None, None, 0.0f32, "", ["Smooth", "Balanced", "Balanced", "Dense", "Dense"]),
        p("Transient on", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Sustain on", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Transient effect", 0.0f32, None, None, 0.0f32, "", ["Saturation", "Bounce", "Blur", "Delay", "Off"]),
        p("Sustain effect", 0.400000006f32, None, None, 0.0f32, "", ["Saturation", "Bounce", "Blur", "Delay", "Off"]),
        p("Transient delay tempo sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Sustain delay tempo sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FlEmphasis, name: "Emphasis", params: &[
        p("Bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Delta", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Envelope order", 0.0f32, Some(1.0f32), Some(4.0f32), 1.0f32, "", ["1", "2", "3", "3", "4"]),
        p("True peak", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Channel mode", 0.0f32, None, None, 0.0f32, "", ["L/R", "L/R", "M/S", "M/S", "M/S"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Versatile", "Loud", "Transient", "Transient", "Steady"]),
        p("Input gain", 0.0f32, Some(0.0f32), Some(24.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+6.0 dB", "+12.0 dB", "+18.0 dB", "+24.0 dB"]),
        p("Linking", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Emphasis", 1.0f32, None, None, 0.0f32, "", ["Off", "25%", "50%", "75%", "100%"]),
        p("Ceiling", 0.99119997f32, None, None, 0.0f32, "", ["-inf dB", "-21.71 dB", "-12.70 dB", "-5.95 dB", "0.00 dB"]),
        p("Level matching", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Oversampling", 0.5f32, None, None, 0.0f32, "", ["Off", "2x", "4x", "8x", "16x"]),
        p("Hardness", 0.777777791f32, Some(0.0f32), Some(9.0f32), 1.0f32, "", ["0", "2", "5", "7", "9"]),
        p("Loudness compensation", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Instant recovery", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("DC block", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FlTransporter, name: "Transporter", params: &[
        p("Dry level", 1.0f32, None, None, 0.0f32, "", ["-inf", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Loop A level", 1.0f32, None, None, 0.0f32, "", ["-inf", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Loop B level", 1.0f32, None, None, 0.0f32, "", ["-inf", "-21.7 dB", "-12.7 dB", "-6.0 dB", "0.0 dB"]),
        p("Reverse probability", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Octave shift probability", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Octave down/up probability", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Spread / auto-pan", 0.5f32, None, None, 0.0f32, "", ["Auto-pan 100%", "Auto-pan 50%", "0%", "50%", "100%"]),
        p("Minimum length A", 0.24242425f32, Some(20.0f32), Some(2000.0f32), 1.0f32, "ms", ["20 ms", "515 ms", "1010 ms", "1505 ms", "2000 ms"]),
        p("A/B ratio", 0.222222224f32, Some(1.0f32), Some(10.0f32), 0.00999999978f32, "", ["1.00", "3.25", "5.50", "7.75", "10.00"]),
        p("Transient sensitivity", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Bouncing rate", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "", ["-1.00", "-0.50", "0.00", "0.50", "1.00"]),
        p("Freeze", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Flush", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Loop mode", 0.0f32, None, None, 0.0f32, "", ["Auto", "Bouncing", "Adaptive", "Adaptive", "Tempo"]),
        p("Bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Update loop A", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Update loop B", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Update loops A/B", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Deterministic", 0.0f32, None, None, 0.0f32, "", ["Probabilistic", "Probabilistic", "Deterministic", "Deterministic", "Deterministic"]),
        p("Tempo length", 0.0f32, None, None, 0.0f32, "", ["1/1", "1/32", "1/16 dotted", "1/16 triplet", "1/16 quint."]),
        p("Tempo trigger", 1.0f32, None, None, 0.0f32, "", ["1/1", "1/32", "1/1 triplet", "1/1 quint.", "Off"]),
        p("Ignore probability", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Source", 1.0f32, None, None, 0.0f32, "", ["Left", "Right", "Right", "Left + right", "Left + right"]),
        p("Stereo", 1.0f32, None, None, 0.0f32, "", ["Mono", "Mono", "Stereo", "Stereo", "Stereo"]),
        p("Send to", 0.0f32, None, None, 0.0f32, "", ["None", "Insert 125", "Insert 250", "Insert 375", "Insert 500"]),
    ] },
    EffectInfo { kind: EffectKind::KilnChannel, name: "Kiln Channel", params: &[
        p("Input", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Output", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+18.0 dB"]),
        p("Console", 0.0f32, None, None, 0.0f32, "", ["British E", "British G", "British N", "Y", "Tube"]),
        p("Drive", 0.333333343f32, Some(0.0f32), Some(18.0f32), 0.100000001f32, "dB", ["0.0 dB", "4.5 dB", "9.0 dB", "13.5 dB", "18.0 dB"]),
        p("Noise reduction", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Group", 0.0f32, None, None, 0.0f32, "", ["None", "2", "4", "6", "8"]),
        p("Group bypass", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Main in", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Main out", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Link I/O", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Group I/O", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::FretChannel, name: "Fret Channel", params: &[
        p("Input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Output", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
        p("Output mix", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Phase correction", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Align to", 0.0f32, None, None, 0.0f32, "", ["Side chain", "Left", "Left", "Right", "Right"]),
        p("Delay in", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Delay", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.00999999978f32, "ms", ["-20.00 ms", "-10.00 ms", "+0.00 ms", "+10.00 ms", "+20.00 ms"]),
        p("Phase invert", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("All-pass in", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("All-pass freq.", 0.666666687f32, Some(20.0f32), Some(20000.0f32), 1.0f32, "Hz", ["20 Hz", "112 Hz", "632 Hz", "3557 Hz", "20000 Hz"]),
        p("All-pass Q", 0.562381983f32, Some(0.100000001f32), Some(6.0f32), 0.00999999978f32, "", ["0.10", "0.28", "0.77", "2.16", "6.00"]),
        p("All-pass order", 1.0f32, None, None, 0.0f32, "", ["1st", "1st", "2nd", "2nd", "2nd"]),
        p("High-pass", 0.0f32, None, None, 0.0f32, "", ["Off", "39 Hz", "77 Hz", "152 Hz", "300 Hz"]),
        p("EQ in", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("EQ post", 0.0f32, None, None, 0.0f32, "", ["Pre", "Pre", "Post", "Post", "Post"]),
        p("Low-pass", 1.0f32, None, None, 0.0f32, "", ["3.0 kHz", "4.8 kHz", "7.7 kHz", "12.4 kHz", "Off"]),
        p("Low gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Mid freq.", 0.5f32, Some(0.5f32), Some(7.0f32), 0.00999999978f32, "kHz", ["0.50 kHz", "0.71 kHz", "1.00 kHz", "2.65 kHz", "7.00 kHz"]),
        p("Mid gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("High gain", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
        p("Compressor", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Threshold", 1.0f32, Some(-36.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-36.0 dB", "-27.0 dB", "-18.0 dB", "-9.0 dB", "0.0 dB"]),
        p("Comp. mix", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Auto gain", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Comp. mode", 0.5f32, None, None, 0.0f32, "", ["Fastest", "Fast", "Medium", "Slow", "Slowest"]),
        p("Drive in", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Amp model", 0.0f32, None, None, 0.0f32, "", ["Guitar amp", "Guitar amp", "Bass amp", "Bass amp", "Bass amp"]),
        p("Pre-amp", 0.166666672f32, Some(-6.0f32), Some(30.0f32), 0.100000001f32, "dB", ["-6.0 dB", "+3.0 dB", "+12.0 dB", "+21.0 dB", "+30.0 dB"]),
        p("Guitar drive", 0.0f32, Some(0.0f32), Some(11.0f32), 0.00999999978f32, "", ["0.00", "2.75", "5.50", "8.25", "11.00"]),
        p("Boost", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100 %", "-50 %", "+0 %", "+50 %", "+100 %"]),
        p("Punch", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100 %", "-50 %", "+0 %", "+50 %", "+100 %"]),
        p("Edge", 0.0f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "", ["0.00", "2.50", "5.00", "7.50", "10.00"]),
        p("Bass drive", 0.0f32, Some(0.0f32), Some(11.0f32), 0.00999999978f32, "", ["0.00", "2.75", "5.50", "8.25", "11.00"]),
        p("Bass punch", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100 %", "-50 %", "+0 %", "+50 %", "+100 %"]),
        p("Bass shape", 0.0f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "", ["0.00", "2.50", "5.00", "7.50", "10.00"]),
        p("Drive mix", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Mono listen", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Side-chain listen", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("EQ auto listen", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::ShellChannel, name: "Shell Channel", params: &[
        p("Input", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("Gate", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Gate attack", 0.5f32, Some(0.0f32), Some(0.100000001f32), 0.00100000005f32, "s", ["0.000 s", "0.025 s", "0.050 s", "0.075 s", "0.100 s"]),
        p("Gate hold", 0.0f32, Some(0.0f32), Some(4000.0f32), 1.0f32, "ms", ["0 ms", "1000 ms", "2000 ms", "3000 ms", "4000 ms"]),
        p("Gate release", 0.494949013f32, Some(0.00999999978f32), Some(1.0f32), 0.00999999978f32, "s", ["0.01 s", "0.03 s", "0.10 s", "0.32 s", "1.00 s"]),
        p("Gate open", 0.5f32, Some(-30.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-22.5 dB", "-15.0 dB", "-7.5 dB", "0.0 dB"]),
        p("Gate close", 0.200000003f32, Some(-30.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-30.0 dB", "-22.5 dB", "-15.0 dB", "-7.5 dB", "0.0 dB"]),
        p("Gate range", 1.0f32, Some(0.0f32), Some(80.0f32), 0.100000001f32, "dB", ["0.0 dB", "20.0 dB", "40.0 dB", "60.0 dB", "80.0 dB"]),
        p("Shaper gain", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("Shaper speed", 0.5f32, Some(0.0f32), Some(1.0f32), 0.00999999978f32, "", ["0.00", "0.25", "0.50", "0.75", "1.00"]),
        p("Shaper amount", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Transient shaper", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Shaper invert", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Shaper listen", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High enhancer", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("High freq.", 0.493108988f32, Some(2000.0f32), Some(20000.0f32), 1.0f32, "Hz", ["2000 Hz", "3557 Hz", "6325 Hz", "11247 Hz", "20000 Hz"]),
        p("High drive", 0.5f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "", ["0.00", "2.50", "5.00", "7.50", "10.00"]),
        p("High amount", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Low enhancer", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Low freq.", 0.496001005f32, Some(20.0f32), Some(250.0f32), 0.100000001f32, "Hz", ["20.0 Hz", "37.6 Hz", "70.7 Hz", "133.0 Hz", "250.0 Hz"]),
        p("Low drive", 0.5f32, Some(0.0f32), Some(10.0f32), 0.00999999978f32, "", ["0.00", "2.50", "5.00", "7.50", "10.00"]),
        p("Low amount", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Listen mic", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Narrow band", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("LMC comp", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("LMC make-up", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("LMC mix", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Output", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "+0.0 dB", "+10.0 dB", "+20.0 dB"]),
        p("Output mix", 1.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("Process order", 0.0f32, None, None, 0.0f32, "", ["Gate > TS > LF > HF > LMC", "TS > LF > Gate > HF > LMC", "LF > HF > Gate > TS > LMC", "HF > LF > LMC > TS > Gate", "LMC > HF > LF > TS > Gate"]),
    ] },
    EffectInfo { kind: EffectKind::PocketDistortion, name: "Pocket Distortion", params: &[
        p("Drive", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("BitCrush", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Gain", 1.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
        p("Stereo", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "", ["-100", "-50", "0", "50", "100"]),
        p("Kind", 0.0f32, None, None, 0.0f32, "", ["Soft", "Soft", "Tanh", "Exponential", "Hard clip"]),
        p("Bias", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "", ["-100", "-50", "0", "50", "100"]),
    ] },
    EffectInfo { kind: EffectKind::PocketLimiterClassic, name: "Pocket Limiter Classic", params: &[
        p("Threshold", 1.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
        p("Release", 0.699999988f32, Some(200.0f32), Some(1000.0f32), 1.0f32, "ms", ["200 ms", "308 ms", "500 ms", "800 ms", "1000 ms"]),
        p("Output gain", 0.666666687f32, Some(-24.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-15.0 dB", "-6.0 dB", "3.0 dB", "12.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::PocketLimiter, name: "Pocket Limiter", params: &[
        p("In gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Out gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Release", 0.200000003f32, Some(0.100000001f32), Some(2.0f32), 0.00999999978f32, "s", ["0.10 s", "0.11 s", "0.22 s", "0.70 s", "2.00 s"]),
        p("Threshold", 1.0f32, Some(-24.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-18.0 dB", "-12.0 dB", "-6.0 dB", "0.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::PocketLeveller, name: "Pocket Leveller", params: &[
        p("Gain", 0.737957299f32, Some(-60.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-60.0 dB", "-28.6 dB", "-12.4 dB", "+0.5 dB", "+12.0 dB"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100.0% L", "50.0% L", "mid", "50.0% R", "100.0% R"]),
    ] },
    EffectInfo { kind: EffectKind::PocketGate, name: "Pocket Gate", params: &[
        p("Threshold", 0.0f32, Some(-60.0f32), Some(6.0f32), 1.0f32, "dB", ["-60 dB", "-44 dB", "-27 dB", "-10 dB", "6 dB"]),
        p("Asymmetry", 0.0f32, Some(0.0f32), Some(66.0f32), 1.0f32, "dB", ["0 dB", "4 dB", "16 dB", "37 dB", "66 dB"]),
        p("Attack", 0.00999999978f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
        p("Attack curve", 0.0f32, Some(-1.0f32), Some(1.0f32), 0.100000001f32, "", ["-1.0", "-0.5", "0.0", "0.5", "1.0"]),
        p("Release", 0.25f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
        p("Release curve", 1.0f32, Some(-1.0f32), Some(1.0f32), 0.100000001f32, "", ["-1.0", "-0.5", "0.0", "0.5", "1.0"]),
        p("Mix", 1.0f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Hold", 0.25f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
    ] },
    EffectInfo { kind: EffectKind::PocketTranceDelay, name: "Pocket Trance Delay", params: &[
        p("Time", 0.774999976f32, None, None, 0.0f32, "", ["1/4", "3/8", "1/2", "3/4", "1/1"]),
        p("Feedback", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Filter", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Ping-Pong", "Ping-Pong", "Mirror", "Mirror"]),
        p("Input pan", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Dry pan", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::PocketTapeDelay, name: "Pocket Tape Delay", params: &[
        p("Time", 0.600000024f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "62 ms", "250 ms", "562 ms", "1000 ms"]),
        p("Feedback", 0.600000024f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Async", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Mix", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::PocketMultiFx, name: "Pocket MultiFX", params: &[
        p("FX kind", 0.0f32, None, None, 0.0f32, "", ["Delay", "Reverb", "HP Filter", "Phaser", "Vox"]),
        p("X", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Y", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("LFO rate", 0.610000014f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "4 bars"]),
        p("LFO amount", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Sine", "Saw", "Saw", "Square"]),
    ] },
    EffectInfo { kind: EffectKind::StrikeShaper, name: "Strike Shaper", params: &[
        p("Attack", 0.5f32, Some(-15.0f32), Some(15.0f32), 0.100000001f32, "dB", ["-15.0 dB", "-8.0 dB", "+0.0 dB", "+8.0 dB", "+15.0 dB"]),
        p("Sustain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-9.0 dB", "+0.0 dB", "+9.0 dB", "+24.0 dB"]),
        p("Output", 0.5f32, Some(-20.0f32), Some(6.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-8.0 dB", "+0.0 dB", "+2.5 dB", "+6.0 dB"]),
        p("Guard", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Link", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Detect high-pass", 0.0f32, None, None, 0.0f32, "", ["off", "53 Hz", "141 Hz", "376 Hz", "1.00 kHz"]),
    ] },
    EffectInfo { kind: EffectKind::PocketAutoduck, name: "Pocket Autoduck", params: &[
        p("Ducking", 0.500999987f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Attack", 0.100000001f32, Some(1.0f32), Some(250.0f32), 1.0f32, "ms", ["1 ms", "63 ms", "125 ms", "188 ms", "250 ms"]),
        p("Curve", 0.500999987f32, None, None, 0.0f32, "", ["100 %", "75 %", "50 %", "25 %", "Linear"]),
        p("Time", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Shift", 0.5f32, Some(-50.0f32), Some(50.0f32), 1.0f32, "%", ["-50 %", "-25 %", "0 %", "25 %", "50 %"]),
        p("Hold", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Shape", 0.0f32, None, None, 0.0f32, "", ["Accel", "Accel 2", "Decel", "Decel 2", "S-Curve 2"]),
    ] },
    EffectInfo { kind: EffectKind::PocketChorus, name: "Pocket Chorus", params: &[
        p("Rate", 0.400000006f32, Some(0.200000003f32), Some(4.19999981f32), 0.00999999978f32, "Hz", ["0.20 Hz", "0.45 Hz", "1.20 Hz", "2.45 Hz", "4.20 Hz"]),
        p("Depth", 0.600000024f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Stereo", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Mix", 0.600000024f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
    ] },
    EffectInfo { kind: EffectKind::PocketSpacer, name: "Pocket Spacer", params: &[
        p("L/R delay", 0.5f32, None, None, 0.0f32, "", ["300 ms", "38 ms", "off", "38 ms", "300 ms"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100 %", "50 %", "Center", "50 %", "100 %"]),
        p("Separation", 0.5f32, None, None, 0.0f32, "", ["-100 %", "-50 %", "off", "+50 %", "+100 %"]),
        p("L/R inversion", 0.0f32, None, None, 0.0f32, "", ["none", "left", "right", "right", "both"]),
        p("M/S delay", 0.5f32, None, None, 0.0f32, "", ["100 ms", "3.1 ms", "off", "3.1 ms", "100 ms"]),
        p("M/S inversion", 0.0f32, None, None, 0.0f32, "", ["none", "mid", "side", "side", "both"]),
        p("Stereo mode", 0.0f32, None, None, 0.0f32, "", ["Standard", "Output M/S", "Output M/S", "Input M/S", "Input M/S"]),
    ] },
    EffectInfo { kind: EffectKind::PocketStereoizer, name: "Pocket Stereoizer", params: &[
        p("Strength", 0.699999988f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Timbre", 0.519999981f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Focus", 0.75f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("L/R delay", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Pan", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::PocketWowFlutter, name: "Pocket Wow & Flutter", params: &[
        p("Wow rate", 0.184563994f32, Some(0.100000001f32), Some(5.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "1.33 Hz", "2.55 Hz", "3.78 Hz", "5.00 Hz"]),
        p("Wow sync", 0.200000003f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "16 beats"]),
        p("Wow amount", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Flutter rate", 0.0668179989f32, Some(5.0f32), Some(20.0f32), 0.00999999978f32, "Hz", ["5.00 Hz", "8.75 Hz", "12.50 Hz", "16.25 Hz", "20.00 Hz"]),
        p("Flutter sync", 0.100000001f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "16 beats"]),
        p("Flutter amount", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Random rate", 0.0895199999f32, Some(0.100000001f32), Some(10.0f32), 0.100000001f32, "Hz", ["0.1 Hz", "2.6 Hz", "5.0 Hz", "7.5 Hz", "10.0 Hz"]),
        p("Random sync", 0.800000012f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "16 beats"]),
        p("Random amount", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
    ] },
    EffectInfo { kind: EffectKind::PocketPhaser, name: "Pocket Phaser", params: &[
        p("LFO rate", 0.112222001f32, None, None, 0.0f32, "", ["1/4", "3/4", "4/1", "2 bars", "16 bars"]),
        p("LFO amount", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Feedback", 0.100000001f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Frequency", 0.25f32, Some(50.0f32), Some(16000.0f32), 1.0f32, "Hz", ["50 Hz", "1047 Hz", "4038 Hz", "9022 Hz", "16000 Hz"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Sync", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("LFO speed", 0.0f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "0.25 Hz", "1.34 Hz", "4.28 Hz", "10.00 Hz"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Saw", "Saw", "Square", "Square"]),
        p("Stereo", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
    ] },
    EffectInfo { kind: EffectKind::PocketFlanger, name: "Pocket Flanger", params: &[
        p("LFO rate", 0.400000006f32, None, None, 0.0f32, "", ["1/4", "3/4", "4/1", "2 bars", "16 bars"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("LFO speed", 0.550000012f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "0.25 Hz", "1.34 Hz", "4.28 Hz", "10.00 Hz"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Saw", "Saw", "Square", "Square"]),
        p("LFO amount", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Delay", 0.25f32, Some(0.0f32), Some(2.5f32), 0.00999999978f32, "ms", ["0.00 ms", "0.16 ms", "0.62 ms", "1.41 ms", "2.50 ms"]),
        p("Feedback", 0.75f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Invert feedback", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Stereo", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Invert mix", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::PocketTremolo, name: "Pocket Tremolo", params: &[
        p("Rate", 0.0454670005f32, Some(0.100000001f32), Some(20.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "5.07 Hz", "10.05 Hz", "15.02 Hz", "20.00 Hz"]),
        p("Rate sync", 0.0f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "16 beats"]),
        p("Amount max", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Amount min", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Phase offset", 0.0f32, Some(0.0f32), Some(360.0f32), 0.00999999978f32, "", ["0.00", "90.00", "180.00", "270.00", "360.00"]),
        p("Stereo offset", 0.0f32, Some(0.0f32), Some(360.0f32), 0.00999999978f32, "", ["0.00", "90.00", "180.00", "270.00", "360.00"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Shape", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Smooth", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Skew", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "", ["-100", "-50", "0", "50", "100"]),
        p("Width", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
    ] },
    EffectInfo { kind: EffectKind::PocketWaveshaper, name: "Pocket Waveshaper", params: &[
        p("Shape", 0.0f32, None, None, 0.0f32, "", ["Soft", "Crossover", "Fold", "Rectify", "CrossFold"]),
        p("Auto-gain", 0.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("X", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Y", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Drive", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Post gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "0.0 dB", "9.0 dB", "18.0 dB"]),
        p("Stereo spread", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["20.0 Hz", "112.5 Hz", "632.5 Hz", "3.56 kHz", "20.00 kHz"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["20.0 Hz", "112.5 Hz", "632.5 Hz", "3.56 kHz", "20.00 kHz"]),
        p("Bass", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "0.0 dB", "9.0 dB", "18.0 dB"]),
        p("Mid freq", 0.5f32, None, None, 0.0f32, "", ["500.0 Hz", "707.1 Hz", "1.00 kHz", "1.41 kHz", "2.00 kHz"]),
        p("Mid gain", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "0.0 dB", "9.0 dB", "18.0 dB"]),
        p("Treble", 0.5f32, Some(-18.0f32), Some(18.0f32), 0.100000001f32, "dB", ["-18.0 dB", "-9.0 dB", "0.0 dB", "9.0 dB", "18.0 dB"]),
        p("LFO shape", 0.0f32, None, None, 0.0f32, "", ["Sine", "Sine", "Saw", "Saw", "Square"]),
        p("LFO sync", 0.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("LFO rate", 0.5f32, None, None, 0.0f32, "", ["1/8", "3/8", "3/4", "2 beats", "4 bars"]),
        p("LFO rate free", 0.0f32, Some(0.0199999996f32), Some(9.92000008f32), 0.00999999978f32, "Hz", ["0.02 Hz", "0.17 Hz", "1.26 Hz", "4.20 Hz", "9.92 Hz"]),
        p("LFO to X", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
        p("LFO to Y", 0.0f32, Some(0.0f32), Some(100.0f32), 0.100000001f32, "%", ["0.0 %", "25.0 %", "50.0 %", "75.0 %", "100.0 %"]),
    ] },
    EffectInfo { kind: EffectKind::PocketCompressor, name: "Pocket Compressor", params: &[
        p("Thresh", 0.499000013f32, Some(-40.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-40.0 dB", "-30.0 dB", "-20.0 dB", "-10.0 dB", "-0.0 dB"]),
        p("Ratio", 0.0f32, None, None, 0.0f32, "", ["1.0:1", "2.2:1", "5.8:1", "11.7:1", "+inf"]),
        p("Attack", 0.600000024f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.1 ms", "12.5 ms", "28.1 ms", "50.0 ms"]),
        p("Release", 0.600000024f32, Some(10.0f32), Some(500.0f32), 0.100000001f32, "ms", ["10.0 ms", "40.6 ms", "132.5 ms", "285.6 ms", "500.0 ms"]),
        p("Level", 0.500100017f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "0.0 dB", "10.0 dB", "20.0 dB"]),
        p("Hold", 0.0f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.1 ms", "12.5 ms", "28.1 ms", "50.0 ms"]),
        p("Auto gain", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Input gain", 0.5f32, Some(-20.0f32), Some(20.0f32), 0.100000001f32, "dB", ["-20.0 dB", "-10.0 dB", "0.0 dB", "10.0 dB", "20.0 dB"]),
        p("RMS", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Off", "Off", "Off"]),
    ] },
    EffectInfo { kind: EffectKind::PocketSpreader, name: "Pocket Spreader", params: &[
        p("Width", 0.0f32, Some(0.0f32), Some(2.0f32), 0.100000001f32, "", ["0.0", "0.5", "1.0", "1.5", "2.0"]),
        p("Low bypass", 0.0f32, None, None, 0.0f32, "", ["10 Hz", "56 Hz", "316 Hz", "1.8 kHz", "10 kHz"]),
        p("Mono bass", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "", ["0", "25", "50", "75", "100"]),
        p("Separation", 0.5f32, None, None, 0.0f32, "", ["-100 %", "-50 %", "Original", "50 %", "100 %"]),
    ] },
    EffectInfo { kind: EffectKind::PocketComb, name: "Pocket Comb Filter", params: &[
        p("Mode", 0.0f32, None, None, 0.0f32, "", ["Manual", "Manual", "Lowest Note", "Lowest Note", "Detect Pitch"]),
        p("Pitch", 0.330000013f32, None, None, 0.0f32, "", ["1.0 Hz", "10.8 Hz", "157.2 Hz", "791.7 Hz", "2.50 kHz"]),
        p("Feedback", 0.800000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Mix", 0.75f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Offset", 0.5f32, Some(-2.0f32), Some(2.0f32), 1.0f32, "Oct", ["-2 Oct", "-1 Oct", "0 Oct", "+1 Oct", "+2 Oct"]),
        p("Smoothing", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0 %", "25 %", "50 %", "75 %", "100 %"]),
        p("Snap", 1.0f32, None, None, 0.0f32, "", ["Off", "On", "On", "On", "On"]),
        p("Polarity", 0.0f32, None, None, 0.0f32, "", ["Both +", "Both +", "Left -", "Right -", "Both -"]),
        p("Asymmetry", 0.5f32, Some(-5.0f32), Some(5.0f32), 0.100000001f32, "%", ["-5.0 %", "-2.5 %", "0.0 %", "2.5 %", "5.0 %"]),
        p("Pitch oct", 0.5f32, Some(-1.0f32), Some(6.0f32), 1.0f32, "", ["-1", "1", "3", "4", "6"]),
        p("Pitch note", 0.400000006f32, None, None, 0.0f32, "", ["C", "D#", "F#", "G#", "B"]),
    ] },
    EffectInfo { kind: EffectKind::PocketMultiband, name: "Pocket Multiband Compressor", params: &[
        p("Master gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Low crossover", 0.300000012f32, None, None, 0.0f32, "", ["20.0 Hz", "95.1 Hz", "452.5 Hz", "2.2 kHz", "10.2 kHz"]),
        p("High crossover", 0.699999988f32, None, None, 0.0f32, "", ["20.0 Hz", "95.1 Hz", "452.5 Hz", "2.2 kHz", "10.2 kHz"]),
        p("Solo", 0.0f32, None, None, 0.0f32, "", ["Off", "Low", "Mid", "Mid", "High"]),
        p("Dry mix", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "6%", "25%", "56%", "100%"]),
        p("Low input gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Low threshold", 1.0f32, Some(-48.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "-0.0 dB"]),
        p("Low ratio", 0.0f32, Some(1.0f32), Some(31.0f32), 0.100000001f32, "", ["1.0", "8.5", "16.0", "23.5", "31.0"]),
        p("Low attack", 0.300000012f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.1 ms", "12.5 ms", "28.1 ms", "50.0 ms"]),
        p("Low release", 0.300000012f32, Some(10.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["10.0 ms", "257.5 ms", "505.0 ms", "752.5 ms", "1000.0 ms"]),
        p("Low gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Low state", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Bypass", "Bypass", "Mute"]),
        p("Mid input gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Mid threshold", 1.0f32, Some(-48.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "-0.0 dB"]),
        p("Mid ratio", 0.0f32, Some(1.0f32), Some(31.0f32), 0.100000001f32, "", ["1.0", "8.5", "16.0", "23.5", "31.0"]),
        p("Mid attack", 0.300000012f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.1 ms", "12.5 ms", "28.1 ms", "50.0 ms"]),
        p("Mid release", 0.300000012f32, Some(10.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["10.0 ms", "257.5 ms", "505.0 ms", "752.5 ms", "1000.0 ms"]),
        p("Mid gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("Mid state", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Bypass", "Bypass", "Mute"]),
        p("High input gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("High threshold", 1.0f32, Some(-48.0f32), Some(-0.0f32), 0.100000001f32, "dB", ["-48.0 dB", "-36.0 dB", "-24.0 dB", "-12.0 dB", "-0.0 dB"]),
        p("High ratio", 0.0f32, Some(1.0f32), Some(31.0f32), 0.100000001f32, "", ["1.0", "8.5", "16.0", "23.5", "31.0"]),
        p("High attack", 0.300000012f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "ms", ["0.0 ms", "3.1 ms", "12.5 ms", "28.1 ms", "50.0 ms"]),
        p("High release", 0.300000012f32, Some(10.0f32), Some(1000.0f32), 0.100000001f32, "ms", ["10.0 ms", "257.5 ms", "505.0 ms", "752.5 ms", "1000.0 ms"]),
        p("High gain", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "0.0 dB", "12.0 dB", "24.0 dB"]),
        p("High state", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Bypass", "Bypass", "Mute"]),
        p("Low width", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Mid width", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("High width", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Width mode", 0.0f32, Some(1.0f32), Some(2.0f32), 1.0f32, "", ["Mode 1", "Mode 1", "Mode 2", "Mode 2", "Mode 2"]),
    ] },
    EffectInfo { kind: EffectKind::PocketTapeStop, name: "Pocket Tape Stop", params: &[
        p("Stop time", 0.200000003f32, None, None, 0.0f32, "", ["Off", "1.25 s", "2.50 s", "3.75 s", "5.00 s"]),
        p("Start time", 0.200000003f32, None, None, 0.0f32, "", ["Off", "1.25 s", "2.50 s", "3.75 s", "5.00 s"]),
        p("Stop time synced", 0.333333343f32, None, None, 0.0f32, "", ["Off", "3/8 beat", "1 beat", "4 beats", "16 beats"]),
        p("Start time synced", 0.333333343f32, None, None, 0.0f32, "", ["Off", "3/8 beat", "1 beat", "4 beats", "16 beats"]),
        p("Play", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "Off", "On", "On"]),
        p("Warp", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "0%", "50%", "100%"]),
        p("Sync", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "Off", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::PocketEq, name: "Pocket EQ", params: &[
        p("Gain 1", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("Frequency 1", 0.200000003f32, None, None, 0.0f32, "", ["32.0 Hz", "159.0 Hz", "789.6 Hz", "3.92 kHz", "19.48 kHz"]),
        p("Bandwidth 1", 0.5f32, Some(0.25f32), Some(7.25f32), 0.00999999978f32, "oct", ["0.25 oct", "2.00 oct", "3.75 oct", "5.50 oct", "7.25 oct"]),
        p("Kind 1", 0.50999999f32, None, None, 0.0f32, "", ["Low shelf", "Low shelf", "Peak", "Peak", "High shelf"]),
        p("Gain 2", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("Frequency 2", 0.400000006f32, None, None, 0.0f32, "", ["32.0 Hz", "159.0 Hz", "789.6 Hz", "3.92 kHz", "19.48 kHz"]),
        p("Bandwidth 2", 0.5f32, Some(0.25f32), Some(7.25f32), 0.00999999978f32, "oct", ["0.25 oct", "2.00 oct", "3.75 oct", "5.50 oct", "7.25 oct"]),
        p("Kind 2", 0.50999999f32, None, None, 0.0f32, "", ["Low shelf", "Low shelf", "Peak", "Peak", "High shelf"]),
        p("Gain 3", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("Frequency 3", 0.600000024f32, None, None, 0.0f32, "", ["32.0 Hz", "159.0 Hz", "789.6 Hz", "3.92 kHz", "19.48 kHz"]),
        p("Bandwidth 3", 0.5f32, Some(0.25f32), Some(7.25f32), 0.00999999978f32, "oct", ["0.25 oct", "2.00 oct", "3.75 oct", "5.50 oct", "7.25 oct"]),
        p("Kind 3", 0.50999999f32, None, None, 0.0f32, "", ["Low shelf", "Low shelf", "Peak", "Peak", "High shelf"]),
        p("Gain 4", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("Frequency 4", 0.800000012f32, None, None, 0.0f32, "", ["32.0 Hz", "159.0 Hz", "789.6 Hz", "3.92 kHz", "19.48 kHz"]),
        p("Bandwidth 4", 0.5f32, Some(0.25f32), Some(7.25f32), 0.00999999978f32, "oct", ["0.25 oct", "2.00 oct", "3.75 oct", "5.50 oct", "7.25 oct"]),
        p("Kind 4", 0.50999999f32, None, None, 0.0f32, "", ["Low shelf", "Low shelf", "Peak", "Peak", "High shelf"]),
        p("Channel 1", 0.0f32, None, None, 0.0f32, "", ["Both", "Left", "Right", "Left + / right -", "Left - / right +"]),
        p("Channel 2", 0.0f32, None, None, 0.0f32, "", ["Both", "Left", "Right", "Left + / right -", "Left - / right +"]),
        p("Channel 3", 0.0f32, None, None, 0.0f32, "", ["Both", "Left", "Right", "Left + / right -", "Left - / right +"]),
        p("Channel 4", 0.0f32, None, None, 0.0f32, "", ["Both", "Left", "Right", "Left + / right -", "Left - / right +"]),
    ] },
    EffectInfo { kind: EffectKind::PocketGraphicEq, name: "Pocket Graphic EQ", params: &[
        p("80 Hz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("160 Hz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("375 Hz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("750 Hz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("1.5 kHz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("3 kHz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("6 kHz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
        p("12 kHz", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "0.0 dB", "6.0 dB", "12.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::PocketFilter, name: "Pocket Filter", params: &[
        p("Frequency", 0.699999988f32, Some(16.0f32), Some(20171.0996f32), 0.100000001f32, "Hz", ["16.0 Hz", "95.3 Hz", "568.1 Hz", "3385.1 Hz", "20171.1 Hz"]),
        p("Q", 0.0f32, Some(0.800000012f32), Some(2.79999995f32), 0.00999999978f32, "", ["0.80", "0.93", "1.30", "1.92", "2.80"]),
        p("Type", 0.0f32, None, None, 0.0f32, "", ["LP", "LP", "BP", "BP", "HP"]),
        p("Slope", 0.5f32, Some(24.0f32), Some(96.0f32), 1.0f32, "dB/O", ["24 dB/O", "24 dB/O", "48 dB/O", "48 dB/O", "96 dB/O"]),
    ] },
    EffectInfo { kind: EffectKind::PocketReverbClassic, name: "Pocket Reverb Classic", params: &[
        p("Decay", 0.400000006f32, Some(0.100000001f32), Some(20.0f32), 0.100000001f32, "s", ["0.1 s", "0.4 s", "2.6 s", "8.5 s", "20.0 s"]),
        p("High damping", 0.800000012f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Mix", 0.400000006f32, None, None, 0.0f32, "", ["-inf dB", "-25.6 dB", "-15.0 dB", "-4.5 dB", "6.0 dB"]),
        p("Predelay", 0.0f32, Some(0.0f32), Some(250.0f32), 1.0f32, "ms", ["0 ms", "63 ms", "125 ms", "188 ms", "250 ms"]),
        p("Room size", 1.0f32, Some(1.0f32), Some(100.0f32), 1.0f32, "", ["1", "26", "51", "75", "100"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["Off", "764 Hz", "1510 Hz", "2255 Hz", "3000 Hz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Input", 1.0f32, None, None, 0.0f32, "", ["-inf dB", "-25.6 dB", "-15.0 dB", "-4.5 dB", "6.0 dB"]),
        p("ER", 0.25f32, None, None, 0.0f32, "", ["-inf dB", "-25.6 dB", "-15.0 dB", "-4.5 dB", "6.0 dB"]),
        p("Dry level", 0.0f32, None, None, 0.0f32, "", ["-inf dB", "-25.6 dB", "-15.0 dB", "-4.5 dB", "6.0 dB"]),
        p("Input off", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Muted", "Muted", "Muted"]),
        p("Dry off", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Muted", "Muted", "Muted"]),
        p("ER off", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Muted", "Muted", "Muted"]),
        p("Wet off", 0.0f32, None, None, 0.0f32, "", ["On", "On", "Muted", "Muted", "Muted"]),
        p("Bass mult", 0.0f32, Some(0.200000003f32), Some(3.0f32), 0.100000001f32, "", ["x0.2", "x0.9", "x1.6", "x2.3", "x3.0"]),
        p("Crossover", 0.0f32, Some(25.0f32), Some(2000.0f32), 1.0f32, "Hz", ["25 Hz", "519 Hz", "1013 Hz", "1506 Hz", "2000 Hz"]),
        p("Mod rate", 0.499000013f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "2.57 Hz", "5.05 Hz", "7.52 Hz", "10.00 Hz"]),
        p("Mod depth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::PocketReverb2, name: "Pocket Reverb 2", params: &[
        p("High cut", 0.159999996f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Low cut", 0.0186999999f32, None, None, 0.0f32, "", ["Off", "764 Hz", "1510 Hz", "2255 Hz", "3000 Hz"]),
        p("Size", 0.5f32, Some(1.0f32), Some(100.0f32), 1.0f32, "", ["1", "26", "51", "75", "100"]),
        p("Decay", 0.0680000037f32, Some(0.100000001f32), Some(20.0f32), 0.100000001f32, "s", ["0.1 s", "5.1 s", "10.1 s", "15.0 s", "20.0 s"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Damping", 0.159999996f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Dry", 0.800000012f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("ER", 0.800000012f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("Wet", 0.560000002f32, Some(0.0f32), Some(125.0f32), 1.0f32, "%", ["0%", "31%", "62%", "94%", "125%"]),
        p("Side input", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Delay", 0.0f32, Some(0.0f32), Some(1000.0f32), 1.0f32, "ms", ["0 ms", "250 ms", "500 ms", "750 ms", "1000 ms"]),
        p("Tempo", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Mod", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Bass", 0.280000001f32, Some(0.200000003f32), Some(3.0f32), 0.100000001f32, "", ["x0.2", "x0.9", "x1.6", "x2.3", "x3.0"]),
        p("Separation", 0.5f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Speed", 0.330000013f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "0.25 Hz", "1.34 Hz", "4.28 Hz", "10.00 Hz"]),
        p("Crossover", 0.240500003f32, Some(25.0f32), Some(2000.0f32), 1.0f32, "Hz", ["25 Hz", "519 Hz", "1013 Hz", "1506 Hz", "2000 Hz"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "Centre", "50% R", "100% R"]),
    ] },
    EffectInfo { kind: EffectKind::PocketReverb, name: "Pocket Reverb", params: &[
        p("Decay", 0.400000006f32, Some(0.100000001f32), Some(20.0f32), 0.100000001f32, "s", ["0.1 s", "0.4 s", "2.6 s", "8.5 s", "20.0 s"]),
        p("High damping", 0.800000012f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Mix", 0.400000006f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["100% L", "50% L", "Centre", "50% R", "100% R"]),
        p("ER", 0.25f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "6%", "25%", "56%", "100%"]),
        p("Predelay", 0.0f32, Some(0.0f32), Some(250.0f32), 1.0f32, "ms", ["0 ms", "63 ms", "125 ms", "188 ms", "250 ms"]),
        p("Room size", 1.0f32, Some(1.0f32), Some(100.0f32), 1.0f32, "", ["1", "26", "51", "75", "100"]),
        p("Diffusion", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(0.0f32), Some(200.0f32), 1.0f32, "%", ["0%", "50%", "100%", "150%", "200%"]),
        p("Low cut", 0.0f32, None, None, 0.0f32, "", ["Off", "764 Hz", "1510 Hz", "2255 Hz", "3000 Hz"]),
        p("High cut", 1.0f32, None, None, 0.0f32, "", ["0.5 kHz", "5.9 kHz", "11.3 kHz", "16.7 kHz", "Off"]),
        p("Mod rate", 0.499000013f32, Some(0.100000001f32), Some(10.0f32), 0.00999999978f32, "Hz", ["0.10 Hz", "2.57 Hz", "5.05 Hz", "7.52 Hz", "10.00 Hz"]),
        p("Mod depth", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Wet gain", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry level", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::RackMixer, name: "Chain mixer", params: &[
        p("Volume", 0.850000024f32, None, None, 0.0f32, "", ["-inf dB", "-28.9 dB", "-14.0 dB", "-4.0 dB", "6.0 dB"]),
        p("Pan", 0.5f32, None, None, 0.0f32, "", ["50L", "25L", "C", "25R", "50R"]),
        p("Chain select", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Edison, name: "Edison", params: &[
        p("Record mode", 0.333333343f32, None, None, 0.0f32, "", ["Now", "On input", "Input", "Input", "On play"]),
        p("Append", 1.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Mute input", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Slave playback to host", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Loop", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
        p("Maximum recording time", 0.833333313f32, None, None, 0.0f32, "", ["Forever", "3 min", "5 min", "30 min", "60 min"]),
        p("Noise threshold", 0.0199999996f32, None, None, 0.0f32, "", ["-inf dB", "-12.0 dB", "-6.0 dB", "-2.5 dB", "0.0 dB"]),
        p("Ignore own selection", 0.0f32, None, None, 0.0f32, "", ["off", "off", "on", "on", "on"]),
    ] },
    EffectInfo { kind: EffectKind::AnvilBus, name: "Anvil Bus", params: &[
        p("Drive", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Drive type", 0.0f32, None, None, 0.0f32, "", ["Soft", "Medium", "Medium", "Hard", "Hard"]),
        p("Crunch", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Damp", 1.0f32, None, None, 0.0f32, "", ["500 Hz", "1.26 kHz", "3.16 kHz", "7.95 kHz", "20.00 kHz"]),
        p("Transients", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Boom", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Boom freq.", 0.333333343f32, Some(30.0f32), Some(90.0f32), 0.100000001f32, "Hz", ["30.0 Hz", "45.0 Hz", "60.0 Hz", "75.0 Hz", "90.0 Hz"]),
        p("Boom decay", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Comp", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Trim", 1.0f32, Some(-70.0f32), Some(0.0f32), 0.100000001f32, "dB", ["-70.0 dB", "-39.4 dB", "-17.5 dB", "-4.4 dB", "0.0 dB"]),
        p("Output", 0.769230783f32, Some(-40.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-40.0 dB", "-27.0 dB", "-14.0 dB", "-1.0 dB", "+12.0 dB"]),
        p("Dry/Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Corrode, name: "Corrode", params: &[
        p("Amount", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Frequency", 0.676992476f32, None, None, 0.0f32, "", ["20 Hz", "110 Hz", "600 Hz", "3.29 kHz", "18.00 kHz"]),
        p("Width", 0.166666672f32, Some(0.100000001f32), Some(2.5f32), 0.00999999978f32, "oct", ["0.10 oct", "0.70 oct", "1.30 oct", "1.90 oct", "2.50 oct"]),
        p("Noise", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Stereo", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
    ] },
    EffectInfo { kind: EffectKind::Soundboard, name: "Soundboard", params: &[
        p("Type", 0.5f32, None, None, 0.0f32, "", ["Beam", "String", "Membrane", "Pipe", "Tube"]),
        p("Quality", 1.0f32, None, None, 0.0f32, "", ["Eco", "Mid", "High", "High", "Full"]),
        p("Tune", 0.25f32, None, None, 0.0f32, "", ["16 Hz", "66 Hz", "262 Hz", "1.06 kHz", "4.19 kHz"]),
        p("Decay", 0.5f32, Some(0.100000001f32), Some(31.0f32), 0.00999999978f32, "s", ["0.10 s", "0.20 s", "1.25 s", "7.00 s", "31.00 s"]),
        p("Material", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Brightness", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Inharmonics", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Radius", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Opening", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Ratio", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Hit", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Listen L", 0.300000012f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Listen R", 0.699999988f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Spread", 0.5f32, Some(-1.0f32), Some(1.0f32), 0.00999999978f32, "st", ["-1.00 st", "-0.50 st", "+0.00 st", "+0.50 st", "+1.00 st"]),
        p("Gain", 0.0f32, Some(0.0f32), Some(30.0f32), 0.100000001f32, "dB", ["+0.0 dB", "+7.5 dB", "+15.0 dB", "+22.5 dB", "+30.0 dB"]),
        p("Bleed", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry/Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Width", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Filter", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Filter freq.", 0.508949935f32, None, None, 0.0f32, "", ["50 Hz", "218 Hz", "949 Hz", "4.13 kHz", "18.00 kHz"]),
        p("Filter width", 0.411764711f32, Some(0.5f32), Some(9.0f32), 0.100000001f32, "oct", ["0.5 oct", "2.6 oct", "4.8 oct", "6.9 oct", "9.0 oct"]),
    ] },
    EffectInfo { kind: EffectKind::Platter, name: "Platter", params: &[
        p("Drive", 0.330000013f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tracing drive", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Tracing freq.", 0.508949935f32, None, None, 0.0f32, "", ["50 Hz", "218 Hz", "949 Hz", "4.13 kHz", "18.00 kHz"]),
        p("Pinch drive", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pinch freq.", 0.444425523f32, None, None, 0.0f32, "", ["50 Hz", "218 Hz", "949 Hz", "4.13 kHz", "18.00 kHz"]),
        p("Crackle volume", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Crackle density", 0.200000003f32, Some(0.0f32), Some(50.0f32), 0.100000001f32, "", ["0.0", "12.5", "25.0", "37.5", "50.0"]),
        p("Tracing", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Tracing width", 1.0f32, Some(0.100000001f32), Some(3.0f32), 0.00999999978f32, "", ["0.10", "0.82", "1.55", "2.27", "3.00"]),
        p("Pinch", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Pinch width", 0.0758620724f32, Some(0.100000001f32), Some(3.0f32), 0.00999999978f32, "", ["0.10", "0.82", "1.55", "2.27", "3.00"]),
        p("Hard", 0.0f32, None, None, 0.0f32, "", ["Soft", "Soft", "Hard", "Hard", "Hard"]),
        p("Mono", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
    ] },
    EffectInfo { kind: EffectKind::Timeprism, name: "Timeprism", params: &[
        p("Time", 0.564340591f32, Some(10.0f32), Some(3000.0f32), 1.0f32, "ms", ["10 ms", "42 ms", "173 ms", "721 ms", "3000 ms"]),
        p("Feedback", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Shift", 0.5f32, Some(-400.0f32), Some(400.0f32), 0.100000001f32, "Hz", ["-400.0 Hz", "-200.0 Hz", "+0.0 Hz", "+200.0 Hz", "+400.0 Hz"]),
        p("Tilt", 0.5f32, Some(-2.0f32), Some(2.0f32), 0.00999999978f32, "", ["-2.00", "-1.00", "+0.00", "+1.00", "+2.00"]),
        p("Spray", 0.0f32, Some(0.0f32), Some(400.0f32), 1.0f32, "ms", ["0 ms", "100 ms", "200 ms", "300 ms", "400 ms"]),
        p("Delay mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry/Wet", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mask", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Stereo", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Input", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Delay", 1.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Time mode", 0.0f32, None, None, 0.0f32, "", ["Time", "Notes", "16th", "16th T", "16th D"]),
        p("Notes", 0.714285731f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("16ths", 0.13333334f32, Some(1.0f32), Some(16.0f32), 1.0f32, "", ["1", "5", "9", "12", "16"]),
        p("Freezer", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Freeze", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Freeze mode", 0.0f32, None, None, 0.0f32, "", ["Manual", "Manual", "Retrigger", "Retrigger", "Retrigger"]),
        p("Retrigger", 1.0f32, None, None, 0.0f32, "", ["Onsets", "Onsets", "Sync", "Sync", "Sync"]),
        p("Sync units", 0.0f32, None, None, 0.0f32, "", ["Off", "Off", "On", "On", "On"]),
        p("Interval", 0.517953157f32, Some(20.0f32), Some(10000.0f32), 1.0f32, "ms", ["20 ms", "95 ms", "447 ms", "2115 ms", "10000 ms"]),
        p("Interval beats", 0.285714298f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Fade type", 0.0f32, None, None, 0.0f32, "", ["Crossfade", "Crossfade", "Envelope", "Envelope", "Envelope"]),
        p("Fade in", 0.120887175f32, Some(2.0f32), Some(10000.0f32), 1.0f32, "ms", ["2 ms", "17 ms", "141 ms", "1189 ms", "10000 ms"]),
        p("Fade out", 0.111535139f32, Some(20.0f32), Some(10000.0f32), 1.0f32, "ms", ["20 ms", "95 ms", "447 ms", "2115 ms", "10000 ms"]),
        p("X-fade", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Sensitivity", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Resolution", 1.0f32, None, None, 0.0f32, "", ["Low", "Mid", "High", "High", "Ultra"]),
        p("Order", 0.0f32, None, None, 0.0f32, "", ["Frz > Dly", "Frz > Dly", "Dly > Frz", "Dly > Frz", "Dly > Frz"]),
    ] },
    EffectInfo { kind: EffectKind::Harmonia, name: "Harmonia", params: &[
        p("Frequency", 0.472340494f32, None, None, 0.0f32, "", ["8 Hz", "32 Hz", "128 Hz", "506 Hz", "2.00 kHz"]),
        p("Decay", 0.697507322f32, None, None, 0.0f32, "", ["1 ms", "12 ms", "141 ms", "1.68 s", "20.00 s"]),
        p("Stretch", 0.5f32, Some(-100.0f32), Some(100.0f32), 1.0f32, "%", ["-100%", "-50%", "+0%", "+50%", "+100%"]),
        p("Shift", 0.5f32, Some(-48.0f32), Some(48.0f32), 0.100000001f32, "st", ["-48.0 st", "-24.0 st", "+0.0 st", "+24.0 st", "+48.0 st"]),
        p("HF damp", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("LF damp", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Dry/Wet", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Mod", 0.0f32, None, None, 0.0f32, "", ["None", "Chorus", "Wander", "Wander", "Granular"]),
        p("Mod rate", 0.100000001f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Pitch mod", 0.0f32, Some(0.0f32), Some(4.0f32), 0.00999999978f32, "st", ["0.00 st", "1.00 st", "2.00 st", "3.00 st", "4.00 st"]),
        p("Harmonics", 1.0f32, Some(1.0f32), Some(256.0f32), 1.0f32, "", ["1", "65", "129", "192", "256"]),
        p("Unison", 0.0f32, Some(1.0f32), Some(9.0f32), 1.0f32, "", ["1", "3", "5", "5", "9"]),
        p("Unison amount", 0.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Input", 0.5f32, Some(-24.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-24.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+24.0 dB"]),
    ] },
    EffectInfo { kind: EffectKind::Diptych, name: "Diptych", params: &[
        p("Mode", 0.166666672f32, None, None, 0.0f32, "", ["1", "3", "4", "2+4", "3+4"]),
        p("Input", 0.333333343f32, Some(-12.0f32), Some(24.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-3.0 dB", "+6.0 dB", "+15.0 dB", "+24.0 dB"]),
        p("Mix", 0.5f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Cross-mix", 1.0f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Noise", 0.200000003f32, Some(0.0f32), Some(100.0f32), 1.0f32, "%", ["0%", "25%", "50%", "75%", "100%"]),
        p("Input mode", 0.0f32, None, None, 0.0f32, "", ["Stereo", "Stereo", "Mono", "Mono", "Mono"]),
        p("Output", 0.5f32, Some(-12.0f32), Some(12.0f32), 0.100000001f32, "dB", ["-12.0 dB", "-6.0 dB", "+0.0 dB", "+6.0 dB", "+12.0 dB"]),
    ] },
];

/// Non-default parameters `makeEffectSlot` writes beyond the named defaults: (kind, index, value).
#[rustfmt::skip]
static SLOT_OVERRIDES: &[(EffectKind, usize, f32)] = &[
    (EffectKind::LuxeVerb, 69, 1.0f32),
    (EffectKind::ApexLimiter, 24, 1.0f32),
    (EffectKind::HushDeEsser, 27, 1.0f32),
    (EffectKind::HushDeEsser, 28, 1.0f32),
    (EffectKind::Ember, 163, 1.0f32),
    (EffectKind::EpochVerb, 18, 1.0f32),
    (EffectKind::EpochVerb, 19, 1.0f32),
    (EffectKind::EpochVerb, 20, 1.0f32),
    (EffectKind::Atrium, 23, 1.0f32),
    (EffectKind::FoilPlate, 17, 1.0f32),
    (EffectKind::FoilPlate, 18, 1.0f32),
    (EffectKind::Halo, 13, 1.0f32),
    (EffectKind::Horizon, 25, 1.0f32),
    (EffectKind::Horizon, 26, 1.0f32),
    (EffectKind::Echoform, 108, 1.0f32),
    (EffectKind::SpiralEcho, 9, 1.0f32),
    (EffectKind::SpiralEcho, 10, 1.0f32),
    (EffectKind::LatticeMod, 37, 1.0f32),
    (EffectKind::CrestCompressor, 54, 1.0f32),
    (EffectKind::SentryGate, 32, 1.0f32),
    (EffectKind::VoiceShift, 8, 1.0f32),
];

/// Length of the factory `state` a fresh slot of this kind carries (0 = none). The state bytes
/// themselves (Gross Beat's factory bank, the Visualizer's default scene) are not ported.
#[rustfmt::skip]
static DEFAULT_STATE_LEN: &[(EffectKind, usize)] = &[
    (EffectKind::GrossBeat, 27058),
    (EffectKind::Visualizer, 701),
];

/// `upgradeLoadedEffectParams` rules: (kind, index, highest savedCount still upgraded, value).
#[rustfmt::skip]
static UPGRADE_RULES: &[(EffectKind, usize, usize, f32)] = &[
    (EffectKind::Compressor, 18, 18, 0.0f32),
    (EffectKind::Compressor, 20, 20, 0.0f32),
    (EffectKind::Compressor, 21, 21, 0.0f32),
    (EffectKind::Compressor, 22, 22, 0.0f32),
    (EffectKind::Compressor, 23, 23, 0.0f32),
    (EffectKind::Compressor, 24, 24, 0.0f32),
    (EffectKind::Compressor, 25, 25, 0.0f32),
    (EffectKind::Compressor, 26, 26, 0.0f32),
    (EffectKind::Compressor, 27, 27, 0.0f32),
    (EffectKind::Compressor, 28, 28, 0.0f32),
    (EffectKind::Compressor, 29, 29, 0.0f32),
    (EffectKind::Compressor, 30, 30, 0.0f32),
    (EffectKind::Compressor, 31, 31, 0.0f32),
    (EffectKind::Compressor, 32, 32, 0.0f32),
    (EffectKind::Compressor, 33, 33, 0.0f32),
    (EffectKind::Compressor, 34, 34, 0.0f32),
    (EffectKind::Compressor, 35, 35, 0.0f32),
    (EffectKind::Compressor, 36, 36, 0.0f32),
    (EffectKind::Compressor, 37, 37, 0.0f32),
    (EffectKind::AutoPan, 35, 35, 0.0f32),
    (EffectKind::PitchCorrect, 43, 43, 0.0f32),
    (EffectKind::LuxeVerb, 69, 69, 0.0f32),
    (EffectKind::LovePhilter, 48, 48, 1.0f32),
    (EffectKind::LovePhilter, 49, 48, 0.0f32),
    (EffectKind::LovePhilter, 50, 48, 0.0f32),
    (EffectKind::LovePhilter, 52, 48, 1.0f32),
    (EffectKind::LovePhilter, 53, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 55, 48, 1.0f32),
    (EffectKind::LovePhilter, 56, 48, 0.0f32),
    (EffectKind::LovePhilter, 57, 48, 0.0f32),
    (EffectKind::LovePhilter, 59, 48, 1.0f32),
    (EffectKind::LovePhilter, 60, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 62, 48, 1.0f32),
    (EffectKind::LovePhilter, 63, 48, 0.0f32),
    (EffectKind::LovePhilter, 64, 48, 0.0f32),
    (EffectKind::LovePhilter, 66, 48, 1.0f32),
    (EffectKind::LovePhilter, 67, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 69, 48, 1.0f32),
    (EffectKind::LovePhilter, 70, 48, 0.0f32),
    (EffectKind::LovePhilter, 71, 48, 0.0f32),
    (EffectKind::LovePhilter, 73, 48, 1.0f32),
    (EffectKind::LovePhilter, 74, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 76, 48, 1.0f32),
    (EffectKind::LovePhilter, 77, 48, 0.0f32),
    (EffectKind::LovePhilter, 78, 48, 0.0f32),
    (EffectKind::LovePhilter, 80, 48, 1.0f32),
    (EffectKind::LovePhilter, 81, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 83, 48, 1.0f32),
    (EffectKind::LovePhilter, 84, 48, 0.0f32),
    (EffectKind::LovePhilter, 85, 48, 0.0f32),
    (EffectKind::LovePhilter, 87, 48, 1.0f32),
    (EffectKind::LovePhilter, 88, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 90, 48, 1.0f32),
    (EffectKind::LovePhilter, 91, 48, 0.0f32),
    (EffectKind::LovePhilter, 92, 48, 0.0f32),
    (EffectKind::LovePhilter, 94, 48, 1.0f32),
    (EffectKind::LovePhilter, 95, 48, 0.899999976f32),
    (EffectKind::LovePhilter, 97, 48, 1.0f32),
    (EffectKind::LovePhilter, 98, 48, 0.0f32),
    (EffectKind::LovePhilter, 99, 48, 0.0f32),
    (EffectKind::LovePhilter, 101, 48, 1.0f32),
    (EffectKind::LovePhilter, 102, 48, 0.899999976f32),
    (EffectKind::FacetEq, 125, 125, 0.0f32),
    (EffectKind::ApexLimiter, 24, 24, 0.0f32),
    (EffectKind::GlowLeveler, 8, 8, 0.0f32),
    (EffectKind::GlowLeveler, 10, 10, 0.0f32),
    (EffectKind::HushDeEsser, 22, 22, 0.0f32),
    (EffectKind::HushDeEsser, 27, 27, 0.0f32),
    (EffectKind::HushDeEsser, 28, 28, 0.0f32),
    (EffectKind::HushDeEsser, 29, 29, 0.0f32),
    (EffectKind::HushDeEsser, 30, 30, 0.0f32),
    (EffectKind::HushDeEsser, 31, 31, 0.0f32),
    (EffectKind::HushDeEsser, 32, 32, 0.0f32),
    (EffectKind::HushDeEsser, 33, 33, 0.0f32),
    (EffectKind::HushDeEsser, 34, 34, 0.0f32),
    (EffectKind::Aether, 7, 7, 0.0f32),
    (EffectKind::Aether, 10, 10, 0.0f32),
    (EffectKind::Aether, 11, 11, 0.0f32),
    (EffectKind::Aether, 12, 12, 0.0f32),
    (EffectKind::Aether, 13, 13, 0.0f32),
    (EffectKind::Aether, 14, 14, 0.0f32),
    (EffectKind::Aether, 15, 15, 0.0f32),
    (EffectKind::Aether, 16, 16, 0.0f32),
    (EffectKind::Aether, 17, 17, 0.0f32),
    (EffectKind::Aether, 18, 18, 0.0f32),
    (EffectKind::Aether, 19, 19, 0.0f32),
    (EffectKind::Aether, 20, 20, 0.0f32),
    (EffectKind::Ember, 157, 157, 0.0f32),
    (EffectKind::Ember, 159, 159, 0.0f32),
    (EffectKind::Ember, 160, 160, 0.0f32),
    (EffectKind::Ember, 161, 161, 0.0f32),
    (EffectKind::Ember, 163, 163, 0.0f32),
    (EffectKind::EpochVerb, 17, 17, 0.0f32),
    (EffectKind::EpochVerb, 18, 18, 0.0f32),
    (EffectKind::EpochVerb, 19, 19, 0.0f32),
    (EffectKind::EpochVerb, 20, 20, 0.0f32),
    (EffectKind::EpochVerb, 21, 21, 0.0f32),
    (EffectKind::Atrium, 22, 22, 0.0f32),
    (EffectKind::Atrium, 23, 23, 0.0f32),
    (EffectKind::Atrium, 24, 24, 0.0f32),
    (EffectKind::FoilPlate, 16, 16, 0.0f32),
    (EffectKind::FoilPlate, 17, 17, 0.0f32),
    (EffectKind::FoilPlate, 18, 18, 0.0f32),
    (EffectKind::Nebula, 14, 14, 0.0f32),
    (EffectKind::Nebula, 15, 15, 0.0f32),
    (EffectKind::Halo, 12, 12, 0.0f32),
    (EffectKind::Halo, 13, 13, 0.0f32),
    (EffectKind::Horizon, 24, 24, 0.0f32),
    (EffectKind::Horizon, 25, 25, 0.0f32),
    (EffectKind::Horizon, 26, 26, 0.0f32),
    (EffectKind::Echoform, 104, 104, 0.0f32),
    (EffectKind::Echoform, 106, 106, 0.0f32),
    (EffectKind::Echoform, 108, 108, 0.0f32),
    (EffectKind::Echoform, 109, 109, 0.0f32),
    (EffectKind::Echoform, 115, 115, 0.0f32),
    (EffectKind::SpiralEcho, 8, 8, 0.0f32),
    (EffectKind::SpiralEcho, 9, 9, 0.0f32),
    (EffectKind::SpiralEcho, 10, 10, 0.0f32),
    (EffectKind::Orbit, 6, 6, 0.0f32),
    (EffectKind::Orbit, 7, 7, 0.0f32),
    (EffectKind::Orbit, 8, 8, 0.0f32),
    (EffectKind::LatticeMod, 36, 36, 0.0f32),
    (EffectKind::LatticeMod, 37, 37, 0.0f32),
    (EffectKind::CrestCompressor, 51, 51, 0.0f32),
    (EffectKind::CrestCompressor, 54, 54, 0.0f32),
    (EffectKind::PrismMultiband, 87, 87, 0.0f32),
    (EffectKind::PrismMultiband, 154, 154, 0.0f32),
    (EffectKind::PrismMultiband, 155, 155, 0.0f32),
    (EffectKind::PrismMultiband, 157, 157, 0.0f32),
    (EffectKind::PrismMultiband, 158, 157, 0.0f32),
    (EffectKind::SentryGate, 28, 28, 0.0f32),
    (EffectKind::SentryGate, 32, 32, 0.0f32),
    (EffectKind::QuellDenoiser, 4, 4, 0.0f32),
    (EffectKind::GeminiDoubler, 54, 54, 0.0f32),
    (EffectKind::GeminiDoubler, 55, 55, 0.0f32),
    (EffectKind::VoiceShift, 7, 7, 0.0f32),
    (EffectKind::VoiceShift, 8, 8, 0.0f32),
    (EffectKind::FlLowLifter, 15, 15, 0.0f32),
    (EffectKind::FlLowLifter, 16, 16, 0.0f32),
    (EffectKind::FlLowLifter, 17, 17, 0.0f32),
    (EffectKind::FlLowLifter, 18, 18, 0.0f32),
    (EffectKind::FlLowLifter, 19, 19, 0.0f32),
    (EffectKind::FlLowLifter, 20, 20, 0.0f32),
    (EffectKind::FlLowLifter, 21, 21, 0.0f32),
];

/// Hidden (state) parameter indices per kind: those evidenced by the oracle's `makeEffectSlot` /
/// `upgradeLoadedEffectParams` / `hiddenEffectParamName`, plus the hand-ported Compressor and
/// Crest ranges. Sorted; empty for kinds with none.
#[rustfmt::skip]
static HIDDEN_INDICES: &[(EffectKind, &[usize])] = &[
    (EffectKind::Compressor, &[20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65]),
    (EffectKind::LuxeVerb, &[69]),
    (EffectKind::FacetEq, &[125]),
    (EffectKind::ApexLimiter, &[24]),
    (EffectKind::RidgeStrip, &[92]),
    (EffectKind::HushDeEsser, &[27, 28, 29, 30, 31, 32, 33, 34]),
    (EffectKind::Aether, &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]),
    (EffectKind::Ember, &[163]),
    (EffectKind::EpochVerb, &[18, 19, 20, 21]),
    (EffectKind::Atrium, &[23, 24]),
    (EffectKind::FoilPlate, &[17, 18]),
    (EffectKind::Nebula, &[15]),
    (EffectKind::Halo, &[13]),
    (EffectKind::Horizon, &[25, 26]),
    (EffectKind::Echoform, &[108, 109, 115]),
    (EffectKind::SpiralEcho, &[9, 10]),
    (EffectKind::Orbit, &[7, 8]),
    (EffectKind::LatticeMod, &[37]),
    (EffectKind::CrestCompressor, &[52, 53, 54]),
    (EffectKind::PrismMultiband, &[157, 158]),
    (EffectKind::SentryGate, &[32]),
    (EffectKind::VoiceShift, &[8]),
    (EffectKind::FlLowLifter, &[15, 16, 17, 18, 19, 20, 21]),
];

/// Hidden parameters that have a control on the effect's panel (`hiddenEffectParamName`).
#[rustfmt::skip]
static HIDDEN_WITH_CONTROL: &[(EffectKind, usize, &str)] = &[
    (EffectKind::RidgeStrip, 92, "32C voicing"),
];


mod helpers;
pub use helpers::*;

fn info(kind: EffectKind) -> &'static EffectInfo {
    EFFECTS
        .iter()
        .find(|e| e.kind == kind)
        .expect("every EffectKind has an entry")
}

/// Every `EffectKind`, in enum order.
pub fn all_kinds() -> impl Iterator<Item = EffectKind> {
    EFFECTS.iter().map(|e| e.kind)
}

/// The UI name of `kind` (C++ `EffectInfo::name`).
pub fn effect_name(kind: EffectKind) -> &'static str {
    info(kind).name
}

/// The kind whose UI name is `name`; names are unique.
pub fn effect_from_name(name: &str) -> Option<EffectKind> {
    EFFECTS.iter().find(|e| e.name == name).map(|e| e.kind)
}

/// How many parameters `kind` has (named ones; hidden state parameters are not counted).
pub fn param_count(kind: EffectKind) -> usize {
    info(kind).params.len()
}

/// The name of parameter `index`, or `None` past `param_count`.
pub fn param_name(kind: EffectKind, index: usize) -> Option<&'static str> {
    info(kind).params.get(index).map(|p| p.name)
}

/// The first parameter of `kind` with that name (some effects repeat a name, e.g. EQ's two `Mid`).
pub fn param_from_name(kind: EffectKind, name: &str) -> Option<usize> {
    info(kind).params.iter().position(|p| p.name == name)
}

/// The value range of parameter `index` in the 0..1 model (`EffectParamInfo` stores only a name
/// and a default). The real-world range is [`param_min`]..[`param_max`].
pub fn param_range(kind: EffectKind, index: usize) -> Option<(f32, f32)> {
    (index < param_count(kind)).then_some((0.0, 1.0))
}

/// The default value of parameter `index` (0..1), or `None` past `param_count`.
pub fn param_default(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).map(|p| p.default)
}

/// The real-world value at `v = 0` (`formatEffectParam`'s text parsed), or `None` for
/// enum/composite formats and past `param_count`.
pub fn param_min(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).and_then(|p| p.min)
}

/// The real-world value at `v = 1`, or `None` like [`param_min`].
pub fn param_max(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).and_then(|p| p.max)
}

/// The displayed step in real units: 10^-decimals for decimal formats, 1.0 for integer formats,
/// 0.0 for enum/composite formats (no numeric step).
pub fn param_step(kind: EffectKind, index: usize) -> Option<f32> {
    info(kind).params.get(index).map(|p| p.step)
}

/// The unit of parameter `index` ("dB", "Hz", "%", ...), "" for unitless/enum formats.
pub fn param_unit(kind: EffectKind, index: usize) -> Option<&'static str> {
    info(kind).params.get(index).map(|p| p.unit)
}

/// Hidden (state) parameters that have a control on the effect's panel
/// (C++ `hiddenEffectParamName` / `kHiddenWithControl`).
pub fn hidden_param_name(kind: EffectKind, index: usize) -> Option<&'static str> {
    HIDDEN_WITH_CONTROL
        .iter()
        .find(|&&(k, i, _)| k == kind && i == index)
        .map(|&(_, _, name)| name)
}

/// The index of the hidden parameter with a panel control called `name` (`hiddenEffectParamIndex`).
pub fn hidden_param_index(kind: EffectKind, name: &str) -> Option<usize> {
    HIDDEN_WITH_CONTROL
        .iter()
        .find(|&&(k, _, n)| k == kind && n == name)
        .map(|&(_, i, _)| i)
}

/// Every hidden (state) parameter index of `kind`, sorted: the ones saved (while non-zero) after the
/// named parameters but with no panel control (`hiddenEffectParamName` covers the with-control ones),
/// plus the with-control ones. See `PORTING.md` for where the list comes from.
pub fn hidden_param_indices(kind: EffectKind) -> &'static [usize] {
    HIDDEN_INDICES
        .iter()
        .find(|&&(k, _)| k == kind)
        .map(|&(_, idx)| idx)
        .unwrap_or(&[])
}

/// Whether parameter `index` of `kind` is a hidden state parameter.
pub fn is_hidden_param(kind: EffectKind, index: usize) -> bool {
    hidden_param_indices(kind).contains(&index)
}

/// The length of the factory `state` bytes a fresh slot of `kind` carries (Gross Beat's bank,
/// the Visualizer's scene); 0 for every other kind. The bytes are not ported (see `PORTING.md`).
pub fn default_state_len(kind: EffectKind) -> usize {
    DEFAULT_STATE_LEN
        .iter()
        .find(|&&(k, _)| k == kind)
        .map(|&(_, n)| n)
        .unwrap_or(0)
}

/// A fresh slot of `kind` (C++ `makeEffectSlot`): the named defaults, plus the hidden parameters a
/// new instance starts with (revision/law switches set to 1.0), plus a Patcher its one pass-through
/// wire. State bytes are left empty; see [`default_state_len`].
pub fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    let mut slot = EffectSlot { kind, ..Default::default() };
    for (i, p) in info(kind).params.iter().enumerate().take(MAX_EFFECT_PARAMS) {
        slot.params[i] = p.default;
    }
    for &(k, i, v) in SLOT_OVERRIDES {
        if k == kind {
            slot.params[i] = v;
        }
    }
    if kind == EffectKind::Patcher {
        slot.patcher.wires.push(Default::default());
    }
    slot
}

/// How many of a slot's parameters a project saves (C++ `savedEffectParamCount`): the named ones,
/// plus any hidden ones after them that hold a value. A plugin slot saves none here.
pub fn saved_effect_param_count(slot: &EffectSlot) -> usize {
    if slot.kind == EffectKind::Plugin {
        return 0;
    }
    let count = param_count(slot.kind).min(MAX_EFFECT_PARAMS);
    for i in (count..MAX_EFFECT_PARAMS).rev() {
        if slot.params[i] != 0.0 {
            return i + 1;
        }
    }
    count
}

/// A slot loaded from a project that stored `saved_count` parameters (C++
/// `upgradeLoadedEffectParams`): parameters added later that switch an engine to a newer
/// construction get the value that keeps the old sound (0.0 for the law/revision switches, the
/// named default for Love Philter's state-derived parameters -- the oracle's empty state).
pub fn upgrade_loaded_effect_params(slot: &mut EffectSlot, saved_count: usize) {
    for &(k, i, max_saved, v) in UPGRADE_RULES {
        if k == slot.kind && saved_count <= max_saved {
            slot.params[i] = v;
        }
    }
}

/// Whether `kind` listens to a MIDI input port (C++ `effectHasMidiPort`): Gross Beat and Pitcher.
pub fn effect_has_midi_port(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::GrossBeat | EffectKind::PitchCorrect)
}

/// The MIDI input port a slot listens to, -1 for none (C++ `effectMidiInPort`).
pub fn effect_midi_in_port(slot: &EffectSlot) -> i32 {
    if slot.kind == EffectKind::GrossBeat {
        slot.plugin.midi_in_port.clamp(-1, 255)
    } else if slot.kind == EffectKind::PitchCorrect
        && slot.params[pcorr::PORT_ROUTING_PARAM] > 0.5
    {
        pcorr::midi_port(slot.params[pcorr::MIDI_PORT_PARAM])
    } else {
        -1
    }
}

/// Set the MIDI input port a slot listens to, -1…255 (C++ `setEffectMidiInPort`). For Pitcher this
/// also turns routing on, as an older project's Pitcher moves to FL's routing.
pub fn set_effect_midi_in_port(slot: &mut EffectSlot, port: i32) {
    let port = port.clamp(-1, 255);
    if slot.kind == EffectKind::GrossBeat {
        slot.plugin.midi_in_port = port;
    } else if slot.kind == EffectKind::PitchCorrect {
        slot.params[pcorr::MIDI_PORT_PARAM] = pcorr::midi_port_value(port);
        slot.params[pcorr::PORT_ROUTING_PARAM] = 1.0;
    }
}

/// Vocoder parameter text (`Effects.cpp` `formatEffectParam` `case EffectKind::vocoder`).
fn vocoder_param_text(param: usize, v: f32) -> String {
    use lynx_dsp_e::fruity_vocoder::{edge_hz, mix_level};
    match param {
        0 => format!("{}", vocoder::bands(v)),
        1 => format!("{}", vocoder::order(v)),
        2 => {
            const NAMES: [&str; 3] = ["modulator", "carrier", "mix"];
            NAMES[((v * 2.0).round() as i32).clamp(0, 2) as usize].to_string()
        }
        3 | 7 | 12 | 16 => (if v > 0.5 { "on" } else { "off" }).to_string(),
        4 | 5 => format!("{:.0} Hz", edge_hz(vocoder::raw(v, param as i32 - 4)) as f64),
        8 => format!("{:+.0} ct", (v * 2400.0 - 1200.0) as f64),
        9 => format!("{:.0}%", (5.0 + 195.0 * v) as f64),
        10 | 11 => format!("{} ms", vocoder::raw(v, param as i32 - 4)),
        13 | 14 | 15 => format!("{:.2}", mix_level(vocoder::raw(v, param as i32 - 4)) as f64),
        _ => format!("{:.0}%", (v * 100.0) as f64),
    }
}

/// Split a formatted text into (prefix, value, decimals, suffix, has_plus).
fn split_number(text: &str) -> Option<(&str, f64, usize, &str, bool)> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit())?;
    let start = if start > 0 && (bytes[start - 1] == b'+' || bytes[start - 1] == b'-') {
        start - 1
    } else {
        start
    };
    let mut end = start;
    if bytes[end] == b'+' || bytes[end] == b'-' {
        end += 1;
    }
    let mut seen_dot = false;
    let mut decimals = 0usize;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            if seen_dot {
                decimals += 1;
            }
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
        } else {
            break;
        }
        end += 1;
    }
    if end == start || (end == start + 1 && (bytes[start] == b'+' || bytes[start] == b'-')) {
        return None;
    }
    let value: f64 = text[start..end].parse().ok()?;
    Some((
        &text[..start],
        value,
        decimals,
        &text[end..],
        matches!(bytes.get(start), Some(b'+')),
    ))
}

/// C `printf("%.3g", x)`: 3 significant digits, trailing zeros (and a bare dot) removed. The
/// values formatted here (a period in beats, `v * 64`) lie in 0..=64, so the fixed notation
/// `%.3g` selects always applies.
fn format_g3(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let exp = x.abs().log10().floor() as i32;
    let prec = (2 - exp).max(0) as usize;
    let text = format!("{x:.prec$}");
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The context-free branches of the C++ `formatEffectParam` base overload, translated from
/// `Effects.cpp` where this crate already has the underlying parameter laws (or a dependency
/// exports the effect's own text helper). `None` = not ported here; the caller falls back to the
/// oracle's sampled texts.
fn base_param_text(kind: EffectKind, param: usize, v: f32, bpm: f64) -> Option<String> {
    use param_map as pm;
    let on_off = |b: bool| if b { "on" } else { "off" }.to_string();
    let text = match kind {
        EffectKind::Eq => {
            if param == 2 {
                format!("{:.0} Hz", pm::eq_mid_hz(v))
            } else {
                format!("{:+.1} dB", pm::eq_gain_db(v))
            }
        }
        EffectKind::Compressor => match param {
            0 => {
                let t = pm::comp_threshold_db(v);
                format!("{:.1} dB", if t.abs() < 0.05 { 0.0 } else { t })
            }
            1 => format!("{:.1}:1", pm::comp_ratio(v)),
            2 => format!("{:.1} ms", pm::comp_attack_ms(v)),
            3 => format!("{:.0} ms", pm::comp_release_ms(v)),
            5 => on_off(v >= 0.5),
            6 => format!("{:.0}%", v * 100.0),
            7 => format!("{:+.1} dB", -18.0 + 36.0 * v),
            8 => if v >= 0.5 { "vintage program" } else { "classic" }.to_string(),
            9 => if v >= 0.5 { "manual" } else { "ARC" }.to_string(),
            10 => if v >= 0.5 { "opto" } else { "electro" }.to_string(),
            11 => if v >= 0.5 { "smooth" } else { "warm" }.to_string(),
            12 => on_off(v >= 0.5),
            13 => if v >= 0.5 { "RComp" } else { "LYNX" }.to_string(),
            14 => format!("{:.2}:1", pm::rc_ratio(v)),
            15 => format!("{:+.1} dB", pm::rc_gain_db(v)),
            16 => {
                let a = pm::rc_attack_ms(v);
                if a < 10.0 {
                    format!("{a:.2} ms")
                } else {
                    format!("{a:.1} ms")
                }
            }
            17 => {
                let r = pm::rc_release_ms(v);
                if r < 100.0 {
                    format!("{r:.1} ms")
                } else {
                    format!("{r:.0} ms")
                }
            }
            18 => if v >= 0.5 { "measured" } else { "round 150" }.to_string(),
            19 => if v >= 0.5 { "FET" } else { "clean" }.to_string(),
            _ => format!("+{:.1} dB", pm::comp_makeup_db(v)),
        },
        EffectKind::Delay => {
            if param == 0 {
                let index = pm::delay_index(v);
                format!(
                    "{} ({:.0} ms)",
                    pm::DELAY_NAMES[index],
                    pm::DELAY_DIVISIONS[index] * 60000.0 / bpm.max(20.0)
                )
            } else if param == 3 {
                on_off(v > 0.5)
            } else {
                format!("{:.0}%", v * 100.0)
            }
        }
        EffectKind::Reverb => match param {
            5 => {
                if v <= 0.001 {
                    "off".to_string()
                } else {
                    format!("{:.0} Hz", pm::reverb_low_cut_hz(v))
                }
            }
            6 => {
                if v >= 0.999 {
                    "off".to_string()
                } else {
                    format!("{:.1} kHz", pm::reverb_high_cut_hz(v) / 1000.0)
                }
            }
            7 => format!("{:.0} ms", v * 1000.0),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::Limiter => match param {
            0 => format!("{:.1} dB", pm::limiter_ceiling_db(v)),
            1 => format!("+{:.1} dB", pm::limiter_gain_db(v)),
            _ => format!("{:.0} ms", pm::limiter_release_ms(v)),
        },
        EffectKind::Filter => match param {
            0 => pm::FILTER_NAMES[pm::filter_type(v)].to_string(),
            1 => format!("{:.0} Hz", pm::filter_hz(v)),
            2 => format!("Q {:.2}", pm::filter_q(v)),
            4 => if pm::filter_steep(v) { "24 dB/oct" } else { "12 dB/oct" }.to_string(),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::Distortion => match param {
            0 => format!("+{:.1} dB", pm::distortion_drive_db(v)),
            1 => format!("{:.0} Hz", pm::distortion_tone_hz(v)),
            2 => format!("{:.0}%", v * 100.0),
            _ => format!("{:+.1} dB", (v - 0.5) * 24.0),
        },
        EffectKind::Chorus => match param {
            0 => format!("{:.2} Hz", pm::chorus_rate_hz(v)),
            1 => format!("{:.1} ms", pm::chorus_depth_ms(v)),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::ParametricEq => {
            if param == peq::OUTPUT_PARAM {
                format!("{:+.1} dB", peq::gain_db(v))
            } else if param > peq::OUTPUT_PARAM {
                format!("{} dB/oct", 12 * peq::slope_stages(v))
            } else {
                match param % 4 {
                    0 => peq::type_name(peq::band_type(v)).to_string(),
                    1 => {
                        let f = peq::hz(v);
                        if f >= 1000.0 {
                            format!("{:.2} kHz", f / 1000.0)
                        } else {
                            format!("{:.0} Hz", f)
                        }
                    }
                    2 => format!("{:+.1} dB", peq::gain_db(v)),
                    _ => format!("Q {:.2}", peq::q(v)),
                }
            }
        }
        EffectKind::Utility => match param {
            0 => {
                if v <= 0.0 {
                    "mute".to_string()
                } else {
                    format!("{:+.1} dB", pm::utility_gain_db(v))
                }
            }
            1 => {
                let pan = v * 2.0 - 1.0;
                if pan.abs() < 0.005 {
                    "center".to_string()
                } else {
                    format!("{:.0}% {}", pan.abs() * 100.0, if pan < 0.0 { "L" } else { "R" })
                }
            }
            _ => format!("{:.2}", pm::utility_matrix(v)),
        },
        EffectKind::VolumeGate => {
            if param < gate::STEPS || param == gate::MIX_PARAM {
                format!("{:.0}%", v * 100.0)
            } else {
                let ms = if param == gate::ATTACK_PARAM {
                    gate::attack_ms(v)
                } else {
                    gate::release_ms(v)
                };
                format!("{ms:.1} ms")
            }
        }
        EffectKind::PitchShift => match param {
            0 => format!("{:+.0} st", pitch::semitones(v)),
            1 => format!("{:+.0} ct", pitch::cents(v)),
            3 => format!("{:.0} ms", pitch::window_ms(v)),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::FreqShift => {
            if param == 0 {
                format!("{:+.1} Hz", fshift::hz(v))
            } else {
                format!("{:.0}%", v * 100.0)
            }
        }
        EffectKind::PeakController => {
            let curve = |scale: f64| {
                let raw = (v as f64 * 2.0 - 1.0) * 256.0;
                let sign = if raw < 0.0 { -1.0 } else { 1.0 };
                sign * (6.0f64.powf(raw.abs() / 256.0) - 1.0) * scale
            };
            match param {
                1 => format!("{:+.0}%", curve(40.0)),
                3 => format!(
                    "{:.2} / beat",
                    (10001.0f64.powf((5.0 + 123.0 * v as f64) / 128.0) - 1.0) * 0.0192
                ),
                2 | 6 => format!("{:+.0}", (v * 2.0 - 1.0) * 128.0),
                5 => format!("{:+.0}%", curve(20.0)),
                7 => {
                    let beats = (3.0f64 / 96.0).max(
                        (1001.0f64.powf((200.0 + v as f64 * 65336.0) / 65536.0) - 1.0) * 0.128,
                    );
                    if beats >= 4.0 {
                        format!("{:.1} bars", beats / 4.0)
                    } else {
                        format!("{:.2} beats", beats)
                    }
                }
                8 => {
                    const SHAPES: [&str; 5] = ["Sine", "Triangle", "Square", "Saw", "Random"];
                    SHAPES[((v * 4.0).round() as i32).clamp(0, 4) as usize].to_string()
                }
                9 => format!("{:.0}°", v * 360.0),
                p if p >= 10 => on_off(v >= 0.5),
                _ => format!("{:.0}%", v * 100.0),
            }
        }
        EffectKind::Lofi => match param {
            0 => format!("{:.0} Hz", 44100.0 / lofi::hold_samples(v) as f64),
            1 => format!("{:.1} bits", lofi::levels(v).log2()),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::PitchCorrect => match param {
            0 => {
                let u = 1.0 - v as f64;
                if u < 0.01 {
                    "instant".to_string()
                } else {
                    format!("{:.1} ms", (3.0 * u * u * u + 0.001) / 8.82 * 1000.0)
                }
            }
            1 => format!("{:+.0} ct", (2.0 * v - 1.0) * 100.0),
            3 => format!("{:.1} Hz", pcorr::note_a(v) * 8.0),
            4 => format!("{:.0} Hz min.", pcorr::MIN_HZ[pcorr::range(v)]),
            30 => format!("x{:.2}", 2.0f64.powf(2.0 * v as f64 - 1.0)),
            31 => match (v + v) as i32 {
                0 => "left",
                1 => "independent",
                _ => "right",
            }
            .to_string(),
            32 => format!("{:.0}%", v * 100.0),
            36 => if v > 0.5 { "mix" } else { "replace" }.to_string(),
            38..=41 => format!("{:+.0}%", (2.0 * v - 1.0) * 100.0),
            p => {
                if p >= 29 {
                    on_off(v > 0.5)
                } else if v > 0.5 {
                    if p >= 17 { "bypassed" } else { "yes" }.to_string()
                } else if p >= 17 {
                    "-".to_string()
                } else {
                    "no".to_string()
                }
            }
        },
        EffectKind::Squeeze => format!("{}", (v * SQUEEZE_MAX[param.min(11)]).round() as i32),
        EffectKind::VintagePhaser => match param {
            0 | 1 | 4 => format!("{:.0} Hz", 1.25 * 2.0f64.powf(14.0 * v as f64)),
            3 | 5 | 7 | 12 | 13 | 17 | 23 | 24 | 33 | 35 => on_off(v >= 0.5),
            8 => if v >= 0.5 { "sine" } else { "triangle" }.to_string(),
            25 => format!("{:.1} dB", 30.0 * v),
            26 => format!("{:.0} Hz", 50.0 + 600.0 * v),
            27 | 28 => format!("{:.0} Hz", 195.0 * v * v * v + 5.0),
            34 => format!("{:+.1} dB", 30.0 * v - 15.0),
            _ => format!("{:.0}%", v * 100.0),
        },
        EffectKind::RackMixer => {
            if param == rack::MIXER_VOLUME {
                let g = rack::volume_gain(v);
                if g <= 0.0 {
                    "-inf dB".to_string()
                } else {
                    format!("{:.1} dB", 20.0f32 * g.log10())
                }
            } else if param == rack::MIXER_PAN {
                let pan = ((v * 2.0 - 1.0) * 50.0).round() as i32;
                if pan == 0 {
                    "C".to_string()
                } else {
                    format!("{}{}", pan.abs(), if pan < 0 { "L" } else { "R" })
                }
            } else {
                format!("{:.0}%", v * 100.0)
            }
        }
        EffectKind::AutoPan => {
            if (autopan::SOURCE..autopan::COUNT).contains(&param) {
                autopan::param_text(param, v)
            } else if param == 0 {
                format!("{} beats", format_g3((v * 64.0f32) as f64))
            } else if param == 1 || param == 3 {
                format!("{:+.0}%", (2.0 * v - 1.0) * 100.0)
            } else if param >= autopan::COUNT {
                // round 136: the Rhythm voicing (after round 135's panner)
                match param - autopan::COUNT + 7 {
                    7 => if v > 0.5 { "Rhythm" } else { "Classic" }.to_string(),
                    8 => format!("{:.2} Hz", rhythmpan::rate_hz(v)),
                    9 => if v > 0.5 { "beats" } else { "Hz" }.to_string(),
                    10 => format!("{} beats", format_g3(rhythmpan::beats(v))),
                    11 => format!("{:.1} deg", 210.0f32 * v),
                    12 => format!("{:+.1} deg", -105.0f32 + 210.0f32 * v),
                    14 => {
                        if v < 0.25 {
                            "left / right"
                        } else if v < 0.625 {
                            "ramp"
                        } else if v < 0.875 {
                            "ramp right"
                        } else {
                            "8 steps"
                        }
                        .to_string()
                    }
                    17 => {
                        if v < 0.25 {
                            "digital"
                        } else if v < 0.75 {
                            "analog"
                        } else {
                            "analog (hot)"
                        }
                        .to_string()
                    }
                    18 => format!("{:+.1} dB", -24.0f32 + 48.0f32 * v),
                    19 => format!("{:+.2} oct", -3.0f32 + 6.0f32 * v),
                    20 | 21 => format!("{:+.0} deg", -180.0f32 + 360.0f32 * v),
                    22 => format!("{:.1} dB", -60.0f32 + 60.0f32 * v),
                    23 => format!("{:.1} dB", 1.0f32 + 39.0f32 * v),
                    24 | 25 => format!("{:+.3}", -0.25f32 + 0.5f32 * v),
                    26 => if v >= 0.5 { "fold" } else { "clip" }.to_string(),
                    27 => {
                        if v < 0.25 {
                            "off (clock)"
                        } else if v < 0.75 {
                            "ping-pong"
                        } else {
                            "random step"
                        }
                        .to_string()
                    }
                    28 => {
                        if v >= 0.999 {
                            "off (manual only)".to_string()
                        } else {
                            format!("{:.1} dB", -60.0f32 + 60.0f32 * v)
                        }
                    }
                    29 => format!("{}", 1 + (11.0f32 * v).round() as i32),
                    30 => {
                        if v < 0.25 {
                            "off"
                        } else if v < 0.75 {
                            "high pass"
                        } else {
                            "low pass"
                        }
                        .to_string()
                    }
                    31 => format!("{:.0} Hz", 20.0 * 1000.0f64.powf(v as f64)),
                    32 => "Trigger".to_string(),
                    33 => on_off(v >= 0.5),
                    _ => format!("{:.0}%", v * 100.0),
                }
            } else {
                format!("{:.0}%", v * 100.0)
            }
        }
        EffectKind::RhythmGain => {
            if param == 0 {
                format!("{} beats", format_g3((v * 64.0f32) as f64))
            } else if param == 1 {
                format!("{}", (v * rhythm::MAX_POINTS as f32).round() as i32)
            } else {
                format!("{:.0}%", v * 100.0)
            }
        }
        EffectKind::GrossBeat => {
            let raw = grossbeat::raw_from_param(param as i32, v);
            if param < 2 {
                format!("slot {}", raw + 1)
            } else if param == 2 || param == 3 || param == 6 {
                format!("{:.0}%", raw as f64 / 2.56)
            } else if param == 4 || param == 5 {
                let ms = (501.0f64.powf(raw as f64 / 10000.0) - 1.0) * if param == 5 { 2.0 } else { 1.0 };
                format!("{ms:.1} ms")
            } else {
                on_off(raw != 0)
            }
        }
        EffectKind::Crossover => {
            if param == 0 || param == 3 {
                on_off(v > 0.5)
            } else if param == 1 || param == 4 {
                format!("{:.0} Hz", xover::hz(v))
            } else {
                format!("{} dB/oct", xover::DB_PER_OCTAVE[xover::combo(v)])
            }
        }
        EffectKind::ControlSurface => format!("{:.0}%", v * 100.0),
        EffectKind::FormulaController => format!("{v:.3}"),
        EffectKind::HtmlNotebook => String::new(),
        _ => return None,
    };
    Some(text)
}

/// The text for a parameter value, converted to its real unit (C++ `formatEffectParam`).
///
/// `value` is clamped to 0..1 here, and that is intended: the model stores every parameter as 0..1
/// (`EffectParamInfo`), so the registry boundary enforces the range for both the per-kind helpers
/// and the oracle-table fallback. NaN reads as 0, and a non-positive or non-finite `bpm` reads as
/// 120. The per-kind helpers are raw ports of the C++ laws and do not clamp themselves; they rely
/// on this caller (see the out-of-range tests in `tests/format_parity.rs`).
///
/// shortcut: the oracle texts are sampled at v = 0, .25, .5, .75, 1 (bpm 120), so values between
/// samples are interpolated (numeric formats) or take the nearest sample (enum/composite), and
/// `bpm` only reaches the tempo-synced helpers; upgrade by translating the per-kind helpers in
/// Effects.cpp.
pub fn format_effect_param(kind: EffectKind, index: usize, value: f32, bpm: f64) -> String {
    format_effect_param_with_context(kind, index, value, bpm, &[])
}

/// Format a parameter value with the slot's parameter context (C++ `formatEffectParam`
/// 5-arg overload). Covers context-dependent branches supported by existing pure-logic
/// helpers; other context-only branches fall back to the no-context formatter.
pub fn format_effect_param_with_context(
    kind: EffectKind,
    index: usize,
    value: f32,
    bpm: f64,
    context: &[f32],
) -> String {
    // C++ returns {} for these kinds (no parameter text of their own).
    if matches!(
        kind,
        EffectKind::Plugin | EffectKind::Parallel | EffectKind::Patcher | EffectKind::Vocodex | EffectKind::Maximus
    ) {
        return String::new();
    }
    let Some(param) = info(kind).params.get(index) else {
        return String::new();
    };
    // NaN has no place on the 0..1 scale: clamp() would pass it through to the helpers, which
    // then format "NaN dB". Read it as the low end. Infinities clamp normally.
    let v = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
    // Only the tempo-synced helpers read the tempo; a non-positive or non-finite tempo has no
    // meaning, so fall back to the oracle's 120 bpm instead of formatting 0 ms or NaN.
    let bpm = if bpm.is_finite() && bpm > 0.0 { bpm } else { 120.0 };
    let i = index as i32;

    // Context-dependent branches (C++ formatEffectParam(kind,param,v,bpm,context)).
    if !context.is_empty() {
        match kind {
            EffectKind::PocketCompressor if index == 4 => {
                let auto_gain = context.get(6).copied().unwrap_or(0.0) >= 0.5;
                return lynx_fx::pocket_fx_c::compressor_level_text(v, auto_gain);
            }
            EffectKind::PocketAutoduck if index == 5 => {
                let time = context.get(3).copied().unwrap_or(0.0);
                return lynx_fx::pocket_fx_a::autoduck_hold_text(v, time);
            }
            EffectKind::FruityPhaser if index == 0 => {
                let large = context.get(3).copied().unwrap_or(0.0) > 0.5;
                return lynx_fx::phaserfx::sweep_text(v, large);
            }
            EffectKind::GeminiDoubler
                if (index == 6 || index == 9)
                    && !context.get(54).map_or(true, |x| *x >= 0.5) =>
            {
                let db = lynx_dsp_e::voice_tools::gemini::shelf_db(v, false);
                return format!("{db:+.1} dB");
            }
            EffectKind::ParametricEq if peq::fl_law(context) && index < (peq::SLOPE_PARAM + peq::BANDS) => {
                let mut p: Vec<f32> = context.to_vec();
                if index < p.len() {
                    p[index] = v;
                }
                if index > peq::OUTPUT_PARAM {
                    return peq::order_text(&p, index - peq::SLOPE_PARAM);
                }
                if index < peq::OUTPUT_PARAM && index % 4 == 3 {
                    return peq::width_text(&p, index / 4);
                }
            }
            _ => {}
        }
    }

    let text = match kind {
        EffectKind::Vocoder => Some(vocoder_param_text(index, v)),
        EffectKind::GeminiDoubler | EffectKind::QuellDenoiser => {
            Some(lynx_dsp_e::voice_tools::param_text(kind, index, v))
        }
        EffectKind::VoiceShift => Some(lynx_dsp_e::voice_shift::param_text(index, v)),
        EffectKind::Emphasizer => Some(lynx_fx::emphasizer_fx::param_text(i, v)),
        EffectKind::Equo => Some(lynx_fx::equo_fx::param_text(i, v)),
        EffectKind::Convolver => Some(lynx_fx::convolver_fx::param_text(i, v)),
        EffectKind::MultibandDelay => Some(lynx_fx::multiband_delay_fx::param_text(i, v)),
        EffectKind::FruityChorus => Some(lynx_fx::chorus_fx::fruitychorusfx::param_text(index, v)),
        EffectKind::HyperChorus => Some(lynx_fx::chorus_fx::hyperchorusfx::param_text(index, v)),
        EffectKind::VintageChorus => {
            Some(lynx_fx::chorus_fx::vintagechorusfx::param_text(index, v))
        }
        EffectKind::FlPhaseInverter => {
            Some(lynx_fx::fl_legacy_fx::phase_inverter_param_text(index, v))
        }
        EffectKind::FlCenter => Some(lynx_fx::fl_legacy_fx::center_param_text(index, v)),
        EffectKind::FlBassBoost => Some(lynx_fx::fl_legacy_fx::bass_boost_param_text(index, v)),
        EffectKind::Fl7BandEq => Some(lynx_fx::fl_legacy_fx::eq7_param_text(index, v)),
        EffectKind::FlDelay1 => Some(lynx_fx::fl_legacy_fx::delay1_param_text(index, v)),
        EffectKind::FruityPanOMatic => Some(flbasic::pan_o_matic_param_text(i, v)),
        EffectKind::FruityBalance => Some(flbasic::balance_param_text(i, v)),
        EffectKind::FruityBloodOverdrive => Some(flbasic::blood_overdrive_param_text(i, v)),
        EffectKind::FruitySend => Some(flbasic::send_param_text(i, v)),
        EffectKind::Edison => Some(edison::param_text(i, v)),
        EffectKind::Effector => Some(effector::format_param(i, v, bpm)),
        EffectKind::Reeverb2 => Some(reeverb::v2::param_text(i, v)),
        EffectKind::Reeverb1 => Some(reeverb::v1::param_text(i, v)),
        EffectKind::LuxeVerb => Some(luxeverb::param_text(i, v)),
        EffectKind::FruityFastDist => Some(fastdist::param_text(i, v)),
        EffectKind::FruityFlangus => Some(flangus::param_text(i, v)),
        EffectKind::FruityFlanger => Some(flanger::param_text(i, v)),
        EffectKind::FruityFreeFilter => Some(free_filter::param_text(i, v)),
        EffectKind::FruityLimiter => Some(limiter::param_text(i, v)),
        EffectKind::FruityCompressor => Some(compressor::param_text(i, v)),
        EffectKind::FruityWaveShaper => Some(wave_shaper::param_text(i, v)),
        EffectKind::FruitySoftClipper => Some(soft_clipper::param_text(i, v)),
        EffectKind::FruityMultiband => Some(multiband::param_text(i, v)),
        EffectKind::Hardcore => Some(hardcore::param_text(i, v)),
        EffectKind::FruityDelayBank => Some(delay_bank::param_text(i, v)),
        EffectKind::FlEmphasis => Some(emphasis::param_text(i, v)),
        EffectKind::Transmitter => Some(transmitter::param_text(i, v)),
        EffectKind::FruityDelay2 => Some(delay2::param_text(i, v)),
        EffectKind::FrequencySplitter => Some(frequency_splitter::param_text(i, v)),
        EffectKind::FlTransporter => Some(transporter::param_text(i, v)),
        EffectKind::FruityFastLP => Some(fast_lp::param_text(i, v)),
        EffectKind::FlPitchShifter => Some(lynx_dsp_e::pitch_shifter_fl::param_text(i, v)),
        EffectKind::HardwareInsert => Some(hwinsert::param_text(i, v)),
        EffectKind::Scratcher => Some(scratcher::param_text(i, v)),
        EffectKind::LynxTune => Some(lynxtune::param_text(i, v)),
        EffectKind::FruityMute2 => Some(flextra::mute2::param_text(i, v)),
        EffectKind::BigClock => Some(flextra::bigclock::param_text(i, v)),
        EffectKind::Tuner => Some(flextra::tuner::param_text(i, v)),
        EffectKind::LovePhilter => Some(lynx_dsp::love_philter::param_text(i, v)),
        EffectKind::FruityDelay3 => Some(delay3::param_text(i, v)),
        EffectKind::StereoShaper => Some(stereo_shaper::param_text(i, v)),
        EffectKind::StereoEnhancer => Some(stereo_enhancer::param_text(i, v)),
        EffectKind::TransientProcessor => Some(transient_processor::param_text(i, v)),
        EffectKind::Spreader => Some(spreader::param_text(i, v)),
        EffectKind::FacetEq => Some(facet::param_text(i, v)),
        EffectKind::ApexLimiter => Some(apex::param_text(i, v)),
        EffectKind::Newtone | EffectKind::Newtime => Some(newtone::param_text(i, v)),
        EffectKind::FruityFilter => Some(fruity_filter::param_text(i, v)),
        EffectKind::PocketDistortion => Some(lynx_fx::pocket_fx::distortion_param_text(i, v)),
        EffectKind::PocketLimiterClassic => {
            Some(lynx_fx::pocket_fx::limiter_classic_param_text(i, v))
        }
        EffectKind::PocketLimiter => Some(lynx_fx::pocket_fx::limiter_param_text(i, v)),
        EffectKind::PocketLeveller => Some(lynx_fx::pocket_fx::leveller_param_text(i, v)),
        EffectKind::PocketGate => Some(lynx_fx::pocket_fx::gate_param_text(i, v)),
        EffectKind::PocketTranceDelay => {
            Some(lynx_fx::pocket_fx::trance_delay_param_text(i, v))
        }
        EffectKind::PocketTapeDelay => Some(lynx_fx::pocket_fx::tape_delay_param_text(i, v)),
        EffectKind::PocketAutoduck => {
            Some(lynx_fx::pocket_fx_a::autoduck_param_text(i, v, bpm))
        }
        EffectKind::PocketChorus => Some(lynx_fx::pocket_fx_a::chorus_param_text(i, v)),
        EffectKind::PocketSpacer => Some(lynx_fx::pocket_fx_a::spacer_param_text(i, v)),
        EffectKind::PocketStereoizer => Some(lynx_fx::pocket_fx_a::stereoizer_param_text(i, v)),
        EffectKind::PocketWowFlutter => Some(lynx_fx::pocket_fx_b::wow_flutter_param_text(i, v)),
        EffectKind::PocketPhaser => Some(lynx_fx::pocket_fx_b::phaser_param_text(i, v)),
        EffectKind::PocketFlanger => Some(lynx_fx::pocket_fx_b::flanger_param_text(i, v)),
        EffectKind::PocketTremolo => Some(lynx_fx::pocket_fx_b::tremolo_param_text(i, v)),
        EffectKind::PocketWaveshaper => Some(lynx_fx::pocket_fx_c::waveshaper_param_text(i, v)),
        EffectKind::PocketCompressor => {
            Some(lynx_fx::pocket_fx_c::compressor_param_text(i, v, true))
        }
        EffectKind::PocketSpreader => Some(lynx_fx::pocket_fx_c::spreader_param_text(i, v)),
        EffectKind::PocketComb => Some(lynx_fx::pocket_fx_d::comb_param_text(i, v)),
        EffectKind::PocketMultiband => Some(lynx_fx::pocket_fx_d::multiband_param_text(i, v)),
        EffectKind::PocketTapeStop => Some(lynx_fx::pocket_fx_d::tape_stop_param_text(i, v)),
        EffectKind::PocketEq => Some(lynx_fx::pocket_fx_e::eq_param_text(i, v)),
        EffectKind::PocketGraphicEq => Some(lynx_fx::pocket_fx_e::graphic_eq_param_text(i, v)),
        EffectKind::PocketFilter => Some(lynx_fx::pocket_fx_e::filter_param_text(i, v)),
        EffectKind::PocketMultiFx => Some(lynx_fx::pocket_multi_fx::param_text(i, v)),
        EffectKind::PocketReverbClassic => {
            Some(lynx_fx::pocket_reverb::classic_param_text(i, v))
        }
        EffectKind::PocketReverb2 => Some(lynx_fx::pocket_reverb::reverb2_param_text(i, v)),
        EffectKind::PocketReverb => Some(lynx_fx::pocket_reverb::reverb_param_text(i, v)),
        EffectKind::FruityPhaser => Some(lynx_fx::phaserfx::param_text(i, v)),
        EffectKind::RidgeStrip => {
            Some(lynx_fx::mixsuite::param_text(lynx_fx::mixsuite::StripKind::Ridge, index, v))
        }
        EffectKind::GlowLeveler => {
            Some(lynx_fx::mixsuite::param_text(lynx_fx::mixsuite::StripKind::Glow, index, v))
        }
        EffectKind::HushDeEsser => {
            Some(lynx_fx::mixsuite::param_text(lynx_fx::mixsuite::StripKind::Hush, index, v))
        }
        _ => None,
    };
    if let Some(text) = text {
        return text;
    }
    if let Some(text) = base_param_text(kind, index, v, bpm) {
        return text;
    }
    // Exact at the oracle's sample points (and clamped outside 0..1).
    for (i, sample) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
        if v == *sample {
            return param.fmt[i].to_string();
        }
    }
    let parts: Option<Vec<_>> = param.fmt.iter().map(|t| split_number(t)).collect();
    let numeric = parts
        .as_ref()
        .is_some_and(|ps| ps.iter().all(|p| (p.0, p.3) == (ps[0].0, ps[0].3)));
    if let (Some(ps), true) = (&parts, numeric) {
        let seg = ((v * 4.0) as usize).min(3);
        let t = ((v - seg as f32 * 0.25) / 0.25) as f64;
        let lo = ps[seg].1;
        let val = lo + (ps[seg + 1].1 - lo) * t;
        let prec = ps[seg].2.max(ps[seg + 1].2);
        let number = if ps.iter().any(|p| p.4) {
            format!("{val:+.*}", prec)
        } else {
            format!("{val:.prec$}", prec = prec)
        };
        return format!("{}{}{}", ps[0].0, number, ps[0].3);
    }
    // Enum/composite format: nearest sample.
    let i = ((v * 4.0) + 0.5) as usize;
    param.fmt[i.min(4)].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::LAST_EFFECT_KIND;

    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(FNV_PRIME);
        }
        h
    }

    /// FNV-1a 64 of the kind name, then per parameter its name, a 0 byte, its default / min / max /
    /// step bits (None = 0xFFFFFFFF), its unit and a 0 byte, and each oracle format text plus a 0 byte.
    fn checksum(info: &EffectInfo) -> u64 {
        let mut h = fnv1a(FNV_OFFSET, info.name.as_bytes());
        for p in info.params {
            h = fnv1a(h, p.name.as_bytes());
            h = fnv1a(h, &[0]);
            h = fnv1a(h, &p.default.to_bits().to_le_bytes());
            let none = u32::MAX.to_le_bytes();
            h = fnv1a(h, &p.min.map_or(none, |v| v.to_bits().to_le_bytes()));
            h = fnv1a(h, &p.max.map_or(none, |v| v.to_bits().to_le_bytes()));
            h = fnv1a(h, &p.step.to_bits().to_le_bytes());
            h = fnv1a(h, p.unit.as_bytes());
            h = fnv1a(h, &[0]);
            for t in p.fmt {
                h = fnv1a(h, t.as_bytes());
                h = fnv1a(h, &[0]);
            }
        }
        h
    }

    /// One entry per kind, computed from the C++ dumper's output.
    #[rustfmt::skip]
    const CHECKSUMS: [(EffectKind, u64); EFFECT_COUNT] = [
        (EffectKind::Eq, 0x1df2ebdf6ae7f016),
        (EffectKind::Compressor, 0xdf793fea91a08196),
        (EffectKind::Delay, 0xb54bda6920eb6fc8),
        (EffectKind::Reverb, 0xbc9bbba2f7f8adcb),
        (EffectKind::Plugin, 0x3409ff086bb765da),
        (EffectKind::Limiter, 0xd56e5fffe524524c),
        (EffectKind::Filter, 0xd7c34b3993a050b7),
        (EffectKind::Distortion, 0x880cf3b366652d63),
        (EffectKind::Chorus, 0x50ad4669151ea2aa),
        (EffectKind::ParametricEq, 0x9729fc57cf062b46),
        (EffectKind::Utility, 0x0b7dac04c1aaea70),
        (EffectKind::VolumeGate, 0x62755b78118fa6a5),
        (EffectKind::PeakController, 0x4b74620eb00bf202),
        (EffectKind::PitchShift, 0x5022ad99b096ff84),
        (EffectKind::FreqShift, 0xfb3c2f9b4dc36e27),
        (EffectKind::Parallel, 0x2dda6deb77a4b224),
        (EffectKind::Lofi, 0x545cbb4a625cc78b),
        (EffectKind::Effector, 0xf89e07c356cd8271),
        (EffectKind::Crossover, 0xdc0b5bdcecfd8a57),
        (EffectKind::RhythmGain, 0x16d792ec4626f3ab),
        (EffectKind::AutoPan, 0x56cb03d657f5df41),
        (EffectKind::Vocoder, 0xd95d23a509bd21e1),
        (EffectKind::PitchCorrect, 0x8bbea35fd4b92a80),
        (EffectKind::Squeeze, 0x91eb4826e5fa7b07),
        (EffectKind::VintagePhaser, 0xbad9627c82a7bf24),
        (EffectKind::Vocodex, 0x6304880324dc9cc5),
        (EffectKind::Maximus, 0x00deb5d8fed4cf9f),
        (EffectKind::FruityLimiter, 0x793695281725e658),
        (EffectKind::FruityCompressor, 0x29c431501ca703ad),
        (EffectKind::FruityWaveShaper, 0x20503f2255bcf230),
        (EffectKind::FruitySoftClipper, 0x6b467a3dfb2542ab),
        (EffectKind::Reeverb2, 0xf75b0abdd2a5b5ad),
        (EffectKind::Reeverb1, 0xf961eb4acdca0a25),
        (EffectKind::FruityDelay2, 0x13d7ce9e307004a0),
        (EffectKind::FruityDelay3, 0x7678946c71c0a460),
        (EffectKind::StereoShaper, 0x5843ac6a9beec8fd),
        (EffectKind::StereoEnhancer, 0x6373de3495bbd989),
        (EffectKind::TransientProcessor, 0x2df38d1d88bd3a9a),
        (EffectKind::Spreader, 0x02b32cac28099abe),
        (EffectKind::FruityChorus, 0x78734a3d058cb9b6),
        (EffectKind::HyperChorus, 0x176eeb0acf6e4e9e),
        (EffectKind::VintageChorus, 0x5c7eda7436b55f4b),
        (EffectKind::FruityPanOMatic, 0x1c207de2c489d69e),
        (EffectKind::FruityBalance, 0x180ffa79e98f9811),
        (EffectKind::FruityBloodOverdrive, 0x138b4a94dcab67ef),
        (EffectKind::GrossBeat, 0x9725a4733fc1f042),
        (EffectKind::FruityDelayBank, 0x7ea923c0487e1a61),
        (EffectKind::FruityMultiband, 0x1dd9b2bf75d88411),
        (EffectKind::FruityFastDist, 0x613f60974d110808),
        (EffectKind::FruityFlangus, 0x56a6c7c285306ff8),
        (EffectKind::FruityFlanger, 0x1456e5305bfd7112),
        (EffectKind::LuxeVerb, 0x76b4adb9d61c09b5),
        (EffectKind::Convolver, 0xbc46b2a120302de6),
        (EffectKind::Equo, 0x2b29c5357082724b),
        (EffectKind::FlPitchShifter, 0xd4e3adb4ba2e961b),
        (EffectKind::FrequencySplitter, 0x66d4e381140bbbf1),
        (EffectKind::FruityFastLP, 0x3f69c58724fc7ea4),
        (EffectKind::FruityFreeFilter, 0x989a56be5b79960c),
        (EffectKind::FruityFilter, 0x79bfc9862eedc8f0),
        (EffectKind::Hardcore, 0x6ba9d1080313fe8c),
        (EffectKind::Distructor, 0x9946967c155f303d),
        (EffectKind::MultibandDelay, 0x55245e2a1b7c797d),
        (EffectKind::LovePhilter, 0x47619647f15f046b),
        (EffectKind::Newtone, 0x0a0793c677f4b25b),
        (EffectKind::Newtime, 0x5a98c7f58c05e620),
        (EffectKind::FacetEq, 0x0819047c7e2ecb9d),
        (EffectKind::ApexLimiter, 0x3067aba7b24d7926),
        (EffectKind::RidgeStrip, 0xbccb15c525167662),
        (EffectKind::GlowLeveler, 0xf23d281a7c56cc25),
        (EffectKind::HushDeEsser, 0x3c82e53b64ba4f77),
        (EffectKind::Aether, 0xc99f17419b1eeab9),
        (EffectKind::Ember, 0x69baf2b4dca1bf53),
        (EffectKind::LynxTune, 0x4668c7db869093d3),
        (EffectKind::FruityPhaser, 0x5422e4f52b197324),
        (EffectKind::EpochVerb, 0x757d7da1763680a7),
        (EffectKind::Atrium, 0xf1afa214b5a00f68),
        (EffectKind::FoilPlate, 0x529d905c79411aff),
        (EffectKind::Nebula, 0xf9337f84abeaf64b),
        (EffectKind::Halo, 0xea7508ead1ce2042),
        (EffectKind::Horizon, 0xa12e7511b74ef8d2),
        (EffectKind::Echoform, 0xd17336ed69788dbe),
        (EffectKind::SpiralEcho, 0xc8c5f5599d307883),
        (EffectKind::Orbit, 0x429f206097fa478d),
        (EffectKind::LatticeMod, 0x8eb90c9b07438ead),
        (EffectKind::FruitySend, 0x3a1424fcec8641a2),
        (EffectKind::CrestCompressor, 0x8d4a09be0f71a635),
        (EffectKind::PrismMultiband, 0xabae0c99372c8687),
        (EffectKind::SentryGate, 0x8ccf0b644d08b4bc),
        (EffectKind::QuellDenoiser, 0x46d567cb99e76a6d),
        (EffectKind::GeminiDoubler, 0x9b87ac8e22bded55),
        (EffectKind::FormulaController, 0xee4069dbdbf6d6c5),
        (EffectKind::Patcher, 0x76043061f810ae02),
        (EffectKind::VoiceShift, 0x3b51ac0b91f179d2),
        (EffectKind::Emphasizer, 0xb5ee6362c765ad5c),
        (EffectKind::FlFrequencyShifter, 0xd35dd4cd6a8aaaa6),
        (EffectKind::FlLowLifter, 0x717766a256a284dd),
        (EffectKind::FlPhaseInverter, 0xf17b20773e0e5a54),
        (EffectKind::FlCenter, 0xc82544bfd2f4b120),
        (EffectKind::FlBassBoost, 0x1f5d3d99d1c4f3ed),
        (EffectKind::Fl7BandEq, 0x68a5a923218e88f9),
        (EffectKind::FlDelay1, 0x7d7c04f2784fa649),
        (EffectKind::WaveCandy, 0x8a1ab9ee3622a944),
        (EffectKind::Visualizer, 0xbe5fd760389e7b26),
        (EffectKind::XyController, 0xae4706f0dc940f70),
        (EffectKind::XyzController, 0x84f4d5442d88f78d),
        (EffectKind::ControlSurface, 0xfe911c55907a0d35),
        (EffectKind::HardwareInsert, 0x8099cb9db97dfb3d),
        (EffectKind::FruityMute2, 0x5768c4e3201c7d01),
        (EffectKind::BigClock, 0x6f0cd0b6cf889f32),
        (EffectKind::Tuner, 0x06c01f920eef764a),
        (EffectKind::HtmlNotebook, 0xb8b2c7a8279938e2),
        (EffectKind::Scratcher, 0x7038434858c4109f),
        (EffectKind::Transmitter, 0x9964171ac049bb20),
        (EffectKind::FlEmphasis, 0x1c4ae5b4d5c21000),
        (EffectKind::FlTransporter, 0xb506f44d975141b4),
        (EffectKind::KilnChannel, 0xf72108aec1bb5f88),
        (EffectKind::FretChannel, 0x45c41fd358223686),
        (EffectKind::ShellChannel, 0xf6ab20c9e247eb8a),
        (EffectKind::PocketDistortion, 0xfc21968baee37387),
        (EffectKind::PocketLimiterClassic, 0xc611b85f7d5a00af),
        (EffectKind::PocketLimiter, 0xe768b09dc26731b3),
        (EffectKind::PocketLeveller, 0x6e19948daac848ea),
        (EffectKind::PocketGate, 0x4898557df7ff9749),
        (EffectKind::PocketTranceDelay, 0x4a7393dba14c2e10),
        (EffectKind::PocketTapeDelay, 0x784fcb1a7b2ec0e5),
        (EffectKind::PocketMultiFx, 0x8b6623e8326fac03),
        (EffectKind::StrikeShaper, 0xf8dd8ed9390ed8b7),
        (EffectKind::PocketAutoduck, 0xdd8ed28cf79377f5),
        (EffectKind::PocketChorus, 0x4b108c359f2dae62),
        (EffectKind::PocketSpacer, 0xb4b4eac1a7ded817),
        (EffectKind::PocketStereoizer, 0xfcf1eb3888978d7e),
        (EffectKind::PocketWowFlutter, 0x3cc061983fbaff8d),
        (EffectKind::PocketPhaser, 0x6e2cddc74c87347f),
        (EffectKind::PocketFlanger, 0xf3de9615dacae6d5),
        (EffectKind::PocketTremolo, 0x7e65fe7c7aca3a8c),
        (EffectKind::PocketWaveshaper, 0xe1204c0565d54ec5),
        (EffectKind::PocketCompressor, 0x93fb2200b55212b0),
        (EffectKind::PocketSpreader, 0x741290a9fc733ee9),
        (EffectKind::PocketComb, 0x61c69073043959a4),
        (EffectKind::PocketMultiband, 0xf417d304653ea463),
        (EffectKind::PocketTapeStop, 0x3b589c99f334fbe3),
        (EffectKind::PocketEq, 0xe7d2715a0ecc9bf6),
        (EffectKind::PocketGraphicEq, 0x63d5e926a27fc351),
        (EffectKind::PocketFilter, 0x139dcce1f980949d),
        (EffectKind::PocketReverbClassic, 0x57d19292a3556889),
        (EffectKind::PocketReverb2, 0xaf94ac87bcc6d538),
        (EffectKind::PocketReverb, 0xb9b57dbf12c286cd),
        (EffectKind::RackMixer, 0x1ceed9a2f791452e),
        (EffectKind::Edison, 0x67454816b7b323a8),
        (EffectKind::AnvilBus, 0x4cd1e5ec5835f357),
        (EffectKind::Corrode, 0x97a8d132422ec747),
        (EffectKind::Soundboard, 0xbff4b1e36e889b16),
        (EffectKind::Platter, 0xcb2c7227ebf85421),
        (EffectKind::Timeprism, 0xf2b98b1c3171d8b6),
        (EffectKind::Harmonia, 0x23431189a52cdeb8),
        (EffectKind::Diptych, 0xd03046a9b160b61a),
    ];

    #[test]
    fn every_kind_has_an_entry() {
        assert_eq!(EFFECTS.len(), EFFECT_COUNT);
        assert_eq!(all_kinds().count(), EFFECT_COUNT);
        assert_eq!(all_kinds().next(), Some(EffectKind::Eq));
        assert_eq!(all_kinds().last(), Some(LAST_EFFECT_KIND));
        for (a, b) in EFFECTS.iter().zip(CHECKSUMS.iter()) {
            assert_eq!(a.kind, b.0, "table order: {}", a.name);
        }
        let mut seen = Vec::new();
        for e in &EFFECTS {
            assert!(!seen.contains(&e.kind), "duplicate kind: {}", e.name);
            seen.push(e.kind);
            assert!(!e.name.is_empty());
        }
    }

    #[test]
    fn param_table_checksums() {
        for (info, (kind, expected)) in EFFECTS.iter().zip(CHECKSUMS.iter()) {
            assert_eq!(info.kind, *kind);
            assert_eq!(checksum(info), *expected, "{}", info.name);
        }
    }

    #[test]
    fn kind_name_round_trip() {
        for kind in all_kinds() {
            let name = effect_name(kind);
            assert_eq!(effect_from_name(name), Some(kind), "{name}");
        }
        assert_eq!(effect_from_name("no such effect"), None);
    }

    #[test]
    fn param_name_round_trip() {
        for kind in all_kinds() {
            let count = param_count(kind);
            assert_eq!(param_name(kind, count), None);
            assert_eq!(param_default(kind, count), None);
            assert_eq!(param_range(kind, count), None);
            assert_eq!(param_min(kind, count), None);
            assert_eq!(param_max(kind, count), None);
            assert_eq!(param_step(kind, count), None);
            assert_eq!(param_unit(kind, count), None);
            assert_eq!(param_from_name(kind, "no such param"), None);
            for i in 0..count {
                let name = param_name(kind, i).unwrap();
                let j = param_from_name(kind, name).unwrap();
                assert_eq!(param_name(kind, j), Some(name));
                // The first occurrence wins for a repeated name.
                assert_eq!(j, (0..count).find(|&k| param_name(kind, k) == Some(name)).unwrap());
                assert_eq!(param_range(kind, i), Some((0.0, 1.0)));
                let d = param_default(kind, i).unwrap();
                assert!((0.0..=1.0).contains(&d), "{:?} [{i}] {} = {d}", kind, name);
                // min/max/step/unit agree with the oracle texts.
                let p = &info(kind).params[i];
                if let (Some(mn), Some(mx)) = (p.min, p.max) {
                    // Note: some parameters decrease from v=0 to v=1 (Compressor `RC ratio`: 50:1..0.5:1)
                    // or have equal endpoint samples (LynxTune `Key map 1`: 24..24).
                    assert!(
                        mn.is_finite() && mx.is_finite(),
                        "{:?} [{i}] {name}: non-finite range {mn}..{mx}",
                        kind
                    );
                    assert!(p.step > 0.0, "{:?} [{i}] {name}: numeric but step 0", kind);
                } else {
                    assert_eq!(p.min, p.max, "{:?} [{i}] {name}", kind);
                    assert_eq!(p.step, 0.0, "{:?} [{i}] {name}", kind);
                    assert_eq!(p.unit, "", "{:?} [{i}] {name}", kind);
                }
            }
        }
    }

    #[test]
    fn hidden_params() {
        assert_eq!(hidden_param_name(EffectKind::RidgeStrip, 92), Some("32C voicing"));
        assert_eq!(hidden_param_name(EffectKind::RidgeStrip, 91), None);
        assert_eq!(hidden_param_name(EffectKind::Eq, 92), None);
        assert_eq!(hidden_param_index(EffectKind::RidgeStrip, "32C voicing"), Some(92));
        assert_eq!(hidden_param_index(EffectKind::RidgeStrip, "EQ on"), None);
        assert!(hidden_param_indices(EffectKind::RidgeStrip).contains(&92));
        assert!(hidden_param_indices(EffectKind::Eq).is_empty());
        // Compressor's translator laws (Effects.h): Renaissance/Vox/API, RVox, RChannel gate + bands.
        let c = hidden_param_indices(EffectKind::Compressor);
        for i in 20..=37 {
            assert!(c.contains(&i), "compressor hidden {i}");
        }
        for i in [38usize, 39, 40, 41, 42, 43, 48, 49, 50, 65] {
            assert!(c.contains(&i), "compressor hidden {i}");
        }
        assert!(!c.contains(&44) && !c.contains(&19));
        // Crest's hidden bus/FET laws and revision (DynamicsSuite.h, oracle SLOT).
        let crest = hidden_param_indices(EffectKind::CrestCompressor);
        assert!(crest.contains(&52) && crest.contains(&53) && crest.contains(&54));
        assert!(is_hidden_param(EffectKind::SpiralEcho, 9));
        assert!(!is_hidden_param(EffectKind::SpiralEcho, 8));
    }

    #[test]
    fn param_metadata() {
        // EQ Low: -18..+18 dB in 0.1 steps; Mid freq.: 200..5000 Hz in 1 Hz steps.
        assert_eq!(param_min(EffectKind::Eq, 0), Some(-18.0));
        assert_eq!(param_max(EffectKind::Eq, 0), Some(18.0));
        assert_eq!(param_step(EffectKind::Eq, 0), Some(0.1f32));
        assert_eq!(param_unit(EffectKind::Eq, 0), Some("dB"));
        assert_eq!(param_min(EffectKind::Eq, 2), Some(200.0));
        assert_eq!(param_max(EffectKind::Eq, 2), Some(5000.0));
        assert_eq!(param_unit(EffectKind::Eq, 2), Some("Hz"));
        // Compressor Ratio: 1.0:1 .. 20.0:1; Auto gain is an on/off enum.
        assert_eq!(param_min(EffectKind::Compressor, 1), Some(1.0));
        assert_eq!(param_max(EffectKind::Compressor, 1), Some(20.0));
        assert_eq!(param_unit(EffectKind::Compressor, 1), Some(":1"));
        assert_eq!(param_min(EffectKind::Compressor, 5), None);
        assert_eq!(param_unit(EffectKind::Compressor, 5), Some(""));
    }

    #[test]
    fn format_effect_param_samples() {
        let f = |k, i, v| format_effect_param(k, i, v, 120.0);
        assert_eq!(f(EffectKind::Eq, 0, 0.0), "-18.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 0.5), "+0.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 1.0), "+18.0 dB");
        assert_eq!(f(EffectKind::Eq, 2, 0.5), "1000 Hz");
        assert_eq!(f(EffectKind::Compressor, 1, 0.0), "1.0:1");
        assert_eq!(f(EffectKind::Compressor, 1, 1.0), "20.0:1");
        assert_eq!(f(EffectKind::Compressor, 5, 0.0), "off");
        assert_eq!(f(EffectKind::Compressor, 5, 1.0), "on");
        assert_eq!(f(EffectKind::Compressor, 6, 0.75), "75%");
        // Interpolated numeric between samples, clamped outside 0..1.
        assert_eq!(f(EffectKind::Eq, 0, 0.125), "-13.5 dB");
        assert_eq!(f(EffectKind::Eq, 0, -1.0), "-18.0 dB");
        assert_eq!(f(EffectKind::Eq, 0, 2.0), "+18.0 dB");
        // No text for these kinds or past the last parameter.
        assert_eq!(f(EffectKind::Plugin, 0, 0.5), "");
        assert_eq!(f(EffectKind::Eq, 99, 0.5), "");
        // Every stored sample round-trips through the formatter.
        for kind in all_kinds() {
            for i in 0..param_count(kind) {
                for (s, v) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
                    assert_eq!(
                        f(kind, i, *v),
                        info(kind).params[i].fmt[s],
                        "{:?} [{i}] at {v}",
                        kind
                    );
                }
            }
        }
    }

    #[test]
    fn make_effect_slot_and_saved_count() {
        let eq = make_effect_slot(EffectKind::Eq);
        assert_eq!(eq.kind, EffectKind::Eq);
        assert!(eq.params[..5].iter().all(|&v| v == 0.5));
        assert_eq!(saved_effect_param_count(&eq), 5);
        let mut late = eq.clone();
        late.params[MAX_EFFECT_PARAMS - 1] = 0.5;
        assert_eq!(saved_effect_param_count(&late), MAX_EFFECT_PARAMS);
        // Spiral Echo's hidden revision/rate-law start at 1.0 and are saved.
        let spiral = make_effect_slot(EffectKind::SpiralEcho);
        assert_eq!(spiral.params[9], 1.0);
        assert_eq!(spiral.params[10], 1.0);
        assert_eq!(saved_effect_param_count(&spiral), 11);
        // A new Patcher passes its input through one wire.
        assert_eq!(make_effect_slot(EffectKind::Patcher).patcher.wires.len(), 1);
        assert!(make_effect_slot(EffectKind::Eq).patcher.wires.is_empty());
        // Factory state lengths (bytes themselves not ported).
        assert_eq!(default_state_len(EffectKind::GrossBeat), 27058);
        assert_eq!(default_state_len(EffectKind::Visualizer), 701);
        assert_eq!(default_state_len(EffectKind::Eq), 0);
        assert_eq!(saved_effect_param_count(&make_effect_slot(EffectKind::Plugin)), 0);
    }

    #[test]
    fn upgrade_loaded_params_rules() {
        let mut pc = EffectSlot { kind: EffectKind::PitchCorrect, ..Default::default() };
        pc.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut pc, 0);
        assert_eq!(pc.params[43], 0.0); // Port routing off: Channel Rack notes, as before round 190ee
        let mut pc2 = pc.clone();
        pc2.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut pc2, 44);
        assert_eq!(pc2.params[43], 0.5);
        // Compressor saved before its vintage curve / hidden laws.
        let mut comp = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        comp.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut comp, 18);
        assert_eq!(comp.params[18], 0.0);
        assert_eq!(comp.params[20], 0.0);
        assert_eq!(comp.params[37], 0.0);
        assert_eq!(comp.params[19], 0.5);
        // Prism before revision 1: dynamic engine, detector law, rev152, revision + lookahead switch.
        let mut prism = EffectSlot { kind: EffectKind::PrismMultiband, ..Default::default() };
        prism.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut prism, 0);
        for i in [87usize, 154, 155, 157, 158] {
            assert_eq!(prism.params[i], 0.0, "prism [{i}]");
        }
        // A slot saved at full count keeps its values.
        prism.params = [0.5; MAX_EFFECT_PARAMS];
        upgrade_loaded_effect_params(&mut prism, 999);
        assert_eq!(prism.params[87], 0.5);
        // An untouched kind is unchanged at any count.
        let mut eq = make_effect_slot(EffectKind::Eq);
        let before = eq.params;
        upgrade_loaded_effect_params(&mut eq, 0);
        assert_eq!(eq.params, before);
    }

    #[test]
    fn midi_port_routing() {
        assert!(effect_has_midi_port(EffectKind::GrossBeat));
        assert!(effect_has_midi_port(EffectKind::PitchCorrect));
        assert!(!effect_has_midi_port(EffectKind::Eq));
        // Gross Beat: the wrapper's port, clamped.
        let mut gb = make_effect_slot(EffectKind::GrossBeat);
        assert_eq!(effect_midi_in_port(&gb), -1);
        set_effect_midi_in_port(&mut gb, 5);
        assert_eq!(effect_midi_in_port(&gb), 5);
        set_effect_midi_in_port(&mut gb, 999);
        assert_eq!(effect_midi_in_port(&gb), 255);
        set_effect_midi_in_port(&mut gb, -1);
        assert_eq!(effect_midi_in_port(&gb), -1);
        // Pitcher: params 42/43, setting a port turns routing on.
        let mut pc = make_effect_slot(EffectKind::PitchCorrect);
        set_effect_midi_in_port(&mut pc, 7);
        assert_eq!(pc.params[42], 8.5f32 / 256.0);
        assert_eq!(pc.params[43], 1.0);
        assert_eq!(effect_midi_in_port(&pc), 7);
        set_effect_midi_in_port(&mut pc, -1);
        assert_eq!(pc.params[42], 0.0);
        assert_eq!(effect_midi_in_port(&pc), -1);
        // Routing off (an older project): no port even with a port value stored.
        pc.params[42] = 0.5;
        pc.params[43] = 0.0;
        assert_eq!(effect_midi_in_port(&pc), -1);
        // Other kinds: -1, and setting is a no-op.
        let mut eq = make_effect_slot(EffectKind::Eq);
        set_effect_midi_in_port(&mut eq, 3);
        assert_eq!(effect_midi_in_port(&eq), -1);
        assert!(eq.params[..5].iter().all(|&v| v == 0.5));
    }
}

