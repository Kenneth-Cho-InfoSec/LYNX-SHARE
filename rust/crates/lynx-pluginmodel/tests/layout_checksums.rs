// Checksums of the layout tables against the values dumped from the C++ reference.
// Generated; the encoder below must match the one that produced these numbers.
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::pluginlayout as pl;

struct Hash(u64);
impl Hash {
    fn new() -> Self { Hash(14695981039346656037) }
    fn put(&mut self, byte: u8) { self.0 ^= byte as u64; self.0 = self.0.wrapping_mul(1099511628211); }
    fn u64(&mut self, value: u64) { for i in 0..8 { self.put((value >> (8 * i)) as u8); } }
    fn i64(&mut self, value: i64) { self.u64(value as u64); }
    fn f32(&mut self, value: f32) { for i in 0..4 { self.put((value.to_bits() >> (8 * i)) as u8); } }
    fn string(&mut self, text: &str) { self.u64(text.len() as u64); for b in text.bytes() { self.put(b); } }
    fn opt(&mut self, text: Option<&'static str>) { self.put(text.is_some() as u8); if let Some(t) = text { self.string(t); } }
}

fn layout_hash(layout: &pl::Layout) -> u64 {
    let mut h = Hash::new();
    h.string(layout.fl); h.i64(layout.width as i64); h.i64(layout.height as i64);
    for list in [&layout.pages, &layout.menu_switches, &layout.edited_elsewhere] {
        h.u64(list.len() as u64); for text in list { h.string(text); }
    }
    h.u64(layout.items.len() as u64);
    for item in &layout.items {
        h.string(&format!("{:?}", item.type_));
        for value in [item.x, item.y, item.w, item.h] { h.f32(value); }
        for text in [item.param, item.label, item.options, item.display, item.when_param, item.when2_param, item.when3_param, item.idle_param, item.idle2_param, item.param2] { h.opt(text); }
        h.u64(item.values.len() as u64); for value in &item.values { h.f32(*value); }
        for value in [item.style as i64, item.page as i64, item.page_modulo as i64, item.page_stride as i64, item.steps as i64] { h.i64(value); }
        for value in [item.when_min, item.when_max, item.when2_min, item.when2_max, item.when3_min, item.when3_max, item.idle_min, item.idle_max, item.idle2_min, item.idle2_max] { h.f32(value); }
        for value in [item.colour as i64, item.columns as i64] { h.i64(value); }
    }
    h.0
}

#[test]
fn layout_checksums_match_the_cpp_dump() {
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Eq)), 0x517df2ad7c58acb2u64, "EffectKind::Eq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Compressor)), 0x8864c49397c4c021u64, "EffectKind::Compressor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Delay)), 0xcfbd04a4b2072716u64, "EffectKind::Delay");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Reverb)), 0x96a5c8e6909a42dcu64, "EffectKind::Reverb");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Plugin)), 0xb590c194cb71ee41u64, "EffectKind::Plugin");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Limiter)), 0x413ff6e09dc7abdfu64, "EffectKind::Limiter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Filter)), 0x5ee4339140adb18au64, "EffectKind::Filter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Distortion)), 0x19c7f22dbfb6dfbau64, "EffectKind::Distortion");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Chorus)), 0xea1692ecce613fccu64, "EffectKind::Chorus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::ParametricEq)), 0xaa2bc3556ef39407u64, "EffectKind::ParametricEq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Utility)), 0x36f9053ae957e732u64, "EffectKind::Utility");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::VolumeGate)), 0xd89245b9e69324f2u64, "EffectKind::VolumeGate");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PeakController)), 0xc1bc627b9f1ce45cu64, "EffectKind::PeakController");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PitchShift)), 0x612477dbcf08aeb4u64, "EffectKind::PitchShift");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FreqShift)), 0xb865c77f9f411d76u64, "EffectKind::FreqShift");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Parallel)), 0xb590c194cb71ee41u64, "EffectKind::Parallel");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Lofi)), 0xbc1d04edf79aa360u64, "EffectKind::Lofi");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Effector)), 0xf5bdb1f7a9c346c1u64, "EffectKind::Effector");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Crossover)), 0x4df7222db7dd627eu64, "EffectKind::Crossover");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::RhythmGain)), 0x76611d4aeb86575cu64, "EffectKind::RhythmGain");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::AutoPan)), 0xe557f120b1e5deccu64, "EffectKind::AutoPan");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Vocoder)), 0x1c3a5e1b684f32e4u64, "EffectKind::Vocoder");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PitchCorrect)), 0x03de3128074002acu64, "EffectKind::PitchCorrect");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Squeeze)), 0x4ed2426831fc118cu64, "EffectKind::Squeeze");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::VintagePhaser)), 0xffdbf925ca48eda9u64, "EffectKind::VintagePhaser");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Vocodex)), 0x28218b45ed177c08u64, "EffectKind::Vocodex");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Maximus)), 0x0e0427c8be6988adu64, "EffectKind::Maximus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityLimiter)), 0xc7bb4c30d7299155u64, "EffectKind::FruityLimiter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityCompressor)), 0x1b17ecb195d4e41fu64, "EffectKind::FruityCompressor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityWaveShaper)), 0xbd6d0ce9ffa2cb95u64, "EffectKind::FruityWaveShaper");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruitySoftClipper)), 0x2088c3de49e42d40u64, "EffectKind::FruitySoftClipper");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Reeverb2)), 0x50ceeee8b8635740u64, "EffectKind::Reeverb2");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Reeverb1)), 0x7cabd6c07ed3baf1u64, "EffectKind::Reeverb1");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityDelay2)), 0x75128fc8f2765a31u64, "EffectKind::FruityDelay2");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityDelay3)), 0x4d0f39b2bcdfa922u64, "EffectKind::FruityDelay3");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::StereoShaper)), 0x6afde734b2617531u64, "EffectKind::StereoShaper");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::StereoEnhancer)), 0xdc97e03185d2af93u64, "EffectKind::StereoEnhancer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::TransientProcessor)), 0x3d15c574f8925b7eu64, "EffectKind::TransientProcessor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Spreader)), 0x4211293dae5110e3u64, "EffectKind::Spreader");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityChorus)), 0x7ef9851d0678bdceu64, "EffectKind::FruityChorus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::HyperChorus)), 0xed7fc510cf4df1d8u64, "EffectKind::HyperChorus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::VintageChorus)), 0xaf992134dca2bb5fu64, "EffectKind::VintageChorus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityPanOMatic)), 0x731f0800fa4d1949u64, "EffectKind::FruityPanOMatic");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityBalance)), 0x29287e0b84c0f521u64, "EffectKind::FruityBalance");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityBloodOverdrive)), 0x4ff6515abb6ce0c3u64, "EffectKind::FruityBloodOverdrive");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::GrossBeat)), 0x72dcbc299aa91461u64, "EffectKind::GrossBeat");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityDelayBank)), 0xbe34777dfea0207fu64, "EffectKind::FruityDelayBank");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityMultiband)), 0x0ad8a43d120bfe45u64, "EffectKind::FruityMultiband");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFastDist)), 0x2e26311118e954e0u64, "EffectKind::FruityFastDist");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFlangus)), 0xa603dfb82735ed0cu64, "EffectKind::FruityFlangus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFlanger)), 0xa09b7d4efa4ef594u64, "EffectKind::FruityFlanger");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::LuxeVerb)), 0x87dd3353dbe7c2adu64, "EffectKind::LuxeVerb");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Convolver)), 0x822223ce78ddc23au64, "EffectKind::Convolver");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Equo)), 0x3434578ac5d1fad3u64, "EffectKind::Equo");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlPitchShifter)), 0x62f6bda588aee554u64, "EffectKind::FlPitchShifter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FrequencySplitter)), 0x994dbba571d7fdd6u64, "EffectKind::FrequencySplitter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFastLP)), 0x1aefb1c5a8ce82ecu64, "EffectKind::FruityFastLP");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFreeFilter)), 0xb98db428b6b6b18eu64, "EffectKind::FruityFreeFilter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityFilter)), 0xbf2bd5cafe0e30aau64, "EffectKind::FruityFilter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Hardcore)), 0xde3c05e8dd1766afu64, "EffectKind::Hardcore");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Distructor)), 0x01a732ef1561fe91u64, "EffectKind::Distructor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::MultibandDelay)), 0xf8b40f2c5800c45eu64, "EffectKind::MultibandDelay");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::LovePhilter)), 0x6518e28a0323d114u64, "EffectKind::LovePhilter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Newtone)), 0xc775ca3fd1775d70u64, "EffectKind::Newtone");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Newtime)), 0xc775ca3fd1775d70u64, "EffectKind::Newtime");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FacetEq)), 0x75626711899d3663u64, "EffectKind::FacetEq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::ApexLimiter)), 0xc9503ce090aad0d8u64, "EffectKind::ApexLimiter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::RidgeStrip)), 0xb39c2254eea3428eu64, "EffectKind::RidgeStrip");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::GlowLeveler)), 0x04d45039882aab36u64, "EffectKind::GlowLeveler");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::HushDeEsser)), 0xc8d904f15dd44387u64, "EffectKind::HushDeEsser");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Aether)), 0x50722a950ec3d283u64, "EffectKind::Aether");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Ember)), 0x6eac6e8537e7f1a7u64, "EffectKind::Ember");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::LynxTune)), 0xf88f3573ceff4875u64, "EffectKind::LynxTune");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityPhaser)), 0xa56219fbe9dde693u64, "EffectKind::FruityPhaser");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::EpochVerb)), 0xcf3d88d74a41653du64, "EffectKind::EpochVerb");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Atrium)), 0x286e13acc79e8f02u64, "EffectKind::Atrium");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FoilPlate)), 0x5a66bd14d9071eb3u64, "EffectKind::FoilPlate");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Nebula)), 0x68ad5e646845bd04u64, "EffectKind::Nebula");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Halo)), 0x275ef90decc521ccu64, "EffectKind::Halo");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Horizon)), 0x1a2d698ca9fbd00au64, "EffectKind::Horizon");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Echoform)), 0x08e25413c0566cf3u64, "EffectKind::Echoform");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::SpiralEcho)), 0x2c58b4a5f06ba38fu64, "EffectKind::SpiralEcho");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Orbit)), 0x77b086b66377dd83u64, "EffectKind::Orbit");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::LatticeMod)), 0xa93129719cf96b8bu64, "EffectKind::LatticeMod");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruitySend)), 0xba8915e176004478u64, "EffectKind::FruitySend");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::CrestCompressor)), 0x333e29e9a7abf909u64, "EffectKind::CrestCompressor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PrismMultiband)), 0x3d4e560662168fc5u64, "EffectKind::PrismMultiband");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::SentryGate)), 0x02eeb62c82a2329eu64, "EffectKind::SentryGate");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::QuellDenoiser)), 0xdd769d9ffc1e966fu64, "EffectKind::QuellDenoiser");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::GeminiDoubler)), 0xba4fdc39d1623968u64, "EffectKind::GeminiDoubler");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FormulaController)), 0x3ec42216bf2b9283u64, "EffectKind::FormulaController");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Patcher)), 0xb590c194cb71ee41u64, "EffectKind::Patcher");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::VoiceShift)), 0x1a89c82869bcb273u64, "EffectKind::VoiceShift");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Emphasizer)), 0x605938d1b2a2be85u64, "EffectKind::Emphasizer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlFrequencyShifter)), 0x5d96ef7827103ac5u64, "EffectKind::FlFrequencyShifter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlLowLifter)), 0xfe2e000f6cdf2323u64, "EffectKind::FlLowLifter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlPhaseInverter)), 0xcdcebd639a41d5ccu64, "EffectKind::FlPhaseInverter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlCenter)), 0x874c35b72ef40737u64, "EffectKind::FlCenter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlBassBoost)), 0xddd79c32f003a1fdu64, "EffectKind::FlBassBoost");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Fl7BandEq)), 0x8a9b77135197d2b0u64, "EffectKind::Fl7BandEq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlDelay1)), 0x7547790b639e28acu64, "EffectKind::FlDelay1");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::WaveCandy)), 0x2798d29f2e8f7f09u64, "EffectKind::WaveCandy");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Visualizer)), 0x3ac087d4942be6c1u64, "EffectKind::Visualizer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::XyController)), 0xe7416b7ab53fb555u64, "EffectKind::XyController");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::XyzController)), 0xf9906e3e0b044f47u64, "EffectKind::XyzController");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::ControlSurface)), 0x50f3eb62ad35aaabu64, "EffectKind::ControlSurface");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::HardwareInsert)), 0xc317e4a2da222358u64, "EffectKind::HardwareInsert");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FruityMute2)), 0x4ac0a6db8fa42e6bu64, "EffectKind::FruityMute2");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::BigClock)), 0x9b15bfe229023270u64, "EffectKind::BigClock");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Tuner)), 0xfff47912689dfb8cu64, "EffectKind::Tuner");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::HtmlNotebook)), 0xb590c194cb71ee41u64, "EffectKind::HtmlNotebook");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Scratcher)), 0xe657de04f0f094e3u64, "EffectKind::Scratcher");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Transmitter)), 0xeaf27641e9444411u64, "EffectKind::Transmitter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlEmphasis)), 0x13ce264d64718395u64, "EffectKind::FlEmphasis");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FlTransporter)), 0x65bf7890ea7e6612u64, "EffectKind::FlTransporter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::KilnChannel)), 0x78b18c394c6472a7u64, "EffectKind::KilnChannel");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::FretChannel)), 0x10babe36f9736633u64, "EffectKind::FretChannel");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::ShellChannel)), 0x093542d3e69189a3u64, "EffectKind::ShellChannel");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketDistortion)), 0x4ee22b33b68eb293u64, "EffectKind::PocketDistortion");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketLimiterClassic)), 0x0e85af1c4c5cdabbu64, "EffectKind::PocketLimiterClassic");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketLimiter)), 0xc83c48d5f76881e4u64, "EffectKind::PocketLimiter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketLeveller)), 0x15ca3fd272a9664bu64, "EffectKind::PocketLeveller");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketGate)), 0x13c68fa7e455b4b5u64, "EffectKind::PocketGate");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketTranceDelay)), 0xaa1985fbb1a8cbf6u64, "EffectKind::PocketTranceDelay");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketTapeDelay)), 0x4e3907ba700c8ca4u64, "EffectKind::PocketTapeDelay");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketMultiFx)), 0x71ddfcdcd3ffd099u64, "EffectKind::PocketMultiFx");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::StrikeShaper)), 0x57440ab8d993f500u64, "EffectKind::StrikeShaper");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketAutoduck)), 0xf91720ae0d295116u64, "EffectKind::PocketAutoduck");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketChorus)), 0xd0d3920ba7772170u64, "EffectKind::PocketChorus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketSpacer)), 0xcce894069e04a9deu64, "EffectKind::PocketSpacer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketStereoizer)), 0xd8701b29e03c27ffu64, "EffectKind::PocketStereoizer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketWowFlutter)), 0xf1f09bcf38a725e9u64, "EffectKind::PocketWowFlutter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketPhaser)), 0xccd207af9b507164u64, "EffectKind::PocketPhaser");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketFlanger)), 0x26c7041d102012fbu64, "EffectKind::PocketFlanger");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketTremolo)), 0x21205ea88b5f23f7u64, "EffectKind::PocketTremolo");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketWaveshaper)), 0xf368ac47fc74c3e9u64, "EffectKind::PocketWaveshaper");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketCompressor)), 0x15e59d0823e48c9au64, "EffectKind::PocketCompressor");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketSpreader)), 0xb3403a11fcce08fcu64, "EffectKind::PocketSpreader");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketComb)), 0x272335776ffc6dc5u64, "EffectKind::PocketComb");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketMultiband)), 0xf006d4d8f77af69eu64, "EffectKind::PocketMultiband");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketTapeStop)), 0x2822659fe5668864u64, "EffectKind::PocketTapeStop");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketEq)), 0x4b23697a2515b11bu64, "EffectKind::PocketEq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketGraphicEq)), 0x16a6756c8b2a6afbu64, "EffectKind::PocketGraphicEq");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketFilter)), 0x5dd35088a884eaf6u64, "EffectKind::PocketFilter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketReverbClassic)), 0x1959c49497a0b7c1u64, "EffectKind::PocketReverbClassic");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketReverb2)), 0x6dc134b9e1d04ebbu64, "EffectKind::PocketReverb2");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::PocketReverb)), 0x3df124c7615b0fdbu64, "EffectKind::PocketReverb");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::RackMixer)), 0xe36ae1ae37b79189u64, "EffectKind::RackMixer");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Edison)), 0x5d1b80f061a80cb3u64, "EffectKind::Edison");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::AnvilBus)), 0xd9a34540314589dfu64, "EffectKind::AnvilBus");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Corrode)), 0x3df85a868a31ecd7u64, "EffectKind::Corrode");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Soundboard)), 0x9a91a3d86514e20eu64, "EffectKind::Soundboard");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Platter)), 0x87e1fbe69b74f1dau64, "EffectKind::Platter");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Timeprism)), 0x32d415e27e5d501du64, "EffectKind::Timeprism");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Harmonia)), 0xe67a915b62798f31u64, "EffectKind::Harmonia");
    assert_eq!(layout_hash(&pl::layout_for(EffectKind::Diptych)), 0x371762afdcb52ad7u64, "EffectKind::Diptych");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Kick).unwrap()), 0x337f892eb261f8aeu64, "InstrumentKind::Kick");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Snare).unwrap()), 0x4d3a58bd37e6de89u64, "InstrumentKind::Snare");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Hat).unwrap()), 0xb2822ba27434f4eau64, "InstrumentKind::Hat");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Clap).unwrap()), 0xb7e8313ba1682520u64, "InstrumentKind::Clap");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Sakura).unwrap()), 0xfdae1f1ca87b3b63u64, "InstrumentKind::Sakura");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Drumpad).unwrap()), 0x69d16e4ad142cf4cu64, "InstrumentKind::Drumpad");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Boobass).unwrap()), 0xe4a58cc1b4c95037u64, "InstrumentKind::Boobass");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Drumsynth).unwrap()), 0xbce56c085dc34f9au64, "InstrumentKind::Drumsynth");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Harmless).unwrap()), 0x399b7d74acf9d531u64, "InstrumentKind::Harmless");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Sytrus).unwrap()), 0xf169d885d8c4a14cu64, "InstrumentKind::Sytrus");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Harmor).unwrap()), 0x5b9bed82dcd918d4u64, "InstrumentKind::Harmor");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Gms).unwrap()), 0x1355054d7fd55c00u64, "InstrumentKind::Gms");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Morphine).unwrap()), 0xc09104fa32d8200fu64, "InstrumentKind::Morphine");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Ogun).unwrap()), 0x9ebce701be7989a2u64, "InstrumentKind::Ogun");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Minisynth).unwrap()), 0x15ae6a8fa685db9bu64, "InstrumentKind::Minisynth");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Dx10).unwrap()), 0xc92629153899225au64, "InstrumentKind::Dx10");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Kepler).unwrap()), 0x383ab00e4d1f1730u64, "InstrumentKind::Kepler");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Poizone).unwrap()), 0xc3945c731a0339c4u64, "InstrumentKind::Poizone");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Fruitkick).unwrap()), 0x66a91bc5301274ddu64, "InstrumentKind::Fruitkick");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Bassdrum).unwrap()), 0x57f2bec4c6eef74cu64, "InstrumentKind::Bassdrum");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Toxic).unwrap()), 0x984eef135a2ee009u64, "InstrumentKind::Toxic");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Threeosc).unwrap()), 0xec0284db368e0d2du64, "InstrumentKind::Threeosc");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Autogun).unwrap()), 0xc42ae43899c65e65u64, "InstrumentKind::Autogun");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Transistorbass).unwrap()), 0x069d17a3bdb7efa0u64, "InstrumentKind::Transistorbass");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Simsynth).unwrap()), 0xd5f1d471f44f2590u64, "InstrumentKind::Simsynth");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Wasp).unwrap()), 0xcedc06a5db57861du64, "InstrumentKind::Wasp");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Plucked).unwrap()), 0x4f989b8cfd6366d9u64, "InstrumentKind::Plucked");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Beepmap).unwrap()), 0x43e797ad628744fau64, "InstrumentKind::Beepmap");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Sawer).unwrap()), 0x4ebfa26b5ae403f5u64, "InstrumentKind::Sawer");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Flkeys).unwrap()), 0x99055dbc37750de1u64, "InstrumentKind::Flkeys");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Granulizer).unwrap()), 0x76ef3e058637f966u64, "InstrumentKind::Granulizer");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Drumaxx).unwrap()), 0xa408d1c7d082a11fu64, "InstrumentKind::Drumaxx");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::Slayer).unwrap()), 0x6b0209cfa7e8d89au64, "InstrumentKind::Slayer");
    assert_eq!(layout_hash(&pl::instrument_layout(InstrumentKind::KeplerExo).unwrap()), 0xf780bcb0ad015a84u64, "InstrumentKind::KeplerExo");
    assert_eq!(layout_hash(&pl::transistor_bass_flm_layout()), 0x41822eaa196b9d01u64, "transistor bass flm");
    assert_eq!(layout_hash(&pl::soundgoodizer_layout()), 0x5158df989c6e1e86u64, "soundgoodizer");
}
