//! Port of `src/core/ToolsGuideCatalog.h` (round 190vg): the built-in plugins' categories and
//! one-line descriptions for the Tools guide.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
}

pub const CATEGORIES: [Category; 14] = [
    Category { id: "synth", name: "Synths" },
    Category { id: "drums", name: "Drums" },
    Category { id: "sampler", name: "Samplers" },
    Category { id: "eq", name: "EQ and filters" },
    Category { id: "dynamics", name: "Dynamics" },
    Category { id: "reverb", name: "Reverb" },
    Category { id: "delay", name: "Delay" },
    Category { id: "modulation", name: "Modulation" },
    Category { id: "distortion", name: "Distortion" },
    Category { id: "pitch", name: "Pitch and voice" },
    Category { id: "stereo", name: "Stereo and utility" },
    Category { id: "controller", name: "Controllers" },
    Category { id: "visual", name: "Meters and visuals" },
    Category { id: "routing", name: "Routing" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub what: &'static str,
}

pub const PLUGINS: [Plugin; 206] = [
    Plugin { id: "fx-aether", name: "Aether", category: "eq", what: "Adds air to the top of a sound with two amounts, mid air and high air, plus an exciter. An arc meter shows the output peak." },
    Plugin { id: "fx-apex-limiter", name: "Apex Limiter", category: "dynamics", what: "Mastering limiter with look-ahead, a true-peak ceiling, selectable styles, an optional levelling stage, oversampling, dither and a loudness meter, shown over a scrolling level display." },
    Plugin { id: "fx-atrium", name: "Atrium", category: "reverb", what: "Room and chamber reverb with separate early and late sections, bass and high decay multipliers, and twelve room types." },
    Plugin { id: "fx-audio-effect-rack", name: "Audio Effect Rack", category: "routing", what: "Ableton Live-style rack in a mixer slot. Parallel chains of effects share the input and are summed, with chain-select zones, chain volume and pan, and 16 macros." },
    Plugin { id: "fx-auto-pan", name: "Auto-pan", category: "modulation", what: "Moves a sound between left and right from a tempo-synced LFO or a step pattern. It can also output only a control signal." },
    Plugin { id: "fx-chorus", name: "Chorus", category: "modulation", what: "Simple chorus with rate, depth, feedback and mix, and a display of the two modulation waves for the left and right channels." },
    Plugin { id: "fx-compressor", name: "Compressor", category: "dynamics", what: "Compressor with threshold, ratio, attack, release, make-up gain and mix. It has a Classic voicing with a clean or FET law, a Vintage voicing and a switchable limiter." },
    Plugin { id: "fx-control-surface", name: "Control Surface", category: "controller", what: "A panel you build from knobs, sliders, buttons, check boxes and XY pads. Each control is an output that other parameters can be linked to." },
    Plugin { id: "fx-crest-compressor", name: "Crest Compressor", category: "dynamics", what: "Style compressor with eleven styles, knee, range, look-ahead, a three-band side-chain EQ, character, oversampling and a live gain-reduction graph." },
    Plugin { id: "fx-crossover", name: "Crossover", category: "eq", what: "A high-pass and a low-pass filter in one effect, each with its own cutoff and slope in decibels per octave, and a response display." },
    Plugin { id: "fx-delay", name: "Delay", category: "delay", what: "Simple echo with time, feedback, damping, mix and a ping-pong switch. Time can follow the song tempo, and the display shows the repeats." },
    Plugin { id: "fx-diptych", name: "Diptych", category: "modulation", what: "Stereo dimension chorus: two modelled bucket-brigade delay lines swept in opposite directions by one LFO, with a compander on each line, modes 1 to 4 and their combinations, a balanced input drive and compander meters." },
    Plugin { id: "fx-distortion", name: "Distortion", category: "distortion", what: "Drive-based distortion with tone, mix and output level, and a graph of the input to output curve." },
    Plugin { id: "fx-distructor", name: "Distructor", category: "distortion", what: "Chain of up to four modules, distortion, filter, chorus or amp and cabinet, each with in, mix and out controls, followed by a soft clipper." },
    Plugin { id: "fx-echoform", name: "Echoform", category: "delay", what: "Multi-mode echo with tape, bucket brigade, analog, digital, shifter, pitch and reverse characters, tempo sync, wow and flutter, and feedback past 100 percent." },
    Plugin { id: "fx-edison", name: "Edison", category: "sampler", what: "Audio editor in a mixer slot, as in FL Studio: it records the slot's input, passes it on and can play its audio back in time with the song. Its window is the LYNX SHARE audio editor." },
    Plugin { id: "fx-effector", name: "Effector", category: "modulation", what: "Twelve effect types on one XY pad, each with two parameters, an LFO that follows the song tempo, and input and output gain." },
    Plugin { id: "fx-ember-saturator", name: "Ember Saturator", category: "distortion", what: "Saturator with tube, tape, transistor and fuzz styles, tone tilt, auto gain and oversampling, which can split the signal into up to four bands with their own style and drive." },
    Plugin { id: "fx-emphasis", name: "Emphasis", category: "dynamics", what: "Limiter-style dynamics effect with an emphasis amount, ceiling, envelope and hardness controls, true peak and mid/side modes, oversampling and a level-matching option." },
    Plugin { id: "fx-emphasizer", name: "Emphasizer", category: "dynamics", what: "Effect with input gain, an emphasis amount, output level, soft clipping and level matching, and a 2 ms look-ahead that is reported for delay compensation." },
    Plugin { id: "fx-epoch-verb", name: "Epoch Verb", category: "reverb", what: "Reverb with 22 algorithms covering halls, plates, rooms, chorused and random spaces and gated tails, in three colours of converter character." },
    Plugin { id: "fx-eq", name: "EQ", category: "eq", what: "Simple three-band equaliser with low and high bands, a mid band with adjustable frequency, an output level and a live curve display." },
    Plugin { id: "fx-equo", name: "EQUO", category: "eq", what: "Graphic equaliser with 31 third-octave bands and eight banks, with band shift, mix and morph, per-band volume, pan and send." },
    Plugin { id: "fx-facet-eq", name: "Facet EQ", category: "eq", what: "Eight-band equaliser with bells, shelves, notches and cuts up to 96 dB per octave, a spectrum display, dynamic bands and tone matching against another track." },
    Plugin { id: "fx-filter", name: "Filter", category: "eq", what: "State-variable filter with low-pass, high-pass and band-pass modes at 12 dB per octave, with cutoff, resonance, mix and a live response curve." },
    Plugin { id: "fx-foil-plate", name: "Foil Plate", category: "reverb", what: "Bright plate reverb that speaks at once, with a frequency-dependent decay, twelve plate types, low and high EQ shelves and modulation." },
    Plugin { id: "fx-formula-controller", name: "Formula Controller", category: "controller", what: "Controller that outputs a value from 0 to 1 calculated by a formula of three knobs and the song position, to link to any parameter." },
    Plugin { id: "fx-frequency-shifter", name: "Frequency Shifter", category: "pitch", what: "Moves every frequency of the signal by a fixed amount of hertz in shifter, high quality shifter or ring modulator mode, with feedback and stereo phase controls." },
    Plugin { id: "fx-frequency-shifter-2", name: "Frequency shifter", category: "pitch", what: "Simple frequency shifter that moves all frequencies up or down by a number of hertz, with mix and stereo controls and a spectrum display." },
    Plugin { id: "fx-frequency-splitter", name: "Frequency Splitter", category: "stereo", what: "Splits the signal into two or three frequency bands with crossover slopes from 6 to 96 dB per octave and sends each band to its own insert." },
    Plugin { id: "fx-fret-channel", name: "Fret Channel", category: "stereo", what: "Channel strip for guitar and bass with phase correction, a three-band equaliser with filters, a compressor and a drive section with guitar and bass amp models." },
    Plugin { id: "fx-fruity-7-band-eq", name: "Fruity 7 Band EQ", category: "eq", what: "Seven fixed-frequency bands with one gain fader each: a low shelf, five peaking bands and a high shelf, for quick tone shaping on a mixer insert." },
    Plugin { id: "fx-fruity-balance", name: "Fruity Balance", category: "stereo", what: "A simple stereo balance control with a volume knob and level meters, for shifting a signal between left and right or trimming its level." },
    Plugin { id: "fx-fruity-bass-boost", name: "Fruity Bass Boost", category: "eq", what: "Adds low frequencies with a resonant low-pass whose output is mixed back into the dry signal. Two controls: frequency and amount." },
    Plugin { id: "fx-fruity-big-clock", name: "Fruity Big Clock", category: "visual", what: "A silent display that shows the song position in large digits. It does not process audio and offers three time formats." },
    Plugin { id: "fx-fruity-blood-overdrive", name: "Fruity Blood Overdrive", category: "distortion", what: "An overdrive with a pre filter, a colour control, a large pre-amp knob with an x100 switch, and a post filter and gain." },
    Plugin { id: "fx-fruity-center", name: "Fruity Center", category: "eq", what: "Removes DC offset with a two-pole high-pass filter. A single On and Off switch, for cleaning a signal before further processing." },
    Plugin { id: "fx-fruity-chorus", name: "Fruity Chorus", category: "modulation", what: "A chorus with three LFOs, each with its own frequency and waveform, plus stereo spread and a crossover that decides which part is chorused." },
    Plugin { id: "fx-fruity-compressor", name: "Fruity Compressor", category: "dynamics", what: "A compressor with threshold, ratio, gain, attack, release and a hard or soft type, and support for a sidechain input." },
    Plugin { id: "fx-fruity-convolver", name: "Fruity Convolver", category: "reverb", what: "A convolution effect that applies an impulse response to the signal, with dry and wet levels, stereo separation, delay, stretch and an EQ curve." },
    Plugin { id: "fx-fruity-delay-2", name: "Fruity Delay 2", category: "delay", what: "A feedback delay with input pan and volume, dry level, time and stereo offset, plus a feedback section with three modes and a cutoff." },
    Plugin { id: "fx-fruity-delay-3", name: "Fruity Delay 3", category: "delay", what: "A stereo delay with tempo sync, modulation, diffusion, a filtered feedback path and feedback distortion with sample rate and bit reduction." },
    Plugin { id: "fx-fruity-delay-bank", name: "Fruity Delay Bank", category: "delay", what: "A bank of up to eight delay lines with per-line input, filter, feedback, grain and output sections, plus global dry, wet, input and feedback levels." },
    Plugin { id: "fx-fruity-delay", name: "Fruity Delay", category: "delay", what: "The original simple delay: a sixteenth-note delay line with input, feedback and cutoff, a tempo setting, a step count and three stereo modes." },
    Plugin { id: "fx-fruity-fast-dist", name: "Fruity Fast Dist", category: "distortion", what: "A quick distortion with pre-amp, threshold, mix and post gain, two types (A and B) and a transfer curve display." },
    Plugin { id: "fx-fruity-fast-lp", name: "Fruity Fast LP", category: "eq", what: "A resonant low-pass filter with just two controls, cutoff and resonance. Cheap to run and handy for darkening a track or sweeping a filter." },
    Plugin { id: "fx-fruity-filter", name: "Fruity Filter", category: "eq", what: "A state-variable filter with separate low-pass, band-pass and high-pass levels that you can mix freely, plus resonance and an optional second pass." },
    Plugin { id: "fx-fruity-flanger", name: "Fruity Flanger", category: "modulation", what: "A tape-style flanger with an LFO-swept delay line, damped feedback, phase offset between the sides and separate dry and wet levels." },
    Plugin { id: "fx-fruity-flangus", name: "Fruity Flangus", category: "modulation", what: "A multi-voice flanger and chorus hybrid with adjustable voice order, depth, speed and delay, plus spread and cross controls for the stereo image." },
    Plugin { id: "fx-fruity-free-filter", name: "Fruity Free Filter", category: "eq", what: "A single filter with seven types: low pass, band pass, high pass, notch, low shelf, peaking and high shelf. Frequency, Q and gain are adjustable." },
    Plugin { id: "fx-fruity-html-notebook", name: "Fruity HTML NoteBook", category: "visual", what: "A notepad for the project that shows a page from a local HTML file or a web address. The sound passes through unchanged." },
    Plugin { id: "fx-fruity-limiter", name: "Fruity Limiter", category: "dynamics", what: "A limiter, compressor and noise gate in one effect, with gain, saturation, ceiling, envelope curves and a sidechain-capable compression section." },
    Plugin { id: "fx-fruity-love-philter", name: "Fruity Love Philter", category: "eq", what: "A multi-unit filter and shaper with eight chainable units, envelopes, LFOs and an envelope follower for animated filtering." },
    Plugin { id: "fx-fruity-multiband-compressor", name: "Fruity Multiband Compressor", category: "dynamics", what: "A three-band compressor with adjustable crossovers, separate threshold, ratio, attack, release, knee and gain per band, and an optional linear-phase mode." },
    Plugin { id: "fx-fruity-mute-2", name: "Fruity Mute 2", category: "stereo", what: "A mute switch for a mixer insert slot that silences the left side, the right side or both. Useful as an automatable on and off for a signal." },
    Plugin { id: "fx-fruity-panomatic", name: "Fruity PanOMatic", category: "stereo", what: "A pan and volume control with a built-in LFO that can modulate either one, for auto-panning and tremolo-style movement." },
    Plugin { id: "fx-fruity-phase-inverter", name: "Fruity Phase Inverter", category: "stereo", what: "Flips the polarity of the signal. In its default state only the right side is inverted." },
    Plugin { id: "fx-fruity-phaser", name: "Fruity Phaser", category: "modulation", what: "A phaser with a variable number of stages, sweep range and speed, stereo phase offset, feedback and a dry and wet mix." },
    Plugin { id: "fx-fruity-scratcher", name: "Fruity Scratcher", category: "sampler", what: "A turntable that plays a loaded sample on a platter you can spin, hold and scratch. Its sound is added to the signal passing through." },
    Plugin { id: "fx-fruity-send", name: "Fruity Send", category: "routing", what: "Sends the signal at its place in an effect chain to another mixer insert, with its own volume, pan and dry level." },
    Plugin { id: "fx-fruity-soft-clipper", name: "Fruity Soft Clipper", category: "distortion", what: "Soft clipper with a threshold and a post gain, showing its transfer curve. Rounds off peaks that pass the threshold." },
    Plugin { id: "fx-fruity-waveshaper", name: "Fruity WaveShaper", category: "distortion", what: "Draws a transfer curve that reshapes every sample, with pre amp, mix and post gain. Used for distortion, folding and custom saturation." },
    Plugin { id: "fx-gemini-doubler", name: "Gemini Doubler", category: "modulation", what: "Two-voice vocal doubler. Each voice has its own delay, detune, pitch drift, pan, gain and feedback, plus an octave-down switch and voice shelves." },
    Plugin { id: "fx-glow-leveler", name: "Glow Leveler", category: "dynamics", what: "Optical leveler built on an electro-optical cell model, with peak reduction, gain, compress or limit mode, a VU meter and mix control." },
    Plugin { id: "fx-gross-beat", name: "Gross Beat", category: "modulation", what: "Time and volume slicing effect with 36 time and 36 volume slots for stutters, gates, tape stops and reverses." },
    Plugin { id: "fx-halo", name: "Halo", category: "reverb", what: "Shimmer reverb with a pitch shifter of plus or minus 12 semitones inside the decay, one or two voices, and tone and modulation controls." },
    Plugin { id: "fx-hardcore", name: "Hardcore", category: "distortion", what: "Guitar pedalboard of five boxes holding 11 pedal types, plus cabinet convolution and an 8-band EQ. Needs files from your own FL Studio installation." },
    Plugin { id: "fx-hardware-insert", name: "Hardware Insert", category: "routing", what: "Sends audio out of an output on your audio device to outboard gear and brings the return back in, with level, invert and dry/wet controls." },
    Plugin { id: "fx-horizon", name: "Horizon", category: "reverb", what: "Echo into or after a reverb. Tape, analog, digital, reverse and octave echoes feed eight reverb modes, with modulation and EQ." },
    Plugin { id: "fx-hush-de-esser", name: "Hush De-esser", category: "dynamics", what: "Split-band or wideband de-esser with band or high-pass detection, a listen mode and 2 ms lookahead, shown over a live waveform." },
    Plugin { id: "fx-hyper-chorus", name: "Hyper Chorus", category: "modulation", what: "Dense chorus with two four-voice cores, movement panning, filters and a high-pass cross-fade, built from FL Studio's saved controls." },
    Plugin { id: "fx-kiln-channel", name: "Kiln Channel", category: "distortion", what: "Single console channel strip with six console models, drive, input and output trims, noise reduction and a group bypass shared across channels." },
    Plugin { id: "fx-lattice-mod", name: "Lattice Mod", category: "delay", what: "Multitap modulated delay with 1 to 16 taps, detune and vibrato, rotating stereo feedback, diffusion and drive, in six tabbed pages." },
    Plugin { id: "fx-limiter", name: "Limiter", category: "dynamics", what: "Simple output limiter with a gain knob, a ceiling and a release time. A transfer display shows how the level is being shaped." },
    Plugin { id: "fx-lo-fi", name: "Lo-fi", category: "distortion", what: "Sample rate and bit depth reducer with a dry and wet mix. Use it for crunchy, grainy or retro digital sounds." },
    Plugin { id: "fx-low-lifter", name: "Low Lifter", category: "eq", what: "Generates harmonics of the low end of a sound and shows them in a display. It has a look-ahead limiter, a diffuser and a low cut." },
    Plugin { id: "fx-luxeverb", name: "LuxeVerb", category: "reverb", what: "Large reverb with decay, size, diffusion, a feedback or feedforward pitch shifter, an output peak filter and a side-chain controlled envelope." },
    Plugin { id: "fx-lynx-tune", name: "LYNX Tune", category: "pitch", what: "Real-time vocal pitch corrector with key and scale selection, adjustable retune speed, formant control, a breathiness knob and MIDI target notes." },
    Plugin { id: "fx-maximus", name: "Maximus", category: "dynamics", what: "Three-band compressor, limiter and saturator for mastering, with a master section, adjustable crossovers and a low cut." },
    Plugin { id: "fx-multiband-delay", name: "Multiband Delay", category: "delay", what: "Splits the sound into 16 bands, each with its own delay, volume and pan, with eight switchable banks and a morph control." },
    Plugin { id: "fx-nebula", name: "Nebula", category: "reverb", what: "Delay and reverb networks with free or tempo-synced delay time, feedback, density, warp and 22 network shapes to choose from." },
    Plugin { id: "fx-newtime", name: "Newtime", category: "pitch", what: "Time editor for a sample using warp markers. In a song it passes audio through, and plays the warped sample when set to follow the host." },
    Plugin { id: "fx-newtone", name: "Newtone", category: "pitch", what: "Pitch editor for a sung or played sample. It finds the notes so you can move, cut and reshape them, and plays the edit with the song." },
    Plugin { id: "fx-orbit", name: "Orbit", category: "modulation", what: "Modulation machine with barber-pole and through-zero flangers, choruses, a doubler, an ensemble and a symphonic mode, controlled by five knobs." },
    Plugin { id: "fx-parametric-eq", name: "Parametric EQ", category: "eq", what: "Seven-band parametric equaliser with a draggable frequency response and a linear-phase mode, used for tone shaping on any insert." },
    Plugin { id: "fx-patcher", name: "Patcher", category: "routing", what: "Node graph that holds plugins and cables inside one insert, with side-chain, extra outputs and a control surface you can build." },
    Plugin { id: "fx-peak-controller", name: "Peak Controller", category: "controller", what: "Follows the level of the audio and an LFO and turns them into control values that can move other plugin parameters." },
    Plugin { id: "fx-pitch-correction", name: "Pitch correction", category: "pitch", what: "Real-time pitch corrector for a single voice or line. Notes you leave lit on the keyboard strip pull the sung pitch towards them, with a speed control." },
    Plugin { id: "fx-pitch-shift", name: "Pitch shift", category: "pitch", what: "Simple pitch shifter with semitone and cent controls, a grain size and a dry and wet mix. Used to transpose a track or add a detuned copy." },
    Plugin { id: "fx-pitch-shifter", name: "Pitch Shifter", category: "pitch", what: "Pitch and formant shifter with voice and music modes, a delay with feedback and pitch analysis settings. It runs the engines of the FL Studio original." },
    Plugin { id: "fx-pocket-autoduck", name: "Pocket Autoduck", category: "dynamics", what: "Ducks the volume on every beat of the song, with depth, attack, hold, length, shift and six recovery shapes. No sidechain input is needed. Rebuilt from FL Studio Mobile's Autoduck." },
    Plugin { id: "fx-pocket-chorus", name: "Pocket Chorus", category: "modulation", what: "Chorus with two modulated voices, rate, depth, stereo spread and mix. Rebuilt from FL Studio Mobile's Chorus." },
    Plugin { id: "fx-pocket-comb-filter", name: "Pocket Comb Filter", category: "eq", what: "Comb filter with feedback that is tuned by hand, to the lowest held key, or to the pitch it detects in the input. Rebuilt from FL Studio Mobile's Comb Filter." },
    Plugin { id: "fx-pocket-compressor", name: "Pocket Compressor", category: "dynamics", what: "Peak compressor with threshold, ratio up to infinity, attack, hold, release, auto gain, an output level and a detector input gain. Rebuilt from FL Studio Mobile's Compressor." },
    Plugin { id: "fx-pocket-distortion", name: "Pocket Distortion", category: "distortion", what: "Distortion with four curves, drive, bias, a left and right drive balance, a sample-and-hold crusher and an output gain. Rebuilt from FL Studio Mobile's Distortion." },
    Plugin { id: "fx-pocket-eq", name: "Pocket EQ", category: "eq", what: "Four-band equalizer with a low shelf, peak or high shelf per band, a bandwidth in octaves and a choice of channel per band. Rebuilt from FL Studio Mobile's Equalizer." },
    Plugin { id: "fx-pocket-filter", name: "Pocket Filter", category: "eq", what: "Low-pass, band-pass or high-pass filter with a frequency, a Q and a slope of 24, 48 or 96 dB per octave. Rebuilt from FL Studio Mobile's Filter." },
    Plugin { id: "fx-pocket-flanger", name: "Pocket Flanger", category: "modulation", what: "Flanger built on a short tape loop of up to 5 ms, with an LFO, feedback, a stereo phase offset and polarity switches for feedback and wet. Rebuilt from FL Studio Mobile's Flanger." },
    Plugin { id: "fx-pocket-gate", name: "Pocket Gate", category: "dynamics", what: "Noise gate with threshold, asymmetry, attack, hold and release with curve controls, and a mix control that can invert the gate. Rebuilt from FL Studio Mobile's Gate." },
    Plugin { id: "fx-pocket-graphic-eq", name: "Pocket Graphic EQ", category: "eq", what: "Eight-band graphic equalizer from 80 Hz to 12 kHz, one octave per band. Rebuilt from FL Studio Mobile's Graphic EQ." },
    Plugin { id: "fx-pocket-leveller", name: "Pocket Leveller", category: "dynamics", what: "Gain and pan trim with a level meter and a dB scale. Rebuilt from FL Studio Mobile's Leveller." },
    Plugin { id: "fx-pocket-limiter-classic", name: "Pocket Limiter Classic", category: "dynamics", what: "Peak limiter with threshold, release time and output gain and no look-ahead. Rebuilt from FL Studio Mobile's Limiter (legacy)." },
    Plugin { id: "fx-pocket-limiter", name: "Pocket Limiter", category: "dynamics", what: "Look-ahead peak limiter with input gain, threshold, release and output gain, and a trace of the gain reduction. Rebuilt from FL Studio Mobile's Limiter." },
    Plugin { id: "fx-pocket-multiband-compressor", name: "Pocket Multiband Compressor", category: "dynamics", what: "Three-band compressor with two crossovers, and per band an input gain, threshold, ratio, attack, release, output gain, On, Bypass or Mute, and a stereo width. Rebuilt from FL Studio Mobile's Multiband Compressor." },
    Plugin { id: "fx-pocket-multifx", name: "Pocket MultiFX", category: "modulation", what: "Eight effects on one X/Y pad: delay, reverb, low-pass and high-pass filter, flanger, phaser, panner and a vowel filter, with a tempo-locked LFO. Rebuilt from FL Studio Mobile's MultiFX." },
    Plugin { id: "fx-pocket-phaser", name: "Pocket Phaser", category: "modulation", what: "Six-stage phaser with feedback, a centre frequency, a tempo-synced or free LFO with three shapes, and a stereo phase offset. Rebuilt from FL Studio Mobile's Phaser." },
    Plugin { id: "fx-pocket-reverb", name: "Pocket Reverb", category: "reverb", what: "Plate reverb with one Mix knob that blends dry and wet, decay, damping, room size, predelay, width, low and high cuts, early reflections, modulation and a pan for the reverb. Rebuilt from FL Studio Mobile's Reverb." },
    Plugin { id: "fx-pocket-reverb-2", name: "Pocket Reverb 2", category: "reverb", what: "Plate reverb with size, decay, damping, low and high cuts, dry, early reflection and wet levels, a predelay of up to 1000 ms that can follow the tempo, a side input, separation and a wet pan. Rebuilt from FL Studio Mobile's Reverb 2." },
    Plugin { id: "fx-pocket-reverb-classic", name: "Pocket Reverb Classic", category: "reverb", what: "Plate reverb with decay, room size, predelay, damping, low and high cuts, a bass multiplier, modulation, and input, early reflection, dry and wet levels in dB with a mute switch each. Rebuilt from FL Studio Mobile's Reverb (legacy)." },
    Plugin { id: "fx-pocket-spacer", name: "Pocket Spacer", category: "stereo", what: "Stereo tool with a left/right delay, pan, separation, a mid/side delay, polarity switches for each pair and three stereo modes. Rebuilt from FL Studio Mobile's Spacer." },
    Plugin { id: "fx-pocket-spreader", name: "Pocket Spreader", category: "stereo", what: "Stereo widener that delays a side signal and adds it back, with width, separation, a low frequency bypass and a mono bass amount. Rebuilt from FL Studio Mobile's Spreader." },
    Plugin { id: "fx-pocket-stereoizer", name: "Pocket Stereoizer", category: "stereo", what: "Makes a stereo image from the mono sum with a filtered short delay, plus a left/right delay and a pan. Rebuilt from FL Studio Mobile's Stereoizer." },
    Plugin { id: "fx-pocket-tape-delay", name: "Pocket Tape Delay", category: "delay", what: "Tape-style delay with time, feedback, a left and right time offset and mix. Changing the time bends the pitch of the echoes. Rebuilt from FL Studio Mobile's Tape Delay." },
    Plugin { id: "fx-pocket-tape-stop", name: "Pocket Tape Stop", category: "delay", what: "Slows the sound down to a stop like a tape machine and speeds it up again, with free or tempo-synced stop and start times, a Play switch and a curve for the speed. Rebuilt from FL Studio Mobile's Tape Stop." },
    Plugin { id: "fx-pocket-trance-delay", name: "Pocket Trance Delay", category: "delay", what: "Tempo-synced delay with five beat lengths, Stereo, Ping-Pong and Mirror modes, feedback, a low-pass or high-pass filter in the loop and a mix control. Rebuilt from FL Studio Mobile's Trance Delay." },
    Plugin { id: "fx-pocket-tremolo", name: "Pocket Tremolo", category: "modulation", what: "Tremolo and auto-pan with a free or tempo-synced rate, minimum and maximum gain, a stereo offset and four controls for the wave shape. Rebuilt from FL Studio Mobile's Tremolo." },
    Plugin { id: "fx-pocket-waveshaper", name: "Pocket Waveshaper", category: "distortion", what: "Waveshaping distortion with seven curves, X and Y shape controls, an LFO, input filters, a three-band tone section, auto-gain and mix. Rebuilt from FL Studio Mobile's Waveshaper." },
    Plugin { id: "fx-pocket-wow-flutter", name: "Pocket Wow & Flutter", category: "modulation", what: "Tape-style pitch wobble from a modulated delay: a slow wow, a fast flutter and a random change of the wow rate, free or tempo synced. Rebuilt from FL Studio Mobile's Wow & Flutter." },
    Plugin { id: "fx-prism-multiband", name: "Prism Multiband", category: "dynamics", what: "Four-band dynamics processor. Each band can compress or expand, downward or upward, with its own attack, release, knee and level, drawn over a spectrum." },
    Plugin { id: "fx-quell-denoiser", name: "Quell Denoiser", category: "dynamics", what: "One-knob noise suppressor with six bands, each with a downward expander that follows the Amount control. Listen plays back what is being removed." },
    Plugin { id: "fx-reeverb-2", name: "Reeverb 2", category: "reverb", what: "Algorithmic reverb with room size, diffusion, decay, damping, early reflections and modulation. It runs the engine of the FL Studio original." },
    Plugin { id: "fx-reeverb", name: "Reeverb", category: "reverb", what: "Compact reverb with low and high cut, pre-delay, room size, diffusion, colour, decay and damping. It runs the engine of the FL Studio original." },
    Plugin { id: "fx-reverb", name: "Reverb", category: "reverb", what: "LYNX SHARE's own reverb with room size, damping, width, pre-delay, low and high cut, and separate dry and wet levels, plus a decay curve display." },
    Plugin { id: "fx-rhythmic-envelope", name: "Rhythmic envelope", category: "modulation", what: "Gain envelope drawn as up to twelve points over a looped length in beats and locked to the song. It gives rhythmic pumping or gating." },
    Plugin { id: "fx-ridge-strip", name: "Ridge Strip", category: "eq", what: "Console-style channel strip with high and low pass filters, a four-band equaliser with two curve families, a compressor and a gate or expander." },
    Plugin { id: "fx-sentry-gate", name: "Sentry Gate", category: "dynamics", what: "Gate and expander with Classic, Clean, Vocal, Guitar and Upward styles, plus hold, knee, look-ahead and side-chain filters, drawn over a level display." },
    Plugin { id: "fx-shell-channel", name: "Shell Channel", category: "dynamics", what: "Drum channel strip with a gate, a transient shaper, low and high frequency enhancers and a listen-mic compressor, in an order you can rearrange." },
    Plugin { id: "fx-spiral-echo", name: "Spiral Echo", category: "delay", what: "Frequency-shifting echo. Every repeat moves by the shift amount, in opposite directions on the left and right in stereo, with filters in the feedback loop." },
    Plugin { id: "fx-spreader", name: "Spreader", category: "stereo", what: "Stereo widener with spread and separation controls, a low frequency bypass and a mono switch, with a picture of the stereo image." },
    Plugin { id: "fx-squeeze", name: "Squeeze", category: "distortion", what: "Coarsens the signal in steps, with an optional filter, a dry/wet mix and an output volume. Used for bit-crush style grit." },
    Plugin { id: "fx-stereo-enhancer", name: "Stereo Enhancer", category: "stereo", what: "Pan, volume, stereo separation and phase offset in one small effect, with an option to invert. Used to widen or narrow a stereo signal." },
    Plugin { id: "fx-stereo-shaper", name: "Stereo Shaper", category: "stereo", what: "A stereo matrix that sets how much of each input side reaches left and right, with delay and phase between the channels." },
    Plugin { id: "fx-strike-shaper", name: "Strike Shaper", category: "dynamics", what: "Level-independent transient designer. Attack and Sustain knobs shape hits and tails without a threshold, with output gain, parallel mix, a soft-clip guard and a detector high-pass." },
    Plugin { id: "fx-transient-processor", name: "Transient Processor", category: "dynamics", what: "Shapes the attack and release of a sound with separate shape controls, a gain, a drive and a frequency split." },
    Plugin { id: "fx-transmitter", name: "Transmitter", category: "dynamics", what: "Splits a sound into transient and sustain parts and treats each with its own level, tilt and saturation, diffusion, bounce or delay." },
    Plugin { id: "fx-transporter", name: "Transporter", category: "modulation", what: "Detects transients and loops short slices of the input in two loops, with reverse and octave jumps, spread and auto-pan." },
    Plugin { id: "fx-tuner", name: "Tuner", category: "visual", what: "Shows the note and the tuning of the incoming audio, in a basic view or as a dial, with an adjustable reference pitch." },
    Plugin { id: "fx-utility", name: "Utility", category: "stereo", what: "Gain, balance and a four-way channel matrix for the left and right inputs. Used for simple level and channel fixes." },
    Plugin { id: "fx-vintage-chorus", name: "Vintage Chorus", category: "modulation", what: "A two-delay chorus with an LFO, feedback, high-pass filter on the wet signal, hiss and a noise gate." },
    Plugin { id: "fx-vintage-phaser", name: "Vintage Phaser", category: "modulation", what: "A phaser with a frequency range, feedback, LFO and tempo sync, plus a built-in delay section and input colouring." },
    Plugin { id: "fx-visualizer", name: "Visualizer", category: "visual", what: "Draws moving graphics from the audio in layers, with bars, rays, particles and images. It can export video and import FL visualiser presets." },
    Plugin { id: "fx-vocoder", name: "Vocoder", category: "pitch", what: "A band vocoder that imposes the spectrum of a modulator on a carrier, with band count, filter order, formant and envelope controls." },
    Plugin { id: "fx-vocodex", name: "Vocodex", category: "pitch", what: "A vocoder built from the saved state of the FL Studio plugin, with 13 per-band maps, followers, a gate and unison. Parts need an FL Studio installation." },
    Plugin { id: "fx-voice-shift", name: "Voice Shift", category: "pitch", what: "Shifts pitch and formant of a voice or instrument, with a link between them, a drive stage, a mix and optional MIDI control." },
    Plugin { id: "fx-volume-gate", name: "Volume gate", category: "dynamics", what: "Rhythmic gate with 32 drawable steps that cuts the signal on and off in time with the song, with attack, release and mix controls." },
    Plugin { id: "fx-wave-candy", name: "Wave Candy", category: "visual", what: "Audio display with oscilloscope, spectrum, spectrogram, peak meter and vectorscope modes. It shows the sound passing through and does not change it." },
    Plugin { id: "fx-x-y-controller", name: "X-Y Controller", category: "controller", what: "Two-axis pad controller with level, range and tension per axis. Its outputs can be linked to any knob in the project." },
    Plugin { id: "fx-x-y-z-controller", name: "X-Y-Z Controller", category: "controller", what: "Three-axis pad controller with level, range, tension and output curve per axis. Its outputs can be linked to any knob in the project." },
    Plugin { id: "gen-3x-osc", name: "3x Osc", category: "synth", what: "Three-oscillator subtractive synth with several wave shapes per oscillator, detune and phase controls, and an optional high-quality oscillator mode." },
    Plugin { id: "gen-bassdrum", name: "BassDrum", category: "drums", what: "Bass drum generator with pitch, duration, drive, sub bass and click controls, plus a noise layer that uses a wave file. Needs FL Studio data." },
    Plugin { id: "gen-beepmap", name: "BeepMap", category: "synth", what: "Image-synthesis generator that turns the columns and rows of a bitmap into sound. Load a picture or paste one and play it with the keyboard." },
    Plugin { id: "gen-boobass", name: "BooBass", category: "synth", what: "Bass instrument with a three-band EQ, built on a bass multisample. Needs FL Studio data, otherwise it falls back to a plain saw tone." },
    Plugin { id: "gen-clap", name: "Clap", category: "drums", what: "Built-in synthesised clap drum: a band-passed noise burst with three short snaps and a tail. Part of the default drum rack." },
    Plugin { id: "gen-dashboard", name: "Dashboard", category: "controller", what: "Control panel that you build from knobs, sliders, buttons, check boxes and XY pads. Each control is an output you can link to any knob." },
    Plugin { id: "gen-drum-rack", name: "Drum Rack", category: "drums", what: "Ableton Live-style drum rack for the Channel Rack: 16 pads in view out of 128, each pad a chain with its own instrument and effects, with choke groups, return chains and sends. Drum Racks in Live sets (.als) open as one Drum Rack." },
    Plugin { id: "gen-drumaxx", name: "Drumaxx", category: "drums", what: "Physical-model drum engine with sixteen pads, each with mallet, membrane, EQ band and velocity sections, plus a master EQ and limiter." },
    Plugin { id: "gen-drumpad", name: "Drumpad", category: "drums", what: "Physical-model drum with mallet, membrane, low, mid and high resonator sections and velocity routing, for kicks, toms, snares and hand percussion." },
    Plugin { id: "gen-envelope-controller", name: "Envelope Controller", category: "controller", what: "Note-triggered controller with envelope, LFO and key, velocity and modulation maps per output. It makes no sound and drives linked knobs." },
    Plugin { id: "gen-fl-keys", name: "FL Keys", category: "synth", what: "Sampled piano, electric piano and keys instrument with decay, release, overdrive, velocity and tuning controls. Needs FL Studio data." },
    Plugin { id: "gen-fl-slayer", name: "FL Slayer", category: "synth", what: "Six-string guitar generator with play modes, an effects section, four amp types and four cabinets. Plays and imports FL Slayer channels." },
    Plugin { id: "gen-fpc", name: "FPC", category: "drums", what: "Pad drum sampler with 32 pads in two banks. Each pad has velocity layers, volume and pan envelopes, cut groups and its own trigger note." },
    Plugin { id: "gen-fruit-kick", name: "Fruit Kick", category: "drums", what: "Small kick drum generator with pitch sweep, amplitude decay, click and distortion knobs. Plays and imports Fruit Kick channels." },
    Plugin { id: "gen-fruity-dance", name: "Fruity Dance", category: "visual", what: "Silent channel that shows an animated dancer on screen. Notes choose the dance move, and it can load sprite sheets made for Fruity Dance." },
    Plugin { id: "gen-fruity-dx10", name: "Fruity DX10", category: "synth", what: "Two-operator FM synthesizer with an amplitude envelope, two modulator sections and a low-frequency oscillator. Plays and imports Fruity DX10 channels." },
    Plugin { id: "gen-fruity-granulizer", name: "Fruity Granulizer", category: "sampler", what: "Granular sampler that plays a sample as a stream of short grains, with grain shape, spacing, pan, depth and speed controls." },
    Plugin { id: "gen-fruity-slicer", name: "Fruity Slicer", category: "sampler", what: "Beat slicer that cuts a loop into slices and plays each slice from its own key. Can dump the beat to the piano roll, and has an envelope page." },
    Plugin { id: "gen-fruity-video-player", name: "Fruity Video Player", category: "visual", what: "Plays a video file in step with the song position and can show it in its own window, with start, end and delay settings." },
    Plugin { id: "gen-gms", name: "GMS", category: "synth", what: "Subtractive synthesizer with three oscillators, filter, two envelopes, two LFOs, ten effect slots and an output equaliser. Plays and imports GMS channels." },
    Plugin { id: "gen-gmsynth-flm", name: "GMSynth (FLM)", category: "synth", what: "FL Studio Mobile's GMSynth module as its own voice engine. A channel gets it when you open an FL Studio Mobile project (.flm). It is not in the plugin picker." },
    Plugin { id: "gen-harmless", name: "Harmless", category: "synth", what: "Additive synthesizer with timbre sliders, harmonic mask, filter, unison, phaser, harmonizer, LFO and an effects rack. Plays and imports Harmless channels." },
    Plugin { id: "gen-harmor", name: "Harmor", category: "synth", what: "Additive synthesizer with image synthesis, two filters, unison, blur, prism, harmonizer and an effects rack. Plays and imports Harmor channels." },
    Plugin { id: "gen-hat", name: "Hat", category: "drums", what: "Built-in hi-hat generator: a short burst of high-passed noise. Add it as a channel and trigger it from the step sequencer." },
    Plugin { id: "gen-instrument-rack", name: "Instrument Rack", category: "routing", what: "Ableton Live-style rack for the Channel Rack. Parallel chains each hold MIDI effects, an instrument and audio effects, with key, velocity and chain-select zones and 16 macros." },
    Plugin { id: "gen-kepler", name: "Kepler", category: "synth", what: "Analogue-style synthesizer with one oscillator, sub and noise, high-pass and low-pass filters, envelope, chorus and an arpeggiator. Plays and imports Kepler channels." },
    Plugin { id: "gen-kepler-exo", name: "Kepler Exo", category: "synth", what: "Two-oscillator analogue-style synthesizer with cross modulation, two envelopes and LFOs, modulation matrix, arpeggiator and effects. Plays and imports Kepler Exo channels." },
    Plugin { id: "gen-keyboard-controller", name: "Keyboard Controller", category: "controller", what: "Control generator that turns the last key played into a value you draw per key. It makes no sound and can drive other controls." },
    Plugin { id: "gen-kick", name: "Kick", category: "drums", what: "Built-in kick drum: a sine tone that sweeps down from about 155 Hz to 45 Hz with a short decay. It has no editor window." },
    Plugin { id: "gen-layer", name: "Layer", category: "routing", what: "Makes no sound itself. Every note it receives is passed on to its child channels, so one pattern can play several generators at once." },
    Plugin { id: "gen-lynx-soundfont", name: "LYNX Soundfont", category: "sampler", what: "Plays SoundFont 2 and 3 banks and SFZ instruments, with preset search across all your SoundFonts, envelope, filter and built-in reverb and chorus." },
    Plugin { id: "gen-midi-effect-rack", name: "MIDI Effect Rack", category: "routing", what: "Ableton Live-style rack of MIDI effect chains on a Channel Rack channel. It makes no sound itself: the notes from its chains play the channels set as its children." },
    Plugin { id: "gen-midi-out", name: "MIDI Out", category: "routing", what: "A silent channel that sends its notes and controller values as MIDI to the plugins listening on its port, and carries 72 controller knobs." },
    Plugin { id: "gen-minisynth", name: "MiniSynth", category: "synth", what: "Synth engine with table oscillators and noise, a 4-pole filter, two envelopes, an LFO and distortion, delay, phaser and chorus effects, rebuilt from FL Studio's MiniSynth." },
    Plugin { id: "gen-morphine", name: "Morphine", category: "synth", what: "Additive synthesizer engine that morphs between waveforms, with a noise generator, equaliser and chorus, delay and reverb effects." },
    Plugin { id: "gen-ogun", name: "Ogun", category: "synth", what: "Additive synthesizer engine with spectral timbre controls, unison, filter, three-band equaliser and chorus, delay and reverb effects." },
    Plugin { id: "gen-patcher", name: "Patcher", category: "routing", what: "A node graph of instruments, effects and VST3 or CLAP plugins joined by audio, note and control cables, used as a Channel Rack generator." },
    Plugin { id: "gen-plucked", name: "Plucked!", category: "synth", what: "Plucked string synthesizer using a Karplus-Strong delay line, with decay and colour knobs plus normalise, gate and widen switches." },
    Plugin { id: "gen-pocket-supersaw", name: "Pocket SuperSaw", category: "synth", what: "Virtual analog synth with up to 12 detuned saws per voice, a sub oscillator, a 4-pole low-pass filter, three envelopes, an LFO, an arpeggiator, distortion and delay. Rebuilt from FL Studio Mobile's SuperSaw." },
    Plugin { id: "gen-poizone", name: "PoiZone", category: "synth", what: "Two-oscillator synth engine with unison, filter, LFO, envelopes, arpeggiator, step gate, chorus and tape-style delay." },
    Plugin { id: "gen-sakura", name: "Sakura", category: "synth", what: "Physical-model synth of plucked and struck strings, with exciter, two strings, comb, resonators, modulation matrix, delay, chorus and reverb." },
    Plugin { id: "gen-sawer", name: "Sawer", category: "synth", what: "Saw-based synth engine with a sub saw, unison, filter, LFO, arpeggiator, modulation slots and chorus, phaser, delay and reverb effects." },
    Plugin { id: "gen-simsynth", name: "SimSynth", category: "synth", what: "Classic three-oscillator synth engine with ring modulation, amplifier and filter envelopes, a resonant filter and an LFO." },
    Plugin { id: "gen-slicex", name: "Slicex", category: "sampler", what: "Slicer and drum sampler with two sample decks. The regions of each deck play from their own keys, with layering, articulator envelopes and LFOs, and a filter per articulator group." },
    Plugin { id: "gen-snare", name: "Snare", category: "drums", what: "Built-in snare drum: a short sine tone with high-passed noise and a 0.22 second decay. It has no editor window." },
    Plugin { id: "gen-synth", name: "Synth", category: "synth", what: "LYNX SHARE's own three-oscillator subtractive synth with a filter, envelopes, a tone control and a modulation page. It is the default instrument of a new project." },
    Plugin { id: "gen-sytrus", name: "Sytrus", category: "synth", what: "Six-operator FM and ring-modulation synth with a modulation matrix, three filters and unison. It plays imported FL Studio Sytrus channels and presets." },
    Plugin { id: "gen-toxic-biohazard", name: "Toxic Biohazard", category: "synth", what: "Six-operator FM and wavetable synth with a filter, two LFOs, two effect slots and an eight-band equaliser. It plays imported FL Studio Toxic Biohazard channels." },
    Plugin { id: "gen-transistor-bass", name: "Transistor Bass", category: "synth", what: "Monophonic bass synth with a step sequencer, distortion, delay and reverb. It plays imported FL Studio Transistor Bass channels and programs." },
    Plugin { id: "gen-vfx-color-mapper", name: "VFX Color Mapper", category: "controller", what: "A Patcher note processor that sends each note to a voice output and changes its note colour, depending on the colour it arrives with." },
    Plugin { id: "gen-vfx-envelope", name: "VFX Envelope", category: "controller", what: "A Patcher note processor that shapes a note's velocity, pitch, pan and modulation values over time with an envelope and an LFO per target." },
    Plugin { id: "gen-vfx-key-mapper", name: "VFX Key Mapper", category: "controller", what: "A Patcher note processor that remaps each key of an octave to other notes, with a choice of how several outputs play." },
    Plugin { id: "gen-vfx-keyboard-splitter", name: "VFX Keyboard Splitter", category: "controller", what: "A Patcher note processor that splits the keyboard and velocity range into 16 zones, each sending its notes to its own output." },
    Plugin { id: "gen-vfx-level-scaler", name: "VFX Level Scaler", category: "controller", what: "A Patcher note processor that reshapes velocity, release, fine pitch, pan or modulation values of notes with a transfer curve and optional randomness." },
    Plugin { id: "gen-vfx-script", name: "VFX Script", category: "controller", what: "A Patcher note processor driven by a Python script that can change, create and delay notes. Runs with LYNX SHARE's built-in Python." },
    Plugin { id: "gen-vfx-sequencer", name: "VFX Sequencer", category: "controller", what: "A Patcher note processor that turns held notes into arpeggios and step sequences, using a bank of 128 programs with six lanes of 64 steps." },
    Plugin { id: "gen-voltage-controller", name: "Voltage Controller", category: "controller", what: "Turns notes into control voltages and clock pulses for modular gear, through a DC-coupled audio interface. It makes no audible sound itself." },
    Plugin { id: "gen-wave-traveller", name: "Wave Traveller", category: "sampler", what: "Plays a loaded sample by moving a read position along a drawn curve, with a second curve for volume. It plays imported FL Studio Wave Traveller channels." },
];

/// Wiki slug of a built-in plugin name (`src/core/PluginHelp.h`): lower-case ASCII alphanumerics,
/// every run of other bytes collapsed to one `-`.
pub fn plugin_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push((b as char).to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/ToolsGuide190vgTests.inc: toolsguide190vg_catalogue
    #[test]
    fn toolsguide190vg_catalogue() {
        let mut cats = std::collections::HashSet::new();
        for c in CATEGORIES {
            assert!(cats.insert(c.id), "{}", c.id);
        }
        let mut ids = std::collections::HashSet::new();
        let mut other_ids = 0;
        for p in PLUGINS {
            assert!(ids.insert(p.id), "{}", p.id);
            assert!(cats.contains(p.category), "{}", p.id);
            assert!(p.what.chars().count() > 10, "{}", p.id);
            // the id is the wiki page id of the name (the site keeps one second entry under another id)
            let generated = p.id.starts_with("gen-");
            let expected = format!("{}{}", if generated { "gen-" } else { "fx-" }, plugin_slug(p.name));
            if p.id != expected {
                other_ids += 1;
            }
        }
        assert!(PLUGINS.len() >= 200);
        assert!(other_ids <= 1, "{other_ids}");
    }

    // src/core/PluginHelp.h slug(): lower case ASCII alphanumerics, every run of other bytes one "-",
    // no leading or trailing dash.
    #[test]
    fn plugin_slug_follows_plugin_help() {
        assert_eq!(plugin_slug(""), "");
        assert_eq!(plugin_slug("---"), ""); // a trailing run adds nothing
        assert_eq!(plugin_slug("Aether"), "aether");
        assert_eq!(plugin_slug("  Aether  "), "aether"); // leading / trailing separators dropped
        assert_eq!(plugin_slug("A--B__C"), "a-b-c"); // a run of any bytes is one dash
        assert_eq!(plugin_slug("Fruity 7 Band EQ"), "fruity-7-band-eq");
        assert_eq!(plugin_slug("X-Y Controller"), "x-y-controller");
        assert_eq!(plugin_slug("3x Osc"), "3x-osc"); // digits are kept
        assert_eq!(plugin_slug("GMSynth (FLM)"), "gmsynth-flm");
        assert_eq!(plugin_slug("Reverb 2"), "reverb-2");
        // non-ASCII bytes are separators (the C++ checks isalnum only below 128)
        assert_eq!(plugin_slug("Café"), "caf");
    }
}
