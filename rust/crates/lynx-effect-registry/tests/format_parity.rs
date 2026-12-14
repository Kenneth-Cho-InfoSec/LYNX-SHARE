//! Parity of the branches `format_effect_param` takes from the C++ `formatEffectParam`
//! helpers (vocoder, Gemini Doubler and the Pocket effects), off the oracle's
//! 0/.25/.5/.75/1 sample grid where the helpers compute exact values.
use lynx_core::song::mixer::{EffectKind, LAST_EFFECT_KIND};
use lynx_effect_registry::{
    all_kinds, effect_from_name, effect_name, format_effect_param, param_count, param_from_name,
    param_name, EFFECT_COUNT,
};

const VALUES: [f32; 2] = [0.3, 0.7];

// (kind, parameter, expected C++ text at VALUES), bpm 120.
const CASES: &[(EffectKind, usize, [&str; 2])] = &[
    (EffectKind::Vocoder, 0, ["16", "64"]),
    (EffectKind::Vocoder, 1, ["2", "2"]),
    (EffectKind::Vocoder, 2, ["carrier", "carrier"]),
    (EffectKind::Vocoder, 3, ["off", "on"]),
    (EffectKind::Vocoder, 4, ["489 Hz", "3895 Hz"]),
    (EffectKind::Vocoder, 5, ["489 Hz", "3895 Hz"]),
    (EffectKind::Vocoder, 6, ["30%", "70%"]),
    (EffectKind::Vocoder, 7, ["off", "on"]),
    (EffectKind::Vocoder, 8, ["-480 ct", "+480 ct"]),
    (EffectKind::Vocoder, 9, ["64%", "142%"]),
    (EffectKind::Vocoder, 10, ["307 ms", "703 ms"]),
    (EffectKind::Vocoder, 11, ["307 ms", "703 ms"]),
    (EffectKind::Vocoder, 12, ["off", "on"]),
    (EffectKind::Vocoder, 13, ["0.15", "0.72"]),
    (EffectKind::Vocoder, 14, ["0.15", "0.72"]),
    (EffectKind::Vocoder, 15, ["0.15", "0.72"]),
    (EffectKind::Vocoder, 16, ["off", "on"]),
    (EffectKind::GeminiDoubler, 0, ["-16.8 dB", "-7.2 dB"]),
    (EffectKind::GeminiDoubler, 1, ["off", "on"]),
    (EffectKind::GeminiDoubler, 2, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::GeminiDoubler, 3, ["-18.0°", "+18.0°"]),
    (EffectKind::GeminiDoubler, 4, ["off", "on"]),
    (EffectKind::GeminiDoubler, 5, ["off", "on"]),
    (EffectKind::GeminiDoubler, 6, ["-58.0 dB", "-18.0 dB"]),
    (EffectKind::GeminiDoubler, 7, ["139 Hz", "2.47 kHz"]),
    (EffectKind::GeminiDoubler, 8, ["off", "on"]),
    (EffectKind::GeminiDoubler, 9, ["-58.0 dB", "-18.0 dB"]),
    (EffectKind::GeminiDoubler, 10, ["139 Hz", "2.47 kHz"]),
    (EffectKind::GeminiDoubler, 11, ["139 Hz", "2.47 kHz"]),
    (EffectKind::GeminiDoubler, 12, ["80 Hz", "20 Hz"]),
    (EffectKind::GeminiDoubler, 13, ["off", "on"]),
    (EffectKind::GeminiDoubler, 14, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::GeminiDoubler, 15, ["-18.0°", "+18.0°"]),
    (EffectKind::GeminiDoubler, 16, ["30.0 ms", "70.0 ms"]),
    (EffectKind::GeminiDoubler, 17, ["30%", "70%"]),
    (EffectKind::GeminiDoubler, 18, ["-40 c", "+40 c"]),
    (EffectKind::GeminiDoubler, 19, ["-80 c", "+80 c"]),
    (EffectKind::GeminiDoubler, 20, ["1.2", "33.2"]),
    (EffectKind::GeminiDoubler, 21, ["off", "on"]),
    (EffectKind::GeminiDoubler, 22, ["own side", "L − R"]),
    (EffectKind::GeminiDoubler, 23, ["off", "on"]),
    (EffectKind::GeminiDoubler, 24, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::GeminiDoubler, 25, ["-18.0°", "+18.0°"]),
    (EffectKind::GeminiDoubler, 26, ["30.0 ms", "70.0 ms"]),
    (EffectKind::GeminiDoubler, 27, ["30%", "70%"]),
    (EffectKind::GeminiDoubler, 28, ["-40 c", "+40 c"]),
    (EffectKind::GeminiDoubler, 29, ["-80 c", "+80 c"]),
    (EffectKind::GeminiDoubler, 30, ["1.2", "33.2"]),
    (EffectKind::GeminiDoubler, 31, ["off", "on"]),
    (EffectKind::GeminiDoubler, 32, ["own side", "L − R"]),
    (EffectKind::GeminiDoubler, 33, ["off", "on"]),
    (EffectKind::GeminiDoubler, 34, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::GeminiDoubler, 35, ["-18.0°", "+18.0°"]),
    (EffectKind::GeminiDoubler, 36, ["30.0 ms", "70.0 ms"]),
    (EffectKind::GeminiDoubler, 37, ["30%", "70%"]),
    (EffectKind::GeminiDoubler, 38, ["-40 c", "+40 c"]),
    (EffectKind::GeminiDoubler, 39, ["-80 c", "+80 c"]),
    (EffectKind::GeminiDoubler, 40, ["1.2", "33.2"]),
    (EffectKind::GeminiDoubler, 41, ["off", "on"]),
    (EffectKind::GeminiDoubler, 42, ["own side", "L − R"]),
    (EffectKind::GeminiDoubler, 43, ["off", "on"]),
    (EffectKind::GeminiDoubler, 44, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::GeminiDoubler, 45, ["-18.0°", "+18.0°"]),
    (EffectKind::GeminiDoubler, 46, ["30.0 ms", "70.0 ms"]),
    (EffectKind::GeminiDoubler, 47, ["30%", "70%"]),
    (EffectKind::GeminiDoubler, 48, ["-40 c", "+40 c"]),
    (EffectKind::GeminiDoubler, 49, ["-80 c", "+80 c"]),
    (EffectKind::GeminiDoubler, 50, ["1.2", "33.2"]),
    (EffectKind::GeminiDoubler, 51, ["off", "on"]),
    (EffectKind::GeminiDoubler, 52, ["own side", "L − R"]),
    (EffectKind::GeminiDoubler, 53, ["reset", "reset"]),
    (EffectKind::GeminiDoubler, 54, ["round 124", "measured"]),
    (EffectKind::GeminiDoubler, 55, ["Classic", "Measured"]),
    (EffectKind::PocketDistortion, 0, ["30%", "70%"]),
    (EffectKind::PocketDistortion, 1, ["30%", "70%"]),
    (EffectKind::PocketDistortion, 2, ["-16.8 dB", "-7.2 dB"]),
    (EffectKind::PocketDistortion, 3, ["-39", "39"]),
    (EffectKind::PocketDistortion, 4, ["Soft", "Exponential"]),
    (EffectKind::PocketDistortion, 5, ["-39", "40"]),
    (EffectKind::PocketLimiterClassic, 0, ["-16.8 dB", "-7.2 dB"]),
    (EffectKind::PocketLimiterClassic, 1, ["338 ms", "735 ms"]),
    (EffectKind::PocketLimiterClassic, 2, ["-13.2 dB", "1.2 dB"]),
    (EffectKind::PocketLimiter, 0, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketLimiter, 1, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketLimiter, 2, ["0.12 s", "0.56 s"]),
    (EffectKind::PocketLimiter, 3, ["-16.8 dB", "-7.2 dB"]),
    (EffectKind::PocketLeveller, 0, ["-25.0 dB", "-1.8 dB"]),
    (EffectKind::PocketLeveller, 1, ["40.0% L", "40.0% R"]),
    (EffectKind::PocketGate, 0, ["-40 dB", "-14 dB"]),
    (EffectKind::PocketGate, 1, ["6 dB", "32 dB"]),
    (EffectKind::PocketGate, 2, ["300 ms", "700 ms"]),
    (EffectKind::PocketGate, 3, ["-0.4", "0.4"]),
    (EffectKind::PocketGate, 4, ["300 ms", "700 ms"]),
    (EffectKind::PocketGate, 5, ["-0.4", "0.4"]),
    (EffectKind::PocketGate, 6, ["-40%", "40%"]),
    (EffectKind::PocketGate, 7, ["300 ms", "700 ms"]),
    (EffectKind::PocketTranceDelay, 0, ["3/8", "1/2"]),
    (EffectKind::PocketTranceDelay, 1, ["30", "70"]),
    (EffectKind::PocketTranceDelay, 2, ["30", "70"]),
    (EffectKind::PocketTranceDelay, 3, ["30", "70"]),
    (EffectKind::PocketTranceDelay, 4, ["Ping-Pong", "Ping-Pong"]),
    (EffectKind::PocketTranceDelay, 5, ["30", "70"]),
    (EffectKind::PocketTranceDelay, 6, ["Off", "On"]),
    (EffectKind::PocketTapeDelay, 0, ["90 ms", "489 ms"]),
    (EffectKind::PocketTapeDelay, 1, ["30%", "70%"]),
    (EffectKind::PocketTapeDelay, 2, ["-39%", "40%"]),
    (EffectKind::PocketTapeDelay, 3, ["30%", "70%"]),
    (EffectKind::PocketAutoduck, 0, ["30 %", "70 %"]),
    (EffectKind::PocketAutoduck, 1, ["76 ms", "175 ms"]),
    (EffectKind::PocketAutoduck, 2, ["70 %", "30 %"]),
    (EffectKind::PocketAutoduck, 3, ["30 %", "70 %"]),
    (EffectKind::PocketAutoduck, 4, ["-20 %", "20 %"]),
    (EffectKind::PocketAutoduck, 5, ["30 %", "70 %"]),
    (EffectKind::PocketAutoduck, 6, ["Accel 2", "Decel 2"]),
    (EffectKind::PocketChorus, 0, ["0.56 Hz", "2.16 Hz"]),
    (EffectKind::PocketChorus, 1, ["30 %", "70 %"]),
    (EffectKind::PocketChorus, 2, ["30 %", "70 %"]),
    (EffectKind::PocketChorus, 3, ["30 %", "70 %"]),
    (EffectKind::PocketSpacer, 0, ["19 ms", "19 ms"]),
    (EffectKind::PocketSpacer, 1, ["40 %", "40 %"]),
    (EffectKind::PocketSpacer, 2, ["-40 %", "+40 %"]),
    (EffectKind::PocketSpacer, 3, ["left", "right"]),
    (EffectKind::PocketSpacer, 4, ["1.0 ms", "1.0 ms"]),
    (EffectKind::PocketSpacer, 5, ["mid", "side"]),
    (EffectKind::PocketSpacer, 6, ["Output M/S", "Output M/S"]),
    (EffectKind::PocketStereoizer, 0, ["30", "70"]),
    (EffectKind::PocketStereoizer, 1, ["30", "70"]),
    (EffectKind::PocketStereoizer, 2, ["-39%", "40%"]),
    (EffectKind::PocketStereoizer, 3, ["-39%", "40%"]),
    (EffectKind::PocketStereoizer, 4, ["-39%", "40%"]),
    (EffectKind::PocketWowFlutter, 0, ["1.57 Hz", "3.53 Hz"]),
    (EffectKind::PocketWowFlutter, 1, ["3/8", "2 beats"]),
    (EffectKind::PocketWowFlutter, 2, ["30 %", "70 %"]),
    (EffectKind::PocketWowFlutter, 3, ["9.50 Hz", "15.50 Hz"]),
    (EffectKind::PocketWowFlutter, 4, ["3/8", "2 beats"]),
    (EffectKind::PocketWowFlutter, 5, ["30 %", "70 %"]),
    (EffectKind::PocketWowFlutter, 6, ["Off", "On"]),
    (EffectKind::PocketWowFlutter, 7, ["3.1 Hz", "7.0 Hz"]),
    (EffectKind::PocketWowFlutter, 8, ["3/8", "2 beats"]),
    (EffectKind::PocketWowFlutter, 9, ["30 %", "70 %"]),
    (EffectKind::PocketPhaser, 0, ["3/4", "1 bar"]),
    (EffectKind::PocketPhaser, 1, ["30 %", "70 %"]),
    (EffectKind::PocketPhaser, 2, ["30 %", "70 %"]),
    (EffectKind::PocketPhaser, 3, ["1486 Hz", "7866 Hz"]),
    (EffectKind::PocketPhaser, 4, ["30 %", "70 %"]),
    (EffectKind::PocketPhaser, 5, ["Off", "On"]),
    (EffectKind::PocketPhaser, 6, ["0.37 Hz", "3.50 Hz"]),
    (EffectKind::PocketPhaser, 7, ["Saw", "Saw"]),
    (EffectKind::PocketPhaser, 8, ["30 %", "70 %"]),
    (EffectKind::PocketFlanger, 0, ["3/4", "1 bar"]),
    (EffectKind::PocketFlanger, 1, ["Off", "On"]),
    (EffectKind::PocketFlanger, 2, ["0.37 Hz", "3.50 Hz"]),
    (EffectKind::PocketFlanger, 3, ["Saw", "Saw"]),
    (EffectKind::PocketFlanger, 4, ["30 %", "70 %"]),
    (EffectKind::PocketFlanger, 5, ["0.23 ms", "1.23 ms"]),
    (EffectKind::PocketFlanger, 6, ["30 %", "70 %"]),
    (EffectKind::PocketFlanger, 7, ["Off", "On"]),
    (EffectKind::PocketFlanger, 8, ["30 %", "70 %"]),
    (EffectKind::PocketFlanger, 9, ["30 %", "70 %"]),
    (EffectKind::PocketFlanger, 10, ["Off", "On"]),
    (EffectKind::PocketTremolo, 0, ["6.07 Hz", "14.03 Hz"]),
    (EffectKind::PocketTremolo, 1, ["3/8", "2 beats"]),
    (EffectKind::PocketTremolo, 2, ["30 %", "70 %"]),
    (EffectKind::PocketTremolo, 3, ["30 %", "70 %"]),
    (EffectKind::PocketTremolo, 4, ["108.00", "252.00"]),
    (EffectKind::PocketTremolo, 5, ["108.00", "252.00"]),
    (EffectKind::PocketTremolo, 6, ["Off", "On"]),
    (EffectKind::PocketTremolo, 7, ["30", "70"]),
    (EffectKind::PocketTremolo, 8, ["30", "70"]),
    (EffectKind::PocketTremolo, 9, ["-40", "40"]),
    (EffectKind::PocketTremolo, 10, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 0, ["Crossover", "Octaver"]),
    (EffectKind::PocketWaveshaper, 1, ["On", "On"]),
    (EffectKind::PocketWaveshaper, 2, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 3, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 4, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 5, ["-7.2 dB", "7.2 dB"]),
    (EffectKind::PocketWaveshaper, 6, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 7, ["30", "70"]),
    (EffectKind::PocketWaveshaper, 8, ["158.9 Hz", "2.52 kHz"]),
    (EffectKind::PocketWaveshaper, 9, ["158.9 Hz", "2.52 kHz"]),
    (EffectKind::PocketWaveshaper, 10, ["-7.2 dB", "7.2 dB"]),
    (EffectKind::PocketWaveshaper, 11, ["757.9 Hz", "1.32 kHz"]),
    (EffectKind::PocketWaveshaper, 12, ["-7.2 dB", "7.2 dB"]),
    (EffectKind::PocketWaveshaper, 13, ["-7.2 dB", "7.2 dB"]),
    (EffectKind::PocketWaveshaper, 14, ["Sine", "Saw"]),
    (EffectKind::PocketWaveshaper, 15, ["On", "On"]),
    (EffectKind::PocketWaveshaper, 16, ["3/8", "2 beats"]),
    (EffectKind::PocketWaveshaper, 17, ["0.29 Hz", "3.42 Hz"]),
    (EffectKind::PocketWaveshaper, 18, ["30.0 %", "70.0 %"]),
    (EffectKind::PocketWaveshaper, 19, ["30.0 %", "70.0 %"]),
    (EffectKind::PocketCompressor, 0, ["-28.0 dB", "-12.0 dB"]),
    (EffectKind::PocketCompressor, 1, ["2.7:1", "10.3:1"]),
    (EffectKind::PocketCompressor, 2, ["4.5 ms", "24.5 ms"]),
    (EffectKind::PocketCompressor, 3, ["54.1 ms", "250.1 ms"]),
    (EffectKind::PocketCompressor, 4, ["-8.0 dB", "8.0 dB"]),
    (EffectKind::PocketCompressor, 5, ["4.5 ms", "24.5 ms"]),
    (EffectKind::PocketCompressor, 6, ["Off", "On"]),
    (EffectKind::PocketCompressor, 7, ["-8.0 dB", "8.0 dB"]),
    (EffectKind::PocketCompressor, 8, ["Off", "Off"]),
    (EffectKind::PocketSpreader, 0, ["0.6", "1.4"]),
    (EffectKind::PocketSpreader, 1, ["79 Hz", "1.3 kHz"]),
    (EffectKind::PocketSpreader, 2, ["30", "70"]),
    (EffectKind::PocketSpreader, 3, ["-40 %", "40 %"]),
    (EffectKind::PocketComb, 0, ["Manual", "Lowest Note"]),
    (EffectKind::PocketComb, 1, ["21.2 Hz", "601.0 Hz"]),
    (EffectKind::PocketComb, 2, ["30 %", "70 %"]),
    (EffectKind::PocketComb, 3, ["30 %", "70 %"]),
    (EffectKind::PocketComb, 4, ["-1 Oct", "+1 Oct"]),
    (EffectKind::PocketComb, 5, ["30 %", "70 %"]),
    (EffectKind::PocketComb, 6, ["On", "On"]),
    (EffectKind::PocketComb, 7, ["Both +", "Right -"]),
    (EffectKind::PocketComb, 8, ["-2.0 %", "2.0 %"]),
    (EffectKind::PocketComb, 9, ["1", "4"]),
    (EffectKind::PocketComb, 10, ["D#", "G#"]),
    (EffectKind::PocketMultiband, 0, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 1, ["130.0 Hz", "1.6 kHz"]),
    (EffectKind::PocketMultiband, 2, ["130.0 Hz", "1.6 kHz"]),
    (EffectKind::PocketMultiband, 3, ["Low", "Mid"]),
    (EffectKind::PocketMultiband, 4, ["9%", "49%"]),
    (EffectKind::PocketMultiband, 5, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 6, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::PocketMultiband, 7, ["10.0", "22.0"]),
    (EffectKind::PocketMultiband, 8, ["4.5 ms", "24.5 ms"]),
    (EffectKind::PocketMultiband, 9, ["307.0 ms", "703.0 ms"]),
    (EffectKind::PocketMultiband, 10, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 11, ["On", "Bypass"]),
    (EffectKind::PocketMultiband, 12, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 13, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::PocketMultiband, 14, ["10.0", "22.0"]),
    (EffectKind::PocketMultiband, 15, ["4.5 ms", "24.5 ms"]),
    (EffectKind::PocketMultiband, 16, ["307.0 ms", "703.0 ms"]),
    (EffectKind::PocketMultiband, 17, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 18, ["On", "Bypass"]),
    (EffectKind::PocketMultiband, 19, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 20, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::PocketMultiband, 21, ["10.0", "22.0"]),
    (EffectKind::PocketMultiband, 22, ["4.5 ms", "24.5 ms"]),
    (EffectKind::PocketMultiband, 23, ["307.0 ms", "703.0 ms"]),
    (EffectKind::PocketMultiband, 24, ["-9.6 dB", "9.6 dB"]),
    (EffectKind::PocketMultiband, 25, ["On", "Bypass"]),
    (EffectKind::PocketMultiband, 26, ["60%", "140%"]),
    (EffectKind::PocketMultiband, 27, ["60%", "140%"]),
    (EffectKind::PocketMultiband, 28, ["60%", "140%"]),
    (EffectKind::PocketMultiband, 29, ["Mode 1", "Mode 2"]),
    (EffectKind::PocketTapeStop, 0, ["1.50 s", "3.50 s"]),
    (EffectKind::PocketTapeStop, 1, ["1.50 s", "3.50 s"]),
    (EffectKind::PocketTapeStop, 2, ["1/2 beat", "2 beats"]),
    (EffectKind::PocketTapeStop, 3, ["1/2 beat", "2 beats"]),
    (EffectKind::PocketTapeStop, 4, ["Off", "On"]),
    (EffectKind::PocketTapeStop, 5, ["-40%", "40%"]),
    (EffectKind::PocketTapeStop, 6, ["Off", "On"]),
    (EffectKind::PocketEq, 0, ["-4.8 dB", "4.8 dB"]),
    (EffectKind::PocketEq, 1, ["219.0 Hz", "2.85 kHz"]),
    (EffectKind::PocketEq, 2, ["2.35 oct", "5.15 oct"]),
    (EffectKind::PocketEq, 3, ["Low shelf", "Peak"]),
    (EffectKind::PocketEq, 16, ["Left", "Right"]),
    (EffectKind::PocketGraphicEq, 0, ["-4.8 dB", "4.8 dB"]),
    (EffectKind::PocketFilter, 0, ["136.2 Hz", "2368.9 Hz"]),
    (EffectKind::PocketFilter, 1, ["0.98", "1.78"]),
    (EffectKind::PocketFilter, 2, ["LP", "BP"]),
    (EffectKind::PocketFilter, 3, ["24 dB/O", "48 dB/O"]),
    (EffectKind::PocketMultiFx, 0, ["LP Filter", "Flanger"]),
    (EffectKind::PocketMultiFx, 1, ["30", "70"]),
    (EffectKind::PocketMultiFx, 2, ["30", "70"]),
    (EffectKind::PocketMultiFx, 3, ["3/8", "2 beats"]),
    (EffectKind::PocketMultiFx, 4, ["30", "70"]),
    (EffectKind::PocketMultiFx, 5, ["Sine", "Saw"]),
    (EffectKind::PocketReverbClassic, 0, ["0.6 s", "6.9 s"]),
    (EffectKind::PocketReverbClassic, 1, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverbClassic, 2, ["-23.5 dB", "-6.6 dB"]),
    (EffectKind::PocketReverbClassic, 3, ["75 ms", "175 ms"]),
    (EffectKind::PocketReverbClassic, 4, ["31", "70"]),
    (EffectKind::PocketReverbClassic, 5, ["30%", "70%"]),
    (EffectKind::PocketReverbClassic, 6, ["60%", "140%"]),
    (EffectKind::PocketReverbClassic, 7, ["913 Hz", "2106 Hz"]),
    (EffectKind::PocketReverbClassic, 8, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverbClassic, 9, ["-23.5 dB", "-6.6 dB"]),
    (EffectKind::PocketReverbClassic, 10, ["-23.5 dB", "-6.6 dB"]),
    (EffectKind::PocketReverbClassic, 11, ["-23.5 dB", "-6.6 dB"]),
    (EffectKind::PocketReverbClassic, 12, ["On", "Muted"]),
    (EffectKind::PocketReverbClassic, 13, ["On", "Muted"]),
    (EffectKind::PocketReverbClassic, 14, ["On", "Muted"]),
    (EffectKind::PocketReverbClassic, 15, ["On", "Muted"]),
    (EffectKind::PocketReverbClassic, 16, ["x1.0", "x2.2"]),
    (EffectKind::PocketReverbClassic, 17, ["618 Hz", "1408 Hz"]),
    (EffectKind::PocketReverbClassic, 18, ["3.07 Hz", "7.03 Hz"]),
    (EffectKind::PocketReverbClassic, 19, ["30%", "70%"]),
    (EffectKind::PocketReverb2, 0, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverb2, 1, ["913 Hz", "2106 Hz"]),
    (EffectKind::PocketReverb2, 2, ["31", "70"]),
    (EffectKind::PocketReverb2, 3, ["6.1 s", "14.0 s"]),
    (EffectKind::PocketReverb2, 4, ["30%", "70%"]),
    (EffectKind::PocketReverb2, 5, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverb2, 6, ["38%", "87%"]),
    (EffectKind::PocketReverb2, 7, ["38%", "87%"]),
    (EffectKind::PocketReverb2, 8, ["38%", "87%"]),
    (EffectKind::PocketReverb2, 9, ["Off", "On"]),
    (EffectKind::PocketReverb2, 10, ["300 ms", "700 ms"]),
    (EffectKind::PocketReverb2, 11, ["Off", "On"]),
    (EffectKind::PocketReverb2, 12, ["30%", "70%"]),
    (EffectKind::PocketReverb2, 13, ["x1.0", "x2.2"]),
    (EffectKind::PocketReverb2, 14, ["60%", "140%"]),
    (EffectKind::PocketReverb2, 15, ["0.37 Hz", "3.50 Hz"]),
    (EffectKind::PocketReverb2, 16, ["618 Hz", "1408 Hz"]),
    (EffectKind::PocketReverb2, 17, ["40% L", "40% R"]),
    (EffectKind::PocketReverb, 0, ["0.6 s", "6.9 s"]),
    (EffectKind::PocketReverb, 1, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverb, 2, ["30%", "70%"]),
    (EffectKind::PocketReverb, 3, ["40% L", "40% R"]),
    (EffectKind::PocketReverb, 4, ["9%", "49%"]),
    (EffectKind::PocketReverb, 5, ["75 ms", "175 ms"]),
    (EffectKind::PocketReverb, 6, ["31", "70"]),
    (EffectKind::PocketReverb, 7, ["30%", "70%"]),
    (EffectKind::PocketReverb, 8, ["60%", "140%"]),
    (EffectKind::PocketReverb, 9, ["913 Hz", "2106 Hz"]),
    (EffectKind::PocketReverb, 10, ["7.0 kHz", "15.6 kHz"]),
    (EffectKind::PocketReverb, 11, ["3.07 Hz", "7.03 Hz"]),
    (EffectKind::PocketReverb, 12, ["30%", "70%"]),
    (EffectKind::PocketReverb, 13, ["30%", "70%"]),
    (EffectKind::PocketReverb, 14, ["30%", "70%"]),
    (EffectKind::RidgeStrip, 0, ["-8.0 dB", "+8.0 dB"]),
    (EffectKind::RidgeStrip, 1, ["40 Hz", "139 Hz"]),
    (EffectKind::RidgeStrip, 2, ["12.10 kHz", "5.45 kHz"]),
    (EffectKind::RidgeStrip, 3, ["-6.0 dB / -7.2", "+6.0 dB / +7.2"]),
    (EffectKind::RidgeStrip, 4, ["68 Hz", "200 Hz"]),
    (EffectKind::RidgeStrip, 5, ["shelf", "bell"]),
    (EffectKind::RidgeStrip, 6, ["-6.0 dB / -7.2", "+6.0 dB / +7.2"]),
    (EffectKind::RidgeStrip, 7, ["427 Hz", "1.17 kHz"]),
    (EffectKind::RidgeStrip, 8, ["Q 0.81", "Q 1.54"]),
    (EffectKind::RidgeStrip, 9, ["-6.0 dB / -7.2", "+6.0 dB / +7.2"]),
    (EffectKind::RidgeStrip, 10, ["1.25 kHz", "3.35 kHz"]),
    (EffectKind::RidgeStrip, 11, ["Q 0.81", "Q 1.54"]),
    (EffectKind::RidgeStrip, 12, ["-6.0 dB / -7.2", "+6.0 dB / +7.2"]),
    (EffectKind::RidgeStrip, 13, ["3.05 kHz", "7.87 kHz"]),
    (EffectKind::RidgeStrip, 14, ["shelf", "bell"]),
    (EffectKind::RidgeStrip, 15, ["brown", "black"]),
    (EffectKind::RidgeStrip, 16, ["off", "on"]),
    (EffectKind::RidgeStrip, 17, ["2.7 : 1", "10.3 : 1"]),
    (EffectKind::RidgeStrip, 18, ["-28.0 dB", "-12.0 dB"]),
    (EffectKind::RidgeStrip, 19, ["0.30 s", "1.32 s"]),
    (EffectKind::RidgeStrip, 20, ["off", "on"]),
    (EffectKind::RidgeStrip, 21, ["18 dB", "42 dB"]),
    (EffectKind::RidgeStrip, 22, ["-56.0 dB", "-24.0 dB"]),
    (EffectKind::RidgeStrip, 23, ["0.30 s", "1.32 s"]),
    (EffectKind::RidgeStrip, 24, ["off", "on"]),
    (EffectKind::RidgeStrip, 25, ["gate", "expander"]),
    (EffectKind::RidgeStrip, 26, ["off", "on"]),
    (EffectKind::RidgeStrip, 27, ["EQ > dyn", "dyn > EQ"]),
    (EffectKind::RidgeStrip, 28, ["off", "on"]),
    (EffectKind::RidgeStrip, 29, ["-8.0 dB", "+8.0 dB"]),
    (EffectKind::RidgeStrip, 30, ["normal", "inverted"]),
    (EffectKind::RidgeStrip, 31, ["30%", "70%"]),
    (EffectKind::RidgeStrip, 32, ["classic", "E console"]),
    (EffectKind::RidgeStrip, 33, ["with EQ", "split"]),
    (EffectKind::RidgeStrip, 34, ["off", "vocal strip"]),
    (EffectKind::RidgeStrip, 35, ["-21.6 dB", "-2.4 dB"]),
    (EffectKind::RidgeStrip, 36, ["-21.6 dB", "-2.4 dB"]),
    (EffectKind::RidgeStrip, 37, ["DpDsCoEq", "EqCoDsDp"]),
    (EffectKind::RidgeStrip, 38, ["off", "on"]),
    (EffectKind::RidgeStrip, 39, ["2.46 kHz", "8.14 kHz"]),
    (EffectKind::RidgeStrip, 40, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::RidgeStrip, 41, ["broadband", "split"]),
    (EffectKind::RidgeStrip, 42, ["off", "on"]),
    (EffectKind::RidgeStrip, 43, ["off", "on"]),
    (EffectKind::RidgeStrip, 44, ["off", "on"]),
    (EffectKind::RidgeStrip, 45, ["43 Hz", "117 Hz"]),
    (EffectKind::RidgeStrip, 46, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::RidgeStrip, 47, ["broadband", "split"]),
    (EffectKind::RidgeStrip, 48, ["off", "on"]),
    (EffectKind::RidgeStrip, 49, ["off", "on"]),
    (EffectKind::RidgeStrip, 50, ["off", "on"]),
    (EffectKind::RidgeStrip, 51, ["off", "on"]),
    (EffectKind::RidgeStrip, 52, ["60 Hz", "150 Hz"]),
    (EffectKind::RidgeStrip, 53, ["off", "on"]),
    (EffectKind::RidgeStrip, 54, ["647 Hz", "3.09 kHz"]),
    (EffectKind::RidgeStrip, 55, ["-21.6 dB", "-2.4 dB"]),
    (EffectKind::RidgeStrip, 56, ["off", "on"]),
    (EffectKind::RidgeStrip, 57, ["2.46 kHz", "8.14 kHz"]),
    (EffectKind::RidgeStrip, 58, ["-4.8 dB", "+4.8 dB"]),
    (EffectKind::RidgeStrip, 59, ["off", "on"]),
    (EffectKind::RidgeStrip, 60, ["-67.2 dB", "-28.8 dB"]),
    (EffectKind::RidgeStrip, 61, ["-33.6 dB", "-14.4 dB"]),
    (EffectKind::RidgeStrip, 62, ["1.8 : 1", "10.2 : 1"]),
    (EffectKind::RidgeStrip, 63, ["30.1 ms", "70.0 ms"]),
    (EffectKind::RidgeStrip, 64, ["600 ms", "1400 ms"]),
    (EffectKind::RidgeStrip, 65, ["+14.4 dB", "+33.6 dB"]),
    (EffectKind::RidgeStrip, 66, ["hard", "soft"]),
    (EffectKind::RidgeStrip, 67, ["off", "on"]),
    (EffectKind::RidgeStrip, 68, ["off", "on"]),
    (EffectKind::RidgeStrip, 69, ["off", "on"]),
    (EffectKind::RidgeStrip, 70, ["off", "4K console"]),
    (EffectKind::RidgeStrip, 71, ["black", "black"]),
    (EffectKind::RidgeStrip, 72, ["off", "on"]),
    (EffectKind::RidgeStrip, 73, ["15.0 dB", "35.0 dB"]),
    (EffectKind::RidgeStrip, 74, ["-4.8 dB", "+4.8 dB"]),
    (EffectKind::RidgeStrip, 75, ["off", "on"]),
    (EffectKind::RidgeStrip, 76, ["off", "modern console"]),
    (EffectKind::RidgeStrip, 77, ["RMS", "peak"]),
    (EffectKind::RidgeStrip, 78, ["1.20 s", "2.80 s"]),
    (EffectKind::RidgeStrip, 79, ["off", "on"]),
    (EffectKind::RidgeStrip, 80, ["Console G", "Tube"]),
    (EffectKind::RidgeStrip, 81, ["3.0", "7.0"]),
    (EffectKind::RidgeStrip, 82, ["-9.6 dB", "+9.6 dB"]),
    (EffectKind::RidgeStrip, 83, ["-9.6 dB", "+9.6 dB"]),
    (EffectKind::RidgeStrip, 84, ["30%", "70%"]),
    (EffectKind::GlowLeveler, 0, ["30", "70"]),
    (EffectKind::GlowLeveler, 1, ["+9.0 dB", "+21.0 dB"]),
    (EffectKind::GlowLeveler, 2, ["compress", "limit"]),
    (EffectKind::GlowLeveler, 3, ["30%", "70%"]),
    (EffectKind::GlowLeveler, 4, ["30%", "70%"]),
    (EffectKind::GlowLeveler, 5, ["-7.2 dB", "+7.2 dB"]),
    (EffectKind::GlowLeveler, 6, ["off", "on"]),
    (EffectKind::GlowLeveler, 7, ["0.30", "0.70"]),
    (EffectKind::GlowLeveler, 8, ["round 123", "measured"]),
    (EffectKind::GlowLeveler, 9, ["50 Hz", "50 Hz"]),
    (EffectKind::GlowLeveler, 10, ["round 123", "measured"]),
    (EffectKind::GlowLeveler, 11, ["30", "70"]),
    (EffectKind::GlowLeveler, 12, ["input", "input"]),
    (EffectKind::GlowLeveler, 13, ["off", "on"]),
    (EffectKind::GlowLeveler, 14, ["emphasis", "even"]),
    (EffectKind::HushDeEsser, 0, ["3.99 kHz", "10.02 kHz"]),
    (EffectKind::HushDeEsser, 1, ["-42.0 dB", "-18.0 dB"]),
    (EffectKind::HushDeEsser, 2, ["7.2 dB", "16.8 dB"]),
    (EffectKind::HushDeEsser, 3, ["split", "wideband"]),
    (EffectKind::HushDeEsser, 4, ["high-pass", "band"]),
    (EffectKind::HushDeEsser, 5, ["off", "on"]),
    (EffectKind::HushDeEsser, 6, ["off", "on"]),
    (EffectKind::HushDeEsser, 7, ["26 ms", "95 ms"]),
    (EffectKind::HushDeEsser, 8, ["-14.4 dB", "+14.4 dB"]),
    (EffectKind::HushDeEsser, 9, ["modern", "classic split"]),
    (EffectKind::HushDeEsser, 10, ["single vocal", "allround"]),
    (EffectKind::HushDeEsser, 11, ["3.99 kHz", "10.02 kHz"]),
    (EffectKind::HushDeEsser, 12, ["4.5 ms", "10.5 ms"]),
    (EffectKind::HushDeEsser, 13, ["30%", "70%"]),
    (EffectKind::HushDeEsser, 14, ["stereo", "mid"]),
    (EffectKind::HushDeEsser, 15, ["internal", "external"]),
    (EffectKind::HushDeEsser, 16, ["-14.4 dB", "+14.4 dB"]),
    (EffectKind::HushDeEsser, 17, ["hidden", "shown"]),
    (EffectKind::HushDeEsser, 18, ["2x", "4x"]),
    (EffectKind::HushDeEsser, 19, ["off", "on"]),
    (EffectKind::HushDeEsser, 20, ["40% L", "40% R"]),
    (EffectKind::HushDeEsser, 21, ["40% L", "40% R"]),
    (EffectKind::HushDeEsser, 22, ["round 165w", "extended"]),
    (EffectKind::HushDeEsser, 23, ["30%", "70%"]),
    (EffectKind::HushDeEsser, 24, ["mid", "side"]),
    (EffectKind::HushDeEsser, 25, ["+3.6 dB", "+8.4 dB"]),
    (EffectKind::HushDeEsser, 26, ["30%", "70%"]),
    (EffectKind::FruityPhaser, 0, ["0.087 Hz", "0.576 Hz"]),
    (EffectKind::FruityPhaser, 1, ["30%", "70%"]),
    (EffectKind::FruityPhaser, 2, ["30%", "70%"]),
    (EffectKind::FruityPhaser, 3, ["small", "large"]),
    (EffectKind::FruityPhaser, 4, ["54°", "126°"]),
    (EffectKind::FruityPhaser, 5, ["8", "16"]),
    (EffectKind::FruityPhaser, 6, ["30%", "70%"]),
    (EffectKind::FruityPhaser, 7, ["70% wet", "30% wet"]),
    (EffectKind::FruityPhaser, 8, ["-4.4 dB", "+2.9 dB"]),
];

#[test]
fn ported_branches_match_cpp() {
    for &(kind, index, expected) in CASES {
        for (&v, &e) in VALUES.iter().zip(expected.iter()) {
            assert_eq!(
                format_effect_param(kind, index, v, 120.0),
                e,
                "{kind:?} [{index}] at {v}"
            );
        }
    }
}

#[test]
fn dispatch_clamps_out_of_range() {
    // Intended: the model stores parameters as 0..1, so the registry boundary clamps.
    for &(kind, index, _) in CASES {
        for &(out, edge) in &[(-1.0f32, 0.0f32), (-0.001, 0.0), (2.0, 1.0), (1.001, 1.0)] {
            assert_eq!(
                format_effect_param(kind, index, out, 120.0),
                format_effect_param(kind, index, edge, 120.0),
                "{kind:?} [{index}] at {out} should read as {edge}"
            );
        }
    }
    // The oracle-table fallback path clamps too.
    assert_eq!(format_effect_param(EffectKind::Reverb, 0, -1.0, 120.0), "0%");
    assert_eq!(format_effect_param(EffectKind::Reverb, 0, 2.0, 120.0), "100%");
}

#[test]
fn helpers_do_not_clamp_out_of_range() {
    // The per-kind helpers are raw ports of the C++ laws: they extrapolate, and only the
    // registry dispatch clamps. Keep it that way or the C++ parity breaks.
    use lynx_fx::pocket_fx_e::{
        eq_hz, eq_param_text, filter_hz_of, filter_param_text, filter_q_of, graphic_eq_param_text,
    };
    assert!(eq_hz(-1.0) < eq_hz(0.0));
    assert!(eq_hz(2.0) > eq_hz(1.0));
    assert!(filter_hz_of(-1.0) < filter_hz_of(0.0));
    assert!(filter_hz_of(2.0) > filter_hz_of(1.0));
    assert!(filter_q_of(-1.0) > filter_q_of(0.0));
    assert_eq!(eq_param_text(0, -1.0), "-36.0 dB");
    assert_eq!(eq_param_text(0, 2.0), "36.0 dB");
    assert_eq!(graphic_eq_param_text(0, -1.0), "-36.0 dB");
    assert_eq!(graphic_eq_param_text(0, 2.0), "36.0 dB");
    assert_eq!(filter_param_text(1, 2.0), "8.80");
}

#[test]
fn all_kinds_are_known() {
    // Rust's EffectKind is closed, so an unknown kind cannot be constructed without unsafe.
    // The boundary that can break is the table: every declared variant must be covered.
    assert_eq!(all_kinds().count(), EFFECT_COUNT);
    assert_eq!(all_kinds().last(), Some(LAST_EFFECT_KIND));
    let mut kinds: Vec<_> = all_kinds().collect();
    kinds.sort_by_key(|k| *k as usize);
    kinds.dedup();
    assert_eq!(kinds.len(), EFFECT_COUNT);
    for kind in all_kinds() {
        assert!(!effect_name(kind).is_empty(), "{kind:?}");
        assert_eq!(effect_from_name(effect_name(kind)), Some(kind));
    }
    assert_eq!(effect_from_name(""), None);
    assert_eq!(effect_from_name("no such effect"), None);
}

#[test]
fn dispatch_handles_non_finite_values() {
    for kind in all_kinds() {
        for index in 0..param_count(kind) {
            let lo = format_effect_param(kind, index, 0.0, 120.0);
            let hi = format_effect_param(kind, index, 1.0, 120.0);
            for &(v, want) in &[
                (f32::NAN, &lo),
                (f32::NEG_INFINITY, &lo),
                (f32::INFINITY, &hi),
                (-1.0e30, &lo),
                (1.0e30, &hi),
            ] {
                assert_eq!(
                    format_effect_param(kind, index, v, 120.0),
                    *want,
                    "{kind:?} [{index}] at {v}"
                );
            }
        }
    }
}

#[test]
fn dispatch_normalizes_bad_bpm() {
    for &bpm in &[
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -120.0,
        -0.0,
        0.0,
    ] {
        for kind in all_kinds() {
            for index in 0..param_count(kind) {
                for v in [0.0f32, 0.3, 0.5, 0.7, 1.0] {
                    assert_eq!(
                        format_effect_param(kind, index, v, bpm),
                        format_effect_param(kind, index, v, 120.0),
                        "{kind:?} [{index}] at {v}, bpm {bpm}"
                    );
                }
            }
        }
    }
    // A real tempo still reaches the tempo-synced helpers.
    assert_ne!(
        format_effect_param(EffectKind::PocketAutoduck, 1, 0.5, 240.0),
        format_effect_param(EffectKind::PocketAutoduck, 1, 0.5, 120.0)
    );
}

#[test]
fn wired_branches_are_defined_at_zero_and_one() {
    for &(kind, index, _) in CASES {
        for v in [0.0f32, 1.0] {
            let text = format_effect_param(kind, index, v, 120.0);
            assert!(!text.is_empty(), "{kind:?} [{index}] at {v}");
            assert!(!text.contains("NaN"), "{kind:?} [{index}] at {v}: {text}");
        }
    }
}

#[test]
fn empty_names_and_unknown_indices() {
    for kind in all_kinds() {
        assert_eq!(param_from_name(kind, ""), None, "{kind:?}");
        let count = param_count(kind);
        assert_eq!(param_name(kind, count), None);
        assert_eq!(param_name(kind, usize::MAX), None);
        assert_eq!(param_from_name(kind, "no such param"), None);
        assert_eq!(format_effect_param(kind, count, 0.5, 120.0), "");
        assert_eq!(format_effect_param(kind, usize::MAX, 0.5, 120.0), "");
        for i in 0..count {
            let name = param_name(kind, i).unwrap();
            assert!(!name.is_empty(), "{kind:?} [{i}]");
            let first = param_from_name(kind, name).unwrap();
            assert_eq!(param_name(kind, first), Some(name));
        }
    }
}

#[test]
fn textless_kinds_return_empty_for_every_index() {
    for kind in [
        EffectKind::Plugin,
        EffectKind::Parallel,
        EffectKind::Patcher,
        EffectKind::Vocodex,
        EffectKind::Maximus,
    ] {
        let count = param_count(kind);
        for index in [0, 1, count.saturating_sub(1), count, usize::MAX] {
            for v in [f32::NAN, f32::NEG_INFINITY, -1.0, 0.0, 0.5, 1.0, f32::INFINITY] {
                assert_eq!(
                    format_effect_param(kind, index, v, 120.0),
                    "",
                    "{kind:?} [{index}] at {v}"
                );
            }
        }
    }
}

// Off-grid texts from the C++ suite for the base `formatEffectParam` branches and the
// helper-backed kinds this crate wires (bpm 120).
const CPP_CASES: &[(EffectKind, usize, f32, &str)] = &[
    // Parity150Tests.inc: compressor_rcomp_ranges_round150
    (EffectKind::Compressor, 14, 0.0, "50.00:1"),
    (EffectKind::Compressor, 14, 0.25, "10.46:1"),
    (EffectKind::Compressor, 14, 0.5, "2.19:1"),
    (EffectKind::Compressor, 14, 0.625, "1.00:1"),
    (EffectKind::Compressor, 14, 0.75, "0.79:1"),
    (EffectKind::Compressor, 14, 1.0, "0.50:1"),
    (EffectKind::Compressor, 16, 0.0, "0.50 ms"),
    (EffectKind::Compressor, 16, 0.5, "15.8 ms"),
    (EffectKind::Compressor, 16, 1.0, "500.0 ms"),
    (EffectKind::Compressor, 17, 0.0, "5.0 ms"),
    (EffectKind::Compressor, 17, 0.5, "158 ms"),
    (EffectKind::Compressor, 17, 1.0, "5000 ms"),
    (EffectKind::Compressor, 15, 0.0, "-30.0 dB"),
    (EffectKind::Compressor, 15, 1.0, "+30.0 dB"),
    (EffectKind::Compressor, 13, 0.0, "LYNX"),
    // Parity152aTests.inc
    (EffectKind::Compressor, 18, 1.0, "measured"),
    (EffectKind::Compressor, 18, 0.0, "round 150"),
    // Design168rTests.inc
    (EffectKind::PeakController, 8, 1.0, "Random"),
    (EffectKind::PeakController, 8, 0.25, "Triangle"),
    (EffectKind::PeakController, 9, 0.25, "90°"),
    // tests.cpp: lofi quantisation, delay division, PEQ type name
    (EffectKind::Lofi, 1, 0.0, "16.0 bits"),
    (EffectKind::Delay, 0, 3.5 / 8.0, "1/4 (500 ms)"),
    (EffectKind::ParametricEq, 8, 4.0f32 / 7.0, "Low cut"),
    // tests.cpp: the helper-backed kinds wired in this crate
    (EffectKind::FruityChorus, 11, 1.0, "on"),
    (EffectKind::HyperChorus, 8, 0.0, "off"),
    (EffectKind::VintageChorus, 0, 0.0, "Chorus 1"),
    (EffectKind::MultibandDelay, 7, 1.0, "100% wet"),
    (EffectKind::Emphasizer, 0, 0.5, "+12.0 dB"),
    (EffectKind::Emphasizer, 5, 1.0, "0.0 dB"),
    (EffectKind::Emphasizer, 2, 1.0, "Soft"),
    (EffectKind::FlPhaseInverter, 0, 0.3, "None"),
    (EffectKind::FlPhaseInverter, 0, 0.5, "Left"),
    (EffectKind::FlPhaseInverter, 0, 1.0, "Right"),
    (EffectKind::FlBassBoost, 0, 0.5, "60 Hz"),
    (EffectKind::Fl7BandEq, 3, 1.0, "+18.0 dB"),
    (EffectKind::Fl7BandEq, 3, 0.5, "+0.0 dB"),
    (EffectKind::FlDelay1, 3, 0.0, "Host"),
    (EffectKind::FlDelay1, 3, 1.0, "280 BPM"),
    (EffectKind::FlDelay1, 4, 2.0f32 / 15.0, "3/16"),
    (EffectKind::FlDelay1, 5, 1.0, "Ping-pong"),
    // Rack183cTests.inc (rack::volumeGain dB values) through the Chain mixer texts
    (EffectKind::RackMixer, 0, 0.0, "-inf dB"),
    (EffectKind::RackMixer, 0, 0.4, "-18.0 dB"),
    (EffectKind::RackMixer, 0, 0.5, "-14.0 dB"),
    (EffectKind::RackMixer, 0, 0.6, "-10.0 dB"),
    (EffectKind::RackMixer, 0, 0.85, "0.0 dB"),
    (EffectKind::RackMixer, 0, 1.0, "6.0 dB"),
    (EffectKind::RackMixer, 1, 0.5, "C"),
    (EffectKind::RackMixer, 1, 0.0, "50L"),
    (EffectKind::RackMixer, 1, 1.0, "50R"),
    (EffectKind::RackMixer, 1, 0.25, "25L"),
    (EffectKind::RackMixer, 2, 0.3, "30%"),
    // ParityTests129.inc:87 (Auto-pan Depth) and the shared Period / Pan texts
    (EffectKind::AutoPan, 1, 0.92, "+84%"),
    (EffectKind::AutoPan, 3, 0.25, "-50%"),
    (EffectKind::AutoPan, 0, 0.25, "16 beats"),
    (EffectKind::AutoPan, 2, 0.3, "30%"),
    (EffectKind::RhythmGain, 0, 0.3, "19.2 beats"),
    (EffectKind::RhythmGain, 0, 0.7, "44.8 beats"),
    (EffectKind::RhythmGain, 1, 0.3, "4"),
    (EffectKind::RhythmGain, 1, 0.7, "8"),
    (EffectKind::RhythmGain, 2, 0.3, "30%"),
    // Tp172dTests.inc:48-51 (rb = 16): the Rhythm voicing's pattern
    (EffectKind::AutoPan, 23, 0.0, "left / right"),
    (EffectKind::AutoPan, 23, 0.5, "ramp"),
    (EffectKind::AutoPan, 23, 0.75, "ramp right"),
    (EffectKind::AutoPan, 23, 1.0, "8 steps"),
    // Parity150aTests.inc:236-238 (rb+13/15/16) and Parity152Tests.inc:174-175 (rb+20/21/22)
    (EffectKind::AutoPan, 29, 0.75, "+90 deg"),
    (EffectKind::AutoPan, 31, 0.6666667, "-20.0 dB"),
    (EffectKind::AutoPan, 32, 0.25641027, "11.0 dB"),
    (EffectKind::AutoPan, 36, 0.5, "ping-pong"),
    (EffectKind::AutoPan, 36, 0.0, "off (clock)"),
    (EffectKind::AutoPan, 37, 1.0, "off (manual only)"),
    (EffectKind::AutoPan, 38, 1.0, "12"),
    (EffectKind::AutoPan, 17, 0.5, "0.32 Hz"),
    (EffectKind::AutoPan, 19, 0.25, "0.354 beats"),
    (EffectKind::AutoPan, 19, 0.5, "2 beats"),
    (EffectKind::AutoPan, 40, 0.5, "632 Hz"),
    (EffectKind::AutoPan, 41, 0.3, "Trigger"),
    // Gross Beat (rawFromParam ranges, Parity190pyTests.inc:178)
    (EffectKind::GrossBeat, 0, 0.0, "slot 1"),
    (EffectKind::GrossBeat, 0, 1.0, "slot 36"),
    (EffectKind::GrossBeat, 1, 0.5, "slot 19"),
    (EffectKind::GrossBeat, 2, 0.5, "50%"),
    (EffectKind::GrossBeat, 4, 0.5, "21.4 ms"),
    (EffectKind::GrossBeat, 5, 0.5, "42.8 ms"),
    (EffectKind::GrossBeat, 6, 0.0, "-100%"),
    (EffectKind::GrossBeat, 6, 0.5, "0%"),
    (EffectKind::GrossBeat, 7, 0.0, "off"),
    (EffectKind::GrossBeat, 7, 1.0, "on"),
    (EffectKind::GrossBeat, 8, 0.0, "on"),
    (EffectKind::GrossBeat, 8, 1.0, "off"),
];

#[test]
fn cpp_base_and_helper_branches_match() {
    for &(kind, index, v, expected) in CPP_CASES {
        assert_eq!(
            format_effect_param(kind, index, v, 120.0),
            expected,
            "{kind:?} [{index}] at {v}"
        );
    }
}

#[test]
fn cpp_autopan_rate_text() {
    // Parity135sTests.inc:200
    let v = lynx_effect_registry::autopan::rate_value(3.56);
    assert_eq!(format_effect_param(EffectKind::AutoPan, 8, v, 120.0), "3.56 Hz");
}
