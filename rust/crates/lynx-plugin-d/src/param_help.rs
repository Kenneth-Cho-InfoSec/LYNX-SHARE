//! One-sentence descriptions of the controls of LYNX's own engines (port of `src/core/ParamHelp.cpp`).
//!
//! The texts are LYNX's own words. The lookup tries the engine's own wording first, then the shared one, then the
//! name without a band / voice / side / section prefix ("B2 ratio", "V1 pan", "Time L", "Early size") or suffix.
//!
//! `summary` names a mode through `lynx_effect_registry::format_effect_param`. The registry keeps the oracle's exact
//! text only at five sample values (0, .25, .5, .75, 1, at 120 bpm): between them a numeric text is interpolated and
//! an enum / composite text (every mode parameter of the kinds below) takes the nearest sample. So the summary is
//! exact at those five values, and between them it can only say what one of the neighbouring samples says: at the
//! midpoints (.125, .375, .625, .875) it switches to the next sample. A mode parameter with more than five real
//! positions (several positions share one sample) can therefore be named as a neighbouring mode there, and its
//! description can differ from the C++ text between the samples. The Ember Classic style is not sampled: its five
//! texts are chosen by `style_of` exactly as in C++.

use lynx_core::song::mixer::EffectKind;
use lynx_effect_registry as fx;

/// The line shown while no control is under the mouse: the engine's mode (or style / type) and what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The mode parameter (−1: the engine has none).
    pub param: i32,
    /// What this mode is.
    pub text: Option<&'static str>,
    /// A second clause (a variant: "brighter", "with a drifting pitch").
    pub detail: Option<&'static str>,
}

impl Default for Summary {
    fn default() -> Self {
        Self { param: -1, text: None, detail: None }
    }
}

/// Lower case, trailing spaces and dots dropped, and a dot inside a word dropped ("Comp. threshold" -> "comp threshold").
fn fold(s: &str) -> String {
    let mut r: Vec<char> = s.chars().map(|c| c.to_ascii_lowercase()).collect();
    while r.last().is_some_and(|c| *c == ' ' || *c == '.') {
        r.pop();
    }
    let mut out = String::new();
    for (i, &c) in r.iter().enumerate() {
        if !(c == '.' && (i + 1 == r.len() || r[i + 1] == ' ')) {
            out.push(c);
        }
    }
    out
}

fn lookup(kind: EffectKind, key: &str) -> Option<&'static str> {
    if let Some(&(_, _, text)) = OWN.iter().find(|&&(k, n, _)| k == kind && n == key) {
        return Some(text);
    }
    SHARED.iter().find(|&&(n, _)| n == key).map(|&(_, text)| text)
}

/// The name without one prefix / suffix (a band, voice, side or section), or "" when nothing can be dropped.
fn shorter(s: &str) -> String {
    let b = s.as_bytes();
    if s.len() > 3 && (b[0] == b'b' || b[0] == b'v') && b[1].is_ascii_digit() && b[2] == b' ' {
        return s[3..].to_owned();
    }
    if s.len() > 4 && s.starts_with("sc") && b[2].is_ascii_digit() && b[3] == b' ' {
        return s[4..].to_owned();
    }
    if s.len() > 2 && b[0].is_ascii_digit() && b[1] == b' ' {
        return s[2..].to_owned();
    }
    for prefix in ["echo ", "early ", "late ", "reverb ", "comp ", "gate "] {
        if s.starts_with(prefix) && s.len() > prefix.len() {
            return s[prefix.len()..].to_owned();
        }
    }
    if s.len() > 2 && (s.ends_with(" l") || s.ends_with(" r")) {
        return s[..s.len() - 2].to_owned();
    }
    String::new()
}

fn is_note_name(s: &str) -> bool {
    const NAMES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];
    NAMES.contains(&s)
}

/// What a named mode is, from the words in its name (the reverbs' and echoes' mode names are descriptive).
fn from_name(kind: EffectKind, name: &str) -> Summary {
    let mut s = Summary::default();
    let reverb = matches!(
        kind,
        EffectKind::EpochVerb | EffectKind::Atrium | EffectKind::FoilPlate | EffectKind::Halo | EffectKind::Horizon
    );
    if reverb {
        if name.contains("cathedral") || name.contains("nave") {
            s.text = Some("a very large stone space: a long, dark tail");
        } else if name.contains("hall") {
            s.text = Some("a concert hall: a slow build-up and a long, smooth tail");
        } else if name.contains("plate") {
            s.text = Some("a plate: dense from the first moment, bright, no distinct early echoes");
        } else if name.contains("chamber") {
            s.text = Some("a chamber: a dense, warm tail with few distinct echoes");
        } else if name.contains("room") {
            s.text = Some("a room: early reflections close to the source and a short tail");
        } else if name.contains("ambience") {
            s.text = Some("mostly early reflections: room sound without a long tail");
        } else if name.contains("gated") {
            s.text = Some("a dense tail that stops abruptly");
        } else if name.contains("freeze") {
            s.text = Some("an almost endless tail that builds up slowly");
        } else if name.contains("space") {
            s.text = Some("a space larger than any real room: long, diffuse and moving");
        } else if name.contains("mono") {
            s.text = Some("a mono reverb: the tail stays in the middle");
        } else if name.contains("stereo") {
            s.text = Some("a stereo reverb; the bigger the space, the wider and slower the tail");
        }
        if name.contains("bright") {
            s.detail = Some("brighter than the plain version");
        } else if name.contains("dark") {
            s.detail = Some("darker than the plain version");
        } else if name.contains("grit") {
            s.detail = Some("with the grain of early digital units");
        } else if name.contains("smooth") {
            s.detail = Some("smoother, with no grain");
        } else if name.contains("drift") {
            s.detail = Some("with a slowly drifting pitch");
        } else if name.contains("chorus") {
            s.detail = Some("with a chorused tail");
        } else if name.contains("random") {
            s.detail = Some("with randomly moving reflections");
        } else if name.contains("vintage") {
            s.detail = Some("with the character of older digital units");
        } else if name.contains("deep") || name.contains("vast") || name.contains("distant") {
            s.detail = Some("very large and far away");
        } else if name.contains("dense") {
            s.detail = Some("denser than the plain version");
        } else if name.contains("mirror") {
            s.detail = Some("with strong, mirror-like early reflections");
        }
        if s.text.is_none() && name.contains("wide") {
            s.text = Some("a wide stereo reverb");
        } else if s.text.is_none() && name.contains("dense") {
            s.text = Some("a dense, close reverb");
            s.detail = None;
        } else if s.text.is_none() && name.contains("bright") {
            s.text = Some("a bright reverb");
            s.detail = None;
        }
        if kind == EffectKind::FoilPlate && s.text.is_none() {
            s.text = Some("a plate of this metal: each has its own brightness, density and decay");
        }
        return s;
    }
    if kind == EffectKind::Echoform {
        if name.contains("hi-fi") {
            s.text = Some("a clean tape machine: full-range repeats with a little wow");
        } else if name.contains("tape") {
            s.text = Some("a tape echo: darker repeats with wow, flutter and saturation");
        } else if name.contains("lo-fi") {
            s.text = Some("a lo-fi echo: reduced bandwidth and bit depth");
        } else if name.contains("bucket") {
            s.text = Some("a bucket-brigade echo: each repeat darker and grainier");
        } else if name.contains("analog") {
            s.text = Some("an analog echo: warm repeats with a soft high cut");
        } else if name.contains("digital") {
            s.text = Some("a digital echo: precise repeats with a gentle filter");
        } else if name.contains("clean") {
            s.text = Some("clean repeats, unchanged");
        } else if name.contains("phaser") {
            s.text = Some("repeats through a phaser");
        } else if name.contains("shifter") {
            s.text = Some("each repeat is frequency-shifted");
        } else if name.contains("pitch") {
            s.text = Some("each repeat is pitch-shifted");
        } else if name.contains("reverse") {
            s.text = Some("the repeats play backwards");
        } else if name.contains("detune") {
            s.text = Some("slightly detuned repeats for width");
        }
        return s;
    }
    if kind == EffectKind::Orbit {
        if name.contains("zero") {
            s.text = Some("a through-zero flanger: the sweep passes the dry signal for a deep jet sound");
        } else if name.contains("rise") {
            s.text = Some("a flanger whose sweep rises (and falls) like a barber-pole");
        } else if name.contains("doubler") {
            s.text = Some("a doubler: a second, slightly moving copy of the signal");
        } else if name.contains("ensemble") || name.contains("symphonic") {
            s.text = Some("an ensemble: several chorus voices for a wide, lush sound");
        } else if name.contains("tri") || name.contains("octo") {
            s.text = Some("a multi-voice chorus");
        }
        return s;
    }
    if kind == EffectKind::ApexLimiter {
        if name.contains("clean") {
            s.text = Some("the most transparent limiting, for small amounts");
        } else if name.contains("glue") {
            s.text = Some("gentle limiting that holds a mix together");
        } else if name.contains("punch") {
            s.text = Some("keeps the attack of drums and transients");
        } else if name.contains("dynamic") {
            s.text = Some("keeps as much of the dynamics as possible");
        } else if name.contains("dense") {
            s.text = Some("dense, even limiting for a full sound");
        } else if name.contains("loud") {
            s.text = Some("the loudest result, with audible density");
        } else if name.contains("bus") {
            s.text = Some("for groups and buses");
        } else if name.contains("safe") {
            s.text = Some("a safety limiter: only catches the overs");
        }
        return s;
    }
    if kind == EffectKind::KilnChannel {
        if name.contains("british e") {
            s.text = Some("the classic British large-format desk: tight, forward mids");
        } else if name.contains("british g") {
            s.text = Some("the later British desk: cleaner, a little brighter");
        } else if name.contains("american a") {
            s.text = Some("the American desk: thick lows, a warm push");
        } else if name.contains("british n") {
            s.text = Some("the British boutique desk: silky top, rich harmonics");
        } else if name.contains("y") {
            s.text = Some("a modern desk with heavy colour and noise");
        } else if name.contains("tube") {
            s.text = Some("a tube desk: round, dark, the most noise");
        }
        return s;
    }
    if kind == EffectKind::Ember {
        if name.contains("tube") {
            s.text = Some("tube saturation: soft, mostly even harmonics");
        } else if name.contains("tape") {
            s.text = Some("tape saturation: rounded peaks, odd harmonics");
        } else if name.contains("transistor") {
            s.text = Some("transistor saturation: a harder, brighter edge");
        } else if name.contains("fuzz") {
            s.text = Some("fuzz: heavy clipping");
        }
    }
    s
}

/// A kind's own line when the mode's name says nothing.
fn kind_summary(kind: EffectKind) -> Option<&'static str> {
    match kind {
        EffectKind::Nebula => Some("one of the delay networks: each has its own density, build-up and decay"),
        EffectKind::CrestCompressor => {
            Some("the compressor's character: how it reacts to peaks and how it recovers")
        }
        EffectKind::SentryGate => Some("how the gate opens and closes"),
        _ => None,
    }
}

/// What the control does; `None` when there is no text. `param` is the parameter's name.
pub fn describe(kind: EffectKind, param: &str) -> Option<&'static str> {
    if param.is_empty() {
        return None;
    }
    let mut key = fold(param);
    // LYNX Tune's note switches ("C", "C# bypass")
    if kind == EffectKind::LynxTune {
        if is_note_name(&key) {
            return lookup(kind, "note");
        }
        if key.len() > 7 && key.ends_with(" bypass") && is_note_name(&key[..key.len() - 7]) {
            return lookup(kind, "note bypass");
        }
    }
    for _ in 0..4 {
        if key.is_empty() {
            break;
        }
        if let Some(text) = lookup(kind, &key) {
            return Some(text);
        }
        key = shorter(&key);
    }
    None
}

/// The parameter that names an engine's mode / type / style (−1 = none).
pub fn mode_param(kind: EffectKind) -> i32 {
    let name = match kind {
        EffectKind::EpochVerb | EffectKind::Nebula | EffectKind::Echoform | EffectKind::Orbit => "Mode",
        EffectKind::Atrium | EffectKind::FoilPlate => "Type",
        EffectKind::Halo | EffectKind::Horizon => "Reverb mode",
        EffectKind::Ember | EffectKind::CrestCompressor | EffectKind::SentryGate | EffectKind::ApexLimiter => "Style",
        EffectKind::KilnChannel => "Console",
        _ => return -1,
    };
    fx::param_from_name(kind, name).map_or(-1, |i| i as i32)
}

/// Ember Classic's five styles: the index of a 0..1 value (`emberclassic::styleOf`).
fn style_of(v: f32) -> usize {
    ((v.clamp(0.0, 1.0) * 4.0).round() as i32).clamp(0, 4) as usize
}

/// The line shown while no control is under the mouse.
pub fn summary(kind: EffectKind, params: &[f32]) -> Summary {
    // Ember's Classic voicing has its own one-screen panel and its own five styles.
    if kind == EffectKind::Ember {
        let voicing = fx::param_from_name(kind, "Voicing");
        let classic_style = fx::param_from_name(kind, "Classic style");
        if let (Some(voicing), Some(classic_style)) = (voicing, classic_style)
            && params.get(voicing).copied().unwrap_or(0.0) > 0.5
        {
            const TEXTS: [&str; 5] = [
                "a tape preamp: warm, rounded, the gentlest of the five",
                "a vintage console channel: bright and forward",
                "a transformer console input: thick, punchy mids",
                "a triode valve: smooth, rich even harmonics",
                "a pentode valve: the most aggressive, with an edge",
            ];
            return Summary {
                param: classic_style as i32,
                text: Some(TEXTS[style_of(params.get(classic_style).copied().unwrap_or(0.0))]),
                detail: None,
            };
        }
    }
    let p = mode_param(kind);
    if p < 0 {
        return Summary::default();
    }
    let value = params.get(p as usize).copied().unwrap_or(0.0);
    let name = fx::format_effect_param(kind, p as usize, value, 120.0).to_lowercase();
    let mut s = from_name(kind, &name);
    s.param = p;
    if s.text.is_none() {
        s.text = kind_summary(kind);
    }
    s
}
const SHARED: &[(&str, &str)] = &[
    ("mix", "Balance between the dry signal and the effect"),
    ("dry", "Level of the unprocessed signal mixed back in"),
    ("output", "Output level"),
    ("input", "Level going into the effect"),
    ("trim", "Output trim after everything else"),
    ("gain", "Gain"),
    ("level", "Level"),
    ("width", "Stereo width of the effect: 0 = mono"),
    ("phase", "Inverts the polarity"),
    ("voicing", "Which model the engine follows: LYNX SHARE's own or the one matched to a reference"),
    ("matched", "Uses the model matched to the reference instead of LYNX SHARE's own"),
    ("law", "Measured: the model fitted to the reference; classic: the one of projects saved before it"),
    ("oversampling", "Processes at a higher rate: less aliasing, more CPU"),
    ("auto gain", "Keeps the loudness about the same while the effect is changed"),
    ("listen", "Plays only what the effect removes or reacts to"),
    ("lookahead", "Looks ahead in the signal so the effect can react before a peak (adds latency)"),
    ("predelay", "Time before the reverb starts"),
    ("decay", "How long the reverb takes to die away"),
    ("size", "Size of the space; larger spaces build up more slowly"),
    ("mod rate", "Speed of the modulation that keeps the tail moving"),
    ("mod depth", "Amount of modulation: chorus-like movement in the tail"),
    ("high cut", "Removes the effect's highs above this frequency"),
    ("low cut", "Removes the effect's lows below this frequency"),
    ("bass mult", "Decay of the lows relative to the mids (above 1 = longer)"),
    ("bass xover", "Where the lows end for the bass multiplier"),
    ("high mult", "Decay of the highs relative to the mids (below 1 = shorter)"),
    ("high xover", "Where the highs start for the high multiplier"),
    ("high shelf", "How much the highs are damped inside the reverb"),
    ("high freq", "Where the damping of the highs starts"),
    ("early diffusion", "Density of the first reflections: low = audible echoes, high = smooth"),
    ("late diffusion", "Density of the tail: low = grainy, high = smooth"),
    ("diffusion", "Smears the repeats into a wash"),
    ("diffusion size", "Length of the smearing"),
    ("color", "Character of the era the algorithm imitates"),
    ("colour", "Bright or dark tone"),
    ("mode", "The algorithm: each mode is a different space or effect"),
    ("type", "The kind of room or plate"),
    ("reverb mode", "The kind of reverb"),
    ("early/late", "Balance between the early reflections and the tail"),
    ("cross", "How much the left and right sides feed each other"),
    ("send", "How much of the early reflections feed the tail"),
    ("space", "Feeds the early reflections back for a bigger, longer space"),
    ("low eq freq", "Frequency of the low shelf"),
    ("low eq gain", "Boost or cut of the lows"),
    ("high eq freq", "Frequency of the high shelf"),
    ("high eq gain", "Boost or cut of the highs"),
    ("feedback", "How much of the output is fed back: more repeats, a longer tail"),
    ("density", "From discrete echoes (low) to a dense reverb (high)"),
    ("warp", "Bends the delay lines against each other for an evolving tail"),
    ("clear", "Empties the delay network at once"),
    ("delay", "Delay time"),
    ("time", "Delay time in milliseconds"),
    ("note", "Delay time as a note value at the project tempo"),
    ("sync", "Delay time in milliseconds or as a note value (straight, dotted, triplet)"),
    ("shift", "Pitch or frequency shift of every repeat"),
    ("shift mode", "Which voices the shifter adds (up, up and down, none)"),
    ("shift detune", "Small detune added to the shifted repeats"),
    ("pitch", "Pitch shift of the repeats in semitones"),
    ("pitch detune", "Fine detune of the pitch-shifted repeats in cents"),
    ("style", "The effect's character"),
    ("spread", "Offsets the two sides in time for width"),
    ("spacing", "Spacing of the four taps"),
    ("drive", "Saturation of the repeats"),
    ("age", "Wear of the machine the mode imitates (noise, darkening)"),
    ("wow", "Slow pitch wobble of a tape transport"),
    ("flutter", "Fast pitch wobble of a tape transport"),
    ("ducking", "Turns the echoes down while you play"),
    ("pairs", "Ping-pong in pairs: each left echo is repeated right at full level"),
    ("hybrid", "The hybrid echo loop of the delay this engine stands in for"),
    ("rate", "Speed of the modulation"),
    ("depth", "Amount of modulation"),
    ("manual", "Offset of the modulated delay"),
    ("taps", "How many delay taps a side"),
    ("stereo", "Mono or stereo repeats (stereo: the right side shifts the other way)"),
    ("slope", "How the taps' levels fall from the first to the last"),
    ("skew", "Moves the taps towards the start or the end of the delay"),
    ("random", "Random variation of the tap times"),
    ("tap gain", "Level of the taps against each other"),
    ("diffusion rate", "Speed of the modulation inside the diffuser"),
    ("diffusion depth", "Amount of modulation inside the diffuser"),
    ("diffusion on", "Switches the diffuser on"),
    ("crossover", "Frequency below which the signal stays unmodulated"),
    ("detune rate", "Speed of the slow detune"),
    ("detune depth", "Amount of the slow detune"),
    ("vibrato rate", "Speed of the vibrato"),
    ("vibrato depth", "Amount of the vibrato"),
    ("over-mod", "Pushes the modulation past its normal range (can sound unstable)"),
    ("drive in", "Saturation before the delay lines"),
    ("drive out", "Saturation after the delay lines"),
    ("drive on", "Switches the saturation on"),
    ("drive post", "Saturates after the delay lines instead of before"),
    ("noise", "Adds the noise of an old analog unit"),
    ("rotate", "Rotates the taps around the stereo field"),
    ("smoothing", "Rounds off the modulation's corners"),
    ("half speed", "Halves every modulation rate"),
    ("threshold", "Level above which the effect starts working"),
    ("ratio", "How strongly the level beyond the threshold is changed"),
    ("attack", "How fast the effect reacts once the signal crosses the threshold"),
    ("range", "The most the effect may turn the signal down"),
    ("knee", "How gradually the effect starts around the threshold: 0 = at once"),
    ("release", "How fast the effect lets go once the signal falls"),
    ("hold", "Time the effect stays engaged before it starts to release"),
    ("auto release", "Release that follows the material: fast on peaks, slow on long notes"),
    ("makeup", "Gain after the compression"),
    ("external sc", "Uses the side-chain input instead of the signal itself as the trigger"),
    ("sc listen", "Plays the side-chain signal (after its filters) so you hear what triggers the effect"),
    ("stereo link", "How much both sides share one detector: 100 % = the image stays put"),
    ("expand", "Expands instead of compressing: quiet parts get quieter"),
    ("character", "Adds the colour of analog circuits"),
    ("solo", "Plays only this band"),
    ("on", "Switches this band on or off"),
    ("bypass", "Bypasses this band; its settings are kept"),
    ("state", "Normal, solo or mute for this band"),
    ("crossover 1", "Split frequency between band 1 and band 2"),
    ("crossover 2", "Split frequency between band 2 and band 3"),
    ("crossover 3", "Split frequency between band 3 and band 4"),
    ("crossover slope", "Steepness of the band splits"),
    ("bands", "How many frequency bands are processed separately"),
    ("freq", "Centre or corner frequency of the band"),
    ("q", "Bandwidth: high values affect a narrow range"),
    ("shape", "Filter shape of the band (bell, shelf, cut, notch...)"),
    ("placement", "Where the band works: both sides, left, right, mid or side"),
    ("pan", "Stereo position"),
    ("tone", "Tilts the tone towards dark or bright"),
    ("bass", "Boost or cut of the band's lows after the saturation"),
    ("mid", "Boost or cut of the band's mids after the saturation"),
    ("treble", "Boost or cut of the band's highs after the saturation"),
    ("presence", "Boost or cut of the band's presence range after the saturation"),
    ("fb freq", "Centre of the feedback band"),
    ("dynamics", "Compresses (left) or expands (right) the band after the drive"),
];

const OWN: &[(EffectKind, &str, &str)] = &[
    (EffectKind::EpochVerb, "mode", "The reverb algorithm: halls, rooms, plates, chambers and unreal spaces"),
    (EffectKind::EpochVerb, "color", "The era of the algorithm: 1970s = dark and grainy, 1980s = brighter, Now = full range"),
    (EffectKind::EpochVerb, "attack", "How the reverb builds up: low = immediate, high = a slow swell"),
    (EffectKind::EpochVerb, "size", "Size of the space; also sets how dense the tail gets"),
    (EffectKind::Atrium, "type", "The kind of room, chamber or space"),
    (EffectKind::Atrium, "early/late", "Depth: balance between the early reflections (close) and the tail (far)"),
    (EffectKind::Atrium, "late size", "Size of the tail's space"),
    (EffectKind::Atrium, "early size", "Length of the early reflections"),
    (EffectKind::Atrium, "diffusion", "Density of the reflections: low = grainy, high = smooth"),
    (EffectKind::FoilPlate, "type", "The plate's metal: each one has its own brightness, density and decay"),
    (EffectKind::FoilPlate, "size", "Size of the plate: larger plates sound deeper"),
    (EffectKind::FoilPlate, "width", "Stereo width of the plate: 0 = mono, above 100 % = wider than the speakers"),
    (EffectKind::FoilPlate, "view", "Full: every control of the plate; Plate: the one-knob panel of the Little Plate role (Low Cut, Decay, Mod, Mix)"),
    (EffectKind::FoilPlate, "infinite", "Holds the plate's tail for ever (the decay at its top): play into it to layer, switch off to let it fade"),
    (EffectKind::Nebula, "mode", "The delay network: from clean echoes to huge, slowly building reverbs"),
    (EffectKind::Nebula, "delay", "Base time of the delay network; long times give echoes, short ones a reverb"),
    (EffectKind::Nebula, "feedback", "How long the network keeps sounding"),
    (EffectKind::Nebula, "density", "From separate echoes (low) to a smooth wash (high)"),
    (EffectKind::Nebula, "width", "Stereo width: negative values swap the sides"),
    (EffectKind::Halo, "shift", "Pitch shift inside the reverb's feedback: each pass climbs (shimmer)"),
    (EffectKind::Halo, "feedback", "How much of the shifted tail is fed back: more shimmer, a longer tail"),
    (EffectKind::Halo, "diffusion", "Density of the reverb: low = grainy echoes, high = smooth"),
    (EffectKind::Halo, "reverb mode", "Mono or stereo reverb, and how big the stereo space is"),
    (EffectKind::Halo, "shift mode", "Which shifted voices feed the tail (up, up and down, bright, none)"),
    (EffectKind::Halo, "color", "Bright or dark tail"),
    (EffectKind::Horizon, "echo mode", "The echo's character (clean, tape, analog, reverse...); only its own controls are shown"),
    (EffectKind::Horizon, "reverb mode", "The reverb's space after (or before) the echo"),
    (EffectKind::Horizon, "attack", "How the reverb builds up: low = immediate, high = a slow swell"),
    (EffectKind::Horizon, "routing", "Order of the two effects: echo into reverb, or reverb into echo"),
    (EffectKind::Horizon, "echo level", "Level of the echo; 0 = reverb only"),
    (EffectKind::Horizon, "reverb level", "Level of the reverb"),
    (EffectKind::Horizon, "echo detune", "Detune of the echo's repeats in cents"),
    (EffectKind::Horizon, "color", "Overall tone: bright, neutral, dark or vintage"),
    (EffectKind::SpiralEcho, "shift", "Frequency shift of every repeat: the echoes spiral up or down"),
    (EffectKind::SpiralEcho, "delay", "Time between the repeats"),
    (EffectKind::SpiralEcho, "stereo", "Mono or stereo repeats (stereo: the right side shifts the other way)"),
    (EffectKind::Orbit, "mode", "The modulation effect: flangers, chorus, doubler, ensemble"),
    (EffectKind::Orbit, "manual", "Base delay of the flanger or chorus the modulation sweeps around"),
    (EffectKind::Orbit, "feedback", "Resonance of the modulated delay: higher = more metallic"),
    (EffectKind::LatticeMod, "delay", "Delay of the modulated taps"),
    (EffectKind::LatticeMod, "depth", "Amount of the taps' modulation"),
    (EffectKind::LatticeMod, "width", "Stereo spread of the taps"),
    (EffectKind::LatticeMod, "spread", "How far the taps are spread in time"),
    (EffectKind::LatticeMod, "colour", "Tone of the modulated signal"),
    (EffectKind::LatticeMod, "sync", "Locks the modulation to the project tempo"),
    (EffectKind::LatticeMod, "delay sync", "Sets the delay to a note value at the project tempo: straight, dotted or triplet (up to 2.75 s)"),
    (EffectKind::LatticeMod, "input pan", "What enters the taps: stereo, swapped sides, or the mono sum to both, the left or the right"),
    (EffectKind::Echoform, "mode", "The machine the echo imitates (tape, bucket brigade, digital, lo-fi, pitch...)"),
    (EffectKind::Echoform, "style", "Echo layout: single, ratio, four taps, dual or ping-pong"),
    (EffectKind::Echoform, "ratio", "Time of the second echo as a share of the first"),
    (EffectKind::Echoform, "output", "Level of the echoes"),
    (EffectKind::Echoform, "rhythm", "Rhythm echo: a pattern of evenly spaced taps that the feedback repeats every Length"),
    (EffectKind::Echoform, "repeats", "Slots in the rhythm pattern (the first one is the input itself)"),
    (EffectKind::Echoform, "decay", "How much quieter the last tap of the pattern is than the first"),
    (EffectKind::Echoform, "length", "Length of the rhythm pattern in beats; the feedback replays it"),
    (EffectKind::Echoform, "rhythm edit", "Where the rhythm taps sit: evenly spaced, each at its own time (Free) or snapped to the grid"),
    (EffectKind::Echoform, "rhythm grid", "The note value the taps snap to in the Grid edit"),
    (EffectKind::Echoform, "input level", "Level into the echoes only (the dry signal is not touched): hotter drives the loop harder"),
    (EffectKind::Echoform, "fb balance", "Feedback of the left side against the right side"),
    (EffectKind::Echoform, "diffusion post", "Diffusion inside the loop (each repeat smears more) or only on the echoes' way out"),
    (EffectKind::Echoform, "mod shape", "Wave of the modulation: sine, triangle, square, saw or random"),
    (EffectKind::Echoform, "mod sync", "Locks the modulation rate to a note value of the tempo"),
    (EffectKind::Echoform, "loop bass", "Low shelf inside the loop: every repeat gets darker or fuller"),
    (EffectKind::Echoform, "loop mid", "Mid bell inside the loop: every repeat gets more or less of the middle"),
    (EffectKind::Echoform, "loop treble", "High shelf inside the loop: every repeat gets brighter or duller"),
    (EffectKind::Echoform, "rhythm shape", "How Decay spreads over the taps: falling, rising, a swell, a fade or a late drop"),
    (EffectKind::RidgeStrip, "input", "Level into the channel strip"),
    (EffectKind::RidgeStrip, "hpf", "High-pass filter: removes rumble below this frequency"),
    (EffectKind::RidgeStrip, "lpf", "Low-pass filter: removes hiss above this frequency"),
    (EffectKind::RidgeStrip, "lf gain", "Boost or cut of the low band"),
    (EffectKind::RidgeStrip, "lf freq", "Frequency of the low band"),
    (EffectKind::RidgeStrip, "lf bell", "Low band as a bell instead of a shelf"),
    (EffectKind::RidgeStrip, "lmf gain", "Boost or cut of the low-mid band"),
    (EffectKind::RidgeStrip, "lmf freq", "Frequency of the low-mid band"),
    (EffectKind::RidgeStrip, "lmf q", "Bandwidth of the low-mid band"),
    (EffectKind::RidgeStrip, "hmf gain", "Boost or cut of the high-mid band"),
    (EffectKind::RidgeStrip, "hmf freq", "Frequency of the high-mid band"),
    (EffectKind::RidgeStrip, "hmf q", "Bandwidth of the high-mid band"),
    (EffectKind::RidgeStrip, "hf gain", "Boost or cut of the high band"),
    (EffectKind::RidgeStrip, "hf freq", "Frequency of the high band"),
    (EffectKind::RidgeStrip, "hf bell", "High band as a bell instead of a shelf"),
    (EffectKind::RidgeStrip, "eq curve", "The EQ's character: the brown (gentle) or the black (steeper, with cut) console curves"),
    (EffectKind::RidgeStrip, "eq on", "Switches the EQ section on"),
    (EffectKind::RidgeStrip, "ratio", "Compression ratio; at the minimum the compressor is off"),
    (EffectKind::RidgeStrip, "comp threshold", "Level above which the compressor works"),
    (EffectKind::RidgeStrip, "comp release", "How fast the compressor lets go"),
    (EffectKind::RidgeStrip, "fast attack", "A fast attack instead of the automatic one"),
    (EffectKind::RidgeStrip, "gate range", "How far the gate or expander turns the signal down"),
    (EffectKind::RidgeStrip, "gate threshold", "Level below which the gate closes"),
    (EffectKind::RidgeStrip, "gate release", "How fast the gate closes"),
    (EffectKind::RidgeStrip, "gate fast", "A fast gate attack"),
    (EffectKind::RidgeStrip, "expander", "Gentle expander instead of a gate"),
    (EffectKind::RidgeStrip, "dynamics on", "Switches the dynamics section on"),
    (EffectKind::RidgeStrip, "order", "Dynamics before or after the EQ"),
    (EffectKind::RidgeStrip, "filters to sc", "The filters shape only the dynamics' side chain"),
    (EffectKind::RidgeStrip, "comp mix", "Parallel compression: blends the uncompressed signal back in"),
    (EffectKind::RidgeStrip, "eq to sc", "The filters and the EQ shape only what the dynamics hear (de-essing, frequency-conscious compression); the audio keeps neither"),
    (EffectKind::RidgeStrip, "filter split", "The filters go before the dynamics, even when the EQ is after them"),
    (EffectKind::RidgeStrip, "drive in", "Switches the drive section on: saturation at the end of the strip, before the output"),
    (EffectKind::RidgeStrip, "drive model", "The kind of saturation: a soft clipper, five console channels, a tube stage or a guitar / bass amp"),
    (EffectKind::RidgeStrip, "drive amount", "How hard the model is driven; the consoles and the clipper keep the level, the amps get louder"),
    (EffectKind::RidgeStrip, "drive input", "Level into the drive: more distortion without changing the drive"),
    (EffectKind::RidgeStrip, "drive trim", "Level after the drive"),
    (EffectKind::RidgeStrip, "drive mix", "Blends the clean signal back in"),
    (EffectKind::RidgeStrip, "vocal strip", "The vocal channel strip: de-esser, de-ploser, three-band EQ and compander in any order"),
    (EffectKind::RidgeStrip, "process order", "The order of the four vocal modules"),
    (EffectKind::RidgeStrip, "de-esser", "Turns down sibilance: the highs when they get loud compared with the rest of the voice"),
    (EffectKind::RidgeStrip, "de-ess threshold", "How strong the highs must be, compared with the whole voice, before the de-esser works"),
    (EffectKind::RidgeStrip, "de-ess freq", "The frequency above which the de-esser listens"),
    (EffectKind::RidgeStrip, "de-ess split", "Split: only the highs are turned down; broadband: the whole voice"),
    (EffectKind::RidgeStrip, "de-ess lookahead", "Delays the audio 1 ms so the de-esser acts before the sibilant starts"),
    (EffectKind::RidgeStrip, "de-ess listen", "Plays only the band the de-esser acts on"),
    (EffectKind::RidgeStrip, "de-ploser", "Turns down plosives: the lows when they get loud compared with the rest of the voice"),
    (EffectKind::RidgeStrip, "de-plos threshold", "How strong the lows must be, compared with the whole voice, before the de-ploser works"),
    (EffectKind::RidgeStrip, "de-plos freq", "The frequency below which the de-ploser listens"),
    (EffectKind::RidgeStrip, "de-plos split", "Split: only the lows are turned down; broadband: the whole voice"),
    (EffectKind::RidgeStrip, "de-plos lookahead", "Delays the audio 10 ms so the de-ploser acts before the pop starts"),
    (EffectKind::RidgeStrip, "de-plos listen", "Plays only the band the de-ploser acts on"),
    (EffectKind::RidgeStrip, "vocal eq", "Switches the vocal EQ on"),
    (EffectKind::RidgeStrip, "vocal hpf", "High-pass filter with a small lift above its frequency"),
    (EffectKind::RidgeStrip, "notch", "A narrow cut (or boost) for one resonance"),
    (EffectKind::RidgeStrip, "high band", "A wide boost or cut for presence and air"),
    (EffectKind::RidgeStrip, "compander", "Expander, then compressor, make-up and drive"),
    (EffectKind::RidgeStrip, "expander threshold", "Below this level the expander turns the signal down (fully left = off)"),
    (EffectKind::RidgeStrip, "compander threshold", "Level above which the compressor works"),
    (EffectKind::RidgeStrip, "make-up", "Gain after the compressor"),
    (EffectKind::RidgeStrip, "soft knee", "A gradual start of the compression around the threshold"),
    (EffectKind::RidgeStrip, "drive", "Soft clipping after the make-up gain: warmer, louder; stronger with more make-up"),
    (EffectKind::GlowLeveler, "peak reduction", "How much the leveler turns peaks down: the main control"),
    (EffectKind::GlowLeveler, "gain", "Gain after the leveling"),
    (EffectKind::GlowLeveler, "limit", "Limit instead of compress: a harder ratio"),
    (EffectKind::GlowLeveler, "emphasis", "Makes the detector more sensitive to highs (less reduction on bass)"),
    (EffectKind::GlowLeveler, "auto makeup", "Turns the gain up as the peak reduction rises"),
    (EffectKind::GlowLeveler, "analog", "The reference's analog hum and noise (50 or 60 Hz mains), added after the gain"),
    (EffectKind::GlowLeveler, "opto law", "Measured: the reference's Limit and Auto makeup; old: the law of projects saved before round 152"),
    (EffectKind::GlowLeveler, "opto release", "Measured: the reference's attack and gain recovery; old: the timing of projects saved before round 165"),
    (EffectKind::GlowLeveler, "makeup ref", "The peak reduction where Auto makeup was switched on: the make-up follows the dial from there"),
    (EffectKind::HushDeEsser, "frequency", "Where the sibilance is detected and reduced"),
    (EffectKind::HushDeEsser, "input pan", "Balance of the input before the de-esser hears it"),
    (EffectKind::HushDeEsser, "output pan", "Balance of the output"),
    (EffectKind::HushDeEsser, "range law", "Extended: levels from silence to +36 dB, the band up to 20 kHz and the reference's stereo link"),
    (EffectKind::HushDeEsser, "link only", "Stereo link past 100 %: the share processed on the mid (or side) signal only"),
    (EffectKind::HushDeEsser, "link only side", "Which signal the processing past 100 % link acts on alone: the mid or the side"),
    (EffectKind::HushDeEsser, "threshold", "Level of sibilance above which the de-esser works"),
    (EffectKind::HushDeEsser, "range", "The most the sibilance is turned down"),
    (EffectKind::HushDeEsser, "wideband", "Turns the whole signal down instead of only the sibilant band"),
    (EffectKind::HushDeEsser, "band detector", "Detects in a band around the frequency instead of everything above it"),
    (EffectKind::HushDeEsser, "listen", "Plays only the detected sibilance"),
    (EffectKind::HushDeEsser, "allround", "For any material, not only a single voice"),
    (EffectKind::HushDeEsser, "low-pass freq", "Upper limit of the detection band"),
    (EffectKind::HushDeEsser, "lookahead time", "How far ahead the de-esser looks"),
    (EffectKind::HushDeEsser, "link mid", "Detects on the middle of the stereo image"),
    (EffectKind::HushDeEsser, "display", "What the display shows"),
    (EffectKind::Aether, "air", "Amount of air: a soft lift of the highest frequencies"),
    (EffectKind::Aether, "air freq", "Where the air starts"),
    (EffectKind::Aether, "harmonics", "Adds generated harmonics above the exciter frequency"),
    (EffectKind::Aether, "exciter freq", "Above this frequency the harmonics are generated"),
    (EffectKind::Aether, "character", "Smooth or crisp air"),
    (EffectKind::Aether, "dynamic", "The air follows the signal: less on loud, harsh moments"),
    (EffectKind::Aether, "mid air", "Air on the upper mids"),
    (EffectKind::Aether, "high air", "Air on the very top"),
    (EffectKind::KilnChannel, "input", "Level into the console model: more input drives it harder"),
    (EffectKind::KilnChannel, "output", "Level after the console model"),
    (EffectKind::KilnChannel, "console", "The console model: two British E and G channels, an American A, a British N, the Y and a tube desk"),
    (EffectKind::KilnChannel, "drive", "How hard the console's circuits are pushed: more drive, more colour and harmonics"),
    (EffectKind::KilnChannel, "noise reduction", "On: the console's hiss is left out. Off: its measured noise floor is added"),
    (EffectKind::KilnChannel, "group", "The group this channel belongs to: Group bypass on any member bypasses the whole group"),
    (EffectKind::KilnChannel, "group bypass", "Bypasses the console on every channel of the group"),
    (EffectKind::KilnChannel, "link i/o", "Links the trims: turning Input moves Output the other way, so the level stays while the drive changes"),
    (EffectKind::KilnChannel, "group i/o", "Input and Output move together on every channel of the group that has Group I/O on"),
    (EffectKind::KilnChannel, "main in", "Level into the plugin, before the console"),
    (EffectKind::KilnChannel, "main out", "Level out of the plugin, after everything"),
    (EffectKind::FretChannel, "input", "Level into the strip"),
    (EffectKind::FretChannel, "output", "Level out of the strip, after the output mix"),
    (EffectKind::FretChannel, "output mix", "Blend of the processed strip with the dry input"),
    (EffectKind::FretChannel, "phase correction", "Switches the phase correction (delay, polarity, all-pass) on"),
    (EffectKind::FretChannel, "align to", "The reference the phase is lined up with: the side chain moves both channels, Left or Right moves only the other channel"),
    (EffectKind::FretChannel, "delay in", "Switches the delay on"),
    (EffectKind::FretChannel, "delay", "Moves the signal earlier or later in time, ±20 ms, to line it up with another mic"),
    (EffectKind::FretChannel, "phase invert", "Flips the polarity"),
    (EffectKind::FretChannel, "all-pass in", "Switches the all-pass filter on: it turns the phase around its frequency without changing the tone"),
    (EffectKind::FretChannel, "all-pass freq.", "Frequency where the all-pass turns the phase"),
    (EffectKind::FretChannel, "all-pass q", "How narrow the all-pass's phase turn is"),
    (EffectKind::FretChannel, "all-pass order", "First order turns the phase 180 degrees, second order 360 degrees"),
    (EffectKind::FretChannel, "high-pass", "High-pass filter: removes rumble below this frequency"),
    (EffectKind::FretChannel, "eq in", "Switches the EQ on"),
    (EffectKind::FretChannel, "eq post", "Post puts the EQ after the compressor, Pre before it"),
    (EffectKind::FretChannel, "low-pass", "Low-pass filter: removes fizz above this frequency"),
    (EffectKind::FretChannel, "low gain", "Boost or cut of the lows"),
    (EffectKind::FretChannel, "mid freq.", "Frequency of the mid band"),
    (EffectKind::FretChannel, "mid gain", "Boost or cut of the mids"),
    (EffectKind::FretChannel, "high gain", "Boost or cut of the highs"),
    (EffectKind::FretChannel, "compressor", "Switches the compressor on"),
    (EffectKind::FretChannel, "threshold", "Level above which the compressor works"),
    (EffectKind::FretChannel, "comp. mix", "Blend of the compressed signal with the uncompressed one (parallel compression)"),
    (EffectKind::FretChannel, "auto gain", "Makes up the level the compressor takes away"),
    (EffectKind::FretChannel, "comp. mode", "How fast the compressor reacts: Fastest grabs every pick attack, Slowest rides the level"),
    (EffectKind::FretChannel, "drive in", "Switches the amp on"),
    (EffectKind::FretChannel, "amp model", "Guitar amp or bass amp"),
    (EffectKind::FretChannel, "pre-amp", "Level into the guitar amp: more pre-amp, more distortion"),
    (EffectKind::FretChannel, "guitar drive", "How hard the guitar amp is driven"),
    (EffectKind::FretChannel, "boost", "Lifts or cuts the lows into the amp"),
    (EffectKind::FretChannel, "punch", "Pushes or scoops the mids"),
    (EffectKind::FretChannel, "edge", "Adds bite and presence on top"),
    (EffectKind::FretChannel, "bass drive", "How hard the bass amp is driven"),
    (EffectKind::FretChannel, "bass punch", "Pushes the mids or softens the top"),
    (EffectKind::FretChannel, "bass shape", "Scoops the low mids for a modern bass tone"),
    (EffectKind::FretChannel, "drive mix", "Blend of the amp with the clean signal"),
    (EffectKind::FretChannel, "mono listen", "Listen in mono to check the phase"),
    (EffectKind::FretChannel, "side-chain listen", "Listen to the side-chain input (the reference)"),
    (EffectKind::FretChannel, "eq auto listen", "While you turn an EQ band's knob, hear that band alone"),
    (EffectKind::ShellChannel, "input", "Level into the strip"),
    (EffectKind::ShellChannel, "gate", "Switches the gate on"),
    (EffectKind::ShellChannel, "gate attack", "How fast the gate opens"),
    (EffectKind::ShellChannel, "gate hold", "How long the gate stays open after the signal falls"),
    (EffectKind::ShellChannel, "gate release", "How fast the gate closes"),
    (EffectKind::ShellChannel, "gate open", "Level that opens the gate"),
    (EffectKind::ShellChannel, "gate close", "Level under which the gate closes"),
    (EffectKind::ShellChannel, "gate range", "How far the gate turns the signal down when closed"),
    (EffectKind::ShellChannel, "shaper gain", "Sensitivity of the transient shaper"),
    (EffectKind::ShellChannel, "shaper speed", "How short the attacks it picks out are"),
    (EffectKind::ShellChannel, "shaper amount", "How much the attacks are lifted (or softened)"),
    (EffectKind::ShellChannel, "transient shaper", "Switches the transient shaper on"),
    (EffectKind::ShellChannel, "shaper invert", "Softens the attacks instead of lifting them"),
    (EffectKind::ShellChannel, "shaper listen", "Listen to the change alone"),
    (EffectKind::ShellChannel, "high enhancer", "Switches the high-frequency enhancer on"),
    (EffectKind::ShellChannel, "high freq.", "Where the high enhancer's lift starts"),
    (EffectKind::ShellChannel, "high drive", "How strong the high enhancer is"),
    (EffectKind::ShellChannel, "high amount", "How much of the high enhancer is added"),
    (EffectKind::ShellChannel, "low enhancer", "Switches the low-frequency enhancer on"),
    (EffectKind::ShellChannel, "low freq.", "Up to where the low enhancer lifts"),
    (EffectKind::ShellChannel, "low drive", "How strong the low enhancer is"),
    (EffectKind::ShellChannel, "low amount", "How much of the low enhancer is added"),
    (EffectKind::ShellChannel, "listen mic", "Switches the listen-mic compressor on: a fast, heavy squash"),
    (EffectKind::ShellChannel, "narrow band", "Squashes only the mid band (a room-mic sound)"),
    (EffectKind::ShellChannel, "lmc comp", "How hard the listen-mic compressor squashes"),
    (EffectKind::ShellChannel, "lmc make-up", "Level after the listen-mic compressor"),
    (EffectKind::ShellChannel, "lmc mix", "Blend of the squashed signal with the dry one"),
    (EffectKind::ShellChannel, "output", "Level out of the strip"),
    (EffectKind::ShellChannel, "output mix", "Blend of the processed strip with the dry input"),
    (EffectKind::ShellChannel, "process order", "Order of the five modules"),
    (EffectKind::StrikeShaper, "attack", "Lifts or softens the start of each hit, at any level (no threshold)"),
    (EffectKind::StrikeShaper, "sustain", "Lengthens or shortens the tail after each hit, at any level"),
    (EffectKind::StrikeShaper, "output", "Level out of the effect"),
    (EffectKind::StrikeShaper, "guard", "A soft clipper that keeps the lifted peaks under 0 dBFS"),
    (EffectKind::StrikeShaper, "mix", "Blend of the shaped signal with the dry one (parallel processing)"),
    (EffectKind::StrikeShaper, "link", "One gain for both channels, so the stereo image stays put"),
    (EffectKind::StrikeShaper, "detect high-pass", "Keeps low notes out of the detector (a kick on a drum bus)"),
    (EffectKind::Corrode, "amount", "How far the tiny delay swings: more grit, buzz and blur on high notes"),
    (EffectKind::Corrode, "frequency", "The rate of the sine, or the centre of the noise band, that moves the delay"),
    (EffectKind::Corrode, "width", "How wide the noise band is, in octaves: wider is rougher"),
    (EffectKind::Corrode, "noise", "Blend from a pure sine (metallic sidebands) to noise (hiss and grit)"),
    (EffectKind::Corrode, "stereo", "Moves the right channel's modulation away from the left's for a wider image"),
    (EffectKind::Soundboard, "type", "The object that rings: beam, marimba bar, string, membrane, plate, pipe or tube"),
    (EffectKind::Soundboard, "tune", "The pitch of the body's first mode"),
    (EffectKind::Soundboard, "decay", "How long the body rings"),
    (EffectKind::Soundboard, "material", "Left: the high modes die first (wood); right: the low modes die first (metal, glass)"),
    (EffectKind::Soundboard, "brightness", "Tilts the modes' levels towards the highs or the lows"),
    (EffectKind::Soundboard, "hit", "Where the body is struck: changes which modes sound"),
    (EffectKind::Soundboard, "bleed", "Lets some of the dry input's highs through"),
    (EffectKind::Soundboard, "gain", "Level of the ringing body (it is limited at 0 dBFS)"),
    (EffectKind::Platter, "drive", "The overall amount of distortion: at 0 nothing is added"),
    (EffectKind::Platter, "tracing", "The stylus' tracing error: a rectified copy of a band, opposite on the two channels"),
    (EffectKind::Platter, "pinch", "The pinch effect: a second band's distortion, the same on both channels"),
    (EffectKind::Platter, "hard", "Soft: a gentle, constant colour; Hard: grit that grows with the level"),
    (EffectKind::Platter, "crackle volume", "Level of the surface crackle"),
    (EffectKind::Platter, "crackle density", "How many crackles per second"),
    (EffectKind::Timeprism, "time", "The delay time every frequency starts from"),
    (EffectKind::Timeprism, "feedback", "How much of the delayed sound goes round again"),
    (EffectKind::Timeprism, "shift", "Moves each repeat up or down in frequency, in Hz"),
    (EffectKind::Timeprism, "tilt", "Right: the highs come back later; left: the lows come back later"),
    (EffectKind::Timeprism, "spray", "Scatters the delay times of the frequencies at random"),
    (EffectKind::Timeprism, "mask", "Keeps Tilt and Spray to the highs (right) or to the lows (left)"),
    (EffectKind::Timeprism, "freeze", "Holds the sound of this moment and keeps playing it"),
    (EffectKind::Timeprism, "resolution", "Bigger: finer frequencies but blurrier timing and more latency"),
    (EffectKind::Harmonia, "frequency", "The pitch of the first partial the input makes ring"),
    (EffectKind::Harmonia, "decay", "How long the partials ring"),
    (EffectKind::Harmonia, "stretch", "Squeezes the partials together (left) or spreads them apart (right)"),
    (EffectKind::Harmonia, "shift", "Moves the input's pitch before it reaches the partials"),
    (EffectKind::Harmonia, "hf damp", "Makes the high partials die sooner"),
    (EffectKind::Harmonia, "lf damp", "Makes the low partials die sooner"),
    (EffectKind::Harmonia, "harmonics", "How many partials ring"),
    (EffectKind::Diptych, "mode", "Each button sweeps the two delay lines deeper; the combinations (1+4, 2+4, 3+4) go deeper still and faster"),
    (EffectKind::Diptych, "input", "Drives the delay lines from clean to dirty; the output is turned down by the same amount, so the level stays put"),
    (EffectKind::Diptych, "mix", "Left: dry only; centre: dry and effect both at full level; right: effect only"),
    (EffectKind::Diptych, "cross-mix", "How much of the other line, upside down, each side gets; turned fully up, the mono sum is exactly the dry sound"),
    (EffectKind::Diptych, "noise", "The hiss of the delay lines; the compander lowers it with the signal"),
    (EffectKind::Diptych, "input mode", "Mono: both lines and both sides take the sum of the input's channels"),
    (EffectKind::Diptych, "output", "Trims the output level"),
    (EffectKind::AnvilBus, "drive", "How hard the drums hit the drive stage"),
    (EffectKind::AnvilBus, "drive type", "Soft folds the loudest peaks over, Medium and Hard clip them, each with its own tone"),
    (EffectKind::AnvilBus, "crunch", "Lifts and roughens the mids and highs"),
    (EffectKind::AnvilBus, "damp", "A gentle top cut that softens harsh highs"),
    (EffectKind::AnvilBus, "transients", "More attack and sustain to the right, a tighter, shorter sound to the left"),
    (EffectKind::AnvilBus, "boom", "How much of the tuned low resonance is added"),
    (EffectKind::AnvilBus, "boom freq.", "The pitch of the low resonance"),
    (EffectKind::AnvilBus, "boom decay", "How long the low resonance rings"),
    (EffectKind::AnvilBus, "comp", "A fixed drum compressor with make-up gain"),
    (EffectKind::AnvilBus, "trim", "Level into the device"),
    (EffectKind::AnvilBus, "output", "Level out of the effect"),
    (EffectKind::AnvilBus, "dry/wet", "Blend of the processed drums with the dry input"),
    (EffectKind::Ember, "drive", "How hard the signal hits the saturation"),
    (EffectKind::Ember, "style", "The saturation's character: tube, tape, transistor or fuzz"),
    (EffectKind::Ember, "tone", "Tilts the saturated tone towards dark or bright"),
    (EffectKind::Ember, "low cut", "Removes lows before the saturation"),
    (EffectKind::Ember, "high cut", "Removes highs after the saturation"),
    (EffectKind::Ember, "auto gain", "Keeps the level about the same while the drive changes"),
    (EffectKind::Ember, "feedback", "Feeds a band of the saturated signal back into the saturation: resonant, singing distortion"),
    (EffectKind::Ember, "level", "Level of the band after the saturation"),
    (EffectKind::CrestCompressor, "style", "The compressor's character: how it reacts to peaks and how it recovers"),
    (EffectKind::CrestCompressor, "voicing", "Three more compressor characters, used instead of the style: smooth, opto-electronic or mastering"),
    (EffectKind::CrestCompressor, "ratio", "How strongly the level above the threshold is reduced"),
    (EffectKind::CrestCompressor, "max lookahead", "Allows the longest lookahead (more latency)"),
    (EffectKind::CrestCompressor, "character pre", "The analog colour goes before the compression"),
    (EffectKind::CrestCompressor, "drive", "Amount of the analog colour"),
    (EffectKind::CrestCompressor, "sc level", "Level of the side-chain signal into the detector"),
    (EffectKind::CrestCompressor, "slope", "Steepness of the side-chain filter"),
    (EffectKind::CrestCompressor, "auto threshold", "The threshold follows the input level"),
    (EffectKind::CrestCompressor, "link mode", "How the two sides are linked: stereo or mid / side"),
    (EffectKind::CrestCompressor, "meter scale", "Range of the level display"),
    (EffectKind::CrestCompressor, "input meter", "Shows the input level in the display"),
    (EffectKind::PrismMultiband, "level", "Output level of this band"),
    (EffectKind::PrismMultiband, "slope", "Steepness of the band splits"),
    (EffectKind::PrismMultiband, "pan mode", "What each band's pan balances: left / right, or mid / side"),
    (EffectKind::PrismMultiband, "processing", "Dynamic phase: the crossovers' phase only where a band works; linear phase: no phase change (more latency); minimum phase: the classic crossover sum"),
    (EffectKind::PrismMultiband, "band layout", "Split: the bands sit side by side on crossovers; free: each band has its own edges and slopes, the room between bands passes untouched"),
    (EffectKind::PrismMultiband, "low", "Free layout: where this band starts"),
    (EffectKind::PrismMultiband, "high", "Free layout: where this band ends"),
    (EffectKind::PrismMultiband, "low slope", "Free layout: the steepness of the band's lower edge (6 to 48 dB/oct)"),
    (EffectKind::PrismMultiband, "high slope", "Free layout: the steepness of the band's upper edge (6 to 48 dB/oct)"),
    (EffectKind::PrismMultiband, "sc input", "What this band's detector hears: the plug-in's input or the external side chain (global: the External SC switch)"),
    (EffectKind::PrismMultiband, "revision", "Round 152: the reference's attack in the gain stage, its narrow Dynamic-phase bands and the 0.8-octave minimum band; round 150: projects saved before"),
    (EffectKind::PrismMultiband, "detector", "Measured: the reference's attack, release and soft range (a range-limited band recovers at once); classic: the detector of projects saved before round 150"),
    (EffectKind::SentryGate, "style", "Gate, expander or ducker, and how it opens"),
    (EffectKind::SentryGate, "threshold", "Level below which the gate closes"),
    (EffectKind::SentryGate, "range", "How far the gate turns the signal down when closed"),
    (EffectKind::SentryGate, "lookahead on", "Opens the gate just before a hit (adds latency)"),
    (EffectKind::SentryGate, "high pass", "Ignores lows in the trigger signal"),
    (EffectKind::SentryGate, "low pass", "Ignores highs in the trigger signal"),
    (EffectKind::SentryGate, "up threshold", "Level above which the upward expansion starts"),
    (EffectKind::SentryGate, "up ratio", "Amount of the upward expansion"),
    (EffectKind::SentryGate, "channel mode", "Stereo, or mid / side gating"),
    (EffectKind::SentryGate, "sc gain", "Gain of the trigger signal"),
    (EffectKind::SentryGate, "sc mix", "Blend of the signal itself and the side chain as the trigger"),
    (EffectKind::SentryGate, "wet pan", "Stereo position of the gated signal"),
    (EffectKind::SentryGate, "dry pan", "Stereo position of the dry signal"),
    (EffectKind::SentryGate, "ducking", "Turns the signal down while the trigger plays (a ducker)"),
    (EffectKind::QuellDenoiser, "amount", "How much noise is removed: the only control you usually need"),
    (EffectKind::QuellDenoiser, "listen", "Plays only the removed noise"),
    (EffectKind::GeminiDoubler, "direct", "Keeps the original voice in the output"),
    (EffectKind::GeminiDoubler, "direct gain", "Level of the original voice"),
    (EffectKind::GeminiDoubler, "direct pan", "Position of the original voice"),
    (EffectKind::GeminiDoubler, "align", "Delays the original voice to line it up with the doubles"),
    (EffectKind::GeminiDoubler, "low shelf", "Switches the low shelf of the doubles on"),
    (EffectKind::GeminiDoubler, "low gain", "Boost or cut of the doubles' lows"),
    (EffectKind::GeminiDoubler, "low freq", "Frequency of the low shelf"),
    (EffectKind::GeminiDoubler, "high shelf", "Switches the high shelf of the doubles on"),
    (EffectKind::GeminiDoubler, "high gain", "Boost or cut of the doubles' highs"),
    (EffectKind::GeminiDoubler, "high freq", "Frequency of the high shelf"),
    (EffectKind::GeminiDoubler, "feedback cut", "Darkens the doubles' feedback"),
    (EffectKind::GeminiDoubler, "range", "Maximum delay of the doubles"),
    (EffectKind::GeminiDoubler, "eq law", "Shelf law: measured (cuts down to -88 dB) or the older round-124 shelves"),
    (EffectKind::GeminiDoubler, "on", "Switches this double on"),
    (EffectKind::GeminiDoubler, "gain", "Level of this double"),
    (EffectKind::GeminiDoubler, "delay", "How late this double comes"),
    (EffectKind::GeminiDoubler, "detune", "Pitch offset of this double in cents"),
    (EffectKind::GeminiDoubler, "depth", "Amount of this double's pitch and timing drift"),
    (EffectKind::GeminiDoubler, "rate", "Speed of this double's drift"),
    (EffectKind::GeminiDoubler, "octave", "Shifts this double an octave up or down"),
    (EffectKind::GeminiDoubler, "source", "What this double is made from: the input or another double"),
    (EffectKind::Compressor, "ratio", "How strongly the level above the threshold is reduced"),
    (EffectKind::Compressor, "attack", "How fast the compressor reacts to a peak"),
    (EffectKind::Compressor, "makeup", "Gain after the compression"),
    (EffectKind::Compressor, "vintage curve", "Measured: the reference's static curve at every ratio; old: the curve of projects saved before round 152"),
    (EffectKind::ApexLimiter, "gain", "Pushes the signal into the limiter: louder, with more limiting"),
    (EffectKind::ApexLimiter, "ceiling", "The output never goes above this level"),
    (EffectKind::ApexLimiter, "lookahead", "How early the limiter sees a peak: longer = cleaner, more latency"),
    (EffectKind::ApexLimiter, "release", "How fast the limiter recovers"),
    (EffectKind::ApexLimiter, "attack", "How fast the limiter reacts within the lookahead"),
    (EffectKind::ApexLimiter, "style", "The limiting algorithm: from clean and transparent to dense and loud"),
    (EffectKind::ApexLimiter, "true peak", "Also limits the peaks between samples (what a converter would play)"),
    (EffectKind::ApexLimiter, "link", "How much the two sides are limited together"),
    (EffectKind::ApexLimiter, "link release", "How much the two sides recover together"),
    (EffectKind::ApexLimiter, "dither", "Adds dither when the output is reduced to fewer bits"),
    (EffectKind::ApexLimiter, "noise shaping", "Moves the dither noise to where it is least audible"),
    (EffectKind::ApexLimiter, "unity gain", "Plays the result turned down by the gain, to compare at the same loudness"),
    (EffectKind::ApexLimiter, "audition", "Plays only what the limiter removes"),
    (EffectKind::ApexLimiter, "dc filter", "Removes DC offset before the limiter"),
    (EffectKind::ApexLimiter, "meter scale", "Range of the level display"),
    (EffectKind::FacetEq, "gain", "Boost or cut of the band"),
    (EffectKind::FacetEq, "slope", "Steepness of a cut or shelf band"),
    (EffectKind::FacetEq, "range", "Dynamic EQ: how far the band may move with the signal"),
    (EffectKind::FacetEq, "threshold", "Dynamic EQ: level at which the band starts to move"),
    (EffectKind::FacetEq, "attack", "Dynamic EQ: how fast the bands react"),
    (EffectKind::FacetEq, "release", "Dynamic EQ: how fast the bands return"),
    (EffectKind::FacetEq, "output", "Output level after the EQ"),
    (EffectKind::FacetEq, "gain scale", "Scales the gain of every band at once"),
    (EffectKind::FacetEq, "detector", "What the dynamic bands listen to"),
    (EffectKind::FacetEq, "analyzer", "What the spectrum analyser shows: before, after or both"),
    (EffectKind::FacetEq, "auto gain", "Compensates the loudness change of the EQ"),
    (EffectKind::FacetEq, "invert", "Inverts the gain of every band"),
    (EffectKind::FacetEq, "pan mode", "How the output pan works: balance or stereo"),
    (EffectKind::FacetEq, "analyzer range", "Range of the spectrum analyser"),
    (EffectKind::FacetEq, "analyzer speed", "How fast the spectrum analyser reacts"),
    (EffectKind::FacetEq, "analyzer tilt", "Tilts the analyser so that a balanced mix looks flat"),
    (EffectKind::FacetEq, "display range", "Range of the EQ curve display"),
    (EffectKind::LynxTune, "key", "The song's key: the notes are corrected towards its scale"),
    (EffectKind::LynxTune, "scale", "The scale whose notes the voice is pulled to"),
    (EffectKind::LynxTune, "retune", "How fast the pitch moves to the target note: 0 = the robotic effect"),
    (EffectKind::LynxTune, "humanize", "Slower correction on long notes so they sound natural"),
    (EffectKind::LynxTune, "formant preserve", "Keeps the voice's character when the pitch moves"),
    (EffectKind::LynxTune, "formant shift", "Makes the voice sound bigger or smaller without changing the pitch"),
    (EffectKind::LynxTune, "transpose", "Shifts the corrected voice in semitones"),
    (EffectKind::LynxTune, "reference", "Pitch of A: 440 Hz unless the song is tuned differently"),
    (EffectKind::LynxTune, "range", "The voice range the pitch detector expects"),
    (EffectKind::LynxTune, "low latency", "Shorter delay for live use, slightly less accurate detection"),
    (EffectKind::LynxTune, "midi", "Notes played on MIDI set the target pitch"),
    (EffectKind::LynxTune, "tracking", "How strict the pitch detection is: relaxed for noisy or breathy takes"),
    (EffectKind::LynxTune, "flex-tune", "Corrects only notes close to a target, so slides and expression stay"),
    (EffectKind::LynxTune, "natural vibrato", "Turns the singer's own vibrato up or down"),
    (EffectKind::LynxTune, "ignore vibrato", "Does not chase the singer's vibrato"),
    (EffectKind::LynxTune, "vibrato shape", "Shape of the added vibrato"),
    (EffectKind::LynxTune, "vibrato rate", "Speed of the added vibrato"),
    (EffectKind::LynxTune, "vibrato depth", "Amount of the added vibrato"),
    (EffectKind::LynxTune, "onset delay", "Time into a note before the added vibrato starts"),
    (EffectKind::LynxTune, "onset rate", "How fast the added vibrato fades in"),
    (EffectKind::LynxTune, "more scales", "Shows the extra scales in the scale list"),
    (EffectKind::LynxTune, "note", "Whether this note is a target of the correction"),
    (EffectKind::LynxTune, "note bypass", "Leaves this note uncorrected"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn every_param(kind: EffectKind, up_to: usize) -> Vec<&'static str> {
        (0..fx::param_count(kind).min(up_to)).filter_map(|i| fx::param_name(kind, i)).collect()
    }

    // tests/Parity135vTests.inc: description_line_covers_every_control_round135
    #[test]
    fn description_line_covers_every_control_round135() {
        use EffectKind::*;
        for kind in [EpochVerb, Atrium, FoilPlate, Nebula, Halo, Horizon, SpiralEcho, Orbit, LatticeMod] {
            for name in every_param(kind, usize::MAX) {
                assert!(describe(kind, name).is_some(), "{kind:?} / {name}: no description");
            }
        }
        let others: [(EffectKind, usize); 15] = [
            (RidgeStrip, 34), (GlowLeveler, 8), (HushDeEsser, 18), (Aether, 10), (Ember, 65),
            (CrestCompressor, 43), (PrismMultiband, 52), (SentryGate, 27), (QuellDenoiser, 4),
            (GeminiDoubler, 33), (Compressor, 9), (FacetEq, 88), (ApexLimiter, 15), (LynxTune, 46),
            (Echoform, 34),
        ];
        for (kind, count) in others {
            for name in every_param(kind, count) {
                assert!(describe(kind, name).is_some(), "{kind:?} / {name}: no description");
            }
        }
        assert_ne!(describe(Echoform, "Ratio"), describe(CrestCompressor, "Ratio"));
        assert_eq!(describe(PrismMultiband, "B3 ratio"), describe(SentryGate, "Ratio"));
        assert_eq!(describe(Horizon, "Echo time"), describe(Echoform, "Time L"));
        assert_eq!(describe(Halo, ""), None);
        assert_eq!(describe(Halo, "no such control"), None);
    }

    // tests/Parity135vTests.inc: description_line_mode_summary_round135
    #[test]
    fn description_line_mode_summary_round135() {
        use EffectKind::*;
        let mut p = vec![0.0; fx::param_count(EpochVerb)];
        assert_eq!(mode_param(EpochVerb), 16);
        p[16] = 0.5; // "Smooth Plate"
        let s = summary(EpochVerb, &p);
        assert_eq!(s.param, 16);
        assert!(s.text.unwrap().contains("plate"));
        assert!(s.detail.unwrap().contains("smooth"));
        // a mode whose name says nothing: the engine's own line
        let nebula = vec![0.0; fx::param_count(Nebula)];
        assert!(summary(Nebula, &nebula).text.is_some());
        // engines without a mode
        let glow = vec![0.0; fx::param_count(GlowLeveler)];
        assert!(summary(GlowLeveler, &glow).param < 0);
    }

    /// Every kind whose footer names a mode / type / style / console.
    const MODE_KINDS: [EffectKind; 11] = [
        EffectKind::EpochVerb,
        EffectKind::Atrium,
        EffectKind::FoilPlate,
        EffectKind::Nebula,
        EffectKind::Halo,
        EffectKind::Horizon,
        EffectKind::Ember,
        EffectKind::CrestCompressor,
        EffectKind::SentryGate,
        EffectKind::ApexLimiter,
        EffectKind::KilnChannel,
    ];

    const SAMPLES: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

    /// A zeroed parameter block with the mode at `value`; Ember's Classic voicing is off so its Style is summarized.
    fn mode_params(kind: EffectKind, value: f32) -> Vec<f32> {
        let mut params = vec![0.0; fx::param_count(kind)];
        if kind == EffectKind::Ember
            && let Some(voicing) = fx::param_from_name(kind, "Voicing")
        {
            params[voicing] = 0.0;
        }
        params[mode_param(kind) as usize] = value;
        params
    }

    // The summary reads the registry's five exact texts: every value in between must be one of them, the nearest.
    #[test]
    fn mode_summary_uses_the_nearest_registry_sample_at_every_value() {
        for kind in MODE_KINDS {
            let p = mode_param(kind);
            assert!(p >= 0, "{kind:?}: no mode parameter");
            let samples: Vec<Option<&str>> =
                SAMPLES.iter().map(|&v| summary(kind, &mode_params(kind, v)).text).collect();
            assert!(samples.iter().all(Option::is_some), "{kind:?}: a sample has no text");
            for step in 0..=1000 {
                let v = step as f32 / 1000.0;
                let s = summary(kind, &mode_params(kind, v));
                assert_eq!(s.param, p);
                let nearest = (((v * 4.0) + 0.5) as usize).min(4);
                assert_eq!(s.text, samples[nearest], "{kind:?} at {v}");
            }
        }
    }

    // The switch between two samples happens at their midpoint, not at the sample itself.
    #[test]
    fn mode_summary_switches_at_the_sample_midpoints() {
        const EPS: f32 = 1.0e-4;
        for kind in MODE_KINDS {
            let at = |v: f32| summary(kind, &mode_params(kind, v)).text;
            for i in 0..5 {
                let s = SAMPLES[i];
                if i > 0 {
                    assert_eq!(at(s - EPS), at(s), "{kind:?} just below {s}");
                    let mid = (SAMPLES[i - 1] + s) / 2.0;
                    assert_eq!(at(mid - EPS), at(SAMPLES[i - 1]), "{kind:?} just below {mid}");
                    assert_eq!(at(mid + EPS), at(s), "{kind:?} just above {mid}");
                }
                if i < 4 {
                    assert_eq!(at(s + EPS), at(s), "{kind:?} just above {s}");
                }
            }
        }
    }

    // Ember's Classic style has its own five texts, selected by the same rounding as `emberclassic::styleOf`.
    #[test]
    fn ember_classic_style_covers_every_value() {
        let Some(voicing) = fx::param_from_name(EffectKind::Ember, "Voicing") else { return };
        let Some(style) = fx::param_from_name(EffectKind::Ember, "Classic style") else { return };
        let mut params = vec![0.0; fx::param_count(EffectKind::Ember)];
        params[voicing] = 1.0;
        let texts: Vec<Option<&str>> = (0..5)
            .map(|i| {
                params[style] = i as f32 / 4.0;
                summary(EffectKind::Ember, &params).text
            })
            .collect();
        assert!(texts.iter().all(Option::is_some));
        assert_eq!(texts.len(), texts.iter().collect::<std::collections::HashSet<_>>().len());
        for step in 0..=1000 {
            params[style] = step as f32 / 1000.0;
            let s = summary(EffectKind::Ember, &params);
            assert_eq!(s.param, style as i32);
            assert_eq!(s.text, texts[style_of(params[style])], "at {}", params[style]);
        }
    }
}
