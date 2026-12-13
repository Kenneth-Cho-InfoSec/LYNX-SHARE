| engine | reference | reason |
| --- | --- | --- |
| dsp.biquad | regression | no C++ sample-vector tool for this engine in this build |
| dsp.dither | regression | no C++ sample-vector tool for this engine in this build |
| dsp.corrode | regression | no C++ sample-vector tool for this engine in this build |
| dsp.diptych | regression | no C++ sample-vector tool for this engine in this build |
| dsp.timeprism | regression | no C++ sample-vector tool for this engine in this build |
| dsp.platter | regression | no C++ sample-vector tool for this engine in this build |
| dsp.soundboard | regression | no C++ sample-vector tool for this engine in this build |
| dsp.harmonia | regression | no C++ sample-vector tool for this engine in this build |
| dsp.ember_classic | regression | no C++ sample-vector tool for this engine in this build |
| dsp.vox_strip | regression | no C++ sample-vector tool for this engine in this build |
| dsp.strike_shaper | regression | no C++ sample-vector tool for this engine in this build |
| dsp.ember_tape | regression | no C++ sample-vector tool for this engine in this build |
| dsp.mixsuite_onepole | regression | no C++ sample-vector tool for this engine in this build |
| dsp.lr_crossover | regression | no C++ sample-vector tool for this engine in this build |
| dsp.block_convolver | regression | no C++ sample-vector tool for this engine in this build |
| dsp.modal_bank | regression | no C++ sample-vector tool for this engine in this build |
| dsp.spectral_fft | regression | no C++ sample-vector tool for this engine in this build |
| dsp.soft_clip | oracle |  |
| dsp.fast_math | oracle |  |
| dsp.crossfader | oracle |  |
| dsp.meter_scale | oracle |  |
| dsp.peak_shapes | oracle |  |
| dsp.half_band | oracle |  |
| dsp.fixed_block | oracle |  |
| dsp.spectral_fft_cpp | oracle |  |
| dsp.minphase_band | oracle |  |
| dsp.plate_reverb | oracle |  |
| dsp.stft | oracle |  |
| dsp.ildsp_math | oracle |  |
| dsp.layout_style | oracle |  |
| dsp.apex_limiter | oracle |  |
| dspb.morphine | oracle |  |
| dspb.host_slide | oracle |  |
| dspb.poi_tape | regression | no C++ sample-vector tool for this engine in this build |
| dspb.poi_chorus | regression | no C++ sample-vector tool for this engine in this build |
| dspb.poi_delay | regression | no C++ sample-vector tool for this engine in this build |
| fx.fl_legacy_bass_boost | regression | no C++ sample-vector tool for this engine in this build |
| fx.hyper_chorus | oracle |  |
| fx.vintage_chorus | oracle |  |
| dspb.poi_gate | oracle |  |
| dspb.poi_plugin | oracle |  |
| tables.crossfader | oracle |  |
| tables.ildsp | regression | constant table probe; no independent C++ table reader is exposed |
| dspb.poi_zone | oracle |  |
| fx.fl_legacy_eq7 | regression | no C++ sample-vector tool for this engine in this build |
| fx.fl_legacy_delay1 | regression | no C++ sample-vector tool for this engine in this build |
| fx.chorus_fruity | oracle |  |
| dsp.pitcher | regression | no C++ sample-vector tool for this engine in this build |
| dsp.ren_dynamics_vox | regression | no C++ sample-vector tool for this engine in this build |
| dsp.loudness_meter | regression | no C++ sample-vector tool for this engine in this build |
| dsp.oversampler | regression | no C++ sample-vector tool for this engine in this build |
| dsp.space_verb | oracle |  |
| dsp.parametric_eq_fl | oracle |  |
| dsp.vitamin_law | oracle |  |
| dsp.meter_ballistics | oracle |  |
| fx.convolver | oracle |  |
| fx.fl_legacy_center | regression | no C++ sample-vector tool for this engine in this build |
| physmod.lynx_model.marimba | oracle |  |
| physmod.lynx_model.vibraphone | oracle |  |
| physmod.lynx_model.xylophone | oracle |  |
| physmod.lynx_model.glockenspiel | oracle |  |
| physmod.lynx_model.tubularbells | oracle |  |
| physmod.lynx_model.kalimba | oracle |  |

## Module inventory (every `pub mod` in the four DSP crates)

| module | entry |
| --- | --- |
| lynx-dsp::aether | documented: utility or engine not yet in the harness |
| lynx-dsp::apex_limiter | dsp.apex_limiter |
| lynx-dsp::biquad | dsp.biquad |
| lynx-dsp::block_convolver | dsp.block_convolver |
| lynx-dsp::complex | documented: utility or engine not yet in the harness |
| lynx-dsp::corrode | dsp.corrode |
| lynx-dsp::crossfader | dsp.crossfader |
| lynx-dsp::crossfader_tables | tables.crossfader |
| lynx-dsp::denormals | invariant: denormals_scopes_restore_the_control_word |
| lynx-dsp::diptych | dsp.diptych |
| lynx-dsp::dither | dsp.dither |
| lynx-dsp::effects | documented: utility or engine not yet in the harness |
| lynx-dsp::ember_classic | dsp.ember_classic |
| lynx-dsp::ember_tape | dsp.ember_tape |
| lynx-dsp::fast_math | dsp.fast_math |
| lynx-dsp::fixed_block | dsp.fixed_block |
| lynx-dsp::fruity_multiband | documented: utility or engine not yet in the harness |
| lynx-dsp::glow | documented: utility or engine not yet in the harness |
| lynx-dsp::half_band_block | dsp.half_band |
| lynx-dsp::harmonia | dsp.harmonia |
| lynx-dsp::hush | documented: utility or engine not yet in the harness |
| lynx-dsp::ildsp_math | dsp.ildsp_math |
| lynx-dsp::ildsp_tables | tables.ildsp |
| lynx-dsp::layout_style | dsp.layout_style |
| lynx-dsp::loudness | dsp.loudness_meter |
| lynx-dsp::lr_crossover | dsp.lr_crossover |
| lynx-dsp::meter_ballistics | dsp.meter_ballistics |
| lynx-dsp::meter_scale | dsp.meter_scale |
| lynx-dsp::minphase | dsp.minphase_band |
| lynx-dsp::mixsuite | dsp.mixsuite_onepole |
| lynx-dsp::oversampler | dsp.oversampler |
| lynx-dsp::parametric_eq_fl | dsp.parametric_eq_fl |
| lynx-dsp::peak_shapes | dsp.peak_shapes |
| lynx-dsp::physmod | dsp.modal_bank |
| lynx-dsp::pitcher | dsp.pitcher |
| lynx-dsp::plate_reverb | dsp.plate_reverb |
| lynx-dsp::platter | dsp.platter |
| lynx-dsp::ren_dynamics | dsp.ren_dynamics_vox |
| lynx-dsp::soft_clip | dsp.soft_clip |
| lynx-dsp::soundboard | dsp.soundboard |
| lynx-dsp::space_verb | dsp.space_verb |
| lynx-dsp::spectral_core | dsp.spectral_fft / dsp.stft |
| lynx-dsp::strike_shaper | dsp.strike_shaper |
| lynx-dsp::timeprism | dsp.timeprism |
| lynx-dsp::vitamin_law | dsp.vitamin_law |
| lynx-dsp::vox_strip | dsp.vox_strip |
| lynx-dsp::voicematch | documented: utility or engine not yet in the harness |
| lynx-dsp-b::host_slide | dspb.host_slide |
| lynx-dsp-b::il_fx_kit | documented: utility or engine not yet in the harness |
| lynx-dsp-b::morphine | dspb.morphine |
| lynx-dsp-b::poi_zone | dspb.poi_zone / poi_gate / poi_plugin / poi fx |
| lynx-dsp-b::toxic | documented: utility or engine not yet in the harness |
| lynx-fx::delphi_math | documented: utility or engine not yet in the harness |
| lynx-fx::chorus_fx | fx.*chorus* |
| lynx-fx::convolver_fx | fx.convolver |
| lynx-fx::emphasizer_fx | documented: utility or engine not yet in the harness |
| lynx-fx::equo_fx | documented: utility or engine not yet in the harness |
| lynx-fx::multiband_delay_fx | documented: utility or engine not yet in the harness |
| lynx-fx::sse_mode | documented: utility or engine not yet in the harness |
| lynx-fx::fl_legacy_fx | fx.fl_legacy_* |
| lynx-physmod::banks | documented: utility or engine not yet in the harness |
| lynx-physmod::catalog | documented: utility or engine not yet in the harness |
| lynx-physmod::fl_preset | documented: utility or engine not yet in the harness |
| lynx-physmod::genpresets | documented: utility or engine not yet in the harness |
| lynx-physmod::instrument | documented: utility or engine not yet in the harness |
| lynx-physmod::lynx_model | physmod.lynx_model.* |
| lynx-physmod::model_params | documented: utility or engine not yet in the harness |
| lynx-physmod::natives | documented: utility or engine not yet in the harness |
| lynx-physmod::tables | documented: utility or engine not yet in the harness |
