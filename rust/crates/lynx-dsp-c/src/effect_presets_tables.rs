//! Factory preset text tables, generated mechanically from the C++ `.inc` files
//! (`EffectPresetTable.inc`, `EffectBanks168r.inc`, `EffectBanks190tn.inc` in `src/core`).
//! Kept verbatim: the parser in `effect_presets.rs` (like C++ `parseTable`) strips ` #` comments.

pub const BUILT_IN_TABLE: &str = r##"
[Glow Leveler]
Gentle vocal leveling   | Peak reduction = 35; Gain = 3 dB; Emphasis = 0 %; Voicing = 0.00
Vocal, steady           | Peak reduction = 55; Gain = 6 dB; Emphasis = 0 %; Voicing = 0.00
Bass, even              | Peak reduction = 50; Gain = 5 dB; Emphasis = 0 %; Voicing = 0.00
Bright source, de-harsh | Peak reduction = 45; Gain = 4 dB; Emphasis = 60 %; Voicing = 0.00
Limit, peaks only       | Peak reduction = 40; Gain = 3 dB; Limit = limit; Emphasis = 0 %; Voicing = 0.00
Parallel squash         | Peak reduction = 85; Gain = 12 dB; Mix = 40 %; Emphasis = 0 %; Voicing = 0.00

[Compressor]
RComp-style start      | Voicing = vintage program; Ranges = RComp; Threshold = 0 dB; RC ratio = 1.00:1; RC gain = 0 dB; RC attack = 16 ms; RC release = 160 ms; Limiter = on
Vocal, program         | Voicing = vintage program; Ranges = RComp; Threshold = -18 dB; RC ratio = 3.00:1; RC attack = 3 ms; RC release = 160 ms; Limiter = on
Bus, glue              | Voicing = vintage program; Ranges = RComp; Threshold = -12 dB; RC ratio = 2.00:1; RC attack = 30 ms; RC release = 150 ms; Release curve = opto
Upward lift            | Voicing = vintage program; Ranges = RComp; Threshold = -30 dB; RC ratio = 0.79:1; Limiter = on

[Ridge Strip]
folder Vocals
Vocal, clean lift      | HPF = 75 Hz; LMF gain = -2.5 dB; LMF freq. = 400 Hz; HMF gain = 2 dB; HMF freq. = 3.8 kHz; HF gain = 3 dB; HF freq. = 11.9 kHz; Ratio = 3.7 : 1; Comp. threshold = -18 dB; Comp. release = 0.25 s
Vocal, warm            | HPF = 75 Hz; LF gain = 1.5 dB; LF freq. = 163 Hz; HMF gain = -1.5 dB; HMF freq. = 2.79 kHz; Ratio = 2.2 : 1; Comp. threshold = -15 dB
Rap vocal, upfront     | HPF = 110 Hz; LMF gain = -3 dB; LMF freq. = 516 Hz; HMF gain = 3 dB; HMF freq. = 3.79 kHz; HF gain = 2 dB; Ratio = 5.8 : 1; Comp. threshold = -22 dB; Fast attack = on
folder Instruments
Acoustic guitar        | HPF = 75 Hz; LMF gain = -3 dB; LMF freq. = 274 Hz; HF gain = 3 dB; HF freq. = 8.85 kHz; Ratio = 2.2 : 1; Comp. threshold = -12 dB
Kick, punch            | LF gain = 4 dB; LF freq. = 59 Hz; LMF gain = -4 dB; LMF freq. = 376 Hz; HMF gain = 3 dB; HMF freq. = 3.79 kHz; Ratio = 3.7 : 1; Comp. threshold = -15 dB
Snare, crack           | HPF = 75 Hz; LMF gain = 2 dB; LMF freq. = 200 Hz; HMF gain = 3 dB; HMF freq. = 5.15 kHz; Ratio = 3.7 : 1; Comp. threshold = -18 dB; Fast attack = on
Bass, tight            | HPF = 35 Hz; LF gain = 2 dB; LF freq. = 83 Hz; LMF gain = -2 dB; LMF freq. = 274 Hz; Ratio = 3.7 : 1; Comp. threshold = -18 dB
Drum gate              | Gate range = 30 dB; Gate threshold = -40 dB; Gate release = 0.16 s; Gate fast = on
folder Utility
Filters only           | HPF = 75 Hz; LPF = 17.15 kHz; Dynamics on = off
Phase flip             | Phase = inverted; EQ on = off; Dynamics on = off

[Hush De-esser]
Female vocal       | Frequency = 7.3 kHz; Threshold = -32 dB; Range = 8 dB; Release = 50 ms
Male vocal         | Frequency = 5.7 kHz; Threshold = -30 dB; Range = 8 dB; Release = 50 ms
Gentle, wide band  | Frequency = 6 kHz; Threshold = -28 dB; Range = 5 dB; Wideband = wideband
Harsh esses        | Frequency = 6.5 kHz; Threshold = -38 dB; Range = 14 dB; Band detector = band
Cymbal tamer       | Frequency = 9.5 kHz; Threshold = -30 dB; Range = 6 dB; Release = 112 ms
folder Classic split (band detector)
Classic default    | Voicing = classic split; Frequency = 5.5 kHz; Band detector = band; Wideband = split; Threshold =#0.75
Male S             | Voicing = classic split; Frequency = 4.5 kHz; Band detector = band; Wideband = split; Threshold =#0.75
Male SH            | Voicing = classic split; Frequency = 3.4 kHz; Band detector = band; Wideband = split; Threshold =#0.75
Female S           | Voicing = classic split; Frequency = 6.8 kHz; Band detector = band; Wideband = split; Threshold =#0.75
Female SH          | Voicing = classic split; Frequency = 5.1 kHz; Band detector = band; Wideband = split; Threshold =#0.75

[Quell Denoiser]
Light hiss    | Amount = 15 %
Room noise    | Amount = 30 %
Noisy take    | Amount = 50 %
Heavy cleanup | Amount = 75 %

[Gemini Doubler]
Classic double     | V1 delay = 9.4 ms; V2 delay = 23.7 ms; V1 detune = +6 c; V2 detune = -6 c; V1 gain = -6 dB; V2 gain = -6 dB
Tight double       | V1 delay = 12 ms; V2 delay = 18 ms; V1 detune = +4 c; V2 detune = -4 c; V1 gain = -9 dB; V2 gain = -9 dB; V1 pan = -30°; V2 pan = +30°
Wide chorus        | V1 delay = 20 ms; V2 delay = 27 ms; V1 detune = +10 c; V2 detune = -10 c; V1 depth = +10 c; V2 depth = +10 c; V1 rate = 2.2; V2 rate = 2.2
Stereo slap        | V1 delay = 78 ms; V2 delay = 100 ms; V1 detune = 0 c; V2 detune = 0 c; V1 feedback = 39 %; V2 feedback = 39 %
Octave under       | V1 octave = on; V2 on = off; V1 pan = 0°; V1 gain = -12 dB; V1 delay = 10 ms; V1 detune = 0 c

[LYNX Tune]
keep = Key; Scale; Reference; Range; MIDI; C; C#; D; D#; E; F; F#; G; G#; A; A#; B
Natural            | Retune = 50 ms; Humanize = 50 %; Flex-Tune = 20 %
Pop vocal          | Retune = 20 ms; Humanize = 25 %
Tight              | Retune = 6 ms; Humanize = 10 %
Hard tune (robot)  | Retune = 0 ms; Humanize = 0 %; Flex-Tune = 0 %
Gentle touch       | Retune = 100 ms; Humanize = 75 %; Flex-Tune = 40 %

[Echoform]
folder Tape
Tape slap         | Mode = Tape; Time L = 110 ms; Feedback = 15 %; Mix = 25 %
Tape 1/4          | Mode = Tape; Sync L = note; Note L = 1/4; Feedback = 35 %; Mix = 25 %
Worn cassette     | Mode = Lo-Fi; Sync L = dotted; Note L = 1/8; Feedback = 40 %; Age = 80 %; Mix = 30 %
folder Vocal
Vocal throw 1/4   | Mode = Analog; Style = Ping-pong; Sync L = note; Note L = 1/4; Feedback = 30 %; High cut = 5 kHz; Low cut = 250 Hz; Ducking = 50 %; Mix = 20 %
Vocal 1/8 dotted  | Mode = Digital; Sync L = dotted; Note L = 1/8; Feedback = 25 %; High cut = 6 kHz; Low cut = 300 Hz; Mix = 18 %
Ping-pong 1/8     | Mode = Clean; Style = Ping-pong; Sync L = note; Note L = 1/8; Feedback = 35 %; Mix = 25 %
folder Space
Diffused echo     | Mode = Hi-Fi tape; Time L = 380 ms; Feedback = 55 %; Diffusion = 60 %; Mix = 30 %
Shimmer echo      | Mode = Pitch; Pitch = +12 st; Time L = 420 ms; Feedback = 50 %; Diffusion = 40 %; Mix = 25 %
Reverse wash      | Mode = Reverse; Time L = 500 ms; Feedback = 40 %; Mix = 35 %

[Spiral Echo]
Barber pole up   | Shift = +2.0 Hz; Delay = 120 ms; Feedback = 70 %
Barber pole down | Shift = -2.0 Hz; Delay = 120 ms; Feedback = 70 %
Metallic         | Shift = +40 Hz; Delay = 20 ms; Feedback = 60 %
Synced spiral    | Sync = 1/8; Shift = +5.0 Hz; Feedback = 60 %

[Orbit]
Slow flange      | Mode = Rise; Rate = 0.1 Hz; Depth = 5 ms; Feedback = 50 %
Jet flange       | Mode = Through-zero +; Rate = 0.2 Hz; Depth = 10 ms; Feedback = 60 %
Lush chorus      | Mode = Tri chorus; Rate = 0.5 Hz; Depth = 10 ms; Feedback = 0 %
Doubler          | Mode = Doubler; Rate = 0.3 Hz; Depth = 5 ms; Mix = 40 %
Ensemble strings | Mode = Ensemble; Rate = 0.6 Hz; Depth = 16.8 ms

[Diptych]
Mode 1         | Mode = 1
Mode 2         | Mode = 2
Mode 3         | Mode = 3
Mode 4         | Mode = 4
Mode 1+4       | Mode = 1+4
Mode 2+4       | Mode = 2+4
Mode 3+4       | Mode = 3+4
80s vocal      | Mode = 2; Input = +3.0 dB; Mix = 45 %; Cross-mix = 100 %; Noise = 15 %
Wide guitar    | Mode = 3+4; Input = +6.0 dB; Mix = 55 %; Cross-mix = 80 %; Noise = 20 %

[Lattice Mod]
Subtle chorus   | Taps = 2; Depth = 25 %; Delay = 10 ms; Mix = 35 %
Wide ensemble   | Taps = 4; Depth = 50 %; Delay = 15 ms; Width = 150 %
Shimmer taps    | Taps = 8; Delay = 250 ms; Feedback = 40 %; Spread = 75 %; Diffusion on = on; Mix = 30 %
Rhythmic taps   | Taps = 4; Sync = 1/8; Feedback = 25 %; Spread = 100 %; Mix = 30 %

[Epoch Verb]
folder Vocal
Vocal plate      | Mode = Plate; Decay = 1.6 s; Predelay = 30 ms; High cut = 6 kHz; Low cut = 196 Hz; Mix = 25 %; Color = Now
Vocal hall       | Mode = Concert Hall; Decay = 2.8 s; Predelay = 40 ms; High cut = 6 kHz; Low cut = 196 Hz; Mix = 22 %; Color = 1980s
Small vocal room | Mode = Room; Decay = 0.86 s; Predelay = 10 ms; Mix = 18 %; Color = Now
folder Spaces
Big hall         | Mode = Bright Hall; Decay = 4 s; Predelay = 20 ms; Mix = 30 %; Color = 1980s
Cathedral        | Mode = Cathedral; Decay = 7 s; Predelay = 51 ms; Mix = 35 %
Chamber          | Mode = Chamber; Decay = 1.8 s; Predelay = 20 ms; Mix = 25 %; Color = 1970s
Gated drums      | Mode = Gated; Decay = 0.86 s; Mix = 30 %; Color = 1980s
folder Effects
Huge ambience    | Mode = Random Space; Decay = 14.6 s; Mod depth = 60 %; Mix = 40 %
Dark chorus wash | Mode = Chorus Space; Decay = 7 s; High cut = 3.66 kHz; Mix = 35 %; Color = 1970s

[Atrium]
Vocal room     | Type = Medium Room; Decay = 0.8 s; Predelay = 10 ms; Mix = 20 %
Large room     | Type = Large Room; Decay = 1.5 s; Mix = 25 %
Bright room    | Type = Bright Room; Decay = 1.2 s; Mix = 22 %
Drum chamber   | Type = Large Chamber; Decay = 1.8 s; Early/late = 40 %; Mix = 25 %
Dark space     | Type = Dark Space; Decay = 6.9 s; Mix = 30 %
Distant space  | Type = Distant Space; Decay = 12 s; Predelay = 62.5 ms; Mix = 30 %

[Foil Plate]
Vocal plate    | Type = Silver; Decay = 1.75 s; Predelay = 20 ms; Low EQ gain = -3 dB; Mix = 25 %
Bright plate   | Type = Platinum; Decay = 2.38 s; High EQ gain = +3 dB; Mix = 25 %
Dark plate     | Type = Lead; Decay = 3 s; High EQ gain = -6 dB; Mix = 25 %
Snare plate    | Type = Nickel; Decay = 1.12 s; Mix = 30 %
Long plate     | Type = Gold; Decay = 5.9 s; Mod depth = 25 %; Mix = 30 %

[Nebula]
Dreamy delay   | Mode = Ripple; Sync = Note; Note = 1/4; Feedback = 60 %; Mix = 30 %
Vast space     | Mode = Abyss; Delay = 588.5 ms; Feedback = 75 %; Density = 50 %; Mix = 35 %
Swell pad      | Mode = Swell; Delay = 300 ms; Feedback = 70 %; Warp = 40 %; Mix = 40 %
Endless        | Mode = Eternity; Delay = 1.17 s; Feedback = 88 %; Mix = 40 %
Short bloom    | Mode = Glint; Delay = 75 ms; Feedback = 50 %; Mix = 25 %

[Halo]
Octave shimmer   | Shift = +12 st; Feedback = 50 %; Size = 62 %; Mix = 30 %
Fifth shimmer    | Shift = +7 st; Feedback = 40 %; Size = 50 %; Mix = 25 %
Octave down dark | Shift = -12 st; Color = Dark; Feedback = 40 %; Mix = 25 %
Plain wash       | Shift mode = No shift; Size = 75 %; Feedback = 25 %; Mix = 30 %

[Horizon]
Tape into hall    | Echo mode = Tape; Reverb mode = Hall; Echo sync = Note; Echo note = 1/8; Echo level = 50 %; Echo feedback = 30 %; Decay = 3.8 s; Mix = 30 %
Vocal echo verb   | Echo mode = Analog; Reverb mode = Plate; Echo sync = Dotted; Echo note = 1/8; Echo level = 38 %; Echo feedback = 25 %; Decay = 2.6 s; Mix = 25 %
Sparkle space     | Echo mode = Sparkle; Reverb mode = Space; Echo level = 50 %; Decay = 7.41 s; Mix = 35 %
Reverse room      | Echo mode = Reverse; Reverb mode = Room; Echo level = 62 %; Decay = 1.4 s; Mix = 30 %
[Facet EQ]
folder Vocals
Vocal, low cut 90 Hz   | 1 Shape = Low Cut; 1 Freq = 90 Hz; 1 Slope = 24 dB/oct
Vocal presence         | 1 Shape = Low Cut; 1 Freq = 80 Hz; 1 Slope = 18 dB/oct; 2 Shape = Bell; 2 Freq = 300 Hz; 2 Gain = -2.5 dB; 2 Q = 1.2; 3 Shape = Bell; 3 Freq = 3.5 kHz; 3 Gain = 2 dB; 3 Q = 0.8; 4 Shape = High Shelf; 4 Freq = 10 kHz; 4 Gain = 2.5 dB
Vocal, tame harshness  | 1 Shape = Low Cut; 1 Freq = 80 Hz; 2 Shape = Bell; 2 Freq = 2.8 kHz; 2 Gain = 0 dB; 2 Q = 2; 2 Range = -4 dB; 2 Threshold = -30 dB
folder Mix
Low end cleanup        | 1 Shape = Low Cut; 1 Freq = 30 Hz; 1 Slope = 48 dB/oct; 2 Shape = Bell; 2 Freq = 250 Hz; 2 Gain = -2 dB; 2 Q = 1
Air                    | 1 Shape = High Shelf; 1 Freq = 12 kHz; 1 Gain = 3 dB
Telephone              | 1 Shape = Low Cut; 1 Freq = 400 Hz; 1 Slope = 24 dB/oct; 2 Shape = High Cut; 2 Freq = 3.4 kHz; 2 Slope = 24 dB/oct; 3 Shape = Bell; 3 Freq = 1.5 kHz; 3 Gain = 4 dB

[Apex Limiter]
Master, transparent    | Gain = 3 dB; Ceiling = -1 dB; Style = Clean; True Peak = On
Master, loud           | Gain = 8 dB; Ceiling = -0.3 dB; Style = Loud; True Peak = On
Bus, glue              | Gain = 2 dB; Ceiling = -0.5 dB; Style = Bus
Safety limiter         | Gain = 0 dB; Ceiling = -0.3 dB; Style = Safe; True Peak = On

[Crest Compressor]
Vocal, even            | Style = Vocal; Threshold = -24 dB; Ratio = 3 : 1; Attack = 5 ms; Release = 120 ms
Drum bus glue          | Style = Bus; Threshold = -18 dB; Ratio = 2 : 1; Attack = 10 ms; Release = 100 ms
Punchy drums           | Style = Punch; Threshold = -20 dB; Ratio = 4 : 1; Attack = 20 ms; Release = 80 ms
Bass, steady           | Style = Opto; Threshold = -22 dB; Ratio = 4 : 1
Pumping                | Style = Pumping; Threshold = -26 dB; Ratio = 8 : 1

[Sentry Gate]
Drum gate              | Style = Classic; Threshold = -35 dB; Range = 40 dB; Attack = 0.1 ms; Hold = 20 ms; Release = 100 ms
Vocal cleanup          | Style = Vocal; Threshold = -45 dB; Range = 15 dB; Release = 200 ms
Gentle expander        | Style = Clean; Threshold = -40 dB; Range = 10 dB

[Ember Saturator]
Warm tape              | Style = tape; Drive = 9 dB
Tube vocal             | Style = tube; Drive = 6 dB; Mix = 60 %
Gritty transistor      | Style = transistor; Drive = 18 dB
Fuzz, parallel         | Style = fuzz; Drive = 24 dB; Mix = 30 %
folder Voicings
Vocal colour           | Voice = Tape pre; Drive = 7 dB; Tone = 15 %; Wide cuts = on; High cut (wide) = 8 kHz; Mix = 88 %; Auto gain = off
Console warmth         | Voice = Console; Drive = 10 dB; Wide cuts = on
Punished drums         | Voice = Grit; Drive = 12 dB; Punish = on; Mix = 50 %
Thick triode bass      | Voice = Triode; Drive = 14 dB; Wide cuts = on; Low cut (wide) = 60 Hz; Thump = on
Pentode edge           | Voice = Pentode; Drive = 16 dB; Wide cuts = on; High cut (wide) = 6 kHz; Steep = 30 dB/oct

[Anvil Bus]
Glue, gentle           | Drive = 10 %; Comp = On; Dry/Wet = 60 %
Warm room              | Drive = 25 %; Drive type = Soft; Damp = 9 kHz; Transients = +20 %; Boom = 15 %; Boom freq. = 50 Hz
Punchy kit             | Drive = 30 %; Drive type = Medium; Crunch = 20 %; Transients = +40 %; Comp = On; Output = -3 dB
Hard hitter            | Drive = 60 %; Drive type = Hard; Crunch = 30 %; Transients = +30 %; Boom = 25 %; Boom freq. = 55 Hz; Comp = On; Output = -6 dB
Tight and dry          | Drive = 15 %; Transients = -40 %; Damp = 12 kHz
Sub thump              | Drive = 20 %; Boom = 50 %; Boom freq. = 45 Hz; Boom decay = 80 %; Damp = 10 kHz
Crushed tape           | Drive = 80 %; Drive type = Soft; Crunch = 50 %; Damp = 4 kHz; Output = -6 dB
Parallel smash         | Drive = 70 %; Drive type = Hard; Comp = On; Dry/Wet = 40 %

[Voice Shift]
Hard tune              | Mode = Quantize; Formant = +1.2 st; Drive = 4.6
Octave down            | Pitch = -12.0 st; Formant = -12.0 st; Drive = 5.5
Deeper voice           | Formant = -3.0 st
Brighter voice         | Formant = +2.5 st
Chipmunk               | Pitch = +7.0 st; Link = On
Robot                  | Mode = Robot; Drive = 3.0
Harmony a fifth up     | Pitch = +7.0 st; Mix = 50 %

[Aether]
Vocal air              | Mid air = 25 %; High air = 45 %
Gentle sheen           | Mid air = 10 %; High air = 25 %
Bright                 | Mid air = 40 %; High air = 75 %
"##;

pub const EFFECT_BANKS_168R: &str = r##"

[Fruity Fast LP]
Open                 | Cutoff = 100 %; Resonance = 0 %
Warm roll-off        | Cutoff = 75 %; Resonance = 10 %
Muffled              | Cutoff = 50 %; Resonance = 5 %
Behind the wall      | Cutoff = 35 %; Resonance = 15 %
Sub only             | Cutoff = 18 %; Resonance = 0 %
Resonant edge        | Cutoff = 60 %; Resonance = 55 %
Acid peak            | Cutoff = 48 %; Resonance = 78 %

[Fruity Bass Boost]
Subtle sub           | Frequency = 50 Hz; Amount = 25 %
Kick weight          | Frequency = 60 Hz; Amount = 45 %
Deep 808             | Frequency = 40 Hz; Amount = 55 %
Bass warmth          | Frequency = 90 Hz; Amount = 35 %
Heavy low end        | Frequency = 70 Hz; Amount = 65 %

[Fruity Delay]
Eighth echo          | Input = 33 %; Feedback = 40 %; Cutoff = 100 %; Time = 2/16; Mode = Normal
Dotted eighth        | Input = 33 %; Feedback = 45 %; Cutoff = 70 %; Time = 3/16; Mode = Normal
Quarter ping-pong    | Input = 30 %; Feedback = 50 %; Cutoff = 80 %; Time = 4/16; Mode = Ping-pong
Wide inverted        | Input = 33 %; Feedback = 35 %; Cutoff = 90 %; Time = 3/16; Mode = Inverted stereo
Slapback             | Input = 40 %; Feedback = 10 %; Cutoff = 85 %; Time = 1/16; Mode = Normal
Dub tail             | Input = 30 %; Feedback = 68 %; Cutoff = 45 %; Time = 6/16; Mode = Ping-pong
Half-bar space       | Input = 25 %; Feedback = 55 %; Cutoff = 60 %; Time = 8/16; Mode = Normal

[Fruity 7 Band EQ]
Flat                 | 63 Hz = 0 dB; 250 Hz = 0 dB; 500 Hz = 0 dB; 1.5 kHz = 0 dB; 3 kHz = 0 dB; 5 kHz = 0 dB; 8 kHz = 0 dB
Smile                | 63 Hz = 4 dB; 250 Hz = 1 dB; 500 Hz = -1 dB; 1.5 kHz = -2 dB; 3 kHz = 0 dB; 5 kHz = 2 dB; 8 kHz = 4 dB
Vocal presence       | 63 Hz = -4 dB; 250 Hz = -2 dB; 500 Hz = -1 dB; 1.5 kHz = 1 dB; 3 kHz = 3 dB; 5 kHz = 2 dB; 8 kHz = 1 dB
Warm                 | 63 Hz = 2 dB; 250 Hz = 2 dB; 500 Hz = 1 dB; 3 kHz = -1 dB; 5 kHz = -2 dB; 8 kHz = -3 dB
Mud cut              | 250 Hz = -4 dB; 500 Hz = -3 dB
Air                  | 5 kHz = 2 dB; 8 kHz = 5 dB
Tight bass           | 63 Hz = 3 dB; 250 Hz = -3 dB; 500 Hz = -1 dB
Telephone            | 63 Hz = -18 dB; 250 Hz = -10 dB; 500 Hz = 2 dB; 1.5 kHz = 6 dB; 3 kHz = 3 dB; 5 kHz = -10 dB; 8 kHz = -18 dB

[Fruity Center]
On (remove DC)       | On = On
Off                  | On = Off

[Fruity Phase Inverter]
Invert left          | Invert = Left
Invert right         | Invert = Right
No inversion         | Invert = None

[Spreader]
Subtle width         | Width = 60 %; Separation = 0 %; Mono bass = off
Wide pad             | Width = 82 %; Separation = 25 %; Mono bass = off
Super wide           | Width = 100 %; Separation = 55 %; Mono bass = off
Wide, mono low end   | Width = 80 %; Separation = 20 %; Low bypass = 150 Hz; Mono bass = on
Narrower             | Width = 30 %; Separation = 0 %
Separation only      | Width = 50 %; Separation = 70 %

[Frequency Shifter]
Gentle detune        | Type = Frequency shifter; Range = 200 Hz; Frequency =#0.53; Mix = 40 %; Feedback = 0 %
Barber-pole rise     | Type = Frequency shifter; Range = 200 Hz; Frequency =#0.56; Feedback = 55 %; Mix = 60 %
Falling spiral       | Type = Frequency shifter; Range = 200 Hz; Frequency =#0.44; Feedback = 50 %; Mix = 60 %
Stereo swirl         | Type = Frequency shifter; Range = 200 Hz; Frequency =#0.52; L/R phase offset = 90°; Mix = 50 %
Metallic ring        | Type = Ring modulator; Range = 20 kHz; Frequency =#0.72; Mix = 45 %
Robot voice          | Type = Ring modulator; Range = 20 kHz; Frequency =#0.66; Mix = 70 %
Bright shift up      | Type = Frequency shifter HQ; Range = 20 kHz; Frequency =#0.70; Mix = 35 %

[Low Lifter]
Gentle lift          | On = On; Dry/Wet = 50 %; Low band gain =#0.5; Slope =#0.7; Pre gain =#0.5
Fuller bass          | On = On; Dry/Wet = 75 %; Low band gain =#0.6; Slope =#0.6; Pre gain =#0.55
Small speakers       | On = On; Dry/Wet = 100 %; Low band gain =#0.45; Slope =#0.5; Pre gain =#0.6
Multiband, tight     | On = On; Multiband = On; Dry/Wet = 80 %; Low band gain =#0.55; High band gain =#0.9; Crossover =#0.85; Slope =#0.7
Diffused warmth      | On = On; Dry/Wet = 70 %; Diffuser mix = 40 %; Diffuser depth =#0.6; Slope =#0.65

[Peak Controller]
Follow the peaks     | Base = 0 %; Amount =#0.85; Tension =#0.5; Decay =#0.5; LFO amount =#0.5
Duck (inverted peak) | Base = 100 %; Amount =#0.15; Tension =#0.5; Decay =#0.45; LFO amount =#0.5
Slow release         | Base = 0 %; Amount =#0.85; Decay =#0.3
Slow sine LFO        | LFO base =#0.5; LFO amount =#0.75; LFO speed =#0.62; LFO shape = Sine; Amount =#0.5
Fast LFO             | LFO base =#0.5; LFO amount =#0.75; LFO speed =#0.2; LFO shape = Triangle; Amount =#0.5
Random steps         | LFO amount =#1; LFO speed =#0.2; LFO shape = Random; Ramp = on; Amount =#0.5

[Pitch correction]
folder Correction
Natural              | Speed =#0.55; Fine =#0.5; Formant = off
Fast                 | Speed =#0.85; Fine =#0.5
Hard tune            | Speed = instant; Fine =#0.5
Formant-safe         | Speed =#0.7; Formant = on
folder Major keys
C major              | C = yes; C# = no; D = yes; D# = no; E = yes; F = yes; F# = no; G = yes; G# = no; A = yes; A# = no; B = yes; Speed =#0.8
G major              | C = yes; C# = no; D = yes; D# = no; E = yes; F = no; F# = yes; G = yes; G# = no; A = yes; A# = no; B = yes; Speed =#0.8
D major              | C = no; C# = yes; D = yes; D# = no; E = yes; F = no; F# = yes; G = yes; G# = no; A = yes; A# = no; B = yes; Speed =#0.8
A major              | C = no; C# = yes; D = yes; D# = no; E = yes; F = no; F# = yes; G = no; G# = yes; A = yes; A# = no; B = yes; Speed =#0.8
E major              | C = no; C# = yes; D = no; D# = yes; E = yes; F = no; F# = yes; G = no; G# = yes; A = yes; A# = no; B = yes; Speed =#0.8
F major              | C = yes; C# = no; D = yes; D# = no; E = yes; F = yes; F# = no; G = yes; G# = no; A = yes; A# = yes; B = no; Speed =#0.8
Bb major             | C = yes; C# = no; D = yes; D# = yes; E = no; F = yes; F# = no; G = yes; G# = no; A = yes; A# = yes; B = no; Speed =#0.8
Eb major             | C = yes; C# = no; D = yes; D# = yes; E = no; F = yes; F# = no; G = yes; G# = yes; A = no; A# = yes; B = no; Speed =#0.8
folder Minor keys
A minor              | C = yes; C# = no; D = yes; D# = no; E = yes; F = yes; F# = no; G = yes; G# = no; A = yes; A# = no; B = yes; Speed =#0.8
E minor              | C = yes; C# = no; D = yes; D# = no; E = yes; F = no; F# = yes; G = yes; G# = no; A = yes; A# = no; B = yes; Speed =#0.8
D minor              | C = yes; C# = no; D = yes; D# = no; E = yes; F = yes; F# = no; G = yes; G# = no; A = yes; A# = yes; B = no; Speed =#0.8
C minor              | C = yes; C# = no; D = yes; D# = yes; E = no; F = yes; F# = no; G = yes; G# = yes; A = no; A# = yes; B = no; Speed =#0.8
F# minor             | C = no; C# = yes; D = yes; D# = no; E = yes; F = no; F# = yes; G = no; G# = yes; A = yes; A# = no; B = yes; Speed =#0.8
G minor              | C = yes; C# = no; D = yes; D# = no; E = no; F = yes; F# = no; G = yes; G# = no; A = yes; A# = yes; B = no; Speed =#0.8
folder Effects
Lower voice          | Gender =#0.3; Formant = on; Speed =#0.6
Higher voice         | Gender =#0.7; Formant = on; Speed =#0.6

[EQ]
Flat                 | Low = 0 dB; Mid = 0 dB; High = 0 dB; Output = 0 dB
Bass boost           | Low = 4 dB; Output = -2 dB
Bright               | High = 4 dB; Output = -1.5 dB
Mid scoop            | Low = 2 dB; Mid = -4 dB; Mid freq. = 800 Hz; High = 2 dB
Vocal presence       | Low = -3 dB; Mid = 3 dB; Mid freq. = 3000 Hz; High = 1.5 dB; Output = -1 dB
Warm                 | Low = 2 dB; Mid = 1 dB; Mid freq. = 300 Hz; High = -2.5 dB
Kick punch           | Low = 3 dB; Mid = -4 dB; Mid freq. = 400 Hz; High = 2 dB; Output = -1.5 dB
Telephone            | Low = -18 dB; Mid = 6 dB; Mid freq. = 1500 Hz; High = -15 dB
De-box               | Mid = -3 dB; Mid freq. = 500 Hz
Hi-hat tame          | High = -4 dB

[Delay]
Eighth echo          | Time =#0.19; Feedback = 35 %; Mix = 25 %; Ping-pong = off; Damping = 30 %
Dotted eighth        | Time =#0.31; Feedback = 40 %; Mix = 25 %; Ping-pong = off; Damping = 40 %
Quarter ping-pong    | Time =#0.44; Feedback = 45 %; Mix = 25 %; Ping-pong = on; Damping = 35 %
Slapback             | Time =#0.06; Feedback = 8 %; Mix = 30 %; Ping-pong = off; Damping = 20 %
Dub tail             | Time =#0.56; Feedback = 70 %; Mix = 30 %; Ping-pong = on; Damping = 70 %
Half-note wash       | Time =#0.69; Feedback = 60 %; Mix = 22 %; Ping-pong = on; Damping = 60 %
Vocal throw          | Time =#0.44; Feedback = 30 %; Mix = 20 %; Ping-pong = off; Damping = 55 %
One-bar repeat       | Time =#0.94; Feedback = 40 %; Mix = 25 %; Ping-pong = off; Damping = 30 %

[Reverb]
Small room           | Room = 30 %; Damping = 55 %; Width = 80 %; Mix = 18 %; Dry = 100 %; Predelay = 5 ms
Vocal plate          | Room = 55 %; Damping = 35 %; Width = 100 %; Mix = 22 %; Dry = 100 %; Low cut = 200 Hz; Predelay = 30 ms
Large hall           | Room = 85 %; Damping = 45 %; Width = 100 %; Mix = 25 %; Dry = 100 %; Low cut = 120 Hz; Predelay = 25 ms
Dark chamber         | Room = 65 %; Damping = 80 %; Width = 90 %; Mix = 22 %; Dry = 100 %; High cut = 4.0 kHz
Bright ambience      | Room = 40 %; Damping = 15 %; Width = 100 %; Mix = 15 %; Dry = 100 %; Low cut = 300 Hz
Drum room            | Room = 35 %; Damping = 50 %; Width = 70 %; Mix = 20 %; Dry = 100 %; Low cut = 150 Hz; High cut = 8.0 kHz
Huge space           | Room = 98 %; Damping = 30 %; Width = 100 %; Mix = 35 %; Dry = 90 %; Low cut = 150 Hz; Predelay = 60 ms
Wet only (send)      | Room = 70 %; Damping = 45 %; Width = 100 %; Mix = 100 %; Dry = 0 %; Low cut = 150 Hz

[Limiter]
Safety ceiling       | Ceiling = -0.3 dB; Gain = 0 dB; Release = 80 ms
Loud master          | Ceiling = -0.5 dB; Gain = 6 dB; Release = 120 ms
Gentle glue          | Ceiling = -1.0 dB; Gain = 2 dB; Release = 250 ms
Drum smash           | Ceiling = -1.0 dB; Gain = 10 dB; Release = 40 ms
Broadcast -1 dB      | Ceiling = -1.0 dB; Gain = 3 dB; Release = 150 ms

[Filter]
Low-pass, warm       | Type = Low-pass; Cutoff = 4000 Hz; Reso. = Q 0.71; Mix = 100 %
Low-pass, dark       | Type = Low-pass; Cutoff = 900 Hz; Reso. = Q 0.9; Mix = 100 %
Resonant low-pass    | Type = Low-pass; Cutoff = 1200 Hz; Reso. = Q 5; Mix = 100 %
High-pass, thin      | Type = High-pass; Cutoff = 400 Hz; Reso. = Q 0.71; Mix = 100 %
Rumble cut           | Type = High-pass; Cutoff = 40 Hz; Reso. = Q 0.71; Mix = 100 %
Radio band           | Type = Band-pass; Cutoff = 1500 Hz; Reso. = Q 1.2; Mix = 100 %
Wah peak             | Type = Band-pass; Cutoff = 800 Hz; Reso. = Q 6; Mix = 70 %

[Distortion]
Warm saturation      | Drive = 6 dB; Tone = 9000 Hz; Mix = 100 %; Output = -3 dB
Crunch               | Drive = 15 dB; Tone = 6000 Hz; Mix = 100 %; Output = -6 dB
Fuzz                 | Drive = 30 dB; Tone = 3500 Hz; Mix = 100 %; Output = -9 dB
Parallel grit        | Drive = 20 dB; Tone = 5000 Hz; Mix = 35 %; Output = -3 dB
Bass drive           | Drive = 12 dB; Tone = 2500 Hz; Mix = 60 %; Output = -4 dB
Lo-fi radio          | Drive = 18 dB; Tone = 1800 Hz; Mix = 100 %; Output = -6 dB

[Chorus]
Subtle widen         | Rate = 0.3 Hz; Depth = 2.0 ms; Mix = 30 %; Feedback = 0 %
Classic chorus       | Rate = 0.8 Hz; Depth = 3.5 ms; Mix = 50 %; Feedback = 10 %
Lush pad             | Rate = 0.25 Hz; Depth = 6.0 ms; Mix = 55 %; Feedback = 20 %
Vibrato-ish          | Rate = 4.5 Hz; Depth = 2.5 ms; Mix = 100 %; Feedback = 0 %
Metallic flange      | Rate = 0.15 Hz; Depth = 1.0 ms; Mix = 50 %; Feedback = 60 %

[Utility]
Unity                | Gain = 0 dB; Balance = center; L -> L = 1.00; R -> L = 0.00; L -> R = 0.00; R -> R = 1.00
Mono                 | L -> L = 0.50; R -> L = 0.50; L -> R = 0.50; R -> R = 0.50
Swap left / right    | L -> L = 0.00; R -> L = 1.00; L -> R = 1.00; R -> R = 0.00
Left only            | L -> L = 1.00; R -> L = 0.00; L -> R = 1.00; R -> R = 0.00
Right only           | L -> L = 0.00; R -> L = 1.00; L -> R = 0.00; R -> R = 1.00
Phase flip           | L -> L = -1.00; R -> L = 0.00; L -> R = 0.00; R -> R = -1.00
Side only            | L -> L = 0.50; R -> L = -0.50; L -> R = -0.50; R -> R = 0.50
-6 dB pad            | Gain = -6 dB
+6 dB boost          | Gain = 6 dB

[Lo-fi]
Light grit           | Rate = 22050 Hz; Bits = 12.0 bits; Mix = 60 %
Retro sampler        | Rate = 14700 Hz; Bits = 12.0 bits; Mix = 100 %
8-bit console        | Rate = 11025 Hz; Bits = 8.0 bits; Mix = 100 %
Crushed              | Rate = 6300 Hz; Bits = 6.0 bits; Mix = 80 %
Phone line           | Rate = 8820 Hz; Bits = 10.0 bits; Mix = 100 %

[Crossover]
Low band (< 200 Hz)  | High-pass = off; Low-pass = on; LP cutoff = 200 Hz; LP slope = 24 dB/oct
Mid band             | High-pass = on; HP cutoff = 200 Hz; HP slope = 24 dB/oct; Low-pass = on; LP cutoff = 2500 Hz; LP slope = 24 dB/oct
High band (> 2.5 kHz)| High-pass = on; HP cutoff = 2500 Hz; HP slope = 24 dB/oct; Low-pass = off
Rumble cut           | High-pass = on; HP cutoff = 35 Hz; HP slope = 24 dB/oct; Low-pass = off
Band-limit (radio)   | High-pass = on; HP cutoff = 300 Hz; HP slope = 12 dB/oct; Low-pass = on; LP cutoff = 3500 Hz; LP slope = 12 dB/oct

[Pitch shift]
Octave down          | Semitones = -12 st; Cents = 0 ct; Mix = 100 %
Octave up            | Semitones = 12 st; Cents = 0 ct; Mix = 100 %
Fifth up harmony     | Semitones = 7 st; Mix = 40 %
Fourth down harmony  | Semitones = -5 st; Mix = 40 %
Thicken (detune)     | Semitones = 0 st; Cents = 12 ct; Mix = 40 %
Sub octave blend     | Semitones = -12 st; Mix = 35 %

[Frequency shifter]
Subtle shimmer       | Shift = 3 Hz; Mix = 30 %; Stereo = 50 %
Inharmonic up        | Shift = 120 Hz; Mix = 50 %; Stereo = 0 %
Inharmonic down      | Shift = -90 Hz; Mix = 50 %; Stereo = 0 %
Wide phasing         | Shift = 0.8 Hz; Mix = 50 %; Stereo = 100 %

[Rhythmic envelope]
Sidechain pump       | Period = 1 beats; Points = 3; P1 pos = 0 %; P1 level = 0 %; P1 tension = 50 %; P2 pos = 40 %; P2 level = 100 %; P2 tension = 30 %; P3 pos = 100 %; P3 level = 100 %; P3 tension = 50 %
Soft pump            | Period = 1 beats; Points = 3; P1 pos = 0 %; P1 level = 35 %; P1 tension = 50 %; P2 pos = 55 %; P2 level = 100 %; P2 tension = 35 %; P3 pos = 100 %; P3 level = 100 %; P3 tension = 50 %
Half-time pump       | Period = 2 beats; Points = 3; P1 pos = 0 %; P1 level = 0 %; P1 tension = 50 %; P2 pos = 35 %; P2 level = 100 %; P2 tension = 30 %; P3 pos = 100 %; P3 level = 100 %; P3 tension = 50 %
Swell in             | Period = 4 beats; Points = 2; P1 pos = 0 %; P1 level = 10 %; P1 tension = 50 %; P2 pos = 100 %; P2 level = 100 %; P2 tension = 70 %
Eighth chop          | Period = 0.5 beats; Points = 4; P1 pos = 0 %; P1 level = 100 %; P1 tension = 50 %; P2 pos = 45 %; P2 level = 100 %; P2 tension = 50 %; P3 pos = 55 %; P3 level = 0 %; P3 tension = 50 %; P4 pos = 100 %; P4 level = 0 %; P4 tension = 50 %

[Volume gate]
Sixteenth trance     | Step 1 = 100 %; Step 2 = 0 %; Step 3 = 100 %; Step 4 = 0 %; Step 5 = 100 %; Step 6 = 0 %; Step 7 = 100 %; Step 8 = 0 %; Step 9 = 100 %; Step 10 = 0 %; Step 11 = 100 %; Step 12 = 0 %; Step 13 = 100 %; Step 14 = 0 %; Step 15 = 100 %; Step 16 = 0 %; Step 17 = 100 %; Step 18 = 0 %; Step 19 = 100 %; Step 20 = 0 %; Step 21 = 100 %; Step 22 = 0 %; Step 23 = 100 %; Step 24 = 0 %; Step 25 = 100 %; Step 26 = 0 %; Step 27 = 100 %; Step 28 = 0 %; Step 29 = 100 %; Step 30 = 0 %; Step 31 = 100 %; Step 32 = 0 %; Mix = 100 %
Offbeat              | Step 1 = 0 %; Step 2 = 0 %; Step 3 = 100 %; Step 4 = 100 %; Step 5 = 0 %; Step 6 = 0 %; Step 7 = 100 %; Step 8 = 100 %; Step 9 = 0 %; Step 10 = 0 %; Step 11 = 100 %; Step 12 = 100 %; Step 13 = 0 %; Step 14 = 0 %; Step 15 = 100 %; Step 16 = 100 %; Step 17 = 0 %; Step 18 = 0 %; Step 19 = 100 %; Step 20 = 100 %; Step 21 = 0 %; Step 22 = 0 %; Step 23 = 100 %; Step 24 = 100 %; Step 25 = 0 %; Step 26 = 0 %; Step 27 = 100 %; Step 28 = 100 %; Step 29 = 0 %; Step 30 = 0 %; Step 31 = 100 %; Step 32 = 100 %; Mix = 100 %
Stutter build        | Step 1 = 100 %; Step 2 = 100 %; Step 3 = 100 %; Step 4 = 0 %; Step 5 = 100 %; Step 6 = 0 %; Step 7 = 100 %; Step 8 = 100 %; Step 9 = 0 %; Step 10 = 100 %; Step 11 = 100 %; Step 12 = 0 %; Step 13 = 100 %; Step 14 = 0 %; Step 15 = 100 %; Step 16 = 0 %; Step 17 = 100 %; Step 18 = 100 %; Step 19 = 100 %; Step 20 = 0 %; Step 21 = 100 %; Step 22 = 0 %; Step 23 = 100 %; Step 24 = 100 %; Step 25 = 100 %; Step 26 = 0 %; Step 27 = 100 %; Step 28 = 0 %; Step 29 = 100 %; Step 30 = 0 %; Step 31 = 100 %; Step 32 = 0 %; Mix = 100 %
Soft trance (50 %)   | Step 1 = 100 %; Step 2 = 30 %; Step 3 = 100 %; Step 4 = 30 %; Step 5 = 100 %; Step 6 = 30 %; Step 7 = 100 %; Step 8 = 30 %; Step 9 = 100 %; Step 10 = 30 %; Step 11 = 100 %; Step 12 = 30 %; Step 13 = 100 %; Step 14 = 30 %; Step 15 = 100 %; Step 16 = 30 %; Step 17 = 100 %; Step 18 = 30 %; Step 19 = 100 %; Step 20 = 30 %; Step 21 = 100 %; Step 22 = 30 %; Step 23 = 100 %; Step 24 = 30 %; Step 25 = 100 %; Step 26 = 30 %; Step 27 = 100 %; Step 28 = 30 %; Step 29 = 100 %; Step 30 = 30 %; Step 31 = 100 %; Step 32 = 30 %; Mix = 100 %
Half-bar mute        | Step 1 = 100 %; Step 2 = 100 %; Step 3 = 100 %; Step 4 = 100 %; Step 5 = 100 %; Step 6 = 100 %; Step 7 = 100 %; Step 8 = 100 %; Step 9 = 0 %; Step 10 = 0 %; Step 11 = 0 %; Step 12 = 0 %; Step 13 = 0 %; Step 14 = 0 %; Step 15 = 0 %; Step 16 = 0 %; Step 17 = 100 %; Step 18 = 100 %; Step 19 = 100 %; Step 20 = 100 %; Step 21 = 100 %; Step 22 = 100 %; Step 23 = 100 %; Step 24 = 100 %; Step 25 = 0 %; Step 26 = 0 %; Step 27 = 0 %; Step 28 = 0 %; Step 29 = 0 %; Step 30 = 0 %; Step 31 = 0 %; Step 32 = 0 %; Mix = 100 %
"##;

pub const EFFECT_BANKS_190TN: &str = r##"

[Fruity Filter]
Warm low-pass        | Cutoff = 2000 Hz; Resonance = 10 %; Low pass = 100 %; Band pass = 0 %; High pass = 0 %
Dark low-pass        | Cutoff = 600 Hz; Resonance = 20 %; Low pass = 100 %; Band pass = 0 %; High pass = 0 %
Resonant low-pass    | Cutoff = 1200 Hz; Resonance = 70 %; Low pass = 100 %; Band pass = 0 %; High pass = 0 %
Steep low-pass       | Cutoff = 1500 Hz; Resonance = 20 %; Low pass = 100 %; Band pass = 0 %; High pass = 0 %; x2 = On
Mid band-pass        | Cutoff = 1150 Hz; Resonance = 40 %; Low pass = 0 %; Band pass = 100 %; High pass = 0 %
Thin high-pass       | Cutoff = 800 Hz; Resonance = 10 %; Low pass = 0 %; Band pass = 0 %; High pass = 100 %
Notch                | Cutoff = 1000 Hz; Resonance = 30 %; Low pass = 100 %; Band pass = 0 %; High pass = 100 %

[Fruity Free Filter]
Low-pass 8 kHz       | Type = Low pass; Frequency = 8000 Hz; Q = 15 %
Low-pass 2 kHz       | Type = Low pass; Frequency = 2000 Hz; Q = 25 %
High-pass 120 Hz     | Type = High pass; Frequency = 120 Hz; Q = 15 %
Mid band-pass        | Type = Band pass; Frequency = 1200 Hz; Q = 40 %
Air shelf +4 dB      | Type = High shelf; Frequency = 8000 Hz; Q = 20 %; Gain = 4 dB
Low shelf +5 dB      | Type = Low shelf; Frequency = 120 Hz; Q = 20 %; Gain = 5 dB
Boxy cut             | Type = Peaking; Frequency = 400 Hz; Q = 35 %; Gain = -6 dB
Hum notch 60 Hz      | Type = Notch; Frequency = 60 Hz; Q = 70 %

[Parametric EQ]
Flat                 | B1 gain = 0 dB; B2 gain = 0 dB; B3 gain = 0 dB; B4 gain = 0 dB; B5 gain = 0 dB; B6 gain = 0 dB; B7 gain = 0 dB
Rumble cut           | B1 type = Low cut; B1 freq. = 35 Hz; B1 slope = 24 dB/oct
Low cut 100 Hz       | B1 type = Low cut; B1 freq. = 100 Hz; B1 slope = 24 dB/oct
Mud cut              | B3 freq. = 300 Hz; B3 gain = -4 dB; B3 Q = Q 1.00
Vocal clarity        | B1 type = Low cut; B1 freq. = 90 Hz; B3 freq. = 300 Hz; B3 gain = -3 dB; B5 freq. = 3.00 kHz; B5 gain = 3 dB; B7 gain = 2 dB
Kick punch           | B1 type = Low shelf; B1 freq. = 60 Hz; B1 gain = 4 dB; B3 freq. = 350 Hz; B3 gain = -5 dB; B5 freq. = 3.50 kHz; B5 gain = 3 dB
Bright air           | B7 type = High shelf; B7 freq. = 10.00 kHz; B7 gain = 4 dB
Warm                 | B1 type = Low shelf; B1 freq. = 150 Hz; B1 gain = 2 dB; B7 type = High shelf; B7 freq. = 8.00 kHz; B7 gain = -3 dB
Lo-fi band           | B1 type = Low cut; B1 freq. = 400 Hz; B1 slope = 24 dB/oct; B7 type = High cut; B7 freq. = 3.50 kHz; B7 slope = 24 dB/oct; B4 freq. = 1.20 kHz; B4 gain = 3 dB

[Fruity Limiter]
Safe ceiling         | Ceiling = -0.3 dB
Loud master          | Gain = 6 dB; Ceiling = -0.3 dB; Release = 85.5 ms
Gentle compressor    | Gain = 2 dB; Comp. threshold = -20 dB; Ratio = 2.5:1; Comp. attack = 7.5 ms; Comp. release = 248.2 ms; Knee = 50 %
Drum bus compressor  | Comp. threshold = -18 dB; Ratio = 4:1; Comp. attack = 10 ms; Comp. release = 120 ms; Gain = 3 dB
Vocal leveller       | Comp. threshold = -20 dB; Ratio = 2.5:1; Comp. attack = 20 ms; Comp. release = 300 ms; Knee = 60 %; Gain = 3 dB
Noise gate           | Gate threshold = -45 dB; Gate gain = -inf dB; Gate release = 120 ms

[Fruity Compressor]
Gentle glue          | Threshold = -12 dB; Ratio = 2:1; Gain = 2 dB; Attack = 30 ms; Release = 250 ms; Type = Soft
Vocal                | Threshold = -18 dB; Ratio = 3:1; Gain = 4 dB; Attack = 10 ms; Release = 150 ms; Type = Medium
Punchy drums         | Threshold = -15 dB; Ratio = 4:1; Gain = 3 dB; Attack = 25 ms; Release = 100 ms; Type = Hard
Bass control         | Threshold = -20 dB; Ratio = 5:1; Gain = 5 dB; Attack = 5 ms; Release = 200 ms; Type = Vintage
Heavy squash         | Threshold = -30 dB; Ratio = 10:1; Gain = 8 dB; Attack = 1 ms; Release = 60 ms; Type = Hard
Peak catcher         | Threshold = -6 dB; Ratio = 20:1; Gain = 0 dB; Attack = 0 ms; Release = 80 ms; Type = Hard

[Fruity Soft Clipper]
Light clip           | Threshold = -2.5 dB; Post = 0 dB
Medium clip          | Threshold = -6 dB; Post = 0 dB
Heavy clip           | Threshold = -11.8 dB; Post = 0 dB
Clip and lower       | Threshold = -11.8 dB; Post = -3.1 dB

[Fruity WaveShaper]
Gentle warmth        | Pre amp = 2 dB; Mix = 100 %; Post gain = -2 dB; Oversampling = x2
Hot drive            | Pre amp = 7 dB; Mix = 100 %; Post gain = -6 dB; Oversampling = x4
Parallel drive       | Pre amp = 7 dB; Mix = 40 %; Post gain = -2 dB; Oversampling = x2
Soft and smooth      | Pre amp = 4 dB; Mix = 100 %; Post gain = -4 dB; Smooth = On; Oversampling = x2
Low level boost      | Pre amp = -4 dB; Mix = 100 %; Post gain = 0 dB

[Fruity Chorus]
Subtle widen         | Delay = 10 ms; Depth = 3 ms; Stereo = 60 %; LFO 1 freq = 0.3 Hz; LFO 2 freq = 0.45 Hz; LFO 3 freq = 0.6 Hz
Classic chorus       | Delay = 15 ms; Depth = 8 ms; Stereo = 50 %; LFO 1 freq = 0.8 Hz; LFO 2 freq = 1.05 Hz; LFO 3 freq = 1.35 Hz
Deep slow chorus     | Delay = 22 ms; Depth = 15 ms; Stereo = 70 %; LFO 1 freq = 0.2 Hz; LFO 2 freq = 0.25 Hz; LFO 3 freq = 0.35 Hz
Fast shimmer         | Delay = 8 ms; Depth = 4 ms; Stereo = 50 %; LFO 1 freq = 2.5 Hz; LFO 2 freq = 3 Hz; LFO 3 freq = 3.5 Hz
Keep the bass mono   | Delay = 15 ms; Depth = 8 ms; Stereo = 60 %; Cross type = high; Cross cutoff = 320 Hz
Wet only             | Delay = 18 ms; Depth = 10 ms; Stereo = 80 %; Wet only = on

[Hyper Chorus]
Gentle               | Delay = 30; Feedback = 20; Mod rate = 25; Mod amount = 25; Dry/wet = 30 % wet
Lush                 | Delay = 45; Feedback = 40; Mod rate = 35; Mod amount = 50; Movement = 40; Dry/wet = 50 % wet
Wide and bright      | Delay = 35; Feedback = 30; Mod rate = 40; Mod amount = 40; High pass = 114 Hz; Dry/wet = 45 % wet
Dark and slow        | Delay = 55; Feedback = 45; Mod rate = 15; Mod amount = 60; Low pass = 3963 Hz; Dry/wet = 50 % wet
Fast wobble          | Delay = 25; Feedback = 25; Mod rate = 80; Mod amount = 35; Dry/wet = 40 % wet

[Vintage Chorus]
Mode 1 subtle        | Mode = Chorus 1; Wet/dry mix = 35 % wet
Mode 2 wide          | Mode = Chorus 2; Wet/dry mix = 50 % wet
Both modes           | Mode = Chorus 1; Link Chorus 1&2 = on; Wet/dry mix = 50 % wet
Slow custom          | Mode = custom; LFO speed = 0.25 Hz; Delay time 1 = 2.5 ms; Delay time 2 = 7.5 ms; Wet/dry mix = 50 % wet
Vibrato              | Mode = custom; LFO speed = 5.5 Hz; LFO wave = sine; Delay time 1 = 1.5 ms; Delay time 2 = 2.5 ms; Wet/dry mix = 100 % wet
Quiet tape-like      | Mode = Chorus 2; Hiss = off; Wet/dry mix = 45 % wet; Feedback = 0.20

[Fruity Flanger]
Slow jet             | Delay = 1.25 ms; Depth = 3.33 ms; Rate = 0.161 Hz; Feed = 60 %; Dry = 70 %; Wet = 60 %
Gentle sweep         | Delay = 1.25 ms; Depth = 2 ms; Rate = 0.3 Hz; Feed = 25 %; Dry = 80 %; Wet = 50 %
Fast flutter         | Delay = 0.5 ms; Depth = 1.25 ms; Rate = 2 Hz; Feed = 30 %; Dry = 70 %; Wet = 60 %
Metallic             | Delay = 3.33 ms; Depth = 1 ms; Rate = 0.2 Hz; Feed = 80 %; Dry = 60 %; Wet = 70 %
Chorus-like          | Delay = 7.5 ms; Depth = 3.33 ms; Rate = 0.6 Hz; Feed = 10 %; Dry = 80 %; Wet = 60 %
Wide stereo          | Delay = 1.25 ms; Depth = 3.33 ms; Rate = 0.25 Hz; Phase = 180°; Feed = 40 %; Dry = 70 %; Wet = 60 %

[Fruity Flangus]
Light flange         | Order = 3; Depth = 2.0 ms; Speed = 40 %; Delay = 1.6 ms; Spread = 80 %; Cross = -25 %; Dry =#0.875; Wet =#0.875
Thick chorus         | Order = 7; Depth = 5.7 ms; Speed = 30 %; Delay = 8.2 ms; Spread = 100 %; Cross = 0 %; Dry =#0.875; Wet =#0.875
Fast vibe            | Order = 4; Depth = 2.0 ms; Speed = 90 %; Delay = 1.6 ms; Spread = 100 %; Cross = -50 %; Dry =#0.875; Wet =#0.875
Deep sweep           | Order = 5; Depth = 12.5 ms; Speed = 25 %; Delay = 1.6 ms; Spread = 100 %; Cross = 50 %; Dry =#0.875; Wet =#0.875
Wide doubler         | Order = 2; Depth = 2.0 ms; Speed = 20 %; Delay = 23.2 ms; Spread = 100 %; Cross = 0 %; Dry =#0.875; Wet =#0.875

[Fruity Phaser]
Slow and gentle      | Sweep freq. = 0.108 Hz; Min depth = 10 %; Max depth = 70 %; Stages = 6; Feedback = 30 %; Dry-wet = 50 % wet; Out gain = 0 dB
Classic swirl        | Sweep freq. = 0.358 Hz; Min depth = 10 %; Max depth = 90 %; Stages = 8; Feedback = 50 %; Dry-wet = 50 % wet; Out gain = 0 dB
Deep resonant        | Sweep freq. = 0.149 Hz; Min depth = 0 %; Max depth = 100 %; Stages = 12; Feedback = 75 %; Freq. range = large; Dry-wet = 50 % wet; Out gain = 0 dB
Fast wobble          | Sweep freq. = 1.342 Hz; Min depth = 20 %; Max depth = 80 %; Stages = 6; Feedback = 40 %; Dry-wet = 50 % wet; Out gain = 0 dB
Wide stereo          | Sweep freq. = 0.202 Hz; Min depth = 10 %; Max depth = 80 %; Stereo = 180°; Stages = 8; Feedback = 40 %; Dry-wet = 50 % wet; Out gain = 0 dB
Subtle movement      | Sweep freq. = 0.076 Hz; Min depth = 20 %; Max depth = 60 %; Stages = 4; Feedback = 20 %; Dry-wet = 75 % wet; Out gain = 0 dB

[Vintage Phaser]
Slow sweep           | LFO speed = 15 %; Feedback = 40 %; Mix = 50 %
Medium swirl         | LFO speed = 35 %; Feedback = 55 %; Mix = 50 %
Fast vibe            | LFO speed = 70 %; Feedback = 30 %; Mix = 50 %; Sine = sine
Deep resonance       | LFO speed = 20 %; Feedback = 80 %; Mix = 50 %; Min freq. = 52 Hz; Max freq. = 3658 Hz
High sparkle         | LFO speed = 30 %; Feedback = 50 %; Mix = 50 %; Min freq. = 593 Hz; Max freq. = 6709 Hz
Stereo spin          | LFO speed = 25 %; Feedback = 45 %; Mix = 50 %; L/R phase = 50 %

[Fruity Delay 2]
Short slap           | Input volume = 100 %; Dry = 100 %; Feedback = 10 %; Time = 1:00; Mode = Normal; Cutoff = 80 %
Eighth echo          | Input volume = 80 %; Dry = 100 %; Feedback = 35 %; Time = 2:00; Mode = Normal; Cutoff = 70 %
Dotted eighth        | Input volume = 80 %; Dry = 100 %; Feedback = 40 %; Time = 3:00; Mode = Normal; Cutoff = 65 %
Quarter ping-pong    | Input volume = 70 %; Dry = 100 %; Feedback = 45 %; Time = 4:00; Mode = Ping pong; Cutoff = 70 %
Wide inverted        | Input volume = 70 %; Dry = 100 %; Feedback = 35 %; Time = 3:00; Mode = Invert; Stereo offset = 15.3 ms; Cutoff = 80 %
Dark long tail       | Input volume = 60 %; Dry = 100 %; Feedback = 70 %; Time = 6:00; Mode = Ping pong; Cutoff = 35 %

[Fruity Delay 3]
Slapback             | Delay type = Fake stereo; Time =#0.0623; Feedback = 15 %; Cutoff = 85 %; Wet = 60 %; Dry = 100 %
Eighth echo          | Delay type = True stereo; Time =#0.1245; Feedback = 40 %; Cutoff = 75 %; Wet = 50 %; Dry = 100 %
Dotted eighth        | Delay type = True stereo; Time =#0.1868; Feedback = 45 %; Cutoff = 70 %; Wet = 50 %; Dry = 100 %
Quarter ping-pong    | Delay type = Ping pong; Time =#0.249; Feedback = 50 %; Cutoff = 70 %; Wet = 50 %; Dry = 100 %
Warm tape echo       | Delay type = True stereo; Time =#0.1868; Feedback = 55 %; Mod amount = 15 %; Cutoff = 55 %; Distortion = 15 %; Wet = 50 %; Dry = 100 %
Diffuse space        | Delay type = True stereo; Time =#0.249; Feedback = 60 %; Diffusion = 70 %; Diffusion spread = 50 %; Cutoff = 60 %; Wet = 45 %; Dry = 100 %
Lo-fi echo           | Delay type = True stereo; Time =#0.1245; Feedback = 45 %; Rate reduce = 30 %; Bit reduce = 40 %; Wet = 50 %; Dry = 100 %
Band-pass echo       | Delay type = Ping pong; Time =#0.1868; Feedback = 50 %; Filter mode = Band pass; Cutoff = 55 %; Resonance = 30 %; Wet = 55 %; Dry = 100 %

[Reeverb 2]
Small room           | Room size = 20; Decay = 0.6 s; Predelay =#0; Wet = 25 %; Early ref. = 60 %; High damping = 8.0 kHz; Dry = 100 %
Medium room          | Room size = 40; Decay = 1.2 s; Wet = 30 %; Early ref. = 50 %; High damping = 6.0 kHz; Dry = 100 %
Bright plate         | Room size = 35; Decay = 1.8 s; Diffusion = 100; Wet = 30 %; Early ref. = 20 %; High damping = 14.0 kHz; High cut = off; Dry = 100 %
Large hall           | Room size = 85; Decay = 3.5 s; Predelay =#0.03; Wet = 35 %; Early ref. = 40 %; High damping = 5.5 kHz; Dry = 100 %
Dark space           | Room size = 70; Decay = 4.5 s; Wet = 35 %; Early ref. = 30 %; High damping = 2.0 kHz; High cut = 3.0 kHz; Dry = 100 %
Vocal ambience       | Room size = 30; Decay = 1.0 s; Predelay =#0.04; Low cut = 200 Hz; Wet = 25 %; Early ref. = 40 %; Dry = 100 %
Wide shimmerless     | Room size = 60; Decay = 2.5 s; Stereo sep. = 40; Mod depth = 30 %; Wet = 35 %; Dry = 100 %

[Reeverb]
Small room           | Room size = 20; Decay = 0.6 s; Wet = 20 %; High damping = 8.0 kHz; Dry = 100 %
Medium room          | Room size = 40; Decay = 1.2 s; Wet = 25 %; High damping = 6.0 kHz; Dry = 100 %
Large hall           | Room size = 85; Decay = 3.5 s; Predelay = 31 ms; Wet = 30 %; High damping = 5.5 kHz; Dry = 100 %
Warm chamber         | Room size = 50; Decay = 2.0 s; Color = Warm; Wet = 25 %; Dry = 100 %
Bright space         | Room size = 45; Decay = 1.6 s; Color = Bright; High damping = off; Wet = 25 %; Dry = 100 %
Vocal ambience       | Room size = 30; Decay = 1.0 s; Predelay = 31 ms; Low cut = 200 Hz; Wet = 20 %; Dry = 100 %

[LuxeVerb]
Small room           | Decay = 0.79 s; Size = 6 m; Pre-delay = 3.4 ms; Brightness = 0.70; Dry level = -0.7 dB; Wet level = -14.1 dB
Vocal plate          | Decay = 1.81 s; Size = 15 m; Pre-delay = 36.5 ms; Brightness = 0.85; Input low cut = 125 Hz; Dry level = -0.7 dB; Wet level = -10.4 dB
Concert hall         | Decay = 3.53 s; Size = 40 m; Pre-delay = 21.5 ms; Brightness = 0.60; Dry level = -0.7 dB; Wet level = -10.4 dB
Dark cathedral       | Decay = 7.64 s; Size = 76 m; Pre-delay = 36.5 ms; Brightness = 0.30; Dry level = -0.7 dB; Wet level = -14.1 dB
Ambient wash         | Decay = 11.56 s; Size = 51 m; Pre-delay = 55.3 ms; Brightness = 0.50; Mod amount = 0.40; Dry level = -3.8 dB; Wet level = -7.0 dB
Tight drum space     | Decay = 0.50 s; Size = 10 m; Brightness = 0.75; Input low cut = 234 Hz; Dry level = -0.7 dB; Wet level = -18.1 dB

[Fruity PanOMatic]
Slow auto-pan        | LFO target = Pan; LFO shape = Sine; LFO amount = 60 %; LFO speed = 5.59 s
Fast auto-pan        | LFO target = Pan; LFO shape = Triangle; LFO amount = 80 %; LFO speed = 0.66 s
Tremolo              | LFO target = Volume; LFO shape = Sine; LFO amount = 50 %; LFO speed = 0.31 s
Choppy gate          | LFO target = Volume; LFO shape = Square; LFO amount = 70 %; LFO speed = 0.31 s
Soft left            | Pan = 50% L; LFO target = Off
Soft right           | Pan = 50% R; LFO target = Off

[Fruity Balance]
Centre               | Balance = Centre; Volume = 0 dB
Left 50 %            | Balance = 50% L; Volume = 0 dB
Right 50 %           | Balance = 50% R; Volume = 0 dB
Quieter -6 dB        | Balance = Centre; Volume = -6 dB
Louder +3 dB         | Balance = Centre; Volume = 3 dB

[Fruity Blood Overdrive]
Light crunch         | Pre band = 30 %; Color = 50 %; Pre amp = 25 %; x100 = Off; Post filter = 30 %; Post gain = 80 %
Warm drive           | Pre band = 50 %; Color = 35 %; Pre amp = 45 %; x100 = Off; Post filter = 50 %; Post gain = 70 %
Bright edge          | Pre band = 60 %; Color = 75 %; Pre amp = 40 %; x100 = Off; Post filter = 20 %; Post gain = 70 %
Heavy fuzz           | Pre band = 50 %; Color = 50 %; Pre amp = 60 %; x100 = On; Post filter = 60 %; Post gain = 35 %
Bass grit            | Pre band = 20 %; Color = 25 %; Pre amp = 35 %; x100 = Off; Post filter = 60 %; Post gain = 75 %

[Fruity Fast Dist]
Soft warmth          | Pre amp = 0 dB; Threshold = 8; Type = A; Mix = 50 %; Post gain = -2 dB
Crunch               | Pre amp = 5.6 dB; Threshold = 5; Type = A; Mix = 100 %; Post gain = -6 dB
Hard clip            | Pre amp = 8 dB; Threshold = 3; Type = B; Mix = 100 %; Post gain = -8 dB
Parallel grit        | Pre amp = 8 dB; Threshold = 4; Type = B; Mix = 35 %; Post gain = -3.1 dB
Fuzz                 | Pre amp = 11 dB; Threshold = 2; Type = A; Mix = 100 %; Post gain = -12.7 dB

[Stereo Shaper]
Mono                 | R > L = 100 %; Left = 100 %; Right = 100 %; L > R = 100 %
Swap left and right  | R > L = 100 %; Left = 0 %; Right = 0 %; L > R = 100 %
Wider                | R > L = -25 %; Left = 100 %; Right = 100 %; L > R = -25 %
Narrower             | R > L = 30 %; Left = 100 %; Right = 100 %; L > R = 30 %
Haas widen           | Delay = R 15.3 ms
Side only            | R > L = -100 %; Left = 100 %; Right = 100 %; L > R = -100 %

[Stereo Enhancer]
Subtle width         | Separation = 25 %
Wide                 | Separation = 50 %
Extra wide           | Separation = 75 %; Phase offset = R 15.3 ms
Mono-ish             | Separation = -60 %
Haas right           | Phase offset = R 15.3 ms

[Transient Processor]
More attack          | Attack = 50 %; Release = 0 %; Gain = 0 dB
Softer attack        | Attack = -50 %; Release = 0 %; Gain = 0 dB
More sustain         | Attack = 0 %; Release = 50 %; Gain = 0 dB
Tighter drums        | Attack = 40 %; Release = -50 %; Gain = 0 dB
Punch and drive      | Attack = 60 %; Drive = 30 %; Release = -20 %; Gain = -2 dB
Highs only shaping   | Attack = 50 %; Release = -30 %; Split freq. = 564.7 Hz; Split balance = 100% Dry/100% Wet

[Pitch Shifter]
Octave up            | Pitch = 12 st; Mix = 100 %; Channel = left + right
Octave down          | Pitch = -12 st; Mix = 100 %; Channel = left + right
Fifth up blend       | Pitch = 7 st; Mix = 40 %; Channel = left + right
Fourth down blend    | Pitch = -5 st; Mix = 40 %; Channel = left + right
Thicken (detune)     | Pitch = 0.12 st; Mix = 50 %; Channel = left + right
Deeper voice         | Pitch = -3 st; Formant = -2 st; Mix = 100 %; Channel = left + right
Brighter voice       | Pitch = 2 st; Formant = 2 st; Mix = 100 %; Channel = left + right

[Squeeze]
Gentle grit          | Volume = 120; Mix = 64; Steps =#0.55
Bit crunch           | Volume = 120; Mix = 128; Steps =#0.75
Gated chop           | Volume = 120; Mix = 128; Impact =#0.75; Preserve =#0.75; Amount =#0
Stutter gate         | Volume = 120; Mix = 128; Impact =#0.6; Preserve =#0.8; Amount =#0.3
Filtered crunch      | Volume = 120; Mix = 110; Steps =#0.6; Filter = 1; Filter type = 1; Cutoff =#0.45; Resonance =#0.55
Hard squeeze         | Volume = 100; Mix = 128; Steps =#0.85

[Vocoder]
Classic 16 bands     | Bands = 16; Order = 2; Listen = mix; Wet = 1.00
Detailed 32 bands    | Bands = 32; Order = 2; Listen = mix; Wet = 1.00
Lo-fi 8 bands        | Bands = 8; Order = 1; Listen = mix; Wet = 1.00
Smooth pad           | Bands = 32; Order = 3; Attack = 50 ms; Release = 300 ms; Listen = mix; Wet = 1.00
Formant up           | Bands = 32; Formant = 400 ct; Listen = mix; Wet = 1.00

[Effector]
Light distortion     | Type = Distort; Wet = 50 %; X = 30 %; Y = 50 %
Lo-fi crush          | Type = Lo-fi; Wet = 100 %; X = 60 %; Y = 40 %
Slow flanger         | Type = Flanger; Wet = 60 %; X = 50 %; Y = 50 %; Mod X = +25 %
Phaser sweep         | Type = Phaser; Wet = 70 %; X = 50 %; Y = 60 %; Mod X = +25 %
Filter wah           | Type = Filter; Wet = 100 %; X = 50 %; Y = 60 %; Mod X = +25 %
Short delay          | Type = Delay; Wet = 40 %; X = 40 %; Y = 40 %
Small reverb         | Type = Reverb; Wet = 35 %; X = 40 %; Y = 50 %
Stereo widen         | Type = Stereo; Wet = 100 %; X = 70 %; Y = 50 %

[Emphasizer]
Gentle               | Input gain = 3 dB; Emphasis = 30 %; Soft clipping = Soft; Output = -1 dB
Present              | Input gain = 6 dB; Emphasis = 80 %; Soft clipping = Soft; Output = -3.1 dB
Loud                 | Input gain = 6 dB; Emphasis = 70 %; Soft clipping = Soft; Output = -1 dB
Level matched        | Input gain = 0 dB; Emphasis = 60 %; Soft clipping = Soft; Level matching = On; Output = 0 dB

[Emphasis]
Transparent ceiling  | Mode = Versatile; Input gain = 0 dB; Emphasis = 50 %; Ceiling = -0.20 dB
Louder               | Mode = Loud; Input gain = 6 dB; Emphasis = 75 %; Ceiling = -0.20 dB
Transient focus      | Mode = Transient; Input gain = 9 dB; Emphasis = 60 %; Ceiling = -0.20 dB
Steady and smooth    | Mode = Steady; Input gain = 9 dB; Emphasis = 60 %; Ceiling = -0.20 dB
Soft clip            | Mode = Versatile; Input gain = 6 dB; Hardness = 2; Emphasis = 50 %; Ceiling = -0.50 dB

[Fruity Multiband Compressor]
Gentle mastering     | High threshold = -12 dB; High ratio = 25 %; Mid threshold = -12 dB; Mid ratio = 25 %; Low threshold = -12 dB; Low ratio = 25 %
Tight low end        | Low threshold = -24 dB; Low ratio = 70 %; Low attack = 25.1 ms; Mid mode = bypass; High mode = bypass
Tame harsh highs     | High threshold = -24 dB; High ratio = 60 %; High crossover = 5321 Hz; Mid upper crossover = 5321 Hz; Low mode = bypass; Mid mode = bypass
Vocal control        | Mid threshold = -20 dB; Mid ratio = 50 %; Mid lower crossover = 160 Hz; Low crossover = 160 Hz; High threshold = -18 dB; High ratio = 40 %
Loud and limited     | High threshold = -20 dB; Mid threshold = -20 dB; Low threshold = -20 dB; Limiter = on; Output gain = 2 dB

[Frequency Splitter]
Two bands at 500 Hz  | 3 bands = 2; Low/mid freq. = 500 Hz
Low boost            | Low level = 3 dB
High lift            | High level = 3 dB
Scoop the mids       | Mid level = -3 dB
Steep three bands    | Low/mid slope = 48 dB/oct; Mid/high slope = 48 dB/oct

[Hardcore]
Overdrive            | Box 1 pedal = Distortion; Box 1 knob 1 = 35 %; Box 1 knob 4 = 55 %; Cabinet = Model C; Output level = -6 dB
Heavy distortion     | Box 1 pedal = Distortion; Box 1 knob 1 = 75 %; Box 1 knob 3 = 30 %; Box 2 pedal = Noise Gate; Box 2 knob 3 = 40 %; Cabinet = Model F; Output level = -10 dB
Tube warmth          | Box 1 pedal = Tubedrive; Box 1 knob 1 = 55 %; Box 1 knob 2 = 50 %; Box 1 knob 3 = 30 %; Output level = -3 dB
Clean chorus         | Box 1 pedal = Compressor; Box 1 knob 1 = 60 %; Box 1 knob 2 = 40 %; Box 2 pedal = Chorus; Box 2 knob 1 = 50 %; Box 2 knob 2 = 30 %; Box 2 knob 3 = 50 %
Flanged lead         | Box 1 pedal = Distortion; Box 1 knob 1 = 50 %; Box 2 pedal = Flanger; Box 2 knob 1 = 40 %; Box 2 knob 2 = 25 %; Box 2 knob 3 = 50 %; Cabinet = Model H; Output level = -8 dB
Echo and room        | Box 1 pedal = Delay; Box 1 knob 1 = 40 %; Box 1 knob 2 = 45 %; Box 1 knob 3 = 40 %; Box 2 pedal = Reverb; Box 2 knob 1 = 50 %; Box 2 knob 2 = 50 %; Box 2 knob 3 = 30 %
Phased crunch        | Box 1 pedal = Distortion; Box 1 knob 1 = 40 %; Box 2 pedal = Phaser; Box 2 knob 1 = 30 %; Box 2 knob 2 = 50 %; Box 2 knob 3 = 50 %; Box 2 knob 4 = 60 %; Cabinet = Model K; Output level = -6 dB

[Transmitter]
Punchy transients    | Transient effect = Saturation; Transient saturation drive = 9 dB; Sustain effect = Off; Transient level = 2.8 dB; Sustain level = -9 dB
Airy sustain         | Transient effect = Off; Sustain effect = Diffusion; Sustain diffusion mix = 60 %; Sustain diffusion delay = 1.00 s; Transient level = 2.8 dB; Sustain level = 2.8 dB
Transient echo       | Transient effect = Delay; Transient delay time = 0.250 s; Transient delay feedback = 30 %; Transient delay mix = 50 %; Sustain effect = Off; Transient level = 2.8 dB; Sustain level = 2.8 dB
Warm body            | Transient effect = Off; Sustain effect = Saturation; Sustain saturation drive = 4.5 dB; Sustain saturation warmth = 60 %; Transient level = 0 dB; Sustain level = -3 dB
Bouncy hits          | Transient effect = Bounce; Transient bounce mix = 60 %; Sustain effect = Off; Transient level = 2.8 dB; Sustain level = 2.8 dB
Blurred sustain      | Transient effect = Off; Sustain effect = Blur; Transient level = 2.8 dB; Sustain level = 0 dB

[Transporter]
Gentle reverse       | Reverse probability = 25 %; Dry level = 0.0 dB; Loop A level = -12.7 dB; Loop B level = -12.7 dB
Octave sparkle       | Octave shift probability = 50 %; Octave down/up probability = 75 %; Dry level = 0.0 dB; Loop A level = -12.7 dB; Loop B level = -12.7 dB
Wide drift           | Spread / auto-pan = 75 %; Reverse probability = 20 %; Dry level = 0.0 dB; Loop A level = -6.0 dB; Loop B level = -6.0 dB
Tempo slices         | Loop mode = Tempo; Tempo length = 1/8; Reverse probability = 30 %; Dry level = 0.0 dB; Loop A level = -6.0 dB; Loop B level = -6.0 dB
Bouncing loops       | Loop mode = Bouncing; Bouncing rate = 0.50; Dry level = 0.0 dB; Loop A level = -6.0 dB; Loop B level = -12.7 dB

[Fruity Love Philter]
Low-pass             | Unit 1 cutoff = 35 %; Unit 1 resonance = 20 %
Resonant low-pass    | Unit 1 cutoff = 40 %; Unit 1 resonance = 75 %
Band-pass            | Unit 1 cutoff = 50 %; Unit 1 resonance = 40 %; Unit 1 low = 0 %; Unit 1 band = 100 %
High-pass            | Unit 1 cutoff = 45 %; Unit 1 resonance = 20 %; Unit 1 low = 0 %; Unit 1 high = 100 %
Panned filter        | Unit 1 cutoff = 45 %; Unit 1 resonance = 30 %; Unit 1 pan =#0.3

[Fruity Delay Bank]
Single echo          | {B1 Time} = 960; {B1 Feedback level} = 40; {B1 Mode} = 1
Dotted echo          | {B1 Time} = 1440; {B1 Feedback level} = 55; {B1 Mode} = 1; {B1 Filter 1 type} = 1; {B1 Filter 1 cutoff} = 45871; {B1 Filter 1 gain} = 128
Ping-pong quarter    | {B1 Time} = 1920; {B1 Feedback level} = 60; {B1 Mode} = 3
Short slap           | {B1 Time} = 480; {B1 Feedback level} = 10; {B1 Mode} = 1
Two-tap rhythm       | {B1 Time} = 960; {B1 Feedback level} = 30; {B1 Mode} = 1; {B2 On} = 1; {B2 Time} = 1440; {B2 Feedback level} = 30; {B2 Mode} = 1; {B2 Output volume} = 100
Wide stereo echo     | {B1 Time} = 1440; {B1 Feedback level} = 45; {B1 Mode} = 1; {B1 Stereo offset} = 256

[Multiband Delay]
Lows late            | Delay scale = 40 %; Mix =#0.75; {Bank 1 delay 1} = 322122546; {Bank 1 delay 2} = 268435456; {Bank 1 delay 3} = 214748364; {Bank 1 delay 4} = 161061273; {Bank 1 delay 5} = 107374182; {Bank 1 delay 6} = 53687091
Highs late           | Delay scale = 40 %; Mix =#0.75; {Bank 1 delay 11} = 53687091; {Bank 1 delay 12} = 107374182; {Bank 1 delay 13} = 161061273; {Bank 1 delay 14} = 214748364; {Bank 1 delay 15} = 268435456; {Bank 1 delay 16} = 322122546
Spectral smear       | Delay scale = 20 %; Mix =#0.75; {Bank 1 delay 2} = 107374182; {Bank 1 delay 4} = 214748364; {Bank 1 delay 6} = 107374182; {Bank 1 delay 8} = 214748364; {Bank 1 delay 10} = 107374182; {Bank 1 delay 12} = 214748364; {Bank 1 delay 14} = 107374182; {Bank 1 delay 16} = 214748364
Stereo band spread   | {Bank 1 pan 2} = 268435456; {Bank 1 pan 4} = 805306368; {Bank 1 pan 6} = 268435456; {Bank 1 pan 8} = 805306368; {Bank 1 pan 10} = 268435456; {Bank 1 pan 12} = 805306368; {Bank 1 pan 14} = 268435456; {Bank 1 pan 16} = 805306368
Echoing bands        | Delay scale = 60 %; Feedback = 40 %; Mix =#0.75; {Bank 1 delay 5} = 429496728; {Bank 1 delay 9} = 536870910; {Bank 1 delay 13} = 644245092
Cascading echo       | Delay scale = 50 %; Feedback = 30 %; Mix =#0.7; {Bank 1 delay 1} = 67108864; {Bank 1 delay 3} = 134217728; {Bank 1 delay 5} = 201326592; {Bank 1 delay 7} = 268435456; {Bank 1 delay 9} = 335544320; {Bank 1 delay 11} = 402653184; {Bank 1 delay 13} = 469762048; {Bank 1 delay 15} = 536870912

[Vocodex]
Clear voice          | {Bands} = 48; {Order} = 2
Robotic              | {Bands} = 16; {Order} = 1; {Release} = 2000
Smooth               | {Bands} = 64; {Order} = 3; {Release} = 5000
Wide ensemble        | {Unison} = 2; {Unison pitch} = 300; {Unison pan} = 200
Whisper              | {Noise} = 6400; {Car level} = 0

"##;
