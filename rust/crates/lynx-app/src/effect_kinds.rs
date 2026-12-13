//! Names of every `EffectKind`, generated from the enum in `lynx-core/src/song/mixer.rs`.
//! The project file keeps the C++ id: the variant name with a lower-case first letter
//! (`ParametricEq` is C++'s "peq").

use lynx_core::song::mixer::EffectKind;

macro_rules! table {
    ($($v:ident),* $(,)?) => {
        pub fn name(kind: EffectKind) -> &'static str {
            match kind { $(EffectKind::$v => stringify!($v),)* }
        }

        pub fn from_id(id: &str) -> Option<EffectKind> {
            match id {
                "peq" => Some(EffectKind::ParametricEq),
                $( _ if lower_first(stringify!($v)) == id => Some(EffectKind::$v), )*
                _ => None,
            }
        }
    };
}

fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_ascii_lowercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

table! { Eq,Compressor,Delay,Reverb,Plugin,Limiter,Filter,Distortion,Chorus,ParametricEq,Utility,VolumeGate,PeakController,PitchShift,FreqShift,Parallel,Lofi,Effector,Crossover,RhythmGain,AutoPan,Vocoder,PitchCorrect,Squeeze,VintagePhaser,Vocodex,Maximus,FruityLimiter,FruityCompressor,FruityWaveShaper,FruitySoftClipper,Reeverb2,Reeverb1,FruityDelay2,FruityDelay3,StereoShaper,StereoEnhancer,TransientProcessor,Spreader,FruityChorus,HyperChorus,VintageChorus,FruityPanOMatic,FruityBalance,FruityBloodOverdrive,GrossBeat,FruityDelayBank,FruityMultiband,FruityFastDist,FruityFlangus,FruityFlanger,LuxeVerb,Convolver,Equo,FlPitchShifter,FrequencySplitter,FruityFastLP,FruityFreeFilter,FruityFilter,Hardcore,Distructor,MultibandDelay,LovePhilter,Newtone,Newtime,FacetEq,ApexLimiter,RidgeStrip,GlowLeveler,HushDeEsser,Aether,Ember,LynxTune,FruityPhaser,EpochVerb,Atrium,FoilPlate,Nebula,Halo,Horizon,Echoform,SpiralEcho,Orbit,LatticeMod,FruitySend,CrestCompressor,PrismMultiband,SentryGate,QuellDenoiser,GeminiDoubler,FormulaController,Patcher,VoiceShift,Emphasizer,FlFrequencyShifter,FlLowLifter,FlPhaseInverter,FlCenter,FlBassBoost,Fl7BandEq,FlDelay1,WaveCandy,Visualizer,XyController,XyzController,ControlSurface,HardwareInsert,FruityMute2,BigClock,Tuner,HtmlNotebook,Scratcher,Transmitter,FlEmphasis,FlTransporter,KilnChannel,FretChannel,ShellChannel,PocketDistortion,PocketLimiterClassic,PocketLimiter,PocketLeveller,PocketGate,PocketTranceDelay,PocketTapeDelay,PocketMultiFx,StrikeShaper,PocketAutoduck,PocketChorus,PocketSpacer,PocketStereoizer,PocketWowFlutter,PocketPhaser,PocketFlanger,PocketTremolo,PocketWaveshaper,PocketCompressor,PocketSpreader,PocketComb,PocketMultiband,PocketTapeStop,PocketEq,PocketGraphicEq,PocketFilter,PocketReverbClassic,PocketReverb2,PocketReverb,RackMixer,Edison,AnvilBus,Corrode,Soundboard,Platter,Timeprism,Harmonia,Diptych }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_reads_back() {
        for id in ["eq", "compressor", "peq", "fruityLimiter", "maximus", "timeprism"] {
            let kind = from_id(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(if name(kind) == "ParametricEq" { "peq".to_string() } else { lower_first(name(kind)) }, id);
        }
    }
}
