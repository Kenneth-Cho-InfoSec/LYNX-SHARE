//! Port of `src/core/PluginHelp.h`: the page of LYNX's wiki for a built-in plugin,
//! `https://lynx-share.com/wiki/built-in/<fx|gen>-<slug>/` (the slug is the plugin's name in lower case, every
//! run of other characters one `-`). A name without a page of its own gets the built-in index.

pub const WIKI_ROOT: &str = "https://lynx-share.com/wiki/";

/// The ids of the built-in plugins that have a wiki page of their own (`fx-…` / `gen-…`).
const PAGE_IDS: &str = " \
fx-aether fx-apex-limiter fx-atrium fx-audio-effect-rack fx-auto-pan fx-chorus fx-compressor \
fx-control-surface fx-crest-compressor fx-crossover fx-delay fx-diptych fx-distortion fx-distructor fx-echoform fx-edison \
fx-effector fx-ember-saturator fx-emphasis fx-emphasizer fx-epoch-verb fx-eq fx-equo fx-facet-eq fx-filter \
fx-foil-plate fx-formula-controller fx-frequency-shifter fx-frequency-shifter-2 fx-frequency-splitter \
fx-fret-channel fx-fruity-7-band-eq fx-fruity-balance fx-fruity-bass-boost fx-fruity-big-clock \
fx-fruity-blood-overdrive fx-fruity-center fx-fruity-chorus fx-fruity-compressor fx-fruity-convolver \
fx-fruity-delay fx-fruity-delay-2 fx-fruity-delay-3 fx-fruity-delay-bank fx-fruity-fast-dist fx-fruity-filter \
fx-fruity-flanger fx-fruity-flangus fx-fruity-free-filter fx-fruity-html-notebook fx-fruity-limiter \
fx-fruity-love-philter fx-fruity-multiband-compressor fx-fruity-panomatic fx-fruity-phaser fx-fruity-scratcher \
fx-fruity-send fx-fruity-soft-clipper fx-fruity-waveshaper fx-gemini-doubler fx-glow-leveler fx-gross-beat \
fx-halo fx-hardcore fx-hardware-insert fx-horizon fx-hush-de-esser fx-hyper-chorus fx-kiln-channel \
fx-lattice-mod fx-limiter fx-lo-fi fx-low-lifter fx-luxeverb fx-lynx-tune fx-maximus fx-multiband-delay \
fx-nebula fx-newtime fx-newtone fx-orbit fx-parametric-eq fx-patcher fx-peak-controller fx-pitch-correction \
fx-pitch-shift fx-pitch-shifter fx-pocket-autoduck fx-pocket-chorus fx-pocket-comb-filter fx-pocket-compressor \
fx-pocket-distortion fx-pocket-eq fx-pocket-filter fx-pocket-flanger fx-pocket-gate fx-pocket-graphic-eq \
fx-pocket-leveller fx-pocket-limiter fx-pocket-limiter-classic fx-pocket-multiband-compressor \
fx-pocket-multifx fx-pocket-phaser fx-pocket-reverb fx-pocket-reverb-2 fx-pocket-reverb-classic \
fx-pocket-spacer fx-pocket-spreader fx-pocket-stereoizer fx-pocket-tape-delay fx-pocket-tape-stop \
fx-pocket-trance-delay fx-pocket-tremolo fx-pocket-waveshaper fx-pocket-wow-flutter fx-prism-multiband \
fx-quell-denoiser fx-reeverb fx-reeverb-2 fx-reverb fx-rhythmic-envelope fx-ridge-strip fx-sentry-gate \
fx-shell-channel fx-spiral-echo fx-spreader fx-squeeze fx-stereo-enhancer fx-stereo-shaper fx-strike-shaper \
fx-transient-processor fx-transmitter fx-transporter fx-tuner fx-utility fx-vintage-chorus fx-vintage-phaser \
fx-visualizer fx-vocoder fx-voice-shift fx-volume-gate fx-wave-candy fx-x-y-controller fx-x-y-z-controller \
gen-3x-osc gen-bassdrum gen-beepmap gen-boobass gen-dashboard gen-drum-rack gen-drumaxx gen-drumpad \
gen-envelope-controller gen-fl-keys gen-fl-slayer gen-fpc gen-fruit-kick gen-fruity-dance gen-fruity-dx10 \
gen-fruity-granulizer gen-fruity-slicer gen-fruity-video-player gen-gms gen-gmsynth-flm gen-harmless \
gen-harmor gen-instrument-rack gen-kepler gen-kepler-exo gen-keyboard-controller gen-layer gen-lynx-soundfont \
gen-midi-effect-rack gen-midi-out gen-minisynth gen-morphine gen-ogun gen-patcher gen-plucked \
gen-pocket-supersaw gen-poizone gen-sakura gen-sawer gen-simsynth gen-slicex gen-synth gen-sytrus \
gen-toxic-biohazard gen-transistor-bass gen-vfx-color-mapper gen-vfx-envelope gen-vfx-key-mapper \
gen-vfx-keyboard-splitter gen-vfx-level-scaler gen-vfx-script gen-vfx-sequencer gen-voltage-controller \
gen-wave-traveller ";

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    out
}

pub fn has_page(id: &str) -> bool {
    !id.is_empty() && PAGE_IDS.split_whitespace().any(|p| p == id)
}

/// The built-in plugin's page (its index when it has none of its own).
pub fn page_for(name: &str, generator: bool) -> String {
    let id = format!("{}{}", if generator { "gen-" } else { "fx-" }, slug(name));
    if has_page(&id) {
        format!("{WIKI_ROOT}built-in/{id}/")
    } else {
        format!("{WIKI_ROOT}built-in/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190oaTests.inc
    #[test]
    fn slugs_and_pages() {
        assert_eq!(slug("3x Osc"), "3x-osc");
        assert_eq!(slug("Plucked!"), "plucked");
        assert_eq!(slug("X-Y Controller"), "x-y-controller");
        assert_eq!(page_for("Sytrus", true), "https://lynx-share.com/wiki/built-in/gen-sytrus/");
        assert_eq!(page_for("Fruity Limiter", false), "https://lynx-share.com/wiki/built-in/fx-fruity-limiter/");
        assert_eq!(page_for("Toxic Biohazard", true), "https://lynx-share.com/wiki/built-in/gen-toxic-biohazard/");
        assert_eq!(page_for("No such plugin", true), "https://lynx-share.com/wiki/built-in/");
        assert!(has_page("fx-aether") && has_page("gen-wave-traveller") && !has_page("fx-"));
        assert!(!has_page(""));
    }
}
