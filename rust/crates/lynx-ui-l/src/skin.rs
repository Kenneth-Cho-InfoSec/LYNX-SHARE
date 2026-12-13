//! Port of the JUCE-free logic of `src/ui/PluginSkin.{h,cpp}`: the style table, the per-plugin
//! style resolution and overrides, the accent family of an effect, the ballistics of a meter and
//! the hover fades. All painting (canvases, knobs, wells, the art layers) is host glue.

use std::collections::BTreeMap;

use lynx_core::song::mixer::EffectKind;

use crate::art::{Art, art_for_effect};

/// The accent a plugin family is drawn in (`skin::colour`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Crimson,
    Violet,
    Azure,
    Teal,
    Amber,
    Ember,
    Rose,
    Lime,
}

/// The accent of a built-in effect's family.
pub fn accent_for(kind: EffectKind) -> Accent {
    use EffectKind as K;
    match kind {
        K::Reverb | K::Reeverb2 | K::Reeverb1 | K::LuxeVerb | K::Convolver | K::EpochVerb | K::Atrium
        | K::FoilPlate | K::Nebula | K::Halo | K::Horizon | K::PocketReverbClassic | K::PocketReverb2
        | K::PocketReverb => Accent::Violet,
        K::Delay | K::FruityDelay2 | K::FruityDelay3 | K::FruityDelayBank | K::PocketTranceDelay
        | K::PocketTapeDelay | K::PocketTapeStop | K::MultibandDelay | K::Echoform | K::SpiralEcho
        | K::GeminiDoubler | K::Newtime => Accent::Azure,
        K::Chorus | K::FruityChorus | K::HyperChorus | K::VintageChorus | K::FruityFlanger
        | K::FruityFlangus | K::FruityPhaser | K::VintagePhaser | K::Orbit | K::LatticeMod
        | K::AutoPan | K::FruityPanOMatic | K::Effector | K::PocketMultiFx | K::PocketWowFlutter
        | K::PocketPhaser | K::PocketFlanger | K::PocketTremolo | K::PocketChorus | K::FreqShift
        | K::GrossBeat | K::VolumeGate | K::RhythmGain | K::Diptych => Accent::Teal,
        K::Compressor | K::Limiter | K::FruityLimiter | K::FruityCompressor | K::FruityMultiband
        | K::CrestCompressor | K::PrismMultiband | K::SentryGate | K::ApexLimiter | K::GlowLeveler
        | K::HushDeEsser | K::TransientProcessor | K::ShellChannel | K::StrikeShaper | K::AnvilBus
        | K::Maximus | K::PeakController | K::PocketLimiterClassic | K::PocketLimiter
        | K::PocketLeveller | K::PocketGate | K::PocketAutoduck | K::PocketCompressor
        | K::PocketMultiband => Accent::Amber,
        K::Distortion | K::FruityBloodOverdrive | K::FruityFastDist | K::Ember | K::KilnChannel
        | K::FretChannel | K::Hardcore | K::Distructor | K::FruityWaveShaper | K::FruitySoftClipper
        | K::Lofi | K::Squeeze | K::PocketDistortion | K::PocketWaveshaper => Accent::Ember,
        K::LynxTune | K::PitchCorrect | K::PitchShift | K::FlPitchShifter | K::Vocoder | K::Vocodex
        | K::QuellDenoiser | K::Aether | K::Newtone | K::Edison | K::VoiceShift => Accent::Rose,
        K::Utility | K::StereoShaper | K::StereoEnhancer | K::Spreader | K::FruityBalance
        | K::FruitySend | K::PocketSpacer | K::PocketStereoizer | K::PocketSpreader => Accent::Lime,
        _ => Accent::Crimson,
    }
}

/// The accent of a generator page, from its name.
pub fn accent_for_instrument(name: &str) -> Accent {
    let lower = name.to_ascii_lowercase();
    if lower.contains("keys") || lower.contains("piano") {
        return Accent::Azure;
    }
    if lower.contains("bass") {
        return Accent::Ember;
    }
    if lower.contains("harmor") || lower.contains("sytrus") {
        return Accent::Violet;
    }
    Accent::Crimson
}

/// The look every built-in editor is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Glow,
    Neon,
    Hardware,
    Vivid,
    Themed,
}

pub const STYLE_COUNT: i32 = 5;

pub fn style_name(style: Style) -> &'static str {
    match style {
        Style::Neon => "Neon",
        Style::Hardware => "Hardware",
        Style::Vivid => "Vivid",
        Style::Themed => "Themed",
        Style::Glow => "Glow",
    }
}

pub fn style_from_name(name: &str) -> Style {
    let name = name.trim();
    for i in 0..STYLE_COUNT {
        let s = style_at(i);
        if name.eq_ignore_ascii_case(style_name(s)) {
            return s;
        }
    }
    Style::Glow
}

fn style_at(i: i32) -> Style {
    match i {
        1 => Style::Neon,
        2 => Style::Hardware,
        3 => Style::Vivid,
        4 => Style::Themed,
        _ => Style::Glow,
    }
}

/// The key of an editor in the override table (FL's Soundgoodizer approximation has its own).
pub const SOUNDGOODIZER_KEY: i32 = 1000;

pub fn style_key(kind: EffectKind, soundgoodizer: bool) -> i32 {
    if soundgoodizer { SOUNDGOODIZER_KEY } else { kind as i32 }
}

/// The built-in style table, without the plugin's own art.
pub fn plain_style_for(kind: EffectKind, soundgoodizer: bool) -> Style {
    use EffectKind as K;
    use Style::{Glow, Hardware, Neon, Vivid};
    if soundgoodizer {
        return Vivid;
    }
    match kind {
        // the user's picks
        K::LynxTune => Vivid,
        K::EpochVerb => Hardware,
        K::CrestCompressor => Glow,
        // analytic, display-first tools: Glow
        K::FacetEq | K::ApexLimiter | K::PrismMultiband | K::HushDeEsser | K::FrequencySplitter
        | K::QuellDenoiser | K::FruityMultiband | K::FruitySend | K::FruityBalance | K::LuxeVerb
        | K::Convolver | K::FruityDelay2 | K::FruityChorus | K::FruitySoftClipper | K::Reeverb1
        | K::PeakController => Glow,
        // analogue / vintage-modelled roles: Hardware
        K::GlowLeveler | K::RidgeStrip | K::FoilPlate | K::Echoform | K::VintageChorus
        | K::VintagePhaser | K::Maximus | K::FruityBloodOverdrive | K::FruityCompressor
        | K::FruityLimiter | K::Reeverb2 | K::Aether | K::Vocoder | K::KilnChannel | K::FretChannel
        | K::ShellChannel | K::StrikeShaper | K::AnvilBus => Hardware,
        // creative, pitch and fun: Vivid
        K::GeminiDoubler | K::VoiceShift | K::Ember | K::GrossBeat | K::FlPitchShifter
        | K::FruityFastDist | K::Effector | K::FruityPanOMatic | K::TransientProcessor | K::Squeeze
        | K::HyperChorus | K::FruityFlanger | K::FruityDelay3 | K::MultibandDelay | K::Horizon
        | K::Distructor => Vivid,
        // modulation, synthesis and space: Neon
        K::LatticeMod | K::Orbit | K::SpiralEcho | K::Halo | K::Nebula | K::Atrium
        | K::FruityFlangus | K::FruityPhaser | K::FruityDelayBank | K::Vocodex | K::Hardcore
        | K::FruityWaveShaper | K::StereoShaper | K::StereoEnhancer | K::Equo | K::ParametricEq
        | K::FruityFilter | K::FruityFreeFilter | K::SentryGate | K::PitchShift | K::Spreader => Neon,
        _ => Glow,
    }
}

/// The built-in style of an editor: Themed when it has art of its own, else the plain table.
pub fn default_style_for(kind: EffectKind, soundgoodizer: bool) -> Style {
    if !soundgoodizer && art_for_effect(kind) != Art::None {
        return Style::Themed;
    }
    plain_style_for(kind, soundgoodizer)
}

/// The user's style choices: the forced style (-1 = automatic) and per-editor overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleChoices {
    pub forced: i32,
    pub overrides: BTreeMap<i32, i32>,
}

impl StyleChoices {
    pub fn new() -> Self {
        Self { forced: -1, overrides: BTreeMap::new() }
    }

    pub fn set_forced(&mut self, style: i32) {
        self.forced = if (0..STYLE_COUNT).contains(&style) { style } else { -1 };
    }

    pub fn override_for(&self, key: i32) -> i32 {
        self.overrides.get(&key).copied().unwrap_or(-1)
    }

    pub fn set_override(&mut self, key: i32, style: i32) {
        if (0..STYLE_COUNT).contains(&style) {
            self.overrides.insert(key, style);
        } else {
            self.overrides.remove(&key);
        }
    }

    /// The forced style, or `automatic`.
    pub fn resolve(&self, automatic: Style) -> Style {
        if self.forced >= 0 { style_at(self.forced) } else { automatic }
    }

    /// The same for a page with (or without) art: Themed needs art.
    pub fn resolve_with_art(&self, automatic: Style, art: Art) -> Style {
        let s = self.resolve(automatic);
        if s != Style::Themed || art != Art::None {
            return s;
        }
        if automatic != Style::Themed { automatic } else { Style::Glow }
    }

    /// forced > override > table, falling back from Themed when the editor has no art.
    pub fn style_for(&self, kind: EffectKind, soundgoodizer: bool) -> Style {
        let key = style_key(kind, soundgoodizer);
        let has_art = !soundgoodizer && art_for_effect(kind) != Art::None;
        let fallback = |s: Style| {
            if s != Style::Themed || has_art {
                return s;
            }
            let own = default_style_for(kind, soundgoodizer);
            if own != Style::Themed { own } else { Style::Glow }
        };
        if self.forced >= 0 {
            return fallback(style_at(self.forced));
        }
        let o = self.override_for(key);
        if o >= 0 {
            return fallback(style_at(o));
        }
        fallback(default_style_for(kind, soundgoodizer))
    }

    pub fn overrides_to_string(&self) -> String {
        self.overrides
            .iter()
            .map(|(&k, &s)| format!("{k}:{}", style_name(style_at(s))))
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn overrides_from_string(&mut self, text: &str) {
        self.overrides.clear();
        for part in text.split(',') {
            if let Some((k, name)) = part.split_once(':') {
                if let Ok(key) = k.parse::<i32>() {
                    self.set_override(key, style_at_index(style_from_name(name)));
                }
            }
        }
    }
}

fn style_at_index(style: Style) -> i32 {
    match style {
        Style::Glow => 0,
        Style::Neon => 1,
        Style::Hardware => 2,
        Style::Vivid => 3,
        Style::Themed => 4,
    }
}

/// The automatic style and the page's art in one int (a generator knob's property).
pub fn pack_style(style: Style, art: Art) -> i32 {
    style_at_index(style) | ((art.id() as i32) << 8)
}

pub fn unpack_style(packed: i32) -> Style {
    style_at((packed & 0xff).clamp(0, STYLE_COUNT - 1))
}

pub fn unpack_art(packed: i32) -> Art {
    Art::from_id(((packed >> 8) & 0xff) as u16)
}

/// A meter level that rises at once and falls smoothly, with a peak hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ballistics {
    pub level: f32,
    pub peak: f32,
    pub hold: i32,
}

impl Ballistics {
    /// Returns true when anything moved.
    pub fn update(&mut self, in01: f32, fall_per_frame: f32) -> bool {
        let before = self.level + self.peak;
        self.level = if in01 >= self.level { in01 } else { in01.max(self.level - fall_per_frame) };
        if in01 >= self.peak {
            self.peak = in01;
            self.hold = 30;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.peak = self.level.max(self.peak - fall_per_frame * 0.6);
        }
        (self.level + self.peak - before).abs() > 1e-4
    }
}

/// The hover fade of one control: fast in (0.35), slow out (0.18), settled within 0.02.
pub fn fade_towards(level: f32, hot: bool) -> f32 {
    let target = if hot { 1.0 } else { 0.0 };
    let x = level + (target - level) * if target > level { 0.35 } else { 0.18 };
    if (target - x).abs() < 0.02 { target } else { x }
}

/// One 60 Hz step of every control's hover level. Controls that settled off are removed.
/// Returns whether anything is still moving.
pub fn advance_fades(levels: &mut BTreeMap<i32, f32>, hot: i32) -> bool {
    let mut moving = false;
    levels.retain(|&id, x| {
        let target = id == hot;
        *x = fade_towards(*x, target);
        if !target && *x == 0.0 {
            return false;
        }
        if *x != if target { 1.0 } else { 0.0 } {
            moving = true;
        }
        true
    });
    moving
}

/// The control under the mouse starts fading in.
pub fn set_hot(levels: &mut BTreeMap<i32, f32>, hot: i32) {
    if hot >= 0 {
        levels.entry(hot).or_insert(0.0);
    }
}

/// Whether an art layer is shown at all: it has art, its editor says it is active, it is on screen
/// and has a size.
pub fn art_layer_showing(art: Art, active: bool, is_showing: bool, width: i32) -> bool {
    art != Art::None && active && is_showing && width > 0
}

/// Whether an art layer may move (`PluginSkin`'s `kick`): the theme has motion, the layer is shown,
/// and neither the user nor the system asked for reduced motion / effects.
pub fn art_motion_runs(
    has_motion: bool,
    art: Art,
    showing: bool,
    art_motion: bool,
    reduced_effects: bool,
    os_reduced_motion: bool,
) -> bool {
    has_motion && art != Art::None && showing && art_motion && !reduced_effects && !os_reduced_motion
}

/// One item of an editor's "Plugin style" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleMenuItem {
    /// "Automatic (<the table style>)", ticked while nothing is overridden
    Automatic(Style),
    Style(Style),
    /// "Settings force one style for every plugin", greyed
    ForcedBySettings,
}

/// The style menu's items: Automatic, every style the editor can draw (Themed only with art), and
/// a note while Settings force one.
pub fn style_menu(has_art: bool, automatic: Style, forced: bool) -> Vec<StyleMenuItem> {
    let mut items = vec![StyleMenuItem::Automatic(automatic)];
    for i in 0..STYLE_COUNT {
        let s = style_at(i);
        if s != Style::Themed || has_art {
            items.push(StyleMenuItem::Style(s));
        }
    }
    if forced {
        items.push(StyleMenuItem::ForcedBySettings);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_names_round_trip() {
        for i in 0..STYLE_COUNT {
            let s = style_at(i);
            assert_eq!(style_from_name(style_name(s)), s);
        }
        assert_eq!(style_from_name("  nEoN "), Style::Neon);
        assert_eq!(style_from_name("unknown"), Style::Glow);
    }

    #[test]
    fn style_resolution_prefers_forced_then_override_then_table() {
        let mut c = StyleChoices::new();
        // Fruity Delay 3 has art: its table style is Themed
        assert_eq!(c.style_for(EffectKind::FruityDelay3, false), Style::Themed);
        // the basic delay has art too; an effect without art falls back to its plain style
        assert_eq!(c.style_for(EffectKind::FruityDelay3, true), Style::Vivid);
        c.set_override(style_key(EffectKind::FruityDelay3, false), 1);
        assert_eq!(c.style_for(EffectKind::FruityDelay3, false), Style::Neon);
        c.set_forced(2);
        assert_eq!(c.style_for(EffectKind::FruityDelay3, false), Style::Hardware);
        c.set_forced(99);
        assert_eq!(c.forced, -1);
    }

    #[test]
    fn overrides_string_round_trip() {
        let mut c = StyleChoices::new();
        c.set_override(5, 3);
        c.set_override(9, 0);
        let text = c.overrides_to_string();
        assert_eq!(text, "5:Vivid,9:Glow");
        let mut d = StyleChoices::new();
        d.overrides_from_string(&text);
        assert_eq!(d, c);
        d.overrides_from_string("");
        assert!(d.overrides.is_empty());
    }

    #[test]
    fn packed_style_keeps_style_and_art() {
        let packed = pack_style(Style::Themed, Art::Sakura);
        assert_eq!(unpack_style(packed), Style::Themed);
        assert_eq!(unpack_art(packed), Art::Sakura);
        assert_eq!(unpack_style(0xff), Style::Themed); // clamped
    }

    #[test]
    fn ballistics_rises_at_once_and_holds_the_peak() {
        let mut b = Ballistics::default();
        assert!(b.update(0.8, 0.1));
        assert_eq!((b.level, b.peak, b.hold), (0.8, 0.8, 30));
        // silence: the level falls, the peak holds for 30 frames
        b.update(0.0, 0.1);
        assert_eq!(b.level, 0.7);
        assert_eq!(b.peak, 0.8);
        for _ in 0..29 {
            b.update(0.0, 0.1);
        }
        assert_eq!(b.hold, 0);
        b.update(0.0, 0.1);
        assert!(b.peak < 0.8);
        // nothing changed at rest
        let mut rest = Ballistics { level: 0.0, peak: 0.0, hold: 0 };
        assert!(!rest.update(0.0, 0.1));
    }

    #[test]
    fn fades_settle_and_stop() {
        let mut levels = BTreeMap::new();
        set_hot(&mut levels, 3);
        assert_eq!(levels[&3], 0.0);
        let mut frames = 0;
        while advance_fades(&mut levels, 3) {
            frames += 1;
            assert!(frames < 100);
        }
        assert_eq!(levels[&3], 1.0);
        assert!(advance_fades(&mut levels, -1));
        while advance_fades(&mut levels, -1) {}
        assert!(levels.is_empty());
    }

    #[test]
    fn art_motion_needs_everything_on() {
        let shown = art_layer_showing(Art::Sakura, true, true, 100);
        assert!(shown);
        assert!(!art_layer_showing(Art::None, true, true, 100));
        assert!(!art_layer_showing(Art::Sakura, false, true, 100));
        assert!(!art_layer_showing(Art::Sakura, true, false, 100));
        assert!(!art_layer_showing(Art::Sakura, true, true, 0));

        assert!(art_motion_runs(true, Art::Sakura, shown, true, false, false));
        assert!(!art_motion_runs(false, Art::Sakura, shown, true, false, false)); // a still theme
        assert!(!art_motion_runs(true, Art::Sakura, shown, false, false, false)); // the user
        assert!(!art_motion_runs(true, Art::Sakura, shown, true, true, false)); // Reduced effects
        assert!(!art_motion_runs(true, Art::Sakura, shown, true, false, true)); // the OS
    }

    #[test]
    fn style_menu_lists_what_can_be_drawn() {
        assert_eq!(
            style_menu(true, Style::Themed, false),
            vec![
                StyleMenuItem::Automatic(Style::Themed),
                StyleMenuItem::Style(Style::Glow),
                StyleMenuItem::Style(Style::Neon),
                StyleMenuItem::Style(Style::Hardware),
                StyleMenuItem::Style(Style::Vivid),
                StyleMenuItem::Style(Style::Themed),
            ]
        );
        assert_eq!(style_menu(false, Style::Glow, false).len(), 5); // no Themed
        assert_eq!(
            style_menu(false, Style::Glow, true).last(),
            Some(&StyleMenuItem::ForcedBySettings)
        );
    }

    #[test]
    fn accent_families() {        assert_eq!(accent_for(EffectKind::Reverb), Accent::Violet);
        assert_eq!(accent_for(EffectKind::Delay), Accent::Azure);
        assert_eq!(accent_for(EffectKind::FruityLimiter), Accent::Amber);
        assert_eq!(accent_for(EffectKind::Distortion), Accent::Ember);
        assert_eq!(accent_for(EffectKind::Vocoder), Accent::Rose);
        assert_eq!(accent_for(EffectKind::Utility), Accent::Lime);
        assert_eq!(accent_for(EffectKind::ParametricEq), Accent::Crimson);
        assert_eq!(accent_for_instrument("Grand Piano"), Accent::Azure);
        assert_eq!(accent_for_instrument("Bass Drum"), Accent::Ember);
        assert_eq!(accent_for_instrument("Harmor"), Accent::Violet);
        assert_eq!(accent_for_instrument("Sawer"), Accent::Crimson);
    }
}
